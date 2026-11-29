//! The response side of `HttpURLConnection`, ported from the JDK 25 classes it delegates to:
//! `sun.net.www.http.HttpClient.parseHTTPHeader` (status sniffing, interim responses, body
//! framing), `sun.net.www.MessageHeader.mergeHeader` (header lines as Latin-1, folding, the
//! 384 KiB size limit), `ChunkedInputStream`, `MeteredStream` (Content-Length, which — like
//! Java — does not clamp a read to the remaining length) and the `HashMap` behind
//! `getHeaderFields()` (whose iteration order is what the script sees). A body is kept up to
//! Java's array limit (`ByteArrayOutputStream`); past it the read fails with
//! `Required array size too large` (Java dies of `OutOfMemoryError`).

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// Why a request step failed. `Io` is an `IOException` (the transport may retry it once);
/// `Timeout` is a `SocketTimeoutException` (never retried).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Io(String),
    Timeout(String),
}

impl Failure {
    pub(super) fn message(&self) -> &str {
        match self {
            Failure::Io(m) | Failure::Timeout(m) => m,
        }
    }
}

/// `BufferedInputStream`'s default size, also the request/response buffer here.
const BUFFER: usize = 8192;
/// `jdk.http.maxHeaderSize` default.
const MAX_HEADER_SIZE: i64 = 384 * 1024;
/// `ChunkedInputStream.MAX_CHUNK_HEADER_SIZE`.
const MAX_CHUNK_HEADER_SIZE: usize = 2050;
/// `DefaultPlatformProvider.readStream` chunk size.
const READ_CHUNK: usize = 4096;

/// An error's text the way the JDK's socket layer phrases it.
fn os_message(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(code) => crate::host::default::nio::strerror(code),
        None => e.to_string(),
    }
}

fn read_failure(e: &io::Error) -> Failure {
    match e.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => Failure::Timeout("Read timed out".to_string()),
        io::ErrorKind::ConnectionReset => Failure::Io("Connection reset".to_string()),
        _ => Failure::Io(os_message(e)),
    }
}

/// One TCP connection with Java's buffered reading.
pub(super) struct Conn {
    stream: TcpStream,
    buf: Vec<u8>,
    pos: usize,
    end: usize,
}

impl Conn {
    /// `Socket.connect(addr, timeout)` + `setSoTimeout(timeout)` + `setTcpNoDelay(true)`.
    pub(super) fn connect(addr: SocketAddr, timeout: Duration) -> Result<Conn, Failure> {
        let stream = TcpStream::connect_timeout(&addr, timeout).map_err(|e| match e.kind() {
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Failure::Timeout("Connect timed out".to_string()),
            // OpenJDK 25.0.3's text; 25.0.4.1 appends " (connect failed)" (R-HOST-1, not emulated)
            io::ErrorKind::ConnectionRefused => Failure::Io("Connection refused".to_string()),
            _ => Failure::Io(os_message(&e)),
        })?;
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_nodelay(true);
        Ok(Conn { stream, buf: vec![0u8; BUFFER], pos: 0, end: 0 })
    }

