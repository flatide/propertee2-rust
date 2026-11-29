//! `java.net.URL` as `HttpURLConnection` uses it: the `URL(URL context, String spec)`
//! constructor plus `URLStreamHandler.parseURL` (relative resolution included — redirects
//! resolve `Location` with it). Errors are `MalformedURLException.getMessage()`.

/// A parsed URL (Java's fields; `host` keeps IPv6 brackets, `port` is -1 when absent).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Url {
    pub(super) protocol: String,
    pub(super) host: String,
    pub(super) port: i32,
    pub(super) authority: Option<String>,
    pub(super) user_info: Option<String>,
    pub(super) path: Option<String>,
    pub(super) query: Option<String>,
    pub(super) reference: Option<String>,
}

impl Url {
    /// `URL.getFile()`: path plus `?query`.
    pub(super) fn file(&self) -> String {
        let path = self.path.as_deref().unwrap_or("");
        match &self.query {
            Some(q) => format!("{path}?{q}"),
            None => path.to_string(),
        }
    }

    /// `URLStreamHandler.toExternalForm` (`URL.toString()`).
    pub(super) fn external_form(&self) -> String {
        let mut out = format!("{}:", self.protocol);
        if let Some(a) = self.authority.as_deref().filter(|a| !a.is_empty()) {
            out.push_str("//");
            out.push_str(a);
        }
        out.push_str(self.path.as_deref().unwrap_or(""));
        if let Some(q) = &self.query {
            out.push('?');
            out.push_str(q);
        }
        if let Some(r) = &self.reference {
            out.push('#');
            out.push_str(r);
        }
        out
    }

    /// The 6-argument `URLStreamHandler.setURL(u, protocol, host, port, file, ref)` as the
    /// `jar` and `mailto` handlers call it: no authority, the query after the last `?`.
    fn set_file(&mut self, file: Option<&str>, reference: Option<String>) {
        self.host = String::new();
        self.port = -1;
        self.authority = None;
        self.user_info = None;
        self.reference = reference;
        match file {
            None => {
                self.path = None;
                self.query = None;
            }
            Some(f) => match f.rfind('?') {
                Some(q) => {
                    self.path = Some(f[..q].to_string());
                    self.query = Some(f[q + 1..].to_string());
                }
                None => {
                    self.path = Some(f.to_string());
                    self.query = None;
                }
            },
        }
    }

    /// `URL.getDefaultPort()` (the handler's).
    pub(super) fn default_port(&self) -> i32 {
        match self.protocol.as_str() {
            "http" => 80,
            "https" => 443,
            "ftp" => 21,
            _ => -1,
        }
    }
}

/// The protocols the JDK has handlers for (`URL.getURLStreamHandler`).
const KNOWN_PROTOCOLS: &[&str] = &["http", "https", "ftp", "file", "jar", "jmod", "jrt", "mailto"];

/// `URL.isValidProtocol` (`Character.isLetter` / `isLetterOrDigit`). A scheme that passed
/// `URI.create` is ASCII and a `Location` value is Latin-1, where Rust's `is_alphanumeric`
/// also takes the `No` digits `¹²³¼½¾` that Java does not.
fn is_valid_protocol(p: &str) -> bool {
    let mut chars = p.chars();
    match chars.next() {
        Some(c) if c.is_alphabetic() => {}
        _ => return false,
    }
    let java_letter_or_digit = |c: char| c.is_alphanumeric() && !matches!(c, '\u{b2}' | '\u{b3}' | '\u{b9}' | '\u{bc}'..='\u{be}');
    chars.all(|c| java_letter_or_digit(c) || c == '.' || c == '+' || c == '-')
}

/// Java `Character.isWhitespace` (what `String.isBlank` tests).
fn java_is_whitespace(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | '\u{1c}'..='\u{1f}')
        || (c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{2007}' | '\u{202f}' | '\u{85}'))
}

