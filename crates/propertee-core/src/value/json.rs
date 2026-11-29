//! JSON parsing (Java `value/JsonParser`).
//!
//! The text is read as RFC 8259 writes it (spec v0.35.0): a number is
//! `-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?`, only space, tab, LF and CR separate tokens, a
//! control character (below U+0020) inside a string must be escaped, `\u` takes exactly four ASCII
//! hex digits, and containers nest at most [`MAX_DEPTH`] levels. Everything else is an error,
//! Java's byte for byte: `Invalid JSON: <why> at position <i>`.
//!
//! A number without fraction and exponent inside the integer range (±[`super::MAX_INTEGER`]) becomes
//! [`Value::Int`], any other [`Value::Dec`] (spec v0.33.0) — `-0` is the integer `0`, `-0.0` the
//! decimal. A numeral too large for a double is read as Infinity, as Java's `Double.valueOf`
//! reads it: the one way a non-finite decimal comes out of this module. `JSON_PARSE`,
//! `READ_JSON_FILE` and the CLI's `-p` refuse it ([`super::format::first_non_finite`]); one too
//! small to represent reads as zero. `null` is preserved as [`Value::Null`]; objects keep key
//! order (a repeated key keeps its first position and takes the last value); nothing parsed
//! carries the genuine-Result brand.
//!
//! Positions are Java string indices — UTF-16 code units — so they are exact for any text,
//! non-BMP characters included. An error at a character gives that character's position
//! (`expected ':'`, `control character in string`, `bad unicode escape`, `invalid number` where
//! the text stops being a number); `bad escape \X` gives the position after `X`, and for a
//! non-BMP `X` the one between its two UTF-16 units, where Java stops after the first.
//!
//! Java's `object()` / `array()` recursion is kept on a heap stack here, so the depth of a text
//! never reaches the native stack: [`MAX_DEPTH`] levels parse and one more fails with Java's
//! message on every target, on any thread.
//!
//! An unpaired surrogate — from a `\u` escape not followed by `\u` of the other half, or in the
//! text itself when that is a string value holding one — stays in a string value, as in Java's
//! (see [`Text`]), which prints it as `?`. An object key is ordinary text: there it is the `?`
//! (documented deviation) — so keys that differ only in unpaired surrogates are one key here,
//! `"\ud83d"` and `"\ude00"` both `"?"` (the second value replaces the first), where Java keeps two
//! keys that both print as `?`. The same `?` stands for the high surrogate in `bad escape \?` when
//! a non-BMP character follows a backslash.

use super::text::{count_units, PlainBuf, Sink, TextBuf};
use super::{fits_integer, Obj, Str, Text, Value};
use crate::error::TeeError;

/// The deepest container nesting accepted (Java `JsonParser.MAX_DEPTH`, spec v0.35.0): one level
/// more is `Invalid JSON: nested more than 1000 levels deep at position <the bracket>`.
///
/// The same on every target: the parser keeps no level on the native stack, and every path a
/// parsed value takes afterwards (display, JSON, equality, copies, dropping it) is iterative.
pub const MAX_DEPTH: usize = 1000;

/// `JsonParser.parse` — a complete JSON document; a positionless [`TeeError`] when malformed.
pub fn parse(text: &str) -> Result<Value, TeeError> {
    parse_from(text, None)
}

/// [`parse`] of a string value: where a string in the JSON text holds an unpaired surrogate of
/// the value (a `?` of [`Text::as_str`]), the string parsed holds it too.
pub(crate) fn parse_text(text: &Text) -> Result<Value, TeeError> {
    parse_from(text.as_str(), text.has_unpaired_surrogate().then_some(text))
}

/// [`parse`] of `text`, which is `exact`'s text when that holds an unpaired surrogate.
fn parse_from(text: &str, exact: Option<&Text>) -> Result<Value, TeeError> {
    let mut p = Parser { s: text, b: text.as_bytes(), i: 0, exact, seen: (0, 0) };
    p.ws();
    let v = p.value()?;
    p.ws();
    if p.i != p.b.len() {
        return Err(p.err("trailing characters"));
    }
    Ok(v)
}

