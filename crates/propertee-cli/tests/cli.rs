//! The `propertee2` command line: script mode (Java `CliTest`) and `Main`'s usage, error and exit-code
//! paths. Every expectation was captured from the Java reference (`propertee2.jar` 0.47.0) running
//! the same scenario; `{DIR}` is the scenario's temp dir. Run them against the jar with
//! `PROPERTEE2_CMD="java -jar …/propertee2.jar" cargo test -p propertee-cli --test cli -- --include-ignored`.
//!
//! The usage text below is this build's: Java's plus the `--lsp` lines (Rust only). Against the
//! jar, the runs give the jar's usage text those lines before comparing ([`with_our_usage`]).

mod common;
use common::*;

macro_rules! usage {
    () => {
        concat!(
            "usage: propertee2 [-p <json-object>] [--module-root <dir>] [--show-shell] [--show-result] [-i | --result-only | --check] [script.tee] [args...]\n",
            "\n",
            "  With no script file, starts an interactive REPL on stdin. In the REPL\n",
            "  (and under -i) a `debug` statement pauses the run and opens a pdb-style\n",
            "  debug> prompt in the paused scope.\n",
            "\n",
            "  Arguments after the script are passed to it as the _ARGS\n",
            "  string array (option parsing stops at the script path).\n",
            "\n",
            "  -p, --props <json>   host-injected built-in properties (a JSON object)\n",
            "  -i, --interactive    run the script in a REPL session, then stay in the\n",
            "                       REPL with its state (debug statements break)\n",
            "  --result-only        print only the script's result, as JSON: its top-level\n",
            "                       return value (else the final `result` global, else {}).\n",
            "                       PRINT output is discarded, stderr output is kept, and\n",
            "                       a runtime error, or a result JSON cannot hold (Infinity,\n",
            "                       NaN), goes to stderr with exit code 1; after a failure\n",
            "                       the result is what an `onerror` handler returned\n",
            "  --show-result        run as usual, then print the script's result as\n",
            "                       --result-only prints it, as the last line of stdout.\n",
            "                       Under -i and in the REPL, after each script the\n",
            "                       session runs. Not with --result-only or --check\n",
            "  --show-shell         show what SHELL commands print, on stderr, while they\n",
            "                       run, line by line. SHELL returns the same output as\n",
            "                       without it, and stdout is unchanged\n",
            "  --check              check the script without running it: its syntax, the\n",
            "                       load-time rules and its imports. Prints nothing when\n",
            "                       it would run; else the error the run would stop at,\n",
            "                       on stderr, with exit code 1\n",
            "\n",
            "  Exit codes: 0 the run completed, 1 it failed or was refused, 2 bad usage.\n",
            "  --module-root <dir>  root used to resolve imported module paths (defaults\n",
            "                       to the entry file's directory, or the current directory)\n",
            "  --dap                Debug Adapter Protocol server on stdio (for IDEs;\n",
            "                       the script arrives via the DAP launch request).\n",
            "                       --show-shell and --show-result apply to that script\n",
            "  --lsp                Language Server Protocol server on stdio (for editors:\n",
            "                       diagnostics, semantic tokens, completion, signature\n",
            "                       help, hover, go to definition, formatting). Imports\n",
            "                       resolve from --module-root, else from each document's\n",
            "                       directory\n",
            "  -v, --version        print version and exit\n",
            "  -h, --help           print this help and exit",
        )
    };
}

/// The usage text is Java's with the `--lsp` lines (this build's own option), and nothing else
/// changed: taking them out again gives Java's text back.
#[test]
fn usage_text_is_javas_and_lsp() {
    assert_eq!(propertee_cli::args::USAGE, usage!());
    let java = usage!().replacen(LSP_USAGE_LINES, "", 1);
    assert_eq!(with_our_usage_always(&java), usage!());
    assert!(!java.contains("--lsp"));
}

/// Java prints `propertee2 <version>`; the Rust build appends the build kind (floe convention).
#[test]
fn prints_version() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("version");
    for flag in ["--version", "-v"] {
        let r = run(&dir.path, &[flag.to_string()], b"");
        let line = format!("propertee2 {} ({})\n", env!("CARGO_PKG_VERSION"), propertee_cli::args::build_kind());
        assert_eq!(r, Run { code: 0, stdout: line, stderr: String::new() });
    }
    if cfg!(target_os = "macos") {
        assert_eq!(propertee_cli::args::version_line(), format!("propertee2 {} (macos)", env!("CARGO_PKG_VERSION")));
    }
}

/// `--version` ignores what follows; `-h` wins over a later bad option.
#[test]
fn immediate_flags_end_option_parsing() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("immediate");
    let r = run(&dir.path, &["-v".to_string(), "--bogus".to_string()], b"");
    assert_eq!(r.code, 0);
    assert!(r.stdout.starts_with("propertee2 "));
}

/// An unreadable script (no permission): Java prints the path alone as the reason.
#[test]
fn unreadable_script_reports_the_path() {
    let dir = TempDir::new("noperm");
    dir.write("noperm.tee", "PRINT(1)\n");
    let path = dir.path.join("noperm.tee");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    }
    if std::fs::read(&path).is_ok() {
        return; // running as root: permissions are not enforced
    }
    let r = run(&dir.path, &["noperm.tee".to_string()], b"");
    assert_eq!(r, Run { code: 1, stdout: String::new(), stderr: "propertee2: cannot read noperm.tee: noperm.tee\n".to_string() });
}

// ---- command-line usage and input errors (no interpreter needed) --------------------------

