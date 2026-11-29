//! `URI.create(url)` as the gate `DefaultPlatformProvider.httpRequest` passes a URL through:
//! a port of `java.net.URI.Parser.parse(false)` that only validates and reports Java's
//! `URISyntaxException` message (`<reason> at index <i>: <input>`). Indices are UTF-16 code
//! unit offsets, like Java's.

/// Java `URI.match(c, lowMask, highMask)`.
fn matches(c: u16, low: u64, high: u64) -> bool {
    if c == 0 {
        return false;
    }
    if c < 64 {
        return (1u64 << c) & low != 0;
    }
    if c < 128 {
        return (1u64 << (c - 64)) & high != 0;
    }
    false
}

const L_DIGIT: u64 = 0x3FF000000000000;
const H_DIGIT: u64 = 0;
const H_UPALPHA: u64 = 0x7FFFFFE;
const H_LOWALPHA: u64 = 0x7FFFFFE00000000;
const L_ALPHA: u64 = 0;
const H_ALPHA: u64 = H_LOWALPHA | H_UPALPHA;
const L_ALPHANUM: u64 = L_DIGIT | L_ALPHA;
const H_ALPHANUM: u64 = H_DIGIT | H_ALPHA;
const L_HEX: u64 = L_DIGIT;
const H_HEX: u64 = 0x7E0000007E;
const L_MARK: u64 = 0x678200000000;
const H_MARK: u64 = 0x4000000080000000;
const L_UNRESERVED: u64 = L_ALPHANUM | L_MARK;
const H_UNRESERVED: u64 = H_ALPHANUM | H_MARK;
const L_RESERVED: u64 = 0xAC00985000000000;
const H_RESERVED: u64 = 0x28000001;
const L_ESCAPED: u64 = 1;
const H_ESCAPED: u64 = 0;
const L_URIC: u64 = L_RESERVED | L_UNRESERVED | L_ESCAPED;
const H_URIC: u64 = H_RESERVED | H_UNRESERVED | H_ESCAPED;
const L_PCHAR: u64 = L_UNRESERVED | L_ESCAPED | 0x2400185000000000;
const H_PCHAR: u64 = H_UNRESERVED | H_ESCAPED | 0x1;
const L_PATH: u64 = L_PCHAR | 0x800800000000000;
const H_PATH: u64 = H_PCHAR;
const L_DASH: u64 = 0x200000000000;
const H_DASH: u64 = 0;
const L_DOT: u64 = 0x400000000000;
const H_DOT: u64 = 0;
const L_USERINFO: u64 = L_UNRESERVED | L_ESCAPED | 0x2C00185000000000;
const H_USERINFO: u64 = H_UNRESERVED | H_ESCAPED;
const L_REG_NAME: u64 = L_UNRESERVED | L_ESCAPED | 0x2C00185000000000;
const H_REG_NAME: u64 = H_UNRESERVED | H_ESCAPED | 0x1;
const L_SERVER: u64 = L_USERINFO | L_ALPHANUM | L_DASH | 0x400400000000000;
const H_SERVER: u64 = H_USERINFO | H_ALPHANUM | H_DASH | 0x28000001;
const L_SERVER_PERCENT: u64 = L_SERVER | 0x2000000000;
const H_SERVER_PERCENT: u64 = H_SERVER;
const L_SCHEME: u64 = L_ALPHA | L_DIGIT | 0x680000000000;
const H_SCHEME: u64 = H_ALPHA | H_DIGIT;
const L_SCOPE_ID: u64 = L_ALPHANUM | 0x400000000000;
const H_SCOPE_ID: u64 = H_ALPHANUM | 0x80000000;

/// Java `Character.isSpaceChar` (Zs/Zl/Zp) for code units above U+0080.
fn is_space_char(c: u16) -> bool {
    matches!(c, 0x00A0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000)
}

/// Java `Character.isISOControl`.
fn is_iso_control(c: u16) -> bool {
    c <= 0x1F || (0x7F..=0x9F).contains(&c)
}

/// The parsed shape the HTTP gate needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct UriShape {
    /// `URI.isAbsolute()` (a scheme is present).
    pub(super) absolute: bool,
}

struct Parser<'a> {
    input: &'a str,
    s: Vec<u16>,
    ipv6_bytes: i32,
}

type R<T> = Result<T, String>;

impl<'a> Parser<'a> {
    /// `fail(reason, p)`: JDK 25 formats the input through `Exceptions.formatMsg`, which trims
    /// spaces (the index still counts the original input).
    fn fail(&self, reason: &str, p: usize) -> String {
        format!("{reason} at index {p}: {}", super::exception_trim(self.input))
    }

