//! `MATCHES`, `REGEX_FIND` and `REGEX_FIND_ALL` with Java `java.util.regex` patterns on the
//! pure-Rust `regex` crate (Java `Builtins.compile` + `Pattern.compile(p).matcher(s).find()`, and
//! `Builtins.matchObject` for the match objects of spec v0.29.0).
//!
//! A pattern is parsed by a port of `java.util.regex.Pattern`'s own recursive-descent parser
//! (JDK 25: `RemoveQEQuoting`, `expr`, `sequence`, `atom`, `escape`, `clazz`, `range`, `family`,
//! `group0`, `closure`, the `(?x)` comment skipping, the flag handling) — so exactly the patterns
//! Java rejects are rejected, with Java's message `<FN>() invalid regex pattern: <pattern>` — and
//! translated construct by construct into an equivalent `regex` crate pattern that spells Java's
//! semantics out explicitly instead of relying on the crate's defaults:
//!
//! - `\d` `\w` `\s` `\b` are ASCII (`[0-9]`, `[a-zA-Z_0-9]`, `[ \t\n\x0B\f\r]`) unless `(?U)`;
//!   `\h` `\v` `\R` are Java's sets; POSIX `\p{Alpha}`… are ASCII; `\p{IsAlphabetic}`, `\p{L}`,
//!   `\p{IsLatin}`, `\p{javaLowerCase}`… map to the crate's Unicode tables.
//! - `.` excludes Java's line terminators (`\n` `\r` U+0085 U+2028 U+2029; `\n` only with `(?d)`).
//! - `(?i)` is ASCII-only case folding, expanded into explicit classes (`k` → `[kK]`); `(?iu)` is
//!   Java's own Unicode rule (`toLowerCase(toUpperCase(c))` equality, `CIRangeU` for ranges) from a
//!   simple-case-mapping table, so `İ`/`ı`/`ſ`/`K` (Kelvin) fold exactly as in Java.
//! - `$` (and `\Z`) matches at the end or before a final line terminator, exactly as Java's
//!   `Dollar` node: the terminator is matched by an internal capture group and trimmed from the
//!   reported match.
//! - `^`/`$` with `(?m)` use the crate's CRLF-aware multi-line anchors (`\r`, `\n`, `\r\n`). Java's
//!   `^` never matches at the end of the input: a match attempt that starts there runs a pattern
//!   of its own without it ([`Program::at_end`]).
//! - Inline flags follow Java's parse-state rules (they persist to the end of the enclosing group,
//!   across `|`), and capture groups keep Java's numbering; named groups keep their names
//!   ([`Compiled::names`]).
//! - Java's iteration rules where they are observable: a quantified `\R` (or one inside a
//!   quantified group without alternatives) cannot give back the `\n` of a `\r\n`
//!   (`GroupCurly`/`Curly` match each iteration in isolation); a quantified group that can only
//!   match nothing never participates; `x{0}` never runs `x`.
//! - `\G` is the start of the input in the first search and the end of the previous match in the
//!   searches `REGEX_FIND_ALL` adds, where the match attempt starting there and every other one
//!   each run a pattern of their own ([`Resumed`]).
//!
//! `REGEX_FIND_ALL` is Java's `Matcher.find()` repeated ([`Compiled::find_all`]): a search starts
//! where the previous match ended, one position further after an empty match.
//!
//! Two things keep the crate (regex 1.12.3) to the leftmost match and to Java's order of
//! alternatives: every pattern gets an alternative that keeps the crate from searching backwards
//! from a literal ([`build`]), and every alternation one that keeps it from factoring a shared
//! prefix out (`Emitter::emit`). Neither can match.
//!
//! Differential testing against the reference jar (300k random pattern/input pairs for
//! `MATCHES`/`REGEX_FIND` at 0.35.0; for the match objects and `REGEX_FIND_ALL` at 0.47.0, 508
//! hand-picked patterns on 40 inputs and 160k random pairs, in generated scripts) finds only
//! these documented gaps:
//! - valid Java with no `regex` crate equivalent — lookahead/lookbehind, atomic groups,
//!   possessive quantifiers, backreferences, `\X`, `\b{g}`, `\N{name}`, `(?c)`: `<FN>()
//!   unsupported regex pattern: <pattern> (<feature> is not supported)` (Unicode blocks —
//!   `\p{InGreek}`, `\p{blk=…}` — are Java's own block table, so they work). `REGEX_FIND_ALL`
//!   also refuses a `\G` that text of the same match may or may not come before (`a*\Gb`,
//!   `(?:\Ga)*`: `\G after an optional part`); `MATCHES` and `REGEX_FIND` take it;
//! - a `$`/`\Z` that is not the last thing in the pattern or in its alternative: what follows is
//!   matched after the final line terminator the `$` stopped before, not before it — `a$\n` does
//!   not match, and `$\z` in `ab\n` matches at 3 as well as at 4 (a `$` at the end of the pattern
//!   or an alternative — the normal use — is exact);
//! - a quantified group whose body can match the empty string: Java's backtracking `Loop` records a
//!   final empty iteration (and stops a loop at an empty iteration even below its minimum), the
//!   crate's automata do not — so that group's capture, and through a later alternative even the
//!   overall match, can differ;
//! - a group inside a quantified group with nothing optional in it (Java's `GroupCurly`, matched
//!   one iteration at a time): Java leaves it what it captured in an iteration the loop then
//!   gives back, the crate what it captured in the last one kept — `(?:(\w),)*\w,` in `a,b,`
//!   has `b` in Java's group 1 and `a` here;
//! - a `(?m)^` that a match reaches at the very end of the input after other text of its own
//!   matches there (`(?m)\R^` in `a\n`; one where a match starts does not), and
//!   U+0085/U+2028/U+2029 are not line terminators for `(?m)` anchors;
//! - `\b` ignores Java's rule that a combining mark after a letter is a word character; property
//!   tables follow the crate's Unicode version and script names are matched loosely;
//! - characters outside the Basic Multilingual Plane (a `position` counts UTF-16 units in both,
//!   two for such a character): Java also tries the place between the two halves of one — always
//!   one position after an empty match in front of it, and with some patterns wherever it looks
//!   for a match. It finds an empty match there (`REGEX_FIND_ALL("😀", "x*")`: three matches in
//!   Java, two here) or one made of half the character (`\B.$` in `a😀`: a match in Java, none
//!   here), after which its further searches start somewhere else than here;
//! - half a character (an unpaired surrogate, see [`Text`]): the crate sees a subject's half as
//!   U+FFFF, a noncharacter that, like the surrogate in Java, is one UTF-16 unit and no letter,
//!   digit, space or punctuation — `.`, `[^a]`, `\W` and `\p{C}` match it, `\?` and `\p{P}` do
//!   not — but `\p{Cs}` and a `\uD83D` escape, which match it in Java, never do here, and `\uFFFF`
//!   and `\p{Cn}` do. A pattern holding a half (a literal in Java) is unsupported, after Java's
//!   syntax check. The texts of a match are the subject's own, halves included.
//!
//! Matching never backtracks exponentially (Java's can).

use super::args::count;
use super::strings::text2;
use super::{Builtins, Kind};
use crate::error::TeeError;
use crate::value::text::{count_units, Piece};
use crate::value::{Obj, Str, Text, Value};
use regex::{Captures, Regex};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

pub(super) fn register(b: &mut Builtins) {
    let cache = Arc::new(Cache::default());
    let c = Arc::clone(&cache);
    b.add_with("MATCHES", Kind::Pure, move |a| {
        let (s, p) = text2("MATCHES", a)?;
        Ok(Value::Bool(c.pattern("MATCHES", p)?.first.is_match(&subject(s))))
    });
    let c = Arc::clone(&cache);
    b.add_with("REGEX_FIND", Kind::Pure, move |a| {
        let (s, p) = text2("REGEX_FIND", a)?;
        Ok(c.pattern("REGEX_FIND", p)?.find(s))
    });
    b.add_with("REGEX_FIND_ALL", Kind::Pure, move |a| {
        let (s, p) = text2("REGEX_FIND_ALL", a)?;
        cache.pattern("REGEX_FIND_ALL", p)?.find_all(s).map_err(|e| e.error("REGEX_FIND_ALL", p))
    });
}

/// The text the crate matches for `t`: an unpaired surrogate is U+FFFF there, a noncharacter
/// that, like the surrogate in Java, is no letter, digit, space or punctuation, and one UTF-16
/// unit (see the module docs).
fn subject(t: &Text) -> Cow<'_, str> {
    if !t.has_unpaired_surrogate() {
        return Cow::Borrowed(t.as_str());
    }
    Cow::Owned(
        t.pieces()
            .map(|piece| match piece {
                Piece::Str(s) => s,
                Piece::Unpaired(_) => "\u{FFFF}",
            })
            .collect(),
    )
}

/// The exact text of the bytes `a..b` of [`subject`]`(t)`, `s`, which come at or after byte
/// `from`, UTF-16 unit `units` of `s`.
fn subject_text(t: &Text, s: &str, (from, units): (usize, usize), a: usize, b: usize) -> Text {
    if t.has_unpaired_surrogate() {
        let start = units + count_units(&s[from..a]).0;
        return t.substring(start, start + count_units(&s[a..b]).0);
    }
    t.slice(a, b)
}

/// A translated, compiled pattern.
struct Compiled {
    /// The pattern as the first search runs it (`\G` is the start of the input).
    first: Program<Regex>,
    /// The crate's capture index of each Java group `1..=n` (`groups[k - 1]`; [`NEVER`] for a
    /// group Java can never set).
    groups: Vec<usize>,
    /// The named groups as `(name, Java group number)`, by number (Java sorts
    /// `Matcher.namedGroups()` so).
    names: Vec<(Str, usize)>,
    /// The crate's capture indexes of the internal groups matching the final line terminator
    /// before which a Java `$` matched.
    dollars: Vec<usize>,
    /// Only for a pattern with `\G`: how the searches after the first run it, or why they cannot.
    resumed: Option<Result<Resumed<Program<Regex>>, Failure>>,
}

/// A pattern as one search runs it.
struct Program<T> {
    main: T,
    /// Only for a pattern with a multi-line `^`: the pattern as a match attempt at the very end of
    /// the input runs it. Java's `^` never matches there (`Caret`: "Perl does not match ^ at end
    /// of input even after newline"); the crate's does, after a final line terminator and in an
    /// empty input.
    at_end: Option<T>,
}

impl Program<Regex> {
    /// The leftmost match from `from`; one that starts at the end of the input is looked for
    /// again as that attempt runs.
    fn captures_at<'h>(&self, s: &'h str, from: usize) -> Option<Captures<'h>> {
        let caps = self.main.captures_at(s, from)?;
        match &self.at_end {
            Some(at_end) if caps.get(0).is_some_and(|m| m.start() == s.len()) => at_end.captures_at(s, s.len()),
            _ => Some(caps),
        }
    }

    /// Java `find()` as a yes or no.
    fn is_match(&self, s: &str) -> bool {
        match &self.at_end {
            Some(at_end) => self.main.find(s).is_some_and(|m| m.start() < s.len() || at_end.is_match_at(s, s.len())),
            None => self.main.is_match(s),
        }
    }
}

/// A pattern with `\G` as the searches after the first run it. `\G` is where the previous match
/// ended (Java `LastMatch`: `i == matcher.oldLast`), and no position-of-the-search assertion exists
/// in the crate, so each of the two things it can mean there is a pattern of its own.
struct Resumed<T> {
    /// `\G` holds where a match attempt starts: the attempt at the end of the previous match.
    at_last: T,
    /// `\G` never holds: every other attempt.
    past_last: T,
}

impl Compiled {
    /// Java `REGEX_FIND`: the first match as a match object, `{}` when nothing matches.
    fn find(&self, t: &Text) -> Value {
        let s = subject(t);
        match self.first.captures_at(&s, 0) {
            Some(caps) => {
                let (start, _) = self.span(&caps, 0).unwrap_or_default();
                self.match_object(t, &s, &caps, (start, count_units(&s[..start]).0))
            }
            None => Value::empty_object(),
        }
    }

    /// Java `REGEX_FIND_ALL`: `Matcher.find()` until it fails. Each search starts where the
    /// previous match ended — one position further after an empty match, which is the next
    /// character here and the next UTF-16 unit in Java, between the halves of a pair (see the
    /// module docs) — and may match right there, even the empty string; `\A` and the other
    /// assertions look at the whole input.
    fn find_all(&self, t: &Text) -> Result<Value, Failure> {
        if let Some(Err(e)) = &self.resumed {
            return Err(e.clone());
        }
        let subject = subject(t);
        let s = &*subject;
        let mut out = Vec::new();
        let (mut seen, mut units_seen) = (0, 0); // a byte offset and the UTF-16 units before it
        let mut next = self.first.captures_at(s, 0);
        while let Some(caps) = next {
            let (start, end) = self.span(&caps, 0).unwrap_or_default();
            units_seen += count_units(&s[seen..start]).0;
            seen = start;
            out.push(self.match_object(t, s, &caps, (start, units_seen)));
            let empty = start == end;
            let from = if empty { end + s[end..].chars().next().map_or(1, char::len_utf8) } else { end };
            next = if from > s.len() { None } else { self.resume(s, from, !empty) };
        }
        Ok(Value::array(out))
    }

    /// The search from `from` after a match (Java `Matcher.search(from)` with `oldLast` set). A
    /// pattern with `\G` runs as [`Resumed`] has it: `\G` is where that match ended, which is
    /// `from` (`at_last`) unless the match was empty, and only the attempt starting there sees it.
    fn resume<'h>(&self, s: &'h str, from: usize, at_last: bool) -> Option<Captures<'h>> {
        match &self.resumed {
            Some(Ok(r)) => {
                let there = if at_last { r.at_last.captures_at(s, from) } else { None };
                there.filter(|c| c.get(0).is_some_and(|m| m.start() == from)).or_else(|| r.past_last.captures_at(s, from))
            }
            _ => self.first.captures_at(s, from),
        }
    }

    /// The span of the crate's group `i` as Java reports it, `None` for a group that did not
    /// participate. A `$` that matched before the final line terminator consumed the terminator
    /// here: a span ending (or starting) after the terminator ends (starts) before it, as with
    /// Java's zero-width `$`.
    fn span(&self, caps: &Captures<'_>, i: usize) -> Option<(usize, usize)> {
        let trim = self.dollars.iter().find_map(|&d| caps.get(d)).map(|t| (t.start(), t.end()));
        let fix = |at: usize| match trim {
            Some((start, end)) if at == end => start,
            _ => at,
        };
        caps.get(i).map(|m| (fix(m.start()), fix(m.end())))
    }

    /// Java `matchObject` (spec v0.29.0): `{match, position, groups, named}` — `position` is
    /// 1-based, `groups` holds groups 1..N and `named` the named ones in pattern order; a group
    /// that took no part in the match is `{}` (Java `groupValue`). The texts are the subject's own
    /// (an unpaired surrogate in them is one, not what the pattern saw). The match starts at
    /// `start`: a byte of the subject's text `s`, and the UTF-16 units before it.
    fn match_object(&self, t: &Text, s: &str, caps: &Captures<'_>, start: (usize, usize)) -> Value {
        // a group starts at or after the match's start: no lookbehind reaches before it
        let group = |i: usize| match self.span(caps, i) {
            Some((a, b)) if a >= start.0 && s.get(a..b).is_some() => Value::Str(subject_text(t, s, start, a, b)),
            Some((a, b)) if s.get(a..b).is_some() => Value::Str(subject_text(t, s, (0, 0), a, b)),
            Some(_) => Value::from(""),
            None => Value::empty_object(),
        };
        let mut named = Obj::with_capacity(self.names.len());
        for (name, k) in &self.names {
            named.insert(Str::clone(name), group(self.groups.get(k - 1).copied().unwrap_or(NEVER)));
        }
        let mut out = Obj::with_capacity(4);
        out.insert("match", group(0));
        out.insert("position", count(start.1 + 1));
        out.insert("groups", Value::array(self.groups.iter().map(|&g| group(g)).collect()));
        out.insert("named", Value::object(named));
        Value::object(out)
    }
}

/// Why a pattern cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Failure {
    /// Java's `PatternSyntaxException`.
    Invalid,
    /// Valid Java, no `regex` crate equivalent.
    Unsupported(&'static str),
}

/// Compiled patterns by text (Java compiles on every call; the cache only saves time). Small
/// programs are kept by the dozen; a large one (`(?U)\w{100}` alone takes tens of MB) only a few at
/// a time, so a script cycling through generated patterns cannot pin gigabytes, while a loop over
/// one large pattern still compiles it once. (A pattern with `\G` or a multi-line `^` is up to
/// six programs, each within the limit.)
#[derive(Default)]
struct Cache {
    small: Mutex<HashMap<String, Result<Arc<Compiled>, Failure>>>,
    large: Mutex<HashMap<String, Arc<Compiled>>>,
}

/// How many small programs (and failures) are kept.
const SMALL_CAPACITY: usize = 64;
/// How many large programs are kept.
const LARGE_CAPACITY: usize = 4;
/// The largest compiled program that counts as small, in bytes (the crate's `size_limit`).
const SMALL_PROGRAM: usize = 256 << 10;
/// The largest compiled program accepted at all (the crate's default `size_limit`).
const LARGEST_PROGRAM: usize = 10 << 20;
/// [`Failure::Unsupported`]'s text for a program over the size limit.
const TOO_LARGE: &str = "a pattern this large";

