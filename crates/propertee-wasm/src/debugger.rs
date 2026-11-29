//! The playground debugger (docs/PORTING_PLAN.ko.md §3.8): a [`DebugHandler`] that snapshots the
//! paused frame into a `debug` host request and resumes when the host answers — the fiber keeps
//! the baton meanwhile (`BreakReply::Later`, the all-stop freeze), so `pt_run_poll` reports
//! "wait host" until the UI clicks Step/Continue/Stop.
//!
//! Request: `{"kind":"debug","snapshot":{reason, threadId, threadName, sourceId, line, column,
//! statement, callStack:[{function,sourceId,line,column}], returns:[{function,value}], vars,
//! globals}}` — `vars` is the innermost local frame (empty at top level, where the locals are the
//! globals). Lines and columns count from 1, as the jar's debugger shows them (`at line 5:1`,
//! spec v0.37.0; the core's frames keep ANTLR's column from 0). Values are PT-JSON, except that
//! a pause reads no file: a `FILE_LINES` array not
//! read yet shows as `"<lines of 'PATH', not read yet>"` ([`codec::unread_marker`]) and stays
//! unread, so the run goes on as it would without the pause (the jar's debugger reads one only
//! when asked for the variables, in place); a value that cannot be written (one that contains
//! itself) shows as `"<unreadable: message>"`. Completion: `continue`, `step_into`, `step_over`,
//! `step_out` or `quit` (anything else, or a host error, continues). Evaluating expressions in the
//! frame is not offered on wasm (§8.2-5).

use crate::bridge::Bridge;
use crate::codec::{self, quoted};
use propertee_core::interp::{BreakReason, BreakReply, DebugCommand, DebugFrame, DebugHandler};
use propertee_core::value::{Obj, Value};
use std::fmt::Write as _;
use std::sync::Arc;

/// The handler of one debug run.
pub struct WebDebugger {
    bridge: Arc<Bridge>,
}

impl WebDebugger {
    pub(crate) fn new(bridge: Arc<Bridge>) -> WebDebugger {
        WebDebugger { bridge }
    }
}

/// The answer text as a command.
pub fn command(answer: &str) -> DebugCommand {
    match answer.trim() {
        "step_into" | "step" | "stepIn" => DebugCommand::StepInto,
        "step_over" | "next" => DebugCommand::StepOver,
        "step_out" | "return" | "stepOut" => DebugCommand::StepOut,
        "quit" | "stop" => DebugCommand::Quit,
        _ => DebugCommand::Continue,
    }
}

fn reason(r: BreakReason) -> &'static str {
    match r {
        BreakReason::DebugStatement => "debug",
        BreakReason::Step => "step",
        BreakReason::Breakpoint => "breakpoint",
    }
}

/// One value (reading no file), or a marker string when it cannot be written.
fn value_json(v: &Value, out: &mut String) {
    let mut one = String::new();
    match codec::write_json_unread(v, &mut one) {
        Ok(()) => out.push_str(&one),
        Err(e) => codec::quote(&format!("<unreadable: {}>", e.message), out),
    }
}

fn scope_json(o: &Obj, out: &mut String) {
    out.push('{');
    for (i, (k, v)) in o.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        codec::quote(k, out);
        out.push(':');
        value_json(v, out);
    }
    out.push('}');
}

/// The snapshot JSON of a paused frame (columns from 1).
pub fn snapshot(frame: &dyn DebugFrame) -> String {
    let mut s = String::with_capacity(256);
    let _ = write!(
        s,
        "{{\"reason\":\"{}\",\"threadId\":{},\"threadName\":{},\"sourceId\":{},\"line\":{},\"column\":{},\"statement\":{},\"callStack\":[",
        reason(frame.reason()),
        frame.thread_id(),
        quoted(frame.thread_name()),
        quoted(frame.source_id()),
        frame.line(),
        u64::from(frame.column()) + 1,
        quoted(&frame.statement_text())
    );
    for (i, site) in frame.call_stack().iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        let _ = write!(
            s,
            "{{\"function\":{},\"sourceId\":{},\"line\":{},\"column\":{}}}",
            quoted(&site.function),
            quoted(&site.source_id),
            site.line,
            u64::from(site.column) + 1
        );
    }
    s.push_str("],\"returns\":[");
    for (i, ret) in frame.returns().iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str("{\"function\":");
        codec::quote(&ret.function, &mut s);
        s.push_str(",\"value\":");
        value_json(&ret.value, &mut s);
        s.push('}');
    }
    s.push_str("],\"vars\":");
    scope_json(&frame.locals(), &mut s);
    s.push_str(",\"globals\":");
    scope_json(&frame.globals(), &mut s);
    s.push('}');
    s
}

