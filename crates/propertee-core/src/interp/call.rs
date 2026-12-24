//! Function calls (Java `callFunction`, `resolveCallModule`, `invokeNamed`, `callExternal`,
//! `callUser`, `callUserInContext`, `runOnStop`, `doPrint`, `doSleep`, `doFail`, `doUnwrap`).
//!
//! Dispatch order (Java `invokeNamed`): ignored function → script function (module-aware) →
//! `PRINT`/`PRINTF`/`SLEEP`/`FAIL`/`UNWRAP`/`STOP_THREAD`/`KILL_THREAD`/`PROGRESS` → host
//! externals → catalog builtins → `Unknown function`. Blocking externals and `HostGated`/`Blocking` builtins run off the baton
//! (`CoopHandle::blocking`), `Async` ones through `CoopHandle::host`; everything else runs in
//! place. A built-in's error carries the position of its call (spec v0.37.0; until then it had
//! none — 67_sort_errors), `PRINT`'s and `PRINTF`'s included.

use super::context::{put, ExecContext};
use super::core::External;
use super::eval::{ev, Ready};
use super::modules::{lock, ModuleInstance, UserFunction};
use super::{AsyncExternalFn, BoxFut, DebugCallSite, ExternalFn, Flow, Interp, R};
use crate::ast::{Call, Span};
use crate::builtin::Kind;
use crate::error::{StopKind, TeeError};
use crate::value::format::{self, display};
use crate::value::text::{PlainBuf, Sink};
use crate::value::{adopt, result, Adopted, Obj, Value};
use std::sync::{Arc, Weak};

/// What a call site resolves to before anything runs.
enum Target {
    /// A script function (entry or module).
    User(Arc<UserFunction>),
    /// Everything else by name: interpreter-dispatched, externals, catalog builtins, unknown.
    Named,
}

/// What [`Interp::enter_call`] saved for [`Interp::leave_call`].
struct CallFrame {
    /// The caller's frames and module when the call crossed into another module.
    switched: Option<(Vec<Obj>, Option<super::context::ModuleRef>)>,
    tracked: bool,
    /// The call is a worker's thread function, whose `onstop` block runs when another thread
    /// stops the worker (spec v0.39.0).
    thread_function: bool,
}

