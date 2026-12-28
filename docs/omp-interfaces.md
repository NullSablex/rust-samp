# Talking to the Open Multiplayer Server Directly

A plugin has always been able to reach the server through Pawn: call a native,
watch a callback. Running as a native Open Multiplayer component opens a second
route — the server's own C++ interfaces — and `samp::omp` wraps it.

The two routes coexist on purpose:

| | `#[event]` + natives (Pawn) | `samp::omp` (direct) |
| --- | --- | --- |
| Works on SA-MP | yes | no |
| Works on open.mp | yes, legacy or native | native component only |
| Sees | what the gamemode is told | the server's own events |
| Costs | a detour over `amx_Exec` | a virtual call |
| Can cancel a gamemode callback | yes | not applicable |

Reach for the direct route when the plugin runs as a component and wants to
react without a script in the middle; keep `#[event]` when it must also run on
SA-MP, or when it needs to suppress a callback the gamemode would otherwise
receive.

## Supported servers

The wrappers are generated from the open.mp **1.6.7** SDK and work on every
server from **1.5.8** on. The SDK reads the running server's version at load
(`samp::omp::server_version::get()`, or `at_least(1, 6, 7)`):

- A method newer than the running server answers with its neutral value —
  `0`, `false`, null — instead of reading past the end of the vtable.
- A method whose slot moved between releases (on MSVC, a new overload shifts
  its neighbours) is called at the slot of the running release.

What 1.6.7 added: NPC vehicle position and rotation (`npc_vehicle_position`, `npc_set_vehicle_rotation`, ...),
`player_is_leaving_spectator_mode`, `player_objects_editing_type`, and
`player_object_attach_to_object_synced` (the `attachToObject` overload with
rotation sync). On 1.5.8 they return their neutral value.

`cargo xtask check-abi --generated --release 1.5.8` proves the oldest release
against its official binaries, as plain `check-abi --generated` does the newest.

## Player events

`ICore` hands out the player pool, the pool hands out a dispatcher per event
group, and a handler registered there is called by the server:

```rust
use samp::omp::{add_player_connect_handler, player_connect_dispatcher, player_pool};

fn on_omp_ready(&mut self) {
    let Some(core) = samp::plugin::omp_core() else { return };
    let pool = unsafe { player_pool(core) };
    let dispatcher = unsafe { player_connect_dispatcher(pool) };

    // The server keeps the pointer, so the handler must outlive the call.
    let handler = Box::leak(Box::new(samp::omp::PlayerConnectHandler::new(
        &raw const PLAYER_CONNECT_VTABLE,
    )));
    unsafe { add_player_connect_handler(dispatcher, handler) };
}
```

The handler is a vtable of plain functions. The calling convention differs per
ABI — `extern "C"` under Itanium, `thiscall` under MSVC — and
`samp::omp_handler_fn!` writes each function once for both. Every handler
vtable has `DEFAULT`, whose entries do what the C++ handler's own bodies do
(nothing, or return the same `bool`), so a plugin writes only the events it
wants:

```rust
use samp::omp::{IPlayer, PlayerConnectHandler, PlayerConnectHandlerVTable};

samp::omp_handler_fn! {
    fn on_connect(_this: *mut PlayerConnectHandler, player: *mut IPlayer) {
        // ...
    }
}

static PLAYER_CONNECT_VTABLE: PlayerConnectHandlerVTable = PlayerConnectHandlerVTable {
    on_player_connect: on_connect,
    ..PlayerConnectHandlerVTable::DEFAULT
};
```

All eleven groups are available: connect, spawn, stream, text, shot, change,
damage, click, check, update, and the pool's own; the vehicles component's
handler too. `examples/omp-usage` is a short plugin built this way;
`examples/counter` registers several more groups.

## Component events

Every other component — objects, NPCs, pickups, actors, classes, dialogs,
menus, text draws, gang zones, checkpoints, the console, custom models —
hands out its events the same way, and those handlers are generated from the
headers. Each vtable comes with `DEFAULT`, whose entries do what the C++
handler's own bodies do, so a plugin writes only the events it wants:

