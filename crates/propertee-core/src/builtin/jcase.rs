//! Java's `String.toUpperCase()` / `toLowerCase()` (`UPPERCASE` / `LOWERCASE`, ROOT-like locales).
//!
//! Characters map as the standard library maps them (`char::to_uppercase` / `to_lowercase`, which
//! `str::to_uppercase` / `to_lowercase` apply too), which is Java's mapping but for the Unicode
//! version (documented deviation), and a capital sigma by Java's own rule (below). As in Java, a
//! string in which no character changes comes back as the argument itself. Finding that out is
//! cheap: for each 256-code-point block of the Basic Multilingual Plane, a table built from those
//! same mappings the first time the block is met says what each of its characters maps to, or that
//! none of them changes (Hangul, CJK, kana and most other scripts without case), so a run of such
//! characters costs one comparison per character. The mapping does not depend on a locale: the
//! jar's follows the JVM's default locale, so under a Turkish, Azeri or Lithuanian one it differs
//! (dotted and dotless `i`; documented deviation).
//!
//! Java lowers `Σ` to `ς` when, within the closest word boundaries containing it, a cased
//! character precedes it and none follows it (Java `ConditionalSpecialCasing`'s `FINAL_CASED`
//! condition, `isFinalCased`), which is not Unicode's `Final_Sigma`. Its word boundaries are those
//! of `BreakIterator.getWordInstance()` — the JDK's legacy rule-based iterator (`sun.text.
//! RuleBasedBreakIterator` over the `WordBreakRules` of `sun.text.resources.BreakIteratorRules`)
//! — and "cased" is `ConditionalSpecialCasing.isCased` (`Lu`/`Ll`/`Lt` plus a fixed list). So
//! `ΑΣ-Β`, `ΑΣ_Β` and `ΑΣ1Β` keep `σ` (one word: `-`/`_` join words, digits join a word to the
//! next), `Α:Σ` and `ⓐΣ` too (`:` and `ⓐ` are words of their own), and `ʰΣ` gets `ς`, where
//! Unicode's rule (Rust's `str::to_lowercase`) decides the other way in each case.
//!
//! Ported here: the word rules as one longest-match automaton (Java `handleNext`: at least one
//! character per word, format characters transparent), the boundaries found from the start of the
//! string — and Java's `isBoundary`, which syncs backwards and so reports the end of a
//! supplementary character not at the start as a boundary — and the character classes the rules
//! use, from a run table generated from JDK 25 (Unicode 16). Every other character lowers exactly as
//! in `str::to_lowercase` (Java's `İ` → `i̇` included).
//!
//! An unpaired surrogate maps to itself, as in Java; the text around it maps as above, and the
//! word boundaries of the final-sigma rule are found in the text as it prints, the surrogate a `?`
//! (no cased character, a word of its own).
//!
//! A character maps to three UTF-16 units at most (`ΐ` uppercased is `Ϊ́`): the units of a
//! result that could pass [`MAX_UNITS`] are counted first, and one that would is an error before
//! it is made.

use crate::error::TeeError;
use crate::value::text::{fits, Piece, TextBuf, MAX_UNITS};
use crate::value::{Str, Text};
use std::sync::OnceLock;

/// Java `String.toUpperCase()`: `t` itself when no character changes.
pub(crate) fn uppercase(t: &Text) -> Result<Text, TeeError> {
    if t.len_utf16() > MAX_UNITS / 3 {
        fits(mapped_units(t, |c| c.to_uppercase().map(char::len_utf16).sum()))?;
    }
    if t.has_unpaired_surrogate() {
        return by_runs(t, uppercase);
    }
    Ok(convert::<true>(t))
}

/// Java `String.toLowerCase()` (the final-sigma rule included): `t` itself when no character
/// changes.
pub(crate) fn lowercase(t: &Text) -> Result<Text, TeeError> {
    if t.len_utf16() > MAX_UNITS / 3 {
        fits(mapped_units(t, |c| c.to_lowercase().map(char::len_utf16).sum()))?;
    }
    if t.has_unpaired_surrogate() {
        if t.contains('\u{3A3}') {
            return lowercase_with_sigma_around_halves(t);
        }
        return by_runs(t, lowercase);
    }
    if !t.is_ascii() && t.contains('\u{3A3}') {
        return Ok(Text::from(lowercase_with_sigma(t)));
    }
    Ok(convert::<false>(t))
}

/// The UTF-16 units of `t` with each character mapped to `units(c)` units (a capital sigma lowers
/// to one either way) and each unpaired surrogate kept.
fn mapped_units(t: &Text, units: fn(char) -> usize) -> usize {
    t.pieces()
        .map(|piece| match piece {
            Piece::Str(s) => s.chars().map(units).sum(),
            Piece::Unpaired(_) => 1,
        })
        .sum()
}

/// `map` applied to each run of ordinary text of a string holding unpaired surrogates, which stay
/// as they are.
fn by_runs(t: &Text, map: fn(&Text) -> Result<Text, TeeError>) -> Result<Text, TeeError> {
    let mut out = TextBuf::with_capacity(t.len());
    for piece in t.pieces() {
        match piece {
            Piece::Str(s) => out.push_text(&map(&Text::from(s))?),
            Piece::Unpaired(u) => out.push_unit(u),
        }
    }
    out.finish()
}

/// [`lowercase_with_sigma`] of a string holding unpaired surrogates, which stay as they are: the
/// rule reads the text as it prints (each surrogate a `?`, one character there too).
fn lowercase_with_sigma_around_halves(t: &Text) -> Result<Text, TeeError> {
    let words = Words::new(t.as_str());
    let mut out = TextBuf::with_capacity(t.len());
    let mut k = 0; // the character's index in the text as it prints
    for piece in t.pieces() {
        match piece {
            Piece::Str(s) => {
                for c in s.chars() {
                    if c == '\u{3A3}' {
                        out.push(if words.is_final_cased(k) { '\u{3C2}' } else { '\u{3C3}' });
                    } else {
                        c.to_lowercase().for_each(|l| out.push(l));
                    }
                    k += 1;
                }
            }
            Piece::Unpaired(u) => {
                out.push_unit(u);
                k += 1;
            }
        }
    }
    out.finish()
}

/// [`lowercase`] of text with a capital sigma in it, which Java's rule decides.
fn lowercase_with_sigma(s: &str) -> String {
    let words = Words::new(s);
    let mut out = String::with_capacity(s.len());
    for (k, c) in s.chars().enumerate() {
        if c == '\u{3A3}' {
            out.push(if words.is_final_cased(k) { '\u{3C2}' } else { '\u{3C3}' });
        } else {
            out.extend(c.to_lowercase());
        }
    }
    out
}

// ---- case mappings ---------------------------------------------------------------------------------

