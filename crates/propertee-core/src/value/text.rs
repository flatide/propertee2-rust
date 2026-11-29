//! String values (Java `String`): [`Text`], what a [`Value::Str`](super::Value::Str) holds.
//!
//! Lengths and positions count UTF-16 code units, as Java's `length()` and `charAt` do (spec
//! v0.29.0: "Positions and lengths count UTF-16 code units in both runtimes"): a character outside
//! the Basic Multilingual Plane (an emoji) is a surrogate pair and counts two, and a position may
//! fall between its two halves.
//!
//! Java's `length()` and `charAt` are O(1) on its UTF-16 arrays, so a script that walks a string
//! by position (`loop i in [1..LEN(s)] …` with `s.$i` or `SUBSTRING(s, i, 1)`) is linear there.
//! In UTF-8, finding the `i`-th unit means skipping the characters before it. So a [`Text`]
//! carries its length in units, counted once when the value is made (or added up, for a
//! concatenation), and whether a character in it takes two, and finds a position as follows:
//! - ASCII text (a unit is a byte): directly, so `LEN`, indexing and `SUBSTRING` cost O(1) and
//!   O(result), as in Java;
//! - other text shorter than 512 bytes: by skipping characters from the start — with
//!   [`str::chars`], which skips without decoding, when every character is in the BMP (one unit
//!   each), else eight bytes at a time;
//! - longer other text: the same from the nearest entry of a sparse unit-to-byte index (one entry
//!   per 128 units), built the first time a position is looked up and shared by every copy of the
//!   value.
//!
//! A Java string may hold an unpaired surrogate — half of a pair, as `SUBSTRING("😀", 1, 1)`,
//! `CHARS` and indexing give it, and `+` or `JOIN` put back together — which a Rust string cannot.
//! Such a string, and only such a string, keeps its UTF-16 units, beside the text Java's UTF-8
//! encoder writes for them (each unpaired surrogate as `?`). [`Text::as_str`] is that text, so
//! everything that writes a string out (`PRINT`, `SHELL`, HTTP, what a host reads) writes what
//! Java writes; the operations that take strings apart, join or compare them use the units, and
//! when the halves meet again the result is ordinary text.

use super::Str;
use crate::error::TeeError;
use std::borrow::Cow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::{Arc, OnceLock};

/// Non-ASCII text of at least this many bytes gets a unit index.
const LONG: usize = 512;

/// Units from one entry of a unit index to the next.
const STRIDE: usize = 128;

/// A string value: shared immutable text and its length in UTF-16 units (see the module docs).
/// Cloning shares the text. As small as the `Arc<str>` it replaces inside a [`Value`]: the count
/// sits beside the text, and `Value`'s tag in this type's spare tag values.
///
/// [`Value`]: super::Value
#[derive(Clone)]
pub struct Text(Repr);

#[derive(Clone)]
enum Repr {
    /// ASCII text, or other text shorter than [`LONG`] bytes (fewer than 2^32 units); `pairs`
    /// tells whether a character in it is outside the BMP (two units).
    Flat { text: Str, units: u32, pairs: bool },
    /// Longer non-ASCII text (or more units than a `u32` counts).
    Long(Arc<Long>),
    /// Text holding an unpaired surrogate, two units or more.
    Lone(Arc<Lone>),
    /// One unpaired surrogate (half of a pair: what indexing and `CHARS` give for one), inline:
    /// the surrogate as an entry of [`Lone::unpaired`] holds it, its `?` at byte 0, so that its
    /// pieces can borrow it.
    Half((usize, u16)),
}

struct Long {
    text: Str,
    units: usize,
    /// A character in it is outside the BMP.
    pairs: bool,
    /// For unit `k * STRIDE`, for every `k` it exists for: the byte offset of the character that
    /// holds it, shifted left once, plus 1 when it is that character's second unit (built on first
    /// use).
    marks: OnceLock<Box<[usize]>>,
}

/// A string holding an unpaired surrogate (two units or more: one alone is a [`Repr::Half`]).
struct Lone {
    /// Java's UTF-16 units.
    units: Box<[u16]>,
    /// What Java's UTF-8 encoder writes for them: each unpaired surrogate as `?`.
    text: Str,
    /// Each unpaired surrogate: the byte offset of its `?` in `text`, and the surrogate.
    unpaired: Box<[(usize, u16)]>,
    /// A character in it is outside the BMP (a pair of surrogates).
    pairs: bool,
}

impl Text {
    /// `text`, its units counted.
    pub fn new(text: Str) -> Text {
        let (units, pairs) = count_units(&text);
        Text::counted(text, units, pairs)
    }

    /// `text`, known to have `units` UTF-16 units, two for some character when `pairs` (debug
    /// builds check both).
    pub(crate) fn counted(text: Str, units: usize, pairs: bool) -> Text {
        debug_assert_eq!((units, pairs), count_units(&text), "the units of {text:?}");
        match u32::try_from(units) {
            Ok(n) if units == text.len() || text.len() < LONG => Text(Repr::Flat { text, units: n, pairs }),
            _ => Text(Repr::Long(Arc::new(Long { text, units, pairs, marks: OnceLock::new() }))),
        }
    }

    /// The string these UTF-16 units make (Java `new String(char[])`): ordinary text when every
    /// surrogate in them is paired.
    pub fn from_utf16(units: &[u16]) -> Text {
        if let &[unit] = units {
            if char::from_u32(u32::from(unit)).is_none() {
                return Text(Repr::Half((0, unit)));
            }
        }
        // the text's length and the number of unpaired surrogates first: every part is then made
        // at its size
        let (mut bytes, mut count) = (0, 0);
        for c in char::decode_utf16(units.iter().copied()) {
            match c {
                Ok(c) => bytes += c.len_utf8(),
                Err(_) => (bytes, count) = (bytes + 1, count + 1),
            }
        }
        let mut text = String::with_capacity(bytes);
        let mut unpaired = Vec::with_capacity(count);
        let mut pairs = false;
        for c in char::decode_utf16(units.iter().copied()) {
            match c {
                Ok(c) => {
                    pairs |= c.len_utf16() == 2;
                    text.push(c);
                }
                Err(e) => {
                    unpaired.push((text.len(), e.unpaired_surrogate()));
                    text.push('?');
                }
            }
        }
        if unpaired.is_empty() {
            return Text::counted(Str::from(text), units.len(), pairs);
        }
        let lone = Lone { units: units.into(), text: Str::from(text), unpaired: unpaired.into(), pairs };
        Text(Repr::Lone(Arc::new(lone)))
    }

    /// The text, as Java's UTF-8 encoder writes it: an unpaired surrogate is `?`.
    #[inline]
    pub fn as_str(&self) -> &str {
        self.shared()
    }

    /// The shared text (an object key made from this string shares it).
    #[inline]
    pub fn shared(&self) -> &Str {
        match &self.0 {
            Repr::Flat { text, .. } => text,
            _ => self.shared_of_other(),
        }
    }

    /// [`Text::shared`] of text that is not flat.
    fn shared_of_other(&self) -> &Str {
        match &self.0 {
            Repr::Flat { text, .. } => text,
            Repr::Long(l) => &l.text,
            Repr::Lone(l) => &l.text,
            Repr::Half(_) => question_mark(),
        }
    }

    /// Java `length()`: the number of UTF-16 units. O(1).
    pub fn len_utf16(&self) -> usize {
        match &self.0 {
            Repr::Flat { units, .. } => *units as usize,
            Repr::Long(l) => l.units,
            Repr::Lone(l) => l.units.len(),
            Repr::Half(_) => 1,
        }
    }

    /// Only ASCII characters (one byte each)? O(1).
    pub fn is_ascii(&self) -> bool {
        match &self.0 {
            Repr::Flat { text, units, .. } => *units as usize == text.len(),
            Repr::Long(l) => l.units == l.text.len(),
            Repr::Lone(_) | Repr::Half(_) => false,
        }
    }

    /// [`Text::as_str`], and [`Text::has_unpaired_surrogate`].
    #[inline]
    pub(crate) fn as_str_and_halves(&self) -> (&str, bool) {
        match &self.0 {
            Repr::Flat { text, .. } => (text, false),
            Repr::Long(l) => (&l.text, false),
            Repr::Lone(l) => (&l.text, true),
            Repr::Half(_) => (question_mark(), true),
        }
    }

