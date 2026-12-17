//! The name pattern of `LIST_DIR` and `LIST_DIR_NAMES` (Java `host/NamePattern`): one glob
//! (spec v0.27.0), or several separated by `,` or `;` (spec v0.42.0), where a name matches when
//! any one of them matches it. Each glob is this platform's [`Glob`] ([`Glob::new`]), as a single
//! pattern always was, so matching works on canonical equivalence where Java's does (macOS).

use super::{Glob, GlobError};

/// A compiled `LIST_DIR` name pattern: the [`Glob`]s of the patterns it holds.
///
/// ```
/// use propertee_core::host::NamePattern;
///
/// assert_eq!(NamePattern::split("*.png , *.jpg;{a,b}"), ["*.png", "*.jpg", "{a,b}"]);
/// let images = NamePattern::new("*.png, *.jpg").unwrap();
/// assert!(images.matches("a.jpg"));
/// assert!(!images.matches("a.txt"));
/// assert_eq!(NamePattern::new("*.txt,[a-").unwrap_err().description(), "Missing ']");
/// ```
#[derive(Debug)]
pub struct NamePattern {
    globs: Vec<Glob>,
}

impl NamePattern {
    /// The matcher for `pattern` (Java `new NamePattern(pattern)`): the error of the first of its
    /// patterns that is not well formed, if one is not. A pattern left empty is not refused here
    /// (its glob matches no name); the builtins refuse it before they list.
    pub fn new(pattern: &str) -> Result<NamePattern, GlobError> {
        let globs = NamePattern::split(pattern).iter().map(|one| Glob::new(one)).collect::<Result<_, _>>()?;
        Ok(NamePattern { globs })
    }

    /// Whether the entry name matches one of the patterns.
    pub fn matches(&self, name: &str) -> bool {
        self.globs.iter().any(|glob| glob.matches(name))
    }

    /// The patterns `pattern` holds, in order (Java `NamePattern.split`). A `,` or `;` separates
    /// two patterns unless it follows a backslash or stands inside `[...]` or `{...}`, read as
    /// the glob reads them: a backslash takes the next character, a set runs to the first `]`,
    /// and braces do not nest. Spaces next to a separator belong to neither pattern. A pattern
    /// without a separator comes back as it is; one left empty comes back as `""`.
    pub fn split(pattern: &str) -> Vec<String> {
        let chars: Vec<char> = pattern.chars().collect();
        let mut out = Vec::new();
        let mut one = String::new();
        let mut kept = 0; // the length of `one` without the spaces a separator may follow
        let mut in_braces = false;
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '\\' {
                one.push(c);
                if let Some(&next) = chars.get(i + 1) {
                    one.push(next);
                    i += 1;
                }
                kept = one.len();
            } else if c == '[' {
                let end = chars[i + 1..].iter().position(|&d| d == ']').map_or(chars.len(), |close| i + 1 + close + 1);
                one.extend(&chars[i..end]);
                i = end - 1;
                kept = one.len();
            } else if !in_braces && (c == ',' || c == ';') {
                one.truncate(kept);
                out.push(std::mem::take(&mut one));
                kept = 0;
                while chars.get(i + 1) == Some(&' ') {
                    i += 1;
                }
            } else {
                if c == '{' {
                    in_braces = true;
                } else if c == '}' {
                    in_braces = false;
                }
                one.push(c);
                if c != ' ' || in_braces {
                    kept = one.len();
                }
            }
            i += 1;
        }
        out.push(one);
        out
    }
}
