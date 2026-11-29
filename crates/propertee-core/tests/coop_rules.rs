//! The exact Java `Scheduler` rules the `multi`/monitor fixtures depend on, plus the Rust-only
//! surface (`host`, `hold`, inline mode, `Run::poll` steps, virtual time) — `coop::Run` and
//! `coop::CoopHandle` driven directly with small fake fibers.

#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::{
    run_inline, AbortHandle, BoxFuture, Clock, CoopHandle, FiberId, HostFuture, Run, Step, SystemClock, VirtualClock,
};
use propertee_core::Signal;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

// ---- helpers ------------------------------------------------------------------------------

type Task = Box<dyn FnOnce(CoopHandle) -> BoxFuture<()> + Send>;

fn real() -> Arc<dyn Clock> {
    Arc::new(SystemClock)
}

fn virt() -> Arc<VirtualClock> {
    Arc::new(VirtualClock::new(0, 0))
}

fn within<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs(secs)).expect("timed out")
}

#[derive(Clone, Default)]
struct Trace(Arc<Mutex<Vec<String>>>);

impl Trace {
    fn push(&self, s: impl Into<String>) {
        self.0.lock().unwrap().push(s.into());
    }
    fn get(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

fn task<F, Fut>(f: F) -> Task
where
    F: FnOnce(CoopHandle) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    Box::new(move |h| Box::pin(f(h)))
}

/// Spawn `tasks` as children of the root, wait for all of them (Java `runParallel`); the
/// root's `await_children` result.
fn spawn_multi(run: &mut Run, tasks: Vec<Task>) -> Arc<Mutex<Option<Result<(), Signal>>>> {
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
                        body.await;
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
    outcome
}

fn run_multi(run: &mut Run, tasks: Vec<Task>) -> Result<(), Signal> {
    let outcome = spawn_multi(run, tasks);
    run.block_on();
    let r = outcome.lock().unwrap().take();
    r.expect("the root finished")
}

/// A clock the test moves by hand; `jumps` = whether it behaves like a virtual clock when idle.
struct ManualClock {
    now: AtomicU64,
    jumps: bool,
}

impl ManualClock {
    fn new(jumps: bool) -> Arc<ManualClock> {
        Arc::new(ManualClock { now: AtomicU64::new(0), jumps })
    }
    fn set_ns(&self, ns: u64) {
        self.now.store(ns, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn monotonic_ns(&self) -> u64 {
        self.now.load(Ordering::SeqCst)
    }
    fn wall_ms(&self) -> i64 {
        (self.monotonic_ns() / 1_000_000) as i64
    }
    fn local_offset_minutes(&self, _epoch_ms: i64) -> i32 {
        0
    }
    fn advance_idle(&self, deadline_ns: u64) -> bool {
        if self.jumps {
            self.now.fetch_max(deadline_ns, Ordering::SeqCst);
        }
        self.jumps
    }
}

/// Counts how often the wrapped fiber body is polled (= how often it got the baton).
struct Counted {
    inner: BoxFuture<()>,
    polls: Arc<AtomicUsize>,
}

impl Future for Counted {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        self.polls.fetch_add(1, Ordering::SeqCst);
        self.inner.as_mut().poll(cx)
    }
}

fn counted(polls: &Arc<AtomicUsize>, inner: impl Future<Output = ()> + Send + 'static) -> BoxFuture<()> {
    Box::pin(Counted { inner: Box::pin(inner), polls: Arc::clone(polls) })
}

struct Shot<T> {
    value: Option<T>,
    waker: Option<Waker>,
}

/// Completes the paired host future (from any thread).
struct Sender<T>(Arc<Mutex<Shot<T>>>);

impl<T> Sender<T> {
    fn send(&self, value: T) {
        let waker = {
            let mut s = self.0.lock().unwrap();
            s.value = Some(value);
            s.waker.take()
        };
        if let Some(w) = waker {
            w.wake();
        }
    }
}

struct Receiver<T> {
    cell: Arc<Mutex<Shot<T>>>,
    _dropped: Option<DropToken>,
}

impl<T> Future for Receiver<T> {
    type Output = T;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let mut s = self.cell.lock().unwrap();
        match s.value.take() {
            Some(v) => Poll::Ready(v),
            None => {
                s.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// A host future completed by `Sender::send`; `dropped` (if given) is set when it is dropped.
fn oneshot<T: Send + 'static>(dropped: Option<DropToken>) -> (Sender<T>, HostFuture<T>) {
    let cell = Arc::new(Mutex::new(Shot { value: None, waker: None }));
    (Sender(Arc::clone(&cell)), Box::pin(Receiver { cell, _dropped: dropped }))
}

#[derive(Clone)]
struct DropFlag(Arc<AtomicBool>);

impl DropFlag {
    fn new() -> DropFlag {
        DropFlag(Arc::new(AtomicBool::new(false)))
    }
    fn is_set(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    /// A token that sets this flag when dropped.
    fn guard(&self) -> DropToken {
        DropToken(Arc::clone(&self.0))
    }
}

struct DropToken(Arc<AtomicBool>);

impl Drop for DropToken {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

fn ms_of(clock: &dyn Clock) -> u64 {
    clock.monotonic_ns() / 1_000_000
}

// ---- sleeper order --------------------------------------------------------------------------

#[test]
fn sleepers_wake_in_deadline_then_id_order() {
    let clock = virt();
    let trace = Trace::default();
    let tasks: Vec<Task> = [30, 10, 20, 10]
        .into_iter()
        .map(|ms| {
            let (t, c) = (trace.clone(), Arc::clone(&clock));
            task(move |h| async move {
                h.sleep(ms).await.unwrap();
                t.push(format!("{}@{}", h.id(), ms_of(&*c)));
            })
        })
        .collect();
    let mut run = Run::new(clock.clone());
    run_multi(&mut run, tasks).unwrap();
    assert_eq!(trace.get(), ["2@10", "4@10", "3@20", "1@30"]);
}

/// Equal deadlines reached while the run is idle: Java's timer hands the free baton to the
/// first sleeper of `(deadline, id)` order, whatever the round-robin position.
#[test]
fn equal_deadlines_after_idle_wake_in_id_order() {
    let trace = Trace::default();
    let t = trace.clone();
    let tasks: Vec<Task> = vec![
        {
            let t = t.clone();
            task(move |h| async move {
                h.sleep(10).await.unwrap(); // 1st to sleep
                t.push("1");
            })
        },
        {
            let t = t.clone();
            task(move |h| async move {
                h.yield_now().await.unwrap();
                h.sleep(10).await.unwrap(); // 3rd to sleep (last_run_id = 2 when the run goes idle)
                t.push("2");
            })
        },
        task(move |h| async move {
            h.sleep(10).await.unwrap(); // 2nd to sleep
            t.push("3");
        }),
    ];
    let mut run = Run::new(virt());
    run_multi(&mut run, tasks).unwrap();
    assert_eq!(trace.get(), ["1", "2", "3"]);
}

/// Sleepers whose deadlines pass while another fiber holds the baton are all READY when it
/// releases it — they take turns round-robin, not in deadline order.
#[test]
fn sleepers_due_while_the_baton_is_held_take_turns_round_robin() {
    let clock = ManualClock::new(true);
    let trace = Trace::default();
    let (t, c) = (trace.clone(), Arc::clone(&clock));
    let mut run = Run::new(clock.clone());
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            for ms in [7, 9, 5] {
                // fibers 1, 2, 3; deadline order 3, 1, 2
                let t = t.clone();
                h.spawn("s", move |w| {
                    Box::pin(async move {
                        w.sleep(ms).await.unwrap();
                        t.push(w.id().to_string());
                    })
                });
            }
            h.yield_now().await.unwrap(); // 1, 2, 3 run and go to sleep; then the root again
            c.set_ns(100_000_000); // a long computation: every deadline passes on the root's watch
            h.yield_now().await.unwrap(); // all three READY: round-robin after the root
            t.push("root");
        })
    });
    run.block_on();
    assert_eq!(trace.get(), ["1", "2", "3", "root"]);
}

/// docs/PORTING_PLAN.ko.md risk table: a synchronous debugger handler waits for stdin while holding
/// the baton (the intended freeze). Sleepers that fall due meanwhile are all READY when the paused
/// fiber moves on, and take turns round-robin after it — Java's observable order.
#[test]
fn sleepers_due_during_a_synchronous_pause_take_turns_after_it() {
    let trace = Trace::default();
    let t = trace.clone();
    let mut run = Run::new(real());
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            for ms in [7, 9, 5] {
                let t = t.clone();
                h.spawn("s", move |w| {
                    Box::pin(async move {
                        w.sleep(ms).await.unwrap();
                        t.push(w.id().to_string());
                    })
                });
            }
            h.yield_now().await.unwrap(); // the sleepers start sleeping
            thread::sleep(Duration::from_millis(50)); // "reading stdin" on the baton
            t.push("resumed");
            h.yield_now().await.unwrap();
            t.push("root");
        })
    });
    within(5, move || run.block_on());
    assert_eq!(trace.get(), ["resumed", "1", "2", "3", "root"]);
}

