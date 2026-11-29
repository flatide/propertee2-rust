//! Host process execution for `SHELL` (Java `task/` — the v1 host-task API, ported as-is).
//!
//! Java signals failures with `RuntimeException`s (e.g. `UnsupportedTaskRunner` throws
//! `UnsupportedOperationException`); here fallible calls return `Err(message)` and the SHELL
//! builtin turns the message into `Result.error(message)` exactly where Java catches.

#[cfg(all(not(target_arch = "wasm32"), feature = "shell"))]
pub mod simple;
#[cfg(all(not(target_arch = "wasm32"), feature = "shell"))]
pub use simple::SimpleTaskRunner;

/// Java `TaskRequest`: one process to start, as `SHELL` builds it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskRequest {
    /// The run the task belongs to, for a host that groups tasks by run
    /// ([`BuiltinsConfig::run_id`](crate::builtin::BuiltinsConfig::run_id)).
    pub run_id: Option<String>,
    /// The id of the monitored `multi` worker that runs the command (`None` elsewhere).
    pub thread_id: Option<i32>,
    /// That worker's function name.
    pub thread_name: Option<String>,
    /// The command line (`SimpleTaskRunner` runs it with `/bin/sh -c`).
    pub command: String,
    /// The `timeout` of the SHELL context or options in milliseconds (0 = none; Java's `(long)`
    /// conversion). A hint for the runner: `SimpleTaskRunner` does not enforce it, as Java's
    /// does not.
    pub timeout_ms: i64,
    /// The working directory (`None`: the host process's current directory).
    pub cwd: Option<String>,
    /// Extra environment variables, in insertion order.
    pub env: Vec<(String, String)>,
    /// Send stderr into the stdout stream (Java `redirectErrorStream(true)`); `SHELL` always does.
    pub merge_error_to_stdout: bool,
}

/// Java `TaskStatus` (wire names via [`TaskStatus::value`]). `SimpleTaskRunner` reports only
/// `Running`, `Completed` and `Failed`; the others are for runners that track more (Java's
/// managed task engine).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskStatus {
    /// Being launched.
    Starting,
    /// The process is alive.
    Running,
    /// The process exited with code 0.
    Completed,
    /// The process exited with another code or could not be launched (`SimpleTaskRunner` also
    /// reports a killed process so).
    Failed,
    /// Killed through the runner (a runner that records kills).
    Killed,
    /// Still running, no longer attached to the runner that started it.
    Detached,
    /// Ended without a known outcome (e.g. its process vanished).
    Lost,
}

impl TaskStatus {
    /// The lowercase wire name: `starting`, `running`, `completed`, `failed`, `killed`,
    /// `detached` or `lost` (Java `value()`).
    pub fn value(self) -> &'static str {
        match self {
            TaskStatus::Starting => "starting",
            TaskStatus::Running => "running",
            TaskStatus::Completed => "completed",
            TaskStatus::Failed => "failed",
            TaskStatus::Killed => "killed",
            TaskStatus::Detached => "detached",
            TaskStatus::Lost => "lost",
        }
    }

    /// Not finished yet: `Starting`, `Running` or `Detached` (Java `isTransient()`).
    pub fn is_transient(self) -> bool {
        matches!(self, TaskStatus::Starting | TaskStatus::Running | TaskStatus::Detached)
    }
}

/// Java `Task` (the fields a runner reports; persistence-only fields are omitted).
/// `SimpleTaskRunner` fills the request's fields, `task_id`, `pid`, `status`, `alive`,
/// `start_time` and `exit_code`; the rest stay at their defaults for runners that track more.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Task {
    /// The runner's id for the task (`SimpleTaskRunner`: `task-1`, `task-2`, … per runner).
    pub task_id: String,
    /// The request's [`TaskRequest::run_id`].
    pub run_id: Option<String>,
    /// The request's [`TaskRequest::thread_id`].
    pub thread_id: Option<i32>,
    /// The request's [`TaskRequest::thread_name`].
    pub thread_name: Option<String>,
    /// The request's command line.
    pub command: String,
    /// The process id (0 when the process did not start or the id does not fit an `i32`).
    pub pid: i32,
    /// The process group id (0 when not tracked).
    pub pgid: i32,
    /// The current status.
    pub status: Option<TaskStatus>,
    /// The process is still running.
    pub alive: bool,
    /// Epoch millis.
    pub start_time: i64,
    /// When the process ended, in epoch millis.
    pub end_time: Option<i64>,
    /// The exit code once the process ended: `0x80 + signal` for a signalled process, -1 when it
    /// could not be launched.
    pub exit_code: Option<i32>,
    /// The request's timeout in milliseconds.
    pub timeout_ms: i64,
    /// The working directory.
    pub cwd: Option<String>,
    /// The host instance that started the task (multi-instance runners).
    pub host_instance_id: Option<String>,
    /// When stdout last produced output, in epoch millis.
    pub last_stdout_at: Option<i64>,
    /// When stderr last produced output, in epoch millis.
    pub last_stderr_at: Option<i64>,
    /// The task's record has been archived (persisting runners).
    pub archived: bool,
    /// The end of the stdout output, as the runner keeps it.
    pub stdout_tail: Option<String>,
    /// The end of the stderr output, as the runner keeps it.
    pub stderr_tail: Option<String>,
}