/// `t` with every character mapped to upper case (`UPPER`) or lower case; `t` itself when none
/// changes.
fn convert<const UPPER: bool>(t: &Text) -> Text {
    let s = t.as_str();
    let b = s.as_bytes();
    let mut map = Mapper::<UPPER>::new();
    // the first character that changes
    let mut at = 0;
    loop {
        let Some(&lead) = b.get(at) else {
            return t.clone();
        };
        if lead < 0x80 {
            if ascii::<UPPER>(lead) != lead {
                break;
            }
            at += 1;
        } else {
            let (cp, width) = decode(b, at);
            if map.code(cp) != cp {
                break;
            }
            at += width;
        }
    }
    if t.is_ascii() {
        let mut out = s.to_string();
        if UPPER {
            out[at..].make_ascii_uppercase();
        } else {
            out[at..].make_ascii_lowercase();
        }
        return Text::counted(Str::from(out), s.len(), false);
    }
    let mut out = String::with_capacity(s.len());
    out.push_str(&s[..at]);
    let mut i = at;
    while let Some(&lead) = b.get(i) {
        if lead < 0x80 {
            out.push(char::from(ascii::<UPPER>(lead)));
            i += 1;
            continue;
        }
        let (cp, width) = decode(b, i);
        let to = map.code(cp);
        if to == cp {
            out.push_str(&s[i..i + width]);
        } else if let Some(c) = char::from_u32(to) {
            out.push(c);
        } else if let Some(c) = char::from_u32(cp) {
            if UPPER {
                out.extend(c.to_uppercase());
            } else {
                out.extend(c.to_lowercase());
            }
        }
        i += width;
    }
    Text::from(out)
}

/// An ASCII byte in upper or lower case.
#[inline(always)]
fn ascii<const UPPER: bool>(b: u8) -> u8 {
    if UPPER {
        b.to_ascii_uppercase()
    } else {
        b.to_ascii_lowercase()
    }
}

/// The code point starting at byte `i` of valid UTF-8, and its length in bytes (a hand-written
/// decoder: faster here than `char_indices`).
#[inline(always)]
fn decode(b: &[u8], i: usize) -> (u32, usize) {
    let lead = u32::from(b[i]);
    let cont = |k: usize| u32::from(b[i + k]) & 0x3F;
    if lead < 0x80 {
        (lead, 1)
    } else if lead < 0xE0 {
        ((lead & 0x1F) << 6 | cont(1), 2)
    } else if lead < 0xF0 {
        ((lead & 0x0F) << 12 | cont(1) << 6 | cont(2), 3)
    } else {
        ((lead & 0x07) << 18 | cont(1) << 12 | cont(2) << 6 | cont(3), 4)
    }
}

/// What a character of the block maps to ([`MULTI`]: more than one character); `None` when no
/// character of the block changes.
type Block = Option<Box<[u32; 256]>>;

/// A mapping to more than one character (not a character itself).
const MULTI: u32 = u32::MAX;

static UPPER_BLOCKS: [OnceLock<Block>; 256] = [const { OnceLock::new() }; 256];
static LOWER_BLOCKS: [OnceLock<Block>; 256] = [const { OnceLock::new() }; 256];

/// The case mapping of one conversion: the table of the block last looked at, and the blocks
/// met so far in which nothing changes, at hand.
struct Mapper<const UPPER: bool> {
    /// The block `table` belongs to (`u32::MAX`: none yet).
    block: u32,
    table: Option<&'static [u32; 256]>,
    /// One bit per block met in which nothing changes (Hangul text changes blocks constantly).
    caseless: [u64; 4],
}

impl<const UPPER: bool> Mapper<UPPER> {
    fn new() -> Mapper<UPPER> {
        Mapper { block: u32::MAX, table: None, caseless: [0; 4] }
    }

    /// What code point `cp` maps to: itself, another one, or [`MULTI`] (`ß` → `SS`).
    #[inline(always)]
    fn code(&mut self, cp: u32) -> u32 {
        if cp < 0x80 {
            return u32::from(ascii::<UPPER>(cp as u8));
        }
        let b = cp >> 8;
        if b == self.block {
            return match self.table {
                None => cp,
                Some(t) => t[(cp & 0xFF) as usize],
            };
        }
        if b < 256 && self.caseless[(b >> 6) as usize] & 1 << (b & 63) != 0 {
            return cp;
        }
        self.code_elsewhere(cp)
    }

    /// [`Mapper::code`] for a code point outside the blocks at hand.
    #[inline(never)]
    fn code_elsewhere(&mut self, cp: u32) -> u32 {
        if cp > 0xFFFF {
            return char::from_u32(cp).and_then(|c| std_single(c, UPPER)).map_or(MULTI, u32::from);
        }
        let b = cp >> 8;
        self.block = b;
        self.table = block(UPPER, b);
        match self.table {
            None => {
                self.caseless[(b >> 6) as usize] |= 1 << (b & 63);
                cp
            }
            Some(t) => t[(cp & 0xFF) as usize],
        }
    }
}

/// The table of block `b` (`None`: nothing in it changes), built on first use.
fn block(upper: bool, b: u32) -> Option<&'static [u32; 256]> {
    let blocks = if upper { &UPPER_BLOCKS } else { &LOWER_BLOCKS };
    blocks[b as usize]
        .get_or_init(|| {
            let mut table = Box::new([0; 256]);
            let mut changes = false;
            for (i, slot) in (0..).zip(table.iter_mut()) {
                let cp = b << 8 | i;
                // a surrogate code point is no character, so it is never looked up
                *slot = char::from_u32(cp).map_or(cp, |c| std_single(c, upper).map_or(MULTI, u32::from));
                changes |= *slot != cp;
            }
            changes.then_some(table)
        })
        .as_deref()
}

/// The standard library's mapping of `c`, when it is one character.
fn std_single(c: char, upper: bool) -> Option<char> {
    fn one(mut m: impl ExactSizeIterator<Item = char>) -> Option<char> {
        if m.len() == 1 {
            m.next()
        } else {
            None
        }
    }
    if upper {
        one(c.to_uppercase())
    } else {
        one(c.to_lowercase())
    }
}

/// A string as Java's word iterator sees it: positions are UTF-16 offsets, as in Java.
struct Words {
    flags: Vec<u32>,
    /// The UTF-16 offset of each character, and the length at the end.
    units: Vec<usize>,
    /// The boundaries a forward pass from the start finds (UTF-16 offsets, ascending).
    bounds: Vec<usize>,
}

impl Words {
    fn new(s: &str) -> Words {
        let flags: Vec<u32> = s.chars().map(flags).collect();
        let mut units = Vec::with_capacity(flags.len() + 1);
        let mut at = 0;
        for c in s.chars() {
            units.push(at);
            at += c.len_utf16();
        }
        units.push(at);
        let mut bounds = vec![0];
        let mut k = 0;
        while k < flags.len() {
            k = next_boundary(&flags, k);
            bounds.push(units[k]);
        }
        Words { flags, units, bounds }
    }

    /// Java `handleNext` from the (character-aligned) offset `at`.
    fn next_from(&self, at: usize) -> usize {
        match self.units.binary_search(&at) {
            Ok(k) => self.units[next_boundary(&self.flags, k).min(self.flags.len())],
            Err(_) => at + 1, // mid-pair: a lone surrogate matches no rule
        }
    }

