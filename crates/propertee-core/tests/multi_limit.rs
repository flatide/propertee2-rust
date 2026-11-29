//! Java `interp/MultiLimitTest` (spec v0.19.0 — `multi ... limit K`): the corners the conformance
//! fixtures (126–129) cannot observe. The cap itself is proven with a host-side concurrency
//! counter (a blocking external runs off the baton, so real overlap is measurable); the fixtures
//! only pin the script-visible interleaving. Plus Rust-only checks of admission under errors,
//! aborts and debugger quits.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::VirtualClock;
use propertee_core::value::{Obj, Value};
use propertee_core::{Engine, EngineError};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn run(engine: &Engine, src: &str) -> String {
    engine.run(src, &Obj::new()).expect("run")
}

/// The gate genuinely caps concurrent off-baton work at K — and fills all K slots.
#[test]
fn limit_caps_concurrent_blocking_work_at_exactly_k() {
    let current = Arc::new(AtomicI32::new(0));
    let max = Arc::new(AtomicI32::new(0));
    let (c, m) = (Arc::clone(&current), Arc::clone(&max));
    let mut e = Engine::new();
    e.register_external("TRACK", move |_| {
        let now = c.fetch_add(1, Ordering::SeqCst) + 1;
        m.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(80));
        c.fetch_sub(1, Ordering::SeqCst);
        Ok(Value::Int(0))
    })
    .unwrap();
    let out = run(
        &e,
        "function job(n) do\n    r = TRACK(n)\n    return n\nend\nmulti res limit 2 do\n    loop n in [1..6] do\n        thread $(\"j\" + TO_STRING(n)): job(n)\n    end\nend\nPRINT(LEN(res), res.j1.value, res.j6.value)\n",
    );
    assert_eq!(out, "6 1 6\n");
    assert_eq!(max.load(Ordering::SeqCst), 2, "the two slots must actually fill, and never exceed K");
}

/// Bad limit shapes beyond the fixtures' zero/decimal: negative, boolean, string.
#[test]
fn limit_rejects_negative_and_non_number_values() {
    for bad in ["-1", "true", "\"two\""] {
        let out = run(&Engine::new(), &format!("function f() do\n    return 1\nend\nmulti r limit {bad} do\n    thread a: f()\nend\n"));
        assert!(out.contains("multi limit must be a positive integer"), "limit {bad} must be rejected, got: {out}");
    }
}

/// The watchdog is exempt from the gate, and a pending worker reads as plain "running".
#[test]
fn monitor_does_not_consume_a_slot_and_sees_pending_as_running() {
    let out = run(
        &Engine::new(),
        "function work(ms, n) do\n    SLEEP(ms)\n    return n\nend\nmulti r limit 1 do\n    thread t1: work(400, 1)\n    thread t2: work(100, 2)\nmonitor 150\n    PRINT(r.t1.status, r.t2.status)\nend\nPRINT(\"final:\", r.t1.value, r.t2.value)\n",
    );
    // mid ticks fire while the single slot is saturated, and the never-admitted t2 reads "running"
    assert!(out.contains("running running"), "{out}");
    // the guaranteed final tick after every worker (including the late-admitted t2) is done
    assert!(out.contains("done done"), "{out}");
    assert!(out.ends_with("final: 1 2\n"), "{out}");
}

/// Textual order: the limit expression is evaluated before the global snapshot is taken.
#[test]
fn limit_expression_evaluates_at_entry_before_the_snapshot() {
    let out = run(
        &Engine::new(),
        "seen = \"init\"\nfunction pick() do\n    ::seen = \"by-limit\"\n    return 1\nend\nfunction read() do\n    return ::seen\nend\nmulti r limit pick() do\n    thread a: read()\nend\nPRINT(r.a.value)\n",
    );
    assert_eq!(out, "by-limit\n", "a global write inside the limit expression precedes the worker snapshot");
}

