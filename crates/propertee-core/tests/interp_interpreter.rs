//! Java `interp/InterpreterTest`: interpreter behaviors not pinned by a single `.expected` fixture.

use propertee_core::value::{Obj, Value};
use propertee_core::Engine;

fn run(engine: &Engine, src: &str) -> String {
    engine.run(src, &Obj::new()).expect("run")
}

fn props(pairs: &[(&str, Value)]) -> Obj {
    pairs.iter().map(|(k, v)| (*k, v.clone())).collect()
}

/// Dynamic local scope: a callee sees the caller's locals (LANGUAGE.md §Lookup Order).
#[test]
fn nested_call_sees_caller_local() {
    let out = run(
        &Engine::new(),
        "function outer() do\n    a = 10\n    function inner() do\n        return a\n    end\n    return inner()\nend\nPRINT(outer())\n",
    );
    assert_eq!(out, "10\n");
}

/// A plain read inside a function never falls through to globals — only `::` does.
#[test]
fn plain_read_in_function_does_not_see_globals() {
    let out = run(&Engine::new(), "x = 10\nfunction badRead() do\n    return x\nend\nbadRead()\n");
    assert_eq!(
        out,
        "Runtime error: Runtime Error at line 3:12: Variable 'x' is not defined in local scope. Use ::x to access the global variable.\n"
    );
}

/// Built-in properties sit at the bottom of the lookup chain; a global with the same name wins.
#[test]
fn global_shadows_builtin_property() {
    let out = Engine::new().run("PRINT(width)\nwidth = 5\nPRINT(width)\n", &props(&[("width", Value::Int(100))])).unwrap();
    assert_eq!(out, "100\n5\n");
}

/// Only the documented keywords are hideable (if/loop/function/multi/thread/debug).
#[test]
fn hiding_a_non_hideable_keyword_is_a_no_op() {
    let mut e = Engine::new();
    e.set_hidden_keywords(["break"]);
    assert_eq!(run(&e, "loop true do\n    break\nend\nPRINT(\"ok\")\n"), "ok\n");
    let mut e = Engine::new();
    e.set_hidden_keywords(["if"]);
    assert_eq!(
        run(&e, "if true then PRINT(1) end\n"),
        "Runtime error: Runtime Error at line 1:1: 'if' is not available in this environment\n"
    );
}

/// A `break` with no loop around it in a worker's function is refused at load (spec v0.37.0).
/// It used to leak out of the worker as a signal, which had to become an error result.
#[test]
fn a_worker_functions_break_without_a_loop_is_refused_at_load() {
    let out = run(
        &Engine::new(),
        "function w() do\n    break\n    return 1\nend\nmulti r do\n    thread t: w()\nend\nPRINT(r.t.status)\n",
    );
    assert_eq!(out, "Runtime error: Runtime Error at line 2:5: 'break' must be inside a loop\n");
}

/// A monitor body is a function body: a `break` with no loop in it is refused at load (spec
/// v0.37.0).
#[test]
fn a_monitor_bodys_break_without_a_loop_is_refused_at_load() {
    let out = run(
        &Engine::new(),
        "function slow() do\n    SLEEP(30)\n    return\nend\nmulti r do\n    thread t: slow()\nmonitor 10\n    break\nend\nPRINT(\"done\")\n",
    );
    assert_eq!(out, "Runtime error: Runtime Error at line 8:5: 'break' must be inside a loop\n");
}

/// A host external function receives a copy of its args — mutating them cannot change script state.
#[test]
fn external_cannot_mutate_script_args() {
    let mut e = Engine::new();
    e.register_external("APPEND_HOST", |args| {
        let Some(list) = args.first().and_then(Value::array_ref) else {
            return Err("not a list".to_string());
        };
        list.push(Value::Int(999)).map_err(|e| e.message)?; // the host mutates its copy
        Ok(Value::Int(list.len().map_err(|e| e.message)? as i64))
    })
    .unwrap();
    let out = run(&e, "arr = [1, 2, 3]\nn = APPEND_HOST(arr)\nPRINT(arr)\nPRINT(n.value)\n");
    assert_eq!(out, "[ 1, 2, 3 ]\n4\n");
}

