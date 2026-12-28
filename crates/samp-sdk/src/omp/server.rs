//! Vtables for objects managed by the Open Multiplayer server.
//!
//! The vtable indices and signatures were derived from the public
//! specification of the Open Multiplayer SDK (<https://github.com/openmultiplayer/open.mp-sdk>).
//! No SDK code was copied.
//!
//! Unlike `component.rs` (where WE implement the vtable), here we define
//! vtables for objects created by the SERVER so we can call methods on
//! them from Rust.
//!
//! ## Indices per ABI
//!
//! **Itanium ABI** — two destructor slots (D1 + D0) interleaved after the
//! virtuals of each base class, in declaration order.
//!
//! **MSVC ABI** — a single destructor (scalar deleting) at the end of the
//! virtuals of the class that declared it (e.g. `~IExtensible` at slot [4],
//! after `removeExtension`).
//!
//! The practical difference is that on MSVC the vtable is 1 slot smaller per
//! destructor (no separate D0 slot), which shifts all subsequent methods.

use crate::raw::types::AMX;

use super::events::PawnEventHandler;
use super::types::UID;
use super::vtable::{opaque, vtable_slot_ptr};

/// Number of AMX functions exported by `IPawnComponent` (`NUM_AMX_FUNCS` in the SDK).
pub const NUM_AMX_FUNCS: usize = 52;

/// UID of the Open Multiplayer Pawn component (`PawnComponent_UID` in the SDK).
pub const PAWN_COMPONENT_UID: UID = 0x7890_6cd9_f19c_36a6;

// ---------------------------------------------------------------------------
// IComponentList — list of loaded components (server-owned object)
// ---------------------------------------------------------------------------
//
// Inheritance: IComponentList : public IExtensible
//
// Primary vtable (Itanium ABI):
//   [0-3] IExtensible (get/add/remove/remove)
//   [4]   ~destructor D1
//   [5]   ~destructor D0
//   [6]   IComponentList::queryComponent(UID) -> IComponent*
//
// Primary vtable (MSVC ABI):
//   [0-3] IExtensible (get/add/remove/remove)
//   [4]   ~destructor (single scalar deleting)
//   [5]   IComponentList::queryComponent(UID) -> IComponent*

/// Opaque handle for the server's `IComponentList*`.
#[repr(C)]
pub struct ServerComponentList {
    vtable: *const ServerComponentListVTable,
}

// IComponentList vtable layout — only the count of opaque destructor slots
// differs (Itanium: D1+D0 = 2 slots; MSVC: single scalar deleting = 1 slot).
// The calling convention also differs (Itanium "C" vs MSVC "thiscall").
//
// Opaque slots (in order):
//   [0] IExtensible::getExtension
//   [1] IExtensible::addExtension
//   [2] IExtensible::removeExtension(ptr)
//   [3] IExtensible::removeExtension(uid)
//   [4] ~destructor (D1 on Itanium, scalar deleting on MSVC)
//   [5] ~destructor D0 (Itanium-only — does not exist on MSVC)
//
// Useful slot:
//   [6 Itanium / 5 MSVC] queryComponent
#[cfg(not(target_env = "msvc"))]
type QueryComponentFn = unsafe extern "C" fn(*mut ServerComponentList, UID) -> *mut ServerComponent;
#[cfg(target_env = "msvc")]
type QueryComponentFn =
    unsafe extern "thiscall" fn(*mut ServerComponentList, UID) -> *mut ServerComponent;

slots! {
    COMPONENT_LIST_PREFIX_SLOTS: usize = 6, 5;
}

#[repr(C)]
struct ServerComponentListVTable {
    _prefix: [*const (); COMPONENT_LIST_PREFIX_SLOTS],
    query_component: QueryComponentFn,
}

/// Opaque handle for the `IComponent*` returned by queryComponent.
#[repr(C)]
pub struct ServerComponent {
    vtable: *const (),
}

/// Queries a component by UID in the list provided by the server.
///
/// # Safety
/// `list` must be a valid pointer to an Open Multiplayer server `IComponentList`.
pub unsafe fn query_component(list: *mut ServerComponentList, uid: UID) -> *mut ServerComponent {
    unsafe { ((*(*list).vtable).query_component)(list, uid) }
}

