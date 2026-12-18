//! The ProperTee lexer — a hand-written equivalent of the ANTLR-generated `ProperTeeLexer`
//! (lexer rules of `grammar/ProperTee.g4`, ANTLR 4.9.3 `Lexer` + `LexerATNSimulator`).
//!
//! Matching is ANTLR's: longest match, ties to the first rule (keywords before `ID`, so `iffy` is
//! an `ID`), backtracking to the last accepted prefix when a longer candidate dies (an unclosed
//! `/*` lexes as `/` then `*`). Positions are ANTLR's: lines count `\n` only, columns count
//! characters (code points) since the last `\n`. A character no rule can start, or a candidate
//! that dies before any rule accepted it (`!` not followed by `=`, an unterminated string),
//! is the first lexer error: `token recognition error at: '<consumed text>'` at the token start,
//! where the consumed text runs from the token start through the character the automaton
//! failed on (Java `Lexer.notifyListeners`).

/// Token types (`ProperTeeParser` / `ProperTeeLexer` constants).
pub(crate) mod tt {
    pub const EOF: i32 = -1;
    pub const DOT: i32 = 1; // '.'
    pub const ASSIGN: i32 = 2; // '='
    pub const LPAREN: i32 = 3; // '('
    pub const RPAREN: i32 = 4; // ')'
    pub const COMMA: i32 = 5; // ','
    pub const COLON: i32 = 6; // ':'
    pub const MINUS: i32 = 7; // '-'
    pub const STAR: i32 = 8; // '*'
    pub const SLASH: i32 = 9; // '/'
    pub const PERCENT: i32 = 10; // '%'
    pub const PLUS: i32 = 11; // '+'
    pub const DOLLAR: i32 = 12; // '$'
    pub const LBRACE: i32 = 13; // '{'
    pub const RBRACE: i32 = 14; // '}'
    pub const LBRACK: i32 = 15; // '['
    pub const DOTDOT: i32 = 16; // '..'
    pub const RBRACK: i32 = 17; // ']'
    pub const GT: i32 = 18; // '>'
    pub const LT: i32 = 19; // '<'
    pub const EQ: i32 = 20; // '=='
    pub const GE: i32 = 21; // '>='
    pub const LE: i32 = 22; // '<='
    pub const NE: i32 = 23; // '!='
    pub const K_IF: i32 = 24;
    pub const K_THEN: i32 = 25;
    pub const K_ELSEIF: i32 = 26;
    pub const K_ELSE: i32 = 27;
    pub const K_END: i32 = 28;
    pub const K_LOOP: i32 = 29;
    pub const K_IN: i32 = 30;
    pub const K_DO: i32 = 31;
    pub const K_BREAK: i32 = 32;
    pub const K_CONTINUE: i32 = 33;
    pub const K_FUNCTION: i32 = 34;
    pub const K_SPAWN: i32 = 35; // 'thread'
    pub const K_RETURN: i32 = 36;
    pub const K_NOT: i32 = 37;
    pub const K_AND: i32 = 38;
    pub const K_OR: i32 = 39;
    pub const K_TRUE: i32 = 40;
    pub const K_FALSE: i32 = 41;
    pub const K_NULL: i32 = 42;
    pub const K_INFINITE: i32 = 43;
    pub const K_LIMIT: i32 = 44;
    pub const K_MULTI: i32 = 45;
    pub const K_MONITOR: i32 = 46;
    pub const K_DEBUG: i32 = 47;
    pub const K_IMPORT: i32 = 48;
    pub const K_AS: i32 = 49;
    pub const K_ONERROR: i32 = 50; // spec v0.40.0 (`on error` since v0.37.0)
    pub const K_ONSTOP: i32 = 51; // spec v0.40.0 (`on stop` since v0.39.0)
    pub const K_OTHERWISE: i32 = 52; // spec v0.37.0
    pub const GLOBAL_PREFIX: i32 = 53; // '::'
    pub const ID: i32 = 54;
    pub const INTEGER: i32 = 55;
    pub const STRING: i32 = 56;
}

/// The 29 keywords in rule order (`K_IF` = 24 … `K_OTHERWISE` = 52).
const KEYWORDS: [&str; 29] = [
    "if", "then", "elseif", "else", "end", "loop", "in", "do", "break", "continue", "function", "thread", "return",
    "not", "and", "or", "true", "false", "null", "infinite", "limit", "multi", "monitor", "debug", "import", "as",
    "onerror", "onstop", "otherwise",
];