    /// Does it hold an unpaired surrogate (which [`Text::as_str`] shows as `?`)? O(1).
    pub fn has_unpaired_surrogate(&self) -> bool {
        matches!(self.0, Repr::Lone(_) | Repr::Half(_))
    }

    /// `self` followed by `other` (`+` of two strings, Java's `StringConcatHelper`): their units
    /// added up, measured before anything is made — [`too_long`] past [`MAX_UNITS`] — and halves
    /// of a pair that meet making the character again.
    pub(crate) fn concat(&self, other: &Text) -> Result<Text, TeeError> {
        let units = self.len_utf16() + other.len_utf16();
        fits(units)?;
        if self.has_unpaired_surrogate() || other.has_unpaired_surrogate() {
            let mut b = TextBuf::with_capacity(self.len() + other.len());
            b.push_text(self);
            b.push_text(other);
            return b.finish();
        }
        let mut text = String::with_capacity(self.len() + other.len());
        text.push_str(self);
        text.push_str(other);
        Ok(Text::counted(Str::from(text), units, self.has_pairs() || other.has_pairs()))
    }

    /// Is a character in it outside the BMP (a surrogate pair in UTF-16)? O(1).
    pub(crate) fn has_pairs(&self) -> bool {
        match &self.0 {
            Repr::Flat { pairs, .. } => *pairs,
            Repr::Long(l) => l.pairs,
            Repr::Lone(l) => l.pairs,
            Repr::Half(_) => false,
        }
    }

    /// The same shared text (a copy of this value), or the same half of a pair?
    pub fn ptr_eq(&self, other: &Text) -> bool {
        match (&self.0, &other.0) {
            (Repr::Half(a), Repr::Half(b)) => a == b,
            (Repr::Half(_), _) | (_, Repr::Half(_)) => false,
            _ => Arc::ptr_eq(self.shared(), other.shared()),
        }
    }

    /// The UTF-16 units (Java's `char`s).
    pub fn utf16(&self) -> Utf16<'_> {
        Utf16(match &self.0 {
            Repr::Lone(l) => Units::Kept(l.units.iter()),
            Repr::Half(half) => Units::Kept(std::slice::from_ref(&half.1).iter()),
            _ => Units::Str(self.as_str().encode_utf16()),
        })
    }

    /// The UTF-16 units as a slice: those of text holding an unpaired surrogate, any other's
    /// encoded.
    pub(crate) fn units(&self) -> Cow<'_, [u16]> {
        match &self.0 {
            Repr::Lone(l) => Cow::Borrowed(&l.units),
            Repr::Half(half) => Cow::Borrowed(std::slice::from_ref(&half.1)),
            _ => Cow::Owned(self.as_str().encode_utf16().collect()),
        }
    }

    /// Java `charAt(i)` (0-based) as a one-unit string — half of a pair when the unit is one;
    /// `None` past the end.
    pub fn unit_at(&self, i: usize) -> Option<Text> {
        match &self.0 {
            // ASCII: the byte
            Repr::Flat { text, units, .. } if *units as usize == text.len() => {
                return text.get(i..=i).map(|b| Text::counted(Str::from(b), 1, false));
            }
            Repr::Lone(l) => return l.units.get(i).map(|&u| Text::from_utf16(&[u])),
            Repr::Half(_) => return (i == 0).then(|| self.clone()),
            _ => {}
        }
        if i >= self.len_utf16() {
            return None;
        }
        let (at, second) = self.position(i);
        let c = self[at..].chars().next()?;
        if c.len_utf16() == 1 {
            return Some(Text::counted(Str::from(&self[at..at + c.len_utf8()]), 1, false));
        }
        let mut pair = [0; 2];
        c.encode_utf16(&mut pair);
        Some(Text::from_utf16(&pair[usize::from(second)..=usize::from(second)]))
    }

    /// Java `substring(from, to)` in UTF-16 units, `from <= to <= len_utf16()` (the caller clamps;
    /// out-of-range bounds are clamped here too). The whole text is this value itself, as in Java;
    /// a bound between the two halves of a pair leaves its half in the result.
    pub fn substring(&self, from: usize, to: usize) -> Text {
        let to = to.min(self.len_utf16());
        let from = from.min(to);
        if from == 0 && to == self.len_utf16() {
            return self.clone();
        }
        if from == to {
            return Text::default();
        }
        match &self.0 {
            Repr::Lone(l) => return Text::from_utf16(&l.units[from..to]),
            Repr::Half(_) => return self.clone(),
            _ => {}
        }
        if self.is_ascii() {
            return Text::counted(Str::from(&self[from..to]), to - from, false);
        }
        let (start, second) = self.position(from);
        if !self.has_pairs() {
            let end = start + skip_chars(&self[start..], to - from);
            return Text::counted(Str::from(&self[start..end]), to - from, false);
        }
        let (end, cut) = skip_units(&self[start..], to - from + usize::from(second));
        let end = start + end;
        if !second && !cut {
            return Text::new(Str::from(&self[start..end]));
        }
        // a bound between the halves of a pair: the units, with that half
        let units: Vec<u16> = self[start..].encode_utf16().skip(usize::from(second)).take(to - from).collect();
        Text::from_utf16(&units)
    }

    /// The exact text of the bytes `start..end` of [`Text::as_str`] (character boundaries there):
    /// for text holding an unpaired surrogate, the units the `?`s in that range stand for.
    pub(crate) fn slice(&self, start: usize, end: usize) -> Text {
        match &self.0 {
            Repr::Lone(l) => {
                let from = count_units(&l.text[..start]).0;
                Text::from_utf16(&l.units[from..from + count_units(&l.text[start..end]).0])
            }
            Repr::Half(_) if start < end => self.clone(),
            _ => Text::new(Str::from(&self[start..end])),
        }
    }

    /// The UTF-16 index of byte `byte` of [`Text::as_str`] (a character boundary there): the
    /// encoded text has the units of the string, an unpaired surrogate's `?` its one.
    pub(crate) fn utf16_index(&self, byte: usize) -> usize {
        if self.is_ascii() {
            return byte;
        }
        count_units(&self[..byte]).0
    }

    /// The pieces of a string holding unpaired surrogates (one piece, its text, for any other):
    /// runs of ordinary text and the surrogates between them, in order.
    pub(crate) fn pieces(&self) -> Pieces<'_> {
        match &self.0 {
            Repr::Lone(l) => Pieces { text: &l.text, unpaired: &l.unpaired, at: 0 },
            Repr::Half(half) => Pieces { text: question_mark(), unpaired: std::slice::from_ref(half), at: 0 },
            _ => Pieces { text: self.as_str(), unpaired: &[], at: 0 },
        }
    }

    /// The byte offset of the character holding unit `i`, and whether `i` is its second unit (the
    /// length at or past the end). Not for text holding an unpaired surrogate, which has its units.
    fn position(&self, i: usize) -> (usize, bool) {
        if i >= self.len_utf16() {
            return (self.len(), false);
        }
        if self.is_ascii() {
            return (i, false);
        }
        match &self.0 {
            Repr::Flat { text, pairs: false, .. } => (skip_chars(text, i), false),
            Repr::Flat { text, .. } => skip_units(text, i),
            Repr::Long(l) => {
                let mark = l.marks()[i / STRIDE];
                let (base, second) = (mark >> 1, mark & 1 == 1);
                // from the start of the character at `base`, which began one unit earlier when the
                // mark is its second unit
                let skip = i % STRIDE + usize::from(second);
                if l.pairs {
                    let (at, second) = skip_units(&l.text[base..], skip);
                    (base + at, second)
                } else {
                    (base + skip_chars(&l.text[base..], skip), false)
                }
            }
            Repr::Lone(_) | Repr::Half(_) => (i, false), // never: positions of such text are its units
        }
    }
}

