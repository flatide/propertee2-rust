//! Script mode (Java `cli/Main.run`): read the file, run it with live sinks, report.
//!
//! Exit codes (spec v0.37.0): 0 = the run completed; 1 = it failed or was refused — a runtime
//! error, whether an `onerror` handler ran or not, a syntax error, a refusal at load, a module
//! error, or an input file that could not be read. A runtime error is still printed on stdout,
//! where it always was (on stderr under `--result-only`); until Java 0.46.0 it exited 0.
//! `--show-result` (Java 0.55.0) is the default run, and then the line `--result-only` prints
//! ([`result_line`], which a REPL session and the DAP server print after a script since Java
//! 0.58.0).
//!
//! `--check` ([`check`], Java `Main.check`) goes as far as a run goes before the first statement,
//! and stops there.

use crate::console::Output;
use crate::file_module_resolver::FileModuleResolver;
use crate::{java, wiring};
use propertee_core::host::default::read_string;
use propertee_core::interp::Sink;
use propertee_core::task::{SimpleTaskRunner, TaskRunner};
use propertee_core::value::{format, Obj, Value};
use propertee_core::{EngineError, TeeError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a script run needs (Java `Main.run`'s parameters).
pub struct ScriptRun<'a> {
    /// The script's path, as given.
    pub file: &'a str,
    /// `-p`: the run's built-in properties.
    pub props: &'a Obj,
    /// `_ARGS`: the arguments after the script.
    pub args: Vec<String>,
    /// `--module-root`, as given (default: the entry file's directory).
    pub module_root: Option<&'a str>,
    /// `--result-only`: print only the result as JSON; PRINT output is dropped.
    pub result_only: bool,
    /// `--show-result` (Java 0.55.0): the run as usual, then the line `--result-only` would print
    /// — the result as JSON, or after a failure what an `onerror` handler returned, when one ran.
    pub show_result: bool,
    /// `--show-shell`: what SHELL commands print is also written to `err` while they run; `out`
    /// and what SHELL returns are the same either way.
    pub show_shell: bool,
}

/// Java `Files.readString(Path.of(file), UTF_8)` with `Main.run`'s two error texts. `Err` is the
/// complete stderr line.
pub fn read_script(file: &str) -> Result<String, String> {
    match read_string(file) {
        Ok(source) => Ok(source),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(format!("propertee2: no such file: {file}")),
        Err(e) => Err(format!("propertee2: cannot read {file}: {e}")),
    }
}

/// What `--result-only` and `--show-result` make of a result.
#[derive(Debug)]
pub enum ResultLine {
    /// The result as one line of JSON (Java `TeeFormat.json`).
    Json(String),
    /// A result JSON cannot hold (Java `Main.resultProblem`): the complete line for stderr.
    Problem(String),
    /// A result that cannot be read (a `FILE_LINES` array whose file is gone): the run's runtime
    /// error (Java's `catch (TeeError e)`).
    Error(TeeError),
}

/// The line `--result-only` and `--show-result` print for a result — in script mode, and since
/// Java 0.58.0 after a script a REPL session or the DAP server runs. JSON has no form for
/// Infinity, -Infinity or NaN (spec v0.32.0), so such a result fails like a runtime error rather
/// than printing text that is not JSON (Java `Main.resultProblem`).
pub fn result_line(result: Result<Value, TeeError>) -> ResultLine {
    let line = result.and_then(|v| {
        if let Some(found) = format::first_non_finite(&v, "result")? {
            let what = if found.path == "result" {
                format!("the result is {}", found.number)
            } else {
                format!("the result contains {} at {}", found.number, found.path)
            };
            return Ok(ResultLine::Problem(format!("propertee2: {what}, which JSON cannot represent")));
        }
        format::json(&v).map(ResultLine::Json)
    });
    line.unwrap_or_else(ResultLine::Error)
}

/// [`result_line`] printed: the JSON on `out`, a result JSON cannot hold on `err`, and a result
/// that cannot be read as the `Runtime error:` line on `errors`, where the run reports its
/// failures (stderr under `--result-only`, stdout under `--show-result` and in the REPL). Returns
/// the exit code.
pub fn print_result(result: Result<Value, TeeError>, out: &Output, err: &Output, errors: &Output) -> i32 {
    match result_line(result) {
        ResultLine::Json(json) => {
            out.println(&json);
            0
        }
        ResultLine::Problem(line) => {
            err.println(&line);
            1
        }
        ResultLine::Error(e) => {
            errors.println(&format!("Runtime error: {}", e.positioned()));
            1
        }
    }
}

/// Java `Main.run`: returns the exit code.
pub fn run(r: ScriptRun<'_>, out: &Output, err: &Output) -> i32 {
    let source = match read_script(r.file) {
        Ok(s) => s,
        Err(line) => {
            err.println(&line);
            return 1;
        }
    };
    // SHELL works out of the box (0.19.0): an in-process SimpleTaskRunner (/bin/sh -c). The bare
    // Engine keeps its UnsupportedTaskRunner default — only the CLI wires this. --show-shell
    // (0.48.0) has it pass the commands' output on to stderr as it arrives.
    let runner = Arc::new(if r.show_shell { SimpleTaskRunner::with_live(err.clone()) } else { SimpleTaskRunner::new() });
    let code = execute(&r, &source, runner.clone(), out, err);
    runner.shutdown();
    code
}

/// Java `Main.check` (`--check`, 0.54.0; it came from here first): read the script and do what
/// [`run`] does before its first statement — parse it, apply the load-time rules, resolve and
/// check its imports ([`propertee_core::Engine::check`]) — and nothing more. Prints nothing and
/// returns 0 when the script would run; otherwise the line the run would stop with, in the run's
/// words, goes to `err` (`out` stays empty, as under `--result-only`), and it returns 1.
pub fn check(file: &str, module_root: Option<&str>, err: &Output) -> i32 {
    let source = match read_script(file) {
        Ok(s) => s,
        Err(line) => {
            err.println(&line);
            return 1;
        }
    };
    let (entry, resolver) = match entry_and_resolver(file, module_root) {
        Ok(found) => found,
        Err(line) => {
            err.println(&line);
            return 1;
        }
    };
    // the run's engine, so the check sees what the run would; nothing runs, so its task runner
    // is never asked for anything
    let runner = Arc::new(SimpleTaskRunner::new());
    let engine = wiring::engine(runner.clone(), Vec::new(), &entry.to_string_lossy(), Arc::new(resolver));
    let code = match engine.check(&source) {
        Ok(()) => 0,
        Err(EngineError::Syntax(e)) => {
            err.println(&format!("propertee2: {file}: {}", e.message));
            1
        }
        Err(e) => {
            // a load-time refusal or an import's error: the run's `Runtime error:` line
            err.println(&format!("Runtime error: {e}"));
            1
        }
    };
    runner.shutdown();
    code
}

/// The entry's absolute path and the module resolver of its run: `--module-root`, else the
/// entry's directory. `Err` is the complete stderr line.
fn entry_and_resolver(file: &str, module_root: Option<&str>) -> Result<(PathBuf, FileModuleResolver), String> {
    let entry = java::absolute_normalized(Path::new(file));
    let module_root: PathBuf = match module_root {
        Some(root) => PathBuf::from(root),
        None => java::parent_of(&entry),
    };
    match FileModuleResolver::new(&module_root) {
        Ok(resolver) => Ok((entry, resolver)),
        Err(message) => Err(format!("propertee2: {message}")),
    }
}

fn execute(r: &ScriptRun<'_>, source: &str, runner: Arc<SimpleTaskRunner>, out: &Output, err: &Output) -> i32 {
    let (entry, resolver) = match entry_and_resolver(r.file, r.module_root) {
        Ok(found) => found,
        Err(line) => {
            err.println(&line);
            return 1;
        }
    };
    let mut engine = wiring::engine(runner, r.args.clone(), &entry.to_string_lossy(), Arc::new(resolver));
    // A failure is reported where it always was — stdout, or stderr under --result-only — before
    // an `onerror` handler runs.
    let errors = if r.result_only { err.clone() } else { out.clone() };
    let reported = errors.clone();
    engine.set_failure_reporter(Some(Arc::new(move |e: &TeeError| {
        reported.println(&format!("Runtime error: {}", e.positioned()));
    })));
    // Live sinks (like the v1 CLI): PRINT streams to stdout as it prints; runtime diagnostics
    // ([THREAD ERROR]/[MONITOR ERROR]/loop warnings) go to stderr. --result-only drops PRINT.
    let out_sink: Sink = if r.result_only { Box::new(|_: &str| {}) } else { out.sink() };
    match engine.execute(source, r.props, out_sink, err.sink()) {
        Ok(outcome) => {
            if r.result_only || r.show_result {
                return print_result(outcome.result(), out, err, &errors);
            }
            0
        }
        Err(EngineError::Syntax(e)) => {
            // malformed input: a concise stderr line + nonzero exit
            err.println(&format!("propertee2: {}: {}", r.file, e.message));
            1
        }
        Err(EngineError::Runtime(e)) => {
            // a script runtime error: on stdout, part of the output, or on stderr under
            // --result-only
            errors.println(&format!("Runtime error: {}", e.positioned()));
            1
        }
        Err(EngineError::Handled { handler, .. }) => {
            // reported before the handler ran; under --result-only (and --show-result) the
            // handler's value is the result, refused like a completed run's when JSON cannot hold
            // it (Java's `Main.run` prints it unguarded and dies of the uncaught
            // `NotJsonException`, so far only reachable with a decimal literal past the double
            // range: R-CLI-9)
            if r.result_only || r.show_result {
                print_result(Ok(handler.value()), out, err, &errors);
            }
            1
        }
        Err(e @ (EngineError::Aborted | EngineError::DebugQuit)) => {
            // Unreachable in script mode (no abort handle, no debugger); Java would die with
            // the uncaught Error.
            err.println(&format!("propertee2: {e}"));
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::Capture;

    /// What `--result-only` prints for a run's result: (exit code, stdout, stderr).
    fn printed(result: Result<Value, TeeError>) -> (i32, String, String) {
        let (out, err) = (Capture::new(), Capture::new());
        let code = print_result(result, &out.output(), &err.output(), &err.output());
        (code, out.text(), err.text())
    }

    /// Java `Main.run`'s guard (spec v0.32.0): a result JSON cannot hold goes to stderr with the
    /// path of the number, exit 1, and stdout stays empty. Since v0.36.0 arithmetic cannot make
    /// such a number; a script still reaches the guard with a decimal literal past the double
    /// range, which both runtimes read as Infinity (`tests/cli.rs`).
    #[test]
    fn a_result_json_cannot_hold_is_reported_on_stderr() {
        let refused = |what: &str| (1, String::new(), format!("propertee2: {what}, which JSON cannot represent\n"));
        assert_eq!(printed(Ok(Value::Dec(f64::INFINITY))), refused("the result is Infinity"));
        assert_eq!(printed(Ok(Value::Dec(f64::NAN))), refused("the result is NaN"));
        let mut row = Obj::new();
        row.insert("my rate", Value::Dec(f64::NEG_INFINITY));
        let mut result = Obj::new();
        result.insert("ok", Value::Bool(true));
        result.insert("rows", Value::array(vec![Value::Int(1), Value::object(row)]));
        assert_eq!(
            printed(Ok(Value::object(result))),
            refused("the result contains -Infinity at result.rows.2.\"my rate\"")
        );
    }

    /// A result that can be written is one line of JSON, exit 0; one that could not be read (a
    /// `FILE_LINES` array whose file is gone) is the run's error, on stderr.
    #[test]
    fn a_result_is_one_line_of_json() {
        let mut result = Obj::new();
        result.insert("a", Value::array(vec![Value::Int(1), Value::Dec(2.5), Value::Null]));
        assert_eq!(printed(Ok(Value::object(result))), (0, "{\"a\":[1,2.5,null]}\n".to_string(), String::new()));
        assert_eq!(
            printed(Err(TeeError::new("FILE_LINES() cannot read 'data.txt'"))),
            (1, String::new(), "Runtime error: Runtime Error: FILE_LINES() cannot read 'data.txt'\n".to_string())
        );
    }
}