```rust
use samp::omp::{Component, ObjectHandler, ObjectHandlerVTable, IObjectsComponent};

samp::omp_handler_fn! {
    fn on_moved(_h: *mut ObjectHandler, object: *mut samp::omp::IObject) {
        // the object reached the end of its move
    }
}

static VTABLE: ObjectHandlerVTable = ObjectHandlerVTable {
    on_moved,
    ..ObjectHandlerVTable::DEFAULT
};

fn on_omp_ready(&mut self) {
    let Some(objects) = samp::plugin::omp_query::<Component<IObjectsComponent>>() else { return };
    let handler = Box::leak(Box::new(ObjectHandler::new(&raw const VTABLE)));
    unsafe {
        let dispatcher = samp::omp::objects_event_dispatcher(objects.as_ptr());
        samp::omp::add_event_handler(dispatcher, handler, samp::omp::priority::DEFAULT);
    }
}
```

`add_event_handler`, `remove_event_handler` and `event_handler_count` take any
`EventDispatcher<H>`. A narrow integer a handler receives (`bool`, `uint8_t`,
`int16_t`, ...) arrives as a whole word: C++ callers need not extend it, so
the value is its low bits. The core's own `onTick` handler is not generated —
it takes a `std::chrono::microseconds` — and `process_tick` covers that need.

## Players

Given the `IPlayer*` a handler receives, or one looked up by id:

```rust
let name = unsafe { samp::omp::player_name(player) };      // Option<String>
let id = unsafe { samp::omp::player_id(player) };
let pos = unsafe { samp::omp::player_position(player) };

unsafe {
    samp::omp::player_set_score(player, 1337);
    samp::omp::player_send_message(player, Colour::rgba(0, 255, 0, 255), "hello");
}
```

Reading back what you write is not always meaningful: health, armour and
position are resent by the client on its next sync packet, so the server's copy
is overwritten. Score, team and money belong to the server and do read back.

## Entities

Components follow one shape — query, create, use:

```rust
use samp::omp::{Component, IVehiclesComponent};

let Some(vehicles) = samp::plugin::omp_query::<Component<IVehiclesComponent>>() else {
    return;
};
let vehicle = unsafe {
    samp::omp::create_vehicle(vehicles.as_ptr(), 411, position, 90.0, -1, -1, -1, false)
};
unsafe { samp::omp::vehicle_set_health(vehicle, 750.0) };
```

The component's UID comes from the interface type, so a lookup cannot find
one component and hand it back as another. The older
`omp_query_component(UID)` plus `as_*_component` cast still works, deprecated.

Past the `create_*` functions, nearly every method of every interface is
available as `<entity>_<method>`: `object_set_model`, `pickup_model`,
`textdraw_set_letter_colour`, `gangzone_show_for_player`, `npc_...`,
`players_...` on the pool, `core_...` on `ICore`. Getters drop the `get`, the
way `player_health` wraps `getHealth`. Every entity carrying an `IEntity`
answers `entity_id`.

A value the header takes by `const &` is a Rust reference
(`checkpoint_set_position(cp, &pos)`); a setter that returns the object for
chaining returns nothing here, and one that fills an argument (`T &`) takes a
`&mut`. Times use the SDK's `Milliseconds`, `Seconds`, `Minutes` and
`Hours`, laid out as `std::chrono` is on each ABI; rotations use `GTAQuat`.

Structs the headers pass by value — `VehicleParams`, `VehicleSpawnData`,
`PlayerClass`, `ObjectMoveData` and the rest — are mirrored from the headers
too, with their C++ defaults and an assertion of every field's offset per ABI.
A getter returning `const T &` gives a `*const T` into the server's copy:

```rust
let params = VehicleParams { engine: 1, ..VehicleParams::default() };
unsafe { samp::omp::vehicle_set_params(vehicle, &params) };
let now = unsafe { *samp::omp::vehicle_params(vehicle) };
```

## Network