    fn fail_no_index(&self, reason: &str) -> String {
        format!("{reason}: {}", super::exception_trim(self.input))
    }

    fn fail_expecting(&self, expected: &str, p: usize) -> String {
        self.fail(&format!("Expected {expected}"), p)
    }

    fn at(&self, start: usize, end: usize, c: u8) -> bool {
        start < end && self.s[start] == c as u16
    }

    fn at_str(&self, start: usize, end: usize, lit: &str) -> bool {
        let lit: Vec<u16> = lit.encode_utf16().collect();
        if lit.len() > end.saturating_sub(start) {
            return false;
        }
        self.s[start..start + lit.len()] == lit[..]
    }

    fn scan_char(&self, start: usize, end: usize, c: u8) -> usize {
        if start < end && self.s[start] == c as u16 {
            start + 1
        } else {
            start
        }
    }

    /// `scan(start, end, err, stop)`: `None` stands for Java's -1.
    fn scan_err_stop(&self, start: usize, end: usize, err: &str, stop: &str) -> Option<usize> {
        let mut p = start;
        while p < end {
            let c = self.s[p];
            if c < 128 && err.as_bytes().contains(&(c as u8)) {
                return None;
            }
            if c < 128 && stop.as_bytes().contains(&(c as u8)) {
                break;
            }
            p += 1;
        }
        Some(p)
    }

    fn scan_stop(&self, start: usize, end: usize, stop: &str) -> usize {
        let mut p = start;
        while p < end {
            let c = self.s[p];
            if c < 128 && stop.as_bytes().contains(&(c as u8)) {
                break;
            }
            p += 1;
        }
        p
    }

    fn scan_escape(&self, start: usize, n: usize, first: u16) -> R<usize> {
        let p = start;
        if first == b'%' as u16 {
            if p + 3 <= n && matches(self.s[p + 1], L_HEX, H_HEX) && matches(self.s[p + 2], L_HEX, H_HEX) {
                return Ok(p + 3);
            }
            return Err(self.fail("Malformed escape pair", p));
        } else if first > 128 && !is_space_char(first) && !is_iso_control(first) {
            return Ok(p + 1);
        }
        Ok(p)
    }

    fn scan_mask(&self, start: usize, n: usize, low: u64, high: u64) -> R<usize> {
        let mut p = start;
        while p < n {
            let c = self.s[p];
            if matches(c, low, high) {
                p += 1;
                continue;
            }
            if low & L_ESCAPED != 0 {
                let q = self.scan_escape(p, n, c)?;
                if q > p {
                    p = q;
                    continue;
                }
            }
            break;
        }
        Ok(p)
    }

    fn check_chars(&self, start: usize, end: usize, low: u64, high: u64, what: &str) -> R<()> {
        let p = self.scan_mask(start, end, low, high)?;
        if p < end {
            return Err(self.fail(&format!("Illegal character in {what}"), p));
        }
        Ok(())
    }

    fn check_char(&self, p: usize, low: u64, high: u64, what: &str) -> R<()> {
        self.check_chars(p, p + 1, low, high, what)
    }

    fn parse(&mut self) -> R<UriShape> {
        let n = self.s.len();
        let mut absolute = false;
        let scanned = self.scan_err_stop(0, n, "/?#", ":");
        let mut p;
        match scanned {
            Some(q) if self.at(q, n, b':') => {
                if q == 0 {
                    return Err(self.fail_expecting("scheme name", 0));
                }
                self.check_char(0, L_ALPHA, H_ALPHA, "scheme name")?;
                self.check_chars(1, q, L_SCHEME, H_SCHEME, "scheme name")?;
                absolute = true;
                p = q + 1;
                if self.at(p, n, b'/') {
                    p = self.parse_hierarchical(p, n)?;
                } else {
                    let q = self.scan_stop(p, n, "#");
                    if q <= p {
                        return Err(self.fail_expecting("scheme-specific part", p));
                    }
                    self.check_chars(p, q, L_URIC, H_URIC, "opaque part")?;
                    p = q;
                }
            }
            _ => {
                p = self.parse_hierarchical(0, n)?;
            }
        }
        if self.at(p, n, b'#') {
            self.check_chars(p + 1, n, L_URIC, H_URIC, "fragment")?;
            p = n;
        }
        if p < n {
            return Err(self.fail("end of URI", p));
        }
        Ok(UriShape { absolute })
    }

