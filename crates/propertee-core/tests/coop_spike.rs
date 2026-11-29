//! The Java runtime spike (docs/spike-findings.md, `spike/run.sh` checks 1–5) re-run against
//! `coop::Run`: deterministic round-robin, suspension anywhere in a nested call chain,
//! `blocking` without statement replay, a hand-rolled multi with result collection and monitor,
//! and blocking failure safety.

#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::{BoxFuture, Clock, CoopHandle, Run, SystemClock, VirtualClock};
use propertee_core::Signal;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Task = Box<dyn FnOnce(CoopHandle) -> BoxFuture<()> + Send>;

fn real() -> Arc<dyn Clock> {
    Arc::new(SystemClock)
}

/// Spawn `tasks` as workers of the root, wait for them (the PD mini-multi), then run `after`.
fn multi(run: &mut Run, tasks: Vec<Task>) {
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
            h.await_children(move || rem.load(Ordering::SeqCst) == 0).await.unwrap();
        })
    });
    run.block_on();
}

/// Check 1: three fibers that yield after every step interleave as ABCABC…, 30 runs out of 30.
#[test]
fn step1_round_robin_is_deterministic() {
    for _ in 0..30 {
        let order = Arc::new(Mutex::new(String::new()));
        let tasks: Vec<Task> = ["A", "B", "C"]
            .into_iter()
            .map(|key| {
                let order = Arc::clone(&order);
                Box::new(move |h: CoopHandle| -> BoxFuture<()> {
                    Box::pin(async move {
                        for _ in 0..10 {
                            order.lock().unwrap().push_str(key);
                            h.yield_now().await.unwrap();
                        }
                    })
                }) as Task
            })
            .collect();
        let mut run = Run::new(real());
        multi(&mut run, tasks);
        assert_eq!(*order.lock().unwrap(), "ABC".repeat(10));
    }
}

/// The suspension point sits two frames deep: f() -> g() -> SLEEP(100).
async fn g(h: &CoopHandle) -> Result<i64, Signal> {
    h.sleep(100).await?;
    Ok(1)
}

async fn f(h: &CoopHandle) -> Result<i64, Signal> {
    g(h).await
}

/// Check 2: `x = f()`, `a + f()` and `return f()` suspend cooperatively mid-statement — four
/// workers' sleeps overlap (~1x, not 4x).
#[test]
fn step2_suspension_anywhere_in_the_call_stack_overlaps() {
    for form in ["x = f()", "a + f()", "return f()"] {
        let total = Arc::new(Mutex::new(0i64));
        let tasks: Vec<Task> = (0..4)
            .map(|_| {
                let total = Arc::clone(&total);
                Box::new(move |h: CoopHandle| -> BoxFuture<()> {
                    Box::pin(async move {
                        let v = match form {
                            "x = f()" => {
                                let x = f(&h).await.unwrap();
                                x
                            }
                            "a + f()" => {
                                let a = 41;
                                a + f(&h).await.unwrap()
                            }
                            _ => {
                                async fn ret(h: &CoopHandle) -> Result<i64, Signal> {
                                    return f(h).await;
                                }
                                ret(&h).await.unwrap()
                            }
                        };
                        *total.lock().unwrap() += v;
                    })
                }) as Task
            })
            .collect();
        let t0 = Instant::now();
        let mut run = Run::new(real());
        multi(&mut run, tasks);
        let ms = t0.elapsed().as_millis();
        assert!((100..250).contains(&ms), "{form}: expected ~100ms of overlapped sleeps, got {ms}ms");
        let expected = if form == "a + f()" { 4 * 42 } else { 4 };
        assert_eq!(*total.lock().unwrap(), expected, "{form}");
    }
}

