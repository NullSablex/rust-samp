//! `IEventDispatcher<H>`, for any handler type `H`, and the macro that writes
//! a handler.
//!
//! Every component hands out its events through the same template: a
//! dispatcher whose first slots add, remove and look up a handler. It declares
//! no destructor and no overload, so the slots are the declaration order on
//! both ABIs, and one generic wrapper serves every event group. The accessors
//! that return a dispatcher are generated (`objects_event_dispatcher`,
//! `npcs_event_dispatcher`, ...), and so are the handlers of the groups the SDK
//! does not write by hand.

use std::marker::PhantomData;

use super::vtable::call_vtable;

/// `IEventDispatcher<H>*` — held by pointer only.
#[repr(C)]
pub struct EventDispatcher<H> {
    _opaque: [u8; 0],
    _handler: PhantomData<*mut H>,
}

/// Where a handler runs relative to the others: `EventPriority` in `events.hpp`.
pub mod priority {
    /// Before every default-priority handler.
    pub const HIGHEST: i8 = -128;
    /// Before the default.
    pub const FAIRLY_HIGH: i8 = -64;
    /// What the header's default argument gives.
    pub const DEFAULT: i8 = 0;
    /// After the default.
    pub const FAIRLY_LOW: i8 = 63;
    /// After every default-priority handler.
    pub const LOWEST: i8 = 127;
}

const SLOT_ADD: usize = 0;
const SLOT_REMOVE: usize = 1;
const SLOT_COUNT: usize = 3;

/// `addEventHandler(handler, priority)`. `false` means the handler was
/// already registered, or the dispatcher is null.
///
/// # Safety
/// `dispatcher` must come from an accessor for the same `H`, and `handler`
/// must stay alive until it is removed — the server keeps the pointer.
pub unsafe fn add_event_handler<H>(
    dispatcher: *mut EventDispatcher<H>,
    handler: *mut H,
    priority: i8,
) -> bool {
    call_vtable!(
        dispatcher.cast::<u8>(),
        0,
        SLOT_ADD,
        // Any `H*` is one pointer; the type lives in the signature above.
        (*mut u8, i8) -> bool,
        (handler.cast::<u8>(), priority),
        false
    )
}

/// `removeEventHandler(handler)`. `false` means it was not registered.
///
/// # Safety
/// As for [`add_event_handler`].
pub unsafe fn remove_event_handler<H>(
    dispatcher: *mut EventDispatcher<H>,
    handler: *mut H,
) -> bool {
    call_vtable!(
        dispatcher.cast::<u8>(),
        0,
        SLOT_REMOVE,
        (*mut u8) -> bool,
        (handler.cast::<u8>()),
        false
    )
}

/// `count()` — how many handlers are registered.
///
/// # Safety
/// `dispatcher` must come from an accessor, or be null.
#[must_use]
pub unsafe fn event_handler_count<H>(dispatcher: *mut EventDispatcher<H>) -> usize {
    call_vtable!(dispatcher.cast::<u8>(), 0, SLOT_COUNT, () -> usize, (), 0)
}

/// `IIndexedEventDispatcher<H>*` — one handler list per index (an RPC or a
/// packet id), held by pointer only.
#[repr(C)]
pub struct IndexedEventDispatcher<H> {
    _opaque: [u8; 0],
    _handler: PhantomData<*mut H>,
}

// `count()` and `count(index)` are an overload: MSVC emits the pair in reverse
// declaration order. Both read from `LegacyNetwork` 1.6.7 (symbols on Linux,
// PDB on Windows).
#[cfg(not(target_env = "msvc"))]
const SLOT_INDEXED_COUNT: usize = 0;
#[cfg(not(target_env = "msvc"))]
const SLOT_INDEXED_COUNT_AT: usize = 1;
#[cfg(target_env = "msvc")]
const SLOT_INDEXED_COUNT: usize = 1;
#[cfg(target_env = "msvc")]
const SLOT_INDEXED_COUNT_AT: usize = 0;
const SLOT_INDEXED_ADD: usize = 2;
const SLOT_INDEXED_REMOVE: usize = 3;

/// `addEventHandler(handler, index, priority)`: `handler` hears only events
/// for `index`. `false` means it was already registered there, the index is
/// out of range, or the dispatcher is null.
///
/// # Safety
/// As for [`add_event_handler`].
pub unsafe fn add_indexed_event_handler<H>(
    dispatcher: *mut IndexedEventDispatcher<H>,
    handler: *mut H,
    index: usize,
    priority: i8,
) -> bool {
    call_vtable!(
        dispatcher.cast::<u8>(),
        0,
        SLOT_INDEXED_ADD,
        (*mut u8, usize, i8) -> bool,
        (handler.cast::<u8>(), index, priority),
        false
    )
}

/// `removeEventHandler(handler, index)`. `false` means it was not registered
/// for `index`.
///
/// # Safety
/// As for [`add_event_handler`].
pub unsafe fn remove_indexed_event_handler<H>(
    dispatcher: *mut IndexedEventDispatcher<H>,
    handler: *mut H,
    index: usize,
) -> bool {
    call_vtable!(
        dispatcher.cast::<u8>(),
        0,
        SLOT_INDEXED_REMOVE,
        (*mut u8, usize) -> bool,
        (handler.cast::<u8>(), index),
        false
    )
}

