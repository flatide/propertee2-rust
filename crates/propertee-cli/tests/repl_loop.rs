//! The REPL loop and its `debug>` console in-process, against a fake session whose snippets
//! answer with canned values and whose `debug` breaks hand the console fake frames — the loop's
//! own logic (prompts, continuation, commands, echo and error reporting, the console's commands)
//! without the interpreter. Expected texts are the Java reference's (see `repl.rs` for the same
//! scenarios end to end). The fake frames and errors carry columns as the engine does, from 0;
//! every text shows them from 1 (spec v0.37.0).

mod common;
use common::*;
use propertee_cli::breakpoints::BreakpointBook;
use propertee_cli::console::{shared_input, Capture, Output};
use propertee_cli::debug_console::{self, DebugConsole};
use propertee_cli::repl::{self, repl_loop, ReplIo, ReplSession};
use propertee_core::interp::{BreakReason, BreakReply, Breakpoints, DebugCommand, DebugHandler, EvalError};
use propertee_core::value::Value;
use propertee_core::{EngineError, HandlerOutcome, SyntaxError, TeeError};
use std::collections::BTreeSet;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

type Answer = Box<dyn FnMut(&str, bool, &mut DebugConsole, &Output) -> Result<Option<Value>, EngineError>>;

/// A session whose `eval_with` is a closure (it may break into the console).
struct FakeSession {
    console: DebugConsole,
    out: Output,
    answer: Answer,
    calls: Vec<(String, bool)>,
}

impl ReplSession for FakeSession {
    fn eval_with(&mut self, source: &str, pause_at_entry: bool) -> Result<Option<Value>, EngineError> {
        self.calls.push((source.to_string(), pause_at_entry));
        (self.answer)(source, pause_at_entry, &mut self.console, &self.out)
    }

    fn result(&self) -> Result<Value, TeeError> {
        Ok(Value::empty_object())
    }
}

struct Ran {
    out: String,
    err: String,
    calls: Vec<(String, bool)>,
    live: Breakpoints,
}

fn repl_with(
    input: &str,
    interactive: bool,
    preload: Option<&str>,
    answer: impl FnMut(&str, bool, &mut DebugConsole, &Output) -> Result<Option<Value>, EngineError> + 'static,
) -> Ran {
    let out = Capture::new();
    let err = Capture::new();
    let io = ReplIo {
        input: shared_input(Cursor::new(input.as_bytes().to_vec())),
        out: out.output(),
        err: err.output(),
        interactive,
    };
    let live: Breakpoints = Arc::new(Mutex::new(BTreeSet::new()));
    let book = BreakpointBook::new(live.clone());
    let mut session = FakeSession {
        console: DebugConsole::new(book.clone(), io.clone(), "<memory>"),
        out: io.out.clone(),
        answer: Box::new(answer),
        calls: Vec::new(),
    };
    repl_loop(&mut session, &book, &io, "9.9.9", preload, false).unwrap();
    Ran { out: out.text(), err: err.text(), calls: session.calls, live }
}

/// A REPL whose snippets echo nothing.
fn repl(input: &str) -> Ran {
    repl_with(input, false, None, |_, _, _, _| Ok(None))
}

fn calls(r: &Ran) -> Vec<&str> {
    r.calls.iter().map(|(s, _)| s.as_str()).collect()
}

/// Break into the console with `frame`; the command it resumed with.
fn brk(console: &mut DebugConsole, mut frame: FakeFrame) -> DebugCommand {
    match console.on_break(&mut frame) {
        BreakReply::Resume(cmd) => cmd,
        BreakReply::Later(_) => panic!("the console answers synchronously"),
    }
}

fn runtime(message: &str, line: i32, col: i32) -> TeeError {
    TeeError::at(message, line, col)
}

const EXPECTING_EXPR: &str = "{'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}";

// ---- the pt> loop -------------------------------------------------------------------------------

/// Java `ReplTest.statePersistsAndExpressionsEcho`.
#[test]
fn expressions_echo_and_statements_do_not() {
    let r = repl_with("x = 10\nx + 5\nPRINT(x)\n", false, None, |src, _, _, out| match src {
        "x + 5\n" => Ok(Some(int(15))),
        "PRINT(x)\n" => {
            out.println("10");
            Ok(None)
        }
        _ => Ok(None),
    });
    assert_eq!(r.out, "15\n10\n");
    assert_eq!(r.err, "");
    assert_eq!(calls(&r), vec!["x = 10\n", "x + 5\n", "PRINT(x)\n"]);
    assert!(r.calls.iter().all(|(_, pause)| !pause));
}