impl Failure {
    /// The runtime error of builtin `f` for `pattern`: Java's text for a pattern it rejects.
    fn error(&self, f: &str, pattern: &str) -> TeeError {
        match self {
            Failure::Invalid => TeeError::new(format!("{f}() invalid regex pattern: {pattern}")),
            Failure::Unsupported(what) => {
                TeeError::new(format!("{f}() unsupported regex pattern: {pattern} ({what} is not supported)"))
            }
        }
    }
}

impl Cache {
    /// The compiled pattern. One holding half a character (an unpaired surrogate) is valid Java
    /// as far as a literal in its place is (Java's syntax errors come first), and unsupported: the
    /// crate never sees one.
    fn pattern(&self, f: &str, pattern: &Text) -> Result<Arc<Compiled>, TeeError> {
        if !pattern.has_unpaired_surrogate() {
            return self.lookup(pattern).map_err(|e| e.error(f, pattern));
        }
        let literal: String = pattern
            .pieces()
            .map(|piece| match piece {
                Piece::Str(s) => s,
                Piece::Unpaired(_) => "%", // a literal wherever it stands
            })
            .collect();
        let failure = match self.lookup(&literal) {
            Err(Failure::Invalid) => Failure::Invalid,
            _ => Failure::Unsupported("an unpaired surrogate"),
        };
        Err(failure.error(f, pattern))
    }

    fn lookup(&self, pattern: &str) -> Result<Arc<Compiled>, Failure> {
        if let Some(r) = self.small.lock().unwrap_or_else(PoisonError::into_inner).get(pattern) {
            return r.clone();
        }
        if let Some(c) = self.large.lock().unwrap_or_else(PoisonError::into_inner).get(pattern) {
            return Ok(Arc::clone(c));
        }
        let t = match translate(pattern) {
            Ok(t) => t,
            Err(e) => {
                keep(&self.small, SMALL_CAPACITY, pattern, Err(e.clone()));
                return Err(e);
            }
        };
        let small = t.compile(SMALL_PROGRAM);
        if let Err(Failure::Unsupported(TOO_LARGE)) = small {
            // too large to keep many of: compile it in full and keep it among the few
            let r = t.compile(LARGEST_PROGRAM).map(Arc::new);
            match &r {
                Ok(c) => keep(&self.large, LARGE_CAPACITY, pattern, Arc::clone(c)),
                Err(e) => keep(&self.small, SMALL_CAPACITY, pattern, Err(e.clone())),
            }
            return r;
        }
        let r = small.map(Arc::new);
        keep(&self.small, SMALL_CAPACITY, pattern, r.clone());
        r
    }
}

/// Insert into a bounded cache (emptied when full).
fn keep<V>(map: &Mutex<HashMap<String, V>>, capacity: usize, pattern: &str, value: V) {
    let mut map = map.lock().unwrap_or_else(PoisonError::into_inner);
    if map.len() >= capacity {
        map.clear();
    }
    map.insert(pattern.to_string(), value);
}

/// Parse (Java's rules), translate and compile (no cache).
#[cfg(test)]
fn compile(pattern: &str) -> Result<Compiled, Failure> {
    translate(pattern)?.compile(LARGEST_PROGRAM)
}

/// Compile a translated pattern with the given program size limit.
///
/// The pattern gets a second alternative that never matches and ends in any character. When
/// every match of a pattern ends with some literal, or has one inside, the crate looks for that
/// literal's first occurrence and matches backwards from it — which finds a match, but not always
/// the leftmost one (regex 1.12.3: `a|.aa` in `yxaa` gives the `a` at 3, not `xaa`). With the
/// second alternative there is no such literal, and the search runs forwards.
fn build(pattern: &str, size_limit: usize) -> Result<Regex, Failure> {
    let pattern = format!("(?:{pattern}|{NOTHING}(?s:.))");
    regex::RegexBuilder::new(&pattern).nest_limit(1000).size_limit(size_limit).build().map_err(|e| match e {
        regex::Error::CompiledTooBig(_) => Failure::Unsupported(TOO_LARGE),
        // groups and classes nested deep enough together (each is bounded on its own)
        regex::Error::Syntax(m) if m.contains("nested parentheses/brackets") => Failure::Unsupported("nesting this deep"),
        // a name the crate's Unicode tables do not know (Java's may) — or a Java-invalid one
        _ => Failure::Invalid,
    })
}

/// The capture index of a Java group that can never participate (`caps.get` → `None`).
const NEVER: usize = usize::MAX;

/// The translation of a Java pattern (the fields of [`Compiled`], as text).
struct Translated {
    first: Program<String>,
    groups: Vec<usize>,
    names: Vec<(Str, usize)>,
    dollars: Vec<usize>,
    resumed: Option<Result<Resumed<Program<String>>, &'static str>>,
}

impl Translated {
    /// Compile with the given program size limit (each pattern on its own).
    fn compile(&self, size_limit: usize) -> Result<Compiled, Failure> {
        let program = |p: &Program<String>| -> Result<Program<Regex>, Failure> {
            let at_end = p.at_end.as_deref().map(|at_end| build(at_end, size_limit)).transpose()?;
            Ok(Program { main: build(&p.main, size_limit)?, at_end })
        };
        let first = program(&self.first)?;
        let resumed = match &self.resumed {
            Some(Ok(r)) => Some(Ok(Resumed { at_last: program(&r.at_last)?, past_last: program(&r.past_last)? })),
            Some(Err(what)) => Some(Err(Failure::Unsupported(what))),
            None => None,
        };
        Ok(Compiled { first, groups: self.groups.clone(), names: self.names.clone(), dollars: self.dollars.clone(), resumed })
    }
}

fn translate(pattern: &str) -> Result<Translated, Failure> {
    let mut p = Parser::new(pattern);
    p.remove_qe_quoting();
    let root = p.expr(0);
    if p.too_deep {
        return Err(Failure::Unsupported("nesting this deep"));
    }
    let mut root = root.map_err(|_| Failure::Invalid)?;
    if p.pattern_length != p.cursor {
        // Java: "Unmatched closing ')'", "Unescaped trailing backslash", "Unexpected internal error"
        return Err(Failure::Invalid);
    }
    if let Some(what) = p.unsupported {
        return Err(Failure::Unsupported(what));
    }
    let optional = p.last_match && mark_last_match(&mut root, Consumed::Nothing);
    let emit = |search: Search, at_end: bool| {
        let mut e = Emitter {
            out: String::with_capacity(pattern.len() * 2),
            bits: &p.bits,
            groups: vec![NEVER; p.capturing_group_count.saturating_sub(1)],
            dollars: Vec::new(),
            rust_groups: 0,
            atomic: false,
            search,
            at_end,
        };
        e.emit(&root);
        e
    };
    // only `\G` and `^` differ from one pattern to the next, so the groups are the same in each
    let first = emit(Search::First, false);
    let program = |main: String, search: Search| Program { main, at_end: p.carets.then(|| emit(search, true).out) };
    let resumed = match (p.last_match, optional) {
        (false, _) => None,
        (true, false) => {
            let resumed = |search: Search| program(emit(search, false).out, search);
            Some(Ok(Resumed { at_last: resumed(Search::AtLast), past_last: resumed(Search::PastLast) }))
        }
        (true, true) => Some(Err(r"\G after an optional part")),
    };
    let (groups, dollars) = (first.groups, first.dollars);
    Ok(Translated { first: program(first.out, Search::First), groups, names: p.named_groups, dollars, resumed })
}

// ---- Java Pattern flags --------------------------------------------------------------------------

const UNIX_LINES: u32 = 0x01;
const CASE_INSENSITIVE: u32 = 0x02;
const COMMENTS: u32 = 0x04;
const MULTILINE: u32 = 0x08;
const DOTALL: u32 = 0x20;
const UNICODE_CASE: u32 = 0x40;
const CANON_EQ: u32 = 0x80;
const UNICODE_CHARACTER_CLASS: u32 = 0x100;

/// Deepest group/class nesting accepted (Java's limit is its stack; the crate's is ~1000).
const MAX_DEPTH: usize = 250;
/// Deepest class predicate accepted: [`MAX_DEPTH`] nested classes, each also adding a union of
/// its own members, fit; intersections alternating with unions at one level (`[a&&[b]&[c]&&…]`,
/// one level per operand) stop here.
const MAX_CLASS_DEPTH: usize = 2 * MAX_DEPTH + 2;

// ---- the translated tree ---------------------------------------------------------------------------

/// A set of characters (Java `CharPredicate`).
#[derive(Clone, Debug)]
enum Pred {
    /// Explicit inclusive code point ranges.
    Set(Vec<(u32, u32)>),
    /// A Java `BitClass` (Latin-1 bits, shared and mutable while its class is parsed — Java's
    /// predicates capture the object, so later additions show in earlier unions).
    Bits(usize),
    /// Items valid inside a `regex` crate bracket class (`\p{Lu}`, `\p{Zs}\p{Zl}`).
    Prop(&'static str),
    /// A Unicode script (`\p{sc=…}`; the name is validated to `[A-Za-z0-9_]+`).
    Script(String),
    Union(Vec<Pred>),
    /// An intersection of two or more predicates. A class's `&&` chain stays one flat list (Java
    /// nests `prev.and(curr)` one level per operand) and is emitted as a balanced tree, so any
    /// number of operands neither deepens the recursion nor hits the crate's nesting limit.
    And(Vec<Pred>),
    Not(Box<Pred>),
}

/// Java `Pattern.union` of two class predicates, also tracking the result's [`pred_depth`] from
/// the operands' depths.
fn union_depth(a: Option<Pred>, a_depth: usize, b: Pred, b_depth: usize) -> (Pred, usize) {
    match a {
        None => (b, b_depth),
        Some(Pred::Union(mut v)) => {
            v.push(b);
            (Pred::Union(v), a_depth.max(b_depth + 1))
        }
        Some(a) => (Pred::Union(vec![a, b]), a_depth.max(b_depth) + 1),
    }
}

/// Java `prev.and(curr)`, flattened into one [`Pred::And`] list; tracks the result's depth.
fn and_depth(a: Pred, a_depth: usize, b: Pred, b_depth: usize) -> (Pred, usize) {
    match a {
        Pred::And(mut v) => {
            v.push(b);
            (Pred::And(v), a_depth.max(b_depth + 1))
        }
        a => (Pred::And(vec![a, b]), a_depth.max(b_depth) + 1),
    }
}

/// How deeply [`Emitter::emit_class`] nests for `p` (a leaf is 1; an `And` list counts once).
/// Iterative: a wide union may be large, though parsing bounds the depth.
fn pred_depth(p: &Pred) -> usize {
    let mut max = 0;
    let mut stack = vec![(p, 1usize)];
    while let Some((p, d)) = stack.pop() {
        max = max.max(d);
        match p {
            Pred::Union(v) | Pred::And(v) => stack.extend(v.iter().map(|q| (q, d + 1))),
            Pred::Not(q) => stack.push((q, d + 1)),
            Pred::Set(_) | Pred::Bits(_) | Pred::Prop(_) | Pred::Script(_) => {}
        }
    }
    max
}

fn set(ranges: &[(u32, u32)]) -> Pred {
    Pred::Set(ranges.to_vec())
}

fn single_set(c: u32) -> Pred {
    Pred::Set(vec![(c, c)])
}

/// Case folding applied to a literal character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fold {
    None,
    /// Java `SingleI`/`SliceI`: an ASCII letter matches both cases.
    Ascii,
    /// Java `SingleU`: Unicode case-insensitive, unless the character has no case at all.
    UnicodeSingle,
    /// Java `SliceU` (a character of a longer literal run): Unicode case-insensitive.
    UnicodeSlice,
}

#[derive(Clone, Debug)]
enum Node {
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Char(u32, Fold),
    Class(Pred),
    /// A group: `Some(k)` = Java capture group `k`.
    Group(Option<usize>, Box<Node>),
    Repeat { node: Box<Node>, min: u32, max: Option<u32>, lazy: bool },
    /// A zero-width assertion, already in `regex` syntax.
    Raw(&'static str),
    /// Java `\R` (`LineEnding`): `\r\n` or one line-ending character.
    LineEnding,
    /// Java `Caret` / `UnixCaret` (a multi-line `^`): after a line terminator or at the start, but
    /// never at the end of the input.
    Caret { unix: bool },
    /// Java `Dollar(false)` / `UnixDollar(false)`: end, or before a final line terminator.
    Dollar { unix: bool },
    /// Java `LastMatch` (`\G`): where the previous match ended, the start of the input in the
    /// first search. Holds what a match attempt has consumed when it gets here
    /// ([`mark_last_match`]).
    LastMatch(Consumed),
}

/// What a match attempt has consumed of the input at some point of the pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Consumed {
    Nothing,
    Something,
    /// Nothing on one path, something on another.
    Either,
}

/// Which of a matcher's searches a pattern is emitted for: what `\G` is in it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Search {
    /// No match yet: `\G` is the start of the input.
    First,
    /// The attempt that starts where the previous match ended ([`Resumed::at_last`]).
    AtLast,
    /// Any attempt starting further on ([`Resumed::past_last`]).
    PastLast,
}

// ---- the parser (a port of java.util.regex.Pattern's) -----------------------------------------------

#[derive(Debug)]
struct Syntax;

type PResult<T> = Result<T, Syntax>;

/// What `escape()` produced (Java returns the code point, or -1 with `root`/`predicate` set).
enum Esc {
    Char(u32),
    Class(Pred),
    Node(Node),
    /// `create == false`: a non-literal escape was consumed without building anything.
    Skipped,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Quant {
    Greedy,
    Lazy,
    Possessive,
}

struct Parser {
    /// The pattern's code points plus two terminating zeros (Java `temp`).
    temp: Vec<u32>,
    cursor: usize,
    pattern_length: usize,
    flags0: u32,
    capturing_group_count: usize,
    /// Java `namedGroupsMap()`: each name and its group number, in pattern order.
    named_groups: Vec<(Str, usize)>,
    /// A `\G` was parsed.
    last_match: bool,
    /// A multi-line `^` was parsed.
    carets: bool,
    bits: Vec<[bool; 256]>,
    unsupported: Option<&'static str>,
    /// Nesting beyond [`MAX_DEPTH`]: parsing stopped (not a Java syntax error).
    too_deep: bool,
    /// Backreferences parsed so far (they make a lookbehind's length unknown).
    backref_seen: usize,
}

const fn c(ch: char) -> u32 {
    ch as u32
}

fn is_ascii_space(ch: u32) -> bool {
    matches!(ch, 0x20 | 0x09..=0x0d)
}
fn is_ascii_digit(ch: u32) -> bool {
    (0x30..=0x39).contains(&ch)
}
fn is_ascii_alpha(ch: u32) -> bool {
    (0x41..=0x5a).contains(&ch) || (0x61..=0x7a).contains(&ch)
}
fn is_ascii_alnum(ch: u32) -> bool {
    is_ascii_alpha(ch) || is_ascii_digit(ch)
}
fn is_hex_digit(ch: u32) -> bool {
    is_ascii_digit(ch) || (0x41..=0x46).contains(&ch) || (0x61..=0x66).contains(&ch)
}
fn hex_value(ch: u32) -> u32 {
    if is_ascii_digit(ch) {
        ch - 0x30
    } else {
        (ch | 0x20) - 0x61 + 10
    }
}
fn ascii_lower(ch: u32) -> u32 {
    if (0x41..=0x5a).contains(&ch) {
        ch + 0x20
    } else {
        ch
    }
}
fn ascii_upper(ch: u32) -> u32 {
    if (0x61..=0x7a).contains(&ch) {
        ch - 0x20
    } else {
        ch
    }
}

/// Java `Character.toUpperCase(int)`: the simple (one-character) Unicode mapping. Rust gives
/// the full mapping; a multi-character result means there is no simple one, except for the
/// Greek letters with ypogegrammeni, whose simple uppercase is the titlecase letter.
fn simple_upper(ch: u32) -> u32 {
    match ch {
        0x1f80..=0x1f87 | 0x1f90..=0x1f97 | 0x1fa0..=0x1fa7 => ch + 8,
        0x1fb3 => 0x1fbc,
        0x1fc3 => 0x1fcc,
        0x1ff3 => 0x1ffc,
        _ => match char::from_u32(ch) {
            Some(c) => one(c.to_uppercase()).unwrap_or(ch),
            None => ch,
        },
    }
}

/// Java `Character.toLowerCase(int)` (simple mapping; `İ` → `i`).
fn simple_lower(ch: u32) -> u32 {
    if ch == 0x130 {
        return 0x69;
    }
    match char::from_u32(ch) {
        Some(c) => one(c.to_lowercase()).unwrap_or(ch),
        None => ch,
    }
}

/// The only character of a case mapping, if it is one character.
fn one(mut it: impl Iterator<Item = char>) -> Option<u32> {
    match (it.next(), it.next()) {
        (Some(x), None) => Some(x as u32),
        _ => None,
    }
}

/// Every character whose case mapping is not itself, as `(ch, toUpperCase(ch),
/// toLowerCase(toUpperCase(ch)))` — built once, on the first `(?iu)` pattern.
fn case_table() -> &'static [(u32, u32, u32)] {
    static TABLE: std::sync::OnceLock<Vec<(u32, u32, u32)>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = Vec::new();
        for ch in (0..0xd800u32).chain(0xe000..=0x10ffff) {
            let up = simple_upper(ch);
            let low = simple_lower(up);
            if up != ch || low != ch {
                t.push((ch, up, low));
            }
        }
        t
    })
}

