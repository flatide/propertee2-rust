//! The value model (Java `value/` — `Values`, `TeeResult`, `JsonNull`; spec §Value Model,
//! `../propertee2-java/docs/value-model-and-builtins.md`).
//!
//! | ProperTee  | Java                         | Rust                         |
//! |------------|------------------------------|------------------------------|
//! | number     | `Integer` / `Long` / `Double`| [`Value::Int`] / [`Value::Dec`] (nominal: `1` and `1.0` differ in type identity, compare equal); an integer is inside ±[`MAX_INTEGER`] and a decimal is finite |
//! | string     | `String`                     | [`Value::Str`]: a [`Text`] (shared text and its length in UTF-16 units; the units themselves when it holds an unpaired surrogate) |
//! | boolean    | `Boolean`                    | [`Value::Bool`]              |
//! | object     | `LinkedHashMap` / `TeeResult`| [`Value::Object`]: an [`ObjRef`] to an insertion-ordered [`Obj`] (genuine-Result brand bit) |
//! | object `null` | `JsonNull.NULL` (an empty `Map`) | [`Value::Null`]: the empty object written `null` (spec v0.41.0) |
//! | array      | `ArrayList` / `LazyLines`    | [`Value::Array`]: an [`ArrRef`] to an [`Arr`] (plain, or a `FILE_LINES` array read as used) |
//!
//! **Reference semantics.** As in Java, a container has identity: [`ObjRef`] and [`ArrRef`] are
//! shared, mutable handles, and cloning a `Value` aliases its container. Every read — a variable,
//! `::x`, a member or element, a function's return, a builtin that hands an argument back
//! (`OK`, `ERR`, `ENV`'s default, `UNWRAP`) — yields the live container, so a write made through
//! one alias shows through all of them, and an operand sees what happens to the container after it
//! was read. Copies happen exactly where Java makes them: [`Value::deep_copy`] (Java
//! `Values.deepCopy`) at every store — assignment, member and element writes, parameter binding,
//! the promotion of a property — and of the collection a loop goes over, when it starts (spec
//! v0.48.0; made element by element where no one can tell: `interp/loops.rs`), of a thread's
//! value in a `multi` result, of thread arguments, `multi` snapshots, monitor captures,
//! cross-module and external returns, debugger step returns and in the copying builtins (`PUSH`,
//! `SLICE`, …); [`Value::materialize`] (Java `Values.materialize`) at host boundaries. A store copies with [`Value::into_copy`], which reuses the parts of the value no
//! one else holds (a fresh literal, a function's result): nobody can tell them from a copy.
//!
//! **For a host**, the same rules hold:
//! - Cloning a `Value` aliases its containers ([`Value::same`] tells whether two values are one
//!   container); [`Value::deep_copy`] makes an independent copy. An object is reached through its
//!   handle ([`Value::as_object`]: [`ObjRef::get`] returns an alias, [`ObjRef::insert`] writes in
//!   place, [`ObjRef::entries`] and [`ObjRef::snapshot`] copy the map shallowly), an array likewise
//!   ([`Value::array_ref`]: `get`, `set`, `push`, `to_vec`).
//! - What the engine hands a host while the script can still use it is live: a session's
//!   [`globals`](crate::Session::globals) and echo values, an [`Outcome`](crate::Outcome)'s
//!   globals (an `Outcome`'s clones share them), a paused debugger frame's
//!   [`locals`](crate::interp::DebugFrame::locals) and `globals`, the arguments of a builtin
//!   registered with [`register_builtin`](crate::Engine::register_builtin). A write into them
//!   changes the script's state, and the script's later writes show through them. A value given
//!   to [`set_global`](crate::Session::set_global) is stored as it is: the host keeps an alias.
//!   To keep a value apart, [`Value::deep_copy`] it.
//! - What crosses a host boundary is copied: an external function's arguments are materialized
//!   and its return value is deep-copied, a top-level `return` is materialized, a debugger
//!   step's returns are copies made at the return. As in Java, the copy of a loaded `FILE_LINES`
//!   array is shallow, so a container the script stored in one reaches the host as the script's
//!   own.
//! - One handle shared by several sessions or threads is memory-safe (each access locks the
//!   container) but not transactional: each side sees the other's writes as they happen.
//! - `Value` implements `Drop` (it takes deep values apart iteratively), so match on a
//!   reference: `if let Some(Value::Array(a)) = o.get("k").as_ref() { … }`.
//! - A thread keeps the cells of the containers it frees for the next ones it makes (a store
//!   frees the value it replaces and copies the one it stores), but never more than it has made
//!   itself, and at most about 9 MiB (about half on wasm32); they are freed when the thread
//!   ends, and nothing bounds them across threads. So a long-lived thread that runs scripts (a
//!   host's poll thread) can keep that much while it lives, while one that only frees values
//!   made elsewhere (a host thread dropping an [`Outcome`](crate::Outcome)) keeps none, as do
//!   the engine's helper threads of blocking work. A container made from a kept cell is a new
//!   container like any other.
//!
//! Because every store copies its right-hand side, a script cannot make a container contain
//! itself, with one exception that is Java's too: the copy of a loaded `FILE_LINES` array is
//! shallow (see [`Arr`]), and through it a container can end up inside itself (`x.1 = {}` loads
//! `x`, then `x.1.k = x` stores a plain copy of `x` that holds `x.1`). Java then overflows its
//! stack when it walks the value; here every walk stops with the runtime error
//! [`CONTAINS_ITSELF`] instead (documented deviation) — display, JSON, `==`, a copy, so also a
//! later `multi` whose snapshot (a copy of every global) reaches it through plain containers
//! (`y = x`, but not `x` alone: the copy of the `FILE_LINES` array is shallow, as in Java). Such
//! a value is never freed (reference counting). `Debug` shows the container met again as
//! `{<cycle>}` / `[<cycle>]`. A host can build one directly, with the same outcome.
//!
//! **Locking.** A handle is an `Arc<RwLock<…>>` used as a mutex ([`Handle`]): values cross into
//! worker fibers, helper threads and host callbacks. A guard ([`HandleGuard`], from
//! [`Handle::lock`]) is held only for a short synchronous section that touches no other
//! container — never across an `.await`, an engine call, user code or a builtin, and never while
//! another handle, which might be the same one, is locked (natively that deadlocks; on wasm32 the
//! instance traps). The walks over a value (display, JSON, equality, copies) run on an explicit
//! stack of handles and lock one container at a time, so a value nested arbitrarily deep never
//! exhausts the native stack, and `a == a`, `[g, g]` or `x.$(x.k) = …` cannot deadlock. `Debug`
//! recurses instead, at most 64 levels deep (deeper containers show as `{…}` / `[…]`, and so do
//! those past the first 100,000 it shows). A poisoned lock is recovered (the contents are used as
//! they are).
//!
//! **Fallible reads.** Reading a `FILE_LINES` array's elements may touch the file and fail
//! (`FILE_LINES() cannot read …`, `… is too large to use as a whole …`), exactly where Java's
//! `LazyLines` throws. So every operation that may look inside an array — display, JSON,
//! equality, element access, copies at a host boundary — returns `Result<_, TeeError>`.

pub mod digits;
pub mod encoding;
pub mod format;
pub mod json;
pub mod lines;
pub mod ranges;
pub mod result;
pub mod text;
pub mod width;

use crate::error::TeeError;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock, RwLockWriteGuard};

pub use lines::LazyLines;
pub use text::Text;

/// Shared immutable string (cheap clones): an object's keys, and the text of a [`Text`].
pub type Str = Arc<str>;

/// The runtime error for a walk over a value that contains itself (see the module docs; Java
/// fails with a `StackOverflowError` there).
pub const CONTAINS_ITSELF: &str = "The value contains itself";

/// The integer range is ±(2^53 − 1) (Java `Values.MAX_INTEGER`, spec v0.33.0; 32-bit before):
/// every integer in it is exact as a decimal too, and it is the range RFC 8259 §6 says JSON
/// readers agree on.
pub const MAX_INTEGER: i64 = 9_007_199_254_740_991;

/// The error for an integer result outside the range (Java `Values.INTEGER_OVERFLOW`).
pub const INTEGER_OVERFLOW: &str = "Integer overflow: the result is outside ±9,007,199,254,740,991";

/// The error for a decimal result too large to represent (Java `Values.NUMBER_OVERFLOW`, spec
/// v0.36.0): numbers are always finite, so there is no Infinity or NaN.
pub const NUMBER_OVERFLOW: &str = "Number overflow: the result is too large to represent";

/// Whether `v` is inside the integer range (Java `Values.fitsInteger`).
pub fn fits_integer(v: i64) -> bool {
    (-MAX_INTEGER..=MAX_INTEGER).contains(&v)
}

/// `d`, or the [`NUMBER_OVERFLOW`] error when it is not finite (Java `Values.decimal`).
pub fn decimal(d: f64) -> Result<f64, TeeError> {
    if d.is_finite() {
        Ok(d)
    } else {
        Err(TeeError::new(NUMBER_OVERFLOW))
    }
}

/// The error for an integer literal outside the range (Java `Values.literalOutOfRange`); tokens
/// are unsigned digits.
pub fn literal_out_of_range(token: &str) -> String {
    format!("Integer literal out of range: {token} is larger than 9,007,199,254,740,991")
}

/// A host's value as the language takes it ([`adopt`]).
pub(crate) enum Adopted {
    /// The language's own copy.
    Value(Value),
    /// Refused: the value holds Infinity or NaN; the message names it.
    NonFinite(String),
}