/// Java `ReplTest.unclosedBlockContinuesUntilEnd`: the block arrives as one snippet.
#[test]
fn unclosed_block_continues_until_end() {
    let r = repl("function f(n) do\n    return n * 2\nend\nf(21)\n");
    assert_eq!(calls(&r), vec!["function f(n) do\n    return n * 2\nend\n", "f(21)\n"]);
    assert_eq!(r.err, "");
}

/// Java `ReplTest.blankLineAbandonsAnUnfinishedInput`.
#[test]
fn blank_line_abandons_an_unfinished_input() {
    let r = repl("if true then\n\n1 + 1\n");
    assert_eq!(r.err, "propertee2: syntax error at 3:1 - mismatched input '<EOF>' expecting {'elseif', 'else', 'end'}\n");
    assert_eq!(calls(&r), vec!["1 + 1\n"]);
}

/// Java `ReplTest.definiteSyntaxErrorReportsWithoutContinuation`.
#[test]
fn definite_syntax_error_reports_without_continuation() {
    let r = repl("x = )\n7\n");
    assert_eq!(r.err, format!("propertee2: syntax error at 1:5 - mismatched input ')' expecting {EXPECTING_EXPR}\n"));
    assert_eq!(calls(&r), vec!["7\n"]);
}

/// A syntax error inside a continuation abandons the whole buffer.
#[test]
fn syntax_error_inside_a_continuation_abandons_the_buffer() {
    let r = repl("loop i in [1..2] do\nx = )\n1\n");
    assert_eq!(r.err, format!("propertee2: syntax error at 2:5 - mismatched input ')' expecting {EXPECTING_EXPR}\n"));
    assert_eq!(calls(&r), vec!["1\n"]);
}

/// Java `ReplTest.exitCommandStopsTheLoop`, and `:quit`.
#[test]
fn exit_and_quit_stop_the_loop() {
    assert_eq!(calls(&repl("1 + 1\n:exit\n99\n")), vec!["1 + 1\n"]);
    assert_eq!(calls(&repl("1\n:quit\n2\n")), vec!["1\n"]);
    // inside a continuation `:exit` is just input
    let r = repl("if true then\n:exit\nend\n");
    assert!(r.err.starts_with("propertee2: syntax error at 2:1 - mismatched input ':' expecting {'elseif', 'else', 'end'}\n"), "{}", r.err);
}

#[test]
fn help_text() {
    let r = repl(":help\n");
    assert_eq!(
        r.out,
        concat!(
            "ProperTee REPL. Statements run as typed; globals and functions persist.\n",
            "An unclosed block (if/loop/function ... end) continues on the next line;\n",
            "a blank line abandons an unfinished input. The value of a trailing bare\n",
            "expression is echoed as JSON ({} is not). A debug statement opens the\n",
            "debugger.\n",
            "  :help          this help\n",
            "  :load <file>   load a script for :run/:debug/:list without running it\n",
            "  :run [file]    run a script in this session (defaults to the loaded one)\n",
            "  :debug [file]  run it paused at its first statement (same default)\n",
            "  :list [file]   show a script with line numbers (same default)\n",
            "  :b [line]      list breakpoints / add one (breaks in the debugger)\n",
            "  :bd [line]     delete one breakpoint / all of them\n",
            "  :exit, :quit   leave the REPL (Ctrl-D also works)\n",
        )
    );
    assert_eq!(format!("{}\n", repl::HELP), r.out);
}

/// Java `ReplTest.breakpointListAndClearAll`.
#[test]
fn breakpoint_list_and_clear_all() {
    let r = repl(":b\n:b 5\n:b 3\n:b\n:bd\n:b\n");
    assert_eq!(
        r.out,
        "(no breakpoints)\nbreakpoint added at line 5\nbreakpoint added at line 3\nbreakpoints: 3, 5\nall breakpoints deleted\n(no breakpoints)\n"
    );
    assert!(r.live.lock().unwrap().is_empty());
}

