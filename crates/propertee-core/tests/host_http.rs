//! The default platform's HTTP/1.1 client (Java `DefaultPlatformProvider.httpRequest` over
//! `HttpURLConnection`) against a scripted local server. Expected values — request bytes,
//! header order, bodies, statuses, error texts — are what the Java reference produced for the
//! same server responses (`User-Agent`/`Connection` aside: documented deviations), on OpenJDK
//! 25.0.3: 25.0.4.1 appends ` (connect failed)` to `Connection refused` (R-HOST-1). Also ports
//! the platform side of Java's `FacadeHttpBuiltinTest`.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::host::{DefaultPlatform, HttpRequest, HttpResponse, PlatformProvider};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the server does for one connection.
enum Reply {
    Send(Vec<u8>),
    /// Send the first part, wait, send the rest.
    Split(Vec<u8>, Duration, Vec<u8>),
    /// Wait, then send.
    Late(Duration, Vec<u8>),
    /// Close without a byte.
    Close,
}

fn send(s: &str) -> Reply {
    Reply::Send(s.as_bytes().to_vec())
}

struct Server {
    base: String,
    port: u16,
    requests: Arc<Mutex<Vec<String>>>,
    connections: Arc<AtomicUsize>,
}

impl Server {
    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }
}

fn read_request(stream: &mut TcpStream) -> Vec<u8> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break Some(i + 4);
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break None,
            Ok(n) => data.extend_from_slice(&buf[..n]),
        }
    };
    let Some(head_end) = head_end else { return data };
    let head = String::from_utf8_lossy(&data[..head_end]).to_string();
    let length = head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<usize>().ok()).flatten()
        })
        .unwrap_or(0);
    while data.len() < head_end + length {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => data.extend_from_slice(&buf[..n]),
        }
    }
    data
}

/// Start a server; `handler(path, raw_request, port)` scripts each connection.
fn serve(handler: impl Fn(&str, &str, u16) -> Reply + Send + Sync + 'static) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let connections = Arc::new(AtomicUsize::new(0));
    let handler = Arc::new(handler);
    let (reqs, conns) = (requests.clone(), connections.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            conns.fetch_add(1, Ordering::SeqCst);
            let (handler, reqs) = (handler.clone(), reqs.clone());
            std::thread::spawn(move || {
                let raw = String::from_utf8_lossy(&read_request(&mut stream)).to_string();
                let path = raw.split(' ').nth(1).unwrap_or("/").to_string();
                if !raw.is_empty() {
                    reqs.lock().unwrap().push(raw.clone());
                }
                match handler(&path, &raw, port) {
                    Reply::Send(b) => {
                        let _ = stream.write_all(&b);
                    }
                    Reply::Split(a, wait, b) => {
                        let _ = stream.write_all(&a);
                        let _ = stream.flush();
                        std::thread::sleep(wait);
                        let _ = stream.write_all(&b);
                    }
                    Reply::Late(wait, b) => {
                        std::thread::sleep(wait);
                        let _ = stream.write_all(&b);
                    }
                    Reply::Close => {}
                }
                let _ = stream.shutdown(Shutdown::Write);
            });
        }
    });
    Server { base: format!("http://127.0.0.1:{port}"), port, requests, connections }
}

