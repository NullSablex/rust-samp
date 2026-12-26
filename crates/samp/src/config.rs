//! Plugin configuration files in the dotenv style.
//!
//! Plugins read a `KEY=value` file for what scripts should not hard-code:
//! hosts, credentials, limits. The rules are dotenv's, so one file can serve a
//! plugin and a shell alike:
//!
//! - `#` starts a comment at the start of a line or after whitespace, never
//!   mid-token: `password=hunter#2` keeps the `#`. A line starting with `;`
//!   is a comment too.
//! - A leading `export ` is ignored. Only the first `=` splits, so a value may
//!   contain more.
//! - `'single quotes'` are literal. `"double quotes"` process `\n`, `\r`, `\t`,
//!   `\\` and `\"`; an unknown escape keeps its backslash, so a Windows path
//!   survives. Quoting is how a value keeps leading or trailing spaces.
//! - `${NAME}` in an unquoted or double-quoted value is replaced by the
//!   environment variable `NAME`, which keeps secrets out of the file. A bare
//!   `$` is left alone.
//! - Keys are case-insensitive. A UTF-8 BOM is skipped.
//!
//! ```rust,no_run
//! use samp::config::Config;
//!
//! let config = Config::load("scriptfiles/mysql.cfg")
//!     .unwrap_or_default()
//!     // MYSQL_HOST in the environment wins over `host` in the file.
//!     .with_env("MYSQL_");
//! let host = config.get("host").unwrap_or("127.0.0.1");
//! let port: u16 = config.get_as("port").transpose().ok().flatten().unwrap_or(3306);
//! # let _ = (host, port);
//! ```
//!
//! Values are never logged by this module: they are often secrets.

use std::collections::BTreeMap;
use std::path::Path;

/// A larger "config file" is almost certainly the wrong file.
pub const MAX_BYTES: u64 = 1024 * 1024;

/// Why a file could not be read.
#[derive(Debug)]
pub enum ConfigError {
    /// The file could not be opened or read.
    Io(std::io::Error),
    /// The file is over [`MAX_BYTES`].
    TooLarge(u64),
    /// The file is not UTF-8.
    NotUtf8,
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "cannot read the config file: {e}"),
            Self::TooLarge(n) => write!(
                f,
                "the config file is {n} bytes, over the {MAX_BYTES} limit"
            ),
            Self::NotUtf8 => f.write_str("the config file is not UTF-8"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// A parsed configuration: keys (lowercase) and their values.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    values: BTreeMap<String, String>,
    unset: Vec<String>,
}

impl Config {
    /// Parses `KEY=value` lines. Never fails: a line that is not a setting is
    /// skipped, as dotenv does.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut config = Self::default();
        let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        for line in text.lines() {
            if let Some((key, value)) = config.parse_line(line) {
                config.values.insert(key, value);
            }
        }
        config
    }

    /// Reads and parses a file.
    ///
    /// # Errors
    /// The file cannot be read, is over [`MAX_BYTES`], or is not UTF-8.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        use std::io::Read;
        let file = std::fs::File::open(path).map_err(ConfigError::Io)?;
        let mut bytes = Vec::new();
        // One byte past the limit tells "exactly at the limit" from "over".
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(ConfigError::Io)?;
        let len = bytes.len() as u64;
        if len > MAX_BYTES {
            return Err(ConfigError::TooLarge(len));
        }
        let text = String::from_utf8(bytes).map_err(|_| ConfigError::NotUtf8)?;
        Ok(Self::parse(&text))
    }

    /// Overlays the process environment: `PREFIXKEY` (any case of `KEY`)
    /// replaces `key`. For deployments that pass settings as variables.
    #[must_use]
    pub fn with_env(mut self, prefix: &str) -> Self {
        let prefix = prefix.to_ascii_lowercase();
        for (name, value) in std::env::vars() {
            let name = name.to_ascii_lowercase();
            if let Some(key) = name.strip_prefix(&prefix)
                && !key.is_empty()
            {
                self.values.insert(key.to_owned(), value);
            }
        }
        self
    }

    /// The value of `key`, case-insensitively.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values
            .get(&key.to_ascii_lowercase())
            .map(String::as_str)
    }

    /// The value of `key` parsed as `T`: `None` when unset, `Some(Err)` when
    /// set but not a `T` — worth telling the admin about.
    ///
    /// # Errors
    /// The value does not parse as `T`.
    pub fn get_as<T: std::str::FromStr>(&self, key: &str) -> Option<Result<T, T::Err>> {
        self.get(key).map(|v| v.trim().parse())
    }

    /// The value of `key` as a flag: `true`/`yes`/`on`/`1` or
    /// `false`/`no`/`off`/`0`, any case. `None` when unset or neither.
    #[must_use]
    pub fn flag(&self, key: &str) -> Option<bool> {
        match self.get(key)?.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Some(true),
            "false" | "no" | "off" | "0" => Some(false),
            _ => None,
        }
    }

    /// Sets `key`, replacing any value.
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.values.insert(key.to_ascii_lowercase(), value.into());
    }

    /// Keys and values, keys in order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.values.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// Environment variables a `${NAME}` referred to that were not set; they
    /// expanded to nothing. Worth a warning: it is usually a variable the
    /// service forgot to pass.
    #[must_use]
    pub fn unset_variables(&self) -> &[String] {
        &self.unset
    }

    fn parse_line(&mut self, raw: &str) -> Option<(String, String)> {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            return None;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let (key, rest) = line.split_once('=')?;
        let key = key.trim().to_ascii_lowercase();
        if key.is_empty() {
            return None;
        }
        let rest = rest.trim();
        let value = if let Some(inner) = quoted(rest, '\'') {
            inner.to_owned()
        } else if let Some(inner) = quoted(rest, '"') {
            self.expand(&unescape(inner))
        } else {
            self.expand(strip_inline_comment(rest).trim_end())
        };
        Some((key, value))
    }

    fn expand(&mut self, value: &str) -> String {
        let mut out = String::with_capacity(value.len());
        let mut rest = value;
        while let Some(start) = rest.find("${") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            let Some(end) = after.find('}') else {
                // No closing brace: text, not a reference.
                out.push_str(&rest[start..]);
                return out;
            };
            let name = &after[..end];
            match std::env::var(name) {
                Ok(found) => out.push_str(&found),
                Err(_) => self.unset.push(name.to_owned()),
            }
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        out
    }
}

