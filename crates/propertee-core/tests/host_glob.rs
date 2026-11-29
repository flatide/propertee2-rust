//! `host::Glob`: the name patterns of `LIST_DIR` / `LIST_DIR_NAMES` (spec v0.27.0), which are
//! Java's `getPathMatcher("glob:" + pattern)` on a Unix file system. Every expectation here is
//! what JDK 25 answered — `sun.nio.fs.Globs.toUnixRegexPattern` and `Pattern.compile` called
//! directly (without flags: the Linux JDK's matcher; with `CANON_EQ`: the macOS JDK's), and the
//! reference jar's `LIST_DIR_NAMES` over a directory of such names on macOS.
//!
//! The JDK was asked through reflection, by a program that reads cases and prints answers;
//! `answers_for_a_case_file` below prints this crate's answers for the same cases.

use propertee_core::host::{Glob, GlobError};

include!("glob/answers.rs");

/// The names of `names` that `pattern` matches without canonical equivalence.
fn matching<'a>(pattern: &str, names: &[&'a str]) -> Vec<&'a str> {
    let glob = Glob::plain(pattern).unwrap_or_else(|e| panic!("{pattern:?}: {e}"));
    names.iter().copied().filter(|name| glob.matches(name)).collect()
}

/// The names of `names` that `pattern` matches with canonical equivalence.
fn equivalent<'a>(pattern: &str, names: &[&'a str]) -> Vec<&'a str> {
    let glob = Glob::canonical(pattern).unwrap_or_else(|e| panic!("{pattern:?}: {e}"));
    names.iter().copied().filter(|name| glob.matches(name)).collect()
}

fn description(pattern: &str) -> String {
    match Glob::plain(pattern) {
        Ok(_) => panic!("{pattern:?} is a glob"),
        Err(e) => e.description().to_string(),
    }
}

/// An answer in the form of the answer tables: one digit a name, or `E: <description>`.
fn answer(glob: Result<Glob, GlobError>, names: &[&str]) -> String {
    match glob {
        Ok(glob) => names.iter().map(|name| if glob.matches(name) { '1' } else { '0' }).collect(),
        Err(e) => format!("E: {}", e.description()),
    }
}

/// The spec's table (LANGUAGE.md, "Listing a directory") and fixture `140_list_dir_pattern`.
#[test]
fn the_patterns_of_the_spec() {
    let names = [".hidden.ice", "[x].ice", "a.ice", "ab.ice", "b.ice", "c.tee", "data.txt", "sub"];
    assert_eq!(matching("*", &names), names); // any run of characters, including none and a leading `.`
    assert_eq!(matching("*.ice", &names), [".hidden.ice", "[x].ice", "a.ice", "ab.ice", "b.ice"]);
    assert_eq!(matching("?.ice", &names), ["a.ice", "b.ice"]); // exactly one character
    assert_eq!(matching("*.{ice,tee}", &names), [".hidden.ice", "[x].ice", "a.ice", "ab.ice", "b.ice", "c.tee"]);
    assert_eq!(matching("[ab]*", &names), ["a.ice", "ab.ice", "b.ice"]);
    assert_eq!(matching("[!.a-c]*", &names), ["[x].ice", "data.txt", "sub"]);
    assert_eq!(matching("\\[x].ice", &names), ["[x].ice"]); // `\` makes the next character literal
    assert_eq!(matching("*.csv", &names), [""; 0]);
    assert_eq!(matching("*.t*", &names), ["c.tee", "data.txt"]);
    assert_eq!(matching("s*", &names), ["sub"]);
    let logs = ["app-2024-03.log", "app-2024-07.txt", "app-2024-13.log", "app-2024-03.csv"];
    assert_eq!(matching("app-2024-0?.{log,txt}", &logs), ["app-2024-03.log", "app-2024-07.txt"]);
    // case-sensitive (Windows aside)
    assert_eq!(matching("A*", &["a.ice", "A.ice"]), ["A.ice"]);
    assert_eq!(description("[a-"), "Missing ']");
    assert_eq!(description("{a"), "Missing '}");
}