/// A value from a host made the language's own (Java `Values.hostNonFinite`, then
/// `Values.deepCopy`): one holding Infinity or NaN is refused with the message that names it
/// (spec v0.36.0: a script's numbers are finite, so one cannot come in from the host either);
/// otherwise a copy in which an integer outside the integer range is the nearest decimal, as
/// Java's `deepCopy` gives a host's `Long` its box (spec v0.33.0). `name` is how the script
/// reaches the value: a property's name, `FN() result`.
pub(crate) fn adopt(v: Value, name: &str) -> Result<Adopted, TeeError> {
    match &v {
        Value::Int(i) => return Ok(Adopted::Value(Value::from_long(*i))),
        Value::Str(_) | Value::Bool(_) | Value::Null => return Ok(Adopted::Value(v)),
        Value::Dec(_) | Value::Object(_) | Value::Array(_) => {}
    }
    if let Some(message) = format::host_non_finite(&v, name)? {
        return Ok(Adopted::NonFinite(message));
    }
    let copy = v.into_copy()?;
    let mut pending: Vec<Value> = if copy.is_container() { vec![copy.clone()] } else { Vec::new() };
    let mut seen: HashSet<usize> = HashSet::new();
    let settle = |e: &mut Value, pending: &mut Vec<Value>| match e {
        Value::Int(i) if !fits_integer(*i) => *e = Value::Dec(*i as f64),
        Value::Object(_) | Value::Array(_) => pending.push(e.clone()),
        _ => {}
    };
    while let Some(v) = pending.pop() {
        match &v {
            Value::Object(o) if seen.insert(o.addr()) => {
                for (_, e) in o.lock().iter_mut() {
                    settle(e, &mut pending);
                }
            }
            Value::Array(a) if seen.insert(a.addr()) => {
                let mut g = a.lock();
                if g.unread().is_none() {
                    // a FILE_LINES array not read yet holds only strings
                    for e in g.load()?.iter_mut() {
                        settle(e, &mut pending);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(Adopted::Value(copy))
}

/// A ProperTee runtime value. `Send + Sync`: values cross into worker fibers, blocking helper
/// threads and host callbacks. Cloning shares a container (Java's reference copy); see
/// [`Value::deep_copy`] for Java's value copy.
///
/// ```
/// use propertee_core::value::format::display;
/// use propertee_core::{Obj, Value};
///
/// let mut o = Obj::new();
/// o.insert("n", Value::Int(1));
/// o.insert("tags", Value::array(vec![Value::from("a")]));
/// let v = Value::object(o); // a new object
/// let alias = v.clone(); // the same container
/// let copy = v.deep_copy().unwrap(); // an independent one
/// assert!(alias.same(&v) && !copy.same(&v));
///
/// v.as_object().unwrap().insert("n", Value::Int(2)); // a write through one handle
/// assert_eq!(display(&alias).unwrap(), r#"{ "n": 2, "tags": [ 'a' ] }"#); // seen by every alias
/// assert_eq!(display(&copy).unwrap(), r#"{ "n": 1, "tags": [ 'a' ] }"#);
/// ```
#[derive(Clone)]
pub enum Value {
    /// A nominal integer inside ±[`MAX_INTEGER`] (spec v0.33.0; overflow is a runtime error, never
    /// a wrap). Java boxes it as an `Integer` or, past 32 bits, a `Long`.
    Int(i64),
    /// A nominal decimal (IEEE double), finite (spec v0.36.0: a result too large to represent is a
    /// runtime error). Division always yields one.
    Dec(f64),
    /// A string (Java `String`): its text and, counted once, its length in UTF-16 units.
    Str(Text),
    /// A boolean (Java `Boolean`); only `true` is truthy.
    Bool(bool),
    /// `null`: the empty object `{}`, written the way JSON writes it (spec v0.41.0; a seventh type
    /// from spec v0.8.0 until then; Java `JsonNull.NULL`, an immutable empty `Map`). Whatever takes
    /// an object takes it and finds it empty ([`Value::object_view`]); only display and JSON write
    /// it `null`, and a copy of it is `null` too. It holds no member: a member written into it
    /// puts an ordinary object in the place that held it. The language never makes it on its own
    /// — a missing argument, a bare `return` and an object a built-in builds are `{}`.
    Null,
    /// An object (Java `LinkedHashMap`, or `TeeResult` for a genuine Result).
    Object(ObjRef),
    /// An array (Java `ArrayList`, or `LazyLines` for a `FILE_LINES` array).
    Array(ArrRef),
}

// A string's unit count takes no room: a `Value` is as big as with a bare `Arc<str>` (24 bytes;
// 16 on wasm32): the count fills the padding beside the text, and the tag sits in the spare tag
// values of `Text`'s representation.
const _: () = assert!(std::mem::size_of::<Value>() == std::mem::size_of::<Str>() + 8);

/// A container's identity (Java's object reference): a shared, mutable cell. Cloning a handle
/// aliases the container; [`Value::deep_copy`] makes an independent one. See the module docs for
/// the locking rules.
///
/// The cell is an `RwLock` used as a mutex (every lock is exclusive): it allocates nothing,
/// where std's `Mutex` does on some platforms (macOS boxes a pthread mutex on the first lock) —
/// and a copy makes a new container for each one it copies.
pub struct Handle<T>(Arc<RwLock<T>>);

/// An object's handle.
pub type ObjRef = Handle<Obj>;

/// An array's handle.
pub type ArrRef = Handle<Arr>;

/// A locked container's contents ([`Handle::lock`]); dropping it releases the lock.
pub struct HandleGuard<'a, T>(RwLockWriteGuard<'a, T>);

impl<T> Deref for HandleGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for HandleGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T> Handle<T> {
    /// A new container holding `contents` (no other handle reaches it yet).
    pub fn new(contents: T) -> Handle<T> {
        Handle(Arc::new(RwLock::new(contents)))
    }

    /// The contents, locked. Hold the guard briefly, as the module docs say: no other container
    /// locked meanwhile (it might be this one: natively that deadlocks, on wasm32 the instance
    /// traps), no engine call, no script code. A poisoned lock is recovered.
    pub fn lock(&self) -> HandleGuard<'_, T> {
        HandleGuard(self.0.write().unwrap_or_else(PoisonError::into_inner))
    }

    /// The same container (Java `a == b` on objects)?
    pub fn ptr_eq(&self, other: &Handle<T>) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// The container's address, as an identity key for the walks.
    pub(crate) fn addr(&self) -> usize {
        Arc::as_ptr(&self.0).cast::<()>() as usize
    }

    /// The contents of a container no other handle reaches (so no one else can see it change),
    /// without locking; `None` when it is shared.
    fn unique_mut(&mut self) -> Option<&mut T> {
        Arc::get_mut(&mut self.0).map(|m| m.get_mut().unwrap_or_else(PoisonError::into_inner))
    }

    /// [`Handle::unique_mut`], and whether the lock is poisoned (such a cell is never reused).
    fn unique_cell(&mut self) -> Option<(&mut T, bool)> {
        let cell = Arc::get_mut(&mut self.0)?;
        let poisoned = cell.is_poisoned();
        Some((cell.get_mut().unwrap_or_else(PoisonError::into_inner), poisoned))
    }

    /// False when the container is certainly shared — a plain load, where
    /// [`Handle::unique_mut`] is a read-modify-write: dropping an alias, the common case, need
    /// not pay for that.
    fn maybe_unique(&self) -> bool {
        Arc::strong_count(&self.0) == 1
    }
}

impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        Handle(Arc::clone(&self.0))
    }
}

impl Handle<Obj> {
    /// The value under `key` (an alias of it).
    pub fn get(&self, key: &str) -> Option<Value> {
        self.lock().get(key).cloned()
    }

    /// Java `containsKey`.
    pub fn contains_key(&self, key: &str) -> bool {
        self.lock().contains_key(key)
    }

    /// The number of entries.
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// No entries (`{}`)?
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// A genuine Result (Java `instanceof TeeResult`)?
    pub fn is_result(&self) -> bool {
        self.lock().is_result()
    }

    /// Java `Map.put` on the live object: replace in place, or append. The previous value.
    pub fn insert(&self, key: impl Into<Str>, value: Value) -> Option<Value> {
        let key = key.into();
        self.lock().insert(key, value)
    }

    /// [`Handle::insert`] without allocating the key when it is already present (an update).
    pub fn put(&self, key: &str, value: Value) {
        let mut g = self.lock();
        match g.get_mut(key) {
            Some(slot) => *slot = value,
            None => {
                g.insert(key, value);
            }
        }
    }

    /// The entries in insertion order (the values are aliases).
    pub fn entries(&self) -> Vec<(Str, Value)> {
        self.lock().iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    /// The entry at place `i` in insertion order (its value an alias).
    pub(crate) fn entry_at(&self, i: usize) -> Option<(Str, Value)> {
        self.lock().entries.get(i).cloned()
    }

    /// The place of `key` in insertion order, which a write to it does not change.
    pub(crate) fn place_of(&self, key: &str) -> Option<usize> {
        self.lock().position(key)
    }

    /// The keys in insertion order.
    pub fn keys(&self) -> Vec<Str> {
        self.lock().keys().cloned().collect()
    }

    /// The values in insertion order (aliases) — Java `new ArrayList<>(map.values())`.
    pub fn values(&self) -> Vec<Value> {
        self.lock().values().cloned().collect()
    }

    /// A shallow copy of the map (Java `new LinkedHashMap<>(map)`: the values are aliases).
    pub fn snapshot(&self) -> Obj {
        self.lock().clone()
    }

    /// [`Handle::entries`] of an object the caller gives up: moved out of it when no other handle
    /// reaches it.
    pub(crate) fn take_entries(&mut self) -> Vec<(Str, Value)> {
        match self.unique_mut() {
            Some(o) => std::mem::take(o).entries,
            None => self.entries(),
        }
    }
}

impl Handle<Arr> {
    /// Java `size()`: a `FILE_LINES` array not read yet is counted (once, nothing kept).
    pub fn len(&self) -> Result<usize, TeeError> {
        self.lock().len()
    }

    /// Java `isEmpty()` (`size() == 0`).
    pub fn is_empty(&self) -> Result<bool, TeeError> {
        self.lock().is_empty()
    }

    /// Java `get(i)` (0-based; a `FILE_LINES` array is loaded first): the element (an alias of it).
    pub fn get(&self, i: usize) -> Result<Option<Value>, TeeError> {
        Ok(self.lock().load()?.get(i).cloned())
    }

    /// The elements (aliases; a `FILE_LINES` array is loaded first) — Java `new ArrayList<>(list)`.
    pub fn to_vec(&self) -> Result<Vec<Value>, TeeError> {
        Ok(self.lock().load()?.clone())
    }

    /// [`Handle::to_vec`] of an array the caller gives up: the elements are moved out of it when no
    /// other handle reaches it.
    pub(crate) fn take_elements(&mut self) -> Result<Vec<Value>, TeeError> {
        match self.unique_mut() {
            Some(a) => Ok(std::mem::take(a.load()?)),
            None => self.to_vec(),
        }
    }

    /// Java `set(i, v)` on the live array (0-based; a `FILE_LINES` array is loaded first): the
    /// previous element, or `None` (and no change) when `i` is out of range.
    pub fn set(&self, i: usize, value: Value) -> Result<Option<Value>, TeeError> {
        let mut g = self.lock();
        Ok(g.load()?.get_mut(i).map(|slot| std::mem::replace(slot, value)))
    }

    /// Java `add(v)` on the live array (a `FILE_LINES` array is loaded first).
    pub fn push(&self, value: Value) -> Result<(), TeeError> {
        self.lock().load()?.push(value);
        Ok(())
    }

    /// A `FILE_LINES` array (Java `instanceof LazyLines`), read or not?
    pub fn is_file_lines(&self) -> bool {
        self.lock().is_file_lines()
    }

    /// False only for a `FILE_LINES` array whose lines are not in memory yet.
    pub fn is_loaded(&self) -> bool {
        self.lock().is_loaded()
    }

    /// The recipe of a `FILE_LINES` array not read yet (a loop streams it).
    pub fn unread_lines(&self) -> Option<LazyLines> {
        self.lock().unread().cloned()
    }
}

impl fmt::Debug for Handle<Obj> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&Value::Object(self.clone()), f)
    }
}

impl fmt::Debug for Handle<Arr> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&Value::Array(self.clone()), f)
    }
}

impl Value {
    /// `{}` — absence in ProperTee ("no implicit null").
    pub fn empty_object() -> Value {
        Value::object(Obj::new())
    }

    /// A string; its length in UTF-16 units is counted once, here (see [`Text`]).
    pub fn string(s: impl Into<Text>) -> Value {
        Value::Str(s.into())
    }

    /// A new object holding `o`.
    pub fn object(o: Obj) -> Value {
        let room = o.entries.capacity();
        filled_object(with_pool(|p| p.made_entries(room)).flatten(), o)
    }

    /// A new plain array holding `items`.
    pub fn array(items: Vec<Value>) -> Value {
        let room = items.capacity();
        filled_array(with_pool(|p| p.made_items(room)).flatten(), items)
    }

    /// A container no one else holds, as far as a plain load can tell (see
    /// [`Handle::maybe_unique`]); false for a scalar.
    fn maybe_unique(&self) -> bool {
        match self {
            Value::Array(a) => a.maybe_unique(),
            Value::Object(o) => o.maybe_unique(),
            _ => false,
        }
    }

    /// A new `FILE_LINES` array over `lines`, not read yet.
    pub fn file_lines(lines: LazyLines) -> Value {
        filled_lines(with_pool(Pool::array_cell).flatten(), lines)
    }

    /// `Values.typeName` — `number` / `string` / `boolean` / `object` / `array`; `null` is an
    /// object (spec v0.41.0).
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Int(_) | Value::Dec(_) => "number",
            Value::Str(_) => "string",
            Value::Bool(_) => "boolean",
            Value::Object(_) | Value::Null => "object",
            Value::Array(_) => "array",
        }
    }

    /// An integer or a decimal?
    pub fn is_number(&self) -> bool {
        matches!(self, Value::Int(_) | Value::Dec(_))
    }

    /// A number from outside the language — a host, a file size, a time (Java
    /// `Values.fromLong`): an integer when it is inside the range, otherwise the nearest decimal,
    /// as JSON data beyond the range reads.
    pub fn from_long(v: i64) -> Value {
        if fits_integer(v) {
            Value::Int(v)
        } else {
            Value::Dec(v as f64)
        }
    }

    /// [`Value::from_long`] for an unsigned count (a file size).
    pub fn from_u64(v: u64) -> Value {
        match i64::try_from(v) {
            Ok(i) => Value::from_long(i),
            Err(_) => Value::Dec(v as f64),
        }
    }

    /// The double view of a number (`Values.toDouble`); `None` for non-numbers.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Dec(d) => Some(*d),
            _ => None,
        }
    }

    /// The text of a string, as Java's UTF-8 encoder writes it (an unpaired surrogate is `?`; see
    /// [`Text`]); `None` for other values.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// The string with its unit count (O(1) length and positions; see [`Text`]).
    pub fn as_text(&self) -> Option<&Text> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The boolean; `None` for other values.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The object's handle. `None` for `null` too, which is an object but has no handle (see
    /// [`Value::object_view`]).
    pub fn as_object(&self) -> Option<&ObjRef> {
        match self {
            Value::Object(o) => Some(o),
            _ => None,
        }
    }

    /// An object as Java's `instanceof Map` takes it: the object's handle, or for `null` (the empty
    /// object, spec v0.41.0) a new empty object — to read. A member written into that one is lost:
    /// a write into `null` replaces it where it is held instead.
    pub fn object_view(&self) -> Option<Cow<'_, ObjRef>> {
        match self {
            Value::Object(o) => Some(Cow::Borrowed(o)),
            Value::Null => Some(Cow::Owned(Handle::new(Obj::new()))),
            _ => None,
        }
    }

    /// The array's handle.
    pub fn array_ref(&self) -> Option<&ArrRef> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    /// An object (Java `instanceof Map`), a genuine Result and `null` included (spec v0.41.0)?
    pub fn is_object(&self) -> bool {
        matches!(self, Value::Object(_) | Value::Null)
    }

    /// `instanceof List` — a plain array or a `FILE_LINES` array.
    pub fn is_array(&self) -> bool {
        matches!(self, Value::Array(_))
    }

    /// Truthiness (`Values.isTruthy`): ONLY `true` is truthy.
    pub fn is_true(&self) -> bool {
        matches!(self, Value::Bool(true))
    }

    /// A genuine Result (spec v0.10.0 brand, Java `instanceof TeeResult`).
    pub fn is_result(&self) -> bool {
        matches!(self, Value::Object(o) if o.is_result())
    }

    /// The same container as `other` (Java `a == b` on objects)? Never true for scalars.
    pub fn same(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Object(a), Value::Object(b)) => a.ptr_eq(b),
            (Value::Array(a), Value::Array(b)) => a.ptr_eq(b),
            _ => false,
        }
    }

    /// The elements of an array (aliases). `Ok(None)` when `self` is not an array; a
    /// `FILE_LINES` array is loaded first (whole-use limit applies) — Java `List.get`/`iterator()`
    /// on `LazyLines`.
    pub fn as_array(&self) -> Result<Option<Vec<Value>>, TeeError> {
        match self {
            Value::Array(a) => a.to_vec().map(Some),
            _ => Ok(None),
        }
    }

    /// The length of an array without keeping a `FILE_LINES` file's lines (Java `size()`:
    /// counted once, shared by copies). `Ok(None)` when not an array.
    pub fn array_len(&self) -> Result<Option<usize>, TeeError> {
        match self {
            Value::Array(a) => a.len().map(Some),
            _ => Ok(None),
        }
    }

    /// `Values.deepCopy` — the independent copy every store makes: objects and arrays are copied
    /// at every depth (a genuine Result stays genuine), scalars are themselves. A `FILE_LINES`
    /// array is copied as Java's `LazyLines.copy()` does: not read yet, the copy shares the recipe
    /// and is read on its own; read, the copy is a plain array of the same elements (shallow: an
    /// element written into it is shared). Iterative, so any depth works; fails only for a value
    /// that contains itself ([`CONTAINS_ITSELF`]). Never reads a file.
    #[inline]
    pub fn deep_copy(&self) -> Result<Value, TeeError> {
        if !self.is_container() {
            return Ok(self.clone()); // immutable: its own copy
        }
        copy_value(self, CopyMode::Deep)
    }

    /// The copy [`Value::deep_copy`] would have made at `moment` ([`moment`]) of a value nothing
    /// has been written into since: a `FILE_LINES` array read after it is copied as not read yet.
    pub(crate) fn copy_as_of(&self, moment: u64) -> Result<Value, TeeError> {
        if !self.is_container() {
            return Ok(self.clone());
        }
        copy_value(self, CopyMode::AsOf(moment))
    }

    /// [`Value::deep_copy`] for a value the caller gives up (the copy a store makes): containers
    /// no other handle reaches — a literal just built, a function's result, a builtin's fresh
    /// array — are their own copy, and only the parts of the value that are shared elsewhere are
    /// copied. Nothing can tell the difference: what no one else holds, no one else can see.
    pub fn into_copy(self) -> Result<Value, TeeError> {
        if !self.is_container() {
            return Ok(self);
        }
        let mut root = self;
        let kids = match open_unique(&mut root) {
            Opened::Done => return Ok(root),
            Opened::Shared => return root.deep_copy(),
            Opened::Kids(kids) => kids,
        };
        // the unique containers being copied in place, each with its children taken out: the
        // innermost one and its ancestors; a unique tree cannot contain itself (a container on a
        // cycle is held twice)
        let mut top: (Value, Kids, usize) = (root, kids, 0);
        let mut outer: Vec<(Value, Kids, usize)> = Vec::new();
        loop {
            let (_, kids, next) = &mut top;
            *next = kids.next_container(*next); // scalars are their own copies
            match kids.get_mut(*next) {
                Some(child) => {
                    let mut c = std::mem::replace(child, Value::Null);
                    match open_unique(&mut c) {
                        Opened::Done => {
                            *child = c;
                            *next += 1;
                        }
                        Opened::Shared => {
                            *child = c.deep_copy()?;
                            *next += 1;
                        }
                        Opened::Kids(grandkids) => outer.push(std::mem::replace(&mut top, (c, grandkids, 0))),
                    }
                }
                None => {
                    let Some(parent) = outer.pop() else {
                        let (mut done, kids, _) = top;
                        close_unique(&mut done, kids);
                        return Ok(done);
                    };
                    let (mut done, kids, _) = std::mem::replace(&mut top, parent);
                    close_unique(&mut done, kids);
                    let (_, parent_kids, at) = &mut top;
                    if let Some(slot) = parent_kids.get_mut(*at) {
                        *slot = done;
                    }
                    *at += 1;
                }
            }
        }
    }

    /// `Values.materialize` — the copy for a host boundary (a run's result, external-function
    /// arguments): [`Value::deep_copy`], except that a `FILE_LINES` array is read in full into a
    /// plain array (its whole-use limit applies; Java `new ArrayList<>(lazy)`, shallow).
    pub fn materialize(&self) -> Result<Value, TeeError> {
        copy_value(self, CopyMode::Materialize)
    }

    /// True if a `FILE_LINES` array occurs anywhere inside this value (iterative).
    pub fn contains_lines(&self) -> bool {
        let mut pending: Vec<Value> = vec![self.clone()];
        let mut seen: HashSet<usize> = HashSet::new();
        while let Some(v) = pending.pop() {
            match &v {
                Value::Array(a) => {
                    if !seen.insert(a.addr()) {
                        continue;
                    }
                    let g = a.lock();
                    if g.is_file_lines() {
                        return true;
                    }
                    pending.extend(g.items.iter().filter(|c| c.is_container()).cloned());
                }
                Value::Object(o) => {
                    if !seen.insert(o.addr()) {
                        continue;
                    }
                    pending.extend(o.lock().values().filter(|c| c.is_container()).cloned());
                }
                _ => {}
            }
        }
        false
    }

    /// An array or object (a value with elements).
    #[inline]
    pub(crate) fn is_container(&self) -> bool {
        matches!(self, Value::Array(_) | Value::Object(_))
    }

    /// The container's address (`None` for a scalar).
    #[cfg(test)]
    fn addr(&self) -> Option<usize> {
        match self {
            Value::Object(o) => Some(o.addr()),
            Value::Array(a) => Some(a.addr()),
            _ => None,
        }
    }
}

