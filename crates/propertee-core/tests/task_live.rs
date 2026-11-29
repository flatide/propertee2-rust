//! `SimpleTaskRunner::with_live` (Java 0.48.0 `new SimpleTaskRunner(OutputStream live)`): a
//! task's output is also written to a stream while the task runs — Java `ShellTest`'s six cases,
//! plus the stream-level details: whole lines, pieces of a long line, the last line's break, both
//! streams of a command that does not merge them, and a stream that fails.
#![cfg(not(target_arch = "wasm32"))]
#![cfg(unix)]
#![cfg(feature = "shell")]

use propertee_core::task::{SimpleTaskRunner, TaskRequest, TaskRunner};
use propertee_core::value::Obj;
use propertee_core::Engine;
use std::collections::HashMap;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A `ByteArrayOutputStream` shared with the runner.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }

    fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A path that does not exist yet: a command waits for it (Java `gate()`).
fn gate(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("pt-shell-gate-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

fn wait_for(gate: &std::path::Path) -> String {
    format!("while [ ! -e '{}' ]; do sleep 0.05; done", gate.display())
}

fn await_until(reached: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !reached() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn merged(command: &str) -> TaskRequest {
    TaskRequest { command: command.to_string(), merge_error_to_stdout: true, ..TaskRequest::default() }
}

fn run(runner: SimpleTaskRunner, script: &str) -> String {
    let runner = Arc::new(runner);
    let mut engine = Engine::new();
    engine.set_task_runner(runner.clone());
    let out = engine.run(script, &Obj::new()).expect("the script runs");
    runner.shutdown();
    out
}

/// Java `liveOutputArrivesWhileTheCommandRuns`.
#[test]
fn live_output_arrives_while_the_command_runs() {
    let live = Captured::default();
    let runner = SimpleTaskRunner::with_live(live.clone());
    let gate = gate("arrives");
    let task = runner.execute(merged(&format!("echo first; {}; echo second", wait_for(&gate)))).unwrap();
    await_until(|| live.len() > 0);
    assert_eq!(live.text(), "first\n");
    assert!(runner.get_task(&task.task_id).unwrap().unwrap().alive, "the command has not ended yet");

    std::fs::write(&gate, "").unwrap();
    runner.wait_for_completion(&task.task_id, 0).unwrap();
    assert_eq!(live.text(), "first\nsecond\n");
    assert_eq!(runner.get_stdout(&task.task_id).unwrap(), "first\nsecond\n", "and it is captured as before");
    runner.shutdown();
    let _ = std::fs::remove_file(&gate);
}

/// Java `liveOutputLeavesTheShellResultAsItWas`.
#[test]
fn live_output_leaves_the_shell_result_as_it_was() {
    let script = concat!(
        "r = SHELL(\"echo out; echo err 1>&2; printf 'no line break'\")\n",
        "PRINT(r.ok)\n",
        "PRINT(r.value)\n",
        "f = SHELL(\"echo before; exit 3\")\n",
        "PRINT(f.ok)\n",
        "PRINT(f.value)\n",
    );
    let expected = "true\nout\nerr\nno line break\nfalse\nbefore\n";
    let live = Captured::default();
    assert_eq!(run(SimpleTaskRunner::new(), script), expected);
    assert_eq!(run(SimpleTaskRunner::with_live(live.clone()), script), expected);
    // stderr is shown with stdout, and a last line without a line break gets one
    assert_eq!(live.text(), "out\nerr\nno line break\nbefore\n");
}

/// Java `liveOutputOfCommandsRunningTogetherStaysInWholeLines`: each line is written in two parts,
/// so the parts of different commands reach the runner mixed.
#[test]
fn live_output_of_commands_running_together_stays_in_whole_lines() {
    let live = Captured::default();
    run(
        SimpleTaskRunner::with_live(live.clone()),
        concat!(
            "function job(name) do\n",
            "    return SHELL(\"i=1; while [ $i -le 200 ]; do printf '%s-%s-' \" + name + \" $i; printf 'end\\\\n'; i=$((i+1)); done\")\n",
            "end\n",
            "multi result do\n",
            "    thread a: job(\"a\")\n",
            "    thread b: job(\"b\")\n",
            "    thread c: job(\"c\")\n",
            "end\n",
        ),
    );
    let text = live.text();
    let lines: Vec<&str> = text.split_terminator('\n').collect();
    assert_eq!(lines.len(), 600, "{text}");
    let mut next: HashMap<&str, u32> = HashMap::from([("a", 1), ("b", 1), ("c", 1)]);
    for line in lines {
        let parts: Vec<&str> = line.split('-').collect();
        assert_eq!(parts.len(), 3, "{line}");
        assert_eq!(parts[2], "end", "{line}");
        let n = next.get_mut(parts[0]).unwrap_or_else(|| panic!("{line}"));
        assert_eq!(parts[1].parse::<u32>().unwrap(), *n, "each command's lines in its order: {line}");
        *n += 1;
    }
}

/// Java `aLongLineIsShownInPieces`.
#[test]
fn a_long_line_is_shown_in_pieces() {
    let live = Captured::default();
    let runner = SimpleTaskRunner::with_live(live.clone());
    let gate = gate("pieces");
    let task = runner
        .execute(merged(&format!("head -c 100000 /dev/zero | tr '\\0' x; {}; echo; echo next", wait_for(&gate))))
        .unwrap();
    await_until(|| live.len() >= 64 * 1024);
    assert!(live.len() >= 64 * 1024, "the line does not wait for its end: {}", live.len());
    assert!(runner.get_task(&task.task_id).unwrap().unwrap().alive);

    std::fs::write(&gate, "").unwrap();
    runner.wait_for_completion(&task.task_id, 0).unwrap();
    assert_eq!(live.text(), format!("{}\nnext\n", "x".repeat(100_000)));
    runner.shutdown();
    let _ = std::fs::remove_file(&gate);
}

/// Java `aLastLineThatWentOutInPiecesStillGetsItsLineBreak`: 64 KiB without a line break — all of
/// it has gone out as a piece when the output ends.
#[test]
fn a_last_line_that_went_out_in_pieces_still_gets_its_line_break() {
    let live = Captured::default();
    let out = run(
        SimpleTaskRunner::with_live(live.clone()),
        "r = SHELL(\"head -c 65536 /dev/zero | tr '\\\\0' x\")\nPRINT(LEN(r.value))\n",
    );
    assert_eq!(out, "65536\n");
    assert_eq!(live.text(), format!("{}\n", "x".repeat(65536)));
}

/// A stream whose every write fails, counting them.
struct Closed(Arc<AtomicUsize>);

impl Write for Closed {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"))
    }
}

/// Java `aStreamThatCannotBeWrittenToDoesNotLoseTheOutput`.
#[test]
fn a_stream_that_cannot_be_written_to_does_not_lose_the_output() {
    let writes = Arc::new(AtomicUsize::new(0));
    let out = run(
        SimpleTaskRunner::with_live(Closed(writes.clone())),
        "r = SHELL(\"echo one; sleep 0.3; echo two; sleep 0.3; echo three\")\nPRINT(r.ok)\nPRINT(r.value)\n",
    );
    assert_eq!(out, "true\none\ntwo\nthree\n");
    assert_eq!(writes.load(Ordering::SeqCst), 1, "the command's output is not passed on after the failure");
}

/// A command whose streams are not merged has both shown, each in whole lines; a command that
/// prints nothing shows nothing (not even a line break); bytes that are not UTF-8 go out as they
/// are.
#[test]
fn both_streams_and_silent_commands() {
    let live = Captured::default();
    let runner = SimpleTaskRunner::with_live(live.clone());
    let separate = TaskRequest { command: "echo out; echo err 1>&2; printf 'tail'".to_string(), ..TaskRequest::default() };
    let task = runner.execute(separate).unwrap();
    runner.wait_for_completion(&task.task_id, 0).unwrap();
    let mut lines: Vec<String> = live.text().lines().map(str::to_string).collect();
    lines.sort();
    assert_eq!(lines, vec!["err", "out", "tail"]);
    assert!(live.text().ends_with('\n'));
    assert_eq!(runner.get_stdout(&task.task_id).unwrap(), "out\ntail");
    assert_eq!(runner.get_stderr(&task.task_id).unwrap(), "err\n");

    let before = live.len();
    let quiet = runner.execute(merged("true")).unwrap();
    runner.wait_for_completion(&quiet.task_id, 0).unwrap();
    assert_eq!(live.len(), before, "nothing for a command that prints nothing");

    let raw = runner.execute(merged("printf '\\377\\376a\\n'")).unwrap();
    runner.wait_for_completion(&raw.task_id, 0).unwrap();
    assert_eq!(&live.0.lock().unwrap()[before..], b"\xff\xfea\n", "the command's bytes, as they are");
    runner.shutdown();
}

/// Pieces of a long line and the lines after it: a 70,000-byte line, a short one, then a last
/// line of exactly 65,536 bytes — every byte once, in order, each line ending in one line break.
#[test]
fn pieces_then_lines_keep_every_byte_in_order() {
    let live = Captured::default();
    let out = run(
        SimpleTaskRunner::with_live(live.clone()),
        "r = SHELL(\"head -c 70000 /dev/zero | tr '\\\\0' a; echo; echo short; head -c 65536 /dev/zero | tr '\\\\0' b\")\nPRINT(LEN(r.value))\n",
    );
    assert_eq!(out, "135543\n");
    assert_eq!(live.text(), format!("{}\nshort\n{}\n", "a".repeat(70_000), "b".repeat(65_536)));
}