    fn parse_hierarchical(&mut self, start: usize, n: usize) -> R<usize> {
        let mut p = start;
        if self.at(p, n, b'/') && self.at(p + 1, n, b'/') {
            p += 2;
            let q = self.scan_stop(p, n, "/?#");
            if q > p {
                p = self.parse_authority(p, q)?;
            } else if q < n {
                // DEVIATION (Java's): empty authority before a path, query or fragment.
            } else {
                return Err(self.fail_expecting("authority", p));
            }
        }
        let q = self.scan_stop(p, n, "?#");
        self.check_chars(p, q, L_PATH, H_PATH, "path")?;
        p = q;
        if self.at(p, n, b'?') {
            p += 1;
            let q = self.scan_stop(p, n, "#");
            self.check_chars(p, q, L_URIC, H_URIC, "query")?;
            p = q;
        }
        Ok(p)
    }

    fn parse_authority(&mut self, start: usize, n: usize) -> R<usize> {
        let p = start;
        let server_chars = if self.scan_stop(p, n, "]") > p {
            self.scan_mask(p, n, L_SERVER_PERCENT, H_SERVER_PERCENT)? == n
        } else {
            self.scan_mask(p, n, L_SERVER, H_SERVER)? == n
        };
        let qreg = self.scan_mask(p, n, L_REG_NAME, H_REG_NAME)?;
        let reg_chars = qreg == n;
        if reg_chars && !server_chars {
            return Ok(n); // registry-based authority
        }
        let skip_parse_exception = reg_chars; // !requireServerAuthority && regChars
        let mut q = p;
        let mut ex: Option<String> = None;
        if server_chars {
            match self.parse_server(p, n, skip_parse_exception) {
                Ok(end) => {
                    if end < n {
                        if !skip_parse_exception {
                            // Thrown inside Java's try: kept like any parseServer failure.
                            ex = Some(self.fail_expecting("end of authority", end));
                        }
                        q = p;
                    } else {
                        q = end;
                    }
                }
                Err(e) => {
                    ex = Some(e);
                    q = p;
                }
            }
        }
        if q < n {
            if reg_chars {
                // Registry-based authority.
            } else if let Some(e) = ex {
                return Err(e);
            } else {
                return Err(self.fail("Illegal character in authority", if server_chars { q } else { qreg }));
            }
        }
        Ok(n)
    }

    fn parse_server(&mut self, start: usize, n: usize, skip_parse_exception: bool) -> R<usize> {
        let mut p = start;
        // userinfo
        if let Some(q) = self.scan_err_stop(p, n, "/?#", "@") {
            if q >= p && self.at(q, n, b'@') {
                self.check_chars(p, q, L_USERINFO, H_USERINFO, "user info")?;
                p = q + 1;
            }
        }
        // hostname, IPv4 address, or IPv6 address
        if self.at(p, n, b'[') {
            p += 1;
            let q = self.scan_err_stop(p, n, "/?#", "]");
            match q {
                Some(q) if q > p && self.at(q, n, b']') => {
                    let r = self.scan_stop(p, q, "%");
                    if r > p {
                        self.parse_ipv6_reference(p, r)?;
                        if r + 1 == q {
                            return Err(self.fail_no_index("scope id expected"));
                        }
                        self.check_chars(r + 1, q, L_SCOPE_ID, H_SCOPE_ID, "scope id")?;
                    } else {
                        self.parse_ipv6_reference(p, q)?;
                    }
                    p = q + 1;
                }
                other => {
                    // failExpecting(..., q); Java's q = -1 (an error char first) has no index.
                    return Err(match other {
                        Some(q) => self.fail_expecting("closing bracket for IPv6 address", q),
                        None => self.fail_no_index("Expected closing bracket for IPv6 address"),
                    });
                }
            }
        } else {
            let mut q = self.parse_ipv4_address(p, n);
            if q.map(|q| q <= p).unwrap_or(true) {
                q = Some(self.parse_hostname(p, n, skip_parse_exception)?);
            }
            p = q.unwrap_or(p);
        }
        // port
        if self.at(p, n, b':') {
            p += 1;
            let q = self.scan_stop(p, n, "/");
            if q > p {
                self.check_chars(p, q, L_DIGIT, H_DIGIT, "port number")?;
                let digits: String = String::from_utf16_lossy(&self.s[p..q]);
                if digits.parse::<i32>().is_err() {
                    return Err(self.fail("Malformed port number", p));
                }
                p = q;
            }
        } else if p < n && skip_parse_exception {
            return Ok(p);
        }
        if p < n {
            return Err(self.fail_expecting("port number", p));
        }
        Ok(p)
    }