/// `sun.net.www.protocol.jar.Handler.indexOfBangSlash`: the `/` of the last `!/`.
fn index_of_bang_slash(spec: &str) -> Option<usize> {
    spec.rfind("!/").map(|i| i + 1)
}

/// `sun.net.www.protocol.jar.Handler.parseURL` (messages: the `NullPointerException`s it throws
/// for the URL constructor to report). Only absolute `jar:` specs occur here.
fn parse_jar(u: &mut Url, spec: &str, start: usize, limit: usize) -> Result<(), String> {
    let ref_pos = spec.get(limit..).and_then(|t| t.find('#')).map(|i| i + limit);
    let ref_only = ref_pos == Some(start);
    let reference = ref_pos.map(|r| spec[r + 1..].to_string());
    let absolute = spec.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("jar:"));
    let rest = &spec[start..limit];
    if rest.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("jar:")) {
        return Err("Nested JAR URLs are not supported".to_string());
    }
    if !absolute {
        // `url:jar:…` or leading blanks: parseContextSpec on a URL that has no file yet.
        if ref_only {
            u.set_file(None, reference);
            return Ok(());
        }
        return Err(if rest.starts_with('/') {
            "Cannot invoke \"String.length()\" because \"spec\" is null".to_string()
        } else {
            "Cannot invoke \"String.lastIndexOf(int)\" because \"ctxFile\" is null".to_string()
        });
    }
    let Some(index) = index_of_bang_slash(rest) else {
        return Err("no !/ in spec".to_string());
    };
    // The inner URL must parse; JDK 25 leaves the jar name out of the message
    // (jdk.includeInExceptions has no "jar"), so only the trimmed "invalid url:" is left.
    if parse(None, &rest[..index - 1]).is_err() {
        return Err("invalid url:".to_string());
    }
    u.set_file(Some(rest), reference);
    Ok(())
}

/// `sun.net.www.protocol.mailto.Handler.parseURL`: the rest is the file, which must not be
/// blank (`RuntimeException("No email address")`); the reference is dropped.
fn parse_mailto(u: &mut Url, spec: &str, start: usize, limit: usize) -> Result<(), String> {
    let file = if start < limit { &spec[start..limit] } else { "" };
    if file.chars().all(java_is_whitespace) {
        return Err("No email address".to_string());
    }
    u.set_file(Some(file), None);
    Ok(())
}

/// Java `Character.digit(char, 10)`: the BMP decimal digits (Unicode 16.0 `Nd`, JDK 25), each
/// block ten consecutive code points from its zero. A supplementary digit is two UTF-16 units
/// in Java, neither of them a digit.
fn java_digit10(c: char) -> i32 {
    const ZEROS: [u32; 37] = [
        0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66, 0xDE6, 0xE50, 0xED0,
        0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620,
        0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
    ];
    let u = c as u32;
    let i = ZEROS.partition_point(|&z| z <= u);
    match i.checked_sub(1).map(|i| u - ZEROS[i]) {
        Some(d) if d < 10 => d as i32,
        _ => -1,
    }
}

/// Java `Integer.parseInt(CharSequence, begin, end, 10)` on `s`: `Err` is the
/// `NumberFormatException` message. Digits are `Character.digit`'s: a URL port may be written
/// in any BMP decimal digits (`:١٨٩٧٧` is port 18977).
pub(super) fn parse_int(s: &str) -> Result<i32, String> {
    let units: Vec<char> = s.chars().collect();
    let n = units.len();
    let error = |i: usize| format!("Error at index {i} in: \"{s}\"");
    if n == 0 {
        return Err("For input string: \"\"".to_string());
    }
    let first = units[0];
    let mut digit: i32 = !0xFF;
    let mut i = 1usize;
    if first != '-' && first != '+' {
        digit = java_digit10(first);
    }
    if digit >= 0 || (digit == !0xFF && n > 1) {
        let limit: i64 = if first != '-' { i32::MIN as i64 + 1 } else { i32::MIN as i64 };
        let multmin = limit / 10;
        let mut result: i64 = -((digit & 0xFF) as i64);
        if digit == !0xFF {
            result = 0;
        }
        let mut in_range = true;
        while i < n {
            digit = java_digit10(units[i]);
            i += 1;
            if digit < 0 {
                break;
            }
            in_range = result > multmin || (result == multmin && (digit as i64) <= 10 * multmin - limit);
            if !in_range {
                break;
            }
            result = 10 * result - digit as i64;
        }
        if in_range && i == n && digit >= 0 {
            return Ok(if first != '-' { (-result) as i32 } else { result as i32 });
        }
    }
    Err(error(i - if digit < -1 { 0 } else { 1 }))
}


