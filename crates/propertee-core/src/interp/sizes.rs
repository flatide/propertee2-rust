//! Regression guard for the interpreter's future sizes (docs/PORTING_PLAN.ko.md §7): the boxed
//! futures of the recursion path are allocated per statement/expression/call, and their state
//! machines grow silently when an `async` body gains a big local or an inline sub-future.

use super::context::ExecContext;
use super::core::{builtin_props, Config, Sinks};
use super::Interp;
use crate::ast::{ExprKind, StmtKind};
use crate::builtin::{Builtins, BuiltinsConfig};
use crate::coop::{Run, VirtualClock};
use crate::value::Obj;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

const SRC: &str = "function f(n) do\n    return n\nend\nx = f(1)\nif x == 1 then\n    x = 2\nend\nreturn 1 + f(2)\nloop i in [1] do\nend\nloop x < 0 do\nend\nmulti r do\n    thread a: f(1)\nmonitor 5\n    y = 1\nend\n";

/// `(name, size)` of each measured future.
fn measure() -> Vec<(&'static str, usize)> {
    let program = Arc::new(crate::parser::parse(SRC, "<memory>").expect("parse"));
    let cfg = Config {
        externals: HashMap::new(),
        hidden: HashSet::new(),
        ignored: HashSet::new(),
        max_iterations: 1000,
        loop_limit_warns: false,
        max_call_depth: 100,
        failure_reporter: None,
        thread_observer: None,
        builtins_get_live: false,
        shared_copies: 0,
    };
    let interp = Interp::new(
        cfg,
        Arc::new(Builtins::standard(BuiltinsConfig::default())),
        builtin_props(&Obj::new(), &[]).expect("props"),
        Sinks { out: Box::new(|_: &str| {}), err: Box::new(|_: &str| {}) },
    );
    let sizes = Arc::new(Mutex::new(Vec::new()));
    let mut run = Run::new(Arc::new(VirtualClock::new(0, 0)));
    let (s, i, p) = (Arc::clone(&sizes), Arc::clone(&interp), Arc::clone(&program));
    run.spawn_root("sizes", move |coop| {
        Box::pin(async move {
            let mut cx = ExecContext::root(coop, &i.store, Arc::from("<memory>"));
            let mut out = Vec::new();
            let stmts = &p.stmts;
            out.push(("exec_block", std::mem::size_of_val(&*i.exec_block(&mut cx, stmts))));
            for (k, s) in stmts.iter().enumerate() {
                let name = match (&s.kind, k) {
                    (StmtKind::Assign { .. }, _) => "stmt: assign",
                    (StmtKind::If { .. }, _) => "stmt: if",
                    (StmtKind::Return { .. }, _) => "stmt: return",
                    (StmtKind::LoopValue { .. }, _) => "stmt: value loop",
                    (StmtKind::LoopCond { .. }, _) => "stmt: condition loop",
                    (StmtKind::Multi { .. }, _) => {
                        out.extend(super::multi::future_sizes(&i, &mut cx, s));
                        continue;
                    }
                    _ => continue,
                };
                out.push((name, std::mem::size_of_val(&*i.exec_stmt(&mut cx, s))));
                if let StmtKind::Return { value: Some(e), .. } = &s.kind {
                    out.push(("expr: binary", std::mem::size_of_val(&*i.eval_async(&mut cx, e))));
                    if let ExprKind::Binary { right, .. } = &e.kind {
                        out.push(("expr: call", std::mem::size_of_val(&*i.eval_async(&mut cx, right))));
                    }
                }
            }
            let _ = i.exec_stmt(&mut cx, &stmts[0]).await; // defines f
            if let Some(f) = i.function(&cx, "f") {
                let span = stmts[0].span.clone();
                out.push(("call_user", std::mem::size_of_val(&*i.call_user(&mut cx, f, Vec::new(), &span))));
            }
            out.push(("exec_program", std::mem::size_of_val(&i.exec_program(&mut cx, stmts))));
            out.push(("exec_snippet", std::mem::size_of_val(&i.exec_snippet(&mut cx, stmts))));
            *s.lock().unwrap() = out;
        })
    });
    run.poll();
    let r = sizes.lock().unwrap().clone();
    r
}

#[test]
fn interpreter_futures_stay_small() {
    let sizes = measure();
    // budgets ≈ 1.6× the sizes measured when this guard was written (64-bit targets: exec_block
    // 96, assign 96, if 200, return 64, binary 136, call 64, call_user 128, value loop 160,
    // condition loop 200 bytes), and for the two root futures — one per run or snippet, never
    // per call level — 1.6× their sizes since the root statements track which one is executing
    // for `onerror` (exec_program 248, exec_snippet 424 bytes; the handler itself is boxed)
    let budget = |name: &str| match name {
        "exec_block" | "stmt: assign" => 160,
        "call_user" => 208,
        "stmt: return" | "expr: call" => 112,
        "stmt: if" | "stmt: condition loop" => 320,
        "expr: binary" => 224,
        "stmt: value loop" => 256,
        "exec_program" => 400,
        "exec_snippet" => 680,
        // `multi`: the statement (392), its boxed run (the parent's wait, 608), a worker fiber
        // (it owns its context and the call, 1024), one watchdog iteration (408) and the monitor
        // fiber (600) — allocated once per multi / worker / tick, never per call level
        "stmt: multi" => 640,
        "multi run" => 976,
        "worker fiber" => 1640,
        "monitor tick" => 656,
        "monitor fiber" => 960,
        _ => usize::MAX,
    };
    let report: Vec<String> = sizes.iter().map(|(n, s)| format!("{n}={s}")).collect();
    eprintln!("future sizes: {report:?}");
    assert_eq!(sizes.len(), 16, "measured: {report:?}");
    for (name, size) in &sizes {
        assert!(*size <= budget(name), "{name} future grew to {size} bytes (all: {report:?})");
    }
}
