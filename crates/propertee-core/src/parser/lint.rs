//! The unknown-function lint (propertee-js `lintUnknownFunctions`, the playground's `pt_validate`,
//! the language server's warnings): since spec v0.12.0 ALL-CAPS names belong to built-in and host
//! functions, so a call of an ALL-CAPS name a run does not know can only fail — "Unknown function"
//! when it runs. The nearest known name within edit distance 2 is the suggestion.
//!
//! With [`super::pieces`] and [`crate::builtin::docs`], what a tool that reads scripts without
//! running them needs (`docs/embedding.md`, "For editors and tools"):
//!
//! ```
//! use propertee_core::builtin::docs;
//! use propertee_core::parser::{self, lint, PieceKind};
//!
//! let source = "x = SUBSTRNG(\"abc\", 2) // typo";
//! // every piece the lexer reads, whitespace and comments included; never fails
//! let comment = parser::pieces(source).into_iter().find(|p| p.kind == PieceKind::LineComment).unwrap();
//! assert_eq!(comment.text(source), "// typo");
//! // calls of ALL-CAPS functions the runtime does not have, with the nearest known name
//! let program = parser::parse(source, "x.tee").unwrap();
//! let unknown = lint::unknown_functions(&program, &lint::known_names(&[]));
//! assert_eq!(unknown[0].suggestion.as_deref(), Some("SUBSTRING"));
//! // the reference of a built-in, in English and Korean
//! let d = docs::doc("SUBSTRING").unwrap();
//! assert_eq!(d.signature, "SUBSTRING(s, start, [length])");
//! assert_eq!(docs::parameters(d.forms()[0]), ["s", "start", "[length]"]);
//! ```

use crate::ast::{Access, Call, Expr, ExprKind, Fallback, LValue, Otherwise, Program, Stmt, StmtKind};
use crate::builtin::{Builtins, BuiltinsConfig};
use crate::interp::INTERPRETER_DISPATCHED_NAMES;
use std::collections::BTreeSet;

/// The ALL-CAPS namespace reserved for builtins and hosts (`^[A-Z][A-Z0-9_]*$`).
pub fn is_reserved_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some('A'..='Z')) && chars.all(|c| matches!(c, 'A'..='Z' | '0'..='9' | '_'))
}

/// Levenshtein distance over UTF-16 units (the names compared are ASCII).
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<u16> = a.encode_utf16().collect();
    let b: Vec<u16> = b.encode_utf16().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            cur[j] = if a[i - 1] == b[j - 1] { prev[j - 1] } else { 1 + prev[j - 1].min(prev[j]).min(cur[j - 1]) };
        }
        prev = cur;
    }
    prev[b.len()]
}

/// propertee-js `nearestName`: the known name within edit distance 2, smallest distance first,
/// ties alphabetical; `None` if none is that close.
pub fn nearest_name<'a>(name: &str, known: &'a BTreeSet<String>) -> Option<&'a str> {
    let mut best: Option<&str> = None;
    let mut best_dist = 3;
    let len = name.encode_utf16().count();
    for c in known {
        // the distance is at least the length difference: skip what cannot be within 2
        if len.abs_diff(c.encode_utf16().count()) > 2 {
            continue;
        }
        let d = edit_distance(name, c);
        if d < best_dist || (d == best_dist && best.is_some_and(|b| c.as_str() < b)) {
            best = Some(c);
            best_dist = d;
        }
    }
    best
}

/// The names a run of this configuration knows: the catalog, the interpreter-dispatched four,
/// and the host's externals — the ALL-CAPS ones only.
pub fn known_names(externals: &[String]) -> BTreeSet<String> {
    let mut known: BTreeSet<String> = Builtins::standard(BuiltinsConfig::default()).names().into_iter().collect();
    known.extend(INTERPRETER_DISPATCHED_NAMES.iter().map(|s| s.to_string()));
    known.extend(externals.iter().cloned());
    known.retain(|n| is_reserved_name(n));
    known
}

/// One unknown-function finding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unknown {
    /// The name called.
    pub name: String,
    /// The call name's line, counted from 1.
    pub line: u32,
    /// The call name's column, counted from 1.
    pub column: u32,
    /// The nearest known name, if one is within edit distance 2.
    pub suggestion: Option<String>,
    /// The call name's byte range in the source.
    pub start: u32,
    /// Just past the call name's last byte.
    pub end: u32,
}

