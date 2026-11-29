//! The local UTC offset of [`super::SystemClock`] with JVM default-zone semantics (Java
//! `TimeZone.getDefault()` as used by `LocalDate.now()`/`LocalTime.now()`; JDK
//! `TimeZone_md.c` + `TimeZone.setDefaultZone`), std only (native).
//!
//! Resolution of the `TZ` environment value, in the JVM's order:
//! 1. unset or empty → the platform zone (Linux: `/etc/timezone`, then) `/etc/localtime`;
//! 2. one leading `:` is ignored (Linux: also a `posix/` prefix);
//! 3. Java custom ids `GMT±h[h][[:]mm[:ss]]` (JDK 25) are fixed offsets — note `GMT+5` is
//!    UTC**+**5 for the JVM (POSIX/libc read it as UTC−5);
//! 4. the JDK's `SystemV/*` ids (`SystemV/EST5`, `SystemV/EST5EDT`, …), which no OS tz database
//!    has any more, follow the JDK's rules; Java's three-letter ids (`JST`, `PST`, `EST`, … — JDK
//!    25 `ZoneId.SHORT_IDS`) map to their tzdb zones;
//! 5. a zoneinfo name (or absolute path) is read as a TZif file (v1–v4, the 64-bit section when
//!    present, the footer POSIX rule beyond the last transition) under `/usr/share/zoneinfo` or
//!    `/var/db/timezone/zoneinfo`;
//! 6. otherwise a POSIX TZ string (`KST-9`, `EST5EDT,M3.2.0,M11.1.0`, `<+0330>-3:30`) — the JVM
//!    asks libc for the current offset of such a value; here its rule is evaluated per instant;
//! 7. anything else is UTC (the JVM falls back to GMT).
//!
//! Offsets of 24 h or more become UTC (the JVM's `GMT±hh:mm` re-parse rejects them).
//! Leap-second records are skipped. Each distinct `TZ` value is resolved once per process and
//! then cached, as the JVM resolves its default zone once (`TimeZone.defaultTimeZone`): DATE and
//! TIME stay cheap, and later edits of the zone files are not seen.
//!
//! The rules are the operating system's tz database (its TZif files), apart from the
//! `SystemV/*` ids of item 4, which carry the JDK's own rules. The JVM takes the rules of the
//! zone ids it knows from the database bundled with the JDK (`lib/tzdb.dat`), so DATE and TIME
//! differ where the two versions do, and its stderr warning for a three-letter id has no
//! counterpart here (documented deviations).

use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

const ZONEINFO_DIRS: [&str; 2] = ["/usr/share/zoneinfo", "/var/db/timezone/zoneinfo"];
const MAX_TZIF_BYTES: u64 = 1 << 20;

/// Resolved zones by `TZ` value (`None` = unset); cleared when full (hosts use one or two).
static ZONES: Mutex<Vec<(Option<String>, Arc<Zone>)>> = Mutex::new(Vec::new());
const MAX_CACHED_ZONES: usize = 16;

/// The UTC offset in minutes (rounded to the nearest minute) at `epoch_ms` for the `TZ` value
/// `tz` (`None` = unset).
pub(super) fn local_offset_minutes(tz: Option<&str>, epoch_ms: i64) -> i32 {
    let secs = epoch_ms.div_euclid(1000);
    let off = cached_zone(tz).offset_at(secs);
    let off = if off.unsigned_abs() >= 24 * 3600 { 0 } else { off };
    (off + 30).div_euclid(60)
}

fn cached_zone(tz: Option<&str>) -> Arc<Zone> {
    let hit = ZONES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|(key, _)| key.as_deref() == tz)
        .map(|(_, zone)| Arc::clone(zone));
    if let Some(zone) = hit {
        return zone;
    }
    let zone = Arc::new(resolve(tz)); // file IO outside the lock
    let mut cache = ZONES.lock().unwrap_or_else(PoisonError::into_inner);
    if cache.len() >= MAX_CACHED_ZONES {
        cache.clear();
    }
    cache.push((tz.map(str::to_owned), Arc::clone(&zone)));
    zone
}

enum Zone {
    /// Seconds east of UTC.
    Fixed(i32),
    Posix(PosixTz),
    Tzif(Tzif),
    /// A JDK `SystemV/…DT` zone: its standard offset (seconds east) and the SystemV rule.
    SystemV(i32),
}

impl Zone {
    fn offset_at(&self, t: i64) -> i32 {
        match self {
            Zone::Fixed(off) => *off,
            Zone::Posix(p) => p.offset_at(t),
            Zone::Tzif(z) => z.offset_at(t),
            Zone::SystemV(std_off) => systemv_offset_at(*std_off, t),
        }
    }
}

