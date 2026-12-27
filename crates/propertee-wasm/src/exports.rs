//! The safe side of every export ([`crate::abi`] only converts pointers): engine assembly for a
//! run, the poll codes, the outcome JSON (ABI.md §Outcome).

use crate::bridge::lock;
use crate::codec::{self, quoted};
use crate::config::{ClockConfig, DebugConfig, RunConfig};
use crate::debugger::WebDebugger;
use crate::platform::{HostClock, WebPlatform, WebResolver};
use crate::random::HostRng;
use crate::runs::{self, Checkout, Driver, Finished};
use crate::{abi, externals, http, random, validate as check};
use propertee_core::builtin::Kind;
use propertee_core::coop::{AbortHandle, Clock, Step, VirtualClock};
use propertee_core::interp::{Breakpoints, Engine, Outcome, Session, Sink};
use propertee_core::value::Value;
use propertee_core::{EngineError, HandlerOutcome, TeeError};
use std::fmt::Write as _;
use std::sync::Arc;

pub use crate::runs::{ABORTED, DONE, ERR_HANDLE, ERR_INPUT, WAIT_HOST, YIELD};

/// The ABI revision (`pt_version().abi`); bumped on any incompatible change of ABI.md. Revision 2
/// (spec v0.37.0): every column the engine hands the host counts from 1.
pub const ABI_VERSION: u32 = 2;

/// `pt_version`.
pub fn version() -> String {
    format!(
        "{{\"version\":{},\"specVersion\":{},\"javaBaseline\":{},\"abi\":{ABI_VERSION}}}",
        quoted(propertee_core::VERSION),
        quoted(propertee_core::SPEC_VERSION),
        quoted(propertee_core::JAVA_BASELINE)
    )
}

/// `pt_validate`.
pub fn validate(source: &str, cfg: &str) -> Result<String, String> {
    let cfg = check::ValidateConfig::parse(cfg)?;
    Ok(check::report(source, &cfg))
}

// ---- outcome JSON ----------------------------------------------------------------------------

/// A JSON number field that may be absent (`-1` = positionless → `null`).
fn position(n: i32) -> String {
    if n < 0 {
        "null".to_string()
    } else {
        n.to_string()
    }
}

/// `{"kind":"runtime",…}` of a runtime error (`positioned` = what the CLI prints after
/// `Runtime error: `). The column counts from 1, as the report and the error an `onerror` block names give it (spec
/// v0.37.0).
fn runtime_error(e: &TeeError) -> String {
    let source = e.source_id.as_deref().map_or_else(|| "null".to_string(), quoted);
    format!(
        "{{\"kind\":\"runtime\",\"message\":{},\"positioned\":{},\"line\":{},\"column\":{},\"sourceId\":{source}}}",
        quoted(&e.message),
        quoted(&e.positioned()),
        position(e.line),
        position(e.column())
    )
}

/// The `error` object of a failed run. Columns count from 1 (spec v0.37.0): a syntax error's
/// as its message gives it, a runtime error's as its report does.
pub fn error_json(e: &EngineError) -> String {
    match e {
        EngineError::Syntax(s) => format!(
            "{{\"kind\":\"syntax\",\"message\":{},\"line\":{},\"column\":{},\"sourceId\":{},\"atEof\":{}}}",
            quoted(&s.message),
            s.line,
            s.col.saturating_add(1),
            quoted(&s.source_id),
            s.at_eof
        ),
        EngineError::Runtime(t) | EngineError::Handled { error: t, .. } => runtime_error(t),
        EngineError::Aborted => format!("{{\"kind\":\"aborted\",\"message\":{}}}", quoted(&e.to_string())),
        EngineError::DebugQuit => format!("{{\"kind\":\"debugQuit\",\"message\":{}}}", quoted(&e.to_string())),
    }
}

