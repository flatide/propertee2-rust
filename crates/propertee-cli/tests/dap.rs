//! `propertee2 --dap` driven over its stdio pipes by a framed client — the VS Code wire (Java
//! `DapTest` and more). Each test replays one session; the expected messages are the transcript
//! of the Java reference (0.47.0) running the same session byte for byte (`seq` numbers included);
//! `{DIR}` is the session's temp dir. Run them against the jar with
//! `PROPERTEE2_CMD="java -jar …/propertee2.jar" cargo test -p propertee-cli --test dap -- --include-ignored`.
//! The server's logic is also covered with a fake engine in `dap_fake.rs`.

mod common;
use common::*;

/// Java `DapTest.breakpointHitExposesStackVariablesAndEvaluate`, plus threads/scopes/evaluate errors/pause.
#[test]
fn breakpoint_hit_exposes_stack_variables_and_evaluate() {
    let dir = TempDir::new("breakpoint_hit_exposes_stack_variables_and_evaluate");
    dir.write("bp.tee", concat!(
        "function inner(n) do\n",
        "    x = n * 2\n",
        "    return x\n",
        "end\n",
        "a = 1\n",
        "b = inner(a)\n",
        "PRINT(\"b:\", b)\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{"adapterID":"propertee"}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/bp.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/bp.tee"},"breakpoints":[{"line":2}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"threads"}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":7,"type":"request","command":"scopes","arguments":{"frameId":0}}"#));
    c.until(&[("command", "scopes")]);
    c.send(&dir.fill(r#"{"seq":8,"type":"request","command":"variables","arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":9,"type":"request","command":"variables","arguments":{"variablesReference":1002}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":10,"type":"request","command":"evaluate","arguments":{"expression":"n * 10","context":"repl"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":11,"type":"request","command":"evaluate","arguments":{"expression":"nope","context":"hover"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":12,"type":"request","command":"evaluate","arguments":{"expression":"if then"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":13,"type":"request","command":"evaluate","arguments":{"expression":"y = 5"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":14,"type":"request","command":"evaluate","arguments":{"expression":"{}"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":15,"type":"request","command":"pause","arguments":{"threadId":1}}"#));
    c.until(&[("command", "pause")]);
    c.send(&dir.fill(r#"{"seq":16,"type":"request","command":"continue","arguments":{"threadId":1}}"#));
    c.until(&[("event", "terminated")]);
    c.send(&dir.fill(r#"{"seq":17,"type":"request","command":"disconnect","arguments":{}}"#));
    c.until(&[("command", "disconnect")]);
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":2}]},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":5}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: x = n * 2","threadId":1,"allThreadsStopped":true},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"inner","line":2,"column":5,"source":{"name":"bp.tee","path":"{DIR}/bp.tee"}},{"id":1,"name":"main","line":6,"column":5,"source":{"name":"bp.tee","path":"{DIR}/bp.tee"}}],"totalFrames":2},"seq":8}"#,
            r#"{"type":"response","request_seq":7,"command":"scopes","success":true,"body":{"scopes":[{"name":"Locals","variablesReference":1001,"expensive":false},{"name":"Globals","variablesReference":1002,"expensive":false}]},"seq":9}"#,
            r#"{"type":"response","request_seq":8,"command":"variables","success":true,"body":{"variables":[{"name":"n","value":"1","variablesReference":0}]},"seq":10}"#,
            r#"{"type":"response","request_seq":9,"command":"variables","success":true,"body":{"variables":[{"name":"a","value":"1","variablesReference":0}]},"seq":11}"#,
            r#"{"type":"response","request_seq":10,"command":"evaluate","success":true,"body":{"result":"10","variablesReference":0},"seq":12}"#,
            r#"{"type":"response","request_seq":11,"command":"evaluate","success":false,"message":"Runtime Error at line 1:1: Variable 'nope' is not defined in local scope. Use ::nope to access the global variable.","seq":13}"#,
            r#"{"type":"response","request_seq":12,"command":"evaluate","success":false,"message":"syntax error at 1:4 - mismatched input 'then' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}","seq":14}"#,
            r#"{"type":"response","request_seq":13,"command":"evaluate","success":true,"body":{"result":"","variablesReference":0},"seq":15}"#,
            r#"{"type":"response","request_seq":14,"command":"evaluate","success":true,"body":{"result":"{}","variablesReference":0},"seq":16}"#,
            r#"{"type":"response","request_seq":15,"command":"pause","success":false,"message":"pause is not supported — a ProperTee run breaks at debug statements, breakpoints, and steps","seq":17}"#,
            r#"{"type":"response","request_seq":16,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":18}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"b: 2\n"},"seq":19}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":20}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":21}"#,
            r#"{"type":"response","request_seq":17,"command":"disconnect","success":true,"body":{},"seq":22}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Java `DapTest.debugStatementStopsAndNextSteps`.
#[test]
fn debug_statement_stops_and_next_steps() {
    let dir = TempDir::new("debug_statement_stops_and_next_steps");
    dir.write("dbg.tee", concat!(
        "a = 1\n",
        "debug\n",
        "a = a + 1\n",
        "PRINT(a)\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/dbg.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"next","arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"variables","arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":7,"type":"request","command":"variables","arguments":{"variablesReference":1002}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":8,"type":"request","command":"continue","arguments":{"threadId":1}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":5}"#,
            r#"{"type":"response","request_seq":4,"command":"next","success":true,"body":{},"seq":6}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: a = a + 1","threadId":1,"allThreadsStopped":true},"seq":7}"#,
            r#"{"type":"response","request_seq":5,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"main","line":3,"column":1,"source":{"name":"dbg.tee","path":"{DIR}/dbg.tee"}}],"totalFrames":1},"seq":8}"#,
            r#"{"type":"response","request_seq":6,"command":"variables","success":true,"body":{"variables":[]},"seq":9}"#,
            r#"{"type":"response","request_seq":7,"command":"variables","success":true,"body":{"variables":[{"name":"a","value":"1","variablesReference":0}]},"seq":10}"#,
            r#"{"type":"response","request_seq":8,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":11}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"2\n"},"seq":12}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":13}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":14}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Java `DapTest.stepAcrossACallExposesTheReturnPseudoVariable`.
#[test]
fn step_across_a_call_exposes_the_return_pseudo_variable() {
    let dir = TempDir::new("step_across_a_call_exposes_the_return_pseudo_variable");
    dir.write("ret.tee", concat!(
        "function f() do\n",
        "    return 41\n",
        "end\n",
        "debug\n",
        "x = f()\n",
        "PRINT(x + 1)\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/ret.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"next","arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"next","arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"variables","arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":7,"type":"request","command":"variables","arguments":{"variablesReference":1002}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":8,"type":"request","command":"variables","arguments":{"variablesReference":7}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":9,"type":"request","command":"stepIn","arguments":{"threadId":1}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":5}"#,
            r#"{"type":"response","request_seq":4,"command":"next","success":true,"body":{},"seq":6}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: x = f()","threadId":1,"allThreadsStopped":true},"seq":7}"#,
            r#"{"type":"response","request_seq":5,"command":"next","success":true,"body":{},"seq":8}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: PRINT(x + 1)","threadId":1,"allThreadsStopped":true},"seq":9}"#,
            r#"{"type":"response","request_seq":6,"command":"variables","success":true,"body":{"variables":[{"name":"(return) f","value":"41","variablesReference":0}]},"seq":10}"#,
            r#"{"type":"response","request_seq":7,"command":"variables","success":true,"body":{"variables":[{"name":"x","value":"41","variablesReference":0}]},"seq":11}"#,
            r#"{"type":"response","request_seq":8,"command":"variables","success":true,"body":{"variables":[{"name":"(return) f","value":"41","variablesReference":0}]},"seq":12}"#,
            r#"{"type":"response","request_seq":9,"command":"stepIn","success":true,"body":{},"seq":13}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"42\n"},"seq":14}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":15}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":16}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// A step over a call of a function that calls an imported function exposes both returns: the
/// imported call runs in a fresh module context, where Java records its return at depth 0.
#[test]
fn step_over_exposes_returns_of_imported_functions_called_in_functions() {
    let dir = TempDir::new("step_over_exposes_returns_of_imported_functions_called_in_functions");
    dir.write("mod.tee", "function mf(a) do\n  return a * 3\nend\n");
    dir.write("s.tee", "import mod as mod\nfunction g(x) do\n  return mod::mf(x)\nend\ndebug\ny = g(2)\nPRINT(y)\n");
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/s.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"next","arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"next","arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"variables","arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":7,"type":"request","command":"continue","arguments":{"threadId":1}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":5}"#,
            r#"{"type":"response","request_seq":4,"command":"next","success":true,"body":{},"seq":6}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: y = g(2)","threadId":1,"allThreadsStopped":true},"seq":7}"#,
            r#"{"type":"response","request_seq":5,"command":"next","success":true,"body":{},"seq":8}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: PRINT(y)","threadId":1,"allThreadsStopped":true},"seq":9}"#,
            r#"{"type":"response","request_seq":6,"command":"variables","success":true,"body":{"variables":[{"name":"(return) mf","value":"6","variablesReference":0},{"name":"(return) g","value":"6","variablesReference":0}]},"seq":10}"#,
            r#"{"type":"response","request_seq":7,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":11}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"6\n"},"seq":12}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":13}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":14}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Java `DapTest.workerDebugStopExposesWorkerThreadAndMonitorDoesNotStop`.
#[test]
fn worker_debug_stop_exposes_worker_thread_and_monitor_does_not_stop() {
    let dir = TempDir::new("worker_debug_stop_exposes_worker_thread_and_monitor_does_not_stop");
    dir.write("worker.tee", concat!(
        "function worker(n) do\n",
        "    debug\n",
        "    return n\n",
        "end\n",
        "multi r do\n",
        "    thread job: worker(7)\n",
        "monitor 1\n",
        "    debug\n",
        "end\n",
        "PRINT(r.job.value)\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/worker.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"threads","arguments":{}}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"stackTrace","arguments":{"threadId":2}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":7,"type":"request","command":"stackTrace","arguments":{}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":8,"type":"request","command":"variables","arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":9,"type":"request","command":"variables","arguments":{"variablesReference":1002}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":10,"type":"request","command":"continue","arguments":{"threadId":2}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":2,"allThreadsStopped":true},"seq":5}"#,
            r#"{"type":"response","request_seq":4,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"},{"id":2,"name":"worker (worker 1)"}]},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"worker","line":2,"column":5,"source":{"name":"worker.tee","path":"{DIR}/worker.tee"}},{"id":1,"name":"main","line":6,"column":17,"source":{"name":"worker.tee","path":"{DIR}/worker.tee"}}],"totalFrames":2},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"stackTrace","success":true,"body":{"stackFrames":[],"totalFrames":0},"seq":8}"#,
            r#"{"type":"response","request_seq":7,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"worker","line":2,"column":5,"source":{"name":"worker.tee","path":"{DIR}/worker.tee"}},{"id":1,"name":"main","line":6,"column":17,"source":{"name":"worker.tee","path":"{DIR}/worker.tee"}}],"totalFrames":2},"seq":9}"#,
            r#"{"type":"response","request_seq":8,"command":"variables","success":true,"body":{"variables":[{"name":"n","value":"7","variablesReference":0}]},"seq":10}"#,
            r#"{"type":"response","request_seq":9,"command":"variables","success":true,"body":{"variables":[]},"seq":11}"#,
            r#"{"type":"response","request_seq":10,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":12}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"7\n"},"seq":13}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":14}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":15}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Java `DapTest.noDebugIgnoresBreakpointsAndDebugStatements`.
#[test]
fn no_debug_ignores_breakpoints_and_debug_statements() {
    let dir = TempDir::new("no_debug_ignores_breakpoints_and_debug_statements");
    dir.write("nodebug.tee", concat!(
        "debug\n",
        "x = 1\n",
        "PRINT(x)\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"noDebug":true,"program":"{DIR}/nodebug.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/nodebug.tee"},"breakpoints":[{"line":2}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":2}]},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":5}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"1\n"},"seq":6}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":7}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":8}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Java `DapTest.launchArgsBecomeARGS`, plus launch `props`.
#[test]
fn launch_args_become_args_and_props_are_injected() {
    let dir = TempDir::new("launch_args_become_args_and_props_are_injected");
    dir.write("args.tee", concat!(
        "PRINT(LEN(_ARGS), _ARGS.1, _ARGS.2)\n",
        "PRINT(width)\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/args.tee","args":["alpha",42,1.5,true,null,2.0,1e21,{"k":[1,"s"]}],"props":{"width":100}}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"8 alpha 42\n"},"seq":5}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"100\n"},"seq":6}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":7}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":8}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Non-string launch `args` become `String.valueOf` texts (`100000000000` is an integer since
/// spec v0.33.0, a `Long` in Java; it was the decimal `1.0E11` before).
#[test]
fn launch_args_are_stringified_like_java() {
    let dir = TempDir::new("launch_args_are_stringified_like_java");
    dir.write("args2.tee", concat!(
        "loop a in _ARGS do\n",
        "  PRINT(a)\n",
        "end\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/args2.tee","args":["alpha",42,1.5,true,null,2.0,1e21,{"k":[1,"s"],"m":{"z":null}},[],0.001,1e-4,12345678.9,1e7,-0.0,100000000000,3.0e-10]}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"alpha\n"},"seq":5}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"42\n"},"seq":6}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"1.5\n"},"seq":7}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"true\n"},"seq":8}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"null\n"},"seq":9}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"2.0\n"},"seq":10}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"1.0E21\n"},"seq":11}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"{k=[1, s], m={z=null}}\n"},"seq":12}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"[]\n"},"seq":13}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"0.001\n"},"seq":14}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"1.0E-4\n"},"seq":15}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"1.23456789E7\n"},"seq":16}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"1.0E7\n"},"seq":17}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"-0.0\n"},"seq":18}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"100000000000\n"},"seq":19}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"3.0E-10\n"},"seq":20}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":21}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":22}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Java `DapTest.runtimeErrorIsNormalOutputWithExitOne`: a script error is output, and the run
