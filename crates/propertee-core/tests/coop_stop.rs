//! Stopping one fiber (spec v0.39.0, Java `Scheduler.requestStop` / `onStop` / `pollStop`):
//! `CoopHandle::request_stop` and `CoopHandle::stop_arm` driven directly with small fake fibers.
//! The ids are the spawn order: the root is 0, its first child 1, the second 2.

#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::{BoxFuture, Clock, CoopHandle, Run, SystemClock, VirtualClock};
use propertee_core::StopKind;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

type Task = Box<dyn FnOnce(CoopHandle) -> BoxFuture<()> + Send>;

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

/// Run `tasks` as children of the root, which waits for all of them, to the end (within 20 s).
fn run(clock: Arc<dyn Clock>, tasks: Vec<Task>) {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut run = Run::new(clock);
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
                let left = Arc::clone(&remaining);
                h.await_children(move || left.load(Ordering::SeqCst) == 0).await.expect("the children end");
            })
        });
        run.block_on();
        let _ = tx.send(());
    });
    rx.recv_timeout(Duration::from_secs(20)).expect("the run ends");
}

fn ms(clock: &VirtualClock) -> u64 {
    clock.monotonic_ns() / 1_000_000
}

/// A sleeping fiber is woken at once and raises the stop: no time passes.
#[test]
fn a_sleeping_fiber_is_woken_at_once() {
    let clock = Arc::new(VirtualClock::new(0, 0));
    let trace = Trace::default();
    let (t1, t2, c1) = (trace.clone(), trace.clone(), Arc::clone(&clock));
    run(
        clock.clone(),
        vec![
            task(move |h| async move {
                let r = h.sleep(10_000).await;
                t1.push(format!("1: {r:?} at {}", ms(&c1)));
            }),
            task(move |h| async move {
                h.sleep(5).await.unwrap();
                t2.push(format!("2: asked {}", h.request_stop(1, StopKind::Stop)));
            }),
        ],
    );
    assert_eq!(trace.get(), ["2: asked true", "1: Err(ThreadStop(Stop)) at 5"]);
}

/// A stop is raised once; a second one changes nothing; a kill after it is raised again; a kill
/// after the kill changes nothing.
#[test]
fn a_stop_is_raised_once_and_a_kill_after_it_again() {
    let clock = Arc::new(VirtualClock::new(0, 0));
    let trace = Trace::default();
    let (t1, t2, c1) = (trace.clone(), trace.clone(), Arc::clone(&clock));
    run(
        clock.clone(),
        vec![
            task(move |h| async move {
                for _ in 0..3 {
                    let r = h.sleep(100).await;
                    t1.push(format!("1: {r:?} at {}", ms(&c1)));
                }
            }),
            task(move |h| async move {
                h.sleep(10).await.unwrap();
                t2.push(format!("2: stop {}", h.request_stop(1, StopKind::Stop)));
                h.sleep(20).await.unwrap();
                t2.push(format!("2: stop again {}", h.request_stop(1, StopKind::Stop)));
                h.sleep(20).await.unwrap();
                t2.push(format!("2: kill {}", h.request_stop(1, StopKind::Kill)));
                h.sleep(10).await.unwrap();
                t2.push(format!("2: kill again {}", h.request_stop(1, StopKind::Kill)));
            }),
        ],
    );
    assert_eq!(
        trace.get(),
        [
            "2: stop true",
            "1: Err(ThreadStop(Stop)) at 10",
            "2: stop again false",
            "2: kill true",
            "1: Err(ThreadStop(Kill)) at 50",
            "2: kill again false",
            "1: Ok(()) at 150",
        ]
    );
}

/// A fiber that has ended cannot be stopped.
#[test]
fn a_fiber_that_has_ended_is_not_stopped() {
    let trace = Trace::default();
    let t2 = trace.clone();
    run(
        Arc::new(VirtualClock::new(0, 0)),
        vec![
            task(|_| async {}),
            task(move |h| async move {
                h.sleep(5).await.unwrap();
                t2.push(format!("asked {}", h.request_stop(1, StopKind::Stop)));
            }),
        ],
    );
    assert_eq!(trace.get(), ["asked false"]);
}

