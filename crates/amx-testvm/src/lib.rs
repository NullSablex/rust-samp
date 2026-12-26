//! The Pawn abstract machine, compiled from its C source, for tests.
//!
//! The SDK's unit tests answer the VM's calls with stand-ins; these run the
//! interpreter the server runs. A [`Vm`] loads a compiled script and hands out
//! what a server hands a plugin: the `AMX*` and the table of `amx_*`
//! functions, laid out in the order `samp_sdk::exports::Exports` reads them.
//!
//! Pointers come out untyped so this crate does not depend on the SDK it
//! tests; the caller casts them to its own `AMX` type.
//!
//! The VM is C code: tests using it cannot run under Miri.

use std::ffi::c_void;

/// `sdk.amx`, built from `fixtures/sdk.pwn`.
pub const FIXTURE: &[u8] = include_bytes!("../fixtures/sdk.amx");

/// Room for the C `AMX` struct, which is under 100 bytes on 32-bit targets.
const AMX_BYTES: usize = 256;

/// Slots in the exports table: the SDK's `Exports` enum has 49.
const EXPORTS: usize = 64;

macro_rules! amx_functions {
    ($($index:literal => $name:ident),* $(,)?) => {
        unsafe extern "C" {
            // Declared without their real signatures: only their addresses
            // are taken here, and the SDK calls them through its own types.
            $(fn $name();)*
        }

        fn exports_table() -> Box<[*const c_void; EXPORTS]> {
            let mut table = Box::new([std::ptr::null(); EXPORTS]);
            $(table[$index] = $name as *const c_void;)*
            table
        }
    };
}

// Indices follow `samp_sdk::exports::Exports`. The UTF-8 helpers and
// `amx_Align64` are not compiled in this configuration and stay empty.
amx_functions! {
    0 => amx_Align16,
    1 => amx_Align32,
    3 => amx_Allot,
    4 => amx_Callback,
    5 => amx_Cleanup,
    6 => amx_Clone,
    7 => amx_Exec,
    8 => amx_FindNative,
    9 => amx_FindPublic,
    10 => amx_FindPubVar,
    11 => amx_FindTagId,
    12 => amx_Flags,
    13 => amx_GetAddr,
    14 => amx_GetNative,
    15 => amx_GetPublic,
    16 => amx_GetPubVar,
    17 => amx_GetString,
    18 => amx_GetTag,
    19 => amx_GetUserData,
    20 => amx_Init,
    21 => amx_InitJIT,
    22 => amx_MemInfo,
    23 => amx_NameLength,
    24 => amx_NativeInfo,
    25 => amx_NumNatives,
    26 => amx_NumPublics,
    27 => amx_NumPubVars,
    28 => amx_NumTags,
    29 => amx_Push,
    30 => amx_PushArray,
    31 => amx_PushString,
    32 => amx_RaiseError,
    33 => amx_Register,
    34 => amx_Release,
    35 => amx_SetCallback,
    36 => amx_SetDebugHook,
    37 => amx_SetString,
    38 => amx_SetUserData,
    39 => amx_StrLen,
    44 => amx_PushStringLen,
    45 => amx_SetStringLen,
    47 => amx_Swap32,
}

type Init = unsafe extern "C" fn(amx: *mut c_void, program: *mut c_void) -> i32;
type Cleanup = unsafe extern "C" fn(amx: *mut c_void) -> i32;

const INIT: usize = 20;
const CLEANUP: usize = 5;

/// A loaded script.
pub struct Vm {
    amx: Box<[u64; AMX_BYTES / 8]>,
    // Owns the script's memory: code, data, heap and stack. The VM points
    // into it, so it is never touched from Rust after loading.
    _memory: Vec<u8>,
    table: Box<[*const c_void; EXPORTS]>,
}

impl Vm {
    /// Loads a compiled `.amx`.
    ///
    /// # Errors
    /// The file is too short for a header, or `amx_Init` refused it; the
    /// error is the `AMX_ERR_*` code (`-1` for a short file).
    pub fn load(program: &[u8]) -> Result<Self, i32> {
        // The header's `stp` is the memory the script needs in all, the
        // stack top; the file itself may be smaller (compact encoding).
        let stp = program
            .get(24..28)
            .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or(-1)?;
        let size = usize::try_from(stp).map_err(|_| -1)?.max(program.len());
        let mut memory = vec![0u8; size];
        memory[..program.len()].copy_from_slice(program);

        let mut vm = Self {
            amx: Box::new([0; AMX_BYTES / 8]),
            _memory: memory,
            table: exports_table(),
        };
        let amx = vm.amx();
        // SAFETY: the slot holds `amx_Init`, whose C signature this is.
        let init = unsafe { std::mem::transmute::<*const c_void, Init>(vm.table[INIT]) };
        let code = unsafe { init(amx, vm._memory.as_mut_ptr().cast()) };
        if code != 0 {
            return Err(code);
        }
        Ok(vm)
    }

    /// Loads [`FIXTURE`].
    ///
    /// # Panics
    /// If the fixture does not load, which means it was rebuilt wrongly.
    #[must_use]
    pub fn fixture() -> Self {
        Self::load(FIXTURE).expect("fixtures/sdk.amx loads")
    }

    /// The `AMX*`.
    #[must_use]
    pub fn amx(&mut self) -> *mut c_void {
        self.amx.as_mut_ptr().cast()
    }

    /// The address of the exports table, as a server passes it.
    #[must_use]
    pub fn exports(&self) -> usize {
        self.table.as_ptr().expose_provenance()
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        let amx = self.amx();
        // SAFETY: the slot holds `amx_Cleanup`, whose C signature this is.
        let cleanup = unsafe { std::mem::transmute::<*const c_void, Cleanup>(self.table[CLEANUP]) };
        unsafe { cleanup(amx) };
    }
}
