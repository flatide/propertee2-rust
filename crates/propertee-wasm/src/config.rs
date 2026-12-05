//! The run configuration JSON of `pt_run_new` (ABI.md §Config). Unknown keys are ignored (a
//! newer host may pass more); a key with the wrong type is an error naming it (`cfg.args must be
//! an array of strings, …`).

use crate::codec::{self, Fields};
use propertee_core::value::{Obj, Value};

/// How long one `pt_run_poll` may run before it returns `-3` (poll again after yielding to the
/// event loop), in interpreter steps (statements and loop iterations); `cfg.pollBudget` overrides
/// it (`0` = unlimited).
///
/// Measured with `web/test/poll-budget-probe.mjs` (Node 25, warmed up; 2026-11-17, three runs at a
/// load average of 7–10, see BUILD.md): a step of fixture code costs 1.5–2.0 µs at the median and
/// 4.1–4.7 µs at p90 (builtins and output; regular expressions, file I/O and TEXT cost most, up to
/// 42 µs a step), a step of loop-heavy code 0.1–0.5 µs. 5,000 steps is about 7–10 ms of
/// fixture-like code (20–24 ms at p90) and 0.5–2.3 ms of loop-heavy code (median; up to 6.7 ms at
/// p95), so the page stays responsive and Stop lands within a poll (0.09–1.64 ms over 30 runs,
/// mid-loop and in SLEEP). A single step can still take long (one SORT of a big array, a quadratic
/// `a = PUSH(a, x)` loop): the budget counts steps, not time.
pub const DEFAULT_POLL_BUDGET: u32 = 5_000;

/// The user-function call depth limit of a run (`Engine::set_max_call_depth`); `cfg.maxCallDepth`
/// overrides it. The core's limit, Java 0.47.0's `MAX_CALL_DEPTH` (64), on every target: the call
/// that would be the 65th fails at its call site with `Function calls exceeded maximum depth (64).
/// Check for a function that calls itself without end.`, as in the jar.
///
/// On wasm the JS engine's call stack, not linear memory, bounds the interpreter's recursion (each
/// call level polls a chain of nested futures: about 1–3 KB of V8 stack for ordinary recursion, up
/// to about 100 KB for a call in the deepest nesting the parser accepts), and overflowing it traps
/// the instance. So the stack budget of every poll ([`DEFAULT_STACK_BUDGET`]) stands behind this
/// count. Measured with `web/test/depth-probe.mjs` (2026-11-17, Node 25, the count lifted; a
/// shadow-stack measure, the same in every V8 tier): within the 256 KiB budget every recursion
/// shape of the core's `interp_stack.rs` reaches 149 levels or more (149: the heaviest, `nested`,
/// in a debug run; up to 380: `direct` in a Run) and `x = f(n - 1)` inside 10 nested `if` blocks 79
/// (a debug run) or 99, so they stop at this count, at N = 64 as in the jar, in Run and debug runs
/// alike. A call nested more deeply per level meets the budget first and fails below 64 with the
/// same error, naming the depth it reached, where the jar goes on to 64 — and a `loop` costs more
/// per level than an `if`: `return 1 + f(n - 1)` inside 10 nested `loop` blocks stops at 53 (46 in
/// a debug run), `x = f(n - 1)` inside 64 nested `if` blocks at 21 (16), the deepest nesting of
/// each construct at 5 to 23.
pub const DEFAULT_MAX_CALL_DEPTH: u32 = propertee_core::interp::MAX_CALL_DEPTH;

/// The stack budget of every poll (`cfg.stackBudget`, `Execution::set_stack_budget`) on wasm32:
/// the core's `DEFAULT_POLL_STACK_BUDGET` there (asserted equal below), in bytes of the
/// linear-memory shadow stack; `0` turns the guard off. Natively (the crate's tests) the core's
/// native default (none) applies unless the cfg sets one.
///
/// Measured with `web/test/depth-probe.mjs --table` (2026-11-17, Node 25, 24 processes per V8 tier
/// — default, baseline, optimizing — the count lifted) over 17 recursion shapes, from a plain call
/// to one nested in the deepest nesting the parser accepts (129 blocks, loops, arrays, calls or
/// member chains, 194 parens, 389 unary minus, 97 objects, a 392-term sum), each in a Run and a
/// debug run (plus a call through an import): V8 uses about 1.2–2.5 times the shadow stack per call
/// level, and on its default stack every shape ends with the depth error instead of a trap up to
/// a budget of at least 363 KiB (129 nested blocks, a debug run in the optimizing tier, the lowest
/// process: the limit varies by up to about 10% between processes; the lightest shapes reach
/// 1,219 KiB in some processes). 256 KiB keeps a margin of
/// 1.42x for the worst shape and 2.0x or more for plain recursion. On a 500 KB V8 stack
/// (`node --stack-size=500`; some browser workers) plain recursion, and a call nested in 10
/// blocks, still stop cleanly (at the count), but a call nested 64 blocks deep per level, or in
/// the deepest nesting of arrays, objects, call arguments or member chains, can trap: 160 KiB
/// holds every measured shape there (the glue's `SMALL_STACK_BUDGET`).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub const DEFAULT_STACK_BUDGET: u32 = 256 * 1024;

