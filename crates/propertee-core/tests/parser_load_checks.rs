//! The load-time checks of spec v0.37.0 and v0.39.0 on `parser::load_checks`: the load-time
//! section of Java `interp/OnErrorTest` (`LoadChecks.firstViolation(Parsing.parse(source))`), the
//! fixtures that are refused at load, and `extra_*` cases whose expectations come from the jar's
//! `LoadChecks` (`tools/ast/AstDump.java --checks`: propertee2.jar 0.47.0; the `on stop` cases from
//! the jar of spec v0.39.0; every handler case again from the 0.52.0 jar of spec v0.40.0, where
//! `onerror` and `onstop` are one word each and `on` followed by another word is a syntax error).
//!
//! A refusal is compared by its message and its position: the line, and the column as ANTLR
//! counts it, from 0. Java's report `Runtime Error at line L:C: …` shows that column plus 1;
//! rendering it is the interpreter's.

use propertee_core::parser::load_checks::{first_violation, first_violation_with};
use propertee_core::parser::parse;
use std::collections::HashSet;
use std::path::Path;

/// (line, column from 0, message) of the refusal, or `None` when the script may run.
type Refusal = Option<(i32, i32, String)>;

fn at(line: i32, col: i32, message: &str) -> Refusal {
    Some((line, col, message.to_string()))
}

/// Java `OnErrorTest.refusal`.
fn refusal(source: &str) -> Refusal {
    let program = parse(source, "<memory>").expect("script parses");
    first_violation(&program).map(|e| {
        assert_eq!(e.source_id, None, "the caller names the source");
        (e.line, e.col, e.message)
    })
}

fn refusal_with(source: &str, hidden: &[&str], ignored: &[&str]) -> Refusal {
    let set = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<HashSet<String>>();
    let program = parse(source, "<memory>").expect("script parses");
    first_violation_with(&program, &set(hidden), &set(ignored)).map(|e| (e.line, e.col, e.message))
}

const BREAK: &str = "'break' must be inside a loop";
const CONTINUE: &str = "'continue' must be inside a loop";
const SAME_LINE: &str = "The value of 'return' must start on the same line";
const PLACE: &str = "'onerror' must come right after the imports";
const ONLY_ONE: &str = "A script can have only one 'onerror'";
const STOP_PLACE: &str = "'onstop' must come at the end of a function";
const STOP_ONLY_ONE: &str = "A function can have only one 'onstop'";

/// Java `OnErrorTest.aMonitorBodyIsAFunctionBodyForBreakAndContinue`.
#[test]
fn a_monitor_body_is_a_function_body_for_break_and_continue() {
    assert_eq!(
        refusal("multi r do\n    thread a: SLEEP(1)\nmonitor 10\n    PRINT(\"tick\")\n    continue\nend\n"),
        at(5, 4, CONTINUE)
    );
    let in_a_loop = "multi r do\n    thread a: SLEEP(1)\nmonitor 10\n\
                     \x20   loop i in [1] do\n        continue\n    end\nend\n";
    assert_eq!(refusal(in_a_loop), None);
}

/// Java `OnErrorTest.aSetupIsNoBoundaryButAFunctionInALoopIs`.
#[test]
fn a_setup_is_no_boundary_but_a_function_in_a_loop_is() {
    assert_eq!(refusal("loop i in [1, 2] do\n    multi do\n        break\n    end\nend\n"), None);
    assert_eq!(
        refusal("loop i in [1, 2] do\n    function f() do\n        break\n    end\nend\n"),
        at(3, 8, BREAK)
    );
    assert_eq!(refusal("x = ERR(1) otherwise break\n"), at(1, 21, BREAK));
}

/// Java `OnErrorTest.theHandlerComesRightAfterTheImports`.
#[test]
fn the_handler_comes_right_after_the_imports() {
    assert_eq!(refusal("import a as b\nonerror do\n    PRINT(1)\nend\nPRINT(2)\n"), None);
    assert_eq!(refusal("function f() do\n    PRINT(1)\n    onerror do\n    end\nend\n"), at(3, 4, PLACE));
}

/// Java `OnErrorTest.aReturnValueStartsOnTheReturnLine`.
#[test]
fn a_return_value_starts_on_the_return_line() {
    assert_eq!(refusal("function f() do\n    return\nend\n"), None); // nothing follows but `end`
    assert_eq!(refusal("function f(r) do\n    v = r otherwise return {}\n    PRINT(v)\nend\n"), None);
    assert_eq!(refusal("function f() do\n    return\n        5\nend\n"), at(2, 4, SAME_LINE));
}