    pub(super) fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.stream.write_all(bytes)?;
        self.stream.flush()
    }

    /// One socket read appended to the buffer (compacting first): `Ok(false)` at end of stream.
    fn fill_more(&mut self) -> Result<bool, Failure> {
        if self.pos > 0 {
            self.buf.copy_within(self.pos..self.end, 0);
            self.end -= self.pos;
            self.pos = 0;
        }
        if self.end == self.buf.len() {
            self.buf.resize(self.buf.len() * 2, 0);
        }
        loop {
            match self.stream.read(&mut self.buf[self.end..]) {
                Ok(0) => return Ok(false),
                Ok(n) => {
                    self.end += n;
                    return Ok(true);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(read_failure(&e)),
            }
        }
    }

    pub(super) fn read_byte(&mut self) -> Result<Option<u8>, Failure> {
        if self.pos == self.end && !self.fill_more()? {
            return Ok(None);
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        Ok(Some(b))
    }

    /// `mark(10)`, read up to `n` bytes, `reset()`: how many could be read (fewer only at EOF).
    fn peek(&mut self, n: usize) -> Result<&[u8], Failure> {
        while self.end - self.pos < n {
            if !self.fill_more()? {
                break;
            }
        }
        let have = (self.end - self.pos).min(n);
        Ok(&self.buf[self.pos..self.pos + have])
    }

    /// A body read of up to `max` bytes: what is buffered, else one socket read. Empty at EOF.
    fn read_some(&mut self, max: usize) -> Result<&[u8], Failure> {
        if self.pos == self.end && !self.fill_more()? {
            return Ok(&[]);
        }
        let n = (self.end - self.pos).min(max);
        let start = self.pos;
        self.pos += n;
        Ok(&self.buf[start..start + n])
    }
}

/// `sun.net.www.MessageHeader`: ordered key/value pairs, `None` keys for the status line and
/// lines without a key.
#[derive(Clone, Debug, Default)]
pub(super) struct Headers {
    pub(super) entries: Vec<(Option<String>, String)>,
    size: i64,
}

impl Headers {
    /// `findValue(k)`: the last value whose key equals `k` ignoring case (`equalsIgnoreCase`).
    pub(super) fn find_value(&self, k: &str) -> Option<&str> {
        self.entries
            .iter()
            .rev()
            .find(|(key, _)| key.as_deref().is_some_and(|key| super::java_eq_ignore_case(key, k)))
            .map(|(_, v)| v.as_str())
    }

    /// `getValue(0)`: the status line.
    pub(super) fn status_line(&self) -> Option<&str> {
        self.entries.first().map(|(_, v)| v.as_str())
    }

    pub(super) fn add(&mut self, k: &str, v: &str) {
        self.entries.push((Some(k.to_string()), v.to_string()));
    }

    /// `set(k, v)`: replace the last key matching ignoring case, else append.
    pub(super) fn set(&mut self, k: &str, v: &str) {
        match self.entries.iter_mut().rev().find(|(key, _)| key.as_deref().is_some_and(|key| super::java_eq_ignore_case(key, k))) {
            Some(entry) => entry.1 = v.to_string(),
            None => self.add(k, v),
        }
    }

    /// `remove(k)`: every key matching ignoring case.
    pub(super) fn remove(&mut self, k: &str) {
        self.entries.retain(|(key, _)| !key.as_deref().is_some_and(|key| super::java_eq_ignore_case(key, k)));
    }

    pub(super) fn reset(&mut self) {
        self.entries.clear();
        self.size = 0;
    }

    /// `checkNewSize`: `ProtocolException("Header size too big: …")` past 384 KiB.
    fn check_new_size(&mut self, name: i64, value: i64) -> Result<i64, Failure> {
        let new_size = self.size + name + value + 32;
        if new_size > MAX_HEADER_SIZE {
            self.entries.clear();
            return Err(Failure::Io(format!("Header size too big: {new_size} > {MAX_HEADER_SIZE}")));
        }
        Ok(new_size)
    }

    /// `parseHeader(is)` = reset + `mergeHeader(is)`: header lines up to the blank line, every
    /// byte taken as a Latin-1 char.
    fn parse_header(&mut self, conn: &mut Conn) -> Result<(), Failure> {
        self.entries.clear();
        self.size = 0;
        let mut firstc = conn.read_byte()?;
        let mut s: Vec<char> = Vec::new();
        while let Some(fc) = firstc.filter(|c| *c != b'\n' && *c != b'\r') {
            s.clear();
            let mut keyend: Option<usize> = None;
            let mut in_key = fc > b' ';
            s.push(fc as char);
            self.check_new_size(s.len() as i64, 0)?;
            let max_remaining = MAX_HEADER_SIZE - self.size - 32;
            firstc = loop {
                let Some(mut c) = conn.read_byte()? else { break None };
                match c {
                    b':' => {
                        if in_key && !s.is_empty() {
                            keyend = Some(s.len());
                        }
                        in_key = false;
                    }
                    b'\t' | b' ' => {
                        c = b' ';
                        in_key = false;
                    }
                    b'\r' | b'\n' => {
                        let mut next = conn.read_byte()?;
                        if c == b'\r' && next == Some(b'\n') {
                            next = conn.read_byte()?;
                            if next == Some(b'\r') {
                                next = conn.read_byte()?;
                            }
                        }
                        if matches!(next, Some(b'\n') | Some(b'\r')) || next.is_some_and(|n| n > b' ') {
                            break next;
                        }
                        // continuation line (or end of stream): the line break becomes a space
                        c = b' ';
                    }
                    _ => {}
                }
                s.push(c as char);
                if s.len() as i64 > max_remaining {
                    self.check_new_size(s.len() as i64, 0)?;
                }
            };
            let mut len = s.len();
            while len > 0 && s[len - 1] <= ' ' {
                len -= 1;
            }
            let (key, mut ke) = match keyend {
                Some(ke) if ke > 0 => {
                    let k: String = s[..ke].iter().collect();
                    let mut ke = ke;
                    if ke < len && s[ke] == ':' {
                        ke += 1;
                    }
                    while ke < len && s[ke] <= ' ' {
                        ke += 1;
                    }
                    (Some(k), ke)
                }
                _ => (None, 0),
            };
            if ke > len {
                ke = len;
            }
            let value: String = s[ke..len].iter().collect();
            let klen = key.as_ref().map(|k| k.chars().count()).unwrap_or(0) as i64;
            self.size = self.check_new_size(klen, value.chars().count() as i64)?;
            self.entries.push((key, value));
        }
        Ok(())
    }
}

/// How the body after the header is delimited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Framing {
    Chunked,
    /// `Content-Length` > 0 (`MeteredStream`).
    Metered(i64),
    /// Read to the end of the stream.
    Raw,
}

