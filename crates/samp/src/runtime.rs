//! Global runtime state of the Rust plugin — singleton accessible via
//! [`Runtime::get`].
//!
//! Encapsulates pointers received from the server (SA-MP `ppData` or Open Multiplayer `ICore`),
//! the list of active AMXs, the plugin instantiated by the dev and flags (logger,
//! tick enabled, etc).
//!
//! The `Runtime` lives in a global `AtomicPtr` and uses `UnsafeCell` for interior
//! mutation — safe because the server is single-threaded and all callbacks
//! run on the main thread.

use samp_sdk::consts::{ServerData, Supports};
#[cfg(not(feature = "samp-only"))]
use samp_sdk::omp::component::ICore;
#[cfg(not(feature = "samp-only"))]
use samp_sdk::omp::events::PawnEventHandler;
#[cfg(not(feature = "samp-only"))]
use samp_sdk::omp::server::{ServerComponent, ServerComponentList};
#[cfg(not(feature = "samp-only"))]
use samp_sdk::omp::timers::{ITimer, TimerTimeOutHandler};
#[cfg(not(feature = "samp-only"))]
use samp_sdk::raw::types::AMX_NATIVE_INFO;
use samp_sdk::raw::{functions::Logprintf, types::AMX};

use std::cell::UnsafeCell;
use std::ffi::CString;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::time::{Duration, Instant};

use crate::amx::{Amx, AmxIdent};
use crate::events::{EventInfo, EventTable};
use crate::plugin::{SampPlugin, TickConfig};

static RUNTIME: AtomicPtr<Runtime> = AtomicPtr::new(std::ptr::null_mut());

/// The thread that created the runtime: the server's main thread, the only
/// one allowed to call into the server.
static MAIN_THREAD: std::sync::OnceLock<std::thread::ThreadId> = std::sync::OnceLock::new();

/// `true` on the server's main thread, and before the runtime exists.
pub(crate) fn on_main_thread() -> bool {
    MAIN_THREAD
        .get()
        .is_none_or(|id| *id == std::thread::current().id())
}

