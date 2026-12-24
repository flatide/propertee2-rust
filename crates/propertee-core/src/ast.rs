//! The ProperTee syntax tree — the hand-written parser's output, replacing the ANTLR parse tree
//! (`grammar/ProperTee.g4`, frozen and shared by all implementations). Each node maps to one
//! grammar rule/alternative; comments name the ANTLR context it stands for.
//!
//! **Positions.** Every node's [`Span`] starts at the node's FIRST token, exactly like ANTLR's
//! `ctx.getStart()`, which is what every Java error message uses (`err(msg, ctx)`):
//! a binary expression starts at its left operand's first token, a member access at its base's,
//! a `-x` at the `-`, a call at its module alias (or name), a `::x` at the `::`, an lvalue chain
//! `a.b.c` at `a`. `line` is 1-based and `col` 0-based, counted in characters (`char`s) since the
//! last line break — ANTLR's `charPositionInLine` (tabs count as one). `start..end` is the byte
//! range of the node's tokens in [`SourceFile::text`] (the debugger's statement text).
//!
//! Function bodies and monitor bodies are `Arc`-shared because worker/monitor fibers execute them
//! after the parse tree's owner has moved on (`'static` futures).

use std::sync::Arc;

/// One parsed source text: an entry script, a REPL snippet, an imported module, or text
/// evaluated from a debugger break.
#[derive(Debug)]
pub struct SourceFile {
    /// Stable source id (`<memory>` when the host gave none; Java normalizes blank/`<unknown>`).
    pub id: String,
    /// The whole source text; every [`Span`] of the tree indexes into it.
    pub text: String,
}

/// Where a node is: its first token's position plus the byte range of its tokens.
#[derive(Clone, Debug)]
pub struct Span {
    /// The source the node belongs to.
    pub file: Arc<SourceFile>,
    /// 1-based line of the node's first token.
    pub line: u32,
    /// 0-based column (characters) of the node's first token.
    pub col: u32,
    /// Byte offset of the first token's first byte.
    pub start: u32,
    /// Byte offset just past the last token's last byte.
    pub end: u32,
}

impl Span {
    /// The id of the node's source ([`SourceFile::id`]).
    pub fn source_id(&self) -> &str {
        &self.file.id
    }

    /// The node's source text (`start..end`).
    pub fn text(&self) -> &str {
        self.file.text.get(self.start as usize..self.end as usize).unwrap_or("")
    }
}

/// An `ID` token.
#[derive(Clone, Debug)]
pub struct Ident {
    /// The identifier as written.
    pub name: String,
    /// The token's position.
    pub span: Span,
}

/// An `INTEGER` token, kept as written (unsigned digits). Range checks (`Integer literal out of
/// range: …`) happen where Java does them — at evaluation, with the token's position.
#[derive(Clone, Debug)]
pub struct IntLit {
    /// The digits as written (no sign; leading zeros kept).
    pub digits: String,
    /// The token's position.
    pub span: Span,
}

/// `root : importStmt* statement* EOF`
#[derive(Debug)]
pub struct Program {
    /// The parsed source.
    pub file: Arc<SourceFile>,
    /// The `import` statements, in source order (they precede every statement).
    pub imports: Vec<Import>,
    /// The top-level statements, in source order.
    pub stmts: Vec<Stmt>,
}

/// `importStmt : 'import' modulePath ('.' version=INTEGER)? 'as' alias=ID`
#[derive(Clone, Debug)]
pub struct Import {
    /// Starts at the `import` keyword.
    pub span: Span,
    /// `modulePath : ID ('.' ID)*`
    pub path: Vec<Ident>,
    /// The requested version (`import util.2 as u`); `None` asks the resolver for the latest.
    pub version: Option<IntLit>,
    /// The name the module's functions are called through (`alias::f()`).
    pub alias: Ident,
}

impl Import {
    /// `modulePath().getText()` — the path segments joined by `.` (hidden tokens never included).
    pub fn module_id(&self) -> String {
        let parts: Vec<&str> = self.path.iter().map(|p| p.name.as_str()).collect();
        parts.join(".")
    }
}

/// `block : statement*`
pub type Block = Vec<Stmt>;

/// `statement` — its span starts at the statement's first token.
#[derive(Debug)]
pub struct Stmt {
    /// The statement's position (its first token) and source text.
    pub span: Span,
    /// Which statement it is.
    pub kind: StmtKind,
}