/// One token (ANTLR `CommonToken`): type, byte range in the source, ANTLR position.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Token {
    pub ty: i32,
    /// Byte offset of the first byte (for EOF: the source length).
    pub start: u32,
    /// Byte offset just past the last byte (for EOF: the source length).
    pub end: u32,
    /// 1-based line.
    pub line: u32,
    /// 0-based column in characters.
    pub col: u32,
}

/// The first lexer error (Java `LexerNoViableAltException` as reported by `Lexer.notifyListeners`).
#[derive(Clone, Debug)]
pub(crate) struct LexError {
    pub line: u32,
    pub col: u32,
    /// `token recognition error at: '...'`
    pub msg: String,
}

/// What a [`Piece`] of source text is: one of the token kinds of the lexer rules of
/// `grammar/ProperTee.g4`, or what the lexer skips, or text it cannot read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PieceKind {
    /// A keyword (`if`, `then`, …, `otherwise`; `true`, `false` and `null` among them).
    Keyword,
    /// An identifier (`ID`).
    Identifier,
    /// An integer literal (`INTEGER`; a decimal is two of them around a `.`).
    Integer,
    /// A string literal (`STRING`), its quotes included; it may span lines.
    String,
    /// An operator or punctuation: `.`, `=`, `(`, `)`, `,`, `:`, `-`, `*`, `/`, `%`, `+`, `$`, `{`,
    /// `}`, `[`, `..`, `]`, `>`, `<`, `==`, `>=`, `<=`, `!=` or `::`.
    Symbol,
    /// `// …` up to the end of the line (the line break not included).
    LineComment,
    /// `/* … */`. An unclosed `/*` is no comment: it reads as `/` and `*`, as the runtime reads it.
    BlockComment,
    /// Spaces, tabs, line breaks and `;`.
    Whitespace,
    /// Text the lexer cannot read, where a run stops with `token recognition error`: a character no
    /// rule starts with, a `!` not followed by `=`, a string left open (to the end of the source).
    Invalid,
}

/// A piece of source text as the lexer reads it: its kind and its byte range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// What it is.
    pub kind: PieceKind,
    /// Byte offset of its first byte.
    pub start: usize,
    /// Byte offset just past its last byte.
    pub end: usize,
}

impl Piece {
    /// The piece's text in `source` (the source it was read from).
    pub fn text<'s>(&self, source: &'s str) -> &'s str {
        source.get(self.start..self.end).unwrap_or("")
    }
}

/// `source` cut into pieces as the runtime's lexer reads it, in order and without gaps — the
/// tokens, and also the whitespace and comments the lexer skips. It never fails: text the lexer
/// cannot read is an [`PieceKind::Invalid`] piece, and the pieces go on after it (the runtime stops
/// at the first). For editors: highlighting, and finding what is around a position in text that
/// may not parse.
pub fn pieces(source: &str) -> Vec<Piece> {
    let mut lx = Lexer::new(source);
    let mut out = Vec::new();
    while lx.pos < source.len() {
        let start = lx.pos;
        let kind = match lx.scan() {
            Scanned::Skipped(kind) => kind,
            Scanned::Token(t) if t.ty == tt::EOF => break,
            Scanned::Token(t) => piece_kind(t.ty),
            Scanned::Error(_) => {
                // a string left open runs to the end; any other error is one character
                let end = if lx.bytes[start] == b'"' {
                    source.len()
                } else {
                    start + lx.char_at(start).map_or(1, char::len_utf8)
                };
                lx.advance_to(end);
                PieceKind::Invalid
            }
        };
        out.push(Piece { kind, start, end: lx.pos });
    }
    out
}

/// The piece kind of token type `ty`.
fn piece_kind(ty: i32) -> PieceKind {
    match ty {
        tt::K_IF..=tt::K_OTHERWISE => PieceKind::Keyword,
        tt::ID => PieceKind::Identifier,
        tt::INTEGER => PieceKind::Integer,
        tt::STRING => PieceKind::String,
        _ => PieceKind::Symbol,
    }
}