#[test]
fn help_long() {
    Case {
        args: &["--help"],
        stdout: concat!(
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("help_long");
}

#[test]
fn help_short() {
    Case {
        args: &["-h"],
        stdout: concat!(
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("help_short");
}

#[test]
fn help_after_options() {
    Case {
        args: &["-i", "--module-root", "x", "-h", "--bogus"],
        stdout: concat!(
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("help_after_options");
}

#[test]
fn unknown_option() {
    Case {
        args: &["--bogus"],
        code: 2,
        stderr: concat!(
            "propertee2: unknown option: --bogus\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("unknown_option");
}

#[test]
fn unknown_dashdash() {
    Case {
        args: &["--", "x.tee"],
        code: 2,
        stderr: concat!(
            "propertee2: unknown option: --\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("unknown_dashdash");
}

#[test]
fn unknown_dash() {
    Case {
        args: &["-"],
        code: 2,
        stderr: concat!(
            "propertee2: unknown option: -\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("unknown_dash");
}

#[test]
fn props_missing() {
    Case {
        args: &["-p"],
        code: 2,
        stderr: concat!(
            "propertee2: missing JSON object after -p\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_missing");
}

#[test]
fn props_long_missing() {
    Case {
        args: &["--props"],
        code: 2,
        stderr: concat!(
            "propertee2: missing JSON object after --props\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_long_missing");
}

#[test]
fn props_array() {
    Case {
        args: &["-p", "[1]"],
        code: 2,
        stderr: concat!(
            "propertee2: -p value must be a JSON object\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_array");
}

#[test]
fn props_null() {
    Case {
        args: &["-p", "null"],
        code: 2,
        stderr: concat!(
            "propertee2: -p value must be a JSON object\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_null");
}

#[test]
fn props_number() {
    Case {
        args: &["--props", "1"],
        code: 2,
        stderr: concat!(
            "propertee2: -p value must be a JSON object\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_number");
}

#[test]
fn props_bad() {
    Case {
        args: &["-p", "{bad"],
        code: 2,
        stderr: concat!(
            "propertee2: -p value is not valid JSON: Invalid JSON: expected object key at position 1\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_bad");
}

#[test]
fn props_trailing() {
    Case {
        args: &["-p", "{} x"],
        code: 2,
        stderr: concat!(
            "propertee2: -p value is not valid JSON: Invalid JSON: trailing characters at position 3\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_trailing");
}

#[test]
fn props_empty() {
    Case {
        args: &["-p", ""],
        code: 2,
        stderr: concat!(
            "propertee2: -p value is not valid JSON: Invalid JSON: unexpected end of input at position 0\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_empty");
}

/// A malformed number is a usage error (until Java 0.44.0 its parser escaped with a
/// NumberFormatException: a stack trace and exit code 1).
#[test]
fn props_malformed_number() {
    Case {
        args: &["-p", "{\"a\":1-2}"],
        code: 2,
        stderr: concat!(
            "propertee2: -p value is not valid JSON: Invalid JSON: expected ',' or '}' at position 6\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_malformed_number");
}

/// Spec v0.35.0: a numeral too large to represent is refused, as JSON_PARSE refuses it.
#[test]
fn props_number_too_large() {
    Case {
        args: &["-p", "{\"x\": 1e999}"],
        code: 2,
        stderr: concat!(
            "propertee2: -p value: props.x is a number too large to represent\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_number_too_large");
}

#[test]
fn props_number_too_large_by_path() {
    Case {
        args: &["--props", "{\"a\":{\"b c\":[1,2,-1e400]}}", "s.tee"],
        code: 2,
        stderr: concat!(
            "propertee2: -p value: props.a.\"b c\".3 is a number too large to represent\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_number_too_large_by_path");
}

/// The numbers a script gets: integer text inside ±(2^53 − 1) is an integer, beyond it the
/// nearest decimal; a numeral too small to represent is zero.
#[test]
fn props_numbers() {
    Case {
        files: &[("s.tee", "PRINT(_PROPS)\nPRINT(max + 0, tiny, big)\nPRINT(max + 1)\n")],
        args: &["-p", "{\"tiny\":1e-999,\"n\":-0,\"big\":9007199254740992,\"max\":9007199254740991}", "s.tee"],
        code: 1,
        stdout: concat!(
            "{ \"tiny\": 0, \"n\": 0, \"big\": 9007199254740992, \"max\": 9007199254740991 }\n",
            "9007199254740991 0 9007199254740992\n",
            "Runtime error: Runtime Error at line 3:7: Integer overflow: the result is outside ±9,007,199,254,740,991\n",
        ),
        ..Case::EMPTY
    }
    .check("props_numbers");
}

#[test]
fn props_before_help() {
    Case {
        args: &["-p", "[1]", "-h"],
        code: 2,
        stderr: concat!(
            "propertee2: -p value must be a JSON object\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_before_help");
}

/// A numeral too large to represent (`props_number_too_large` above): the path goes down one
/// member at a time, 1-based in arrays, and the first such number in document order is the one
/// named, a negative one included.
#[test]
fn props_numeral_too_large_names_its_path() {
    Case {
        files: &[("s.tee", "PRINT(_PROPS)\n")],
        args: &["-p", "{\"ok\":1e308,\"a\":{\"b\":[1,2,-1E+400]},\"later\":1e999}", "s.tee"],
        code: 2,
        stderr: concat!(
            "propertee2: -p value: props.a.b.3 is a number too large to represent\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_numeral_too_large_names_its_path");
}

/// A key that is not a plain name is written as JSON writes a string.
#[test]
fn props_numeral_too_large_under_a_key_that_is_not_a_name() {
    Case {
        files: &[("s.tee", "PRINT(_PROPS)\n")],
        args: &["--props", "{\"my key\":[{\"\":1e999}]}", "s.tee"],
        code: 2,
        stderr: concat!(
            "propertee2: -p value: props.\"my key\".1.\"\" is a number too large to represent\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_numeral_too_large_under_a_key_that_is_not_a_name");
}

/// `-p` is checked the moment it is read: before a later `-h`, and whatever mode follows (the
/// REPL below).
#[test]
fn props_numeral_too_large_is_refused_before_later_options() {
    Case {
        args: &["-p", "{\"x\":1e999}", "-h"],
        code: 2,
        stderr: concat!(
            "propertee2: -p value: props.x is a number too large to represent\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_numeral_too_large_is_refused_before_later_options");
}

#[test]
fn props_numeral_too_large_in_the_repl() {
    Case {
        args: &["-p", "{\"x\":[1e999]}"],
        stdin: "x\n",
        code: 2,
        stderr: concat!(
            "propertee2: -p value: props.x.1 is a number too large to represent\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("props_numeral_too_large_in_the_repl");
}

/// Large numbers that can be represented are numbers like any other (`props_numbers` above):
/// integers up to ±9,007,199,254,740,991 (spec v0.33.0), decimals beyond, up to the largest
/// double; a numeral too small to tell from zero is zero.
#[test]
fn props_large_numbers_that_can_be_represented() {
    Case {
        files: &[("s.tee", concat!(
            "loop k, v in _PROPS do\n",
            "    PRINT(k, v, TYPE_OF(v))\n",
            "end\n",
        ))],
        args: &["-p", "{\"i\":9007199254740991,\"n\":-9007199254740991,\"d\":9007199254740992,\"big\":123456789012345678901234567890,\"max\":1.7976931348623157e308,\"tiny\":1e-999,\"e\":1E2}", "s.tee"],
        stdout: concat!(
            "i 9007199254740991 number\n",
            "n -9007199254740991 number\n",
            "d 9007199254740992 number\n",
            "big 1.2345678901234568e+29 number\n",
            "max 1.7976931348623157e+308 number\n",
            "tiny 0 number\n",
            "e 100 number\n",
        ),
        ..Case::EMPTY
    }
    .check("props_large_numbers_that_can_be_represented");
}

/// One `-p` value that is bad usage: `propertee2: <message>`, the usage text, exit 2.
fn assert_props_refused(json: &str, message: &str) {
    let dir = TempDir::new("props-refused");
    let r = run(&dir.path, &["-p".to_string(), json.to_string()], b"");
    let want = Run { code: 2, stdout: String::new(), stderr: format!("propertee2: {message}\n{}\n", usage!()) };
    assert_eq!(r, want, "-p {json:?}");
}

/// Malformed `-p` JSON: the parser's message with the position where it stopped (a Java string
/// index, so a character outside the BMP counts two).
#[test]
fn props_malformed_json_is_a_usage_error() {
    for (json, message) in [
        ("{\"x\":Infinity}", "-p value is not valid JSON: Invalid JSON: invalid number at position 5"),
        ("{\"x\":NaN}", "-p value is not valid JSON: Invalid JSON: invalid number at position 5"),
        ("{\"x\":-}", "-p value is not valid JSON: Invalid JSON: invalid number at position 6"),
        ("{\"x\":\"\\q\"}", "-p value is not valid JSON: Invalid JSON: bad escape \\q at position 8"),
        ("\u{feff}{\"x\":1}", "-p value is not valid JSON: Invalid JSON: invalid number at position 0"),
        ("{\"a\":1,}", "-p value is not valid JSON: Invalid JSON: expected object key at position 7"),
        ("{\"x\":[1,]}", "-p value is not valid JSON: Invalid JSON: invalid number at position 8"),
        ("{x:1}", "-p value is not valid JSON: Invalid JSON: expected object key at position 1"),
        ("{\"x\":tru}", "-p value is not valid JSON: Invalid JSON: invalid literal at position 5"),
        ("{\"x\":nul}", "-p value is not valid JSON: Invalid JSON: invalid literal at position 5"),
        ("{\"x\":1}x", "-p value is not valid JSON: Invalid JSON: trailing characters at position 7"),
        ("{\"x\":\"abc", "-p value is not valid JSON: Invalid JSON: unterminated string at position 9"),
        ("{\"x\":\"abc\\", "-p value is not valid JSON: Invalid JSON: unterminated escape at position 10"),
        ("{", "-p value is not valid JSON: Invalid JSON: expected object key at position 1"),
        ("[", "-p value is not valid JSON: Invalid JSON: unexpected end of input at position 1"),
        (" ", "-p value is not valid JSON: Invalid JSON: unexpected end of input at position 1"),
        ("{\"x\":\"😀\"}}", "-p value is not valid JSON: Invalid JSON: trailing characters at position 10"),
    ] {
        assert_props_refused(json, message);
    }
}

/// `-p` is read as RFC 8259 writes JSON (spec v0.35.0): no leading zero, sign or bare point in a
/// number, no raw control character in a string, four hex digits after `\u`, only JSON's four
/// whitespace characters between tokens — and the position of an unexpected character is that
/// character's. (Until 0.44.0 the reference took `01`, `.5`, `1.` and any Java whitespace, and
/// died of a NumberFormatException on `1-2` and `\u12`.)
#[test]
fn props_json_is_read_as_rfc_8259_writes_it() {
    for (json, message) in [
        ("{\"x\":01}", "-p value is not valid JSON: Invalid JSON: expected ',' or '}' at position 6"),
        ("{\"x\":-01}", "-p value is not valid JSON: Invalid JSON: expected ',' or '}' at position 7"),
        ("{\"x\":.5}", "-p value is not valid JSON: Invalid JSON: invalid number at position 5"),
        ("{\"x\":1.}", "-p value is not valid JSON: Invalid JSON: invalid number at position 7"),
        ("{\"x\":+1}", "-p value is not valid JSON: Invalid JSON: invalid number at position 5"),
        ("{\"x\":1-2}", "-p value is not valid JSON: Invalid JSON: expected ',' or '}' at position 6"),
        ("{\"x\":--1}", "-p value is not valid JSON: Invalid JSON: invalid number at position 6"),
        ("{\"x\":1e}", "-p value is not valid JSON: Invalid JSON: invalid number at position 7"),
        ("{\"x\":1e+}", "-p value is not valid JSON: Invalid JSON: invalid number at position 8"),
        ("{\"x\":0x10}", "-p value is not valid JSON: Invalid JSON: expected ',' or '}' at position 6"),
        ("{\"x\":1_000}", "-p value is not valid JSON: Invalid JSON: expected ',' or '}' at position 6"),
        ("{\"x\":\"a\tb\"}", "-p value is not valid JSON: Invalid JSON: control character in string at position 7"),
        ("{\"x\":\"a\nb\"}", "-p value is not valid JSON: Invalid JSON: control character in string at position 7"),
        ("{\"x\":\"\\u12\"}", "-p value is not valid JSON: Invalid JSON: bad unicode escape at position 10"),
        ("{\"x\":\"\\u+123\"}", "-p value is not valid JSON: Invalid JSON: bad unicode escape at position 8"),
        ("{\"x\":\"\\u\u{ff21}123\"}", "-p value is not valid JSON: Invalid JSON: bad unicode escape at position 8"),
        ("{\"x\":1\u{a0}}", "-p value is not valid JSON: Invalid JSON: expected ',' or '}' at position 6"),
        ("{\"x\":1\u{3000}}", "-p value is not valid JSON: Invalid JSON: expected ',' or '}' at position 6"),
        ("{\"x\":\u{b}1}", "-p value is not valid JSON: Invalid JSON: invalid number at position 5"),
        ("{\"x\"}", "-p value is not valid JSON: Invalid JSON: expected ':' at position 4"),
        ("{\"x\":1 \"y\":2}", "-p value is not valid JSON: Invalid JSON: expected ',' or '}' at position 7"),
        ("{\"x\":[1 2]}", "-p value is not valid JSON: Invalid JSON: expected ',' or ']' at position 8"),
        ("{\"😀\":1 2}", "-p value is not valid JSON: Invalid JSON: expected ',' or '}' at position 8"),
        ("{\"x\":\"😀\" 2}", "-p value is not valid JSON: Invalid JSON: expected ',' or '}' at position 10"),
    ] {
        assert_props_refused(json, message);
    }
}

/// Nesting 1000 levels deep is read (spec v0.35.0); one level more is not valid JSON.
#[test]
fn props_nested_1000_levels_deep() {
    let dir = TempDir::new("props-nested");
    dir.write("s.tee", "PRINT(LEN(_PROPS), LEN(a))\n");
    let nested = |levels: usize| format!("{{\"a\":{}{}}}", "[".repeat(levels - 1), "]".repeat(levels - 1));
    let r = run(&dir.path, &["-p".to_string(), nested(1000), "s.tee".to_string()], b"");
    assert_eq!(r, Run { code: 0, stdout: "1 1\n".to_string(), stderr: String::new() });
    assert_props_refused(
        &nested(1001),
        "-p value is not valid JSON: Invalid JSON: nested more than 1000 levels deep at position 1004",
    );
}

#[test]
fn module_root_missing() {
    Case {
        args: &["--module-root"],
        code: 2,
        stderr: concat!(
            "propertee2: missing directory after --module-root\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("module_root_missing");
}

#[test]
fn result_only_alone() {
    Case {
        args: &["--result-only"],
        code: 2,
        stderr: concat!(
            "propertee2: --result-only needs a script file and cannot be combined with -i\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("result_only_alone");
}

#[test]
fn result_only_interactive() {
    Case {
        args: &["-i", "--result-only", "x.tee"],
        code: 2,
        stderr: concat!(
            "propertee2: --result-only needs a script file and cannot be combined with -i\n",
            usage!(),
            "\n",
        ),
        ..Case::EMPTY
    }
    .check("result_only_interactive");
}

#[test]
fn result_only_interactive2() {
    Case {
        args: &["--result-only", "x.tee", "-i"],
        code: 1,
        stderr: "propertee2: no such file: x.tee\n",
        ..Case::EMPTY
    }
    .check("result_only_interactive2");
}

#[test]
fn no_such_file() {
    Case {
        args: &["nonexist.tee"],
        code: 1,
        stderr: "propertee2: no such file: nonexist.tee\n",
        ..Case::EMPTY
    }
    .check("no_such_file");
}

#[test]
fn no_such_file_abs() {
    Case {
        args: &["{DIR}/sub/../nonexist.tee"],
        code: 1,
        stderr: "propertee2: no such file: {DIR}/sub/../nonexist.tee\n",
        ..Case::EMPTY
    }
    .check("no_such_file_abs");
}

#[test]
fn read_dir() {
    Case {
        files: &[("adir/x", "1")],
        args: &["adir"],
        code: 1,
        stderr: "propertee2: cannot read adir: Is a directory\n",
        ..Case::EMPTY
    }
    .check("read_dir");
}

#[test]
fn bad_utf8() {
    Case {
        args: &["bad.tee"],
        code: 1,
        stderr: "propertee2: cannot read bad.tee: Input length = 1\n",
        ..Case::EMPTY
    }
    .check_with("bad_utf8", &[("bad.tee", b"PRINT(\"\xc3(\")\n")]);
}

#[test]
fn not_a_dir_component() {
    Case {
        files: &[("f.tee", "PRINT(1)\n")],
        args: &["f.tee/x.tee"],
        code: 1,
        stderr: "propertee2: cannot read f.tee/x.tee: f.tee/x.tee: Not a directory\n",
        ..Case::EMPTY
    }
    .check("not_a_dir_component");
}

#[test]
fn module_root_nonexistent() {
    Case {
        files: &[("s.tee", "PRINT(1)\n")],
        args: &["--module-root", "{DIR}/nope", "s.tee"],
        code: 1,
        stderr: "propertee2: Cannot open module root '{DIR}/nope': {DIR}/nope\n",
        ..Case::EMPTY
    }
    .check("module_root_nonexistent");
}

#[test]
fn module_root_relative_nonexistent() {
    Case {
        files: &[("s.tee", "PRINT(1)\n")],
        args: &["--module-root", "nope//x/", "s.tee"],
        code: 1,
        stderr: "propertee2: Cannot open module root 'nope/x': {DIR}/nope/x\n",
        ..Case::EMPTY
    }
    .check("module_root_relative_nonexistent");
}

#[test]
fn module_root_is_file() {
    Case {
        files: &[("s.tee", "PRINT(1)\n")],
        args: &["--module-root", "s.tee", "s.tee"],
        code: 1,
        stderr: "propertee2: Module root is not a directory: {DIR}/s.tee\n",
        ..Case::EMPTY
    }
    .check("module_root_is_file");
}

#[test]
fn module_root_and_missing_script() {
    Case {
        args: &["--module-root", "{DIR}/nope", "missing.tee"],
        code: 1,
        stderr: "propertee2: no such file: missing.tee\n",
        ..Case::EMPTY
    }
    .check("module_root_and_missing_script");
}

#[test]
fn repl_module_root_nonexistent() {
    Case {
        args: &["--module-root", "{DIR}/nope"],
        stdin: "PRINT(1)\n",
        code: 1,
        stderr: "propertee2: Cannot open module root '{DIR}/nope': {DIR}/nope\n",
        ..Case::EMPTY
    }
    .check("repl_module_root_nonexistent");
}

#[test]
fn repl_i_module_root_nonexistent() {
    Case {
        files: &[("s.tee", "PRINT(1)\n")],
        args: &["-i", "--module-root", "{DIR}/nope", "s.tee"],
        stdin: "PRINT(2)\n",
        code: 1,
        stderr: "propertee2: Cannot open module root '{DIR}/nope': {DIR}/nope\n",
        ..Case::EMPTY
    }
    .check("repl_i_module_root_nonexistent");
}

// ---- script mode (Java CliTest and more) ----------------------------------------------------

/// Java `CliTest.runsScriptFile`.
#[test]
fn runs_script_file() {
    Case {
        files: &[("s.tee", concat!(
            "x = 10\n",
            "PRINT(x + 5)\n",
        ))],
        args: &["{DIR}/s.tee"],
        stdout: "15\n",
        ..Case::EMPTY
    }
    .check("runs_script_file");
}

/// Java `CliTest.injectsPropsViaDashP`.
#[test]
fn injects_props_via_dash_p() {
    Case {
        files: &[("s.tee", "PRINT(width * height)\n")],
        args: &["-p", "{\"width\":100,\"height\":200}", "{DIR}/s.tee"],
        stdout: "20000\n",
        ..Case::EMPTY
    }
    .check("injects_props_via_dash_p");
}

/// Java `CliTest.resultOnlyPrintsJustTheResultAsJson`.
#[test]
fn result_only_prints_just_the_result_as_json() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"noise\")\n",
            "return {\"ok\": true, \"s\": \"a\\\"b\", \"z\": null}\n",
        ))],
        args: &["--result-only", "{DIR}/s.tee"],
        stdout: "{\"ok\":true,\"s\":\"a\\\"b\",\"z\":null}\n",
        ..Case::EMPTY
    }
    .check("result_only_prints_just_the_result_as_json");
}

/// Java `CliTest.resultOnlyPrintsJustTheResultAsJson` (the `result` global).
#[test]
fn result_only_result_global() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(1)\n",
            "result = [1, 2]\n",
        ))],
        args: &["--result-only", "{DIR}/s.tee"],
        stdout: "[1,2]\n",
        ..Case::EMPTY
    }
    .check("result_only_result_global");
}

/// Java `CliTest.resultOnlyPrintsJustTheResultAsJson` (`{}` when nothing is left).
#[test]
fn result_only_empty_object() {
    Case {
        files: &[("s.tee", "PRINT(1)\n")],
        args: &["--result-only", "{DIR}/s.tee"],
        stdout: "{}\n",
        ..Case::EMPTY
    }
    .check("result_only_empty_object");
}

/// Java `CliTest.resultOnlyKeepsStderrDiagnostics`.
#[test]
fn result_only_keeps_stderr_diagnostics() {
    Case {
        files: &[("s.tee", concat!(
            "function bad() do\n",
            "    ::x = 1\n",
            "end\n",
            "multi m do\n",
            "    thread w: bad()\n",
            "end\n",
            "PRINT(\"noise\")\n",
            "return m.w.ok\n",
        ))],
        args: &["--result-only", "{DIR}/s.tee"],
        stdout: "false\n",
        stderr: "[THREAD ERROR] Runtime Error at line 2:5: Cannot assign to global variable '::x' inside multi block. Functions in multi blocks can only read global variables (via ::) and write to local variables.\n",
        ..Case::EMPTY
    }
    .check("result_only_keeps_stderr_diagnostics");
}

/// Java `CliTest.resultOnlyRuntimeErrorGoesToStderrWithExit1`.
#[test]
fn result_only_runtime_error_goes_to_stderr_with_exit_1() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"before\")\n",
            "y = nope + 1\n",
            "return 1\n",
        ))],
        args: &["--result-only", "{DIR}/s.tee"],
        code: 1,
        stderr: "Runtime error: Runtime Error at line 2:5: Variable 'nope' is not defined\n",
        ..Case::EMPTY
    }
    .check("result_only_runtime_error_goes_to_stderr_with_exit_1");
}

/// Java `CliTest.defaultModeKeepsOutputAndInlineRuntimeErrors`.
#[test]
fn default_mode_return_is_not_echoed() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"hello\")\n",
            "return true\n",
        ))],
        args: &["{DIR}/s.tee"],
        stdout: "hello\n",
        ..Case::EMPTY
    }
    .check("default_mode_return_is_not_echoed");
}

/// Java `CliTest.defaultModeKeepsOutputAndInlineRuntimeErrors`: a runtime error is part of stdout,
/// and exits 1 (spec v0.37.0 — it exited 0 until then).
#[test]
fn default_mode_runtime_error_is_stdout_exit_1() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"before\")\n",
            "y = nope + 1\n",
        ))],
        args: &["{DIR}/s.tee"],
        code: 1,
        stdout: concat!(
            "before\n",
            "Runtime error: Runtime Error at line 2:5: Variable 'nope' is not defined\n",
        ),
        ..Case::EMPTY
    }
    .check("default_mode_runtime_error_is_stdout_exit_1");
}

/// Java `CliTest.shellWorksInScriptMode`.
#[test]
fn shell_works_in_script_mode() {
    Case {
        files: &[("s.tee", concat!(
            "r = SHELL(\"echo from-cli\")\n",
            "PRINT(r.ok)\n",
            "PRINT(r.value)\n",
        ))],
        args: &["{DIR}/s.tee"],
        stdout: concat!(
            "true\n",
            "from-cli\n",
        ),
        ..Case::EMPTY
    }
    .check("shell_works_in_script_mode");
}

#[test]
fn args_after_the_script_become_args() {
    Case {
        files: &[("s.tee", "PRINT(LEN(_ARGS), _ARGS.1, _ARGS.2, _ARGS.3, _ARGS.4)\n")],
        args: &["{DIR}/s.tee", "alpha", "-p", "--result-only", "-h"],
        stdout: "4 alpha -p --result-only -h\n",
        ..Case::EMPTY
    }
    .check("args_after_the_script_become_args");
}

#[test]
fn no_args_is_an_empty_args_array() {
    Case {
        files: &[("s.tee", "PRINT(LEN(_ARGS), _ARGS)\n")],
        args: &["{DIR}/s.tee"],
        stdout: "0 []\n",
        ..Case::EMPTY
    }
    .check("no_args_is_an_empty_args_array");
}

#[test]
fn syntax_error_relative_path() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(1)\n",
            "x = )\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stderr: "propertee2: s.tee: syntax error at 2:5 - mismatched input ')' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("syntax_error_relative_path");
}

#[test]
fn syntax_error_result_only() {
    Case {
        files: &[("s.tee", "x = (\n")],
        args: &["--result-only", "s.tee"],
        code: 1,
        stderr: "propertee2: s.tee: syntax error at 2:1 - mismatched input '<EOF>' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("syntax_error_result_only");
}

#[test]
fn debug_statement_is_a_no_op() {
    Case {
        files: &[("s.tee", concat!(
            "debug\n",
            "PRINT(\"ran\")\n",
        ))],
        args: &["s.tee"],
        stdout: "ran\n",
        ..Case::EMPTY
    }
    .check("debug_statement_is_a_no_op");
}

#[test]
fn import_default_root_is_script_dir() {
    Case {
        files: &[
            ("app/main.tee", concat!(
                "import lib.calc as c\n",
                "PRINT(c::twice(21))\n",
            )),
            ("app/lib/calc.tee", concat!(
                "function twice(n) do\n",
                "    return n * 2\n",
                "end\n",
            )),
        ],
        args: &["app/main.tee"],
        stdout: "42\n",
        ..Case::EMPTY
    }
    .check("import_default_root_is_script_dir");
}

#[test]
fn import_with_module_root() {
    Case {
        files: &[
            ("main.tee", concat!(
                "import calc as c\n",
                "PRINT(c::twice(4))\n",
            )),
            ("mods/calc.2.tee", concat!(
                "function twice(n) do\n",
                "    return n * 20\n",
                "end\n",
            )),
            ("mods/calc.10.tee", concat!(
                "function twice(n) do\n",
                "    return n * 100\n",
                "end\n",
            )),
        ],
        args: &["--module-root", "{DIR}/mods", "main.tee"],
        stdout: "400\n",
        ..Case::EMPTY
    }
    .check("import_with_module_root");
}

#[test]
fn import_not_found() {
    Case {
        files: &[("main.tee", concat!(
            "import nope as n\n",
            "PRINT(\"never\")\n",
        ))],
        args: &["main.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at line 1:1: Module 'nope' was not found\n",
        ..Case::EMPTY
    }
    .check("import_not_found");
}

#[test]
fn import_module_runtime_error_has_source_id() {
    Case {
        files: &[
            ("main.tee", concat!(
                "import lib.m as m\n",
                "PRINT(m::f(0))\n",
            )),
            ("lib/m.tee", concat!(
                "function f(d) do\n",
                "    return 1 / d\n",
                "end\n",
            )),
        ],
        args: &["main.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at {DIR}/lib/m.tee line 2:12: Division by zero\n",
        ..Case::EMPTY
    }
    .check("import_module_runtime_error_has_source_id");
}

/// A module that does not parse is a module error: a runtime error at the module's position (the
/// column from 1, in the report and in the parser's message), on stdout, exit 1 — and no handler.
#[test]
fn import_module_syntax_error() {
    Case {
        files: &[
            ("main.tee", concat!(
                "import lib.calc as c\n",
                "onerror failure do\n",
                "    PRINT(\"handler\")\n",
                "end\n",
                "PRINT(\"never\")\n",
            )),
            ("lib/calc.tee", concat!(
                "function twice(n) do\n",
                "    return n * )\n",
                "end\n",
            )),
        ],
        args: &["main.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at {DIR}/lib/calc.tee line 2:16: Invalid module 'lib.calc': syntax error at 2:16 - mismatched input ')' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("import_module_syntax_error");
}

#[test]
fn import_module_syntax_error_result_only() {
    Case {
        files: &[
            ("main.tee", concat!(
                "import lib.calc as c\n",
                "return 1\n",
            )),
            ("lib/calc.tee", concat!(
                "function twice(n) do\n",
                "    return n * )\n",
                "end\n",
            )),
        ],
        args: &["--result-only", "main.tee"],
        code: 1,
        stderr: "Runtime error: Runtime Error at {DIR}/lib/calc.tee line 2:16: Invalid module 'lib.calc': syntax error at 2:16 - mismatched input ')' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("import_module_syntax_error_result_only");
}

#[test]
fn import_escapes_root() {
    Case {
        files: &[
            ("main.tee", "import lib.x as x\n"),
            ("outside.tee", concat!(
                "function f() do\n",
                "end\n",
            )),
            ("lib/.keep", ""),
        ],
        args: &["--module-root", "{DIR}/lib", "main.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at line 1:1: Module 'lib.x' was not found\n",
        ..Case::EMPTY
    }
    .check("import_escapes_root");
}

#[test]
fn props_and_the_props_global() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(_PROPS)\n",
            "PRINT(::k)\n",
        ))],
        args: &["-p", "{\"k\":[1,\"two\"],\"n\":null}", "s.tee"],
        stdout: concat!(
            "{ \"k\": [ 1, 'two' ], \"n\": null }\n",
            "[ 1, 'two' ]\n",
        ),
        ..Case::EMPTY
    }
    .check("props_and_the_props_global");
}

#[test]
fn thread_error_on_stderr() {
    Case {
        files: &[("s.tee", concat!(
            "function bad() do\n",
            "    ::x = 1\n",
            "end\n",
            "multi m do\n",
            "    thread w: bad()\n",
            "end\n",
            "PRINT(m.w.ok)\n",
        ))],
        args: &["s.tee"],
        stdout: "false\n",
        stderr: "[THREAD ERROR] Runtime Error at line 2:5: Cannot assign to global variable '::x' inside multi block. Functions in multi blocks can only read global variables (via ::) and write to local variables.\n",
        ..Case::EMPTY
    }
    .check("thread_error_on_stderr");
}

#[test]
fn unicode_output() {
    Case {
        files: &[("s.tee", "PRINT(\"한글 — é 😀\")\n")],
        args: &["s.tee"],
        stdout: "한글 — é 😀\n",
        ..Case::EMPTY
    }
    .check("unicode_output");
}

#[test]
fn result_only_with_props_and_args() {
    Case {
        files: &[("s.tee", "return {\"w\": width, \"a\": _ARGS}\n")],
        args: &["-p", "{\"width\":3}", "--result-only", "s.tee", "x", "y"],
        stdout: "{\"w\":3,\"a\":[\"x\",\"y\"]}\n",
        ..Case::EMPTY
    }
    .check("result_only_with_props_and_args");
}

#[test]
fn result_only_decimal_and_strings() {
    Case {
        files: &[("s.tee", "return [1.5, 10 / 4, \"t\\tq\\\"\", 100, null, {}]\n")],
        args: &["--result-only", "s.tee"],
        stdout: "[1.5,2.5,\"t\\tq\\\"\",100,null,{}]\n",
        ..Case::EMPTY
    }
    .check("result_only_decimal_and_strings");
}

#[test]
fn interactive_flag_before_script_runs_repl() {
    Case {
        files: &[("s.tee", "x = 41\n")],
        args: &["-i", "s.tee"],
        stdin: "x + 1\n",
        stdout: "42\n",
        ..Case::EMPTY
    }
    .check("interactive_flag_before_script_runs_repl");
}

#[test]
fn loop_limit_error() {
    Case {
        files: &[("s.tee", concat!(
            "i = 0\n",
            "loop i < 2000 do\n",
            "    i = i + 1\n",
            "end\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at line 2:1: Loop exceeded maximum iterations (1000). Use 'loop ... infinite do' if you need unlimited iterations.\n",
        ..Case::EMPTY
    }
    .check("loop_limit_error");
}

#[test]
fn empty_script() {
    Case {
        files: &[("s.tee", "")],
        args: &["s.tee"],
        ..Case::EMPTY
    }
    .check("empty_script");
}

#[test]
fn result_only_return_string() {
    Case {
        files: &[("s.tee", "return \"plain\"\n")],
        args: &["--result-only", "s.tee"],
        stdout: "\"plain\"\n",
        ..Case::EMPTY
    }
    .check("result_only_return_string");
}

#[test]
fn dash_i_alone_is_repl() {
    Case {
        args: &["-i"],
        stdin: "1 + 2\n",
        stdout: "3\n",
        ..Case::EMPTY
    }
    .check("dash_i_alone_is_repl");
}

#[test]
fn bare_is_repl_with_props() {
    Case {
        args: &["-p", "{\"a\":1}"],
        stdin: concat!(
            "a\n",
            "_ARGS\n",
        ),
        stdout: concat!(
            "1\n",
            "[]\n",
        ),
        ..Case::EMPTY
    }
    .check("bare_is_repl_with_props");
}

#[test]
fn result_only_file_lines_result() {
    Case {
        files: &[
            ("s.tee", "result = FILE_LINES(\"data.txt\")\n"),
            ("data.txt", concat!(
                "a\n",
                "b\n",
            )),
        ],
        args: &["--result-only", "s.tee"],
        stdout: "[\"a\",\"b\"]\n",
        ..Case::EMPTY
    }
    .check("result_only_file_lines_result");
}

#[test]
fn runtime_error_in_module_function() {
    Case {
        files: &[
            ("main.tee", concat!(
                "import lib.m as m\n",
                "PRINT(\"x\")\n",
                "m::boom()\n",
            )),
            ("lib/m.tee", concat!(
                "function boom() do\n",
                "    y = nope\n",
                "end\n",
            )),
        ],
        args: &["main.tee"],
        code: 1,
        stdout: concat!(
            "x\n",
            "Runtime error: Runtime Error at {DIR}/lib/m.tee line 2:9: Variable 'nope' is not defined in local scope. Use ::nope to access the global variable.\n",
        ),
        ..Case::EMPTY
    }
    .check("runtime_error_in_module_function");
}

#[test]
fn script_with_cr_lf() {
    Case {
        files: &[("s.tee", concat!(
            "x = 1\r\n",
            "PRINT(x)\r\n",
        ))],
        args: &["s.tee"],
        stdout: "1\n",
        ..Case::EMPTY
    }
    .check("script_with_cr_lf");
}

#[test]
fn relative_path_with_dotdot() {
    Case {
        files: &[
            ("a/s.tee", "PRINT(\"rel\")\n"),
            ("b/.keep", ""),
        ],
        args: &["../a/s.tee"],
        cwd: "b",
        stdout: "rel\n",
        ..Case::EMPTY
    }
    .check("relative_path_with_dotdot");
}

// ---- exit codes, `otherwise` and `onerror` (spec v0.37.0), the call depth (0.47.0) -------------

/// `FAIL` and `UNWRAP` are runtime errors like any other: on stdout, exit 1.
#[test]
fn fail_is_stdout_exit_1() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"a\")\n",
            "FAIL(\"boom\")\n",
            "PRINT(\"never\")\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: concat!(
            "a\n",
            "Runtime error: Runtime Error at line 2:1: boom\n",
        ),
        ..Case::EMPTY
    }
    .check("fail_is_stdout_exit_1");
}

#[test]
fn unwrap_of_a_failure_is_stdout_exit_1() {
    Case {
        files: &[("s.tee", concat!(
            "x = UNWRAP(JSON_PARSE(\"{bad\"), \"config\")\n",
            "PRINT(\"never\")\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at line 1:5: config: Invalid JSON: expected object key at position 1\n",
        ..Case::EMPTY
    }
    .check("unwrap_of_a_failure_is_stdout_exit_1");
}

/// A failure `otherwise` takes never became an error: the run completes, exit 0.
#[test]
fn a_failure_taken_by_otherwise_exits_0() {
    Case {
        files: &[("s.tee", concat!(
            "x = JSON_PARSE(\"{bad\") otherwise 5\n",
            "PRINT(x)\n",
            "y = JSON_PARSE(\"[1]\") otherwise err do\n",
            "    PRINT(\"not reached\")\n",
            "    return 9\n",
            "end\n",
            "PRINT(y)\n",
            "JSON_PARSE(\"nope\") otherwise err do\n",
            "    PRINT(\"skipped:\", err.message)\n",
            "end\n",
        ))],
        args: &["s.tee"],
        stdout: concat!(
            "5\n",
            "[ 1 ]\n",
            "skipped: Invalid JSON: invalid literal at position 0\n",
        ),
        ..Case::EMPTY
    }
    .check("a_failure_taken_by_otherwise_exits_0");
}

/// A top-level `otherwise return` ends the run as a success; under `--result-only` its value is the result.
#[test]
fn otherwise_return_at_the_top_level_exits_0() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"a\")\n",
            "x = JSON_PARSE(\"{bad\") otherwise return \"gave up\"\n",
            "PRINT(\"never\")\n",
        ))],
        args: &["s.tee"],
        stdout: "a\n",
        ..Case::EMPTY
    }
    .check("otherwise_return_at_the_top_level_exits_0");
}

#[test]
fn otherwise_return_is_the_result() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"a\")\n",
            "x = JSON_PARSE(\"{bad\") otherwise return \"gave up\"\n",
            "PRINT(\"never\")\n",
        ))],
        args: &["--result-only", "s.tee"],
        stdout: "\"gave up\"\n",
        ..Case::EMPTY
    }
    .check("otherwise_return_is_the_result");
}

/// `otherwise` needs a Result on its left: anything else is a runtime error, exit 1.
#[test]
fn otherwise_on_a_non_result_is_a_runtime_error() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"a\")\n",
            "n = TO_NUMBER(\"3\") otherwise 0\n",
            "PRINT(\"never\")\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: concat!(
            "a\n",
            "Runtime error: Runtime Error at line 2:5: 'otherwise' needs a Result, but TO_NUMBER() gave a number\n",
        ),
        ..Case::EMPTY
    }
    .check("otherwise_on_a_non_result_is_a_runtime_error");
}

