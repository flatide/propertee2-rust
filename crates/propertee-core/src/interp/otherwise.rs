//! `otherwise` and `onerror` (Java `Interpreter.valueOrFallback`, `otherwise`, `unwrapFallback`,
//! `fallbackBlock`, `noteSet`, `needsResult`, `Target`, `SetTracker`; `failure`, `runHandler`,
//! `errorObject`; spec v0.37.0 §Handling Failures).
//!
//! `otherwise` ends a statement and looks only at the value on its left: a genuine Result with
//! `ok` gives its value, a failed or running one gives the fallback, anything else is a runtime
//! error. It is not `try`: an error raised while the left side is computed stops the run as
//! usual. `onerror` is the one place a script acts on a failure nobody planned for: the error is
//! reported first, then the handler runs as top-level code, and the run fails either way.

use super::context::{put, ExecContext, ScopeId, SetTracker};
use super::eval::ev;
use super::{BoxFut, Flow, Interp, R};
use crate::ast::{Block, Expr, ExprKind, Fallback, Handler, Ident, LValue, Otherwise, Span, Stmt, StmtKind};
use crate::error::{HandlerOutcome, TeeError};
use crate::value::format::display;
use crate::value::{Obj, ObjRef, Value};

/// What the statement an `otherwise` ends asks of its block (rule 5; Java `Target`).
#[derive(Clone, Copy)]
pub(crate) enum Target<'a> {
    /// An expression statement: the block may simply end.
    None,
    /// A `return`, or an assignment to a member or an element: the block must leave.
    Leave,
    /// An assignment to a variable: the block must leave or set it.
    Var {
        /// The variable's name.
        name: &'a str,
        /// Written as `::name`.
        global: bool,
    },
}