/// What `Globs.toUnixRegexPattern` itself refuses.
#[test]
fn the_syntax_errors_of_a_glob() {
    assert_eq!(description("\\"), "No character to escape");
    assert_eq!(description("a\\"), "No character to escape");
    assert_eq!(description("[a/b]"), "Explicit 'name separator' in class");
    assert_eq!(description("[b-a]"), "Invalid range");
    assert_eq!(description("[--a]"), "Invalid range");
    assert_eq!(description("[a-b-c]"), "Invalid range");
    assert_eq!(description("[^-a]"), "Invalid range");
    assert_eq!(description("["), "Missing ']");
    assert_eq!(description("[a"), "Missing ']");
    assert_eq!(description("{a,{b}}"), "Cannot nest groups");
    assert_eq!(description("{"), "Missing '}");
    let e = Glob::plain("{a").unwrap_err();
    assert_eq!((e.to_string().as_str(), e.description()), ("Missing '}", "Missing '}"));
}

/// The glob is rewritten as a regular expression that `java.util.regex` then reads: what the
/// rewrite does not escape means what it means there.
#[test]
fn what_the_expression_means_is_what_pattern_reads() {
    // a `]` right after `[` is a member for `Pattern`, so the class does not end where the glob's did
    for unclosed in ["[]", "[]a]", "[!]", "[!][a]", "[A-\\]", "[A-[]"] {
        assert_eq!(description(unclosed), "Unclosed character class", "{unclosed:?}");
    }
    let names = ["a", "b", "-", "!", "^", "]", "[", "\\", "&", "x", "B", "5", "_", " ", "ab", ""];
    assert_eq!(matching("[a-]", &names), ["a", "-"]);
    assert_eq!(matching("[!-a]", &names), ["b", "!", "^", "]", "[", "\\", "&", "x", "B", "5", "_", " "]);
    assert_eq!(matching("[^a]", &names), ["a", "^"]); // `^` is no negation in a glob
    assert_eq!(matching("[[]", &names), ["["]);
    assert_eq!(matching("[a&&b]", &names), ["a", "b", "&"]);
    // the end of a range is written as it is: a backslash there escapes what follows
    assert_eq!(matching("[A-\\\\d]", &names), ["[", "\\", "B", "5"]); // A-\ and \d
    assert_eq!(matching("[ -\\x41]", &names), ["-", "!", "&", "5", " "]); // space to U+0041
    assert_eq!(matching("[A-\\&&x]", &names), [""; 0]); // A-\ intersected with x
    assert_eq!(matching("[A-\\Q][A-\\E]", &names), ["-", "^", "]", "[", "\\", "&", "B"]); // a quotation
    assert_eq!(description("[ -\\d]"), "Illegal character range");
    assert_eq!(description("[ -\\b]"), "Illegal/unsupported escape sequence");
    assert_eq!(description("[ -\\x4]"), "Illegal hexadecimal escape sequence");
    assert_eq!(description("[ -\\08]"), "Illegal octal escape sequence");
    assert_eq!(matching("[ -\\0101]", &names), ["-", "!", "&", "5", " "]); // octal: space to U+0041 again
    assert_eq!(description("[ -\\u004]"), "Illegal Unicode escape sequence");
    assert_eq!(description("[A-\\\\&&]"), "Bad intersection syntax");
    assert_eq!(description("{[A-\\Q]}[A-\\E]"), "Unclosed group");
    assert_eq!(description("[A-\\Q]{[A-\\E]a}"), "Unmatched closing ')'");
    assert_eq!(description("[\u{1f600}-\u{ffff}]"), "Illegal character range"); // the glob compares UTF-16 units, the class code points
    // groups do not nest, a comma outside one is a comma
    assert_eq!(matching("{,}", &names), [""]);
    assert_eq!(matching("{a,b}{,b}", &names), ["a", "b", "ab"]);
    assert_eq!(matching("a,b", &["a", "b", "a,b"]), ["a,b"]);
    assert_eq!(matching("a}", &["a", "a}"]), ["a}"]);
    assert_eq!(matching("{\\,}", &[",", "", "\\"]), [","]);
}