// ---------------------------------------------------------------------------
// IPawnComponent — access to the PAWN/AMX subsystem (server-owned object)
// ---------------------------------------------------------------------------
//
// Inheritance: IPawnComponent : public IComponent : public IExtensible, IUIDProvider
//
// Primary vtable (Itanium ABI) — confirmed by runtime dump (Open Multiplayer 1.5.8):
//   [0-4]  IExtensible + server-internal slots
//   [5]    ~PawnComponent D1
//   [6]    ~PawnComponent D0 (deleting)
//   [7]    componentName
//   [8]    (unknown)
//   [9]    componentVersion
//   [10]   onLoad
//   [11]   (unknown)
//   [12]   onReady
//   [13]   onFree
//   [14]   (unknown)
//   [15]   free
//   [16]   reset
//   [17]   (unknown)
//   [18]   IPawnComponent::getEventDispatcher  <- confirmed at runtime
//   [19]   IPawnComponent::getAmxFunctions     <- confirmed at runtime
//
// Primary vtable (MSVC ABI):
//   [0-3]  IExtensible (get/add/remove/remove)
//   [4]    ~destructor (single scalar deleting)
//   [5-15] IComponent (supportedVersion..reset)
//   [16]   IPawnComponent::getEventDispatcher
//   [17]   IPawnComponent::getAmxFunctions

/// Opaque handle for the server's `IPawnComponent*`.
#[repr(C)]
pub struct ServerPawnComponent {
    vtable: *const ServerPawnComponentVTable,
    // IUIDProvider secondary vtable — we do not access it directly
    _uid_vtable: *const (),
}

// IPawnComponent vtable layout — useful slots ([18-19] Itanium / [16-17] MSVC)
// and shared trailing opaques. The prefix difference comes from how each ABI
// emits destructors (Itanium D1+D0 + unknown slots confirmed in the dump).
//
// Opaque prefix slots (Itanium ABI, 18 slots — confirmed by runtime dump):
//   [0-4]   IExtensible (4 methods + 1 unknown slot)
//   [5]     ~PawnComponent D1
//   [6]     ~PawnComponent D0 (deleting)
//   [7]     componentName
//   [8]     (unknown)
//   [9]     componentVersion
//   [10]    onLoad
//   [11]    (unknown)
//   [12]    onReady
//   [13]    onFree
//   [14]    (unknown)
//   [15]    free
//   [16]    reset
//   [17]    (unknown)
//
// Opaque prefix slots (MSVC ABI, 16 slots):
//   [0-3]   IExtensible (get/add/removeExt(ptr)/removeExt(uid))
//   [4]     ~destructor (single scalar deleting)
//   [5-15]  IComponent (supportedVersion, componentName, componentType,
//           componentVersion, onLoad, onInit, onReady, onFree,
//           provideConfiguration, free, reset)
//
// Useful slots (in both):
//   [18-19 Itanium / 16-17 MSVC] getEventDispatcher, getAmxFunctions
//
// Trailing opaques (4 slots, identical in both ABIs):
//   getScript(const), getScript(mut), mainScript, sideScripts
#[cfg(not(target_env = "msvc"))]
type GetEventDispatcherFn =
    unsafe extern "C" fn(*mut ServerPawnComponent) -> *mut IEventDispatcherPawn;
#[cfg(target_env = "msvc")]
type GetEventDispatcherFn =
    unsafe extern "thiscall" fn(*mut ServerPawnComponent) -> *mut IEventDispatcherPawn;

#[cfg(not(target_env = "msvc"))]
type GetAmxFunctionsFn =
    unsafe extern "C" fn(*const ServerPawnComponent) -> *const AmxFunctionTable;
#[cfg(target_env = "msvc")]
type GetAmxFunctionsFn =
    unsafe extern "thiscall" fn(*const ServerPawnComponent) -> *const AmxFunctionTable;

slots! {
    PAWN_COMPONENT_PREFIX_SLOTS: usize = 18, 16;
}

#[repr(C)]
struct ServerPawnComponentVTable {
    _prefix: [*const (); PAWN_COMPONENT_PREFIX_SLOTS],
    get_event_dispatcher: GetEventDispatcherFn,
    get_amx_functions: GetAmxFunctionsFn,
    // Trailing opaques common to both ABIs.
    _get_script_const: *const (),
    _get_script_mut: *const (),
    _main_script: *const (),
    _side_scripts: *const (),
}

/// Table of 52 AMX function pointers (`StaticArray<void*, NUM_AMX_FUNCS>`).
pub type AmxFunctionTable = [*mut (); NUM_AMX_FUNCS];

