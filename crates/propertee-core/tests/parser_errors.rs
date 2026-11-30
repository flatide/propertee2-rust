//! Syntax errors: the FIRST error of the reference ANTLR parser (Java `Parsing`'s throwing
//! listener) — `syntax error at L:C - <detail>`, its position and whether the offending token is
//! EOF (the REPL keeps reading lines then). The message counts the column from 1 (spec v0.37.0);
//! the position keeps ANTLR's count from 0. Expected values were produced by `propertee2.jar`
//! (`tools/ast/AstDump.java`). Ports `EngineSessionTest.syntaxExceptionReportsEofForIncompleteInput`
//! and `ReplTest.loadReportsASyntaxErrorButKeepsTheTarget`'s `syntax error at 2:5`, plus a bulk
//! comparison against stored reference results (`tests/parser_reference/*.bundle|.expected`).

use propertee_core::parser::dump::{reference_format, to_string_tree};
use propertee_core::parser::load_checks::first_violation;
use propertee_core::parser::validate::violations;
use propertee_core::parser::{parse, MAX_RULE_DEPTH};
use propertee_core::SyntaxError;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn err(src: &str) -> SyntaxError {
    match parse(src, "<memory>") {
        Ok(_) => panic!("expected a syntax error for {src:?}"),
        Err(e) => e,
    }
}

/// Java `EngineSessionTest.syntaxExceptionReportsEofForIncompleteInput`.
#[test]
fn syntax_exception_reports_eof_for_incomplete_input() {
    assert!(err("if x then\n").at_eof); // unclosed block: continuation signal
    assert!(err("x = \n").at_eof); // dangling operator
    let hard = err("x = )\n"); // definite error mid-input
    assert!(!hard.at_eof);
}

/// Java `ReplTest.loadReportsASyntaxErrorButKeepsTheTarget` (`propertee2: <file>: syntax error at 2:5…`):
/// the `)` is the fifth character of line 2, and column 4 for ANTLR.
#[test]
fn load_reports_a_syntax_error_at_2_5() {
    let e = err("PRINT(\"ran\")\nx = )\n");
    assert!(e.message.starts_with("syntax error at 2:5"), "{}", e.message);
    assert_eq!((e.line, e.col, e.at_eof), (2, 4, false));
}

const EXPR: &str = "{'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}";
const STMT_OR_EOF: &str = "{<EOF>, '(', '-', '{', '[', 'if', 'loop', 'break', 'continue', 'function', 'thread', \
                           'return', 'not', 'true', 'false', 'null', 'multi', 'debug', 'onerror', 'onstop', '::', \
                           ID, INTEGER, STRING}";
/// The start of a script: an import, a statement or the end.
const START: &str = "{<EOF>, '(', '-', '{', '[', 'if', 'loop', 'break', 'continue', 'function', 'thread', 'return', \
                     'not', 'true', 'false', 'null', 'multi', 'debug', 'import', 'onerror', 'onstop', '::', ID, \
                     INTEGER, STRING}";
/// What may follow `otherwise` (spec v0.37.0): a value, a block, `break`, `continue` or `return`.
const FALLBACK: &str = "{'(', '-', '{', '[', 'do', 'break', 'continue', 'return', 'not', 'true', 'false', 'null', \
                        '::', ID, INTEGER, STRING}";

