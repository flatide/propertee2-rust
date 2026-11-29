//! Expressions (Java `Interpreter.eval`, `evalAtom`, `additive`, `multiplicative`, `numeric`,
//! `negate`, `comparison`, `logical`, `condition`, `notOp`, `lookupVar`, `lookupGlobal`,
//! `readMember`, `objectKey`, `arrayIndex`, `evalObject`, `evalArray`, `parseIntLiteral`).
//!
//! Two evaluators share every operation: [`Interp::eval_sync`] for expressions that provably
//! cannot suspend (no user/module call, no SLEEP, no external or catalog builtin that releases
//! the baton — [`Interp::is_sync`]), and the boxed [`Interp::eval_async`] for the rest, which
//! awaits only where a child may suspend. Both walk the tree in Java's evaluation order and raise
//! Java's errors at the same nodes, so which one runs is unobservable. The classification uses
//! only the run's fixed configuration: a reserved (ALL-CAPS) name can never be a script function
//! (spec v0.12.0), so its dispatch is known statically; any other name may be one and is async.

use super::context::{pos, ExecContext};
use super::{BoxFut, Flow, Interp, R};
use crate::ast::{Access, BinOp, Expr, ExprKind, ObjKey, Span};
use crate::value::format::{self, display, values_equal};
use crate::value::text::{fits, TextBuf, MAX_UNITS};
use crate::value::{fits_integer, literal_out_of_range, ranges, Obj, Str, Text, Value, INTEGER_OVERFLOW, NUMBER_OVERFLOW};
use std::borrow::Cow;

/// Evaluate a child expression inside an `async` body: synchronously when it cannot suspend,
/// else through the boxed async evaluator (one boxed future per suspending subtree).
macro_rules! ev {
    ($self:ident, $cx:ident, $e:expr) => {
        $self.eval_fut($cx, $e).await?
    };
}
pub(crate) use ev;

/// A step of the tree walk that may already be done: computed at once (it could not suspend —
/// no allocation), or the boxed async evaluation. Awaiting one of these instead of branching
/// keeps the poll frames of the recursion path small (debug builds give every temporary of an
/// async body its own stack slot).
pub(crate) enum Ready<'a, T> {
    Done(Option<R<T>>),
    Boxed(BoxFut<'a, T>),
}

// Never pin-projected: the ready value is moved out by value, the boxed future is pinned already.
impl<T> Unpin for Ready<'_, T> {}

impl<T> std::future::Future for Ready<'_, T> {
    type Output = R<T>;

    fn poll(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<R<T>> {
        match self.get_mut() {
            Ready::Done(v) => std::task::Poll::Ready(v.take().unwrap_or_else(|| Err(Flow::internal("a finished step was polled again")))),
            Ready::Boxed(f) => f.as_mut().poll(cx),
        }
    }
}

impl Interp {
    /// Can `e` be evaluated without suspending (see the module docs)?
    pub(crate) fn is_sync(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Int(_)
            | ExprKind::Decimal(_)
            | ExprKind::Str(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::Var(_)
            | ExprKind::Global(_) => true,
            ExprKind::Call(c) => c.alias.is_none() && self.call_is_sync(&c.name.name) && c.args.iter().all(|a| self.is_sync(a)),
            ExprKind::Object(entries) => entries.iter().all(|en| self.is_sync(&en.value)),
            ExprKind::List(items) => items.iter().all(|i| self.is_sync(i)),
            ExprKind::Range { start, end, step } => {
                self.is_sync(start) && self.is_sync(end) && step.as_deref().is_none_or(|s| self.is_sync(s))
            }
            ExprKind::Paren(x) | ExprKind::Neg(x) | ExprKind::Not(x) => self.is_sync(x),
            ExprKind::Member { base, access } => self.is_sync(base) && self.access_is_sync(access),
            ExprKind::Binary { left, right, .. } => self.is_sync(left) && self.is_sync(right),
            ExprKind::And(l, r) | ExprKind::Or(l, r) => self.is_sync(l) && self.is_sync(r),
        }
    }

    pub(crate) fn access_is_sync(&self, a: &Access) -> bool {
        match a {
            Access::Eval { expr, .. } => self.is_sync(expr),
            _ => true,
        }
    }