/// Java `SliceU`'s test for one character `p` of the pattern: `c` matches when
/// `toLowerCase(toUpperCase(c)) == toLowerCase(toUpperCase(p))`, or is that character itself.
fn fold_slice(p: u32) -> Vec<(u32, u32)> {
    let key = simple_lower(simple_upper(p));
    let mut r = vec![(key, key)];
    for &(ch, _, low) in case_table() {
        if low == key {
            r.push((ch, ch));
        }
    }
    r
}

/// Java `single` under `(?iu)`: `SingleU` — unless upper and lower case coincide, then exactly `p`.
fn fold_single(p: u32) -> Vec<(u32, u32)> {
    let up = simple_upper(p);
    if up == simple_lower(up) {
        return vec![(p, p)];
    }
    fold_slice(p)
}

impl Parser {
    fn new(pattern: &str) -> Parser {
        let mut temp: Vec<u32> = pattern.chars().map(|c| c as u32).collect();
        let pattern_length = temp.len();
        temp.push(0);
        temp.push(0);
        Parser {
            temp,
            cursor: 0,
            pattern_length,
            flags0: 0,
            capturing_group_count: 1,
            named_groups: Vec::new(),
            last_match: false,
            carets: false,
            bits: Vec::new(),
            unsupported: None,
            too_deep: false,
            backref_seen: 0,
        }
    }

    fn unsupported(&mut self, what: &'static str) {
        if self.unsupported.is_none() {
            self.unsupported = Some(what);
        }
    }

    /// `temp[i]`, 0 past the end (Java would throw `ArrayIndexOutOfBoundsException` there).
    fn t(&self, i: usize) -> u32 {
        self.temp.get(i).copied().unwrap_or(0)
    }

    fn has(&self, f: u32) -> bool {
        self.flags0 & f != 0
    }

    /// Java `namedGroupsMap().containsKey(name)`.
    fn is_named(&self, name: &str) -> bool {
        self.named_groups.iter().any(|(n, _)| &**n == name)
    }

    // -- Java's cursor primitives ----------------------------------------------------------------

    fn peek(&mut self) -> u32 {
        let ch = self.t(self.cursor);
        if self.has(COMMENTS) {
            self.peek_past_whitespace(ch)
        } else {
            ch
        }
    }

    fn read(&mut self) -> u32 {
        let ch = self.t(self.cursor);
        self.cursor += 1;
        if self.has(COMMENTS) {
            self.parse_past_whitespace(ch)
        } else {
            ch
        }
    }

    fn next(&mut self) -> u32 {
        self.cursor += 1;
        let ch = self.t(self.cursor);
        if self.has(COMMENTS) {
            self.peek_past_whitespace(ch)
        } else {
            ch
        }
    }

    fn next_escaped(&mut self) -> u32 {
        self.cursor += 1;
        self.t(self.cursor)
    }

    fn peek_past_whitespace(&mut self, mut ch: u32) -> u32 {
        while is_ascii_space(ch) || ch == c('#') {
            while is_ascii_space(ch) {
                self.cursor += 1;
                ch = self.t(self.cursor);
            }
            if ch == c('#') {
                ch = self.peek_past_line();
            }
        }
        ch
    }

    fn parse_past_whitespace(&mut self, mut ch: u32) -> u32 {
        while is_ascii_space(ch) || ch == c('#') {
            while is_ascii_space(ch) {
                ch = self.t(self.cursor);
                self.cursor += 1;
            }
            if ch == c('#') {
                ch = self.parse_past_line();
            }
        }
        ch
    }

    fn parse_past_line(&mut self) -> u32 {
        let mut ch = self.t(self.cursor);
        self.cursor += 1;
        while ch != 0 && !self.is_line_separator(ch) {
            ch = self.t(self.cursor);
            self.cursor += 1;
        }
        if ch == 0 && self.cursor > self.pattern_length {
            self.cursor = self.pattern_length;
            ch = self.t(self.cursor);
            self.cursor += 1;
        }
        ch
    }

    fn peek_past_line(&mut self) -> u32 {
        self.cursor += 1;
        let mut ch = self.t(self.cursor);
        while ch != 0 && !self.is_line_separator(ch) {
            self.cursor += 1;
            ch = self.t(self.cursor);
        }
        if ch == 0 && self.cursor > self.pattern_length {
            self.cursor = self.pattern_length;
            ch = self.t(self.cursor);
        }
        ch
    }

    fn is_line_separator(&self, ch: u32) -> bool {
        if self.has(UNIX_LINES) {
            ch == c('\n')
        } else {
            ch == c('\n') || ch == c('\r') || (ch | 1) == 0x2029 || ch == 0x85
        }
    }

    fn skip(&mut self) -> u32 {
        let i = self.cursor;
        let ch = self.t(i + 1);
        self.cursor = i + 2;
        ch
    }

