//! `HTTP` / `HTTP_GET` / `HTTP_POST` (Java `Builtins.registerHttp`): Java
//! `interpreter/FacadeHttpBuiltinTest` against a fake platform that plays the test's server, and
//! `builtin::http::{build_request, try_build_request, response_value}` directly — the argument
//! rules, the `header` alias, header values as Java's `String.valueOf`, JSON bodies, the timeout
//! option and the Result shapes.

#[path = "builtins_support.rs"]
mod support;

use propertee_core::builtin::http::{build_request, response_value, try_build_request};
use propertee_core::builtin::{BuiltinsConfig, Kind};
use propertee_core::host::{DirEntry, FileStat, HttpRequest, HttpResponse, PlatformProvider};
use propertee_core::task::UnsupportedTaskRunner;
use propertee_core::value::Value;
use std::io;
use std::sync::{Arc, Mutex};
use support::*;

type Handler = Box<dyn Fn(&HttpRequest) -> Result<HttpResponse, String> + Send + Sync>;

/// A platform whose HTTP is a handler (the test's "server"); no files.
struct HttpFake {
    handler: Handler,
    seen: Mutex<Vec<HttpRequest>>,
}

fn no_files() -> io::Error {
    io::Error::other("no files here")
}

impl PlatformProvider for HttpFake {
    fn env(&self, _: &str) -> Option<String> {
        None
    }
    fn file_exists(&self, _: &str) -> bool {
        false
    }
    fn mkdir(&self, _: &str) -> io::Result<()> {
        Err(no_files())
    }
    fn write_file(&self, _: &str, _: &str) -> io::Result<()> {
        Err(no_files())
    }
    fn append_file(&self, _: &str, _: &str) -> io::Result<()> {
        Err(no_files())
    }
    fn read_lines(&self, _: &str, _: u64, _: u64) -> io::Result<Vec<String>> {
        Err(no_files())
    }
    fn file_info(&self, _: &str) -> io::Result<FileStat> {
        Err(no_files())
    }
    fn list_dir(&self, _: &str) -> io::Result<Vec<DirEntry>> {
        Err(no_files())
    }
    fn delete_file(&self, _: &str) -> io::Result<()> {
        Err(no_files())
    }
    fn read_at(&self, _: &str, _: u64, _: &mut [u8]) -> io::Result<Option<usize>> {
        Err(no_files())
    }
    fn http_request(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        self.seen.lock().unwrap().push(request.clone());
        (self.handler)(request)
    }
}

fn respond(status: i32, body: &str) -> Result<HttpResponse, String> {
    Ok(HttpResponse { status, body: body.to_string(), headers: vec![("Content-Length".into(), body.len().to_string())] })
}

fn header<'a>(r: &'a HttpRequest, name: &str) -> &'a str {
    r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map_or("null", |(_, v)| v.as_str())
}

/// The handlers of FacadeHttpBuiltinTest's server, at `http://127.0.0.1:8080`.
fn server(r: &HttpRequest) -> Result<HttpResponse, String> {
    match r.url.as_str() {
        "http://127.0.0.1:8080/hello" => respond(200, "hello-body"),
        "http://127.0.0.1:8080/echo" if r.method == "POST" && header(r, "RUN-ID") == "null" => {
            respond(201, &format!("got:{}", r.body.clone().unwrap_or_default()))
        }
        "http://127.0.0.1:8080/echo" => respond(
            200,
            &format!("body={}|ct={}|runId={}", r.body.clone().unwrap_or_default(), header(r, "Content-type"), header(r, "RUN-ID")),
        ),
        "http://127.0.0.1:8080/notfound" => respond(404, "nope"),
        _ => Err("HTTP request failed: Connection refused".to_string()),
    }
}

