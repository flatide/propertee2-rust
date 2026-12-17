//! The interactive REPL behind bare `propertee2` and `propertee2 -i script.tee` (Java `cli/Repl`).
//!
//! One `Engine::session` holds the state — globals and user functions persist across inputs; each
//! input runs with full script semantics. A line that parses runs immediately; a line whose parse
//! fails at end of input (an unclosed block, a dangling operator) opens a continuation — lines
//! accumulate until the buffer parses, and a blank line abandons the attempt and reports the
//! syntax error. The value of a trailing bare expression (or a top-level `return`) is echoed as
//! JSON ([`show`]; until Java 0.58.0 in PRINT's display form), except the empty object `{}`.
//! Script runtime errors print the same `Runtime error:` line as script mode and the session
//! continues; when the input has its own `onerror` handler the line comes before the handler's
//! output, and the value the handler returns is not echoed (spec v0.37.0). Prompts and the banner
//! appear only when stdin and stdout are terminals, so piped input produces clean output.
//!
//! The `debug` statement (and `:b` breakpoints, `:debug`) opens the debugger console
//! ([`crate::debug_console`]) in the paused scope.
//!
//! `--show-result` (Java 0.58.0): a script the session runs — the `-i` one, `:run`, `:debug` — is
//! followed by its result as one line of JSON, the line script mode prints, in place of the echo.
//! Typed input is echoed as ever.

use crate::breakpoints::BreakpointBook;
use crate::console::{self, Output, SharedInput};
use crate::debug_console::{breakpoint_command, DebugConsole};
use crate::file_module_resolver::FileModuleResolver;
use crate::{java, script, wiring};
use propertee_core::ast::Program;
use propertee_core::host::default::read_string;
use propertee_core::parser;
use propertee_core::task::{SimpleTaskRunner, TaskRunner};
use propertee_core::value::{format, Obj, Value};
use propertee_core::{EngineError, Session, SyntaxError, TeeError};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

/// The REPL's help text (`:help`).
pub const HELP: &str = "ProperTee REPL. Statements run as typed; globals and functions persist.
An unclosed block (if/loop/function ... end) continues on the next line;
a blank line abandons an unfinished input. The value of a trailing bare
expression is echoed as JSON ({} is not). A debug statement opens the
debugger.
  :help          this help
  :load <file>   load a script for :run/:debug/:list without running it
  :run [file]    run a script in this session (defaults to the loaded one)
  :debug [file]  run it paused at its first statement (same default)
  :list [file]   show a script with line numbers (same default)
  :b [line]      list breakpoints / add one (breaks in the debugger)
  :bd [line]     delete one breakpoint / all of them
  :exit, :quit   leave the REPL (Ctrl-D also works)";

/// The console streams the REPL and its debugger share.
#[derive(Clone)]
pub struct ReplIo {
    /// stdin, shared by the REPL prompt and the debugger prompt.
    pub input: SharedInput,
    /// stdout: prompts, echoes, PRINT output and `Runtime error:` lines.
    pub out: Output,
    /// stderr: `propertee2:` messages and the runs' diagnostics (`[THREAD ERROR] …`).
    pub err: Output,
    /// Prompts and banner (Java `System.console() != null`).
    pub interactive: bool,
}

/// What the REPL loop needs from a session (Java `Engine.Session.eval(source, pauseAtEntry)`).
pub trait ReplSession {
    /// [`Session::eval_with`]: run one input, paused before its first statement if asked.
    fn eval_with(&mut self, source: &str, pause_at_entry: bool) -> Result<Option<Value>, EngineError>;

    /// [`Session::result`]: what the last input left for its host (`--show-result`).
    fn result(&self) -> Result<Value, TeeError>;

    /// Parse an input; the loop does this first to find where the input ends (Java's REPL parses
    /// every input before `eval`). The default parses it with source id `<memory>`.
    fn parse(&self, source: &str) -> Result<Program, SyntaxError> {
        parser::parse(source, "<memory>")
    }

    /// Evaluate an input [`ReplSession::parse`] accepted, given that parse. The default evaluates
    /// the source again.
    fn eval_parsed(&mut self, source: &str, program: Program, pause_at_entry: bool) -> Result<Option<Value>, EngineError> {
        drop(program);
        self.eval_with(source, pause_at_entry)
    }
}

/// A session parses an input once: as its own `eval` would, so the loop's parse is the tree that
/// runs (the same text gives the same tree and the same errors, whatever the source id).
impl ReplSession for Session {
    fn eval_with(&mut self, source: &str, pause_at_entry: bool) -> Result<Option<Value>, EngineError> {
        Session::eval_with(self, source, pause_at_entry)
    }

