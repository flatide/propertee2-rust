//! The scheduling shapes of the SLEEP / monitor / `limit` conformance fixtures, replayed with
//! fake fibers that await exactly what Java's `Interpreter` asks of the scheduler — a yield after
//! every executed statement (`execBlock`), SLEEP, the `runThreads` admission chain (each
//! finishing worker admits the next, then signals the parent) and the `runMonitor` loop
//! (sleep-first mid-ticks, then one final tick) — and compared with the real `.expected` files,
//! under the real clock and under a virtual clock (as `all_fixtures_virtual_clock` runs them).

#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::{BoxFuture, Clock, CoopHandle, FiberId, Run, SystemClock, VirtualClock};
use propertee_core::Signal;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

type Out = Arc<Mutex<Vec<String>>>;

#[derive(Clone, Debug, PartialEq)]
enum Res {
    Running,
    Ok(String),
}

impl Res {
    fn status(&self) -> &'static str {
        match self {
            Res::Running => "running",
            Res::Ok(_) => "done",
        }
    }
    fn value(&self) -> String {
        match self {
            Res::Running => "{}".to_string(),
            Res::Ok(v) => v.clone(),
        }
    }
}

type Collection = Vec<(String, Res)>;
type WorkerFn = Arc<dyn Fn(CoopHandle, Out) -> BoxFuture<Result<String, Signal>> + Send + Sync>;
type TickFn = Arc<dyn Fn(CoopHandle, Out, Collection) -> BoxFuture<Result<(), Signal>> + Send + Sync>;

fn print(out: &Out, line: impl Into<String>) {
    out.lock().unwrap().push(line.into());
}

/// The statement-boundary yield `execBlock` performs after every executed statement.
async fn stmt(h: &CoopHandle) -> Result<(), Signal> {
    h.yield_now().await
}

fn worker<F, Fut>(f: F) -> WorkerFn
where
    F: Fn(CoopHandle, Out) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = Result<String, Signal>> + Send + 'static,
{
    Arc::new(move |h, out| Box::pin(f(h, out)))
}

fn tick<F, Fut>(f: F) -> TickFn
where
    F: Fn(CoopHandle, Out, Collection) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = Result<(), Signal>> + Send + 'static,
{
    Arc::new(move |h, out, c| Box::pin(f(h, out, c)))
}

/// Java `runThreads` state.
struct Multi {
    parent: FiberId,
    jobs: Vec<(String, WorkerFn)>,
    collection: Mutex<Collection>,
    out: Out,
    remaining: AtomicUsize,
    parent_pending: AtomicUsize,
    next_to_admit: AtomicUsize,
}

impl Multi {
    fn signal_parent(&self, h: &CoopHandle) {
        if self.parent_pending.fetch_sub(1, Ordering::SeqCst) == 1 {
            h.wake(self.parent);
        }
    }

    /// Java `admitNext`: spawn the next announced worker (on the baton, in spawn order).
    fn admit_next(self: &Arc<Self>, spawner: &CoopHandle) {
        let i = self.next_to_admit.fetch_add(1, Ordering::SeqCst);
        let Some((key, body)) = self.jobs.get(i).cloned() else { return };
        let m = Arc::clone(self);
        spawner.spawn(&key, move |w| {
            Box::pin(async move {
                let r = body(w.clone(), Arc::clone(&m.out)).await;
                if let Ok(v) = r {
                    m.collection.lock().unwrap()[i].1 = Res::Ok(v);
                }
                // finally
                m.remaining.fetch_sub(1, Ordering::SeqCst);
                m.admit_next(&w);
                m.signal_parent(&w);
            })
        });
    }
}