struct RuntimeInner {
    plugin: Option<NonNull<dyn SampPlugin + 'static>>,
    /// Concrete type of `plugin`, so a caller naming `T` can be told it named
    /// the wrong one instead of reinterpreting the bytes.
    plugin_type: Option<std::any::TypeId>,
    /// Set by `samp::plugin::enable_tick` / `enable_tick_with`. `None`
    /// means the tick is disabled on both servers (the default).
    tick_config: Option<TickConfig>,
    /// Wall-clock timestamp of the previous tick dispatch. Used to compute
    /// `TickContext::elapsed`. `None` until the first tick fires.
    last_tick_at: Option<Instant>,
    server_exports: *const usize,
    /// AMX function table obtained from `IPawnComponent` in native Open Multiplayer mode.
    #[cfg(not(feature = "samp-only"))]
    omp_amx_exports: Option<usize>,
    /// Pointer to the Open Multiplayer server's `ICore`, stored in `on_load`.
    #[cfg(not(feature = "samp-only"))]
    omp_core: Option<NonNull<ICore>>,
    /// Open Multiplayer server component list, stored in `on_init`.
    #[cfg(not(feature = "samp-only"))]
    omp_component_list: Option<NonNull<ServerComponentList>>,
    /// Pawn event handler registered in the `IEventDispatcher` of `IPawnComponent`.
    #[cfg(not(feature = "samp-only"))]
    pawn_event_handler: Option<NonNull<PawnEventHandler>>,
    /// Name of the plugin crate (`CARGO_PKG_NAME` of the crate that invoked
    /// `initialize_plugin!`), used to name the generated Pawn include.
    plugin_name: &'static str,
    /// `CARGO_PKG_VERSION` of the crate that invoked `initialize_plugin!`, for
    /// `{{VERSION}}` in a Pawn include template.
    plugin_version: &'static str,
    /// Pawn callbacks the plugin calls, as `initialize_plugin!` declared them.
    callback_decls: Vec<&'static str>,
    /// Doc comment of each native, in the same order as `native_decls`.
    native_docs: Vec<&'static str>,
    /// Pawn declaration of every registered native, in the order the plugin
    /// listed them. Feeds [`crate::plugin::pawn_include`]; empty until the
    /// entry point stores them.
    native_decls: Vec<&'static str>,
    /// Natives to register on the AMX in native Open Multiplayer mode (via `pawn_on_amx_load`).
    /// In SA-MP/legacy mode this Vec stays empty — natives are passed via `AmxLoad()`.
    #[cfg(not(feature = "samp-only"))]
    omp_natives: Vec<AMX_NATIVE_INFO>,
    /// AMXs that arrived via `on_amx_load` before `on_ready` (without `getAmxFunctions`
    /// available). Processed in `on_ready` when the `fn_table` is stored.
    #[cfg(not(feature = "samp-only"))]
    omp_pending_amx: Vec<*mut AMX>,
    /// Timer created via `ITimersComponent` to deliver `on_tick` in Open
    /// Multiplayer mode. Stored so `omp_cleanup` can kill it on shutdown.
    #[cfg(not(feature = "samp-only"))]
    omp_tick_timer: Option<NonNull<ITimer>>,
    /// Tick handler (heap allocated). Released in the timer's `free` callback.
    #[cfg(not(feature = "samp-only"))]
    omp_tick_handler: Option<NonNull<TimerTimeOutHandler>>,
    /// Leaked, so a `&Amx` handed out by [`crate::amx::get`] stays valid
    /// however the list changes: a public called through it may load or
    /// unload scripts. Eight bytes per script load, never reclaimed.
    amx_list: Vec<(AmxIdent, &'static Amx)>,
    /// `#[event]` handlers registered at init via `register_events`. Empty when
    /// the plugin uses no events — the `amx_Exec` detour is then never installed.
    events: Vec<EventInfo>,
    /// Per-AMX resolution of the registered events: for each script, the
    /// handlers of each public, indexed by the public's index. Read by the
    /// `amx_Exec` detour on every public the server runs, so the lookup is a
    /// scan of the few loaded scripts and an index — no hashing — and handing
    /// out a list clones an `Rc`, not the list. Filled on `on_amx_load`,
    /// pruned on `on_amx_unload`.
    resolved_events: Vec<(AmxIdent, EventTable)>,
    /// `(amx, public index)` pairs being dispatched right now, innermost last:
    /// a handler re-entering the same public runs it without dispatching
    /// again. Rarely more than one or two deep.
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    dispatching: Vec<(AmxIdent, i32)>,
    logger_enabled: bool,
}

pub struct Runtime {
    inner: UnsafeCell<RuntimeInner>,
    /// Set while [`Runtime::with`] runs, to catch re-entry in debug builds.
    busy: std::cell::Cell<bool>,
}

// SAFETY: SA-MP and Open Multiplayer servers are single-threaded — every access to the
// `Runtime` happens via callbacks on the main thread. The impls here are a
// formality to satisfy the `AtomicPtr<Runtime>`.
unsafe impl Sync for Runtime {}
unsafe impl Send for Runtime {}

impl Runtime {
    /// Mutable access to the inner state via [`UnsafeCell`].
    ///
    /// # Safety
    /// Single-threaded server — concurrency does not happen. `UnsafeCell` is
    /// the canonical Rust path for shared mutation in this regime.
    ///
    /// The `&mut` lives only inside `f`, so two of them never overlap — which
    /// handing one out from `&self` could not guarantee. `f` must not call back
    /// into the `Runtime`; `busy` catches it in debug builds.
    #[inline]
    fn with<R>(&self, f: impl FnOnce(&mut RuntimeInner) -> R) -> R {
        debug_assert!(!self.busy.replace(true), "re-entered Runtime::with");
        // SAFETY: single-threaded (see above), and no other `&mut` is alive:
        // every access goes through here and `f` does not re-enter.
        let result = f(unsafe { &mut *self.inner.get() });
        self.busy.set(false);
        result
    }

