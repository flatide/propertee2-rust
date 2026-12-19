//! Command-line parsing, usage and version texts (Java `cli/Main.main`, `usage`, `version`,
//! `parseProps`).
//!
//! Options are processed left to right exactly as Java does: `-h`/`-v` act the moment they are
//! seen, `-p` parses its JSON immediately, and the first non-option argument is the script —
//! everything after it is `_ARGS` (option parsing stops there, like python). `--dap` is an option
//! like the others since Java 0.58.0 (until then it started the server ignoring what followed):
//! after the loop it wins over the checks of the other modes, and of the rest of the command line
//! the server uses `--show-shell` and `--show-result` only. `--lsp`, this build's own (Java has no
//! language server), takes no script and no other option but `--module-root`.

use propertee_core::value::{format, json, Obj, Value};

/// The usage text (Java `Main.usage`, printed with `println`).
pub const USAGE: &str = "usage: propertee2 [-p <json-object>] [--module-root <dir>] [--show-shell] [--show-result] [-i | --result-only | --check] [script.tee] [args...]

  With no script file, starts an interactive REPL on stdin. In the REPL
  (and under -i) a `debug` statement pauses the run and opens a pdb-style
  debug> prompt in the paused scope.

  Arguments after the script are passed to it as the _ARGS
  string array (option parsing stops at the script path).

  -p, --props <json>   host-injected built-in properties (a JSON object)
  -i, --interactive    run the script in a REPL session, then stay in the
                       REPL with its state (debug statements break)
  --result-only        print only the script's result, as JSON: its top-level
                       return value (else the final `result` global, else {}).
                       PRINT output is discarded, stderr output is kept, and
                       a runtime error, or a result JSON cannot hold (Infinity,
                       NaN), goes to stderr with exit code 1; after a failure
                       the result is what an `onerror` handler returned
  --show-result        run as usual, then print the script's result as
                       --result-only prints it, as the last line of stdout.
                       Under -i and in the REPL, after each script the
                       session runs. Not with --result-only or --check
  --show-shell         show what SHELL commands print, on stderr, while they
                       run, line by line. SHELL returns the same output as
                       without it, and stdout is unchanged
  --check              check the script without running it: its syntax, the
                       load-time rules and its imports. Prints nothing when
                       it would run; else the error the run would stop at,
                       on stderr, with exit code 1

  Exit codes: 0 the run completed, 1 it failed or was refused, 2 bad usage.
  --module-root <dir>  root used to resolve imported module paths (defaults
                       to the entry file's directory, or the current directory)
  --dap                Debug Adapter Protocol server on stdio (for IDEs;
                       the script arrives via the DAP launch request).
                       --show-shell and --show-result apply to that script
  --lsp                Language Server Protocol server on stdio (for editors:
                       diagnostics, semantic tokens, completion, signature
                       help, hover, go to definition, formatting). Imports
                       resolve from --module-root, else from each document's
                       directory
  -v, --version        print version and exit
  -h, --help           print this help and exit";

/// This build's version (the CLI package version).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The build kind shown by `--version` (floe convention, docs/PORTING_PLAN.ko.md M8).
pub fn build_kind() -> &'static str {
    if cfg!(target_env = "musl") {
        "musl-static"
    } else if cfg!(target_env = "gnu") {
        "gnu"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        std::env::consts::OS
    }
}

/// `propertee2 <version> (<kind>)` — Java prints `propertee2 <version>`; the build kind is the
/// floe convention the deployment plan asks for.
pub fn version_line() -> String {
    format!("propertee2 {VERSION} ({})", build_kind())
}

