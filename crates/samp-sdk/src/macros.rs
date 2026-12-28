/// Executes an AMX public function by name.
///
/// Resolves the function index via `amx_FindPublic` and pushes the arguments
/// before invoking `amx_Exec`. Types implementing `AmxCell` are passed directly.
/// Rust strings and slices use alternative syntax (`expr => string` / `=> array`):
/// the macro allocates memory on the AMX heap, copies the content, and releases
/// everything when the `Allocator` goes out of scope.
///
/// # Examples
///
/// Without arguments:
/// ```rust,no_run
/// use samp_sdk::exec_public;
/// # use samp_sdk::amx::Amx;
/// # let amx_owned = Amx::new(std::ptr::null_mut(), 0);
/// # let amx = &amx_owned;
/// exec_public!(amx, "SomePublicFunction");
/// ```
///
/// With arguments that implement `AmxCell`:
/// ```rust,no_run
/// use samp_sdk::exec_public;
/// # use samp_sdk::amx::Amx;
/// # use samp_sdk::cell::{AmxString, UnsizedBuffer, Ref};
/// # use samp_sdk::error::AmxResult;
/// // native CallPublic(const publicname[], const string[], buffer[], length, &someref);
/// fn call_public(amx: &Amx, pub_name: AmxString, string: AmxString, buffer: UnsizedBuffer, size: usize, reference: Ref<usize>) -> AmxResult<bool> {
///     let buffer = buffer.into_sized_buffer(size);
///     let public_name = pub_name.to_string();
///     exec_public!(amx, &public_name, string, buffer, reference);
///     Ok(true)
/// }
/// ```
///
/// With Rust strings and slices (automatic allocation on the AMX heap):
/// ```rust,no_run
/// use samp_sdk::exec_public;
/// # use samp_sdk::amx::Amx;
/// # use samp_sdk::cell::{AmxString, UnsizedBuffer, Ref};
/// # use samp_sdk::error::AmxResult;
/// // native CallPublic(const publicname[], const string[]);
/// fn call_public(amx: &Amx, pub_name: AmxString, string: AmxString) -> AmxResult<bool> {
///     let public_name = pub_name.to_string();
///     let rust_string = "hello!";
///     let owned_string = "another hello!".to_string();
///     let rust_array = vec![1, 2, 3, 4, 5];
///     exec_public!(amx, &public_name, string, rust_string => string, &owned_string => string, &rust_array => array);
///     Ok(true)
/// }
/// ```
#[macro_export]
macro_rules! exec_public {
    ($amx:expr, $pubname:expr) => {
        $amx.find_public($pubname)
            .and_then(|idx| $amx.exec(idx))
    };

    (@ $amx:expr, $al:ident, $arg:expr) => {
        $amx.push($arg)?;
    };

    (@ $amx:expr, $al:ident, $arg:expr, $($tail:tt)+) => {
        exec_public!(@ $amx, $al, $($tail)+);
        exec_public!(@ $amx, $al, $arg);
    };

    (@ $amx:expr, $al:ident, $arg:expr => string) => {
        let string = $al.allot_string($arg)?;
        $amx.push(string)?;
    };

    (@ $amx:expr, $al:ident, $arg:expr => string, $($tail:tt)+) => {
        exec_public!(@ $amx, $al, $($tail)+);
        exec_public!(@ $amx, $al, $arg => string);
    };

    (@ $amx:expr, $al:ident, $arg:expr => array) => {
        let array = $al.allot_array($arg)?;
        $amx.push(array)?;
    };

    (@ $amx:expr, $al:ident, $arg:expr => array, $($tail:tt)+) => {
        exec_public!(@ $amx, $al, $($tail)+);
        exec_public!(@ $amx, $al, $arg => array);
    };

    ($amx:expr, $pubname:expr, $($args:tt)+) => {
        {
            let allocator = $amx.allocator();
            $amx.find_public($pubname)
                .and_then(|idx| {
                    exec_public!(@ $amx, allocator, $($args)+);
                    $amx.exec(idx)
                })
        }
    };
}

/// Defines a function the open.mp server calls through a vtable — an event
/// handler entry, a timer callback — with the platform's calling convention:
/// `extern "C"` under the Itanium ABI (Linux), `extern "thiscall"` under MSVC
/// (Windows), where `this` travels in `ECX`.
///
/// Every handler a plugin implements needs both. Writing one by hand for each
/// platform is how a handler ends up compiled with the wrong convention for
/// one of them, which fails only on that server.
///
/// ```rust,no_run
/// # #[cfg(not(feature = "samp-only"))]
/// # mod handlers {
/// use samp_sdk::omp::{IPlayer, PlayerConnectHandler, PlayerConnectHandlerVTable};
///
/// samp_sdk::omp_handler_fn! {
///     fn on_connect(_this: *mut PlayerConnectHandler, player: *mut IPlayer) {
///         let _ = player; // ...
///     }
/// }
/// # }
/// ```
///
/// The first argument is the handler object (`this`); the rest are the C++
/// method's. Attributes and a `pub` visibility are kept.
#[macro_export]
macro_rules! omp_handler_fn {
    ($(
        $(#[$meta:meta])*
        $vis:vis fn $name:ident($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block
    )*) => {$(
        $(#[$meta])*
        #[cfg(not(target_env = "msvc"))]
        $vis unsafe extern "C" fn $name($($arg: $ty),*) $(-> $ret)? $body

        $(#[$meta])*
        #[cfg(target_env = "msvc")]
        $vis unsafe extern "thiscall" fn $name($($arg: $ty),*) $(-> $ret)? $body
    )*};
}
