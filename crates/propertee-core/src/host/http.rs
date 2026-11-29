//! A minimal HTTP/1.1 client over `std::net::TcpStream` for the default native platform
//! (Java `DefaultPlatformProvider.httpRequest` over `HttpURLConnection`, JDK 25 semantics).
//!
//! `http://` only: an `https://` request opens the TCP connection as Java does (so refused,
//! unknown-host and timeout failures read the same) and then fails with
//! `HTTP request failed: https is not supported by the default platform` instead of a TLS
//! handshake. The JDK's other protocols (`ftp`, `file`, `jar`, `jmod`, `jrt`, `mailto`) fail like
//! `(HttpURLConnection) url.openConnection()`: their connection constructors' checks, else the
//! `ClassCastException` text; an unknown protocol is Java's `unknown protocol: <p>`.
//!
//! What is reproduced (each verified against the Java reference):
//! - `URI.create(url).toURL()` validation and its messages (`uri`, `url`), including JDK 25's
//!   `Exceptions.formatMsg` space trimming, the `jar`/`mailto` handlers' own parsing and the
//!   `URLStreamHandler.setURL` host/user-info/authority character checks (`inet`);
//! - `setRequestMethod`: the seven methods Java allows (`PATCH` → `Invalid HTTP method: PATCH`);
//!   a body turns `GET` into `POST`, and `TRACE` with a body fails over `http` (over `https` it
//!   connects);
//! - `setRequestProperty`: header name/value checks, restricted headers (`Host`,
//!   `Content-Length`, `Connection` except `close`, `Sec-*`, …) silently dropped, case-insensitive
//!   replacement; the request carries the user headers in order, then `User-Agent`, `Host`,
//!   `Accept: */*`, `Connection`, `Content-type: application/x-www-form-urlencoded` (a body
//!   without one, not for PUT) and `Content-Length`;
//! - where it connects: proxy selection (`Failed to select a proxy` without an authority),
//!   `InetAddress`'s own IPv4/IPv6 literal rules (`0127.0.0.1` is decimal, `0x7f.1` is rejected
//!   as ambiguous, an empty host is the loopback address), the port range check;
//! - connect/read timeouts (`timeout_ms <= 0` → 30 000 ms): `Connect timed out`, `Read timed out`;
//!   one retry of the exchange on an I/O failure while reading the response head (Java's
//!   `HttpClient` retry; never after a timeout);
//! - redirects like `setInstanceFollowRedirects(true)`: 300/301/302/303/307 with a `Location`
//!   (absolute, or resolved against the current URL), same protocol only, at most 20 requests
//!   (`Server redirected too many times (20)`); a `POST` becomes a `GET` without body and without
//!   the user's headers (except on 307); other methods are re-sent as they are; 308 is not
//!   followed; 305 re-sends the same request through the proxy the `Location` names;
//! - the response: interim 1xx skipped, `101` rejected, an unparsable status line is status -1,
//!   `Content-Length` / `chunked` (trailers become headers) / close-delimited bodies, no body for
//!   HEAD, 204, 304 or `Content-Length: 0`, error statuses keep their body, the body decoded as
//!   `new String(bytes, UTF_8)`, header names/values as Latin-1, headers listed in the order of
//!   Java's `HashMap` with the first value per (case-sensitive) name (`wire`).
//!
//! Documented deviations: `User-Agent` is `ProperTee/<version>` (Java: `Java/<version>`);
//! `Connection: close` instead of `keep-alive` (no keep-alive cache: every request and redirect
//! hop opens a new connection, so the retry after a stale reused connection never happens);
//! IPv6 zone ids resolve interface names through the system resolver; the any-local address
//! (`0.0.0.0`) is connected to as is (Java substitutes `InetAddress.getLocalHost()`).

mod inet;
mod uri;
mod url;
mod wire;

use super::{HttpRequest, HttpResponse};
use std::net::SocketAddr;
use std::time::Duration;
use url::Url;
use wire::{Conn, Failure, Framing, Headers};

/// The `User-Agent` sent unless the script sets one.
pub(crate) const USER_AGENT: &str = concat!("ProperTee/", env!("CARGO_PKG_VERSION"));