    pub fn initialize() -> &'static Runtime {
        let _ = MAIN_THREAD.set(std::thread::current().id());
        let inner = RuntimeInner {
            plugin: None,
            plugin_type: None,
            tick_config: None,
            last_tick_at: None,
            server_exports: std::ptr::null(),
            #[cfg(not(feature = "samp-only"))]
            omp_amx_exports: None,
            #[cfg(not(feature = "samp-only"))]
            omp_core: None,
            #[cfg(not(feature = "samp-only"))]
            omp_component_list: None,
            #[cfg(not(feature = "samp-only"))]
            pawn_event_handler: None,
            plugin_name: "plugin",
            plugin_version: "0.0.0",
            callback_decls: Vec::new(),
            native_docs: Vec::new(),
            native_decls: Vec::new(),
            #[cfg(not(feature = "samp-only"))]
            omp_natives: Vec::new(),
            #[cfg(not(feature = "samp-only"))]
            omp_pending_amx: Vec::new(),
            #[cfg(not(feature = "samp-only"))]
            omp_tick_timer: None,
            #[cfg(not(feature = "samp-only"))]
            omp_tick_handler: None,
            amx_list: Vec::new(),
            events: Vec::new(),
            resolved_events: Vec::new(),
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            dispatching: Vec::new(),
            logger_enabled: true,
        };

        let rt = Runtime {
            inner: UnsafeCell::new(inner),
            busy: std::cell::Cell::new(false),
        };

        let boxed = Box::new(rt);

        RUNTIME.store(Box::into_raw(boxed), Ordering::Release);

        Runtime::get()
    }

    pub fn post_initialize(&self) {
        if !self.with(|inner| inner.logger_enabled) {
            return;
        }

        let logger = crate::plugin::logger();
        let _ = logger.apply();
    }

    #[inline]
    pub fn amx_exports(&self) -> usize {
        let (server_exports, omp_exports) = self.with(|inner| {
            #[cfg(not(feature = "samp-only"))]
            let omp = inner.omp_amx_exports;
            #[cfg(feature = "samp-only")]
            let omp: Option<usize> = None;
            (inner.server_exports, omp)
        });

        // Native Open Multiplayer mode: exports obtained via IPawnComponent::getAmxFunctions()
        if let Some(exports) = omp_exports {
            return exports;
        }

        // SA-MP mode: exports obtained via server_data passed in Load()
        if server_exports.is_null() {
            // Native Open Multiplayer without an AMX table available (on_init failed or has not been called yet).
            return 0;
        }
        unsafe { server_exports.offset(ServerData::AmxExports.into()).read() }
    }

    /// The server's `logprintf`, when there is one.
    ///
    /// `None` under native Open Multiplayer: that server never passes the
    /// SA-MP `ppData` table, so there is no `logprintf` to hand out — output
    /// goes through `ICore`'s logger instead. Use [`Runtime::log`], which picks
    /// the right one for the running mode.
    #[inline]
    #[must_use]
    /// `true` once the server has handed over its log: `logprintf` in SA-MP's
    /// `Load`, `ICore` in open.mp's `onLoad`.
    pub fn has_server_log(&self) -> bool {
        #[cfg(not(feature = "samp-only"))]
        if self.omp_core().is_some() {
            return true;
        }
        self.try_logger().is_some()
    }

    pub fn try_logger(&self) -> Option<Logprintf> {
        let server_exports = self.with(|inner| inner.server_exports);
        if server_exports.is_null() {
            return None;
        }
        Some(unsafe {
            server_exports
                .offset(ServerData::Logprintf.into())
                .cast::<Logprintf>()
                .read()
        })
    }

    pub fn disable_default_logger(&self) {
        self.with(|inner| inner.logger_enabled = false);
    }