/// The same sleepers reached while the run is idle wake in deadline order.
#[test]
fn idle_run_hands_the_baton_to_the_earliest_sleeper_first() {
    let clock = virt();
    let trace = Trace::default();
    let tasks: Vec<Task> = [7, 9, 5]
        .into_iter()
        .map(|ms| {
            let t = trace.clone();
            task(move |h| async move {
                h.sleep(ms).await.unwrap();
                t.push(h.id().to_string());
            })
        })
        .collect();
    let mut run = Run::new(clock);
    run_multi(&mut run, tasks).unwrap();
    assert_eq!(trace.get(), ["3", "1", "2"]);
}

// ---- yield / sleep ----------------------------------------------------------------------------

#[test]
fn lone_yield_keeps_the_baton() {
    let polls = Arc::new(AtomicUsize::new(0));
    let mut run = Run::new(real());
    run.spawn_root("root", |h| {
        counted(&polls, async move {
            for _ in 0..100 {
                h.yield_now().await.unwrap();
            }
        })
    });
    run.block_on();
    assert_eq!(polls.load(Ordering::SeqCst), 1, "alone: no hand-off, the body ran in one poll");
}

#[test]
fn yield_hands_off_when_another_fiber_is_ready() {
    let polls = Arc::new(AtomicUsize::new(0));
    let trace = Trace::default();
    let t = trace.clone();
    let mut run = Run::new(real());
    run.spawn_root("root", |h| {
        counted(&polls, async move {
            let t2 = t.clone();
            h.spawn("b", move |_| Box::pin(async move { t2.push("b") }));
            h.yield_now().await.unwrap();
            t.push("root");
            h.yield_now().await.unwrap(); // alone again
        })
    });
    run.block_on();
    assert_eq!(trace.get(), ["b", "root"]);
    assert_eq!(polls.load(Ordering::SeqCst), 2);
}