/// Intersections that a backslash ending a range lets through, with classes nested and chained
/// right of `&&`, as `Pattern` reads them: a class's bits are one set, which every predicate
/// built from the class sees whole. The JDK's answers, the same with canonical equivalence.
#[test]
fn intersections_as_pattern_reads_them() {
    let names = ["a", "b", "x", "B", "C", "&", "[", "\\", "_", "B]", "C]", "[]", "\\]", "x]", "_]", "&]", "a]"];
    for (pattern, kept) in [
        ("[A-\\&&[B]]", &["B]", "[]"][..]),
        ("[A-\\&&[^B]]", &["B]", "[]"]),
        ("[A-\\&&x&&B]", &["B"]),
        ("[A-\\&&[B-Z]x]", &[]),
        ("[A-\\&&A-\\&&x]", &[]),
        ("[A-\\&&[B]&&[C]]", &[]),
        ("[A-\\&&[B[_]]]", &[]),
        ("[A-\\&&[[B]]]", &[]),
    ] {
        assert_eq!(matching(pattern, &names), kept, "{pattern:?}");
        assert_eq!(equivalent(pattern, &names), kept, "{pattern:?}");
    }
    assert_eq!(description("[A-[&&B]"), "Unclosed character class");
}

/// Names with line terminators and characters outside the BMP, without canonical equivalence:
/// `*` and `?` take any code point but `/`; `**` is `.*`, which stops at a line terminator.
#[test]
fn odd_names_without_canonical_equivalence() {
    let names = ["a\nb", "a\r\nb", "a\u{85}b", "a\u{2028}b", "a\u{1f600}b", "a\u{0}b", "a/b", "ab"];
    assert_eq!(matching("a*b", &names), ["a\nb", "a\r\nb", "a\u{85}b", "a\u{2028}b", "a\u{1f600}b", "a\u{0}b", "ab"]);
    assert_eq!(matching("a?b", &names), ["a\nb", "a\u{85}b", "a\u{2028}b", "a\u{1f600}b", "a\u{0}b"]);
    assert_eq!(matching("a??b", &names), ["a\r\nb"]);
    assert_eq!(matching("a**b", &names), ["a\u{1f600}b", "a\u{0}b", "a/b", "ab"]);
    assert_eq!(matching("a[!x]b", &names), ["a\nb", "a\u{85}b", "a\u{2028}b", "a\u{1f600}b", "a\u{0}b"]);
    // the rewrite compares UTF-16 units: no range can start at a character outside the BMP
    assert_eq!(description("[\u{1f600}-\u{1f64f}]"), "Invalid range");
    assert_eq!(matching("[a-\u{1f600}]", &["a", "\u{e9}", "\u{1f600}", "\u{1f602}", "A"]), ["a", "\u{e9}", "\u{1f600}"]);
    // a name is matched whole: nothing is left for `$` before a final line terminator
    assert_eq!(matching("a", &["a", "a\n", "a\r\n"]), ["a"]);
    assert_eq!(matching("a\n", &["a", "a\n"]), ["a\n"]);
    // a NUL in the pattern is a character, except where the rewrite reads the end of the pattern
    assert_eq!(matching("a\0b", &names), ["a\u{0}b"]);
    assert_eq!(description("[a-\0b]"), "Missing ']");
}

/// The patterns that Java accepts and this crate does not (documented in `host::glob`): the
/// Unicode character names and properties are not here, so each is reported unknown.
const NOT_KNOWN_HERE: &[(&str, &str)] = &[
    ("[ -\\N{LATIN SMALL LETTER A}]", "Unknown character name [LATIN SMALL LETTER A]"),
    ("[A-\\\\N{DIGIT ONE}]", "Unknown character name [DIGIT ONE]"),
    ("[A-\\\\p{Lu}]", "Unknown character property name {Lu}"),
    ("[A-\\\\pL]", "Unknown character property name {L}"),
    ("[A-\\\\p{sc=Latin}]", "Unknown Unicode property {name=<sc>, value=<Latin>}"),
    ("[A-\\\\P{IsAlphabetic}]", "Unknown character property name {IsAlphabetic}"),
];

