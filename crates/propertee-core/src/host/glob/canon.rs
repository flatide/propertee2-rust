//! Canonical equivalence as `java.util.regex.Pattern` does it under `CANON_EQ`, the flag the
//! macOS JDK compiles a glob's expression with (`MacOSXFileSystem.compilePathMatchPattern`).
//!
//! Two things happen in Java, and both are here:
//! - before it is parsed, the expression is rewritten ([`normalize`], Java `Pattern.normalize`):
//!   each class is put in NFC, and outside the classes each grapheme cluster that has more than
//!   one canonical form becomes a group of them (`e` + U+0301 is `(?:é|é)`, with every order of
//!   several marks and every partial composition);
//! - a class then matches a grapheme cluster and tests its NFC form (`NFCCharProperty`, in
//!   [`super::regex`]), which needs [`next_boundary`] and [`nfc`].
//!
//! Java's rewrite finds the classes by counting brackets, which is not how the parser reads
//! them: a `]` after a backslash does not count even where the backslash is itself escaped
//! (`[é\]` — a class of `é` and a backslash for the glob and for the parser), and then what
//! follows is rewritten as if it were outside a class, groups and all. The count is a `char`,
//! which wraps. All of that is kept: it decides what the jar's matcher accepts.
//!
//! The data ([`super::tables`]) is the JDK's own (25.0.4.1, Unicode 16.0): its normalizer, its
//! grapheme types (`jdk.internal.util.regex.Grapheme`, which is not quite UAX #29) and its
//! general categories.
//!
//! Documented deviation: Java builds every order of the combining marks of a cluster in an
//! array of `n!` strings and gives up with `OutOfMemoryError("Pattern too complex")` above
//! twelve marks; the run ends there. Here that is the syntax error `Pattern too complex`, also
//! for a cluster with more than [`MAX_ALTERNATIVES`] forms (nine marks of nine different
//! combining classes have 362,880 orders; Java builds them, or runs out of memory doing it).

use super::regex::Description;
use super::tables::{DECOMPOSITIONS, NOT_COMPOSED, PROPERTIES};
use std::collections::HashSet;
use std::sync::OnceLock;

/// The forms of one grapheme cluster that the rewrite writes out before it is
/// `Pattern too complex`.
const MAX_ALTERNATIVES: usize = 50_000;

const PATTERN_TOO_COMPLEX: &str = "Pattern too complex";

// Hangul syllables (Unicode chapter 3.12; Java `Grapheme` and the normalizer compute them too).
const S_BASE: u32 = 0xac00;
const L_BASE: u32 = 0x1100;
const V_BASE: u32 = 0x1161;
const T_BASE: u32 = 0x11a7;
const L_COUNT: u32 = 19;
const V_COUNT: u32 = 21;
const T_COUNT: u32 = 28;
const N_COUNT: u32 = V_COUNT * T_COUNT;
const S_COUNT: u32 = L_COUNT * N_COUNT;

// Java `Grapheme`'s types (0 is OTHER).
const CR: u8 = 1;
const LF: u8 = 2;
const CONTROL: u8 = 3;
const EXTEND: u8 = 4;
const ZWJ: u8 = 5;
const RI: u8 = 6;
const PREPEND: u8 = 7;
const SPACINGMARK: u8 = 8;
const L: u8 = 9;
const V: u8 = 10;
const T: u8 = 11;
const LV: u8 = 12;
const LVT: u8 = 13;
const EXTENDED_PICTOGRAPHIC: u8 = 14;

// Java `IndicConjunctBreak`'s classes.
const CONSONANT: u8 = 1;
const LINKER: u8 = 2;
const INCB_EXTEND: u8 = 3;

/// The properties of a code point ([`PROPERTIES`]), 0 where the table has none.
fn properties(cp: u32) -> u16 {
    let at = PROPERTIES.partition_point(|&(_, last, _)| last < cp);
    match PROPERTIES.get(at) {
        Some(&(first, _, properties)) if first <= cp => properties,
        _ => 0,
    }
}

fn is_hangul_syllable(cp: u32) -> bool {
    (S_BASE..S_BASE + S_COUNT).contains(&cp)
}

/// Java `Grapheme.getType`.
fn grapheme_type(cp: u32) -> u8 {
    if is_hangul_syllable(cp) {
        return if (cp - S_BASE).is_multiple_of(T_COUNT) { LV } else { LVT };
    }
    (properties(cp) & 0xf) as u8
}

