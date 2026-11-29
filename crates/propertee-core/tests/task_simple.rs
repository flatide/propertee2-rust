//! `SimpleTaskRunner` (Java `task/SimpleTaskRunner`): the runner-level parts of Java's
//! `ShellTest` (real `/bin/sh -c`) plus the runner contract details SHELL relies on.
//!
//! The SHELL builtin is not exercised here; [`shell`] replays the runner calls Java's
//! `builtin/Shell.run` makes (execute → wait → observe → bounded combined output → exit code →
//! release) and returns `(ok, value)` the way SHELL's Result would carry them.
#![cfg(not(target_arch = "wasm32"))]
#![cfg(unix)]
#![cfg(feature = "shell")]

use propertee_core::task::{SimpleTaskRunner, TaskRequest, TaskRunner, TaskStatus};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Java `Shell.OUTPUT_CAP_BYTES`.
const OUTPUT_CAP_BYTES: usize = 10 * 1024 * 1024;

fn request(command: &str) -> TaskRequest {
    TaskRequest { command: command.to_string(), merge_error_to_stdout: true, ..TaskRequest::default() }
}

/// Java `Shell.normalize`.
fn normalize(output: &str) -> String {
    output.trim_end_matches(['\n', '\r']).to_string()
}

/// The runner calls of Java `Shell.run` + `buildResult` (unobserved): `(ok, value)`.
fn shell(runner: &dyn TaskRunner, req: TaskRequest) -> (bool, String) {
    let task = match runner.execute(req) {
        Ok(t) => t,
        Err(e) => return (false, e),
    };
    let result = (|| -> Result<(bool, String), String> {
        let completed = runner.wait_for_completion(&task.task_id, 0)?;
        if completed.is_none() {
            return Ok((false, format!("Unknown task: {}", task.task_id)));
        }
        let obs = runner.observe(&task.task_id)?.ok_or_else(|| format!("Unknown task: {}", task.task_id))?;
        if obs.alive {
            return Ok((false, "running".to_string()));
        }
        let captured = runner.get_combined_output_tail(&task.task_id, OUTPUT_CAP_BYTES)?;
        let mut output = normalize(&captured);
        let exit_code = runner.get_exit_code(&task.task_id)?;
        if exit_code == Some(0) {
            return Ok((true, output));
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
        Ok((false, output))
    })();
    runner.release_task(&task.task_id);
    result.unwrap_or_else(|e| (false, e))
}

#[test]
fn simple_task_runner_executes_real_commands() {
    let runner = SimpleTaskRunner::new();
    assert_eq!(shell(&runner, request("echo hello from sh")), (true, "hello from sh".to_string()));
    assert_eq!(shell(&runner, request("exit 3")), (false, "Task failed with exitCode 3".to_string()));
    runner.shutdown();
}

#[test]
fn simple_task_runner_honors_cwd_env_and_merges_stderr() {
    let runner = SimpleTaskRunner::new();
    let mut req = request("echo $GREETING in $(pwd)");
    req.cwd = Some("/".to_string());
    req.env = vec![("GREETING".to_string(), "hi-from-env".to_string())];
    assert_eq!(shell(&runner, req), (true, "hi-from-env in /".to_string()));
    // mergeErrorToStdout: stderr lands in the combined output, exit 0 -> ok
    assert_eq!(shell(&runner, request("echo to-stderr 1>&2")), (true, "to-stderr".to_string()));
    runner.shutdown();
}

/// Three 400 ms commands from parallel callers overlap (no serialization in the runner).
#[test]
fn simple_task_runner_runs_parallel_shells_in_multi_thread_workers() {
    let runner = Arc::new(SimpleTaskRunner::new());
    let start = Instant::now();
    let workers: Vec<_> = ["a", "b", "c"]
        .into_iter()
        .map(|name| {
            let runner = runner.clone();
            std::thread::spawn(move || shell(runner.as_ref(), request(&format!("sleep 0.4 && echo done-{name}"))))
        })
        .collect();
    let results: Vec<(bool, String)> = workers.into_iter().map(|w| w.join().expect("worker")).collect();
    let elapsed = start.elapsed();
    assert_eq!(
        results,
        vec![(true, "done-a".to_string()), (true, "done-b".to_string()), (true, "done-c".to_string())]
    );
    assert!(elapsed < Duration::from_millis(1100), "three 400ms SHELLs should overlap, took {elapsed:?}");
    runner.shutdown();
}

#[test]
fn simple_task_runner_releases_task_state_after_shell() {
    let runner = SimpleTaskRunner::new();
    let _ = shell(&runner, request("echo x"));
    // SHELL releases the task once the result is extracted; a lightweight runner drops it
    assert_eq!(runner.get_task("task-1"), Ok(None));
    runner.shutdown();
}

#[test]
fn simple_task_runner_keeps_newest_output_after_its_one_mib_cap() {
    let runner = SimpleTaskRunner::new();
    let (ok, value) = shell(&runner, request("yes 0123456789 | head -c 1100000; printf '\\nTAIL-MARKER\\n'"));
    assert!(ok);
    assert!(value.contains("TAIL-MARKER"));
    assert!(value.len() <= 1024 * 1024);
    runner.shutdown();
}

#[test]
fn ids_count_up_and_tasks_report_their_request() {
    let runner = SimpleTaskRunner::new();
    let mut req = request("exit 0");
    req.run_id = Some("run-7".to_string());
    req.thread_id = Some(2);
    req.thread_name = Some("worker".to_string());
    let t1 = runner.execute(req).unwrap();
    let t2 = runner.execute(request("exit 0")).unwrap();
    assert_eq!((t1.task_id.as_str(), t2.task_id.as_str()), ("task-1", "task-2"));
    assert_eq!(t1.run_id.as_deref(), Some("run-7"));
    assert_eq!(t1.thread_id, Some(2));
    assert_eq!(t1.thread_name.as_deref(), Some("worker"));
    assert_eq!(t1.command, "exit 0");
    assert!(t1.pid > 0);
    assert!(t1.start_time > 0);
    let done = runner.wait_for_completion("task-1", 0).unwrap().unwrap();
    assert!(!done.alive);
    assert_eq!(done.exit_code, Some(0));
    assert_eq!(done.status, Some(TaskStatus::Completed));
    runner.shutdown();
}

#[test]
fn exit_codes_and_statuses() {
    let runner = SimpleTaskRunner::new();
    for (cmd, code) in [("exit 0", 0), ("exit 1", 1), ("exit 255", 255), ("kill -TERM $$", 143)] {
        let t = runner.execute(request(cmd)).unwrap();
        let done = runner.wait_for_completion(&t.task_id, 0).unwrap().unwrap();
        assert_eq!(done.exit_code, Some(code), "{cmd}");
        assert_eq!(runner.get_exit_code(&t.task_id), Ok(Some(code)));
        let expected = if code == 0 { TaskStatus::Completed } else { TaskStatus::Failed };
        assert_eq!(done.status, Some(expected));
        let obs = runner.observe(&t.task_id).unwrap().unwrap();
        assert_eq!(obs.status, if code == 0 { "completed" } else { "failed" });
        assert!(!obs.alive);
        assert!(obs.elapsed_ms >= 0);
    }
    runner.shutdown();
}

#[test]
fn separate_streams_and_combined_output() {
    let runner = SimpleTaskRunner::new();
    let mut req = request("printf 'out1\\nout2\\n'; printf 'err1\\n' 1>&2");
    req.merge_error_to_stdout = false;
    let t = runner.execute(req).unwrap();
    runner.wait_for_completion(&t.task_id, 0).unwrap();
    assert_eq!(runner.get_stdout(&t.task_id).unwrap(), "out1\nout2\n");
    assert_eq!(runner.get_stderr(&t.task_id).unwrap(), "err1\n");
    assert_eq!(runner.get_combined_output(&t.task_id).unwrap(), "out1\nout2\n\nerr1\n");
    // only one stream non-empty: no separator
    let mut req = request("printf 'only-err' 1>&2");
    req.merge_error_to_stdout = false;
    let t = runner.execute(req).unwrap();
    runner.wait_for_completion(&t.task_id, 0).unwrap();
    assert_eq!(runner.get_combined_output(&t.task_id).unwrap(), "only-err");
    runner.shutdown();
}

/// Java `redirectErrorStream(true)`: one pipe, so even the shell's own syntax error is in it.
#[test]
fn merged_stream_includes_shell_errors_in_order() {
    let runner = SimpleTaskRunner::new();
    let t = runner.execute(request("echo a; echo b 1>&2; echo c")).unwrap();
    runner.wait_for_completion(&t.task_id, 0).unwrap();
    assert_eq!(runner.get_stdout(&t.task_id).unwrap(), "a\nb\nc\n");
    assert_eq!(runner.get_stderr(&t.task_id).unwrap(), "");
    let t = runner.execute(request("if")).unwrap();
    let done = runner.wait_for_completion(&t.task_id, 0).unwrap().unwrap();
    assert_eq!(done.exit_code, Some(2));
    assert!(runner.get_stdout(&t.task_id).unwrap().contains("syntax error"));
    runner.shutdown();
}

#[test]
fn timed_wait_returns_while_running_then_kill() {
    let runner = SimpleTaskRunner::new();
    let t = runner.execute(request("sleep 5")).unwrap();
    assert!(t.alive);
    assert_eq!(t.status, Some(TaskStatus::Running));
    let start = Instant::now();
    let current = runner.wait_for_completion(&t.task_id, 120).unwrap().unwrap();
    let waited = start.elapsed();
    assert!(current.alive);
    assert!(waited >= Duration::from_millis(100) && waited < Duration::from_millis(2000), "{waited:?}");
    assert_eq!(runner.observe(&t.task_id).unwrap().unwrap().status, "running");
    assert_eq!(runner.get_exit_code(&t.task_id), Ok(None));
    assert_eq!(runner.kill_task(&t.task_id), Ok(true));
    let done = runner.wait_for_completion(&t.task_id, 0).unwrap().unwrap();
    assert!(!done.alive);
    assert_eq!(done.exit_code, Some(137)); // 0x80 + SIGKILL
    assert_eq!(done.status, Some(TaskStatus::Failed));
    assert_eq!(runner.kill_task(&t.task_id), Ok(false)); // no longer alive
    runner.shutdown();
}

/// stdin is a pipe kept open (Java's process stdin), not the caller's stdin: `read` waits.
#[test]
fn stdin_is_an_open_pipe() {
    let runner = SimpleTaskRunner::new();
    let t = runner.execute(request("read x; echo got=$x")).unwrap();
    let current = runner.wait_for_completion(&t.task_id, 200).unwrap().unwrap();
    assert!(current.alive);
    assert_eq!(runner.kill_task(&t.task_id), Ok(true));
    runner.wait_for_completion(&t.task_id, 0).unwrap();
    assert_eq!(runner.get_stdout(&t.task_id).unwrap(), "");
    runner.shutdown();
}

#[test]
fn one_mib_tail_is_byte_accurate() {
    let runner = SimpleTaskRunner::new();
    // 1 MiB + 10 bytes: the oldest 10 are evicted.
    let t = runner.execute(request("printf 'ABCDEFGHIJ'; head -c 1048576 /dev/zero | tr '\\0' 'x'")).unwrap();
    runner.wait_for_completion(&t.task_id, 0).unwrap();
    let out = runner.get_stdout(&t.task_id).unwrap();
    assert_eq!(out.len(), 1024 * 1024);
    assert!(out.bytes().all(|b| b == b'x'));
    runner.shutdown();
}

#[test]
fn tails_never_start_mid_utf8_sequence() {
    let runner = SimpleTaskRunner::new();
    // 1 MiB cap cuts into the first euro sign (3 bytes): the visible tail starts after it.
    let t = runner
        .execute(request("printf '\\342\\202\\254'; head -c 1048575 /dev/zero | tr '\\0' 'y'"))
        .unwrap();
    runner.wait_for_completion(&t.task_id, 0).unwrap();
    let out = runner.get_stdout(&t.task_id).unwrap();
    assert_eq!(out.len(), 1048575);
    assert!(out.bytes().all(|b| b == b'y'));
    // the bounded combined read trims to a character boundary too
    let t = runner.execute(request("printf 'a\\342\\202\\254b'")).unwrap();
    runner.wait_for_completion(&t.task_id, 0).unwrap();
    assert_eq!(runner.get_combined_output_tail(&t.task_id, 3).unwrap(), "b");
    assert_eq!(runner.get_combined_output_tail(&t.task_id, 4).unwrap(), "\u{20ac}b");
    assert_eq!(runner.get_combined_output_tail(&t.task_id, 0).unwrap(), "a\u{20ac}b");
    assert_eq!(runner.get_combined_output_tail(&t.task_id, 100).unwrap(), "a\u{20ac}b");
    // malformed output decodes like Java's new String(bytes, UTF_8)
    let t = runner.execute(request("printf 'x\\355\\240\\200y'")).unwrap();
    runner.wait_for_completion(&t.task_id, 0).unwrap();
    assert_eq!(runner.get_stdout(&t.task_id).unwrap(), "x\u{FFFD}y");
    runner.shutdown();
}

#[test]
fn launch_failure_is_a_failed_task_with_the_message_as_stderr() {
    let runner = SimpleTaskRunner::new();
    let mut req = request("echo hi");
    req.cwd = Some("/nonexistent/propertee/dir".to_string());
    let t = runner.execute(req).unwrap();
    assert!(!t.alive);
    assert_eq!(t.exit_code, Some(-1));
    assert_eq!(t.status, Some(TaskStatus::Failed));
    assert_eq!(
        runner.get_stderr(&t.task_id).unwrap(),
        "Cannot run program \"/bin/sh\" (in directory \"/nonexistent/propertee/dir\"): Exec failed, error: 2 (No such file or directory) "
    );
    // waiting on a task without a process returns it at once
    let again = runner.wait_for_completion(&t.task_id, 0).unwrap().unwrap();
    assert_eq!(again.exit_code, Some(-1));
    assert_eq!(runner.kill_task(&t.task_id), Ok(false));
    let mut failing = request("echo hi");
    failing.cwd = Some("/nonexistent/propertee/dir".to_string());
    let (ok, value) = shell(&runner, failing);
    assert!(!ok);
    assert!(value.starts_with("Cannot run program \"/bin/sh\""), "{value}");
    runner.shutdown();
}

#[test]
fn invalid_environment_is_rejected_like_process_builder() {
    let runner = SimpleTaskRunner::new();
    let mut req = request("echo hi");
    req.env = vec![("A=B".to_string(), "x".to_string())];
    assert_eq!(runner.execute(req), Err("Invalid environment variable name: \"A=B\"".to_string()));
    let mut req = request("echo hi");
    req.env = vec![("A".to_string(), "x\0y".to_string())];
    assert_eq!(runner.execute(req), Err("Invalid environment variable value: \"x\0y\"".to_string()));
    // the id was consumed (Java creates the state first)
    assert_eq!(runner.execute(request("exit 0")).unwrap().task_id, "task-3");
    runner.shutdown();
}

#[test]
fn unknown_ids_follow_java_null_conventions() {
    let runner = SimpleTaskRunner::new();
    assert_eq!(runner.get_task("task-9"), Ok(None));
    assert_eq!(runner.wait_for_completion("task-9", 0), Ok(None));
    assert_eq!(runner.wait_for_completion("task-9", 100), Ok(None));
    assert_eq!(runner.kill_task("task-9"), Ok(false));
    assert_eq!(runner.observe("task-9"), Ok(None));
    assert_eq!(runner.get_stdout("task-9"), Ok(String::new()));
    assert_eq!(runner.get_stderr("task-9"), Ok(String::new()));
    assert_eq!(runner.get_combined_output("task-9"), Ok(String::new()));
    assert_eq!(runner.get_combined_output_tail("task-9", 10), Ok(String::new()));
    assert_eq!(runner.get_exit_code("task-9"), Ok(None));
    runner.release_task("task-9");
    runner.shutdown();
}

#[test]
fn release_and_shutdown() {
    let runner = SimpleTaskRunner::new();
    let t = runner.execute(request("echo bye")).unwrap();
    runner.wait_for_completion(&t.task_id, 0).unwrap();
    runner.release_task(&t.task_id);
    assert_eq!(runner.get_task(&t.task_id), Ok(None));
    // shutdown kills what is still running and forgets every task
    let long = runner.execute(request("sleep 30")).unwrap();
    let started = Instant::now();
    runner.shutdown();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(runner.get_task(&long.task_id), Ok(None));
}

/// Java computes the timed wait's deadline as `currentTimeMillis() + timeoutMs`, which wraps
/// for a huge timeout: the wait then returns at once with the current state.
#[test]
fn a_huge_timed_wait_wraps_like_java() {
    let runner = SimpleTaskRunner::new();
    let t = runner.execute(request("sleep 5")).unwrap();
    let start = Instant::now();
    let current = runner.wait_for_completion(&t.task_id, i64::MAX).unwrap().unwrap();
    assert!(current.alive);
    assert!(start.elapsed() < Duration::from_millis(1000), "{:?}", start.elapsed());
    assert_eq!(runner.kill_task(&t.task_id), Ok(true));
    runner.wait_for_completion(&t.task_id, 0).unwrap();
    runner.shutdown();
}
