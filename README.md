[![CI](https://github.com/NullSablex/rust-samp/actions/workflows/ci.yml/badge.svg)](https://github.com/NullSablex/rust-samp/actions/workflows/ci.yml)
[![release](https://img.shields.io/github/v/release/NullSablex/rust-samp?label=release&logo=github)](https://github.com/NullSablex/rust-samp/releases)
[![rust-samp](https://img.shields.io/crates/v/rust-samp?label=rust-samp&logo=rust)](https://crates.io/crates/rust-samp)
[![rust-samp-sdk](https://img.shields.io/crates/v/rust-samp-sdk?label=rust-samp-sdk&logo=rust)](https://crates.io/crates/rust-samp-sdk)
[![rust-samp-codegen](https://img.shields.io/crates/v/rust-samp-codegen?label=rust-samp-codegen&logo=rust)](https://crates.io/crates/rust-samp-codegen)
[![downloads](https://img.shields.io/crates/d/rust-samp?logo=rust&label=downloads)](https://crates.io/crates/rust-samp)
[![docs.rs](https://img.shields.io/docsrs/rust-samp?logo=docsdotrs&label=docs.rs)](https://docs.rs/rust-samp)
[![MSRV](https://img.shields.io/crates/msrv/rust-samp?label=MSRV)](Cargo.toml)
[![stars](https://img.shields.io/github/stars/NullSablex/rust-samp?logo=github)](https://github.com/NullSablex/rust-samp/stargazers)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/NullSablex/rust-samp/badge)](https://scorecard.dev/viewer/?uri=github.com/NullSablex/rust-samp)
[![dependency status](https://deps.rs/repo/github/NullSablex/rust-samp/status.svg)](https://deps.rs/repo/github/NullSablex/rust-samp)

# rust-samp

Rust toolkit for writing SA-MP server plugins and native Open Multiplayer
components. A single compiled binary works as a SA-MP plugin **and** as a
first-class Open Multiplayer component, with no extra configuration.

As a component it can also talk to the Open Multiplayer server directly —
player and vehicle events delivered by the server itself, entities created and
read, players found by id — instead of going through Pawn, on every server from
open.mp 1.5.8 to 1.6.7. See [Talking to the Server Directly](docs/omp-interfaces.md).

For plugins that do I/O — databases, mail, HTTP — it carries what each of them
used to write by hand: bounded worker pools and serial lanes, timers, callbacks
captured in a native and called back in the right script, integer handles for
Pawn, configuration files, and a check that names any native holding the server
thread too long. See [Background Work](docs/threads.md).

> Fork of [samp-rs](https://github.com/Pycckue-Bnepeg/samp-rs) by
> [ZOTTCE](https://github.com/ZOTTCE). Modernized for Rust edition 2024 and
> extended with a pure-Rust implementation of the Open Multiplayer component
> ABI (Itanium and MSVC), without `bindgen` or any C/C++ dependency.

> **Not affiliated.** This is an independent, community-maintained project. It
> is **not** affiliated with, endorsed by, sponsored by, or otherwise connected
> to SA-MP, the open.mp (Open Multiplayer) project, or the upstream `samp-rs`
> repository this fork derives from. It has no relationship with any of them.
> "SA-MP" and "open.mp" belong to their respective owners and are referenced
> here solely to describe what this toolkit is compatible with.

## Quickstart

```sh
rustup target add i686-unknown-linux-gnu
```

`Cargo.toml` — from crates.io:

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
samp = { package = "rust-samp", version = "3" }
log  = "0.4"
```

Or via git (any version, including v3.0.0 and earlier, which are not
on crates.io):

```toml
[dependencies]
samp = { git = "https://github.com/NullSablex/rust-samp.git", tag = "vX.Y.Z" }
```

The package is published as `rust-samp` to avoid colliding with the
upstream `samp-rs` fork on the registry. The `package = "rust-samp"`
alias keeps source-level `use samp::prelude::*;` imports unchanged.

`src/lib.rs`:

```rust
use samp::prelude::*;
use samp::{native, initialize_plugin, SampPlugin};

#[derive(SampPlugin, Default)]
struct Hello;

impl Hello {
    #[native(name = "Hello_Greet")]
    fn greet(_amx: &Amx, name: &AmxString, out: UnsizedBuffer, size: usize) -> AmxResult<bool> {
        out.write_str(size, &format!("Hello, {}!", &**name))?;
        Ok(true)
    }
}

initialize_plugin!(type: Hello, natives: [Hello::greet]);
```

```sh
cargo build --release --target i686-unknown-linux-gnu
```

Drop the resulting `.so` into the server's `plugins/`. Full walkthrough in
[docs/first-plugin.md](docs/first-plugin.md).

## Workspace

| Crate          | Purpose                                                              |
| -------------- | -------------------------------------------------------------------- |
| `samp`         | Main crate — depend on this one.                                     |
| `samp-sdk`     | Low-level bindings: AMX VM + Open Multiplayer component ABI.         |
| `samp-codegen` | Procedural macros (`#[native]`, `initialize_plugin!`, `SampPlugin`). |

Each crate is versioned on its own: a repository release (`v3.x.y`,
the GitHub tag) bundles whatever crate versions it lists in the
[CHANGELOG](CHANGELOG.md), so the crate numbers on crates.io need not
match the release number.

Edition 2024, workspace `resolver = "3"`. Target: **i686** — both servers
are 32-bit.

## Platform matrix

| Target                    | SA-MP | Native Open Multiplayer | Build command                                       |
| ------------------------- | :---: | :---------------------: | --------------------------------------------------- |
| `i686-unknown-linux-gnu`  |   ✅   |  ✅ (Itanium ABI)        | `cargo build`                                       |
| `i686-pc-windows-msvc`    |   ✅   |  ✅ (MSVC ABI)           | `cargo xwin build --xwin-arch x86` (from Linux)     |
| `i686-pc-windows-gnu`     |   ✅   |  ❌                     | `cargo build --features samp-only`                  |

## Feature flags

- *(default)* — SA-MP exports + Open Multiplayer `ComponentEntryPoint`.
- `samp-only` — opt out of the Open Multiplayer code path; plugin still
  loads on Open Multiplayer in legacy mode. Declare it on the plugin as
  `samp-only = ["samp/samp-only"]` and build with `--features samp-only`, so
  the plugin's own `#[cfg(feature = "samp-only")]` agrees with the SDK.
- `encoding` — string conversion for the code pages servers run (Windows-1250
  through 1257, ISO-8859-2, UTF-8 and the rest of the WHATWG set) via
  `encoding_rs`.
- `debug` — `samp::debug`: the AMX_DBG debug-info parser plus the opcode
  helpers (numbering, instruction sizes, the computed-goto `OpcodeMap`) and
  call-stack walking, for building debuggers and tooling on the VM (see
  [VM Debugging](docs/vm-debugging.md)).
- `compression` — gzip-compress rotated log archives
  (`LoggerConfig::compress_archives`); pulls in `flate2`.

## Examples

| Path                                      | Highlights                                                                |
| ----------------------------------------- | ------------------------------------------------------------------------- |
| [`examples/hello`](examples/hello/)       | Minimal plugin (`#[derive(SampPlugin)]`, `&AmxString`, `write_str`).      |
| [`examples/counter`](examples/counter/)   | Stateful plugin: `on_tick`, `Ref<i32>`, background work, native open.mp events and entities. |
| [`examples/advanced`](examples/advanced/) | Memcache plugin: custom `AmxCell`, `encoding` feature, layered `fern`.    |
| [`examples/sink-demo`](examples/sink-demo/) | External log sink: end-to-end Sentry integration via the `Sink` trait.  |
| [`examples/omp-showcase`](examples/omp-showcase/) | Test harness: runs every generated open.mp wrapper on a live server — entities, an NPC as player, set/get round trips. |

## Documentation

Full user docs under [`docs/`](docs/) (Zensical). Starting points:

- [Introduction](docs/index.md) and [Setup](docs/setup.md).
- [First plugin](docs/first-plugin.md) and [Plugin anatomy](docs/plugin-anatomy.md).
- [Native Open Multiplayer support](docs/omp-native.md) and
  [talking to the server directly](docs/omp-interfaces.md).
- [Background work](docs/threads.md) and [plugin configuration](docs/config.md).
- [Logging](docs/logging.md), [Diagnostics](docs/diagnostics.md) and [VM Debugging](docs/vm-debugging.md).
- [API reference](docs/api-reference.md) and [Migration guide](docs/migration.md).

## License

MIT — see [LICENSE](LICENSE).
