//! The SDK against the real Pawn VM (`amx-testvm`): pushes, heap scopes,
//! string encodings and native arguments as the interpreter sees them, which
//! the unit tests' stand-ins can only imitate.
//!
//! The script is `crates/amx-testvm/fixtures/sdk.pwn`.
#![cfg(all(not(miri), target_pointer_width = "32"))]

use std::cell::RefCell;
use std::ffi::CStr;

use amx_testvm::Vm;
use samp_sdk::amx::Amx;
use samp_sdk::args::Args;
use samp_sdk::call::Arg;
use samp_sdk::cell::{AmxCell, AmxString, Ref, UnsizedBuffer};
use samp_sdk::error::AmxError;
use samp_sdk::raw::types::{AMX, AMX_NATIVE_INFO};

thread_local! {
    static EXPORTS: RefCell<usize> = const { RefCell::new(0) };
    static CAPTURED: RefCell<Vec<Arg>> = const { RefCell::new(Vec::new()) };
    /// Addresses of `g_Str`, `g_Array`, `g_Packed`, `g_Out`.
    static GLOBALS: RefCell<[i32; 4]> = const { RefCell::new([0; 4]) };
}

/// What a native receives, rebuilt into the SDK's types.
fn with_args<R>(amx: *mut AMX, params: *mut i32, f: impl FnOnce(&Amx, Args<'_>) -> R) -> R {
    let amx = Amx::new(amx, EXPORTS.with(|e| *e.borrow()));
    let args = unsafe { Args::from_raw(&amx, params) };
    f(&amx, args)
}

extern "C" fn test_echo(amx: *mut AMX, params: *mut i32) -> i32 {
    with_args(amx, params, |_, mut args| {
        args.next_arg::<i32>().unwrap() + 1
    })
}

extern "C" fn test_concat(amx: *mut AMX, params: *mut i32) -> i32 {
    with_args(amx, params, |_, mut args| {
        let dest = args.next_arg::<UnsizedBuffer>().unwrap();
        let size = usize::try_from(args.next_arg::<i32>().unwrap()).unwrap();
        let left = args.next_arg::<AmxString>().unwrap();
        let right = args.next_arg::<AmxString>().unwrap();
        let mut dest = dest.into_sized_buffer(size);
        dest.write_str(&format!("{left}{right}")).unwrap();
        1
    })
}

extern "C" fn test_capture(amx: *mut AMX, params: *mut i32) -> i32 {
    with_args(amx, params, |_, mut args| {
        let format = args.next_arg::<AmxString>().unwrap().to_string();
        let captured = args.next_format(&format).unwrap();
        CAPTURED.with(|c| *c.borrow_mut() = captured);
        1
    })
}

extern "C" fn test_set_ref(amx: *mut AMX, params: *mut i32) -> i32 {
    with_args(amx, params, |_, mut args| {
        let mut value = args.next_arg::<Ref<i32>>().unwrap();
        *value = 42;
        1
    })
}

extern "C" fn test_expose(amx: *mut AMX, params: *mut i32) -> i32 {
    with_args(amx, params, |_, mut args| {
        let mut addresses = [0; 4];
        for slot in &mut addresses {
            *slot = args.next_arg::<UnsizedBuffer>().unwrap().as_cell();
        }
        GLOBALS.with(|g| *g.borrow_mut() = addresses);
        1
    })
}

fn native(name: &'static CStr, func: extern "C" fn(*mut AMX, *mut i32) -> i32) -> AMX_NATIVE_INFO {
    AMX_NATIVE_INFO {
        name: name.as_ptr(),
        func,
    }
}

/// Loads the fixture, registers the test natives and runs `f`.
fn with_script(f: impl FnOnce(&Amx)) {
    let mut vm = Vm::fixture();
    EXPORTS.with(|e| *e.borrow_mut() = vm.exports());
    let amx = Amx::new(vm.amx().cast(), vm.exports());
    let natives = [
        native(c"Test_Echo", test_echo),
        native(c"Test_Concat", test_concat),
        native(c"Test_Capture", test_capture),
        native(c"Test_SetRef", test_set_ref),
        native(c"Test_Expose", test_expose),
    ];
    amx.register(&natives).unwrap();
    amx.call_public("Expose", ()).unwrap();
    f(&amx);
}

fn global(index: usize) -> i32 {
    GLOBALS.with(|g| g.borrow()[index])
}

fn pubvar(amx: &Amx, name: &str) -> i32 {
    *amx.find_pubvar::<i32>(name).unwrap()
}

#[test]
fn a_tuple_call_arrives_in_declaration_order() {
    with_script(|amx| {
        let result = amx
            .call_public("OnArgs", (21, 1.5f32, "hey", &[1, 2, 3, 4][..]))
            .unwrap();
        assert_eq!(result, 42);
        assert_eq!(pubvar(amx, "g_Int"), 21);
        assert_eq!(f32::from_bits(pubvar(amx, "g_Float").cast_unsigned()), 1.5);
        let text = amx.global(global(0), 32).unwrap();
        assert_eq!(
            &text[..4],
            [i32::from(b'h'), i32::from(b'e'), i32::from(b'y'), 0]
        );
        assert_eq!(&*amx.global(global(1), 4).unwrap(), [1, 2, 3, 4]);
    });
}

#[test]
fn a_runtime_list_matches_the_tuple_and_leaves_heap_and_stack_as_found() {
    with_script(|amx| {
        let (heap, stack) = (amx.heap(), amx.stack());
        let args = vec![
            Arg::Int(5),
            Arg::Float(2.0),
            Arg::Str("list".into()),
            Arg::Array(vec![9, 8, 7, 6]),
        ];
        assert_eq!(amx.call_public("OnArgs", &args).unwrap(), 10);
        assert_eq!(pubvar(amx, "g_Calls"), 1);
        assert_eq!(&*amx.global(global(1), 4).unwrap(), [9, 8, 7, 6]);
        assert_eq!((amx.heap(), amx.stack()), (heap, stack));
    });
}

#[test]
fn a_missing_public_is_not_found_and_pushes_nothing() {
    with_script(|amx| {
        let stack = amx.stack();
        let args = [Arg::Int(1)];
        assert!(matches!(
            amx.call_public("NoSuchPublic", args.as_slice()),
            Err(AmxError::NotFound)
        ));
        assert_eq!(amx.stack(), stack);
        // The VM still works after the refusal.
        assert_eq!(amx.call_public("OnNothing", ()).unwrap(), 7);
    });
}

#[test]
fn natives_read_values_strings_and_references() {
    with_script(|amx| {
        assert_eq!(amx.call_public("CallEcho", (41,)).unwrap(), 42);
        assert_eq!(amx.call_public("CallSetRef", ()).unwrap(), 42);
        amx.call_public("CallConcat", ()).unwrap();
        let out = AmxString::from_raw(amx, global(3)).unwrap();
        assert_eq!(out.to_string(), "foobar");
    });
}

#[test]
fn variadic_arguments_are_read_through_their_references() {
    with_script(|amx| {
        amx.call_public("CallCapture", ()).unwrap();
        let captured = CAPTURED.with(|c| c.borrow().clone());
        assert_eq!(
            captured,
            [Arg::Int(5), Arg::Float(1.25), Arg::Str("abc".into())]
        );
    });
}

#[test]
fn a_packed_string_decodes() {
    with_script(|amx| {
        amx.call_public("FillPacked", ()).unwrap();
        let packed = AmxString::from_raw(amx, global(2)).unwrap();
        assert_eq!(packed.to_string(), "packed!");
    });
}

#[test]
fn globals_resolve_and_the_heap_does_not() {
    with_script(|amx| {
        assert!(amx.global(global(3), 32).is_ok());
        let hlw = amx.hlw().unwrap();
        assert!(matches!(amx.global(hlw, 1), Err(AmxError::MemoryAccess)));
        assert!(matches!(
            amx.global(hlw - 4, 2),
            Err(AmxError::MemoryAccess)
        ));
    });
}