/// (source, line, col, at_eof, detail) — all from the reference parser; `col` is ANTLR's, from 0.
fn cases() -> Vec<(&'static str, i32, i32, bool, String)> {
    let s = |x: &str| x.to_string();
    vec![
        // incomplete input: the offending token is EOF
        ("if x then\n", 2, 0, true, s("mismatched input '<EOF>' expecting {'elseif', 'else', 'end'}")),
        ("x = \n", 2, 0, true, format!("mismatched input '<EOF>' expecting {EXPR}")),
        ("loop i in [1, 2] do\n", 2, 0, true, s("missing 'end' at '<EOF>'")),
        ("function f(a) do\n", 2, 0, true, s("missing 'end' at '<EOF>'")),
        ("multi r do\n", 2, 0, true, s("mismatched input '<EOF>' expecting {'end', 'monitor'}")),
        ("multi do\n  thread : f()\nmonitor 10\n", 4, 0, true, s("missing 'end' at '<EOF>'")),
        ("x = (1 +\n", 2, 0, true, format!("mismatched input '<EOF>' expecting {EXPR}")),
        ("f(1,\n", 2, 0, true, format!("mismatched input '<EOF>' expecting {EXPR}")),
        ("x = [1,\n", 2, 0, true, format!("mismatched input '<EOF>' expecting {EXPR}")),
        ("x = {\"a\":\n", 2, 0, true, format!("mismatched input '<EOF>' expecting {EXPR}")),
        ("x = a.\n", 2, 0, true, s("mismatched input '<EOF>' expecting {'$', ID, INTEGER, STRING}")),
        ("if a then\nelse\n", 3, 0, true, s("missing 'end' at '<EOF>'")),
        ("x = a and\n", 2, 0, true, format!("mismatched input '<EOF>' expecting {EXPR}")),
        ("loop x\n", 2, 0, true, s("no viable alternative at input 'loopx'")),
        ("import a\n", 2, 0, true, s("mismatched input '<EOF>' expecting {'.', 'as'}")),
        ("x = a.$\n", 2, 0, true, s("no viable alternative at input '$'")),
        ("x = 1.\n", 2, 0, true, s("mismatched input '<EOF>' expecting {'$', ID, INTEGER, STRING}")),
        // lexer errors never count as EOF (no offending token), even an unterminated string
        ("x = \"abc\n", 1, 4, false, s("token recognition error at: '\"abc\\n'")),
        ("x = 1 @\n", 1, 6, false, s("token recognition error at: '@'")),
        ("x = !a\n", 1, 4, false, s("token recognition error at: '!a'")),
        ("x = 1 ! 2\n", 1, 6, false, s("token recognition error at: '! '")),
        ("x = café\n", 1, 7, false, s("token recognition error at: 'é'")),
        ("\u{feff}x = 1\n", 1, 0, false, s("token recognition error at: '\u{feff}'")),
        // an unclosed block comment lexes as '/' '*'
        ("x = /* unclosed\n", 1, 4, false, format!("mismatched input '/' expecting {EXPR}")),
        // parser errors
        ("x = )\n", 1, 4, false, format!("mismatched input ')' expecting {EXPR}")),
        ("x = 1 ) @\n", 1, 6, false, format!("extraneous input ')' expecting {STMT_OR_EOF}")),
        ("end\n", 1, 0, false, format!("extraneous input 'end' expecting {START}")),
        ("x.if = 1\n", 1, 2, false, s("no viable alternative at input 'x.if'")),
        ("f() = 1\n", 1, 4, false, format!("extraneous input '=' expecting {STMT_OR_EOF}")),
        ("x + 1 = 2\n", 1, 6, false, format!("extraneous input '=' expecting {STMT_OR_EOF}")),
        ("{a: 1}\n", 1, 1, false, s("mismatched input 'a' expecting {'}', INTEGER, STRING}")),
        ("{\"a\" 1}\n", 1, 5, false, s("missing ':' at '1'")),
        ("f(1,)\n", 1, 4, false, format!("mismatched input ')' expecting {EXPR}")),
        ("x = if\n", 1, 4, false, format!("mismatched input 'if' expecting {EXPR}")),
        ("1 2 3 )\n", 1, 6, false, format!("extraneous input ')' expecting {STMT_OR_EOF}")),
        ("loop do end\n", 1, 5, false, s("no viable alternative at input 'loopdo'")),
        ("thread k f()\n", 1, 9, false, s("missing ':' at 'f'")),
        ("function f(a,) do end\n", 1, 13, false, s("missing ID at ')'")),
        ("import a.b. as c\n", 1, 12, false, s("missing INTEGER at 'as'")),
        ("x = 1\nimport a as b\n", 2, 0, false, format!("extraneous input 'import' expecting {STMT_OR_EOF}")),
        ("if x then x = 1 end end\n", 1, 20, false, format!("extraneous input 'end' expecting {STMT_OR_EOF}")),
        // spec v0.37.0 — incomplete input: an open fallback, block or handler
        ("x = a otherwise\n", 2, 0, true, format!("mismatched input '<EOF>' expecting {FALLBACK}")),
        ("x = a otherwise b otherwise\n", 2, 0, true, format!("mismatched input '<EOF>' expecting {FALLBACK}")),
        ("x = a otherwise do\n", 2, 0, true, s("missing 'end' at '<EOF>'")),
        ("x = a otherwise err do\n  PRINT(err)\n", 3, 0, true, s("missing 'end' at '<EOF>'")),
        ("x = a otherwise return (\n", 2, 0, true, format!("mismatched input '<EOF>' expecting {EXPR}")),
        // spec v0.40.0: `onerror` and `onstop` take a name or none, then `do`
        ("onerror\n", 2, 0, true, s("mismatched input '<EOF>' expecting {'do', ID}")),
        ("onerror e\n", 2, 0, true, s("mismatched input '<EOF>' expecting 'do'")),
        ("onerror do\n", 2, 0, true, s("missing 'end' at '<EOF>'")),
        ("onerror e do\n  PRINT(1)\n", 3, 0, true, s("missing 'end' at '<EOF>'")),
        ("onstop\n", 2, 0, true, s("mismatched input '<EOF>' expecting {'do', ID}")),
        ("onstop how\n", 2, 0, true, s("mismatched input '<EOF>' expecting 'do'")),
        ("onstop do\n", 2, 0, true, s("missing 'end' at '<EOF>'")),
        // `otherwise` ends a statement and never stands inside an expression
        ("PRINT(f() otherwise 0)\n", 1, 10, false, s("missing ')' at 'otherwise'")),
        ("x = (a otherwise b)\n", 1, 7, false, s("missing ')' at 'otherwise'")),
        ("loop a otherwise b do end\n", 1, 7, false, s("no viable alternative at input 'loopaotherwise'")),
        ("thread k: f() otherwise 1\n", 1, 14, false, format!("extraneous input 'otherwise' expecting {STMT_OR_EOF}")),
        ("break otherwise 1\n", 1, 6, false, format!("extraneous input 'otherwise' expecting {STMT_OR_EOF}")),
        ("return otherwise 1\n", 1, 7, false, format!("extraneous input 'otherwise' expecting {STMT_OR_EOF}")),
        // the fallback: a value, a block (after at most one name), `break`, `continue` or `return`
        ("x = a otherwise otherwise b\n", 1, 16, false, format!("extraneous input 'otherwise' expecting {FALLBACK}")),
        ("x = a otherwise debug\n", 1, 16, false, format!("mismatched input 'debug' expecting {FALLBACK}")),
        ("x = a otherwise if\n", 1, 16, false, format!("mismatched input 'if' expecting {FALLBACK}")),
        ("x = a otherwise 1 do end\n", 1, 18, false, format!("extraneous input 'do' expecting {STMT_OR_EOF}")),
        ("x = a otherwise e e do end\n", 1, 20, false, format!("extraneous input 'do' expecting {STMT_OR_EOF}")),
        ("x = a otherwise do end end\n", 1, 23, false, format!("extraneous input 'end' expecting {STMT_OR_EOF}")),
        ("x = a otherwise return )\n", 1, 23, false, format!("extraneous input ')' expecting {STMT_OR_EOF}")),
        // the handler's shape (its place is checked at load); the two-word forms of v0.37.0–v0.39.0
        // are `on` and the word as two statements, and then a stray `do`
        ("onerror 1 do end\n", 1, 8, false, s("extraneous input '1' expecting {'do', ID}")),
        ("onerror e f do end\n", 1, 10, false, s("extraneous input 'f' expecting 'do'")),
        ("onerror e end\n", 1, 10, false, s("missing 'do' at 'end'")),
        ("onerror e.x do end\n", 1, 9, false, s("mismatched input '.' expecting 'do'")),
        ("onstop s() do end\n", 1, 8, false, s("missing 'do' at '('")),
        ("on error do end\n", 1, 9, false, format!("extraneous input 'do' expecting {STMT_OR_EOF}")),
        ("on stop do end\n", 1, 8, false, format!("extraneous input 'do' expecting {STMT_OR_EOF}")),
        ("on test do\nend\n", 1, 8, false, format!("extraneous input 'do' expecting {STMT_OR_EOF}")),
        ("function f() do\n    on stop do\n    end\nend\n", 2, 12, false, s("extraneous input 'do' expecting 'end'")),
        // `onerror`, `onstop` and `otherwise` are reserved words; `on` is a name again (v0.40.0)
        ("x = onerror\n", 1, 4, false, format!("mismatched input 'onerror' expecting {EXPR}")),
        ("onerror = 1\n", 1, 8, false, s("mismatched input '=' expecting {'do', ID}")),
        ("otherwise = 1\n", 1, 0, false, format!("mismatched input 'otherwise' expecting {START}")),
        ("x = a.otherwise\n", 1, 6, false, s("mismatched input 'otherwise' expecting {'$', ID, INTEGER, STRING}")),
        ("x = a.onstop\n", 1, 6, false, s("mismatched input 'onstop' expecting {'$', ID, INTEGER, STRING}")),
        ("function onstop() do end\n", 1, 9, false, s("mismatched input 'onstop' expecting ID")),
        ("import a as onerror\n", 1, 12, false, s("missing ID at 'onerror'")),
        ("thread onerror: f()\n", 1, 7, false, s("extraneous input 'onerror' expecting {':', '$', ID, INTEGER, STRING}")),
    ]
}

