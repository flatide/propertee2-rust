//! Java `ValidatorTest` (static validation pass, ProperTee issue #9) on
//! `parser::validate::violations`: forbidden constructs are reported in untaken branches too,
//! with the runtime's message text and the construct's position (calls at the function NAME).
//! The text counts the column from 1 (spec v0.37.0); [`Violation::col`] keeps the count from 0.
//! The run-refusal half of `reportsForbiddenConstructsInUntakenBranches` (spec v0.14.0 load-time
//! rejection through `Engine.run`) belongs to the interpreter; the `extra_*` expectations come
//! from Java `Validator.validate` (propertee2.jar 0.47.0).

use propertee_core::parser::parse;
use propertee_core::parser::validate::{violations, Violation};
use std::collections::HashSet;

fn set(items: &[&str]) -> HashSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// Java `Engine.validate(source)` with the given restrictions.
fn validate(src: &str, hidden: &[&str], ignored: &[&str]) -> Vec<String> {
    let program = parse(src, "<memory>").expect("script parses");
    violations(&program, &set(hidden), &set(ignored)).iter().map(Violation::describe).collect()
}

/// The issue's motivating case: forbidden constructs sit in a branch the run never takes.
const DEAD_BRANCH: &str = r#"mode = "safe"
if mode == "safe" then
    PRINT("ok")
else
    multi r do
        thread : SHELL("rm -rf /")
    end
end
"#;

#[test]
fn reports_forbidden_constructs_in_untaken_branches() {
    assert_eq!(
        validate(DEAD_BRANCH, &["multi"], &["SHELL"]),
        vec![
            "line 5:5: 'multi' is not available in this environment",
            "line 6:18: 'SHELL' is not available in this environment",
        ]
    );
    // the first violation in document order is what the load-time rejection reports
    let program = parse(DEAD_BRANCH, "<memory>").unwrap();
    let first = &violations(&program, &set(&["multi"]), &set(&["SHELL"]))[0];
    assert_eq!(first, &Violation { name: "multi".to_string(), line: 5, col: 4 });
}

#[test]
fn clean_script_and_no_restrictions_return_empty() {
    let script = "PRINT(LEN([1, 2, 3]))\n";
    assert!(validate(script, &[], &[]).is_empty()); // no restrictions
    assert!(validate(script, &["multi"], &["SHELL"]).is_empty()); // restrictions, clean script
}

#[test]
fn covers_all_six_hideable_keywords() {
    let script = r#"function w() do
    return 1
end
if true then PRINT(1) end
loop i in [1] do PRINT(i) end
debug
multi r do
    thread : w()
end
"#;
    assert_eq!(
        validate(script, &["if", "loop", "function", "multi", "thread", "debug"], &[]),
        vec![
            "line 1:1: 'function' is not available in this environment",
            "line 4:1: 'if' is not available in this environment",
            "line 5:1: 'loop' is not available in this environment",
            "line 6:1: 'debug' is not available in this environment",
            "line 7:1: 'multi' is not available in this environment",
            "line 8:5: 'thread' is not available in this environment",
        ]
    );
}

#[test]
fn hiding_if_reports_an_elseif_chain_once() {
    let script = "x = 2\nif x == 1 then PRINT(1)\nelseif x == 2 then PRINT(2)\nelse PRINT(3)\nend\n";
    assert_eq!(validate(script, &["if"], &[]), vec!["line 2:1: 'if' is not available in this environment"]);
}

#[test]
fn reports_every_call_site_of_an_ignored_function() {
    let script = "SHELL(\"a\")\nx = 1\nSHELL(\"b\")\n";
    assert_eq!(
        validate(script, &[], &["SHELL"]),
        vec![
            "line 1:1: 'SHELL' is not available in this environment",
            "line 3:1: 'SHELL' is not available in this environment",
        ]
    );
}

/// Every construct and nested call in document (parse-tree pre-order) order; aliased calls at
/// the name token; calls inside `$(...)` keys, limits, monitors and lvalues.
#[test]
fn extra_document_order_and_positions() {
    let script = "x = m::SHELL(ENV(\"a\"))\nmulti r limit LEN(SHELL()) do\n  thread k: SHELL(1)\n  thread $(ENV(\"k\")): f(SHELL(2))\nmonitor 10\n  debug\n  if a then loop b do end end\nend\nfunction f(p) do return ENV(p) end\na.$(SHELL(3)).b = ENV(4)\n";
    let expected: Vec<String> = [
        "1:8: 'SHELL'",
        "1:14: 'ENV'",
        "2:1: 'multi'",
        "2:19: 'SHELL'",
        "3:3: 'thread'",
        "3:13: 'SHELL'",
        "4:3: 'thread'",
        "4:12: 'ENV'",
        "4:25: 'SHELL'",
        "6:3: 'debug'",
        "7:3: 'if'",
        "7:13: 'loop'",
        "9:1: 'function'",
        "9:25: 'ENV'",
        "10:5: 'SHELL'",
        "10:19: 'ENV'",
    ]
    .iter()
    .map(|v| format!("line {v} is not available in this environment"))
    .collect();
    assert_eq!(validate(script, &["if", "loop", "thread", "multi", "debug", "function"], &["SHELL", "ENV"]), expected);
}