    /// Default SDK log routing:
    ///
    /// - **SA-MP**: uses the server's `logprintf` (console + log file configured
    ///   by SA-MP).
    /// - **native Open Multiplayer**: uses `ICore::logLn(Message, ...)` — writes to the console and
    ///   to the log file Open Multiplayer has configured, with timestamp + `[Info]` level.
    ///   Equivalent to SA-MP's `logprintf` in terms of destination. If `ICore` is not
    ///   yet available (before `on_load`), falls back to `eprintln!`.
    ///
    /// The file destination is decided by the server — nothing hardcoded here.
    ///
    /// No SDK prefix. To customize (different level, format, separate file,
    /// etc), use `samp::plugin::logger()` in `on_load` and configure a `fern::Dispatch` —
    /// the `log` crate level is mapped to Open Multiplayer's `LogLevel` automatically.
    pub fn log<T: std::fmt::Display>(&self, message: T) {
        // SA-MP mode: routes via the server's logprintf.
        if let Some(log_fn) = self.try_logger() {
            let msg = format!("{message}");
            if let Ok(cstr) = CString::new(msg) {
                log_fn(cstr.as_ptr());
            }
            return;
        }

        // Native Open Multiplayer mode: routes via ICore::logLnU8 (the server's UTF-8 pipeline).
        // Rust strings are already UTF-8 — we always use the U8 variant, ensuring that accents
        // and non-ASCII characters pass through correctly regardless of the console locale.
        #[cfg(not(feature = "samp-only"))]
        if let Some(core) = self.omp_core() {
            let msg = format!("{message}");
            if unsafe {
                samp_sdk::omp::core_log_ln_u8(core, samp_sdk::omp::LogLevel::Message, &msg)
            } {
                return;
            }
        }

        // Fallback: stderr (in case the plugin logs before on_load or ICore is unavailable).
        eprintln!("{message}");
    }

    /// Logs with a specific level on the Open Multiplayer server via `ICore::logLnU8`.
    /// In SA-MP mode the level is ignored and the message goes through `logprintf`.
    ///
    /// Available only when the `samp-only` feature is disabled — without Open Multiplayer,
    /// there is no channel that uses `LogLevel`. In pure `samp-only` use `log()`.
    #[cfg(not(feature = "samp-only"))]
    pub fn log_level<T: std::fmt::Display>(&self, level: samp_sdk::omp::LogLevel, message: T) {
        if self.with(|inner| inner.server_exports.is_null()) {
            if let Some(core) = self.omp_core() {
                let msg = format!("{message}");
                if unsafe { samp_sdk::omp::core_log_ln_u8(core, level, &msg) } {
                    return;
                }
            }
            eprintln!("{message}");
            return;
        }
        // SA-MP mode: falls back to the standard log (no level).
        self.log(message);
    }

