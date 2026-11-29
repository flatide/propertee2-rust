//! The call depth limit (Java `interp/CallDepthTest`, 0.47.0: script function calls nest 64 deep)
//! and the native stack behind it. The count is Java's: it goes on into an imported function and
//! into a `multi` worker, and the handler of `on error` starts at 0. The stack guards have no
//! Java counterpart (Java overflows its stack): with a limit a host raised, or a stack too small
//! for the limit, the same error — naming the depth reached — replaces the overflow.

#![cfg(not(target_arch = "wasm32"))]

use propertee_core::interp::{DEFAULT_MAX_CALL_DEPTH, MAX_CALL_DEPTH};
use propertee_core::value::Obj;
use propertee_core::Engine;

/// Java `CallDepthTest.LIMIT`.
const LIMIT: &str = "Function calls exceeded maximum depth (64). Check for a function that calls itself without end.";

/// Java `CallDepthTest.DOWN`.
const DOWN: &str = "function down(n, max) do\n    if n >= max then return n end\n    return down(n + 1, max)\nend\n";

/// The error of a run that a stack guard stopped at depth `n`.
fn limit_at(n: u32) -> String {
    format!("Function calls exceeded maximum depth ({n}). Check for a function that calls itself without end.")
}

/// The recursion shapes the stack probe measures (per-level native stack differs with the
/// statement/expression nesting around the recursive call).
fn shape(name: &str) -> &'static str {
    match name {
        "direct" => "function f(n) do\n    if n == 0 then return 0 end\n    return f(n - 1)\nend\n",
        "binary" => "function f(n) do\n    if n == 0 then return 0 end\n    return 1 + f(n - 1)\nend\n",
        "assign" => "function f(n) do\n    if n == 0 then return 0 end\n    x = f(n - 1)\n    return x + 1\nend\n",
        "nested" => "function f(n) do\n    if n == 0 then return 0 end\n    loop i in [1] do\n        if true then\n            x = {\"a\": [f(n - 1)]}\n        end\n    end\n    return x.a.1 + 1\nend\n",
        "arg" => "function g(x) do return x end\nfunction f(n) do\n    if n == 0 then return 0 end\n    return g(g(f(n - 1))) + 1\nend\n",
        "cond" => "function f(n) do\n    if n == 0 then return 0 end\n    if f(n - 1) >= 0 then return n end\n    return 0\nend\n",
        _ => unreachable!(),
    }
}

fn run(engine: &Engine, src: &str) -> String {
    engine.run(src, &Obj::new()).expect("run")
}

#[test]
fn calls_nest_sixty_four_deep() {
    assert_eq!(MAX_CALL_DEPTH, 64);
    assert_eq!(DEFAULT_MAX_CALL_DEPTH, MAX_CALL_DEPTH);
    assert_eq!(run(&Engine::new(), &format!("{DOWN}PRINT(down(1, 64))\n")), "64\n");
}

#[test]
fn the_sixty_fifth_is_a_runtime_error_at_its_call() {
    assert_eq!(
        run(&Engine::new(), &format!("{DOWN}PRINT(down(1, 65))\n")),
        format!("Runtime error: Runtime Error at line 3:12: {LIMIT}\n")
    );
}

/// The depth is counted, not used up: calls that returned no longer count.
#[test]
fn calls_one_after_another_do_not_add_up() {
    let src = format!("{DOWN}total = 0\nloop i in [1, 2, 3, 4] do\n    total = total + down(1, 50)\nend\nPRINT(total)\n");
    assert_eq!(run(&Engine::new(), &src), "200\n");
}

#[test]
fn the_handler_runs_after_the_limit_and_can_call_functions() {
    let src = "on error do\n    PRINT(\"handler:\", down(1, 64))\nend\nfunction down(n, max) do\n    if n >= max then return n end\n    return down(n + 1, max)\nend\ndown(1, 1000)\n";
    assert_eq!(run(&Engine::new(), src), format!("Runtime error: Runtime Error at line 6:12: {LIMIT}\nhandler: 64\n"));
}

