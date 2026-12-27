//! Statements (Java `Interpreter.exec`, `execBlock`, `execProgram`, `execSnippet`, `execAssign`,
//! `evalExprStmt`, `execIf`, `execFlow`, `defineFunction`, the loops, `runBody`, `streamLoop`,
//! `bindLocal`, `assign`, `resolveContainer`, `varActual`, `globalActual`, `promoteProp`,
//! `setMember`). `otherwise` and `onerror` are in `otherwise.rs`.
//!
//! Interleaving points are exactly Java's: a `yield_now` after every statement of every block
//! (and of the program), a checkpoint (`tick`: abort check + one poll-budget step) before every
//! loop iteration, and wherever an expression suspends (SLEEP, blocking/host calls, user
//! functions' own statements).
//!
//! Stores copy, reads alias (see [`crate::value`]): an assignment and a member or element write
//! store a copy of the value (Java `Values.deepCopy`), and a loop goes over a copy of its
//! collection (`loops.rs`), while the containers an assignment chain walks through are the live
//! ones, written in place — Java's `assign` / `resolveContainer` / `readMember` / `setMember`
//! order, step by step.

use super::context::{put, ExecContext, Mode, ScopeId};
use super::eval::{ev, Ready};
use super::loops::{index_value, LiveLoop};
use super::modules::{is_reserved_name, reserved_name_message, UserFunction};
use super::otherwise::{Fallen, Target};
use super::{BoxFut, Flow, Interp, R};
use crate::ast::{Access, Block, Expr, FunctionDef, Ident, LValue, Otherwise, Span, Stmt, StmtKind};
use crate::value::{ArrRef, LazyLines, Obj, ObjRef, Str, Value};
use std::sync::Arc;