// ---------------------------------------------------------------------------
// IPawnScript — opaque handle; we only use GetAMX() at index [57]
// ---------------------------------------------------------------------------
//
// IPawnScript does not declare a virtual destructor.
// Methods [0..56] are opaque; [57] is GetAMX().
// Index 57 is identical on Itanium and MSVC (no virtual destructor = no shift).

opaque! {
    /// Opaque handle for the server's `IPawnScript*`.
    pub IPawnScript;
}

/// `IPawnScript::GetAMX()`: slot [57] on both ABIs, the interface having no
/// virtual destructor to shift it.
const SLOT_PAWN_SCRIPT_GET_AMX: usize = 57;

#[cfg(not(target_env = "msvc"))]
type GetAmxFn = unsafe extern "C" fn(*mut IPawnScript) -> *mut AMX;
#[cfg(target_env = "msvc")]
type GetAmxFn = unsafe extern "thiscall" fn(*mut IPawnScript) -> *mut AMX;

/// Extracts the `AMX*` pointer from an `IPawnScript*`; null when the script,
/// its vtable or the slot is null.
///
/// # Safety
/// `script` must be null or a valid pointer to an Open Multiplayer server
/// `IPawnScript`.
pub unsafe fn get_amx_from_script(script: *mut IPawnScript) -> *mut AMX {
    match unsafe { vtable_slot_ptr(script.cast(), SLOT_PAWN_SCRIPT_GET_AMX) } {
        Some(f_ptr) => {
            // SAFETY: the slot holds `GetAMX`, of this signature on this ABI.
            let call: GetAmxFn = unsafe { std::mem::transmute(f_ptr) };
            unsafe { call(script) }
        }
        None => std::ptr::null_mut(),
    }
}

// ---------------------------------------------------------------------------
// IEventDispatcher<PawnEventHandler> — server-side vtable
// ---------------------------------------------------------------------------
//
// IEventDispatcher<T> does not declare a virtual destructor.
// Vtable:
//   [0] addEventHandler(handler*, priority: i8) -> bool
//   [1] removeEventHandler(handler*) -> bool
//   [2] hasEventHandler (unused)
//   [3] count (unused)
//
// No virtual destructor = no shift between Itanium and MSVC.
// Only the calling convention differs.

/// Opaque handle for the server's `IEventDispatcher<PawnEventHandler>*`.
#[repr(C)]
pub struct IEventDispatcherPawn {
    vtable: *const IEventDispatcherPawnVTable,
}

// IEventDispatcher<T> does not declare a virtual destructor — identical layout
// on both ABIs. Slots [0..3]: addEventHandler, removeEventHandler,
// hasEventHandler, count. Only the first two are used; only the calling
// convention differs.
#[cfg(not(target_env = "msvc"))]
type AddEventHandlerFn =
    unsafe extern "C" fn(*mut IEventDispatcherPawn, *mut PawnEventHandler, i8) -> bool;
#[cfg(target_env = "msvc")]
type AddEventHandlerFn =
    unsafe extern "thiscall" fn(*mut IEventDispatcherPawn, *mut PawnEventHandler, i8) -> bool;

#[cfg(not(target_env = "msvc"))]
type RemoveEventHandlerFn =
    unsafe extern "C" fn(*mut IEventDispatcherPawn, *mut PawnEventHandler) -> bool;
#[cfg(target_env = "msvc")]
type RemoveEventHandlerFn =
    unsafe extern "thiscall" fn(*mut IEventDispatcherPawn, *mut PawnEventHandler) -> bool;

#[repr(C)]
struct IEventDispatcherPawnVTable {
    add_event_handler: AddEventHandlerFn,
    remove_event_handler: RemoveEventHandlerFn,
    _has_event_handler: *const (),
    _count: *const (),
}

/// Registers a Pawn event handler in the dispatcher.
///
/// # Safety
/// Both pointers must be valid. `handler` must outlive the dispatcher.
pub unsafe fn add_pawn_event_handler(
    dispatcher: *mut IEventDispatcherPawn,
    handler: *mut PawnEventHandler,
) {
    unsafe { ((*(*dispatcher).vtable).add_event_handler)(dispatcher, handler, 0) };
}

/// Removes a Pawn event handler from the dispatcher.
///
/// # Safety
/// Both pointers must be valid.
pub unsafe fn remove_pawn_event_handler(
    dispatcher: *mut IEventDispatcherPawn,
    handler: *mut PawnEventHandler,
) {
    unsafe { ((*(*dispatcher).vtable).remove_event_handler)(dispatcher, handler) };
}

