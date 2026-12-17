//! ENV/file builtins and FILE_LINES at the builtin level: Java `host/FileIoErrorTest` (both
//! tests), the builtin calls of fixtures 85/124/125/138 with their expected values, the
//! FILE_LINES parts of `interp/FileLinesTest` that live in the catalog (the per-run rewrite
//! counters, errors at the call, limits), and the exact read order Java's `LazyLines` methods
//! impose on each builtin (checked against the reference jar with a 100-byte whole-use limit).
//! The platform is the test `FsPlatform` over `std::fs` (DefaultPlatform belongs to another module).

#[path = "builtins_support.rs"]
mod support;

use propertee_core::builtin::{Builtins, BuiltinsConfig};
use propertee_core::task::UnsupportedTaskRunner;
use propertee_core::value::Value;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use support::*;

fn with_limits(platform: Arc<FsPlatform>, load_limit: u64, max_line: usize) -> Builtins {
    Builtins::standard(BuiltinsConfig {
        platform,
        task_runner: Arc::new(UnsupportedTaskRunner),
        clock: Arc::new(FakeClock::new(0, 0)),
        run_id: None,
        file_lines_load_limit: load_limit,
        file_lines_max_line: max_line,
        abort: None,
    })
}

/// A file whose modification time is safely in the past, so a later write is a visible change.
fn file(dir: &TempDir, name: &str, content: &[u8]) -> String {
    let p = dir.path(name);
    std::fs::write(&p, content).unwrap();
    let past = std::time::SystemTime::now() - std::time::Duration::from_secs(5);
    std::fs::File::options().write(true).open(&p).unwrap().set_modified(past).unwrap();
    p
}

fn cannot_read(p: &str, reason: &str) -> String {
    format!("FILE_LINES() cannot read '{p}': {reason}")
}

// ---- FileIoErrorTest ------------------------------------------------------------------------------

