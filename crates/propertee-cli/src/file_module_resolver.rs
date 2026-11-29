//! Filesystem module lookup for the CLI, rooted at one explicitly contained directory (Java
//! `cli/FileModuleResolver`).
//!
//! `import util.file` looks in `<root>/util/`: the highest `file.<N>.tee` (N = 1, 2, …; numeric,
//! so 10 beats 2), else `file.tee`; `import util.file.2` only `file.2.tee`. Every candidate is
//! resolved to its real path and must stay inside the (real) root — a symlink cannot escape it —
//! and be a regular file. Failures are Java's `ModuleResolutionException` messages, surfaced
//! verbatim ([`ResolveError::Resolution`]).

use propertee_core::host::{DefaultPlatform, PlatformProvider};
use propertee_core::module::{ModuleRequest, ModuleResolver, ModuleSource, ResolveError};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Java `cli/FileModuleResolver`.
#[derive(Clone, Debug)]
pub struct FileModuleResolver {
    /// The real (canonical) root directory.
    root: PathBuf,
}

/// `Path.toString()` of `Path.of(s)`: repeated slashes collapsed, a trailing slash dropped.
fn java_path_string(path: &Path) -> String {
    let s = crate::java::os_path_string(path);
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c == '/' && out.ends_with('/') {
            continue;
        }
        out.push(c);
    }
    if out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    out
}

/// `toAbsolutePath().normalize()`: lexical `.`/`..` folding of an absolute path.
fn absolute_normalized(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map(|d| d.join(path)).unwrap_or_else(|_| path.to_path_buf())
    };
    let mut names: Vec<String> = Vec::new();
    for part in java_path_string(&abs).split('/') {
        match part {
            "" | "." => {}
            ".." => {
                names.pop();
            }
            name => names.push(name.to_string()),
        }
    }
    PathBuf::from(format!("/{}", names.join("/")))
}

/// The `IOException` message `toRealPath`/`Files.list` raise for `path` (Java
/// `UnixException.translateToIOException`: ENOENT/EACCES/EEXIST print the path alone, ELOOP
/// adds ` or unable to access attributes of symbolic link`).
fn nio_message(err: &io::Error, path: &Path) -> String {
    propertee_core::host::default::path_error(err, &java_path_string(path)).to_string()
}

/// Java `String.split("\\.")`: trailing empty strings removed.
fn split_module_id(id: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = id.split('.').collect();
    if parts.len() > 1 {
        while parts.last() == Some(&"") {
            parts.pop();
        }
    }
    parts
}

/// The version of a `<base>.<N>.tee` file name (`Pattern.quote(base) + "\\.([1-9][0-9]*)\\.tee"`,
/// full match; a version beyond `int` is skipped like Java's `NumberFormatException`).
fn version_of(file_name: &str, base: &str) -> Option<i32> {
    let digits = file_name.strip_prefix(base)?.strip_prefix('.')?.strip_suffix(".tee")?;
    let mut chars = digits.chars();
    match chars.next() {
        Some('1'..='9') => {}
        _ => return None,
    }
    if !chars.all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse::<i32>().ok()
}

impl FileModuleResolver {
    /// Java `FileModuleResolver(Path root)`: `Err` is the `ModuleResolutionException` message
    /// (the CLI prints `propertee2: <message>`).
    pub fn new(root: impl AsRef<Path>) -> Result<FileModuleResolver, String> {
        let given = root.as_ref();
        let normalized = absolute_normalized(given);
        let real = fs::canonicalize(&normalized).map_err(|e| {
            format!("Cannot open module root '{}': {}", java_path_string(given), nio_message(&e, &normalized))
        })?;
        if !real.is_dir() {
            return Err(format!("Module root is not a directory: {}", java_path_string(&real)));
        }
        Ok(FileModuleResolver { root: real })
    }

    /// The real root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Java `newestVersion`: the highest `<base>.<N>.tee` in `directory`, if any.
    fn newest_version(&self, directory: &Path, base: &str) -> Result<Option<(i32, PathBuf)>, ResolveError> {
        if !directory.is_dir() {
            return Ok(None);
        }
        let entries = fs::read_dir(directory).map_err(|e| {
            ResolveError::Resolution(format!(
                "Cannot scan module directory '{}': {}",
                java_path_string(directory),
                nio_message(&e, directory)
            ))
        })?;
        let mut newest: Option<(i32, PathBuf)> = None;
        for entry in entries {
            // Java: a failure while iterating is an unchecked exception, not a resolution error.
            let entry = entry.map_err(|e| ResolveError::Other(nio_message(&e, directory)))?;
            let name = entry.file_name();
            let Some(version) = version_of(&name.to_string_lossy(), base) else { continue };
            if newest.as_ref().is_none_or(|(best, _)| version > *best) {
                newest = Some((version, entry.path()));
            }
        }
        Ok(newest)
    }

