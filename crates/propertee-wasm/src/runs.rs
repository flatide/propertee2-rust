//! The run handle table (ABI.md §Handles). One table per instance (a `thread_local`: wasm32 has
//! one thread; natively each test thread gets its own). Handles count up from 1 and are never
//! reused while live, so a stale handle is reported (`-4`), never confused with another run. The
//! counter itself is process-wide: on wasm32 that is the instance (one thread), natively it keeps
//! handles unique across threads, because the native host map ([`crate::native_host`]) is keyed
//! by handle for every thread (helper threads of blocking builtins included).
//!
//! Borrows of the table are always short and never span a host import: `pt_run_poll` checks the
//! run's driver OUT of the table for the duration of the poll, so a host callback may still abort,
//! complete requests of, or free the run re-entrantly (a re-entrant poll of the same run is
//! `-5` busy; a free during the poll takes effect when the poll returns).
//!
// wasm32 has no `native_host`: there the link goes to the crate docs.
#![cfg_attr(target_arch = "wasm32", doc = "[`crate::native_host`]: crate")]

use crate::bridge::Bridge;
use propertee_core::coop::{AbortHandle, Step};
use propertee_core::interp::{Execution, Session, SessionEval};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// `pt_run_poll`: done (outcome ready).
pub const DONE: i32 = 0;
/// `pt_run_poll`: nothing can run until a host request completes.
pub const WAIT_HOST: i32 = -1;
/// `pt_run_poll`: done, the run was aborted (outcome ready).
pub const ABORTED: i32 = -2;
/// `pt_run_poll`: the poll budget is used up (or a sleeper is due): poll again after letting the
/// event loop run.
pub const YIELD: i32 = -3;
/// Unknown (never issued, or freed) handle.
pub const ERR_HANDLE: i32 = -4;
/// The run is being polled or created (a re-entrant call).
pub const ERR_BUSY: i32 = -5;
/// `pt_run_outcome` before the run finished.
pub const ERR_NOT_FINISHED: i32 = -6;
/// `pt_run_breakpoints` on a run that is not a live debug run.
pub const ERR_NOT_DEBUG: i32 = -7;
/// Malformed input (message in the result buffer).
pub const ERR_INPUT: i32 = -8;

/// What drives a started run.
pub(crate) enum Driver {
    /// `Engine::start` (Run).
    Exec(Execution),
    /// `Session::start_eval` with the web debugger attached (Debug). The session is kept for its
    /// breakpoints and, at the end, its `result` global.
    Debug { session: Box<Session>, eval: SessionEval },
}

impl Driver {
    pub(crate) fn poll(&mut self) -> Step {
        match self {
            Driver::Exec(e) => e.poll(),
            Driver::Debug { eval, .. } => eval.poll(),
        }
    }
}

/// A finished run: its final poll code and outcome JSON.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Finished {
    pub code: i32,
    pub outcome: String,
}

enum State {
    /// Reserved by `pt_run_new`, engine not started yet.
    Starting,
    Ready(Box<Driver>),
    /// Checked out by `pt_run_poll`.
    Busy,
    Finished(Finished),
}

struct Entry {
    abort: AbortHandle,
    bridge: Arc<Bridge>,
    state: State,
    free_requested: bool,
}

#[derive(Default)]
struct Table {
    entries: BTreeMap<u32, Entry>,
}

thread_local! {
    static TABLE: RefCell<Table> = RefCell::new(Table::default());
}

/// The last handle issued (process-wide; see the module docs).
static LAST: AtomicU32 = AtomicU32::new(0);

fn with<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    TABLE.with(|t| f(&mut t.borrow_mut()))
}

/// Reserve a handle and its request bridge.
pub(crate) fn reserve() -> (u32, Arc<Bridge>) {
    with(|t| {
        let h = loop {
            let h = LAST.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
            if h != 0 && !t.entries.contains_key(&h) {
                break h;
            }
        };
        let bridge = Bridge::new(h);
        t.entries.insert(h, Entry { abort: AbortHandle::new(), bridge: Arc::clone(&bridge), state: State::Starting, free_requested: false });
        (h, bridge)
    })
}

/// The run started: ready for polling.
pub(crate) fn install(h: u32, driver: Driver, abort: AbortHandle) {
    let dropped = with(|t| {
        let Some(entry) = t.entries.get_mut(&h) else {
            return Some(driver);
        };
        if entry.abort.is_aborted() {
            abort.abort(); // aborted while starting
        }
        entry.abort = abort;
        if entry.free_requested {
            t.entries.remove(&h);
            return Some(driver);
        }
        entry.state = State::Ready(Box::new(driver));
        None
    });
    // `dropped` goes out of scope at the end, outside the table borrow (dropping a run drops its
    // fibers, whose drops may call back into the bridge)
    if dropped.is_some() {
        gone(h);
    }
}

/// The run could not start (syntax error, load-time rejection, import failure).
pub(crate) fn finish_now(h: u32, finished: Finished) {
    let removed = with(|t| {
        let entry = t.entries.get_mut(&h)?;
        entry.state = State::Finished(finished);
        if entry.free_requested {
            return t.entries.remove(&h);
        }
        None
    });
    if removed.is_some() {
        gone(h);
    }
}

/// Forget a reserved handle (its configuration failed).
pub(crate) fn release(h: u32) {
    let _entry = with(|t| t.entries.remove(&h)); // dropped after the table borrow
    gone(h);
}

