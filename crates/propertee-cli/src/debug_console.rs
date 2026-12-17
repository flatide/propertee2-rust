//! The pdb-style `debug>` console (Java `cli/Repl.debugSession` — the REPL's `DebugHandler` — and
//! `Repl.breakpointCommand`).
//!
//! It runs on the paused fiber, holding the baton: the whole run is frozen while it reads stdin
//! (the intended all-stop freeze). Bare input evaluates in the paused scope with the REPL's
//! continuation and echo rules; `:c` resumes, `:n`/`:s`/`:r` step, `:q` aborts the run keeping
//! the session, `:w` shows the call chain, `:l`/`:list` the source around the paused line,
//! `:vars`/`:globals` dump state, `:b`/`:bd` edit breakpoints. End of input continues the run, so
//! piped input that ends mid-debug just resumes. Values — the echo, `:vars`, `:globals`,
//! `f returned …` — are shown as JSON ([`crate::repl::show`], Java 0.58.0).

use crate::breakpoints::BreakpointBook;
use crate::console::{self, Output};
use crate::java;
use crate::repl::{print_echo, print_lines, show, source_lines, ReplIo};
use propertee_core::interp::{BreakReason, BreakReply, DebugCommand, DebugFrame, DebugHandler, EvalError};
use propertee_core::parser;
use propertee_core::value::Obj;

/// The debugger console's help text (`:help` at the `debug>` prompt).
pub const HELP: &str = "ProperTee debugger — the run is paused before the shown statement.
Bare input evaluates in the paused scope: locals and globals are
readable AND assignable; the trailing expression value is echoed
as JSON.
  :c, :continue  resume the run
  :n, :next      step to the next statement (over calls)
  :s, :step      step into function calls
  :r, :return    run until the current function returns
  :w, :where     call stack and current position
  :l, :list      the source around the paused line (:l all — all of it)
  :b [line]      list breakpoints / add one
  :bd [line]     delete one breakpoint / all of them
  :vars          the paused function's parameters and locals
  :globals       the global variables
  :q, :quit      abort the run (the REPL session keeps its state)
  :help          this help";

/// The REPL's debug handler (Java: the `frame -> debugSession(…)` lambda of `Repl.run`).
pub struct DebugConsole {
    book: BreakpointBook,
    io: ReplIo,
    source_id: String,
}

impl DebugConsole {
    /// A console over the REPL's breakpoints and streams, for a session whose own scripts and
    /// input have the source id `source_id` (the lines `:b` sets are theirs).
    pub fn new(book: BreakpointBook, io: ReplIo, source_id: &str) -> DebugConsole {
        DebugConsole { book, io, source_id: source_id.to_string() }
    }
}

impl DebugHandler for DebugConsole {
    fn on_break(&mut self, frame: &mut dyn DebugFrame) -> BreakReply {
        BreakReply::Resume(debug_session(frame, &self.source_id, &self.book, &self.io))
    }
}

/// `line L:C`, plus ` in worker N (name)` for a `multi` worker. The column counts from 1, as in
/// the error report (spec v0.37.0); the frame counts it from 0.
fn position(frame: &dyn DebugFrame) -> String {
    let mut position = format!("line {}:{}", frame.line(), frame.column() + 1);
    if frame.thread_id() != 0 {
        position.push_str(&format!(" in worker {} ({})", frame.thread_id(), frame.thread_name()));
    }
    position
}

/// Java `Repl.debugSession`: the prompt loop of one break; returns how to resume.
/// `session_source_id` is the source id of the session's own scripts and input.
pub fn debug_session(frame: &mut dyn DebugFrame, session_source_id: &str, book: &BreakpointBook, io: &ReplIo) -> DebugCommand {
    let out = &io.out;
    let position = position(frame);
    for ret in frame.returns() {
        // 0.29.0: auto-display crossed return values (as JSON since Java 0.58.0)
        match show(&ret.value) {
            Ok(text) => out.println(&format!("{} returned {text}", ret.function)),
            Err(e) => out.println(&format!("Runtime error: {}", e.positioned())),
        }
    }
    match frame.reason() {
        BreakReason::DebugStatement => out.println(&format!(
            "debug at {position}{}",
            if io.interactive { " — :c continues, :help for commands" } else { "" }
        )),
        BreakReason::Breakpoint => out.println(&format!("breakpoint at {position}: {}", frame.statement_text())),
        BreakReason::Step => out.println(&format!("at {position}: {}", frame.statement_text())),
    }
    let mut buffer = String::new();
    loop {
        if io.interactive {
            out.print(if buffer.is_empty() { "debug> " } else { "...> " });
        }
        let line = match console::read_line(&io.input) {
            Ok(Some(line)) => line,
            Ok(None) => return DebugCommand::Continue, // EOF: continue the run
            Err(_) => return DebugCommand::Continue,   // input gone: resume the run
        };

        if buffer.is_empty() {
            let trimmed = java::trim(&line);
            if trimmed.is_empty() {
                continue;
            }
            match trimmed {
                ":c" | ":continue" => return DebugCommand::Continue,
                ":q" | ":quit" => return DebugCommand::Quit,
                ":n" | ":next" => return DebugCommand::StepOver,
                ":s" | ":step" => return DebugCommand::StepInto,
                ":r" | ":return" => return DebugCommand::StepOut,
                ":w" | ":where" => {
                    let mut chain = String::from("top level");
                    for call in frame.call_stack() {
                        chain.push_str(" → ");
                        chain.push_str(&call.function);
                        chain.push_str(" (called at ");
                        if !call.source_id.starts_with('<') {
                            chain.push_str(&call.source_id);
                            chain.push(' ');
                        }
                        chain.push_str(&format!("{}:{})", call.line, call.column + 1));
                    }
                    out.println(&chain);
                    out.println(&format!("at {position}: {}", frame.statement_text()));
                    continue;
                }
                ":vars" => {
                    dump(out, &frame.locals(), "(no locals — top level; use :globals)");
                    continue;
                }
                ":globals" => {
                    dump(out, &frame.globals(), "(no globals)");
                    continue;
                }
                ":help" => {
                    out.println(HELP);
                    continue;
                }
                _ => {
                    if breakpoint_command(trimmed, book, out, &io.err) {
                        continue;
                    }
                    if list_command(trimmed, &*frame, session_source_id, book, out, &io.err) {
                        continue;
                    }
                }
            }
        }

        buffer.push_str(&line);
        buffer.push('\n');
        if let Err(e) = parser::parse(&buffer, "<memory>") {
            if e.at_eof && !java::trim(&line).is_empty() {
                continue; // incomplete construct: keep reading
            }
            io.err.println(&format!("propertee2: {}", e.message));
            buffer.clear();
            continue;
        }
        let snippet = std::mem::take(&mut buffer);
        let result = frame.eval(&snippet);
        if frame.unwinding() {
            // the evaluated code ran into a stop of the run or of this thread (a `STOP_THREAD` it
            // made itself, say): the jar's console is left at once by that stop, an exception it
            // does not print, and the rest of the input goes to the prompt after the break
            return DebugCommand::Continue;
        }
        match result {
            Ok(Some(echo)) => print_echo(&echo, out),
            Ok(None) => {}
            Err(EvalError::Runtime(e)) => out.println(&format!("Runtime error: {}", e.positioned())),
            // Unreachable: the input was parsed before.
            Err(EvalError::Syntax(e)) => io.err.println(&format!("propertee2: {}", e.message)),
        }
    }
}