/// Errors under the gate: [THREAD ERROR] flows as usual and the freed slot admits the next worker.
#[test]
fn worker_error_frees_the_slot_and_admission_continues() {
    let out = run(
        &Engine::new(),
        "function boom() do\n    return 1 / 0\nend\nfunction ok(n) do\n    return n\nend\nmulti r limit 1 do\n    thread a: boom()\n    thread b: ok(2)\nend\nPRINT(r.a.status, r.b.value)\n",
    );
    assert!(out.contains("[THREAD ERROR]"), "{out}");
    assert!(out.ends_with("error 2\n"), "{out}");
}

// ---- Rust-only ------------------------------------------------------------------------------

/// Admission is in spawn order and each worker starts only when a slot frees, under a virtual
/// clock (no wall time): the exact interleaving of fixture 126 with five jobs.
#[test]
fn admission_follows_spawn_order_under_the_virtual_clock() {
    let mut e = Engine::new();
    e.set_clock(Arc::new(VirtualClock::new(0, 0)));
    let started = Instant::now();
    let out = run(
        &e,
        "function job(n, ms) do\n    PRINT(\"start\", n)\n    SLEEP(ms)\n    PRINT(\"end\", n)\n    return n\nend\nmulti r limit 2 do\n    thread a: job(1, 30000)\n    thread b: job(2, 10000)\n    thread c: job(3, 5000)\n    thread d: job(4, 40000)\n    thread e: job(5, 1000)\nend\nPRINT(r.a.value, r.b.value, r.c.value, r.d.value, r.e.value)\n",
    );
    assert_eq!(
        out,
        "start 1\nstart 2\nend 2\nstart 3\nend 3\nstart 4\nend 1\nstart 5\nend 5\nend 4\n1 2 3 4 5\n"
    );
    assert!(started.elapsed() < Duration::from_secs(5), "the virtual clock skips the sleeps");
}

/// Thread ids are assigned to every worker up front, in spawn order — a worker admitted late
/// keeps the id it was announced with (the monitor projection shows them).
#[test]
fn late_admitted_workers_keep_their_announced_ids() {
    let mut e = Engine::new();
    e.set_clock(Arc::new(VirtualClock::new(0, 0)));
    let out = run(
        &e,
        "function w(ms) do\n    SLEEP(ms)\n    return ms\nend\nmulti r limit 1 do\n    thread a: w(60)\n    thread b: w(60)\n    thread c: w(60)\nmonitor 1000\n    loop k, v in r do\n        PRINT(k, v.value.id, v.value.state)\n    end\nend\n",
    );
    assert_eq!(out, "a 1 done\nb 2 done\nc 3 done\n");
}

/// A run aborted while most workers still wait for admission unwinds completely: each dying
/// worker admits the next, which ends at the checkpoint ahead of its body, and the waiting
/// parent ends (Java 0.46.1, `FacadeTest.abortedLimitMultiNeverStartsAWaitingWorkersBody`:
/// until then each waiting worker still ran its first statement).
#[test]
fn abort_unwinds_workers_waiting_for_admission() {
    let e = Engine::new();
    let out = Arc::new(std::sync::Mutex::new(String::new()));
    let o = Arc::clone(&out);
    let sink = move |prefix: &'static str| -> propertee_core::interp::Sink {
        let o = Arc::clone(&o);
        Box::new(move |s: &str| {
            let mut g = o.lock().unwrap();
            g.push_str(prefix);
            g.push_str(s);
            g.push('\n');
        })
    };
    let exec = e
        .start(
            "function w(n) do\n    PRINT(\"start\", n)\n    SLEEP(60000)\n    PRINT(\"never\")\nend\nmulti r limit 2 do\n    loop i in [1..10] do\n        thread : w(i)\n    end\nend\nPRINT(\"never\")\n",
            &Obj::new(),
            sink(""),
            sink("err: "),
        )
        .unwrap();
    let abort = exec.abort_handle();
    let killer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        abort.abort();
    });
    let started = Instant::now();
    assert!(matches!(exec.block_on(), Err(EngineError::Aborted)));
    killer.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(10), "a 60 s sleep is cut short by the abort");
    let text = out.lock().unwrap().clone();
    // the two admitted workers started; each later one is admitted by a dying predecessor and
    // runs none of its statements
    assert_eq!(text, "start 1\nstart 2\n", "no thread error, no statement after the abort point");
}
