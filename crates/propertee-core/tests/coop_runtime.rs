//! Port of Java `coop/CoopRuntimeTest`: the spike's validated properties as regression tests
//! (docs/spike-findings.md), against `coop::Run` / `coop::CoopHandle`.
//!
//! Java's `Coop.run` maps to a `Run` driven by `block_on`; `Coop.abort()` (the latch) to an
//! `AbortHandle` attached with `Run::with_abort`; a body's thrown `AbortError` to the
//! `Err(Signal::Abort)` the root fiber records.

#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::{AbortHandle, BoxFuture, Clock, CoopHandle, Run, Step, SystemClock};
use propertee_core::Signal;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

type Task = Box<dyn FnOnce(CoopHandle) -> BoxFuture<()> + Send>;

fn clock() -> Arc<dyn Clock> {
    Arc::new(SystemClock)
}

/// Java `assertTimeoutPreemptively`: run `f` on another thread, fail after `secs`.
fn within<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs(secs)).expect("timed out")
}

/// Java `runParallel`: spawn child fibers, run them cooperatively, and wait for all to finish
/// (a PD-style mini-multi). Returns what the root's `await_children` returned.
fn run_parallel(run: &mut Run, tasks: Vec<Task>) -> Result<(), Signal> {
    let outcome = Arc::new(Mutex::new(None));
    let out = Arc::clone(&outcome);
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let parent = h.id();
            let remaining = Arc::new(AtomicUsize::new(tasks.len()));
            for t in tasks {
                let remaining = Arc::clone(&remaining);
                h.spawn("w", move |w| {
                    let body = t(w.clone());
                    Box::pin(async move {
                        body.await; // a worker's own Err(Abort) ends its body (Java: dies quietly)
                        if remaining.fetch_sub(1, Ordering::SeqCst) == 1 {
                            w.wake(parent);
                        }
                    })
                });
            }
            let rem = Arc::clone(&remaining);
            let r = h.await_children(move || rem.load(Ordering::SeqCst) == 0).await;
            *out.lock().unwrap() = Some(r);
        })
    });
    run.block_on();
    let r = outcome.lock().unwrap().take();
    r.expect("the root fiber finished")
}

/// Run `body` as the root fiber of `run` to completion; its value.
fn run_root<T: Send + 'static>(run: &mut Run, body: impl FnOnce(CoopHandle) -> BoxFuture<T>) -> T {
    let slot = Arc::new(Mutex::new(None));
    let out = Arc::clone(&slot);
    run.spawn_root("root", move |h| {
        let fut = body(h);
        Box::pin(async move {
            let v = fut.await;
            *out.lock().unwrap() = Some(v);
        })
    });
    run.block_on();
    let v = slot.lock().unwrap().take();
    v.expect("the root fiber finished")
}

/// Java `abortSoon`: trigger `latch` from a plain thread after 50 ms.
fn abort_soon(latch: &AbortHandle) {
    let latch = latch.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        latch.abort();
    });
}

#[test]
fn root_runs_to_completion() {
    let mut run = Run::new(clock());
    let out = run_root(&mut run, |_h| Box::pin(async { "ran".to_string() }));
    assert_eq!(out, "ran");
}

#[test]
fn deterministic_round_robin() {
    for _ in 0..20 {
        let mut run = Run::new(clock());
        let order = Arc::new(Mutex::new(String::new()));
        let tasks: Vec<Task> = ["A", "B", "C"]
            .into_iter()
            .map(|key| {
                let order = Arc::clone(&order);
                Box::new(move |h: CoopHandle| -> BoxFuture<()> {
                    Box::pin(async move {
                        for _ in 0..3 {
                            order.lock().unwrap().push_str(key);
                            h.yield_now().await.unwrap();
                        }
                    })
                }) as Task
            })
            .collect();
        run_parallel(&mut run, tasks).unwrap();
        assert_eq!(*order.lock().unwrap(), "ABCABCABC"); // id-ordered round-robin, stable across repeats
    }
}

#[test]
fn independent_sleeps_overlap() {
    let mut run = Run::new(clock());
    let tasks: Vec<Task> = (0..4)
        .map(|_| {
            Box::new(|h: CoopHandle| -> BoxFuture<()> {
                Box::pin(async move {
                    h.sleep(100).await.unwrap();
                })
            }) as Task
        })
        .collect();
    let t0 = Instant::now();
    run_parallel(&mut run, tasks).unwrap();
    let ms = t0.elapsed().as_millis();
    assert!(ms < 250, "4 sleeps of 100ms should overlap (~100ms), got {ms}ms");
    assert!(ms >= 100, "the sleeps really slept ({ms}ms)");
}