/// Java `Long.parseLong` (sign allowed, ASCII digits, no overflow).
pub(super) fn parse_long(s: &str) -> Option<i64> {
    let (neg, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut v: i64 = 0;
    for b in digits.bytes() {
        v = v.checked_mul(10)?.checked_sub((b - b'0') as i64)?;
    }
    if neg {
        Some(v)
    } else {
        v.checked_neg()
    }
}

/// The 3-digit code `parseHTTPHeader` sniffs for interim responses: first space, skip spaces,
/// `Integer.parseInt` of the next three chars; -1 on any failure.
fn sniff_code(status_line: Option<&str>) -> i32 {
    let Some(line) = status_line else { return -1 };
    let chars: Vec<char> = line.chars().collect();
    let Some(mut ind) = chars.iter().position(|c| *c == ' ') else { return -1 };
    while ind < chars.len() && chars[ind] == ' ' {
        ind += 1;
    }
    if ind + 3 > chars.len() {
        return -1;
    }
    let s: String = chars[ind..ind + 3].iter().collect();
    super::url::parse_int(&s).unwrap_or(-1)
}

/// `java.net.HttpURLConnection.getResponseCode()` from the status line: -1 when it cannot be
/// parsed (`HTTP/1.x <code>[ <reason>]`).
pub(super) fn response_code(status_line: Option<&str>) -> i32 {
    let Some(line) = status_line else { return -1 };
    if !line.starts_with("HTTP/1.") {
        return -1;
    }
    let Some(code_pos) = line.find(' ') else { return -1 };
    if code_pos == 0 {
        return -1;
    }
    let phrase_pos = line[code_pos + 1..].find(' ').map(|p| p + code_pos + 1).unwrap_or(line.len());
    super::url::parse_int(&line[code_pos + 1..phrase_pos]).unwrap_or(-1)
}

/// `HttpClient.parseHTTPHeader`: parse the response head into `headers` (skipping interim
/// 1xx responses) and decide the body framing.
pub(super) fn parse_http_header(conn: &mut Conn, headers: &mut Headers, request_is_head: bool) -> Result<Framing, Failure> {
    loop {
        let sniff = conn.peek(8)?;
        let nread = sniff.len();
        let is_http = sniff.len() >= 7 && &sniff[..7] == b"HTTP/1.";
        if is_http {
            headers.parse_header(conn)?;
        } else if nread != 8 {
            return Err(Failure::Io("Unexpected end of file from server".to_string()));
        } else {
            headers.reset();
            headers.set("Content-type", "unknown/unknown");
        }
        let code = sniff_code(headers.status_line());
        if code == 101 {
            headers.reset();
            return Err(Failure::Io("Unexpected 101 response from server".to_string()));
        }
        if code == 100 || (102..=199).contains(&code) {
            headers.reset();
            continue; // interim response: wait for the final one
        }
        let te = headers.find_value("Transfer-Encoding");
        if te.is_some_and(|t| t.eq_ignore_ascii_case("chunked")) {
            return Ok(Framing::Chunked);
        }
        let mut cl = headers.find_value("content-length").and_then(parse_long).unwrap_or(-1);
        if request_is_head || code == 304 || code == 204 {
            cl = 0;
        }
        return Ok(if cl > 0 { Framing::Metered(cl) } else { Framing::Raw });
    }
}

/// `new String(bytes, US_ASCII)` + `String.trim()`.
fn ascii_trimmed(bytes: &[u8]) -> String {
    let s: String = bytes.iter().map(|b| if *b < 0x80 { *b as char } else { '\u{FFFD}' }).collect();
    s.trim_matches(|c: char| c <= ' ').to_string()
}

/// `ChunkedInputStream` read to the end; trailers are appended to `headers`. Neither the body
/// nor the raw buffer (an unterminated trailer line) grows past `cap` bytes.
fn read_chunked(conn: &mut Conn, headers: &mut Headers, out: &mut Vec<u8>, cap: usize) -> Result<(), Failure> {
    #[derive(PartialEq)]
    enum State {
        Header,
        Chunk,
        Eol,
        Trailers,
    }
    let mut state = State::Header;
    let mut raw: Vec<u8> = Vec::new();
    let mut raw_pos = 0usize;
    let mut chunk_size: u64 = 0;
    let mut chunk_read: u64 = 0;
    loop {
        // processRaw(): advance as far as the buffered raw bytes allow.
        let progressed = loop {
            match state {
                State::Header => {
                    let mut pos = raw_pos;
                    let mut found = false;
                    while pos < raw.len() {
                        if raw[pos] == b'\n' {
                            found = true;
                            break;
                        }
                        pos += 1;
                        if pos - raw_pos >= MAX_CHUNK_HEADER_SIZE {
                            return Err(Failure::Io("Chunk header too long".to_string()));
                        }
                    }
                    if !found {
                        break false;
                    }
                    let digits = raw[raw_pos..=pos].iter().take_while(|b| b.is_ascii_hexdigit()).count();
                    let size = if digits == 0 {
                        None
                    } else {
                        let text = std::str::from_utf8(&raw[raw_pos..raw_pos + digits]).unwrap_or("");
                        u64::from_str_radix(text, 16).ok().filter(|v| *v <= i32::MAX as u64)
                    };
                    let Some(size) = size else {
                        return Err(Failure::Io("Bogus chunk size".to_string()));
                    };
                    raw_pos = pos + 1;
                    chunk_size = size;
                    chunk_read = 0;
                    state = if size > 0 { State::Chunk } else { State::Trailers };
                }
                State::Chunk => {
                    if raw_pos >= raw.len() {
                        break false;
                    }
                    let take = (chunk_size - chunk_read).min((raw.len() - raw_pos) as u64) as usize;
                    push_capped(out, &raw[raw_pos..raw_pos + take], cap)?;
                    raw_pos += take;
                    chunk_read += take as u64;
                    if chunk_read < chunk_size {
                        break false;
                    }
                    state = State::Eol;
                }
                State::Eol => {
                    if raw_pos + 1 >= raw.len() {
                        break false;
                    }
                    if raw[raw_pos] != b'\r' {
                        return Err(Failure::Io("missing CR".to_string()));
                    }
                    if raw[raw_pos + 1] != b'\n' {
                        return Err(Failure::Io("missing LF".to_string()));
                    }
                    raw_pos += 2;
                    state = State::Header;
                }
                State::Trailers => {
                    let Some(rel) = raw[raw_pos..].iter().position(|b| *b == b'\n') else { break false };
                    let pos = raw_pos + rel;
                    if pos == raw_pos || raw[pos - 1] != b'\r' {
                        return Err(Failure::Io("LF should be proceeded by CR".to_string()));
                    }
                    if pos == raw_pos + 1 {
                        break true; // done
                    }
                    let trailer = &raw[raw_pos..pos];
                    let Some(colon) = trailer.iter().position(|b| *b == b':') else {
                        return Err(Failure::Io("Malformed tailer - format should be key:value".to_string()));
                    };
                    let key = ascii_trimmed(&trailer[..colon]);
                    let value = ascii_trimmed(&trailer[colon + 1..]);
                    headers.add(&key, &value);
                    raw_pos = pos + 1;
                }
            }
        };
        if progressed {
            return Ok(());
        }
        if raw_pos > 0 {
            raw.drain(..raw_pos);
            raw_pos = 0;
        }
        let more = conn.read_some(READ_CHUNK)?;
        if more.is_empty() {
            return Err(Failure::Io("Premature EOF".to_string()));
        }
        push_capped(&mut raw, more, cap)?;
    }
}

/// Read the whole body as `readStream` does through the framing stream.
pub(super) fn read_body(conn: &mut Conn, framing: Framing, headers: &mut Headers) -> Result<Vec<u8>, Failure> {
    read_body_capped(conn, framing, headers, crate::host::default::MAX_ARRAY_SIZE)
}

/// [`read_body`] keeping at most `cap` bytes (`readStream`'s `ByteArrayOutputStream` cannot
/// grow past Java's array limit).
fn read_body_capped(conn: &mut Conn, framing: Framing, headers: &mut Headers, cap: usize) -> Result<Vec<u8>, Failure> {
    let mut out = Vec::new();
    match framing {
        Framing::Chunked => read_chunked(conn, headers, &mut out, cap)?,
        Framing::Metered(expected) => {
            let mut count: i64 = 0;
            while count < expected {
                let chunk = conn.read_some(READ_CHUNK)?;
                if chunk.is_empty() {
                    return Err(Failure::Io("Premature EOF".to_string()));
                }
                count += chunk.len() as i64;
                push_capped(&mut out, chunk, cap)?;
            }
        }
        Framing::Raw => loop {
            let chunk = conn.read_some(READ_CHUNK)?;
            if chunk.is_empty() {
                break;
            }
            push_capped(&mut out, chunk, cap)?;
        },
    }
    Ok(out)
}

/// Append to a buffer that cannot grow past `cap` bytes; past it, the message of the
/// `OutOfMemoryError` Java's array growth throws.
fn push_capped(buf: &mut Vec<u8>, bytes: &[u8], cap: usize) -> Result<(), Failure> {
    if buf.len() + bytes.len() > cap {
        return Err(Failure::Io(crate::host::default::array_too_large().to_string()));
    }
    buf.extend_from_slice(bytes);
    Ok(())
}

/// Java `String.hashCode()` spread by `HashMap.hash()`; the null key hashes to 0.
fn java_hash(key: Option<&str>) -> u32 {
    let Some(key) = key else { return 0 };
    let mut h: i32 = 0;
    for unit in key.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(unit as i32);
    }
    let h = h as u32;
    h ^ (h >> 16)
}