/// A worker that calls itself without end is that thread's error at 64, and the worker beside
/// it finishes (in Java such a worker grew on the heap until it was full).
#[test]
fn a_worker_that_calls_itself_without_end_is_that_threads_error() {
    let src = "function down(n) do\n    next = n + 1\n    return down(next)\nend\nfunction count(n) do\n    i = 0\n    loop i < n infinite do\n        i = i + 1\n    end\n    return i\nend\nmulti r do\n    thread a: down(1)\n    thread b: count(5000)\nend\nPRINT(r.a.status, r.a.value)\nPRINT(r.b.status, r.b.value)\n";
    let error = format!("Runtime Error at line 3:12: {LIMIT}");
    assert_eq!(run(&Engine::new(), src), format!("[THREAD ERROR] {error}\nerror {error}\ndone 5000\n"));
}

/// A worker starts at the depth of the block that started it, so a function cannot go deeper by
/// starting itself as a thread.
#[test]
fn a_worker_goes_on_from_the_depth_of_its_multi_block() {
    let src = "function chain(n) do\n    multi r do\n        thread next: chain(n + 1)\n    end\n    if r.next.ok then return r.next.value end\n    return n\nend\nPRINT(chain(1))\n";
    assert_eq!(run(&Engine::new(), src), format!("[THREAD ERROR] Runtime Error at line 3:22: {LIMIT}\n64\n"));
}

/// A call into a module goes on from the caller's depth.
#[test]
fn a_module_call_goes_on_from_the_callers_depth() {
    use propertee_core::module::{ModuleRequest, ModuleSource, ResolveError};
    use std::sync::Arc;
    let resolver = |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        Ok(Some(ModuleSource {
            module_id: req.module_id.clone(),
            version: req.version,
            source_id: format!("module:{}", req.display_name()),
            source: DOWN.into(),
        }))
    };
    let mut engine = Engine::new();
    engine.set_module_resolver(Some(Arc::new(resolver)));
    assert_eq!(run(&engine, "import util.deep as deep\nPRINT(deep::down(1, 64))\n"), "64\n");
    assert_eq!(
        run(&engine, "import util.deep as deep\nfunction wrap() do\n    return deep::down(1, 64)\nend\nPRINT(wrap())\n"),
        format!("Runtime error: Runtime Error at module:util.deep line 3:12: {LIMIT}\n")
    );
}

/// The loop limit and this one are separate: a loop may call a function as often as it likes.
#[test]
fn a_loop_of_calls_is_not_nesting() {
    let mut props = Obj::new();
    props.insert("i", propertee_core::Value::Int(0));
    let src = "function one() do return 1 end\ntotal = 0\nloop i < 1000 do\n    total = total + one()\n    i = total\nend\nPRINT(total)\n";
    assert_eq!(Engine::new().run(src, &props).expect("run"), "1000\n");
}

/// Every recursion shape reaches the limit: f(63) .. f(0) is exactly 64 nested calls.
#[test]
fn every_shape_reaches_the_limit() {
    let engine = Engine::new();
    for (name, expected) in
        [("direct", "0"), ("binary", "63"), ("assign", "63"), ("nested", "63"), ("arg", "63"), ("cond", "63")]
    {
        let out = run(&engine, &format!("{}PRINT(f(63))\n", shape(name)));
        assert_eq!(out, format!("{expected}\n"), "shape {name}");
    }
    // the 65th nested call fails at its call site
    let out = run(&engine, &format!("{}PRINT(\"start\")\nPRINT(f(64))\nPRINT(\"never\")\n", shape("binary")));
    assert_eq!(out, format!("start\nRuntime error: Runtime Error at line 3:16: {LIMIT}\n"));
}