/// Java `runThreads` + `runMonitor`.
async fn run_threads(
    h: &CoopHandle,
    jobs: Vec<(&str, WorkerFn)>,
    limit: usize,
    monitor: Option<(i64, TickFn)>,
    out: &Out,
) -> Result<Collection, Signal> {
    let n = jobs.len();
    let m = Arc::new(Multi {
        parent: h.id(),
        collection: Mutex::new(jobs.iter().map(|(k, _)| (k.to_string(), Res::Running)).collect()),
        jobs: jobs.into_iter().map(|(k, f)| (k.to_string(), f)).collect(),
        out: Arc::clone(out),
        remaining: AtomicUsize::new(n),
        parent_pending: AtomicUsize::new(n + usize::from(monitor.is_some())),
        next_to_admit: AtomicUsize::new(0),
    });
    for _ in 0..limit.min(n) {
        m.admit_next(h);
    }
    if let Some((interval, tick)) = monitor {
        let m2 = Arc::clone(&m);
        h.spawn("monitor", move |mh| {
            Box::pin(async move {
                let capture = |m: &Multi| m.collection.lock().unwrap().clone();
                let r: Result<(), Signal> = async {
                    let mut aborted = false;
                    while m2.remaining.load(Ordering::SeqCst) > 0 {
                        mh.sleep(interval).await?;
                        if m2.remaining.load(Ordering::SeqCst) == 0 {
                            break;
                        }
                        if !aborted {
                            match tick(mh.clone(), Arc::clone(&m2.out), capture(&m2)).await {
                                Err(Signal::Error(_)) => aborted = true,
                                Err(other) => return Err(other),
                                Ok(()) => {}
                            }
                        }
                    }
                    mh.checkpoint()?;
                    let _ = tick(mh.clone(), Arc::clone(&m2.out), capture(&m2)).await;
                    Ok(())
                }
                .await;
                let _ = r;
                m2.signal_parent(&mh);
            })
        });
    }
    let mm = Arc::clone(&m);
    h.await_children(move || mm.parent_pending.load(Ordering::SeqCst) == 0).await?;
    let c = m.collection.lock().unwrap().clone();
    Ok(c)
}

fn expected(name: &str) -> Vec<String> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join(format!("{name}.expected"));
    let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    text.lines().map(str::to_string).collect()
}

type Program = fn(CoopHandle, Out) -> BoxFuture<Result<(), Signal>>;

fn run_program(clock: Arc<dyn Clock>, program: Program) -> Vec<String> {
    let out: Out = Arc::new(Mutex::new(Vec::new()));
    let o = Arc::clone(&out);
    let mut run = Run::new(clock);
    run.spawn_root("main", move |h| {
        Box::pin(async move {
            program(h, o).await.expect("program ran");
        })
    });
    run.block_on();
    let lines = out.lock().unwrap().clone();
    lines
}

fn check(name: &str, program: Program) {
    let want = expected(name);
    for round in 0..10 {
        assert_eq!(
            run_program(Arc::new(VirtualClock::new(1_760_000_000_000, 540)), program),
            want,
            "{name} (virtual, round {round})"
        );
    }
    assert_eq!(run_program(Arc::new(SystemClock), program), want, "{name} (real clock)");
}

// ---- 19_thread_sleep ----------------------------------------------------------------------------

fn thread_sleep(h: CoopHandle, out: Out) -> BoxFuture<Result<(), Signal>> {
    Box::pin(async move {
        let sleeper = worker(|h, out| async move {
            print(&out, "sleeper: before sleep");
            stmt(&h).await?;
            h.sleep(100).await?;
            stmt(&h).await?;
            print(&out, "sleeper: after sleep");
            stmt(&h).await?;
            Ok("slept".to_string()) // return: no statement yield
        });
        let runner = worker(|h, out| async move {
            for step in 1..=3 {
                print(&out, format!("runner: step {step}"));
                stmt(&h).await?;
            }
            Ok("ran".to_string())
        });
        stmt(&h).await?; // setup: thread r1
        stmt(&h).await?; // setup: thread r2
        let result = run_threads(&h, vec![("r1", sleeper), ("r2", runner)], usize::MAX, None, &out).await?;
        stmt(&h).await?;
        print(&out, format!("r1={}", result[0].1.value()));
        stmt(&h).await?;
        print(&out, format!("r2={}", result[1].1.value()));
        stmt(&h).await
    })
}

#[test]
fn f019_thread_sleep() {
    check("19_thread_sleep", thread_sleep);
}

// ---- 20_thread_monitor ----------------------------------------------------------------------------

fn thread_monitor(h: CoopHandle, out: Out) -> BoxFuture<Result<(), Signal>> {
    Box::pin(async move {
        let counter = worker(|h, _out| async move {
            let mut i = 0;
            stmt(&h).await?; // i = 0
            while i < 10 {
                h.checkpoint()?; // loop iteration
                i += 1;
                stmt(&h).await?; // i = i + 1
            }
            stmt(&h).await?; // the loop statement
            Ok(i.to_string())
        });
        let monitor = tick(|h, out, _c| async move {
            print(&out, "tick");
            stmt(&h).await
        });
        stmt(&h).await?;
        let result = run_threads(&h, vec![("r", counter)], usize::MAX, Some((20, monitor)), &out).await?;
        stmt(&h).await?;
        print(&out, format!("r={}", result[0].1.value()));
        stmt(&h).await
    })
}

#[test]
fn f020_thread_monitor() {
    check("20_thread_monitor", thread_monitor);
}

// ---- 56_monitor_reads_result --------------------------------------------------------------------