/// Echo the raw request as the body.
fn echo(raw: &str) -> Reply {
    send(&format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{raw}", raw.len()))
}

fn call(method: &str, url: &str, headers: &[(&str, &str)], body: Option<&str>, timeout_ms: i32) -> Result<HttpResponse, String> {
    DefaultPlatform::new().http_request(&HttpRequest {
        method: method.to_string(),
        url: url.to_string(),
        headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        body: body.map(str::to_string),
        timeout_ms,
    })
}

fn get(url: &str) -> Result<HttpResponse, String> {
    call("GET", url, &[], None, 0)
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

const UA: &str = concat!("User-Agent: ProperTee/", env!("CARGO_PKG_VERSION"));

/// Java `FacadeHttpBuiltinTest.httpBuiltinsCoverGetPostStatusAndTransportFailure`.
#[test]
fn http_builtins_cover_get_post_status_and_transport_failure() {
    let server = serve(|path, raw, _| match path {
        "/hello" => send("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhello-body"),
        "/echo" => {
            let body = raw.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
            send(&format!("HTTP/1.1 201 Created\r\nContent-Length: {}\r\n\r\ngot:{body}", body.len() + 4))
        }
        _ => send("HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\n\r\nnope"),
    });
    let g = get(&server.url("/hello")).unwrap();
    assert_eq!((g.status, g.body.as_str()), (200, "hello-body"));
    let p = call("POST", &server.url("/echo"), &[], Some("payload42"), 0).unwrap();
    assert_eq!((p.status, p.body.as_str()), (201, "got:payload42"));
    let nf = get(&server.url("/notfound")).unwrap();
    assert_eq!((nf.status, nf.body.as_str()), (404, "nope"));
    let x = call("GET", &server.url("/hello"), &[], None, 0).unwrap();
    assert_eq!(x.status, 200);
    let bad = get("http://127.0.0.1:1/nope").unwrap_err();
    assert_eq!(bad, "HTTP request failed: Connection refused");
}

/// Java `FacadeHttpBuiltinTest.postObjectBodyIsJsonAndHeaderAliasIsAccepted`, platform part:
/// a set `Content-type` replaces the form default; custom headers pass through.
#[test]
fn post_object_body_is_json_and_header_alias_is_accepted() {
    let server = serve(|_, raw, _| echo(raw));
    let r = call(
        "POST",
        &server.url("/echo"),
        &[("Content-type", "application/json"), ("RUN-ID", "r123")],
        Some("{\"test\":\"ok\"}"),
        0,
    )
    .unwrap();
    assert!(r.body.contains("\r\nContent-type: application/json\r\n"));
    assert!(r.body.contains("\r\nRUN-ID: r123\r\n"));
    assert!(!r.body.contains("x-www-form-urlencoded"));
    assert!(r.body.ends_with("\r\n\r\n{\"test\":\"ok\"}"));
}

#[test]
fn response_headers_follow_java_hashmap_order_first_value_per_name() {
    let server = serve(|_, _, _| {
        send("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nX-B: 1\r\nX-A: 2\r\nx-a: 3\r\nSet-Cookie: a=1\r\nSet-Cookie: b=2\r\nZeta: z\r\nAlpha: a\r\nContent-Length: 5\r\n\r\nhello")
    });
    let r = get(&server.url("/plain")).unwrap();
    assert_eq!((r.status, r.body.as_str()), (200, "hello"));
    assert_eq!(
        r.headers,
        pairs(&[
            ("Zeta", "z"),
            ("Alpha", "a"),
            ("Set-Cookie", "a=1"),
            ("X-B", "1"),
            ("Content-Length", "5"),
            ("X-A", "2"),
            ("x-a", "3"),
            ("Content-Type", "text/plain"),
        ])
    );
}

#[test]
fn request_bytes_follow_http_url_connection() {
    let server = serve(|_, raw, _| echo(raw));
    let r = call(
        "POST",
        &server.url("/echo"),
        &[
            ("X-Custom", "v1"),
            ("Host", "evil"),
            ("Connection", "close"),
            ("Content-Length", "99"),
            ("Sec-Foo", "x"),
            ("Origin", "o"),
            ("User-Agent", "mine"),
        ],
        Some("{\"a\":1}"),
        0,
    )
    .unwrap();
    let host = format!("127.0.0.1:{}", server.port);
    assert_eq!(
        r.body,
        format!(
            "POST /echo HTTP/1.1\r\nX-Custom: v1\r\nConnection: close\r\nUser-Agent: mine\r\nHost: {host}\r\nAccept: */*\r\nContent-type: application/x-www-form-urlencoded\r\nContent-Length: 7\r\n\r\n{{\"a\":1}}"
        )
    );
    let r = get(&server.url("/echo?x=1#frag")).unwrap();
    assert_eq!(r.body, format!("GET /echo?x=1 HTTP/1.1\r\n{UA}\r\nHost: {host}\r\nAccept: */*\r\nConnection: close\r\n\r\n"));
    // case-insensitive replacement keeps the first spelling; a folded value passes
    let r = call("GET", &server.url("/echo"), &[("X-A", "1"), ("x-a", "2"), ("X-Fold", "a\n b")], None, 0).unwrap();
    assert!(r.body.contains("\r\nX-A: 2\r\nX-Fold: a\n b\r\n"));
    // no path is "/", a query-only file gets one
    assert!(get(&server.base).unwrap().body.starts_with("GET / HTTP/1.1\r\n"));
    assert!(get(&format!("{}?q=1", server.base)).unwrap().body.starts_with("GET /?q=1 HTTP/1.1\r\n"));
}

#[test]
fn method_rules_follow_http_url_connection() {
    let server = serve(|_, raw, _| echo(raw));
    let host = format!("127.0.0.1:{}", server.port);
    assert_eq!(call("PATCH", &server.url("/echo"), &[], None, 0).unwrap_err(), "HTTP request failed: Invalid HTTP method: PATCH");
    // a body turns GET into POST (getOutputStream); the method is upper-cased first
    let r = call("get", &server.url("/echo"), &[], Some("xyz"), 0).unwrap();
    assert_eq!(
        r.body,
        format!("POST /echo HTTP/1.1\r\n{UA}\r\nHost: {host}\r\nAccept: */*\r\nConnection: close\r\nContent-type: application/x-www-form-urlencoded\r\nContent-Length: 3\r\n\r\nxyz")
    );
    assert_eq!(
        call("TRACE", &server.url("/echo"), &[], Some("xyz"), 0).unwrap_err(),
        "HTTP request failed: HTTP method TRACE doesn't support output"
    );
    // PUT gets no default Content-type
    let r = call("PUT", &server.url("/echo"), &[], Some("xyz"), 0).unwrap();
    assert_eq!(r.body, format!("PUT /echo HTTP/1.1\r\n{UA}\r\nHost: {host}\r\nAccept: */*\r\nConnection: close\r\nContent-Length: 3\r\n\r\nxyz"));
    // an empty body is no body
    let r = call("POST", &server.url("/echo"), &[], Some(""), 0).unwrap();
    assert_eq!(r.body, format!("POST /echo HTTP/1.1\r\n{UA}\r\nHost: {host}\r\nAccept: */*\r\nConnection: close\r\n\r\n"));
    let r = call("DELETE", &server.url("/echo"), &[], None, 0).unwrap();
    assert!(r.body.starts_with("DELETE /echo HTTP/1.1\r\n"));
    // HEAD: headers, never a body
    let r = call("HEAD", &server.url("/echo"), &[], None, 0).unwrap();
    assert_eq!((r.status, r.body.as_str()), (200, ""));
}

#[test]
fn header_validation_errors() {
    let server = serve(|_, raw, _| echo(raw));
    assert_eq!(
        call("GET", &server.url("/echo"), &[("X-Bad", "a\nb")], None, 0).unwrap_err(),
        "HTTP request failed: Illegal character(s) in message header value: a\nb"
    );
    assert_eq!(
        call("GET", &server.url("/echo"), &[("X:Bad", "a")], None, 0).unwrap_err(),
        "HTTP request failed: Illegal character(s) in message header field: X:Bad"
    );
    assert_eq!(server.connections.load(Ordering::SeqCst), 0);
}

#[test]
fn body_framings() {
    let server = serve(|path, _, _| match path {
        "/chunked" => send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n7;ext=1\r\n, world\r\n0\r\nTrailer: x\r\n\r\n"),
        "/close" => send("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\nclose-delimited body"),
        "/over" => send("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nabcd"),
        "/dupcl" => send("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 4\r\n\r\nabcd"),
        "/badcl" => send("HTTP/1.1 200 OK\r\nContent-Length: abc\r\n\r\nabcd"),
        "/chunkcl" => send("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nabcd\r\n0\r\n\r\n"),
        "/gzipchunked" => send("HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n4\r\nabcd\r\n0\r\n\r\n"),
        "/chunklf" => send("HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\n\r\n4\nabcd\r\n0\n\r\n"),
        "/204" => send("HTTP/1.1 204 No Content\r\nContent-Length: 5\r\n\r\nhello"),
        "/304" => send("HTTP/1.1 304 Not Modified\r\nLocation: /x\r\nContent-Length: 0\r\n\r\n"),
        "/cl0" => send("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\nignored"),
        "/404" => send("HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\n\r\nnot found"),
        "/500" => send("HTTP/1.1 500 Internal Server Error\r\nContent-Type: text/plain\r\n\r\nboom"),
        _ => send("HTTP/1.1 200 OK\r\n\r\n"),
    });
    let r = get(&server.url("/chunked")).unwrap();
    assert_eq!(r.body, "hello, world");
    assert_eq!(r.headers, pairs(&[("Transfer-Encoding", "chunked"), ("Trailer", "x")]));
    let r = get(&server.url("/close")).unwrap();
    assert_eq!((r.body.as_str(), r.headers.clone()), ("close-delimited body", pairs(&[("Content-Type", "text/plain")])));
    // Java's MeteredStream does not clamp a read to Content-Length
    assert_eq!(get(&server.url("/over")).unwrap().body, "abcd");
    let r = get(&server.url("/dupcl")).unwrap(); // the last Content-Length frames, the first is listed
    assert_eq!((r.body.as_str(), r.headers.clone()), ("abcd", pairs(&[("Content-Length", "2")])));
    assert_eq!(get(&server.url("/badcl")).unwrap().body, "abcd");
    assert_eq!(get(&server.url("/chunkcl")).unwrap().body, "abcd");
    assert_eq!(get(&server.url("/gzipchunked")).unwrap().body, "4\r\nabcd\r\n0\r\n\r\n");
    assert_eq!(get(&server.url("/chunklf")).unwrap().body, "abcd");
    let r = get(&server.url("/204")).unwrap();
    assert_eq!((r.status, r.body.as_str()), (204, ""));
    let r = get(&server.url("/304")).unwrap(); // 304 is never followed
    assert_eq!((r.status, r.body.as_str()), (304, ""));
    assert_eq!(get(&server.url("/cl0")).unwrap().body, "");
    // error statuses still return their body
    let r = get(&server.url("/404")).unwrap();
    assert_eq!((r.status, r.body.as_str(), r.headers.clone()), (404, "not found", pairs(&[("Content-Length", "9")])));
    let r = get(&server.url("/500")).unwrap();
    assert_eq!((r.status, r.body.as_str()), (500, "boom"));
}

#[test]
fn malformed_bodies_fail_with_java_messages() {
    let server = serve(|path, _, _| match path {
        "/short" => send("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc"),
        "/badchunk" => send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nhello\r\n0\r\n\r\n"),
        "/bigchunk" => send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nFFFFFFFF\r\nabcd\r\n0\r\n\r\n"),
        "/chunkshort" => send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel"),
        "/nocr" => send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nabcdX\r\n0\r\n\r\n"),
        "/trailerlf" => send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nabcd\r\n0\r\n\n"),
        "/badtrailer" => send("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nabcd\r\n0\r\nnocolon\r\n\r\n"),
        _ => send("HTTP/1.1 200 OK\r\n\r\n"),
    });
    let fail = |p: &str| get(&server.url(p)).unwrap_err();
    assert_eq!(fail("/short"), "HTTP request failed: Premature EOF");
    assert_eq!(fail("/badchunk"), "HTTP request failed: Bogus chunk size");
    assert_eq!(fail("/bigchunk"), "HTTP request failed: Bogus chunk size");
    assert_eq!(fail("/chunkshort"), "HTTP request failed: Premature EOF");
    assert_eq!(fail("/nocr"), "HTTP request failed: missing CR");
    assert_eq!(fail("/trailerlf"), "HTTP request failed: LF should be proceeded by CR");
    assert_eq!(fail("/badtrailer"), "HTTP request failed: Malformed tailer - format should be key:value");
}

#[test]
fn text_decoding_body_utf8_headers_latin1() {
    let server = serve(|path, _, _| match path {
        "/utf8" => {
            let body: &[u8] = b"ok \xc3\xa9 bad \xff \xed\xa0\x80 trunc \xf0\x9f\x98";
            let mut out = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
            out.extend_from_slice(body);
            Reply::Send(out)
        }
        _ => Reply::Send(
            b"HTTP/1.1 200 OK\r\nX-Utf8: caf\xc3\xa9\r\nX-Fold: a\r\n  b\r\nNoColon line\r\n: empty\r\nX-Spaces:    padded   \r\nContent-Length: 0\r\n\r\n".to_vec(),
        ),
    });
    assert_eq!(get(&server.url("/utf8")).unwrap().body, "ok \u{e9} bad \u{FFFD} \u{FFFD} trunc \u{FFFD}");
    let r = get(&server.url("/headers")).unwrap();
    assert_eq!(
        r.headers,
        pairs(&[("X-Fold", "a  b"), ("X-Utf8", "caf\u{c3}\u{a9}"), ("X-Spaces", "padded"), ("Content-Length", "0")])
    );
}

#[test]
fn status_lines_and_interim_responses() {
    let server = serve(|path, _, _| match path {
        "/badstatus" => send("HTTP/1.1 abc\r\nContent-Length: 2\r\n\r\nxx"),
        "/nothttp" => send("garbage response here\r\n\r\nbody"),
        "/http2" => send("HTTP/2.0 200 OK\r\nContent-Length: 2\r\n\r\nok"),
        "/twospaces" => send("HTTP/1.1  200 OK\r\nContent-Length: 2\r\n\r\nok"),
        "/plus" => send("HTTP/1.1 +201\r\nContent-Length: 2\r\n\r\nok"),
        "/odd" => send("HTTP/1.0 299 Weird\r\nContent-Length: 2\r\n\r\nok"),
        "/seven" => send("HTTP/1."),
        "/lf" => send("HTTP/1.1 200 OK\nX-Lf: 1\nContent-Length: 2\n\nok"),
        "/100" => send("HTTP/1.1 100 Continue\r\nX-Interim: 1\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"),
        _ => send("HTTP/1.1 200 OK\r\n\r\n"),
    });
    let r = get(&server.url("/badstatus")).unwrap();
    assert_eq!((r.status, r.body.as_str(), r.headers.clone()), (-1, "", pairs(&[("Content-Length", "2")])));
    let r = get(&server.url("/nothttp")).unwrap();
    assert_eq!((r.status, r.body.as_str(), r.headers.clone()), (-1, "", pairs(&[("Content-type", "unknown/unknown")])));
    assert_eq!(get(&server.url("/http2")).unwrap().status, -1);
    assert_eq!(get(&server.url("/twospaces")).unwrap().status, -1);
    assert_eq!(get(&server.url("/plus")).unwrap().status, 201);
    assert_eq!(get(&server.url("/odd")).unwrap().status, 299);
    let r = get(&server.url("/seven")).unwrap();
    assert_eq!((r.status, r.headers.len()), (-1, 0));
    let r = get(&server.url("/lf")).unwrap();
    assert_eq!((r.status, r.body.as_str()), (200, "ok"));
    let r = get(&server.url("/100")).unwrap();
    assert_eq!((r.status, r.body.as_str(), r.headers.clone()), (200, "ok", pairs(&[("Content-Length", "2")])));
}

/// `HttpClient.parseHTTP` retries once (two connections) on an I/O failure reading the head.
#[test]
fn head_read_failures_are_retried_once() {
    let server = serve(|path, _, _| match path {
        "/101" => send("HTTP/1.1 101 Switching Protocols\r\nUpgrade: x\r\n\r\n"),
        _ => Reply::Close,
    });
    assert_eq!(get(&server.url("/empty")).unwrap_err(), "HTTP request failed: Unexpected end of file from server");
    assert_eq!(server.connections.load(Ordering::SeqCst), 2);
    assert_eq!(
        call("POST", &server.url("/empty"), &[], Some("x"), 0).unwrap_err(),
        "HTTP request failed: Unexpected end of file from server"
    );
    assert_eq!(server.connections.load(Ordering::SeqCst), 4);
    assert_eq!(get(&server.url("/101")).unwrap_err(), "HTTP request failed: Unexpected 101 response from server");
    assert_eq!(server.connections.load(Ordering::SeqCst), 6);
}

#[test]
fn redirects_follow_http_url_connection() {
    let server = serve(|path, raw, port| match path {
        "/r302" => send("HTTP/1.1 302 Found\r\nLocation: /plain\r\nContent-Length: 0\r\n\r\n"),
        "/plain" => send("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello"),
        "/r303" => send("HTTP/1.1 303 See Other\r\nLocation: /echo\r\nContent-Length: 0\r\n\r\n"),
        "/r307" => send("HTTP/1.1 307 Temporary Redirect\r\nLocation: /echo\r\nContent-Length: 0\r\n\r\n"),
        "/r308" => send("HTTP/1.1 308 Permanent Redirect\r\nLocation: /echo\r\nContent-Length: 3\r\n\r\n308"),
        "/r301" => send("HTTP/1.1 301 Moved\r\nLocation: echo\r\nContent-Length: 0\r\n\r\n"),
        "/r300" => send("HTTP/1.1 300 Multiple\r\nLocation: /echo\r\nContent-Length: 0\r\n\r\n"),
        "/abs" => send(&format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/echo?x=1\r\nContent-Length: 0\r\n\r\n")),
        "/sub/rel" => send("HTTP/1.1 302 Found\r\nLocation: ../echo/sub?q=2#frag\r\nContent-Length: 0\r\n\r\n"),
        "/noloc" => send("HTTP/1.1 302 Found\r\nContent-Length: 3\r\n\r\nnol"),
        "/tohttps" => send("HTTP/1.1 302 Found\r\nLocation: https://127.0.0.1:1/x\r\nContent-Length: 4\r\n\r\nmove"),
        "/loop" => send("HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\n\r\n"),
        "/badloc" => send("HTTP/1.1 302 Found\r\nLocation: foo://x\r\nContent-Length: 0\r\n\r\n"),
        _ => echo(raw),
    });
    let host = format!("127.0.0.1:{}", server.port);
    let r = get(&server.url("/r302")).unwrap();
    assert_eq!((r.status, r.body.as_str()), (200, "hello"));
    // POST + 303/301: GET, no body, no user headers
    let plain_get = format!("GET /echo HTTP/1.1\r\n{UA}\r\nHost: {host}\r\nAccept: */*\r\nConnection: close\r\n\r\n");
    let r = call("POST", &server.url("/r303"), &[("X-Keep", "k")], Some("data"), 0).unwrap();
    assert_eq!(r.body, plain_get);
    let r = call("POST", &server.url("/r301"), &[], Some("zz"), 0).unwrap();
    assert_eq!(r.body, plain_get);
    // POST + 307: everything re-sent
    let r = call("POST", &server.url("/r307"), &[("X-Keep", "k")], Some("data"), 0).unwrap();
    assert_eq!(
        r.body,
        format!("POST /echo HTTP/1.1\r\nX-Keep: k\r\n{UA}\r\nHost: {host}\r\nAccept: */*\r\nConnection: close\r\nContent-type: application/x-www-form-urlencoded\r\nContent-Length: 4\r\n\r\ndata")
    );
    // PUT + 303: kept as it is (only POST is rewritten)
    let r = call("PUT", &server.url("/r303"), &[("X-Keep", "k")], Some("pdata"), 0).unwrap();
    assert_eq!(r.body, format!("PUT /echo HTTP/1.1\r\nX-Keep: k\r\n{UA}\r\nHost: {host}\r\nAccept: */*\r\nConnection: close\r\nContent-Length: 5\r\n\r\npdata"));
    // 308 is not followed by JDK 25
    let r = call("POST", &server.url("/r308"), &[], Some("data"), 0).unwrap();
    assert_eq!((r.status, r.body.as_str()), (308, "308"));
    assert_eq!(r.headers, pairs(&[("Content-Length", "3"), ("Location", "/echo")]));
    assert_eq!(get(&server.url("/r300")).unwrap().status, 200);
    assert!(get(&server.url("/abs")).unwrap().body.starts_with("GET /echo?x=1 HTTP/1.1\r\n"));
    assert!(get(&server.url("/sub/rel")).unwrap().body.starts_with("GET /echo/sub?q=2 HTTP/1.1\r\n"));
    let r = get(&server.url("/noloc")).unwrap();
    assert_eq!((r.status, r.body.as_str()), (302, "nol"));
    let r = get(&server.url("/tohttps")).unwrap(); // other protocol: not followed
    assert_eq!((r.status, r.body.as_str()), (302, "move"));
    assert_eq!(get(&server.url("/badloc")).unwrap_err(), "HTTP request failed: unknown protocol: foo");
    // at most 20 requests
    let before = server.requests().iter().filter(|r| r.starts_with("GET /loop ")).count();
    assert_eq!(get(&server.url("/loop")).unwrap_err(), "HTTP request failed: Server redirected too many times (20)");
    let after = server.requests().iter().filter(|r| r.starts_with("GET /loop ")).count();
    assert_eq!(after - before, 20);
}

#[test]
fn timeouts() {
    let server = serve(|path, _, _| match path {
        "/slow" => Reply::Late(Duration::from_millis(2500), b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nslow".to_vec()),
        _ => Reply::Split(
            b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\npart".to_vec(),
            Duration::from_millis(2500),
            b"rest!!".to_vec(),
        ),
    });
    let start = Instant::now();
    assert_eq!(call("GET", &server.url("/slow"), &[], None, 300).unwrap_err(), "HTTP request failed: Read timed out");
    assert!(start.elapsed() < Duration::from_millis(2000), "{:?}", start.elapsed());
    // a timeout is never retried
    assert_eq!(server.connections.load(Ordering::SeqCst), 1);
    let start = Instant::now();
    assert_eq!(call("GET", &server.url("/slowbody"), &[], None, 300).unwrap_err(), "HTTP request failed: Read timed out");
    assert!(start.elapsed() < Duration::from_millis(2000));
}

#[test]
fn transport_and_url_failures() {
    // a port nothing listens on
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    assert_eq!(get(&format!("http://127.0.0.1:{port}/")).unwrap_err(), "HTTP request failed: Connection refused");
    assert_eq!(get("http://nonexistent.invalid/").unwrap_err(), "HTTP request failed: nonexistent.invalid");
    // https: the TCP connection is made as in Java (so its failures read the same), then there
    // is no TLS to speak
    let server = serve(|_, raw, _| echo(raw));
    let https = server.base.replacen("http:", "https:", 1);
    assert_eq!(get(&https).unwrap_err(), "HTTP request failed: https is not supported by the default platform");
    assert_eq!(get(&format!("https://127.0.0.1:{port}/")).unwrap_err(), "HTTP request failed: Connection refused");
    assert_eq!(get("https://nonexistent.invalid/").unwrap_err(), "HTTP request failed: nonexistent.invalid");
    assert_eq!(get("foo://x/y").unwrap_err(), "HTTP request failed: unknown protocol: foo");
    // URI.create / toURL messages
    let cases = [
        ("http://127.0.0.1:18931/a b", "HTTP request failed: Illegal character in path at index 24: http://127.0.0.1:18931/a b"),
        (
            "http://127.0.0.1:18931/search?q=hello world",
            "HTTP request failed: Illegal character in query at index 37: http://127.0.0.1:18931/search?q=hello world",
        ),
        ("http://exa mple.com/", "HTTP request failed: Illegal character in authority at index 10: http://exa mple.com/"),
        ("", "HTTP request failed: URI is not absolute"),
        ("example.com", "HTTP request failed: URI is not absolute"),
        ("http:", "HTTP request failed: Expected scheme-specific part at index 5: http:"),
        ("http://", "HTTP request failed: Expected authority at index 7: http://"),
        ("://x", "HTTP request failed: Expected scheme name at index 0: ://x"),
        ("http://[::1/x", "HTTP request failed: Expected closing bracket for IPv6 address at index 11: http://[::1/x"),
        ("http://127.0.0.1:18931/%zz", "HTTP request failed: Malformed escape pair at index 23: http://127.0.0.1:18931/%zz"),
        ("http://127.0.0.1:abc/", "HTTP request failed: Error at index 0 in: \"abc\""),
        ("http:///x", "HTTP request failed: Failed to select a proxy"),
        ("http:x", "HTTP request failed: Failed to select a proxy"),
        // Java lets this IllegalArgumentException escape, unprefixed
        ("http://127.0.0.1:99999/", "java.lang.IllegalArgumentException: port out of range:99999"),
    ];
    for (url, expected) in cases {
        assert_eq!(get(url).unwrap_err(), expected, "{url}");
    }
}

#[test]
fn host_header_and_default_port() {
    let server = serve(|_, raw, _| echo(raw));
    let r = get(&format!("http://localhost:{}/echo", server.port)).unwrap();
    assert!(r.body.contains(&format!("\r\nHost: localhost:{}\r\n", server.port)));
    let r = get(&format!("http://[::ffff:127.0.0.1]:{}/echo", server.port)).unwrap();
    assert!(r.body.contains(&format!("\r\nHost: [::ffff:127.0.0.1]:{}\r\n", server.port)));
    let r = get(&format!("http://user@127.0.0.1:{}/echo", server.port)).unwrap();
    assert!(r.body.contains(&format!("\r\nHost: 127.0.0.1:{}\r\n", server.port)));
}

/// JDK 25 quotes URLs and hosts in exception messages through `Exceptions.formatMsg`, which
/// trims spaces: leading ones dropped, runs collapsed, a trailing one dropped (the index still
/// counts the original input). Verified against the Java reference.
#[test]
fn uri_messages_trim_spaces_like_jdk25() {
    let cases = [
        (" http://127.0.0.1:1/", "HTTP request failed: Illegal character in scheme name at index 0: http://127.0.0.1:1/"),
        ("http://127.0.0.1:1/a  b", "HTTP request failed: Illegal character in path at index 20: http://127.0.0.1:1/a b"),
        ("http://127.0.0.1:1/x ", "HTTP request failed: Illegal character in path at index 20: http://127.0.0.1:1/x"),
        (" ", "HTTP request failed: Illegal character in path at index 0: "),
        ("  http://127.0.0.1:1/a   b  ", "HTTP request failed: Illegal character in scheme name at index 0: http://127.0.0.1:1/a b"),
        ("\thttp://x/", "HTTP request failed: Illegal character in scheme name at index 0: \thttp://x/"),
    ];
    for (url, expected) in cases {
        assert_eq!(get(url).unwrap_err(), expected, "{url:?}");
    }
}

/// `InetAddress.getAllByName` parses numeric hosts itself: decimal parts (leading zeros are
/// decimal, `127.1` is 127.0.0.1) and BSD-style hex/octal literals rejected as ambiguous
/// (`UnknownHostException(host)`), where `getaddrinfo`/`inet_aton` would accept them.
#[test]
fn numeric_hosts_follow_java_literal_rules() {
    let server = serve(|_, raw, _| echo(raw));
    let port = server.port;
    for host in ["0x7f.0.0.1", "0X7F.0.0.1", "0x7f000001", "017700000001", "0x7f.1", "127.0x0.0.1", "127.0.0.0x1", "0.0x7f"] {
        assert_eq!(get(&format!("http://{host}:{port}/echo")).unwrap_err(), format!("HTTP request failed: {host}"), "{host}");
    }
    assert_eq!(server.connections.load(Ordering::SeqCst), 0);
    for host in ["127.1", "127.0.1", "2130706433", "0127.0.0.1", "127.0.0.01", "127.000.000.001"] {
        let r = get(&format!("http://{host}:{port}/echo")).unwrap();
        assert!(r.body.contains(&format!("\r\nHost: {host}:{port}\r\n")), "{host}");
    }
    // the decimal reading of leading zeros also holds inside an IPv6 literal
    let r = get(&format!("http://[::ffff:127.0.0.01]:{port}/echo")).unwrap();
    assert_eq!(r.status, 200);
}

/// The `HttpURLConnection` constructor's `IPAddressUtil.checkAuthority`: host characters that
/// normalize to URL delimiters are refused before anything is contacted.
#[test]
fn host_characters_are_checked_like_ip_address_util() {
    let cases = [
        ("http://a\u{ff20}b:1/", "HTTP request failed: Illegal character found in host: '\u{ff20}'"),
        ("http://a\u{2047}b:1/", "HTTP request failed: Illegal character found in host: '\u{2047}'"),
        ("http://a\u{ff1a}b:1/", "HTTP request failed: Illegal character found in host: '\u{ff1a}'"),
        ("http://a\u{ff0f}b/", "HTTP request failed: Illegal character found in host: '\u{ff0f}'"),
        ("https://a\u{ff20}b/", "HTTP request failed: Illegal character found in host: '\u{ff20}'"),
    ];
    for (url, expected) in cases {
        assert_eq!(get(url).unwrap_err(), expected, "{url}");
    }
    // user info is checked against its own (ASCII) mask only
    assert_eq!(get("http://user\u{ff20}x@127.0.0.1:1/").unwrap_err(), "HTTP request failed: Connection refused");
}

/// A URL whose authority is non-empty but whose host is empty (`http://@:p/`, `http://:p/`)
/// passes proxy selection; `InetAddress` maps the empty host to the loopback address, and once
/// connected `writeRequests` fails in `stripIPv6ZoneId` (`host.charAt(0)`), surfacing as an
/// unprefixed `StringIndexOutOfBoundsException` text. Without an authority it is still
/// `Failed to select a proxy`.
#[test]
fn empty_host_with_an_authority_connects_to_loopback() {
    let server = serve(|_, raw, _| echo(raw));
    let port = server.port;
    let sioobe = "java.lang.StringIndexOutOfBoundsException: Index 0 out of bounds for length 0";
    for url in [format!("http://@:{port}/x"), format!("http://:{port}/x"), format!("http://x@:{port}/x")] {
        assert_eq!(get(&url).unwrap_err(), sioobe, "{url}");
    }
    // connected, but no request was ever written
    let deadline = Instant::now() + Duration::from_secs(5);
    while server.connections.load(Ordering::SeqCst) < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(server.connections.load(Ordering::SeqCst), 3);
    std::thread::sleep(Duration::from_millis(50));
    assert!(server.requests().is_empty());
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let closed = free.local_addr().unwrap().port();
    drop(free);
    assert_eq!(get(&format!("http://@:{closed}/x")).unwrap_err(), "HTTP request failed: Connection refused");
    assert_eq!(get("http:///x").unwrap_err(), "HTTP request failed: Failed to select a proxy");
    assert_eq!(get("http://?q").unwrap_err(), "HTTP request failed: Failed to select a proxy");
    assert_eq!(get("http:/x").unwrap_err(), "HTTP request failed: Failed to select a proxy");
}

/// The same rules apply to a redirect target: a `Location` host is resolved like Java, and its
/// text is trimmed in the `UnknownHostException` message.
#[test]
fn redirect_targets_resolve_like_java() {
    let server = serve(|path, raw, port| match path {
        "/hex" => send(&format!("HTTP/1.1 302 Found\r\nLocation: http://0x7f.1:{port}/echo\r\nContent-Length: 0\r\n\r\n")),
        "/zero" => send(&format!("HTTP/1.1 302 Found\r\nLocation: http://0127.0.0.1:{port}/echo/z\r\nContent-Length: 0\r\n\r\n")),
        "/spaces" => send("HTTP/1.1 302 Found\r\nLocation: http://bad  host.invalid/x\r\nContent-Length: 0\r\n\r\n"),
        "/nul" => Reply::Send(b"HTTP/1.1 302 Found\r\nLocation: http://bad\x00host/x\r\nContent-Length: 0\r\n\r\n".to_vec()),
        "/zone" => send("HTTP/1.1 302 Found\r\nLocation: http://[::00001]:1/x\r\nContent-Length: 0\r\n\r\n"),
        "/jmod" => send("HTTP/1.1 302 Found\r\nLocation: jmod:x\r\nContent-Length: 0\r\n\r\n"),
        "/jar" => send("HTTP/1.1 302 Found\r\nLocation: jar:x\r\nContent-Length: 0\r\n\r\n"),
        "/mailto" => send("HTTP/1.1 302 Found\r\nLocation: mailto:  \r\nContent-Length: 0\r\n\r\n"),
        "/v6" => send(&format!("HTTP/1.1 302 Found\r\nLocation: http://[::ffff:127.0.0.01]:{port}/echo/v6\r\nContent-Length: 0\r\n\r\n")),
        _ => echo(raw),
    });
    assert_eq!(get(&server.url("/hex")).unwrap_err(), "HTTP request failed: 0x7f.1");
    assert!(get(&server.url("/zero")).unwrap().body.starts_with("GET /echo/z HTTP/1.1\r\n"));
    // URLStreamHandler.setURL checks the host (a Location gets no URI.create first)
    assert_eq!(get(&server.url("/spaces")).unwrap_err(), "HTTP request failed: Illegal character found in host: ' '");
    assert_eq!(get(&server.url("/nul")).unwrap_err(), "HTTP request failed: Illegal character found in host: control char (code=0)");
    // a bracketed host java.net.URI rejects leaves the proxy selector without a URI
    assert_eq!(get(&server.url("/zone")).unwrap_err(), "HTTP request failed: Failed to select a proxy");
    // jmod is a JDK protocol (another protocol: not followed); the jar and mailto handlers parse
    // their own URLs
    assert_eq!(get(&server.url("/jmod")).unwrap().status, 302);
    assert_eq!(get(&server.url("/jar")).unwrap_err(), "HTTP request failed: no !/ in spec");
    assert_eq!(get(&server.url("/mailto")).unwrap_err(), "HTTP request failed: No email address");
    assert!(get(&server.url("/v6")).unwrap().body.starts_with("GET /echo/v6 HTTP/1.1\r\n"));
}

/// `openConnection()` for the JDK's other protocols, then the cast to `HttpURLConnection`: the
/// connection constructors' own failures, else the `ClassCastException`, whose text the builtin
/// gets unprefixed. Nothing is contacted. Verified against the Java reference.
#[test]
fn other_jdk_protocols_fail_like_the_cast_to_http_url_connection() {
    let cce = |class: &str| {
        format!("class {class} cannot be cast to class java.net.HttpURLConnection ({class} and java.net.HttpURLConnection are in module java.base of loader 'bootstrap')")
    };
    let ftp = cce("sun.net.www.protocol.ftp.FtpURLConnection");
    let file = cce("sun.net.www.protocol.file.FileURLConnection");
    let mailto = cce("sun.net.www.protocol.mailto.MailToURLConnection");
    let jrt = cce("sun.net.www.protocol.jrt.JavaRuntimeURLConnection");
    let jar = cce("sun.net.www.protocol.jar.JarURLConnection");
    let decode = "HTTP request failed: Error decoding percent encoded characters".to_string();
    let failed = |m: &str| format!("HTTP request failed: {m}");
    let cases: Vec<(&str, String)> = vec![
        ("ftp://h/x", ftp.clone()),
        ("ftp://u:p@h:99999/x", ftp.clone()),
        ("ftp://%C3%A9@h/x", ftp.clone()),
        ("ftp://%FF@h/x", decode.clone()),
        ("ftp://u:%C3@h/x", decode.clone()),
        ("file:///etc/hosts", file.clone()),
        ("file://LOCALHOST/x", file.clone()),
        ("file://~/x", file.clone()),
        ("file://localho\u{17f}t/x", file.clone()),
        ("file:///a%C3%A9", file.clone()),
        ("file:///a%FFb", decode.clone()),
        ("file://h/x", failed("Unsupported non-local file URL")),
        ("mailto:a@b.c", mailto.clone()),
        ("mailto:%20", mailto.clone()),
        ("jrt:/java.base", jrt.clone()),
        ("jrt://h/x", jrt.clone()),
        ("jrt:/m/a%FF", decode.clone()),
        ("jrt:x", failed("jrt:x missing path or /")),
        ("jrt:?q", failed("jrt:?q missing path or /")),
        ("jmod:x", failed("no !/ found in url spec:jmod:x")),
        ("jmod:/x!/y", failed("Can't connect to jmod URL")),
        ("jmod:x#!/", failed("Can't connect to jmod URL")),
        ("jar:file:/x.jar!/a", jar.clone()),
        ("jar:file:/x.jar!/a#runtime", jar.clone()),
        ("jar:http://h:99999/x!/a", jar.clone()),
        ("jar:file:/a!/b!/c", jar.clone()),
        ("jar:x", failed("no !/ in spec")),
        ("jar:JAR:x!/y", failed("Nested JAR URLs are not supported")),
        ("jar:x!/y", failed("invalid url:")),
        ("jar:!/x", failed("invalid url:")),
        ("jar:file:/x.jar!/a%FF", decode.clone()),
        ("jar:file://h/x.jar!/a", failed("Unsupported non-local file URL")),
        ("jar:mailto:!/x!/y", failed("No email address")),
        ("jar:jmod:x!/y", failed("no !/ found in url spec:jmod:x")),
        ("jar:jrt:x!/y", failed("jrt:x missing path or /")),
        ("url:jar:file:/x!/y", failed("Cannot invoke \"String.lastIndexOf(int)\" because \"ctxFile\" is null")),
        ("url:jar:#x", failed("Expected scheme-specific part at index 4: jar:#x")),
        ("url:mailto:a", mailto.clone()),
        ("url:ftp://h/x", ftp.clone()),
        ("url:http://127.0.0.1:1/", failed("Connection refused")),
    ];
    for (url, expected) in cases {
        assert_eq!(get(url).unwrap_err(), expected, "{url}");
    }
}

/// 305 (Use Proxy): `followRedirect0` re-sends the very same request (request line, headers,
/// body) to the host and port the `Location` names (port 80 by default); the URL is kept. A
/// proxy that answers 305 again loops until the 20-request limit.
#[test]
fn use_proxy_resends_the_request_through_the_location() {
    let seen = Arc::new(AtomicUsize::new(0));
    let proxy = {
        let seen = seen.clone();
        serve(move |_, raw, _| {
            seen.fetch_add(1, Ordering::SeqCst);
            let body = format!("PROXIED {raw}");
            send(&format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()))
        })
    };
    let proxy_port = proxy.port;
    let server = serve(move |path, _, _| match path {
        "/loop" => send("HTTP/1.1 305 Use Proxy\r\nLocation: /elsewhere\r\nContent-Length: 0\r\n\r\n"),
        "/noloc" => send("HTTP/1.1 305 Use Proxy\r\nContent-Length: 3\r\n\r\nuse"),
        "/https" => send("HTTP/1.1 305 Use Proxy\r\nLocation: https://127.0.0.1:1/\r\nContent-Length: 0\r\n\r\n"),
        "/bigport" => send("HTTP/1.1 305 Use Proxy\r\nLocation: http://127.0.0.1:70000/\r\nContent-Length: 0\r\n\r\n"),
        _ => send(&format!("HTTP/1.1 305 Use Proxy\r\nLocation: http://127.0.0.1:{proxy_port}/ignored\r\nContent-Length: 0\r\n\r\n")),
    });
    let host = format!("127.0.0.1:{}", server.port);
    let r = call("POST", &server.url("/data?q=1"), &[("X-Mine", "1")], Some("body!"), 0).unwrap();
    assert_eq!(
        r.body,
        format!("PROXIED POST /data?q=1 HTTP/1.1\r\nX-Mine: 1\r\n{UA}\r\nHost: {host}\r\nAccept: */*\r\nConnection: close\r\nContent-type: application/x-www-form-urlencoded\r\nContent-Length: 5\r\n\r\nbody!")
    );
    assert_eq!(seen.load(Ordering::SeqCst), 1);
    let r = get(&server.url("/noloc")).unwrap();
    assert_eq!((r.status, r.body.as_str()), (305, "use"));
    let r = get(&server.url("/https")).unwrap(); // another protocol: kept
    assert_eq!(r.status, 305);
    assert_eq!(get(&server.url("/bigport")).unwrap_err(), "java.lang.IllegalArgumentException: port out of range:70000");
    let before = server.requests().iter().filter(|r| r.starts_with("GET /loop ")).count();
    assert_eq!(get(&server.url("/loop")).unwrap_err(), "HTTP request failed: Server redirected too many times (20)");
    let after = server.requests().iter().filter(|r| r.starts_with("GET /loop ")).count();
    assert_eq!(after - before, 20);
}

/// `URLStreamHandler.parseURL` reads the port with `Integer.parseInt`, i.e. `Character.digit`:
/// `URI.create` lets non-ASCII digits through as a registry-based authority, and the request
/// then goes to that port (the `Host` header prints it in ASCII).
#[test]
fn url_ports_take_any_bmp_decimal_digits() {
    let server = serve(|_, raw, _| echo(raw));
    let arabic: String = server.port.to_string().chars().map(|d| char::from_u32(0x660 + d.to_digit(10).unwrap()).unwrap()).collect();
    let fullwidth: String = server.port.to_string().chars().map(|d| char::from_u32(0xff10 + d.to_digit(10).unwrap()).unwrap()).collect();
    for port in [arabic, fullwidth] {
        let r = get(&format!("http://127.0.0.1:{port}/echo")).unwrap();
        assert!(r.body.contains(&format!("\r\nHost: 127.0.0.1:{}\r\n", server.port)), "{port}");
    }
    assert_eq!(get("http://127.0.0.1:\u{1d7ce}/echo").unwrap_err(), "HTTP request failed: Error at index 0 in: \"\u{1d7ce}\"");
}
