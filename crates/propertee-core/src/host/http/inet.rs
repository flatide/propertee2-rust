//! How `HttpURLConnection` turns a URL host into an address and which host characters it
//! refuses (JDK 25): `java.net.InetAddress.getAllByName` with `sun.net.util.IPAddressUtil`'s
//! literal parsers, and `IPAddressUtil.checkAuthority` (run by the `HttpURLConnection`
//! constructor).
//!
//! Java parses numeric hosts itself instead of handing them to `getaddrinfo`: IPv4 literals are
//! 1-4 *decimal* parts (`127.1`, `0127.0.0.1` = 127.0.0.1, `09` = 0.0.0.9), and a BSD-style
//! literal that only `inet_aton` would accept (`0x7f.1`, `017700000001`) is rejected as
//! ambiguous. Zone ids (`[fe80::1%lo0]`): a numeric zone is the scope id, an interface name is
//! resolved by the system resolver (Java asks `NetworkInterface`).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6, ToSocketAddrs};

/// `IPAddressUtil.parseAsciiDigit` (ASCII only: `jdk.net.allowAmbiguousIPAddressLiterals` unset).
fn ascii_digit(c: char, radix: u32) -> Option<u32> {
    if !c.is_ascii() {
        return None;
    }
    c.to_digit(radix)
}

/// `IPAddressUtil.textToNumericFormatV4`: `a`, `a.b`, `a.b.c` or `a.b.c.d`, decimal parts, the
/// last one filling the remaining bytes; at most 15 chars.
pub(super) fn text_to_numeric_v4(src: &str) -> Option<[u8; 4]> {
    let len = src.encode_utf16().count();
    if len == 0 || len > 15 {
        return None;
    }
    let mut res = [0u8; 4];
    let mut tmp: i64 = 0;
    let mut curr = 0usize;
    let mut new_octet = true;
    for c in src.chars() {
        if c == '.' {
            if new_octet || !(0..=0xff).contains(&tmp) || curr == 3 {
                return None;
            }
            res[curr] = tmp as u8;
            curr += 1;
            tmp = 0;
            new_octet = true;
        } else {
            let d = ascii_digit(c, 10)?;
            tmp = tmp * 10 + d as i64;
            new_octet = false;
        }
    }
    if new_octet || tmp < 0 || tmp >= (1i64 << ((4 - curr) * 8)) {
        return None;
    }
    // Java's fall-through switch: the last part fills bytes curr..=3.
    for (i, byte) in res.iter_mut().enumerate().skip(curr) {
        *byte = (tmp >> ((3 - i) * 8)) as u8;
    }
    Some(res)
}

/// `IPAddressUtil.parseV4FieldBsd` results (the value itself is not needed here).
enum Field {
    Value,
    CantParse,
    Terminal,
}

/// `IPAddressUtil.parseV4FieldBsd(radix, buffer, fieldNumber)` on `chars[*pos..]`.
fn parse_v4_field_bsd(radix: u32, chars: &[char], pos: &mut usize, field_number: usize) -> Field {
    let initial = *pos;
    let remaining = chars.len() - *pos;
    // checkPrefix: hex needs "0x"/"0X", octal a '0' not followed by '.', decimal anything.
    let prefix_ok = match radix {
        16 => {
            let ok = remaining >= 2 && chars[*pos] == '0' && (chars[*pos + 1] == 'x' || chars[*pos + 1] == 'X');
            if remaining >= 2 {
                *pos += 2;
            }
            ok
        }
        8 => {
            let ok = remaining >= 2 && chars[*pos] == '0' && chars[*pos + 1] != '.';
            if ok {
                *pos += 1;
            } else if remaining >= 2 {
                *pos += 2;
            }
            ok
        }
        _ => remaining > 0,
    };
    if !prefix_ok {
        *pos = initial;
        return Field::CantParse;
    }
    let mut val: u64 = 0;
    let mut digits = 0usize;
    let mut dot_seen = false;
    while *pos < chars.len() && !dot_seen {
        let c = chars[*pos];
        *pos += 1;
        if c == '.' {
            dot_seen = true;
            if field_number == 3 || digits == 0 || val > 255 {
                return Field::Terminal;
            }
        } else {
            match ascii_digit(c, radix) {
                Some(d) => {
                    digits += 1;
                    val = val.saturating_mul(radix as u64).saturating_add(d as u64);
                }
                None => return Field::Terminal,
            }
        }
    }
    if !dot_seen {
        let max = (1u64 << ((4 - field_number) * 8)) - 1;
        if val > max {
            return Field::Terminal;
        }
    }
    Field::Value
}