impl Interp {
    /// Java `callFunction`: arguments left to right, then the module-qualified or named dispatch.
    pub(crate) fn eval_call<'a>(&'a self, cx: &'a mut ExecContext, c: &'a Call) -> BoxFut<'a, Value> {
        Box::pin(async move {
            let args = self.args_fut(cx, &c.args).await?;
            self.dispatch_fut(cx, c, args).await
        })
    }

    /// The arguments, evaluated at once when none can suspend.
    fn args_fut<'a>(&'a self, cx: &'a mut ExecContext, args: &'a [crate::ast::Expr]) -> Ready<'a, Vec<Value>> {
        if args.iter().all(|a| self.is_sync(a)) {
            Ready::Done(Some(self.eval_args_sync(cx, args)))
        } else {
            Ready::Boxed(Box::pin(self.eval_args(cx, args)))
        }
    }

    /// The call itself: a user function's boxed body, or a by-name dispatch (run at once when it
    /// cannot suspend).
    fn dispatch_fut<'a>(&'a self, cx: &'a mut ExecContext, c: &'a Call, args: Vec<Value>) -> Ready<'a, Value> {
        match self.resolve_call(cx, c) {
            Err(e) => Ready::Done(Some(Err(e))),
            Ok(Target::User(f)) => Ready::Boxed(self.call_user(cx, f, args, &c.span)),
            Ok(Target::Named) => self.named_fut(cx, &c.name.name, args, &c.span),
        }
    }

    fn named_fut<'a>(&'a self, cx: &'a mut ExecContext, name: &'a str, args: Vec<Value>, span: &'a Span) -> Ready<'a, Value> {
        if self.call_is_sync(name) {
            Ready::Done(Some(self.invoke_sync(cx, name, args, span)))
        } else {
            Ready::Boxed(Box::pin(self.invoke_other(cx, name, args, span)))
        }
    }

    fn eval_args_sync(&self, cx: &mut ExecContext, args: &[crate::ast::Expr]) -> R<Vec<Value>> {
        let mut out = Vec::with_capacity(args.len());
        for a in args {
            out.push(self.eval_sync(cx, a)?);
        }
        Ok(out)
    }

    async fn eval_args(&self, cx: &mut ExecContext, args: &[crate::ast::Expr]) -> R<Vec<Value>> {
        let mut out = Vec::with_capacity(args.len());
        for a in args {
            out.push(ev!(self, cx, a));
        }
        Ok(out)
    }

    /// The call's target after its arguments were evaluated (Java `callFunction`'s module branch
    /// and `invokeNamed`'s first two steps).
    fn resolve_call(&self, cx: &ExecContext, c: &Call) -> R<Target> {
        let name = &c.name.name;
        let Some(alias) = &c.alias else {
            return self.resolve_named(cx, name, &c.span);
        };
        let module = self.resolve_call_module(cx, c)?;
        let Some(f) = module.as_ref().and_then(|m| m.function(name)) else {
            return Err(cx.err(format!("Unknown function '{}::{name}'", alias.name), &c.span));
        };
        if self.cfg.ignored.contains(name) {
            return Err(cx.err(format!("'{name}' is not available in this environment"), &c.span));
        }
        // call_user performs the module switch (and the return copy) for this call
        Ok(Target::User(f))
    }

    /// Java `invokeNamed`'s first steps: an ignored name fails, a script function (module-aware)
    /// is a user call, anything else dispatches by name.
    fn resolve_named(&self, cx: &ExecContext, name: &str, span: &Span) -> R<Target> {
        if self.cfg.ignored.contains(name) {
            return Err(cx.err(format!("'{name}' is not available in this environment"), span));
        }
        Ok(match self.function(cx, name) {
            Some(f) => Target::User(f),
            None => Target::Named,
        })
    }

    /// Java `resolveCallModule`: the module a call (or `thread`) targets. A source sees the aliases
    /// of its own imports only (spec v0.47.0): a module the module's, the entry its own.
    pub(crate) fn resolve_call_module(&self, cx: &ExecContext, c: &Call) -> R<Option<Arc<ModuleInstance>>> {
        let Some(alias) = &c.alias else {
            return Ok(cx.module_instance().cloned());
        };
        let module = match cx.module_instance() {
            Some(current) => current.alias(&alias.name),
            None => lock(&self.modules).alias(&alias.name),
        };
        match module {
            Some(m) => Ok(Some(m)),
            None => Err(cx.err(format!("Unknown module alias '{}'", alias.name), &c.span)),
        }
    }

    /// Java `invokeNamed`: dispatch a call by name with already-evaluated arguments (`multi`
    /// workers start this way).
    pub(crate) async fn invoke_named(&self, cx: &mut ExecContext, name: &str, args: Vec<Value>, span: &Span) -> R<Value> {
        match self.resolve_named(cx, name, span)? {
            Target::User(f) => self.call_user(cx, f, args, span).await,
            Target::Named => self.invoke_other(cx, name, args, span).await,
        }
    }

    /// The rest of Java `invokeNamed` (no script function by that name): `SLEEP`, host externals
    /// and catalog builtins that suspend; everything else through [`Interp::invoke_sync`].
    async fn invoke_other(&self, cx: &mut ExecContext, name: &str, args: Vec<Value>, span: &Span) -> R<Value> {
        if name == "SLEEP" {
            return self.do_sleep(cx, &args, span).await;
        }
        if let Some(ext) = self.cfg.externals.get(name) {
            return match ext {
                External::Pure(f) => Ok(call_external(name, f, args)?),
                External::Blocking(f) => {
                    // value -> Result.ok, failure -> Result.error; runs off the baton (§3.1)
                    let (f, owned) = (Arc::clone(f), name.to_string());
                    Ok(cx.coop.blocking(move || call_external(&owned, &f, args)).await??)
                }
                External::Future(f) => {
                    cx.coop.checkpoint()?; // an aborted run starts no new host call
                    let fut = start_future_external(f, args)?;
                    Ok(external_result(name, cx.coop.host(fut).await?)?)
                }
            };
        }
        match self.builtins.kind_of(name) {
            Some(Kind::HostGated | Kind::Blocking) => {
                // host-gated / blocking builtins release the baton (design §3.1)
                let builtins = Arc::clone(&self.builtins);
                // a SHELL command is killed when its thread is stopped (spec v0.39.0)
                let (observer, stop) = match name {
                    "SHELL" => (cx.shell_observation.clone(), Some(cx.coop.stop_arm())),
                    _ => (None, None),
                };
                let owned = name.to_string();
                let r = cx.coop.blocking(move || builtins.invoke_shell_aware(&owned, args, observer, stop)).await?;
                r.map_err(|e| cx.at(e.into(), span))
            }
            Some(Kind::Async) => match cx.coop.checkpoint().map(|()| self.builtins.invoke_async(name, args))? {
                Some(fut) => {
                    let r = cx.coop.host(fut).await?.and_then(|v| crate::builtin::host_result(name, v));
                    r.map_err(|e| cx.at(e.into(), span))
                }
                None => Err(cx.err(format!("Unknown function '{name}'"), span)),
            },
            _ => self.invoke_sync(cx, name, args, span),
        }
    }

    /// The part of `invokeNamed` that never suspends: everything a call to a name
    /// [`Interp::call_is_sync`] accepts can reach.
    pub(crate) fn invoke_sync(&self, cx: &mut ExecContext, name: &str, args: Vec<Value>, span: &Span) -> R<Value> {
        if self.cfg.ignored.contains(name) {
            return Err(cx.err(format!("'{name}' is not available in this environment"), span));
        }
        match name {
            // reading a FILE_LINES array, or PRINTF's format: an error at the call
            "PRINT" => return self.do_print(&args).map_err(|e| cx.at(e, span)),
            "PRINTF" => return self.do_printf(&args).map_err(|e| cx.at(e, span)),
            // FAIL/UNWRAP (spec v0.10.0) live at this dispatch level, not in the catalog: their
            // errors are raised at the call site
            "FAIL" => return Err(do_fail(cx, &args, span)),
            "UNWRAP" => return do_unwrap(cx, &args, span),
            // spec v0.39.0: end threads of the caller's multi block
            "STOP_THREAD" | "KILL_THREAD" => return self.do_stop_thread(cx, name, &args, span),
            // spec v0.45.0: the calling thread's progress
            "PROGRESS" => return self.do_progress(cx, args, span),
            _ => {}
        }
        if let Some(External::Pure(f)) = self.cfg.externals.get(name) {
            return Ok(call_external(name, f, args)?);
        }
        if matches!(self.builtins.kind_of(name), Some(Kind::Pure | Kind::Output)) {
            // a built-in's error carries the position of its call (spec v0.37.0)
            return self.builtins.invoke(name, args).map_err(|e| cx.at(e.into(), span));
        }
        Err(cx.err(format!("Unknown function '{name}'"), span))
    }

    /// Java `callUser` + `callUserInContext`: bind copies of the arguments to the parameters
    /// (missing ones are `{}`), run the body, `{}` without an explicit return. The result is the
    /// returned value itself (live); a call crossing into another module runs in that module's
    /// context — fresh frames and the module's globals — while the setup builders, the call
    /// stack and the debugger state stay shared (Java `ExecContext.forModule`), and returns a
    /// copy. A worker's thread function stopped by another thread runs its `onstop` block before
    /// the call ends (spec v0.39.0, boxed: [`Interp::run_on_stop`]). The end of a thread function
    /// is a stop point too (spec v0.40.0, Java `634443f`): a stop the thread asked for itself in
    /// its last statement or in its `return` ends it as stopped, its `onstop` block running in the
    /// scope the `return` left, and what it returned is dropped. Boxed, the rest in synchronous
    /// helpers: this is the recursion path's poll frame.
    pub(crate) fn call_user<'a>(&'a self, cx: &'a mut ExecContext, f: Arc<UserFunction>, args: Vec<Value>, span: &'a Span) -> BoxFut<'a, Value> {
        Box::pin(async move {
            let saved = self.enter_call(cx, &f, args, span)?;
            let mut r = self.exec_block(cx, &f.def.body).await;
            if saved.thread_function {
                // Java `stopPoint()` after the body or its `return`, before the frame is popped
                if matches!(r, Ok(()) | Err(Flow::Return(_))) {
                    if let Err(stop) = cx.coop.stop_point() {
                        r = Err(stop.into());
                    }
                }
                if let Err(Flow::ThreadStop(kind)) = &r {
                    // before the call ends: the frame is still there
                    r = Box::pin(self.run_on_stop(cx, &f, *kind)).await;
                }
            }
            self.leave_call(cx, &f, saved, r)
        })
    }

    /// Java `runOnStop` (spec v0.39.0): `STOP_THREAD` ended the worker whose thread function this
    /// call is. Its `onstop` block runs here, in the function's scope as the stop left it, and
    /// what it returns is the entry's value. `KILL_THREAD` runs no block, and ends one that runs;
    /// an error ends the block and is reported as a worker's (`[THREAD ERROR]`). Either way the
    /// block returned nothing, and the entry's value is the stop's message (spec v0.40.0). The
    /// block's end is a stop point as well (Java `634443f`): a `KILL_THREAD` the block asked for
    /// itself, in its last statement or in its `return`, ends it as killed, and what it returned
    /// is dropped. The name after `onstop`, if any, is a local set as the block starts:
    /// `{message}`. The worker then ends with the stop, unless the run was aborted meanwhile.
    async fn run_on_stop(&self, cx: &mut ExecContext, f: &UserFunction, kind: StopKind) -> R<()> {
        let stop = Err(Flow::ThreadStop(kind));
        let Some(handler) = f.on_stop().filter(|_| kind == StopKind::Stop) else {
            return stop;
        };
        if let Some(name) = &handler.name {
            // `onstop s do` names the stop (spec v0.40.0): a local, as a loop variable is
            let message = cx.slot.as_ref().and_then(|s| s.stop_message()).unwrap_or_else(|| "Stopped".to_string());
            let mut info = Obj::with_capacity(1);
            info.insert("message", Value::from(message));
            put(cx.current_scope_mut(), &name.name, Value::object(info));
        }
        let value = match self.exec_block(cx, &handler.body).await {
            // Java `stopPoint()` after the block's body or its `return`: a KILL_THREAD the block
            // asked for itself raises here, and what the block returned is dropped
            Ok(()) => {
                let _killed = cx.coop.stop_point();
                None
            }
            Err(Flow::Return(v)) => cx.coop.stop_point().ok().map(|()| v),
            // unreachable: a break or continue without a loop in the block is refused at load
            Err(Flow::Break | Flow::Continue) => None,
            // KILL_THREAD ended the block
            Err(Flow::ThreadStop(_)) => None,
            Err(Flow::Error(e)) => {
                self.err_line(&format!("[THREAD ERROR] {}", e.positioned()));
                None
            }
            Err(f @ (Flow::Abort | Flow::DebugQuit)) => return Err(f),
        };
        if let Some(slot) = &cx.slot {
            slot.set_stop_value(value);
        }
        stop
    }

    /// The synchronous half of a call before the body: arity, the depth guard, the module
    /// switch, the frame, the debugger's call stack.
    fn enter_call(&self, cx: &mut ExecContext, f: &Arc<UserFunction>, args: Vec<Value>, span: &Span) -> R<CallFrame> {
        if args.len() > f.params.len() {
            return Err(cx.err(
                format!(
                    "Function '{}' expects {} argument(s), but {} were provided",
                    f.name,
                    f.params.len(),
                    args.len()
                ),
                span,
            ));
        }
        // Java `MAX_CALL_DEPTH` (0.47.0): the call that would nest deeper than the limit fails.
        // The same error — naming the depth reached — when the native stack runs out first: on
        // the engine's dedicated thread, or within a poll's stack budget (on by default on
        // wasm32), the stack actually left is checked too (Java overflows its stack there).
        if cx.call_depth >= self.cfg.max_call_depth || super::stack::near_limit() {
            return Err(cx.err(
                format!(
                    "Function calls exceeded maximum depth ({}). Check for a function that calls itself without end.",
                    cx.call_depth
                ),
                span,
            ));
        }
        // the frame: a copy of each argument, after all of them were evaluated (Java copies when
        // it builds the frame, so an argument changed in place by a later one is copied changed)
        let mut frame = Obj::with_capacity(f.params.len());
        let mut args = args.into_iter();
        for p in &f.params {
            let arg = match args.next() {
                Some(a) => a.into_copy()?,
                None => Value::empty_object(),
            };
            super::context::put(&mut frame, p, arg);
        }
        let switched = if f.owned_by(cx.module_instance()) {
            None
        } else {
            let target = f.owner.as_ref().and_then(Weak::upgrade).map(|m| cx.module_ref(m));
            let frames = std::mem::take(&mut cx.frames);
            Some((frames, std::mem::replace(&mut cx.module, target)))
        };
        // Debugger :where (0.23.0): recorded while a handler is attached; the gate is captured
        // once so push/pop stay balanced even if the handler changes mid-call.
        let tracked = self.debug.attached();
        if tracked {
            cx.call_stack.push(DebugCallSite {
                function: f.name.clone(),
                source_id: span.source_id().to_string(),
                line: span.line,
                column: span.col,
            });
        }
        // A worker's first script call is its thread's function: its `onstop` block belongs to it
        // (spec v0.39.0).
        let thread_function = cx.slot.as_ref().is_some_and(|s| s.claim_entry());
        cx.frames.push(frame);
        cx.calls += 1;
        cx.call_depth += 1;
        Ok(CallFrame { switched, tracked, thread_function })
    }

    /// The synchronous half of a call after the body: pop, the result, restore.
    fn leave_call(&self, cx: &mut ExecContext, f: &UserFunction, saved: CallFrame, r: R<()>) -> R<Value> {
        cx.call_depth -= 1;
        cx.calls -= 1;
        cx.frames.pop(); // error unwinding skips the step-return record below
        if saved.tracked {
            cx.call_stack.pop();
        }
        let result = match r {
            Ok(()) => Ok(Value::empty_object()),
            Err(Flow::Return(v)) => Ok(v),
            Err(e) => Err(e),
        };
        // After the pop and still in the callee's context (Java records inside the
        // `ScopedValue.where(CTX, forModule(owner))` of a cross-module call): the depth is the
        // caller's for a same-module call, and that of the module's fresh frames (none left)
        // for a call into another module.
        if let Ok(value) = &result {
            self.record_step_return(cx, &f.name, value);
        }
        match saved.switched {
            None => result,
            Some((frames, module)) => {
                cx.frames = frames;
                cx.module = module;
                // Java `callUser`: a cross-module call returns a copy
                result?.into_copy().map_err(Flow::from)
            }
        }
    }

    /// Java `doPrint`: one line, the values as displayed with a space between them — a line no
    /// longer than a string can be (`String is too long: …`, where Java fails with
    /// `OutOfMemoryError`).
    fn do_print(&self, args: &[Value]) -> R<Value> {
        let mut line = PlainBuf::new();
        for (i, a) in args.iter().enumerate() {
            if i > 0 {
                line.push(' ');
            }
            format::display_into(a, &mut line)?;
        }
        self.out_line(&line.into_string()?);
        Ok(Value::empty_object())
    }

    /// Java `doPrintf` (spec v0.30.0): one line, `PRINT(FORMAT(format, values...))`. It is
    /// dispatched here only because it writes to the output sink; its errors are `FORMAT`'s under
    /// the `PRINTF` name.
    fn do_printf(&self, args: &[Value]) -> R<Value> {
        self.out_line(crate::builtin::format("PRINTF", args)?.as_str());
        Ok(Value::empty_object())
    }

    /// Java `doSleep`: a cooperative pause that releases the baton. The messages are the
    /// JavaScript runtime's (spec v0.36.0); a negative duration slept 0 before.
    async fn do_sleep(&self, cx: &mut ExecContext, args: &[Value], span: &Span) -> R<Value> {
        let Some(ms) = args.first().and_then(Value::as_f64) else {
            return Err(cx.err("SLEEP() requires a number argument", span));
        };
        if ms < 0.0 {
            return Err(cx.err("SLEEP() duration cannot be negative", span));
        }
        cx.coop.sleep(ms as i64).await?; // Java `(long) double`: truncating, saturating
        Ok(Value::empty_object())
    }
}

