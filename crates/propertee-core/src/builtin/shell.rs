//! `SHELL` and `SHELL_CTX` (Java `builtin/Shell` + `Builtins.registerShell`).
//!
//! `SHELL(cmd)`, `SHELL(cmd, options)` and `SHELL(ctx, cmd)` run one process through the host
//! [`TaskRunner`] and return a v1 Result: `ok` with the combined output (trailing line endings
//! removed) on exit code 0; otherwise an error Result with that output, or — when there is none —
//! `killed`, `Task failed with exitCode N`, or the task's status. Argument problems and every
//! runner failure (`Err(message)`, Java's `RuntimeException`) are error Results too, never runtime
//! errors; once a task exists it is always released. Output is captured up to 10 MiB (the
//! newest bytes).
//!
//! A monitored `multi` worker passes a [`ShellObserver`]: the same blocking call then waits in
//! 100 ms slices and reports bounded (64 KiB) progress samples between them; without one it waits
//! once until the process ends. The interpreter also passes the calling fiber's [`StopArm`]: while
//! the command runs, a `STOP_THREAD` or `KILL_THREAD` of the calling thread kills it through the
//! runner's `kill_task` (spec v0.39.0, Java `Builtins.Interrupts`), and the thread ends when the
//! call returns.
//!
//! `SHELL_CTX(cwd, [env], [timeout])` checks `cwd` through the platform and returns
//! `{cwd, env?, timeout?}` as an ok Result; `SHELL` accepts that Result as its context.
//!
//! **Deviation from Java** (deliberate): when the run is aborted (a host abort, a session latch,
//! a debugger quit from a `multi` worker), a task that is still running is killed through the
//! runner's `kill_task` (`SimpleTaskRunner`: its `/bin/sh` and what that shell started). The jar
//! never interrupts a blocked call on abort: its aborted run waits until the processes exit, and
//! they complete. The output is the same; timing and side effects differ.

use super::args::{arg, string};
use super::jstring::java_to_string;
use super::{Builtins, BuiltinsConfig, Kind, ShellObserver};
use crate::coop::{AbortHandle, StopArm};
use crate::task::{Task, TaskRequest, TaskRunner};
use crate::value::format::display;
use crate::value::{result, Obj, ObjRef, Value};
use std::sync::Arc;

/// Java `Shell.OUTPUT_CAP_BYTES`.
const OUTPUT_CAP_BYTES: usize = 10 * 1024 * 1024;
/// Java `Shell.MONITOR_OUTPUT_CAP_BYTES`.
const MONITOR_OUTPUT_CAP_BYTES: usize = 64 * 1024;
/// Java `Shell.MONITOR_POLL_MS`.
const MONITOR_POLL_MS: i64 = 100;

pub(super) fn register(b: &mut Builtins, config: &BuiltinsConfig) {
    let shell = Arc::new(Shell {
        runner: Arc::clone(&config.task_runner),
        run_id: config.run_id.clone(),
        abort: std::sync::Mutex::new(config.abort.clone()),
    });
    let s = Arc::clone(&shell);
    b.add_with("SHELL", Kind::Blocking, move |a| Ok(s.run(a, None, None)));
    b.shell = Some(shell); // after register(): registering "SHELL" retires any previous seam

    let platform = Arc::clone(&config.platform);
    b.add_with("SHELL_CTX", Kind::HostGated, move |a| {
        let cwd = string("SHELL_CTX", arg("SHELL_CTX", a, 0)?)?;
        match platform.file_info(cwd) {
            Ok(s) if s.kind != "dir" => return Ok(result::error(&format!("SHELL_CTX: not a directory: {cwd}"))),
            Ok(_) => {}
            Err(_) => return Ok(result::error(&format!("SHELL_CTX: directory does not exist: {cwd}"))),
        }
        let mut ctx = Obj::with_capacity(3);
        ctx.insert("cwd", Value::from(cwd));
        if let Some(env) = a.get(1) {
            if !env.is_object() {
                return Ok(result::error("SHELL_CTX: env must be an object"));
            }
            ctx.insert("env", env.deep_copy()?);
        }
        if let Some(timeout) = a.get(2) {
            if !timeout.is_number() {
                return Ok(result::error("SHELL_CTX: timeout must be a number"));
            }
            ctx.insert("timeout", timeout.clone());
        }
        Ok(result::ok(Value::object(ctx)))
    });
}