    /// Java `read`: real path inside the root, a regular file, read as UTF-8.
    fn read(&self, module_id: &str, version: Option<i32>, candidate: &Path, requested: &str) -> Result<ModuleSource, ResolveError> {
        let real = fs::canonicalize(candidate).map_err(|_| ResolveError::Resolution(format!("Module '{requested}' was not found")))?;
        if !real.starts_with(&self.root) {
            return Err(ResolveError::Resolution(format!("Module '{requested}' escapes module root")));
        }
        if !real.is_file() {
            return Err(ResolveError::Resolution(format!("Module '{requested}' is not a regular file")));
        }
        let source_id = crate::java::os_path_string(&real);
        let cannot_read = |detail: String| ResolveError::Resolution(format!("Cannot read module '{requested}': {detail}"));
        // Files.readString: strict UTF-8 with Java's messages (the platform reproduces them).
        let source = match real.to_str() {
            Some(path) => DefaultPlatform::new().read_file(path).map_err(|e| cannot_read(e.to_string()))?,
            None => {
                // A non-UTF-8 path cannot go through the string-based platform API; the read
                // stops at Java's array limit as the platform's does.
                let read = fs::File::open(&real).and_then(|f| {
                    let size = f.metadata()?.len();
                    propertee_core::host::default::read_all_bytes(f, size)
                });
                let bytes = read.map_err(|e| {
                    cannot_read(if e.raw_os_error().is_some() { nio_message(&e, &real) } else { e.to_string() })
                })?;
                crate::java::decode_utf8_strict(&bytes).map_err(|n| cannot_read(format!("Input length = {n}")))?
            }
        };
        Ok(ModuleSource { module_id: module_id.to_string(), version, source_id, source })
    }
}

impl ModuleResolver for FileModuleResolver {
    fn resolve(&self, request: &ModuleRequest) -> Result<Option<ModuleSource>, ResolveError> {
        let segments = split_module_id(&request.module_id);
        let Some((base, parents)) = segments.split_last() else {
            // Java: ArrayIndexOutOfBoundsException (e.g. a module id of only dots).
            return Err(ResolveError::Other("Index -1 out of bounds for length 0".to_string()));
        };
        let mut directory = self.root.clone();
        for segment in parents {
            if !segment.is_empty() {
                directory.push(segment); // Path.resolve("") is the path itself
            }
        }
        let requested = request.display_name();
        if let Some(version) = request.version {
            let selected = directory.join(format!("{base}.{version}.tee"));
            return self.read(&request.module_id, Some(version), &selected, &requested).map(Some);
        }
        match self.newest_version(&directory, base)? {
            Some((version, path)) => self.read(&request.module_id, Some(version), &path, &requested).map(Some),
            None => self.read(&request.module_id, None, &directory.join(format!("{base}.tee")), &requested).map(Some),
        }
    }
}

#[cfg(test)]
mod tests {
    //! Java `FileModuleResolverTest` plus the resolver's error texts.
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Temp(PathBuf);

    impl Temp {
        fn new(tag: &str) -> Temp {
            static SEQ: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "propertee-modres-{tag}-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn req(id: &str, version: Option<i32>) -> ModuleRequest {
        ModuleRequest { module_id: id.to_string(), version }
    }

    #[test]
    fn unversioned_chooses_highest_numeric_version() {
        let temp = Temp::new("highest");
        let util = temp.0.join("util");
        fs::create_dir_all(&util).unwrap();
        fs::write(util.join("file.2.tee"), "two").unwrap();
        fs::write(util.join("file.10.tee"), "ten").unwrap();
        fs::write(util.join("file.v99.tee"), "ignored").unwrap();
        fs::write(util.join("file.tee"), "fallback").unwrap();

        let source = FileModuleResolver::new(&temp.0).unwrap().resolve(&req("util.file", None)).unwrap().unwrap();
        assert_eq!(source.version, Some(10));
        assert_eq!(source.source, "ten");
        assert_eq!(source.module_id, "util.file");
        assert!(source.source_id.ends_with("/util/file.10.tee"));
        assert_eq!(source.identity(), "util.file.10");
    }

