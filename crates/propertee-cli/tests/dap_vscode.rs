//! The DAP request sequences VS Code (extension 0.6.1, `DebugAdapterExecutable(command,
//! [...commandArgs, "--dap"])`) sends, replayed over the server's stdio: VS Code's `initialize`
//! arguments, launch configurations as the extension resolves them (`type`, `request`, `name`,
//! `program`, `props`, `args`, `noDebug`, `command`, `commandArgs`, `__configurationTarget`,
//! `__sessionId`), per-source `setBreakpoints` before `launch` (VS Code sends them while handling
//! `initialized`), `configurationDone`, then on each stop `threads`, `stackTrace` with
//! `startFrame`/`levels`, `scopes`, `variables`, and `evaluate` in the hover, watch and repl
//! contexts; stepping, `pause`, the stop button (`terminate`) and the `disconnect` VS Code sends
//! after `terminated`. Requests that must wait for an event are sent after it (VS Code itself
//! pipelines `threads` right behind `configurationDone`, which only reorders messages). Every
//! expected transcript is the Java reference's (0.47.0) byte for byte; run them against the jar
//! with `PROPERTEE2_CMD="java -jar …/propertee2.jar" cargo test -p propertee-cli --test dap_vscode
//! -- --include-ignored`.

mod common;
use common::*;