#[test]
fn representative_errors_match_the_reference() {
    for (src, line, col, at_eof, detail) in cases() {
        let e = err(src);
        assert_eq!(e.message, format!("syntax error at {line}:{} - {detail}", col + 1), "message for {src:?}");
        assert_eq!((e.line, e.col, e.at_eof), (line, col, at_eof), "position/EOF for {src:?}");
        assert_eq!(e.source_id, "<memory>");
    }
}

/// ALL(*) picks the exit branch where the greedy choice dies right after: a bare `return`
/// followed by an assignment, not `return x` + `= 1`.
#[test]
fn greedy_choices_that_die_take_the_exit() {
    assert!(parse("return\nx = 1\n", "<memory>").is_ok());
    assert!(parse("return x = 1\n", "<memory>").is_ok());
    assert!(parse("return\n", "<memory>").is_ok());
    assert!(parse("x = a ::b\n", "<memory>").is_ok()); // `a` then the statement `::b`
}

/// The same choices after `otherwise` (spec v0.37.0; trees from the reference parser): a fallback
/// `return` takes the next expression as its value unless that dies, a name before `do` is the
/// block's and not a value, and a clause belongs to the nearest fallback.
#[test]
fn fallback_choices_match_the_reference() {
    let tree = |src: &str| to_string_tree(&parse(src, "<memory>").expect("parses"));
    let x = "(root (statement (assignment (lvalue x) = (expression (atom a))) (otherwiseClause otherwise";
    let y = "(statement (assignment (lvalue y) = (expression (atom 1))))";
    // a bare `return`, then an assignment — on the next line or on the same one
    assert_eq!(tree("x = a otherwise return\ny = 1"), format!("{x} (fallback return))) {y} <EOF>)"));
    assert_eq!(tree("x = a otherwise return y = 1"), format!("{x} (fallback return))) {y} <EOF>)"));
    // … but a value across the line break (the load-time check refuses it, not the grammar)
    assert_eq!(
        tree("x = a otherwise return\ny"),
        format!("{x} (fallback return (expression (atom y))))) <EOF>)")
    );
    // `name do … end` is a block, also across lines; a value is followed by the next statement
    assert_eq!(tree("x = a otherwise b do end"), format!("{x} (fallback b do block end))) <EOF>)"));
    assert_eq!(tree("x = a otherwise y\n do end"), format!("{x} (fallback y do block end))) <EOF>)"));
    assert_eq!(tree("x = a otherwise b y = 1"), format!("{x} (fallback (expression (atom b))))) {y} <EOF>)"));
    // a call across lines is still a call
    assert_eq!(
        tree("x = a otherwise f\n(1)"),
        format!("{x} (fallback (expression (atom (functionCall f ( (expression (atom 1)) ))))))) <EOF>)")
    );
    // chains nest to the right: the second clause is the first fallback's
    assert_eq!(
        tree("x = a otherwise b otherwise c do end"),
        format!("{x} (fallback (expression (atom b)) (otherwiseClause otherwise (fallback c do block end))))) <EOF>)")
    );
    assert_eq!(
        tree("return a otherwise return\ny = 1"),
        format!(
            "(root (statement (flowControl return (expression (atom a)) \
             (otherwiseClause otherwise (fallback return)))) {y} <EOF>)"
        )
    );
    // a block ends its statement: nothing chains after `end`
    let e = err("x = a otherwise e do end otherwise 2");
    assert_eq!((e.line, e.col), (1, 25));
    assert_eq!(e.message, format!("syntax error at 1:26 - extraneous input 'otherwise' expecting {STMT_OR_EOF}"));
}