impl Long {
    fn marks(&self) -> &[usize] {
        self.marks.get_or_init(|| {
            let s: &str = &self.text;
            let count = self.units.div_ceil(STRIDE);
            let mut marks = Vec::with_capacity(count);
            let (mut base, mut second) = (0, false);
            for k in 0..count {
                if k > 0 {
                    if self.pairs {
                        let (at, half) = skip_units(&s[base..], STRIDE + usize::from(second));
                        base += at;
                        second = half;
                    } else {
                        base += skip_chars(&s[base..], STRIDE);
                    }
                }
                marks.push(base << 1 | usize::from(second));
            }
            marks.into_boxed_slice()
        })
    }
}

/// The text of every half of a pair, shared.
fn question_mark() -> &'static Str {
    static TEXT: OnceLock<Str> = OnceLock::new();
    TEXT.get_or_init(|| Str::from("?"))
}

/// The bytes the first `n` characters of `s` take (all of `s` when it has fewer). `nth` skips
/// with `Chars::advance_by`, which counts character starts without decoding the characters.
fn skip_chars(s: &str, n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    let mut it = s.chars();
    it.nth(n - 1);
    s.len() - it.as_str().len()
}

/// Bit 7 of every byte of a word.
const HIGH_BITS: u64 = 0x8080_8080_8080_8080;

/// The UTF-16 units of the characters that start in these eight bytes of UTF-8: one for each
/// byte that is not a continuation byte (`10xxxxxx`), one more for each four-byte lead
/// (`11110xxx`). At most nine: the last byte may be a four-byte lead.
fn word_units(w: u64) -> usize {
    let continuation = w & !(w << 1) & HIGH_BITS;
    let four = w & (w << 1) & (w << 2) & (w << 3) & HIGH_BITS;
    (8 - continuation.count_ones() + four.count_ones()) as usize
}

/// The byte offset in `s` of the character that holds unit `n` (counted from the start of `s`),
/// and whether `n` is that character's second unit; the length of `s` at or past its end. Eight
/// bytes at a time while unit `n` is further than they can hold, then a character at a time.
fn skip_units(s: &str, n: usize) -> (usize, bool) {
    let b = s.as_bytes();
    let (mut at, mut rest) = (0, n);
    while rest > 9 {
        let Some(word) = b[at..].first_chunk::<8>() else {
            break;
        };
        rest -= word_units(u64::from_le_bytes(*word));
        at += 8;
    }
    // the word may have ended inside a character, whose units it counted
    while b.get(at).is_some_and(|&c| is_continuation(c)) {
        at += 1;
    }
    while rest > 0 {
        let Some(&lead) = b.get(at) else {
            break;
        };
        let (bytes, units) = match lead.leading_ones() {
            0 => (1, 1),
            4 => (4, 2),
            n => (n as usize, 1),
        };
        if units > rest {
            return (at, true);
        }
        rest -= units;
        at += bytes;
    }
    (at, false)
}

/// A UTF-8 continuation byte (`10xxxxxx`)?
fn is_continuation(b: u8) -> bool {
    (b as i8) < -64
}

/// The UTF-16 units of `s`, and whether a character in it takes two (is outside the BMP): one per
/// byte that is not a continuation byte, one more per four-byte lead.
#[inline]
pub(crate) fn count_units(s: &str) -> (usize, bool) {
    if s.is_ascii() {
        return (s.len(), false);
    }
    count_units_of_other(s)
}

/// [`count_units`] of text that is not all ASCII, 32 bytes at a time: a counter for each byte
/// position, added up every 255 chunks (which the compiler turns into vector instructions).
fn count_units_of_other(s: &str) -> (usize, bool) {
    let (chunks, tail) = s.as_bytes().as_chunks::<32>();
    let (mut starts, mut fours) = (0, 0);
    for group in chunks.chunks(255) {
        let (mut st, mut fo) = ([0u8; 32], [0u8; 32]);
        for chunk in group {
            for k in 0..32 {
                st[k] += u8::from(!is_continuation(chunk[k]));
                fo[k] += u8::from(chunk[k] >= 0xF0);
            }
        }
        starts += st.iter().map(|&n| usize::from(n)).sum::<usize>();
        fours += fo.iter().map(|&n| usize::from(n)).sum::<usize>();
    }
    for &b in tail {
        starts += usize::from(!is_continuation(b));
        fours += usize::from(b >= 0xF0);
    }
    (starts + fours, fours > 0)
}

/// A high (leading) surrogate?
pub(crate) fn is_high(unit: u16) -> bool {
    (0xD800..=0xDBFF).contains(&unit)
}

/// A low (trailing) surrogate?
pub(crate) fn is_low(unit: u16) -> bool {
    (0xDC00..=0xDFFF).contains(&unit)
}

/// The UTF-16 units of a [`Text`] ([`Text::utf16`]).
#[derive(Clone)]
pub struct Utf16<'a>(Units<'a>);

#[derive(Clone)]
enum Units<'a> {
    /// Of ordinary text: its encoding.
    Str(std::str::EncodeUtf16<'a>),
    /// Of text holding an unpaired surrogate: the units it keeps.
    Kept(std::slice::Iter<'a, u16>),
}

impl Iterator for Utf16<'_> {
    type Item = u16;

    fn next(&mut self) -> Option<u16> {
        match &mut self.0 {
            Units::Str(it) => it.next(),
            Units::Kept(it) => it.next().copied(),
        }
    }
}

/// A piece of a string ([`Text::pieces`]).
pub(crate) enum Piece<'a> {
    /// Ordinary text.
    Str(&'a str),
    /// An unpaired surrogate.
    Unpaired(u16),
}

/// The pieces of a string, in order ([`Text::pieces`]).
pub(crate) struct Pieces<'a> {
    /// The text (an unpaired surrogate is a `?` there).
    text: &'a str,
    /// The unpaired surrogates not reached yet, with the byte offsets of their `?`s.
    unpaired: &'a [(usize, u16)],
    /// The byte offset of the next piece.
    at: usize,
}

impl<'a> Iterator for Pieces<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Piece<'a>> {
        let end = match self.unpaired.split_first() {
            Some((&(at, unit), rest)) if at == self.at => {
                self.unpaired = rest;
                self.at += 1;
                return Some(Piece::Unpaired(unit));
            }
            Some((&(at, _), _)) => at,
            None if self.at < self.text.len() => self.text.len(),
            None => return None,
        };
        let run = &self.text[self.at..end];
        self.at = end;
        Some(Piece::Str(run))
    }
}

impl Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for Text {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl Default for Text {
    fn default() -> Text {
        Text::counted(Str::from(""), 0, false)
    }
}

/// Java `String.equals`: the same units. A string holding an unpaired surrogate equals only such
/// a string (any other is ordinary text, which holds none).
impl PartialEq for Text {
    fn eq(&self, other: &Text) -> bool {
        if let (Repr::Flat { text: a, .. }, Repr::Flat { text: b, .. }) = (&self.0, &other.0) {
            return a == b;
        }
        match (self.has_unpaired_surrogate(), other.has_unpaired_surrogate()) {
            (true, true) => self.units() == other.units(),
            (false, false) => self.as_str() == other.as_str(),
            _ => false,
        }
    }
}

impl Eq for Text {}

impl PartialEq<str> for Text {
    fn eq(&self, other: &str) -> bool {
        !self.has_unpaired_surrogate() && self.as_str() == other
    }
}

impl PartialEq<&str> for Text {
    fn eq(&self, other: &&str) -> bool {
        *self == **other
    }
}

impl Hash for Text {
    fn hash<H: Hasher>(&self, state: &mut H) {
        if self.has_unpaired_surrogate() {
            self.units().hash(state);
        } else {
            self.as_str().hash(state);
        }
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.as_str(), f)
    }
}

/// The text quoted as `str`'s `Debug` quotes it, an unpaired surrogate as `\u{d83d}`.
impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.has_unpaired_surrogate() {
            return fmt::Debug::fmt(self.as_str(), f);
        }
        f.write_str("\"")?;
        for piece in self.pieces() {
            match piece {
                Piece::Str(s) => fmt::Display::fmt(&s.escape_debug(), f)?,
                Piece::Unpaired(u) => write!(f, "\\u{{{u:x}}}")?,
            }
        }
        f.write_str("\"")
    }
}

impl From<Str> for Text {
    fn from(text: Str) -> Text {
        Text::new(text)
    }
}