    fn result(&self) -> Result<Value, TeeError> {
        Session::result(self)
    }

    fn parse(&self, source: &str) -> Result<Program, SyntaxError> {
        Session::parse(self, source)
    }

    fn eval_parsed(&mut self, _source: &str, program: Program, pause_at_entry: bool) -> Result<Option<Value>, EngineError> {
        Session::eval_parsed(self, program, pause_at_entry)
    }
}

/// The REPL's configuration (Java `Repl.run`'s parameters).
pub struct ReplOptions {
    /// `-p`: the session's built-in properties.
    pub props: Obj,
    /// `_ARGS` (the arguments after `-i script.tee`).
    pub args: Vec<String>,
    /// `-i script.tee`: run before the first prompt.
    pub preload: Option<String>,
    /// The root imports resolve against (`--module-root`, else the script's directory, else `.`).
    pub module_root: PathBuf,
    /// Shown in the banner.
    pub version: String,
    /// `--show-shell` (0.48.0): what SHELL commands print is also written to stderr while they run.
    pub show_shell: bool,
    /// `--show-result` (Java 0.58.0): a script the session runs (`-i`, `:run`, `:debug`) is
    /// followed by its result, as script mode prints it, in place of the echo.
    pub show_result: bool,
}

/// Java `Repl.run`: open the session (SHELL wired, debugger console attached) and run the loop.
/// `Err` is a fatal message for `propertee2: <message>` + exit 1 (an unusable module root, or
/// stdin failing).
pub fn run(opts: ReplOptions, io: ReplIo) -> Result<(), String> {
    // SHELL works in the REPL too (0.19.0): the same in-process SimpleTaskRunner as script mode,
    // passing the commands' output on to stderr under --show-shell (0.48.0).
    let runner = Arc::new(if opts.show_shell { SimpleTaskRunner::with_live(io.err.clone()) } else { SimpleTaskRunner::new() });
    let result = run_with_runner(opts, io, runner.clone());
    runner.shutdown();
    result
}

fn run_with_runner(opts: ReplOptions, io: ReplIo, runner: Arc<SimpleTaskRunner>) -> Result<(), String> {
    let source_id = match &opts.preload {
        Some(p) => java::absolute_normalized_string(p),
        None => "<memory>".to_string(),
    };
    let resolver = FileModuleResolver::new(&opts.module_root)?;
    let mut engine = wiring::engine(runner, opts.args.clone(), &source_id, Arc::new(resolver));
    // a failure is reported where script mode reports it, before an `onerror` handler runs
    let reported = io.out.clone();
    engine.set_failure_reporter(Some(Arc::new(move |e: &TeeError| {
        reported.println(&format!("Runtime error: {}", e.positioned()));
    })));
    let mut session = engine.session(&opts.props, io.out.sink(), io.err.sink());
    let book = BreakpointBook::new(session.debug_breakpoints());
    session.set_debug_handler(Some(Box::new(DebugConsole::new(book.clone(), io.clone(), &source_id))));
    let looped = repl_loop(&mut session, &book, &io, &opts.version, opts.preload.as_deref(), opts.show_result);
    looped.map_err(|e| console::io_message(&e))
}