#[test]
fn blocking_returns_value_on_root() {
    let mut run = Run::new(clock());
    let v = run_root(&mut run, |h| Box::pin(async move { h.blocking(|| 42).await.unwrap() }));
    assert_eq!(v, 42);
}

#[test]
fn coop_is_reusable_across_runs_that_sleep() {
    // One session latch across two runs, each sleeping (Java: one Coop, two run() calls).
    let latch = AbortHandle::new();
    let x = within(5, move || {
        let x = Arc::new(AtomicUsize::new(0));
        let x1 = Arc::clone(&x);
        let mut r1 = Run::with_abort(clock(), latch.clone());
        run_root(&mut r1, move |h| {
            Box::pin(async move {
                h.sleep(10).await.unwrap();
                x1.fetch_add(1, Ordering::SeqCst);
            })
        });
        let x2 = Arc::clone(&x);
        let mut r2 = Run::with_abort(clock(), latch);
        run_root(&mut r2, move |h| {
            Box::pin(async move {
                h.sleep(10).await.unwrap();
                x2.fetch_add(10, Ordering::SeqCst);
            })
        });
        x.load(Ordering::SeqCst)
    });
    assert_eq!(x, 11);
}

#[test]
fn blocking_reacquires_baton_on_exception() {
    // If blocking() skipped the re-acquire, the run would never finish; reaching the assertion
    // proves the failure came back to the fiber on the baton.
    let r = within(10, || {
        let mut run = Run::new(clock());
        run_root(&mut run, |h| {
            Box::pin(
                async move { h.blocking(|| -> Result<i32, String> { Err("io failed".to_string()) }).await.unwrap() },
            )
        })
    });
    assert!(r.unwrap_err().contains("io failed"));
}

#[test]
fn blocking_reacquires_baton_on_panic() {
    // A panic in the work (Java: a RuntimeException) re-raises on the fiber after re-acquiring.
    let (msg, step) = within(10, || {
        let mut run = Run::new(clock());
        let caught = std::panic::catch_unwind(AssertUnwindSafe(|| {
            run_root(&mut run, |h| {
                Box::pin(async move { h.blocking(|| -> i32 { panic!("io failed") }).await.unwrap() })
            })
        }));
        let payload = caught.expect_err("the panic propagates out of the run");
        let msg = payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        (msg, run.poll()) // the run stays consistent: the unwound fiber is gone
    });
    assert!(msg.contains("io failed"), "{msg}");
    assert_eq!(step, Step::Done);
}

// ---- host abort (0.16.0) ----------------------------------------------

#[test]
fn abort_stops_a_busy_lone_fiber_from_another_thread() {
    let latch = AbortHandle::new();
    abort_soon(&latch);
    // A lone spinning fiber never releases the baton — only the checkpoint can end it.
    let r = within(10, move || {
        let mut run = Run::with_abort(clock(), latch);
        run_root(&mut run, |h| {
            Box::pin(async move {
                loop {
                    if let Err(e) = h.checkpoint() {
                        return e;
                    }
                }
            })
        })
    });
    assert!(matches!(r, Signal::Abort));
}

/// An abort between a fiber's last checkpoint and its sleep (modelled by aborting on the baton,
/// right before the sleep) used to be lost for the whole sleep in Java: the sleepers were already
/// drained, so nothing woke the fiber before its time (0.46.1).
#[test]
fn abort_right_before_a_sleep_is_not_lost_for_its_duration() {
    let resumed = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&resumed);
    let t0 = Instant::now();
    let r = within(10, move || {
        let mut run = Run::new(clock());
        run_root(&mut run, |h| {
            Box::pin(async move {
                h.abort_run();
                h.sleep(60_000).await?;
                flag.store(true, Ordering::SeqCst);
                Ok(())
            })
        })
    });
    assert!(matches!(r, Err(Signal::Abort)));
    assert!(!resumed.load(Ordering::SeqCst));
    assert!(t0.elapsed().as_millis() < 5_000);
}

