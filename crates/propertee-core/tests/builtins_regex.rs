//! `MATCHES` / `REGEX_FIND` / `REGEX_FIND_ALL`: Java `java.util.regex` syntax and semantics on the
//! `regex` crate (see `src/builtin/jregex.rs`). The corpus below is hand-written cases for every
//! translated construct plus samples of differential runs against the reference jar, each with
//! the jar's result (`OK <value>` / `ERR <message>`; `UNSUPPORTED` = valid Java this runtime
//! refuses with its own message). The 0.35.0 results came from `Builtins.invokeRaw` called
//! directly; the match objects (spec v0.29.0) are what the 0.47.0 jar prints for
//! `PRINT(JSON_FORMAT(REGEX_FIND(…)))` in generated scripts, and every other line was run
//! through that jar again. Every value the other tests expect was read off the jar too.

#[path = "builtins_support.rs"]
mod support;

#[cfg(feature = "regex")]
use propertee_core::value::{format, json, Text, Value};
use support::*;

/// The differential harness's encoding: `i1`, `d<bits hex>`, JSON strings, `R{…}` for Results.
#[cfg(feature = "regex")]
fn enc(v: &Value, out: &mut String) {
    match v {
        Value::Int(i) => out.push_str(&format!("i{i}")),
        Value::Dec(d) => out.push_str(&format!("d{:x}", d.to_bits())),
        Value::Str(_) => out.push_str(&format::json(v).unwrap()),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Null => out.push_str("null"),
        Value::Object(o) => {
            out.push_str(if o.is_result() { "R{" } else { "{" });
            for (i, (k, x)) in o.entries().iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&format::json(&Value::Str(k.clone().into())).unwrap());
                out.push(':');
                enc(x, out);
            }
            out.push('}');
        }
        Value::Array(_) => {
            out.push('[');
            for (i, x) in v.as_array().unwrap().unwrap().iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                enc(x, out);
            }
            out.push(']');
        }
    }
}

/// The matches of a `REGEX_FIND_ALL` result as `position:match`, separated by spaces.
#[cfg(feature = "regex")]
fn spans(all: &Value) -> String {
    let span = |m: &Value| {
        let m = m.as_object().unwrap();
        format!("{}:{}", display(&m.get("position").unwrap()), display(&m.get("match").unwrap()))
    };
    all.as_array().unwrap().unwrap().iter().map(span).collect::<Vec<_>>().join(" ")
}

#[cfg(feature = "regex")]
#[test]
fn jar_corpus() {
    let b = builtins();
    let mut n = 0;
    for line in CORPUS.lines().filter(|l| !l.trim().is_empty()) {
        let row = json::parse(line).unwrap();
        let row = row.as_array().unwrap().unwrap();
        let (f, input, pattern, want) = (row[0].as_str().unwrap(), &row[1], row[2].as_str().unwrap(), row[3].as_str().unwrap());
        let got = match b.invoke(f, vec![input.clone(), Value::from(pattern)]) {
            Ok(v) => {
                let mut s = String::from("OK ");
                enc(&v, &mut s);
                s
            }
            Err(e) => format!("ERR {}", e.message),
        };
        if want == "UNSUPPORTED" {
            let prefix = format!("ERR {f}() unsupported regex pattern: {pattern} (");
            assert!(got.starts_with(&prefix) && got.ends_with(" is not supported)"), "{line}\n got {got}");
        } else {
            // the harness writes one result per line: backslashes doubled, CR/LF escaped
            let got = got.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r");
            assert_eq!(got, want, "{line}");
        }
        n += 1;
    }
    assert!(n > 900, "{n}");
}