/// A fiber whose blocking work completed counts as READY in `yield_now`'s test (Java's
/// `reacquire` makes it READY asynchronously), so a lone spinner hands over to it.
#[test]
fn yield_counts_completed_blocking_work_as_ready() {
    let ok = within(10, || {
        let resumed = Arc::new(AtomicBool::new(false));
        let (r1, r2) = (Arc::clone(&resumed), Arc::clone(&resumed));
        let mut run = Run::new(real());
        let tasks: Vec<Task> = vec![
            task(move |h| async move {
                h.blocking(|| 1).await.unwrap();
                r1.store(true, Ordering::SeqCst);
            }),
            task(move |h| async move {
                let t0 = Instant::now();
                while !r2.load(Ordering::SeqCst) && t0.elapsed() < Duration::from_secs(5) {
                    h.yield_now().await.unwrap();
                }
            }),
        ];
        run_multi(&mut run, tasks).unwrap();
        resumed.load(Ordering::SeqCst)
    });
    assert!(ok);
}

/// A due sleeper counts as READY in `yield_now`'s test (Java's timer thread).
#[test]
fn yield_counts_due_sleepers_as_ready() {
    let ok = within(10, || {
        let woke = Arc::new(AtomicBool::new(false));
        let (w1, w2) = (Arc::clone(&woke), Arc::clone(&woke));
        let mut run = Run::new(real());
        let tasks: Vec<Task> = vec![
            task(move |h| async move {
                h.sleep(5).await.unwrap();
                w1.store(true, Ordering::SeqCst);
            }),
            task(move |h| async move {
                let t0 = Instant::now();
                while !w2.load(Ordering::SeqCst) && t0.elapsed() < Duration::from_secs(5) {
                    h.yield_now().await.unwrap();
                }
            }),
        ];
        run_multi(&mut run, tasks).unwrap();
        woke.load(Ordering::SeqCst)
    });
    assert!(ok);
}

#[test]
fn sleep_always_releases_the_baton() {
    for ms in [0, -5] {
        // alone: released, then picked again at once
        let polls = Arc::new(AtomicUsize::new(0));
        let mut run = Run::new(real());
        run.spawn_root("root", |h| {
            counted(&polls, async move {
                h.sleep(ms).await.unwrap();
            })
        });
        run.block_on();
        assert_eq!(polls.load(Ordering::SeqCst), 2, "SLEEP({ms}) released the baton once");

        // with another READY fiber: that one runs first
        let trace = Trace::default();
        let t = trace.clone();
        let mut run = Run::new(real());
        run.spawn_root("root", move |h| {
            Box::pin(async move {
                let t2 = t.clone();
                h.spawn("b", move |_| Box::pin(async move { t2.push("b") }));
                h.sleep(ms).await.unwrap();
                t.push("root");
            })
        });
        run.block_on();
        assert_eq!(trace.get(), ["b", "root"], "SLEEP({ms})");
    }
}

/// Java `Scheduler.wakeAt` (spec v0.33.0, `CoopRuntimeTest.aLongSleepWakesNoEarlierThanItShould`):
/// a sleep of up to 9e15 ms — or of `Long.MAX_VALUE` ms — saturates its wake time instead of
/// wrapping into the past, where it used to return at once. A virtual clock jumps to the wake
/// time; on the real clock the fiber is still asleep until the run is aborted.
#[test]
fn a_long_sleep_wakes_no_earlier_than_it_should() {
    for ms in [10_000_000_000_000, 9_007_199_254_740_991, i64::MAX] {
        let clock = virt();
        let mut run = Run::new(clock.clone());
        run.spawn_root("root", move |h| Box::pin(async move { h.sleep(ms).await.unwrap() }));
        within(5, move || run.block_on());
        assert_eq!(clock.monotonic_ns(), i64::MAX as u64, "SLEEP({ms})");
    }
    let mut run = Run::new(real());
    let abort = run.abort_handle();
    let woke = Arc::new(AtomicUsize::new(0));
    let w = Arc::clone(&woke);
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let _ = h.sleep(i64::MAX).await;
            w.fetch_add(1, Ordering::SeqCst);
        })
    });
    let driver = thread::spawn(move || run.block_on());
    thread::sleep(Duration::from_millis(200));
    assert_eq!(woke.load(Ordering::SeqCst), 0, "still asleep");
    abort.abort();
    driver.join().unwrap();
    assert_eq!(woke.load(Ordering::SeqCst), 1);
}

// ---- ids, DONE removal, spawn, await/wake ----------------------------------------------------

