//! Integer handles for objects a plugin hands to Pawn.
//!
//! A script cannot hold a Rust value, so plugins give it a number — a
//! connection, a statement, a JSON node — and keep the value in a map. Every
//! plugin writes the same map, and the hand-written ones share two bugs: the
//! counter wraps around onto handles still in use, and nothing frees what a
//! script left behind when it unloads.
//!
//! [`HandleMap`] does both right:
//!
//! - Handles start at 1, so `0` stays free to mean "invalid" in Pawn.
//! - A handle is not reused right after it is freed: ids keep counting up, and
//!   only after reaching `i32::MAX` do they start again from 1, skipping any
//!   still in use. A script holding a stale handle gets "not found", not
//!   somebody else's object.
//! - A value can record the script that created it, and
//!   [`HandleMap::remove_owned_by`] collects them when that script unloads.
//!
//! ```rust,no_run
//! use samp::handles::HandleMap;
//! # use samp::prelude::*;
//! # struct Conn;
//! struct Plugin {
//!     connections: HandleMap<Conn>,
//! }
//!
//! impl SampPlugin for Plugin {
//!     fn on_amx_unload(&mut self, amx: &Amx) {
//!         for (_handle, conn) in self.connections.remove_owned_by(amx.ident()) {
//!             drop(conn); // close it
//!         }
//!     }
//! }
//! ```

use std::collections::HashMap;

use crate::amx::AmxIdent;

struct Entry<T> {
    owner: Option<AmxIdent>,
    value: T,
}

/// Values keyed by positive `i32` handles. See the [module docs](self).
pub struct HandleMap<T> {
    entries: HashMap<i32, Entry<T>>,
    /// Next id to try; always in `1..=i32::MAX`.
    next: i32,
    limit: usize,
}

