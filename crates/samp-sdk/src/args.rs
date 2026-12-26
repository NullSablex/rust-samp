//! Parsing of arguments from a Pawn native call.
//!
//! The AMX delivers arguments in a `*mut i32` pointer where:
//! - `args[0]` = number of bytes used by the arguments (not the count)
//! - `args[1..]` = the cells with each argument, in signature order
//!
//! This module wraps that indirection and converts each cell to the correct
//! Rust type via [`AmxCell`].

use crate::amx::Amx;
use crate::call::Arg;
use crate::cell::{AmxCell, AmxString, Ref};
use crate::error::{AmxError, AmxResult};

/// Typed list of arguments for a native function.
///
/// Generally the `#[native]` proc macro builds and consumes an `Args` automatically
/// — call manually only in `raw` natives that receive `(amx, args)` directly.
pub struct Args<'a> {
    amx: &'a Amx,
    params: *const i32,
    offset: usize,
}

impl<'a> Args<'a> {
    /// Builds from the `Amx` and the `args` pointer received by the native.
    ///
    /// # Example
    /// ```
    /// use samp_sdk::args::Args;
    /// use samp_sdk::amx::Amx;
    /// use samp_sdk::cell::AmxString;
    /// # use samp_sdk::raw::types::AMX;
    ///
    /// // native RawNative(const say_that[]);
    /// extern "C" fn raw_native(amx: *mut AMX, args: *mut i32) -> i32 {
    ///     # let amx_exports = 0;
    ///     let amx = Amx::new(amx, amx_exports);
    ///     let mut args = unsafe { Args::from_raw(&amx, args) };
    ///     let Some(text) = args.next_arg::<AmxString>() else { return 0 };
    ///     println!("RawNative: {}", &*text);
    ///     1
    /// }
    /// ```
    #[deprecated(
        since = "3.7.0",
        note = "safe constructor over an unchecked pointer; use the `unsafe` `Args::from_raw`"
    )]
    // Kept safe until the next major so existing code still compiles; the
    // deprecation points to the `unsafe` replacement.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    #[must_use]
    pub fn new(amx: &'a Amx, params: *const i32) -> Args<'a> {
        // SAFETY: none — this is the unsoundness the deprecation is about.
        unsafe { Args::from_raw(amx, params) }
    }

    /// Builds from the `Amx` and the `args` pointer received by the native.
    ///
    /// # Safety
    /// `params` must point to the parameter block the VM passed to the native
    /// (or one laid out the same way): `params[0]` holds the argument size in
    /// bytes, followed by that many bytes of argument cells, all readable for
    /// as long as the `Args` lives.
    #[must_use]
    pub unsafe fn from_raw(amx: &'a Amx, params: *const i32) -> Args<'a> {
        Args {
            amx,
            params,
            offset: 0,
        }
    }

    /// Next argument in signature order. `None` at the end of the list.
    pub fn next_arg<T: AmxCell<'a> + 'a>(&mut self) -> Option<T> {
        let result = self.get(self.offset);
        self.offset += 1;

        result
    }

    /// Argument at position `offset` (zero-indexed). `None` if out of bounds.
    #[must_use]
    pub fn get<T: AmxCell<'a> + 'a>(&self, offset: usize) -> Option<T> {
        if offset >= self.count() {
            return None;
        }

        unsafe { T::from_raw(self.amx, self.params.add(offset + 1).read()).ok() }
    }

    /// Reads the variadic tail of a native the way `format` describes it, from
    /// the cursor on: one argument per letter, `d`/`i` an integer, `f` a float,
    /// `s` a string.
    ///
    /// This is the `CallLocalFunction` convention: a native declared as
    /// `native Foo(const callback[], const format[], {Float, _}:...)` gets each
    /// variadic argument **by reference**, and only the format says what is
    /// behind it. The values are copied out into owned [`Arg`]s, ready to cross
    /// to another thread and be passed to [`Amx::call_public`] later.
    ///
    /// ```rust,no_run
    /// # use samp_sdk::{amx::Amx, args::Args, cell::AmxString, error::AmxResult};
    /// # fn native(amx: &Amx, mut args: Args) -> AmxResult<()> {
    /// let callback = args.next_arg::<AmxString>().ok_or(samp_sdk::error::AmxError::Params)?;
    /// let format = args.next_arg::<AmxString>().ok_or(samp_sdk::error::AmxError::Params)?;
    /// let captured = args.next_format(&format)?;
    /// // ... later, on the main thread:
    /// amx.call_public(&callback, captured.as_slice())?;
    /// # Ok(()) }
    /// ```
    ///
    /// # Errors
    ///
    /// [`AmxError::Params`] for a letter other than those four, or when the
    /// script passed fewer arguments than the format names. Nothing is
    /// skipped: guessing past a bad letter would misread every argument after
    /// it.
    ///
    /// [`Arg`]: crate::call::Arg
    /// [`Amx::call_public`]: crate::amx::Amx::call_public
    /// [`AmxError::Params`]: crate::error::AmxError::Params
    pub fn next_format(&mut self, format: &str) -> AmxResult<Vec<Arg>> {
        format
            .chars()
            .map(|letter| {
                let arg = match letter {
                    'd' | 'i' => self.next_arg::<Ref<i32>>().map(|v| Arg::Int(*v)),
                    'f' => self.next_arg::<Ref<f32>>().map(|v| Arg::Float(*v)),
                    's' => self
                        .next_arg::<AmxString>()
                        .map(|v| Arg::Str(v.to_string())),
                    _ => None,
                };
                arg.ok_or(AmxError::Params)
            })
            .collect()
    }

    /// Resets the [`next_arg`] cursor back to the start of the list.
    ///
    /// [`next_arg`]: Args::next_arg
    pub fn reset(&mut self) {
        self.offset = 0;
    }

    /// Moves the [`next_arg`] cursor to argument `offset` (0-based), for a
    /// native that read the leading arguments with [`get`](Args::get) and
    /// wants the rest from the cursor.
    ///
    /// [`next_arg`]: Args::next_arg
    pub fn seek(&mut self, offset: usize) {
        self.offset = offset;
    }

    /// How many arguments were received.
    ///
    /// Reads from `args[0]` (total bytes) and divides by 4 (cell size).
    /// Negative or zero values return `0` — defense against dirty pointers.
    #[must_use]
    pub fn count(&self) -> usize {
        let raw = unsafe { self.params.read() };
        if raw <= 0 {
            return 0;
        }
        // `raw > 0` was validated above; `/ 4` keeps it positive.
        #[allow(clippy::cast_sign_loss)]
        let count = (raw / 4) as usize;
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_with_zero_returns_zero() {
        let data: [i32; 1] = [0];
        let amx = Amx::new(std::ptr::null_mut(), 0);
        let args = unsafe { Args::from_raw(&amx, data.as_ptr()) };
        assert_eq!(args.count(), 0);
    }

    #[test]
    fn count_with_negative_returns_zero() {
        let data: [i32; 1] = [-8];
        let amx = Amx::new(std::ptr::null_mut(), 0);
        let args = unsafe { Args::from_raw(&amx, data.as_ptr()) };
        assert_eq!(args.count(), 0);
    }

    #[test]
    fn count_with_valid_args() {
        // 3 arguments = 12 bytes (3 * 4)
        let data: [i32; 4] = [12, 100, 200, 300];
        let amx = Amx::new(std::ptr::null_mut(), 0);
        let args = unsafe { Args::from_raw(&amx, data.as_ptr()) };
        assert_eq!(args.count(), 3);
    }

    #[test]
    fn get_out_of_bounds_returns_none() {
        let data: [i32; 2] = [4, 42]; // 1 argument
        let amx = Amx::new(std::ptr::null_mut(), 0);
        let args = unsafe { Args::from_raw(&amx, data.as_ptr()) };
        // offset == count should return None
        assert!(args.get::<crate::cell::Ref<i32>>(1).is_none());
    }

    #[test]
    fn reset_resets_offset() {
        let data: [i32; 1] = [0];
        let amx = Amx::new(std::ptr::null_mut(), 0);
        let mut args = unsafe { Args::from_raw(&amx, data.as_ptr()) };
        args.offset = 5;
        args.reset();
        assert_eq!(args.offset, 0);
    }

    fn lcg(seed: &mut u64) -> u32 {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (*seed >> 33) as u32
    }

    #[test]
    fn count_never_negative_or_absurd() {
        // Whatever the header cell holds (including negatives and huge values),
        // count() stays non-negative and consistent with `raw / 4`.
        let mut seed = 0xA5A5_1234_9999_0001u64;
        for _ in 0..4000 {
            let raw = lcg(&mut seed) as i32; // full i32 range incl. negatives
            let data: [i32; 1] = [raw];
            let amx = Amx::new(std::ptr::null_mut(), 0);
            let args = unsafe { Args::from_raw(&amx, data.as_ptr()) };
            let count = args.count();
            if raw <= 0 {
                assert_eq!(count, 0);
            } else {
                assert_eq!(count, (raw / 4) as usize);
            }
        }
    }

    #[test]
    fn get_beyond_count_is_none() {
        // A header claiming 2 args: any index >= 2 must be None, never an OOB read.
        let data: [i32; 3] = [2 * 4, 11, 22];
        let amx = Amx::new(std::ptr::null_mut(), 0);
        let args = unsafe { Args::from_raw(&amx, data.as_ptr()) };
        assert!(args.get::<crate::cell::Ref<i32>>(2).is_none());
        assert!(args.get::<crate::cell::Ref<i32>>(999).is_none());
    }
}