/// Java `Shell`.
pub(crate) struct Shell {
    runner: Arc<dyn TaskRunner>,
    /// Tags each TaskRequest so a host can group tasks by run.
    run_id: Option<String>,
    /// The run's abort: kills a task still running when the run is aborted. Replaceable, so a
    /// session's catalog follows each snippet's run ([`Builtins::set_abort_handle`]).
    abort: std::sync::Mutex<Option<AbortHandle>>,
}

impl Shell {
    /// See [`Builtins::set_abort_handle`].
    pub(crate) fn set_abort(&self, abort: Option<AbortHandle>) {
        *self.abort.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = abort;
    }

    /// Java `Shell.run(args, observer)`; `stop` arms the kill of the command for the calling
    /// thread's stop (spec v0.39.0).
    pub(crate) fn run(&self, args: &[Value], observer: Option<&dyn ShellObserver>, stop: Option<&StopArm>) -> Value {
        if args.is_empty() {
            return result::error("SHELL() requires at least 1 argument");
        }
        let mut request = match self.build_request(args) {
            Ok(r) => r,
            Err(message) => return result::error(&message),
        };
        if let Some(o) = observer {
            o.starting(&mut request);
        }
        let task = match self.runner.execute(request) {
            Ok(t) => t,
            Err(message) => {
                // no runner (UnsupportedTaskRunner), or the runner refused: no task to release
                let r = result::error(&message);
                if let Some(o) = observer {
                    o.completed(None, &r, "");
                }
                return r;
            }
        };
        if let Some(o) = observer {
            o.started(&task);
        }
        // Rust design, a documented deviation: every abort of the run (a host abort, a session
        // latch, a debugger quit from a worker) kills the running task, so the wait below ends
        // at once (`SimpleTaskRunner` kills the task's `/bin/sh` and what it started). Java never interrupts on
        // abort (no `Thread.interrupt()` in its core or CLI): an aborted jar run waits until its
        // SHELL processes exit, and they complete.
        let abort = self.abort.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let kill_on_abort = abort.as_ref().map(|abort| {
            let runner = Arc::clone(&self.runner);
            let id = task.task_id.clone();
            abort.on_abort(move || {
                let _ = runner.kill_task(&id);
            })
        });
        // A thread stopped while its command runs gets on at once (spec v0.39.0, Java
        // `interrupts.arm`): the command is killed, and the thread ends when this call returns.
        let kill_on_stop = stop.map(|stop| {
            let runner = Arc::clone(&self.runner);
            let id = task.task_id.clone();
            stop.arm(move || {
                let _ = runner.kill_task(&id);
            })
        });
        // Once a task exists it is always released, whatever happens below.
        let r = self.finish(&task, observer);
        drop(kill_on_stop);
        drop(kill_on_abort);
        self.runner.release_task(&task.task_id);
        r
    }

    fn finish(&self, task: &Task, observer: Option<&dyn ShellObserver>) -> Value {
        let failed = |message: &str| {
            let r = result::error(message);
            if let Some(o) = observer {
                o.completed(Some(task), &r, &self.progress_output(&task.task_id));
            }
            r
        };
        let completed = match self.wait_for_completion(task, observer) {
            Ok(Some(t)) => t,
            Ok(None) => return failed(&format!("Unknown task: {}", task.task_id)),
            Err(message) => return failed(&message),
        };
        match self.build_result(task) {
            Ok((r, output)) => {
                if let Some(o) = observer {
                    o.completed(Some(&completed), &r, &output);
                }
                r
            }
            Err(message) => failed(&message),
        }
    }