/// Java `String.lastIndexOf(ch, from)`.
fn last_index_of(s: &str, ch: char, from: isize) -> Option<usize> {
    if from < 0 {
        return None;
    }
    let end = (from as usize + 1).min(s.len());
    s.get(..end).and_then(|h| h.rfind(ch))
}

/// `new URL(context, spec)` (`context == None` for `new URL(spec)`).
pub(super) fn parse(context: Option<&Url>, spec: &str) -> Result<Url, String> {
    let bytes = spec.as_bytes();
    let mut limit = spec.len();
    while limit > 0 && bytes[limit - 1] <= b' ' {
        limit -= 1;
    }
    let mut start = 0usize;
    while start < limit && bytes[start] <= b' ' {
        start += 1;
    }
    if bytes.len() >= start + 4 && bytes[start..start + 4].eq_ignore_ascii_case(b"url:") {
        start += 4;
    }
    let a_ref = start < bytes.len() && bytes[start] == b'#';
    let mut new_protocol: Option<String> = None;
    if !a_ref {
        let mut i = start;
        while i < limit && bytes[i] != b'/' {
            if bytes[i] == b':' {
                let candidate = spec[start..i].to_lowercase();
                if is_valid_protocol(&candidate) {
                    new_protocol = Some(candidate);
                    start = i + 1;
                }
                break;
            }
            i += 1;
        }
    }
    let mut url = Url {
        protocol: new_protocol.clone().unwrap_or_default(),
        host: String::new(),
        port: -1,
        authority: None,
        user_info: None,
        path: None,
        query: None,
        reference: None,
    };
    let mut have_protocol = new_protocol.is_some();
    let mut host: Option<String> = None;
    let mut is_relative = false;
    if let Some(ctx) = context {
        let same = match &new_protocol {
            None => true,
            Some(p) => p.eq_ignore_ascii_case(&ctx.protocol),
        };
        if same {
            if ctx.path.as_deref().is_some_and(|p| p.starts_with('/')) {
                new_protocol = None;
            }
            if new_protocol.is_none() {
                url.protocol = ctx.protocol.clone();
                url.authority = ctx.authority.clone();
                url.user_info = ctx.user_info.clone();
                host = Some(ctx.host.clone());
                url.port = ctx.port;
                url.path = ctx.path.clone();
                have_protocol = true;
                is_relative = true;
            }
        }
    }
    if !have_protocol {
        return Err(format!("no protocol: {spec}"));
    }
    if !KNOWN_PROTOCOLS.contains(&url.protocol.as_str()) {
        return Err(format!("unknown protocol: {}", url.protocol));
    }
    if let Some(i) = spec[start..].find('#').map(|i| i + start) {
        url.reference = Some(spec.get(i + 1..limit).unwrap_or("").to_string());
        limit = i;
    }
    if is_relative && start == limit {
        if let Some(ctx) = context {
            url.query = ctx.query.clone();
            if url.reference.is_none() {
                url.reference = ctx.reference.clone();
            }
        }
    }
    match url.protocol.as_str() {
        // The JDK handlers that override parseURL (`file` only maps File.separatorChar).
        "jar" => parse_jar(&mut url, spec, start, limit)?,
        "mailto" => parse_mailto(&mut url, spec, start, limit)?,
        _ => parse_url(&mut url, host, spec, start, limit)?,
    }
    Ok(url)
}

