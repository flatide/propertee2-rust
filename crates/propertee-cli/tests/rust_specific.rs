//! Behaviour of the Rust build that deliberately differs from (or does not exist in) the Java
//! reference: the interpreter stack size knob, the call-depth error where Java's stack overflows
//! before its depth limit, the clean failure on DAP frames Java crashes on, the ordinary errors
//! for absurd REPL paths Java crashes on, a `multi` evaluated at a paused frame that would
//! start threads, and an `onerror` handler's value JSON cannot hold under `--result-only`. Skipped when the tests run against the reference (`PROPERTEE2_CMD`).

mod common;
use common::*;

/// `PROPERTEE_STACK_MB` sizes the interpreter threads; a bad value is reported and ignored, one
/// below the minimum is reported and raised to it.
#[test]
fn stack_size_variable() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("stack-env");
    let r = run_env(&dir.path, &["-v".to_string()], b"", &[("PROPERTEE_STACK_MB", "lots")]);
    assert_eq!(r.code, 0);
    assert!(r.stdout.starts_with("propertee2 "));
    assert_eq!(r.stderr, "propertee2: ignoring PROPERTEE_STACK_MB=lots (not a positive number of MiB); using 64\n");
    let r = run_env(&dir.path, &["-v".to_string()], b"", &[("PROPERTEE_STACK_MB", "2")]);
    assert_eq!(r.code, 0);
    assert_eq!(r.stderr, "propertee2: PROPERTEE_STACK_MB=2 is below the minimum of 4 MiB; using 4\n");
    let r = run_env(&dir.path, &["-v".to_string()], b"", &[("PROPERTEE_STACK_MB", "16")]);
    assert_eq!((r.code, r.stderr.as_str()), (0, ""));
}

/// `f(n)` calls itself from inside 120 nested blocks, so every call level needs far more stack
/// than a plain call. The jar dies of a `StackOverflowError` on it — from about 70 blocks a level
/// on — before the call-depth limit (Java `MAX_CALL_DEPTH`, 0.47.0: 64) is reached.
fn heavy_recursion() -> String {
    let mut f = String::from("function f(n) do\n");
    f.push_str(&"if true then\n".repeat(120));
    f.push_str("x = 1 + f(n + 1)\n");
    f.push_str(&"end\n".repeat(120));
    f.push_str("return x\nend\n");
    f
}

/// `<prefix>N). Check for a function that calls itself without end.`: the depth error, with the
/// depth it was raised at.
fn depth_of(text: &str, prefix: &str) -> u32 {
    let rest = text.strip_prefix(prefix).unwrap_or_else(|| panic!("{text:?} does not start with {prefix:?}"));
    let (n, tail) = rest.split_once(')').unwrap_or_else(|| panic!("no depth in {text:?}"));
    assert!(tail.starts_with(". Check for a function that calls itself without end."), "{text:?}");
    n.parse().unwrap_or_else(|_| panic!("no depth in {text:?}"))
}

/// The depth error raised by the engine's stack guard: below the limit of 64, where the count
/// alone would raise it.
fn assert_stack_guard_error(text: &str, prefix: &str) {
    let n = depth_of(text, prefix);
    assert!(n > 0 && n < 64, "{text:?}");
}

