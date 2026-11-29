//! The REPL's line-breakpoint set with Java `Set<Integer>` semantics (Java
//! `Engine.Session.debugBreakpoints()` as the `:b`/`:bd` commands use it).
//!
//! The live set handed out by the session holds the lines that can fire (`u32`). Java's set also
//! accepts zero and negative numbers (`:b -3` adds -3; it never fires but is listed and can be
//! deleted); those are kept in a side set so listing and deleting behave identically.

use crate::console::lock;
use propertee_core::interp::Breakpoints;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

/// One breakpoint set as the console sees it: the session's live lines plus non-firing ones.
#[derive(Clone)]
pub struct BreakpointBook {
    live: Breakpoints,
    phantom: Arc<Mutex<BTreeSet<i32>>>,
}

impl BreakpointBook {
    /// A book over the session's live set, with no non-firing lines yet.
    pub fn new(live: Breakpoints) -> BreakpointBook {
        BreakpointBook { live, phantom: Arc::new(Mutex::new(BTreeSet::new())) }
    }

    /// The session's live set (what the interpreter consults).
    pub fn live(&self) -> &Breakpoints {
        &self.live
    }

    /// `Set.add`.
    pub fn add(&self, line: i32) {
        match u32::try_from(line) {
            Ok(l) => {
                lock(&self.live).insert(l);
            }
            Err(_) => {
                lock(&self.phantom).insert(line);
            }
        }
    }

    /// `Set.remove`: whether the line was present.
    pub fn remove(&self, line: i32) -> bool {
        match u32::try_from(line) {
            Ok(l) => lock(&self.live).remove(&l),
            Err(_) => lock(&self.phantom).remove(&line),
        }
    }

    /// `Set.contains`.
    pub fn contains(&self, line: i32) -> bool {
        match u32::try_from(line) {
            Ok(l) => lock(&self.live).contains(&l),
            Err(_) => lock(&self.phantom).contains(&line),
        }
    }

    /// `Set.clear`.
    pub fn clear(&self) {
        lock(&self.live).clear();
        lock(&self.phantom).clear();
    }

    /// Every line, ascending (`stream().sorted()`).
    pub fn sorted(&self) -> Vec<i64> {
        let mut all: Vec<i64> = lock(&self.phantom).iter().map(|&l| i64::from(l)).collect();
        all.extend(lock(&self.live).iter().map(|&l| i64::from(l)));
        all.sort_unstable();
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_set_semantics_over_the_live_set() {
        let live: Breakpoints = Arc::new(Mutex::new(BTreeSet::new()));
        let book = BreakpointBook::new(live.clone());
        book.add(5);
        book.add(-3);
        book.add(0);
        book.add(5);
        assert_eq!(book.sorted(), vec![-3, 0, 5]);
        assert_eq!(*lock(&live), BTreeSet::from([0, 5]));
        assert!(book.contains(-3) && book.contains(5) && !book.contains(4));
        assert!(book.remove(-3));
        assert!(!book.remove(-3));
        assert!(book.remove(5));
        book.clear();
        assert!(book.sorted().is_empty());
        assert!(lock(&live).is_empty());
    }
}