/// Gets the Pawn event dispatcher from the `IPawnComponent`.
///
/// # Safety
/// `pawn` must be a valid pointer to an Open Multiplayer server `IPawnComponent`.
pub unsafe fn get_pawn_event_dispatcher(pawn: *mut ServerComponent) -> *mut IEventDispatcherPawn {
    let pawn = pawn.cast::<ServerPawnComponent>();
    unsafe { ((*(*pawn).vtable).get_event_dispatcher)(pawn) }
}

/// Gets the pointer to the AMX function table from the `IPawnComponent`.
///
/// # Safety
/// `pawn` must be a valid pointer to an Open Multiplayer server `IPawnComponent`.
pub unsafe fn get_amx_functions(pawn: *mut ServerComponent) -> usize {
    let pawn = pawn as *const ServerPawnComponent;
    let table_ptr = unsafe { ((*(*pawn).vtable).get_amx_functions)(pawn) };
    table_ptr as usize
}

// ---------------------------------------------------------------------------
// PawnComponent — high-level typed wrapper
// ---------------------------------------------------------------------------

use super::component_api::OmpComponentHandle;
use super::vtable::slots;
use std::ptr::NonNull;

/// Typed wrapper for the Open Multiplayer server's `IPawnComponent`.
///
/// Obtained via `samp::plugin::omp_query::<PawnComponent>()`. Exposes the
/// Pawn-specific methods (event dispatcher, AMX functions) in addition to the
/// generic `IComponent` ones (`name()`, `version()` via `component_api`).
#[derive(Debug, Clone, Copy)]
pub struct PawnComponent {
    ptr: NonNull<ServerComponent>,
}

impl OmpComponentHandle for PawnComponent {
    const UID: UID = PAWN_COMPONENT_UID;

    unsafe fn from_raw(ptr: NonNull<ServerComponent>) -> Self {
        Self { ptr }
    }

    fn as_raw(&self) -> NonNull<ServerComponent> {
        self.ptr
    }
}

impl PawnComponent {
    /// Returns the component name — equivalent to `component_name(&self)`.
    #[must_use]
    pub fn name(&self) -> Option<String> {
        super::component_api::component_name(self)
    }

    /// Returns the component version — equivalent to `component_version(&self)`.
    #[must_use]
    pub fn version(&self) -> Option<super::types::SemanticVersion> {
        super::component_api::component_version(self)
    }

    /// Returns the component's `IEventDispatcher<PawnEventHandler>`.
    ///
    /// Use it to register AMX event handlers (load/unload).
    #[must_use]
    pub fn event_dispatcher(&self) -> *mut IEventDispatcherPawn {
        unsafe { get_pawn_event_dispatcher(self.ptr.as_ptr()) }
    }

    /// Returns the AMX function table as `usize` (raw pointer).
    ///
    /// Available only after `on_omp_ready` — before that callback,
    /// `getAmxFunctions()` returns 0 (server behavior).
    #[must_use]
    pub fn amx_functions(&self) -> usize {
        unsafe { get_amx_functions(self.ptr.as_ptr()) }
    }
}

/// `NativeParam::Type`, the kinds of argument `CallNativeArray` takes. The
/// `Ref*` kinds point at C++ `PawnRef<T>` objects, which Rust cannot build,
/// so only the by-value kinds have constructors.
pub mod native_param_type {
    pub const INT: i32 = 0;
    pub const FLOAT: i32 = 1;
    pub const BOOL: i32 = 2;
    pub const STRING: i32 = 3;
    pub const ARRAY_INT: i32 = 4;
    pub const ARRAY_FLOAT: i32 = 5;
}

use super::generated::{NativeParam, NativeParam1};

impl NativeParam {
    fn with(r#type: i32, u1: NativeParam1, array_size: usize) -> Self {
        Self {
            r#type,
            u1,
            array_size,
        }
    }

    /// An `int` argument.
    #[must_use]
    pub fn int(value: i32) -> Self {
        Self::with(native_param_type::INT, NativeParam1 { int_value: value }, 0)
    }

    /// A `Float` argument.
    #[must_use]
    pub fn float(value: f32) -> Self {
        Self::with(
            native_param_type::FLOAT,
            NativeParam1 { float_value: value },
            0,
        )
    }

    /// A `bool` argument.
    #[must_use]
    pub fn bool(value: bool) -> Self {
        Self::with(
            native_param_type::BOOL,
            NativeParam1 { bool_value: value },
            0,
        )
    }

