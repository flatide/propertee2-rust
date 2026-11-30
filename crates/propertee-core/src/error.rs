//! Errors and non-local control flow (Java `value/TeeError`, `Parsing.SyntaxException`,
//! `interp/Signals`, `coop/AbortError`, `interp/DebugQuit`).

use crate::value::Value;
use std::fmt;

/// A ProperTee runtime error (Java `value/TeeError`).
///
/// Carries an optional position — the line, and the column as ANTLR counts it, from 0 — so the
/// top level can render the report (see [`TeeError::positioned`]), where both count from 1 (spec
/// v0.37.0; until then the column was printed from 0). Every runtime error of a script has a
/// position — a built-in's is its call's; one raised outside a script (a host property holding
/// NaN) has none. The MESSAGE must match Java byte for byte: the `.expected` fixtures assert on it.
#[derive(Clone, Debug, PartialEq)]
pub struct TeeError {
    /// The message, without position (Java `getMessage()`).
    pub message: String,
    /// `None` for the entry source (rendered without an id); `Some(id)` for imported sources.
    /// `Some("<memory>")` renders like `None`.
    pub source_id: Option<String>,
    /// `-1` when positionless (an error a builtin body raises, before its call's position is
    /// attached).
    pub line: i32,
    /// The column as ANTLR counts it, from 0 (Java `col()`); `-1` when positionless.
    /// [`TeeError::column`] is the one to show.
    pub col: i32,
}

impl TeeError {
    /// A positionless error (`Runtime Error: <msg>`), as thrown by builtin functions.
    pub fn new(message: impl Into<String>) -> TeeError {
        TeeError { message: message.into(), source_id: None, line: -1, col: -1 }
    }

    /// An entry-source error at `line:col`.
    pub fn at(message: impl Into<String>, line: i32, col: i32) -> TeeError {
        TeeError { message: message.into(), source_id: None, line, col }
    }

    /// An error at `line:col` of `source_id` (`None` = the entry source).
    pub fn at_source(message: impl Into<String>, source_id: Option<String>, line: i32, col: i32) -> TeeError {
        TeeError { message: message.into(), source_id, line, col }
    }

    /// Whether the error has a position yet.
    pub fn has_position(&self) -> bool {
        self.line >= 0
    }

    /// The column counted from 1, as the error report and the error an `onerror` block names give it (Java
    /// `column()`, spec v0.37.0); `-1` when positionless.
    pub fn column(&self) -> i32 {
        if self.col < 0 {
            self.col
        } else {
            self.col.saturating_add(1)
        }
    }

    /// Java `TeeError.at(line, col)`: attach a position only when positionless.
    pub fn with_position(self, line: i32, col: i32) -> TeeError {
        if self.has_position() { self } else { TeeError { line, col, ..self } }
    }

    /// Java `TeeError.at(sourceId, line, col)`: attach source + position only when positionless.
    pub fn with_source_position(self, source_id: Option<String>, line: i32, col: i32) -> TeeError {
        if self.has_position() { self } else { TeeError { message: self.message, source_id, line, col } }
    }

    /// The report form, without the outer `Runtime error: ` prefix (the column from 1):
    /// - `Runtime Error: <msg>` when positionless,
    /// - `Runtime Error at <sourceId> line L:C: <msg>` for a named (imported) source,
    /// - `Runtime Error at line L:C: <msg>` otherwise.
    pub fn positioned(&self) -> String {
        if !self.has_position() {
            return format!("Runtime Error: {}", self.message);
        }
        match &self.source_id {
            Some(id) if id != "<memory>" => {
                format!("Runtime Error at {} line {}:{}: {}", id, self.line, self.column(), self.message)
            }
            _ => format!("Runtime Error at line {}:{}: {}", self.line, self.column(), self.message),
        }
    }
}

/// How a script's `onerror` handler ended (Java `value/HandlerOutcome`, spec v0.37.0), handed
/// to the host with the failure ([`EngineError::Handled`]). The run fails in every case.
#[derive(Clone, Debug)]
pub enum HandlerOutcome {
    /// The handler reached its end or a `return`: the value it returned (materialized), `{}`
    /// without a `return`.
    Returned(Value),
    /// An error stopped the handler (it was reported as `[HANDLER ERROR] …` on the error sink).
    Failed(TeeError),
    /// The host stopped the run while the handler ran.
    Stopped,
}

impl HandlerOutcome {
    /// The value the handler returned (Java `value()`): `{}` when it failed or was stopped.
    pub fn value(&self) -> Value {
        match self {
            HandlerOutcome::Returned(v) => v.clone(),
            HandlerOutcome::Failed(_) | HandlerOutcome::Stopped => Value::empty_object(),
        }
    }
}

