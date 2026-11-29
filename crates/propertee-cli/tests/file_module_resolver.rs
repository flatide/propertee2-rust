//! Java `FileModuleResolverTest`, through the library API.

mod common;
use common::TempDir;
use propertee_cli::file_module_resolver::FileModuleResolver;
use propertee_core::module::{ModuleRequest, ModuleResolver, ResolveError};

fn request(id: &str, version: Option<i32>) -> ModuleRequest {
    ModuleRequest { module_id: id.to_string(), version }
}

#[test]
fn unversioned_chooses_highest_numeric_version() {
    let temp = TempDir::new("fmr-highest");
    temp.write("util/file.2.tee", "two");
    temp.write("util/file.10.tee", "ten");
    temp.write("util/file.v99.tee", "ignored");
    temp.write("util/file.tee", "fallback");

    let source = FileModuleResolver::new(&temp.path).unwrap().resolve(&request("util.file", None)).unwrap().unwrap();
    assert_eq!(source.version, Some(10));
    assert_eq!(source.source, "ten");
    assert_eq!(source.source_id, temp.file("util/file.10.tee"));
}

#[test]
fn unversioned_falls_back_only_when_no_version_exists() {
    let temp = TempDir::new("fmr-fallback");
    temp.write("util/file.tee", "fallback");

    let source = FileModuleResolver::new(&temp.path).unwrap().resolve(&request("util.file", None)).unwrap().unwrap();
    assert_eq!(source.version, None);
    assert_eq!(source.source, "fallback");
}

#[test]
fn exact_version_does_not_fall_back() {
    let temp = TempDir::new("fmr-exact");
    temp.write("util/file.tee", "fallback");

    let err = FileModuleResolver::new(&temp.path).unwrap().resolve(&request("util.file", Some(2))).unwrap_err();
    assert_eq!(err, ResolveError::Resolution("Module 'util.file.2' was not found".to_string()));
}

#[cfg(unix)]
#[test]
fn symlink_cannot_escape_root() {
    let temp = TempDir::new("fmr-escape");
    let outside = TempDir::new("fmr-outside");
    outside.write("propertee-module-outside.tee", "secret");
    std::fs::create_dir_all(temp.path.join("util")).unwrap();
    std::os::unix::fs::symlink(outside.path.join("propertee-module-outside.tee"), temp.path.join("util/file.1.tee")).unwrap();

    let err = FileModuleResolver::new(&temp.path).unwrap().resolve(&request("util.file", Some(1))).unwrap_err();
    assert_eq!(err, ResolveError::Resolution("Module 'util.file.1' escapes module root".to_string()));
}

/// The constructor's errors are the CLI's `propertee2: <message>` texts (exit 1).
#[test]
fn unusable_roots() {
    let temp = TempDir::new("fmr-roots");
    let missing = temp.file("nope");
    assert_eq!(FileModuleResolver::new(&missing).unwrap_err(), format!("Cannot open module root '{missing}': {missing}"));
    temp.write("f.tee", "x");
    assert_eq!(FileModuleResolver::new(temp.file("f.tee")).unwrap_err(), format!("Module root is not a directory: {}", temp.file("f.tee")));
}
