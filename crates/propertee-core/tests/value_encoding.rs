//! File encodings (spec v0.43.0, the list closed in v0.44.0): which names are taken, and that bytes
//! and text are turned into each other without anything being replaced; and `READ_LINES`' window
//! — a file split into lines before it is decoded. Port of Java `TextEncodingTest` (0.57.0, its
//! names as of spec v0.44.0); `FILE_LINES`' reader is in `value_lines.rs` and
//! `interp_file_lines.rs`.

use propertee_core::value::encoding::{Mismatch, TextEncoding};
use propertee_core::value::lines::window;
use propertee_core::value::Text;
use std::io;

fn of(name: &str) -> TextEncoding {
    TextEncoding::of(name).unwrap_or_else(|| panic!("{name} is taken"))
}

fn mismatch<T: std::fmt::Debug>(r: Result<T, Mismatch>) -> String {
    r.expect_err("a mismatch").to_string()
}

fn text(s: &str) -> Text {
    Text::from(s)
}

#[test]
fn the_names_every_runtime_knows_in_any_letter_case() {
    for name in [
        "UTF-8", "UTF8", "utf-8", "US-ASCII", "ASCII", "ascii", "ISO-8859-1", "LATIN1", "latin1", "windows-1252", "Windows-1252", "CP1252",
        "EUC-KR", "euc-kr", "CP949", "cp949", "MS949", "ms949",
    ] {
        assert!(TextEncoding::of(name).is_some(), "{name}");
    }
    assert!(of("utf8").is_utf8());
    assert!(TextEncoding::UTF_8.is_utf8());
    assert!(!of("EUC-KR").is_utf8());
    assert_eq!(of("euc-kr").label(), "euc-kr"); // a message calls it what the script did
    assert_eq!(TextEncoding::UTF_8.label(), "UTF-8");
}

/// The JDK gives the name CP949 to IBM's code page; a script means Windows'.
#[test]
fn cp949_is_the_windows_code_page() {
    let cp949 = of("CP949");
    assert_eq!(cp949.decode(b"\x5c").unwrap(), "\\"); // IBM's 949 reads a won sign here
    assert_eq!(cp949.encode(&text("똠")).unwrap(), b"\x8c\x63"); // a syllable Windows added to EUC-KR
    assert_eq!(cp949.encode(&text("똠방각하")).unwrap(), of("ms949").encode(&text("똠방각하")).unwrap());
    assert_eq!(cp949.decode(&of("EUC-KR").encode(&text("한글")).unwrap()).unwrap(), "한글"); // it holds all of EUC-KR
    assert_eq!(cp949.charset_name(), "x-windows-949");
    assert_eq!(of("ms949").charset_name(), "x-windows-949");
}

/// The list is closed (spec v0.44.0): the JDK knows many more charsets and names, and none is
/// taken — in Java as here.
#[test]
fn no_other_encoding_and_no_other_name_is_taken() {
    // other encodings, whether or not they keep ASCII as it is
    for name in [
        "Shift_JIS", "EUC-JP", "GBK", "GB18030", "Big5", "ISO-8859-15", "ISO-8859-2", "windows-1251", "windows-1250", "KOI8-R", "CP932",
        "CP950", "x-IBM949", "UTF-16", "UTF-16LE", "utf-16be", "UTF-32", "IBM037", "ISO-2022-KR", "ISO-2022-JP",
    ] {
        assert!(TextEncoding::of(name).is_none(), "{name}");
    }
    // the JDK's other names for the six (this runtime took them under spec v0.43.0)
    for name in [
        "unicode-1-1-utf-8", "us", "646", "ISO646-US", "l1", "latin-1", "ISO8859-1", "ISO8859_1", "8859_1", "IBM819", "cp819", "ibm-1252",
        "cp5348", "euckr", "euc_kr", "ksc5601", "ks_c_5601-1987", "5601", "windows-949", "x-windows-949", "ms_949", "Cp1252 ",
    ] {
        assert!(TextEncoding::of(name).is_none(), "{name}");
    }
    for name in ["", " EUC-KR", "EUC-KR ", "no-such-encoding", "한글", "UTF_8", "utf 8"] {
        assert!(TextEncoding::of(name).is_none(), "{name}");
    }
    // letter case is ASCII's: a character that only Unicode case mapping turns into a letter is not one
    assert!(TextEncoding::of("a\u{17F}cii").is_none()); // long s, whose upper case is S
    assert!(TextEncoding::of("lat\u{131}n1").is_none()); // dotless i, whose upper case is I
    assert!(TextEncoding::of("LaTiN1").is_some());
}