/// The `handler` object of a failed run whose `onerror` handler ran (spec v0.37.0; Java
/// `HandlerOutcome`): `kind` `returned`, `failed` or `stopped`, `value` what the handler returned
/// (`{}` when it failed or was stopped) and, for `failed`, `error`, the error that ended it (the
/// `error` shape of a runtime error). A returned value is materialized, so writing it reads no
/// file; one that still cannot be written (it would contain itself) is reported as the handler's
/// failure with that error, so the outcome stays JSON and the run's error stays the original.
fn handler_json(h: &HandlerOutcome) -> String {
    let (kind, failure) = match h {
        HandlerOutcome::Returned(_) => ("returned", None),
        HandlerOutcome::Failed(e) => ("failed", Some(e.clone())),
        HandlerOutcome::Stopped => ("stopped", None),
    };
    let mut value = String::new();
    let (kind, failure) = match codec::write_json(&h.value(), &mut value) {
        Ok(()) => (kind, failure),
        Err(e) => {
            value = "{}".to_string();
            ("failed", Some(e))
        }
    };
    match failure {
        Some(e) => format!("{{\"kind\":\"{kind}\",\"value\":{value},\"error\":{}}}", runtime_error(&e)),
        None => format!("{{\"kind\":\"{kind}\",\"value\":{value}}}"),
    }
}

/// A failed run's outcome and final poll code: `{"ok":false,"error":…}`, with `"handler":…`
/// beside the error when the script's `onerror` handler ran. That error was reported before the
/// handler started, as the line `Runtime error: <positioned>` on the run's `err` sink (the engine
/// has no failure reporter here), so a host that shows a run's error itself skips one with
/// `handler`.
pub fn failed(e: &EngineError) -> Finished {
    let code = if matches!(e, EngineError::Aborted) { ABORTED } else { DONE };
    let outcome = match e {
        EngineError::Handled { handler, .. } => {
            format!("{{\"ok\":false,\"error\":{},\"handler\":{}}}", error_json(e), handler_json(handler))
        }
        _ => format!("{{\"ok\":false,\"error\":{}}}", error_json(e)),
    };
    Finished { code, outcome }
}

/// A completed run's outcome: `result` is [`Outcome::result`] (the top-level `return` value, else
/// the `result` global, else `{}`).
pub fn completed(o: &Outcome) -> Finished {
    let encoded = o.result().and_then(|result| {
        let mut s = String::from("{\"ok\":true,\"result\":");
        codec::write_json(&result, &mut s)?;
        s.push_str(",\"returnValue\":");
        codec::write_json(&o.return_value, &mut s)?;
        let _ = write!(s, ",\"hasExplicitReturn\":{}}}", o.has_explicit_return);
        Ok(s)
    });
    match encoded {
        Ok(outcome) => Finished { code: DONE, outcome },
        Err(e) => failed(&EngineError::Runtime(e)),
    }
}

/// A debug run's result (a session has no `Outcome`): the echo value — a top-level `return`'s or
/// a trailing bare expression's (propertee-js shows the same) — unless it is the plain `{}`
/// "nothing" (what PRINT and bare `return` give; `null`, the same value written out, is shown),
/// then the `result` global, else `{}`.
pub fn debug_result(echo: Option<&Value>, result_global: Option<&Value>) -> Value {
    let nothing = |v: &Value| matches!(v, Value::Object(o) if o.is_empty() && !o.is_result());
    match (echo, result_global) {
        (Some(v), _) if !nothing(v) => v.clone(),
        (_, Some(g)) => g.clone(),
        (Some(v), None) => v.clone(),
        (None, None) => Value::empty_object(),
    }
}

/// A completed debug run's outcome.
pub fn completed_debug(echo: Option<&Value>, result_global: Option<&Value>) -> Finished {
    let result = debug_result(echo, result_global);
    let encoded = (|| -> Result<String, TeeError> {
        let mut s = String::from("{\"ok\":true,\"result\":");
        codec::write_json(&result.materialize()?, &mut s)?;
        s.push_str(",\"echo\":");
        match echo {
            Some(v) => codec::write_json(&v.materialize()?, &mut s)?,
            None => s.push_str("null"),
        }
        s.push('}');
        Ok(s)
    })();
    match encoded {
        Ok(outcome) => Finished { code: DONE, outcome },
        Err(e) => failed(&EngineError::Runtime(e)),
    }
}

// ---- runs ------------------------------------------------------------------------------------

