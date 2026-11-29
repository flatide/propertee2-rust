//! The recursive-descent parser: one method per grammar rule, mirroring the ANTLR 4.9.3
//! generated `ProperTeeParser` statement for statement — the same `setState(N)` numbers, the same
//! `_errHandler.sync` points, `adaptivePredict` at the same decisions (through
//! [`super::predict::Simulator`]) and LL(1) switches elsewhere — together with the runtime
//! pieces they rely on (`Parser.match/consume/enterRule/precpred`, `DefaultErrorStrategy`).
//! That makes the chosen alternatives and the FIRST syntax error (position, EOF flag and
//! message; Java `Parsing`'s throwing listener stops at the first) those of the reference.
//!
//! Left-recursive `expression`/`lvalue` are ANTLR's precedence-climbing rewrite: a primary
//! (`atom`, `'-' expression(7)`, `not expression(6)`) and then a loop of operator alternatives
//! guarded by `precpred` (member access 8, `* / %` 5, `+ -` 4, comparisons 3, `and` 2, `or` 1;
//! binary operators left-associative).
//!
//! Stack use: the functions on the recursion path return boxed nodes and delegate each
//! alternative to its own method, so a nesting level costs little stack even in debug builds;
//! error construction is out of line. [`MAX_RULE_DEPTH`] bounds the recursion and the depth of
//! the tree built (operator chains loop in the parser but nest in the tree).

use super::atn::{
    atn, Atn, TokSet, BLOCK_START, EOF, EPSILON, PLUS_BLOCK_START, PLUS_LOOP_BACK, STAR_BLOCK_START, STAR_LOOP_BACK,
    STAR_LOOP_ENTRY,
};
use super::lexer::{tt::*, Lexed, Token};
use super::predict::{PredictFail, Simulator};
use super::stream::{LexRaised, Tokens};
use crate::ast::*;
use crate::error::SyntaxError;
use std::sync::Arc;

type R<T> = Result<T, Box<SyntaxError>>;

/// Maximum nesting depth: of rule invocations (each parenthesis level is two, each nested block
/// three, each chained `otherwise` two, each nested `otherwise` block four) and of the tree built,
/// where a left-associative chain nests one level per operator (`a + b + c` is `(a + b) + c`,
/// `a.b.c` is `(a.b).c`): rule depth plus the depth of any expression or lvalue subtree never
/// exceeds it by more than one. Java recurses until the JVM stack overflows — a crash, not a
/// syntax error (its parser loops over chains, but evaluating one of roughly 5,000 terms
/// overflows); the port rejects deeper nesting with a syntax error instead, so neither the parser
/// nor the predictor, nor dropping, validating or walking the tree can overflow the native or
/// wasm stack.
///
/// The limit bounds the stack, not the cost of rejecting deeper input: the prediction of an outer
/// decision (an array literal's range-or-list choice, a call's lookahead) looks through the whole
/// nesting before the parser reaches the limit, and the error it finds there can be the one the
/// jar reports, so the lookahead is not cut short. Rejecting costs about 12 KB of heap per level
/// (a 2 MB file of `[`: 8 GB and 46 s): bound the size of untrusted input.
pub const MAX_RULE_DEPTH: usize = 400;

/// FIRST(statement) — the LL(1) test of `statement*` in `root` and `block`.
const STATEMENT_FIRST: TokSet = tokset(&[
    LPAREN,
    MINUS,
    LBRACE,
    LBRACK,
    K_IF,
    K_LOOP,
    K_BREAK,
    K_CONTINUE,
    K_FUNCTION,
    K_SPAWN,
    K_RETURN,
    K_NOT,
    K_TRUE,
    K_FALSE,
    K_NULL,
    K_MULTI,
    K_DEBUG,
    K_ON,
    GLOBAL_PREFIX,
    ID,
    INTEGER,
    STRING,
]);

/// FIRST(expression) — the LL(1) test of optional argument / element lists.
const EXPRESSION_FIRST: TokSet =
    tokset(&[LPAREN, MINUS, LBRACE, LBRACK, K_NOT, K_TRUE, K_FALSE, K_NULL, GLOBAL_PREFIX, ID, INTEGER, STRING]);

const MUL_OPS: TokSet = tokset(&[STAR, SLASH, PERCENT]);
const ADD_OPS: TokSet = tokset(&[MINUS, PLUS]);
const CMP_OPS: TokSet = tokset(&[GT, LT, EQ, GE, LE, NE]);
const BOOLS: TokSet = tokset(&[K_TRUE, K_FALSE]);
const KEYS: TokSet = tokset(&[INTEGER, STRING]);

const fn tokset(types: &[i32]) -> TokSet {
    let mut bits = 0u64;
    let mut i = 0;
    while i < types.len() {
        bits |= 1u64 << (types[i] + 2);
        i += 1;
    }
    TokSet::from_bits(bits)
}

/// Decision trace entry: (decision, token index at the decision, predicted alternative).
pub(crate) type TraceEntry = (usize, usize, u32);

pub(crate) struct Parser {
    file: Arc<SourceFile>,
    /// `CharStream.getSourceName()` (`<unknown>` when empty) — `SyntaxError::source_id`.
    source_name: String,
    atn: &'static Atn,
    ts: Tokens,
    /// `Recognizer._stateNumber`.
    state: usize,
    /// Invoking states of the active rule contexts (root excluded), outermost first.
    ctx: Vec<usize>,
    /// `Parser._precedenceStack` (starts as `[0]`).
    prec: Vec<i32>,
    /// `DefaultErrorStrategy.nextTokensState` / `nextTokensContext` (as the invoking-state chain).
    next_tokens_ctx: Option<(usize, Vec<usize>)>,
    sim: Simulator,
    /// Depth of the expression (or access / argument list) subtree just built — set by every
    /// method returning one, read by the caller combining it (chains are bounded by it).
    depth: usize,
    pub(crate) trace: Option<Vec<TraceEntry>>,
}