/// `http.maxRedirects` default.
const MAX_REDIRECTS: u32 = 20;

/// `java.net.HttpURLConnection.methods`.
const METHODS: [&str; 7] = ["GET", "POST", "HEAD", "OPTIONS", "PUT", "DELETE", "TRACE"];

/// `HttpURLConnection.restrictedHeaders` (lower case).
const RESTRICTED: [&str; 12] = [
    "access-control-request-headers",
    "access-control-request-method",
    "connection",
    "content-length",
    "content-transfer-encoding",
    "host",
    "keep-alive",
    "origin",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "via",
];

fn failed(detail: &str) -> String {
    format!("HTTP request failed: {detail}")
}

/// JDK 25 `jdk.internal.util.Exceptions.trim`, applied by `Exceptions.formatMsg` to the
/// messages that quote a URL or host: leading spaces dropped, runs of spaces collapsed, one
/// trailing space dropped (only U+0020).
fn exception_trim(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_space = true;
    for c in s.chars() {
        if c == ' ' {
            if in_space {
                continue;
            }
            in_space = true;
        } else {
            in_space = false;
        }
        out.push(c);
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// What `HttpURLConnection.writeRequests` / `followRedirect0` throw for an empty host:
/// `stripIPv6ZoneId` calls `host.charAt(0)`, and the remembered `RuntimeException` reaches the
/// builtin wrapped (`new RuntimeException(e)`), so its message is `e.toString()`.
const EMPTY_HOST_ERROR: &str = "java.lang.StringIndexOutOfBoundsException: Index 0 out of bounds for length 0";

/// `checkMessageHeader`: no `\n`/`:` in a name; a `\n` in a value only as folding.
fn check_message_header(key: &str, value: &str) -> Result<(), String> {
    if key.contains('\n') || key.contains(':') {
        return Err(failed(&format!("Illegal character(s) in message header field: {key}")));
    }
    let bytes = value.as_bytes();
    let mut index = value.find('\n');
    while let Some(i) = index {
        let next = i + 1;
        if next < bytes.len() && (bytes[next] == b' ' || bytes[next] == b'\t') {
            index = value[next..].find('\n').map(|j| j + next);
            continue;
        }
        return Err(failed(&format!("Illegal character(s) in message header value: {value}")));
    }
    Ok(())
}

/// `isRestrictedHeader` (`sun.net.http.allowRestrictedHeaders` unset).
fn is_restricted(key: &str, value: &str) -> bool {
    let key = key.to_lowercase();
    if RESTRICTED.contains(&key.as_str()) {
        return !(key == "connection" && java_eq_ignore_case(value, "close"));
    }
    key.starts_with("sec-")
}

/// `stripIPv6ZoneId(url.getHost())` + `:port` unless it is the default port; an empty host
/// fails like Java's `charAt(0)` ([`EMPTY_HOST_ERROR`]).
fn host_header(url: &Url) -> Result<String, String> {
    let mut host = url.host.clone();
    if host.is_empty() {
        return Err(EMPTY_HOST_ERROR.to_string());
    }
    if host.starts_with('[') {
        if let Some(i) = host.rfind('%') {
            host = format!("{}]", &host[..i]);
        }
    }
    if url.port != -1 && url.port != url.default_port() {
        host = format!("{host}:{}", url.port);
    }
    Ok(host)
}

/// `HttpClient.getURLFile()`.
fn request_uri(url: &Url) -> Result<String, String> {
    let mut file = url.file();
    if file.is_empty() {
        file = "/".to_string();
    } else if file.starts_with('?') {
        file = format!("/{file}");
    }
    if file.contains('\n') {
        return Err(failed("Illegal character in URL"));
    }
    Ok(file)
}

/// Why a connect has no address to go to.
#[derive(Debug, PartialEq, Eq)]
enum Unreachable {
    /// `InetSocketAddress`'s `IllegalArgumentException("port out of range:<port>")`: its text
    /// depends on where the connect happens ([`Unreachable::message`]).
    PortOutOfRange(i32),
    /// An `IOException`, already the provider's `HTTP request failed: …` text.
    Failed(String),
}

impl Unreachable {
    /// The text the builtin reports. `in_output_stream`: the connect is the one
    /// `getOutputStream()` makes (the first exchange of a request with a body), so an
    /// `IllegalArgumentException` reaches the provider's own catch, which prefixes it. Any other
    /// connect happens inside `getInputStream()` (no body, a redirect hop, a 305 proxy), which
    /// remembers the exception and rethrows it as `new RuntimeException(e)`: only the builtin
    /// catches that, so the text is `e.toString()`, unprefixed.
    fn message(self, in_output_stream: bool) -> String {
        match self {
            Unreachable::PortOutOfRange(port) if in_output_stream => failed(&format!("port out of range:{port}")),
            Unreachable::PortOutOfRange(port) => format!("java.lang.IllegalArgumentException: port out of range:{port}"),
            Unreachable::Failed(message) => message,
        }
    }
}

/// `new InetSocketAddress(host, port)` / `createUnresolved`'s port check, then
/// `InetAddress.getByName` (Java's literal rules, then the first IPv4 address, else the first;
/// see `inet`). An unresolved host fails as `UnknownHostException(host)` once connecting.
fn socket_address(host: &str, port: i32) -> Result<SocketAddr, Unreachable> {
    if !(0..=65535).contains(&port) {
        return Err(Unreachable::PortOutOfRange(port));
    }
    inet::resolve(host, port as u16).ok_or_else(|| Unreachable::Failed(failed(&exception_trim(host))))
}

/// Where `HttpClient.openServer` connects: proxy selection (`DefaultProxySelector` fails only
/// when the URL has no authority at all — `http:///x`, `http:x`; `http://@/` and `http://:80/`
/// have one and an empty host, which `InetAddress` takes as the loopback address), then the
/// port range and the host ([`socket_address`]).
fn destination(url: &Url) -> Result<SocketAddr, Unreachable> {
    if url.authority.as_deref().unwrap_or("").is_empty() {
        return Err(Unreachable::Failed(failed("Failed to select a proxy")));
    }
    // ParseUtil.toURI(url) copies a bracketed host verbatim; when java.net.URI rejects it (a
    // redirect to `[::00001]` or `[::1%en-0]`) the selector is handed null.
    if url.host.starts_with('[') && uri::check(&format!("http://{}/", url.host)).is_err() {
        return Err(Unreachable::Failed(failed("Failed to select a proxy")));
    }
    let port = if url.port == -1 { url.default_port() } else { url.port };
    socket_address(&url.host, port)
}

/// The mutable request state `HttpURLConnection` carries across redirects.
struct Exchange {
    url: Url,
    method: String,
    /// User headers, then (once `writeRequests` ran) the defaults.
    requests: Headers,
    /// `setRequests`: the defaults are in `requests`.
    defaults_set: bool,
    /// `followRedirect0` (a kept request) replaces `Host` once the new connection is open.
    reset_host: bool,
    /// After a 305: the next exchange goes through this "proxy" (`setProxiedClient`).
    proxy: Option<(String, i32)>,
    body: Option<Vec<u8>>,
    timeout: Duration,
}

impl Exchange {
    /// `writeRequests()`: the bytes of the request, adding the default headers once.
    fn request_bytes(&mut self) -> Result<Vec<u8>, String> {
        let line = format!("{} {} HTTP/1.1", self.method, request_uri(&self.url)?);
        if !self.defaults_set {
            let r = &mut self.requests;
            if r.find_value("User-Agent").is_none() {
                r.add("User-Agent", USER_AGENT);
            }
            let host = host_header(&self.url)?;
            if r.find_value("Host").is_none() {
                r.add("Host", &host);
            }
            if r.find_value("Accept").is_none() {
                r.add("Accept", "*/*");
            }
            if r.find_value("Connection").is_none() {
                r.add("Connection", "close");
            }
            if let Some(body) = &self.body {
                if self.method != "PUT" && r.find_value("Content-type").is_none() {
                    r.add("Content-type", "application/x-www-form-urlencoded");
                }
                r.set("Content-Length", &body.len().to_string());
            }
            self.defaults_set = true;
        }
        let mut out = String::with_capacity(256);
        out.push_str(&line);
        out.push_str("\r\n");
        for (k, v) in &self.requests.entries {
            if let Some(k) = k {
                out.push_str(k);
                out.push_str(": ");
                out.push_str(v);
                out.push_str("\r\n");
            }
        }
        out.push_str("\r\n");
        let mut bytes = out.into_bytes();
        if let Some(body) = &self.body {
            bytes.extend_from_slice(body);
        }
        Ok(bytes)
    }

    /// Connect, send, and parse the response head (`plainConnect` + `writeRequests` +
    /// `HttpClient.parseHTTP` with its single retry). As in Java the request is only built once
    /// the connection is open. `in_output_stream`: this connect is `getOutputStream()`'s (see
    /// [`Unreachable::message`]).
    fn send(&mut self, in_output_stream: bool) -> Result<(Conn, Framing, Headers), String> {
        let addr = match self.proxy.take() {
            // the proxy `followRedirect0` set up for a 305 (`HttpClient.newHttpProxy`: the
            // `Location` host and port, 80 by default; `createUnresolved` checks the port, the
            // connect resolves)
            Some((host, port)) => socket_address(&host, port),
            None => destination(&self.url),
        }
        .map_err(|u| u.message(in_output_stream))?;
        let mut conn = Conn::connect(addr, self.timeout).map_err(|f| failed(f.message()))?;
        if self.url.protocol == "https" {
            // Java would start the TLS handshake on this connection; no TLS here (D6).
            return Err(failed("https is not supported by the default platform"));
        }
        if self.reset_host {
            let host = host_header(&self.url)?;
            self.requests.set("Host", &host);
            self.reset_host = false;
        }
        let request = self.request_bytes()?;
        let is_head = self.method == "HEAD";
        let mut write_failed_once = false;
        let mut parse_failed_once = false;
        loop {
            if conn.write_all(&request).is_err() {
                if write_failed_once {
                    return Err(failed("Error writing to server"));
                }
                write_failed_once = true;
                conn = Conn::connect(addr, self.timeout).map_err(|f| failed(f.message()))?;
                continue;
            }
            let mut responses = Headers::default();
            match wire::parse_http_header(&mut conn, &mut responses, is_head) {
                Ok(framing) => return Ok((conn, framing, responses)),
                Err(Failure::Timeout(m)) => return Err(failed(&m)),
                Err(Failure::Io(m)) => {
                    if parse_failed_once {
                        return Err(failed(&m));
                    }
                    parse_failed_once = true;
                    conn = Conn::connect(addr, self.timeout).map_err(|f| failed(f.message()))?;
                }
            }
        }
    }
}

/// `followRedirect()`: the `Location` URL to follow (for 305, the proxy to use), or `None` to
/// keep this response.
fn redirect_target(url: &Url, status: i32, responses: &Headers) -> Result<Option<Url>, String> {
    if !(300..=307).contains(&status) || status == 304 || status == 306 {
        return Ok(None);
    }
    let Some(location) = responses.find_value("Location") else {
        return Ok(None);
    };
    match url::parse(None, location) {
        Ok(target) => {
            if !url.protocol.eq_ignore_ascii_case(&target.protocol) {
                return Ok(None);
            }
            Ok(Some(target))
        }
        // Treat it as relative, like popular browsers do.
        Err(_) => url::parse(Some(url), location).map(Some).map_err(|m| failed(&m)),
    }
}

/// `sameDestination(a, b)`: host ignoring case and effective port.
fn same_destination(a: &Url, b: &Url) -> bool {
    let port = |u: &Url| if u.port == -1 { u.default_port() } else { u.port };
    java_eq_ignore_case(&a.host, &b.host) && port(a) == port(b)
}

/// Java `String.equalsIgnoreCase`: same UTF-16 length, then per character equal, or equal
/// after `toUpperCase`, or after `toLowerCase(toUpperCase)` (simple 1:1 case mappings).
fn java_eq_ignore_case(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        return a.eq_ignore_ascii_case(b);
    }
    // Java's Character.toUpperCase/toLowerCase are the simple mappings: Rust's full mapping when
    // it is one character (U+0130's simple lowercase is 'i'), else the character itself.
    fn single(mut it: impl Iterator<Item = char>, c: char) -> char {
        match (it.next(), it.next()) {
            (Some(x), None) => x,
            _ => c,
        }
    }
    let upper = |c: char| single(c.to_uppercase(), c);
    let lower = |c: char| if c == '\u{130}' { 'i' } else { single(c.to_lowercase(), c) };
    a.encode_utf16().count() == b.encode_utf16().count()
        && a.chars().count() == b.chars().count()
        && a.chars().zip(b.chars()).all(|(x, y)| x == y || upper(x) == upper(y) || lower(upper(x)) == lower(upper(y)))
}

/// `ParseUtil.decode` succeeds: every run of `%XX` escapes is complete UTF-8 (else
/// `IllegalArgumentException("Error decoding percent encoded characters")`). The escapes
/// themselves are well formed: `URI.create` checked them.
fn percent_decodes(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'%' {
            i += 1;
            continue;
        }
        let mut run = Vec::new();
        while i < b.len() && b[i] == b'%' {
            let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) else { return false };
            run.push(v);
            i += 3;
        }
        if std::str::from_utf8(&run).is_err() {
            return false;
        }
    }
    true
}