fn resolve(tz: Option<&str>) -> Zone {
    match tz {
        None | Some("") => platform_zone(),
        Some(value) => named_zone(value, true).unwrap_or(Zone::Fixed(0)),
    }
}

/// JDK `getPlatformTimeZoneID`: Debian's `/etc/timezone` (Linux), else `/etc/localtime`.
fn platform_zone() -> Zone {
    #[cfg(target_os = "linux")]
    if let Some(zone) = etc_timezone() {
        return zone;
    }
    load_tzif(Path::new("/etc/localtime")).unwrap_or(Zone::Fixed(0))
}

#[cfg(target_os = "linux")]
fn etc_timezone() -> Option<Zone> {
    let mut text = String::new();
    std::fs::File::open("/etc/timezone").ok()?.take(4096).read_to_string(&mut text).ok()?;
    let line = text.split('\n').next().unwrap_or("");
    if line.is_empty() {
        return None;
    }
    // an id the JVM does not know falls back to the libc offset, i.e. /etc/localtime
    named_zone(line, false)
}

fn named_zone(value: &str, posix_fallback: bool) -> Option<Zone> {
    let name = value.strip_prefix(':').unwrap_or(value);
    #[cfg(target_os = "linux")]
    let name = name.strip_prefix("posix/").unwrap_or(name);
    if let Some(off) = java_custom_id(name) {
        return Some(Zone::Fixed(off));
    }
    if let Some(zone) = java_systemv_id(name) {
        return Some(zone);
    }
    let file = java_short_id(name).unwrap_or(name);
    if let Some(zone) = zoneinfo(file) {
        return Some(zone);
    }
    if posix_fallback {
        if let Some(rule) = PosixTz::parse(name) {
            return Some(Zone::Posix(rule));
        }
    }
    None
}

/// JDK 25 `TimeZone.parseCustomTimeZone`: `GMT` + sign + `h`, `hh`, `hmm`, `hhmm`, `h[h]:mm` or
/// `h[h]:mm:ss`; hours <= 23, minutes and seconds <= 59.
fn java_custom_id(id: &str) -> Option<i32> {
    let b = id.as_bytes();
    if b.len() < 5 || !id.starts_with("GMT") {
        return None;
    }
    let negative = match b[3] {
        b'-' => true,
        b'+' => false,
        _ => return None,
    };
    let (mut hours, mut minutes, mut num, mut delims, mut len) = (0u32, 0u32, 0u32, 0u32, 0u32);
    for &c in &b[4..] {
        if c == b':' {
            if delims > 1 || len == 0 || len > 2 {
                return None;
            }
            if delims == 0 {
                hours = num;
            } else {
                minutes = num;
            }
            delims += 1;
            num = 0;
            len = 0;
            continue;
        }
        if !c.is_ascii_digit() {
            return None;
        }
        num = num.saturating_mul(10).saturating_add(u32::from(c - b'0'));
        len += 1;
    }
    match delims {
        0 if len <= 2 => {
            hours = num;
            num = 0;
        }
        0 if len <= 4 => {
            hours = num / 100;
            minutes = num % 100;
            num = 0;
        }
        0 => return None,
        1 if len == 2 => {
            minutes = num;
            num = 0;
        }
        1 => return None,
        _ if len != 2 => return None,
        _ => {} // `num` holds the seconds
    }
    if hours > 23 || minutes > 59 || num > 59 {
        return None;
    }
    let off = (hours * 3600 + minutes * 60 + num) as i32; // < 24h
    Some(if negative { -off } else { off })
}

/// JDK 25 `ZoneId.SHORT_IDS`, which `ZoneInfoFile` merges into its aliases: the deprecated
/// three-letter ids the JVM still resolves (with a warning) as `TimeZone` ids.
fn java_short_id(id: &str) -> Option<&'static str> {
    Some(match id {
        "ACT" => "Australia/Darwin",
        "AET" => "Australia/Sydney",
        "AGT" => "America/Argentina/Buenos_Aires",
        "ART" => "Africa/Cairo",
        "AST" => "America/Anchorage",
        "BET" => "America/Sao_Paulo",
        "BST" => "Asia/Dhaka",
        "CAT" => "Africa/Harare",
        "CNT" => "America/St_Johns",
        "CST" => "America/Chicago",
        "CTT" => "Asia/Shanghai",
        "EAT" => "Africa/Addis_Ababa",
        "ECT" => "Europe/Paris",
        "IET" => "America/Indiana/Indianapolis",
        "IST" => "Asia/Kolkata",
        "JST" => "Asia/Tokyo",
        "MIT" => "Pacific/Apia",
        "NET" => "Asia/Yerevan",
        "NST" => "Pacific/Auckland",
        "PLT" => "Asia/Karachi",
        "PNT" => "America/Phoenix",
        "PRT" => "America/Puerto_Rico",
        "PST" => "America/Los_Angeles",
        "SST" => "Pacific/Guadalcanal",
        "VST" => "Asia/Ho_Chi_Minh",
        "EST" => "America/Panama",
        "MST" => "America/Phoenix",
        "HST" => "Pacific/Honolulu",
        _ => return None,
    })
}