/// `IPAddressUtil.isBsdParsableV4`: what `inet_aton` would accept (hex/octal/decimal parts).
fn is_bsd_parsable_v4(input: &str) -> bool {
    let chars: Vec<char> = input.chars().collect();
    let (Some(&first), Some(&last)) = (chars.first(), chars.last()) else { return false };
    if ascii_digit(first, 10).is_none() || last == '.' || ascii_digit(last, 16).is_none() {
        return false;
    }
    let mut pos = 0usize;
    let mut field_number = 0usize;
    while pos < chars.len() {
        let mut parsed = false;
        for radix in [16, 8, 10] {
            match parse_v4_field_bsd(radix, &chars, &mut pos, field_number) {
                Field::Value => {
                    field_number += 1;
                    parsed = true;
                    break;
                }
                Field::Terminal => return false,
                Field::CantParse => {}
            }
        }
        if !parsed {
            return false;
        }
    }
    true
}

/// `IPAddressUtil.textToNumericFormatV6` (anything after `%` is ignored). IPv4-mapped
/// addresses are returned as they are (Java converts them to 4 bytes).
pub(super) fn text_to_numeric_v6(src: &str) -> Option<[u8; 16]> {
    let all: Vec<char> = src.chars().collect();
    if src.encode_utf16().count() < 2 {
        return None;
    }
    let pc = all.iter().position(|c| *c == '%');
    if pc == Some(all.len() - 1) {
        return None;
    }
    let srcb = &all[..pc.unwrap_or(all.len())];
    let n = srcb.len();
    let mut dst = [0u8; 16];
    let mut colonp: Option<usize> = None;
    let mut i = 0usize;
    let mut j = 0usize;
    if srcb.first() == Some(&':') {
        i += 1;
        if srcb.get(i) != Some(&':') {
            return None;
        }
    }
    let mut curtok = i;
    let mut saw_xdigit = false;
    let mut val: u32 = 0;
    while i < n {
        let ch = srcb[i];
        i += 1;
        if let Some(d) = ascii_digit(ch, 16) {
            val = (val << 4) | d;
            if val > 0xffff {
                return None;
            }
            saw_xdigit = true;
            continue;
        }
        if ch == ':' {
            curtok = i;
            if !saw_xdigit {
                if colonp.is_some() {
                    return None;
                }
                colonp = Some(j);
                continue;
            } else if i == n {
                return None;
            }
            if j + 2 > 16 {
                return None;
            }
            dst[j] = (val >> 8) as u8;
            dst[j + 1] = val as u8;
            j += 2;
            saw_xdigit = false;
            val = 0;
            continue;
        }
        if ch == '.' && j + 4 <= 16 {
            let ia4: String = srcb[curtok..].iter().collect();
            if ia4.matches('.').count() != 3 {
                return None;
            }
            let v4 = text_to_numeric_v4(&ia4)?;
            dst[j..j + 4].copy_from_slice(&v4);
            j += 4;
            saw_xdigit = false;
            break;
        }
        return None;
    }
    if saw_xdigit {
        if j + 2 > 16 {
            return None;
        }
        dst[j] = (val >> 8) as u8;
        dst[j + 1] = val as u8;
        j += 2;
    }
    if let Some(cp) = colonp {
        if j == 16 {
            return None;
        }
        let moved = j - cp;
        for k in 1..=moved {
            dst[16 - k] = dst[cp + moved - k];
            dst[cp + moved - k] = 0;
        }
        j = 16;
    }
    if j != 16 {
        return None;
    }
    Some(dst)
}

/// `Inet6Address.checkNumericZone`: the zone after `%` when it is all ASCII digits (no overflow).
fn numeric_zone(s: &str) -> Option<u32> {
    let (_, zone) = s.split_once('%')?;
    let mut value: i32 = 0;
    for c in zone.chars() {
        let d = ascii_digit(c, 10)? as i32;
        if value > i32::MAX / 10 {
            return None;
        }
        value = value * 10 + d;
        if value < 0 {
            return None;
        }
    }
    Some(value as u32)
}