fn monitor_reads_result(h: CoopHandle, out: Out) -> BoxFuture<Result<(), Signal>> {
    Box::pin(async move {
        let fast = worker(|_h, _out| async move { Ok("done!".to_string()) });
        let slow = worker(|h, _out| async move {
            h.sleep(250).await?;
            stmt(&h).await?;
            Ok("finished".to_string())
        });
        let monitor = tick(|h, out, c| async move {
            print(&out, c[1].1.status());
            stmt(&h).await
        });
        stmt(&h).await?;
        stmt(&h).await?;
        let r = run_threads(&h, vec![("a", fast), ("b", slow)], usize::MAX, Some((100, monitor)), &out).await?;
        stmt(&h).await?;
        for line in [r[0].1.status().to_string(), r[0].1.value(), r[1].1.status().to_string(), r[1].1.value()] {
            print(&out, line);
            stmt(&h).await?;
        }
        Ok(())
    })
}

#[test]
fn f056_monitor_reads_result() {
    check("56_monitor_reads_result", monitor_reads_result);
}

// ---- 118_monitor_captures_snapshot --------------------------------------------------------------

fn monitor_captures_snapshot(h: CoopHandle, out: Out) -> BoxFuture<Result<(), Signal>> {
    Box::pin(async move {
        let slow = worker(|h, _out| async move {
            h.sleep(100).await?;
            stmt(&h).await?;
            Ok("x".to_string())
        });
        let monitor = tick(|h, out, c| async move {
            let before = c[0].1.status();
            stmt(&h).await?;
            h.sleep(120).await?;
            stmt(&h).await?;
            print(&out, format!("{before} -> {}", c[0].1.status())); // the capture, not a live view
            stmt(&h).await
        });
        stmt(&h).await?;
        run_threads(&h, vec![("s", slow)], usize::MAX, Some((30, monitor)), &out).await?;
        stmt(&h).await
    })
}

#[test]
fn f118_monitor_captures_snapshot() {
    check("118_monitor_captures_snapshot", monitor_captures_snapshot);
}

// ---- 126_multi_limit_cap ------------------------------------------------------------------------

fn job(n: i64, ms: i64) -> WorkerFn {
    worker(move |h, out| async move {
        print(&out, format!("start {n}"));
        stmt(&h).await?;
        h.sleep(ms).await?;
        stmt(&h).await?;
        print(&out, format!("end {n}"));
        stmt(&h).await?;
        Ok(n.to_string())
    })
}

fn multi_limit_cap(h: CoopHandle, out: Out) -> BoxFuture<Result<(), Signal>> {
    Box::pin(async move {
        for _ in 0..4 {
            stmt(&h).await?;
        }
        let r = run_threads(
            &h,
            vec![("a", job(1, 500)), ("b", job(2, 200)), ("c", job(3, 200)), ("d", job(4, 200))],
            2,
            None,
            &out,
        )
        .await?;
        stmt(&h).await?;
        print(&out, r.iter().map(|(_, v)| v.value()).collect::<Vec<_>>().join(" "));
        stmt(&h).await?;
        stmt(&h).await?; // k = 10
        stmt(&h).await?;
        stmt(&h).await?;
        let r2 = run_threads(&h, vec![("x", job(5, 100)), ("y", job(6, 200))], 10, None, &out).await?;
        stmt(&h).await?;
        print(&out, r2.iter().map(|(_, v)| v.value()).collect::<Vec<_>>().join(" "));
        stmt(&h).await
    })
}

#[test]
fn f126_multi_limit_cap() {
    check("126_multi_limit_cap", multi_limit_cap);
}

// ---- 127_multi_limit_one ------------------------------------------------------------------------

fn multi_limit_one(h: CoopHandle, out: Out) -> BoxFuture<Result<(), Signal>> {
    Box::pin(async move {
        let mut jobs = Vec::new();
        for n in 1..=4i64 {
            h.checkpoint()?; // setup loop iteration
            stmt(&h).await?; // thread $("t" + n): tick(n)
            jobs.push(worker(move |h, out| async move {
                print(&out, format!("run {n}"));
                stmt(&h).await?;
                h.sleep(50).await?;
                stmt(&h).await?;
                Ok((n * 10).to_string())
            }));
        }
        stmt(&h).await?; // the setup loop statement
        let keyed: Vec<(&str, WorkerFn)> = ["t1", "t2", "t3", "t4"].into_iter().zip(jobs).collect();
        let r = run_threads(&h, keyed, 1, None, &out).await?;
        stmt(&h).await?;
        for (key, v) in &r {
            h.checkpoint()?;
            print(&out, format!("{key} = {}", v.value()));
            stmt(&h).await?;
        }
        stmt(&h).await
    })
}

#[test]
fn f127_multi_limit_one() {
    check("127_multi_limit_one", multi_limit_one);
}