/// Java `Set<Integer>` semantics: signs, zero, negatives, overflow.
#[test]
fn breakpoint_edge_arguments() {
    let r = repl(":b x\n:b -3\n:b +4\n:b 0\n:b 2147483648\n:b\n:bd -3\n:bd 9\n:b\n");
    assert_eq!(
        r.out,
        concat!(
            "breakpoint added at line -3\n",
            "breakpoint added at line 4\n",
            "breakpoint added at line 0\n",
            "breakpoints: -3, 0, 4\n",
            "breakpoint deleted at line -3\n",
            "no breakpoint at line 9\n",
            "breakpoints: 0, 4\n",
        )
    );
    assert_eq!(r.err, "propertee2: not a line number: x\npropertee2: not a line number: 2147483648\n");
    assert_eq!(*r.live.lock().unwrap(), BTreeSet::from([0, 4]));
}

#[test]
fn whitespace_lines_and_trimmed_commands() {
    let r = repl_with("   \n  :b 4  \n\t:b\n 1 + 2 \n", false, None, |src, _, _, _| {
        Ok((src == " 1 + 2 \n").then(|| int(3)))
    });
    assert_eq!(r.out, "breakpoint added at line 4\nbreakpoints: 4\n3\n");
    assert_eq!(calls(&r), vec![" 1 + 2 \n"]);
}

/// `:load<TAB>file` is not the `:load` command (Java matches `":load "` exactly).
#[test]
fn tab_separated_commands_are_input() {
    let r = repl(":load\tx.tee\n:b\t3\n:exit\n");
    let e = "propertee2: syntax error at 1:1 - extraneous input ':' expecting {<EOF>, '(', '-', '{', '[', 'if', 'loop', 'break', 'continue', 'function', 'thread', 'return', 'not', 'true', 'false', 'null', 'multi', 'debug', 'import', 'onerror', 'onstop', '::', ID, INTEGER, STRING}\n";
    assert_eq!(r.err, format!("{e}{e}"));
    assert!(r.calls.is_empty());
}

#[test]
fn crlf_input_lines() {
    let r = repl("x = 1\r\nx + 1\r\nif x == 1 then\r\nPRINT(\"crlf\")\r\nend\r\n");
    assert_eq!(calls(&r), vec!["x = 1\n", "x + 1\n", "if x == 1 then\nPRINT(\"crlf\")\nend\n"]);
}