/// An array's contents (Java `ArrayList`, or `LazyLines` for `FILE_LINES`).
///
/// A `FILE_LINES` array remembers its recipe ([`LazyLines`]) for its whole life and holds no
/// elements until something uses it as a whole ([`Arr::load`]); from then on it behaves as a
/// plain array of its lines, written in place like any other — and every alias of it sees that.
/// What Java distinguishes, and this port with it: a loop over it streams the file while it is
/// not loaded; its copy shares the recipe while it is not loaded (and is read on its own) and is
/// a shallow plain copy once it is ([`Value::deep_copy`]); a host boundary reads it in full but
/// does not copy its elements ([`Value::materialize`]).
#[derive(Default)]
pub struct Arr {
    items: Vec<Value>,
    /// Boxed: few arrays are `FILE_LINES` arrays, and an array's cell is made (or recycled) per
    /// copy.
    lines: Option<Box<FileLines>>,
}

/// The `FILE_LINES` part of an array: the recipe, and whether `items` holds the lines yet.
struct FileLines {
    lazy: LazyLines,
    /// The [`moment`] the lines were read at; 0: not yet.
    read_at: u64,
}

impl FileLines {
    fn loaded(&self) -> bool {
        self.read_at != 0
    }
}

/// Counts the `FILE_LINES` arrays read in this process, so that every read has its moment.
static READS: AtomicU64 = AtomicU64::new(0);

/// Counts the shallow copies made in this process whose elements their source goes on sharing.
static SHARED_COPIES: AtomicU64 = AtomicU64::new(0);

/// Now, as `FILE_LINES` arrays count it: one read later is read after this
/// ([`Value::copy_as_of`]).
pub(crate) fn moment() -> u64 {
    READS.load(Ordering::Relaxed)
}

/// How many copies of a read `FILE_LINES` array holding objects or arrays have been made. Such a
/// copy is shallow, so its elements are held in two places; no other copy leaves a stored container
/// held twice. Counted for the process: a run that finds the number changed by another one takes
/// more copies than it needs (`interp/loops.rs`), and gives the same output.
pub(crate) fn shared_copies() -> u64 {
    SHARED_COPIES.load(Ordering::Relaxed)
}

impl Arr {
    /// A plain array.
    pub fn new(items: Vec<Value>) -> Arr {
        Arr { items, lines: None }
    }

    /// A `FILE_LINES` array, not read yet.
    pub fn file_lines(lazy: LazyLines) -> Arr {
        Arr { items: Vec::new(), lines: Some(Box::new(FileLines { lazy, read_at: 0 })) }
    }

    /// A `FILE_LINES` array (Java `instanceof LazyLines`), read or not?
    pub fn is_file_lines(&self) -> bool {
        self.lines.is_some()
    }

    /// False only for a `FILE_LINES` array whose lines are not in memory yet.
    pub fn is_loaded(&self) -> bool {
        self.lines.as_ref().is_none_or(|l| l.loaded())
    }

    /// The recipe of a `FILE_LINES` array not read yet.
    pub fn unread(&self) -> Option<&LazyLines> {
        self.lines.as_ref().filter(|l| !l.loaded()).map(|l| &l.lazy)
    }

    /// The recipe of a `FILE_LINES` array not read yet at `moment` ([`moment`]).
    fn unread_at(&self, moment: u64) -> Option<&LazyLines> {
        self.lines.as_ref().filter(|l| !l.loaded() || l.read_at > moment).map(|l| &l.lazy)
    }

    /// The path of a `FILE_LINES` array.
    pub fn path(&self) -> Option<&str> {
        self.lines.as_ref().map(|l| l.lazy.path())
    }

    /// Java `size()`: the elements, or the lines of a `FILE_LINES` array not read yet, counted
    /// without keeping them (once, shared by its copies).
    pub fn len(&self) -> Result<usize, TeeError> {
        match self.unread() {
            Some(lazy) => lazy.len(),
            None => Ok(self.items.len()),
        }
    }

    /// Java `isEmpty()` (`size() == 0`).
    pub fn is_empty(&self) -> Result<bool, TeeError> {
        Ok(self.len()? == 0)
    }

    /// The elements, if they are in memory (`None` for a `FILE_LINES` array not read yet).
    pub fn items(&self) -> Option<&[Value]> {
        self.is_loaded().then_some(self.items.as_slice())
    }

    /// The elements, reading a `FILE_LINES` array's lines first if needed (Java `LazyLines.load()`:
    /// once — every alias of the array sees them; whole-use limit applies).
    pub fn load(&mut self) -> Result<&mut Vec<Value>, TeeError> {
        if let Some(fl) = &mut self.lines {
            if !fl.loaded() {
                self.items = fl.lazy.read_all()?;
                fl.read_at = READS.fetch_add(1, Ordering::Relaxed) + 1;
            }
        }
        Ok(&mut self.items)
    }
}

impl From<Vec<Value>> for Arr {
    fn from(items: Vec<Value>) -> Arr {
        Arr::new(items)
    }
}

// ---- copies ----------------------------------------------------------------------------------

/// The copies differ only for a `FILE_LINES` array.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CopyMode {
    /// `Values.deepCopy`: the recipe (not read yet) or a shallow plain copy (read).
    Deep,
    /// [`CopyMode::Deep`] as it was at that [`moment`]: the recipe if read later.
    AsOf(u64),
    /// `Values.materialize`: read in full, a shallow plain copy.
    Materialize,
}

/// A container whose copy is being built: the source's children, replaced one by one by their
/// copies as the walk reaches them.
enum Building {
    Obj(Obj),
    Arr(Vec<Value>),
}

impl Building {
    #[inline(always)]
    fn child(&self, i: usize) -> Option<&Value> {
        match self {
            Building::Obj(o) => o.entries.get(i).map(|(_, v)| v),
            Building::Arr(items) => items.get(i),
        }
    }

    #[inline(always)]
    fn set(&mut self, i: usize, v: Value) {
        let slot = match self {
            Building::Obj(o) => o.entries.get_mut(i).map(|(_, v)| v),
            Building::Arr(items) => items.get_mut(i),
        };
        if let Some(slot) = slot {
            *slot = v;
        }
    }

    #[inline(always)]
    fn finish(self, pool: &mut Pool) -> Value {
        match self {
            Building::Obj(o) => filled_object(pool.object_cell(), o),
            Building::Arr(items) => filled_array(pool.array_cell(), items),
        }
    }
}

/// One level of a copy: the new container with its children still to be copied, or a finished
/// copy (a container with no container inside, or a `FILE_LINES` array, which Java copies
/// shallowly), or a scalar (immutable, its own copy), or an unread `FILE_LINES` array that a
/// materialize reads before it copies it ([`copy_value`]).
enum Level {
    Walk(usize, Building),
    Done(Value),
    Scalar,
    Read,
}

/// Copy `v`'s own level (its children are copied by the walk), into cells and buffers from
/// `pool` where it has them.
#[inline(always)]
fn copy_level(v: &Value, mode: CopyMode, pool: &mut Pool) -> Level {
    match v {
        Value::Array(a) => {
            let g = a.lock();
            if g.lines.is_some() {
                return copy_lines(g, mode, pool);
            }
            let mut items = pool.items(g.items.len());
            items.extend_from_slice(&g.items);
            drop(g);
            if items.iter().any(Value::is_container) {
                Level::Walk(a.addr(), Building::Arr(items))
            } else {
                Level::Done(filled_array(pool.array_cell(), items))
            }
        }
        Value::Object(o) => {
            let g = o.lock();
            let mut entries = pool.entries(g.entries.len());
            entries.extend_from_slice(&g.entries);
            // the genuine-Result brand stays (Java: `new TeeResult()` for one)
            let copy = Obj { entries, index: g.index.clone(), result: g.result };
            drop(g);
            if copy.values().any(Value::is_container) {
                Level::Walk(o.addr(), Building::Obj(copy))
            } else {
                Level::Done(filled_object(pool.object_cell(), copy))
            }
        }
        _ => Level::Scalar,
    }
}

/// [`copy_level`] of a `FILE_LINES` array: Java copies it shallowly.
#[inline(never)]
fn copy_lines(g: HandleGuard<'_, Arr>, mode: CopyMode, pool: &mut Pool) -> Level {
    let unread = match mode {
        CopyMode::AsOf(moment) => g.unread_at(moment),
        CopyMode::Deep | CopyMode::Materialize => g.unread(),
    };
    match unread {
        // `new ArrayList<Object>(lazy)`: iterating reads the file — host code, which does not
        // run while the pool is in use, so not here ([`copy_value`])
        Some(_) if mode == CopyMode::Materialize => Level::Read,
        // Java `LazyLines.copy()`: the recipe, read on its own later
        Some(lazy) => Level::Done(filled_lines(pool.array_cell(), lazy.clone())),
        // `new ArrayList<Object>(loaded)` (Java: "strings: nothing deeper to copy")
        None => Level::Done(shallow_copy(&g.items, pool)),
    }
}

/// A plain array of `items` (the elements themselves: Java's copy of a `FILE_LINES` array).
fn shallow_copy(items: &[Value], pool: &mut Pool) -> Value {
    if items.iter().any(Value::is_container) {
        SHARED_COPIES.fetch_add(1, Ordering::Relaxed);
    }
    let mut copy = pool.items(items.len());
    copy.extend_from_slice(items);
    filled_array(pool.array_cell(), copy)
}