/// Every call of an unknown ALL-CAPS function, in source order (dead branches and `thread`
/// spawns included). Iterative: no recursion over the tree.
pub fn unknown_functions(program: &Program, known: &BTreeSet<String>) -> Vec<Unknown> {
    enum Node<'a> {
        Stmt(&'a Stmt),
        Expr(&'a Expr),
        LValue(&'a LValue),
        Access(&'a Access),
        Call(&'a Call),
        Otherwise(&'a Otherwise),
    }
    let mut out = Vec::new();
    // a stack in reverse source order, so popping visits nodes in source order
    let mut stack: Vec<Node<'_>> = program.stmts.iter().rev().map(Node::Stmt).collect();
    while let Some(node) = stack.pop() {
        let mut children: Vec<Node<'_>> = Vec::new();
        match node {
            Node::Stmt(s) => match &s.kind {
                StmtKind::Assign { target, value, otherwise } => {
                    children.push(Node::LValue(target));
                    children.push(Node::Expr(value));
                    children.extend(otherwise.iter().map(Node::Otherwise));
                }
                StmtKind::If { arms, else_body } => {
                    for (cond, body) in arms {
                        children.push(Node::Expr(cond));
                        children.extend(body.iter().map(Node::Stmt));
                    }
                    if let Some(b) = else_body {
                        children.extend(b.iter().map(Node::Stmt));
                    }
                }
                StmtKind::LoopCond { cond, body, .. } => {
                    children.push(Node::Expr(cond));
                    children.extend(body.iter().map(Node::Stmt));
                }
                StmtKind::LoopValue { iter, body, .. } | StmtKind::LoopKeyValue { iter, body, .. } => {
                    children.push(Node::Expr(iter));
                    children.extend(body.iter().map(Node::Stmt));
                }
                StmtKind::FunctionDef(def) => children.extend(def.body.iter().map(Node::Stmt)),
                StmtKind::Multi { limit, body, monitor, .. } => {
                    if let Some(l) = limit {
                        children.push(Node::Expr(l));
                    }
                    children.extend(body.iter().map(Node::Stmt));
                    if let Some(m) = monitor {
                        children.extend(m.body.iter().map(Node::Stmt));
                    }
                }
                StmtKind::Thread { key, call } => {
                    if let Some(k) = key {
                        children.push(Node::Access(k));
                    }
                    children.push(Node::Call(call));
                }
                StmtKind::OnError(handler) | StmtKind::OnStop(handler) => {
                    children.extend(handler.body.iter().map(Node::Stmt))
                }
                StmtKind::Return { value, otherwise } => {
                    children.extend(value.iter().map(Node::Expr));
                    children.extend(otherwise.iter().map(Node::Otherwise));
                }
                StmtKind::Expr { expr, otherwise } => {
                    children.push(Node::Expr(expr));
                    children.extend(otherwise.iter().map(Node::Otherwise));
                }
                StmtKind::Break | StmtKind::Continue | StmtKind::Debug => {}
            },
            Node::Otherwise(o) => match &o.fallback {
                Fallback::Continue { .. } | Fallback::Break { .. } => {}
                Fallback::Return { value, otherwise, .. } => {
                    children.extend(value.iter().map(|e| Node::Expr(e)));
                    children.extend(otherwise.iter().map(|o| Node::Otherwise(o)));
                }
                Fallback::Block { body, .. } => children.extend(body.iter().map(Node::Stmt)),
                Fallback::Value { expr, otherwise } => {
                    children.push(Node::Expr(expr));
                    children.extend(otherwise.iter().map(|o| Node::Otherwise(o)));
                }
            },
            Node::Expr(e) => match &e.kind {
                ExprKind::Call(call) => children.push(Node::Call(call)),
                ExprKind::Object(entries) => {
                    children.extend(entries.iter().map(|entry| Node::Expr(&entry.value)));
                }
                ExprKind::List(items) => children.extend(items.iter().map(Node::Expr)),
                ExprKind::Range { start, end, step } => {
                    children.push(Node::Expr(start));
                    children.push(Node::Expr(end));
                    if let Some(s) = step {
                        children.push(Node::Expr(s));
                    }
                }
                ExprKind::Paren(inner) | ExprKind::Neg(inner) | ExprKind::Not(inner) => children.push(Node::Expr(inner)),
                ExprKind::Member { base, access } => {
                    children.push(Node::Expr(base));
                    children.push(Node::Access(access));
                }
                ExprKind::Binary { left, right, .. } | ExprKind::And(left, right) | ExprKind::Or(left, right) => {
                    children.push(Node::Expr(left));
                    children.push(Node::Expr(right));
                }
                ExprKind::Int(_)
                | ExprKind::Decimal(_)
                | ExprKind::Str(_)
                | ExprKind::Bool(_)
                | ExprKind::Null
                | ExprKind::Var(_)
                | ExprKind::Global(_) => {}
            },
            Node::LValue(lv) => {
                if let LValue::Prop { base, access, .. } = lv {
                    children.push(Node::LValue(base));
                    children.push(Node::Access(access));
                }
            }
            Node::Access(a) => {
                if let Access::Eval { expr, .. } = a {
                    children.push(Node::Expr(expr));
                }
            }
            Node::Call(call) => {
                let name = &call.name.name;
                if is_reserved_name(name) && !known.contains(name) {
                    out.push(Unknown {
                        name: name.clone(),
                        line: call.name.span.line,
                        column: call.name.span.col + 1,
                        suggestion: nearest_name(name, known).map(str::to_string),
                        start: call.name.span.start,
                        end: call.name.span.end,
                    });
                }
                children.extend(call.args.iter().map(Node::Expr));
            }
        }
        stack.extend(children.into_iter().rev());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_name_ties_are_alphabetical() {
        let known: BTreeSet<String> = ["ABC", "ABD", "XYZ"].iter().map(|s| s.to_string()).collect();
        assert_eq!(nearest_name("ABX", &known), Some("ABC"));
        assert_eq!(nearest_name("QQQQQ", &known), None);
        assert_eq!(nearest_name("AB", &known), Some("ABC"));
        assert_eq!(nearest_name("A", &known), Some("ABC"), "distance 2 by length alone");
        assert_eq!(nearest_name("ABCDE", &known), Some("ABC"));
        assert_eq!(nearest_name("ABCDEF", &known), None);
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("", "abc"), 3);
        assert!(is_reserved_name("A1_B") && !is_reserved_name("a") && !is_reserved_name("_A") && !is_reserved_name("Ab"));
    }

    #[test]
    fn known_names_cover_the_catalog_and_the_dispatched_four() {
        let known = known_names(&["MY_FN".to_string(), "lower".to_string()]);
        for n in ["PRINT", "SLEEP", "FAIL", "UNWRAP", "LEN", "HTTP_GET", "FILE_LINES", "SHELL_CTX", "MY_FN"] {
            assert!(known.contains(n), "{n}");
        }
        assert!(!known.contains("lower"));
    }
}
