//! Java `interp/DebugHandlerTest` (host API 0.22.0–0.31.0): the `debug` breakpoint hook —
//! in-place evaluation, re-entry, stepping, crossed returns, call stack, line breakpoints, quit.
//! Worker cases included (multi). Plus the Rust-only `BreakReply::Later` and entry pause.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::HostFuture;
use propertee_core::interp::{
    BreakReason, BreakReply, DebugCallSite, DebugCommand, DebugFrame, DebugHandler, EvalError, Session, Sink,
};
use propertee_core::value::{format, Obj, Value};
use propertee_core::{Engine, EngineError};
use std::sync::{Arc, Mutex};

type Lines = Arc<Mutex<Vec<String>>>;

fn sink(lines: &Lines) -> Sink {
    let l = Arc::clone(lines);
    Box::new(move |s: &str| l.lock().unwrap().push(s.to_string()))
}

fn session(out: &Lines, handler: impl DebugHandler + 'static) -> Session {
    let mut s = Engine::new().session(&Obj::new(), sink(out), sink(out));
    s.set_debug_handler(Some(Box::new(handler)));
    s
}

fn lines(l: &Lines) -> Vec<String> {
    l.lock().unwrap().clone()
}

fn show(v: &Value) -> String {
    format::display(v).unwrap()
}

/// Java's `DebugFrame.Reason` names.
fn reason(r: BreakReason) -> &'static str {
    match r {
        BreakReason::DebugStatement => "DEBUG_STATEMENT",
        BreakReason::Step => "STEP",
        BreakReason::Breakpoint => "BREAKPOINT",
    }
}

/// reason@line plus, when present, the crossed returns as `[f=v,...]`.
fn fmt(frame: &dyn DebugFrame) -> String {
    let mut b = format!("{}@{}", reason(frame.reason()), frame.line());
    if !frame.returns().is_empty() {
        let items: Vec<String> = frame.returns().iter().map(|r| format!("{}={}", r.function, show(&r.value))).collect();
        b.push_str(&format!("[{}]", items.join(",")));
    }
    b
}

fn eval(frame: &mut dyn DebugFrame, src: &str) -> Option<String> {
    frame.eval(src).expect("eval").map(|v| show(&v))
}

/// Inside a function: eval reads the innermost frame, and assignment mutates the live run.
#[test]
fn break_exposes_position_locals_and_eval_mutates_the_frame() {
    let out = Lines::default();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let s2 = Arc::clone(&seen);
    let mut s = session(&out, move |f: &mut dyn DebugFrame| {
        let mut seen = s2.lock().unwrap();
        seen.push(format!("{}:{}", f.line(), f.column()));
        seen.push(eval(f, "b").unwrap()); // read a local
        seen.push(show(f.locals().get("a").unwrap())); // param visible in locals()
        f.eval("b = 100").unwrap(); // write the local frame
        DebugCommand::Continue
    });
    s.eval("function f(a) do\n    b = a + 1\n    debug\n    return b\nend\nPRINT(f(41))\n").unwrap();
    assert_eq!(*seen.lock().unwrap(), vec!["3:4", "42", "41"]);
    assert_eq!(lines(&out), vec!["100"], "the debugger's assignment changed what f returned");
}

/// At top level the paused scope is the globals; locals() is empty there.
#[test]
fn top_level_eval_reads_and_writes_globals() {
    let out = Lines::default();
    let mut s = session(&out, |f: &mut dyn DebugFrame| {
        assert!(f.locals().is_empty());
        assert_eq!(eval(f, "x").as_deref(), Some("5"));
        assert!(matches!(f.globals().get("x").as_ref(), Some(Value::Int(5))));
        f.eval("x = 7").unwrap();
        DebugCommand::Continue
    });
    s.eval("x = 5\ndebug\nPRINT(x)").unwrap();
    assert_eq!(lines(&out), vec!["7"]);
}

/// return at the prompt echoes without unwinding; break must not leak into the paused loop.
#[test]
fn return_echoes_and_break_is_swallowed() {
    let out = Lines::default();
    let mut s = session(&out, |f: &mut dyn DebugFrame| {
        assert_eq!(eval(f, "return 42").as_deref(), Some("42"));
        assert_eq!(eval(f, "break"), None);
        DebugCommand::Continue
    });
    s.eval("total = 0\nloop i in [1..3] do\n    debug\n    total = total + i\nend\nPRINT(total)\n").unwrap();
    assert_eq!(lines(&out), vec!["6"], "a leaked break would have ended the loop after iteration 1");
}