    fn unread(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    fn accept(&mut self, ch: u32) -> PResult<()> {
        let mut test = self.t(self.cursor);
        self.cursor += 1;
        if self.has(COMMENTS) {
            test = self.parse_past_whitespace(test);
        }
        if ch != test {
            return Err(Syntax);
        }
        Ok(())
    }

    fn mark(&mut self, ch: u32) {
        let at = self.pattern_length;
        if let Some(slot) = self.temp.get_mut(at) {
            *slot = ch;
        }
    }

    /// Java `RemoveQEQuoting`: `\Q…\E` becomes escaped literals before parsing.
    fn remove_qe_quoting(&mut self) {
        let p_len = self.pattern_length;
        let mut i = 0;
        while i + 1 < p_len {
            if self.temp[i] != c('\\') {
                i += 1;
            } else if self.temp[i + 1] != c('Q') {
                i += 2;
            } else {
                break;
            }
        }
        if i + 1 >= p_len {
            return; // no \Q
        }
        let j = i;
        i += 2;
        let mut out: Vec<u32> = Vec::with_capacity(j + 2 + 3 * (p_len - i));
        out.extend_from_slice(&self.temp[..j]);
        let mut in_quote = true;
        let mut begin_quote = true;
        while i < p_len {
            let ch = self.temp[i];
            i += 1;
            if ch >= 0x80 || is_ascii_alpha(ch) {
                out.push(ch);
            } else if is_ascii_digit(ch) {
                if begin_quote {
                    // a numeric escape before the quote must not swallow this digit
                    out.extend_from_slice(&[c('\\'), c('x'), c('3')]);
                }
                out.push(ch);
            } else if ch != c('\\') {
                if in_quote {
                    out.push(c('\\'));
                }
                out.push(ch);
            } else if in_quote {
                if self.t(i) == c('E') {
                    i += 1;
                    in_quote = false;
                } else {
                    out.push(c('\\'));
                    out.push(c('\\'));
                }
            } else if self.t(i) == c('Q') {
                i += 1;
                in_quote = true;
                begin_quote = true;
                continue;
            } else {
                out.push(ch);
                if i != p_len {
                    out.push(self.temp[i]);
                    i += 1;
                }
            }
            begin_quote = false;
        }
        self.pattern_length = out.len();
        out.push(0);
        out.push(0);
        self.temp = out;
    }

    // -- the grammar -------------------------------------------------------------------------------

    /// Java `expr`: alternatives.
    fn expr(&mut self, depth: usize) -> PResult<Node> {
        let mut alts = Vec::new();
        loop {
            alts.push(self.sequence(depth)?);
            if self.peek() != c('|') {
                break;
            }
            self.next();
        }
        Ok(if alts.len() == 1 { alts.pop().unwrap_or(Node::Seq(Vec::new())) } else { Node::Alt(alts) })
    }

    /// Java `sequence`: one alternative.
    fn sequence(&mut self, depth: usize) -> PResult<Node> {
        let mut items = Vec::new();
        loop {
            let ch = self.peek();
            let node = match char::from_u32(ch).unwrap_or('\u{0}') {
                '(' => {
                    // a group handles its own closure; an inline modifier yields nothing
                    if let Some(n) = self.group0(depth)? {
                        items.push(n);
                    }
                    continue;
                }
                '[' => {
                    if self.has(CANON_EQ) {
                        self.unsupported("(?c) canonical equivalence");
                    }
                    Node::Class(self.clazz(true, depth + 1)?)
                }
                '\\' => {
                    let ch = self.next_escaped();
                    if ch == c('p') || ch == c('P') {
                        Node::Class(self.property(ch == c('P'))?)
                    } else {
                        self.unread();
                        self.atom()?
                    }
                }
                '^' => {
                    self.next();
                    if self.has(MULTILINE) {
                        self.carets = true;
                        Node::Caret { unix: self.has(UNIX_LINES) }
                    } else {
                        Node::Raw(r"\A")
                    }
                }
                '$' => {
                    self.next();
                    match (self.has(UNIX_LINES), self.has(MULTILINE)) {
                        (true, true) => Node::Raw("(?m:$)"),
                        (false, true) => Node::Raw("(?mR:$)"),
                        (unix, false) => Node::Dollar { unix },
                    }
                }
                '.' => {
                    self.next();
                    let p = if self.has(DOTALL) {
                        set(&[(0, 0x10ffff)])
                    } else if self.has(UNIX_LINES) {
                        Pred::Not(Box::new(single_set(c('\n'))))
                    } else {
                        Pred::Not(Box::new(set(&[(0x0a, 0x0a), (0x0d, 0x0d), (0x85, 0x85), (0x2028, 0x2029)])))
                    };
                    Node::Class(p)
                }
                '|' | ')' => break,
                ']' | '}' => self.atom()?, // dangling ] and } are literals
                '?' | '*' | '+' => {
                    self.next();
                    return Err(Syntax); // Dangling meta character
                }
                '\u{0}' if self.cursor >= self.pattern_length => break,
                _ => self.atom()?,
            };
            let node = self.closure(node)?;
            items.push(node);
        }
        Ok(Node::Seq(items))
    }

    /// `\p…`/`\P…` after the `p`: one letter or `{name}` (Java's `family` call sites).
    fn property(&mut self, complement: bool) -> PResult<Pred> {
        let mut one_letter = true;
        let ch = self.next();
        if ch != c('{') {
            self.unread();
        } else {
            one_letter = false;
        }
        if self.has(CANON_EQ) {
            self.unsupported("(?c) canonical equivalence");
        }
        self.family(one_letter, complement)
    }

    /// Java `atom`: a run of literal characters (a quantifier then applies to the last one), or
    /// a single escape that builds a node.
    fn atom(&mut self) -> PResult<Node> {
        let mut chars: Vec<u32> = Vec::new();
        let mut prev = 0usize;
        let mut ch = self.peek();
        loop {
            match char::from_u32(ch).unwrap_or('\u{0}') {
                '*' | '+' | '?' | '{' => {
                    if chars.len() > 1 {
                        self.cursor = prev; // unwind one character
                        chars.pop();
                    }
                    break;
                }
                '$' | '.' | '^' | '(' | '[' | '|' | ')' => break,
                '\\' => {
                    let e = self.next_escaped();
                    if e == c('p') || e == c('P') {
                        if !chars.is_empty() {
                            self.unread(); // the slice so far first
                            break;
                        }
                        return Ok(Node::Class(self.property(e == c('P'))?));
                    }
                    self.unread();
                    prev = self.cursor;
                    match self.escape(false, chars.is_empty(), false)? {
                        Esc::Char(x) => {
                            chars.push(x);
                            ch = self.peek();
                            continue;
                        }
                        Esc::Class(p) => return Ok(Node::Class(p)),
                        Esc::Node(n) => return Ok(n),
                        Esc::Skipped => {
                            self.cursor = prev; // unwind the meta escape
                            break;
                        }
                    }
                }
                '\u{0}' if self.cursor >= self.pattern_length => break,
                _ => {
                    prev = self.cursor;
                    chars.push(ch);
                    ch = self.next();
                    continue;
                }
            }
        }
        let fold = |slice: bool| match (self.has(CASE_INSENSITIVE), self.has(UNICODE_CASE)) {
            (false, _) => Fold::None,
            (true, false) => Fold::Ascii,
            (true, true) if slice => Fold::UnicodeSlice,
            (true, true) => Fold::UnicodeSingle,
        };
        Ok(match chars.len() {
            1 => Node::Char(chars[0], fold(false)),
            _ => {
                let f = fold(true);
                Node::Seq(chars.into_iter().map(|x| Node::Char(x, f)).collect())
            }
        })
    }

    /// Java `ref`: a numeric backreference takes as many digits as name an existing group.
    fn backref(&mut self, mut num: usize) -> Node {
        loop {
            let ch = self.peek();
            if !is_ascii_digit(ch) {
                break;
            }
            let n = num.saturating_mul(10).saturating_add((ch - 0x30) as usize);
            if self.capturing_group_count - 1 < n {
                break;
            }
            num = n;
            self.read();
        }
        self.unsupported("a backreference");
        self.backref_seen += 1;
        Node::Seq(Vec::new())
    }

    /// Java `escape(inclass, create, isrange)`.
    fn escape(&mut self, inclass: bool, create: bool, isrange: bool) -> PResult<Esc> {
        let ch = self.skip();
        let ucc = self.has(UNICODE_CHARACTER_CLASS);
        let class = |p: Pred| if create { Esc::Class(p) } else { Esc::Skipped };
        let node = |me: &mut Parser, n: fn(&mut Parser) -> Node| if create { Esc::Node(n(me)) } else { Esc::Skipped };
        Ok(match char::from_u32(ch).unwrap_or('\u{0}') {
            '0' => Esc::Char(self.octal()?),
            '1'..='9' => {
                if inclass {
                    return Err(Syntax);
                }
                if create {
                    Esc::Node(self.backref((ch - 0x30) as usize))
                } else {
                    Esc::Skipped
                }
            }
            'A' => {
                if inclass {
                    return Err(Syntax);
                }
                node(self, |_| Node::Raw(r"\A"))
            }
            'B' => {
                if inclass {
                    return Err(Syntax);
                }
                if ucc {
                    node(self, |_| Node::Raw(r"\B"))
                } else {
                    node(self, |_| Node::Raw(r"(?-u:\B)"))
                }
            }
            'D' => class(Pred::Not(Box::new(digit(ucc)))),
            'G' => {
                if inclass {
                    return Err(Syntax);
                }
                node(self, |me| {
                    me.last_match = true;
                    Node::LastMatch(Consumed::Nothing)
                })
            }
            'H' => class(Pred::Not(Box::new(horiz_ws()))),
            'N' => {
                self.char_name()?;
                self.unsupported(r"\N{name}");
                Esc::Char(0xfffd)
            }
            'R' => {
                if inclass {
                    return Err(Syntax);
                }
                node(self, |_| Node::LineEnding)
            }
            'S' => class(Pred::Not(Box::new(space(ucc)))),
            'V' => class(Pred::Not(Box::new(vert_ws()))),
            'W' => class(Pred::Not(Box::new(word(ucc)))),
            'X' => {
                if inclass {
                    return Err(Syntax);
                }
                if create {
                    self.unsupported(r"\X");
                }
                node(self, |_| Node::Seq(Vec::new()))
            }
            'Z' => {
                if inclass {
                    return Err(Syntax);
                }
                if self.has(UNIX_LINES) {
                    node(self, |_| Node::Dollar { unix: true })
                } else {
                    node(self, |_| Node::Dollar { unix: false })
                }
            }
            'a' => Esc::Char(0x07),
            'b' => {
                if inclass {
                    return Err(Syntax);
                }
                if create {
                    if self.peek() == c('{') {
                        if self.skip() == c('g') {
                            if self.read() == c('}') {
                                self.unsupported(r"\b{g}");
                                return Ok(Esc::Node(Node::Seq(Vec::new())));
                            }
                            return Err(Syntax); // missing trailing }
                        }
                        self.unread();
                        self.unread();
                    }
                    Esc::Node(Node::Raw(if ucc { r"\b" } else { r"(?-u:\b)" }))
                } else {
                    Esc::Skipped
                }
            }
            'c' => Esc::Char(self.control()?),
            'd' => class(digit(ucc)),
            'e' => Esc::Char(0x1b),
            'f' => Esc::Char(0x0c),
            'h' => class(horiz_ws()),
            'k' => {
                if inclass {
                    return Err(Syntax);
                }
                if self.read() != c('<') {
                    return Err(Syntax); // \k is not followed by '<'
                }
                let first = self.read();
                let name = self.group_name(first)?;
                if !self.is_named(&name) {
                    return Err(Syntax); // named capturing group does not exist
                }
                if create {
                    self.unsupported("a backreference");
                    self.backref_seen += 1;
                    Esc::Node(Node::Seq(Vec::new()))
                } else {
                    Esc::Skipped
                }
            }
            'n' => Esc::Char(0x0a),
            'r' => Esc::Char(0x0d),
            's' => class(space(ucc)),
            't' => Esc::Char(0x09),
            'u' => Esc::Char(self.unicode()?),
            'v' => {
                // \v is VT as a range bound (JDK 8 compatibility), else vertical whitespace
                if isrange {
                    return Ok(Esc::Char(0x0b));
                }
                class(vert_ws())
            }
            'w' => class(word(ucc)),
            'x' => Esc::Char(self.hex()?),
            'z' => {
                if inclass {
                    return Err(Syntax);
                }
                node(self, |_| Node::Raw(r"\z"))
            }
            'C' | 'E' | 'F' | 'I' | 'J' | 'K' | 'L' | 'M' | 'O' | 'P' | 'Q' | 'T' | 'U' | 'Y' | 'g' | 'i' | 'j'
            | 'l' | 'm' | 'o' | 'p' | 'q' | 'y' => return Err(Syntax), // Illegal/unsupported escape sequence
            _ => Esc::Char(ch),
        })
    }

    /// Java `clazz(consume)`: a bracket class with nested classes, `&&` intersections and the
    /// shared Latin-1 `BitClass`.
    fn clazz(&mut self, consume: bool, depth: usize) -> PResult<Pred> {
        if depth > MAX_DEPTH {
            self.too_deep = true;
            return Err(Syntax);
        }
        let mut prev: Option<Pred> = None;
        let mut curr: Option<Pred> = None;
        // [`pred_depth`] of `prev` and `curr`: unions alternating with intersections nest one
        // level per operand at this one class level (Java's own stack is the limit there)
        let (mut prev_depth, mut curr_depth) = (0usize, 0usize);
        let bits = self.bits.len();
        self.bits.push([false; 256]);
        let mut is_neg = false;
        let mut has_bits = false;
        let mut ch = self.next();
        if ch == c('^') && self.t(self.cursor.wrapping_sub(1)) == c('[') {
            ch = self.next();
            is_neg = true;
        }
        loop {
            match char::from_u32(ch).unwrap_or('\u{0}') {
                '[' => {
                    let inner = self.clazz(true, depth + 1)?;
                    let d = pred_depth(&inner);
                    (curr, curr_depth) = (Some(inner.clone()), d);
                    let (p, pd) = union_depth(prev, prev_depth, inner, d);
                    (prev, prev_depth) = (Some(p), self.class_depth(pd)?);
                    ch = self.peek();
                    continue;
                }
                '&' => {
                    ch = self.next();
                    if ch == c('&') {
                        ch = self.next();
                        let mut right: Option<Pred> = None;
                        let mut right_depth = 0usize;
                        while ch != c(']') && ch != c('&') {
                            let part = if ch == c('[') {
                                self.clazz(true, depth + 1)?
                            } else {
                                self.unread(); // abc&&def
                                self.clazz(false, depth + 1)?
                            };
                            let d = pred_depth(&part);
                            let (r, rd) = union_depth(right, right_depth, part, d);
                            (right, right_depth) = (Some(r), self.class_depth(rd)?);
                            ch = self.peek();
                        }
                        if has_bits {
                            // bits used: union has high precedence
                            match prev {
                                None => {
                                    (prev, prev_depth) = (Some(Pred::Bits(bits)), 1);
                                    (curr, curr_depth) = (Some(Pred::Bits(bits)), 1);
                                }
                                Some(p) => {
                                    let (p, pd) = union_depth(Some(p), prev_depth, Pred::Bits(bits), 1);
                                    (prev, prev_depth) = (Some(p), self.class_depth(pd)?);
                                }
                            }
                            has_bits = false;
                        }
                        if right.is_some() {
                            (curr, curr_depth) = (right.clone(), right_depth);
                        }
                        let (p, pd) = match prev {
                            None => (right.ok_or(Syntax)?, right_depth), // Bad class syntax
                            Some(p) => and_depth(p, prev_depth, curr.clone().ok_or(Syntax)?, curr_depth), // Bad intersection syntax
                        };
                        (prev, prev_depth) = (Some(p), self.class_depth(pd)?);
                        continue;
                    }
                    // a literal '&'
                    self.unread();
                }
                '\u{0}' => {
                    if self.cursor >= self.pattern_length {
                        return Err(Syntax); // Unclosed character class
                    }
                }
                ']' if prev.is_some() || has_bits => {
                    if consume {
                        self.next();
                    }
                    let (p, pd) = match prev {
                        None => (Pred::Bits(bits), 1),
                        Some(p) if has_bits => union_depth(Some(p), prev_depth, Pred::Bits(bits), 1),
                        Some(p) => (p, prev_depth),
                    };
                    if is_neg {
                        self.class_depth(pd + 1)?;
                        return Ok(Pred::Not(Box::new(p)));
                    }
                    self.class_depth(pd)?;
                    return Ok(p);
                }
                _ => {} // a ']' first in the class is literal
            }
            curr = self.range(bits)?;
            match &curr {
                None => has_bits = true,
                Some(p) => {
                    curr_depth = pred_depth(p);
                    let (q, qd) = union_depth(prev, prev_depth, p.clone(), curr_depth);
                    (prev, prev_depth) = (Some(q), self.class_depth(qd)?);
                }
            }
            ch = self.peek();
        }
    }

    /// A class predicate nested deeper than [`MAX_CLASS_DEPTH`] stops parsing (like a group or
    /// class nested too deep); otherwise the depth is passed through.
    fn class_depth(&mut self, depth: usize) -> PResult<usize> {
        if depth > MAX_CLASS_DEPTH {
            self.too_deep = true;
            return Err(Syntax);
        }
        Ok(depth)
    }

    /// Java `bitsOrSingle`.
    fn bits_or_single(&mut self, bits: usize, ch: u32) -> Option<Pred> {
        let special = self.has(CASE_INSENSITIVE)
            && self.has(UNICODE_CASE)
            && matches!(ch, 0xff | 0xb5 | 0x49 | 0x69 | 0x53 | 0x73 | 0x4b | 0x6b | 0xc5 | 0xe5);
        if ch < 256 && !special {
            let ci = self.has(CASE_INSENSITIVE);
            let uc = self.has(UNICODE_CASE);
            let b = &mut self.bits[bits];
            if ci {
                if ch < 0x80 {
                    b[ascii_upper(ch) as usize] = true;
                    b[ascii_lower(ch) as usize] = true;
                } else if uc {
                    // Latin-1 letters keep both cases within Latin-1 (the exceptions went to `single`)
                    for x in [simple_lower(ch), simple_upper(ch)] {
                        if let Some(bit) = b.get_mut(x as usize) {
                            *bit = true;
                        }
                    }
                }
            }
            b[ch as usize] = true;
            return None;
        }
        Some(self.single(ch))
    }

    /// Java `single`: one character, case folded under `(?i)` (ASCII) or `(?iu)` (Unicode).
    fn single(&self, ch: u32) -> Pred {
        if self.has(CASE_INSENSITIVE) {
            if self.has(UNICODE_CASE) {
                return Pred::Set(fold_single(ch));
            }
            if ch < 0x80 {
                let (lo, up) = (ascii_lower(ch), ascii_upper(ch));
                if lo != up {
                    return set(&[(lo, lo), (up, up)]);
                }
            }
        }
        single_set(ch)
    }

    /// Java `range(bits)`: one character, a range, or an escape's class.
    fn range(&mut self, bits: usize) -> PResult<Option<Pred>> {
        let mut ch = self.peek();
        if ch == c('\\') {
            let e = self.next_escaped();
            if e == c('p') || e == c('P') {
                return Ok(Some(self.property(e == c('P'))?));
            }
            let isrange = self.t(self.cursor + 1) == c('-');
            self.unread();
            match self.escape(true, true, isrange)? {
                Esc::Char(x) => ch = x,
                Esc::Class(p) => return Ok(Some(p)),
                Esc::Node(_) | Esc::Skipped => return Err(Syntax),
            }
        } else {
            self.next();
        }
        if self.peek() == c('-') {
            let end_range = self.t(self.cursor + 1);
            if end_range == c('[') {
                return Ok(self.bits_or_single(bits, ch));
            }
            if end_range != c(']') {
                self.next();
                let mut m = self.peek();
                if m == c('\\') {
                    m = match self.escape(true, false, true)? {
                        Esc::Char(x) => x,
                        _ => return Err(Syntax), // a class as a range bound: Illegal character range
                    };
                } else {
                    self.next();
                }
                if m < ch {
                    return Err(Syntax); // Illegal character range
                }
                return Ok(Some(self.ci_range(ch, m)));
            }
        }
        Ok(self.bits_or_single(bits, ch))
    }

    /// Java `Range` / `CIRange` (ASCII folding: a letter is in when either case is in range) /
    /// `CIRangeU` (Unicode folding: a character is in when its upper case, or the lower case of
    /// that, is in range).
    fn ci_range(&self, lo: u32, hi: u32) -> Pred {
        let mut ranges = vec![(lo, hi)];
        if self.has(CASE_INSENSITIVE) && self.has(UNICODE_CASE) {
            let inside = |x: u32| (lo..=hi).contains(&x);
            for &(ch, up, low) in case_table() {
                if inside(up) || inside(low) {
                    ranges.push((ch, ch));
                }
            }
        } else if self.has(CASE_INSENSITIVE) {
            for l in 0x61..=0x7a {
                let u = l - 0x20;
                let (l_in, u_in) = ((lo..=hi).contains(&l), (lo..=hi).contains(&u));
                if l_in && !u_in {
                    ranges.push((u, u));
                } else if u_in && !l_in {
                    ranges.push((l, l));
                }
            }
        }
        Pred::Set(ranges)
    }

    /// Java `family(singleLetter, isComplement)`: `\p{…}` and friends.
    fn family(&mut self, single_letter: bool, complement: bool) -> PResult<Pred> {
        self.next();
        let name: String = if single_letter {
            let ch = self.t(self.cursor);
            self.read();
            char::from_u32(ch).map(String::from).unwrap_or_default()
        } else {
            let i = self.cursor;
            self.mark(c('}'));
            while self.read() != c('}') {}
            self.mark(0);
            let j = self.cursor;
            if j > self.pattern_length {
                return Err(Syntax); // Unclosed character family
            }
            if i + 1 >= j {
                return Err(Syntax); // Empty character family
            }
            self.temp[i..j - 1].iter().filter_map(|&x| char::from_u32(x)).collect()
        };
        let ci = self.has(CASE_INSENSITIVE);
        let p = if let Some(eq) = name.find('=') {
            let value = &name[eq + 1..];
            match name[..eq].to_lowercase().as_str() {
                "sc" | "script" => script(value),
                "blk" | "block" => for_unicode_block(value),
                "gc" | "general_category" => for_property(value, ci),
                _ => None,
            }
        } else if let Some(block) = name.strip_prefix("In") {
            for_unicode_block(block)
        } else if let Some(short) = name.strip_prefix("Is") {
            for_unicode_property(short, ci).or_else(|| for_property(short, ci)).or_else(|| script(short))
        } else {
            let posix = if self.has(UNICODE_CHARACTER_CLASS) { posix_predicate(&name.to_uppercase(), ci) } else { None };
            posix.or_else(|| for_property(&name, ci))
        };
        let p = p.ok_or(Syntax)?; // Unknown character property name
        Ok(if complement { Pred::Not(Box::new(p)) } else { p })
    }

    /// Java `groupname(ch)`: a Latin letter, then letters and digits, then `>`.
    fn group_name(&mut self, mut ch: u32) -> PResult<String> {
        if !is_ascii_alpha(ch) {
            return Err(Syntax);
        }
        let mut name = String::new();
        loop {
            name.push(char::from_u32(ch).unwrap_or('?'));
            ch = self.read();
            if !is_ascii_alnum(ch) {
                break;
            }
        }
        if ch != c('>') {
            return Err(Syntax);
        }
        Ok(name)
    }

    /// Java `group0`: groups, lookaround, flags; returns `None` for an inline modifier `(?i)`.
    fn group0(&mut self, depth: usize) -> PResult<Option<Node>> {
        if depth >= MAX_DEPTH {
            self.too_deep = true;
            return Err(Syntax);
        }
        let save = self.flags0;
        let mut ch = self.next();
        let head: Node;
        if ch == c('?') {
            ch = self.skip();
            match char::from_u32(ch).unwrap_or('\u{0}') {
                ':' => head = Node::Group(None, Box::new(self.expr(depth + 1)?)),
                '=' | '!' => {
                    self.expr(depth + 1)?;
                    self.unsupported("lookahead");
                    head = Node::Seq(Vec::new());
                }
                '>' => {
                    self.expr(depth + 1)?;
                    self.unsupported("an atomic group");
                    head = Node::Seq(Vec::new());
                }
                '<' => {
                    ch = self.read();
                    if ch != c('=') && ch != c('!') {
                        let name = self.group_name(ch)?;
                        if self.is_named(&name) {
                            return Err(Syntax); // Named capturing group is already defined
                        }
                        let k = self.capturing_group_count;
                        self.capturing_group_count += 1;
                        self.named_groups.push((Str::from(name), k));
                        head = Node::Group(Some(k), Box::new(self.expr(depth + 1)?));
                    } else {
                        let backrefs_before = self.backref_seen;
                        let body = self.expr(depth + 1)?;
                        if !lookbehind_valid(&body) || self.backref_seen > backrefs_before {
                            return Err(Syntax); // Look-behind group does not have an obvious maximum length
                        }
                        self.unsupported("lookbehind");
                        head = Node::Seq(Vec::new());
                    }
                }
                '$' | '@' => return Err(Syntax), // Unknown group type
                _ => {
                    self.unread();
                    self.add_flag();
                    ch = self.read();
                    if ch == c(')') {
                        return Ok(None); // inline modifier only: the flags stay in effect
                    }
                    if ch != c(':') {
                        return Err(Syntax); // Unknown inline modifier
                    }
                    head = Node::Group(None, Box::new(self.expr(depth + 1)?));
                }
            }
        } else {
            let k = self.capturing_group_count;
            self.capturing_group_count += 1;
            head = Node::Group(Some(k), Box::new(self.expr(depth + 1)?));
        }
        self.accept(c(')'))?; // Unclosed group
        self.flags0 = save;
        Ok(Some(self.closure(head)?))
    }

    /// Java `addFlag` / `subFlag`.
    fn add_flag(&mut self) {
        let mut ch = self.peek();
        loop {
            let f = match char::from_u32(ch).unwrap_or('\u{0}') {
                'i' => CASE_INSENSITIVE,
                'm' => MULTILINE,
                's' => DOTALL,
                'd' => UNIX_LINES,
                'u' => UNICODE_CASE,
                'c' => CANON_EQ,
                'x' => COMMENTS,
                'U' => UNICODE_CHARACTER_CLASS | UNICODE_CASE,
                '-' => {
                    self.next();
                    self.sub_flag();
                    return;
                }
                _ => return,
            };
            self.flags0 |= f;
            ch = self.next();
        }
    }

    fn sub_flag(&mut self) {
        let mut ch = self.peek();
        loop {
            let f = match char::from_u32(ch).unwrap_or('\u{0}') {
                'i' => CASE_INSENSITIVE,
                'm' => MULTILINE,
                's' => DOTALL,
                'd' => UNIX_LINES,
                'u' => UNICODE_CASE,
                'c' => CANON_EQ,
                'x' => COMMENTS,
                'U' => UNICODE_CHARACTER_CLASS | UNICODE_CASE,
                _ => return,
            };
            self.flags0 &= !f;
            ch = self.next();
        }
    }

    /// Java `qtype`.
    fn qtype(&mut self) -> Quant {
        let ch = self.next();
        if ch == c('?') {
            self.next();
            Quant::Lazy
        } else if ch == c('+') {
            self.next();
            Quant::Possessive
        } else {
            Quant::Greedy
        }
    }

    fn repeat(&mut self, node: Node, min: u32, max: Option<u32>, q: Quant) -> Node {
        if q == Quant::Possessive {
            self.unsupported("a possessive quantifier");
        }
        Node::Repeat { node: Box::new(node), min, max, lazy: q == Quant::Lazy }
    }

    /// Java `closure(prev)`: `?`, `*`, `+`, `{n}`, `{n,}`, `{n,m}` and their lazy/possessive forms.
    fn closure(&mut self, prev: Node) -> PResult<Node> {
        let ch = self.peek();
        Ok(match char::from_u32(ch).unwrap_or('\u{0}') {
            '?' => {
                let q = self.qtype();
                self.repeat(prev, 0, Some(1), q)
            }
            '*' => {
                let q = self.qtype();
                self.repeat(prev, 0, None, q)
            }
            '+' => {
                let q = self.qtype();
                self.repeat(prev, 1, None, q)
            }
            '{' => {
                let mut ch = self.skip();
                if !is_ascii_digit(ch) {
                    return Err(Syntax); // Illegal repetition
                }
                let mut cmin: i32 = 0;
                loop {
                    cmin = cmin.checked_mul(10).and_then(|v| v.checked_add((ch - 0x30) as i32)).ok_or(Syntax)?;
                    ch = self.read();
                    if !is_ascii_digit(ch) {
                        break;
                    }
                }
                let cmax: i32;
                if ch == c(',') {
                    ch = self.read();
                    if ch == c('}') {
                        self.unread();
                        let q = self.qtype();
                        return Ok(self.repeat(prev, cmin as u32, None, q));
                    }
                    let mut m: i32 = 0;
                    while is_ascii_digit(ch) {
                        m = m.checked_mul(10).and_then(|v| v.checked_add((ch - 0x30) as i32)).ok_or(Syntax)?;
                        ch = self.read();
                    }
                    cmax = m;
                } else {
                    cmax = cmin;
                }
                if ch != c('}') {
                    return Err(Syntax); // Unclosed counted closure
                }
                if cmax < cmin {
                    return Err(Syntax); // Illegal repetition range
                }
                self.unread();
                let q = self.qtype();
                self.repeat(prev, cmin as u32, Some(cmax as u32), q)
            }
            _ => prev,
        })
    }

    /// Java `c()`: `\cX` is X xor 64.
    fn control(&mut self) -> PResult<u32> {
        if self.cursor < self.pattern_length {
            return Ok(self.read() ^ 64);
        }
        Err(Syntax)
    }

    /// Java `o()`: `\0n`, `\0nn`, `\0mnn` (m ≤ 3).
    fn octal(&mut self) -> PResult<u32> {
        let is_oct = |x: u32| (0x30..=0x37).contains(&x);
        let n = self.read();
        if is_oct(n) {
            let m = self.read();
            if is_oct(m) {
                let o = self.read();
                if is_oct(o) && (0x30..=0x33).contains(&n) {
                    return Ok((n - 0x30) * 64 + (m - 0x30) * 8 + (o - 0x30));
                }
                self.unread();
                return Ok((n - 0x30) * 8 + (m - 0x30));
            }
            self.unread();
            return Ok(n - 0x30);
        }
        Err(Syntax)
    }

    /// Java `x()`: `\xhh` or `\x{h…}`.
    fn hex(&mut self) -> PResult<u32> {
        let n = self.read();
        if is_hex_digit(n) {
            let m = self.read();
            if is_hex_digit(m) {
                return Ok(hex_value(n) * 16 + hex_value(m));
            }
        } else if n == c('{') && is_hex_digit(self.peek()) {
            let mut ch: u32 = 0;
            let mut n;
            loop {
                n = self.read();
                if !is_hex_digit(n) {
                    break;
                }
                ch = (ch << 4) + hex_value(n);
                if ch > 0x10ffff {
                    return Err(Syntax); // Hexadecimal codepoint is too big
                }
            }
            if n != c('}') {
                return Err(Syntax);
            }
            return Ok(ch);
        }
        Err(Syntax)
    }

    fn uxxxx(&mut self) -> PResult<u32> {
        let mut n = 0;
        for _ in 0..4 {
            let ch = self.read();
            if !is_hex_digit(ch) {
                return Err(Syntax);
            }
            n = n * 16 + hex_value(ch);
        }
        Ok(n)
    }

    /// Java `u()`: `\uXXXX`, a surrogate pair of two `\u` escapes combined.
    fn unicode(&mut self) -> PResult<u32> {
        let n = self.uxxxx()?;
        if (0xd800..=0xdbff).contains(&n) {
            let cur = self.cursor;
            if self.read() == c('\\') && self.read() == c('u') {
                let n2 = self.uxxxx()?;
                if (0xdc00..=0xdfff).contains(&n2) {
                    return Ok(0x10000 + ((n - 0xd800) << 10) + (n2 - 0xdc00));
                }
            }
            self.cursor = cur;
        }
        Ok(n)
    }

    /// Java `N()`'s syntax (`\N{name}`); the name itself cannot be looked up here.
    fn char_name(&mut self) -> PResult<()> {
        if self.read() == c('{') {
            while self.read() != c('}') {
                if self.cursor >= self.pattern_length {
                    return Err(Syntax);
                }
            }
            return Ok(());
        }
        Err(Syntax)
    }
}

/// Java `Integer.MAX_VALUE` as a repetition bound (`Pattern.MAX_REPS`).
const MAX_REPS: i32 = i32::MAX;

/// Java's lookbehind check: `TreeInfo.maxValid` after `study()` of the body, with Java's `int`
/// arithmetic. `x*` on a single character only adds `MAX_REPS` (wrapping, still valid); a
/// counted repetition is invalid when `max * count + before` overflows; a quantified group
/// with alternatives (a `Loop`) and a backreference are always invalid; and an alternation
/// studies everything after it from scratch and adds the length before it afterwards (Java
/// `Branch.study`), which decides what "before" is for the overflow checks that follow.
fn lookbehind_valid(body: &Node) -> bool {
    let mut info = (0i32, true);
    study(vec![body], &mut info);
    info.1
}

/// Java `Node.study` along a chain of nodes (`next.study(info)`), for `info = (maxLength,
/// maxValid)`. Plain groups and sequences are part of the chain.
fn study(mut chain: Vec<&Node>, info: &mut (i32, bool)) {
    chain.reverse(); // a stack: the next node on top
    while let Some(n) = chain.pop() {
        match n {
            Node::Seq(items) => chain.extend(items.iter().rev()),
            Node::Group(_, body) => chain.push(body),
            Node::Alt(alts) => {
                let alternatives: Vec<&Node> = alts.iter().collect();
                branch(&alternatives, chain, info);
                return;
            }
            Node::Repeat { node, min: 0, max: Some(1), .. } if matches!(**node, Node::Group(..)) => {
                // `(…)?` is a Branch of the group and nothing
                let empty = Node::Seq(Vec::new());
                branch(&[&**node, &empty], chain, info);
                return;
            }
            Node::Char(..) | Node::Class(..) => info.0 = info.0.wrapping_add(1),
            Node::LineEnding => info.0 = info.0.wrapping_add(2),
            Node::Raw(_) | Node::Caret { .. } | Node::Dollar { .. } | Node::LastMatch(_) => {}
            Node::Repeat { node, min, max, lazy } => {
                let ques = *min == 0 && *max == Some(1);
                let single_char = matches!(**node, Node::Char(..) | Node::Class(..));
                if ques {
                    study(vec![&**node], info); // Java `Ques`: the atom's length, accumulated
                } else if matches!(**node, Node::Group(..)) && !deterministic(node) {
                    info.1 = false; // Java `Loop`
                    return;
                } else if single_char && !*lazy && max.is_none() {
                    // Java `CharPropertyGreedy`
                    if info.1 {
                        info.0 = info.0.wrapping_add(MAX_REPS);
                    }
                } else {
                    // Java `Curly` / `GroupCurly`: the atom studied alone
                    let (before, valid) = *info;
                    let mut atom = (0i32, true);
                    study(vec![&**node], &mut atom);
                    let count = max.map_or(MAX_REPS, |m| m.min(MAX_REPS as u32) as i32);
                    if valid && atom.1 {
                        let total = atom.0.wrapping_mul(count).wrapping_add(before);
                        *info = (total, total >= before);
                    } else {
                        info.1 = false;
                    }
                }
            }
        }
    }
}

/// Java `Branch.study`: the longest alternative (each from scratch), then the rest of the chain
/// from scratch, then the length before the branch added.
fn branch(alternatives: &[&Node], rest: Vec<&Node>, info: &mut (i32, bool)) {
    let (before, mut valid) = *info;
    let mut longest = -1i32;
    for a in alternatives {
        let mut sub = (0i32, true);
        study(vec![*a], &mut sub);
        longest = longest.max(sub.0);
        valid &= sub.1;
    }
    let head = before.wrapping_add(longest);
    let mut tail = (0i32, true);
    let mut rest = rest;
    rest.reverse(); // back to chain order
    study(rest, &mut tail);
    *info = (tail.0.wrapping_add(head), tail.1 && valid);
}

/// Java `TreeInfo.deterministic` of a group body: no alternation, no `?`, no variable count. A
/// quantified group with such a body becomes a `GroupCurly`, which matches each iteration in
/// isolation (no backtracking into it) — otherwise a `Loop`.
fn deterministic(n: &Node) -> bool {
    match n {
        Node::Seq(items) => items.iter().all(deterministic),
        Node::Alt(_) => false,
        Node::Char(..) | Node::Class(..) | Node::Raw(_) | Node::LineEnding => true,
        Node::Caret { .. } | Node::Dollar { .. } | Node::LastMatch(_) => true,
        Node::Group(_, body) => deterministic(body),
        Node::Repeat { node, min, max, .. } => *max == Some(*min) && deterministic(node),
    }
}

/// True if the node can only match the empty string (assertions, `{0}`).
fn zero_width(n: &Node) -> bool {
    match n {
        Node::Seq(items) => items.iter().all(zero_width),
        Node::Raw(_) | Node::Caret { .. } | Node::Dollar { .. } | Node::LastMatch(_) => true,
        Node::Group(_, body) => zero_width(body),
        Node::Repeat { node, max, .. } => *max == Some(0) || zero_width(node),
        Node::Alt(alts) => alts.iter().all(zero_width),
        Node::Char(..) | Node::Class(..) | Node::LineEnding => false,
    }
}

/// Whether a match of `n` can, and whether it must, consume input: `(can, must)`.
fn consumes(n: &Node) -> (bool, bool) {
    match n {
        Node::Seq(items) => items.iter().map(consumes).fold((false, false), |a, b| (a.0 || b.0, a.1 || b.1)),
        Node::Alt(alts) => alts.iter().map(consumes).fold((false, true), |a, b| (a.0 || b.0, a.1 && b.1)),
        Node::Char(..) | Node::Class(..) | Node::LineEnding => (true, true),
        Node::Raw(_) | Node::Caret { .. } | Node::Dollar { .. } | Node::LastMatch(_) => (false, false),
        Node::Group(_, body) => consumes(body),
        Node::Repeat { max: Some(0), .. } => (false, false),
        Node::Repeat { node, min, .. } => {
            let (can, must) = consumes(node);
            (can, must && *min > 0)
        }
    }
}

/// What a match attempt has consumed after `n`, having consumed `before`.
fn consumed_after(n: &Node, before: Consumed) -> Consumed {
    match consumes(n) {
        (_, true) => Consumed::Something,
        (true, false) if before == Consumed::Nothing => Consumed::Either,
        _ => before,
    }
}

/// Gives every `\G` in `n` what a match attempt has consumed when it gets there, `before` being
/// what it has consumed when it gets to `n`. Java's `\G` holds at one position, the end of the
/// previous match, and matching only moves forward: so it holds where an attempt starting there
/// has consumed nothing, and nowhere else. Returns whether some `\G` is reached either way
/// ([`Consumed::Either`]) — which no pattern without a position test can tell apart.
fn mark_last_match(n: &mut Node, before: Consumed) -> bool {
    match n {
        Node::Seq(items) => {
            let (mut at, mut either) = (before, false);
            for i in items {
                either |= mark_last_match(i, at);
                at = consumed_after(i, at);
            }
            either
        }
        Node::Alt(alts) => alts.iter_mut().fold(false, |either, a| mark_last_match(a, before) | either),
        Node::Group(_, body) => mark_last_match(body, before),
        Node::Repeat { max: Some(0), .. } => false, // never runs
        Node::Repeat { node, max, .. } => {
            // an iteration after the first starts where the one before it ended
            let again = if *max == Some(1) { before } else { consumed_after(node, before) };
            mark_last_match(node, if again == before { before } else { Consumed::Either })
        }
        Node::LastMatch(at) => {
            *at = before;
            before == Consumed::Either
        }
        Node::Char(..) | Node::Class(..) | Node::Raw(_) | Node::LineEnding | Node::Caret { .. } | Node::Dollar { .. } => false,
    }
}

// ---- Java's character classes as `regex` crate classes ---------------------------------------------

fn digit(ucc: bool) -> Pred {
    if ucc {
        Pred::Prop(r"\p{Nd}")
    } else {
        set(&[(0x30, 0x39)])
    }
}

fn space(ucc: bool) -> Pred {
    if ucc {
        white_space()
    } else {
        set(&[(0x09, 0x0d), (0x20, 0x20)])
    }
}

fn word(ucc: bool) -> Pred {
    if ucc {
        Pred::Prop(r"\p{Alphabetic}\p{Mn}\p{Me}\p{Mc}\p{Nd}\p{Pc}\x{200C}\x{200D}")
    } else {
        set(&[(0x30, 0x39), (0x41, 0x5a), (0x5f, 0x5f), (0x61, 0x7a)])
    }
}

/// Java `HorizWS`.
fn horiz_ws() -> Pred {
    set(&[(0x09, 0x09), (0x20, 0x20), (0xa0, 0xa0), (0x1680, 0x1680), (0x180e, 0x180e), (0x2000, 0x200a), (0x202f, 0x202f), (0x205f, 0x205f), (0x3000, 0x3000)])
}

/// Java `VertWS`.
fn vert_ws() -> Pred {
    set(&[(0x0a, 0x0d), (0x85, 0x85), (0x2028, 0x2029)])
}

/// Java `CharPredicates.WHITE_SPACE`.
fn white_space() -> Pred {
    Pred::Union(vec![Pred::Prop(r"\p{Zs}\p{Zl}\p{Zp}"), set(&[(0x09, 0x0d), (0x85, 0x85)])])
}

/// Java `CharPredicates.HEX_DIGIT`.
fn hex_digit() -> Pred {
    Pred::Union(vec![
        Pred::Prop(r"\p{Nd}"),
        set(&[(0x30, 0x39), (0x41, 0x46), (0x61, 0x66), (0xff10, 0xff19), (0xff21, 0xff26), (0xff41, 0xff46)]),
    ])
}

/// Java `CharPredicates.forUnicodeScript`: the name must look like a script name; the crate
/// resolves it (loosely: case, `_` and `-` are ignored).
fn script(name: &str) -> Option<Pred> {
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return None;
    }
    Some(Pred::Script(name.to_string()))
}

