//! Small Java-library behaviours the CLI relies on for byte-exact texts: `String.trim`,
//! `Integer.parseInt`, `Double.toString`, `String.valueOf` of parsed JSON values, UTF-8 decoding
//! with replacement (`new String(bytes, UTF_8)`), and the `java.nio.file.Path` renderings
//! (`toAbsolutePath().normalize()`, `toRealPath()`, `getFileName()`).

use propertee_core::value::Value;
use std::path::{Path, PathBuf};

/// Java `new String(bytes, UTF_8)` (JDK `String.decodeUTF8_UTF16` with replacement): every
/// malformed sequence becomes one U+FFFD, with the JDK's sequence lengths. The launcher decodes
/// the command line this way, `InputStreamReader` + `BufferedReader.readLine` give the same
/// result line by line (stdin of the REPL), and `Dap.readMessage` decodes frame bodies with it.
/// The core's decoder ([`propertee_core::host::default::jstring::decode_lossy`], checked there
/// against JDK 25).
pub fn decode_utf8(src: &[u8]) -> String {
    propertee_core::host::default::jstring::decode_lossy(src)
}

/// Java `Files.readString(path, UTF_8)`'s strict decoding (`String.newStringNoRepl`): `Err(n)` is
/// the `MalformedInputException` of the first malformed sequence, `Input length = n`
/// ([`propertee_core::host::default::jstring::decode_strict`]).
pub fn decode_utf8_strict(src: &[u8]) -> Result<String, usize> {
    propertee_core::host::default::jstring::decode_strict(src)
}

/// Java `String.trim()`: strips every char `<= U+0020` from both ends (not Unicode whitespace).
pub fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// Java `Character.isWhitespace` (used by `String.stripTrailing`).
pub fn is_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | '\u{001C}'..='\u{001F}' | ' ' | '\u{1680}'
            | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{205F}' | '\u{3000}'
    )
}

/// Java `Character.digit(c, 10)`: the BMP decimal digits (Unicode `Nd`, JDK 25), each run ten
/// consecutive code points from its zero. A supplementary digit is two UTF-16 units in Java,
/// neither of them a digit.
fn digit10(c: char) -> Option<u32> {
    const ZEROS: [u32; 37] = [
        0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66, 0xDE6, 0xE50, 0xED0,
        0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620,
        0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
    ];
    let u = c as u32;
    let i = ZEROS.partition_point(|&z| z <= u);
    let d = u - ZEROS[i.checked_sub(1)?];
    (d < 10).then_some(d)
}

/// Java `Integer.parseInt(s)`: an optional `+`/`-`, then at least one decimal digit (any BMP
/// `Nd` digit), within `int` range. `Err` is the `NumberFormatException` message.
pub fn parse_int(s: &str) -> Result<i32, String> {
    let error = || format!("For input string: \"{s}\"");
    let mut chars = s.chars().peekable();
    let negative = match chars.peek() {
        Some('-') => {
            chars.next();
            true
        }
        Some('+') => {
            chars.next();
            false
        }
        _ => false,
    };
    let mut value: i64 = 0;
    let mut any = false;
    for c in chars {
        let d = digit10(c).ok_or_else(error)?;
        value = value * 10 + i64::from(d);
        if value > i64::from(i32::MAX) + 1 {
            return Err(error());
        }
        any = true;
    }
    if !any {
        return Err(error());
    }
    let value = if negative { -value } else { value };
    i32::try_from(value).map_err(|_| error())
}