    /// Java `RuleBasedBreakIterator.following(offset)` with its `cachedLastKnownBreak`. From the
    /// cache it walks forward; otherwise `handlePrevious` backs up to a safe position — a true
    /// boundary, except between the two halves of a supplementary character not at the start,
    /// where it stops at once, so the character's end is reported as a boundary.
    fn following(&self, offset: usize, cache: &mut Option<usize>) -> usize {
        let r = if offset == 0 {
            self.next_from(0)
        } else {
            match *cache {
                Some(mut r) if r < offset => {
                    while r <= offset {
                        r = self.next_from(r);
                    }
                    r
                }
                _ if offset >= 2 && self.units.binary_search(&offset).is_err() => offset + 1,
                _ => {
                    let i = self.bounds.partition_point(|&b| b <= offset);
                    self.bounds.get(i).copied().unwrap_or(offset + 1)
                }
            }
        };
        *cache = Some(r);
        r
    }

    /// Java `isBoundary(offset)` = `following(offset - 1) == offset`, at character `k`.
    fn is_boundary(&self, k: usize, cache: &mut Option<usize>) -> bool {
        k == 0 || self.following(self.units[k] - 1, cache) == self.units[k]
    }

    fn cased(&self, k: usize) -> bool {
        self.flags[k] & CASED != 0
    }

    /// Java `ConditionalSpecialCasing.isFinalCased` for the sigma at character `k`: scan back to
    /// the word boundary for a cased character, then forward for none (one fresh iterator).
    fn is_final_cased(&self, k: usize) -> bool {
        let mut cache = None;
        let mut i = k;
        loop {
            if self.is_boundary(i, &mut cache) {
                return false;
            }
            if self.cased(i - 1) {
                break;
            }
            i -= 1;
        }
        let mut j = k + 1;
        while j < self.flags.len() && !self.is_boundary(j, &mut cache) {
            if self.cased(j) {
                return false;
            }
            j += 1;
        }
        true
    }
}

// ---- character classes (the sets the word rules name) ---------------------------------------------

/// `<enclosing>` = `[:Mn::Me:]`.
const ENC: u32 = 1 << 0;
/// `<letter-base>` = `[:L::Mc:]` minus the kanji, katakana, hiragana and CJK diacritics below.
const LET: u32 = 1 << 1;
/// `<digit-base>` = `[:N:]`.
const DGT: u32 = 1 << 2;
const KANJI: u32 = 1 << 3;
const KATA: u32 = 1 << 4;
const HIRA: u32 = 1 << 5;
const CJKD: u32 = 1 << 6;
const DANDA: u32 = 1 << 7;
/// `<mid-word>` = `[:Pd::Pc:­‧"'.]`.
const MW: u32 = 1 << 8;
/// `<mid-num>` = `["',٫.]`.
const MN: u32 = 1 << 9;
/// `<pre-num>` = `[:Sc:#.]` minus `¢`.
const PRE: u32 = 1 << 10;
/// `<post-num>` = `[%&¢٪‰‱]`.
const POST: u32 = 1 << 11;
/// `<ls>` = `[\n\u000c  ]`.
const LS: u32 = 1 << 12;
/// `<ws-base>` = `[:Zs:\t]`.
const WS: u32 = 1 << 13;
const CR: u32 = 1 << 14;
/// `<base>`: anything but `<enclosing>` and `[:Cc::Cf::Zl::Zp:]`.
const BASE: u32 = 1 << 15;
/// `<ignore>` = `[:Cf:]` (but U+00AD, which `<mid-word>` names): skipped by the iterator.
const IGNORE: u32 = 1 << 16;
/// `ConditionalSpecialCasing.isCased`.
const CASED: u32 = 1 << 17;
/// U+FFFF, Java's `CharacterIterator.DONE`: `handleNext` stops in front of it, and a word starting
/// there is that one character.
const DONE: u32 = 1 << 18;

fn flags(c: char) -> u32 {
    let cp = c as u32;
    let v = RUNS[RUNS.partition_point(|&r| r >> 5 <= cp).saturating_sub(1)] & 0x1f;
    let mut f = if v & 1 != 0 { CASED } else { 0 };
    // the table's classes: 0 other, 1 Cf, 2 Mn/Me, 3 L/Mc, 4 N, 5 Zs, 6 Pd/Pc, 7 Sc, 8 Cc/Zl/Zp
    match v >> 1 {
        1 if cp != 0xad => f |= IGNORE,
        1 => {}
        2 => f |= ENC,
        3 => f |= LET | BASE,
        4 => f |= DGT | BASE,
        5 => f |= WS | BASE,
        6 => f |= MW | BASE,
        7 => f |= if cp == 0xa2 { BASE } else { PRE | BASE },
        8 => {}
        _ => f |= BASE,
    }
    match cp {
        0x3005 | 0x4e00..=0x9fa5 | 0xf900..=0xfa2d => f = (f & !LET) | KANJI,
        0x30a1..=0x30fa | 0x30fd | 0x30fe => f = (f & !LET) | KATA,
        0x3041..=0x3094 | 0x309d | 0x309e => f = (f & !LET) | HIRA,
        0x3099..=0x309c | 0x30fb | 0x30fc => f = (f & !LET) | CJKD,
        0x964 | 0x965 => f |= DANDA,
        0x2e => f |= MW | MN | PRE,  // .
        0x22 | 0x27 => f |= MW | MN, // " '
        0xad | 0x2027 => f |= MW,
        0x2c | 0x66b => f |= MN, // ,
        0x23 => f |= PRE,        // #
        0x25 | 0x26 | 0xa2 | 0x66a | 0x2030 | 0x2031 => f |= POST,
        0x0a | 0x0c | 0x2028 | 0x2029 => f |= LS,
        0x09 => f |= WS,
        0x0d => f |= CR,
        0xffff => f |= DONE,
        _ => {}
    }
    f
}

// ---- the word rules as one automaton ----------------------------------------------------------------
//
// Java `WordBreakRules` (`{x}` optional, `*` repeat):
//   R1 `.`                                         any one character
//   R2 `{<word>}(<number><word>)*{<number>{<post-num>}}`
//   R3 `<pre-num>(<number><word>)*{<number>{<post-num>}}`
//   R4 `<ws>*{\r}{<ls>}`
//   R5 `[<kata><cjk-diacrit>]*`  R6 `[<hira><cjk-diacrit>]*`  R7 `<kanji>*`
//   R8 `<base><enclosing><enclosing>*`
// with <word> = `<let><let>*(<mid-word><let><let>*)*{<danda>}`, <number> = `<dgt><dgt>*(<mid-num>
// <dgt><dgt>*)*`, <let> = `<letter-base><enclosing>*`, <dgt> = `<digit-base><enclosing>*`, <ws> =
// `<ws-base><enclosing>*`. NFA states, one bit each:

