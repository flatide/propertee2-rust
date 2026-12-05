//! `propertee2 --check` (Rust only; Java has no such option): read the script and do what a run
//! does before its first statement — parse, the load-time rules, the imports — then stop. Silent
//! with exit 0 when the script would run; otherwise exactly the run's error, on stderr, exit 1.
//! Skipped when the tests run against the reference (`PROPERTEE2_CMD`).

mod common;
use common::*;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// A script that would run is not run: nothing printed, no SHELL command, no file written; the
/// arguments after the script, `-p` and `--show-shell` change nothing.
#[test]
fn a_script_that_would_run_is_not_run() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("check-quiet");
    dir.write(
        "ok.tee",
        concat!(
            "PRINT(\"printed\")\n",
            "SHELL(\"touch shell-ran\")\n",
            "WRITE_FILE(\"written.txt\", \"x\")\n",
            "multi r do\n    thread a: SHELL(\"touch thread-ran\")\nend\n",
            "return 1 / 0\n",
        ),
    );
    let quiet = Run { code: 0, stdout: String::new(), stderr: String::new() };
    for list in [
        &["--check", "ok.tee"][..],
        &["--check", "ok.tee", "a", "-i", "--result-only"],
        &["--show-shell", "-p", r#"{"x": 1}"#, "--check", "ok.tee"],
    ] {
        assert_eq!(run(&dir.path, &args(list), b""), quiet, "{list:?}");
    }
    for file in ["shell-ran", "written.txt", "thread-ran"] {
        assert!(!dir.path.join(file).exists(), "{file} exists: the script ran");
    }
}

/// Each way a script is refused before it starts: `--check` gives the run's own error text on
/// stderr — the run prints it on stdout or stderr, and nothing else — with the same exit code.
#[test]
fn a_refused_script_gets_the_runs_error() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("check-refused");
    dir.write("syntax.tee", "PRINT(\"before\")\nx = (1 +\n");
    dir.write("load_rule.tee", "PRINT(\"before\")\nfunction f() do\n    return\n        1\nend\n");
    dir.write("loose_break.tee", "PRINT(\"before\")\nbreak\n");
    dir.write("on_error.tee", "PRINT(\"before\")\nonerror do\nend\n");
    dir.write("missing.tee", "import nowhere as n\nPRINT(\"before\")\n");
    dir.write("broken.tee", "import lib.broken as b\nPRINT(\"before\")\n");
    dir.write("nested.tee", "import lib.nested as n\nPRINT(\"before\")\n");
    dir.write("caps.tee", "import lib.caps as c\nPRINT(\"before\")\n");
    dir.write("lib/broken.tee", "function f() do\n    x = (\nend\n");
    dir.write("lib/nested.tee", "import lib.caps as c\n");
    dir.write("lib/caps.tee", "function LOUD() do\nend\n");
    let cases = [
        ("syntax.tee", "propertee2: syntax.tee: syntax error at 3:1 - mismatched input '<EOF>' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n"),
        ("load_rule.tee", "Runtime error: Runtime Error at line 3:5: The value of 'return' must start on the same line\n"),
        ("loose_break.tee", "Runtime error: Runtime Error at line 2:1: 'break' must be inside a loop\n"),
        ("on_error.tee", "Runtime error: Runtime Error at line 2:1: 'onerror' must come right after the imports\n"),
        ("missing.tee", "Runtime error: Runtime Error at line 1:1: Module 'nowhere' was not found\n"),
        ("broken.tee", "Runtime error: Runtime Error at {DIR}/lib/broken.tee line 3:1: Invalid module 'lib.broken': syntax error at 3:1 - mismatched input 'end' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n"),
        ("nested.tee", "Runtime error: Runtime Error at {DIR}/lib/nested.tee line 1:1: Imported module 'lib.nested' cannot contain import statements\n"),
        ("caps.tee", "Runtime error: Runtime Error at {DIR}/lib/caps.tee line 1:1: Cannot define function 'LOUD': all-uppercase names are reserved for built-in and host functions\n"),
    ];
    for (file, error) in cases {
        let checked = run(&dir.path, &args(&["--check", file]), b"");
        let ran = run(&dir.path, &args(&[file]), b"");
        assert_eq!((checked.code, checked.stdout.as_str()), (1, ""), "{file}: {checked:?}");
        assert_eq!(dir.mask(&checked.stderr), error, "{file}");
        assert_eq!(ran.code, 1, "{file}: {ran:?}");
        assert_eq!(format!("{}{}", ran.stdout, ran.stderr), checked.stderr, "{file}: the run says the same");
    }
}