fn sinks(h: u32) -> (Sink, Sink) {
    (Box::new(move |line: &str| abi::host_out(h, line)), Box::new(move |line: &str| abi::host_err(h, line)))
}

/// The engine of run `h` under `cfg` (`Err` = a host configuration error, e.g. an external named
/// `PRINT`).
fn engine_for(h: u32, bridge: &Arc<crate::bridge::Bridge>, cfg: &RunConfig) -> Result<Engine, String> {
    let mut e = Engine::new();
    e.set_platform(Arc::new(WebPlatform::new(h)));
    let clock: Arc<dyn Clock> = match cfg.clock {
        ClockConfig::Host => Arc::new(HostClock),
        ClockConfig::Virtual { wall_base_ms, offset_minutes } => Arc::new(VirtualClock::new(wall_base_ms, offset_minutes)),
    };
    e.set_clock(clock);
    if let Some(id) = &cfg.source_id {
        e.set_source_id(id);
    }
    e.set_args(cfg.args.clone());
    if let Some(limit) = cfg.loop_limit {
        e.set_loop_limit(limit);
    }
    e.set_loop_limit_warns(cfg.loop_limit_warns);
    e.set_hidden_keywords(cfg.hidden_keywords.iter().cloned());
    e.set_ignored_functions(cfg.ignored_functions.iter().cloned());
    if cfg.file_lines_load_limit.is_some() || cfg.file_lines_max_line.is_some() {
        e.set_file_lines_limits(cfg.file_lines_load_limit.unwrap_or(0), cfg.file_lines_max_line.unwrap_or(0));
    }
    if cfg.modules {
        e.set_module_resolver(Some(Arc::new(WebResolver::new(h))));
    }
    e.register_builtin("RANDOM", Kind::Pure, random::builtin(HostRng::from_host()))?;
    if cfg.http {
        for name in http::NAMES {
            e.register_builtin_async(name, http::builtin(name, Arc::clone(bridge)))?;
        }
    }
    e.set_builtins_leave_arguments(true); // these two only read what they are given
    for name in &cfg.externals {
        e.register_external_future(name, externals::external(name, Arc::clone(bridge)))?;
    }
    // the JS engine's call stack, not linear memory, bounds the recursion (config.rs)
    e.set_max_call_depth(cfg.max_call_depth);
    Ok(e)
}

/// Replace a session's live breakpoints.
fn set_breakpoints(session: &Session, lines: &[u32], by_source: &[(String, Vec<u32>)]) {
    fn replace(set: &Breakpoints, lines: &[u32]) {
        let mut s = lock(set);
        s.clear();
        s.extend(lines.iter().copied());
    }
    replace(&session.debug_breakpoints(), lines);
    for (source, lines) in by_source {
        replace(&session.debug_breakpoints_for(source), lines);
    }
}

/// Start the run: `Ok` = ready to poll, `Err` = finished at once (syntax error, load-time
/// rejection, import failure).
fn start(h: u32, bridge: &Arc<crate::bridge::Bridge>, engine: &Engine, source: &str, cfg: &RunConfig) -> Result<(Driver, AbortHandle), EngineError> {
    let (out, err) = sinks(h);
    match &cfg.debug {
        None => {
            let mut exec = engine.start(source, &cfg.props, out, err)?;
            exec.set_poll_budget(cfg.poll_budget);
            if let Some(bytes) = cfg.stack_budget {
                exec.set_stack_budget(bytes as usize);
            }
            let abort = exec.abort_handle();
            Ok((Driver::Exec(exec), abort))
        }
        Some(DebugConfig { pause_at_entry, breakpoints, source_breakpoints }) => {
            let mut session = engine.session(&cfg.props, out, err);
            session.set_debug_handler(Some(Box::new(WebDebugger::new(Arc::clone(bridge)))));
            set_breakpoints(&session, breakpoints, source_breakpoints);
            let mut eval = session.start_eval(source, *pause_at_entry)?;
            eval.set_poll_budget(cfg.poll_budget);
            if let Some(bytes) = cfg.stack_budget {
                eval.set_stack_budget(bytes as usize);
            }
            let abort = eval.abort_handle();
            Ok((Driver::Debug { session: Box::new(session), eval }, abort))
        }
    }
}