/// Java `IndicConjunctBreak.isConsonant` / `isLinker` / `isExtend`, as one class.
fn conjunct_class(cp: u32) -> u8 {
    ((properties(cp) >> 4) & 0x3) as u8
}

/// Java `Character.getType(cp) == Character.NON_SPACING_MARK`.
fn is_non_spacing_mark(cp: u32) -> bool {
    properties(cp) & 0x40 != 0
}

/// Java `Pattern.getClass`: the canonical combining class.
fn combining_class(cp: u32) -> u8 {
    (properties(cp) >> 8) as u8
}

/// Java `Grapheme.rules[t0][t1]`: whether there is a boundary between two code points of these
/// types (before GB9c, GB11 and GB12, which [`next_boundary`] looks at itself).
fn is_boundary(t0: u8, t1: u8) -> bool {
    let breaks_always = |t: u8| matches!(t, CR | LF | CONTROL);
    if t0 == CR && t1 == LF {
        return false; // GB3
    }
    if breaks_always(t0) || breaks_always(t1) {
        return true; // GB4, GB5
    }
    if matches!(t1, EXTEND | ZWJ | SPACINGMARK) || t0 == PREPEND {
        return false; // GB9, GB9a, GB9b (and GB11's Extended_Pictographic x (Extend | ZWJ))
    }
    // GB6, GB7, GB8: Hangul syllable sequences
    !matches!((t0, t1), (L, L | V | LV | LVT) | (LV | V, V | T) | (LVT | T, T))
}

/// Java `Grapheme.checkIndicConjunctBreak`: how many code points from `index` end a conjunct
/// (extenders and linkers, at least one linker, then a consonant), if they do.
fn conjunct_advance(text: &[u32], index: usize, limit: usize) -> Option<usize> {
    let mut linker_found = false;
    let mut advance = 0;
    while index + advance < limit {
        let class = conjunct_class(text[index + advance]);
        advance += 1;
        match class {
            LINKER => linker_found = true,
            CONSONANT if linker_found => return Some(advance),
            INCB_EXTEND => {}
            _ => break,
        }
    }
    None
}

/// Java `Grapheme.nextBoundary`: the end of the extended grapheme cluster that starts at `off`
/// (`off < limit`), in code points.
pub(super) fn next_boundary(text: &[u32], off: usize, limit: usize) -> usize {
    let mut ch0 = text[off];
    let mut ret = off + 1;
    let mut t0 = grapheme_type(ch0);
    // whether GB11 or GB12 is underway
    let mut ri_count = usize::from(t0 == RI);
    let gb11 = t0 == EXTENDED_PICTOGRAPHIC;
    while ret < limit {
        let ch1 = text[ret];
        let t1 = grapheme_type(ch1);
        // GB9c (the consonant stays the one the conjunct began with, as in Java)
        if conjunct_class(ch0) == CONSONANT {
            if let Some(advance) = conjunct_advance(text, ret, limit) {
                ret += advance;
                continue;
            }
        }
        let continues = (gb11 && t0 == ZWJ && t1 == EXTENDED_PICTOGRAPHIC) || (ri_count % 2 == 1 && t0 == RI && t1 == RI);
        if !continues && is_boundary(t0, t1) {
            break;
        }
        ri_count += usize::from(t1 == RI);
        ch0 = ch1;
        t0 = t1;
        ret += 1;
    }
    ret
}

/// The canonical decomposition mapping of a code point: one code point (the second is 0) or two.
fn decomposition(cp: u32) -> Option<(u32, u32)> {
    let at = DECOMPOSITIONS.binary_search_by_key(&cp, |&(c, _, _)| c).ok()?;
    let (_, first, second) = DECOMPOSITIONS[at];
    Some((first, second))
}

/// The full canonical decomposition of one code point, appended to `out`.
fn decompose(cp: u32, out: &mut Vec<u32>) {
    if is_hangul_syllable(cp) {
        let s = cp - S_BASE;
        out.push(L_BASE + s / N_COUNT);
        out.push(V_BASE + (s % N_COUNT) / T_COUNT);
        if !s.is_multiple_of(T_COUNT) {
            out.push(T_BASE + s % T_COUNT);
        }
        return;
    }
    match decomposition(cp) {
        Some((first, second)) => {
            decompose(first, out);
            if second != 0 {
                decompose(second, out);
            }
        }
        None => out.push(cp),
    }
}

