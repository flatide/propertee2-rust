//! Literal values the parse-tree dump cannot show: string literals are unescaped in the AST
//! (Java `Interpreter.unescape`, used for `StringAtom`, `StringKeyAccess` and object keys) and
//! decimal literals are `Double.parseDouble(a + "." + b)`. Expected values were produced by the
//! Java methods themselves (propertee2.jar), and 40,000 random literals compared equal.
//! Also checks that spans are byte ranges of the source (the debugger's statement text), and the
//! spans of the spec v0.37.0 nodes that the dump does not print (a block's name and `end`).

use propertee_core::ast::{Access, ExprKind, Fallback, ObjKey, StmtKind};
use propertee_core::parser::parse;

/// The value of `x = <literal>`.
fn value(literal: &str) -> ExprKind {
    let program = parse(&format!("x = {literal}"), "<memory>").expect("parses");
    let mut stmts = program.stmts;
    match stmts.remove(0).kind {
        StmtKind::Assign { value, .. } => value.kind,
        other => panic!("not an assignment: {other:?}"),
    }
}

fn string(literal: &str) -> String {
    match value(literal) {
        ExprKind::Str(s) => s,
        other => panic!("{literal}: not a string: {other:?}"),
    }
}

fn decimal_bits(literal: &str) -> u64 {
    match value(literal) {
        ExprKind::Decimal(d) => d.to_bits(),
        other => panic!("{literal}: not a decimal: {other:?}"),
    }
}