/// `Inet6Address.parseAddressString(host, false)` + its zone: `Err(())` is an
/// `UnknownHostException` (or an unknown interface), `Ok(None)` not an IPv6 literal.
fn parse_v6(host: &str, port: u16) -> Result<Option<SocketAddr>, ()> {
    if host.is_empty() {
        return Ok(None);
    }
    let Some(bytes) = text_to_numeric_v6(host) else { return Ok(None) };
    let addr = Ipv6Addr::from(bytes);
    let has_zone = host.contains('%');
    if let Some(v4) = addr.to_ipv4_mapped() {
        // An IPv4-mapped address must not carry a zone id.
        return if has_zone { Err(()) } else { Ok(Some(SocketAddr::new(IpAddr::V4(v4), port))) };
    }
    if !has_zone {
        return Ok(Some(SocketAddr::V6(SocketAddrV6::new(addr, port, 0, 0))));
    }
    if let Some(zone) = numeric_zone(host) {
        return Ok(Some(SocketAddr::V6(SocketAddrV6::new(addr, port, 0, zone))));
    }
    // An interface name: Java asks NetworkInterface ("no such interface …" leaves the address
    // unresolved); the system resolver maps the same names to their index, an unknown name to
    // an error or to scope 0.
    let found = (host, port).to_socket_addrs().map_err(|_| ())?.find(|a| a.is_ipv6()).ok_or(())?;
    match found {
        SocketAddr::V6(v6) if v6.scope_id() != 0 => Ok(Some(SocketAddr::V6(SocketAddrV6::new(addr, port, 0, v6.scope_id())))),
        _ => Err(()),
    }
}

/// `new InetSocketAddress(host, port)` as `NetworkClient.doConnect` builds it: the address
/// `InetAddress.getByName(host)` yields, or `None` when it stays unresolved (the connect then
/// fails with `UnknownHostException(host)`).
pub(super) fn resolve(host: &str, port: u16) -> Option<SocketAddr> {
    if host.is_empty() {
        // impl.loopbackAddress() (IPv4 unless java.net.preferIPv6Addresses)
        return Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port));
    }
    if host.contains('\0') {
        return None; // "NUL character not allowed in hostname"
    }
    let (name, ipv6_expected) = if host.starts_with('[') {
        if host.encode_utf16().count() > 2 && host.ends_with(']') {
            (&host[1..host.len() - 1], true)
        } else {
            return None;
        }
    } else {
        (host, false)
    };
    let first = name.chars().next()?;
    if ascii_digit(first, 16).is_some() || first == ':' {
        if !ipv6_expected {
            if let Some(b) = text_to_numeric_v4(name) {
                return Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::from(b)), port));
            }
            if is_bsd_parsable_v4(name) {
                return None; // ambiguous literal
            }
        }
        match parse_v6(name, port) {
            Ok(Some(addr)) => return Some(addr),
            Err(()) => return None,
            Ok(None) if name.contains(':') || ipv6_expected => return None,
            Ok(None) => {}
        }
    } else if ipv6_expected {
        return None;
    }
    // The name service: IPv4 addresses first (java.net.preferIPv6Addresses=false).
    let addrs: Vec<SocketAddr> = (name, port).to_socket_addrs().ok()?.collect();
    let chosen = addrs.iter().find(|a| a.is_ipv4()).or_else(|| addrs.first()).copied()?;
    Some(match chosen {
        SocketAddr::V6(v6) => match v6.ip().to_ipv4_mapped() {
            Some(v4) => SocketAddr::new(IpAddr::V4(v4), port),
            None => chosen,
        },
        SocketAddr::V4(_) => chosen,
    })
}

/// `IPAddressUtil.isIPv6LiteralAddress`.
pub(super) fn is_ipv6_literal(s: &str) -> bool {
    text_to_numeric_v6(s).is_some()
}

// `IPAddressUtil` character masks (`match(c, lowMask, highMask)`, ASCII only).
const L_NON_PRINTABLE: u64 = 0xffff_ffff;
const H_NON_PRINTABLE: u64 = 0x8000_0000_0000_0000;
const L_EXCLUDE: u64 = 0x8400_8008_ffff_ffff;
const H_EXCLUDE: u64 = 0x8000_0000_3800_0001;
const L_COLON: u64 = 0x0400_0000_0000_0000;
const L_AUTH_DELIMS: u64 = 0x0400_0000_0000_0000;
const H_AUTH_DELIMS: u64 = 0x2800_0001;
const L_SLASH: u64 = 0x0000_8000_0000_0000;
const L_EXCLUDED_DELIMS: u64 = 0x5000_0005_0000_0000;
const H_UNWISE: u64 = 0x3800_0001_7800_0000;
const H_IPV6_DELIMS: u64 = 0x2800_0000;
const H_BACKSLASH: u64 = 0x1000_0000;
const L_FRAGMENT: u64 = 0x0000_0008_0000_0000;
const L_QUERY: u64 = 0x8000_0000_0000_0000;
const L_USERINFO_MASK: u64 = L_EXCLUDE & !L_COLON;
const H_USERINFO_MASK: u64 = H_EXCLUDE;
const L_HOSTNAME_MASK: u64 = L_NON_PRINTABLE | L_SLASH | L_EXCLUDED_DELIMS;
const H_HOSTNAME_MASK: u64 = H_NON_PRINTABLE | H_UNWISE;
const L_SCOPE_MASK: u64 = L_NON_PRINTABLE | L_SLASH | L_FRAGMENT | L_QUERY;
const H_SCOPE_MASK: u64 = H_NON_PRINTABLE | H_IPV6_DELIMS | H_BACKSLASH;

