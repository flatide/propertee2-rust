//! The load-time checks of spec v0.37.0 (Java `interp/LoadChecks`). A script that breaks one does
//! not run: it is refused before its first statement, at the first violation in document order,
//! the way a blocked construct is (spec v0.14.0, [`super::validate`]). OWNER: parser agent.
//!
//! - `on error` comes right after the imports, at most once; `on stop` is the last statement of a
//!   function body, at most once (spec v0.39.0); `on` is followed by `error` or `stop`.
//! - The value of a `return` starts on the `return` line — line breaks do not end statements, so
//!   a bare `return` would otherwise take the next line as its value.
//! - `break` and `continue` act on a loop around them in the same function body. A function body
//!   and a monitor body are boundaries; a `multi` setup is not.
//!
//! Each error carries the position of the token it is reported at (1-based line, 0-based column)
//! and no source id: the caller names the source of an imported module.

use super::validate;
use crate::ast::*;
use crate::error::TeeError;
use std::collections::HashSet;

/// The first violation of the load-time checks (spec v0.37.0, v0.39.0) in document order, or `None`
/// (Java `LoadChecks.firstViolation(root)`).
pub fn first_violation(program: &Program) -> Option<TeeError> {
    // the handler in its place is the root's FIRST statement, an `on error`, and nothing else
    let placed = match program.stmts.first().map(|s| &s.kind) {
        Some(StmtKind::OnError(h)) if h.name.name == "error" => Some(h),
        _ => None,
    };
    let mut w = Walker { placed, out: Vec::new() };
    w.block(&program.stmts, 0);
    let mut first: Option<&Violation> = None;
    for v in &w.out {
        if first.is_none_or(|f| (v.line, v.col) < (f.line, f.col)) {
            first = Some(v);
        }
    }
    first.map(|v| TeeError::at(v.message, pos(v.line), pos(v.col)))
}

/// The first violation of these checks, or of the host restrictions when given, in document order
/// (Java `LoadChecks.firstViolation(root, hiddenKeywords, ignoredFunctions)`).
pub fn first_violation_with(
    program: &Program,
    hidden: &HashSet<String>,
    ignored: &HashSet<String>,
) -> Option<TeeError> {
    let own = first_violation(program);
    if hidden.is_empty() && ignored.is_empty() {
        return own;
    }
    // Java `Validator.firstViolation`
    let blocked = validate::violations(program, hidden, ignored).into_iter().next().map(|v| {
        TeeError::at(format!("'{}' is not available in this environment", v.name), pos(v.line), pos(v.col))
    });
    match (own, blocked) {
        (own, None) => own,
        (None, blocked) => blocked,
        (Some(own), Some(blocked)) => {
            let blocked_first = (blocked.line, blocked.col) < (own.line, own.col);
            Some(if blocked_first { blocked } else { own })
        }
    }
}

/// A 1-based line / 0-based column as Java's `int`.
fn pos(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

/// An `on stop` anywhere but at the end of a function body (spec v0.39.0).
const ON_STOP_PLACE: &str = "'on stop' must come at the end of a function";

/// Java `LoadChecks.isOnStop`: an `on stop` statement.
fn is_on_stop(s: &Stmt) -> bool {
    matches!(&s.kind, StmtKind::OnError(h) if h.name.name == "stop")
}

/// One violation: its message and the position of the token it is reported at.
struct Violation {
    message: &'static str,
    line: u32,
    col: u32,
}

/// Java `LoadChecks.walk` over the AST, visiting statements in parse-tree order (expressions hold
/// no statement). `loops` counts the loops around a statement within its function body.
struct Walker<'a> {
    /// The handler in its place, if the script has one there.
    placed: Option<&'a ErrorHandler>,
    out: Vec<Violation>,
}

