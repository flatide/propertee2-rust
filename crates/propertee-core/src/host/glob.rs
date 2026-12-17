//! The name patterns of `LIST_DIR` and `LIST_DIR_NAMES` (spec v0.27.0): Java's glob path
//! matcher, `FileSystems.getDefault().getPathMatcher("glob:" + pattern)` on a Unix file system.
//!
//! Java has no glob matcher of its own. `sun.nio.fs.Globs.toUnixRegexPattern` rewrites the glob
//! as a regular expression — `*` is `[^/]*`, `?` is `[^/]`, `[abc]` is `[[^/]&&[abc]]`, `{a,b}`
//! is `(?:(?:a)|(?:b))` — and `java.util.regex.Pattern` compiles it and matches the whole name.
//! The rewrite checks little: inside `[…]` it escapes `\`, `[` and `&&` but not the end of a
//! range, and it never looks at `]` after `[`. What the glob then means is what `Pattern` reads
//! in the expression: `[]a]` and `[!]` are unclosed classes, `[A-\]` too (the backslash escapes
//! the `]`), `[A-\\d]` holds the digits and `[A-\Q]` starts a quotation. So this module is that
//! pipeline — the rewrite (`to_unix_regex`) and then `regex`, the parser and the matcher of
//! `Pattern` for what such an expression can hold — and not a matcher written from the glob
//! syntax: a pattern is accepted, rejected (with the description Java gives) and matched as the
//! jar does it. No regular expression engine is involved.
//!
//! The JDK's matcher differs by platform, and so does [`Glob::new`]:
//! - on Linux (`UnixFileSystem.compilePathMatchPattern`) the expression is compiled as it is:
//!   [`Glob::plain`], a matcher of code points;
//! - on macOS (`MacOSXFileSystem`) it is compiled with `Pattern.CANON_EQ`: [`Glob::canonical`].
//!   `Pattern` first rewrites the expression (outside the classes a group of the canonical
//!   forms of each grapheme cluster, inside them NFC) and every class, `?` and `*` then matches
//!   a grapheme cluster by its composed form: `한*` finds the name whether it is stored composed
//!   or as jamo, and `?` takes `e` + U+0301 as one character — but a cluster with no composed
//!   form of one character (`x` + U+0301, an emoji with a skin tone, `\r\n`) matches no class
//!   at all, so on macOS `*.txt` does not list such a name, and since Java 0.56.0 `*` alone
//!   does not either (`LIST_DIR` without a pattern does; before 0.56.0 Java built no matcher
//!   for `*` and listed everything). The module `canon` has the details, and the oddities.
//!
//! A `LIST_DIR` pattern can hold several globs (spec v0.42.0): [`NamePattern`] splits it and
//! matches a name against each.
//!
//! [`NamePattern`]: super::NamePattern
//!
//! Deviations from Java, all in patterns whose expression is read as something else than the
//! glob says, or that Java cannot get through:
//! - `\N{name}` after a backslash that ends a range names a character in Java; the Unicode
//!   names are not here, so every name is `Unknown character name [name]`;
//! - `\p{…}` reached the same way is a character property in Java; here every property is
//!   unknown (`Unknown character property name {…}`, `Unknown Unicode property {…}`);
//! - Java parses by recursion and gives up where its stack ends: `Stack overflow during pattern
//!   compilation`, a few thousand classes or groups deep (a pattern the builtins' check let
//!   through can still fail where the directory stream compiles it again, a few frames deeper,
//!   and that ends the run). Here classes and groups nest without a limit. A class nested in a
//!   glob's class is never closed, so that pattern is an error either way, but groups can be
//!   closed: such a pattern is matched here;
//! - Java matches by recursion: a pattern of tens of thousands of `*` ends its run with a
//!   `StackOverflowError`, and `*a*a*a*…b` takes it exponential time; matching here does neither;
//! - with canonical equivalence, a character followed by more than twelve combining marks
//!   outside a class ends Java's run with `OutOfMemoryError: Pattern too complex`; here that is
//!   the pattern's syntax error, as it is for a cluster with more than 50,000 canonical forms.
//!
// wasm32 has no `Glob::canonical`: there the link goes to the type.
#![cfg_attr(target_arch = "wasm32", doc = "[`Glob::canonical`]: Glob")]

mod canon;
mod regex;
mod tables;

use std::fmt;

/// A compiled name pattern (Java `PathMatcher` for a `glob:` pattern).
///
/// ```
/// use propertee_core::host::Glob;
///
/// let glob = Glob::plain("*.{ice,tee}").unwrap();
/// assert!(glob.matches(".hidden.ice")); // `*` also matches a leading dot
/// assert!(!glob.matches("data.txt"));
/// assert_eq!(Glob::plain("[a-").unwrap_err().description(), "Missing ']");
/// ```
#[derive(Debug)]
pub struct Glob {
    program: regex::Program,
}