/// Characters that normalize to URL delimiters (`IPAddressUtil.OTHERS`).
const OTHERS: [u16; 17] = [8263, 8264, 8265, 8448, 8449, 8453, 8454, 10868, 65109, 65110, 65119, 65131, 65283, 65295, 65306, 65311, 65312];

fn mask_match(c: u16, low: u64, high: u64) -> bool {
    if c < 64 {
        (1u64 << c) & low != 0
    } else if c < 128 {
        (1u64 << (c - 64)) & high != 0
    } else {
        false
    }
}

/// `IPAddressUtil.scan(s, low, high[, others])`: the first flagged UTF-16 unit.
fn scan(s: &str, low: u64, high: u64, others: bool) -> Option<u16> {
    s.encode_utf16().find(|&c| mask_match(c, low, high) || (others && OTHERS.binary_search(&c).is_ok()))
}

/// `IPAddressUtil.describeChar`.
fn describe_char(c: u16) -> String {
    match c {
        10 => "LF".to_string(),
        13 => "CR".to_string(),
        0..=31 | 127 => format!("control char (code={c})"),
        92 => "'\\'".to_string(),
        _ => format!("'{}'", char::from_u32(c as u32).unwrap_or('\u{FFFD}')),
    }
}

/// `IPAddressUtil.checkHost` (early URL parsing, the default).
fn check_host(host: &str) -> Option<String> {
    if host.starts_with('[') && host.ends_with(']') && host.len() >= 2 {
        let inner = &host[1..host.len() - 1];
        if !is_ipv6_literal(inner) {
            return Some("Unrecognized IPv6 address format".to_string());
        }
        if let Some(i) = inner.find('%') {
            if let Some(c) = scan(&inner[i..], L_SCOPE_MASK, H_SCOPE_MASK, false) {
                return Some(format!("Illegal character found in IPv6 scoped address: {}", describe_char(c)));
            }
        }
        return None;
    }
    scan(host, L_EXCLUDE | L_HOSTNAME_MASK, H_EXCLUDE | H_HOSTNAME_MASK, true)
        .map(|c| format!("Illegal character found in host: {}", describe_char(c)))
}