/// Copy `v` with this thread's pool (with a spare one while it is in use, or on a thread that
/// has none).
///
/// Host code does not run while the pool is in use ([`Pool`]), and reading a `FILE_LINES` file
/// runs some: the host's file system, which on wasm32 may run other runs before it answers. So a
/// materialize stops before each unread `FILE_LINES` array it meets ([`Level::Read`]); the array
/// is read here, with the pool released, and the walk goes on where it stopped. The reads are
/// the walk's own, in its order: those before a failing one are done, none after it.
fn copy_value(v: &Value, mode: CopyMode) -> Result<Value, TeeError> {
    let mut walk = None;
    loop {
        let copied = match with_pool(|pool| copy_some(v, mode, &mut walk, pool)) {
            Some(copied) => copied?,
            None => copy_some(v, mode, &mut walk, &mut Pool::new())?,
        };
        if let Some(copy) = copied {
            return Ok(copy);
        }
        // the array to read: `v` itself, or the next child of the innermost container being copied
        let Some(w) = walk.as_mut() else {
            return read_lines(v);
        };
        let copy = match w.next_child() {
            Some(lines) => read_lines(lines)?,
            None => Value::Null, // never: the walk stopped before that child
        };
        w.deliver(copy);
    }
}

/// [`copy_value`] with `pool`, from where `walk` stopped (not started: from `v` on): the copy,
/// or `None` when it stopped before an unread `FILE_LINES` array to read first ([`Level::Read`]),
/// `walk` then holding where.
#[inline]
fn copy_some(v: &Value, mode: CopyMode, walk: &mut Option<Walk>, pool: &mut Pool) -> Result<Option<Value>, TeeError> {
    if walk.is_none() {
        match copy_level(v, mode, pool) {
            Level::Scalar => return Ok(Some(v.clone())),
            Level::Done(copy) => return Ok(Some(copy)),
            Level::Read => return Ok(None),
            Level::Walk(addr, building) => *walk = Some(Walk::new(Some(addr), building, pool)?),
        }
    }
    let Some(w) = walk.as_mut() else {
        return Ok(None); // never: set above
    };
    let walked = w.run(mode, pool);
    if matches!(walked, Ok(None)) {
        return Ok(None); // stopped before an array to read: `walk` holds where
    }
    if let Some(w) = walk.take() {
        w.end(pool);
    }
    Ok(walked?.map(|root| root.finish(pool)))
}

/// The copy a materialize makes of an unread `FILE_LINES` array (Java `new ArrayList<>(lazy)`:
/// the file read in full, a plain array of its lines), with no pool in use while the file is
/// read.
fn read_lines(lines: &Value) -> Result<Value, TeeError> {
    let Value::Array(a) = lines else {
        return Ok(lines.clone()); // never: only an array is read
    };
    let mut g = a.lock();
    let items: &[Value] = g.load()?;
    Ok(with_pool(|pool| shallow_copy(items, pool)).unwrap_or_else(|| shallow_copy(items, &mut Pool::new())))
}

/// A container being copied ([`Walk`]): its copy so far, and the next child to look at.
struct Frame {
    building: Building,
    next: usize,
}

/// A copy walk: the containers being copied, on an explicit stack (innermost last), and their
/// path ([`Path`]).
struct Walk {
    stack: Vec<Frame>,
    path: Path<usize>,
}

impl Walk {
    /// A walk over the children of `root`, the copy of the container at `root_addr` (`None`: a
    /// map that is no value's contents, which has no address to track), on the stack whose room
    /// the pool keeps between walks.
    fn new(root_addr: Option<usize>, root: Building, pool: &mut Pool) -> Result<Walk, TeeError> {
        let mut path = Path::new();
        if let Some(addr) = root_addr {
            path.push(addr)?;
        }
        let mut stack = std::mem::take(&mut pool.frames);
        stack.push(Frame { building: root, next: 0 });
        Ok(Walk { stack, path })
    }

    /// Copy the children (and theirs) depth first: a child's copy lands in its parent's slot when
    /// the child is finished. The copied root, or `None` when the next child is an unread
    /// `FILE_LINES` array to read first ([`Walk::next_child`], [`Walk::deliver`]).
    fn run(&mut self, mode: CopyMode, pool: &mut Pool) -> Result<Option<Building>, TeeError> {
        loop {
            let Some(top) = self.stack.last_mut() else {
                return Ok(Some(Building::Arr(Vec::new()))); // never: the root frame is popped last
            };
            let Some(child) = top.building.child(top.next) else {
                let Some(done) = self.stack.pop() else {
                    return Ok(Some(Building::Arr(Vec::new()))); // never, as above
                };
                let Some(parent) = self.stack.last_mut() else {
                    return Ok(Some(done.building));
                };
                self.path.pop();
                parent.building.set(parent.next, done.building.finish(pool));
                parent.next += 1;
                continue;
            };
            match copy_level(child, mode, pool) {
                Level::Walk(addr, building) => {
                    self.path.push(addr)?;
                    self.stack.push(Frame { building, next: 0 });
                }
                Level::Done(copy) => {
                    top.building.set(top.next, copy);
                    top.next += 1;
                }
                Level::Scalar => top.next += 1, // the copy already holds it
                Level::Read => return Ok(None),
            }
        }
    }

    /// The child the walk stopped before ([`Walk::run`]).
    fn next_child(&self) -> Option<&Value> {
        self.stack.last().and_then(|top| top.building.child(top.next))
    }

    /// Put `copy`, the copy of the child the walk stopped before, in its place.
    fn deliver(&mut self, copy: Value) {
        if let Some(top) = self.stack.last_mut() {
            top.building.set(top.next, copy);
            top.next += 1;
        }
    }

    /// Give the stack's room back to the pool (a failed walk's partial copies are dropped).
    fn end(mut self, pool: &mut Pool) {
        self.stack.clear();
        if self.stack.capacity() <= POOL_FRAMES {
            pool.frames = self.stack;
        }
    }
}

/// The copy of `root`'s children for a deep copy (which reads no file, so never stops).
fn copy_walk(root_addr: Option<usize>, root: Building, pool: &mut Pool) -> Result<Building, TeeError> {
    let mut walk = Walk::new(root_addr, root, pool)?;
    let walked = walk.run(CopyMode::Deep, pool);
    walk.end(pool);
    Ok(walked?.unwrap_or(Building::Arr(Vec::new()))) // `None` never: nothing to read
}

/// The children of a container no one else holds, taken out to be copied in place
/// ([`Value::into_copy`]).
enum Kids {
    Obj(Vec<(Str, Value)>),
    Arr(Vec<Value>),
}

impl Kids {
    fn get_mut(&mut self, i: usize) -> Option<&mut Value> {
        match self {
            Kids::Obj(entries) => entries.get_mut(i).map(|(_, v)| v),
            Kids::Arr(items) => items.get_mut(i),
        }
    }

    /// The index of the first container child from `i` on (the length if there is none).
    fn next_container(&self, i: usize) -> usize {
        let found = match self {
            Kids::Obj(entries) => entries.get(i..).and_then(|rest| rest.iter().position(|(_, v)| v.is_container())),
            Kids::Arr(items) => items.get(i..).and_then(|rest| rest.iter().position(Value::is_container)),
        };
        match found {
            Some(k) => i + k,
            None => match self {
                Kids::Obj(entries) => entries.len(),
                Kids::Arr(items) => items.len(),
            },
        }
    }
}

/// What [`open_unique`] found.
enum Opened {
    /// A scalar, or a container that is its own copy as it is now.
    Done,
    /// A container someone else holds too: it must be copied.
    Shared,
    /// A container no one else holds, its children to be copied in place.
    Kids(Kids),
}

/// Prepare an in-place copy of `v` ([`Value::into_copy`]): a `FILE_LINES` array no one else holds
/// becomes what Java's `LazyLines.copy()` makes of it — itself while not read, a plain array of
/// the same elements once read (shallow) — a unique container with no container inside is its
/// own copy, and any other unique container gives up its children.
fn open_unique(v: &mut Value) -> Opened {
    match v {
        Value::Object(h) => match h.unique_mut() {
            Some(o) if o.values().any(Value::is_container) => Opened::Kids(Kids::Obj(std::mem::take(&mut o.entries))),
            Some(_) => Opened::Done,
            None => Opened::Shared,
        },
        Value::Array(h) => match h.unique_mut() {
            None => Opened::Shared,
            Some(a) => match a.lines.as_ref().map(|l| l.loaded()) {
                Some(true) => {
                    a.lines = None;
                    Opened::Done
                }
                Some(false) => Opened::Done,
                None if a.items.iter().any(Value::is_container) => Opened::Kids(Kids::Arr(std::mem::take(&mut a.items))),
                None => Opened::Done,
            },
        },
        _ => Opened::Done,
    }
}

/// Give a container prepared by [`open_unique`] its (copied) children back, in the same order
/// (an object's key index stays valid).
fn close_unique(v: &mut Value, kids: Kids) {
    match (v, kids) {
        (Value::Object(h), Kids::Obj(entries)) => {
            if let Some(o) = h.unique_mut() {
                o.entries = entries;
            }
        }
        (Value::Array(h), Kids::Arr(items)) => {
            if let Some(a) = h.unique_mut() {
                a.items = items;
            }
        }
        _ => {}
    }
}

/// A walk's current root-to-node path of containers, to stop at a value that contains itself
/// (see the module docs) instead of walking it forever — at the cost of one comparison a step.
///
/// A depth-first walk over such a value never ends: it descends forever along one path, and
/// since a value has finitely many containers, that path repeats, from some depth `d` on, every
/// `n` levels. The path keeps the containers at the depths 1, 2, 4, 8, … (Brent's cycle
/// detection) and compares each container entered with the one at the deepest of these: once
/// that depth is at least `d` and `n`, the container comes back within it, and the walk fails
/// with [`CONTAINS_ITSELF`]. Nothing else is ever reported: a container met again on the path
/// is inside itself. The walk has done all it can observably do by then (read a `FILE_LINES`
/// array, fail on one): from its first container met again on, it only repeats itself.
pub(crate) struct Path<K> {
    /// The number of containers on the path.
    depth: usize,
    /// The containers at the depths 1, 2, 4, … 128 of the path, then 256, 512, … in `more` —
    /// those up to the depth belong to the path, the deepest one is the reference.
    marks: [K; 8],
    more: Vec<K>,
}

impl<K: Copy + Eq + Default> Path<K> {
    pub(crate) fn new() -> Path<K> {
        Path { depth: 0, marks: [K::default(); 8], more: Vec::new() }
    }

    /// Enter the container `key`; [`CONTAINS_ITSELF`] when it is the container at the deepest
    /// power-of-two depth of the path.
    #[inline]
    pub(crate) fn push(&mut self, key: K) -> Result<(), TeeError> {
        // one mark per power of two up to the depth
        let marked = (usize::BITS - self.depth.leading_zeros()) as usize;
        if marked > 0 && self.mark(marked - 1) == Some(key) {
            return Err(TeeError::new(CONTAINS_ITSELF));
        }
        self.depth += 1;
        if self.depth.is_power_of_two() {
            match marked.checked_sub(self.marks.len()) {
                None => self.marks[marked] = key,
                Some(i) if i < self.more.len() => self.more[i] = key,
                Some(_) => self.more.push(key), // marks are made in order: `i` is the length
            }
        }
        Ok(())
    }

    /// Leave the innermost container.
    #[inline]
    pub(crate) fn pop(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn mark(&self, i: usize) -> Option<K> {
        match i.checked_sub(self.marks.len()) {
            None => self.marks.get(i).copied(),
            Some(i) => self.more.get(i).copied(),
        }
    }
}

// ---- drop ------------------------------------------------------------------------------------

/// Values are torn down iteratively. A value can nest arbitrarily deep (a host can hand one in,
/// `JSON_PARSE` nests 1,000 levels, `a = [a]` in a loop adds one level per iteration), and the
/// compiler's recursive drop glue would overflow the native stack — or V8's call stack on wasm,
/// at about 4,800 levels — long before such a value is large. Code must therefore not move fields
/// out of a `Value` by pattern (`match v { Value::Array(a) => … }` with `v` by value); match on
/// `&v` and clone the handle. The emptied cells (and small element buffers) of the containers torn
/// down go to the thread's pool of recycled cells, for the next containers the thread makes.
impl Drop for Value {
    fn drop(&mut self) {
        // a scalar, or a container someone else holds too: dropping one handle only decrements it
        if !self.maybe_unique() {
            return;
        }
        // in place: a container that is not kept is freed by its drop glue once this returns
        if with_pool(|pool| tear_down(self, Some(pool))).is_none() {
            // the pool is in use (a value dropped during a walk) or gone (the thread is ending)
            tear_down(self, None);
        }
    }
}

/// Take a container no one else holds apart, and the nested containers no one else holds, one
/// by one: each is emptied ([`take_apart`]), so its drop glue is shallow, and its cell goes to
/// `pool` while the pool keeps cells of its kind ([`Pool`]).
fn tear_down(root: &mut Value, mut pool: Option<&mut Pool>) {
    // the nested containers still to tear down: the next one, and the others (a chain —
    // `a = [a]`, a linked list — and a container of flat ones never need the others; the pool
    // keeps the stack's room between teardowns)
    let mut others = pool.as_deref_mut().map(|p| std::mem::take(&mut p.others)).unwrap_or_default();
    let mut next = take_apart(root, &mut others, pool.as_deref_mut());
    while let Some(mut v) = next.take().or_else(|| others.pop()) {
        next = take_apart(&mut v, &mut others, pool.as_deref_mut());
        if matches!(v, Value::Null) {
            std::mem::forget(v); // its cell was kept: nothing left to drop
        }
        // else `v` drops here, empty: its drop glue is shallow
    }
    if let Some(pool) = pool {
        if others.capacity() <= POOL_FRAMES {
            pool.others = others;
        }
    }
}

/// Empty a container held by no one else: its scalars are dropped, and its nested arrays and
/// objects are moved out — the first one found is returned, the others go to `out`. Its cell
/// and buffer then go to `pool` if it keeps them, leaving `Null` in `v`. A shared container is
/// left alone: dropping one handle only decrements it. (A container that contains itself is
/// never freed — see the module docs.)
#[inline(always)]
fn take_apart(v: &mut Value, out: &mut Vec<Value>, pool: Option<&mut Pool>) -> Option<Value> {
    let mut first = None;
    let mut nested = |item: Value| {
        if item.is_container() {
            match first {
                None => first = Some(item),
                Some(_) => out.push(item),
            }
        }
    };
    match v {
        Value::Array(a) => {
            if !a.maybe_unique() {
                return None;
            }
            let (arr, poisoned) = a.unique_cell()?;
            while let Some(item) = arr.items.pop() {
                nested(item);
            }
            if let Some(pool) = pool.filter(|p| !poisoned && p.arrays.len() < p.made_arrays) {
                arr.lines = None;
                pool.keep_items(std::mem::take(&mut arr.items));
                pool.arrays.push(std::mem::replace(v, Value::Null));
            }
        }
        Value::Object(o) => {
            if !o.maybe_unique() {
                return None;
            }
            let (obj, poisoned) = o.unique_cell()?;
            while let Some((_, item)) = obj.entries.pop() {
                nested(item);
            }
            if let Some(pool) = pool.filter(|p| !poisoned && p.objects.len() < p.made_objects) {
                obj.index = None;
                obj.result = false;
                pool.keep_entries(std::mem::take(&mut obj.entries));
                pool.objects.push(std::mem::replace(v, Value::Null));
            }
        }
        _ => {}
    }
    first
}

// ---- recycled cells ----------------------------------------------------------------------------

/// The most cells of each kind (arrays, objects) one thread keeps ([`Pool`]).
const POOL_CELLS: usize = 16_384;

/// The rooms (1 to this many elements) of the buffers the pool keeps, each on a stack of its own:
/// a buffer is kept, and reused, only at exactly its room ([`Pool`]).
const POOL_ROOM: usize = 3;

/// The most frames a kept copy-walk stack (or values a kept teardown stack) has room for.
const POOL_FRAMES: usize = 4096;

/// The name of the engine's helper threads of blocking work (`coop::pool` names its threads
/// with it), which have no pool (a test here runs a blocking external on one).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const HELPER_THREAD: &str = "propertee-blocking";

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    /// This thread's recycled cells (see [`Pool`]); none on a helper thread of blocking work.
    static POOL: Option<RefCell<Pool>> =
        (std::thread::current().name() != Some(HELPER_THREAD)).then(|| RefCell::new(Pool::new()));
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    /// The instance's recycled cells (see [`Pool`]).
    static POOL: Option<RefCell<Pool>> = const { Some(RefCell::new(Pool::new())) };
}

