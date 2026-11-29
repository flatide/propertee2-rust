//! `Execution::block_on` runs the script on the engine's dedicated thread, with its stack guard,
//! as `Engine::execute` does: called from a thread whose own stack could never hold the recursion
//! (with a call depth limit a host raised to 5,000, a 2 MiB thread overflowed near depth 1,000
//! and aborted the whole process), it returns the positioned depth error. Polling the same run
//! on that thread needs a stack budget.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::Step;
use propertee_core::interp::{Execution, Sink};
use propertee_core::value::Obj;
use propertee_core::{Engine, EngineError, Outcome};

const BINARY: &str = "function f(n) do\n    if n == 0 then return 0 end\n    return 1 + f(n - 1)\nend\n";

/// A recursive call nested in 40 blocks per level: the stack guard, not the count, stops it.
fn blocks40() -> String {
    format!(
        "function f(n) do\n    if n == 0 then return 0 end\n{}    x = f(n - 1)\n{}    return x + 1\nend\n",
        "    if true then\n".repeat(40),
        "    end\n".repeat(40)
    )
}

fn quiet() -> Sink {
    Box::new(|_: &str| {})
}

fn on_small_thread(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(2 << 20).spawn(f).unwrap().join().unwrap();
}

/// `Runtime Error at line L:C: Function calls exceeded maximum depth (N). …` → N.
fn depth_error(r: Result<Outcome, EngineError>, at: &str) -> u32 {
    let e = match r {
        Err(EngineError::Runtime(e)) => e.positioned(),
        other => panic!("expected the depth error, got {other:?}"),
    };
    let prefix = format!("Runtime Error at line {at}: Function calls exceeded maximum depth (");
    e.strip_prefix(&prefix)
        .and_then(|rest| rest.strip_suffix("). Check for a function that calls itself without end."))
        .unwrap_or_else(|| panic!("{e}"))
        .parse()
        .unwrap()
}

/// An engine whose host raised the call depth limit to `depth`.
fn engine_with_depth(depth: u32) -> Engine {
    let mut engine = Engine::new();
    engine.set_max_call_depth(depth);
    engine
}

#[test]
fn block_on_from_a_small_thread_ends_with_the_depth_error() {
    on_small_thread(|| {
        // the count stops it: 5,000 levels need far more than this thread's 2 MiB
        let exec = engine_with_depth(5_000).start(&format!("{BINARY}PRINT(f(5000))\n"), &Obj::new(), quiet(), quiet()).unwrap();
        assert_eq!(depth_error(exec.block_on(), "3:16"), 5000);
        // the dedicated thread's guard stops it
        let engine = engine_with_depth(1_000_000);
        let exec = engine.start(&format!("{}PRINT(f(100000))\n", blocks40()), &Obj::new(), quiet(), quiet()).unwrap();
        let n = depth_error(exec.block_on(), "43:9");
        assert!(n > 1 && n < 100_000, "{n}");
    });
}

/// `block_on` drives on another thread, but the run's results come back as before: output, the
/// outcome, and an abort through the handle.
#[test]
fn block_on_keeps_its_results() {
    use std::sync::{Arc, Mutex};
    let out = Arc::new(Mutex::new(Vec::new()));
    let o = Arc::clone(&out);
    let sink: Sink = Box::new(move |l: &str| o.lock().unwrap().push(l.to_string()));
    let exec = Engine::new().start("PRINT(1 + 1)\nresult = 7\n", &Obj::new(), sink, quiet()).unwrap();
    let outcome = exec.block_on().unwrap();
    assert_eq!(*out.lock().unwrap(), ["2"]);
    assert_eq!(propertee_core::value::format::display(&outcome.result().unwrap()).unwrap(), "7");
    let exec = Engine::new().start("loop true infinite do\nend\n", &Obj::new(), quiet(), quiet()).unwrap();
    let abort = exec.abort_handle();
    let aborter = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(50));
        abort.abort();
    });
    assert!(matches!(exec.block_on(), Err(EngineError::Aborted)));
    aborter.join().unwrap();
}

/// Polling on the small thread: the stack budget is the guard (2 MiB thread, 1 MiB budget).
#[test]
fn polling_a_small_thread_needs_a_stack_budget() {
    fn poll_to_end(mut exec: Execution) -> Result<Outcome, EngineError> {
        loop {
            match exec.poll() {
                Step::Done => return exec.finish(),
                Step::Sleep(_) | Step::WaitHost => std::thread::sleep(std::time::Duration::from_millis(1)),
            }
        }
    }
    on_small_thread(|| {
        let mut exec = engine_with_depth(5_000).start(&format!("{BINARY}PRINT(f(5000))\n"), &Obj::new(), quiet(), quiet()).unwrap();
        exec.set_stack_budget(1 << 20);
        let n = depth_error(poll_to_end(exec), "3:16");
        assert!(n > 1 && n < 5000, "{n}");
    });
}
