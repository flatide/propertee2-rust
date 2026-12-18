//! `textDocument/semanticTokens/full`: every piece of the document classified (see [`super::outline`]
//! for how identifiers are read), in LSP's relative encoding, one token per line for a string or a
//! comment that spans lines.

use super::outline::{Outline, Role};
use super::text::LineIndex;
use propertee_core::parser::PieceKind;
use std::collections::BTreeSet;

/// The legend's token types, in index order.
pub const TOKEN_TYPES: [&str; 10] =
    ["keyword", "string", "number", "comment", "operator", "function", "parameter", "variable", "property", "namespace"];
/// The legend's token modifiers, in bit order.
pub const TOKEN_MODIFIERS: [&str; 4] = ["declaration", "defaultLibrary", "readonly", "static"];

const KEYWORD: u32 = 0;
const STRING: u32 = 1;
const NUMBER: u32 = 2;
const COMMENT: u32 = 3;
const OPERATOR: u32 = 4;
const FUNCTION: u32 = 5;
const PARAMETER: u32 = 6;
const VARIABLE: u32 = 7;
const PROPERTY: u32 = 8;
const NAMESPACE: u32 = 9;

const DECLARATION: u32 = 1;
const DEFAULT_LIBRARY: u32 = 2;
const READONLY: u32 = 4;
const STATIC: u32 = 8;

/// The symbols shown as operators; the rest (brackets, `,`, `:`, `.`, `::`, `$`) are punctuation
/// and get no token.
const OPERATORS: [&str; 13] = ["=", "+", "-", "*", "/", "%", "..", ">", "<", "==", ">=", "<=", "!="];

/// One classified range: bytes `start..end`, a token type, modifier bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Classified {
    pub start: usize,
    pub end: usize,
    pub kind: u32,
    pub mods: u32,
}

/// Every classified range of `text`, in order; `known` holds the built-in function names.
pub fn classify(text: &str, known: &BTreeSet<String>) -> Vec<Classified> {
    let outline = Outline::new(text);
    let declared = outline.declarations();
    let mut out = Vec::new();
    // the index of the next significant piece in `outline.toks`
    let mut k = 0;
    for p in &outline.pieces {
        let significant = !matches!(p.kind, PieceKind::Whitespace | PieceKind::LineComment | PieceKind::BlockComment);
        let class = match p.kind {
            PieceKind::LineComment | PieceKind::BlockComment => Some((COMMENT, 0)),
            PieceKind::String => Some((STRING, 0)),
            // a string left open runs to the end: still a string to the reader
            PieceKind::Invalid if text[p.start..].starts_with('"') => Some((STRING, 0)),
            PieceKind::Keyword => Some((KEYWORD, 0)),
            PieceKind::Integer => Some((NUMBER, 0)),
            PieceKind::Symbol if outline.decimal_dot(k) => Some((NUMBER, 0)),
            PieceKind::Symbol if OPERATORS.contains(&&text[p.start..p.end]) => Some((OPERATOR, 0)),
            PieceKind::Identifier => Some(role_class(outline.role(k, known, &declared))),
            _ => None,
        };
        if let Some((kind, mods)) = class {
            out.push(Classified { start: p.start, end: p.end, kind, mods });
        }
        if significant {
            k += 1;
        }
    }
    out
}

fn role_class(role: Role) -> (u32, u32) {
    let declaration = |d: bool| if d { DECLARATION } else { 0 };
    match role {
        Role::Function { builtin, declaration: d } => (FUNCTION, declaration(d) | if builtin { DEFAULT_LIBRARY } else { 0 }),
        Role::Parameter { declaration: d } => (PARAMETER, declaration(d)),
        Role::Variable { global, declaration: d, built_in } => (
            VARIABLE,
            declaration(d) | if global { STATIC } else { 0 } | if built_in { DEFAULT_LIBRARY | READONLY } else { 0 },
        ),
        Role::Property { declaration: d } => (PROPERTY, declaration(d)),
        Role::Namespace { declaration: d } => (NAMESPACE, declaration(d)),
    }
}

/// The LSP data of `classified` (`deltaLine, deltaStart, length, type, modifiers` per token).
pub fn encode(text: &str, classified: &[Classified]) -> Vec<u32> {
    let index = LineIndex::new(text);
    let mut data = Vec::with_capacity(classified.len() * 5);
    let (mut last_line, mut last_char) = (0, 0);
    for c in classified {
        for (line, character, length) in index.line_parts(c.start, c.end) {
            let delta_char = if line == last_line { character - last_char } else { character };
            data.extend([line - last_line, delta_char, length, c.kind, c.mods]);
            last_line = line;
            last_char = character;
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<(String, &'static str, Vec<&'static str>)> {
        let known: BTreeSet<String> = ["PRINT"].iter().map(|s| s.to_string()).collect();
        classify(text, &known)
            .into_iter()
            .map(|c| {
                let mods = (0..4).filter(|b| c.mods & (1 << b) != 0).map(|b| TOKEN_MODIFIERS[b]).collect();
                (text[c.start..c.end].to_string(), TOKEN_TYPES[c.kind as usize], mods)
            })
            .collect()
    }

    #[test]
    fn every_kind_of_piece() {
        let got = names("// hi\nx = 1.5 + f(\"s\") /* b */\nPRINT(_ARGS, true)\ny = \"open");
        let want: Vec<(&str, &str, Vec<&str>)> = vec![
            ("// hi", "comment", vec![]),
            ("x", "variable", vec!["declaration", "static"]),
            ("=", "operator", vec![]),
            ("1", "number", vec![]),
            (".", "number", vec![]),
            ("5", "number", vec![]),
            ("+", "operator", vec![]),
            ("f", "function", vec![]),
            ("\"s\"", "string", vec![]),
            ("/* b */", "comment", vec![]),
            ("PRINT", "function", vec!["defaultLibrary"]),
            ("_ARGS", "variable", vec!["defaultLibrary", "readonly", "static"]),
            ("true", "keyword", vec![]),
            ("y", "variable", vec!["declaration", "static"]),
            ("=", "operator", vec![]),
            ("\"open", "string", vec![]),
        ];
        let want: Vec<(String, &str, Vec<&str>)> = want.into_iter().map(|(t, k, m)| (t.to_string(), k, m)).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn relative_encoding_and_tokens_cut_at_line_breaks() {
        let text = "a = \"x\ny\"\n😀b = 1";
        let known = BTreeSet::new();
        let data = encode(text, &classify(text, &known));
        // a; =; "x (line 0); y" (line 1); b after the emoji (two UTF-16 units); =; 1
        assert_eq!(
            data,
            vec![
                0, 0, 1, VARIABLE, DECLARATION | STATIC, //
                0, 2, 1, OPERATOR, 0, //
                0, 2, 2, STRING, 0, //
                1, 0, 2, STRING, 0, //
            ]
            .into_iter()
            .chain([1, 2, 1, VARIABLE, DECLARATION | STATIC, 0, 2, 1, OPERATOR, 0, 0, 2, 1, NUMBER, 0])
            .collect::<Vec<u32>>()
        );
    }
}
