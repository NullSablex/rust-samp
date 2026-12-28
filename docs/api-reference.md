# API reference

Quick reference of the public types, traits, and macros exposed by
`samp`.

## Prelude

```rust
use samp::prelude::*;
```

Re-exports: `Amx`, `AmxExt`, `AmxCell`, `AmxString`, `Buffer`,
`CellConvert`, `Ref`, `UnsizedBuffer`, `AmxResult`, `SampPlugin`.

## Traits

### `SampPlugin`

```rust
pub trait SampPlugin {
    fn on_load(&mut self) {}
    fn on_unload(&mut self) {}
    fn on_amx_load(&mut self, amx: &Amx) {}
    fn on_amx_unload(&mut self, amx: &Amx) {}
    fn on_debug_break(&mut self, amx: &Amx) {}
    fn on_tick(&mut self, ctx: TickContext) {}

    #[cfg(not(feature = "samp-only"))]
    fn on_omp_ready(&mut self) {}
    #[cfg(not(feature = "samp-only"))]
    fn on_component_free(&mut self) {}
}
```

| Method               | Available on              | Description                                                    |
| -------------------- | ------------------------- | -------------------------------------------------------------- |
| `on_load`            | SA-MP / native Open Multiplayer | Server loaded the plugin.                                |
| `on_unload`          | SA-MP / native Open Multiplayer | Server is unloading the plugin.                          |
| `on_amx_load`        | SA-MP / native Open Multiplayer | A Pawn script (`.amx`) was loaded.                       |
| `on_amx_unload`      | SA-MP / native Open Multiplayer | A Pawn script is being unloaded.                         |
| `on_debug_break`     | SA-MP / native Open Multiplayer | VM debug hook fired on a source line. Requires `enable_debug_hook(amx)` and a `-d2`/`-d3` build. See [VM Debugging](vm-debugging.md). |
| `on_tick`            | SA-MP / native Open Multiplayer | Periodic callback. Requires `enable_tick()` / `enable_tick_with(...)`. Cadence is the server's main loop on SA-MP, or the configured `omp_interval` on Open Multiplayer. |
| `on_omp_ready`       | Native Open Multiplayer only | Every Open Multiplayer component initialized.              |
| `on_component_free`  | Native Open Multiplayer only | Some Open Multiplayer component is being released.         |

### `AmxCell<'amx>`

```rust
pub trait AmxCell<'amx>: Sized {
    fn from_raw(_amx: &'amx Amx, _cell: i32) -> AmxResult<Self> { Err(AmxError::General) }
    fn as_cell(&self) -> i32;
}
```

Implementations: `i8`, `u8`, `i16`, `u16`, `i32`, `u32`, `isize`,
`usize`, `f32`, `bool`, `&T`, `&mut T`, plus the SDK types
`AmxString`, `Buffer`, `UnsizedBuffer`, `Ref<T>`.

### `CellConvert`

```rust
pub trait CellConvert: Sized {
    fn from_cell(raw: i32) -> Self;
    fn into_cell(self) -> i32;
}
```

Used by `Buffer::get_as`, `set_as`, `iter_as`. No `&Amx` required.

### `AmxPrimitive` *(`unsafe` marker)*

Marker for types that fit in a single 32-bit cell — bound on
`Ref<T>` / `Buffer::get_as` and friends.

### `AmxExt`

```rust
pub trait AmxExt {
    fn ident(&self) -> AmxIdent;
}
```

## Structs

### `Amx`