`ICore` lists its networks; the legacy one (`network_network_type == 0`) is
the RakNet layer SA-MP clients talk to. Its in/out dispatchers see every
packet and RPC, and the query extension edits the rules the server list
shows:

```rust
let networks = unsafe { omp::flat_set_entries(omp::core_networks(core)) };
let legacy = networks.into_iter().find(|&n| unsafe { omp::network_network_type(n) } == 0);
if let Some(network) = legacy {
    let dispatcher = unsafe { omp::network_in_event_dispatcher(network) };
    let handler = Box::leak(Box::new(omp::NetworkInHandler::new(&raw const NET_IN)));
    unsafe { omp::add_event_handler(dispatcher, handler, omp::priority::DEFAULT) };

    let query = unsafe { omp::extensions::network_query_extension(network) };
    unsafe { omp::network_query_add_rule(query, StringView::of("my-rule"), StringView::of("on")) };
}
```

A handler returning `false` drops the packet or RPC. To watch one id only, the
per-id dispatchers (`network_per_rpc_in_event_dispatcher`,
`network_per_packet_in_event_dispatcher` and their `out` pair) take a
`SingleNetworkInHandler` / `SingleNetworkOutHandler` through
`add_indexed_event_handler(dispatcher, handler, id, priority)`.
`examples/omp-usage`
counts both and publishes the totals as a query rule; it was checked with a
real SA-MP 0.3.7 client on open.mp Linux and Windows.

## Legacy configuration names

`ILegacyConfigComponent` maps SA-MP `server.cfg` option names to open.mp
config keys and back, as `Option<String>`:
`legacy_config_config(component, StringView::of("maxplayers"))` gives the
open.mp key, `legacy_config_legacy(component, StringView::of("max_players"))`
the SA-MP name.

## Pawn scripts

`IPawnComponent` and `IPawnScript` are generated too. The component hands out
the main script and the side scripts (filterscripts); a script gives its id,
its `AMX*`, and can call any registered native by name:

```rust
use samp::omp::{self, Component, IPawnComponent, NativeParam, Span};

let pawn = samp::plugin::omp_query::<Component<IPawnComponent>>()?.as_ptr();
let main = unsafe { omp::pawn_main_script(pawn) };
let side = unsafe { omp::pawn_side_scripts(pawn) };
let side = side.map(|s| unsafe { s.as_slice() }).unwrap_or_default();

let mut params = [NativeParam::int(playerid)];
let connected = unsafe {
    omp::script_call_native_array(main, c"IsPlayerConnected".as_ptr(), Span::of(&mut params))
};
```

`NativeParam` has a constructor per by-value kind: `int`, `float`, `bool`,
`string(&CStr)`, `int_array(&[i32])` and `float_array(&[f32])`. The server
copies strings and arrays into the script's heap for the call, so they only
need to outlive it. The `Ref*` kinds point at C++ `PawnRef<T>` objects and
have no constructor.

`pawn_script_for_amx(pawn, amx)` finds the script running an `AMX*`, such as
the one `on_amx_load` receives.

What the server imposes:

- `CallNativeArray` looks the name up in the server's native registry, which
  fills as each script registers its natives. Inside `on_amx_load` of the
  first script it may not hold the native yet, and the call returns `0`.
- `getScript(AMX*)` differs from its overload only by `const`, so it is not
  generated; `pawn_script_for_amx` does the same through the main and side
  scripts.
- The component has no call to load or unload a script; filterscripts are
  loaded through the console (`loadfs` / `unloadfs`).

## Generated wrappers

Those functions are generated from the open.mp SDK headers by
`cargo xtask gen-omp`, one module per interface under
`samp_sdk::omp::generated`. Each file lists at its end what was left out and
why — a type the SDK does not mirror (`std::` containers, references to
unmirrored structs), a C-style `...`, an overload no one has named. A gap is written
down, never guessed at.

Three things stand behind every generated function:

- **The layout is clang's**, for both ABIs, from the same headers the server is
  built from.
- **Every slot is checked against the official binaries** by
  `cargo xtask check-abi --generated`: by method name on Linux, whose
  libraries keep their symbols, and on Windows by name too, through the `.pdb`
  the official server ships beside each binary — plus the argument bytes each
  method pops (`ret N` under `thiscall`).
