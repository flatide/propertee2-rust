//! Spec v0.39.0 — `STOP_THREAD`, `KILL_THREAD` and `on stop` (Java `interp/StopThreadTest`, and
//! `interpreter/FacadeTest.aHostStopsOrKillsOneWorker` and `aStopOfTheRunRunsNoOnStopBlock`): the
//! corners the conformance fixtures (181–188) cannot observe — real processes, host calls,
//! modules, the load-time checks beyond the two fixtures, a stop of the whole run, a host's stop
//! of one worker, and a stop the debugger holds (R-API-1).
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::interp::Sink;
use propertee_core::module::{ModuleRequest, ModuleResolver, ModuleSource, ResolveError};
use propertee_core::{Engine, EngineError, Obj, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn run(engine: &Engine, source: &str) -> String {
    engine.run(source, &Obj::new()).expect("the run completes")
}

/// A stopped thread's SHELL command is killed with what it started, and the thread goes on to
/// its `on stop` block at once. `sh -c "sleep 30 & ...; wait"` runs the sleep as the shell's
/// child: killing the shell alone left it running.
#[cfg(all(unix, feature = "shell"))]
#[test]
fn a_stopped_threads_shell_command_is_killed_with_what_it_started() {
    use propertee_core::task::{SimpleTaskRunner, TaskRunner};
    let dir = std::env::temp_dir().join(format!("propertee-stop-shell-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pid_file = dir.join("child.pid");
    let runner = Arc::new(SimpleTaskRunner::new());
    let mut engine = Engine::new();
    engine.set_task_runner(runner.clone());
    let source = format!(
        "function job() do\n\
         \x20   r = SHELL(\"sleep 30 & echo $! > '{}'; wait\")\n\
         \x20   PRINT(\"never\")\n\
         \x20   on stop do\n\
         \x20       PRINT(\"job stopped\")\n\
         \x20   end\n\
         end\n\
         function boss() do\n\
         \x20   SLEEP(500)\n\
         \x20   STOP_THREAD(\"job\")\n\
         end\n\
         t0 = MILTIME()\n\
         multi r do\n\
         \x20   thread job: job()\n\
         \x20   thread boss: boss()\n\
         end\n\
         PRINT(r.job.status, MILTIME() - t0 < 10000)\n",
        pid_file.display()
    );
    let t0 = Instant::now();
    assert_eq!(run(&engine, &source), "job stopped\nstopped true\n");
    assert!(t0.elapsed() < Duration::from_secs(15), "the stop did not wait for the command");
    let child = std::fs::read_to_string(&pid_file).unwrap().trim().to_string();
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(&child) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!alive(&child), "the command's child must not outlive the stop");
    runner.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Whether process `pid` still exists (`kill -0`).
#[cfg(all(unix, feature = "shell"))]
fn alive(pid: &str) -> bool {
    std::process::Command::new("/bin/sh")
        .args(["-c", "kill -0 \"$1\" 2>/dev/null", "sh", pid])
        .status()
        .is_ok_and(|s| s.success())
}

/// A host function is let finish: the thread ends when it returns, and what it returned is dropped.
#[test]
fn a_stop_reaches_a_thread_in_a_host_function_when_the_call_returns() {
    let mut engine = Engine::new();
    engine
        .register_external("SLOW", |_| {
            std::thread::sleep(Duration::from_millis(600));
            Ok(Value::from("slow value"))
        })
        .unwrap();
    let out = run(
        &engine,
        "function job() do\n\
         \x20   v = SLOW()\n\
         \x20   PRINT(\"never\")\n\
         \x20   on stop do\n\
         \x20       PRINT(\"stopped after\", MILTIME() - ::t0 >= 500)\n\
         \x20   end\n\
         end\n\
         function boss() do\n\
         \x20   SLEEP(100)\n\
         \x20   STOP_THREAD(\"job\")\n\
         end\n\
         t0 = MILTIME()\n\
         multi r do\n\
         \x20   thread job: job()\n\
         \x20   thread boss: boss()\n\
         end\n\
         PRINT(r.job.status, r.job.value)\n",
    );
    assert_eq!(out, "stopped after true\nstopped {}\n");
}

/// An imported function as a thread's function has its `on stop` block too.
#[test]
fn an_imported_functions_on_stop_runs() {
    let resolver: Arc<dyn ModuleResolver> = Arc::new(|req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        Ok((req.display_name() == "jobs").then(|| ModuleSource {
            module_id: req.module_id.clone(),
            version: req.version,
            source_id: "module:jobs".to_string(),
            source: "function wait(name) do\n    SLEEP(5000)\n    on stop do\n        return name + \" stopped\"\n    end\nend\n"
                .to_string(),
        }))
    });
    let mut engine = Engine::new();
    engine.set_module_resolver(Some(resolver));
    let out = run(
        &engine,
        "import jobs as jobs\n\
         function boss() do\n\
         \x20   SLEEP(100)\n\
         \x20   STOP_THREAD(\"a\")\n\
         end\n\
         multi r do\n\
         \x20   thread a: jobs::wait(\"a\")\n\
         \x20   thread b: boss()\n\
         end\n\
         PRINT(r.a.status, r.a.value)\n",
    );
    assert_eq!(out, "stopped a stopped\n");
}

/// `on stop` stands only at the end of a function body; `on` takes `error` or `stop`.
#[test]
fn on_stop_is_refused_anywhere_but_the_end_of_a_function() {
    let refused = [
        ("on stop do\nend\nPRINT(1)\n", "'on stop' must come at the end of a function"),
        ("function f() do\n    if true then\n        on stop do\n        end\n    end\nend\n", "'on stop' must come at the end of a function"),
        (
            "function f() do\n    multi r do\n    monitor 10\n        on stop do\n        end\n    end\nend\n",
            "'on stop' must come at the end of a function",
        ),
        ("function f() do\n    PRINT(1)\n    on finish do\n    end\nend\n", "Expected 'error' or 'stop' after 'on'"),
        ("function f() do\n    on error do\n    end\nend\n", "'on error' must come right after the imports"),
    ];
    for (source, message) in refused {
        let out = run(&Engine::new(), source);
        assert!(out.contains(message), "expected '{message}' for:\n{source}got: {out}");
        assert!(!out.contains("\n1\n") && !out.starts_with("1\n"), "a refused script runs nothing");
    }
    // the end of a function body, `on error` at the top beside it
    let accepted = "on error do\n    PRINT(\"handler\")\nend\nfunction f() do\n    PRINT(\"ran\")\n    on stop do\n    end\nend\nf()\n";
    assert_eq!(run(&Engine::new(), accepted), "ran\n");
}

/// A stop of the whole run ends every thread at once and runs no `on stop` block (Java
/// `FacadeTest.aStopOfTheRunRunsNoOnStopBlock`).
#[test]
fn a_stop_of_the_run_runs_no_on_stop_block() {
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = |l: &Arc<Mutex<Vec<String>>>| -> Sink {
        let l = Arc::clone(l);
        Box::new(move |s: &str| l.lock().unwrap().push(s.to_string()))
    };
    let source = "function w() do\n    SLEEP(60000)\n    on stop do\n        PRINT(\"never\")\n    end\nend\nmulti r do\n    thread a: w()\nend\n";
    let exec = Engine::new().start(source, &Obj::new(), sink(&lines), sink(&lines)).unwrap();
    let abort = exec.abort_handle();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        abort.abort();
    });
    let t0 = Instant::now();
    assert!(matches!(exec.block_on(), Err(EngineError::Aborted)));
    stopper.join().unwrap();
    assert!(t0.elapsed() < Duration::from_secs(10), "the abort did not wait for the sleep");
    assert!(lines.lock().unwrap().is_empty(), "{:?}", lines.lock().unwrap());
}

