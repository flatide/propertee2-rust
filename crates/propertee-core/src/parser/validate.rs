//! Static scan for host restrictions (Java `interp/Validator`, ProperTee issue #9, spec v0.14.0
//! load-time rejection). OWNER: parser agent.
//!
//! Walks the WHOLE tree — dead branches included — in pre-order source order (exactly the order
//! of ANTLR's parse-tree children), reporting each hidden-keyword construct (`if` [incl. its
//! elseif chain], `loop` [all forms], `function`, `multi`, `thread`, `debug`) at the construct's
//! first token and each call of an ignored function at its NAME token (not the module alias).
//! A report never stops the descent into the construct's children. `on` and `otherwise` cannot
//! be hidden (spec v0.37.0), but what a handler or a fallback holds is scanned like any code.

use crate::ast::*;
use std::collections::HashSet;

/// One restriction violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// The keyword or function name.
    pub name: String,
    /// 1-based line of the construct's first token (or the call's name).
    pub line: u32,
    /// 0-based column of that token.
    pub col: u32,
}

impl Violation {
    /// `line L:C: 'X' is not available in this environment` (Java `Validator.validate`), the
    /// column counted from 1 as in every error report (spec v0.37.0).
    pub fn describe(&self) -> String {
        format!("line {}:{}: '{}' is not available in this environment", self.line, self.col + 1, self.name)
    }
}

/// Every violation in document order (empty = clean).
pub fn violations(
    program: &Program,
    hidden_keywords: &HashSet<String>,
    ignored_functions: &HashSet<String>,
) -> Vec<Violation> {
    let mut w = Walker { hidden: hidden_keywords, ignored: ignored_functions, out: Vec::new() };
    if hidden_keywords.is_empty() && ignored_functions.is_empty() {
        return w.out;
    }
    for s in &program.stmts {
        w.stmt(s);
    }
    w.out
}

/// Java `Validator.walk` over the AST, visiting children in parse-tree order.
struct Walker<'a> {
    hidden: &'a HashSet<String>,
    ignored: &'a HashSet<String>,
    out: Vec<Violation>,
}

impl Walker<'_> {
    /// `checkKeyword(keyword, ctx)` — reported at the construct's first token.
    fn keyword(&mut self, keyword: &str, at: &Span) {
        if self.hidden.contains(keyword) {
            self.out.push(Violation { name: keyword.to_string(), line: at.line, col: at.col });
        }
    }

    fn block(&mut self, b: &Block) {
        for s in b {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Assign { target, value, otherwise } => {
                self.lvalue(target);
                self.expr(value);
                self.otherwise(otherwise.as_ref());
            }
            StmtKind::If { arms, else_body } => {
                self.keyword("if", &s.span);
                for (cond, body) in arms {
                    self.expr(cond);
                    self.block(body);
                }
                if let Some(b) = else_body {
                    self.block(b);
                }
            }
            StmtKind::LoopCond { cond: iter, body, .. }
            | StmtKind::LoopValue { iter, body, .. }
            | StmtKind::LoopKeyValue { iter, body, .. } => {
                self.keyword("loop", &s.span);
                self.expr(iter);
                self.block(body);
            }
            StmtKind::FunctionDef(f) => {
                self.keyword("function", &f.span);
                self.block(&f.body);
            }
            StmtKind::Multi { limit, body, monitor, .. } => {
                self.keyword("multi", &s.span);
                if let Some(l) = limit {
                    self.expr(l);
                }
                self.block(body);
                if let Some(m) = monitor {
                    self.block(&m.body);
                }
            }
            StmtKind::Thread { key, call } => {
                self.keyword("thread", &s.span);
                if let Some(k) = key {
                    self.access(k);
                }
                self.call(call);
            }
            StmtKind::OnError(h) | StmtKind::OnStop(h) => self.block(&h.body),
            StmtKind::Debug => self.keyword("debug", &s.span),
            StmtKind::Return { value: Some(e), otherwise } | StmtKind::Expr { expr: e, otherwise } => {
                self.expr(e);
                self.otherwise(otherwise.as_ref());
            }
            StmtKind::Return { value: None, .. } | StmtKind::Break | StmtKind::Continue => {}
        }
    }

    /// An `otherwise` clause: its fallback's value, nested clause or block.
    fn otherwise(&mut self, o: Option<&Otherwise>) {
        let Some(o) = o else { return };
        match &o.fallback {
            Fallback::Continue { .. } | Fallback::Break { .. } => {}
            Fallback::Return { value, otherwise, .. } => {
                if let Some(e) = value {
                    self.expr(e);
                }
                self.otherwise(otherwise.as_deref());
            }
            Fallback::Block { body, .. } => self.block(body),
            Fallback::Value { expr, otherwise } => {
                self.expr(expr);
                self.otherwise(otherwise.as_deref());
            }
        }
    }

    fn lvalue(&mut self, l: &LValue) {
        if let LValue::Prop { base, access, .. } = l {
            self.lvalue(base);
            self.access(access);
        }
    }

    fn access(&mut self, a: &Access) {
        if let Access::Eval { expr, .. } = a {
            self.expr(expr);
        }
    }

    /// A function call: its NAME token is the report position (Java `c.funcName`).
    fn call(&mut self, c: &Call) {
        if self.ignored.contains(&c.name.name) {
            self.out.push(Violation { name: c.name.name.clone(), line: c.name.span.line, col: c.name.span.col });
        }
        for a in &c.args {
            self.expr(a);
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Call(c) => self.call(c),
            ExprKind::Object(entries) => {
                for en in entries {
                    self.expr(&en.value);
                }
            }
            ExprKind::List(items) => {
                for it in items {
                    self.expr(it);
                }
            }
            ExprKind::Range { start, end, step } => {
                self.expr(start);
                self.expr(end);
                if let Some(s) = step {
                    self.expr(s);
                }
            }
            ExprKind::Paren(x) | ExprKind::Neg(x) | ExprKind::Not(x) => self.expr(x),
            ExprKind::Member { base, access } => {
                self.expr(base);
                self.access(access);
            }
            ExprKind::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            ExprKind::And(l, r) | ExprKind::Or(l, r) => {
                self.expr(l);
                self.expr(r);
            }
            ExprKind::Int(_)
            | ExprKind::Decimal(_)
            | ExprKind::Str(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::Var(_)
            | ExprKind::Global(_) => {}
        }
    }
}
