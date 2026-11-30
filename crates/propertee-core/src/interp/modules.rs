//! Imports (Java `ModuleLoader`, `ModuleInstance`, `LoadedModules`, `UserFunction` and
//! `Interpreter.installModules`; docs/import-design-and-implementation-plan-ko.md).
//!
//! Every direct import of the entry is resolved, parsed and validated BEFORE the entry's first
//! side effect; only then are the instances installed, all at once (a persistent session never
//! keeps a partial load). Modules contribute their root-level functions only — their top-level
//! statements never run — and each instance has its own, initially empty, globals.

use super::context::{pos, GlobalsStore};
use crate::ast::{ErrorHandler, FunctionDef, Import, Program, Span, StmtKind};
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

    /// The `on stop` block the function's body ends with (spec v0.39.0, Java `UserFunction.onStop`;
    /// the load-time checks allow it there only), or `None`.
    pub(crate) fn on_stop(&self) -> Option<&ErrorHandler> {
        match self.def.body.last().map(|s| &s.kind) {
            Some(StmtKind::OnError(h)) if h.name.name == "stop" => Some(h),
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
/// define further functions when it runs). Its globals live in the run's [`GlobalsStore`] under
/// [`ModuleInstance::identity`].
pub(crate) struct ModuleInstance {
    pub(crate) source: ModuleSource,
    pub(crate) identity: String,
    functions: Mutex<HashMap<String, Arc<UserFunction>>>,
}

impl ModuleInstance {
    fn new(source: ModuleSource) -> ModuleInstance {
        let identity = source.identity();
        ModuleInstance { source, identity, functions: Mutex::new(HashMap::new()) }
    }

    pub(crate) fn function(&self, name: &str) -> Option<Arc<UserFunction>> {
        lock(&self.functions).get(name).cloned()
    }

    pub(crate) fn define(&self, f: UserFunction) {
        lock(&self.functions).insert(f.name.clone(), Arc::new(f));
    }
}

/// Java `LoadedModules`: fully resolved and validated direct imports, in import order.
#[derive(Default)]
pub(crate) struct LoadedModules {
    pub(crate) aliases: Vec<(String, Arc<ModuleInstance>)>,
    pub(crate) instances: Vec<Arc<ModuleInstance>>,
}

/// The installed modules of an interpreter (Java `moduleAliases` + `modulesByIdentity`).
#[derive(Default)]
pub(crate) struct ModuleTable {
    aliases: Vec<(String, Arc<ModuleInstance>)>,
    by_identity: Vec<(String, Arc<ModuleInstance>)>,
}

impl ModuleTable {
    pub(crate) fn alias(&self, alias: &str) -> Option<Arc<ModuleInstance>> {
        self.aliases.iter().find(|(a, _)| a == alias).map(|(_, m)| Arc::clone(m))
    }

    fn alias_of(&self, instance: &Arc<ModuleInstance>) -> Option<&str> {
        self.aliases.iter().find(|(_, m)| Arc::ptr_eq(m, instance)).map(|(a, _)| a.as_str())
    }

    fn identity(&self, identity: &str) -> Option<&Arc<ModuleInstance>> {
        self.by_identity.iter().find(|(id, _)| id == identity).map(|(_, m)| m)
    }

    /// Java `Interpreter.installModules`: preflight the persistent namespace, then install.
    ///
    /// Re-binding an existing alias is allowed when the module id matches (0.31.0: a re-run
    /// re-resolves its imports against the current content — fresh instance, empty globals); a
    /// different module id under the same alias is a conflict, and a NEW alias may not duplicate
    /// an identity that stays bound to another alias. Nothing changes when the preflight fails.
    pub(crate) fn install(&mut self, loaded: LoadedModules, store: &Mutex<GlobalsStore>) -> Result<(), TeeError> {
        for (alias, module) in &loaded.aliases {
            if let Some(existing) = self.alias(alias) {
                if existing.source.module_id != module.source.module_id {
                    return Err(TeeError::new(format!(
                        "Import alias '{alias}' is already bound to module '{}'",
                        existing.source.module_id
                    )));
                }
            }
        }
        for module in &loaded.instances {
            let Some(existing) = self.identity(&module.identity) else {
                continue;
            };
            if let Some(bound) = self.alias_of(existing) {
                if !loaded.aliases.iter().any(|(a, _)| a == bound) {
                    return Err(TeeError::new(format!("Duplicate import of module '{}'", module.identity)));
                }
            }
        }
        let mut store = lock(store);
        for (alias, _) in &loaded.aliases {
            if let Some(old) = self.alias(alias) {
                // a rebind retires the old instance (and its globals)
                self.by_identity.retain(|(id, _)| *id != old.identity);
                store.modules.retain(|(id, _)| *id != old.identity);
            }
        }
        for (alias, module) in loaded.aliases {
            match self.aliases.iter_mut().find(|(a, _)| *a == alias) {
                Some(slot) => slot.1 = module,
                None => self.aliases.push((alias, module)),
            }
        }
        for module in loaded.instances {
            store.modules.retain(|(id, _)| *id != module.identity);
            store.modules.push((module.identity.clone(), Obj::new()));
            match self.by_identity.iter_mut().find(|(id, _)| *id == module.identity) {
                Some(slot) => slot.1 = module,
                None => self.by_identity.push((module.identity.clone(), module)),
            }
        }
        Ok(())
    }
}

/// ANTLR's source name for a token stream built from `source_id` (`getSourceName()`): the id as
/// given, `<unknown>` when empty.
fn antlr_source_name(source_id: &str) -> String {
    if source_id.is_empty() {
        "<unknown>".to_string()
    } else {
        source_id.to_string()
    }
}

/// Entry diagnostics keep the language's path-free rendering (Java `ModuleLoader.entryAt`).
fn entry_at(message: impl Into<String>, span: &Span) -> TeeError {
    TeeError::at(message, pos(span.line), pos(span.col))
}

/// Imported-source diagnostics carry the source id (Java `ModuleLoader.moduleAt`).
fn module_at(message: impl Into<String>, source: &ModuleSource, span: &Span) -> TeeError {
    TeeError::at_source(message, Some(antlr_source_name(&source.source_id)), pos(span.line), pos(span.col))
}

/// Java `ModuleLoader.load`: resolve, parse and validate every direct import of `entry`.
pub(crate) fn load(
    entry: &Program,
    resolver: Option<&Arc<dyn ModuleResolver>>,
    hidden: &HashSet<String>,
    ignored: &HashSet<String>,
) -> Result<LoadedModules, TeeError> {
    let Some(first) = entry.imports.first() else {
        return Ok(LoadedModules::default());
    };
    let Some(resolver) = resolver else {
        return Err(entry_at("import requires a module resolver", &first.span));
    };
    let mut loaded = LoadedModules::default();
    for imp in &entry.imports {
        let alias = &imp.alias.name;
        if loaded.aliases.iter().any(|(a, _)| a == alias) {
            return Err(entry_at(format!("Duplicate import alias '{alias}'"), &imp.span));
        }
        let module_id = imp.module_id();
        let version = parse_version(imp)?;
        let request = ModuleRequest { module_id: module_id.clone(), version };
        let source = match resolver.resolve(&request) {
            Ok(Some(s)) => s,
            Ok(None) => {
                return Err(entry_at(format!("Module '{}' was not found", request.display_name()), &imp.span));
            }
            Err(ResolveError::Resolution(message)) => return Err(entry_at(message, &imp.span)),
            Err(ResolveError::Other(detail)) => {
                return Err(entry_at(
                    format!("Cannot resolve module '{}': {detail}", request.display_name()),
                    &imp.span,
                ));
            }
        };
        if source.module_id != module_id {
            return Err(entry_at(
                format!("Resolver returned module '{}' for '{module_id}'", source.module_id),
                &imp.span,
            ));
        }
        if version.is_some() && version != source.version {
            let got = source.version.map_or_else(|| "null".to_string(), |v| v.to_string());
            return Err(entry_at(
                format!("Resolver returned version '{got}' for exact module '{}'", request.display_name()),
                &imp.span,
            ));
        }
        let identity = source.identity();
        if loaded.instances.iter().any(|m| m.identity == identity) {
            return Err(entry_at(format!("Duplicate import of module '{identity}'"), &imp.span));
        }
        let module_root = match parser::parse(&source.source, &source.source_id) {
            Ok(p) => p,
            Err(e) => {
                return Err(TeeError::at_source(
                    format!("Invalid module '{identity}': {}", e.message),
                    Some(source.source_id.clone()),
                    e.line,
                    e.col,
                ));
            }
        };
        if let Some(nested) = module_root.imports.first() {
            return Err(module_at(
                format!("Imported module '{identity}' cannot contain import statements"),
                &source,
                &nested.span,
            ));
        }
        if let Some(refused) = parser::load_checks::first_violation_with(&module_root, hidden, ignored) {
            return Err(TeeError::at_source(refused.message, Some(source.source_id.clone()), refused.line, refused.col));
        }
        let instance = Arc::new(ModuleInstance::new(source));
        collect_functions(&instance, &module_root)?;
        loaded.instances.push(Arc::clone(&instance));
        loaded.aliases.push((alias.clone(), instance));
    }
    Ok(loaded)
}

/// Java `ModuleLoader.parseVersion`: a canonical positive integer.
fn parse_version(imp: &Import) -> Result<Option<i32>, TeeError> {
    let Some(v) = &imp.version else {
        return Ok(None);
    };
    let text = &v.digits;
    let canonical = text.as_bytes().first().is_some_and(|b| (b'1'..=b'9').contains(b)) && text.bytes().all(|b| b.is_ascii_digit());
    if !canonical {
        return Err(entry_at("Module version must be a canonical positive integer", &imp.span));
    }
    match text.parse::<i32>() {
        Ok(n) => Ok(Some(n)),
        Err(_) => Err(entry_at(format!("Module version is out of range: {text}"), &imp.span)),
    }
}

/// Java `ModuleLoader.collectFunctions`: the module's root-level function definitions.
fn collect_functions(module: &Arc<ModuleInstance>, root: &Program) -> Result<(), TeeError> {
    for s in &root.stmts {
        let StmtKind::FunctionDef(def) = &s.kind else {
            continue;
        };
        if is_reserved_name(&def.name.name) {
            return Err(module_at(reserved_name_message(&def.name.name), &module.source, &def.span));
        }
        module.define(UserFunction::new(def, Some(module)));
    }
    Ok(())
}

/// Spec v0.12.0: `^[A-Z][A-Z0-9_]*$` is reserved for built-in and host functions.
pub(crate) fn is_reserved_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty() && b[0].is_ascii_uppercase() && b[1..].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_')
}

pub(crate) fn reserved_name_message(name: &str) -> String {
    format!("Cannot define function '{name}': all-uppercase names are reserved for built-in and host functions")
}