/// The read-eval-print loop proper (Java `Repl.run`'s body after the session is open). Returns
/// at end of input or `:exit`/`:quit`; `Err` only when stdin fails. With `show_result`
/// (`--show-result`) each script the session runs is followed by its result.
pub fn repl_loop(
    session: &mut dyn ReplSession,
    book: &BreakpointBook,
    io: &ReplIo,
    version: &str,
    preload: Option<&str>,
    show_result: bool,
) -> io::Result<()> {
    if io.interactive {
        io.out.println(&format!("propertee2 {version} REPL — :help for commands, :exit or Ctrl-D to quit"));
    }
    if let Some(p) = preload {
        run_file(session, p, io, false, show_result);
    }
    let mut last_loaded: Option<String> = preload.map(str::to_string); // :run/:debug/:list default target

    let mut buffer = String::new();
    loop {
        if io.interactive {
            io.out.print(if buffer.is_empty() { "pt> " } else { "...> " });
        }
        let Some(line) = console::read_line(&io.input)? else {
            if io.interactive {
                io.out.println("");
            }
            return Ok(()); // EOF (Ctrl-D / end of piped input)
        };

        if buffer.is_empty() {
            let trimmed = java::trim(&line);
            if trimmed.is_empty() {
                continue;
            }
            if trimmed == ":exit" || trimmed == ":quit" {
                return Ok(());
            }
            if trimmed == ":help" {
                io.out.println(HELP);
                continue;
            }
            if trimmed == ":load" || trimmed.starts_with(":load ") {
                let path = java::trim(&trimmed[5..]);
                if path.is_empty() {
                    io.err.println("propertee2: usage: :load <file>");
                } else {
                    // Load only (0.34.0): the script runs on :run / :debug. The target sticks
                    // even when the check fails, so a fix in the editor needs only :run.
                    last_loaded = Some(path.to_string());
                    if read_and_parse(path, &io.err).is_some() {
                        io.out.println(&format!("loaded {path} — :run runs it, :debug pauses at its first statement"));
                    }
                }
                continue;
            }
            if trimmed == ":run" || trimmed.starts_with(":run ") || trimmed == ":debug" || trimmed.starts_with(":debug ") {
                let pause_at_entry = trimmed.starts_with(":debug");
                let arg = java::trim(&trimmed[if pause_at_entry { 6 } else { 4 }..]);
                let path = if arg.is_empty() { last_loaded.clone() } else { Some(arg.to_string()) };
                match path {
                    None => io.err.println(&format!(
                        "propertee2: no script loaded yet — usage: {} [file]",
                        if pause_at_entry { ":debug" } else { ":run" }
                    )),
                    Some(path) => {
                        last_loaded = Some(path.clone());
                        run_file(session, &path, io, pause_at_entry, show_result);
                    }
                }
                continue;
            }
            if trimmed == ":list" || trimmed.starts_with(":list ") {
                let arg = java::trim(&trimmed[5..]); // peek only — does not change the :run target
                let path = if arg.is_empty() { last_loaded.clone() } else { Some(arg.to_string()) };
                match path {
                    None => io.err.println("propertee2: no script loaded yet — usage: :list [file]"),
                    Some(path) => list_script(&path, book, &io.out, &io.err),
                }
                continue;
            }
            if breakpoint_command(trimmed, book, &io.out, &io.err) {
                continue;
            }
        }

        buffer.push_str(&line);
        buffer.push('\n');
        let program = match session.parse(&buffer) {
            Ok(program) => program,
            Err(e) => {
                if e.at_eof && !java::trim(&line).is_empty() {
                    continue; // incomplete construct: keep reading
                }
                io.err.println(&format!("propertee2: {}", e.message));
                buffer.clear();
                continue;
            }
        };
        let snippet = std::mem::take(&mut buffer);
        let result = session.eval_parsed(&snippet, program, false);
        report(result, None, &io.out, &io.err);
    }
}

/// `:list [file]` — the script with 1-based line numbers (the numbering `:b` and the debugger
/// use); `*` marks a line with a breakpoint. Only reads the file.
pub fn list_script(path: &str, book: &BreakpointBook, out: &Output, err: &Output) {
    let source = match read_string(path) {
        Ok(s) => s,
        Err(e) => {
            err.println(&format!("propertee2: cannot read {path}: {e}"));
            return;
        }
    };
    let lines = source_lines(&source);
    print_lines(&lines, 1, lines.len(), Some(book), 0, out);
}

/// Java `Repl.lines`: a source's lines, split at `\n` — a trailing newline does not render as a
/// spurious final empty line.
pub fn source_lines(source: &str) -> Vec<&str> {
    let body = source.strip_suffix('\n').unwrap_or(source);
    if body.is_empty() {
        Vec::new()
    } else {
        body.split('\n').collect()
    }
}

/// Java `Repl.printLines`: lines `first..=last` (1-based) with their numbers — as wide as the
/// largest number of the source, at least 2 — and a `*` on a line with a breakpoint of `book`.
/// With a paused line (`paused > 0`) there is one more column, holding `>` on it.
pub fn print_lines(lines: &[&str], first: usize, last: usize, book: Option<&BreakpointBook>, paused: usize, out: &Output) {
    let width = lines.len().to_string().len().max(2);
    for line_no in first..=last {
        let Some(line) = lines.get(line_no.wrapping_sub(1)) else { continue };
        let mut mark = String::from(if book.is_some_and(|b| i32::try_from(line_no).is_ok_and(|l| b.contains(l))) { "*" } else { " " });
        if paused > 0 {
            mark.push(if line_no == paused { '>' } else { ' ' });
        }
        out.println(&format!("{line_no:>width$}{mark} {line}"));
    }
}

