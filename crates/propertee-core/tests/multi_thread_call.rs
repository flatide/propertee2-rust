//! The call of a `thread` statement. Whatever fails in it — a name nobody has, `FAIL`, too many
//! arguments, a built-in's own error — is that thread's error and the run goes on; its arguments are
//! copied at the statement; and a host function can be the thread's own function. Every expected text
//! is what propertee2-java 0.61.0 prints for the script, with the same host functions and module.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::module::{ModuleRequest, ModuleSource, ResolveError};
use propertee_core::{Engine, Obj, Value};
use std::sync::Arc;
use std::time::Duration;

/// The module `threads` of the scripts that import it.
const THREADS: &str = r#"function echo(x) do
    return x
end
function start() do
    thread d: ecko(1)
    thread e: echo(1, 2)
    thread f: ABS("a")
end
"#;

/// What `source` prints, its error lines in their places.
fn run(source: &str) -> String {
    fn text(args: &[Value]) -> String {
        args.first().and_then(Value::as_str).unwrap_or_default().to_string()
    }
    let mut e = Engine::new();
    e.set_module_resolver(Some(Arc::new(|req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        Ok(Some(ModuleSource {
            module_id: req.module_id.clone(),
            version: req.version,
            source_id: format!("module:{}", req.display_name()),
            source: THREADS.to_string(),
        }))
    })));
    e.register_external("NOW", |a| Ok(Value::from(format!("now {}", text(&a))))).unwrap();
    e.register_external("LATER", |a| {
        let ms = a.get(1).and_then(Value::as_f64).unwrap_or(0.0);
        std::thread::sleep(Duration::from_millis(ms as u64));
        match text(&a).as_str() {
            "broken" => Err("host failed".to_string()),
            t => Ok(Value::from(format!("later {t}"))),
        }
    })
    .unwrap();
    e.register_external("NAME", |a| match a.first() {
        None => Err("NAME needs an object".to_string()),
        Some(Value::Object(o)) => Ok(o.get("name").unwrap_or(Value::Null)),
        Some(_) => Err("NAME got no object".to_string()),
    })
    .unwrap();
    e.register_pure("PURE", |a| match text(&a).as_str() {
        "broken" => Err("pure failed".to_string()),
        t => Ok(Value::from(format!("pure {t}"))),
    })
    .unwrap();
    e.register_external("INF", |_| Ok(Value::from(f64::INFINITY))).unwrap();
    e.run(source, &Obj::new()).expect("a script that loads")
}

/// One at a time (`limit 1`), so each failing thread has to let the next one start.
#[test]
fn a_call_that_fails_is_its_threads_error() {
    let source = r#"function work(n) do
    return n
end
multi r limit 1 do
    thread unknown: NO_SUCH_FUNCTION()
    thread fail: FAIL("on purpose")
    thread unwrap: UNWRAP(ERR("no file"), "reading")
    thread many: work(1, 2)
    thread value: UNWRAP(OK("a value"))
    thread fine: work(3)
end
loop name, entry in r do
    PRINT(name, entry.status, entry.value)
end
"#;
    let expected = r#"[THREAD ERROR] Runtime Error at line 5:21: Unknown function 'NO_SUCH_FUNCTION'
[THREAD ERROR] Runtime Error at line 6:18: on purpose
[THREAD ERROR] Runtime Error at line 7:20: reading: no file
[THREAD ERROR] Runtime Error at line 8:18: Function 'work' expects 1 argument(s), but 2 were provided
unknown error Runtime Error at line 5:21: Unknown function 'NO_SUCH_FUNCTION'
fail error Runtime Error at line 6:18: on purpose
unwrap error Runtime Error at line 7:20: reading: no file
many error Runtime Error at line 8:18: Function 'work' expects 1 argument(s), but 2 were provided
value done a value
fine done 3
"#;
    assert_eq!(run(source), expected);
}

/// In the entry when it calls an imported function, in the module when the module's function holds the
/// statement.
#[test]
fn an_error_is_placed_where_the_statement_stands() {
    let source = r#"import threads as t
multi r limit 1 do
    thread a: t::ecko(1)
    thread b: t::echo(1, 2)
    thread c: ABS("a")
    t::start()
end
loop name, entry in r do
    PRINT(name, entry.status, entry.value)
end
"#;
    let expected = r#"[THREAD ERROR] Runtime Error at line 3:15: Unknown function 'ecko'
[THREAD ERROR] Runtime Error at line 4:15: Function 'echo' expects 1 argument(s), but 2 were provided
[THREAD ERROR] Runtime Error at line 5:15: ABS() requires numeric arguments
[THREAD ERROR] Runtime Error at module:threads line 5:15: Unknown function 'ecko'
[THREAD ERROR] Runtime Error at module:threads line 6:15: Function 'echo' expects 1 argument(s), but 2 were provided
[THREAD ERROR] Runtime Error at module:threads line 7:15: ABS() requires numeric arguments
a error Runtime Error at line 3:15: Unknown function 'ecko'
b error Runtime Error at line 4:15: Function 'echo' expects 1 argument(s), but 2 were provided
c error Runtime Error at line 5:15: ABS() requires numeric arguments
d error Runtime Error at module:threads line 5:15: Unknown function 'ecko'
e error Runtime Error at module:threads line 6:15: Function 'echo' expects 1 argument(s), but 2 were provided
f error Runtime Error at module:threads line 7:15: ABS() requires numeric arguments
"#;
    assert_eq!(run(source), expected);
}

