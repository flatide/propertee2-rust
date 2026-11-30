//! Debugger host API (Java `DebugHandler`, `DebugFrame`, `DebugCallSite`, `DebugReturn`,
//! `DebugQuit`; host API 0.22.0–0.31.0).
//!
//! The handler runs ON the paused fiber, holding the baton — nothing else runs while it is
//! inside `on_break` (the intended all-stop freeze). A synchronous handler (CLI console, DAP)
//! inspects the frame, may `eval` in it, and returns `BreakReply::Resume(cmd)`; an asynchronous
//! host (wasm playground) snapshots what it needs and returns `BreakReply::Later(future)` — the
//! fiber then keeps the baton until the future yields the command.

use crate::coop::HostFuture;
use crate::error::{SyntaxError, TeeError};
use crate::value::{Obj, Value};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

/// Why the run paused (Java `DebugFrame.Reason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakReason {
    /// A `debug` statement.
    DebugStatement,
    /// The end of a step ([`DebugCommand::StepInto`], `StepOver`, `StepOut`), or the pause before
    /// a snippet's first statement (`pause_at_entry`).
    Step,
    /// A line breakpoint ([`Breakpoints`]).
    Breakpoint,
}

/// A user-function return crossed by the step that produced a `Step` stop (0.29.0).
#[derive(Clone, Debug)]
pub struct DebugReturn {
    /// The function that returned.
    pub function: String,
    /// What it returned: a copy made at the return, safe to keep after the run moves on.
    pub value: Value,
}

/// One entry of the paused call stack, outermost first (Java `DebugCallSite`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugCallSite {
    /// The user function called.
    pub function: String,
    /// The source of the call site.
    pub source_id: String,
    /// 1-based line of the call site.
    pub line: u32,
    /// 0-based column of the call site.
    pub column: u32,
}

/// How to resume (Java: `stepInto()`/`stepOver()`/`stepOut()` then return; `quit()` throws).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugCommand {
    /// Run on until the next `debug` statement or breakpoint.
    Continue,
    /// Pause before the next statement, including inside called functions (pdb `step`).
    StepInto,
    /// Pause before the next statement at this call depth or shallower (pdb `next`).
    StepOver,
    /// Pause after the current function returns (pdb `return`).
    StepOut,
    /// Abort the whole run ([`crate::EngineError::DebugQuit`]); the session stays usable.
    Quit,
}

/// Why [`DebugFrame::eval`] failed. Either way the paused script is intact.
#[derive(Clone, Debug)]
pub enum EvalError {
    /// The source did not parse.
    Syntax(SyntaxError),
    /// It failed while running (statements that ran keep their effects).
    Runtime(TeeError),
}

/// The paused scope, valid only during [`DebugHandler::on_break`] (Java `DebugFrame`).
pub trait DebugFrame {
    /// What triggered this break.
    fn reason(&self) -> BreakReason;
    /// Returns crossed by the step (only for `Step` stops): copies made at each return (Java).
    fn returns(&self) -> &[DebugReturn];
    /// 0 for the main thread, a positive id for a `multi` worker.
    fn thread_id(&self) -> i32;
    /// `main` or the worker's function name.
    fn thread_name(&self) -> &str;
    /// The id of the source holding the paused statement (the entry's, or an imported module's).
    fn source_id(&self) -> &str;
    /// 1-based line of the paused statement.
    fn line(&self) -> u32;
    /// 0-based column of the paused statement.
    fn column(&self) -> u32;
    /// The paused statement's first source line, with ` …` appended when it spans more lines.
    fn statement_text(&self) -> String;
    /// The whole text of the source the paused statement is in — the entry script, an imported
    /// module, or the snippet a function was defined in — as it was when it was parsed, so its
    /// lines are the ones [`DebugFrame::line`] counts; a file edited since then does not show
    /// here (Java `DebugFrame.sourceText`, 0.49.0: what the REPL's `:list` at `debug>` prints).
    fn source_text(&self) -> String;
    /// User-function call stack, outermost first; empty at top level.
    fn call_stack(&self) -> Vec<DebugCallSite>;
    /// Parse and execute `source` in the paused scope; the echo value (trailing bare expression or
    /// `return`'s), `None` when nothing to echo. `break`/`continue` are swallowed, `debug` is a
    /// no-op, `return` does not unwind the paused script.
    fn eval(&mut self, source: &str) -> Result<Option<Value>, EvalError>;
    /// The innermost local frame (empty at top level — the locals are the globals there): a
    /// shallow copy whose values are the paused scope's live containers, so a write into one
    /// changes the paused script (see [`crate::value`] on aliasing).
    fn locals(&self) -> Obj;
    /// The globals, like [`DebugFrame::locals`].
    fn globals(&self) -> Obj;
    /// Code evaluated from this break ran into a stop that is not its own to handle — the run's
    /// abort or a debugger quit, or a stop of this thread (`STOP_THREAD`/`KILL_THREAD`, spec
    /// v0.39.0). Every later [`DebugFrame::eval`] of this break fails, and the stop goes on when
    /// the handler returns (an abort, or a quit the handler answers, wins over the thread's
    /// stop). Java's stop leaves the handler at once, as an exception: a handler that returns as
    /// soon as this is true behaves the same, as the CLI's console does.
    fn unwinding(&self) -> bool {
        false
    }
}

/// What a handler answers.
pub enum BreakReply {
    /// Resume at once with this command.
    Resume(DebugCommand),
    /// Resume when the host decides (the fiber keeps the baton meanwhile).
    Later(HostFuture<DebugCommand>),
}

/// Host hook for debug breaks (Java `DebugHandler`). A closure taking the frame and returning
/// the [`DebugCommand`] is one:
///
/// ```
/// use propertee_core::interp::{DebugCommand, DebugFrame};
/// use propertee_core::{Engine, Obj};
/// use std::sync::{Arc, Mutex};
///
/// let seen = Arc::new(Mutex::new(Vec::new()));
/// let log = Arc::clone(&seen);
/// let mut session = Engine::new().session(&Obj::new(), Box::new(|_| {}), Box::new(|_| {}));
/// session.set_debug_handler(Some(Box::new(move |frame: &mut dyn DebugFrame| {
///     let x = frame.eval("x").ok().flatten(); // evaluated in the paused scope
///     log.lock().unwrap().push((frame.line(), x.and_then(|v| v.as_f64())));
///     DebugCommand::Continue
/// })));
/// session.eval("x = 1\ndebug\nx = 2.5\ndebug").unwrap();
/// assert_eq!(*seen.lock().unwrap(), [(2, Some(1.0)), (4, Some(2.5))]);
/// ```
pub trait DebugHandler: Send {
    /// Called at each break, on the paused fiber; the run resumes as the reply says.
    fn on_break(&mut self, frame: &mut dyn DebugFrame) -> BreakReply;
}

impl<F> DebugHandler for F
where
    F: FnMut(&mut dyn DebugFrame) -> DebugCommand + Send,
{
    fn on_break(&mut self, frame: &mut dyn DebugFrame) -> BreakReply {
        BreakReply::Resume(self(frame))
    }
}

/// A live, mutable set of 1-based breakpoint lines (a host may edit it mid-run).
pub type Breakpoints = Arc<Mutex<BTreeSet<u32>>>;
