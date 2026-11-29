//! A worker's blocking builtin resumes where the jar's does. Java runs `Coop.blocking` work at
//! once on the releasing fiber's own virtual thread while the next holder still has to be
//! scheduled, so fast work (ENV, FILE_EXISTS) is done before the sibling's first statement
//! boundary: the jar prints these scripts in one order, 5 of 5 runs each (20 of 20 in W4a). The
//! helper thread natively gets the same head start (`coop` docs); slow work lets the siblings run.
//! The order of fast work is still a race in principle: it holds only when the helper thread gets
//! a CPU within the 200 µs head start, which CPU oversubscription (more runnable threads than
//! cores, e.g. CPU-bound processes beside the test) can deny, for a whole batch of runs at a time.
//! So the fast cases tolerate a few misses, and a batch with too many is run again, at most twice.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::value::Obj;
use propertee_core::Engine;

const RUNS: usize = 20;

/// The fewest runs (of [`RUNS`]) that must print the jar's order. Without the head start a
/// release build printed it 0-3 times; with it about 98% of runs do, also under load (`HEAD_START`
/// in `coop` has the measured rates and their conditions).
const MIN_MATCHES: usize = 12;

/// Batches of [`RUNS`] per case: a batch below [`MIN_MATCHES`] is run again after a second, so a
/// burst of CPU starvation fails the test only if it lasts through all of them.
const BATCHES: usize = 3;

fn b(n: usize) -> String {
    (1..=n).map(|i| format!("    PRINT(\"b{i}\")\n")).collect()
}

fn race(a_body: &str, b_body: &str) -> String {
    format!("function a() do\n{a_body}end\nfunction b() do\n{b_body}end\nmulti r do\n    thread : a()\n    thread : b()\nend\n")
}

/// (script, the jar's output) for the four W4a CONC-5 shapes.
fn cases() -> Vec<(&'static str, String, &'static str)> {
    vec![
        (
            "envrace",
            race("    x = ENV(\"HOME\")\n    PRINT(\"a after env\")\n", &b(6)),
            "b1\nb2\na after env\nb3\nb4\nb5\nb6\n",
        ),
        (
            "envrace2",
            race(
                "    x = ENV(\"HOME\")\n    PRINT(\"a after env 1\")\n    y = ENV(\"HOME\")\n    PRINT(\"a after env 2\")\n",
                &b(10),
            ),
            "b1\nb2\na after env 1\nb3\nb4\nb5\na after env 2\nb6\nb7\nb8\nb9\nb10\n",
        ),
        (
            "v1",
            race(
                "    x = ENV(\"HOME\")\n    PRINT(\"a\")\n",
                "    PRINT(\"b1\")\n    y = 1\n    PRINT(\"b2\")\n    y = 2\n    PRINT(\"b3\")\n    y = 3\n    PRINT(\"b4\")\n    y = 4\n    PRINT(\"b5\")\n",
            ),
            "b1\na\nb2\nb3\nb4\nb5\n",
        ),
        (
            "v3",
            race("    x = FILE_EXISTS(\"/tmp\")\n    PRINT(\"a after env\")\n", &b(6)),
            "b1\nb2\na after env\nb3\nb4\nb5\nb6\n",
        ),
    ]
}

#[test]
fn fast_blocking_work_resumes_where_the_jar_resumes_it() {
    let engine = Engine::new();
    let mut report = Vec::new();
    for (name, src, jar) in cases() {
        let mut batches: Vec<usize> = Vec::new();
        while batches.len() < BATCHES && batches.last().is_none_or(|&m| m < MIN_MATCHES) {
            if !batches.is_empty() {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            batches.push((0..RUNS).filter(|_| engine.run(&src, &Obj::new()).unwrap() == jar).count());
        }
        report.push((name, batches));
    }
    eprintln!("runs printing the jar's order (of {RUNS} per batch): {report:?}");
    for (name, batches) in report {
        assert!(batches.iter().any(|&m| m >= MIN_MATCHES), "{name}: the jar's order in only {batches:?} of {RUNS} runs per batch");
    }
}

/// Work that outlasts the head start releases the baton BLOCKED: the sibling runs meanwhile (the
/// jar's order for slow work too).
#[test]
fn slow_blocking_work_lets_the_sibling_run() {
    let mut engine = Engine::new();
    engine
        .register_external("SLOW", |_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            Ok(propertee_core::value::Value::Int(1))
        })
        .unwrap();
    let src = race("    x = SLOW()\n    PRINT(\"a\")\n", &b(6));
    for _ in 0..3 {
        assert_eq!(engine.run(&src, &Obj::new()).unwrap(), "b1\nb2\nb3\nb4\nb5\nb6\na\n");
    }
}

/// A fiber alone gets its blocking result as before (no sibling: nothing to wait for), also many
/// times in a row on the warm helpers.
#[test]
fn a_lone_fiber_runs_its_blocking_calls_in_order() {
    let src = "n = 0\nloop i in [1..200] do\n    if FILE_EXISTS(\"/tmp\") then\n        n = n + 1\n    end\nend\nPRINT(n, ENV(\"HOME\") == ENV(\"HOME\"))\n";
    assert_eq!(Engine::new().run(src, &Obj::new()).unwrap(), "200 true\n");
}