/// `pt_run_new`: `Ok(handle)`; `Err(message)` for a malformed configuration.
pub fn run_new(source: &str, cfg: &str) -> Result<u32, String> {
    let cfg = RunConfig::parse(cfg)?;
    let (h, bridge) = runs::reserve();
    #[cfg(not(target_arch = "wasm32"))]
    crate::native_host::bind(h);
    let engine = match engine_for(h, &bridge, &cfg) {
        Ok(engine) => engine,
        Err(message) => {
            runs::release(h);
            return Err(message);
        }
    };
    match start(h, &bridge, &engine, source, &cfg) {
        Ok((driver, abort)) => runs::install(h, driver, abort),
        Err(e) => runs::finish_now(h, failed(&e)),
    }
    Ok(h)
}

/// The poll code of a step that did not finish the run.
fn step_code(step: Step) -> i32 {
    match step {
        Step::Done => DONE,
        Step::Sleep(0) => YIELD,
        Step::Sleep(ms) => i32::try_from(ms).unwrap_or(i32::MAX),
        Step::WaitHost => WAIT_HOST,
    }
}

/// Finish a driver whose poll returned `Step::Done`.
fn finish_driver(driver: Driver) -> Finished {
    match driver {
        Driver::Exec(exec) => match exec.finish() {
            Ok(outcome) => completed(&outcome),
            Err(e) => failed(&e),
        },
        Driver::Debug { session, eval } => match eval.finish() {
            Ok(echo) => {
                let globals = session.globals();
                completed_debug(echo.as_ref(), globals.get("result"))
            }
            Err(e) => failed(&e),
        },
    }
}

/// `pt_run_poll`.
pub fn run_poll(h: u32) -> i32 {
    let mut driver = match runs::checkout(h) {
        Checkout::Driver(d) => d,
        Checkout::Code(code) => return code,
    };
    match driver.poll() {
        Step::Done => {
            let finished = finish_driver(*driver);
            let code = finished.code;
            runs::finish(h, finished);
            code
        }
        step => {
            runs::checkin(h, driver);
            step_code(step)
        }
    }
}

/// `pt_run_outcome`.
pub fn run_outcome(h: u32) -> Result<String, i32> {
    runs::outcome(h)
}

/// `pt_host_complete`.
pub fn host_complete(h: u32, req: u32, ok: bool, payload: &[u8]) -> i32 {
    match runs::bridge(h) {
        None => ERR_HANDLE,
        Some(bridge) => i32::from(bridge.complete(req, ok, payload)),
    }
}

/// `pt_run_abort`.
pub fn run_abort(h: u32) -> i32 {
    match runs::abort_handle(h) {
        None => ERR_HANDLE,
        Some(abort) => {
            abort.abort();
            1
        }
    }
}

/// `pt_run_free`.
pub fn run_free(h: u32) -> i32 {
    runs::free(h)
}