/// `f` with this thread's [`Pool`]; `None` while the pool is in use (a value dropped while it
/// is), gone (the thread is ending) or absent (a helper thread of blocking work).
#[inline]
fn with_pool<R>(f: impl FnOnce(&mut Pool) -> R) -> Option<R> {
    POOL.try_with(|slot| slot.as_ref()?.try_borrow_mut().ok().map(|mut pool| f(&mut pool))).ok().flatten()
}

/// The cells and element buffers of the containers this thread tore down, kept for the next
/// ones it makes. A store drops the value it replaces and copies the one it stores — `a = [a]`,
/// `p = p.next` or `c = b` in a loop drops and copies a whole value per iteration — so freeing
/// and allocating two blocks per container (its cell and its elements) would otherwise take
/// about half of the time of a copy.
///
/// Only a container no one else holds is kept (its drop is the last), and only once its lock is
/// known to be unpoisoned, emptied: no elements, no `FILE_LINES` recipe or load state, no
/// Result brand, no key index — an unlocked cell no other handle reaches, as from
/// [`Handle::new`]. A container made from it is indistinguishable from a new one (it has a dead
/// container's address, which a new one may have as well).
///
/// It keeps what the thread's own work takes again:
/// - Every container made on this thread through this module — [`Value::array`],
///   [`Value::object`], [`Value::file_lines`], a copy — takes a kept cell whenever there is one.
///   None is made while the pool is in use and cannot give one, because host code does not run
///   then (a materialize reads `FILE_LINES` files with the pool released, see [`copy_value`];
///   only a host's own `LinesIo` can, when a teardown drops it). So the cells kept and those
///   containers alive never outnumber the most of them ever alive at once.
/// - A cell is kept only while the pool holds fewer of its kind than the thread has made
///   (`made_arrays`, `made_objects`: the cells it had none of to give). The thread's own
///   containers never reach that limit — each took a kept cell or one made for it — but a
///   container made elsewhere (on another thread, by a host through [`Handle::new`], by host
///   code while the pool is in use) is kept only in place of one of the thread's own that is
///   gone (freed on another thread, or not kept). So a thread that only frees what others made
///   (a host thread dropping an `Outcome`) keeps none.
/// - Buffers are kept by exact room (1, 2 or 3 elements: rooms `Vec` growth never produces, it
///   grows to 4 or more, so a buffer cannot grow into a kept room), and a container made with a
///   buffer of a kept room from outside the pool (a literal, a builtin's result: the interpreter
///   allocates those) frees one kept buffer of that room. So, room by room, the buffers kept
///   and alive never outnumber the most ever alive at once either. (Kept untied, buffers of
///   literals would flow in faster than copies take them out and fill the pool a little more on
///   every repetition.)
///
/// So a thread that repeats the same work of its own (a run's thread, a wasm instance running
/// the same runs again) finds the pool as the first pass left it (the ABI fuzzer checks that
/// memory stops growing).
///
/// Bounded per thread: [`POOL_CELLS`] cells of each kind (an array's is 64 bytes, an object's
/// 72 on 64-bit targets) and as many buffers, with room for at most [`POOL_ROOM`] elements
/// (24 bytes each; an object's entries 40), so at most about 9 MiB with the pool's own vectors
/// (about half on wasm32). A thread's pool is freed when the thread ends; nothing bounds the
/// pools of all threads together. The blocking entry points run each run on a thread of their
/// own, so a run's pool ends with the run; a long-lived thread that runs scripts (a host's own
/// poll thread, a wasm instance) keeps up to the bound. The engine's helper threads of blocking
/// work (named `propertee-blocking`) have none: they free the arguments of blocking calls, and
/// up to 16 of them wait idle, process-wide, for seconds — each would keep a full pool meanwhile.
struct Pool {
    /// `Value::Array`s, each a clean cell held by nothing else.
    arrays: Vec<Value>,
    /// `Value::Object`s, likewise.
    objects: Vec<Value>,
    /// The array cells this pool had none of to give (so the thread made them), up to
    /// [`POOL_CELLS`]: the most it keeps.
    made_arrays: usize,
    /// Likewise, for objects.
    made_objects: usize,
    /// Empty buffers by room; at most [`POOL_CELLS`] in all.
    items: Rooms<Value>,
    /// Likewise, for objects.
    entries: Rooms<(Str, Value)>,
    /// The (empty) frame stack of the last copy walk, for the next one.
    frames: Vec<Frame>,
    /// The (empty) stack of the last teardown, for the next one.
    others: Vec<Value>,
}

impl Pool {
    const fn new() -> Pool {
        Pool {
            arrays: Vec::new(),
            objects: Vec::new(),
            made_arrays: 0,
            made_objects: 0,
            items: Rooms::new(),
            entries: Rooms::new(),
            frames: Vec::new(),
            others: Vec::new(),
        }
    }

    /// A kept array cell; `None` when there is none, and the thread makes one (counted).
    #[inline(always)]
    fn array_cell(&mut self) -> Option<Value> {
        let cell = self.arrays.pop();
        if cell.is_none() && self.made_arrays < POOL_CELLS {
            self.made_arrays += 1;
        }
        cell
    }

    /// [`Pool::array_cell`] for an object.
    #[inline(always)]
    fn object_cell(&mut self) -> Option<Value> {
        let cell = self.objects.pop();
        if cell.is_none() && self.made_objects < POOL_CELLS {
            self.made_objects += 1;
        }
        cell
    }

    /// An empty buffer with room for exactly `n` elements: a kept one when there is one.
    #[inline(always)]
    fn items(&mut self, n: usize) -> Vec<Value> {
        self.items.take(n)
    }

    /// [`Pool::items`] for an object's entries.
    #[inline(always)]
    fn entries(&mut self, n: usize) -> Vec<(Str, Value)> {
        self.entries.take(n)
    }

    /// Keep an emptied buffer if its room is a kept one and there is room in the pool.
    #[inline(always)]
    fn keep_items(&mut self, items: Vec<Value>) {
        self.items.keep(items);
    }

    #[inline(always)]
    fn keep_entries(&mut self, entries: Vec<(Str, Value)>) {
        self.entries.keep(entries);
    }

    /// A cell for an array made with a buffer of `room` from outside the pool, which frees one
    /// kept buffer of that room (see [`Pool`]).
    fn made_items(&mut self, room: usize) -> Option<Value> {
        drop(self.items.pop(room));
        self.array_cell()
    }

    /// [`Pool::made_items`] for an object.
    fn made_entries(&mut self, room: usize) -> Option<Value> {
        drop(self.entries.pop(room));
        self.object_cell()
    }
}

/// Kept, empty buffers by room ([`Pool`]): room 1, the most common (a chain's level, `[a]`,
/// `{"k": v}`), on a stack of its own, rooms 2 to [`POOL_ROOM`] in `more`.
struct Rooms<T> {
    one: Vec<Vec<T>>,
    more: [Vec<Vec<T>>; POOL_ROOM - 1],
    /// Buffers kept, in all.
    kept: usize,
}

impl<T> Rooms<T> {
    const fn new() -> Rooms<T> {
        Rooms { one: Vec::new(), more: [const { Vec::new() }; POOL_ROOM - 1], kept: 0 }
    }

    /// A kept buffer with room for exactly `room` elements.
    #[inline(always)]
    fn pop(&mut self, room: usize) -> Option<Vec<T>> {
        let stack = match room {
            1 => &mut self.one,
            _ => self.more.get_mut(room.wrapping_sub(2))?,
        };
        let b = stack.pop()?;
        self.kept -= 1;
        Some(b)
    }

    /// An empty buffer with room for exactly `n` elements: a kept one when there is one.
    #[inline(always)]
    fn take(&mut self, n: usize) -> Vec<T> {
        self.pop(n).unwrap_or_else(|| Vec::with_capacity(n))
    }

    /// Keep an emptied buffer if its room is a kept one and fewer than [`POOL_CELLS`] are kept.
    #[inline(always)]
    fn keep(&mut self, b: Vec<T>) {
        if self.kept >= POOL_CELLS {
            return;
        }
        let stack = match b.capacity() {
            1 => &mut self.one,
            room => match self.more.get_mut(room.wrapping_sub(2)) {
                Some(stack) => stack,
                None => return,
            },
        };
        stack.push(b);
        self.kept += 1;
    }
}

/// A plain array holding `items`, in `cell` (a kept one, [`Pool`]) or a new one.
#[inline(always)]
fn filled_array(cell: Option<Value>, items: Vec<Value>) -> Value {
    if let Some(mut cell) = cell {
        if let Value::Array(h) = &mut cell {
            if let Some(arr) = h.unique_mut() {
                // a kept cell is clean (see `Pool`): only its (empty, unallocated) buffer changes
                arr.items = items;
                return cell;
            }
        }
    }
    Value::Array(Handle::new(Arr::new(items)))
}

/// A `FILE_LINES` array over `lines`, not read yet, in `cell` (a kept one, [`Pool`]) or a new one.
fn filled_lines(cell: Option<Value>, lines: LazyLines) -> Value {
    if let Some(mut cell) = cell {
        if let Value::Array(h) = &mut cell {
            if let Some(arr) = h.unique_mut() {
                *arr = Arr::file_lines(lines);
                return cell;
            }
        }
    }
    Value::Array(Handle::new(Arr::file_lines(lines)))
}

/// An object holding `obj`, in `cell` (a kept one, [`Pool`]) or a new one.
#[inline(always)]
fn filled_object(cell: Option<Value>, obj: Obj) -> Value {
    if let Some(mut cell) = cell {
        if let Value::Object(h) = &mut cell {
            if let Some(o) = h.unique_mut() {
                *o = obj;
                return cell;
            }
        }
    }
    Value::Object(Handle::new(obj))
}

// ---- Debug -----------------------------------------------------------------------------------

/// Nesting shown by `Debug` before it abbreviates (`{…}` / `[…]`). `Debug` recurses (unlike the
/// other walks), so this also bounds its native stack.
const DEBUG_DEPTH: usize = 64;

/// Containers one `Debug` shows before it abbreviates the rest (`{…}` / `[…]`). A value can hold
/// one container in many places (a host can build one, and so can Java's shallow copy of a loaded
/// `FILE_LINES` array): two places per level would otherwise print 2^64 containers.
const DEBUG_CONTAINERS: usize = 100_000;

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        debug_value(self, f, 0, &DebugWalk::new())
    }
}

/// One `Debug` of a value: the containers on the path from the root to the one being shown (a
/// container met again inside itself shows as `{<cycle>}` / `[<cycle>]`), and how many more
/// containers it shows ([`DEBUG_CONTAINERS`]).
struct DebugWalk {
    path: RefCell<Vec<usize>>,
    left: Cell<usize>,
}

impl DebugWalk {
    fn new() -> DebugWalk {
        DebugWalk { path: RefCell::new(Vec::new()), left: Cell::new(DEBUG_CONTAINERS) }
    }

    /// How a non-empty container at `depth` shows: `Some(abbreviation)`, or `None` to show it (and
    /// it is entered: [`DebugWalk::leave`] once it is shown).
    fn enter(&self, addr: usize, depth: usize, object: bool) -> Option<&'static str> {
        if self.path.borrow().contains(&addr) {
            return Some(if object { "{<cycle>}" } else { "[<cycle>]" });
        }
        if depth >= DEBUG_DEPTH || self.left.get() == 0 {
            return Some(if object { "{…}" } else { "[…]" });
        }
        self.left.set(self.left.get() - 1);
        self.path.borrow_mut().push(addr);
        None
    }

    fn leave(&self) {
        self.path.borrow_mut().pop();
    }
}

