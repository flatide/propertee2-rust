//! The REPL and its `debug>` console, driven through the real binary with piped stdin (Java
//! `ReplTest`, the console-visible parts of `DebugHandlerTest`, and more). Piped stdin means no
//! prompts or banner, exactly as Java behaves when `System.console()` is null. Every expectation
//! was captured from the Java reference (`propertee2.jar` 0.47.0) running the same input; `{DIR}`
//! is the scenario's temp dir (also the working directory, so the REPL's default module root).
//! The loop's own logic is also covered in-process, with fake sessions, in `repl_loop.rs`.

mod common;
use common::*;

/// Java `ReplTest.statePersistsAndExpressionsEcho`.
#[test]
fn state_persists_and_expressions_echo() {
    Case {
        stdin: concat!(
            "x = 10\n",
            "x + 5\n",
            "PRINT(x)\n",
        ),
        stdout: concat!(
            "15\n",
            "10\n",
        ),
        ..Case::EMPTY
    }
    .check("state_persists_and_expressions_echo");
}

/// Java `ReplTest.unclosedBlockContinuesUntilEnd`.
#[test]
fn unclosed_block_continues_until_end() {
    Case {
        stdin: concat!(
            "function f(n) do\n",
            "    return n * 2\n",
            "end\n",
            "f(21)\n",
        ),
        stdout: "42\n",
        ..Case::EMPTY
    }
    .check("unclosed_block_continues_until_end");
}

/// Java `ReplTest.blankLineAbandonsAnUnfinishedInput`.
#[test]
fn blank_line_abandons_an_unfinished_input() {
    Case {
        stdin: concat!(
            "if true then\n",
            "\n",
            "1 + 1\n",
        ),
        stdout: "2\n",
        stderr: "propertee2: syntax error at 3:1 - mismatched input '<EOF>' expecting {'elseif', 'else', 'end'}\n",
        ..Case::EMPTY
    }
    .check("blank_line_abandons_an_unfinished_input");
}

/// Java `ReplTest.runtimeErrorPrintsAndSessionContinues`.
#[test]
fn runtime_error_prints_and_session_continues() {
    Case {
        stdin: concat!(
            "nope + 1\n",
            "\"still\" + \" alive\"\n",
        ),
        stdout: concat!(
            "Runtime error: Runtime Error at line 1:1: Variable 'nope' is not defined\n",
            "\"still alive\"\n",
        ),
        ..Case::EMPTY
    }
    .check("runtime_error_prints_and_session_continues");
}