/// A host-completed external: its arguments materialized on the baton, its future started.
fn start_future_external(f: &AsyncExternalFn, args: Vec<Value>) -> Result<crate::coop::HostFuture<Result<Value, String>>, TeeError> {
    let mut isolated = Vec::with_capacity(args.len());
    for a in &args {
        isolated.push(a.materialize()?);
    }
    Ok(f(isolated))
}

/// Java `doFail`: raise a runtime error at the call site.
fn do_fail(cx: &ExecContext, args: &[Value], span: &Span) -> Flow {
    if args.len() != 1 {
        return cx.err("FAIL() requires a message argument", span);
    }
    match display(&args[0]) {
        Ok(msg) => cx.err(msg, span), // a non-string is coerced like TO_STRING
        Err(e) => Flow::from(e),
    }
}

/// Java `doUnwrap`: the value of an ok genuine Result; an error/running Result escalates like
/// `FAIL` with `TO_STRING(res.value)` (prefixed `message: ` when given).
fn do_unwrap(cx: &ExecContext, args: &[Value], span: &Span) -> R<Value> {
    if args.is_empty() || args.len() > 2 {
        return Err(cx.err("UNWRAP() requires (result, [message])", span));
    }
    let res = match &args[0] {
        Value::Object(o) if o.is_result() => o,
        _ => return Err(cx.err("UNWRAP() requires a Result", span)),
    };
    // the value itself, live (Java `res.get("value")`)
    let value = res.get("value").unwrap_or(Value::Null);
    if matches!(res.get("ok"), Some(Value::Bool(true))) {
        return Ok(value);
    }
    let value = display(&value)?;
    let msg = match args.get(1) {
        Some(m) => format!("{}: {value}", display(m)?),
        None => value,
    };
    Err(cx.err(msg, span))
}

