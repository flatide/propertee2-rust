//! `multi` through the host API: host-completed externals in workers (the wasm path), runs and
//! snippets dropped while workers are pending, loop-limit warnings and blocked keywords in
//! workers (Rust-only; the Java counterparts are behaviors of `Engine`/`Interpreter`).
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::{HostFuture, Step, VirtualClock};
use propertee_core::interp::Sink;
use propertee_core::value::{Obj, Value};
use propertee_core::{Engine, EngineError};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

fn sink(buf: &Arc<Mutex<String>>) -> Sink {
    let b = Arc::clone(buf);
    Box::new(move |s: &str| {
        let mut g = b.lock().unwrap();
        g.push_str(s);
        g.push('\n');
    })
}

/// A host answer slot: the future side waits, the host side `send`s.
#[derive(Default)]
struct Shot {
    value: Option<Result<Value, String>>,
    waker: Option<Waker>,
}

struct Answer(Arc<Mutex<Shot>>);

impl Future for Answer {
    type Output = Result<Value, String>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut s = self.0.lock().unwrap();
        match s.value.take() {
            Some(v) => Poll::Ready(v),
            None => {
                s.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// The host calls made so far: the argument and the call's answer slot.
type Asked = Arc<Mutex<Vec<(i32, Arc<Mutex<Shot>>)>>>;

fn send(slot: &Arc<Mutex<Shot>>, v: Result<Value, String>) {
    let waker = {
        let mut s = slot.lock().unwrap();
        s.value = Some(v);
        s.waker.take()
    };
    if let Some(w) = waker {
        w.wake();
    }
}

/// Workers waiting on host-completed externals resume in the order the host answers, each when
/// its own answer arrives; a failed answer is an error Result, not a thread error.
#[test]
fn host_completed_externals_resume_workers_in_answer_order() {
    let asked: Asked = Arc::default();
    let a = Arc::clone(&asked);
    let mut e = Engine::new();
    e.register_external_future(
        "ASK",
        Arc::new(move |args: Vec<Value>| -> HostFuture<Result<Value, String>> {
            let n = match args.first() {
                Some(Value::Int(i)) => *i as i32,
                _ => 0,
            };
            let slot = Arc::new(Mutex::new(Shot::default()));
            a.lock().unwrap().push((n, Arc::clone(&slot)));
            Box::pin(Answer(slot))
        }),
    )
    .unwrap();
    let out = Arc::new(Mutex::new(String::new()));
    let mut exec = e
        .start(
            "function w(n) do\n    PRINT(\"ask\", n)\n    r = ASK(n)\n    PRINT(\"got\", n, r.ok, r.value)\n    return n\nend\nmulti res do\n    thread a: w(1)\n    thread b: w(2)\n    thread c: w(3)\nend\nPRINT(\"done\", res.a.value, res.b.value, res.c.value)\n",
            &Obj::new(),
            sink(&out),
            sink(&out),
        )
        .unwrap();
    assert_eq!(exec.poll(), Step::WaitHost);
    let pending: Vec<i32> = asked.lock().unwrap().iter().map(|(n, _)| *n).collect();
    assert_eq!(pending, [1, 2, 3], "every worker reached its host call");
    // answer in the order 3, 1, 2 (2 fails)
    for (n, v) in [(3, Ok(Value::Int(30))), (1, Ok(Value::Int(10))), (2, Err("no answer".to_string()))] {
        let slot = asked.lock().unwrap().iter().find(|(m, _)| *m == n).map(|(_, s)| Arc::clone(s)).unwrap();
        send(&slot, v);
        let step = exec.poll();
        assert!(matches!(step, Step::WaitHost | Step::Done), "{step:?}");
    }
    assert_eq!(exec.poll(), Step::Done);
    exec.finish().unwrap();
    assert_eq!(
        *out.lock().unwrap(),
        "ask 1\nask 2\nask 3\ngot 3 true 30\ngot 1 true 10\ngot 2 false no answer\ndone 1 2 3\n"
    );
}

/// Dropping a run while its workers and monitor are pending tears everything down (no hang, no
/// panic); dropping a session snippet the same way keeps the session usable, with the effects
/// of the statements before the multi.
#[test]
fn dropping_a_run_or_snippet_mid_multi() {
    let src = "g = 1\nfunction w() do\n    SLEEP(600000)\nend\nmulti r do\n    thread a: w()\n    thread b: w()\nmonitor 1000\n    x = 1\nend\ng = 2\n";
    let out = Arc::new(Mutex::new(String::new()));
    let mut exec = Engine::new().start(src, &Obj::new(), sink(&out), sink(&out)).unwrap();
    assert!(matches!(exec.poll(), Step::Sleep(ms) if ms > 0));
    drop(exec);

    let mut s = Engine::new().session(&Obj::new(), sink(&out), sink(&out));
    let mut eval = s.start_eval(src, false).unwrap();
    assert!(matches!(eval.poll(), Step::Sleep(ms) if ms > 0));
    drop(eval);
    assert!(matches!(s.globals().get("g").as_ref(), Some(Value::Int(1))));
    assert!(matches!(s.eval("g + 1").unwrap(), Some(Value::Int(2))));
    assert_eq!(*out.lock().unwrap(), "");
}

/// v1 `iterationLimitBehavior="warn"` applies inside workers: a warning on the err sink, the loop
/// stops, the worker goes on.
#[test]
fn loop_limit_warning_inside_a_worker() {
    let mut e = Engine::new();
    e.set_loop_limit(5).set_loop_limit_warns(true);
    let out = e
        .run(
            "function w() do\n    n = 0\n    loop i in [1..9] do\n        n = n + 1\n    end\n    return n\nend\nmulti r do\n    thread a: w()\nend\nPRINT(r.a.status, r.a.value)\n",
            &Obj::new(),
        )
        .unwrap();
    assert_eq!(out, "Warning: Loop exceeded maximum iterations (5), stopping loop\ndone 5\n");
}

/// Blocked keywords: a script naming `thread` or `multi` does not run at all (load-time
/// rejection at the first use).
#[test]
fn hidden_multi_keywords_reject_the_script() {
    let src = "function w() do\n    return 1\nend\nPRINT(\"never\")\nmulti r do\n    thread a: w()\nend\n";
    let mut e = Engine::new();
    e.set_hidden_keywords(["thread"]);
    assert_eq!(
        e.run(src, &Obj::new()).unwrap(),
        "Runtime error: Runtime Error at line 6:5: 'thread' is not available in this environment\n"
    );
    let mut e = Engine::new();
    e.set_hidden_keywords(["multi"]);
    assert_eq!(
        e.run(src, &Obj::new()).unwrap(),
        "Runtime error: Runtime Error at line 5:1: 'multi' is not available in this environment\n"
    );
}

/// A debugger quit from a worker of a multi nested in a monitor iteration aborts the run; the
/// monitor does not carry the quit to its own multi, so the run ends as aborted (Java's
/// outer parent sees only the scheduler's AbortError there).
#[test]
fn quit_in_a_monitor_nested_worker_ends_as_an_abort() {
    let out = Arc::new(Mutex::new(String::new()));
    let mut s = Engine::new().session(&Obj::new(), sink(&out), sink(&out));
    s.set_debug_handler(Some(Box::new(|_: &mut dyn propertee_core::interp::DebugFrame| {
        propertee_core::interp::DebugCommand::Quit
    })));
    let r = s.eval("function inner() do\n    debug\n    return 1\nend\nfunction slow() do\n    SLEEP(100)\n    return 2\nend\nmulti r do\n    thread a: slow()\nmonitor 20\n    multi q do\n        thread b: inner()\n    end\nend\n");
    assert!(matches!(r, Err(EngineError::Aborted)), "{r:?}");
    assert!(matches!(s.eval("1 + 1").unwrap(), Some(Value::Int(2))), "the session stays usable");
}

/// The result collection keeps spawn order whatever order the workers finish in.
#[test]
fn collection_keeps_spawn_order() {
    let mut e = Engine::new();
    e.set_clock(Arc::new(VirtualClock::new(0, 0)));
    let out = e
        .run(
            "function w(ms) do\n    SLEEP(ms)\n    return ms\nend\nmulti r do\n    thread z: w(30)\n    thread : w(10)\n    thread a: w(20)\n    thread : w(5)\nend\nPRINT(KEYS(r))\nloop k, v in r do\n    PRINT(k, v.value)\nend\n",
            &Obj::new(),
        )
        .unwrap();
    assert_eq!(out, "[ 'z', '#1', 'a', '#2' ]\nz 30\n#1 10\na 20\n#2 5\n");
}