/// `count()` — how many indices the dispatcher has.
///
/// # Safety
/// `dispatcher` must come from an accessor, or be null.
#[must_use]
pub unsafe fn indexed_event_index_count<H>(dispatcher: *mut IndexedEventDispatcher<H>) -> usize {
    call_vtable!(dispatcher.cast::<u8>(), 0, SLOT_INDEXED_COUNT, () -> usize, (), 0)
}

/// `count(index)` — how many handlers listen on `index`.
///
/// # Safety
/// `dispatcher` must come from an accessor, or be null.
#[must_use]
pub unsafe fn indexed_event_handler_count<H>(
    dispatcher: *mut IndexedEventDispatcher<H>,
    index: usize,
) -> usize {
    call_vtable!(
        dispatcher.cast::<u8>(),
        0,
        SLOT_INDEXED_COUNT_AT,
        (usize) -> usize,
        (index),
        0
    )
}

/// Adds `DEFAULT` to a hand-written handler vtable: every entry doing what
/// the C++ handler's own body does — nothing, or the `bool` it returns. A
/// plugin then writes only the entries it needs:
///
/// ```ignore
/// static VTABLE: VehicleHandlerVTable = VehicleHandlerVTable {
///     on_vehicle_spawn: my_on_spawn,
///     ..VehicleHandlerVTable::DEFAULT
/// };
/// ```
///
/// Each signature must match the vtable's field, or it does not compile.
macro_rules! handler_defaults {
    ($(
        $name:ident for $handler:ident {
            $($field:ident: fn($($arg:ty),* $(,)?) $(-> $ret:ty)? = $default:expr),* $(,)?
        }
    )*) => {$(
        impl $name {
            /// Every entry doing what the C++ handler's own body does.
            pub const DEFAULT: Self = Self {
                $($field: {
                    #[cfg(not(target_env = "msvc"))]
                    unsafe extern "C" fn f(_: *mut $handler, $(_: $arg),*) $(-> $ret)? { $default }
                    #[cfg(target_env = "msvc")]
                    unsafe extern "thiscall" fn f(_: *mut $handler, $(_: $arg),*) $(-> $ret)? { $default }
                    f
                }),*
            };
        }
    )*};
}

pub(crate) use handler_defaults;