/// The JDK's 13 `SystemV/*` ids: its tzdb still compiles the `systemv` file that IANA dropped in
/// 2020b, so no zoneinfo directory has them (macOS never had them). The standard-time ids are
/// fixed offsets (`SystemV/EST5` = UTC−5); the `…DT` ids follow the SystemV rule
/// ([`systemv_offset_at`]).
fn java_systemv_id(id: &str) -> Option<Zone> {
    let (west_hours, daylight) = match id.strip_prefix("SystemV/")? {
        "AST4" => (4, false),
        "AST4ADT" => (4, true),
        "EST5" => (5, false),
        "EST5EDT" => (5, true),
        "CST6" => (6, false),
        "CST6CDT" => (6, true),
        "MST7" => (7, false),
        "MST7MDT" => (7, true),
        "PST8" => (8, false),
        "PST8PDT" => (8, true),
        "YST9" => (9, false),
        "YST9YDT" => (9, true),
        "HST10" => (10, false),
        _ => return None,
    };
    let std_off = -west_hours * 3600;
    Some(if daylight { Zone::SystemV(std_off) } else { Zone::Fixed(std_off) })
}

/// The offset at `t` of a JDK `SystemV/…DT` zone (JDK tzdb rule `SystemV`, as java.time compiles
/// it): one hour of daylight time from the last Sunday of April to the last Sunday of October,
/// both at 02:00 wall time (1974: January 6 to the last Sunday of November; 1975: February 23 to
/// the last Sunday of October). The compiled transitions start in 1900: standard time before.
fn systemv_offset_at(std_off: i32, t: i64) -> i32 {
    let year = year_of_days((t + i64::from(std_off)).div_euclid(86_400));
    if year < 1900 {
        return std_off;
    }
    let last_sunday = |month| DateRule::MonthWeekDay { month, week: 5, wday: 0 };
    let (start, end) = match year {
        1974 => (DateRule::Julian0(5), last_sunday(11)),  // January 6
        1975 => (DateRule::Julian0(53), last_sunday(10)), // February 23
        _ => (last_sunday(4), last_sunday(10)),
    };
    let at_two = |date| Transition { date, time: 2 * 3600 };
    let rule = PosixTz { std_off, dst: Some(DstRule { off: std_off + 3600, start: at_two(start), end: at_two(end) }) };
    rule.offset_at(t)
}

/// A TZif file named like libc does: an absolute path as is, else under the zoneinfo directory
/// (`..` components are followed, as libc does for a non-setuid process).
fn zoneinfo(name: &str) -> Option<Zone> {
    if name.is_empty() {
        return None;
    }
    if name.starts_with('/') {
        return load_tzif(Path::new(name));
    }
    ZONEINFO_DIRS.iter().find_map(|dir| load_tzif(&Path::new(dir).join(name)))
}

fn load_tzif(path: &Path) -> Option<Zone> {
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut data = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX_TZIF_BYTES).read_to_end(&mut data).ok()?;
    Tzif::parse(&data).map(Zone::Tzif)
}

// ---- TZif (RFC 8536) -------------------------------------------------------------------

/// A parsed TZif file: transition times (UTC seconds, ascending), the local time type index of
/// each, the types' UTC offsets (seconds east), and the footer rule.
struct Tzif {
    transitions: Vec<i64>,
    type_index: Vec<u8>,
    offsets: Vec<i32>,
    footer: Option<PosixTz>,
}

struct Header {
    version: u8,
    isutcnt: usize,
    isstdcnt: usize,
    leapcnt: usize,
    timecnt: usize,
    typecnt: usize,
    charcnt: usize,
}

const HEADER_LEN: usize = 44;

