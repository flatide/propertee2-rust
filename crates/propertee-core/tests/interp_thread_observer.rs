//! The thread observer (`Engine::set_thread_observer`, Java `Interpreter.ThreadObserver`): what a
//! host that lists a run's threads is told — every `multi` worker as its block announces it and
//! as it ends, and every `PROGRESS` (spec v0.45.0), the main thread's as 0. Java's observer serves
//! its v1 façade; `every_progress_reaches_the_observer` is the scenario of Java's
//! `FacadeTest.progressReachesTheHostListener`, told through this API.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::VirtualClock;
use propertee_core::interp::{Sink, ThreadEnd, ThreadInfo, ThreadObserver};
use propertee_core::value::format;
use propertee_core::{Engine, EngineError, Obj, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Everything the observer is told, in order, and the progress values as it was given them.
#[derive(Default)]
struct Recorder {
    events: Mutex<Vec<String>>,
    kept: Mutex<Vec<(i32, Value)>>,
}

fn json(v: &Value) -> String {
    format::json(v).expect("JSON")
}

fn describe(end: &ThreadEnd) -> String {
    match end {
        ThreadEnd::Done(v) => format!("done {}", json(v)),
        ThreadEnd::Error(text) => format!("error {text}"),
        ThreadEnd::Stopped(v) => format!("stopped {}", json(v)),
        ThreadEnd::Aborted => "aborted".to_string(),
        other => format!("{other:?}"),
    }
}

impl ThreadObserver for Recorder {
    fn created(&self, t: &ThreadInfo) {
        self.events.lock().unwrap().push(format!("created {} in {}: {} {}", t.id, t.parent, t.key, t.function));
    }
    fn ended(&self, id: i32, end: &ThreadEnd) {
        self.events.lock().unwrap().push(format!("ended {id} {}", describe(end)));
    }
    fn progress(&self, id: i32, value: &Value) {
        self.events.lock().unwrap().push(format!("progress {id} {}", json(value)));
        self.kept.lock().unwrap().push((id, value.clone()));
    }
}

impl Recorder {
    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }

    /// The last event of each thread that starts with `what` ("ended", "created"), by id.
    fn last(&self, what: &str) -> BTreeMap<i32, String> {
        let mut by_id = BTreeMap::new();
        for e in self.events() {
            let Some(rest) = e.strip_prefix(what).and_then(|r| r.strip_prefix(' ')) else { continue };
            let (id, tail) = rest.split_once(' ').expect("id");
            by_id.insert(id.trim_end_matches(':').parse::<i32>().expect("id"), tail.to_string());
        }
        by_id
    }
}

fn observed(engine: &mut Engine) -> Arc<Recorder> {
    let recorder = Arc::new(Recorder::default());
    engine.set_thread_observer(Some(recorder.clone()));
    recorder
}