    /// Java `eval` for an expression of any kind.
    pub(crate) async fn eval(&self, cx: &mut ExecContext, e: &Expr) -> R<Value> {
        Ok(ev!(self, cx, e))
    }

    /// [`Interp::eval_sync`] at once when `e` cannot suspend, else [`Interp::eval_async`].
    pub(crate) fn eval_fut<'a>(&'a self, cx: &'a mut ExecContext, e: &'a Expr) -> Ready<'a, Value> {
        if self.is_sync(e) {
            Ready::Done(Some(self.eval_sync(cx, e)))
        } else {
            Ready::Boxed(self.eval_async(cx, e))
        }
    }

    /// Java `eval` for an expression [`Interp::is_sync`] accepted (each composite kind in its own
    /// small function: deeply nested expressions recurse here).
    pub(crate) fn eval_sync(&self, cx: &mut ExecContext, e: &Expr) -> R<Value> {
        match &e.kind {
            ExprKind::Int(digits) => int_literal(cx, digits, &e.span).map(Value::Int),
            ExprKind::Decimal(d) => Ok(Value::Dec(*d)),
            ExprKind::Str(s) => Ok(Value::from(s.as_str())),
            ExprKind::Bool(b) => Ok(Value::Bool(*b)),
            ExprKind::Null => Ok(Value::Null),
            ExprKind::Var(name) => self.lookup_var(cx, name, &e.span),
            ExprKind::Global(name) => self.lookup_global(cx, name, &e.span),
            ExprKind::Paren(x) => self.eval_sync(cx, x),
            ExprKind::Binary { op, left, right } => self.binary_sync(cx, *op, left, right, &e.span),
            ExprKind::Call(c) => self.call_sync(cx, c),
            ExprKind::Member { base, access } => self.member_sync(cx, base, access, &e.span),
            ExprKind::Neg(x) => self.unary_sync(cx, false, x, &e.span),
            ExprKind::Not(x) => self.unary_sync(cx, true, x, &e.span),
            ExprKind::And(l, r) => self.logic_sync(cx, true, l, r, &e.span),
            ExprKind::Or(l, r) => self.logic_sync(cx, false, l, r, &e.span),
            ExprKind::Object(_) | ExprKind::List(_) | ExprKind::Range { .. } => self.literal_sync(cx, e),
        }
    }

    fn binary_sync(&self, cx: &mut ExecContext, op: BinOp, left: &Expr, right: &Expr, span: &Span) -> R<Value> {
        let l = self.eval_sync(cx, left)?;
        let r = self.eval_sync(cx, right)?;
        binary(cx, op, &l, &r, span)
    }

    fn call_sync(&self, cx: &mut ExecContext, c: &crate::ast::Call) -> R<Value> {
        let mut args = Vec::with_capacity(c.args.len());
        for a in &c.args {
            args.push(self.eval_sync(cx, a)?);
        }
        self.invoke_sync(cx, &c.name.name, args, &c.span)
    }

    fn member_sync(&self, cx: &mut ExecContext, base: &Expr, access: &Access, span: &Span) -> R<Value> {
        let b = self.eval_sync(cx, base)?;
        let raw = self.access_raw_sync(cx, access)?;
        self.read_member(cx, &b, access, raw.as_ref(), span)
    }

    fn unary_sync(&self, cx: &mut ExecContext, not: bool, x: &Expr, span: &Span) -> R<Value> {
        let v = self.eval_sync(cx, x)?;
        if not {
            not_op(cx, &v, span)
        } else {
            negate(cx, &v, span)
        }
    }

    fn logic_sync(&self, cx: &mut ExecContext, and: bool, l: &Expr, r: &Expr, span: &Span) -> R<Value> {
        let name = if and { "AND" } else { "OR" };
        let lv = self.eval_sync(cx, l)?;
        let lb = logical_operand(cx, name, &lv, span)?;
        if lb != and {
            return Ok(Value::Bool(lb));
        }
        let rv = self.eval_sync(cx, r)?;
        Ok(Value::Bool(logical_operand(cx, name, &rv, span)?))
    }

    /// Java `evalObject` / `evalArray`.
    fn literal_sync(&self, cx: &mut ExecContext, e: &Expr) -> R<Value> {
        match &e.kind {
            ExprKind::Object(entries) => {
                let mut obj = Obj::with_capacity(entries.len());
                for en in entries {
                    let key = self.obj_key_text(cx, &en.key)?;
                    let v = self.eval_sync(cx, &en.value)?;
                    obj.insert(key, v);
                }
                Ok(Value::object(obj))
            }
            ExprKind::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for i in items {
                    out.push(self.eval_sync(cx, i)?);
                }
                Ok(Value::array(out))
            }
            ExprKind::Range { start, end, step } => {
                // Java evaluates the step first, then the bounds
                let st = match step {
                    Some(s) => Some(self.eval_sync(cx, s)?),
                    None => None,
                };
                let a = self.eval_sync(cx, start)?;
                let b = self.eval_sync(cx, end)?;
                Ok(ranges::build(&a, &b, st.as_ref(), pos(e.span.line), pos(e.span.col))?)
            }
            _ => self.eval_sync(cx, e),
        }
    }

    /// Java `eval` for an expression that may suspend: a non-async dispatcher returning the boxed
    /// future of the expression's kind. Each kind's `async fn` body stays tiny, because the native
    /// stack a nested user-function call costs is the sum of the poll frames on the recursion
    /// path, and a debug build gives every temporary of an async body its own stack slot.
    pub(crate) fn eval_async<'a>(&'a self, cx: &'a mut ExecContext, e: &'a Expr) -> BoxFut<'a, Value> {
        match &e.kind {
            ExprKind::Call(c) => self.eval_call(cx, c),
            ExprKind::Binary { op, left, right } => Box::pin(self.eval_binary(cx, *op, left, right, &e.span)),
            ExprKind::Member { base, access } => Box::pin(self.eval_member(cx, base, access, &e.span)),
            ExprKind::Neg(x) => Box::pin(self.eval_unary(cx, false, x, &e.span)),
            ExprKind::Not(x) => Box::pin(self.eval_unary(cx, true, x, &e.span)),
            ExprKind::And(l, r) => Box::pin(self.eval_logic(cx, true, l, r, &e.span)),
            ExprKind::Or(l, r) => Box::pin(self.eval_logic(cx, false, l, r, &e.span)),
            ExprKind::Paren(x) if !self.is_sync(x) => self.eval_async(cx, x),
            ExprKind::Object(entries) => Box::pin(self.eval_object(cx, entries)),
            ExprKind::List(items) => Box::pin(self.eval_list(cx, items)),
            ExprKind::Range { start, end, step } => Box::pin(self.eval_range(cx, start, end, step.as_deref(), &e.span)),
            // leaves never suspend
            _ => Box::pin(std::future::ready(self.eval_sync(cx, e))),
        }
    }

    async fn eval_binary(&self, cx: &mut ExecContext, op: BinOp, left: &Expr, right: &Expr, span: &Span) -> R<Value> {
        let l = ev!(self, cx, left);
        let r = ev!(self, cx, right);
        binary(cx, op, &l, &r, span)
    }

    async fn eval_member(&self, cx: &mut ExecContext, base: &Expr, access: &Access, span: &Span) -> R<Value> {
        let b = ev!(self, cx, base);
        let raw = self.access_raw(cx, access).await?;
        self.read_member(cx, &b, access, raw.as_ref(), span)
    }

    async fn eval_unary(&self, cx: &mut ExecContext, not: bool, x: &Expr, span: &Span) -> R<Value> {
        let v = ev!(self, cx, x);
        if not {
            not_op(cx, &v, span)
        } else {
            negate(cx, &v, span)
        }
    }

    /// Java `logical`: short-circuit `and` / `or` (spec v0.7.0).
    async fn eval_logic(&self, cx: &mut ExecContext, and: bool, l: &Expr, r: &Expr, span: &Span) -> R<Value> {
        let name = if and { "AND" } else { "OR" };
        let lv = ev!(self, cx, l);
        let lb = logical_operand(cx, name, &lv, span)?;
        if lb != and {
            return Ok(Value::Bool(lb));
        }
        let rv = ev!(self, cx, r);
        Ok(Value::Bool(logical_operand(cx, name, &rv, span)?))
    }

    /// Java `evalObject`: each key, then its value.
    async fn eval_object(&self, cx: &mut ExecContext, entries: &[crate::ast::ObjEntry]) -> R<Value> {
        let mut obj = Obj::with_capacity(entries.len());
        for en in entries {
            let key = self.obj_key_text(cx, &en.key)?;
            let v = ev!(self, cx, &en.value);
            put_entry(&mut obj, key, v);
        }
        Ok(new_object(obj))
    }

    async fn eval_list(&self, cx: &mut ExecContext, items: &[Expr]) -> R<Value> {
        let mut out = Vec::with_capacity(items.len());
        for i in items {
            out.push(ev!(self, cx, i));
        }
        Ok(new_array(out))
    }

    /// Java `evalArray` for a range: the step first, then the bounds.
    async fn eval_range(&self, cx: &mut ExecContext, start: &Expr, end: &Expr, step: Option<&Expr>, span: &Span) -> R<Value> {
        let st = match step {
            Some(s) => Some(ev!(self, cx, s)),
            None => None,
        };
        let a = ev!(self, cx, start);
        let b = ev!(self, cx, end);
        Ok(ranges::build(&a, &b, st.as_ref(), pos(span.line), pos(span.col))?)
    }

    /// Java `condition`: an `if`/`loop` condition must be a boolean (spec v0.7.0).
    pub(crate) async fn condition(&self, cx: &mut ExecContext, e: &Expr) -> R<bool> {
        match ev!(self, cx, e) {
            Value::Bool(b) => Ok(b),
            v => Err(cx.err(format!("Condition requires a boolean value. Got {}", v.type_name()), &e.span)),
        }
    }

    // ---- variables ---------------------------------------------------------------------------

    /// Java `lookupVar`: inside a function the active frames, innermost first (dynamic scope) —
    /// never the globals; at top level the globals view, then the built-in properties.
    pub(crate) fn lookup_var(&self, cx: &ExecContext, name: &str, span: &Span) -> R<Value> {
        if !cx.frames.is_empty() {
            for f in cx.frames.iter().rev() {
                if let Some(v) = f.get(name) {
                    return Ok(v.clone());
                }
            }
            return Err(cx.err(
                format!("Variable '{name}' is not defined in local scope. Use ::{name} to access the global variable."),
                span,
            ));
        }
        if let Some(v) = cx.globals_view().get(name) {
            return Ok(v.clone());
        }
        if let Some(v) = self.props.get(name) {
            return Ok(v.clone());
        }
        Err(cx.err(format!("Variable '{name}' is not defined"), span))
    }

    /// Java `lookupGlobal` (`::name`): the globals view (a snapshot in workers), then the
    /// built-in properties.
    pub(crate) fn lookup_global(&self, cx: &ExecContext, name: &str, span: &Span) -> R<Value> {
        if let Some(v) = cx.globals_view().get(name) {
            return Ok(v.clone());
        }
        if let Some(v) = self.props.get(name) {
            return Ok(v.clone());
        }
        Err(cx.err(format!("Variable '{name}' is not defined"), span))
    }

    // ---- member access -----------------------------------------------------------------------

    /// The value a dynamic access evaluates to (`$name`, `$::name`, `$(expr)`); `None` for the
    /// static forms (`.name`, `.1`, `."key"`).
    pub(crate) async fn access_raw(&self, cx: &mut ExecContext, a: &Access) -> R<Option<Value>> {
        Ok(match a {
            Access::Eval { expr, .. } => Some(ev!(self, cx, expr)),
            Access::Var { global, name, span } => Some(self.var_eval(cx, *global, &name.name, span)?),
            _ => None,
        })
    }

    pub(crate) fn access_raw_sync(&self, cx: &mut ExecContext, a: &Access) -> R<Option<Value>> {
        Ok(match a {
            Access::Eval { expr, .. } => Some(self.eval_sync(cx, expr)?),
            Access::Var { global, name, span } => Some(self.var_eval(cx, *global, &name.name, span)?),
            _ => None,
        })
    }

    /// Java `evalVarEval`.
    fn var_eval(&self, cx: &ExecContext, global: bool, name: &str, span: &Span) -> R<Value> {
        if global {
            self.lookup_global(cx, name, span)
        } else {
            self.lookup_var(cx, name, span)
        }
    }

    /// Java `objectKey(access)` given the access's evaluated value (`raw`).
    pub(crate) fn object_key<'a>(&self, cx: &ExecContext, a: &'a Access, raw: Option<&Value>) -> R<Cow<'a, str>> {
        Ok(match a {
            Access::Static(id) => Cow::Borrowed(id.name.as_str()),
            Access::Key { value, .. } => Cow::Borrowed(value.as_str()),
            Access::Index(lit) => Cow::Owned(int_literal(cx, &lit.digits, &lit.span)?.to_string()),
            Access::Var { .. } | Access::Eval { .. } => match raw {
                Some(v) => Cow::Owned(display(v)?),
                None => Cow::Borrowed(""),
            },
        })
    }

    /// Java `arrayIndex(access, ctx, what)`: the index of an array or a string (`what`) — a
    /// literal, or a dynamic access evaluating to a whole number (spec v0.34.0: a fraction is an
    /// error, not cut toward zero); anything else fails at `ctx`. A whole number too large for
    /// Java's `int` saturates, and is then out of bounds.
    pub(crate) fn array_index(&self, cx: &ExecContext, a: &Access, raw: Option<&Value>, ctx: &Span, what: &str) -> R<i32> {
        match a {
            Access::Index(lit) => Ok(i32::try_from(int_literal(cx, &lit.digits, &lit.span)?).unwrap_or(i32::MAX)),
            Access::Var { .. } | Access::Eval { .. } => match raw.and_then(Value::as_f64) {
                Some(d) if d != d.floor() || d.is_infinite() => Err(cx.err(format!("{what} index must be an integer"), ctx)),
                Some(d) => Ok(d as i32), // Java `(int) d`: saturating
                None => Err(cx.err(format!("{what} index must be a number"), ctx)),
            },
            _ => Err(cx.err(format!("{what} index must be a number"), ctx)),
        }
    }

    /// Java `readMember(base, access, memberCtx)`: the key (already evaluated: `raw`) applied to
    /// the live container — so a key whose evaluation changed the container in place sees the
    /// change — and the member itself, live (an alias). An error without a position — reading a
    /// `FILE_LINES` array — fails at the access (spec v0.37.0).
    #[inline(never)] // see `new_array`
    pub(crate) fn read_member(&self, cx: &ExecContext, base: &Value, a: &Access, raw: Option<&Value>, span: &Span) -> R<Value> {
        self.read_member_of(cx, base, a, raw, span).map_err(|e| cx.at(e, span))
    }

    /// Java `readMemberOf`.
    fn read_member_of(&self, cx: &ExecContext, base: &Value, a: &Access, raw: Option<&Value>, span: &Span) -> R<Value> {
        match base {
            Value::Object(o) => {
                let key = self.object_key(cx, a, raw)?;
                match o.get(&key) {
                    Some(v) => Ok(v),
                    None => Err(cx.err(format!("Property '{key}' does not exist"), span)),
                }
            }
            Value::Array(arr) => {
                let idx = self.array_index(cx, a, raw, span, "Array")?;
                // Java: `list.size()` (a FILE_LINES array is counted), then `list.get` (loaded)
                let mut g = arr.lock();
                let len = g.len()?;
                if idx < 1 || idx as usize > len {
                    return Err(cx.err("Array index out of bounds", span));
                }
                match g.load()?.get(idx as usize - 1) {
                    Some(v) => Ok(v.clone()),
                    None => Err(cx.err("Array index out of bounds", span)),
                }
            }
            Value::Str(s) => {
                let idx = self.array_index(cx, a, raw, span, "String")?;
                match string_char(s, idx) {
                    Some(c) => Ok(c),
                    None => Err(cx.err("String index out of bounds", span)),
                }
            }
            _ => {
                let key = self.object_key(cx, a, raw)?;
                Err(cx.err(format!("Property '{key}' does not exist"), span))
            }
        }
    }

    /// Java `objectKeyText`: an object-literal key (`{007: x}` has key `"7"`).
    #[inline(never)] // see `new_array`
    pub(crate) fn obj_key_text(&self, cx: &ExecContext, k: &ObjKey) -> R<Str> {
        Ok(match k {
            ObjKey::Str { value, .. } => Str::from(value.as_str()),
            ObjKey::Int(lit) => Str::from(int_literal(cx, &lit.digits, &lit.span)?.to_string()),
        })
    }
}