/// Java `Interpreter.unescape`: drop the quotes; `\"` `\\` `\n` `\t` `\r` are escapes, any other
/// backslash pair is kept as written.
pub(crate) fn unescape(quoted: &str) -> String {
    let inner = quoted.strip_prefix('"').unwrap_or(quoted);
    let inner = inner.strip_suffix('"').unwrap_or(inner);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(n) => {
                out.push('\\');
                out.push(n);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// `DefaultErrorStrategy.escapeWSAndQuote`.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t"))
}

impl Parser {
    /// A parser predicting with `sim` (a warm memo answers exactly as a cold one).
    pub(crate) fn new(file: Arc<SourceFile>, source_name: String, lexed: Lexed, sim: Simulator) -> Parser {
        Parser {
            file,
            source_name,
            atn: atn(),
            ts: Tokens::new(lexed),
            state: usize::MAX,
            ctx: Vec::new(),
            prec: vec![0],
            next_tokens_ctx: None,
            sim,
            depth: 0,
            trace: None,
        }
    }

    /// The prediction memo, for the next parse.
    pub(crate) fn into_simulator(self) -> Simulator {
        self.sim
    }

    // ---- error reporting (ANTLR listener → Parsing.SyntaxException) --------------------------

    /// `notifyErrorListeners(offendingToken, msg)` through the throwing listener. The message
    /// counts the column from 1 (Java `Parsing.Throwing`, spec v0.37.0); `col` stays ANTLR's.
    #[cold]
    #[inline(never)]
    fn error_at(&self, tok: Token, msg: String) -> Box<SyntaxError> {
        Box::new(SyntaxError {
            message: format!("syntax error at {}:{} - {}", tok.line, tok.col + 1, msg),
            at_eof: tok.ty == EOF,
            source_id: self.source_name.clone(),
            line: tok.line as i32,
            col: tok.col as i32,
        })
    }

    /// The lexer's error (`Lexer.notifyListeners`: no offending token, so never at EOF).
    #[cold]
    #[inline(never)]
    fn lex_error(&self, _: LexRaised) -> Box<SyntaxError> {
        let (line, col, msg) = match &self.ts.lex_error {
            Some(e) => (e.line, e.col, e.msg.clone()),
            None => (1, 0, "token recognition error".to_string()),
        };
        Box::new(SyntaxError {
            message: format!("syntax error at {line}:{} - {msg}", col + 1),
            at_eof: false,
            source_id: self.source_name.clone(),
            line: line as i32,
            col: col as i32,
        })
    }

    fn text(&self, tok: Token) -> &str {
        if tok.ty == EOF {
            return "<EOF>";
        }
        self.file.text.get(tok.start as usize..tok.end as usize).unwrap_or("")
    }

    /// `getTokenErrorDisplay`.
    fn display(&self, tok: Token) -> String {
        quote(self.text(tok))
    }

    /// `reportNoViableAlternative` (its `getText` fills the token stream first).
    #[cold]
    #[inline(never)]
    fn no_viable_alt(&self, start: usize, offending: usize) -> Box<SyntaxError> {
        let start_tok = self.ts.get(start);
        let input = if start_tok.ty == EOF {
            "<EOF>".to_string()
        } else {
            if let Err(l) = self.ts.fill() {
                return self.lex_error(l);
            }
            let mut s = String::new();
            for i in start..=offending.min(self.ts.toks.len().saturating_sub(1)) {
                let t = self.ts.get(i);
                if t.ty == EOF {
                    break;
                }
                s.push_str(self.text(t));
            }
            s
        };
        self.error_at(self.ts.get(offending), format!("no viable alternative at input {}", quote(&input)))
    }

    /// `NoViableAltException(this)` of an LL(1) switch.
    #[cold]
    #[inline(never)]
    fn no_viable_here(&self) -> Box<SyntaxError> {
        let p = self.ts.index();
        self.no_viable_alt(p, p)
    }

    /// `Parser.getExpectedTokens()`.
    fn expected(&self) -> TokSet {
        self.atn.expected_tokens(self.state, &self.ctx)
    }

    /// `reportInputMismatch` of `new InputMismatchException(this)`.
    #[cold]
    #[inline(never)]
    fn input_mismatch(&self) -> Box<SyntaxError> {
        let tok = self.ts.lt1();
        self.error_at(tok, format!("mismatched input {} expecting {}", self.display(tok), self.expected().display()))
    }

    /// `reportUnwantedToken`.
    #[cold]
    #[inline(never)]
    fn unwanted_token(&self) -> Box<SyntaxError> {
        let tok = self.ts.lt1();
        self.error_at(tok, format!("extraneous input {} expecting {}", self.display(tok), self.expected().display()))
    }

    /// `singleTokenDeletion` (any applicable deletion is reported, which ends the parse).
    #[cold]
    #[inline(never)]
    fn single_token_deletion(&self) -> R<()> {
        let next = self.ts.lt(2).map_err(|l| self.lex_error(l))?.ty;
        if self.expected().contains(next) {
            return Err(self.unwanted_token());
        }
        Ok(())
    }

    /// `DefaultErrorStrategy.recoverInline` — every outcome reports the error.
    #[cold]
    #[inline(never)]
    fn recover_inline(&self) -> Box<SyntaxError> {
        if let Err(e) = self.single_token_deletion() {
            return e;
        }
        // singleTokenInsertion
        let la = self.ts.la1();
        if let Some(t0) = self.atn.states[self.state].trans.first() {
            if self.atn.look(t0.target(), Some(&self.ctx)).contains(la) {
                let tok = self.ts.lt1();
                return self.error_at(tok, format!("missing {} at {}", self.expected().display(), self.display(tok)));
            }
        }
        let tok = self.ts.lt1();
        let expected = match &self.next_tokens_ctx {
            None => self.expected(),
            Some((state, ctx)) => self.atn.expected_tokens(*state, ctx),
        };
        self.error_at(tok, format!("mismatched input {} expecting {}", self.display(tok), expected.display()))
    }

    /// `DefaultErrorStrategy.sync`.
    fn sync(&mut self) -> R<()> {
        let la = self.ts.la1();
        let next = self.atn.next_tokens(self.state);
        if next.contains(la) {
            self.next_tokens_ctx = None;
            return Ok(());
        }
        if next.contains(EPSILON) {
            if self.next_tokens_ctx.is_none() {
                self.next_tokens_ctx = Some((self.state, self.ctx.clone()));
            }
            return Ok(());
        }
        self.sync_failed()
    }

    #[cold]
    #[inline(never)]
    fn sync_failed(&self) -> R<()> {
        match self.atn.states[self.state].kind {
            BLOCK_START | PLUS_BLOCK_START | STAR_BLOCK_START | STAR_LOOP_ENTRY => {
                self.single_token_deletion()?;
                Err(self.input_mismatch())
            }
            STAR_LOOP_BACK | PLUS_LOOP_BACK => Err(self.unwanted_token()),
            _ => Ok(()),
        }
    }

    // ---- Parser runtime ---------------------------------------------------------------------

    fn set_state(&mut self, s: usize) {
        self.state = s;
    }

    fn la(&self) -> i32 {
        self.ts.la1()
    }

    /// `Parser.consume()` (EOF is never consumed).
    fn consume(&mut self) -> R<()> {
        if self.ts.la1() != EOF {
            if let Err(l) = self.ts.consume() {
                return Err(self.lex_error(l));
            }
        }
        Ok(())
    }

    /// `Parser.match(ttype)` → the matched token's index.
    fn expect(&mut self, ttype: i32) -> R<usize> {
        if self.ts.la1() == ttype {
            let i = self.ts.index();
            self.consume()?;
            return Ok(i);
        }
        Err(self.recover_inline())
    }

    /// The generated `_la` set test + `recoverInline` / `consume()`.
    fn expect_set(&mut self, set: TokSet) -> R<usize> {
        if !set.contains(self.ts.la1()) {
            return Err(self.recover_inline());
        }
        let i = self.ts.index();
        self.consume()?;
        Ok(i)
    }

    #[cold]
    #[inline(never)]
    fn too_deep(&self) -> Box<SyntaxError> {
        let tok = self.ts.lt1();
        let mut e = self.error_at(tok, format!("input is nested too deeply (more than {MAX_RULE_DEPTH} levels)"));
        e.at_eof = false;
        e
    }

    /// Before one more left-associative step on a subtree `left_depth` deep: the new node would
    /// nest deeper than [`MAX_RULE_DEPTH`] (reported at the operator, like a rule entry).
    fn chain_step(&self, left_depth: usize) -> R<()> {
        if left_depth + self.ctx.len() > MAX_RULE_DEPTH {
            return Err(self.too_deep());
        }
        Ok(())
    }

    /// `enterRule(localctx, state, ruleIndex)` for a rule invoked from the current state.
    fn enter(&mut self, rule: usize) -> R<usize> {
        if self.ctx.len() >= MAX_RULE_DEPTH {
            return Err(self.too_deep());
        }
        self.ctx.push(self.state);
        self.set_state(2 * rule);
        Ok(self.ts.index())
    }

    /// `exitRule()`.
    fn exit(&mut self) {
        if let Some(s) = self.ctx.pop() {
            self.state = s;
        }
    }

    /// `enterRecursionRule(localctx, state, ruleIndex, precedence)`.
    fn enter_recursion(&mut self, rule: usize, precedence: i32) -> R<usize> {
        let start = self.enter(rule)?;
        self.prec.push(precedence);
        Ok(start)
    }

    /// `unrollRecursionContexts(_parentctx)` (the state is left as is).
    fn unroll(&mut self) {
        self.prec.pop();
        self.ctx.pop();
    }

    /// `getInterpreter().adaptivePredict(_input, decision, _ctx)`.
    fn predict(&mut self, decision: usize) -> R<u32> {
        let precedence = self.prec.last().copied().unwrap_or(-1);
        let at = self.ts.index();
        match self.sim.adaptive_predict(&mut self.ts, decision, &self.ctx, precedence) {
            Ok(alt) => {
                if let Some(t) = &mut self.trace {
                    t.push((decision, at, alt));
                }
                Ok(alt)
            }
            Err(fail) => Err(self.predict_failed(fail)),
        }
    }

    #[cold]
    #[inline(never)]
    fn predict_failed(&self, fail: PredictFail) -> Box<SyntaxError> {
        match fail {
            PredictFail::NoViableAlt { start, offending } => self.no_viable_alt(start, offending),
            PredictFail::Lex(l) => self.lex_error(l),
        }
    }

    /// `if (!(precpred(_ctx, k))) throw new FailedPredicateException(this, "precpred(_ctx, k)")`.
    fn precpred(&self, k: i32, rule: &'static str) -> R<()> {
        if k >= self.prec.last().copied().unwrap_or(-1) {
            return Ok(());
        }
        Err(self.failed_predicate(k, rule))
    }

    #[cold]
    #[inline(never)]
    fn failed_predicate(&self, k: i32, rule: &str) -> Box<SyntaxError> {
        let tok = self.ts.lt1();
        self.error_at(tok, format!("rule {rule} failed predicate: {{precpred(_ctx, {k})}}?"))
    }

    // ---- AST helpers ------------------------------------------------------------------------

    /// Index of the last consumed token (`LT(-1)`).
    fn last(&self) -> usize {
        self.ts.index().saturating_sub(1)
    }

    fn span(&self, first: usize, last: usize) -> Span {
        let a = self.ts.get(first);
        let b = self.ts.get(last.max(first));
        Span { file: self.file.clone(), line: a.line, col: a.col, start: a.start, end: b.end }
    }

    fn tok_text(&self, i: usize) -> String {
        self.text(self.ts.get(i)).to_string()
    }

    fn ident(&self, i: usize) -> Ident {
        Ident { name: self.tok_text(i), span: self.span(i, i) }
    }

    fn int_lit(&self, i: usize) -> IntLit {
        IntLit { digits: self.tok_text(i), span: self.span(i, i) }
    }

    /// An expression node spanning `start ..= LT(-1)`.
    fn node(&self, start: usize, kind: ExprKind) -> Box<Expr> {
        Box::new(Expr { span: self.span(start, self.last()), kind })
    }

    /// A statement node spanning `start ..= LT(-1)`.
    fn stmt(&self, start: usize, kind: StmtKind) -> Box<Stmt> {
        Box::new(Stmt { span: self.span(start, self.last()), kind })
    }

    // ---- rules ------------------------------------------------------------------------------

    /// `root : importStmt* statement* EOF`
    pub(crate) fn root(&mut self) -> Result<(Vec<Import>, Vec<Stmt>), SyntaxError> {
        self.root_rule().map_err(|e| *e)
    }

    fn root_rule(&mut self) -> R<(Vec<Import>, Vec<Stmt>)> {
        // enterRule: `_ctx.start = _input.LT(1)` fetches the first token
        if let Err(l) = self.ts.setup() {
            return Err(self.lex_error(l));
        }
        self.set_state(0);
        let mut imports = Vec::new();
        let mut stmts = Vec::new();
        self.set_state(57);
        self.sync()?;
        while self.la() == K_IMPORT {
            self.set_state(54);
            imports.push(self.import_stmt()?);
            self.set_state(59);
            self.sync()?;
        }
        self.set_state(63);
        self.sync()?;
        while STATEMENT_FIRST.contains(self.la()) {
            self.set_state(60);
            stmts.push(*self.statement()?);
            self.set_state(65);
            self.sync()?;
        }
        self.set_state(66);
        self.expect(EOF)?;
        Ok((imports, stmts))
    }

    /// `importStmt : K_IMPORT modulePath ('.' version=INTEGER)? K_AS alias=ID`
    fn import_stmt(&mut self) -> R<Import> {
        let start = self.enter(1)?;
        self.set_state(68);
        self.expect(K_IMPORT)?;
        self.set_state(69);
        let path = self.module_path()?;
        self.set_state(72);
        self.sync()?;
        let mut version = None;
        if self.la() == DOT {
            self.set_state(70);
            self.expect(DOT)?;
            self.set_state(71);
            let v = self.expect(INTEGER)?;
            version = Some(self.int_lit(v));
        }
        self.set_state(74);
        self.expect(K_AS)?;
        self.set_state(75);
        let a = self.expect(ID)?;
        let alias = self.ident(a);
        let span = self.span(start, self.last());
        self.exit();
        Ok(Import { span, path, version, alias })
    }

    /// `modulePath : ID ('.' ID)*`
    fn module_path(&mut self) -> R<Vec<Ident>> {
        self.enter(2)?;
        self.set_state(77);
        let first = self.expect(ID)?;
        let mut path = vec![self.ident(first)];
        self.set_state(82);
        self.sync()?;
        let mut alt = self.predict(3)?;
        while alt != 2 && alt != 0 {
            if alt == 1 {
                self.set_state(78);
                self.expect(DOT)?;
                self.set_state(79);
                let i = self.expect(ID)?;
                path.push(self.ident(i));
            }
            self.set_state(84);
            self.sync()?;
            alt = self.predict(3)?;
        }
        self.exit();
        Ok(path)
    }

    /// `statement : assignment otherwiseClause? | ifStatement | iterationStmt | functionDef |
    /// parallelStmt | spawnStmt | errorHandler | flowControl | expression otherwiseClause?` — each
    /// alternative builds the whole statement.
    fn statement(&mut self) -> R<Box<Stmt>> {
        let start = self.enter(3)?;
        self.set_state(100);
        self.sync()?;
        let s = match self.predict(6)? {
            1 => {
                self.set_state(85);
                self.assignment_stmt(start)?
            }
            2 => {
                self.set_state(89);
                self.if_statement(start)?
            }
            3 => {
                self.set_state(90);
                self.iteration_stmt(start)?
            }
            4 => {
                self.set_state(91);
                self.function_def_stmt(start)?
            }
            5 => {
                self.set_state(92);
                self.parallel_stmt(start)?
            }
            6 => {
                self.set_state(93);
                self.spawn_stmt(start)?
            }
            7 => {
                self.set_state(94);
                self.error_handler_stmt(start)?
            }
            8 => {
                self.set_state(95);
                self.flow_control(start)?
            }
            _ => {
                self.set_state(96);
                self.expression_stmt(start)?
            }
        };
        self.exit();
        Ok(s)
    }

    /// `AssignStmt : assignment otherwiseClause?`
    fn assignment_stmt(&mut self, start: usize) -> R<Box<Stmt>> {
        let (target, value) = self.assignment()?;
        let otherwise = self.otherwise_opt(87, 86)?;
        Ok(self.stmt(start, StmtKind::Assign { target: *target, value: *value, otherwise: otherwise.map(|o| *o) }))
    }

    /// `ExprStmt : expression otherwiseClause?`
    fn expression_stmt(&mut self, start: usize) -> R<Box<Stmt>> {
        let e = self.expression(0)?;
        let otherwise = self.otherwise_opt(98, 97)?;
        Ok(self.stmt(start, StmtKind::Expr { expr: *e, otherwise: otherwise.map(|o| *o) }))
    }

    fn error_handler_stmt(&mut self, start: usize) -> R<Box<Stmt>> {
        let h = self.error_handler()?;
        Ok(self.stmt(start, StmtKind::OnError(h)))
    }

    /// `errorHandler : K_ON ID K_DO block K_END`
    fn error_handler(&mut self) -> R<ErrorHandler> {
        let start = self.enter(4)?;
        self.set_state(102);
        self.expect(K_ON)?;
        self.set_state(103);
        let n = self.expect(ID)?;
        let name = self.ident(n);
        self.set_state(104);
        self.expect(K_DO)?;
        self.set_state(105);
        let body = self.block()?;
        self.set_state(106);
        self.expect(K_END)?;
        let span = self.span(start, self.last());
        self.exit();
        Ok(ErrorHandler { span, name, body })
    }

    /// `otherwiseClause?` after an expression: the LL(1) test at state `opt`, the clause invoked
    /// from state `call`.
    fn otherwise_opt(&mut self, opt: usize, call: usize) -> R<Option<Box<Otherwise>>> {
        self.set_state(opt);
        self.sync()?;
        if self.la() != K_OTHERWISE {
            return Ok(None);
        }
        self.set_state(call);
        self.otherwise_clause().map(Some)
    }

    /// `otherwiseClause : K_OTHERWISE fallback`
    fn otherwise_clause(&mut self) -> R<Box<Otherwise>> {
        let start = self.enter(5)?;
        self.set_state(108);
        self.expect(K_OTHERWISE)?;
        self.set_state(109);
        let fallback = self.fallback()?;
        let span = self.span(start, self.last());
        self.exit();
        Ok(Box::new(Otherwise { span, fallback: *fallback }))
    }

    /// `fallback : K_CONTINUE | K_BREAK | K_RETURN (expression otherwiseClause?)? |
    /// name=ID? K_DO block K_END | expression otherwiseClause?` (`ID do` is predicted as a block
    /// that names the failure, not as a value)
    fn fallback(&mut self) -> R<Box<Fallback>> {
        let start = self.enter(6)?;
        self.set_state(131);
        self.sync()?;
        let f = match self.predict(11)? {
            1 => {
                self.set_state(111);
                let i = self.expect(K_CONTINUE)?;
                Box::new(Fallback::Continue { span: self.span(i, i) })
            }
            2 => {
                self.set_state(112);
                let i = self.expect(K_BREAK)?;
                Box::new(Fallback::Break { span: self.span(i, i) })
            }
            3 => self.fallback_return(start)?,
            4 => self.fallback_block(start)?,
            _ => self.fallback_value()?,
        };
        self.exit();
        Ok(f)
    }

    /// `FallbackReturn : K_RETURN (expression otherwiseClause?)?`
    fn fallback_return(&mut self, start: usize) -> R<Box<Fallback>> {
        self.set_state(113);
        self.expect(K_RETURN)?;
        self.set_state(118);
        self.sync()?;
        let (mut value, mut otherwise) = (None, None);
        if self.predict(8)? == 1 {
            self.set_state(114);
            value = Some(self.expression(0)?);
            otherwise = self.otherwise_opt(116, 115)?;
        }
        Ok(Box::new(Fallback::Return { span: self.span(start, self.last()), value, otherwise }))
    }

    /// `FallbackBlock : name=ID? K_DO block K_END`
    fn fallback_block(&mut self, start: usize) -> R<Box<Fallback>> {
        self.set_state(121);
        self.sync()?;
        let mut name = None;
        if self.la() == ID {
            self.set_state(120);
            let i = self.expect(ID)?;
            name = Some(self.ident(i));
        }
        self.set_state(123);
        self.expect(K_DO)?;
        self.set_state(124);
        let body = self.block()?;
        self.set_state(125);
        let end = self.expect(K_END)?;
        Ok(Box::new(Fallback::Block { span: self.span(start, end), name, body, end: self.span(end, end) }))
    }

    /// `FallbackValue : expression otherwiseClause?`
    fn fallback_value(&mut self) -> R<Box<Fallback>> {
        self.set_state(127);
        let expr = self.expression(0)?;
        let otherwise = self.otherwise_opt(129, 128)?;
        Ok(Box::new(Fallback::Value { expr, otherwise }))
    }

    /// `assignment : lvalue '=' expression`
    fn assignment(&mut self) -> R<(Box<LValue>, Box<Expr>)> {
        self.enter(7)?;
        self.set_state(133);
        let target = self.lvalue(0)?;
        self.set_state(134);
        self.expect(ASSIGN)?;
        self.set_state(135);
        let value = self.expression(0)?;
        self.exit();
        Ok((target, value))
    }

    /// `lvalue : ID | GLOBAL_PREFIX ID | lvalue '.' access` (left-recursive)
    fn lvalue(&mut self, precedence: i32) -> R<Box<LValue>> {
        let start = self.enter_recursion(8, precedence)?;
        let r = self.lvalue_body(start);
        self.unroll();
        r
    }

    fn lvalue_body(&mut self, start: usize) -> R<Box<LValue>> {
        self.set_state(141);
        self.sync()?;
        let mut lv = match self.la() {
            ID => {
                self.set_state(138);
                let i = self.expect(ID)?;
                Box::new(LValue::Var(self.ident(i)))
            }
            GLOBAL_PREFIX => {
                self.set_state(139);
                self.expect(GLOBAL_PREFIX)?;
                self.set_state(140);
                let i = self.expect(ID)?;
                Box::new(LValue::Global { name: self.ident(i), span: self.span(start, i) })
            }
            _ => return Err(self.no_viable_here()),
        };
        let mut depth = 1;
        self.set_state(148);
        self.sync()?;
        let mut alt = self.predict(13)?;
        while alt != 2 && alt != 0 {
            if alt == 1 {
                self.chain_step(depth)?;
                lv = self.lvalue_prop(start, lv)?;
                depth = 1 + depth.max(self.depth);
            }
            self.set_state(150);
            self.sync()?;
            alt = self.predict(13)?;
        }
        Ok(lv)
    }

    /// `PropLValue : lvalue '.' access`
    fn lvalue_prop(&mut self, start: usize, base: Box<LValue>) -> R<Box<LValue>> {
        self.set_state(143);
        self.precpred(1, "lvalue")?;
        self.set_state(144);
        self.expect(DOT)?;
        self.set_state(145);
        let access = self.access()?;
        Ok(Box::new(LValue::Prop { base, access: *access, span: self.span(start, self.last()) }))
    }

    /// `block : statement*`
    fn block(&mut self) -> R<Block> {
        self.enter(9)?;
        let mut stmts = Vec::new();
        self.set_state(154);
        self.sync()?;
        while STATEMENT_FIRST.contains(self.la()) {
            self.set_state(151);
            stmts.push(*self.statement()?);
            self.set_state(156);
            self.sync()?;
        }
        self.exit();
        Ok(stmts)
    }

    /// `ifStatement : K_IF expression K_THEN block (K_ELSEIF expression K_THEN block)*
    /// (K_ELSE block)? K_END`
    fn if_statement(&mut self, start: usize) -> R<Box<Stmt>> {
        self.enter(10)?;
        self.set_state(157);
        self.expect(K_IF)?;
        self.set_state(158);
        let cond = self.expression(0)?;
        self.set_state(159);
        self.expect(K_THEN)?;
        self.set_state(160);
        let body = self.block()?;
        let mut arms = vec![(*cond, body)];
        self.set_state(168);
        self.sync()?;
        while self.la() == K_ELSEIF {
            self.set_state(161);
            self.expect(K_ELSEIF)?;
            self.set_state(162);
            let c = self.expression(0)?;
            self.set_state(163);
            self.expect(K_THEN)?;
            self.set_state(164);
            let b = self.block()?;
            arms.push((*c, b));
            self.set_state(170);
            self.sync()?;
        }
        self.set_state(173);
        self.sync()?;
        let mut else_body = None;
        if self.la() == K_ELSE {
            self.set_state(171);
            self.expect(K_ELSE)?;
            self.set_state(172);
            else_body = Some(self.block()?);
        }
        self.set_state(175);
        self.expect(K_END)?;
        self.exit();
        Ok(self.stmt(start, StmtKind::If { arms, else_body }))
    }

    fn function_def_stmt(&mut self, start: usize) -> R<Box<Stmt>> {
        let f = self.function_def()?;
        Ok(self.stmt(start, StmtKind::FunctionDef(Arc::new(f))))
    }

    /// `functionDef : K_FUNCTION funcName=ID '(' parameterList? ')' K_DO block K_END`
    fn function_def(&mut self) -> R<FunctionDef> {
        let start = self.enter(11)?;
        self.set_state(177);
        self.expect(K_FUNCTION)?;
        self.set_state(178);
        let n = self.expect(ID)?;
        let name = self.ident(n);
        self.set_state(179);
        self.expect(LPAREN)?;
        self.set_state(181);
        self.sync()?;
        let mut params = Vec::new();
        if self.la() == ID {
            self.set_state(180);
            params = self.parameter_list()?;
        }
        self.set_state(183);
        self.expect(RPAREN)?;
        self.set_state(184);
        self.expect(K_DO)?;
        self.set_state(185);
        let body = self.block()?;
        self.set_state(186);
        self.expect(K_END)?;
        let span = self.span(start, self.last());
        self.exit();
        Ok(FunctionDef { span, name, params, body })
    }

    /// `parameterList : ID (',' ID)*`
    fn parameter_list(&mut self) -> R<Vec<Ident>> {
        self.enter(12)?;
        self.set_state(188);
        let first = self.expect(ID)?;
        let mut params = vec![self.ident(first)];
        self.set_state(193);
        self.sync()?;
        while self.la() == COMMA {
            self.set_state(189);
            self.expect(COMMA)?;
            self.set_state(190);
            let i = self.expect(ID)?;
            params.push(self.ident(i));
            self.set_state(195);
            self.sync()?;
        }
        self.exit();
        Ok(params)
    }

    /// `parallelStmt : K_MULTI resultVar=ID? (K_LIMIT limitExpr=expression)? K_DO block
    /// monitorClause? K_END`
    fn parallel_stmt(&mut self, start: usize) -> R<Box<Stmt>> {
        self.enter(13)?;
        self.set_state(196);
        self.expect(K_MULTI)?;
        self.set_state(198);
        self.sync()?;
        let mut result_var = None;
        if self.la() == ID {
            self.set_state(197);
            let i = self.expect(ID)?;
            result_var = Some(self.ident(i));
        }
        self.set_state(202);
        self.sync()?;
        let mut limit = None;
        if self.la() == K_LIMIT {
            self.set_state(200);
            self.expect(K_LIMIT)?;
            self.set_state(201);
            limit = Some(*self.expression(0)?);
        }
        self.set_state(204);
        self.expect(K_DO)?;
        self.set_state(205);
        let body = self.block()?;
        self.set_state(207);
        self.sync()?;
        let mut monitor = None;
        if self.la() == K_MONITOR {
            self.set_state(206);
            monitor = Some(Arc::new(self.monitor_clause()?));
        }
        self.set_state(209);
        self.expect(K_END)?;
        self.exit();
        Ok(self.stmt(start, StmtKind::Multi { result_var, limit, body, monitor }))
    }

    /// `monitorClause : K_MONITOR INTEGER block`
    fn monitor_clause(&mut self) -> R<Monitor> {
        let start = self.enter(14)?;
        self.set_state(211);
        self.expect(K_MONITOR)?;
        self.set_state(212);
        let i = self.expect(INTEGER)?;
        let interval = self.int_lit(i);
        self.set_state(213);
        let body = self.block()?;
        let span = self.span(start, self.last());
        self.exit();
        Ok(Monitor { span, interval, body })
    }

    /// `spawnStmt : K_SPAWN access? ':' functionCall`
    fn spawn_stmt(&mut self, start: usize) -> R<Box<Stmt>> {
        self.enter(15)?;
        self.set_state(215);
        self.expect(K_SPAWN)?;
        self.set_state(217);
        self.sync()?;
        let mut key = None;
        if matches!(self.la(), DOLLAR | ID | INTEGER | STRING) {
            self.set_state(216);
            key = Some(*self.access()?);
        }
        self.set_state(219);
        self.expect(COLON)?;
        self.set_state(220);
        let call = self.function_call()?;
        self.exit();
        Ok(self.stmt(start, StmtKind::Thread { key, call: *call }))
    }

    /// `iterationStmt : K_LOOP expression K_INFINITE? K_DO block K_END
    ///   | K_LOOP value=ID K_IN expression K_INFINITE? K_DO block K_END
    ///   | K_LOOP key=ID ',' value=ID K_IN expression K_INFINITE? K_DO block K_END`
    fn iteration_stmt(&mut self, start: usize) -> R<Box<Stmt>> {
        self.enter(16)?;
        self.set_state(255);
        self.sync()?;
        let s = match self.predict(26)? {
            1 => self.condition_loop(start)?,
            2 => self.value_loop(start)?,
            _ => self.key_value_loop(start)?,
        };
        self.exit();
        Ok(s)
    }

    fn condition_loop(&mut self, start: usize) -> R<Box<Stmt>> {
        self.set_state(222);
        self.expect(K_LOOP)?;
        self.set_state(223);
        let cond = self.expression(0)?;
        let (infinite, body) = self.loop_tail(225, 224, 227, 228, 229)?;
        Ok(self.stmt(start, StmtKind::LoopCond { cond: *cond, infinite, body }))
    }

    fn value_loop(&mut self, start: usize) -> R<Box<Stmt>> {
        self.set_state(231);
        self.expect(K_LOOP)?;
        self.set_state(232);
        let v = self.expect(ID)?;
        let var = self.ident(v);
        self.set_state(233);
        self.expect(K_IN)?;
        self.set_state(234);
        let iter = self.expression(0)?;
        let (infinite, body) = self.loop_tail(236, 235, 238, 239, 240)?;
        Ok(self.stmt(start, StmtKind::LoopValue { var, iter: *iter, infinite, body }))
    }

    fn key_value_loop(&mut self, start: usize) -> R<Box<Stmt>> {
        self.set_state(242);
        self.expect(K_LOOP)?;
        self.set_state(243);
        let k = self.expect(ID)?;
        let key = self.ident(k);
        self.set_state(244);
        self.expect(COMMA)?;
        self.set_state(245);
        let v = self.expect(ID)?;
        let var = self.ident(v);
        self.set_state(246);
        self.expect(K_IN)?;
        self.set_state(247);
        let iter = self.expression(0)?;
        let (infinite, body) = self.loop_tail(249, 248, 251, 252, 253)?;
        Ok(self.stmt(start, StmtKind::LoopKeyValue { key, var, iter: *iter, infinite, body }))
    }

    /// `K_INFINITE? K_DO block K_END` of one loop alternative (its state numbers).
    fn loop_tail(&mut self, opt: usize, inf: usize, kdo: usize, blk: usize, kend: usize) -> R<(bool, Block)> {
        self.set_state(opt);
        self.sync()?;
        let mut infinite = false;
        if self.la() == K_INFINITE {
            self.set_state(inf);
            self.expect(K_INFINITE)?;
            infinite = true;
        }
        self.set_state(kdo);
        self.expect(K_DO)?;
        self.set_state(blk);
        let body = self.block()?;
        self.set_state(kend);
        self.expect(K_END)?;
        Ok((infinite, body))
    }

    /// `flowControl : K_BREAK | K_CONTINUE | K_RETURN (expression otherwiseClause?)? | K_DEBUG`
    fn flow_control(&mut self, start: usize) -> R<Box<Stmt>> {
        self.enter(17)?;
        self.set_state(267);
        self.sync()?;
        let s = match self.la() {
            K_BREAK => {
                self.set_state(257);
                self.expect(K_BREAK)?;
                self.stmt(start, StmtKind::Break)
            }
            K_CONTINUE => {
                self.set_state(258);
                self.expect(K_CONTINUE)?;
                self.stmt(start, StmtKind::Continue)
            }
            K_RETURN => self.return_stmt(start)?,
            K_DEBUG => {
                self.set_state(266);
                self.expect(K_DEBUG)?;
                self.stmt(start, StmtKind::Debug)
            }
            _ => return Err(self.no_viable_here()),
        };
        self.exit();
        Ok(s)
    }

    /// `ReturnStmt : K_RETURN (expression otherwiseClause?)?`
    fn return_stmt(&mut self, start: usize) -> R<Box<Stmt>> {
        self.set_state(259);
        self.expect(K_RETURN)?;
        self.set_state(264);
        self.sync()?;
        let (mut value, mut otherwise) = (None, None);
        if self.predict(28)? == 1 {
            self.set_state(260);
            value = Some(self.expression(0)?);
            otherwise = self.otherwise_opt(262, 261)?;
        }
        Ok(self.stmt(start, StmtKind::Return { value: value.map(|v| *v), otherwise: otherwise.map(|o| *o) }))
    }

    /// `expression` (left-recursive; see the module doc).
    fn expression(&mut self, precedence: i32) -> R<Box<Expr>> {
        let start = self.enter_recursion(18, precedence)?;
        let r = self.expression_body(start);
        self.unroll();
        r
    }

    fn expression_body(&mut self, start: usize) -> R<Box<Expr>> {
        self.set_state(275);
        self.sync()?;
        let mut left = match self.la() {
            LPAREN | LBRACE | LBRACK | K_TRUE | K_FALSE | K_NULL | GLOBAL_PREFIX | ID | INTEGER | STRING => {
                self.set_state(270);
                self.atom()?
            }
            MINUS => self.unary(start, false)?,
            K_NOT => self.unary(start, true)?,
            _ => return Err(self.no_viable_here()),
        };
        // each step below sets `self.depth` to the depth of the node it built
        self.set_state(298);
        self.sync()?;
        let mut alt = self.predict(32)?;
        while alt != 2 && alt != 0 {
            if alt == 1 {
                self.chain_step(self.depth)?;
                self.set_state(296);
                self.sync()?;
                left = match self.predict(31)? {
                    1 => self.binary_step(start, left, 277, 5, 278, MUL_OPS, 279, 6)?,
                    2 => self.binary_step(start, left, 280, 4, 281, ADD_OPS, 282, 5)?,
                    3 => self.binary_step(start, left, 283, 3, 284, CMP_OPS, 285, 4)?,
                    4 => self.logic_step(start, left, false)?,
                    5 => self.logic_step(start, left, true)?,
                    _ => self.member_step(start, left)?,
                };
            }
            self.set_state(300);
            self.sync()?;
            alt = self.predict(32)?;
        }
        Ok(left)
    }

    /// `'-' expression(7)` / `K_NOT expression(6)`
    fn unary(&mut self, start: usize, not: bool) -> R<Box<Expr>> {
        if not {
            self.set_state(273);
            self.expect(K_NOT)?;
            self.set_state(274);
            let e = self.expression(6)?;
            self.depth += 1;
            Ok(self.node(start, ExprKind::Not(e)))
        } else {
            self.set_state(271);
            self.expect(MINUS)?;
            self.set_state(272);
            let e = self.expression(7)?;
            self.depth += 1;
            Ok(self.node(start, ExprKind::Neg(e)))
        }
    }

    /// `MultiplicativeExpr` / `AdditiveExpr` / `ComparisonExpr`: precedence predicate, the
    /// operator (a token set, or the `comparisonOp` rule), the right operand.
    #[allow(clippy::too_many_arguments)]
    fn binary_step(
        &mut self,
        start: usize,
        left: Box<Expr>,
        pred_state: usize,
        pred: i32,
        op_state: usize,
        ops: TokSet,
        rhs_state: usize,
        rhs_prec: i32,
    ) -> R<Box<Expr>> {
        let left_depth = self.depth;
        self.set_state(pred_state);
        self.precpred(pred, "expression")?;
        self.set_state(op_state);
        let op = if pred == 3 { self.comparison_op()? } else { self.binary_op(ops)? };
        self.set_state(rhs_state);
        let right = self.expression(rhs_prec)?;
        self.depth = 1 + left_depth.max(self.depth);
        Ok(self.node(start, ExprKind::Binary { op, left, right }))
    }

    /// The `('*' | '/' | '%')` / `('+' | '-')` operator token.
    fn binary_op(&mut self, ops: TokSet) -> R<BinOp> {
        let i = self.expect_set(ops)?;
        Ok(match self.ts.get(i).ty {
            STAR => BinOp::Mul,
            SLASH => BinOp::Div,
            PERCENT => BinOp::Mod,
            PLUS => BinOp::Add,
            _ => BinOp::Sub,
        })
    }

    /// `AndExpr` / `OrExpr`
    fn logic_step(&mut self, start: usize, left: Box<Expr>, or: bool) -> R<Box<Expr>> {
        let left_depth = self.depth;
        if or {
            self.set_state(290);
            self.precpred(1, "expression")?;
            self.set_state(291);
            self.expect(K_OR)?;
            self.set_state(292);
            let right = self.expression(2)?;
            self.depth = 1 + left_depth.max(self.depth);
            Ok(self.node(start, ExprKind::Or(left, right)))
        } else {
            self.set_state(287);
            self.precpred(2, "expression")?;
            self.set_state(288);
            self.expect(K_AND)?;
            self.set_state(289);
            let right = self.expression(3)?;
            self.depth = 1 + left_depth.max(self.depth);
            Ok(self.node(start, ExprKind::And(left, right)))
        }
    }

    /// `MemberAccessExpr : expression '.' access`
    fn member_step(&mut self, start: usize, base: Box<Expr>) -> R<Box<Expr>> {
        let base_depth = self.depth;
        self.set_state(293);
        self.precpred(8, "expression")?;
        self.set_state(294);
        self.expect(DOT)?;
        self.set_state(295);
        let access = self.access()?;
        self.depth = 1 + base_depth.max(self.depth);
        Ok(self.node(start, ExprKind::Member { base, access: *access }))
    }

    /// `access : ID | INTEGER | STRING | '$' GLOBAL_PREFIX? ID | '$' '(' expression ')'`
    fn access(&mut self) -> R<Box<Access>> {
        let start = self.enter(19)?;
        self.set_state(314);
        self.sync()?;
        self.depth = 0; // only `$(expression)` holds a subtree
        let a = match self.predict(34)? {
            1 => {
                self.set_state(301);
                let i = self.expect(ID)?;
                Box::new(Access::Static(self.ident(i)))
            }
            2 => {
                self.set_state(302);
                let i = self.expect(INTEGER)?;
                Box::new(Access::Index(self.int_lit(i)))
            }
            3 => {
                self.set_state(303);
                let i = self.expect(STRING)?;
                Box::new(Access::Key { value: unescape(self.text(self.ts.get(i))), span: self.span(i, i) })
            }
            4 => self.var_eval_access(start)?,
            _ => self.eval_access(start)?,
        };
        self.exit();
        Ok(a)
    }

    /// `VarEvalAccess : '$' GLOBAL_PREFIX? ID`
    fn var_eval_access(&mut self, start: usize) -> R<Box<Access>> {
        self.set_state(304);
        self.expect(DOLLAR)?;
        self.set_state(306);
        self.sync()?;
        let mut global = false;
        if self.la() == GLOBAL_PREFIX {
            self.set_state(305);
            self.expect(GLOBAL_PREFIX)?;
            global = true;
        }
        self.set_state(308);
        let i = self.expect(ID)?;
        Ok(Box::new(Access::Var { global, name: self.ident(i), span: self.span(start, i) }))
    }

    /// `EvalAccess : '$' '(' expression ')'`
    fn eval_access(&mut self, start: usize) -> R<Box<Access>> {
        self.set_state(309);
        self.expect(DOLLAR)?;
        self.set_state(310);
        self.expect(LPAREN)?;
        self.set_state(311);
        let expr = self.expression(0)?;
        self.set_state(312);
        let close = self.expect(RPAREN)?;
        Ok(Box::new(Access::Eval { expr, span: self.span(start, close) }))
    }

    /// `atom` (11 alternatives; `ID (` is predicted as a call even across lines).
    fn atom(&mut self) -> R<Box<Expr>> {
        let start = self.enter(20)?;
        self.set_state(333);
        self.sync()?;
        // children (arguments, elements, entries, the parenthesized expression) leave the depth
        // of the deepest one in `self.depth`; leaves leave 0
        self.depth = 0;
        let e = match self.predict(35)? {
            1 => {
                self.set_state(316);
                let c = self.function_call()?;
                self.node(start, ExprKind::Call(*c))
            }
            2 => {
                self.set_state(317);
                self.expect(GLOBAL_PREFIX)?;
                self.set_state(318);
                let i = self.expect(ID)?;
                self.node(start, ExprKind::Global(self.tok_text(i)))
            }
            3 => {
                self.set_state(319);
                let i = self.expect(ID)?;
                self.node(start, ExprKind::Var(self.tok_text(i)))
            }
            4 => self.decimal_atom(start)?,
            5 => {
                self.set_state(323);
                let i = self.expect(INTEGER)?;
                self.node(start, ExprKind::Int(self.tok_text(i)))
            }
            6 => {
                self.set_state(324);
                let i = self.expect(STRING)?;
                self.node(start, ExprKind::Str(unescape(self.text(self.ts.get(i)))))
            }
            7 => {
                self.set_state(325);
                let i = self.expect_set(BOOLS)?;
                self.node(start, ExprKind::Bool(self.ts.get(i).ty == K_TRUE))
            }
            8 => {
                self.set_state(326);
                self.expect(K_NULL)?;
                self.node(start, ExprKind::Null)
            }
            9 => {
                self.set_state(327);
                let entries = self.object_literal()?;
                self.node(start, ExprKind::Object(entries))
            }
            10 => {
                self.set_state(328);
                self.array_literal(start)?
            }
            _ => self.paren_atom(start)?,
        };
        self.depth += 1;
        self.exit();
        Ok(e)
    }

    /// `DecimalAtom : INTEGER '.' INTEGER` — `Double.parseDouble(a + "." + b)`.
    fn decimal_atom(&mut self, start: usize) -> R<Box<Expr>> {
        self.set_state(320);
        let a = self.expect(INTEGER)?;
        self.set_state(321);
        self.expect(DOT)?;
        self.set_state(322);
        let b = self.expect(INTEGER)?;
        let text = format!("{}.{}", self.text(self.ts.get(a)), self.text(self.ts.get(b)));
        Ok(self.node(start, ExprKind::Decimal(text.parse::<f64>().unwrap_or(f64::NAN))))
    }

    /// `ParenAtom : '(' expression ')'`
    fn paren_atom(&mut self, start: usize) -> R<Box<Expr>> {
        self.set_state(329);
        self.expect(LPAREN)?;
        self.set_state(330);
        let e = self.expression(0)?;
        self.set_state(331);
        self.expect(RPAREN)?;
        Ok(self.node(start, ExprKind::Paren(e)))
    }

    /// `functionCall : (moduleAlias=ID GLOBAL_PREFIX)? funcName=ID '(' (expression (',' expression)*)? ')'`
    fn function_call(&mut self) -> R<Box<Call>> {
        let start = self.enter(21)?;
        self.set_state(337);
        self.sync()?;
        let mut alias = None;
        if self.predict(36)? == 1 {
            self.set_state(335);
            let a = self.expect(ID)?;
            alias = Some(self.ident(a));
            self.set_state(336);
            self.expect(GLOBAL_PREFIX)?;
        }
        self.set_state(339);
        let n = self.expect(ID)?;
        let name = self.ident(n);
        self.set_state(340);
        self.expect(LPAREN)?;
        self.set_state(349);
        self.sync()?;
        let mut args = Vec::new();
        let mut depth = 0;
        if EXPRESSION_FIRST.contains(self.la()) {
            self.set_state(341);
            args.push(*self.expression(0)?);
            depth = self.depth;
            self.set_state(346);
            self.sync()?;
            while self.la() == COMMA {
                self.set_state(342);
                self.expect(COMMA)?;
                self.set_state(343);
                args.push(*self.expression(0)?);
                depth = depth.max(self.depth);
                self.set_state(348);
                self.sync()?;
            }
        }
        self.depth = depth;
        self.set_state(351);
        self.expect(RPAREN)?;
        let span = self.span(start, self.last());
        self.exit();
        Ok(Box::new(Call { span, alias, name, args }))
    }

    /// `objectLiteral : '{' (objectEntry (',' objectEntry)*)? '}'`
    fn object_literal(&mut self) -> R<Vec<ObjEntry>> {
        self.enter(22)?;
        self.set_state(353);
        self.expect(LBRACE)?;
        self.set_state(362);
        self.sync()?;
        let mut entries = Vec::new();
        let mut depth = 0;
        if matches!(self.la(), INTEGER | STRING) {
            self.set_state(354);
            entries.push(*self.object_entry()?);
            depth = self.depth;
            self.set_state(359);
            self.sync()?;
            while self.la() == COMMA {
                self.set_state(355);
                self.expect(COMMA)?;
                self.set_state(356);
                entries.push(*self.object_entry()?);
                depth = depth.max(self.depth);
                self.set_state(361);
                self.sync()?;
            }
        }
        self.depth = depth;
        self.set_state(364);
        self.expect(RBRACE)?;
        self.exit();
        Ok(entries)
    }

    /// `objectEntry : objectKey ':' expression`
    fn object_entry(&mut self) -> R<Box<ObjEntry>> {
        self.enter(23)?;
        self.set_state(366);
        let key = self.object_key()?;
        self.set_state(367);
        self.expect(COLON)?;
        self.set_state(368);
        let value = self.expression(0)?;
        self.exit();
        Ok(Box::new(ObjEntry { key, value: *value }))
    }

    /// `objectKey : STRING | INTEGER`
    fn object_key(&mut self) -> R<ObjKey> {
        self.enter(24)?;
        self.set_state(370);
        let i = self.expect_set(KEYS)?;
        let key = if self.ts.get(i).ty == STRING {
            ObjKey::Str { value: unescape(self.text(self.ts.get(i))), span: self.span(i, i) }
        } else {
            ObjKey::Int(self.int_lit(i))
        };
        self.exit();
        Ok(key)
    }

    /// `arrayLiteral : '[' expression '..' expression (',' expression)? ']' | '[' (expression (',' expression)*)? ']'`
    /// (the atom node, spanning from the atom's `start`).
    fn array_literal(&mut self, start: usize) -> R<Box<Expr>> {
        self.enter(25)?;
        self.set_state(394);
        self.sync()?;
        let kind = if self.predict(44)? == 1 { self.range_array()? } else { self.list_array()? };
        self.exit();
        Ok(self.node(start, kind))
    }

    /// `RangeArray : '[' rangeStart=expression '..' rangeEnd=expression (',' rangeStep=expression)? ']'`
    fn range_array(&mut self) -> R<ExprKind> {
        self.set_state(372);
        self.expect(LBRACK)?;
        self.set_state(373);
        let start = self.expression(0)?;
        let mut depth = self.depth;
        self.set_state(374);
        self.expect(DOTDOT)?;
        self.set_state(375);
        let end = self.expression(0)?;
        depth = depth.max(self.depth);
        self.set_state(378);
        self.sync()?;
        let mut step = None;
        if self.la() == COMMA {
            self.set_state(376);
            self.expect(COMMA)?;
            self.set_state(377);
            step = Some(self.expression(0)?);
            depth = depth.max(self.depth);
        }
        self.depth = depth;
        self.set_state(380);
        self.expect(RBRACK)?;
        Ok(ExprKind::Range { start, end, step })
    }

    /// `ListArray : '[' (expression (',' expression)*)? ']'`
    fn list_array(&mut self) -> R<ExprKind> {
        self.set_state(382);
        self.expect(LBRACK)?;
        self.set_state(391);
        self.sync()?;
        let mut items = Vec::new();
        let mut depth = 0;
        if EXPRESSION_FIRST.contains(self.la()) {
            self.set_state(383);
            items.push(*self.expression(0)?);
            depth = self.depth;
            self.set_state(388);
            self.sync()?;
            while self.la() == COMMA {
                self.set_state(384);
                self.expect(COMMA)?;
                self.set_state(385);
                items.push(*self.expression(0)?);
                depth = depth.max(self.depth);
                self.set_state(390);
                self.sync()?;
            }
        }
        self.depth = depth;
        self.set_state(393);
        self.expect(RBRACK)?;
        Ok(ExprKind::List(items))
    }

    /// `comparisonOp : '>' | '<' | '==' | '>=' | '<=' | '!='`
    fn comparison_op(&mut self) -> R<BinOp> {
        self.enter(26)?;
        self.set_state(396);
        let i = self.expect_set(CMP_OPS)?;
        let op = match self.ts.get(i).ty {
            GT => BinOp::Gt,
            LT => BinOp::Lt,
            EQ => BinOp::Eq,
            GE => BinOp::Ge,
            LE => BinOp::Le,
            _ => BinOp::Ne,
        };
        self.exit();
        Ok(op)
    }
}

#[cfg(test)]
mod tests {
    use super::unescape;

    /// Java `Interpreter.unescape`.
    #[test]
    fn unescape_matches_java() {
        assert_eq!(unescape(r#""a\"b\\c\nd\te\rf""#), "a\"b\\c\nd\te\rf");
        assert_eq!(unescape(r#""\q\x\😀""#), "\\q\\x\\😀"); // unknown escapes are kept as written
        assert_eq!(unescape("\"\""), "");
        assert_eq!(unescape("\"line\\\nbreak\""), "line\\\nbreak");
    }
}
