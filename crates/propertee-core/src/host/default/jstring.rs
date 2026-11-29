//! Java's two UTF-8 decoders, reproduced byte for byte (JDK 25). They accept exactly the same
//! well-formed input as Rust's `str::from_utf8`, but differ from Rust (and from each other) in
//! how many U+FFFD a malformed sequence becomes and in the `MalformedInputException` length:
//!
//! - `java.lang.String.decodeUTF8_UTF16` — `new String(bytes, UTF_8)` (replacement: HTTP bodies,
//!   process output, env values, file names) and `Files.readString` (strict);
//! - `sun.nio.cs.UTF_8.Decoder.decodeArrayLoop` — the `CharsetDecoder` behind `Files.lines`
//!   (strict, streaming: an incomplete tail waits for more input).
//!
//! Valid prefixes are decoded with `str::from_utf8` (identical result); only the bytes from the
//! first problem on go through the ported scanners.
//!
//! Public for hosts that must read bytes the way the JDK does: [`decode_lossy`] and
//! [`decode_strict`] (the `propertee2` CLI decodes its command line, REPL input, DAP frames and
//! module files with them). The other items are the platform's own.

/// U+FFFD, Java `String.REPL`.
const REPL: char = '\u{FFFD}';

#[inline]
fn sb(b: u8) -> i32 {
    // Java bytes are signed; the ported predicates compare sign-extended values.
    b as i8 as i32
}

#[inline]
fn is_not_continuation(b: i32) -> bool {
    (b & 0xc0) != 0x80
}

// Java `String.isMalformed3` / `UTF_8.Decoder.isMalformed3` (identical).
#[inline]
fn is_malformed3(b1: i32, b2: i32, b3: i32) -> bool {
    (b1 == sb(0xe0) && (b2 & 0xe0) == 0x80) || (b2 & 0xc0) != 0x80 || (b3 & 0xc0) != 0x80
}

#[inline]
fn is_malformed3_2(b1: i32, b2: i32) -> bool {
    (b1 == sb(0xe0) && (b2 & 0xe0) == 0x80) || (b2 & 0xc0) != 0x80
}

#[inline]
fn is_malformed4(b2: i32, b3: i32, b4: i32) -> bool {
    (b2 & 0xc0) != 0x80 || (b3 & 0xc0) != 0x80 || (b4 & 0xc0) != 0x80
}

// Both arguments already `& 0xff`.
#[inline]
fn is_malformed4_2(b1: i32, b2: i32) -> bool {
    (b1 == 0xf0 && !(0x90..=0xbf).contains(&b2)) || (b1 == 0xf4 && (b2 & 0xf0) != 0x80) || (b2 & 0xc0) != 0x80
}

#[inline]
fn is_malformed4_3(b3: i32) -> bool {
    (b3 & 0xc0) != 0x80
}

#[inline]
fn decode2(b1: i32, b2: i32) -> char {
    char::from_u32((((b1 & 0x1f) << 6) | (b2 & 0x3f)) as u32).unwrap_or(REPL)
}

/// The 16-bit value Java's `decode3` produces (only called when not malformed).
#[inline]
fn decode3(b1: i32, b2: i32, b3: i32) -> u32 {
    (((b1 & 0x0f) << 12) | ((b2 & 0x3f) << 6) | (b3 & 0x3f)) as u32
}

/// Java `decode4` for a lead in F0..F7 with continuation bytes (garbage otherwise, but then
/// `is_malformed4` short-circuits first, as in Java).
#[inline]
fn decode4(b1: i32, b2: i32, b3: i32, b4: i32) -> u32 {
    (((b1 & 0x07) << 18) | ((b2 & 0x3f) << 12) | ((b3 & 0x3f) << 6) | (b4 & 0x3f)) as u32
}

#[inline]
fn is_surrogate(c: u32) -> bool {
    (0xD800..=0xDFFF).contains(&c)
}

#[inline]
fn is_supplementary(uc: u32) -> bool {
    (0x10000..=0x10FFFF).contains(&uc)
}

/// Java `String.malformed3`: how many bytes a malformed 3-byte sequence occupies.
fn malformed3(src: &[u8], sp: usize) -> usize {
    let b1 = sb(src[sp]);
    let b2 = sb(src[sp + 1]);
    if (b1 == sb(0xe0) && (b2 & 0xe0) == 0x80) || is_not_continuation(b2) {
        1
    } else {
        2
    }
}