/// More than 430 patterns, the JDK's answers for each over 111 names (`glob/answers.rs`): compiled
/// without flags, and with `CANON_EQ`.
#[test]
fn the_jdks_answers() {
    assert!(ANSWERS.len() >= 430 && NAMES.len() == 111);
    let mut deviations = 0;
    for (pattern, plain, canonical) in ANSWERS {
        let canonical = if *canonical == "=" { plain } else { canonical };
        let got = (answer(Glob::plain(pattern), NAMES), answer(Glob::canonical(pattern), NAMES));
        if let Some((_, unknown)) = NOT_KNOWN_HERE.iter().find(|(p, _)| p == pattern) {
            assert!(!plain.starts_with("E: ") && !canonical.starts_with("E: "), "{pattern:?}: the JDK knows it");
            assert_eq!(got, (format!("E: {unknown}"), format!("E: {unknown}")), "{pattern:?}");
            deviations += 1;
        } else if *canonical == "X: java.lang.OutOfMemoryError: Pattern too complex" {
            // Java gives up with an Error that ends the run; here it is a syntax error
            assert_eq!(got, (plain.to_string(), "E: Pattern too complex".to_string()), "{pattern:?}");
            deviations += 1;
        } else {
            assert_eq!(got, (plain.to_string(), canonical.to_string()), "{pattern:?}");
        }
    }
    assert_eq!(deviations, NOT_KNOWN_HERE.len() + 1);
}

/// The macOS JDK compiles the expression with `CANON_EQ`: a literal matches every canonical
/// form of itself, and `?`, `*` and `[…]` take a grapheme cluster by its composed form.
#[test]
fn canonical_equivalence() {
    let composed = "\u{d55c}\u{ae00}.txt"; // 한글, as typed
    let jamo = "\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}.txt"; // 한글, as Finder stores it
    let names = [composed, jamo, "\u{e9}.txt", "e\u{301}.txt", "x\u{301}.txt", "\u{1f44d}\u{1f3fd}.txt", "a\r\nb.txt", "plain.txt"];
    assert_eq!(equivalent("\u{d55c}*", &names), [composed, jamo]);
    assert_eq!(matching("\u{d55c}*", &names), [composed]);
    assert_eq!(equivalent("\u{1112}\u{1161}\u{11ab}*", &names), [composed, jamo]);
    assert_eq!(equivalent("??.txt", &names), [composed, jamo]); // two syllables, composed or not
    assert_eq!(matching("??.txt", &names), [composed, "e\u{301}.txt", "x\u{301}.txt", "\u{1f44d}\u{1f3fd}.txt"]);
    assert_eq!(equivalent("\u{e9}*", &names), ["\u{e9}.txt", "e\u{301}.txt"]);
    assert_eq!(equivalent("e\u{301}.*", &names), ["\u{e9}.txt", "e\u{301}.txt"]);
    assert_eq!(equivalent("?.txt", &names), ["\u{e9}.txt", "e\u{301}.txt"]);
    assert_eq!(equivalent("[\u{e9}]*", &names), ["\u{e9}.txt", "e\u{301}.txt"]);
    assert_eq!(equivalent("[!a-z]*", &names), [composed, jamo, "\u{e9}.txt", "e\u{301}.txt"]);
    // a cluster with no composed form of one character matches no class: `x` + U+0301, an emoji
    // with a skin tone, `\r\n` — so `*` does not get past it
    assert_eq!(equivalent("*.txt", &names), [composed, jamo, "\u{e9}.txt", "e\u{301}.txt", "plain.txt"]);
    assert_eq!(matching("*.txt", &names), names);
    assert_eq!(equivalent("x*", &names), ["x\u{301}.txt"]); // the literal `x`, then the mark alone
    assert_eq!(equivalent("a*", &names), [""; 0]);
    // `**` is `.*`, which is no class (and stops at a line terminator, in both matchers)
    assert_eq!(equivalent("**.txt", &names), [composed, jamo, "\u{e9}.txt", "e\u{301}.txt", "x\u{301}.txt", "\u{1f44d}\u{1f3fd}.txt", "plain.txt"]);
    assert_eq!(equivalent("\u{1f44d}*", &names), ["\u{1f44d}\u{1f3fd}.txt"]);
    assert_eq!(equivalent("a?b.txt", &names), [""; 0]);
    assert_eq!(matching("a??b.txt", &names), ["a\r\nb.txt"]);
    assert_eq!(equivalent("a??b.txt", &names), [""; 0]);
}