/// What a run cannot even read — the script, the module root — is reported as the run reports it.
#[test]
fn unreadable_input_is_reported_as_a_run_reports_it() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("check-input");
    dir.write("ok.tee", "PRINT(1)\n");
    for list in [&["--check", "missing.tee"][..], &["--check", "--module-root", "no-such-dir", "ok.tee"]] {
        let checked = run(&dir.path, &args(list), b"");
        let ran = run(&dir.path, &args(&list[1..]), b"");
        assert_eq!(checked, ran, "{list:?}");
        assert_eq!((checked.code, checked.stdout.as_str()), (1, ""), "{list:?}");
    }
    let r = run(&dir.path, &args(&["--check", "missing.tee"]), b"");
    assert_eq!(r.stderr, "propertee2: no such file: missing.tee\n");
}

/// Imports are resolved where a run resolves them: from the entry's directory, or from
/// `--module-root`. A module's top level never runs, in a run or a check.
#[test]
fn imports_resolve_where_a_run_resolves_them() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("check-roots");
    dir.write("app/main.tee", "import util as u\nPRINT(u::f())\n");
    dir.write("app/util.tee", "PRINT(\"top level\")\nfunction f() do\n    return 1\nend\n");
    dir.write("lib/util.tee", "function f() do\n    return (\nend\n");
    let quiet = Run { code: 0, stdout: String::new(), stderr: String::new() };
    assert_eq!(run(&dir.path, &args(&["--check", "app/main.tee"]), b""), quiet);
    let other = run(&dir.path, &args(&["--check", "--module-root", "lib", "app/main.tee"]), b"");
    assert_eq!(other.code, 1, "{other:?}");
    assert!(dir.mask(&other.stderr).starts_with("Runtime error: Runtime Error at {DIR}/lib/util.tee line 3:1: Invalid module 'util': syntax error"), "{other:?}");
    assert_eq!(run(&dir.path, &args(&["app/main.tee"]), b"").stdout, "1\n");
}

/// Errors only running finds are not reported: such a script passes the check and fails its run.
#[test]
fn errors_found_only_by_running_pass_the_check() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("check-runtime");
    dir.write("caps.tee", "function LOUD() do\nend\n");
    dir.write("unknown.tee", "NO_SUCH_FUNCTION()\n");
    dir.write("types.tee", "x = 1 + \"a\" - 2\n");
    for file in ["caps.tee", "unknown.tee", "types.tee"] {
        let checked = run(&dir.path, &args(&["--check", file]), b"");
        assert_eq!(checked, Run { code: 0, stdout: String::new(), stderr: String::new() }, "{file}");
        let ran = run(&dir.path, &args(&[file]), b"");
        assert!(ran.code == 1 && ran.stdout.starts_with("Runtime error: "), "{file}: {ran:?}");
    }
}

/// `--check` needs a script and goes with neither `-i` nor `--result-only`: bad usage, exit 2.
/// The options that act at once still do.
#[test]
fn check_usage() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("check-usage");
    let bad = Run {
        code: 2,
        stdout: String::new(),
        stderr: format!(
            "propertee2: --check needs a script file and cannot be combined with -i or --result-only\n{}\n",
            propertee_cli::args::USAGE
        ),
    };
    for list in [
        &["--check"][..],
        &["--check", "-i", "x.tee"],
        &["-i", "--check"],
        &["--check", "--result-only", "x.tee"],
        &["--result-only", "--check"],
    ] {
        assert_eq!(run(&dir.path, &args(list), b""), bad, "{list:?}");
    }
    let help = run(&dir.path, &args(&["--check", "-h"]), b"");
    assert_eq!(help, Run { code: 0, stdout: format!("{}\n", propertee_cli::args::USAGE), stderr: String::new() });
    let version = run(&dir.path, &args(&["--check", "-v", "x.tee"]), b"");
    assert!(version.code == 0 && version.stdout.starts_with("propertee2 "), "{version:?}");
}