    fn scan_byte(&self, start: usize, n: usize) -> R<usize> {
        let p = start;
        let q = self.scan_mask(p, n, L_DIGIT, H_DIGIT)?;
        if q <= p {
            return Ok(q);
        }
        let mut i = p;
        loop {
            let j = self.scan_char(i, q, b'0');
            if j > i {
                i = j;
            } else {
                break;
            }
        }
        let significant = q - i;
        if significant < 3 {
            return Ok(q);
        }
        if significant > 3 {
            return Ok(p);
        }
        let value: i32 = String::from_utf16_lossy(&self.s[p..q]).parse().unwrap_or(i32::MAX);
        if value > 255 {
            return Ok(p);
        }
        Ok(q)
    }

    /// `scanIPv4Address`: `Ok(None)` is Java's -1.
    fn scan_ipv4_address(&self, start: usize, n: usize, strict: bool) -> R<Option<usize>> {
        let mut p = start;
        let m = self.scan_mask(p, n, L_DIGIT | L_DOT, H_DIGIT | H_DOT)?;
        if m <= p || (strict && m != n) {
            return Ok(None);
        }
        // byte '.' byte '.' byte '.' byte, stopping at the first part that does not scan.
        let mut q = p;
        let mut complete = true;
        for part in 0..7 {
            q = if part % 2 == 0 { self.scan_byte(p, m)? } else { self.scan_char(p, m, b'.') };
            if q <= p {
                complete = false;
                break;
            }
            p = q;
        }
        if complete && q >= m {
            return Ok(Some(q));
        }
        if strict {
            return Err(self.fail("Malformed IPv4 address", q));
        }
        Ok(None)
    }

    fn take_ipv4_address(&self, start: usize, n: usize, expected: &str) -> R<usize> {
        match self.scan_ipv4_address(start, n, true)? {
            Some(p) if p > start => Ok(p),
            _ => Err(self.fail_expecting(expected, start)),
        }
    }

    /// `parseIPv4Address`: `None` is Java's -1.
    fn parse_ipv4_address(&self, start: usize, n: usize) -> Option<usize> {
        let p = match self.scan_ipv4_address(start, n, false) {
            Ok(Some(p)) => p,
            _ => return None,
        };
        if p > start && p < n && self.s[p] != b':' as u16 {
            return None;
        }
        Some(p)
    }

    fn parse_hostname(&self, start: usize, n: usize, skip_parse_exception: bool) -> R<usize> {
        let mut p = start;
        let mut l: Option<usize> = None;
        loop {
            let q = self.scan_mask(p, n, L_ALPHANUM, H_ALPHANUM)?;
            if q <= p {
                break;
            }
            l = Some(p);
            p = q;
            let q = self.scan_mask(p, n, L_ALPHANUM | L_DASH, H_ALPHANUM | H_DASH)?;
            if q > p {
                if self.s[q - 1] == b'-' as u16 {
                    return Err(self.fail("Illegal character in hostname", q - 1));
                }
                p = q;
            }
            let q = self.scan_char(p, n, b'.');
            if q <= p {
                break;
            }
            p = q;
            if p >= n {
                break;
            }
        }
        if p < n && !self.at(p, n, b':') {
            if skip_parse_exception {
                return Ok(p);
            }
            return Err(self.fail("Illegal character in hostname", p));
        }
        let Some(l) = l else {
            return Err(self.fail_expecting("hostname", start));
        };
        if l > start && !matches(self.s[l], L_ALPHA, H_ALPHA) {
            return Err(self.fail("Illegal character in hostname", l));
        }
        Ok(p)
    }

    fn parse_ipv6_reference(&mut self, start: usize, n: usize) -> R<usize> {
        let mut p = start;
        let mut compressed = false;
        let q = self.scan_hex_seq(p, n)?;
        match q {
            Some(q) if q > p => {
                p = q;
                if self.at_str(p, n, "::") {
                    compressed = true;
                    p = self.scan_hex_post(p + 2, n)?;
                } else if self.at(p, n, b':') {
                    p = self.take_ipv4_address(p + 1, n, "IPv4 address")?;
                    self.ipv6_bytes += 4;
                }
            }
            _ => {
                if self.at_str(p, n, "::") {
                    compressed = true;
                    p = self.scan_hex_post(p + 2, n)?;
                }
            }
        }
        if p < n {
            return Err(self.fail("Malformed IPv6 address", start));
        }
        if self.ipv6_bytes > 16 {
            return Err(self.fail("IPv6 address too long", start));
        }
        if !compressed && self.ipv6_bytes < 16 {
            return Err(self.fail("IPv6 address too short", start));
        }
        if compressed && self.ipv6_bytes == 16 {
            return Err(self.fail("Malformed IPv6 address", start));
        }
        Ok(p)
    }

