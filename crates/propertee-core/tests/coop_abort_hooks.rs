//! `AbortHandle::on_abort` callbacks and the latch → run chaining that SHELL's kill-on-abort
//! relies on (a deliberate deviation: Java never interrupts the fiber blocked in `Shell.run` on
//! abort, and the process completes).

use propertee_core::coop::{AbortHandle, Run, SystemClock};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn counter() -> (Arc<AtomicUsize>, impl FnOnce() + Send + 'static) {
    let n = Arc::new(AtomicUsize::new(0));
    let m = Arc::clone(&n);
    (n, move || {
        m.fetch_add(1, Ordering::SeqCst);
    })
}

#[test]
fn a_hook_runs_once_when_the_handle_is_triggered() {
    let h = AbortHandle::new();
    let (n, f) = counter();
    let _guard = h.on_abort(f);
    assert_eq!(n.load(Ordering::SeqCst), 0);
    h.abort();
    h.abort();
    assert_eq!(n.load(Ordering::SeqCst), 1);
}

#[test]
fn dropping_the_guard_unregisters_the_hook() {
    let h = AbortHandle::new();
    let (n, f) = counter();
    drop(h.on_abort(f));
    h.abort();
    assert_eq!(n.load(Ordering::SeqCst), 0);
}

#[test]
fn a_hook_on_a_triggered_handle_runs_at_once() {
    let h = AbortHandle::new();
    h.abort();
    let (n, f) = counter();
    let _guard = h.on_abort(f);
    assert_eq!(n.load(Ordering::SeqCst), 1);
}

#[test]
fn a_latch_abort_triggers_the_run_handle_and_its_hooks() {
    let latch = AbortHandle::new();
    let run = Run::with_abort(Arc::new(SystemClock), latch.clone());
    let own = run.abort_handle();
    let (n, f) = counter();
    let _guard = own.on_abort(f);
    latch.abort();
    assert!(own.is_aborted());
    assert_eq!(n.load(Ordering::SeqCst), 1);
}

#[test]
fn an_already_triggered_latch_aborts_a_new_run_handle() {
    let latch = AbortHandle::new();
    latch.abort();
    let run = Run::with_abort(Arc::new(SystemClock), latch);
    assert!(run.abort_handle().is_aborted());
}

#[test]
fn the_run_handle_never_triggers_the_latch() {
    let latch = AbortHandle::new();
    let run = Run::with_abort(Arc::new(SystemClock), latch.clone());
    run.abort_handle().abort();
    assert!(!latch.is_aborted());
}

#[test]
fn a_dropped_run_leaves_no_hook_on_a_long_lived_latch() {
    let latch = AbortHandle::new();
    let own = {
        let run = Run::with_abort(Arc::new(SystemClock), latch.clone());
        run.abort_handle()
    };
    latch.abort();
    assert!(!own.is_aborted(), "the chain must be unregistered with the run");
}