/// Java `Interpreter.unescape` on string tokens (raw newlines, CR, tabs and astral characters
/// included); only `\"` `\\` `\n` `\t` `\r` are escapes.
#[test]
fn string_literals_are_unescaped_like_java() {
    let cases: &[(&str, &str)] = &[
        (r#""""#, ""),
        (r#""plain""#, "plain"),
        (r#""a\"b""#, "a\"b"),
        (r#""back\\slash""#, "back\\slash"),
        (r#""\n\t\r""#, "\n\t\r"),
        (r#""\q\x\0""#, "\\q\\x\\0"),
        (r#""\\n""#, "\\n"),
        ("\"tab\there\"", "tab\there"),
        ("\"line\nbreak\"", "line\nbreak"),
        ("\"cont\\\nline\"", "cont\\\nline"),
        ("\"\\é\\😀\"", "\\é\\😀"),
        ("\"é😀\u{2028}\"", "é😀\u{2028}"),
        (r#""\u0041""#, "\\u0041"),
        (r#""\ ""#, "\\ "),
        ("\"\\\r\n\"", "\\\r\n"),
        ("\"crlf\r\n\"", "crlf\r\n"),
        (r#""\\\"""#, "\\\""),
        (r#""a\\""#, "a\\"),
    ];
    for (literal, expected) in cases {
        assert_eq!(string(literal), *expected, "value of {literal:?}");
    }
}

/// Keys of `."k"` accesses and object literals use the same unescaping.
#[test]
fn string_keys_are_unescaped_like_java() {
    let program = parse("x = a.\"k\\\"q\"\ny = {\"a\\tb\": 1, 2: 3}\n", "<memory>").expect("parses");
    let StmtKind::Assign { value, .. } = &program.stmts[0].kind else { panic!("assignment") };
    let ExprKind::Member { access: Access::Key { value: key, .. }, .. } = &value.kind else { panic!("member") };
    assert_eq!(key, "k\"q");
    let StmtKind::Assign { value, .. } = &program.stmts[1].kind else { panic!("assignment") };
    let ExprKind::Object(entries) = &value.kind else { panic!("object") };
    let ObjKey::Str { value: key, .. } = &entries[0].key else { panic!("string key") };
    assert_eq!(key, "a\tb");
    let ObjKey::Int(lit) = &entries[1].key else { panic!("integer key") };
    assert_eq!(lit.digits, "2");
}

/// `Double.parseDouble(a + "." + b)`: correctly rounded, leading zeros, overflow to the largest
/// double or infinity, underflow to the smallest subnormal or zero (bit patterns from Java).
#[test]
fn decimal_literals_parse_like_java() {
    let max_lo = format!("179769313486231570{}.0", "0".repeat(291));
    let max_hi = format!("179769313486231580{}.0", "0".repeat(291));
    let tiny = format!("0.{}5", "0".repeat(323));
    let tinier = format!("0.{}2", "0".repeat(323));
    let huge = format!("1{}.0", "0".repeat(400));
    let cases: &[(&str, u64)] = &[
        ("1.5", 0x3ff8000000000000),
        ("007.50", 0x401e000000000000),
        ("0.1", 0x3fb999999999999a),
        ("0.30000000000000004", 0x3fd3333333333334),
        ("1.7976931348623157", 0x3ffcc359e067a348),
        (&max_lo, 0x7fefffffffffffff),
        (&max_hi, 0x7fefffffffffffff),
        (&tiny, 0x1),
        (&tinier, 0x0),
        (&huge, 0x7ff0000000000000),
        ("9007199254740993.0", 0x4340000000000000),
        ("2.2250738585072014", 0x4001ccf385ebc8a0),
        ("123456789012345678901234567890.123456789012345678901234567890", 0x45f8ee90ff6c373e),
        ("0.0", 0x0),
    ];
    for (literal, bits) in cases {
        assert_eq!(decimal_bits(literal), *bits, "bits of {}…", &literal[..literal.len().min(24)]);
    }
    // the operands are separate tokens: whitespace and comments may sit around the '.'
    assert_eq!(decimal_bits("1 . 5"), 0x3ff8000000000000);
    assert_eq!(decimal_bits("1/*c*/./**/5"), 0x3ff8000000000000);
}

/// Spans are byte ranges of the source; columns count characters (code points).
#[test]
fn spans_are_byte_ranges_with_character_columns() {
    let src = "s = \"é😀\" + y\n  z = s.\"ü\"\n";
    let program = parse(src, "<memory>").expect("parses");
    assert_eq!(program.stmts[0].span.text(), "s = \"é😀\" + y");
    let StmtKind::Assign { value, .. } = &program.stmts[0].kind else { panic!("assignment") };
    assert_eq!(value.span.text(), "\"é😀\" + y");
    let ExprKind::Binary { right, .. } = &value.kind else { panic!("binary") };
    assert_eq!((right.span.line, right.span.col, right.span.text()), (1, 11, "y"));
    let second = &program.stmts[1];
    assert_eq!((second.span.line, second.span.col, second.span.text()), (2, 2, "z = s.\"ü\""));
}

/// Spec v0.40.0: an `onstop` block with and without a name; it starts at its keyword.
#[test]
fn stop_handler_spans() {
    let src = "function f() do\n  x = 1\n  onstop how do\n    return x\n  end\nend\nfunction g() do onstop do end end\n";
    let program = parse(src, "<memory>").expect("parses");
    let at = |s: &propertee_core::ast::Span| (s.line, s.col, s.text().to_string());
    let StmtKind::FunctionDef(f) = &program.stmts[0].kind else { panic!("function") };
    let StmtKind::OnStop(h) = &f.body[1].kind else { panic!("onstop") };
    assert_eq!(at(&h.span), (3, 2, "onstop how do\n    return x\n  end".to_string()));
    assert_eq!(at(&f.body[1].span), at(&h.span));
    let name = h.name.as_ref().expect("the block's name");
    assert_eq!((name.name.as_str(), at(&name.span)), ("how", (3, 9, "how".to_string())));
    assert_eq!(h.body.len(), 1);
    let StmtKind::FunctionDef(g) = &program.stmts[1].kind else { panic!("function") };
    let StmtKind::OnStop(h) = &g.body[0].kind else { panic!("onstop") };
    assert!(h.name.is_none() && h.body.is_empty());
}

/// Spec v0.37.0: the handler and the `otherwise` clause with the tokens errors are reported at —
/// the clause starts at `otherwise`, a fallback `continue`/`break` is its token, a fallback
/// `return` and a block start at their first token, and a block keeps its name and its `end`.
/// Spec v0.40.0: the handler is `onerror`, one word, and keeps the name that follows it.
#[test]
fn handler_and_otherwise_spans() {
    let src = "onerror failure do\n  PRINT(1)\nend\n\
               loop r in rs do\n  v = r otherwise err do\n    continue\n  end\n\
               \x20 w = r otherwise break\n  r otherwise continue\nend\n\
               function f(r) do\n  return r otherwise return 0 otherwise do return end\nend\n";
    let program = parse(src, "<memory>").expect("parses");
    let at = |s: &propertee_core::ast::Span| (s.line, s.col, s.text().to_string());

    let StmtKind::OnError(h) = &program.stmts[0].kind else { panic!("handler") };
    assert_eq!(at(&h.span), (1, 0, "onerror failure do\n  PRINT(1)\nend".to_string()));
    assert_eq!(at(&program.stmts[0].span), at(&h.span)); // the statement starts at `onerror`
    let name = h.name.as_ref().expect("the handler's name");
    assert_eq!((name.name.as_str(), at(&name.span)), ("failure", (1, 8, "failure".to_string())));
    assert_eq!(h.body.len(), 1);

    let StmtKind::LoopValue { body, .. } = &program.stmts[1].kind else { panic!("loop") };
    // a block that names the failure
    let StmtKind::Assign { value, otherwise: Some(o), .. } = &body[0].kind else { panic!("assignment + clause") };
    assert_eq!(at(&value.span), (5, 6, "r".to_string()));
    assert_eq!(at(&o.span), (5, 8, "otherwise err do\n    continue\n  end".to_string()));
    assert_eq!(body[0].span.text(), "v = r otherwise err do\n    continue\n  end"); // the statement includes its clause
    let Fallback::Block { span, name: Some(name), body: block, end } = &o.fallback else { panic!("named block") };
    assert_eq!(at(span), (5, 18, "err do\n    continue\n  end".to_string()));
    assert_eq!((name.name.as_str(), at(&name.span)), ("err", (5, 18, "err".to_string())));
    assert_eq!(block.len(), 1);
    assert_eq!(at(end), (7, 2, "end".to_string()));
    // `break` and `continue`: the token
    let StmtKind::Assign { otherwise: Some(o), .. } = &body[1].kind else { panic!("assignment + clause") };
    let Fallback::Break { span } = &o.fallback else { panic!("break") };
    assert_eq!((at(&o.span), at(span)), ((8, 8, "otherwise break".to_string()), (8, 18, "break".to_string())));
    let StmtKind::Expr { expr, otherwise: Some(o) } = &body[2].kind else { panic!("expression + clause") };
    let Fallback::Continue { span } = &o.fallback else { panic!("continue") };
    assert_eq!((at(&expr.span), at(span)), ((9, 2, "r".to_string()), (9, 14, "continue".to_string())));

    let StmtKind::FunctionDef(f) = &program.stmts[2].kind else { panic!("function") };
    // a fallback `return` with a value and a clause of its own; a block without a name starts at `do`
    let StmtKind::Return { value: Some(value), otherwise: Some(o) } = &f.body[0].kind else {
        panic!("return + clause")
    };
    assert_eq!(at(&value.span), (12, 9, "r".to_string()));
    assert_eq!(at(&f.body[0].span), (12, 2, "return r otherwise return 0 otherwise do return end".to_string()));
    let Fallback::Return { span, value: Some(value), otherwise: Some(inner) } = &o.fallback else { panic!("return") };
    assert_eq!(at(span), (12, 21, "return 0 otherwise do return end".to_string()));
    assert_eq!(at(&value.span), (12, 28, "0".to_string()));
    assert_eq!(at(&inner.span), (12, 30, "otherwise do return end".to_string()));
    let Fallback::Block { span, name: None, body: block, end } = &inner.fallback else { panic!("plain block") };
    assert_eq!(at(span), (12, 40, "do return end".to_string()));
    assert!(matches!(block[0].kind, StmtKind::Return { value: None, otherwise: None }));
    assert_eq!(at(end), (12, 50, "end".to_string()));
}

/// A value fallback has no span of its own: it is its expression, and a chain nests to the right.
#[test]
fn value_fallbacks_chain_to_the_right() {
    let program = parse("x.$k = a.b otherwise f(1) otherwise \"é\" + c\n", "<memory>").expect("parses");
    let StmtKind::Assign { otherwise: Some(first), .. } = &program.stmts[0].kind else { panic!("assignment + clause") };
    let Fallback::Value { expr, otherwise: Some(second) } = &first.fallback else { panic!("value + clause") };
    assert_eq!((expr.span.col, expr.span.text()), (21, "f(1)"));
    assert_eq!((second.span.col, second.span.text()), (26, "otherwise \"é\" + c"));
    let Fallback::Value { expr, otherwise: None } = &second.fallback else { panic!("last value") };
    assert_eq!((expr.span.col, expr.span.text()), (36, "\"é\" + c"));
    assert!(matches!(expr.kind, ExprKind::Binary { .. }));
    assert_eq!(first.span.text(), "otherwise f(1) otherwise \"é\" + c");
}
