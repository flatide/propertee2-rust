//! The interactive REPL (banner, `pt>`/`...>` prompts, the `debug>` prompt and its hint, Ctrl-D at
//! the debug prompt resuming the run) with the real engine session, in-process: the REPL runs
//! with `interactive` set and a terminal-like input whose end of input is not sticky (Ctrl-D ends
//! only the read that sees it). The expected texts are the Java reference's (0.50.0) program
//! output on a pseudo-terminal with echo off (stdout and stderr on the same terminal), for the
//! same keystrokes (recorded with the 0.47.0 jar, and again with the 0.50.0 jar on 2026-11-29:
//! the same text but the banner's version and the `debug>` help's `:l, :list` line of 0.49.0).

mod common;
use common::TempDir;
use propertee_cli::console::{shared_input, Capture};
use propertee_cli::repl::{self, ReplIo, ReplOptions};
use propertee_core::value::Obj;
use std::collections::VecDeque;
use std::io::Read;
use std::path::PathBuf;

/// Keystrokes as a terminal delivers them: one line per read, `None` = Ctrl-D (one empty read).
struct Terminal(VecDeque<Option<&'static str>>);

impl Read for Terminal {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.0.pop_front() {
            None | Some(None) => Ok(0),
            Some(Some(line)) => {
                let n = line.len().min(buf.len());
                buf[..n].copy_from_slice(&line.as_bytes()[..n]);
                if n < line.len() {
                    // the rest of a long line on the next read
                    self.0.push_front(Some(&line[n..]));
                }
                Ok(n)
            }
        }
    }
}

