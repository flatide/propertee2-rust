//! Java `WorkerShellObservation`: the replace-on-next-call SHELL observation slot of one logical
//! `multi` worker, and the monitor's thread-information projection of that worker (spec v0.21.0).
//!
//! A monitored worker's SHELL call updates the slot off the baton (from the blocking SHELL wait,
//! through [`ShellObserver`]); the monitor reads it on the baton when it captures the result
//! collection. One mutex keeps the two views consistent; no per-SHELL history is kept.

use super::modules::lock;
use crate::builtin::ShellObserver;
use crate::coop::Clock;
use crate::task::{Task, TaskRequest};
use crate::error::TeeError;
use crate::value::{Obj, Value};
use std::sync::{Arc, Mutex};

/// The mutable part of the slot (Java's `synchronized` fields).
#[derive(Default)]
struct Slot {
    has_shell: bool,
    active: bool,
    task_id: Option<String>,
    pid: i32,
    status: Option<String>,
    exit_code: Option<i32>,
    started_at: i64,
    ended_at: i64,
    result: Option<Value>,
    bounded_output: String,
    last_line: String,
    output_revision: u64,
    delivered_revision: u64,
}

/// Java `WorkerShellObservation`.
pub(crate) struct WorkerShellObservation {
    thread_id: i32,
    function_name: String,
    result_key: String,
    /// Java `System.currentTimeMillis()`: the run's clock.
    clock: Arc<dyn Clock>,
    slot: Mutex<Slot>,
}

impl WorkerShellObservation {
    pub(crate) fn new(thread_id: i32, function_name: &str, result_key: &str, clock: Arc<dyn Clock>) -> WorkerShellObservation {
        WorkerShellObservation {
            thread_id,
            function_name: function_name.to_string(),
            result_key: result_key.to_string(),
            clock,
            slot: Mutex::new(Slot::default()),
        }
    }

    /// Java `monitorValue`: build (and consume) this worker's monitor-only value projection —
    /// `{id, key, functionName, state, progress, returnValue, shell}`, with copies of the
    /// worker's progress (spec v0.45.0; `{}` until it has given one), of the return value and of
    /// the last SHELL result.
    pub(crate) fn monitor_value(&self, thread_state: &str, progress: Option<Value>, return_value: Value) -> Result<Value, TeeError> {
        let mut info = Obj::with_capacity(7);
        info.insert("id", Value::Int(i64::from(self.thread_id)));
        info.insert("key", Value::from(self.result_key.as_str()));
        info.insert("functionName", Value::from(self.function_name.as_str()));
        info.insert("state", Value::from(thread_state));
        info.insert("progress", progress.map(|p| p.deep_copy()).transpose()?.unwrap_or_else(Value::empty_object));
        info.insert("returnValue", return_value.deep_copy()?);
        let mut s = lock(&self.slot);
        if !s.has_shell {
            info.insert("shell", Value::empty_object());
            return Ok(Value::object(info));
        }
        let updated = s.output_revision > s.delivered_revision;
        if updated {
            s.delivered_revision = s.output_revision;
        }
        let or_empty = |v: Option<Value>| v.unwrap_or_else(Value::empty_object);
        let mut shell = Obj::with_capacity(9);
        shell.insert("active", Value::Bool(s.active));
        shell.insert("taskId", or_empty(s.task_id.as_deref().map(Value::from)));
        shell.insert("pid", or_empty((s.pid > 0).then_some(Value::Int(i64::from(s.pid)))));
        shell.insert("status", Value::from(s.status.as_deref().unwrap_or("running")));
        shell.insert("elapsedMs", Value::Int(i64::from(self.elapsed_ms(&s))));
        shell.insert("exitCode", or_empty(s.exit_code.map(|c| Value::Int(i64::from(c)))));
        shell.insert("output", Value::from(if updated { s.last_line.as_str() } else { "" }));
        shell.insert("updated", Value::Bool(updated));
        let result = s.result.clone();
        drop(s); // the copy locks the result's containers
        shell.insert("result", or_empty(result.map(|r| r.deep_copy()).transpose()?));
        info.insert("shell", Value::object(shell));
        Ok(Value::object(info))
    }

    /// Java `elapsedMs`: from the SHELL's start to its end (or now), clamped to an `int`.
    fn elapsed_ms(&self, s: &Slot) -> i32 {
        let end = if s.ended_at > 0 { s.ended_at } else { self.clock.wall_ms() };
        let elapsed = if s.started_at > 0 { end.saturating_sub(s.started_at).max(0) } else { 0 };
        i32::try_from(elapsed).unwrap_or(i32::MAX)
    }
}