/// A new array, made out of line. Inlined, building the container enlarges the poll frame of
/// the async body that builds it: on wasm32 a frame on V8's own stack, which the stack budget does
/// not measure (it measures the shadow stack in linear memory), so every level of nesting would
/// eat into the budget's margin (`web/test/depth-probe.mjs`: a call in 129 nested array literals).
#[inline(never)]
fn new_array(items: Vec<Value>) -> Value {
    Value::array(items)
}

/// A new object, made out of line (see [`new_array`]).
#[inline(never)]
fn new_object(obj: Obj) -> Value {
    Value::object(obj)
}

/// An object literal's entry, stored out of line (see [`new_array`]).
#[inline(never)]
fn put_entry(obj: &mut Obj, key: Str, v: Value) {
    obj.insert(key, v);
}

/// Java `parseIntLiteral`: integer literals must fit the integer range (spec v0.13.0, v0.33.0);
/// tokens are unsigned digits.
pub(crate) fn int_literal(cx: &ExecContext, digits: &str, span: &Span) -> R<i64> {
    match digits.parse::<i64>() {
        Ok(v) if fits_integer(v) => Ok(v),
        _ => Err(cx.err(literal_out_of_range(digits), span)),
    }
}

/// A string's `idx`-th UTF-16 unit (1-based) as a one-unit string (Java `charAt`: O(1) for ASCII
/// text, and never a scan of the whole string — see [`Text`]); half of a pair when the unit is one.
pub(crate) fn string_char(s: &Text, idx: i32) -> Option<Value> {
    if idx < 1 {
        return None;
    }
    s.unit_at((idx - 1) as usize).map(Value::Str)
}