/// Java `FacadeTest.progressReachesTheHostListener`: every `PROGRESS` reaches the observer as the
/// progress of the thread it is the progress of — a worker's own, the main thread's as 0, and from
/// a monitor body the thread's that runs the block. A worker that gives none is told of only as
/// it is announced and as it ends. The value is the runtime's copy: a later change to the
/// script's variable does not reach the one the observer kept.
#[test]
fn every_progress_reaches_the_observer() {
    let mut engine = Engine::new();
    engine.set_clock(Arc::new(VirtualClock::new(1_000_000, 0)));
    let recorder = observed(&mut engine);
    let out = engine
        .run(
            "function work(n) do\n\
             \x20   PROGRESS(n + \" started\")\n\
             \x20   SLEEP(50)\n\
             \x20   state = {\"n\": n, \"done\": true}\n\
             \x20   PROGRESS(state)\n\
             \x20   state.done = false\n\
             \x20   return n\n\
             end\n\
             function quiet() do\n\
             \x20   return 0\n\
             end\n\
             PROGRESS(\"starting\")\n\
             multi r do\n\
             \x20   thread a: work(1)\n\
             \x20   thread b: work(2)\n\
             \x20   thread q: quiet()\n\
             \x20   thread bad: PROGRESS()\n\
             monitor 20\n\
             \x20   if r.a.status == \"done\" and r.b.status == \"done\" then\n\
             \x20       PROGRESS(r.a.value.progress.n + r.b.value.progress.n)\n\
             \x20   end\n\
             end\n\
             PROGRESS(100)\n",
            &Obj::new(),
        )
        .unwrap();
    let error = "Runtime Error at line 17:17: PROGRESS() requires a value argument";
    assert_eq!(out, format!("[THREAD ERROR] {error}\n"));
    assert_eq!(
        recorder.events(),
        [
            "progress 0 \"starting\"",
            "created 1 in 0: a work",
            "created 2 in 0: b work",
            "created 3 in 0: q quiet",
            "created 4 in 0: bad PROGRESS",
            "progress 1 \"1 started\"",
            "progress 2 \"2 started\"",
            "ended 3 done 0",
            &format!("ended 4 error {error}"),
            // the two wake at the same time and take turns, statement by statement
            "progress 1 {\"n\":1,\"done\":true}",
            "progress 2 {\"n\":2,\"done\":true}",
            "ended 1 done 1",
            "ended 2 done 2",
            "progress 0 3",
            "progress 0 100",
        ]
    );
    // the copies the observer kept: `state.done = false` came after PROGRESS(state)
    let kept: Vec<String> = recorder.kept.lock().unwrap().iter().map(|(id, v)| format!("{id} {}", json(v))).collect();
    assert_eq!(kept[3], "1 {\"n\":1,\"done\":true}");
    assert_eq!(kept[4], "2 {\"n\":2,\"done\":true}");
}

/// Every way a worker ends, each once, with its entry's value: done, an error (a built-in as the
/// thread's function too), stopped by another thread (after its `onstop` block, or killed), and
/// stopped while it waited for its turn under `limit`, without having run. A worker's own block
/// and a block its block's monitor runs name it as their parent.
#[test]
fn every_end_and_every_parent() {
    let mut engine = Engine::new();
    engine.set_clock(Arc::new(VirtualClock::new(1_000_000, 0)));
    let recorder = observed(&mut engine);
    let out = engine
        .run(
            "function long() do\n\
             \x20   PROGRESS(\"long\")\n\
             \x20   SLEEP(5000)\n\
             \x20   onstop how do\n\
             \x20       return \"cleaned: \" + how.message\n\
             \x20   end\n\
             end\n\
             function killed() do\n\
             \x20   SLEEP(5000)\n\
             end\n\
             function boss() do\n\
             \x20   SLEEP(100)\n\
             \x20   STOP_THREAD(\"waiting\")\n\
             \x20   STOP_THREAD(\"a\")\n\
             \x20   KILL_THREAD(\"k\")\n\
             end\n\
             function inner() do\n\
             \x20   multi own do\n\
             \x20       thread x: PROGRESS(\"x\")\n\
             \x20   monitor 10\n\
             \x20       multi deeper do\n\
             \x20           thread y: PROGRESS(\"y\")\n\
             \x20       end\n\
             \x20   end\n\
             \x20   return \"inner\"\n\
             end\n\
             multi r limit 3 do\n\
             \x20   thread a: long()\n\
             \x20   thread k: killed()\n\
             \x20   thread b: boss()\n\
             \x20   thread waiting: long()\n\
             \x20   thread f: FAIL(\"boom\")\n\
             \x20   thread n: inner()\n\
             end\n\
             loop key, entry in r do\n\
             \x20   PRINT(key, entry.status, JSON_FORMAT(entry.value))\n\
             end\n",
            &Obj::new(),
        )
        .unwrap();
    let fail = "Runtime Error at line 32:15: boom";
    assert_eq!(
        out,
        format!(
            "[THREAD ERROR] {fail}\n\
             a stopped \"cleaned: Stopped by thread 'b'\"\n\
             k stopped \"Stopped by thread 'b'\"\n\
             b done {{}}\n\
             waiting stopped \"Stopped by thread 'b'\"\n\
             f error \"{fail}\"\n\
             n done \"inner\"\n"
        )
    );
    let created: Vec<String> = recorder.last("created").into_values().collect();
    assert_eq!(
        created,
        ["in 0: a long", "in 0: k killed", "in 0: b boss", "in 0: waiting long", "in 0: f FAIL", "in 0: n inner", "in 6: x PROGRESS", "in 6: y PROGRESS"]
    );
    let ended: Vec<(i32, String)> = recorder.last("ended").into_iter().collect();
    assert_eq!(
        ended,
        [
            (1, "stopped \"cleaned: Stopped by thread 'b'\"".to_string()),
            (2, "stopped \"Stopped by thread 'b'\"".to_string()),
            (3, "done {}".to_string()),
            (4, "stopped \"Stopped by thread 'b'\"".to_string()),
            (5, format!("error {fail}")),
            (6, "done \"inner\"".to_string()),
            (7, "done {}".to_string()),
            (8, "done {}".to_string()),
        ]
    );
    // each worker ends once; `waiting` never ran, so it gave no progress
    let events = recorder.events();
    assert_eq!(events.iter().filter(|e| e.starts_with("ended ")).count(), 8);
    let progress: Vec<&String> = events.iter().filter(|e| e.starts_with("progress ")).collect();
    assert_eq!(progress, ["progress 1 \"long\"", "progress 7 \"x\"", "progress 8 \"y\""]);
}