/// `openConnection()` for the JDK's other protocols: the class of the connection it returns,
/// or the failure its constructor reports (`IOException` / `IllegalArgumentException`, both
/// prefixed by the provider).
fn open_other(url: &Url) -> Result<&'static str, String> {
    const DECODE: &str = "Error decoding percent encoded characters";
    match url.protocol.as_str() {
        "ftp" => {
            // FtpURLConnection decodes the user info (user, then password)
            if url.user_info.as_deref().is_some_and(|u| !percent_decodes(u)) {
                return Err(DECODE.to_string());
            }
            Ok("sun.net.www.protocol.ftp.FtpURLConnection")
        }
        "file" => {
            let host = url.host.as_str();
            if host.is_empty() || host == "~" || java_eq_ignore_case(host, "localhost") {
                if !percent_decodes(url.path.as_deref().unwrap_or("")) {
                    return Err(DECODE.to_string());
                }
                return Ok("sun.net.www.protocol.file.FileURLConnection");
            }
            // FileURLConnection.requireFtpFallbackEnabled (jdk.net.file.ftpfallback unset)
            Err("Unsupported non-local file URL".to_string())
        }
        "mailto" => Ok("sun.net.www.protocol.mailto.MailToURLConnection"),
        "jrt" => {
            let path = url.path.as_deref().unwrap_or("");
            if !path.starts_with('/') {
                return Err(format!("{} missing path or /", url.external_form()));
            }
            if let Some(pos) = path[1..].find('/') {
                if !percent_decodes(&path[pos + 2..]) {
                    return Err(DECODE.to_string());
                }
            }
            Ok("sun.net.www.protocol.jrt.JavaRuntimeURLConnection")
        }
        "jmod" => {
            let s = url.external_form();
            if !s.contains("!/") {
                return Err(format!("no !/ found in url spec:{s}"));
            }
            Err("Can't connect to jmod URL".to_string())
        }
        "jar" => {
            // java.net.JarURLConnection: the first "!/" splits the jar URL from the entry.
            let spec = url.file();
            let Some(sep) = spec.find("!/") else {
                return Err(format!("no !/ found in url spec:{spec}"));
            };
            let inner = url::parse(None, &spec[..sep])?;
            let entry = &spec[sep + 2..];
            if !entry.is_empty() && !percent_decodes(entry) {
                return Err(DECODE.to_string());
            }
            // jarFileURL.openConnection()
            if inner.protocol != "http" && inner.protocol != "https" {
                open_other(&inner)?;
            }
            Ok("sun.net.www.protocol.jar.JarURLConnection")
        }
        _ => Err(format!("unknown protocol: {}", url.protocol)),
    }
}

