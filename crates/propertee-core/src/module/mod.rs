//! The `import` resolver contract (Java `module/`). The core owns import syntax and module
//! semantics; the host owns where module source lives and what "latest" means.

/// One syntactic import request: `version == None` asks for the active/latest version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleRequest {
    /// The module path, segments joined by `.` (`import util.file as f` → `util.file`).
    pub module_id: String,
    /// The exact version asked for (`import util.file.2 as f` → `Some(2)`).
    pub version: Option<i32>,
}

impl ModuleRequest {
    /// The canonical request text used in diagnostics (`util.file` / `util.file.2`).
    pub fn display_name(&self) -> String {
        match self.version {
            None => self.module_id.clone(),
            Some(v) => format!("{}.{}", self.module_id, v),
        }
    }
}

/// Source selected by a resolver. `identity()` is stable for one run: it detects duplicate
/// imports and names the module's isolated globals and debug source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleSource {
    /// Must equal the request's (`Resolver returned module '<id>' for '<request>'` otherwise).
    pub module_id: String,
    /// `None` for an explicitly unversioned fallback source. An exact request must get its own
    /// version back.
    pub version: Option<i32>,
    /// The module's source id: it names the module in error positions, debugger frames and
    /// breakpoints (`Session::debug_breakpoints_for`).
    pub source_id: String,
    /// The module's source text.
    pub source: String,
}

impl ModuleSource {
    /// `module_id`, plus `.version` for a versioned source (`util.file.2`).
    pub fn identity(&self) -> String {
        match self.version {
            None => self.module_id.clone(),
            Some(v) => format!("{}.{}", self.module_id, v),
        }
    }
}

/// How a resolver failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveError {
    /// Java `ModuleResolutionException`: the message is surfaced as the load error, verbatim.
    Resolution(String),
    /// Any other failure: surfaced as `Cannot resolve module '<request>': <detail>`.
    Other(String),
}

/// Java `ModuleResolver`. `Ok(None)` = not found (`Module '<request>' was not found`).
pub trait ModuleResolver: Send + Sync {
    /// The source for one `import` statement; called for each import before the script (or
    /// snippet) runs.
    fn resolve(&self, request: &ModuleRequest) -> Result<Option<ModuleSource>, ResolveError>;
}

impl<F> ModuleResolver for F
where
    F: Fn(&ModuleRequest) -> Result<Option<ModuleSource>, ResolveError> + Send + Sync,
{
    fn resolve(&self, request: &ModuleRequest) -> Result<Option<ModuleSource>, ResolveError> {
        self(request)
    }
}
