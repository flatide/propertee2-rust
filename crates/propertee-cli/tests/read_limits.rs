//! Reads of sources of unknown size stop at Java's array limit (R-HOST-4): `/dev/zero` never
//! ends and reports size 0, so `READ_FILE`, `READ_JSON_FILE` and the script read itself must
//! fail with `Required array size too large` after about 2 GiB instead of reading until memory
//! runs out (the jar dies of `OutOfMemoryError` there). Each run is watched: it is killed, and
//! the test fails, once its resident memory passes [`RSS_LIMIT_MIB`] or it outlasts
//! [`TIME_LIMIT`]. The runs are sequential, so the test needs about 2 GiB of free memory at a
//! time. Skipped against the reference (`PROPERTEE2_CMD`), which crashes here. Smaller limits of
//! the same code (FIFOs, `READ_LINES`, HTTP bodies, the console and DAP readers) are unit tests.
#![cfg(unix)]

mod common;
use common::*;
use std::io::Read;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// Java's array limit is 2,147,483,639 bytes (2,048 MiB); a bounded read stays well below this.
const RSS_LIMIT_MIB: u64 = 3_584;
const TIME_LIMIT: Duration = Duration::from_secs(120);

/// The resident set of `pid` in MiB (`ps -o rss=` reports KiB); 0 once it is gone (or without a
/// usable `ps`, which leaves only the time limit).
fn rss_mib(pid: u32) -> u64 {
    let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &pid.to_string()]).output();
    out.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().ok()).unwrap_or(0) / 1024
}

/// Run `propertee2 <args>` in `dir` under the memory and time watchdog: (exit code, stdout,
/// stderr, peak RSS in MiB).
fn watched(dir: &TempDir, args: &[&str]) -> (i32, String, String, u64) {
    let mut child = command()
        .args(args)
        .current_dir(&dir.path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let drain = |mut r: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut s = String::new();
            let _ = r.read_to_string(&mut s);
            s
        })
    };
    let out = drain(Box::new(child.stdout.take().unwrap()));
    let err = drain(Box::new(child.stderr.take().unwrap()));
    let start = Instant::now();
    let mut peak = 0;
    let code = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status.code().unwrap_or(-1);
        }
        peak = peak.max(rss_mib(child.id()));
        if peak > RSS_LIMIT_MIB || start.elapsed() > TIME_LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            panic!("propertee2 {args:?} killed after {:?} at {peak} MiB: the read is not bounded", start.elapsed());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    (code, out.join().unwrap(), err.join().unwrap(), peak)
}

#[test]
fn endless_sources_stop_at_the_array_limit() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("read-limits");
    for builtin in ["READ_FILE", "READ_JSON_FILE"] {
        dir.write("zero.tee", format!("r = {builtin}(\"/dev/zero\")\nPRINT(r.ok)\nPRINT(r.value)\n"));
        let (code, out, err, peak) = watched(&dir, &["zero.tee"]);
        assert_eq!((code, out.as_str(), err.as_str()), (0, "false\nRequired array size too large\n", ""), "{builtin}");
        eprintln!("{builtin}(\"/dev/zero\"): peak RSS {peak} MiB");
    }
    let (code, out, err, peak) = watched(&dir, &["/dev/zero"]);
    assert_eq!((code, out.as_str(), err.as_str()), (1, "", "propertee2: cannot read /dev/zero: Required array size too large\n"));
    eprintln!("propertee2 /dev/zero: peak RSS {peak} MiB");
}