/// `URLStreamHandler.parseURL(u, spec, start, limit)`.
fn parse_url(u: &mut Url, inherited_host: Option<String>, spec_in: &str, mut start: usize, mut limit: usize) -> Result<(), String> {
    let mut spec: &str = spec_in;
    let mut authority = u.authority.clone();
    let mut user_info = u.user_info.clone();
    let mut host: Option<String> = inherited_host;
    let mut port = u.port;
    let mut path = u.path.clone();
    let mut query = u.query.clone();
    let mut is_rel_path = false;
    let mut query_only = false;

    if start < limit {
        let query_start = spec.find('?');
        query_only = query_start == Some(start);
        if let Some(qs) = query_start {
            if qs < limit {
                query = Some(spec[qs + 1..limit].to_string());
                limit = qs;
                spec = &spec[..qs];
            }
        }
    }

    let sb = spec.as_bytes();
    let is_unc = start + 4 <= limit && &sb[start..start + 4] == b"////";
    if !is_unc && start + 2 <= limit && &sb[start..start + 2] == b"//" {
        start += 2;
        let mut i = spec[start..].find('/').map(|i| i + start);
        if i.is_none_or(|i| i > limit) {
            i = spec[start..].find('?').map(|i| i + start);
            if i.is_none_or(|i| i > limit) {
                i = Some(limit);
            }
        }
        let i = i.unwrap_or(limit);
        let auth = spec[start..i].to_string();
        let mut h: Option<String> = Some(auth.clone());
        match auth.find('@') {
            Some(ind) => {
                if Some(ind) != auth.rfind('@') {
                    user_info = None;
                    h = None;
                } else {
                    user_info = Some(auth[..ind].to_string());
                    h = Some(auth[ind + 1..].to_string());
                }
            }
            None => user_info = None,
        }
        if let Some(hs) = h.clone() {
            if hs.starts_with('[') {
                // Java compares the UTF-16 index of ']' (`> 2`); `ind` here is a byte offset.
                match hs.find(']') {
                    Some(ind) if hs[..ind].encode_utf16().count() > 2 => {
                        let bracketed = hs[..ind + 1].to_string();
                        if !super::inet::is_ipv6_literal(&hs[1..ind]) {
                            return Err(super::exception_trim(&format!("Invalid host: {bracketed}")));
                        }
                        h = Some(bracketed);
                        port = -1;
                        if hs.len() > ind + 1 {
                            if hs.as_bytes()[ind + 1] == b':' {
                                let ind = ind + 1;
                                if hs.len() > ind + 1 {
                                    port = parse_int(&hs[ind + 1..])?;
                                }
                            } else {
                                return Err(super::exception_trim(&format!("Invalid authority field: {auth}")));
                            }
                        }
                    }
                    _ => return Err(super::exception_trim(&format!("Invalid authority field: {auth}"))),
                }
            } else {
                port = -1;
                if let Some(ind) = hs.find(':') {
                    if hs.len() > ind + 1 {
                        port = parse_int(&hs[ind + 1..])?;
                    }
                    h = Some(hs[..ind].to_string());
                }
            }
        } else {
            h = Some(String::new());
        }
        if port < -1 {
            return Err(format!("Invalid port number :{port}"));
        }
        host = h;
        start = i;
        if !auth.is_empty() {
            path = Some(String::new());
        }
        authority = Some(auth);
    }

    let host = host.unwrap_or_default();

    if start < limit {
        let spec_str = &spec[start..limit];
        if sb[start] == b'/' {
            path = Some(spec_str.to_string());
        } else if let Some(p) = path.as_deref().filter(|p| !p.is_empty()) {
            is_rel_path = true;
            path = Some(match p.rfind('/') {
                None if authority.is_some() => format!("/{spec_str}"),
                None => spec_str.to_string(),
                Some(ind) => format!("{}{spec_str}", &p[..ind + 1]),
            });
        } else {
            path = Some(if authority.is_some() { format!("/{spec_str}") } else { spec_str.to_string() });
        }
    } else if query_only {
        if let Some(p) = path.as_deref() {
            path = Some(match p.rfind('/') {
                None => "/".to_string(),
                Some(ind) => p[..ind + 1].to_string(),
            });
        }
    }
    let mut path = path.unwrap_or_default();

    if is_rel_path {
        // Remove embedded /./
        while let Some(i) = path.find("/./") {
            path = format!("{}{}", &path[..i], &path[i + 2..]);
        }
        // Remove embedded /../ if possible
        let mut i = 0usize;
        while let Some(found) = path[i..].find("/../").map(|f| f + i) {
            let prev = if found > 0 { last_index_of(&path, '/', found as isize - 1) } else { None };
            match prev {
                Some(l) if path[l..].find("/../").map(|f| f + l) != Some(0) => {
                    path = format!("{}{}", &path[..l], &path[found + 3..]);
                    i = 0;
                }
                _ => i = found + 3,
            }
            if i > path.len() {
                break;
            }
        }
        // Remove trailing .. if possible
        while path.ends_with("/..") {
            let Some(i) = path.find("/..") else { break };
            match last_index_of(&path, '/', i as isize - 1) {
                Some(l) => path = path[..l + 1].to_string(),
                None => break,
            }
        }
        // Remove starting .
        if path.starts_with("./") && path.len() > 2 {
            path = path[2..].to_string();
        }
        // Remove trailing .
        if path.ends_with("/.") {
            path.pop();
        }
    }

    // URLStreamHandler.setURL
    if let Some(message) = super::inet::set_url_checks(&host, user_info.as_deref(), authority.as_deref()) {
        return Err(message);
    }
    u.host = host;
    u.port = port;
    u.authority = authority;
    u.user_info = user_info;
    u.path = Some(path);
    u.query = query;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn abs(s: &str) -> Url {
        parse(None, s).unwrap()
    }

    #[test]
    fn absolute_urls() {
        let u = abs("http://127.0.0.1:18931/a/b?x=1#f");
        assert_eq!((u.protocol.as_str(), u.host.as_str(), u.port), ("http", "127.0.0.1", 18931));
        assert_eq!(u.file(), "/a/b?x=1");
        let u = abs("HTTP://h");
        assert_eq!((u.protocol.as_str(), u.file().as_str(), u.port), ("http", "", -1));
        let u = abs("http://[::1]:8080/x");
        assert_eq!((u.host.as_str(), u.port), ("[::1]", 8080));
        let u = abs("http://user@h:81/x");
        assert_eq!((u.host.as_str(), u.port, u.user_info.as_deref()), ("h", 81, Some("user")));
        assert_eq!(parse(None, "http://h:abc/").unwrap_err(), "Error at index 0 in: \"abc\"");
        assert_eq!(parse(None, "http://h:-5/").unwrap_err(), "Invalid port number :-5");
        assert_eq!(parse(None, "foo://x").unwrap_err(), "unknown protocol: foo");
        assert_eq!(parse(None, "echo").unwrap_err(), "no protocol: echo");
        assert_eq!(parse_int("99999999999"), Err("Error at index 9 in: \"99999999999\"".to_string()));
        assert_eq!(parse_int("+"), Err("Error at index 1 in: \"+\"".to_string()));
        assert_eq!(parse_int("+201"), Ok(201));
        assert_eq!(parse_int("-12"), Ok(-12));
        // Character.digit: any BMP decimal digit, no supplementary one
        assert_eq!(parse_int("\u{661}\u{668}\u{669}\u{667}\u{667}"), Ok(18977));
        assert_eq!(parse_int("\u{ff11}\u{ff18}"), Ok(18));
        assert_eq!(parse_int("1\u{e58}"), Ok(18));
        assert_eq!(parse_int("\u{1d7ce}"), Err("Error at index 0 in: \"\u{1d7ce}\"".to_string()));
        assert_eq!(parse_int("\u{b2}"), Err("Error at index 0 in: \"\u{b2}\"".to_string()));
    }

    #[test]
    fn protocol_syntax_and_handler_parsers() {
        // Character.isLetterOrDigit: no `No` digits; Latin-1 letters are letters
        assert!(!is_valid_protocol("a\u{b2}"));
        assert!(!is_valid_protocol("a\u{bc}"));
        assert!(is_valid_protocol("a\u{aa}"));
        assert!(is_valid_protocol("\u{b5}"));
        assert!(!is_valid_protocol("1a"));
        assert!(is_valid_protocol("a.b+c-d"));
        assert_eq!(parse(None, "jar:x").unwrap_err(), "no !/ in spec");
        assert_eq!(parse(None, "jar:jar:x!/y").unwrap_err(), "Nested JAR URLs are not supported");
        assert_eq!(parse(None, "jar:x!/y").unwrap_err(), "invalid url:");
        let jar = parse(None, "jar:file:/x.jar!/a?q#r").unwrap();
        assert_eq!((jar.file(), jar.host.as_str(), jar.reference.as_deref()), ("file:/x.jar!/a?q".to_string(), "", Some("r")));
        assert_eq!(parse(None, "mailto:").unwrap_err(), "No email address");
        assert_eq!(parse(None, "mailto: \t").unwrap_err(), "No email address");
        let m = parse(None, "mailto:a@b.c?subject=x#frag").unwrap();
        assert_eq!((m.file(), m.reference.clone()), ("a@b.c?subject=x".to_string(), None));
        assert_eq!(parse(None, "jrt:x?q#f").unwrap().external_form(), "jrt:x?q#f");
        assert_eq!(parse(None, "http://h:80/p?q#f").unwrap().external_form(), "http://h:80/p?q#f");
    }

    #[test]
    fn relative_resolution_matches_java() {
        // Observed from the Java reference's redirect requests.
        let base = abs("http://127.0.0.1:18931/sub/r302rel");
        assert_eq!(parse(Some(&base), "../echo/sub?q=2#frag").unwrap().file(), "/echo/sub?q=2");
        let base = abs("http://127.0.0.1:18931/a/b/loc/x");
        assert_eq!(parse(Some(&base), "//127.0.0.1:18931/echo/x").unwrap().file(), "/echo/x");
        assert_eq!(parse(Some(&base), "?only=query").unwrap().file(), "/a/b/loc/?only=query");
        assert_eq!(parse(Some(&base), "#frag").unwrap().file(), "/a/b/loc/x");
        assert_eq!(parse(Some(&base), "echo").unwrap().file(), "/a/b/loc/echo");
        assert_eq!(parse(Some(&base), "./echo").unwrap().file(), "/a/b/loc/echo");
        assert_eq!(parse(Some(&base), "/a/./b/../echo").unwrap().file(), "/a/./b/../echo");
        assert_eq!(parse(Some(&base), "../../../../echo").unwrap().file(), "/../echo");
        assert_eq!(parse(Some(&base), "echo space").unwrap().file(), "/a/b/loc/echo space");
        assert_eq!(parse(Some(&base), "").unwrap().file(), "/a/b/loc/x");
        assert_eq!(parse(Some(&base), "http:echo/opaque").unwrap().file(), "/a/b/loc/echo/opaque");
        let u = parse(Some(&base), "HTTP://127.0.0.1:18931/echo/upper").unwrap();
        assert_eq!(u.file(), "/echo/upper");
        assert_eq!(parse(None, "http:echo/opaque").unwrap().host, "");
    }
}