impl From<&str> for Text {
    fn from(s: &str) -> Text {
        Text::new(Str::from(s))
    }
}

impl From<String> for Text {
    fn from(s: String) -> Text {
        Text::new(Str::from(s))
    }
}

impl From<char> for Text {
    fn from(c: char) -> Text {
        Text::counted(Str::from(&*c.encode_utf8(&mut [0; 4])), c.len_utf16(), c.len_utf16() == 2)
    }
}

impl From<Text> for Str {
    fn from(t: Text) -> Str {
        match t.0 {
            Repr::Flat { text, .. } => text,
            Repr::Long(l) => Arc::clone(&l.text),
            Repr::Lone(l) => Arc::clone(&l.text),
            Repr::Half(_) => Arc::clone(question_mark()),
        }
    }
}

impl From<&Text> for Str {
    fn from(t: &Text) -> Str {
        Arc::clone(t.shared())
    }
}

/// The most UTF-16 units a string holds: Java's `Integer.MAX_VALUE`. Java cannot make a longer
/// string — `OutOfMemoryError` (`Overflow: String length out of range`, `Required length exceeds
/// implementation limit`, …) ends its run, or, in a `multi` worker, that worker. Here the
/// operation whose result would be longer fails with the runtime error `String is too long: more
/// than 2147483647 UTF-16 code units` before it makes the string.
pub const MAX_UNITS: usize = i32::MAX as usize;

/// The runtime error for a string that would be longer than [`MAX_UNITS`] units.
pub(crate) fn too_long() -> TeeError {
    TeeError::new(format!("String is too long: more than {MAX_UNITS} UTF-16 code units"))
}

/// `Ok` when a string of `units` units can be made, else [`too_long`].
pub(crate) fn fits(units: usize) -> Result<(), TeeError> {
    if units > MAX_UNITS {
        return Err(too_long());
    }
    Ok(())
}

/// A string being built (Java's `StringBuilder`): its text as Java's UTF-8 encoder writes it, its
/// units, and from the first unpaired surrogate on the surrogates the text's `?`s stand for and all
/// its UTF-16 units. A low surrogate that follows an unpaired high one completes the pair, so
/// halves that meet again make ordinary text. A string appended brings its unit count; short
/// pieces are counted together when the count is needed. A piece that would make the string
/// longer than [`MAX_UNITS`] units is not appended: the string is then too long
/// ([`TextBuf::finish`] says so). The text's spare capacity is never more bytes than the units
/// the string may still take; a unit takes a byte at least, so a piece that fits in the spare
/// capacity fits in the limit, and only growing the text — where memory is taken — is checked.
pub(crate) struct TextBuf {
    text: String,
    /// The UTF-16 units of `text[..counted]`, and whether a character there takes two.
    units: usize,
    pairs: bool,
    /// The bytes of `text` that `units` and `pairs` cover.
    counted: usize,
    /// The most units the string may have: [`MAX_UNITS`] (less only in tests).
    limit: usize,
    /// A piece did not fit (see the type's docs).
    over: bool,
    /// From the first unpaired surrogate on.
    halves: Option<Box<Halves>>,
}

impl Default for TextBuf {
    fn default() -> TextBuf {
        TextBuf { text: String::new(), units: 0, pairs: false, counted: 0, limit: MAX_UNITS, over: false, halves: None }
    }
}

/// What a [`TextBuf`] keeps once it holds an unpaired surrogate.
struct Halves {
    /// Each unpaired surrogate: the byte offset of its `?` in the text, and the surrogate.
    unpaired: Vec<(usize, u16)>,
    /// All the UTF-16 units.
    utf16: Vec<u16>,
}

/// A string appended at least this long adds its own unit count; a shorter one is counted with
/// the text around it.
const COUNTED_ALONE: usize = 64;

impl TextBuf {
    pub(crate) fn new() -> TextBuf {
        TextBuf::default()
    }

    /// Room for `bytes` bytes of text, at most [`MAX_UNITS`] (see the type's docs).
    pub(crate) fn with_capacity(bytes: usize) -> TextBuf {
        TextBuf { text: String::with_capacity(bytes.min(MAX_UNITS)), ..TextBuf::default() }
    }

    /// Nothing appended yet?
    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Run `append`, which writes `bytes` bytes holding `units` units, if they fit: at once when
    /// the spare capacity holds them (the test `String` makes before it writes, which the
    /// compiler then drops), else once the text has grown for them.
    #[inline(always)]
    fn fit(&mut self, bytes: usize, units: impl FnOnce() -> usize, append: impl FnOnce(&mut TextBuf)) {
        if bytes <= self.text.capacity() - self.text.len() {
            append(self);
        } else {
            self.grow_then(bytes, units, append);
        }
    }

    /// [`TextBuf::fit`] past the spare capacity.
    #[cold]
    #[inline(never)]
    fn grow_then(&mut self, bytes: usize, units: impl FnOnce() -> usize, append: impl FnOnce(&mut TextBuf)) {
        if self.grow(bytes, units) {
            append(self);
        }
    }

    /// Whether `bytes` more bytes, holding `units` units, fit — the text grown for them if need
    /// be. They are then written exactly (see the type's docs).
    fn room(&mut self, bytes: usize, units: impl FnOnce() -> usize) -> bool {
        bytes <= self.text.capacity() - self.text.len() || self.grow(bytes, units)
    }

    /// Grow the text for `bytes` more bytes holding `units` units ([`grown`]), or note that the
    /// string would pass the limit.
    fn grow(&mut self, bytes: usize, units: impl FnOnce() -> usize) -> bool {
        if self.over {
            return false;
        }
        let (capacity, len, limit) = (self.text.capacity(), self.text.len(), self.limit);
        let counted = || {
            self.settle();
            self.units
        };
        match grown(capacity, len, bytes, limit, counted, units) {
            Some(spare) => {
                self.text.reserve_exact(spare);
                true
            }
            None => {
                self.over = true;
                false
            }
        }
    }

    /// Append ordinary text.
    #[inline(always)]
    pub(crate) fn push_str(&mut self, s: &str) {
        self.fit(s.len(), move || count_units(s).0, move |b| {
            b.text.push_str(s);
            if let Some(halves) = &mut b.halves {
                halves.utf16.extend(s.encode_utf16());
            }
        });
    }

    /// Append a character.
    #[inline(always)]
    pub(crate) fn push(&mut self, c: char) {
        self.fit(c.len_utf8(), move || c.len_utf16(), move |b| {
            b.text.push(c);
            if let Some(halves) = &mut b.halves {
                halves.utf16.extend_from_slice(c.encode_utf16(&mut [0; 2]));
            }
        });
    }

    /// Count the text not counted yet.
    fn settle(&mut self) {
        if self.counted < self.text.len() {
            let (units, pairs) = count_units(&self.text[self.counted..]);
            self.units += units;
            self.pairs |= pairs;
            self.counted = self.text.len();
        }
    }

    /// Append the bytes `start..end` of `t`'s text, exactly ([`Text::slice`]).
    pub(crate) fn push_slice(&mut self, t: &Text, start: usize, end: usize) {
        if t.has_unpaired_surrogate() {
            self.push_text(&t.slice(start, end));
        } else {
            self.push_str(&t[start..end]);
        }
    }

    /// Append a string, exactly.
    #[inline(always)]
    pub(crate) fn push_text(&mut self, t: &Text) {
        match (&t.0, &self.halves) {
            (Repr::Flat { text, .. }, None) if text.len() < COUNTED_ALONE && text.len() <= self.text.capacity() - self.text.len() => {
                self.text.push_str(text);
            }
            _ => self.push_text_of_any_kind(t),
        }
    }

