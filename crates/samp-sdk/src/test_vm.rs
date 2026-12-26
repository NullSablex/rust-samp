//! A tiny stand-in for the server's AMX, for tests that need a VM which
//! answers: addresses resolve, pushes land on a stack, the heap allocates, and
//! `exec` records the arguments a public would have received.
//!
//! Only the exports these tests touch are filled; every other slot stays empty
//! and the SDK reports it as `NotFound`, as it would for a real server.

use std::cell::RefCell;
use std::mem::MaybeUninit;

use crate::amx::Amx;
use crate::exports::Exports;
use crate::raw::types::AMX;

const CELLS: usize = 1024;

thread_local! {
    /// Arguments of each `exec`, in the order the public declares them.
    static CALLS: RefCell<Vec<(i32, Vec<i32>)>> = const { RefCell::new(Vec::new()) };
}

pub(crate) struct TestVm {
    // In `Vec`s, which keep their buffers in place and, unlike `Box`, do not
    // reassert unique access when moved: the `AMX` and the mocks hold raw
    // pointers into them for the life of the test. After construction they are
    // only reached through `cells` and `raw`, never through the `Vec`s.
    _data: Vec<i32>,
    cells: *mut i32,
    _raw: Vec<MaybeUninit<AMX>>,
    raw: *mut AMX,
    // Pointers, not integers: a function pointer read back from an integer
    // has no provenance, and calling it is undefined behaviour.
    table: Box<[*const (); 64]>,
}

impl TestVm {
    /// Data at `[0, 256)` cells for the test's own variables, heap above it,
    /// stack growing down from the top.
    pub(crate) fn new() -> Self {
        let mut data = vec![0i32; CELLS];
        let cells = data.as_mut_ptr();
        let mut raw = vec![MaybeUninit::<AMX>::zeroed()];
        let p = raw[0].as_mut_ptr();
        let mut vm = Self {
            _data: data,
            cells,
            _raw: raw,
            raw: p,
            table: Box::new([std::ptr::null(); 64]),
        };
        let base = cells.cast::<u8>();
        let top = i32::try_from(CELLS * 4).unwrap();
        unsafe {
            std::ptr::addr_of_mut!((*p).base).write_unaligned(base);
            std::ptr::addr_of_mut!((*p).data).write_unaligned(base);
            std::ptr::addr_of_mut!((*p).hea).write_unaligned(256 * 4);
            // The static data segment ends where the heap starts.
            std::ptr::addr_of_mut!((*p).hlw).write_unaligned(256 * 4);
            std::ptr::addr_of_mut!((*p).stk).write_unaligned(top);
            std::ptr::addr_of_mut!((*p).stp).write_unaligned(top);
        }
        vm.table[Exports::GetAddr as usize] = get_addr as *const ();
        vm.table[Exports::Push as usize] = push as *const ();
        vm.table[Exports::Allot as usize] = allot as *const ();
        vm.table[Exports::FindPublic as usize] = find_public as *const ();
        vm.table[Exports::Exec as usize] = exec as *const ();
        CALLS.with(|c| c.borrow_mut().clear());
        vm
    }

    pub(crate) fn amx(&self) -> Amx {
        Amx::new(self.raw, self.table.as_ptr().expose_provenance())
    }

    /// Writes `value` at the cell `address` (bytes) and returns the address.
    pub(crate) fn poke(&mut self, address: i32, value: i32) -> i32 {
        self.check(address, 1);
        unsafe {
            self.cells
                .add(usize::try_from(address / 4).unwrap())
                .write(value)
        };
        address
    }

    /// Writes `text` as a packed-per-cell Pawn string at `address`.
    pub(crate) fn poke_str(&mut self, address: i32, text: &str) -> i32 {
        self.check(address, text.len() + 1);
        let start = usize::try_from(address / 4).unwrap();
        for (i, byte) in text.bytes().chain([0]).enumerate() {
            unsafe { self.cells.add(start + i).write(i32::from(byte)) };
        }
        address
    }

    /// Reads back the Pawn string at `address`.
    pub(crate) fn peek_str(&self, address: i32) -> String {
        let start = usize::try_from(address / 4).unwrap();
        (start..CELLS)
            .map(|i| unsafe { self.cells.add(i).read() })
            .take_while(|&c| c != 0)
            .map(|c| char::from(u8::try_from(c).unwrap()))
            .collect()
    }

    fn check(&self, address: i32, cells: usize) {
        let start = usize::try_from(address / 4).unwrap();
        assert!(start + cells <= CELLS, "outside the test VM");
    }

    pub(crate) fn heap(&self) -> i32 {
        unsafe { std::ptr::addr_of!((*self.raw).hea).read_unaligned() }
    }

    pub(crate) fn stack(&self) -> i32 {
        unsafe { std::ptr::addr_of!((*self.raw).stk).read_unaligned() }
    }

    /// The `exec` calls so far: public index and arguments.
    pub(crate) fn calls() -> Vec<(i32, Vec<i32>)> {
        CALLS.with(|c| c.borrow().clone())
    }
}

/// `"Missing"` is the one public this VM lacks; every other name is index 0.
extern "C" fn find_public(_amx: *mut AMX, name: *const std::ffi::c_char, index: *mut i32) -> i32 {
    let name = unsafe { std::ffi::CStr::from_ptr(name) };
    if name.to_bytes() == b"Missing" {
        return 19; // AMX_ERR_NOTFOUND
    }
    unsafe { index.write(0) };
    0
}

extern "C" fn get_addr(amx: *mut AMX, address: i32, phys: *mut *mut i32) -> i32 {
    unsafe {
        let stp = (*amx).stp;
        if address < 0 || address >= stp {
            return 5; // AMX_ERR_MEMACCESS
        }
        let base = (*amx).base;
        phys.write(base.add(usize::try_from(address).unwrap()).cast());
    }
    0
}

extern "C" fn push(amx: *mut AMX, value: i32) -> i32 {
    unsafe {
        if (*amx).stk - 4 < (*amx).hea {
            return 3; // AMX_ERR_STACKERR
        }
        (*amx).stk -= 4;
        let slot = (*amx)
            .base
            .add(usize::try_from((*amx).stk).unwrap())
            .cast::<i32>();
        slot.write(value);
        (*amx).paramcount += 1;
    }
    0
}

extern "C" fn allot(amx: *mut AMX, cells: i32, amx_addr: *mut i32, phys: *mut i32) -> i32 {
    unsafe {
        let hea = (*amx).hea;
        if hea + cells * 4 > (*amx).stk {
            return 8; // AMX_ERR_HEAPLOW
        }
        amx_addr.write(hea);
        let ptr = (*amx).base.add(usize::try_from(hea).unwrap());
        // The ABI hands the physical address back in a cell.
        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
        phys.write(ptr as usize as i32);
        (*amx).hea = hea + cells * 4;
    }
    0
}

/// Pops what was pushed, the way `amx_Exec` does, and records it.
extern "C" fn exec(amx: *mut AMX, retval: *mut i32, index: i32) -> i32 {
    unsafe {
        let count = usize::try_from((*amx).paramcount).unwrap();
        let stk = usize::try_from((*amx).stk).unwrap();
        let top = (*amx).base.add(stk).cast::<i32>();
        let args: Vec<i32> = (0..count).map(|i| top.add(i).read()).collect();
        (*amx).stk += i32::try_from(count * 4).unwrap();
        (*amx).paramcount = 0;
        CALLS.with(|c| c.borrow_mut().push((index, args)));
        retval.write(0);
    }
    0
}