/// A handle left the table: natively, stop serving it.
fn gone(h: u32) {
    #[cfg(not(target_arch = "wasm32"))]
    crate::native_host::remove(h);
    let _ = h;
}

/// `pt_run_poll`'s view of a run.
pub(crate) enum Checkout {
    Driver(Box<Driver>),
    /// Already finished (its final code) or not pollable (an error code).
    Code(i32),
}

pub(crate) fn checkout(h: u32) -> Checkout {
    with(|t| {
        let Some(entry) = t.entries.get_mut(&h) else {
            return Checkout::Code(ERR_HANDLE);
        };
        match std::mem::replace(&mut entry.state, State::Busy) {
            State::Ready(driver) => Checkout::Driver(driver),
            State::Finished(f) => {
                let code = f.code;
                entry.state = State::Finished(f);
                Checkout::Code(code)
            }
            other => {
                entry.state = other;
                Checkout::Code(ERR_BUSY)
            }
        }
    })
}

/// Return a polled, unfinished driver.
pub(crate) fn checkin(h: u32, driver: Box<Driver>) {
    let dropped = with(|t| {
        let entry = t.entries.get_mut(&h)?;
        if entry.free_requested {
            t.entries.remove(&h);
            return Some(driver);
        }
        entry.state = State::Ready(driver);
        None
    });
    if dropped.is_some() {
        gone(h); // `dropped` is dropped after the table borrow
    }
}

/// Record a finished run.
pub(crate) fn finish(h: u32, finished: Finished) {
    finish_now(h, finished);
}

pub(crate) fn outcome(h: u32) -> Result<String, i32> {
    with(|t| match t.entries.get(&h) {
        None => Err(ERR_HANDLE),
        Some(Entry { state: State::Finished(f), .. }) => Ok(f.outcome.clone()),
        Some(_) => Err(ERR_NOT_FINISHED),
    })
}

pub(crate) fn abort_handle(h: u32) -> Option<AbortHandle> {
    with(|t| t.entries.get(&h).map(|e| e.abort.clone()))
}

pub(crate) fn bridge(h: u32) -> Option<Arc<Bridge>> {
    with(|t| t.entries.get(&h).map(|e| Arc::clone(&e.bridge)))
}

/// Free a run; returns 1, or [`ERR_HANDLE`]. A run being polled or started is freed when that
/// call returns.
pub(crate) fn free(h: u32) -> i32 {
    let removed = with(|t| {
        let entry = t.entries.get_mut(&h)?;
        if matches!(entry.state, State::Busy | State::Starting) {
            entry.free_requested = true;
            return Some(None);
        }
        t.entries.remove(&h).map(Some)
    });
    match removed {
        None => ERR_HANDLE,
        Some(None) => 1, // deferred
        Some(Some(_entry)) => {
            gone(h); // the entry (and its run) is dropped here, outside the table borrow
            1
        }
    }
}

/// Run `f` on a ready debug run's session.
pub(crate) fn with_session<R>(h: u32, f: impl FnOnce(&Session) -> R) -> Result<R, i32> {
    with(|t| match t.entries.get(&h) {
        None => Err(ERR_HANDLE),
        Some(Entry { state: State::Busy | State::Starting, .. }) => Err(ERR_BUSY),
        Some(Entry { state: State::Ready(driver), .. }) => match driver.as_ref() {
            Driver::Debug { session, .. } => Ok(f(session)),
            Driver::Exec(_) => Err(ERR_NOT_DEBUG),
        },
        Some(_) => Err(ERR_NOT_DEBUG),
    })
}

/// Live handles (tests).
#[cfg(test)]
pub(crate) fn live() -> Vec<u32> {
    with(|t| t.entries.keys().copied().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(code: i32) -> Finished {
        Finished { code, outcome: format!("{{\"code\":{code}}}") }
    }

    #[test]
    fn handles_are_unique_and_stale_ones_rejected() {
        let (a, _) = reserve();
        let (b, _) = reserve();
        assert!(a != 0 && b != 0 && a != b);
        assert!(matches!(checkout(a), Checkout::Code(ERR_BUSY)), "starting runs cannot be polled");
        finish_now(a, done(DONE));
        assert!(matches!(checkout(a), Checkout::Code(DONE)));
        assert!(matches!(checkout(a), Checkout::Code(DONE)), "a finished run keeps answering its code");
        assert_eq!(outcome(a).unwrap(), "{\"code\":0}");
        assert_eq!(outcome(b), Err(ERR_NOT_FINISHED));
        assert_eq!(free(a), 1);
        assert_eq!(free(a), ERR_HANDLE);
        assert!(matches!(checkout(a), Checkout::Code(ERR_HANDLE)));
        assert_eq!(outcome(a), Err(ERR_HANDLE));
        assert!(abort_handle(a).is_none() && bridge(a).is_none());
        // freeing a starting run takes effect when it finishes starting
        assert_eq!(free(b), 1);
        assert!(live().contains(&b));
        finish_now(b, done(ABORTED));
        assert!(!live().contains(&b));
        let (c, _) = reserve();
        release(c);
        assert!(!live().contains(&c));
    }

    #[test]
    fn with_session_needs_a_ready_debug_run() {
        let (h, _) = reserve();
        assert_eq!(with_session(h, |_| ()).unwrap_err(), ERR_BUSY);
        finish_now(h, done(DONE));
        assert_eq!(with_session(h, |_| ()).unwrap_err(), ERR_NOT_DEBUG);
        assert_eq!(free(h), 1);
        assert_eq!(with_session(h, |_| ()).unwrap_err(), ERR_HANDLE);
    }
}