/// A stop asked for while the fiber waits for the baton after a yield is raised when it gets the
/// baton back, before it goes on (Java `yield_` polls the stop after re-acquiring).
#[test]
fn a_stop_asked_for_while_a_fiber_waits_for_the_baton_is_raised_before_it_goes_on() {
    let trace = Trace::default();
    let (t1, t2) = (trace.clone(), trace.clone());
    run(
        Arc::new(VirtualClock::new(0, 0)),
        vec![
            task(move |h| async move {
                for step in ["a", "b"] {
                    t1.push(format!("1: {step}"));
                    if let Err(e) = h.yield_now().await {
                        t1.push(format!("1: {e:?}"));
                        return;
                    }
                }
            }),
            task(move |h| async move {
                t2.push(format!("2: asked {}", h.request_stop(1, StopKind::Stop)));
            }),
        ],
    );
    assert_eq!(trace.get(), ["1: a", "2: asked true", "1: ThreadStop(Stop)"]);
}

/// A fiber waiting off the baton is not resumed early: what its call armed runs (on a thread of
/// its own), the call returns, and the stop is raised then — what the call returned is dropped.
#[test]
fn a_fiber_waiting_off_the_baton_raises_the_stop_when_its_work_returns() {
    let trace = Trace::default();
    let interrupted = Arc::new(AtomicBool::new(false));
    let (t1, t2, flag) = (trace.clone(), trace.clone(), Arc::clone(&interrupted));
    let t0 = Instant::now();
    run(
        Arc::new(SystemClock),
        vec![
            task(move |h| async move {
                let arm = h.stop_arm();
                let r = h
                    .blocking(move || {
                        let seen = Arc::clone(&flag);
                        let _disarm = arm.arm(move || seen.store(true, Ordering::SeqCst));
                        let start = Instant::now();
                        while !flag.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(5) {
                            thread::sleep(Duration::from_millis(2));
                        }
                        "the work's value"
                    })
                    .await;
                t1.push(format!("1: {r:?}"));
            }),
            task(move |h| async move {
                h.sleep(50).await.unwrap();
                t2.push(format!("2: asked {}", h.request_stop(1, StopKind::Kill)));
            }),
        ],
    );
    assert_eq!(trace.get(), ["2: asked true", "1: Err(ThreadStop(Kill))"]);
    assert!(interrupted.load(Ordering::SeqCst), "the armed interrupt ran");
    assert!(t0.elapsed() < Duration::from_secs(4), "the interrupt ended the wait");
}

/// An interrupt armed after the stop was asked for runs at once, where it is armed.
#[test]
fn an_interrupt_armed_after_the_stop_runs_at_once() {
    let trace = Trace::default();
    let (t1, t2) = (trace.clone(), trace.clone());
    run(
        Arc::new(SystemClock),
        vec![
            task(move |h| async move {
                let arm = h.stop_arm();
                let r = h
                    .blocking(move || {
                        thread::sleep(Duration::from_millis(200)); // the stop is asked for meanwhile
                        let ran = Arc::new(AtomicBool::new(false));
                        let seen = Arc::clone(&ran);
                        let disarm = arm.arm(move || seen.store(true, Ordering::SeqCst));
                        let at_once = ran.load(Ordering::SeqCst);
                        drop(disarm);
                        at_once
                    })
                    .await;
                t1.push(format!("1: {r:?}"));
            }),
            task(move |h| async move {
                h.sleep(20).await.unwrap();
                t2.push(format!("2: asked {}", h.request_stop(1, StopKind::Stop)));
            }),
        ],
    );
    // the work saw its interrupt run during `arm`; its value (true) is dropped for the stop
    assert_eq!(trace.get(), ["2: asked true", "1: Err(ThreadStop(Stop))"]);
}

/// Without a stop asked for, an armed interrupt never runs, and the work's value comes back.
#[test]
fn an_interrupt_without_a_stop_never_runs() {
    let trace = Trace::default();
    let t1 = trace.clone();
    run(
        Arc::new(SystemClock),
        vec![task(move |h| async move {
            let arm = h.stop_arm();
            let r = h
                .blocking(move || {
                    let ran = Arc::new(AtomicBool::new(false));
                    let seen = Arc::clone(&ran);
                    drop(arm.arm(move || seen.store(true, Ordering::SeqCst)));
                    ran.load(Ordering::SeqCst)
                })
                .await;
            t1.push(format!("1: {r:?}"));
        })],
    );
    assert_eq!(trace.get(), ["1: Ok(false)"]);
}