const CASED: &str = r"\p{Lowercase}\p{Uppercase}\p{Lt}";

/// Java `CharPredicates.getPosixPredicate` (the Unicode POSIX classes: `(?U)\p{Alpha}`,
/// `\p{IsAlpha}`).
fn posix_predicate(upper: &str, ci: bool) -> Option<Pred> {
    Some(match upper {
        "ALPHA" => Pred::Prop(r"\p{Alphabetic}"),
        "LOWER" => Pred::Prop(if ci { CASED } else { r"\p{Lowercase}" }),
        "UPPER" => Pred::Prop(if ci { CASED } else { r"\p{Uppercase}" }),
        "SPACE" => white_space(),
        "PUNCT" => Pred::Prop(r"\p{P}"),
        "XDIGIT" => hex_digit(),
        "ALNUM" => Pred::Prop(r"\p{Alphabetic}\p{Nd}"),
        "CNTRL" => Pred::Prop(r"\p{Cc}"),
        "DIGIT" => Pred::Prop(r"\p{Nd}"),
        "BLANK" => Pred::Union(vec![Pred::Prop(r"\p{Zs}"), single_set(0x09)]),
        "GRAPH" => graph(),
        "PRINT" => Pred::And(vec![
            Pred::Union(vec![graph(), Pred::Prop(r"\p{Zs}"), single_set(0x09)]),
            Pred::Not(Box::new(Pred::Prop(r"\p{Cc}"))),
        ]),
        _ => return None,
    })
}

/// Java `CharPredicates.GRAPH`: not a separator, control, surrogate or unassigned.
fn graph() -> Pred {
    Pred::Not(Box::new(Pred::Prop(r"\p{Zs}\p{Zl}\p{Zp}\p{Cc}\p{Cn}")))
}

/// Java `CharPredicates.forUnicodeProperty` (`\p{IsAlphabetic}` …): binary properties, then the
/// Unicode POSIX classes.
fn for_unicode_property(name: &str, ci: bool) -> Option<Pred> {
    let upper = name.to_uppercase();
    Some(match upper.as_str() {
        "ALPHABETIC" => Pred::Prop(r"\p{Alphabetic}"),
        "ASSIGNED" => Pred::Not(Box::new(Pred::Prop(r"\p{Cn}"))),
        "CONTROL" => Pred::Prop(r"\p{Cc}"),
        "EMOJI" => Pred::Prop(r"\p{Emoji}"),
        "EMOJI_PRESENTATION" => Pred::Prop(r"\p{Emoji_Presentation}"),
        "EMOJI_MODIFIER" => Pred::Prop(r"\p{Emoji_Modifier}"),
        "EMOJI_MODIFIER_BASE" => Pred::Prop(r"\p{Emoji_Modifier_Base}"),
        "EMOJI_COMPONENT" => Pred::Prop(r"\p{Emoji_Component}"),
        "EXTENDED_PICTOGRAPHIC" => Pred::Prop(r"\p{Extended_Pictographic}"),
        "HEXDIGIT" | "HEX_DIGIT" => hex_digit(),
        "IDEOGRAPHIC" => Pred::Prop(r"\p{Ideographic}"),
        "JOINCONTROL" | "JOIN_CONTROL" => set(&[(0x200c, 0x200d)]),
        "LETTER" => Pred::Prop(r"\p{L}"),
        "LOWERCASE" => Pred::Prop(if ci { CASED } else { r"\p{Lowercase}" }),
        "NONCHARACTERCODEPOINT" | "NONCHARACTER_CODE_POINT" => noncharacters(),
        "TITLECASE" => Pred::Prop(if ci { CASED } else { r"\p{Lt}" }),
        "PUNCTUATION" => Pred::Prop(r"\p{P}"),
        "UPPERCASE" => Pred::Prop(if ci { CASED } else { r"\p{Uppercase}" }),
        "WHITESPACE" | "WHITE_SPACE" => white_space(),
        "WORD" => word(true),
        _ => return posix_predicate(&upper, ci),
    })
}

/// Java `NONCHARACTER_CODE_POINT`: U+FDD0..U+FDEF and the last two code points of every plane.
fn noncharacters() -> Pred {
    let mut r = vec![(0xfdd0, 0xfdef)];
    for plane in 0..=0x10u32 {
        r.push((plane * 0x10000 + 0xfffe, plane * 0x10000 + 0xffff));
    }
    Pred::Set(r)
}