/// Java `ReplTest.definiteSyntaxErrorReportsWithoutContinuation`.
#[test]
fn definite_syntax_error_reports_without_continuation() {
    Case {
        stdin: concat!(
            "x = )\n",
            "7\n",
        ),
        stdout: "7\n",
        stderr: "propertee2: syntax error at 1:5 - mismatched input ')' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("definite_syntax_error_reports_without_continuation");
}

/// Java `ReplTest.exitCommandStopsTheLoop`.
#[test]
fn exit_command_stops_the_loop() {
    Case {
        stdin: concat!(
            "1 + 1\n",
            ":exit\n",
            "99\n",
        ),
        stdout: "2\n",
        ..Case::EMPTY
    }
    .check("exit_command_stops_the_loop");
}

/// Java `ReplTest.propsAreInjected`.
#[test]
fn props_are_injected() {
    Case {
        args: &["-p", "{\"width\":100}"],
        stdin: "width * 2\n",
        stdout: "200\n",
        ..Case::EMPTY
    }
    .check("props_are_injected");
}

/// Java `ReplTest.shellWorksOutOfTheBox`.
#[test]
fn shell_works_out_of_the_box() {
    Case {
        stdin: concat!(
            "r = SHELL(\"echo from-repl\")\n",
            "r.value\n",
        ),
        stdout: "\"from-repl\"\n",
        ..Case::EMPTY
    }
    .check("shell_works_out_of_the_box");
}

/// Java `ReplTest.debugPromptEvaluatesInThePausedFrameAndContinues`.
#[test]
fn debug_prompt_evaluates_in_the_paused_frame_and_continues() {
    Case {
        stdin: concat!(
            "function f(a) do\n",
            "    b = a + 1\n",
            "    debug\n",
            "    return b\n",
            "end\n",
            "f(1)\n",
            "b\n",
            "if b == 2 then\n",
            "b = 99\n",
            "end\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 3:5\n",
            "2\n",
            "99\n",
        ),
        ..Case::EMPTY
    }
    .check("debug_prompt_evaluates_in_the_paused_frame_and_continues");
}

/// Java `ReplTest.debugQuitAbortsTheRunButKeepsTheSession`.
#[test]
fn debug_quit_aborts_the_run_but_keeps_the_session() {
    Case {
        files: &[("q.tee", concat!(
            "g = 2\n",
            "debug\n",
            "g = 3\n",
        ))],
        stdin: concat!(
            "g = 1\n",
            ":run {DIR}/q.tee\n",
            ":q\n",
            "g\n",
        ),
        stdout: concat!(
            "debug at line 2:1\n",
            "debug: run aborted; session state kept\n",
            "2\n",
        ),
        ..Case::EMPTY
    }
    .check("debug_quit_aborts_the_run_but_keeps_the_session");
}

/// Java `ReplTest.runRunsAFileIntoTheSession`.
#[test]
fn run_runs_a_file_into_the_session() {
    Case {
        files: &[("s.tee", concat!(
            "x = 7\n",
            "function dbl(n) do\n",
            "    return n * 2\n",
            "end\n",
        ))],
        stdin: concat!(
            ":run {DIR}/s.tee\n",
            "dbl(x)\n",
        ),
        stdout: "14\n",
        ..Case::EMPTY
    }
    .check("run_runs_a_file_into_the_session");
}

/// Java `ReplTest.varsDumpsThePausedFunctionFrame`.
#[test]
fn vars_dumps_the_paused_function_frame() {
    Case {
        files: &[("v.tee", concat!(
            "function f(a) do\n",
            "    b = a * 2\n",
            "    debug\n",
            "    return b\n",
            "end\n",
            "top = f(3)\n",
        ))],
        stdin: concat!(
            ":run {DIR}/v.tee\n",
            ":vars\n",
            ":c\n",
            "top\n",
        ),
        stdout: concat!(
            "debug at line 3:5\n",
            "a = 3\n",
            "b = 6\n",
            "6\n",
        ),
        ..Case::EMPTY
    }
    .check("vars_dumps_the_paused_function_frame");
}

/// Java `ReplTest.preloadRunsTheScriptThenDropsIntoTheRepl`.
#[test]
fn preload_runs_the_script_then_drops_into_the_repl() {
    Case {
        files: &[("p.tee", concat!(
            "seed = 5\n",
            "debug\n",
            "seed = seed + 1\n",
        ))],
        args: &["-i", "{DIR}/p.tee"],
        stdin: concat!(
            "seed\n",
            ":c\n",
            "seed\n",
        ),
        stdout: concat!(
            "debug at line 2:1\n",
            "5\n",
            "6\n",
        ),
        ..Case::EMPTY
    }
    .check("preload_runs_the_script_then_drops_into_the_repl");
}

/// Java `ReplTest.argsFlowIntoThePreloadAndTheSession`.
#[test]
fn args_flow_into_the_preload_and_the_session() {
    Case {
        files: &[("a.tee", "PRINT(\"from script:\", _ARGS.1)\n")],
        args: &["-i", "{DIR}/a.tee", "alpha", "42"],
        stdin: "_ARGS.2\n",
        stdout: concat!(
            "from script: alpha\n",
            "\"42\"\n",
        ),
        ..Case::EMPTY
    }
    .check("args_flow_into_the_preload_and_the_session");
}

/// Java `ReplTest.eofAtTheDebugPromptResumesTheRun`.
#[test]
fn eof_at_the_debug_prompt_resumes_the_run() {
    Case {
        files: &[("e.tee", concat!(
            "debug\n",
            "PRINT(\"after\")\n",
        ))],
        stdin: ":run {DIR}/e.tee\n",
        stdout: concat!(
            "debug at line 1:1\n",
            "after\n",
        ),
        ..Case::EMPTY
    }
    .check("eof_at_the_debug_prompt_resumes_the_run");
}

/// Java `ReplTest.stepNextThenIntoWalksTheScriptWithWhere`.
#[test]
fn step_next_then_into_walks_the_script_with_where() {
    Case {
        files: &[("st.tee", concat!(
            "function inner(n) do\n",
            "    x = n * 2\n",
            "    return x\n",
            "end\n",
            "a = 1\n",
            "debug\n",
            "b = inner(a)\n",
            "PRINT(b)\n",
        ))],
        stdin: concat!(
            ":run {DIR}/st.tee\n",
            ":n\n",
            ":s\n",
            ":vars\n",
            ":w\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 6:1\n",
            "at line 7:1: b = inner(a)\n",
            "at line 2:5: x = n * 2\n",
            "n = 1\n",
            "top level → inner (called at 7:5)\n",
            "at line 2:5: x = n * 2\n",
            "2\n",
        ),
        ..Case::EMPTY
    }
    .check("step_next_then_into_walks_the_script_with_where");
}

/// Java `ReplTest.stepOutReturnsToTheCaller`.
#[test]
fn step_out_returns_to_the_caller() {
    Case {
        files: &[("st.tee", concat!(
            "function inner(n) do\n",
            "    x = n * 2\n",
            "    return x\n",
            "end\n",
            "a = 1\n",
            "debug\n",
            "b = inner(a)\n",
            "PRINT(b)\n",
        ))],
        stdin: concat!(
            ":run {DIR}/st.tee\n",
            ":s\n",
            ":s\n",
            ":r\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 6:1\n",
            "at line 7:1: b = inner(a)\n",
            "at line 2:5: x = n * 2\n",
            "inner returned 2\n",
            "at line 8:1: PRINT(b)\n",
            "2\n",
        ),
        ..Case::EMPTY
    }
    .check("step_out_returns_to_the_caller");
}

/// Java `ReplTest.stepOverAcrossACallEchoesItsReturn`.
#[test]
fn step_over_across_a_call_echoes_its_return() {
    Case {
        files: &[("st.tee", concat!(
            "function inner(n) do\n",
            "    x = n * 2\n",
            "    return x\n",
            "end\n",
            "a = 1\n",
            "debug\n",
            "b = inner(a)\n",
            "PRINT(b)\n",
        ))],
        stdin: concat!(
            ":run {DIR}/st.tee\n",
            ":n\n",
            ":n\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 6:1\n",
            "at line 7:1: b = inner(a)\n",
            "inner returned 2\n",
            "at line 8:1: PRINT(b)\n",
            "2\n",
        ),
        ..Case::EMPTY
    }
    .check("step_over_across_a_call_echoes_its_return");
}

/// Java `ReplTest.breakpointSetAfterLoadFiresOnRunAndDeletes`.
#[test]
fn breakpoint_set_after_load_fires_on_run_and_deletes() {
    Case {
        files: &[("b.tee", concat!(
            "x = 1\n",
            "x = x + 1\n",
            "PRINT(x)\n",
        ))],
        stdin: concat!(
            ":load {DIR}/b.tee\n",
            ":b 2\n",
            ":run\n",
            "x\n",
            ":c\n",
            ":bd 2\n",
            ":run\n",
        ),
        stdout: concat!(
            "loaded {DIR}/b.tee — :run runs it, :debug pauses at its first statement\n",
            "breakpoint added at line 2\n",
            "breakpoint at line 2:1: x = x + 1\n",
            "1\n",
            "2\n",
            "breakpoint deleted at line 2\n",
            "2\n",
        ),
        ..Case::EMPTY
    }
    .check("breakpoint_set_after_load_fires_on_run_and_deletes");
}

/// Java `ReplTest.breakpointListAndClearAll`.
#[test]
fn breakpoint_list_and_clear_all() {
    Case {
        stdin: concat!(
            ":b\n",
            ":b 5\n",
            ":b 3\n",
            ":b\n",
            ":bd\n",
            ":b\n",
        ),
        stdout: concat!(
            "(no breakpoints)\n",
            "breakpoint added at line 5\n",
            "breakpoint added at line 3\n",
            "breakpoints: 3, 5\n",
            "all breakpoints deleted\n",
            "(no breakpoints)\n",
        ),
        ..Case::EMPTY
    }
    .check("breakpoint_list_and_clear_all");
}

/// Java `ReplTest.runReexecutesTheLastLoadedScript`.
#[test]
fn run_reexecutes_the_last_loaded_script() {
    Case {
        files: &[("h.tee", concat!(
            "::hits = ::hits + 1\n",
            "PRINT(::hits)\n",
        ))],
        stdin: concat!(
            "::hits = 0\n",
            ":load {DIR}/h.tee\n",
            ":run\n",
            ":run\n",
        ),
        stdout: concat!(
            "loaded {DIR}/h.tee — :run runs it, :debug pauses at its first statement\n",
            "1\n",
            "2\n",
        ),
        ..Case::EMPTY
    }
    .check("run_reexecutes_the_last_loaded_script");
}

/// Java `ReplTest.runTakesAnExplicitPathAndRemembersIt`.
#[test]
fn run_takes_an_explicit_path_and_remembers_it() {
    Case {
        files: &[
            ("a.tee", "PRINT(\"a\")\n"),
            ("b.tee", "PRINT(\"b\")\n"),
        ],
        stdin: concat!(
            ":load {DIR}/a.tee\n",
            ":run {DIR}/b.tee\n",
            ":run\n",
        ),
        stdout: concat!(
            "loaded {DIR}/a.tee — :run runs it, :debug pauses at its first statement\n",
            "b\n",
            "b\n",
        ),
        ..Case::EMPTY
    }
    .check("run_takes_an_explicit_path_and_remembers_it");
}

/// Java `ReplTest.runWithNoLoadedScriptReports`.
#[test]
fn run_with_no_loaded_script_reports() {
    Case {
        stdin: ":run\n",
        stderr: "propertee2: no script loaded yet — usage: :run [file]\n",
        ..Case::EMPTY
    }
    .check("run_with_no_loaded_script_reports");
}

/// Java `ReplTest.debugPausesTheLoadedScriptAtItsFirstStatement`.
#[test]
fn debug_pauses_the_loaded_script_at_its_first_statement() {
    Case {
        files: &[("d.tee", concat!(
            "x = 1\n",
            "x = x + 1\n",
            "PRINT(x)\n",
        ))],
        stdin: concat!(
            ":load {DIR}/d.tee\n",
            ":debug\n",
            ":vars\n",
            ":c\n",
        ),
        stdout: concat!(
            "loaded {DIR}/d.tee — :run runs it, :debug pauses at its first statement\n",
            "at line 1:1: x = 1\n",
            "(no locals — top level; use :globals)\n",
            "2\n",
        ),
        ..Case::EMPTY
    }
    .check("debug_pauses_the_loaded_script_at_its_first_statement");
}

/// Java `ReplTest.debugRerunSteppingWalksFromEntry`.
#[test]
fn debug_rerun_stepping_walks_from_entry() {
    Case {
        files: &[("d.tee", concat!(
            "a = 2\n",
            "b = a + 3\n",
            "PRINT(b)\n",
        ))],
        stdin: concat!(
            ":debug {DIR}/d.tee\n",
            ":n\n",
            ":n\n",
            ":c\n",
        ),
        stdout: concat!(
            "at line 1:1: a = 2\n",
            "at line 2:1: b = a + 3\n",
            "at line 3:1: PRINT(b)\n",
            "5\n",
        ),
        ..Case::EMPTY
    }
    .check("debug_rerun_stepping_walks_from_entry");
}

/// Java `ReplTest.listShowsTheLoadedScriptWithLineNumbers`.
#[test]
fn list_shows_the_loaded_script_with_line_numbers() {
    Case {
        files: &[("l.tee", concat!(
            "x = 1\n",
            "function f(n) do\n",
            "    return n\n",
            "end\n",
            "PRINT(f(x))\n",
        ))],
        stdin: concat!(
            ":load {DIR}/l.tee\n",
            ":list\n",
        ),
        stdout: concat!(
            "loaded {DIR}/l.tee — :run runs it, :debug pauses at its first statement\n",
            " 1  x = 1\n",
            " 2  function f(n) do\n",
            " 3      return n\n",
            " 4  end\n",
            " 5  PRINT(f(x))\n",
        ),
        ..Case::EMPTY
    }
    .check("list_shows_the_loaded_script_with_line_numbers");
}

/// Java `ReplTest.listMarksBreakpointLinesAndTakesAnExplicitPath`.
#[test]
fn list_marks_breakpoint_lines_and_takes_an_explicit_path() {
    Case {
        files: &[("l.tee", concat!(
            "a = 1\n",
            "a = a + 1\n",
            "PRINT(a)\n",
        ))],
        stdin: concat!(
            ":b 2\n",
            ":list {DIR}/l.tee\n",
        ),
        stdout: concat!(
            "breakpoint added at line 2\n",
            " 1  a = 1\n",
            " 2* a = a + 1\n",
            " 3  PRINT(a)\n",
        ),
        ..Case::EMPTY
    }
    .check("list_marks_breakpoint_lines_and_takes_an_explicit_path");
}

/// Java `ReplTest.listWithNoLoadedScriptReports`.
#[test]
fn list_with_no_loaded_script_reports() {
    Case {
        stdin: ":list\n",
        stderr: "propertee2: no script loaded yet — usage: :list [file]\n",
        ..Case::EMPTY
    }
    .check("list_with_no_loaded_script_reports");
}

/// Java `ReplTest.listDoesNotChangeTheRerunTarget`.
#[test]
fn list_does_not_change_the_rerun_target() {
    Case {
        files: &[
            ("a.tee", "PRINT(\"a\")\n"),
            ("b.tee", "PRINT(\"b\")\n"),
        ],
        stdin: concat!(
            ":load {DIR}/a.tee\n",
            ":list {DIR}/b.tee\n",
            ":run\n",
        ),
        stdout: concat!(
            "loaded {DIR}/a.tee — :run runs it, :debug pauses at its first statement\n",
            " 1  PRINT(\"b\")\n",
            "a\n",
        ),
        ..Case::EMPTY
    }
    .check("list_does_not_change_the_rerun_target");
}

/// Java `ReplTest.loadOnlyLoadsAndRunRunsTheLoadedScript`.
#[test]
fn load_only_loads_and_run_runs_the_loaded_script() {
    Case {
        files: &[("r.tee", concat!(
            "PRINT(\"ran\")\n",
            "x = 7\n",
        ))],
        stdin: concat!(
            ":load {DIR}/r.tee\n",
            "x\n",
            ":run\n",
            "x\n",
        ),
        stdout: concat!(
            "loaded {DIR}/r.tee — :run runs it, :debug pauses at its first statement\n",
            "Runtime error: Runtime Error at line 1:1: Variable 'x' is not defined\n",
            "ran\n",
            "7\n",
        ),
        ..Case::EMPTY
    }
    .check("load_only_loads_and_run_runs_the_loaded_script");
}

/// Java `ReplTest.loadReportsASyntaxErrorButKeepsTheTarget`.
#[test]
fn load_reports_a_syntax_error_but_keeps_the_target() {
    Case {
        files: &[("se.tee", concat!(
            "PRINT(\"ran\")\n",
            "x = )\n",
        ))],
        stdin: concat!(
            ":load {DIR}/se.tee\n",
            ":list\n",
        ),
        stdout: concat!(
            " 1  PRINT(\"ran\")\n",
            " 2  x = )\n",
        ),
        stderr: "propertee2: {DIR}/se.tee: syntax error at 2:5 - mismatched input ')' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("load_reports_a_syntax_error_but_keeps_the_target");
}

/// Java `ReplTest.loadWithoutAPathReportsUsage`.
#[test]
fn load_without_a_path_reports_usage() {
    Case {
        stdin: ":load\n",
        stderr: "propertee2: usage: :load <file>\n",
        ..Case::EMPTY
    }
    .check("load_without_a_path_reports_usage");
}

#[test]
fn help_text() {
    Case {
        stdin: ":help\n",
        stdout: concat!(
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
        ),
        ..Case::EMPTY
    }
    .check("help_text");
}

#[test]
fn quit_synonym() {
    Case {
        stdin: concat!(
            "1\n",
            ":quit\n",
            "2\n",
        ),
        stdout: "1\n",
        ..Case::EMPTY
    }
    .check("quit_synonym");
}

#[test]
fn breakpoint_edge_arguments() {
    Case {
        stdin: concat!(
            ":b x\n",
            ":b -3\n",
            ":b +4\n",
            ":b 0\n",
            ":b 2147483648\n",
            ":b\n",
            ":bd -3\n",
            ":bd 9\n",
            ":b\n",
            ":bd\n",
            ":b\n",
        ),
        stdout: concat!(
            "breakpoint added at line -3\n",
            "breakpoint added at line 4\n",
            "breakpoint added at line 0\n",
            "breakpoints: -3, 0, 4\n",
            "breakpoint deleted at line -3\n",
            "no breakpoint at line 9\n",
            "breakpoints: 0, 4\n",
            "all breakpoints deleted\n",
            "(no breakpoints)\n",
        ),
        stderr: concat!(
            "propertee2: not a line number: x\n",
            "propertee2: not a line number: 2147483648\n",
        ),
        ..Case::EMPTY
    }
    .check("breakpoint_edge_arguments");
}

/// Java 0.58.0 `ReplTest.valuesAreEchoedAsJson`: a value a person asked for is shown as JSON —
/// what a script writes — not in the form PRINT gives it, which left a string bare and put single
/// quotes around one inside a container (`{ "test": 'hello' }`). PRINT is unchanged.
#[test]
fn values_are_echoed_as_json() {
    Case {
        stdin: concat!(
            "a = {\"test\": \"hello\"}\n",
            "a\n",
            "[\"x\", 1, true, 1.5]\n",
            "\"str\"\n",
            "null\n",
            "{}\n",
            "{\"k\": {\"n\": [1, \"two\"]}, \"q\": \"a \\\"b\\\"\"}\n",
            "PRINT(a, \"str\")\n",
            "\"tab\\there\"\n",
            "\"é한😀\"\n",
        ),
        stdout: concat!(
            "{\"test\":\"hello\"}\n",
            "[\"x\",1,true,1.5]\n",
            "\"str\"\n",
            "null\n", // {} is not echoed; null is
            "{\"k\":{\"n\":[1,\"two\"]},\"q\":\"a \\\"b\\\"\"}\n",
            "{ \"test\": 'hello' } str\n", // PRINT is the language's, and unchanged
            "\"tab\\there\"\n",
            "\"é한😀\"\n",
        ),
        ..Case::EMPTY
    }
    .check("values_are_echoed_as_json");
}

/// `files` with `INF` in their text replaced by a decimal literal past the double range, which
/// both runtimes read as Infinity (R-VAL-7).
fn with_infinity(files: &[(&'static str, &str)]) -> &'static [(&'static str, &'static str)] {
    let literal = format!("1{}.0", "0".repeat(400));
    let files: Vec<(&'static str, &'static str)> =
        files.iter().map(|(name, text)| (*name, &*Box::leak(text.replace("INF", &literal).into_boxed_str()))).collect();
    Box::leak(files.into_boxed_slice())
}

/// A value JSON has no form for — Infinity, which a decimal literal past the double range gives
/// (R-VAL-7) — is shown in the display form, at the prompt and in the debugger (Java `Main.show`).
#[test]
fn a_value_json_cannot_hold_is_shown_as_print_shows_it() {
    Case {
        files: with_infinity(&[("s.tee", "x = INF\ns = \"q\"\ndebug\nPRINT(1)\n")]),
        args: &["-i", "s.tee"],
        stdin: ":globals\nx\n[x]\n:c\n-x\n{\"a\": x, \"s\": s}\n",
        stdout: concat!(
            "debug at line 3:1\n",
            "x = Infinity\n",
            "s = \"q\"\n",
            "Infinity\n",
            "[ Infinity ]\n",
            "1\n",
            "-Infinity\n",
            "{ \"a\": Infinity, \"s\": 'q' }\n",
        ),
        ..Case::EMPTY
    }
    .check("a_value_json_cannot_hold_is_shown_as_print_shows_it");
}

/// Java 0.58.0 `ReplTest.theDebuggerShowsValuesAsJsonToo`: `:globals`, `:vars`, the echo at the
/// `debug>` prompt and `f returned ...` show values as JSON.
#[test]
fn the_debugger_shows_values_as_json_too() {
    Case {
        files: &[("s.tee", concat!(
            "function greet(name, tags) do\n",
            "    return {\"hello\": name}\n",
            "end\n",
            "g = \"top\"\n",
            "debug\n",
            "x = greet(\"Ann\", [\"a\", \"b\"])\n",
            "PRINT(\"end\")\n",
        ))],
        args: &["-i", "s.tee"],
        stdin: ":globals\n:s\n:s\n:vars\ntags\nname + \"!\"\n:r\n:c\n",
        stdout: concat!(
            "debug at line 5:1\n",
            "g = \"top\"\n",
            "at line 6:1: x = greet(\"Ann\", [\"a\", \"b\"])\n",
            "at line 2:5: return {\"hello\": name}\n",
            "name = \"Ann\"\n",
            "tags = [\"a\",\"b\"]\n",
            "[\"a\",\"b\"]\n",
            "\"Ann!\"\n",
            "greet returned {\"hello\":\"Ann\"}\n",
            "at line 7:1: PRINT(\"end\")\n",
            "end\n",
        ),
        ..Case::EMPTY
    }
    .check("the_debugger_shows_values_as_json_too");
}

const RETURNS: &str = "PRINT(\"one\")\nreturn [1, \"a\"]\n";
const GLOBAL: &str = "result = {\"n\": 2}\n\"not echoed\"\n";
const NEITHER: &str = "x = 3\nx\n";
const HANDLED: &str = "onerror e do\n    return {\"failed\": e.message}\nend\nnope + 1\n";
const FAILS: &str = "PRINT(\"before\")\nnope + 1\n";

/// Java 0.58.0 `ReplTest.showResultFollowsEachScriptTheSessionRuns`: with `--show-result` each
/// script a session runs (`-i`, `:run`) is followed by the line script mode prints, in place of
/// the echo; after a failure, what an `onerror` handler returned; a failure without one adds
/// nothing. Typed input is echoed as ever.
#[test]
fn show_result_follows_each_script_the_session_runs() {
    let files: &[(&str, &str)] =
        &[("returns.tee", RETURNS), ("global.tee", GLOBAL), ("handled.tee", HANDLED), ("fails.tee", FAILS)];
    Case {
        files,
        args: &["--show-result", "-i", "returns.tee"],
        stdin: ":run global.tee\n:run handled.tee\n:run fails.tee\n\"typed\"\nx\n",
        stdout: concat!(
            "one\n[1,\"a\"]\n", // the -i script: its top-level return
            "{\"n\":2}\n", // the result global, not the trailing expression
            "Runtime error: Runtime Error at line 4:1: Variable 'nope' is not defined\n",
            "{\"failed\":\"Variable 'nope' is not defined\"}\n", // what the onerror handler returned
            "before\nRuntime error: Runtime Error at line 2:1: Variable 'nope' is not defined\n", // nothing more
            "\"typed\"\n", // typed input is echoed as ever
            "Runtime error: Runtime Error at line 1:1: Variable 'x' is not defined\n",
        ),
        ..Case::EMPTY
    }
    .check("show_result_follows_each_script_the_session_runs");
}

/// A return belongs to the run that made it: the next script, which has none and no `result`
/// global, gives `{}` — printed, where an echo of `{}` is not; without the option a script's
/// trailing expression is echoed, as typed input's is. `:load` + `:run` and `:debug` are scripts
/// the session runs too.
#[test]
fn show_result_is_each_scripts_own() {
    Case {
        files: &[("returns.tee", RETURNS), ("neither.tee", NEITHER)],
        args: &["--show-result", "-i", "returns.tee"],
        stdin: ":run neither.tee\n",
        stdout: "one\n[1,\"a\"]\n{}\n",
        ..Case::EMPTY
    }
    .check("show_result_is_each_scripts_own");
    Case { files: &[("neither.tee", NEITHER)], args: &["-i", "neither.tee"], stdout: "3\n", ..Case::EMPTY }
        .check("show_result_without_the_option");
    Case {
        files: &[("neither.tee", NEITHER), ("global.tee", GLOBAL)],
        args: &["--show-result"],
        stdin: ":debug neither.tee\n:c\n:debug global.tee\n:n\n:c\n:load global.tee\n:run\nreturn 5\n",
        stdout: concat!(
            "at line 1:1: x = 3\n",
            "{}\n",
            "at line 1:1: result = {\"n\": 2}\n",
            "at line 2:1: \"not echoed\"\n",
            "{\"n\":2}\n",
            "loaded global.tee — :run runs it, :debug pauses at its first statement\n",
            "{\"n\":2}\n",
            "5\n",
        ),
        ..Case::EMPTY
    }
    .check("show_result_debug_and_load");
}

/// What else `--show-result` reports after a script in a session, as script mode does: a result
/// JSON cannot hold is refused on stderr and the session goes on; a result that cannot be read is
/// the run's runtime error, on stdout.
#[test]
fn show_result_in_a_session_reports_as_script_mode() {
    Case {
        files: with_infinity(&[("s.tee", "PRINT(\"a\")\nreturn [1, INF]\n")]),
        args: &["--show-result", "-i", "s.tee"],
        stdin: "1\n",
        stdout: "a\n1\n",
        stderr: "propertee2: the result contains Infinity at result.2, which JSON cannot represent\n",
        ..Case::EMPTY
    }
    .check("show_result_in_a_session_infinite");
    Case {
        files: &[
            ("s.tee", "result = FILE_LINES(\"data.txt\")\nSHELL(\"rm data.txt\")\nPRINT(\"p\")\n"),
            ("data.txt", "a\nb\n"),
        ],
        args: &["--show-result", "-i", "s.tee"],
        stdout: "p\nRuntime error: Runtime Error: FILE_LINES() cannot read 'data.txt': it was deleted after FILE_LINES() was called\n",
        ..Case::EMPTY
    }
    .check("show_result_in_a_session_unreadable");
}

#[test]
fn echo_display_forms() {
    Case {
        stdin: concat!(
            "\"s\"\n",
            "[1, \"a\", [true, null]]\n",
            "{}\n",
            "{\"k\": 1, \"s\": \"v\"}\n",
            "null\n",
            "1.5\n",
            "10 / 4\n",
            "10 / 2\n",
            "true\n",
            "[]\n",
            "1e21\n",
        ),
        stdout: concat!(
            "\"s\"\n",
            "[1,\"a\",[true,null]]\n",
            "{\"k\":1,\"s\":\"v\"}\n",
            "null\n",
            "1.5\n",
            "2.5\n",
            "5\n",
            "true\n",
            "[]\n",
            "Runtime error: Runtime Error at line 1:2: Variable 'e21' is not defined\n",
        ),
        ..Case::EMPTY
    }
    .check("echo_display_forms");
}

#[test]
fn top_level_return_echoes() {
    Case {
        stdin: concat!(
            "return 5\n",
            "return {}\n",
            "return \"x\"\n",
        ),
        stdout: concat!(
            "5\n",
            "\"x\"\n",
        ),
        ..Case::EMPTY
    }
    .check("top_level_return_echoes");
}

#[test]
fn crlf_input_lines() {
    Case {
        stdin: concat!(
            "x = 1\r\n",
            "x + 1\r\n",
            "if x == 1 then\r\n",
            "PRINT(\"crlf\")\r\n",
            "end\r\n",
        ),
        stdout: concat!(
            "2\n",
            "crlf\n",
        ),
        ..Case::EMPTY
    }
    .check("crlf_input_lines");
}

#[test]
fn load_missing_file() {
    Case {
        stdin: concat!(
            ":load {DIR}/nope.tee\n",
            ":list\n",
            ":run\n",
            ":debug\n",
        ),
        stderr: concat!(
            "propertee2: cannot read {DIR}/nope.tee: {DIR}/nope.tee\n",
            "propertee2: cannot read {DIR}/nope.tee: {DIR}/nope.tee\n",
            "propertee2: cannot read {DIR}/nope.tee: {DIR}/nope.tee\n",
            "propertee2: cannot read {DIR}/nope.tee: {DIR}/nope.tee\n",
        ),
        ..Case::EMPTY
    }
    .check("load_missing_file");
}

#[test]
fn list_missing_file() {
    Case {
        stdin: concat!(
            ":list {DIR}/nope.tee\n",
            ":list {DIR}\n",
        ),
        stderr: concat!(
            "propertee2: cannot read {DIR}/nope.tee: {DIR}/nope.tee\n",
            "propertee2: cannot read {DIR}: Is a directory\n",
        ),
        ..Case::EMPTY
    }
    .check("list_missing_file");
}

#[test]
fn list_edge_files() {
    Case {
        files: &[
            ("empty.tee", ""),
            ("nl.tee", "\n"),
            ("crlf.tee", concat!(
                "a = 1\r\n",
                "b = 2\r\n",
            )),
            ("ten.tee", concat!(
                "x1 = 1\n",
                "x2 = 2\n",
                "x3 = 3\n",
                "x4 = 4\n",
                "x5 = 5\n",
                "x6 = 6\n",
                "x7 = 7\n",
                "x8 = 8\n",
                "x9 = 9\n",
                "x10 = 10\n",
            )),
            ("noeol.tee", concat!(
                "a\n",
                "\n",
                "b",
            )),
        ],
        stdin: concat!(
            ":list {DIR}/empty.tee\n",
            ":list {DIR}/nl.tee\n",
            ":list {DIR}/crlf.tee\n",
            ":list {DIR}/ten.tee\n",
            ":list {DIR}/noeol.tee\n",
        ),
        stdout: concat!(
            " 1  a = 1\r\n",
            " 2  b = 2\r\n",
            " 1  x1 = 1\n",
            " 2  x2 = 2\n",
            " 3  x3 = 3\n",
            " 4  x4 = 4\n",
            " 5  x5 = 5\n",
            " 6  x6 = 6\n",
            " 7  x7 = 7\n",
            " 8  x8 = 8\n",
            " 9  x9 = 9\n",
            "10  x10 = 10\n",
            " 1  a\n",
            " 2  \n",
            " 3  b\n",
        ),
        ..Case::EMPTY
    }
    .check("list_edge_files");
}

#[test]
fn import_in_repl_uses_cwd_root() {
    Case {
        files: &[("lib/calc.tee", concat!(
            "function twice(n) do\n",
            "    return n * 2\n",
            "end\n",
        ))],
        stdin: concat!(
            "import lib.calc as c\n",
            "c::twice(2)\n",
        ),
        stdout: "4\n",
        ..Case::EMPTY
    }
    .check("import_in_repl_uses_cwd_root");
}

#[test]
fn import_failure() {
    Case {
        files: &[("lib/calc.tee", "x = )\n")],
        stdin: concat!(
            "import nope as n\n",
            "import lib.calc as c\n",
            "1\n",
        ),
        stdout: concat!(
            "Runtime error: Runtime Error at line 1:1: Module 'nope' was not found\n",
            "Runtime error: Runtime Error at {DIR}/lib/calc.tee line 1:5: Invalid module 'lib.calc': syntax error at 1:5 - mismatched input ')' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
            "1\n",
        ),
        ..Case::EMPTY
    }
    .check("import_failure");
}

#[test]
fn thread_error_goes_to_stderr() {
    Case {
        stdin: concat!(
            "function bad() do\n",
            "    ::x = 1\n",
            "end\n",
            "multi m do\n",
            "    thread w: bad()\n",
            "end\n",
            "m.w.ok\n",
        ),
        stdout: "false\n",
        stderr: "[THREAD ERROR] Runtime Error at line 2:5: Cannot assign to global variable '::x' inside multi block. Functions in multi blocks can only read global variables (via ::) and write to local variables.\n",
        ..Case::EMPTY
    }
    .check("thread_error_goes_to_stderr");
}

#[test]
fn unicode_input() {
    Case {
        stdin: concat!(
            "\"한글 — é\"\n",
            "PRINT(\"😀\")\n",
        ),
        stdout: concat!(
            "\"한글 — é\"\n",
            "😀\n",
        ),
        ..Case::EMPTY
    }
    .check("unicode_input");
}

#[test]
fn preload_missing_file() {
    Case {
        args: &["-i", "{DIR}/nope.tee"],
        stdin: "1 + 1\n",
        stdout: "2\n",
        stderr: "propertee2: cannot read {DIR}/nope.tee: {DIR}/nope.tee\n",
        ..Case::EMPTY
    }
    .check("preload_missing_file");
}

#[test]
fn preload_syntax_error() {
    Case {
        files: &[("se.tee", "x = (\n")],
        args: &["-i", "{DIR}/se.tee"],
        stdin: "1 + 1\n",
        stdout: "2\n",
        stderr: "propertee2: {DIR}/se.tee: syntax error at 2:1 - mismatched input '<EOF>' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("preload_syntax_error");
}

#[test]
fn preload_where_shows_source_paths() {
    Case {
        files: &[("p.tee", concat!(
            "function inner(n) do\n",
            "    x = n * 2\n",
            "    return x\n",
            "end\n",
            "a = 1\n",
            "debug\n",
            "b = inner(a)\n",
            "PRINT(b)\n",
        ))],
        args: &["-i", "{DIR}/p.tee"],
        stdin: concat!(
            ":debug\n",
            ":s\n",
            ":s\n",
            ":w\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 6:1\n",
            "at line 7:1: b = inner(a)\n",
            "at line 2:5: x = n * 2\n",
            "top level → inner (called at {DIR}/p.tee 7:5)\n",
            "at line 2:5: x = n * 2\n",
            "2\n",
        ),
        stderr: "propertee2: syntax error at 1:1 - extraneous input ':' expecting {<EOF>, '(', '-', '{', '[', 'if', 'loop', 'break', 'continue', 'function', 'thread', 'return', 'not', 'true', 'false', 'null', 'multi', 'debug', 'import', 'onerror', 'onstop', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("preload_where_shows_source_paths");
}

#[test]
fn preload_relative_path_and_errors() {
    Case {
        files: &[("sub/p.tee", concat!(
            "PRINT(\"p\")\n",
            "z = 1 / 0\n",
        ))],
        args: &["-i", "sub/../sub/p.tee"],
        stdin: concat!(
            "nope\n",
            ":run\n",
        ),
        stdout: concat!(
            "p\n",
            "Runtime error: Runtime Error at line 2:5: Division by zero\n",
            "Runtime error: Runtime Error at line 1:1: Variable 'nope' is not defined\n",
            "p\n",
            "Runtime error: Runtime Error at line 2:5: Division by zero\n",
        ),
        ..Case::EMPTY
    }
    .check("preload_relative_path_and_errors");
}

/// Java `DebugHandlerTest.workerDebugBreaksButMonitorDebugRemainsANoOp`, through the console.
#[test]
fn worker_debug_shows_worker_identity() {
    Case {
        files: &[("w.tee", concat!(
            "function w(n) do\n",
            "    debug\n",
            "    SLEEP(60)\n",
            "    return n\n",
            "end\n",
            "multi r limit 1 do\n",
            "    thread a: w(1)\n",
            "    thread b: w(2)\n",
            "monitor 25\n",
            "    debug\n",
            "end\n",
            "PRINT(r.a.value, r.b.value)\n",
        ))],
        stdin: concat!(
            ":run {DIR}/w.tee\n",
            ":vars\n",
            ":w\n",
            ":c\n",
            ":vars\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 2:5 in worker 1 (w)\n",
            "n = 1\n",
            "top level → w (called at 7:15)\n",
            "at line 2:5 in worker 1 (w): debug\n",
            "debug at line 2:5 in worker 2 (w)\n",
            "n = 2\n",
            "1 2\n",
        ),
        ..Case::EMPTY
    }
    .check("worker_debug_shows_worker_identity");
}

/// Java `DebugHandlerTest.interleavedSiblingCannotStealAnArmedWorkerStep`, through the console.
#[test]
fn worker_step_stays_on_the_paused_thread() {
    Case {
        files: &[("ws.tee", concat!(
            "function wa(n) do\n",
            "    x = n\n",
            "    debug\n",
            "    x = x + 1\n",
            "    x = x + 1\n",
            "    return x\n",
            "end\n",
            "function wb(n) do\n",
            "    y = n\n",
            "    y = y + 1\n",
            "    y = y + 2\n",
            "    y = y + 3\n",
            "    return y\n",
            "end\n",
            "multi r do\n",
            "    thread a: wa(1)\n",
            "    thread b: wb(100)\n",
            "end\n",
            "PRINT(r.a.value, r.b.value)\n",
        ))],
        stdin: concat!(
            ":run {DIR}/ws.tee\n",
            ":n\n",
            ":c\n",
            ":n\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 3:5 in worker 1 (wa)\n",
            "at line 4:5 in worker 1 (wa): x = x + 1\n",
            "3 106\n",
        ),
        stderr: concat!(
            "propertee2: syntax error at 1:1 - extraneous input ':' expecting {<EOF>, '(', '-', '{', '[', 'if', 'loop', 'break', 'continue', 'function', 'thread', 'return', 'not', 'true', 'false', 'null', 'multi', 'debug', 'import', 'onerror', 'onstop', '::', ID, INTEGER, STRING}\n",
            "propertee2: syntax error at 1:1 - extraneous input ':' expecting {<EOF>, '(', '-', '{', '[', 'if', 'loop', 'break', 'continue', 'function', 'thread', 'return', 'not', 'true', 'false', 'null', 'multi', 'debug', 'import', 'onerror', 'onstop', '::', ID, INTEGER, STRING}\n",
        ),
        ..Case::EMPTY
    }
    .check("worker_step_stays_on_the_paused_thread");
}

/// Java `DebugHandlerTest.workerQuitAbortsTheWholeRunAndTheSessionSurvives`, through the console.
#[test]
fn worker_quit_aborts_the_whole_run() {
    Case {
        files: &[("wq.tee", concat!(
            "function stop_worker() do\n",
            "    debug\n",
            "    return 1\n",
            "end\n",
            "multi r do\n",
            "    thread stop: stop_worker()\n",
            "end\n",
            "g = 99\n",
        ))],
        stdin: concat!(
            "g = 1\n",
            ":run {DIR}/wq.tee\n",
            ":q\n",
            "g\n",
            "g + 1\n",
        ),
        stdout: concat!(
            "debug at line 2:5 in worker 1 (stop_worker)\n",
            "debug: run aborted; session state kept\n",
            "1\n",
            "2\n",
        ),
        ..Case::EMPTY
    }
    .check("worker_quit_aborts_the_whole_run");
}

/// Java `DebugHandlerTest.returnEchoesAndBreakIsSwallowed`, through the console.
#[test]
fn return_echoes_and_break_is_swallowed_at_the_prompt() {
    Case {
        files: &[("rb.tee", concat!(
            "total = 0\n",
            "loop i in [1..3] do\n",
            "    debug\n",
            "    total = total + i\n",
            "end\n",
            "PRINT(total)\n",
        ))],
        stdin: concat!(
            ":run {DIR}/rb.tee\n",
            "return 42\n",
            "break\n",
            ":c\n",
            ":c\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 3:5\n",
            "42\n",
            "debug at line 3:5\n",
            "debug at line 3:5\n",
            "6\n",
        ),
        ..Case::EMPTY
    }
    .check("return_echoes_and_break_is_swallowed_at_the_prompt");
}

/// Java `DebugHandlerTest.debuggerDoesNotReenterItself`, through the console.
#[test]
fn debug_inside_eval_is_a_no_op() {
    Case {
        files: &[("de.tee", concat!(
            "debug\n",
            "debug\n",
            "PRINT(\"done\")\n",
        ))],
        stdin: concat!(
            ":run {DIR}/de.tee\n",
            "debug\n",
            "y = 1\n",
            ":c\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 1:1\n",
            "debug at line 2:1\n",
            "done\n",
        ),
        ..Case::EMPTY
    }
    .check("debug_inside_eval_is_a_no_op");
}

/// Java `DebugHandlerTest.lineBreakpointFiresPerIteration`, through the console.
#[test]
fn line_breakpoint_fires_per_iteration() {
    Case {
        files: &[("it.tee", concat!(
            "function bump(n) do\n",
            "    return n + 1\n",
            "end\n",
            "total = 0\n",
            "loop i in [1..3] do\n",
            "    total = total + bump(i)\n",
            "end\n",
            "PRINT(total)\n",
        ))],
        stdin: concat!(
            ":b 6\n",
            ":run {DIR}/it.tee\n",
            "i\n",
            ":c\n",
            "i\n",
            ":c\n",
            "i\n",
            ":c\n",
        ),
        stdout: concat!(
            "breakpoint added at line 6\n",
            "breakpoint at line 6:5: total = total + bump(i)\n",
            "1\n",
            "breakpoint at line 6:5: total = total + bump(i)\n",
            "2\n",
            "breakpoint at line 6:5: total = total + bump(i)\n",
            "3\n",
            "9\n",
        ),
        ..Case::EMPTY
    }
    .check("line_breakpoint_fires_per_iteration");
}

/// Java `DebugHandlerTest.blockStatementTextIsSliced`, through the console.
#[test]
fn block_statement_text_is_sliced() {
    Case {
        files: &[("bl.tee", concat!(
            "debug\n",
            "loop i in [1..2] do\n",
            "    x = i\n",
            "end\n",
        ))],
        stdin: concat!(
            ":run {DIR}/bl.tee\n",
            ":n\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 1:1\n",
            "at line 2:1: loop i in [1..2] do …\n",
        ),
        ..Case::EMPTY
    }
    .check("block_statement_text_is_sliced");
}

/// Java `DebugHandlerTest.armedStepDoesNotLeakIntoTheNextRun`, through the console.
#[test]
fn armed_step_does_not_leak_into_the_next_snippet() {
    Case {
        stdin: concat!(
            "x = 1\n",
            "debug\n",
            ":n\n",
            "y = 2\n",
            "PRINT(y)\n",
        ),
        stdout: concat!(
            "debug at line 1:1\n",
            "2\n",
        ),
        ..Case::EMPTY
    }
    .check("armed_step_does_not_leak_into_the_next_snippet");
}

/// Java `DebugHandlerTest.evalErrorsSurfaceToTheHandlerAndTheRunContinues`, through the console.
#[test]
fn eval_errors_at_the_prompt_keep_the_run() {
    Case {
        files: &[("ee.tee", concat!(
            "debug\n",
            "PRINT(\"alive\")\n",
        ))],
        stdin: concat!(
            ":run {DIR}/ee.tee\n",
            "1 / 0\n",
            "if then\n",
            "zz\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 1:1\n",
            "Runtime error: Runtime Error at line 1:1: Division by zero\n",
            "Runtime error: Runtime Error at line 1:1: Variable 'zz' is not defined\n",
            "alive\n",
        ),
        stderr: "propertee2: syntax error at 1:4 - mismatched input 'then' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("eval_errors_at_the_prompt_keep_the_run");
}

#[test]
fn debug_prompt_help_and_globals() {
    Case {
        files: &[("g.tee", concat!(
            "a = 1\n",
            "b = [1, \"x\"]\n",
            "PRINT(a)\n",
        ))],
        stdin: concat!(
            ":debug {DIR}/g.tee\n",
            ":help\n",
            ":globals\n",
            ":vars\n",
            ":n\n",
            ":globals\n",
            ":b 3\n",
            ":b\n",
            ":bd\n",
            ":c\n",
        ),
        stdout: concat!(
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
            "(no globals)\n",
            "(no locals — top level; use :globals)\n",
            "at line 2:1: b = [1, \"x\"]\n",
            "a = 1\n",
            "breakpoint added at line 3\n",
            "breakpoints: 3\n",
            "all breakpoints deleted\n",
            "1\n",
        ),
        ..Case::EMPTY
    }
    .check("debug_prompt_help_and_globals");
}

#[test]
fn debug_prompt_continuation_and_blank_line() {
    Case {
        files: &[("c.tee", concat!(
            "debug\n",
            "PRINT(\"end\")\n",
        ))],
        stdin: concat!(
            ":run {DIR}/c.tee\n",
            "if true then\n",
            "\n",
            "loop i in [1..2] do\n",
            "PRINT(i)\n",
            "end\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 1:1\n",
            "1\n",
            "2\n",
            "end\n",
        ),
        stderr: "propertee2: syntax error at 3:1 - mismatched input '<EOF>' expecting {'elseif', 'else', 'end'}\n",
        ..Case::EMPTY
    }
    .check("debug_prompt_continuation_and_blank_line");
}

#[test]
fn breakpoint_inside_function_with_where() {
    Case {
        files: &[("st.tee", concat!(
            "function inner(n) do\n",
            "    x = n * 2\n",
            "    return x\n",
            "end\n",
            "a = 1\n",
            "debug\n",
            "b = inner(a)\n",
            "PRINT(b)\n",
        ))],
        stdin: concat!(
            ":b 2\n",
            ":run {DIR}/st.tee\n",
            ":w\n",
            ":c\n",
            ":c\n",
        ),
        stdout: concat!(
            "breakpoint added at line 2\n",
            "debug at line 6:1\n",
            "top level\n",
            "at line 6:1: debug\n",
            "breakpoint at line 2:5: x = n * 2\n",
            "2\n",
        ),
        ..Case::EMPTY
    }
    .check("breakpoint_inside_function_with_where");
}

/// Java `DebugHandlerTest.stepIntoAcrossAReturnStatementShowsThatReturn`, through the console.
#[test]
fn step_into_through_return_statement() {
    Case {
        files: &[("sr.tee", concat!(
            "function f(n) do\n",
            "    debug\n",
            "    return n * 2\n",
            "end\n",
            "y = f(21)\n",
            "PRINT(y)\n",
        ))],
        stdin: concat!(
            ":run {DIR}/sr.tee\n",
            ":s\n",
            ":s\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 2:5\n",
            "at line 3:5: return n * 2\n",
            "f returned 42\n",
            "at line 6:1: PRINT(y)\n",
            "42\n",
        ),
        ..Case::EMPTY
    }
    .check("step_into_through_return_statement");
}

/// Java `DebugHandlerTest.stepOutShowsTheReturnOfTheFunctionBeingLeft`, through the console.
#[test]
fn step_out_shows_return_of_function_being_left() {
    Case {
        files: &[("so.tee", concat!(
            "function f(n) do\n",
            "    debug\n",
            "    return n + 1\n",
            "end\n",
            "z = f(41) + 1\n",
            "PRINT(z)\n",
        ))],
        stdin: concat!(
            ":run {DIR}/so.tee\n",
            ":r\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 2:5\n",
            "f returned 42\n",
            "at line 6:1: PRINT(z)\n",
            "43\n",
        ),
        ..Case::EMPTY
    }
    .check("step_out_shows_return_of_function_being_left");
}

/// Java `DebugHandlerTest.breakpointStopDropsCrossedReturns`, through the console.
#[test]
fn breakpoint_stop_drops_crossed_returns() {
    Case {
        files: &[("bd.tee", concat!(
            "function f() do\n",
            "    return 7\n",
            "end\n",
            "debug\n",
            "x = f()\n",
            "PRINT(x)\n",
        ))],
        stdin: concat!(
            ":b 6\n",
            ":run {DIR}/bd.tee\n",
            ":n\n",
            ":n\n",
            ":c\n",
        ),
        stdout: concat!(
            "breakpoint added at line 6\n",
            "debug at line 4:1\n",
            "at line 5:1: x = f()\n",
            "breakpoint at line 6:1: PRINT(x)\n",
            "7\n",
        ),
        ..Case::EMPTY
    }
    .check("breakpoint_stop_drops_crossed_returns");
}

/// Java `DebugHandlerTest.implicitReturnRecordsTheEmptyObject`, through the console.
#[test]
fn implicit_return_records_empty_object() {
    Case {
        files: &[("ir.tee", concat!(
            "function noop() do\n",
            "end\n",
            "debug\n",
            "noop()\n",
            "PRINT(\"done\")\n",
        ))],
        stdin: concat!(
            ":run {DIR}/ir.tee\n",
            ":n\n",
            ":n\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 3:1\n",
            "at line 4:1: noop()\n",
            "noop returned {}\n",
            "at line 5:1: PRINT(\"done\")\n",
            "done\n",
        ),
        ..Case::EMPTY
    }
    .check("implicit_return_records_empty_object");
}

/// Java `DebugHandlerTest.topLevelEvalReadsAndWritesGlobals`, through the console.
#[test]
fn debug_eval_echo_display_and_assign() {
    Case {
        files: &[("ev.tee", concat!(
            "x = 5\n",
            "debug\n",
            "PRINT(x)\n",
        ))],
        stdin: concat!(
            ":run {DIR}/ev.tee\n",
            "x\n",
            "x = 7\n",
            "{}\n",
            "\"s\"\n",
            "[1, \"a\"]\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 2:1\n",
            "5\n",
            "\"s\"\n",
            "[1,\"a\"]\n",
            "7\n",
        ),
        ..Case::EMPTY
    }
    .check("debug_eval_echo_display_and_assign");
}

#[test]
fn continuation_in_main_loop_abandoned_by_syntax_error() {
    Case {
        stdin: concat!(
            "loop i in [1..2] do\n",
            "x = )\n",
            "1\n",
        ),
        stdout: "1\n",
        stderr: "propertee2: syntax error at 2:5 - mismatched input ')' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("continuation_in_main_loop_abandoned_by_syntax_error");
}

#[test]
fn whitespace_lines_and_trimmed_commands() {
    Case {
        stdin: concat!(
            "   \n",
            "  :b 4  \n",
            "\t:b\n",
            " 1 + 2 \n",
        ),
        stdout: concat!(
            "breakpoint added at line 4\n",
            "breakpoints: 4\n",
            "3\n",
        ),
        ..Case::EMPTY
    }
    .check("whitespace_lines_and_trimmed_commands");
}

#[test]
fn load_tab_separator_is_not_a_command() {
    Case {
        stdin: concat!(
            ":load\t{DIR}/x.tee\n",
            ":b\t3\n",
            ":exit\n",
        ),
        stderr: concat!(
            "propertee2: syntax error at 1:1 - extraneous input ':' expecting {<EOF>, '(', '-', '{', '[', 'if', 'loop', 'break', 'continue', 'function', 'thread', 'return', 'not', 'true', 'false', 'null', 'multi', 'debug', 'import', 'onerror', 'onstop', '::', ID, INTEGER, STRING}\n",
            "propertee2: syntax error at 1:1 - extraneous input ':' expecting {<EOF>, '(', '-', '{', '[', 'if', 'loop', 'break', 'continue', 'function', 'thread', 'return', 'not', 'true', 'false', 'null', 'multi', 'debug', 'import', 'onerror', 'onstop', '::', ID, INTEGER, STRING}\n",
        ),
        ..Case::EMPTY
    }
    .check("load_tab_separator_is_not_a_command");
}

#[test]
fn multi_line_function_then_call_with_debug_step_in() {
    Case {
        stdin: concat!(
            "function g(n) do\n",
            "    debug\n",
            "    return n\n",
            "end\n",
            "g(3)\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 2:5\n",
            "3\n",
        ),
        ..Case::EMPTY
    }
    .check("multi_line_function_then_call_with_debug_step_in");
}

/// Stdin is decoded like Java's `InputStreamReader` (UTF-8, replacement): a UTF-8-encoded
/// surrogate (`ED A0 80`) is ONE U+FFFD, and `ED A0 ED` two — at the `pt>` and the `debug>`
/// prompt alike (Rust's lossy decoding gives one per byte).
#[test]
fn malformed_utf8_input_decodes_like_java() {
    let dir = TempDir::new("malformed_utf8_input_decodes_like_java");
    let input: &[u8] = b"x = \"a\xed\xa0\x80b\"\nx\nLEN(x)\ny = \"\xed\xa0\xed\"\nLEN(y)\n";
    let r = run(&dir.path, &[], input);
    assert_eq!(r, Run { code: 0, stdout: "\"a\u{fffd}b\"\n3\n2\n".to_string(), stderr: String::new() });

    dir.write("d.tee", "debug\n");
    let r = run(&dir.path, &["-i".to_string(), "d.tee".to_string()], input);
    let want = "debug at line 1:1\n\"a\u{fffd}b\"\n3\n2\n";
    assert_eq!(r, Run { code: 0, stdout: want.to_string(), stderr: String::new() });
}

/// A step records the return of an imported function called from another function: Java runs the
/// call in a fresh module `ExecContext`, so its `recordStepReturn` sees depth 0 there.
#[test]
fn step_over_shows_returns_of_imported_functions_called_in_functions() {
    Case {
        files: &[
            ("mod.tee", "function mf(a) do\n  return a * 3\nend\n"),
            ("s.tee", "import mod as mod\nfunction g(x) do\n  return mod::mf(x)\nend\ndebug\ny = g(2)\nPRINT(y)\n"),
        ],
        args: &["-i", "s.tee"],
        stdin: ":n\n:n\n:c\n",
        stdout: concat!(
            "debug at line 5:1\n",
            "at line 6:1: y = g(2)\n",
            "mf returned 6\n",
            "g returned 6\n",
            "at line 7:1: PRINT(y)\n",
            "6\n",
        ),
        ..Case::EMPTY
    }
    .check("step_over_shows_returns_of_imported_functions_called_in_functions");
}

/// A `multi` evaluated at a `debug>` prompt that starts no thread and no monitor runs as in the
/// jar: its `limit` and setup phase run in the paused frame (setup output, `limit` errors,
/// nested multis, `::` writes) and its empty result collection is assigned there.
#[test]
fn debugger_eval_runs_a_multi_that_starts_no_thread() {
    Case {
        files: &[("k9.tee", concat!(
            "function f(n) do\n",
            "    debug\n",
            "    return n\n",
            "end\n",
            "g = 5\n",
            "x = f(1)\n",
            "PRINT(\"x\", x)\n",
            "debug\n",
            "PRINT(\"end\")\n",
        ))],
        stdin: concat!(
            ":run {DIR}/k9.tee\n",
            "multi a do\n", "end\n", "a\n",
            "multi do\n", "PRINT(\"setup\", n)\n", "end\n",
            "multi limit 0 do\n", "end\n",
            "multi limit \"x\" do\n", "end\n",
            "multi q do\n", "k = 1\n", "end\n", "q\n",
            ":c\n",
            "multi z do\n", "end\n", "z\n",
            "multi do\n", "multi do\n", "end\n", "end\n",
            "::g = 7\n",
            "multi do\n", "PRINT(::g)\n", "end\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 2:5\n",
            "setup 1\n",
            "Runtime error: Runtime Error at line 1:13: multi limit must be a positive integer\n",
            "Runtime error: Runtime Error at line 1:13: multi limit must be a positive integer\n",
            "x 1\n",
            "debug at line 8:1\n",
            "7\n",
            "end\n",
        ),
        ..Case::EMPTY
    }
    .check("debugger_eval_runs_a_multi_that_starts_no_thread");
}

// ---- `onerror` and `otherwise` at the prompt (spec v0.37.0) ----------------------------------

/// `onerror` (spec v0.37.0) in an input of its own: the error is reported before the handler
/// runs, the value the handler returns is not echoed, and the session stays usable — `failure` is
/// then an ordinary global.
#[test]
fn on_error_in_an_input_runs_as_in_a_script() {
    Case {
        stdin: concat!(
            "onerror failure do PRINT(\"handler:\", failure.message) return 5 end x = 1 / 0\n",
            "\"still \" + \"alive\"\n",
            "failure\n",
            "x\n",
        ),
        stdout: concat!(
            "Runtime error: Runtime Error at line 1:72: Division by zero\n",
            "handler: Division by zero\n",
            "\"still alive\"\n",
            "{\"message\":\"Division by zero\",\"line\":1,\"column\":72,\"source\":\"<memory>\"}\n",
            "Runtime error: Runtime Error at line 1:1: Variable 'x' is not defined\n",
        ),
        ..Case::EMPTY
    }
    .check("on_error_in_an_input_runs_as_in_a_script");
}

/// A handler is its input's: one entered alone runs nothing, and does not follow the inputs after it.
#[test]
fn on_error_belongs_to_its_own_input() {
    Case {
        stdin: concat!(
            "onerror failure do\n",
            "    PRINT(\"handler\")\n",
            "end\n",
            "1 / 0\n",
            "onerror failure do PRINT(\"handler\") end PRINT(\"no error\")\n",
            "\"ok\"\n",
        ),
        stdout: concat!(
            "Runtime error: Runtime Error at line 1:1: Division by zero\n",
            "no error\n",
            "\"ok\"\n",
        ),
        ..Case::EMPTY
    }
    .check("on_error_belongs_to_its_own_input");
}

/// An error in the handler: `[HANDLER ERROR] …` on stderr; the session goes on.
#[test]
fn on_error_handler_error_at_the_prompt() {
    Case {
        stdin: concat!(
            "onerror failure do y = nope end z = 1 / 0\n",
            "\"ok\"\n",
        ),
        stdout: concat!(
            "Runtime error: Runtime Error at line 1:37: Division by zero\n",
            "\"ok\"\n",
        ),
        stderr: "[HANDLER ERROR] Runtime Error at line 1:24: Variable 'nope' is not defined\n",
        ..Case::EMPTY
    }
    .check("on_error_handler_error_at_the_prompt");
}

/// `:run` of a script with a handler: the report, then the handler; what the handler set stays in
/// the session, and a later input's error has no handler.
#[test]
fn run_runs_a_script_with_its_handler() {
    Case {
        files: &[("h.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"handler:\", failure.message, failure.line, failure.column, failure.source)\n",
            "    seen = \"set by the handler\"\n",
            "    return 99\n",
            "end\n",
            "PRINT(\"before\")\n",
            "x = 1 / 0\n",
            "PRINT(\"never\")\n",
        ))],
        stdin: concat!(
            ":run {DIR}/h.tee\n",
            "seen\n",
            "1 / 0\n",
            "\"usable\"\n",
        ),
        stdout: concat!(
            "before\n",
            "Runtime error: Runtime Error at line 7:5: Division by zero\n",
            "handler: Division by zero 7 5 <memory>\n",
            "\"set by the handler\"\n",
            "Runtime error: Runtime Error at line 1:1: Division by zero\n",
            "\"usable\"\n",
        ),
        ..Case::EMPTY
    }
    .check("run_runs_a_script_with_its_handler");
}

/// `-i`: the preloaded script's failure runs its handler, then the REPL starts as usual (exit 0).
/// Its `failure.source` is the script's path.
#[test]
fn preload_runs_a_script_with_its_handler() {
    Case {
        files: &[("h.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"handler:\", failure.message, failure.line, failure.column, failure.source)\n",
            "    seen = \"set by the handler\"\n",
            "    return 99\n",
            "end\n",
            "PRINT(\"before\")\n",
            "x = 1 / 0\n",
            "PRINT(\"never\")\n",
        ))],
        args: &["-i", "{DIR}/h.tee"],
        stdin: concat!(
            "seen\n",
            "failure.line\n",
        ),
        stdout: concat!(
            "before\n",
            "Runtime error: Runtime Error at line 7:5: Division by zero\n",
            "handler: Division by zero 7 5 {DIR}/h.tee\n",
            "\"set by the handler\"\n",
            "7\n",
        ),
        ..Case::EMPTY
    }
    .check("preload_runs_a_script_with_its_handler");
}

/// `otherwise` (spec v0.37.0) on a trailing expression: the echo is the Result's value, or the
/// fallback's — a fallback Result unwrapped, `{}` not echoed, a block echoing nothing.
#[test]
fn otherwise_echoes_the_value_or_the_fallback() {
    Case {
        stdin: concat!(
            "JSON_PARSE(\"[1, 2]\") otherwise 5\n",
            "JSON_PARSE(\"{bad\") otherwise 5\n",
            "JSON_PARSE(\"{bad\") otherwise \"text\"\n",
            "JSON_PARSE(\"{bad\") otherwise {}\n",
            "JSON_PARSE(\"{bad\") otherwise JSON_PARSE(\"7\")\n",
            "JSON_PARSE(\"{bad\") otherwise JSON_PARSE(\"{worse\") otherwise [3]\n",
            "JSON_PARSE(\"{bad\") otherwise err do\n",
            "    PRINT(\"failed:\", err.message)\n",
            "end\n",
            "JSON_PARSE(\"true\") otherwise err do\n",
            "    PRINT(\"not reached\")\n",
            "end\n",
            "x = JSON_PARSE(\"{bad\") otherwise \"default\"\n",
            "x\n",
        ),
        stdout: concat!(
            "[1,2]\n",
            "5\n",
            "\"text\"\n",
            "7\n",
            "[3]\n",
            "failed: Invalid JSON: expected object key at position 1\n",
            "true\n",
            "\"default\"\n",
        ),
        ..Case::EMPTY
    }
    .check("otherwise_echoes_the_value_or_the_fallback");
}

/// A fallback Result that failed, and a left side that is no Result, are runtime errors at the prompt.
#[test]
fn otherwise_fallback_that_fails_is_a_runtime_error() {
    Case {
        stdin: concat!(
            "JSON_PARSE(\"{bad\") otherwise JSON_PARSE(\"{worse\")\n",
            "TO_NUMBER(\"3\") otherwise 0\n",
            "[1, 2].5 otherwise 0\n",
            "\"ok\"\n",
        ),
        stdout: concat!(
            "Runtime error: Runtime Error at line 1:30: Invalid JSON: expected object key at position 1\n",
            "Runtime error: Runtime Error at line 1:1: 'otherwise' needs a Result, but TO_NUMBER() gave a number\n",
            "Runtime error: Runtime Error at line 1:1: Array index out of bounds\n",
            "\"ok\"\n",
        ),
        ..Case::EMPTY
    }
    .check("otherwise_fallback_that_fails_is_a_runtime_error");
}

/// A fallback `return` ends the input like a top-level `return`: its value is echoed.
#[test]
fn otherwise_return_echoes_like_a_top_level_return() {
    Case {
        stdin: concat!(
            "return JSON_PARSE(\"{bad\") otherwise 9\n",
            "JSON_PARSE(\"{bad\") otherwise return 4\n",
            "JSON_PARSE(\"{bad\") otherwise return\n",
            "JSON_PARSE(\"[8]\") otherwise return 4\n",
            "\"ok\"\n",
        ),
        stdout: concat!(
            "9\n",
            "4\n",
            "[8]\n",
            "\"ok\"\n",
        ),
        ..Case::EMPTY
    }
    .check("otherwise_return_echoes_like_a_top_level_return");
}

/// The new constructs open a continuation like any unfinished input: a dangling `otherwise`, a
/// fallback block up to its `end`, an `onerror` block; a blank line abandons the attempt with
/// the syntax error (the tokens a fallback may start with).
#[test]
fn otherwise_and_on_error_continue_on_the_next_line() {
    Case {
        stdin: concat!(
            "x = JSON_PARSE(\"{bad\") otherwise\n",
            "5\n",
            "x\n",
            "y = JSON_PARSE(\"{bad\") otherwise err do\n",
            "    PRINT(err.message)\n",
            "    y = 1\n",
            "end\n",
            "y\n",
            "onerror\n",
            "failure do\n",
            "    PRINT(\"handler\")\n",
            "end\n",
            "z = JSON_PARSE(\"1\") otherwise\n",
            "\n",
            "\"ok\"\n",
        ),
        stdout: concat!(
            "5\n",
            "Invalid JSON: expected object key at position 1\n",
            "1\n",
            "\"ok\"\n",
        ),
        stderr: "propertee2: syntax error at 3:1 - mismatched input '<EOF>' expecting {'(', '-', '{', '[', 'do', 'break', 'continue', 'return', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("otherwise_and_on_error_continue_on_the_next_line");
}

/// `onerror`, `onstop` and `otherwise` are reserved words (spec v0.37.0, v0.40.0); `on`, `error`
/// and `stop` are not. `otherwise` ends a statement and never stands inside an expression, and a
/// `thread` statement takes none.
#[test]
fn on_and_otherwise_are_reserved_words() {
    Case {
        stdin: concat!(
            "on = 1\n",
            "otherwise = 2\n",
            "error = 3\n",
            "onerror = 4\n",
            "on + error\n",
            "PRINT(JSON_PARSE(\"1\") otherwise 0)\n",
            "function w() do\n",
            "    return 1\n",
            "end\n",
            "multi m do\n",
            "    thread a: w() otherwise 0\n",
            "\n",
            "\"ok\"\n",
        ),
        stdout: concat!(
            "4\n",
            "\"ok\"\n",
        ),
        stderr: concat!(
            "propertee2: syntax error at 1:1 - mismatched input 'otherwise' expecting {<EOF>, '(', '-', '{', '[', 'if', 'loop', 'break', 'continue', 'function', 'thread', 'return', 'not', 'true', 'false', 'null', 'multi', 'debug', 'import', 'onerror', 'onstop', '::', ID, INTEGER, STRING}\n",
            "propertee2: syntax error at 1:9 - mismatched input '=' expecting {'do', ID}\n",
            "propertee2: syntax error at 1:23 - missing ')' at 'otherwise'\n",
            "propertee2: syntax error at 2:19 - mismatched input 'otherwise' expecting {'end', 'monitor'}\n",
        ),
        ..Case::EMPTY
    }
    .check("on_and_otherwise_are_reserved_words");
}

/// The same continuation rules at the `debug>` prompt.
#[test]
fn otherwise_continues_at_the_debug_prompt() {
    Case {
        files: &[("d.tee", concat!(
            "debug\n",
            "PRINT(\"end\")\n",
        ))],
        stdin: concat!(
            ":run {DIR}/d.tee\n",
            "x = JSON_PARSE(\"{bad\") otherwise\n",
            "7\n",
            "x\n",
            "y = JSON_PARSE(\"{bad\") otherwise err do\n",
            "    PRINT(err.message)\n",
            "    y = 2\n",
            "end\n",
            "y\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 1:1\n",
            "7\n",
            "Invalid JSON: expected object key at position 1\n",
            "2\n",
            "end\n",
        ),
        ..Case::EMPTY
    }
    .check("otherwise_continues_at_the_debug_prompt");
}

// ---- the debugger console: positions from 1, the handler, the call depth -------------------------

/// The console's `line L:C` counts the column from 1, as the error report does (spec v0.37.0):
/// statements further along a line, and each call site of `:where`.
#[test]
fn debug_positions_count_columns_from_1() {
    Case {
        files: &[("c.tee", concat!(
            "function inner(n) do\n",
            "    a = 1 debug b = n\n",
            "    return a + b\n",
            "end\n",
            "function outer(n) do\n",
            "    if n > 0 then return 10 + inner(n) end\n",
            "    return 0\n",
            "end\n",
            "x = 1 y = outer(2) + outer(0)\n",
            "PRINT(x, y)\n",
        ))],
        stdin: concat!(
            ":run {DIR}/c.tee\n",
            ":w\n",
            ":n\n",
            ":n\n",
            ":n\n",
            ":n\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 2:11\n",
            "top level → outer (called at 9:11) → inner (called at 6:31)\n",
            "at line 2:11: debug\n",
            "at line 2:17: b = n\n",
            "at line 3:5: return a + b\n",
            "inner returned 3\n",
            "outer returned 13\n",
            "at line 6:5: if n > 0 then return 10 + inner(n) end\n",
            "at line 7:5: return 0\n",
            "1 13\n",
        ),
        ..Case::EMPTY
    }
    .check("debug_positions_count_columns_from_1");
}

/// `:where` across modules: each call site carries its source (the session of `-i script` has the
/// script's path as its id) and its position, the column from 1.
#[test]
fn where_names_the_module_of_each_call_site() {
    Case {
        files: &[
            ("main.tee", concat!(
                "import lib.calc as c\n",
                "function outer(n) do\n",
                "    return c::thrice(n)\n",
                "end\n",
                "x = outer(2)\n",
                "PRINT(x)\n",
            )),
            ("lib/calc.tee", concat!(
                "function thrice(n) do\n",
                "    debug\n",
                "    k = n * 3\n",
                "    return k\n",
                "end\n",
            )),
        ],
        args: &["-i", "main.tee"],
        stdin: concat!(
            ":w\n",
            ":n\n",
            ":w\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 2:5\n",
            "top level → outer (called at {DIR}/main.tee 5:5) → thrice (called at {DIR}/main.tee 3:12)\n",
            "at line 2:5: debug\n",
            "at line 3:5: k = n * 3\n",
            "top level → outer (called at {DIR}/main.tee 5:5) → thrice (called at {DIR}/main.tee 3:12)\n",
            "at line 3:5: k = n * 3\n",
            "6\n",
        ),
        ..Case::EMPTY
    }
    .check("where_names_the_module_of_each_call_site");
}

/// `debug` in the handler acts as in other main-thread code: the console opens there, at the top
/// level, with `failure` among the globals.
#[test]
fn debug_in_the_handler_opens_the_console() {
    Case {
        files: &[("f.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"h1\")\n",
            "    debug\n",
            "    PRINT(\"h2\", failure.message)\n",
            "    return 7\n",
            "end\n",
            "x = 1 / 0\n",
            "PRINT(\"never\")\n",
        ))],
        stdin: concat!(
            ":run {DIR}/f.tee\n",
            ":vars\n",
            ":globals\n",
            "failure.message\n",
            ":w\n",
            ":c\n",
            "\"after\"\n",
        ),
        stdout: concat!(
            "Runtime error: Runtime Error at line 7:5: Division by zero\n",
            "h1\n",
            "debug at line 3:5\n",
            "(no locals — top level; use :globals)\n",
            "failure = {\"message\":\"Division by zero\",\"line\":7,\"column\":5,\"source\":\"<memory>\"}\n",
            "\"Division by zero\"\n",
            "top level\n",
            "at line 3:5: debug\n",
            "h2 Division by zero\n",
            "\"after\"\n",
        ),
        ..Case::EMPTY
    }
    .check("debug_in_the_handler_opens_the_console");
}

/// `:q` while the handler runs ends the handler; the run stays failed with the error already
/// reported, so nothing more is printed — no `run aborted` line.
#[test]
fn quit_in_the_handler_ends_it_quietly() {
    Case {
        files: &[("f.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"h1\")\n",
            "    debug\n",
            "    PRINT(\"h2\", failure.message)\n",
            "    return 7\n",
            "end\n",
            "x = 1 / 0\n",
            "PRINT(\"never\")\n",
        ))],
        stdin: concat!(
            ":run {DIR}/f.tee\n",
            ":q\n",
            "\"after\"\n",
            "failure.line\n",
        ),
        stdout: concat!(
            "Runtime error: Runtime Error at line 7:5: Division by zero\n",
            "h1\n",
            "debug at line 3:5\n",
            "\"after\"\n",
            "7\n",
        ),
        ..Case::EMPTY
    }
    .check("quit_in_the_handler_ends_it_quietly");
}

/// Stepping over the statement that fails: the report, then the step stops at the handler's first
/// statement.
#[test]
fn step_from_the_failing_statement_enters_the_handler() {
    Case {
        files: &[("f.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"h1\")\n",
            "    PRINT(\"h2\")\n",
            "end\n",
            "a = 1\n",
            "debug\n",
            "b = a / 0\n",
            "PRINT(\"never\")\n",
        ))],
        stdin: concat!(
            ":run {DIR}/f.tee\n",
            ":n\n",
            ":n\n",
            ":n\n",
            ":c\n",
            "\"after\"\n",
        ),
        stdout: concat!(
            "debug at line 6:1\n",
            "at line 7:1: b = a / 0\n",
            "Runtime error: Runtime Error at line 7:5: Division by zero\n",
            "at line 2:5: PRINT(\"h1\")\n",
            "h1\n",
            "at line 3:5: PRINT(\"h2\")\n",
            "h2\n",
            "\"after\"\n",
        ),
        ..Case::EMPTY
    }
    .check("step_from_the_failing_statement_enters_the_handler");
}

/// A breakpoint on a handler line fires when the handler runs; one on the `onerror` line fires
/// when the script starts (the statement itself does nothing).
#[test]
fn breakpoint_in_the_handler() {
    Case {
        files: &[("f.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"h1\")\n",
            "    PRINT(\"h2\")\n",
            "end\n",
            "a = 1\n",
            "debug\n",
            "b = a / 0\n",
            "PRINT(\"never\")\n",
        ))],
        stdin: concat!(
            ":b 1\n",
            ":b 3\n",
            ":list {DIR}/f.tee\n",
            ":run {DIR}/f.tee\n",
            ":c\n",
            ":c\n",
            ":w\n",
            ":c\n",
            ":bd\n",
            "\"after\"\n",
        ),
        stdout: concat!(
            "breakpoint added at line 1\n",
            "breakpoint added at line 3\n",
            " 1* onerror failure do\n",
            " 2      PRINT(\"h1\")\n",
            " 3*     PRINT(\"h2\")\n",
            " 4  end\n",
            " 5  a = 1\n",
            " 6  debug\n",
            " 7  b = a / 0\n",
            " 8  PRINT(\"never\")\n",
            "breakpoint at line 1:1: onerror failure do …\n",
            "debug at line 6:1\n",
            "Runtime error: Runtime Error at line 7:5: Division by zero\n",
            "h1\n",
            "breakpoint at line 3:5: PRINT(\"h2\")\n",
            "top level\n",
            "at line 3:5: PRINT(\"h2\")\n",
            "h2\n",
            "all breakpoints deleted\n",
            "\"after\"\n",
        ),
        ..Case::EMPTY
    }
    .check("breakpoint_in_the_handler");
}

/// `:debug` stops before the first statement, which is the `onerror` statement when there is one.
#[test]
fn debug_pauses_at_the_handler_statement_of_a_script() {
    Case {
        files: &[("f.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"h1\")\n",
            "    PRINT(\"h2\")\n",
            "end\n",
            "a = 1\n",
            "debug\n",
            "b = a / 0\n",
            "PRINT(\"never\")\n",
        ))],
        stdin: concat!(
            ":debug {DIR}/f.tee\n",
            ":n\n",
            ":n\n",
            ":c\n",
            "\"after\"\n",
        ),
        stdout: concat!(
            "at line 1:1: onerror failure do …\n",
            "at line 5:1: a = 1\n",
            "debug at line 6:1\n",
            "Runtime error: Runtime Error at line 7:5: Division by zero\n",
            "h1\n",
            "h2\n",
            "\"after\"\n",
        ),
        ..Case::EMPTY
    }
    .check("debug_pauses_at_the_handler_statement_of_a_script");
}

/// A quit before any error stops the run: the handler does not run.
#[test]
fn quit_before_the_error_does_not_run_the_handler() {
    Case {
        files: &[("f.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"h1\")\n",
            "    PRINT(\"h2\")\n",
            "end\n",
            "a = 1\n",
            "debug\n",
            "b = a / 0\n",
            "PRINT(\"never\")\n",
        ))],
        stdin: concat!(
            ":run {DIR}/f.tee\n",
            ":q\n",
            "\"after\"\n",
        ),
        stdout: concat!(
            "debug at line 6:1\n",
            "debug: run aborted; session state kept\n",
            "\"after\"\n",
        ),
        ..Case::EMPTY
    }
    .check("quit_before_the_error_does_not_run_the_handler");
}

#[test]
fn handler_calls_a_function_defined_below_under_the_debugger() {
    Case {
        files: &[("f.tee", concat!(
            "onerror failure do\n",
            "    PRINT(\"handler\", helper())\n",
            "end\n",
            "PRINT(\"go\")\n",
            "y = nope\n",
            "function helper() do\n",
            "    debug\n",
            "    return \"from helper\"\n",
            "end\n",
        ))],
        stdin: concat!(
            ":run {DIR}/f.tee\n",
            ":w\n",
            ":r\n",
            "\"after\"\n",
        ),
        stdout: concat!(
            "go\n",
            "Runtime error: Runtime Error at line 5:5: Variable 'nope' is not defined\n",
            "debug at line 7:5\n",
            "top level → helper (called at 2:22)\n",
            "at line 7:5: debug\n",
            "handler from helper\n",
            "\"after\"\n",
        ),
        ..Case::EMPTY
    }
    .check("handler_calls_a_function_defined_below_under_the_debugger");
}

/// Code evaluated at the `debug>` prompt has no handler of its own: an `onerror` there is not run,
/// and the error is the prompt's.
#[test]
fn on_error_in_code_evaluated_at_the_debug_prompt() {
    Case {
        files: &[("d.tee", concat!(
            "debug\n",
            "PRINT(\"end\")\n",
        ))],
        stdin: concat!(
            ":run {DIR}/d.tee\n",
            "onerror failure do PRINT(\"handler\") end x = 1 / 0\n",
            "1 / 0\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 1:1\n",
            "Runtime error: Runtime Error at line 1:45: Division by zero\n",
            "Runtime error: Runtime Error at line 1:1: Division by zero\n",
            "end\n",
        ),
        ..Case::EMPTY
    }
    .check("on_error_in_code_evaluated_at_the_debug_prompt");
}

/// Function calls nest 64 deep (Java 0.47.0), and code evaluated at a paused frame goes on
/// counting from that frame: paused 51 calls deep, 13 more are the limit.
#[test]
fn function_calls_nest_64_deep_at_the_prompt_and_in_the_debugger() {
    Case {
        files: &[
            ("deep.tee", concat!(
                "function f(n) do\n",
                "    if n == 0 then\n",
                "        debug\n",
                "        return 0\n",
                "    end\n",
                "    return 1 + f(n - 1)\n",
                "end\n",
                "PRINT(\"start\")\n",
                "PRINT(f(100000))\n",
                "PRINT(\"never\")\n",
            )),
            ("pause.tee", concat!(
                "function f(n) do\n",
                "    if n == 0 then\n",
                "        debug\n",
                "        return 0\n",
                "    end\n",
                "    return 1 + f(n - 1)\n",
                "end\n",
                "PRINT(f(50))\n",
            )),
        ],
        stdin: concat!(
            ":run deep.tee\n",
            ":run pause.tee\n",
            "f(100000)\n",
            "f(12)\n",
            "f(13)\n",
            ":c\n",
            "PRINT(\"alive\")\n",
        ),
        stdout: concat!(
            "start\n",
            "Runtime error: Runtime Error at line 6:16: Function calls exceeded maximum depth (64). Check for a function that calls itself without end.\n",
            "debug at line 3:9\n",
            "Runtime error: Runtime Error at line 6:16: Function calls exceeded maximum depth (64). Check for a function that calls itself without end.\n",
            "12\n",
            "Runtime error: Runtime Error at line 6:16: Function calls exceeded maximum depth (64). Check for a function that calls itself without end.\n",
            "50\n",
            "alive\n",
        ),
        ..Case::EMPTY
    }
    .check("function_calls_nest_64_deep_at_the_prompt_and_in_the_debugger");
}

/// Stepping into statements that end in `otherwise`: the statement text carries the clause (a
/// block sliced to its first line), a step enters a fallback call and a fallback block, and a
/// fallback `return` at the top level ends the run with its value echoed.
#[test]
fn stepping_through_statements_with_otherwise() {
    Case {
        files: &[("o.tee", concat!(
            "function dflt() do\n",
            "    return \"from dflt\"\n",
            "end\n",
            "function parse(t) do\n",
            "    v = JSON_PARSE(t) otherwise return \"bad: \" + t\n",
            "    return v\n",
            "end\n",
            "debug\n",
            "a = JSON_PARSE(\"[1]\") otherwise 0\n",
            "b = JSON_PARSE(\"{bad\") otherwise dflt()\n",
            "c = JSON_PARSE(\"{bad\") otherwise err do\n",
            "    PRINT(\"in block\", err.message)\n",
            "    c = \"set\"\n",
            "end\n",
            "loop t in [\"1\", \"{x\", \"2\"] do\n",
            "    n = JSON_PARSE(t) otherwise continue\n",
            "    PRINT(\"n\", n)\n",
            "end\n",
            "d = parse(\"{nope\")\n",
            "e = JSON_PARSE(\"{bad\") otherwise JSON_PARSE(\"{worse\") otherwise [dflt()]\n",
            "PRINT(a, b, c, d, e)\n",
            "x = JSON_PARSE(\"{bad\") otherwise return \"top return\"\n",
            "PRINT(\"never\")\n",
        ))],
        stdin: concat!(
            ":run {DIR}/o.tee\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            ":s\n",
            "\"end of input\"\n",
        ),
        stdout: concat!(
            "debug at line 8:1\n",
            "at line 9:1: a = JSON_PARSE(\"[1]\") otherwise 0\n",
            "at line 10:1: b = JSON_PARSE(\"{bad\") otherwise dflt()\n",
            "at line 2:5: return \"from dflt\"\n",
            "dflt returned \"from dflt\"\n",
            "at line 11:1: c = JSON_PARSE(\"{bad\") otherwise err do …\n",
            "at line 12:5: PRINT(\"in block\", err.message)\n",
            "in block Invalid JSON: expected object key at position 1\n",
            "at line 13:5: c = \"set\"\n",
            "at line 15:1: loop t in [\"1\", \"{x\", \"2\"] do …\n",
            "at line 16:5: n = JSON_PARSE(t) otherwise continue\n",
            "at line 17:5: PRINT(\"n\", n)\n",
            "n 1\n",
            "at line 16:5: n = JSON_PARSE(t) otherwise continue\n",
            "at line 16:5: n = JSON_PARSE(t) otherwise continue\n",
            "at line 17:5: PRINT(\"n\", n)\n",
            "n 2\n",
            "at line 19:1: d = parse(\"{nope\")\n",
            "at line 5:5: v = JSON_PARSE(t) otherwise return \"bad: \" + t\n",
            "parse returned \"bad: {nope\"\n",
            "at line 20:1: e = JSON_PARSE(\"{bad\") otherwise JSON_PARSE(\"{worse\") otherwise [dflt()]\n",
            "at line 2:5: return \"from dflt\"\n",
            "dflt returned \"from dflt\"\n",
            "at line 21:1: PRINT(a, b, c, d, e)\n",
            "[ 1 ] from dflt set bad: {nope [ 'from dflt' ]\n",
            "at line 22:1: x = JSON_PARSE(\"{bad\") otherwise return \"top return\"\n",
            "\"top return\"\n",
            "\"end of input\"\n",
        ),
        ..Case::EMPTY
    }
    .check("stepping_through_statements_with_otherwise");
}

// ---- load-time refusals (spec v0.37.0) ---------------------------------------------------------

/// The load-time checks of spec v0.37.0 (and v0.39.0's `onstop`) at the prompt: an input that
/// breaks one is refused as a runtime error before any of it runs, and the session goes on.
#[test]
fn load_time_refusals_at_the_prompt() {
    Case {
        stdin: concat!(
            "break\n",
            "continue\n",
            "PRINT(\"never\") break\n",
            "function f() do\n",
            "    return\n",
            "        1\n",
            "end\n",
            "if true then\n",
            "    onerror failure do\n",
            "    end\n",
            "end\n",
            "PRINT(1) onerror failure do end\n",
            "onerror failure do end onerror failure do end\n",
            "onstop do\n",
            "end\n",
            "function f() do\n",
            "    onstop do\n",
            "    end\n",
            "    PRINT(1)\n",
            "end\n",
            "\"ok\"\n",
        ),
        stdout: concat!(
            "Runtime error: Runtime Error at line 1:1: 'break' must be inside a loop\n",
            "Runtime error: Runtime Error at line 1:1: 'continue' must be inside a loop\n",
            "Runtime error: Runtime Error at line 1:16: 'break' must be inside a loop\n",
            "Runtime error: Runtime Error at line 2:5: The value of 'return' must start on the same line\n",
            "Runtime error: Runtime Error at line 2:5: 'onerror' must come right after the imports\n",
            "Runtime error: Runtime Error at line 1:10: 'onerror' must come right after the imports\n",
            "Runtime error: Runtime Error at line 1:24: A script can have only one 'onerror'\n",
            "Runtime error: Runtime Error at line 1:1: 'onstop' must come at the end of a function\n",
            "Runtime error: Runtime Error at line 2:5: 'onstop' must come at the end of a function\n",
            "\"ok\"\n",
        ),
        ..Case::EMPTY
    }
    .check("load_time_refusals_at_the_prompt");
}

/// A fallback `continue` or `break` outside a loop is refused the same way.
#[test]
fn otherwise_break_and_continue_need_a_loop_at_the_prompt() {
    Case {
        stdin: concat!(
            "JSON_PARSE(\"{bad\") otherwise continue\n",
            "JSON_PARSE(\"{bad\") otherwise break\n",
            "loop i in [1..3] do\n",
            "    JSON_PARSE(\"{bad\") otherwise continue\n",
            "    PRINT(\"never\")\n",
            "end\n",
            "\"ok\"\n",
        ),
        stdout: concat!(
            "Runtime error: Runtime Error at line 1:30: 'continue' must be inside a loop\n",
            "Runtime error: Runtime Error at line 1:30: 'break' must be inside a loop\n",
            "\"ok\"\n",
        ),
        ..Case::EMPTY
    }
    .check("otherwise_break_and_continue_need_a_loop_at_the_prompt");
}

/// `:load` only reads and parses: a script that breaks a load-time rule is loaded and listed, and
/// refused by `:run` and `:debug` — before its first statement, so `:debug` does not pause.
#[test]
fn load_accepts_a_script_that_run_refuses() {
    Case {
        files: &[("b.tee", concat!(
            "PRINT(\"never\")\n",
            "break\n",
        ))],
        stdin: concat!(
            ":load {DIR}/b.tee\n",
            ":list\n",
            ":run\n",
            ":debug\n",
            "\"ok\"\n",
        ),
        stdout: concat!(
            "loaded {DIR}/b.tee — :run runs it, :debug pauses at its first statement\n",
            " 1  PRINT(\"never\")\n",
            " 2  break\n",
            "Runtime error: Runtime Error at line 2:1: 'break' must be inside a loop\n",
            "Runtime error: Runtime Error at line 2:1: 'break' must be inside a loop\n",
            "\"ok\"\n",
        ),
        ..Case::EMPTY
    }
    .check("load_accepts_a_script_that_run_refuses");
}

/// `-i` with a script refused at load: the refusal on stdout, then the REPL (exit 0).
#[test]
fn preload_refused_at_load() {
    Case {
        files: &[("b.tee", concat!(
            "x = 1\n",
            "PRINT(\"never\")\n",
            "onerror failure do\n",
            "end\n",
        ))],
        args: &["-i", "b.tee"],
        stdin: concat!(
            "x\n",
            "\"ok\"\n",
        ),
        stdout: concat!(
            "Runtime error: Runtime Error at line 3:1: 'onerror' must come right after the imports\n",
            "Runtime error: Runtime Error at line 1:1: Variable 'x' is not defined\n",
            "\"ok\"\n",
        ),
        ..Case::EMPTY
    }
    .check("preload_refused_at_load");
}

/// Code evaluated at the `debug>` prompt is not refused at load: a `break` or `continue` there is
/// swallowed as before, and a misplaced `onerror` is a statement that does nothing.
#[test]
fn code_evaluated_at_the_debug_prompt_is_not_checked_at_load() {
    Case {
        files: &[("d.tee", concat!(
            "loop i in [1..2] do\n",
            "    debug\n",
            "end\n",
            "PRINT(\"end\")\n",
        ))],
        stdin: concat!(
            ":run {DIR}/d.tee\n",
            "break\n",
            "continue\n",
            "PRINT(\"a\") onerror failure do PRINT(\"handler\") end\n",
            "onstop failure do end\n",
            "i\n",
            ":c\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 2:5\n",
            "a\n",
            "1\n",
            "debug at line 2:5\n",
            "end\n",
        ),
        ..Case::EMPTY
    }
    .check("code_evaluated_at_the_debug_prompt_is_not_checked_at_load");
}

// ---- 0.49.0: :list at the debug> prompt ------------------------------------------------------------

/// Java `ReplTest.listAtTheDebugPromptShowsTheLinesAroundThePausedOne`.
#[test]
fn list_at_the_debug_prompt_shows_the_lines_around_the_paused_one() {
    Case {
        files: &[("s.tee", concat!(
            "x1 = 1\n",
            "x2 = 2\n",
            "x3 = 3\n",
            "x4 = 4\n",
            "x5 = 5\n",
            "x6 = 6\n",
            "x7 = 7\n",
            "x8 = 8\n",
            "x9 = 9\n",
            "x10 = 10\n",
            "x11 = 11\n",
            "x12 = 12\n",
            "x13 = 13\n",
            "x14 = 14\n",
            "debug\n",
            "x16 = 16\n",
            "x17 = 17\n",
            "x18 = 18\n",
            "x19 = 19\n",
            "x20 = 20\n",
            "x21 = 21\n",
            "x22 = 22\n",
            "x23 = 23\n",
            "x24 = 24\n",
            "x25 = 25\n",
            "x26 = 26\n",
            "x27 = 27\n",
            "x28 = 28\n",
            "x29 = 29\n",
            "debug\n",
        ))],
        stdin: ":run {DIR}/s.tee\n:list\n:c\n:l\n:c\n",
        stdout: concat!(
            "debug at line 15:1\n",
            "10   x10 = 10\n",
            "11   x11 = 11\n",
            "12   x12 = 12\n",
            "13   x13 = 13\n",
            "14   x14 = 14\n",
            "15 > debug\n",
            "16   x16 = 16\n",
            "17   x17 = 17\n",
            "18   x18 = 18\n",
            "19   x19 = 19\n",
            "20   x20 = 20\n",
            "debug at line 30:1\n",
            "25   x25 = 25\n",
            "26   x26 = 26\n",
            "27   x27 = 27\n",
            "28   x28 = 28\n",
            "29   x29 = 29\n",
            "30 > debug\n",
        ),
        ..Case::EMPTY
    }
    .check("list_at_the_debug_prompt_shows_the_lines_around_the_paused_one");
}

/// Java `ReplTest.listAllAtTheDebugPromptShowsTheWholeSourceWithItsBreakpoints`.
#[test]
fn list_all_at_the_debug_prompt_shows_the_whole_source_with_its_breakpoints() {
    Case {
        files: &[("step.tee", concat!(
            "function inner(n) do\n",
            "    x = n * 2\n",
            "    return x\n",
            "end\n",
            "a = 1\n",
            "debug\n",
            "b = inner(a)\n",
            "PRINT(b)\n",
        ))],
        stdin: ":b 2\n:b 7\n:run {DIR}/step.tee\n:c\n:list all\n:bd\n:c\n",
        stdout: concat!(
            "breakpoint added at line 2\n",
            "breakpoint added at line 7\n",
            "debug at line 6:1\n",
            "breakpoint at line 7:1: b = inner(a)\n",
            " 1   function inner(n) do\n",
            " 2*      x = n * 2\n",
            " 3       return x\n",
            " 4   end\n",
            " 5   a = 1\n",
            " 6   debug\n",
            " 7*> b = inner(a)\n",
            " 8   PRINT(b)\n",
            "all breakpoints deleted\n",
            "2\n",
        ),
        ..Case::EMPTY
    }
    .check("list_all_at_the_debug_prompt_shows_the_whole_source_with_its_breakpoints");
}

/// Java `ReplTest.listAtTheDebugPromptShowsTheInputAFunctionWasTypedIn`: the pause is inside `f`,
/// so the listing is the input that defined `f`, not the call.
#[test]
fn list_at_the_debug_prompt_shows_the_input_a_function_was_typed_in() {
    Case {
        stdin: concat!(
            "function f(a) do\n",
            "    b = a + 1\n",
            "    debug\n",
            "    return b\n",
            "end\n",
            "x = 1\n",
            "f(x)\n",
            ":l\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 3:5\n",
            " 1   function f(a) do\n",
            " 2       b = a + 1\n",
            " 3 >     debug\n",
            " 4       return b\n",
            " 5   end\n",
            "2\n",
        ),
        ..Case::EMPTY
    }
    .check("list_at_the_debug_prompt_shows_the_input_a_function_was_typed_in");
}

/// Java `ReplTest.listAtTheDebugPromptInsideAnImportedFunctionShowsTheModule`: line 2 is a
/// breakpoint of the script; the module's own line 2 is not one.
#[test]
fn list_at_the_debug_prompt_inside_an_imported_function_shows_the_module() {
    Case {
        files: &[
            ("calc.tee", "function twice(n) do\n    debug\n    return n * 2\nend\n"),
            ("main.tee", "import calc as c\nx = 1\nPRINT(c::twice(x))\n"),
        ],
        stdin: ":b 2\n:run {DIR}/main.tee\n:l\n:c\n:l\n:c\n",
        stdout: concat!(
            "breakpoint added at line 2\n",
            "breakpoint at line 2:1: x = 1\n",
            " 1   import calc as c\n",
            " 2*> x = 1\n",
            " 3   PRINT(c::twice(x))\n",
            "debug at line 2:5\n",
            " 1   function twice(n) do\n",
            " 2 >     debug\n",
            " 3       return n * 2\n",
            " 4   end\n",
            "2\n",
        ),
        ..Case::EMPTY
    }
    .check("list_at_the_debug_prompt_inside_an_imported_function_shows_the_module");
}

/// Java `ReplTest.listAtTheDebugPromptTakesOnlyAll`.
#[test]
fn list_at_the_debug_prompt_takes_only_all() {
    Case {
        stdin: "debug\n:list 3\n:c\n",
        stdout: "debug at line 1:1\n",
        stderr: "propertee2: usage: :list [all]\n",
        ..Case::EMPTY
    }
    .check("list_at_the_debug_prompt_takes_only_all");
}

/// What the listing shows besides Java's own tests (each checked against the reference): the
/// source as it was read although the file changed during the run, a CRLF file, a short file at
/// its start, argument forms (`:list  all ` with spaces; `:l\tall`, `:lall` and `:listall`, which
/// are not the command), `:l` after a step into a module function, a worker's pause, and a
/// function typed at the `debug>` prompt (its listing is that input). The `-i` script and numbers
/// wider than two digits have their own scenarios below.
#[test]
fn list_at_the_debug_prompt_edge_cases() {
    Case {
        files: &[
            ("edit.tee", "a = 1\nWRITE_FILE(\"edit.tee\", \"changed\\n\")\ndebug\nPRINT(READ_FILE(\"edit.tee\").value)\n"),
            ("crlf.tee", "a = 1\r\ndebug\r\nb = 2\r\n"),
            ("short.tee", "debug\nx = 1\n"),
            ("mod.tee", "function g(n) do\n    return n + 1\nend\n"),
            ("stepin.tee", "import mod as m\ndebug\nPRINT(m::g(1))\n"),
            ("worker.tee", "function job(n) do\n    debug\n    return n\nend\nmulti r do\n    thread a: job(1)\nend\nPRINT(r.a.value)\n"),
        ],
        stdin: concat!(
            ":run {DIR}/edit.tee\n", ":l\n", ":c\n",
            ":run {DIR}/crlf.tee\n", ":list all\n", ":c\n",
            ":run {DIR}/short.tee\n", ":list  all \n", ":l\tall\n", ":lall\n", ":listall\n", ":c\n",
            ":run {DIR}/stepin.tee\n", ":n\n", ":s\n", ":l\n", ":c\n",
            ":run {DIR}/worker.tee\n", ":l all\n", ":c\n",
            "debug\n", "function h() do\n", "  debug\n", "  return 5\n", "end\n", ":c\n",
            "h()\n", ":l\n", ":c\n",
        ),
        stdout: concat!(
            "debug at line 3:1\n",
            " 1   a = 1\n",
            " 2   WRITE_FILE(\"edit.tee\", \"changed\\n\")\n",
            " 3 > debug\n",
            " 4   PRINT(READ_FILE(\"edit.tee\").value)\n",
            "changed\n",
            "\n",
            "debug at line 2:1\n",
            " 1   a = 1\r\n",
            " 2 > debug\r\n",
            " 3   b = 2\r\n",
            "debug at line 1:1\n",
            " 1 > debug\n",
            " 2   x = 1\n",
            "debug at line 2:1\n",
            "at line 3:1: PRINT(m::g(1))\n",
            "at line 2:5: return n + 1\n",
            " 1   function g(n) do\n",
            " 2 >     return n + 1\n",
            " 3   end\n",
            "2\n",
            "debug at line 2:5 in worker 1 (job)\n",
            " 1   function job(n) do\n",
            " 2 >     debug\n",
            " 3       return n\n",
            " 4   end\n",
            " 5   multi r do\n",
            " 6       thread a: job(1)\n",
            " 7   end\n",
            " 8   PRINT(r.a.value)\n",
            "1\n",
            "debug at line 1:1\n",
            "debug at line 2:3\n",
            " 1   function h() do\n",
            " 2 >   debug\n",
            " 3     return 5\n",
            " 4   end\n",
            "5\n",
        ),
        stderr: concat!(
            "propertee2: syntax error at 1:1 - extraneous input ':' expecting {<EOF>, '(', '-', '{', '[', 'if', 'loop', 'break', 'continue', 'function', 'thread', 'return', 'not', 'true', 'false', 'null', 'multi', 'debug', 'import', 'onerror', 'onstop', '::', ID, INTEGER, STRING}\n",
            "propertee2: syntax error at 1:1 - extraneous input ':' expecting {<EOF>, '(', '-', '{', '[', 'if', 'loop', 'break', 'continue', 'function', 'thread', 'return', 'not', 'true', 'false', 'null', 'multi', 'debug', 'import', 'onerror', 'onstop', '::', ID, INTEGER, STRING}\n",
            "propertee2: syntax error at 1:1 - extraneous input ':' expecting {<EOF>, '(', '-', '{', '[', 'if', 'loop', 'break', 'continue', 'function', 'thread', 'return', 'not', 'true', 'false', 'null', 'multi', 'debug', 'import', 'onerror', 'onstop', '::', ID, INTEGER, STRING}\n",
        ),
        ..Case::EMPTY
    }
    .check("list_at_the_debug_prompt_edge_cases");
}

/// `-i script.tee`: the session's source id is the script's path, so a breakpoint set at its
/// pause is marked in its listing, and in a script `:run` later in the same session (checked
/// against the reference).
#[test]
fn list_at_the_debug_prompt_in_an_i_script() {
    Case {
        files: &[
            ("p.tee", "a = 1\ndebug\nb = 2\nPRINT(a + b)\n"),
            ("q.tee", "x = 1\ny = 2\n"),
        ],
        args: &["-i", "{DIR}/p.tee"],
        stdin: ":b 3\n:l all\n:bd 3\n:c\n:debug {DIR}/q.tee\n:b 2\n:l\n:c\n",
        stdout: concat!(
            "debug at line 2:1\n",
            "breakpoint added at line 3\n",
            " 1   a = 1\n",
            " 2 > debug\n",
            " 3*  b = 2\n",
            " 4   PRINT(a + b)\n",
            "breakpoint deleted at line 3\n",
            "3\n",
            "at line 1:1: x = 1\n",
            "breakpoint added at line 2\n",
            " 1 > x = 1\n",
            " 2*  y = 2\n",
            "breakpoint at line 2:1: y = 2\n",
        ),
        ..Case::EMPTY
    }
    .check("list_at_the_debug_prompt_in_an_i_script");
}

/// A source of 120 lines: the numbers are three digits wide in every listing — the window at the
/// start, in the middle (around 98–101, where the breakpoints are) and at the end — because the
/// width is that of the whole source's last number (Java `printLines`). Checked against the
/// reference.
#[test]
fn list_at_the_debug_prompt_numbers_as_wide_as_the_source_s_last_line() {
    let big: String = (1..=120).map(|i| if [3, 99, 117].contains(&i) { "debug\n".to_string() } else { format!("x{i} = {i}\n") }).collect();
    let files: &'static [(&'static str, &'static str)] = Box::leak(vec![("big.tee", &*Box::leak(big.into_boxed_str()))].into_boxed_slice());
    Case {
        files,
        stdin: ":b 1\n:b 98\n:b 101\n:debug {DIR}/big.tee\n:l\n:c\n:l\n:c\n:l\n:c\n:l\n:c\n:l\n:c\n:l\n:c\n",
        stdout: concat!(
            "breakpoint added at line 1\n",
            "breakpoint added at line 98\n",
            "breakpoint added at line 101\n",
            "breakpoint at line 1:1: x1 = 1\n",
            "  1*> x1 = 1\n",
            "  2   x2 = 2\n",
            "  3   debug\n",
            "  4   x4 = 4\n",
            "  5   x5 = 5\n",
            "  6   x6 = 6\n",
            "debug at line 3:1\n",
            "  1*  x1 = 1\n",
            "  2   x2 = 2\n",
            "  3 > debug\n",
            "  4   x4 = 4\n",
            "  5   x5 = 5\n",
            "  6   x6 = 6\n",
            "  7   x7 = 7\n",
            "  8   x8 = 8\n",
            "breakpoint at line 98:1: x98 = 98\n",
            " 93   x93 = 93\n",
            " 94   x94 = 94\n",
            " 95   x95 = 95\n",
            " 96   x96 = 96\n",
            " 97   x97 = 97\n",
            " 98*> x98 = 98\n",
            " 99   debug\n",
            "100   x100 = 100\n",
            "101*  x101 = 101\n",
            "102   x102 = 102\n",
            "103   x103 = 103\n",
            "debug at line 99:1\n",
            " 94   x94 = 94\n",
            " 95   x95 = 95\n",
            " 96   x96 = 96\n",
            " 97   x97 = 97\n",
            " 98*  x98 = 98\n",
            " 99 > debug\n",
            "100   x100 = 100\n",
            "101*  x101 = 101\n",
            "102   x102 = 102\n",
            "103   x103 = 103\n",
            "104   x104 = 104\n",
            "breakpoint at line 101:1: x101 = 101\n",
            " 96   x96 = 96\n",
            " 97   x97 = 97\n",
            " 98*  x98 = 98\n",
            " 99   debug\n",
            "100   x100 = 100\n",
            "101*> x101 = 101\n",
            "102   x102 = 102\n",
            "103   x103 = 103\n",
            "104   x104 = 104\n",
            "105   x105 = 105\n",
            "106   x106 = 106\n",
            "debug at line 117:1\n",
            "112   x112 = 112\n",
            "113   x113 = 113\n",
            "114   x114 = 114\n",
            "115   x115 = 115\n",
            "116   x116 = 116\n",
            "117 > debug\n",
            "118   x118 = 118\n",
            "119   x119 = 119\n",
            "120   x120 = 120\n",
        ),
        ..Case::EMPTY
    }
    .check("list_at_the_debug_prompt_numbers_as_wide_as_the_source_s_last_line");
}

/// Spec v0.39.0: code evaluated at a worker's `debug>` prompt that runs into the stop of that
/// worker — here one it asked for itself — ends the break at once, as the jar's console is left by
/// the stop: the worker's `onstop` block runs, the run goes on, and the rest of the input goes to
/// the prompt after the run (`:c` is no command there).
#[test]
fn a_stop_met_by_code_evaluated_at_the_debug_prompt_ends_the_break() {
    Case {
        files: &[("w.tee", concat!(
            "function w() do\n",
            "    i = 0\n",
            "    loop i < 3 do\n",
            "        i = i + 1\n",
            "        debug\n",
            "        PRINT(\"iter\", i)\n",
            "    end\n",
            "    onstop do\n",
            "        PRINT(\"on stop i =\", i)\n",
            "        return i\n",
            "    end\n",
            "end\n",
            "multi r do\n",
            "    thread w: w()\n",
            "end\n",
            "PRINT(r.w.status, r.w.value)\n",
        ))],
        args: &["-i", "{DIR}/w.tee"],
        stdin: concat!(
            "STOP_THREAD(\"w\")\n",
            "loop j in [1, 2] do PRINT(\"eval\", j) end\n",
            "PRINT(\"after\")\n",
            ":c\n",
        ),
        stdout: concat!(
            "debug at line 5:9 in worker 1 (w)\n",
            "on stop i = 1\n",
            "stopped 1\n",
            "after\n",
        ),
        stderr: "propertee2: syntax error at 1:1 - extraneous input ':' expecting {<EOF>, '(', '-', '{', '[', 'if', 'loop', 'break', 'continue', 'function', 'thread', 'return', 'not', 'true', 'false', 'null', 'multi', 'debug', 'import', 'onerror', 'onstop', '::', ID, INTEGER, STRING}\n",
        ..Case::EMPTY
    }
    .check("a_stop_met_by_code_evaluated_at_the_debug_prompt_ends_the_break");
}