/// Run the REPL interactively over `keys`; everything it printed (stdout and stderr interleaved).
fn interactive(keys: &[Option<&'static str>], preload: Option<String>, module_root: PathBuf) -> String {
    let screen = Capture::new();
    let io = ReplIo {
        input: shared_input(Terminal(keys.iter().copied().collect())),
        out: screen.output(),
        err: screen.output(),
        interactive: true,
    };
    // the reference's version, so the banner reads as in its transcript
    let version = "0.50.0".to_string();
    let options = ReplOptions { props: Obj::new(), args: Vec::new(), preload, module_root, version, show_shell: false, show_result: false };
    repl::run(options, io).expect("the REPL ends normally");
    screen.text()
}

#[test]
fn prompts_help_continuations_and_ctrl_d_at_the_debug_prompt() {
    let dir = TempDir::new("interactive-prompts");
    let keys = [
        Some(":help\n"),
        Some("x = 1\n"),
        Some("if x == 1 then\n"),
        Some("PRINT(\"yes\")\n"),
        Some("end\n"),
        Some("debug\n"),
        Some(":help\n"),
        Some("x\n"),
        Some("if true then\n"),
        Some("\n"),
        None, // Ctrl-D at the debug prompt: the run resumes, the REPL keeps reading
        Some("1 +\n"),
        Some("2\n"),
        Some("  \n"),
        Some("nope(\n"),
        Some("\n"),
        None, // Ctrl-D at the main prompt: newline, exit
    ];
    assert_eq!(
        interactive(&keys, None, dir.path.clone()),
        concat!(
            "propertee2 0.50.0 REPL — :help for commands, :exit or Ctrl-D to quit\n",
            "pt> ProperTee REPL. Statements run as typed; globals and functions persist.\n",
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
            "pt> pt> ...> ...> yes\n",
            "pt> debug at line 1:1 — :c continues, :help for commands\n",
            "debug> ProperTee debugger — the run is paused before the shown statement.\n",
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
            "debug> 1\n",
            "debug> ...> propertee2: syntax error at 3:1 - mismatched input '<EOF>' expecting {'elseif', 'else', 'end'}\n",
            "debug> pt> ...> 3\n",
            "pt> pt> ...> propertee2: syntax error at 3:1 - mismatched input '<EOF>' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n",
            "pt> \n",
        )
    );
}

#[test]
fn preloaded_script_stepping_breakpoints_and_reruns() {
    let dir = TempDir::new("interactive-preload");
    dir.write(
        "script.tee",
        concat!(
            "function sq(n) do\n",
            "    r = n * n\n",
            "    return r\n",
            "end\n",
            "a = 1\n",
            "debug\n",
            "b = sq(a + 1)\n",
            "PRINT(a, b)\n",
        ),
    );
    let keys = [
        Some(":n\n"),
        Some(":s\n"),
        Some(":w\n"),
        Some(":vars\n"),
        Some(":r\n"),
        Some(":globals\n"),
        Some(":c\n"),
        Some(":b 2\n"),
        Some(":list\n"),
        Some(":debug\n"),
        Some(":c\n"),
        Some(":c\n"),
        Some(":q\n"),
        Some(":bd\n"),
        Some(":run\n"),
        None, // Ctrl-D at the debug prompt: the rerun completes
        Some(":exit\n"),
    ];
    let screen = interactive(&keys, Some(dir.file("script.tee")), dir.path.clone());
    assert_eq!(
        dir.mask(&screen),
        concat!(
            "propertee2 0.50.0 REPL — :help for commands, :exit or Ctrl-D to quit\n",
            "debug at line 6:1 — :c continues, :help for commands\n",
            "debug> at line 7:1: b = sq(a + 1)\n",
            "debug> at line 2:5: r = n * n\n",
            "debug> top level → sq (called at {DIR}/script.tee 7:5)\n",
            "at line 2:5: r = n * n\n",
            "debug> n = 2\n",
            "debug> sq returned 4\n",
            "at line 8:1: PRINT(a, b)\n",
            "debug> a = 1\n",
            "b = 4\n",
            "debug> 1 4\n",
            "pt> breakpoint added at line 2\n",
            "pt>  1  function sq(n) do\n",
            " 2*     r = n * n\n",
            " 3      return r\n",
            " 4  end\n",
            " 5  a = 1\n",
            " 6  debug\n",
            " 7  b = sq(a + 1)\n",
            " 8  PRINT(a, b)\n",
            "pt> at line 1:1: function sq(n) do …\n",
            "debug> debug at line 6:1 — :c continues, :help for commands\n",
            "debug> breakpoint at line 2:5: r = n * n\n",
            "debug> debug: run aborted; session state kept\n",
            "pt> all breakpoints deleted\n",
            "pt> debug at line 6:1 — :c continues, :help for commands\n",
            "debug> 1 4\n",
            "pt> ",
        )
    );
}

/// `onerror` and `otherwise` at the prompts (spec v0.37.0): a preloaded script fails and its
/// handler opens the debugger; back at `pt>`, an input with its own handler, one whose handler
/// fails (`[HANDLER ERROR]` on stderr, after the error on stdout), a fallback echo, a fallback
/// block over a continuation, then a rerun whose handler is quit from the debugger — which
/// prints nothing more.
#[test]
fn handler_and_fallback_at_the_prompts() {
    let dir = TempDir::new("interactive-handler");
    dir.write(
        "h.tee",
        concat!(
            "onerror failure do\n",
            "    PRINT(\"h1\")\n",
            "    debug\n",
            "    PRINT(\"h2\")\n",
            "end\n",
            "PRINT(\"before\")\n",
            "x = nope\n",
        ),
    );
    let keys = [
        Some(":w\n"),
        Some("failure.message\n"),
        Some(":c\n"),
        Some("onerror failure do PRINT(\"handler:\", failure.message) return 5 end x = 1 / 0\n"),
        Some("onerror failure do y = nope end z = 1 / 0\n"),
        Some("JSON_PARSE(\"{bad\") otherwise \"fallback\"\n"),
        Some("x = JSON_PARSE(\"{bad\") otherwise err do\n"),
        Some("    PRINT(err.message)\n"),
        Some("    x = 0\n"),
        Some("end\n"),
        Some(":run\n"),
        Some(":q\n"), // in the handler: it ends, the run stays failed, nothing is printed
        Some("1 / 0\n"),
        None, // Ctrl-D at the main prompt: newline, exit
    ];
    let screen = interactive(&keys, Some(dir.file("h.tee")), dir.path.clone());
    assert_eq!(
        dir.mask(&screen),
        concat!(
            "propertee2 0.50.0 REPL — :help for commands, :exit or Ctrl-D to quit\n",
            "before\n",
            "Runtime error: Runtime Error at line 7:5: Variable 'nope' is not defined\n",
            "h1\n",
            "debug at line 3:5 — :c continues, :help for commands\n",
            "debug> top level\n",
            "at line 3:5: debug\n",
            "debug> \"Variable 'nope' is not defined\"\n",
            "debug> h2\n",
            "pt> Runtime error: Runtime Error at line 1:72: Division by zero\n",
            "handler: Division by zero\n",
            "pt> Runtime error: Runtime Error at line 1:37: Division by zero\n",
            "[HANDLER ERROR] Runtime Error at line 1:24: Variable 'nope' is not defined\n",
            "pt> \"fallback\"\n",
            "pt> ...> ...> ...> Invalid JSON: expected object key at position 1\n",
            "pt> before\n",
            "Runtime error: Runtime Error at line 7:5: Variable 'nope' is not defined\n",
            "h1\n",
            "debug at line 3:5 — :c continues, :help for commands\n",
            "debug> pt> Runtime error: Runtime Error at line 1:1: Division by zero\n",
            "pt> \n",
        )
    );
}
