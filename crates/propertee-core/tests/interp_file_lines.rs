//! Java `interp/FileLinesTest` (engine-level, single-thread parts): FILE_LINES (spec v0.26.0) —
//! the value is the file at the call, the limits, the host boundaries.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::builtin::{Builtins, BuiltinsConfig};
use propertee_core::value::{Obj, Value};
use propertee_core::Engine;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

static SEQ: AtomicUsize = AtomicUsize::new(0);

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!("propertee-file-lines-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }

    /// A file whose modification time is safely in the past, so a later write is a visible change.
    fn file(&self, name: &str, content: &[u8]) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, content).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(5)).unwrap();
        p
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run_engine(e: &Engine, script: &str, f: &Path) -> String {
    let mut p = Obj::new();
    p.insert("f", Value::from(f.to_string_lossy().to_string()));
    e.run(script, &p).expect("run")
}

fn run(script: &str, f: &Path) -> String {
    run_engine(&Engine::new(), script, f)
}

fn cannot_read(f: &Path, reason: &str) -> String {
    format!("FILE_LINES() cannot read '{}': {reason}", f.display())
}

#[test]
fn the_value_is_the_file_at_the_call() {
    let d = Dir::new();
    let f = d.file("a.txt", b"one\ntwo\n");
    // an append is not part of the old array — a new call sees it; appending inside the loop
    // does not prolong the loop
    assert_eq!(
        run(
            "x = FILE_LINES(f)\nAPPEND_FILE(f, \"three\\n\")\nPRINT(LEN(x), JOIN(x, \",\"))\nPRINT(LEN(FILE_LINES(f)))\nn = 0\nloop l in FILE_LINES(f) infinite do\n    APPEND_FILE(f, l + \"+\\n\")\n    n = n + 1\nend\nPRINT(n)\n",
            &f
        ),
        "2 one,two\n3\n3\n"
    );

    // the script's own rewrite — same size, so only the per-path counter can tell
    let f = d.file("b.txt", b"one\ntwo\n");
    assert_eq!(
        run("x = FILE_LINES(f)\nWRITE_FILE(f, \"ONE\\nTWO\\n\")\nloop l in x do\n    PRINT(l)\nend\n", &f),
        format!(
            "Runtime error: Runtime Error at line 3:1: {}\n",
            cannot_read(&f, "it was rewritten after FILE_LINES() was called — call FILE_LINES() again")
        )
    );

    // changes by someone else (a host external here): truncation, deletion, a same-size rewrite,
    // a growing rewrite — and a plain append, which is fine
    let g = d.0.join("c.txt");
    let mut e = Engine::new();
    let gg = g.clone();
    e.register_external("CHANGE", move |a| {
        let what = a.first().and_then(Value::as_str).unwrap_or("").to_string();
        let r = match what.as_str() {
            "truncate" => std::fs::write(&gg, "o\n"),
            "delete" => std::fs::remove_file(&gg),
            "same" => std::fs::write(&gg, "ONE\nTWO\n"),
            "grow" => std::fs::write(&gg, "ONE\nTWO\nTHREE\n"),
            "append" => std::fs::write(&gg, "one\ntwo\nthree\n"),
            other => return Err(other.to_string()),
        };
        r.map(|()| Value::Int(1)).map_err(|e| e.to_string())
    })
    .unwrap();
    for (change, reason) in [
        ("truncate", "it was truncated after FILE_LINES() was called — call FILE_LINES() again"),
        ("delete", "it was deleted after FILE_LINES() was called"),
        ("same", "it was modified after FILE_LINES() was called — call FILE_LINES() again"),
        ("grow", "it was modified after FILE_LINES() was called — call FILE_LINES() again"),
    ] {
        d.file("c.txt", b"one\ntwo\n");
        // through the loop and through LEN, each at its own position (a built-in's since spec v0.37.0)
        assert_eq!(
            run_engine(&e, &format!("x = FILE_LINES(f)\nCHANGE(\"{change}\")\nloop l in x do\n    PRINT(l)\nend\n"), &g),
            format!("Runtime error: Runtime Error at line 3:1: {}\n", cannot_read(&g, reason)),
            "{change}"
        );
        d.file("c.txt", b"one\ntwo\n");
        assert_eq!(
            run_engine(&e, &format!("x = FILE_LINES(f)\nCHANGE(\"{change}\")\nPRINT(LEN(x))\n"), &g),
            format!("Runtime error: Runtime Error at line 3:7: {}\n", cannot_read(&g, reason)),
            "{change}"
        );
    }
    d.file("c.txt", b"one\ntwo\n");
    assert_eq!(
        run_engine(&e, "x = FILE_LINES(f)\nCHANGE(\"append\")\nloop l in x do\n    PRINT(l)\nend\nPRINT(LEN(x))\n", &g),
        "one\ntwo\n2\n"
    );
}