/// What the command line asks for.
#[derive(Debug)]
pub enum Invocation {
    /// `-h`/`--help`: usage on stdout, exit 0.
    Help,
    /// `-v`/`--version`: the version line on stdout, exit 0.
    Version,
    /// `--dap`: the Debug Adapter Protocol server on stdio. The script, its props and its
    /// arguments arrive in the launch request; `--show-shell` and `--show-result` (Java 0.58.0)
    /// come from this command line, where an IDE keeps them among the runtime's arguments and its
    /// plain run finds them too.
    Dap {
        /// `--show-shell`: what SHELL commands print goes out as `stderr` output events while they
        /// run.
        show_shell: bool,
        /// `--show-result`: the script's result follows its output, as one more `stdout` line.
        show_result: bool,
    },
    /// `--lsp` (this build's own): the Language Server Protocol server on stdio.
    Lsp {
        /// `--module-root <dir>`: where the documents' imports resolve.
        module_root: Option<String>,
    },
    /// Bad usage: `propertee2: <message>` and the usage on stderr, exit 2.
    Usage(String),
    /// A script run or the REPL.
    Run(Options),
}

/// The options of a script run or REPL session.
#[derive(Debug, Default)]
pub struct Options {
    /// `-p` host-injected properties.
    pub props: Obj,
    /// The script path, as given.
    pub file: Option<String>,
    /// `-i`: run the script in a REPL session, then stay in the REPL.
    pub interactive: bool,
    /// `--result-only`.
    pub result_only: bool,
    /// `--show-result` (Java 0.55.0): the run as usual, then the line `--result-only` would print;
    /// in a REPL session (Java 0.58.0), after each script it runs (`-i`, `:run`, `:debug`).
    pub show_result: bool,
    /// `--show-shell` (0.48.0): what SHELL commands print also goes to stderr while they run.
    pub show_shell: bool,
    /// `--check` (Java 0.54.0, which took it from here): check the script — syntax, load-time
    /// rules, imports — without running it.
    pub check: bool,
    /// `--module-root <dir>`, as given.
    pub module_root: Option<String>,
    /// Arguments after the script (`_ARGS`).
    pub script_args: Vec<String>,
}

impl Options {
    /// Java: `file == null || interactive` starts the REPL (bare `propertee2`, or `-i script`).
    pub fn is_repl(&self) -> bool {
        self.file.is_none() || self.interactive
    }
}

/// Java `Main.main`'s option loop, then `--lsp` (this build's), `--dap`, and the `--show-result`,
/// `--check` and `--result-only` checks after it, in that order.
pub fn parse(args: &[String]) -> Invocation {
    let mut opts = Options::default();
    let mut dap = false;
    let mut lsp = false;
    // an option `--lsp` does not take (all but `--module-root`), or a script
    let mut not_for_lsp = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if opts.file.is_some() {
            opts.script_args.push(a.clone());
            i += 1;
            continue;
        }
        if !matches!(a.as_str(), "--lsp" | "--module-root") {
            not_for_lsp = true;
        }
        match a.as_str() {
            "-h" | "--help" => return Invocation::Help,
            "-v" | "--version" => return Invocation::Version,
            "-p" | "--props" => {
                if i + 1 >= args.len() {
                    return Invocation::Usage(format!("missing JSON object after {a}"));
                }
                i += 1;
                match parse_props(&args[i]) {
                    Ok(props) => opts.props = props,
                    Err(message) => return Invocation::Usage(message),
                }
            }
            "-i" | "--interactive" => opts.interactive = true,
            "--result-only" => opts.result_only = true,
            "--show-result" => opts.show_result = true,
            "--show-shell" => opts.show_shell = true,
            "--check" => opts.check = true,
            "--module-root" => {
                if i + 1 >= args.len() {
                    return Invocation::Usage("missing directory after --module-root".to_string());
                }
                i += 1;
                opts.module_root = Some(args[i].clone());
            }
            "--dap" => dap = true,
            "--lsp" => lsp = true,
            _ => {
                if a.starts_with('-') {
                    return Invocation::Usage(format!("unknown option: {a}"));
                }
                opts.file = Some(a.clone());
            }
        }
        i += 1;
    }
    if lsp {
        if not_for_lsp {
            return Invocation::Usage("--lsp takes no script and no other option but --module-root".to_string());
        }
        return Invocation::Lsp { module_root: opts.module_root };
    }
    if dap {
        return Invocation::Dap { show_shell: opts.show_shell, show_result: opts.show_result };
    }
    if opts.show_result && (opts.result_only || opts.check) {
        return Invocation::Usage("--show-result cannot be combined with --result-only or --check".to_string());
    }
    if opts.check && (opts.file.is_none() || opts.interactive || opts.result_only) {
        return Invocation::Usage("--check needs a script file and cannot be combined with -i or --result-only".to_string());
    }
    if opts.result_only && (opts.file.is_none() || opts.interactive) {
        return Invocation::Usage("--result-only needs a script file and cannot be combined with -i".to_string());
    }
    Invocation::Run(opts)
}