impl DebugHandler for WebDebugger {
    fn on_break(&mut self, frame: &mut dyn DebugFrame) -> BreakReply {
        let request = format!("{{\"kind\":\"debug\",\"snapshot\":{}}}", snapshot(frame));
        let reply = self.bridge.request("debug", &request);
        BreakReply::Later(Box::pin(async move {
            match reply.await {
                Ok(answer) => command(&codec::text(&answer)),
                Err(_) => DebugCommand::Continue,
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::lock;
    use crate::bridge::tests::{poll_once, test_handle, Recorder};
    use crate::native_host;
    use propertee_core::interp::{DebugCallSite, DebugReturn, EvalError};
    use std::task::Poll;

    struct Frame {
        locals: Obj,
        globals: Obj,
        returns: Vec<DebugReturn>,
    }

    impl DebugFrame for Frame {
        fn reason(&self) -> BreakReason {
            BreakReason::Step
        }
        fn returns(&self) -> &[DebugReturn] {
            &self.returns
        }
        fn thread_id(&self) -> i32 {
            2
        }
        fn thread_name(&self) -> &str {
            "worker"
        }
        fn source_id(&self) -> &str {
            "<memory>"
        }
        fn line(&self) -> u32 {
            7
        }
        fn column(&self) -> u32 {
            4
        }
        fn statement_text(&self) -> String {
            "x = \"a\" …".to_string()
        }
        fn source_text(&self) -> String {
            String::new()
        }
        fn call_stack(&self) -> Vec<DebugCallSite> {
            vec![DebugCallSite { function: "worker".into(), source_id: "<memory>".into(), line: 3, column: 10 }]
        }
        fn eval(&mut self, _source: &str) -> Result<Option<Value>, EvalError> {
            Ok(None)
        }
        fn locals(&self) -> Obj {
            self.locals.clone()
        }
        fn globals(&self) -> Obj {
            self.globals.clone()
        }
    }

    fn frame() -> Frame {
        let mut locals = Obj::new();
        locals.insert("n", Value::Int(3));
        locals.insert("list", Value::array(vec![Value::Dec(1.5), Value::Null]));
        let mut globals = Obj::new();
        globals.insert("g", Value::from("v"));
        Frame { locals, globals, returns: vec![DebugReturn { function: "f".into(), value: Value::Bool(true) }] }
    }

    #[test]
    fn snapshot_shape() {
        assert_eq!(
            snapshot(&frame()),
            concat!(
                r#"{"reason":"step","threadId":2,"threadName":"worker","sourceId":"<memory>","line":7,"column":5,"#,
                r#""statement":"x = \"a\" …","callStack":[{"function":"worker","sourceId":"<memory>","line":3,"column":11}],"#,
                r#""returns":[{"function":"f","value":true}],"vars":{"n":3,"list":[1.5,null]},"globals":{"g":"v"}}"#
            )
        );
    }

    #[test]
    fn commands() {
        assert_eq!(command("continue"), DebugCommand::Continue);
        assert_eq!(command("step_into"), DebugCommand::StepInto);
        assert_eq!(command(" step_over\n"), DebugCommand::StepOver);
        assert_eq!(command("step_out"), DebugCommand::StepOut);
        assert_eq!(command("quit"), DebugCommand::Quit);
        assert_eq!(command("bogus"), DebugCommand::Continue);
    }

    #[test]
    fn breaks_wait_for_the_host_answer() {
        let h = test_handle();
        let host = Arc::new(Recorder::default());
        native_host::install(h, host.clone());
        let bridge = Bridge::new(h);
        let mut handler = WebDebugger::new(bridge.clone());
        let mut f = frame();
        let BreakReply::Later(mut fut) = handler.on_break(&mut f) else {
            panic!("the web debugger always answers later");
        };
        assert!(poll_once(&mut fut).0.is_pending());
        let (req, json) = lock(&host.requests)[0].clone();
        assert!(json.starts_with("{\"kind\":\"debug\",\"snapshot\":{\"reason\":\"step\""), "{json}");
        assert!(bridge.complete(req, true, b"step_over"));
        assert_eq!(poll_once(&mut fut).0, Poll::Ready(DebugCommand::StepOver));
        // a host error continues
        let BreakReply::Later(mut fut) = handler.on_break(&mut f) else { unreachable!() };
        assert!(poll_once(&mut fut).0.is_pending());
        let req = bridge.pending()[0];
        bridge.complete(req, false, b"ui gone");
        assert_eq!(poll_once(&mut fut).0, Poll::Ready(DebugCommand::Continue));
        native_host::remove(h);
    }
}