#[test]
fn content_errors_fail_when_the_line_is_reached() {
    let d = Dir::new();
    let bad = d.0.join("bad.txt");
    std::fs::write(&bad, b"ok\n\xffx\nnever\n").unwrap(); // 0xFF is not UTF-8
    assert_eq!(
        run("loop n, l in FILE_LINES(f) do\n    PRINT(n, l)\nend\n", &bad),
        format!("1 ok\nRuntime error: Runtime Error at line 1:1: {}\n", cannot_read(&bad, "line 2 is not valid UTF-8"))
    );

    let lng = d.file("long.txt", format!("short\n{}\nafter\n", "x".repeat(9)).as_bytes());
    let mut e = Engine::new();
    e.set_file_lines_limits(0, 8);
    assert_eq!(
        run_engine(&e, "loop n, l in FILE_LINES(f) do\n    PRINT(n, l)\nend\n", &lng),
        format!("1 short\nRuntime error: Runtime Error at line 1:1: {}\n", cannot_read(&lng, "line 2 is longer than 8 bytes"))
    );

    // a directory, and a BOM (dropped — READ_LINES keeps it)
    assert_eq!(
        run("x = FILE_LINES(f)\n", &d.0),
        format!("Runtime error: Runtime Error at line 1:5: {}\n", cannot_read(&d.0, "it is a directory"))
    );
    let bom = d.file("bom.txt", "\u{feff}a\nb".as_bytes());
    assert_eq!(
        run("x = FILE_LINES(f)\nPRINT(LEN(x.1), x.1, LEN(x), x == UNWRAP(READ_LINES(f)))\n", &bom),
        "1 a 2 false\n"
    );
}

#[test]
fn a_file_above_the_whole_use_limit_can_only_be_looped() {
    let d = Dir::new();
    let f = d.file("big.txt", format!("{}\n{}\n", "x".repeat(50), "y".repeat(50)).as_bytes()); // 102 bytes
    let mut e = Engine::new();
    e.set_file_lines_limits(100, 0);
    assert_eq!(
        run_engine(&e, "loop l in FILE_LINES(f) do\n    PRINT(LEN(l))\nend\nPRINT(LEN(FILE_LINES(f)))\n", &f),
        "50\n50\n2\n"
    );
    let too_large = |at: &str| {
        format!(
            "Runtime error: Runtime Error at line {at}: FILE_LINES() '{}' is too large to use as a whole (102 bytes, the limit is 100 bytes) — go through it with a loop: loop line in ... do\n",
            f.display()
        )
    };
    assert_eq!(run_engine(&e, "x = FILE_LINES(f)\nPRINT(x.1)\n", &f), too_large("2:7"));
    assert_eq!(run_engine(&e, "PRINT(FILE_LINES(f))\n", &f), too_large("1:1"));
    assert_eq!(run_engine(&e, "return FILE_LINES(f)\n", &f), too_large("1:1")); // the host boundary, inside the run
    assert_eq!(run_engine(&e, "x = FILE_LINES(f)\ny = x\n", &f), ""); // holding and copying it is fine
}

