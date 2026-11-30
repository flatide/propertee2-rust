//! An S-expression dump of a [`Program`] in the shape of ANTLR's `Trees.toStringTree` with rule
//! names (`(root (statement (assignment (lvalue x) = (expression (atom 1)))) <EOF>)`), so the
//! hand-written parser can be diffed against the reference ANTLR parser on every fixture
//! (`tools/ast/`). OWNER: parser agent.
//!
//! The tree is rebuilt from the AST: each AST node expands to the parse-tree rules it stands for
//! (an atom-kind [`Expr`] is `(expression (atom ...))`, a binary one carries its operator token
//! or `comparisonOp` node, an empty `block` prints bare). Terminal texts are the raw token texts
//! (string literals from their spans) with ANTLR's `Utils.escapeWhitespace`. Tokens the AST does
//! not keep (keywords, the operands of a decimal literal) come from re-lexing the source, which
//! also places empty blocks and `comparisonOp` nodes for the positions dump.

use super::lexer::{lex, tt, Token};
use super::{load_checks, validate};
use crate::ast::*;
use crate::error::TeeError;
use std::collections::HashSet;

/// The ANTLR-shaped tree text.
pub fn to_string_tree(program: &Program) -> String {
    let d = Dumper::new(program);
    let mut out = String::new();
    d.root(program).write_tree(&mut out);
    out
}

/// Pre-order `rule@L:C[s,e)` entries, space separated: each parse-tree rule node's first-token
/// position (from the AST spans where the AST keeps one) and its code-point range (`[]` for a
/// rule without tokens) — the Java side prints `ctx.getStart()` and
/// `[start.getStartIndex(), stop.getStopIndex() + 1)`.
pub fn positions(program: &Program) -> String {
    let d = Dumper::new(program);
    let mut out = String::new();
    d.root(program).write_positions(&mut out);
    out
}

/// One input in the diff tool's format (`tools/ast/AstDump.java` prints the same for ANTLR):
/// `tree …` + `pos …` lines, or `error L:C eof=… src=…` + `message …`; with `trace`, a final
/// `trace dDECISION@TOKEN=ALT …` line.
///
/// With `checks` = (hidden keywords, ignored functions), an input that parses also gets, after
/// `pos`, its load-time verdicts under those host restrictions, as `AstDump --checks` prints
/// them for Java `LoadChecks` and `Validator`: `load L:C <message>` (the first violation of the
/// spec v0.37.0 checks; `-` when there is none), `gate L:C <message>` (the first of those or of
/// the restrictions) and `scan <violation> | …` (every restriction violation). Positions are the
/// errors' own: the column from 0.
#[doc(hidden)]
pub fn reference_format(
    source: &str,
    source_id: &str,
    trace: bool,
    checks: Option<(&HashSet<String>, &HashSet<String>)>,
) -> String {
    let (result, decisions) = super::parse_with_trace(source, source_id, trace);
    let mut out = String::new();
    match result {
        Ok(program) => {
            out.push_str("tree ");
            out.push_str(&to_string_tree(&program));
            out.push_str("\npos");
            let pos = positions(&program);
            if !pos.is_empty() {
                out.push(' ');
                out.push_str(&pos);
            }
            out.push('\n');
            if let Some((hidden, ignored)) = checks {
                verdict("load", load_checks::first_violation(&program), &mut out);
                verdict("gate", load_checks::first_violation_with(&program, hidden, ignored), &mut out);
                let all: Vec<String> =
                    validate::violations(&program, hidden, ignored).iter().map(validate::Violation::describe).collect();
                out.push_str("scan");
                if !all.is_empty() {
                    out.push(' ');
                    out.push_str(&all.join(" | "));
                }
                out.push('\n');
            }
        }
        Err(e) => {
            out.push_str(&format!("error {}:{} eof={} src={}\n", e.line, e.col, e.at_eof, e.source_id));
            out.push_str(&format!("message {}\n", e.message));
        }
    }
    if trace {
        let items: Vec<String> = decisions.iter().map(|(d, at, alt)| format!("d{d}@{at}={alt}")).collect();
        out.push_str(&format!("trace {}\n", items.join(" ")));
    }
    out
}