/// Java `CharPredicates.forProperty(name, caseIns)`: general categories (case-sensitive names),
/// the ASCII POSIX classes and the `java…` methods of `Character`.
fn for_property(name: &str, ci: bool) -> Option<Pred> {
    const LETTER_CASES: &str = r"\p{Lu}\p{Ll}\p{Lt}";
    const ASCII_ALPHA: &[(u32, u32)] = &[(0x41, 0x5a), (0x61, 0x7a)];
    Some(match name {
        "Cn" => Pred::Prop(r"\p{Cn}"),
        "Lu" => Pred::Prop(if ci { LETTER_CASES } else { r"\p{Lu}" }),
        "Ll" => Pred::Prop(if ci { LETTER_CASES } else { r"\p{Ll}" }),
        "Lt" => Pred::Prop(if ci { LETTER_CASES } else { r"\p{Lt}" }),
        "Lm" => Pred::Prop(r"\p{Lm}"),
        "Lo" => Pred::Prop(r"\p{Lo}"),
        "Mn" => Pred::Prop(r"\p{Mn}"),
        "Me" => Pred::Prop(r"\p{Me}"),
        "Mc" => Pred::Prop(r"\p{Mc}"),
        "Nd" => Pred::Prop(r"\p{Nd}"),
        "Nl" => Pred::Prop(r"\p{Nl}"),
        "No" => Pred::Prop(r"\p{No}"),
        "Zs" => Pred::Prop(r"\p{Zs}"),
        "Zl" => Pred::Prop(r"\p{Zl}"),
        "Zp" => Pred::Prop(r"\p{Zp}"),
        "Cc" => Pred::Prop(r"\p{Cc}"),
        "Cf" => Pred::Prop(r"\p{Cf}"),
        "Co" => Pred::Prop(r"\p{Co}"),
        "Cs" => set(&[]), // surrogates never occur in a Rust string
        "Pd" => Pred::Prop(r"\p{Pd}"),
        "Ps" => Pred::Prop(r"\p{Ps}"),
        "Pe" => Pred::Prop(r"\p{Pe}"),
        "Pc" => Pred::Prop(r"\p{Pc}"),
        "Po" => Pred::Prop(r"\p{Po}"),
        "Sm" => Pred::Prop(r"\p{Sm}"),
        "Sc" => Pred::Prop(r"\p{Sc}"),
        "Sk" => Pred::Prop(r"\p{Sk}"),
        "So" => Pred::Prop(r"\p{So}"),
        "Pi" => Pred::Prop(r"\p{Pi}"),
        "Pf" => Pred::Prop(r"\p{Pf}"),
        "L" => Pred::Prop(r"\p{L}"),
        "M" => Pred::Prop(r"\p{M}"),
        "N" => Pred::Prop(r"\p{N}"),
        "Z" => Pred::Prop(r"\p{Z}"),
        "C" => Pred::Prop(r"\p{C}"),
        "P" => Pred::Prop(r"\p{P}"),
        "S" => Pred::Prop(r"\p{S}"),
        "LC" => Pred::Prop(r"\p{LC}"),
        "LD" => Pred::Prop(r"\p{L}\p{Nd}"),
        "L1" => set(&[(0x00, 0xff)]),
        "all" => set(&[(0, 0x10ffff)]),
        // POSIX classes (US-ASCII only)
        "ASCII" => set(&[(0x00, 0x7f)]),
        "Alnum" => set(&[(0x30, 0x39), (0x41, 0x5a), (0x61, 0x7a)]),
        "Alpha" => set(ASCII_ALPHA),
        "Blank" => set(&[(0x09, 0x09), (0x20, 0x20)]),
        "Cntrl" => set(&[(0x00, 0x1f), (0x7f, 0x7f)]),
        "Digit" => set(&[(0x30, 0x39)]),
        "Graph" => set(&[(0x21, 0x7e)]),
        "Lower" => set(if ci { ASCII_ALPHA } else { &[(0x61, 0x7a)] }),
        "Print" => set(&[(0x20, 0x7e)]),
        "Punct" => set(&[(0x21, 0x2f), (0x3a, 0x40), (0x5b, 0x60), (0x7b, 0x7e)]),
        "Space" => set(&[(0x09, 0x0d), (0x20, 0x20)]),
        "Upper" => set(if ci { ASCII_ALPHA } else { &[(0x41, 0x5a)] }),
        "XDigit" => set(&[(0x30, 0x39), (0x41, 0x46), (0x61, 0x66)]),
        // java.lang.Character methods
        "javaLowerCase" => Pred::Prop(if ci { CASED } else { r"\p{Lowercase}" }),
        "javaUpperCase" => Pred::Prop(if ci { CASED } else { r"\p{Uppercase}" }),
        "javaAlphabetic" => Pred::Prop(r"\p{Alphabetic}"),
        "javaIdeographic" => Pred::Prop(r"\p{Ideographic}"),
        "javaTitleCase" => Pred::Prop(if ci { CASED } else { r"\p{Lt}" }),
        "javaDigit" => Pred::Prop(r"\p{Nd}"),
        "javaDefined" => Pred::Not(Box::new(Pred::Prop(r"\p{Cn}"))),
        "javaLetter" => Pred::Prop(r"\p{L}"),
        "javaLetterOrDigit" => Pred::Prop(r"\p{L}\p{Nd}"),
        "javaJavaIdentifierStart" => Pred::Prop(r"\p{L}\p{Nl}\p{Sc}\p{Pc}"),
        "javaJavaIdentifierPart" => Pred::Prop(r"\p{L}\p{Sc}\p{Pc}\p{Nd}\p{Nl}\p{Mc}\p{Mn}\x00-\x08\x0E-\x1B\x7F-\x{9F}\p{Cf}"),
        "javaUnicodeIdentifierStart" => Pred::Prop(r"\p{ID_Start}"),
        "javaUnicodeIdentifierPart" => Pred::Prop(r"\p{ID_Continue}\x00-\x08\x0E-\x1B\x7F-\x{9F}\p{Cf}"),
        "javaIdentifierIgnorable" => Pred::Prop(r"\x00-\x08\x0E-\x1B\x7F-\x{9F}\p{Cf}"),
        "javaSpaceChar" => Pred::Prop(r"\p{Z}"),
        "javaWhitespace" => Pred::Union(vec![
            set(&[(0x09, 0x0d), (0x1c, 0x1f)]),
            Pred::And(vec![Pred::Prop(r"\p{Z}"), Pred::Not(Box::new(set(&[(0xa0, 0xa0), (0x2007, 0x2007), (0x202f, 0x202f)])))]),
        ]),
        "javaISOControl" => set(&[(0x00, 0x1f), (0x7f, 0x9f)]),
        "javaMirrored" => Pred::Prop(r"\p{Bidi_Mirrored}"),
        _ => return None,
    })
}

/// Java `CharPredicates.forUnicodeBlock(name)`: `Character.UnicodeBlock.forName` — the block's id
/// (`BASIC_LATIN`), or its Unicode name with or without spaces (`Basic Latin`, `BasicLatin`), in any
/// case — as the block's range (`UnicodeBlock.of(ch) == block`).
fn for_unicode_block(name: &str) -> Option<Pred> {
    let key = name.to_uppercase();
    let matches = |k: &str| !k.is_empty() && (key == k || key == k.replace(' ', ""));
    UNICODE_BLOCKS.iter().find_map(|&(first, last, names)| {
        let (id, others) = names.split_once('|').unwrap_or((names, ""));
        let found = key == id
            || if names.len() == id.len() {
                id.contains('_') && matches(&id.replace('_', " "))
            } else {
                others.split('|').any(matches)
            };
        // a block with no code points (`SURROGATES_AREA`) is an empty range: it matches nothing
        found.then(|| Pred::Set(vec![(first, last)]))
    })
}