/// The checks `URLStreamHandler.setURL` makes for a built-in handler (every JDK protocol) at
/// the end of parsing — host, then user info, then authority — whose message the URL
/// constructor reports as a `MalformedURLException`. (They subsume the `checkAuthority` the
/// `HttpURLConnection` constructor repeats.)
pub(super) fn set_url_checks(host: &str, user_info: Option<&str>, authority: Option<&str>) -> Option<String> {
    if let Some(m) = check_host(host) {
        return Some(m);
    }
    if let Some(c) = user_info.and_then(|u| scan(u, L_USERINFO_MASK, H_USERINFO_MASK, false)) {
        return Some(format!("Illegal character found in user-info: {}", describe_char(c)));
    }
    authority
        .and_then(|a| scan(a, L_EXCLUDE & !L_AUTH_DELIMS, H_EXCLUDE & !H_AUTH_DELIMS, false))
        .map(|c| format!("Illegal character found in authority: {}", describe_char(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v4(s: &str) -> Option<String> {
        text_to_numeric_v4(s).map(|b| Ipv4Addr::from(b).to_string())
    }

    #[test]
    fn ipv4_literals_are_decimal() {
        assert_eq!(v4("127.0.0.1").as_deref(), Some("127.0.0.1"));
        assert_eq!(v4("127.1").as_deref(), Some("127.0.0.1"));
        assert_eq!(v4("127.0.1").as_deref(), Some("127.0.0.1"));
        assert_eq!(v4("2130706433").as_deref(), Some("127.0.0.1"));
        assert_eq!(v4("0127.0.0.1").as_deref(), Some("127.0.0.1"));
        assert_eq!(v4("127.0.0.010").as_deref(), Some("127.0.0.10"));
        assert_eq!(v4("09").as_deref(), Some("0.0.0.9"));
        assert_eq!(v4("4294967296"), None);
        assert_eq!(v4("256.0.0.1"), None);
        assert_eq!(v4("1.2.3.4.5"), None);
        assert_eq!(v4("1..2"), None);
        assert_eq!(v4("1.2.3."), None);
        assert_eq!(v4("0000000000000001"), None); // over 15 chars
        assert_eq!(v4("0x7f.1"), None);
    }

    #[test]
    fn ambiguous_literals() {
        for s in ["0x7f.1", "0x7f000001", "017700000001", "0x7f.0.0.1", "0X7F.0.0.1", "127.0x0.0.1", "127.0.0.0x1", "0.0x7f", "1.0x1"] {
            assert!(text_to_numeric_v4(s).is_none() && is_bsd_parsable_v4(s), "{s}");
        }
        for s in ["1.2.3.4.5", "0x", "256.0.0.1", "a0.1", "1e100.invalid", "08.0.0.1x", "127.0.0.1."] {
            assert!(!is_bsd_parsable_v4(s), "{s}");
        }
        assert!(resolve("0x7f.1", 1).is_none());
        assert_eq!(resolve("0127.0.0.1", 80), Some("127.0.0.1:80".parse().unwrap()));
        assert_eq!(resolve("", 80), Some("127.0.0.1:80".parse().unwrap()));
        assert_eq!(resolve("[::ffff:127.0.0.1]", 80), Some("127.0.0.1:80".parse().unwrap()));
        assert_eq!(resolve("[::1]", 80), Some("[::1]:80".parse().unwrap()));
        assert!(resolve("[::1", 80).is_none());
        assert!(resolve("[]", 80).is_none());
        assert!(resolve("[x]", 80).is_none());
    }

    #[test]
    fn ipv6_literals_follow_ip_address_util() {
        assert!(is_ipv6_literal("::1"));
        assert!(is_ipv6_literal("::1.02.3.4")); // leading zero in the IPv4 part is decimal
        assert!(is_ipv6_literal("::00001")); // a group is checked by value, not by length
        assert!(is_ipv6_literal("fe80::1%lo0"));
        assert!(!is_ipv6_literal("fe80::1%"));
        assert!(!is_ipv6_literal("::1.2.3"));
        assert!(!is_ipv6_literal("1::2::3"));
        assert!(!is_ipv6_literal(":1"));
        assert!(!is_ipv6_literal("1:"));
        assert!(!is_ipv6_literal("1:2:3:4:5:6:7:8:9"));
        assert!(!is_ipv6_literal("::10000"));
        assert_eq!(text_to_numeric_v6("1:2:3:4:5:6:7:8"), Some(Ipv6Addr::new(1, 2, 3, 4, 5, 6, 7, 8).octets()));
        assert_eq!(text_to_numeric_v6("1::8"), Some(Ipv6Addr::new(1, 0, 0, 0, 0, 0, 0, 8).octets()));
    }

    #[test]
    fn set_url_character_checks() {
        let host = |h: &str| set_url_checks(h, None, None);
        assert_eq!(host("a\u{ff20}b").as_deref(), Some("Illegal character found in host: '\u{ff20}'"));
        assert_eq!(host("a\u{2047}b").as_deref(), Some("Illegal character found in host: '\u{2047}'"));
        assert_eq!(host("a b").as_deref(), Some("Illegal character found in host: ' '"));
        assert_eq!(host("a\\b").as_deref(), Some("Illegal character found in host: '\\'"));
        assert_eq!(host("a\nb").as_deref(), Some("Illegal character found in host: LF"));
        assert_eq!(host("a\u{0}b").as_deref(), Some("Illegal character found in host: control char (code=0)"));
        assert_eq!(host("a\u{1}b").as_deref(), Some("Illegal character found in host: control char (code=1)"));
        assert_eq!(set_url_checks("h", Some("a/b"), None).as_deref(), Some("Illegal character found in user-info: '/'"));
        assert_eq!(set_url_checks("h", Some("u\u{ff20}x:pw"), None), None);
        // the host is checked before the user info
        assert_eq!(set_url_checks("a b", Some("a/b"), None).as_deref(), Some("Illegal character found in host: ' '"));
        assert_eq!(set_url_checks("h", None, Some("u\u{7f}@h")).as_deref(), Some("Illegal character found in authority: control char (code=127)"));
        for ok in ["a,b", "a!b", "a$b", "a%41b", "a_b", "a~b", "a\u{e9}b", "", "[::1]", "[fe80::1%lo0]"] {
            assert_eq!(host(ok), None, "{ok}");
        }
        assert_eq!(host("[::x]").as_deref(), Some("Unrecognized IPv6 address format"));
        assert_eq!(host("[fe80::1%l\\o]").as_deref(), Some("Illegal character found in IPv6 scoped address: '\\'"));
    }
}