impl Interp {
    /// Java `execBlock`: run a block, yielding at each statement boundary so `multi` workers
    /// interleave. Boxed: the interpreter's statement recursion point. A statement that cannot
    /// suspend runs synchronously in place; any other gets its own boxed future.
    pub(crate) fn exec_block<'a>(&'a self, cx: &'a mut ExecContext, block: &'a [Stmt]) -> BoxFut<'a, ()> {
        Box::pin(async move {
            for s in block {
                // Java `exec`'s catch: every runtime error has a position (spec v0.37.0) — one
                // raised without its own gets its statement's
                if let Err(e) = self.stmt_fut(cx, s).await {
                    return Err(cx.at(e, &s.span));
                }
                cx.coop.yield_now().await?;
            }
            Ok(())
        })
    }

    /// Java `execProgram`: the entry's statements; a top-level `return` ends the program with
    /// its value (materialized for the host). A runtime error is the run's failure
    /// ([`Interp::failure`]: the script's `onerror` handler, spec v0.37.0).
    pub(crate) async fn exec_program(&self, cx: &mut ExecContext, stmts: &[Stmt]) -> R<()> {
        let mut at = 0;
        match self.run_program(cx, stmts, &mut at).await {
            // boxed: the handler's futures stay out of every run's root future
            Err(Flow::Error(e)) => Err(Box::pin(self.failure(cx, *e, stmts, at)).await),
            r => r,
        }
    }

    /// The statements of [`Interp::exec_program`]; `at` is the one executing.
    async fn run_program(&self, cx: &mut ExecContext, stmts: &[Stmt], at: &mut usize) -> R<()> {
        while let Some(s) = stmts.get(*at) {
            match self.root_stmt(cx, s).await {
                Ok(()) => {}
                Err(Flow::Return(v)) => {
                    // the host's result: a FILE_LINES array is read in full
                    let v = v.materialize().map_err(|e| cx.at(e.into(), &s.span))?;
                    self.set_return(v);
                    return Ok(());
                }
                // unreachable: a break or continue outside a loop is refused at load
                Err(Flow::Break | Flow::Continue) => return Ok(()),
                Err(e) => return Err(cx.at(e, &s.span)),
            }
            cx.coop.yield_now().await?;
            *at += 1;
        }
        Ok(())
    }

    /// One root statement (Java `exec`), run in place when it cannot suspend.
    pub(crate) fn root_stmt<'a>(&'a self, cx: &'a mut ExecContext, s: &'a Stmt) -> Ready<'a, ()> {
        self.stmt_fut(cx, s)
    }

    /// Java `execSnippet` (REPL, 0.18.0): like [`Interp::exec_program`], returning the value to
    /// echo — a trailing bare expression statement's, or a top-level `return`'s (materialized).
    /// A snippet's own `onerror` runs as a script's does.
    pub(crate) async fn exec_snippet(&self, cx: &mut ExecContext, stmts: &[Stmt]) -> R<Option<Value>> {
        let mut at = 0;
        match self.run_snippet(cx, stmts, &mut at).await {
            Err(Flow::Error(e)) => Err(Box::pin(self.failure(cx, *e, stmts, at)).await),
            r => r,
        }
    }

    /// The statements of [`Interp::exec_snippet`]; `at` is the one executing.
    async fn run_snippet(&self, cx: &mut ExecContext, stmts: &[Stmt], at: &mut usize) -> R<Option<Value>> {
        let mut last = None;
        while let Some(s) = stmts.get(*at) {
            let r = match &s.kind {
                StmtKind::Expr { expr, otherwise } if *at + 1 == stmts.len() => {
                    // bypasses exec_stmt for the echo, so the debugger hook must fire here too
                    self.trailing_expr(cx, s, expr, otherwise.as_ref()).await.map(|v| last = v)
                }
                _ => self.root_stmt(cx, s).await,
            };
            match r {
                Ok(()) => {}
                Err(Flow::Return(v)) => {
                    // a read that fails is the snippet's error
                    let v = v.materialize().map_err(|e| cx.at(e.into(), &s.span))?;
                    self.set_return(v.clone());
                    return Ok(Some(v));
                }
                // unreachable: refused at load (spec v0.37.0)
                Err(Flow::Break | Flow::Continue) => return Ok(None),
                Err(e) => return Err(cx.at(e, &s.span)),
            }
            cx.coop.yield_now().await?;
            *at += 1;
        }
        Ok(last)
    }

    async fn trailing_expr(&self, cx: &mut ExecContext, s: &Stmt, e: &Expr, otherwise: Option<&Otherwise>) -> R<Option<Value>> {
        if self.debug.attached() {
            self.debug_step(cx, s).await?;
        }
        self.expr_stmt_value(cx, e, otherwise).await
    }

    /// Java `evalExprStmt`: an expression statement's value, which only a REPL echoes — its
    /// `otherwise` included; `None` when a fallback block ended without one.
    pub(crate) async fn expr_stmt_value(&self, cx: &mut ExecContext, e: &Expr, otherwise: Option<&Otherwise>) -> R<Option<Value>> {
        match otherwise {
            None => Ok(Some(ev!(self, cx, e))),
            Some(oc) => Ok(match self.value_or_fallback(cx, e, oc, Target::None).await? {
                Fallen::Value(v) => Some(v),
                Fallen::SetByBlock | Fallen::Nothing => None,
            }),
        }
    }

    /// The statement run at once when it cannot suspend, else its boxed future.
    fn stmt_fut<'a>(&'a self, cx: &'a mut ExecContext, s: &'a Stmt) -> Ready<'a, ()> {
        if self.runs_sync(s) {
            Ready::Done(Some(self.exec_stmt_sync(cx, s)))
        } else {
            Ready::Boxed(self.exec_stmt(cx, s))
        }
    }

    /// Can `s` run to completion without suspending (and without a debugger hook to call)? A
    /// statement that ends in `otherwise` takes the async path.
    fn runs_sync(&self, s: &Stmt) -> bool {
        if self.debug.attached() {
            return false;
        }
        match &s.kind {
            StmtKind::Assign { target, value, otherwise: None } => self.is_sync(value) && self.lvalue_is_sync(target),
            StmtKind::Expr { expr: e, otherwise: None } | StmtKind::Return { value: Some(e), otherwise: None } => self.is_sync(e),
            StmtKind::Return { value: None, .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::FunctionDef(_)
            | StmtKind::OnError(_) => true,
            _ => false,
        }
    }

    fn lvalue_is_sync(&self, lv: &LValue) -> bool {
        match lv {
            LValue::Prop { base, access, .. } => self.access_is_sync(access) && self.lvalue_is_sync(base),
            _ => true,
        }
    }

    /// Java `exec` for a statement [`Interp::runs_sync`] accepted.
    fn exec_stmt_sync(&self, cx: &mut ExecContext, s: &Stmt) -> R<()> {
        match &s.kind {
            StmtKind::Assign { target, value, .. } => {
                let v = self.eval_sync(cx, value)?;
                self.assign_sync(cx, target, v)
            }
            StmtKind::Expr { expr, .. } => self.eval_sync(cx, expr).map(drop),
            StmtKind::Return { value: Some(e), .. } => Err(Flow::Return(self.eval_sync(cx, e)?)),
            StmtKind::Return { value: None, .. } => Err(Flow::Return(Value::empty_object())),
            StmtKind::Break => Err(Flow::Break),
            StmtKind::Continue => Err(Flow::Continue),
            StmtKind::FunctionDef(f) => self.define_function_stmt(cx, f),
            // the handler runs only after an error (spec v0.37.0)
            StmtKind::OnError(_) => Ok(()),
            _ => Ok(()), // never reached: runs_sync accepts only the kinds above
        }
    }

    /// Java `exec`: the debugger's pre-statement hook, then the statement — a non-async
    /// dispatcher returning the statement kind's boxed future (see [`Interp::eval_async`]).
    pub(crate) fn exec_stmt<'a>(&'a self, cx: &'a mut ExecContext, s: &'a Stmt) -> BoxFut<'a, ()> {
        if self.debug.attached() {
            return Box::pin(async move {
                self.debug_step(cx, s).await?;
                self.exec_stmt_kind(cx, s).await
            });
        }
        self.exec_stmt_kind(cx, s)
    }

    fn exec_stmt_kind<'a>(&'a self, cx: &'a mut ExecContext, s: &'a Stmt) -> BoxFut<'a, ()> {
        match &s.kind {
            StmtKind::Assign { target, value, otherwise: None } => Box::pin(self.exec_assign(cx, target, value)),
            StmtKind::Assign { target, value, otherwise: Some(oc) } => Box::pin(self.exec_assign_or(cx, target, value, oc)),
            StmtKind::If { arms, else_body } => Box::pin(self.exec_if(cx, s, arms, else_body.as_deref())),
            StmtKind::LoopCond { cond, infinite, body } => Box::pin(self.condition_loop(cx, s, cond, *infinite, body)),
            StmtKind::LoopValue { var, iter, infinite, body } => {
                Box::pin(self.collection_loop(cx, s, None, var, iter, *infinite, body))
            }
            StmtKind::LoopKeyValue { key, var, iter, infinite, body } => {
                Box::pin(self.collection_loop(cx, s, Some(key), var, iter, *infinite, body))
            }
            StmtKind::Multi { result_var, limit, body, monitor } => {
                Box::pin(self.exec_multi(cx, s, result_var.as_ref(), limit.as_ref(), body, monitor.as_ref()))
            }
            StmtKind::Thread { key, call } => Box::pin(self.exec_spawn(cx, s, key.as_ref(), call)),
            StmtKind::Debug => self.exec_debug(cx, s),
            StmtKind::Return { value: Some(e), otherwise: None } => Box::pin(self.exec_return(cx, e)),
            StmtKind::Return { value: Some(e), otherwise: Some(oc) } => Box::pin(self.exec_return_or(cx, e, oc)),
            StmtKind::Expr { expr, otherwise: None } => Box::pin(self.exec_expr(cx, expr)),
            StmtKind::Expr { expr, otherwise: Some(oc) } => Box::pin(self.exec_expr_or(cx, expr, oc)),
            _ => Box::pin(std::future::ready(self.exec_stmt_sync(cx, s))),
        }
    }

    async fn exec_assign(&self, cx: &mut ExecContext, target: &LValue, value: &Expr) -> R<()> {
        let v = ev!(self, cx, value);
        if matches!(target, LValue::Prop { .. }) {
            self.assign_prop(cx, target, v).await
        } else {
            self.assign_sync(cx, target, v)
        }
    }

    /// Java `execAssign` with an `otherwise` clause: the value or its fallback, then the target's
    /// place — unless the fallback block set the variable itself.
    async fn exec_assign_or(&self, cx: &mut ExecContext, target: &LValue, value: &Expr, oc: &Otherwise) -> R<()> {
        match self.value_or_fallback(cx, value, oc, Target::of(target)).await? {
            Fallen::Value(v) if matches!(target, LValue::Prop { .. }) => self.assign_prop(cx, target, v).await,
            Fallen::Value(v) => self.assign_sync(cx, target, v),
            Fallen::SetByBlock | Fallen::Nothing => Ok(()),
        }
    }

    async fn exec_return(&self, cx: &mut ExecContext, e: &Expr) -> R<()> {
        let v = ev!(self, cx, e);
        Err(Flow::Return(v))
    }

    /// `return value otherwise …`: a block after it must leave, so there is always a value.
    async fn exec_return_or(&self, cx: &mut ExecContext, e: &Expr, oc: &Otherwise) -> R<()> {
        Err(Flow::Return(match self.value_or_fallback(cx, e, oc, Target::Leave).await? {
            Fallen::Value(v) => v,
            Fallen::SetByBlock | Fallen::Nothing => Value::empty_object(),
        }))
    }

    async fn exec_expr(&self, cx: &mut ExecContext, e: &Expr) -> R<()> {
        ev!(self, cx, e);
        Ok(())
    }

    async fn exec_expr_or(&self, cx: &mut ExecContext, e: &Expr, oc: &Otherwise) -> R<()> {
        self.value_or_fallback(cx, e, oc, Target::None).await.map(drop)
    }

    /// Java `execIf`: the first true condition wins; later conditions are not evaluated.
    async fn exec_if(&self, cx: &mut ExecContext, s: &Stmt, arms: &[(Expr, Block)], else_body: Option<&[Stmt]>) -> R<()> {
        self.require_keyword(cx, "if", &s.span)?;
        for (cond, body) in arms {
            if self.condition(cx, cond).await? {
                return self.exec_block(cx, body).await;
            }
        }
        if let Some(b) = else_body {
            return self.exec_block(cx, b).await;
        }
        Ok(())
    }

    /// Java `defineFunction`: entry functions go to the interpreter's table, module functions
    /// to their module's (spec v0.12.0: ALL-CAPS names are reserved).
    pub(crate) fn define_function_stmt(&self, cx: &ExecContext, f: &Arc<FunctionDef>) -> R<()> {
        self.require_keyword(cx, "function", &f.span)?;
        if is_reserved_name(&f.name.name) {
            return Err(cx.err(reserved_name_message(&f.name.name), &f.span));
        }
        let module = cx.module_instance();
        self.define_function(module, UserFunction::new(f, module));
        Ok(())
    }

    // ---- loops -------------------------------------------------------------------------------

    /// Java `runBody`: one iteration's abort checkpoint (an empty body reaches no statement
    /// yield) and body; `Ok(true)` when a `break` ended the loop. A plain function returning the
    /// body's boxed future, so the loops await it directly (one poll frame less per nesting).
    /// The checkpoint also counts a step of the poll budget (`CoopHandle::tick`), so a poll of a
    /// long loop returns to the host in time; pausing for it never changes the execution order.
    fn body_fut<'a>(&'a self, cx: &'a mut ExecContext, body: &'a [Stmt]) -> Ready<'a, ()> {
        match cx.coop.tick_sync() {
            Ok(false) => Ready::Boxed(self.exec_block(cx, body)),
            Ok(true) => Ready::Boxed(Box::pin(async move {
                cx.coop.pause_for_budget().await?;
                self.exec_block(cx, body).await
            })),
            Err(e) => Ready::Done(Some(Err(e.into()))),
        }
    }

    /// The end of one iteration: `Ok(true)` = `break`, `Ok(false)` = go on, `Err` = unwind.
    fn iteration_end(r: R<()>) -> Result<bool, Flow> {
        match r {
            Ok(()) | Err(Flow::Continue) => Ok(false),
            Err(Flow::Break) => Ok(true),
            Err(e) => Err(e),
        }
    }

    /// Java `conditionLoop`: the condition is evaluated before the limit check.
    async fn condition_loop(&self, cx: &mut ExecContext, s: &Stmt, cond: &Expr, infinite: bool, body: &[Stmt]) -> R<()> {
        self.require_keyword(cx, "loop", &s.span)?;
        let max = u64::from(self.cfg.max_iterations);
        let mut count: u64 = 0;
        while self.condition(cx, cond).await? {
            if !infinite && count >= max && self.loop_limit_exceeded(cx, s)? {
                break;
            }
            if Self::iteration_end(self.body_fut(cx, body).await)? {
                break;
            }
            count += 1;
        }
        Ok(())
    }

    /// Java `valueLoop` / `keyValueLoop`: an unread `FILE_LINES` array is streamed; over anything
    /// else the loop goes over a deep copy taken when it starts (spec v0.48.0), so nothing its body,
    /// or a function it calls, does to the collection reaches the elements still to come. Where no
    /// one can tell, the elements are copied one at a time instead (`interp/loops.rs`).
    #[allow(clippy::too_many_arguments)]
    async fn collection_loop(
        &self,
        cx: &mut ExecContext,
        s: &Stmt,
        key: Option<&Ident>,
        var: &Ident,
        iter: &Expr,
        infinite: bool,
        body: &[Stmt],
    ) -> R<()> {
        self.require_keyword(cx, "loop", &s.span)?;
        let coll = ev!(self, cx, iter);
        let outer = cx.loops.len();
        let in_place = self.start_in_place(cx, iter, &coll)?;
        let r = self.iterate(cx, s, coll, in_place, key, var, infinite, body).await;
        cx.loops.truncate(outer); // however the loop was left
        r
    }

    /// The iterations of a collection loop (see [`Interp::collection_loop`]).
    #[allow(clippy::too_many_arguments)]
    fn iterate<'a>(
        &'a self,
        cx: &'a mut ExecContext,
        s: &'a Stmt,
        coll: Value,
        in_place: bool,
        key: Option<&'a Ident>,
        var: &'a Ident,
        infinite: bool,
        body: &'a [Stmt],
    ) -> BoxFut<'a, ()> {
        if let Some(lazy) = coll.array_ref().and_then(|a| a.unread_lines()) {
            return Box::pin(self.stream_loop(cx, s, lazy, key, var, infinite, body));
        }
        let items = if in_place { Ok(Iterable::in_place(cx)) } else { Iterable::of(cx, coll, s, key.is_some()) };
        let mut items = match items {
            Ok(items) => items,
            Err(e) => return Box::pin(std::future::ready(Err(e))),
        };
        Box::pin(async move {
            let max = u64::from(self.cfg.max_iterations);
            // `i` is Java's iteration count: it grows after every completed (or continued) iteration
            for i in 0..items.len() {
                if !infinite && i as u64 >= max && self.loop_limit_exceeded(cx, s)? {
                    break;
                }
                // taken out of the loop's copy, so the variables' own from here (68 test 7); what the
                // body puts into them goes with them, not when the loop ends
                let (k, v) = items.take(cx, i)?;
                if let Some(key) = key {
                    put(cx.current_scope_mut(), &key.name, k);
                }
                put(cx.current_scope_mut(), &var.name, v);
                if Self::iteration_end(self.body_fut(cx, body).await)? {
                    break;
                }
            }
            Ok(())
        })
    }

    /// Java `streamLoop`: one pass over an unread `FILE_LINES` file, chunk by chunk, with no file
    /// open between chunks. Reads touching the file run off the baton (Java's `ioGate`), except
    /// in inline mode (debugger evaluation: the world stays frozen). Read errors carry the loop's
    /// position.
    #[allow(clippy::too_many_arguments)]
    async fn stream_loop(
        &self,
        cx: &mut ExecContext,
        s: &Stmt,
        lazy: LazyLines,
        key: Option<&Ident>,
        var: &Ident,
        infinite: bool,
        body: &[Stmt],
    ) -> R<()> {
        let cannot = |cx: &ExecContext, reason: String| {
            cx.err(format!("FILE_LINES() cannot read '{}': {reason}", lazy.path()), &s.span)
        };
        let opened = if cx.coop.is_inline() {
            lazy.reader()
        } else {
            let l = lazy.clone();
            cx.coop.blocking(move || l.reader()).await?
        };
        let mut reader = match opened {
            Ok(r) => r,
            Err(reason) => return Err(cannot(cx, reason)),
        };
        let max = u64::from(self.cfg.max_iterations);
        let mut count: u64 = 0;
        loop {
            let next = if reader.needs_io() && !cx.coop.is_inline() {
                let (r, line) = cx
                    .coop
                    .blocking(move || {
                        let mut r = reader;
                        let line = r.next_line();
                        (r, line)
                    })
                    .await?;
                reader = r;
                line
            } else {
                reader.next_line()
            };
            let line = match next {
                Ok(Some(line)) => line,
                Ok(None) => break,
                Err(reason) => return Err(cannot(cx, reason)),
            };
            if !infinite && count >= max && self.loop_limit_exceeded(cx, s)? {
                break;
            }
            if let Some(k) = key {
                // the 1-based line number (Java's `int` arithmetic)
                put(cx.current_scope_mut(), &k.name, Value::Int(i64::from((count as i32).wrapping_add(1))));
            }
            put(cx.current_scope_mut(), &var.name, Value::from(line));
            if Self::iteration_end(self.body_fut(cx, body).await)? {
                break;
            }
            count += 1;
        }
        Ok(())
    }

    // ---- assignment --------------------------------------------------------------------------

    /// Java `assign`: the value (already evaluated — Java evaluates the right-hand side first) is
    /// copied into a local/global name, or into the container reached through the lvalue chain
    /// (whose dynamic keys are all synchronous here; see [`Interp::assign_prop`] otherwise).
    fn assign_sync(&self, cx: &mut ExecContext, lv: &LValue, value: Value) -> R<()> {
        // Workers and the monitor share the purity rule (spec v0.16.0): globals are a read-only
        // snapshot; plain names are local.
        self.check_purity(cx, lv)?;
        match lv {
            LValue::Var(id) => {
                let copy = value.into_copy()?;
                put(cx.current_scope_mut(), &id.name, copy);
                cx.note_set(&id.name, cx.current_scope_id());
                Ok(())
            }
            LValue::Global { name, .. } => {
                let copy = value.into_copy()?;
                put(cx.globals_view_mut(), &name.name, copy);
                cx.note_set(&name.name, ScopeId::Globals);
                Ok(())
            }
            LValue::Prop { .. } => self.assign_prop_sync(cx, lv, value),
        }
    }

    /// Java's purity rule for workers and the monitor (spec v0.16.0): a `::` chain root cannot
    /// be assigned there.
    fn check_purity(&self, cx: &ExecContext, lv: &LValue) -> R<()> {
        if cx.mode != Mode::Normal {
            if let Some((name, span)) = root_global(lv) {
                return Err(cx.err(
                    format!(
                        "Cannot assign to global variable '::{name}' inside multi block. Functions in multi blocks can only read global variables (via ::) and write to local variables."
                    ),
                    span,
                ));
            }
        }
        Ok(())
    }

    /// [`Interp::assign_prop`] for a chain whose dynamic keys never suspend.
    fn assign_prop_sync(&self, cx: &mut ExecContext, lv: &LValue, value: Value) -> R<()> {
        let steps = chain_steps(lv);
        let (mut container, mut held) = self.resolve_root(cx, chain_root(lv))?;
        let last = steps.len().saturating_sub(1);
        for (i, (access, span)) in steps.iter().enumerate() {
            let raw = self.access_raw_sync(cx, access)?;
            if i < last {
                let next = self.read_member(cx, &container, access, raw.as_ref(), span)?;
                self.keep_for_loops(cx, &container, access, raw.as_ref(), span)?;
                held = self.held_in(cx, &container, &next, access, raw.as_ref(), span)?;
                container = next;
            } else {
                return self.set_member(cx, &container, held, access, raw.as_ref(), value, span);
            }
        }
        Ok(())
    }

    /// Java `resolveContainer` + `setMember` for `root.a.b... = value`, root to leaf in Java's
    /// order: the root variable (may promote a built-in property), then each access's key —
    /// evaluated against the live container it applies to (may suspend), which yields the next
    /// live container (Java `readMember`) — then the write into the last one. Each container is
    /// the one fetched before its key was evaluated, as in Java, even if that evaluation
    /// reassigned the variable or replaced the container in its parent.
    fn assign_prop<'a>(&'a self, cx: &'a mut ExecContext, lv: &'a LValue, value: Value) -> BoxFut<'a, ()> {
        Box::pin(async move {
            self.check_purity(cx, lv)?;
            let steps = chain_steps(lv);
            let (mut container, mut held) = self.resolve_root(cx, chain_root(lv))?;
            let last = steps.len().saturating_sub(1);
            for (i, (access, span)) in steps.iter().enumerate() {
                let raw = self.access_raw(cx, access).await?;
                if i < last {
                    let next = self.read_member(cx, &container, access, raw.as_ref(), span)?;
                    self.keep_for_loops(cx, &container, access, raw.as_ref(), span)?;
                    held = self.held_in(cx, &container, &next, access, raw.as_ref(), span)?;
                    container = next;
                } else {
                    return self.set_member(cx, &container, held, access, raw.as_ref(), value, span);
                }
            }
            Ok(())
        })
    }

    /// Java `resolveContainer` for the chain's root (`varActual` / `globalActual`): the live value
    /// of the variable — inside a function the innermost frame holding it (dynamic scope), at top
    /// level the globals view, then a built-in property (promoted to a global first) — and where
    /// it is held, when it is `null`.
    fn resolve_root<'a>(&self, cx: &mut ExecContext, root: &'a LValue) -> R<(Value, Option<Held<'a>>)> {
        let null = |v: Value, held: Held<'a>| {
            let held = matches!(v, Value::Null).then_some(held);
            (v, held)
        };
        match root {
            LValue::Var(id) => {
                let name = id.name.as_str();
                if !cx.frames.is_empty() {
                    for (i, f) in cx.frames.iter().enumerate().rev() {
                        if let Some(v) = f.get(name) {
                            return Ok(null(v.clone(), Held::Frame(i, name)));
                        }
                    }
                    return Err(cx.err(
                        format!("Variable '{name}' is not defined in local scope. Use ::{name} to access the global variable."),
                        &id.span,
                    ));
                }
                Ok(null(self.global_actual(cx, name, &id.span)?, Held::Globals(name)))
            }
            LValue::Global { name, span } => Ok(null(self.global_actual(cx, &name.name, span)?, Held::Globals(&name.name))),
            LValue::Prop { span, .. } => Err(cx.err("unsupported assignment target", span)),
        }
    }

    /// Where `member`, just read out of `container` through `a`, is held — when it is `null`, the
    /// only container a write replaces (Java `readMemberOf` telling `Held`). The key is made again
    /// from the access's value, as the read made it.
    fn held_in<'a>(
        &self,
        cx: &ExecContext,
        container: &Value,
        member: &Value,
        a: &Access,
        raw: Option<&Value>,
        span: &Span,
    ) -> R<Option<Held<'a>>> {
        if !matches!(member, Value::Null) {
            return Ok(None);
        }
        Ok(match container {
            Value::Object(o) => Some(Held::Member(o.clone(), Str::from(&*self.object_key(cx, a, raw)?))),
            Value::Array(arr) => {
                let idx = self.array_index(cx, a, raw, span, "Array")?;
                usize::try_from(idx).ok().and_then(|i| i.checked_sub(1)).map(|i| Held::Element(arr.clone(), i))
            }
            _ => None, // a string's character is never `null`
        })
    }

    /// Java `globalActual`: a global, or a built-in property promoted to one (Java `promoteProp`:
    /// built-in properties are read-only; the first write through one copies it into a global
    /// that then takes precedence — the property itself is untouched).
    fn global_actual(&self, cx: &mut ExecContext, name: &str, span: &Span) -> R<Value> {
        if let Some(v) = cx.globals_view().get(name) {
            return Ok(v.clone());
        }
        if let Some(p) = self.props.get(name) {
            let copy = p.deep_copy()?;
            put(cx.globals_view_mut(), name, copy.clone());
            return Ok(copy);
        }
        Err(cx.err(format!("Variable '{name}' is not defined"), span))
    }

    /// Java `setMember`: the key (already evaluated: `raw`) applied to the live container, then a
    /// copy of the value made at the write (`Values.deepCopy`: what the key's evaluation did to the
    /// value is in the copy). `null` holds no member (spec v0.41.0, Java `assign`): an ordinary
    /// object holding it takes its place where `held` says.
    #[allow(clippy::too_many_arguments)]
    fn set_member(
        &self,
        cx: &mut ExecContext,
        container: &Value,
        held: Option<Held<'_>>,
        a: &Access,
        raw: Option<&Value>,
        value: Value,
        span: &Span,
    ) -> R<()> {
        match container {
            Value::Object(o) => {
                let key = self.object_key(cx, a, raw)?;
                let copy = value.into_copy()?;
                self.keep_for_loops(cx, container, a, raw, span)?;
                o.put(&key, copy);
                Ok(())
            }
            Value::Null if held.is_some() => {
                let key = self.object_key(cx, a, raw)?;
                let mut made = Obj::with_capacity(1);
                made.insert(&*key, value.into_copy()?);
                held.map_or(Ok(()), |h| h.replace(cx, Value::object(made)))
            }
            Value::Array(arr) => {
                let idx = self.array_index(cx, a, raw, span, "Array")?;
                // Java: `list.size()` (a FILE_LINES array is counted), then `list.set` (loaded)
                let len = arr.len()?;
                if idx < 1 || idx as usize > len {
                    return Err(cx.err("Array index out of bounds", span));
                }
                let copy = value.into_copy()?;
                self.keep_for_loops(cx, container, a, raw, span)?;
                arr.set(idx as usize - 1, copy)?;
                Ok(())
            }
            _ => {
                let key = self.object_key(cx, a, raw)?;
                Err(cx.err(format!("Property '{key}' does not exist"), span))
            }
        }
    }
}