/// Once a leaked exception, then an error Result with the JDK's `Input length = 1`; since spec
/// v0.43.0 the Result names the line, from READ_LINES, READ_FILE and READ_JSON_FILE alike.
#[test]
fn read_lines_on_malformed_utf8_returns_error_result() {
    let dir = TempDir::new("utf8");
    // 0xC3 starts a 2-byte UTF-8 sequence but 0x28 is not a valid continuation byte
    let bad = file(&dir, "bad.bin", &[b'o', b'k', b'\n', 0xc3, 0x28]);
    let b = builtins();
    let error = |name: &str| format!(r#"R{{"status":"error","ok":false,"value":"{name}() cannot read '{bad}': line 2 is not valid UTF-8"}}"#);
    assert_eq!(show(&call(&b, "READ_LINES", vec![s(&bad)])), error("READ_LINES"));
    assert_eq!(show(&call(&b, "READ_FILE", vec![s(&bad)])), error("READ_FILE"));
    assert_eq!(show(&call(&b, "READ_JSON_FILE", vec![s(&bad)])), error("READ_JSON_FILE"));
    assert_eq!(show(&call(&b, "READ_LINES", vec![s(&bad), int(1), int(1)])), r#"R{"status":"done","ok":true,"value":["ok"]}"#);
}

#[test]
fn read_json_file_errors_and_bom_handling() {
    let dir = TempDir::new("readjson");
    let b = builtins();
    // a leading UTF-8 BOM is ignored — RFC 8259 permits it
    let bom = file(&dir, "bom.json", "\u{feff}{\"k\": 7}".as_bytes());
    assert_eq!(show(&call(&b, "READ_JSON_FILE", vec![s(&bom)])), r#"R{"status":"done","ok":true,"value":{"k":7}}"#);
    // missing file: an error Result whose value is the read failure's message (contains the path)
    let missing = dir.path("nope.json");
    let res = call(&b, "READ_JSON_FILE", vec![s(&missing)]);
    let o = res.as_object().unwrap();
    assert_eq!(show(&o.get("ok").unwrap()), "false");
    assert!(o.get("value").unwrap().as_str().unwrap().contains("nope.json"));
    // invalid JSON: the parser's message, as JSON_PARSE would report it
    let broken = file(&dir, "broken.json", br#"{"a": }"#);
    let res = call(&b, "READ_JSON_FILE", vec![s(&broken)]);
    assert_eq!(show(&res), r#"R{"status":"error","ok":false,"value":"Invalid JSON: invalid number at position 6"}"#);
}

// ---- the file builtins (85_file_io, 124_read_json_file, 125_read_file_write_json) ----------------

fn ok_of(v: &Value) -> bool {
    v.as_object().and_then(|o| o.get("ok")).and_then(|v| v.as_bool()).unwrap()
}

fn value_of(v: &Value) -> Value {
    v.as_object().unwrap().get("value").unwrap().clone()
}

#[test]
fn file_io_sequence_of_fixture_85() {
    let dir = TempDir::new("85");
    let b = builtins();
    let t = |n: &str| s(&dir.path(n));
    assert_eq!(show(&call(&b, "MKDIR", vec![t("sub1/sub2")])), r#"R{"status":"done","ok":true,"value":{}}"#);
    assert_eq!(show(&call(&b, "MKDIR", vec![t("sub1/sub2")])), r#"R{"status":"done","ok":true,"value":{}}"#); // no error if present
    assert_eq!(show(&call(&b, "FILE_EXISTS", vec![t("sub1/sub2")])), "true");
    assert_eq!(show(&call(&b, "FILE_EXISTS", vec![t("nonexistent")])), "false");
    assert!(ok_of(&call(&b, "WRITE_FILE", vec![t("test.txt"), s("line1\nline2\nline3\n")])));
    let all = call(&b, "READ_LINES", vec![t("test.txt")]);
    assert_eq!(show(&all), r#"R{"status":"done","ok":true,"value":["line1","line2","line3"]}"#);
    assert_eq!(show(&value_of(&call(&b, "READ_LINES", vec![t("test.txt"), int(2), int(1)]))), r#"["line2"]"#);
    assert_eq!(show(&value_of(&call(&b, "READ_LINES", vec![t("test.txt"), int(2)]))), r#"["line2","line3"]"#);
    assert_eq!(show(&value_of(&call(&b, "READ_LINES", vec![t("test.txt"), int(9)]))), "[]");
    assert_eq!(show(&value_of(&call(&b, "READ_LINES", vec![t("test.txt"), dec(2.0), dec(1e300)]))), r#"["line2","line3"]"#);
    // bounds: whole positive numbers only (error Results, not runtime errors)
    let start_err = r#"R{"status":"error","ok":false,"value":"READ_LINES start must be a positive integer"}"#;
    let count_err = r#"R{"status":"error","ok":false,"value":"READ_LINES count must be a positive integer"}"#;
    assert_eq!(show(&call(&b, "READ_LINES", vec![t("test.txt"), dec(1.9), int(2)])), start_err);
    assert_eq!(show(&call(&b, "READ_LINES", vec![t("test.txt"), int(0)])), start_err);
    assert_eq!(show(&call(&b, "READ_LINES", vec![t("test.txt"), s("1"), int(2)])), start_err);
    // a string in the last place is the encoding (spec v0.43.0)
    let unsupported = r#"R{"status":"error","ok":false,"value":"READ_LINES() unsupported encoding '1'"}"#;
    assert_eq!(show(&call(&b, "READ_LINES", vec![t("test.txt"), s("1")])), unsupported);
    assert_eq!(show(&call(&b, "READ_LINES", vec![t("test.txt"), dec(f64::INFINITY)])), start_err);
    assert_eq!(show(&call(&b, "READ_LINES", vec![t("test.txt"), dec(f64::NAN)])), start_err);
    assert_eq!(show(&call(&b, "READ_LINES", vec![t("test.txt"), int(1), dec(2.1)])), count_err);
    assert_eq!(show(&call(&b, "READ_LINES", vec![t("test.txt"), int(1), int(0)])), count_err);
    assert_eq!(show(&call(&b, "READ_LINES", vec![t("test.txt"), int(1), int(-1)])), count_err);
    // the path is checked first, as a runtime error
    assert_eq!(err(&b, "READ_LINES", vec![int(1), int(0)]), "READ_LINES() requires a string argument");
    // WRITE_LINES: each line followed by a newline
    assert!(ok_of(&call(&b, "WRITE_LINES", vec![t("lines.txt"), j(r#"["alpha","beta","gamma"]"#)])));
    assert_eq!(std::fs::read_to_string(dir.path("lines.txt")).unwrap(), "alpha\nbeta\ngamma\n");
    assert!(ok_of(&call(&b, "WRITE_LINES", vec![t("empty.txt"), j("[]")])));
    assert_eq!(std::fs::read_to_string(dir.path("empty.txt")).unwrap(), "");
    assert_eq!(err(&b, "WRITE_LINES", vec![t("x.txt"), j(r#"["a",1]"#)]), "WRITE_LINES() requires a string argument");
    assert_eq!(err(&b, "WRITE_LINES", vec![t("x.txt"), s("a")]), "WRITE_LINES() requires an array argument");
    // APPEND_FILE
    assert!(ok_of(&call(&b, "APPEND_FILE", vec![t("test.txt"), s("line4\n")])));
    assert_eq!(value_of(&call(&b, "READ_LINES", vec![t("test.txt")])).array_len().unwrap(), Some(4));
    assert!(ok_of(&call(&b, "APPEND_FILE", vec![t("new.txt"), s("x")]))); // creates
    // FILE_INFO: type, size and modified (epoch millis), integers both (spec v0.33.0)
    let info = value_of(&call(&b, "FILE_INFO", vec![t("test.txt")]));
    let o = info.as_object().unwrap();
    assert_eq!(o.keys().iter().map(|k| k.to_string()).collect::<Vec<_>>(), ["type", "size", "modified"]);
    assert_eq!(show(&o.get("type").unwrap()), "\"file\"");
    assert_eq!(show(&o.get("size").unwrap()), "24");
    assert!(matches!(o.get("modified").as_ref(), Some(Value::Int(m)) if *m > 1_000_000_000_000));
    assert_eq!(show(&o.get("type").unwrap()), "\"file\"");
    let sub = value_of(&call(&b, "FILE_INFO", vec![t("sub1")]));
    assert_eq!(show(&sub.as_object().unwrap().get("type").unwrap()), "\"dir\"");
    assert_eq!(show(&sub.as_object().unwrap().get("size").unwrap()), "0");
    // a failure names the reason, then the path (spec v0.27.0)
    let nope = call(&b, "FILE_INFO", vec![t("nope.txt")]);
    assert_eq!(
        show(&nope),
        format!(r#"R{{"status":"error","ok":false,"value":"No such file or directory: {}"}}"#, dir.path("nope.txt"))
    );
    // LIST_DIR: sorted by name, {name, type, size}
    call(&b, "WRITE_FILE", vec![t("sub1/b.txt"), s("bb")]);
    call(&b, "WRITE_FILE", vec![t("sub1/a.txt"), s("a")]);
    assert_eq!(
        show(&call(&b, "LIST_DIR", vec![t("sub1")])),
        r#"R{"status":"done","ok":true,"value":[{"name":"a.txt","type":"file","size":1},{"name":"b.txt","type":"file","size":2},{"name":"sub2","type":"dir","size":0}]}"#
    );
    assert_eq!(display(&value_of(&call(&b, "LIST_DIR", vec![t("nope")]))), format!("No such file or directory: {}", dir.path("nope")));
    // DELETE_FILE: a file; a directory and a missing file are error Results
    call(&b, "WRITE_FILE", vec![t("to_delete.txt"), s("temp")]);
    assert_eq!(show(&call(&b, "FILE_EXISTS", vec![t("to_delete.txt")])), "true");
    assert!(ok_of(&call(&b, "DELETE_FILE", vec![t("to_delete.txt")])));
    assert_eq!(show(&call(&b, "FILE_EXISTS", vec![t("to_delete.txt")])), "false");
    assert_eq!(show(&call(&b, "DELETE_FILE", vec![t("sub1")])), format!(r#"R{{"status":"error","ok":false,"value":"is a directory: {}"}}"#, dir.path("sub1")));
    assert_eq!(
        display(&value_of(&call(&b, "DELETE_FILE", vec![t("nope.txt")]))),
        format!("No such file or directory: {}", dir.path("nope.txt"))
    );
    // write failures are error Results with the platform's message
    let bad = call(&b, "WRITE_FILE", vec![t("no/such/dir/x"), s("a")]);
    assert_eq!(
        show(&bad),
        format!(r#"R{{"status":"error","ok":false,"value":"No such file or directory: {}"}}"#, dir.path("no/such/dir/x"))
    );
    assert_eq!(display(&value_of(&call(&b, "WRITE_FILE", vec![t("test.txt/x"), s("a")]))), format!("Not a directory: {}", dir.path("test.txt/x")));
    assert_eq!(display(&value_of(&call(&b, "READ_FILE", vec![t("sub1")]))), "Is a directory"); // no file named: the text as it is
    assert_eq!(err(&b, "WRITE_FILE", vec![t("x"), int(1)]), "WRITE_FILE() requires a string argument");
    assert_eq!(err(&b, "MKDIR", vec![]), "MKDIR() missing argument 1");
}

#[test]
fn json_files_of_fixtures_124_and_125() {
    let dir = TempDir::new("124");
    let b = builtins();
    let t = |n: &str| s(&dir.path(n));
    call(&b, "WRITE_FILE", vec![t("config.json"), s("{\"name\": \"tee\", \"port\": 8080, \"active\": true, \"tags\": [\"a\", \"b\"], \"extra\": null}\n")]);
    assert_eq!(
        show(&call(&b, "READ_JSON_FILE", vec![t("config.json")])),
        r#"R{"status":"done","ok":true,"value":{"name":"tee","port":8080,"active":true,"tags":["a","b"],"extra":null}}"#
    );
    call(&b, "WRITE_LINES", vec![t("pretty.json"), j(r#"["{", "    \"a\": 1,", "    \"b\": [2, 3]", "}"]"#)]);
    assert_eq!(show(&value_of(&call(&b, "READ_JSON_FILE", vec![t("pretty.json")]))), r#"{"a":1,"b":[2,3]}"#);
    call(&b, "WRITE_FILE", vec![t("num.json"), s("42")]);
    assert_eq!(show(&value_of(&call(&b, "READ_JSON_FILE", vec![t("num.json")]))), "42");
    call(&b, "WRITE_FILE", vec![t("broken.json"), s("{\"a\": ")]);
    assert_eq!(show(&call(&b, "READ_JSON_FILE", vec![t("broken.json")])), r#"R{"status":"error","ok":false,"value":"Invalid JSON: unexpected end of input at position 6"}"#);
    assert!(!ok_of(&call(&b, "READ_JSON_FILE", vec![t("nope.json")])));
    // READ_FILE: content-exact (no BOM stripping, line endings kept)
    call(&b, "WRITE_FILE", vec![t("note.txt"), s("line1\r\nline2\n")]);
    assert_eq!(show(&call(&b, "READ_FILE", vec![t("note.txt")])), r#"R{"status":"done","ok":true,"value":"line1\r\nline2\n"}"#);
    call(&b, "WRITE_FILE", vec![t("bom.txt"), s("\u{feff}x")]);
    assert_eq!(show(&value_of(&call(&b, "READ_FILE", vec![t("bom.txt")]))), "\"\u{feff}x\"");
    // WRITE_JSON_FILE: JSON_FORMAT's text plus one newline; the round trip is lossless
    let cfg = j(r#"{"name":"tee","ports":[80,443],"extra":null,"r":1.5}"#);
    assert_eq!(show(&call(&b, "WRITE_JSON_FILE", vec![t("cfg.json"), cfg.clone()])), r#"R{"status":"done","ok":true,"value":{}}"#);
    assert_eq!(std::fs::read_to_string(dir.path("cfg.json")).unwrap(), "{\"name\":\"tee\",\"ports\":[80,443],\"extra\":null,\"r\":1.5}\n");
    assert_eq!(show(&value_of(&call(&b, "READ_JSON_FILE", vec![t("cfg.json")]))), show(&cfg));
    call(&b, "WRITE_JSON_FILE", vec![t("s.json"), s("text")]);
    assert_eq!(std::fs::read_to_string(dir.path("s.json")).unwrap(), "\"text\"\n");
    // a genuine Result written as JSON is a plain object when read back
    call(&b, "WRITE_JSON_FILE", vec![t("r.json"), call(&b, "OK", vec![int(1)])]);
    let back = value_of(&call(&b, "READ_JSON_FILE", vec![t("r.json")]));
    assert!(!back.is_result());
    assert_eq!(err(&b, "WRITE_JSON_FILE", vec![t("x.json")]), "WRITE_JSON_FILE() missing argument 2");
}

// ---- FILE_LINES at the call -------------------------------------------------------------------------

#[test]
fn file_lines_errors_at_the_call() {
    let dir = TempDir::new("flerr");
    let b = builtins();
    // 139_error_file_lines_missing
    assert_eq!(err(&b, "FILE_LINES", vec![s("/no/such/dir/users.csv")]), cannot_read("/no/such/dir/users.csv", "no such file"));
    let d = dir.root().to_string_lossy().into_owned();
    assert_eq!(err(&b, "FILE_LINES", vec![s(&d)]), cannot_read(&d, "it is a directory"));
    assert_eq!(err(&b, "FILE_LINES", vec![int(5)]), "FILE_LINES() requires a string argument");
    assert_eq!(err(&b, "FILE_LINES", vec![]), "FILE_LINES() missing argument 1");
    // gone between file_exists and file_info (Java: NoSuchFileException → MISSING)
    let platform = Arc::new(FsPlatform::new());
    let f = file(&dir, "race.txt", b"a\n");
    platform.vanish_after_exists.store(1, Ordering::SeqCst);
    let b2 = with_limits(Arc::clone(&platform), 0, 0);
    assert_eq!(err(&b2, "FILE_LINES", vec![s(&f)]), cannot_read(&f, "no such file"));
    // an ordinary array to everything else (138_file_lines)
    let p = file(&dir, "users.csv", b"name,age\nAlice,30\nBob,25\nCarol,41\n");
    let lines = call(&b, "FILE_LINES", vec![s(&p)]);
    assert!(lines.array_ref().is_some_and(|a| a.is_file_lines()));
    assert_eq!(show(&call(&b, "TYPE_OF", vec![lines.clone()])), "\"array\"");
    assert_eq!(show(&call(&b, "LEN", vec![lines.clone()])), "4");
    assert_eq!(show(&call(&b, "IS_RESULT", vec![lines.clone()])), "false");
    assert_eq!(show(&call(&b, "SLICE", vec![lines.clone(), int(2), int(2)])), r#"["Alice,30","Bob,25"]"#);
    assert_eq!(display(&call(&b, "JOIN", vec![call(&b, "SORT", vec![lines.clone()]), s("|")])), "Alice,30|Bob,25|Carol,41|name,age");
    assert_eq!(show(&call(&b, "CONTAINS", vec![lines.clone(), s("Bob,25")])), "true");
    assert_eq!(display(&call(&b, "TO_STRING", vec![lines.clone()])), "[ 'name,age', 'Alice,30', 'Bob,25', 'Carol,41' ]");
    assert_eq!(display(&call(&b, "JSON_FORMAT", vec![lines.clone()])), r#"["name,age","Alice,30","Bob,25","Carol,41"]"#);
    let read = value_of(&call(&b, "READ_LINES", vec![s(&p)]));
    assert!(propertee_core::value::values_equal(&lines, &read).unwrap());
    // line endings, an empty file
    let q = file(&dir, "mixed.txt", b"one\r\ntwo\r\n\r\nfour\rfive");
    assert_eq!(show(&call(&b, "FILE_LINES", vec![s(&q)])), r#"["one","two","","four","five"]"#);
    let e = file(&dir, "empty.txt", b"");
    let empty = call(&b, "FILE_LINES", vec![s(&e)]);
    assert_eq!(show(&call(&b, "LEN", vec![empty.clone()])), "0");
    assert!(propertee_core::value::values_equal(&empty, &j("[]")).unwrap());
    // a BOM is dropped from line 1 (READ_LINES keeps it)
    let bom = file(&dir, "bom.txt", "\u{feff}a\nb".as_bytes());
    let x = call(&b, "FILE_LINES", vec![s(&bom)]);
    assert_eq!(show(&x), r#"["a","b"]"#);
    assert_eq!(show(&value_of(&call(&b, "READ_LINES", vec![s(&bom)]))), "[\"\u{feff}a\",\"b\"]");
}

#[test]
fn the_value_is_the_file_at_the_call() {
    let dir = TempDir::new("flcall");
    let b = builtins();
    // an append is not part of the old array; a new call sees it
    let f = file(&dir, "a.txt", b"one\ntwo\n");
    let x = call(&b, "FILE_LINES", vec![s(&f)]);
    call(&b, "APPEND_FILE", vec![s(&f), s("three\n")]);
    assert_eq!(show(&call(&b, "LEN", vec![x.clone()])), "2");
    assert_eq!(display(&call(&b, "JOIN", vec![x, s(",")])), "one,two");
    assert_eq!(show(&call(&b, "LEN", vec![call(&b, "FILE_LINES", vec![s(&f)])])), "3");
}

#[test]
fn the_scripts_own_rewrites_are_noticed() {
    // same size and (possibly) the same millisecond: only the per-run counter can tell
    let dir = TempDir::new("flrw");
    let rewritten = "it was rewritten after FILE_LINES() was called — call FILE_LINES() again";
    for (name, args) in [
        ("WRITE_FILE", vec![s("ONE\nTWO\n")]),
        ("WRITE_LINES", vec![j(r#"["ONE","TWO"]"#)]),
        ("WRITE_JSON_FILE", vec![s("ONE\nTW")]), // "\"ONE\\nTW\"\n" is 12 bytes, not 8 — still "rewritten" first
    ] {
        let b = builtins();
        let f = file(&dir, &format!("{name}.txt"), b"one\ntwo\n");
        let x = call(&b, "FILE_LINES", vec![s(&f)]);
        let mut a = vec![s(&f)];
        a.extend(args);
        assert!(ok_of(&call(&b, name, a)), "{name}");
        assert_eq!(err(&b, "LEN", vec![x]), cannot_read(&f, rewritten), "{name}");
    }
    // DELETE_FILE then the same content again
    let b = builtins();
    let f = file(&dir, "del.txt", b"one\ntwo\n");
    let x = call(&b, "FILE_LINES", vec![s(&f)]);
    call(&b, "DELETE_FILE", vec![s(&f)]);
    std::fs::write(&f, b"one\ntwo\n").unwrap();
    assert_eq!(err(&b, "JOIN", vec![x]), cannot_read(&f, rewritten));
    // the counters are keyed by the absolute, lexically normalized path
    let f = file(&dir, "norm.txt", b"one\ntwo\n");
    let x = call(&b, "FILE_LINES", vec![s(&f)]);
    let other_spelling = format!("{}/./sub/../norm.txt", dir.root().to_string_lossy());
    std::fs::create_dir_all(dir.path("sub")).unwrap();
    call(&b, "WRITE_FILE", vec![s(&other_spelling), s("ONE\nTWO\n")]);
    assert_eq!(err(&b, "LEN", vec![x]), cannot_read(&f, rewritten));
    // APPEND_FILE is not a rewrite; another run's (another registry's) writes are not counted
    let f = file(&dir, "keep.txt", b"one\ntwo\n");
    let x = call(&b, "FILE_LINES", vec![s(&f)]);
    call(&b, "APPEND_FILE", vec![s(&f), s("three\n")]);
    assert_eq!(show(&call(&b, "LEN", vec![x])), "2");
    // a failed write does not count
    let f = file(&dir, "fail.txt", b"one\n");
    let x = call(&b, "FILE_LINES", vec![s(&f)]);
    assert!(!ok_of(&call(&b, "DELETE_FILE", vec![s(&dir.path("sub"))])));
    assert_eq!(show(&call(&b, "LEN", vec![x])), "1");
}

#[test]
fn changes_by_someone_else() {
    let dir = TempDir::new("flother");
    let b = builtins();
    for (change, reason) in [
        ("truncate", "it was truncated after FILE_LINES() was called — call FILE_LINES() again"),
        ("delete", "it was deleted after FILE_LINES() was called"),
        ("grow", "it was modified after FILE_LINES() was called — call FILE_LINES() again"),
    ] {
        let g = file(&dir, "c.txt", b"one\ntwo\n");
        let x = call(&b, "FILE_LINES", vec![s(&g)]);
        match change {
            "truncate" => std::fs::write(&g, "o\n").unwrap(),
            "delete" => std::fs::remove_file(&g).unwrap(),
            _ => std::fs::write(&g, "ONE\nTWO\nTHREE\n").unwrap(),
        }
        // through LEN (a builtin: positionless)
        assert_eq!(err(&b, "LEN", vec![x]), cannot_read(&g, reason), "{change}");
    }
    let g = file(&dir, "c.txt", b"one\ntwo\n");
    let x = call(&b, "FILE_LINES", vec![s(&g)]);
    std::fs::write(&g, "one\ntwo\nthree\n").unwrap(); // a plain append is fine
    assert_eq!(show(&x), r#"["one","two"]"#);
}

#[test]
fn whole_use_limit_and_read_order() {
    // Each line was checked against the jar (Builtins.setFileLinesLimits(100, 0)): Java's
    // `LazyLines.size()` counts (a content error surfaces), anything else loads (the size limit
    // is checked first), and each builtin calls them in its own order.
    let dir = TempDir::new("fllimit");
    let platform = Arc::new(FsPlatform::new());
    let mut big = vec![b'x'; 60];
    big.extend_from_slice(b"\n\xff\n");
    big.extend(vec![b'x'; 60]);
    big.push(b'\n');
    let bad = file(&dir, "big.txt", &big); // 124 bytes, line 2 not UTF-8
    let ok = file(&dir, "ok.txt", format!("b\na\n{}\n", "y".repeat(120)).as_bytes()); // 125 bytes
    let utf8 = |p: &str| cannot_read(p, "line 2 is not valid UTF-8");
    let large = |p: &str, n: u32| {
        format!("FILE_LINES() '{p}' is too large to use as a whole ({n} bytes, the limit is 100 bytes) — go through it with a loop: loop line in ... do")
    };
    let out = dir.path("out.txt");
    let run = |path: &str, f: &str, extra: Vec<Value>| -> Result<Value, String> {
        let b = with_limits(Arc::clone(&platform), 100, 0);
        let lines = call(&b, "FILE_LINES", vec![s(path)]);
        let args = if f == "WRITE_LINES" { vec![s(&out), lines] } else { [vec![lines], extra].concat() };
        b.invoke(f, args).map_err(|e| e.message)
    };
    for f in ["LEN", "JOIN", "PUSH", "POP", "SORT", "SORT_DESC", "REVERSE", "TO_STRING"] {
        assert_eq!(run(&bad, f, vec![]).unwrap_err(), utf8(&bad), "{f}");
    }
    for (f, extra) in [("SLICE", vec![int(1), int(1)]), ("SLICE", vec![int(9)]), ("SLICE", vec![int(2)])] {
        assert_eq!(run(&bad, f, extra).unwrap_err(), utf8(&bad), "{f}");
    }
    for (f, extra) in [("CONCAT", vec![]), ("CONTAINS", vec![s("x")]), ("JSON_FORMAT", vec![]), ("WRITE_LINES", vec![])] {
        assert_eq!(run(&bad, f, extra).unwrap_err(), large(&bad, 124), "{f}");
    }
    assert_eq!(show(&run(&bad, "TYPE_OF", vec![]).unwrap()), "\"array\"");
    // readable but too large: LEN counts, `SLICE` past the end never loads, `==` compares sizes first
    assert_eq!(show(&run(&ok, "LEN", vec![]).unwrap()), "3");
    assert_eq!(show(&run(&ok, "SLICE", vec![int(9)]).unwrap()), "[]");
    for f in ["JOIN", "CONCAT", "PUSH", "POP", "SORT", "SORT_DESC", "REVERSE", "JSON_FORMAT", "TO_STRING", "WRITE_LINES"] {
        assert_eq!(run(&ok, f, vec![]).unwrap_err(), large(&ok, 125), "{f}");
    }
    {
        let b = with_limits(Arc::clone(&platform), 100, 0);
        let lines = call(&b, "FILE_LINES", vec![s(&ok)]);
        assert!(!propertee_core::value::values_equal(&lines, &j(r#"["a"]"#)).unwrap());
    }
    // the longest-line limit
    let lng = file(&dir, "long.txt", format!("short\n{}\nafter\n", "x".repeat(9)).as_bytes());
    let b = with_limits(Arc::clone(&platform), 0, 8);
    let lines = call(&b, "FILE_LINES", vec![s(&lng)]);
    assert_eq!(err(&b, "LEN", vec![lines]), cannot_read(&lng, "line 2 is longer than 8 bytes"));
    // 0 means the defaults (64 MiB / 16 MiB), like Java's non-positive limits
    let b = with_limits(Arc::clone(&platform), 0, 0);
    assert_eq!(show(&call(&b, "LEN", vec![call(&b, "FILE_LINES", vec![s(&ok)])])), "3");
}

#[test]
fn file_lines_reads_through_the_platform() {
    let dir = TempDir::new("flio");
    let platform = Arc::new(FsPlatform::new());
    let b = with_limits(Arc::clone(&platform), 0, 0);
    let f = file(&dir, "rows.txt", "row\n".repeat(3000).as_bytes());
    let before = platform.read_at_calls.load(Ordering::SeqCst);
    let lines = call(&b, "FILE_LINES", vec![s(&f)]);
    assert!(platform.read_at_calls.load(Ordering::SeqCst) > before, "the call samples the file through read_at");
    assert_eq!(show(&call(&b, "LEN", vec![lines.clone()])), "3000");
    assert_eq!(show(&call(&b, "LEN", vec![call(&b, "SLICE", vec![lines, int(2999), int(2)])])), "2");
}

/// Text holding half a character (an unpaired surrogate) cannot be encoded as UTF-8: Java's
/// `Files.writeString` refuses it with `UnmappableCharacterException` (`Input length = 1`) before
/// it opens the file, so nothing is written, while halves joined again write the character. What
/// the jar printed for this script.
#[test]
fn text_holding_half_a_character_is_not_written() {
    let dir = TempDir::new("halves");
    let script = format!(
        r#"d = "{}"
s = "a😀b"
h = s.2
l = s.3
PRINT(WRITE_FILE(d + "/w1.txt", "x" + h + "y"), FILE_EXISTS(d + "/w1.txt"))
PRINT(APPEND_FILE(d + "/w2.txt", h), FILE_EXISTS(d + "/w2.txt"))
PRINT(WRITE_LINES(d + "/w3.txt", ["a", h, l]), FILE_EXISTS(d + "/w3.txt"))
PRINT(WRITE_JSON_FILE(d + "/w4.txt", {{"k": [h]}}), FILE_EXISTS(d + "/w4.txt"))
PRINT(WRITE_FILE(d + "/w5.txt", h + l), READ_FILE(d + "/w5.txt").value == "😀")
PRINT(WRITE_LINES(d + "/w6.txt", [h + l, "b"]), READ_FILE(d + "/w6.txt"))
PRINT(WRITE_JSON_FILE(d + "/w7.txt", [h + l]), READ_FILE(d + "/w7.txt"))
PRINT(APPEND_FILE(d + "/w6.txt", JOIN([h, l], "")), READ_FILE(d + "/w6.txt").value == "😀\nb\n😀")
"#,
        dir.root().display()
    );
    let out = propertee_core::Engine::new().run(&script, &propertee_core::Obj::new()).expect("run");
    let refused = "{ \"status\": 'error', \"ok\": false, \"value\": 'Input length = 1' } false\n";
    let done = "{ \"status\": 'done', \"ok\": true, \"value\": {} }";
    assert_eq!(
        out,
        format!(
            "{refused}{refused}{refused}{refused}{done} true\n{done} {{ \"status\": 'done', \"ok\": true, \"value\": '😀\nb\n' }}\n\
             {done} {{ \"status\": 'done', \"ok\": true, \"value\": '[\"😀\"]\n' }}\n{done} true\n"
        )
    );
    let mut names: Vec<String> = std::fs::read_dir(dir.root()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["w5.txt", "w6.txt", "w7.txt"]);
}

/// Documented deviation: a path holding half a character is Java's `Path.of` failure,
/// `InvalidPathException: Malformed input or input contains unmappable characters: <path>`, which
/// Java lets escape the builtin: the jar's run ends there (`Exception in thread "main"
/// java.nio.file.InvalidPathException: …`, exit 1). Here it is the operation's error, as for a
/// NUL character, and `FILE_EXISTS` is false.
#[test]
fn a_path_holding_half_a_character_is_an_error() {
    let dir = TempDir::new("half-path");
    let script = format!(
        r#"d = "{}"
h = SUBSTRING("😀", 1, 1)
PRINT(WRITE_FILE(d + "/p" + h, "x").value, FILE_EXISTS(d + "/p" + h), READ_FILE(h).value, LIST_DIR(d + h).ok, MKDIR(h).ok)
x = FILE_LINES(d + "/p" + h)
"#,
        dir.root().display()
    );
    let out = propertee_core::Engine::new().run(&script, &propertee_core::Obj::new()).expect("run");
    let d = dir.root().display();
    let malformed = "Malformed input or input contains unmappable characters";
    assert_eq!(
        out,
        format!(
            "{malformed}: {d}/p? false {malformed}: ? false false\n\
             Runtime error: Runtime Error at line 4:5: FILE_LINES() cannot read '{d}/p?': {malformed}: {d}/p?\n"
        )
    );
    assert_eq!(std::fs::read_dir(dir.root()).unwrap().count(), 0);
}