/// A container whose elements are being parsed (Java's `object()` / `array()` frames, unrolled).
enum Frame {
    Arr(Vec<Value>),
    /// The object so far and the key whose value is being parsed.
    Obj(Obj, Str),
}

struct Parser<'a> {
    s: &'a str,
    b: &'a [u8],
    /// Byte index into `s` (always on a character boundary).
    i: usize,
    /// The string value `s` is the text of, when it holds an unpaired surrogate.
    exact: Option<&'a Text>,
    /// A byte of `s` and the UTF-16 units before it, where [`Parser::units_to`] counted to.
    seen: (usize, usize),
}

impl Parser<'_> {
    /// `JsonParser.value()` with the recursion into `object()` / `array()` kept on a heap stack.
    fn value(&mut self) -> Result<Value, TeeError> {
        let mut stack: Vec<Frame> = Vec::new();
        'value: loop {
            if self.i >= self.b.len() {
                return Err(self.err("unexpected end of input"));
            }
            let mut v = match self.b[self.i] {
                b'{' => {
                    self.enter(&stack)?;
                    self.i += 1;
                    self.ws();
                    if self.peek() == b'}' {
                        self.i += 1;
                        Value::empty_object()
                    } else {
                        let key = self.key()?;
                        stack.push(Frame::Obj(Obj::new(), key));
                        continue 'value;
                    }
                }
                b'[' => {
                    self.enter(&stack)?;
                    self.i += 1;
                    self.ws();
                    if self.peek() == b']' {
                        self.i += 1;
                        Value::array(Vec::new())
                    } else {
                        stack.push(Frame::Arr(Vec::new()));
                        continue 'value;
                    }
                }
                b'"' => Value::Str(self.string()?),
                b't' | b'f' => self.boolean()?,
                b'n' => self.null()?,
                _ => self.number()?,
            };
            // A complete value: hand it to the enclosing container (Java returning into it).
            loop {
                match stack.pop() {
                    None => return Ok(v),
                    Some(Frame::Arr(mut items)) => {
                        items.push(v);
                        self.ws();
                        if !self.closes(b']', "expected ',' or ']'")? {
                            stack.push(Frame::Arr(items));
                            self.ws();
                            continue 'value;
                        }
                        v = Value::array(items);
                    }
                    Some(Frame::Obj(mut m, key)) => {
                        m.insert(key, v); // LinkedHashMap.put: a repeated key keeps its position
                        self.ws();
                        if !self.closes(b'}', "expected ',' or '}'")? {
                            let key = self.key()?;
                            stack.push(Frame::Obj(m, key));
                            continue 'value;
                        }
                        v = Value::object(m);
                    }
                }
            }
        }
    }

    /// Java `enter()`: the container about to open at `self.i` would be nested `stack.len() + 1`
    /// levels deep.
    fn enter(&self, stack: &[Frame]) -> Result<(), TeeError> {
        if stack.len() >= MAX_DEPTH {
            return Err(self.err(&format!("nested more than {MAX_DEPTH} levels deep")));
        }
        Ok(())
    }

    /// After an element, Java's `next()` and the two tests that follow it: whether `close` ends
    /// the container here, or a comma goes on to the next element; anything else is `why` at that
    /// character's position.
    fn closes(&mut self, close: u8, why: &str) -> Result<bool, TeeError> {
        match self.b.get(self.i) {
            None => Err(self.err("unexpected end of input")),
            Some(&c) if c == close || c == b',' => {
                self.i += 1;
                Ok(c == close)
            }
            Some(_) => Err(self.err(why)),
        }
    }

    /// The head of Java's `object()` loop: `ws(); '"' or "expected object key"; string(); ws();
    /// expect(':'); ws();`.
    fn key(&mut self) -> Result<Str, TeeError> {
        self.ws();
        if self.peek() != b'"' {
            return Err(self.err("expected object key"));
        }
        let key = self.key_string()?;
        self.ws();
        match self.b.get(self.i) {
            None => return Err(self.err("unexpected end of input")),
            Some(b':') => self.i += 1,
            Some(_) => return Err(self.err("expected ':'")),
        }
        self.ws();
        Ok(key)
    }

    /// `JsonParser.string()`; `self.i` is at the opening quote. The units of the string as Java's
    /// `StringBuilder` holds them: a high surrogate followed by a low one is a pair, wherever
    /// each came from. Read as ordinary text, and once more exactly when it holds half a pair.
    fn string(&mut self) -> Result<Text, TeeError> {
        let (start, seen) = (self.i, self.seen);
        let mut plain = PlainBuf::new();
        self.string_into(&mut plain)?;
        if let Some(text) = plain.finish()? {
            return Ok(text);
        }
        (self.i, self.seen) = (start, seen);
        let mut exact = TextBuf::new();
        self.string_into(&mut exact)?;
        exact.finish()
    }

    /// [`Parser::string`] as an object key: ordinary text, a `?` for each unpaired surrogate.
    fn key_string(&mut self) -> Result<Str, TeeError> {
        let (start, seen) = (self.i, self.seen);
        let mut plain = PlainBuf::new();
        self.string_into(&mut plain)?;
        if let Some(key) = plain.finish_str()? {
            return Ok(key);
        }
        (self.i, self.seen) = (start, seen);
        let mut exact = TextBuf::new();
        self.string_into(&mut exact)?;
        Ok(Str::from(exact.finish()?))
    }

    /// [`Parser::string`] written to `out`.
    fn string_into<S: Sink>(&mut self, out: &mut S) -> Result<(), TeeError> {
        self.i += 1;
        loop {
            let start = self.i;
            while self.b.get(self.i).is_some_and(|&c| c != b'"' && c != b'\\' && c >= 0x20) {
                self.i += 1;
            }
            if self.i > start {
                match self.exact {
                    Some(t) => {
                        let (from, to) = (self.units_to(start), self.units_to(self.i));
                        out.push_text(&t.substring(from, to));
                    }
                    None => out.push_str(self.s.get(start..self.i).unwrap_or_default()),
                }
            }
            match self.b.get(self.i) {
                None => return Err(self.err("unterminated string")),
                Some(b'"') => {
                    self.i += 1;
                    return Ok(());
                }
                Some(b'\\') => self.i += 1,
                Some(_) => return Err(self.err("control character in string")), // JSON escapes them
            }
            let at = self.i;
            let Some(e) = self.char_at() else {
                return Err(self.err("unterminated escape"));
            };
            self.i += e.len_utf8();
            let plain = match e {
                '"' => '"',
                '\\' => '\\',
                '/' => '/',
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                'b' => '\u{8}',
                'f' => '\u{c}',
                'u' => {
                    out.push_unit(self.unicode_escape()?);
                    continue;
                }
                _ => {
                    // Java names the escaped UTF-16 unit and stops after it; for a non-BMP
                    // character that is a lone high surrogate, which Java prints as '?'.
                    let shown = if e.len_utf16() == 1 { e } else { '?' };
                    return Err(self.err_at(&format!("bad escape \\{shown}"), self.pos16(at) + 1));
                }
            };
            out.push(plain);
        }
    }

    /// The four ASCII hex digits after `\u` (`self.i` just after the `u`) as one UTF-16 unit; the
    /// error's position is that of the first character that is not one (Java's `hex(peek())`
    /// takes no sign and no fullwidth or other Unicode digit, as `Character.digit` would).
    fn unicode_escape(&mut self) -> Result<u16, TeeError> {
        let mut code: u16 = 0;
        for _ in 0..4 {
            let h = match self.peek() {
                c @ b'0'..=b'9' => c - b'0',
                c @ b'a'..=b'f' => c - b'a' + 10,
                c @ b'A'..=b'F' => c - b'A' + 10,
                _ => return Err(self.err("bad unicode escape")),
            };
            code = code * 16 + u16::from(h);
            self.i += 1;
        }
        Ok(code)
    }

    /// `JsonParser.number()`: `-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?` — the error's
    /// position is where the text stops being one.
    fn number(&mut self) -> Result<Value, TeeError> {
        let start = self.i;
        if self.peek() == b'-' {
            self.i += 1;
        }
        if self.peek() == b'0' {
            self.i += 1;
        } else {
            self.digits()?;
        }
        let mut fractional = false;
        if self.peek() == b'.' {
            self.i += 1;
            self.digits()?;
            fractional = true;
        }
        if matches!(self.peek(), b'e' | b'E') {
            self.i += 1;
            if matches!(self.peek(), b'+' | b'-') {
                self.i += 1;
            }
            self.digits()?;
            fractional = true;
        }
        let tok = self.s.get(start..self.i).unwrap_or_default();
        if !fractional {
            // Java: Long.parseLong, then Values.fitsInteger — beyond a long or the range it is a
            // decimal, like any integer outside the range (spec v0.33.0)
            if let Some(v) = tok.parse::<i64>().ok().filter(|v| fits_integer(*v)) {
                return Ok(Value::Int(v));
            }
        }
        // Java: Double.valueOf — correctly rounded; too large is Infinity, too small zero
        match tok.parse::<f64>() {
            Ok(d) => Ok(Value::Dec(d)),
            Err(_) => Err(self.err_at("invalid number", self.pos16(start))), // never: the token is a JSON number
        }
    }

    /// Java `digits()`: one or more ASCII digits.
    fn digits(&mut self) -> Result<(), TeeError> {
        if !self.peek().is_ascii_digit() {
            return Err(self.err("invalid number"));
        }
        while self.peek().is_ascii_digit() {
            self.i += 1;
        }
        Ok(())
    }

    fn boolean(&mut self) -> Result<Value, TeeError> {
        let rest = &self.b[self.i..];
        if rest.starts_with(b"true") {
            self.i += 4;
            return Ok(Value::Bool(true));
        }
        if rest.starts_with(b"false") {
            self.i += 5;
            return Ok(Value::Bool(false));
        }
        Err(self.err("invalid literal"))
    }

    fn null(&mut self) -> Result<Value, TeeError> {
        if self.b[self.i..].starts_with(b"null") {
            self.i += 4;
            return Ok(Value::Null); // spec v0.8.0: preserved
        }
        Err(self.err("invalid literal"))
    }

    // ---- low level ----

    /// Java `ws()`: JSON's four whitespace characters only.
    fn ws(&mut self) {
        while matches!(self.b.get(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }

    /// Java `peek()`: the current character, `'\0'` at the end (only compared with ASCII).
    fn peek(&self) -> u8 {
        self.b.get(self.i).copied().unwrap_or(0)
    }

    fn char_at(&self) -> Option<char> {
        self.s.get(self.i..).and_then(|r| r.chars().next())
    }

    /// The UTF-16 units before byte `byte`, counted on from where the last count stopped (the
    /// parser only moves forwards).
    fn units_to(&mut self, byte: usize) -> usize {
        let (at, units) = self.seen;
        self.seen = (byte, units + count_units(&self.s[at..byte]).0);
        self.seen.1
    }

    /// The Java (UTF-16) index of byte index `byte`.
    fn pos16(&self, byte: usize) -> usize {
        self.s.get(..byte).map_or(0, |p| p.chars().map(char::len_utf16).sum())
    }

    fn err(&self, why: &str) -> TeeError {
        self.err_at(why, self.pos16(self.i))
    }

    fn err_at(&self, why: &str, pos: usize) -> TeeError {
        TeeError::new(format!("Invalid JSON: {why} at position {pos}"))
    }
}
