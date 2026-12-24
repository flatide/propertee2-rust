//! Whole runs through the safe export layer with a native host — the same paths `pt_run_*` take
//! on wasm, minus the pointer conversion. Every expected output was produced by the reference
//! runtime (`propertee2.jar`, Java 0.47.0) for the same script; see each test. Columns count from
//! 1 everywhere, as the jar prints them (spec v0.37.0).

use crate::bridge::lock;
use crate::codec::{self, quoted, Fields};
use crate::exports::{self, ABORTED, DONE, ERR_HANDLE, WAIT_HOST, YIELD};
use crate::native_host::{self, NativeHost};
use crate::platform::{REPLY_ERR, REPLY_OK};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type CallFn = Box<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// Records output (merged, in order, like `Engine::run`) and requests; answers calls.
struct Host {
    merged: Mutex<String>,
    out: Mutex<Vec<String>>,
    err: Mutex<Vec<String>>,
    requests: Mutex<Vec<(u32, String)>>,
    calls: CallFn,
}

impl Host {
    fn new(calls: impl Fn(&str) -> Option<Vec<u8>> + Send + Sync + 'static) -> Arc<Host> {
        Arc::new(Host {
            merged: Mutex::new(String::new()),
            out: Mutex::new(Vec::new()),
            err: Mutex::new(Vec::new()),
            requests: Mutex::new(Vec::new()),
            calls: Box::new(calls),
        })
    }

    fn plain() -> Arc<Host> {
        Host::new(|_| None)
    }
}

impl NativeHost for Host {
    fn out(&self, line: &str) {
        lock(&self.out).push(line.to_string());
        let mut m = lock(&self.merged);
        m.push_str(line);
        m.push('\n');
    }
    fn err(&self, line: &str) {
        lock(&self.err).push(line.to_string());
        let mut m = lock(&self.merged);
        m.push_str(line);
        m.push('\n');
    }
    fn call(&self, request: &str) -> Option<Vec<u8>> {
        (self.calls)(request)
    }
    fn request(&self, req: u32, json: &str) -> bool {
        lock(&self.requests).push((req, json.to_string()));
        true
    }
}

/// How the driver answers a request: `None` leaves it pending.
type Answer<'a> = &'a mut dyn FnMut(u32, &str) -> Option<(bool, String)>;

struct Ran {
    code: i32,
    outcome: String,
    yields: usize,
}

/// Create and drive a run to completion (`hook` runs before every poll and may abort).
///
/// "Waiting for the host" with no request left to answer is normal here: natively, host-gated
/// builtins (`coop.blocking` — file and ENV calls, FILE_LINES reads) run on a helper thread, so
/// a poll reports `WAIT_HOST` while only that work is in flight; the driver polls again shortly.
/// (On wasm the work runs inline and the glue only sees `-1` with a request pending.)
fn run_with(host: &Arc<Host>, source: &str, cfg: &str, answer: Answer<'_>, hook: &mut dyn FnMut(u32, usize)) -> Ran {
    native_host::set_next_host(host.clone());
    let h = exports::run_new(source, cfg).expect("run_new");
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut yields = 0;
    let mut answered = BTreeSet::new();
    let mut polls = 0usize;
    loop {
        let unanswered = || -> Vec<(u32, String)> {
            lock(&host.requests).iter().filter(|(req, _)| !answered.contains(req)).cloned().collect()
        };
        assert!(Instant::now() < deadline, "the run did not finish; unanswered requests: {:?}", unanswered());
        hook(h, polls);
        polls += 1;
        let code = exports::run_poll(h);
        match code {
            DONE | ABORTED => {
                let outcome = exports::run_outcome(h).expect("outcome");
                assert_eq!(exports::run_poll(h), code, "a finished run keeps its code");
                assert_eq!(exports::run_free(h), 1);
                assert_eq!(exports::run_poll(h), ERR_HANDLE);
                return Ran { code, outcome, yields };
            }
            YIELD => yields += 1,
            WAIT_HOST => {
                let mut delivered = false;
                for (req, json) in unanswered() {
                    if let Some((ok, payload)) = answer(req, &json) {
                        assert_eq!(exports::host_complete(h, req, ok, payload.as_bytes()), 1);
                        answered.insert(req);
                        delivered = true;
                    }
                }
                if !delivered {
                    std::thread::sleep(Duration::from_millis(1)); // helper-thread work in flight
                }
            }
            ms if ms > 0 => std::thread::sleep(Duration::from_millis(ms as u64)),
            other => panic!("unexpected poll code {other}"),
        }
    }
}

fn run(host: &Arc<Host>, source: &str, cfg: &str) -> Ran {
    run_with(host, source, cfg, &mut |_, _| None, &mut |_, _| {})
}

fn merged(host: &Host) -> String {
    lock(&host.merged).clone()
}

const VIRTUAL: &str = r#""clock":{"type":"virtual","wallBaseMs":1760000000000,"offsetMinutes":540}"#;

// Reference: t01_basic.tee + t02_return.tee (stdout, `--result-only`).
#[test]
fn prints_and_returns() {
    let host = Host::plain();
    let src = "PRINT(\"hello\", 1 + 2)\nx = [1, 2.5, \"s\", null, true, {\"k\": \"v\"}]\nPRINT(x)\nPRINT(JSON_FORMAT(x))\nreturn {\"a\": 1, \"b\": [1, 2.5], \"c\": null, \"d\": \"x\\\"y\\n\"}";
    let r = run(&host, src, "{}");
    assert_eq!(merged(&host), "hello 3\n[ 1, 2.5, 's', null, true, { \"k\": 'v' } ]\n[1,2.5,\"s\",null,true,{\"k\":\"v\"}]\n");
    assert_eq!(r.code, DONE);
    assert_eq!(
        r.outcome,
        r#"{"ok":true,"result":{"a":1,"b":[1,2.5],"c":null,"d":"x\"y\n"},"returnValue":{"a":1,"b":[1,2.5],"c":null,"d":"x\"y\n"},"hasExplicitReturn":true}"#
    );
}