/// debug inside eval'd code is a no-op; separate debug statements each fire once.
#[test]
fn debugger_does_not_reenter_itself() {
    let out = Lines::default();
    let breaks = Arc::new(Mutex::new(0));
    let b = Arc::clone(&breaks);
    let mut s = session(&out, move |f: &mut dyn DebugFrame| {
        *b.lock().unwrap() += 1;
        f.eval("debug\ny = 1").unwrap(); // must not recurse
        DebugCommand::Continue
    });
    s.eval("debug\ndebug\nPRINT(\"done\")").unwrap();
    assert_eq!(*breaks.lock().unwrap(), 2);
    assert_eq!(lines(&out), vec!["done"]);
}

fn record(breaks: &Lines, f: &dyn DebugFrame) {
    breaks.lock().unwrap().push(format!(
        "{}@{}#{}:{}:{}",
        reason(f.reason()),
        f.line(),
        f.thread_id(),
        f.thread_name(),
        f.locals().get("n").map(show).unwrap_or_else(|| "null".into())
    ));
}

/// Workers break with their own id/name/scope; the monitor watchdog remains excluded.
#[test]
fn worker_debug_breaks_but_monitor_debug_remains_a_no_op() {
    let out = Lines::default();
    let breaks = Lines::default();
    let b = Arc::clone(&breaks);
    let mut s = session(&out, move |f: &mut dyn DebugFrame| {
        record(&b, f);
        DebugCommand::Continue
    });
    s.eval("function w(n) do\n    debug\n    SLEEP(60)\n    return n\nend\nmulti r limit 1 do\n    thread a: w(1)\n    thread b: w(2)\nmonitor 25\n    debug\nend\nPRINT(r.a.value, r.b.value)\n").unwrap();
    assert_eq!(lines(&breaks), vec!["DEBUG_STATEMENT@2#1:w:1", "DEBUG_STATEMENT@2#2:w:2"]);
    assert_eq!(lines(&out), vec!["1 2"]);
}

/// Host line breakpoints apply inside workers even when the script has no debug statement.
#[test]
fn line_breakpoint_fires_inside_worker() {
    let out = Lines::default();
    let breaks = Lines::default();
    let b = Arc::clone(&breaks);
    let mut s = session(&out, move |f: &mut dyn DebugFrame| {
        record(&b, f);
        DebugCommand::Continue
    });
    s.debug_breakpoints().lock().unwrap().insert(2);
    s.eval("function w(n) do\n    x = n + 1\n    return x\nend\nmulti r do\n    thread answer: w(41)\nend\nPRINT(r.answer.value)\n").unwrap();
    assert_eq!(lines(&breaks), vec!["BREAKPOINT@2#1:w:41"]);
    assert_eq!(lines(&out), vec!["42"]);
}

/// A step armed in a worker follows that worker instead of jumping to a sibling.
#[test]
fn worker_step_stays_on_the_paused_logical_thread() {
    let out = Lines::default();
    let breaks = Lines::default();
    let b = Arc::clone(&breaks);
    let mut s = session(&out, move |f: &mut dyn DebugFrame| {
        b.lock().unwrap().push(format!("{}@{}", reason(f.reason()), f.line()));
        if f.reason() == BreakReason::DebugStatement {
            DebugCommand::StepOver
        } else {
            DebugCommand::Continue
        }
    });
    s.eval("function w(n) do\n    x = n\n    debug\n    x = x + 1\n    return x\nend\nmulti r limit 1 do\n    thread a: w(1)\n    thread b: w(10)\nend\nPRINT(r.a.value, r.b.value)\n").unwrap();
    assert_eq!(lines(&breaks), vec!["DEBUG_STATEMENT@3", "STEP@4", "DEBUG_STATEMENT@3", "STEP@4"]);
    assert_eq!(lines(&out), vec!["2 11"]);
}

