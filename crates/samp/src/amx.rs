//! Re-exports the SDK's `Amx` API and adds a global registry of active
//! instances + an opaque identity to pass between callbacks.

pub use samp_sdk::amx::*;
use samp_sdk::raw::types::AMX;

use crate::runtime::Runtime;

/// Locates a live `&Amx` by its [`AmxIdent`].
///
/// Useful when the plugin stores the `ident` in a structure and needs to
/// retrieve the `Amx` later (e.g. a list of scripts subscribed to an event).
/// Returns `None` if the AMX has already been unloaded by the server.
#[inline]
#[must_use]
pub fn get<'a>(ident: AmxIdent) -> Option<&'a Amx> {
    let rt = Runtime::get();
    rt.amx_list()
        .iter()
        .find(|(k, _)| *k == ident)
        .map(|(_, v)| &**v)
}

/// Every script the server has loaded, as identities.
///
/// A plugin that has to reach all of them — announcing something to the
/// gamemode and each filterscript, say — has no other way to enumerate them;
/// [`get`] only answers about a script whose ident is already in hand.
///
/// Identities are returned, not `&Amx`, because the list changes as the server
/// loads and unloads scripts: resolve each one with [`get`] at the moment you
/// use it, and a `None` is a script that went away in between.
///
/// ```rust,no_run
/// # use samp::exec_public;
/// for script in samp::amx::loaded() {
///     if let Some(amx) = samp::amx::get(script) {
///         let _ = exec_public!(amx, "OnPluginReady");
///     }
/// }
/// ```
#[must_use]
pub fn loaded() -> Vec<AmxIdent> {
    Runtime::get()
        .amx_list()
        .iter()
        .map(|(ident, _)| *ident)
        .collect()
}

/// How many scripts are loaded.
///
/// Cheaper than [`loaded`] when the count is all that is wanted, such as a
/// diagnostics native.
#[must_use]
pub fn count() -> usize {
    Runtime::get().amx_list().len()
}

/// Calls `name` in the first loaded script that defines it, in load order.
///
/// The usual target of a reply whose script is not known: a callback name the
/// script passed to a native earlier. Running it only once matters — with a
/// gamemode and filterscripts sharing the name, a broadcast would handle one
/// result twice.
///
/// Returns `None` when no script defines the public, otherwise what the call
/// returned.
///
/// ```rust,no_run
/// # use samp::call::Arg;
/// # fn reply(callback: &str, captured: &[Arg]) {
/// if samp::amx::call_first(callback, captured).is_none() {
///     // Nobody declared it: a typo in the script's callback name.
/// }
/// # }
/// ```
pub fn call_first<A>(name: &str, args: A) -> Option<samp_sdk::error::AmxResult<i32>>
where
    A: Copy + for<'a> samp_sdk::call::PublicArgs<'a>,
{
    loaded().into_iter().find_map(|script| {
        let amx = get(script)?;
        let index = amx.find_public(name).ok()?;
        Some(amx.call_public_at(index, args))
    })
}

/// Calls `name` in every loaded script that defines it, in load order, and
/// returns how many ran it.
///
/// For announcements every script may care about — the gamemode and each
/// filterscript — such as "the connection is ready". A failing call does not
/// stop the others.
pub fn broadcast<A>(name: &str, args: A) -> usize
where
    A: Copy + for<'a> samp_sdk::call::PublicArgs<'a>,
{
    loaded()
        .into_iter()
        .filter_map(get)
        .filter_map(|amx| Some((amx, amx.find_public(name).ok()?)))
        .filter(|(amx, index)| amx.call_public_at(*index, args).is_ok())
        .count()
}

/// A script's global variable, kept past the native that received it.
///
/// A native gets a reference to a script variable only for the duration of
/// the call. Binding it — an ORM column, a value filled in when a query
/// returns — means storing the script and the address, and writing later.
/// Keeping a raw pointer for that is a crash waiting for the next gamemode
/// restart; `GlobalVar` resolves the script and re-checks the range on every
/// access, so a script that went away is an error, not a write into freed
/// memory.
///
/// Only global (and `static`) variables qualify, see [`Amx::global`]: a
/// local's address means nothing once its native returns.
///
/// ```rust,no_run
/// # use samp::prelude::*;
/// # use samp::amx::GlobalVar;
/// # fn bind(amx: &Amx, score: Ref<i32>) -> AmxResult<GlobalVar> {
/// // In the native: remember where `score` lives.
/// let var = GlobalVar::new(amx, score.address(), 1)?;
/// // Later, on the main thread:
/// var.write_int(42)?;
/// # Ok(var)
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobalVar {
    script: AmxIdent,
    address: i32,
    cells: usize,
}

impl GlobalVar {
    /// Binds `cells` cells at `address` in `amx`, checking the range now.
    ///
    /// # Errors
    /// As [`Amx::global`]: the range is not in the static data segment.
    pub fn new(amx: &Amx, address: i32, cells: usize) -> samp_sdk::error::AmxResult<Self> {
        amx.global(address, cells)?;
        Ok(Self {
            script: amx.ident(),
            address,
            cells,
        })
    }

    /// The script the variable belongs to.
    #[must_use]
    pub fn script(&self) -> AmxIdent {
        self.script
    }