/// Java `Double.toString(d)` (JDK 19+ shortest digits): plain notation with at least one
/// fractional digit for magnitudes in `[1e-3, 1e7)`, else `d.dddE±n`.
///
/// The digits are Rust's shortest round-trip digits; JDK's tie-to-even and two-digit subnormal
/// rules (which differ only for a handful of extreme values) are not reproduced.
pub fn double_to_string(d: f64) -> String {
    if d.is_nan() {
        return "NaN".to_string();
    }
    if d.is_infinite() {
        return if d > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if d == 0.0 {
        return if d.is_sign_negative() { "-0.0" } else { "0.0" }.to_string();
    }
    let sign = if d < 0.0 { "-" } else { "" };
    let a = d.abs();
    // `{:e}`: "d.ddde±x" with the shortest round-tripping digits.
    let sci = format!("{a:e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let k = digits.len() as i32;
    // value = 0.digits × 10^n
    let n = exp + 1;
    if (1e-3..1e7).contains(&a) {
        let body = if n >= k {
            format!("{digits}{}.0", "0".repeat((n - k) as usize))
        } else if n > 0 {
            format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
        } else {
            format!("0.{}{digits}", "0".repeat((-n) as usize))
        };
        return format!("{sign}{body}");
    }
    let rest = if k > 1 { &digits[1..] } else { "0" };
    format!("{sign}{}.{rest}E{}", &digits[..1], n - 1)
}

/// Java `String.valueOf(o)` for a value produced by `JsonParser` (`null` = an absent key):
/// strings as is, `Double.toString` decimals, `AbstractMap`/`AbstractCollection` `toString`
/// for containers (`{k=v, …}`, `[a, b]`).
pub fn value_of(v: Option<&Value>) -> String {
    let mut out = String::new();
    match v {
        None => out.push_str("null"),
        Some(v) => push_value_of(v, &mut out),
    }
    out
}

fn push_value_of(v: &Value, out: &mut String) {
    match v {
        Value::Str(s) => out.push_str(s),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Dec(d) => out.push_str(&double_to_string(*d)),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Null => out.push_str("null"),
        Value::Object(o) => {
            out.push('{');
            for (i, (k, v)) in o.entries().iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(k);
                out.push('=');
                push_value_of(v, out);
            }
            out.push('}');
        }
        Value::Array(items) => match items.to_vec() {
            Ok(items) => push_list(&items, out),
            Err(_) => out.push_str("[]"),
        },
    }
}

fn push_list(items: &[Value], out: &mut String) {
    out.push('[');
    for (i, v) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        push_value_of(v, out);
    }
    out.push(']');
}

/// `Path.toString()` of a path the JDK got from the OS (the current directory, a real path): its
/// bytes decoded like `sun.jnu.encoding` UTF-8 ([`decode_utf8`]).
pub fn os_path_string(path: &Path) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        decode_utf8(path.as_os_str().as_bytes())
    }
    #[cfg(not(unix))]
    {
        path.to_string_lossy().into_owned()
    }
}

/// `Path.of(s).toString()`: repeated slashes collapsed, a trailing slash dropped.
pub fn path_string(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        if c == '/' && out.ends_with('/') {
            continue;
        }
        out.push(c);
    }
    if out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    out
}

/// `Path.of(path).toAbsolutePath().normalize()` (lexical `.`/`..` folding against the current
/// directory, symlinks untouched).
pub fn absolute_normalized(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map(|d| d.join(path)).unwrap_or_else(|_| path.to_path_buf())
    };
    let mut names: Vec<String> = Vec::new();
    for part in path_string(&os_path_string(&abs)).split('/') {
        match part {
            "" | "." => {}
            ".." => {
                names.pop();
            }
            name => names.push(name.to_string()),
        }
    }
    PathBuf::from(format!("/{}", names.join("/")))
}

/// [`absolute_normalized`] as a string.
pub fn absolute_normalized_string(path: &str) -> String {
    os_path_string(&absolute_normalized(Path::new(path)))
}

/// `Path.getParent()` of an absolute normalized path (`/` for a top-level entry).
pub fn parent_of(path: &Path) -> PathBuf {
    path.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("/"))
}

/// Java `Dap.canonicalSourceId`: `<…>` ids as is; else the real path, or the absolute normalized
/// path when it cannot be resolved. `Err` is the `InvalidPathException` message of a path with a
/// NUL character (Java throws it from `Path.of`).
pub fn canonical_source_id(path: &str) -> Result<String, String> {
    if path.starts_with('<') {
        return Ok(path.to_string());
    }
    if path.contains('\0') {
        return Err(format!("Nul character not allowed: {path}"));
    }
    let normalized = absolute_normalized(Path::new(path));
    Ok(match std::fs::canonicalize(&normalized) {
        Ok(real) => os_path_string(&real),
        Err(_) => os_path_string(&normalized),
    })
}