/// The echo: PRINT display form, `{}` suppressed, a display failure reported as a runtime error.
#[test]
fn echo_display_forms() {
    let r = repl_with("a\nb\nc\nd\ne\nf\ng\nh\ni\n", false, None, |src, _, _, _| {
        Ok(Some(match src {
            "a\n" => s("s"),
            "b\n" => j(r#"[1, "a", [true, null]]"#),
            "c\n" => j("{}"),
            "d\n" => j(r#"{"k": 1, "s": "v"}"#),
            "e\n" => Value::Null,
            "f\n" => Value::Dec(2.5),
            "g\n" => Value::Dec(5.0),
            "h\n" => j("[]"),
            _ => Value::Bool(true),
        }))
    });
    assert_eq!(r.out, "\"s\"\n[1,\"a\",[true,null]]\n{\"k\":1,\"s\":\"v\"}\nnull\n2.5\n5\n[]\ntrue\n");
}

/// Java `ReplTest.runtimeErrorPrintsAndSessionContinues` + the debugger-quit line.
#[test]
fn errors_are_reported_and_the_session_continues() {
    let r = repl_with("nope + 1\nq\nlast\n", false, None, |src, _, _, _| match src {
        "nope + 1\n" => Err(EngineError::Runtime(runtime("Variable 'nope' is not defined", 1, 0))),
        "q\n" => Err(EngineError::DebugQuit),
        _ => Ok(Some(s("still alive"))),
    });
    assert_eq!(
        r.out,
        "Runtime error: Runtime Error at line 1:1: Variable 'nope' is not defined\ndebug: run aborted; session state kept\n\"still alive\"\n"
    );
    assert_eq!(r.err, "");
}

/// A failure the input's own `onerror` handler followed (spec v0.37.0): the session reported it
/// before the handler ran, so the loop prints nothing more — not the error again, and not the
/// value the handler returned — whichever way the handler ended.
#[test]
fn a_handled_error_is_not_printed_again() {
    let error = || runtime("Division by zero", 4, 4);
    let r = repl_with("returned\nfailed\nstopped\nlast\n", false, None, move |src, _, _, out| {
        let handler = match src {
            "returned\n" => HandlerOutcome::Returned(int(99)),
            "failed\n" => HandlerOutcome::Failed(runtime("Variable 'nope' is not defined", 2, 8)),
            "stopped\n" => HandlerOutcome::Stopped,
            _ => return Ok(Some(s("still alive"))),
        };
        // the session's failure reporter, then the handler's own output
        out.println(&format!("Runtime error: {}", error().positioned()));
        out.println("handler ran");
        Err(EngineError::Handled { error: error(), handler })
    });
    let reported = "Runtime error: Runtime Error at line 4:5: Division by zero\nhandler ran\n";
    assert_eq!(r.out, format!("{reported}{reported}{reported}\"still alive\"\n"));
    assert_eq!(r.err, "");
}

/// Prompts and the banner only on a terminal; EOF ends the line.
#[test]
fn interactive_prompts_banner_and_eof_newline() {
    let r = repl_with("1\nif true then\nend\n", true, None, |src, _, _, _| Ok((src == "1\n").then(|| int(1))));
    assert_eq!(
        r.out,
        "propertee2 9.9.9 REPL — :help for commands, :exit or Ctrl-D to quit\npt> 1\npt> ...> pt> \n"
    );
    // :exit prints no newline
    let r = repl_with(":exit\n", true, None, |_, _, _, _| Ok(None));
    assert_eq!(r.out, "propertee2 9.9.9 REPL — :help for commands, :exit or Ctrl-D to quit\npt> ");
}

// ---- :load / :run / :debug / :list ----------------------------------------------------------------

fn loaded(path: &str) -> String {
    format!("loaded {path} — :run runs it, :debug pauses at its first statement\n")
}

/// Java `ReplTest.runReexecutesTheLastLoadedScript` / `loadOnlyLoadsAndRunRunsTheLoadedScript`.
#[test]
fn load_only_loads_and_run_reruns() {
    let dir = TempDir::new("load-run");
    dir.write("h.tee", "::hits = ::hits + 1\nPRINT(::hits)\n");
    let h = dir.file("h.tee");
    let r = repl(&format!(":load {h}\n:run\n:run\n:debug\n"));
    assert_eq!(r.out, loaded(&h));
    let src = "::hits = ::hits + 1\nPRINT(::hits)\n".to_string();
    assert_eq!(r.calls, vec![(src.clone(), false), (src.clone(), false), (src, true)]);
}

/// Java `ReplTest.runTakesAnExplicitPathAndRemembersIt` / `listDoesNotChangeTheReRunTarget`.
#[test]
fn run_takes_an_explicit_path_and_list_only_peeks() {
    let dir = TempDir::new("run-path");
    dir.write("a.tee", "PRINT(\"a\")\n");
    dir.write("b.tee", "PRINT(\"b\")\n");
    let (a, b) = (dir.file("a.tee"), dir.file("b.tee"));
    let r = repl(&format!(":load {a}\n:run {b}\n:run\n"));
    assert_eq!(calls(&r), vec!["PRINT(\"b\")\n", "PRINT(\"b\")\n"]);
    let r = repl(&format!(":load {a}\n:list {b}\n:run\n"));
    assert_eq!(r.out, format!("{} 1  PRINT(\"b\")\n", loaded(&a)));
    assert_eq!(calls(&r), vec!["PRINT(\"a\")\n"]);
}

/// Java `ReplTest.listShowsTheLoadedScriptWithLineNumbers` / `listMarksBreakpointLinesAndTakesAnExplicitPath`.
#[test]
fn list_numbers_lines_and_marks_breakpoints() {
    let dir = TempDir::new("list");
    dir.write("l.tee", "x = 1\nfunction f(n) do\n    return n\nend\nPRINT(f(x))\n");
    let l = dir.file("l.tee");
    let r = repl(&format!(":load {l}\n:b 2\n:b 5\n:list\n"));
    assert_eq!(
        r.out,
        format!(
            "{}breakpoint added at line 2\nbreakpoint added at line 5\n 1  x = 1\n 2* function f(n) do\n 3      return n\n 4  end\n 5* PRINT(f(x))\n",
            loaded(&l)
        )
    );
}

#[test]
fn list_edge_files() {
    let dir = TempDir::new("list-edge");
    dir.write("empty.tee", "");
    dir.write("nl.tee", "\n");
    dir.write("crlf.tee", "a = 1\r\nb = 2\r\n");
    dir.write("ten.tee", (1..=10).map(|i| format!("x{i} = {i}\n")).collect::<String>());
    dir.write("noeol.tee", "a\n\nb");
    let r = repl(&format!(
        ":list {}\n:list {}\n:list {}\n:list {}\n:list {}\n",
        dir.file("empty.tee"),
        dir.file("nl.tee"),
        dir.file("crlf.tee"),
        dir.file("ten.tee"),
        dir.file("noeol.tee")
    ));
    let ten: String = (1..=10).map(|i| format!("{i:>2}  x{i} = {i}\n")).collect();
    assert_eq!(r.out, format!(" 1  a = 1\r\n 2  b = 2\r\n{ten} 1  a\n 2  \n 3  b\n"));
}

/// Java `ReplTest.loadReportsASyntaxErrorButKeepsTheTarget` / missing files / usage errors.
#[test]
fn load_and_list_errors() {
    let dir = TempDir::new("load-errors");
    dir.write("se.tee", "PRINT(\"ran\")\nx = )\n");
    let se = dir.file("se.tee");
    let r = repl(&format!(":load {se}\n:list\n:run\n"));
    let syntax = format!("propertee2: {se}: syntax error at 2:5 - mismatched input ')' expecting {EXPECTING_EXPR}\n");
    assert_eq!(r.out, " 1  PRINT(\"ran\")\n 2  x = )\n");
    assert_eq!(r.err, format!("{syntax}{syntax}"));
    assert!(r.calls.is_empty());

    let nope = dir.file("nope.tee");
    let r = repl(&format!(":load {nope}\n:list\n:run\n:debug\n:list {}\n", dir.str()));
    let missing = format!("propertee2: cannot read {nope}: {nope}\n");
    assert_eq!(r.err, format!("{missing}{missing}{missing}{missing}propertee2: cannot read {}: Is a directory\n", dir.str()));

    let r = repl(":load\n:load   \n:run\n:debug\n:list\n");
    assert_eq!(
        r.err,
        concat!(
            "propertee2: usage: :load <file>\n",
            "propertee2: usage: :load <file>\n",
            "propertee2: no script loaded yet — usage: :run [file]\n",
            "propertee2: no script loaded yet — usage: :debug [file]\n",
            "propertee2: no script loaded yet — usage: :list [file]\n",
        )
    );
    assert_eq!(r.out, "");
}

/// `-i script`: the preload runs before the first prompt and becomes the `:run` target.
#[test]
fn preload_runs_first_and_is_the_default_target() {
    let dir = TempDir::new("preload");
    dir.write("p.tee", "seed = 5\n");
    let p = dir.file("p.tee");
    let r = repl_with(":run\n", false, Some(&p), |_, _, _, _| Ok(None));
    assert_eq!(r.calls, vec![("seed = 5\n".to_string(), false), ("seed = 5\n".to_string(), false)]);
    // an unreadable preload is reported and the REPL goes on
    let nope = dir.file("nope.tee");
    let r = repl_with("1\n", false, Some(&nope), |_, _, _, _| Ok(Some(int(2))));
    assert_eq!((r.out.as_str(), r.err), ("2\n", format!("propertee2: cannot read {nope}: {nope}\n")));
}

// ---- the debug> console -----------------------------------------------------------------------------

/// Java `ReplTest.debugPromptEvaluatesInThePausedFrameAndContinues`.
#[test]
fn debug_prompt_evaluates_in_the_paused_frame_and_continues() {
    let evals = Arc::new(Mutex::new(Vec::new()));
    let seen = evals.clone();
    let r = repl_with("f(1)\nb\nif b == 2 then\nb = 99\nend\n:c\n", false, None, move |src, _, console, _| {
        if src != "f(1)\n" {
            return Ok(None);
        }
        let mut frame = FakeFrame::at(BreakReason::DebugStatement, 3, 4, "debug").local("a", int(1)).local("b", int(2));
        frame.evals = seen.clone();
        let frame = frame.eval_with(|src| Ok((src == "b\n").then(|| int(2))));
        assert_eq!(brk(console, frame), DebugCommand::Continue);
        Ok(Some(int(99)))
    });
    assert_eq!(r.out, "debug at line 3:5\n2\n99\n");
    assert_eq!(r.err, "");
    assert_eq!(*evals.lock().unwrap(), vec!["b\n".to_string(), "if b == 2 then\nb = 99\nend\n".to_string()]);
}

/// Every resume command, its long form, and end of input.
#[test]
fn resume_commands() {
    for (input, want) in [
        (":c\n", DebugCommand::Continue),
        (":continue\n", DebugCommand::Continue),
        (":q\n", DebugCommand::Quit),
        (":quit\n", DebugCommand::Quit),
        (":n\n", DebugCommand::StepOver),
        (":next\n", DebugCommand::StepOver),
        (":s\n", DebugCommand::StepInto),
        (":step\n", DebugCommand::StepInto),
        (":r\n", DebugCommand::StepOut),
        (":return\n", DebugCommand::StepOut),
        ("  :n  \n", DebugCommand::StepOver),
        ("", DebugCommand::Continue),
        ("\n\n", DebugCommand::Continue),
    ] {
        let got = Arc::new(Mutex::new(None));
        let slot = got.clone();
        repl_with(&format!("go\n{input}"), false, None, move |src, _, console, _| {
            if src == "go\n" {
                *slot.lock().unwrap() = Some(brk(console, FakeFrame::at(BreakReason::DebugStatement, 1, 0, "debug")));
            }
            Ok(None)
        });
        assert_eq!(*got.lock().unwrap(), Some(want), "{input:?}");
    }
}

/// Java `ReplTest.debugQuitAbortsTheRunButKeepsTheSession`: the quit surfaces as `DebugQuit`.
#[test]
fn quit_reports_the_abort() {
    let r = repl_with("run\n:q\ng\n", false, None, |src, _, console, _| match src {
        "run\n" => match brk(console, FakeFrame::at(BreakReason::DebugStatement, 2, 0, "debug")) {
            DebugCommand::Quit => Err(EngineError::DebugQuit),
            other => panic!("{other:?}"),
        },
        _ => Ok(Some(int(2))),
    });
    assert_eq!(r.out, "debug at line 2:1\ndebug: run aborted; session state kept\n2\n");
}

fn console_output(input: &str, interactive: bool, frame: impl FnOnce() -> FakeFrame + 'static) -> (String, String, DebugCommand) {
    let got = Arc::new(Mutex::new(None));
    let slot = got.clone();
    let mut frame = Some(frame);
    let r = repl_with(&format!("go\n{input}"), interactive, None, move |src, _, console, _| {
        if src == "go\n" {
            if let Some(f) = frame.take() {
                *slot.lock().unwrap() = Some(brk(console, f()));
            }
        }
        Ok(None)
    });
    let cmd = got.lock().unwrap().unwrap_or(DebugCommand::Continue);
    (r.out, r.err, cmd)
}

/// `:list` at `debug>` (0.49.0) over a fake frame's source: five lines on each side of the paused
/// one, numbers as wide as the source's last (at least 2), `*` on a breakpoint line and `>` on the
/// paused one, `:list all`, a frame in another source (an imported module: no marks), an empty
/// source, and an argument other than `all`. The same rules as the end-to-end scenarios in
/// `repl.rs`, which are checked against the reference.
#[test]
fn list_at_the_debug_prompt_over_a_fake_frame() {
    let text: String = (1..=12).map(|i| format!("line{i}\n")).collect();
    let own = text.clone();
    let (out, err, cmd) = console_output(":b 3\n:b 8\n:l\n:list all\n:l x\n:c\n", false, move || {
        FakeFrame::at(BreakReason::Breakpoint, 8, 0, "line8").text(&own)
    });
    let window = " 3*  line3\n 4   line4\n 5   line5\n 6   line6\n 7   line7\n 8*> line8\n 9   line9\n10   line10\n11   line11\n12   line12\n";
    let all = format!(" 1   line1\n 2   line2\n{window}");
    assert_eq!(out, format!("breakpoint at line 8:1: line8\nbreakpoint added at line 3\nbreakpoint added at line 8\n{window}{all}"));
    assert_eq!(err, "propertee2: usage: :list [all]\n");
    assert_eq!(cmd, DebugCommand::Continue);

    let module = "function f() do\n    debug\nend\n";
    let (out, _, _) = console_output(":b 2\n:l\n:c\n", false, move || FakeFrame::at(BreakReason::DebugStatement, 2, 4, "debug").source("module:m").text(module));
    assert_eq!(out, "debug at line 2:5\nbreakpoint added at line 2\n 1   function f() do\n 2 >     debug\n 3   end\n");

    let (out, err, _) = console_output(":l\n:list all\n:c\n", false, || FakeFrame::at(BreakReason::DebugStatement, 1, 0, "debug"));
    assert_eq!((out.as_str(), err.as_str()), ("debug at line 1:1\n", ""), "an empty source lists nothing");
}

/// The stop line per reason, the worker suffix, crossed returns first (0.29.0); the column counts
/// from 1 (spec v0.37.0; the frame counts it from 0).
#[test]
fn stop_headers() {
    let (out, _, _) = console_output("", false, || FakeFrame::at(BreakReason::Breakpoint, 2, 0, "x = x + 1"));
    assert_eq!(out, "breakpoint at line 2:1: x = x + 1\n");
    let (out, _, _) = console_output("", false, || {
        FakeFrame::at(BreakReason::Step, 8, 0, "PRINT(b)").returned("inner", int(2)).returned("noop", j("{}"))
    });
    assert_eq!(out, "inner returned 2\nnoop returned {}\nat line 8:1: PRINT(b)\n");
    let (out, _, _) = console_output("", false, || FakeFrame::at(BreakReason::DebugStatement, 2, 4, "debug").worker(1, "w"));
    assert_eq!(out, "debug at line 2:5 in worker 1 (w)\n");
    let (out, _, _) = console_output("", false, || FakeFrame::at(BreakReason::Step, 4, 4, "x = x + 1").worker(1, "wa"));
    assert_eq!(out, "at line 4:5 in worker 1 (wa): x = x + 1\n");
}

/// On a terminal: the `debug` stop hints at `:c`, and the prompts are `debug> ` / `...> `.
#[test]
fn interactive_debug_prompts() {
    let (out, _, _) = console_output("if true then\nend\n:c\n", true, || {
        FakeFrame::at(BreakReason::DebugStatement, 1, 0, "debug")
    });
    let banner = "propertee2 9.9.9 REPL — :help for commands, :exit or Ctrl-D to quit\n";
    assert_eq!(
        out,
        format!("{banner}pt> debug at line 1:1 — :c continues, :help for commands\ndebug> ...> debug> pt> \n")
    );
}

/// Java `ReplTest.stepNextThenIntoWalksTheScriptWithWhere` (`:where`), with source ids; a call
/// site's column counts from 1 like the position's.
#[test]
fn where_shows_the_call_chain() {
    let (out, _, _) = console_output(":w\n", false, || {
        FakeFrame::at(BreakReason::Step, 2, 4, "x = n * 2").call("inner", "<memory>", 7, 4)
    });
    assert_eq!(out, "at line 2:5: x = n * 2\ntop level → inner (called at 7:5)\nat line 2:5: x = n * 2\n");
    let (out, _, _) = console_output(":where\n", false, || {
        FakeFrame::at(BreakReason::Breakpoint, 6, 4, "k = n * 3")
            .call("outer", "/p/main.tee", 3, 0)
            .call("thrice", "/p/lib/calc.tee", 9, 11)
    });
    assert_eq!(
        out,
        "breakpoint at line 6:5: k = n * 3\ntop level → outer (called at /p/main.tee 3:1) → thrice (called at /p/lib/calc.tee 9:12)\nat line 6:5: k = n * 3\n"
    );
    let (out, _, _) = console_output(":w\n", false, || FakeFrame::at(BreakReason::DebugStatement, 6, 0, "debug"));
    assert_eq!(out, "debug at line 6:1\ntop level\nat line 6:1: debug\n");
}

/// Java `ReplTest.varsDumpsThePausedFunctionFrame` + `:globals`, empty notes, display form.
#[test]
fn vars_and_globals() {
    let (out, _, _) = console_output(":vars\n:globals\n", false, || {
        FakeFrame::at(BreakReason::DebugStatement, 3, 4, "debug")
            .local("a", int(3))
            .local("b", int(6))
            .global("top", j(r#"[1, "x"]"#))
            .global("s", s("text"))
    });
    assert_eq!(out, "debug at line 3:5\na = 3\nb = 6\ntop = [1,\"x\"]\ns = \"text\"\n");
    let (out, _, _) = console_output(":vars\n:globals\n", false, || FakeFrame::at(BreakReason::Step, 1, 0, "x = 1"));
    assert_eq!(out, "at line 1:1: x = 1\n(no locals — top level; use :globals)\n(no globals)\n");
}

#[test]
fn debugger_help_text() {
    let (out, _, _) = console_output(":help\n", false, || FakeFrame::at(BreakReason::Step, 1, 0, "a = 1"));
    assert_eq!(
        out,
        concat!(
            "at line 1:1: a = 1\n",
            "ProperTee debugger — the run is paused before the shown statement.\n",
            "Bare input evaluates in the paused scope: locals and globals are\n",
            "readable AND assignable; the trailing expression value is echoed\n",
            "as JSON.\n",
            "  :c, :continue  resume the run\n",
            "  :n, :next      step to the next statement (over calls)\n",
            "  :s, :step      step into function calls\n",
            "  :r, :return    run until the current function returns\n",
            "  :w, :where     call stack and current position\n",
            "  :l, :list      the source around the paused line (:l all — all of it)\n",
            "  :b [line]      list breakpoints / add one\n",
            "  :bd [line]     delete one breakpoint / all of them\n",
            "  :vars          the paused function's parameters and locals\n",
            "  :globals       the global variables\n",
            "  :q, :quit      abort the run (the REPL session keeps its state)\n",
            "  :help          this help\n",
        )
    );
    assert!(out.ends_with(&format!("{}\n", debug_console::HELP)));
}

/// Eval at the prompt: echo rules, runtime errors, syntax errors, blank-line abandon.
#[test]
fn eval_at_the_prompt() {
    let (out, err, cmd) = console_output("x\n{}\n\"s\"\n1 / 0\nif then\nif true then\n\nloop i in [1..2] do\nPRINT(i)\nend\n:n\n", false, || {
        FakeFrame::at(BreakReason::DebugStatement, 2, 0, "debug").eval_with(|src| match src {
            "x\n" => Ok(Some(int(5))),
            "{}\n" => Ok(Some(j("{}"))),
            "\"s\"\n" => Ok(Some(s("s"))),
            "1 / 0\n" => Err(EvalError::Runtime(TeeError::at("Division by zero", 1, 0))),
            "loop i in [1..2] do\nPRINT(i)\nend\n" => Ok(None),
            other => panic!("unexpected eval {other:?}"),
        })
    });
    assert_eq!(out, "debug at line 2:1\n5\n\"s\"\nRuntime error: Runtime Error at line 1:1: Division by zero\n");
    assert_eq!(
        err,
        format!(
            "propertee2: syntax error at 1:4 - mismatched input 'then' expecting {EXPECTING_EXPR}\npropertee2: syntax error at 3:1 - mismatched input '<EOF>' expecting {{'elseif', 'else', 'end'}}\n"
        )
    );
    assert_eq!(cmd, DebugCommand::StepOver);
}

/// An unexpected syntax error from the frame (the input was parsed before) goes to stderr.
#[test]
fn frame_syntax_error_goes_to_stderr() {
    let (_, err, _) = console_output("x\n", false, || {
        FakeFrame::at(BreakReason::DebugStatement, 1, 0, "debug").eval_with(|_| {
            Err(EvalError::Syntax(SyntaxError {
                message: "syntax error at 1:0 - boom".to_string(),
                at_eof: false,
                source_id: "<memory>".to_string(),
                line: 1,
                col: 0,
            }))
        })
    });
    assert_eq!(err, "propertee2: syntax error at 1:0 - boom\n");
}

/// `:b`/`:bd` at the debug prompt edit the same set as the main prompt.
#[test]
fn breakpoints_from_the_debug_prompt() {
    let r = repl_with(":b 7\ngo\n:b\n:b 3\n:bd 7\n:c\n:b\n", false, None, |src, _, console, _| {
        if src == "go\n" {
            brk(console, FakeFrame::at(BreakReason::Breakpoint, 7, 0, "y = 2"));
        }
        Ok(None)
    });
    assert_eq!(
        r.out,
        "breakpoint added at line 7\nbreakpoint at line 7:1: y = 2\nbreakpoints: 7\nbreakpoint added at line 3\nbreakpoint deleted at line 7\nbreakpoints: 3\n"
    );
    assert_eq!(*r.live.lock().unwrap(), BTreeSet::from([3]));
}

/// The console is a `DebugHandler` usable on its own (any thread).
#[test]
fn console_is_a_send_handler() {
    fn assert_send<T: Send>() {}
    assert_send::<DebugConsole>();
    let out = Capture::new();
    let io = ReplIo {
        input: shared_input(Cursor::new(b":s\n".to_vec())),
        out: out.output(),
        err: Capture::new().output(),
        interactive: false,
    };
    let book = BreakpointBook::new(Arc::new(Mutex::new(BTreeSet::new())));
    let mut console: Box<dyn DebugHandler> = Box::new(DebugConsole::new(book, io, "<memory>"));
    let handle = std::thread::spawn(move || {
        let mut frame = FakeFrame::at(BreakReason::DebugStatement, 1, 0, "debug").worker(2, "job");
        match console.on_break(&mut frame) {
            BreakReply::Resume(cmd) => cmd,
            BreakReply::Later(_) => unreachable!(),
        }
    });
    assert_eq!(handle.join().unwrap(), DebugCommand::StepInto);
    assert_eq!(out.text(), "debug at line 1:1 in worker 2 (job)\n");
}