/// One load-time verdict line: `label L:C <message>`, or `label -` when nothing is refused.
fn verdict(label: &str, refused: Option<TeeError>, out: &mut String) {
    match refused {
        Some(e) => out.push_str(&format!("{label} {}:{} {}\n", e.line, e.col, e.message)),
        None => out.push_str(&format!("{label} -\n")),
    }
}

/// A parse-tree node rebuilt from the AST.
enum Pt {
    Rule { name: &'static str, line: u32, col: u32, range: Option<(u32, u32)>, kids: Vec<Pt> },
    Term(String),
}

impl Pt {
    fn write_tree(&self, out: &mut String) {
        match self {
            Pt::Term(t) => escape_whitespace(t, out),
            Pt::Rule { name, kids, .. } => {
                if kids.is_empty() {
                    out.push_str(name);
                    return;
                }
                out.push('(');
                out.push_str(name);
                out.push(' ');
                for (i, k) in kids.iter().enumerate() {
                    if i > 0 {
                        out.push(' ');
                    }
                    k.write_tree(out);
                }
                out.push(')');
            }
        }
    }

    fn write_positions(&self, out: &mut String) {
        if let Pt::Rule { name, line, col, range, kids } = self {
            if !out.is_empty() {
                out.push(' ');
            }
            match range {
                Some((s, e)) => out.push_str(&format!("{name}@{line}:{col}[{s},{e})")),
                None => out.push_str(&format!("{name}@{line}:{col}[]")),
            }
            for k in kids {
                k.write_positions(out);
            }
        }
    }
}

/// ANTLR `Utils.escapeWhitespace(s, false)`.
fn escape_whitespace(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
}

fn term(s: &str) -> Pt {
    Pt::Term(s.to_string())
}

struct Dumper<'a> {
    text: &'a str,
    toks: Vec<Token>,
    /// Code-point index of every byte offset (valid at char boundaries).
    chars: Vec<u32>,
}

