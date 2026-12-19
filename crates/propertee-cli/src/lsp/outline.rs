//! A document's shape read from its pieces alone (`propertee_core::parser::pieces`): what still
//! holds while it is being typed and does not parse. That is the functions it defines (name,
//! parameters, body), its imports, the function body a point is in, what each identifier names,
//! and the scopes its variables live in. The grammar keeps this simple: `if` and `do` open a block
//! and `end` closes it; `then`, `elseif`, `else` and `monitor` open none.
//!
//! Highlighting, completion, signature help, hover and go to definition all read the document this
//! way, parsed or not, so what they show does not change as an edit makes the document stop
//! parsing and parse again.

use propertee_core::parser::{pieces, Piece, PieceKind};
use std::collections::{BTreeSet, HashMap};

/// The built-in properties every run has (spec v0.20.0): read-only globals.
pub const BUILT_IN_PROPERTIES: [&str; 2] = ["_PROPS", "_ARGS"];

/// A significant piece: neither whitespace nor a comment.
#[derive(Clone, Copy, Debug)]
pub struct Tok<'a> {
    pub kind: PieceKind,
    pub start: usize,
    pub end: usize,
    pub text: &'a str,
}

impl Tok<'_> {
    fn is(&self, kind: PieceKind, text: &str) -> bool {
        self.kind == kind && self.text == text
    }
}

/// A function the document defines.
#[derive(Clone, Debug, Default)]
pub struct FunctionOutline {
    /// Empty while the name is not written yet.
    pub name: String,
    pub name_span: Option<(usize, usize)>,
    pub params: Vec<String>,
    pub param_spans: Vec<(usize, usize)>,
    /// The `function` keyword's first byte.
    pub start: usize,
    /// Just past its `do`; `None` while the header is not complete.
    pub body_start: Option<usize>,
    /// Where its `end` starts, the text's end while it has none; for a header with no `do`, the
    /// header's end.
    pub body_end: usize,
    /// Just past its `end`; `None` while it has none.
    pub end: Option<usize>,
    /// Defined directly under the root: what an import registers.
    pub top_level: bool,
}

/// An import of the document.
#[derive(Clone, Debug)]
pub struct ImportOutline {
    pub module_id: String,
    pub version: Option<i32>,
    /// `None` while `as alias` is not written yet.
    pub alias: Option<String>,
    pub alias_span: Option<(usize, usize)>,
    pub start: usize,
    pub end: usize,
}

/// What a scope is (spec "Variable Scope", "Multi Blocks"): where a plain name is looked up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKind {
    /// Top-level code: the globals.
    Root,
    /// A function's body: its parameters and locals. A name it does not bind is read, when it runs,
    /// from the scopes of the code that called it — not known from the text.
    Function,
    /// A `multi` block's setup: its own locals, then those of the scopes around it up to the
    /// function it is in; never the globals.
    Setup,
    /// A `multi` block's monitor body: a fresh scope of its own, holding the result variable.
    Monitor,
}

/// A scope of the document.
#[derive(Clone, Copy, Debug)]
pub struct Scope {
    pub kind: ScopeKind,
    /// The scope around it (none for the root).
    pub parent: Option<usize>,
    /// A setup's and a monitor's: the token index of the `multi` block's result variable.
    pub result: Option<usize>,
}

/// What a variable's binding makes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingKind {
    Global,
    Local,
    Parameter,
}

/// What an identifier names, read from the tokens around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A function: its definition's name, or a call.
    Function { builtin: bool, declaration: bool },
    /// A parameter of the function it is in, or of the header it is in.
    Parameter { declaration: bool },
    /// A variable: a global (top-level code, `::name`) or a function's local.
    Variable { global: bool, declaration: bool, built_in: bool },
    /// A property: after `.`, or a thread's key.
    Property { declaration: bool },
    /// A module: an import's path or alias, or the alias of a call `alias::name(...)`.
    Namespace { declaration: bool },
}

/// The document's shape.
pub struct Outline<'a> {
    pub text: &'a str,
    /// Every piece, in order.
    pub pieces: Vec<Piece>,
    /// The significant pieces, in order.
    pub toks: Vec<Tok<'a>>,
    pub functions: Vec<FunctionOutline>,
    pub imports: Vec<ImportOutline>,
    /// Every scope; the root first.
    pub scopes: Vec<Scope>,
    /// The scope each token is in (by index into `toks`); a function's parameters are in its body's.
    pub scope_of: Vec<usize>,
}

