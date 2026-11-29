//! `Session::parse` + `Session::eval_parsed`: a host that parses a snippet first (the REPL does,
//! to find where an input ends) runs that tree instead of parsing the same text again. The parse
//! is exactly the one `Session::eval` makes — the engine's source id included — so the two paths
//! cannot differ.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::interp::Sink;
use propertee_core::value::{format, Obj};
use propertee_core::{Engine, EngineError};
use std::sync::{Arc, Mutex};

type Lines = Arc<Mutex<Vec<String>>>;

fn sink(lines: &Lines) -> Sink {
    let l = Arc::clone(lines);
    Box::new(move |s: &str| l.lock().unwrap().push(s.to_string()))
}

fn echo(r: Result<Option<propertee_core::Value>, EngineError>) -> String {
    match r {
        Ok(Some(v)) => format::display(&v).unwrap(),
        Ok(None) => "none".to_string(),
        Err(EngineError::Runtime(e)) => format!("runtime {}", e.positioned()),
        Err(e) => format!("error {e:?}"),
    }
}

/// Every snippet gives the same output, echo and session state either way.
#[test]
fn eval_parsed_matches_eval() {
    let snippets = [
        "x = 1",
        "function f(a) do return a + x end",
        "f(41)",
        "PRINT(\"p\", f(1))",
        "y = [1, 2, 3]\ny.2 = 20\ny",
        "return {\"k\": x}",
        "z = 1 / 0",
        "multi r do\n    thread a: f(1)\n    thread b: f(2)\nend\nr.a.value + r.b.value",
    ];
    let run = |parsed: bool| {
        let out: Lines = Arc::default();
        let mut session = Engine::new().session(&Obj::new(), sink(&out), sink(&out));
        let mut echoes = Vec::new();
        for s in snippets {
            let r = if parsed {
                let program = session.parse(s).unwrap();
                session.eval_parsed(program, false)
            } else {
                session.eval(s)
            };
            echoes.push(echo(r));
        }
        let state = echo(session.eval("[x, y, f(0)]"));
        drop(session);
        let lines = out.lock().unwrap().clone();
        (echoes, lines, state)
    };
    assert_eq!(run(true), run(false));
}

/// The parse uses the engine's source id, as `eval`'s does (positions and errors are the same).
#[test]
fn parse_uses_the_engines_source_id() {
    let mut engine = Engine::new();
    engine.set_source_id("m.tee");
    let session = engine.session(&Obj::new(), Box::new(|_: &str| {}), Box::new(|_: &str| {}));
    let e = session.parse("x = )").unwrap_err();
    assert_eq!(e, propertee_core::parser::parse("x = )", "m.tee").unwrap_err());
    assert_eq!(e.source_id, "m.tee");
    let program = session.parse("if x then\n").unwrap_err();
    assert!(program.at_eof, "an unfinished input fails at end of input");
    let program = session.parse("x = 1\n").unwrap();
    assert_eq!(program.file.id, "m.tee");
}

/// A snippet started while another runs is refused on both paths; the parsed tree is just dropped.
#[test]
fn eval_parsed_respects_the_one_snippet_rule() {
    let mut session = Engine::new().session(&Obj::new(), Box::new(|_: &str| {}), Box::new(|_: &str| {}));
    let running = session.start_eval("SLEEP(10)", false).unwrap();
    let program = session.parse("1").unwrap();
    assert_eq!(echo(session.eval_parsed(program, false)), "runtime Runtime Error: Another snippet of this session is still running");
    drop(running);
    let program = session.parse("1 + 1").unwrap();
    assert_eq!(echo(session.eval_parsed(program, false)), "2");
}