#[test]
fn otherwise_block_that_falls_through() {
    Case {
        files: &[("s.tee", concat!(
            "lines = JSON_PARSE(\"{bad\") otherwise err do\n",
            "    PRINT(\"in block\")\n",
            "end\n",
            "PRINT(\"never\")\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: concat!(
            "in block\n",
            "Runtime error: Runtime Error at line 3:1: The 'otherwise' block must set 'lines' or leave with continue, break, return or FAIL\n",
        ),
        ..Case::EMPTY
    }
    .check("otherwise_block_that_falls_through");
}

/// `onerror` (spec v0.37.0): the error is reported where it always was — on stdout — BEFORE the
/// handler runs; the handler's output follows, its value is not printed, and the run exits 1.
/// `failure` gives the report's position (both from 1) and the entry's source id.
#[test]
fn on_error_reports_the_error_then_runs_the_handler() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"handler:\", failure.message)\n",
            "    PRINT(failure.line, failure.column, failure.source)\n",
            "    return \"from handler\"\n",
            "end\n",
            "PRINT(\"before\")\n",
            "x = 1 / 0\n",
            "PRINT(\"never\")\n",
        ))],
        args: &["{DIR}/s.tee"],
        code: 1,
        stdout: concat!(
            "before\n",
            "Runtime error: Runtime Error at line 7:5: Division by zero\n",
            "handler: Division by zero\n",
            "7 5 {DIR}/s.tee\n",
        ),
        ..Case::EMPTY
    }
    .check("on_error_reports_the_error_then_runs_the_handler");
}

