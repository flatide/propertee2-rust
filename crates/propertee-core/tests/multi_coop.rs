//! Java `coop/CoopRuntimeTest` and the runtime spike's checks (docs/spike-findings.md) at the
//! interpreter level: `multi` workers are fibers on the single baton — deterministic round-robin,
//! overlapping waits (SLEEP, blocking externals, suspension in the middle of an expression),
//! aborts that unwind sleeping/busy/waiting fibers, the poll budget, and per-fiber call depth.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::{Step, VirtualClock};
use propertee_core::interp::Sink;
use propertee_core::value::{Obj, Value};
use propertee_core::{Engine, EngineError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn run(engine: &Engine, src: &str) -> String {
    engine.run(src, &Obj::new()).expect("run")
}

fn sink(buf: &Arc<Mutex<String>>) -> Sink {
    let b = Arc::clone(buf);
    Box::new(move |s: &str| {
        let mut g = b.lock().unwrap();
        g.push_str(s);
        g.push('\n');
    })
}

/// Abort `handle` from another thread after `ms`.
fn abort_after(handle: propertee_core::coop::AbortHandle, ms: u64) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        handle.abort();
    })
}

/// Java `deterministicRoundRobin` (20 repeats): workers hand the baton over at every statement,
/// in id order.
#[test]
fn deterministic_round_robin() {
    let src = "function w(key) do\n    loop i in [1..3] do\n        PRINT(key)\n    end\n    return key\nend\nmulti r do\n    thread a: w(\"A\")\n    thread b: w(\"B\")\n    thread c: w(\"C\")\nend\n";
    for _ in 0..20 {
        assert_eq!(run(&Engine::new(), src), "A\nB\nC\nA\nB\nC\nA\nB\nC\n");
    }
}

/// Java `independentSleepsOverlap`: four workers each sleeping 200 ms finish together.
#[test]
fn independent_sleeps_overlap() {
    let started = Instant::now();
    let out = run(
        &Engine::new(),
        "function w(n) do\n    SLEEP(200)\n    return n\nend\nmulti r do\n    loop i in [1..4] do\n        thread : w(i)\n    end\nend\nPRINT(r.\"#1\".value, r.\"#4\".value)\n",
    );
    let ms = started.elapsed().as_millis();
    assert_eq!(out, "1 4\n");
    assert!(ms < 350, "4 sleeps of 200 ms should overlap (~200 ms), took {ms} ms");
}

/// Spike check 2: `x = f()`, `a + f()`, `return f()` and a list of calls suspend in the middle of
/// the statement (no replay): four workers whose SLEEP sits inside such expressions overlap, and
/// every value is right.
#[test]
fn suspension_inside_expressions_overlaps() {
    let started = Instant::now();
    let out = run(
        &Engine::new(),
        "function g(v) do\n    SLEEP(200)\n    return v\nend\nfunction f(v) do\n    return g(v)\nend\nfunction assign() do\n    x = f(1)\n    return x\nend\nfunction add() do\n    a = 10\n    return a + f(2)\nend\nfunction ret() do\n    return f(3)\nend\nfunction list() do\n    return [f(4), 5]\nend\nmulti r do\n    thread a: assign()\n    thread b: add()\n    thread c: ret()\n    thread d: list()\nend\nPRINT(r.a.value, r.b.value, r.c.value, r.d.value)\n",
    );
    let ms = started.elapsed().as_millis();
    assert_eq!(out, "1 12 3 [ 4, 5 ]\n");
    assert!(ms < 350, "the four mid-expression sleeps should overlap, took {ms} ms");
}

/// Blocking externals run off the baton: four workers each blocked 200 ms in the host overlap.
#[test]
fn blocking_externals_overlap() {
    let mut e = Engine::new();
    e.register_external("NAP", |a| {
        std::thread::sleep(Duration::from_millis(200));
        Ok(a.first().cloned().unwrap_or(Value::Null))
    })
    .unwrap();
    let started = Instant::now();
    let out = run(&e, "multi r do\n    loop i in [1..4] do\n        thread : NAP(i)\n    end\nend\nPRINT(r.\"#2\".value.value)\n");
    let ms = started.elapsed().as_millis();
    assert_eq!(out, "2\n");
    assert!(ms < 350, "4 blocking calls of 200 ms should overlap, took {ms} ms");
}

/// Java `abortUnwindsSleepingWorkersAndTheWaitingParent`: sleeping workers are force-woken, die
/// quietly (no thread error), the last one wakes the waiting parent, which ends aborted.
#[test]
fn abort_unwinds_sleeping_workers_and_the_waiting_parent() {
    let out = Arc::new(Mutex::new(String::new()));
    let exec = Engine::new()
        .start(
            "function w() do\n    SLEEP(60000)\n    PRINT(\"never\")\nend\nmulti r do\n    thread a: w()\n    thread b: w()\n    thread c: w()\nmonitor 20\n    x = 1\nend\nPRINT(\"never\")\n",
            &Obj::new(),
            sink(&out),
            sink(&out),
        )
        .unwrap();
    let killer = abort_after(exec.abort_handle(), 60);
    let started = Instant::now();
    assert!(matches!(exec.block_on(), Err(EngineError::Aborted)));
    killer.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(5), "the 60 s sleeps are cut short");
    assert_eq!(*out.lock().unwrap(), "", "an abort is not a thread or monitor error");
}

