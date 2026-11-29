//! Screen columns for `ALIGN_*` (Java `value/DisplayWidth`; spec v0.31.0), checked at the edges
//! of the Unicode 16.0 tables.
//!
//! The first two tests are Java `DisplayWidthTest`, one to one (a lone surrogate is measured in
//! the text a string holding one shows, `?`). The last one pins the columns of every code point to
//! what the reference jar (0.47.0) gives through `LEN(ALIGN_RIGHT(c, 3)) - LEN(c)`.

use propertee_core::value::{width, Text};

fn cp(code: u32) -> String {
    char::from_u32(code).expect("a scalar value").to_string()
}

// ---- DisplayWidthTest -------------------------------------------------------------------------

#[test]
fn narrow_wide_and_zero() {
    assert_eq!(width::of("ab 1."), 5);
    assert_eq!(width::of("사과"), 4); // Hangul syllables
    assert_eq!(width::of("漢字"), 4);
    assert_eq!(width::of("カナ"), 4);
    assert_eq!(width::of("\u{FF21}\u{FF22}"), 4); // fullwidth A, B
    assert_eq!(width::of("\u{1F600}"), 2); // a surrogate pair in Java
    assert_eq!(width::of("e\u{0301}"), 1); // a combining accent takes none
    assert_eq!(width::of("\u{1112}\u{1161}\u{11AB}"), 2); // decomposed 한: the vowel and final take none
    assert_eq!(width::of("\u{200B}\u{FEFF}"), 0); // format characters (Cf)
    assert_eq!(width::of(Text::from_utf16(&[0xD800]).as_str()), 1); // a lone surrogate
}

#[test]
fn table_edges() {
    assert_eq!(width::of("\u{10FF}"), 1);
    assert_eq!(width::of("\u{1100}"), 2); // first wide range
    assert_eq!(width::of("\u{115F}"), 2);
    assert_eq!(width::of("\u{1160}"), 0);
    assert_eq!(width::of("\u{11FF}"), 0);
    assert_eq!(width::of("\u{1200}"), 1);
    assert_eq!(width::of("\u{3000}"), 2); // ideographic space (F)
    assert_eq!(width::of("\u{302A}"), 0); // a combining mark that is also W
    assert_eq!(width::of("\u{D7A3}"), 2); // last Hangul syllable
    assert_eq!(width::of("\u{D7B0}"), 0);
    assert_eq!(width::of("\u{00AC}"), 1);
    assert_eq!(width::of("\u{00AD}"), 0); // soft hyphen (Cf), first zero range
    assert_eq!(width::of(&cp(0x3FFFD)), 2); // plane 3 defaults to W
    assert_eq!(width::of(&cp(0x3FFFE)), 1);
    assert_eq!(width::of(&cp(0xE01EF)), 0); // last zero range
    assert_eq!(width::of(&cp(0x10FFFF)), 1);
}

// ---- beyond the Java test ---------------------------------------------------------------------

#[test]
fn text_is_the_sum_of_its_code_points() {
    assert_eq!(width::of(""), 0);
    assert_eq!(width::of("\0\t\n\r"), 4); // control characters take one each (jar)
    assert_eq!(width::of("사과 3개"), 8);
    assert_eq!(width::of("ｱ　Ａ"), 5); // halfwidth katakana 1, ideographic space 2, fullwidth letter 2
    assert_eq!(width::of("か\u{3099}"), 2); // a combining mark that is also wide: the zero-column rule comes first
    assert_eq!(width::of("葛\u{E0100}"), 2); // a variation selector takes none
    assert_eq!(width::of("❤\u{FE0F}"), 1); // each code point counts alone (spec: one column)
    assert_eq!(width::of("👨\u{200D}👩\u{200D}👧"), 6); // a family emoji counts six
    assert_eq!(width::of(&"가".repeat(1000)), 2000);
}

/// Every code point's columns, as the jar counts them: how many take none, one and two, and an
/// FNV-1a hash of the columns in code point order (surrogates left out).
#[test]
fn every_code_point_like_the_jar() {
    let mut counts = [0usize; 3];
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut buf = [0u8; 4];
    for c in (0..=0x10_FFFFu32).filter_map(char::from_u32) {
        let columns = width::of(c.encode_utf8(&mut buf));
        counts[columns] += 1;
        hash = (hash ^ columns as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    assert_eq!(counts, [2443, 926_909, 182_712]);
    assert_eq!(hash, 0x3505_23fc_3387_cc34);
}
