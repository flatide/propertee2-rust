//! `SHELL` / `SHELL_CTX`: Java `builtin/ShellTest` (every test; the interpreter-level ones are
//! driven through the registry, `multi` workers as OS threads, the monitor as a
//! `ShellObserver`; `SimpleTaskRunner` — another module — replaced by a small `/bin/sh` runner in
//! this file) plus Java `Shell`'s every path: argument and context errors (texts from the jar),
//! the result fallbacks, output caps, and `release_task` once a task exists.

#[path = "builtins_support.rs"]
mod support;

use propertee_core::builtin::{Builtins, BuiltinsConfig, Kind, ShellObserver};
use propertee_core::task::{Task, TaskObservation, TaskRequest, TaskRunner, TaskStatus, UnsupportedTaskRunner};
use propertee_core::value::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use support::*;

fn shell_builtins(runner: Arc<dyn TaskRunner>) -> Builtins {
    Builtins::standard(BuiltinsConfig {
        platform: Arc::new(FsPlatform::new()),
        task_runner: runner,
        clock: Arc::new(FakeClock::new(0, 0)),
        run_id: Some("run-7".to_string()),
        file_lines_load_limit: 0,
        file_lines_max_line: 0,
        abort: None,
    })
}

fn task(id: &str, alive: bool, exit_code: Option<i32>) -> Task {
    Task {
        task_id: id.to_string(),
        alive,
        exit_code,
        status: Some(if alive { TaskStatus::Running } else { TaskStatus::Completed }),
        ..Task::default()
    }
}

fn observation(id: &str, alive: bool, status: &str) -> TaskObservation {
    TaskObservation { task_id: id.to_string(), alive, status: status.to_string(), ..TaskObservation::default() }
}

/// Java `ShellTest.StubRunner`: one finished task with fixed output and exit code; plus
/// configurable failure points and a log of what the shell asked.
#[derive(Default)]
struct StubRunner {
    output: String,
    exit_code: Option<i32>,
    status: String,
    execute_err: Option<String>,
    wait_none: bool,
    wait_err: Option<String>,
    observe_none: bool,
    observe_err: Option<String>,
    observe_alive: bool,
    output_err: Option<String>,
    requests: Mutex<Vec<TaskRequest>>,
    released: Mutex<Vec<String>>,
    tail_sizes: Mutex<Vec<usize>>,
}

impl StubRunner {
    fn new(output: &str, exit_code: i32) -> StubRunner {
        StubRunner { output: output.to_string(), exit_code: Some(exit_code), status: if exit_code == 0 { "completed" } else { "failed" }.to_string(), ..StubRunner::default() }
    }
}

impl TaskRunner for StubRunner {
    fn execute(&self, request: TaskRequest) -> Result<Task, String> {
        self.requests.lock().unwrap().push(request);
        if let Some(e) = &self.execute_err {
            return Err(e.clone());
        }
        Ok(task("t1", false, self.exit_code))
    }
    fn get_task(&self, _: &str) -> Result<Option<Task>, String> {
        Ok(None)
    }
    fn wait_for_completion(&self, id: &str, _: i64) -> Result<Option<Task>, String> {
        if let Some(e) = &self.wait_err {
            return Err(e.clone());
        }
        Ok(if self.wait_none { None } else { Some(task(id, false, self.exit_code)) })
    }
    fn kill_task(&self, _: &str) -> Result<bool, String> {
        Ok(false)
    }
    fn observe(&self, id: &str) -> Result<Option<TaskObservation>, String> {
        if let Some(e) = &self.observe_err {
            return Err(e.clone());
        }
        Ok(if self.observe_none { None } else { Some(observation(id, self.observe_alive, &self.status)) })
    }
    fn get_stdout(&self, _: &str) -> Result<String, String> {
        Ok(self.output.clone())
    }
    fn get_stderr(&self, _: &str) -> Result<String, String> {
        Ok(String::new())
    }
    fn get_combined_output(&self, _: &str) -> Result<String, String> {
        Ok(self.output.clone())
    }
    fn get_combined_output_tail(&self, _: &str, max_bytes: usize) -> Result<String, String> {
        self.tail_sizes.lock().unwrap().push(max_bytes);
        match &self.output_err {
            Some(e) => Err(e.clone()),
            None => Ok(self.output.clone()),
        }
    }
    fn get_exit_code(&self, _: &str) -> Result<Option<i32>, String> {
        Ok(self.exit_code)
    }
    fn release_task(&self, id: &str) {
        self.released.lock().unwrap().push(id.to_string());
    }
    fn shutdown(&self) {}
}