/// No error, no handler: a normal end — a top-level `return` too — exits 0.
#[test]
fn on_error_does_not_run_when_the_run_completes() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"handler\")\n",
            "end\n",
            "PRINT(\"ok\")\n",
            "return 1\n",
        ))],
        args: &["s.tee"],
        stdout: "ok\n",
        ..Case::EMPTY
    }
    .check("on_error_does_not_run_when_the_run_completes");
}

/// An error in the handler ends it: `[HANDLER ERROR] …` on stderr, after the original error on
/// stdout; the handler is not entered again and the run exits 1.
#[test]
fn on_error_handler_error_is_reported_on_stderr() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"h1\")\n",
            "    y = nope\n",
            "    PRINT(\"h2\")\n",
            "end\n",
            "x = 1 / 0\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: concat!(
            "Runtime error: Runtime Error at line 6:5: Division by zero\n",
            "h1\n",
        ),
        stderr: "[HANDLER ERROR] Runtime Error at line 3:9: Variable 'nope' is not defined\n",
        ..Case::EMPTY
    }
    .check("on_error_handler_error_is_reported_on_stderr");
}

/// The handler can call a function defined below the line that failed.
#[test]
fn on_error_calls_a_function_defined_below_the_failure() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"handler\", helper(failure))\n",
            "end\n",
            "PRINT(\"go\")\n",
            "y = nope\n",
            "function helper(e) do\n",
            "    return \"saw: \" + e.message\n",
            "end\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: concat!(
            "go\n",
            "Runtime error: Runtime Error at line 5:5: Variable 'nope' is not defined\n",
            "handler saw: Variable 'nope' is not defined\n",
        ),
        ..Case::EMPTY
    }
    .check("on_error_calls_a_function_defined_below_the_failure");
}