/// `SyntaxError::source_id` is ANTLR's source name (`<unknown>` for an empty id).
#[test]
fn source_name() {
    assert_eq!(parse("x = )", "").unwrap_err().source_id, "<unknown>");
    assert_eq!(parse("x = )", "  ").unwrap_err().source_id, "  ");
    assert_eq!(parse("x = )", "lib/m.tee").unwrap_err().source_id, "lib/m.tee");
    assert_eq!(parse("@", "lib/m.tee").unwrap_err().source_id, "lib/m.tee");
}

/// Nesting beyond [`MAX_RULE_DEPTH`] is a syntax error (Java overflows its stack instead).
#[test]
fn deep_nesting_is_rejected_not_overflowed() {
    let ok = format!("x = {}1{}\n", "(".repeat(MAX_RULE_DEPTH / 2 - 3), ")".repeat(MAX_RULE_DEPTH / 2 - 3));
    assert!(parse(&ok, "<memory>").is_ok());
    let deep = format!("x = {}1{}\n", "(".repeat(MAX_RULE_DEPTH), ")".repeat(MAX_RULE_DEPTH));
    let e = parse(&deep, "<memory>").unwrap_err();
    assert!(e.message.contains("nested too deeply"), "{}", e.message);
    assert!(!e.at_eof);
    // a lookahead far deeper than the limit must not overflow the predictor either
    let lookahead = format!("return {}1\nx = 1\n", "- ".repeat(20 * MAX_RULE_DEPTH));
    assert!(parse(&lookahead, "<memory>").unwrap_err().message.contains("nested too deeply"));
}