/// Without a limit, sibling wb's statements interleave between wa arming stepOver and wa's next
/// statement; an unscoped step would fire on wb's very next statement.
#[test]
fn interleaved_sibling_cannot_steal_an_armed_worker_step() {
    let out = Lines::default();
    let breaks = Lines::default();
    let b = Arc::clone(&breaks);
    let mut s = session(&out, move |f: &mut dyn DebugFrame| {
        b.lock().unwrap().push(format!("{}@{}#{}:{}", reason(f.reason()), f.line(), f.thread_id(), f.thread_name()));
        if f.reason() == BreakReason::DebugStatement {
            DebugCommand::StepOver
        } else {
            DebugCommand::Continue
        }
    });
    s.eval("function wa(n) do\n    x = n\n    debug\n    x = x + 1\n    x = x + 1\n    return x\nend\nfunction wb(n) do\n    y = n\n    y = y + 1\n    y = y + 2\n    y = y + 3\n    return y\nend\nmulti r do\n    thread a: wa(1)\n    thread b: wb(100)\nend\nPRINT(r.a.value, r.b.value)\n").unwrap();
    assert_eq!(lines(&breaks), vec!["DEBUG_STATEMENT@3#1:wa", "STEP@4#1:wa"]);
    assert_eq!(lines(&out), vec!["3 106"]);
}

/// stepOver shows the returns of calls the stepped statement made — nested calls excluded.
#[test]
fn step_over_shows_returns_of_calls_made_by_the_stepped_statement_only() {
    let out = Lines::default();
    let breaks = Lines::default();
    let b = Arc::clone(&breaks);
    let mut s = session(&out, move |f: &mut dyn DebugFrame| {
        b.lock().unwrap().push(fmt(f));
        if f.reason() == BreakReason::DebugStatement || f.line() == 9 {
            DebugCommand::StepOver
        } else {
            DebugCommand::Continue
        }
    });
    s.eval("function g(n) do\n    return n * 2\nend\nfunction f(n) do\n    x = g(n)\n    return x + 1\nend\ndebug\ny = f(20)\nPRINT(y)\n").unwrap();
    assert_eq!(lines(&breaks), vec!["DEBUG_STATEMENT@8", "STEP@9", "STEP@10[f=41]"], "f's return surfaces; g's does not");
    assert_eq!(lines(&out), vec!["41"]);
}

/// stepOut shows the return value of the function being left.
#[test]
fn step_out_shows_the_return_of_the_function_being_left() {
    let out = Lines::default();
    let breaks = Lines::default();
    let b = Arc::clone(&breaks);
    let mut s = session(&out, move |f: &mut dyn DebugFrame| {
        b.lock().unwrap().push(fmt(f));
        if f.reason() == BreakReason::DebugStatement {
            DebugCommand::StepOut
        } else {
            DebugCommand::Continue
        }
    });
    s.eval("function f(n) do\n    debug\n    return n + 1\nend\nz = f(41) + 1\nPRINT(z)\n").unwrap();
    assert_eq!(lines(&breaks), vec!["DEBUG_STATEMENT@2", "STEP@6[f=42]"]);
    assert_eq!(lines(&out), vec!["43"]);
}

/// Stepping across a return statement surfaces that return at the caller-side stop.
#[test]
fn step_into_across_a_return_statement_shows_that_return() {
    let out = Lines::default();
    let breaks = Lines::default();
    let b = Arc::clone(&breaks);
    let mut s = session(&out, move |f: &mut dyn DebugFrame| {
        b.lock().unwrap().push(fmt(f));
        if f.reason() == BreakReason::DebugStatement || f.line() == 3 {
            DebugCommand::StepInto
        } else {
            DebugCommand::Continue
        }
    });
    s.eval("function f(n) do\n    debug\n    return n * 2\nend\ny = f(21)\nPRINT(y)\n").unwrap();
    assert_eq!(lines(&breaks), vec!["DEBUG_STATEMENT@2", "STEP@3", "STEP@6[f=42]"]);
    assert_eq!(lines(&out), vec!["42"]);
}

/// The all-stop rule extends to returns: a breakpoint stop drops what the step had crossed.
#[test]
fn breakpoint_stop_drops_crossed_returns() {
    let out = Lines::default();
    let breaks = Lines::default();
    let b = Arc::clone(&breaks);
    let mut s = session(&out, move |f: &mut dyn DebugFrame| {
        b.lock().unwrap().push(fmt(f));
        if f.reason() == BreakReason::DebugStatement || f.line() == 5 {
            DebugCommand::StepOver
        } else {
            DebugCommand::Continue
        }
    });
    s.debug_breakpoints().lock().unwrap().insert(6);
    s.eval("function f() do\n    return 7\nend\ndebug\nx = f()\nPRINT(x)\n").unwrap();
    assert_eq!(lines(&breaks), vec!["DEBUG_STATEMENT@4", "STEP@5", "BREAKPOINT@6"]);
    assert_eq!(lines(&out), vec!["7"]);
}