/// A host may change the limit (leaving the reference's behaviour): the error names the limit in
/// effect, and the default stack holds 5,000 levels of every shape in debug and release builds.
#[test]
fn the_limit_is_configurable() {
    let mut engine = Engine::new();
    engine.set_max_call_depth(10);
    assert_eq!(run(&engine, &format!("{}PRINT(f(9))\n", shape("binary"))), "9\n");
    assert_eq!(
        run(&engine, &format!("{}PRINT(f(10))\n", shape("binary"))),
        format!("Runtime error: Runtime Error at line 3:16: {}\n", limit_at(10))
    );
    engine.set_max_call_depth(5_000);
    for (name, expected) in
        [("direct", "0"), ("binary", "4999"), ("assign", "4999"), ("nested", "4999"), ("arg", "4999"), ("cond", "4999")]
    {
        let out = run(&engine, &format!("{}PRINT(f(4999))\n", shape(name)));
        assert_eq!(out, format!("{expected}\n"), "shape {name}");
    }
}

#[test]
fn a_small_stack_fails_with_the_depth_error_instead_of_overflowing() {
    let mut engine = Engine::new();
    engine.set_stack_size(4 * 1024 * 1024).set_max_call_depth(1_000_000);
    let out = run(&engine, &format!("{}PRINT(f(100000))\n", shape("nested")));
    assert!(out.starts_with("Runtime error: Runtime Error at line 5:24: Function calls exceeded maximum depth ("), "{out}");
    assert!(out.ends_with("). Check for a function that calls itself without end.\n"), "{out}");
}

/// A recursive call nested in `k` blocks per level (the heaviest kind of level: the stack guard,
/// not the count, stops it).
fn blocks(k: usize) -> String {
    format!(
        "function f(n) do\n    if n == 0 then return 0 end\n{}    x = f(n - 1)\n{}    return x + 1\nend\n",
        "    if true then\n".repeat(k),
        "    end\n".repeat(k)
    )
}

/// The depth N of a `Function calls exceeded maximum depth (N). …` error at `at` (`line:col`).
fn depth_error(r: Result<propertee_core::Outcome, propertee_core::EngineError>, at: &str) -> u32 {
    let e = match r {
        Err(propertee_core::EngineError::Runtime(e)) => e.positioned(),
        other => panic!("expected the depth error, got {other:?}"),
    };
    depth_of(e.strip_prefix(&format!("Runtime Error at line {at}: ")).unwrap_or_else(|| panic!("{e}")))
}

/// The depth N of the message `Function calls exceeded maximum depth (N). …`.
fn depth_of(message: &str) -> u32 {
    message
        .strip_prefix("Function calls exceeded maximum depth (")
        .and_then(|rest| rest.strip_suffix("). Check for a function that calls itself without end."))
        .unwrap_or_else(|| panic!("{message}"))
        .parse()
        .unwrap()
}

fn quiet() -> propertee_core::interp::Sink {
    Box::new(|_: &str| {})
}

/// Poll `exec` to completion on this thread.
fn poll_to_end(mut exec: propertee_core::interp::Execution) -> Result<propertee_core::Outcome, propertee_core::EngineError> {
    use propertee_core::coop::Step;
    loop {
        match exec.poll() {
            Step::Done => return exec.finish(),
            Step::Sleep(_) | Step::WaitHost => std::thread::sleep(std::time::Duration::from_millis(1)),
        }
    }
}