/// An error inside an imported function: the report and `failure.source` name the module.
#[test]
fn on_error_names_the_module_of_an_imported_function() {
    Case {
        files: &[
            ("main.tee", concat!(
                "import lib.m as m\n",
                "onerror failure do\n",
                "    PRINT(\"handler:\", failure.message, failure.line, failure.column)\n",
                "    PRINT(failure.source)\n",
                "end\n",
                "PRINT(\"x\")\n",
                "m::boom()\n",
            )),
            ("lib/m.tee", concat!(
                "function boom() do\n",
                "    return 1 / 0\n",
                "end\n",
            )),
        ],
        args: &["main.tee"],
        code: 1,
        stdout: concat!(
            "x\n",
            "Runtime error: Runtime Error at {DIR}/lib/m.tee line 2:12: Division by zero\n",
            "handler: Division by zero 2 12\n",
            "{DIR}/lib/m.tee\n",
        ),
        ..Case::EMPTY
    }
    .check("on_error_names_the_module_of_an_imported_function");
}

/// A worker's error is collected as before: `[THREAD ERROR]` on stderr, no handler, exit 0.
#[test]
fn on_error_does_not_run_for_a_worker_error() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"handler\")\n",
            "end\n",
            "function bad() do\n",
            "    return 1 / 0\n",
            "end\n",
            "multi m do\n",
            "    thread w: bad()\n",
            "end\n",
            "PRINT(m.w.ok)\n",
        ))],
        args: &["s.tee"],
        stdout: "false\n",
        stderr: "[THREAD ERROR] Runtime Error at line 5:12: Division by zero\n",
        ..Case::EMPTY
    }
    .check("on_error_does_not_run_for_a_worker_error");
}

#[test]
fn on_error_runs_for_fail_and_unwrap() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"handler:\", failure.message)\n",
            "end\n",
            "UNWRAP(JSON_PARSE(\"{bad\"), \"config\")\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: concat!(
            "Runtime error: Runtime Error at line 4:1: config: Invalid JSON: expected object key at position 1\n",
            "handler: config: Invalid JSON: expected object key at position 1\n",
        ),
        ..Case::EMPTY
    }
    .check("on_error_runs_for_fail_and_unwrap");
}

/// A script refused before it starts — a syntax error, an import that does not resolve — has no
/// handler run: the message alone, exit 1.
#[test]
fn on_error_does_not_run_for_a_syntax_error() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"handler\")\n",
            "end\n",
            "x = )\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stderr: "propertee2: s.tee: syntax error at 4:5 - mismatched input ')' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("on_error_does_not_run_for_a_syntax_error");
}

#[test]
fn on_error_does_not_run_for_an_import_that_does_not_resolve() {
    Case {
        files: &[("s.tee", concat!(
            "import nope as n\n",
            "onerror failure do\n",
            "    PRINT(\"handler\")\n",
            "end\n",
            "PRINT(\"never\")\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at line 1:1: Module 'nope' was not found\n",
        ..Case::EMPTY
    }
    .check("on_error_does_not_run_for_an_import_that_does_not_resolve");
}

/// `otherwise` works in the handler: one step can be best-effort.
#[test]
fn on_error_handler_uses_otherwise() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    APPEND_FILE(\"no/such/dir/job.log\", failure.message) otherwise err do\n",
            "        PRINT(\"log not written\")\n",
            "    end\n",
            "    PRINT(\"handler done\")\n",
            "end\n",
            "x = 1 / 0\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: concat!(
            "Runtime error: Runtime Error at line 7:5: Division by zero\n",
            "log not written\n",
            "handler done\n",
        ),
        ..Case::EMPTY
    }
    .check("on_error_handler_uses_otherwise");
}

/// The loop limit is a runtime error like any other.
#[test]
fn on_error_loop_limit() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"handler at\", failure.line, failure.column, i)\n",
            "end\n",
            "i = 0\n",
            "loop i < 2000 do\n",
            "    i = i + 1\n",
            "end\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: concat!(
            "Runtime error: Runtime Error at line 5:1: Loop exceeded maximum iterations (1000). Use 'loop ... infinite do' if you need unlimited iterations.\n",
            "handler at 5 1 1000\n",
        ),
        ..Case::EMPTY
    }
    .check("on_error_loop_limit");
}

/// `--result-only` after a failure (spec v0.37.0): the error goes to stderr before the handler
/// runs, the handler's PRINT output is discarded like the script's, and stdout carries the value
/// the handler returned; exit 1.
#[test]
fn result_only_prints_the_handler_value_after_a_failure() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"handler:\", failure.message)\n",
            "    PRINT(failure.line, failure.column, failure.source)\n",
            "    return \"from handler\"\n",
            "end\n",
            "PRINT(\"before\")\n",
            "x = 1 / 0\n",
            "PRINT(\"never\")\n",
        ))],
        args: &["--result-only", "{DIR}/s.tee"],
        code: 1,
        stdout: "\"from handler\"\n",
        stderr: "Runtime error: Runtime Error at line 7:5: Division by zero\n",
        ..Case::EMPTY
    }
    .check("result_only_prints_the_handler_value_after_a_failure");
}

/// Without a `return` the handler's value is `{}` — not the `result` global, which is the result
/// of a run that completes.
#[test]
fn result_only_handler_without_a_return_is_the_empty_object() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    result = \"set in the handler\"\n",
            "end\n",
            "result = \"main\"\n",
            "x = 1 / 0\n",
        ))],
        args: &["--result-only", "s.tee"],
        code: 1,
        stdout: "{}\n",
        stderr: "Runtime error: Runtime Error at line 5:5: Division by zero\n",
        ..Case::EMPTY
    }
    .check("result_only_handler_without_a_return_is_the_empty_object");
}

/// A handler that fails: both errors on stderr, `{}` on stdout, exit 1.
#[test]
fn result_only_handler_error_gives_the_empty_object() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"h1\")\n",
            "    y = nope\n",
            "    return \"never\"\n",
            "end\n",
            "x = 1 / 0\n",
        ))],
        args: &["--result-only", "s.tee"],
        code: 1,
        stdout: "{}\n",
        stderr: concat!(
            "Runtime error: Runtime Error at line 6:5: Division by zero\n",
            "[HANDLER ERROR] Runtime Error at line 3:9: Variable 'nope' is not defined\n",
        ),
        ..Case::EMPTY
    }
    .check("result_only_handler_error_gives_the_empty_object");
}

#[test]
fn result_only_handler_returns_an_object() {
    Case {
        files: &[
            ("s.tee", concat!(
                "onerror failure do\n",
                "    return {\"failed\": true, \"reason\": failure.message, \"at\": [failure.line, failure.column], \"lines\": FILE_LINES(\"data.txt\")}\n",
                "end\n",
                "x = [1, 2].5\n",
            )),
            ("data.txt", concat!(
                "a\n",
                "b\n",
            )),
        ],
        args: &["--result-only", "s.tee"],
        code: 1,
        stdout: "{\"failed\":true,\"reason\":\"Array index out of bounds\",\"at\":[4,5],\"lines\":[\"a\",\"b\"]}\n",
        stderr: "Runtime error: Runtime Error at line 4:5: Array index out of bounds\n",
        ..Case::EMPTY
    }
    .check("result_only_handler_returns_an_object");
}