/// Returns recorded for a worker's step never include an interleaving sibling's returns.
#[test]
fn worker_step_returns_exclude_sibling_threads() {
    let out = Lines::default();
    let breaks = Lines::default();
    let b = Arc::clone(&breaks);
    let mut s = session(&out, move |f: &mut dyn DebugFrame| {
        b.lock().unwrap().push(format!("{}#{}", fmt(f), f.thread_id()));
        if f.reason() == BreakReason::DebugStatement || f.line() == 7 {
            DebugCommand::StepOver
        } else {
            DebugCommand::Continue
        }
    });
    s.eval("function inner(n) do\n    return n + 1\nend\nfunction wa(n) do\n    x = n\n    debug\n    x = inner(x)\n    return x\nend\nfunction wb(n) do\n    y = inner(n)\n    y = inner(y)\n    y = inner(y)\n    return y\nend\nmulti r do\n    thread a: wa(1)\n    thread b: wb(100)\nend\nPRINT(r.a.value, r.b.value)\n").unwrap();
    assert_eq!(lines(&breaks), vec!["DEBUG_STATEMENT@6#1", "STEP@7#1", "STEP@8[inner=2]#1"]);
    assert_eq!(lines(&out), vec!["2 103"]);
}

/// A function with no explicit return records the language's absence value {}.
#[test]
fn implicit_return_records_the_empty_object() {
    let out = Lines::default();
    let returns = Lines::default();
    let r = Arc::clone(&returns);
    let mut s = session(&out, move |f: &mut dyn DebugFrame| {
        if f.reason() == BreakReason::Step {
            for ret in f.returns() {
                r.lock().unwrap().push(format!("{}={}", ret.function, show(&ret.value)));
            }
        }
        if f.reason() == BreakReason::DebugStatement || f.line() == 4 {
            DebugCommand::StepOver
        } else {
            DebugCommand::Continue
        }
    });
    s.eval("function noop() do\nend\ndebug\nnoop()\nPRINT(\"done\")\n").unwrap();
    assert_eq!(lines(&returns), vec!["noop={}"]);
    assert_eq!(lines(&out), vec!["done"]);
}

/// quit() aborts the run as DebugQuit; the session keeps pre-abort state and stays usable.
#[test]
fn quit_aborts_the_run_but_the_session_survives() {
    let out = Lines::default();
    let mut s = session(&out, |_: &mut dyn DebugFrame| DebugCommand::Quit);
    s.eval("g = 1").unwrap();
    assert!(matches!(s.eval("g = 2\ndebug\ng = 3"), Err(EngineError::DebugQuit)));
    assert!(matches!(s.globals().get("g").as_ref(), Some(Value::Int(2))), "effects before the abort persist");
    assert_eq!(s.eval("g + 10").unwrap().map(|v| show(&v)).as_deref(), Some("12"), "the session is not poisoned");
    assert!(lines(&out).is_empty());
}

/// quit() from a worker is promoted to the whole run without poisoning the session.
#[test]
fn worker_quit_aborts_the_whole_run_and_the_session_survives() {
    let out = Lines::default();
    let mut s = session(&out, |_: &mut dyn DebugFrame| DebugCommand::Quit);
    s.eval("g = 1").unwrap();
    assert!(matches!(
        s.eval("function stop_worker() do\n    debug\n    return 1\nend\nmulti r do\n    thread stop: stop_worker()\nend\ng = 99\n"),
        Err(EngineError::DebugQuit)
    ));
    assert!(matches!(s.globals().get("g").as_ref(), Some(Value::Int(1))), "nothing after the aborted multi ran");
    assert_eq!(s.eval("g + 1").unwrap().map(|v| show(&v)).as_deref(), Some("2"));
}

// ---- 0.23.0: stepping, call stack, line breakpoints --------------------------------------------

const STEP_SRC: &str = "function inner(n) do\n    x = n * 2\n    return x\nend\na = 1\ndebug\nb = inner(a)\nc = b + 1\nPRINT(c)\n";

type Plan = Vec<Box<dyn FnMut(&mut dyn DebugFrame) -> DebugCommand + Send>>;

/// A scripted handler: records `reason@line` per break and replays queued commands.
struct Steps {
    breaks: Lines,
    plan: Plan,
    at: usize,
}

impl Steps {
    fn new(plan: Plan) -> (Steps, Lines) {
        let breaks = Lines::default();
        (Steps { breaks: Arc::clone(&breaks), plan, at: 0 }, breaks)
    }
}