/// What `(HttpURLConnection) url.openConnection()` gives for a non-HTTP URL: the constructor's
/// failure, or the `ClassCastException` — which the provider does not catch, so the builtin
/// gets its text unprefixed.
fn other_protocol(url: &Url) -> String {
    match open_other(url) {
        Ok(class) => format!(
            "class {class} cannot be cast to class java.net.HttpURLConnection ({class} and java.net.HttpURLConnection are in module java.base of loader 'bootstrap')"
        ),
        Err(message) => failed(&message),
    }
}

/// Perform `request` as Java's `HttpURLConnection` does (see the module docs). Any HTTP status
/// is a response; `Err` is the message of a failure, as Java's exception text shows it (mostly
/// `HTTP request failed: <detail>`).
pub fn request(request: &HttpRequest) -> Result<HttpResponse, String> {
    // URI.create(url).toURL()
    let shape = uri::check(&request.url).map_err(|m| failed(&m))?;
    if !shape.absolute {
        return Err(failed("URI is not absolute"));
    }
    // URL.of: a `url:` scheme must wrap a valid URI
    if request.url.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("url:")) {
        uri::check(&request.url[4..]).map_err(|m| failed(&m))?;
    }
    let url = url::parse(None, &request.url).map_err(|m| failed(&m))?;
    // openConnection() + the cast to HttpURLConnection.
    if url.protocol != "http" && url.protocol != "https" {
        return Err(other_protocol(&url));
    }
    let mut method = request.method.to_uppercase();
    if !METHODS.contains(&method.as_str()) {
        return Err(failed(&format!("Invalid HTTP method: {method}")));
    }
    let timeout_ms = if request.timeout_ms > 0 { request.timeout_ms as u64 } else { 30_000 };
    let mut requests = Headers::default();
    for (key, value) in &request.headers {
        check_message_header(key, value)?;
        if !is_restricted(key, value) {
            requests.set(key, value);
        }
    }
    let mut body = None;
    if let Some(text) = request.body.as_deref().filter(|b| !b.is_empty()) {
        // getOutputStream()
        if method == "GET" {
            method = "POST".to_string();
        }
        // only for `http` (`url.protocol` is lower case): over https the connect goes ahead
        if method == "TRACE" && url.protocol == "http" {
            return Err(failed("HTTP method TRACE doesn't support output"));
        }
        body = Some(text.as_bytes().to_vec());
    }
    let mut ex = Exchange {
        url,
        method,
        requests,
        defaults_set: false,
        reset_host: false,
        proxy: None,
        body,
        timeout: Duration::from_millis(timeout_ms),
    };
    let mut redirects = 0u32;
    // getOutputStream() makes the first connect of a request with a body; every later one
    // (redirect hops, a 305 proxy) happens inside getInputStream().
    let mut in_output_stream = ex.body.is_some();
    loop {
        let (mut conn, framing, mut responses) = ex.send(in_output_stream)?;
        in_output_stream = false;
        let status = wire::response_code(responses.status_line());
        if status == -1 {
            // getInputStream() failed with "Invalid Http response"; getResponseCode() is -1.
            return Ok(HttpResponse { status: -1, body: String::new(), headers: wire::header_fields(&responses) });
        }
        if let Some(target) = redirect_target(&ex.url, status, &responses)? {
            if status == 305 {
                // Use Proxy: the same request (request line, headers, body) is re-sent to the
                // proxy the Location names; the URL stays.
                ex.proxy = Some((target.host.clone(), if target.port < 0 { 80 } else { target.port }));
                redirects += 1;
                if redirects >= MAX_REDIRECTS {
                    return Err(failed(&format!("Server redirected too many times ({redirects})")));
                }
                continue;
            }
            let previous = std::mem::replace(&mut ex.url, target);
            if ex.method == "POST" && status != 307 {
                ex.requests = Headers::default();
                ex.defaults_set = false;
                ex.method = "GET".to_string();
                ex.body = None;
            } else {
                // `requests.set("Host", …)` after `connect()`: done by the next `send`.
                ex.reset_host = ex.defaults_set;
                if !same_destination(&previous, &ex.url) {
                    ex.requests.remove("Cookie");
                    ex.requests.remove("Cookie2");
                    ex.requests.remove("Authorization");
                }
            }
            redirects += 1;
            if redirects >= MAX_REDIRECTS {
                return Err(failed(&format!("Server redirected too many times ({redirects})")));
            }
            continue;
        }
        let content_length = responses.find_value("content-length").and_then(wire::parse_long).unwrap_or(-1);
        let empty = ex.method == "HEAD" || content_length == 0 || status == 304 || status == 204;
        // getInputStream() for 2xx/3xx, getErrorStream() for >= 400, nothing below 200.
        let bytes = if status >= 200 && !empty {
            wire::read_body(&mut conn, framing, &mut responses).map_err(|f| failed(f.message()))?
        } else {
            Vec::new()
        };
        return Ok(HttpResponse {
            status,
            body: super::default::jstring::decode_lossy(&bytes),
            headers: wire::header_fields(&responses),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_checks() {
        assert_eq!(
            check_message_header("X-Bad", "a\nb"),
            Err("HTTP request failed: Illegal character(s) in message header value: a\nb".to_string())
        );
        assert!(check_message_header("X-Ok", "a\n b").is_ok());
        assert_eq!(
            check_message_header("X:Bad", "a"),
            Err("HTTP request failed: Illegal character(s) in message header field: X:Bad".to_string())
        );
        assert!(is_restricted("Host", "x"));
        assert!(is_restricted("Sec-Foo", "x"));
        assert!(!is_restricted("Connection", "Close"));
        assert!(is_restricted("connection", "keep-alive"));
        assert!(!is_restricted("User-Agent", "mine"));
        // "close" is compared with String.equalsIgnoreCase ('\u{17f}' upper-cases to 'S')
        assert!(!is_restricted("Connection", "clo\u{17f}e"));
    }

    #[test]
    fn java_equals_ignore_case() {
        assert!(java_eq_ignore_case("Content-Type", "content-type"));
        assert!(java_eq_ignore_case("localho\u{17f}t", "LOCALHOST"));
        assert!(java_eq_ignore_case("\u{212a}eep", "keep"));
        assert!(java_eq_ignore_case("\u{130}", "i"));
        assert!(java_eq_ignore_case("\u{e9}", "\u{c9}"));
        assert!(!java_eq_ignore_case("stra\u{df}e", "STRASSE"));
        assert!(!java_eq_ignore_case("a", "ab"));
    }

    #[test]
    fn percent_decoding_validity() {
        assert!(percent_decodes("/a%20b%C3%A9"));
        assert!(percent_decodes("plain"));
        assert!(!percent_decodes("%FF"));
        assert!(!percent_decodes("%C3"));
        assert!(!percent_decodes("%C3x%A9"));
        assert!(!percent_decodes("%ED%A0%80"));
    }

    fn call(method: &str, url: &str, body: Option<&str>) -> String {
        let r = request(&HttpRequest {
            method: method.to_string(),
            url: url.to_string(),
            headers: Vec::new(),
            body: body.map(str::to_string),
            timeout_ms: 5000,
        });
        r.expect_err("the request fails")
    }

    /// A local port nothing listens on.
    fn refused_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    /// A server answering every request (read in full first) with `reply`.
    fn answering(reply: String) -> u16 {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut seen = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    if let Some(end) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&seen[..end]).to_lowercase();
                        let length = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .map_or(0, |v| v.trim().parse::<usize>().unwrap_or(0));
                        if seen.len() >= end + 4 + length {
                            break;
                        }
                    }
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => seen.extend_from_slice(&buf[..n]),
                    }
                }
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        port
    }

    #[test]
    fn port_range_text_depends_on_where_the_connect_happens() {
        assert_eq!(Unreachable::PortOutOfRange(99999).message(true), "HTTP request failed: port out of range:99999");
        assert_eq!(
            Unreachable::PortOutOfRange(99999).message(false),
            "java.lang.IllegalArgumentException: port out of range:99999"
        );
        let refused = Unreachable::Failed(failed("Failed to select a proxy"));
        assert_eq!(refused.message(true), "HTTP request failed: Failed to select a proxy");
        assert_eq!(socket_address("127.0.0.1", 65536), Err(Unreachable::PortOutOfRange(65536)));
        assert!(socket_address("127.0.0.1", 65535).is_ok());
    }

    /// The jar: a request with a non-empty body connects inside `getOutputStream()`, so the
    /// port-range `IllegalArgumentException` reaches the provider's catch (prefixed); without
    /// one the connect happens inside `getInputStream()` (unprefixed).
    #[test]
    fn a_body_prefixes_the_port_range_error() {
        let prefixed = |p: u32| format!("HTTP request failed: port out of range:{p}");
        let bare = |p: u32| format!("java.lang.IllegalArgumentException: port out of range:{p}");
        assert_eq!(call("POST", "http://127.0.0.1:99999/", Some("x")), prefixed(99999));
        assert_eq!(call("POST", "http://127.0.0.1:99999/", Some("")), bare(99999));
        assert_eq!(call("GET", "http://127.0.0.1:99999/", None), bare(99999));
        assert_eq!(call("PUT", "http://127.0.0.1:70000/", Some("{\"a\":1}")), prefixed(70000));
        assert_eq!(call("GET", "http://127.0.0.1:70000/", Some("zz")), prefixed(70000));
        assert_eq!(call("DELETE", "http://127.0.0.1:65536/", Some("zz")), prefixed(65536));
        assert_eq!(call("DELETE", "http://127.0.0.1:65536/", None), bare(65536));
        assert_eq!(call("HEAD", "http://127.0.0.1:99999/", Some("q")), prefixed(99999));
        assert_eq!(call("POST", "http://[::1]:99999/", Some("b")), prefixed(99999));
        assert_eq!(call("POST", "http://no-such-host-zz.invalid:99999/", Some("b")), prefixed(99999));
        // the other connect failures are IOExceptions: prefixed either way
        assert_eq!(call("POST", "http:///x", Some("b")), "HTTP request failed: Failed to select a proxy");
        assert_eq!(call("TRACE", "http://127.0.0.1:99999/", Some("q")), "HTTP request failed: HTTP method TRACE doesn't support output");
    }

    /// Redirect hops and a 305 proxy connect inside `getInputStream()`: unprefixed even when the
    /// request carries a body.
    #[test]
    fn a_redirect_hop_keeps_the_port_range_error_bare() {
        const BARE: &str = "java.lang.IllegalArgumentException: port out of range:99999";
        for status in ["307 TR", "302 F", "305 UP"] {
            let reply = format!("HTTP/1.1 {status}\r\nLocation: http://127.0.0.1:99999/x\r\nContent-Length: 0\r\n\r\n");
            let port = answering(reply);
            let url = format!("http://127.0.0.1:{port}/r");
            assert_eq!(call("POST", &url, Some("b")), BARE, "{status} with a body");
            assert_eq!(call("PUT", &url, Some("b")), BARE, "{status} PUT with a body");
            assert_eq!(call("GET", &url, None), BARE, "{status} without a body");
        }
    }

    /// `getOutputStream0` rejects `TRACE` with a body only when `url.getProtocol()` is `http`
    /// (lower case after parsing): over https the jar connects.
    #[test]
    fn trace_with_a_body_connects_over_https() {
        let port = refused_port();
        let refused = "HTTP request failed: Connection refused";
        let rejected = "HTTP request failed: HTTP method TRACE doesn't support output";
        assert_eq!(call("TRACE", &format!("https://127.0.0.1:{port}/"), Some("x")), refused);
        assert_eq!(call("trace", &format!("HTTPS://127.0.0.1:{port}/"), Some("x")), refused);
        assert_eq!(call("TRACE", "https://127.0.0.1:99999/", Some("x")), "HTTP request failed: port out of range:99999");
        assert_eq!(call("TRACE", &format!("http://127.0.0.1:{port}/"), Some("x")), rejected);
        assert_eq!(call("TRACE", &format!("HTTP://127.0.0.1:{port}/"), Some("x")), rejected);
        assert_eq!(call("TRACE", &format!("https://127.0.0.1:{port}/"), None), refused);
    }
}