/// The `statement` alternatives, named by their ANTLR contexts.
#[derive(Debug)]
pub enum StmtKind {
    /// `AssignStmt` — `assignment otherwiseClause?`, the assignment being `lvalue '=' expression`
    Assign {
        /// The place written.
        target: LValue,
        /// The value stored.
        value: Expr,
        /// The `otherwise` clause ending the statement, if any (spec v0.37.0).
        otherwise: Option<Otherwise>,
    },
    /// `IfStmt` — `'if' c 'then' b ('elseif' c 'then' b)* ('else' b)? 'end'`.
    /// `arms[0]` is the `if` arm, the rest are `elseif` arms in source order.
    If {
        /// `(condition, body)` per arm.
        arms: Vec<(Expr, Block)>,
        /// The `else` body, if any.
        else_body: Option<Block>,
    },
    /// `ConditionLoop` — `'loop' expression 'infinite'? 'do' block 'end'`
    LoopCond {
        /// Checked before every iteration.
        cond: Expr,
        /// `infinite` given: no iteration limit.
        infinite: bool,
        /// The loop body.
        body: Block,
    },
    /// `ValueLoop` — `'loop' value=ID 'in' expression 'infinite'? 'do' block 'end'`
    LoopValue {
        /// The variable bound to each element (array) or value (object).
        var: Ident,
        /// The collection iterated.
        iter: Expr,
        /// `infinite` given: no iteration limit.
        infinite: bool,
        /// The loop body.
        body: Block,
    },
    /// `KeyValueLoop` — `'loop' key=ID ',' value=ID 'in' expression 'infinite'? 'do' block 'end'`
    LoopKeyValue {
        /// The variable bound to each key: the 1-based index of an array, an object's key.
        key: Ident,
        /// The variable bound to each value.
        var: Ident,
        /// The collection iterated.
        iter: Expr,
        /// `infinite` given: no iteration limit.
        infinite: bool,
        /// The loop body.
        body: Block,
    },
    /// `FuncDefStmt` — `'function' funcName=ID '(' parameterList? ')' 'do' block 'end'`
    FunctionDef(Arc<FunctionDef>),
    /// `ParallelExecStmt` — `'multi' resultVar=ID? ('limit' limitExpr=expression)? 'do' block monitorClause? 'end'`
    Multi {
        /// The variable that receives the result collection (`None`: fire-and-forget).
        result_var: Option<Ident>,
        /// `limit K`: at most this many workers run at once.
        limit: Option<Expr>,
        /// The setup phase; its `thread` statements collect the workers.
        body: Block,
        /// The `monitor` clause, if any.
        monitor: Option<Arc<Monitor>>,
    },
    /// `SpawnKeyStmt` — `'thread' access? ':' functionCall`
    Thread {
        /// The result key (`None` for `thread : f()`, auto-keyed `#1`, `#2`, …).
        key: Option<Access>,
        /// The call the worker runs.
        call: Call,
    },
    /// `ErrorHandlerStmt` — `'onerror' ID? 'do' block 'end'` (the statement's span starts at
    /// `onerror`)
    OnError(Handler),
    /// `StopHandlerStmt` — `'onstop' ID? 'do' block 'end'` (the statement's span starts at `onstop`)
    OnStop(Handler),
    /// `BreakStmt`
    Break,
    /// `ContinueStmt`
    Continue,
    /// `ReturnStmt` — `'return' (expression otherwiseClause?)?`
    Return {
        /// The value returned (`None`: the empty object).
        value: Option<Expr>,
        /// The `otherwise` clause after the value, if any (spec v0.37.0).
        otherwise: Option<Otherwise>,
    },
    /// `DebugStmt`
    Debug,
    /// `ExprStmt` — `expression otherwiseClause?`
    Expr {
        /// The expression evaluated.
        expr: Expr,
        /// The `otherwise` clause ending the statement, if any (spec v0.37.0).
        otherwise: Option<Otherwise>,
    },
}

/// `errorHandler : 'onerror' ID? 'do' block 'end'` (spec v0.37.0) and `stopHandler : 'onstop' ID?
/// 'do' block 'end'` (spec v0.39.0) — one word each since spec v0.40.0. Where each may stand is
/// checked at load, not by the grammar.
#[derive(Debug)]
pub struct Handler {
    /// Starts at the keyword.
    pub span: Span,
    /// The name that receives what happened — the error, or the stop (spec v0.40.0).
    pub name: Option<Ident>,
    /// The handler body.
    pub body: Block,
}

/// `otherwiseClause : 'otherwise' fallback` (spec v0.37.0).
#[derive(Debug)]
pub struct Otherwise {
    /// Starts at the `otherwise` keyword.
    pub span: Span,
    /// What to use or do when the Result on the left failed.
    pub fallback: Fallback,
}