impl<'a> Dumper<'a> {
    fn new(program: &'a Program) -> Dumper<'a> {
        let text = program.file.text.as_str();
        let mut toks = lex(text).tokens;
        if toks.last().is_none_or(|t| t.ty != tt::EOF) {
            let n = text.len() as u32;
            toks.push(Token { ty: tt::EOF, start: n, end: n, line: 1, col: 0 });
        }
        let mut chars = vec![0u32; text.len() + 1];
        let mut ci = 0u32;
        for (b, c) in text.char_indices() {
            for k in 0..c.len_utf8() {
                chars[b + k] = ci;
            }
            ci += 1;
        }
        chars[text.len()] = ci;
        Dumper { text, toks, chars }
    }

    fn ch(&self, byte: u32) -> u32 {
        self.chars.get(byte as usize).copied().unwrap_or(0)
    }

    /// Index of the token starting at (or first after) byte offset `b`.
    fn at(&self, b: u32) -> usize {
        self.toks.partition_point(|t| t.start < b).min(self.toks.len() - 1)
    }

    /// Index of the token ending at byte offset `b`.
    fn ending(&self, b: u32) -> usize {
        self.toks.partition_point(|t| t.end < b).min(self.toks.len() - 1)
    }

    fn tok_text(&self, i: usize) -> String {
        let t = self.toks[i.min(self.toks.len() - 1)];
        if t.ty == tt::EOF {
            return "<EOF>".to_string();
        }
        self.text.get(t.start as usize..t.end as usize).unwrap_or("").to_string()
    }

    fn first(&self, s: &Span) -> usize {
        self.at(s.start)
    }

    fn last(&self, s: &Span) -> usize {
        self.ending(s.end)
    }

    /// A rule node positioned by an AST span.
    fn by_span(&self, name: &'static str, s: &Span, kids: Vec<Pt>) -> Pt {
        Pt::Rule { name, line: s.line, col: s.col, range: Some((self.ch(s.start), self.ch(s.end))), kids }
    }

    /// A rule node positioned by its first/last token.
    fn by_toks(&self, name: &'static str, first: usize, last: usize, kids: Vec<Pt>) -> Pt {
        let a = self.toks[first.min(self.toks.len() - 1)];
        let b = self.toks[last.min(self.toks.len() - 1)];
        Pt::Rule { name, line: a.line, col: a.col, range: Some((self.ch(a.start), self.ch(b.end))), kids }
    }

    fn root(&self, p: &Program) -> Pt {
        let mut kids: Vec<Pt> = p.imports.iter().map(|i| self.import(i)).collect();
        kids.extend(p.stmts.iter().map(|s| self.statement(s)));
        kids.push(term("<EOF>"));
        self.by_toks("root", 0, self.toks.len() - 1, kids)
    }

    fn import(&self, i: &Import) -> Pt {
        let mut kids = vec![term("import")];
        let first = i.path.first().map_or(0, |p| self.first(&p.span));
        let last = i.path.last().map_or(first, |p| self.last(&p.span));
        let mut path = Vec::new();
        for (k, seg) in i.path.iter().enumerate() {
            if k > 0 {
                path.push(term("."));
            }
            path.push(term(&seg.name));
        }
        kids.push(self.by_toks("modulePath", first, last, path));
        if let Some(v) = &i.version {
            kids.push(term("."));
            kids.push(term(&v.digits));
        }
        kids.push(term("as"));
        kids.push(term(&i.alias.name));
        self.by_span("importStmt", &i.span, kids)
    }

    /// A block whose preceding token is `prev` (`then`, `else`, `do`, a monitor interval).
    fn block(&self, b: &Block, prev: usize) -> Pt {
        match (b.first(), b.last()) {
            (Some(f), Some(l)) => {
                let kids = b.iter().map(|s| self.statement(s)).collect();
                self.by_toks("block", self.first(&f.span), self.last(&l.span), kids)
            }
            _ => {
                let t = self.toks[(prev + 1).min(self.toks.len() - 1)];
                Pt::Rule { name: "block", line: t.line, col: t.col, range: None, kids: Vec::new() }
            }
        }
    }

    /// `errorHandler` / `stopHandler`: the keyword, the name if any, `do`, the block and `end`.
    fn handler(&self, rule: &'static str, keyword: &'static str, h: &Handler) -> Pt {
        let mut kids = vec![term(keyword)];
        let mut do_tok = self.first(&h.span) + 1;
        if let Some(n) = &h.name {
            kids.push(term(&n.name));
            do_tok += 1;
        }
        kids.extend([term("do"), self.block(&h.body, do_tok), term("end")]);
        self.by_span(rule, &h.span, kids)
    }

    /// Index of a block's last token (its preceding token when empty).
    fn block_end(&self, b: &Block, prev: usize) -> usize {
        b.last().map_or(prev, |s| self.last(&s.span))
    }

    fn statement(&self, s: &Stmt) -> Pt {
        let inner = match &s.kind {
            StmtKind::Assign { target, value, .. } => {
                // the statement's span includes its `otherwise` clause; the assignment ends at the value
                let kids = vec![self.lvalue(target), term("="), self.expr(value)];
                self.by_toks("assignment", self.first(&s.span), self.last(&value.span), kids)
            }
            StmtKind::If { arms, else_body } => {
                let mut kids = Vec::new();
                let mut cursor = self.first(&s.span); // the `if`
                for (k, (cond, body)) in arms.iter().enumerate() {
                    kids.push(term(if k == 0 { "if" } else { "elseif" }));
                    kids.push(self.expr(cond));
                    kids.push(term("then"));
                    let then = self.last(&cond.span) + 1;
                    kids.push(self.block(body, then));
                    cursor = self.block_end(body, then);
                }
                if let Some(body) = else_body {
                    kids.push(term("else"));
                    let else_tok = cursor + 1;
                    kids.push(self.block(body, else_tok));
                }
                kids.push(term("end"));
                self.by_span("ifStatement", &s.span, kids)
            }
            StmtKind::LoopCond { cond, infinite, body } => {
                let mut kids = vec![term("loop"), self.expr(cond)];
                self.loop_tail(&mut kids, self.last(&cond.span), *infinite, body);
                self.by_span("iterationStmt", &s.span, kids)
            }
            StmtKind::LoopValue { var, iter, infinite, body } => {
                let mut kids = vec![term("loop"), term(&var.name), term("in"), self.expr(iter)];
                self.loop_tail(&mut kids, self.last(&iter.span), *infinite, body);
                self.by_span("iterationStmt", &s.span, kids)
            }
            StmtKind::LoopKeyValue { key, var, iter, infinite, body } => {
                let mut kids =
                    vec![term("loop"), term(&key.name), term(","), term(&var.name), term("in"), self.expr(iter)];
                self.loop_tail(&mut kids, self.last(&iter.span), *infinite, body);
                self.by_span("iterationStmt", &s.span, kids)
            }
            StmtKind::FunctionDef(f) => self.function_def(f),
            StmtKind::Multi { result_var, limit, body, monitor } => {
                let mut kids = vec![term("multi")];
                let mut cursor = self.first(&s.span);
                if let Some(r) = result_var {
                    kids.push(term(&r.name));
                    cursor = self.first(&r.span);
                }
                if let Some(l) = limit {
                    kids.push(term("limit"));
                    kids.push(self.expr(l));
                    cursor = self.last(&l.span);
                }
                kids.push(term("do"));
                let do_tok = cursor + 1;
                kids.push(self.block(body, do_tok));
                if let Some(m) = monitor {
                    let interval = self.first(&m.interval.span);
                    let mk = vec![term("monitor"), term(&m.interval.digits), self.block(&m.body, interval)];
                    kids.push(self.by_span("monitorClause", &m.span, mk));
                }
                kids.push(term("end"));
                self.by_span("parallelStmt", &s.span, kids)
            }
            StmtKind::Thread { key, call } => {
                let mut kids = vec![term("thread")];
                if let Some(k) = key {
                    kids.push(self.access(k));
                }
                kids.push(term(":"));
                kids.push(self.call(call));
                self.by_span("spawnStmt", &s.span, kids)
            }
            StmtKind::OnError(h) => self.handler("errorHandler", "onerror", h),
            StmtKind::OnStop(h) => self.handler("stopHandler", "onstop", h),
            StmtKind::Break => self.by_span("flowControl", &s.span, vec![term("break")]),
            StmtKind::Continue => self.by_span("flowControl", &s.span, vec![term("continue")]),
            StmtKind::Debug => self.by_span("flowControl", &s.span, vec![term("debug")]),
            StmtKind::Return { value, otherwise } => {
                let mut kids = vec![term("return")];
                if let Some(e) = value {
                    kids.push(self.expr(e));
                }
                if let Some(o) = otherwise {
                    kids.push(self.otherwise(o));
                }
                self.by_span("flowControl", &s.span, kids)
            }
            StmtKind::Expr { expr, .. } => self.expr(expr),
        };
        let mut kids = vec![inner];
        // `assignment otherwiseClause?` / `expression otherwiseClause?`: the clause is the
        // statement's second child (a `return`'s belongs to its `flowControl`)
        if let StmtKind::Assign { otherwise: Some(o), .. } | StmtKind::Expr { otherwise: Some(o), .. } = &s.kind {
            kids.push(self.otherwise(o));
        }
        self.by_span("statement", &s.span, kids)
    }

    /// `(otherwiseClause otherwise (fallback …))`
    fn otherwise(&self, o: &Otherwise) -> Pt {
        self.by_span("otherwiseClause", &o.span, vec![term("otherwise"), self.fallback(&o.fallback)])
    }

    fn fallback(&self, f: &Fallback) -> Pt {
        match f {
            Fallback::Continue { span } => self.by_span("fallback", span, vec![term("continue")]),
            Fallback::Break { span } => self.by_span("fallback", span, vec![term("break")]),
            Fallback::Return { span, value, otherwise } => {
                let mut kids = vec![term("return")];
                if let Some(e) = value {
                    kids.push(self.expr(e));
                }
                if let Some(o) = otherwise {
                    kids.push(self.otherwise(o));
                }
                self.by_span("fallback", span, kids)
            }
            Fallback::Block { span, name, body, .. } => {
                let mut kids = Vec::new();
                let mut do_tok = self.first(span);
                if let Some(n) = name {
                    kids.push(term(&n.name));
                    do_tok += 1;
                }
                kids.push(term("do"));
                kids.push(self.block(body, do_tok));
                kids.push(term("end"));
                self.by_span("fallback", span, kids)
            }
            Fallback::Value { expr, otherwise } => {
                let mut kids = vec![self.expr(expr)];
                let mut last = &expr.span;
                if let Some(o) = otherwise {
                    kids.push(self.otherwise(o));
                    last = &o.span;
                }
                self.by_toks("fallback", self.first(&expr.span), self.last(last), kids)
            }
        }
    }

    /// `infinite? do block end` after the token at `prev`.
    fn loop_tail(&self, kids: &mut Vec<Pt>, prev: usize, infinite: bool, body: &Block) {
        let mut cursor = prev;
        if infinite {
            kids.push(term("infinite"));
            cursor += 1;
        }
        kids.push(term("do"));
        kids.push(self.block(body, cursor + 1));
        kids.push(term("end"));
    }

    fn function_def(&self, f: &FunctionDef) -> Pt {
        let name = self.first(&f.name.span);
        let mut kids = vec![term("function"), term(&f.name.name), term("(")];
        let mut close = name + 2;
        if let (Some(a), Some(b)) = (f.params.first(), f.params.last()) {
            let mut pk = Vec::new();
            for (k, p) in f.params.iter().enumerate() {
                if k > 0 {
                    pk.push(term(","));
                }
                pk.push(term(&p.name));
            }
            let (first, last) = (self.first(&a.span), self.last(&b.span));
            kids.push(self.by_toks("parameterList", first, last, pk));
            close = last + 1;
        }
        kids.push(term(")"));
        kids.push(term("do"));
        kids.push(self.block(&f.body, close + 1));
        kids.push(term("end"));
        self.by_span("functionDef", &f.span, kids)
    }

    fn lvalue(&self, l: &LValue) -> Pt {
        match l {
            LValue::Var(id) => self.by_span("lvalue", &id.span, vec![term(&id.name)]),
            LValue::Global { name, span } => self.by_span("lvalue", span, vec![term("::"), term(&name.name)]),
            LValue::Prop { base, access, span } => {
                self.by_span("lvalue", span, vec![self.lvalue(base), term("."), self.access(access)])
            }
        }
    }

    fn access(&self, a: &Access) -> Pt {
        match a {
            Access::Static(id) => self.by_span("access", &id.span, vec![term(&id.name)]),
            Access::Index(lit) => self.by_span("access", &lit.span, vec![term(&lit.digits)]),
            Access::Key { span, .. } => self.by_span("access", span, vec![term(span.text())]),
            Access::Var { global, name, span } => {
                let mut kids = vec![term("$")];
                if *global {
                    kids.push(term("::"));
                }
                kids.push(term(&name.name));
                self.by_span("access", span, kids)
            }
            Access::Eval { expr, span } => {
                self.by_span("access", span, vec![term("$"), term("("), self.expr(expr), term(")")])
            }
        }
    }

    /// `(expression …)` for any expression.
    fn expr(&self, e: &Expr) -> Pt {
        let kids = match &e.kind {
            ExprKind::Member { base, access } => vec![self.expr(base), term("."), self.access(access)],
            ExprKind::Neg(x) => vec![term("-"), self.expr(x)],
            ExprKind::Not(x) => vec![term("not"), self.expr(x)],
            ExprKind::Binary { op, left, right } => {
                let op_pt = match op {
                    BinOp::Gt | BinOp::Lt | BinOp::Eq | BinOp::Ge | BinOp::Le | BinOp::Ne => {
                        let i = self.last(&left.span) + 1;
                        self.by_toks("comparisonOp", i, i, vec![term(op.text())])
                    }
                    _ => term(op.text()),
                };
                vec![self.expr(left), op_pt, self.expr(right)]
            }
            ExprKind::And(l, r) => vec![self.expr(l), term("and"), self.expr(r)],
            ExprKind::Or(l, r) => vec![self.expr(l), term("or"), self.expr(r)],
            _ => vec![self.atom(e)],
        };
        self.by_span("expression", &e.span, kids)
    }

    /// `(atom …)` for an atom-kind expression.
    fn atom(&self, e: &Expr) -> Pt {
        let kids = match &e.kind {
            ExprKind::Call(c) => vec![self.call(c)],
            ExprKind::Global(name) => vec![term("::"), term(name)],
            ExprKind::Var(name) => vec![term(name)],
            ExprKind::Decimal(_) => {
                let i = self.first(&e.span);
                vec![Pt::Term(self.tok_text(i)), term("."), Pt::Term(self.tok_text(i + 2))]
            }
            ExprKind::Int(digits) => vec![term(digits)],
            ExprKind::Str(_) => vec![term(e.span.text())],
            ExprKind::Bool(b) => vec![term(if *b { "true" } else { "false" })],
            ExprKind::Null => vec![term("null")],
            ExprKind::Object(entries) => {
                let mut ok = vec![term("{")];
                for (k, en) in entries.iter().enumerate() {
                    if k > 0 {
                        ok.push(term(","));
                    }
                    let key_text = match &en.key {
                        ObjKey::Str { span, .. } => span.text().to_string(),
                        ObjKey::Int(lit) => lit.digits.clone(),
                    };
                    let key = self.by_span("objectKey", en.key.span(), vec![Pt::Term(key_text)]);
                    let first = self.first(en.key.span());
                    let last = self.last(&en.value.span);
                    ok.push(self.by_toks("objectEntry", first, last, vec![key, term(":"), self.expr(&en.value)]));
                }
                ok.push(term("}"));
                vec![self.by_span("objectLiteral", &e.span, ok)]
            }
            ExprKind::List(items) => {
                let mut ak = vec![term("[")];
                for (k, it) in items.iter().enumerate() {
                    if k > 0 {
                        ak.push(term(","));
                    }
                    ak.push(self.expr(it));
                }
                ak.push(term("]"));
                vec![self.by_span("arrayLiteral", &e.span, ak)]
            }
            ExprKind::Range { start, end, step } => {
                let mut ak = vec![term("["), self.expr(start), term(".."), self.expr(end)];
                if let Some(s) = step {
                    ak.push(term(","));
                    ak.push(self.expr(s));
                }
                ak.push(term("]"));
                vec![self.by_span("arrayLiteral", &e.span, ak)]
            }
            ExprKind::Paren(x) => vec![term("("), self.expr(x), term(")")],
            // not atoms; `expr` never routes them here
            _ => Vec::new(),
        };
        self.by_span("atom", &e.span, kids)
    }

    fn call(&self, c: &Call) -> Pt {
        let mut kids = Vec::new();
        if let Some(a) = &c.alias {
            kids.push(term(&a.name));
            kids.push(term("::"));
        }
        kids.push(term(&c.name.name));
        kids.push(term("("));
        for (k, a) in c.args.iter().enumerate() {
            if k > 0 {
                kids.push(term(","));
            }
            kids.push(self.expr(a));
        }
        kids.push(term(")"));
        self.by_span("functionCall", &c.span, kids)
    }
}
