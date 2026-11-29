//! SHELL on an aborted run: the task is killed (`TaskRunner::kill_task`) and the wait returns at
//! once — a deliberate deviation: the jar never interrupts a blocked call on abort (no core or CLI
//! code interrupts another thread), so its aborted run waits until the process exits. The blocked
//! helper thread cannot be interrupted either, so `BuiltinsConfig::abort` kills the task through
//! an `AbortHandle::on_abort` callback.

use propertee_core::builtin::{Builtins, BuiltinsConfig};
use propertee_core::coop::AbortHandle;
use propertee_core::task::{Task, TaskObservation, TaskRequest, TaskRunner, TaskStatus};
use propertee_core::value::Value;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// One task that runs until it is killed.
#[derive(Default)]
struct UntilKilled {
    killed: Mutex<Vec<String>>,
    changed: Condvar,
}

impl UntilKilled {
    fn task(&self) -> Task {
        let killed = !self.killed.lock().unwrap().is_empty();
        Task {
            task_id: "t1".to_string(),
            alive: !killed,
            exit_code: killed.then_some(137),
            status: Some(if killed { TaskStatus::Killed } else { TaskStatus::Running }),
            ..Task::default()
        }
    }
}

impl TaskRunner for UntilKilled {
    fn execute(&self, _request: TaskRequest) -> Result<Task, String> {
        Ok(self.task())
    }
    fn get_task(&self, _id: &str) -> Result<Option<Task>, String> {
        Ok(Some(self.task()))
    }
    fn wait_for_completion(&self, _id: &str, timeout_ms: i64) -> Result<Option<Task>, String> {
        assert!(timeout_ms <= 0, "an unobserved SHELL waits without a timeout");
        let mut killed = self.killed.lock().unwrap();
        while killed.is_empty() {
            killed = self.changed.wait(killed).unwrap();
        }
        drop(killed);
        Ok(Some(self.task()))
    }
    fn kill_task(&self, id: &str) -> Result<bool, String> {
        self.killed.lock().unwrap().push(id.to_string());
        self.changed.notify_all();
        Ok(true)
    }
    fn observe(&self, _id: &str) -> Result<Option<TaskObservation>, String> {
        Ok(None)
    }
    fn get_stdout(&self, _id: &str) -> Result<String, String> {
        Ok(String::new())
    }
    fn get_stderr(&self, _id: &str) -> Result<String, String> {
        Ok(String::new())
    }
    fn get_combined_output(&self, _id: &str) -> Result<String, String> {
        Ok(String::new())
    }
    fn get_combined_output_tail(&self, _id: &str, _max: usize) -> Result<String, String> {
        Ok(String::new())
    }
    fn get_exit_code(&self, _id: &str) -> Result<Option<i32>, String> {
        Ok(self.task().exit_code)
    }
    fn release_task(&self, _id: &str) {}
    fn shutdown(&self) {}
}

fn builtins(runner: Arc<UntilKilled>, abort: Option<AbortHandle>) -> Builtins {
    Builtins::standard(BuiltinsConfig { task_runner: runner, abort, ..BuiltinsConfig::default() })
}

#[test]
fn an_abort_kills_the_running_task_and_ends_the_wait() {
    let runner = Arc::new(UntilKilled::default());
    let abort = AbortHandle::new();
    let b = Arc::new(builtins(Arc::clone(&runner), Some(abort.clone())));
    let call = {
        let b = Arc::clone(&b);
        std::thread::spawn(move || b.invoke("SHELL", vec![Value::from("sleep 1000")]))
    };
    std::thread::sleep(Duration::from_millis(50));
    assert!(!call.is_finished(), "SHELL must still be waiting for the task");
    abort.abort();
    let result = call.join().expect("SHELL thread").expect("SHELL value");
    assert!(result.is_result());
    assert_eq!(*runner.killed.lock().unwrap(), vec!["t1".to_string()]);
}

#[test]
fn a_finished_shell_leaves_no_kill_behind() {
    let runner = Arc::new(UntilKilled::default());
    runner.kill_task("t1").unwrap(); // the task is already over: the wait returns at once
    let abort = AbortHandle::new();
    let b = builtins(Arc::clone(&runner), Some(abort.clone()));
    b.invoke("SHELL", vec![Value::from("true")]).expect("SHELL value");
    abort.abort();
    assert_eq!(runner.killed.lock().unwrap().len(), 1, "no kill after the call returned");
}