/// `-i` preload / `:run` / `:debug`: run a whole file in the session, debugger active; with
/// `pause_at_entry` (`:debug`) the run stops before its first statement, and with `show_result`
/// (`--show-result`) its result takes the echo's place.
fn run_file(session: &mut dyn ReplSession, path: &str, io: &ReplIo, pause_at_entry: bool, show_result: bool) {
    if let Some(source) = read_and_parse(path, &io.err) {
        eval_and_report(session, &source, &io.out, &io.err, pause_at_entry, show_result);
    }
}

/// Read a script and check its syntax — all `:load` does, and the first step of every run.
/// Reports a failure on `err` and returns `None`.
pub fn read_and_parse(path: &str, err: &Output) -> Option<String> {
    let source = match read_string(path) {
        Ok(s) => s,
        Err(e) => {
            err.println(&format!("propertee2: cannot read {path}: {e}"));
            return None;
        }
    };
    if let Err(e) = parser::parse(&source, "<memory>") {
        err.println(&format!("propertee2: {path}: {}", e.message));
        return None;
    }
    Some(source)
}

/// The shared eval tail: echo, script-error and debugger-abort reporting. With `show_result` — a
/// script run under `--show-result` (Java 0.58.0) — the run's result takes the echo's place: the
/// line script mode prints, `{}` included, and after a failure the value an `onerror` handler
/// returned, when one ran.
pub fn eval_and_report(
    session: &mut dyn ReplSession,
    snippet: &str,
    out: &Output,
    err: &Output,
    pause_at_entry: bool,
    show_result: bool,
) {
    let result = session.eval_with(snippet, pause_at_entry);
    let shown = match (show_result, &result) {
        (true, Ok(_)) => Some(session.result()),
        (true, Err(EngineError::Handled { handler, .. })) => Some(Ok(handler.value())),
        _ => None,
    };
    report(result, shown, out, err);
}

/// Report one evaluation's outcome (see [`eval_and_report`]); `shown` is the result to print in
/// place of the echo (`--show-result`).
fn report(result: Result<Option<Value>, EngineError>, shown: Option<Result<Value, TeeError>>, out: &Output, err: &Output) {
    if let Some(shown) = shown {
        // the line script mode prints; a result that cannot be read is reported as the run's
        // runtime error (Java's `catch (TeeError e)`), and a handler's value JSON cannot hold is
        // refused as a run's result is (R-CLI-9; the jar dies of the uncaught exception)
        script::print_result(shown, out, err, out);
        return;
    }
    match result {
        Ok(Some(echo)) => print_echo(&echo, out),
        Ok(None) => {}
        // same contract as script mode: a script runtime error is normal output — reported
        // already when the snippet's `onerror` handler ran (spec v0.37.0)
        Err(EngineError::Runtime(e)) => out.println(&format!("Runtime error: {}", e.positioned())),
        Err(EngineError::Handled { .. }) => {}
        Err(EngineError::DebugQuit) => out.println("debug: run aborted; session state kept"),
        // Unreachable: the input was parsed before (Java would die with the exception).
        Err(EngineError::Syntax(e)) => err.println(&format!("propertee2: {}", e.message)),
        Err(e @ EngineError::Aborted) => err.println(&format!("propertee2: {e}")),
    }
}

/// Java `Main.show` (0.58.0): how the REPL, its debugger and the DAP server show a value a person
/// asked for — an echoed expression, a variable, a function's return value: as JSON, the way a
/// script writes the value (`{"test":"hello"}`, `"hello"`, `[1,2]`), so it can be read back and
/// pasted. A value JSON has no form for (Infinity, -Infinity or NaN in it) is in the display form.
/// Until Java 0.58.0 every value was in the form `PRINT` gives it, which leaves a string bare and
/// puts single quotes around one inside an array or an object. `Err`: the value cannot be read (a
/// `FILE_LINES` array whose file is gone) or contains itself.
pub fn show(v: &Value) -> Result<String, TeeError> {
    match format::try_json(v)? {
        Ok(json) => Ok(json),
        Err(_not_json) => format::display(v),
    }
}

/// Echo a value as JSON ([`show`]), except the empty object (the language's "absence").
pub fn print_echo(echo: &Value, out: &Output) {
    if is_empty_object(echo) {
        return;
    }
    match show(echo) {
        Ok(text) => out.println(&text),
        Err(e) => out.println(&format!("Runtime error: {}", e.positioned())),
    }
}

/// `{}` is "no value" and is not echoed; `null` is the same value written out, and is (Java
/// `Repl.isEmptyObject`, spec v0.41.0).
fn is_empty_object(v: &Value) -> bool {
    matches!(v, Value::Object(o) if o.is_empty())
}