/// Java `String.malformed4` / `UTF_8.Decoder.malformedN(src, 4)`.
fn malformed4(src: &[u8], sp: usize) -> usize {
    let b1 = src[sp] as i32;
    let b2 = src[sp + 1] as i32;
    if b1 > 0xf4
        || (b1 == 0xf0 && !(0x90..=0xbf).contains(&b2))
        || (b1 == 0xf4 && (b2 & 0xf0) != 0x80)
        || is_not_continuation(b2)
    {
        return 1;
    }
    if is_not_continuation(sb(src[sp + 2])) {
        return 2;
    }
    3
}

/// Java `String.decodeUTF8_UTF16(src, sp, sl, dst, dp, doReplace)` from `start`, appending to
/// `out`. `Err(nb)` (strict mode only) is the `MalformedInputException` input length.
fn string_decode_tail(src: &[u8], start: usize, replace: bool, out: &mut String) -> Result<(), usize> {
    let sl = src.len();
    let mut sp = start;
    while sp < sl {
        let b1 = sb(src[sp]);
        sp += 1;
        if b1 >= 0 {
            out.push(b1 as u8 as char);
        } else if (b1 >> 5) == -2 && (b1 & 0x1e) != 0 {
            if sp < sl {
                let b2 = sb(src[sp]);
                sp += 1;
                if is_not_continuation(b2) {
                    if !replace {
                        return Err(1);
                    }
                    out.push(REPL);
                    sp -= 1;
                } else {
                    out.push(decode2(b1, b2));
                }
                continue;
            }
            if !replace {
                return Err(1); // underflow
            }
            out.push(REPL);
            break;
        } else if (b1 >> 4) == -2 {
            if sp + 1 < sl {
                let b2 = sb(src[sp]);
                let b3 = sb(src[sp + 1]);
                sp += 2;
                if is_malformed3(b1, b2, b3) {
                    if !replace {
                        return Err(3);
                    }
                    out.push(REPL);
                    sp -= 3;
                    sp += malformed3(src, sp);
                } else {
                    let c = decode3(b1, b2, b3);
                    if is_surrogate(c) {
                        if !replace {
                            return Err(3);
                        }
                        out.push(REPL);
                    } else {
                        out.push(char::from_u32(c).unwrap_or(REPL));
                    }
                }
                continue;
            }
            if sp < sl && is_malformed3_2(b1, sb(src[sp])) {
                if !replace {
                    return Err(2);
                }
                out.push(REPL);
                continue;
            }
            if !replace {
                return Err(1);
            }
            out.push(REPL);
            break;
        } else if (b1 >> 3) == -2 {
            if sp + 2 < sl {
                let b2 = sb(src[sp]);
                let b3 = sb(src[sp + 1]);
                let b4 = sb(src[sp + 2]);
                sp += 3;
                let uc = decode4(b1, b2, b3, b4);
                if is_malformed4(b2, b3, b4) || !is_supplementary(uc) {
                    if !replace {
                        return Err(4);
                    }
                    out.push(REPL);
                    sp -= 4;
                    sp += malformed4(src, sp);
                } else {
                    out.push(char::from_u32(uc).unwrap_or(REPL));
                }
                continue;
            }
            let b1u = b1 & 0xff;
            if b1u > 0xf4 || (sp < sl && is_malformed4_2(b1u, src[sp] as i32)) {
                if !replace {
                    return Err(1);
                }
                out.push(REPL);
                continue;
            }
            if !replace {
                return Err(1);
            }
            sp += 1;
            out.push(REPL);
            if sp < sl && is_malformed4_3(sb(src[sp])) {
                continue;
            }
            break;
        } else {
            if !replace {
                return Err(1);
            }
            out.push(REPL);
        }
    }
    Ok(())
}

fn string_decode(bytes: &[u8], replace: bool) -> Result<String, usize> {
    match std::str::from_utf8(bytes) {
        Ok(s) => Ok(s.to_string()),
        Err(e) => {
            let valid = e.valid_up_to();
            let mut out = String::with_capacity(bytes.len() + 3);
            out.push_str(std::str::from_utf8(&bytes[..valid]).unwrap_or_default());
            string_decode_tail(bytes, valid, replace, &mut out)?;
            Ok(out)
        }
    }
}

