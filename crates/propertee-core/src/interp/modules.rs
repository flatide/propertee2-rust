//! Imports (Java `ModuleLoader`, `ModuleInstance`, `UserFunction` and `Interpreter.resolveModules`;
//! docs/import-design-and-implementation-plan-ko.md).
//!
//! Every import of the entry, and of the modules it imports (spec v0.47.0), is resolved, parsed and
//! validated BEFORE the entry's first side effect; only then are the instances installed, all at
//! once (a persistent session never keeps a partial load). Modules contribute their root-level
//! functions only — their top-level statements never run — and each instance has its own, initially
//! empty, globals. A run has one instance of a module and version, whichever sources import it; a
//! source sees the aliases of its own imports only.

use super::context::{pos, GlobalsStore};
use super::core::Interp;
use crate::ast::{FunctionDef, Handler, Import, Program, Span, StmtKind};
use crate::error::TeeError;
use crate::module::{ModuleRequest, ModuleResolver, ModuleSource, ResolveError};
use crate::parser;
use crate::value::Obj;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Java `UserFunction`: a script function and the module instance that owns it (`None` for the
/// entry). The owner is weak: a module's function table holds its own functions.
pub(crate) struct UserFunction {
    pub(crate) name: String,
    pub(crate) params: Vec<String>,
    pub(crate) def: Arc<FunctionDef>,
    pub(crate) owner: Option<Weak<ModuleInstance>>,
}

impl UserFunction {
    pub(crate) fn new(def: &Arc<FunctionDef>, owner: Option<&Arc<ModuleInstance>>) -> UserFunction {
        UserFunction {
            name: def.name.name.clone(),
            params: def.params.iter().map(|p| p.name.clone()).collect(),
            def: Arc::clone(def),
            owner: owner.map(Arc::downgrade),
        }
    }

    /// The `onstop` block the function's body ends with (spec v0.39.0, Java `UserFunction.onStop`;
    /// the load-time checks allow it there only), or `None`.
    pub(crate) fn on_stop(&self) -> Option<&Handler> {
        match self.def.body.last().map(|s| &s.kind) {
            Some(StmtKind::OnStop(h)) => Some(h),
            _ => None,
        }
    }

    /// Java `fn.owner() == module` (object identity).
    pub(crate) fn owned_by(&self, module: Option<&Arc<ModuleInstance>>) -> bool {
        match (&self.owner, module) {
            (None, None) => true,
            (Some(w), Some(m)) => std::ptr::eq(w.as_ptr(), Arc::as_ptr(m)),
            _ => false,
        }
    }
}

/// Java `ModuleInstance`: immutable source plus a mutable function table (a module function may
/// define further functions when it runs). Its globals are in the run's [`GlobalsStore`], which is
/// also what holds the instances of a run.
pub(crate) struct ModuleInstance {
    pub(crate) source: Arc<ModuleSource>,
    pub(crate) identity: String,
    functions: Mutex<HashMap<String, Arc<UserFunction>>>,
    /// What the module itself imports, under the aliases its own source gives them. Weak: in a
    /// session, two modules can come to use each other.
    aliases: Mutex<Vec<(String, Weak<ModuleInstance>)>>,
}

impl ModuleInstance {
    fn new(source: Arc<ModuleSource>) -> ModuleInstance {
        ModuleInstance {
            identity: source.identity(),
            source,
            functions: Mutex::new(HashMap::new()),
            aliases: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn function(&self, name: &str) -> Option<Arc<UserFunction>> {
        lock(&self.functions).get(name).cloned()
    }

    pub(crate) fn define(&self, f: UserFunction) {
        lock(&self.functions).insert(f.name.clone(), Arc::new(f));
    }

    /// The module that `alias` stands for in this module's source.
    pub(crate) fn alias(&self, alias: &str) -> Option<Arc<ModuleInstance>> {
        lock(&self.aliases).iter().find(|(a, _)| a == alias).and_then(|(_, m)| m.upgrade())
    }

    /// Give this module the ones of `current` in place of those it uses under the same identity.
    fn rebind(&self, current: &HashMap<String, Arc<ModuleInstance>>) {
        for (_, used) in lock(&self.aliases).iter_mut() {
            if let Some(now) = used.upgrade().and_then(|m| current.get(&m.identity)) {
                *used = Arc::downgrade(now);
            }
        }
    }
}

/// Java `ModuleInstance.reachable`: `from` and all that these modules import, directly or through
/// another, by identity; none of `except`, nor what only those import.
fn reachable<'m>(
    from: impl IntoIterator<Item = &'m Arc<ModuleInstance>>,
    except: &[Arc<ModuleInstance>],
) -> HashMap<String, Arc<ModuleInstance>> {
    let mut found: HashMap<String, Arc<ModuleInstance>> = HashMap::new();
    let mut next: Vec<Arc<ModuleInstance>> = from.into_iter().cloned().collect();
    while let Some(module) = next.pop() {
        if found.contains_key(&module.identity) || except.iter().any(|m| Arc::ptr_eq(m, &module)) {
            continue;
        }
        next.extend(lock(&module.aliases).iter().filter_map(|(_, m)| m.upgrade()));
        found.insert(module.identity.clone(), module);
    }
    found
}

/// The imports of an entry or a snippet, fully resolved and validated.
pub(crate) struct LoadedModules {
    /// The entry's aliases, in import order.
    aliases: Vec<(String, Arc<ModuleInstance>)>,
    /// Every module loaded for them, those that only other modules import included.
    modules: HashMap<String, Arc<ModuleInstance>>,
}

/// The aliases of an interpreter's entry code (Java `moduleAliases`).
#[derive(Default)]
pub(crate) struct ModuleTable {
    aliases: Vec<(String, Arc<ModuleInstance>)>,
}

impl ModuleTable {
    pub(crate) fn alias(&self, alias: &str) -> Option<Arc<ModuleInstance>> {
        self.aliases.iter().find(|(a, _)| a == alias).map(|(_, m)| Arc::clone(m))
    }

    /// The modules under the aliases that a snippet importing `rebound` binds anew, and those under
    /// the others.
    fn split(&self, rebound: impl Fn(&str) -> bool) -> (Vec<Arc<ModuleInstance>>, Vec<Arc<ModuleInstance>>) {
        let (replaced, staying): (Vec<_>, Vec<_>) = self.aliases.iter().partition(|(alias, _)| rebound(alias));
        let modules = |aliases: Vec<&(String, Arc<ModuleInstance>)>| aliases.into_iter().map(|(_, m)| Arc::clone(m)).collect();
        (modules(replaced), modules(staying))
    }

    /// The modules that stay when a snippet has these imports: an import of one gets that instance.
    fn kept(&self, imports: &[Import]) -> HashMap<String, Arc<ModuleInstance>> {
        let (replaced, staying) = self.split(|alias| imports.iter().any(|i| i.alias.name == alias));
        reachable(&staying, &replaced)
    }

    /// The second half of Java `Interpreter.resolveModules`: check the persistent namespace, then
    /// install. Nothing changes when a check fails.
    ///
    /// Importing under an alias already bound re-resolves the same module id against the current
    /// content — fresh instance, empty globals, possibly a newer version — and with it the modules
    /// only that one used. What the other aliases use otherwise stays as it is, and a module that
    /// uses a module loaded again is given the new instance: a session, like a run, has one instance
    /// of a module and version. A different module id under a bound alias is a conflict, and a new
    /// alias may not stand for a module another alias of the session stands for.
    fn install(&mut self, loaded: LoadedModules, store: &Mutex<GlobalsStore>) -> Result<(), TeeError> {
        for (alias, module) in &loaded.aliases {
            if let Some(bound) = self.alias(alias) {
                if bound.source.module_id != module.source.module_id {
                    return Err(TeeError::new(format!(
                        "Import alias '{alias}' is already bound to module '{}'",
                        bound.source.module_id
                    )));
                }
            }
        }
        let (replaced, staying) = self.split(|alias| loaded.aliases.iter().any(|(a, _)| a == alias));
        for (_, module) in &loaded.aliases {
            if staying.iter().any(|m| Arc::ptr_eq(m, module)) {
                return Err(TeeError::new(format!("Duplicate import of module '{}'", module.identity)));
            }
        }
        let current = reachable(loaded.aliases.iter().map(|(_, m)| m), &replaced);
        for module in reachable(&staying, &[]).values() {
            module.rebind(&current);
        }
        for (alias, module) in loaded.aliases {
            match self.aliases.iter_mut().find(|(a, _)| *a == alias) {
                Some(slot) => slot.1 = module,
                None => self.aliases.push((alias, module)),
            }
        }
        // a new module starts with no globals; one that nothing uses any more goes, with its own
        let mut store = lock(store);
        store.modules.extend(loaded.modules.into_values().map(|m| (m, Obj::new())));
        let used: HashSet<*const ModuleInstance> =
            reachable(self.aliases.iter().map(|(_, m)| m), &[]).values().map(Arc::as_ptr).collect();
        store.modules.retain(|(m, _)| used.contains(&Arc::as_ptr(m)));
        Ok(())
    }
}

impl Interp {
    /// Java `Interpreter.resolveModules`: resolve and validate the source's imports, then install
    /// them all at once: a statement never sees a partial load, and a rejected session snippet
    /// leaves the aliases of earlier ones as they were.
    pub(crate) fn resolve_modules(&self, entry: &Program, resolver: Option<&Arc<dyn ModuleResolver>>) -> Result<(), TeeError> {
        if entry.imports.is_empty() {
            return Ok(());
        }
        let kept = lock(&self.modules).kept(&entry.imports);
        let loaded = load(entry, resolver, &self.cfg.hidden, &self.cfg.ignored, kept)?;
        lock(&self.modules).install(loaded, &self.store)
    }
}

/// A source whose imports are being loaded: the entry, or a module on the way from it.
struct Importer {
    /// The module it is; `None` for the entry.
    module: Option<Arc<ModuleInstance>>,
    /// The imports still to load.
    imports: std::vec::IntoIter<Import>,
    aliases: Vec<(String, Arc<ModuleInstance>)>,
}

impl Importer {
    fn new(module: Option<Arc<ModuleInstance>>, imports: Vec<Import>) -> Importer {
        Importer { module, imports: imports.into_iter(), aliases: Vec::new() }
    }

    /// An error at `span` of this source (Java `ModuleLoader.at`). It names the source, so that the
    /// module can be found; one in the entry keeps the language's rendering without a source.
    fn at(&self, message: impl Into<String>, span: &Span) -> TeeError {
        let source_id = self.module.as_ref().map(|m| m.source.source_id.clone());
        TeeError::at_source(message, source_id, pos(span.line), pos(span.col))
    }
}

/// Java `ModuleLoader`: resolve and validate every import before the entry's first side effect —
/// the entry's, and those of the modules it imports (spec v0.47.0), depth first in the order they
/// are written. A module's own checks come before its imports, as the entry's do.
struct Loader<'a> {
    resolver: &'a dyn ModuleResolver,
    hidden: &'a HashSet<String>,
    ignored: &'a HashSet<String>,
    /// Modules a session keeps from earlier snippets, by identity: an import of one gets that
    /// instance.
    kept: HashMap<String, Arc<ModuleInstance>>,
    /// The host is asked once per request, so an import without a version means one version all
    /// through the run.
    resolved: HashMap<ModuleRequest, Arc<ModuleSource>>,
    /// The modules this load made, those whose imports are still being loaded included.
    loaded: HashMap<String, Arc<ModuleInstance>>,
}

/// Java `ModuleLoader.load`: the entry's aliases with the modules they stand for; each module holds
/// its own aliases.
pub(crate) fn load(
    entry: &Program,
    resolver: Option<&Arc<dyn ModuleResolver>>,
    hidden: &HashSet<String>,
    ignored: &HashSet<String>,
    kept: HashMap<String, Arc<ModuleInstance>>,
) -> Result<LoadedModules, TeeError> {
    let mut importer = Importer::new(None, entry.imports.clone());
    let resolver = match (resolver, entry.imports.first()) {
        (Some(resolver), _) => &**resolver,
        (None, Some(first)) => return Err(importer.at("import requires a module resolver", &first.span)),
        (None, None) => return Ok(LoadedModules { aliases: Vec::new(), modules: HashMap::new() }),
    };
    let mut loader = Loader { resolver, hidden, ignored, kept, resolved: HashMap::new(), loaded: HashMap::new() };
    // Java recurses into a module's imports. The chain is as long as the host makes it, and a stack
    // overflow would end the process here: the sources being loaded, outermost first, are in `path`.
    let mut path: Vec<Importer> = Vec::new();
    loop {
        if let Some(import) = importer.imports.next() {
            let (module, imports) = loader.import(&import, &importer, &path)?;
            importer.aliases.push((import.alias.name, Arc::clone(&module)));
            if !imports.is_empty() {
                path.push(std::mem::replace(&mut importer, Importer::new(Some(module), imports)));
            }
            continue;
        }
        let Some(outer) = path.pop() else {
            return Ok(LoadedModules { aliases: importer.aliases, modules: loader.loaded });
        };
        let done = std::mem::replace(&mut importer, outer);
        if let Some(module) = done.module {
            *lock(&module.aliases) = done.aliases.iter().map(|(a, m)| (a.clone(), Arc::downgrade(m))).collect();
        }
    }
}

impl Loader<'_> {
    /// The module one import of `importer` stands for and, when it is loaded just now, what it
    /// imports itself. `path`: the sources whose imports led to `importer`.
    fn import(&mut self, import: &Import, importer: &Importer, path: &[Importer]) -> Result<(Arc<ModuleInstance>, Vec<Import>), TeeError> {
        let alias = &import.alias.name;
        if importer.aliases.iter().any(|(a, _)| a == alias) {
            return Err(importer.at(format!("Duplicate import alias '{alias}'"), &import.span));
        }
        let source = self.resolve(import, importer)?;
        let identity = source.identity();
        if importer.aliases.iter().any(|(_, m)| m.identity == identity) {
            return Err(importer.at(format!("Duplicate import of module '{identity}'"), &import.span));
        }
        if let Some(module) = self.loaded.get(&identity) {
            let loading: Vec<&str> =
                path.iter().chain([importer]).filter_map(|i| i.module.as_ref()).map(|m| m.identity.as_str()).collect();
            if let Some(start) = loading.iter().position(|id| *id == identity) {
                let circle = loading[start..].join(" -> ");
                return Err(importer.at(format!("Circular import: {circle} -> {identity}"), &import.span));
            }
            return Ok((Arc::clone(module), Vec::new()));
        }
        match self.kept.get(&identity) {
            Some(module) => Ok((Arc::clone(module), Vec::new())),
            None => self.module(source),
        }
    }

    /// The source the host has for an import (Java `ModuleLoader.resolve`).
    fn resolve(&mut self, import: &Import, importer: &Importer) -> Result<Arc<ModuleSource>, TeeError> {
        let fail = |message: String| importer.at(message, &import.span);
        let request = ModuleRequest::of(import).map_err(fail)?;
        if let Some(source) = self.resolved.get(&request) {
            return Ok(Arc::clone(source));
        }
        let requested = request.display_name();
        let source = match self.resolver.resolve(&request) {
            Ok(Some(source)) => source,
            Ok(None) => return Err(fail(format!("Module '{requested}' was not found"))),
            Err(ResolveError::Resolution(message)) => return Err(fail(message)),
            Err(ResolveError::Other(detail)) => return Err(fail(format!("Cannot resolve module '{requested}': {detail}"))),
        };
        if source.module_id != request.module_id {
            return Err(fail(format!("Resolver returned module '{}' for '{}'", source.module_id, request.module_id)));
        }
        if request.version.is_some() && request.version != source.version {
            let got = source.version.map_or_else(|| "null".to_string(), |v| v.to_string());
            return Err(fail(format!("Resolver returned version '{got}' for exact module '{requested}'")));
        }
        let source = Arc::new(source);
        self.resolved.insert(request, Arc::clone(&source));
        Ok(source)
    }

    /// Java `ModuleLoader.module`: a new instance of `source`, its own checks passed, and what it
    /// imports.
    fn module(&mut self, source: Arc<ModuleSource>) -> Result<(Arc<ModuleInstance>, Vec<Import>), TeeError> {
        let at = |message: String, line: i32, col: i32| TeeError::at_source(message, Some(source.source_id.clone()), line, col);
        let root = parser::parse(&source.source, &source.source_id)
            .map_err(|e| at(format!("Invalid module '{}': {}", source.identity(), e.message), e.line, e.col))?;
        if let Some(refused) = parser::load_checks::first_violation_with(&root, self.hidden, self.ignored) {
            return Err(at(refused.message, refused.line, refused.col));
        }
        let module = Arc::new(ModuleInstance::new(Arc::clone(&source)));
        for s in &root.stmts {
            let StmtKind::FunctionDef(def) = &s.kind else {
                continue;
            };
            if is_reserved_name(&def.name.name) {
                return Err(at(reserved_name_message(&def.name.name), pos(def.span.line), pos(def.span.col)));
            }
            module.define(UserFunction::new(def, Some(&module)));
        }
        self.loaded.insert(module.identity.clone(), Arc::clone(&module));
        Ok((module, root.imports))
    }
}

/// Spec v0.12.0: `^[A-Z][A-Z0-9_]*$` is reserved for built-in and host functions.
pub(crate) fn is_reserved_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty() && b[0].is_ascii_uppercase() && b[1..].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_')
}

pub(crate) fn reserved_name_message(name: &str) -> String {
    format!("Cannot define function '{name}': all-uppercase names are reserved for built-in and host functions")
}
