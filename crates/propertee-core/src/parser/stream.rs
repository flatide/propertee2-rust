//! The token stream the parser and the predictor read (ANTLR `CommonTokenStream` over
//! `BufferedTokenStream`, default channel only — the lexer skips every hidden token).
//!
//! The source is lexed up front ([`super::lexer::lex`]), but ANTLR lexes lazily: a lexer error
//! surfaces only when the token stream first FETCHES the token index where lexing failed —
//! `consume()` fetches the next token immediately, `LT(k)` fetches up to `p+k-1`, and
//! `getText(start, stop)` (used for "no viable alternative" messages) fills the whole stream.
//! [`Tokens::sync`] reproduces those fetch points: asking for index `tokens.len()` while the
//! lexer failed there raises [`LexRaised`].

use super::lexer::{LexError, Lexed, Token};

/// The pending lexer error must be reported now (the error itself is [`Tokens::lex_error`]).
#[derive(Debug)]
pub(crate) struct LexRaised;

pub(crate) struct Tokens {
    pub toks: Vec<Token>,
    pub lex_error: Option<LexError>,
    /// `BufferedTokenStream.p` (index of LT(1)).
    pub p: usize,
}

impl Tokens {
    pub(crate) fn new(lexed: Lexed) -> Tokens {
        Tokens { toks: lexed.tokens, lex_error: lexed.error, p: 0 }
    }

    /// `BufferedTokenStream.sync(i)`: true when token `i` exists (fetching it if needed).
    fn sync(&self, i: usize) -> Result<bool, LexRaised> {
        if i < self.toks.len() {
            return Ok(true);
        }
        if self.lex_error.is_some() {
            return Err(LexRaised);
        }
        Ok(false)
    }

    /// `lazyInit()` → `setup()`: fetch the first token.
    pub(crate) fn setup(&self) -> Result<(), LexRaised> {
        self.sync(0).map(|_| ())
    }

    pub(crate) fn index(&self) -> usize {
        self.p
    }

    pub(crate) fn get(&self, i: usize) -> Token {
        match self.toks.get(i).or(self.toks.last()) {
            Some(t) => *t,
            // only before `setup()` raised the first token's lexer error
            None => Token { ty: super::lexer::tt::EOF, start: 0, end: 0, line: 1, col: 0 },
        }
    }

    /// `LT(1)` (already fetched).
    pub(crate) fn lt1(&self) -> Token {
        self.get(self.p)
    }

    /// `LA(1)`.
    pub(crate) fn la1(&self) -> i32 {
        self.lt1().ty
    }

    /// `LT(k)`, k >= 1.
    pub(crate) fn lt(&self, k: usize) -> Result<Token, LexRaised> {
        let mut i = self.p;
        for _ in 1..k {
            if self.sync(i + 1)? {
                i += 1;
            }
        }
        Ok(self.get(i))
    }

    /// `BufferedTokenStream.consume()`.
    pub(crate) fn consume(&mut self) -> Result<(), LexRaised> {
        if self.sync(self.p + 1)? {
            self.p += 1;
        }
        Ok(())
    }

    /// `seek(index)` (only ever back to an already fetched index).
    pub(crate) fn seek(&mut self, i: usize) {
        self.p = i.min(self.toks.len().saturating_sub(1));
    }

    /// `fill()`: fetch everything.
    pub(crate) fn fill(&self) -> Result<(), LexRaised> {
        if self.lex_error.is_some() {
            return Err(LexRaised);
        }
        Ok(())
    }
}
