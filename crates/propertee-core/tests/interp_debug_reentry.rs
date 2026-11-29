//! `Session::set_debug_handler` while a break is in progress (Java `Session.setDebugHandler` just
//! stores a field, so it works from anywhere): from inside `DebugHandler::on_break` (detach, or
//! replace) and from a host thread while a synchronous handler waits for that thread's command.
//! The jar, 3 of 3 runs each (`.scratch/c2/HandlerReentry.java`, `CrossThread.java`): detaching
//! inside the break prints 1 2 3 with one break and a later snippet's `debug` is a no-op; a
//! replacement handler takes the later breaks (first 1, second 2); the host thread's detach
//! returns at once and the run prints 1 2 3. Before the fix each of these hung for good.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::Step;
use propertee_core::interp::{DebugCommand, DebugFrame, SessionEval, Sink};
use propertee_core::value::{format, Obj, Value};
use propertee_core::{Engine, EngineError, Session};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Lines = Arc<Mutex<Vec<String>>>;

fn sink(lines: &Lines) -> Sink {
    let l = Arc::clone(lines);
    Box::new(move |s: &str| l.lock().unwrap().push(s.to_string()))
}

fn shared_session(out: &Lines) -> Arc<Mutex<Session>> {
    Arc::new(Mutex::new(Engine::new().session(&Obj::new(), sink(out), Box::new(|_: &str| {}))))
}

fn echo(r: Result<Option<Value>, EngineError>) -> String {
    match r {
        Ok(Some(v)) => format::display(&v).unwrap(),
        Ok(None) => "none".to_string(),
        Err(e) => format!("error {e:?}"),
    }
}

/// Poll the snippet to the end on its own thread; a hang fails the test instead of blocking it.
fn drive(mut eval: SessionEval) -> String {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        while eval.poll() != Step::Done {
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = tx.send(echo(eval.finish()));
    });
    rx.recv_timeout(Duration::from_secs(10)).expect("the snippet hung")
}

fn start(session: &Arc<Mutex<Session>>, source: &str) -> SessionEval {
    session.lock().unwrap().start_eval(source, false).unwrap()
}

fn take(out: &Lines) -> Vec<String> {
    std::mem::take(&mut *out.lock().unwrap())
}

#[test]
fn the_handler_can_detach_itself_inside_a_break() {
    let out: Lines = Arc::default();
    let session = shared_session(&out);
    let breaks = Arc::new(AtomicUsize::new(0));
    let (s, b) = (Arc::clone(&session), Arc::clone(&breaks));
    session.lock().unwrap().set_debug_handler(Some(Box::new(move |_: &mut dyn DebugFrame| {
        b.fetch_add(1, Ordering::SeqCst);
        s.lock().unwrap().set_debug_handler(None);
        DebugCommand::Continue
    })));
    let r = drive(start(&session, "PRINT(1)\ndebug\nPRINT(2)\ndebug\nPRINT(3)\n"));
    assert_eq!((take(&out), breaks.load(Ordering::SeqCst), r.as_str()), (vec!["1".into(), "2".into(), "3".into()], 1, "{}"));
    // detached for later snippets too: `debug` is a no-op
    let r = drive(start(&session, "PRINT(4)\ndebug\nPRINT(5)\n"));
    assert_eq!((take(&out), breaks.load(Ordering::SeqCst), r.as_str()), (vec!["4".into(), "5".into()], 1, "{}"));
}

#[test]
fn the_handler_can_replace_itself_inside_a_break() {
    let out: Lines = Arc::default();
    let session = shared_session(&out);
    let (first, second) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (s, f1, f2) = (Arc::clone(&session), Arc::clone(&first), Arc::clone(&second));
    session.lock().unwrap().set_debug_handler(Some(Box::new(move |_: &mut dyn DebugFrame| {
        f1.fetch_add(1, Ordering::SeqCst);
        let f2 = Arc::clone(&f2);
        s.lock().unwrap().set_debug_handler(Some(Box::new(move |_: &mut dyn DebugFrame| {
            f2.fetch_add(1, Ordering::SeqCst);
            DebugCommand::Continue
        })));
        DebugCommand::Continue
    })));
    drive(start(&session, "PRINT(6)\ndebug\nPRINT(7)\ndebug\nPRINT(8)\ndebug\n"));
    assert_eq!(take(&out), ["6", "7", "8"]);
    assert_eq!((first.load(Ordering::SeqCst), second.load(Ordering::SeqCst)), (1, 2));
}

#[test]
fn a_host_thread_can_detach_while_the_handler_waits_for_it() {
    let out: Lines = Arc::default();
    let session = shared_session(&out);
    let (paused_tx, paused_rx) = mpsc::channel::<()>();
    let (command_tx, command_rx) = mpsc::channel::<DebugCommand>();
    let command_rx = Mutex::new(command_rx);
    session.lock().unwrap().set_debug_handler(Some(Box::new(move |_: &mut dyn DebugFrame| {
        let _ = paused_tx.send(());
        command_rx.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap_or(DebugCommand::Quit)
    })));
    let eval = start(&session, "PRINT(1)\ndebug\nPRINT(2)\ndebug\nPRINT(3)\n");
    let (done_tx, done_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done_tx.send(drive(eval));
    });
    paused_rx.recv_timeout(Duration::from_secs(10)).expect("the run reached the break");
    // the host detaches while the handler waits for its command: it must return at once
    let (detached_tx, detached_rx) = mpsc::channel();
    let s = Arc::clone(&session);
    std::thread::spawn(move || {
        s.lock().unwrap().set_debug_handler(None);
        let _ = detached_tx.send(());
    });
    detached_rx.recv_timeout(Duration::from_secs(10)).expect("set_debug_handler waited for the break");
    command_tx.send(DebugCommand::Continue).unwrap();
    assert_eq!(done_rx.recv_timeout(Duration::from_secs(10)).expect("the run finished"), "{}");
    assert_eq!(take(&out), ["1", "2", "3"], "the second `debug` ran detached");
    assert!(paused_rx.try_recv().is_err(), "only one break");
}