/// Operator and member chains nest the AST too (`a + b + c` is `(a + b) + c`): the parser loops,
/// but dropping, validating or evaluating the tree recurses once per operator. Every chain
/// counts against the same limit, so no tree deeper than [`MAX_RULE_DEPTH`] (+1) is ever built —
/// before this, 20,000 `+` (an 80 KB line) aborted the process with a stack overflow when the
/// tree was dropped on a 2 MB thread. Java parses such chains and overflows its stack when it
/// evaluates one of roughly 5,000 terms.
#[test]
fn long_operator_chains_are_bounded_like_nesting() {
    let chain = |op: &str, n: usize| format!("x = {}\n", vec!["a"; n].join(op));
    // statement + assignment + expression rule levels, then one level per operator
    let longest = MAX_RULE_DEPTH - 2;
    // (no statement-level `-` chain: each of its decisions looks ahead to the end of the
    // statement, see tools/ast/README.md)
    for op in [" + ", " * ", " % ", " == ", " and ", " or "] {
        assert!(parse(&chain(op, longest), "<memory>").is_ok(), "{op} chain of {longest}");
        let e = parse(&chain(op, longest + 1), "<memory>").unwrap_err();
        let col = 4 + longest + (longest - 1) * op.len() + 1; // the operator that nests too deeply
        let message = format!("syntax error at 1:{} - input is nested too deeply (more than 400 levels)", col + 1);
        assert_eq!((e.line, e.col, e.at_eof, e.message.clone()), (1, col as i32, false, message), "{op} chain");
    }
    // the deepest accepted trees can be walked and dropped on a 2 MB test thread (debug build)
    let deepest = parse(&format!("x = {}a{}\n", "(a.$(a).b + ".repeat(130), ")".repeat(130)), "<memory>");
    for program in [parse(&chain(" + ", longest), "<memory>"), deepest] {
        let program = program.expect("within the limit");
        let ignored = ["a".to_string()].into_iter().collect();
        assert!(violations(&program, &Default::default(), &ignored).is_empty());
        assert!(to_string_tree(&program).starts_with("(root (statement (assignment"));
    }
    let members = |n: usize| format!("x = a{}\n", ".b".repeat(n));
    assert!(parse(&members(longest - 1), "<memory>").is_ok());
    assert!(parse(&members(longest), "<memory>").unwrap_err().message.contains("nested too deeply"));
    let lvalue = |n: usize| format!("a{} = 1\n", ".b".repeat(n));
    assert!(parse(&lvalue(longest - 1), "<memory>").is_ok());
    assert!(parse(&lvalue(longest), "<memory>").unwrap_err().message.contains("nested too deeply"));
    // nesting and chains add up: chains inside parentheses get the remaining budget
    let nested = format!("x = {}{}{}\n", "(".repeat(100), vec!["a"; longest - 200].join(" + "), ")".repeat(100));
    assert!(parse(&nested, "<memory>").is_ok());
    let nested = format!("x = {}{}{}\n", "(".repeat(100), vec!["a"; longest - 199].join(" + "), ")".repeat(100));
    assert!(parse(&nested, "<memory>").unwrap_err().message.contains("nested too deeply"));
    // chains whose operands nest: `a + (b + (c + …))` stays within the limit as well
    let mut right = String::from("a");
    for _ in 0..60 {
        right = format!("a + a + a + ({right})");
    }
    assert!(parse(&format!("x = {right}\n"), "<memory>").is_ok());
    // a huge chain is rejected without building (or dropping) a deep tree
    let huge = chain(" + ", 200_000);
    assert!(parse(&huge, "<memory>").unwrap_err().message.contains("nested too deeply"));
    let huge = format!("{} )\n", chain(" + ", 200_000).trim_end());
    assert!(parse(&huge, "<memory>").unwrap_err().message.contains("nested too deeply"));
}