/// What the setup changes after a statement reaches the threads after it only, and a value a thread
/// returns shares nothing with the script's own.
#[test]
fn the_arguments_are_copied_at_the_statement() {
    let source = r#"function work(job) do
    return "did " + job.name
end
list = [[1], [2]]
multi r do
    job = {"retries": 3}
    loop name in ["a", "b"] do
        job.name = name
        thread $name: work(job)
    end
    thread json: JSON_FORMAT(job)
    thread turned: REVERSE(::list)
    job.name = "c"
end
r.turned.value.1.1 = "X"
PRINT(r.a.value, r.b.value, r.json.value, list)
"#;
    let expected = r#"did a did b {"retries":3,"name":"b"} [ [ 1 ], [ 2 ] ]
"#;
    assert_eq!(run(source), expected);
}

/// Its Result is the thread's value; one that waits does so beside the other threads.
#[test]
fn a_host_function_is_the_threads_own_function() {
    let source = r#"function waits(text) do
    return LATER(text, 10)
end
multi r do
    thread sync: NOW("a")
    thread async: LATER("b", 10)
    thread broken: LATER("broken", 10)
    thread inside: waits("c")
end
loop name, entry in r do
    PRINT(name, entry.status, entry.value.ok, entry.value.value)
end
"#;
    let expected = r#"sync done true now a
async done true later b
broken done false host failed
inside done true later c
"#;
    assert_eq!(run(source), expected);
}

#[test]
fn a_host_function_gets_the_value_of_the_statement() {
    let source = r#"multi r do
    job = {"name": "first"}
    thread one: NAME(job)
    job.name = "second"
    thread two: NAME(job)
    thread late: LATER(job.name, 5)
    job.name = "third"
end
PRINT(r.one.value.value, r.two.value.value, r.late.value.value)
"#;
    let expected = r#"first second later second
"#;
    assert_eq!(run(source), expected);
}

/// …while a name nobody has and a built-in's own error end the thread.
#[test]
fn what_a_host_function_refuses_is_an_error_result() {
    let source = r#"multi r limit 1 do
    thread few: NAME()
    thread wrong: NAME(5)
    thread unknown: NOBODY(1)
    thread pure: PURE("x")
    thread refuses: PURE("broken")
    thread inf: INF()
    thread sleep: SLEEP(-1)
    thread ok: NOW("z")
end
loop name, entry in r do
    PRINT(name, entry.status, entry.value)
end
"#;
    let expected = r#"[THREAD ERROR] Runtime Error at line 4:21: Unknown function 'NOBODY'
[THREAD ERROR] Runtime Error at line 8:19: SLEEP() duration cannot be negative
few done { "status": 'error', "ok": false, "value": 'NAME needs an object' }
wrong done { "status": 'error', "ok": false, "value": 'NAME got no object' }
unknown error Runtime Error at line 4:21: Unknown function 'NOBODY'
pure done { "status": 'done', "ok": true, "value": 'pure x' }
refuses done { "status": 'error', "ok": false, "value": 'pure failed' }
inf done { "status": 'error', "ok": false, "value": 'INF() result is Infinity, which ProperTee numbers cannot represent' }
sleep error Runtime Error at line 8:19: SLEEP() duration cannot be negative
ok done { "status": 'done', "ok": true, "value": 'now z' }
"#;
    assert_eq!(run(source), expected);
}

/// The others run while it waits.
#[test]
fn a_stop_ends_a_thread_once_its_host_function_has_answered() {
    let source = r#"function stop() do
    SLEEP(20)
    PRINT("asks it to stop")
    STOP_THREAD("slow", "enough")
    SLEEP(20)
    PRINT("goes on")
end
multi r do
    thread slow: LATER("d", 150)
    thread s: stop()
end
PRINT(r.slow.status, r.slow.value, r.s.status)
"#;
    let expected = r#"asks it to stop
goes on
stopped enough done
"#;
    assert_eq!(run(source), expected);
}

#[test]
fn a_kill_ends_a_thread_that_waits_in_a_host_function() {
    let source = r#"function kill() do
    SLEEP(20)
    KILL_THREAD("slow", "now")
    PRINT("killed it")
end
multi r do
    thread slow: LATER("d", 150)
    thread k: kill()
    thread self: KILL_THREAD("self", "itself")
end
PRINT(r.slow.status, r.slow.value, r.k.status, r.self.status, r.self.value)
"#;
    let expected = r#"killed it
stopped now done stopped itself
"#;
    assert_eq!(run(source), expected);
}