/// Java `Main.parseProps`: the `-p` value must be a JSON object, and one whose numbers can all be
/// represented — a numeral too large is refused, as `JSON_PARSE` refuses it (spec v0.35.0).
pub fn parse_props(text: &str) -> Result<Obj, String> {
    let parsed = json::parse(text).map_err(|e| format!("-p value is not valid JSON: {}", e.message))?;
    let Value::Object(o) = &parsed else {
        return Err("-p value must be a JSON object".to_string());
    };
    match format::first_non_finite(&parsed, "props") {
        Ok(None) => Ok(o.snapshot()),
        Ok(Some(big)) => Err(format!("-p value: {} is a number too large to represent", big.path)),
        Err(e) => Err(format!("-p value: {}", e.message)), // never: a value just parsed does not contain itself
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Invocation {
        parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    fn opts(args: &[&str]) -> Options {
        match run(args) {
            Invocation::Run(o) => o,
            other => panic!("expected Run, got {other:?}"),
        }
    }

    fn usage(args: &[&str]) -> String {
        match run(args) {
            Invocation::Usage(m) => m,
            other => panic!("expected Usage, got {other:?}"),
        }
    }

    #[test]
    fn options_stop_at_the_script() {
        let o = opts(&["-p", r#"{"a":1}"#, "--module-root", "m", "s.tee", "-h", "--bogus", "x"]);
        assert_eq!(o.file.as_deref(), Some("s.tee"));
        assert_eq!(o.script_args, vec!["-h", "--bogus", "x"]);
        assert_eq!(o.module_root.as_deref(), Some("m"));
        assert_eq!(o.props.get("a").and_then(Value::as_f64), Some(1.0));
        assert!(!o.is_repl());
        // -i after the script is an argument, not an option
        let o = opts(&["--result-only", "x.tee", "-i"]);
        assert!(o.result_only && !o.interactive && o.script_args == vec!["-i"]);
        // so is --show-shell (Java CliTest.showShellIsACommandLineOption)
        let o = opts(&["--show-shell", "x.tee", "--show-shell"]);
        assert!(o.show_shell && o.script_args == vec!["--show-shell"]);
        assert!(!opts(&["x.tee", "--show-shell"]).show_shell);
        assert!(opts(&["--show-shell"]).show_shell && opts(&["--show-shell"]).is_repl());
    }

    #[test]
    fn repl_modes() {
        assert!(opts(&[]).is_repl());
        assert!(opts(&["-i"]).is_repl());
        let o = opts(&["--interactive", "s.tee", "a"]);
        assert!(o.is_repl() && o.file.as_deref() == Some("s.tee") && o.script_args == vec!["a"]);
    }

    #[test]
    fn immediate_actions_win_in_order() {
        assert!(matches!(run(&["-i", "--module-root", "x", "-h", "--bogus"]), Invocation::Help));
        assert!(matches!(run(&["-v", "-p"]), Invocation::Version));
        assert!(matches!(run(&["--dap", "-h"]), Invocation::Help));
        assert_eq!(usage(&["-p", "[1]", "-h"]), "-p value must be a JSON object");
        assert_eq!(usage(&["--bogus", "-h"]), "unknown option: --bogus");
    }

    /// `--lsp` (this build's own) takes `--module-root` and nothing else: no other option and no
    /// script. The options that act at once still do; after the script it is a script argument.
    #[test]
    fn lsp_takes_a_module_root_only() {
        let lsp = |args: &[&str]| match run(args) {
            Invocation::Lsp { module_root } => module_root,
            other => panic!("expected Lsp, got {other:?}"),
        };
        assert_eq!(lsp(&["--lsp"]), None);
        assert_eq!(lsp(&["--module-root", "m", "--lsp"]), Some("m".to_string()));
        assert_eq!(lsp(&["--lsp", "--module-root", "m"]), Some("m".to_string()));
        let refused = "--lsp takes no script and no other option but --module-root";
        for args in [
            &["--lsp", "s.tee"][..],
            &["--lsp", "--dap"],
            &["--dap", "--lsp"],
            &["-p", "{}", "--lsp"],
            &["--lsp", "-i"],
            &["--lsp", "--check"],
            &["--lsp", "--result-only"],
            &["--lsp", "--show-result"],
            &["--show-shell", "--lsp"],
        ] {
            assert_eq!(usage(args), refused, "{args:?}");
        }
        assert_eq!(usage(&["--lsp", "--bogus"]), "unknown option: --bogus");
        assert_eq!(usage(&["--lsp", "--module-root"]), "missing directory after --module-root");
        assert!(matches!(run(&["--lsp", "-h"]), Invocation::Help));
        assert!(matches!(run(&["--lsp", "-v"]), Invocation::Version));
        assert_eq!(opts(&["s.tee", "--lsp"]).script_args, vec!["--lsp"]);
    }

    /// `--dap` is parsed like the other options (Java 0.58.0; until then it started the server
    /// ignoring what followed): an unknown option after it is a usage error, and after the loop it
    /// wins over the other modes' checks. Of the rest the server takes `--show-shell` and
    /// `--show-result`; after the script `--dap` is a script argument.
    #[test]
    fn dap_is_an_option_like_the_others() {
        let dap = |args: &[&str]| match run(args) {
            Invocation::Dap { show_shell, show_result } => (show_shell, show_result),
            other => panic!("expected Dap, got {other:?}"),
        };
        assert_eq!(dap(&["--dap"]), (false, false));
        assert_eq!(dap(&["-p", "{}", "--dap", "--module-root", "m"]), (false, false));
        assert_eq!(dap(&["--show-shell", "--dap"]), (true, false));
        assert_eq!(dap(&["--dap", "--show-result"]), (false, true));
        assert_eq!(dap(&["--show-result", "--show-shell", "--dap"]), (true, true));
        // the checks of the other modes come after it
        assert_eq!(dap(&["--dap", "--check"]), (false, false));
        assert_eq!(dap(&["--dap", "--result-only", "--show-result"]), (false, true));
        assert_eq!(dap(&["-i", "--dap", "s.tee", "--show-shell"]), (false, false));
        assert_eq!(usage(&["--dap", "--bogus"]), "unknown option: --bogus");
        assert_eq!(usage(&["--dap", "-p"]), "missing JSON object after -p");
        assert_eq!(usage(&["--dap", "-p", "[1]"]), "-p value must be a JSON object");
        assert_eq!(opts(&["s.tee", "--dap"]).script_args, vec!["--dap"]);
    }

    #[test]
    fn usage_errors() {
        assert_eq!(usage(&["--bogus"]), "unknown option: --bogus");
        assert_eq!(usage(&["--"]), "unknown option: --");
        assert_eq!(usage(&["-"]), "unknown option: -");
        assert_eq!(usage(&["-p"]), "missing JSON object after -p");
        assert_eq!(usage(&["--props"]), "missing JSON object after --props");
        assert_eq!(usage(&["-p", "[1]"]), "-p value must be a JSON object");
        assert_eq!(usage(&["-p", "null"]), "-p value must be a JSON object");
        assert_eq!(usage(&["--props", "1"]), "-p value must be a JSON object");
        assert_eq!(usage(&["-p", "{bad"]), "-p value is not valid JSON: Invalid JSON: expected object key at position 1");
        assert_eq!(usage(&["-p", "{} x"]), "-p value is not valid JSON: Invalid JSON: trailing characters at position 3");
        assert_eq!(usage(&["-p", ""]), "-p value is not valid JSON: Invalid JSON: unexpected end of input at position 0");
        assert_eq!(usage(&["-p", r#"{"a":1-2}"#]), "-p value is not valid JSON: Invalid JSON: expected ',' or '}' at position 6");
        assert_eq!(usage(&["-p", r#"{"a":.5}"#]), "-p value is not valid JSON: Invalid JSON: invalid number at position 5");
        assert_eq!(usage(&["--module-root"]), "missing directory after --module-root");
        let both = "--result-only needs a script file and cannot be combined with -i";
        assert_eq!(usage(&["--result-only"]), both);
        assert_eq!(usage(&["-i", "--result-only", "x.tee"]), both);
    }

    /// `--check` needs the script and runs nothing else: not with `-i`, not with
    /// `--result-only`; after the script it is an argument like any other.
    #[test]
    fn check_needs_a_script_alone() {
        let o = opts(&["--check", "--module-root", "m", "-p", "{}", "--show-shell", "s.tee", "a", "--check"]);
        assert!(o.check && !o.is_repl() && o.file.as_deref() == Some("s.tee"));
        assert_eq!(o.script_args, vec!["a", "--check"]);
        assert!(!opts(&["s.tee", "--check"]).check);
        let alone = "--check needs a script file and cannot be combined with -i or --result-only";
        assert_eq!(usage(&["--check"]), alone);
        assert_eq!(usage(&["--check", "-i", "s.tee"]), alone);
        assert_eq!(usage(&["-i", "--check"]), alone);
        assert_eq!(usage(&["--result-only", "--check", "s.tee"]), alone);
        assert_eq!(usage(&["--check", "--result-only"]), alone);
        // the options that act at once still win, and the usual usage errors come first
        assert!(matches!(run(&["--check", "-h"]), Invocation::Help));
        assert!(matches!(run(&["--check", "--dap"]), Invocation::Dap { .. }));
        assert_eq!(usage(&["--check", "-p"]), "missing JSON object after -p");
    }

    /// `--show-result` (Java 0.55.0) goes with `--show-shell`, and since Java 0.58.0 with `-i` and
    /// the REPL, but not with `--result-only` or `--check`; its check comes before theirs. After the
    /// script it is an argument (Java `CliTest.showResultIsACommandLineOption`).
    #[test]
    fn show_result_goes_with_every_mode_but_result_only_and_check() {
        let o = opts(&["--show-result", "--show-shell", "-p", "{}", "s.tee", "a", "--show-result"]);
        assert!(o.show_result && o.show_shell && !o.is_repl() && !o.result_only && !o.check);
        assert_eq!(o.script_args, vec!["a", "--show-result"]);
        assert!(!opts(&["s.tee", "--show-result"]).show_result);
        let o = opts(&["--show-result"]);
        assert!(o.show_result && o.is_repl() && o.file.is_none());
        let o = opts(&["-i", "--show-result", "s.tee"]);
        assert!(o.show_result && o.is_repl() && o.file.as_deref() == Some("s.tee"));
        let alone = "--show-result cannot be combined with --result-only or --check";
        assert_eq!(usage(&["--result-only", "--show-result", "x.tee"]), alone);
        assert_eq!(usage(&["--show-result", "--result-only"]), alone);
        assert_eq!(usage(&["--show-result", "-i", "--result-only", "s.tee"]), alone);
        assert_eq!(usage(&["--check", "--show-result", "s.tee"]), alone);
        assert_eq!(usage(&["--show-result", "--check"]), alone);
        assert_eq!(usage(&["-i", "--check", "--show-result"]), alone);
        assert!(matches!(run(&["--show-result", "-h"]), Invocation::Help));
        assert!(matches!(run(&["--show-result", "--dap"]), Invocation::Dap { show_result: true, .. }));
        assert_eq!(usage(&["--show-result", "-p"]), "missing JSON object after -p");
    }

    /// Spec v0.35.0: a numeral too large to represent is refused, as JSON_PARSE refuses it — the
    /// first one, by the path a script would reach it by; one that is not in the value is not.
    #[test]
    fn props_numbers_must_be_representable() {
        assert_eq!(usage(&["-p", r#"{"x": 1e999}"#]), "-p value: props.x is a number too large to represent");
        assert_eq!(usage(&["-p", r#"{"a":{"b c":[1,2,-1e400]}}"#]), "-p value: props.a.\"b c\".3 is a number too large to represent");
        assert_eq!(usage(&["-p", r#"{"x": 1e999, "y": 01}"#]), "-p value is not valid JSON: Invalid JSON: expected ',' or '}' at position 19");
        assert_eq!(usage(&["-p", "[1e999]"]), "-p value must be a JSON object");
        let o = opts(&["-p", r#"{"x":1e999,"x":1,"tiny":1e-999,"big":9007199254740992,"max":9007199254740991}"#]);
        assert!(matches!(o.props.get("x"), Some(Value::Int(1)))); // a repeated key takes the last value
        assert!(matches!(o.props.get("tiny"), Some(Value::Dec(d)) if *d == 0.0));
        assert!(matches!(o.props.get("big"), Some(Value::Dec(d)) if *d == 9007199254740992.0));
        assert!(matches!(o.props.get("max"), Some(Value::Int(9007199254740991))));
    }

    /// The path is the one a script would reach the number by: a key that is not a plain name is
    /// written as JSON writes a string, an array member is its 1-based index; the first such
    /// number in document order is the one named.
    #[test]
    fn props_number_too_large_is_named_by_its_path() {
        let refused = |path: &str| format!("-p value: {path} is a number too large to represent");
        assert_eq!(usage(&["-p", r#"{"x":-1e999}"#]), refused("props.x"));
        assert_eq!(usage(&["-p", r#"{"a":1e308,"b":[{"c":-1E+999}]}"#]), refused("props.b.1.c"));
        assert_eq!(usage(&["-p", r#"{"my key":[1e999]}"#]), refused(r#"props."my key".1"#));
        assert_eq!(usage(&["-p", r#"{"":1e999}"#]), refused(r#"props."""#));
        assert_eq!(usage(&["-p", r#"{"9a":1e999}"#]), refused(r#"props."9a""#));
        assert_eq!(usage(&["-p", r#"{"_a9":1e999}"#]), refused("props._a9"));
        assert_eq!(usage(&["-p", r#"{"b":{"z":1},"a":[1e999],"c":1e999}"#]), refused("props.a.1"));
        // what is not JSON is said first; the largest decimals are numbers like any other
        assert_eq!(usage(&["-p", r#"{"x":1e999"#]), "-p value is not valid JSON: Invalid JSON: unexpected end of input at position 10");
        let o = opts(&["-p", r#"{"big":1.7976931348623157e308,"n":123456789012345678901234567890}"#]);
        assert_eq!(o.props.get("big").and_then(Value::as_f64), Some(f64::MAX));
        assert_eq!(o.props.get("n").and_then(Value::as_f64), Some(1.2345678901234568e29));
    }

    #[test]
    fn later_props_and_roots_win() {
        let o = opts(&["-p", r#"{"a":1}"#, "--props", r#"{"b":2}"#, "--module-root", "a", "--module-root", "b"]);
        assert!(o.props.get("a").is_none() && o.props.get("b").is_some());
        assert_eq!(o.module_root.as_deref(), Some("b"));
    }

    #[test]
    fn version_line_names_the_build_kind() {
        let v = version_line();
        assert!(v.starts_with(&format!("propertee2 {VERSION} (")), "{v}");
        assert!(v.ends_with(')'));
        if cfg!(target_os = "macos") {
            assert_eq!(v, format!("propertee2 {VERSION} (macos)"));
        }
    }
}