fn http_builtins() -> (propertee_core::builtin::Builtins, Arc<HttpFake>) {
    let fake = Arc::new(HttpFake { handler: Box::new(server), seen: Mutex::new(Vec::new()) });
    let b = propertee_core::builtin::Builtins::standard(BuiltinsConfig {
        platform: fake.clone(),
        task_runner: Arc::new(UnsupportedTaskRunner),
        clock: Arc::new(FakeClock::new(0, 0)),
        run_id: None,
        file_lines_load_limit: 0,
        file_lines_max_line: 0,
        abort: None,
    });
    (b, fake)
}

/// PRINT-style "ok status body" of a Result (`res.ok`, `res.value.status`, `res.value.body`).
fn summary(v: &Value) -> String {
    let o = v.as_object().unwrap();
    let value = o.get("value").unwrap().as_object().unwrap().clone();
    format!("{} {} {}", display(&o.get("ok").unwrap()), display(&value.get("status").unwrap()), display(&value.get("body").unwrap()))
}

#[test]
fn http_builtins_cover_get_post_status_and_transport_failure() {
    let (b, _) = http_builtins();
    let base = "http://127.0.0.1:8080";
    assert_eq!(summary(&call(&b, "HTTP_GET", vec![s(&format!("{base}/hello"))])), "true 200 hello-body");
    assert_eq!(summary(&call(&b, "HTTP_POST", vec![s(&format!("{base}/echo")), s("payload42")])), "true 201 got:payload42");
    assert_eq!(summary(&call(&b, "HTTP_GET", vec![s(&format!("{base}/notfound"))])), "false 404 nope");
    assert_eq!(summary(&call(&b, "HTTP", vec![s("GET"), s(&format!("{base}/hello"))])), "true 200 hello-body");
    let bad = call(&b, "HTTP_GET", vec![s("http://127.0.0.1:1/nope")]);
    assert_eq!(summary(&bad), "false 0 HTTP request failed: Connection refused");
    assert_eq!(show(&bad), r#"R{"status":"error","ok":false,"value":{"status":0,"body":"HTTP request failed: Connection refused","headers":{}}}"#);
}

#[test]
fn post_object_body_is_json_and_header_alias_is_accepted() {
    let (b, fake) = http_builtins();
    let res = call(
        &b,
        "HTTP_POST",
        vec![s("http://127.0.0.1:8080/echo"), j(r#"{"test":"ok"}"#), j(r#"{"header":{"Content-type":"application/json","RUN-ID":"r123"}}"#)],
    );
    let value = res.as_object().unwrap().get("value").unwrap().as_object().unwrap().get("body").unwrap();
    assert_eq!(format!("{} {}", display(&res.as_object().unwrap().get("ok").unwrap()), display(&value)), r#"true body={"test":"ok"}|ct=application/json|runId=r123"#);
    let sent = fake.seen.lock().unwrap().last().cloned().unwrap();
    assert_eq!(sent.method, "POST");
    assert_eq!(sent.headers, vec![("Content-type".into(), "application/json".into()), ("RUN-ID".into(), "r123".into())]);
}

#[test]
fn requests_from_arguments() {
    let ok = |name: &str, args: Vec<Value>| build_request(name, &args).unwrap_or_else(|v| panic!("{name}: {}", show(&v)));
    // HTTP(method, url, [options]): the method as given (the platform upper-cases it)
    let r = ok("HTTP", vec![s("patch"), s("http://h/x"), j(r#"{"body":{"a":[1,2.5,null]},"timeout":1500.9,"headers":{"X":"1"}}"#)]);
    assert_eq!(r, HttpRequest { method: "patch".into(), url: "http://h/x".into(), headers: vec![("X".into(), "1".into())], body: Some(r#"{"a":[1,2.5,null]}"#.into()), timeout_ms: 1500 });
    assert_eq!(ok("HTTP", vec![s("DELETE"), s("u")]).body, None); // no options.body: no body
    assert_eq!(ok("HTTP", vec![s("PUT"), s("u"), j(r#"{"body":"raw text"}"#)]).body.as_deref(), Some("raw text"));
    assert_eq!(ok("HTTP", vec![s("PUT"), s("u"), j(r#"{"body":null}"#)]).body.as_deref(), Some("null"));
    // HTTP_GET(url, [options]): never a body
    let r = ok("HTTP_GET", vec![s("u"), j(r#"{"body":"ignored","timeout":"5"}"#)]);
    assert_eq!((r.method.as_str(), r.body.clone(), r.timeout_ms), ("GET", None, 0));
    // HTTP_POST(url, body, [options]): always a body; non-strings as JSON
    assert_eq!(ok("HTTP_POST", vec![s("u"), s("")]).body.as_deref(), Some(""));
    assert_eq!(ok("HTTP_POST", vec![s("u"), int(42)]).body.as_deref(), Some("42"));
    assert_eq!(ok("HTTP_POST", vec![s("u"), dec(1.5)]).body.as_deref(), Some("1.5"));
    assert_eq!(ok("HTTP_POST", vec![s("u"), Value::Null]).body.as_deref(), Some("null"));
    assert_eq!(ok("HTTP_POST", vec![s("u"), j("[1,\"a\"]")]).body.as_deref(), Some(r#"[1,"a"]"#));
    assert_eq!(ok("HTTP_POST", vec![s("u"), s("b"), j(r#"{"body":"x"}"#)]).body.as_deref(), Some("b"));
    // options that are not objects are ignored; extra arguments too
    assert_eq!(ok("HTTP_GET", vec![s("u"), s("not options"), int(1)]).headers, vec![]);
    // headers: values as Java's String.valueOf; "headers" wins when it is an object, else "header"
    let r = ok(
        "HTTP_GET",
        vec![s("u"), j(r#"{"headers":{"I":5,"D":1.5,"E":1e21,"B":true,"N":null,"O":{"a":1},"A":[1,"x"],"S":"s"}}"#)],
    );
    let want: Vec<(String, String)> = [("I", "5"), ("D", "1.5"), ("E", "1.0E21"), ("B", "true"), ("N", "null"), ("O", "{a=1}"), ("A", "[1, x]"), ("S", "s")]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    assert_eq!(r.headers, want);
    assert_eq!(ok("HTTP_GET", vec![s("u"), j(r#"{"headers":5,"header":{"H":"1"}}"#)]).headers, vec![("H".into(), "1".into())]);
    assert_eq!(ok("HTTP_GET", vec![s("u"), j(r#"{"headers":{"A":"1"},"header":{"H":"1"}}"#)]).headers, vec![("A".into(), "1".into())]);
    // the timeout: Java (int) of a number
    assert_eq!(ok("HTTP_GET", vec![s("u"), obj(vec![("timeout", dec(1e300))])]).timeout_ms, i32::MAX);
    assert_eq!(ok("HTTP_GET", vec![s("u"), obj(vec![("timeout", dec(f64::NAN))])]).timeout_ms, 0);
    assert_eq!(ok("HTTP_GET", vec![s("u"), obj(vec![("timeout", int(-5))])]).timeout_ms, -5);
}

#[test]
fn invalid_arguments_are_error_results() {
    let bad = |name: &str, args: Vec<Value>| show(&build_request(name, &args).expect_err("invalid"));
    let e = |m: &str| format!(r#"R{{"status":"error","ok":false,"value":"{m}"}}"#);
    // texts checked against the jar
    assert_eq!(bad("HTTP_GET", vec![int(1)]), e("HTTP_GET() requires (url, [options])"));
    assert_eq!(bad("HTTP_GET", vec![]), e("HTTP_GET() requires (url, [options])"));
    assert_eq!(bad("HTTP", vec![s("GET")]), e("HTTP() requires (method, url, [options])"));
    assert_eq!(bad("HTTP", vec![int(1), s("x")]), e("HTTP() requires (method, url, [options])"));
    assert_eq!(bad("HTTP", vec![s("GET"), int(1)]), e("HTTP() requires (method, url, [options])"));
    assert_eq!(bad("HTTP_POST", vec![s("x")]), e("HTTP_POST() requires (url, body, [options])"));
    assert_eq!(bad("HTTP_POST", vec![int(1), s("x")]), e("HTTP_POST() requires (url, body, [options])"));
    assert_eq!(bad("NOPE", vec![]), e("Unknown function 'NOPE'"));
    // through the catalog: returned as the builtin's value, never a runtime error; no request made
    let (b, fake) = http_builtins();
    assert_eq!(show(&call(&b, "HTTP_GET", vec![int(1)])), e("HTTP_GET() requires (url, [options])"));
    assert!(fake.seen.lock().unwrap().is_empty());
    for n in ["HTTP", "HTTP_GET", "HTTP_POST"] {
        assert_eq!(b.kind_of(n), Some(Kind::Blocking));
    }
}

#[test]
fn response_shapes() {
    let ok = response_value(Ok(HttpResponse {
        status: 200,
        body: "b".into(),
        headers: vec![("Content-Type".into(), "text/plain".into()), ("X".into(), "1".into()), ("Content-Type".into(), "again".into())],
    }));
    assert!(ok.is_result());
    // a repeated name keeps its first position and the last value (LinkedHashMap.put)
    assert_eq!(show(&ok), r#"R{"status":"done","ok":true,"value":{"status":200,"body":"b","headers":{"Content-Type":"again","X":"1"}}}"#);
    for (status, good) in [(199, false), (200, true), (204, true), (299, true), (300, false), (404, false), (500, false), (0, false), (-1, false)] {
        let v = response_value(Ok(HttpResponse { status, body: String::new(), headers: vec![] }));
        assert_eq!(v.as_object().unwrap().get("ok").and_then(|v| v.as_bool()), Some(good), "{status}");
        assert_eq!(show(&v.as_object().unwrap().get("status").unwrap()), if good { "\"done\"" } else { "\"error\"" });
    }
    let failed = response_value(Err("HTTP request failed: timeout".into()));
    assert_eq!(show(&failed), r#"R{"status":"error","ok":false,"value":{"status":0,"body":"HTTP request failed: timeout","headers":{}}}"#);
    assert_eq!(show(&response_value(Err(String::new()))), r#"R{"status":"error","ok":false,"value":{"status":0,"body":"","headers":{}}}"#);
}

#[test]
fn a_body_that_cannot_be_serialized_is_a_runtime_error() {
    // Java: TeeFormat.json throws the FILE_LINES error out of the builtin (positionless)
    let dir = TempDir::new("httpbody");
    let platform = Arc::new(FsPlatform::new());
    platform.http.lock().unwrap().insert("http://h/".into(), respond(200, "ok"));
    let b = propertee_core::builtin::Builtins::standard(BuiltinsConfig {
        platform: platform.clone(),
        task_runner: Arc::new(UnsupportedTaskRunner),
        clock: Arc::new(FakeClock::new(0, 0)),
        run_id: None,
        file_lines_load_limit: 4,
        file_lines_max_line: 0,
        abort: None,
    });
    let p = dir.path("big.txt");
    std::fs::write(&p, "12345\n").unwrap();
    let lines = call(&b, "FILE_LINES", vec![s(&p)]);
    let too_large = format!(
        "FILE_LINES() '{p}' is too large to use as a whole (6 bytes, the limit is 4 bytes) — go through it with a loop: loop line in ... do"
    );
    assert_eq!(err(&b, "HTTP_POST", vec![s("http://h/"), lines.clone()]), too_large);
    assert_eq!(err(&b, "HTTP", vec![s("PUT"), s("http://h/"), obj(vec![("body", lines.clone())])]), too_large);
    assert!(platform.requests.lock().unwrap().is_empty());
    assert_eq!(try_build_request("HTTP_POST", &[s("u"), lines.clone()]).unwrap_err().message, too_large);
    // hosts using build_request get the message as an error Result
    assert_eq!(show(&build_request("HTTP_POST", &[s("u"), lines]).unwrap_err()), format!(r#"R{{"status":"error","ok":false,"value":"{too_large}"}}"#));
    // the arguments are still validated first
    assert!(try_build_request("HTTP_POST", &[int(1)]).unwrap().is_err());
}