/// The iteration order of a `java.util.HashMap` (default capacity) after inserting the distinct
/// `keys` in order — including the resize a 9-deep bucket forces below 64 buckets. (Treeified
/// buckets, which need over 48 header names, are iterated as lists.)
fn hashmap_order(keys: &[Option<&str>]) -> Vec<usize> {
    let hashes: Vec<u32> = keys.iter().map(|k| java_hash(*k)).collect();
    let mut cap = 16usize;
    let mut bins: Vec<Vec<usize>> = vec![Vec::new(); cap];
    let mut size = 0usize;
    let resize = |bins: &mut Vec<Vec<usize>>, cap: &mut usize| {
        let new_cap = *cap * 2;
        let mut fresh: Vec<Vec<usize>> = vec![Vec::new(); new_cap];
        for bin in bins.iter() {
            for &i in bin {
                fresh[hashes[i] as usize & (new_cap - 1)].push(i);
            }
        }
        *bins = fresh;
        *cap = new_cap;
    };
    for (i, &hash) in hashes.iter().enumerate() {
        let b = hash as usize & (cap - 1);
        bins[b].push(i);
        if bins[b].len() >= 9 && cap < 64 {
            resize(&mut bins, &mut cap); // treeifyBin on a small table
        }
        size += 1;
        if size > cap * 3 / 4 {
            resize(&mut bins, &mut cap);
        }
    }
    bins.into_iter().flatten().collect()
}