impl DebugHandler for Steps {
    fn on_break(&mut self, frame: &mut dyn DebugFrame) -> BreakReply {
        self.breaks.lock().unwrap().push(format!("{}@{}", reason(frame.reason()), frame.line()));
        let cmd = match self.plan.get_mut(self.at) {
            Some(step) => step(frame),
            None => DebugCommand::Continue,
        };
        self.at += 1;
        BreakReply::Resume(cmd)
    }
}

/// :n — pause at the next statement at the same depth; the call inside runs unpaused.
#[test]
fn step_over_skips_into_called_functions() {
    let out = Lines::default();
    let (steps, breaks) = Steps::new(vec![
        Box::new(|_| DebugCommand::StepOver),
        Box::new(|f| {
            assert_eq!(f.statement_text(), "b = inner(a)");
            DebugCommand::StepOver
        }),
        Box::new(|_| DebugCommand::Continue),
    ]);
    session(&out, steps).eval(STEP_SRC).unwrap();
    assert_eq!(lines(&breaks), vec!["DEBUG_STATEMENT@6", "STEP@7", "STEP@8"]);
    assert_eq!(lines(&out), vec!["3"]);
}

/// :s into the call, :where inside it, :r back out to the caller's next statement.
#[test]
fn step_into_sees_the_call_stack_and_step_out_returns() {
    let out = Lines::default();
    let (steps, breaks) = Steps::new(vec![
        Box::new(|_| DebugCommand::StepInto), // debug@6 -> next statement anywhere
        Box::new(|_| DebugCommand::StepInto), // 7: b = inner(a) -> into inner
        Box::new(|f| {
            // 2: x = n * 2 (inside inner)
            assert_eq!(
                f.call_stack(),
                vec![DebugCallSite { function: "inner".into(), source_id: "<memory>".into(), line: 7, column: 4 }]
            );
            assert!(matches!(f.locals().get("n").as_ref(), Some(Value::Int(1))));
            DebugCommand::StepOut
        }),
        Box::new(|f| {
            assert!(f.call_stack().is_empty()); // 8: back at top level
            DebugCommand::Continue
        }),
    ]);
    session(&out, steps).eval(STEP_SRC).unwrap();
    assert_eq!(lines(&breaks), vec!["DEBUG_STATEMENT@6", "STEP@7", "STEP@2", "STEP@8"]);
    assert_eq!(lines(&out), vec!["3"]);
}

/// A line breakpoint fires each time the line executes — loop iterations included.
#[test]
fn line_breakpoint_fires_per_iteration() {
    let out = Lines::default();
    let seen = Lines::default();
    let s2 = Arc::clone(&seen);
    let mut s = session(&out, move |f: &mut dyn DebugFrame| {
        s2.lock().unwrap().push(eval(f, "i").unwrap());
        DebugCommand::Continue
    });
    s.debug_breakpoints().lock().unwrap().insert(6);
    s.eval("function bump(n) do\n    return n + 1\nend\ntotal = 0\nloop i in [1..3] do\n    total = total + bump(i)\nend\nPRINT(total)\n").unwrap();
    assert_eq!(lines(&seen), vec!["1", "2", "3"]);
    assert_eq!(lines(&out), vec!["9"]);
}

/// A block statement pauses before executing as a whole; its text is sliced to one line.
#[test]
fn block_statement_text_is_sliced() {
    let out = Lines::default();
    let text = Lines::default();
    let t = Arc::clone(&text);
    let (steps, breaks) = Steps::new(vec![
        Box::new(|_| DebugCommand::StepOver),
        Box::new(move |f| {
            t.lock().unwrap().push(f.statement_text());
            DebugCommand::Continue
        }),
    ]);
    session(&out, steps).eval("debug\nloop i in [1..2] do\n    x = i\nend\n").unwrap();
    assert_eq!(lines(&breaks), vec!["DEBUG_STATEMENT@1", "STEP@2"]);
    assert_eq!(lines(&text), vec!["loop i in [1..2] do …"]);
}

/// Java `sourceTextIsTheSourceThePausedStatementIsIn` (0.49.0): the source text is the snippet
/// the paused statement is in — not the one that called it — as it was given, Hangul and an emoji
/// included.
#[test]
fn source_text_is_the_source_the_paused_statement_is_in() {
    let out = Lines::default();
    let texts = Lines::default();
    let t = Arc::clone(&texts);
    let mut s = session(&out, move |f: &mut dyn DebugFrame| {
        t.lock().unwrap().push(f.source_text());
        DebugCommand::Continue
    });
    let defined = "// 두 배 😀\nfunction f() do\n    debug\n    return 1\nend\n";
    let calling = "debug\nf()";
    s.eval(defined).unwrap();
    s.eval(calling).unwrap();
    assert_eq!(lines(&texts), vec![calling.to_string(), defined.to_string()]);
}