/// `Path.of(path).getFileName().toString()`: the last name element (`""` when there is none).
pub fn file_name(path: &str) -> String {
    path.split('/').rev().find(|s| !s.is_empty()).unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The CLI's decoding is the core's JDK-exact decoder (whose tests hold the JDK 25 vectors):
    /// a few of them through the CLI's entry points.
    #[test]
    fn decoding_is_the_cores_jdk_decoder() {
        assert_eq!(decode_utf8(b"ok \xc3\xa9 \xed\xa0\x80 \xf0\x9f\x98"), "ok \u{e9} \u{FFFD} \u{FFFD}");
        assert_eq!(decode_utf8(b"\xe0\x80\x80"), "\u{FFFD}\u{FFFD}\u{FFFD}");
        assert_eq!(decode_utf8(b"\xf4\x90\x80\x80A"), "\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}A");
        assert_eq!(decode_utf8_strict(b"\xe4\xb8\x41"), Err(3));
        assert_eq!(decode_utf8_strict(b"\xf0\x9f\x98"), Err(1));
        assert_eq!(decode_utf8_strict("a한😀".as_bytes()), Ok("a한😀".to_string()));
    }

    #[test]
    fn trim_is_javas() {
        assert_eq!(trim("  \t:b 3 \u{1}"), ":b 3");
        assert_eq!(trim("\u{a0}x\u{a0}"), "\u{a0}x\u{a0}"); // NBSP is > U+0020: kept
        assert_eq!(trim(""), "");
    }

    #[test]
    fn parse_int_is_javas() {
        assert_eq!(parse_int("5"), Ok(5));
        assert_eq!(parse_int("+4"), Ok(4));
        assert_eq!(parse_int("-3"), Ok(-3));
        assert_eq!(parse_int("-0"), Ok(0));
        assert_eq!(parse_int("2147483647"), Ok(i32::MAX));
        assert_eq!(parse_int("-2147483648"), Ok(i32::MIN));
        assert_eq!(parse_int("\u{663}"), Ok(3)); // ARABIC-INDIC DIGIT THREE
        assert_eq!(parse_int("\u{ff17}"), Ok(7)); // FULLWIDTH DIGIT SEVEN
        for bad in ["", "-", "+", "x", "1 ", "2147483648", "-2147483649", "99999999999", "1.0", "\u{1d7ce}"] {
            assert_eq!(parse_int(bad), Err(format!("For input string: \"{bad}\"")), "{bad:?}");
        }
    }

    #[test]
    fn double_to_string_is_javas() {
        let cases = [
            (1.5, "1.5"),
            (2.0, "2.0"),
            (1e21, "1.0E21"),
            (0.001, "0.001"),
            (1e-4, "1.0E-4"),
            (12345678.9, "1.23456789E7"),
            (1e7, "1.0E7"),
            (9999999.0, "9999999.0"),
            (-0.0, "-0.0"),
            (0.0, "0.0"),
            (1e11, "1.0E11"),
            (3.0e-10, "3.0E-10"),
            (100.25, "100.25"),
            (-2.5, "-2.5"),
            (0.1, "0.1"),
            (123456.789, "123456.789"),
        ];
        for (d, s) in cases {
            assert_eq!(double_to_string(d), s, "{d}");
        }
    }

    #[test]
    fn value_of_is_javas() {
        let v = propertee_core::value::json::parse(r#"{"k":[1,"s"],"m":{"z":null},"d":2.0,"b":true}"#).unwrap();
        assert_eq!(value_of(Some(&v)), "{k=[1, s], m={z=null}, d=2.0, b=true}");
        assert_eq!(value_of(None), "null");
        assert_eq!(value_of(Some(&Value::string("x"))), "x");
        assert_eq!(value_of(Some(&Value::array(vec![]))), "[]");
    }

    #[test]
    fn path_helpers() {
        assert_eq!(path_string("a//b/"), "a/b");
        assert_eq!(absolute_normalized(Path::new("/a/./b/../c")), PathBuf::from("/a/c"));
        assert_eq!(absolute_normalized(Path::new("/..")), PathBuf::from("/"));
        assert_eq!(parent_of(Path::new("/a.tee")), PathBuf::from("/"));
        assert_eq!(file_name("/x/y/calc.tee"), "calc.tee");
        assert_eq!(file_name("calc.tee"), "calc.tee");
        assert_eq!(file_name("/"), "");
        assert_eq!(canonical_source_id("<memory>"), Ok("<memory>".to_string()));
        assert_eq!(canonical_source_id("/no/such/dir/../x.tee"), Ok("/no/such/x.tee".to_string()));
        assert_eq!(canonical_source_id("a\0b"), Err("Nul character not allowed: a\0b".to_string()));
    }
}
