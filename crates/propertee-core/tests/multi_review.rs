//! Stage-2 review: `multi` behaviors pinned against the reference jar (0.35.0) — every expected
//! output below is the jar's (its CLI's stdout/stderr, or the REPL transcript for the debugger
//! cases) — plus two Rust-only robustness checks (deep `multi` recursion, a worker's debugger quit
//! with a sibling blocked in a real SHELL).
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::VirtualClock;
use propertee_core::interp::{DebugCommand, DebugFrame, EvalError, Sink};
use propertee_core::value::{format, Obj, Value};
use propertee_core::{Engine, EngineError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Buf = Arc<Mutex<String>>;

fn sink(buf: &Buf) -> Sink {
    let b = Arc::clone(buf);
    Box::new(move |s: &str| {
        let mut g = b.lock().unwrap();
        g.push_str(s);
        g.push('\n');
    })
}

/// Run `src` with separate out/err sinks (the CLI's stdout/stderr), on a virtual clock.
fn run_split(src: &str) -> (Result<(), EngineError>, String, String) {
    let (out, err) = (Buf::default(), Buf::default());
    let mut e = Engine::new();
    e.set_clock(Arc::new(VirtualClock::new(0, 0)));
    let r = e.execute(src, &Obj::new(), sink(&out), sink(&err)).map(drop);
    let (o, e) = (out.lock().unwrap().clone(), err.lock().unwrap().clone());
    (r, o, e)
}

/// The `monitor` interval is checked at `multi` entry, with `limit`, before the setup and before
/// the first worker starts (spec v0.37.0; until then the workers started first): a block with an
/// interval out of range starts no worker. (The jar prints the same.)
#[test]
fn a_monitor_interval_error_starts_no_worker() {
    let src = "function w(n) do\n    PRINT(\"worker\", n)\n    SLEEP(10)\n    PRINT(\"worker end\", n)\n    return n\nend\nmulti r limit 1 do\n    thread a: w(1)\n    thread b: w(2)\n    thread c: w(3)\nmonitor 9007199254740992\n    PRINT(\"never\")\nend\n";
    let (r, out, err) = run_split(src);
    assert_eq!((out.as_str(), err.as_str()), ("", ""));
    match r {
        Err(EngineError::Runtime(e)) => assert_eq!(
            e.positioned(),
            "Runtime Error at line 11:1: Integer literal out of range: 9007199254740992 is larger than 9,007,199,254,740,991"
        ),
        other => panic!("{other:?}"),
    }
}

/// The same failure inside a worker's nested multi fails only that worker, before any of the
/// nested workers starts: the outer multi completes and the program goes on.
#[test]
fn a_nested_monitor_interval_error_fails_only_its_worker() {
    let src = "function leaf(n) do\n    PRINT(\"leaf\", n)\n    SLEEP(30)\n    PRINT(\"leaf end\", n)\n    return n\nend\nfunction mid() do\n    multi rr do\n        thread x: leaf(1)\n        thread y: leaf(2)\n    monitor 9007199254740992\n        PRINT(\"never\")\n    end\nend\nmulti r do\n    thread a: mid()\nend\nPRINT(\"outer done\", r.a.status)\nPRINT(r.a.value)\n";
    let (r, out, err) = run_split(src);
    assert!(r.is_ok(), "{r:?}");
    let error = "Runtime Error at line 11:5: Integer literal out of range: 9007199254740992 is larger than 9,007,199,254,740,991";
    assert_eq!(out, format!("outer done error\n{error}\n"));
    assert_eq!(err, format!("[THREAD ERROR] {error}\n"));
}

/// A random program (fuzz seed 1291): limit admission, a FAIL and a division by zero in workers,
/// list literals whose calls interleave, a nested multi with limit and monitor, the watchdog's
/// final projection.
#[test]
fn fuzzed_program_with_errors_limit_and_nested_monitor() {
    let src = r#"glob = "G"
function c(t, v) do
    PRINT(t, "cond", v)
    return v
end
function h0(t, n) do
    PRINT(t, "h0", n)
    return n
end
function h1(t, n) do
    PRINT(t, "h1a", n)
    PRINT(t, "h1b", n)
    return n + 1
end
function h2(t, n) do
    v = h0(t, n)
    PRINT(t, "h2", v)
    return v * 2
end
function leaf(t) do
    PRINT(t, "leaf")
    PRINT(t, "leaf2")
    return t
end
function w0(t) do
    y1 = [h0(t, 1), h1(t, 2)]
    PRINT(t, "s2")
    FAIL("fail" + t + "3")
    PRINT(t, "s4")
    return t
end
function w1(t) do
    PRINT(t, "t5")
    y6 = [h0(t, 1), h1(t, 2)]
    ::g7 = 1
    PRINT(t, "t8")
    return t
end
function w2(t) do
    y9 = [h0(t, 1), h1(t, 2)]
    return t
end
function w3(t) do
    PRINT(t, "s10")
    PRINT(t, "s11")
    return t + "-ret12"
    PRINT(t, "s13")
    return t
end
function w4(t) do
    z14 = 14 / 0
    PRINT(t, "s15")
    PRINT(t, "t16")
    multi rr17 limit 2 do
        thread : leaf(t + "-17-0")
    monitor 20
        PRINT("inner monitor", LEN(rr17))
    end
    PRINT(t, "inner", rr17)
    return t
end
multi r limit 2 do
    thread k0: w0("T0")
    thread k1: w2("T1")
    thread : w2("T2")
    thread : w4("T3")
    thread "k4": w2("T4")
monitor 1000
    loop k, v in r do
        PRINT("mon", k, v.status, v.value.id, v.value.state)
    end
end
PRINT(r)
PRINT("end")
"#;
    let (r, out, err) = run_split(src);
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(
        out,
        "T0 h0 1\nT1 h0 1\nT0 h1a 2\nT1 h1a 2\nT0 h1b 2\nT1 h1b 2\nT0 s2\nT2 h0 1\nT2 h1a 2\nT4 h0 1\nT2 h1b 2\nT4 h1a 2\nT4 h1b 2\n\
mon k0 error 1 error\nmon k1 done 2 done\nmon #1 done 3 done\nmon #2 error 4 error\nmon k4 done 5 done\n\
{ \"k0\": { \"status\": 'error', \"ok\": false, \"value\": 'Runtime Error at line 28:5: failT03' }, \"k1\": { \"status\": 'done', \"ok\": true, \"value\": 'T1' }, \"#1\": { \"status\": 'done', \"ok\": true, \"value\": 'T2' }, \"#2\": { \"status\": 'error', \"ok\": false, \"value\": 'Runtime Error at line 51:11: Division by zero' }, \"k4\": { \"status\": 'done', \"ok\": true, \"value\": 'T4' } }\nend\n"
    );
    assert_eq!(err, "[THREAD ERROR] Runtime Error at line 28:5: failT03\n[THREAD ERROR] Runtime Error at line 51:11: Division by zero\n");
}

/// A `SLEEP(0)` costs the sleeper its turn and the statement-boundary hand-over after it: the
/// sibling runs two statements before the sleeper's next one (the jar's order too, unloaded).
#[test]
fn sleep_zero_gives_the_sibling_two_turns() {
    let src = "function sl(n) do\n    PRINT(n, \"before\")\n    SLEEP(0)\n    PRINT(n, \"after1\")\n    PRINT(n, \"after2\")\nend\nfunction busy(n) do\n    PRINT(n, 1)\n    PRINT(n, 2)\n    PRINT(n, 3)\n    PRINT(n, 4)\n    PRINT(n, 5)\nend\nmulti do\n    thread : sl(\"a\")\n    thread : busy(\"b\")\nend\n";
    let (r, out, _) = run_split(src);
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(out, "a before\nb 1\nb 2\nb 3\na after1\nb 4\na after2\nb 5\n");
}

/// A worker redefining a function changes what a sibling starting later calls: the target is
/// resolved when the worker starts, not at the `thread` statement.
#[test]
fn a_worker_target_is_resolved_when_the_worker_starts() {
    let src = "function w() do\n    return \"original\"\nend\nfunction redefine() do\n    function w() do\n        return \"redefined\"\n    end\n    return \"did redefine\"\nend\nmulti r do\n    thread a: redefine()\n    thread b: w()\nend\nPRINT(r)\n";
    let (r, out, _) = run_split(src);
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(
        out,
        "{ \"a\": { \"status\": 'done', \"ok\": true, \"value\": 'did redefine' }, \"b\": { \"status\": 'done', \"ok\": true, \"value\": 'redefined' } }\n"
    );
}

/// A multi inside another multi's setup phase runs to completion there (its own builder on top
/// of the stack), and the outer `thread` after it uses its result.
#[test]
fn a_multi_in_a_setup_phase_completes_before_the_next_thread_statement() {
    let src = "function v(n) do\n    PRINT(\"v\", n)\n    return n * 10\nend\nmulti outer do\n    multi inner do\n        thread x: v(1)\n        thread y: v(2)\n    end\n    PRINT(\"inner done in setup\", inner.x.value)\n    thread a: v(inner.x.value + inner.y.value)\nend\nPRINT(outer)\n";
    let (r, out, _) = run_split(src);
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(out, "v 1\nv 2\ninner done in setup 10\nv 30\n{ \"a\": { \"status\": 'done', \"ok\": true, \"value\": 300 } }\n");
}

const LIMIT_ONE: &str = "function w(n) do\n    PRINT(\"first\", n)\n    PRINT(\"second\", n)\n    return n\nend\nmulti r limit 1 do\n    thread a: w(1)\n    thread b: w(2)\n    thread c: w(3)\nend\nPRINT(\"after\")\n";

/// Under `limit 1` a debugger quit unwinds through admission: each later worker is admitted by
/// its dying predecessor and ends at the checkpoint ahead of its body, before any of its
/// statements run (Java 0.46.1), so the handler is asked once (the jar's REPL stops once; until
/// 0.46.0 every admitted worker reached its first statement's breakpoint and it stopped three
/// times).
#[test]
fn a_quit_under_limit_one_starts_no_later_worker() {
    let out = Buf::default();
    let breaks = Arc::new(Mutex::new(Vec::<String>::new()));
    let b = Arc::clone(&breaks);
    let mut s = Engine::new().session(&Obj::new(), sink(&out), sink(&out));
    s.set_debug_handler(Some(Box::new(move |f: &mut dyn DebugFrame| {
        b.lock().unwrap().push(format!("{}:{} worker {} ({})", f.line(), f.column(), f.thread_id(), f.thread_name()));
        DebugCommand::Quit
    })));
    s.debug_breakpoints().lock().unwrap().insert(2);
    assert!(matches!(s.eval(LIMIT_ONE), Err(EngineError::DebugQuit)));
    assert_eq!(*breaks.lock().unwrap(), ["2:4 worker 1 (w)"]);
    assert_eq!(*out.lock().unwrap(), "", "no worker got past its breakpoint");
    assert!(!s.globals().contains_key("r"));
    assert_eq!(s.eval("1 + 1").unwrap().map(|v| format::display(&v).unwrap()).as_deref(), Some("2"));
}

const SETUP_PAUSE: &str = "function w(n) do\n    PRINT(\"w\", n)\n    return n\nend\ng = 5\nmulti r do\n    thread a: w(1)\n    thread b: w(2)\nend\nPRINT(r)\n";

/// Code evaluated at a break inside a setup phase runs in that phase: a `thread` statement joins
/// the multi (between the threads collected before and after the pause).
#[test]
fn eval_in_a_paused_setup_phase_adds_a_thread() {
    let out = Buf::default();
    let mut s = Engine::new().session(&Obj::new(), sink(&out), sink(&out));
    s.set_debug_handler(Some(Box::new(|f: &mut dyn DebugFrame| {
        assert_eq!((f.line(), f.thread_id()), (8, 0));
        assert!(f.eval("thread z: w(9)").unwrap().is_none());
        DebugCommand::Continue
    })));
    s.debug_breakpoints().lock().unwrap().insert(8);
    s.eval(SETUP_PAUSE).unwrap();
    assert_eq!(
        *out.lock().unwrap(),
        "w 1\nw 9\nw 2\n{ \"a\": { \"status\": 'done', \"ok\": true, \"value\": 1 }, \"z\": { \"status\": 'done', \"ok\": true, \"value\": 9 }, \"b\": { \"status\": 'done', \"ok\": true, \"value\": 2 } }\n"
    );
}

/// A duplicate key from such an evaluation is the evaluation's error, positioned in the
/// evaluated text; the paused multi goes on unchanged.
#[test]
fn a_duplicate_key_from_a_paused_setup_eval_fails_only_the_eval() {
    let out = Buf::default();
    let errors = Arc::new(Mutex::new(Vec::<String>::new()));
    let e2 = Arc::clone(&errors);
    let mut s = Engine::new().session(&Obj::new(), sink(&out), sink(&out));
    s.set_debug_handler(Some(Box::new(move |f: &mut dyn DebugFrame| {
        match f.eval("thread a: w(9)") {
            Err(EvalError::Runtime(e)) => e2.lock().unwrap().push(e.positioned()),
            other => panic!("{other:?}"),
        }
        DebugCommand::Continue
    })));
    s.debug_breakpoints().lock().unwrap().insert(8);
    s.eval(SETUP_PAUSE).unwrap();
    assert_eq!(*errors.lock().unwrap(), ["Runtime Error at line 1:1: Duplicate result key 'a' in multi block"]);
    assert_eq!(
        *out.lock().unwrap(),
        "w 1\nw 2\n{ \"a\": { \"status\": 'done', \"ok\": true, \"value\": 1 }, \"b\": { \"status\": 'done', \"ok\": true, \"value\": 2 } }\n"
    );
}

/// A worker starts at the call depth of its `multi` block (Java 0.47.0), so a recursion through
/// nested multis nests 64 deep like any other: the 65th call is its worker's error, which the 64
/// levels above add to as text (the jar prints the same; until 0.46.1 each worker counted its
/// own depth and 3000 nested multis ran).
#[test]
fn a_recursion_through_nested_multis_stops_at_the_depth_limit() {
    let rec = "function rec(n) do\n    if n == 0 then\n        return 0\n    end\n    multi rr do\n        thread : rec(n - 1)\n    end\n    return rr.\"#1\".value + 1\nend\n";
    let (r, out, err) = run_split(&format!("{rec}PRINT(rec(63))\n"));
    assert!(r.is_ok(), "{r:?}");
    assert_eq!((out.as_str(), err.as_str()), ("63\n", ""));
    let error = "Runtime Error at line 6:18: Function calls exceeded maximum depth (64). Check for a function that calls itself without end.";
    let (r, out, err) = run_split(&format!("{rec}PRINT(rec(3000))\n"));
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(out, format!("{error}{}\n", "1".repeat(64)));
    assert_eq!(err, format!("[THREAD ERROR] {error}\n"));
}

/// A debugger quit from a worker aborts the run like a host abort: a sibling blocked in a real
/// SHELL is released at once and its process killed. (Java's quit only marks its scheduler
/// aborted, so the jar waits for the SHELL to finish and lets the process complete — documented
/// deviation.)
#[cfg(all(unix, feature = "shell"))]
#[test]
fn a_worker_quit_kills_a_sibling_shell_and_ends_at_once() {
    let dir = std::env::temp_dir().join(format!("propertee-review-quit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("finished.txt");
    let _ = std::fs::remove_file(&marker);
    let src = format!(
        "function sh() do\n    r = SHELL(\"sleep 3; echo done > '{}'\")\n    PRINT(\"never\", r.ok)\nend\nfunction stopper() do\n    SLEEP(100)\n    debug\nend\nmulti r do\n    thread a: sh()\n    thread b: stopper()\nend\nPRINT(\"never\")\n",
        marker.display()
    );
    let runner = Arc::new(propertee_core::task::SimpleTaskRunner::new());
    let out = Buf::default();
    let mut e = Engine::new();
    e.set_task_runner(runner.clone());
    let mut s = e.session(&Obj::new(), sink(&out), sink(&out));
    let stops = Arc::new(Mutex::new(Vec::<(i32, String)>::new()));
    let st = Arc::clone(&stops);
    s.set_debug_handler(Some(Box::new(move |f: &mut dyn DebugFrame| {
        st.lock().unwrap().push((f.thread_id(), f.thread_name().to_string()));
        DebugCommand::Quit
    })));
    let started = Instant::now();
    assert!(matches!(s.eval(&src), Err(EngineError::DebugQuit)));
    assert!(started.elapsed() < Duration::from_millis(2500), "the quit does not wait for the 3 s SHELL");
    assert_eq!(*stops.lock().unwrap(), [(2, "stopper".to_string())]);
    assert_eq!(*out.lock().unwrap(), "");
    std::thread::sleep(Duration::from_millis(3500).saturating_sub(started.elapsed()));
    assert!(!marker.exists(), "the sibling's SHELL process was killed");
    propertee_core::task::TaskRunner::shutdown(&*runner);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(matches!(s.eval("1 + 1").unwrap(), Some(Value::Int(2))), "the session stays usable");
}

/// A snippet-only abort (`SessionEval::abort_handle`) in the middle of a multi with a monitor:
/// the snippet ends aborted without a thread or monitor error, the session stays usable (no
/// latch), and the next multi's thread ids continue after the ids the aborted one announced
/// (Java: one `workerIdSeq` per interpreter, advanced when the workers are announced).
#[test]
fn a_snippet_abort_mid_multi_keeps_the_session_and_its_thread_ids() {
    use propertee_core::coop::Step;
    let out = Buf::default();
    let mut s = Engine::new().session(&Obj::new(), sink(&out), sink(&out));
    let mut e = s
        .start_eval(
            "g = 1\nfunction w() do\n    SLEEP(60000)\nend\nmulti r do\n    thread a: w()\n    thread b: w()\nmonitor 500\n    PRINT(\"tick\", r.a.value.id)\nend\ng = 2\n",
            false,
        )
        .unwrap();
    assert!(matches!(e.poll(), Step::Sleep(ms) if ms > 0));
    e.abort_handle().abort();
    let started = Instant::now();
    while e.poll() != Step::Done {
        assert!(started.elapsed() < Duration::from_secs(5), "the aborted snippet must finish");
    }
    assert!(matches!(e.finish(), Err(EngineError::Aborted)));
    assert_eq!(*out.lock().unwrap(), "", "an abort is neither a thread nor a monitor error");
    assert!(matches!(s.globals().get("g").as_ref(), Some(Value::Int(1))));
    s.eval("multi r2 do\n    thread x: LEN([1])\nmonitor 1\n    PRINT(\"ids\", r2.x.value.id)\nend\n").unwrap();
    assert_eq!(*out.lock().unwrap(), "ids 3\n");
}

/// An abort while the monitor sleeps inside its own iteration ends the run at once; the
/// interrupted iteration reports nothing.
#[test]
fn an_abort_during_a_monitor_iteration_sleep_ends_the_run() {
    let out = Buf::default();
    let exec = Engine::new()
        .start(
            "function w() do\n    SLEEP(60000)\nend\nmulti r do\n    thread a: w()\nmonitor 10\n    PRINT(\"tick\")\n    SLEEP(60000)\n    PRINT(\"never\")\nend\n",
            &Obj::new(),
            sink(&out),
            sink(&out),
        )
        .unwrap();
    let abort = exec.abort_handle();
    let killer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        abort.abort();
    });
    let started = Instant::now();
    assert!(matches!(exec.block_on(), Err(EngineError::Aborted)));
    killer.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(*out.lock().unwrap(), "tick\n");
}

/// Rust-only: a host abort kills the SHELL processes of workers blocked in them and the run ends
/// at once (the jar's abort leaves such fibers blocked until their processes exit).
#[cfg(all(unix, feature = "shell"))]
#[test]
fn an_abort_kills_the_shells_of_blocked_workers() {
    let dir = std::env::temp_dir().join(format!("propertee-review-abort-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let marker = |i: i32| dir.join(format!("w{i}.txt"));
    let src = format!(
        "function w(path) do\n    SHELL(\"sleep 3; echo done > '\" + path + \"'\")\n    PRINT(\"never\")\nend\nmulti r do\n    thread a: w(\"{}\")\n    thread b: w(\"{}\")\nend\n",
        marker(1).display(),
        marker(2).display()
    );
    let runner = Arc::new(propertee_core::task::SimpleTaskRunner::new());
    let out = Buf::default();
    let mut e = Engine::new();
    e.set_task_runner(runner.clone());
    let exec = e.start(&src, &Obj::new(), sink(&out), sink(&out)).unwrap();
    let abort = exec.abort_handle();
    let killer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        abort.abort();
    });
    let started = Instant::now();
    assert!(matches!(exec.block_on(), Err(EngineError::Aborted)));
    killer.join().unwrap();
    assert!(started.elapsed() < Duration::from_millis(2500), "the abort does not wait for the SHELLs");
    std::thread::sleep(Duration::from_millis(3500).saturating_sub(started.elapsed()));
    assert!(!marker(1).exists() && !marker(2).exists(), "both processes were killed");
    assert_eq!(*out.lock().unwrap(), "");
    propertee_core::task::TaskRunner::shutdown(&*runner);
    let _ = std::fs::remove_dir_all(&dir);
}