/// A step armed when a run ends must not leak a break into the next snippet.
#[test]
fn armed_step_does_not_leak_into_the_next_run() {
    let out = Lines::default();
    let (steps, breaks) = Steps::new(vec![Box::new(|_| DebugCommand::StepOver)]); // debug is the last statement
    let mut s = session(&out, steps);
    s.eval("x = 1\ndebug").unwrap();
    s.eval("y = 2\nPRINT(y)").unwrap();
    assert_eq!(lines(&breaks), vec!["DEBUG_STATEMENT@2"], "no STEP break in the second snippet");
    assert_eq!(lines(&out), vec!["2"]);
}

/// Script errors inside eval leave the paused run intact — the handler sees the error.
#[test]
fn eval_errors_surface_to_the_handler_and_the_run_continues() {
    let out = Lines::default();
    let mut s = session(&out, |f: &mut dyn DebugFrame| {
        assert!(matches!(f.eval("1 / 0"), Err(EvalError::Runtime(_))));
        assert!(matches!(f.eval("if then"), Err(EvalError::Syntax(_))));
        DebugCommand::Continue
    });
    s.eval("debug\nPRINT(\"alive\")").unwrap();
    assert_eq!(lines(&out), vec!["alive"]);
}

// ---- Rust-only host API: asynchronous replies, entry pause, evaluation limits ------------------

/// A handler answering later (the wasm playground's shape) keeps the baton until the host
/// completes the future, then the command applies.
#[test]
fn a_later_reply_resumes_with_the_hosts_command() {
    struct Later {
        breaks: Lines,
    }
    impl DebugHandler for Later {
        fn on_break(&mut self, frame: &mut dyn DebugFrame) -> BreakReply {
            self.breaks.lock().unwrap().push(format!("{}@{}", reason(frame.reason()), frame.line()));
            let cmd = if frame.reason() == BreakReason::DebugStatement { DebugCommand::StepOver } else { DebugCommand::Continue };
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(5));
                let _ = tx.send(cmd);
            });
            let fut: HostFuture<DebugCommand> = Box::pin(ChannelFuture(Mutex::new(rx)));
            BreakReply::Later(fut)
        }
    }
    struct ChannelFuture(Mutex<std::sync::mpsc::Receiver<DebugCommand>>);
    impl std::future::Future for ChannelFuture {
        type Output = DebugCommand;
        fn poll(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<DebugCommand> {
            match self.0.lock().unwrap().try_recv() {
                Ok(c) => std::task::Poll::Ready(c),
                Err(_) => {
                    // a crude host: ask to be polled again shortly
                    let w = cx.waker().clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                        w.wake();
                    });
                    std::task::Poll::Pending
                }
            }
        }
    }
    let out = Lines::default();
    let breaks = Lines::default();
    let mut s = session(&out, Later { breaks: Arc::clone(&breaks) });
    s.eval("x = 1\ndebug\nx = x + 1\nPRINT(x)\n").unwrap();
    assert_eq!(lines(&breaks), vec!["DEBUG_STATEMENT@2", "STEP@3"]);
    assert_eq!(lines(&out), vec!["2"]);
}

/// A worker paused with a `Later` reply holds the baton until the host answers: no sibling runs
/// meanwhile (the all-stop freeze), and the interleaving afterwards is the unpaused one.
#[test]
fn a_later_reply_in_a_worker_freezes_its_siblings() {
    struct Later {
        out: Lines,
        seen_while_paused: Lines,
    }
    struct Delayed {
        at: std::time::Instant,
        out: Lines,
        seen: Lines,
    }
    impl std::future::Future for Delayed {
        type Output = DebugCommand;
        fn poll(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<DebugCommand> {
            if self.at.elapsed() >= std::time::Duration::from_millis(40) {
                // the host answers: nothing may have run while the worker was paused
                self.seen.lock().unwrap().extend(self.out.lock().unwrap().iter().cloned());
                return std::task::Poll::Ready(DebugCommand::Continue);
            }
            let w = cx.waker().clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(5));
                w.wake();
            });
            std::task::Poll::Pending
        }
    }
    impl DebugHandler for Later {
        fn on_break(&mut self, frame: &mut dyn DebugFrame) -> BreakReply {
            assert_eq!((frame.thread_id(), frame.thread_name()), (1, "wa"));
            let fut: HostFuture<DebugCommand> = Box::pin(Delayed {
                at: std::time::Instant::now(),
                out: Arc::clone(&self.out),
                seen: Arc::clone(&self.seen_while_paused),
            });
            BreakReply::Later(fut)
        }
    }
    let out = Lines::default();
    let seen = Lines::default();
    let mut s = session(&out, Later { out: Arc::clone(&out), seen_while_paused: Arc::clone(&seen) });
    s.eval("function wa() do\n    debug\n    PRINT(\"a after\")\n    return 1\nend\nfunction wb() do\n    PRINT(\"b1\")\n    PRINT(\"b2\")\n    PRINT(\"b3\")\n    return 2\nend\nmulti r do\n    thread a: wa()\n    thread b: wb()\nend\nPRINT(r.a.value, r.b.value)\n").unwrap();
    assert!(lines(&seen).is_empty(), "a sibling ran during the pause: {:?}", lines(&seen));
    assert_eq!(lines(&out), vec!["b1", "a after", "b2", "b3", "1 2"]);
}