    /// [`TextBuf::push_text`] of any text, to any buffer.
    fn push_text_of_any_kind(&mut self, t: &Text) {
        let l = match &t.0 {
            Repr::Half((_, unit)) => return self.push_unit(*unit),
            Repr::Lone(l) => l,
            _ => {
                if !self.room(t.len(), || t.len_utf16()) {
                    return;
                }
                self.settle();
                self.units += t.len_utf16();
                self.pairs |= t.has_pairs();
                if let Some(halves) = &mut self.halves {
                    halves.utf16.extend(t.as_str().encode_utf16());
                }
                self.text.push_str(t.as_str());
                self.counted = self.text.len();
                return;
            }
        };
        // its text and surrogates as they are, but a low surrogate it starts with that completes
        // an unpaired high one the text ends with: its own `?` is not written, and their
        // character, which takes the high one's `?`, is three bytes longer
        let (mut text, mut unpaired) = (&*l.text, &l.unpaired[..]);
        let pair = match unpaired.first() {
            Some(&(0, low)) => self.pair_with(low),
            _ => None,
        };
        if !self.room(text.len() + if pair.is_some() { 2 } else { 0 }, || l.units.len()) {
            return;
        }
        self.settle();
        if let Some(c) = pair {
            self.complete_pair(c);
            (text, unpaired) = (&text[1..], &unpaired[1..]);
        }
        let (start, skipped) = (self.text.len(), l.text.len() - text.len());
        let halves = self.halves();
        halves.unpaired.extend(unpaired.iter().map(|&(at, unit)| (start + at - skipped, unit)));
        halves.utf16.extend_from_slice(&l.units);
        self.text.push_str(text);
        self.units += l.units.len();
        self.pairs |= l.pairs;
        self.counted = self.text.len();
    }

    /// Append one UTF-16 unit (a `\u` escape, half of a pair): a low surrogate right after an
    /// unpaired high one completes the pair.
    pub(crate) fn push_unit(&mut self, unit: u16) {
        if let Some(c) = char::from_u32(u32::from(unit)) {
            self.push(c);
            return;
        }
        let pair = self.pair_with(unit);
        if !self.room(if pair.is_some() { 3 } else { 1 }, || 1) {
            return;
        }
        self.settle();
        match pair {
            Some(c) => self.complete_pair(c),
            None => {
                let at = self.text.len();
                self.halves().unpaired.push((at, unit));
                self.text.push('?');
            }
        }
        self.halves().utf16.push(unit);
        self.units += 1;
        self.counted = self.text.len();
    }

    /// The character the low surrogate `low` makes with an unpaired high one the text ends with,
    /// if it completes one.
    fn pair_with(&self, low: u16) -> Option<char> {
        let &(at, high) = self.halves.as_ref()?.unpaired.last()?;
        if !is_low(low) || !is_high(high) || at + 1 != self.text.len() {
            return None;
        }
        char::from_u32(0x10000 + ((u32::from(high) - 0xD800) << 10) + (u32::from(low) - 0xDC00))
    }

    /// Complete the pair whose character [`TextBuf::pair_with`] gave: it takes the high
    /// surrogate's `?` (the units, which hold both, stay as they are). The text is counted.
    fn complete_pair(&mut self, c: char) {
        if let Some(halves) = &mut self.halves {
            halves.unpaired.pop();
        }
        self.text.pop();
        self.text.push(c);
        self.pairs = true;
    }

    /// What the buffer keeps once it holds an unpaired surrogate, made now if it is not yet: the
    /// units of the text so far.
    fn halves(&mut self) -> &mut Halves {
        let text = &self.text;
        self.halves.get_or_insert_with(|| {
            let mut utf16 = Vec::with_capacity(text.len() + 8);
            utf16.extend(text.encode_utf16());
            Box::new(Halves { unpaired: Vec::new(), utf16 })
        })
    }

    /// The string built, or [`too_long`] when a piece did not fit.
    pub(crate) fn finish(mut self) -> Result<Text, TeeError> {
        if self.over {
            return Err(too_long());
        }
        self.settle();
        let Some(halves) = self.halves.filter(|h| !h.unpaired.is_empty()) else {
            return Ok(Text::counted(Str::from(self.text), self.units, self.pairs));
        };
        let Halves { unpaired, utf16 } = *halves;
        if let ([unpaired], 1) = (&unpaired[..], self.units) {
            return Ok(Text(Repr::Half(*unpaired)));
        }
        let units = utf16.into_boxed_slice();
        debug_assert_eq!(units.len(), self.units);
        debug_assert_eq!(Text::from_utf16(&units).as_str(), self.text);
        let lone = Lone { units, text: Str::from(self.text), unpaired: unpaired.into_boxed_slice(), pairs: self.pairs };
        Ok(Text(Repr::Lone(Arc::new(lone))))
    }
}

/// The spare bytes to grow a text of `len` bytes, in a buffer of `capacity` bytes, to for `bytes`
/// more bytes holding `units` units; `None` when the string would then be longer than `limit`
/// units. Doubled, as a `String` grows, while the whole buffer is no more bytes than `limit` —
/// which then bounds the units too, a unit taking a byte at least. Past that the text is counted
/// (`counted` gives its units), and the spare bytes are no more than the units left, so a piece
/// that fits in them fits in the limit; a piece of more bytes than that, which fits all the same,
/// gets its own bytes, and fills them.
fn grown(
    capacity: usize,
    len: usize,
    bytes: usize,
    limit: usize,
    counted: impl FnOnce() -> usize,
    units: impl FnOnce() -> usize,
) -> Option<usize> {
    let want = (capacity * 2).max(len + bytes).max(8); // `RawVec::grow_amortized`
    if want <= limit {
        return Some(want - len);
    }
    let left = limit.checked_sub(counted())?;
    if units() > left {
        return None;
    }
    Some((want - len).min(left).max(bytes))
}

/// A string being built that holds no unpaired surrogate as far as it knows: ordinary text — as
/// Java's UTF-8 encoder writes the string, each unpaired surrogate a `?` — and whether a piece
/// appended held one; a string value is then built again, exactly, in a [`TextBuf`]. Building
/// many short pieces this way costs what building a `String` costs. Like [`TextBuf`], it takes
/// no piece that would make the text longer than [`MAX_UNITS`] units, and its spare capacity is
/// never more bytes than the units left.
pub(crate) struct PlainBuf {
    text: String,
    /// A piece held an unpaired surrogate.
    halves: bool,
    /// The UTF-16 units of `text[..counted]`, counted only once the text nears the limit.
    units: usize,
    counted: usize,
    /// The most units the text may have: [`MAX_UNITS`] (less only in tests).
    limit: usize,
    /// A piece did not fit.
    over: bool,
}

impl Default for PlainBuf {
    fn default() -> PlainBuf {
        PlainBuf { text: String::new(), halves: false, units: 0, counted: 0, limit: MAX_UNITS, over: false }
    }
}

impl PlainBuf {
    pub(crate) fn new() -> PlainBuf {
        PlainBuf::default()
    }

    /// Appending to `text`.
    pub(crate) fn appending_to(text: String) -> PlainBuf {
        let mut b = PlainBuf { text, ..PlainBuf::default() };
        if b.text.capacity() > b.limit {
            b.recount();
        }
        b
    }

    /// See [`TextBuf::fit`].
    #[inline(always)]
    fn fit(&mut self, bytes: usize, units: impl FnOnce() -> usize, append: impl FnOnce(&mut PlainBuf)) {
        if bytes <= self.text.capacity() - self.text.len() {
            append(self);
        } else {
            self.grow_then(bytes, units, append);
        }
    }

    /// [`PlainBuf::fit`] past the spare capacity.
    #[cold]
    #[inline(never)]
    fn grow_then(&mut self, bytes: usize, units: impl FnOnce() -> usize, append: impl FnOnce(&mut PlainBuf)) {
        if self.grow(bytes, units) {
            append(self);
        }
    }

    /// Grow the text for `bytes` more bytes holding `units` units ([`grown`]), or note that the
    /// text would pass the limit.
    fn grow(&mut self, bytes: usize, units: impl FnOnce() -> usize) -> bool {
        if self.over {
            return false;
        }
        let (capacity, len, limit) = (self.text.capacity(), self.text.len(), self.limit);
        match grown(capacity, len, bytes, limit, || self.counted_units(), units) {
            Some(spare) => {
                self.text.reserve_exact(spare);
                true
            }
            None => {
                self.over = true;
                false
            }
        }
    }

    /// The units of the whole text, counted now.
    fn counted_units(&mut self) -> usize {
        self.units += count_units(&self.text[self.counted..]).0;
        self.counted = self.text.len();
        self.units
    }

