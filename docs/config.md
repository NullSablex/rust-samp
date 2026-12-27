# Plugin Configuration

Plugins read a file for what scripts should not hard-code: hosts,
credentials, limits. `samp::config` reads `KEY=value` files with dotenv's
rules, so one file can serve a plugin and a shell alike:

```rust
use samp::config::Config;

let config = Config::load("scriptfiles/mysql.cfg")
    .unwrap_or_default()
    // MYSQL_HOST in the environment wins over `host` in the file.
    .with_env("MYSQL_");

let host = config.get("host").unwrap_or("127.0.0.1");
let port: u16 = config.get_as("port").transpose().ok().flatten().unwrap_or(3306);
let tls = config.flag("tls").unwrap_or(false);
```

## The file

```ini
# A comment. `;` at the start of a line is one too.
host = db.internal
export user = game        # a leading `export ` is ignored
password = ${DB_PASSWORD} # taken from the environment
motd = "Welcome!\nHave fun"
path = 'C:\Server\data'  # single quotes are literal
```

- `#` starts a comment at the start of a line or after whitespace, never
  mid-token: `password=hunter#2` keeps the `#`.
- Only the first `=` splits, so a value may contain more.
- `'single quotes'` are literal. `"double quotes"` process `\n`, `\r`, `\t`,
  `\\` and `\"`; an unknown escape keeps its backslash, so a Windows path
  survives. Quoting is how a value keeps leading or trailing spaces.
- `${NAME}` in an unquoted or double-quoted value is replaced by the
  environment variable `NAME`, which keeps secrets out of the file. A bare `$`
  is left alone. `unset_variables()` lists the names that were not set.
- Keys are case-insensitive. A UTF-8 BOM is skipped.

## Reading values

| Method | Returns |
| --- | --- |
| `get(key)` | `Option<&str>` |
| `get_as::<T>(key)` | `Option<Result<T, T::Err>>` — `None` when absent, `Err` when it does not parse |
| `flag(key)` | `Option<bool>` — `1/0`, `true/false`, `yes/no`, `on/off` |
| `iter()` | every pair |
| `set(key, value)` | overrides a value in code |

`Config::parse(text)` reads from a string; `Config::load(path)` from a file,
failing with `ConfigError` when it cannot be read. `with_env(prefix)` lets
`PREFIX_KEY` in the environment override `key`.

Values are never logged by this module: they are often secrets. Do the same
when reporting a bad value — name the key, not what it held.
