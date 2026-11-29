//! The open-file limit a script runs under. Like the JVM (HotSpot `-XX:+MaxFDLimit`), the command
//! raises the soft `RLIMIT_NOFILE` at startup: SHELL children see the raised limit, and many
//! concurrent SHELLs do not run out of descriptors under a low soft limit (macOS launchd's
//! default is 256). The rule is the JVM's, so these tests hold for the reference too
//! (`PROPERTEE2_CMD`).
#![cfg(unix)]

mod common;
use common::*;
use std::io::Read;
use std::process::{Command, Stdio};

/// The soft limit the command is started with.
const LOW: u64 = 256;

/// The concurrent-SHELL repro: 150 workers each blocked in a one-second SHELL (two pipes each
/// while it runs), then the number of failed SHELL Results and the first failure's text.
const MANY_SHELLS: &str = concat!(
    "function w(i) do\n",
    "    r = SHELL(\"sleep 1; echo \" + TO_STRING(i))\n",
    "    return r\n",
    "end\n",
    "multi res do\n",
    "    loop i in [1..150] do\n",
    "        thread : w(i)\n",
    "    end\n",
    "end\n",
    "first = \"\"\n",
    "bad = 0\n",
    "loop k, v in res do\n",
    "    if v.value.ok != true then\n",
    "        bad = bad + 1\n",
    "        if first == \"\" then\n",
    "            first = TO_STRING(v.value.value)\n",
    "        end\n",
    "    end\n",
    "end\n",
    "PRINT(\"bad\", bad, \"first:\", first)\n",
);

/// Run `/bin/sh -c 'ulimit -Sn <LOW>; exec <argv>'` in `cwd`: exit code, stdout and stderr, or
/// `None` when the shell cannot lower the soft limit.
fn run_with_low_soft_limit(cwd: &std::path::Path, argv: &[&std::ffi::OsStr]) -> Option<(i32, String, String)> {
    let mut child = Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("ulimit -Sn {LOW} || exit 97; exec \"$@\""))
        .arg("sh")
        .args(argv)
        .current_dir(cwd)
        .env_remove("PROPERTEE_STACK_MB")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn /bin/sh");
    let code = wait(&mut child, RUN_TIMEOUT);
    let mut stdout = String::new();
    let mut stderr = String::new();
    child.stdout.take().unwrap().read_to_string(&mut stdout).unwrap();
    child.stderr.take().unwrap().read_to_string(&mut stderr).unwrap();
    (code != 97).then_some((code, stdout, stderr))
}

/// [`run_with_low_soft_limit`] for the command under test running `script` (written to `dir`).
fn run_script(dir: &TempDir, name: &str, script: &str) -> Option<(i32, String, String)> {
    dir.write(name, script);
    let cmd = command();
    let mut argv: Vec<&std::ffi::OsStr> = vec![cmd.get_program()];
    argv.extend(cmd.get_args());
    let path = dir.path.join(name);
    argv.push(path.as_os_str());
    run_with_low_soft_limit(&dir.path, &argv)
}

/// The hard limit the command inherits (`ulimit -Hn`): `None` when unlimited.
fn hard_limit() -> Option<u64> {
    let out = Command::new("/bin/sh").args(["-c", "ulimit -Hn"]).output().expect("run /bin/sh");
    let text = String::from_utf8_lossy(&out.stdout);
    match text.trim() {
        "unlimited" => None,
        n => Some(n.parse().unwrap_or_else(|_| panic!("ulimit -Hn printed {text:?}"))),
    }
}

/// The soft limit HotSpot sets from the hard limit `hard` (`None` = unlimited): on macOS the
/// hard limit up to 0x100000, on Linux the hard limit itself (an unlimited one is refused, so
/// the limit stays); elsewhere it is left alone.
fn raised(hard: Option<u64>) -> u64 {
    if cfg!(target_os = "macos") {
        hard.map_or(0x100000, |h| h.min(0x100000))
    } else if cfg!(target_os = "linux") {
        hard.unwrap_or(LOW)
    } else {
        LOW
    }
}

/// Started with a soft limit of 256, a script's SHELL children see HotSpot's raised soft limit
/// (macOS with an unlimited hard limit: 1048576) and the unchanged hard limit.
#[test]
fn shell_children_see_the_raised_soft_limit() {
    let hard = hard_limit();
    if hard.is_some_and(|h| h < LOW) {
        eprintln!("skipped: the hard open-file limit is below {LOW}");
        return;
    }
    let dir = TempDir::new("fd-limit");
    let script = "PRINT(SHELL(\"ulimit -n\").value)\nPRINT(SHELL(\"ulimit -Hn\").value)\n";
    let Some((code, stdout, stderr)) = run_script(&dir, "limits.tee", script) else {
        eprintln!("skipped: the shell could not lower the soft limit");
        return;
    };
    let hard_text = hard.map_or("unlimited".to_string(), |h| h.to_string());
    assert_eq!((code, stdout, stderr), (0, format!("{}\n{hard_text}\n", raised(hard)), String::new()));
}

/// The concurrent-SHELL repro (W4a CONC-4): under a soft limit of 256 about 25 of the 150 SHELLs
/// used to fail with `error: 24 (Too many open files)`; with the limit raised none does.
#[test]
fn many_concurrent_shells_under_a_low_soft_limit() {
    let hard = hard_limit();
    if hard.is_some_and(|h| h < LOW) || raised(hard) < 1024 {
        eprintln!("skipped: the raised soft limit ({}) cannot hold 150 SHELLs", raised(hard));
        return;
    }
    let dir = TempDir::new("fd-limit-many");
    let Some((code, stdout, stderr)) = run_script(&dir, "many.tee", MANY_SHELLS) else {
        eprintln!("skipped: the shell could not lower the soft limit");
        return;
    };
    assert_eq!((code, stdout.as_str(), stderr.as_str()), (0, "bad 0 first: \n", ""));
}