/// Rust-only: a host function completed by the host (an async external) is let finish as a
/// blocking one is; the thread ends when it completes.
#[test]
fn a_stop_reaches_a_thread_in_an_async_host_function_when_it_completes() {
    let mut engine = Engine::new();
    engine
        .register_external_async("LATER", |_| {
            std::thread::sleep(Duration::from_millis(300));
            Ok(Value::Int(1))
        })
        .unwrap();
    let out = run(
        &engine,
        "function job() do\n\
         \x20   v = LATER()\n\
         \x20   PRINT(\"never\")\n\
         \x20   on stop do\n\
         \x20       return \"stopped in LATER\"\n\
         \x20   end\n\
         end\n\
         function boss() do\n\
         \x20   SLEEP(50)\n\
         \x20   STOP_THREAD(\"job\")\n\
         end\n\
         multi r do\n\
         \x20   thread job: job()\n\
         \x20   thread boss: boss()\n\
         end\n\
         PRINT(r.job.status, r.job.value)\n",
    );
    assert_eq!(out, "stopped stopped in LATER\n");
}

/// Java `FacadeTest.aHostStopsOrKillsOneWorker`: a host stops one worker from outside the run
/// (TeeBox's thread table does): STOP runs its `on stop` block, KILL does not, and one waiting for
/// its turn never starts. The main thread, an ended worker, an unknown id and a run that is over
/// are refused. The workers are numbered in spawn order: q 1, a 2, b 3, c 4.
#[test]
fn a_host_stops_or_kills_one_worker() {
    use propertee_core::StopKind;
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = |l: &Arc<Mutex<Vec<String>>>| -> Sink {
        let l = Arc::clone(l);
        Box::new(move |s: &str| l.lock().unwrap().push(s.to_string()))
    };
    let source = "function w(name) do\n    SLEEP(5000)\n    PRINT(\"never: \" + name)\n    on stop do\n        PRINT(name, \"cleans up\")\n        return name + \" stopped\"\n    end\nend\nfunction quick() do\n    return \"quick\"\nend\nmulti r limit 2 do\n    thread q: quick()\n    thread a: w(\"a\")\n    thread b: w(\"b\")\n    thread c: w(\"c\")\nend\nloop k, e in r do\n    PRINT(k, e.status, e.value)\nend\n";
    let exec = Engine::new().start(source, &Obj::new(), sink(&lines), sink(&lines)).unwrap();
    let stopper = exec.thread_stop_handle();
    let host = {
        let stopper = stopper.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            // q ended at once; a and b sleep; c waits for its turn
            [
                stopper.stop_thread(1, StopKind::Stop),
                stopper.stop_thread(0, StopKind::Stop),
                stopper.stop_thread(99, StopKind::Stop),
                stopper.stop_thread(4, StopKind::Stop),
                stopper.stop_thread(2, StopKind::Stop),
                stopper.stop_thread(3, StopKind::Kill),
            ]
        })
    };
    let t0 = Instant::now();
    exec.block_on().expect("the run completes");
    assert!(t0.elapsed() < Duration::from_secs(4), "the stops ended the sleeps");
    assert_eq!(host.join().unwrap(), [false, false, false, true, true, true]);
    assert_eq!(
        *lines.lock().unwrap(),
        ["a cleans up", "q done quick", "a stopped a stopped", "b stopped {}", "c stopped {}"]
    );
    assert!(!stopper.stop_thread(2, StopKind::Stop), "the run is over");
}