/// An aborted run starts no new host call: the work never runs (a SHELL would spawn its
/// process) (Java 0.46.1).
#[test]
fn abort_right_before_a_blocking_call_skips_the_call() {
    let ran = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ran);
    let r = within(10, move || {
        let mut run = Run::new(clock());
        run_root(&mut run, |h| {
            Box::pin(async move {
                h.abort_run();
                h.blocking(move || flag.store(true, Ordering::SeqCst)).await
            })
        })
    });
    assert!(matches!(r, Err(Signal::Abort)));
    assert!(!ran.load(Ordering::SeqCst));
}

#[test]
fn abort_wakes_a_sleeping_fiber_early() {
    let latch = AbortHandle::new();
    abort_soon(&latch);
    let t0 = Instant::now();
    let r = within(10, move || {
        let mut run = Run::with_abort(clock(), latch);
        run_root(&mut run, |h| Box::pin(async move { h.sleep(60_000).await }))
    });
    assert!(matches!(r, Err(Signal::Abort)));
    let ms = t0.elapsed().as_millis();
    assert!(ms < 5_000, "a 60s sleep should be force-woken by abort, took {ms}ms");
}

/// Java: the abort is applied when the host call returns. Here a fiber suspended in `blocking`
/// is resumed at once with `Err(Abort)` and the work is detached (documented deviation) — the
/// observable contract is the same: the code after the blocking call never runs.
#[test]
fn abort_during_blocking_applies_when_the_host_call_returns() {
    let latch = AbortHandle::new();
    let (entered_tx, entered_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let killer_latch = latch.clone();
    let run_ended = Arc::new(AtomicBool::new(false));
    let ended = Arc::clone(&run_ended);
    let killer = thread::spawn(move || {
        let _ = entered_rx.recv();
        killer_latch.abort(); // fully applied before the host call is released below
                              // the run unwinds without waiting for the work
        let t0 = Instant::now();
        while !ended.load(Ordering::SeqCst) && t0.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(1));
        }
        let _ = release_tx.send(());
    });
    let work_done = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&work_done);
    let resumed_after_blocking = Arc::new(AtomicBool::new(false));
    let resumed = Arc::clone(&resumed_after_blocking);
    let ended = Arc::clone(&run_ended);
    let r = within(10, move || {
        let mut run = Run::with_abort(clock(), latch);
        let r = run_root(&mut run, move |h| {
            Box::pin(async move {
                let r = h
                    .blocking(move || {
                        let _ = entered_tx.send(());
                        let _ = release_rx.recv();
                        done.store(true, Ordering::SeqCst);
                        1
                    })
                    .await;
                if r.is_ok() {
                    resumed.store(true, Ordering::SeqCst); // must be unreachable
                }
                r
            })
        });
        ended.store(true, Ordering::SeqCst);
        r
    });
    assert!(matches!(r, Err(Signal::Abort)));
    assert!(!resumed_after_blocking.load(Ordering::SeqCst));
    killer.join().unwrap();
    // the detached work still ran to completion off the baton
    let t0 = Instant::now();
    while !work_done.load(Ordering::SeqCst) && t0.elapsed() < Duration::from_secs(5) {
        thread::sleep(Duration::from_millis(1));
    }
    assert!(work_done.load(Ordering::SeqCst));
}

#[test]
fn abort_before_run_is_latched() {
    let latch = AbortHandle::new();
    latch.abort(); // before the run exists
    let r = within(10, move || {
        let mut run = Run::with_abort(clock(), latch);
        run_root(&mut run, |h| Box::pin(async move { h.checkpoint() }))
    });
    assert!(matches!(r, Err(Signal::Abort)));
}

#[test]
fn abort_unwinds_sleeping_workers_and_the_waiting_parent() {
    let latch = AbortHandle::new();
    abort_soon(&latch);
    // Workers are force-woken and die of the abort; the last one wakes the WAITING parent, whose
    // own check then fails. Completing at all proves the drain.
    let r = within(10, move || {
        let mut run = Run::with_abort(clock(), latch);
        let tasks: Vec<Task> = (0..3)
            .map(|_| {
                Box::new(|h: CoopHandle| -> BoxFuture<()> {
                    Box::pin(async move {
                        assert!(matches!(h.sleep(60_000).await, Err(Signal::Abort)));
                    })
                }) as Task
            })
            .collect();
        run_parallel(&mut run, tasks)
    });
    assert!(matches!(r, Err(Signal::Abort)));
}