impl<'a> Target<'a> {
    /// Java `Target.of(lvalue)`.
    pub(crate) fn of(lv: &'a LValue) -> Target<'a> {
        match lv {
            LValue::Var(id) => Target::Var { name: &id.name, global: false },
            LValue::Global { name, .. } => Target::Var { name: &name.name, global: true },
            LValue::Prop { .. } => Target::Leave,
        }
    }
}

/// What a statement gets from its `otherwise` (Java: the value, `SET_BY_BLOCK` or `null`).
pub(crate) enum Fallen {
    /// The Result's value, or the fallback's.
    Value(Value),
    /// The block set the variable itself, so the assignment has nothing left to do.
    SetByBlock,
    /// The block of an expression statement ended: there is no value.
    Nothing,
}

impl Interp {
    /// Java `valueOrFallback`: the value on the left, then what `otherwise` makes of it. Boxed:
    /// fallbacks chain (`a otherwise b otherwise c`).
    pub(crate) fn value_or_fallback<'a>(
        &'a self,
        cx: &'a mut ExecContext,
        left: &'a Expr,
        oc: &'a Otherwise,
        target: Target<'a>,
    ) -> BoxFut<'a, Fallen> {
        Box::pin(async move {
            let value = ev!(self, cx, left);
            self.otherwise(cx, value, left, oc, target).await
        })
    }

    /// Java `otherwise`. Rule 1: the value on the left must be a genuine Result. One with `ok`
    /// gives its value; a failed or running one gives the fallback, which runs only then (rule 3).
    async fn otherwise(&self, cx: &mut ExecContext, value: Value, left: &Expr, oc: &Otherwise, target: Target<'_>) -> R<Fallen> {
        let res = match &value {
            Value::Object(o) if o.is_result() => o,
            _ => return Err(cx.err(needs_result(left, &value), &left.span)),
        };
        if matches!(res.get("ok"), Some(Value::Bool(true))) {
            return Ok(Fallen::Value(res.get("value").unwrap_or(Value::Null)));
        }
        match &oc.fallback {
            Fallback::Continue { .. } => Err(Flow::Continue),
            Fallback::Break { .. } => Err(Flow::Break),
            Fallback::Return { value, otherwise, .. } => Err(Flow::Return(match (value, otherwise) {
                (None, _) => Value::empty_object(),
                (Some(e), None) => ev!(self, cx, e),
                // a block after a `return` must leave, so there is always a value here
                (Some(e), Some(oc)) => match self.value_or_fallback(cx, e, oc, Target::Leave).await? {
                    Fallen::Value(v) => v,
                    Fallen::SetByBlock | Fallen::Nothing => Value::empty_object(),
                },
            })),
            Fallback::Value { expr, otherwise: Some(oc) } => self.value_or_fallback(cx, expr, oc, target).await,
            Fallback::Value { expr, otherwise: None } => {
                let v = ev!(self, cx, expr);
                unwrap_fallback(cx, v, expr).map(Fallen::Value)
            }
            Fallback::Block { name, body, end, .. } => self.fallback_block(cx, res, name.as_ref(), body, end, target).await,
        }
    }

    /// Java `fallbackBlock`. Rule 5: the block runs with the failure named, and must end as its
    /// statement needs — leave, or set the statement's variable; after an expression statement it
    /// may simply end.
    async fn fallback_block(
        &self,
        cx: &mut ExecContext,
        failed: &ObjRef,
        name: Option<&Ident>,
        body: &Block,
        end: &Span,
        target: Target<'_>,
    ) -> R<Fallen> {
        if let Some(name) = name {
            let value = failed.get("value").unwrap_or(Value::Null);
            let mut failure = Obj::with_capacity(2);
            failure.insert("message", Value::from(display(&value)?)); // the text UNWRAP would report
            failure.insert("value", value);
            // the loop-variable rule (Java `bindLocal`): an independent copy in the current scope
            let copy = Value::object(failure).into_copy()?;
            put(cx.current_scope_mut(), &name.name, copy);
        }
        let tracked = match target {
            Target::Var { name, global } => {
                let scope = if global { ScopeId::Globals } else { cx.current_scope_id() };
                cx.set_trackers.push(SetTracker { name: name.to_string(), scope, calls: cx.calls, set: false });
                true
            }
            Target::None | Target::Leave => false,
        };
        let ran = self.exec_block(cx, body).await;
        let set = tracked && cx.set_trackers.pop().is_some_and(|t| t.set);
        ran?;
        match target {
            Target::Var { .. } if set => Ok(Fallen::SetByBlock),
            Target::Var { name, .. } => Err(cx.err(
                format!("The 'otherwise' block must set '{name}' or leave with continue, break, return or FAIL"),
                end,
            )),
            Target::Leave => Err(cx.err("The 'otherwise' block must leave with continue, break, return or FAIL", end)),
            Target::None => Ok(Fallen::Nothing),
        }
    }

    // ---- onerror -----------------------------------------------------------------------------

    /// Java `failure`: the main thread failed at `stmts[at]`. A stop asked for before the error
    /// makes the run stopped instead, the handler not run, since a stop can itself make a call
    /// fail (it kills a SHELL command). Otherwise, when the script has a handler, the error is
    /// reported, the handler runs, and the run fails with how it ended recorded.
    pub(crate) async fn failure(&self, cx: &mut ExecContext, e: TeeError, stmts: &[Stmt], at: usize) -> Flow {
        if cx.coop.is_aborted() {
            return Flow::Abort;
        }
        let Some(Stmt { kind: StmtKind::OnError(handler), .. }) = stmts.first() else {
            return Flow::Error(Box::new(e));
        };
        match &self.cfg.failure_reporter {
            Some(report) => report(&e),
            None => self.err_line(&format!("Runtime error: {}", e.positioned())),
        }
        let outcome = self.run_handler(cx, handler, &e, stmts, at).await;
        self.set_handled(outcome);
        Flow::Error(Box::new(e))
    }

    /// Java `runHandler`: run the handler as top-level code. An error in it ends it
    /// (`[HANDLER ERROR]`); a stop asked for while it runs ends it too, as stopped even when the
    /// stop then made a call fail. Either way the run fails with the original error.
    async fn run_handler(&self, cx: &mut ExecContext, handler: &Handler, e: &TeeError, stmts: &[Stmt], at: usize) -> HandlerOutcome {
        match self.handler_body(cx, handler, e, stmts, at).await {
            Ok(value) => HandlerOutcome::Returned(value),
            Err(Flow::Error(_)) if cx.coop.is_aborted() => HandlerOutcome::Stopped,
            Err(Flow::Error(he)) => {
                self.err_line(&format!("[HANDLER ERROR] {}", he.positioned()));
                HandlerOutcome::Failed(*he)
            }
            // the main thread is never stopped by another thread: unreachable for `ThreadStop`
            Err(Flow::Abort | Flow::DebugQuit | Flow::ThreadStop(_)) => HandlerOutcome::Stopped,
            // unreachable: a break or continue outside a loop is refused at load
            Err(Flow::Return(_) | Flow::Break | Flow::Continue) => HandlerOutcome::Returned(Value::empty_object()),
        }
    }

    /// The handler's value: first the root definitions the run has not reached, in order, as
    /// import mode registers them, so the handler can call a function defined below the line
    /// that failed; then the name after `onerror`, if any, receives the error (spec v0.40.0; a
    /// global, as the handler is top-level code — Java `bindLocal`); then the body.
    async fn handler_body(&self, cx: &mut ExecContext, handler: &Handler, e: &TeeError, stmts: &[Stmt], at: usize) -> R<Value> {
        for s in stmts.iter().skip(at + 1) {
            if let StmtKind::FunctionDef(f) = &s.kind {
                self.define_function_stmt(cx, f)?;
            }
        }
        if let Some(name) = &handler.name {
            let error = error_object(e, &cx.entry_source_id);
            put(cx.current_scope_mut(), &name.name, error);
        }
        for s in &handler.body {
            match self.root_stmt(cx, s).await {
                Ok(()) => {}
                // the host's value: a FILE_LINES array is read in full, and a read that fails is
                // an error in the handler, like any other
                Err(Flow::Return(v)) => return v.materialize().map_err(|me| cx.at(me.into(), &s.span)),
                Err(Flow::Break | Flow::Continue) => return Ok(Value::empty_object()),
                Err(other) => return Err(cx.at(other, &s.span)),
            }
            cx.coop.yield_now().await?;
        }
        Ok(Value::empty_object())
    }
}