| Method                                       | Purpose                                                                |
| -------------------------------------------- | ---------------------------------------------------------------------- |
| `new(ptr, fn_table) -> Amx`                  | Build the wrapper from a raw `*mut AMX` plus the exports table.        |
| `register(natives) -> AmxResult<()>`         | Register a native table via `amx_Register`.                            |
| `exec(idx) -> AmxResult<i32>`                | Execute a function by index.                                           |
| `find_public(name) -> AmxResult<AmxExecIdx>` | Resolve a Pawn `public`.                                               |
| `exec_public_scope(name, body) -> AmxResult<R>` | Call a public inside a managed `Allocator` scope — for **output arrays**. See [exec-public](exec-public.md#output-arrays-exec_public_scope). |
| `find_native(name) -> AmxResult<i32>`        | Resolve a native by name.                                              |
| `call_native(name, &params) -> AmxResult<i32>` | Call another plugin's native (raw cell params). See [exec-public](exec-public.md#calling-another-plugins-native-call_native). |
| `find_pubvar::<T>(name) -> AmxResult<Ref<T>>`| Resolve a `pubvar` (`T: AmxPrimitive`).                                |
| `push(value) -> AmxResult<()>`               | Push a value onto the VM stack (reverse argument order).               |
| `get_ref::<T>(addr) -> AmxResult<Ref<T>>`    | Build a `Ref<T>` from an AMX address.                                  |
| `allocator() -> Allocator<'_>`               | RAII heap allocator.                                                   |
| `call_public(name, args)` / `call_public_at(idx, args)` | Call a `public` with a tuple or `&[call::Arg]`. See [exec-public](exec-public.md). |
| `global(address, cells) -> AmxResult<Buffer>`| Cells of a global variable, bounds-checked against the static data.    |
| `flags() -> AmxResult<AmxFlags>`             | Flags in the `.amx` file header.                                       |
| `vm_flags() -> AmxResult<AmxFlags>`          | Flags of the running VM, including those set by the loader.            |
| `strlen(ptr)` *(deprecated)*                 | Unchecked pointer read; use `AmxString::len`.                          |
| `amx()` / `header()`                         | Raw `*mut AMX` / `*mut AMX_HEADER` (via `NonNull`).                    |
| `cip()` / `frame()` / `stack()` / `heap()` / `stp()` / `pri()` / `alt()` | VM register reads (`Option`, `None` if null). See [VM Debugging](vm-debugging.md). |
| `read_cell(addr)` / `write_cell(addr, v)`    | Bounds-checked data-segment cell access (debug-hook safe).            |
| `read_cells(addr, count)` / `read_bytes(addr, len)` | Bounds-checked range reads; stop early at the first inaccessible address. `read_bytes` needs no alignment. |
| `read_code(offset)`                          | Bounds-checked code-segment read (instruction-side counterpart of `read_cell`). |
| `opcode_table(count)`                        | VM opcode dispatch table (`amx_opcodelist`), to decode an opcode behind a relocated `read_code` value. |
| `opcode_map()` ***                           | Ready-made `OpcodeMap` for this VM (inverts `opcode_table`). |
| `call_stack(top_cip)` ***                    | Walks the frame chain into `(cip, frm)` per frame, top first. |
| `data_only(ptr)`                             | Wraps a `*mut AMX` for data-side access only, with no function table (paused VM / debug hook). |
| `install_debug_hook(cb)` / `remove_debug_hook()` | Install/remove a raw debug hook (`amx_SetDebugHook`).             |

### `Allocator<'amx>`

| Method                                       | Purpose                                                                |
| -------------------------------------------- | ---------------------------------------------------------------------- |
| `allot::<T>(init) -> AmxResult<Ref<T>>`      | Allocate one cell, initialized.                                        |
| `allot_buffer(size) -> AmxResult<Buffer>`    | Allocate a buffer of `size` cells.                                     |
| `allot_array::<T>(slice) -> AmxResult<Buffer>` | Allocate and copy a Rust slice.                                      |
| `allot_string(s) -> AmxResult<AmxString>`    | Allocate a string in the active encoding + terminator.                 |

### `Ref<'amx, T>`

Smart pointer to a Pawn cell. Implements `Deref` and `DerefMut`.

| Method            | Purpose                                          |
| ----------------- | ------------------------------------------------ |
| `address()`       | Cell address inside the AMX address space.       |
| `as_ptr()`        | Read-only physical pointer.                      |
| `as_mut_ptr()`    | Mutable physical pointer.                        |

### `AmxString<'amx>`

Implements `Deref<Target = str>`, `Display`, `PartialEq<{&str, str, String}>`.

| Method            | Purpose                                                   |
| ----------------- | --------------------------------------------------------- |
| `as_str()`        | Explicit `&str` (forces the lazy decode).                 |
| `to_bytes()`      | Raw bytes from the underlying cells.                      |
| `len()`           | Length in characters (no terminator).                     |
| `bytes_len()`     | Size of the underlying buffer in cells.                   |
| `is_empty()`      | Empty check.                                              |

### `Buffer<'amx>`

Implements `Deref<Target = [i32]>` and `DerefMut`.

| Method                       | Purpose                                                            |
| ---------------------------- | ------------------------------------------------------------------ |
| `as_slice()`                 | `&[i32]` of every cell.                                            |
| `as_mut_slice()`             | `&mut [i32]` of every cell.                                        |
| `len()` / `is_empty()`       | Number of cells.                                                   |
| `get_as::<T>(i) -> Option<T>`| Read cell `i` as `T: CellConvert`.                                 |
| `set_as::<T>(i, v) -> bool`  | Write `v` into cell `i`; `false` when out of bounds.               |
| `iter_as::<T>()`             | Iterator producing `T` values from every cell.                     |
| `write_str(s) -> AmxResult<()>` | Encode `s` into the buffer (one byte per cell + terminator).    |
| `write_str_truncated(s) -> AmxResult<bool>` | As much of `s` as fits, cut at a character; `true` if cut. |

### `UnsizedBuffer<'amx>`

| Method                          | Purpose                                                        |
| ------------------------------- | -------------------------------------------------------------- |
| `into_sized_buffer(len)`        | Convert into `Buffer<'amx>` (clamped to the VM data segment and 1 MiB). |
| `write_str(max_len, s)`         | `into_sized_buffer(max_len)` + `write_str(s)` in one call.     |
| `write_str_truncated(max_len, s)` | Sized + `write_str_truncated` in one call. |

### `Args<'a>`

| Method                          | Purpose                                                        |
| ------------------------------- | -------------------------------------------------------------- |
| `unsafe from_raw(amx, params)`  | Build from the raw native parameter pointer (`new` is deprecated). |
| `next_arg::<T>() -> Option<T>`  | Advance and parse the next argument.                           |
| `get::<T>(offset) -> Option<T>` | Parse by position.                                             |
| `count() -> usize`              | Number of arguments declared by the caller.                    |
| `reset()`                       | Move the cursor back to position 0.                            |
| `seek(offset)`                  | Move the cursor to argument `offset`.                          |
| `next_format(format) -> AmxResult<Vec<Arg>>` | Read the variadic arguments a `d`/`i`/`f`/`s` format describes. |

## Enums

### `AmxError`

28 explicit variants (1–28) plus `Unknown`. Implements `Display`,
`std::error::Error`, `From<i32>`. See [Error handling](error-handling.md)
for the full table.

### `AmxExecIdx`

| Variant         | Value | Purpose                                            |
| --------------- | :---: | -------------------------------------------------- |
| `Main`          | -1    | Entry point `main`.                                |
| `Continue`      | -2    | Continue a suspended execution.                    |
| `UserDef(i32)`  | N     | Index returned by `amx_FindPublic`.                |

### `ServerData`

Offsets inside the `ppData` table passed to `Load(void**)`.

| Variant         | Offset |
| --------------- | :----: |
| `Logprintf`     | 0      |
| `AmxExports`    | 16     |
| `CallPublicFs`  | 17     |
| `CallPublicGm`  | 18     |

### `LogLevel` *(Open Multiplayer)*

| Variant   | Discriminant |
| --------- | :----------: |
| `Debug`   | 0            |
| `Message` | 1            |
| `Warning` | 2            |
| `Error`   | 3            |

## Bitflags

### `Supports`

| Flag           | Value      |
| -------------- | ---------- |
| `VERSION`      | `512`      |
| `AMX_NATIVES`  | `0x10000`  |
| `PROCESS_TICK` | `0x20000`  |

### `AmxFlags`

`DEBUG`, `COMPACT`, `BYTEOPC`, `NOCHECKS`, `NTVREG`, `JITC`, `BROWSE`,
`RELOC`.

## Macros

### `#[native]`

```rust
#[native(name = "PawnName")]          // standard native
#[native(name = "PawnName", raw)]     // raw mode with Args
```

### `#[event]`

Observes a Pawn **callback**. Handlers are registered in the `events: [...]`
list of `initialize_plugin!`. See [Events](events.md).

```rust
#[event(name = "OnPlayerConnect")]        // observer (return AmxResult<T> / T)
#[event(name = "OnPlayerText")]           // return EventReturn to cancel:
                                          //   EventReturn::Continue / Suppress(v)
                                          //   EventReturn::suppress(1.5_f32)  (typed)
#[event(name = "OnPlayerCommandText", raw)] // raw mode: fn(&Amx, &mut Args) -> EventReturn
```

### `initialize_plugin!`

Generates the server entry points and instantiates the plugin.

```rust
// Short form — Default::default() constructor
initialize_plugin!(
    type: MyPlugin,
    natives: [MyPlugin::method],
);

// Full form — constructor block, with optional #[event] handlers
initialize_plugin!(
    natives: [MyPlugin::method],
    events:  [MyPlugin::on_connect],   // optional; see #[event]
    { return MyPlugin::new(); }
);
```

Optional Open Multiplayer metadata fields:

```rust
initialize_plugin!(
    uid: 0x4D455550CAFEBABE_u64,      // default: FNV-1a of CARGO_PKG_NAME@CARGO_PKG_VERSION
    component_name: "MyPlugin",        // default: CARGO_PKG_NAME
    component_version: (1, 0, 0),      // default: parsed CARGO_PKG_VERSION
    natives: [MyPlugin::method],
    { return MyPlugin::new(); }
);
```

Resolution order for each field: **macro argument >
`[package.metadata.samp]` in `Cargo.toml` > derived value**.

### `exec_public!`

```rust
exec_public!(amx, "PublicName");                    // no arguments
exec_public!(amx, "PublicName", arg1, arg2);        // AmxCell-compatible primitives
exec_public!(amx, "PublicName", text => string);    // Rust string
exec_public!(amx, "PublicName", &vec => array);     // Rust slice
```

### `omp_handler_fn!`

Writes open.mp handler functions once for both ABIs: `extern "C"` under
Itanium, `thiscall` under MSVC. Pair it with a handler vtable's `DEFAULT`
([guide](omp-interfaces.md#player-events)).

```rust
samp::omp_handler_fn! {
    fn on_connect(_this: *mut PlayerConnectHandler, player: *mut IPlayer) { /* ... */ }
}
```

## Module map

| Path                | Contents                                                                |
| ------------------- | ----------------------------------------------------------------------- |
| *(crate root)*      | `samp::version()` — `rust-samp` crate version (`&'static str`).         |
| `samp::amx`         | `Amx`, `AmxExt`, `AmxIdent`, `GlobalVar`, `get(ident)`, `add(ptr)`, `loaded()`, `count()`, `broadcast`, `call_first`. |
| `samp::plugin`      | `SampPlugin`, `TickContext`, `TickSource`, `TickConfig`, `enable_tick`, `enable_tick_with`, `enable_debug_hook`, `disable_debug_hook`, `logger`, `with_instance`, `is_borrowed`, `omp_core` *, `omp_query_component` *, `omp_query` *. |
| `samp::debug` ***   | `AmxDbg` (`from_amx`, `parse`, `lookup_line`, `lookup_file`, `lookup_function`, `function_address`, `line_to_address`, `symbols_in_scope`, `tag_name`), `DbgSymbol`, `Ident`, `VClass`, `OpcodeMap`, `operand_cells`, `OP_NUM_OPCODES`, `OP_PARAMS`; submodules `opcode` (opcode numbers, `STK_MARGIN`) and `stack` (`walk`, `MAX_DEPTH`). |
| `samp::cell`        | `AmxCell`, `CellConvert`, `AmxPrimitive`, `AmxString`, `Ref`, `Buffer`, `UnsizedBuffer`. |
| `samp::error`       | `AmxError`, `AmxResult`.                                                |
| `samp::args`        | `Args`.                                                                 |
| `samp::consts`      | `Supports`, `AmxFlags`, `AmxExecIdx`, `ServerData`.                     |
| `samp::encoding` ** | `set_default_encoding`, `current`, `WINDOWS_1251`, `WINDOWS_1252`.      |
| `samp::mainthread`  | `post`, `post_with`, `post_with_amx` — work handed back to the main thread. |
| `samp::worker`      | `Pool` (`builder`, `submit`, `execute`, `pending`, `close`, `shutdown`), `Lanes` (serial lanes per key), `SubmitError`, `shutdown_all`, `UNLOAD_GRACE` ([guide](threads.md#worker-pools)). |
| `samp::timer`       | `after`, `every`, `cancel`, `pending`, `TimerId` ([guide](threads.md#timers)). |
| `samp::callback`    | `Callback` (`capture`, `capture_lenient`, `new`, `in_script`, `prepend`, `push`, `invoke`), `FormatIssues`. |
| `samp::handles`     | `HandleMap` — integer handles for values Pawn holds ([guide](natives.md#handles-for-objects-pawn-holds)). |
| `samp::config`      | `Config`, `ConfigError` — dotenv-style configuration files ([guide](config.md)). |
| `samp::stall`       | `warn_slow_natives`, `slow_native_threshold`, `watch` ([guide](diagnostics.md#slow-natives)). |
| `samp::throttle`    | `Throttle`; macros `warn_throttled!`, `error_throttled!` at the crate root ([guide](logging.md#bursts-logging-once-a-second)). |
| `samp::call`        | `Arg` and the tuple/slice argument lists of `Amx::call_public`. |
| `samp::pawn_include`| Generating and checking the Pawn include: `render`, `Template`, `compare_file`, `parse`, `registered`. |
| `samp::omp` *       | Re-exports of `samp_sdk::omp`: component types, `Component<I>`, `StringView::of`, and the generated interface wrappers ([guide](omp-interfaces.md)). |
| `samp::raw`         | Raw FFI types (`AMX`, `AMX_HEADER`, `AMX_NATIVE_INFO`) and function aliases. |

\* Available only when the `samp-only` feature is **not** set.
\** Available only when the `encoding` feature is set.
\*** Available only when the `debug` feature is set.

### `samp::plugin` — tick API

```rust
pub fn enable_tick();                            // default config
pub fn enable_tick_with(config: TickConfig);     // explicit config

pub struct TickConfig {
    pub sa_mp: bool,                 // advertise Supports::PROCESS_TICK
    pub omp: bool,                   // create ITimersComponent timer
    pub omp_interval: Duration,      // timer interval on Open Multiplayer
}
// Default: sa_mp = true, omp = true, omp_interval = Duration::from_millis(5).
// Builder methods:
//   TickConfig::new().sa_mp(false).omp_interval(Duration::from_millis(50))
// Shortcuts for common patterns:
//   TickConfig::sa_mp_only()                            // omp disabled
//   TickConfig::omp_only(Duration::from_millis(50))     // sa_mp disabled

pub enum TickSource { SaMp, OmpTimer }

pub struct TickContext {
    pub elapsed: Duration,           // since previous on_tick (0 on first call)
    pub source: TickSource,          // which server scheduled this dispatch
}
```

The trait method receives `TickContext`:

```rust
impl SampPlugin for MyPlugin {
    fn on_tick(&mut self, ctx: TickContext) { /* ... */ }
}
```

> **What "tick" means depends on the server.** On SA-MP it is one
> iteration of the server's main loop (cadence controlled by the
> server, not the SDK). On native Open Multiplayer it is a repeating
> timer the SDK installs on `ITimersComponent` at `omp_interval` — the
> server has no native `ProcessTick` equivalent for components.

### `samp::plugin` — Open Multiplayer helpers

- `omp_core() -> Option<*mut ICore>` — `ICore*` received in `on_load`,
  or `None` when running on SA-MP or in Open Multiplayer legacy mode.
- `omp_query_component(uid) -> Option<*mut ServerComponent>` — raw
  pointer to a component, when the component list is already known
  (after `on_init`).
- `omp_query::<T>() -> Option<T>` — typed wrapper version; `T` must
  implement `OmpComponentHandle` (e.g. `PawnComponent`,
  `TimersComponent`) or be `Component<I>` for a generated interface
  (`omp_query::<Component<IVehiclesComponent>>()`).

### `samp::plugin` — reaching the plugin

- `with_instance::<T, _>(|p| ...) -> Option<R>` — the plugin's state from
  anywhere on the main thread. `None` when a borrow is already alive, the type
  is wrong, or the call comes from inside a native.
- `is_borrowed() -> bool` — whether such a borrow is alive now.

See [Background Work and the Main Thread](threads.md).

### `samp::logger` — turnkey logger

The full guide lives in [Logging](logging.md). Reference summary:

#### Macros (crate root)

```rust
samp::enable_logger!()              // install with defaults
samp::enable_logger_with!(cfg)      // install with a LoggerConfig
```

Both expand at the caller's site to capture `env!("CARGO_PKG_NAME")`
and friends, then delegate to `samp::logger::install`. Each returns
`Result<(), samp::logger::InstallError>`.

#### `LoggerConfig`

```rust
pub struct LoggerConfig { /* opaque */ }

impl LoggerConfig {
    pub fn new(crate_name: impl Into<String>) -> Self;

    // Paths and identity
    pub fn directory(self, path: impl Into<PathBuf>) -> Self;
    pub fn filename(self, name: impl Into<String>) -> Self;
    pub fn prefix(self, prefix: impl Into<String>) -> Self;

    // Filtering and delivery
    pub fn level(self, level: log::LevelFilter) -> Self;
    pub fn also_to_server(self, enabled: bool) -> Self;

    // Banner
    pub fn banner(self, mode: BannerMode) -> Self;
    pub fn no_banner(self) -> Self;
    pub fn banner_with<F>(self, builder: F) -> Self
    where
        F: Fn(&BannerMetadata) -> Vec<String> + Send + Sync + 'static;

    // Format templates
    pub fn file_format(self, format: impl Into<String>) -> Self;
    pub fn server_format(self, format: impl Into<String>) -> Self;

    // Rotation
    pub fn rotation_size_mb(self, mb: u64) -> Self;     // 0 disables
    pub fn rotation_keep(self, keep: u32) -> Self;       // shift-style
    pub fn rotation_no_cleanup(self) -> Self;            // append-style (default)
    pub fn no_rotation(self) -> Self;                    // disable entirely
    pub fn compress_archives(self, yes: bool) -> Self;   // gzip (feature `compression`)

    // External sinks and environment overrides
    pub fn add_sink(self, sink: Box<dyn Sink>) -> Self;  // forward accepted records
    pub fn from_env(self) -> Self;                       // {PREFIX}_LOG_* overrides
}
```

Defaults: `directory = "logs"`, `filename = "{crate}.log"`,
`prefix = "[{crate}]"`, `level = Info`, `also_to_server = true`,
`banner = Default`, `file_format = "[{timestamp}] [{level}] {message}"`,
`server_format = "{prefix} {message}"`, `rotation_size_mb = 50`,
`rotation_keep = None` (append-style, never deletes).

#### Banner support types

```rust
pub enum BannerMode {
    Off,
    Default,
    Custom(Box<BannerBuilder>),
}

pub type BannerBuilder =
    dyn Fn(&BannerMetadata) -> Vec<String> + Send + Sync;

pub struct BannerMetadata {
    pub name: &'static str,
    pub version: &'static str,
    pub authors: &'static str,
    pub repository: &'static str,
}
```

#### Free functions

```rust
pub fn install(config: LoggerConfig) -> Result<(), InstallError>;
pub fn set_level(level: log::LevelFilter);
pub fn level() -> log::LevelFilter;
pub fn print_banner();
pub fn flush();                     // flush the active log file (no-op if uninstalled)
```

#### `Sink` (external destinations)

```rust
pub trait Sink: Send + Sync {
    fn emit(&self, record: &SinkRecord<'_>);
}
```

Register with `LoggerConfig::add_sink`. See [Logging → External
sinks](logging.md#external-sinks) and `examples/sink-demo/`. The SDK adds
no telemetry of its own — a sink is active only via an explicit
`add_sink(...)` in the plugin's source.

`install` is rarely called directly — prefer the macros so the banner
metadata is captured. `set_level` adjusts the global threshold at
runtime; useful for plugins that expose a Pawn-side knob for the log
verbosity (e.g. `MyPlugin_SetLogLevel(level)`).

#### Errors

```rust
pub enum InstallError {
    AlreadyInstalled,
    Io(std::io::Error),
}
```

Both variants implement `Display` and `std::error::Error`. `Io` exposes
the inner `std::io::Error` via `Error::source()`.

#### Format placeholders

`file_format` and `server_format` accept `{timestamp}`, `{level}`,
`{message}` and (only in `server_format`) `{prefix}`. Each accepts an
optional alignment + width spec: `{level:<5}`, `{level:>5}`,
`{level:^5}`. Unknown placeholders pass through verbatim.

## Feature flags

| Feature      | Effect                                                                                       |
| ------------ | -------------------------------------------------------------------------------------------- |
| *(default)*  | SA-MP exports + Open Multiplayer `ComponentEntryPoint` (full dual support).                  |
| `encoding`   | Enables `samp::encoding` (Windows-1251 / 1252 via `encoding_rs`).                            |
| `debug`      | Enables `samp::debug` — the `AMX_DBG` parser plus the opcode and call-stack helpers (see [VM Debugging](vm-debugging.md)). Pure logic, no extra deps. |
| `compression`| gzip-compresses rotated log archives (`LoggerConfig::compress_archives`); pulls in `flate2` (pure-Rust backend). |
| `samp-only`  | Removes every Open Multiplayer code path — the plugin still loads on Open Multiplayer in legacy mode. |