/// Writing through a property must not mutate the read-only host snapshot across runs.
#[test]
fn property_write_does_not_mutate_host_snapshot() {
    let p = props(&[("a", Value::Int(1))]);
    let e = Engine::new();
    assert_eq!(e.run("_PROPS.a = 99\nPRINT(_PROPS.a)\n", &p).unwrap(), "99\n");
    assert_eq!(e.run("PRINT(_PROPS.a)\n", &p).unwrap(), "1\n");
    assert!(matches!(p.get("a").as_ref(), Some(Value::Int(1))));
}

/// Spec v0.34.0: an array or string index must be an integer, when reading and when assigning.
#[test]
fn an_index_is_an_integer_when_reading_and_writing() {
    let e = Engine::new();
    assert_eq!(
        run(&e, "a = [10, 20, 30]\nPRINT(a.$(1.5))\n"),
        "Runtime error: Runtime Error at line 2:7: Array index must be an integer\n"
    );
    assert_eq!(
        run(&e, "a = [10, 20, 30]\ni = 1.5\na.$i = 99\nPRINT(a)\n"),
        "Runtime error: Runtime Error at line 3:1: Array index must be an integer\n"
    );
    assert_eq!(
        run(&e, "s = \"hello\"\nPRINT(s.$(0.5))\n"),
        "Runtime error: Runtime Error at line 2:7: String index must be an integer\n"
    );
    assert_eq!(run(&e, "s = \"hello\"\nPRINT(s.6)\n"), "Runtime error: Runtime Error at line 2:7: String index out of bounds\n");
    assert_eq!(run(&e, "s = \"hello\"\nPRINT(s.x)\n"), "Runtime error: Runtime Error at line 2:7: String index must be a number\n");
    assert_eq!(
        run(&e, "a = [10, 20, 30]\ns = \"hello\"\ni = 2.0\na.$i = 99\nPRINT(a, a.$(i + 1), s.$i)\n"),
        "[ 10, 99, 30 ] 30 e\n"
    );
}

/// Spec v0.13.0, v0.33.0: every overflowing integer operator fails loudly.
#[test]
fn integer_overflow_covers_all_operators() {
    let e = Engine::new();
    let overflow = "Runtime error: Runtime Error at line 1:7: Integer overflow: the result is outside ±9,007,199,254,740,991\n";
    assert_eq!(run(&e, "PRINT(-9007199254740991 - 2)\n"), overflow);
    assert_eq!(run(&e, "PRINT(4503599627370496 + 4503599627370496)\n"), overflow); // 2^53
    assert_eq!(run(&e, "PRINT(94906266 * 94906266)\n"), overflow);
    assert_eq!(run(&e, "PRINT(9007199254740991 * 9007199254740991)\n"), overflow); // past a long too
    assert_eq!(run(&e, "PRINT(CEIL(9007199254740992.5))\n"), overflow);
    assert_eq!(run(&e, "PRINT(ROUND(-10000000000000000.4))\n"), overflow);
    // The range is symmetric: negation and ABS cannot overflow, and the ends are usable.
    assert_eq!(
        run(&e, "PRINT(-(-9007199254740991), ABS(-9007199254740991), -94906265 * 94906265)\n"),
        "9007199254740991 9007199254740991 -9007199136250225\n"
    );
}

/// Spec v0.13.0, v0.33.0: data conversion still promotes integrals beyond the range — JSON
/// round-trips intact.
#[test]
fn data_conversion_still_promotes_beyond_the_integer_range() {
    // 9999999999 is an integer now, so arithmetic on it is checked; 2^53 + 1 is the nearest decimal
    let out = run(
        &Engine::new(),
        "v = UNWRAP(JSON_PARSE(\"{\\\"n\\\":9999999999,\\\"m\\\":9007199254740993}\"))\nPRINT(v.n)\nPRINT(v.m, v.m + 1)\n",
    );
    assert_eq!(out, "9999999999\n9007199254740992 9007199254740992\n");
    assert!(run(&Engine::new(), "v = UNWRAP(JSON_PARSE(\"9999999999\"))\nPRINT(v * 1000000)\n").contains("Integer overflow"));
}