/// `getHeaderFields()` as `DefaultPlatformProvider` copies it: one entry per distinct key
/// (case-sensitive) with its first value, in the order Java's `HashMap`s yield them (built by
/// `filterAndAddHeaders`, then re-inserted by `getFilteredHeaderFields`); the null key (status
/// line) is dropped.
pub(super) fn header_fields(headers: &Headers) -> Vec<(String, String)> {
    let mut distinct: Vec<(Option<&str>, &str)> = Vec::new();
    let mut seen: std::collections::HashSet<Option<&str>> = std::collections::HashSet::new();
    for (key, value) in &headers.entries {
        let key = key.as_deref();
        if seen.insert(key) {
            distinct.push((key, value.as_str()));
        }
    }
    let keys: Vec<Option<&str>> = distinct.iter().map(|(k, _)| *k).collect();
    let first = hashmap_order(&keys);
    let second_keys: Vec<Option<&str>> = first.iter().map(|&i| keys[i]).collect();
    let second = hashmap_order(&second_keys);
    second
        .into_iter()
        .map(|i| first[i])
        .filter_map(|i| distinct[i].0.map(|k| (k.to_string(), distinct[i].1.to_string())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(names: &[Option<&str>]) -> Headers {
        let mut h = Headers::default();
        for n in names {
            h.entries.push((n.map(str::to_string), "v".to_string()));
        }
        h
    }

    #[test]
    fn header_order_matches_java_hashmap() {
        // Observed from the Java reference for /plain.
        let h = keys(&[
            None,
            Some("Content-Type"),
            Some("X-B"),
            Some("X-A"),
            Some("x-a"),
            Some("Set-Cookie"),
            Some("Set-Cookie"),
            Some("Zeta"),
            Some("Alpha"),
            Some("Content-Length"),
        ]);
        let order: Vec<String> = header_fields(&h).into_iter().map(|(k, _)| k).collect();
        assert_eq!(order, ["Zeta", "Alpha", "Set-Cookie", "X-B", "Content-Length", "X-A", "x-a", "Content-Type"]);
        // 30 headers + Content-Length (+ the status line): capacity 64.
        let mut names: Vec<Option<String>> = vec![None];
        names.extend((0..30).map(|i| Some(format!("H{i}"))));
        names.push(Some("Content-Length".to_string()));
        let refs: Vec<Option<&str>> = names.iter().map(|n| n.as_deref()).collect();
        let order: Vec<String> = header_fields(&keys(&refs)).into_iter().map(|(k, _)| k).collect();
        let expected = "H21 H20 H23 H22 H25 H24 H27 H26 H29 H28 Content-Length H10 H0 H12 H1 H11 H2 H14 H3 H13 H4 H16 H5 H15 H6 H18 H7 H17 H8 H9 H19";
        assert_eq!(order.join(" "), expected);
    }

    #[test]
    fn status_line_parsing() {
        assert_eq!(response_code(Some("HTTP/1.1 200 OK")), 200);
        assert_eq!(response_code(Some("HTTP/1.1  200 OK")), -1);
        assert_eq!(response_code(Some("HTTP/1.1 +201")), 201);
        assert_eq!(response_code(Some("HTTP/1.0 299 Weird")), 299);
        assert_eq!(response_code(Some("HTTP/1.1 abc")), -1);
        assert_eq!(response_code(Some("HTTP/2.0 200 OK")), -1);
        assert_eq!(response_code(Some("unknown/unknown")), -1);
        assert_eq!(sniff_code(Some("HTTP/1.1  100 Continue")), 100);
        assert_eq!(parse_long("+5"), Some(5));
        assert_eq!(parse_long("-5"), Some(-5));
        assert_eq!(parse_long("abc"), None);
        assert_eq!(parse_long("99999999999999999999"), None);
    }

    /// Serve one connection: `head`, then `body` bytes (`None`: `fill` repeated until the client
    /// goes away), then close.
    fn serve(head: &'static str, body: Option<Vec<u8>>, fill: &'static [u8]) -> SocketAddr {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            if s.write_all(head.as_bytes()).is_err() {
                return;
            }
            match body {
                Some(bytes) => {
                    let _ = s.write_all(&bytes);
                }
                None => while s.write_all(fill).is_ok() {},
            }
        });
        addr
    }

    /// Head and body of one response, the body read with a `cap`-byte limit.
    fn fetch(addr: SocketAddr, cap: usize) -> Result<Vec<u8>, Failure> {
        let mut conn = Conn::connect(addr, Duration::from_secs(20)).unwrap();
        let mut headers = Headers::default();
        let framing = parse_http_header(&mut conn, &mut headers, false)?;
        read_body_capped(&mut conn, framing, &mut headers, cap)
    }

    #[test]
    fn a_body_stops_at_the_array_limit() {
        const CAP: usize = 100_000;
        let too_large = Err(Failure::Io("Required array size too large".to_string()));
        // close-delimited: exactly the limit is read, one byte more is not
        let exact = fetch(serve("HTTP/1.1 200 OK\r\n\r\n", Some(vec![b'a'; CAP]), b""), CAP);
        assert_eq!(exact.map(|b| b.len()), Ok(CAP));
        assert_eq!(fetch(serve("HTTP/1.1 200 OK\r\n\r\n", Some(vec![b'a'; CAP + 1]), b""), CAP), too_large);
        // endless bodies: close-delimited, past a huge Content-Length, chunked
        assert_eq!(fetch(serve("HTTP/1.1 200 OK\r\n\r\n", None, &[0; 4096]), CAP), too_large);
        let metered = "HTTP/1.1 200 OK\r\nContent-Length: 999999999999\r\n\r\n";
        assert_eq!(fetch(serve(metered, None, &[0; 4096]), CAP), too_large);
        let chunked = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
        assert_eq!(fetch(serve(chunked, None, b"5\r\nabcde\r\n"), CAP), too_large);
        // an unterminated trailer line fills the raw buffer, not the body
        let trailer = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nX-Trailer: ";
        assert_eq!(fetch(serve(trailer, None, &[b'a'; 4096]), CAP), too_large);
    }
}