/// Java `additive` / `multiplicative` / `comparison` on evaluated operands.
pub(crate) fn binary(cx: &ExecContext, op: BinOp, l: &Value, r: &Value, span: &Span) -> R<Value> {
    match op {
        BinOp::Add => {
            if matches!(l, Value::Str(_)) || matches!(r, Value::Str(_)) {
                return concat(l, r).map(Value::Str).map_err(|e| cx.at(e, span));
            }
            if l.is_number() && r.is_number() {
                return numeric(cx, l, r, op, span);
            }
            Err(cx.err(
                format!("Addition requires numeric or string operands. Got {} + {}", l.type_name(), r.type_name()),
                span,
            ))
        }
        BinOp::Sub | BinOp::Mul => {
            require_numbers(cx, op, l, r, span)?;
            numeric(cx, l, r, op, span)
        }
        BinOp::Div => {
            require_numbers(cx, op, l, r, span)?;
            let (a, b) = (l.as_f64().unwrap_or(0.0), r.as_f64().unwrap_or(0.0));
            if b == 0.0 {
                return Err(cx.err("Division by zero", span));
            }
            finite(cx, a / b, span) // always a decimal
        }
        BinOp::Mod => {
            require_numbers(cx, op, l, r, span)?;
            if r.as_f64() == Some(0.0) {
                return Err(cx.err("Division by zero", span));
            }
            numeric(cx, l, r, op, span)
        }
        BinOp::Eq => Ok(Value::Bool(values_equal(l, r)?)),
        BinOp::Ne => Ok(Value::Bool(!values_equal(l, r)?)),
        BinOp::Gt | BinOp::Lt | BinOp::Ge | BinOp::Le => {
            let (Some(a), Some(b)) = (l.as_f64(), r.as_f64()) else {
                return Err(cx.err(
                    format!(
                        "Relational operator '{}' requires number operands. Got {} and {}",
                        op.text(),
                        l.type_name(),
                        r.type_name()
                    ),
                    span,
                ));
            };
            Ok(Value::Bool(match op {
                BinOp::Gt => a > b,
                BinOp::Lt => a < b,
                BinOp::Ge => a >= b,
                _ => a <= b,
            }))
        }
    }
}