/// Where a member write's container is held (Java `Held`): only asked for when it is `null`.
enum Held<'a> {
    /// The call frame `cx.frames[i]`, under the chain root's name. A frame below the innermost
    /// one stays while the chain's keys are evaluated (a call they make returns first).
    Frame(usize, &'a str),
    /// The globals view, under the chain root's name — a promoted property is held there too.
    Globals(&'a str),
    /// An object's member.
    Member(ObjRef, Str),
    /// An array's element (0-based).
    Element(ArrRef, usize),
}

impl Held<'_> {
    /// Java `Held.put`: `value` in the place.
    fn replace(self, cx: &mut ExecContext, value: Value) -> R<()> {
        match self {
            Held::Frame(i, name) => {
                if let Some(frame) = cx.frames.get_mut(i) {
                    put(frame, name, value);
                }
            }
            Held::Globals(name) => put(cx.globals_view_mut(), name, value),
            Held::Member(o, key) => o.put(&key, value),
            Held::Element(arr, i) => {
                arr.set(i, value)?;
            }
        }
        Ok(())
    }
}

/// The accesses of `root.a1.a2...an`, root to leaf, each with its Prop node's position.
fn chain_steps(lv: &LValue) -> Vec<(&Access, &Span)> {
    let mut steps = Vec::new();
    let mut node = lv;
    while let LValue::Prop { base, access, span } = node {
        steps.push((access, span));
        node = base;
    }
    steps.reverse();
    steps
}