/// Java finds the classes of the expression by counting brackets before it parses it, and
/// writes the forms of a cluster into the expression as they are. Both show.
#[test]
fn the_rewrite_for_canonical_equivalence_shows() {
    let names = ["\u{e9}", "e\u{301}", "e", "\u{301}", "(", ")", "?", ":", "|", "\\", "x"];
    // a class of é and a backslash — but the count takes `\\]` for an escaped bracket, the class
    // is rewritten as if it were outside one, and the group `(?:é|é)` is in it
    assert_eq!(equivalent("[\u{e9}\\]", &names), ["\u{e9}", "e\u{301}", "e", "\u{301}", "(", ")", "?", ":", "|", "\\"]);
    assert_eq!(matching("[\u{e9}\\]", &names), ["\u{e9}", "\\"]);
    assert_eq!(equivalent("[\\\u{e9}]", &names), ["\u{e9}", "e\u{301}", "\\"]);
    // the `:` of a group's `(?:` is the base of a combining mark right after it
    let unknown = |pattern: &str| Glob::canonical(pattern).unwrap_err().description().to_string();
    assert_eq!(unknown("{\u{301},b}"), "Unknown inline modifier");
    assert_eq!(unknown("{a,\u{301}}"), "Unknown inline modifier");
    assert_eq!(matching("{a,\u{301}}", &["a", "\u{301}", "b"]), ["a", "\u{301}"]);
    // every order of the marks, with every composition
    let marks = ["a\u{301}\u{323}", "a\u{323}\u{301}", "\u{1ea1}\u{301}", "\u{e1}\u{323}", "a\u{301}", "\u{1ea1}"];
    assert_eq!(equivalent("a\u{301}\u{323}", &marks), ["a\u{301}\u{323}", "a\u{323}\u{301}", "\u{1ea1}\u{301}", "\u{e1}\u{323}"]);
    assert_eq!(equivalent("\u{1ea1}\u{301}", &marks), ["a\u{301}\u{323}", "a\u{323}\u{301}", "\u{1ea1}\u{301}", "\u{e1}\u{323}"]);
    // documented deviation: Java ends the run with OutOfMemoryError("Pattern too complex")
    assert_eq!(unknown(&format!("a{}", "\u{301}".repeat(13))), "Pattern too complex");
    assert!(Glob::canonical(&format!("a{}", "\u{301}".repeat(12))).is_ok());
}

/// `Glob::new` is the matcher of the platform's JDK.
#[test]
fn the_platforms_matcher() {
    let nfd = "e\u{301}";
    assert_eq!(Glob::new("\u{e9}").unwrap().matches(nfd), cfg!(target_os = "macos"));
    assert!(Glob::new("*").unwrap().matches("anything"));
}