#[test]
fn bytes_that_are_not_valid_name_their_line() {
    let euc_kr = of("EUC-KR");
    assert_eq!(mismatch(euc_kr.decode(b"\x8c\x63")), "line 1 is not valid EUC-KR"); // CP949's 똠
    assert_eq!(mismatch(euc_kr.decode(b"a\nb\r\n\xc7")), "line 3 is not valid EUC-KR");
    // \r, \r\n and \n each end one line
    assert_eq!(mismatch(euc_kr.decode(b"a\rb\r\nc\n\xff")), "line 4 is not valid EUC-KR");
    assert_eq!(mismatch(TextEncoding::UTF_8.decode(b"ok\n\xc3\x28")), "line 2 is not valid UTF-8");
    assert_eq!(mismatch(of("ASCII").decode(b"a\x80")), "line 1 is not valid ASCII");

    let windows = of("windows-1252");
    assert_eq!(windows.decode(b"\x80").unwrap(), "€");
    for unassigned in [0x81u8, 0x8D, 0x8F, 0x90, 0x9D] {
        assert_eq!(mismatch(windows.decode(&[unassigned])), "line 1 is not valid windows-1252");
    }
}

#[test]
fn latin1_reads_every_byte_and_writes_it_back() {
    let all: Vec<u8> = (0..=255).collect();
    let latin1 = of("ISO-8859-1");
    let decoded = latin1.decode(&all).unwrap();
    assert_eq!(decoded.chars().count(), 256);
    for (i, c) in decoded.chars().enumerate() {
        assert_eq!(c as u32, i as u32);
    }
    assert_eq!(latin1.encode(&text(&decoded)).unwrap(), all);
    assert_eq!(of("latin1").encode(&text(&decoded)).unwrap(), all);
}

#[test]
fn a_character_the_encoding_lacks_is_named() {
    assert_eq!(mismatch(of("ISO-8859-1").encode(&text("ab한"))), "'한' (U+D55C) is not in ISO-8859-1");
    assert_eq!(mismatch(of("EUC-KR").encode(&text("가😀나"))), "'😀' (U+1F600) is not in EUC-KR");
    assert_eq!(mismatch(of("EUC-KR").encode(&text("똠방각하"))), "'똠' (U+B620) is not in EUC-KR");
    assert_eq!(mismatch(of("ascii").encode(&text("café"))), "'é' (U+00E9) is not in ascii");
    // half a surrogate pair: the message holds it, as a string value does (`?` when written out)
    let half = of("EUC-KR").encode(&Text::from_utf16(&[u16::from(b'a'), 0xD83D])).expect_err("a mismatch");
    assert!(half.to_string().ends_with("(U+D83D) is not in EUC-KR"), "{half}");
    assert_eq!(half.message().utf16().collect::<Vec<u16>>()[..3], [u16::from(b'\''), 0xD83D, u16::from(b'\'')]);
    // a lone half is not written in UTF-8 either
    assert_eq!(mismatch(TextEncoding::UTF_8.encode(&Text::from_utf16(&[0xDC00]))), "'?' (U+DC00) is not in UTF-8");
    assert_eq!(of("EUC-KR").encode(&text("")).unwrap(), b"");
    assert_eq!(of("EUC-KR").decode(b"").unwrap(), "");
}