/// The leftmost lvalue of a chain.
fn chain_root(lv: &LValue) -> &LValue {
    let mut node = lv;
    while let LValue::Prop { base, .. } = node {
        node = base;
    }
    node
}

/// The leftmost lvalue of a chain when it is a `::name` (the purity check's target).
fn root_global(lv: &LValue) -> Option<(&str, &Span)> {
    let mut node = lv;
    while let LValue::Prop { base, .. } = node {
        node = base;
    }
    match node {
        LValue::Global { name, span } => Some((&name.name, span)),
        _ => None,
    }
}

/// What a loop goes over (Java `iterableValues` / `iterableEntries`): the elements of a deep copy of
/// its collection, taken when it starts, or as if it were.
enum Iterable {
    /// An array's elements, or an object's values (a value loop).
    Values(Vec<Value>),
    /// An object's entries (a key-value loop).
    Entries(Vec<(Str, Value)>),
    /// The collection where it is, each element copied in its turn: `cx.loops` at this place.
    InPlace { at: usize, len: usize },
}

impl Iterable {
    /// The loop just started in place.
    fn in_place(cx: &ExecContext) -> Iterable {
        Iterable::InPlace { at: cx.loops.len().saturating_sub(1), len: cx.loops.last().map_or(0, LiveLoop::len) }
    }