/// Java 25's `Character.UnicodeBlock`s (Unicode 16): `(first, last, names)`. `names` is the block's
/// id when its other names are the id with spaces and without (`BASIC_LATIN`: `BASIC LATIN`,
/// `BASICLATIN`); otherwise `ID|name|…`, each listed name with spaces also standing for itself
/// without them (`LATIN_1_SUPPLEMENT|LATIN-1 SUPPLEMENT`); `ID|` has no other names. Generated from
/// the JDK and checked against `UnicodeBlock`'s own lookup table (339 blocks, 782 names).
#[rustfmt::skip]
const UNICODE_BLOCKS: &[(u32, u32, &str)] = &[
    (0x0, 0x7F, "BASIC_LATIN"),
    (0x80, 0xFF, "LATIN_1_SUPPLEMENT|LATIN-1 SUPPLEMENT"),
    (0x100, 0x17F, "LATIN_EXTENDED_A|LATIN EXTENDED-A"),
    (0x180, 0x24F, "LATIN_EXTENDED_B|LATIN EXTENDED-B"),
    (0x250, 0x2AF, "IPA_EXTENSIONS"),
    (0x2B0, 0x2FF, "SPACING_MODIFIER_LETTERS"),
    (0x300, 0x36F, "COMBINING_DIACRITICAL_MARKS"),
    (0x370, 0x3FF, "GREEK|GREEK AND COPTIC"),
    (0x400, 0x4FF, "CYRILLIC"),
    (0x500, 0x52F, "CYRILLIC_SUPPLEMENTARY|CYRILLIC SUPPLEMENT|CYRILLIC SUPPLEMENTARY"),
    (0x530, 0x58F, "ARMENIAN"),
    (0x590, 0x5FF, "HEBREW"),
    (0x600, 0x6FF, "ARABIC"),
    (0x700, 0x74F, "SYRIAC"),
    (0x750, 0x77F, "ARABIC_SUPPLEMENT"),
    (0x780, 0x7BF, "THAANA"),
    (0x7C0, 0x7FF, "NKO"),
    (0x800, 0x83F, "SAMARITAN"),
    (0x840, 0x85F, "MANDAIC"),
    (0x860, 0x86F, "SYRIAC_SUPPLEMENT"),
    (0x870, 0x89F, "ARABIC_EXTENDED_B|ARABIC EXTENDED-B"),
    (0x8A0, 0x8FF, "ARABIC_EXTENDED_A|ARABIC EXTENDED-A"),
    (0x900, 0x97F, "DEVANAGARI"),
    (0x980, 0x9FF, "BENGALI"),
    (0xA00, 0xA7F, "GURMUKHI"),
    (0xA80, 0xAFF, "GUJARATI"),
    (0xB00, 0xB7F, "ORIYA"),
    (0xB80, 0xBFF, "TAMIL"),
    (0xC00, 0xC7F, "TELUGU"),
    (0xC80, 0xCFF, "KANNADA"),
    (0xD00, 0xD7F, "MALAYALAM"),
    (0xD80, 0xDFF, "SINHALA"),
    (0xE00, 0xE7F, "THAI"),
    (0xE80, 0xEFF, "LAO"),
    (0xF00, 0xFFF, "TIBETAN"),
    (0x1000, 0x109F, "MYANMAR"),
    (0x10A0, 0x10FF, "GEORGIAN"),
    (0x1100, 0x11FF, "HANGUL_JAMO"),
    (0x1200, 0x137F, "ETHIOPIC"),
    (0x1380, 0x139F, "ETHIOPIC_SUPPLEMENT"),
    (0x13A0, 0x13FF, "CHEROKEE"),
    (0x1400, 0x167F, "UNIFIED_CANADIAN_ABORIGINAL_SYLLABICS"),
    (0x1680, 0x169F, "OGHAM"),
    (0x16A0, 0x16FF, "RUNIC"),
    (0x1700, 0x171F, "TAGALOG"),
    (0x1720, 0x173F, "HANUNOO"),
    (0x1740, 0x175F, "BUHID"),
    (0x1760, 0x177F, "TAGBANWA"),
    (0x1780, 0x17FF, "KHMER"),
    (0x1800, 0x18AF, "MONGOLIAN"),
    (0x18B0, 0x18FF, "UNIFIED_CANADIAN_ABORIGINAL_SYLLABICS_EXTENDED"),
    (0x1900, 0x194F, "LIMBU"),
    (0x1950, 0x197F, "TAI_LE"),
    (0x1980, 0x19DF, "NEW_TAI_LUE"),
    (0x19E0, 0x19FF, "KHMER_SYMBOLS"),
    (0x1A00, 0x1A1F, "BUGINESE"),
    (0x1A20, 0x1AAF, "TAI_THAM"),
    (0x1AB0, 0x1AFF, "COMBINING_DIACRITICAL_MARKS_EXTENDED"),
    (0x1B00, 0x1B7F, "BALINESE"),
    (0x1B80, 0x1BBF, "SUNDANESE"),
    (0x1BC0, 0x1BFF, "BATAK"),
    (0x1C00, 0x1C4F, "LEPCHA"),
    (0x1C50, 0x1C7F, "OL_CHIKI"),
    (0x1C80, 0x1C8F, "CYRILLIC_EXTENDED_C|CYRILLIC EXTENDED-C"),
    (0x1C90, 0x1CBF, "GEORGIAN_EXTENDED"),
    (0x1CC0, 0x1CCF, "SUNDANESE_SUPPLEMENT"),
    (0x1CD0, 0x1CFF, "VEDIC_EXTENSIONS"),
    (0x1D00, 0x1D7F, "PHONETIC_EXTENSIONS"),
    (0x1D80, 0x1DBF, "PHONETIC_EXTENSIONS_SUPPLEMENT"),
    (0x1DC0, 0x1DFF, "COMBINING_DIACRITICAL_MARKS_SUPPLEMENT"),
    (0x1E00, 0x1EFF, "LATIN_EXTENDED_ADDITIONAL"),
    (0x1F00, 0x1FFF, "GREEK_EXTENDED"),
    (0x2000, 0x206F, "GENERAL_PUNCTUATION"),
    (0x2070, 0x209F, "SUPERSCRIPTS_AND_SUBSCRIPTS"),
    (0x20A0, 0x20CF, "CURRENCY_SYMBOLS"),
    (0x20D0, 0x20FF, "COMBINING_MARKS_FOR_SYMBOLS|COMBINING DIACRITICAL MARKS FOR SYMBOLS|COMBINING MARKS FOR SYMBOLS"),
    (0x2100, 0x214F, "LETTERLIKE_SYMBOLS"),
    (0x2150, 0x218F, "NUMBER_FORMS"),
    (0x2190, 0x21FF, "ARROWS"),
    (0x2200, 0x22FF, "MATHEMATICAL_OPERATORS"),
    (0x2300, 0x23FF, "MISCELLANEOUS_TECHNICAL"),
    (0x2400, 0x243F, "CONTROL_PICTURES"),
    (0x2440, 0x245F, "OPTICAL_CHARACTER_RECOGNITION"),
    (0x2460, 0x24FF, "ENCLOSED_ALPHANUMERICS"),
    (0x2500, 0x257F, "BOX_DRAWING"),
    (0x2580, 0x259F, "BLOCK_ELEMENTS"),
    (0x25A0, 0x25FF, "GEOMETRIC_SHAPES"),
    (0x2600, 0x26FF, "MISCELLANEOUS_SYMBOLS"),
    (0x2700, 0x27BF, "DINGBATS"),
    (0x27C0, 0x27EF, "MISCELLANEOUS_MATHEMATICAL_SYMBOLS_A|MISCELLANEOUS MATHEMATICAL SYMBOLS-A"),
    (0x27F0, 0x27FF, "SUPPLEMENTAL_ARROWS_A|SUPPLEMENTAL ARROWS-A"),
    (0x2800, 0x28FF, "BRAILLE_PATTERNS"),
    (0x2900, 0x297F, "SUPPLEMENTAL_ARROWS_B|SUPPLEMENTAL ARROWS-B"),
    (0x2980, 0x29FF, "MISCELLANEOUS_MATHEMATICAL_SYMBOLS_B|MISCELLANEOUS MATHEMATICAL SYMBOLS-B"),
    (0x2A00, 0x2AFF, "SUPPLEMENTAL_MATHEMATICAL_OPERATORS"),
    (0x2B00, 0x2BFF, "MISCELLANEOUS_SYMBOLS_AND_ARROWS"),
    (0x2C00, 0x2C5F, "GLAGOLITIC"),
    (0x2C60, 0x2C7F, "LATIN_EXTENDED_C|LATIN EXTENDED-C"),
    (0x2C80, 0x2CFF, "COPTIC"),
    (0x2D00, 0x2D2F, "GEORGIAN_SUPPLEMENT"),
    (0x2D30, 0x2D7F, "TIFINAGH"),
    (0x2D80, 0x2DDF, "ETHIOPIC_EXTENDED"),
    (0x2DE0, 0x2DFF, "CYRILLIC_EXTENDED_A|CYRILLIC EXTENDED-A"),
    (0x2E00, 0x2E7F, "SUPPLEMENTAL_PUNCTUATION"),
    (0x2E80, 0x2EFF, "CJK_RADICALS_SUPPLEMENT"),
    (0x2F00, 0x2FDF, "KANGXI_RADICALS"),
    (0x2FF0, 0x2FFF, "IDEOGRAPHIC_DESCRIPTION_CHARACTERS"),
    (0x3000, 0x303F, "CJK_SYMBOLS_AND_PUNCTUATION"),
    (0x3040, 0x309F, "HIRAGANA"),
    (0x30A0, 0x30FF, "KATAKANA"),
    (0x3100, 0x312F, "BOPOMOFO"),
    (0x3130, 0x318F, "HANGUL_COMPATIBILITY_JAMO"),
    (0x3190, 0x319F, "KANBUN"),
    (0x31A0, 0x31BF, "BOPOMOFO_EXTENDED"),
    (0x31C0, 0x31EF, "CJK_STROKES"),
    (0x31F0, 0x31FF, "KATAKANA_PHONETIC_EXTENSIONS"),
    (0x3200, 0x32FF, "ENCLOSED_CJK_LETTERS_AND_MONTHS"),
    (0x3300, 0x33FF, "CJK_COMPATIBILITY"),
    (0x3400, 0x4DBF, "CJK_UNIFIED_IDEOGRAPHS_EXTENSION_A"),
    (0x4DC0, 0x4DFF, "YIJING_HEXAGRAM_SYMBOLS"),
    (0x4E00, 0x9FFF, "CJK_UNIFIED_IDEOGRAPHS"),
    (0xA000, 0xA48F, "YI_SYLLABLES"),
    (0xA490, 0xA4CF, "YI_RADICALS"),
    (0xA4D0, 0xA4FF, "LISU"),
    (0xA500, 0xA63F, "VAI"),
    (0xA640, 0xA69F, "CYRILLIC_EXTENDED_B|CYRILLIC EXTENDED-B"),
    (0xA6A0, 0xA6FF, "BAMUM"),
    (0xA700, 0xA71F, "MODIFIER_TONE_LETTERS"),
    (0xA720, 0xA7FF, "LATIN_EXTENDED_D|LATIN EXTENDED-D"),
    (0xA800, 0xA82F, "SYLOTI_NAGRI"),
    (0xA830, 0xA83F, "COMMON_INDIC_NUMBER_FORMS"),
    (0xA840, 0xA87F, "PHAGS_PA|PHAGS-PA"),
    (0xA880, 0xA8DF, "SAURASHTRA"),
    (0xA8E0, 0xA8FF, "DEVANAGARI_EXTENDED"),
    (0xA900, 0xA92F, "KAYAH_LI"),
    (0xA930, 0xA95F, "REJANG"),
    (0xA960, 0xA97F, "HANGUL_JAMO_EXTENDED_A|HANGUL JAMO EXTENDED-A"),
    (0xA980, 0xA9DF, "JAVANESE"),
    (0xA9E0, 0xA9FF, "MYANMAR_EXTENDED_B|MYANMAR EXTENDED-B"),
    (0xAA00, 0xAA5F, "CHAM"),
    (0xAA60, 0xAA7F, "MYANMAR_EXTENDED_A|MYANMAR EXTENDED-A"),
    (0xAA80, 0xAADF, "TAI_VIET"),
    (0xAAE0, 0xAAFF, "MEETEI_MAYEK_EXTENSIONS"),
    (0xAB00, 0xAB2F, "ETHIOPIC_EXTENDED_A|ETHIOPIC EXTENDED-A"),
    (0xAB30, 0xAB6F, "LATIN_EXTENDED_E|LATIN EXTENDED-E"),
    (0xAB70, 0xABBF, "CHEROKEE_SUPPLEMENT"),
    (0xABC0, 0xABFF, "MEETEI_MAYEK"),
    (0xAC00, 0xD7AF, "HANGUL_SYLLABLES"),
    (0xD7B0, 0xD7FF, "HANGUL_JAMO_EXTENDED_B|HANGUL JAMO EXTENDED-B"),
    (0xD800, 0xDB7F, "HIGH_SURROGATES"),
    (0xDB80, 0xDBFF, "HIGH_PRIVATE_USE_SURROGATES"),
    (0xDC00, 0xDFFF, "LOW_SURROGATES"),
    (0xE000, 0xF8FF, "PRIVATE_USE_AREA"),
    (0xF900, 0xFAFF, "CJK_COMPATIBILITY_IDEOGRAPHS"),
    (0xFB00, 0xFB4F, "ALPHABETIC_PRESENTATION_FORMS"),
    (0xFB50, 0xFDFF, "ARABIC_PRESENTATION_FORMS_A|ARABIC PRESENTATION FORMS-A"),
    (0xFE00, 0xFE0F, "VARIATION_SELECTORS"),
    (0xFE10, 0xFE1F, "VERTICAL_FORMS"),
    (0xFE20, 0xFE2F, "COMBINING_HALF_MARKS"),
    (0xFE30, 0xFE4F, "CJK_COMPATIBILITY_FORMS"),
    (0xFE50, 0xFE6F, "SMALL_FORM_VARIANTS"),
    (0xFE70, 0xFEFF, "ARABIC_PRESENTATION_FORMS_B|ARABIC PRESENTATION FORMS-B"),
    (0xFF00, 0xFFEF, "HALFWIDTH_AND_FULLWIDTH_FORMS"),
    (0xFFF0, 0xFFFF, "SPECIALS"),
    (0x10000, 0x1007F, "LINEAR_B_SYLLABARY"),
    (0x10080, 0x100FF, "LINEAR_B_IDEOGRAMS"),
    (0x10100, 0x1013F, "AEGEAN_NUMBERS"),
    (0x10140, 0x1018F, "ANCIENT_GREEK_NUMBERS"),
    (0x10190, 0x101CF, "ANCIENT_SYMBOLS"),
    (0x101D0, 0x101FF, "PHAISTOS_DISC"),
    (0x10280, 0x1029F, "LYCIAN"),
    (0x102A0, 0x102DF, "CARIAN"),
    (0x102E0, 0x102FF, "COPTIC_EPACT_NUMBERS"),
    (0x10300, 0x1032F, "OLD_ITALIC"),
    (0x10330, 0x1034F, "GOTHIC"),
    (0x10350, 0x1037F, "OLD_PERMIC"),
    (0x10380, 0x1039F, "UGARITIC"),
    (0x103A0, 0x103DF, "OLD_PERSIAN"),
    (0x10400, 0x1044F, "DESERET"),
    (0x10450, 0x1047F, "SHAVIAN"),
    (0x10480, 0x104AF, "OSMANYA"),
    (0x104B0, 0x104FF, "OSAGE"),
    (0x10500, 0x1052F, "ELBASAN"),
    (0x10530, 0x1056F, "CAUCASIAN_ALBANIAN"),
    (0x10570, 0x105BF, "VITHKUQI"),
    (0x105C0, 0x105FF, "TODHRI"),
    (0x10600, 0x1077F, "LINEAR_A"),
    (0x10780, 0x107BF, "LATIN_EXTENDED_F|LATIN EXTENDED-F"),
    (0x10800, 0x1083F, "CYPRIOT_SYLLABARY"),
    (0x10840, 0x1085F, "IMPERIAL_ARAMAIC"),
    (0x10860, 0x1087F, "PALMYRENE"),
    (0x10880, 0x108AF, "NABATAEAN"),
    (0x108E0, 0x108FF, "HATRAN"),
    (0x10900, 0x1091F, "PHOENICIAN"),
    (0x10920, 0x1093F, "LYDIAN"),
    (0x10980, 0x1099F, "MEROITIC_HIEROGLYPHS"),
    (0x109A0, 0x109FF, "MEROITIC_CURSIVE"),
    (0x10A00, 0x10A5F, "KHAROSHTHI"),
    (0x10A60, 0x10A7F, "OLD_SOUTH_ARABIAN"),
    (0x10A80, 0x10A9F, "OLD_NORTH_ARABIAN"),
    (0x10AC0, 0x10AFF, "MANICHAEAN"),
    (0x10B00, 0x10B3F, "AVESTAN"),
    (0x10B40, 0x10B5F, "INSCRIPTIONAL_PARTHIAN"),
    (0x10B60, 0x10B7F, "INSCRIPTIONAL_PAHLAVI"),
    (0x10B80, 0x10BAF, "PSALTER_PAHLAVI"),
    (0x10C00, 0x10C4F, "OLD_TURKIC"),
    (0x10C80, 0x10CFF, "OLD_HUNGARIAN"),
    (0x10D00, 0x10D3F, "HANIFI_ROHINGYA"),
    (0x10D40, 0x10D8F, "GARAY"),
    (0x10E60, 0x10E7F, "RUMI_NUMERAL_SYMBOLS"),
    (0x10E80, 0x10EBF, "YEZIDI"),
    (0x10EC0, 0x10EFF, "ARABIC_EXTENDED_C|ARABIC EXTENDED-C"),
    (0x10F00, 0x10F2F, "OLD_SOGDIAN"),
    (0x10F30, 0x10F6F, "SOGDIAN"),
    (0x10F70, 0x10FAF, "OLD_UYGHUR"),
    (0x10FB0, 0x10FDF, "CHORASMIAN"),
    (0x10FE0, 0x10FFF, "ELYMAIC"),
    (0x11000, 0x1107F, "BRAHMI"),
    (0x11080, 0x110CF, "KAITHI"),
    (0x110D0, 0x110FF, "SORA_SOMPENG"),
    (0x11100, 0x1114F, "CHAKMA"),
    (0x11150, 0x1117F, "MAHAJANI"),
    (0x11180, 0x111DF, "SHARADA"),
    (0x111E0, 0x111FF, "SINHALA_ARCHAIC_NUMBERS"),
    (0x11200, 0x1124F, "KHOJKI"),
    (0x11280, 0x112AF, "MULTANI"),
    (0x112B0, 0x112FF, "KHUDAWADI"),
    (0x11300, 0x1137F, "GRANTHA"),
    (0x11380, 0x113FF, "TULU_TIGALARI|TULU-TIGALARI"),
    (0x11400, 0x1147F, "NEWA"),
    (0x11480, 0x114DF, "TIRHUTA"),
    (0x11580, 0x115FF, "SIDDHAM"),
    (0x11600, 0x1165F, "MODI"),
    (0x11660, 0x1167F, "MONGOLIAN_SUPPLEMENT"),
    (0x11680, 0x116CF, "TAKRI"),
    (0x116D0, 0x116FF, "MYANMAR_EXTENDED_C|MYANMAR EXTENDED-C"),
    (0x11700, 0x1174F, "AHOM"),
    (0x11800, 0x1184F, "DOGRA"),
    (0x118A0, 0x118FF, "WARANG_CITI"),
    (0x11900, 0x1195F, "DIVES_AKURU"),
    (0x119A0, 0x119FF, "NANDINAGARI"),
    (0x11A00, 0x11A4F, "ZANABAZAR_SQUARE"),
    (0x11A50, 0x11AAF, "SOYOMBO"),
    (0x11AB0, 0x11ABF, "UNIFIED_CANADIAN_ABORIGINAL_SYLLABICS_EXTENDED_A|UNIFIED CANADIAN ABORIGINAL SYLLABICS EXTENDED-A"),
    (0x11AC0, 0x11AFF, "PAU_CIN_HAU"),
    (0x11B00, 0x11B5F, "DEVANAGARI_EXTENDED_A|DEVANAGARI EXTENDED-A"),
    (0x11BC0, 0x11BFF, "SUNUWAR"),
    (0x11C00, 0x11C6F, "BHAIKSUKI"),
    (0x11C70, 0x11CBF, "MARCHEN"),
    (0x11D00, 0x11D5F, "MASARAM_GONDI"),
    (0x11D60, 0x11DAF, "GUNJALA_GONDI"),
    (0x11EE0, 0x11EFF, "MAKASAR"),
    (0x11F00, 0x11F5F, "KAWI"),
    (0x11FB0, 0x11FBF, "LISU_SUPPLEMENT"),
    (0x11FC0, 0x11FFF, "TAMIL_SUPPLEMENT"),
    (0x12000, 0x123FF, "CUNEIFORM"),
    (0x12400, 0x1247F, "CUNEIFORM_NUMBERS_AND_PUNCTUATION"),
    (0x12480, 0x1254F, "EARLY_DYNASTIC_CUNEIFORM"),
    (0x12F90, 0x12FFF, "CYPRO_MINOAN|CYPRO-MINOAN"),
    (0x13000, 0x1342F, "EGYPTIAN_HIEROGLYPHS"),
    (0x13430, 0x1345F, "EGYPTIAN_HIEROGLYPH_FORMAT_CONTROLS"),
    (0x13460, 0x143FF, "EGYPTIAN_HIEROGLYPHS_EXTENDED_A|EGYPTIAN HIEROGLYPHS EXTENDED-A"),
    (0x14400, 0x1467F, "ANATOLIAN_HIEROGLYPHS"),
    (0x16100, 0x1613F, "GURUNG_KHEMA"),
    (0x16800, 0x16A3F, "BAMUM_SUPPLEMENT"),
    (0x16A40, 0x16A6F, "MRO"),
    (0x16A70, 0x16ACF, "TANGSA"),
    (0x16AD0, 0x16AFF, "BASSA_VAH"),
    (0x16B00, 0x16B8F, "PAHAWH_HMONG"),
    (0x16D40, 0x16D7F, "KIRAT_RAI"),
    (0x16E40, 0x16E9F, "MEDEFAIDRIN"),
    (0x16F00, 0x16F9F, "MIAO"),
    (0x16FE0, 0x16FFF, "IDEOGRAPHIC_SYMBOLS_AND_PUNCTUATION"),
    (0x17000, 0x187FF, "TANGUT"),
    (0x18800, 0x18AFF, "TANGUT_COMPONENTS"),
    (0x18B00, 0x18CFF, "KHITAN_SMALL_SCRIPT"),
    (0x18D00, 0x18D7F, "TANGUT_SUPPLEMENT"),
    (0x1AFF0, 0x1AFFF, "KANA_EXTENDED_B|KANA EXTENDED-B"),
    (0x1B000, 0x1B0FF, "KANA_SUPPLEMENT"),
    (0x1B100, 0x1B12F, "KANA_EXTENDED_A|KANA EXTENDED-A"),
    (0x1B130, 0x1B16F, "SMALL_KANA_EXTENSION"),
    (0x1B170, 0x1B2FF, "NUSHU"),
    (0x1BC00, 0x1BC9F, "DUPLOYAN"),
    (0x1BCA0, 0x1BCAF, "SHORTHAND_FORMAT_CONTROLS"),
    (0x1CC00, 0x1CEBF, "SYMBOLS_FOR_LEGACY_COMPUTING_SUPPLEMENT"),
    (0x1CF00, 0x1CFCF, "ZNAMENNY_MUSICAL_NOTATION"),
    (0x1D000, 0x1D0FF, "BYZANTINE_MUSICAL_SYMBOLS"),
    (0x1D100, 0x1D1FF, "MUSICAL_SYMBOLS"),
    (0x1D200, 0x1D24F, "ANCIENT_GREEK_MUSICAL_NOTATION"),
    (0x1D2C0, 0x1D2DF, "KAKTOVIK_NUMERALS"),
    (0x1D2E0, 0x1D2FF, "MAYAN_NUMERALS"),
    (0x1D300, 0x1D35F, "TAI_XUAN_JING_SYMBOLS"),
    (0x1D360, 0x1D37F, "COUNTING_ROD_NUMERALS"),
    (0x1D400, 0x1D7FF, "MATHEMATICAL_ALPHANUMERIC_SYMBOLS"),
    (0x1D800, 0x1DAAF, "SUTTON_SIGNWRITING"),
    (0x1DF00, 0x1DFFF, "LATIN_EXTENDED_G|LATIN EXTENDED-G"),
    (0x1E000, 0x1E02F, "GLAGOLITIC_SUPPLEMENT"),
    (0x1E030, 0x1E08F, "CYRILLIC_EXTENDED_D|CYRILLIC EXTENDED-D"),
    (0x1E100, 0x1E14F, "NYIAKENG_PUACHUE_HMONG"),
    (0x1E290, 0x1E2BF, "TOTO"),
    (0x1E2C0, 0x1E2FF, "WANCHO"),
    (0x1E4D0, 0x1E4FF, "NAG_MUNDARI"),
    (0x1E5D0, 0x1E5FF, "OL_ONAL"),
    (0x1E7E0, 0x1E7FF, "ETHIOPIC_EXTENDED_B|ETHIOPIC EXTENDED-B"),
    (0x1E800, 0x1E8DF, "MENDE_KIKAKUI"),
    (0x1E900, 0x1E95F, "ADLAM"),
    (0x1EC70, 0x1ECBF, "INDIC_SIYAQ_NUMBERS"),
    (0x1ED00, 0x1ED4F, "OTTOMAN_SIYAQ_NUMBERS"),
    (0x1EE00, 0x1EEFF, "ARABIC_MATHEMATICAL_ALPHABETIC_SYMBOLS"),
    (0x1F000, 0x1F02F, "MAHJONG_TILES"),
    (0x1F030, 0x1F09F, "DOMINO_TILES"),
    (0x1F0A0, 0x1F0FF, "PLAYING_CARDS"),
    (0x1F100, 0x1F1FF, "ENCLOSED_ALPHANUMERIC_SUPPLEMENT"),
    (0x1F200, 0x1F2FF, "ENCLOSED_IDEOGRAPHIC_SUPPLEMENT"),
    (0x1F300, 0x1F5FF, "MISCELLANEOUS_SYMBOLS_AND_PICTOGRAPHS"),
    (0x1F600, 0x1F64F, "EMOTICONS"),
    (0x1F650, 0x1F67F, "ORNAMENTAL_DINGBATS"),
    (0x1F680, 0x1F6FF, "TRANSPORT_AND_MAP_SYMBOLS"),
    (0x1F700, 0x1F77F, "ALCHEMICAL_SYMBOLS"),
    (0x1F780, 0x1F7FF, "GEOMETRIC_SHAPES_EXTENDED"),
    (0x1F800, 0x1F8FF, "SUPPLEMENTAL_ARROWS_C|SUPPLEMENTAL ARROWS-C"),
    (0x1F900, 0x1F9FF, "SUPPLEMENTAL_SYMBOLS_AND_PICTOGRAPHS"),
    (0x1FA00, 0x1FA6F, "CHESS_SYMBOLS"),
    (0x1FA70, 0x1FAFF, "SYMBOLS_AND_PICTOGRAPHS_EXTENDED_A|SYMBOLS AND PICTOGRAPHS EXTENDED-A"),
    (0x1FB00, 0x1FBFF, "SYMBOLS_FOR_LEGACY_COMPUTING"),
    (0x20000, 0x2A6DF, "CJK_UNIFIED_IDEOGRAPHS_EXTENSION_B"),
    (0x2A700, 0x2B73F, "CJK_UNIFIED_IDEOGRAPHS_EXTENSION_C"),
    (0x2B740, 0x2B81F, "CJK_UNIFIED_IDEOGRAPHS_EXTENSION_D"),
    (0x2B820, 0x2CEAF, "CJK_UNIFIED_IDEOGRAPHS_EXTENSION_E"),
    (0x2CEB0, 0x2EBEF, "CJK_UNIFIED_IDEOGRAPHS_EXTENSION_F"),
    (0x2EBF0, 0x2EE5F, "CJK_UNIFIED_IDEOGRAPHS_EXTENSION_I"),
    (0x2F800, 0x2FA1F, "CJK_COMPATIBILITY_IDEOGRAPHS_SUPPLEMENT"),
    (0x30000, 0x3134F, "CJK_UNIFIED_IDEOGRAPHS_EXTENSION_G"),
    (0x31350, 0x323AF, "CJK_UNIFIED_IDEOGRAPHS_EXTENSION_H"),
    (0xE0000, 0xE007F, "TAGS"),
    (0xE0100, 0xE01EF, "VARIATION_SELECTORS_SUPPLEMENT"),
    (0xF0000, 0xFFFFF, "SUPPLEMENTARY_PRIVATE_USE_AREA_A|SUPPLEMENTARY PRIVATE USE AREA-A"),
    (0x100000, 0x10FFFF, "SUPPLEMENTARY_PRIVATE_USE_AREA_B|SUPPLEMENTARY PRIVATE USE AREA-B"),
    (0x1, 0x0, "SURROGATES_AREA|"),
];