    /// A string argument. The server copies it into the script's heap during
    /// the call, so `value` must outlive the call, not more.
    #[must_use]
    pub fn string(value: &std::ffi::CStr) -> Self {
        Self::with(
            native_param_type::STRING,
            NativeParam1 {
                string_value: value.as_ptr().cast_mut().cast(),
            },
            0,
        )
    }

    /// An array of `int`, copied in for the call; `values` must outlive it.
    #[must_use]
    pub fn int_array(values: &[i32]) -> Self {
        Self::with(
            native_param_type::ARRAY_INT,
            NativeParam1 {
                array_ptr: values.as_ptr().cast_mut().cast(),
            },
            values.len(),
        )
    }

    /// An array of `Float`, copied in for the call; `values` must outlive it.
    #[must_use]
    pub fn float_array(values: &[f32]) -> Self {
        Self::with(
            native_param_type::ARRAY_FLOAT,
            NativeParam1 {
                array_ptr: values.as_ptr().cast_mut().cast(),
            },
            values.len(),
        )
    }
}

/// The script running `amx`, among the main and side scripts — what
/// `IPawnComponent::getScript(AMX*)` gives, which differs from its overload
/// only by `const` and is not generated. Null when no script matches.
///
/// # Safety
///
/// `pawn` must be null or a live `IPawnComponent*`.
pub unsafe fn pawn_script_for_amx(
    pawn: *mut super::generated::IPawnComponent,
    amx: *mut AMX,
) -> *mut IPawnScript {
    if pawn.is_null() || amx.is_null() {
        return std::ptr::null_mut();
    }
    let main = unsafe { super::generated::pawn_main_script(pawn) };
    let side = unsafe { super::generated::pawn_side_scripts(pawn) };
    // SAFETY: the span is the server's live list of side scripts.
    let side = side.map_or(&[][..], |s| unsafe { s.as_slice() });
    std::iter::once(main)
        .chain(side.iter().copied())
        .filter(|s| !s.is_null())
        .find(|&s| unsafe { super::generated::script_get_amx(s) }.cast::<AMX>() == amx)
        .unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pawn_component_uid_is_nonzero() {
        assert_ne!(PAWN_COMPONENT_UID, 0);
    }

    #[test]
    fn pawn_component_uid_matches_known_value() {
        // Value derived from the Open Multiplayer SDK (PawnComponent_UID).
        // If it changes, the vtable indices and the entire Open Multiplayer integration break.
        assert_eq!(PAWN_COMPONENT_UID, 0x7890_6cd9_f19c_36a6);
    }

    #[test]
    fn native_params_carry_their_kind_and_value() {
        let p = NativeParam::int(-7);
        assert_eq!(
            (p.r#type, unsafe { p.u1.int_value }, p.array_size),
            (0, -7, 0)
        );
        let p = NativeParam::float(1.5);
        assert_eq!((p.r#type, unsafe { p.u1.float_value }), (1, 1.5));
        assert_eq!(NativeParam::bool(true).r#type, 2);
        let s = c"hi";
        let p = NativeParam::string(s);
        assert_eq!(
            (p.r#type, unsafe { p.u1.string_value }.cast_const()),
            (3, s.as_ptr())
        );
        let a = [1, 2, 3];
        let p = NativeParam::int_array(&a);
        assert_eq!((p.r#type, p.array_size), (4, 3));
        assert_eq!(NativeParam::float_array(&[0.5]).r#type, 5);
    }

    #[test]
    fn no_script_for_a_null_component_or_amx() {
        let amx = std::ptr::NonNull::<AMX>::dangling().as_ptr();
        assert!(unsafe { pawn_script_for_amx(std::ptr::null_mut(), amx) }.is_null());
    }

    #[test]
    fn num_amx_funcs_is_52() {
        assert_eq!(NUM_AMX_FUNCS, 52);
    }

    #[test]
    fn pawn_component_uid_via_trait_matches_constant() {
        assert_eq!(
            <PawnComponent as OmpComponentHandle>::UID,
            PAWN_COMPONENT_UID
        );
    }

    #[test]
    fn pawn_component_is_copy() {
        // Sanity: the wrapper should be Copy so it can be used freely in closures.
        fn assert_copy<T: Copy>() {}
        assert_copy::<PawnComponent>();
    }

    #[test]
    fn pawn_component_size_is_one_pointer() {
        // Only stores a pointer — no overhead vs `*mut ServerComponent`.
        assert_eq!(
            std::mem::size_of::<PawnComponent>(),
            std::mem::size_of::<*const ()>()
        );
    }
}