#[test]
fn ids_and_round_robin_after_done_removal() {
    let trace = Trace::default();
    let ids = Arc::new(Mutex::new(Vec::new()));
    let (t, ids2) = (trace.clone(), Arc::clone(&ids));
    let mut run = Run::new(real());
    let root = run.spawn_root("root", move |h| {
        Box::pin(async move {
            let parent = h.id();
            let remaining = Arc::new(AtomicUsize::new(3));
            let finish = {
                let remaining = Arc::clone(&remaining);
                move |w: &CoopHandle| {
                    if remaining.fetch_sub(1, Ordering::SeqCst) == 1 {
                        w.wake(parent);
                    }
                }
            };
            let (t1, f1, rem1, ids3) = (t.clone(), finish.clone(), Arc::clone(&remaining), Arc::clone(&ids2));
            let id1 = h.spawn("one", move |w| {
                Box::pin(async move {
                    t1.push("1:0");
                    w.yield_now().await.unwrap();
                    t1.push("1:1");
                    rem1.fetch_add(1, Ordering::SeqCst);
                    let (t4, f4) = (t1.clone(), f1.clone());
                    let id4 = w.spawn("four", move |w4| {
                        Box::pin(async move {
                            t4.push("4:0");
                            w4.yield_now().await.unwrap();
                            t4.push("4:1");
                            f4(&w4);
                        })
                    });
                    ids3.lock().unwrap().push(id4);
                    w.yield_now().await.unwrap();
                    t1.push("1:2");
                    f1(&w);
                })
            });
            let (t2, f2) = (t.clone(), finish.clone());
            let id2 = h.spawn("two", move |w| {
                Box::pin(async move {
                    t2.push("2:0"); // DONE after its first turn
                    f2(&w);
                })
            });
            let (t3, f3) = (t.clone(), finish.clone());
            let id3 = h.spawn("three", move |w| {
                Box::pin(async move {
                    t3.push("3:0");
                    w.yield_now().await.unwrap();
                    t3.push("3:1");
                    w.yield_now().await.unwrap();
                    t3.push("3:2");
                    f3(&w);
                })
            });
            ids2.lock().unwrap().extend([id1, id2, id3]);
            let rem = Arc::clone(&remaining);
            h.await_children(move || rem.load(Ordering::SeqCst) == 0).await.unwrap();
            t.push("root");
        })
    });
    run.block_on();
    assert_eq!(root, 0);
    assert_eq!(*ids.lock().unwrap(), [1, 2, 3, 4], "ids in spawn order, continuing across fibers");
    assert_eq!(trace.get(), ["1:0", "2:0", "3:0", "1:1", "3:1", "4:0", "1:2", "3:2", "4:1", "root"]);
}

#[test]
fn await_children_returns_at_once_when_done() {
    let polls = Arc::new(AtomicUsize::new(0));
    let mut run = Run::new(real());
    run.spawn_root("root", |h| {
        counted(&polls, async move {
            h.await_children(|| true).await.unwrap();
        })
    });
    run.block_on();
    assert_eq!(polls.load(Ordering::SeqCst), 1, "no suspension");

    // Java returns before its abort check on this path
    let latch = AbortHandle::new();
    latch.abort();
    let r = Arc::new(Mutex::new(None));
    let r2 = Arc::clone(&r);
    let mut run = Run::with_abort(real(), latch);
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            *r2.lock().unwrap() = Some(h.await_children(|| true).await.is_ok());
        })
    });
    run.block_on();
    assert_eq!(*r.lock().unwrap(), Some(true));
}

#[test]
fn wake_is_a_noop_unless_waiting() {
    let clock = virt();
    let trace = Trace::default();
    let sleeper_id = Arc::new(AtomicU64::new(u64::MAX));
    let (t1, c1, s1) = (trace.clone(), Arc::clone(&clock), Arc::clone(&sleeper_id));
    let (t2, s2) = (trace.clone(), Arc::clone(&sleeper_id));
    let tasks: Vec<Task> = vec![
        task(move |h| async move {
            s1.store(u64::from(h.id()), Ordering::SeqCst);
            h.sleep(1000).await.unwrap();
            t1.push(format!("sleeper@{}", ms_of(&*c1)));
        }),
        task(move |h| async move {
            let id = s2.load(Ordering::SeqCst) as FiberId;
            h.wake(id); // SLEEPING: no-op
            h.wake(999); // unknown: no-op
            h.wake(h.id()); // RUNNING: no-op
            t2.push("waker");
        }),
    ];
    let mut run = Run::new(clock);
    run_multi(&mut run, tasks).unwrap();
    assert_eq!(trace.get(), ["waker", "sleeper@1000"]);
}

// ---- abort -------------------------------------------------------------------------------------

/// Java parity: a fiber READY after a hand-off resumes normally after an abort (no check after
/// re-acquiring in `yield_`) and dies at its next checkpoint.
#[test]
fn abort_resumes_a_yielded_fiber_until_its_next_checkpoint() {
    let trace = Trace::default();
    let (t1, t2) = (trace.clone(), trace.clone());
    let tasks: Vec<Task> = vec![
        task(move |h| async move {
            t1.push("1a");
            h.yield_now().await.unwrap();
            t1.push("1b");
            if let Err(Signal::Abort) = h.yield_now().await {
                t1.push("1:abort");
            }
        }),
        task(move |h| async move {
            t2.push("2a");
            h.abort_run();
            if let Err(Signal::Abort) = h.yield_now().await {
                t2.push("2:abort");
            }
        }),
    ];
    let mut run = Run::new(real());
    let r = run_multi(&mut run, tasks);
    assert!(matches!(r, Err(Signal::Abort)));
    assert_eq!(trace.get(), ["1a", "2a", "2:abort", "1b", "1:abort"]);
}