    /// After the text was written freely: too long, or else its spare capacity no more bytes
    /// than the units left (see the type's docs).
    #[cold]
    fn recount(&mut self) {
        let units = self.counted_units();
        if units > self.limit {
            self.over = true;
        } else if self.text.capacity() - self.text.len() > self.limit - units {
            self.text.shrink_to(self.text.len() + (self.limit - units));
        }
    }

    /// Let `write` append to the text: what a host writes for a number, or for an array it does
    /// not read. The text is grown for a few bytes first, which a number takes; a longer piece
    /// makes it grow as a `String` grows, and is checked after (and not taken when it passes the
    /// limit). Near the limit the piece is written apart and appended as any other.
    pub(crate) fn write_with(&mut self, write: impl FnOnce(&mut String)) {
        const FEW: usize = 64;
        if self.over {
            return;
        }
        if self.text.len() + FEW > self.limit {
            let mut piece = String::new();
            write(&mut piece);
            Sink::push_str(self, &piece);
            return;
        }
        // fewer bytes than units left: the few bytes fit
        if FEW <= self.text.capacity() - self.text.len() || self.grow(FEW, || FEW) {
            let start = self.text.len();
            write(&mut self.text);
            if self.text.capacity() > self.limit {
                self.recount();
                if self.over {
                    self.text.truncate(start);
                }
            }
        }
    }

    /// The text built, as Java's UTF-8 encoder writes the string; [`too_long`] when a piece did
    /// not fit.
    pub(crate) fn into_string(self) -> Result<String, TeeError> {
        if self.over {
            return Err(too_long());
        }
        Ok(self.text)
    }

    /// The string built, or `None` when a piece held an unpaired surrogate; [`too_long`] when a
    /// piece did not fit.
    pub(crate) fn finish(self) -> Result<Option<Text>, TeeError> {
        let halves = self.halves;
        let text = self.into_string()?;
        Ok((!halves).then(|| Text::from(text)))
    }

    /// The text built (shared, its units not counted), or `None` when a piece held an unpaired
    /// surrogate; [`too_long`] when a piece did not fit.
    pub(crate) fn finish_str(self) -> Result<Option<Str>, TeeError> {
        let halves = self.halves;
        let text = self.into_string()?;
        Ok((!halves).then(|| Str::from(text)))
    }
}

impl fmt::Write for PlainBuf {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        Sink::push_str(self, s);
        Ok(())
    }
}

impl fmt::Write for TextBuf {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s);
        Ok(())
    }
}

/// Where a value's text is written: a [`TextBuf`] takes it exactly (a string value), a
/// [`PlainBuf`] as Java's UTF-8 encoder writes it (output, messages, and the first try at a
/// string value), noting whether it had to write a `?` for an unpaired surrogate. Neither takes a
/// piece past [`MAX_UNITS`] units, and [`Sink::over`] tells a walk to stop.
pub(crate) trait Sink: fmt::Write {
    /// Append ordinary text.
    fn push_str(&mut self, s: &str);
    /// Append a character.
    fn push(&mut self, c: char);
    /// Append a string.
    fn push_text(&mut self, t: &Text);
    /// Append one UTF-16 unit; a surrogate there is the `?` Java's encoder writes for it, or, in a
    /// sink that builds a string exactly, half of a pair the next unit may complete.
    fn push_unit(&mut self, unit: u16);
    /// Append a string between two `quote`s (an ASCII character).
    fn push_quoted(&mut self, t: &Text, quote: char) {
        self.push(quote);
        self.push_text(t);
        self.push(quote);
    }
    /// A piece did not fit: the text is too long ([`too_long`]).
    fn over(&self) -> bool;
}

impl Sink for PlainBuf {
    #[inline(always)]
    fn push_str(&mut self, s: &str) {
        self.fit(s.len(), move || count_units(s).0, move |b| b.text.push_str(s));
    }

    #[inline(always)]
    fn push(&mut self, c: char) {
        self.fit(c.len_utf8(), move || c.len_utf16(), move |b| b.text.push(c));
    }

    #[inline(always)]
    fn push_text(&mut self, t: &Text) {
        if let Repr::Flat { text, .. } = &t.0 {
            self.fit(text.len(), move || t.len_utf16(), move |b| b.text.push_str(text));
            return;
        }
        let (text, halves) = t.as_str_and_halves();
        self.fit(text.len(), move || t.len_utf16(), move |b| {
            b.halves |= halves;
            b.text.push_str(text);
        });
    }

    fn push_unit(&mut self, unit: u16) {
        match char::from_u32(u32::from(unit)) {
            Some(c) => self.push(c),
            None => self.fit(1, || 1, |b| {
                b.halves = true;
                b.text.push('?');
            }),
        }
    }

    /// The three pieces of ordinary text fitted at once: the length stays at hand from one to
    /// the next (a test of its own each would read it again, after the growing it may call).
    #[inline(always)]
    fn push_quoted(&mut self, t: &Text, quote: char) {
        let Repr::Flat { text, .. } = &t.0 else {
            self.push(quote);
            self.push_text(t);
            self.push(quote);
            return;
        };
        self.fit(text.len() + 2, move || t.len_utf16() + 2, move |b| {
            b.text.push(quote);
            b.text.push_str(text);
            b.text.push(quote);
        });
    }

    fn over(&self) -> bool {
        self.over
    }
}

impl Sink for TextBuf {
    #[inline(always)]
    fn push_str(&mut self, s: &str) {
        TextBuf::push_str(self, s);
    }

    #[inline(always)]
    fn push(&mut self, c: char) {
        TextBuf::push(self, c);
    }

    #[inline(always)]
    fn push_text(&mut self, t: &Text) {
        TextBuf::push_text(self, t);
    }

    fn push_unit(&mut self, unit: u16) {
        TextBuf::push_unit(self, unit);
    }