impl fmt::Display for TeeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TeeError {}

/// A lexer/parser syntax error (Java `Parsing.SyntaxException`).
#[derive(Clone, Debug, PartialEq)]
pub struct SyntaxError {
    /// `syntax error at L:C - <detail>` (the detail mimics ANTLR's wording; only the prefix and
    /// position are relied upon by tests).
    pub message: String,
    /// True when the offending token was end-of-input: the source stopped mid-construct (unclosed
    /// block, dangling operator, open paren). The REPL keeps reading lines in that case.
    pub at_eof: bool,
    /// ANTLR's source name: the id given to the parser as is, `<unknown>` when it was empty
    /// (Java `SyntaxException.sourceId()`).
    pub source_id: String,
    /// 1-based line of the offending token.
    pub line: i32,
    /// 0-based column of the offending token (the message counts it from 1).
    pub col: i32,
}

impl fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SyntaxError {}

/// Everything that unwinds the tree walk. `?` propagates it the way Java propagates exceptions.
///
/// Script-level handlers (the `[THREAD ERROR]` wrap, monitor tick catches, external-function
/// Result wrapping) only ever catch [`Signal::Error`] — `Abort`, `DebugQuit` and `ThreadStop`
/// pass through untouched, exactly like Java's `AbortError`/`DebugQuit`/`ThreadStop` (all
/// `java.lang.Error`s).
#[derive(Clone, Debug)]
pub enum Signal {
    /// A runtime error.
    Error(TeeError),
    /// `return` with its value, unwinding to the function's caller.
    Return(Value),
    /// `break`, unwinding to the innermost loop.
    Break,
    /// `continue`, unwinding to the innermost loop's next iteration.
    Continue,
    /// The host (or a worker's debugger quit) aborted the run (Java `AbortError`).
    Abort,
    /// `DebugCommand::Quit` from a debugger break (Java `DebugQuit`).
    DebugQuit,
    /// Another thread ended this one with `STOP_THREAD` or `KILL_THREAD` (spec v0.39.0, Java
    /// `ThreadStop`), raised on it at its next stop point. Only a `multi` worker is ever stopped,
    /// and its worker ends with it: its entry reads `"stopped"`.
    ThreadStop(StopKind),
}

/// How another thread ended this one (spec v0.39.0): the order is the strength, so a `Kill`
/// asked for after a `Stop` is raised again and ends the thread's `onstop` block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StopKind {
    /// `STOP_THREAD`: the thread ends after its function's `onstop` block.
    Stop,
    /// `KILL_THREAD`: the thread ends without the block, and a block that runs ends.
    Kill,
}

impl StopKind {
    /// Java `ThreadStop`'s message: `Thread stopped` or `Thread killed`.
    pub fn message(self) -> &'static str {
        match self {
            StopKind::Stop => "Thread stopped",
            StopKind::Kill => "Thread killed",
        }
    }
}

impl From<TeeError> for Signal {
    fn from(e: TeeError) -> Signal {
        Signal::Error(e)
    }
}

/// What a host sees when a run does not complete normally.
#[derive(Clone, Debug)]
pub enum EngineError {
    /// The entry source (or a REPL snippet / debugger eval text) did not parse.
    Syntax(SyntaxError),
    /// A runtime error, a load-time rejection, or an import/module failure.
    Runtime(TeeError),
    /// A runtime error after which the script's `onerror` handler ran (spec v0.37.0; Java: a
    /// `TeeError` whose `handler()` is set). The error was reported before the handler started —
    /// to the failure reporter ([`crate::Engine::set_failure_reporter`]), else as
    /// `Runtime error: <report>` on the error sink — so a host that prints a run's error itself
    /// skips this one.
    Handled {
        /// The error that failed the run.
        error: TeeError,
        /// How the handler ended.
        handler: HandlerOutcome,
    },
    /// The run was aborted through an [`crate::coop::AbortHandle`] (Java `AbortError`).
    Aborted,
    /// A debugger break returned `DebugCommand::Quit` (Java `DebugQuit`).
    DebugQuit,
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::Syntax(e) => f.write_str(&e.message),
            EngineError::Runtime(e) | EngineError::Handled { error: e, .. } => f.write_str(&e.positioned()),
            EngineError::Aborted => f.write_str("Run aborted"),
            EngineError::DebugQuit => f.write_str("Run aborted from the debugger"),
        }
    }
}

impl std::error::Error for EngineError {}

impl From<SyntaxError> for EngineError {
    fn from(e: SyntaxError) -> EngineError {
        EngineError::Syntax(e)
    }
}

impl From<TeeError> for EngineError {
    fn from(e: TeeError) -> EngineError {
        EngineError::Runtime(e)
    }
}