// Reference: t03_result_global.tee.
#[test]
fn result_global() {
    let host = Host::plain();
    let src = "big = 1000000.0 * 1000000.0 * 1000000000.0\nresult = [1, 1.5, big, 0.1 + 0.2, -0.0, 7 / 2, 2147483647]\nPRINT(result)";
    let r = run(&host, src, "");
    assert_eq!(merged(&host), "[ 1, 1.5, 1e+21, 0.30000000000000004, 0, 3.5, 2147483647 ]\n");
    assert_eq!(r.outcome, r#"{"ok":true,"result":[1,1.5,1e+21,0.30000000000000004,0,3.5,2147483647],"returnValue":{},"hasExplicitReturn":false}"#);
}

// Reference: t04_runtime_error.tee — `Runtime error: Runtime Error at line 3:5: Division by zero`.
#[test]
fn runtime_error() {
    let host = Host::plain();
    let r = run(&host, "PRINT(\"before\")\nx = 10\ny = x / 0\nPRINT(\"never\")", "{}");
    assert_eq!(merged(&host), "before\n");
    assert_eq!(r.code, DONE);
    assert_eq!(
        r.outcome,
        r#"{"ok":false,"error":{"kind":"runtime","message":"Division by zero","positioned":"Runtime Error at line 3:5: Division by zero","line":3,"column":5,"sourceId":null}}"#
    );
}

// Reference: t05_thread_error.tee — stderr `[THREAD ERROR] …`, stdout `error ok`.
#[test]
fn thread_errors_go_to_the_err_sink() {
    let host = Host::plain();
    let src = "function bad() do\n    return 1 / 0\nend\nfunction good() do\n    return \"ok\"\nend\nmulti r do\n    thread a: bad()\n    thread b: good()\nend\nPRINT(r.a.status, r.b.value)";
    run(&host, src, "{}");
    assert_eq!(lock(&host.err).as_slice(), ["[THREAD ERROR] Runtime Error at line 2:12: Division by zero"]);
    assert_eq!(lock(&host.out).as_slice(), ["error ok"]);
}

// Reference: t06_sleep.tee (`woke true`), here under the virtual clock: no wall time passes.
#[test]
fn sleep_under_the_virtual_clock() {
    let host = Host::plain();
    let started = Instant::now();
    let r = run(&host, "t0 = MILTIME()\nSLEEP(60000)\nPRINT(\"woke\", MILTIME() - t0 >= 60000)", &format!("{{{VIRTUAL}}}"));
    assert_eq!(merged(&host), "woke true\n");
    assert_eq!(r.code, DONE);
    assert!(started.elapsed() < Duration::from_secs(5));
}

// Reference: t06_sleep.tee under the host clock (real 30 ms).
#[test]
fn sleep_under_the_host_clock() {
    let host = Host::plain();
    run(&host, "t0 = MILTIME()\nSLEEP(30)\nPRINT(\"woke\", MILTIME() - t0 >= 30)", "{}");
    assert_eq!(merged(&host), "woke true\n");
}

// Reference: t07_syntax.tee — `syntax error at 2:1 - mismatched input '<EOF>' expecting {…}`.
#[test]
fn syntax_errors_finish_at_the_first_poll() {
    let host = Host::plain();
    let r = run(&host, "x = (1 +\n", r#"{"sourceId":"t07_syntax.tee"}"#);
    assert_eq!(r.code, DONE);
    assert_eq!(
        r.outcome,
        r#"{"ok":false,"error":{"kind":"syntax","message":"syntax error at 2:1 - mismatched input '<EOF>' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}","line":2,"column":1,"sourceId":"t07_syntax.tee","atEof":true}}"#
    );
}

// Reference: fixture 73_keyword_ignore.expected.
#[test]
fn load_time_rejection() {
    let host = Host::plain();
    let r = run(&host, "// Test: hidden keyword produces runtime error\nx = 10\nif x == 10 then\n    PRINT(\"should not reach\")\nend\n", r#"{"hidden":["if"]}"#);
    assert_eq!(merged(&host), "");
    assert!(r.outcome.contains(r#""positioned":"Runtime Error at line 3:1: 'if' is not available in this environment","line":3,"column":1"#), "{}", r.outcome);
}

/// A fixture's source and expected output.
fn fixture(name: &str) -> (String, String) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../propertee-core/tests/fixtures");
    let read = |ext: &str| std::fs::read_to_string(dir.join(format!("{name}.{ext}"))).unwrap();
    (read("tee"), read("expected"))
}

// Reference: fixture 163_on_error (the jar's merged output; `--result-only` prints `{"failed":true}`
// after the error): the error is reported on the err sink before the handler runs, and the
// outcome carries the original error and what the handler returned — in a Run and a debug run.
#[test]
fn on_error_handler_returns_a_value() {
    let (src, expected) = fixture("163_on_error");
    let report = "Runtime Error at line 15:13: SUBSTRING() start must be an integer of 1 or more";
    for cfg in ["{}", r#"{"debug":true}"#] {
        let host = Host::plain();
        let r = run(&host, &src, cfg);
        assert_eq!(merged(&host), expected, "{cfg}");
        assert_eq!(lock(&host.err).as_slice(), [format!("Runtime error: {report}")], "{cfg}");
        assert_eq!(r.code, DONE, "{cfg}");
        assert_eq!(
            r.outcome,
            format!(
                r#"{{"ok":false,"error":{{"kind":"runtime","message":"SUBSTRING() start must be an integer of 1 or more","positioned":"{report}","line":15,"column":13,"sourceId":null}},"handler":{{"kind":"returned","value":{{"failed":true}}}}}}"#
            ),
            "{cfg}"
        );
    }
}

// Reference: fixture 164_on_error_handler_error (`--result-only` prints `{}`): an error in the
// handler ends it with `[HANDLER ERROR]`; the run fails with the first error.
#[test]
fn on_error_handler_that_fails() {
    let (src, expected) = fixture("164_on_error_handler_error");
    for cfg in ["{}", r#"{"debug":true}"#] {
        let host = Host::plain();
        let r = run(&host, &src, cfg);
        assert_eq!(merged(&host), expected, "{cfg}");
        assert_eq!(
            r.outcome,
            concat!(
                r#"{"ok":false,"error":{"kind":"runtime","message":"config read: no such file","positioned":"Runtime Error at line 9:10: config read: no such file","line":9,"column":10,"sourceId":null},"#,
                r#""handler":{"kind":"failed","value":{},"error":{"kind":"runtime","message":"Property 'missing' does not exist","positioned":"Runtime Error at line 5:11: Property 'missing' does not exist","line":5,"column":11,"sourceId":null}}}"#
            ),
            "{cfg}"
        );
    }
}

// A stop asked for while the handler runs ends it, and the run stays failed with the original
// error (spec v0.37.0): the poll code is `0` (done), not `-2`. Reference for the output before the
// stop: the jar (`start`, `Runtime error: Runtime Error at line 7:5: Division by zero`, `handler`).
#[test]
fn a_stop_while_the_handler_runs() {
    let src = "onerror failure do\n    PRINT(\"handler\")\n    SLEEP(600000)\n    PRINT(\"never\")\nend\nPRINT(\"start\")\nx = 1 / 0\n";
    for debug in [false, true] {
        let host = Host::plain();
        native_host::set_next_host(host.clone());
        let h = exports::run_new(src, if debug { r#"{"debug":true}"# } else { "{}" }).unwrap();
        let code = exports::run_poll(h);
        assert!(code > 1000, "{debug}: sleeping in the handler ({code})");
        assert_eq!(exports::run_abort(h), 1);
        assert_eq!(exports::run_poll(h), DONE, "{debug}");
        assert_eq!(merged(&host), "start\nRuntime error: Runtime Error at line 7:5: Division by zero\nhandler\n", "{debug}");
        let outcome = exports::run_outcome(h).unwrap();
        assert!(outcome.contains(r#""positioned":"Runtime Error at line 7:5: Division by zero","line":7,"column":5"#), "{debug}: {outcome}");
        assert!(outcome.ends_with(r#"},"handler":{"kind":"stopped","value":{}}}"#), "{debug}: {outcome}");
        assert_eq!(exports::run_free(h), 1);
    }
}

// Reference: fixture 41_result_pattern (GET_BALANCE) over async external requests.
#[test]
fn externals_round_trip_through_requests() {
    let host = Host::plain();
    let mut answer = |_req: u32, json: &str| -> Option<(bool, String)> {
        let o = codec::parse_object(json, "request").unwrap();
        let f = Fields::new(&o, "request");
        assert_eq!(f.string("kind").unwrap(), Some("external"));
        assert_eq!(f.string("name").unwrap(), Some("GET_BALANCE"));
        let who = f.array("args").unwrap().unwrap()[0].as_str().unwrap().to_string();
        Some(match who.as_str() {
            "alice" => (true, "3000".to_string()),
            "bob" => (true, "0".to_string()),
            _ => (false, "account not found".to_string()),
        })
    };
    let src = "res = GET_BALANCE(\"alice\")\nPRINT(res.ok, res.value)\nres = GET_BALANCE(\"nobody\")\nPRINT(res.ok, res.value)\nmulti m do\n    thread a: GET_BALANCE(\"bob\")\n    thread b: GET_BALANCE(\"x\")\nend\nPRINT(m.a.value.value, m.b.value.value)";
    run_with(&host, src, r#"{"externals":["GET_BALANCE"]}"#, &mut answer, &mut |_, _| {});
    assert_eq!(merged(&host), "true 3000\nfalse account not found\n0 account not found\n");
}

// Integers inside ±(2^53 − 1) cross the ABI exactly and stay integers (spec v0.33.0): props, an
// external's arguments and result, a pause's snapshot; one past the range arrives as a decimal
// (Java `Values.adopt`), whose arithmetic does not overflow. Reference: the jar's
// `Engine.run(src, props)` with the props as `Long`s, `ECHO` returning its second argument and
// `PAST` the `Long` 2^53: the same two lines, ECHO sees `[9007199254740991, -9007199254740991]`
// (`Long`s), and `Runtime Error at line 4:5: Integer overflow: …` — `e.value` is an integer.
#[test]
fn integers_cross_the_abi_exactly() {
    let src = "e = ECHO(p, q)\nPRINT(p, q, r + 1, e.value, PAST().value + 1)\nPRINT(JSON_FORMAT([p, q, r, e.value]))\nx = e.value - 1\n";
    let error = r#"{"ok":false,"error":{"kind":"runtime","message":"Integer overflow: the result is outside ±9,007,199,254,740,991","positioned":"Runtime Error at line 4:5: Integer overflow: the result is outside ±9,007,199,254,740,991","line":4,"column":5,"sourceId":null}}"#;
    for debug in ["", r#","debug":{"breakpoints":[4]}"#] {
        let cfg = format!(r#"{{"props":{{"p":9007199254740991,"q":-9007199254740991,"r":9007199254740992}},"externals":["ECHO","PAST"]{debug}}}"#);
        let host = Host::plain();
        let (mut args, mut globals) = (Vec::new(), Vec::new());
        let mut answer = |_req: u32, json: &str| -> Option<(bool, String)> {
            let o = codec::parse_object(json, "request").unwrap();
            let f = Fields::new(&o, "request");
            if f.string("kind").unwrap() == Some("external") {
                args.push(codec::to_json(f.value("args").unwrap()).unwrap());
                let past = f.string("name").unwrap() == Some("PAST");
                return Some((true, if past { "9007199254740992" } else { "-9007199254740991" }.to_string()));
            }
            let snap = f.object("snapshot").unwrap().unwrap().clone();
            globals.push(codec::to_json(Fields::new(&snap, "snapshot").value("globals").unwrap()).unwrap());
            Some((true, "continue".to_string()))
        };
        let r = run_with(&host, src, &cfg, &mut answer, &mut |_, _| {});
        assert_eq!(
            merged(&host),
            "9007199254740991 -9007199254740991 9007199254740992 -9007199254740991 9007199254740992\n[9007199254740991,-9007199254740991,9007199254740992,-9007199254740991]\n",
            "{debug}"
        );
        assert_eq!(args, ["[9007199254740991,-9007199254740991]", "[]"], "{debug}");
        assert_eq!(r.outcome, error, "{debug}");
        // the pause at line 4 (props are not globals); the jar's JSON_FORMAT(e) gives the same text
        let paused: &[&str] = if debug.is_empty() { &[] } else { &[r#"{"e":{"status":"done","ok":true,"value":-9007199254740991}}"#] };
        assert_eq!(globals, paused, "{debug}");
    }
}

// A decimal literal past the double range reads as ±Infinity, as in Java (`DecimalAtom`), and
// arithmetic on it is `Number overflow` (spec v0.36.0). It crosses as `1e999` (ABI.md §Values):
// in the outcome, an external's arguments and a pause. Reference: the jar prints `Infinity
// -Infinity` for both scripts (the second with `{"n": -x}` in place of the external's call) and
// stops the second with `Runtime Error at line 5:5: Number overflow: the result is too large to
// represent`; its `--result-only` refuses the first result (`the result contains Infinity at
// result.1, which JSON cannot represent`).
#[test]
fn an_infinite_literal_crosses_as_1e999() {
    let big = format!("1{}.0", "0".repeat(400));
    let host = Host::plain();
    let r = run(&host, &format!("x = {big}\nPRINT(x, -x)\nreturn [x, -x]"), "{}");
    assert_eq!(merged(&host), "Infinity -Infinity\n");
    assert_eq!(r.outcome, r#"{"ok":true,"result":[1e999,-1e999],"returnValue":[1e999,-1e999],"hasExplicitReturn":true}"#);

    let host = Host::plain();
    let (mut args, mut globals) = (Vec::new(), Vec::new());
    let mut answer = |_req: u32, json: &str| -> Option<(bool, String)> {
        let o = codec::parse_object(json, "request").unwrap();
        let f = Fields::new(&o, "request");
        if f.string("kind").unwrap() == Some("external") {
            args.push(codec::to_json(f.value("args").unwrap()).unwrap());
            return Some((true, "1".to_string()));
        }
        let snap = f.object("snapshot").unwrap().unwrap().clone();
        globals.push(codec::to_json(Fields::new(&snap, "snapshot").value("globals").unwrap()).unwrap());
        Some((true, "continue".to_string()))
    };
    let src = format!("x = {big}\nPRINT(x, -x)\ne = ECHO({{\"n\": -x}})\ndebug\ny = x + 1\n");
    let r = run_with(&host, &src, r#"{"externals":["ECHO"],"debug":true}"#, &mut answer, &mut |_, _| {});
    assert_eq!(merged(&host), "Infinity -Infinity\n");
    assert_eq!(args, [r#"[{"n":-1e999}]"#]);
    assert_eq!(globals, [r#"{"x":1e999,"e":{"status":"done","ok":true,"value":1}}"#]);
    assert_eq!(
        r.outcome,
        r#"{"ok":false,"error":{"kind":"runtime","message":"Number overflow: the result is too large to represent","positioned":"Runtime Error at line 5:5: Number overflow: the result is too large to represent","line":5,"column":5,"sourceId":null}}"#
    );
}

/// An in-memory file system answering `call`s (the playground's virtual FS, minimal).
fn memory_fs() -> impl Fn(&str) -> Option<Vec<u8>> + Send + Sync {
    let files: Arc<Mutex<BTreeMap<String, String>>> = Arc::new(Mutex::new(BTreeMap::new()));
    move |req: &str| {
        let o = codec::parse_object(req, "call").ok()?;
        let f = Fields::new(&o, "call");
        let path = f.string("path").ok().flatten().unwrap_or("").to_string();
        let mut fs = lock(&files);
        let ok = |payload: &[u8]| {
            let mut v = vec![REPLY_OK];
            v.extend_from_slice(payload);
            Some(v)
        };
        let missing = || {
            let mut v = vec![REPLY_ERR];
            v.extend_from_slice(format!("{{\"kind\":\"NotFound\",\"message\":{}}}", quoted(&path)).as_bytes());
            Some(v)
        };
        match f.string("op").ok().flatten()? {
            "file.write" => {
                fs.insert(path.clone(), f.string("content").ok().flatten().unwrap_or("").to_string());
                ok(b"null")
            }
            "file.append" => {
                fs.entry(path.clone()).or_default().push_str(f.string("content").ok().flatten().unwrap_or(""));
                ok(b"null")
            }
            "file.read" => match fs.get(&path) {
                Some(c) => ok(quoted(c).as_bytes()),
                None => missing(),
            },
            "file.exists" => ok(if fs.contains_key(&path) { b"true" } else { b"false" }),
            "file.info" => match fs.get(&path) {
                Some(c) => ok(format!("{{\"type\":\"file\",\"size\":{},\"modified\":1700000000000}}", c.len()).as_bytes()),
                None => missing(),
            },
            "file.readAt" => match fs.get(&path) {
                Some(c) => {
                    let offset = f.integer("offset").ok().flatten().unwrap_or(0) as usize;
                    let length = f.integer("length").ok().flatten().unwrap_or(0) as usize;
                    let bytes = c.as_bytes();
                    let from = offset.min(bytes.len());
                    let to = (offset + length).min(bytes.len());
                    ok(&bytes[from..to])
                }
                None => missing(),
            },
            "env" => ok(if f.string("name").ok().flatten() == Some("USER") { b"\"player\"" } else { b"null" }),
            _ => missing(),
        }
    }
}

// Reference: the same script through the jar on a real temp dir (`/tmp/x.txt` → `p`):
// `true 3`, `two`, `[ 'one', 'two', 'three' ]`, `3`, `false`, `player fallback`.
#[test]
fn file_platform_over_host_calls() {
    let host = Host::new(memory_fs());
    let src = "p = \"/data/x.txt\"\nw = WRITE_FILE(p, \"one\\ntwo\\n\")\nAPPEND_FILE(p, \"three\")\nr = READ_LINES(p)\nPRINT(w.ok, LEN(r.value))\nPRINT(r.value.2)\nPRINT(FILE_LINES(p))\nPRINT(LEN(FILE_LINES(p)))\nPRINT(READ_FILE(\"/nope\").ok)\nPRINT(ENV(\"USER\"), ENV(\"NOPE\", \"fallback\"))";
    run(&host, src, "{}");
    assert_eq!(merged(&host), "true 3\ntwo\n[ 'one', 'two', 'three' ]\n3\nfalse\nplayer fallback\n");
}

/// A host directory like the one the jar ran `FILE_ERRORS_TEE` in — `sub/`, `full/a.txt`,
/// `closed/in.txt` in an unreadable `closed/`, `file.txt`, `locked.txt` (mode 000) and
/// `frozen.txt` (immutable: EPERM) — answering every failure as ABI.md §Calls asks: the kind and
/// the request's path (EPERM: `Other` with its C library text as the reason).
fn java_dir() -> impl Fn(&str) -> Option<Vec<u8>> + Send + Sync {
    |req: &str| {
        let o = codec::parse_object(req, "call").ok()?;
        let f = Fields::new(&o, "call");
        let raw = f.string("path").ok().flatten().unwrap_or("").to_string();
        let p = raw.split('/').filter(|s| !s.is_empty()).collect::<Vec<_>>().join("/");
        let (dirs, files) = (["sub", "full", "closed"], ["file.txt", "locked.txt", "frozen.txt", "full/a.txt", "closed/in.txt"]);
        let (dir, file) = (dirs.contains(&p.as_str()), files.contains(&p.as_str()));
        let under_file = files.iter().any(|f| p.starts_with(&format!("{f}/")));
        let hidden = p.starts_with("closed/"); // stat fails: Files.exists is false
        let parent_ok = p.rsplit_once('/').is_none_or(|(parent, _)| dirs.contains(&parent));
        let reply = |status: u8, payload: String| Some([&[status][..], payload.as_bytes()].concat());
        let fail = |kind: &str| reply(REPLY_ERR, format!("{{\"kind\":{},\"message\":{}}}", quoted(kind), quoted(&raw)));
        let frozen = || reply(REPLY_ERR, format!("{{\"kind\":\"Other\",\"message\":{},\"reason\":\"Operation not permitted\"}}", quoted(&raw)));
        let ok = |json: &str| reply(REPLY_OK, json.to_string());
        let exists = (dir || file) && !hidden;
        match f.string("op").ok().flatten()? {
            "file.exists" => ok(if exists { "true" } else { "false" }),
            "file.info" if exists => ok(&format!("{{\"type\":\"{}\",\"size\":6,\"modified\":1700000000000}}", if dir { "dir" } else { "file" })),
            "file.info" => fail("NotFound"),
            "file.read" | "file.readAt" if dir => fail("IsADirectory"),
            "file.write" | "file.append" | "file.delete" if dir => fail("IsADirectory"),
            _ if under_file => fail("NotADirectory"),
            "file.read" | "file.readAt" | "file.write" | "file.append" if hidden || p == "locked.txt" => fail("PermissionDenied"),
            "file.write" | "file.append" | "file.delete" if p == "frozen.txt" => frozen(),
            "file.read" if file => ok(&quoted("hello\n")),
            "file.read" | "file.readAt" | "file.delete" => fail("NotFound"),
            "file.write" | "file.append" if !parent_ok => fail("NotFound"),
            "file.mkdir" if file => fail("AlreadyExists"),
            "file.list" if file => fail("NotADirectory"),
            "file.list" if p == "closed" => fail("PermissionDenied"),
            "file.list" if dir => ok("[]"),
            "file.list" => fail("NotFound"),
            _ => ok("null"),
        }
    }
}

const FILE_ERRORS_TEE: &str = r#"PRINT("1", READ_FILE("nofile.txt"))
PRINT("2", READ_FILE("sub"))
PRINT("3", READ_FILE("file.txt/x"))
PRINT("4", READ_FILE("locked.txt"))
PRINT("5", READ_FILE("closed/in.txt"))
PRINT("6", WRITE_FILE("sub", "x"))
PRINT("7", WRITE_FILE("missingdir/x.txt", "x"))
PRINT("8", WRITE_FILE("file.txt/x", "x"))
PRINT("9", WRITE_FILE("locked.txt", "x"))
PRINT("10", APPEND_FILE("sub", "x"))
PRINT("11", APPEND_FILE("missingdir/x.txt", "x"))
PRINT("12", APPEND_FILE("locked.txt", "x"))
PRINT("13", DELETE_FILE("sub"))
PRINT("14", DELETE_FILE("full"))
PRINT("15", DELETE_FILE("nofile"))
PRINT("16", DELETE_FILE("file.txt/x"))
PRINT("17", MKDIR("file.txt"))
PRINT("19", MKDIR("sub"))
PRINT("20", FILE_INFO("nofile"))
PRINT("21", FILE_INFO("file.txt/x"))
PRINT("22", READ_LINES("nofile"))
PRINT("23", READ_LINES("sub"))
PRINT("24", READ_LINES("locked.txt"))
PRINT("25", LIST_DIR("file.txt"))
PRINT("26", LIST_DIR("nofile"))
PRINT("27", LIST_DIR("closed"))
PRINT("28", LIST_DIR_NAMES("file.txt"))
PRINT("29", LIST_DIR_NAMES("nofile"))
PRINT("30", READ_JSON_FILE("nofile"))
PRINT("31", READ_JSON_FILE("sub"))
PRINT("32", WRITE_JSON_FILE("sub", {}))
PRINT("33", WRITE_JSON_FILE("missingdir/x.json", {}))
PRINT("34", FILE_EXISTS("nofile"), FILE_EXISTS("closed/in.txt"))
PRINT("35", DELETE_FILE("locked.txt/x"))
x = READ_FILE("nofile.txt") otherwise e do
    PRINT("36", e.message)
    x = ""
end
PRINT("a", READ_FILE("missing//nofile.txt"))
PRINT("b", FILE_INFO("missing//nofile.txt"))
PRINT("c", DELETE_FILE("sub//"))
PRINT("d", WRITE_FILE("sub//", "x"))
PRINT("e", LIST_DIR("file.txt//"))
PRINT("f", READ_FILE("./nofile.txt"))
PRINT("g", WRITE_FILE("frozen.txt", "y"), APPEND_FILE("frozen.txt", "y"), DELETE_FILE("frozen.txt"))
"#;

// File errors name their reason, as the default platform words them (spec v0.27.0, Java 0.36.0).
// Reference: FILE_ERRORS_TEE through the jar in that directory (and `MKDIR("file.txt/x")`, which
// names the absolute path, left out); FILE_LINES words its own.
#[test]
fn file_errors_name_their_reason_like_the_jar() {
    let host = Host::new(java_dir());
    run(&host, FILE_ERRORS_TEE, "{}");
    let e = |n: &str, text: &str| format!("{n} {{ \"status\": 'error', \"ok\": false, \"value\": '{text}' }}\n");
    let expected = [
        e("1", "No such file or directory: nofile.txt"),
        e("2", "Is a directory"),
        e("3", "Not a directory: file.txt/x"),
        e("4", "Permission denied: locked.txt"),
        e("5", "Permission denied: closed/in.txt"),
        e("6", "Is a directory: sub"),
        e("7", "No such file or directory: missingdir/x.txt"),
        e("8", "Not a directory: file.txt/x"),
        e("9", "Permission denied: locked.txt"),
        e("10", "Is a directory: sub"),
        e("11", "No such file or directory: missingdir/x.txt"),
        e("12", "Permission denied: locked.txt"),
        e("13", "is a directory: sub"),
        e("14", "is a directory: full"),
        e("15", "No such file or directory: nofile"),
        e("16", "Not a directory: file.txt/x"),
        e("17", "File exists: file.txt"),
        "19 { \"status\": 'done', \"ok\": true, \"value\": {} }\n".to_string(),
        e("20", "No such file or directory: nofile"),
        e("21", "No such file or directory: file.txt/x"),
        e("22", "No such file or directory: nofile"),
        e("23", "Is a directory"),
        e("24", "Permission denied: locked.txt"),
        e("25", "Not a directory: file.txt"),
        e("26", "No such file or directory: nofile"),
        e("27", "Permission denied: closed"),
        e("28", "Not a directory: file.txt"),
        e("29", "No such file or directory: nofile"),
        e("30", "No such file or directory: nofile"),
        e("31", "Is a directory"),
        e("32", "Is a directory: sub"),
        e("33", "No such file or directory: missingdir/x.json"),
        "34 false false\n".to_string(),
        e("35", "Not a directory: locked.txt/x"),
        "36 No such file or directory: nofile.txt\n".to_string(),
        e("a", "No such file or directory: missing/nofile.txt"),
        e("b", "No such file or directory: missing//nofile.txt"),
        e("c", "is a directory: sub//"),
        e("d", "Is a directory: sub"),
        e("e", "Not a directory: file.txt"),
        e("f", "No such file or directory: ./nofile.txt"),
        format!("g {}", ["Operation not permitted: frozen.txt"; 3].map(|t| format!("{{ \"status\": 'error', \"ok\": false, \"value\": '{t}' }}")).join(" ")) + "\n",
    ]
    .concat();
    assert_eq!(merged(&host), expected);
    // FILE_LINES words its own (the jar: `FILE_LINES() cannot read 'nofile': no such file`, …)
    for (path, why) in [("nofile", "no such file"), ("file.txt/x", "no such file"), ("locked.txt", "permission denied"), ("sub", "it is a directory"), ("closed/in.txt", "no such file")] {
        let host = Host::new(java_dir());
        let r = run(&host, &format!("x = FILE_LINES(\"{path}\")"), "{}");
        let positioned = format!("Runtime Error at line 1:5: FILE_LINES() cannot read '{path}': {why}");
        assert!(r.outcome.contains(&format!("\"positioned\":{}", quoted(&positioned))), "{path}: {}", r.outcome);
    }
}

// Reference: fixtures 133_import_modules and 200_nested_imports (resolver over tests/fixtures).
// The host is asked for the imports of the modules too, and once for each id and version asked for
// (spec v0.47.0).
#[test]
fn imports_through_the_host_resolver() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../propertee-core/tests/fixtures");
    for (name, requests) in [
        ("133_import_modules", vec!["util.file", "util.file.1"]),
        ("200_nested_imports", vec!["shop.invoice", "shop.settings", "shop.text", "shop.text.1"]),
    ] {
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let (log, dir) = (std::sync::Arc::clone(&asked), fixtures.clone());
        let host = Host::new(move |req: &str| {
            let o = codec::parse_object(req, "call").ok()?;
            let f = Fields::new(&o, "call");
            assert_eq!(f.string("op").ok().flatten(), Some("module.resolve"));
            let id = f.string("moduleId").ok().flatten()?;
            let version = f.integer("version").ok().flatten();
            log.lock().unwrap().push(version.map_or_else(|| id.to_string(), |v| format!("{id}.{v}")));
            let latest = matches!(id, "util.file" | "shop.text").then_some(2);
            let version = version.or(latest);
            let file = version.map_or_else(|| id.replace('.', "/"), |v| format!("{}.{v}", id.replace('.', "/")));
            let source = std::fs::read_to_string(dir.join(format!("{file}.tee"))).ok()?;
            let version = version.map_or_else(|| "null".to_string(), |v| v.to_string());
            let mut v = vec![REPLY_OK];
            v.extend_from_slice(
                format!(
                    "{{\"moduleId\":\"{id}\",\"version\":{version},\"sourceId\":\"fixture:{file}.tee\",\"source\":{}}}",
                    quoted(&source)
                )
                .as_bytes(),
            );
            Some(v)
        });
        let src = std::fs::read_to_string(fixtures.join(format!("{name}.tee"))).unwrap();
        let expected = std::fs::read_to_string(fixtures.join(format!("{name}.expected"))).unwrap();
        // the error that ends fixture 200 is in the outcome; the glue is what prints it
        let (printed, error) = expected.split_once("Runtime error: ").unwrap_or((&expected, ""));
        let r = run(&host, &src, r#"{"modules":true}"#);
        assert_eq!(merged(&host), printed, "{name}");
        assert_eq!(r.outcome.contains("\"ok\":true"), error.is_empty(), "{name}: {}", r.outcome);
        assert!(error.is_empty() || r.outcome.contains(&format!("\"positioned\":{}", quoted(error.trim_end()))), "{}", r.outcome);
        let mut asked = asked.lock().unwrap().clone();
        asked.sort();
        assert_eq!(asked, requests, "{name}");
    }
}

// An error in a module's import names that module's source in the run's outcome, and a circle of
// modules is refused before the first statement (spec v0.47.0).
#[test]
fn an_import_error_inside_a_module_names_its_source() {
    for (b, message) in [
        ("import a as back\n", "Circular import: a -> b -> a"),
        ("import none as n\n", "Module 'none' was not found"),
    ] {
        let host = Host::new(move |req: &str| {
            let o = codec::parse_object(req, "call").ok()?;
            let id = Fields::new(&o, "call").string("moduleId").ok().flatten().map(str::to_string)?;
            let source = match id.as_str() {
                "a" => "\n  import b as b\n",
                "b" => b,
                _ => return Some([&[REPLY_OK], &b"null"[..]].concat()),
            };
            let mut v = vec![REPLY_OK];
            v.extend_from_slice(
                format!("{{\"moduleId\":\"{id}\",\"version\":null,\"sourceId\":\"lib/{id}.tee\",\"source\":{}}}", quoted(source))
                    .as_bytes(),
            );
            Some(v)
        });
        let r = run(&host, "import a as a\nPRINT(\"not reached\")\n", r#"{"modules":true}"#);
        let positioned = format!("Runtime Error at lib/b.tee line 1:1: {message}");
        assert!(r.outcome.contains(&format!("\"positioned\":{}", quoted(&positioned))), "{}", r.outcome);
        assert_eq!(merged(&host), "");
    }
}

// Reference: t14_http.tee through the jar against a local server (`python3 -m http.server`,
// which names the header `Content-type`): `true 200 1 application/json`, `false 404`,
// `false 0 HTTP request failed: Connection refused`.
#[test]
fn http_through_requests() {
    let host = Host::plain();
    let mut answer = |_req: u32, json: &str| -> Option<(bool, String)> {
        let o = codec::parse_object(json, "request").unwrap();
        let f = Fields::new(&o, "request");
        assert_eq!((f.string("kind").unwrap(), f.string("method").unwrap()), (Some("http"), Some("GET")));
        assert_eq!(f.integer("timeoutMs").unwrap(), Some(30_000));
        Some(match f.string("url").unwrap().unwrap() {
            "http://127.0.0.1:18765/data.json" => {
                (true, r#"{"status":200,"body":"{\"n\":1}","headers":{"Content-type":"application/json"}}"#.to_string())
            }
            "http://127.0.0.1:18765/missing.json" => (true, r#"{"status":404,"body":"","headers":{}}"#.to_string()),
            _ => (false, "Connection refused".to_string()),
        })
    };
    let src = "res = HTTP_GET(\"http://127.0.0.1:18765/data.json\")\nPRINT(res.ok, res.value.status, JSON_PARSE(res.value.body).value.n, res.value.headers.\"Content-type\")\nr2 = HTTP_GET(\"http://127.0.0.1:18765/missing.json\")\nPRINT(r2.ok, r2.value.status)\nr3 = HTTP_GET(\"http://127.0.0.1:1/x\")\nPRINT(r3.ok, r3.value.status, r3.value.body)";
    run_with(&host, src, "{}", &mut answer, &mut |_, _| {});
    assert_eq!(merged(&host), "true 200 1 application/json\nfalse 404\nfalse 0 HTTP request failed: Connection refused\n");
}

// Reference: t10_random.tee — the catalog's error texts through the host-seeded RANDOM.
#[test]
fn random_keeps_the_catalog_semantics() {
    let host = Host::plain();
    let src = "r = RANDOM()\nPRINT(r >= 0, r < 1)\nn = RANDOM(5, 7)\nPRINT(n >= 5, n <= 7, TYPE_OF(n))\nmulti m do\n    thread a: RANDOM(1)\n    thread b: RANDOM(\"x\", 2)\nend\nPRINT(m.a.value)\nPRINT(m.b.value)";
    run(&host, src, "{}");
    assert_eq!(
        merged(&host),
        "true true\ntrue true number\n[THREAD ERROR] Runtime Error at line 6:15: RANDOM() requires zero or two arguments\n[THREAD ERROR] Runtime Error at line 7:15: RANDOM() requires numeric arguments\nRuntime Error at line 6:15: RANDOM() requires zero or two arguments\nRuntime Error at line 7:15: RANDOM() requires numeric arguments\n"
    );
}

// An endless computation is sliced by the poll budget and stops at the abort.
#[test]
fn abort_mid_computation() {
    let host = Host::plain();
    let mut hook = |h: u32, polls: usize| {
        if polls == 5 {
            assert_eq!(exports::run_abort(h), 1);
        }
    };
    let r = run_with(&host, "i = 0\nloop true infinite do\n    i = i + 1\nend", r#"{"pollBudget":1000}"#, &mut |_, _| None, &mut hook);
    assert_eq!(r.code, ABORTED);
    assert!(r.yields >= 4, "the budget sliced the loop ({} yields)", r.yields);
    assert_eq!(r.outcome, r#"{"ok":false,"error":{"kind":"aborted","message":"Run aborted"}}"#);
}

// An abort during a long SLEEP ends the run at once.
#[test]
fn abort_during_sleep() {
    let host = Host::plain();
    native_host::set_next_host(host.clone());
    let h = exports::run_new("PRINT(\"start\")\nSLEEP(600000)\nPRINT(\"never\")", "{}").unwrap();
    let code = exports::run_poll(h);
    assert!(code > 1000, "sleeping ({code})");
    assert_eq!(exports::run_abort(h), 1);
    let started = Instant::now();
    assert_eq!(exports::run_poll(h), ABORTED);
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(merged(&host), "start\n");
    assert_eq!(exports::run_free(h), 1);
}

/// The snapshot fields the debugger tests look at.
fn paused_at(json: &str) -> (u32, u32, String, usize, String) {
    let o = codec::parse_object(json, "request").unwrap();
    let snap = Fields::new(&o, "request").object("snapshot").unwrap().unwrap().clone();
    let f = Fields::new(&snap, "snapshot");
    let stack = f.array("callStack").unwrap().unwrap().len();
    let vars = codec::to_json(f.value("vars").unwrap()).unwrap();
    (
        f.integer("line").unwrap().unwrap() as u32,
        f.integer("column").unwrap().unwrap() as u32,
        f.string("statement").unwrap().unwrap().to_string(),
        stack,
        vars,
    )
}

// Reference: `:debug t12_debug.tee` then `:s :s :s :vars :c` in the jar's REPL:
// `at line 1:1: x = 1` → 2:1 `function f(n) do …` → 6:1 `z = f(x)` → 3:5 `y = n * 2` (in f, n = 1) →
// `z 2`.
#[test]
fn debug_run_steps_through_host_answers() {
    let host = Host::plain();
    let mut stops = Vec::new();
    let mut answer = |_req: u32, json: &str| -> Option<(bool, String)> {
        stops.push(paused_at(json));
        Some((true, if stops.len() < 4 { "step_into" } else { "continue" }.to_string()))
    };
    let src = "x = 1\nfunction f(n) do\n    y = n * 2\n    return y\nend\nz = f(x)\nPRINT(\"z\", z)";
    let r = run_with(&host, src, r#"{"debug":{"pauseAtEntry":true}}"#, &mut answer, &mut |_, _| {});
    assert_eq!(
        stops,
        vec![
            (1, 1, "x = 1".to_string(), 0, "{}".to_string()),
            (2, 1, "function f(n) do …".to_string(), 0, "{}".to_string()),
            (6, 1, "z = f(x)".to_string(), 0, "{}".to_string()),
            (3, 5, "y = n * 2".to_string(), 1, "{\"n\":1}".to_string()),
        ]
    );
    assert_eq!(merged(&host), "z 2\n");
    assert_eq!(r.code, DONE);
    assert!(r.outcome.starts_with("{\"ok\":true,"), "{}", r.outcome);
}

// `debug` statements and breakpoints stop a debug run; `quit` ends it (Java `DebugQuit`).
#[test]
fn debug_statement_breakpoint_and_quit() {
    let host = Host::plain();
    let mut lines = Vec::new();
    let mut answer = |_req: u32, json: &str| -> Option<(bool, String)> {
        lines.push(paused_at(json).0);
        Some((true, if lines.len() == 1 { "continue" } else { "quit" }.to_string()))
    };
    let src = "x = 1\ndebug\nPRINT(\"after\", x)\ny = 2\nPRINT(\"never\")";
    let r = run_with(&host, src, r#"{"debug":{"breakpoints":[4]}}"#, &mut answer, &mut |_, _| {});
    assert_eq!(lines, vec![2, 4]);
    assert_eq!(merged(&host), "after 1\n");
    assert_eq!(r.outcome, r#"{"ok":false,"error":{"kind":"debugQuit","message":"Run aborted from the debugger"}}"#);
}

// Reference: the jar's `-i` debugger (`:c` at the pause, 3 runs) and its DAP without a variables
// request: `debug at line 4:1`, then `Runtime error: Runtime Error at line 6:1: FILE_LINES()
// cannot read 'w.txt': it was rewritten after FILE_LINES() was called — call FILE_LINES() again`.
// The jar's DAP reads the array in place when the client asks for the variables (`[ 'a', 'b' ]`,
// and the loop then prints a and b); the snapshot, which the host gets at every pause, reads no
// file: the array stays unread and shows as a marker, also inside a container.
#[test]
fn a_pause_reads_no_file_lines_array() {
    let src = "WRITE_FILE(\"/w.txt\", \"a\\nb\\n\")\nx = FILE_LINES(\"/w.txt\")\no = {\"f\": x, \"n\": LEN(x)}\ndebug\nWRITE_FILE(\"/w.txt\", \"c\\n\")\nloop l in x do\n    PRINT(l)\nend";
    let error = r#"{"ok":false,"error":{"kind":"runtime","message":"FILE_LINES() cannot read '/w.txt': it was rewritten after FILE_LINES() was called — call FILE_LINES() again","positioned":"Runtime Error at line 6:1: FILE_LINES() cannot read '/w.txt': it was rewritten after FILE_LINES() was called — call FILE_LINES() again","line":6,"column":1,"sourceId":null}}"#;
    let reads = Arc::new(Mutex::new(0usize));
    let counting = |reads: &Arc<Mutex<usize>>| {
        let (fs, reads) = (memory_fs(), reads.clone());
        Host::new(move |req: &str| {
            *lock(&reads) += usize::from(req.contains(r#""op":"file.readAt""#));
            fs(req)
        })
    };
    // the same run without a debugger: the reads the script itself makes
    let plain = Arc::new(Mutex::new(0usize));
    assert_eq!(run(&counting(&plain), src, "{}").outcome, error);
    let host = counting(&reads);
    let mut globals = Vec::new();
    let mut answer = |_req: u32, json: &str| -> Option<(bool, String)> {
        let o = codec::parse_object(json, "request").unwrap();
        let snap = Fields::new(&o, "request").object("snapshot").unwrap().unwrap().clone();
        globals.push(codec::to_json(Fields::new(&snap, "snapshot").value("globals").unwrap()).unwrap());
        Some((true, "continue".to_string()))
    };
    let r = run_with(&host, src, r#"{"debug":true}"#, &mut answer, &mut |_, _| {});
    let marker = "<lines of '/w.txt', not read yet>";
    assert_eq!(globals, vec![format!(r#"{{"x":"{marker}","o":{{"f":"{marker}","n":2}}}}"#)]);
    // no read at the pause, so the run goes on as without it (the array streams and fails)
    assert_eq!((merged(&host), r.outcome), (String::new(), error.to_string()));
    assert_eq!(*lock(&reads), *lock(&plain), "the pause read the file");
}

/// A stop as the jar's debug console prints it: `[f returned v, …] line:column statement`.
fn stop_text(json: &str) -> String {
    let o = codec::parse_object(json, "request").unwrap();
    let snap = Fields::new(&o, "request").object("snapshot").unwrap().unwrap().clone();
    let f = Fields::new(&snap, "snapshot");
    let mut text = String::new();
    for ret in f.array("returns").unwrap().unwrap() {
        let ret = ret.as_object().unwrap().snapshot();
        let r = Fields::new(&ret, "returns[]");
        text.push_str(&format!("{} returned {} ", r.string("function").unwrap().unwrap(), codec::to_json(r.value("value").unwrap()).unwrap()));
    }
    let (line, column, statement, _, _) = paused_at(json);
    text.push_str(&format!("{line}:{column} {statement}"));
    text
}

/// Drive a debug run of `src` answering its stops with `answers` in order; returns the stops.
fn debug_with(host: &Arc<Host>, src: &str, cfg: &str, answers: &[&str]) -> (Vec<String>, Ran) {
    let mut stops = Vec::new();
    let mut answer = |_req: u32, json: &str| -> Option<(bool, String)> {
        stops.push(stop_text(json));
        Some((true, answers.get(stops.len() - 1).copied().unwrap_or("continue").to_string()))
    };
    let r = run_with(host, src, cfg, &mut answer, &mut |_, _| {});
    (stops, r)
}

const STEPS_TEE: &str = "function f(n) do\n    y = n * 2\n    return y\nend\na = f(1)\nb = f(2)\nPRINT(a + b)\n";

// Reference: `:debug steps.tee` then `:n :s :r :n :c` in the jar's REPL — `at line 1:1: function
// f(n) do …`, `at line 5:1: a = f(1)`, `at line 2:5: y = n * 2`, `f returned 2` + `at line 6:1:
// b = f(2)`, `f returned 4` + `at line 7:1: PRINT(a + b)`, then `6`.
#[test]
fn debug_steps_over_into_and_out_like_the_jar() {
    let host = Host::plain();
    let (stops, r) = debug_with(&host, STEPS_TEE, r#"{"debug":{"pauseAtEntry":true}}"#, &["step_over", "step_into", "step_out", "step_over", "continue"]);
    assert_eq!(stops, ["1:1 function f(n) do …", "5:1 a = f(1)", "2:5 y = n * 2", "f returned 2 6:1 b = f(2)", "f returned 4 7:1 PRINT(a + b)"]);
    assert_eq!(merged(&host), "6\n");
    // the trailing bare expression `PRINT(a + b)` is the session's echo: `{}`
    assert_eq!(r.outcome, r#"{"ok":true,"result":{},"echo":{}}"#);
}

// Reference: `:debug steps.tee` then `:s` eight times in the jar's REPL.
#[test]
fn debug_steps_into_every_call_like_the_jar() {
    let host = Host::plain();
    let (stops, _) = debug_with(&host, STEPS_TEE, r#"{"debug":{"pauseAtEntry":true}}"#, &["step_into"; 8]);
    assert_eq!(
        stops,
        [
            "1:1 function f(n) do …",
            "5:1 a = f(1)",
            "2:5 y = n * 2",
            "3:5 return y",
            "f returned 2 6:1 b = f(2)",
            "2:5 y = n * 2",
            "3:5 return y",
            "f returned 4 7:1 PRINT(a + b)",
        ]
    );
    assert_eq!(merged(&host), "6\n");
}

// The glue's Stop on a paused debug run answers the pause with `quit` and aborts the run: the
// run ends as a debugger quit, whichever arrives first. An abort alone does not release a pause
// (the paused fiber keeps the baton); the answer that finally comes then meets the abort.
#[test]
fn abort_while_paused_in_the_debugger() {
    for order in ["quit, abort", "abort, quit", "abort, continue"] {
        let host = Host::plain();
        native_host::set_next_host(host.clone());
        let h = exports::run_new("x = 1\nPRINT(\"never\")", r#"{"debug":{"pauseAtEntry":true}}"#).unwrap();
        assert_eq!(exports::run_poll(h), WAIT_HOST, "{order}");
        let (req, _) = lock(&host.requests)[0].clone();
        let answer = if order.ends_with("continue") { "continue" } else { "quit" };
        if order.starts_with("quit") {
            assert_eq!(exports::host_complete(h, req, true, answer.as_bytes()), 1);
            assert_eq!(exports::run_abort(h), 1);
        } else {
            assert_eq!(exports::run_abort(h), 1);
            assert_eq!(exports::run_poll(h), WAIT_HOST, "{order}: an abort does not release the pause");
            assert_eq!(exports::host_complete(h, req, true, answer.as_bytes()), 1);
        }
        let code = exports::run_poll(h);
        let outcome = exports::run_outcome(h).unwrap();
        let want = if answer == "quit" {
            (DONE, r#"{"ok":false,"error":{"kind":"debugQuit","message":"Run aborted from the debugger"}}"#)
        } else {
            (ABORTED, r#"{"ok":false,"error":{"kind":"aborted","message":"Run aborted"}}"#)
        };
        assert_eq!((code, outcome.as_str()), want, "{order}");
        assert_eq!(merged(&host), "", "{order}");
        assert_eq!(exports::run_free(h), 1);
    }
}

// Breakpoints of an imported source (`sourceBreakpoints`, keyed by the module's source id) pause
// inside the module; the snapshot names that source and the call site in the entry script.
#[test]
fn module_breakpoints_pause_in_the_imported_source() {
    let host = Host::new(|req: &str| {
        let o = codec::parse_object(req, "call").ok()?;
        assert_eq!(Fields::new(&o, "call").string("op").ok().flatten(), Some("module.resolve"));
        let source = "function f(n) do\n    x = n + 1\n    return x\nend\n";
        let mut v = vec![REPLY_OK];
        v.extend_from_slice(format!("{{\"moduleId\":\"m\",\"version\":null,\"sourceId\":\"lib/m.tee\",\"source\":{}}}", quoted(source)).as_bytes());
        Some(v)
    });
    let mut snaps = Vec::new();
    let mut answer = |_req: u32, json: &str| -> Option<(bool, String)> {
        let o = codec::parse_object(json, "request").unwrap();
        let snap = Fields::new(&o, "request").object("snapshot").unwrap().unwrap().clone();
        let f = Fields::new(&snap, "snapshot");
        let mut stop = format!(
            "{} {} {}:{} {}",
            f.string("reason").unwrap().unwrap(),
            f.string("sourceId").unwrap().unwrap(),
            f.integer("line").unwrap().unwrap(),
            f.integer("column").unwrap().unwrap(),
            codec::to_json(f.value("vars").unwrap()).unwrap(),
        );
        for site in f.array("callStack").unwrap().unwrap() {
            let site = site.as_object().unwrap().snapshot();
            let site = Fields::new(&site, "site");
            stop.push_str(&format!(
                " < {} at {} {}:{}",
                site.string("function").unwrap().unwrap(),
                site.string("sourceId").unwrap().unwrap(),
                site.integer("line").unwrap().unwrap(),
                site.integer("column").unwrap().unwrap()
            ));
        }
        snaps.push(stop);
        Some((true, "continue".to_string()))
    };
    let cfg = r#"{"modules":true,"sourceId":"main.tee","debug":{"breakpoints":[2],"sourceBreakpoints":{"lib/m.tee":[3]}}}"#;
    run_with(&host, "import m as m\nv = m::f(41)\nPRINT(v)", cfg, &mut answer, &mut |_, _| {});
    assert_eq!(snaps, ["breakpoint main.tee 2:1 {}", "breakpoint lib/m.tee 3:5 {\"n\":41,\"x\":42} < f at main.tee 2:5"]);
    assert_eq!(merged(&host), "42\n");
}

// Breakpoints can change while the run is paused (the playground's gutter clicks).
#[test]
fn breakpoints_change_live() {
    let host = Host::plain();
    let mut lines = Vec::new();
    let handle = std::cell::Cell::new(0u32);
    let mut answer = |_req: u32, json: &str| -> Option<(bool, String)> {
        lines.push(paused_at(json).0);
        if lines.len() == 1 {
            assert_eq!(exports::run_breakpoints(handle.get(), r#"{"breakpoints":[3]}"#).unwrap(), 1);
        }
        Some((true, "continue".to_string()))
    };
    let mut hook = |h: u32, _| handle.set(h);
    run_with(&host, "a = 1\nb = 2\nc = 3\nPRINT(a + b + c)", r#"{"debug":{"pauseAtEntry":true}}"#, &mut answer, &mut hook);
    assert_eq!(lines, vec![1, 3]);
    assert_eq!(merged(&host), "6\n");
}

// The call-depth limit of every run (config.rs DEFAULT_MAX_CALL_DEPTH, the core's 64, Java 0.47.0;
// `cfg.maxCallDepth`): the call one level too deep fails at its call site. Reference: the jar —
// `return f(63)` gives 63, `f(64)` and `f(100000)` give `Runtime Error at line 3:16: Function calls
// exceeded maximum depth (64). Check for a function that calls itself without end.`
#[test]
fn call_depth_limit_applies_to_every_run() {
    let binary = "function f(n) do\n    if n == 0 then return 0 end\n    return 1 + f(n - 1)\nend\n";
    let depth = crate::config::DEFAULT_MAX_CALL_DEPTH;
    assert_eq!(depth, 64);
    let host = Host::plain();
    let r = run(&host, &format!("{binary}return f({})", depth - 1), "{}");
    assert_eq!(r.outcome, format!(r#"{{"ok":true,"result":{0},"returnValue":{0},"hasExplicitReturn":true}}"#, depth - 1));
    for (cfg, limit) in [("{}".to_string(), depth), (r#"{"maxCallDepth":10}"#.to_string(), 10), (r#"{"debug":true}"#.to_string(), depth)] {
        let host = Host::plain();
        let r = run(&host, &format!("{binary}PRINT(\"start\")\nPRINT(f(100000))"), &cfg);
        assert_eq!(merged(&host), "start\n", "{cfg}");
        let want = format!(
            "Runtime Error at line 3:16: Function calls exceeded maximum depth ({limit}). Check for a function that calls itself without end."
        );
        assert!(r.outcome.contains(&format!(r#""positioned":"{want}","line":3,"column":16"#)), "{cfg}: {}", r.outcome);
    }
}

// `cfg.stackBudget` reaches every run: a recursion stops at the stack budget (at a depth below the
// count limit) with the positioned depth error at its call site, naming the depth it reached, in
// a Run and a debug run; `0` leaves only the count. (On wasm32 the budget is on by default;
// natively it is opt-in.)
#[test]
fn stack_budget_applies_to_every_run() {
    let blocks = format!(
        "function f(n) do\n    if n == 0 then return 0 end\n{}    x = f(n - 1)\n{}    return x + 1\nend\n",
        "    if true then\n".repeat(10),
        "    end\n".repeat(10)
    );
    for debug in ["", r#","debug":true"#] {
        let host = Host::plain();
        let r = run(&host, &format!("{blocks}PRINT(f(100000))"), &format!(r#"{{"stackBudget":65536,"maxCallDepth":100000{debug}}}"#));
        let depth: u32 = r
            .outcome
            .split("Function calls exceeded maximum depth (")
            .nth(1)
            .and_then(|rest| rest.split(')').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("{debug}: {}", r.outcome));
        assert!((1..1000).contains(&depth), "{debug}: stopped by the budget at {depth}");
        assert!(r.outcome.contains(r#""line":13,"column":9"#), "{debug}: the call site: {}", r.outcome);
        let host = Host::plain();
        let r = run(&host, &format!("{blocks}PRINT(f(100000))"), &format!(r#"{{"stackBudget":0,"maxCallDepth":20{debug}}}"#));
        assert!(r.outcome.contains("Function calls exceeded maximum depth (20). Check"), "{debug}: {}", r.outcome);
    }
}

// Every run gets the poll budget: a long loop returns to the host many times.
#[test]
fn poll_budget_applies_to_every_run() {
    let host = Host::plain();
    let r = run(&host, "i = 0\nloop i < 50000 infinite do\n    i = i + 1\nend\nPRINT(i)", r#"{"pollBudget":100}"#);
    assert_eq!(merged(&host), "50000\n");
    assert!(r.yields > 100, "{} yields", r.yields);
}