/// Java `new String(bytes, StandardCharsets.UTF_8)` (JDK 25 `String.decodeUTF8_UTF16` with
/// replacement): every malformed sequence becomes one U+FFFD, with the JDK's sequence lengths
/// (e.g. `ED A0 80`, a UTF-8-encoded surrogate, is one U+FFFD, three in Rust's
/// `String::from_utf8_lossy`). `InputStreamReader` + `BufferedReader.readLine` give the same
/// result line by line.
pub fn decode_lossy(bytes: &[u8]) -> String {
    string_decode(bytes, true).unwrap_or_default()
}

/// Java's strict UTF-8 decoding, `String.newStringNoRepl(bytes, UTF_8)` (`Files.readString`):
/// `Err(n)` is the `MalformedInputException` of the first malformed sequence,
/// `Input length = n`.
pub fn decode_strict(bytes: &[u8]) -> Result<String, usize> {
    string_decode(bytes, false)
}

/// The `java.io.IOException` a malformed-input failure surfaces as (`MalformedInputException`).
pub(crate) fn malformed_input(len: usize) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, format!("Input length = {len}"))
}

/// Where a `CharsetDecoder` pass over a buffer stopped (Java `CoderResult`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DecoderStop {
    /// Everything decoded.
    Complete,
    /// The tail from the returned position is an incomplete sequence: more input is needed
    /// (at end of input it becomes `malformedForLength(remaining)`).
    Underflow,
    /// `CoderResult.malformedForLength(n)` at the returned position.
    Malformed(usize),
}