    fn over(&self) -> bool {
        self.over
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The UTF-16 units of `s`.
    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// Every position of `t`, as `unit_at` and `substring` see it, against its UTF-16 units.
    fn check_positions(t: &Text) {
        let all: Vec<u16> = t.utf16().collect();
        assert_eq!(t.len_utf16(), all.len());
        assert_eq!(t.is_ascii(), t.as_str().is_ascii() && !t.has_unpaired_surrogate());
        for (i, &u) in all.iter().enumerate() {
            let one = t.unit_at(i).unwrap_or_else(|| panic!("unit {i}"));
            assert_eq!(one.utf16().collect::<Vec<_>>(), [u], "unit {i}");
            assert_eq!(one.has_unpaired_surrogate(), (0xD800..=0xDFFF).contains(&u), "unit {i}");
            if !t.has_unpaired_surrogate() {
                let (at, second) = t.position(i);
                let before = all[..i].iter().filter(|&&u| !is_low(u)).count(); // characters before
                assert_eq!(at, t.char_indices().nth(before - usize::from(second)).map_or(t.len(), |(b, _)| b), "unit {i}");
                assert_eq!(second, is_low(u), "unit {i}");
            }
        }
        assert!(t.unit_at(all.len()).is_none());
        for from in (0..=all.len()).step_by(37).chain([1, 2, 3, all.len().saturating_sub(1)]) {
            for to in [from, from + 1, from + 2, from + 3, from + 130, from + 1000, usize::MAX] {
                let want = &all[from.min(all.len())..to.min(all.len()).max(from.min(all.len()))];
                let got = t.substring(from, to);
                assert_eq!(got.utf16().collect::<Vec<_>>(), want, "substring({from}, {to})");
                assert_eq!(got.len_utf16(), want.len());
                assert_eq!(got, Text::from_utf16(want), "substring({from}, {to}) is canonical");
            }
        }
    }

    #[test]
    fn positions_in_every_representation() {
        let ascii = "abcdefghij".repeat(100);
        let mixed = "abcdéfghij".repeat(100); // 1,100 bytes: indexed
        let short = "가나다".repeat(10); // 90 bytes: flat
        let hangul = "가나다라마바사아자차".repeat(50);
        let astral = "a😀b\u{10000}c\u{10ffff}".repeat(60); // characters outside the BMP count 2
        let short_astral = "x😀y😀😀".repeat(5);
        let marks = "e\u{301}a\u{308}\u{20dd}".repeat(120); // combining marks are units
        let emoji = "😀".repeat(400);
        for s in [ascii.as_str(), &mixed, &short, &hangul, &astral, &short_astral, &marks, &emoji, "", "é", "😀"] {
            let t = Text::from(s);
            assert!(matches!(t.0, Repr::Long(_)) == (!s.is_ascii() && s.len() >= LONG), "{s:?}");
            assert_eq!(t.has_pairs(), s.chars().any(|c| c.len_utf16() == 2));
            check_positions(&t);
        }
    }

    #[test]
    fn the_index_marks_every_stride_th_unit() {
        for tail in ["x", "😀", "a😀"] {
            for n in [STRIDE - 1, STRIDE, STRIDE + 1, 2 * STRIDE, 2 * STRIDE + 7] {
                let s: String = "é".repeat(LONG) + &tail.repeat(n);
                let t = Text::from(s.as_str());
                let Repr::Long(l) = &t.0 else { panic!("long text") };
                let marks = l.marks();
                assert_eq!(marks.len(), t.len_utf16().div_ceil(STRIDE), "{n}");
                let all = units(&s);
                for (k, &m) in marks.iter().enumerate() {
                    // the character holding unit k * STRIDE
                    let unit = k * STRIDE;
                    let second = is_low(all[unit]);
                    let chars_before = all[..unit - usize::from(second)].iter().filter(|&&u| !is_low(u)).count();
                    assert_eq!(m >> 1, s.char_indices().nth(chars_before).map_or(s.len(), |(b, _)| b), "{n} {k}");
                    assert_eq!(m & 1 == 1, second, "{n} {k}");
                }
                check_positions(&t);
            }
        }
    }

    #[test]
    fn copies_share_the_text_and_its_index() {
        let t = Text::from("가".repeat(1000));
        let copy = t.clone();
        assert_eq!(copy.unit_at(999).as_deref(), Some("가"));
        let (Repr::Long(a), Repr::Long(b)) = (&t.0, &copy.0) else { panic!("long text") };
        assert!(Arc::ptr_eq(a, b) && a.marks.get().is_some());
        assert!(t.ptr_eq(&copy) && t.substring(0, 1000).ptr_eq(&t));
        assert!(!t.substring(0, 999).ptr_eq(&t));
        let key: Str = copy.into();
        assert!(Arc::ptr_eq(&key, t.shared()));
    }

    #[test]
    fn conversions_count_units() {
        assert_eq!(Text::from('😀').len_utf16(), 2);
        assert_eq!(Text::from('é').len_utf16(), 1);
        assert_eq!(Text::from(String::from("aé😀")).len_utf16(), 4);
        assert_eq!(Text::from(Str::from("e\u{301}")).len_utf16(), 2);
        assert_eq!(Text::default().len_utf16(), 0);
        assert_eq!(Text::from("abc"), "abc");
        assert_eq!(format!("{:>5}|{:?}", Text::from("ab"), Text::from("q\"")), "   ab|\"q\\\"\"");
    }

    #[test]
    fn unit_and_pair_counts_agree_with_the_standard_library() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let alphabet = ['a', ' ', 'é', 'ß', '가', '\u{7ff}', '\u{800}', '\u{ffff}', '😀', '\u{10000}', '\u{10ffff}'];
        for len in 0..300 {
            for _ in 0..4 {
                let s: String = (0..len).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect();
                let want = (s.encode_utf16().count(), s.chars().any(|c| c.len_utf16() == 2));
                assert_eq!(count_units(&s), want, "{s:?}");
                let all = units(&s);
                for n in 0..=all.len() + 2 {
                    let (at, second) = skip_units(&s, n);
                    let n = n.min(all.len());
                    assert_eq!(units(&s[..at]).len() + usize::from(second), n, "{s:?} {n}");
                    assert_eq!(second, n < all.len() && is_low(all[n]));
                }
            }
        }
    }