/// Java `Normalizer.normalize(text, Form.NFD)`: the decompositions, each run of combining
/// marks in the order of their combining classes.
pub(super) fn nfd(text: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(text.len());
    for &cp in text {
        decompose(cp, &mut out);
    }
    let mut start = 0;
    while start < out.len() {
        if combining_class(out[start]) == 0 {
            start += 1;
            continue;
        }
        let mut end = start;
        while end < out.len() && combining_class(out[end]) != 0 {
            end += 1;
        }
        out[start..end].sort_by_key(|&cp| combining_class(cp)); // stable
        start = end;
    }
    out
}

/// The primary composite of two code points, if they have one.
fn compose(first: u32, second: u32) -> Option<u32> {
    if (L_BASE..L_BASE + L_COUNT).contains(&first) && (V_BASE..V_BASE + V_COUNT).contains(&second) {
        return Some(S_BASE + ((first - L_BASE) * V_COUNT + (second - V_BASE)) * T_COUNT);
    }
    if is_hangul_syllable(first) && (first - S_BASE).is_multiple_of(T_COUNT) && (T_BASE + 1..T_BASE + T_COUNT).contains(&second) {
        return Some(first + (second - T_BASE));
    }
    static PAIRS: OnceLock<Vec<((u32, u32), u32)>> = OnceLock::new();
    let pairs = PAIRS.get_or_init(|| {
        let mut pairs: Vec<((u32, u32), u32)> = DECOMPOSITIONS
            .iter()
            .filter(|&&(cp, _, second)| second != 0 && NOT_COMPOSED.binary_search(&cp).is_err())
            .map(|&(cp, first, second)| ((first, second), cp))
            .collect();
        pairs.sort_unstable();
        pairs
    });
    let at = pairs.binary_search_by_key(&(first, second), |&(pair, _)| pair).ok()?;
    Some(pairs[at].1)
}

/// Java `Normalizer.normalize(text, Form.NFC)`: NFD, then each code point composed with the
/// last starter before it unless something between them blocks it.
pub(super) fn nfc(text: &[u32]) -> Vec<u32> {
    let decomposed = nfd(text);
    let mut out: Vec<u32> = Vec::with_capacity(decomposed.len());
    let mut starter: Option<usize> = None;
    // the combining class of the last code point kept after the starter (0: the starter itself)
    let mut last_class = 0;
    for cp in decomposed {
        let class = combining_class(cp);
        if let Some(at) = starter {
            if last_class == 0 || last_class < class {
                if let Some(composite) = compose(out[at], cp) {
                    out[at] = composite;
                    continue;
                }
            }
        }
        if class == 0 {
            starter = Some(out.len());
        }
        last_class = class;
        out.push(cp);
    }
    out
}

fn is_ascii(cp: u32) -> bool {
    cp < 0x80
}

fn is(cp: u32, c: char) -> bool {
    cp == c as u32
}

/// Java `Pattern.normalize`: the expression put in the form the parser then reads — NFC for
/// the classes, groups of the canonical forms for what is outside them.
pub(super) fn normalize(pattern: &[u32]) -> Result<Vec<u32>, Description> {
    let mut out = Vec::with_capacity(pattern.len());
    let mut last = 0;
    let mut last_start = 0;
    let mut cc: u16 = 0; // Java's `char`: one bracket too many wraps it
    let mut i = 0;
    while i < pattern.len() {
        let c = pattern[i];
        if cc == 0 && is(c, '\\') && pattern.get(i + 1).is_some_and(|&next| is(next, '\\')) {
            // top level
            i += 2;
            last = 0;
            continue;
        }
        if is(c, '[') && !is(last, '\\') {
            if cc == 0 {
                if last_start < i {
                    normalize_slice(pattern, last_start, i, &mut out)?;
                }
                last_start = i;
            }
            cc = cc.wrapping_add(1);
        } else if is(c, ']') && !is(last, '\\') {
            cc = cc.wrapping_sub(1);
            if cc == 0 {
                // Java `normalizeClazz`
                out.extend(nfc(&pattern[last_start..=i]));
                last_start = i + 1;
            }
        }
        last = c;
        i += 1;
    }
    if last_start < pattern.len() {
        normalize_slice(pattern, last_start, pattern.len(), &mut out)?;
    }
    Ok(out)
}

