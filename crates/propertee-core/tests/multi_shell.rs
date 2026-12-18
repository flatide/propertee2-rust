//! Java `builtin/ShellTest`'s `multi` scenarios through the interpreter (the registry-level ports
//! live in `builtins_shell.rs`): parallel SHELL workers over a host runner, and the monitor's
//! SHELL observation (spec v0.21.0 — `WorkerShellObservation`) with a fake `TaskRunner`. Plus
//! the observation's projection rules: one replace-on-next-call slot, the one-line output tail,
//! `updated` only on a changed sample, `{}` for what a runner cannot report.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::VirtualClock;
use propertee_core::task::{Task, TaskObservation, TaskRequest, TaskRunner, TaskStatus};
use propertee_core::value::Obj;
use propertee_core::Engine;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(feature = "shell")]
use std::time::{Duration, Instant};

fn run(engine: &Engine, src: &str) -> String {
    engine.run(src, &Obj::new()).expect("run")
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

fn observation(id: &str) -> TaskObservation {
    TaskObservation { task_id: id.to_string(), alive: false, status: "completed".to_string(), ..TaskObservation::default() }
}

/// Java `ShellTest.EchoRunner`: distinct ids, each task echoes its command's argument.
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
        Ok(Some(observation(id)))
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

/// Java `multiThreadShellRunsParallelTasksViaRunnerWithDistinctResults`: each parallel worker's
/// Result carries its own command's output.
#[test]
fn multi_thread_shell_runs_parallel_tasks_via_runner_with_distinct_results() {
    let mut e = Engine::new();
    e.set_task_runner(Arc::new(EchoRunner::default()));
    let out = run(
        &e,
        "function worker(name) do\n    return SHELL(\"echo \" + name)\nend\nmulti result do\n    thread alpha: worker(\"alpha\")\n    thread beta: worker(\"beta\")\n    thread gamma: worker(\"gamma\")\nend\nPRINT(result.alpha.value.ok)\nPRINT(result.alpha.value.value)\nPRINT(result.beta.value.value)\nPRINT(result.gamma.value.value)\n",
    );
    assert_eq!(out, "true\nalpha\nbeta\ngamma\n");
}

/// The monitored runner of Java `monitoredShellPublishesLatestLineAndWorkerMetadataWithoutAnotherWatchdog`:
/// alive at the first bounded wait, done at the second, the output growing by one line.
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
        Ok(Some(observation(id)))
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

/// Java `monitoredShellPublishesLatestLineAndWorkerMetadataWithoutAnotherWatchdog`: a monitor
/// makes the worker's own SHELL wait publish bounded progress; the request carries the worker's
/// thread id and function name.
#[test]
fn monitored_shell_publishes_latest_line_and_worker_metadata_without_another_watchdog() {
    let runner = Arc::new(ProgressRunner::default());
    let mut e = Engine::new();
    e.set_task_runner(runner.clone());
    let out = run(
        &e,
        "function worker() do\n    return SHELL(\"ignored\")\nend\nmulti result do\n    thread job: worker()\nmonitor 1000\n    PRINT(result.job.value.shell.pid)\n    PRINT(result.job.value.shell.output)\n    PRINT(result.job.value.shell.updated)\nend\nPRINT(result.job.value.value)\n",
    );
    assert_eq!(out, "4321\nsecond\ntrue\nfirst\nsecond\n");
    assert_eq!(runner.waits.load(Ordering::SeqCst), 2);
    assert!(runner.bounded_reads.load(Ordering::SeqCst) >= 3);
    let req = runner.request.lock().unwrap().clone().unwrap();
    assert_eq!(req.thread_id, Some(1));
    assert_eq!(req.thread_name.as_deref(), Some("worker"));
}

/// Java `simpleTaskRunnerRunsParallelShellsInMultiThreadWorkers`: through the real runner, each
/// worker's Result carries its own output, and the three 400 ms sleeps overlap.
#[cfg(feature = "shell")]
#[test]
fn simple_task_runner_runs_parallel_shells_in_multi_thread_workers() {
    let runner = Arc::new(propertee_core::task::SimpleTaskRunner::new());
    let mut e = Engine::new();
    e.set_task_runner(runner.clone());
    let started = Instant::now();
    let out = run(
        &e,
        "function job(name) do\n    return SHELL(\"sleep 0.4 && echo done-\" + name)\nend\nmulti result do\n    thread a: job(\"a\")\n    thread b: job(\"b\")\n    thread c: job(\"c\")\nend\nPRINT(result.a.value.ok)\nPRINT(result.a.value.value)\nPRINT(result.b.value.value)\nPRINT(result.c.value.value)\n",
    );
    let elapsed = started.elapsed();
    runner.shutdown();
    assert_eq!(out, "true\ndone-a\ndone-b\ndone-c\n");
    assert!(elapsed < Duration::from_millis(1100), "three 400 ms SHELLs should overlap, took {elapsed:?}");
}

// ---- the projection's rules (Rust-only, against a scripted runner) ---------------------------

/// What one scripted task reports: its output samples (one per bounded wait), exit code, whether
/// the runner reports a final status, and how many waits happened.
struct Plan {
    samples: Vec<String>,
    exit: i32,
    with_status: bool,
    at: usize,
}

/// A runner whose tasks report what a script asks for: `<exit>|<status>|<output>`, the output
/// growing over the bounded waits (`;` separates the samples).
#[derive(Default)]
struct ScriptedRunner {
    seq: AtomicUsize,
    plans: Mutex<HashMap<String, Plan>>,
}

impl ScriptedRunner {
    fn sample(&self, id: &str) -> String {
        let plans = self.plans.lock().unwrap();
        let p = &plans[id];
        p.samples.get(p.at.saturating_sub(1)).cloned().unwrap_or_default()
    }
}

impl TaskRunner for ScriptedRunner {
    fn execute(&self, r: TaskRequest) -> Result<Task, String> {
        let id = format!("t{}", self.seq.fetch_add(1, Ordering::SeqCst) + 1);
        let mut parts = r.command.splitn(3, '|');
        let exit: i32 = parts.next().unwrap_or("0").parse().unwrap_or(0);
        let with_status = parts.next() == Some("status");
        let samples: Vec<String> = parts.next().unwrap_or("").split(';').map(|s| s.replace("\\n", "\n")).collect();
        self.plans.lock().unwrap().insert(id.clone(), Plan { samples, exit, with_status, at: 0 });
        let mut t = task(&id, true, None);
        t.status = None;
        t.pid = 77;
        Ok(t)
    }
    fn get_task(&self, _: &str) -> Result<Option<Task>, String> {
        Ok(None)
    }
    fn wait_for_completion(&self, id: &str, _: i64) -> Result<Option<Task>, String> {
        let mut plans = self.plans.lock().unwrap();
        let p = plans.get_mut(id).unwrap();
        p.at += 1;
        let alive = p.at < p.samples.len();
        let mut t = task(id, alive, if alive { None } else { Some(p.exit) });
        t.pid = 77;
        t.start_time = 1_000;
        t.status = if p.with_status && !alive { Some(if p.exit == 0 { TaskStatus::Completed } else { TaskStatus::Failed }) } else { None };
        Ok(Some(t))
    }
    fn kill_task(&self, _: &str) -> Result<bool, String> {
        Ok(false)
    }
    fn observe(&self, id: &str) -> Result<Option<TaskObservation>, String> {
        Ok(Some(observation(id)))
    }
    fn get_stdout(&self, id: &str) -> Result<String, String> {
        Ok(self.sample(id))
    }
    fn get_stderr(&self, _: &str) -> Result<String, String> {
        Ok(String::new())
    }
    fn get_combined_output(&self, id: &str) -> Result<String, String> {
        Ok(self.sample(id))
    }
    fn get_combined_output_tail(&self, id: &str, _: usize) -> Result<String, String> {
        Ok(self.sample(id))
    }
    fn get_exit_code(&self, id: &str) -> Result<Option<i32>, String> {
        Ok(Some(self.plans.lock().unwrap()[id].exit))
    }
    fn release_task(&self, _: &str) {}
    fn shutdown(&self) {}
}

fn scripted(src: &str) -> String {
    let mut e = Engine::new();
    e.set_task_runner(Arc::new(ScriptedRunner::default()));
    e.set_clock(Arc::new(VirtualClock::new(1_000_000, 0)));
    run(&e, src)
}

/// A worker that never calls SHELL projects `shell: {}` (and, giving no `PROGRESS`, `progress: {}`
/// — spec v0.45.0); one that did shows the task's metadata, the last line of its output and
/// whether it changed since the previous capture.
#[test]
fn projection_shape_and_one_line_tail() {
    let out = scripted(
        "function quiet() do\n    return 5\nend\nfunction loud() do\n    return SHELL(\"0|status|a\\nb\\nlast\\n\")\nend\nmulti r do\n    thread q: quiet()\n    thread l: loud()\nmonitor 10\n    PRINT(r.q.value)\n    s = r.l.value.shell\n    PRINT(s.active, s.taskId, s.pid, s.status, s.exitCode, JSON_FORMAT(s.output), s.updated, s.result.ok, s.result.value)\nend\nPRINT(r.q.value, r.l.value.value)\n",
    );
    assert_eq!(
        out,
        "{ \"id\": 1, \"key\": 'q', \"functionName\": 'quiet', \"state\": 'done', \"progress\": {}, \"returnValue\": 5, \"shell\": {} }\nfalse t1 77 completed 0 \"last\" true true a\nb\nlast\n5 a\nb\nlast\n"
    );
}

/// Without a runner status, the final status comes from the Result (`completed` / `failed`); a
/// later SHELL replaces the slot; `updated` is consumed by the capture that saw it.
#[test]
fn status_fallback_slot_replacement_and_updated_consumption() {
    let out = scripted(
        "function w() do\n    a = SHELL(\"3||boom\\n\")\n    SLEEP(50)\n    b = SHELL(\"0||ok\\n\")\n    SLEEP(50)\n    return [a.ok, b.ok]\nend\nmulti r do\n    thread w: w()\nmonitor 30\n    s = r.w.value.shell\n    PRINT(r.w.value.state, s.status, s.exitCode, JSON_FORMAT(s.output), s.updated, s.taskId)\nend\nPRINT(r.w.value)\n",
    );
    assert_eq!(
        out,
        "running failed 3 \"boom\" true t1\nrunning completed 0 \"ok\" true t2\nrunning completed 0 \"\" false t2\ndone completed 0 \"\" false t2\n[ false, true ]\n"
    );
}

/// A SHELL that fails before a task exists (no runner: the default `UnsupportedTaskRunner`)
/// still fills the slot: inactive, `failed`, no task metadata (fixture 132's shape).
#[test]
fn shell_without_a_task_projects_failed_without_metadata() {
    let mut e = Engine::new();
    e.set_clock(Arc::new(VirtualClock::new(0, 0)));
    let out = run(
        &e,
        "function w() do\n    return SHELL(\"x\")\nend\nmulti r do\n    thread a: w()\nmonitor 10\n    s = r.a.value.shell\n    PRINT(s.active, s.taskId, s.pid, s.status, s.exitCode, s.output, s.updated, s.result.ok)\nend\n",
    );
    assert_eq!(out, "false {} {} failed {}  false false\n");
}

/// The projection exists only for a monitor with a result variable; without the monitor (or
/// after the block) the collection holds the ordinary Results.
#[test]
fn projection_only_inside_the_monitor() {
    let out = scripted(
        "function w() do\n    return SHELL(\"0||x\\n\")\nend\nmulti r do\n    thread a: w()\nend\nPRINT(r.a.value.ok, HAS_KEY(r.a.value, \"shell\"))\nmulti q do\n    thread a: w()\nmonitor 5\n    PRINT(HAS_KEY(q.a.value, \"shell\"))\nend\nPRINT(HAS_KEY(q.a.value, \"shell\"), q.a.value.value)\n",
    );
    assert_eq!(out, "true false\ntrue\nfalse x\n");
}

/// Many concurrent SHELLs through the real runner: a short task's completion is never held up
/// by a longer one (each launch's pipes stay its own).
#[cfg(feature = "shell")]
#[test]
fn concurrent_shells_complete_independently() {
    let runner = Arc::new(propertee_core::task::SimpleTaskRunner::new());
    let mut e = Engine::new();
    e.set_task_runner(runner.clone());
    let src = "function job(secs) do\n    t0 = MILTIME()\n    r = SHELL(\"sleep \" + secs + \" && echo x\")\n    return MILTIME() - t0\nend\nmulti r do\n    thread a: job(\"0.6\")\n    thread b: job(\"0.05\")\n    thread c: job(\"0.3\")\n    thread d: job(\"0.05\")\nend\nPRINT(r.b.value < 280, r.d.value < 280)\n";
    for _ in 0..5 {
        assert_eq!(run(&e, src), "true true\n");
    }
    runner.shutdown();
}