// The wasm crate documents the core's wasm32 defaults: keep them one value.
#[cfg(target_arch = "wasm32")]
const _: () = {
    assert!(DEFAULT_MAX_CALL_DEPTH == propertee_core::interp::DEFAULT_MAX_CALL_DEPTH);
    assert!(DEFAULT_STACK_BUDGET as usize == propertee_core::interp::DEFAULT_POLL_STACK_BUDGET);
};

/// The run's clock.
#[derive(Clone, Debug, PartialEq)]
pub enum ClockConfig {
    /// `performance.now`/`Date.now`/the host zone: SLEEP waits in real time.
    Host,
    /// The core's `VirtualClock`: time stands still while fibers run and jumps to the next SLEEP
    /// deadline when only sleepers remain — deterministic and instant (tests).
    Virtual { wall_base_ms: i64, offset_minutes: i32 },
}

/// Breakpoint lines of imported sources, by source id.
pub type SourceBreakpoints = Vec<(String, Vec<u32>)>;

/// A debug (session) run: the playground's Debug button.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DebugConfig {
    /// Stop before the first statement (Java `Session.eval(source, pauseAtEntry)`).
    pub pause_at_entry: bool,
    /// 1-based breakpoint lines of the entry source.
    pub breakpoints: Vec<u32>,
    /// Breakpoint lines of imported sources, by source id.
    pub source_breakpoints: SourceBreakpoints,
}

impl DebugConfig {
    /// `{"breakpoints":[…], "sourceBreakpoints":{"<id>":[…]}}` (also `pt_run_breakpoints`).
    pub fn parse_breakpoints(o: &Obj, what: &str) -> Result<(Vec<u32>, SourceBreakpoints), String> {
        let f = Fields::new(o, what);
        let lines = f.lines("breakpoints")?;
        let mut by_source = Vec::new();
        if let Some(map) = f.object("sourceBreakpoints")? {
            let what = format!("{what}.sourceBreakpoints");
            let mf = Fields::new(&map, &what);
            for key in map.keys() {
                by_source.push((key.to_string(), mf.lines(key)?));
            }
        }
        Ok((lines, by_source))
    }
}

/// Everything `pt_run_new` needs besides the source.
#[derive(Clone, Debug)]
pub struct RunConfig {
    pub source_id: Option<String>,
    /// Host-injected properties (`-p`, `_PROPS`).
    pub props: Obj,
    /// `_ARGS`.
    pub args: Vec<String>,
    pub hidden_keywords: Vec<String>,
    pub ignored_functions: Vec<String>,
    /// Names served by the host's externals (async `external` requests).
    pub externals: Vec<String>,
    /// Install the host module resolver (`module.resolve` calls); without one `import` fails with
    /// the core's `import requires a module resolver`.
    pub modules: bool,
    /// HTTP builtins over async `http` requests (default); `false` keeps the platform's (none).
    pub http: bool,
    pub loop_limit: Option<u32>,
    pub loop_limit_warns: bool,
    pub file_lines_load_limit: Option<i64>,
    pub file_lines_max_line: Option<i64>,
    pub clock: ClockConfig,
    pub poll_budget: u32,
    /// The user-function call depth limit (at least 1).
    pub max_call_depth: u32,
    /// The stack a poll may use, in bytes (`Execution::set_stack_budget`; `0` = no stack guard);
    /// `None` keeps the core's default (on wasm32 [`DEFAULT_STACK_BUDGET`]).
    pub stack_budget: Option<u32>,
    /// Present for a debug run.
    pub debug: Option<DebugConfig>,
}