/// A run aborted while its workers run ends each of them as aborted — the one that waited for its
/// turn too, which the dying one admits and which ends before its body runs — and none has an
/// entry.
#[test]
fn an_aborted_run_ends_its_workers_as_aborted() {
    let mut engine = Engine::new();
    let recorder = observed(&mut engine);
    let quiet = || -> Sink { Box::new(|_: &str| {}) };
    let exec = engine
        .start(
            "function w() do\n    PROGRESS(\"sleeping\")\n    SLEEP(60000)\nend\nmulti r limit 1 do\n    thread a: w()\n    thread b: w()\nend\n",
            &Obj::new(),
            quiet(),
            quiet(),
        )
        .unwrap();
    let abort = exec.abort_handle();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        abort.abort();
    });
    let t0 = Instant::now();
    assert!(matches!(exec.block_on(), Err(EngineError::Aborted)));
    stopper.join().unwrap();
    assert!(t0.elapsed() < Duration::from_secs(10));
    assert_eq!(
        recorder.events(),
        ["created 1 in 0: a w", "created 2 in 0: b w", "progress 1 \"sleeping\"", "ended 1 aborted", "ended 2 aborted"]
    );
}

/// A session numbers its workers across its snippets, and each snippet's `PROGRESS` outside a
/// block is the main thread's.
#[test]
fn a_session_numbers_its_workers_across_its_snippets() {
    let mut engine = Engine::new();
    let recorder = observed(&mut engine);
    let mut session = engine.session(&Obj::new(), Box::new(|_: &str| {}), Box::new(|_: &str| {}));
    for _ in 0..2 {
        session.eval("PROGRESS(\"snippet\")\nmulti r do\n    thread a: PROGRESS(1)\nend\n").unwrap();
    }
    assert_eq!(
        recorder.events(),
        [
            "progress 0 \"snippet\"",
            "created 1 in 0: a PROGRESS",
            "progress 1 1",
            "ended 1 done {}",
            "progress 0 \"snippet\"",
            "created 2 in 0: a PROGRESS",
            "progress 2 1",
            "ended 2 done {}",
        ]
    );
}

/// Without an observer nothing changes, and a host that implements only what it needs gets the
/// rest done by the defaults.
#[test]
fn an_observer_implements_what_it_needs() {
    struct OnlyProgress(Mutex<Vec<i32>>);
    impl ThreadObserver for OnlyProgress {
        fn progress(&self, id: i32, _: &Value) {
            self.0.lock().unwrap().push(id);
        }
    }
    let source = "multi r do\n    thread a: PROGRESS(1)\n    thread b: PROGRESS(2)\nend\nPROGRESS(3)\nPRINT(r.a.status, r.b.status)\n";
    assert_eq!(Engine::new().run(source, &Obj::new()).unwrap(), "done done\n");
    let only = Arc::new(OnlyProgress(Mutex::new(Vec::new())));
    let mut engine = Engine::new();
    engine.set_thread_observer(Some(only.clone()));
    assert_eq!(engine.run(source, &Obj::new()).unwrap(), "done done\n");
    assert_eq!(*only.0.lock().unwrap(), [1, 2, 0]);
}