/// `otherwise` chains, fallback blocks and handlers nest rule invocations (two, four and three
/// levels each), so [`MAX_RULE_DEPTH`] bounds them like any nesting, and the deepest accepted
/// trees can be dumped, scanned, checked and dropped on a 2 MB test thread (debug build).
/// (No chain of `otherwise return x` at the limit: each `return` in it is predicted with
/// full-context lookahead to the end of the chain, see tools/ast/README.md.)
#[test]
fn otherwise_and_handlers_are_bounded_like_nesting() {
    let chain = |n: usize| format!("x = a{}\n", " otherwise a".repeat(n));
    let blocks = |n: usize| format!("{}x = 1\n{}", "x = a otherwise e do\n".repeat(n), "end\n".repeat(n));
    let handlers = |n: usize| format!("{}x = 1\n{}", "onerror do\n".repeat(n), "end\n".repeat(n));
    let ignored = ["a".to_string()].into_iter().collect();
    for (name, src, limit) in [
        ("chain", &chain as &dyn Fn(usize) -> String, (MAX_RULE_DEPTH - 3) / 2),
        ("blocks", &blocks, (MAX_RULE_DEPTH - 4) / 4),
        ("handlers", &handlers, (MAX_RULE_DEPTH - 4) / 3),
    ] {
        let program = parse(&src(limit), "<memory>").unwrap_or_else(|e| panic!("{name} of {limit}: {}", e.message));
        assert!(violations(&program, &Default::default(), &ignored).is_empty());
        assert!(to_string_tree(&program).starts_with("(root (statement ("));
        // every nested handler is out of place; nothing else in these is refused
        assert_eq!(first_violation(&program).is_some(), name == "handlers", "{name}");
        drop(program);
        let e = parse(&src(limit + 1), "<memory>").unwrap_err();
        assert!(e.message.contains("nested too deeply"), "{name} of {}: {}", limit + 1, e.message);
        assert!(!e.at_eof);
    }
    // the chain is rejected at the value that would nest too deeply: the last `a`
    let src = chain(199);
    let e = parse(&src, "<memory>").unwrap_err();
    assert_eq!((e.line, e.col as usize), (1, src.len() - 2));
}

fn reference_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("parser_reference")
}