/// Java `OnErrorTest.theFirstViolationInDocumentOrderWinsAcrossChecks`.
#[test]
fn the_first_violation_in_document_order_wins_across_checks() {
    let source = "if true then\n    PRINT(1)\nend\ncontinue\n";
    assert_eq!(refusal_with(source, &["if"], &[]), at(1, 0, "'if' is not available in this environment"));
    assert_eq!(refusal_with("break\nSHELL(\"x\")\n", &[], &["SHELL"]), at(1, 0, BREAK));
    // without restrictions, and with restrictions the script does not break, only the checks speak
    assert_eq!(refusal_with(source, &[], &[]), at(4, 0, CONTINUE));
    assert_eq!(refusal_with(source, &["loop"], &["SHELL"]), at(4, 0, CONTINUE));
    assert_eq!(refusal_with("PRINT(1)\n", &["if"], &["SHELL"]), None);
    // on one line the column decides
    assert_eq!(refusal_with("break SHELL(1)", &[], &["SHELL"]), at(1, 0, BREAK));
    let shell = "'SHELL' is not available in this environment";
    assert_eq!(refusal_with("SHELL(1) break", &[], &["SHELL"]), at(1, 0, shell));
}

/// The fixtures that a load-time check refuses: the report in their `.expected`
/// (`Runtime error: Runtime Error at line L:C: <message>`, the column from 1) is the first
/// violation. No other fixture breaks a check.
#[test]
fn fixtures_refused_at_load() {
    let refused = [
        "168_error_on_error_place",
        "169_error_on_error_twice",
        "175_error_return_same_line",
        "176_error_continue_in_function",
        "187_error_on_stop_place",
        "188_error_on_stop_twice",
    ];
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures");
    let read = |p: &Path| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("cannot read {}: {e}", p.display()));
    for name in refused {
        let expected = read(&dir.join(format!("{name}.expected")));
        let report = expected.strip_prefix("Runtime error: Runtime Error at line ").expect("a refusal");
        let (position, message) = report.trim_end().split_once(": ").expect("L:C: message");
        let (line, column) = position.split_once(':').expect("L:C");
        let (line, column): (i32, i32) = (line.parse().expect("line"), column.parse().expect("column"));
        assert_eq!(refusal(&read(&dir.join(format!("{name}.tee")))), at(line, column - 1, message), "{name}");
    }
    let mut others = 0;
    for dir in [dir.clone(), dir.join("util"), dir.join("shop")] {
        for entry in std::fs::read_dir(&dir).expect("list fixtures").filter_map(|e| e.ok()) {
            let path = entry.path();
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            if path.extension().is_some_and(|x| x == "tee") && !refused.contains(&stem.as_str()) {
                assert_eq!(refusal(&read(&path)), None, "{}", path.display());
                others += 1;
            }
        }
    }
    assert_eq!(others, 204 - refused.len());
}

/// `break` and `continue` act on a loop around them in the same function body: an `if` and a
/// `multi` setup keep the loops around them, a function body and a monitor body start without.
#[test]
fn extra_break_and_continue_need_a_loop_in_the_same_body() {
    assert_eq!(refusal("loop a do break end"), None);
    assert_eq!(refusal("loop a do if b then continue else break end end"), None);
    assert_eq!(refusal("loop a do loop b do break end break end break"), at(1, 40, BREAK));
    assert_eq!(refusal("if a then continue end"), at(1, 10, CONTINUE));
    assert_eq!(refusal("loop a do end continue"), at(1, 14, CONTINUE));
    assert_eq!(refusal("loop a do function f() do loop b do continue end break end end"), at(1, 49, BREAK));
    assert_eq!(refusal("loop a do multi do monitor 5 continue end end"), at(1, 29, CONTINUE));
    assert_eq!(refusal("multi do monitor 5 loop a do continue end end"), None);
    assert_eq!(refusal("loop a do multi do if b then break end end end"), None);
}