/// Java `Repl.breakpointCommand`: `:b [line]` / `:bd [line]`, shared by the `pt>` and `debug>`
/// prompts. Returns true when it consumed the input.
pub fn breakpoint_command(trimmed: &str, book: &BreakpointBook, out: &Output, err: &Output) -> bool {
    if trimmed != ":b" && trimmed != ":bd" && !trimmed.starts_with(":b ") && !trimmed.starts_with(":bd ") {
        return false;
    }
    let delete = trimmed.starts_with(":bd");
    let arg = java::trim(&trimmed[if delete { 3 } else { 2 }..]);
    if arg.is_empty() {
        if delete {
            book.clear();
            out.println("all breakpoints deleted");
        } else {
            let lines = book.sorted();
            if lines.is_empty() {
                out.println("(no breakpoints)");
            } else {
                let listed: Vec<String> = lines.iter().map(i64::to_string).collect();
                out.println(&format!("breakpoints: {}", listed.join(", ")));
            }
        }
        return true;
    }
    let line_no = match java::parse_int(arg) {
        Ok(n) => n,
        Err(_) => {
            err.println(&format!("propertee2: not a line number: {arg}"));
            return true;
        }
    };
    if delete {
        out.println(&if book.remove(line_no) {
            format!("breakpoint deleted at line {line_no}")
        } else {
            format!("no breakpoint at line {line_no}")
        });
    } else {
        book.add(line_no);
        out.println(&format!("breakpoint added at line {line_no}"));
    }
    true
}

/// How many lines `:list` at the `debug>` prompt shows on each side of the paused one (Java
/// `Repl.LINES_AROUND`).
const LINES_AROUND: usize = 5;

/// Java `Repl.listCommand` (0.49.0): `:list [all]` (or `:l`) at the `debug>` prompt — the source
/// the run is paused in, as it was when it was read ([`DebugFrame::source_text`]): the lines
/// around the paused one, or all of them, with `>` on the paused line. The breakpoints `:b` sets
/// are lines of the session's own scripts and input, so they are marked only there, not in an
/// imported module. Returns true when it consumed the input.
pub fn list_command(trimmed: &str, frame: &dyn DebugFrame, session_source_id: &str, book: &BreakpointBook, out: &Output, err: &Output) -> bool {
    let long_name = trimmed == ":list" || trimmed.starts_with(":list ");
    if !long_name && trimmed != ":l" && !trimmed.starts_with(":l ") {
        return false;
    }
    let arg = java::trim(&trimmed[if long_name { 5 } else { 2 }..]);
    if !arg.is_empty() && arg != "all" {
        err.println("propertee2: usage: :list [all]");
        return true;
    }
    let source = frame.source_text();
    let lines = source_lines(&source);
    let paused = frame.line() as usize;
    let (first, last) = if arg.is_empty() {
        (paused.saturating_sub(LINES_AROUND).max(1), (paused + LINES_AROUND).min(lines.len()))
    } else {
        (1, lines.len())
    };
    let marked = (frame.source_id() == session_source_id).then_some(book);
    print_lines(&lines, first, last, marked, paused, out);
    true
}

/// `:vars` / `:globals`: `name = <value as JSON>` per entry ([`show`]; in PRINT's display form
/// until Java 0.58.0), or the note when empty.
fn dump(out: &Output, vars: &Obj, empty_note: &str) {
    if vars.is_empty() {
        out.println(empty_note);
        return;
    }
    for (name, value) in vars.iter() {
        match show(value) {
            Ok(text) => out.println(&format!("{name} = {text}")),
            Err(e) => out.println(&format!("Runtime error: {}", e.positioned())),
        }
    }
}