/// A report never stops the descent: nested `if`s inside a reported `if` are reported too.
#[test]
fn extra_nested_constructs_are_reported() {
    let script = "if a then if b then x = 1 elseif c then if d then end end end";
    assert_eq!(
        validate(script, &["if"], &[]),
        vec![
            "line 1:1: 'if' is not available in this environment",
            "line 1:11: 'if' is not available in this environment",
            "line 1:41: 'if' is not available in this environment",
        ]
    );
}

#[test]
fn extra_calls_in_every_expression_position() {
    let script = "x = [F(1)..F(2), F(3)]\ny = {\"k\": F(4)}\nz = not F(5) or -F(6) and (F(7)).x\nreturn F(8)\n";
    let expected: Vec<String> = ["1:6", "1:12", "1:18", "2:11", "3:9", "3:18", "3:28", "4:8"]
        .iter()
        .map(|p| format!("line {p}: 'F' is not available in this environment"))
        .collect();
    assert_eq!(validate(script, &[], &["F"]), expected);
}

#[test]
fn extra_all_loop_forms_and_threads() {
    let script = "loop i in [1] do PRINT(i) end\nloop k, v in {} infinite do end\nloop a < 1 do end\n";
    assert_eq!(
        validate(script, &["loop"], &["PRINT"]),
        vec![
            "line 1:1: 'loop' is not available in this environment",
            "line 1:18: 'PRINT' is not available in this environment",
            "line 2:1: 'loop' is not available in this environment",
            "line 3:1: 'loop' is not available in this environment",
        ]
    );
    assert_eq!(
        validate("thread : f()\nthread 1: m::f()\n", &["thread"], &["f"]),
        vec![
            "line 1:1: 'thread' is not available in this environment",
            "line 1:10: 'f' is not available in this environment",
            "line 2:1: 'thread' is not available in this environment",
            "line 2:14: 'f' is not available in this environment",
        ]
    );
}

/// Spec v0.37.0: `on` and `otherwise` cannot be hidden, but what a handler or a fallback holds is
/// scanned like any code, in document order — a fallback's value, a chained clause, a fallback
/// `return`'s value and a block, after the expression the clause ends.
#[test]
fn extra_handlers_and_fallbacks_are_scanned() {
    let script = "onerror e do\n  if a then SHELL(1) end\n  debug\n  x = ENV(2) otherwise SHELL(3)\nend\n\
                  y = SHELL(4) otherwise e do\n  loop b do ENV(5) end\n  continue\nend\n\
                  z.$(ENV(6)) = SHELL(7) otherwise ENV(8) otherwise return SHELL(9) otherwise do\n\
                  \x20 thread k: ENV(10)\nend\n\
                  function f(r) do\n  return SHELL(11) otherwise return ENV(12)\nend\n\
                  SHELL(13) otherwise ENV(14)\nENV(15) otherwise break\n\
                  SHELL(16) otherwise e do multi do monitor 5 debug end end\n";
    let expected: Vec<String> = [
        "2:3: 'if'",
        "2:13: 'SHELL'",
        "3:3: 'debug'",
        "4:7: 'ENV'",
        "4:24: 'SHELL'",
        "6:5: 'SHELL'",
        "7:3: 'loop'",
        "7:13: 'ENV'",
        "10:5: 'ENV'",
        "10:15: 'SHELL'",
        "10:34: 'ENV'",
        "10:58: 'SHELL'",
        "11:3: 'thread'",
        "11:13: 'ENV'",
        "13:1: 'function'",
        "14:10: 'SHELL'",
        "14:37: 'ENV'",
        "16:1: 'SHELL'",
        "16:21: 'ENV'",
        "17:1: 'ENV'",
        "18:1: 'SHELL'",
        "18:26: 'multi'",
        "18:45: 'debug'",
    ]
    .iter()
    .map(|v| format!("line {v} is not available in this environment"))
    .collect();
    assert_eq!(validate(script, &["if", "loop", "thread", "multi", "debug", "function"], &["SHELL", "ENV"]), expected);
    // `onerror`, `onstop` and `otherwise` themselves are never violations (spec v0.40.0)
    let plain = "onerror e do end\nfunction f() do onstop s do end end\nx = a otherwise b";
    let hidden = ["onerror", "onstop", "otherwise", "on", "error"];
    assert!(validate(plain, &hidden, &["onerror", "onstop", "otherwise"]).is_empty());
}