#[test]
fn abort_scopes_run_handle_latch_and_abort_run() {
    fn checkpoint_of(run: &mut Run) -> bool {
        let r = Arc::new(AtomicBool::new(false));
        let r2 = Arc::clone(&r);
        run.spawn_root("root", move |h| {
            Box::pin(async move {
                r2.store(h.checkpoint().is_err(), Ordering::SeqCst);
            })
        });
        run.block_on();
        r.load(Ordering::SeqCst)
    }
    let latch = AbortHandle::new();

    // Run::abort_handle: this run only
    let mut r1 = Run::with_abort(real(), latch.clone());
    r1.abort_handle().abort();
    assert!(r1.is_aborted());
    assert!(checkpoint_of(&mut r1));
    assert!(!latch.is_aborted());

    // CoopHandle::abort_run: this run only, not the latch
    let mut r2 = Run::with_abort(real(), latch.clone());
    assert!(!r2.is_aborted());
    let seen = Arc::new(AtomicBool::new(false));
    let seen2 = Arc::clone(&seen);
    r2.spawn_root("root", move |h| {
        Box::pin(async move {
            h.abort_run();
            seen2.store(h.is_aborted() && h.checkpoint().is_err(), Ordering::SeqCst);
        })
    });
    r2.block_on();
    assert!(seen.load(Ordering::SeqCst));
    assert!(!latch.is_aborted());

    // a run with an untriggered latch runs normally
    let mut r3 = Run::with_abort(real(), latch.clone());
    assert!(!checkpoint_of(&mut r3));

    // a triggered latch aborts every later run
    latch.abort();
    let mut r4 = Run::with_abort(real(), latch.clone());
    assert!(r4.is_aborted());
    assert!(checkpoint_of(&mut r4));
    let mut r5 = Run::with_abort(real(), latch.clone());
    assert!(checkpoint_of(&mut r5));
    // runs without the latch are unaffected
    let mut r6 = Run::new(real());
    assert!(!checkpoint_of(&mut r6));
}

/// Deviation from Java (documented): a SLEEP that starts after the abort returns at once.
#[test]
fn sleep_after_abort_returns_at_once() {
    let t0 = Instant::now();
    let r = within(10, || {
        let r = Arc::new(Mutex::new(None));
        let r2 = Arc::clone(&r);
        let mut run = Run::new(real());
        run.spawn_root("root", move |h| {
            Box::pin(async move {
                h.abort_run();
                *r2.lock().unwrap() = Some(h.sleep(60_000).await);
            })
        });
        run.block_on();
        let v = r.lock().unwrap().take();
        v
    });
    assert!(matches!(r, Some(Err(Signal::Abort))));
    assert!(t0.elapsed() < Duration::from_secs(2));
}

/// Children suspended in `host` are resumed with `Err(Abort)` at once; the last one wakes the
/// WAITING parent, whose own check fails. The host futures are dropped.
#[test]
fn abort_unwinds_children_blocked_in_host_and_the_waiting_parent() {
    let flags: Vec<DropFlag> = (0..3).map(|_| DropFlag::new()).collect();
    let mut senders = Vec::new();
    let mut tasks: Vec<Task> = Vec::new();
    for flag in &flags {
        let (tx, fut) = oneshot::<i32>(Some(flag.guard()));
        let guard = flag.guard();
        senders.push(tx);
        tasks.push(task(move |h| async move {
            let _guard = guard; // the fiber's frame is dropped when it ends
            assert!(matches!(h.host(fut).await, Err(Signal::Abort)));
        }));
    }
    let mut run = Run::new(real());
    let outcome = spawn_multi(&mut run, tasks);
    assert_eq!(run.poll(), Step::WaitHost);
    run.abort_handle().abort();
    assert_eq!(run.poll(), Step::Done);
    assert!(matches!(outcome.lock().unwrap().take(), Some(Err(Signal::Abort))));
    assert!(flags.iter().all(DropFlag::is_set));
    drop(senders); // completing now is harmless
}

#[test]
fn abort_resumes_a_fiber_blocked_in_host_at_once() {
    let flag = DropFlag::new();
    let (_tx, fut) = oneshot::<i32>(Some(flag.guard()));
    let guard_flag = DropFlag::new();
    let guard = guard_flag.guard();
    let r = Arc::new(Mutex::new(None));
    let r2 = Arc::clone(&r);
    let mut run = Run::new(real());
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let _g = guard;
            *r2.lock().unwrap() = Some(h.host(fut).await);
        })
    });
    assert_eq!(run.poll(), Step::WaitHost);
    assert!(!guard_flag.is_set());
    run.abort_handle().abort();
    assert_eq!(run.poll(), Step::Done);
    assert!(matches!(r.lock().unwrap().take(), Some(Err(Signal::Abort))));
    let _ = flag;
}

// ---- hold / host -------------------------------------------------------------------------------

#[test]
fn hold_keeps_the_baton_until_the_host_completes() {
    let (tx, fut) = oneshot::<i32>(None);
    let trace = Trace::default();
    let t = trace.clone();
    let mut run = Run::new(real());
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let tc = t.clone();
            h.spawn("c", move |w| {
                Box::pin(async move {
                    w.sleep(1).await.unwrap();
                    tc.push("c");
                })
            });
            h.yield_now().await.unwrap(); // c runs and goes to sleep
            let tb = t.clone();
            h.spawn("b", move |_| Box::pin(async move { tb.push("b") }));
            t.push("before-hold");
            let v = h.hold(fut).await;
            t.push(format!("after-hold {v}"));
        })
    });
    assert_eq!(run.poll(), Step::WaitHost);
    thread::sleep(Duration::from_millis(30)); // c's deadline passes: still frozen
    assert_eq!(run.poll(), Step::WaitHost);
    assert_eq!(trace.get(), ["before-hold"], "b (READY) and c (due) must not run during the hold");
    tx.send(7);
    assert_eq!(run.poll(), Step::Done);
    // c (id 1, due) and b (id 2, READY) then take turns after the root: round-robin by id
    assert_eq!(trace.get(), ["before-hold", "after-hold 7", "c", "b"]);
}