/// Classes and groups nest without a limit of their own. Java's limit is its stack, and its
/// description of reaching it is `Stack overflow during pattern compilation` (documented
/// deviation; the jar's answers are in the comments). A class nested in a glob's class is never
/// closed, so such a pattern is an error either way; groups can be closed.
#[test]
fn nesting_has_no_limit() {
    // the jar: `Unclosed character class` for 3,000, its stack ended for 5,000
    for rounds in [20, 150, 3_000, 5_000] {
        assert_eq!(description(&"[A-[]".repeat(rounds)), "Unclosed character class", "{rounds}");
    }
    // a quotation hides the end of a group: every round leaves two groups open (the jar:
    // `Unclosed group` for 1,200, its stack ended for 1,500)
    assert_eq!(description(&"{[A-\\Q]}[A-\\E]".repeat(150)), "Unclosed group");
    assert_eq!(description(&"{[A-\\Q]}[A-\\E]".repeat(20_000)), "Unclosed group");
    // … which the hidden start of another group's end closes (the jar: the same for 1,000; for
    // 1,500 its stack ends, and in the second compile: the run ends)
    for rounds in [1_000, 1_500] {
        let nested = format!("{}x{}", "{[A-\\Q]}[A-\\E]".repeat(rounds), "[A-\\Q]{[A-\\E]}".repeat(rounds));
        assert!(Glob::plain(&nested).is_ok());
    }
}

/// Matching is not recursive and does not try a state twice: neither a long pattern nor one
/// that Java's backtracking takes exponential time for is a problem.
#[test]
fn long_and_backtracking_patterns() {
    let stars = Glob::plain(&"*a".repeat(40)).unwrap();
    assert!(stars.matches(&"a".repeat(200)));
    assert!(!stars.matches(&format!("{}b", "a".repeat(200))));
    let long = Glob::plain(&"?*".repeat(50_000)).unwrap();
    assert!(!long.matches("short"));
    assert!(Glob::plain(&"*".repeat(100_000)).unwrap().matches("name"));
    let groups = Glob::plain(&"{a,aa,}".repeat(30)).unwrap();
    assert!(groups.matches(&"a".repeat(40)));
    assert!(!groups.matches(&"a".repeat(61)));
}

/// The answers of this crate's matcher for a file of cases, for comparing with the JDK's.
///
/// ```text
/// PROPERTEE_GLOB_CASES=cases PROPERTEE_GLOB_OUT=answers [PROPERTEE_GLOB_FLAVOR=plain|canonical] \
///   cargo test -p propertee-core --test host_glob -- --ignored answers_for_a_case_file
/// ```
///
/// A case is a line of tab-separated fields, each the hex of UTF-8 bytes: the glob, then names.
/// Its answer is `M\t0110…` (one digit a name) or `E\t<hex of the error's description>`.
#[test]
#[ignore = "differential helper: writes the matcher's answers for PROPERTEE_GLOB_CASES"]
fn answers_for_a_case_file() {
    let (Ok(cases), Ok(out)) = (std::env::var("PROPERTEE_GLOB_CASES"), std::env::var("PROPERTEE_GLOB_OUT")) else {
        eprintln!("PROPERTEE_GLOB_CASES / PROPERTEE_GLOB_OUT not set; nothing to do");
        return;
    };
    let flavor = std::env::var("PROPERTEE_GLOB_FLAVOR").unwrap_or_default();
    let unhex = |field: &str| -> String {
        let bytes: Vec<u8> = (0..field.len() / 2).map(|i| u8::from_str_radix(&field[2 * i..2 * i + 2], 16).expect("hex")).collect();
        String::from_utf8(bytes).expect("UTF-8")
    };
    let hex = |text: &str| -> String { text.bytes().map(|b| format!("{b:02x}")).collect() };
    let mut answers = String::new();
    for line in std::fs::read_to_string(&cases).expect("read the cases").lines() {
        let mut fields = line.split('\t');
        let pattern = unhex(fields.next().unwrap_or_default());
        let glob = match flavor.as_str() {
            "plain" => Glob::plain(&pattern),
            "canonical" => Glob::canonical(&pattern),
            _ => Glob::new(&pattern),
        };
        match glob {
            Ok(glob) => {
                answers.push_str("M\t");
                answers.extend(fields.map(|name| if glob.matches(&unhex(name)) { '1' } else { '0' }));
            }
            Err(e) => {
                answers.push_str("E\t");
                answers.push_str(&hex(e.description()));
            }
        }
        answers.push('\n');
    }
    std::fs::write(&out, answers).expect("write the answers");
}