    #[test]
    fn building_matches_the_units_appended() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let pool: Vec<u16> = "a?é가😀\u{10ffff}".encode_utf16().chain([0xD800, 0xDBFF, 0xDC00, 0xDFFF]).collect();
        for _ in 0..3000 {
            let (mut b, mut model) = (TextBuf::new(), Vec::new());
            for _ in 0..next(6) {
                let units: Vec<u16> = (0..next(5)).map(|_| pool[next(pool.len())]).collect();
                match next(4) {
                    0 => units.iter().for_each(|&u| b.push_unit(u)),
                    1 => b.push_text(&Text::from_utf16(&units)),
                    _ => {
                        // ordinary text only: the units' characters, the unpaired ones left out
                        let s: String = char::decode_utf16(units.iter().copied()).filter_map(Result::ok).collect();
                        b.push_str(&s);
                        model.extend(s.encode_utf16());
                        continue;
                    }
                }
                model.extend(&units);
            }
            let (got, want) = (b.finish().unwrap(), Text::from_utf16(&model));
            assert_eq!(got.utf16().collect::<Vec<_>>(), model);
            assert_eq!((got.as_str(), got.len_utf16(), got.has_pairs()), (want.as_str(), want.len_utf16(), want.has_pairs()));
            assert_eq!(got.has_unpaired_surrogate(), want.has_unpaired_surrogate(), "{model:x?}");
            assert_eq!(got, want);
            let pieces: Vec<u16> = got
                .pieces()
                .flat_map(|p| match p {
                    Piece::Str(s) => s.encode_utf16().collect::<Vec<_>>(),
                    Piece::Unpaired(u) => vec![u],
                })
                .collect();
            assert_eq!(pieces, model);
        }
    }

    #[test]
    fn a_string_holds_at_most_java_s_longest() {
        assert_eq!(MAX_UNITS, 2_147_483_647);
        assert!(fits(MAX_UNITS).is_ok());
        assert_eq!(fits(MAX_UNITS + 1).unwrap_err().message, "String is too long: more than 2147483647 UTF-16 code units");
    }

    /// A builder whose limit is `limit` units instead of [`MAX_UNITS`] (the same checks, with
    /// strings small enough for a test).
    fn limited(limit: usize) -> (TextBuf, PlainBuf) {
        (TextBuf { limit, ..TextBuf::default() }, PlainBuf { limit, ..PlainBuf::default() })
    }

    #[test]
    fn builders_stop_at_the_limit() {
        // ASCII: a byte a unit, up to the limit exactly
        let (mut t, mut p) = limited(10);
        for b in [&mut t as &mut dyn Sink, &mut p] {
            b.push_str("12345");
            b.push_text(&Text::from("6789"));
            b.push('0');
            assert!(!b.over());
            b.push('x');
            assert!(b.over());
            b.push_str(""); // nothing more is taken
        }
        assert_eq!((t.text.as_str(), p.text.as_str()), ("1234567890", "1234567890"));
        assert_eq!(t.finish().unwrap_err().message, too_long().message);
        assert_eq!(p.finish().unwrap_err().message, too_long().message);
        // other text: past the limit in bytes, counted in units (가 is three bytes and one unit)
        let (mut t, mut p) = limited(10);
        for b in [&mut t as &mut dyn Sink, &mut p] {
            b.push_str(&"가".repeat(9));
            b.push_text(&Text::from("가"));
            assert!(!b.over());
            b.push_text(&Text::from("😀")); // two units
            assert!(b.over());
        }
        assert_eq!(t.finish().unwrap_err().message, too_long().message);
        // a long string brings its count; halves count one each
        let long = Text::from("é".repeat(40));
        let (mut t, _) = limited(41);
        t.push_text(&long);
        t.push_unit(0xD83D);
        assert!(!t.over && t.units == 41);
        t.push_unit(0xDE00); // completes the pair, one more unit
        assert!(t.over && t.text.ends_with('?'));
        let (mut t, mut p) = limited(42);
        t.push_text(&long);
        p.push_text(&long);
        let half = Text::from_utf16(&[0xD83D, 0xD83D]);
        for b in [&mut t as &mut dyn Sink, &mut p] {
            b.push_text(&half);
            assert!(!b.over());
            b.push_unit(0xDE00);
            assert!(b.over());
        }
        // the limit is reached exactly
        let (mut t, _) = limited(43);
        t.push_text(&long);
        t.push_text(&half);
        t.push_unit(0xDE00);
        let built = t.finish().unwrap();
        assert_eq!((built.len_utf16(), built.utf16().last()), (43, Some(0xDE00)));
    }

    /// The units in a builder's text, and that its spare capacity is no more bytes than the units
    /// left.
    fn kept(text: &str, capacity: usize, limit: usize) -> usize {
        let units = count_units(text).0;
        assert!(units <= limit, "{units} units, past {limit}");
        assert!(capacity - text.len() <= limit - units, "{} spare bytes, {} units left", capacity - text.len(), limit - units);
        units
    }

    #[test]
    fn no_piece_passes_the_limit() {
        // pieces of every kind, in a fixed pseudo-random order, to builders of small limits; a
        // piece that would pass the limit makes the builder too long and is not taken
        let pieces = [
            Text::from("a"),
            Text::from("\u{e9}"),
            Text::from("\u{ac00}"),
            Text::from("\u{1f600}"),
            Text::from("abc".repeat(30)),
            Text::from("\u{ac00}".repeat(30)),
            Text::from("\u{1f600}".repeat(20)),
            Text::from_utf16(&[0xD83D]),
            Text::from_utf16(&[0xDE00]),
            Text::from_utf16(&[0xDE00, 0x61, 0xD83D]),
        ];
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for limit in [1, 2, 3, 4, 5, 10, 63, 64, 65, 100, 300, 1000] {
            for _ in 0..40 {
                let (mut t, mut p) = limited(limit);
                let mut units = 0;
                while !t.over {
                    let piece = &pieces[next(pieces.len())];
                    let way = next(4);
                    // as one piece, or (way 2) a unit at a time
                    let steps: Vec<Option<u16>> =
                        if way == 2 { piece.utf16().map(Some).collect() } else { vec![None] };
                    for step in steps {
                        let (was_t, was_p) = (t.text.clone(), p.text.clone());
                        let more = step.map_or(piece.len_utf16(), |_| 1);
                        match (way, step) {
                            (_, Some(unit)) => {
                                t.push_unit(unit);
                                p.push_unit(unit);
                            }
                            (1, None) => {
                                t.push_str(piece.as_str());
                                Sink::push_str(&mut p, piece.as_str());
                            }
                            (3, None) => {
                                t.push_text(piece);
                                p.write_with(|text| text.push_str(piece.as_str()));
                            }
                            _ => {
                                t.push_text(piece);
                                p.push_text(piece);
                            }
                        }
                        if units + more > limit {
                            assert!(t.over && p.over, "{limit}: {units} + {more}");
                            assert_eq!((t.text.as_str(), p.text.as_str()), (was_t.as_str(), was_p.as_str()));
                            break;
                        }
                        units += more;
                        assert!(!t.over && !p.over, "{limit}: {units}");
                        assert_eq!(kept(&t.text, t.text.capacity(), limit), units);
                        assert_eq!(kept(&p.text, p.text.capacity(), limit), units);
                    }
                }
                assert_eq!(t.finish().unwrap_err().message, too_long().message);
                assert_eq!(p.into_string().unwrap_err().message, too_long().message);
            }
        }
    }

    #[test]
    fn a_host_s_writer_is_checked_after() {
        // far from the limit a piece longer than room was made for is written in place, and
        // counted when the text grows past the limit
        let (_, mut p) = limited(300);
        p.write_with(|text| text.push_str(&"x".repeat(200)));
        assert!(!p.over && p.text.capacity() <= 300);
        p.write_with(|text| text.push_str(&"x".repeat(100)));
        assert!(!p.over);
        assert_eq!(kept(&p.text, p.text.capacity(), 300), 300);
        let (_, mut p) = limited(300);
        p.write_with(|text| text.push_str(&"x".repeat(200)));
        p.write_with(|text| text.push_str(&"x".repeat(101)));
        assert!(p.over && p.text.len() == 200); // not taken
        // a text written freely (as one given to append to): counted
        let mut p = PlainBuf { limit: 10, ..PlainBuf::default() };
        p.text = "\u{ac00}".repeat(5);
        p.recount();
        assert_eq!(kept(&p.text, p.text.capacity(), 10), 5);
        p.text = "\u{ac00}".repeat(11);
        p.recount();
        assert!(p.over);
    }

    #[test]
    fn two_strings_joined() {
        let ab = Text::from("\u{ac00}\u{1f600}").concat(&Text::from("x")).unwrap();
        assert_eq!((ab.as_str(), ab.len_utf16(), ab.has_pairs()), ("\u{ac00}\u{1f600}x", 4, true));
        let (high, low) = (Text::from_utf16(&[0x61, 0xD83D]), Text::from_utf16(&[0xDE00, 0x62]));
        let pair = high.concat(&low).unwrap();
        assert_eq!((pair.as_str(), pair.len_utf16(), pair.has_unpaired_surrogate()), ("a\u{1f600}b", 4, false));
        let halves = low.concat(&high).unwrap();
        assert_eq!((halves.as_str(), halves.utf16().collect::<Vec<_>>()), ("?ba?", vec![0xDE00, 0x62, 0x61, 0xD83D]));
    }

    #[test]
    fn halves_of_a_pair_are_strings_of_their_own() {
        let s = Text::from("a😀b");
        assert_eq!(s.len_utf16(), 4);
        let (h, l) = (s.unit_at(1).expect("high"), s.unit_at(2).expect("low"));
        assert!(h.has_unpaired_surrogate() && l.has_unpaired_surrogate());
        // a half alone is kept inline: no text of its own, the same `?` for all
        assert!(matches!(h.0, Repr::Half((0, 0xD83D))) && matches!(l.0, Repr::Half((0, 0xDE00))));
        assert!(h.ptr_eq(&s.substring(1, 2)) && !h.ptr_eq(&l) && Arc::ptr_eq(h.shared(), l.shared()));
        assert_eq!((h.len_utf16(), h.substring(0, 1).len_utf16(), h.substring(1, 1).len_utf16()), (1, 1, 0));
        assert_eq!((h.as_str(), l.as_str()), ("?", "?")); // what Java's encoder writes
        assert_ne!(h, l);
        assert_ne!(h, Text::from("?"));
        let question = Text::from("?");
        assert!(h != *"?" && question == *"?");
        assert_eq!(h, s.substring(1, 2));
        assert_eq!(format!("{h:?} {l:?}"), r#""\u{d83d}" "\u{de00}""#);
        // put back together: ordinary text again
        let mut b = TextBuf::new();
        b.push_text(&s.substring(0, 2));
        b.push_text(&s.substring(2, 4));
        let whole = b.finish().unwrap();
        assert!(!whole.has_unpaired_surrogate() && whole == s && whole.len_utf16() == 4);
        // pieces, equality and hashing follow the units
        let odd = Text::from_utf16(&[0x61, 0xDE00, 0xD83D, 0x62, 0xD83D]);
        assert_eq!(odd.as_str(), "a??b?");
        let pieces: Vec<String> = odd
            .pieces()
            .map(|p| match p {
                Piece::Str(s) => s.to_string(),
                Piece::Unpaired(u) => format!("{u:x}"),
            })
            .collect();
        assert_eq!(pieces, ["a", "de00", "d83d", "b", "d83d"]);
        assert_eq!(odd.slice(1, 4).utf16().collect::<Vec<_>>(), [0xDE00, 0xD83D, 0x62]);
        assert_eq!(odd.utf16_index(4), 4);
        let hash = |t: &Text| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            t.hash(&mut h);
            h.finish()
        };
        assert_eq!(hash(&odd), hash(&Text::from_utf16(&odd.utf16().collect::<Vec<_>>())));
        // a pair of `\u` escapes, a high surrogate followed by text, a lone low one
        let mut b = TextBuf::new();
        for u in [0xD83D, 0xDE00, 0xD83D, 0x78, 0xDE00] {
            b.push_unit(u);
        }
        let t = b.finish().unwrap();
        assert_eq!(t.utf16().collect::<Vec<_>>(), [0xD83D, 0xDE00, 0xD83D, 0x78, 0xDE00]);
        assert_eq!((t.as_str(), t.len_utf16()), ("😀?x?", 5));
    }
}