#[test]
fn host_boundaries_receive_plain_arrays() {
    let d = Dir::new();
    let f = d.file("h.txt", b"a\nb\n");
    let mut e = Engine::new();
    e.register_external("KIND", |a| {
        Ok(Value::from(match a.first() {
            Some(Value::Array(a)) if a.is_file_lines() => "LazyLines",
            Some(Value::Array(_)) => "ArrayList",
            _ => "other",
        }))
    })
    .unwrap();
    assert_eq!(run_engine(&e, "PRINT(KIND(FILE_LINES(f)).value)\n", &f), "ArrayList\n");

    let mut props = Obj::new();
    props.insert("f", Value::from(f.to_string_lossy().to_string()));
    let returned = e.execute("return FILE_LINES(f)\n", &props, Box::new(|_: &str| {}), Box::new(|_: &str| {})).unwrap();
    assert!(
        matches!(&returned.return_value, Value::Array(a) if a.len().unwrap() == 2 && !a.is_file_lines()),
        "{:?}",
        returned.return_value
    );

    let global = e.execute("result = FILE_LINES(f)\n", &props, Box::new(|_: &str| {}), Box::new(|_: &str| {})).unwrap();
    assert!(matches!(global.globals.get("result"), Some(Value::Array(a)) if !a.is_loaded())); // unread inside the run
    let result = global.result().unwrap();
    assert!(matches!(&result, Value::Array(a) if a.len().unwrap() == 2 && !a.is_file_lines())); // plain for the host

    assert!(Builtins::standard(BuiltinsConfig::default()).names().contains(&"FILE_LINES".to_string()));
}

/// Once read it is an ordinary array: an object the script put into it is copied with it, everywhere
/// (Java `whatIsPutIntoItIsCopiedWithIt`).
#[test]
fn what_is_put_into_it_is_copied_with_it() {
    let d = Dir::new();
    let f = d.file("o.txt", b"a\nb\n");
    let mut e = Engine::new();
    // a host that changes what it is given reaches neither the script's array nor a running loop
    e.register_external("CHANGE", |a| {
        let items = a[0].array_ref().unwrap().get(0).unwrap().unwrap().as_object().unwrap().get("items").unwrap();
        items.array_ref().unwrap().set(1, Value::Int(99)).unwrap();
        Ok(Value::Int(1))
    })
    .unwrap();
    let put = "x = FILE_LINES(f)\nx.1 = {\"items\": [1, 2, 3]}\n";
    assert_eq!(
        run_engine(&e, &format!("{put}loop n in x.1.items do\n    CHANGE(x)\n    PRINT(n)\nend\nPRINT(x.1.items)\n"), &f),
        "1\n2\n3\n[ 1, 2, 3 ]\n"
    );

    // nor does a FILE_LINES array put into another one reach the host unread
    e.register_external("KIND", |a| {
        let first = a[0].array_ref().unwrap().get(0).unwrap().unwrap();
        Ok(Value::from(if first.array_ref().unwrap().is_file_lines() { "LazyLines" } else { "ArrayList" }))
    })
    .unwrap();
    assert_eq!(run_engine(&e, "x = FILE_LINES(f)\nx.1 = FILE_LINES(f)\nPRINT(KIND(x).value)\n", &f), "ArrayList\n");

    // a variable, a member, a thread's argument and its value in the result
    assert_eq!(
        run(
            &format!(
                "{put}function change(t) do\n    t.1.items.1 = 9\n    return t\nend\n\
                 function same() do\n    return ::x\nend\n\
                 y = x\ny.1.items.1 = 7\nbox = {{\"x\": x}}\nbox.x.1.items.1 = 8\n\
                 multi r do\n    thread a: change(::x)\n    thread b: same()\nend\nr.b.value.1.items.1 = 10\n\
                 PRINT(x.1.items, y.1.items, box.x.1.items, r.a.value.1.items, r.b.value.1.items)\n"
            ),
            &f
        ),
        "[ 1, 2, 3 ] [ 7, 2, 3 ] [ 8, 2, 3 ] [ 9, 2, 3 ] [ 10, 2, 3 ]\n"
    );

    // so the array cannot come to hold itself, which no display or copy would ever finish
    assert_eq!(
        run("x = FILE_LINES(f)\nx.1 = {\"n\": 1}\ny = x\ny.1.all = x\nPRINT(y)\n", &f),
        "[ { \"n\": 1, \"all\": [ { \"n\": 1 }, 'b' ] }, 'b' ]\n"
    );

    // a top-level `return` and the `result` global are the host's own as well
    let mut props = Obj::new();
    props.insert("f", Value::from(f.to_string_lossy().to_string()));
    let sink = || Box::new(|_: &str| {});
    let o = e.execute(&format!("{put}result = x\nreturn result\n"), &props, sink(), sink()).unwrap();
    let first = |v: &Value| v.array_ref().unwrap().get(0).unwrap().unwrap();
    let live = first(o.globals.get("result").unwrap());
    assert!(!first(&o.return_value).same(&live) && !first(&o.result().unwrap()).same(&live));
}