/// Java `Pattern.normalizeSlice`: a part of the expression outside the classes. From the
/// character before its first non-ASCII one, each grapheme cluster with more than one
/// canonical form becomes a group of them.
fn normalize_slice(src: &[u32], mut off: usize, limit: usize, dst: &mut Vec<u32>) -> Result<(), Description> {
    let off0 = off;
    while off < limit && is_ascii(src[off]) {
        off += 1;
    }
    if off == limit {
        dst.extend_from_slice(&src[off0..limit]);
        return Ok(());
    }
    // the character before may be the base of a combining mark
    off = off.saturating_sub(1).max(off0);
    dst.extend_from_slice(&src[off0..off]);
    while off < limit {
        let ch0 = src[off];
        if char::from_u32(ch0).is_some_and(|c| ".$|()[]{}^?*+\\".contains(c)) {
            dst.push(ch0);
            off += 1;
            continue;
        }
        let j = next_boundary(src, off, limit);
        let seq = &src[off..j];
        let decomposed = nfd(seq);
        off = j;
        if decomposed.len() > 1 && is_non_spacing_mark(decomposed[1]) {
            let mut forms = Forms::default();
            forms.add(seq)?;
            equivalent_alternation(&decomposed, &mut forms)?;
            group(dst, forms.ordered.iter().map(Vec::as_slice));
            continue;
        }
        let composed = nfc(seq);
        if seq != composed && decomposed != composed {
            group(dst, [seq, &decomposed, &composed].into_iter());
        } else if seq != decomposed {
            group(dst, [seq, &decomposed[..]].into_iter());
        } else {
            dst.extend_from_slice(seq);
        }
    }
    Ok(())
}

/// `(?:form|form|…)` appended to `dst`. The forms are written as they are: Java escapes
/// nothing here.
fn group<'a>(dst: &mut Vec<u32>, forms: impl Iterator<Item = &'a [u32]>) {
    dst.extend("(?:".chars().map(u32::from));
    for (k, form) in forms.enumerate() {
        if k > 0 {
            dst.push('|' as u32);
        }
        dst.extend_from_slice(form);
    }
    dst.push(')' as u32);
}

/// The forms of one grapheme cluster, in the order they were first added (Java's
/// `LinkedHashSet<String>`).
#[derive(Default)]
struct Forms {
    ordered: Vec<Vec<u32>>,
    seen: HashSet<Vec<u32>>,
    /// What [`equivalent_alternation`] has gone through: each sequence's character, then its
    /// marks in the order of their combining classes.
    expanded: HashSet<Vec<u32>>,
}

impl Forms {
    fn add(&mut self, form: &[u32]) -> Result<(), Description> {
        if !self.seen.contains(form) {
            if self.ordered.len() >= MAX_ALTERNATIVES {
                return Err(PATTERN_TOO_COMPLEX.to_string());
            }
            self.seen.insert(form.to_vec());
            self.ordered.push(form.to_vec());
        }
        Ok(())
    }
}

/// Java `Pattern.produceEquivalentAlternation`: for a character and the combining marks that
/// follow it, every sequence that is canonically equivalent — the marks in each order, and
/// each of those with the character composed with its first mark, again and again (which is as
/// deep as this goes: twelve marks at most).
///
/// Java comes to the same character and marks over and over — in every order of the marks, and
/// through every order in which the marks before were composed — and goes through all their
/// orders each time. Two sequences whose marks differ only in how those of different classes
/// are interleaved have the same orders, and the same sequences follow from them: the second
/// adds nothing, so here it is skipped (a character with six marks that compose takes Java
/// minutes).
fn equivalent_alternation(src: &[u32], dst: &mut Forms) -> Result<(), Description> {
    if src.len() == 1 {
        return dst.add(src); // one character
    }
    let mut key = src.to_vec();
    key[1..].sort_by_key(|&mark| combining_class(mark)); // stable
    if !dst.expanded.insert(key) {
        return Ok(());
    }
    let (base, marks) = src.split_at(1);
    for permutation in permutations(marks)? {
        let mut next = base.to_vec();
        next.extend(permutation);
        dst.add(&next)?;
        if let Some(composed) = compose_one_step(&next) {
            equivalent_alternation(&composed, dst)?;
        }
    }
    Ok(())
}