#[test]
fn abort_does_not_interrupt_hold() {
    let (tx, fut) = oneshot::<i32>(None);
    let trace = Trace::default();
    let t = trace.clone();
    let mut run = Run::new(real());
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let v = h.hold(fut).await;
            t.push(format!("held {v}"));
            if h.checkpoint().is_err() {
                t.push("aborted");
            }
        })
    });
    assert_eq!(run.poll(), Step::WaitHost);
    run.abort_handle().abort();
    assert_eq!(run.poll(), Step::WaitHost, "the hold is not interrupted");
    tx.send(3);
    assert_eq!(run.poll(), Step::Done);
    assert_eq!(trace.get(), ["held 3", "aborted"]);
}

#[test]
fn hold_ready_at_once_keeps_running() {
    let polls = Arc::new(AtomicUsize::new(0));
    let mut run = Run::new(real());
    run.spawn_root("root", |h| {
        counted(&polls, async move {
            let v = h.hold(Box::pin(async { 4 })).await;
            assert_eq!(v, 4);
        })
    });
    run.block_on();
    assert_eq!(polls.load(Ordering::SeqCst), 1);
}

#[test]
fn host_ready_future_passes_the_baton_once() {
    // alone: released once, picked again
    let polls = Arc::new(AtomicUsize::new(0));
    let mut run = Run::new(real());
    run.spawn_root("root", |h| {
        counted(&polls, async move {
            assert_eq!(h.host(Box::pin(async { 5 })).await.unwrap(), 5);
        })
    });
    run.block_on();
    assert_eq!(polls.load(Ordering::SeqCst), 2);

    // with another READY fiber: it runs first
    let trace = Trace::default();
    let t = trace.clone();
    let mut run = Run::new(real());
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let tb = t.clone();
            h.spawn("b", move |_| Box::pin(async move { tb.push("b") }));
            let v = h.host(Box::pin(async { 5 })).await.unwrap();
            t.push(format!("root {v}"));
        })
    });
    run.block_on();
    assert_eq!(trace.get(), ["b", "root 5"]);
}

#[test]
fn host_pending_future_releases_the_baton() {
    let (tx, fut) = oneshot::<i32>(None);
    let trace = Trace::default();
    let t = trace.clone();
    let mut run = Run::new(real());
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let tb = t.clone();
            h.spawn("b", move |_| Box::pin(async move { tb.push("b") }));
            let v = h.host(fut).await.unwrap();
            t.push(format!("root {v}"));
        })
    });
    assert_eq!(run.poll(), Step::WaitHost);
    assert_eq!(trace.get(), ["b"]);
    // completed from another thread while a driver waits on the condvar
    let sender = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        tx.send(9);
    });
    within(5, move || run.block_on());
    sender.join().unwrap();
    assert_eq!(trace.get(), ["b", "root 9"]);
}

#[test]
fn blocking_work_overlaps_other_fibers() {
    let trace = Trace::default();
    let (ta, tb) = (trace.clone(), trace.clone());
    let tasks: Vec<Task> = vec![
        task(move |h| async move {
            ta.push("A-start");
            h.blocking(|| thread::sleep(Duration::from_millis(100))).await.unwrap();
            ta.push("A-end");
        }),
        task(move |h| async move {
            for i in 0..5 {
                tb.push(format!("B{i}"));
                h.yield_now().await.unwrap();
            }
        }),
    ];
    let t0 = Instant::now();
    let mut run = Run::new(real());
    run_multi(&mut run, tasks).unwrap();
    assert!(t0.elapsed() < Duration::from_millis(1000));
    assert_eq!(trace.get(), ["A-start", "B0", "B1", "B2", "B3", "B4", "A-end"]);
}

#[test]
fn many_concurrent_blocking_calls_do_not_serialize() {
    // every blocking call gets its own helper (none waits for another to finish)
    let (tx, rx) = mpsc::channel::<()>();
    let rx = Arc::new(Mutex::new(rx));
    let tasks: Vec<Task> = (0..8)
        .map(|i| {
            let (tx, rx) = (tx.clone(), Arc::clone(&rx));
            task(move |h| async move {
                if i == 7 {
                    // the last one releases the others
                    h.blocking(move || {
                        for _ in 0..7 {
                            let _ = tx.send(());
                        }
                    })
                    .await
                    .unwrap();
                } else {
                    h.blocking(move || {
                        let r = rx.lock().unwrap().recv_timeout(Duration::from_secs(5));
                        assert!(r.is_ok(), "blocked behind another blocking call");
                    })
                    .await
                    .unwrap();
                }
            })
        })
        .collect();
    within(10, move || {
        let mut run = Run::new(real());
        run_multi(&mut run, tasks).unwrap();
    });
}

// ---- driving: steps, virtual time -----------------------------------------------------------

#[test]
fn poll_reports_sleep_waithost_and_done() {
    let clock = ManualClock::new(false); // a "real" clock the test moves
    let mut run = Run::new(clock.clone());
    run.spawn_root("root", |h| Box::pin(async move { h.sleep(10).await.unwrap() }));
    assert_eq!(run.poll(), Step::Sleep(10));
    clock.set_ns(9_500_000);
    assert_eq!(run.poll(), Step::Sleep(1), "rounded up");
    clock.set_ns(10_000_000);
    assert_eq!(run.poll(), Step::Done);
    assert_eq!(run.poll(), Step::Done);

    let (tx, fut) = oneshot::<()>(None);
    let mut run = Run::new(clock.clone());
    run.spawn_root("root", |h| Box::pin(async move { h.host(fut).await.unwrap() }));
    assert_eq!(run.poll(), Step::WaitHost);
    assert_eq!(run.poll(), Step::WaitHost);
    tx.send(());
    assert_eq!(run.poll(), Step::Done);

    let mut empty = Run::new(clock);
    assert_eq!(empty.poll(), Step::Done);
}