/// pause_at_entry (0.31.0) stops before the first root statement; without a handler it is ignored.
#[test]
fn pause_at_entry_stops_before_the_first_statement() {
    let out = Lines::default();
    let (steps, breaks) = Steps::new(vec![Box::new(|_| DebugCommand::Continue)]);
    let mut s = session(&out, steps);
    s.eval_with("function f() do\n    return 1\nend\nPRINT(f())\n", true).unwrap();
    s.eval_with("PRINT(2)\n", false).unwrap();
    assert_eq!(lines(&breaks), vec!["STEP@1"]);
    assert_eq!(lines(&out), vec!["1", "2"]);
    let mut plain = Engine::new().session(&Obj::new(), sink(&out), sink(&out));
    plain.eval_with("PRINT(3)\n", true).unwrap();
    assert_eq!(lines(&out), vec!["1", "2", "3"]);
}

/// Evaluated code is frozen-world code: a `multi` that would start a thread or a monitor is
/// rejected there, after its `limit` and setup phase ran (Java would let the world advance and run
/// them); its monitor's interval literal is checked before the setup, as the jar does (spec
/// v0.37.0); one with neither runs as in the jar. Hidden keywords and ignored functions still
/// apply at run time.
#[test]
fn eval_limits_inside_a_break() {
    let out = Lines::default();
    let results = Lines::default();
    let r = Arc::clone(&results);
    let mut e = Engine::new();
    e.set_hidden_keywords(["loop"]).set_ignored_functions(["ENV"]);
    let mut s = e.session(&Obj::new(), sink(&out), sink(&out));
    s.set_debug_handler(Some(Box::new(move |f: &mut dyn DebugFrame| {
        for src in [
            "multi do\nend",
            "multi r do\n    k = 1\nend\nr",
            "multi limit 0 do\nend",
            "multi do\n    PRINT(\"setup\")\n    thread a: ABS(-1)\nend",
            "multi m do\n    PRINT(\"setup\")\nmonitor 10\n    PRINT(\"tick\")\nend",
            "multi m do\n    PRINT(\"setup\")\nmonitor 9007199254740992\n    PRINT(\"tick\")\nend",
            "loop true do\nend",
            "ENV(\"HOME\")",
            "SLEEP(1)\n2",
        ] {
            r.lock().unwrap().push(match f.eval(src) {
                Ok(v) => format!("ok {}", v.map(|v| show(&v)).unwrap_or_default()),
                Err(EvalError::Runtime(e)) => e.positioned(),
                Err(EvalError::Syntax(e)) => e.message,
            });
        }
        DebugCommand::Continue
    })));
    s.eval("debug\n").unwrap();
    assert_eq!(
        lines(&results),
        vec![
            "ok ",
            "ok {}",
            "Runtime Error at line 1:13: multi limit must be a positive integer",
            "Runtime Error at line 1:1: multi cannot run while the program is paused in the debugger",
            "Runtime Error at line 1:1: multi cannot run while the program is paused in the debugger",
            // the interval is checked at multi entry: the setup does not run
            "Runtime Error at line 3:1: Integer literal out of range: 9007199254740992 is larger than 9,007,199,254,740,991",
            "Runtime Error at line 1:1: 'loop' is not available in this environment",
            "Runtime Error at line 1:1: 'ENV' is not available in this environment",
            "ok 2",
        ]
    );
    // the multi whose interval is out of range is refused before its setup
    assert_eq!(lines(&out), vec!["setup", "setup"], "the setup phases ran before the rejection");
    assert!(matches!(s.globals().get("r").as_ref(), Some(Value::Object(o)) if o.is_empty()), "the empty collection was assigned");
}