/// A busy worker (never sleeping) is stopped at its loop checkpoint.
#[test]
fn abort_stops_a_busy_worker() {
    let out = Arc::new(Mutex::new(String::new()));
    let exec = Engine::new()
        .start(
            "function spin() do\n    i = 0\n    loop true infinite do\n        i = i + 1\n    end\nend\nmulti r do\n    thread a: spin()\n    thread b: spin()\nend\n",
            &Obj::new(),
            sink(&out),
            sink(&out),
        )
        .unwrap();
    let killer = abort_after(exec.abort_handle(), 50);
    assert!(matches!(exec.block_on(), Err(EngineError::Aborted)));
    killer.join().unwrap();
    assert_eq!(*out.lock().unwrap(), "");
}

/// A session's latch aborts a running multi and every later snippet; the statements before the
/// multi kept their effects.
#[test]
fn session_latch_aborts_a_multi_and_later_snippets() {
    let out = Arc::new(Mutex::new(String::new()));
    let mut s = Engine::new().session(&Obj::new(), sink(&out), sink(&out));
    let latch = s.abort_handle();
    let killer = abort_after(latch, 60);
    let r = s.eval("g = 1\nfunction w() do\n    SLEEP(60000)\nend\nmulti r do\n    thread a: w()\nend\ng = 2\n");
    killer.join().unwrap();
    assert!(matches!(r, Err(EngineError::Aborted)));
    assert!(matches!(s.globals().get("g").as_ref(), Some(Value::Int(1))));
    assert!(matches!(s.eval("1 + 1"), Err(EngineError::Aborted)), "the latch stays triggered");
}

/// Thread ids come from the interpreter's sequence: a session's later multi continues it (Java:
/// one `workerIdSeq` per `Interpreter`).
#[test]
fn session_thread_ids_continue_across_snippets() {
    let out = Arc::new(Mutex::new(String::new()));
    let mut s = Engine::new().session(&Obj::new(), sink(&out), sink(&out));
    let src = "multi r do\n    thread a: LEN([1])\n    thread b: LEN([2])\nmonitor 1\n    PRINT(r.a.value.id, r.b.value.id)\nend\n";
    s.eval(src).unwrap();
    s.eval(src).unwrap();
    assert_eq!(*out.lock().unwrap(), "1 2\n3 4\n");
}

/// The poll budget slices workers too, without changing what runs when: the sliced run's output
/// equals the unsliced one.
#[test]
fn poll_budget_slices_workers_without_changing_the_order() {
    let src = "function w(t) do\n    s = 0\n    loop i in [1..300] do\n        s = s + i\n        if i % 100 == 0 then\n            PRINT(t, i)\n        end\n    end\n    return s\nend\nmulti r do\n    thread a: w(\"a\")\n    thread b: w(\"b\")\nmonitor 1\n    x = 1\nend\nPRINT(r.a.value + r.b.value)\n";
    let mut e = Engine::new();
    e.set_clock(Arc::new(VirtualClock::new(0, 0)));
    let expected = run(&e, src);
    assert_eq!(expected, "a 100\nb 100\na 200\nb 200\na 300\nb 300\n90300\n");
    let out = Arc::new(Mutex::new(String::new()));
    let mut exec = e.start(src, &Obj::new(), sink(&out), sink(&out)).unwrap();
    exec.set_poll_budget(7);
    let mut slices = 0;
    loop {
        match exec.poll() {
            Step::Done => break,
            Step::Sleep(0) => slices += 1,
            Step::Sleep(_) | Step::WaitHost => {}
        }
        assert!(slices < 100_000, "the run must finish");
    }
    exec.finish().unwrap();
    assert!(slices > 50, "the budget sliced the run ({slices} slices)");
    assert_eq!(*out.lock().unwrap(), expected);
}

/// An abort that arrives between two budget-limited polls stops the run before its next
/// statement: nothing more is printed, at every budget and wherever the budget ran out (a
/// statement boundary or a loop iteration).
#[test]
fn an_abort_between_polls_prints_nothing_more() {
    let src = "n = 0\nloop i in [1..50] do\n    n = n + i\n    PRINT(\"line\", i)\nend\n";
    let mut e = Engine::new();
    e.set_clock(Arc::new(VirtualClock::new(0, 0)));
    for budget in 1..=16u32 {
        for stop_at in 1..=3usize {
            let out = Arc::new(Mutex::new(String::new()));
            let mut exec = e.start(src, &Obj::new(), sink(&out), sink(&out)).unwrap();
            exec.set_poll_budget(budget);
            let mut yields = 0;
            let mut at_abort = None;
            loop {
                match exec.poll() {
                    Step::Done => break,
                    Step::Sleep(0) => {
                        yields += 1;
                        if yields == stop_at {
                            at_abort = Some(out.lock().unwrap().clone());
                            exec.abort_handle().abort();
                        }
                    }
                    Step::Sleep(_) | Step::WaitHost => {}
                }
                assert!(yields < 10_000, "the run must finish");
            }
            assert!(matches!(exec.finish(), Err(EngineError::Aborted)), "budget {budget}");
            let before = at_abort.expect("aborted between polls");
            assert_eq!(*out.lock().unwrap(), before, "budget {budget}, abort at yield {stop_at}: printed after the abort");
        }
    }
}

