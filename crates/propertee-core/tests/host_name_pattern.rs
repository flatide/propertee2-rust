//! Java `host/NamePatternTest`: the `LIST_DIR` / `LIST_DIR_NAMES` name pattern (spec v0.42.0),
//! several globs in one, any of which may match.

use propertee_core::host::NamePattern;

fn split(pattern: &str) -> Vec<String> {
    NamePattern::split(pattern)
}

#[test]
fn a_pattern_without_a_separator_is_left_as_it_is() {
    for one in ["*.txt", " a b ", "*.{png,jpg}", "[,;]", "a\\,b", "a\\;b", "\\", "{a,b", "[a-,b", ""] {
        assert_eq!(split(one), [one], "{one:?}");
    }
}

#[test]
fn a_comma_or_a_semicolon_separates_patterns() {
    assert_eq!(split("*.txt,*.png"), ["*.txt", "*.png"]);
    assert_eq!(split("*.txt;*.png,*.jpg"), ["*.txt", "*.png", "*.jpg"]);
    assert_eq!(split("a}b,c"), ["a}b", "c"]);
}

#[test]
fn spaces_next_to_a_separator_belong_to_neither_pattern() {
    assert_eq!(split("a , b ;  c"), ["a", "b", "c"]);
    // the ends of the whole pattern are not next to a separator
    assert_eq!(split(" a , b "), [" a", "b "]);
    assert_eq!(split("a b, c d"), ["a b", "c d"]);
    // an escaped space is a character of the name
    assert_eq!(split("a\\  , \\ b"), ["a\\ ", "\\ b"]);
    // only the space: a tab or a no-break space next to a separator stays
    assert_eq!(split("a\t,\u{a0}b"), ["a\t", "\u{a0}b"]);
}

#[test]
fn nothing_separates_inside_braces_or_a_set_or_after_a_backslash() {
    assert_eq!(split("{a,b},{c;d};e"), ["{a,b}", "{c;d}", "e"]);
    assert_eq!(split("{a , b} ,c"), ["{a , b}", "c"]);
    assert_eq!(split("[,;],x"), ["[,;]", "x"]);
    // in a set a backslash is a character, so the set ends at the bracket after it
    assert_eq!(split("[\\],x"), ["[\\]", "x"]);
    assert_eq!(split("a\\,b;c\\;d"), ["a\\,b", "c\\;d"]);
    // an escaped backslash, then a separator
    assert_eq!(split("a\\\\,b"), ["a\\\\", "b"]);
    // braces do not nest: the first `}` ends them
    assert_eq!(split("{a,{b,c},d}"), ["{a,{b,c}", "d}"]);
    // a set inside braces, and characters outside the BMP
    assert_eq!(split("{[,],x}; \u{1f600},\u{d55c}"), ["{[,],x}", "\u{1f600}", "\u{d55c}"]);
}

#[test]
fn a_pattern_left_empty_comes_back_empty() {
    assert_eq!(split("a,,b"), ["a", "", "b"]);
    assert_eq!(split("a,"), ["a", ""]);
    assert_eq!(split(";a"), ["", "a"]);
    assert_eq!(split(" , "), ["", ""]);
    assert_eq!(split("a, ,b"), ["a", "", "b"]);
}

#[test]
fn a_name_matches_when_any_one_pattern_matches() {
    let images = NamePattern::new("*.png, *.{jpg,jpeg}; icon.*").unwrap();
    for name in ["a.png", ".png", "b.jpg", "c.jpeg", "icon.svg"] {
        assert!(images.matches(name), "{name}");
    }
    for name in ["a.txt", "b.jpg ", "icon", "a.png.bak"] {
        assert!(!images.matches(name), "{name}");
    }
    assert!(NamePattern::new("a\\,b.txt").unwrap().matches("a,b.txt"));
    assert!(!NamePattern::new("a,b.txt").unwrap().matches("a,b.txt"));
    assert!(NamePattern::new("a,b.txt").unwrap().matches("b.txt"));
}

#[test]
fn a_pattern_that_is_not_well_formed_is_refused() {
    assert_eq!(NamePattern::new("*.txt,[a-").unwrap_err().description(), "Missing ']");
    assert_eq!(NamePattern::new("{a,b;*.txt").unwrap_err().description(), "Missing '}");
}