fn result_parts(v: &Value) -> (bool, String) {
    let o = v.as_object().expect("a Result");
    assert!(v.is_result(), "a genuine Result");
    (o.get("ok").and_then(|v| v.as_bool()).unwrap(), display(&o.get("value").unwrap()))
}

// ---- ShellTest ------------------------------------------------------------------------------------

#[test]
fn shell_runs_via_registered_task_runner() {
    let b = shell_builtins(Arc::new(StubRunner::new("hello world\n", 0)));
    let r = call(&b, "SHELL", vec![s("echo hello world")]);
    assert_eq!(result_parts(&r), (true, "hello world".to_string())); // trailing newline trimmed by SHELL
    assert_eq!(show(&r), r#"R{"status":"done","ok":true,"value":"hello world"}"#);
}

#[test]
fn shell_reports_failure_exit_code() {
    let b = shell_builtins(Arc::new(StubRunner::new("boom\n", 1)));
    let r = call(&b, "SHELL", vec![s("false")]);
    assert_eq!(show(&r), r#"R{"status":"error","ok":false,"value":"boom"}"#);
}

#[test]
fn shell_without_runner_errors() {
    let b = shell_builtins(Arc::new(UnsupportedTaskRunner));
    let r = call(&b, "SHELL", vec![s("echo hi")]);
    assert_eq!(show(&r), r#"R{"status":"error","ok":false,"value":"SHELL() requires a host-provided TaskRunner in this environment"}"#);
}

/// Java `ShellTest.EchoRunner`: distinct ids, echoes its command's argument.
#[derive(Default)]
struct EchoRunner {
    seq: AtomicUsize,
    out_by_id: Mutex<HashMap<String, String>>,
}

impl TaskRunner for EchoRunner {
    fn execute(&self, r: TaskRequest) -> Result<Task, String> {
        let id = format!("task-{}", self.seq.fetch_add(1, Ordering::SeqCst) + 1);
        let out = r.command.strip_prefix("echo ").unwrap_or(&r.command).to_string() + "\n";
        self.out_by_id.lock().unwrap().insert(id.clone(), out);
        Ok(task(&id, false, Some(0)))
    }
    fn get_task(&self, _: &str) -> Result<Option<Task>, String> {
        Ok(None)
    }
    fn wait_for_completion(&self, id: &str, _: i64) -> Result<Option<Task>, String> {
        Ok(Some(task(id, false, Some(0))))
    }
    fn kill_task(&self, _: &str) -> Result<bool, String> {
        Ok(false)
    }
    fn observe(&self, id: &str) -> Result<Option<TaskObservation>, String> {
        Ok(Some(observation(id, false, "completed")))
    }
    fn get_stdout(&self, id: &str) -> Result<String, String> {
        Ok(self.out_by_id.lock().unwrap().get(id).cloned().unwrap_or_default())
    }
    fn get_stderr(&self, _: &str) -> Result<String, String> {
        Ok(String::new())
    }
    fn get_combined_output(&self, id: &str) -> Result<String, String> {
        self.get_stdout(id)
    }
    fn get_combined_output_tail(&self, id: &str, _: usize) -> Result<String, String> {
        self.get_stdout(id)
    }
    fn get_exit_code(&self, _: &str) -> Result<Option<i32>, String> {
        Ok(Some(0))
    }
    fn release_task(&self, _: &str) {}
    fn shutdown(&self) {}
}

#[test]
fn multi_thread_shell_runs_parallel_tasks_via_runner_with_distinct_results() {
    // three `multi` workers, each calling SHELL off the baton: here three OS threads sharing the registry
    let b = Arc::new(shell_builtins(Arc::new(EchoRunner::default())));
    let handles: Vec<_> = ["alpha", "beta", "gamma"]
        .into_iter()
        .map(|name| {
            let b = Arc::clone(&b);
            std::thread::spawn(move || (name, call(&b, "SHELL", vec![s(&format!("echo {name}"))])))
        })
        .collect();
    for h in handles {
        let (name, r) = h.join().unwrap();
        assert_eq!(result_parts(&r), (true, name.to_string()));
    }
}

/// The monitored runner of `monitoredShellPublishesLatestLineAndWorkerMetadataWithoutAnotherWatchdog`.
#[derive(Default)]
struct ProgressRunner {
    request: Mutex<Option<TaskRequest>>,
    waits: AtomicUsize,
    bounded_reads: AtomicUsize,
    output: Mutex<String>,
}

impl ProgressRunner {
    fn task(&self, alive: bool) -> Task {
        let mut t = task("progress-task", alive, if alive { None } else { Some(0) });
        t.pid = 4321;
        t
    }
}

impl TaskRunner for ProgressRunner {
    fn execute(&self, r: TaskRequest) -> Result<Task, String> {
        *self.request.lock().unwrap() = Some(r);
        Ok(self.task(true))
    }
    fn get_task(&self, _: &str) -> Result<Option<Task>, String> {
        Ok(None)
    }
    fn wait_for_completion(&self, _: &str, timeout_ms: i64) -> Result<Option<Task>, String> {
        assert_eq!(timeout_ms, 100, "monitored SHELL must use bounded waits");
        let n = self.waits.fetch_add(1, Ordering::SeqCst) + 1;
        *self.output.lock().unwrap() = if n == 1 { "first\n" } else { "first\nsecond\n" }.to_string();
        Ok(Some(self.task(n == 1)))
    }
    fn kill_task(&self, _: &str) -> Result<bool, String> {
        Ok(false)
    }
    fn observe(&self, id: &str) -> Result<Option<TaskObservation>, String> {
        Ok(Some(observation(id, false, "completed")))
    }
    fn get_stdout(&self, _: &str) -> Result<String, String> {
        Ok(self.output.lock().unwrap().clone())
    }
    fn get_stderr(&self, _: &str) -> Result<String, String> {
        Ok(String::new())
    }
    fn get_combined_output(&self, _: &str) -> Result<String, String> {
        Ok(self.output.lock().unwrap().clone())
    }
    fn get_combined_output_tail(&self, _: &str, _: usize) -> Result<String, String> {
        self.bounded_reads.fetch_add(1, Ordering::SeqCst);
        Ok(self.output.lock().unwrap().clone())
    }
    fn get_exit_code(&self, _: &str) -> Result<Option<i32>, String> {
        Ok(Some(0))
    }
    fn release_task(&self, _: &str) {}
    fn shutdown(&self) {}
}

/// Records every observer call (Java's `WorkerShellObservation` stand-in).
#[derive(Default)]
struct Recorder {
    events: Mutex<Vec<String>>,
}

impl ShellObserver for Recorder {
    fn starting(&self, request: &mut TaskRequest) {
        request.thread_id = Some(1);
        request.thread_name = Some("worker".to_string());
        self.events.lock().unwrap().push(format!("starting {}", request.command));
    }
    fn started(&self, task: &Task) {
        self.events.lock().unwrap().push(format!("started {} pid={}", task.task_id, task.pid));
    }
    fn progress(&self, task: &Task, bounded_output: &str) {
        self.events.lock().unwrap().push(format!("progress alive={} {:?}", task.alive, bounded_output));
    }
    fn completed(&self, task: Option<&Task>, result: &Value, bounded_output: &str) {
        let id = task.map_or("-".to_string(), |t| t.task_id.clone());
        self.events.lock().unwrap().push(format!("completed {id} {} {:?}", show(result), bounded_output));
    }
}

#[test]
fn monitored_shell_publishes_latest_line_and_worker_metadata_without_another_watchdog() {
    let runner = Arc::new(ProgressRunner::default());
    let b = shell_builtins(runner.clone());
    let rec = Arc::new(Recorder::default());
    let observer: Arc<dyn ShellObserver> = rec.clone();
    let r = b.invoke_observed("SHELL", vec![s("ignored")], Some(observer)).unwrap();
    assert_eq!(show(&r), r#"R{"status":"done","ok":true,"value":"first\nsecond"}"#);
    assert_eq!(runner.waits.load(Ordering::SeqCst), 2);
    assert!(runner.bounded_reads.load(Ordering::SeqCst) >= 3);
    let req = runner.request.lock().unwrap().clone().unwrap();
    assert_eq!(req.thread_id, Some(1));
    assert_eq!(req.thread_name.as_deref(), Some("worker"));
    assert_eq!(
        *rec.events.lock().unwrap(),
        vec![
            "starting ignored".to_string(),
            "started progress-task pid=4321".to_string(),
            "progress alive=true \"first\\n\"".to_string(),
            "progress alive=false \"first\\nsecond\\n\"".to_string(),
            r#"completed progress-task R{"status":"done","ok":true,"value":"first\nsecond"} "first\nsecond\n""#.to_string(),
        ]
    );
}

#[test]
fn re_registering_shell_retires_the_monitor_observation_seam() {
    let mut b = shell_builtins(Arc::new(UnsupportedTaskRunner));
    b.register("SHELL", Kind::Pure, Arc::new(|_| Ok(Value::from("replaced"))));
    let rec = Arc::new(Recorder::default());
    let observer: Arc<dyn ShellObserver> = rec.clone();
    // a stale seam would route to the original UnsupportedTaskRunner-backed SHELL instead
    assert_eq!(show(&b.invoke_observed("SHELL", vec![s("cmd")], Some(observer.clone())).unwrap()), "\"replaced\"");
    assert!(rec.events.lock().unwrap().is_empty());
    // likewise an async replacement
    let mut b = shell_builtins(Arc::new(UnsupportedTaskRunner));
    b.register_async("SHELL", Arc::new(|_| Box::pin(async { Ok(Value::Null) })));
    assert!(b.invoke_observed("SHELL", vec![s("cmd")], Some(observer)).is_err()); // async: not synchronous
    assert!(rec.events.lock().unwrap().is_empty());
}

#[test]
fn observation_only_for_the_original_shell() {
    let b = shell_builtins(Arc::new(UnsupportedTaskRunner));
    let rec = Arc::new(Recorder::default());
    let observer: Arc<dyn ShellObserver> = rec.clone();
    // other names behave like invoke
    assert_eq!(show(&b.invoke_observed("LEN", vec![s("abc")], Some(observer.clone())).unwrap()), "3");
    // the unsupported runner: completed(None, error, "") and nothing to release
    let r = b.invoke_observed("SHELL", vec![s("x")], Some(observer)).unwrap();
    assert_eq!(result_parts(&r).1, "SHELL() requires a host-provided TaskRunner in this environment");
    assert_eq!(
        *rec.events.lock().unwrap(),
        vec![
            "starting x".to_string(),
            r#"completed - R{"status":"error","ok":false,"value":"SHELL() requires a host-provided TaskRunner in this environment"} """#.to_string()
        ]
    );
    // without an observer: the single indefinite wait
    assert_eq!(show(&b.invoke_observed("SHELL", vec![s("x")], None).unwrap()), show(&r));
}

// ---- Java Shell's paths ---------------------------------------------------------------------------

fn run_stub(stub: StubRunner) -> (String, Arc<StubRunner>) {
    let runner = Arc::new(stub);
    let b = shell_builtins(runner.clone());
    let r = call(&b, "SHELL", vec![s("cmd")]);
    (show(&r), runner)
}

#[test]
fn result_fallbacks_and_release_on_every_path() {
    let err = |m: &str| format!(r#"R{{"status":"error","ok":false,"value":"{m}"}}"#);
    // the runner refused: no task, nothing released
    let (r, runner) = run_stub(StubRunner { execute_err: Some("boom".into()), ..StubRunner::new("", 0) });
    assert_eq!(r, err("boom"));
    assert!(runner.released.lock().unwrap().is_empty());
    // once a task exists it is released, whatever happens
    for (stub, want) in [
        (StubRunner { wait_none: true, ..StubRunner::new("", 0) }, err("Unknown task: t1")),
        (StubRunner { wait_err: Some("wait failed".into()), ..StubRunner::new("", 0) }, err("wait failed")),
        (StubRunner { observe_none: true, ..StubRunner::new("", 0) }, err("Unknown task: t1")),
        (StubRunner { observe_err: Some("observe failed".into()), ..StubRunner::new("", 0) }, err("observe failed")),
        (StubRunner { observe_alive: true, ..StubRunner::new("", 0) }, r#"R{"status":"running","ok":false,"value":{}}"#.to_string()),
        (StubRunner { output_err: Some("no output".into()), ..StubRunner::new("", 0) }, err("no output")),
        // exit code fallbacks when there is no output
        (StubRunner::new("", 3), err("Task failed with exitCode 3")),
        (StubRunner { status: "killed".into(), ..StubRunner::new("\n", 137) }, err("killed")),
        (StubRunner { status: "killed".into(), ..StubRunner::new("partial\n", 137) }, err("partial")),
        (StubRunner { exit_code: None, status: "lost".into(), ..StubRunner::new("", 0) }, err("lost")),
        (StubRunner { exit_code: None, status: String::new(), ..StubRunner::new("", 0) }, err("")),
        // output normalization: trailing line endings only
        (StubRunner::new("a\r\n\n\r", 0), r#"R{"status":"done","ok":true,"value":"a"}"#.to_string()),
        (StubRunner::new("\n a \n", 0), r#"R{"status":"done","ok":true,"value":"\n a "}"#.to_string()),
        (StubRunner::new("", 0), r#"R{"status":"done","ok":true,"value":""}"#.to_string()),
    ] {
        let (r, runner) = run_stub(stub);
        assert_eq!(r, want);
        assert_eq!(*runner.released.lock().unwrap(), vec!["t1".to_string()], "{want}");
    }
    // the final output is read with the 10 MiB cap
    let (_, runner) = run_stub(StubRunner::new("x", 0));
    assert_eq!(*runner.tail_sizes.lock().unwrap(), vec![10 * 1024 * 1024]);
    // a failure after the task exists samples progress (64 KiB) only for an observer
    let runner = Arc::new(StubRunner { wait_none: true, ..StubRunner::new("", 0) });
    let b = shell_builtins(runner.clone());
    let observer: Arc<dyn ShellObserver> = Arc::new(Recorder::default());
    b.invoke_observed("SHELL", vec![s("cmd")], Some(observer)).unwrap();
    assert_eq!(*runner.tail_sizes.lock().unwrap(), vec![64 * 1024]);
}

#[test]
fn argument_errors_are_error_results() {
    // each message checked against the jar
    let b = shell_builtins(Arc::new(UnsupportedTaskRunner));
    let msg = |args: Vec<Value>| result_parts(&call(&b, "SHELL", args)).1;
    assert_eq!(msg(vec![]), "SHELL() requires at least 1 argument");
    assert_eq!(msg(vec![int(1)]), "SHELL() argument must be a string command");
    assert_eq!(msg(vec![s("x"), int(1)]), "SHELL() second argument must be an options object (e.g. {\"timeout\": 5000})");
    assert_eq!(msg(vec![int(1), s("x")]), "SHELL() first argument must be a string command or context object from SHELL_CTX()");
    assert_eq!(msg(vec![j(r#"{"cwd":1}"#), int(2)]), "SHELL() second argument must be a string command");
    assert_eq!(msg(vec![j(r#"{"ok":false,"value":{"a":1,"b":[1,"x"]}}"#), s("x")]), "SHELL() received a failed context: {a=1, b=[1, x]}");
    assert_eq!(msg(vec![j(r#"{"ok":false,"value":"boom"}"#), s("x")]), "SHELL() received a failed context: boom");
    assert_eq!(msg(vec![j(r#"{"ok":true,"value":"notmap","cwd":"/nonexist_pt"}"#), s("x")]), "SHELL() directory does not exist: /nonexist_pt");
    assert_eq!(msg(vec![s("x"), j(r#"{"timeout":"a"}"#)]), "SHELL() timeout must be a number");
    assert_eq!(msg(vec![s("x"), j(r#"{"timeout":null}"#)]), "SHELL() timeout must be a number");
    assert_eq!(msg(vec![s("x"), j(r#"{"cwd":"/nonexist_pt"}"#)]), "SHELL() directory does not exist: /nonexist_pt");
    // fixtures 72/78/80: valid requests reach the (unsupported) runner
    let unsupported = "SHELL() requires a host-provided TaskRunner in this environment";
    let ctx = call(&b, "SHELL_CTX", vec![s("/")]);
    assert_eq!(msg(vec![ctx, s("pwd")]), unsupported);
    let ctx = call(&b, "SHELL_CTX", vec![s("/"), j(r#"{"PT_TEST_VAR":"yes"}"#)]);
    assert_eq!(msg(vec![ctx, s("echo $PT_TEST_VAR")]), unsupported);
    let ctx = call(&b, "SHELL_CTX", vec![s("/"), j("{}"), int(5000)]);
    assert_eq!(msg(vec![ctx, s("echo ctx_timeout")]), unsupported);
    assert_eq!(msg(vec![s("echo options_timeout"), j(r#"{"timeout":5000}"#)]), unsupported);
    assert_eq!(msg(vec![s("exit 1")]), unsupported);
}

#[test]
fn requests_carry_the_context() {
    let runner = Arc::new(StubRunner::new("", 0));
    let b = shell_builtins(runner.clone());
    let dir = TempDir::new("shellctx");
    let d = dir.root().to_string_lossy().into_owned();
    call(&b, "SHELL", vec![s("plain")]);
    call(&b, "SHELL", vec![s("opts"), j(r#"{"timeout":1.9,"env":{"A":1,"B":[1,"x"],"C":"s","D":null},"cwd":5}"#)]);
    call(&b, "SHELL", vec![obj(vec![("cwd", s(&format!("{d}//")))]), s("ctx")]);
    let ctx = call(&b, "SHELL_CTX", vec![s(&d), j(r#"{"K":"v"}"#), int(5000)]);
    call(&b, "SHELL", vec![ctx, s("ctxresult")]);
    call(&b, "SHELL", vec![s("nan"), obj(vec![("timeout", dec(f64::NAN))])]);
    call(&b, "SHELL", vec![s("big"), obj(vec![("timeout", dec(1e300))])]);
    call(&b, "SHELL", vec![s("here"), obj(vec![("cwd", s(""))])]);
    let reqs = runner.requests.lock().unwrap().clone();
    let here = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    assert_eq!(reqs.len(), 7);
    for r in &reqs {
        assert_eq!(r.run_id.as_deref(), Some("run-7"));
        assert!(r.merge_error_to_stdout);
        assert_eq!(r.thread_id, None);
    }
    assert_eq!((reqs[0].command.as_str(), reqs[0].timeout_ms, reqs[0].cwd.clone()), ("plain", 0, None));
    assert_eq!(reqs[1].timeout_ms, 1); // Java (long) 1.9
    assert_eq!(reqs[1].cwd, None); // a non-string cwd is ignored
    assert_eq!(
        reqs[1].env,
        vec![("A".into(), "1".into()), ("B".into(), "[ 1, 'x' ]".into()), ("C".into(), "s".into()), ("D".into(), "null".into())]
    );
    assert_eq!(reqs[2].cwd.as_deref(), Some(d.as_str())); // java.io.File normalization: "//" and trailing "/" removed
    assert_eq!(reqs[3].cwd.as_deref(), Some(d.as_str()));
    assert_eq!(reqs[3].timeout_ms, 5000);
    assert_eq!(reqs[3].env, vec![("K".into(), "v".into())]);
    assert_eq!(reqs[4].timeout_ms, 0); // (long) NaN
    assert_eq!(reqs[5].timeout_ms, i64::MAX); // (long) saturates
    assert_eq!(reqs[6].cwd.as_deref(), Some(here.as_str())); // JDK 24+: new File("") is the working directory
    // a relative directory is resolved against the working directory, `.` kept (getAbsolutePath)
    call(&b, "SHELL", vec![s("rel"), j(r#"{"cwd":"."}"#)]);
    let last = runner.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last.cwd, Some(format!("{here}/.")));
    // a file is not a directory
    let f = dir.path("f.txt");
    std::fs::write(&f, "x").unwrap();
    let r = call(&b, "SHELL", vec![s("x"), obj(vec![("cwd", s(&f))])]);
    assert_eq!(result_parts(&r).1, format!("SHELL() directory does not exist: {f}"));
}

#[test]
fn a_large_env_is_passed_whole_and_in_order() {
    // Java puts every entry into the request's map; once a linear search per entry (quadratic)
    let runner = Arc::new(StubRunner::new("", 0));
    let b = shell_builtins(runner.clone());
    let env: Vec<(String, Value)> = (0..50_000).map(|i| (format!("K{i}"), int(i))).collect();
    let env = Value::object(env.into_iter().collect());
    call(&b, "SHELL", vec![s("big env"), obj(vec![("env", env)])]);
    let reqs = runner.requests.lock().unwrap().clone();
    assert_eq!(reqs[0].env.len(), 50_000);
    assert_eq!(reqs[0].env[0], ("K0".to_string(), "0".to_string()));
    assert_eq!(reqs[0].env[49_999], ("K49999".to_string(), "49999".to_string()));
}

#[test]
fn shell_ctx_validation() {
    let b = shell_builtins(Arc::new(UnsupportedTaskRunner));
    let dir = TempDir::new("ctxv");
    let d = dir.root().to_string_lossy().into_owned();
    let f = dir.path("f.txt");
    std::fs::write(&f, "x").unwrap();
    assert_eq!(show(&call(&b, "SHELL_CTX", vec![s(&d)])), format!(r#"R{{"status":"done","ok":true,"value":{{"cwd":"{d}"}}}}"#));
    assert_eq!(
        show(&call(&b, "SHELL_CTX", vec![s("/"), j(r#"{"A":1}"#), int(5), int(6)])),
        r#"R{"status":"done","ok":true,"value":{"cwd":"/","env":{"A":1},"timeout":5}}"#
    );
    let e = |args: Vec<Value>| result_parts(&call(&b, "SHELL_CTX", args)).1;
    assert_eq!(e(vec![s("/nonexist_pt")]), "SHELL_CTX: directory does not exist: /nonexist_pt");
    assert_eq!(e(vec![s(&f)]), format!("SHELL_CTX: not a directory: {f}"));
    assert_eq!(e(vec![s("/"), int(1)]), "SHELL_CTX: env must be an object");
    assert_eq!(e(vec![s("/"), j("{}"), s("x")]), "SHELL_CTX: timeout must be a number");
    assert_eq!(err(&b, "SHELL_CTX", vec![int(1)]), "SHELL_CTX() requires a string argument");
    assert_eq!(err(&b, "SHELL_CTX", vec![]), "SHELL_CTX() missing argument 1");
    // a failed context passed to SHELL
    let failed = call(&b, "SHELL_CTX", vec![s("/nonexist_pt")]);
    assert_eq!(
        result_parts(&call(&b, "SHELL", vec![failed, s("pwd")])).1,
        "SHELL() received a failed context: SHELL_CTX: directory does not exist: /nonexist_pt"
    );
}

// ---- the SimpleTaskRunner scenarios, over a real /bin/sh -------------------------------------------

/// A minimal synchronous `/bin/sh -c` runner (stderr merged when asked).
#[cfg(unix)]
#[derive(Default)]
struct ShRunner {
    seq: AtomicUsize,
    tasks: Mutex<HashMap<String, (String, Option<i32>)>>,
}

#[cfg(unix)]
impl TaskRunner for ShRunner {
    fn execute(&self, r: TaskRequest) -> Result<Task, String> {
        let script = if r.merge_error_to_stdout { format!("exec 2>&1; {}", r.command) } else { r.command.clone() };
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.arg("-c").arg(script);
        if let Some(cwd) = &r.cwd {
            cmd.current_dir(cwd);
        }
        for (k, v) in &r.env {
            cmd.env(k, v);
        }
        let out = cmd.output().map_err(|e| e.to_string())?;
        let id = format!("task-{}", self.seq.fetch_add(1, Ordering::SeqCst) + 1);
        let code = out.status.code();
        self.tasks.lock().unwrap().insert(id.clone(), (String::from_utf8_lossy(&out.stdout).into_owned(), code));
        Ok(task(&id, false, code))
    }
    fn get_task(&self, id: &str) -> Result<Option<Task>, String> {
        Ok(self.tasks.lock().unwrap().get(id).map(|t| task(id, false, t.1)))
    }
    fn wait_for_completion(&self, id: &str, _: i64) -> Result<Option<Task>, String> {
        self.get_task(id)
    }
    fn kill_task(&self, _: &str) -> Result<bool, String> {
        Ok(false)
    }
    fn observe(&self, id: &str) -> Result<Option<TaskObservation>, String> {
        Ok(self.tasks.lock().unwrap().get(id).map(|t| observation(id, false, if t.1 == Some(0) { "completed" } else { "failed" })))
    }
    fn get_stdout(&self, id: &str) -> Result<String, String> {
        Ok(self.tasks.lock().unwrap().get(id).map(|t| t.0.clone()).unwrap_or_default())
    }
    fn get_stderr(&self, _: &str) -> Result<String, String> {
        Ok(String::new())
    }
    fn get_combined_output(&self, id: &str) -> Result<String, String> {
        self.get_stdout(id)
    }
    fn get_combined_output_tail(&self, id: &str, max_bytes: usize) -> Result<String, String> {
        let out = self.get_stdout(id)?;
        let mut start = out.len().saturating_sub(max_bytes);
        while !out.is_char_boundary(start) {
            start += 1;
        }
        Ok(out[start..].to_string())
    }
    fn get_exit_code(&self, id: &str) -> Result<Option<i32>, String> {
        Ok(self.tasks.lock().unwrap().get(id).and_then(|t| t.1))
    }
    fn release_task(&self, id: &str) {
        self.tasks.lock().unwrap().remove(id);
    }
    fn shutdown(&self) {}
}

#[cfg(unix)]
#[test]
fn simple_task_runner_executes_real_commands() {
    let b = shell_builtins(Arc::new(ShRunner::default()));
    assert_eq!(result_parts(&call(&b, "SHELL", vec![s("echo hello from sh")])), (true, "hello from sh".into()));
    assert_eq!(result_parts(&call(&b, "SHELL", vec![s("exit 3")])), (false, "Task failed with exitCode 3".into()));
}

#[cfg(unix)]
#[test]
fn simple_task_runner_honors_cwd_env_and_merges_stderr() {
    let b = shell_builtins(Arc::new(ShRunner::default()));
    let ctx = call(&b, "SHELL_CTX", vec![s("/"), j(r#"{"GREETING":"hi-from-env"}"#)]);
    assert_eq!(display(&call(&b, "SHELL", vec![ctx, s("echo $GREETING in $(pwd)")]).as_object().unwrap().get("value").unwrap()), "hi-from-env in /");
    // mergeErrorToStdout: stderr lands in the combined output, exit 0 → ok
    assert_eq!(result_parts(&call(&b, "SHELL", vec![s("echo to-stderr 1>&2")])), (true, "to-stderr".into()));
}

#[cfg(unix)]
#[test]
fn simple_task_runner_releases_task_state_after_shell() {
    let runner = Arc::new(ShRunner::default());
    let b = shell_builtins(runner.clone());
    call(&b, "SHELL", vec![s("echo x")]);
    assert_eq!(runner.get_task("task-1").unwrap(), None); // released once the result is extracted
}

#[cfg(unix)]
#[test]
fn simple_task_runner_keeps_newest_output_after_its_cap() {
    let b = shell_builtins(Arc::new(ShRunner::default()));
    let r = call(&b, "SHELL", vec![s("yes 0123456789 | head -c 1100000; printf '\\nTAIL-MARKER\\n'")]);
    assert!(result_parts(&r).1.ends_with("TAIL-MARKER"));
}