#[cfg(feature = "regex")]
#[test]
fn match_objects() {
    // Java BuiltinsTest.stringMatching and regexMatchObjects (fixtures 81, 141–144; spec v0.29.0)
    let b = builtins();
    let find = |input: &str, p: &str| show(&call(&b, "REGEX_FIND", vec![s(input), s(p)]));
    let all = |input: &str, p: &str| call(&b, "REGEX_FIND_ALL", vec![s(input), s(p)]);
    // a match object; unmatched optional group -> {}; no match -> {}
    assert_eq!(find("status=200 time=45ms", r"status=(\d+)"), r#"{"match":"status=200","position":1,"groups":["200"],"named":{}}"#);
    assert_eq!(find("hello world", r"xyz(\d+)"), "{}");
    assert_eq!(find("b", "(a)?b"), r#"{"match":"b","position":1,"groups":[{}],"named":{}}"#);
    // field order is match, position, groups, named; named lists names in pattern order
    assert_eq!(
        find("date: 2024-01-15", "(?<year>[0-9]{4})-(?<month>[0-9]{2})-([0-9]{2})"),
        r#"{"match":"2024-01-15","position":7,"groups":["2024","01","15"],"named":{"year":"2024","month":"01"}}"#
    );
    assert_eq!(find("xy", "(?<b>x)(?<a>y)"), r#"{"match":"xy","position":1,"groups":["x","y"],"named":{"b":"x","a":"y"}}"#);
    assert_eq!(find("b", "(?<a>a)?(b)"), r#"{"match":"b","position":1,"groups":[{},"b"],"named":{"a":{}}}"#);
    assert_eq!(find("abc", "$"), r#"{"match":"","position":4,"groups":[],"named":{}}"#); // empty match at the end
    // REGEX_FIND_ALL: left to right, no overlap, one further after an empty match
    assert_eq!(
        show(&all("id=4, id=56", "id=(?<n>[0-9]+)")),
        concat!(
            r#"[{"match":"id=4","position":1,"groups":["4"],"named":{"n":"4"}},"#,
            r#"{"match":"id=56","position":7,"groups":["56"],"named":{"n":"56"}}]"#
        )
    );
    assert_eq!(show(&all("abc", "[0-9]")), "[]");
    assert_eq!(spans(&all("aaaa", "aa")), "1:aa 3:aa");
    assert_eq!(spans(&all("baaac", "a*")), "1: 2:aaa 5: 6:");
    assert_eq!(spans(&all("a\nb", "^.")), "1:a");
    // the same messages in every regex built-in
    assert_eq!(err(&b, "REGEX_FIND_ALL", vec![s("abc"), s("([a-z]")]), "REGEX_FIND_ALL() invalid regex pattern: ([a-z]");
    assert_eq!(err(&b, "REGEX_FIND_ALL", vec![int(5), s("a")]), "REGEX_FIND_ALL() requires a string argument");
    assert_eq!(err(&b, "REGEX_FIND", vec![s("abc"), s("(")]), "REGEX_FIND() invalid regex pattern: (");
    assert_eq!(err(&b, "MATCHES", vec![s("abc"), s("(")]), "MATCHES() invalid regex pattern: (");
}

#[cfg(feature = "regex")]
#[test]
fn groups_by_number_and_by_name() {
    let b = builtins();
    let find = |input: &str, p: &str| show(&call(&b, "REGEX_FIND", vec![s(input), s(p)]));
    let all = |input: &str, p: &str| show(&call(&b, "REGEX_FIND_ALL", vec![s(input), s(p)]));
    // groups are numbered by their opening parenthesis, named ones among them
    assert_eq!(find("abc", "((a)(b))(c)"), r#"{"match":"abc","position":1,"groups":["ab","a","b","c"],"named":{}}"#);
    assert_eq!(find("abc", "(a)(?<n>b)(c)?"), r#"{"match":"abc","position":1,"groups":["a","b","c"],"named":{"n":"b"}}"#);
    assert_eq!(find("ab", "(?i:a)(b)"), r#"{"match":"ab","position":1,"groups":["b"],"named":{}}"#);
    // a group that took no part in the match is {} by number and by name; one that matched nothing is ""
    assert_eq!(find("y", "(?<a>x)|(?<b>y)"), r#"{"match":"y","position":1,"groups":[{},"y"],"named":{"a":{},"b":"y"}}"#);
    assert_eq!(find("ac", "(?<outer>a(?<inner>b)?)c"), r#"{"match":"ac","position":1,"groups":["a",{}],"named":{"outer":"a","inner":{}}}"#);
    assert_eq!(find("x", "(?<a>)x"), r#"{"match":"x","position":1,"groups":[""],"named":{"a":""}}"#);
    assert_eq!(find("a", "(?<z>q){0}a"), r#"{"match":"a","position":1,"groups":[{}],"named":{"z":{}}}"#);
    // a group keeps what it last matched in a repetition, and starts every match unset
    assert_eq!(
        all("ab", "(?:(a)|(b))*"),
        r#"[{"match":"ab","position":1,"groups":["a","b"],"named":{}},{"match":"","position":3,"groups":[{},{}],"named":{}}]"#
    );
    assert_eq!(
        all("a1 b", "(?<l>[a-z])(?<d>[0-9])?"),
        concat!(
            r#"[{"match":"a1","position":1,"groups":["a","1"],"named":{"l":"a","d":"1"}},"#,
            r#"{"match":"b","position":4,"groups":["b",{}],"named":{"l":"b","d":{}}}]"#
        )
    );
    // every {} is an object of its own, as in Java (a write into one shows nowhere else)
    let m = call(&b, "REGEX_FIND", vec![s("b"), s("(?<a>a)?(?<c>c)?b")]);
    let m = m.as_object().unwrap();
    let groups = m.get("groups").unwrap().as_array().unwrap().unwrap();
    let named = m.get("named").unwrap();
    let named = named.as_object().unwrap();
    assert!(!groups[0].same(&groups[1]) && !groups[0].same(&named.get("a").unwrap()));
    assert!(!named.get("a").unwrap().same(&named.get("c").unwrap()));
}

#[cfg(feature = "regex")]
#[test]
fn find_all_resumes_like_java() {
    let b = builtins();
    let all = |input: &str, p: &str| spans(&call(&b, "REGEX_FIND_ALL", vec![s(input), s(p)]));
    // a search starts where the previous match ended and may match right there, even nothing…
    assert_eq!(all("aXbXc", "X*"), "1: 2:X 3: 4:X 5: 6:");
    assert_eq!(all("abcabc", "b|x*"), "1: 2:b 3: 4: 5:b 6: 7:");
    // …and one position further after an empty match, which that position's text then misses
    assert_eq!(all("ab", "x*|a"), "1: 2: 3:");
    assert_eq!(all("abc", "x*?"), "1: 2: 3: 4:");
    assert_eq!(all("ab ab", r"\b"), "1: 3: 4: 6:");
    assert_eq!(all("", ""), "1:");
    assert_eq!(all("", "a*"), "1:");
    // the anchors look at the whole input, not at where a search starts
    assert_eq!(all("abc", "^"), "1:");
    assert_eq!(all("abc", "$"), "4:");
    assert_eq!(all("aaa", r"\Aa"), "1:a");
    // `$` before a final line terminator, then at the end; never between \r and \n
    assert_eq!(all("a\n", "$"), "2: 3:");
    assert_eq!(all("a\r\n", "$"), "2: 4:");
    assert_eq!(all("ab\n", "b$|\\n"), "2:b 3:\n");
    assert_eq!(all("a\nb\n", "(?m)$"), "2: 4: 5:");
    // positions count characters
    assert_eq!(all("한글 abc", r"\p{IsHangul}+|[a-z]"), "1:한글 4:a 5:b 6:c");
    assert_eq!(all("áé한글 ñ", r"\S+"), "1:áé한글 6:ñ");
    // many matches in a long input
    let long = "ab ".repeat(20_000);
    let matches = call(&b, "REGEX_FIND_ALL", vec![s(&long), s("(?<w>[a-z]+)")]);
    let matches = matches.as_array().unwrap().unwrap();
    assert_eq!(matches.len(), 20_000);
    assert_eq!(show(&matches[19_999]), r#"{"match":"ab","position":59998,"groups":["ab"],"named":{"w":"ab"}}"#);
}

#[cfg(feature = "regex")]
#[test]
fn multi_line_caret_never_matches_at_the_end() {
    // Java `Caret`: "Perl does not match ^ at end of input even after newline"
    let b = builtins();
    let all = |input: &str, p: &str| spans(&call(&b, "REGEX_FIND_ALL", vec![s(input), s(p)]));
    let matches = |input: &str, p: &str| show(&call(&b, "MATCHES", vec![s(input), s(p)]));
    assert_eq!(all("a\nb\n", "(?m)^"), "1: 3:");
    assert_eq!(all("a\nb\n", "(?m)^.*$"), "1:a 3:b");
    assert_eq!(all("a\r\nb\r\n", "(?m)^.*$"), "1:a 4:b");
    assert_eq!(all("a\nb", "(?m)^.*$"), "1:a 3:b");
    assert_eq!(all("a\n\nb\n", "(?m)^$"), "3:");
    assert_eq!(all("\n", "(?m)^"), "1:");
    assert_eq!(all("", "(?m)^"), "");
    assert_eq!(all("", "(?m)^|$"), "1:"); // the other alternative still matches there
    assert_eq!(all("aa\nb", r"(?m)\G^a"), "1:a");
    assert_eq!(show(&call(&b, "REGEX_FIND", vec![s("a\n"), s("(?m)^$")])), "{}");
    assert_eq!(matches("", "(?m)^"), "false");
    assert_eq!(matches("a\n", "(?m)^$"), "false");
    assert_eq!(matches("\n", "(?m)^$"), "true");
    assert_eq!(matches("a\n\n", "(?m)^$"), "true");
}

#[cfg(feature = "regex")]
#[test]
fn last_match_anchor() {
    // `\G`: where the previous match ended (the start, for the first search)
    let b = builtins();
    let all = |input: &str, p: &str| spans(&call(&b, "REGEX_FIND_ALL", vec![s(input), s(p)]));
    let find = |input: &str, p: &str| show(&call(&b, "REGEX_FIND", vec![s(input), s(p)]));
    assert_eq!(all("1,2,3x4,", r"\G\d,"), "1:1, 3:2,");
    assert_eq!(all("ab, cd, ef", r"\G(\w+)(?:, )?"), "1:ab,  5:cd,  9:ef");
    assert_eq!(all("abab", r"(?:\G|b)a"), "1:a 2:ba");
    assert_eq!(all("xaxa", r"x|\Ga"), "1:x 2:a 3:x 4:a");
    assert_eq!(all("a b", r"\G\b\w"), "1:a");
    // after an empty match the search starts one further, where `\G` no longer holds
    assert_eq!(all("aab", r"\Ga*"), "1:aa 3:");
    assert_eq!(all("aabaa", r"\Ga*|b"), "1:aa 3:");
    assert_eq!(all("aaa", r"\G"), "1:");
    // never after text of the same match
    assert_eq!(all("aabaa", r"a\G"), "");
    // the first search is exact for every pattern (jar: the same)
    assert_eq!(find("aaa", r"(?:\Ga)*"), r#"{"match":"a","position":1,"groups":[],"named":{}}"#);
    assert_eq!(find("aab", r"a*\Gb"), "{}");
    assert_eq!(find("b", r"a*\Gb"), r#"{"match":"b","position":1,"groups":[],"named":{}}"#);
    // a later search cannot tell whether such a `\G` is at the start of its match: jar
    // `1:a 2:a 3:a 4:` and no match
    for p in [r"(?:\Ga)*", r"a*\Gb"] {
        assert_eq!(
            err(&b, "REGEX_FIND_ALL", vec![s("aab"), s(p)]),
            format!("REGEX_FIND_ALL() unsupported regex pattern: {p} (\\G after an optional part is not supported)"),
        );
    }
}

#[cfg(feature = "regex")]
#[test]
fn the_leftmost_match_and_the_first_alternative() {
    // regex 1.12.3 gets these wrong as written: it matches backwards from the first occurrence of
    // a literal every match ends with or holds (jar and here: the leftmost match)…
    let b = builtins();
    let find = |input: &str, p: &str| spans(&arr(vec![call(&b, "REGEX_FIND", vec![s(input), s(p)])]));
    let all = |input: &str, p: &str| spans(&call(&b, "REGEX_FIND_ALL", vec![s(input), s(p)]));
    assert_eq!(find("yxaac11", "a|.aa"), "2:xaa");
    assert_eq!(find("éaac11", r"a|\Waa"), "1:éaa");
    assert_eq!(find("x12abab", r"(?:\d|\d\dab)ab"), "2:12abab");
    assert_eq!(all("x12abab 3ab", r"(?:\d|\d\dab)ab"), "2:12abab 9:3ab");
    // …and factors a prefix all alternatives share out of an alternation, so that the second
    // alternative is tried before the first has run out of ways (jar and here: the first wins)
    assert_eq!(find("aabab", "a+ab|a+bab"), "1:aab");
    assert_eq!(find("xaabab", "x(?:a+ab|a+bab)"), "1:xaab");
    assert_eq!(find("aabab", "(a*ab|a*bab)"), "1:aab");
    assert_eq!(all("112aaabaaa", r".*\d*abaa|.*a*"), "1:112aaabaa 10:a 11:");
}

#[cfg(feature = "regex")]
#[test]
fn characters_outside_the_bmp() {
    // positions count UTF-16 units, as in Java: a character outside the BMP counts two (the jar's
    // `1:a 2:😀 4:b`, `1: 2: 4: 5:` and `4:y`)
    let b = builtins();
    let all = |input: &str, p: &str| spans(&call(&b, "REGEX_FIND_ALL", vec![s(input), s(p)]));
    assert_eq!(all("a😀b", "."), "1:a 2:😀 4:b");
    assert_eq!(all("a😀b", r"\b"), "1: 2: 4: 5:");
    assert_eq!(spans(&arr(vec![call(&b, "REGEX_FIND", vec![s("x😀y"), s("y")])])), "4:y");
    // Java also looks between the two halves of one: always one position after an empty match in
    // front of it, and with some patterns wherever it looks for a match. There it finds another
    // empty match (jar `1: 2: 3: 4: 5:` and `1: 2: 3:`)…
    assert_eq!(all("a😀b", ""), "1: 2: 4: 5:");
    assert_eq!(all("😀", "x*"), "1: 3:");
    // …or half a character, printed as `?` (jar `1: 2: 3:?`, `3:?` and true)…
    assert_eq!(all("a😀", r"\b|."), "1: 2:");
    assert_eq!(show(&call(&b, "REGEX_FIND", vec![s("a😀"), s(r"\B.$")])), "{}");
    assert_eq!(show(&call(&b, "MATCHES", vec![s("a😀"), s(r"\B.$")])), "false");
    // …after which its searches go on from elsewhere (jar `1: 2:? 3: 4:b 5: 6:`)
    assert_eq!(all("😀abé", r"\Gb?b?|.?"), "1: 3:a 4:b 5: 6:");
}

#[cfg(feature = "regex")]
#[test]
fn half_a_character() {
    // the crate sees half a character (an unpaired surrogate) as U+FFFF, which like Java's
    // surrogate is no letter, digit, space or punctuation (the jar's answers)
    let b = builtins();
    let h = Value::Str(Text::from_utf16(&[0xD83D]));
    let is = |subject: &Value, p: &str| show(&call(&b, "MATCHES", vec![subject.clone(), s(p)]));
    for (p, want) in [(".", "true"), ("[^a]", "true"), (r"\W", "true"), (r"\p{C}", "true"), (r"\?", "false"), (r"\p{P}", "false")] {
        assert_eq!(is(&h, p), want, "{p}");
    }
    for (p, want) in [(r"\p{Punct}", "false"), ("[?]", "false"), ("^.$", "true"), ("^..$", "false")] {
        assert_eq!(is(&h, p), want, "{p}");
    }
    // documented deviation: Java's surrogate is in `\p{Cs}` and matches a `\uD83D` escape, U+FFFF
    // is in `\p{Cn}` and is `\uFFFF` (jar: true, true, false, false)
    for (p, here) in [(r"\p{Cs}", "false"), (r"\uD83D", "false"), (r"\p{Cn}", "true"), (r"\uFFFF", "true")] {
        assert_eq!(is(&h, p), here, "{p}");
    }
    // the texts and positions of a match are the subject's own (the jar's `{ "match": '?',
    // "position": 1 … }` and so on, its halves printed as '?')
    let subject = call(&b, "SUBSTRING", vec![s("😀a😀"), int(2), int(3)]);
    let found = call(&b, "REGEX_FIND_ALL", vec![subject.clone(), s(".")]);
    assert_eq!(spans(&found), "1:? 2:a 3:?");
    let items = found.as_array().unwrap().unwrap();
    let text = |i: usize| items[i].as_object().unwrap().get("match").unwrap();
    assert_eq!((text(0).as_text().unwrap().utf16().collect::<Vec<_>>(), text(2).as_text().unwrap().utf16().collect::<Vec<_>>()), (vec![0xDE00], vec![0xD83D]));
    let joined = call(&b, "REGEX_FIND", vec![call(&b, "JOIN", vec![arr(vec![s("x"), h.clone(), s("?y")])]), s(r".\?y")]);
    assert_eq!(show(&joined), r#"{"match":"??y","position":2,"groups":[],"named":{}}"#);
    // documented deviation: a pattern holding half a character is a literal in Java (jar: true);
    // here it is unsupported, after Java's syntax check
    let pattern = |p: Vec<Value>| call(&b, "JOIN", vec![arr(p)]);
    let p = pattern(vec![h.clone()]);
    assert_eq!(err(&b, "MATCHES", vec![s("x"), p]), "MATCHES() unsupported regex pattern: ? (an unpaired surrogate is not supported)");
    let p = pattern(vec![h.clone(), s("(")]);
    assert_eq!(err(&b, "MATCHES", vec![s("x"), p]), "MATCHES() invalid regex pattern: ?(");
}

#[cfg(feature = "regex")]
#[test]
fn error_messages() {
    let b = builtins();
    // Java Builtins.compile: any PatternSyntaxException → "<FN>() invalid regex pattern: <pattern>"
    assert_eq!(err(&b, "MATCHES", vec![s("a"), s("(")]), "MATCHES() invalid regex pattern: (");
    assert_eq!(err(&b, "REGEX_FIND", vec![s("a"), s("[a")]), "REGEX_FIND() invalid regex pattern: [a");
    assert_eq!(err(&b, "MATCHES", vec![s("a"), s("a{2,1}")]), "MATCHES() invalid regex pattern: a{2,1}");
    assert_eq!(err(&b, "REGEX_FIND_ALL", vec![s("a"), s("(?<a>x)(?<a>y)")]), "REGEX_FIND_ALL() invalid regex pattern: (?<a>x)(?<a>y)");
    assert_eq!(err(&b, "REGEX_FIND", vec![s("a"), s("(?<first_name>a)")]), "REGEX_FIND() invalid regex pattern: (?<first_name>a)");
    // valid Java the regex crate cannot express
    for (p, what) in [
        ("a(?=b)", "lookahead"),
        ("a(?!b)", "lookahead"),
        ("(?<=a)b", "lookbehind"),
        ("(?<!a)b", "lookbehind"),
        ("(?>a)b", "an atomic group"),
        ("a*+", "a possessive quantifier"),
        ("(a)\\1", "a backreference"),
        ("(?<x>a)\\k<x>", "a backreference"),
        ("\\X", "\\X"),
        ("\\b{g}", "\\b{g}"),
        ("\\N{LATIN SMALL LETTER A}", "\\N{name}"),
        ("(?c)[a]", "(?c) canonical equivalence"),
    ] {
        for f in ["MATCHES", "REGEX_FIND", "REGEX_FIND_ALL"] {
            assert_eq!(err(&b, f, vec![s("ab"), s(p)]), format!("{f}() unsupported regex pattern: {p} ({what} is not supported)"));
        }
    }
    // a syntax error anywhere wins over an unsupported construct (Java would reject the pattern)
    assert_eq!(err(&b, "MATCHES", vec![s("a"), s("(?=a)(")]), "MATCHES() invalid regex pattern: (?=a)(");
    assert_eq!(err(&b, "REGEX_FIND_ALL", vec![s("a"), s("a*\\G(")]), "REGEX_FIND_ALL() invalid regex pattern: a*\\G(");
    // the lookbehind length rule is Java's: a* is bounded (MAX_REPS), (a|b)* is not
    assert!(err(&b, "MATCHES", vec![s("a"), s("(?<=a*)b")]).contains("unsupported"));
    assert_eq!(err(&b, "MATCHES", vec![s("a"), s("(?<=(a|b)*)c")]), "MATCHES() invalid regex pattern: (?<=(a|b)*)c");
    assert_eq!(err(&b, "MATCHES", vec![s("a"), s("(?<=x(a)*)c")]), "MATCHES() invalid regex pattern: (?<=x(a)*)c");
    assert!(err(&b, "MATCHES", vec![s("a"), s("(?<=(a|b)(a)*)c")]).contains("unsupported"));
    // argument checks come first
    assert_eq!(err(&b, "MATCHES", vec![s("a")]), "MATCHES() missing argument 2");
    assert_eq!(err(&b, "REGEX_FIND", vec![int(1), s("a")]), "REGEX_FIND() requires a string argument");
    assert_eq!(err(&b, "MATCHES", vec![s("a"), int(1)]), "MATCHES() requires a string argument");
    assert_eq!(err(&b, "REGEX_FIND_ALL", vec![]), "REGEX_FIND_ALL() missing argument 1");
    assert_eq!(err(&b, "REGEX_FIND_ALL", vec![s("a")]), "REGEX_FIND_ALL() missing argument 2");
    assert_eq!(err(&b, "REGEX_FIND_ALL", vec![s("a"), int(1)]), "REGEX_FIND_ALL() requires a string argument");
    assert_eq!(err(&b, "REGEX_FIND_ALL", vec![int(1), s("(")]), "REGEX_FIND_ALL() requires a string argument");
}

#[cfg(feature = "regex")]
#[test]
fn limits() {
    let b = builtins();
    // too large for the crate's compiled-size limit (Java compiles it lazily)
    let big = "(?:a{1000}){1000}";
    assert_eq!(
        err(&b, "MATCHES", vec![s("a"), s(big)]),
        format!("MATCHES() unsupported regex pattern: {big} (a pattern this large is not supported)")
    );
    // nesting deeper than the parser accepts (Java: until its stack overflows)
    let deep = format!("{}a{}", "(".repeat(300), ")".repeat(300));
    assert!(err(&b, "MATCHES", vec![s("a"), s(&deep)]).ends_with("(nesting this deep is not supported)"));
    let ok = format!("{}a{}", "(".repeat(200), ")".repeat(200));
    assert_eq!(show(&call(&b, "MATCHES", vec![s("a"), s(&ok)])), "true");
    let groups = call(&b, "REGEX_FIND", vec![s("a"), s(&ok)]);
    assert_eq!(groups.as_object().unwrap().get("groups").unwrap().array_len().unwrap(), Some(200));
    // no exponential backtracking (Java's would effectively hang here)
    let long = format!("{}c", "a".repeat(5000));
    assert_eq!(show(&call(&b, "MATCHES", vec![s(&long), s("(a+)+b")])), "false");
    assert_eq!(show(&call(&b, "REGEX_FIND_ALL", vec![s(&long), s("(a+)+b")])), "[]");
    // many distinct patterns (the compile cache stays bounded)
    for i in 0..600 {
        assert_eq!(show(&call(&b, "MATCHES", vec![s(&format!("x{i}y")), s(&format!("x{i}y$"))])), "true");
    }
}

#[cfg(feature = "regex")]
#[test]
fn long_class_intersections_never_overflow_the_stack() {
    let b = builtins();
    // Java accepts any number of `&&` operands at one class level (jar: true / false); a chain
    // once nested one level per operand (an "invalid" pattern past ~500, a stack overflow that
    // aborted the process past a few thousand)
    for n in [600, 20_000] {
        let p = format!("[a{}]", "&&[a]".repeat(n));
        assert_eq!(show(&call(&b, "MATCHES", vec![s("a"), s(&p)])), "true", "{n}");
        assert_eq!(show(&call(&b, "MATCHES", vec![s("b"), s(&p)])), "false", "{n}");
    }
    let p = format!("[\\w{}]", "&&[^x]&&[\\p{L}]".repeat(3000));
    assert_eq!(show(&call(&b, "REGEX_FIND", vec![s("xé1y"), s(&p)])), r#"{"match":"y","position":4,"groups":[],"named":{}}"#);
    // intersections alternating with unions nest one level per operand: moderate depths work
    // (jar: true / false) and deep ones are refused like any other nesting this deep (the jar's
    // own stack overflows near 20000)
    let ok = format!("[a{}]", "&&[a-z]&[b]".repeat(50));
    assert_eq!(show(&call(&b, "MATCHES", vec![s("a"), s(&ok)])), "true");
    assert_eq!(show(&call(&b, "MATCHES", vec![s("c"), s(&ok)])), "false");
    for n in [400, 50_000] {
        let deep = format!("[a{}]", "&&[a-z]&[b]".repeat(n));
        assert!(err(&b, "MATCHES", vec![s("a"), s(&deep)]).ends_with("(nesting this deep is not supported)"), "{n}");
    }
}

#[cfg(feature = "regex")]
#[test]
fn documented_gaps() {
    let b = builtins();
    let find = |input: &str, p: &str| show(&call(&b, "REGEX_FIND", vec![s(input), s(p)]));
    let all = |input: &str, p: &str| spans(&call(&b, "REGEX_FIND_ALL", vec![s(input), s(p)]));
    // Java's backtracking Loop records a final empty iteration: jar `"groups":[""]`
    assert_eq!(find("aa", "(a|)*"), r#"{"match":"aa","position":1,"groups":["a"],"named":{}}"#);
    // an empty final iteration ends Java's loop, so a later alternative never runs: jar
    // `1:.@4 4: 5:` (the crate continues past it)
    assert_eq!(all(".@4y", "(?:\\Z{2,}$|[^a-z]?|\\S{1,2}?){2,}"), "1:.@4y 5:");
    // Java keeps what a group captured in a loop iteration it then gives back: jar
    // `"groups":["b"]` and `["ax","y"]`
    assert_eq!(find("a,b,", "(?:(\\w),)*\\w,"), r#"{"match":"a,b,","position":1,"groups":["a"],"named":{}}"#);
    assert_eq!(find("axay", "(a(.))*a."), r#"{"match":"axay","position":1,"groups":["ax","x"],"named":{}}"#);
    // what follows a `$` that matched before the final line terminator is matched after the
    // terminator: jar `1:a\n`, `4:` and `4:`
    assert_eq!(find("a\n", "a$\\n"), "{}");
    assert_eq!(find("ab\n", "$\\z"), r#"{"match":"","position":3,"groups":[],"named":{}}"#);
    assert_eq!(all("ab\n", "$\\z"), "3: 4:");
    // a multi-line ^ reached at the very end after text of the same match: jar no match (one that
    // starts there is exact, see `multi_line_caret_never_matches_at_the_end`)
    assert_eq!(all("a\n", "(?m)\\R^"), "2:\n");
    // U+0085, U+2028 and U+2029 end no line for a multi-line ^ or $: jar `1:a 3:b`
    assert_eq!(all("a\u{2028}b", "(?m)^."), "1:a");
    // a combining mark after a letter is a word character for Java's \b: jar `1: 4:`
    assert_eq!(all("a\u{301}b", "\\b"), "1: 2: 3: 4:");
    // the normal uses are exact
    assert_eq!(find("a\n", "a$"), r#"{"match":"a","position":1,"groups":[],"named":{}}"#);
    assert_eq!(find("a\n\nb", "(?m)^$"), r#"{"match":"","position":3,"groups":[],"named":{}}"#);
}

#[cfg(not(feature = "regex"))]
#[test]
fn not_available_without_the_regex_feature() {
    let b = builtins();
    assert_eq!(err(&b, "MATCHES", vec![s("a"), s("a")]), "MATCHES() is not available in this environment");
    assert_eq!(err(&b, "REGEX_FIND", vec![s("a"), s("(")]), "REGEX_FIND() is not available in this environment");
    assert_eq!(err(&b, "REGEX_FIND_ALL", vec![s("a"), s("(")]), "REGEX_FIND_ALL() is not available in this environment");
    // the arguments are still checked first
    assert_eq!(err(&b, "MATCHES", vec![int(1), s("a")]), "MATCHES() requires a string argument");
    assert_eq!(err(&b, "REGEX_FIND", vec![s("a")]), "REGEX_FIND() missing argument 2");
    assert_eq!(err(&b, "REGEX_FIND_ALL", vec![s("a"), int(1)]), "REGEX_FIND_ALL() requires a string argument");
}

/// One JSON array per line: [function, input, pattern, jar result].
#[cfg(feature = "regex")]
const CORPUS: &str = r###"
["MATCHES", "error: timeout at line 5", "error.*timeout", "OK true"]
["MATCHES", "info: all ok", "error.*timeout", "OK false"]
["MATCHES", "report_20240101.csv", "^report_\\d{8}\\.csv$", "OK true"]
["MATCHES", "abc123", "^[a-z]+\\d+$", "OK true"]
["REGEX_FIND", "status=200 time=45ms", "status=(\\d+)", "OK {\"match\":\"status=200\",\"position\":i1,\"groups\":[\"200\"],\"named\":{}}"]
["REGEX_FIND", "hello world", "xyz(\\d+)", "OK {}"]
["REGEX_FIND", "2024-01-15", "(\\d{4})-(\\d{2})-(\\d{2})", "OK {\"match\":\"2024-01-15\",\"position\":i1,\"groups\":[\"2024\",\"01\",\"15\"],\"named\":{}}"]
["REGEX_FIND", "b", "(a)?b", "OK {\"match\":\"b\",\"position\":i1,\"groups\":[{}],\"named\":{}}"]
["MATCHES", "xxabcxx", "abc", "OK true"]
["MATCHES", "", "", "OK true"]
["REGEX_FIND", "", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "abc", "x*", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "aaa", "a*?", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "abc\n", "abc$", "OK {\"match\":\"abc\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "abc\r\n", "(c)$", "OK {\"match\":\"c\",\"position\":i3,\"groups\":[\"c\"],\"named\":{}}"]
["REGEX_FIND", "abc\n\n", "c$", "OK {}"]
["REGEX_FIND", "a\n", "$", "OK {\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "a\r\n", "a\\r$", "OK {}"]
["REGEX_FIND", "ab\n", "a[\\s\\S]*$", "OK {\"match\":\"ab\\\\n\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "ab\n", "a[\\s\\S]*?$", "OK {\"match\":\"ab\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "abc\r", "abc$", "OK {\"match\":\"abc\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "abc\u2028", "abc$", "OK {\"match\":\"abc\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "abc\u0085", "abc\\Z", "OK {\"match\":\"abc\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "abc\n", "abc\\z", "OK {}"]
["REGEX_FIND", "line\n", "^(\\w+)$", "OK {\"match\":\"line\",\"position\":i1,\"groups\":[\"line\"],\"named\":{}}"]
["REGEX_FIND", "x\n", "(?d)x$", "OK {\"match\":\"x\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "x\r\n", "(?d)x$", "OK {}"]
["REGEX_FIND", "a\nb", "a$", "OK {}"]
["REGEX_FIND", "a\nb\n", "(?m)^b$", "OK {\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "a\r\nb", "(?m)a$", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "a\r\nb", "(?m)^b", "OK {\"match\":\"b\",\"position\":i4,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "a\rb", "(?m)^b", "OK {\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "a\nb", "(?md)^b", "OK {\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "foo\nbar", "^bar", "OK {}"]
["REGEX_FIND", "foo\nbar", "\\Abar", "OK {}"]
["MATCHES", "a\rb", "a.b", "OK false"]
["MATCHES", "a\nb", "a.b", "OK false"]
["MATCHES", "a\u2028b", "a.b", "OK false"]
["MATCHES", "a\u0085b", "a.b", "OK false"]
["MATCHES", "a\rb", "(?d)a.b", "OK true"]
["MATCHES", "a\nb", "(?s)a.b", "OK true"]
["MATCHES", "a\u2028b", "(?s:a.b)", "OK true"]
["REGEX_FIND", "a\r\nb", "a\\Rb", "OK {\"match\":\"a\\\\r\\\\nb\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\r\n", "\\R\\n", "OK {\"match\":\"\\\\r\\\\n\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\n\r\n", "\\R{2}", "OK {\"match\":\"\\\\n\\\\r\\\\n\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\r\n", "\\R{2}", "OK {}"]
["REGEX_FIND", "\r\r\n", "\\R+", "OK {\"match\":\"\\\\r\\\\r\\\\n\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\r\n\n", "(\\R)+", "OK {\"match\":\"\\\\r\\\\n\\\\n\",\"position\":i1,\"groups\":[\"\\\\n\"],\"named\":{}}"]
["REGEX_FIND", "x\r\ny", "x\\R?\\ny", "OK {}"]
["REGEX_FIND", "\u2028", "\\R", "OK {\"match\":\"\u2028\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u0661", "\\d", "OK false"]
["MATCHES", "\u00e9", "\\w", "OK false"]
["MATCHES", "\u00e9", "(?U)\\w", "OK true"]
["MATCHES", "\u00a0", "\\s", "OK false"]
["MATCHES", "\u00a0", "\\h", "OK true"]
["MATCHES", "\u2028", "\\v", "OK true"]
["MATCHES", "\u000b", "\\s", "OK true"]
["MATCHES", "\u3000", "(?U)\\s", "OK true"]
["MATCHES", "\u0661", "(?U)\\d", "OK true"]
["REGEX_FIND", "caf\u00e9 latte", "\\b\\w+\\b", "OK {\"match\":\"caf\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "caf\u00e9 latte", "(?U)\\b\\w+\\b", "OK {\"match\":\"caf\u00e9\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "a\u00e9", "a\\b", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "a\u00e9", "a\\B", "OK {}"]
["MATCHES", "HELLO", "(?i)hello", "OK true"]
["MATCHES", "\u212a", "(?i)k", "OK false"]
["MATCHES", "\u212a", "(?iu)k", "OK true"]
["MATCHES", "\u00c9", "(?i)\u00e9", "OK false"]
["MATCHES", "\u00c9", "(?iu)\u00e9", "OK true"]
["MATCHES", "\u0130", "(?iu)i", "OK true"]
["MATCHES", "\u0131", "(?iu)I", "OK true"]
["MATCHES", "\u017f", "(?iu)s", "OK true"]
["MATCHES", "\u1e9e", "(?iu)\u00df", "OK false"]
["MATCHES", "\u1e9ea", "(?iu)\u00dfa", "OK true"]
["MATCHES", "B", "(?i)[a-c]", "OK true"]
["MATCHES", "Z", "(?i)[^z]", "OK false"]
["MATCHES", "\u00c0", "(?iu)[\u00e0-\u00ff]", "OK true"]
["MATCHES", "\u0178", "(?iu)\u00ff", "OK true"]
["MATCHES", "\u03a3", "(?iu)\u03c2", "OK true"]
["MATCHES", "aB", "(?i)a(?-i)b", "OK false"]
["MATCHES", "AB", "a(?i)b|c", "OK false"]
["MATCHES", "C", "a(?i)b|c", "OK true"]
["MATCHES", "AB", "(?i:a)b", "OK false"]
["MATCHES", "\u00e9", "\\p{Alpha}", "OK false"]
["MATCHES", "\u00e9", "\\p{IsAlpha}", "OK true"]
["MATCHES", "\u00e9", "(?U)\\p{Alpha}", "OK true"]
["MATCHES", "\u00e9", "\\p{L}", "OK true"]
["MATCHES", "\u00e9", "\\p{javaLowerCase}", "OK true"]
["MATCHES", "\u00c9", "\\p{Lu}", "OK true"]
["MATCHES", "\u00e9", "(?i)\\p{Lu}", "OK true"]
["MATCHES", "a", "(?i)\\p{Upper}", "OK true"]
["MATCHES", "\u03b1", "\\p{IsGreek}", "OK true"]
["MATCHES", "\u03b1", "\\p{sc=Greek}", "OK true"]
["MATCHES", "_", "\\p{Punct}", "OK true"]
["MATCHES", "~", "\\p{Graph}", "OK true"]
["MATCHES", " ", "\\p{Print}", "OK true"]
["MATCHES", "\t", "\\p{Blank}", "OK true"]
["MATCHES", "\u007f", "\\p{Cntrl}", "OK true"]
["MATCHES", "F", "\\p{XDigit}", "OK true"]
["MATCHES", "\u00ff", "\\p{L1}", "OK true"]
["MATCHES", "\u0100", "\\p{L1}", "OK false"]
["MATCHES", "x", "\\p{all}", "OK true"]
["MATCHES", "\u0661", "\\p{IsDigit}", "OK true"]
["MATCHES", "a", "\\pL", "OK true"]
["MATCHES", "1", "\\PL", "OK true"]
["MATCHES", "\u2003", "\\p{Zs}", "OK true"]
["MATCHES", "\u00a0", "\\p{javaWhitespace}", "OK false"]
["MATCHES", "\u001c", "\\p{javaWhitespace}", "OK true"]
["MATCHES", "\ud83d\ude00", "\\p{IsEmoji}", "OK true"]
["MATCHES", "\ud83d\ude00", "\\p{So}", "OK true"]
["MATCHES", "x", "\\p{IsWhite_Space}", "OK false"]
["MATCHES", "\ufdd0", "\\p{IsNoncharacterCodePoint}", "OK true"]
["MATCHES", "m", "[a-z&&[^aeiou]]", "OK true"]
["MATCHES", "e", "[a-z&&[^aeiou]]", "OK false"]
["MATCHES", "x", "[a-d[x-z]]", "OK true"]
["MATCHES", "-", "[a-]", "OK true"]
["MATCHES", "]", "[]a]", "OK true"]
["MATCHES", "^", "[a^]", "OK true"]
["MATCHES", "&", "[a&b]", "OK true"]
["MATCHES", "a", "[a&&]", "OK true"]
["MATCHES", "\u000b", "[\\v-\\x0c]", "OK true"]
["MATCHES", "5", "[\\d&&[^5]]", "OK false"]
["MATCHES", "a", "[\\w&&\\D]", "OK true"]
["MATCHES", "[", "[\\[]", "OK true"]
["MATCHES", "b", "[^a]", "OK true"]
["MATCHES", "\n", "[^a]", "OK true"]
["MATCHES", "a", "[a&&[a&b]]", "OK true"]
["MATCHES", "A", "\\x41", "OK true"]
["MATCHES", "A", "\\0101", "OK true"]
["MATCHES", "A", "\\u0041", "OK true"]
["MATCHES", "\ud83d\ude00", "\\x{1F600}", "OK true"]
["MATCHES", "\ud83d\ude00", "\\uD83D\\uDE00", "OK true"]
["MATCHES", "\u0001", "\\cA", "OK true"]
["MATCHES", "\u001b", "\\e", "OK true"]
["MATCHES", "\u0007", "\\a", "OK true"]
["MATCHES", "a.b", "a\\.b", "OK true"]
["MATCHES", "axb", "a\\.b", "OK false"]
["MATCHES", "a*b", "\\Qa*b\\E", "OK true"]
["MATCHES", "aab", "\\Qa*b\\E", "OK false"]
["MATCHES", "1", "\\Q1\\E", "OK true"]
["MATCHES", "x\\y", "\\Qx\\y\\E", "OK true"]
["MATCHES", "\u00e9", "\\\u00e9", "OK true"]
["REGEX_FIND", "John Smith", "(?<first>\\w+) (?<last>\\w+)", "OK {\"match\":\"John Smith\",\"position\":i1,\"groups\":[\"John\",\"Smith\"],\"named\":{\"first\":\"John\",\"last\":\"Smith\"}}"]
["REGEX_FIND", "abab", "(?:ab)+", "OK {\"match\":\"abab\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "aaa", "(a)(a)?(a)?(a)?", "OK {\"match\":\"aaa\",\"position\":i1,\"groups\":[\"a\",\"a\",\"a\",{}],\"named\":{}}"]
["REGEX_FIND", "a b c", "(?x) a \\  b # comment\n \\ c", "OK {\"match\":\"a b c\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "ab", "(?x)[a b]+", "OK {\"match\":\"ab\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "abc", "(a|ab)(c|bcd)?", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",{}],\"named\":{}}"]
["REGEX_FIND", "x", "()*x", "OK {\"match\":\"x\",\"position\":i1,\"groups\":[{}],\"named\":{}}"]
["REGEX_FIND", "x", "(){2}x", "OK {\"match\":\"x\",\"position\":i1,\"groups\":[\"\"],\"named\":{}}"]
["REGEX_FIND", "ab", "(a){0}b", "OK {\"match\":\"b\",\"position\":i2,\"groups\":[{}],\"named\":{}}"]
["REGEX_FIND", "abc", "a{0}b", "OK {\"match\":\"b\",\"position\":i2,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "aaaa", "a{2,3}", "OK {\"match\":\"aaa\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "aaaa", "a{2,3}?", "OK {\"match\":\"aa\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "aaaa", "a{2,}", "OK {\"match\":\"aaaa\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "aaaa", "a{2}{2}", "OK {\"match\":\"aa\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "x", "{2}x", "OK {\"match\":\"x\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "}]", "}]", "OK {\"match\":\"}]\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "abc", "\\Gabc", "OK {\"match\":\"abc\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "xabc", "\\Gabc", "OK {}"]
["MATCHES", "a", "(", "ERR MATCHES() invalid regex pattern: ("]
["MATCHES", "a", ")", "ERR MATCHES() invalid regex pattern: )"]
["MATCHES", "a", "[a", "ERR MATCHES() invalid regex pattern: [a"]
["MATCHES", "a", "*a", "ERR MATCHES() invalid regex pattern: *a"]
["MATCHES", "a", "a**", "ERR MATCHES() invalid regex pattern: a**"]
["MATCHES", "a", "a{2,1}", "ERR MATCHES() invalid regex pattern: a{2,1}"]
["MATCHES", "a", "{", "ERR MATCHES() invalid regex pattern: {"]
["MATCHES", "a", "a{,3}", "ERR MATCHES() invalid regex pattern: a{,3}"]
["MATCHES", "a", "\\y", "ERR MATCHES() invalid regex pattern: \\\\y"]
["MATCHES", "a", "\\", "ERR MATCHES() invalid regex pattern: \\\\"]
["MATCHES", "a", "[z-a]", "ERR MATCHES() invalid regex pattern: [z-a]"]
["MATCHES", "a", "(?<1a>x)", "ERR MATCHES() invalid regex pattern: (?<1a>x)"]
["MATCHES", "a", "(?<a>x)(?<a>y)", "ERR MATCHES() invalid regex pattern: (?<a>x)(?<a>y)"]
["MATCHES", "a", "\\k<a>", "ERR MATCHES() invalid regex pattern: \\\\k<a>"]
["MATCHES", "a", "(?P<a>x)", "ERR MATCHES() invalid regex pattern: (?P<a>x)"]
["MATCHES", "a", "\\x{110000}", "ERR MATCHES() invalid regex pattern: \\\\x{110000}"]
["MATCHES", "a", "\\u12", "ERR MATCHES() invalid regex pattern: \\\\u12"]
["MATCHES", "a", "[\\b]", "ERR MATCHES() invalid regex pattern: [\\\\b]"]
["MATCHES", "a", "\\p{Foo}", "ERR MATCHES() invalid regex pattern: \\\\p{Foo}"]
["MATCHES", "a", "\\p{}", "ERR MATCHES() invalid regex pattern: \\\\p{}"]
["MATCHES", "a", "(?z)", "ERR MATCHES() invalid regex pattern: (?z)"]
["MATCHES", "a", "\\E", "ERR MATCHES() invalid regex pattern: \\\\E"]
["MATCHES", "a", "[]", "ERR MATCHES() invalid regex pattern: []"]
["MATCHES", "a", "[^]", "ERR MATCHES() invalid regex pattern: [^]"]
["MATCHES", "a", "(?<=a*)b", "UNSUPPORTED"]
["MATCHES", "a", "[\\d-z]", "OK false"]
["MATCHES", "a", "[a-\\d]", "ERR MATCHES() invalid regex pattern: [a-\\\\d]"]
["MATCHES", "a", "\\c", "ERR MATCHES() invalid regex pattern: \\\\c"]
["MATCHES", "a", "(?$)", "ERR MATCHES() invalid regex pattern: (?$)"]
["MATCHES", "a", "\\0", "ERR MATCHES() invalid regex pattern: \\\\0"]
["MATCHES", "a", "\\08", "ERR MATCHES() invalid regex pattern: \\\\08"]
["MATCHES", "a", "[\\1]", "ERR MATCHES() invalid regex pattern: [\\\\1]"]
["MATCHES", "a", "\\b{x}", "ERR MATCHES() invalid regex pattern: \\\\b{x}"]
["MATCHES", "a", "\\N{", "ERR MATCHES() invalid regex pattern: \\\\N{"]
["MATCHES", "a", "\\p{IsFooBar}", "ERR MATCHES() invalid regex pattern: \\\\p{IsFooBar}"]
["MATCHES", "a", "\\p{InNoSuchBlock}", "ERR MATCHES() invalid regex pattern: \\\\p{InNoSuchBlock}"]
["MATCHES", "a", "[\\d&&]", "OK false"]
["REGEX_FIND", "a", "a{99999999999}", "ERR REGEX_FIND() invalid regex pattern: a{99999999999}"]
["MATCHES", "ab", "a(?=b)", "UNSUPPORTED"]
["MATCHES", "ab", "a(?!c)", "UNSUPPORTED"]
["MATCHES", "ab", "(?<=a)b", "UNSUPPORTED"]
["MATCHES", "ab", "(?<!c)b", "UNSUPPORTED"]
["MATCHES", "ab", "(?>a)b", "UNSUPPORTED"]
["MATCHES", "aa", "(a)\\1", "UNSUPPORTED"]
["MATCHES", "aa", "(?<x>a)\\k<x>", "UNSUPPORTED"]
["MATCHES", "aaa", "a*+", "UNSUPPORTED"]
["MATCHES", "e\u0301", "\\X", "UNSUPPORTED"]
["MATCHES", "ab", "\\b{g}", "UNSUPPORTED"]
["MATCHES", "a", "\\N{LATIN SMALL LETTER A}", "UNSUPPORTED"]
["MATCHES", "\u03b1", "\\p{InGreek}", "OK true"]
["MATCHES", "\u03b1", "\\p{blk=Greek}", "OK true"]
["REGEX_FIND", "x\uac00\ud7a3y", "\\p{InHangul_Syllables}+", "OK {\"match\":\"\uac00\ud7a3\",\"position\":i2,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "abc\uac00", "\\P{InBasicLatin}", "OK {\"match\":\"\uac00\",\"position\":i4,\"groups\":[],\"named\":{}}"]
["MATCHES", "a", "\\p{InSurrogates_Area}", "OK false"]
["MATCHES", "a", "\\p{block=Basic Latin}", "OK true"]
["MATCHES", "a", "\\p{InBasic-Latin}", "ERR MATCHES() invalid regex pattern: \\\\p{InBasic-Latin}"]
["MATCHES", "a", "\\p{InLatin-1Supplement}", "OK false"]
["MATCHES", "a", "(?c)[a]", "UNSUPPORTED"]
["REGEX_FIND", "\u017fxk", "|\t{0,1}?", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "-\u00851abc\r\n", "\\p{IsDigit}?", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "i ", "^", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "abc", "|\u00c9\\W{2}(?i:\\\\\\V?\\R).|", "OK true"]
["REGEX_FIND", "", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\r\u00e9", ".", "OK true"]
["MATCHES", "2cB12K12", "", "OK true"]
["REGEX_FIND", "-\u00c9I\u0130A\taAB", "\\Qa", "OK {\"match\":\"a\",\"position\":i7,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u2028.xs\u20281i\u00c9\n", "(?im){1,3}?a?\\D\\s", "OK true"]
["REGEX_FIND", "\r\rA2.12 K", "|k.", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "ababc\u2028\r\n", "", "OK true"]
["REGEX_FIND", " ciscBcB", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\r 12s2\u00df", "(?U:.{0}(?-i:\\w{0,1}[[a-z]aa-c]|\\S{1,3}|[\\W]{2,}\u00df){2}\\u0041?)\u0085\u00e9||\\Z\\h", "OK true"]
["REGEX_FIND", ".\u212aKb", ".\\z", "OK {\"match\":\"b\",\"position\":i4,\"groups\":[],\"named\":{}}"]
["MATCHES", "kx\r", "\\B(?-i:\\R{2,}\\W[\\p{Lu}]b|\\S??|[^\\SA-Z].?){0}", "OK true"]
["REGEX_FIND", "\n", "^{2,}[^Z-a\u00e9 ][^AA-Zb].+|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "c__\n", "(?s)|A+|1*", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "", "|\\z", "OK true"]
["MATCHES", " ", "-??", "OK true"]
["MATCHES", "\u00df\ta\u017fab", "", "OK true"]
["REGEX_FIND", "1\u0130 ab\u00e9_", "a", "OK {\"match\":\"a\",\"position\":i4,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u0130\r\n", "", "OK true"]
["MATCHES", "\u00e9b", "[_sc&&[^a]]*(.*1K{1,3}|\\p{Digit}){2}|(?s:)", "OK true"]
["REGEX_FIND", "b12\u00c9abc\nA\u0085\u00df\r\n", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", ".I1212a_\n", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\r\n", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "2cI", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u0130", "|(?u)\\R{1,3}", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "xkB\t\u00e9", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "a", "|\\z{2}\u0085\\V{2}|\\bA", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "I\t.1", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "k1K Ak\n", "(?d:\\V|\\ ?xc{0}\\x{1F600}|\u2028)", "OK {\"match\":\"k\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\n", "\u00e9{1,3}?|\\c{0}?(?-i:[\\D-](?im){0,1}\u0130a*?|B{0}.|)\u0085[1A]|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "b\u00dfAI\u00e9abca", "\u017f\\w.[^[^a]&&[a-m]]|.", "OK true"]
["REGEX_FIND", "\t \t\u0085\u2028", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "", "| \\H\\R2|\\S{0,1}", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u017f\u2028_ \u2028\u017fAB", "|\\{\\D+\\cA?\\#|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u0130-\r", "(?:\\s[Z-a&&[a-m]_\\W]_+?||\\A\\p{IsAlphabetic}.+)|.|.{0,1}?\\x{1F600}", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u2028ABIAB\u2028s", "\r\\w{0}|(?U)|^.\\R", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u212a-\r\t", "c\\[||1", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "11a\u212a\u212aabb_\r\n", "\\Z{1,3}|", "OK true"]
["REGEX_FIND", "\u0130\u0085I.12aAAB\r", "||[[a-z]\u00e9s\u00e0-\u00ff]+[\\p{gc=Lu}]\\G(?d:.{0}\\#{1,3}\\H)", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "AB\u00c9a\r k\u0130I", "\u212a\\p{javaUpperCase}|(?i:){1,3}|", "OK true"]
["REGEX_FIND", "a.Kab\r\u00df2", " {2}|\\h(\\Q11\\E(?m)|\u00df{0}\\u00e9*?\\A{0,1}\\G|[\\p{Nd}](?i:c(?U)_{0,1}\\$|\u212a)[^\\p{IsWhite_Space} ]+1?){0}[c]2|\\D{0}", "OK {\"match\":\"\",\"position\":i1,\"groups\":[{}],\"named\":{}}"]
["REGEX_FIND", "1xab\nBbA\u00e9\r\n", " \\0101{0,1}?|(?iu:)(?i:)|\u00c9\\z{0,1}.", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u00e9\u00df\r\n", "\\{*?.*(?m:\u212a{2,}(?:[\u00e0-\u00ff\\Hs1]\\u0041|)\\.*|.(?-i){2}?|\\p{LD}{2,}A?){0}|", "OK {\"match\":\"\u00e9\u00df\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "2x\u00e912\u0085 .s\n", "(?m:\t+x(?s:(?s){0,1}|\\$)[\\p{IsLatin}\\S]?|\\D(?d:)?\\R){0,1}(?s:\\V\\w)", "OK {\"match\":\"2x\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "Ib", "\\V|2*.1{2}[-]?|\u017f\\p{javaLowerCase}(?s:\\b|\\b\r??(\u017f){0,1}|((?d:){1,3}))", "OK {\"match\":\"I\",\"position\":i1,\"groups\":[{},{}],\"named\":{}}"]
["REGEX_FIND", "\u00e9\u0085I-\nAB-x", "\\V{0}?$+", "OK {\"match\":\"\",\"position\":i10,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u00df\u00c9 aI\u00e9\r\r", "|\\p{L1}k{2}c|\\Q1a1*(?-i)", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\r\t2s\u212aa\u0130\n", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u2028abc_\u00c9i\r", "|\u00df.{0}?|${1,3}\\Q.1\\E\\Z", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u212aa12", "\t|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u0085aBs.-i", "|1[c\u00e9s ]\\w(?-i:\\n\\cA[cZ-ac1]?.|[^\\p{Lu}\\h\u00e9\\p{IsPunctuation}].\\]\\B)|2", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "Bk\u0085abc\n", "|\\?+\\R{0}.+?.", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", " B\u00c9\rc1", "\\G", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u0085\u017f i\r\u00c9\u0130b", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "k\u2028I \u00c9\u2028", "|x+\\](?U){2,}.", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u212a", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "I", "|.??\\H\\A*|\\v{0,1}[^&&b]\u212a", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "kk\u212a12BB ", "", "OK true"]
["REGEX_FIND", "ab\u0085aabck\u00e9c", "||\\b.*? \u0130*", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "-_abia\r\n", "(?s)\\H{2}", "OK true"]
["MATCHES", "11\u2028a\r\n", "\u212a\\d{1,3}|\u0085*[\\w\\p{Blank}\u00e9]|\u00df[s]+\\s*", "OK true"]
["MATCHES", "c-k_1", "", "OK true"]
["REGEX_FIND", "i-ab", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u017fI\r\u2028 \u212aI", "\\R{0,1}?[^-]", "OK {\"match\":\"\u017f\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\nabc", "\\V{0}-\\p{L}|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "-BKabcabc", ".*\\b", "OK true"]
["MATCHES", "sx\n", "\\h[^ Z-a[abc]]\\G||\\B*\\d\\u00e9{2}\\Q\\E", "OK true"]
["REGEX_FIND", "ABi2.\u2028", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "ABabcb1\u017f", "\\d?\u00df|.\\S\\d*", "OK {\"match\":\"AB\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "I", "\\{\\V|\\.\u0085IB{2}?|", "OK true"]
["MATCHES", "\u212a", "", "OK true"]
["REGEX_FIND", "\n\ri\u212a\n\u212a\u0085\u0085", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u017f.Babcax", "^{0}?|\\p{IsWhite_Space}.*?", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "-\u00dfk", "(?x)[\\p{Cntrl}\\Wa-z&&[a-m]]+||[\\p{Nd}A\\p{Lower}]\\D{1,3}(?im)\\w{2}", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "_\u0130\t", "", "OK true"]
["REGEX_FIND", "\u00dfbI1abc", "\\A", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u00dfI\u00c9AB\nBb\n", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\r", "(?U:\\R{2,})|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "aB\u00e9", "-\\p{LD}\\vK|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "k", "|(?-i:(?m){2,}|(?-i)\\p{Upper}{0})?^.", "OK true"]
["REGEX_FIND", "sAB1212", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "a_\u0085I", "\\s|.{1,3}?\\p{Punct}+", "OK {\"match\":\"a_\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u212a \u00e9K\n", "\\W$+(?u)", "OK {\"match\":\"\\\\n\",\"position\":i5,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u0085B\u00c9I\u017f\rabc\n", "", "OK true"]
["MATCHES", "AAB12\nab\u0085x12\r\n", "[\u00e0-\u00ff_Z-a]+[ks]^?.|\\Z\\Z", "OK true"]
["REGEX_FIND", "b.\u0130\naI", "(?U:\\b){2,}\u0085?k{0,1}", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", " \n-\u00e9K", "|(?-i:\u212a{1,3}${2,}\\B)", "OK true"]
["MATCHES", ".", "", "OK true"]
["MATCHES", "\u2028", "", "OK true"]
["REGEX_FIND", "b.as", "|(?:\\H\\B\u00e9{2})*?", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "xiAA\u0130", "\u00e9|\\v{0}\\z{2,}\\Z|\\x41*\\v?\\H{0}\\W", "OK {\"match\":\"AA\u0130\",\"position\":i3,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u0130s", "[^&&[^a] &&\\w]a\\a[\\x00-\\x1f\\v\\x00-\\x1f1]||[^s\\V[a-z][^a]]?\\R{2}.{2,}?\\p{Punct}{1,3}", "OK true"]
["MATCHES", "\u0085\u0130KIab\u0085\n", "(?m:)??\\v?(?-i:)|(?i)\\QA\\R+", "OK true"]
["MATCHES", "", ".?\\V{0,1}\\p{IsPunctuation}|[a]\\A\\Zs|", "OK true"]
["REGEX_FIND", "k\r\u0130", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "c12\u00df K", "\u212a\\-{1,3}|", "OK true"]
["MATCHES", "A-\u00c9\n", "", "OK true"]
["REGEX_FIND", "a\u212a\n", ".(?s)\\B|[&&[^a]s\\Da-c]*\\hk{0,1}?|.[kb]+\u00df", "OK {\"match\":\"\u212a\",\"position\":i2,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "", "\\w{0}|.\\w{1,3}\u017f{1,3}", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "kx2\u00c9c\u00df\r", "\\R", "OK {\"match\":\"\\\\r\",\"position\":i7,\"groups\":[],\"named\":{}}"]
["MATCHES", "AB\u013012\n1.", "", "OK true"]
["REGEX_FIND", "sb12\u2028IB-a", "^\\Z[ ]*|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "k12Bk\u00e9.", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "abc\u01302\u212a", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u0085ABA2K\u212a", "x{0,1}", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "ak\t\u017f.a\r", ".-{2,}|a", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "2", "[[\\d]]?|\\RK|$c[a-z]{2,}[\\h\\d-0-9]+", "OK true"]
["REGEX_FIND", "ab\n\u00e9abc\n", "\u017f\u00e9{0}(?:[a-z])\\R|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u00e9ax\u00dfi\u00e9\r\n", "\\s(?d)|1[\\VaZ-a]{1,3}\\Q\\E\\H*|\u00dfAA", "OK true"]
["MATCHES", "K\u212aabcabac\u2028\n", "", "OK true"]
["MATCHES", "12I", "[\u00e9A-Z]*", "OK true"]
["REGEX_FIND", "\u00df", "(?s)$", "OK {\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u00df\n", "|", "OK true"]
["MATCHES", "abc\n\u212a_ K1\u212a\n", "", "OK true"]
["MATCHES", "\u0130\u0085\u0130-2\u0130x", "[^\\p{IsAlpha}a-c1].{2,}\u2028?\\u00e9{0}", "OK true"]
["MATCHES", "-K_\u00dfa\r\u00df", "(?x:){2,}\\-\u0085{0,1}?|.{0}?\\D{0}\\d", "OK true"]
["MATCHES", "-", "", "OK true"]
["MATCHES", "x\u017f2", "", "OK true"]
["MATCHES", "AAA\u00e9x-\r", "[\\D\u00e0-\u00ff]", "OK true"]
["MATCHES", "\u0085A", "", "OK true"]
["REGEX_FIND", "B \u2028", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "", "\\b\\\\(?d:s*?\\B|.)|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u212ab\u00c9\u00df\u01301", "\\V{0,1}|\\x{41}", "OK {\"match\":\"\u212a\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "abc\u00df\u00e9\t\u00c9\n", "\\S|(?d:(?d:(?m:)||\\R{0,1})\\d\\P{L}).{0}?", "OK true"]
["MATCHES", "\u212aa\n", "|", "OK true"]
["MATCHES", "\n\u00c9i\u00df", "|[A-Z\\h\\p{IsDigit}]|i", "OK true"]
["REGEX_FIND", "\u212a\u2028\u20281\u2028\n", "\\G\\V", "OK {\"match\":\"\u212a\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "_a\r\n", "\\Ak||", "OK true"]
["REGEX_FIND", ".Kb ABs ", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u212a\u00e9 ab1.", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "ab\u2028\u00c9A\u00e9\n", "", "OK true"]
["REGEX_FIND", "", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u212ab\n\r\n", "\\R?\\A|bc\\V-{1,3}?", "OK true"]
["MATCHES", "\r12\u00df\r", "\\D{1,3}[\\x00-\\x1fb\\p{L}]", "OK true"]
["REGEX_FIND", "\r\r\n", "(?:|[^\\x00-\\x1f 1]{0,1}A{2,}a.|\\-){1,3}\\z|1(?x:(?m:(?:\\p{javaWhitespace}{2}|A\n|\ta\u2028*\\W)))??[ 0-9c]{0,1}\\Qa.\\\\E{0,1}|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u017f_\u017fab\u212aa \n", "", "OK true"]
["REGEX_FIND", "", "^|\\v\\G.", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u0085.s", "", "OK true"]
["REGEX_FIND", "i\r1\u2028\u00c9", "1{0}(?<n1>)?|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[\"\"],\"named\":{\"n1\":\"\"}}"]
["MATCHES", "AB\u2028\u017fa\t\u01301_", "\u2028", "OK true"]
["REGEX_FIND", "x_\u0130\u0130KA\r\n", ".?_", "OK {\"match\":\"x_\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "", "(){2}", "OK {\"match\":\"\",\"position\":i1,\"groups\":[\"\"],\"named\":{}}"]
["REGEX_FIND", "\n", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", ".abc\u212ab\t\r", "[a-z&&\\w]", "OK {\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}}"]
["MATCHES", "c\rAB\t\u0130x\u008512", "\\p{IsDigit}{0,1}?\\R", "OK true"]
["MATCHES", "\u212a\u00c92", "", "OK true"]
["MATCHES", "ab1\n", "\\D", "OK true"]
["REGEX_FIND", ".I\u00e9Aix\u212ac", "\u212a\u00e9{0}|[_]{2,}", "OK {\"match\":\"\u212a\",\"position\":i7,\"groups\":[],\"named\":{}}"]
["MATCHES", "aB\u01302Bii", "b|\u00df-A*?|", "OK true"]
["REGEX_FIND", " \u0085\u00c9\nabcs\n", "\\V+", "OK {\"match\":\" \",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u0085", "\\S[^-s ]{0}?", "OK {\"match\":\"\u0085\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "ab1s\r\u017f\n", "\\[{0,1}?", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "xabc\n", "(?-i)", "OK true"]
["REGEX_FIND", "1\u0085_\r", ".\\t\\h\\D{0}|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "12 1", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "ab-x\u212a_B", "([^k]{2,}?B{1,3}s\u00c9)|.?|.+?", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[{}],\"named\":{}}"]
["REGEX_FIND", "IKx\r\n", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\n\n", "(?i)\\A{0,1}|^|", "OK true"]
["MATCHES", "", "k|(?m:|.\\f*A{0,1}){2}?", "OK true"]
["REGEX_FIND", "121a", "b+||(?U:)", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u00e9-", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\r\n", "\\(*", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u017f\u00e9i12xIab\r\n", "(?m)\\b{0}\u017f", "OK true"]
["MATCHES", "I.\u017faBab\r\n", "", "OK true"]
["MATCHES", "12\u017fx", "|(?x:){2,}\u00c9?|[-s&&b]{0,1}\\r", "OK true"]
["REGEX_FIND", "\n\t12s\u00c9-s", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u00e9i\tb", "\\x41s{0}?|.", "OK {\"match\":\"\u00e9\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "1\u00c9\u00df\u00e9.A12-", "\\A.*?", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "x\u017f12-s", "|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\t2k\t\r\u2028", "[a-z\\wA\\s]|", "OK true"]
["MATCHES", "-\nBbs", "[aa-c]", "OK true"]
["REGEX_FIND", "\u2028\u017f\u212a-_\r1", "a??\\A?.*?|(?d:\\[{2}){2}[s&&b\\V]{2}", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "_\r\n", "[&&[^a]a]?", "OK {\"match\":\"_\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "", "$?", "OK true"]
["MATCHES", "Ia\u00e9Bi", "", "OK true"]
["REGEX_FIND", "1\u212a\u2028.\u2028\u2028\u0085\r", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "b\u00dfA\u0085--12", "\\a??\\07{2,}|\\r{0,1}?[&&b\\D\\w\\p{Lu}]{1,3}", "OK {\"match\":\"b\u00dfA\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u0085Ks", "(?U)|[-\\d]c+?\\u00e9\\\u00e9?| \\P{L}[^ b\\v1]\\R", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "abc", "\\p{Lower}{0,1}\\V+", "OK true"]
["REGEX_FIND", "A  \rB", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "_B\u2028I-\u212a\u00c9", "(?iu:[^\\v\\p{Ll}]){1,3}?_{0}|\\D\\R.{2,}", "OK true"]
["MATCHES", "ABABabcabA.", "", "OK true"]
["MATCHES", "12\u017fabcc\u0130\u017f\u0130 ", "", "OK true"]
["MATCHES", "\t\u0130abB\r\n", "\\B|\\\u00e9\\Q.(?iu:b\\p{Ll}{0,1}\\+(?U:(?u)*.))+?|", "OK true"]
["REGEX_FIND", "x\u00df\u00df\u00e9si", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", ".", "[^Z-a_]?|\\S\u0130{1,3}", "OK true"]
["REGEX_FIND", "xABabBi", ".\\Q**\\E||[\\VAA-Z&&[^a]]\\Z\\.??", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\n sI12b-\r\n", "c||\\Q\\E{2,}?K{2}", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u0085\u0085B\u212acAc", "(?U)", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "-\u0130xabcK\u2028", "", "OK true"]
["REGEX_FIND", "\u00c9-ab\u0085kK\u2028", "[\\H\\p{Space}]", "OK {\"match\":\"\u00c9\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "21\u212aKabcc\n", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "abc\u0085\u017fk\u2028k \n", "\u2028{0}\\|{0,1}\\a|.\\d*", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u0085b12\r\n", ".{0,1}\\G+?", "OK true"]
["MATCHES", "ababc", "(?:){2,}?^(?s){1,3}", "OK true"]
["MATCHES", ".2c\u00df.A", "^", "OK true"]
["REGEX_FIND", "\u00dfbabc\u017fc ", "b\\p{Print}{0,1}|[[a-z]A-Z]", "OK {\"match\":\"ba\",\"position\":i2,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "ikAs\u2028", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "-\n", "\\Q*\\*\\E(?-i:(?x:[^_\\s&&[^a]a-z][^1\\h\\x00-\\x1f]\\G?\\B)\\w{0,1})??(?m:|(?d:\\n-)+\\u0041+)\\z|.", "OK true"]
["MATCHES", "2_\u00e9\u00df\u0085\u00c9B", "||\\e+[[^a]0-9]\\p{IsWhite_Space}", "OK true"]
["REGEX_FIND", "ii_abcAc", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "__\u00e9abc\r\n", ".|(?-i:^)", "OK {\"match\":\"_\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u00df\r\n", "[ccs]{1,3}?[^k\\w\\H\\p{ASCII}].+?\\h||", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u2028_\u212a", "", "OK true"]
["REGEX_FIND", "\u2028k12\n", "|\u00e9\\h{2,}\\B*.{0,1}", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "-\u0130", ".", "OK {\"match\":\"-\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u00dfcIb\r\r\n", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "ab-B\r", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "i\u0130sxAB", "|\\Q1a1II.", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u017fk\u00e9\u00e9\u00e9", "[[^a]A]||a{2,}K\\v{0,1}", "OK true"]
["REGEX_FIND", "abcI AaABabc\n", "_*.|", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "K2_a\u0130\n-K", "(?iu:)\\p{Print}|k{2}", "OK {\"match\":\"K\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u017f\rABIK", "\\p{all}{2,}|[c\\D-]\\Q1|\\Da{2,1}", "OK true"]
["REGEX_FIND", "2", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "-\tx12c", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", ".ABi12\u00c9bAB", "|a|\\b\t", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "icAB", "c", "OK {\"match\":\"c\",\"position\":i2,\"groups\":[],\"named\":{}}"]
["MATCHES", "AB\t-", "", "OK true"]
["MATCHES", "\n", "(?x:|)", "OK true"]
["REGEX_FIND", "\tik", "^|\\x{1F600}{2,}|[A][ aA]", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u00e9.ab", "k(?m)\\D+|\\S|", "OK true"]
["MATCHES", "-saB\u00c9\u0130.K", "[a-ca]\\R??K{2,}|\\A|", "OK true"]
["MATCHES", "cABI\u2028\n\u00e9", "", "OK true"]
["REGEX_FIND", "\n_\u017fcabc\u0085\nA\n", "(?-i:.)+[bA-Z].", "OK {\"match\":\"_\u017fcabc\",\"position\":i2,\"groups\":[],\"named\":{}}"]
["MATCHES", "", "", "OK true"]
["MATCHES", "\u20281.\r\u00e9\u2028", "\\Q.\\*\\E+?(?m:){1,3}\\R[^cAa\\V]|\\\\?", "OK true"]
["REGEX_FIND", "b\u2028_ABAk", ".", "OK {\"match\":\"b\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "xB\u0085\u00c92\u212a\n", "[[\\d]][_0-9\\S\\x00-\\x1f]+?_|\\Z(?s:.\u017f|)", "OK {\"match\":\"\",\"position\":i7,\"groups\":[],\"named\":{}}"]
["MATCHES", "k", "[1c]\\V{0}?||1\\Q.", "OK true"]
["REGEX_FIND", "kiA1aab\r\n", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u0130kxsab \r", "|[&&[^a]\\V&&[a-m]](?im)K", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "\u01302\u00df\r \u212a\r", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "b\n\u017fc \t", "\\D{1,3}|\u0130", "OK true"]
["MATCHES", " ", ".+", "OK true"]
["REGEX_FIND", "c\r\u00c9c", "[0-9]{2}\\H|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "I-.i\t \u00e9ab\n", "||(?i:\u2028){0,1}", "OK true"]
["MATCHES", ".sab-\u00df", "[&&[a-m]]", "OK true"]
["REGEX_FIND", "x2\r\n", "(?iu:(\\u00e9?\\t){2,})\\ \\W||", "OK {\"match\":\"\",\"position\":i1,\"groups\":[{}],\"named\":{}}"]
["MATCHES", "12\n", "|(?m:B{2}?[^&&[^a]-]+)[^a-c ]*\u0130*?\\R", "OK true"]
["MATCHES", "AB12s\u0085AB12\u212a\u00e9", "(?m:\\){0,1}B|\u00e9\\$.)+?", "OK true"]
["REGEX_FIND", "c112b\r", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "AB\u0130Bab\r\n", "\\z?\\Z|\\\u00e9", "OK {\"match\":\"\",\"position\":i7,\"groups\":[],\"named\":{}}"]
["MATCHES", "-\u00e9ab\n", "\\^||\\*\\v[b]\\v", "OK true"]
["MATCHES", "\u2028_ -\u0130\u2028", "", "OK true"]
["REGEX_FIND", "\t\u00df12.A", "\\u0041(?s:.(?:|(?<n6>[b]{0,1})\\h))|\\z", "OK {\"match\":\"\",\"position\":i7,\"groups\":[{}],\"named\":{\"n6\":{}}}"]
["MATCHES", "c\u017f", "\\R*|b\\ {2}\\B\\G|\\t??2A{2,}", "OK true"]
["REGEX_FIND", "", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "12\u0085\nabAB", ".{0}|[ bc]?(?-i)B[\\p{Print}]{2}|", "OK true"]
["REGEX_FIND", "AB_\u0130x", "x\\+[ b]|b{2,}sa[ ]|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u00df\u0130", "\\A", "OK true"]
["MATCHES", "II12\r\n", ".{2,}(?iu:){2,}", "OK true"]
["REGEX_FIND", "\rc\u0130.1", "(?U:)\u00df{0,1}?|", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "b.", "", "OK {\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["MATCHES", "\u2028\u2028IiBi2\r\n", "", "OK true"]
["REGEX_FIND", "ci\u013012", "\\D-", "OK {}"]
["REGEX_FIND", "\u212a", "[&&[a-m]].", "OK {}"]
["REGEX_FIND", "AB.", "\t{1,3}?", "OK {}"]
["REGEX_FIND", "\nabcKK1I12A", "\\p{LD}\\Z+?.", "OK {}"]
["MATCHES", "\u0130\t1_xkb \r\n", "(?<n2>\\R.{2}?\\^{2,}.)[sbZ-a]{0}\\p{gc=Lu}|b-\\b\\Qa\\\\E", "OK false"]
["REGEX_FIND", "\u00e9ABc\u0130\u008512ab", "\\Q*a\\E{0}_{2}.?", "OK {}"]
["REGEX_FIND", "\u00c9s-\u0130k\u212ab\u2028\r\n", "\u2028c", "OK {}"]
["REGEX_FIND", "AsKB\u2028\tI", "1[_&&[a-m]]\\R?[^A-Z\u00e0-\u00ffA-Zs]", "OK {}"]
["MATCHES", "\u0085\u0085k-\n", "(?:I\\B{0}){2,}|\\w\\|{1,3}s", "OK false"]
["MATCHES", "2x\n", "\\v[0-9k](?s:\\\\)?\\#", "OK false"]
["REGEX_FIND", "iB.kk\rKB\n", "\t", "OK {}"]
["MATCHES", "i\u2028", "\\Q\\\\R?", "OK false"]
["REGEX_FIND", " aaI2 ABA", ".\\R{0}?\\B\\h", "OK {}"]
["REGEX_FIND", "\t12b12ia", "\u017f?\\(\\vs|1{2,}\\z{2,}\\D{0,1}", "OK {}"]
["REGEX_FIND", "12sc2\u0085\u00df", " ", "OK {}"]
["REGEX_FIND", "\ts\tAB\nc", "\\Q**a\\p{Blank}|\\p{L}\u212a?[cs].", "OK {}"]
["MATCHES", "_\n", "x[AA-Z]\\v", "OK false"]
["REGEX_FIND", "\n\u00df\n kA\n\u0085", "\\Q*\\E{2}[^A\u00e9]+?\\W|[\\p{javaWhitespace}k]{1,3}?1", "OK {}"]
["REGEX_FIND", "B\u2028AB\tAB\n", "s", "OK {}"]
["REGEX_FIND", "2I\u00dfabs\u017fx", ".+?c[\\d\\dA-Z]\\D{2,}", "OK {}"]
["MATCHES", "bBbx2A\u017fa\r", "(?-i)(?d:\\0101\\d(x{2}?))(?iu:)", "OK false"]
["REGEX_FIND", "Iab\u0085Iabc_", ".\\G{2}", "OK {}"]
["REGEX_FIND", "\t\u017fc\u00df\u212a\u00df_", "[A-Za-z]{0}a(?<n2>|){2}?", "OK {}"]
["REGEX_FIND", "\u017fa\r\n", "$\\S", "OK {}"]
["REGEX_FIND", "I.\u212a2\u017fI\u0130", "\\A-*?b{2}?\u0130*", "OK {}"]
["REGEX_FIND", "\nbA\u00e9ab\t_K", "\\.(?x)|A\\(", "OK {}"]
["REGEX_FIND", "\u00e9\u00e9_abc1.", "\\R", "OK {}"]
["REGEX_FIND", "-s\u2028\u2028AB", "\r{1,3}(?i:(?u){1,3}?.\\W)\u0130\\}{2}", "OK {}"]
["MATCHES", "_\r\n", "-{0}\u00e9{2}\\b?.*", "OK false"]
["REGEX_FIND", "ab\r\n", "(?d:\\[{2,}?\\}\u212a|)\\n{2,}", "OK {}"]
["MATCHES", "AB\nabc-\n", ".\\S{2,}?\\QE\\p{LD}{0}|.\\R{0}?(?x)\\z{2}|\\p{XDigit}", "OK false"]
["MATCHES", "\u0085 s\n", "[\\x00-\\x1f&&b\\h]\\-\u0085", "OK false"]
["REGEX_FIND", "\u0130_\u00c9ab", "s", "OK {}"]
["REGEX_FIND", "\n", "(?d:|)[^[abc]\\v]{0}?_", "OK {}"]
["REGEX_FIND", "\r\n", ".{0}k[[a-z]]|[[\\d]_c\\x00-\\x1f]{1,3}?k+\n+\\G*", "OK {}"]
["REGEX_FIND", "_\u00dficK\u00dfi\u00e9\n", "\\\u00e9\\}+.", "OK {}"]
["MATCHES", "css\u00e9\u2028\n", "[\\W1[^a]]{0}?\\h\\Q..*_|\\S{0}\\G", "OK false"]
["REGEX_FIND", "2\u212a\t12", "\u00c9\\Q\\Ec\\A", "OK {}"]
["MATCHES", "\u0130\n", "\\h", "OK false"]
["REGEX_FIND", "\r 1Ax\r\n", "\\R[\\Wk]{2}\u0085[ A-Z\\h]?", "OK {}"]
["REGEX_FIND", "_12", "\\A2", "OK {}"]
["MATCHES", "\u00dfs", "I+[^0-9]{0,1}\u00df\u0130", "OK false"]
["MATCHES", "\u0085\u017fabi_\r\r\n", "\t\\h", "OK false"]
["MATCHES", "xc\u00df\u2028\t", ".[[abc]a-za-c\\V]B|[^[^a]]\n{1,3}_?", "OK false"]
["REGEX_FIND", "  \r", "[ _][^Z-a\\sZ-ab][0-91A]{2,}\\Q.a", "OK {}"]
["MATCHES", "ABb12\n", "[\u00e9\\D]-\\#$?|[^\\wa-z]\\x{41}{0}\\W{2}", "OK false"]
["MATCHES", "\u2028_ABi-B\n", "\\d+(?U:)*?(?s)\\Z{0,1}?", "OK false"]
["REGEX_FIND", "abc\n\u00c9", ".{0}?\\w\r", "OK {}"]
["REGEX_FIND", "c\n12\u00dfa2-", "\\A{2,}(?s:\\H\\h{2}\\G|.\\A)\u0130.*", "OK {}"]
["MATCHES", "\r", "(?U:\\}(?:\\f\u00c9B))[ ][^[abc]-]\\0101", "OK false"]
["REGEX_FIND", "\u00df2", "\\#", "OK {}"]
["MATCHES", "\u0130abc\u00e9_", "s+k{2}\\QE\\|\\R[_]", "OK false"]
["REGEX_FIND", "\r\n", ".{0}B\u0130.", "OK {}"]
["REGEX_FIND", "\t", "\\?", "OK {}"]
["MATCHES", "\u212aa", "[a\\p{sc=Greek}&&[^a]]\\H{1,3}(?U:_\r\\v|\t)", "OK false"]
["REGEX_FIND", "\r\n", "\\p{IsWhite_Space}{0}[^ks]a\\z{2}", "OK {}"]
["MATCHES", "\u00c9", "\\x{41}{1,3}", "OK false"]
["REGEX_FIND", "abc\u00c9\nkabc\n", "\\r+1.{2,}?.", "OK {}"]
["REGEX_FIND", " bb\u0085\u0085\r\u00df", "\\R\\G*1\\-", "OK {}"]
["REGEX_FIND", "AxkAB.", "\\w[A-Z]{2,}?i", "OK {}"]
["MATCHES", ".abk\u00c9\tabciabc", "c*I(?<n3>(?iu:(?s:\\p{IsAlphabetic}[^1]|\\u00e9*B){1,3}|\\w?\\e{1,3}[[\\d]1]|(?<n3>\\x{41}I?)\\cA{1,3}?\\D{0})+\\b)+^{2,}", "ERR MATCHES() invalid regex pattern: c*I(?<n3>(?iu:(?s:\\\\p{IsAlphabetic}[^1]|\\\\u00e9*B){1,3}|\\\\w?\\\\e{1,3}[[\\\\d]1]|(?<n3>\\\\x{41}I?)\\\\cA{1,3}?\\\\D{0})+\\\\b)+^{2,}"]
["REGEX_FIND", "iaba \u0085i\u00c9_", "(?s:)\\V|({0,1}?(?s:\u212a*\\p{Ll}[^\\H \\p{L}a-z](?i:I\u017f\r|(?<n6>(?i)\\d1??\u00e9)\\p{IsAlphabetic}|I[\\p{Lu}\u00e9[abc][abc]]{2}+\\w*?))|\\R*+.\u00e9+", "ERR REGEX_FIND() invalid regex pattern: (?s:)\\\\V|({0,1}?(?s:\u212a*\\\\p{Ll}[^\\\\H \\\\p{L}a-z](?i:I\u017f\\r|(?<n6>(?i)\\\\d1??\u00e9)\\\\p{IsAlphabetic}|I[\\\\p{Lu}\u00e9[abc][abc]]{2}+\\\\w*?))|\\\\R*+.\u00e9+"]
["MATCHES", "K\u00e9-\u00c9", "[-0-9\\p{Digit}]\\p{Foo}K{1,3}", "ERR MATCHES() invalid regex pattern: [-0-9\\\\p{Digit}]\\\\p{Foo}K{1,3}"]
["MATCHES", "\u00c912\u00e9\u00e9\u0085\u0130abcAB", "(?:\\Q1\\p{Zs}*)\\-{0,1}\\R", "ERR MATCHES() invalid regex pattern: (?:\\\\Q1\\\\p{Zs}*)\\\\-{0,1}\\\\R"]
["MATCHES", "abc\u00c9abc1k\r", "[z-a]\\A+\r+.", "ERR MATCHES() invalid regex pattern: [z-a]\\\\A+\\r+."]
["MATCHES", "B", "i{1,3}\\A{2}(*?b", "ERR MATCHES() invalid regex pattern: i{1,3}\\\\A{2}(*?b"]
["MATCHES", "AABk\r", "(?x){1,3}?\\$(?x){2}|\\x{110000}+?B\\D(?d:.\\Z??A+|\\R\\Ra\\G??|.){2,}|[\u00e0-\u00ffskb]", "ERR MATCHES() invalid regex pattern: (?x){1,3}?\\\\$(?x){2}|\\\\x{110000}+?B\\\\D(?d:.\\\\Z??A+|\\\\R\\\\Ra\\\\G??|.){2,}|[\u00e0-\u00ffskb]"]
["REGEX_FIND", "\r", "(?<\n(?u)+", "ERR REGEX_FIND() invalid regex pattern: (?<\\n(?u)+"]
["REGEX_FIND", "12", "|(?iu:.{0}[^\\D]?\\p{IsWhite_Space}{1,3}|(?i:))c{2,}[1\\s]A|a{2,1}.", "ERR REGEX_FIND() invalid regex pattern: |(?iu:.{0}[^\\\\D]?\\\\p{IsWhite_Space}{1,3}|(?i:))c{2,}[1\\\\s]A|a{2,1}."]
["REGEX_FIND", "\r", "\\p{IsAlphabetic}{0}?\u2028|(?z).", "ERR REGEX_FIND() invalid regex pattern: \\\\p{IsAlphabetic}{0}?\u2028|(?z)."]
["REGEX_FIND", "1 a\u0085b", "[a-za&&[a-m]]{2}(?-i:\\B|(?m:|\\p{javaUpperCase}+(?<=a)|)?\\W?|(?d:(?iu:(?s)(?>ab)){2}\\v|\\Z.{0,1}[\\x00-\\x1f]{2,}A)*\u0130{2,}[^_1 ]+(?x:\\y|\\Q{2}$|[s]{0,1}As))?|", "ERR REGEX_FIND() invalid regex pattern: [a-za&&[a-m]]{2}(?-i:\\\\B|(?m:|\\\\p{javaUpperCase}+(?<=a)|)?\\\\W?|(?d:(?iu:(?s)(?>ab)){2}\\\\v|\\\\Z.{0,1}[\\\\x00-\\\\x1f]{2,}A)*\u0130{2,}[^_1 ]+(?x:\\\\y|\\\\Q{2}$|[s]{0,1}As))?|"]
["REGEX_FIND", "\u0085babc\u212ai", "|[^].(?x:(?m:){2,}..||(?U:\\R*(?U:2{0}?)\\z)).", "ERR REGEX_FIND() invalid regex pattern: |[^].(?x:(?m:){2,}..||(?U:\\\\R*(?U:2{0}?)\\\\z))."]
["REGEX_FIND", "ab12 \u0130c", "(?s){1,3}\\u12", "ERR REGEX_FIND() invalid regex pattern: (?s){1,3}\\\\u12"]
["MATCHES", "AB2a2\u212aAB\u0130", "^|\\B*(x\\Q111{2,}|\\D^\t{2}${2,}|\\R)(?x)2|c\n*[0-9\\x00-\\x1fa-z]\n{1,3}", "ERR MATCHES() invalid regex pattern: ^|\\\\B*(x\\\\Q111{2,}|\\\\D^\t{2}${2,}|\\\\R)(?x)2|c\\n*[0-9\\\\x00-\\\\x1fa-z]\\n{1,3}"]
["REGEX_FIND", "\n", "(||.[1Z-a&&b]?\\v{2,}.)+(?:\\?{1,3}(?-i:.\u0130k+|(?-i:\\]|i)?.{0}\u0130) *?){2}(?d:|(?U:[^b\\p{Lu}-]*.-\n|\\x{110000}?(?i)*|){0}\\]\\V{0,1}\\w{2,})", "ERR REGEX_FIND() invalid regex pattern: (||.[1Z-a&&b]?\\\\v{2,}.)+(?:\\\\?{1,3}(?-i:.\u0130k+|(?-i:\\\\]|i)?.{0}\u0130) *?){2}(?d:|(?U:[^b\\\\p{Lu}-]*.-\\n|\\\\x{110000}?(?i)*|){0}\\\\]\\\\V{0,1}\\\\w{2,})"]
["REGEX_FIND", "22s\n", "_{1,3}[[a-z]](?m:\\a+\\cAb||\\Q\u00df\u0085{2,}?1)|(?u)\\^^(?s)|\\{[^\\S\\p{Blank}](?s:[{0}?|\\u12\\x{1F600}|\\f\\p{LD}a{2,})\r{0,1}", "ERR REGEX_FIND() invalid regex pattern: _{1,3}[[a-z]](?m:\\\\a+\\\\cAb||\\\\Q\u00df\u0085{2,}?1)|(?u)\\\\^^(?s)|\\\\{[^\\\\S\\\\p{Blank}](?s:[{0}?|\\\\u12\\\\x{1F600}|\\\\f\\\\p{LD}a{2,})\\r{0,1}"]
["REGEX_FIND", "12ci\t\u00c9.\r\n", "c\\p{IsAlpha}(?-i)*|\\Z$(?d)\\z{0,1}|\\cA{0,1}?(?iu:\\d(?U:){0}$){0}?(?:\\R{0,1}|\u0085\\V*(?s:a+[^A\\D_a-z]A))(?x)", "ERR REGEX_FIND() invalid regex pattern: c\\\\p{IsAlpha}(?-i)*|\\\\Z$(?d)\\\\z{0,1}|\\\\cA{0,1}?(?iu:\\\\d(?U:){0}$){0}?(?:\\\\R{0,1}|\u0085\\\\V*(?s:a+[^A\\\\D_a-z]A))(?x)"]
["REGEX_FIND", "", "\\p{Foo}k+|\\H{2}|\\-{0}+.*", "ERR REGEX_FIND() invalid regex pattern: \\\\p{Foo}k+|\\\\H{2}|\\\\-{0}+.*"]
["MATCHES", "\u212a1\n\tab\u00c9\u00e9", "\\A\\Z\\+{2,}|\\W(?i) {1,3}|(?u)+?\t{0}", "ERR MATCHES() invalid regex pattern: \\\\A\\\\Z\\\\+{2,}|\\\\W(?i) {1,3}|(?u)+?\t{0}"]
["REGEX_FIND", "cab1sx", "\\f{0}\\V|.(?U:\\B-|(?-i:|\\A(?-i)*)\\W.B)(?i:(?x:(?>ab){2}b|(?x){0}c(.(a)\\1{0}a|\\p{Lu}))){0,1}?|\\p{IsLatin}", "ERR REGEX_FIND() invalid regex pattern: \\\\f{0}\\\\V|.(?U:\\\\B-|(?-i:|\\\\A(?-i)*)\\\\W.B)(?i:(?x:(?>ab){2}b|(?x){0}c(.(a)\\\\1{0}a|\\\\p{Lu}))){0,1}?|\\\\p{IsLatin}"]
["REGEX_FIND", "A-\u00c9_\u0130 \n", "A\\x{1F600}|.|(?im)*?\\w+", "ERR REGEX_FIND() invalid regex pattern: A\\\\x{1F600}|.|(?im)*?\\\\w+"]
["REGEX_FIND", "\u212aab\u0130s \r", "\\$\\p{javaWhitespace}(?s:(?i:){2,}\\y{0,1}\\+$){1,3}|B\\W[^\\x00-\\x1f\u00e0-\u00ff_]\\f", "ERR REGEX_FIND() invalid regex pattern: \\\\$\\\\p{javaWhitespace}(?s:(?i:){2,}\\\\y{0,1}\\\\+$){1,3}|B\\\\W[^\\\\x00-\\\\x1f\u00e0-\u00ff_]\\\\f"]
["MATCHES", "_Ii_", "(?U:(?m:[ A]{1,3})\\Z{0}.{0,1}?|_k*|k{2,}?\\G{2,}_\\Q\\Ea\\E)||.\\QE*E\\E", "ERR MATCHES() invalid regex pattern: (?U:(?m:[ A]{1,3})\\\\Z{0}.{0,1}?|_k*|k{2,}?\\\\G{2,}_\\\\Q\\\\Ea\\\\E)||.\\\\QE*E\\\\E"]
["REGEX_FIND", "xkb\nA\u00df\u00df\u00df\r\n", "(?i:(\\B\u0085(?-i:)|(?U)|\n\\Q\\\\2{1,3}?^){1,3}?)\t*?", "ERR REGEX_FIND() invalid regex pattern: (?i:(\\\\B\u0085(?-i:)|(?U)|\\n\\\\Q\\\\\\\\2{1,3}?^){1,3}?)\t*?"]
["REGEX_FIND", "sk1ss \ns", "(?<+\\d[^&&bZ-a_]{2}", "ERR REGEX_FIND() invalid regex pattern: (?<+\\\\d[^&&bZ-a_]{2}"]
["REGEX_FIND", "", "a{2,1}\\z", "ERR REGEX_FIND() invalid regex pattern: a{2,1}\\\\z"]
["MATCHES", "K\u00e9i\u00c9\u00c9b\u2028", "(?i:\u00df\\D2{0,1}(?<n1>\\*)|a?(?z)|.\\RB)[-a-z]|\u00df", "ERR MATCHES() invalid regex pattern: (?i:\u00df\\\\D2{0,1}(?<n1>\\\\*)|a?(?z)|.\\\\RB)[-a-z]|\u00df"]
["MATCHES", "b\nk-\n\u00c9ABb\n", ".\nx{,3}[a-c]{2}|", "ERR MATCHES() invalid regex pattern: .\\nx{,3}[a-c]{2}|"]
["MATCHES", "\u017fab", "[z-a]\u0085", "ERR MATCHES() invalid regex pattern: [z-a]\u0085"]
["REGEX_FIND", ".s.\tKs", "|(?-i)[\\w1](?d:(?x:\\w{0,1}?\\W+[^\\D]{2,}?\\p{L1}){1,3}\\(K|\\t(?m:\u00df\\s\\p{Cntrl}\u00df*?){1,3}?\\QaE|)++", "ERR REGEX_FIND() invalid regex pattern: |(?-i)[\\\\w1](?d:(?x:\\\\w{0,1}?\\\\W+[^\\\\D]{2,}?\\\\p{L1}){1,3}\\\\(K|\\\\t(?m:\u00df\\\\s\\\\p{Cntrl}\u00df*?){1,3}?\\\\QaE|)++"]
["REGEX_FIND", "\u017f\u017f\u2028", "\u212a{2}\\W{1,3}\\S|\\p{gc=Lu}(?i:s*i\\Z|\n{2,}(?x:(?m:.\\e)[aa1a]{0,1}{){2}b)", "ERR REGEX_FIND() invalid regex pattern: \u212a{2}\\\\W{1,3}\\\\S|\\\\p{gc=Lu}(?i:s*i\\\\Z|\\n{2,}(?x:(?m:.\\\\e)[aa1a]{0,1}{){2}b)"]
["MATCHES", "2ABabKac\r\n", "a{[\\V]", "ERR MATCHES() invalid regex pattern: a{[\\\\V]"]
["MATCHES", "\u2028\u00e9Bc\u212a\nI\t\n", "(?m:_*?)\\p{Nd}(?U:\\Q1\\R\u0085|\u0085\u212ab\n{0})*", "ERR MATCHES() invalid regex pattern: (?m:_*?)\\\\p{Nd}(?U:\\\\Q1\\\\R\u0085|\u0085\u212ab\\n{0})*"]
["MATCHES", "B\u212a\u2028s", "\\z\\Q*1\\\\E(?i:B{1,3}(?s:\\R+[^])\u2028||(?:)\\d\\R)\\z{1,3}", "ERR MATCHES() invalid regex pattern: \\\\z\\\\Q*1\\\\\\\\E(?i:B{1,3}(?s:\\\\R+[^])\u2028||(?:)\\\\d\\\\R)\\\\z{1,3}"]
["MATCHES", "\r", "|\\z\\H|\u212a${0,1}[^\u00e0-\u00ff\\Vsc])", "ERR MATCHES() invalid regex pattern: |\\\\z\\\\H|\u212a${0,1}[^\u00e0-\u00ff\\\\Vsc])"]
["MATCHES", "bkB212I", "^{2,}\u017f\\p{Foo}", "ERR MATCHES() invalid regex pattern: ^{2,}\u017f\\\\p{Foo}"]
["REGEX_FIND", "12AB\u00df1A\r", "(?!a)\\ +|(?iu:\\h\\p{}i|.{2,}|)?(?m:)+I", "ERR REGEX_FIND() invalid regex pattern: (?!a)\\\\ +|(?iu:\\\\h\\\\p{}i|.{2,}|)?(?m:)+I"]
["MATCHES", "12\u0130\u212aab\r\n", "(?x:(?x:1(?d).?\\W|\\W){0,1}I.+\\B|.*?B|)(?s)(?d:[a-cbA\\H]{1,3}.{0,1})+(?iu:a{{0}c+)", "ERR MATCHES() invalid regex pattern: (?x:(?x:1(?d).?\\\\W|\\\\W){0,1}I.+\\\\B|.*?B|)(?s)(?d:[a-cbA\\\\H]{1,3}.{0,1})+(?iu:a{{0}c+)"]
["MATCHES", "\u212a\u00df\u212a\u00e9.abc", "a{2,1}[\\hs]{0}|", "ERR MATCHES() invalid regex pattern: a{2,1}[\\\\hs]{0}|"]
["REGEX_FIND", "cxABABI\t", "(?<a.\\D|\\R*.+?.\\r", "ERR REGEX_FIND() invalid regex pattern: (?<a.\\\\D|\\\\R*.+?.\\\\r"]
["REGEX_FIND", "xsBs", "(?im)*\t\t|\\\\\\H\\#2|", "ERR REGEX_FIND() invalid regex pattern: (?im)*\t\t|\\\\\\\\\\\\H\\\\#2|"]
["REGEX_FIND", "\u017f\u2028\r \u00df", "(?-i:I.{1,3}|.?\\k<zz>*){1,3}\\07\\Q\\a\\E{2,}+\\Qa**{0}|[\\p{Digit}Aa][^-a-z[^a]]{2}\\b\u212a*", "ERR REGEX_FIND() invalid regex pattern: (?-i:I.{1,3}|.?\\\\k<zz>*){1,3}\\\\07\\\\Q\\\\a\\\\E{2,}+\\\\Qa**{0}|[\\\\p{Digit}Aa][^-a-z[^a]]{2}\\\\b\u212a*"]
["REGEX_FIND", "\n\rI\u00dfB\n", "\\x41\\B{2,}?[]{2}", "ERR REGEX_FIND() invalid regex pattern: \\\\x41\\\\B{2,}?[]{2}"]
["MATCHES", "B\u2028a_.\u212a\u212a", "\\Z|\\E|", "ERR MATCHES() invalid regex pattern: \\\\Z|\\\\E|"]
["MATCHES", "\u00e9abcAB\u2028\u00e9x", "|\\n\\v?+\\u0041{0,1}\\R|-\\W\\R[\\b]*", "ERR MATCHES() invalid regex pattern: |\\\\n\\\\v?+\\\\u0041{0,1}\\\\R|-\\\\W\\\\R[\\\\b]*"]
["REGEX_FIND", ".\u0130II", ".(?s:\\d{2,}?[\u00e0-\u00ff\\p{javaUpperCase}a\\v]\\Q.*{1,3}|)(?<n7>\\*\t.)\\A{2,}", "ERR REGEX_FIND() invalid regex pattern: .(?s:\\\\d{2,}?[\u00e0-\u00ff\\\\p{javaUpperCase}a\\\\v]\\\\Q.*{1,3}|)(?<n7>\\\\*\t.)\\\\A{2,}"]
["REGEX_FIND", "", "\\v|\\R\\yx\t|", "ERR REGEX_FIND() invalid regex pattern: \\\\v|\\\\R\\\\yx\t|"]
["REGEX_FIND", "k\r_", "(?<n9>{{2}x{2}2)+\u00e9.*+(?x)", "ERR REGEX_FIND() invalid regex pattern: (?<n9>{{2}x{2}2)+\u00e9.*+(?x)"]
["REGEX_FIND", "i.\n", "(?:\\}^{1,3}?\t(?i){1,3}|\\H\\Q)", "ERR REGEX_FIND() invalid regex pattern: (?:\\\\}^{1,3}?\t(?i){1,3}|\\\\H\\\\Q)"]
["MATCHES", "abc11A", "\\v\\R{2,}[]{0}", "ERR MATCHES() invalid regex pattern: \\\\v\\\\R{2,}[]{0}"]
["REGEX_FIND", "b\n", "+[]*?", "ERR REGEX_FIND() invalid regex pattern: +[]*?"]
["REGEX_FIND", " \r\n", "(?:(?z) |)\\V", "ERR REGEX_FIND() invalid regex pattern: (?:(?z) |)\\\\V"]
["REGEX_FIND", "AB\n\u00e9I\u0085abc\u0085\u2028", "|2{2,}.(?s:|\u212a\\H{0,1}$\\ {0,1})*\\w|B(?<n7>|(?m)+|(?m:\\x{41}??\\v\u00e9[^\\p{Graph}\\p{all}\\VA]{0,1})\\G\\Q*\\){0}.", "ERR REGEX_FIND() invalid regex pattern: |2{2,}.(?s:|\u212a\\\\H{0,1}$\\\\ {0,1})*\\\\w|B(?<n7>|(?m)+|(?m:\\\\x{41}??\\\\v\u00e9[^\\\\p{Graph}\\\\p{all}\\\\VA]{0,1})\\\\G\\\\Q*\\\\){0}."]
["REGEX_FIND", "c1", "(?s:\\QaEE\\S.+(?s:[\\x00-\\x1f\\D]|c{2,}1{2,}(?U:||\n{2,}(?U)_)\\#|\\cJ{2}.[^s\\p{javaWhitespace}]{0}\\G)){0,1}(?s:\\^(?<n6>[\\v\u00e9\\H].*\\Q\\+?|)\\z[\\p{IsWhite_Space} ca-z]{0,1})(?-i:_{2,}\\d\\A*?b+)x", "ERR REGEX_FIND() invalid regex pattern: (?s:\\\\QaEE\\\\S.+(?s:[\\\\x00-\\\\x1f\\\\D]|c{2,}1{2,}(?U:||\\n{2,}(?U)_)\\\\#|\\\\cJ{2}.[^s\\\\p{javaWhitespace}]{0}\\\\G)){0,1}(?s:\\\\^(?<n6>[\\\\v\u00e9\\\\H].*\\\\Q\\\\+?|)\\\\z[\\\\p{IsWhite_Space} ca-z]{0,1})(?-i:_{2,}\\\\d\\\\A*?b+)x"]
["MATCHES", "\r", "xa[^\\s]${1,3}|\\u0041{2,}|.\\^(?i:\u2028\\w{2,}(||(?s:\\B{0,1})(?x:\\Rc(?i))\\u00e9\\k<zz>))", "ERR MATCHES() invalid regex pattern: xa[^\\\\s]${1,3}|\\\\u0041{2,}|.\\\\^(?i:\u2028\\\\w{2,}(||(?s:\\\\B{0,1})(?x:\\\\Rc(?i))\\\\u00e9\\\\k<zz>))"]
["MATCHES", " \u212a_\u00c9 K", "K(?<a+?i", "ERR MATCHES() invalid regex pattern: K(?<a+?i"]
["MATCHES", "\u00df1\u0130\u212a\u00c9IiI\r\n", "\r[a-c]{0,1}|\\R.|\u0085{1,3}(?-i:(\r(?x){0})\t\\Q1\\a?)([^\\d\\hZ-a1](?-i:\\^{2,}?|K{0}\\d{0,1}))", "ERR MATCHES() invalid regex pattern: \\r[a-c]{0,1}|\\\\R.|\u0085{1,3}(?-i:(\\r(?x){0})\t\\\\Q1\\\\a?)([^\\\\d\\\\hZ-a1](?-i:\\\\^{2,}?|K{0}\\\\d{0,1}))"]
["REGEX_FIND", "\ti\n", "(?-i:\u00df(?s){2,}(?s)+){2}", "ERR REGEX_FIND() invalid regex pattern: (?-i:\u00df(?s){2,}(?s)+){2}"]
["REGEX_FIND", "AB\u00df--AB\u017f", ".(?x:[^])b", "ERR REGEX_FIND() invalid regex pattern: .(?x:[^])b"]
["MATCHES", "", "|\\h|(?U:\\ \\Q??\\G(?<n7>\t+?(?-i:\\)\\s(?i){0}){0}|\\z){1,3})\\Qa", "ERR MATCHES() invalid regex pattern: |\\\\h|(?U:\\\\ \\\\Q??\\\\G(?<n7>\t+?(?-i:\\\\)\\\\s(?i){0}){0}|\\\\z){1,3})\\\\Qa"]
["MATCHES", "-s\u00e9\u00c9\t\n", "((?iu:[0-9[^a]\\s]+\u212a{2}.{1,3}?|.\\Q |\\Z\\p{Nd}){2,}?\\p{Alpha}\\[{0,1}?\\Q1\\E{2,})\\S{0,1}", "ERR MATCHES() invalid regex pattern: ((?iu:[0-9[^a]\\\\s]+\u212a{2}.{1,3}?|.\\\\Q |\\\\Z\\\\p{Nd}){2,}?\\\\p{Alpha}\\\\[{0,1}?\\\\Q1\\\\E{2,})\\\\S{0,1}"]
["REGEX_FIND", "bB2Iabc\r", "a{2,1}{1,3}+[-\\H\\p{Zs}\\p{javaLowerCase}]??|(?<n3>i).{2,}x[^]{2,}|-\\f.2", "ERR REGEX_FIND() invalid regex pattern: a{2,1}{1,3}+[-\\\\H\\\\p{Zs}\\\\p{javaLowerCase}]??|(?<n3>i).{2,}x[^]{2,}|-\\\\f.2"]
["REGEX_FIND", "\r\r", "\\v\\(\\[|.{2,}[\\b]?", "ERR REGEX_FIND() invalid regex pattern: \\\\v\\\\(\\\\[|.{2,}[\\\\b]?"]
["MATCHES", "I", "a{2,1}{2,}", "ERR MATCHES() invalid regex pattern: a{2,1}{2,}"]
["MATCHES", "a\n\u0085\u00e9\u0085", "(?s)+[\u00e0-\u00ff-\\p{Digit}]{2}?I{0}?.{2}?", "ERR MATCHES() invalid regex pattern: (?s)+[\u00e0-\u00ff-\\\\p{Digit}]{2}?I{0}?.{2}?"]
["REGEX_FIND", "-\u00c92B\u2028a\r", "\\h.\\p{Foo}??1{0}", "ERR REGEX_FIND() invalid regex pattern: \\\\h.\\\\p{Foo}??1{0}"]
["REGEX_FIND", "_\u00e9\u212a\t\u0085", "\\D\\Q\\Es(?m)?", "ERR REGEX_FIND() invalid regex pattern: \\\\D\\\\Q\\\\Es(?m)?"]
["REGEX_FIND", "\n", "\\S\\B{2,}?(?s:(?x)++[^\\p{Lower}-\\s]*(?x)\\w|\\z\\cJ[1\\p{Digit}1]{0}\\z)\u212a{1,3}", "ERR REGEX_FIND() invalid regex pattern: \\\\S\\\\B{2,}?(?s:(?x)++[^\\\\p{Lower}-\\\\s]*(?x)\\\\w|\\\\z\\\\cJ[1\\\\p{Digit}1]{0}\\\\z)\u212a{1,3}"]
["REGEX_FIND", "_\u017f\u00e9\u00e9", "[b-\\x00-\\x1f]|1", "ERR REGEX_FIND() invalid regex pattern: [b-\\\\x00-\\\\x1f]|1"]
["REGEX_FIND", "cs\u0130\u00c9\nK\r", "[\\x00-\\x1fc]{0,1}\\p{javaUpperCase}{0}(?<n5>\u017f\\Z\\R\\a{0,1}?)(?>ab)|\u0085(?<n9>\\Z[z-a]*\n{2}?\u0130*?|(?m)+?(?:)_?[^\\va-z])\u017f+(?U)", "ERR REGEX_FIND() invalid regex pattern: [\\\\x00-\\\\x1fc]{0,1}\\\\p{javaUpperCase}{0}(?<n5>\u017f\\\\Z\\\\R\\\\a{0,1}?)(?>ab)|\u0085(?<n9>\\\\Z[z-a]*\\n{2}?\u0130*?|(?m)+?(?:)_?[^\\\\va-z])\u017f+(?U)"]
["MATCHES", "\r\u00e9aABx-\n", "[^ ]{0,1}.\u0130{0}\\E|[^_[^a]a\u00e0-\u00ff]{1,3}\\S[^ s__](?x:| \\bB |\\h*)|", "ERR MATCHES() invalid regex pattern: [^ ]{0,1}.\u0130{0}\\\\E|[^_[^a]a\u00e0-\u00ff]{1,3}\\\\S[^ s__](?x:| \\\\bB |\\\\h*)|"]
["REGEX_FIND", "ab\nbk", "\\(\u00c9\\R\\Q\\\\E|\\wb{2,}\u00e9|[[abc]Ab&&\\w](?u)?", "ERR REGEX_FIND() invalid regex pattern: \\\\(\u00c9\\\\R\\\\Q\\\\\\\\E|\\\\wb{2,}\u00e9|[[abc]Ab&&\\\\w](?u)?"]
["REGEX_FIND", "B", "$[\\p{ASCII}]||[a-c]?\\)(?P<a>x){2,}", "ERR REGEX_FIND() invalid regex pattern: $[\\\\p{ASCII}]||[a-c]?\\\\)(?P<a>x){2,}"]
["REGEX_FIND", "\rx", "[", "ERR REGEX_FIND() invalid regex pattern: ["]
["REGEX_FIND", "b\u0130\u00df\nab\u00e9B", "\\x41(?i:\\Q1\\.\\p{IsLatin}(){0}?||.{0}(?u){0}\u0085\\V?)(?i:(?-i:K(?U:\\07?[\\WZ-a]{0}?.)){1,3}?)\\a{0}", "ERR REGEX_FIND() invalid regex pattern: \\\\x41(?i:\\\\Q1\\\\.\\\\p{IsLatin}(){0}?||.{0}(?u){0}\u0085\\\\V?)(?i:(?-i:K(?U:\\\\07?[\\\\WZ-a]{0}?.)){1,3}?)\\\\a{0}"]
["MATCHES", "_b", "((?d:K{2,})\u0130(?d:)*|\\(\\D\\[\r|)\\0101{0,1}|\\.|x{,3}[c]{2}?", "ERR MATCHES() invalid regex pattern: ((?d:K{2,})\u0130(?d:)*|\\\\(\\\\D\\\\[\\r|)\\\\0101{0,1}|\\\\.|x{,3}[c]{2}?"]
["REGEX_FIND", "A12\u212a\u0130_\u212aII\n", "$\u017f(?<n9>\n[\u00e9A\\p{Upper}]?(?-i:\\p{gc=Lu}++\u00df?\\x{110000}{2}\\S|\\p{Upper}){1,3}\\w{1,3}|B.{2,}(?-i){0,1}\\cJ{0,1}|\\QaE1\\E*)", "ERR REGEX_FIND() invalid regex pattern: $\u017f(?<n9>\\n[\u00e9A\\\\p{Upper}]?(?-i:\\\\p{gc=Lu}++\u00df?\\\\x{110000}{2}\\\\S|\\\\p{Upper}){1,3}\\\\w{1,3}|B.{2,}(?-i){0,1}\\\\cJ{0,1}|\\\\QaE1\\\\E*)"]
["REGEX_FIND", "I.1\u00dfbs\r\n", "x\\u12{2,}.|", "ERR REGEX_FIND() invalid regex pattern: x\\\\u12{2,}.|"]
["REGEX_FIND", "sabc\u0130c\u017f\u0130.\u0130", "\\s\u0085(?-i)?", "ERR REGEX_FIND() invalid regex pattern: \\\\s\u0085(?-i)?"]
["MATCHES", "KbI", "[z-a]{2,}[A]+(?x:\u00c9|.[^_&&b10-9].)\\QaE\\E{2,}| K|\\H\\A{0,1}\\R*", "ERR MATCHES() invalid regex pattern: [z-a]{2,}[A]+(?x:\u00c9|.[^_&&b10-9].)\\\\QaE\\\\E{2,}| K|\\\\H\\\\A{0,1}\\\\R*"]
["REGEX_FIND", "B_\u017f abcKb", "(?x:|\\07|\\G)\\)\\b+|\\?{0}|(?U:\u0085{0}?\\V{2,}\\Z+\\a)+(?<!b)", "UNSUPPORTED"]
["MATCHES", ".B1AB1\nAb", "\\\\*?(a)\\1", "UNSUPPORTED"]
["REGEX_FIND", "", "|[sa]*\\u00e9?(?<=a)_+|.{1,3}?K{1,3}[-]", "UNSUPPORTED"]
["REGEX_FIND", "_ab", "\\ {0}(?<n8>\\W\\u0041{2,}\\b|\\x41{2,}[\\P{L}k\u00e9\\p{L}](\\Q\\E\\R\\d.|[s\\p{XDigit}]?+\\u00e9\\H[^b\\hk_]*|\\hk\u00c9*?)\\d|\\R){1,3}|(?-i:(?s:)|\\B+__+)|", "UNSUPPORTED"]
["REGEX_FIND", "A\u00c9\u0130K12\u00c9", "|(?<=a)\u0085(?U:\\v{0,1}.\\#|\\p{IsLatin}-\\w\\p{L})", "UNSUPPORTED"]
["REGEX_FIND", "\tbabK.\u2028", "K\\p{IsWhite_Space}{2}|x|.\\A?+", "UNSUPPORTED"]
["REGEX_FIND", "A", "\\D\\r+(?<=a)", "UNSUPPORTED"]
["REGEX_FIND", "\n1212\u00c9B B\r", "[\\V&&[a-m]_1]+(?<!b)aK{1,3}", "UNSUPPORTED"]
["REGEX_FIND", "AK\u0085abc\n", "\\D{2,}\u017f{1,3}|\\-.(?<!b){1,3}", "UNSUPPORTED"]
["MATCHES", "A", "(?i:\\R)B(?s){1,3}c*|$(?s:(?=a)){0,1}x|\\D", "UNSUPPORTED"]
["MATCHES", "\u00e9\u00c9", "\\x{41}{0}\\n{0}+|(?U:(?d:(?:|.|){2}?[&&bb\\x00-\\x1f]\\a)A{0,1}\\z{0}b{2})\\}+", "UNSUPPORTED"]
["REGEX_FIND", "k\u00c9_", "|(?m){0,1}|\\A+\\Z\\B(?<!b)", "UNSUPPORTED"]
["MATCHES", "\u0085A_aa12\u00df", "(?s:(?:)\\p{Print})|\\H(?<!b)?x", "UNSUPPORTED"]
["REGEX_FIND", "\u01302", "(?<!b)a??(?m)\\h", "UNSUPPORTED"]
["REGEX_FIND", "12ks\u00e9122", "\\G?\t(?x:[s\u00e9\u00e9Z-a]?+\\b\u0130)*|", "UNSUPPORTED"]
["MATCHES", "\u2028", "\r+$\\R{2,}\\+{0}+", "UNSUPPORTED"]
["REGEX_FIND", "BabAB_-", "(?i:1\\pL{0,1})|(?!a)+", "UNSUPPORTED"]
["REGEX_FIND", "_\u017f\u212a\t\u00c9", "\u0130++(?i:\\W{0}?[\u00e0-\u00ff]\\(\u0130)||", "UNSUPPORTED"]
["MATCHES", "\t\nx\u0085\n", "|(?iu:(a)\\1\\Z1\\p{Ll}?)*", "UNSUPPORTED"]
["MATCHES", " .", "b\\v\r{1,3}b{2,}+", "UNSUPPORTED"]
["MATCHES", "", "a*+\\u00411{0,1}", "UNSUPPORTED"]
["REGEX_FIND", "I-I\n", "\\Ga*+{2,}\u00c9?", "UNSUPPORTED"]
["REGEX_FIND", "cxAB\u00e9ki", ".++\u0130+\\z{2,} ", "UNSUPPORTED"]
["REGEX_FIND", "", "(?iu:\\Q*E.\\E+\\V{0,1}?\u00e9\\W)+\u212a{2,}(?i:I+\u017f(?!a))\\S++|(?d:1{0,1}(?s)){1,3}a+", "UNSUPPORTED"]
["MATCHES", "K\u212ababc\u0085", "a*+{1,3}[\\V]\\\u00e9", "UNSUPPORTED"]
["MATCHES", "abcAB212A\u0085.", "(?-i:\\D{1,3}B{2,}|\\W\r*\\u00e9{2}?\\S|\\Ds)\\R\n{2,}|\\G(?!a).\\z", "UNSUPPORTED"]
["REGEX_FIND", "babcABabc\n", "\u212a++\\Q|\\RA{2,}\\Qaa|", "UNSUPPORTED"]
["REGEX_FIND", "\r\n", "[a-c\u00e0-\u00ffc]{0}+", "UNSUPPORTED"]
["REGEX_FIND", "1abc\nI", "\\S{0,1}?\\R*(\\N{LATIN SMALL LETTER A}{0,1}\\v*.{1,3})*?\\p{all}", "UNSUPPORTED"]
["REGEX_FIND", "\u0130\u00c9\u0130-abc", "(?:[^\\D[abc]sa-z]|[^ [abc]_]{2}?(?>ab)|(?d)I)??", "UNSUPPORTED"]
["REGEX_FIND_ALL", "ab ab", "ab", "OK [{\"match\":\"ab\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"ab\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "[abc]", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"c\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "A1b2C3", "\\d", "OK [{\"match\":\"1\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"2\",\"position\":i4,\"groups\":[],\"named\":{}},{\"match\":\"3\",\"position\":i6,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "1,2,3x4,", "\\W", "OK [{\"match\":\",\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\",\",\"position\":i4,\"groups\":[],\"named\":{}},{\"match\":\",\",\"position\":i8,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\nb\nc", "[a-z]+", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"c\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "key: value; k2: v2", "\\s+", "OK [{\"match\":\" \",\"position\":i5,\"groups\":[],\"named\":{}},{\"match\":\" \",\"position\":i12,\"groups\":[],\"named\":{}},{\"match\":\" \",\"position\":i16,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", ".*?", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "caf\u00e9 latte", "a+", "OK [{\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i7,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa", "a+?", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "x*?", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "aabb", "a{2,}", "OK [{\"match\":\"aa\",\"position\":i1,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "a{0,1}?", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa", "a|b", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "b|a*", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "caf\u00e9 latte", "aa|a", "OK [{\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i7,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "^", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "\\z", "OK [{\"match\":\"\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "\\B", "OK [{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "", "^$", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "1,2,3x4,", "\\b\\w", "OK [{\"match\":\"1\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"2\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"3\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaaa", "\\B\\w", "OK [{\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "caf\u00e9 latte", "^a*", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "b\\Z", "OK [{\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "x*$", "OK [{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\ud83d\ude00", "(?s).+", "OK [{\"match\":\"\ud83d\ude00\",\"position\":i1,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\n", "(?d)$", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "line1\n\nline3\n", "\\R", "OK [{\"match\":\"\\\\n\",\"position\":i6,\"groups\":[],\"named\":{}},{\"match\":\"\\\\n\",\"position\":i7,\"groups\":[],\"named\":{}},{\"match\":\"\\\\n\",\"position\":i13,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u2028b", "a\\R", "OK [{\"match\":\"a\u2028\",\"position\":i1,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "key: value; k2: v2", "\\h+", "OK [{\"match\":\" \",\"position\":i5,\"groups\":[],\"named\":{}},{\"match\":\" \",\"position\":i12,\"groups\":[],\"named\":{}},{\"match\":\" \",\"position\":i16,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "aabb", "^|b", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u2028b", "a|\\b", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "\\b|.", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"c\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u2028b", "\\Z|.", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "\\w|x*", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "(?:a|)", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "|a", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\n\n", "(?m)$", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\nb\nc", "(?m)^\\w+$", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"c\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "ABC abc", "(?m)c$", "OK [{\"match\":\"c\",\"position\":i7,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\nb\nc", "(?m)\\w$", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"c\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\nb\nc", "(?md)^.", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"c\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "line1\n\nline3\n", "(?m)^\\s*", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\\\\n\",\"position\":i7,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i8,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\n\n", "(?m)^\\R", "OK [{\"match\":\"\\\\n\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\\\\n\",\"position\":i2,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "\\G", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "1,2,3x4,", "\\G\\d,", "OK [{\"match\":\"1,\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"2,\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "a\\G", "OK []"]
["REGEX_FIND_ALL", "abc\u0085", "\\Ga*", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa", "(?:\\G|b)a", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "\\G(?<c>.)", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\"],\"named\":{\"c\":\"a\"}},{\"match\":\"b\",\"position\":i2,\"groups\":[\"b\"],\"named\":{\"c\":\"b\"}},{\"match\":\"c\",\"position\":i3,\"groups\":[\"c\"],\"named\":{\"c\":\"c\"}}]"]
["REGEX_FIND", "abc\u0085", "\\G(?<c>.)", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[\"a\"],\"named\":{\"c\":\"a\"}}"]
["REGEX_FIND_ALL", "abc\u0085", "^\\G", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "1,2,3x4,", "\\G\\d", "OK [{\"match\":\"1\",\"position\":i1,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa", "(?:\\G)?a", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "x\ud840\udc00y \ud83d\ude00", "\\Gx*", "OK [{\"match\":\"x\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\nb\nc", "\\G\\s*(\\w+)", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\"],\"named\":{}},{\"match\":\"\\\\nb\",\"position\":i2,\"groups\":[\"b\"],\"named\":{}},{\"match\":\"\\\\nc\",\"position\":i4,\"groups\":[\"c\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "\u00e1\u00e9 \ud55c\uae00 \u00f1", "\\G.{2}", "OK [{\"match\":\"\u00e1\u00e9\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\" \ud55c\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\uae00 \",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "baaac", "(a)\\G|\\G(b)", "OK [{\"match\":\"b\",\"position\":i1,\"groups\":[{},\"b\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "ab ab", "(a)(b)", "OK [{\"match\":\"ab\",\"position\":i1,\"groups\":[\"a\",\"b\"],\"named\":{}},{\"match\":\"ab\",\"position\":i4,\"groups\":[\"a\",\"b\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "(a)*", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\"],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[{}],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[{}],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "((a)|(b))+", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",\"a\",{}],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[\"b\",{},\"b\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "(a)?(b)?(c)?", "OK [{\"match\":\"abc\",\"position\":i1,\"groups\":[\"a\",\"b\",\"c\"],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[{},{},{}],\"named\":{}},{\"match\":\"\",\"position\":i5,\"groups\":[{},{},{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "(\\w)(\\d)?", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",{}],\"named\":{}},{\"match\":\"b\",\"position\":i2,\"groups\":[\"b\",{}],\"named\":{}},{\"match\":\"c\",\"position\":i3,\"groups\":[\"c\",{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\nb\nc", "(.)(.)?", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",{}],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[\"b\",{}],\"named\":{}},{\"match\":\"c\",\"position\":i5,\"groups\":[\"c\",{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "xyz", "(x)*", "OK [{\"match\":\"x\",\"position\":i1,\"groups\":[\"x\"],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[{}],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[{}],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaaa", "(a){2}", "OK [{\"match\":\"aa\",\"position\":i1,\"groups\":[\"a\"],\"named\":{}},{\"match\":\"aa\",\"position\":i3,\"groups\":[\"a\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa", "(a){1,2}?", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\"],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[\"a\"],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[\"a\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "ab ab", "((a)(b))(c)?", "OK [{\"match\":\"ab\",\"position\":i1,\"groups\":[\"ab\",\"a\",\"b\",{}],\"named\":{}},{\"match\":\"ab\",\"position\":i4,\"groups\":[\"ab\",\"a\",\"b\",{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "b|(a)", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\"],\"named\":{}},{\"match\":\"b\",\"position\":i2,\"groups\":[{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\nb\nc", "(\\d+)|([a-z]+)", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[{},\"a\"],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[{},\"b\"],\"named\":{}},{\"match\":\"c\",\"position\":i5,\"groups\":[{},\"c\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "((\\w)\\s?)", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",\"a\"],\"named\":{}},{\"match\":\"b\",\"position\":i2,\"groups\":[\"b\",\"b\"],\"named\":{}},{\"match\":\"c\",\"position\":i3,\"groups\":[\"c\",\"c\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "(a|b|c)(x|y)?", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",{}],\"named\":{}},{\"match\":\"b\",\"position\":i2,\"groups\":[\"b\",{}],\"named\":{}},{\"match\":\"c\",\"position\":i3,\"groups\":[\"c\",{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\nb\nc", "([a-z]+)(\\d*)", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",\"\"],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[\"b\",\"\"],\"named\":{}},{\"match\":\"c\",\"position\":i5,\"groups\":[\"c\",\"\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "a", "(a)?$", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\"],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa", "(()a)", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",\"\"],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[\"a\",\"\"],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[\"a\",\"\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa", "((a)|(b))", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",\"a\",{}],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[\"a\",\"a\",{}],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[\"a\",\"a\",{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "()", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[\"\"],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[\"\"],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[\"\"],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[\"\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa", "(x?)(a)", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"\",\"a\"],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[\"\",\"a\"],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[\"\",\"a\"],\"named\":{}}]"]
["REGEX_FIND", "abc\u0085", "(?<e>)a", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[\"\"],\"named\":{\"e\":\"\"}}"]
["REGEX_FIND_ALL", "\n\n", "(a?)+", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[\"\"],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[\"\"],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[\"\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "foo.bar(baz)", "(a?)*b", "OK [{\"match\":\"b\",\"position\":i5,\"groups\":[\"\"],\"named\":{}},{\"match\":\"b\",\"position\":i9,\"groups\":[\"\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "()*", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[{}],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[{}],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[{}],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa", "(a?){2}", "OK [{\"match\":\"aa\",\"position\":i1,\"groups\":[\"a\"],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[\"\"],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[\"\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "(?:a?|b)+", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa", "(^)*a", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[{}],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[{}],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "a1 b c3", "(?<first>\\w+) (?<last>\\w+)", "OK [{\"match\":\"a1 b\",\"position\":i1,\"groups\":[\"a1\",\"b\"],\"named\":{\"first\":\"a1\",\"last\":\"b\"}}]"]
["REGEX_FIND", "a1 b c3", "(?<first>\\w+) (?<last>\\w+)", "OK {\"match\":\"a1 b\",\"position\":i1,\"groups\":[\"a1\",\"b\"],\"named\":{\"first\":\"a1\",\"last\":\"b\"}}"]
["REGEX_FIND", "date: 2024-01-15, 2025-02-16", "(?<year>[0-9]{4})-(?<month>[0-9]{2})-([0-9]{2})", "OK {\"match\":\"2024-01-15\",\"position\":i7,\"groups\":[\"2024\",\"01\",\"15\"],\"named\":{\"year\":\"2024\",\"month\":\"01\"}}"]
["REGEX_FIND_ALL", "abc\u0085", "(?<a>a)|(?<b>b)", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",{}],\"named\":{\"a\":\"a\",\"b\":{}}},{\"match\":\"b\",\"position\":i2,\"groups\":[{},\"b\"],\"named\":{\"a\":{},\"b\":\"b\"}}]"]
["REGEX_FIND", "a\u0301b", "(?<a>a)?(b)", "OK {\"match\":\"b\",\"position\":i3,\"groups\":[{},\"b\"],\"named\":{\"a\":{}}}"]
["REGEX_FIND_ALL", "A1b2C3", "(?<n>[0-9]+)", "OK [{\"match\":\"1\",\"position\":i2,\"groups\":[\"1\"],\"named\":{\"n\":\"1\"}},{\"match\":\"2\",\"position\":i4,\"groups\":[\"2\"],\"named\":{\"n\":\"2\"}},{\"match\":\"3\",\"position\":i6,\"groups\":[\"3\"],\"named\":{\"n\":\"3\"}}]"]
["REGEX_FIND", "1,2,3x4,", "(?<n>[0-9]+)", "OK {\"match\":\"1\",\"position\":i1,\"groups\":[\"1\"],\"named\":{\"n\":\"1\"}}"]
["REGEX_FIND", "a\u0301b", "(?<outer>a(?<inner>b)?)", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",{}],\"named\":{\"outer\":\"a\",\"inner\":{}}}"]
["REGEX_FIND_ALL", "ab ab", "(a)(?<n>b)(c)?", "OK [{\"match\":\"ab\",\"position\":i1,\"groups\":[\"a\",\"b\",{}],\"named\":{\"n\":\"b\"}},{\"match\":\"ab\",\"position\":i4,\"groups\":[\"a\",\"b\",{}],\"named\":{\"n\":\"b\"}}]"]
["REGEX_FIND", "date: 2024-01-15, 2025-02-16", "(?<k>\\w+): (?<v>\\w+)", "OK {\"match\":\"date: 2024\",\"position\":i1,\"groups\":[\"date\",\"2024\"],\"named\":{\"k\":\"date\",\"v\":\"2024\"}}"]
["REGEX_FIND_ALL", "abc\u0085", "(?<x>a)|b", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\"],\"named\":{\"x\":\"a\"}},{\"match\":\"b\",\"position\":i2,\"groups\":[{}],\"named\":{\"x\":{}}}]"]
["REGEX_FIND", "abc\u0085", "(?<x>a)|b", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[\"a\"],\"named\":{\"x\":\"a\"}}"]
["REGEX_FIND", "a\u0301b", "(?<z>a)(?<y>b)?(?<x>c)?", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",{},{}],\"named\":{\"z\":\"a\",\"y\":{},\"x\":{}}}"]
["REGEX_FIND", "A1b2C3", "((?<in>a)|b)+", "OK {\"match\":\"b\",\"position\":i3,\"groups\":[\"b\",{}],\"named\":{\"in\":{}}}"]
["REGEX_FIND_ALL", "caf\u00e9 latte", "(?<o>(?<i>a))", "OK [{\"match\":\"a\",\"position\":i2,\"groups\":[\"a\",\"a\"],\"named\":{\"o\":\"a\",\"i\":\"a\"}},{\"match\":\"a\",\"position\":i7,\"groups\":[\"a\",\"a\"],\"named\":{\"o\":\"a\",\"i\":\"a\"}}]"]
["REGEX_FIND", "abc\u0085", "(?<o>(?<i>a))", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",\"a\"],\"named\":{\"o\":\"a\",\"i\":\"a\"}}"]
["REGEX_FIND", "abc\u0085", "(?<l>a*)(?<r>a*)", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",\"\"],\"named\":{\"l\":\"a\",\"r\":\"\"}}"]
["REGEX_FIND", "abc\u0085", "(?<x>)", "OK {\"match\":\"\",\"position\":i1,\"groups\":[\"\"],\"named\":{\"x\":\"\"}}"]
["REGEX_FIND_ALL", "a\u0301b", "(?:(?<q>a)|(?<p>b))+", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",{}],\"named\":{\"q\":\"a\",\"p\":{}}},{\"match\":\"b\",\"position\":i3,\"groups\":[{},\"b\"],\"named\":{\"q\":{},\"p\":\"b\"}}]"]
["REGEX_FIND", "a\u0301b", "(?:(?<q>a)|(?<p>b))+", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[\"a\",{}],\"named\":{\"q\":\"a\",\"p\":{}}}"]
["REGEX_FIND", "x\ud840\udc00y \ud83d\ude00", "(?<n>x)*", "OK {\"match\":\"x\",\"position\":i1,\"groups\":[\"x\"],\"named\":{\"n\":\"x\"}}"]
["REGEX_FIND_ALL", "aaa", "(?<n>x)?a", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[{}],\"named\":{\"n\":{}}},{\"match\":\"a\",\"position\":i2,\"groups\":[{}],\"named\":{\"n\":{}}},{\"match\":\"a\",\"position\":i3,\"groups\":[{}],\"named\":{\"n\":{}}}]"]
["REGEX_FIND", "a\u0301b", "(?i)(?<up>[A-Z]+)", "OK {\"match\":\"a\",\"position\":i1,\"groups\":[\"a\"],\"named\":{\"up\":\"a\"}}"]
["REGEX_FIND_ALL", "ab ab", "(?<first>a)(b)(?<third>c)?", "OK [{\"match\":\"ab\",\"position\":i1,\"groups\":[\"a\",\"b\",{}],\"named\":{\"first\":\"a\",\"third\":{}}},{\"match\":\"ab\",\"position\":i4,\"groups\":[\"a\",\"b\",{}],\"named\":{\"first\":\"a\",\"third\":{}}}]"]
["REGEX_FIND", "\t tab\t", "(?<first>a)(b)(?<third>c)?", "OK {\"match\":\"ab\",\"position\":i4,\"groups\":[\"a\",\"b\",{}],\"named\":{\"first\":\"a\",\"third\":{}}}"]
["REGEX_FIND_ALL", "A1b2C3", "(.*?)(\\d+)", "OK [{\"match\":\"A1\",\"position\":i1,\"groups\":[\"A\",\"1\"],\"named\":{}},{\"match\":\"b2\",\"position\":i3,\"groups\":[\"b\",\"2\"],\"named\":{}},{\"match\":\"C3\",\"position\":i5,\"groups\":[\"C\",\"3\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa", "a{1,3}?", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "\\s*?\\w", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"c\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "A1b2C3", "\\d+?", "OK [{\"match\":\"1\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"2\",\"position\":i4,\"groups\":[],\"named\":{}},{\"match\":\"3\",\"position\":i6,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "A1b2C3", "(\\w*?)(\\d)", "OK [{\"match\":\"A1\",\"position\":i1,\"groups\":[\"A\",\"1\"],\"named\":{}},{\"match\":\"b2\",\"position\":i3,\"groups\":[\"b\",\"2\"],\"named\":{}},{\"match\":\"C3\",\"position\":i5,\"groups\":[\"C\",\"3\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa", "(?i)a", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "ab ab", "(?x) a b ", "OK [{\"match\":\"ab\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"ab\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "ABC abc", "(?i)(abc)", "OK [{\"match\":\"ABC\",\"position\":i1,\"groups\":[\"ABC\"],\"named\":{}},{\"match\":\"abc\",\"position\":i5,\"groups\":[\"abc\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "\u00e1\u00e9 \ud55c\uae00 \u00f1", "(?U)\\b\\w+\\b", "OK [{\"match\":\"\u00e1\u00e9\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\ud55c\uae00\",\"position\":i4,\"groups\":[],\"named\":{}},{\"match\":\"\u00f1\",\"position\":i7,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa", "(?u)a", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "caf\u00e9 latte", "(?s:.)a", "OK [{\"match\":\"ca\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"la\",\"position\":i6,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "1,2,3x4,", "(?U)\\W", "OK [{\"match\":\",\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\",\",\"position\":i4,\"groups\":[],\"named\":{}},{\"match\":\",\",\"position\":i8,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "caf\u00e9 latte", "\u00e9", "OK [{\"match\":\"\u00e9\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\u00e1\u00e9 \ud55c\uae00 \u00f1", "\\p{IsHangul}+", "OK [{\"match\":\"\ud55c\uae00\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\nb\nc", "\\p{Ll}+", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"c\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "\\p{L}", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"c\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\u00e1\u00e9 \ud55c\uae00 \u00f1", "[^\\s]+", "OK [{\"match\":\"\u00e1\u00e9\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\ud55c\uae00\",\"position\":i4,\"groups\":[],\"named\":{}},{\"match\":\"\u00f1\",\"position\":i7,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\u00e1\u00e9 \ud55c\uae00 \u00f1", "\\P{InBasicLatin}+", "OK [{\"match\":\"\u00e1\u00e9\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\ud55c\uae00\",\"position\":i4,\"groups\":[],\"named\":{}},{\"match\":\"\u00f1\",\"position\":i7,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\ud83d\ude00b", "\\p{So}", "OK [{\"match\":\"\ud83d\ude00\",\"position\":i2,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\ud83d\ude00b", "\ud83d\ude00", "OK [{\"match\":\"\ud83d\ude00\",\"position\":i2,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "[^\ud83d\ude00]", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\u0301\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "\\p{M}", "OK [{\"match\":\"\u0301\",\"position\":i2,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "\\Qa.b\\E", "OK []"]
["REGEX_FIND_ALL", "foo.bar(baz)", "\\)", "OK [{\"match\":\")\",\"position\":i12,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa", "\\x61", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\r\nb\r\n", "\\r\\n", "OK [{\"match\":\"\\\\r\\\\n\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\\\\r\\\\n\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "\\Q\\E", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "foo.bar(baz)", "[(]\\w+[)]", "OK [{\"match\":\"(baz)\",\"position\":i8,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\t tab\t", "\\cI", "OK [{\"match\":\"\\\\t\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\\\\t\",\"position\":i6,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "\\e", "OK []"]
["REGEX_FIND_ALL", "abc\u0085", "[$^]", "OK []"]
["REGEX_FIND_ALL", "a\u0301b", "b$", "OK [{\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a", "a\\Z", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "\\r$", "OK []"]
["REGEX_FIND_ALL", "\n\n", "$|\\n", "OK [{\"match\":\"\\\\n\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "\\Z$", "OK [{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a", "(a$)", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[\"a\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "$\\n", "OK []"]
["REGEX_FIND_ALL", "abc\u0085", "\\Z\\n", "OK []"]
["REGEX_FIND_ALL", "", "$\\G", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "\\Z\\z", "OK [{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\u0301b", "$\\b", "OK [{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "(?d)$\\z", "OK [{\"match\":\"\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc\u0085", "$\\s?", "OK [{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "abc", "(", "ERR REGEX_FIND_ALL() invalid regex pattern: ("]
["REGEX_FIND_ALL", "abc", ")", "ERR REGEX_FIND_ALL() invalid regex pattern: )"]
["REGEX_FIND_ALL", "abc", "[a", "ERR REGEX_FIND_ALL() invalid regex pattern: [a"]
["REGEX_FIND_ALL", "abc", "a{2,1}", "ERR REGEX_FIND_ALL() invalid regex pattern: a{2,1}"]
["REGEX_FIND_ALL", "abc", "*a", "ERR REGEX_FIND_ALL() invalid regex pattern: *a"]
["REGEX_FIND_ALL", "abc", "(?<a>x)(?<a>y)", "ERR REGEX_FIND_ALL() invalid regex pattern: (?<a>x)(?<a>y)"]
["REGEX_FIND_ALL", "abc", "(?<1a>x)", "ERR REGEX_FIND_ALL() invalid regex pattern: (?<1a>x)"]
["REGEX_FIND_ALL", "abc", "\\k<n>", "ERR REGEX_FIND_ALL() invalid regex pattern: \\\\k<n>"]
["REGEX_FIND_ALL", "abc", "(?<first_name>a)", "ERR REGEX_FIND_ALL() invalid regex pattern: (?<first_name>a)"]
["REGEX_FIND_ALL", "abc", "a{", "ERR REGEX_FIND_ALL() invalid regex pattern: a{"]
["REGEX_FIND_ALL", "abc", "\\", "ERR REGEX_FIND_ALL() invalid regex pattern: \\\\"]
["REGEX_FIND_ALL", "abc", "(?P<n>a)", "ERR REGEX_FIND_ALL() invalid regex pattern: (?P<n>a)"]
["REGEX_FIND_ALL", "abc", "[z-a]", "ERR REGEX_FIND_ALL() invalid regex pattern: [z-a]"]
["REGEX_FIND_ALL", "abc", "\\p{Foo}", "ERR REGEX_FIND_ALL() invalid regex pattern: \\\\p{Foo}"]
["REGEX_FIND_ALL", "abc", "(?z)", "ERR REGEX_FIND_ALL() invalid regex pattern: (?z)"]
["REGEX_FIND_ALL", "abc", "a**", "ERR REGEX_FIND_ALL() invalid regex pattern: a**"]
["REGEX_FIND_ALL", "abc", "{", "ERR REGEX_FIND_ALL() invalid regex pattern: {"]
["REGEX_FIND_ALL", "abc", "(?<n>a", "ERR REGEX_FIND_ALL() invalid regex pattern: (?<n>a"]
["REGEX_FIND_ALL", "abc", "(?<>a)", "ERR REGEX_FIND_ALL() invalid regex pattern: (?<>a)"]
["REGEX_FIND_ALL", "abc", "(?<n", "ERR REGEX_FIND_ALL() invalid regex pattern: (?<n"]
["REGEX_FIND_ALL", "abc", "(?<n>a)\\k<m>", "ERR REGEX_FIND_ALL() invalid regex pattern: (?<n>a)\\\\k<m>"]
["REGEX_FIND_ALL", "abc", "(?<a>x)|(?<a>y)", "ERR REGEX_FIND_ALL() invalid regex pattern: (?<a>x)|(?<a>y)"]
["REGEX_FIND_ALL", "abc", "a{,2}", "ERR REGEX_FIND_ALL() invalid regex pattern: a{,2}"]
["REGEX_FIND_ALL", "abc", "+", "ERR REGEX_FIND_ALL() invalid regex pattern: +"]
["REGEX_FIND_ALL", "abc", "?", "ERR REGEX_FIND_ALL() invalid regex pattern: ?"]
["REGEX_FIND_ALL", "abc", "(?", "ERR REGEX_FIND_ALL() invalid regex pattern: (?"]
["REGEX_FIND_ALL", "abc", "[]", "ERR REGEX_FIND_ALL() invalid regex pattern: []"]
["REGEX_FIND_ALL", "abc", "\\y", "ERR REGEX_FIND_ALL() invalid regex pattern: \\\\y"]
["REGEX_FIND_ALL", "abc", "a{1,2}{", "ERR REGEX_FIND_ALL() invalid regex pattern: a{1,2}{"]
["REGEX_FIND_ALL", "abc", "(a))", "ERR REGEX_FIND_ALL() invalid regex pattern: (a))"]
["REGEX_FIND_ALL", "abc", "(?<n-m>a)", "ERR REGEX_FIND_ALL() invalid regex pattern: (?<n-m>a)"]
["REGEX_FIND_ALL", "abc", "x{99999999999}", "ERR REGEX_FIND_ALL() invalid regex pattern: x{99999999999}"]
["REGEX_FIND_ALL", "abc", "a(?=b)", "UNSUPPORTED"]
["REGEX_FIND_ALL", "abc", "(?<=a)b", "UNSUPPORTED"]
["REGEX_FIND_ALL", "abc", "(a)\\1", "UNSUPPORTED"]
["REGEX_FIND_ALL", "abc", "(?>a+)b", "UNSUPPORTED"]
["REGEX_FIND_ALL", "abc", "\\w++", "UNSUPPORTED"]
["REGEX_FIND_ALL", "abc", "a*\\Gb", "UNSUPPORTED"]
["REGEX_FIND_ALL", "abc", "(?:\\Ga)*", "UNSUPPORTED"]
["REGEX_FIND_ALL", "abc", "\\X", "UNSUPPORTED"]
["REGEX_FIND", "112aaabaaa", ".*\\d*abaa|.*a*", "OK {\"match\":\"112aaabaa\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND_ALL", "yaxbaab ", ".*.a+?|.*.", "OK [{\"match\":\"yaxbaa\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b \",\"position\":i7,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "xbabya12", "\\b(?:\\w+a{1,2}\\s?|\\w+\\w)", "OK [{\"match\":\"xbabya\",\"position\":i1,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "12abx", ".+?a+\\w+|.+?b*|.+?a*", "OK [{\"match\":\"12abx\",\"position\":i1,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND", "\u00e9\u00e9 aaaaab", "(.+?[ab]a*\\d*|.+?..?)", "OK {\"match\":\"\u00e9\u00e9 aaaaa\",\"position\":i1,\"groups\":[\"\u00e9\u00e9 aaaaa\"],\"named\":{}}"]
["REGEX_FIND_ALL", "ba1a", "[ab]+a+?a*|[ab]+\\da", "OK [{\"match\":\"ba\",\"position\":i1,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND", "1ybaya", "(.+?a+|.+?\\w*?)", "OK {\"match\":\"1yba\",\"position\":i1,\"groups\":[\"1yba\"],\"named\":{}}"]
["REGEX_FIND_ALL", "\u00e9aa\ud83d\ude00\ud83d\ude00b", "a+\\w+|a+\\d\\w+.?|a+.a*", "OK [{\"match\":\"aa\",\"position\":i2,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND", "aaaa12aay", "a+a{1,2}.|a+a?\\s?|a+b[^x]", "OK {\"match\":\"aaaa1\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND_ALL", "xaab1aba", ".*\\d+|.*x[^x]|.*(?:ab)+a?", "OK [{\"match\":\"xaab1\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"aba\",\"position\":i6,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND", "baa 12", "(.*a+\\s?|.*\\d\\d)", "OK {\"match\":\"baa \",\"position\":i1,\"groups\":[\"baa \"],\"named\":{}}"]
["REGEX_FIND", "baab1212y", "[ab]+a{1,2}a{1,2}|[ab]+\\w*?|[ab]+\\w?", "OK {\"match\":\"baa\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND_ALL", "b1212\u00e912b1b", ".*a+?|.*\\s?\\d|.*.?", "OK [{\"match\":\"b1212\u00e912b1\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i11,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i12,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND", "abaa\ud83d\ude00", ".*a\\w?|.*.\\s?\\w|.*\\w*?\\d*", "OK {\"match\":\"abaa\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "1211ab1bba", "\\s*(?:\\w+?[^x][ab]|\\w+?[^x]ba|\\w+?b*)", "OK {\"match\":\"1211a\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "x12\ud83d\ude00 aabaaaaab\u00e9", ".*[ab]|.*\\w?", "OK {\"match\":\"x12\ud83d\ude00 aabaaaaab\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "aybb12aababa ", "a*aa.|a*ab\\w|a*ba\\s?", "OK {\"match\":\"aab\",\"position\":i7,\"groups\":[],\"named\":{}}"]
["REGEX_FIND", "aybab\u00e9", "\\b(?:\\w*a+?|\\w*[^x]a*)", "OK {\"match\":\"ayba\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND_ALL", "xbxa 1212bay12", "y?(?:\\w+a?\\w[ab]|\\w+ba.?|\\w+\\s?\\w+)", "OK [{\"match\":\"xbxa\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"1212ba\",\"position\":i6,\"groups\":[],\"named\":{}},{\"match\":\"y12\",\"position\":i12,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", " aaay121", "(?:\\w+?1|\\w+?\\w\\w)x?", "OK [{\"match\":\"aaay1\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"21\",\"position\":i7,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\u00e9121ba", "\\w+?1|\\w+?\\s?", "OK [{\"match\":\"121\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i5,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i6,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND", "a11ba\u00e9b\ud83d\ude00ababaa", ".+?(?:ab)+\\w*?.|.+?aa.ba|.+?b", "OK {\"match\":\"a11ba\u00e9b\ud83d\ude00ababa\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND_ALL", "baaa1", "\\w+[ab]|\\w+a*|\\w+aa\\w+\\w?", "OK [{\"match\":\"baaa\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"1\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND", "aa1abaaab\ud83d\ude00aa", "(\\w+?aa(?:ab)+|\\w+?\\d+)", "OK {\"match\":\"aa1abaaab\",\"position\":i1,\"groups\":[\"aa1abaaab\"],\"named\":{}}"]
["REGEX_FIND", "aba\u00e9a", ".*(?:ab)+|.*[ab]\\W|.*a{1,2}ba.", "OK {\"match\":\"ab\",\"position\":i1,\"groups\":[],\"named\":{}}"]
["REGEX_FIND_ALL", "x,\uac00\n\na b", "(?m)\\.{2,}?\u00e9|^", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i5,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i6,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "A \ud83d\ude00", "\\S|(^\\.)", "OK [{\"match\":\"A\",\"position\":i1,\"groups\":[{}],\"named\":{}},{\"match\":\"\ud83d\ude00\",\"position\":i3,\"groups\":[{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaaba1a b\u00e9", "b[^\\s](?:.+?(?:c\\S{2,}?1){0,2}.)?a{0,2}", "OK [{\"match\":\"ba1a\",\"position\":i4,\"groups\":[],\"named\":{}},{\"match\":\"b\u00e9\",\"position\":i9,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "b\n\n,\u00e9", "(?i)(?<zz1>\\G)\\bA*|\u00e9|\\G\\db{2,}", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[\"\"],\"named\":{\"zz1\":\"\"}},{\"match\":\"\u00e9\",\"position\":i5,\"groups\":[{}],\"named\":{\"zz1\":{}}}]"]
["REGEX_FIND_ALL", "c,a\ud83d\ude00", "[^\\s]{2}?", "OK [{\"match\":\"c,\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"a\ud83d\ude00\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\u00e9abc\r\n,aa\n\n", "\\B*\\Z", "OK [{\"match\":\"\",\"position\":i11,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i12,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\uac00abc\u00e9ab", "\\B\\W|(?:\u00e9*[^\\s]|\\s|\\G$,)$c*", "OK [{\"match\":\"\uac00\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i7,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\r\n", "A*?", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\r\nxb\u00e9c,\ud83d\ude00", "\\G[^a-z]", "OK [{\"match\":\"\\\\r\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\\\\n\",\"position\":i2,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "ab,\n\nx", "(?m)\\D{2}", "OK [{\"match\":\"ab\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\",\\\\n\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\\\\nx\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", " b", "(?s)b*([^ab]|)", "OK [{\"match\":\" \",\"position\":i1,\"groups\":[\" \"],\"named\":{}},{\"match\":\"b\",\"position\":i2,\"groups\":[\"\"],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[\"\"],\"named\":{}}]"]
["REGEX_FIND_ALL", "ababca1\u00e9aa1", "(?i)(?:b??\\B.+)?\\p{L}+?", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"babca1\u00e9aa\",\"position\":i2,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "b b b", "(?m)\\w", "OK [{\"match\":\"b\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\uac00", "(?:a)1\\n??c|\\G|", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "ac,,", "(?<k1>\\D{2}?|a??\\D)|(1?|c|bc?)\\b|b\\b\\S", "OK [{\"match\":\"ac\",\"position\":i1,\"groups\":[\"ac\",{}],\"named\":{\"k1\":\"ac\"}},{\"match\":\",,\",\"position\":i3,\"groups\":[\",,\",{}],\"named\":{\"k1\":\",,\"}}]"]
["REGEX_FIND_ALL", "aa\u00e9", "a{1}a??|\\s{1,2}c{2}", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "axc", "c|\\S", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"x\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"c\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\u00e9x1aa", "b?[ab]", "OK [{\"match\":\"a\",\"position\":i4,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", " xaa b\n", "a{2,}| ", "OK [{\"match\":\" \",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"aa\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\" \",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "b\u00e9a", "\\W{1,2}|(?:\\G( )(?:){2,}?)c()|a", "OK [{\"match\":\"\u00e9\",\"position\":i2,\"groups\":[{},{}],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[{},{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "a", "[a-c]|c??\\Z", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\u00e9c", "(?m)\\s|\\Sx|\\b", "OK [{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "aaa\n", "x|a|b[^a]{1}?", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "1b", "(\\w{2,})??", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[{}],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[{}],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[{}],\"named\":{}}]"]
["REGEX_FIND_ALL", " aaa a", "xb?|(?:( b{0}?a|ac)|(?<zz1>\\G)^\\b)", "OK [{\"match\":\" a\",\"position\":i1,\"groups\":[\" a\",{}],\"named\":{\"zz1\":{}}},{\"match\":\" a\",\"position\":i5,\"groups\":[\" a\",{}],\"named\":{\"zz1\":{}}}]"]
["REGEX_FIND_ALL", "b\nab", "[a-c](?<g1>\\W*|.{2,}){1,2}", "OK [{\"match\":\"b\\\\n\",\"position\":i1,\"groups\":[\"\"],\"named\":{\"g1\":\"\"}},{\"match\":\"a\",\"position\":i3,\"groups\":[\"\"],\"named\":{\"g1\":\"\"}},{\"match\":\"b\",\"position\":i4,\"groups\":[\"\"],\"named\":{\"g1\":\"\"}}]"]
["REGEX_FIND_ALL", "a \u00e9", "(?i)a|\\S", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\u00e9\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "1 ba\n", "b\\z|\\G[^a]", "OK [{\"match\":\"1\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\" \",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"b\",\"position\":i3,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\u00e9\nbbcxab", "[ab]+", "OK [{\"match\":\"bb\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"ab\",\"position\":i7,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "aabaaxa", "(?:\\S+a?){0,2}", "OK [{\"match\":\"aabaaxa\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i8,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "1\na", "(?:(a??|a{1}aa)?[^a])|a+?", "OK [{\"match\":\"1\",\"position\":i1,\"groups\":[\"\"],\"named\":{}},{\"match\":\"\\\\n\",\"position\":i2,\"groups\":[\"\"],\"named\":{}},{\"match\":\"a\",\"position\":i3,\"groups\":[{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "abb\u00e9aa", "(?:ba{0})*a|\\w |(?<g1>a+)+\\za*", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[{}],\"named\":{\"g1\":{}}},{\"match\":\"a\",\"position\":i5,\"groups\":[{}],\"named\":{\"g1\":{}}},{\"match\":\"a\",\"position\":i6,\"groups\":[{}],\"named\":{\"g1\":{}}}]"]
["REGEX_FIND_ALL", "bcbaa1aa\u00e9", "(?m)a+[ab]+| c{0}c{1}", "OK [{\"match\":\"aa\",\"position\":i4,\"groups\":[],\"named\":{}},{\"match\":\"aa\",\"position\":i7,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "\u00e9a\n", "a?|\\A\\Z", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"a\",\"position\":i2,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "1aca\ud83d\ude00", "\\zx{2}|\\b", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i5,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "x", "(?m)\\w*|\\b", "OK [{\"match\":\"x\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "a\n aa", " +|(?:\\w{0}\\w)?a", "OK [{\"match\":\"a\",\"position\":i1,\"groups\":[],\"named\":{}},{\"match\":\" \",\"position\":i3,\"groups\":[],\"named\":{}},{\"match\":\"aa\",\"position\":i4,\"groups\":[],\"named\":{}}]"]
["REGEX_FIND_ALL", "ab", "|( \\Z)\\W", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[{}],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[{}],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[{}],\"named\":{}}]"]
["REGEX_FIND_ALL", "\nac\ud83d\ude00", "(?i)[a-c](|bb+|\\Wc)+", "OK [{\"match\":\"a\",\"position\":i2,\"groups\":[\"\"],\"named\":{}},{\"match\":\"c\",\"position\":i3,\"groups\":[\"\"],\"named\":{}}]"]
["REGEX_FIND_ALL", " \n", "(?m)((?:b{1,2}) {1,2}?a{1}){0}", "OK [{\"match\":\"\",\"position\":i1,\"groups\":[{}],\"named\":{}},{\"match\":\"\",\"position\":i2,\"groups\":[{}],\"named\":{}},{\"match\":\"\",\"position\":i3,\"groups\":[{}],\"named\":{}}]"]
"###;