/// Why a pattern is not a glob: Java's `PatternSyntaxException.getDescription()`, the text
/// after `LIST_DIR() invalid pattern <pattern>: `.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobError {
    description: String,
}

impl GlobError {
    /// The description, such as `Missing '}` or `Unclosed character class`.
    pub fn description(&self) -> &str {
        &self.description
    }
}

impl fmt::Display for GlobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.description)
    }
}

impl std::error::Error for GlobError {}

impl Glob {
    /// The matcher Java's default file system gives on this platform: [`Glob::canonical`] on
    /// macOS, [`Glob::plain`] everywhere else.
    ///
    // wasm32 has no `Glob::canonical`: there the link goes to the type.
    #[cfg_attr(target_arch = "wasm32", doc = "[`Glob::canonical`]: Glob")]
    pub fn new(pattern: &str) -> Result<Glob, GlobError> {
        Glob::compile(pattern, cfg!(target_os = "macos"))
    }

    /// The Linux JDK's matcher: the pattern's expression compiled without flags.
    pub fn plain(pattern: &str) -> Result<Glob, GlobError> {
        Glob::compile(pattern, false)
    }

    /// The macOS JDK's matcher: the pattern's expression compiled with `Pattern.CANON_EQ`. Not
    /// on wasm32 (its Unicode tables are left out of that build).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn canonical(pattern: &str) -> Result<Glob, GlobError> {
        Glob::compile(pattern, true)
    }

    fn compile(pattern: &str, canon_eq: bool) -> Result<Glob, GlobError> {
        let glob: Vec<u16> = pattern.encode_utf16().collect();
        to_unix_regex(&glob)
            .map_err(str::to_string)
            .and_then(|expr| regex::Program::compile(&expr, canon_eq))
            .map(|program| Glob { program })
            .map_err(|description| GlobError { description })
    }

    /// Whether the whole of `name` matches (Java `PathMatcher.matches` of a path whose string
    /// is `name`).
    pub fn matches(&self, name: &str) -> bool {
        let points: Vec<u32> = name.chars().map(u32::from).collect();
        self.program.matches(&points)
    }
}

/// Java `Globs.regexMetaChars`.
fn is_regex_meta(c: u16) -> bool {
    u8::try_from(c).is_ok_and(|b| b".^$+{[]|()".contains(&b))
}

/// Java `Globs.globMetaChars`.
fn is_glob_meta(c: u16) -> bool {
    u8::try_from(c).is_ok_and(|b| b"\\*?[{".contains(&b))
}