/// exits 1 as in script mode (spec v0.37.0).
#[test]
fn runtime_error_is_normal_output_with_exit_one() {
    let dir = TempDir::new("runtime_error_is_normal_output_with_exit_one");
    dir.write("rterr.tee", "x = 1 / 0\n");
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/rterr.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"Runtime error: Runtime Error at line 1:5: Division by zero\n"},"seq":5}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":1},"seq":6}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":7}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

#[test]
fn syntax_error_in_the_program_exits_one() {
    let dir = TempDir::new("syntax_error_in_the_program_exits_one");
    dir.write("synerr.tee", concat!(
        "PRINT(1)\n",
        "x = )\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/synerr.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"output","body":{"category":"stderr","output":"propertee2: {DIR}/synerr.tee: syntax error at 2:5 - mismatched input ')' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n"},"seq":5}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":1},"seq":6}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":7}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// `configurationDone` before `launch`: the run starts at the launch.
#[test]
fn unreadable_program_exits_one() {
    let dir = TempDir::new("unreadable_program_exits_one");
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("command", "configurationDone")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"launch","arguments":{"program":"{DIR}/missing.tee"}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"configurationDone","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"launch","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"output","body":{"category":"stderr","output":"propertee2: cannot read {DIR}/missing.tee: {DIR}/missing.tee\n"},"seq":5}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":1},"seq":6}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":7}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Launch without a program, requests while not paused, unknown commands, Java-null echoes.
#[test]
fn requests_before_launch() {
    let dir = TempDir::new("requests_before_launch");
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"launch","arguments":{}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":5}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"evaluate","arguments":{"expression":"1"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"variables","arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"threads"}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"seq":7,"type":"request","command":"scopes"}"#));
    c.until(&[("command", "scopes")]);
    c.send(&dir.fill(r#"{"seq":8,"type":"request","command":"source","arguments":{"sourceReference":1}}"#));
    c.until(&[("command", "source")]);
    c.send(&dir.fill(r#"{"seq":9,"type":"request","command":"setExceptionBreakpoints","arguments":{"filters":[]}}"#));
    c.until(&[("command", "setExceptionBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":10,"type":"request","command":"setFunctionBreakpoints","arguments":{"breakpoints":[]}}"#));
    c.until(&[("command", "setFunctionBreakpoints")]);
    c.send(&dir.fill(r#"{"type":"request","command":"threads"}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"seq":12,"type":"request"}"#));
    c.until(&[("type", "response")]);
    c.send(&dir.fill(r#"{"seq":13,"type":"event","event":"foo"}"#));
    c.send(&dir.fill(r#"{"seq":14,"type":"response","command":"runInTerminal","request_seq":1,"success":true}"#));
    c.send(&dir.fill(r#"{"seq":15,"type":"request","command":"continue"}"#));
    c.until(&[("command", "continue")]);
    c.send(&dir.fill(r#"{"seq":null,"type":"request","command":"next"}"#));
    c.until(&[("command", "next")]);
    c.send(&dir.fill(r#"{"seq":1.5,"type":"request","command":7,"arguments":[1,2]}"#));
    c.until(&[("type", "response")]);
    c.send(&dir.fill(r#"{"seq":17,"type":"request","command":"stepOut","arguments":{"threadId":1}}"#));
    c.until(&[("command", "stepOut")]);
    c.send(&dir.fill(r#"{"seq":18,"type":"request","command":"terminate"}"#));
    c.until(&[("command", "terminate")]);
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"launch","success":false,"message":"No \"program\" set in the launch configuration.","seq":1}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":false,"message":"No \"program\" set in the launch configuration.","seq":2}"#,
            r#"{"type":"response","request_seq":3,"command":"evaluate","success":false,"message":"not paused","seq":3}"#,
            r#"{"type":"response","request_seq":4,"command":"stackTrace","success":true,"body":{"stackFrames":[],"totalFrames":0},"seq":4}"#,
            r#"{"type":"response","request_seq":5,"command":"variables","success":true,"body":{"variables":[]},"seq":5}"#,
            r#"{"type":"response","request_seq":6,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":6}"#,
            r#"{"type":"response","request_seq":7,"command":"scopes","success":true,"body":{"scopes":[{"name":"Locals","variablesReference":1001,"expensive":false},{"name":"Globals","variablesReference":1002,"expensive":false}]},"seq":7}"#,
            r#"{"type":"response","request_seq":8,"command":"source","success":true,"body":{},"seq":8}"#,
            r#"{"type":"response","request_seq":9,"command":"setExceptionBreakpoints","success":true,"body":{},"seq":9}"#,
            r#"{"type":"response","request_seq":10,"command":"setFunctionBreakpoints","success":true,"body":{},"seq":10}"#,
            r#"{"type":"response","request_seq":"null","command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":11}"#,
            r#"{"type":"response","request_seq":12,"command":"null","success":true,"body":{},"seq":12}"#,
            r#"{"type":"response","request_seq":15,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":13}"#,
            r#"{"type":"response","request_seq":null,"command":"next","success":true,"body":{},"seq":14}"#,
            r#"{"type":"response","request_seq":1.5,"command":7,"success":true,"body":{},"seq":15}"#,
            r#"{"type":"response","request_seq":17,"command":"stepOut","success":true,"body":{},"seq":16}"#,
            r#"{"type":"response","request_seq":18,"command":"terminate","success":true,"body":{},"seq":17}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// A resume sent while running is consumed by the next break; a pre-launch `setBreakpoints` without a source applies to the program.
#[test]
fn stale_resume_and_pending_breakpoints_without_source() {
    let dir = TempDir::new("stale_resume_and_pending_breakpoints_without_source");
    dir.write("dbg.tee", concat!(
        "a = 1\n",
        "debug\n",
        "a = a + 1\n",
        "PRINT(a)\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"next"}"#));
    c.until(&[("command", "next")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"setBreakpoints","arguments":{"breakpoints":[{"line":4},{"line":"x"},{"line":2.0},{}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"launch","arguments":{"program":"{DIR}/dbg.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"configurationDone"}"#));
    c.until(&[("event", "stopped")]);
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"continue"}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":7,"type":"request","command":"continue"}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"next","success":true,"body":{},"seq":1}"#,
            r#"{"type":"response","request_seq":2,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":4}]},"seq":2}"#,
            r#"{"type":"response","request_seq":3,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":5}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: a = a + 1","threadId":1,"allThreadsStopped":true},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"main","line":3,"column":1,"source":{"name":"dbg.tee","path":"{DIR}/dbg.tee"}}],"totalFrames":1},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":8}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: PRINT(a)","threadId":1,"allThreadsStopped":true},"seq":9}"#,
            r#"{"type":"response","request_seq":7,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":10}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"2\n"},"seq":11}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":12}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":13}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

#[test]
fn module_breakpoints_set_before_and_during_the_run() {
    let dir = TempDir::new("module_breakpoints_set_before_and_during_the_run");
    dir.write("mods/main.tee", concat!(
        "import lib.calc as c\n",
        "x = c::twice(4)\n",
        "y = c::thrice(x)\n",
        "PRINT(x, y)\n",
    ));
    dir.write("mods/lib/calc.tee", concat!(
        "function twice(n) do\n",
        "    m = n * 2\n",
        "    return m\n",
        "end\n",
        "function thrice(n) do\n",
        "    k = n * 3\n",
        "    return k\n",
        "end\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/mods/main.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/mods/./lib/../lib/calc.tee"},"breakpoints":[{"line":2}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"configurationDone"}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/mods/lib/calc.tee"},"breakpoints":[{"line":6}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":7,"type":"request","command":"continue"}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":8,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":9,"type":"request","command":"evaluate","arguments":{"expression":"nope"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":10,"type":"request","command":"continue"}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":2}]},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":5}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: m = n * 2","threadId":1,"allThreadsStopped":true},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"twice","line":2,"column":5,"source":{"name":"calc.tee","path":"{DIR}/mods/lib/calc.tee"}},{"id":1,"name":"main","line":2,"column":5,"source":{"name":"main.tee","path":"{DIR}/mods/main.tee"}}],"totalFrames":2},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":6}]},"seq":8}"#,
            r#"{"type":"response","request_seq":7,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":9}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: k = n * 3","threadId":1,"allThreadsStopped":true},"seq":10}"#,
            r#"{"type":"response","request_seq":8,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"thrice","line":6,"column":5,"source":{"name":"calc.tee","path":"{DIR}/mods/lib/calc.tee"}},{"id":1,"name":"main","line":3,"column":5,"source":{"name":"main.tee","path":"{DIR}/mods/main.tee"}}],"totalFrames":2},"seq":11}"#,
            r#"{"type":"response","request_seq":9,"command":"evaluate","success":false,"message":"Runtime Error at line 1:1: Variable 'nope' is not defined in local scope. Use ::nope to access the global variable.","seq":12}"#,
            r#"{"type":"response","request_seq":10,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":13}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"8 24\n"},"seq":14}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":15}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":16}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// A bad `moduleRoot` fails the launch; output events carry escapes, UTF-8 and stderr diagnostics.
#[test]
fn failed_launch_then_launch_with_output_escapes() {
    let dir = TempDir::new("failed_launch_then_launch_with_output_escapes");
    dir.write("dbg.tee", concat!(
        "a = 1\n",
        "debug\n",
        "a = a + 1\n",
        "PRINT(a)\n",
    ));
    dir.write("esc.tee", concat!(
        "PRINT(\"tab\\there \\\"q\\\" back\\\\slash\")\n",
        "PRINT(\"한글 — é 😀\")\n",
        "function bad() do\n",
        "    ::x = 1\n",
        "end\n",
        "multi m do\n",
        "    thread w: bad()\n",
        "end\n",
        "PRINT(\"done\")\n",
    ));
    dir.write("mods/main.tee", concat!(
        "import lib.calc as c\n",
        "x = c::twice(4)\n",
        "y = c::thrice(x)\n",
        "PRINT(x, y)\n",
    ));
    dir.write("mods/lib/calc.tee", concat!(
        "function twice(n) do\n",
        "    m = n * 2\n",
        "    return m\n",
        "end\n",
        "function thrice(n) do\n",
        "    k = n * 3\n",
        "    return k\n",
        "end\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/dbg.tee","moduleRoot":"{DIR}/nonexistent-root"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone"}"#));
    c.until(&[("command", "configurationDone")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"launch","arguments":{"program":"{DIR}/esc.tee","moduleRoot":"{DIR}/mods"}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":false,"message":"Cannot open module root '{DIR}/nonexistent-root': {DIR}/nonexistent-root","seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"launch","success":true,"body":{},"seq":5}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"tab\there \"q\" back\\slash\n"},"seq":6}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"한글 — é 😀\n"},"seq":7}"#,
            r#"{"type":"event","event":"output","body":{"category":"stderr","output":"[THREAD ERROR] Runtime Error at line 4:5: Cannot assign to global variable '::x' inside multi block. Functions in multi blocks can only read global variables (via ::) and write to local variables.\n"},"seq":8}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"done\n"},"seq":9}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":10}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":11}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// A message whose body is `null` is skipped, as one without a `type` is: `null` is the empty
/// object (spec v0.41.0; Java 0.53.0 casts it to a `Map`, where 0.52.0 died on it).
#[test]
fn a_null_message_is_skipped() {
    let dir = TempDir::new("a_null_message_is_skipped");
    let mut c = DapClient::spawn(&dir.path);
    c.raw(b"Content-Length: 4\r\n\r\nnull");
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":null}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"threads"}"#));
    c.until(&[("command", "threads")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":3}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Header names in any case, bare LF, repeated/padded `Content-Length`, split writes.
#[test]
fn header_tolerances() {
    let dir = TempDir::new("header_tolerances");
    let mut c = DapClient::spawn(&dir.path);
    c.raw(dir.fill("content-length: 46\nX-Other: 1\n\n{\"seq\":1,\"type\":\"request\",\"command\":\"threads\"}").as_bytes());
    c.until(&[("command", "threads")]);
    c.raw(dir.fill("CONTENT-LENGTH:   46   \r\n\r\n{\"seq\":1,\"type\":\"request\",\"command\":\"threads\"}").as_bytes());
    c.until(&[("command", "threads")]);
    c.raw(dir.fill("Content-Length: 999\r\nContent-Length: 46\r\n\r\n{\"seq\":1,\"type\":\"request\",\"command\":\"threads\"}").as_bytes());
    c.until(&[("command", "threads")]);
    c.raw(dir.fill("Content-Length: +46\r\n\r\n{\"seq\":1,\"type\":\"request\",\"command\":\"threads\"}").as_bytes());
    c.until(&[("command", "threads")]);
    c.raw(dir.fill("Content-Le").as_bytes());
    c.raw(dir.fill("ngth: 46\r").as_bytes());
    c.raw(dir.fill("\n\r\n{\"seq\":1,\"ty").as_bytes());
    c.raw(dir.fill("pe\":\"request\",\"command\":\"threads\"}").as_bytes());
    c.until(&[("command", "threads")]);
    c.raw(dir.fill("Content-Length:46\r\n\r\n{\"seq\":1,\"type\":\"request\",\"command\":\"threads\"}").as_bytes());
    c.until(&[("command", "threads")]);
    c.raw(dir.fill("Content-Length: 46\r\r\n\r\n{\"seq\":1,\"type\":\"request\",\"command\":\"threads\"}").as_bytes());
    c.until(&[("command", "threads")]);
    c.raw(dir.fill("Content-Length: 46 \t\r\n \r\n{\"seq\":1,\"type\":\"request\",\"command\":\"threads\"}").as_bytes());
    c.until(&[("command", "threads")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":1}"#,
            r#"{"type":"response","request_seq":1,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":2}"#,
            r#"{"type":"response","request_seq":1,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":3}"#,
            r#"{"type":"response","request_seq":1,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":4}"#,
            r#"{"type":"response","request_seq":1,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":5}"#,
            r#"{"type":"response","request_seq":1,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":6}"#,
            r#"{"type":"response","request_seq":1,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":7}"#,
            r#"{"type":"response","request_seq":1,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":8}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// A module that had no breakpoints when the run started still gets one set while paused.
#[test]
fn module_breakpoint_first_set_mid_run() {
    let dir = TempDir::new("module_breakpoint_first_set_mid_run");
    dir.write("mods/main.tee", concat!(
        "import lib.calc as c\n",
        "x = c::twice(4)\n",
        "y = c::thrice(x)\n",
        "PRINT(x, y)\n",
    ));
    dir.write("mods/lib/calc.tee", concat!(
        "function twice(n) do\n",
        "    m = n * 2\n",
        "    return m\n",
        "end\n",
        "function thrice(n) do\n",
        "    k = n * 3\n",
        "    return k\n",
        "end\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/mods/main.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/mods/main.tee"},"breakpoints":[{"line":2}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"configurationDone"}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/mods/lib/calc.tee"},"breakpoints":[{"line":6}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/mods/main.tee"},"breakpoints":[]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":7,"type":"request","command":"continue"}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":8,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":9,"type":"request","command":"stepOut"}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":10,"type":"request","command":"variables","arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":11,"type":"request","command":"continue"}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":2}]},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":5}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: x = c::twice(4)","threadId":1,"allThreadsStopped":true},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":6}]},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"setBreakpoints","success":true,"body":{"breakpoints":[]},"seq":8}"#,
            r#"{"type":"response","request_seq":7,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":9}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: k = n * 3","threadId":1,"allThreadsStopped":true},"seq":10}"#,
            r#"{"type":"response","request_seq":8,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"thrice","line":6,"column":5,"source":{"name":"calc.tee","path":"{DIR}/mods/lib/calc.tee"}},{"id":1,"name":"main","line":3,"column":5,"source":{"name":"main.tee","path":"{DIR}/mods/main.tee"}}],"totalFrames":2},"seq":11}"#,
            r#"{"type":"response","request_seq":9,"command":"stepOut","success":true,"body":{},"seq":12}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: PRINT(x, y)","threadId":1,"allThreadsStopped":true},"seq":13}"#,
            r#"{"type":"response","request_seq":10,"command":"variables","success":true,"body":{"variables":[{"name":"(return) thrice","value":"24","variablesReference":0}]},"seq":14}"#,
            r#"{"type":"response","request_seq":11,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":15}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"8 24\n"},"seq":16}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":17}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":18}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// A module that only another module imports (spec v0.47.0): a breakpoint set in it before the run
/// and one first set while paused both reach the run; its frames are in its own source.
#[test]
fn breakpoints_in_a_module_only_a_module_imports() {
    let dir = TempDir::new("breakpoints_in_a_module_only_a_module_imports");
    dir.write("main.tee", "import lib.report as r\nx = r::sum(4)\nPRINT(x)\n");
    dir.write("lib/report.tee", concat!(
        "import lib.calc as c\n",
        "import lib.text as t\n",
        "function sum(n) do\n",
        "    m = c::twice(n)\n",
        "    return t::label(m)\n",
        "end\n",
    ));
    dir.write("lib/calc.tee", "function twice(n) do\n    d = n * 2\n    return d\nend\n");
    dir.write("lib/text.tee", "function label(n) do\n    l = \"sum: \" + n\n    return l\nend\n");
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/main.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/lib/calc.tee"},"breakpoints":[{"line":2}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"configurationDone"}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/lib/text.tee"},"breakpoints":[{"line":3}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"continue"}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":7,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":8,"type":"request","command":"continue"}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":2}]},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":5}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: d = n * 2","threadId":1,"allThreadsStopped":true},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":3}]},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":8}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: return l","threadId":1,"allThreadsStopped":true},"seq":9}"#,
            r#"{"type":"response","request_seq":7,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"label","line":3,"column":5,"source":{"name":"text.tee","path":"{DIR}/lib/text.tee"}},{"id":1,"name":"sum","line":5,"column":12,"source":{"name":"report.tee","path":"{DIR}/lib/report.tee"}},{"id":2,"name":"main","line":2,"column":5,"source":{"name":"main.tee","path":"{DIR}/main.tee"}}],"totalFrames":3},"seq":10}"#,
            r#"{"type":"response","request_seq":8,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":11}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"sum: 8\n"},"seq":12}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":13}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":14}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

#[test]
fn breakpoints_before_launch_with_module_root() {
    let dir = TempDir::new("breakpoints_before_launch_with_module_root");
    dir.write("mods/main.tee", concat!(
        "import lib.calc as c\n",
        "x = c::twice(4)\n",
        "y = c::thrice(x)\n",
        "PRINT(x, y)\n",
    ));
    dir.write("mods/lib/calc.tee", concat!(
        "function twice(n) do\n",
        "    m = n * 2\n",
        "    return m\n",
        "end\n",
        "function thrice(n) do\n",
        "    k = n * 3\n",
        "    return k\n",
        "end\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/mods/lib/../lib/calc.tee"},"breakpoints":[{"line":2},{"line":-1},{"line":0}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/mods/./main.tee"},"breakpoints":[{"line":3}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"configurationDone"}"#));
    c.until(&[("command", "configurationDone")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"launch","arguments":{"program":"{DIR}/mods/main.tee","moduleRoot":"{DIR}/mods"}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":7,"type":"request","command":"continue"}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":8,"type":"request","command":"continue"}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":2},{"verified":true,"line":-1},{"verified":true,"line":0}]},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":3}]},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":5}"#,
            r#"{"type":"response","request_seq":5,"command":"launch","success":true,"body":{},"seq":6}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: m = n * 2","threadId":1,"allThreadsStopped":true},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"twice","line":2,"column":5,"source":{"name":"calc.tee","path":"{DIR}/mods/lib/calc.tee"}},{"id":1,"name":"main","line":2,"column":5,"source":{"name":"main.tee","path":"{DIR}/mods/main.tee"}}],"totalFrames":2},"seq":8}"#,
            r#"{"type":"response","request_seq":7,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":9}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: y = c::thrice(x)","threadId":1,"allThreadsStopped":true},"seq":10}"#,
            r#"{"type":"response","request_seq":8,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":11}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"8 24\n"},"seq":12}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":13}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":14}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

#[test]
fn disconnect_while_paused_ends_the_process() {
    let dir = TempDir::new("disconnect_while_paused_ends_the_process");
    dir.write("dbg.tee", concat!(
        "a = 1\n",
        "debug\n",
        "a = a + 1\n",
        "PRINT(a)\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/dbg.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone"}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"disconnect","arguments":{"terminateDebuggee":true}}"#));
    c.until(&[("command", "disconnect")]);
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":5}"#,
            r#"{"type":"response","request_seq":4,"command":"disconnect","success":true,"body":{},"seq":6}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

#[test]
fn end_of_input_while_paused_ends_the_process() {
    let dir = TempDir::new("end_of_input_while_paused_ends_the_process");
    dir.write("dbg.tee", concat!(
        "a = 1\n",
        "debug\n",
        "a = a + 1\n",
        "PRINT(a)\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/dbg.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone"}"#));
    c.until(&[("event", "stopped")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":5}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Java's `InvalidPathException` message for a path with a NUL character.
#[test]
fn nul_characters_in_paths_fail_the_request() {
    let dir = TempDir::new("nul_characters_in_paths_fail_the_request");
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"a\u0000b"},"breakpoints":[{"line":1}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"x\u0000.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"launch","arguments":{"program":"/tmp/x.tee","moduleRoot":"r\u0000"}}"#));
    c.until(&[("command", "launch")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"setBreakpoints","success":false,"message":"Nul character not allowed: a\u0000b","seq":1}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":false,"message":"Nul character not allowed: x\u0000.tee","seq":2}"#,
            r#"{"type":"response","request_seq":3,"command":"launch","success":false,"message":"Nul character not allowed: r\u0000","seq":3}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Frame bodies are decoded like Java's `new String(body, UTF_8)`: a UTF-8-encoded surrogate
/// (`ED A0 80`) is ONE U+FFFD (Rust's lossy decoding gives one per byte).
#[test]
fn malformed_utf8_bodies_decode_like_java() {
    let dir = TempDir::new("malformed_utf8_bodies_decode_like_java");
    dir.write("p.tee", "debug\nPRINT(1)\n");
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/p.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "stopped")]);
    let body: &[u8] = b"{\"seq\":4,\"type\":\"request\",\"command\":\"evaluate\",\"arguments\":{\"expression\":\"x = \\\"a\xed\xa0\x80b\xed\xa0\\\"\\nPRINT(x)\\nLEN(x)\"}}";
    let mut frame = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    frame.extend_from_slice(body);
    c.raw(&frame);
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"continue","arguments":{"threadId":1}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":5}"#,
            "{\"type\":\"event\",\"event\":\"output\",\"body\":{\"category\":\"stdout\",\"output\":\"a\u{fffd}b\u{fffd}\\n\"},\"seq\":6}",
            r#"{"type":"response","request_seq":4,"command":"evaluate","success":true,"body":{"result":"4","variablesReference":0},"seq":7}"#,
            r#"{"type":"response","request_seq":5,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":8}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"1\n"},"seq":9}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":10}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":11}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Reading the program happens on the script thread and never holds up the request side: with a
/// program that blocks on read (a FIFO nobody writes), `setBreakpoints`, `threads` and
/// `disconnect` are still answered (Java reads it in `runScript` on its daemon thread).
#[cfg(unix)]
#[test]
fn requests_are_answered_while_the_program_read_blocks() {
    let dir = TempDir::new("requests_are_answered_while_the_program_read_blocks");
    let fifo = dir.path.join("fifo.tee");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status().expect("mkfifo");
    assert!(made.success());
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/fifo.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("command", "configurationDone")]);
    std::thread::sleep(std::time::Duration::from_millis(300));
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/fifo.tee"},"breakpoints":[{"line":1}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"threads"}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"disconnect","arguments":{}}"#));
    c.until(&[("command", "disconnect")]);
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":1}]},"seq":5}"#,
            r#"{"type":"response","request_seq":5,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":6}"#,
            r#"{"type":"response","request_seq":6,"command":"disconnect","success":true,"body":{},"seq":7}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// A module breakpoint set while the program is still being read (before its imports are known)
/// reaches the run once it imports the module (Java's `debugBreakpoints(sourceId)` is
/// get-or-create on the live session).
#[cfg(unix)]
#[test]
fn module_breakpoint_set_before_the_imports_are_read() {
    let dir = TempDir::new("module_breakpoint_set_before_the_imports_are_read");
    dir.write("mod.tee", "function mf(a) do\n  b = a * 3\n  return b\nend\n");
    let fifo = dir.path.join("fifo.tee");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status().expect("mkfifo");
    assert!(made.success());
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/fifo.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("command", "configurationDone")]);
    std::thread::sleep(std::time::Duration::from_millis(300));
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/mod.tee"},"breakpoints":[{"line":2}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    // now feed the program through the FIFO, then end its file again every 50 ms until the run
    // stops: macOS can lose a FIFO's end of file (propertee-core's host/default/lines.rs tests)
    std::fs::write(&fifo, "import mod as mod\nPRINT(mod::mf(2))\n").unwrap();
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let reend = {
        let fifo = fifo.clone();
        std::thread::spawn(move || {
            while stopped.recv_timeout(std::time::Duration::from_millis(50)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                let _ = std::fs::OpenOptions::new().read(true).write(true).open(&fifo);
            }
        })
    };
    c.until(&[("event", "stopped")]);
    drop(stop);
    reend.join().unwrap();
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"continue","arguments":{"threadId":1}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":2}]},"seq":5}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: b = a * 3","threadId":1,"allThreadsStopped":true},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"mf","line":2,"column":3,"source":{"name":"mod.tee","path":"{DIR}/mod.tee"}},{"id":1,"name":"main","line":2,"column":7,"source":{"name":"fifo.tee","path":"{DIR}/fifo.tee"}}],"totalFrames":2},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":8}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"6\n"},"seq":9}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":10}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":11}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

// ---- `onerror`, `otherwise`, load-time refusals (spec v0.37.0), the call depth (0.47.0) -----------

/// `onerror` (spec v0.37.0): the failure is a `stdout` output event — `Runtime error: <report>` —
/// BEFORE the handler runs; the handler's output follows, the error is not printed again, and the
/// exit code is 1.
#[test]
fn on_error_is_reported_before_the_handler_runs() {
    let dir = TempDir::new("on_error_is_reported_before_the_handler_runs");
    dir.write("h.tee", concat!(
        "onerror failure do\n",
        "    PRINT(\"handler:\", failure.message, \"at\", failure.line, failure.column)\n",
        "    return {\"failed\": true}\n",
        "end\n",
        "PRINT(\"before\")\n",
        "x = 1 / 0\n",
        "PRINT(\"never\")\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/h.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"before\n"},"seq":5}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"Runtime error: Runtime Error at line 6:5: Division by zero\n"},"seq":6}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"handler: Division by zero at 6 5\n"},"seq":7}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":1},"seq":8}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":9}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// An error in the handler: `[HANDLER ERROR] …` as a `stderr` output event after the original
/// error on `stdout`; exit code 1.
#[test]
fn on_error_handler_error_is_a_stderr_event() {
    let dir = TempDir::new("on_error_handler_error_is_a_stderr_event");
    dir.write("h.tee", concat!(
        "onerror failure do\n",
        "    PRINT(\"h1\")\n",
        "    y = nope\n",
        "    PRINT(\"h2\")\n",
        "end\n",
        "x = 1 / 0\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/h.tee","noDebug":true}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone"}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"Runtime error: Runtime Error at line 6:5: Division by zero\n"},"seq":5}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"h1\n"},"seq":6}"#,
            r#"{"type":"event","event":"output","body":{"category":"stderr","output":"[HANDLER ERROR] Runtime Error at line 3:9: Variable 'nope' is not defined\n"},"seq":7}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":1},"seq":8}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":9}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// The debugger in the handler: a step over the statement that fails stops at the handler's first
/// statement (after the error's output event), a breakpoint on a handler line fires, the stack is
/// the top level, `failure` is among the Globals and `evaluate` reads it.
#[test]
fn breakpoint_and_steps_in_the_handler() {
    let dir = TempDir::new("breakpoint_and_steps_in_the_handler");
    dir.write("hs.tee", concat!(
        "onerror failure do\n",
        "    PRINT(\"h1\")\n",
        "    PRINT(\"h2\", failure.message)\n",
        "end\n",
        "a = 1\n",
        "debug\n",
        "b = a / 0\n",
        "PRINT(\"never\")\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/hs.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/hs.tee"},"breakpoints":[{"line":3}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"configurationDone"}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"next","arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"next","arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":7,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":8,"type":"request","command":"variables","arguments":{"variablesReference":1002}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":9,"type":"request","command":"continue","arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":10,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"seq":11,"type":"request","command":"evaluate","arguments":{"expression":"failure.message + \"!\""}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":12,"type":"request","command":"evaluate","arguments":{"expression":"nope"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":13,"type":"request","command":"continue","arguments":{"threadId":1}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":3}]},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":5}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"next","success":true,"body":{},"seq":7}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: b = a / 0","threadId":1,"allThreadsStopped":true},"seq":8}"#,
            r#"{"type":"response","request_seq":6,"command":"next","success":true,"body":{},"seq":9}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"Runtime error: Runtime Error at line 7:5: Division by zero\n"},"seq":10}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: PRINT(\"h1\")","threadId":1,"allThreadsStopped":true},"seq":11}"#,
            r#"{"type":"response","request_seq":7,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"main","line":2,"column":5,"source":{"name":"hs.tee","path":"{DIR}/hs.tee"}}],"totalFrames":1},"seq":12}"#,
            r#"{"type":"response","request_seq":8,"command":"variables","success":true,"body":{"variables":[{"name":"a","value":"1","variablesReference":0},{"name":"failure","value":"{\"message\":\"Division by zero\",\"line\":7,\"column\":5,\"source\":\"{DIR}/hs.tee\"}","variablesReference":0}]},"seq":13}"#,
            r#"{"type":"response","request_seq":9,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":14}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"h1\n"},"seq":15}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: PRINT(\"h2\", failure.message)","threadId":1,"allThreadsStopped":true},"seq":16}"#,
            r#"{"type":"response","request_seq":10,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"main","line":3,"column":5,"source":{"name":"hs.tee","path":"{DIR}/hs.tee"}}],"totalFrames":1},"seq":17}"#,
            r#"{"type":"response","request_seq":11,"command":"evaluate","success":true,"body":{"result":"\"Division by zero!\"","variablesReference":0},"seq":18}"#,
            r#"{"type":"response","request_seq":12,"command":"evaluate","success":false,"message":"Runtime Error at line 1:1: Variable 'nope' is not defined","seq":19}"#,
            r#"{"type":"response","request_seq":13,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":20}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"h2 Division by zero\n"},"seq":21}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":1},"seq":22}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":23}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Function calls nest 64 deep (Java 0.47.0): `evaluate` at a frame paused 51 calls deep goes on
/// counting from there, and a run that recurses without end is a runtime error with exit code 1.
#[test]
fn function_calls_nest_64_deep_in_a_run_and_in_evaluate() {
    let dir = TempDir::new("function_calls_nest_64_deep_in_a_run_and_in_evaluate");
    dir.write("pause.tee", concat!(
        "function f(n) do\n",
        "    if n == 0 then\n",
        "        debug\n",
        "        return 0\n",
        "    end\n",
        "    return 1 + f(n - 1)\n",
        "end\n",
        "PRINT(f(50))\n",
        "PRINT(f(100000))\n",
        "PRINT(\"never\")\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/pause.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone"}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"evaluate","arguments":{"expression":"f(12)"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"evaluate","arguments":{"expression":"f(13)"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"continue","arguments":{"threadId":1}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":5}"#,
            r#"{"type":"response","request_seq":4,"command":"evaluate","success":true,"body":{"result":"12","variablesReference":0},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"evaluate","success":false,"message":"Runtime Error at line 6:16: Function calls exceeded maximum depth (64). Check for a function that calls itself without end.","seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":8}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"50\n"},"seq":9}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"Runtime error: Runtime Error at line 6:16: Function calls exceeded maximum depth (64). Check for a function that calls itself without end.\n"},"seq":10}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":1},"seq":11}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":12}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// A script refused at load (spec v0.37.0) is a runtime error like any other: a `stdout` output
/// event before anything runs — no output, no handler — and exit code 1.
#[test]
fn load_refusal_is_normal_output_with_exit_one() {
    let dir = TempDir::new("load_refusal_is_normal_output_with_exit_one");
    dir.write("b.tee", concat!(
        "onerror failure do\n",
        "    PRINT(\"handler\")\n",
        "end\n",
        "PRINT(\"never\")\n",
        "break\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/b.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone"}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"Runtime error: Runtime Error at line 5:1: 'break' must be inside a loop\n"},"seq":5}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":1},"seq":6}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":7}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// A failure `otherwise` takes never became an error: no error event, exit code 0.
#[test]
fn otherwise_takes_a_failure_and_the_run_exits_zero() {
    let dir = TempDir::new("otherwise_takes_a_failure_and_the_run_exits_zero");
    dir.write("o.tee", concat!(
        "x = JSON_PARSE(\"{bad\") otherwise err do\n",
        "    PRINT(\"skipped:\", err.message)\n",
        "    return \"gave up\"\n",
        "end\n",
        "PRINT(\"never\")\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/o.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone"}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"skipped: Invalid JSON: expected object key at position 1\n"},"seq":5}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":6}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":7}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Launch `props` are host values: one holding a numeral too large to represent — Infinity, which
/// ProperTee numbers cannot be (spec v0.36.0) — fails the `launch` with the path of the number; a
/// later launch starts from scratch. An integer beyond 32 bits is an integer up to
/// ±9,007,199,254,740,991, a decimal beyond.
#[test]
fn launch_props_holding_a_numeral_too_large_fail_the_launch() {
    let dir = TempDir::new("launch_props_holding_a_numeral_too_large_fail_the_launch");
    dir.write("p.tee", "PRINT(_PROPS)\n");
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/p.tee","props":{"ok":1,"x":1e999}}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"launch","arguments":{"program":"{DIR}/p.tee","props":{"a":{"b":[1,-1e999]},"my key":1e999}}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"configurationDone"}"#));
    c.until(&[("command", "configurationDone")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"launch","arguments":{"program":"{DIR}/p.tee","props":{"i":9007199254740991,"d":9007199254740992,"big":1e308}}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":false,"message":"x is Infinity, which ProperTee numbers cannot represent","seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"launch","success":false,"message":"a.b.2 is -Infinity, which ProperTee numbers cannot represent","seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":5}"#,
            r#"{"type":"response","request_seq":5,"command":"launch","success":true,"body":{},"seq":6}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"{ \"i\": 9007199254740991, \"d\": 9007199254740992, \"big\": 1e+308 }\n"},"seq":7}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":8}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":9}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// `evaluate` runs code like the `debug>` prompt (spec v0.37.0 constructs): a trailing `otherwise`
/// gives the value or the fallback, a fallback block can set the paused scope's variable, a
/// `return` is the result; code is not refused at load there — a `break` is swallowed and an
/// `onerror` runs nothing — and an error is the response's message, its column from 1.
#[test]
fn evaluate_follows_the_debug_prompt_rules() {
    let dir = TempDir::new("evaluate_follows_the_debug_prompt_rules");
    dir.write("d.tee", concat!(
        "x = 1\n",
        "loop i in [1..2] do\n",
        "    debug\n",
        "end\n",
        "PRINT(x, i)\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/d.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone"}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"evaluate","arguments":{"expression":"JSON_PARSE(\"{bad\") otherwise 5"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"evaluate","arguments":{"expression":"x = JSON_PARSE(\"{bad\") otherwise err do x = err.message end"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"evaluate","arguments":{"expression":"x"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":7,"type":"request","command":"evaluate","arguments":{"expression":"return JSON_PARSE(\"[7]\") otherwise 0"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":8,"type":"request","command":"evaluate","arguments":{"expression":"TO_NUMBER(\"3\") otherwise 0"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":9,"type":"request","command":"evaluate","arguments":{"expression":"break"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":10,"type":"request","command":"evaluate","arguments":{"expression":"onerror failure do PRINT(\"handler\") end y = 1 / 0"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":11,"type":"request","command":"evaluate","arguments":{"expression":"9007199254740991 + 1"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":12,"type":"request","command":"evaluate","arguments":{"expression":"PRINT(JSON_PARSE(\"1\") otherwise 0)"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":13,"type":"request","command":"continue"}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":14,"type":"request","command":"continue"}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":5}"#,
            r#"{"type":"response","request_seq":4,"command":"evaluate","success":true,"body":{"result":"5","variablesReference":0},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"evaluate","success":true,"body":{"result":"","variablesReference":0},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"evaluate","success":true,"body":{"result":"\"Invalid JSON: expected object key at position 1\"","variablesReference":0},"seq":8}"#,
            r#"{"type":"response","request_seq":7,"command":"evaluate","success":true,"body":{"result":"[7]","variablesReference":0},"seq":9}"#,
            r#"{"type":"response","request_seq":8,"command":"evaluate","success":false,"message":"Runtime Error at line 1:1: 'otherwise' needs a Result, but TO_NUMBER() gave a number","seq":10}"#,
            r#"{"type":"response","request_seq":9,"command":"evaluate","success":true,"body":{"result":"","variablesReference":0},"seq":11}"#,
            r#"{"type":"response","request_seq":10,"command":"evaluate","success":false,"message":"Runtime Error at line 1:45: Division by zero","seq":12}"#,
            r#"{"type":"response","request_seq":11,"command":"evaluate","success":false,"message":"Runtime Error at line 1:1: Integer overflow: the result is outside ±9,007,199,254,740,991","seq":13}"#,
            r#"{"type":"response","request_seq":12,"command":"evaluate","success":false,"message":"syntax error at 1:23 - missing ')' at 'otherwise'","seq":14}"#,
            r#"{"type":"response","request_seq":13,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":15}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":16}"#,
            r#"{"type":"response","request_seq":14,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":17}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"Invalid JSON: expected object key at position 1 2\n"},"seq":18}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":19}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":20}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Java 0.58.0 `DapTest.valuesAreShownAsJson`: variables and evaluated expressions are shown as
/// JSON — a string in quotes, an object as a script writes it — not in PRINT's display form
/// (`{ "test": 'hello' }`); stepping over a call shows what it returned the same way. A value
/// JSON has no form for (Infinity, from a decimal literal past the double range) is in the
/// display form.
#[test]
fn values_are_shown_as_json() {
    let dir = TempDir::new("values_are_shown_as_json");
    let big = format!("1{}.0", "0".repeat(400));
    dir.write("v.tee", format!(concat!(
        "function wrap(s) do\n",
        "    return {{\"wrapped\": s}}\n",
        "end\n",
        "a = {{\"test\": \"hello\", \"list\": [1, \"two\"]}}\n",
        "s = \"text\"\n",
        "e = {{}}\n",
        "n = null\n",
        "big = [{big}]\n",
        "w = wrap(s)\n",
        "PRINT(a)\n",
    ), big = big));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/v.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/v.tee"},"breakpoints":[{"line":9}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":5,"type":"request","command":"variables","arguments":{"variablesReference":1002}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":6,"type":"request","command":"evaluate","arguments":{"expression":"a","context":"hover"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":7,"type":"request","command":"evaluate","arguments":{"expression":"s + \"!\"","context":"repl"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":8,"type":"request","command":"evaluate","arguments":{"expression":"LEN(a.list)","context":"repl"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":9,"type":"request","command":"evaluate","arguments":{"expression":"[big.1, s]","context":"repl"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"seq":10,"type":"request","command":"next","arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"seq":11,"type":"request","command":"variables","arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"seq":12,"type":"request","command":"disconnect","arguments":{}}"#));
    c.until(&[("command", "disconnect")]);
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":9}]},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":5}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: w = wrap(s)","threadId":1,"allThreadsStopped":true},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"variables","success":true,"body":{"variables":[{"name":"a","value":"{\"test\":\"hello\",\"list\":[1,\"two\"]}","variablesReference":0},{"name":"s","value":"\"text\"","variablesReference":0},{"name":"e","value":"{}","variablesReference":0},{"name":"n","value":"null","variablesReference":0},{"name":"big","value":"[ Infinity ]","variablesReference":0}]},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"evaluate","success":true,"body":{"result":"{\"test\":\"hello\",\"list\":[1,\"two\"]}","variablesReference":0},"seq":8}"#,
            r#"{"type":"response","request_seq":7,"command":"evaluate","success":true,"body":{"result":"\"text!\"","variablesReference":0},"seq":9}"#,
            r#"{"type":"response","request_seq":8,"command":"evaluate","success":true,"body":{"result":"2","variablesReference":0},"seq":10}"#,
            r#"{"type":"response","request_seq":9,"command":"evaluate","success":true,"body":{"result":"[ Infinity, 'text' ]","variablesReference":0},"seq":11}"#,
            r#"{"type":"response","request_seq":10,"command":"next","success":true,"body":{},"seq":12}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: PRINT(a)","threadId":1,"allThreadsStopped":true},"seq":13}"#,
            r#"{"type":"response","request_seq":11,"command":"variables","success":true,"body":{"variables":[{"name":"(return) wrap","value":"{\"wrapped\":\"text\"}","variablesReference":0}]},"seq":14}"#,
            r#"{"type":"response","request_seq":12,"command":"disconnect","success":true,"body":{},"seq":15}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Launch `program` (`noDebug` when asked) on a server started with `options` before `--dap`, and
/// run it to its end.
fn run_to_the_end(dir: &TempDir, options: &[&str], program: &str, no_debug: bool) -> DapClient {
    run_to_the_end_with(dir, options, "{}", program, no_debug)
}

/// [`run_to_the_end`] with the `initialize` request's `arguments`.
fn run_to_the_end_with(dir: &TempDir, options: &[&str], initialize: &str, program: &str, no_debug: bool) -> DapClient {
    let mut c = DapClient::spawn_options(&dir.path, options);
    c.send(&format!(r#"{{"seq":1,"type":"request","command":"initialize","arguments":{initialize}}}"#));
    c.until(&[("event", "initialized")]);
    let launch = format!(
        r#"{{"seq":2,"type":"request","command":"launch","arguments":{{"program":"{{DIR}}/{program}"{}}}}}"#,
        if no_debug { r#","noDebug":true"# } else { "" }
    );
    c.send(&dir.fill(&launch));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "terminated")]);
    c.send(&dir.fill(r#"{"seq":4,"type":"request","command":"disconnect","arguments":{}}"#));
    c.until(&[("command", "disconnect")]);
    assert_eq!(c.wait_exit(), 0);
    c
}

/// Java 0.58.0 `DapTest.showShellSendsCommandOutputAsStderrEvents`: `propertee2 --show-shell --dap`
/// sends what SHELL commands print as `stderr` output events while they run; the script's own
/// output is the same, and without the option none of it goes out.
#[test]
fn show_shell_sends_command_output_as_stderr_events() {
    let dir = TempDir::new("show_shell_sends_command_output_as_stderr_events");
    dir.write("sh.tee", "r = SHELL(\"echo one; echo 둘; echo three >&2\")\nPRINT(r.ok)\n");
    for no_debug in [true, false] {
        let mut c = run_to_the_end(&dir, &["--show-shell"], "sh.tee", no_debug);
        assert_eq!(c.outputs("stdout"), "true\n");
        assert_eq!(c.outputs("stderr"), "one\n둘\nthree\n");
        assert_eq!(c.exit_code_event(), Some(0));
        assert_eq!(c.stderr(), "");
    }
    let mut c = run_to_the_end(&dir, &[], "sh.tee", true);
    assert_eq!(c.outputs("stdout"), "true\n");
    assert_eq!(c.outputs("stderr"), "");
    assert_eq!(c.stderr(), "");
}

/// A line longer than 64 KiB goes out in pieces; a character a piece was cut inside waits for its
/// other bytes, so the events read as the command's text (Java `Dap.ShellOutput`).
#[test]
fn show_shell_keeps_a_character_a_long_line_was_cut_inside() {
    let dir = TempDir::new("show_shell_keeps_a_character_a_long_line_was_cut_inside");
    dir.write("long.tee", "r = SHELL(\"yes 한 | head -n 30000 | tr -d '\\\\n'; echo; echo 끝\")\nPRINT(LEN(r.value))\n");
    let mut c = run_to_the_end(&dir, &["--show-shell"], "long.tee", true);
    assert_eq!(c.outputs("stdout"), "30002\n");
    let shown = c.outputs("stderr");
    assert_eq!(shown, format!("{}\n끝\n", "한".repeat(30000)));
    assert!(c.output_events().iter().filter(|(category, _)| category == "stderr").count() >= 2);
    assert_eq!(c.stderr(), "");
}

/// One run of `program` under `--show-result` (or without it): its exit code and its output
/// events, in order.
fn result_run(dir: &TempDir, program: &str, show_result: bool) -> (Option<i64>, Vec<(String, String)>) {
    let options: &[&str] = if show_result { &["--show-result"] } else { &[] };
    let mut c = run_to_the_end(dir, options, program, false);
    assert_eq!(c.stderr(), "");
    (c.exit_code_event(), c.output_events())
}

fn stdout_lines(lines: &[&str]) -> Vec<(String, String)> {
    lines.iter().map(|l| ("stdout".to_string(), format!("{l}\n"))).collect()
}

/// Java 0.58.0 `DapTest.showResultFollowsTheOutput`: `propertee2 --show-result --dap` follows the
/// script's output with its result, as script mode prints it — the top-level `return`, else the
/// `result` global, else `{}`; after a failure the value an `onerror` handler returned, and
/// nothing after a plain one.
#[test]
fn show_result_follows_the_output() {
    let dir = TempDir::new("show_result_follows_the_output");
    dir.write("returns.tee", "PRINT(\"hi\")\nreturn {\"ok\": true, \"name\": \"x\"}\n");
    dir.write("global.tee", "result = [1, 2]\n");
    dir.write("neither.tee", "PRINT(\"only output\")\n");
    dir.write("handled.tee", "onerror e do\n    return {\"failed\": true}\nend\nnope + 1\n");
    dir.write("fails.tee", "PRINT(\"before\")\nnope + 1\n");
    assert_eq!(result_run(&dir, "returns.tee", true), (Some(0), stdout_lines(&["hi", r#"{"ok":true,"name":"x"}"#])));
    assert_eq!(result_run(&dir, "global.tee", true), (Some(0), stdout_lines(&["[1,2]"])));
    assert_eq!(result_run(&dir, "neither.tee", true), (Some(0), stdout_lines(&["only output", "{}"])));
    assert_eq!(
        result_run(&dir, "handled.tee", true),
        (Some(1), stdout_lines(&["Runtime error: Runtime Error at line 4:1: Variable 'nope' is not defined", r#"{"failed":true}"#]))
    );
    assert_eq!(
        result_run(&dir, "fails.tee", true),
        (Some(1), stdout_lines(&["before", "Runtime error: Runtime Error at line 2:1: Variable 'nope' is not defined"]))
    );
    assert_eq!(result_run(&dir, "returns.tee", false), (Some(0), stdout_lines(&["hi"]))); // without the option
}

/// What else `--show-result` reports under `--dap`, as script mode does: a result JSON cannot hold
/// goes out on `stderr`, exit 1; a result that cannot be read is the run's runtime error on
/// `stdout`, exit 1.
#[test]
fn show_result_under_dap_reports_as_script_mode() {
    let dir = TempDir::new("show_result_under_dap_reports_as_script_mode");
    dir.write("inf.tee", format!("PRINT(\"a\")\nreturn [1, 1{}.0]\n", "0".repeat(400)));
    dir.write("data.txt", "a\nb\n");
    dir.write("unread.tee", "result = FILE_LINES(\"{DIR}/data.txt\")\nSHELL(\"rm '{DIR}/data.txt'\")\nPRINT(\"p\")\n");
    let unread = dir.fill(&std::fs::read_to_string(dir.path.join("unread.tee")).unwrap());
    dir.write("unread.tee", unread);
    assert_eq!(
        result_run(&dir, "inf.tee", true),
        (
            Some(1),
            vec![
                ("stdout".to_string(), "a\n".to_string()),
                ("stderr".to_string(), "propertee2: the result contains Infinity at result.2, which JSON cannot represent\n".to_string()),
            ]
        )
    );
    let (code, events) = result_run(&dir, "unread.tee", true);
    let events: Vec<(String, String)> = events.into_iter().map(|(c, o)| (c, dir.mask(&o))).collect();
    assert_eq!(
        (code, events),
        (
            Some(1),
            stdout_lines(&[
                "p",
                "Runtime error: Runtime Error: FILE_LINES() cannot read '{DIR}/data.txt': it was deleted after FILE_LINES() was called"
            ])
        )
    );
}

/// Rust only (R-DAP-6): a client that reports progress (`supportsProgressReporting` in
/// `initialize`) gets the threads' `PROGRESS` as DAP progress events — one progress for each thread
/// that gives any, started by its first call (titled with its key, `main` for the main thread, and
/// in a monitor body the thread that runs the block), updated when the message changes, ended with
/// the thread (the main thread's with the script) — in order with the output. A client that does
/// not report progress gets none, as from the jar.
#[test]
fn progress_events_for_a_client_that_reports_progress() {
    let dir = TempDir::new("progress_events_for_a_client_that_reports_progress");
    dir.write(
        "p.tee",
        "function work(n) do\n    loop i in [1..n] do\n        PROGRESS(i + \"/\" + n)\n    end\n    PROGRESS(n + \"/\" + n)\n    return n\nend\n\
         PROGRESS(\"start\")\nmulti r do\n    thread a: work(2)\n    thread b: work(1)\n    thread quiet: LEN([])\nmonitor 10\n\
         \x20   if r.a.status == \"done\" and r.b.status == \"done\" and r.quiet.status == \"done\" then\n\
         \x20       PROGRESS({\"ended\": r.a.status})\n    end\nend\nPRINT(r.a.value, r.b.value)\nPROGRESS({\"done\": true})\n",
    );
    let seen = |c: &DapClient| -> Vec<String> {
        c.received
            .iter()
            .filter(|b| ["\"event\":\"progress", "\"event\":\"output\"", "\"event\":\"exited\""].iter().any(|e| b.contains(e)))
            .map(|b| b[..b.rfind(",\"seq\":").expect("seq")].to_string())
            .collect()
    };
    let output = r#"{"type":"event","event":"output","body":{"category":"stdout","output":"2 1\n"}"#;
    let exited = r#"{"type":"event","event":"exited","body":{"exitCode":0}"#;
    for no_debug in [true, false] {
        let c = run_to_the_end(&dir, &[], "p.tee", no_debug);
        assert_eq!(seen(&c), [output, exited]);
        if is_reference() {
            continue;
        }
        let mut c = run_to_the_end_with(&dir, &[], r#"{"supportsProgressReporting":true}"#, "p.tee", no_debug);
        assert_eq!(
            seen(&c),
            [
                r#"{"type":"event","event":"progressStart","body":{"progressId":"thread-1","title":"main","message":"start"}"#,
                r#"{"type":"event","event":"progressStart","body":{"progressId":"thread-2","title":"a","message":"1/2"}"#,
                r#"{"type":"event","event":"progressStart","body":{"progressId":"thread-3","title":"b","message":"1/1"}"#,
                r#"{"type":"event","event":"progressUpdate","body":{"progressId":"thread-2","message":"2/2"}"#,
                r#"{"type":"event","event":"progressEnd","body":{"progressId":"thread-3"}"#,
                r#"{"type":"event","event":"progressEnd","body":{"progressId":"thread-2"}"#,
                r#"{"type":"event","event":"progressUpdate","body":{"progressId":"thread-1","message":"{ \"ended\": 'done' }"}"#,
                output,
                r#"{"type":"event","event":"progressUpdate","body":{"progressId":"thread-1","message":"{ \"done\": true }"}"#,
                r#"{"type":"event","event":"progressEnd","body":{"progressId":"thread-1"}"#,
                exited,
            ],
            "noDebug {no_debug}"
        );
        assert_eq!(c.stderr(), "");
    }
}