/// String concatenation (`+` with a string operand): the display forms joined, exactly (halves of
/// a pair that meet make the character again). The unit counts of string operands add up; only
/// another operand's display is counted. A result longer than a string can be is the error
/// `String is too long: …`, found before anything is made when neither operand is a container
/// (Java's `StringConcatHelper` measures first too, and fails with `OutOfMemoryError`); a
/// container's display is measured as it is written (Java's `StringBuilder` fails at the append
/// that passes the limit).
fn concat(l: &Value, r: &Value) -> R<Text> {
    if let (Value::Str(a), Value::Str(b)) = (l, r) {
        return Ok(a.concat(b)?);
    }
    // a string's bytes; a scalar's display at most (`-1.7976931348623157e+308`)
    let known = |v: &Value| match v {
        Value::Str(s) => s.len(),
        Value::Object(_) | Value::Array(_) => 0,
        _ => 24,
    };
    let bytes = known(l) + known(r);
    if bytes > MAX_UNITS {
        // a unit takes a byte at least: only so many bytes can be too many units — counted then,
        // a scalar's display made (a container's is measured as it is written)
        let units = |v: &Value| if v.is_container() { Ok(0) } else { format::display_text(v).map(|t| t.len_utf16()) };
        fits(units(l)? + units(r)?)?;
    }
    let mut s = TextBuf::with_capacity(bytes);
    for v in [l, r] {
        format::display_into(v, &mut s)?;
    }
    Ok(s.finish()?)
}

