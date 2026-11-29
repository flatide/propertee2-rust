//! Clocks (`coop::SystemClock`, `coop::VirtualClock`): monotonic/wall time and the local UTC
//! offset with JVM default-zone semantics (Java `LocalDate.now()`/`LocalTime.now()` — DATE/TIME).
//!
//! The expected offsets come from the reference JVM (OpenJDK 25: `ZoneId.systemDefault()` under
//! each `TZ` value) and, for zone names and POSIX strings, from `TZ=… date +%z`.

#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::{default_clock, Clock, SystemClock, VirtualClock};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn off(tz: &str, epoch_ms: i64) -> i32 {
    SystemClock::local_offset_minutes_with_tz(Some(tz), epoch_ms)
}

/// The epochs probed on the JVM (1970, 2023-11, 2024-07, 2025-03-09 before/after the US switch,
/// 2025-11-01, 2100, 1900).
const EPOCHS: [i64; 8] = [
    0,
    1_700_000_000_000,
    1_720_000_000_000,
    1_741_500_000_000,
    1_741_586_400_000,
    1_762_000_000_000,
    4_102_444_800_000,
    -2_208_988_800_000,
];

fn check_all(tz: &str, expected: [i32; 8]) {
    for (epoch, want) in EPOCHS.iter().zip(expected) {
        assert_eq!(off(tz, *epoch), want, "TZ={tz:?} at {epoch}");
    }
}

#[test]
fn jvm_reference_zone_names() {
    check_all("UTC", [0; 8]);
    check_all(":UTC", [0; 8]);
    check_all("Asia/Seoul", [540, 540, 540, 540, 540, 540, 540, 508]); // 1900: LMT +8:27:52
    check_all(":Asia/Seoul", [540, 540, 540, 540, 540, 540, 540, 508]);
    check_all("America/New_York", [-300, -300, -240, -300, -240, -240, -300, -300]);
    check_all("EST5EDT", [-300, -300, -240, -300, -240, -240, -300, -300]);
    check_all("PST8PDT", [-480, -480, -420, -480, -420, -420, -480, -480]);
    check_all("Europe/London", [60, 0, 60, 0, 0, 0, 0, 0]);
    check_all("Australia/Lord_Howe", [600, 660, 630, 660, 660, 660, 660, 600]);
    check_all("Pacific/Chatham", [765, 825, 765, 825, 825, 825, 825, 735]);
    check_all("America/Sao_Paulo", [-180, -180, -180, -180, -180, -180, -180, -186]);
    check_all("Asia/Kolkata", [330, 330, 330, 330, 330, 330, 330, 321]);
    check_all("Etc/GMT+5", [-300; 8]);
    check_all("GMT", [0; 8]);
    check_all("GMT0", [0; 8]);
    check_all("ROK", [540, 540, 540, 540, 540, 540, 540, 508]);
    check_all("Japan", [540; 8]);
}

#[test]
fn jvm_reference_custom_and_short_ids() {
    // Java custom ids: GMT+5 is UTC+5 for the JVM (libc would say UTC-5)
    check_all("GMT+5", [300; 8]);
    check_all("GMT-9", [-540; 8]);
    check_all("GMT+05:30", [330; 8]);
    check_all("GMT+0530", [330; 8]);
    check_all("GMT+530", [330; 8]);
    check_all("GMT+0", [0; 8]);
    check_all("GMT+24", [0; 8]); // rejected by Java, 24h via libc → GMT
    check_all("GMT+5:3", [-303; 8]); // not a custom id: POSIX via libc
                                     // JDK 25 custom ids with seconds and the forms it rejects (then POSIX via libc, else GMT)
    check_all("GMT+05:30:15", [330; 8]); // +5:30:15, nearest minute
    check_all("GMT+5:30", [330; 8]);
    check_all("GMT+1234", [754; 8]);
    check_all("GMT-0930", [-570; 8]);
    check_all("GMT+12345", [0; 8]);
    check_all("GMT+05:30:", [0; 8]);
    check_all("GMT+:30", [0; 8]);
    check_all("GMT+5:30:1", [-330; 8]);
    // the JDK's three-letter ids
    check_all("JST", [540; 8]);
    check_all("IST", [330, 330, 330, 330, 330, 330, 330, 321]);
    check_all("PST", [-480, -480, -420, -480, -420, -420, -480, -480]);
    check_all("EST", [-300, -300, -300, -300, -300, -300, -300, -320]); // America/Panama, LMT -5:19:36
    check_all("MST", [-420; 8]);
    check_all("HST", [-600, -600, -600, -600, -600, -600, -600, -630]);
}