fn quoted(s: &str, quote: char) -> Option<&str> {
    (s.len() >= 2 && s.starts_with(quote) && s.ends_with(quote)).then(|| &s[1..s.len() - 1])
}

/// A `#` only ends the value after whitespace: a password with a `#` in it
/// is not silently truncated.
fn strip_inline_comment(rest: &str) -> &str {
    let mut after_space = true;
    for (i, ch) in rest.char_indices() {
        if ch == '#' && after_space {
            return &rest[..i];
        }
        after_space = ch.is_whitespace();
    }
    rest
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dotenv_rules() {
        let config = Config::parse(
            "\u{FEFF}# comment\n\
             ; also a comment\n\
             export HOST = db.local \n\
             password=hunter#2\n\
             note = kept # dropped\n\
             spaced='  two  '\n\
             path=\"C:\\dir\\n\\q\"\n\
             eq=a=b\n\
             =orphan\n\
             not a setting\n",
        );
        assert_eq!(config.get("host"), Some("db.local"));
        assert_eq!(config.get("HOST"), Some("db.local"));
        assert_eq!(config.get("password"), Some("hunter#2"));
        assert_eq!(config.get("note"), Some("kept"));
        assert_eq!(config.get("spaced"), Some("  two  "));
        assert_eq!(config.get("path"), Some("C:\\dir\n\\q"));
        assert_eq!(config.get("eq"), Some("a=b"));
        assert_eq!(config.iter().count(), 6);
    }

    #[test]
    fn typed_reads() {
        let config = Config::parse("port=3306\nbad=x\non=Yes\noff=0\nweird=maybe");
        assert_eq!(config.get_as::<u16>("port"), Some(Ok(3306)));
        assert!(matches!(config.get_as::<u16>("bad"), Some(Err(_))));
        assert!(config.get_as::<u16>("missing").is_none());
        assert_eq!(config.flag("on"), Some(true));
        assert_eq!(config.flag("off"), Some(false));
        assert_eq!(config.flag("weird"), None);
    }

    #[test]
    #[cfg_attr(miri, ignore = "reads the process environment")]
    fn environment_references_and_overlay() {
        let home = std::env::var("PATH").unwrap();
        let config = Config::parse(
            "a=${PATH}/x\nb=\"${PATH}\"\nc='${PATH}'\nd=$PATH\ne=${SAMP_TEST_SURELY_UNSET}!\nf=${open",
        );
        assert_eq!(config.get("a"), Some(format!("{home}/x").as_str()));
        assert_eq!(config.get("b"), Some(home.as_str()));
        assert_eq!(config.get("c"), Some("${PATH}"));
        assert_eq!(config.get("d"), Some("$PATH"));
        assert_eq!(config.get("e"), Some("!"));
        assert_eq!(config.get("f"), Some("${open"));
        assert_eq!(config.unset_variables(), ["SAMP_TEST_SURELY_UNSET"]);

        // `PATH` itself under an empty-after-prefix name is ignored; the
        // overlay maps `PA` + `TH` to `th`.
        let overlaid = Config::parse("th=file").with_env("PA");
        assert_eq!(overlaid.get("th"), Some(home.as_str()));
    }

    #[test]
    #[cfg_attr(miri, ignore = "file I/O is outside Miri's isolation")]
    fn loading_refuses_an_oversized_file() {
        let dir = std::env::temp_dir().join(format!("samp-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let small = dir.join("ok.cfg");
        std::fs::write(&small, "k=v\n").unwrap();
        assert_eq!(Config::load(&small).unwrap().get("k"), Some("v"));

        let big = dir.join("big.cfg");
        std::fs::write(&big, vec![b'#'; usize::try_from(MAX_BYTES).unwrap() + 1]).unwrap();
        assert!(matches!(Config::load(&big), Err(ConfigError::TooLarge(_))));
        assert!(matches!(
            Config::load(dir.join("absent.cfg")),
            Err(ConfigError::Io(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