/// The poll-driven entry points have no stack guard natively unless the embedder gives the run a
/// stack budget (`Execution::set_stack_budget`): then a recursion that the count alone would let
/// overflow this thread's stack ends with the positioned depth error, whether the run is polled or
/// a session snippet; `block_on` (which drives the run on the engine's dedicated thread, guarded
/// anyway) applies the budget too. The budget ends with each poll.
#[test]
fn a_stack_budget_guards_the_poll_driven_entry_points() {
    assert_eq!(propertee_core::interp::DEFAULT_POLL_STACK_BUDGET, 0, "opt-in natively");
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            let mut engine = Engine::new();
            engine.set_max_call_depth(1_000_000);
            let src = format!("{}PRINT(f(100000))\n", blocks(40));
            // polled: 16 MiB of thread stack, 6 MiB of budget
            let mut exec = engine.start(&src, &Obj::new(), quiet(), quiet()).unwrap();
            exec.set_stack_budget(6 << 20);
            let polled = depth_error(poll_to_end(exec), "43:9");
            assert!(polled > 1 && polled < 100_000, "{polled}");
            // block_on, and a smaller budget stops it earlier
            let mut exec = engine.start(&src, &Obj::new(), quiet(), quiet()).unwrap();
            exec.set_stack_budget(3 << 20);
            let driven = depth_error(exec.block_on(), "43:9");
            assert!(driven < polled, "{driven} < {polled}");
            // a session snippet
            let mut session = engine.session(&Obj::new(), quiet(), quiet());
            let mut eval = session.start_eval(&src, false).unwrap();
            eval.set_stack_budget(6 << 20);
            let snippet = loop {
                match eval.poll() {
                    propertee_core::coop::Step::Done => break eval.finish(),
                    _ => std::thread::sleep(std::time::Duration::from_millis(1)),
                }
            };
            match snippet {
                Err(propertee_core::EngineError::Runtime(e)) => {
                    assert_eq!(e.positioned(), format!("Runtime Error at line 43:9: {}", limit_at(polled)))
                }
                other => panic!("{other:?}"),
            }
            // the budget ended with its polls: the same thread runs deeper without one
            let deep = format!("{}PRINT(f(1000))\n", shape("binary"));
            let out = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let o = std::sync::Arc::clone(&out);
            let exec = engine.start(&deep, &Obj::new(), Box::new(move |l: &str| o.lock().unwrap().push(l.to_string())), quiet()).unwrap();
            poll_to_end(exec).unwrap();
            assert_eq!(*out.lock().unwrap(), vec!["1000".to_string()]);
        })
        .unwrap()
        .join()
        .unwrap();
}

/// `Engine::set_stack_size` accepts 4 MiB or more (a smaller value is raised): the dedicated
/// thread's guard keeps 2 MiB in reserve, which a debugger evaluating a maximally nested snippet
/// at the deepest reachable call needs in a debug build (with 2 MiB the reserve was 1 MiB and
/// the thread overflowed). The jar's REPL prints 1 for `LEN(y)` and 3 for the run here.
#[test]
fn a_small_stack_keeps_room_for_the_debugger_at_the_deepest_call() {
    use propertee_core::interp::{DebugCommand, DebugFrame};
    use std::sync::{Arc, Mutex};
    let script = |d: u32| {
        format!(
            "function f(n) do\n{}if n == 0 then\ndebug\nreturn 0\nend\nx = f(n - 1)\n{}return x + 1\nend\nPRINT(f({d}))\n",
            "if true then\n".repeat(125),
            "end\n".repeat(125)
        )
    };
    let mut engine = Engine::new();
    engine.set_stack_size(2 << 20).set_max_call_depth(1_000_000);
    // the deepest reachable call with a debugger attached
    let mut probe = engine.session(&Obj::new(), quiet(), quiet());
    probe.set_debug_handler(Some(Box::new(|_: &mut dyn DebugFrame| DebugCommand::Continue)));
    let max = match probe.eval(&script(100_000)) {
        Err(propertee_core::EngineError::Runtime(e)) => depth_of(&e.message),
        other => panic!("{other:?}"),
    };
    assert!(max >= 2, "{max}");
    let snippet = format!("y = {}1{}", "[".repeat(130), "]".repeat(130));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = Arc::clone(&seen);
    let out = Arc::new(Mutex::new(Vec::new()));
    let o = Arc::clone(&out);
    let mut session = engine.session(&Obj::new(), Box::new(move |l: &str| o.lock().unwrap().push(l.to_string())), quiet());
    session.set_debug_handler(Some(Box::new(move |f: &mut dyn DebugFrame| {
        let mut s = s.lock().unwrap();
        s.push(format!("{:?}", f.eval(&snippet).map(|v| v.is_some())));
        s.push(format!("{:?}", f.eval("LEN(y)").map(|v| v.map(|v| propertee_core::value::format::display(&v).unwrap()))));
        DebugCommand::Continue
    })));
    session.eval(&script(max - 1)).unwrap();
    assert_eq!(*seen.lock().unwrap(), vec!["Ok(false)".to_string(), "Ok(Some(\"1\"))".to_string()]);
    assert_eq!(*out.lock().unwrap(), vec![(max - 1).to_string()]);
}