/// A fallback `break` or `continue` is checked like the statement, also at the end of a chain;
/// a fallback block and the handler body keep the loops around them.
#[test]
fn extra_fallbacks_and_handler_bodies() {
    assert_eq!(refusal("loop a do x = r otherwise continue end"), None);
    assert_eq!(refusal("x = r otherwise continue"), at(1, 16, CONTINUE));
    assert_eq!(refusal("x = r otherwise y otherwise break"), at(1, 28, BREAK));
    assert_eq!(refusal("loop a do x = r otherwise y otherwise break end"), None);
    assert_eq!(refusal("return r otherwise return q otherwise continue"), at(1, 38, CONTINUE));
    assert_eq!(refusal("f() otherwise e do break end"), at(1, 19, BREAK));
    assert_eq!(refusal("loop a do f() otherwise e do break end end"), None);
    assert_eq!(refusal("x = r otherwise e do loop b do x = q otherwise break end break end"), at(1, 57, BREAK));
    assert_eq!(refusal("loop a do function f() do x = r otherwise continue end end"), at(1, 42, CONTINUE));
    assert_eq!(refusal("onerror do break end"), at(1, 11, BREAK));
    assert_eq!(refusal("onerror do loop a do break end end"), None);
    assert_eq!(refusal("onerror do x = r otherwise e do continue end end"), at(1, 32, CONTINUE));
}

/// The value of a `return` — a statement's or a fallback's — starts on the keyword's line; where
/// it ends does not matter, and a `return` the parser left bare has no value to check.
#[test]
fn extra_return_values_start_on_the_return_line() {
    assert_eq!(refusal("return 1"), None);
    assert_eq!(refusal("return\n1"), at(1, 0, SAME_LINE));
    assert_eq!(refusal("return (\n1)"), None);
    assert_eq!(refusal("return \"a\nb\""), None);
    assert_eq!(refusal("return /* c\n */ 1"), at(1, 0, SAME_LINE));
    assert_eq!(refusal("return\nx"), at(1, 0, SAME_LINE));
    assert_eq!(refusal("return\nf()"), at(1, 0, SAME_LINE));
    assert_eq!(refusal("return\n-1"), at(1, 0, SAME_LINE));
    assert_eq!(refusal("return\nx = 1"), None); // a bare return, then an assignment
    assert_eq!(refusal("function f() do return\nend"), None);
    assert_eq!(refusal("return\nreturn\n1"), at(2, 0, SAME_LINE)); // the first is bare, the second takes the 1
    assert_eq!(refusal("x = r otherwise return\ny"), at(1, 16, SAME_LINE));
    assert_eq!(refusal("x = r otherwise return\ny = 1"), None);
    assert_eq!(refusal("return r otherwise return\nq"), at(1, 19, SAME_LINE));
    assert_eq!(refusal("return a\n otherwise return\n b otherwise return\n c"), at(2, 11, SAME_LINE));
    assert_eq!(refusal("onerror do return\n1 end"), at(1, 11, SAME_LINE));
    assert_eq!(refusal("x = r otherwise e do return\n1 end"), at(1, 21, SAME_LINE));
}

/// The handler in its place is the root's first statement; any other `onerror`, wherever it is,
/// is one too many when there is one in place and misplaced when there is none, reported at
/// `onerror`. A name after `onerror` changes nothing of that (spec v0.40.0; until then `on` took
/// a word that had to be `error`, and any other word was refused at the word).
#[test]
fn extra_the_handlers_place_and_name() {
    assert_eq!(refusal("onerror do end"), None);
    assert_eq!(refusal("\n\n  onerror do end"), None);
    assert_eq!(refusal("import a as b\nonerror do end\nx = 1"), None);
    assert_eq!(refusal("x = 1\nonerror do end"), at(2, 0, PLACE));
    assert_eq!(refusal("function f() do onerror do end end"), at(1, 16, PLACE));
    assert_eq!(refusal("loop a do onerror do break end end"), at(1, 10, PLACE));
    assert_eq!(refusal("onerror do end\nonerror do end"), at(2, 0, ONLY_ONE));
    assert_eq!(refusal("onerror do onerror do end end"), at(1, 11, ONLY_ONE));
    assert_eq!(refusal("onerror do end\nfunction f() do onerror do end end"), at(2, 16, ONLY_ONE));
    assert_eq!(refusal("onerror do end\nx = r otherwise do onerror do end end"), at(2, 19, ONLY_ONE));
    assert_eq!(refusal("onerror do end onerror e do end onerror do end"), at(1, 15, ONLY_ONE));
    assert_eq!(refusal("onerror foo do end"), None);
    assert_eq!(refusal("onerror Error do end"), None);
    assert_eq!(refusal("onerror foo do end\nonerror bar do end"), at(2, 0, ONLY_ONE));
    assert_eq!(refusal("onerror foo do break end"), at(1, 15, BREAK));
    assert_eq!(refusal("x = 1\nonerror foo do end"), at(2, 0, PLACE));
    assert_eq!(refusal("x = 1\n  onerror foo do end"), at(2, 2, PLACE));
    assert_eq!(refusal("function f() do onstop Stop do end end"), None);
}