- **`examples/omp-showcase` round-trips every setter that has a getter** on a
  running server — set a value, read it back, restore it. It is run on open.mp
  Linux and Windows before a release.

## Containers

The headers pass a few generic types, mirrored in `samp::omp::containers`:

| C++ | Rust |
| --- | --- |
| `Pair<A, B>` | `Pair<A, B>` (`first`, `second`) |
| `Span<T>` | `Span<T>` — build one with `Span::of(&mut slice)`, read a returned one with `as_slice()` |
| `HybridString<N>` | `HybridString<N>` — `new(&str)` inline, `to_string_lossy()` |
| `StaticArray<T, N>` | `[T; N]` |
| `FlatPtrHashSet<T>`, `FlatHashSet<T*>` | `FlatSet<T>` — read with `flat_set_entries` |

```rust
let bots = unsafe { samp::omp::flat_set_entries(samp::omp::players_bots(pool)) };
```

`flat_set_entries` reads a `robin_hood` table's internals, not an ABI, so it
fails closed: bounded by the table's own allocation, and empty when the
counts disagree.

## Finding players and vehicles

```rust
let player = unsafe { samp::omp::player_by_id(pool, 7) };       // null if absent
let everyone = unsafe { samp::omp::all_players(pool) };         // Vec<*mut IPlayer>
```

Iteration walks the id range the pool reports through `bounds()`, asking for
each one. It deliberately does not read the hash set behind `entries()`, whose
layout belongs to a vendored library.

## Per-player extensions

Components attach their per-player data — checkpoints, dialogs, objects,
variables — as extensions. Each generated data interface comes with an accessor
that finds it:

```rust
let dialogs = unsafe { samp::omp::player_dialogs(player) };   // *mut IPlayerDialogData
if !dialogs.is_null() {
    let id = unsafe { samp::omp::player_dialogs_active_id(dialogs) };
}
```

Each extension's UID is exported beside its accessor (`PLAYER_DIALOGS_UID`,
`PLAYER_CHECKPOINTS_UID`, ...) for `samp::omp::extension` itself; no UID needs
copying from the headers.

Components file that data with `addExtension`, in a map the virtual
`getExtension` does not consult, so the accessor walks the map
(`samp::omp::extension`). It is the one part of the SDK whose correctness rests
on a vendored library's internals rather than an ABI. It fails closed — a
bounded probe, and a candidate returned only after `getExtensionID()` confirms
it — and the accessor is generated only where `IExtension` is the interface's
first base, which is what makes the extension pointer the interface pointer.

## Every pointer here fails closed

These functions take raw pointers the server owns. A null one — a player who
just disconnected, a component the server did not load — gives the documented
default: `None`, zero, a null pointer, `false`, or an empty range. That is
covered by tests, not by convention.

What no test on this side can catch is a pointer that is wrong but not null.
Against that there are the slot constants pinned per ABI,
`cargo xtask check-abi` re-deriving them from the shipped binaries, and the
runs against real servers on both platforms.

## Adding an interface

List it in `xtask/omp-wrappers.toml` — the interface, its header, the handle
the wrappers take, their prefix, and the class implementing it in the server's
binaries; an overloaded method is wrapped once each overload gets a name under
`overloads` (`"create(Vector2,int)" = "create_preview"`) — then:

```sh
cargo xtask gen-omp                        # regenerate crates/samp-sdk/src/omp/generated/
cargo xtask check-abi --generated          # every slot against the binaries
cargo xtask roundtrip                      # refresh the showcase's round trips
```

and run `omp-showcase` on both servers. The generator needs clang and an open.mp
SDK checkout with its submodules (`--sdk`, or `$OPENMP_SDK`), and the Windows
headers `cargo xwin` downloads. What the generator skips can still be
written by hand; the slot indices differ per ABI and are not guessable — see
[the ABI notes](internals/omp-abi.md), and `cargo xtask vtable` for the
layout of one class.