impl<'a> Outline<'a> {
    pub fn new(text: &'a str) -> Outline<'a> {
        let pieces = pieces(text);
        let toks: Vec<Tok<'a>> = pieces
            .iter()
            .filter(|p| !matches!(p.kind, PieceKind::Whitespace | PieceKind::LineComment | PieceKind::BlockComment))
            .map(|p| Tok { kind: p.kind, start: p.start, end: p.end, text: &text[p.start..p.end] })
            .collect();
        let mut outline =
            Outline { text, pieces, toks, functions: Vec::new(), imports: Vec::new(), scopes: Vec::new(), scope_of: Vec::new() };
        outline.read_blocks();
        outline
    }

    fn read_blocks(&mut self) {
        use PieceKind::{Identifier, Integer, Keyword, Symbol};
        let toks = &self.toks;
        let mut scopes = vec![Scope { kind: ScopeKind::Root, parent: None, result: None }];
        let mut scope_of = vec![0; toks.len()];
        // each open block: the function it is the body of, and the scope it opens
        let mut stack: Vec<(Option<usize>, Option<usize>)> = Vec::new();
        // a `multi` whose `do` is still to come: its result variable's token
        let mut multi: Option<Option<usize>> = None;
        let mut i = 0;
        while i < toks.len() {
            let t = toks[i];
            let here = stack.iter().rev().find_map(|&(_, scope)| scope).unwrap_or(0);
            if t.is(Keyword, "import") {
                let mut j = i + 1;
                let mut path = Vec::new();
                let mut version = None;
                let mut end = t.end;
                while let Some(p) = toks.get(j).filter(|p| p.kind == Identifier) {
                    path.push(p.text);
                    end = p.end;
                    j += 1;
                    if !toks.get(j).is_some_and(|d| d.is(Symbol, ".")) {
                        break;
                    }
                    end = toks[j].end;
                    j += 1;
                    if let Some(n) = toks.get(j).filter(|n| n.kind == Integer) {
                        version = n.text.parse::<i32>().ok();
                        end = n.end;
                        j += 1;
                        break;
                    }
                }
                let mut alias = None;
                let mut alias_span = None;
                if toks.get(j).is_some_and(|a| a.is(Keyword, "as")) {
                    end = toks[j].end;
                    j += 1;
                    if let Some(a) = toks.get(j).filter(|a| a.kind == Identifier) {
                        alias = Some(a.text.to_string());
                        alias_span = Some((a.start, a.end));
                        end = a.end;
                        j += 1;
                    }
                }
                self.imports.push(ImportOutline { module_id: path.join("."), version, alias, alias_span, start: t.start, end });
                scope_of[i..j].fill(here);
                i = j;
                continue;
            }
            if t.is(Keyword, "function") {
                multi = None;
                let mut f = FunctionOutline { start: t.start, body_end: t.end, top_level: stack.is_empty(), ..Default::default() };
                let mut params = Vec::new();
                let mut j = i + 1;
                if let Some(n) = toks.get(j).filter(|n| n.kind == Identifier) {
                    f.name = n.text.to_string();
                    f.name_span = Some((n.start, n.end));
                    f.body_end = n.end;
                    j += 1;
                }
                if toks.get(j).is_some_and(|p| p.is(Symbol, "(")) {
                    f.body_end = toks[j].end;
                    j += 1;
                    // the parameters up to `)`; what is not one (a keyword: a syntax error) is
                    // passed over, and a `do`, `end` or `function` ends a list left open
                    while let Some(p) = toks.get(j) {
                        if p.is(Keyword, "do") || p.is(Keyword, "end") || p.is(Keyword, "function") {
                            break;
                        }
                        if p.kind == Identifier {
                            f.params.push(p.text.to_string());
                            f.param_spans.push((p.start, p.end));
                            params.push(j);
                        }
                        f.body_end = p.end;
                        j += 1;
                        if p.is(Symbol, ")") {
                            break;
                        }
                    }
                }
                // the header is in the scope around; the parameters, in the body's
                scope_of[i..j].fill(here);
                if toks.get(j).is_some_and(|d| d.is(Keyword, "do")) {
                    f.body_start = Some(toks[j].end);
                    f.body_end = self.text.len();
                    let body = scopes.len();
                    scopes.push(Scope { kind: ScopeKind::Function, parent: Some(here), result: None });
                    for k in params {
                        scope_of[k] = body;
                    }
                    scope_of[j] = here;
                    stack.push((Some(self.functions.len()), Some(body)));
                    j += 1;
                }
                self.functions.push(f);
                i = j;
                continue;
            }
            scope_of[i] = here;
            if t.kind == Keyword {
                // what a `multi`'s header holds besides its result variable: `limit` and its
                // expression; any other word ends a header left unfinished
                if !matches!(t.text, "multi" | "do" | "limit" | "not" | "and" | "or" | "true" | "false" | "null") {
                    multi = None;
                }
                match t.text {
                    "multi" => multi = Some(toks.get(i + 1).filter(|r| r.kind == Identifier).map(|_| i + 1)),
                    // a `multi`'s `do` opens its setup's scope
                    "do" => {
                        let setup = multi.take().map(|result| {
                            scopes.push(Scope { kind: ScopeKind::Setup, parent: Some(here), result });
                            scopes.len() - 1
                        });
                        stack.push((None, setup));
                    }
                    "if" => stack.push((None, None)),
                    // the setup's scope ends; the monitor body's begins
                    "monitor" => {
                        if let Some((_, Some(scope))) = stack.last_mut() {
                            let setup = scopes[*scope];
                            if setup.kind == ScopeKind::Setup {
                                scopes.push(Scope { kind: ScopeKind::Monitor, parent: setup.parent, result: setup.result });
                                *scope = scopes.len() - 1;
                            }
                        }
                    }
                    "end" => {
                        if let Some((Some(f), _)) = stack.pop() {
                            self.functions[f].body_end = t.start;
                            self.functions[f].end = Some(t.end);
                        }
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        self.scopes = scopes;
        self.scope_of = scope_of;
    }

    /// The function whose body `offset` is in (the innermost).
    pub fn function_at(&self, offset: usize) -> Option<&FunctionOutline> {
        self.functions
            .iter()
            .filter(|f| f.body_start.is_some_and(|s| s <= offset) && offset <= f.body_end)
            .max_by_key(|f| f.body_start)
    }

    /// The import whose statement `offset` is in.
    pub fn import_at(&self, offset: usize) -> Option<&ImportOutline> {
        self.imports.iter().find(|i| i.start <= offset && offset <= i.end)
    }

    /// The import aliases, in order.
    pub fn aliases(&self) -> impl Iterator<Item = &ImportOutline> {
        self.imports.iter().filter(|i| i.alias.is_some())
    }

    /// What the identifier token at index `k` names; `known` holds the built-in function names.
    pub fn role(&self, k: usize, known: &BTreeSet<String>, declared: &HashMap<usize, Role>) -> Role {
        use PieceKind::{Identifier, Keyword, Symbol};
        let t = self.toks[k];
        if let Some(role) = declared.get(&t.start) {
            return *role;
        }
        let prev = |n: usize| k.checked_sub(n).map(|i| self.toks[i]);
        let next = |n: usize| self.toks.get(k + n).copied();
        let is_alias = |name: &str| self.imports.iter().any(|i| i.alias.as_deref() == Some(name));
        if self.import_at(t.start).is_some() {
            return Role::Namespace { declaration: prev(1).is_some_and(|p| p.is(Keyword, "as")) };
        }
        // `alias::name(...)`
        if next(1).is_some_and(|n| n.is(Symbol, "::"))
            && (is_alias(t.text) || next(3).is_some_and(|n| n.is(Symbol, "(")) && next(2).is_some_and(|n| n.kind == Identifier))
        {
            return Role::Namespace { declaration: false };
        }
        if prev(1).is_some_and(|p| p.is(Symbol, "::")) {
            let after_alias = prev(2).is_some_and(|p| p.kind == Identifier && (is_alias(p.text) || next(1).is_some_and(|n| n.is(Symbol, "("))));
            if after_alias {
                return Role::Function { builtin: false, declaration: false };
            }
            let built_in = BUILT_IN_PROPERTIES.contains(&t.text);
            return Role::Variable { global: true, declaration: next(1).is_some_and(|n| n.is(Symbol, "=")), built_in };
        }
        if prev(1).is_some_and(|p| p.is(Symbol, ".")) {
            return Role::Property { declaration: false };
        }
        if next(1).is_some_and(|n| n.is(Symbol, "(")) {
            return Role::Function { builtin: known.contains(t.text), declaration: false };
        }
        if prev(1).is_some_and(|p| p.is(Keyword, "thread")) && next(1).is_some_and(|n| n.is(Symbol, ":")) {
            return Role::Property { declaration: true };
        }
        let declaration = next(1).is_some_and(|n| n.is(Symbol, "=") || n.is(Keyword, "in"))
            || prev(1).is_some_and(|p| p.is(Keyword, "loop") || p.is(Keyword, "multi"))
            || (prev(1).is_some_and(|p| p.is(Symbol, ",")) && prev(2).is_some_and(|p| p.kind == Identifier) && prev(3).is_some_and(|p| p.is(Keyword, "loop")))
            || (prev(1).is_some_and(|p| p.is(Keyword, "onerror") || p.is(Keyword, "onstop") || p.is(Keyword, "otherwise"))
                && next(1).is_some_and(|n| n.is(Keyword, "do")));
        match self.function_at(t.start) {
            Some(f) if f.params.iter().any(|p| p == t.text) => Role::Parameter { declaration: false },
            Some(_) => Role::Variable { global: false, declaration, built_in: false },
            None => {
                let built_in = BUILT_IN_PROPERTIES.contains(&t.text);
                Role::Variable { global: true, declaration: declaration && !built_in, built_in }
            }
        }
    }

    /// The roles fixed by where a name is defined: function names and parameters in headers.
    pub fn declarations(&self) -> HashMap<usize, Role> {
        let mut out = HashMap::new();
        for f in &self.functions {
            if let Some((start, _)) = f.name_span {
                out.insert(start, Role::Function { builtin: false, declaration: true });
            }
            for (start, _) in &f.param_spans {
                out.insert(*start, Role::Parameter { declaration: true });
            }
        }
        out
    }

    /// The variable names the code binds or reads: in function `f`'s body when given (its
    /// parameters not included), else in top-level code (and `::name` anywhere). The identifier
    /// starting at `skip` is left out: the one being typed.
    pub fn names(&self, function: Option<&FunctionOutline>, skip: Option<usize>) -> BTreeSet<String> {
        let known = BTreeSet::new();
        let declared = self.declarations();
        let mut out = BTreeSet::new();
        for (k, t) in self.toks.iter().enumerate() {
            if t.kind != PieceKind::Identifier || Some(t.start) == skip {
                continue;
            }
            if let Role::Variable { global, built_in: false, .. } = self.role(k, &known, &declared) {
                let inside = self.function_at(t.start);
                let wanted = match function {
                    // a local of this very function
                    Some(f) => !global && inside.is_some_and(|g| g.start == f.start),
                    None => global,
                };
                if wanted {
                    out.insert(t.text.to_string());
                }
            }
        }
        out
    }

    /// The binding the variable or parameter at token `k` reads: the token index of the first
    /// binding of its name in the scope it is read from (spec "Variable Scope"). That is the
    /// globals for `::name` and in top-level code; a function's own parameters and locals; a
    /// setup's own, then those of the scopes around it up to the function it is in; a monitor
    /// body's own, its result variable first. `None` when there is none there — in a function, a
    /// name it does not bind is read from its caller's scopes when it runs (not known from the
    /// text); at the top level, it may be a property the host gives.
    pub fn binding(&self, k: usize) -> Option<usize> {
        let name = self.toks[k].text;
        let bindings = self.bindings();
        if self.after_global_prefix(k) {
            return bindings.get(&(0, name)).copied();
        }
        let mut s = self.scope_of[k];
        loop {
            let scope = self.scopes[s];
            if scope.kind == ScopeKind::Monitor {
                if let Some(r) = scope.result.filter(|&r| self.toks[r].text == name) {
                    return Some(r);
                }
            }
            if let Some(&b) = bindings.get(&(s, name)) {
                return Some(b);
            }
            match (scope.kind, scope.parent) {
                (ScopeKind::Setup, Some(p)) if p != 0 => s = p,
                _ => return None,
            }
        }
    }

    /// What the binding at token `b` (as [`Outline::binding`] gives) makes its name.
    pub fn binding_kind(&self, b: usize) -> BindingKind {
        if self.declarations().get(&self.toks[b].start).is_some_and(|r| matches!(r, Role::Parameter { .. })) {
            BindingKind::Parameter
        } else if self.after_global_prefix(b) || self.scope_of[b] == 0 {
            BindingKind::Global
        } else {
            BindingKind::Local
        }
    }

    /// Every scope's bindings: (scope, name) → the token index of the first binding of the name
    /// there. A binding is a parameter, or a variable a statement sets — an assignment, a loop's,
    /// a `multi`'s result, the name `onerror`, `onstop` or `otherwise` gives — in its scope; with
    /// `::`, a global.
    fn bindings(&self) -> HashMap<(usize, &'a str), usize> {
        let declared = self.declarations();
        let known = BTreeSet::new();
        let mut out = HashMap::new();
        for (k, t) in self.toks.iter().enumerate() {
            if t.kind != PieceKind::Identifier {
                continue;
            }
            let scope = match self.role(k, &known, &declared) {
                Role::Parameter { declaration: true } => self.scope_of[k],
                Role::Variable { declaration: true, built_in: false, .. } if self.after_global_prefix(k) => 0,
                Role::Variable { declaration: true, built_in: false, .. } => self.scope_of[k],
                _ => continue,
            };
            out.entry((scope, t.text)).or_insert(k);
        }
        out
    }

    /// The variable at token `k` is written with `::` (`::name`, `$::name`): a global. (A name
    /// after `alias::` is a module's function, not a variable.)
    fn after_global_prefix(&self, k: usize) -> bool {
        k > 0 && self.toks[k - 1].is(PieceKind::Symbol, "::")
    }

    /// For a decimal `1.5` (`INTEGER . INTEGER`, not after a `.`), the `.` token's index → true.
    pub fn decimal_dot(&self, k: usize) -> bool {
        use PieceKind::{Integer, Symbol};
        let t = self.toks[k];
        if !t.is(Symbol, ".") || k == 0 {
            return false;
        }
        let before = self.toks[k - 1];
        let after = self.toks.get(k + 1);
        before.kind == Integer
            && after.is_some_and(|a| a.kind == Integer)
            && !(k >= 2 && self.toks[k - 2].is(Symbol, "."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roles(text: &str) -> Vec<(String, Role)> {
        let o = Outline::new(text);
        let known: BTreeSet<String> = ["PRINT", "LEN"].iter().map(|s| s.to_string()).collect();
        let declared = o.declarations();
        (0..o.toks.len())
            .filter(|&k| o.toks[k].kind == PieceKind::Identifier)
            .map(|k| (o.toks[k].text.to_string(), o.role(k, &known, &declared)))
            .collect()
    }

    #[test]
    fn functions_and_their_bodies() {
        let text = "x = 1\nfunction f(a, b) do\n  if a then\n    c = b\n  end\nend\nfunction g(";
        let o = Outline::new(text);
        assert_eq!(o.functions.len(), 2);
        let f = &o.functions[0];
        assert_eq!((f.name.as_str(), f.params.clone(), f.top_level), ("f", vec!["a".to_string(), "b".to_string()], true));
        assert_eq!(&text[f.body_start.unwrap()..f.body_end], "\n  if a then\n    c = b\n  end\n");
        let g = &o.functions[1];
        assert_eq!((g.name.as_str(), g.body_start), ("g", None));
        assert!(o.function_at(text.find("c =").unwrap()).is_some_and(|h| h.name == "f"));
        assert!(o.function_at(0).is_none());
        assert!(o.function_at(text.len()).is_none());
    }

    /// A header that does not parse still opens its body: a keyword as a parameter (`limit`), a
    /// missing `)`.
    #[test]
    fn a_broken_header_still_has_a_body() {
        let text = "function f(a, limit) do\n  x = 1\nend\nfunction g(b do\n  y = 2\nend\n";
        let o = Outline::new(text);
        assert_eq!(o.functions[0].params, ["a"]);
        assert!(o.function_at(text.find("x =").unwrap()).is_some_and(|f| f.name == "f"));
        assert_eq!(o.functions[1].params, ["b"]);
        assert!(o.function_at(text.find("y =").unwrap()).is_some_and(|f| f.name == "g"));
    }

    #[test]
    fn an_unclosed_body_runs_to_the_end() {
        let text = "function f(a) do\n  loop x in a do\n    PRINT(";
        let o = Outline::new(text);
        assert_eq!(o.functions[0].body_end, text.len());
        assert!(o.function_at(text.len()).is_some());
    }

    #[test]
    fn imports_with_versions_and_aliases() {
        let o = Outline::new("import util.file.2 as f\nimport a as");
        assert_eq!(o.imports.len(), 2);
        assert_eq!((o.imports[0].module_id.as_str(), o.imports[0].version, o.imports[0].alias.as_deref()), ("util.file", Some(2), Some("f")));
        assert_eq!((o.imports[1].module_id.as_str(), o.imports[1].alias.as_deref()), ("a", None));
    }

    #[test]
    fn identifiers_name_what_the_tokens_around_them_say() {
        use Role::*;
        let got = roles(
            "import m as mod\nfunction f(p) do\n  q = p.k\n  return mod::g(LEN(q), ::top)\nend\nloop k, v in _ARGS do\n  PRINT(v)\nend\nmulti r do\n  thread w: f(1)\nend\ny = h(1) otherwise e do\nend\n",
        );
        let want = vec![
            ("m", Namespace { declaration: false }),
            ("mod", Namespace { declaration: true }),
            ("f", Function { builtin: false, declaration: true }),
            ("p", Parameter { declaration: true }),
            ("q", Variable { global: false, declaration: true, built_in: false }),
            ("p", Parameter { declaration: false }),
            ("k", Property { declaration: false }),
            ("mod", Namespace { declaration: false }),
            ("g", Function { builtin: false, declaration: false }),
            ("LEN", Function { builtin: true, declaration: false }),
            ("q", Variable { global: false, declaration: false, built_in: false }),
            ("top", Variable { global: true, declaration: false, built_in: false }),
            ("k", Variable { global: true, declaration: true, built_in: false }),
            ("v", Variable { global: true, declaration: true, built_in: false }),
            ("_ARGS", Variable { global: true, declaration: false, built_in: true }),
            ("PRINT", Function { builtin: true, declaration: false }),
            ("v", Variable { global: true, declaration: false, built_in: false }),
            ("r", Variable { global: true, declaration: true, built_in: false }),
            ("w", Property { declaration: true }),
            ("f", Function { builtin: false, declaration: false }),
            ("y", Variable { global: true, declaration: true, built_in: false }),
            ("h", Function { builtin: false, declaration: false }),
            ("e", Variable { global: true, declaration: true, built_in: false }),
        ];
        let want: Vec<(String, Role)> = want.into_iter().map(|(n, r)| (n.to_string(), r)).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn names_by_scope() {
        let text = "a = 1\nfunction f(p) do\n  b = p\n  ::c = b\nend\nd = a\n";
        let o = Outline::new(text);
        let top: Vec<String> = o.names(None, None).into_iter().collect();
        assert_eq!(top, ["a", "c", "d"]);
        let f = o.function_at(text.find("b =").unwrap());
        let local: Vec<String> = o.names(f, None).into_iter().collect();
        assert_eq!(local, ["b"]);
        // the identifier being typed is not offered
        let typing = "abc = 1\nab";
        let o = Outline::new(typing);
        let names: Vec<String> = o.names(None, typing.rfind("ab")).into_iter().collect();
        assert_eq!(names, ["abc"]);
    }

    #[test]
    fn decimals_are_integer_dot_integer() {
        let o = Outline::new("x = 1.5 + a.1.2");
        let dots: Vec<bool> = (0..o.toks.len()).filter(|&k| o.toks[k].text == ".").map(|k| o.decimal_dot(k)).collect();
        assert_eq!(dots, [true, false, false]);
    }
}