/// A value at a nesting depth of one `Debug`.
struct Nested<'a> {
    v: &'a Value,
    depth: usize,
    walk: &'a DebugWalk,
}

impl fmt::Debug for Nested<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        debug_value(self.v, f, self.depth, self.walk)
    }
}

fn debug_value(v: &Value, f: &mut fmt::Formatter<'_>, depth: usize, walk: &DebugWalk) -> fmt::Result {
    let nested = |v| Nested { v, depth: depth + 1, walk };
    match v {
        Value::Int(i) => write!(f, "Int({i})"),
        Value::Dec(d) => write!(f, "Dec({d:?})"),
        Value::Str(s) => write!(f, "Str({s:?})"),
        Value::Bool(b) => write!(f, "Bool({b})"),
        Value::Null => f.write_str("Null"),
        Value::Object(o) => {
            let (result, entries) = {
                let g = o.lock();
                (g.is_result(), g.iter().map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>())
            };
            if result {
                f.write_str("Result")?;
            }
            if entries.is_empty() {
                return f.write_str("{}");
            }
            if let Some(abbreviated) = walk.enter(o.addr(), depth, true) {
                return f.write_str(abbreviated);
            }
            let shown = f.debug_map().entries(entries.iter().map(|(k, v)| (&**k, nested(v)))).finish();
            walk.leave();
            shown
        }
        Value::Array(a) => {
            let items = {
                let g = a.lock();
                match g.unread() {
                    Some(lazy) => return write!(f, "Lines({:?})", lazy.path()),
                    None => g.items.clone(),
                }
            };
            if items.is_empty() {
                return f.write_str("[]");
            }
            if let Some(abbreviated) = walk.enter(a.addr(), depth, false) {
                return f.write_str(abbreviated);
            }
            let shown = f.debug_list().entries(items.iter().map(nested)).finish();
            walk.leave();
            shown
        }
    }
}

impl From<i32> for Value {
    fn from(i: i32) -> Value {
        Value::Int(i64::from(i))
    }
}

impl From<f64> for Value {
    fn from(d: f64) -> Value {
        Value::Dec(d)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::Str(s.into())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::Str(s.into())
    }
}

impl From<Text> for Value {
    fn from(s: Text) -> Value {
        Value::Str(s)
    }
}

impl From<Obj> for Value {
    fn from(o: Obj) -> Value {
        Value::object(o)
    }
}

impl From<Vec<Value>> for Value {
    fn from(v: Vec<Value>) -> Value {
        Value::array(v)
    }
}

/// `Values.valuesEqual` — structural equality for `==` / `!=`: identity first (Java `a == b`),
/// numbers by value (`1 == 1.0`), objects deeply and order-insensitively (`null` is the empty
/// object: `null == {}`, spec v0.41.0), arrays deeply in order.
pub fn values_equal(a: &Value, b: &Value) -> Result<bool, TeeError> {
    format::values_equal(a, b)
}

/// Above this many entries an [`Obj`] keeps a hash index; below it a linear scan is faster.
const INDEX_THRESHOLD: usize = 8;

/// An insertion-ordered string-keyed map (Java `LinkedHashMap<String,Object>`), optionally
/// carrying the genuine-Result brand (Java `TeeResult`): the contents of an object ([`ObjRef`]),
/// and the interpreter's scopes.
///
/// `insert` of an existing key replaces the value in place (keeps its position), like
/// `LinkedHashMap.put`; `remove` keeps the order of the remaining entries. `Clone` is shallow
/// (Java `new LinkedHashMap<>(map)`): the values are aliases.
#[derive(Clone, Default)]
pub struct Obj {
    entries: Vec<(Str, Value)>,
    /// Boxed: most objects are small, and an object's cell is made (or recycled) per copy (the
    /// map's 48-byte header would double an `Obj`, and every frame of a copy walk with it).
    #[allow(clippy::box_collection)]
    index: Option<Box<HashMap<Str, usize>>>,
    result: bool,
}

impl Obj {
    /// An empty map.
    pub fn new() -> Obj {
        Obj::default()
    }

    /// An empty map with room for `n` entries.
    pub fn with_capacity(n: usize) -> Obj {
        Obj { entries: Vec::with_capacity(n), index: None, result: false }
    }

    /// An empty object carrying the genuine-Result brand (only `value::result` and `OK`/`ERR`
    /// create these; copies and field mutation keep the brand; JSON never produces it).
    pub fn new_result() -> Obj {
        Obj { entries: Vec::with_capacity(3), index: None, result: true }
    }

    /// Carries the genuine-Result brand (Java `instanceof TeeResult`)?
    pub fn is_result(&self) -> bool {
        self.result
    }

    /// Set or clear the genuine-Result brand.
    pub fn set_result(&mut self, brand: bool) {
        self.result = brand;
    }

    /// The number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// No entries?
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn position(&self, key: &str) -> Option<usize> {
        match &self.index {
            Some(ix) => ix.get(key).copied(),
            None => self.entries.iter().position(|(k, _)| &**k == key),
        }
    }

    /// Java `containsKey`.
    pub fn contains_key(&self, key: &str) -> bool {
        self.position(key).is_some()
    }

    /// The value under `key`.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.position(key).map(|i| &self.entries[i].1)
    }

    /// The value under `key`, to replace in place.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        match self.position(key) {
            Some(i) => Some(&mut self.entries[i].1),
            None => None,
        }
    }

    /// `LinkedHashMap.put`: replace in place, or append. Returns the previous value.
    pub fn insert(&mut self, key: impl Into<Str>, value: Value) -> Option<Value> {
        let key: Str = key.into();
        if let Some(i) = self.position(&key) {
            return Some(std::mem::replace(&mut self.entries[i].1, value));
        }
        let pos = self.entries.len();
        if let Some(ix) = &mut self.index {
            ix.insert(key.clone(), pos);
        }
        self.entries.push((key, value));
        if self.index.is_none() && self.entries.len() > INDEX_THRESHOLD {
            self.rebuild_index();
        }
        None
    }

    /// Remove a key, keeping the order of the others.
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let i = self.position(key)?;
        let (_, v) = self.entries.remove(i);
        if self.entries.len() > INDEX_THRESHOLD {
            self.rebuild_index();
        } else {
            self.index = None;
        }
        Some(v)
    }

    fn rebuild_index(&mut self) {
        let mut ix = HashMap::with_capacity(self.entries.len());
        for (i, (k, _)) in self.entries.iter().enumerate() {
            ix.insert(k.clone(), i);
        }
        self.index = Some(Box::new(ix));
    }

    /// Remove every entry (the Result brand stays).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.index = None;
    }

    /// Entries in insertion order.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&Str, &Value)> + ExactSizeIterator {
        self.entries.iter().map(|(k, v)| (k, v))
    }

    /// Mutable values in insertion order (keys are immutable).
    pub fn iter_mut(&mut self) -> impl DoubleEndedIterator<Item = (&Str, &mut Value)> + ExactSizeIterator {
        self.entries.iter_mut().map(|(k, v)| (&*k, v))
    }

    /// Keys in insertion order.
    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &Str> + ExactSizeIterator {
        self.entries.iter().map(|(k, _)| k)
    }

    /// Values in insertion order.
    pub fn values(&self) -> impl DoubleEndedIterator<Item = &Value> + ExactSizeIterator {
        self.entries.iter().map(|(_, v)| v)
    }

    /// The `i`-th entry in insertion order.
    pub fn get_index(&self, i: usize) -> Option<(&Str, &Value)> {
        self.entries.get(i).map(|(k, v)| (k, v))
    }

    /// `Values.deepCopy` of a map: the same keys in the same order, each value deep-copied
    /// ([`Value::deep_copy`]) — e.g. a `multi` block's snapshot of the globals.
    pub fn deep_copy(&self) -> Result<Obj, TeeError> {
        // a map that is no value's contents (a scope) has no address to track
        let walk = |pool: &mut Pool| copy_walk(None, Building::Obj(self.clone()), pool);
        match with_pool(walk).unwrap_or_else(|| walk(&mut Pool::new()))? {
            Building::Obj(o) => Ok(o),
            Building::Arr(_) => Ok(Obj::new()), // never: the walk returns its root's kind
        }
    }
}

impl fmt::Debug for Obj {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter().map(|(k, v)| (&**k, v))).finish()
    }
}