impl Walker<'_> {
    fn report(&mut self, message: &'static str, at: &Span) {
        self.out.push(Violation { message, line: at.line, col: at.col });
    }

    fn block(&mut self, b: &Block, loops: u32) {
        for s in b {
            self.stmt(s, loops);
        }
    }

    fn stmt(&mut self, s: &Stmt, loops: u32) {
        match &s.kind {
            StmtKind::OnError(h) => {
                match h.name.name.as_str() {
                    "error" => {
                        if !self.placed.is_some_and(|p| std::ptr::eq(p, h)) {
                            let message = match self.placed {
                                Some(_) => "A script can have only one 'on error'",
                                None => "'on error' must come right after the imports",
                            };
                            self.report(message, &h.span);
                        }
                    }
                    // in its place, at the end of a function body, it is checked by `function_body`
                    "stop" => self.report(ON_STOP_PLACE, &h.span),
                    _ => self.report("Expected 'error' or 'stop' after 'on'", &h.name.span),
                }
                self.block(&h.body, loops);
            }
            StmtKind::Break if loops == 0 => self.report("'break' must be inside a loop", &s.span),
            StmtKind::Continue if loops == 0 => self.report("'continue' must be inside a loop", &s.span),
            StmtKind::Return { value, otherwise } => {
                self.same_line(&s.span, value.as_ref());
                self.otherwise(otherwise.as_ref(), loops);
            }
            StmtKind::Assign { otherwise, .. } | StmtKind::Expr { otherwise, .. } => {
                self.otherwise(otherwise.as_ref(), loops);
            }
            StmtKind::If { arms, else_body } => {
                for (_, body) in arms {
                    self.block(body, loops);
                }
                if let Some(b) = else_body {
                    self.block(b, loops);
                }
            }
            // a loop body adds a loop; a function body and a monitor body start without one
            StmtKind::LoopCond { body, .. }
            | StmtKind::LoopValue { body, .. }
            | StmtKind::LoopKeyValue { body, .. } => self.block(body, loops + 1),
            StmtKind::FunctionDef(f) => self.function_body(&f.body),
            StmtKind::Multi { body, monitor, .. } => {
                self.block(body, loops);
                if let Some(m) = monitor {
                    self.block(&m.body, 0);
                }
            }
            StmtKind::Break | StmtKind::Continue | StmtKind::Thread { .. } | StmtKind::Debug => {}
        }
    }

    /// A function body, which starts without a loop around it. An `on stop` among its statements
    /// is in its place as the last one (spec v0.39.0, Java `onStopPlacement`); before an `on stop`
    /// that is, it is a second one.
    fn function_body(&mut self, body: &Block) {
        let ends_with_on_stop = body.last().is_some_and(is_on_stop);
        for (i, s) in body.iter().enumerate() {
            match &s.kind {
                StmtKind::OnError(h) if h.name.name == "stop" => {
                    if i + 1 != body.len() {
                        let message = if ends_with_on_stop { "A function can have only one 'on stop'" } else { ON_STOP_PLACE };
                        self.report(message, &h.span);
                    }
                    self.block(&h.body, 0);
                }
                _ => self.stmt(s, 0),
            }
        }
    }

    /// An `otherwise` clause: a fallback `break`, `continue` or `return` is checked like the
    /// statement; a fallback block keeps the loops around its statement.
    fn otherwise(&mut self, o: Option<&Otherwise>, loops: u32) {
        let Some(o) = o else { return };
        match &o.fallback {
            Fallback::Break { span } if loops == 0 => self.report("'break' must be inside a loop", span),
            Fallback::Continue { span } if loops == 0 => self.report("'continue' must be inside a loop", span),
            Fallback::Break { .. } | Fallback::Continue { .. } => {}
            Fallback::Return { span, value, otherwise } => {
                self.same_line(span, value.as_deref());
                self.otherwise(otherwise.as_deref(), loops);
            }
            Fallback::Block { body, .. } => self.block(body, loops),
            Fallback::Value { otherwise, .. } => self.otherwise(otherwise.as_deref(), loops),
        }
    }

    /// Java `sameLine`: the value of the `return` at `keyword` starts on the keyword's line.
    fn same_line(&mut self, keyword: &Span, value: Option<&Expr>) {
        if value.is_some_and(|v| v.span.line != keyword.line) {
            self.report("The value of 'return' must start on the same line", keyword);
        }
    }
}