/// A recursion that needs a lot of stack per level ends with the positioned depth error, never a
/// crash. With the default stack the count reaches the limit first (64, the reference's message);
/// with a small one (the 4 MiB minimum) the engine's stack guard raises the same error at a lower
/// depth: in script mode, in the REPL and its debugger (code evaluated at a paused frame), and in
/// the DAP server (with and without a debugger, and in `evaluate`).
#[test]
fn heavy_recursion_ends_with_the_depth_error() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("small-stack");
    let f = heavy_recursion();
    dir.write("heavy.tee", format!("{f}PRINT(\"start\")\nPRINT(f(1))\nPRINT(\"never\")\n"));
    dir.write("pause.tee", format!("function g() do\n    debug\n    return 50\nend\n{f}PRINT(g())\n"));
    let env = [("PROPERTEE_STACK_MB", "4")];
    // the recursive call: line 122 of heavy.tee, line 126 of pause.tee
    let error = "Runtime error: Runtime Error at line 122:9: Function calls exceeded maximum depth (";
    let paused_error = "Runtime Error at line 126:9: Function calls exceeded maximum depth (";

    // script mode: the limit with the default stack, the stack guard with the small one
    let r = run(&dir.path, &[dir.file("heavy.tee")], b"");
    assert_eq!((r.code, r.stderr.as_str()), (1, ""), "{r:?}");
    assert_eq!(depth_of(r.stdout.strip_prefix("start\n").unwrap_or(&r.stdout), error), 64);
    let r = run_env(&dir.path, &[dir.file("heavy.tee")], b"", &env);
    assert_eq!((r.code, r.stderr.as_str()), (1, ""), "{r:?}");
    assert_stack_guard_error(r.stdout.strip_prefix("start\n").unwrap_or(&r.stdout), error);

    // the REPL, then its debugger: paused in g, evaluate the recursion there
    let r = run_env(&dir.path, &[], b":run heavy.tee\n:run pause.tee\nf(1)\n:c\nPRINT(\"alive\")\n", &env);
    assert_eq!((r.code, r.stderr.as_str()), (0, ""), "{r:?}");
    let lines: Vec<&str> = r.stdout.lines().collect();
    assert_eq!(lines.len(), 6, "{r:?}");
    assert_eq!(lines[0], "start");
    assert_stack_guard_error(lines[1], error);
    assert_eq!(lines[2], "debug at line 2:5");
    assert_stack_guard_error(lines[3], &format!("Runtime error: {paused_error}"));
    assert_eq!(lines[4..], ["50", "alive"]);

    // the DAP server: a run without a debugger, then a paused run evaluating the recursion
    for (program, no_debug) in [("heavy.tee", true), ("pause.tee", false)] {
        let mut c = DapClient::spawn_env(&dir.path, &env);
        c.send(r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#);
        c.until(&[("event", "initialized")]);
        let launch = format!(
            r#"{{"seq":2,"type":"request","command":"launch","arguments":{{"program":"{}","noDebug":{no_debug}}}}}"#,
            dir.file(program)
        );
        c.send(&launch);
        c.until(&[("command", "launch")]);
        c.send(r#"{"seq":3,"type":"request","command":"configurationDone"}"#);
        if no_debug {
            c.until(&[("event", "terminated")]);
            let out = c.outputs("stdout");
            assert_stack_guard_error(out.strip_prefix("start\n").unwrap_or(&out), error);
            assert!(c.received.iter().any(|m| m.contains(r#""event":"exited","body":{"exitCode":1}"#)), "{:#?}", c.received);
        } else {
            c.until(&[("event", "stopped")]);
            let evaluate = r#"{"seq":4,"type":"request","command":"evaluate","arguments":{"expression":"f(1)"}}"#;
            c.send(evaluate);
            c.until(&[("command", "evaluate")]);
            let reply = c.received.last().cloned().unwrap_or_default();
            let message = reply.split(r#""message":""#).nth(1).unwrap_or_default();
            assert_stack_guard_error(message, paused_error);
            c.send(r#"{"seq":5,"type":"request","command":"continue","arguments":{"threadId":1}}"#);
            c.until(&[("event", "terminated")]);
            assert_eq!(c.outputs("stdout"), "50\n");
        }
        c.close();
        assert_eq!(c.wait_exit(), 0);
        assert_eq!(c.stderr(), "");
    }
}

/// Frames Java dies on with an uncaught exception (exit 1, stack trace) end the Rust server with
/// exit 1 and one `propertee2: --dap: <reason>` line — the exception's message. The last two are
/// requests Java dies answering: a response echoes `seq` and `command`, and JSON has no form for
/// the Infinity a numeral too large to represent is read as.
#[test]
fn malformed_dap_frames_exit_one() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("dap-malformed");
    for (raw, line) in [
        (&b"Content-Length: abc\r\n\r\n{}"[..], "propertee2: --dap: For input string: \"abc\"\n"),
        (&b"Content-Length: 99999999999\r\n\r\n"[..], "propertee2: --dap: For input string: \"99999999999\"\n"),
        (&b"Content-Length: 5\r\n\r\n{bad}"[..], "propertee2: --dap: Invalid JSON: expected object key at position 1\n"),
        (&b"Content-Length: 3\r\n\r\n[1]"[..], "propertee2: --dap: DAP message is not a JSON object\n"),
        // bodies are read as RFC 8259 writes JSON (spec v0.35.0): a leading zero, a raw tab
        (
            &b"Content-Length: 47\r\n\r\n{\"seq\":01,\"type\":\"request\",\"command\":\"threads\"}"[..],
            "propertee2: --dap: Invalid JSON: expected ',' or '}' at position 8\n",
        ),
        (
            &b"Content-Length: 47\r\n\r\n{\"seq\":1,\"type\":\"request\",\"command\":\"thr\teads\"}"[..],
            "propertee2: --dap: Invalid JSON: control character in string at position 40\n",
        ),
        (
            &b"Content-Length: 50\r\n\r\n{\"seq\":1e999,\"type\":\"request\",\"command\":\"threads\"}"[..],
            "propertee2: --dap: JSON cannot represent Infinity\n",
        ),
        (
            &b"Content-Length: 53\r\n\r\n{\"seq\":1,\"type\":\"request\",\"command\":[1,{\"k\":-1e999}]}"[..],
            "propertee2: --dap: JSON cannot represent -Infinity\n",
        ),
    ] {
        let r = run(&dir.path, &["--dap".to_string()], raw);
        assert_eq!(r, Run { code: 1, stdout: String::new(), stderr: line.to_string() });
    }
    // such a number in a message that gets no response is read past
    let r = run(&dir.path, &["--dap".to_string()], b"Content-Length: 28\r\n\r\n{\"seq\":1e999,\"type\":\"event\"}");
    assert_eq!(r, Run { code: 0, stdout: String::new(), stderr: String::new() });
    // a frame Java tolerates ends the session normally (no length: end of session)
    let r = run(&dir.path, &["--dap".to_string()], b"X-Foo: 1\r\n\r\n{}");
    assert_eq!(r, Run { code: 0, stdout: String::new(), stderr: String::new() });
}

/// Absurd paths Java crashes on with an uncaught exception (exit 1, stack trace) are ordinary
/// errors here and the REPL goes on: a `:load`/`:run`/`:debug`/`:list` path with a NUL character
/// (Java: `InvalidPathException` out of `Path.of`), and `-i` with a script path that normalizes
/// to `/` (Java: a null module root, `NullPointerException`; here `/` is the module root).
#[test]
fn absurd_repl_paths_are_ordinary_errors() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("absurd-repl-paths");
    let r = run(&dir.path, &[], b":load a\0b\n:run a\0b\n:debug a\0b\n:list a\0b\nPRINT(\"after\")\n");
    let line = "propertee2: cannot read a\0b: Nul character not allowed: a\0b\n";
    assert_eq!(r, Run { code: 0, stdout: "after\n".to_string(), stderr: line.repeat(4) });
    let r = run(&dir.path, &["-i".to_string(), "/".to_string()], b"PRINT(1)\n");
    let line = "propertee2: cannot read /: Is a directory\n";
    assert_eq!(r, Run { code: 0, stdout: "1\n".to_string(), stderr: line.to_string() });
}

/// Code evaluated at a `debug>` prompt runs with the world frozen: a `multi` that would start a
/// thread or a monitor fails where it would first wait — after its setup phase ran, as in Java —
/// with `multi cannot run while the program is paused in the debugger`. The jar instead lets the
/// world advance and runs them (here: `{ "t": … "value": 2 }` and a `tick` line).
#[test]
fn debugger_eval_rejects_a_multi_that_would_start_threads() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("eval-multi-threads");
    dir.write("k9.tee", "function f(n) do\n    debug\n    return n\nend\nx = f(1)\nPRINT(\"x\", x)\n");
    let stdin = dir.fill(concat!(
        ":run {DIR}/k9.tee\n",
        "multi b do\n", "PRINT(\"setup2\")\n", "thread t: f(2)\n", "end\n",
        "multi c do\n", "PRINT(\"setup3\")\n", "monitor 10\n", "PRINT(\"tick\")\n", "end\n",
        ":c\n",
    ));
    let r = run(&dir.path, &[], stdin.as_bytes());
    let rejected = "Runtime error: Runtime Error at line 1:1: multi cannot run while the program is paused in the debugger\n";
    assert_eq!(r.stdout, format!("debug at line 2:5\nsetup2\n{rejected}setup3\n{rejected}x 1\n"));
    assert_eq!((r.code, r.stderr.as_str()), (0, ""));
}

/// R-CLI-9: under `--result-only` an `onerror` handler's value that JSON cannot hold is refused
/// as a completed run's result is. The 0.47.0 jar prints the `Runtime error:` line, then dies of
/// the uncaught `TeeFormat$NotJsonException: JSON cannot represent Infinity` at
/// `Main.run(Main.java:171)` (exit 1). Only a decimal literal past the double range makes one.
#[test]
fn result_only_refuses_a_handler_value_json_cannot_hold() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("handler-infinity");
    let big = format!("1{}.0", "0".repeat(400));
    dir.write("s.tee", format!("onerror failure do\n    return [1, {big}]\nend\nq = 1 / 0\n"));
    let r = run(&dir.path, &["--result-only".to_string(), "s.tee".to_string()], b"");
    assert_eq!(
        (r.code, r.stdout.as_str(), r.stderr.as_str()),
        (
            1,
            "",
            "Runtime error: Runtime Error at line 4:5: Division by zero\npropertee2: the result contains Infinity at result.2, which JSON cannot represent\n"
        )
    );
}

/// R-CLI-9 under `--show-result` (Java 0.55.0): the run's output as usual, then the same refusal on
/// stderr; the jar dies there of the same uncaught `NotJsonException`.
#[test]
fn show_result_refuses_a_handler_value_json_cannot_hold() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("handler-infinity-shown");
    let big = format!("1{}.0", "0".repeat(400));
    dir.write("s.tee", format!("onerror failure do\n    return [1, {big}]\nend\nPRINT(\"s\")\nq = 1 / 0\n"));
    let r = run(&dir.path, &["--show-result".to_string(), "s.tee".to_string()], b"");
    assert_eq!(
        (r.code, r.stdout.as_str(), r.stderr.as_str()),
        (
            1,
            "s\nRuntime error: Runtime Error at line 5:5: Division by zero\n",
            "propertee2: the result contains Infinity at result.2, which JSON cannot represent\n"
        )
    );
}


/// R-CLI-9 in a REPL session and under `--dap` (`--show-result`, Java 0.58.0): after a script whose
/// `onerror` handler returned a value JSON cannot hold, the same refusal goes to stderr (an
/// output event of category `stderr` under `--dap`, exit code 1 as the failure's), and the session
/// goes on. The 0.58.0 jar dies there of the uncaught `NotJsonException`: its REPL at
/// `Repl.evalAndReport` (exit 1), its DAP script thread before the `exited` event.
#[test]
fn show_result_refuses_a_handler_value_json_cannot_hold_in_a_session() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("handler-infinity-session");
    let big = format!("1{}.0", "0".repeat(400));
    dir.write("s.tee", format!("onerror failure do\n    return [1, {big}]\nend\nPRINT(\"s\")\nq = 1 / 0\n"));
    let args: Vec<String> = ["--show-result", "-i", "s.tee"].iter().map(|a| a.to_string()).collect();
    let r = run(&dir.path, &args, b"\"still here\"\n");
    assert_eq!(
        (r.code, r.stdout.as_str(), r.stderr.as_str()),
        (
            0,
            "s\nRuntime error: Runtime Error at line 5:5: Division by zero\n\"still here\"\n",
            "propertee2: the result contains Infinity at result.2, which JSON cannot represent\n"
        )
    );

    let mut c = DapClient::spawn_options(&dir.path, &["--show-result"]);
    c.send(&dir.fill(r#"{"seq":1,"type":"request","command":"launch","arguments":{"program":"{DIR}/s.tee"}}"#));
    c.until(&[("command", "launch")]);
    c.send(&dir.fill(r#"{"seq":2,"type":"request","command":"configurationDone","arguments":{}}"#));
    c.until(&[("event", "terminated")]);
    c.close();
    assert_eq!(c.wait_exit(), 0);
    assert_eq!(c.exit_code_event(), Some(1));
    assert_eq!(
        c.output_events(),
        vec![
            ("stdout".to_string(), "s\n".to_string()),
            ("stdout".to_string(), "Runtime error: Runtime Error at line 5:5: Division by zero\n".to_string()),
            ("stderr".to_string(), "propertee2: the result contains Infinity at result.2, which JSON cannot represent\n".to_string()),
        ]
    );
    assert_eq!(c.stderr(), "");
}