/// `fallback`
#[derive(Debug)]
pub enum Fallback {
    /// `FallbackContinue`; `span` is the `continue` token.
    Continue {
        /// The `continue` token.
        span: Span,
    },
    /// `FallbackBreak`; `span` is the `break` token.
    Break {
        /// The `break` token.
        span: Span,
    },
    /// `FallbackReturn` — `'return' (expression otherwiseClause?)?`; `span` starts at `return`.
    Return {
        /// Starts at the `return` keyword.
        span: Span,
        /// The value returned (`None`: the empty object).
        value: Option<Box<Expr>>,
        /// The `otherwise` clause after the value, if any.
        otherwise: Option<Box<Otherwise>>,
    },
    /// `FallbackBlock` — `name=ID? 'do' block 'end'`; `span` starts at the name (or `do`),
    /// `end` is the `end` token.
    Block {
        /// Starts at the name when there is one, else at `do`.
        span: Span,
        /// The variable that names the failure inside the block, if any.
        name: Option<Ident>,
        /// The block run on failure.
        body: Block,
        /// The `end` token.
        end: Span,
    },
    /// `FallbackValue` — `expression otherwiseClause?`
    Value {
        /// The value used instead.
        expr: Box<Expr>,
        /// The `otherwise` clause after the value, if any (fallbacks chain).
        otherwise: Option<Box<Otherwise>>,
    },
}

/// `functionDef` (span starts at `function`).
#[derive(Debug)]
pub struct FunctionDef {
    /// Starts at the `function` keyword.
    pub span: Span,
    /// The function's name.
    pub name: Ident,
    /// The parameter names, in order.
    pub params: Vec<Ident>,
    /// The function body.
    pub body: Block,
}

/// `monitorClause : 'monitor' INTEGER block` (span starts at `monitor`).
#[derive(Debug)]
pub struct Monitor {
    /// Starts at the `monitor` keyword.
    pub span: Span,
    /// The tick interval in milliseconds, as written (range-checked when the `multi` runs).
    pub interval: IntLit,
    /// The body run at every tick.
    pub body: Block,
}

/// `lvalue`
#[derive(Debug)]
pub enum LValue {
    /// `VarLValue` — `ID`
    Var(Ident),
    /// `GlobalVarLValue` — `'::' ID`; `span` starts at `::`.
    Global {
        /// The global's name.
        name: Ident,
        /// Starts at `::`.
        span: Span,
    },
    /// `PropLValue` — `lvalue '.' access`; `span` starts at the chain's root (its first token).
    Prop {
        /// The container written into (itself an lvalue).
        base: Box<LValue>,
        /// The member written.
        access: Access,
        /// Starts at the chain's root.
        span: Span,
    },
}

impl LValue {
    /// The position Java reports for this lvalue (`ctx.getStart()`).
    pub fn span(&self) -> &Span {
        match self {
            LValue::Var(id) => &id.span,
            LValue::Global { span, .. } | LValue::Prop { span, .. } => span,
        }
    }
}

/// `access`
#[derive(Debug)]
pub enum Access {
    /// `StaticAccess` — `.name`
    Static(Ident),
    /// `ArrayAccess` — `.1` (the INTEGER token)
    Index(IntLit),
    /// `StringKeyAccess` — `."key"`; `value` is already unescaped.
    Key {
        /// The key, unescaped.
        value: String,
        /// The string token's position.
        span: Span,
    },
    /// `VarEvalAccess` — `.$name` / `.$::name`; `span` starts at `$`.
    Var {
        /// `.$::name`: the variable is looked up among the globals.
        global: bool,
        /// The variable whose value is the key.
        name: Ident,
        /// Starts at `$`.
        span: Span,
    },
    /// `EvalAccess` — `.$(expression)`; `span` starts at `$`.
    Eval {
        /// The expression whose value is the key.
        expr: Box<Expr>,
        /// Starts at `$`.
        span: Span,
    },
}

impl Access {
    /// The position Java reports for this access: its first token after the `.`.
    pub fn span(&self) -> &Span {
        match self {
            Access::Static(id) => &id.span,
            Access::Index(lit) => &lit.span,
            Access::Key { span, .. } | Access::Var { span, .. } | Access::Eval { span, .. } => span,
        }
    }
}

/// `expression` / `atom` — the span starts at the node's first token.
#[derive(Debug)]
pub struct Expr {
    /// The expression's position (its first token) and source text.
    pub span: Span,
    /// Which expression it is.
    pub kind: ExprKind,
}