/// `pt_run_breakpoints`: `Ok(code)`; `Err(message)` for malformed JSON.
pub fn run_breakpoints(h: u32, json: &str) -> Result<i32, String> {
    let o = codec::parse_object(json, "breakpoints")?;
    let (lines, by_source) = DebugConfig::parse_breakpoints(&o, "breakpoints")?;
    Ok(match runs::with_session(h, |session| set_breakpoints(session, &lines, &by_source)) {
        Ok(()) => 1,
        Err(code) => code,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use propertee_core::error::SyntaxError;
    use propertee_core::value::Obj;

    #[test]
    fn version_json() {
        assert_eq!(
            version(),
            format!(
                "{{\"version\":\"{}\",\"specVersion\":\"{}\",\"javaBaseline\":\"{}\",\"abi\":2}}",
                propertee_core::VERSION,
                propertee_core::SPEC_VERSION,
                propertee_core::JAVA_BASELINE
            )
        );
    }

    /// Columns count from 1 (spec v0.37.0): the syntax error's as its message gives it, the
    /// runtime error's as its report does; `TeeError::col` keeps ANTLR's count from 0.
    #[test]
    fn error_outcomes() {
        let syntax = EngineError::Syntax(SyntaxError {
            message: "syntax error at 2:1 - mismatched input '<EOF>'".into(),
            at_eof: true,
            source_id: "main.tee".into(),
            line: 2,
            col: 0,
        });
        assert_eq!(
            failed(&syntax),
            Finished {
                code: DONE,
                outcome: r#"{"ok":false,"error":{"kind":"syntax","message":"syntax error at 2:1 - mismatched input '<EOF>'","line":2,"column":1,"sourceId":"main.tee","atEof":true}}"#.into()
            }
        );
        let runtime = EngineError::Runtime(TeeError::at("Division by zero", 3, 4));
        assert_eq!(
            failed(&runtime).outcome,
            r#"{"ok":false,"error":{"kind":"runtime","message":"Division by zero","positioned":"Runtime Error at line 3:5: Division by zero","line":3,"column":5,"sourceId":null}}"#
        );
        let positionless = EngineError::Runtime(TeeError::new("x is NaN, which ProperTee numbers cannot represent"));
        assert!(failed(&positionless).outcome.contains(r#""positioned":"Runtime Error: x is NaN, which ProperTee numbers cannot represent","line":null,"column":null"#));
        let module = EngineError::Runtime(TeeError::at_source("boom", Some("module:util.tax.2".into()), 5, 0));
        assert!(failed(&module).outcome.contains(r#""positioned":"Runtime Error at module:util.tax.2 line 5:1: boom","line":5,"column":1,"sourceId":"module:util.tax.2""#));
        assert_eq!(failed(&EngineError::Aborted), Finished { code: ABORTED, outcome: r#"{"ok":false,"error":{"kind":"aborted","message":"Run aborted"}}"#.into() });
        assert_eq!(
            failed(&EngineError::DebugQuit).outcome,
            r#"{"ok":false,"error":{"kind":"debugQuit","message":"Run aborted from the debugger"}}"#
        );
    }

    /// A failure after which the `onerror` handler ran: the original error, unchanged in shape,
    /// and beside it how the handler ended (Java `HandlerOutcome`).
    #[test]
    fn handled_outcomes() {
        let error = TeeError::at("SUBSTRING() start must be an integer of 1 or more", 15, 12);
        let handled = |handler| failed(&EngineError::Handled { error: error.clone(), handler });
        let original = r#"{"ok":false,"error":{"kind":"runtime","message":"SUBSTRING() start must be an integer of 1 or more","positioned":"Runtime Error at line 15:13: SUBSTRING() start must be an integer of 1 or more","line":15,"column":13,"sourceId":null},"handler":"#;
        let mut value = Obj::new();
        value.insert("failed", Value::Bool(true));
        value.insert("10", Value::Int(10));
        value.insert("2", Value::Dec(0.5));
        let returned = handled(HandlerOutcome::Returned(Value::object(value)));
        assert_eq!(returned.code, DONE);
        assert_eq!(returned.outcome, format!(r#"{original}{{"kind":"returned","value":{{"failed":true,"10":10,"2":0.5}}}}}}"#));
        let nothing = handled(HandlerOutcome::Returned(Value::empty_object()));
        assert_eq!(nothing.outcome, format!(r#"{original}{{"kind":"returned","value":{{}}}}}}"#));
        let failed_in_handler = handled(HandlerOutcome::Failed(TeeError::at("Property 'missing' does not exist", 5, 10)));
        assert_eq!(
            failed_in_handler.outcome,
            format!(
                r#"{original}{{"kind":"failed","value":{{}},"error":{{"kind":"runtime","message":"Property 'missing' does not exist","positioned":"Runtime Error at line 5:11: Property 'missing' does not exist","line":5,"column":11,"sourceId":null}}}}}}"#
            )
        );
        let stopped = handled(HandlerOutcome::Stopped);
        assert_eq!(stopped.outcome, format!(r#"{original}{{"kind":"stopped","value":{{}}}}}}"#));
        // a value that cannot be written (it contains itself): the handler's failure, with why
        let looped = Value::array(vec![Value::Int(1)]);
        if let Value::Array(a) = &looped {
            a.push(looped.clone()).unwrap();
        }
        let unwritable = handled(HandlerOutcome::Returned(looped));
        assert!(unwritable.outcome.starts_with(&format!(r#"{original}{{"kind":"failed","value":{{}},"error":{{"kind":"runtime","message":"The value contains itself""#)), "{}", unwritable.outcome);
    }

    #[test]
    fn completed_outcomes() {
        // `return {"a": 1}` (reference: --result-only prints {"a":1})
        let mut ret = Obj::new();
        ret.insert("a", Value::Int(1));
        let o = Outcome { has_explicit_return: true, return_value: Value::object(ret), globals: Obj::new() };
        assert_eq!(completed(&o).outcome, r#"{"ok":true,"result":{"a":1},"returnValue":{"a":1},"hasExplicitReturn":true}"#);
        // the `result` global
        let mut globals = Obj::new();
        globals.insert("result", Value::array(vec![Value::Dec(1e21), Value::Dec(-0.0)]));
        let o = Outcome { has_explicit_return: false, return_value: Value::empty_object(), globals };
        assert_eq!(completed(&o).outcome, r#"{"ok":true,"result":[1e+21,0],"returnValue":{},"hasExplicitReturn":false}"#);
        // neither
        let o = Outcome { has_explicit_return: false, return_value: Value::empty_object(), globals: Obj::new() };
        assert_eq!(completed(&o).outcome, r#"{"ok":true,"result":{},"returnValue":{},"hasExplicitReturn":false}"#);
    }

    #[test]
    fn debug_results() {
        let empty = Value::empty_object();
        let three = Value::Int(3);
        let g = Value::from("g");
        assert!(matches!(debug_result(Some(&three), Some(&g)), Value::Int(3)));
        assert!(matches!(debug_result(Some(&empty), Some(&g)), Value::Str(_)));
        assert!(matches!(debug_result(None, Some(&g)), Value::Str(_)));
        assert!(matches!(debug_result(Some(&empty), None), Value::Object(_)));
        assert!(matches!(debug_result(None, None), Value::Object(_)));
        // an empty genuine Result is a value, not "nothing"
        let r = propertee_core::value::result::ok(Value::Int(1));
        assert!(debug_result(Some(&r), Some(&g)).is_result());
        assert_eq!(completed_debug(Some(&three), None).outcome, r#"{"ok":true,"result":3,"echo":3}"#);
        assert_eq!(completed_debug(None, None).outcome, r#"{"ok":true,"result":{},"echo":null}"#);
    }

    #[test]
    fn step_codes() {
        assert_eq!(step_code(Step::Sleep(0)), YIELD);
        assert_eq!(step_code(Step::Sleep(25)), 25);
        assert_eq!(step_code(Step::Sleep(u64::MAX)), i32::MAX);
        assert_eq!(step_code(Step::WaitHost), WAIT_HOST);
    }

    #[test]
    fn malformed_configuration_is_reported_before_any_engine_work() {
        assert_eq!(run_new("PRINT(1)", "[]").unwrap_err(), "cfg must be a JSON object, got array");
        assert_eq!(run_new("PRINT(1)", r#"{"args":[1]}"#).unwrap_err(), "cfg.args must be an array of strings, got a number element");
        assert!(validate("x = 1", "{\"hidden\":3}").is_err());
        assert_eq!(run_breakpoints(1, "[]").unwrap_err(), "breakpoints must be a JSON object, got array");
        assert_eq!(run_breakpoints(u32::MAX - 7, "{\"breakpoints\":[2]}").unwrap(), ERR_HANDLE);
    }

    #[test]
    fn unknown_handles() {
        let h = u32::MAX - 3;
        assert_eq!(run_poll(h), ERR_HANDLE);
        assert_eq!(run_outcome(h), Err(ERR_HANDLE));
        assert_eq!(host_complete(h, 1, true, b"x"), ERR_HANDLE);
        assert_eq!(run_abort(h), ERR_HANDLE);
        assert_eq!(run_free(h), ERR_HANDLE);
    }
}
