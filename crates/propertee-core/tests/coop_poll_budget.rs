//! `Run::set_poll_budget` / `CoopHandle::tick`: a poll returns to the host after a bounded
//! number of steps (the wasm playground stays responsive and can deliver an abort during a long
//! computation), and slicing never changes the order in which fibers run.

use propertee_core::coop::{BoxFuture, Clock, CoopHandle, Run, Step, VirtualClock};
use propertee_core::Signal;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

type Trace = Arc<Mutex<Vec<String>>>;

fn virtual_clock() -> Arc<dyn Clock> {
    Arc::new(VirtualClock::new(0, 0))
}

/// Poll `run` until it is done; virtual sleeps advance by themselves. Returns the number of
/// polls that stopped for the budget.
fn drive(run: &mut Run) -> usize {
    let mut slices = 0;
    for _ in 0..1_000_000 {
        match run.poll() {
            Step::Done => return slices,
            Step::Sleep(0) => slices += 1,
            Step::Sleep(_) | Step::WaitHost => panic!("a virtual run never waits"),
        }
    }
    panic!("the run did not finish");
}

/// A root that spawns `workers` fibers. Each records `<name><i>` and yields (statement
/// boundary) or ticks (loop iteration), with a virtual SLEEP every few steps, and the root
/// waits for all of them.
fn scenario(run: &mut Run, trace: &Trace, workers: usize, steps: usize) {
    let trace = Arc::clone(trace);
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let parent = h.id();
            let remaining = Arc::new(AtomicUsize::new(workers));
            for w in 0..workers {
                let trace = Arc::clone(&trace);
                let remaining = Arc::clone(&remaining);
                h.spawn("w", move |c: CoopHandle| -> BoxFuture<()> {
                    Box::pin(async move {
                        for i in 0..steps {
                            trace.lock().unwrap().push(format!("{w}:{i}"));
                            if i % 3 == 0 {
                                c.tick().await.unwrap();
                            } else {
                                c.yield_now().await.unwrap();
                            }
                            if i % (5 + w) == 4 {
                                c.sleep(1 + w as i64).await.unwrap();
                            }
                        }
                        if remaining.fetch_sub(1, Ordering::SeqCst) == 1 {
                            c.wake(parent);
                        }
                    })
                });
            }
            let rem = Arc::clone(&remaining);
            h.await_children(move || rem.load(Ordering::SeqCst) == 0).await.unwrap();
            for i in 0..steps {
                trace.lock().unwrap().push(format!("root:{i}"));
                h.yield_now().await.unwrap();
            }
        })
    });
}

fn traced(budget: u32, workers: usize, steps: usize) -> (Vec<String>, usize) {
    let trace: Trace = Arc::default();
    let mut run = Run::new(virtual_clock());
    run.set_poll_budget(budget);
    scenario(&mut run, &trace, workers, steps);
    let slices = drive(&mut run);
    let out = trace.lock().unwrap().clone();
    (out, slices)
}

#[test]
fn slicing_never_changes_the_order_of_execution() {
    let (reference, none) = traced(0, 4, 60);
    assert_eq!(none, 0, "no budget: a poll runs until the run is idle");
    for budget in [1, 2, 3, 7, 50, 1000] {
        let (sliced, slices) = traced(budget, 4, 60);
        assert_eq!(sliced, reference, "budget {budget}");
        if budget <= 50 {
            assert!(slices > 0, "budget {budget} must return to the host");
        }
    }
}

#[test]
fn a_lone_fiber_returns_to_the_host_every_budget_steps() {
    let count = Arc::new(AtomicUsize::new(0));
    let mut run = Run::new(virtual_clock());
    run.set_poll_budget(100);
    let c = Arc::clone(&count);
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            for _ in 0..10_000 {
                c.fetch_add(1, Ordering::SeqCst);
                h.tick().await.unwrap();
            }
        })
    });
    let mut polls = 0;
    loop {
        let before = count.load(Ordering::SeqCst);
        let step = run.poll();
        polls += 1;
        if step == Step::Done {
            break;
        }
        assert_eq!(step, Step::Sleep(0));
        assert_eq!(count.load(Ordering::SeqCst) - before, 100, "one poll = one budget");
    }
    assert_eq!(polls, 101);
}