/// Check 3: `x = SIDE_EFFECT(+10) + BLOCKING(→5)` — the side effect before the blocking call
/// runs once and the value comes back in place (no statement replay), 30 runs out of 30.
#[test]
fn step3_blocking_has_no_statement_replay() {
    for _ in 0..30 {
        let side_effects = Arc::new(AtomicUsize::new(0));
        let x = Arc::new(Mutex::new(0.0f64));
        let (s, xo) = (Arc::clone(&side_effects), Arc::clone(&x));
        let mut run = Run::new(real());
        run.spawn_root("root", move |h| {
            Box::pin(async move {
                let side = {
                    s.fetch_add(1, Ordering::SeqCst);
                    10.0
                };
                let blocked = h
                    .blocking(|| {
                        std::thread::sleep(Duration::from_millis(2));
                        5.0
                    })
                    .await
                    .unwrap();
                *xo.lock().unwrap() = side + blocked;
            })
        });
        run.block_on();
        assert_eq!(side_effects.load(Ordering::SeqCst), 1);
        assert_eq!(*x.lock().unwrap(), 15.0);
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Status {
    Running,
    Done(String),
    Error(String),
}

/// Check 4: a hand-rolled `multi` — per-worker fibers, a WAITING parent, a result collection in
/// spawn order updated in place, a monitor fiber sleeping `interval` and reading it live (the
/// Java `runMonitor` loop: mid-ticks while workers run, then one final tick), and the parent
/// resuming only after the monitor's final tick.
fn mini_multi(clock: Arc<dyn Clock>, scale: i64) -> (Vec<usize>, Vec<String>, Vec<(String, Status)>) {
    let jobs: [(&str, i64); 4] = [("a", 10), ("b", 40), ("c", 70), ("d", 100)];
    let interval = 30 * scale;
    let collection: Arc<Mutex<Vec<(String, Status)>>> =
        Arc::new(Mutex::new(jobs.iter().map(|(k, _)| (k.to_string(), Status::Running)).collect()));
    let ticks = Arc::new(Mutex::new(Vec::new()));
    let trace = Arc::new(Mutex::new(Vec::new()));
    let (c, t, tr) = (Arc::clone(&collection), Arc::clone(&ticks), Arc::clone(&trace));
    let mut run = Run::new(clock);
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let parent = h.id();
            let remaining = Arc::new(AtomicUsize::new(jobs.len())); // workers only
            let parent_pending = Arc::new(AtomicUsize::new(jobs.len() + 1)); // + monitor
            let signal_parent = {
                let pending = Arc::clone(&parent_pending);
                move |w: &CoopHandle| {
                    if pending.fetch_sub(1, Ordering::SeqCst) == 1 {
                        w.wake(parent);
                    }
                }
            };
            for (i, (key, ms)) in jobs.into_iter().enumerate() {
                let (c, remaining, signal_parent) = (Arc::clone(&c), Arc::clone(&remaining), signal_parent.clone());
                h.spawn(key, move |w| {
                    Box::pin(async move {
                        w.sleep(ms * scale).await.unwrap();
                        c.lock().unwrap()[i].1 = Status::Done(key.to_uppercase());
                        remaining.fetch_sub(1, Ordering::SeqCst);
                        signal_parent(&w);
                    })
                });
            }
            let (c2, t2, tr2, rem) = (Arc::clone(&c), Arc::clone(&t), Arc::clone(&tr), Arc::clone(&remaining));
            h.spawn("monitor", move |m| {
                Box::pin(async move {
                    let tick = |final_tick: bool| {
                        let settled = c2.lock().unwrap().iter().filter(|(_, s)| *s != Status::Running).count();
                        t2.lock().unwrap().push(settled);
                        tr2.lock().unwrap().push(if final_tick { "final tick" } else { "tick" }.to_string());
                    };
                    while rem.load(Ordering::SeqCst) > 0 {
                        m.sleep(interval).await.unwrap();
                        if rem.load(Ordering::SeqCst) == 0 {
                            break;
                        }
                        tick(false);
                    }
                    m.checkpoint().unwrap();
                    tick(true);
                    signal_parent(&m);
                })
            });
            let pending = Arc::clone(&parent_pending);
            h.await_children(move || pending.load(Ordering::SeqCst) == 0).await.unwrap();
            tr.lock().unwrap().push("post-multi".to_string());
        })
    });
    run.block_on();
    let ticks = ticks.lock().unwrap().clone();
    let trace = trace.lock().unwrap().clone();
    let collection = collection.lock().unwrap().clone();
    (ticks, trace, collection)
}

#[test]
fn step4_multi_results_and_live_monitor() {
    let expected_collection: Vec<(String, Status)> =
        ["a", "b", "c", "d"].iter().map(|k| (k.to_string(), Status::Done(k.to_uppercase()))).collect();
    // virtual time: exact and instant
    for _ in 0..10 {
        let (ticks, trace, collection) = mini_multi(Arc::new(VirtualClock::new(0, 0)), 1);
        assert_eq!(ticks, vec![1, 2, 3, 4], "settled per tick: running→done observed live, then the final tick");
        assert_eq!(trace.last().map(String::as_str), Some("post-multi"));
        assert_eq!(trace[trace.len() - 2], "final tick", "the monitor's final tick precedes post-multi output");
        assert_eq!(collection, expected_collection, "spawn order = result order");
    }
    // real time, with wide margins
    let (ticks, trace, collection) = mini_multi(real(), 4);
    assert_eq!(ticks, vec![1, 2, 3, 4]);
    assert_eq!(trace.last().map(String::as_str), Some("post-multi"));
    assert_eq!(collection, expected_collection);
}

/// Check 5: a worker whose blocking work fails gets the failure back on the baton — recorded as
/// `{status: error}` — and the run neither deadlocks nor disturbs its siblings.
#[test]
fn step5_blocking_failure_reacquires_the_baton() {
    let results: Arc<Mutex<Vec<Status>>> = Arc::new(Mutex::new(vec![Status::Running, Status::Running]));
    let tasks: Vec<Task> = vec![
        {
            let results = Arc::clone(&results);
            Box::new(move |h: CoopHandle| -> BoxFuture<()> {
                Box::pin(async move {
                    let r = h.blocking(|| -> Result<String, String> { Err("io failed".to_string()) }).await.unwrap();
                    results.lock().unwrap()[0] = match r {
                        Ok(v) => Status::Done(v),
                        Err(e) => Status::Error(e),
                    };
                })
            })
        },
        {
            let results = Arc::clone(&results);
            Box::new(move |h: CoopHandle| -> BoxFuture<()> {
                Box::pin(async move {
                    h.yield_now().await.unwrap();
                    results.lock().unwrap()[1] = Status::Done("fine".to_string());
                })
            })
        },
    ];
    let mut run = Run::new(real());
    multi(&mut run, tasks);
    assert_eq!(
        *results.lock().unwrap(),
        vec![Status::Error("io failed".to_string()), Status::Done("fine".to_string())]
    );
}
