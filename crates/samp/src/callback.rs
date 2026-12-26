//! A Pawn callback captured in a native, to be called later.
//!
//! The usual shape of background work: a script calls something like
//! `mysql_tquery(conn, query, "OnLoaded", "dd", playerid, slot)`, the plugin
//! does the slow part off the main thread, and once it is done calls
//! `OnLoaded(playerid, slot)` back. Every plugin that does this wrote the same
//! code: read the name and the format, copy each variadic argument out through
//! its reference, push them back in reverse later, find the right script.
//! [`Callback`] is that code.
//!
//! ```rust,no_run
//! use samp::callback::Callback;
//! use samp::error::AmxError;
//! use samp::native;
//! use samp::prelude::*;
//! # struct Plugin { pool: samp::worker::Pool }
//! # impl SampPlugin for Plugin {}
//! impl Plugin {
//!     // native Query(const query[], const callback[], const format[], {Float, _}:...);
//!     #[native(name = "Query", raw)]
//!     fn query(&mut self, amx: &Amx, mut args: samp::args::Args) -> AmxResult<bool> {
//!         let sql = args.next_arg::<AmxString>().ok_or(AmxError::Params)?.to_string();
//!         let mut callback = Callback::capture(amx, &mut args)?;
//!         let queued = self.pool.submit(
//!             move || i32::try_from(sql.len()).unwrap_or(0), // ... the slow work ...
//!             move |rows| {
//!                 // Back on the main thread: the result goes first.
//!                 callback.prepend(samp::call::Arg::Int(rows));
//!                 let _ = callback.invoke();
//!             },
//!         );
//!         Ok(queued.is_ok())
//!     }
//! }
//! ```

use samp_sdk::amx::Amx;
use samp_sdk::args::Args;
use samp_sdk::call::Arg;
use samp_sdk::cell::AmxString;
use samp_sdk::error::{AmxError, AmxResult};

use crate::amx::{AmxExt, AmxIdent};

/// A public's name, the arguments to call it with, and the script to call it
/// in. `Send`, so it can ride along with work on another thread.
#[derive(Debug, Clone, PartialEq)]
pub struct Callback {
    name: String,
    args: Vec<Arg>,
    script: Option<AmxIdent>,
}

impl Callback {
    /// Reads, from the cursor of `args`: the callback name, the format, and
    /// the variadic arguments the format describes (see
    /// [`Args::next_format`]). The callback will be called in `amx`, the
    /// script that called the native.
    ///
    /// An empty name is the Pawn way of saying "no callback": the result is
    /// a [`Callback`] whose [`invoke`](Self::invoke) does nothing.
    ///
    /// # Errors
    /// `AmxError::Params` when the name or the format is missing, or the
    /// arguments do not match the format.
    pub fn capture(amx: &Amx, args: &mut Args<'_>) -> AmxResult<Self> {
        let name = args.next_arg::<AmxString>().ok_or(AmxError::Params)?;
        let format = args.next_arg::<AmxString>().ok_or(AmxError::Params)?;
        let captured = args.next_format(&format)?;
        Ok(Self {
            name: name.to_string(),
            args: captured,
            script: Some(amx.ident()),
        })
    }

    /// A callback built in Rust. Without a script it is called in the first
    /// loaded script that defines it; see [`in_script`](Self::in_script).
    pub fn new(name: impl Into<String>, args: Vec<Arg>) -> Self {
        Self {
            name: name.into(),
            args,
            script: None,
        }
    }

    /// Calls it in `script` only.
    #[must_use]
    pub fn in_script(mut self, script: AmxIdent) -> Self {
        self.script = Some(script);
        self
    }

    /// The public's name; empty when there is no callback.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The arguments it will be called with.
    #[must_use]
    pub fn args(&self) -> &[Arg] {
        &self.args
    }

    /// The script it will be called in, if fixed.
    #[must_use]
    pub fn script(&self) -> Option<AmxIdent> {
        self.script
    }

    /// Whether there is nothing to call.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.name.is_empty()
    }

    /// Puts `arg` before the captured arguments — the usual place for the
    /// result the callback reports.
    pub fn prepend(&mut self, arg: Arg) {
        self.args.insert(0, arg);
    }

    /// Puts `arg` after the captured arguments.
    pub fn push(&mut self, arg: Arg) {
        self.args.push(arg);
    }

    /// Calls the public. Must run on the main thread.
    ///
    /// Returns `None` when there is nothing to call: the name is empty, the
    /// script it belongs to was unloaded meanwhile (a gamemode restart), or
    /// no script defines it. Otherwise what the call returned.
    pub fn invoke(&self) -> Option<AmxResult<i32>> {
        if self.is_empty() {
            return None;
        }
        match self.script {
            Some(script) => {
                let amx = crate::amx::get(script)?;
                let index = amx.find_public(&self.name).ok()?;
                Some(amx.call_public_at(index, self.args.as_slice()))
            }
            None => crate::amx::call_first(&self.name, self.args.as_slice()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_name_calls_nothing() {
        let callback = Callback::new("", vec![Arg::Int(1)]);
        assert!(callback.is_empty());
        assert!(callback.invoke().is_none());
    }

    #[test]
    fn a_callback_for_a_script_that_is_gone_calls_nothing() {
        let _g = crate::test_support::exclusive();
        let gone = AmxIdent::from(std::ptr::without_provenance_mut(0xDEAD_0000));
        let callback = Callback::new("OnDone", Vec::new()).in_script(gone);
        assert!(callback.invoke().is_none());
    }

    #[test]
    fn the_result_goes_first_and_extras_go_last() {
        let mut callback = Callback::new("OnDone", vec![Arg::Int(7)]);
        callback.prepend(Arg::Int(1));
        callback.push(Arg::Str("x".into()));
        assert_eq!(
            callback.args(),
            [Arg::Int(1), Arg::Int(7), Arg::Str("x".into())]
        );
    }
}