#[test]
fn an_abort_between_slices_stops_a_busy_loop() {
    let iterations = Arc::new(AtomicUsize::new(0));
    let outcome: Arc<Mutex<Option<Result<(), Signal>>>> = Arc::default();
    let mut run = Run::new(virtual_clock());
    run.set_poll_budget(10);
    let (it, out) = (Arc::clone(&iterations), Arc::clone(&outcome));
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let r = async {
                loop {
                    it.fetch_add(1, Ordering::SeqCst);
                    h.tick().await?;
                }
            }
            .await;
            *out.lock().unwrap() = Some(r);
        })
    });
    assert_eq!(run.poll(), Step::Sleep(0));
    assert_eq!(iterations.load(Ordering::SeqCst), 10);
    run.abort_handle().abort();
    assert_eq!(run.poll(), Step::Done);
    assert_eq!(iterations.load(Ordering::SeqCst), 10, "the paused tick sees the abort first");
    assert!(matches!(*outcome.lock().unwrap(), Some(Err(Signal::Abort))));
}

#[test]
fn without_a_budget_tick_is_a_checkpoint() {
    let mut run = Run::new(virtual_clock());
    let done = Arc::new(AtomicUsize::new(0));
    let d = Arc::clone(&done);
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            for _ in 0..100_000 {
                h.tick().await.unwrap();
            }
            d.store(1, Ordering::SeqCst);
        })
    });
    assert_eq!(run.poll(), Step::Done);
    assert_eq!(done.load(Ordering::SeqCst), 1);
}

#[test]
fn inline_handles_never_pause_for_the_budget() {
    let mut run = Run::new(virtual_clock());
    run.set_poll_budget(1);
    let n = Arc::new(AtomicUsize::new(0));
    let m = Arc::clone(&n);
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let inline = h.inline();
            propertee_core::coop::run_inline(async {
                for _ in 0..1000 {
                    inline.tick().await.unwrap();
                    inline.yield_now().await.unwrap();
                    m.fetch_add(1, Ordering::SeqCst);
                }
            });
        })
    });
    assert_eq!(run.poll(), Step::Done);
    assert_eq!(n.load(Ordering::SeqCst), 1000);
}

/// An abort that arrives between two polls while a budget pause keeps the baton at a statement
/// boundary (`yield_now`) ends the fiber right there: no further statement starts, whichever
/// step the budget ran out on (Java checks abort at every statement boundary).
#[test]
fn an_abort_between_slices_starts_no_further_statement() {
    for budget in 1..=16u32 {
        for stop_after in 1..=3usize {
            let started = Arc::new(AtomicUsize::new(0));
            let outcome: Arc<Mutex<Option<Result<(), Signal>>>> = Arc::default();
            let mut run = Run::new(virtual_clock());
            run.set_poll_budget(budget);
            let (st, out) = (Arc::clone(&started), Arc::clone(&outcome));
            run.spawn_root("root", move |h| {
                Box::pin(async move {
                    let r = async {
                        for i in 0..1000 {
                            st.fetch_add(1, Ordering::SeqCst); // a statement runs
                            if i % 4 == 3 {
                                h.tick().await?; // a loop iteration
                            }
                            h.yield_now().await?; // the statement boundary
                        }
                        Ok(())
                    }
                    .await;
                    *out.lock().unwrap() = Some(r);
                })
            });
            for _ in 0..stop_after {
                assert_eq!(run.poll(), Step::Sleep(0), "budget {budget}");
            }
            let at_abort = started.load(Ordering::SeqCst);
            run.abort_handle().abort();
            assert_eq!(run.poll(), Step::Done, "budget {budget}");
            assert_eq!(started.load(Ordering::SeqCst), at_abort, "budget {budget}, abort after {stop_after} slices: a statement started after the abort");
            assert!(matches!(*outcome.lock().unwrap(), Some(Err(Signal::Abort))), "budget {budget}");
        }
    }
}
