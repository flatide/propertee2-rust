//! Loops that go over their collection where it is ([`LiveLoop`]).
//!
//! A loop goes over a deep copy of its collection, taken when it starts (spec v0.48.0). Most loops
//! change nothing in it, and many end early, so the copy is made as it is needed: a loop over a
//! collection that a variable holds copies each element when its turn comes, and an assignment
//! about to change an element still to come has the loop copy that one first
//! ([`Interp::keep_for_loops`]). A script cannot tell this from the copy taken at the start, which
//! is what Java makes.
//!
//! The collection carries no mark: the loops a logical thread is in are listed in its own
//! [`ExecContext::loops`]. So nothing is shared between threads, two loops over one collection do
//! not know of each other, and a loop left in any way leaves nothing behind. A thread need not look
//! at the loops of another, because it cannot write what they go over: `multi` workers and the
//! monitor have copies of the globals and of their arguments.
//!
//! It rests on this: whatever writes into the collection comes through it, by an assignment
//! (`interp/exec.rs`), the only thing that changes a stored container in place. That holds because
//! every store copies, so a stored container is held in one place. Where it does not hold,
//! [`Interp::goes_in_place`] says so and the loop takes its whole copy at the start:
//!
//! - what is not read from a variable: a literal, a function's or a builtin's value, whose elements
//!   may be another container's (`SLICE`, `VALUES`);
//! - a `FILE_LINES` array: streamed, or once read copied shallowly, as in Java;
//! - after any `FILE_LINES` array holding objects or arrays has been copied: that copy is shallow,
//!   so its elements are held in two places ([`value::shared_copies`]);
//! - when the host may hold containers of the script ([`Interp::note_host_holds`]).

use super::context::ExecContext;
use super::{Interp, R};
use crate::ast::{Access, Expr, ExprKind, Span};
use crate::value::{self, Value};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

/// A loop going over a collection where it is.
pub(crate) struct LiveLoop {
    coll: Value,
    /// The elements it goes over: those the collection had at the start. Nothing takes one out of
    /// a stored container, and an entry added to an object comes after them.
    len: usize,
    /// The element whose turn is next (0-based).
    next: usize,
    /// When the loop started, for a `FILE_LINES` array among the elements ([`value::moment`]).
    started: u64,
    /// Copies of elements still to come, made before a write changed them.
    kept: BTreeMap<usize, Value>,
}

impl LiveLoop {
    /// A loop over `coll`, an array in memory or an object.
    fn over(coll: Value) -> R<LiveLoop> {
        let len = match &coll {
            Value::Array(a) => a.len()?,
            Value::Object(o) => o.len(),
            _ => 0,
        };
        Ok(LiveLoop { coll, len, next: 0, started: value::moment(), kept: BTreeMap::new() })
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// The next (key, value): the 1-based index for an array, the key for an object, and the
    /// loop's own copy of the element as it was when the loop started.
    pub(crate) fn take(&mut self) -> R<(Value, Value)> {
        let i = self.next;
        self.next += 1;
        let (key, element) = self.element(i)?;
        let own = match self.kept.remove(&i) {
            Some(kept) => kept,
            None => element.copy_as_of(self.started)?,
        };
        Ok((key, own))
    }

    /// Element `i` is about to change: copy it, if its turn is still to come.
    fn keep(&mut self, i: usize) -> R<()> {
        if (self.next..self.len).contains(&i) && !self.kept.contains_key(&i) {
            let own = self.element(i)?.1.copy_as_of(self.started)?;
            self.kept.insert(i, own);
        }
        Ok(())
    }

    /// The live (key, value) at `i`.
    fn element(&self, i: usize) -> R<(Value, Value)> {
        Ok(match &self.coll {
            Value::Array(a) => (index_value(i), a.get(i)?.unwrap_or(Value::Null)),
            Value::Object(o) => o.entry_at(i).map_or((Value::Null, Value::Null), |(k, v)| (Value::Str(k.into()), v)),
            _ => (Value::Null, Value::Null),
        })
    }
}

/// The key of an array's element `i` (0-based): its 1-based index.
pub(crate) fn index_value(i: usize) -> Value {
    Value::Int(i64::from(i32::try_from(i + 1).unwrap_or(i32::MAX)))
}

impl Interp {
    /// Start a loop over `coll`, the value of `iter`, where it is; `false`: it has to be copied
    /// whole (see the module docs). The caller takes it off [`ExecContext::loops`] again.
    pub(crate) fn start_in_place(&self, cx: &mut ExecContext, iter: &Expr, coll: &Value) -> R<bool> {
        let in_place = self.goes_in_place(iter, coll);
        if in_place {
            cx.loops.push(LiveLoop::over(coll.clone())?);
        }
        Ok(in_place)
    }

    fn goes_in_place(&self, iter: &Expr, coll: &Value) -> bool {
        let memory = match coll {
            Value::Array(a) => !a.is_file_lines(),
            Value::Object(_) => true,
            _ => false,
        };
        memory
            && from_variable(iter)
            && !self.host_holds.load(Ordering::Relaxed)
            && value::shared_copies() == self.cfg.shared_copies
    }

    /// From here on the host may hold containers of the script and change them at any time, past
    /// every assignment: it was given live ones, or gave some itself.
    pub(crate) fn note_host_holds(&self) {
        self.host_holds.store(true, Ordering::Relaxed);
    }

    /// An assignment is about to change what `container` holds under this access, or something
    /// inside it: the loops over `container` that have yet to come to it copy it first. The
    /// access has been checked: it is there, or it is a new key of an object.
    pub(crate) fn keep_for_loops(
        &self,
        cx: &mut ExecContext,
        container: &Value,
        a: &Access,
        raw: Option<&Value>,
        span: &Span,
    ) -> R<()> {
        if !cx.loops.iter().any(|l| l.coll.same(container)) {
            return Ok(());
        }
        let at = match container {
            Value::Array(_) => {
                let index = self.array_index(cx, a, raw, span, "Array")?;
                usize::try_from(index).ok().and_then(|i| i.checked_sub(1))
            }
            Value::Object(o) => o.place_of(&self.object_key(cx, a, raw)?),
            _ => None,
        };
        if let Some(i) = at {
            for l in cx.loops.iter_mut().filter(|l| l.coll.same(container)) {
                l.keep(i)?;
            }
        }
        Ok(())
    }
}

/// A variable, or a member of one: what it reads is a stored container itself.
fn from_variable(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Var(_) | ExprKind::Global(_) => true,
        ExprKind::Paren(e) => from_variable(e),
        ExprKind::Member { base, .. } => from_variable(base),
        _ => false,
    }
}