/// What one step of the lexer found.
enum Scanned {
    /// Text the lexer skips (`WS`, `COMMENT`, `BLOCK_COMMENT`), consumed.
    Skipped(PieceKind),
    /// A token (EOF at the end), consumed.
    Token(Token),
    /// The lexer error at this point; nothing consumed.
    Error(LexError),
}

/// The whole token stream: every token up to the first lexer error, terminated by EOF when
/// there is no error. ANTLR lexes lazily; the parser raises [`Lexed::error`] exactly when it
/// first asks for token index `tokens.len()` (see `parse::Tokens::sync`).
pub(crate) struct Lexed {
    pub tokens: Vec<Token>,
    pub error: Option<LexError>,
}

/// Lex `src` completely (stopping at the first error).
pub(crate) fn lex(src: &str) -> Lexed {
    let mut lx = Lexer::new(src);
    let mut tokens = Vec::new();
    loop {
        match lx.next_token() {
            Ok(tok) => {
                let eof = tok.ty == tt::EOF;
                tokens.push(tok);
                if eof {
                    return Lexed { tokens, error: None };
                }
            }
            Err(e) => return Lexed { tokens, error: Some(e) },
        }
    }
}

struct Lexer<'s> {
    src: &'s str,
    bytes: &'s [u8],
    /// Byte offset of the next character.
    pos: usize,
    line: u32,
    col: u32,
    /// Smallest offset from which no `*/` exists (keeps unclosed `/*` scans linear).
    no_close_from: usize,
}

fn is_id_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_id_part(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b';')
}

