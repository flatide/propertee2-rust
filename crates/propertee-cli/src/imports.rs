//! What the tools have to know about a source's imports without running it: the modules a run would
//! load (the debugger server's breakpoints, the language server's diagnostics), and the directory
//! the imports of a file resolve from when no module root is given.

use crate::file_module_resolver::FileModuleResolver;
use propertee_core::ast::Import;
use propertee_core::module::{ModuleRequest, ModuleResolver, ModuleSource};
use propertee_core::parser::{self, pieces, PieceKind};
use std::collections::HashSet;
use std::path::Path;

/// The modules `imports` stand for and all that these import, directly or through another (spec
/// v0.47.0). One that does not resolve is left out: a run reports it.
pub fn reached(imports: &[Import], resolver: &dyn ModuleResolver) -> Vec<ModuleSource> {
    let requests = |imports: &[Import]| imports.iter().filter_map(|i| ModuleRequest::of(i).ok()).collect::<Vec<_>>();
    let mut asked: HashSet<ModuleRequest> = HashSet::new();
    let mut found = Vec::new();
    let mut next = requests(imports);
    while let Some(request) = next.pop() {
        if asked.contains(&request) {
            continue;
        }
        let resolved = resolver.resolve(&request);
        asked.insert(request);
        let Ok(Some(module)) = resolved else { continue };
        if let Ok(program) = parser::parse(&module.source, &module.source_id) {
            next.extend(requests(&program.imports));
        }
        found.push(module);
    }
    found
}

/// Where the imports of the file at `path` resolve from when no module root is given: its directory,
/// as in a run of it. A module that imports others resolves them from the directory of the script
/// that is run, which is one above it: the nearest from which the most of `imports` resolve, as far
/// up as the file can be a module (the directories on the way have names an `import` can write).
pub fn resolver_of(path: &Path, imports: &[ModuleRequest]) -> Option<FileModuleResolver> {
    let directory = path.parent()?;
    let mut best = FileModuleResolver::new(directory).ok()?;
    let resolved = |resolver: &FileModuleResolver| imports.iter().filter(|r| matches!(resolver.resolve(r), Ok(Some(_)))).count();
    let mut most = resolved(&best);
    if most == imports.len() || !is_module_file(path) {
        return Some(best);
    }
    for (below, above) in directory.ancestors().zip(directory.ancestors().skip(1)) {
        if !below.file_name().and_then(|n| n.to_str()).is_some_and(is_name) {
            break;
        }
        let Ok(resolver) = FileModuleResolver::new(above) else { break };
        let count = resolved(&resolver);
        if count > most {
            (best, most) = (resolver, count);
        }
        if most == imports.len() {
            break;
        }
    }
    Some(best)
}

/// `<name>.tee` or `<name>.<N>.tee`: a file an `import` can find.
fn is_module_file(path: &Path) -> bool {
    let Some(stem) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".tee")) else { return false };
    let name = match stem.rsplit_once('.') {
        Some((name, version)) if !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => stem,
    };
    is_name(name)
}

/// One segment of a module path: an identifier, no keyword.
fn is_name(text: &str) -> bool {
    matches!(pieces(text).as_slice(), [only] if only.kind == PieceKind::Identifier)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Temp {
            static SEQ: AtomicUsize = AtomicUsize::new(0);
            let name = format!("propertee_imports_{}_{}", std::process::id(), SEQ.fetch_add(1, Ordering::SeqCst));
            let dir = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            Temp(std::fs::canonicalize(dir).unwrap())
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn imports(source: &str) -> Vec<Import> {
        parser::parse(source, "main.tee").expect("parses").imports
    }

    #[test]
    fn every_module_on_the_way_is_reached_once() {
        let dir = Temp::new();
        dir.write("a.tee", "import lib.b as b\nimport lib.c as c\nimport lib.gone as g\n");
        dir.write("lib/b.tee", "import lib.c as c\nimport lib.bad as d\n");
        dir.write("lib/c.2.tee", "import a as a\n"); // a circle: refused by a run, walked once here
        dir.write("lib/bad.tee", "x = (\n");
        let resolver = FileModuleResolver::new(&dir.0).unwrap();
        let mut found: Vec<String> = reached(&imports("import a as a\n"), &resolver).iter().map(ModuleSource::identity).collect();
        found.sort();
        assert_eq!(found, ["a", "lib.b", "lib.bad", "lib.c.2"]);
        assert!(reached(&imports("import lib.c.1 as c\nimport lib.0 as d\n"), &resolver).is_empty());
    }

    /// The root found for the file `name`, relative to the temporary directory.
    fn root_of(dir: &Temp, name: &str, source: &str) -> String {
        let requests: Vec<ModuleRequest> = imports(source).iter().filter_map(|i| ModuleRequest::of(i).ok()).collect();
        let resolver = resolver_of(&dir.write(name, source), &requests).expect("a resolver");
        resolver.root().strip_prefix(&dir.0).expect("below the directory").to_string_lossy().into_owned()
    }

    #[test]
    fn the_root_is_the_directory_the_imports_resolve_from() {
        let dir = Temp::new();
        dir.write("app/shop/text.tee", "");
        dir.write("app/shop/tax/rate.3.tee", "");
        // a script: its own directory, whether or not its imports are there
        assert_eq!(root_of(&dir, "app/main.tee", "import shop.text as t\n"), "app");
        assert_eq!(root_of(&dir, "app/main.tee", "import shop.nope as t\n"), "app");
        assert_eq!(root_of(&dir, "app/shop/empty.tee", ""), "app/shop");
        // a module: the directory above, however far, where they are — or most of them
        assert_eq!(root_of(&dir, "app/shop/invoice.tee", "import shop.text as t\n"), "app");
        assert_eq!(root_of(&dir, "app/shop/tax/vat.2.tee", "import shop.tax.rate as r\nimport shop.text as t\nimport shop.nope as n\n"), "app");
        // the nearest one when several have them
        dir.write("shop/text.tee", "");
        assert_eq!(root_of(&dir, "app/shop/invoice.tee", "import shop.text as t\n"), "app");
        // a file that no `import` can name, or below a directory that none can, is no module
        assert_eq!(root_of(&dir, "app/shop/my-invoice.tee", "import shop.text as t\n"), "app/shop");
        assert_eq!(root_of(&dir, "app/shop-2/invoice.tee", "import shop.text as t\n"), "app/shop-2");
    }

    #[test]
    fn module_file_names() {
        for name in ["a.tee", "_a1.tee", "a.2.tee", "/x/a.tee"] {
            assert!(is_module_file(Path::new(name)), "{name}");
        }
        for name in ["a-b.tee", "a.b.tee", "1.tee", "a.txt", "if.tee", ".tee", "a b.tee", "a..tee"] {
            assert!(!is_module_file(Path::new(name)), "{name}");
        }
    }
}