/// Java `callExternal`: the host gets materialized copies (a `FILE_LINES` array read in full —
/// a read failure is the run's error, like Java's `materialize` outside the try); a copy of its
/// value becomes `Result.ok` (so the host cannot change script state through either), its
/// failure (or panic — Java's `RuntimeException`) `Result.error`, and so does a value holding
/// Infinity or NaN (spec v0.36.0).
fn call_external(name: &str, f: &ExternalFn, args: Vec<Value>) -> Result<Value, TeeError> {
    let mut isolated = Vec::with_capacity(args.len());
    for a in &args {
        isolated.push(a.materialize()?);
    }
    drop(args);
    #[cfg(not(target_arch = "wasm32"))]
    let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(isolated))) {
        Ok(r) => r,
        Err(panic) => Err(super::core::panic_message(panic.as_ref())),
    };
    #[cfg(target_arch = "wasm32")]
    let outcome = f(isolated);
    external_result(name, outcome)
}

/// An external's outcome as its Result: `Result.ok` of the adopted value ([`adopt`]),
/// `Result.error` of its failure or of the message naming an Infinity or NaN it returned.
fn external_result(name: &str, outcome: Result<Value, String>) -> Result<Value, TeeError> {
    Ok(match outcome {
        Ok(v) => match adopt(v, &format!("{name}() result"))? {
            Adopted::Value(v) => result::ok(v),
            Adopted::NonFinite(message) => result::error(&message),
        },
        Err(m) => result::error(&m),
    })
}