// ---- emission -----------------------------------------------------------------------------------------

struct Emitter<'a> {
    out: String,
    bits: &'a [[bool; 256]],
    groups: Vec<usize>,
    dollars: Vec<usize>,
    rust_groups: usize,
    /// Inside an iteration Java matches in isolation (a quantified atom, or the body of a
    /// quantified deterministic group): a `\R` there cannot give back the `\n` of a `\r\n`.
    atomic: bool,
    /// The search the pattern is for (what `\G` becomes).
    search: Search,
    /// The pattern is for the match attempt at the end of the input ([`Program::at_end`]).
    at_end: bool,
}

/// A character as a literal (`\x{…}` unless an ASCII letter or digit).
fn push_literal(out: &mut String, ch: u32) {
    match char::from_u32(ch) {
        Some(c) if c.is_ascii_alphanumeric() => out.push(c),
        _ => out.push_str(&format!("\\x{{{ch:X}}}")),
    }
}

/// Never matches (a surrogate code point, an empty set).
const NOTHING: &str = r"[^\x{0}-\x{10FFFF}]";

impl Emitter<'_> {
    fn emit(&mut self, n: &Node) {
        match n {
            Node::Seq(items) => {
                if items.is_empty() {
                    self.out.push_str("(?:)");
                }
                for i in items {
                    self.emit(i);
                }
            }
            Node::Alt(alts) => {
                self.out.push_str("(?:");
                for a in alts {
                    self.emit(a);
                    self.out.push('|');
                }
                // A last alternative that never matches. The crate factors what all alternatives
                // start with out of an alternation (`a+ab|a+bab` becomes `a+(?:ab|bab)`), and then
                // the first alternative no longer has the first go at every length of `a+`, as it
                // has in Java (`aabab`: Java finds `aab`).
                self.out.push_str(NOTHING);
                self.out.push(')');
            }
            Node::Char(ch, fold) => self.emit_char(*ch, *fold),
            Node::Class(p) => self.emit_class(p),
            Node::Group(Some(k), body) => {
                self.rust_groups += 1;
                if let Some(slot) = self.groups.get_mut(k - 1) {
                    *slot = self.rust_groups;
                }
                self.out.push('(');
                self.emit(body);
                self.out.push(')');
            }
            Node::Group(None, body) => {
                self.out.push_str("(?:");
                self.emit(body);
                self.out.push(')');
            }
            Node::Repeat { max: Some(0), .. } => {
                // Java never runs the body of `x{0}`: none of its groups can participate
                self.out.push_str("(?:)");
            }
            Node::Repeat { node, min, max, lazy } => {
                let ques = *min == 0 && *max == Some(1); // Java `Ques`; else `Curly`/`GroupCurly`/`Loop`
                let saved = self.atomic;
                self.atomic = match &**node {
                    Node::Group(_, body) => !ques && deterministic(body),
                    _ => true,
                };
                self.out.push_str("(?:");
                match &**node {
                    // Java `GroupCurly.match0`/`match1` restore the group after an iteration that
                    // matched nothing, so a group that can only match nothing never participates
                    Node::Group(Some(_), body) if !ques && *min == 0 && deterministic(body) && zero_width(body) => {
                        self.emit(body)
                    }
                    n => self.emit(n),
                }
                self.atomic = saved;
                self.out.push(')');
                match max {
                    Some(m) if m == min => self.out.push_str(&format!("{{{min}}}")),
                    Some(m) => self.out.push_str(&format!("{{{min},{m}}}")),
                    None => self.out.push_str(&format!("{{{min},}}")),
                }
                if *lazy {
                    self.out.push('?');
                }
            }
            Node::Raw(r) => self.out.push_str(r),
            Node::Caret { unix } => self.out.push_str(match (self.at_end, unix) {
                (true, _) => NOTHING,
                (false, true) => "(?m:^)",
                (false, false) => "(?mR:^)",
            }),
            Node::LastMatch(consumed) => self.out.push_str(match (self.search, consumed) {
                (Search::First, _) => r"\A",
                (Search::AtLast, Consumed::Nothing) => "(?:)",
                _ => NOTHING,
            }),
            Node::LineEnding => self.out.push_str(if self.atomic {
                // `\r` alone only where no `\n` follows (CRLF-mode `^` never matches inside `\r\n`)
                r"(?:\r\n|\r(?mR:^)|[\n\x0B\f\x{85}\x{2028}\x{2029}])"
            } else {
                r"(?:\r\n|[\n\x0B\f\r\x{85}\x{2028}\x{2029}])"
            }),
            Node::Dollar { unix } => {
                // at the end, or before the final line terminator (matched by an internal group
                // whose span is trimmed from the reported match)
                self.rust_groups += 1;
                self.dollars.push(self.rust_groups);
                self.out.push_str(if *unix {
                    r"(?:\z|(\n)\z)"
                } else {
                    r"(?:\z|((?mR:$)(?:\r\n|\n|\r)|[\x{85}\x{2028}\x{2029}])\z)"
                });
            }
        }
    }

    fn emit_char(&mut self, ch: u32, fold: Fold) {
        if (0xd800..=0xdfff).contains(&ch) {
            self.out.push_str(NOTHING); // a lone surrogate never occurs in a Rust string
            return;
        }
        match fold {
            Fold::Ascii if ascii_lower(ch) != ascii_upper(ch) => {
                self.out.push('[');
                push_literal(&mut self.out, ascii_lower(ch));
                push_literal(&mut self.out, ascii_upper(ch));
                self.out.push(']');
            }
            Fold::UnicodeSingle => self.emit_ranges(&fold_single(ch)),
            Fold::UnicodeSlice => self.emit_ranges(&fold_slice(ch)),
            _ => push_literal(&mut self.out, ch),
        }
    }

    /// A predicate as one bracket class.
    fn emit_class(&mut self, p: &Pred) {
        match p {
            Pred::Set(ranges) => self.emit_ranges(ranges),
            Pred::Bits(i) => {
                let mut ranges = Vec::new();
                if let Some(b) = self.bits.get(*i) {
                    for (ch, on) in b.iter().enumerate() {
                        if *on {
                            ranges.push((ch as u32, ch as u32));
                        }
                    }
                }
                self.emit_ranges(&ranges);
            }
            Pred::Prop(items) => {
                self.out.push('[');
                self.out.push_str(items);
                self.out.push(']');
            }
            Pred::Script(name) => {
                self.out.push_str(r"[\p{sc=");
                self.out.push_str(name);
                self.out.push_str("}]");
            }
            Pred::Union(items) => {
                if items.is_empty() {
                    self.out.push_str(NOTHING);
                    return;
                }
                self.out.push('[');
                for i in items {
                    self.emit_class(i);
                }
                self.out.push(']');
            }
            Pred::And(items) => self.emit_and(items),
            Pred::Not(a) => {
                self.out.push_str("[^");
                self.emit_class(a);
                self.out.push(']');
            }
        }
    }

    /// An intersection as a balanced tree of `[x&&y]` (depth log2 of the operand count; the
    /// crate nests a flat `[a&&b&&c…]` one level per operand).
    fn emit_and(&mut self, items: &[Pred]) {
        match items {
            [] => self.out.push_str(r"[\x{0}-\x{10FFFF}]"),
            [one] => self.emit_class(one),
            _ => {
                let (left, right) = items.split_at(items.len() / 2);
                self.out.push('[');
                self.emit_and(left);
                self.out.push_str("&&");
                self.emit_and(right);
                self.out.push(']');
            }
        }
    }

    /// Ranges as a bracket class, without the surrogate block.
    fn emit_ranges(&mut self, ranges: &[(u32, u32)]) {
        let mut clipped: Vec<(u32, u32)> = Vec::with_capacity(ranges.len());
        for &(a, b) in ranges {
            let b = b.min(0x10ffff);
            if a > b {
                continue;
            }
            if a < 0xd800 {
                clipped.push((a, b.min(0xd7ff)));
            }
            if b > 0xdfff {
                clipped.push((a.max(0xe000), b));
            }
        }
        if clipped.is_empty() {
            self.out.push_str(NOTHING);
            return;
        }
        self.out.push('[');
        for (a, b) in clipped {
            push_literal(&mut self.out, a);
            if b != a {
                self.out.push('-');
                push_literal(&mut self.out, b);
            }
        }
        self.out.push(']');
    }
}

/// The literal a builtin would see for a position (shared with the tests).
#[cfg(test)]
pub(crate) fn translate_for_test(pattern: &str) -> Result<String, String> {
    match translate(pattern) {
        Ok(t) => Ok(t.first.main),
        Err(Failure::Invalid) => Err("invalid".to_string()),
        Err(Failure::Unsupported(w)) => Err(format!("unsupported: {w}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first match as `[match, group 1, …]` (`None`: a group that took no part).
    fn find(p: &str, s: &str) -> Option<Vec<Option<String>>> {
        let c = compile(p).unwrap_or_else(|e| panic!("{p}: {e:?}"));
        let found = c.find(&Text::from(s));
        let found = found.as_object()?;
        let mut out = vec![found.get("match")?];
        out.extend(found.get("groups")?.as_array().ok()??);
        Some(out.iter().map(|v| v.as_str().map(str::to_string)).collect())
    }

    #[test]
    fn dollar_before_a_final_terminator() {
        assert_eq!(find("abc$", "abc\n"), Some(vec![Some("abc".into())]));
        assert_eq!(find("(c)$", "abc\r\n"), Some(vec![Some("c".into()), Some("c".into())]));
        assert_eq!(find("c$", "abc\n\n"), None);
        assert_eq!(find("$", "a\n"), Some(vec![Some("".into())]));
        assert_eq!(find("a\\r$", "a\r\n"), None); // no match between \r and \n
        assert_eq!(find("a[\\s\\S]*$", "ab\n"), Some(vec![Some("ab\n".into())]));
        assert_eq!(find("a[\\s\\S]*?$", "ab\n"), Some(vec![Some("ab".into())]));
    }

    #[test]
    fn the_leftmost_match_and_the_first_alternative() {
        // regex 1.12.3 alone: the `a` at 3, `2ab`, `aabab` and `xaabab` (see `build` and `emit`)
        assert_eq!(find("a|.aa", "yxaa"), Some(vec![Some("xaa".into())]));
        assert_eq!(find(r"(?:\d|\d\dab)ab", "x12abab"), Some(vec![Some("12abab".into())]));
        assert_eq!(find("a+ab|a+bab", "aabab"), Some(vec![Some("aab".into())]));
        assert_eq!(find("x(?:a+ab|a+bab)", "xaabab"), Some(vec![Some("xaab".into())]));
    }

    #[test]
    fn java_classes_are_ascii() {
        assert!(compile("^\\d+$").unwrap().first.is_match("123"));
        assert!(!compile("^\\d+$").unwrap().first.is_match("١٢"));
        assert!(!compile("\\w").unwrap().first.is_match("é"));
        assert!(compile("(?U)\\w").unwrap().first.is_match("é"));
        assert!(!compile("a.b").unwrap().first.is_match("a\rb"));
        assert!(compile("(?s)a.b").unwrap().first.is_match("a\rb"));
        assert!(compile("(?i)K").unwrap().first.is_match("k"));
        assert!(!compile("(?i)K").unwrap().first.is_match("\u{212A}"));
        assert!(!compile("(?i)é").unwrap().first.is_match("É"));
        assert!(compile("(?iu)é").unwrap().first.is_match("É"));
    }

    #[test]
    fn the_cache_keeps_few_large_programs() {
        // `(?U)\w{100}` compiles to megabytes (Unicode \w); a script cycling through generated
        // patterns must not pin one per pattern (256 of them once took over 2 GB)
        let cache = Cache::default();
        let mut first = None;
        for i in 0..(LARGE_CAPACITY + 3) {
            let c = cache.lookup(&format!("(?U)\\w{{100}}x{i}")).unwrap_or_else(|e| panic!("{e:?}"));
            first.get_or_insert(c);
        }
        assert!(cache.large.lock().unwrap().len() <= LARGE_CAPACITY);
        for i in 0..100 {
            assert!(cache.lookup(&format!("a{i}b")).is_ok());
        }
        assert!(cache.small.lock().unwrap().len() <= SMALL_CAPACITY);
        // a loop over one large pattern compiles it once
        let a = cache.lookup("(?U)\\w{100}y").unwrap_or_else(|e| panic!("{e:?}"));
        let b = cache.lookup("(?U)\\w{100}y").unwrap_or_else(|e| panic!("{e:?}"));
        assert!(Arc::ptr_eq(&a, &b));
        // failures are kept, and say the same thing every time
        assert_eq!(cache.lookup("(").err(), Some(Failure::Invalid));
        assert_eq!(cache.lookup("(").err(), Some(Failure::Invalid));
        assert_eq!(cache.lookup("(?:a{1000}){1000}").err(), Some(Failure::Unsupported(TOO_LARGE)));
    }

    #[test]
    fn a_pattern_for_each_search() {
        let translated = |p: &str| translate(p).unwrap_or_else(|e| panic!("{p}: {e:?}"));
        // `\G` is the start of the input in the first search; in a later one it holds where a
        // match attempt starts — the one at the end of the previous match — or nowhere
        let t = translated(r"\Ga|b\G");
        assert_eq!(t.first.main, format!(r"(?:\Aa|b\A|{NOTHING})"));
        let resumed = t.resumed.and_then(Result::ok).expect("resumable");
        assert_eq!(resumed.at_last.main, format!("(?:(?:)a|b{NOTHING}|{NOTHING})"));
        assert_eq!(resumed.past_last.main, format!("(?:{NOTHING}a|b{NOTHING}|{NOTHING})"));
        assert!(translated("a").resumed.is_none());
        // a `\G` that text of the same match may or may not come before has no such pattern
        for p in [r"a*\Gb", r"(?:\Ga)*", r"(?:a|)\G", r"(?:\Ga)+", r"(?:\G.){2}", r"(a|\b)\G"] {
            assert!(matches!(translated(p).resumed, Some(Err(_))), "{p}");
        }
        for p in [r"\G", r"\b\Ga", r"(?:\G\b)*a", r"(?:\Ga)?b", r"a+\G", r"(?:\G|a)b", r"(\G(?:)){3}a", r"(?:x\G){0}\Ga"] {
            assert!(matches!(translated(p).resumed, Some(Ok(_))), "{p}");
        }
        // a multi-line `^` is nothing in the match attempt at the end of the input
        let t = translated("(?m)^a|(?d)^");
        assert_eq!(t.first.main, format!("(?:(?mR:^)a|(?m:^)|{NOTHING})"));
        assert_eq!(t.first.at_end, Some(format!("(?:{NOTHING}a|{NOTHING}|{NOTHING})")));
        assert!(translated("^a").first.at_end.is_none());
        let resumed = translated(r"(?m)\G^").resumed.and_then(Result::ok).expect("resumable");
        assert_eq!(resumed.at_last.at_end.as_deref(), Some(format!("(?:){NOTHING}").as_str()));
    }

    #[test]
    fn translation_shapes() {
        assert_eq!(translate_for_test("a|b").unwrap(), r"(?:a|b|[^\x{0}-\x{10FFFF}])");
        assert_eq!(translate_for_test("ab*").unwrap(), "a(?:b){0,}");
        assert_eq!(translate_for_test("\\Q.*\\E").unwrap(), "\\x{2E}\\x{2A}");
        assert!(translate_for_test("(?<=a)b").unwrap_err().starts_with("unsupported"));
        assert!(translate_for_test("(?<=a*)b").unwrap_err().starts_with("unsupported")); // Java accepts it
        assert_eq!(translate_for_test("(?<=(a|b)*)c").unwrap_err(), "invalid"); // a Loop: no maximum
        assert_eq!(translate_for_test("a**").unwrap_err(), "invalid");
        assert!(translate_for_test("{2}").is_ok());
        assert_eq!(translate_for_test("{").unwrap_err(), "invalid");
    }
}