    /// Java `waitForCompletion`: one indefinite wait, or — observed — 100 ms slices with a
    /// progress sample after each until the task is no longer alive.
    fn wait_for_completion(&self, task: &Task, observer: Option<&dyn ShellObserver>) -> Result<Option<Task>, String> {
        let Some(o) = observer else {
            return self.runner.wait_for_completion(&task.task_id, 0);
        };
        loop {
            let Some(current) = self.runner.wait_for_completion(&task.task_id, MONITOR_POLL_MS)? else {
                return Ok(None);
            };
            o.progress(&current, &self.progress_output(&task.task_id));
            if !current.alive {
                return Ok(Some(current));
            }
        }
    }

    /// Java `buildRequest`.
    fn build_request(&self, args: &[Value]) -> Result<TaskRequest, String> {
        let mut request =
            TaskRequest { run_id: self.run_id.clone(), merge_error_to_stdout: true, ..TaskRequest::default() };
        if args.len() == 1 {
            let Value::Str(cmd) = &args[0] else {
                return Err("SHELL() argument must be a string command".to_string());
            };
            request.command = cmd.to_string();
            return Ok(request);
        }
        if let Value::Str(cmd) = &args[0] {
            // SHELL(command, options)
            request.command = cmd.to_string();
            let Some(options) = args[1].object_view() else {
                return Err("SHELL() second argument must be an options object (e.g. {\"timeout\": 5000})".to_string());
            };
            apply_context(&options, &mut request)?;
            return Ok(request);
        }
        // SHELL(ctx, command)
        let Some(ctx) = args[0].object_view() else {
            return Err("SHELL() first argument must be a string command or context object from SHELL_CTX()".to_string());
        };
        let ctx = unwrap_context(&ctx)?;
        let Value::Str(command) = &args[1] else {
            return Err("SHELL() second argument must be a string command".to_string());
        };
        request.command = command.to_string();
        apply_context(&ctx, &mut request)?;
        Ok(request)
    }

    /// Java `buildResult`.
    fn build_result(&self, task: &Task) -> Result<(Value, String), String> {
        let Some(obs) = self.runner.observe(&task.task_id)? else {
            return Ok((result::error(&format!("Unknown task: {}", task.task_id)), self.progress_output(&task.task_id)));
        };
        if obs.alive {
            return Ok((result::running(), self.progress_output(&task.task_id)));
        }
        let captured = self.runner.get_combined_output_tail(&task.task_id, OUTPUT_CAP_BYTES)?;
        let mut output = normalize(&captured).to_string();
        let exit_code = self.runner.get_exit_code(&task.task_id)?;
        if exit_code == Some(0) {
            return Ok((result::ok(Value::from(output)), captured));
        }
        if output.is_empty() {
            output = if obs.status == "killed" {
                "killed".to_string()
            } else if let Some(code) = exit_code {
                format!("Task failed with exitCode {code}")
            } else {
                obs.status.clone()
            };
        }
        Ok((result::error(&output), captured))
    }

    /// Java `progressOutput`: diagnostic only — a failure is an empty sample.
    fn progress_output(&self, task_id: &str) -> String {
        self.runner.get_combined_output_tail(task_id, MONITOR_OUTPUT_CAP_BYTES).unwrap_or_default()
    }
}

/// Java `unwrapContext`: `SHELL_CTX` returns a Result — use its value; a failed one is an error.
fn unwrap_context(ctx: &ObjRef) -> Result<ObjRef, String> {
    if ctx.contains_key("ok") && ctx.contains_key("value") {
        if let Some(Value::Bool(false)) = ctx.get("ok") {
            let value = match ctx.get("value") {
                Some(v) => java_to_string(&v).map_err(|e| e.message)?,
                None => String::new(),
            };
            return Err(format!("SHELL() received a failed context: {value}"));
        }
        if let Some(inner) = ctx.get("value").as_ref().and_then(Value::object_view) {
            return Ok(inner.into_owned());
        }
    }
    Ok(ctx.clone())
}