/// Java `requireNumbers`.
fn require_numbers(cx: &ExecContext, op: BinOp, l: &Value, r: &Value, span: &Span) -> R<()> {
    if !l.is_number() || !r.is_number() {
        return Err(cx.err(format!("Arithmetic operator '{}' requires numeric operands", op.text()), span));
    }
    Ok(())
}

/// Java `numeric`: both integers → an integer that must stay in the integer range ±(2^53 − 1)
/// (spec v0.13.0, v0.33.0: overflow is a loud error, never a wrap), otherwise a decimal, which
/// must be finite (spec v0.36.0).
fn numeric(cx: &ExecContext, l: &Value, r: &Value, op: BinOp, span: &Span) -> R<Value> {
    if let (Value::Int(a), Value::Int(b)) = (l, r) {
        let v = match op {
            BinOp::Add => a.checked_add(*b),
            BinOp::Sub => a.checked_sub(*b),
            BinOp::Mul => a.checked_mul(*b),
            _ => Some(a.wrapping_rem(*b)), // `%`: cannot overflow
        };
        return match v {
            Some(v) if fits_integer(v) => Ok(Value::Int(v)),
            _ => Err(cx.err(INTEGER_OVERFLOW, span)),
        };
    }
    let (a, b) = (l.as_f64().unwrap_or(0.0), r.as_f64().unwrap_or(0.0));
    finite(
        cx,
        match op {
            BinOp::Add => a + b,
            BinOp::Sub => a - b,
            BinOp::Mul => a * b,
            _ => a % b,
        },
        span,
    )
}