/// The value `progress` gets is the observer's own: reading a `FILE_LINES` array in it — as a host
/// does to show it — reads the file into that copy only, so the monitor still meets the array the
/// script gave, unread. Here the file is rewritten after `PROGRESS`, and the monitor's read fails
/// as the jar's does, with the observer or without it.
#[test]
fn an_observer_reading_a_file_lines_progress_changes_nothing_the_script_sees() {
    struct Shows(Mutex<Vec<String>>);
    impl ThreadObserver for Shows {
        fn progress(&self, _: i32, value: &Value) {
            self.0.lock().unwrap().push(format::display(value).unwrap_or_else(|e| e.message));
        }
    }
    let dir = std::env::temp_dir().join(format!("propertee-observer-lines-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("w.txt").to_string_lossy().into_owned();
    let source = format!(
        "WRITE_FILE(\"{path}\", \"one\\ntwo\")\n\
         function w() do\n\
         \x20   lines = FILE_LINES(\"{path}\")\n\
         \x20   PROGRESS(lines)\n\
         \x20   WRITE_FILE(\"{path}\", \"rewritten\")\n\
         \x20   return \"w\"\n\
         end\n\
         multi r do\n\
         \x20   thread w: w()\n\
         monitor 10\n\
         \x20   if r.w.status == \"done\" then\n\
         \x20       PRINT(\"monitor:\", r.w.value.progress)\n\
         \x20   end\n\
         end\n\
         PRINT(r.w.value)\n"
    );
    let expected = format!(
        "[MONITOR ERROR] Runtime Error at line 12:9: FILE_LINES() cannot read '{path}': it was rewritten after \
         FILE_LINES() was called — call FILE_LINES() again\nw\n"
    );
    assert_eq!(Engine::new().run(&source, &Obj::new()).unwrap(), expected);
    let shows = Arc::new(Shows(Mutex::new(Vec::new())));
    let mut engine = Engine::new();
    engine.set_thread_observer(Some(shows.clone()));
    assert_eq!(engine.run(&source, &Obj::new()).unwrap(), expected);
    assert_eq!(*shows.0.lock().unwrap(), ["[ 'one', 'two' ]"]);

    // a worker's value is the observer's copy too: the script's entry stays the unread array
    struct ShowsEnds(Mutex<Vec<String>>);
    impl ThreadObserver for ShowsEnds {
        fn ended(&self, _: i32, end: &ThreadEnd) {
            if let ThreadEnd::Done(v) = end {
                self.0.lock().unwrap().push(format::display(v).unwrap_or_else(|e| e.message));
            }
        }
    }
    let returned = format!(
        "WRITE_FILE(\"{path}\", \"one\\ntwo\")\n\
         function w() do\n\
         \x20   return FILE_LINES(\"{path}\")\n\
         end\n\
         multi r do\n\
         \x20   thread w: w()\n\
         end\n\
         WRITE_FILE(\"{path}\", \"rewritten\")\n\
         PRINT(r.w.value)\n"
    );
    let refused = format!(
        "Runtime Error at line 9:1: FILE_LINES() cannot read '{path}': it was rewritten after FILE_LINES() was called \
         — call FILE_LINES() again"
    );
    // the buffered run writes the runtime error as its last line
    let refused = format!("Runtime error: {refused}\n");
    assert_eq!(Engine::new().run(&returned, &Obj::new()).unwrap(), refused);
    let ends = Arc::new(ShowsEnds(Mutex::new(Vec::new())));
    let mut engine = Engine::new();
    engine.set_thread_observer(Some(ends.clone()));
    assert_eq!(engine.run(&returned, &Obj::new()).unwrap(), refused);
    assert_eq!(*ends.0.lock().unwrap(), ["[ 'one', 'two' ]"]);
    let _ = std::fs::remove_dir_all(&dir);
}