const ANY0: u32 = 1 << 0; // R1 start
const ANY1: u32 = 1 << 1; // R1 done
const S0: u32 = 1 << 2; // R2 start
const W_LET: u32 = 1 << 3; // in a word, after a letter
const W_MID: u32 = 1 << 4; // in a word, after a mid-word character
const W_DANDA: u32 = 1 << 5; // a word ended (danda) — also R3 after its pre-num
const N_DGT: u32 = 1 << 6; // in a number, after a digit
const N_MID: u32 = 1 << 7; // in a number, after a mid-num character
const N_POST: u32 = 1 << 8; // after the post-num
const T0: u32 = 1 << 9; // R3 start
const U0: u32 = 1 << 10; // R4 start
const U_WS: u32 = 1 << 11;
const U_CR: u32 = 1 << 12;
const U_LS: u32 = 1 << 13;
const KATA0: u32 = 1 << 14; // R5
const KATA1: u32 = 1 << 15;
const HIRA0: u32 = 1 << 16; // R6
const HIRA1: u32 = 1 << 17;
const KANJI0: u32 = 1 << 18; // R7
const KANJI1: u32 = 1 << 19;
const X0: u32 = 1 << 20; // R8 start
const X_BASE: u32 = 1 << 21;
const X_ENC: u32 = 1 << 22;

const START: u32 = ANY0 | S0 | T0 | U0 | KATA0 | HIRA0 | KANJI0 | X0;
/// The states where a rule has matched (the empty matches of R2 and R4–R7 make the start one).
const ACCEPT: u32 =
    ANY1 | S0 | W_LET | W_DANDA | N_DGT | N_POST | U0 | U_WS | U_CR | U_LS | KATA0 | KATA1 | HIRA0 | HIRA1 | KANJI0 | KANJI1 | X_ENC;

fn step(states: u32, f: u32) -> u32 {
    let on = |state: u32, class: u32, to: u32| if states & state != 0 && f & class != 0 { to } else { 0 };
    let any = if states & ANY0 != 0 { ANY1 } else { 0 }; // `.`: any character
    any | on(S0, LET, W_LET)
        | on(S0, DGT, N_DGT)
        | on(W_LET, ENC | LET, W_LET)
        | on(W_LET, MW, W_MID)
        | on(W_LET, DANDA, W_DANDA)
        | on(W_LET, DGT, N_DGT)
        | on(W_MID, LET, W_LET)
        | on(W_DANDA, DGT, N_DGT)
        | on(N_DGT, ENC | DGT, N_DGT)
        | on(N_DGT, MN, N_MID)
        | on(N_DGT, LET, W_LET)
        | on(N_DGT, POST, N_POST)
        | on(N_MID, DGT, N_DGT)
        | on(T0, PRE, W_DANDA)
        | on(U0, WS, U_WS)
        | on(U0, CR, U_CR)
        | on(U0, LS, U_LS)
        | on(U_WS, ENC | WS, U_WS)
        | on(U_WS, CR, U_CR)
        | on(U_WS, LS, U_LS)
        | on(U_CR, LS, U_LS)
        | on(KATA0 | KATA1, KATA | CJKD, KATA1)
        | on(HIRA0 | HIRA1, HIRA | CJKD, HIRA1)
        | on(KANJI0 | KANJI1, KANJI, KANJI1)
        | on(X0, BASE, X_BASE)
        | on(X_BASE | X_ENC, ENC, X_ENC)
}

/// Java `RuleBasedBreakIterator.handleNext` from the boundary `start`: the end of the longest
/// match (at least one character); an ignored character keeps the state, and is part of the word
/// when it comes while the state accepts.
fn next_boundary(flags: &[u32], start: usize) -> usize {
    let mut result = start + 1;
    let mut states = START;
    for (i, &f) in flags.iter().enumerate().skip(start) {
        if states == 0 || f & DONE != 0 {
            break;
        }
        if f & IGNORE == 0 {
            states = step(states, f);
        }
        if states & ACCEPT != 0 {
            result = i + 1;
        }
    }
    result
}