    fn scan_hex_post(&mut self, start: usize, n: usize) -> R<usize> {
        let mut p = start;
        if p == n {
            return Ok(p);
        }
        match self.scan_hex_seq(p, n)? {
            Some(q) if q > p => {
                p = q;
                if self.at(p, n, b':') {
                    p += 1;
                    p = self.take_ipv4_address(p, n, "hex digits or IPv4 address")?;
                    self.ipv6_bytes += 4;
                }
            }
            _ => {
                p = self.take_ipv4_address(p, n, "hex digits or IPv4 address")?;
                self.ipv6_bytes += 4;
            }
        }
        Ok(p)
    }

    /// `scanHexSeq`: `Ok(None)` is Java's -1.
    fn scan_hex_seq(&mut self, start: usize, n: usize) -> R<Option<usize>> {
        let mut p = start;
        let q = self.scan_mask(p, n, L_HEX, H_HEX)?;
        if q <= p {
            return Ok(None);
        }
        if self.at(q, n, b'.') {
            return Ok(None);
        }
        if q > p + 4 {
            return Err(self.fail("IPv6 hexadecimal digit sequence too long", p));
        }
        self.ipv6_bytes += 2;
        p = q;
        while p < n {
            if !self.at(p, n, b':') {
                break;
            }
            if self.at(p + 1, n, b':') {
                break;
            }
            p += 1;
            let q = self.scan_mask(p, n, L_HEX, H_HEX)?;
            if q <= p {
                return Err(self.fail_expecting("digits for an IPv6 address", p));
            }
            if self.at(q, n, b'.') {
                p -= 1;
                break;
            }
            if q > p + 4 {
                return Err(self.fail("IPv6 hexadecimal digit sequence too long", p));
            }
            self.ipv6_bytes += 2;
            p = q;
        }
        Ok(Some(p))
    }
}

/// `new URI(input)`: `Err` is `URISyntaxException.getMessage()`.
pub(super) fn check(input: &str) -> Result<UriShape, String> {
    let mut parser = Parser { input, s: input.encode_utf16().collect(), ipv6_bytes: 0 };
    parser.parse()
}

#[cfg(test)]
mod tests {
    use super::check;

    #[test]
    fn messages_match_java() {
        // Observed from the Java reference.
        let cases = [
            ("http://127.0.0.1:18931/a b", "Illegal character in path at index 24: http://127.0.0.1:18931/a b"),
            (
                "http://127.0.0.1:18931/search?q=hello world",
                "Illegal character in query at index 37: http://127.0.0.1:18931/search?q=hello world",
            ),
            ("http://exa mple.com/", "Illegal character in authority at index 10: http://exa mple.com/"),
            ("http:", "Expected scheme-specific part at index 5: http:"),
            ("http://", "Expected authority at index 7: http://"),
            ("://x", "Expected scheme name at index 0: ://x"),
            ("http://[::1/x", "Expected closing bracket for IPv6 address at index 11: http://[::1/x"),
            ("http://127.0.0.1:18931/%zz", "Malformed escape pair at index 23: http://127.0.0.1:18931/%zz"),
            ("http://127.0.0.1:18931/<x>", "Illegal character in path at index 23: http://127.0.0.1:18931/<x>"),
            ("http://127.0.0.1:18931\\x", "Illegal character in authority at index 22: http://127.0.0.1:18931\\x"),
        ];
        for (input, msg) in cases {
            assert_eq!(check(input), Err(msg.to_string()), "{input}");
        }
        for ok in [
            "http://127.0.0.1:18931/é?ü=1",
            "http://user@127.0.0.1:18931/x",
            "HTTP://127.0.0.1:18931/upper",
            "http://127.0.0.1:18931/x#frag",
            "http:/127.0.0.1:18931/x",
            "http:x",
            "http://127.0.0.1:/x",
            "http://a_b.example/x",
            "http://[::1]:18931/x",
            "http://[fe80::1%25lo0]:1/",
            "http:///x",
            "http://127.0.0.1:99999/",
            "http://127.0.0.1:abc/",
            "",
            "example.com",
        ] {
            assert!(check(ok).is_ok(), "{ok}");
        }
        assert!(!check("example.com").unwrap().absolute);
        assert!(check("ftp://x/y").unwrap().absolute);
    }
}
