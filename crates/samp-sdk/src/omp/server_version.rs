//! The version of the running open.mp server, for wrappers whose slot or
//! existence depends on it.
//!
//! The vtables are mostly append-only between releases, but not entirely:
//! open.mp 1.6.7 added an `IPlayerObject::attachToObject` overload, which on
//! MSVC (overloads emitted in reverse) moved `attachToPlayer` from slot 22 to
//! 23. A method that does not exist on an older server would be read past the
//! end of its vtable. The generated wrappers consult the version stored here
//! and answer with their neutral value, or use the older slot, instead.
//!
//! Supported servers: open.mp **1.5.8 and newer**. Older releases are not
//! modelled; `cargo xtask check-abi --generated --release 1.5.8` proves the
//! oldest one against its official binaries.
//!
//! The SDK records the version from `ICore::getVersion` when the component
//! loads. Until then — and outside a server, in tests — it is unknown, and
//! every check passes: the wrappers behave as for the newest server.

use std::sync::atomic::{AtomicU32, Ordering};

use super::types::SemanticVersion;

/// `major << 16 | minor << 8 | patch`, plus `KNOWN` once set; `0` = unknown.
static VERSION: AtomicU32 = AtomicU32::new(0);
const KNOWN: u32 = 1 << 24;

fn pack(major: u8, minor: u8, patch: u8) -> u32 {
    u32::from(major) << 16 | u32::from(minor) << 8 | u32::from(patch)
}

/// Records the running server's version. Called by the SDK on load.
pub fn set(version: SemanticVersion) {
    VERSION.store(
        KNOWN | pack(version.major, version.minor, version.patch),
        Ordering::Release,
    );
}

/// The running server's version, or `None` before it is known.
#[must_use]
pub fn get() -> Option<SemanticVersion> {
    let raw = VERSION.load(Ordering::Acquire);
    // Each field was stored from a `u8`; the masks keep the casts exact.
    #[allow(clippy::cast_possible_truncation)]
    (raw & KNOWN != 0).then(|| SemanticVersion::new((raw >> 16) as u8, (raw >> 8) as u8, raw as u8))
}

/// `true` when the server is at least `major.minor.patch`, or its version is
/// not known yet.
#[must_use]
pub fn at_least(major: u8, minor: u8, patch: u8) -> bool {
    let raw = VERSION.load(Ordering::Acquire);
    raw & KNOWN == 0 || raw & !KNOWN >= pack(major, minor, patch)
}

/// `current` on a server at least `since`, `older` before it.
#[must_use]
pub fn slot_since(since: (u8, u8, u8), current: usize, older: usize) -> usize {
    if at_least(since.0, since.1, since.2) {
        current
    } else {
        older
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_passes_every_check_and_versions_compare_in_order() {
        let saved = VERSION.load(Ordering::Acquire);
        VERSION.store(0, Ordering::Release);
        assert!(get().is_none());
        assert!(at_least(9, 9, 9));

        set(SemanticVersion::new(1, 5, 8));
        assert_eq!(get().map(|v| (v.major, v.minor, v.patch)), Some((1, 5, 8)));
        assert!(at_least(1, 5, 8));
        assert!(at_least(1, 4, 0));
        assert!(!at_least(1, 6, 7));
        assert_eq!(slot_since((1, 6, 7), 23, 22), 22);

        set(SemanticVersion::new(1, 6, 7));
        assert_eq!(slot_since((1, 6, 7), 23, 22), 23);
        VERSION.store(saved, Ordering::Release);
    }
}