/// `(first code point << 5) | (class << 1) | cased` for each run of code points with the same
/// class (as in [`flags`]) and `isCased`. Generated from JDK 25.0.3 by classifying every code point
/// by how `BreakIterator.getWordInstance()` treats it: that is its `Character.getType` class except
/// for 1580 unassigned code points in the CJK planes, which it treats as letters, and the last code
/// point of each supplementary `Cf` range (U+110BD, U+110CD, U+1343F, U+1BCA3, U+1D17A, U+E0001,
/// U+E007F), which it does not skip.
#[rustfmt::skip]
const RUNS: &[u32] = &[
    16, 1034, 1056, 1166, 1184, 1452, 1472, 1544, 1856, 2087, 2912, 3052, 3072, 3111, 3936, 4080, 5130,
    5152, 5198, 5312, 5446, 5472, 5538, 5568, 5704, 5760, 5799, 5824, 5928, 5958, 5984, 6024, 6112,
    6151, 6880, 6919, 7904, 7943, 14182, 14215, 14342, 14471, 21126, 21159, 22310, 22535, 22592,
    22726, 23104, 23559, 23712, 23942, 23968, 24006, 24032, 24580, 26789, 26820, 28167, 28294,
    28320, 28359, 28416, 28487, 28608, 28647, 28672, 28871, 28896, 28935, 29024, 29063, 29088,
    29127, 29760, 29799, 32448, 32487, 36928, 36964, 37191, 42496, 42535, 43744, 43814, 43840,
    44039, 45344, 45388, 45408, 45550, 45568, 45604, 47052, 47076, 47104, 47140, 47200, 47236,
    47296, 47332, 47360, 47622, 48480, 48614, 48736, 49154, 49344, 49518, 49536, 49668, 50016,
    50050, 50080, 50182, 51556, 52232, 52544, 52678, 52740, 52774, 55936, 55974, 56004, 56226,
    56256, 56292, 56486, 56548, 56608, 56644, 56774, 56840, 57158, 57248, 57318, 57344, 57826,
    57862, 57892, 57926, 58884, 59744, 59814, 62660, 63014, 63040, 63496, 63814, 64868, 65158,
    65216, 65350, 65376, 65444, 65486, 65542, 66244, 66374, 66404, 66694, 66724, 66822, 66852,
    67008, 67590, 68388, 68480, 68614, 68960, 69126, 69888, 69926, 70112, 70146, 70208, 70372,
    70662, 72004, 72770, 72804, 73830, 75588, 75622, 75652, 75686, 75812, 76070, 76196, 76230,
    76324, 76550, 76868, 76928, 77000, 77312, 77350, 77860, 77894, 77952, 77990, 78240, 78310,
    78368, 78438, 79136, 79174, 79392, 79430, 79456, 79558, 79680, 79748, 79782, 79908, 80032,
    80102, 80160, 80230, 80292, 80326, 80352, 80614, 80640, 80774, 80832, 80870, 80964, 81024,
    81096, 81414, 81486, 81544, 81728, 81774, 81798, 81824, 81860, 81888, 81956, 82022, 82048,
    82086, 82272, 82406, 82464, 82534, 83232, 83270, 83488, 83526, 83584, 83622, 83680, 83718,
    83776, 83844, 83872, 83910, 84004, 84064, 84196, 84256, 84324, 84416, 84516, 84544, 84774,
    84896, 84934, 84960, 85192, 85508, 85574, 85668, 85696, 86052, 86118, 86144, 86182, 86464,
    86502, 86592, 86630, 87328, 87366, 87584, 87622, 87680, 87718, 87872, 87940, 87974, 88100,
    88256, 88292, 88358, 88384, 88422, 88484, 88512, 88582, 88608, 89094, 89156, 89216, 89288,
    89600, 89646, 89664, 89894, 89924, 90112, 90148, 90182, 90240, 90278, 90528, 90598, 90656,
    90726, 91424, 91462, 91680, 91718, 91776, 91814, 91968, 92036, 92070, 92132, 92166, 92196,
    92320, 92390, 92448, 92518, 92580, 92608, 92836, 92902, 92928, 93062, 93120, 93158, 93252,
    93312, 93384, 93696, 93734, 93768, 93952, 94276, 94310, 94336, 94374, 94560, 94662, 94752,
    94790, 94912, 95014, 95072, 95110, 95136, 95174, 95232, 95334, 95392, 95494, 95584, 95686,
    96064, 96198, 96260, 96294, 96352, 96454, 96544, 96582, 96676, 96704, 96774, 96800, 96998,
    97024, 97480, 97888, 98094, 98112, 98308, 98342, 98436, 98470, 98720, 98758, 98848, 98886,
    99616, 99654, 100160, 100228, 100262, 100292, 100390, 100512, 100548, 100640, 100676, 100800,
    101028, 101088, 101126, 101216, 101286, 101312, 101382, 101444, 101504, 101576, 101888, 102152,
    102368, 102406, 102436, 102470, 102528, 102566, 102816, 102854, 102944, 102982, 103712, 103750,
    104064, 104102, 104256, 104324, 104358, 104420, 104454, 104608, 104644, 104678, 104736, 104774,
    104836, 104896, 105126, 105184, 105382, 105440, 105478, 105540, 105600, 105672, 105984, 106022,
    106112, 106500, 106566, 106912, 106950, 107040, 107078, 108388, 108454, 108580, 108704, 108742,
    108832, 108870, 108964, 108998, 109024, 109190, 109320, 109542, 109636, 109696, 109768, 110368,
    110406, 110592, 110628, 110662, 110720, 110758, 111328, 111430, 112192, 112230, 112512, 112550,
    112576, 112646, 112864, 112964, 112992, 113126, 113220, 113312, 113348, 113376, 113414, 113664,
    113864, 114176, 114246, 114304, 114726, 116260, 116294, 116356, 116576, 116718, 116742, 116964,
    117216, 117256, 117568, 118822, 118880, 118918, 118944, 118982, 119136, 119174, 119936, 119974,
    120000, 120038, 120356, 120390, 120452, 120742, 120768, 120838, 120992, 121030, 121056, 121092,
    121312, 121352, 121664, 121734, 121856, 122886, 122912, 123652, 123712, 123912, 124544, 124580,
    124608, 124644, 124672, 124708, 124736, 124870, 125184, 125222, 126368, 126500, 126950, 126980,
    127136, 127172, 127238, 127396, 127744, 127780, 128928, 129220, 129248, 131078, 132516, 132646,
    132676, 132870, 132900, 132966, 133028, 133094, 133128, 133440, 133638, 133892, 133958, 134084,
    134182, 134692, 134822, 135236, 135270, 135332, 135398, 135588, 135622, 135688, 136006, 136100,
    136128, 136199, 137408, 137447, 137472, 137639, 137664, 137735, 139104, 139142, 139175, 139270,
    149792, 149830, 149952, 150022, 150240, 150278, 150304, 150342, 150464, 150534, 151840, 151878,
    152000, 152070, 153120, 153158, 153280, 153350, 153568, 153606, 153632, 153670, 153792, 153862,
    154336, 154374, 156192, 156230, 156352, 156422, 158560, 158628, 158720, 159016, 159648, 159750,
    160256, 160775, 163520, 163591, 163776, 163852, 163878, 183712, 183782, 184330, 184358, 185184,
    185350, 187744, 187848, 187942, 188192, 188422, 188996, 189094, 189120, 189414, 190020, 190086,
    190112, 190470, 191044, 191104, 191494, 191904, 191942, 192032, 192068, 192128, 192518, 194180,
    194246, 194276, 194502, 194756, 194790, 194852, 195200, 195302, 195328, 195438, 195462, 195492,
    195520, 195592, 195904, 196104, 196416, 196812, 196832, 196964, 197058, 197092, 197128, 197440,
    197638, 200480, 200710, 200868, 200934, 202020, 202054, 202080, 202246, 204480, 204806, 205792,
    205828, 205926, 206052, 206118, 206208, 206342, 206404, 206438, 206628, 206720, 207048, 207366,
    208320, 208390, 208544, 208902, 210304, 210438, 211264, 211464, 211808, 212998, 213732, 213798,
    213860, 213888, 214022, 215748, 215782, 215812, 216032, 216068, 216102, 216132, 216166, 216228,
    216486, 216676, 216992, 217060, 217096, 217408, 217608, 217920, 218342, 218368, 218628, 219616,
    221188, 221318, 222852, 222886, 222916, 223078, 223108, 223142, 223300, 223334, 223648, 223752,
    224064, 224612, 224896, 225284, 225350, 226372, 226502, 226564, 226630, 226660, 226758, 226824,
    227142, 228548, 228582, 228612, 228678, 228772, 228806, 228836, 228934, 228992, 229382, 230788,
    231046, 231108, 231168, 231432, 231744, 231846, 231944, 232262, 233408, 233479, 233824, 233991,
    235360, 235431, 235520, 236036, 236128, 236164, 236582, 236612, 236838, 236964, 236998, 237188,
    237222, 237316, 237382, 237408, 237575, 240710, 240999, 241414, 241447, 242534, 243716, 245767,
    254656, 254727, 254912, 254983, 256192, 256263, 256448, 256519, 256768, 256807, 256832, 256871,
    256896, 256935, 256960, 256999, 257984, 258055, 259744, 259783, 260000, 260039, 260064, 260167,
    260256, 260295, 260512, 260615, 260736, 260807, 260992, 261127, 261536, 261703, 261792, 261831,
    262048, 262154, 262498, 262668, 262848, 263440, 263490, 263658, 263680, 264172, 264224, 264844,
    264864, 265194, 265218, 265376, 265410, 265736, 265766, 265792, 265864, 266048, 266214, 266248,
    266560, 266758, 267168, 267278, 268320, 268804, 269856, 270407, 270432, 270567, 270592, 270663,
    270976, 271015, 271040, 271143, 271296, 271495, 271520, 271559, 271584, 271623, 271648, 271687,
    271808, 271847, 272038, 272167, 272192, 272263, 272384, 272551, 272704, 272839, 272864, 272904,
    273417, 274440, 274535, 274600, 274752, 297992, 299904, 300737, 302408, 303104, 323272, 324224,
    360455, 364422, 364487, 367776, 367975, 368100, 368199, 368256, 368552, 368576, 368647, 369856,
    369895, 369920, 370087, 370112, 370182, 371968, 372198, 372224, 372708, 372742, 373472, 373766,
    373984, 374022, 374240, 374278, 374496, 374534, 374752, 374790, 375008, 375046, 375264, 375302,
    375520, 375558, 375776, 375812, 376832, 377580, 377600, 377676, 377696, 378342, 378368, 378700,
    378752, 378892, 378912, 379820, 379840, 393226, 393248, 393382, 393448, 393472, 394124, 394144,
    394280, 394564, 394694, 394764, 394790, 394944, 395016, 395110, 395168, 395302, 398048, 398116,
    398176, 398246, 398348, 398374, 401248, 401286, 401408, 401574, 402944, 402982, 405984, 406088,
    406208, 406534, 407552, 409094, 409600, 410632, 410944, 411912, 412160, 412200, 412672, 413704,
    414016, 415272, 415744, 425990, 636928, 638982, 1348000, 1350150, 1351616, 1351686, 1360288,
    1360390, 1360904, 1361222, 1361280, 1361927, 1363398, 1363428, 1363552, 1363588, 1363904,
    1363942, 1363975, 1364870, 1364932, 1364998, 1367240, 1367556, 1367616, 1368806, 1369088,
    1369159, 1371654, 1371687, 1372422, 1372448, 1372519, 1372646, 1372679, 1374656, 1374727,
    1374784, 1374823, 1374848, 1374887, 1375136, 1375814, 1375911, 1375974, 1376071, 1376102,
    1376324, 1376358, 1376452, 1376486, 1376612, 1376646, 1377444, 1377510, 1377536, 1377668,
    1377696, 1377800, 1377984, 1378062, 1378080, 1378310, 1379968, 1380358, 1382532, 1382592,
    1382920, 1383232, 1383428, 1384006, 1384192, 1384294, 1384320, 1384358, 1384420, 1384456,
    1384774, 1385668, 1385920, 1385990, 1386724, 1387078, 1387136, 1387526, 1388448, 1388548,
    1388646, 1390180, 1390214, 1390276, 1390406, 1390468, 1390534, 1390624, 1391078, 1391112,
    1391424, 1391622, 1391780, 1391814, 1392136, 1392454, 1392608, 1392646, 1393956, 1394150,
    1394212, 1394278, 1394340, 1394400, 1394694, 1394788, 1394822, 1395076, 1395110, 1395136,
    1395208, 1395520, 1395718, 1396448, 1396550, 1396612, 1396646, 1398276, 1398310, 1398340,
    1398438, 1398500, 1398566, 1398724, 1398790, 1398820, 1398854, 1398880, 1399654, 1399744,
    1399814, 1400196, 1400262, 1400320, 1400390, 1400516, 1400544, 1400870, 1401056, 1401126,
    1401312, 1401382, 1401568, 1401862, 1402080, 1402118, 1402336, 1402375, 1403744, 1403782,
    1403911, 1404198, 1404224, 1404423, 1406982, 1408164, 1408198, 1408260, 1408294, 1408352,
    1408390, 1408420, 1408448, 1408520, 1408832, 1409030, 1766528, 1766918, 1767648, 1767782,
    1769344, 2039814, 2051520, 2051590, 2054976, 2056199, 2056416, 2056807, 2056960, 2057126,
    2057156, 2057190, 2057504, 2057542, 2057952, 2057990, 2058144, 2058182, 2058208, 2058246,
    2058304, 2058342, 2058400, 2058438, 2061888, 2062950, 2074560, 2075142, 2077184, 2077254,
    2078976, 2080262, 2080654, 2080672, 2080772, 2081280, 2081796, 2082304, 2082348, 2082464,
    2083244, 2083328, 2083596, 2083616, 2083948, 2083968, 2084142, 2084160, 2084358, 2084512,
    2084550, 2088864, 2088930, 2088960, 2089102, 2089120, 2089388, 2089408, 2089480, 2089792,
    2090023, 2090848, 2090988, 2091008, 2091047, 2091872, 2092230, 2095072, 2095174, 2095360,
    2095430, 2095616, 2095686, 2095872, 2095942, 2096032, 2096142, 2096192, 2096302, 2096352,
    2096930, 2097024, 2097136, 2097158, 2097536, 2097574, 2098400, 2098438, 2099040, 2099078,
    2099136, 2099174, 2099648, 2099718, 2100160, 2101254, 2105184, 2105576, 2107008, 2107400,
    2109216, 2109768, 2109824, 2113444, 2113472, 2117638, 2118560, 2118662, 2120224, 2120708,
    2120744, 2121600, 2121734, 2122760, 2122880, 2123174, 2123816, 2123846, 2124104, 2124128,
    2124294, 2125508, 2125664, 2125830, 2126784, 2126854, 2128000, 2128134, 2128384, 2128424,
    2128576, 2129927, 2132486, 2134976, 2135048, 2135360, 2135559, 2136704, 2136839, 2137984,
    2138118, 2139392, 2139654, 2141312, 2141703, 2142048, 2142087, 2142560, 2142599, 2142816,
    2142855, 2142912, 2142951, 2143296, 2143335, 2143808, 2143847, 2144064, 2144103, 2144160,
    2144262, 2145920, 2146310, 2156256, 2156550, 2157248, 2157574, 2157824, 2158598, 2158784,
    2158822, 2160160, 2160198, 2160480, 2162694, 2162880, 2162950, 2162976, 2163014, 2164416,
    2164454, 2164512, 2164614, 2164640, 2164710, 2165440, 2165512, 2165766, 2166496, 2166568,
    2166790, 2167776, 2168040, 2168320, 2169862, 2170464, 2170502, 2170560, 2170728, 2170886,
    2171592, 2171776, 2171910, 2172736, 2174982, 2176768, 2176904, 2176966, 2177032, 2177536,
    2177608, 2179078, 2179108, 2179200, 2179236, 2179296, 2179460, 2179590, 2179712, 2179750,
    2179840, 2179878, 2180800, 2180868, 2180960, 2181092, 2181128, 2181408, 2182150, 2183080,
    2183136, 2183174, 2184104, 2184192, 2185222, 2185472, 2185510, 2186404, 2186464, 2186600,
    2186752, 2187270, 2188992, 2189318, 2190016, 2190088, 2190342, 2190944, 2191112, 2191366,
    2191936, 2192680, 2192896, 2195462, 2197792, 2199559, 2201184, 2201607, 2203232, 2203464,
    2203654, 2204804, 2204928, 2205192, 2205504, 2205704, 2206022, 2206215, 2206912, 2207012,
    2207180, 2207206, 2207239, 2207936, 2214920, 2215904, 2215942, 2217280, 2217316, 2217388,
    2217408, 2217478, 2217536, 2218054, 2218144, 2219908, 2220038, 2220968, 2221286, 2221312,
    2221574, 2222276, 2222632, 2222752, 2223622, 2224196, 2224320, 2225670, 2226344, 2226560,
    2227206, 2227936, 2228230, 2228260, 2228294, 2230020, 2230496, 2230856, 2231812, 2231846,
    2231908, 2231974, 2232000, 2232292, 2232390, 2233956, 2234086, 2234148, 2234208, 2234288,
    2234304, 2234436, 2234464, 2234800, 2234816, 2234886, 2235680, 2235912, 2236224, 2236420,
    2236518, 2237668, 2237830, 2237860, 2238112, 2238152, 2238464, 2238598, 2238720, 2238982,
    2240100, 2240128, 2240198, 2240224, 2240516, 2240582, 2242244, 2242534, 2242720, 2242852,
    2242976, 2243014, 2243044, 2243080, 2243398, 2243424, 2243462, 2243488, 2243624, 2244256,
    2244614, 2245184, 2245222, 2246116, 2246214, 2246276, 2246310, 2246340, 2246400, 2246596,
    2246630, 2246692, 2246720, 2248710, 2248928, 2248966, 2248992, 2249030, 2249152, 2249190,
    2249664, 2249702, 2250016, 2250246, 2251748, 2251782, 2251876, 2252128, 2252296, 2252608,
    2252804, 2252870, 2252928, 2252966, 2253216, 2253286, 2253344, 2253414, 2254112, 2254150,
    2254368, 2254406, 2254464, 2254502, 2254656, 2254692, 2254758, 2254852, 2254886, 2255008,
    2255078, 2255136, 2255206, 2255296, 2255366, 2255392, 2255590, 2255616, 2255782, 2256000,
    2256068, 2256288, 2256388, 2256544, 2256902, 2257216, 2257254, 2257280, 2257350, 2257376,
    2257414, 2258624, 2258662, 2258788, 2258976, 2259014, 2259040, 2259110, 2259136, 2259174,
    2259296, 2259334, 2259396, 2259430, 2259460, 2259494, 2259524, 2259558, 2259584, 2260004,
    2260064, 2260998, 2262788, 2263046, 2263108, 2263206, 2263236, 2263270, 2263392, 2263560,
    2263872, 2264004, 2264038, 2264128, 2265094, 2266724, 2266918, 2266948, 2266982, 2267108,
    2267174, 2267204, 2267270, 2267328, 2267366, 2267392, 2267656, 2267968, 2273286, 2274884,
    2275008, 2275078, 2275204, 2275270, 2275300, 2275360, 2276102, 2276228, 2276288, 2277382,
    2279012, 2279270, 2279332, 2279366, 2279396, 2279456, 2279558, 2279584, 2279944, 2280256,
    2281478, 2282852, 2282886, 2282916, 2282950, 2283012, 2283206, 2283236, 2283270, 2283296,
    2283528, 2283840, 2284040, 2284672, 2285574, 2286432, 2286500, 2286534, 2286564, 2286598,
    2286660, 2286790, 2286820, 2286976, 2287112, 2287488, 2287622, 2287840, 2293766, 2295268,
    2295558, 2295588, 2295648, 2298887, 2300936, 2301536, 2301926, 2302176, 2302246, 2302272,
    2302342, 2302592, 2302630, 2302688, 2302726, 2303680, 2303718, 2303776, 2303844, 2303910,
    2303940, 2303974, 2304100, 2304128, 2304520, 2304832, 2307078, 2307328, 2307398, 2308740,
    2308864, 2308932, 2308998, 2309124, 2309158, 2309184, 2309222, 2309280, 2310150, 2310180,
    2310502, 2311780, 2311974, 2312036, 2312160, 2312420, 2312448, 2312710, 2312740, 2312934,
    2312996, 2313094, 2314564, 2314982, 2315012, 2315072, 2315174, 2315200, 2315782, 2318112,
    2324486, 2325536, 2326024, 2326336, 2326534, 2326816, 2326854, 2328068, 2328288, 2328324,
    2328518, 2328548, 2328582, 2328608, 2329096, 2330016, 2330182, 2331136, 2331204, 2331904,
    2331942, 2331972, 2332198, 2332228, 2332294, 2332324, 2332384, 2334726, 2334944, 2334982,
    2335040, 2335078, 2336292, 2336480, 2336580, 2336608, 2336644, 2336704, 2336740, 2336966,
    2336996, 2337024, 2337288, 2337600, 2337798, 2337984, 2338022, 2338080, 2338118, 2339296,
    2339332, 2339392, 2339430, 2339492, 2339526, 2339556, 2339590, 2339616, 2339848, 2340160,
    2350086, 2350692, 2350758, 2350816, 2351108, 2351174, 2351648, 2351686, 2352836, 2352992,
    2353094, 2353156, 2353190, 2353220, 2353248, 2353672, 2353988, 2354016, 2356742, 2356768,
    2357256, 2357920, 2358190, 2358304, 2359302, 2388800, 2392072, 2395616, 2396166, 2402432,
    2486790, 2489888, 2490374, 2524674, 2525168, 2525188, 2525222, 2525412, 2525888, 2526214,
    2654048, 2654214, 2672864, 2891782, 2892740, 2893126, 2893220, 2893320, 2893632, 2949126,
    2967328, 2967558, 2968544, 2968584, 2968896, 2969094, 2971616, 2971656, 2971968, 2972166,
    2973120, 2973188, 2973344, 2973702, 2975236, 2975456, 2975750, 2975872, 2976264, 2976576,
    2976616, 2976832, 2976870, 2977536, 2977702, 2978304, 2992134, 2993568, 2993672, 2993984,
    3000327, 3002376, 3003104, 3006470, 3008864, 3008996, 3009030, 3010816, 3011044, 3011174,
    3011584, 3013638, 3013696, 3013734, 3013764, 3013792, 3014150, 3014208, 3014662, 3211008,
    3211270, 3250880, 3252198, 3252512, 3538438, 3538560, 3538598, 3538816, 3538854, 3538912,
    3538950, 3548256, 3548742, 3548768, 3549702, 3549792, 3549862, 3549888, 3550342, 3550464,
    3550726, 3563392, 3637254, 3640672, 3640838, 3641248, 3641350, 3641632, 3641862, 3642176,
    3642276, 3642336, 3642370, 3642480, 3642496, 3776008, 3776320, 3792900, 3794368, 3794436,
    3795168, 3812518, 3812580, 3812672, 3812774, 3812962, 3813200, 3813220, 3813472, 3813540,
    3813760, 3814724, 3814848, 3819588, 3819680, 3823624, 3824256, 3824648, 3825280, 3828744,
    3829536, 3833863, 3836576, 3836615, 3838880, 3838919, 3838976, 3839047, 3839072, 3839143,
    3839200, 3839271, 3839392, 3839431, 3839808, 3839847, 3839872, 3839911, 3840128, 3840167,
    3842240, 3842279, 3842400, 3842471, 3842720, 3842759, 3842976, 3843015, 3843904, 3843943,
    3844064, 3844103, 3844256, 3844295, 3844320, 3844423, 3844640, 3844679, 3855552, 3855623,
    3856416, 3856455, 3857248, 3857287, 3858272, 3858311, 3859104, 3859143, 3860128, 3860167,
    3860960, 3860999, 3861984, 3862023, 3862816, 3862855, 3863840, 3863879, 3864672, 3864711,
    3864960, 3865032, 3866624, 3883012, 3884768, 3884900, 3886496, 3886756, 3886784, 3887236,
    3887264, 3887972, 3888128, 3888164, 3888640, 3923975, 3924294, 3924327, 3924960, 3925159,
    3925344, 3932164, 3932384, 3932420, 3932960, 3933028, 3933248, 3933284, 3933344, 3933380,
    3933536, 3933702, 3935680, 3936740, 3936768, 3940358, 3941792, 3941892, 3942118, 3942336,
    3942408, 3942720, 3942854, 3942880, 3953158, 3954116, 3954144, 3954694, 3956100, 3956232,
    3956544, 3956718, 3956736, 3971590, 3972484, 3972616, 3972928, 3979782, 3980740, 3980806,
    3980840, 3981152, 3996678, 3996896, 3996934, 3997056, 3997094, 3997152, 3997190, 3997664,
    3997702, 4004000, 4004072, 4004356, 4004576, 4005895, 4008068, 4008294, 4008320, 4008456,
    4008768, 4034088, 4035968, 4036008, 4036110, 4036136, 4036256, 4038696, 4040128, 4040168,
    4040640, 4046854, 4046976, 4047014, 4047872, 4047910, 4047968, 4048006, 4048032, 4048102,
    4048128, 4048166, 4048480, 4048518, 4048640, 4048678, 4048704, 4048742, 4048768, 4048966,
    4048992, 4049126, 4049152, 4049190, 4049216, 4049254, 4049280, 4049318, 4049408, 4049446,
    4049504, 4049542, 4049568, 4049638, 4049664, 4049702, 4049728, 4049766, 4049792, 4049830,
    4049856, 4049894, 4049920, 4049958, 4050016, 4050054, 4050080, 4050150, 4050272, 4050310,
    4050528, 4050566, 4050688, 4050726, 4050848, 4050886, 4050912, 4050950, 4051264, 4051302,
    4051840, 4052006, 4052096, 4052134, 4052288, 4052326, 4052864, 4071432, 4071840, 4161032,
    4161344, 4194310, 6147008, 6225926, 6583808, 29360176, 29360192, 29361154, 29364208, 29364224,
    29368324, 29376000
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_covers_every_code_point_in_order() {
        assert_eq!(RUNS[0] >> 5, 0);
        assert!(RUNS.windows(2).all(|w| w[0] >> 5 < w[1] >> 5));
        assert!(RUNS.iter().all(|&r| (r >> 5) <= 0x10ffff && (r & 0x1f) >> 1 <= 8));
    }

    #[test]
    fn classes() {
        assert_eq!(flags('a') & (LET | BASE | CASED), LET | BASE | CASED);
        assert_eq!(flags('\u{301}') & (ENC | BASE), ENC);
        assert_eq!(flags('\u{200b}'), IGNORE);
        assert_eq!(flags('\u{ad}'), MW);
        assert_eq!(flags('.') & (MW | MN | PRE), MW | MN | PRE);
        assert_eq!(flags('\u{a2}') & (PRE | POST), POST);
        assert_eq!(flags('\u{4e00}') & (KANJI | LET), KANJI);
        assert_ne!(flags('\u{2b0}') & CASED, 0); // MODIFIER LETTER SMALL H (Java's list)
        assert_eq!(flags('\u{aa}') & CASED, 0); // ª is Lo for Java
        assert_ne!(flags('\u{24d0}') & CASED, 0); // ⓐ
        assert_eq!(flags('\u{24d0}') & LET, 0); // … but So, not a letter
    }

    #[test]
    fn every_character_maps_as_the_standard_library_maps_it() {
        // all but the capital sigma (Java's rule: below), in code point order and with the
        // blocks interleaved, so the mapper's caches switch at every character
        let no_sigma = |c: &char| *c != '\u{3A3}';
        let in_order: String = (0..=0x10ffff).filter_map(char::from_u32).filter(no_sigma).collect();
        let interleaved: String =
            (0..256).flat_map(|i| (0..0x1100).filter_map(move |b| char::from_u32(b << 8 | i))).filter(no_sigma).collect();
        for s in [in_order, interleaved] {
            let t = Text::from(s.as_str());
            assert_eq!(uppercase(&t).unwrap().as_str(), s.to_uppercase());
            assert_eq!(lowercase(&t).unwrap().as_str(), s.to_lowercase()); // no sigma: no context rule
        }
    }

    #[test]
    fn text_nothing_in_which_changes_is_returned_itself() {
        for b in 0..0x1100 {
            let s: String = (0..256).filter_map(|i| char::from_u32(b << 8 | i)).filter(|&c| c != '\u{3A3}').collect();
            let t = Text::from(s.as_str());
            assert_eq!(uppercase(&t).unwrap().ptr_eq(&t), s.to_uppercase() == s, "block {b:#x}");
            assert_eq!(lowercase(&t).unwrap().ptr_eq(&t), s.to_lowercase() == s, "block {b:#x}");
        }
        for s in ["", "abc 123", "\u{ac00}\u{b098}", "\u{e9}", "\u{1f600}", "\u{3c3}\u{3c2}"] {
            let t = Text::from(s);
            assert!(lowercase(&t).unwrap().ptr_eq(&t), "{s:?}");
        }
        for s in ["ABC 123", "\u{ac00}\u{b098}", "\u{c9}", "\u{1f600}", "\u{3a3}"] {
            let t = Text::from(s);
            assert!(uppercase(&t).unwrap().ptr_eq(&t), "{s:?}");
        }
        let sigma = Text::from("\u{3a3}");
        assert_eq!(lowercase(&sigma).unwrap().as_str(), "\u{3c3}");
    }

    #[test]
    fn word_boundaries() {
        // JDK 25 BreakIterator.getWordInstance() boundaries
        fn bounds(s: &str) -> Vec<usize> {
            let f: Vec<u32> = s.chars().map(flags).collect();
            let mut v = vec![0];
            while *v.last().unwrap() < f.len() {
                let b = next_boundary(&f, *v.last().unwrap());
                v.push(b);
            }
            v
        }
        assert_eq!(bounds("\u{391}1\u{3a3}"), [0, 3]);
        assert_eq!(bounds("\u{391}\u{3a3}--\u{392}"), [0, 2, 3, 4, 5]);
        assert_eq!(bounds("\u{391}\u{ad}\u{ad}\u{3a3}"), [0, 1, 2, 3, 4]);
        assert_eq!(bounds("x.5"), [0, 1, 3]);
        assert_eq!(bounds("$12.50%"), [0, 7]);
        assert_eq!(bounds(" \u{301}x"), [0, 2, 3]);
        assert_eq!(bounds("-\u{301}\u{3a3}"), [0, 2, 3]);
        assert_eq!(bounds("ab cd"), [0, 2, 3, 5]);
        assert_eq!(bounds("\u{391}:\u{3a3}"), [0, 1, 2, 3]);
        assert_eq!(bounds("\u{24d0}\u{3a3}"), [0, 1, 2]);
        assert_eq!(bounds("\u{200b}\u{200b}"), [0, 2]);
        assert_eq!(bounds(" \u{200b} "), [0, 3]);
        assert_eq!(bounds("1,000.5"), [0, 7]);
        assert_eq!(bounds("it's"), [0, 4]);
    }
}