    /// The elements of a copy of `coll` for a value loop, or a key-value loop (`keys`). What only
    /// the loop holds — a literal, a function's result — is its own copy ([`Value::into_copy`]).
    fn of(cx: &ExecContext, coll: Value, s: &Stmt, keys: bool) -> R<Iterable> {
        let mut own = coll.into_copy()?;
        match &mut own {
            Value::Array(a) => Ok(Iterable::Values(a.take_elements()?)),
            Value::Object(o) if keys => Ok(Iterable::Entries(o.take_entries())),
            Value::Object(o) => Ok(Iterable::Values(o.take_entries().into_iter().map(|(_, v)| v).collect())),
            // the empty object (spec v0.41.0): zero times
            Value::Null if keys => Ok(Iterable::Entries(Vec::new())),
            Value::Null => Ok(Iterable::Values(Vec::new())),
            _ => Err(cx.err(format!("Cannot iterate over {}", own.type_name()), &s.span)),
        }
    }

    fn len(&self) -> usize {
        match self {
            Iterable::Values(v) => v.len(),
            Iterable::Entries(e) => e.len(),
            Iterable::InPlace { len, .. } => *len,
        }
    }

    /// The `i`-th (key, value), taken out of the list (each is bound once, in order): the 1-based
    /// index for an array, the key for an object.
    fn take(&mut self, cx: &mut ExecContext, i: usize) -> R<(Value, Value)> {
        Ok(match self {
            Iterable::Values(items) => {
                (index_value(i), items.get_mut(i).map(|v| std::mem::replace(v, Value::Null)).unwrap_or(Value::Null))
            }
            Iterable::Entries(entries) => match entries.get_mut(i) {
                Some((k, v)) => (Value::Str(Arc::clone(k).into()), std::mem::replace(v, Value::Null)),
                None => (Value::Null, Value::Null),
            },
            Iterable::InPlace { at, .. } => match cx.loops.get_mut(*at) {
                Some(l) => l.take()?,
                None => (Value::Null, Value::Null), // never: it is there until the loop is left
            },
        })
    }
}