/// Java `finite`: a decimal result too large to represent is an error (spec v0.36.0), as an
/// integer one outside the range is: it used to be Infinity, and `Infinity - Infinity` NaN.
fn finite(cx: &ExecContext, d: f64, span: &Span) -> R<Value> {
    if d.is_finite() {
        Ok(Value::Dec(d))
    } else {
        Err(cx.err(NUMBER_OVERFLOW, span))
    }
}

/// Java `negate`: the integer range is symmetric, so an integer never overflows.
fn negate(cx: &ExecContext, v: &Value, span: &Span) -> R<Value> {
    match v {
        Value::Int(i) => i.checked_neg().map(Value::Int).ok_or_else(|| cx.err(INTEGER_OVERFLOW, span)),
        Value::Dec(d) => Ok(Value::Dec(-d)),
        _ => Err(cx.err(format!("Unary minus requires a numeric operand. Got {}", v.type_name()), span)),
    }
}

/// Java `notOp`.
fn not_op(cx: &ExecContext, v: &Value, span: &Span) -> R<Value> {
    match v {
        Value::Bool(b) => Ok(Value::Bool(!b)),
        _ => Err(cx.err(format!("Logical NOT requires a boolean operand. Got {}", v.type_name()), span)),
    }
}

/// Java `logicalOperand`: each operand of `and`/`or` must be a boolean (error at the operator
/// expression).
fn logical_operand(cx: &ExecContext, name: &str, v: &Value, span: &Span) -> R<bool> {
    match v {
        Value::Bool(b) => Ok(*b),
        _ => Err(cx.err(format!("Logical {name} requires boolean operands. Got {}", v.type_name()), span)),
    }
}