/// A run that completes prints its own result; the handler's `return` plays no part.
#[test]
fn result_only_with_a_handler_that_does_not_run() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    return \"handler\"\n",
            "end\n",
            "PRINT(\"noise\")\n",
            "return {\"ok\": true}\n",
        ))],
        args: &["--result-only", "s.tee"],
        stdout: "{\"ok\":true}\n",
        ..Case::EMPTY
    }
    .check("result_only_with_a_handler_that_does_not_run");
}

/// Java `CliTest.resultOnlyRejectsANumberJsonCannotHold`: stdout carries only JSON, which has no
/// form for Infinity or NaN — and since spec v0.36.0 arithmetic cannot make one: it fails, as
/// any runtime error does. (A decimal literal past the double range still is Infinity:
/// `result_only_refuses_an_infinite_literal`.)
#[test]
fn result_only_number_overflow_is_a_runtime_error() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"noise\")\n",
            "return TO_NUMBER(\"1e308\") * 10\n",
        ))],
        args: &["--result-only", "{DIR}/s.tee"],
        code: 1,
        stderr: "Runtime error: Runtime Error at line 2:8: Number overflow: the result is too large to represent\n",
        ..Case::EMPTY
    }
    .check("result_only_number_overflow_is_a_runtime_error");
}

/// A decimal literal past the double range is Infinity in both runtimes (Java's `DecimalAtom`
/// reads it unchecked), so a script reaches `Main.run`'s guard with it: refused on stderr, exit 1,
/// stdout empty — the 0.47.0 jar prints the same. (The same value as an `onerror` handler's
/// value is R-CLI-9: `rust_specific.rs`.)
#[test]
fn result_only_refuses_an_infinite_literal() {
    // the scenario's texts are 'static: one leaked string per run of this test
    let script: &'static str = Box::leak(format!("x = 1{}.0\nPRINT(x)\nreturn [1, x]\n", "0".repeat(400)).into_boxed_str());
    let files: &'static [(&'static str, &'static str)] = Box::leak(Box::new([("s.tee", script)]));
    Case {
        files,
        args: &["--result-only", "{DIR}/s.tee"],
        code: 1,
        stderr: "propertee2: the result contains Infinity at result.2, which JSON cannot represent\n",
        ..Case::EMPTY
    }
    .check("result_only_refuses_an_infinite_literal");
}

/// Java `CliTest.resultOnlyRejectsANumberJsonCannotHold` (the largest decimal is a result like any other).
#[test]
fn result_only_prints_the_largest_number() {
    Case {
        files: &[("s.tee", "return TO_NUMBER(\"1.7976931348623157e308\")\n")],
        args: &["--result-only", "{DIR}/s.tee"],
        stdout: "1.7976931348623157e+308\n",
        ..Case::EMPTY
    }
    .check("result_only_prints_the_largest_number");
}

/// A `result` that cannot be read in full — a `FILE_LINES` array whose file is gone — fails the run
/// when it is handed to the host: on stderr, without a position, exit 1.
#[test]
fn result_only_unreadable_result_is_a_runtime_error() {
    Case {
        files: &[
            ("s.tee", concat!(
                "result = FILE_LINES(\"data.txt\")\n",
                "SHELL(\"rm data.txt\")\n",
            )),
            ("data.txt", concat!(
                "a\n",
                "b\n",
            )),
        ],
        args: &["--result-only", "s.tee"],
        code: 1,
        stderr: "Runtime error: Runtime Error: FILE_LINES() cannot read 'data.txt': it was deleted after FILE_LINES() was called\n",
        ..Case::EMPTY
    }
    .check("result_only_unreadable_result_is_a_runtime_error");
}

/// Integers are exact up to ±9,007,199,254,740,991 (spec v0.33.0).
#[test]
fn result_only_integers_up_to_2_53() {
    Case {
        files: &[("s.tee", "return [9007199254740991, -9007199254740991, 2147483648 * 2, 9007199254740991 + 0.5]\n")],
        args: &["--result-only", "s.tee"],
        stdout: "[9007199254740991,-9007199254740991,4294967296,9007199254740992]\n",
        ..Case::EMPTY
    }
    .check("result_only_integers_up_to_2_53");
}

#[test]
fn integer_overflow_is_a_runtime_error() {
    Case {
        files: &[("s.tee", concat!(
            "x = 9007199254740991\n",
            "PRINT(x)\n",
            "PRINT(x + 1)\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: concat!(
            "9007199254740991\n",
            "Runtime error: Runtime Error at line 3:7: Integer overflow: the result is outside ±9,007,199,254,740,991\n",
        ),
        ..Case::EMPTY
    }
    .check("integer_overflow_is_a_runtime_error");
}

/// Function calls nest 64 deep (Java 0.47.0): the call that would be the 65th is a runtime error
/// at that call, exit 1.
#[test]
fn function_calls_nest_64_deep() {
    Case {
        files: &[("s.tee", concat!(
            "function f(n) do\n",
            "    if n == 0 then\n",
            "        debug\n",
            "        return 0\n",
            "    end\n",
            "    return 1 + f(n - 1)\n",
            "end\n",
            "PRINT(f(62))\n",
            "PRINT(f(63))\n",
            "PRINT(f(64))\n",
            "PRINT(\"never\")\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: concat!(
            "62\n",
            "63\n",
            "Runtime error: Runtime Error at line 6:16: Function calls exceeded maximum depth (64). Check for a function that calls itself without end.\n",
        ),
        ..Case::EMPTY
    }
    .check("function_calls_nest_64_deep");
}

#[test]
fn a_function_that_calls_itself_without_end() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"handler:\", failure.line, failure.column)\n",
            "end\n",
            "function f(n) do\n",
            "    return f(n + 1)\n",
            "end\n",
            "PRINT(\"start\")\n",
            "f(1)\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: concat!(
            "start\n",
            "Runtime error: Runtime Error at line 5:12: Function calls exceeded maximum depth (64). Check for a function that calls itself without end.\n",
            "handler: 5 12\n",
        ),
        ..Case::EMPTY
    }
    .check("a_function_that_calls_itself_without_end");
}

// ---- PRINTF (spec v0.30.0) ---------------------------------------------------------------------

/// `PRINTF` (spec v0.30.0) writes its line to the program's output, in order with `PRINT`.
#[test]
fn printf_writes_to_the_output_like_print() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"a\")\n",
            "PRINTF(\"{} items, average {0.00}\", 3, 3.4)\n",
            "PRINT(\"b\")\n",
            "return {\"n\": 3}\n",
        ))],
        args: &["s.tee"],
        stdout: concat!(
            "a\n",
            "3 items, average 3.40\n",
            "b\n",
        ),
        ..Case::EMPTY
    }
    .check("printf_writes_to_the_output_like_print");
}

/// `--result-only` discards `PRINTF` output with the rest of the program's output.
#[test]
fn result_only_discards_printf_output() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"a\")\n",
            "PRINTF(\"{} items, average {0.00}\", 3, 3.4)\n",
            "PRINT(\"b\")\n",
            "return {\"n\": 3}\n",
        ))],
        args: &["--result-only", "s.tee"],
        stdout: "{\"n\":3}\n",
        ..Case::EMPTY
    }
    .check("result_only_discards_printf_output");
}

#[test]
fn printf_error_is_a_runtime_error_at_its_call() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"a\")\n",
            "    PRINTF(\"{} and {}\", 1)\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: concat!(
            "a\n",
            "Runtime error: Runtime Error at line 2:5: PRINTF() format has 2 placeholders, got 1 value\n",
        ),
        ..Case::EMPTY
    }
    .check("printf_error_is_a_runtime_error_at_its_call");
}

// ---- load-time refusals (spec v0.37.0) ---------------------------------------------------------

/// The load-time checks of spec v0.37.0 refuse a script before its first statement runs — no
/// output, no side effects — with the first violation in document order as a runtime error on
/// stdout, exit 1. `break` and `continue` act on a loop around them in the same function body.
#[test]
fn load_refusal_break_outside_a_loop() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"never\")\n",
            "if true then\n",
            "    break\n",
            "end\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at line 3:5: 'break' must be inside a loop\n",
        ..Case::EMPTY
    }
    .check("load_refusal_break_outside_a_loop");
}

/// A function body is a boundary: a loop around the definition does not count.
#[test]
fn load_refusal_continue_in_a_function_inside_a_loop() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"never\")\n",
            "loop i in [1..2] do\n",
            "    function f() do\n",
            "        continue\n",
            "    end\n",
            "end\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at line 4:9: 'continue' must be inside a loop\n",
        ..Case::EMPTY
    }
    .check("load_refusal_continue_in_a_function_inside_a_loop");
}

/// The value of a `return` starts on the `return` line.
#[test]
fn load_refusal_return_value_on_the_next_line() {
    Case {
        files: &[("s.tee", concat!(
            "function f() do\n",
            "    return\n",
            "        1\n",
            "end\n",
            "PRINT(f())\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at line 2:5: The value of 'return' must start on the same line\n",
        ..Case::EMPTY
    }
    .check("load_refusal_return_value_on_the_next_line");
}

/// `onerror` comes right after the imports, at most once, and `on` is followed by `error`.
#[test]
fn load_refusal_on_error_after_a_statement() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"never\")\n",
            "onerror failure do\n",
            "    PRINT(\"handler\")\n",
            "end\n",
            "x = 1 / 0\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at line 2:1: 'onerror' must come right after the imports\n",
        ..Case::EMPTY
    }
    .check("load_refusal_on_error_after_a_statement");
}

#[test]
fn load_refusal_second_on_error() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"one\")\n",
            "end\n",
            "onerror failure do\n",
            "    PRINT(\"two\")\n",
            "end\n",
            "x = 1 / 0\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at line 4:1: A script can have only one 'onerror'\n",
        ..Case::EMPTY
    }
    .check("load_refusal_second_on_error");
}