    /// Inserts an AMX in the runtime and returns a reference to the freshly inserted one.
    ///
    /// Push on `Vec` always succeeds (until OOM); the freshly pushed slot always
    /// exists — hence the return by value without `Option`.
    pub fn insert_amx(&self, amx: *mut AMX) -> &'static Amx {
        let ident = AmxIdent::from(amx);
        let amx: &'static Amx = Box::leak(Box::new(Amx::new(amx, self.amx_exports())));
        self.with(|inner| inner.amx_list.push((ident, amx)));
        amx
    }

    pub fn remove_amx(&self, amx: *mut AMX) -> Option<&'static Amx> {
        let ident = AmxIdent::from(amx);
        self.with(|inner| {
            let list = &mut inner.amx_list;
            list.iter()
                .position(|(k, _)| *k == ident)
                .map(|pos| list.swap_remove(pos).1)
        })
    }

    /// The registered script with this identity.
    pub fn find_amx(&self, ident: AmxIdent) -> Option<&'static Amx> {
        self.with(|inner| {
            inner
                .amx_list
                .iter()
                .find(|(k, _)| *k == ident)
                .map(|(_, amx)| *amx)
        })
    }

    /// Identities of the registered scripts, in load order.
    pub fn amx_idents(&self) -> Vec<AmxIdent> {
        self.with(|inner| inner.amx_list.iter().map(|(k, _)| *k).collect())
    }

    /// How many scripts are registered.
    pub fn amx_count(&self) -> usize {
        self.with(|inner| inner.amx_list.len())
    }

    pub fn supports(&self) -> Supports {
        let mut supports = Supports::VERSION | Supports::AMX_NATIVES;

        if self.tick_enabled_for_sa_mp() {
            supports.insert(Supports::PROCESS_TICK);
        }

        supports
    }

    pub fn set_plugin<T>(&self, plugin: T)
    where
        T: SampPlugin + 'static,
    {
        let boxed = Box::new(plugin);
        self.with(|inner| {
            inner.plugin_type = Some(std::any::TypeId::of::<T>());
            inner.plugin = NonNull::new(Box::into_raw(boxed));
        });
    }

    pub fn set_server_exports(&self, exports: *const usize) {
        self.with(|inner| inner.server_exports = exports);
    }

    /// Stores the [`TickConfig`] requested by the plugin. Called by
    /// `samp::plugin::enable_tick` / `enable_tick_with` in the constructor.
    pub fn set_tick_config(&self, config: TickConfig) {
        self.with(|inner| inner.tick_config = Some(config));
    }

    /// `Some` only after the plugin opted in via `enable_tick*`.
    #[inline]
    pub fn tick_config(&self) -> Option<TickConfig> {
        self.with(|inner| inner.tick_config)
    }

    /// True iff the plugin opted in to the tick **and** allowed SA-MP
    /// delivery. Used by `Supports()` to decide whether to advertise
    /// `Supports::PROCESS_TICK`.
    #[inline]
    pub fn tick_enabled_for_sa_mp(&self) -> bool {
        self.tick_config().is_some_and(|c| c.sa_mp)
    }

    /// Open Multiplayer timer interval, or `None` if the tick is disabled
    /// on that server. Used by `interlayer::omp_on_ready` to decide whether
    /// to create the `ITimersComponent` timer and at which interval.
    #[cfg(not(feature = "samp-only"))]
    #[inline]
    pub fn omp_tick_interval(&self) -> Option<Duration> {
        self.tick_config().filter(|c| c.omp).map(|c| c.omp_interval)
    }

    /// Records the current instant as the latest tick dispatch and returns
    /// the elapsed time since the previous one (zero on the first call).
    pub fn record_tick(&self) -> Duration {
        let now = Instant::now();
        let prev = self.with(|inner| inner.last_tick_at.replace(now));
        prev.map_or(Duration::ZERO, |t| now.duration_since(t))
    }

    #[inline]
    pub fn get() -> &'static Runtime {
        let ptr = RUNTIME.load(Ordering::Acquire);
        assert!(
            !ptr.is_null(),
            "Runtime::get() called before Runtime::initialize()"
        );
        unsafe { &*ptr }
    }

    /// Non-panicking variant of [`get`]. Used by callers that can
    /// reasonably be invoked before [`initialize`] — typically env-var
    /// parsing that happens at config-build time, before the plugin's
    /// `Load`/`on_load` runs.
    ///
    /// [`get`]: Self::get
    /// [`initialize`]: Self::initialize
    #[inline]
    pub fn try_get() -> Option<&'static Runtime> {
        let ptr = RUNTIME.load(Ordering::Acquire);
        if ptr.is_null() {
            None
        } else {
            Some(unsafe { &*ptr })
        }
    }

    #[inline]
    pub fn plugin() -> &'static mut dyn SampPlugin {
        let plugin = Runtime::get().with(|inner| inner.plugin);
        unsafe {
            plugin
                .expect("Runtime::plugin() called before set_plugin()")
                .as_mut()
        }
    }

    /// The plugin as `&mut T`, or `None` when no plugin is set or `T` is not the
    /// type it was created as.
    ///
    /// The caller is responsible for there being no other borrow alive; that is
    /// what [`crate::plugin::with_instance`] establishes before calling here.
    #[inline]
    pub fn plugin_as<T: SampPlugin + 'static>() -> Option<&'static mut T> {
        let (plugin, plugin_type) = Runtime::get().with(|inner| (inner.plugin, inner.plugin_type));
        if plugin_type != Some(std::any::TypeId::of::<T>()) {
            return None;
        }
        plugin.map(|ptr| unsafe { &mut *ptr.cast::<T>().as_ptr() })
    }

    /// The name of the concrete plugin type, for a diagnostic that says which
    /// type was expected. Empty before the plugin is set.
    #[inline]
    pub fn plugin_is_set() -> bool {
        Runtime::try_get().is_some_and(|rt| rt.with(|inner| inner.plugin.is_some()))
    }

    /// [`Self::plugin_cast`] without the panic, for a caller the server does not
    /// order: a native another plugin may call before this one has loaded.
    #[inline]
    pub fn try_plugin_cast<T: SampPlugin>() -> Option<NonNull<T>> {
        Runtime::try_get()?
            .with(|inner| inner.plugin)
            .map(NonNull::cast)
    }

    #[inline]
    pub fn plugin_cast<T: SampPlugin>() -> NonNull<T> {
        Runtime::get()
            .with(|inner| inner.plugin)
            .expect("Runtime::plugin_cast() called before set_plugin()")
            .cast()
    }

    // -----------------------------------------------------------------------
    // `#[event]` support — callback interception registry.
    // -----------------------------------------------------------------------

    /// Appends the `#[event]` handlers declared in `initialize_plugin!`. Called
    /// once at init (SA-MP `Load` / Open Multiplayer `ComponentEntryPoint`).
    pub fn register_events(&self, mut events: Vec<EventInfo>) {
        self.with(|inner| inner.events.append(&mut events));
    }

    /// True when at least one `#[event]` handler was registered — the gate that
    /// decides whether the `amx_Exec` detour is ever installed.
    #[inline]
    pub fn has_events(&self) -> bool {
        self.with(|inner| !inner.events.is_empty())
    }

    /// Snapshot of the registered events, for per-AMX resolution.
    pub fn events_snapshot(&self) -> Vec<EventInfo> {
        self.with(|inner| inner.events.clone())
    }

    /// Stores the handlers resolved for an AMX, replacing any earlier
    /// resolution of the same script.
    pub fn set_resolved_events(&self, ident: AmxIdent, table: EventTable) {
        self.remove_resolved_events(ident);
        if !table.is_empty() {
            self.with(|inner| inner.resolved_events.push((ident, table)));
        }
    }

    /// Handlers registered for a given `(amx, public index)` pair, in
    /// registration order; `None` when the public carries no event — the
    /// common case on the `amx_Exec` hot path.
    ///
    /// Only the `amx_Exec` dispatcher consumes this, and that path exists on
    /// x86/x86_64 alone (the detour library targets no other arch), so the
    /// method is compiled only there — it has no caller elsewhere.
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    pub fn resolved_handlers(
        &self,
        ident: AmxIdent,
        index: i32,
    ) -> Option<std::rc::Rc<[crate::events::EventHandler]>> {
        let index = usize::try_from(index).ok()?;
        self.with(|inner| {
            let (_, table) = inner
                .resolved_events
                .iter()
                .find(|(owner, _)| *owner == ident)?;
            table.get(index)?.clone()
        })
    }

    /// Drops every resolved handler bound to an AMX. Called on `on_amx_unload`,
    /// and also before re-resolving an AMX so a second `on_amx_load` for the
    /// same script cannot register duplicate handlers.
    pub fn remove_resolved_events(&self, ident: AmxIdent) {
        self.with(|inner| inner.resolved_events.retain(|(owner, _)| *owner != ident));
    }

    /// Marks `(amx, index)` as being dispatched. `false` when it already is —
    /// a handler re-entered the same public.
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    pub fn enter_dispatch(&self, ident: AmxIdent, index: i32) -> bool {
        self.with(|inner| {
            if inner.dispatching.contains(&(ident, index)) {
                return false;
            }
            inner.dispatching.push((ident, index));
            true
        })
    }

    /// Ends the dispatch [`enter_dispatch`](Self::enter_dispatch) began.
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    pub fn leave_dispatch(&self, ident: AmxIdent, index: i32) {
        self.with(|inner| {
            let dispatching = &mut inner.dispatching;
            if let Some(at) = dispatching.iter().rposition(|key| *key == (ident, index)) {
                dispatching.remove(at);
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Native Open Multiplayer state — available only when `samp-only` is disabled.
// Grouped in a separate `impl` to avoid repeating `#[cfg(...)]` per method.
// ---------------------------------------------------------------------------

#[cfg(not(feature = "samp-only"))]
impl Runtime {
    /// Sets the AMX function table obtained from `IPawnComponent` (native Open Multiplayer mode).
    pub fn set_omp_amx_exports(&self, exports: usize) {
        self.with(|inner| inner.omp_amx_exports = Some(exports));
    }

    /// Indicates whether we already have `getAmxFunctions()` stored — that is, whether `on_ready`
    /// has already been called and native registration can proceed immediately.
    pub fn omp_has_amx_exports(&self) -> bool {
        self.with(|inner| inner.omp_amx_exports.is_some())
    }

    /// Stores the `ICore*` pointer received in `onLoad` (native Open Multiplayer mode).
    pub fn set_omp_core(&self, core: *mut ICore) {
        self.with(|inner| inner.omp_core = NonNull::new(core));
    }

    /// Returns the Open Multiplayer server's `ICore*` pointer, if available.
    pub fn omp_core(&self) -> Option<*mut ICore> {
        self.with(|inner| inner.omp_core).map(NonNull::as_ptr)
    }

    /// Stores the component list received in `onInit` (native Open Multiplayer mode).
    pub fn set_omp_component_list(&self, list: *mut ServerComponentList) {
        self.with(|inner| inner.omp_component_list = NonNull::new(list));
    }

    /// Returns the server's component list, if already received in `onInit`.
    pub fn omp_component_list(&self) -> Option<*mut ServerComponentList> {
        self.with(|inner| inner.omp_component_list)
            .map(NonNull::as_ptr)
    }

    /// Looks up a component in the Open Multiplayer server list by UID.
    ///
    /// Returns `None` if the list has not been received yet or the component does not exist.
    pub fn omp_query_component(
        &self,
        uid: samp_sdk::omp::types::UID,
    ) -> Option<*mut ServerComponent> {
        let list = self.with(|inner| inner.omp_component_list)?.as_ptr();
        let ptr = unsafe { samp_sdk::omp::server::query_component(list, uid) };
        if ptr.is_null() { None } else { Some(ptr) }
    }

    /// Stores the Pawn event handler (keeps it alive for as long as the plugin exists).
    pub fn set_pawn_event_handler(&self, handler: *mut PawnEventHandler) {
        self.with(|inner| inner.pawn_event_handler = NonNull::new(handler));
    }

    /// Removes and returns the stored Pawn event handler, or `None` if there was none.
    ///
    /// Used in `omp_cleanup` to unregister the handler from the dispatcher before shutdown.
    pub fn take_pawn_event_handler(&self) -> Option<*mut PawnEventHandler> {
        self.with(|inner| inner.pawn_event_handler.take())
            .map(NonNull::as_ptr)
    }

    /// Stores the list of natives to register on the AMX in native Open Multiplayer mode.
    ///
    /// Called by the generated `ComponentEntryPoint` before registering the `PawnEventHandler`,
    /// ensuring natives are available when `pawn_on_amx_load` fires.
    pub fn set_omp_natives(&self, natives: Vec<AMX_NATIVE_INFO>) {
        self.with(|inner| inner.omp_natives = natives);
    }

    /// Returns the list of natives to register on the AMX in native Open Multiplayer mode.
    pub fn omp_natives(&self) -> Vec<AMX_NATIVE_INFO> {
        self.with(|inner| inner.omp_natives.clone())
    }

    /// Enqueues an AMX that arrived via `on_amx_load` before `on_ready`.
    /// It will be processed when `on_ready` stores the `fn_table`.
    pub fn enqueue_pending_amx(&self, amx: *mut AMX) {
        self.with(|inner| inner.omp_pending_amx.push(amx));
    }

    /// Drains the pending AMX queue. Called in `on_ready` after `set_omp_amx_exports`.
    pub fn take_pending_amx(&self) -> Vec<*mut AMX> {
        self.with(|inner| std::mem::take(&mut inner.omp_pending_amx))
    }

    /// Stores references to the timer/handler created in `on_ready` for the tick abstraction.
    pub fn set_omp_tick(&self, timer: *mut ITimer, handler: *mut TimerTimeOutHandler) {
        self.with(|inner| {
            inner.omp_tick_timer = NonNull::new(timer);
            inner.omp_tick_handler = NonNull::new(handler);
        });
    }

    /// Returns and clears the timer pointer (for `kill` on shutdown).
    pub fn take_omp_tick_timer(&self) -> Option<*mut ITimer> {
        self.with(|inner| inner.omp_tick_timer.take())
            .map(NonNull::as_ptr)
    }

    /// Returns and clears the timer handler (in case the `free` callback does not fire and
    /// we need to release manually).
    pub fn take_omp_tick_handler(&self) -> Option<*mut TimerTimeOutHandler> {
        self.with(|inner| inner.omp_tick_handler.take())
            .map(NonNull::as_ptr)
    }
}

// ---------------------------------------------------------------------------
// What the plugin declared about itself — natives, callbacks, version. Needed
// in every mode: the Pawn include is written from it on SA-MP too.
// ---------------------------------------------------------------------------

impl Runtime {
    /// Stores the plugin crate name and the Pawn declaration of each native,
    /// for writing the `.inc`.
    pub fn set_native_decls(&self, plugin_name: &'static str, decls: Vec<&'static str>) {
        self.with(|inner| {
            inner.plugin_name = plugin_name;
            inner.native_decls = decls;
        });
    }

    /// Name of the plugin crate.
    #[must_use]
    pub fn plugin_name(&self) -> &'static str {
        self.with(|inner| inner.plugin_name)
    }

    /// Pawn declaration of every registered native.
    #[must_use]
    /// Version of the plugin crate, as `initialize_plugin!` recorded it.
    pub fn plugin_version(&self) -> &'static str {
        self.with(|inner| inner.plugin_version)
    }

    /// The Pawn callbacks the plugin declared it calls.
    pub fn callback_decls(&self) -> Vec<&'static str> {
        self.with(|inner| inner.callback_decls.clone())
    }

    /// Doc comment of each native, aligned with [`Self::native_decls`].
    pub fn native_docs(&self) -> Vec<&'static str> {
        self.with(|inner| inner.native_docs.clone())
    }

    /// Records those docs. Called once from the entry points.
    pub fn set_native_docs(&self, docs: Vec<&'static str>) {
        self.with(|inner| inner.native_docs = docs);
    }

    /// Records those callbacks. Called once from the entry points.
    pub fn set_callback_decls(&self, decls: Vec<&'static str>) {
        self.with(|inner| inner.callback_decls = decls);
    }

    /// Records the plugin crate's version. Called once from the entry points.
    pub fn set_plugin_version(&self, version: &'static str) {
        self.with(|inner| inner.plugin_version = version);
    }

    pub fn native_decls(&self) -> Vec<&'static str> {
        self.with(|inner| inner.native_decls.clone())
    }
}