/// A stop of this thread that code evaluated at a break runs into is held until the handler
/// returns (`DebugFrame::unwinding`), and the handler's quit wins over it: the run ends as quit,
/// without the `on stop` block. Answered with a continue, the stop goes on.
#[test]
fn a_quit_wins_over_a_stop_the_debugger_held() {
    use propertee_core::interp::{DebugCommand, DebugFrame};
    let source = "function w() do\n    debug\n    PRINT(\"never\")\n    on stop do\n        PRINT(\"on stop\")\n    end\nend\nmulti r do\n    thread w: w()\nend\nPRINT(r.w.status)\n";
    for (answer, expected) in [(DebugCommand::Quit, None), (DebugCommand::Continue, Some(vec!["on stop", "stopped"]))] {
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let l = Arc::clone(&lines);
        let mut session = Engine::new().session(
            &Obj::new(),
            Box::new(move |s: &str| l.lock().unwrap().push(s.to_string())),
            Box::new(|_: &str| {}),
        );
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        session.set_debug_handler(Some(Box::new(move |frame: &mut dyn DebugFrame| {
            let mut log = log.lock().unwrap();
            log.push(format!("{:?}", frame.eval("STOP_THREAD(\"w\")").map(|v| v.is_some())));
            log.push(format!("unwinding {}", frame.unwinding()));
            log.push(format!("{:?}", frame.eval("SLEEP(1)").map_err(|e| format!("{e:?}").contains("Thread stopped"))));
            log.push(format!("unwinding {}", frame.unwinding()));
            log.push(format!("{}", frame.eval("1").is_err()));
            answer
        })));
        let r = session.eval(source);
        assert_eq!(
            *seen.lock().unwrap(),
            ["Ok(true)", "unwinding false", "Err(true)", "unwinding true", "true"],
            "{answer:?}"
        );
        match expected {
            None => assert!(matches!(r, Err(EngineError::DebugQuit)), "{r:?}"),
            Some(out) => {
                assert!(r.is_ok(), "{r:?}");
                assert_eq!(*lines.lock().unwrap(), out);
            }
        }
    }
}

/// A run aborted while the debugger holds a stop of this thread ends as aborted: the abort wins,
/// and the `on stop` block does not start (Java raises an abort before a thread's stop).
#[test]
fn an_abort_wins_over_a_stop_the_debugger_held() {
    use propertee_core::interp::{DebugCommand, DebugFrame};
    let source = "function w() do\n    debug\n    on stop do\n        PRINT(\"on stop\")\n    end\nend\nmulti r do\n    thread w: w()\nend\n";
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let l = Arc::clone(&lines);
    let mut session = Engine::new().session(&Obj::new(), Box::new(move |s: &str| l.lock().unwrap().push(s.to_string())), Box::new(|_: &str| {}));
    let abort = session.abort_handle();
    session.set_debug_handler(Some(Box::new(move |frame: &mut dyn DebugFrame| {
        let _ = frame.eval("STOP_THREAD(\"w\")");
        let _ = frame.eval("SLEEP(1)");
        assert!(frame.unwinding());
        abort.abort();
        DebugCommand::Continue
    })));
    let r = session.eval(source);
    assert!(matches!(r, Err(EngineError::Aborted)), "{r:?}");
    assert!(lines.lock().unwrap().is_empty(), "{:?}", lines.lock().unwrap());
}