/// F5 on a script importing a module: breakpoints in both sources set before `launch`, hover/watch/repl
/// `evaluate`, `stepIn` onto a module breakpoint, `next`, `stepOut` onto a breakpoint line (the crossed
/// return is dropped), breakpoints removed mid-run, then the `disconnect` VS Code sends after `terminated`.
#[test]
fn vscode_debug_session_with_module_breakpoints_stepping_and_evaluate() {
    let dir = TempDir::new("vscode_debug_session_with_module_breakpoints_stepping_and_evaluate");
    dir.write("main.tee", concat!(
        "import lib.calc as c\n",
        "total = 0\n",
        "loop i in [1, 2, 3] do\n",
        "    total = total + c::twice(i)\n",
        "end\n",
        "PRINT(\"total:\", total, ::width, _ARGS)\n",
    ));
    dir.write("lib/calc.tee", concat!(
        "function twice(n) do\n",
        "    m = n * 2\n",
        "    return m\n",
        "end\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"command":"initialize","type":"request","seq":1,"arguments":{"clientID":"vscode","clientName":"Visual Studio Code","adapterID":"propertee","pathFormat":"path","linesStartAt1":true,"columnsStartAt1":true,"supportsVariableType":true,"supportsVariablePaging":true,"supportsRunInTerminalRequest":true,"locale":"en","supportsProgressReporting":true,"supportsInvalidatedEvent":true,"supportsMemoryReferences":true,"supportsArgsCanBeInterpretedByShell":true,"supportsMemoryEvent":true,"supportsStartDebuggingRequest":true,"supportsANSIStyling":true}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"command":"setBreakpoints","type":"request","seq":2,"arguments":{"source":{"name":"main.tee","path":"{DIR}/main.tee"},"lines":[4],"breakpoints":[{"line":4}],"sourceModified":false}}"#));
    c.send(&dir.fill(r#"{"command":"setBreakpoints","type":"request","seq":3,"arguments":{"source":{"name":"calc.tee","path":"{DIR}/lib/calc.tee"},"lines":[2],"breakpoints":[{"line":2}],"sourceModified":false}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"command":"launch","type":"request","seq":4,"arguments":{"type":"propertee","request":"launch","name":"Run ProperTee script","program":"{DIR}/main.tee","command":"propertee2","commandArgs":[],"__configurationTarget":5,"__sessionId":"7f3c2a9e-1b2d-4c5e-8f90-a1b2c3d4e5f6","props":{"width":100},"args":["a b","c"]}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"command":"configurationDone","type":"request","seq":5}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"command":"threads","type":"request","seq":6}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"command":"stackTrace","type":"request","seq":7,"arguments":{"threadId":1,"startFrame":0,"levels":20}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"command":"scopes","type":"request","seq":8,"arguments":{"frameId":0}}"#));
    c.until(&[("command", "scopes")]);
    c.send(&dir.fill(r#"{"command":"variables","type":"request","seq":9,"arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"command":"variables","type":"request","seq":10,"arguments":{"variablesReference":1002}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"command":"evaluate","type":"request","seq":11,"arguments":{"expression":"total","frameId":0,"context":"hover"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"command":"evaluate","type":"request","seq":12,"arguments":{"expression":"i * 10","frameId":0,"context":"watch"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"command":"evaluate","type":"request","seq":13,"arguments":{"expression":"PRINT(\"from repl\", i)","frameId":0,"context":"repl"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"command":"evaluate","type":"request","seq":14,"arguments":{"expression":"missing","frameId":0,"context":"watch"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"command":"stepIn","type":"request","seq":15,"arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"command":"threads","type":"request","seq":16}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"command":"stackTrace","type":"request","seq":17,"arguments":{"threadId":1,"startFrame":0,"levels":20}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"command":"scopes","type":"request","seq":18,"arguments":{"frameId":0}}"#));
    c.until(&[("command", "scopes")]);
    c.send(&dir.fill(r#"{"command":"variables","type":"request","seq":19,"arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"command":"next","type":"request","seq":20,"arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"command":"stepOut","type":"request","seq":21,"arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"command":"threads","type":"request","seq":22}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"command":"stackTrace","type":"request","seq":23,"arguments":{"threadId":1,"startFrame":0,"levels":20}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"command":"scopes","type":"request","seq":24,"arguments":{"frameId":0}}"#));
    c.until(&[("command", "scopes")]);
    c.send(&dir.fill(r#"{"command":"variables","type":"request","seq":25,"arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"command":"setBreakpoints","type":"request","seq":26,"arguments":{"source":{"name":"calc.tee","path":"{DIR}/lib/calc.tee"},"lines":[],"breakpoints":[],"sourceModified":false}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"command":"continue","type":"request","seq":27,"arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"command":"setBreakpoints","type":"request","seq":28,"arguments":{"source":{"name":"main.tee","path":"{DIR}/main.tee"},"lines":[],"breakpoints":[],"sourceModified":false}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"command":"continue","type":"request","seq":29,"arguments":{"threadId":1}}"#));
    c.until(&[("event", "terminated")]);
    c.send(&dir.fill(r#"{"command":"disconnect","type":"request","seq":30,"arguments":{"terminateDebuggee":false}}"#));
    c.until(&[("command", "disconnect")]);
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":4}]},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":2}]},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"launch","success":true,"body":{},"seq":5}"#,
            r#"{"type":"response","request_seq":5,"command":"configurationDone","success":true,"body":{},"seq":6}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: total = total + c::twice(i)","threadId":1,"allThreadsStopped":true},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":8}"#,
            r#"{"type":"response","request_seq":7,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"main","line":4,"column":5,"source":{"name":"main.tee","path":"{DIR}/main.tee"}}],"totalFrames":1},"seq":9}"#,
            r#"{"type":"response","request_seq":8,"command":"scopes","success":true,"body":{"scopes":[{"name":"Locals","variablesReference":1001,"expensive":false},{"name":"Globals","variablesReference":1002,"expensive":false}]},"seq":10}"#,
            r#"{"type":"response","request_seq":9,"command":"variables","success":true,"body":{"variables":[]},"seq":11}"#,
            r#"{"type":"response","request_seq":10,"command":"variables","success":true,"body":{"variables":[{"name":"total","value":"0","variablesReference":0},{"name":"i","value":"1","variablesReference":0}]},"seq":12}"#,
            r#"{"type":"response","request_seq":11,"command":"evaluate","success":true,"body":{"result":"0","variablesReference":0},"seq":13}"#,
            r#"{"type":"response","request_seq":12,"command":"evaluate","success":true,"body":{"result":"10","variablesReference":0},"seq":14}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"from repl 1\n"},"seq":15}"#,
            r#"{"type":"response","request_seq":13,"command":"evaluate","success":true,"body":{"result":"{}","variablesReference":0},"seq":16}"#,
            r#"{"type":"response","request_seq":14,"command":"evaluate","success":false,"message":"Runtime Error at line 1:1: Variable 'missing' is not defined","seq":17}"#,
            r#"{"type":"response","request_seq":15,"command":"stepIn","success":true,"body":{},"seq":18}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: m = n * 2","threadId":1,"allThreadsStopped":true},"seq":19}"#,
            r#"{"type":"response","request_seq":16,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":20}"#,
            r#"{"type":"response","request_seq":17,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"twice","line":2,"column":5,"source":{"name":"calc.tee","path":"{DIR}/lib/calc.tee"}},{"id":1,"name":"main","line":4,"column":21,"source":{"name":"main.tee","path":"{DIR}/main.tee"}}],"totalFrames":2},"seq":21}"#,
            r#"{"type":"response","request_seq":18,"command":"scopes","success":true,"body":{"scopes":[{"name":"Locals","variablesReference":1001,"expensive":false},{"name":"Globals","variablesReference":1002,"expensive":false}]},"seq":22}"#,
            r#"{"type":"response","request_seq":19,"command":"variables","success":true,"body":{"variables":[{"name":"n","value":"1","variablesReference":0}]},"seq":23}"#,
            r#"{"type":"response","request_seq":20,"command":"next","success":true,"body":{},"seq":24}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: return m","threadId":1,"allThreadsStopped":true},"seq":25}"#,
            r#"{"type":"response","request_seq":21,"command":"stepOut","success":true,"body":{},"seq":26}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: total = total + c::twice(i)","threadId":1,"allThreadsStopped":true},"seq":27}"#,
            r#"{"type":"response","request_seq":22,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":28}"#,
            r#"{"type":"response","request_seq":23,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"main","line":4,"column":5,"source":{"name":"main.tee","path":"{DIR}/main.tee"}}],"totalFrames":1},"seq":29}"#,
            r#"{"type":"response","request_seq":24,"command":"scopes","success":true,"body":{"scopes":[{"name":"Locals","variablesReference":1001,"expensive":false},{"name":"Globals","variablesReference":1002,"expensive":false}]},"seq":30}"#,
            r#"{"type":"response","request_seq":25,"command":"variables","success":true,"body":{"variables":[]},"seq":31}"#,
            r#"{"type":"response","request_seq":26,"command":"setBreakpoints","success":true,"body":{"breakpoints":[]},"seq":32}"#,
            r#"{"type":"response","request_seq":27,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":33}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: total = total + c::twice(i)","threadId":1,"allThreadsStopped":true},"seq":34}"#,
            r#"{"type":"response","request_seq":28,"command":"setBreakpoints","success":true,"body":{"breakpoints":[]},"seq":35}"#,
            r#"{"type":"response","request_seq":29,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":36}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"total: 12 100 [ 'a b', 'c' ]\n"},"seq":37}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":38}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":39}"#,
            r#"{"type":"response","request_seq":30,"command":"disconnect","success":true,"body":{},"seq":40}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// Ctrl+F5 (`noDebug: true`): VS Code sends no breakpoints; the `debug` statement is a no-op.
#[test]
fn vscode_run_without_debugging() {
    let dir = TempDir::new("vscode_run_without_debugging");
    dir.write("run.tee", concat!(
        "debug\n",
        "PRINT(\"ran\", _ARGS)\n",
        "x = 1\n",
        "PRINT(\"x is\", x)\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"command":"initialize","type":"request","seq":1,"arguments":{"clientID":"vscode","clientName":"Visual Studio Code","adapterID":"propertee","pathFormat":"path","linesStartAt1":true,"columnsStartAt1":true,"supportsVariableType":true,"supportsVariablePaging":true,"supportsRunInTerminalRequest":true,"locale":"en","supportsProgressReporting":true,"supportsInvalidatedEvent":true,"supportsMemoryReferences":true,"supportsArgsCanBeInterpretedByShell":true,"supportsMemoryEvent":true,"supportsStartDebuggingRequest":true,"supportsANSIStyling":true}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"command":"launch","type":"request","seq":2,"arguments":{"type":"propertee","request":"launch","name":"Run ProperTee script","program":"{DIR}/run.tee","command":"propertee2","commandArgs":[],"__configurationTarget":5,"__sessionId":"7f3c2a9e-1b2d-4c5e-8f90-a1b2c3d4e5f6","noDebug":true,"args":["x"]}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"command":"configurationDone","type":"request","seq":3}"#));
    c.until(&[("event", "terminated")]);
    c.send(&dir.fill(r#"{"command":"threads","type":"request","seq":4}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"command":"disconnect","type":"request","seq":5,"arguments":{"terminateDebuggee":false}}"#));
    c.until(&[("command", "disconnect")]);
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"ran [ 'x' ]\n"},"seq":5}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"x is 1\n"},"seq":6}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":7}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":8}"#,
            r#"{"type":"response","request_seq":4,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":9}"#,
            r#"{"type":"response","request_seq":5,"command":"disconnect","success":true,"body":{},"seq":10}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// The stop button while paused at a breakpoint: `terminate` ends the process (nothing more is sent).
#[test]
fn vscode_stop_button_while_paused() {
    let dir = TempDir::new("vscode_stop_button_while_paused");
    dir.write("run.tee", concat!(
        "debug\n",
        "PRINT(\"ran\", _ARGS)\n",
        "x = 1\n",
        "PRINT(\"x is\", x)\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"command":"initialize","type":"request","seq":1,"arguments":{"clientID":"vscode","clientName":"Visual Studio Code","adapterID":"propertee","pathFormat":"path","linesStartAt1":true,"columnsStartAt1":true,"supportsVariableType":true,"supportsVariablePaging":true,"supportsRunInTerminalRequest":true,"locale":"en","supportsProgressReporting":true,"supportsInvalidatedEvent":true,"supportsMemoryReferences":true,"supportsArgsCanBeInterpretedByShell":true,"supportsMemoryEvent":true,"supportsStartDebuggingRequest":true,"supportsANSIStyling":true}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"command":"launch","type":"request","seq":2,"arguments":{"type":"propertee","request":"launch","name":"Run ProperTee script","program":"{DIR}/run.tee","command":"propertee2","commandArgs":[],"__configurationTarget":5,"__sessionId":"7f3c2a9e-1b2d-4c5e-8f90-a1b2c3d4e5f6"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"command":"setBreakpoints","type":"request","seq":3,"arguments":{"source":{"name":"run.tee","path":"{DIR}/run.tee"},"lines":[3],"breakpoints":[{"line":3}],"sourceModified":false}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"command":"configurationDone","type":"request","seq":4}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"command":"threads","type":"request","seq":5}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"command":"stackTrace","type":"request","seq":6,"arguments":{"threadId":1,"startFrame":0,"levels":20}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"command":"scopes","type":"request","seq":7,"arguments":{"frameId":0}}"#));
    c.until(&[("command", "scopes")]);
    c.send(&dir.fill(r#"{"command":"variables","type":"request","seq":8,"arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"command":"continue","type":"request","seq":9,"arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"command":"terminate","type":"request","seq":10,"arguments":{"restart":false}}"#));
    c.until(&[("command", "terminate")]);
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
            r#"{"type":"response","request_seq":5,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"main","line":1,"column":1,"source":{"name":"run.tee","path":"{DIR}/run.tee"}}],"totalFrames":1},"seq":8}"#,
            r#"{"type":"response","request_seq":7,"command":"scopes","success":true,"body":{"scopes":[{"name":"Locals","variablesReference":1001,"expensive":false},{"name":"Globals","variablesReference":1002,"expensive":false}]},"seq":9}"#,
            r#"{"type":"response","request_seq":8,"command":"variables","success":true,"body":{"variables":[]},"seq":10}"#,
            r#"{"type":"response","request_seq":9,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":11}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"ran []\n"},"seq":12}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: x = 1","threadId":1,"allThreadsStopped":true},"seq":13}"#,
            r#"{"type":"response","request_seq":10,"command":"terminate","success":true,"body":{},"seq":14}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// While the script runs (sleeping): `threads`, the pause button (unsupported), console `evaluate`,
/// `stackTrace` and `variables` have nothing paused to show; then the stop button.
#[test]
fn vscode_requests_while_running() {
    let dir = TempDir::new("vscode_requests_while_running");
    dir.write("sleep.tee", concat!(
        "SLEEP(30000)\n",
        "PRINT(\"woke\")\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"command":"initialize","type":"request","seq":1,"arguments":{"clientID":"vscode","clientName":"Visual Studio Code","adapterID":"propertee","pathFormat":"path","linesStartAt1":true,"columnsStartAt1":true,"supportsVariableType":true,"supportsVariablePaging":true,"supportsRunInTerminalRequest":true,"locale":"en","supportsProgressReporting":true,"supportsInvalidatedEvent":true,"supportsMemoryReferences":true,"supportsArgsCanBeInterpretedByShell":true,"supportsMemoryEvent":true,"supportsStartDebuggingRequest":true,"supportsANSIStyling":true}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"command":"launch","type":"request","seq":2,"arguments":{"type":"propertee","request":"launch","name":"Run ProperTee script","program":"{DIR}/sleep.tee","command":"propertee2","commandArgs":[],"__configurationTarget":5,"__sessionId":"7f3c2a9e-1b2d-4c5e-8f90-a1b2c3d4e5f6"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"command":"configurationDone","type":"request","seq":3}"#));
    c.until(&[("command", "configurationDone")]);
    c.send(&dir.fill(r#"{"command":"threads","type":"request","seq":4}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"command":"pause","type":"request","seq":5,"arguments":{"threadId":1}}"#));
    c.until(&[("command", "pause")]);
    c.send(&dir.fill(r#"{"command":"evaluate","type":"request","seq":6,"arguments":{"expression":"1 + 1","context":"repl"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"command":"stackTrace","type":"request","seq":7,"arguments":{"threadId":1,"startFrame":0,"levels":20}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"command":"variables","type":"request","seq":8,"arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"command":"terminate","type":"request","seq":9,"arguments":{"restart":false}}"#));
    c.until(&[("command", "terminate")]);
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":5}"#,
            r#"{"type":"response","request_seq":5,"command":"pause","success":false,"message":"pause is not supported — a ProperTee run breaks at debug statements, breakpoints, and steps","seq":6}"#,
            r#"{"type":"response","request_seq":6,"command":"evaluate","success":false,"message":"not paused","seq":7}"#,
            r#"{"type":"response","request_seq":7,"command":"stackTrace","success":true,"body":{"stackFrames":[],"totalFrames":0},"seq":8}"#,
            r#"{"type":"response","request_seq":8,"command":"variables","success":true,"body":{"variables":[]},"seq":9}"#,
            r#"{"type":"response","request_seq":9,"command":"terminate","success":true,"body":{},"seq":10}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// A 26-frame stack: `startFrame`/`levels` are ignored (every frame, every time, as Java), `scopes` of any
/// frame are the paused frame's, `variables` paging arguments are ignored, another thread has no frames;
/// then `disconnect` with `terminateDebuggee` while paused.
#[test]
fn vscode_deep_stack_paging_and_other_frames() {
    let dir = TempDir::new("vscode_deep_stack_paging_and_other_frames");
    dir.write("deep.tee", concat!(
        "function f(n) do\n",
        "    if n == 0 then\n",
        "        debug\n",
        "        return 0\n",
        "    end\n",
        "    return 1 + f(n - 1)\n",
        "end\n",
        "PRINT(f(24))\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"command":"initialize","type":"request","seq":1,"arguments":{"clientID":"vscode","clientName":"Visual Studio Code","adapterID":"propertee","pathFormat":"path","linesStartAt1":true,"columnsStartAt1":true,"supportsVariableType":true,"supportsVariablePaging":true,"supportsRunInTerminalRequest":true,"locale":"en","supportsProgressReporting":true,"supportsInvalidatedEvent":true,"supportsMemoryReferences":true,"supportsArgsCanBeInterpretedByShell":true,"supportsMemoryEvent":true,"supportsStartDebuggingRequest":true,"supportsANSIStyling":true}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"command":"launch","type":"request","seq":2,"arguments":{"type":"propertee","request":"launch","name":"Run ProperTee script","program":"{DIR}/deep.tee","command":"propertee2","commandArgs":[],"__configurationTarget":5,"__sessionId":"7f3c2a9e-1b2d-4c5e-8f90-a1b2c3d4e5f6"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"command":"configurationDone","type":"request","seq":3}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"command":"threads","type":"request","seq":4}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"command":"stackTrace","type":"request","seq":5,"arguments":{"threadId":1,"startFrame":0,"levels":20}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"command":"stackTrace","type":"request","seq":6,"arguments":{"threadId":1,"startFrame":20,"levels":20}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"command":"scopes","type":"request","seq":7,"arguments":{"frameId":3}}"#));
    c.until(&[("command", "scopes")]);
    c.send(&dir.fill(r#"{"command":"variables","type":"request","seq":8,"arguments":{"variablesReference":1001,"filter":"named","start":0,"count":10}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"command":"stackTrace","type":"request","seq":9,"arguments":{"threadId":2}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"command":"disconnect","type":"request","seq":10,"arguments":{"restart":false,"terminateDebuggee":true}}"#));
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
            r#"{"type":"response","request_seq":4,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"f","line":3,"column":9,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":1,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":2,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":3,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":4,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":5,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":6,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":7,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":8,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":9,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":10,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":11,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":12,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":13,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":14,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":15,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":16,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":17,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":18,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":19,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":20,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":21,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":22,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":23,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":24,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":25,"name":"main","line":8,"column":7,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}}],"totalFrames":26},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"f","line":3,"column":9,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":1,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":2,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":3,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":4,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":5,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":6,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":7,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":8,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":9,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":10,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":11,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":12,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":13,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":14,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":15,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":16,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":17,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":18,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":19,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":20,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":21,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":22,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":23,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":24,"name":"f","line":6,"column":16,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}},{"id":25,"name":"main","line":8,"column":7,"source":{"name":"deep.tee","path":"{DIR}/deep.tee"}}],"totalFrames":26},"seq":8}"#,
            r#"{"type":"response","request_seq":7,"command":"scopes","success":true,"body":{"scopes":[{"name":"Locals","variablesReference":1001,"expensive":false},{"name":"Globals","variablesReference":1002,"expensive":false}]},"seq":9}"#,
            r#"{"type":"response","request_seq":8,"command":"variables","success":true,"body":{"variables":[{"name":"n","value":"0","variablesReference":0}]},"seq":10}"#,
            r#"{"type":"response","request_seq":9,"command":"stackTrace","success":true,"body":{"stackFrames":[],"totalFrames":0},"seq":11}"#,
            r#"{"type":"response","request_seq":10,"command":"disconnect","success":true,"body":{},"seq":12}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// `setBreakpoints` and `configurationDone` before `launch`: the run starts at `launch`, with the stashed
/// breakpoints.
#[test]
fn configuration_done_before_launch() {
    let dir = TempDir::new("configuration_done_before_launch");
    dir.write("run.tee", concat!(
        "debug\n",
        "PRINT(\"ran\", _ARGS)\n",
        "x = 1\n",
        "PRINT(\"x is\", x)\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"command":"initialize","type":"request","seq":1,"arguments":{"clientID":"vscode","adapterID":"propertee"}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"command":"setBreakpoints","type":"request","seq":2,"arguments":{"source":{"path":"{DIR}/run.tee"},"breakpoints":[{"line":3}]}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"command":"configurationDone","type":"request","seq":3}"#));
    c.until(&[("command", "configurationDone")]);
    c.send(&dir.fill(r#"{"command":"threads","type":"request","seq":4}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"command":"launch","type":"request","seq":5,"arguments":{"program":"{DIR}/run.tee","args":["late"]}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"command":"continue","type":"request","seq":6,"arguments":{"threadId":1}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"command":"variables","type":"request","seq":7,"arguments":{"variablesReference":1002}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"command":"continue","type":"request","seq":8,"arguments":{"threadId":1}}"#));
    c.until(&[("event", "terminated")]);
    c.send(&dir.fill(r#"{"command":"disconnect","type":"request","seq":9,"arguments":{"terminateDebuggee":false}}"#));
    c.until(&[("command", "disconnect")]);
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":3}]},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":5}"#,
            r#"{"type":"response","request_seq":5,"command":"launch","success":true,"body":{},"seq":6}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":8}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"ran [ 'late' ]\n"},"seq":9}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: x = 1","threadId":1,"allThreadsStopped":true},"seq":10}"#,
            r#"{"type":"response","request_seq":7,"command":"variables","success":true,"body":{"variables":[]},"seq":11}"#,
            r#"{"type":"response","request_seq":8,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":12}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"x is 1\n"},"seq":13}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":14}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":15}"#,
            r#"{"type":"response","request_seq":9,"command":"disconnect","success":true,"body":{},"seq":16}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}

/// A breakpoint in a function two `multi` workers run: each stop exposes its worker thread (`threads`,
/// `stackTrace` for it; none for main), and `next` on worker 1 ends at worker 2's breakpoint (any
/// break disarms the step).
#[test]
fn vscode_worker_breakpoints() {
    let dir = TempDir::new("vscode_worker_breakpoints");
    dir.write("workers.tee", concat!(
        "function work(n) do\n",
        "    v = n * 10\n",
        "    return v\n",
        "end\n",
        "total = 0\n",
        "multi r do\n",
        "    thread a: work(1)\n",
        "    thread b: work(2)\n",
        "end\n",
        "PRINT(r.a.value + r.b.value)\n",
    ));
    let mut c = DapClient::spawn(&dir.path);
    c.send(&dir.fill(r#"{"command":"initialize","type":"request","seq":1,"arguments":{"clientID":"vscode","clientName":"Visual Studio Code","adapterID":"propertee","pathFormat":"path","linesStartAt1":true,"columnsStartAt1":true,"supportsVariableType":true,"supportsVariablePaging":true,"supportsRunInTerminalRequest":true,"locale":"en","supportsProgressReporting":true,"supportsInvalidatedEvent":true,"supportsMemoryReferences":true,"supportsArgsCanBeInterpretedByShell":true,"supportsMemoryEvent":true,"supportsStartDebuggingRequest":true,"supportsANSIStyling":true}}"#));
    c.until(&[("event", "initialized")]);
    c.send(&dir.fill(r#"{"command":"setBreakpoints","type":"request","seq":2,"arguments":{"source":{"name":"workers.tee","path":"{DIR}/workers.tee"},"lines":[2],"breakpoints":[{"line":2}],"sourceModified":false}}"#));
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir.fill(r#"{"command":"launch","type":"request","seq":3,"arguments":{"type":"propertee","request":"launch","name":"Run ProperTee script","program":"{DIR}/workers.tee","command":"propertee2","commandArgs":[],"__configurationTarget":5,"__sessionId":"7f3c2a9e-1b2d-4c5e-8f90-a1b2c3d4e5f6"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"command":"configurationDone","type":"request","seq":4}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"command":"threads","type":"request","seq":5}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"command":"stackTrace","type":"request","seq":6,"arguments":{"threadId":2,"startFrame":0,"levels":20}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"command":"stackTrace","type":"request","seq":7,"arguments":{"threadId":1,"startFrame":0,"levels":20}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"command":"scopes","type":"request","seq":8,"arguments":{"frameId":0}}"#));
    c.until(&[("command", "scopes")]);
    c.send(&dir.fill(r#"{"command":"variables","type":"request","seq":9,"arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"command":"evaluate","type":"request","seq":10,"arguments":{"expression":"n","frameId":0,"context":"hover"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"command":"next","type":"request","seq":11,"arguments":{"threadId":2}}"#));
    c.until(&[("event", "stopped")]);
    c.send(&dir.fill(r#"{"command":"threads","type":"request","seq":12}"#));
    c.until(&[("command", "threads")]);
    c.send(&dir.fill(r#"{"command":"stackTrace","type":"request","seq":13,"arguments":{"threadId":3,"startFrame":0,"levels":20}}"#));
    c.until(&[("command", "stackTrace")]);
    c.send(&dir.fill(r#"{"command":"variables","type":"request","seq":14,"arguments":{"variablesReference":1001}}"#));
    c.until(&[("command", "variables")]);
    c.send(&dir.fill(r#"{"command":"evaluate","type":"request","seq":15,"arguments":{"expression":"::total","frameId":0,"context":"watch"}}"#));
    c.until(&[("command", "evaluate")]);
    c.send(&dir.fill(r#"{"command":"continue","type":"request","seq":16,"arguments":{"threadId":3}}"#));
    c.until(&[("event", "terminated")]);
    c.send(&dir.fill(r#"{"command":"disconnect","type":"request","seq":17,"arguments":{"terminateDebuggee":false}}"#));
    c.until(&[("command", "disconnect")]);
    assert_eq!(c.wait_exit(), 0);
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#,
            r#"{"type":"event","event":"initialized","body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":2,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":2}]},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"launch","success":true,"body":{},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":5}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: v = n * 10","threadId":2,"allThreadsStopped":true},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"},{"id":2,"name":"work (worker 1)"}]},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"work","line":2,"column":5,"source":{"name":"workers.tee","path":"{DIR}/workers.tee"}},{"id":1,"name":"main","line":7,"column":15,"source":{"name":"workers.tee","path":"{DIR}/workers.tee"}}],"totalFrames":2},"seq":8}"#,
            r#"{"type":"response","request_seq":7,"command":"stackTrace","success":true,"body":{"stackFrames":[],"totalFrames":0},"seq":9}"#,
            r#"{"type":"response","request_seq":8,"command":"scopes","success":true,"body":{"scopes":[{"name":"Locals","variablesReference":1001,"expensive":false},{"name":"Globals","variablesReference":1002,"expensive":false}]},"seq":10}"#,
            r#"{"type":"response","request_seq":9,"command":"variables","success":true,"body":{"variables":[{"name":"n","value":"1","variablesReference":0}]},"seq":11}"#,
            r#"{"type":"response","request_seq":10,"command":"evaluate","success":true,"body":{"result":"1","variablesReference":0},"seq":12}"#,
            r#"{"type":"response","request_seq":11,"command":"next","success":true,"body":{},"seq":13}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: v = n * 10","threadId":3,"allThreadsStopped":true},"seq":14}"#,
            r#"{"type":"response","request_seq":12,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"},{"id":3,"name":"work (worker 2)"}]},"seq":15}"#,
            r#"{"type":"response","request_seq":13,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"work","line":2,"column":5,"source":{"name":"workers.tee","path":"{DIR}/workers.tee"}},{"id":1,"name":"main","line":8,"column":15,"source":{"name":"workers.tee","path":"{DIR}/workers.tee"}}],"totalFrames":2},"seq":16}"#,
            r#"{"type":"response","request_seq":14,"command":"variables","success":true,"body":{"variables":[{"name":"n","value":"2","variablesReference":0}]},"seq":17}"#,
            r#"{"type":"response","request_seq":15,"command":"evaluate","success":true,"body":{"result":"0","variablesReference":0},"seq":18}"#,
            r#"{"type":"response","request_seq":16,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":19}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"30\n"},"seq":20}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":21}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":22}"#,
            r#"{"type":"response","request_seq":17,"command":"disconnect","success":true,"body":{},"seq":23}"#,
        ],
    );
    assert_eq!(c.stderr(), "");
}
