# Building for both platforms

A plugin ships two binaries: a Linux `.so` and a Windows `.dll`, both 32-bit.

| Target | Server support | Built with |
| --- | --- | --- |
| `i686-unknown-linux-gnu` | SA-MP and native open.mp | `cargo build` |
| `i686-pc-windows-msvc` | SA-MP and native open.mp | `cargo xwin build` from Linux, `cargo build` on Windows |
| `i686-pc-windows-gnu` | SA-MP only | `cargo build`, with `samp-only` |

## The commands

```sh
# Linux (.so)
cargo build --release --target i686-unknown-linux-gnu

# Windows MSVC (.dll), cross-compiled from Linux
cargo install cargo-xwin
rustup target add i686-pc-windows-msvc
cargo xwin build --release --xwin-arch x86 --target i686-pc-windows-msvc

# Windows GNU (.dll), SA-MP only
cargo build --release --target i686-pc-windows-gnu --features samp-only
```

> `--xwin-arch x86` is not optional: without it `cargo-xwin` fetches only the
> x86_64 Windows libraries, and the i686 link fails to find `kernel32.lib`.

## Inside this repository: `cargo xtask dist`

The examples in this repository build for both platforms with one command,
which copies the two binaries into `dist/`:

```sh
cargo xtask dist -p counter                 # SA-MP + native open.mp
cargo xtask dist -p counter --samp-only     # SA-MP only (.dll through MinGW)
cargo xtask dist -p counter --profile dev
```

From a Linux host the `.dll` goes through `cargo xwin`; from a Windows host
the `.so` goes through `cross` (Docker). Missing Rust targets are added on the
way. A plugin in its own repository uses the commands above, or copies
`xtask/src/dist.rs` into an `xtask` of its own.

## Troubleshooting

| Symptom | Likely cause | Fix |
| --- | --- | --- |
| `lld-link: error: could not open 'kernel32.lib'` | `cargo-xwin` cached the x86_64 SDK only. | `rm -rf ~/.cache/cargo-xwin`, then build again with `--xwin-arch x86`. |
| `error[E0080]: OmpComponent: invalid size for the Itanium ABI` | The target is not i686. | Pass `--target i686-…`, or set it in `.cargo/config.toml`. |
| The server says the plugin failed to load | A stale binary in `target/`. | Rebuild before copying — an old artefact looks like a server bug. |
| Binary not found after a successful build | A different binary name. | Check `[package].name`; dashes become underscores. |