/// Java `sun.nio.fs.Globs.toUnixRegexPattern`: the regular expression of a glob, or the
/// description of the glob's syntax error. Both are UTF-16 code units, as Java walks them: a
/// range compares units (`c < last`), and `EOL`, what Java reads past the end, is the unit 0, so
/// a NUL in the pattern ends a range like the end of the pattern does.
fn to_unix_regex(glob: &[u16]) -> Result<Vec<u16>, &'static str> {
    const EOL: u16 = 0;
    let unit = |c: char| c as u16;
    let next = |i: usize| glob.get(i).copied().unwrap_or(EOL);
    fn append(regex: &mut Vec<u16>, text: &str) {
        regex.extend(text.encode_utf16());
    }

    let mut in_group = false;
    let mut regex: Vec<u16> = vec![unit('^')];
    let mut i = 0;
    while i < glob.len() {
        let mut c = glob[i];
        i += 1;
        match char::from_u32(u32::from(c)) {
            Some('\\') => {
                // escape special characters
                if i == glob.len() {
                    return Err("No character to escape");
                }
                let escaped = glob[i];
                i += 1;
                if is_glob_meta(escaped) || is_regex_meta(escaped) {
                    regex.push(unit('\\'));
                }
                regex.push(escaped);
            }
            Some('[') => {
                // don't match name separator in class
                append(&mut regex, "[[^/]&&[");
                if next(i) == unit('^') {
                    // escape the regex negation char if it appears
                    append(&mut regex, "\\^");
                    i += 1;
                } else {
                    // negation
                    if next(i) == unit('!') {
                        regex.push(unit('^'));
                        i += 1;
                    }
                    // hyphen allowed at start
                    if next(i) == unit('-') {
                        regex.push(unit('-'));
                        i += 1;
                    }
                }
                let mut has_range_start = false;
                let mut last: u16 = 0;
                while i < glob.len() {
                    c = glob[i];
                    i += 1;
                    if c == unit(']') {
                        break;
                    }
                    if c == unit('/') {
                        return Err("Explicit 'name separator' in class");
                    }
                    if c == unit('\\') || c == unit('[') || (c == unit('&') && next(i) == unit('&')) {
                        // escape '\', '[' or "&&" for regex class
                        regex.push(unit('\\'));
                    }
                    regex.push(c);
                    if c == unit('-') {
                        if !has_range_start {
                            return Err("Invalid range");
                        }
                        c = next(i);
                        i += 1;
                        if c == EOL || c == unit(']') {
                            break;
                        }
                        if c < last {
                            return Err("Invalid range");
                        }
                        regex.push(c);
                        has_range_start = false;
                    } else {
                        has_range_start = true;
                        last = c;
                    }
                }
                if c != unit(']') {
                    return Err("Missing ']");
                }
                append(&mut regex, "]]");
            }
            Some('{') => {
                if in_group {
                    return Err("Cannot nest groups");
                }
                append(&mut regex, "(?:(?:");
                in_group = true;
            }
            Some('}') if in_group => {
                append(&mut regex, "))");
                in_group = false;
            }
            Some(',') if in_group => append(&mut regex, ")|(?:"),
            Some('*') => {
                if next(i) == unit('*') {
                    // crosses directory boundaries
                    append(&mut regex, ".*");
                    i += 1;
                } else {
                    // within directory boundary
                    append(&mut regex, "[^/]*");
                }
            }
            Some('?') => append(&mut regex, "[^/]"),
            _ => {
                if is_regex_meta(c) {
                    regex.push(unit('\\'));
                }
                regex.push(c);
            }
        }
    }
    if in_group {
        return Err("Missing '}");
    }
    regex.push(unit('$'));
    Ok(regex)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn regex(glob: &str) -> Result<String, &'static str> {
        let units: Vec<u16> = glob.encode_utf16().collect();
        to_unix_regex(&units).map(|r| String::from_utf16(&r).unwrap())
    }

    /// `Globs.toUnixRegexPattern` (called through reflection on JDK 25) gave these.
    #[test]
    fn the_expression_of_a_glob() {
        assert_eq!(regex("*.{ice,tee}").unwrap(), r"^[^/]*\.(?:(?:ice)|(?:tee))$");
        assert_eq!(regex("a?b**c").unwrap(), "^a[^/]b.*c$");
        assert_eq!(regex("[!.a-c]*").unwrap(), "^[[^/]&&[^.a-c]][^/]*$");
        assert_eq!(regex("[^a][-a][!-a]").unwrap(), r"^[[^/]&&[\^a]][[^/]&&[-a]][[^/]&&[^-a]]$");
        assert_eq!(regex(r"\[x].ice\a\*").unwrap(), r"^\[x\]\.icea\*$");
        assert_eq!(regex(r"[a\[&&&b-]").unwrap(), r"^[[^/]&&[a\\\[\&\&&b-]]$");
        assert_eq!(regex("[A-\\Q]").unwrap(), "^[[^/]&&[A-\\Q]]$"); // the end of a range is not escaped
        assert_eq!(regex("a,b}{,}").unwrap(), "^a,b}(?:(?:)|(?:))$");
        assert_eq!(regex("a/b").unwrap(), "^a/b$");
        assert_eq!(regex("(a|b)+$.^").unwrap(), r"^\(a\|b\)\+\$\.\^$");
    }

    #[test]
    fn the_syntax_errors_of_a_glob() {
        for (glob, description) in [
            ("\\", "No character to escape"),
            ("ab\\", "No character to escape"),
            ("[a/b]", "Explicit 'name separator' in class"),
            ("[b-a]", "Invalid range"),
            ("[--a]", "Invalid range"),
            ("[a-b-c]", "Invalid range"),
            ("[^-a]", "Invalid range"),
            ("[a", "Missing ']"),
            ("[", "Missing ']"),
            ("[a-", "Missing ']"),
            ("[a-\0b]", "Missing ']"), // a NUL where a range would end reads as the end of the pattern
            ("{a,{b}}", "Cannot nest groups"),
            ("{a", "Missing '}"),
            ("[\u{e000}-\u{1f600}]", "Invalid range"), // UTF-16 units: 0xD83D < 0xE000
        ] {
            assert_eq!(regex(glob), Err(description), "{glob:?}");
        }
        // the range ends at the low surrogate: 0xDE00 <= 0xFFFF, though U+1F600 > U+FFFF
        assert!(regex("[\u{1f600}-\u{ffff}]").is_ok());
        assert_eq!(Glob::plain("[\u{1f600}-\u{ffff}]").unwrap_err().description(), "Illegal character range");
    }
}