// ---- READ_LINES' window: lines of a file in an encoding ------------------------------------------

/// A file that hands out at most `step` bytes a read, so lines and characters straddle reads.
fn chunks(data: &[u8], step: usize) -> impl FnMut(u64, &mut [u8]) -> io::Result<Option<usize>> + '_ {
    move |offset, buf| {
        let offset = offset as usize;
        if offset >= data.len() {
            return Ok(None);
        }
        let n = buf.len().min(step).min(data.len() - offset);
        buf[..n].copy_from_slice(&data[offset..offset + n]);
        Ok(Some(n))
    }
}

#[test]
fn a_window_reads_to_the_end_of_what_it_is_given() {
    let euc_kr = of("EUC-KR");
    let data = euc_kr.encode(&text("a\r\nb\rc\n한글\n\nlast")).unwrap();
    for step in 1..=7 {
        assert_eq!(window(chunks(&data, step), &euc_kr, 1, u64::MAX).unwrap(), ["a", "b", "c", "한글", "", "last"], "step {step}");
        assert_eq!(window(chunks(&data, step), &euc_kr, 3, 2).unwrap(), ["c", "한글"], "step {step}");
    }
    assert_eq!(window(chunks(&data, 4), &euc_kr, 7, 5).unwrap(), Vec::<String>::new());
    assert_eq!(window(chunks(b"", 4), &euc_kr, 1, 5).unwrap(), Vec::<String>::new());
    assert_eq!(window(chunks(b"a\n", 4), &euc_kr, 1, 5).unwrap(), ["a"]); // no empty last line
}

#[test]
fn a_window_looks_only_at_its_lines() {
    let data = b"ok\n\xff\nthird\n\xff";
    let utf8 = &TextEncoding::UTF_8;
    assert_eq!(window(chunks(data, 5), utf8, 1, 1).unwrap(), ["ok"]);
    assert_eq!(window(chunks(data, 5), utf8, 3, 1).unwrap(), ["third"]);
    assert_eq!(window(chunks(data, 5), utf8, 5, 1).unwrap(), Vec::<String>::new());
    let error = window(chunks(data, 5), utf8, 1, 2).unwrap_err();
    assert_eq!((error.kind(), Mismatch::of(&error).map(ToString::to_string)), (io::ErrorKind::InvalidData, Some("line 2 is not valid UTF-8".into())));
    assert_eq!(window(chunks(data, 5), utf8, 3, 9).unwrap_err().to_string(), "line 4 is not valid UTF-8");
    assert_eq!(window(chunks(data, 5), &of("ISO-8859-1"), 1, 9).unwrap(), ["ok", "ÿ", "third", "ÿ"]);
}

/// READ_LINES keeps a BOM (it is the first line's; FILE_LINES drops one, `value_lines.rs`).
#[test]
fn a_window_keeps_a_byte_order_mark() {
    let data = b"\xef\xbb\xbfa\nb";
    assert_eq!(window(chunks(data, 4), &TextEncoding::UTF_8, 1, 9).unwrap(), ["\u{feff}a", "b"]);
    assert_eq!(window(chunks(data, 4), &of("ISO-8859-1"), 1, 9).unwrap(), ["ï»¿a", "b"]);
}

#[test]
fn a_read_that_fails_fails_the_window() {
    let mut reads = 0;
    let failing = |_offset: u64, buf: &mut [u8]| {
        reads += 1;
        if reads > 1 {
            return Err(io::Error::other("the disk is on fire"));
        }
        buf[..3].copy_from_slice(b"a\nb");
        Ok(Some(3))
    };
    let error = window(failing, &TextEncoding::UTF_8, 1, 9).unwrap_err();
    assert_eq!(error.to_string(), "the disk is on fire");
    assert!(Mismatch::of(&error).is_none());
}