/// Java `updateTask`: the task fields a runner reported.
fn update_task(s: &mut Slot, task: &Task) {
    s.task_id = Some(task.task_id.clone());
    if task.pid > 0 {
        s.pid = task.pid;
    }
    if let Some(status) = task.status {
        s.status = Some(status.value().to_string());
    }
    if let Some(code) = task.exit_code {
        s.exit_code = Some(code);
    }
    if task.start_time > 0 {
        s.started_at = task.start_time;
    }
}

/// Java `updateOutput`: a changed bounded sample bumps the output revision.
fn update_output(s: &mut Slot, output: &str) {
    if output == s.bounded_output {
        return;
    }
    s.bounded_output = output.to_string();
    s.last_line = last_line(output).to_string();
    s.output_revision += 1;
}

/// Java `resultOk`.
fn result_ok(v: &Value) -> bool {
    matches!(v, Value::Object(o) if matches!(o.get("ok"), Some(Value::Bool(true))))
}

/// Java `lastLine`: the newest logical line of `output`. A single trailing line ending
/// terminates the latest line (it is not an extra empty line); two consecutive endings do emit
/// a new empty line.
fn last_line(output: &str) -> &str {
    let b = output.as_bytes();
    let mut end = b.len();
    if end == 0 {
        return "";
    }
    match b[end - 1] {
        b'\n' => {
            end -= 1;
            if end > 0 && b[end - 1] == b'\r' {
                end -= 1;
            }
        }
        b'\r' => end -= 1,
        _ => {}
    }
    if end == 0 {
        return "";
    }
    let cut = b[..end].iter().rposition(|&c| c == b'\n' || c == b'\r').map_or(0, |i| i + 1);
    output.get(cut..end).unwrap_or("")
}

impl ShellObserver for WorkerShellObservation {
    fn starting(&self, request: &mut TaskRequest) {
        request.thread_id = Some(self.thread_id);
        request.thread_name = Some(self.function_name.clone());
        let now = self.clock.wall_ms();
        let mut s = lock(&self.slot);
        *s = Slot { has_shell: true, active: true, status: Some("starting".to_string()), started_at: now, ..Slot::default() };
    }

    fn started(&self, task: &Task) {
        let mut s = lock(&self.slot);
        update_task(&mut s, task);
        s.active = task.alive;
        if s.status.as_deref().is_none_or(|st| st == "starting") {
            s.status = Some("running".to_string());
        }
    }

    fn progress(&self, task: &Task, bounded_output: &str) {
        let mut s = lock(&self.slot);
        update_task(&mut s, task);
        s.active = task.alive;
        update_output(&mut s, bounded_output);
    }

    fn completed(&self, task: Option<&Task>, result: &Value, bounded_output: &str) {
        let now = self.clock.wall_ms();
        // Java keeps a copy (a SHELL result never contains itself; were it to, it is kept as is)
        let kept = result.deep_copy().unwrap_or_else(|_| result.clone());
        let mut s = lock(&self.slot);
        if let Some(t) = task {
            update_task(&mut s, t);
        }
        update_output(&mut s, bounded_output);
        s.active = false;
        s.ended_at = now;
        s.result = Some(kept);
        if task.is_none_or(|t| t.status.is_none()) {
            s.status = Some(if result_ok(result) { "completed" } else { "failed" }.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::last_line;

    /// Java `WorkerShellObservation.lastLine`.
    #[test]
    fn last_line_rules() {
        assert_eq!(last_line(""), "");
        assert_eq!(last_line("\n"), "");
        assert_eq!(last_line("\r\n"), "");
        assert_eq!(last_line("a"), "a");
        assert_eq!(last_line("a\n"), "a");
        assert_eq!(last_line("a\r\n"), "a");
        assert_eq!(last_line("a\r"), "a");
        assert_eq!(last_line("first\nsecond\n"), "second");
        assert_eq!(last_line("first\nsec"), "sec");
        assert_eq!(last_line("first\n\n"), "", "two endings emit a new empty line");
        assert_eq!(last_line("x\r\n\r\n"), "");
        assert_eq!(last_line("a\rb"), "b");
        assert_eq!(last_line("한글\n끝"), "끝");
    }
}