/// `onstop` is the last statement of a function body, once (spec v0.39.0); anywhere else — the
/// top level, an `if`, a loop, a `multi` setup or monitor, a fallback block, a handler, another
/// `onstop` — it is misplaced, reported at `onstop`. Its body is a function body's end: `break`
/// and `continue` need a loop inside it.
#[test]
fn extra_on_stop_place() {
    assert_eq!(refusal("function f() do onstop do end end"), None);
    assert_eq!(refusal("function f() do x = 1 onstop do end end"), None);
    assert_eq!(refusal("function f() do onstop do end end\nfunction g() do onstop do end end"), None);
    assert_eq!(refusal("function f() do function g() do onstop do end end onstop do end end"), None);
    assert_eq!(refusal("onstop do end"), at(1, 0, STOP_PLACE));
    assert_eq!(refusal("onstop do end onstop do end"), at(1, 0, STOP_PLACE));
    assert_eq!(refusal("import a as b\nonstop do end"), at(2, 0, STOP_PLACE));
    assert_eq!(refusal("onstop do end\nonerror do end"), at(1, 0, STOP_PLACE));
    assert_eq!(refusal("onerror do end\nonstop do end"), at(2, 0, STOP_PLACE));
    assert_eq!(refusal("function f() do onstop do end x = 1 end"), at(1, 16, STOP_PLACE));
    assert_eq!(refusal("function f() do onstop do end function g() do end end"), at(1, 16, STOP_PLACE));
    assert_eq!(refusal("function f() do onstop do end onstop do end end"), at(1, 16, STOP_ONLY_ONE));
    assert_eq!(refusal("function f() do onstop do end onstop do end onstop do end end"), at(1, 16, STOP_ONLY_ONE));
    assert_eq!(refusal("function f() do onstop do end onerror do end end"), at(1, 16, STOP_PLACE));
    assert_eq!(refusal("function f() do onerror do end onstop do end end"), at(1, 16, PLACE));
    assert_eq!(refusal("function f() do if a then onstop do end end end"), at(1, 26, STOP_PLACE));
    assert_eq!(refusal("function f() do loop a do onstop do end end end"), at(1, 26, STOP_PLACE));
    assert_eq!(refusal("function f() do multi do onstop do end end end"), at(1, 25, STOP_PLACE));
    assert_eq!(refusal("multi r do monitor 5 onstop do end end"), at(1, 21, STOP_PLACE));
    assert_eq!(refusal("onerror do onstop do end end"), at(1, 11, STOP_PLACE));
    assert_eq!(refusal("function f() do onstop do onstop do end end end"), at(1, 26, STOP_PLACE));
    assert_eq!(refusal("x = r otherwise do onstop do end end"), at(1, 19, STOP_PLACE));
    assert_eq!(refusal("function f() do x = r otherwise do onstop do end end end"), at(1, 35, STOP_PLACE));
    assert_eq!(refusal("function f() do onstop do end\nend\nonstop do end"), at(3, 0, STOP_PLACE));
    assert_eq!(refusal("function f() do onstop do break end end"), at(1, 26, BREAK));
    assert_eq!(refusal("function f() do onstop do continue end end"), at(1, 26, CONTINUE));
    assert_eq!(refusal("loop a do function f() do onstop do break end end end"), at(1, 36, BREAK));
    assert_eq!(refusal("function f() do onstop do loop a do break end end end"), None);
    assert_eq!(refusal("function f() do onstop do return\n1 end end"), at(1, 26, SAME_LINE));
    assert_eq!(refusal("function f() do PRINT(1) onstop finish do end end"), None);
}

/// With several violations the first in document order is the one reported, whatever its kind.
#[test]
fn extra_the_first_violation_in_document_order() {
    assert_eq!(refusal("x = 1\nbreak\nonerror do end\nreturn\n1"), at(2, 0, BREAK));
    assert_eq!(refusal("return\n1\nbreak"), at(1, 0, SAME_LINE));
    assert_eq!(refusal("x = 1\nPRINT(x)\n"), None);
    assert_eq!(refusal(""), None);
}