impl<K: Into<Str>> FromIterator<(K, Value)> for Obj {
    fn from_iter<I: IntoIterator<Item = (K, Value)>>(iter: I) -> Obj {
        let mut o = Obj::new();
        for (k, v) in iter {
            o.insert(k, v);
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obj_keeps_insertion_order_and_replaces_in_place() {
        let mut o = Obj::new();
        for i in 0..20 {
            o.insert(format!("k{i}"), Value::Int(i));
        }
        o.insert("k3", Value::Int(99));
        assert_eq!(o.len(), 20);
        assert_eq!(o.get_index(3).map(|(k, _)| &**k), Some("k3"));
        assert!(matches!(o.get("k3"), Some(Value::Int(99))));
        assert!(o.remove("k0").is_some());
        assert_eq!(o.keys().next().map(|k| &**k), Some("k1"));
        assert!(matches!(o.get("k19"), Some(Value::Int(19))));
        for i in 1..15 {
            o.remove(&format!("k{i}"));
        }
        assert_eq!(o.len(), 5);
        assert!(matches!(o.get("k17"), Some(Value::Int(17))));
    }

    /// Deeper than any native or wasm stack could take recursively.
    fn deep(depth: usize, leaf: Value) -> Value {
        let mut v = leaf;
        for i in 0..depth {
            v = if i % 2 == 0 {
                Value::array(vec![Value::Int(1), v])
            } else {
                let mut o = Obj::new();
                o.insert("k", v);
                Value::object(o)
            };
        }
        v
    }

    #[test]
    fn deep_values_drop_copy_and_scan_iteratively() {
        // runs on the 2 MiB test thread: recursive drop glue overflows at a few thousand levels
        let v = deep(1_000_000, Value::Int(0));
        assert!(!v.contains_lines());
        let shared = v.clone();
        drop(v);
        assert!(matches!(shared, Value::Object(_) | Value::Array(_)));
        drop(shared);
        let d = deep(200_000, Value::Null);
        let copy = d.deep_copy().expect("deep copy");
        assert!(!copy.same(&d));
        let kept = d.clone();
        let stored = d.into_copy().expect("store copy of a shared value");
        assert!(!stored.same(&kept));
        drop(kept);
        let reused = stored.clone();
        drop(reused);
        let fresh = deep(200_000, Value::Null);
        let addr = fresh.addr();
        let stored = fresh.into_copy().expect("store copy of a fresh value");
        assert_eq!(stored.addr(), addr, "a value no one else holds is its own copy");
        let m = copy.materialize().expect("materialize");
        drop(copy);
        drop(m);
        drop(stored);
    }

    #[test]
    fn clones_alias_and_deep_copies_do_not() {
        let inner = Value::array(vec![Value::Int(1), Value::Int(2)]);
        let outer = Value::array(vec![inner.clone(), Value::from("x"), inner.clone()]);
        let alias = outer.clone();
        assert!(alias.same(&outer));
        let copy = outer.deep_copy().expect("copy");
        let materialized = outer.materialize().expect("materialize");
        inner.array_ref().expect("array").set(0, Value::Int(9)).expect("set");
        let show = |v: &Value| format::display(v).expect("display");
        assert_eq!(show(&alias), "[ [ 9, 2 ], 'x', [ 9, 2 ] ]");
        assert_eq!(show(&copy), "[ [ 1, 2 ], 'x', [ 1, 2 ] ]");
        assert_eq!(show(&materialized), "[ [ 1, 2 ], 'x', [ 1, 2 ] ]");
        // the copy's two elements are two copies (Java copies a shared element once per place)
        let items = copy.as_array().expect("read").expect("array");
        assert!(!items[0].same(&items[2]));
    }

    #[test]
    fn a_store_copy_reuses_only_what_no_one_else_holds() {
        let shared = Value::array(vec![Value::Int(1)]);
        let fresh_inner = Value::array(vec![Value::Int(2)]);
        let inner_addr = fresh_inner.addr();
        let outer = Value::array(vec![shared.clone(), fresh_inner, shared.clone()]);
        let outer_addr = outer.addr();
        let stored = outer.into_copy().expect("copy");
        assert_eq!(stored.addr(), outer_addr);
        let items = stored.as_array().expect("read").expect("array");
        assert!(!items[0].same(&shared) && !items[2].same(&shared));
        assert!(!items[0].same(&items[2]));
        assert_eq!(items[1].addr(), inner_addr);
        shared.array_ref().expect("array").set(0, Value::Int(5)).expect("set");
        assert_eq!(format::display(&stored).expect("display"), "[ [ 1 ], [ 2 ], [ 1 ] ]");
        // a shared root is copied
        let alias = stored.clone();
        let again = alias.into_copy().expect("copy");
        assert!(!again.same(&stored));
    }

    #[test]
    fn copies_keep_the_result_brand() {
        let r = result::ok(Value::array(vec![Value::Int(1)]));
        assert!(r.deep_copy().expect("copy").is_result());
        assert!(r.materialize().expect("materialize").is_result());
        assert!(r.clone().into_copy().expect("copy").is_result());
        assert!(r.into_copy().expect("copy").is_result());
        let o = Obj::from_iter([("r", result::ok(Value::Int(1)))]).deep_copy().expect("copy");
        assert!(o.get("r").is_some_and(Value::is_result));
    }

    #[test]
    fn walks_stop_at_a_value_that_contains_itself() {
        // only a shallow FILE_LINES copy can build this from a script; a host can directly
        let a = Value::empty_object();
        let b = Value::array(vec![a.clone()]);
        a.as_object().expect("object").insert("k", b.clone());
        assert_eq!(a.deep_copy().unwrap_err().message, CONTAINS_ITSELF);
        assert_eq!(a.clone().into_copy().unwrap_err().message, CONTAINS_ITSELF);
        assert_eq!(b.materialize().unwrap_err().message, CONTAINS_ITSELF);
        assert_eq!(format::display(&a).unwrap_err().message, CONTAINS_ITSELF);
        assert_eq!(format::json(&b).unwrap_err().message, CONTAINS_ITSELF);
        assert!(values_equal(&a, &a).expect("identity"));
        let c = Value::empty_object();
        let d = Value::array(vec![c.clone()]);
        c.as_object().expect("object").insert("k", d);
        assert_eq!(values_equal(&a, &c).unwrap_err().message, CONTAINS_ITSELF);
        assert!(!a.contains_lines());
        assert_eq!(format!("{a:?}"), r#"{"k": [{<cycle>}]}"#);
        // break the cycles so the test does not leak them
        a.as_object().expect("object").insert("k", Value::Null);
        c.as_object().expect("object").insert("k", Value::Null);
    }

    #[test]
    fn the_path_catches_every_cycle_and_nothing_else() {
        // a deep path with excursions that meet the same containers off the path: no error
        let mut p: Path<usize> = Path::new();
        for k in 0..20_000 {
            p.push(k).expect("a new container");
            for sibling in [k + 1, k + 2] {
                p.push(sibling).expect("a sibling");
                p.pop();
            }
        }
        for _ in 0..20_000 {
            p.pop();
        }
        p.push(7).expect("the path is empty again");
        // a path that repeats from depth `d` on every `n` levels fails within 2 * max(d, n) + n
        for d in [0usize, 1, 2, 5, 63, 64, 65, 300] {
            for n in [1usize, 2, 3, 7, 64, 129, 1000] {
                let mut p: Path<(usize, usize)> = Path::new();
                let key = |i: usize| if i < d { (i, 0) } else { (d + (i - d) % n, 1) };
                let failed = (0..10_000).find(|&i| p.push(key(i)).is_err());
                let at = failed.unwrap_or_else(|| panic!("d {d} n {n}: not caught"));
                assert!(at >= d + n && at <= 2 * d.max(n).next_power_of_two() + n, "d {d} n {n}: caught at {at}");
            }
        }
    }

    #[test]
    fn debug_shows_a_value_inside_itself_once() {
        // two ways back per level: without the path, the output would double on every level
        let a = Value::empty_object();
        let b = Value::array(vec![a.clone(), Value::Int(1)]);
        a.as_object().expect("object").insert("k", b.clone());
        a.as_object().expect("object").insert("j", b.clone());
        assert_eq!(format!("{a:?}"), r#"{"k": [{<cycle>}, Int(1)], "j": [{<cycle>}, Int(1)]}"#);
        assert_eq!(format!("{b:?}"), r#"[{"k": [<cycle>], "j": [<cycle>]}, Int(1)]"#);
        // a container held twice, but not inside itself, shows twice
        let g = Value::array(vec![Value::from("x")]);
        let twice = Value::array(vec![g.clone(), g.clone(), Value::empty_object(), Value::array(vec![])]);
        assert_eq!(format!("{twice:?}"), r#"[[Str("x")], [Str("x")], {}, []]"#);
        let pretty = "{\n    \"k\": [\n        {<cycle>},\n        Int(1),\n    ],\n    \"j\": [\n        {<cycle>},\n        Int(1),\n    ],\n}";
        assert_eq!(format!("{a:#?}"), pretty);
        a.as_object().expect("object").insert("k", Value::Null);
        a.as_object().expect("object").insert("j", Value::Null);
    }

    #[test]
    fn debug_of_a_container_held_in_many_places_stays_bounded() {
        // 61 containers in 2^60 places (no cycle): `Debug` stops showing them after its budget,
        // as it abbreviates past its depth
        let mut v = Value::array(vec![Value::Int(1)]);
        for _ in 0..60 {
            v = Value::array(vec![v.clone(), v]);
        }
        let shown = format!("{v:?}");
        assert!(shown.len() < 32 * DEBUG_CONTAINERS, "{} bytes", shown.len());
        let opened = shown.matches('[').count() - shown.matches("[…]").count();
        assert_eq!(opened, DEBUG_CONTAINERS, "every container shown counts");
        let deep = deep(100, Value::Int(0));
        let shown = format!("{deep:?}");
        assert_eq!(shown.matches('…').count(), 1, "abbreviated once, at depth {DEBUG_DEPTH}");
    }

    #[test]
    fn concurrent_walks_and_writes_share_one_container_safely() {
        // a helper thread reading a value (a blocking builtin, a host) while the engine writes
        // it: one lock at a time, so neither deadlocks, even with one handle held twice
        let child = Value::array(vec![Value::Int(0)]);
        let root = Value::array(vec![child.clone(), child.clone(), Value::object(Obj::from_iter([("c", child.clone())]))]);
        let readers: Vec<_> = (0..4)
            .map(|_| {
                let r = root.clone();
                std::thread::spawn(move || {
                    for _ in 0..200 {
                        let shown = format::display(&r).expect("display");
                        assert!(shown.starts_with("[ [ "), "{shown}");
                        format::json(&r).expect("json");
                        assert!(values_equal(&r, &r).expect("identity"));
                        let copy = r.deep_copy().expect("copy");
                        let items = copy.as_array().expect("read").expect("array");
                        assert!(!items[0].same(&items[1]), "a copy copies each place");
                    }
                })
            })
            .collect();
        for i in 0..200 {
            child.array_ref().expect("array").set(0, Value::Int(i)).expect("set");
            child.array_ref().expect("array").push(Value::Int(i)).expect("push");
        }
        for r in readers {
            r.join().expect("reader");
        }
        assert_eq!(child.array_len().expect("len"), Some(201));
    }

    #[test]
    fn a_poisoned_container_stays_usable() {
        let o = Value::object(Obj::from_iter([("k", Value::Int(1))]));
        let h = o.as_object().expect("object").clone();
        let r = std::thread::spawn(move || {
            let _guard = h.lock();
            panic!("a host panics while holding the lock");
        })
        .join();
        assert!(r.is_err());
        let obj = o.as_object().expect("object");
        obj.insert("k", Value::Int(2));
        assert_eq!(format::display(&o).expect("display"), "{ \"k\": 2 }");
        assert!(o.deep_copy().is_ok());
    }

    #[test]
    fn values_are_send_and_sync() {
        fn check<T: Send + Sync>() {}
        check::<Value>();
        check::<Obj>();
        check::<Arr>();
        check::<ObjRef>();
        check::<ArrRef>();
    }

    // ---- recycled cells (`Pool`) ---------------------------------------------------------------

    /// This thread's pool: kept arrays, objects, item buffers, entry buffers.
    fn pooled() -> (usize, usize, usize, usize) {
        with_pool(|p| (p.arrays.len(), p.objects.len(), p.items.kept, p.entries.kept)).expect("the pool")
    }

    /// Every kept cell and buffer is as `Handle::new` / `Vec::new` would make it (bar the room).
    fn assert_pool_clean() {
        with_pool(|p| {
            for v in &p.arrays {
                let Value::Array(h) = v else { panic!("an array cell holds {v:?}") };
                assert!(h.maybe_unique() && !h.0.is_poisoned());
                let a = h.lock();
                assert!(a.items.is_empty() && a.items.capacity() == 0 && a.lines.is_none());
            }
            for v in &p.objects {
                let Value::Object(h) = v else { panic!("an object cell holds {v:?}") };
                assert!(h.maybe_unique() && !h.0.is_poisoned());
                let o = h.lock();
                assert!(o.entries.is_empty() && o.entries.capacity() == 0 && o.index.is_none() && !o.result);
            }
            fn check<T>(rooms: &Rooms<T>) {
                let stacks = std::iter::once(&rooms.one).chain(&rooms.more);
                let mut kept = 0;
                for (k, stack) in stacks.enumerate() {
                    assert!(stack.iter().all(|b| b.is_empty() && b.capacity() == k + 1), "buffers of room {}", k + 1);
                    kept += stack.len();
                }
                assert_eq!(kept, rooms.kept);
                assert!(kept <= POOL_CELLS);
            }
            check(&p.items);
            check(&p.entries);
            assert!(p.frames.is_empty() && p.frames.capacity() <= POOL_FRAMES);
            assert!(p.others.is_empty() && p.others.capacity() <= POOL_FRAMES);
        })
        .expect("the pool");
    }

    /// The addresses of the containers of a (small, acyclic) value.
    fn containers(v: &Value, out: &mut HashSet<usize>) {
        if let Some(addr) = v.addr() {
            out.insert(addr);
        }
        match v {
            Value::Array(a) => a.to_vec().expect("read").iter().for_each(|c| containers(c, out)),
            Value::Object(o) => o.values().iter().for_each(|c| containers(c, out)),
            _ => {}
        }
    }

    /// A `FILE_LINES` file in memory.
    struct MemIo(&'static [u8]);

    impl lines::LinesIo for MemIo {
        fn stat(&self, _path: &str) -> std::io::Result<lines::LinesStat> {
            Ok(lines::LinesStat { exists: true, directory: false, size: self.0.len() as u64, modified: 0 })
        }

        fn read_at(&self, _path: &str, offset: u64, buf: &mut [u8]) -> std::io::Result<Option<usize>> {
            let rest = self.0.get(offset as usize..).unwrap_or_default();
            let n = rest.len().min(buf.len());
            buf[..n].copy_from_slice(&rest[..n]);
            Ok((n > 0).then_some(n))
        }

        fn rewrites(&self, _path: &str) -> u64 {
            0
        }

        fn load_limit(&self) -> u64 {
            lines::DEFAULT_LOAD_LIMIT
        }

        fn max_line(&self) -> usize {
            lines::DEFAULT_MAX_LINE
        }
    }

    /// A `FILE_LINES` file in memory whose reads run host code, as a host's file system does (on
    /// wasm32 the host may run other runs before it answers): each read notes whether the pool
    /// was free, and makes a container that outlives the read.
    struct HostIo {
        bytes: &'static [u8],
        rewrites: std::sync::atomic::AtomicU64,
        free: std::sync::Mutex<Vec<bool>>,
        made: std::sync::Mutex<Vec<Value>>,
    }

    impl HostIo {
        fn new(bytes: &'static [u8]) -> HostIo {
            HostIo { bytes, rewrites: 0.into(), free: Default::default(), made: Default::default() }
        }
    }

    impl lines::LinesIo for HostIo {
        fn stat(&self, path: &str) -> std::io::Result<lines::LinesStat> {
            MemIo(self.bytes).stat(path)
        }

        fn read_at(&self, path: &str, offset: u64, buf: &mut [u8]) -> std::io::Result<Option<usize>> {
            self.free.lock().expect("free").push(with_pool(|_| ()).is_some());
            self.made.lock().expect("made").push(Value::array(vec![Value::Int(offset as i64)]));
            MemIo(self.bytes).read_at(path, offset, buf)
        }

        fn rewrites(&self, _path: &str) -> u64 {
            self.rewrites.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn load_limit(&self) -> u64 {
            lines::DEFAULT_LOAD_LIMIT
        }

        fn max_line(&self) -> usize {
            lines::DEFAULT_MAX_LINE
        }
    }

    #[test]
    fn a_recycled_cell_carries_nothing_over() {
        // a loaded FILE_LINES array (its recipe, its load state, its lines)
        let lazy = LazyLines::open("mem.txt", Arc::new(MemIo(b"a\nb\n"))).expect("open");
        let lines = Value::file_lines(lazy);
        assert_eq!(format::display(&lines).expect("load"), "[ 'a', 'b' ]");
        let addr = lines.addr();
        drop(lines);
        assert_pool_clean();
        let a = Value::array(vec![]);
        assert_eq!(a.addr(), addr, "the cell is reused");
        let h = a.array_ref().expect("array");
        assert!(!h.is_file_lines() && h.is_loaded() && h.unread_lines().is_none());
        assert_eq!(h.len().expect("len"), 0);
        assert_eq!(format::display(&a).expect("display"), "[]");
        // a genuine Result with a key index (more than INDEX_THRESHOLD keys)
        let mut big = Obj::new_result();
        for i in 0..20 {
            big.insert(format!("k{i}"), Value::Int(i));
        }
        assert!(big.index.is_some());
        let r = Value::object(big);
        let addr = r.addr();
        drop(r);
        assert_pool_clean();
        let o = Value::empty_object();
        assert_eq!(o.addr(), addr, "the cell is reused");
        let h = o.as_object().expect("object");
        assert!(!h.is_result() && h.is_empty() && h.get("k3").is_none() && h.lock().index.is_none());
        h.insert("k3", Value::Int(1));
        assert_eq!(format::display(&o).expect("display"), "{ \"k3\": 1 }");
        // a copy into recycled cells keeps the brand where the source has it, and only there
        let src = Value::array(vec![result::ok(Value::Int(1)), Value::empty_object(), Value::file_lines(
            LazyLines::open("mem.txt", Arc::new(MemIo(b"x\n"))).expect("open"),
        )]);
        for _ in 0..3 {
            let copy = src.deep_copy().expect("copy");
            let items = copy.as_array().expect("read").expect("array");
            assert!(items[0].is_result() && !items[1].is_result());
            assert!(items[2].array_ref().is_some_and(|l| l.is_file_lines() && !l.is_loaded()));
            assert!(copy.array_ref().is_some_and(|c| !c.is_file_lines() && c.is_loaded()));
            drop(items);
            drop(copy);
            assert_pool_clean();
        }
    }

    #[test]
    fn a_recycled_cell_is_never_one_still_held() {
        // dropping an alias keeps nothing: the container is still held
        let live = Value::array(vec![Value::Int(1)]);
        let alias = live.clone();
        let before = pooled();
        drop(alias);
        assert_eq!(pooled(), before);
        drop(Value::array(vec![Value::Int(2)]));
        assert_eq!(pooled().0, before.0 + 1, "a container held by no one is kept");
        let fresh: Vec<Value> = (0..4).map(|i| Value::array(vec![Value::Int(i)])).collect();
        assert!(fresh.iter().all(|f| !f.same(&live)));
        fresh[0].array_ref().expect("array").set(0, Value::Int(9)).expect("set");
        assert_eq!(format::display(&live).expect("display"), "[ 1 ]");
        // copies into the cells of earlier copies share nothing with their source
        let src = deep(50, Value::from("leaf"));
        let mut theirs = HashSet::new();
        containers(&src, &mut theirs);
        for _ in 0..3 {
            let copy = src.deep_copy().expect("copy");
            let stored = src.clone().into_copy().expect("store");
            for c in [&copy, &stored] {
                let mut ours = HashSet::new();
                containers(c, &mut ours);
                assert_eq!(ours.len(), theirs.len());
                assert!(ours.is_disjoint(&theirs), "a copy shares a container with its source");
                assert!(values_equal(c, &src).expect("equal"));
            }
            drop(copy);
            drop(stored);
        }
        // a container that a walk drops while other handles remain is not kept either
        let shared = Value::array(vec![Value::Int(7)]);
        let outer = Value::array(vec![shared.clone(), shared.clone()]);
        let before = pooled();
        drop(outer);
        assert_eq!(pooled().0, before.0 + 1, "only the outer array is kept");
        assert_eq!(format::display(&shared).expect("display"), "[ 7 ]");
    }

    #[test]
    fn a_poisoned_cell_is_freed_not_reused() {
        // an object holding a chain of arrays only, so no other object reaches the pool
        let mut chain = Value::array(vec![]);
        for _ in 0..200_000 {
            chain = Value::array(vec![chain]);
        }
        let o = Value::object(Obj::from_iter([("k", chain)]));
        let h = o.as_object().expect("object").clone();
        let r = std::thread::spawn(move || {
            let _guard = h.lock();
            panic!("a host panics while holding the lock");
        })
        .join();
        assert!(r.is_err());
        assert!(o.as_object().is_some_and(|h| h.0.is_poisoned() && h.maybe_unique()));
        let before = pooled();
        drop(o); // what it holds is taken apart iteratively all the same
        assert_eq!(pooled().1, before.1, "the poisoned cell is not kept");
        assert_pool_clean();
        let fresh: Vec<Value> = (0..8).map(|_| Value::empty_object()).collect();
        assert!(fresh.iter().all(|f| f.as_object().is_some_and(|h| !h.0.is_poisoned())));
    }

    #[test]
    fn cells_dropped_on_another_thread_stay_with_it() {
        let values = || -> Vec<Value> { (0..100).map(|i| Value::array(vec![Value::Int(i), Value::empty_object()])).collect() };
        let (first, second) = (values(), values());
        let here = pooled();
        let (before, after) = std::thread::spawn(move || {
            let before = pooled();
            // made elsewhere: kept only in place of the thread's own, and it has made none
            drop(first);
            assert_eq!(pooled(), (0, 0, 0, 0), "a thread that made none keeps none");
            // it makes some (and holds them): the containers of others it frees take their place
            let own = values();
            drop(second);
            assert_pool_clean();
            let after = pooled();
            drop(own); // it keeps no more than it made
            assert_eq!(pooled(), after);
            // the thread ends with its pool holding these cells (freed by its destructor)
            (before, after)
        })
        .join()
        .expect("the other thread");
        assert_eq!(before, (0, 0, 0, 0), "a new thread starts with an empty pool");
        assert_eq!((after.0, after.1, after.2), (100, 100, 100), "its arrays, objects and their buffers");
        assert_eq!(pooled(), here);
        // values another thread-local holds are freed at thread exit, before or after the pool
        thread_local! {
            static HELD: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
        }
        for first in [true, false] {
            std::thread::spawn(move || {
                let hold = || HELD.with(|h| h.borrow_mut().push(deep(100_000, Value::Int(0))));
                if first {
                    hold();
                }
                drop(deep(1000, Value::Null)); // the pool is in use from here on
                if !first {
                    hold();
                }
            })
            .join()
            .expect("thread exit");
        }
    }

    #[test]
    fn a_repeated_sequence_finds_the_pool_as_it_left_it() {
        // literals bring buffers of their own; copies take kept ones; stores and drops keep them
        std::thread::spawn(|| {
            let round = || {
                let mut kept = Vec::new();
                for i in 0..3000 {
                    let lit = Value::array(vec![Value::Int(i), Value::array(vec![Value::Int(i)])]);
                    let rec = Value::object(Obj::from_iter([("k", Value::Int(i)), ("v", lit.clone())]));
                    let copy = rec.deep_copy().expect("copy");
                    if i % 3 == 0 {
                        kept.push(copy);
                    }
                }
                drop(kept);
                let (arrays, objects, items, entries) = pooled();
                let room = with_pool(|p| p.items.one.len() + p.items.more.iter().flatten().map(Vec::capacity).sum::<usize>())
                    .expect("the pool");
                (arrays, objects, items, entries, room)
            };
            let rounds = [round(), round(), round(), round()];
            assert!(rounds[1..].iter().all(|r| *r == rounds[1]), "the pool still grows: {rounds:?}");
        })
        .join()
        .expect("the rounds");
    }

    #[test]
    fn a_buffer_from_outside_the_pool_displaces_a_kept_one() {
        std::thread::spawn(|| {
            // kept only at rooms 1 to 3, which `Vec` growth never produces
            let mut grown = vec![Value::Int(0)];
            grown.push(Value::Int(1)); // grows from room 1 to 4
            assert!(grown.capacity() > POOL_ROOM);
            drop(Value::array(grown));
            assert_eq!(pooled(), (1, 0, 0, 0), "the cell is kept, the grown buffer is not");
            drop(Value::array(vec![Value::Int(1), Value::Int(2)]));
            assert_eq!(pooled(), (1, 0, 1, 0), "its cell is the kept one again; its buffer is kept");
            // a literal brings a buffer of its own: it takes the kept cell and frees a kept buffer
            // of its room, so kept and live buffers never outnumber the most ever alive
            let lit = Value::array(vec![Value::Int(3), Value::Int(4)]);
            assert_eq!(pooled(), (0, 0, 0, 0));
            let other = Value::array(vec![Value::Int(5)]);
            assert_eq!(pooled(), (0, 0, 0, 0), "nothing kept to take: a new cell");
            drop((lit, other));
            assert_eq!(pooled(), (2, 0, 2, 0));
            // a copy takes a kept buffer of exactly its room, or makes one
            let src = Value::array(vec![Value::Int(1), Value::Int(2), Value::Int(3)]);
            let copy = src.deep_copy().expect("copy");
            assert_eq!(pooled(), (0, 0, 2, 0), "two cells taken (the literal's and the copy's), no room-3 buffer");
            drop((src, copy));
            assert_eq!(pooled(), (2, 0, 4, 0), "both room-3 buffers are kept");
            assert_pool_clean();
        })
        .join()
        .expect("the thread");
    }

    #[test]
    fn the_pool_is_bounded() {
        // more containers than it keeps, buffers of every size
        let many: Vec<Value> = (0..POOL_CELLS + 100)
            .map(|i| {
                let items = vec![Value::Int(1); i % 7];
                let o = Obj::from_iter((0..i % 7).map(|k| (format!("k{k}"), Value::Int(0))));
                Value::array(vec![Value::array(items), Value::object(o)])
            })
            .collect();
        drop(many);
        let (arrays, objects, items, entries) = pooled();
        assert_eq!((arrays, objects), (POOL_CELLS, POOL_CELLS));
        assert!(items <= POOL_CELLS && entries <= POOL_CELLS);
        assert_pool_clean();
        // a value deeper than the pool keeps is still taken apart iteratively: the cells past the
        // bound are freed (this test thread's 2 MiB stack holds a few thousand recursive drops)
        drop(deep(300_000, Value::Int(0)));
        let copy = deep(20_000, Value::Null).deep_copy().expect("copy");
        drop(copy);
        assert_eq!((pooled().0, pooled().1), (POOL_CELLS, POOL_CELLS));
        assert_pool_clean();
    }

    #[test]
    fn a_helper_thread_of_blocking_work_has_no_pool() {
        // a blocking external runs on a helper thread (`coop::pool`), and frees its arguments there
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut engine = crate::Engine::new();
        let on_helper = Arc::clone(&seen);
        engine
            .register_external("SINK", move |args| {
                drop(args); // the materialized copies, held by no one else: taken apart here
                let thread = std::thread::current().name().map(str::to_string);
                on_helper.lock().expect("seen").push((thread, with_pool(|_| ()).is_some()));
                Ok(Value::Null)
            })
            .expect("register");
        let src = "r = []\nloop i in [1..50] do\n    r = PUSH(r, {\"k\": [i]})\nend\nloop j in [1..3] do\n    x = SINK(r)\nend\n";
        let out: crate::interp::Sink = Box::new(|_: &str| {});
        let err: crate::interp::Sink = Box::new(|line: &str| panic!("{line}"));
        engine.execute(src, &Obj::new(), out, err).expect("the run");
        let seen = seen.lock().expect("seen");
        assert_eq!(seen.len(), 3);
        for (thread, pooled) in seen.iter() {
            assert_eq!(thread.as_deref(), Some(HELPER_THREAD), "a blocking external runs on a helper thread");
            assert!(!pooled, "a helper thread has no pool: it would keep a full one while it waits");
        }
    }

    #[test]
    fn a_hosts_own_containers_do_not_fill_the_pool() {
        std::thread::spawn(|| {
            // `Handle::new` takes no kept cell: a thread that made nothing else keeps none of them
            let host = || -> Vec<Value> { (0..1000).map(|i| Value::Array(ArrRef::new(Arr::new(vec![Value::Int(i)])))).collect() };
            for _ in 0..3 {
                drop(host());
                assert_eq!(pooled(), (0, 0, 0, 0));
            }
            // with containers of its own, as many as it made: round after round, the same
            drop((0..10).map(|i| Value::array(vec![Value::Int(i)])).collect::<Vec<_>>());
            assert_eq!(pooled(), (10, 0, 10, 0));
            for _ in 0..3 {
                let held: Vec<Value> = (0..4).map(|i| Value::array(vec![Value::Int(i)])).collect();
                drop(host()); // four of them take the place of those it holds
                drop(held);
                assert_eq!(pooled(), (10, 0, 10, 0));
                assert_pool_clean();
            }
        })
        .join()
        .expect("the thread");
    }

    #[test]
    fn a_materialize_reads_its_files_with_the_pool_free() {
        std::thread::spawn(|| {
            let io = Arc::new(HostIo::new(b"a\nb\nc\n"));
            let open = || Value::file_lines(LazyLines::open("h.txt", io.clone()).expect("open"));
            let lines = "[ 'a', 'b', 'c' ]";
            let round = || {
                // unread FILE_LINES arrays: a root, nested ones, one held twice (read once)
                let root = open().materialize().expect("materialize");
                assert_eq!(format::display(&root).expect("display"), lines);
                let twice = open();
                let k = Value::array(vec![Value::Int(1), twice.clone()]);
                let v = Value::array(vec![open(), Value::object(Obj::from_iter([("k", k)])), twice]);
                let m = v.materialize().expect("materialize");
                let shown = format!("[ {lines}, {{ \"k\": [ 1, {lines} ] }}, {lines} ]");
                assert_eq!(format::display(&m).expect("display"), shown);
                assert!(!m.contains_lines() && v.contains_lines());
                assert!(values_equal(&m, &v).expect("equal"));
                drop((root, v, m));
                io.made.lock().expect("made").clear(); // what the reads made dies
                pooled()
            };
            let rounds = [round(), round(), round(), round()];
            let free = io.free.lock().expect("free");
            assert!(free.len() > 20 && free.iter().all(|f| *f), "a file read while the pool was in use: {free:?}");
            assert!(rounds[1..].iter().all(|r| *r == rounds[1]), "the pool still grows: {rounds:?}");
        })
        .join()
        .expect("the rounds");
    }

    #[test]
    fn a_materialize_reads_in_walk_order_and_stops_at_a_failing_read() {
        let good: Arc<dyn lines::LinesIo> = Arc::new(MemIo(b"x\n"));
        let a = Value::file_lines(LazyLines::open("a.txt", Arc::clone(&good)).expect("open"));
        let bad = Arc::new(HostIo::new(b"y\n"));
        let b = Value::file_lines(LazyLines::open("b.txt", bad.clone()).expect("open"));
        let c = Value::file_lines(LazyLines::open("c.txt", good).expect("open"));
        bad.rewrites.fetch_add(1, std::sync::atomic::Ordering::SeqCst); // rewritten since the call
        let v = Value::array(vec![Value::array(vec![a.clone()]), b, Value::object(Obj::from_iter([("c", c.clone())]))]);
        let err = v.materialize().expect_err("b cannot be read");
        let reason = "it was rewritten after FILE_LINES() was called — call FILE_LINES() again";
        assert_eq!(err.message, format!("FILE_LINES() cannot read 'b.txt': {reason}"));
        let loaded = |v: &Value| v.array_ref().is_some_and(ArrRef::is_loaded);
        assert!(loaded(&a), "read: it comes before the failing one");
        assert!(!loaded(&c), "not read: it comes after");
        assert_pool_clean();
        // what was read stays read (Java's `LazyLines.load()` keeps it too): a later copy finds it
        let m = v.array_ref().expect("array").get(0).expect("get").expect("[a]").materialize().expect("materialize");
        assert_eq!(format::display(&m).expect("display"), "[ [ 'x' ] ]");
    }
}