/// Every input of a stored bundle produces the stored reference result (`pos` lines omitted): the
/// tree and the load-time verdicts under the restrictions the references were produced with
/// (`AstDump --checks loop,multi,debug g,h,LEN,SHELL`), or the syntax error.
fn check_bundle(name: &str) {
    let set = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<HashSet<String>>();
    let (hidden, ignored) = (set(&["loop", "multi", "debug"]), set(&["g", "h", "LEN", "SHELL"]));
    let bundle = std::fs::read(reference_dir().join(format!("{name}.bundle"))).expect("read bundle");
    let expected = std::fs::read_to_string(reference_dir().join(format!("{name}.expected"))).expect("read expected");
    let mut actual = String::new();
    let mut i = 0;
    while i < bundle.len() {
        let nl = i + bundle[i..].iter().position(|&b| b == b'\n').expect("header");
        let header = std::str::from_utf8(&bundle[i..nl]).expect("utf-8 header");
        let (id, len) = header[3..].rsplit_once(' ').expect("header shape");
        let len: usize = len.parse().expect("length");
        let src = std::str::from_utf8(&bundle[nl + 1..nl + 1 + len]).expect("utf-8 input");
        i = nl + 1 + len + 1;
        actual.push_str(&format!("== {id}\n"));
        let result = reference_format(src, "<memory>", false, Some((&hidden, &ignored)));
        for line in result.lines().filter(|l| !l.starts_with("pos")) {
            actual.push_str(line);
            actual.push('\n');
        }
    }
    if actual != expected {
        let a: Vec<&str> = actual.lines().collect();
        let e: Vec<&str> = expected.lines().collect();
        let first = a.iter().zip(&e).position(|(x, y)| x != y).unwrap_or(a.len().min(e.len()));
        panic!(
            "{name}: first difference at line {}:\n  rust: {:?}\n  java: {:?}",
            first + 1,
            a.get(first),
            e.get(first)
        );
    }
}

/// Hand-written tricky and broken inputs (`tools/ast/gen_corpus.py`: TRICKY, every keyword in odd
/// places, the spec v0.37.0 constructs and what the load-time checks decide on).
#[test]
fn tricky_inputs_match_the_reference() {
    check_bundle("tricky");
}

/// A fixed sample of random programs that parse (`gen_corpus.py --stored`): their trees, and what
/// the load-time checks and the restriction scan make of them.
#[test]
fn random_programs_match_the_reference() {
    check_bundle("programs");
}

/// Character-level fuzz (comments, quotes, escapes, `!`, astral characters, CR line ends).
#[test]
fn char_fuzz_matches_the_reference() {
    check_bundle("charfuzz");
}

/// A fixed sample of the extended corpus (`gen_corpus.py --adversarial-sample`): token soup,
/// multi-edit mutations, valid prefixes followed by soup, control/BOM/separator/astral
/// characters, exhaustive token triples, and every nesting construct just within
/// [`MAX_RULE_DEPTH`] — parsing, or failing at the deepest point so that error recovery and
/// prediction look through the whole context (no stack overflow on a 2 MB test thread).
#[test]
fn adversarial_inputs_match_the_reference() {
    check_bundle("adversarial");
}

/// The parser facts behind the REPL's continuation rule (Java `ReplTest`
/// `unclosedBlockContinuesUntilEnd`, `blankLineAbandonsAnUnfinishedInput`,
/// `definiteSyntaxErrorReportsWithoutContinuation`) and the debugger's `frame.eval("if then")`
/// (Java `DebugHandlerTest`): incomplete input fails AT EOF, a definite error does not.
#[test]
fn repl_continuation_signals() {
    assert!(err("function f(n) do\n").at_eof);
    assert!(err("function f(n) do\n    return n * 2\n").at_eof);
    assert!(parse("function f(n) do\n    return n * 2\nend\n", "<memory>").is_ok());
    assert!(err("if true then\n\n").at_eof);
    assert!(parse("x = (1 +\n2)\n", "<memory>").is_ok());
    assert!(!err("x = )\n").at_eof);
    let e = err("if then");
    assert_eq!((e.line, e.col, e.at_eof), (1, 3, false));
    assert_eq!(e.message, format!("syntax error at 1:4 - mismatched input 'then' expecting {EXPR}"));
    // spec v0.37.0: an open fallback block or handler continues, a stray `otherwise` does not
    assert!(err("x = READ_FILE(p) otherwise e do\n").at_eof);
    assert!(err("x = READ_FILE(p) otherwise e do\n    PRINT(e.message)\n").at_eof);
    assert!(parse("x = READ_FILE(p) otherwise e do\n    PRINT(e.message)\n    x = \"\"\nend\n", "<memory>").is_ok());
    assert!(err("onerror e do\n    PRINT(e.message)\n").at_eof);
    assert!(err("x = f() otherwise\n").at_eof);
    assert!(!err("otherwise 1\n").at_eof);
}