/// Module breakpoints are scoped to the module's source id.
#[test]
fn module_breakpoints_use_the_module_source_id() {
    use propertee_core::module::{ModuleRequest, ModuleSource, ResolveError};
    let resolver = |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        Ok(Some(ModuleSource {
            module_id: req.module_id.clone(),
            version: None,
            source_id: "lib.tee".into(),
            source: "function f(n) do\n    x = n + 1\n    return x\nend\n".into(),
        }))
    };
    let out = Lines::default();
    let breaks = Lines::default();
    let b = Arc::clone(&breaks);
    let mut e = Engine::new();
    e.set_source_id("entry.tee").set_module_resolver(Some(Arc::new(resolver)));
    let mut s = e.session(&Obj::new(), sink(&out), sink(&out));
    s.set_debug_handler(Some(Box::new(move |f: &mut dyn DebugFrame| {
        b.lock().unwrap().push(format!("{}:{}:{}", reason(f.reason()), f.source_id(), f.line()));
        DebugCommand::Continue
    })));
    s.debug_breakpoints_for("lib.tee").lock().unwrap().insert(2);
    s.debug_breakpoints().lock().unwrap().insert(2); // entry line 2 too
    s.eval("import lib as l\nPRINT(l::f(1))\n").unwrap();
    assert_eq!(lines(&breaks), vec!["BREAKPOINT:entry.tee:2", "BREAKPOINT:lib.tee:2"]);
    assert_eq!(lines(&out), vec!["2"]);
}

/// A call into an imported module runs in the module's own context, whose frames start empty
/// (Java `ExecContext.forModule`): a step records the module function's return at depth 0 there,
/// however deep its caller is, while calls inside the module or the entry count their own frames.
/// The stops are the jar's (`:n` until the third stop, then `:c`).
#[test]
fn steps_record_returns_of_module_calls_in_the_modules_own_context() {
    use propertee_core::module::{ModuleRequest, ModuleSource, ResolveError};
    let resolver = |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        Ok(Some(ModuleSource {
            module_id: req.module_id.clone(),
            version: None,
            source_id: "mod3.tee".into(),
            source: "function helper(a) do\n  return a * 3\nend\nfunction mf(a) do\n  b = helper(a)\n  return b\nend\n".into(),
        }))
    };
    let run = |src: &str| {
        let out = Lines::default();
        let breaks = Lines::default();
        let b = Arc::clone(&breaks);
        let mut e = Engine::new();
        e.set_module_resolver(Some(Arc::new(resolver)));
        let mut s = e.session(&Obj::new(), sink(&out), sink(&out));
        s.set_debug_handler(Some(Box::new(move |f: &mut dyn DebugFrame| {
            let mut b = b.lock().unwrap();
            b.push(format!("{}:{}", f.source_id(), fmt(f)));
            if b.len() <= 3 {
                DebugCommand::StepOver
            } else {
                DebugCommand::Continue
            }
        })));
        s.eval(src).unwrap();
        (lines(&breaks), lines(&out))
    };
    // g -> h -> mod::mf -> helper, stepped over from the top level: mf's return lands at depth 0
    // of its module context; h (entry, depth 1) and helper (module, depth 1) are not recorded
    let (breaks, out) = run("import mod3 as mod\nfunction h(x) do\n  return mod::mf(x)\nend\nfunction g(x) do\n  return h(x) + 1\nend\ndebug\ny = g(3)\nPRINT(y)\n");
    assert_eq!(breaks, vec!["<memory>:DEBUG_STATEMENT@8", "<memory>:STEP@9", "<memory>:STEP@10[mf=9,g=10]"]);
    assert_eq!(out, vec!["10"]);
    // armed at depth 1 inside g: the module's own depth 1 stops the step inside mf, and a step
    // over helper there records its return (module depth 1)
    let (breaks, out) = run("import mod3 as mod\nfunction g(x) do\n  debug\n  a = mod::mf(x)\n  b = mod::helper(a)\n  return a + b\nend\ny = g(3)\nPRINT(y)\n");
    assert_eq!(breaks, vec!["<memory>:DEBUG_STATEMENT@3", "<memory>:STEP@4", "mod3.tee:STEP@5", "mod3.tee:STEP@6[helper=9]"]);
    assert_eq!(out, vec!["36"]);
}