/// One `UTF_8.Decoder.decodeArrayLoop` pass (not end of input) over `src`: the number of leading
/// bytes that decode to complete characters (always a valid UTF-8 prefix) and why it stopped.
pub(crate) fn decoder_scan(src: &[u8]) -> (usize, DecoderStop) {
    let e = match std::str::from_utf8(src) {
        Ok(_) => return (src.len(), DecoderStop::Complete),
        Err(e) => e,
    };
    let sp = e.valid_up_to();
    let rem = src.len() - sp;
    let b1 = sb(src[sp]);
    let at = |i: usize| sb(src[sp + i]);
    let stop = if (b1 >> 5) == -2 && (b1 & 0x1e) != 0 {
        if rem < 2 {
            DecoderStop::Underflow
        } else {
            // A valid pair would not be an error position; only a bad continuation remains.
            DecoderStop::Malformed(1)
        }
    } else if (b1 >> 4) == -2 {
        if rem < 3 {
            if rem > 1 && is_malformed3_2(b1, at(1)) {
                DecoderStop::Malformed(1)
            } else {
                DecoderStop::Underflow
            }
        } else if is_malformed3(b1, at(1), at(2)) {
            // malformedN(src, 3)
            let b2 = at(1);
            DecoderStop::Malformed(if (b1 == sb(0xe0) && (b2 & 0xe0) == 0x80) || is_not_continuation(b2) { 1 } else { 2 })
        } else {
            // A surrogate code point (`ED A0..BF xx`).
            DecoderStop::Malformed(3)
        }
    } else if (b1 >> 3) == -2 {
        if rem < 4 {
            let b1u = b1 & 0xff;
            if b1u > 0xf4 || (rem > 1 && is_malformed4_2(b1u, src[sp + 1] as i32)) {
                DecoderStop::Malformed(1)
            } else if rem > 2 && is_malformed4_3(at(2)) {
                DecoderStop::Malformed(2)
            } else {
                DecoderStop::Underflow
            }
        } else {
            // isMalformed4 or not a supplementary code point: malformedN(src, 4).
            DecoderStop::Malformed(malformed4(src, sp))
        }
    } else {
        DecoderStop::Malformed(1)
    };
    (sp, stop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lossy_matches_java_string_replacement() {
        // Observed from the Java reference (HTTP body of these bytes).
        let b = b"ok \xc3\xa9 bad \xff \xed\xa0\x80 trunc \xf0\x9f\x98";
        assert_eq!(decode_lossy(b), "ok \u{e9} bad \u{FFFD} \u{FFFD} trunc \u{FFFD}");
        assert_eq!(decode_lossy(b"\xc3\x28"), "\u{FFFD}(");
        assert_eq!(decode_lossy(b"\xe4\xb8\x41"), "\u{FFFD}A");
        assert_eq!(decode_lossy(b"\xe0\x80\x80"), "\u{FFFD}\u{FFFD}\u{FFFD}");
        assert_eq!(decode_lossy(b"\xf0\x9f\x98\x41"), "\u{FFFD}A");
        assert_eq!(decode_lossy(b"\xf0\x9f"), "\u{FFFD}");
        assert_eq!(decode_lossy(b"\xf0\x41"), "\u{FFFD}A");
        assert_eq!(decode_lossy("héllo 😀".as_bytes()), "héllo 😀");
    }

    #[test]
    fn strict_lengths_follow_string_decoder() {
        assert_eq!(decode_strict(b"\xc3\x28"), Err(1));
        assert_eq!(decode_strict(b"\xe4\xb8\x41"), Err(3));
        assert_eq!(decode_strict(b"\xe4\x41"), Err(2));
        assert_eq!(decode_strict(b"\xe4"), Err(1));
        assert_eq!(decode_strict(b"\xed\xa0\x80"), Err(3));
        assert_eq!(decode_strict(b"\xf0\x9f\x98\x41"), Err(4));
        assert_eq!(decode_strict(b"\xf0\x9f\x98"), Err(1));
        assert_eq!(decode_strict(b"\xff"), Err(1));
        assert_eq!(decode_strict(b"ok"), Ok("ok".to_string()));
    }

    /// Hex bytes → the code points of Java's `new String(bytes, UTF_8)` (JDK 25; `BufferedReader`
    /// over `InputStreamReader` gives the same for a line).
    #[test]
    fn lossy_matches_jdk_25_vectors() {
        const JDK: &[(&str, &str)] = &[
            ("41", "0041"),
            ("C3A9", "00E9"),
            ("E282AC", "20AC"),
            ("F09F9880", "1F600"),
            ("FF", "FFFD"),
            ("80", "FFFD"),
            ("C0", "FFFD"),
            ("C080", "FFFD FFFD"),
            ("C1BF", "FFFD FFFD"),
            ("C2", "FFFD"),
            ("C241", "FFFD 0041"),
            ("C2C3A9", "FFFD 00E9"),
            ("E0", "FFFD"),
            ("E080", "FFFD FFFD"),
            ("E08080", "FFFD FFFD FFFD"),
            ("E09F80", "FFFD FFFD FFFD"),
            ("E0A0", "FFFD"),
            ("E0A080", "0800"),
            ("E0A041", "FFFD 0041"),
            ("E28241", "FFFD 0041"),
            ("E282", "FFFD"),
            ("E241", "FFFD 0041"),
            ("ED", "FFFD"),
            ("EDA0", "FFFD"),
            ("EDA080", "FFFD"),
            ("EDBFBF", "FFFD"),
            ("ED9FBF", "D7FF"),
            ("EDA041", "FFFD 0041"),
            ("ED41", "FFFD 0041"),
            ("EDA0ED", "FFFD FFFD"),
            ("EDA080EDB080", "FFFD FFFD"),
            ("EFBF", "FFFD"),
            ("EFBFBF", "FFFF"),
            ("F0", "FFFD"),
            ("F09F", "FFFD"),
            ("F09F98", "FFFD"),
            ("F09F9841", "FFFD 0041"),
            ("F09F41", "FFFD 0041"),
            ("F041", "FFFD 0041"),
            ("F080", "FFFD FFFD"),
            ("F08080", "FFFD FFFD FFFD"),
            ("F0808080", "FFFD FFFD FFFD FFFD"),
            ("F08FBFBF", "FFFD FFFD FFFD FFFD"),
            ("F090808041", "10000 0041"),
            ("F4", "FFFD"),
            ("F48F", "FFFD"),
            ("F48FBFBF", "10FFFF"),
            ("F490", "FFFD FFFD"),
            ("F4908080", "FFFD FFFD FFFD FFFD"),
            ("F5", "FFFD"),
            ("F58080", "FFFD FFFD FFFD"),
            ("F5808080", "FFFD FFFD FFFD FFFD"),
            ("F7BFBFBF", "FFFD FFFD FFFD FFFD"),
            ("F888808080", "FFFD FFFD FFFD FFFD FFFD"),
            ("FF41", "FFFD 0041"),
            ("41FF42", "0041 FFFD 0042"),
            ("61EDA0", "0061 FFFD"),
            ("61F09F", "0061 FFFD"),
            ("F0E282AC", "FFFD 20AC"),
            ("E2F09F9880", "FFFD 1F600"),
            ("EDA0F09F9880", "FFFD 1F600"),
            ("F1808080", "40000"),
            ("F1BFBF", "FFFD"),
            ("F18041", "FFFD 0041"),
            ("E180", "FFFD"),
            ("EC80", "FFFD"),
            ("ED8080", "D000"),
        ];
        for (hex, want) in JDK {
            let bytes: Vec<u8> =
                (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
            let got: Vec<String> = decode_lossy(&bytes).chars().map(|c| format!("{:04X}", u32::from(c))).collect();
            assert_eq!(got.join(" "), *want, "{hex}");
        }
    }

    /// Hex bytes → JDK 25 `Files.readString`'s `MalformedInputException` input length.
    #[test]
    fn strict_lengths_match_jdk_25_vectors() {
        const JDK: &[(&str, usize)] = &[
            ("FF", 1),
            ("80", 1),
            ("C0", 1),
            ("C080", 1),
            ("C2", 1),
            ("C241", 1),
            ("E0", 1),
            ("E080", 2),
            ("E08080", 3),
            ("E0A0", 1),
            ("E0A041", 3),
            ("E28241", 3),
            ("E282", 1),
            ("E241", 2),
            ("ED", 1),
            ("EDA0", 1),
            ("EDA080", 3),
            ("EDA041", 3),
            ("EDA0ED", 3),
            ("F0", 1),
            ("F09F", 1),
            ("F09F98", 1),
            ("F09F9841", 4),
            ("F09F41", 1),
            ("F041", 1),
            ("F080", 1),
            ("F0808080", 4),
            ("F4908080", 4),
            ("F5", 1),
            ("F5808080", 4),
            ("F8", 1),
            ("41FF", 1),
            ("4142C3", 1),
            ("F48F", 1),
            ("F490", 1),
            ("E1", 1),
            ("E180", 1),
            ("EC80", 1),
            ("F1BF", 1),
            ("F18041", 1),
        ];
        for (hex, len) in JDK {
            let bytes: Vec<u8> =
                (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
            assert_eq!(decode_strict(&bytes), Err(*len), "{hex}");
        }
        assert_eq!(decode_strict("a한😀".as_bytes()), Ok("a한😀".to_string()));
    }

    #[test]
    fn decoder_scan_follows_charset_decoder() {
        assert_eq!(decoder_scan(b"ab\xc3\x28"), (2, DecoderStop::Malformed(1)));
        assert_eq!(decoder_scan(b"\xe4\xb8\x41"), (0, DecoderStop::Malformed(2)));
        assert_eq!(decoder_scan(b"\xe4\x41"), (0, DecoderStop::Malformed(1)));
        assert_eq!(decoder_scan(b"x\xe4\xb8"), (1, DecoderStop::Underflow));
        assert_eq!(decoder_scan(b"\xed\xa0"), (0, DecoderStop::Underflow));
        assert_eq!(decoder_scan(b"\xed\xa0\x80"), (0, DecoderStop::Malformed(3)));
        assert_eq!(decoder_scan(b"\xf0\x9f\x98\x41"), (0, DecoderStop::Malformed(3)));
        assert_eq!(decoder_scan(b"\xf0\x9f\x41"), (0, DecoderStop::Malformed(2)));
        assert_eq!(decoder_scan(b"\xf0\x9f\x98"), (0, DecoderStop::Underflow));
        assert_eq!(decoder_scan(b"\xf5\x80"), (0, DecoderStop::Malformed(1)));
        assert_eq!(decoder_scan(b"\x80"), (0, DecoderStop::Malformed(1)));
        assert_eq!(decoder_scan("é".as_bytes()), (2, DecoderStop::Complete));
    }
}
