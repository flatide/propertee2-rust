//! The hand-written lexer + recursive-descent parser for `grammar/ProperTee.g4` (Java `Parsing`
//! over the ANTLR-generated parser), the static restriction scan (Java `interp/Validator`), the
//! load-time checks of spec v0.37.0 (Java `interp/LoadChecks`) and a parse-tree dump used to diff
//! against ANTLR. OWNER: parser agent.
//!
//! The parser reproduces the reference ANTLR 4.9.3 parser exactly — the parse of every valid
//! input and the position, EOF flag and message of the first syntax error of every invalid one.
//! Its private modules:
//! - `lexer`: the lexer rules (longest match, ANTLR positions, `token recognition error`);
//! - `parse`: one method per rule mirroring the generated `ProperTeeParser` (same ATN states,
//!   `sync` points and decisions) plus `DefaultErrorStrategy`'s reporting;
//! - `predict`: ANTLR's ALL(*) `adaptivePredict` over the reference ATN (`atn`), so every
//!   decision — including where SLL/LL lookahead picks an exit branch or fails — matches.
//!
//! `tools/ast/` diffs [`dump::reference_format`] against the ANTLR parser over a corpus.

mod atn;
#[rustfmt::skip]
mod atn_data;
pub mod dump;
mod lexer;
pub mod lint;
pub mod load_checks;
#[cfg(test)]
mod memo_tests;
mod parse;
mod predict;
mod stream;
pub mod validate;

use crate::ast::{Program, SourceFile};
use crate::error::SyntaxError;
use std::sync::Arc;

pub use lexer::{pieces, Piece, PieceKind};
pub use parse::MAX_RULE_DEPTH;

/// Parse a complete source (Java `Parsing.parse(source, sourceId)`). A blank or `<unknown>`
/// `source_id` is normalized to `<memory>`. The first lexer/parser error is returned (Java's
/// throwing error listener): message `syntax error at L:C - <detail>` with the column counted from
/// 1 (spec v0.37.0; [`SyntaxError::col`] keeps ANTLR's count from 0), `at_eof` set when the
/// offending token is end of input. [`SyntaxError::source_id`] is ANTLR's source name, i.e. the
/// given id as is (`<unknown>` when empty), exactly like Java's `SyntaxException.sourceId()`.
///
/// Nesting deeper than [`MAX_RULE_DEPTH`] — rule invocations, plus one level per operator of a
/// left-associative chain (`a + b + c`, `a.b.c`), which nests the tree — is rejected with a
/// syntax error (Java overflows its stack instead, when parsing or evaluating). So no tree is
/// deeper than `MAX_RULE_DEPTH + 1` levels and dropping or walking one cannot overflow.
pub fn parse(source: &str, source_id: &str) -> Result<Program, SyntaxError> {
    parse_with_trace(source, source_id, false).0
}

/// The `adaptivePredict` decisions of one parse: (decision, token index, alternative).
pub(crate) type DecisionTrace = Vec<(usize, usize, u32)>;

/// [`parse()`], optionally recording every `adaptivePredict` decision for the diff tool. The
/// prediction memo comes from the process-wide pool and goes back to it.
pub(crate) fn parse_with_trace(
    source: &str,
    source_id: &str,
    trace: bool,
) -> (Result<Program, SyntaxError>, DecisionTrace) {
    let (result, decisions, sim) = parse_using(source, source_id, trace, predict::Simulator::take());
    sim.recycle();
    (result, decisions)
}

/// One parse predicting with `sim`; returns the memo with the result.
fn parse_using(
    source: &str,
    source_id: &str,
    trace: bool,
    sim: predict::Simulator,
) -> (Result<Program, SyntaxError>, DecisionTrace, predict::Simulator) {
    let file = Arc::new(SourceFile { id: normalize_source_id(source_id), text: source.to_string() });
    let source_name = if source_id.is_empty() { "<unknown>" } else { source_id };
    let mut parser = parse::Parser::new(file.clone(), source_name.to_string(), lexer::lex(source), sim);
    if trace {
        parser.trace = Some(Vec::new());
    }
    let result = parser.root().map(|(imports, stmts)| Program { file, imports, stmts });
    let decisions = parser.trace.take().unwrap_or_default();
    (result, decisions, parser.into_simulator())
}

/// Java `Interpreter.sourceId`: blank (Java `String.isBlank`) or `<unknown>` → `<memory>`.
fn normalize_source_id(id: &str) -> String {
    if id.chars().all(java_is_whitespace) || id == "<unknown>" {
        "<memory>".to_string()
    } else {
        id.to_string()
    }
}

/// Java `Character.isWhitespace`.
fn java_is_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | '\u{001C}'..='\u{001F}' | ' ' | '\u{1680}'
            | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{205F}' | '\u{3000}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_id_normalization() {
        assert_eq!(normalize_source_id(""), "<memory>");
        assert_eq!(normalize_source_id("  \t"), "<memory>");
        assert_eq!(normalize_source_id("<unknown>"), "<memory>");
        assert_eq!(normalize_source_id("\u{00A0}"), "\u{00A0}"); // not blank for Java
        assert_eq!(normalize_source_id("a.tee"), "a.tee");
    }

    #[test]
    fn syntax_error_source_name() {
        let e = parse("x = )", "").unwrap_err();
        assert_eq!(e.source_id, "<unknown>");
        let e = parse("x = )", "m.tee").unwrap_err();
        assert_eq!(e.source_id, "m.tee");
    }
}
