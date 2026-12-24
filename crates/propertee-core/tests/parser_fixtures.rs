//! Java `ParseAllFixturesTest` (every conformance fixture and both `util/` modules lex and parse
//! with the vanilla grammar), plus the parse-tree diff against the reference ANTLR parser: for
//! each fixture the ANTLR-shaped dump — `Trees.toStringTree`, the pre-order positions of every
//! rule node, the load-time verdicts (Java `LoadChecks` and `Validator` under the restrictions
//! below) and the sequence of `adaptivePredict` decisions — must equal the dump of
//! `propertee2.jar` stored under `tests/parser_reference/fixtures/` (regenerate with
//! `tools/ast/AstDump.java`; see `tools/ast/README.md`).

use propertee_core::parser::dump::{positions, reference_format, to_string_tree};
use propertee_core::parser::parse;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The host restrictions the stored references were produced under
/// (`AstDump --checks loop,multi,debug g,h,LEN,SHELL`): hidden keywords, ignored functions.
fn restrictions() -> (HashSet<String>, HashSet<String>) {
    let set = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
    (set(&["loop", "multi", "debug"]), set(&["g", "h", "LEN", "SHELL"]))
}

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures")
}

fn reference_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("parser_reference").join("fixtures")
}

/// (reference name, fixture path) for every `*.tee` fixture and `util/*.tee`, `shop/*.tee` module.
fn fixture_files() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for (dir, prefix) in
        [(fixtures_dir(), ""), (fixtures_dir().join("util"), "util__"), (fixtures_dir().join("shop"), "shop__")]
    {
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("cannot list {}: {e}", dir.display()))
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tee"))
            .collect();
        names.sort();
        for n in names {
            out.push((format!("{prefix}{}", n.trim_end_matches(".tee")), dir.join(&n)));
        }
    }
    out
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_else(|e| panic!("cannot read {}: {e}", p.display()))
}

/// Java `ParseAllFixturesTest.parsesCleanly` (`Parsing.parse(source)`, id `<memory>`).
#[test]
fn parses_cleanly() {
    let mut failures = Vec::new();
    for (name, path) in fixture_files() {
        if let Err(e) = parse(&read(&path), "<memory>") {
            failures.push(format!("failed to parse {name}.tee: {}", e.message));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Java `ParseAllFixturesTest.corpusIsComplete`: 194 fixtures, each with its `.expected`.
#[test]
fn corpus_is_complete() {
    let files = fixture_files();
    let top: Vec<_> = files.iter().filter(|(n, _)| !n.contains("__")).collect();
    assert_eq!(top.len(), 194, "expected 194 fixtures");
    for (_, p) in &top {
        assert!(p.with_extension("expected").is_file(), "{} has no .expected", p.display());
    }
    assert_eq!(files.len() - top.len(), 6, "expected util/file.1.tee and util/file.2.tee, and four modules in shop/");
}

/// The dump of every fixture equals the stored dump of the ANTLR reference parser.
#[test]
fn dump_matches_antlr_reference() {
    let (hidden, ignored) = restrictions();
    let mut mismatches = Vec::new();
    for (name, path) in fixture_files() {
        let reference = reference_dir().join(format!("{name}.txt"));
        let expected = read(&reference);
        let actual = reference_format(&read(&path), "<memory>", true, Some((&hidden, &ignored)));
        if actual != expected {
            mismatches.push(name);
        }
    }
    assert!(mismatches.is_empty(), "dump differs from the ANTLR reference for: {mismatches:?}");
}

/// Every reference dump has its fixture (no stale references).
#[test]
fn references_have_fixtures() {
    let names: Vec<String> = fixture_files().into_iter().map(|(n, _)| n).collect();
    for e in std::fs::read_dir(reference_dir()).expect("list references").filter_map(|e| e.ok()) {
        let file = e.file_name().to_string_lossy().into_owned();
        let stem = file.trim_end_matches(".txt").to_string();
        assert!(names.contains(&stem), "stale reference {file}");
    }
}

/// `to_string_tree` / `positions` are the `tree` / `pos` lines of the reference format.
#[test]
fn tree_and_positions_api() {
    let program = parse("x = 1 + 2\n", "<memory>").expect("parses");
    assert_eq!(
        to_string_tree(&program),
        "(root (statement (assignment (lvalue x) = (expression (expression (atom 1)) + (expression (atom 2))))) <EOF>)"
    );
    assert_eq!(
        positions(&program),
        "root@1:0[0,10) statement@1:0[0,9) assignment@1:0[0,9) lvalue@1:0[0,1) expression@1:4[4,9) \
         expression@1:4[4,5) atom@1:4[4,5) expression@1:8[8,9) atom@1:8[8,9)"
    );
}

/// Imported modules keep their source id; blank and `<unknown>` ids become `<memory>`.
#[test]
fn module_source_ids() {
    let src = read(&fixtures_dir().join("util").join("file.1.tee"));
    assert_eq!(parse(&src, "util/file.1.tee").expect("parses").file.id, "util/file.1.tee");
    assert_eq!(parse(&src, "").expect("parses").file.id, "<memory>");
    assert_eq!(parse(&src, " ").expect("parses").file.id, "<memory>");
    assert_eq!(parse(&src, "<unknown>").expect("parses").file.id, "<memory>");
    assert_eq!(parse(&src, "<unknown>").expect("parses").file.text, src);
}

/// The tree is plain shared data: workers and monitors run function bodies on other tasks.
#[test]
fn program_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync + 'static>() {}
    assert_send_sync::<propertee_core::ast::Program>();
    assert_send_sync::<propertee_core::SyntaxError>();
}