/// Java `applyContext`: `cwd` (a string; must be an existing directory), `timeout` (a number when
/// present), `env` (an object; values as `TO_STRING` shows them).
fn apply_context(ctx: &ObjRef, request: &mut TaskRequest) -> Result<(), String> {
    if let Some(Value::Str(ref cwd)) = ctx.get("cwd") {
        request.cwd = Some(resolve_cwd(cwd)?);
    }
    if let Some(timeout) = ctx.get("timeout") {
        let Some(ms) = timeout.as_f64() else {
            return Err("SHELL() timeout must be a number".to_string());
        };
        request.timeout_ms = ms as i64; // Java `(long)`: truncating, saturating, NaN → 0
    }
    if let Some(Value::Object(ref env)) = ctx.get("env") {
        // an object's keys are unique and the request starts with no env: Java's `put`s all add
        let entries = env.entries();
        request.env.reserve(entries.len());
        for (k, v) in entries {
            request.env.push((k.to_string(), display(&v).map_err(|e| e.message)?));
        }
    }
    Ok(())
}

/// Java `new File(cwd)` + `exists() && isDirectory()` + `getAbsolutePath()`: the real
/// filesystem (not the platform), the path normalized like `java.io.File` (repeated and trailing
/// `/` removed, `.`/`..` kept) and resolved against the working directory; `""` is the working
/// directory itself (JDK 24+).
#[cfg(not(target_arch = "wasm32"))]
fn resolve_cwd(cwd: &str) -> Result<String, String> {
    let missing = || format!("SHELL() directory does not exist: {cwd}");
    let here = || std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).map_err(|_| missing());
    if cwd.is_empty() {
        return here();
    }
    match std::fs::metadata(cwd) {
        Ok(m) if m.is_dir() => {}
        _ => return Err(missing()),
    }
    let path = java_file_normalize(cwd);
    if path.starts_with('/') {
        return Ok(path);
    }
    let parent = here()?;
    Ok(if parent == "/" { format!("/{path}") } else { format!("{parent}/{path}") })
}

/// On wasm32 there is no filesystem to check: the directory is passed through as given (the
/// runner — `UnsupportedTaskRunner` there — decides).
#[cfg(target_arch = "wasm32")]
fn resolve_cwd(cwd: &str) -> Result<String, String> {
    Ok(cwd.to_string())
}

/// Java `UnixFileSystem.normalize`: collapse repeated `/`, drop a trailing `/` (but keep `/`).
#[cfg(not(target_arch = "wasm32"))]
fn java_file_normalize(p: &str) -> String {
    let mut out = String::with_capacity(p.len());
    let mut prev_slash = false;
    for c in p.chars() {
        if c == '/' && prev_slash {
            continue;
        }
        prev_slash = c == '/';
        out.push(c);
    }
    while out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    out
}

/// Java `normalize`: trailing line endings removed.
fn normalize(output: &str) -> &str {
    output.trim_end_matches(['\n', '\r'])
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn file_normalization_matches_java_io_file() {
        assert_eq!(java_file_normalize("/tmp//x/"), "/tmp/x");
        assert_eq!(java_file_normalize("a//b/"), "a/b");
        assert_eq!(java_file_normalize("/"), "/");
        assert_eq!(java_file_normalize("///"), "/");
        assert_eq!(java_file_normalize("/.."), "/..");
        assert_eq!(java_file_normalize("a/./b/../c"), "a/./b/../c");
        assert_eq!(normalize("x\r\n\n\r"), "x");
        assert_eq!(normalize("\n"), "");
    }
}