/// Java `TaskObservation`: a task's state as a monitor sees it. `SimpleTaskRunner` fills
/// `task_id`, `status`, `alive` and `elapsed_ms`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskObservation {
    /// The task observed.
    pub task_id: String,
    /// The status's wire name ([`TaskStatus::value`]).
    pub status: String,
    /// The process is still running.
    pub alive: bool,
    /// Milliseconds since the task started.
    pub elapsed_ms: i64,
    /// When stdout last produced output, in epoch millis.
    pub last_stdout_at: Option<i64>,
    /// When stderr last produced output, in epoch millis.
    pub last_stderr_at: Option<i64>,
    /// Milliseconds since the last output.
    pub last_output_age_ms: Option<i64>,
    /// The task has run longer than its timeout.
    pub timeout_exceeded: bool,
    /// The runner's remarks on the task's health.
    pub health_hints: Vec<String>,
}

/// Java `TaskRunner` — process execution, waiting, killing, output capture (no persistence).
pub trait TaskRunner: Send + Sync {
    /// Start the request's process and return its task. A process that cannot be launched is,
    /// as in Java, a task that is not alive (exit code -1, the launch error as its stderr);
    /// `Err` when the runner refuses the request (`SimpleTaskRunner`: e.g. an invalid environment
    /// variable).
    fn execute(&self, request: TaskRequest) -> Result<Task, String>;
    /// Current process only (in-memory); `Ok(None)` for an unknown id.
    fn get_task(&self, task_id: &str) -> Result<Option<Task>, String>;
    /// `timeout_ms <= 0` waits until the process ends; otherwise returns after at most about
    /// `timeout_ms` with the current state. `Ok(None)` for an unknown id.
    fn wait_for_completion(&self, task_id: &str, timeout_ms: i64) -> Result<Option<Task>, String>;
    /// Kill the task's process: `Ok(true)` when it was alive, `Ok(false)` for a finished task or
    /// an unknown id.
    fn kill_task(&self, task_id: &str) -> Result<bool, String>;
    /// The task as a monitor sees it; `Ok(None)` for an unknown id.
    fn observe(&self, task_id: &str) -> Result<Option<TaskObservation>, String>;
    /// The captured stdout (empty for an unknown id).
    fn get_stdout(&self, task_id: &str) -> Result<String, String>;
    /// The captured stderr (empty for an unknown id, and when it was merged into stdout).
    fn get_stderr(&self, task_id: &str) -> Result<String, String>;
    /// stdout, then stderr, joined by a `\n` when both are non-empty (empty for an unknown id).
    fn get_combined_output(&self, task_id: &str) -> Result<String, String>;
    /// At most the last `max_bytes` bytes of combined output (UTF-8, never starting mid-sequence).
    fn get_combined_output_tail(&self, task_id: &str, max_bytes: usize) -> Result<String, String>;
    /// The exit code once the process ended; `Ok(None)` while it runs or for an unknown id.
    fn get_exit_code(&self, task_id: &str) -> Result<Option<i32>, String>;
    /// The caller no longer needs the task's in-memory state (may free it at once).
    fn release_task(&self, task_id: &str);
    /// The host is done with the runner: kill the tasks still running and forget every task.
    fn shutdown(&self);
}

/// The default runner when a host provides no process execution (Java `UnsupportedTaskRunner`):
/// every call fails with `SHELL() requires a host-provided TaskRunner in this environment`
/// (fixtures 72/78/80).
#[derive(Clone, Copy, Debug, Default)]
pub struct UnsupportedTaskRunner;

/// Java `UnsupportedTaskRunner.MESSAGE`.
pub const UNSUPPORTED_MESSAGE: &str = "SHELL() requires a host-provided TaskRunner in this environment";

impl TaskRunner for UnsupportedTaskRunner {
    fn execute(&self, _request: TaskRequest) -> Result<Task, String> {
        Err(UNSUPPORTED_MESSAGE.to_string())
    }
    fn get_task(&self, _task_id: &str) -> Result<Option<Task>, String> {
        Err(UNSUPPORTED_MESSAGE.to_string())
    }
    fn wait_for_completion(&self, _task_id: &str, _timeout_ms: i64) -> Result<Option<Task>, String> {
        Err(UNSUPPORTED_MESSAGE.to_string())
    }
    fn kill_task(&self, _task_id: &str) -> Result<bool, String> {
        Err(UNSUPPORTED_MESSAGE.to_string())
    }
    fn observe(&self, _task_id: &str) -> Result<Option<TaskObservation>, String> {
        Err(UNSUPPORTED_MESSAGE.to_string())
    }
    fn get_stdout(&self, _task_id: &str) -> Result<String, String> {
        Err(UNSUPPORTED_MESSAGE.to_string())
    }
    fn get_stderr(&self, _task_id: &str) -> Result<String, String> {
        Err(UNSUPPORTED_MESSAGE.to_string())
    }
    fn get_combined_output(&self, _task_id: &str) -> Result<String, String> {
        Err(UNSUPPORTED_MESSAGE.to_string())
    }
    fn get_combined_output_tail(&self, _task_id: &str, _max_bytes: usize) -> Result<String, String> {
        Err(UNSUPPORTED_MESSAGE.to_string())
    }
    fn get_exit_code(&self, _task_id: &str) -> Result<Option<i32>, String> {
        Err(UNSUPPORTED_MESSAGE.to_string())
    }
    fn release_task(&self, _task_id: &str) {}
    fn shutdown(&self) {}
}