/// Spec v0.36.0: numbers are finite, so a host's Infinity or NaN is refused where it comes in.
#[test]
fn host_infinity_and_nan_are_refused() {
    let mut e = Engine::new();
    e.register_external("NOTHING", |_| Ok(Value::Dec(f64::NAN))).unwrap();
    e.register_external("ROWS", |_| {
        let mut row = Obj::new();
        row.insert("rate", Value::Dec(f64::NEG_INFINITY));
        Ok(Value::array(vec![Value::Int(1), Value::object(row)]))
    })
    .unwrap();
    e.register_external("FINE", |_| Ok(Value::Dec(f64::MAX))).unwrap();
    assert_eq!(
        run(&e, "r = NOTHING()\nPRINT(r.ok, r.value)\nr = ROWS()\nPRINT(r.ok, r.value)\nr = FINE()\nPRINT(r.ok, r.value)\n"),
        "false NOTHING() result is NaN, which ProperTee numbers cannot represent\n\
         false ROWS() result.2.rate is -Infinity, which ProperTee numbers cannot represent\n\
         true 1.7976931348623157e+308\n"
    );
    // a property: the run does not start
    let mut props = Obj::new();
    props.insert("rates", Value::array(vec![Value::Dec(0.5), Value::Dec(f64::INFINITY)]));
    assert_eq!(
        Engine::new().run("PRINT(\"not reached\")\n", &props).unwrap(),
        "Runtime error: Runtime Error: rates.2 is Infinity, which ProperTee numbers cannot represent\n"
    );
    // a session with such a property fails every evaluation (Java throws when it is created)
    let mut session = Engine::new().session(&props, Box::new(|_| {}), Box::new(|_| {}));
    for _ in 0..2 {
        match session.eval("1") {
            Err(propertee_core::EngineError::Runtime(e)) => {
                assert_eq!(e.positioned(), "Runtime Error: rates.2 is Infinity, which ProperTee numbers cannot represent")
            }
            other => panic!("{other:?}"),
        }
    }
    // a host builtin's value: a runtime error at its call
    let mut e = Engine::new();
    e.register_builtin("RATE", propertee_core::builtin::Kind::Pure, std::sync::Arc::new(|_| Ok(Value::Dec(f64::NAN)))).unwrap();
    assert_eq!(
        run(&e, "x = 1\ny = RATE()\n"),
        "Runtime error: Runtime Error at line 2:5: RATE() result is NaN, which ProperTee numbers cannot represent\n"
    );
}

/// Spec v0.33.0: a host's integer is an integer inside the range and the nearest decimal beyond
/// it (Java: a host's `Long`).
#[test]
fn host_longs_are_integers_inside_the_range() {
    let mut e = Engine::new();
    e.register_external("BYTES", |_| Ok(Value::Int(5_498_058_138_880))).unwrap();
    e.register_external("SMALL", |_| Ok(Value::Int(7))).unwrap();
    e.register_external("HUGE", |_| Ok(Value::Int(i64::MAX))).unwrap();
    e.register_external("NESTED", |_| Ok(Value::array(vec![Value::Int(i64::MIN), Value::Int(-7)]))).unwrap();
    assert_eq!(
        run(&e, "b = BYTES().value\nPRINT(b, b * 1000 > b)\nPRINT(SMALL().value)\nh = HUGE().value\nPRINT(h, h + 1)\nPRINT(NESTED().value)\n"),
        "5498058138880 true\n7\n9223372036854776000 9223372036854776000\n[ -9223372036854776000, -7 ]\n"
    );
    let mut props = Obj::new();
    props.insert("total", Value::Int(9_007_199_254_740_991));
    assert!(Engine::new().run("PRINT(total + 1)\n", &props).unwrap().contains("Integer overflow"));
    props.insert("beyond", Value::Int(9_007_199_254_740_993));
    assert_eq!(Engine::new().run("PRINT(beyond, _PROPS.beyond + 1)\n", &props).unwrap(), "9007199254740992 9007199254740992\n");
}

/// Spec v0.13.0: interpreter-dispatched names are a host-API error at registration time
/// (STOP_THREAD/KILL_THREAD since v0.39.0, PROGRESS since v0.45.0).
#[test]
fn interpreter_dispatched_names_cannot_be_registered() {
    for name in ["PRINT", "PRINTF", "SLEEP", "FAIL", "UNWRAP", "STOP_THREAD", "KILL_THREAD", "PROGRESS"] {
        let err = Engine::new().register_external(name, |_| Ok(Value::Int(1))).err().expect("rejected");
        assert!(err.contains(&format!("'{name}'")), "{err}");
    }
    assert!(Engine::new().register_pure("SLEEP", |_| Ok(Value::Int(1))).is_err());
    assert!(Engine::new().register_external_async("FAIL", |_| Ok(Value::Int(1))).is_err());
    // a non-reserved ALL-CAPS name still registers (that namespace belongs to the host)
    let mut e = Engine::new();
    e.register_pure("ANSWER", |_| Ok(Value::Int(42))).unwrap();
    assert_eq!(run(&e, "PRINT(ANSWER().value)\n"), "42\n");
}

