//! Edge cases found in review: abort and fibers pending outside any op, clocks that do not keep
//! the `advance_idle` contract, failures racing an abort, and the cost of the local-offset lookup.

#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::{BoxFuture, Clock, CoopHandle, Run, Step, SystemClock};
use propertee_core::Signal;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

fn within<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs(secs)).expect("timed out")
}

/// A future that is not a `CoopHandle` op: pending until `release` is called, counting polls.
#[derive(Clone, Default)]
struct Foreign {
    state: Arc<Mutex<(bool, Option<Waker>)>>,
    polls: Arc<AtomicUsize>,
}

impl Foreign {
    fn release(&self) {
        let waker = {
            let mut s = self.state.lock().unwrap();
            s.0 = true;
            s.1.take()
        };
        if let Some(w) = waker {
            w.wake();
        }
    }
}

impl Future for Foreign {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        self.polls.fetch_add(1, Ordering::SeqCst);
        let mut s = self.state.lock().unwrap();
        if s.0 {
            Poll::Ready(())
        } else {
            s.1 = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

/// A fiber pending outside any op is BLOCKED on its own waker. An abort cannot resume it (it has
/// no op to fail with `Err(Abort)`), so it stays BLOCKED until its waker fires — Java's "BLOCKED
/// fibers observe the flag when the host call returns". It must not be re-polled in a loop.
#[test]
fn abort_leaves_a_fiber_pending_outside_any_op_blocked() {
    let foreign = Foreign::default();
    let (f, polls) = (foreign.clone(), Arc::clone(&foreign.polls));
    let after = Arc::new(Mutex::new(None));
    let a = Arc::clone(&after);
    let (step, steps_after_release) = within(10, move || {
        let mut run = Run::new(Arc::new(SystemClock));
        run.spawn_root("root", move |h| {
            Box::pin(async move {
                f.await;
                *a.lock().unwrap() = Some(h.checkpoint().is_err());
            })
        });
        assert_eq!(run.poll(), Step::WaitHost);
        run.abort_handle().abort();
        let step = run.poll();
        let again = run.poll();
        foreign.release();
        (step, (again, run.poll()))
    });
    assert_eq!(step, Step::WaitHost, "the aborted run waits for the foreign future");
    assert_eq!(steps_after_release, (Step::WaitHost, Step::Done));
    assert!(polls.load(Ordering::SeqCst) <= 3, "polled {} times", polls.load(Ordering::SeqCst));
    assert_eq!(*after.lock().unwrap(), Some(true), "it resumes when its waker fires, then sees the abort");
}

/// The same with sibling fibers: the aborted run unwinds every fiber that can observe the abort
/// and then waits (no busy loop) for the foreign one.
#[test]
fn abort_with_a_foreign_pending_sibling_does_not_spin() {
    let foreign = Foreign::default();
    let (f, polls) = (foreign.clone(), Arc::clone(&foreign.polls));
    let sibling_aborted = Arc::new(AtomicBool::new(false));
    let s = Arc::clone(&sibling_aborted);
    let step = within(10, move || {
        let mut run = Run::new(Arc::new(SystemClock));
        run.spawn_root("root", move |h| {
            Box::pin(async move {
                h.spawn("foreign", move |_| Box::pin(f));
                h.spawn("sleeper", move |w| {
                    Box::pin(async move {
                        s.store(matches!(w.sleep(60_000).await, Err(Signal::Abort)), Ordering::SeqCst);
                    })
                });
            })
        });
        assert!(matches!(run.poll(), Step::Sleep(_)));
        run.abort_handle().abort();
        let step = run.poll();
        foreign.release();
        (step, run.poll())
    });
    assert_eq!(step, (Step::WaitHost, Step::Done));
    assert!(sibling_aborted.load(Ordering::SeqCst));
    assert!(polls.load(Ordering::SeqCst) <= 3, "polled {} times", polls.load(Ordering::SeqCst));
}

/// A clock that answers `advance_idle` with `true` but does not reach the deadline (a broken or
/// coarse host clock) must not make `Run::poll` spin: the run reports `Step::Sleep`.
struct StuckClock;

impl Clock for StuckClock {
    fn monotonic_ns(&self) -> u64 {
        0
    }
    fn wall_ms(&self) -> i64 {
        0
    }
    fn local_offset_minutes(&self, _epoch_ms: i64) -> i32 {
        0
    }
    fn advance_idle(&self, _deadline_ns: u64) -> bool {
        true
    }
}

#[test]
fn a_clock_that_does_not_reach_the_deadline_cannot_spin_poll() {
    let step = within(10, || {
        let mut run = Run::new(Arc::new(StuckClock));
        run.spawn_root("root", |h| {
            Box::pin(async move {
                let _ = h.sleep(10).await;
            })
        });
        run.poll()
    });
    assert_eq!(step, Step::Sleep(10));
}

/// Java `blocking`: `try { return work.get(); } finally { reacquire(me); }` — when the run was
/// aborted, `reacquire`'s `AbortError` replaces whatever the work threw. A panic in the work is
/// therefore not re-raised on an aborted run; the fiber gets `Err(Abort)`. The work waits for the
/// aborter's go, so it is still running when the baton moves on (fast work would be done within
/// the head start the helper gets, and its panic re-raised before anyone aborts). The jar, 3 of 3
/// runs of the same shape on its `Coop` (`.scratch/c5/java/AbortWins.java`): the worker sees
/// `AbortError` (without the abort: the work's exception).
#[test]
fn blocking_work_that_panics_on_an_aborted_run_yields_abort() {
    struct SetOnDrop(Arc<AtomicBool>);
    impl Drop for SetOnDrop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let (r, unwound) = within(10, || {
        let out = Arc::new(Mutex::new(None));
        let o = Arc::clone(&out);
        let done = Arc::new(AtomicBool::new(false));
        let (go_tx, go_rx) = mpsc::channel::<()>();
        let mut run = Run::new(Arc::new(SystemClock));
        run.spawn_root("root", move |h| {
            Box::pin(async move {
                let parent = h.id();
                let pending = Arc::new(AtomicUsize::new(2));
                let (p1, p2) = (Arc::clone(&pending), Arc::clone(&pending));
                let (d1, d2) = (Arc::clone(&done), Arc::clone(&done));
                let o1 = Arc::clone(&o);
                // fiber 1: the work panics once the aborter says so
                h.spawn("worker", move |w| {
                    Box::pin(async move {
                        let r = w
                            .blocking(move || -> i32 {
                                let _g = SetOnDrop(d1);
                                let _ = go_rx.recv_timeout(Duration::from_secs(5));
                                panic!("work failed")
                            })
                            .await;
                        *o1.lock().unwrap() = Some(matches!(r, Err(Signal::Abort)));
                        if p1.fetch_sub(1, Ordering::SeqCst) == 1 {
                            w.wake(parent);
                        }
                    })
                });
                // fiber 2: keeps the baton until the panic is stored, then aborts the run
                h.spawn("aborter", move |w: CoopHandle| -> BoxFuture<()> {
                    Box::pin(async move {
                        let _ = w.yield_now().await; // let the worker start its work
                        let _ = go_tx.send(()); // the work fails now
                        let t0 = Instant::now();
                        while !d2.load(Ordering::SeqCst) && t0.elapsed() < Duration::from_secs(5) {
                            let _ = w.checkpoint();
                        }
                        thread::sleep(Duration::from_millis(30)); // the helper stores the panic
                        w.abort_run();
                        if p2.fetch_sub(1, Ordering::SeqCst) == 1 {
                            w.wake(parent);
                        }
                    })
                });
                let p = Arc::clone(&pending);
                let _ = h.await_children(move || p.load(Ordering::SeqCst) == 0).await;
            })
        });
        let caught = std::panic::catch_unwind(AssertUnwindSafe(|| run.block_on()));
        let r = out.lock().unwrap().take();
        (r, caught.is_ok())
    });
    assert!(unwound, "the panic must not escape an aborted run");
    assert_eq!(r, Some(true));
}

/// DATE/TIME call `Clock::local_offset_minutes` once per call; the JVM resolves its default zone
/// once per process. The lookup must not re-read and re-parse the zone file every time.
#[test]
fn local_offset_lookup_is_cheap_after_first_use() {
    let clock = SystemClock;
    let now = clock.wall_ms();
    let first = clock.local_offset_minutes(now);
    let named = SystemClock::local_offset_minutes_with_tz(Some("America/New_York"), now);
    let t0 = Instant::now();
    for i in 0..2000 {
        assert_eq!(clock.local_offset_minutes(now), first);
        let _ = SystemClock::local_offset_minutes_with_tz(Some("America/New_York"), now + i);
    }
    let elapsed = t0.elapsed();
    // cached: about 1 ms in a debug build; re-reading the zone file every time: about 100 ms
    assert!(elapsed < Duration::from_millis(40), "4000 lookups took {elapsed:?}");
    assert_eq!(SystemClock::local_offset_minutes_with_tz(Some("America/New_York"), now), named);
}

/// The same rule in inline mode (a debugger `eval` runs `blocking` work in place): the abort
/// wins over a failure of the work; on a live run the panic still reaches the caller.
#[test]
fn inline_blocking_work_that_panics_yields_abort_only_on_an_aborted_run() {
    let r = within(10, || {
        let out = Arc::new(Mutex::new(Vec::new()));
        let o = Arc::clone(&out);
        let mut run = Run::new(Arc::new(SystemClock));
        run.spawn_root("root", move |h| {
            Box::pin(async move {
                let ih = h.inline();
                let live = std::panic::catch_unwind(AssertUnwindSafe(|| {
                    propertee_core::coop::run_inline(ih.blocking(|| -> i32 { panic!("work failed") }))
                }));
                o.lock().unwrap().push(live.is_err()); // the panic propagated
                h.abort_run();
                let aborted = propertee_core::coop::run_inline(ih.blocking(|| -> i32 { panic!("work failed") }));
                o.lock().unwrap().push(matches!(aborted, Err(Signal::Abort)));
            })
        });
        run.block_on();
        let v = out.lock().unwrap().clone();
        v
    });
    assert_eq!(r, [true, true]);
}