    /// Size of the variable, in cells.
    #[must_use]
    pub fn cells(&self) -> usize {
        self.cells
    }

    /// Runs `f` with the variable's cells, resolved and checked now.
    ///
    /// # Errors
    /// `AmxError::NotFound` if the script was unloaded; otherwise as
    /// [`Amx::global`].
    pub fn with<R>(
        &self,
        f: impl FnOnce(&mut samp_sdk::cell::Buffer<'_>) -> R,
    ) -> samp_sdk::error::AmxResult<R> {
        let amx = get(self.script).ok_or(samp_sdk::error::AmxError::NotFound)?;
        let mut cells = amx.global(self.address, self.cells)?;
        Ok(f(&mut cells))
    }

    /// Reads the first cell as an integer.
    ///
    /// # Errors
    /// See [`with`](Self::with).
    pub fn read_int(&self) -> samp_sdk::error::AmxResult<i32> {
        self.with(|cells| cells[0])
    }

    /// Writes an integer into the first cell.
    ///
    /// # Errors
    /// See [`with`](Self::with).
    pub fn write_int(&self, value: i32) -> samp_sdk::error::AmxResult<()> {
        self.with(|cells| cells[0] = value)
    }

    /// Reads the first cell as a `Float:`.
    ///
    /// # Errors
    /// See [`with`](Self::with).
    pub fn read_float(&self) -> samp_sdk::error::AmxResult<f32> {
        self.with(|cells| f32::from_bits(cells[0].cast_unsigned()))
    }

    /// Writes a `Float:` into the first cell.
    ///
    /// # Errors
    /// See [`with`](Self::with).
    pub fn write_float(&self, value: f32) -> samp_sdk::error::AmxResult<()> {
        self.with(|cells| cells[0] = value.to_bits().cast_signed())
    }

    /// Writes `text` as a Pawn string, like [`Buffer::write_str`].
    ///
    /// # Errors
    /// See [`with`](Self::with); `AmxError::General` if it does not fit.
    pub fn write_str(&self, text: &str) -> samp_sdk::error::AmxResult<()> {
        self.with(|cells| cells.write_str(text))?
    }

    /// Reads the variable as a Pawn string, up to its terminator.
    ///
    /// # Errors
    /// See [`with`](Self::with); `AmxError::MemoryAccess` if no terminator lies
    /// within the variable, which a string written by Pawn always has.
    pub fn read_string(&self) -> samp_sdk::error::AmxResult<String> {
        let amx = get(self.script).ok_or(samp_sdk::error::AmxError::NotFound)?;
        let cells = amx.global(self.address, self.cells)?;
        if !is_terminated(&cells) {
            return Err(samp_sdk::error::AmxError::MemoryAccess);
        }
        Ok(
            <samp_sdk::cell::AmxString as samp_sdk::cell::AmxCell>::from_raw(amx, self.address)?
                .to_string(),
        )
    }
}

/// Whether a Pawn string in `cells` ends inside them. An unpacked string
/// (one character per cell, each at most 255) ends at a zero cell; a packed
/// one keeps four characters per cell, so it ends at a zero byte.
fn is_terminated(cells: &[i32]) -> bool {
    let packed = cells.first().is_some_and(|&c| c.cast_unsigned() > 0xFF);
    if packed {
        cells.iter().any(|c| c.to_be_bytes().contains(&0))
    } else {
        cells.contains(&0)
    }
}

/// Registers a freshly received `AMX*` in the global runtime.
///
/// Called by the `interlayer` in `AmxLoad`. Plugins normally do not invoke
/// this function directly.
#[inline]
pub fn add(amx: *mut AMX) {
    let rt = Runtime::get();
    rt.insert_amx(amx);
}

/// Stable identity of an `Amx` instance.
///
/// Wrapper around the pointer address — does not dereference, safe to keep
/// as a key in maps or pass between callbacks. To resolve back to an `&Amx`,
/// use [`get`].
#[derive(Debug, Clone, Copy, PartialEq, Hash, Eq)]
pub struct AmxIdent {
    ident: usize,
}

impl From<*mut AMX> for AmxIdent {
    fn from(ptr: *mut AMX) -> AmxIdent {
        AmxIdent {
            ident: ptr as usize,
        }
    }
}

/// Extensions over `Amx` specific to the `samp` crate (not part of the base SDK).
pub trait AmxExt {
    /// Opaque identity of the `Amx` — useful for maps and cross references.
    fn ident(&self) -> AmxIdent;
}

impl AmxExt for Amx {
    #[inline]
    fn ident(&self) -> AmxIdent {
        self.amx()
            .expect("Amx::ident() called with null pointer")
            .as_ptr()
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::is_terminated;

    #[test]
    fn a_string_must_end_inside_its_variable() {
        assert!(is_terminated(&[i32::from(b'a'), 0, 7]));
        assert!(!is_terminated(&[i32::from(b'a'), i32::from(b'b')]));
        // Packed "abcde": 'abcd' then 'e\0\0\0'.
        let packed = [0x6162_6364, 0x6500_0000];
        assert!(is_terminated(&packed));
        assert!(!is_terminated(&packed[..1]));
        assert!(!is_terminated(&[]));
    }
}
