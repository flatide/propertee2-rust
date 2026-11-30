//! The debugger (Java `Interpreter.debugStep`, `execDebug`, `recordStepReturn`, `PausedFrame`;
//! host API 0.22.0–0.31.0).
//!
//! `debug` statements, line breakpoints (entry source and per imported source id), stepping
//! (into/over/out, scoped to the logical thread that armed it), crossed-return display and the
//! entry pause. The handler runs ON the paused fiber, holding the baton: a synchronous reply
//! resumes at once; an asynchronous one (`BreakReply::Later`) keeps the baton through
//! `CoopHandle::hold` until the host answers — the all-stop freeze either way. Monitor
//! iterations are never debugged, and nothing re-enters the debugger while a break is active
//! (code run through [`DebugFrame::eval`]).

use super::context::{ExecContext, Mode};
use super::modules::lock;
use super::{
    BoxFut, BreakReason, BreakReply, Breakpoints, DebugCallSite, DebugCommand, DebugFrame, DebugHandler, DebugReturn,
    EvalError, Flow, Interp, R,
};
use crate::ast::{Span, Stmt, StmtKind};
use crate::error::TeeError;
use crate::value::{Obj, Value};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Java `Interpreter.StepMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StepMode {
    None,
    In,
    Over,
    Out,
}

/// The debugger's mutable state (Java `Interpreter`'s debugger fields).
struct DebugState {
    /// One-baton-confined: suppresses re-entry while any fiber is paused.
    in_session: bool,
    step_mode: StepMode,
    /// `frames.len()` when the step was armed.
    step_depth: usize,
    /// The logical thread that armed the step.
    step_thread: i32,
    /// Returns the armed step crossed (0.29.0), delivered at the STEP stop.
    step_returns: Vec<DebugReturn>,
    break_lines: Breakpoints,
    module_break_lines: HashMap<String, Breakpoints>,
    /// One-shot: stop before the first root statement (0.31.0).
    entry_pause_pending: bool,
}

/// The attached handler, shared by the slot and a break in progress.
type SharedHandler = Arc<Mutex<Box<dyn DebugHandler>>>;

/// The debugger hub of one interpreter: the handler slot, the state, and a lock-free "attached"
/// flag for the per-statement fast path. The slot is locked only to swap or clone the handler; a
/// break locks the handler itself while it runs (code evaluated from a break never needs it), so
/// the handler — or any host thread — can detach or replace it during `on_break` (Java's
/// `setDebugHandler` just stores a field): the break in progress finishes with the old handler.
pub(crate) struct DebugHub {
    attached: AtomicBool,
    handler: Mutex<Option<SharedHandler>>,
    state: Mutex<DebugState>,
}

impl DebugHub {
    pub(crate) fn new() -> DebugHub {
        DebugHub {
            attached: AtomicBool::new(false),
            handler: Mutex::new(None),
            state: Mutex::new(DebugState {
                in_session: false,
                step_mode: StepMode::None,
                step_depth: 0,
                step_thread: 0,
                step_returns: Vec::new(),
                break_lines: Arc::new(Mutex::new(BTreeSet::new())),
                module_break_lines: HashMap::new(),
                entry_pause_pending: false,
            }),
        }
    }

    /// Java `debugHandler != null`.
    pub(crate) fn attached(&self) -> bool {
        self.attached.load(Ordering::SeqCst)
    }

    /// Java `setDebugHandler`.
    pub(crate) fn set_handler(&self, handler: Option<Box<dyn DebugHandler>>) {
        let attached = handler.is_some();
        let old = std::mem::replace(&mut *lock(&self.handler), handler.map(|h| Arc::new(Mutex::new(h))));
        self.attached.store(attached, Ordering::SeqCst);
        drop(old); // outside the slot lock; a break in progress keeps its own reference
    }

    /// Java `debugBreakpoints()`.
    pub(crate) fn breakpoints(&self) -> Breakpoints {
        Arc::clone(&lock(&self.state).break_lines)
    }

    /// Java `debugBreakpoints(sourceId)` (created on first use).
    pub(crate) fn breakpoints_for(&self, source_id: &str) -> Breakpoints {
        let mut st = lock(&self.state);
        Arc::clone(st.module_break_lines.entry(source_id.to_string()).or_insert_with(|| Arc::new(Mutex::new(BTreeSet::new()))))
    }

    /// Java `resetStepState` (+ the entry pause of `runSnippet`): a step armed at the end of one
    /// run must not leak into the next.
    pub(crate) fn reset_for_run(&self, pause_at_entry: bool) {
        let attached = self.attached();
        let mut st = lock(&self.state);
        st.step_mode = StepMode::None;
        st.step_thread = 0;
        st.step_returns.clear();
        st.entry_pause_pending = pause_at_entry && attached;
    }

    /// The end of a snippet: an empty/definition-only snippet must not leak the entry pause.
    pub(crate) fn clear_entry_pause(&self) {
        lock(&self.state).entry_pause_pending = false;
    }
}

/// Ends the debug session (`in_session = false`) however the break ends — Java's `finally`.
struct SessionGuard<'a>(&'a DebugHub);

impl Drop for SessionGuard<'_> {
    fn drop(&mut self) {
        lock(&self.0.state).in_session = false;
    }
}

impl Interp {
    /// Java `debugStep`: the pre-statement hook behind stepping, line breakpoints and the entry
    /// pause. `debug` statements are excluded ([`Interp::exec_debug`] owns that break); any
    /// break disarms the pending step.
    pub(crate) fn debug_step<'a>(&'a self, cx: &'a mut ExecContext, s: &'a Stmt) -> BoxFut<'a, ()> {
        Box::pin(async move {
            let (reason, crossed) = {
                let mut st = lock(&self.debug.state);
                if st.in_session || cx.mode == Mode::Monitor || matches!(s.kind, StmtKind::Debug) {
                    return Ok(());
                }
                let source_id = s.span.source_id();
                let line = s.span.line;
                let bp = (source_id == &*cx.entry_source_id && lock(&st.break_lines).contains(&line))
                    || st.module_break_lines.get(source_id).is_some_and(|b| lock(b).contains(&line));
                let step = cx.thread_id == st.step_thread
                    && match st.step_mode {
                        StepMode::None => false,
                        StepMode::In => true,
                        StepMode::Over => cx.frames.len() <= st.step_depth,
                        StepMode::Out => cx.frames.len() < st.step_depth,
                    };
                let entry = st.entry_pause_pending && cx.thread_id == 0; // the first root statement
                if entry {
                    st.entry_pause_pending = false;
                }
                if !bp && !step && !entry {
                    return Ok(());
                }
                st.step_mode = StepMode::None;
                // crossed returns belong to a STEP stop only; a breakpoint (all-stop rule) drops them
                let crossed = if bp { Vec::new() } else { std::mem::take(&mut st.step_returns) };
                st.step_returns.clear();
                st.in_session = true;
                (if bp { BreakReason::Breakpoint } else { BreakReason::Step }, crossed)
            };
            self.pause(cx, &s.span, reason, crossed).await
        })
    }

    /// Java `execDebug`: the `debug` statement — a no-op without a handler, inside a monitor
    /// iteration, or while a break is active.
    pub(crate) fn exec_debug<'a>(&'a self, cx: &'a mut ExecContext, s: &'a Stmt) -> BoxFut<'a, ()> {
        Box::pin(async move {
            self.require_keyword(cx, "debug", &s.span)?; // hideable, like the other keywords
            if !self.debug.attached() || cx.mode == Mode::Monitor {
                return Ok(());
            }
            {
                let mut st = lock(&self.debug.state);
                if st.in_session {
                    return Ok(());
                }
                st.step_mode = StepMode::None; // stepping onto a debug statement = one break
                st.entry_pause_pending = false; // a leading debug statement IS the entry pause
                st.step_returns.clear();
                st.in_session = true;
            }
            self.pause(cx, &s.span, BreakReason::DebugStatement, Vec::new()).await
        })
    }

    /// Hand the paused frame to the handler, wait for its command (keeping the baton), apply it.
    async fn pause(&self, cx: &mut ExecContext, at: &Span, reason: BreakReason, returns: Vec<DebugReturn>) -> R<()> {
        let guard = SessionGuard(&self.debug);
        let (reply, pending) = {
            let handler = lock(&self.debug.handler).clone(); // the slot is free again at once
            match handler {
                // detached meanwhile: resume
                None => (BreakReply::Resume(DebugCommand::Continue), None),
                Some(h) => {
                    let mut frame = PausedFrame { interp: self, cx: &mut *cx, at, reason, returns, pending: None };
                    let reply = lock(&h).on_break(&mut frame);
                    (reply, frame.pending.take())
                }
            }
        };
        let command = match reply {
            BreakReply::Resume(c) => c,
            BreakReply::Later(fut) => cx.coop.hold(fut).await,
        };
        drop(guard);
        if let Some(signal) = pending {
            // the run was aborted, or this thread stopped, while code evaluated from the break ran;
            // a stop of the thread is the weakest: the run's abort and the user's quit win over it
            // (Java raises an abort before a thread's stop, and its stop has left the break already)
            if let Flow::ThreadStop(_) = signal {
                if cx.coop.is_aborted() {
                    return Err(Flow::Abort);
                }
                if matches!(command, DebugCommand::Quit) {
                    return Err(Flow::DebugQuit);
                }
            }
            return Err(signal);
        }
        match command {
            DebugCommand::Continue => Ok(()),
            DebugCommand::StepInto => self.arm_step(cx, StepMode::In),
            DebugCommand::StepOver => self.arm_step(cx, StepMode::Over),
            DebugCommand::StepOut => self.arm_step(cx, StepMode::Out),
            DebugCommand::Quit => Err(Flow::DebugQuit),
        }
    }

    /// Java `PausedFrame.armStep`.
    fn arm_step(&self, cx: &ExecContext, mode: StepMode) -> R<()> {
        let mut st = lock(&self.debug.state);
        st.step_mode = mode;
        st.step_depth = cx.frames.len();
        st.step_thread = cx.thread_id;
        st.step_returns.clear();
        Ok(())
    }

    /// Java `recordStepReturn` (0.29.0): while a step is armed, a normal return on the arming
    /// thread landing in the armed frame or shallower (the stepped statement's own calls, or the
    /// function being left) — never nested calls, never code run from a break.
    pub(crate) fn record_step_return(&self, cx: &ExecContext, function: &str, value: &Value) {
        if !self.debug.attached() || cx.mode == Mode::Monitor {
            return;
        }
        let mut st = lock(&self.debug.state);
        if st.step_mode == StepMode::None || st.in_session {
            return;
        }
        if cx.thread_id != st.step_thread || cx.frames.len() > st.step_depth {
            return;
        }
        // Java keeps a copy made at the return (one that contains itself is kept as it is)
        let value = value.deep_copy().unwrap_or_else(|_| value.clone());
        st.step_returns.push(DebugReturn { function: function.to_string(), value });
    }

    /// Java `PausedFrame.eval`'s body: run `stmts` in the paused scope. Deliberately not
    /// `exec_snippet`: a `return` here echoes without touching the paused run's top-level
    /// result; `break`/`continue` must not leak into the paused script's loops.
    fn eval_in_frame<'a>(&'a self, cx: &'a mut ExecContext, stmts: &'a [Stmt]) -> BoxFut<'a, Option<Value>> {
        Box::pin(async move {
            let mut last = None;
            for (i, s) in stmts.iter().enumerate() {
                let r = match &s.kind {
                    // the last expression's `otherwise` included (Java `evalExprStmt`)
                    StmtKind::Expr { expr, otherwise } if i + 1 == stmts.len() => {
                        self.expr_stmt_value(cx, expr, otherwise.as_ref()).await.map(|v| last = v)
                    }
                    // Java `exec`: an error without a position gets the statement's
                    _ => self.exec_stmt(cx, s).await.map_err(|e| cx.at(e, &s.span)),
                };
                match r {
                    Ok(()) => {}
                    Err(Flow::Return(v)) => return Ok(Some(v)), // echo, never unwind the paused script
                    Err(Flow::Break | Flow::Continue) => return Ok(last),
                    Err(e) => return Err(e),
                }
            }
            Ok(last)
        })
    }

}

/// Java `PausedFrame`: the paused scope handed to the handler (valid only during `on_break`).
struct PausedFrame<'a> {
    interp: &'a Interp,
    cx: &'a mut ExecContext,
    at: &'a Span,
    reason: BreakReason,
    returns: Vec<DebugReturn>,
    /// An abort/quit that hit while evaluated code ran: unwinds the run after the handler.
    pending: Option<Flow>,
}

impl DebugFrame for PausedFrame<'_> {
    fn reason(&self) -> BreakReason {
        self.reason
    }

    fn returns(&self) -> &[DebugReturn] {
        &self.returns
    }

    fn thread_id(&self) -> i32 {
        self.cx.thread_id
    }

    fn thread_name(&self) -> &str {
        &self.cx.thread_name
    }

    fn source_id(&self) -> &str {
        self.at.source_id()
    }

    fn line(&self) -> u32 {
        self.at.line
    }

    fn column(&self) -> u32 {
        self.at.col
    }

    /// The first source line of the statement, with ` …` appended when it spans further.
    fn statement_text(&self) -> String {
        let text = self.at.text();
        match text.find('\n') {
            Some(nl) => format!("{} …", text[..nl].trim_end_matches(java_is_whitespace)),
            None => text.to_string(),
        }
    }

    /// The source the paused statement's tree was parsed from (Java: the whole text of its
    /// token's `CharStream`).
    fn source_text(&self) -> String {
        self.at.file.text.clone()
    }

    fn call_stack(&self) -> Vec<DebugCallSite> {
        self.cx.call_stack.clone()
    }

    /// Parse and run `source` in the paused scope, inline: the world stays frozen (`SLEEP`
    /// sleeps this thread, blocking builtins run in place, a `multi` that would start a thread or
    /// a monitor is rejected after its setup phase — Java instead lets the world advance while
    /// evaluated code suspends: documented deviation).
    fn eval(&mut self, source: &str) -> Result<Option<Value>, EvalError> {
        if let Some(signal) = &self.pending {
            return Err(EvalError::Runtime(TeeError::new(aborted_text(signal))));
        }
        let program = crate::parser::parse(source, "<memory>").map_err(EvalError::Syntax)?;
        let inline = self.cx.coop.inline();
        let saved = std::mem::replace(&mut self.cx.coop, inline);
        let r = crate::coop::run_inline(self.interp.eval_in_frame(self.cx, &program.stmts));
        self.cx.coop = saved;
        match r {
            Ok(v) => Ok(v),
            Err(Flow::Error(e)) => Err(EvalError::Runtime(*e)),
            Err(Flow::Return(v)) => Ok(Some(v)),
            Err(Flow::Break | Flow::Continue) => Ok(None),
            // a stop of the run or of this thread is not the evaluated code's: it is raised again
            // when the pause ends
            Err(signal @ (Flow::Abort | Flow::DebugQuit | Flow::ThreadStop(_))) => {
                let text = aborted_text(&signal);
                self.pending = Some(signal);
                Err(EvalError::Runtime(TeeError::new(text)))
            }
        }
    }

    fn locals(&self) -> Obj {
        self.cx.frames.last().cloned().unwrap_or_default()
    }

    fn unwinding(&self) -> bool {
        self.pending.is_some()
    }

    fn globals(&self) -> Obj {
        self.cx.globals_view().clone()
    }
}

fn aborted_text(signal: &Flow) -> &'static str {
    match signal {
        Flow::DebugQuit => "Run aborted from the debugger",
        Flow::ThreadStop(kind) => kind.message(),
        _ => "Run aborted",
    }
}

/// Java `Character.isWhitespace` (`String.stripTrailing`, `String.isBlank`).
pub(crate) fn java_is_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | '\u{001C}'..='\u{001F}' | ' ' | '\u{1680}'
            | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{205F}' | '\u{3000}'
    )
}
