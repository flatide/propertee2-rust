//! A run that ends before its fibers finish — `Execution::finish` before `Step::Done`, a dropped
//! `Execution` or `SessionEval` — ends as aborted, and like every other abort it kills the `SHELL`
//! tasks it is still waiting for (`AbortHandle::on_abort`; `SimpleTaskRunner` kills a task's
//! `/bin/sh` and, since spec v0.39.0's jar, what it started — here the `sleep` — so the shell
//! below never writes `done`). The jar has no such API (`Coop.run` blocks until every fiber
//! finishes). Only the run's own abort fires: a session's latch stays untouched and the session
//! stays usable.
#![cfg(all(unix, feature = "shell"))]

use propertee_core::coop::{AbortHandle, Step};
use propertee_core::interp::Sink;
use propertee_core::task::SimpleTaskRunner;
use propertee_core::value::Obj;
use propertee_core::{Engine, EngineError};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn quiet() -> Sink {
    Box::new(|_: &str| {})
}

fn engine() -> Engine {
    let mut e = Engine::new();
    e.set_task_runner(Arc::new(SimpleTaskRunner::new()));
    e
}

/// A fresh directory for one test's markers.
fn marker_dir(tag: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("propertee-drop-shell-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The SHELL writes `started` at once and `done` one second later, unless it is killed first.
fn script(dir: &Path) -> String {
    let d = dir.display();
    format!("PRINT(\"before\")\nr = SHELL(\"echo s > '{d}/started'; sleep 1; echo x > '{d}/done'\")\nPRINT(\"after\")\n")
}

/// Poll until the SHELL process has started (the run waits for it meanwhile).
fn poll_until_started(dir: &Path, mut poll: impl FnMut() -> Step) {
    let t0 = Instant::now();
    while !dir.join("started").exists() {
        assert_ne!(poll(), Step::Done, "the run must still be waiting for its SHELL");
        assert!(t0.elapsed() < Duration::from_secs(20), "the SHELL never started");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Long after an unkilled process would have written `done`: it was killed.
fn assert_killed(dir: &Path, how: &str) {
    std::thread::sleep(Duration::from_millis(2_000));
    assert!(!dir.join("done").exists(), "{how}: the SHELL process ran to completion");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn finish_before_done_kills_the_shell() {
    let dir = marker_dir("finish");
    let mut exec = engine().start(&script(&dir), &Obj::new(), quiet(), quiet()).unwrap();
    let handle: AbortHandle = exec.abort_handle();
    poll_until_started(&dir, || exec.poll());
    assert!(matches!(exec.finish(), Err(EngineError::Aborted)));
    assert!(handle.is_aborted(), "the run's own abort fired");
    assert_killed(&dir, "finish() before Done");
}

#[test]
fn dropping_an_execution_kills_the_shell() {
    let dir = marker_dir("execution");
    let mut exec = engine().start(&script(&dir), &Obj::new(), quiet(), quiet()).unwrap();
    poll_until_started(&dir, || exec.poll());
    drop(exec);
    assert_killed(&dir, "drop(Execution)");
}

#[test]
fn dropping_a_snippet_kills_the_shell_and_keeps_the_session() {
    let dir = marker_dir("snippet");
    let mut session = engine().session(&Obj::new(), quiet(), quiet());
    session.eval("x = 41").unwrap();
    let mut eval = session.start_eval(&script(&dir), false).unwrap();
    let handle = eval.abort_handle();
    poll_until_started(&dir, || eval.poll());
    drop(eval);
    assert!(handle.is_aborted(), "the snippet's own abort fired");
    assert!(!session.abort_handle().is_aborted(), "the session latch is untouched");
    // the session is usable: its state is kept and the next snippet runs
    let next = session.eval("x + 1").unwrap().map(|v| propertee_core::value::format::display(&v).unwrap());
    assert_eq!(next.as_deref(), Some("42"));
    assert_killed(&dir, "drop(SessionEval)");
}

/// A run that finished is not aborted by being dropped.
#[test]
fn a_finished_run_is_not_aborted() {
    let mut exec = engine().start("x = 1\n", &Obj::new(), quiet(), quiet()).unwrap();
    let handle = exec.abort_handle();
    while exec.poll() != Step::Done {}
    assert!(exec.finish().is_ok());
    assert!(!handle.is_aborted());
}