/// Spec v0.40.0: `onerror` is one word, so `on error do` — `on` and `error`, then a stray `do` — and
/// `on` before any other word are syntax errors, refused before the first statement.
#[test]
fn two_word_handler_is_a_syntax_error() {
    Case {
        files: &[("s.tee", concat!(
            "on error do\n",
            "    PRINT(\"handler\")\n",
            "end\n",
            "PRINT(\"never\")\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stderr: concat!(
            "propertee2: s.tee: syntax error at 1:10 - extraneous input 'do' expecting {<EOF>, '(', '-', '{', '[', ",
            "'if', 'loop', 'break', 'continue', 'function', 'thread', 'return', 'not', 'true', 'false', 'null', ",
            "'multi', 'debug', 'onerror', 'onstop', '::', ID, INTEGER, STRING}\n",
        ),
        ..Case::EMPTY
    }
    .check("two_word_handler_is_a_syntax_error");
}

/// Several violations: the first in document order is the one reported, dead branches included.
#[test]
fn load_refusal_first_violation_in_document_order() {
    Case {
        files: &[("s.tee", concat!(
            "PRINT(\"never\")\n",
            "if false then\n",
            "    continue\n",
            "end\n",
            "break\n",
            "onerror failure do\n",
            "end\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at line 3:5: 'continue' must be inside a loop\n",
        ..Case::EMPTY
    }
    .check("load_refusal_first_violation_in_document_order");
}

/// A script refused at load has no handler run, even a well-placed one.
#[test]
fn load_refusal_does_not_run_the_handler() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"handler\")\n",
            "end\n",
            "PRINT(\"never\")\n",
            "break\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at line 5:1: 'break' must be inside a loop\n",
        ..Case::EMPTY
    }
    .check("load_refusal_does_not_run_the_handler");
}

/// Under `--result-only` a refusal goes to stderr like any runtime error, and stdout stays empty.
#[test]
fn load_refusal_result_only_goes_to_stderr() {
    Case {
        files: &[("s.tee", concat!(
            "onerror failure do\n",
            "    return \"handler\"\n",
            "end\n",
            "PRINT(\"never\")\n",
            "break\n",
        ))],
        args: &["--result-only", "s.tee"],
        code: 1,
        stderr: "Runtime error: Runtime Error at line 5:1: 'break' must be inside a loop\n",
        ..Case::EMPTY
    }
    .check("load_refusal_result_only_goes_to_stderr");
}

/// An imported module is checked too: the report names the module.
#[test]
fn load_refusal_in_an_imported_module() {
    Case {
        files: &[
            ("main.tee", concat!(
                "import lib.m as m\n",
                "PRINT(\"never\")\n",
            )),
            ("lib/m.tee", concat!(
                "function f() do\n",
                "    return 1\n",
                "end\n",
                "break\n",
            )),
        ],
        args: &["main.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at {DIR}/lib/m.tee line 4:1: 'break' must be inside a loop\n",
        ..Case::EMPTY
    }
    .check("load_refusal_in_an_imported_module");
}

/// The checks come before the imports are resolved: a script that breaks one is refused for that,
/// even when an import would not resolve.
#[test]
fn load_refusal_comes_before_import_resolution() {
    Case {
        files: &[("s.tee", concat!(
            "import no.such.module as m\n",
            "PRINT(\"never\")\n",
            "break\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at line 3:1: 'break' must be inside a loop\n",
        ..Case::EMPTY
    }
    .check("load_refusal_comes_before_import_resolution");
}

/// A syntax error anywhere wins over a load-time refusal: the script does not parse.
#[test]
fn syntax_error_comes_before_a_load_refusal() {
    Case {
        files: &[("s.tee", concat!(
            "break\n",
            "x = )\n",
        ))],
        args: &["s.tee"],
        code: 1,
        stderr: "propertee2: s.tee: syntax error at 2:5 - mismatched input ')' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("syntax_error_comes_before_a_load_refusal");
}

/// What the checks leave alone: `break`/`continue` in a loop of the same body (a `multi` setup is
/// not a boundary), a `return` with its value on its line, a bare `return`, `onerror` after the
/// imports, and a variable named `error`.
#[test]
fn load_checks_accept_what_they_should() {
    Case {
        files: &[
            ("main.tee", concat!(
                "import lib.m as m\n",
                "onerror failure do\n",
                "    PRINT(\"handler\")\n",
                "end\n",
                "error = 0\n",
                "function f(n) do\n",
                "    loop i in [1..n] do\n",
                "        if i == 2 then\n",
                "            continue\n",
                "        end\n",
                "        if i == 4 then\n",
                "            break\n",
                "        end\n",
                "        ::error = ::error + i\n",
                "    end\n",
                "    return\n",
                "end\n",
                "loop k in [1..3] do\n",
                "    multi r do\n",
                "        if ::k == 2 then\n",
                "            continue\n",
                "        end\n",
                "        thread t: m::one()\n",
                "    end\n",
                "    PRINT(k, r.t.value)\n",
                "end\n",
                "PRINT(f(9), error)\n",
                "return error\n",
            )),
            ("lib/m.tee", concat!(
                "function one() do\n",
                "    return 1\n",
                "end\n",
            )),
        ],
        args: &["main.tee"],
        stdout: concat!(
            "1 1\n",
            "3 1\n",
            "{} 4\n",
        ),
        ..Case::EMPTY
    }
    .check("load_checks_accept_what_they_should");
}

/// The launcher decodes arguments like `new String(bytes, UTF_8)`: a UTF-8-encoded surrogate
/// (`ED A0 80`) or a truncated one (`ED A0`) is ONE U+FFFD (Rust's lossy decoding gives one per
/// byte), and so is `-p`'s JSON.
#[cfg(unix)]
#[test]
fn malformed_utf8_arguments_decode_like_java() {
    let dir = TempDir::new("malformed_utf8_arguments_decode_like_java");
    dir.write("s.tee", "PRINT(_ARGS)\nloop a in _ARGS do\nPRINT(LEN(a))\nend\n");
    let args: [&[u8]; 6] = [b"s.tee", b"a\xed\xa0\x80b", b"\xed\xa0", b"x\xed\xa0Ay", b"\xed\xa0\xed", b"\xc0\x80"];
    let r = run_bytes(&dir.path, &args, b"");
    let want = "[ 'a\u{fffd}b', '\u{fffd}', 'x\u{fffd}Ay', '\u{fffd}\u{fffd}', '\u{fffd}\u{fffd}' ]\n3\n1\n4\n2\n2\n";
    assert_eq!(r, Run { code: 0, stdout: want.to_string(), stderr: String::new() });

    dir.write("p.tee", "PRINT(_PROPS)\nPRINT(LEN(_PROPS.k))\n");
    let r = run_bytes(&dir.path, &[b"-p", b"{\"k\":\"\xed\xa0\x80\xed\xa0\"}", b"p.tee"], b"");
    assert_eq!(r, Run { code: 0, stdout: "{ \"k\": '\u{fffd}\u{fffd}' }\n2\n".to_string(), stderr: String::new() });
}

// ---- 0.48.0: --show-shell — what SHELL commands print goes to stderr while they run -------------

const SHOW_SHELL_SCRIPT: &str = "PRINT(\"start\")\nr = SHELL(\"echo from-sh; echo warn 1>&2\")\nPRINT(r.value)\n";

/// Java `CliTest.showShellWritesCommandOutputToStderr`: stdout is the same with and without it;
/// the command's stderr is shown too.
#[test]
fn show_shell_writes_command_output_to_stderr() {
    Case {
        files: &[("s.tee", SHOW_SHELL_SCRIPT)],
        args: &["{DIR}/s.tee"],
        stdout: "start\nfrom-sh\nwarn\n",
        ..Case::EMPTY
    }
    .check("show_shell_off");
    Case {
        files: &[("s.tee", SHOW_SHELL_SCRIPT)],
        args: &["--show-shell", "{DIR}/s.tee"],
        stdout: "start\nfrom-sh\nwarn\n",
        stderr: "from-sh\nwarn\n",
        ..Case::EMPTY
    }
    .check("show_shell_on");
}

/// Java `CliTest.showShellKeepsResultOnlyOutputToTheResult`.
#[test]
fn show_shell_keeps_result_only_output_to_the_result() {
    Case {
        files: &[("s.tee", "r = SHELL(\"echo building\")\nreturn {\"ok\": r.ok}\n")],
        args: &["--result-only", "--show-shell", "{DIR}/s.tee"],
        stdout: "{\"ok\":true}\n",
        stderr: "building\n",
        ..Case::EMPTY
    }
    .check("show_shell_result_only");
}

/// Java `CliTest.showShellIsACommandLineOption`: after the script it is the script's argument,
/// like any other.
#[test]
fn show_shell_is_a_command_line_option() {
    const SCRIPT: &str = "r = SHELL(\"echo from-option\")\nPRINT(r.ok, _ARGS)\n";
    Case { files: &[("s.tee", SCRIPT)], args: &["{DIR}/s.tee"], stdout: "true []\n", ..Case::EMPTY }.check("show_shell_absent");
    Case {
        files: &[("s.tee", SCRIPT)],
        args: &["--show-shell", "{DIR}/s.tee"],
        stdout: "true []\n",
        stderr: "from-option\n",
        ..Case::EMPTY
    }
    .check("show_shell_before_the_script");
    Case {
        files: &[("s.tee", SCRIPT)],
        args: &["{DIR}/s.tee", "--show-shell"],
        stdout: "true [ '--show-shell' ]\n",
        ..Case::EMPTY
    }
    .check("show_shell_after_the_script");
}

/// Java `CliTest.showShellWorksInTheRepl`, and under `-i`.
#[test]
fn show_shell_works_in_the_repl() {
    let input = "r = SHELL(\"echo from-repl\")\nr.ok\n";
    Case { stdin: input, stdout: "true\n", ..Case::EMPTY }.check("show_shell_repl_off");
    Case { args: &["--show-shell"], stdin: input, stdout: "true\n", stderr: "from-repl\n", ..Case::EMPTY }.check("show_shell_repl_on");
    Case {
        files: &[("p.tee", "a = SHELL(\"echo preload; printf 'no break' 1>&2\")\n")],
        args: &["--show-shell", "-i", "{DIR}/p.tee"],
        stdin: input,
        stdout: "true\n",
        stderr: "preload\nno break\nfrom-repl\n",
        ..Case::EMPTY
    }
    .check("show_shell_dash_i");
}

/// What `--show-shell` shows besides Java's own tests (checked against the reference): a command
/// that fails, a command run with a `SHELL_CTX` context, output whose last line has no line break,
/// and a command that prints nothing. Commands running together in a `multi` block and long lines
/// are covered at the runner (`propertee-core/tests/task_live.rs`): which command's line comes
/// first is the scheduler's choice there, so no fixed text can be compared.
#[test]
fn show_shell_edge_cases() {
    Case {
        files: &[("s.tee", concat!(
            "f = SHELL(\"echo before; exit 3\")\n",
            "PRINT(f.ok, f.value)\n",
            "c = SHELL(SHELL_CTX(\"/\"), \"pwd\")\n",
            "PRINT(c.value)\n",
            "n = SHELL(\"printf 'a\\\\nb'\")\n",
            "q = SHELL(\"true\")\n",
            "PRINT(LEN(q.value))\n",
        ))],
        args: &["--show-shell", "{DIR}/s.tee"],
        stdout: "false before\n/\n0\n",
        stderr: "before\n/\na\nb\n",
        ..Case::EMPTY
    }
    .check("show_shell_edges");
}

// ---- --show-result (Java 0.55.0): the run as usual, then the line --result-only would print ----

/// Java `CliTest.showResultPrintsTheResultAfterTheOutput`: the same result `--result-only` prints
/// — the top-level `return` value, else the final `result` global, else `{}` — after the output.
#[test]
fn show_result_prints_the_result_after_the_output() {
    Case {
        files: &[("s.tee", "PRINT(\"hello\")\nreturn {\"ok\": true, \"s\": \"a\\\"b\", \"z\": null}\n")],
        args: &["--show-result", "{DIR}/s.tee"],
        stdout: "hello\n{\"ok\":true,\"s\":\"a\\\"b\",\"z\":null}\n",
        ..Case::EMPTY
    }
    .check("show_result_return");
    Case {
        files: &[("s.tee", "PRINT(1)\nresult = [1, 2]\n")],
        args: &["--show-result", "{DIR}/s.tee"],
        stdout: "1\n[1,2]\n",
        ..Case::EMPTY
    }
    .check("show_result_result_global");
    Case { files: &[("s.tee", "PRINT(1)\n")], args: &["--show-result", "{DIR}/s.tee"], stdout: "1\n{}\n", ..Case::EMPTY }
        .check("show_result_empty_object");
    Case {
        files: &[("s.tee", "PRINT(\"done\")\nreturn \"done\"\n")],
        args: &["--show-result", "{DIR}/s.tee"],
        stdout: "done\n\"done\"\n",
        ..Case::EMPTY
    }
    .check("show_result_string");
}

/// Java `CliTest.showResultKeepsDiagnosticsAndErrorsWhereTheyAre`: diagnostics stay on stderr; a
/// runtime error leaves no result, so the output is the default mode's, error line included.
#[test]
fn show_result_keeps_diagnostics_and_errors_where_they_are() {
    Case {
        files: &[("s.tee", concat!(
            "function bad() do\n",
            "    ::x = 1\n",
            "end\n",
            "multi m do\n",
            "    thread w: bad()\n",
            "end\n",
            "PRINT(\"noise\")\n",
            "return m.w.ok\n",
        ))],
        args: &["--show-result", "{DIR}/s.tee"],
        stdout: "noise\nfalse\n",
        stderr: "[THREAD ERROR] Runtime Error at line 2:5: Cannot assign to global variable '::x' inside multi block. Functions in multi blocks can only read global variables (via ::) and write to local variables.\n",
        ..Case::EMPTY
    }
    .check("show_result_diagnostics");
    const FAILING: &str = "PRINT(\"before\")\ny = nope + 1\nreturn 1\n";
    let failed = "before\nRuntime error: Runtime Error at line 2:5: Variable 'nope' is not defined\n";
    Case { files: &[("s.tee", FAILING)], args: &["{DIR}/s.tee"], code: 1, stdout: failed, ..Case::EMPTY }.check("show_result_failing_plain");
    Case { files: &[("s.tee", FAILING)], args: &["--show-result", "{DIR}/s.tee"], code: 1, stdout: failed, ..Case::EMPTY }
        .check("show_result_failing");
}

/// Java `CliTest.showResultAfterAFailurePrintsTheOnerrorHandlersValue`.
#[test]
fn show_result_after_a_failure_prints_the_onerror_handlers_value() {
    Case {
        files: &[("s.tee", concat!(
            "onerror e do\n",
            "    PRINT(\"handler:\", e.message)\n",
            "    return {\"failed\": true}\n",
            "end\n",
            "PRINT(\"start\")\n",
            "y = nope + 1\n",
        ))],
        args: &["--show-result", "{DIR}/s.tee"],
        code: 1,
        stdout: "start\nRuntime error: Runtime Error at line 6:5: Variable 'nope' is not defined\nhandler: Variable 'nope' is not defined\n{\"failed\":true}\n",
        ..Case::EMPTY
    }
    .check("show_result_handled");
}

/// Java `CliTest.showResultIsACommandLineOption`: it goes with `--show-shell`; after the script it
/// is the script's argument, like any other.
#[test]
fn show_result_is_a_command_line_option() {
    const SCRIPT: &str = "r = SHELL(\"echo built\")\nPRINT(\"hi\")\nreturn {\"ok\": r.ok}\n";
    Case { files: &[("s.tee", SCRIPT)], args: &["{DIR}/s.tee"], stdout: "hi\n", ..Case::EMPTY }.check("show_result_absent");
    Case { files: &[("s.tee", SCRIPT)], args: &["--show-result", "{DIR}/s.tee"], stdout: "hi\n{\"ok\":true}\n", ..Case::EMPTY }
        .check("show_result_before_the_script");
    Case {
        files: &[("s.tee", SCRIPT)],
        args: &["--show-result", "--show-shell", "{DIR}/s.tee"],
        stdout: "hi\n{\"ok\":true}\n",
        stderr: "built\n",
        ..Case::EMPTY
    }
    .check("show_result_show_shell");
    Case { files: &[("s.tee", SCRIPT)], args: &["{DIR}/s.tee", "--show-result"], stdout: "hi\n", ..Case::EMPTY }
        .check("show_result_after_the_script");
}

/// `--show-result` goes with neither `--result-only` nor `--check` (Java 0.58.0: `-i` and the REPL
/// take it now); its check comes first. The options that act at once still do.
#[test]
fn show_result_usage() {
    const ALONE: &str = "propertee2: --show-result cannot be combined with --result-only or --check\n";
    let bad = |name: &str, args: &'static [&'static str]| {
        let stderr: &'static str = Box::leak(format!("{ALONE}{}\n", usage!()).into_boxed_str());
        Case { args, code: 2, stderr, ..Case::EMPTY }.check(name);
    };
    bad("show_result_result_only", &["--result-only", "--show-result", "x.tee"]);
    bad("show_result_result_only_no_file", &["--show-result", "--result-only"]);
    bad("show_result_interactive_result_only", &["-i", "--show-result", "--result-only", "x.tee"]);
    bad("show_result_check", &["--check", "--show-result", "x.tee"]);
    bad("show_result_check_no_file", &["--show-result", "--check"]);
    bad("show_result_check_interactive", &["--check", "-i", "--show-result"]);
    Case { args: &["--show-result", "-h"], stdout: concat!(usage!(), "\n"), ..Case::EMPTY }.check("show_result_help");
}

/// Java 0.58.0 `CliTest.showResultGoesWithInteractive`: under `-i` the script the session runs is
/// followed by its result, and the REPL goes on (typed input is echoed as JSON, as ever without
/// the option). A bare `propertee2 --show-result` is a REPL session whose typed input is only
/// echoed.
#[test]
fn show_result_goes_with_interactive() {
    const SCRIPT: &str = "PRINT(\"hi\")\nresult = {\"n\": 1}\n";
    Case { files: &[("s.tee", SCRIPT)], args: &["-i", "{DIR}/s.tee"], stdout: "hi\n", ..Case::EMPTY }.check("show_result_i_without");
    Case { files: &[("s.tee", SCRIPT)], args: &["-i", "--show-result", "{DIR}/s.tee"], stdout: "hi\n{\"n\":1}\n", ..Case::EMPTY }
        .check("show_result_i");
    Case {
        files: &[("s.tee", SCRIPT)],
        args: &["--show-result", "-i", "{DIR}/s.tee"],
        stdin: "result.n + 1\n",
        stdout: "hi\n{\"n\":1}\n2\n",
        ..Case::EMPTY
    }
    .check("show_result_i_then_typed");
    Case { args: &["--show-result"], stdin: "return [1]\n\"x\"\n", stdout: "[1]\n\"x\"\n", ..Case::EMPTY }.check("show_result_repl");
}

/// `--dap` is parsed like the other options (Java 0.58.0; until then it started the server and
/// ignored what followed): an unknown option or a bad `-p` on either side of it is a usage error,
/// and after the loop it wins over the other modes' checks. The server here gets no input and
/// ends at once, exit 0; the script after it is the server's to ignore, with its arguments.
#[test]
fn dap_is_an_option_like_the_others() {
    let usage_error = |name: &str, args: &'static [&'static str], message: &str| {
        let stderr: &'static str = Box::leak(format!("propertee2: {message}\n{}\n", usage!()).into_boxed_str());
        Case { args, code: 2, stderr, ..Case::EMPTY }.check(name);
    };
    usage_error("dap_unknown_option_after", &["--dap", "--bogus"], "unknown option: --bogus");
    usage_error("dap_unknown_option_before", &["--bogus", "--dap"], "unknown option: --bogus");
    usage_error("dap_bad_props_before", &["-p", "[1]", "--dap"], "-p value must be a JSON object");
    usage_error("dap_bad_props_after", &["--dap", "-p", "[1]"], "-p value must be a JSON object");
    usage_error("dap_missing_props", &["--dap", "-p"], "missing JSON object after -p");
    Case { args: &["--dap", "-h"], stdout: concat!(usage!(), "\n"), ..Case::EMPTY }.check("dap_help");
    for (name, args) in [
        ("dap_alone", &["--dap"][..]),
        ("dap_with_the_other_modes", &["--show-shell", "--show-result", "--dap", "--check", "-i", "--result-only"][..]),
        ("dap_with_a_script", &["--dap", "-p", "{}", "--module-root", "m", "s.tee", "--bogus"][..]),
    ] {
        let args: &'static [&'static str] = Box::leak(args.to_vec().into_boxed_slice());
        Case { args, ..Case::EMPTY }.check(name);
    }
}

/// What else `--show-result` reports, checked against the reference: a result JSON cannot hold
/// is refused on stderr after the output (exit 1); a result that cannot be read is the run's
/// runtime error, on stdout where the run reports its errors; a syntax error, an import that
/// is not there and a script that cannot be read are reported as without the option.
#[test]
fn show_result_edge_cases() {
    let script: &'static str = Box::leak(format!("PRINT(\"a\")\nreturn [1, 1{}.0]\n", "0".repeat(400)).into_boxed_str());
    let files: &'static [(&'static str, &'static str)] = Box::leak(Box::new([("s.tee", script)]));
    Case {
        files,
        args: &["--show-result", "{DIR}/s.tee"],
        code: 1,
        stdout: "a\n",
        stderr: "propertee2: the result contains Infinity at result.2, which JSON cannot represent\n",
        ..Case::EMPTY
    }
    .check("show_result_infinite_literal");
    Case {
        files: &[
            ("s.tee", "result = FILE_LINES(\"data.txt\")\nSHELL(\"rm data.txt\")\nPRINT(\"p\")\n"),
            ("data.txt", "a\nb\n"),
        ],
        args: &["--show-result", "s.tee"],
        code: 1,
        stdout: "p\nRuntime error: Runtime Error: FILE_LINES() cannot read 'data.txt': it was deleted after FILE_LINES() was called\n",
        ..Case::EMPTY
    }
    .check("show_result_unreadable_result");
    Case {
        files: &[("s.tee", "PRINT(1)\nx = (1 +\n")],
        args: &["--show-result", "s.tee"],
        code: 1,
        stderr: "propertee2: s.tee: syntax error at 3:1 - mismatched input '<EOF>' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("show_result_syntax_error");
    Case {
        files: &[("s.tee", "import nowhere as n\nPRINT(1)\n")],
        args: &["--show-result", "s.tee"],
        code: 1,
        stdout: "Runtime error: Runtime Error at line 1:1: Module 'nowhere' was not found\n",
        ..Case::EMPTY
    }
    .check("show_result_missing_module");
    Case { args: &["--show-result", "missing.tee"], code: 1, stderr: "propertee2: no such file: missing.tee\n", ..Case::EMPTY }
        .check("show_result_missing_script");
}