impl Header {
    fn read(data: &[u8], at: usize) -> Option<Header> {
        let h = data.get(at..at.checked_add(HEADER_LEN)?)?;
        if &h[0..4] != b"TZif" {
            return None;
        }
        let count = |i: usize| -> usize {
            let o = 20 + 4 * i;
            u32::from_be_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]) as usize
        };
        Some(Header {
            version: h[4],
            isutcnt: count(0),
            isstdcnt: count(1),
            leapcnt: count(2),
            timecnt: count(3),
            typecnt: count(4),
            charcnt: count(5),
        })
    }

    /// Size of the data block that follows this header (`time_size` = 4 for v1, 8 for v2+).
    fn data_len(&self, time_size: usize) -> Option<usize> {
        let times = self.timecnt.checked_mul(time_size)?;
        let types = self.typecnt.checked_mul(6)?;
        let leaps = self.leapcnt.checked_mul(time_size + 4)?;
        times
            .checked_add(self.timecnt)?
            .checked_add(types)?
            .checked_add(self.charcnt)?
            .checked_add(leaps)?
            .checked_add(self.isstdcnt)?
            .checked_add(self.isutcnt)
    }
}

impl Tzif {
    fn parse(data: &[u8]) -> Option<Tzif> {
        let v1 = Header::read(data, 0)?;
        if v1.version == 0 {
            let (transitions, type_index, offsets) = Tzif::body(data, HEADER_LEN, &v1, 4)?;
            return Some(Tzif { transitions, type_index, offsets, footer: None });
        }
        let second = HEADER_LEN.checked_add(v1.data_len(4)?)?;
        let v2 = Header::read(data, second)?;
        let body_at = second + HEADER_LEN;
        let (transitions, type_index, offsets) = Tzif::body(data, body_at, &v2, 8)?;
        let footer_at = body_at.checked_add(v2.data_len(8)?)?;
        let footer = Tzif::footer(data, footer_at);
        Some(Tzif { transitions, type_index, offsets, footer })
    }

    #[allow(clippy::type_complexity)]
    fn body(data: &[u8], at: usize, h: &Header, time_size: usize) -> Option<(Vec<i64>, Vec<u8>, Vec<i32>)> {
        if h.typecnt == 0 {
            return None;
        }
        let times_len = h.timecnt.checked_mul(time_size)?;
        let times = data.get(at..at.checked_add(times_len)?)?;
        let idx_at = at + times_len;
        let idx = data.get(idx_at..idx_at.checked_add(h.timecnt)?)?;
        let types_at = idx_at + h.timecnt;
        let types = data.get(types_at..types_at.checked_add(h.typecnt.checked_mul(6)?)?)?;

        let mut transitions = Vec::with_capacity(h.timecnt);
        for c in times.chunks_exact(time_size) {
            let t = if time_size == 8 {
                i64::from_be_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]])
            } else {
                i64::from(i32::from_be_bytes([c[0], c[1], c[2], c[3]]))
            };
            if transitions.last().is_some_and(|&prev| prev >= t) {
                return None; // transitions must ascend (RFC 8536 §3.2)
            }
            transitions.push(t);
        }
        if idx.iter().any(|&i| usize::from(i) >= h.typecnt) {
            return None;
        }
        let offsets = types.chunks_exact(6).map(|c| i32::from_be_bytes([c[0], c[1], c[2], c[3]])).collect();
        Some((transitions, idx.to_vec(), offsets))
    }

    /// `\n<POSIX TZ string>\n` after the v2+ data; an empty or unparsable string is no rule.
    fn footer(data: &[u8], at: usize) -> Option<PosixTz> {
        let rest = data.get(at..)?;
        let rest = rest.strip_prefix(b"\n")?;
        let end = rest.iter().position(|&c| c == b'\n')?;
        let text = std::str::from_utf8(&rest[..end]).ok()?;
        PosixTz::parse(text)
    }

    fn offset_at(&self, t: i64) -> i32 {
        let first_type = self.offsets.first().copied().unwrap_or(0);
        let (Some(&first), Some(&last)) = (self.transitions.first(), self.transitions.last()) else {
            return self.footer.as_ref().map_or(first_type, |f| f.offset_at(t));
        };
        if t >= last {
            if let Some(f) = &self.footer {
                return f.offset_at(t);
            }
        }
        if t < first {
            return first_type; // RFC 8536: time type 0 before the first transition
        }
        let i = self.transitions.partition_point(|&x| x <= t).saturating_sub(1);
        self.type_index.get(i).and_then(|&ti| self.offsets.get(usize::from(ti))).copied().unwrap_or(first_type)
    }
}

// ---- POSIX TZ strings (POSIX.1-2017 §8.3 + tzcode/RFC 8536 extensions) -----------------