/// The JDK's 13 `SystemV/*` ids, which no OS tz database has any more (OpenJDK 25:
/// `TimeZone.getTimeZone(id).toZoneId().getRules()`, the zone `LocalDate.now()` uses; these
/// offsets agreed with 8,051,466 JDK samples, every 3 h 7 min from 1890 to 2110 and every
/// transition ±1 s).
#[test]
fn jvm_reference_systemv_ids() {
    for (id, std) in [
        ("AST4", -240),
        ("CST6", -360),
        ("EST5", -300),
        ("HST10", -600),
        ("MST7", -420),
        ("PST8", -480),
        ("YST9", -540),
    ] {
        check_all(&format!("SystemV/{id}"), [std; 8]);
    }
    // the daylight ids follow the SystemV rule: 02:00 wall time on the last Sundays of April and
    // October (1974: January 6 to November 24; 1975: February 23 to October 26), from 1900 on.
    // The JDK's SystemV/EST5EDT transitions in UTC seconds, (start, end) of each year:
    const EST5EDT: [(i64, i64); 5] = [
        (-2_198_768_400, -2_183_047_200), // 1900-04-29, 1900-10-28
        (104_914_800, 120_636_000),       // 1973-04-29, 1973-10-28
        (126_687_600, 154_504_800),       // 1974-01-06, 1974-11-24
        (162_370_800, 183_535_200),       // 1975-02-23, 1975-10-26
        (1_777_186_800, 1_792_908_000),   // 2026-04-26, 2026-10-25
    ];
    for (id, std) in [
        ("AST4ADT", -240),
        ("CST6CDT", -360),
        ("EST5EDT", -300),
        ("MST7MDT", -420),
        ("PST8PDT", -480),
        ("YST9YDT", -540),
    ] {
        let tz = format!("SystemV/{id}");
        check_all(&tz, [std, std, std + 60, std, std, std, std, std]); // daylight time in 2024-07 only
        let shift = i64::from(-300 - std) * 60; // the same wall times: UTC moves with the standard offset
        for (start, end) in EST5EDT {
            let (start, end) = ((start + shift) * 1000, (end + shift) * 1000);
            assert_eq!(off(&tz, start - 1000), std, "{tz} before {start}");
            assert_eq!(off(&tz, start), std + 60, "{tz} at {start}");
            assert_eq!(off(&tz, end - 1000), std + 60, "{tz} before {end}");
            assert_eq!(off(&tz, end), std, "{tz} at {end}");
        }
        assert_eq!(off(&tz, -2_224_627_200_000), std, "{tz} on 1899-07-04: no transitions before 1900");
    }
    check_all(":SystemV/PST8", [-480; 8]);
    check_all("SystemV/EST", [0; 8]); // not an id: UTC (the jar too)
}

#[test]
fn jvm_reference_posix_strings_and_fallbacks() {
    check_all("KST-9", [540; 8]);
    check_all("JST-9", [540; 8]);
    check_all("UTC+9", [-540; 8]);
    check_all("UTC0", [0; 8]);
    check_all("UTC-0", [0; 8]);
    check_all("EST+5", [-300; 8]);
    check_all("<+0330>-3:30", [210; 8]);
    check_all("<-03>3", [-180; 8]);
    // unknown names and junk are UTC (the JVM falls back to GMT)
    check_all("Foo/Bar", [0; 8]);
    check_all("garbage", [0; 8]);
    check_all("Asia/Seoul ", [0; 8]);
    check_all(" Asia/Seoul", [0; 8]);
    check_all("../../../etc/passwd", [0; 8]);
    // an absolute zoneinfo path (the JVM asks libc, which reads the file)
    assert_eq!(off("/usr/share/zoneinfo/Asia/Seoul", 1_720_000_000_000), 540);
    assert_eq!(off(":/usr/share/zoneinfo/Asia/Seoul", 1_720_000_000_000), 540);
    // posix/ prefix: stripped by the JVM on Linux only
    #[cfg(target_os = "linux")]
    assert_eq!(off("posix/Asia/Seoul", 1_720_000_000_000), 540);
    #[cfg(target_os = "macos")]
    assert_eq!(off("posix/Asia/Seoul", 1_720_000_000_000), 0);
}

