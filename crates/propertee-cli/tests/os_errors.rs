//! OS error texts as the command prints them: Java's `UnixException` messages (`<path>:
//! <strerror>`, and ELOOP adds ` or unable to access attributes of symbolic link`), and the file
//! built-ins' `<strerror>: <path>` (Java `host/FileErrors`, spec v0.27.0: the reason, then the
//! path). The texts are the same on macOS and on glibc Linux, and a musl build prints glibc's, so
//! these hold for every Unix build and for the reference (`PROPERTEE2_CMD`).
#![cfg(unix)]

mod common;
use common::*;

/// A name longer than any file system allows for one path component (ENAMETOOLONG).
fn long_name() -> String {
    "n".repeat(300)
}

/// `--module-root` naming a symlink loop or a too-long name: `toRealPath` fails, and the message
/// carries the absolute path and the error text.
#[test]
fn module_root_errors() {
    let dir = TempDir::new("os-errors-root");
    std::os::unix::fs::symlink("loop", dir.path.join("loop")).unwrap();
    dir.write("s.tee", "PRINT(1)\n");
    let args = |root: &str| vec!["--module-root".to_string(), root.to_string(), "s.tee".to_string()];
    let r = run(&dir.path, &args("loop"), b"");
    assert_eq!(
        (r.code, r.stdout.as_str(), dir.mask(&r.stderr).as_str()),
        (
            1,
            "",
            "propertee2: Cannot open module root 'loop': {DIR}/loop: Too many levels of symbolic links or unable to access attributes of symbolic link\n"
        )
    );
    let n = long_name();
    let r = run(&dir.path, &args(&n), b"");
    let want = format!("propertee2: Cannot open module root '{n}': {{DIR}}/{n}: File name too long\n");
    assert_eq!((r.code, r.stdout.as_str(), dir.mask(&r.stderr)), (1, "", want));
}

/// The file builtins' error Results for the same two errors: the reason, then the path.
#[test]
fn file_builtin_errors() {
    let dir = TempDir::new("os-errors-files");
    std::os::unix::fs::symlink("loop", dir.path.join("loop")).unwrap();
    let n = long_name();
    let script = format!(
        "PRINT(READ_FILE(\"loop\").value)\nPRINT(LIST_DIR(\"loop\").value)\nPRINT(WRITE_FILE(\"loop\", \"x\").value)\nPRINT(READ_FILE(\"{n}\").value)\n"
    );
    dir.write("e.tee", script);
    let r = run(&dir.path, &["e.tee".to_string()], b"");
    let eloop = "Too many levels of symbolic links or unable to access attributes of symbolic link: loop";
    let want = format!("{eloop}\n{eloop}\n{eloop}\nFile name too long: {n}\n");
    assert_eq!((r.code, r.stdout, r.stderr), (0, want, String::new()));
}
