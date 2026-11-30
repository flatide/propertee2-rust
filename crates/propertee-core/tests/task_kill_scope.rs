//! What `SimpleTaskRunner::kill_task` stops — the kill every abort of a run applies to its running
//! SHELL tasks, and a `STOP_THREAD` to the SHELL of the thread it stops (spec v0.39.0). Like the
//! jar's `killTask` (`destroyTree`, since spec v0.39.0), it is a SIGKILL to the task's `/bin/sh`
//! and to what that shell started: the shell runs nothing more, and neither does a process it
//! started itself (the jar's `SimpleTaskRunner` gives the same three answers, 3 of 3 runs; the
//! 0.50.0 jar, which killed the shell alone, let that process run to its end).
#![cfg(all(unix, feature = "shell"))]

use propertee_core::task::{SimpleTaskRunner, TaskRequest, TaskRunner};
use std::time::{Duration, Instant};

#[test]
fn a_kill_stops_the_shell_and_the_processes_it_started() {
    let dir = std::env::temp_dir().join(format!("propertee-kill-scope-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.display();
    // the subshell is a process of its own: it writes `child` half a second after `started`;
    // the shell writes `shell` once the subshell is done
    let command = format!("(echo s > '{d}/started'; sleep 0.5; echo x > '{d}/child'); echo x > '{d}/shell'");
    let runner = SimpleTaskRunner::new();
    let task = runner.execute(TaskRequest { command, merge_error_to_stdout: true, ..TaskRequest::default() }).unwrap();
    let t0 = Instant::now();
    while !dir.join("started").exists() {
        assert!(t0.elapsed() < Duration::from_secs(20), "the subshell never started");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(runner.kill_task(&task.task_id), Ok(true));
    std::thread::sleep(Duration::from_millis(1_500));
    assert!(!dir.join("child").exists(), "the process the shell started was killed too");
    assert!(!dir.join("shell").exists(), "the killed shell ran nothing more");
    let done = runner.wait_for_completion(&task.task_id, 0).unwrap().unwrap();
    assert_eq!(done.exit_code, Some(137)); // 0x80 + SIGKILL, as in the jar
    runner.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