/// Java `unwrapFallback`. Rule 4: a Result as the fallback gives its value, or stops the run as
/// `UNWRAP` would; one level only.
fn unwrap_fallback(cx: &ExecContext, value: Value, at: &Expr) -> R<Value> {
    let res = match &value {
        Value::Object(o) if o.is_result() => o,
        _ => return Ok(value),
    };
    let inner = res.get("value").unwrap_or(Value::Null);
    if matches!(res.get("ok"), Some(Value::Bool(true))) {
        return Ok(inner);
    }
    Err(cx.err(display(&inner)?, &at.span))
}

/// Java `needsResult`: `'otherwise' needs a Result, but TO_NUMBER() gave a number` — named after
/// what was on the left.
fn needs_result(left: &Expr, value: &Value) -> String {
    let what = match value.type_name() {
        "null" => "null".to_string(),
        t if t.starts_with('a') || t.starts_with('o') => format!("an {t}"),
        t => format!("a {t}"),
    };
    let source = match &left.kind {
        ExprKind::Call(c) => format!("{}() gave {what}", c.name.name),
        ExprKind::Var(name) => format!("{name} is {what}"),
        ExprKind::Global(name) => format!("::{name} is {what}"),
        _ => format!("the value on its left is {what}"),
    };
    format!("'otherwise' needs a Result, but {source}")
}

/// Java `errorObject` — what `onerror e` names (spec v0.40.0; `_ERROR` until then): the error's
/// message and position, as the report gives them (both counted from 1), and its source.
fn error_object(e: &TeeError, entry_source_id: &str) -> Value {
    let mut o = Obj::with_capacity(4);
    o.insert("message", Value::from(e.message.as_str()));
    o.insert("line", Value::from(e.line.max(0)));
    o.insert("column", Value::from(e.column().max(0)));
    o.insert("source", Value::from(e.source_id.as_deref().unwrap_or(entry_source_id)));
    Value::object(o)
}