/// With several fibers an abort between two polls ends the run within one statement per worker:
/// a worker parked in a hand-off still runs one statement when it next gets the baton (Java's
/// `yield_` re-acquires the baton without an abort check), a worker not started yet runs none
/// (its checkpoint comes ahead of its body, Java 0.46.1), and the waiting parent starts nothing.
#[test]
fn an_abort_between_polls_lets_each_worker_run_at_most_one_statement() {
    let src = "function w(k) do\n    PRINT(k, 1)\n    PRINT(k, 2)\n    PRINT(k, 3)\n    PRINT(k, 4)\nend\nmulti r do\n    thread a: w(\"A\")\n    thread b: w(\"B\")\nend\nPRINT(\"after\")\n";
    let mut e = Engine::new();
    e.set_clock(Arc::new(VirtualClock::new(0, 0)));
    let mut aborted = 0;
    for budget in 1..=16u32 {
        for stop_at in 1..=6usize {
            let out = Arc::new(Mutex::new(String::new()));
            let mut exec = e.start(src, &Obj::new(), sink(&out), sink(&out)).unwrap();
            exec.set_poll_budget(budget);
            let mut yields = 0;
            let mut at_abort = None;
            loop {
                match exec.poll() {
                    Step::Done => break,
                    Step::Sleep(0) => {
                        yields += 1;
                        if yields == stop_at {
                            at_abort = Some(out.lock().unwrap().len());
                            exec.abort_handle().abort();
                        }
                    }
                    Step::Sleep(_) | Step::WaitHost => {}
                }
                assert!(yields < 10_000, "the run must finish");
            }
            let Some(before) = at_abort else { continue };
            aborted += 1;
            assert!(matches!(exec.finish(), Err(EngineError::Aborted)), "budget {budget}");
            let after = out.lock().unwrap()[before..].to_string();
            let what = format!("budget {budget}, abort at yield {stop_at}: {after:?}");
            assert!(after.matches("A ").count() <= 1 && after.matches("B ").count() <= 1, "{what}");
            assert!(!after.contains("after"), "{what}");
        }
    }
    assert!(aborted > 20, "{aborted} runs were aborted between polls");
}

/// Under a virtual clock, long sleeps cost no wall time and keep their order.
#[test]
fn virtual_clock_orders_long_worker_sleeps_instantly() {
    let mut e = Engine::new();
    e.set_clock(Arc::new(VirtualClock::new(0, 0)));
    let started = Instant::now();
    let out = run(
        &e,
        "function w(t, ms) do\n    SLEEP(ms)\n    PRINT(t)\n    return t\nend\nmulti r do\n    thread a: w(\"a\", 30000)\n    thread b: w(\"b\", 10000)\n    thread c: w(\"c\", 20000)\nmonitor 14000\n    PRINT(\"tick\", r.a.status, r.b.status, r.c.status)\nend\n",
    );
    assert_eq!(out, "b\ntick running done running\nc\ntick running done done\na\ntick done done done\n");
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// A worker starts at the call depth of its `multi` block (Java 0.47.0): below 51 calls of
/// `deep`, 13 more reach the limit of 64 and a 14th is that worker's error (the run goes on). The
/// jar prints the same.
#[test]
fn a_worker_starts_at_the_call_depth_of_its_multi_block() {
    let out = run(
        &Engine::new(),
        "function down(n) do\n    if n == 0 then\n        return 0\n    end\n    return 1 + down(n - 1)\nend\nfunction deep(n) do\n    if n == 0 then\n        multi r do\n            thread a: down(12)\n            thread b: down(13)\n        end\n        return r\n    end\n    return deep(n - 1)\nend\nr = deep(50)\nPRINT(r.a.value)\nPRINT(r.b.status)\n",
    );
    assert_eq!(
        out,
        "[THREAD ERROR] Runtime Error at line 5:16: Function calls exceeded maximum depth (64). Check for a function that calls itself without end.\n12\nerror\n"
    );
}

/// A worker's result is an isolated copy: the parent's later writes into the collection's values
/// never reach a value another holder kept.
#[test]
fn results_are_values_not_shared_state() {
    let out = run(
        &Engine::new(),
        "function w() do\n    return {\"n\": [1]}\nend\nmulti r do\n    thread a: w()\nend\nkeep = r.a.value\nr.a.value.n.1 = 9\nPRINT(keep, r.a.value)\n",
    );
    assert_eq!(out, "{ \"n\": [ 1 ] } { \"n\": [ 9 ] }\n");
}
