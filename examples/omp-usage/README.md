# `omp-usage` — an open.mp component written against `samp::omp`

A small plugin the way an author would write one: no Pawn natives, handlers
registered in `on_omp_ready`, the Pawn VM reached through `IPawnComponent`.
It exists to measure the `samp::omp` surface by use, so it stays short.

## What it does

- **Players** — greets each player on connect and answers three commands:
  `/where` (position), `/net` (traffic counters) and `/scripts` (side script
  count, plus `IsPlayerConnected` called through the main script).
- **Network** — a `NetworkInEventHandler` on the legacy network counts every
  packet and RPC clients send; the totals are published as the `rust-samp`
  query rule, visible to any SA-MP query (`r` opcode).
- **Pawn** — on every AMX load, finds the matching `IPawnScript` among the
  main and side scripts, logs its id and calls `GetMaxPlayers` through
  `CallNativeArray`.

Patterns it shows: `samp::omp_handler_fn!` for the per-ABI calling
convention, `..XxxHandlerVTable::DEFAULT` so only the events used are
written, `Span::as_slice` to read a span the server returns,
`pawn_script_for_amx` to find a script from its `AMX*`, and `NativeParam`'s
constructors for `CallNativeArray`.

## Running it

```sh
cargo build --target i686-unknown-linux-gnu -p omp-usage
cargo xwin build --xwin-arch x86 --target i686-pc-windows-msvc -p omp-usage
```

Copy `libomp_usage.so` / `omp_usage.dll` into the server's `components/`.
Then connect a client and type the commands, or check the query rule:

```sh
python3 - <<'PY'
import socket, struct
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.settimeout(3)
s.sendto(b"SAMP" + bytes([127, 0, 0, 1]) + struct.pack("<H", 7777) + b"r", ("127.0.0.1", 7777))
print(s.recv(4096))
PY
```

In the first script's `on_amx_load`, `GetMaxPlayers` comes back `0`: the
server's native registry fills as scripts register, so it may not hold the
native yet. Later calls find it.