#[test]
fn one_value_shared_by_many_threads() {
    let d = Dir::new();
    let mut rows = String::new();
    for i in 1..=3000 {
        rows.push_str(&format!("row {i}\n"));
    }
    let f = d.file("rows.txt", rows.as_bytes());
    let script = "shared = FILE_LINES(f)\nfunction probe(k) do\n    n = 0\n    loop line in ::shared infinite do\n        n = n + 1\n    end\n    return n + LEN(::shared) + LEN(SLICE(::shared, 2999, 2))\nend\nmulti r do\n    loop i in [1..20] infinite do\n        thread : probe(i)\n    end\nmonitor 5\n    x = LEN(::shared)\nend\nok = 0\nloop k, v in r infinite do\n    if v.ok and v.value == 6002 then\n        ok = ok + 1\n    end\nend\nPRINT(ok)\n";
    assert_eq!(run(script, &f), "20\n");
}

#[test]
fn the_loop_cap_applies_as_to_any_array() {
    let d = Dir::new();
    let mut s = String::new();
    for i in 1..=1001 {
        s.push_str(&format!("{i}\n"));
    }
    let f = d.file("many.txt", s.as_bytes());
    assert_eq!(
        run("loop l in FILE_LINES(f) do\n    x = l\nend\n", &f),
        "Runtime error: Runtime Error at line 1:1: Loop exceeded maximum iterations (1000). Use 'loop ... infinite do' if you need unlimited iterations.\n"
    );
    assert_eq!(run("n = 0\nloop l in FILE_LINES(f) infinite do\n    n = n + 1\nend\nPRINT(n)\n", &f), "1001\n");
}

/// Streaming crosses the 64 KiB chunk boundary (a `\r\n` split across two chunks is one
/// terminator) and stops cleanly on `break`.
#[test]
fn streaming_crosses_chunk_boundaries() {
    let d = Dir::new();
    let mut s = String::new();
    let mut n = 0;
    while s.len() < 200 * 1024 {
        n += 1;
        s.push_str(&format!("line {n:06} {}\r\n", "z".repeat(n % 97)));
    }
    let f = d.file("chunks.txt", s.as_bytes());
    assert_eq!(
        run("c = 0\ntotal = 0\nloop k, l in FILE_LINES(f) infinite do\n    c = k\n    total = total + LEN(l)\nend\nPRINT(c, total)\n", &f),
        format!("{n} {}\n", s.len() - 2 * n)
    );
    assert_eq!(run("loop k, l in FILE_LINES(f) infinite do\n    if k == 3000 then\n        PRINT(l)\n        break\n    end\nend\n", &f), format!("line 003000 {}\n", "z".repeat(3000 % 97)));
}
