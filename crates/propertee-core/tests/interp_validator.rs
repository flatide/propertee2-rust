//! Java `interp/ValidatorTest` (Engine.validate parts; ProperTee issue #9): the static pass reports
//! forbidden constructs in untaken branches too, with the runtime's message and position; running
//! such a script is refused at load (spec v0.14.0).

use propertee_core::value::Obj;
use propertee_core::Engine;

const DEAD_BRANCH: &str = "mode = \"safe\"\nif mode == \"safe\" then\n    PRINT(\"ok\")\nelse\n    multi r do\n        thread : SHELL(\"rm -rf /\")\n    end\nend\n";

#[test]
fn reports_forbidden_constructs_in_untaken_branches() {
    let mut e = Engine::new();
    e.set_hidden_keywords(["multi"]).set_ignored_functions(["SHELL"]);
    assert_eq!(
        e.validate(DEAD_BRANCH).unwrap(),
        vec![
            "line 5:5: 'multi' is not available in this environment".to_string(),
            "line 6:18: 'SHELL' is not available in this environment".to_string(),
        ]
    );
    // the run is refused at load: the first violation in document order; "ok" never prints
    assert_eq!(
        e.run(DEAD_BRANCH, &Obj::new()).unwrap(),
        "Runtime error: Runtime Error at line 5:5: 'multi' is not available in this environment\n"
    );
}

#[test]
fn clean_script_and_no_restrictions_return_empty() {
    let script = "PRINT(LEN([1, 2, 3]))\n";
    assert!(Engine::new().validate(script).unwrap().is_empty());
    let mut e = Engine::new();
    e.set_hidden_keywords(["multi"]).set_ignored_functions(["SHELL"]);
    assert!(e.validate(script).unwrap().is_empty());
}

#[test]
fn covers_all_six_hideable_keywords() {
    let script = "function w() do\n    return 1\nend\nif true then PRINT(1) end\nloop i in [1] do PRINT(i) end\ndebug\nmulti r do\n    thread : w()\nend\n";
    let mut e = Engine::new();
    e.set_hidden_keywords(["if", "loop", "function", "multi", "thread", "debug"]);
    assert_eq!(
        e.validate(script).unwrap(),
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
    let mut e = Engine::new();
    e.set_hidden_keywords(["if"]);
    assert_eq!(e.validate(script).unwrap(), vec!["line 2:1: 'if' is not available in this environment"]);
}

#[test]
fn reports_every_call_site_of_an_ignored_function() {
    let mut e = Engine::new();
    e.set_ignored_functions(["SHELL"]);
    assert_eq!(
        e.validate("SHELL(\"a\")\nx = 1\nSHELL(\"b\")\n").unwrap(),
        vec![
            "line 1:1: 'SHELL' is not available in this environment",
            "line 3:1: 'SHELL' is not available in this environment",
        ]
    );
}

/// A syntax error is reported as such (Java throws `Parsing.SyntaxException`).
#[test]
fn syntax_errors_are_not_violations() {
    assert!(Engine::new().validate("x = )").is_err());
}