impl<T> Default for HandleMap<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> std::fmt::Debug for HandleMap<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HandleMap")
            .field("len", &self.len())
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl<T> HandleMap<T> {
    /// An empty map, limited only by the handle space.
    #[must_use]
    pub fn new() -> Self {
        Self::with_limit(usize::MAX)
    }

    /// An empty map that refuses to hold more than `limit` values, so a
    /// script leaking handles in a loop hits a wall instead of exhausting
    /// memory.
    #[must_use]
    pub fn with_limit(limit: usize) -> Self {
        Self {
            entries: HashMap::new(),
            next: 1,
            limit,
        }
    }

    /// Stores `value` and returns its handle; `None` when the limit is reached
    /// (or, in theory, every positive `i32` is taken).
    pub fn insert(&mut self, value: T) -> Option<i32> {
        self.insert_entry(None, value)
    }

    /// Like [`insert`](Self::insert), recording `owner` as the script the value
    /// belongs to, for [`remove_owned_by`](Self::remove_owned_by).
    pub fn insert_for(&mut self, owner: AmxIdent, value: T) -> Option<i32> {
        self.insert_entry(Some(owner), value)
    }

    fn insert_entry(&mut self, owner: Option<AmxIdent>, value: T) -> Option<i32> {
        let capacity = usize::try_from(i32::MAX).unwrap_or(usize::MAX);
        if self.entries.len() >= self.limit.min(capacity) {
            return None;
        }
        // There is a free id: the loop ends within `len + 1` steps.
        let mut id = self.next;
        while self.entries.contains_key(&id) {
            id = Self::after(id);
        }
        self.next = Self::after(id);
        self.entries.insert(id, Entry { owner, value });
        Some(id)
    }

    fn after(id: i32) -> i32 {
        if id == i32::MAX { 1 } else { id + 1 }
    }

    /// The value behind `handle`.
    #[must_use]
    pub fn get(&self, handle: i32) -> Option<&T> {
        self.entries.get(&handle).map(|e| &e.value)
    }

    /// The value behind `handle`, mutably.
    pub fn get_mut(&mut self, handle: i32) -> Option<&mut T> {
        self.entries.get_mut(&handle).map(|e| &mut e.value)
    }

    /// Whether `handle` is in use.
    #[must_use]
    pub fn contains(&self, handle: i32) -> bool {
        self.entries.contains_key(&handle)
    }

    /// The script that owns `handle`, if it was inserted with one.
    #[must_use]
    pub fn owner(&self, handle: i32) -> Option<AmxIdent> {
        self.entries.get(&handle).and_then(|e| e.owner)
    }

    /// Frees `handle` and returns its value.
    pub fn remove(&mut self, handle: i32) -> Option<T> {
        self.entries.remove(&handle).map(|e| e.value)
    }

    /// Frees every handle `owner` created, returning them in handle order so
    /// the cleanup is deterministic.
    pub fn remove_owned_by(&mut self, owner: AmxIdent) -> Vec<(i32, T)> {
        let mut ids: Vec<i32> = self
            .entries
            .iter()
            .filter(|(_, e)| e.owner == Some(owner))
            .map(|(&id, _)| id)
            .collect();
        ids.sort_unstable();
        ids.into_iter()
            .filter_map(|id| self.entries.remove(&id).map(|e| (id, e.value)))
            .collect()
    }

    /// Keeps only the values for which `keep` returns `true`.
    pub fn retain(&mut self, mut keep: impl FnMut(i32, &mut T) -> bool) {
        self.entries.retain(|&id, e| keep(id, &mut e.value));
    }

    /// Number of handles in use.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no handle is in use.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Handles and values, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = (i32, &T)> {
        self.entries.iter().map(|(&id, e)| (id, &e.value))
    }

    /// Handles and values, mutably, in no particular order.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (i32, &mut T)> {
        self.entries.iter_mut().map(|(&id, e)| (id, &mut e.value))
    }

    /// Frees every handle. Counting continues where it was, so handles from
    /// before the clear are not handed out again soon.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ident(addr: usize) -> AmxIdent {
        AmxIdent::from(std::ptr::without_provenance_mut(addr))
    }

    #[test]
    fn handles_start_at_one_and_are_not_reused_right_away() {
        let mut map = HandleMap::new();
        assert_eq!(map.insert("a"), Some(1));
        assert_eq!(map.insert("b"), Some(2));
        assert_eq!(map.remove(1), Some("a"));
        assert_eq!(map.insert("c"), Some(3), "1 was just freed: not reused yet");
        assert_eq!(map.get(1), None);
        assert_eq!(map.get(3), Some(&"c"));
    }

    #[test]
    fn wrapping_skips_handles_still_in_use() {
        let mut map = HandleMap::new();
        map.insert("one"); // 1
        map.insert("two"); // 2
        map.next = i32::MAX;
        assert_eq!(map.insert("max"), Some(i32::MAX));
        assert_eq!(map.insert("wrapped"), Some(3), "1 and 2 are alive");
        assert_eq!(map.get(1), Some(&"one"));
    }

    #[test]
    fn the_limit_refuses_and_freeing_makes_room() {
        let mut map = HandleMap::with_limit(2);
        let a = map.insert(()).unwrap();
        map.insert(()).unwrap();
        assert_eq!(map.insert(()), None);
        map.remove(a);
        assert!(map.insert(()).is_some());
    }

    #[test]
    fn an_unloading_script_takes_its_handles_with_it() {
        let (gm, fs) = (ident(0x1000), ident(0x2000));
        let mut map = HandleMap::new();
        let a = map.insert_for(gm, "gm-a").unwrap();
        let b = map.insert_for(fs, "fs").unwrap();
        let c = map.insert_for(gm, "gm-c").unwrap();
        let d = map.insert("nobody's").unwrap();

        assert_eq!(map.owner(b), Some(fs));
        assert_eq!(map.remove_owned_by(gm), vec![(a, "gm-a"), (c, "gm-c")]);
        assert!(map.contains(b) && map.contains(d));
        assert_eq!(map.len(), 2);
    }

    #[test]
    fn non_positive_handles_are_never_found() {
        let mut map = HandleMap::new();
        map.insert(1);
        assert!(map.get(0).is_none() && map.get(-1).is_none());
    }
}