/// The `expression` and `atom` alternatives, named by their ANTLR contexts.
#[derive(Debug)]
pub enum ExprKind {
    /// `IntegerAtom` — digits as written (range-checked at evaluation).
    Int(String),
    /// `DecimalAtom` — `INTEGER '.' INTEGER`, i.e. `Double.parseDouble(a + "." + b)`.
    Decimal(f64),
    /// `StringAtom` — already unescaped (Java `Interpreter.unescape`).
    Str(String),
    /// `BooleanAtom`
    Bool(bool),
    /// `NullAtom`
    Null,
    /// `VarReference` — `ID`
    Var(String),
    /// `GlobalVarReference` — `'::' ID` (span at `::`)
    Global(String),
    /// `FuncAtom`
    Call(Call),
    /// `ObjectAtom`
    Object(Vec<ObjEntry>),
    /// `ArrayAtom` / `ListArray`
    List(Vec<Expr>),
    /// `ArrayAtom` / `RangeArray` — `'[' start '..' end (',' step)? ']'` (span at `[`)
    Range {
        /// The first element.
        start: Box<Expr>,
        /// The bound (inclusive).
        end: Box<Expr>,
        /// The step size (positive; 1 when absent); the bounds give the direction.
        step: Option<Box<Expr>>,
    },
    /// `ParenAtom` — kept so positions of enclosing nodes start at `(`.
    Paren(Box<Expr>),
    /// `MemberAccessExpr` — `expression '.' access`
    Member {
        /// The value whose member is read.
        base: Box<Expr>,
        /// The member read.
        access: Access,
    },
    /// `UnaryMinusExpr`
    Neg(Box<Expr>),
    /// `NotExpr`
    Not(Box<Expr>),
    /// `MultiplicativeExpr` / `AdditiveExpr` / `ComparisonExpr`
    Binary {
        /// The operator.
        op: BinOp,
        /// The left operand (evaluated first).
        left: Box<Expr>,
        /// The right operand.
        right: Box<Expr>,
    },
    /// `AndExpr`
    And(Box<Expr>, Box<Expr>),
    /// `OrExpr`
    Or(Box<Expr>, Box<Expr>),
}

/// A binary operator of [`ExprKind::Binary`] (`and`/`or` have their own nodes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    /// `*`
    Mul,
    /// `/` (always a decimal)
    Div,
    /// `%`
    Mod,
    /// `+` (string concatenation when either operand is a string)
    Add,
    /// `-`
    Sub,
    /// `>`
    Gt,
    /// `<`
    Lt,
    /// `==` (structural equality)
    Eq,
    /// `>=`
    Ge,
    /// `<=`
    Le,
    /// `!=`
    Ne,
}

impl BinOp {
    /// The operator's source text (`*`, `/`, `%`, `+`, `-`, `>`, `<`, `==`, `>=`, `<=`, `!=`).
    pub fn text(self) -> &'static str {
        match self {
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Mod => "%",
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Gt => ">",
            BinOp::Lt => "<",
            BinOp::Eq => "==",
            BinOp::Ge => ">=",
            BinOp::Le => "<=",
            BinOp::Ne => "!=",
        }
    }
}

/// `functionCall : (moduleAlias=ID '::')? funcName=ID '(' (expression (',' expression)*)? ')'`
#[derive(Debug)]
pub struct Call {
    /// Starts at the alias when present, else at the function name.
    pub span: Span,
    /// The module alias of `alias::f()` (`None` for a local or builtin function).
    pub alias: Option<Ident>,
    /// The function name.
    pub name: Ident,
    /// The arguments, in order.
    pub args: Vec<Expr>,
}

/// `objectEntry : objectKey ':' expression`
#[derive(Debug)]
pub struct ObjEntry {
    /// The entry's key.
    pub key: ObjKey,
    /// The entry's value.
    pub value: Expr,
}

/// `objectKey : STRING | INTEGER`
#[derive(Debug)]
pub enum ObjKey {
    /// Already unescaped.
    Str {
        /// The key, unescaped.
        value: String,
        /// The string token's position.
        span: Span,
    },
    /// Converted with the 32-bit literal rule at evaluation (`{007: x}` has key `"7"`).
    Int(IntLit),
}

impl ObjKey {
    /// The key token's position.
    pub fn span(&self) -> &Span {
        match self {
            ObjKey::Str { span, .. } => span,
            ObjKey::Int(lit) => &lit.span,
        }
    }
}