/// Writes a handler: its vtable for both ABIs, the object the server calls
/// through, and `DEFAULT`, a vtable whose every entry does what the C++
/// handler's own body does — nothing, or return its literal. Override the
/// entries you need with struct update syntax:
///
/// ```ignore
/// static VTABLE: ObjectHandlerVTable = ObjectHandlerVTable {
///     on_moved: my_on_moved,
///     ..ObjectHandlerVTable::DEFAULT
/// };
/// ```
macro_rules! event_handler {
    // Every entry with the C++ body's default: a `DEFAULT` vtable too.
    (
        $(#[$meta:meta])*
        $name:ident for $handler:ident {
            $(
                $(#[$fmeta:meta])*
                $field:ident: fn($($arg:ty),* $(,)?) $(-> $ret:ty)? = $default:expr
            ),* $(,)?
        }
    ) => {
        $crate::omp::dispatch::event_handler!(@types
            $(#[$meta])* $name for $handler {
                $($(#[$fmeta])* $field: fn($($arg),*) $(-> $ret)?),*
            }
        );

        impl $name {
            /// Every entry doing what the C++ handler's own body does.
            pub const DEFAULT: Self = Self {
                $($field: {
                    #[cfg(not(target_env = "msvc"))]
                    unsafe extern "C" fn f(_: *mut $handler, $(_: $arg),*) $(-> $ret)? { $default }
                    #[cfg(target_env = "msvc")]
                    unsafe extern "thiscall" fn f(_: *mut $handler, $(_: $arg),*) $(-> $ret)? { $default }
                    f
                }),*
            };
        }
    };
    // An interface of pure methods — a callback the plugin implements whole.
    (
        $(#[$meta:meta])*
        $name:ident for $handler:ident {
            $(
                $(#[$fmeta:meta])*
                $field:ident: fn($($arg:ty),* $(,)?) $(-> $ret:ty)?
            ),* $(,)?
        }
    ) => {
        $crate::omp::dispatch::event_handler!(@types
            $(#[$meta])* $name for $handler {
                $($(#[$fmeta])* $field: fn($($arg),*) $(-> $ret)?),*
            }
        );
    };
    (@types
        $(#[$meta:meta])*
        $name:ident for $handler:ident {
            $(
                $(#[$fmeta:meta])*
                $field:ident: fn($($arg:ty),*) $(-> $ret:ty)?
            ),*
        }
    ) => {
        $(#[$meta])*
        #[cfg(not(target_env = "msvc"))]
        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct $name {
            $($(#[$fmeta])* pub $field: unsafe extern "C" fn(*mut $handler, $($arg),*) $(-> $ret)?),*
        }

        $(#[$meta])*
        #[cfg(target_env = "msvc")]
        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct $name {
            $($(#[$fmeta])* pub $field: unsafe extern "thiscall" fn(*mut $handler, $($arg),*) $(-> $ret)?),*
        }

        /// Object the server calls through [`
        #[doc = stringify!($name)]
        /// `]: the vtable pointer at offset 0, like any C++ object with virtuals.
        /// The server keeps the pointer, so it must outlive the registration.
        #[repr(C)]
        pub struct $handler {
            vtable: *const $name,
        }

        // SAFETY: handlers are only ever touched on the server's main thread.
        unsafe impl Send for $handler {}
        unsafe impl Sync for $handler {}

        impl $handler {
            /// Builds a handler backed by `vtable`.
            #[must_use]
            pub const fn new(vtable: *const $name) -> Self {
                Self { vtable }
            }
        }
    };
}

pub(crate) use event_handler;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::omp::vtable::MockTable;

    struct Probe;

    #[cfg(not(target_env = "msvc"))]
    unsafe extern "C" fn add(_: *mut u8, handler: *mut Probe, priority: i8) -> u32 {
        // A C++ `bool` comes back in a whole register.
        u32::from(!handler.is_null() && priority == priority::FAIRLY_LOW)
    }
    #[cfg(target_env = "msvc")]
    unsafe extern "thiscall" fn add(_: *mut u8, handler: *mut Probe, priority: i8) -> u32 {
        // A C++ `bool` comes back in a whole register.
        u32::from(!handler.is_null() && priority == priority::FAIRLY_LOW)
    }
    #[cfg(not(target_env = "msvc"))]
    unsafe extern "C" fn count(_: *mut u8) -> usize {
        7
    }
    #[cfg(target_env = "msvc")]
    unsafe extern "thiscall" fn count(_: *mut u8) -> usize {
        7
    }

    static TABLE: MockTable<4> = MockTable([
        add as *const (),
        std::ptr::null(),
        std::ptr::null(),
        count as *const (),
    ]);

    #[test]
    fn calls_reach_their_slots() {
        let mut object = [&raw const TABLE.0 as *const ()];
        let dispatcher = (&raw mut object).cast::<EventDispatcher<Probe>>();
        let mut probe = Probe;
        unsafe {
            assert!(add_event_handler(
                dispatcher,
                &raw mut probe,
                priority::FAIRLY_LOW
            ));
            assert_eq!(event_handler_count(dispatcher), 7);
            // A null slot is no call at all.
            assert!(!remove_event_handler(dispatcher, &raw mut probe));
        }
    }

    #[test]
    fn a_null_dispatcher_answers_the_defaults() {
        let dispatcher = std::ptr::null_mut::<EventDispatcher<Probe>>();
        unsafe {
            assert!(!add_event_handler(dispatcher, std::ptr::null_mut(), 0));
            assert_eq!(event_handler_count(dispatcher), 0);
        }
    }

    macro_rules! mock {
        ($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty $body:block) => {
            #[cfg(not(target_env = "msvc"))]
            unsafe extern "C" fn $name(_: *mut u8, $($arg: $ty),*) -> $ret $body
            #[cfg(target_env = "msvc")]
            unsafe extern "thiscall" fn $name(_: *mut u8, $($arg: $ty),*) -> $ret $body
        };
    }
    mock!(indices() -> usize { 3 });
    mock!(listeners(index: usize) -> usize { index * 10 });
    mock!(add_at(handler: *mut Probe, index: usize, priority: i8) -> u32 {
        u32::from(!handler.is_null() && index == 5 && priority == priority::HIGHEST)
    });
    mock!(remove_at(_handler: *mut Probe, index: usize) -> u32 { u32::from(index == 5) });

    #[cfg(not(target_env = "msvc"))]
    static INDEXED: MockTable<4> = MockTable([
        indices as *const (),
        listeners as *const (),
        add_at as *const (),
        remove_at as *const (),
    ]);
    // MSVC reverses the `count` overloads.
    #[cfg(target_env = "msvc")]
    static INDEXED: MockTable<4> = MockTable([
        listeners as *const (),
        indices as *const (),
        add_at as *const (),
        remove_at as *const (),
    ]);

    #[test]
    fn indexed_calls_reach_their_slots_and_pass_the_index() {
        let mut object = [&raw const INDEXED.0 as *const ()];
        let dispatcher = (&raw mut object).cast::<IndexedEventDispatcher<Probe>>();
        let mut probe = Probe;
        unsafe {
            assert_eq!(indexed_event_index_count(dispatcher), 3);
            assert_eq!(indexed_event_handler_count(dispatcher, 4), 40);
            assert!(add_indexed_event_handler(
                dispatcher,
                &raw mut probe,
                5,
                priority::HIGHEST
            ));
            assert!(remove_indexed_event_handler(dispatcher, &raw mut probe, 5));
            assert!(!remove_indexed_event_handler(dispatcher, &raw mut probe, 6));
        }
    }
}