/// `std offset [dst [offset] [,start[/time],end[/time]]]`, offsets kept as seconds EAST of UTC
/// (the string itself counts west).
#[derive(Clone, Debug, PartialEq)]
struct PosixTz {
    std_off: i32,
    dst: Option<DstRule>,
}

#[derive(Clone, Debug, PartialEq)]
struct DstRule {
    off: i32,
    start: Transition,
    end: Transition,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Transition {
    date: DateRule,
    /// Seconds after local midnight (may be negative or exceed a day, up to ±167 h).
    time: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum DateRule {
    /// `Jn`: 1..=365, February 29 never counted.
    Julian1(u16),
    /// `n`: 0..=365, February 29 counted.
    Julian0(u16),
    /// `Mm.w.d`: day `d` (0 = Sunday) of week `w` (5 = last) of month `m`.
    MonthWeekDay { month: u8, week: u8, wday: u8 },
}

/// The default when a DST name has no rule: the US rule (tzcode's `posixrules` fallback).
const DEFAULT_START: Transition =
    Transition { date: DateRule::MonthWeekDay { month: 3, week: 2, wday: 0 }, time: 7200 };
const DEFAULT_END: Transition = Transition { date: DateRule::MonthWeekDay { month: 11, week: 1, wday: 0 }, time: 7200 };

const MAX_HOURS: u32 = 167;

struct Cursor<'a> {
    b: &'a [u8],
    i: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn done(&self) -> bool {
        self.i >= self.b.len()
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    /// A zone abbreviation: 3+ letters, or `<…>` with 3+ alphanumerics/`+`/`-`.
    fn name(&mut self) -> Option<()> {
        let start;
        if self.eat(b'<') {
            start = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'-') {
                self.i += 1;
            }
            let len = self.i - start;
            if !self.eat(b'>') || len < 3 {
                return None;
            }
        } else {
            start = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                self.i += 1;
            }
            if self.i - start < 3 {
                return None;
            }
        }
        Some(())
    }

    fn number(&mut self, max: u32) -> Option<u32> {
        let start = self.i;
        let mut n: u32 = 0;
        while let Some(c) = self.peek().filter(u8::is_ascii_digit) {
            n = n.saturating_mul(10).saturating_add(u32::from(c - b'0'));
            self.i += 1;
        }
        if self.i == start || n > max {
            return None;
        }
        Some(n)
    }

    /// `[+|-]hh[:mm[:ss]]` in seconds (sign as written). Seconds may be 60 (tzcode's leap-second
    /// allowance; glibc clamps it to 59, the same minute).
    fn hms(&mut self) -> Option<i32> {
        let negative = if self.eat(b'-') {
            true
        } else {
            self.eat(b'+');
            false
        };
        let mut secs = self.number(MAX_HOURS)? * 3600;
        if self.eat(b':') {
            secs += self.number(59)? * 60;
            if self.eat(b':') {
                secs += self.number(60)?;
            }
        }
        let secs = secs as i32; // <= 167h59m60s
        Some(if negative { -secs } else { secs })
    }

    fn transition(&mut self) -> Option<Transition> {
        let date = if self.eat(b'J') {
            DateRule::Julian1(self.number(365).filter(|&n| n >= 1)? as u16)
        } else if self.eat(b'M') {
            let month = self.number(12).filter(|&m| m >= 1)? as u8;
            if !self.eat(b'.') {
                return None;
            }
            let week = self.number(5).filter(|&w| w >= 1)? as u8;
            if !self.eat(b'.') {
                return None;
            }
            let wday = self.number(6)? as u8;
            DateRule::MonthWeekDay { month, week, wday }
        } else {
            DateRule::Julian0(self.number(365)? as u16)
        };
        let time = if self.eat(b'/') { self.hms()? } else { 7200 };
        Some(Transition { date, time })
    }
}

impl PosixTz {
    fn parse(s: &str) -> Option<PosixTz> {
        let mut c = Cursor { b: s.as_bytes(), i: 0 };
        c.name()?;
        let std_west = c.hms()?;
        if c.done() {
            return Some(PosixTz { std_off: -std_west, dst: None });
        }
        c.name()?;
        let dst_west = if !c.done() && c.peek() != Some(b',') { c.hms()? } else { std_west - 3600 };
        let (start, end) = if c.done() {
            (DEFAULT_START, DEFAULT_END)
        } else {
            if !c.eat(b',') {
                return None;
            }
            let start = c.transition()?;
            if !c.eat(b',') {
                return None;
            }
            (start, c.transition()?)
        };
        if !c.done() {
            return None;
        }
        Some(PosixTz { std_off: -std_west, dst: Some(DstRule { off: -dst_west, start, end }) })
    }