// ---- Rust-only host registration paths ------------------------------------------------------

/// `register_builtin` replaces a catalog builtin (Java `addRawBuiltin`); the value is used as-is.
#[test]
fn registered_builtins_override_the_catalog() {
    use propertee_core::builtin::Kind;
    use std::sync::Arc;
    let mut e = Engine::new();
    e.register_builtin("LEN", Kind::Pure, Arc::new(|_| Ok(Value::Int(-1)))).unwrap();
    e.register_builtin("ENV", Kind::HostGated, Arc::new(|a| Ok(Value::from(format!("env:{}", a.len()))))).unwrap();
    assert_eq!(run(&e, "PRINT(LEN([1, 2]), ENV(\"X\"))\n"), "-1 env:1\n");
    assert!(Engine::new().register_builtin("PRINT", Kind::Pure, Arc::new(|_| Ok(Value::Null))).is_err());
}

/// Host-completed work: an async catalog builtin (value as-is) and a future external (Result).
#[test]
fn host_completed_builtins_and_externals() {
    use std::sync::Arc;
    let mut e = Engine::new();
    e.register_builtin_async(
        "FETCHX",
        Arc::new(|a| Box::pin(std::future::ready(Ok(Value::from(format!("fetched {}", a.len())))))),
    )
    .unwrap();
    e.register_external_future(
        "LATER",
        Arc::new(|a| {
            let n = a.first().and_then(Value::as_f64).unwrap_or(0.0);
            Box::pin(async move {
                if n < 0.0 {
                    Err("negative".to_string())
                } else {
                    Ok(Value::Dec(n * 2.0))
                }
            })
        }),
    )
    .unwrap();
    let out = run(&e, "PRINT(FETCHX(1, 2))\nr = LATER(2)\nPRINT(r.ok, r.value)\nq = LATER(-1)\nPRINT(q.ok, q.value)\n");
    assert_eq!(out, "fetched 2\ntrue 4\nfalse negative\n");
}

/// A pure external runs on the baton; a host panic becomes an error Result (Java's
/// RuntimeException), and the external sees materialized arguments.
#[test]
fn external_failures_become_error_results() {
    let mut e = Engine::new();
    e.register_pure("BOOM", |_| panic!("host bug")).unwrap();
    e.register_external("FAILS", |_| Err("nope".to_string())).unwrap();
    let out = run(&e, "a = BOOM()\nb = FAILS()\nPRINT(a.ok, a.value, b.status, b.value)\n");
    assert_eq!(out, "false host bug error nope\n");
}

/// A decimal literal past the double range is Infinity, in Java too (`DecimalAtom` reads it with
/// `Double.parseDouble`, unchecked): `PRINT` shows it and arithmetic refuses it as in the jar.
/// Where the 0.47.0 jar dies of an uncaught exception, the script gets an ordinary runtime error
/// here (R-BI-6, R-VAL-7): rounding to digits (Java: `StringIndexOutOfBoundsException: Range
/// [0, -1) out of bounds for length 8`), a range bound or step (Java: `NumberFormatException:
/// Infinite or NaN` at `Ranges.build`).
#[test]
fn an_infinite_literal_where_the_jar_dies() {
    let big = format!("1{}.0", "0".repeat(400));
    let e = Engine::new();
    let out = |line: &str| run(&e, &format!("x = {big}\n{line}\n"));
    assert_eq!(out("PRINT(x, -x, x > 1)"), "Infinity -Infinity true\n");
    assert_eq!(out("PRINT(x - x)"), "Runtime error: Runtime Error at line 2:7: Number overflow: the result is too large to represent\n");
    for f in ["ROUND", "FLOOR", "CEIL", "TRUNC"] {
        assert_eq!(
            out(&format!("PRINT({f}(x, 2))")),
            "Runtime error: Runtime Error at line 2:7: Number overflow: the result is too large to represent\n",
            "{f}"
        );
    }
    assert_eq!(out("PRINT([1..x])"), "Runtime error: Runtime Error at line 2:7: Range bounds must be finite numbers\n");
    assert_eq!(out("PRINT([1..2, x])"), "Runtime error: Runtime Error at line 2:7: Range step must be a finite number\n");
}