impl<'s> Lexer<'s> {
    fn new(src: &'s str) -> Lexer<'s> {
        Lexer { src, bytes: src.as_bytes(), pos: 0, line: 1, col: 0, no_close_from: usize::MAX }
    }

    /// The character at byte offset `at` (if any).
    fn char_at(&self, at: usize) -> Option<char> {
        self.src.get(at..).and_then(|s| s.chars().next())
    }

    /// Advance over `n` bytes that are known to be ASCII and not `\n`.
    fn bump_ascii(&mut self, n: usize) {
        self.pos += n;
        self.col += n as u32;
    }

    /// Advance to byte offset `to`, updating line/col per character (Java `LexerATNSimulator.consume`).
    fn advance_to(&mut self, to: usize) {
        let text = self.src.get(self.pos..to).unwrap_or("");
        for c in text.chars() {
            if c == '\n' {
                self.line += 1;
                self.col = 0;
            } else {
                self.col += 1;
            }
        }
        self.pos = to;
    }

    /// Java `Lexer.nextToken`: skip `WS`/`COMMENT`/`BLOCK_COMMENT`, then emit one token or EOF.
    fn next_token(&mut self) -> Result<Token, LexError> {
        loop {
            match self.scan() {
                Scanned::Skipped(_) => continue,
                Scanned::Token(t) => return Ok(t),
                Scanned::Error(e) => return Err(e),
            }
        }
    }

    /// One step of [`Lexer::next_token`]: one skipped run of text, one token, or the error.
    fn scan(&mut self) -> Scanned {
        let (start, line, col) = (self.pos, self.line, self.col);
        let Some(&b) = self.bytes.get(start) else {
            let at = self.src.len() as u32;
            return Scanned::Token(Token { ty: tt::EOF, start: at, end: at, line, col });
        };
        let next = self.bytes.get(start + 1).copied();
        let ty = match b {
            _ if is_ws(b) => {
                let mut end = start + 1;
                while self.bytes.get(end).is_some_and(|&c| is_ws(c)) {
                    end += 1;
                }
                self.advance_to(end);
                return Scanned::Skipped(PieceKind::Whitespace);
            }
            b'/' if next == Some(b'/') => {
                // COMMENT : '//' ~[\r\n]*
                let mut end = start + 2;
                while self.bytes.get(end).is_some_and(|&c| c != b'\r' && c != b'\n') {
                    end += 1;
                }
                self.advance_to(end);
                return Scanned::Skipped(PieceKind::LineComment);
            }
            b'/' if next == Some(b'*') => {
                // BLOCK_COMMENT : '/*' .*? '*/' — when unclosed, the automaton dies at EOF and
                // falls back to its last accept: the one-character '/' token.
                if let Some(close) = self.find_close(start + 2) {
                    self.advance_to(close + 2);
                    return Scanned::Skipped(PieceKind::BlockComment);
                }
                self.bump_ascii(1);
                tt::SLASH
            }
            b'"' => {
                return match self.string(start, line, col) {
                    Ok(t) => Scanned::Token(t),
                    Err(e) => Scanned::Error(e),
                }
            }
            _ if is_id_start(b) => {
                let mut end = start + 1;
                while self.bytes.get(end).is_some_and(|&c| is_id_part(c)) {
                    end += 1;
                }
                let text = self.src.get(start..end).unwrap_or("");
                let ty = KEYWORDS.iter().position(|k| *k == text).map_or(tt::ID, |i| tt::K_IF + i as i32);
                self.bump_ascii(end - start);
                ty
            }
            b'0'..=b'9' => {
                let mut end = start + 1;
                while self.bytes.get(end).is_some_and(|c| c.is_ascii_digit()) {
                    end += 1;
                }
                self.bump_ascii(end - start);
                tt::INTEGER
            }
            _ => {
                let (ty, len) = match (b, next) {
                    (b'.', Some(b'.')) => (tt::DOTDOT, 2),
                    (b':', Some(b':')) => (tt::GLOBAL_PREFIX, 2),
                    (b'=', Some(b'=')) => (tt::EQ, 2),
                    (b'>', Some(b'=')) => (tt::GE, 2),
                    (b'<', Some(b'=')) => (tt::LE, 2),
                    (b'!', Some(b'=')) => (tt::NE, 2),
                    (b'.', _) => (tt::DOT, 1),
                    (b'=', _) => (tt::ASSIGN, 1),
                    (b'(', _) => (tt::LPAREN, 1),
                    (b')', _) => (tt::RPAREN, 1),
                    (b',', _) => (tt::COMMA, 1),
                    (b':', _) => (tt::COLON, 1),
                    (b'-', _) => (tt::MINUS, 1),
                    (b'*', _) => (tt::STAR, 1),
                    (b'/', _) => (tt::SLASH, 1),
                    (b'%', _) => (tt::PERCENT, 1),
                    (b'+', _) => (tt::PLUS, 1),
                    (b'$', _) => (tt::DOLLAR, 1),
                    (b'{', _) => (tt::LBRACE, 1),
                    (b'}', _) => (tt::RBRACE, 1),
                    (b'[', _) => (tt::LBRACK, 1),
                    (b']', _) => (tt::RBRACK, 1),
                    (b'>', _) => (tt::GT, 1),
                    (b'<', _) => (tt::LT, 1),
                    (b'!', _) => {
                        // '!' is only a prefix of '!='; the automaton consumed it and died on
                        // the next character, which the error text includes.
                        let mut stop = start + 1;
                        if let Some(c) = self.char_at(stop) {
                            stop += c.len_utf8();
                        }
                        return Scanned::Error(self.error(start, stop, line, col));
                    }
                    _ => {
                        let stop = start + self.char_at(start).map_or(1, char::len_utf8);
                        return Scanned::Error(self.error(start, stop, line, col));
                    }
                };
                self.bump_ascii(len);
                ty
            }
        };
        Scanned::Token(Token { ty, start: start as u32, end: self.pos as u32, line, col })
    }

    /// `STRING : '"' ( '\\' . | ~["\\] )* '"'` — raw, may span lines.
    fn string(&mut self, start: usize, line: u32, col: u32) -> Result<Token, LexError> {
        let mut at = start + 1;
        loop {
            match self.bytes.get(at) {
                None => return Err(self.error(start, self.src.len(), line, col)),
                Some(b'"') => {
                    self.advance_to(at + 1);
                    return Ok(Token { ty: tt::STRING, start: start as u32, end: self.pos as u32, line, col });
                }
                Some(b'\\') => match self.char_at(at + 1) {
                    // a backslash takes ANY next character, a newline included
                    Some(c) => at += 1 + c.len_utf8(),
                    None => return Err(self.error(start, self.src.len(), line, col)),
                },
                Some(_) => at += self.char_at(at).map_or(1, char::len_utf8),
            }
        }
    }

    /// Byte offset of the first `*/` at or after `from`.
    fn find_close(&mut self, from: usize) -> Option<usize> {
        if from >= self.no_close_from {
            return None;
        }
        match self.src.get(from..).and_then(|s| s.find("*/")) {
            Some(i) => Some(from + i),
            None => {
                self.no_close_from = from;
                None
            }
        }
    }

    /// `token recognition error at: '<text>'` for the source text `start..stop`, with ANTLR's
    /// `Lexer.getErrorDisplay` escapes (`\n`, `\r`, `\t`).
    fn error(&self, start: usize, stop: usize, line: u32, col: u32) -> LexError {
        let text = self.src.get(start..stop).unwrap_or("");
        let mut shown = String::with_capacity(text.len());
        for c in text.chars() {
            match c {
                '\n' => shown.push_str("\\n"),
                '\r' => shown.push_str("\\r"),
                '\t' => shown.push_str("\\t"),
                _ => shown.push(c),
            }
        }
        LexError { line, col, msg: format!("token recognition error at: '{shown}'") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types(src: &str) -> Vec<i32> {
        lex(src).tokens.iter().map(|t| t.ty).collect()
    }

    fn texts(src: &str) -> Vec<&str> {
        lex(src).tokens.iter().filter(|t| t.ty != tt::EOF).map(|t| &src[t.start as usize..t.end as usize]).collect()
    }

    #[test]
    fn keywords_are_whole_words_and_longest_match_wins() {
        assert_eq!(types("if iffy _if if_ in"), vec![tt::K_IF, tt::ID, tt::ID, tt::ID, tt::K_IN, tt::EOF]);
        // spec v0.40.0: `onerror`, `onstop` and `otherwise` are reserved; `on`, `error` and `stop` are not
        assert_eq!(
            types("onerror onstop on error stop otherwise onerrors onStop otherwise_ as"),
            vec![
                tt::K_ONERROR,
                tt::K_ONSTOP,
                tt::ID,
                tt::ID,
                tt::ID,
                tt::K_OTHERWISE,
                tt::ID,
                tt::ID,
                tt::ID,
                tt::K_AS,
                tt::EOF
            ]
        );
        assert_eq!(
            texts("a...b ::: === >= <= != 1..2"),
            vec!["a", "..", ".", "b", "::", ":", "==", "=", ">=", "<=", "!=", "1", "..", "2"]
        );
        assert_eq!(texts("123abc"), vec!["123", "abc"]);
    }

    #[test]
    fn skipped_text_and_positions() {
        // ';' is whitespace; only '\n' starts a line; columns count characters
        let l = lex("a;b\r\n\tc /* x\n y */ d // e\n\"é😀\" f");
        let pos: Vec<(u32, u32)> = l.tokens.iter().map(|t| (t.line, t.col)).collect();
        assert_eq!(pos, vec![(1, 0), (1, 2), (2, 1), (3, 6), (4, 0), (4, 5), (4, 6)]);
        assert!(l.error.is_none());
    }

    #[test]
    fn strings_are_raw_and_may_span_lines() {
        assert_eq!(
            texts("\"a\nb\" \"\\\"\" \"\\\\\" \"x\\\ny\""),
            vec!["\"a\nb\"", "\"\\\"\"", "\"\\\\\"", "\"x\\\ny\""]
        );
    }

    #[test]
    fn unclosed_block_comment_falls_back_to_slash() {
        assert_eq!(texts("x /* y"), vec!["x", "/", "*", "y"]);
        assert_eq!(texts("/*/ a */ b"), vec!["b"]);
        assert_eq!(texts("/**/c"), vec!["c"]);
    }

    #[test]
    fn errors_carry_the_consumed_text() {
        let e = |s: &str| {
            let l = lex(s);
            let e = l.error.expect("lexer error");
            (l.tokens.len(), e.line, e.col, e.msg)
        };
        assert_eq!(e("x @"), (1, 1, 2, "token recognition error at: '@'".to_string()));
        assert_eq!(e("!x"), (0, 1, 0, "token recognition error at: '!x'".to_string()));
        assert_eq!(e("a !"), (1, 1, 2, "token recognition error at: '!'".to_string()));
        assert_eq!(e("s = \"ab\tc"), (2, 1, 4, "token recognition error at: '\"ab\\tc'".to_string()));
        assert_eq!(e("\"x\\"), (0, 1, 0, "token recognition error at: '\"x\\'".to_string()));
        assert_eq!(e("é"), (0, 1, 0, "token recognition error at: 'é'".to_string()));
    }

    fn kinds(src: &str) -> Vec<(PieceKind, &str)> {
        pieces(src).iter().map(|p| (p.kind, p.text(src))).collect()
    }

    #[test]
    fn pieces_keep_what_the_lexer_skips() {
        use PieceKind::*;
        assert_eq!(
            kinds("if x == 1 then // c\n  s = \"a\nb\" /* d */ ;y.z :: f(2..3)\nend"),
            vec![
                (Keyword, "if"),
                (Whitespace, " "),
                (Identifier, "x"),
                (Whitespace, " "),
                (Symbol, "=="),
                (Whitespace, " "),
                (Integer, "1"),
                (Whitespace, " "),
                (Keyword, "then"),
                (Whitespace, " "),
                (LineComment, "// c"),
                (Whitespace, "\n  "),
                (Identifier, "s"),
                (Whitespace, " "),
                (Symbol, "="),
                (Whitespace, " "),
                (String, "\"a\nb\""),
                (Whitespace, " "),
                (BlockComment, "/* d */"),
                (Whitespace, " ;"),
                (Identifier, "y"),
                (Symbol, "."),
                (Identifier, "z"),
                (Whitespace, " "),
                (Symbol, "::"),
                (Whitespace, " "),
                (Identifier, "f"),
                (Symbol, "("),
                (Integer, "2"),
                (Symbol, ".."),
                (Integer, "3"),
                (Symbol, ")"),
                (Whitespace, "\n"),
                (Keyword, "end"),
            ]
        );
        assert_eq!(pieces(""), vec![]);
    }

    #[test]
    fn pieces_go_on_past_what_the_lexer_cannot_read() {
        use PieceKind::*;
        // the runtime stops at the first of these; the pieces mark each and go on
        assert_eq!(
            kinds("x @ !y é !="),
            vec![
                (Identifier, "x"),
                (Whitespace, " "),
                (Invalid, "@"),
                (Whitespace, " "),
                (Invalid, "!"),
                (Identifier, "y"),
                (Whitespace, " "),
                (Invalid, "é"),
                (Whitespace, " "),
                (Symbol, "!="),
            ]
        );
        // a string left open runs to the end; an unclosed block comment is '/' and '*'
        assert_eq!(kinds("a = \"b\nc"), vec![(Identifier, "a"), (Whitespace, " "), (Symbol, "="), (Whitespace, " "), (Invalid, "\"b\nc")]);
        assert_eq!(kinds("/* x"), vec![(Symbol, "/"), (Symbol, "*"), (Whitespace, " "), (Identifier, "x")]);
        assert_eq!(kinds("\"\\"), vec![(Invalid, "\"\\")]);
    }

    /// On every fixture the pieces cover the source, and the token pieces are the parser's
    /// tokens (up to its first lexer error).
    #[test]
    fn pieces_agree_with_the_lexer_on_every_fixture() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let mut seen = 0;
        for entry in std::fs::read_dir(&dir).expect("fixtures") {
            let path = entry.expect("entry").path();
            if path.extension().is_none_or(|e| e != "tee") {
                continue;
            }
            let src = std::fs::read_to_string(&path).expect("fixture text");
            let ps = pieces(&src);
            let mut at = 0;
            for p in &ps {
                assert_eq!(p.start, at, "{}: a gap before {p:?}", path.display());
                at = p.end;
            }
            assert_eq!(at, src.len(), "{}", path.display());
            let lexed = lex(&src);
            let tokens: Vec<(usize, usize)> =
                lexed.tokens.iter().filter(|t| t.ty != tt::EOF).map(|t| (t.start as usize, t.end as usize)).collect();
            let token_pieces: Vec<(usize, usize)> = ps
                .iter()
                .filter(|p| !matches!(p.kind, PieceKind::Whitespace | PieceKind::LineComment | PieceKind::BlockComment))
                .map(|p| (p.start, p.end))
                .take(tokens.len())
                .collect();
            assert_eq!(token_pieces, tokens, "{}", path.display());
            seen += 1;
        }
        assert!(seen >= 192, "{seen} fixtures");
    }

    #[test]
    fn eof_position_is_the_end_of_input() {
        let l = lex("x\n  ");
        let eof = l.tokens.last().copied().expect("eof");
        assert_eq!((eof.ty, eof.line, eof.col, eof.start), (tt::EOF, 2, 2, 4));
        assert_eq!(types(""), vec![tt::EOF]);
    }
}