/// A trace of (fiber, virtual ms) for a run mixing sleeps, yields, spawns and a monitor.
fn virtual_scenario() -> Vec<(FiberId, u64)> {
    let clock = virt();
    let trace = Arc::new(Mutex::new(Vec::new()));
    let remaining = Arc::new(AtomicUsize::new(6));
    let mut tasks: Vec<Task> = (0..6u64)
        .map(|i| {
            let (tr, c, rem) = (Arc::clone(&trace), Arc::clone(&clock), Arc::clone(&remaining));
            task(move |h| async move {
                for step in 0..4u64 {
                    tr.lock().unwrap().push((h.id(), ms_of(&*c)));
                    if (i + step) % 3 == 0 {
                        h.sleep((((i * 7 + step * 3) % 5) * 10) as i64).await.unwrap();
                    } else {
                        h.yield_now().await.unwrap();
                    }
                }
                rem.fetch_sub(1, Ordering::SeqCst);
            })
        })
        .collect();
    let (tr, c, rem) = (Arc::clone(&trace), Arc::clone(&clock), Arc::clone(&remaining));
    tasks.push(task(move |h| async move {
        while rem.load(Ordering::SeqCst) > 0 {
            h.sleep(15).await.unwrap();
            tr.lock().unwrap().push((h.id(), ms_of(&*c)));
        }
    }));
    let mut run = Run::new(clock);
    run_multi(&mut run, tasks).unwrap();
    let v = trace.lock().unwrap().clone();
    v
}

#[test]
fn virtual_clock_runs_are_deterministic() {
    let first = virtual_scenario();
    assert!(first.len() > 24);
    assert!(first.iter().any(|&(_, ms)| ms > 0), "virtual time moved");
    for _ in 0..49 {
        assert_eq!(virtual_scenario(), first);
    }
}

#[test]
fn virtual_clock_skips_idle_sleeps_without_wall_time() {
    let clock = virt();
    let t0 = Instant::now();
    let mut run = Run::new(clock.clone());
    run.spawn_root("root", |h| {
        Box::pin(async move {
            for _ in 0..1000 {
                h.sleep(3_600_000).await.unwrap(); // an hour each
            }
        })
    });
    run.block_on();
    assert!(t0.elapsed() < Duration::from_secs(2));
    assert_eq!(clock.monotonic_ns(), 1000 * 3_600_000 * 1_000_000);
    assert_eq!(clock.wall_ms(), 1000 * 3_600_000);

    // poll() jumps too: a poll-driven host never sees Step::Sleep with a virtual clock
    let mut run = Run::new(virt());
    run.spawn_root("root", |h| Box::pin(async move { h.sleep(5_000).await.unwrap() }));
    assert_eq!(run.poll(), Step::Done);
}

/// Blocking/host work takes no virtual time: the clock never jumps past it.
#[test]
fn virtual_time_stands_still_while_blocking_work_is_in_flight() {
    let clock = virt();
    let trace = Trace::default();
    let (ta, tb, c) = (trace.clone(), trace.clone(), Arc::clone(&clock));
    let tasks: Vec<Task> = vec![
        task(move |h| async move {
            h.blocking(|| thread::sleep(Duration::from_millis(30))).await.unwrap();
            ta.push("A");
        }),
        task(move |h| async move {
            h.sleep(10).await.unwrap();
            tb.push(format!("B@{}", ms_of(&*c)));
        }),
    ];
    within(10, move || {
        let mut run = Run::new(clock);
        run_multi(&mut run, tasks).unwrap();
    });
    assert_eq!(trace.get(), ["A", "B@10"]);
}

// ---- inline mode ------------------------------------------------------------------------------

#[test]
fn run_inline_outside_a_run() {
    assert_eq!(run_inline(async { 40 + 2 }), 42);
    let (tx, fut) = oneshot::<&'static str>(None);
    let sender = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        tx.send("parked until woken");
    });
    assert_eq!(run_inline(fut), "parked until woken");
    sender.join().unwrap();
}

#[test]
fn inline_ops_never_hand_off_the_baton() {
    let clock = virt();
    let trace = Trace::default();
    let (t, c) = (trace.clone(), Arc::clone(&clock));
    let flags = Arc::new(Mutex::new((false, false)));
    let f2 = Arc::clone(&flags);
    let mut run = Run::new(clock.clone());
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let tb = t.clone();
            h.spawn("b", move |_| Box::pin(async move { tb.push("b") }));
            let ih = h.inline();
            *f2.lock().unwrap() = (h.is_inline(), ih.is_inline());
            let t2 = t.clone();
            let sum = run_inline(async {
                ih.yield_now().await?;
                ih.checkpoint()?;
                t2.push("i1");
                ih.sleep(5_000).await?; // a virtual clock jumps instead of sleeping
                t2.push(format!("i2@{}", ms_of(&*c)));
                let a = ih.blocking(|| 2).await?;
                let b = ih.host(Box::pin(async { 3 })).await?;
                let d = ih.hold(Box::pin(async { 4 })).await;
                ih.await_children(|| true).await?;
                t2.push("i3");
                Ok::<i32, Signal>(a + b + d)
            });
            t.push(format!("sum {}", sum.unwrap()));
            h.yield_now().await.unwrap();
        })
    });
    run.block_on();
    assert_eq!(*flags.lock().unwrap(), (false, true));
    assert_eq!(trace.get(), ["i1", "i2@5000", "i3", "sum 9", "b"]);
}