    fn offset_at(&self, t: i64) -> i32 {
        let Some(dst) = &self.dst else {
            return self.std_off;
        };
        // the rule's year is the local (standard time) year of `t`
        let year = year_of_days((t + i64::from(self.std_off)).div_euclid(86_400));
        // DST starts at a local standard time and ends at a local daylight time
        let start = dst.start.utc(year, self.std_off);
        let end = dst.end.utc(year, dst.off);
        let in_dst = if start <= end { t >= start && t < end } else { !(t >= end && t < start) };
        if in_dst {
            dst.off
        } else {
            self.std_off
        }
    }
}

impl Transition {
    fn utc(&self, year: i64, local_off_east: i32) -> i64 {
        let day = days_from_civil(year, 1, 1) + self.date.day_of_year(year);
        day * 86_400 + i64::from(self.time) - i64::from(local_off_east)
    }
}

impl DateRule {
    /// 0-based day of `year`.
    fn day_of_year(&self, year: i64) -> i64 {
        match *self {
            DateRule::Julian1(n) => {
                let n = i64::from(n);
                n - 1 + i64::from(is_leap(year) && n >= 60)
            }
            DateRule::Julian0(n) => i64::from(n),
            DateRule::MonthWeekDay { month, week, wday } => {
                let first = days_from_civil(year, month, 1);
                let first_wday = (first + 4).rem_euclid(7); // 1970-01-01 was a Thursday
                let mut day = (i64::from(wday) - first_wday).rem_euclid(7) + 7 * (i64::from(week) - 1);
                let len = days_in_month(year, month);
                while day >= len {
                    day -= 7;
                }
                first - days_from_civil(year, 1, 1) + day
            }
        }
    }
}

fn is_leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