/// Java `Pattern.producePermutations`: the orders of the combining marks `input`. A mark is not
/// taken first where one of the same combining class comes before it — the orders that would
/// swap two marks of one class are not equivalent.
fn permutations(input: &[u32]) -> Result<Vec<Vec<u32>>, Description> {
    match *input {
        [] | [_] => return Ok(vec![input.to_vec()]),
        [c0, c1] => {
            if combining_class(c1) == combining_class(c0) {
                return Ok(vec![input.to_vec()]);
            }
            return Ok(vec![vec![c0, c1], vec![c1, c0]]);
        }
        _ => {}
    }
    // Java allocates `n!` strings here: OutOfMemoryError("Pattern too complex") above 12
    if input.len() > 12 {
        return Err(PATTERN_TOO_COMPLEX.to_string());
    }
    let mut result = Vec::new();
    'marks: for x in 0..input.len() {
        for y in 0..x {
            if combining_class(input[y]) == combining_class(input[x]) {
                continue 'marks;
            }
        }
        let mut others = input.to_vec();
        others.remove(x);
        for sub in permutations(&others)? {
            if result.len() >= MAX_ALTERNATIVES {
                return Err(PATTERN_TOO_COMPLEX.to_string());
            }
            let mut permutation = vec![input[x]];
            permutation.extend(sub);
            result.push(permutation);
        }
    }
    Ok(result)
}