impl Default for RunConfig {
    fn default() -> RunConfig {
        RunConfig {
            source_id: None,
            props: Obj::new(),
            args: Vec::new(),
            hidden_keywords: Vec::new(),
            ignored_functions: Vec::new(),
            externals: Vec::new(),
            modules: false,
            http: true,
            loop_limit: None,
            loop_limit_warns: false,
            file_lines_load_limit: None,
            file_lines_max_line: None,
            clock: ClockConfig::Host,
            poll_budget: DEFAULT_POLL_BUDGET,
            max_call_depth: DEFAULT_MAX_CALL_DEPTH,
            stack_budget: None,
            debug: None,
        }
    }
}

impl RunConfig {
    /// Parse `cfg` (an empty or blank text = all defaults).
    pub fn parse(cfg: &str) -> Result<RunConfig, String> {
        let mut c = RunConfig::default();
        if cfg.trim().is_empty() {
            return Ok(c);
        }
        let o = codec::parse_object(cfg, "cfg")?;
        let f = Fields::new(&o, "cfg");
        c.source_id = f.string("sourceId")?.map(str::to_string);
        if let Some(props) = f.object("props")? {
            c.props = props.clone();
        }
        c.args = f.strings("args")?;
        c.hidden_keywords = f.strings("hidden")?;
        c.ignored_functions = f.strings("ignored")?;
        c.externals = f.strings("externals")?;
        c.modules = f.boolean("modules")?.unwrap_or(false);
        c.http = f.boolean("http")?.unwrap_or(true);
        c.loop_limit = f.u32("loopLimit")?;
        c.loop_limit_warns = f.boolean("loopLimitWarns")?.unwrap_or(false);
        c.file_lines_load_limit = f.integer("fileLinesLoadLimit")?;
        c.file_lines_max_line = f.integer("fileLinesMaxLine")?;
        if let Some(budget) = f.u32("pollBudget")? {
            c.poll_budget = budget;
        }
        match f.u32("maxCallDepth")? {
            None => {}
            Some(0) => return Err("cfg.maxCallDepth must be at least 1, got 0".to_string()),
            Some(depth) => c.max_call_depth = depth,
        }
        c.stack_budget = f.u32("stackBudget")?;
        if let Some(clock) = f.value("clock") {
            c.clock = match clock {
                Value::Str(s) if &**s == "host" => ClockConfig::Host,
                Value::Object(co) => {
                    let co = co.snapshot();
                    let cf = Fields::new(&co, "cfg.clock");
                    match cf.string("type")? {
                        Some("virtual") => ClockConfig::Virtual {
                            wall_base_ms: cf.integer("wallBaseMs")?.unwrap_or(0),
                            offset_minutes: match cf.integer("offsetMinutes")? {
                                None => 0,
                                Some(m) => i32::try_from(m).map_err(|_| format!("cfg.clock.offsetMinutes out of range: {m}"))?,
                            },
                        },
                        Some("host") | None => ClockConfig::Host,
                        Some(other) => return Err(format!("cfg.clock.type must be \"host\" or \"virtual\", got \"{other}\"")),
                    }
                }
                other => return Err(format!("cfg.clock must be \"host\" or an object, got {}", codec::kind(other))),
            };
        }
        if let Some(debug) = f.value("debug") {
            c.debug = match debug {
                Value::Bool(false) => None,
                Value::Bool(true) => Some(DebugConfig::default()),
                Value::Object(d) => {
                    let d = d.snapshot();
                    let df = Fields::new(&d, "cfg.debug");
                    let (breakpoints, source_breakpoints) = DebugConfig::parse_breakpoints(&d, "cfg.debug")?;
                    Some(DebugConfig { pause_at_entry: df.boolean("pauseAtEntry")?.unwrap_or(false), breakpoints, source_breakpoints })
                }
                other => return Err(format!("cfg.debug must be a boolean or an object, got {}", codec::kind(other))),
            };
        }
        Ok(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        for text in ["", "  ", "{}"] {
            let c = RunConfig::parse(text).unwrap();
            assert_eq!(c.source_id, None);
            assert!(c.props.is_empty() && c.args.is_empty() && c.externals.is_empty());
            assert!(!c.modules && c.http && !c.loop_limit_warns);
            assert_eq!(c.clock, ClockConfig::Host);
            assert_eq!(c.poll_budget, DEFAULT_POLL_BUDGET);
            assert_eq!(c.max_call_depth, DEFAULT_MAX_CALL_DEPTH);
            assert_eq!(c.stack_budget, None, "the core's default applies");
            assert!(c.debug.is_none());
        }
    }

    #[test]
    fn every_field() {
        let c = RunConfig::parse(
            r#"{"sourceId":"main.tee","props":{"width":100,"name":"t","r":1.5},"args":["a","42"],"hidden":["if"],
                "ignored":["SHELL"],"externals":["GET_BALANCE"],"modules":true,"http":false,"loopLimit":5000,
                "loopLimitWarns":true,"fileLinesLoadLimit":1048576,"fileLinesMaxLine":4096,
                "clock":{"type":"virtual","wallBaseMs":1760000000000,"offsetMinutes":540},"pollBudget":0,"maxCallDepth":2500,"stackBudget":524288,
                "debug":{"pauseAtEntry":true,"breakpoints":[3,9],"sourceBreakpoints":{"module:util.tax.2":[2]}},
                "future":"ignored"}"#,
        )
        .unwrap();
        assert_eq!(c.source_id.as_deref(), Some("main.tee"));
        assert!(matches!(c.props.get("width"), Some(Value::Int(100))));
        assert!(matches!(c.props.get("r"), Some(Value::Dec(_))));
        assert_eq!(c.args, vec!["a", "42"]);
        assert_eq!(c.hidden_keywords, vec!["if"]);
        assert_eq!(c.ignored_functions, vec!["SHELL"]);
        assert_eq!(c.externals, vec!["GET_BALANCE"]);
        assert!(c.modules && !c.http && c.loop_limit_warns);
        assert_eq!(c.loop_limit, Some(5000));
        assert_eq!((c.file_lines_load_limit, c.file_lines_max_line), (Some(1_048_576), Some(4096)));
        assert_eq!(c.clock, ClockConfig::Virtual { wall_base_ms: 1_760_000_000_000, offset_minutes: 540 });
        assert_eq!(c.poll_budget, 0);
        assert_eq!(c.max_call_depth, 2500);
        assert_eq!(c.stack_budget, Some(524_288));
        assert_eq!(RunConfig::parse(r#"{"stackBudget":0}"#).unwrap().stack_budget, Some(0), "0 = no stack guard");
        assert_eq!(
            c.debug,
            Some(DebugConfig {
                pause_at_entry: true,
                breakpoints: vec![3, 9],
                source_breakpoints: vec![("module:util.tax.2".to_string(), vec![2])]
            })
        );
        assert_eq!(RunConfig::parse(r#"{"debug":true}"#).unwrap().debug, Some(DebugConfig::default()));
        assert_eq!(RunConfig::parse(r#"{"debug":false}"#).unwrap().debug, None);
        assert_eq!(RunConfig::parse(r#"{"clock":"host"}"#).unwrap().clock, ClockConfig::Host);
    }

    #[test]
    fn wrong_types_name_the_key() {
        for (cfg, want) in [
            ("[]", "cfg must be a JSON object, got array"),
            (r#"{"props":[1]}"#, "cfg.props must be an object, got array"),
            (r#"{"args":"a"}"#, "cfg.args must be an array, got string"),
            (r#"{"args":[1]}"#, "cfg.args must be an array of strings, got a number element"),
            (r#"{"modules":"yes"}"#, "cfg.modules must be a boolean, got string"),
            (r#"{"loopLimit":-1}"#, "cfg.loopLimit must be between 0 and 4294967295, got -1"),
            (r#"{"pollBudget":1.5}"#, "cfg.pollBudget must be a whole number, got number"),
            (r#"{"maxCallDepth":0}"#, "cfg.maxCallDepth must be at least 1, got 0"),
            (r#"{"maxCallDepth":-5}"#, "cfg.maxCallDepth must be between 0 and 4294967295, got -5"),
            (r#"{"stackBudget":-1}"#, "cfg.stackBudget must be between 0 and 4294967295, got -1"),
            (r#"{"stackBudget":1e10}"#, "cfg.stackBudget must be between 0 and 4294967295, got 10000000000"),
            (r#"{"stackBudget":"big"}"#, "cfg.stackBudget must be a whole number, got string"),
            (r#"{"clock":3}"#, "cfg.clock must be \"host\" or an object, got number"),
            (r#"{"clock":{"type":"warp"}}"#, "cfg.clock.type must be \"host\" or \"virtual\", got \"warp\""),
            (r#"{"debug":{"breakpoints":[0]}}"#, "cfg.debug.breakpoints must be an array of line numbers (>= 1)"),
            (r#"{"debug":{"sourceBreakpoints":{"m":["x"]}}}"#, "cfg.debug.sourceBreakpoints.m must be an array of line numbers (>= 1)"),
            (r#"{"debug":"on"}"#, "cfg.debug must be a boolean or an object, got string"),
        ] {
            assert_eq!(RunConfig::parse(cfg).unwrap_err(), want, "{cfg}");
        }
        assert!(RunConfig::parse("{").is_err());
    }
}