#[test]
fn inline_host_waits_for_a_completion_from_another_thread() {
    let (tx, fut) = oneshot::<i32>(None);
    let r = within(10, move || {
        let r = Arc::new(Mutex::new(None));
        let r2 = Arc::clone(&r);
        let mut run = Run::new(real());
        run.spawn_root("root", move |h| {
            Box::pin(async move {
                let sender = thread::spawn(move || {
                    thread::sleep(Duration::from_millis(20));
                    tx.send(11);
                });
                let ih = h.inline();
                *r2.lock().unwrap() = Some(run_inline(ih.host(fut)));
                sender.join().unwrap();
            })
        });
        run.block_on();
        let v = r.lock().unwrap().take();
        v
    });
    assert!(matches!(r, Some(Ok(11))));
}

#[test]
fn inline_mode_rules() {
    let r = Arc::new(Mutex::new(Vec::new()));
    let r2 = Arc::clone(&r);
    let mut run = Run::new(real());
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let ih = h.inline();
            let mut out = Vec::new();
            // a real clock really sleeps
            let t0 = Instant::now();
            run_inline(ih.sleep(20)).unwrap();
            out.push(t0.elapsed() >= Duration::from_millis(20));
            // multi cannot wait while paused
            out.push(matches!(run_inline(ih.await_children(|| false)), Err(Signal::Error(_))));
            // spawn still works: the fiber runs once the world resumes
            let ran = Arc::new(AtomicBool::new(false));
            let ran2 = Arc::clone(&ran);
            ih.spawn("later", move |_| Box::pin(async move { ran2.store(true, Ordering::SeqCst) }));
            out.push(!ran.load(Ordering::SeqCst));
            // abort checks stay in force; an inline sleep wakes early on an abort
            h.abort_run();
            out.push(matches!(run_inline(ih.yield_now()), Err(Signal::Abort)));
            out.push(ih.checkpoint().is_err());
            let t0 = Instant::now();
            out.push(matches!(run_inline(ih.sleep(60_000)), Err(Signal::Abort)));
            out.push(t0.elapsed() < Duration::from_secs(2));
            out.push(matches!(run_inline(ih.blocking(|| 1)), Err(Signal::Abort)));
            r2.lock().unwrap().extend(out);
        })
    });
    within(10, move || run.block_on());
    assert_eq!(*r.lock().unwrap(), vec![true; 8]);
}

// ---- robustness ---------------------------------------------------------------------------------

#[test]
fn run_and_handles_are_send() {
    fn send<T: Send>() {}
    fn send_sync<T: Send + Sync>() {}
    send::<Run>();
    send_sync::<CoopHandle>();
    send_sync::<AbortHandle>();
    send_sync::<VirtualClock>();
    send_sync::<SystemClock>();
}

#[test]
fn a_run_can_move_between_threads() {
    let mut run = Run::new(virt());
    let trace = Trace::default();
    let t = trace.clone();
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            h.sleep(10).await.unwrap();
            t.push("done");
        })
    });
    // created here, driven there
    within(5, move || run.block_on());
    assert_eq!(trace.get(), ["done"]);
}

#[test]
fn dropping_a_run_drops_its_fibers() {
    let root_flag = DropFlag::new();
    let host_flag = DropFlag::new();
    let (tx, fut) = oneshot::<()>(Some(host_flag.guard()));
    let guard = root_flag.guard();
    let mut run = Run::new(real());
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let _g = guard;
            h.spawn("waiter", move |w| Box::pin(async move { w.host(fut).await.unwrap() }));
            h.sleep(3_600_000).await.unwrap();
        })
    });
    assert!(matches!(run.poll(), Step::Sleep(_)));
    drop(run);
    assert!(root_flag.is_set(), "the sleeping root's future was dropped");
    assert!(host_flag.is_set(), "the blocked child's host future was dropped");
    tx.send(()); // harmless now
}

#[test]
fn a_panicking_fiber_is_retired() {
    let trace = Trace::default();
    let t = trace.clone();
    let mut run = Run::new(real());
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            h.spawn("bad", |_| Box::pin(async { panic!("fiber bug") }));
            let tb = t.clone();
            h.spawn("good", move |w| {
                Box::pin(async move {
                    w.yield_now().await.unwrap();
                    tb.push("good");
                })
            });
        })
    });
    let caught = std::panic::catch_unwind(AssertUnwindSafe(|| run.poll()));
    assert!(caught.is_err());
    assert_eq!(run.poll(), Step::Done);
    assert_eq!(trace.get(), ["good"]);
}

#[test]
fn clocks_are_shared_by_run_and_handles() {
    let clock = virt();
    let mut run = Run::new(clock.clone());
    assert!(!run.is_aborted());
    let same = Arc::new(AtomicBool::new(false));
    let s2 = Arc::clone(&same);
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            h.sleep(25).await.unwrap();
            s2.store(h.clock().monotonic_ns() == 25_000_000 && h.id() == 0, Ordering::SeqCst);
        })
    });
    run.block_on();
    assert!(same.load(Ordering::SeqCst));
    assert_eq!(run.clock().monotonic_ns(), 25_000_000);
}