/// Values the JVM does not know as ids go to libc (OpenJDK 25 probes): tzcode accepts a seconds
/// field of 60 in an offset (glibc clamps it to 59 — the same minute), and libc follows `..`
/// in a relative zone name as it follows an absolute path.
#[test]
fn jvm_reference_libc_fallback_edge_cases() {
    check_all("GMT+05:00:60", [-301; 8]); // not a Java custom id (seconds > 59): POSIX, UTC-5:01
    check_all("ABC-9:00:60", [541; 8]);
    check_all("ABC-9:00:61", [0; 8]);
    check_all("ABC-9:60", [0; 8]);
    for epoch in &EPOCHS[..7] {
        assert_eq!(off("Asia/../Asia/Seoul", *epoch), 540, "at {epoch}");
        assert_eq!(off("./Asia/Seoul", *epoch), 540, "at {epoch}");
        assert_eq!(off("Asia//Seoul", *epoch), 540, "at {epoch}");
    }
    check_all("Asia/Seoul/", [0; 8]);
    check_all("::Asia/Seoul", [0; 8]);
    check_all(":", [0; 8]);
}

/// POSIX rule strings: the JVM fixes the offset libc reports at startup; the rule is evaluated
/// per instant here, so "now" agrees and other instants follow the rule (as libc does).
#[test]
fn posix_rules_follow_the_rule_per_instant() {
    let july = 1_720_000_000_000;
    let november = 1_700_000_000_000;
    assert_eq!(off("EST5EDT,M3.2.0,M11.1.0", july), -240);
    assert_eq!(off("EST5EDT,M3.2.0,M11.1.0", november), -300);
    assert_eq!(off("CET-1CEST,M3.5.0,M10.5.0/3", july), 120);
    assert_eq!(off("CET-1CEST,M3.5.0,M10.5.0/3", november), 60);
    assert_eq!(off("XYZ3XYZT", july), -120); // no rule: the US default
    assert_eq!(off("XYZ3XYZT", november), -180);
    assert_eq!(off("<+1030>-10:30<+11>-11,M10.1.0,M4.1.0", july), 630);
    assert_eq!(off("<+1030>-10:30<+11>-11,M10.1.0,M4.1.0", november), 660);
}

#[test]
fn unset_and_empty_tz_are_the_platform_zone() {
    let now = SystemClock.wall_ms();
    let unset = SystemClock::local_offset_minutes_with_tz(None, now);
    assert_eq!(SystemClock::local_offset_minutes_with_tz(Some(""), now), unset, "the JVM treats TZ='' like unset");
    // /etc/localtime as libc sees it
    if let Some(expected) = date_offset(None, now / 1000) {
        assert_eq!(unset, expected);
    }
}