/// Java `Pattern.composeOneStep`: `input` with its first two code points composed, if they
/// compose (their NFC is not themselves).
fn compose_one_step(input: &[u32]) -> Option<Vec<u32>> {
    let (first_two, remainder) = input.split_at(2.min(input.len()));
    let mut result = nfc(first_two);
    if result == first_two {
        return None;
    }
    result.extend_from_slice(remainder);
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(text: &str) -> Vec<u32> {
        text.chars().map(u32::from).collect()
    }

    fn text(points: &[u32]) -> String {
        points.iter().map(|&p| char::from_u32(p).unwrap()).collect()
    }

    #[test]
    fn normalization_forms() {
        assert_eq!(nfd(&points("\u{e9}")), points("e\u{301}"));
        assert_eq!(nfc(&points("e\u{301}")), points("\u{e9}"));
        assert_eq!(nfd(&points("\u{1ebf}")), points("e\u{302}\u{301}"));
        assert_eq!(nfc(&points("e\u{301}\u{302}")), points("\u{e9}\u{302}")); // no ế this way round
        assert_eq!(nfd(&points("q\u{307}\u{323}")), points("q\u{323}\u{307}")); // canonical order
        assert_eq!(nfd(&points("\u{d55c}")), points("\u{1112}\u{1161}\u{11ab}"));
        assert_eq!(nfc(&points("\u{1112}\u{1161}\u{11ab}")), points("\u{d55c}"));
        assert_eq!(nfc(&points("\u{1100}\u{1161}")), points("\u{ac00}"));
        assert_eq!(nfc(&points("\u{212b}")), points("\u{c5}")); // a singleton
        assert_eq!(nfc(&points("\u{915}\u{93c}")), points("\u{915}\u{93c}")); // U+0958 is excluded
        assert_eq!(nfc(&points("x\u{301}")), points("x\u{301}"));
    }

    #[test]
    fn grapheme_clusters() {
        let end = |t: &str| {
            let p = points(t);
            next_boundary(&p, 0, p.len())
        };
        assert_eq!(end("ab"), 1);
        assert_eq!(end("e\u{301}\u{302}x"), 3);
        assert_eq!(end("\r\nx"), 2);
        assert_eq!(end("\n\r"), 1);
        assert_eq!(end("\u{1112}\u{1161}\u{11ab}\u{1112}"), 3);
        assert_eq!(end("\u{1f44d}\u{1f3fd}x"), 2); // an emoji and its skin tone
        assert_eq!(end("\u{1f1f0}\u{1f1f7}\u{1f1f0}"), 2); // regional indicators pair up
        assert_eq!(end("\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}a"), 5);
        assert_eq!(end("\u{915}\u{94d}\u{937}\u{915}"), 3); // a conjunct
        assert_eq!(end("\u{600}ab"), 2); // a prepended mark takes what follows
        assert_eq!(end("a\u{200d}b"), 2);
    }

    #[test]
    fn the_rewrite_of_an_expression() {
        let rewritten = |expr: &str| text(&normalize(&points(expr)).unwrap());
        assert_eq!(rewritten("^abc[^/]*$"), "^abc[^/]*$");
        assert_eq!(rewritten("^\u{e9}$"), "^(?:\u{e9}|e\u{301})$");
        assert_eq!(rewritten("^e\u{301}$"), "^(?:e\u{301}|\u{e9})$");
        assert_eq!(rewritten("^\u{d55c}$"), "^(?:\u{d55c}|\u{1112}\u{1161}\u{11ab})$");
        assert_eq!(rewritten("^[[^/]&&[e\u{301}]]$"), "^[[^/]&&[\u{e9}]]$");
        // a marks' orders, and the compositions of each
        assert_eq!(
            rewritten("^a\u{301}\u{323}$"),
            "^(?:a\u{301}\u{323}|a\u{323}\u{301}|\u{1ea1}\u{301}|\u{e1}\u{323})$"
        );
        // the bracket count takes `\\]` for an escaped bracket: the class is rewritten as a slice
        assert_eq!(rewritten("^[[^/]&&[\u{e9}\\\\]]$"), "^[[^/]&&[(?:\u{e9}|e\u{301})\\\\]]$");
        // the `:` of a group is the base of a mark that follows it
        assert_eq!(rewritten("^(?:(?:\u{301}))$"), "^(?:(?(?::\u{301})))$");
        let marks: String = (0..13).map(|i| char::from_u32(0x300 + i).unwrap()).collect();
        assert_eq!(normalize(&points(&format!("^a{marks}$"))).unwrap_err(), "Pattern too complex");
    }

    fn hex(points: &[u32]) -> String {
        points.iter().map(|p| format!("{p:x}")).collect::<Vec<_>>().join(" ")
    }

    fn unhex(line: &str) -> Vec<u32> {
        line.split(' ').filter(|h| !h.is_empty()).map(|h| u32::from_str_radix(h, 16).expect("hex")).collect()
    }

    /// This module's answers for a file of code point sequences, for comparing with the JDK's
    /// (its `Normalizer`, `Grapheme.nextBoundary` and `Pattern.normalize`, asked through
    /// reflection).
    ///
    /// ```text
    /// PROPERTEE_UNI_SEQUENCES=sequences PROPERTEE_UNI_OUT=answers [PROPERTEE_UNI_MODE=rewrite] \
    ///   cargo test -p propertee-core --lib -- --ignored answers_for_a_sequence_file
    /// ```
    ///
    /// A sequence is a line of hex code points. Its answer is `nfd|nfc|ends` (the ends of its
    /// grapheme clusters, in code points); in the mode `rewrite` the sequence is a glob and the
    /// answer the rewritten expression of it, or `E <description>`.
    #[test]
    #[ignore = "differential helper: writes this module's answers for PROPERTEE_UNI_SEQUENCES"]
    fn answers_for_a_sequence_file() {
        let (Ok(sequences), Ok(out)) = (std::env::var("PROPERTEE_UNI_SEQUENCES"), std::env::var("PROPERTEE_UNI_OUT")) else {
            eprintln!("PROPERTEE_UNI_SEQUENCES / PROPERTEE_UNI_OUT not set; nothing to do");
            return;
        };
        let rewrite = std::env::var("PROPERTEE_UNI_MODE").is_ok_and(|m| m == "rewrite");
        let mut answers = String::new();
        for line in std::fs::read_to_string(&sequences).expect("read the sequences").lines() {
            let seq = unhex(line);
            if rewrite {
                let glob: Vec<u16> = text(&seq).encode_utf16().collect();
                let rewritten = super::super::to_unix_regex(&glob).map_err(str::to_string).and_then(|expr| {
                    let expr: Vec<u32> = char::decode_utf16(expr).map(|c| u32::from(c.expect("valid UTF-16"))).collect();
                    normalize(&expr)
                });
                match rewritten {
                    Ok(expr) => answers.push_str(&hex(&expr)),
                    Err(description) => answers.push_str(&format!("E {description}")),
                }
            } else {
                let mut ends = Vec::new();
                let mut off = 0;
                while off < seq.len() {
                    off = next_boundary(&seq, off, seq.len());
                    ends.push(off as u32);
                }
                answers.push_str(&format!("{}|{}|{}", hex(&nfd(&seq)), hex(&nfc(&seq)), hex(&ends)));
            }
            answers.push('\n');
        }
        std::fs::write(&out, answers).expect("write the answers");
    }
}