    #[test]
    fn unversioned_falls_back_only_when_no_version_exists() {
        let temp = Temp::new("fallback");
        let util = temp.0.join("util");
        fs::create_dir_all(&util).unwrap();
        fs::write(util.join("file.tee"), "fallback").unwrap();

        let source = FileModuleResolver::new(&temp.0).unwrap().resolve(&req("util.file", None)).unwrap().unwrap();
        assert_eq!(source.version, None);
        assert_eq!(source.source, "fallback");
    }

    #[test]
    fn exact_version_does_not_fall_back() {
        let temp = Temp::new("exact");
        let util = temp.0.join("util");
        fs::create_dir_all(&util).unwrap();
        fs::write(util.join("file.tee"), "fallback").unwrap();

        let err = FileModuleResolver::new(&temp.0).unwrap().resolve(&req("util.file", Some(2))).unwrap_err();
        assert_eq!(err, ResolveError::Resolution("Module 'util.file.2' was not found".to_string()));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_cannot_escape_root() {
        let temp = Temp::new("escape");
        let outside_dir = Temp::new("outside");
        let outside = outside_dir.0.join("propertee-module-outside.tee");
        fs::write(&outside, "secret").unwrap();
        let util = temp.0.join("util");
        fs::create_dir_all(&util).unwrap();
        std::os::unix::fs::symlink(&outside, util.join("file.1.tee")).unwrap();

        let err = FileModuleResolver::new(&temp.0).unwrap().resolve(&req("util.file", Some(1))).unwrap_err();
        assert_eq!(err, ResolveError::Resolution("Module 'util.file.1' escapes module root".to_string()));
    }

    #[test]
    fn resolution_error_texts() {
        let temp = Temp::new("errors");
        fs::create_dir_all(temp.0.join("lib/dir.1.tee")).unwrap();
        fs::write(temp.0.join("lib/bad.tee"), [0xC3u8, 0x28]).unwrap();
        fs::write(temp.0.join("top.tee"), "x = 1").unwrap();
        let r = FileModuleResolver::new(&temp.0).unwrap();
        assert_eq!(r.resolve(&req("nope", None)).unwrap_err(), ResolveError::Resolution("Module 'nope' was not found".to_string()));
        // a directory named like a version is still chosen, then rejected
        assert_eq!(
            r.resolve(&req("lib.dir", None)).unwrap_err(),
            ResolveError::Resolution("Module 'lib.dir' is not a regular file".to_string())
        );
        assert_eq!(
            r.resolve(&req("lib.bad", None)).unwrap_err(),
            ResolveError::Resolution("Cannot read module 'lib.bad': Input length = 1".to_string())
        );
        let top = r.resolve(&req("top", None)).unwrap().unwrap();
        assert_eq!((top.version, top.source.as_str()), (None, "x = 1"));
        // a version beyond int is not a version
        fs::write(temp.0.join("big.99999999999.tee"), "big").unwrap();
        fs::write(temp.0.join("big.tee"), "small").unwrap();
        assert_eq!(r.resolve(&req("big", None)).unwrap().unwrap().source, "small");
    }

    #[test]
    fn root_errors() {
        let temp = Temp::new("root");
        let missing = temp.0.join("missing");
        let err = FileModuleResolver::new(&missing).unwrap_err();
        let shown = absolute_normalized(&missing);
        assert_eq!(err, format!("Cannot open module root '{}': {}", missing.display(), shown.display()));
        let file = temp.0.join("file.txt");
        fs::write(&file, "x").unwrap();
        let err = FileModuleResolver::new(&file).unwrap_err();
        assert_eq!(err, format!("Module root is not a directory: {}", fs::canonicalize(&file).unwrap().display()));
        // the root is canonical; "." and ".." are folded first
        let nested = temp.0.join("a");
        fs::create_dir_all(&nested).unwrap();
        let r = FileModuleResolver::new(nested.join("../a/.")).unwrap();
        assert_eq!(r.root(), fs::canonicalize(&nested).unwrap());
    }

    #[test]
    fn helpers() {
        assert_eq!(split_module_id("util.file"), vec!["util", "file"]);
        assert_eq!(split_module_id("util."), vec!["util"]);
        assert_eq!(split_module_id("a..b"), vec!["a", "", "b"]);
        assert!(split_module_id("...").is_empty());
        assert_eq!(split_module_id(""), vec![""]);
        assert_eq!(version_of("file.10.tee", "file"), Some(10));
        assert_eq!(version_of("file.01.tee", "file"), None);
        assert_eq!(version_of("file.v1.tee", "file"), None);
        assert_eq!(version_of("file.tee", "file"), None);
        assert_eq!(version_of("xfile.1.tee", "file"), None);
        assert_eq!(java_path_string(Path::new("mods//x/")), "mods/x");
    }
}