/// `date +%z` (optionally under `TZ=<tz>`, `None` = TZ unset) at `secs`, in minutes.
fn date_offset(tz: Option<&str>, secs: i64) -> Option<i32> {
    let run = |args: &[String]| -> Option<String> {
        let mut cmd = Command::new("date");
        cmd.args(args);
        match tz {
            Some(tz) => cmd.env("TZ", tz),
            None => cmd.env_remove("TZ"),
        };
        let out = cmd.output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let text = run(&["-r".to_string(), secs.to_string(), "+%z".to_string()])
        .or_else(|| run(&["-d".to_string(), format!("@{secs}"), "+%z".to_string()]))?;
    let (sign, digits) = match text.as_bytes().first()? {
        b'+' => (1, &text[1..]),
        b'-' => (-1, &text[1..]),
        _ => return None,
    };
    if digits.len() != 4 {
        return None;
    }
    let h: i32 = digits[..2].parse().ok()?;
    let m: i32 = digits[2..].parse().ok()?;
    Some(sign * (h * 60 + m))
}

/// The process's own TZ through the `Clock` trait agrees with `date +%z`.
#[test]
fn system_clock_offset_agrees_with_date_command() {
    let clock = SystemClock;
    let now_ms = clock.wall_ms();
    let tz = std::env::var("TZ").ok();
    // the JVM-only spellings (custom/short ids, empty TZ) legitimately differ from libc
    let comparable = match tz.as_deref() {
        None => true,
        Some(v) => !v.is_empty() && !v.trim_start_matches(':').starts_with("GMT") && v.len() != 3,
    };
    if comparable {
        if let Some(expected) = date_offset(tz.as_deref(), now_ms / 1000) {
            assert_eq!(clock.local_offset_minutes(now_ms), expected);
        }
    }
}

/// Zone names and POSIX strings agree with libc's `date` at many instants (DST edges included).
#[test]
fn zone_names_and_posix_rules_agree_with_date_command() {
    let zones = [
        "UTC",
        "Asia/Seoul",
        "America/New_York",
        "Europe/London",
        "Australia/Lord_Howe",
        "Pacific/Chatham",
        "America/Santiago",
        "KST-9",
        "EST5EDT,M3.2.0,M11.1.0",
        "CET-1CEST,M3.5.0,M10.5.0/3",
        "<+1030>-10:30<+11>-11,M10.1.0,M4.1.0",
    ];
    // around the 2025 US/EU switches, the 2038 boundary of 32-bit data, and far beyond. (No
    // historical instants: macOS `strftime %z` prints the zone's current standard offset for
    // isdst=0 periods with another offset, e.g. London's 1970 "British Standard Time" — zdump
    // and the JVM say +01:00, as does `jvm_reference_zone_names`.)
    let secs = [
        1_741_499_999,
        1_741_500_000,
        1_741_503_599,
        1_741_503_600,
        1_743_296_399,
        1_743_296_400,
        1_761_973_200,
        1_762_063_200,
        2_147_483_647,
        2_147_483_648,
        4_102_444_800,
        7_258_118_400,
    ];
    let mut compared = 0;
    for tz in zones {
        for &s in &secs {
            let Some(expected) = date_offset(Some(tz), s) else { continue };
            assert_eq!(off(tz, s * 1000), expected, "TZ={tz:?} at {s}s");
            compared += 1;
        }
    }
    if Command::new("date").output().is_ok() {
        assert!(compared > 0, "date(1) is present but nothing was compared");
    }
}

#[test]
fn system_clock_monotonic_and_wall() {
    let clock = SystemClock;
    let a = clock.monotonic_ns();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let b = clock.monotonic_ns();
    assert!(b >= a + 4_000_000, "monotonic time advances ({a} -> {b})");
    let wall = clock.wall_ms();
    let sys = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    assert!((wall - sys).abs() < 1000, "wall_ms is epoch milliseconds ({wall} vs {sys})");
    assert!(!clock.advance_idle(u64::MAX), "a real clock never jumps");
    // the default clock is the real one natively
    let d = default_clock();
    let x = d.monotonic_ns();
    std::thread::sleep(std::time::Duration::from_millis(2));
    assert!(d.monotonic_ns() > x);
}

#[test]
fn virtual_clock_stands_still_and_jumps() {
    let clock = VirtualClock::new(1_760_000_000_000, 540);
    assert_eq!(clock.monotonic_ns(), 0);
    assert_eq!(clock.wall_ms(), 1_760_000_000_000);
    std::thread::sleep(std::time::Duration::from_millis(3));
    assert_eq!(clock.monotonic_ns(), 0, "virtual time does not follow the wall clock");
    assert!(clock.advance_idle(2_500_000_000));
    assert_eq!(clock.monotonic_ns(), 2_500_000_000);
    assert_eq!(clock.wall_ms(), 1_760_000_002_500);
    assert!(clock.advance_idle(1_000), "an earlier deadline never moves time back");
    assert_eq!(clock.monotonic_ns(), 2_500_000_000);
    assert_eq!(clock.local_offset_minutes(0), 540);
    assert_eq!(clock.local_offset_minutes(i64::MIN), 540);
}

/// Any epoch is safe (no arithmetic overflow) for tables, footer rules and POSIX rules.
#[test]
fn extreme_epochs_do_not_overflow() {
    for tz in [
        "America/New_York",
        "Asia/Seoul",
        "EST5EDT,M3.2.0,M11.1.0",
        "<+1030>-10:30<+11>-11,M10.1.0,M4.1.0",
        "SystemV/YST9YDT",
        "UTC",
        "GMT+5",
        "KST-9",
    ] {
        for epoch in [i64::MIN, i64::MIN / 2, -1, 0, 1, i64::MAX / 2, i64::MAX] {
            let m = off(tz, epoch);
            assert!(m.abs() < 24 * 60, "TZ={tz:?} at {epoch}: {m}");
        }
    }
    let _ = SystemClock.local_offset_minutes(i64::MIN);
    let _ = SystemClock.local_offset_minutes(i64::MAX);
}