fn days_in_month(y: i64, m: u8) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if is_leap(y) => 29,
        _ => 28,
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date (H. Hinnant's `days_from_civil`).
fn days_from_civil(y: i64, m: u8, d: u8) -> i64 {
    let (m, d) = (i64::from(m), i64::from(d));
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil year of a day count (H. Hinnant's `civil_from_days`).
fn year_of_days(days: i64) -> i64 {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let y = yoe + era * 400;
    if mp >= 10 {
        y + 1
    } else {
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn posix(s: &str) -> PosixTz {
        PosixTz::parse(s).unwrap_or_else(|| panic!("unparsable POSIX TZ {s:?}"))
    }

    #[test]
    fn civil_dates() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(days_from_civil(1969, 12, 31), -1);
        assert_eq!(year_of_days(0), 1970);
        assert_eq!(year_of_days(-1), 1969);
        assert_eq!(year_of_days(days_from_civil(2024, 12, 31)), 2024);
        assert_eq!(year_of_days(days_from_civil(2025, 1, 1)), 2025);
        assert_eq!(year_of_days(days_from_civil(1600, 2, 29)), 1600);
    }

    #[test]
    fn posix_fixed_offsets() {
        assert_eq!(posix("KST-9").offset_at(0), 9 * 3600);
        assert_eq!(posix("UTC0").offset_at(0), 0);
        assert_eq!(posix("<+0330>-3:30").offset_at(0), 3 * 3600 + 1800);
        assert_eq!(posix("<-03>3").offset_at(0), -3 * 3600);
        assert_eq!(posix("GMT+5:3").offset_at(0), -(5 * 3600 + 180));
        assert_eq!(posix("EST+5").offset_at(0), -5 * 3600);
        assert!(PosixTz::parse("UTC").is_none());
        assert!(PosixTz::parse("Asia/Seoul").is_none());
        assert!(PosixTz::parse("garbage").is_none());
        assert!(PosixTz::parse("KS-9").is_none());
        assert!(PosixTz::parse("KST-9 ").is_none());
        assert!(PosixTz::parse("<AB>1").is_none());
    }

    #[test]
    fn posix_us_rule() {
        let ny = posix("EST5EDT,M3.2.0,M11.1.0");
        // 2025-03-09 06:59:59 UTC = 01:59:59 EST; 07:00:00 UTC = 03:00 EDT
        let start = days_from_civil(2025, 3, 9) * 86_400 + 7 * 3600;
        assert_eq!(ny.offset_at(start - 1), -5 * 3600);
        assert_eq!(ny.offset_at(start), -4 * 3600);
        // 2025-11-02 05:59:59 UTC = 01:59:59 EDT; 06:00 UTC = 01:00 EST
        let end = days_from_civil(2025, 11, 2) * 86_400 + 6 * 3600;
        assert_eq!(ny.offset_at(end - 1), -4 * 3600);
        assert_eq!(ny.offset_at(end), -5 * 3600);
        // no rule = the US default
        assert_eq!(posix("EST5EDT").offset_at(start), -4 * 3600);
        // XYZ3: DST starts at 02:00 local standard time = 05:00 UTC
        assert_eq!(posix("XYZ3XYZT").offset_at(start - 3 * 3600), -3 * 3600);
        assert_eq!(posix("XYZ3XYZT").offset_at(start - 2 * 3600), -2 * 3600);
    }

    #[test]
    fn posix_southern_and_extended_rules() {
        // Lord Howe: +10:30 standard, +11 DST from the first Sunday of October to the first Sunday of April
        let lh = posix("<+1030>-10:30<+11>-11,M10.1.0,M4.1.0");
        let july = days_from_civil(2024, 7, 3) * 86_400;
        let jan = days_from_civil(2025, 1, 15) * 86_400;
        assert_eq!(lh.offset_at(july), 10 * 3600 + 1800);
        assert_eq!(lh.offset_at(jan), 11 * 3600);
        // all-year DST as zic writes it
        let perm = posix("EST5EDT,0/0,J365/25");
        assert_eq!(perm.offset_at(july), -4 * 3600);
        assert_eq!(perm.offset_at(jan), -4 * 3600);
        // Julian forms: J60 is March 1 even in leap years; 59 (zero-based) is Feb 29 in leap years
        assert_eq!(DateRule::Julian1(60).day_of_year(2024), 60);
        assert_eq!(DateRule::Julian1(60).day_of_year(2025), 59);
        assert_eq!(DateRule::Julian0(59).day_of_year(2024), 59);
        // last Sunday of October 2025 = Oct 26
        assert_eq!(
            DateRule::MonthWeekDay { month: 10, week: 5, wday: 0 }.day_of_year(2025),
            days_from_civil(2025, 10, 26) - days_from_civil(2025, 1, 1)
        );
        // v3 times beyond 24 h and negative
        assert!(PosixTz::parse("<-02>2<-01>,M3.5.0/-1,M10.5.0/0").is_some());
        assert!(PosixTz::parse("XXX3YYY,M3.2.0/167,M11.1.0/2").is_some());
        assert!(PosixTz::parse("XXX3YYY,M3.2.0/168,M11.1.0/2").is_none());
        assert!(PosixTz::parse("XXX3YYY,M13.2.0,M11.1.0").is_none());
        assert!(PosixTz::parse("XXX3YYY,M3.6.0,M11.1.0").is_none());
        assert!(PosixTz::parse("XXX3YYY,J0,J365").is_none());
    }

    #[test]
    fn java_custom_ids() {
        assert_eq!(java_custom_id("GMT+5"), Some(5 * 3600));
        assert_eq!(java_custom_id("GMT-9"), Some(-9 * 3600));
        assert_eq!(java_custom_id("GMT+05:30"), Some(5 * 3600 + 1800));
        assert_eq!(java_custom_id("GMT+0530"), Some(5 * 3600 + 1800));
        assert_eq!(java_custom_id("GMT+530"), Some(5 * 3600 + 1800));
        assert_eq!(java_custom_id("GMT-0"), Some(0));
        assert_eq!(java_custom_id("GMT+24"), None);
        assert_eq!(java_custom_id("GMT+5:3"), None);
        assert_eq!(java_custom_id("GMT+"), None);
        assert_eq!(java_custom_id("GMT0"), None);
        assert_eq!(java_custom_id("UTC+9"), None);
        // JDK 25 forms
        assert_eq!(java_custom_id("GMT+05:30:15"), Some(5 * 3600 + 1800 + 15));
        assert_eq!(java_custom_id("GMT+5:30"), Some(5 * 3600 + 1800));
        assert_eq!(java_custom_id("GMT+1234"), Some(12 * 3600 + 34 * 60));
        assert_eq!(java_custom_id("GMT-0930"), Some(-(9 * 3600 + 1800)));
        assert_eq!(java_custom_id("GMT+12345"), None);
        assert_eq!(java_custom_id("GMT+05:30:"), None);
        assert_eq!(java_custom_id("GMT+:30"), None);
        assert_eq!(java_custom_id("GMT+5:30:1"), None);
        assert_eq!(java_custom_id("GMT+05:30:15:00"), None);
    }

    /// A synthetic TZif: v1 only, or v2 with a footer.
    fn tzif(version: u8, transitions: &[i64], idx: &[u8], offsets: &[i32], footer: &str) -> Vec<u8> {
        fn header(version: u8, timecnt: usize, typecnt: usize, charcnt: usize) -> Vec<u8> {
            let mut h = b"TZif".to_vec();
            h.push(version);
            h.extend_from_slice(&[0; 15]);
            for n in [0, 0, 0, timecnt, typecnt, charcnt] {
                h.extend_from_slice(&(n as u32).to_be_bytes());
            }
            h
        }
        fn body(transitions: &[i64], idx: &[u8], offsets: &[i32], wide: bool) -> Vec<u8> {
            let mut b = Vec::new();
            for &t in transitions {
                if wide {
                    b.extend_from_slice(&t.to_be_bytes());
                } else {
                    b.extend_from_slice(&(t as i32).to_be_bytes());
                }
            }
            b.extend_from_slice(idx);
            for &o in offsets {
                b.extend_from_slice(&o.to_be_bytes());
                b.extend_from_slice(&[0, 0]);
            }
            b.extend_from_slice(b"X\0");
            b
        }
        let mut out = header(version, transitions.len(), offsets.len(), 2);
        out.extend(body(transitions, idx, offsets, false));
        if version != 0 {
            out.extend(header(version, transitions.len(), offsets.len(), 2));
            out.extend(body(transitions, idx, offsets, true));
            out.push(b'\n');
            out.extend_from_slice(footer.as_bytes());
            out.push(b'\n');
        }
        out
    }

    #[test]
    fn tzif_lookup() {
        let data = tzif(b'2', &[-100, 1000, 5000], &[1, 0, 1], &[3600, 7200], "XXX-3");
        let z = Tzif::parse(&data).expect("valid TZif");
        assert_eq!(z.offset_at(-200), 3600); // type 0 before the first transition
        assert_eq!(z.offset_at(-100), 7200);
        assert_eq!(z.offset_at(999), 7200);
        assert_eq!(z.offset_at(1000), 3600);
        assert_eq!(z.offset_at(4999), 3600);
        assert_eq!(z.offset_at(5000), 3 * 3600); // the footer from the last transition on
                                                 // v1 only: the last type persists
        let v1 = tzif(0, &[-100, 1000, 5000], &[1, 0, 1], &[3600, 7200], "");
        let z = Tzif::parse(&v1).expect("valid v1 TZif");
        assert_eq!(z.offset_at(1 << 40), 7200);
        // no transitions + footer
        let utc = tzif(b'2', &[], &[], &[0], "UTC0");
        assert_eq!(Tzif::parse(&utc).expect("valid").offset_at(12345), 0);
    }

    #[test]
    fn tzif_rejects_garbage() {
        assert!(Tzif::parse(b"").is_none());
        assert!(Tzif::parse(b"TZif2").is_none());
        assert!(Tzif::parse(&[0u8; 200]).is_none());
        let mut data = tzif(b'2', &[1, 2], &[0, 5], &[0], "UTC0");
        assert!(Tzif::parse(&data).is_none(), "type index out of range");
        data = tzif(b'2', &[2, 1], &[0, 0], &[0], "UTC0");
        assert!(Tzif::parse(&data).is_none(), "descending transitions");
        data = tzif(b'2', &[1, 2], &[0, 0], &[0], "UTC0");
        data.truncate(data.len() - 20);
        assert!(Tzif::parse(&data).is_none(), "truncated");
    }

    #[test]
    fn resolution_order() {
        assert!(matches!(resolve(Some("GMT+5")), Zone::Fixed(18_000)));
        assert!(matches!(resolve(Some("Foo/Bar")), Zone::Fixed(0)));
        assert!(matches!(resolve(Some("../../etc/passwd")), Zone::Fixed(0)));
        assert!(matches!(resolve(Some("KST-9")), Zone::Posix(_)));
        assert!(matches!(resolve(Some("SystemV/EST5")), Zone::Fixed(-18_000)));
        assert!(matches!(resolve(Some("SystemV/HST10")), Zone::Fixed(-36_000)));
        assert!(matches!(resolve(Some(":SystemV/YST9YDT")), Zone::SystemV(-32_400)));
        assert_eq!(local_offset_minutes(Some("<+0330>-3:30"), 0), 210);
        assert_eq!(local_offset_minutes(Some("GMT+24"), 0), 0);
        assert_eq!(local_offset_minutes(Some("XXX+100"), 0), 0, "offsets of 24h or more are UTC");
    }
}
