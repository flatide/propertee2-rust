//! ALL(*) prediction: a port of ANTLR 4.9.3 `ParserATNSimulator.adaptivePredict` in its default
//! `PredictionMode.LL` (SLL first, full-context LL on an SLL conflict), with the
//! `PredictionContext` merge rules, `ATNConfigSet` merging, `PredictionMode` conflict heuristics,
//! the precedence filter of left-recursive rules and `canDropLoopEntryEdgeInLeftRecursiveRule`.
//!
//! The hand-written parser calls [`Simulator::adaptive_predict`] at exactly the decisions where
//! the generated parser calls `adaptivePredict`, so it picks the same alternative for every
//! input, invalid input included (where ALL(*) may pick an exit branch whose configurations
//! finished the rule, leaving the error to the caller) and fails at the same token when nothing
//! is viable. Prediction contexts are hash-consed, so the structural equality ANTLR uses for
//! conflict detection is id equality here. SLL steps are memoized like ANTLR's DFA (see
//! [`Simulator`]); full-context steps are recomputed, as in ANTLR. Closure and context merging
//! run on explicit stacks: lookahead contexts nest as deep as the input, not the parser.
//!
//! The memo outlives a parse, as ANTLR's DFA lives as long as the JVM: parses take a warm
//! [`Simulator`] from a small process-wide pool and give it back ([`Simulator::take`],
//! [`Simulator::recycle`]), so a REPL line or a short script does not redo the ATN closures of
//! every earlier parse.

use super::atn::{atn, Atn, Trans, BLOCK_END, EOF, EPSILON, RULE_STOP, STAR_LOOP_ENTRY};
use super::stream::{LexRaised, Tokens};
use std::collections::{HashMap as StdHashMap, HashSet as StdHashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::{Arc, Mutex, PoisonError};

/// A small multiplicative hasher (FxHash) for the predictor's integer-keyed tables; iteration
/// order never matters for the results.
#[derive(Default, Clone, Copy)]
struct Fx(u64);

impl Hasher for Fx {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }

    fn write_u8(&mut self, i: u8) {
        self.write_u64(i as u64);
    }

    fn write_u32(&mut self, i: u32) {
        self.write_u64(i as u64);
    }

    fn write_i32(&mut self, i: i32) {
        self.write_u64(i as u32 as u64);
    }

    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }

    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

type HashMap<K, V> = StdHashMap<K, V, BuildHasherDefault<Fx>>;
type HashSet<K> = StdHashSet<K, BuildHasherDefault<Fx>>;

/// `PredictionContext.EMPTY_RETURN_STATE`.
const EMPTY_RS: i32 = i32::MAX;

/// A hash-consed prediction context node id; [`EMPTY`] is `PredictionContext.EMPTY`.
type CtxId = u32;
const EMPTY: CtxId = 0;

/// `ATNConfig.SUPPRESS_PRECEDENCE_FILTER`, kept inside `reachesIntoOuterContext` as in Java.
const SUPPRESS: u32 = 0x4000_0000;

/// One context node: sorted `(returnState, parent)` entries; one entry = Java
/// `SingletonPredictionContext`, two or more = `ArrayPredictionContext`. A `$`
/// (`EMPTY_RETURN_STATE`) entry has no parent and sorts last.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Node(Vec<(i32, Option<CtxId>)>);

struct Ctxs {
    nodes: Vec<Node>,
    index: HashMap<Node, CtxId>,
    /// Entries of all `nodes` (the memo's size, see [`Simulator::entries`]).
    entries: usize,
}

impl Ctxs {
    fn new() -> Ctxs {
        let empty = Node(vec![(EMPTY_RS, None)]);
        let mut index = HashMap::default();
        index.insert(empty.clone(), EMPTY);
        Ctxs { nodes: vec![empty], index, entries: 1 }
    }

    fn intern(&mut self, n: Node) -> CtxId {
        if let Some(&id) = self.index.get(&n) {
            return id;
        }
        let id = self.nodes.len() as CtxId;
        self.entries += n.0.len();
        self.nodes.push(n.clone());
        self.index.insert(n, id);
        id
    }

    fn entries(&self, c: CtxId) -> &[(i32, Option<CtxId>)] {
        &self.nodes[c as usize].0
    }

    fn size(&self, c: CtxId) -> usize {
        self.entries(c).len()
    }

    fn return_state(&self, c: CtxId, i: usize) -> i32 {
        self.entries(c)[i].0
    }

    fn parent(&self, c: CtxId, i: usize) -> Option<CtxId> {
        self.entries(c)[i].1
    }

    /// `PredictionContext.hasEmptyPath()`.
    fn has_empty_path(&self, c: CtxId) -> bool {
        self.entries(c).last().is_some_and(|e| e.0 == EMPTY_RS)
    }

    /// `SingletonPredictionContext.create(parent, returnState)`.
    fn singleton(&mut self, parent: Option<CtxId>, rs: i32) -> CtxId {
        if rs == EMPTY_RS && parent.is_none() {
            return EMPTY;
        }
        self.intern(Node(vec![(rs, parent)]))
    }

    /// `PredictionContext.merge(a, b, rootIsWildcard, mergeCache)` — evaluated without native
    /// recursion (prediction contexts grow with the lookahead's nesting, not the parser's): each
    /// pair's merge needs the merges of some parent pairs, computed first from an explicit stack.
    fn merge(&mut self, a: CtxId, b: CtxId, wildcard: bool) -> CtxId {
        let mut memo: HashMap<(CtxId, CtxId), CtxId> = HashMap::default();
        if let Ok(r) = self.merge_step(a, b, wildcard, &memo) {
            return r;
        }
        let mut stack = vec![(a, b)];
        while let Some(&(x, y)) = stack.last() {
            if memo.contains_key(&(x, y)) {
                stack.pop();
                continue;
            }
            match self.merge_step(x, y, wildcard, &memo) {
                Ok(r) => {
                    memo.insert((x, y), r);
                    stack.pop();
                }
                Err(missing) => stack.extend(missing),
            }
        }
        memo.get(&(a, b)).copied().unwrap_or(a)
    }

    /// One `merge(a, b)` given the merges of parent pairs in `memo`; `Err` lists the parent pairs
    /// still to merge. Mirrors `merge` → `mergeSingletons` / `mergeRoot` / `mergeArrays`.
    fn merge_step(
        &mut self,
        a: CtxId,
        b: CtxId,
        wildcard: bool,
        memo: &HashMap<(CtxId, CtxId), CtxId>,
    ) -> Result<CtxId, Vec<(CtxId, CtxId)>> {
        if a == b {
            return Ok(a);
        }
        if self.size(a) == 1 && self.size(b) == 1 {
            // mergeSingletons
            if let Some(r) = self.merge_root(a, b, wildcard) {
                return Ok(r);
            }
            let (ars, ap) = self.entries(a)[0];
            let (brs, bp) = self.entries(b)[0];
            if ars == brs {
                let (Some(ap), Some(bp)) = (ap, bp) else { return Ok(a) };
                let parent = if ap == bp {
                    ap
                } else {
                    match memo.get(&(ap, bp)) {
                        Some(&m) => m,
                        None => return Err(vec![(ap, bp)]),
                    }
                };
                if parent == ap {
                    return Ok(a);
                }
                if parent == bp {
                    return Ok(b);
                }
                return Ok(self.singleton(Some(parent), ars));
            }
            let mut pair = [(ars, ap), (brs, bp)];
            if ars > brs {
                pair.swap(0, 1);
            }
            return Ok(self.intern(Node(pair.to_vec())));
        }
        if wildcard {
            if a == EMPTY {
                return Ok(a);
            }
            if b == EMPTY {
                return Ok(b);
            }
        }
        // mergeArrays
        let ea = self.entries(a).to_vec();
        let eb = self.entries(b).to_vec();
        let (mut i, mut j) = (0, 0);
        let mut merged: Vec<(i32, Option<CtxId>)> = Vec::with_capacity(ea.len() + eb.len());
        let mut missing = Vec::new();
        while i < ea.len() && j < eb.len() {
            let (ars, ap) = ea[i];
            let (brs, bp) = eb[j];
            if ars == brs {
                let both_dollar = ars == EMPTY_RS && ap.is_none() && bp.is_none();
                let ax_ax = ap.is_some() && bp.is_some() && ap == bp;
                if both_dollar || ax_ax {
                    merged.push((ars, ap));
                } else {
                    let m = match (ap, bp) {
                        (Some(x), Some(y)) => match memo.get(&(x, y)) {
                            Some(&m) => Some(m),
                            None => {
                                missing.push((x, y));
                                None
                            }
                        },
                        (x, y) => x.or(y),
                    };
                    merged.push((ars, m));
                }
                i += 1;
                j += 1;
            } else if ars < brs {
                merged.push((ars, ap));
                i += 1;
            } else {
                merged.push((brs, bp));
                j += 1;
            }
        }
        if !missing.is_empty() {
            return Err(missing);
        }
        merged.extend_from_slice(&ea[i..]);
        merged.extend_from_slice(&eb[j..]);
        if merged.len() < ea.len() + eb.len() && merged.len() == 1 {
            let (rs, p) = merged[0];
            return Ok(self.singleton(p, rs));
        }
        Ok(self.intern(Node(merged)))
    }

    fn merge_root(&mut self, a: CtxId, b: CtxId, wildcard: bool) -> Option<CtxId> {
        if wildcard {
            if a == EMPTY || b == EMPTY {
                return Some(EMPTY);
            }
        } else {
            if a == EMPTY && b == EMPTY {
                return Some(EMPTY);
            }
            if a == EMPTY {
                let (rs, p) = self.entries(b)[0];
                return Some(self.intern(Node(vec![(rs, p), (EMPTY_RS, None)])));
            }
            if b == EMPTY {
                let (rs, p) = self.entries(a)[0];
                return Some(self.intern(Node(vec![(rs, p), (EMPTY_RS, None)])));
            }
        }
        None
    }
}

/// `SemanticContext` as it occurs in this grammar: NONE or one precedence predicate (AND/OR of
/// precedence predicates reduce to the min/max precedence, exactly like `SemanticContext.AND/OR`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Sem {
    None,
    Prec(i32),
}

impl Sem {
    fn and(self, o: Sem) -> Sem {
        match (self, o) {
            (Sem::None, x) | (x, Sem::None) => x,
            (Sem::Prec(a), Sem::Prec(b)) => Sem::Prec(a.min(b)),
        }
    }

    /// `SemanticContext.or` with `null` as `Option::None`.
    fn or(a: Option<Sem>, b: Sem) -> Sem {
        match (a, b) {
            (None, x) => x,
            (Some(Sem::None), _) | (Some(_), Sem::None) => Sem::None,
            (Some(Sem::Prec(x)), Sem::Prec(y)) => Sem::Prec(x.max(y)),
        }
    }

    /// `SemanticContext.eval` — `precpred(_ctx, k)` is `k >= current precedence`.
    fn eval(self, precedence: i32) -> bool {
        match self {
            Sem::None => true,
            Sem::Prec(k) => k >= precedence,
        }
    }
}

/// `ATNConfig`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Config {
    state: usize,
    alt: u32,
    ctx: CtxId,
    sem: Sem,
    /// `reachesIntoOuterContext`, including the [`SUPPRESS`] bit.
    reaches: u32,
}

impl Config {
    fn outer_depth(&self) -> u32 {
        self.reaches & !SUPPRESS
    }

    fn suppressed(&self) -> bool {
        self.reaches & SUPPRESS != 0
    }

    /// `ATNConfig.equals` (closure-busy identity).
    fn key(&self) -> (usize, u32, CtxId, Sem, bool) {
        (self.state, self.alt, self.ctx, self.sem, self.suppressed())
    }

    fn with_state(&self, state: usize) -> Config {
        Config { state, ..*self }
    }
}

/// `ATNConfigSet`: insertion-ordered, keyed by (state, alt, semantic context), merging contexts.
#[derive(Clone)]
struct ConfigSet {
    configs: Vec<Config>,
    lookup: HashMap<(usize, u32, Sem), usize>,
    full_ctx: bool,
    has_semantic_context: bool,
}

impl ConfigSet {
    fn new(full_ctx: bool) -> ConfigSet {
        ConfigSet { configs: Vec::new(), lookup: HashMap::default(), full_ctx, has_semantic_context: false }
    }

    fn add(&mut self, c: Config, ctxs: &mut Ctxs) {
        if c.sem != Sem::None {
            self.has_semantic_context = true;
        }
        match self.lookup.get(&(c.state, c.alt, c.sem)) {
            None => {
                self.lookup.insert((c.state, c.alt, c.sem), self.configs.len());
                self.configs.push(c);
            }
            Some(&i) => {
                let wildcard = !self.full_ctx;
                let existing = self.configs[i];
                let merged = ctxs.merge(existing.ctx, c.ctx, wildcard);
                let e = &mut self.configs[i];
                e.reaches = e.reaches.max(c.reaches);
                if c.suppressed() {
                    e.reaches |= SUPPRESS;
                }
                e.ctx = merged;
            }
        }
    }

    fn len(&self) -> usize {
        self.configs.len()
    }

    /// `getUniqueAlt` (0 = none).
    fn unique_alt(&self) -> u32 {
        let mut alt = 0;
        for c in &self.configs {
            if alt == 0 {
                alt = c.alt;
            } else if c.alt != alt {
                return 0;
            }
        }
        alt
    }
}

/// Alternative sets as bit masks (alternative numbers are below 32 in this grammar).
type Alts = u64;

fn min_alt(a: Alts) -> u32 {
    if a == 0 {
        0
    } else {
        a.trailing_zeros()
    }
}

/// Why prediction failed.
pub(crate) enum PredictFail {
    /// `NoViableAltException`: token indexes of the decision start and the offending token.
    NoViableAlt { start: usize, offending: usize },
    /// The lexer error was hit while looking ahead.
    Lex(LexRaised),
}

impl From<LexRaised> for PredictFail {
    fn from(l: LexRaised) -> PredictFail {
        PredictFail::Lex(l)
    }
}

/// A pending step of [`Simulator::closure`].
enum Work {
    /// `closureCheckingStopState(c, depth)`.
    Check { c: Config, depth: i32, collect: bool },
    /// `closure_(c, depth)` from transition `next` on (`next == 0`: first visit).
    Inner { c: Config, depth: i32, collect: bool, next: usize },
    /// `configs.add(c)`.
    Add(Config),
}

/// One DFA state's derived facts (`DFAState`): its configuration set (the SLL reach) and what
/// `computeTargetState` concluded from it.
struct Target {
    reach: Arc<ConfigSet>,
    is_accept: bool,
    requires_full_context: bool,
    prediction: u32,
    /// `DFAState.predicates` as (predicate, alt) pairs.
    predicates: Option<Vec<(Sem, u32)>>,
}

/// The prediction engine (Java `ParserATNSimulator` with its DFA).
///
/// SLL steps are memoized like ANTLR's DFA: a target state is a pure function of the decision,
/// the previous configuration set and the token, so states are interned by their FULL
/// configuration lists (outer-context depths included) and edges cached per (state, token).
/// Unlike ANTLR's DFA, which treats sets differing only in outer-context depth as one state,
/// the memo can never change an answer. Prediction contexts are hash-consed, so a context id
/// is only ever compared for equality, which is structural equality within one memo. Nothing in
/// the memo depends on the input beyond token types, which is why one memo serves any number of
/// parses (see [`Simulator::take`]): a warm memo answers every decision exactly as a cold one.
pub(crate) struct Simulator {
    atn: &'static Atn,
    ctxs: Ctxs,
    /// DFA states of every decision (index = state id).
    dfa: Vec<Target>,
    /// (decision, is start state, configurations) → state id. Start states (whose facts are
    /// never computed) are kept apart from targets, as ANTLR's set equality (which compares
    /// `uniqueAlt`/`conflictingAlts`) never merges a start state with an accepting target.
    dfa_index: HashMap<(usize, bool, Vec<Config>), usize>,
    /// Configurations of all `dfa` states (the memo's size, see [`Simulator::entries`]).
    dfa_configs: usize,
    /// (state id, token) → target state id (None = ERROR).
    edges: HashMap<(usize, i32), Option<usize>>,
    /// SLL start state per (decision, precedence) (`dfa.s0` / precedence start states).
    s0: HashMap<(usize, i32), usize>,
    /// Per-call state (Java `_dfa`, `_outerContext` precedence).
    decision_rule: usize,
    precedence_dfa: bool,
    precedence: i32,
}

/// The warm memos kept between parses (ANTLR's DFA is JVM-wide). A parse takes one, or starts a
/// cold one when every kept memo is in use by another parse, and gives it back when it ends.
static MEMOS: Mutex<Vec<Simulator>> = Mutex::new(Vec::new());

/// How many memos are kept: one per parse running at the same time (a parse beyond that starts
/// cold, and its memo is dropped at the end).
const KEPT_MEMOS: usize = 4;

/// The eviction rule: a memo that has grown past this many entries ([`Simulator::entries`],
/// about 120 bytes each, so about 16 MB) is dropped when its parse ends, and the next parse
/// starts cold. Ordinary scripts stay far below it: every conformance fixture and every script
/// of the differential suites (about 2,000 files) parsed into one memo make about 18,000 entries
/// (2.2 MB); generated stress inputs (thousands of fuzz cases) can exceed it.
const MAX_MEMO_ENTRIES: usize = 1 << 17;

impl Simulator {
    pub(crate) fn new(atn: &'static Atn) -> Simulator {
        Simulator {
            atn,
            ctxs: Ctxs::new(),
            dfa: Vec::new(),
            dfa_index: HashMap::default(),
            dfa_configs: 0,
            edges: HashMap::default(),
            s0: HashMap::default(),
            decision_rule: 0,
            precedence_dfa: false,
            precedence: 0,
        }
    }

    /// A memo for one parse: a kept warm one if any is free, else a cold one.
    pub(crate) fn take() -> Simulator {
        let warm = MEMOS.lock().unwrap_or_else(PoisonError::into_inner).pop();
        warm.unwrap_or_else(|| Simulator::new(atn()))
    }

    /// Give a memo back after its parse ended normally (a parse that unwinds drops its memo):
    /// kept for later parses unless it is too big or enough memos are kept already.
    pub(crate) fn recycle(self) {
        if self.entries() > MAX_MEMO_ENTRIES {
            return;
        }
        let mut memos = MEMOS.lock().unwrap_or_else(PoisonError::into_inner);
        if memos.len() < KEPT_MEMOS {
            memos.push(self);
            return;
        }
        drop(memos); // a memo not kept is dropped outside the lock
    }

    /// The memo's size: the configurations of its DFA states, its edges and the entries of its
    /// prediction contexts (about 120 bytes each on average, counting the index maps).
    pub(crate) fn entries(&self) -> usize {
        self.dfa_configs + self.edges.len() + self.ctxs.entries
    }

    /// The memo's heap use in bytes, estimated from its tables' capacities (hash tables count one
    /// control byte per bucket), to size [`MAX_MEMO_ENTRIES`].
    #[cfg(test)]
    pub(crate) fn heap_bytes(&self) -> usize {
        use std::mem::size_of;
        fn table<K, V>(m: &HashMap<K, V>) -> usize {
            m.capacity() * (size_of::<(K, V)>() + 1)
        }
        let config_set = |c: &ConfigSet| c.configs.capacity() * size_of::<Config>() + table(&c.lookup);
        let dfa: usize = self.dfa.iter().map(|t| size_of::<Target>() + size_of::<ConfigSet>() + config_set(&t.reach)).sum();
        let index: usize = table(&self.dfa_index) + self.dfa_index.keys().map(|k| k.2.capacity() * size_of::<Config>()).sum::<usize>();
        let nodes: usize = self.ctxs.nodes.iter().map(|n| size_of::<Node>() + n.0.capacity() * size_of::<(i32, Option<CtxId>)>()).sum();
        let ctx_index: usize =
            table(&self.ctxs.index) + self.ctxs.index.keys().map(|n| n.0.capacity() * size_of::<(i32, Option<CtxId>)>()).sum::<usize>();
        dfa + index + table(&self.edges) + table(&self.s0) + nodes + ctx_index
    }

    /// `addDFAState`: the id of the (start or target) state with exactly these configurations.
    fn intern_state(&mut self, decision: usize, start: bool, t: Target) -> usize {
        let key = (decision, start, t.reach.configs.clone());
        if let Some(&id) = self.dfa_index.get(&key) {
            return id;
        }
        let id = self.dfa.len();
        self.dfa_configs += t.reach.configs.len();
        self.dfa.push(t);
        self.dfa_index.insert(key, id);
        id
    }

    /// `ParserATNSimulator.adaptivePredict(input, decision, outerContext)`. `outer` lists the
    /// invoking states of the parser's rule contexts (outermost first, root excluded);
    /// `precedence` is the top of the parser's precedence stack. The input position is restored.
    pub(crate) fn adaptive_predict(
        &mut self,
        input: &mut Tokens,
        decision: usize,
        outer: &[usize],
        precedence: i32,
    ) -> Result<u32, PredictFail> {
        let atn = self.atn;
        let dstate = atn.decision_to_state[decision];
        self.decision_rule = atn.states[dstate].rule;
        self.precedence_dfa = atn.states[dstate].kind == STAR_LOOP_ENTRY && atn.states[dstate].precedence_decision;
        self.precedence = precedence;
        let start_index = input.index();
        let key = (decision, if self.precedence_dfa { precedence } else { i32::MIN });
        let s0 = match self.s0.get(&key) {
            Some(&id) => id,
            None => {
                let mut s = self.compute_start_state(dstate, EMPTY, false);
                if self.precedence_dfa {
                    s = self.apply_precedence_filter(&s);
                }
                let t = Target {
                    reach: Arc::new(s),
                    is_accept: false,
                    requires_full_context: false,
                    prediction: 0,
                    predicates: None,
                };
                let id = self.intern_state(decision, true, t);
                self.s0.insert(key, id);
                id
            }
        };
        let r = self.exec_atn(decision, dstate, s0, input, start_index, outer);
        input.seek(start_index);
        r
    }

    /// `execATN` (SLL) from DFA state `s0`.
    fn exec_atn(
        &mut self,
        decision: usize,
        dstate: usize,
        s0: usize,
        input: &mut Tokens,
        start_index: usize,
        outer: &[usize],
    ) -> Result<u32, PredictFail> {
        let mut previous = s0;
        let mut t = input.la1();
        loop {
            // getExistingTargetState / computeTargetState + addDFAEdge
            let target = match self.edges.get(&(previous, t)) {
                Some(&d) => d,
                None => {
                    let prev = self.dfa[previous].reach.clone();
                    let d = self.compute_target_state(dstate, &prev, t).map(|d| self.intern_state(decision, false, d));
                    self.edges.insert((previous, t), d);
                    d
                }
            };
            let Some(d) = target else {
                let e = PredictFail::NoViableAlt { start: start_index, offending: input.index() };
                input.seek(start_index);
                let prev = self.dfa[previous].reach.clone();
                let alt = self.syn_valid_or_sem_invalid_alt_that_finished(&prev);
                if alt != 0 {
                    return Ok(alt);
                }
                return Err(e);
            };
            let (requires_full_context, is_accept, prediction) =
                (self.dfa[d].requires_full_context, self.dfa[d].is_accept, self.dfa[d].prediction);
            if requires_full_context {
                if let Some(preds) = self.dfa[d].predicates.clone() {
                    let conflict_index = input.index();
                    if conflict_index != start_index {
                        input.seek(start_index);
                    }
                    let alts = self.eval_predicates(&preds);
                    if alts.count_ones() == 1 {
                        return Ok(min_alt(alts));
                    }
                    if conflict_index != start_index {
                        input.seek(conflict_index);
                    }
                }
                let ctx = self.context_of(outer);
                let s0_full = self.compute_start_state(dstate, ctx, true);
                return self.exec_atn_with_full_context(s0_full, input, start_index);
            }
            if is_accept {
                let Some(preds) = self.dfa[d].predicates.clone() else { return Ok(prediction) };
                input.seek(start_index);
                let alts = self.eval_predicates(&preds);
                return match alts.count_ones() {
                    0 => Err(PredictFail::NoViableAlt { start: start_index, offending: input.index() }),
                    _ => Ok(min_alt(alts)),
                };
            }
            previous = d;
            if t != EOF {
                input.consume()?;
                t = input.la1();
            }
        }
    }

    /// `computeTargetState` (None = the ERROR state).
    fn compute_target_state(&mut self, dstate: usize, previous: &ConfigSet, t: i32) -> Option<Target> {
        let reach = Arc::new(self.compute_reach_set(previous, t, false)?);
        let mut d = Target { reach, is_accept: false, requires_full_context: false, prediction: 0, predicates: None };
        let unique = d.reach.unique_alt();
        let mut conflicting: Alts = 0;
        if unique != 0 {
            d.is_accept = true;
            d.prediction = unique;
        } else if self.has_sll_conflict_terminating_prediction(&d.reach) {
            conflicting = self.conflicting_alt_subsets(&d.reach).into_iter().fold(0, |a, b| a | b);
            d.requires_full_context = true;
            d.is_accept = true;
            d.prediction = min_alt(conflicting);
        }
        if d.is_accept && d.reach.has_semantic_context {
            // predicateDFAState
            let nalts = self.atn.states[dstate].trans.len();
            let alts_to_collect: Alts = if unique != 0 { 1 << unique } else { conflicting };
            let mut alt_to_pred: Vec<Option<Sem>> = vec![None; nalts + 1];
            for c in &d.reach.configs {
                let a = c.alt as usize;
                if a <= nalts && alts_to_collect & (1 << a) != 0 {
                    alt_to_pred[a] = Some(Sem::or(alt_to_pred[a], c.sem));
                }
            }
            let mut n_pred_alts = 0;
            let resolved: Vec<Sem> = (1..=nalts)
                .map(|i| match alt_to_pred[i] {
                    None => Sem::None,
                    Some(s) => {
                        if s != Sem::None {
                            n_pred_alts += 1;
                        }
                        s
                    }
                })
                .collect();
            if n_pred_alts > 0 {
                // getPredicatePredictions
                let mut pairs = Vec::new();
                let mut contains_predicate = false;
                for (k, &pred) in resolved.iter().enumerate() {
                    let i = k + 1;
                    if alts_to_collect & (1 << i) != 0 {
                        pairs.push((pred, i as u32));
                    }
                    if pred != Sem::None {
                        contains_predicate = true;
                    }
                }
                if contains_predicate {
                    d.predicates = Some(pairs);
                    d.prediction = 0;
                }
            } else {
                d.prediction = min_alt(alts_to_collect);
            }
        }
        Some(d)
    }

    /// `evalSemanticContext(predPredictions, outerContext, complete = true)`.
    fn eval_predicates(&self, preds: &[(Sem, u32)]) -> Alts {
        let mut alts = 0;
        for &(pred, alt) in preds {
            if pred.eval(self.precedence) {
                alts |= 1 << alt;
            }
        }
        alts
    }

    /// `execATNWithFullContext`.
    fn exec_atn_with_full_context(
        &mut self,
        s0: ConfigSet,
        input: &mut Tokens,
        start_index: usize,
    ) -> Result<u32, PredictFail> {
        input.seek(start_index);
        let mut t = input.la1();
        let mut previous = s0;
        loop {
            let Some(reach) = self.compute_reach_set(&previous, t, true) else {
                let e = PredictFail::NoViableAlt { start: start_index, offending: input.index() };
                input.seek(start_index);
                let alt = self.syn_valid_or_sem_invalid_alt_that_finished(&previous);
                if alt != 0 {
                    return Ok(alt);
                }
                return Err(e);
            };
            let subsets = self.conflicting_alt_subsets(&reach);
            let unique = reach.unique_alt();
            if unique != 0 {
                return Ok(unique);
            }
            // resolvesToJustOneViableAlt / getSingleViableAlt
            let mut viable: Alts = 0;
            for s in &subsets {
                viable |= 1 << min_alt(*s);
            }
            if viable.count_ones() == 1 {
                return Ok(min_alt(viable));
            }
            previous = reach;
            if t != EOF {
                input.consume()?;
                t = input.la1();
            }
        }
    }

    /// `computeReachSet(closure, t, fullCtx)` (None = empty).
    fn compute_reach_set(&mut self, closure: &ConfigSet, t: i32, full_ctx: bool) -> Option<ConfigSet> {
        let atn = self.atn;
        let mut intermediate = ConfigSet::new(full_ctx);
        let mut skipped: Option<Vec<Config>> = None;
        for c in &closure.configs {
            let st = &atn.states[c.state];
            if st.kind == RULE_STOP {
                if full_ctx || t == EOF {
                    skipped.get_or_insert_with(Vec::new).push(*c);
                }
                continue;
            }
            for tr in &st.trans {
                if tr.matches(t, 0, atn.max_token_type) {
                    intermediate.add(c.with_state(tr.target()), &mut self.ctxs);
                }
            }
        }
        let mut reach_is_intermediate = false;
        if skipped.is_none() && t != EOF && (intermediate.len() == 1 || intermediate.unique_alt() != 0) {
            reach_is_intermediate = true;
        }
        let mut reach = if reach_is_intermediate {
            intermediate
        } else {
            let mut reach = ConfigSet::new(full_ctx);
            let mut busy = HashSet::default();
            let treat_eof = t == EOF;
            for c in intermediate.configs {
                self.closure(c, &mut reach, &mut busy, false, full_ctx, treat_eof);
            }
            reach
        };
        if t == EOF {
            reach = self.remove_all_configs_not_in_rule_stop_state(reach, reach_is_intermediate);
        }
        if let Some(skipped) = skipped {
            if !full_ctx || !reach.configs.iter().any(|c| atn.states[c.state].kind == RULE_STOP) {
                for c in skipped {
                    reach.add(c, &mut self.ctxs);
                }
            }
        }
        if reach.configs.is_empty() {
            None
        } else {
            Some(reach)
        }
    }

    /// `removeAllConfigsNotInRuleStopState`.
    fn remove_all_configs_not_in_rule_stop_state(
        &mut self,
        configs: ConfigSet,
        look_to_end_of_rule: bool,
    ) -> ConfigSet {
        let atn = self.atn;
        if configs.configs.iter().all(|c| atn.states[c.state].kind == RULE_STOP) {
            return configs;
        }
        let mut result = ConfigSet::new(configs.full_ctx);
        for c in &configs.configs {
            let st = &atn.states[c.state];
            if st.kind == RULE_STOP {
                result.add(*c, &mut self.ctxs);
            } else if look_to_end_of_rule && st.epsilon_only && atn.next_tokens(c.state).contains(EPSILON) {
                result.add(c.with_state(atn.rule_to_stop[st.rule]), &mut self.ctxs);
            }
        }
        result
    }

    /// `computeStartState(p, ctx, fullCtx)`.
    fn compute_start_state(&mut self, p: usize, ctx: CtxId, full_ctx: bool) -> ConfigSet {
        let mut configs = ConfigSet::new(full_ctx);
        for (i, t) in self.atn.states[p].trans.iter().enumerate() {
            let c = Config { state: t.target(), alt: i as u32 + 1, ctx, sem: Sem::None, reaches: 0 };
            let mut busy = HashSet::default();
            self.closure(c, &mut configs, &mut busy, true, full_ctx, false);
        }
        configs
    }

    /// `PredictionContext.fromRuleContext` over the parser's invoking states.
    fn context_of(&mut self, outer: &[usize]) -> CtxId {
        let mut ctx = EMPTY;
        for &invoking in outer {
            let follow = self.atn.follow_of(invoking) as i32;
            ctx = self.ctxs.singleton(Some(ctx), follow);
        }
        ctx
    }

    /// `applyPrecedenceFilter`.
    fn apply_precedence_filter(&mut self, configs: &ConfigSet) -> ConfigSet {
        let mut states_from_alt1: HashMap<usize, CtxId> = HashMap::default();
        let mut out = ConfigSet::new(configs.full_ctx);
        for c in configs.configs.iter().filter(|c| c.alt == 1) {
            // SemanticContext.evalPrecedence: a passing precedence predicate becomes NONE
            let updated = match c.sem {
                Sem::None => Sem::None,
                Sem::Prec(k) if k >= self.precedence => Sem::None,
                Sem::Prec(_) => continue,
            };
            states_from_alt1.insert(c.state, c.ctx);
            out.add(Config { sem: updated, ..*c }, &mut self.ctxs);
        }
        for c in configs.configs.iter().filter(|c| c.alt != 1) {
            if !c.suppressed() && states_from_alt1.get(&c.state) == Some(&c.ctx) {
                continue;
            }
            out.add(*c, &mut self.ctxs);
        }
        out
    }

    /// `closure(config, configs, closureBusy, collectPredicates, fullCtx, treatEofAsEpsilon)`:
    /// the depth-first walk of `closureCheckingStopState` / `closure_` over an explicit stack
    /// (popping a full-context stack can chain as deep as the lookahead nests), visiting
    /// configurations in exactly the recursive order.
    fn closure(
        &mut self,
        c: Config,
        configs: &mut ConfigSet,
        busy: &mut HashSet<(usize, u32, CtxId, Sem, bool)>,
        collect: bool,
        full_ctx: bool,
        treat_eof: bool,
    ) {
        let atn = self.atn;
        let mut work = vec![Work::Check { c, depth: 0, collect }];
        while let Some(w) = work.pop() {
            match w {
                Work::Check { c, depth, collect } => {
                    // closureCheckingStopState
                    if atn.states[c.state].kind == RULE_STOP {
                        if c.ctx != EMPTY {
                            let n = self.ctxs.size(c.ctx);
                            for i in (0..n).rev() {
                                let rs = self.ctxs.return_state(c.ctx, i);
                                if rs == EMPTY_RS {
                                    if full_ctx {
                                        work.push(Work::Add(Config { ctx: EMPTY, ..c }));
                                    } else {
                                        work.push(Work::Inner { c, depth, collect, next: 0 });
                                    }
                                    continue;
                                }
                                let parent = self.ctxs.parent(c.ctx, i).unwrap_or(EMPTY);
                                let popped = Config {
                                    state: rs as usize,
                                    alt: c.alt,
                                    ctx: parent,
                                    sem: c.sem,
                                    reaches: c.reaches,
                                };
                                work.push(Work::Check { c: popped, depth: depth - 1, collect });
                            }
                            continue;
                        } else if full_ctx {
                            configs.add(c, &mut self.ctxs);
                            continue;
                        }
                    }
                    work.push(Work::Inner { c, depth, collect, next: 0 });
                }
                Work::Add(c) => configs.add(c, &mut self.ctxs),
                Work::Inner { c, depth, collect, next } => {
                    // closure_, resumed at transition `next`
                    let st = &atn.states[c.state];
                    if next == 0 && !st.epsilon_only {
                        configs.add(c, &mut self.ctxs);
                    }
                    let mut i = next;
                    while i < st.trans.len() {
                        let t = &st.trans[i];
                        i += 1;
                        if i == 1 && self.can_drop_loop_entry_edge(&c) {
                            continue;
                        }
                        let continue_collecting = !matches!(t, Trans::Action { .. }) && collect;
                        let Some(mut n) =
                            self.epsilon_target(&c, t, continue_collecting, depth == 0, full_ctx, treat_eof)
                        else {
                            continue;
                        };
                        let mut new_depth = depth;
                        if st.kind == RULE_STOP {
                            // falling off the decision rule into the global FOLLOW (SLL only)
                            if self.precedence_dfa {
                                if let Trans::Epsilon { outermost_precedence_return, .. } = *t {
                                    if outermost_precedence_return == self.decision_rule as i32 {
                                        n.reaches |= SUPPRESS;
                                    }
                                }
                            }
                            n.reaches = n.reaches.wrapping_add(1);
                            if !busy.insert(n.key()) {
                                continue;
                            }
                            new_depth = depth - 1;
                        } else {
                            if !t.is_epsilon() && !busy.insert(n.key()) {
                                continue;
                            }
                            if matches!(t, Trans::Rule { .. }) && depth >= 0 {
                                new_depth = depth + 1;
                            }
                        }
                        work.push(Work::Inner { c, depth, collect, next: i });
                        work.push(Work::Check { c: n, depth: new_depth, collect: continue_collecting });
                        break;
                    }
                }
            }
        }
    }

    /// `canDropLoopEntryEdgeInLeftRecursiveRule`.
    fn can_drop_loop_entry_edge(&self, c: &Config) -> bool {
        let atn = self.atn;
        let p = &atn.states[c.state];
        if p.kind != STAR_LOOP_ENTRY || !p.precedence_decision || c.ctx == EMPTY || self.ctxs.has_empty_path(c.ctx) {
            return false;
        }
        let n = self.ctxs.size(c.ctx);
        for i in 0..n {
            let rs = self.ctxs.return_state(c.ctx, i) as usize;
            if atn.states[rs].rule != p.rule {
                return false;
            }
        }
        let Some(first) = p.trans.first() else { return false };
        let block_end = atn.states[first.target()].end_state;
        for i in 0..n {
            let rsn = self.ctxs.return_state(c.ctx, i) as usize;
            let rs = &atn.states[rsn];
            if rs.trans.len() != 1 || !rs.trans[0].is_epsilon() {
                return false;
            }
            let target = rs.trans[0].target();
            let ts = &atn.states[target];
            let ok = (rs.kind == BLOCK_END && target == c.state)
                || rsn == block_end
                || target == block_end
                || (ts.kind == BLOCK_END
                    && ts.trans.len() == 1
                    && ts.trans[0].is_epsilon()
                    && ts.trans[0].target() == c.state);
            if !ok {
                return false;
            }
        }
        true
    }

    /// `getEpsilonTarget`.
    fn epsilon_target(
        &mut self,
        c: &Config,
        t: &Trans,
        collect: bool,
        in_context: bool,
        full_ctx: bool,
        treat_eof: bool,
    ) -> Option<Config> {
        match *t {
            Trans::Epsilon { target, .. } | Trans::Action { target } | Trans::Predicate { target } => {
                Some(c.with_state(target))
            }
            Trans::Range { target, .. } | Trans::Atom { target, .. } | Trans::Set { target, .. } => {
                if treat_eof && t.matches(EOF, 0, 1) {
                    Some(c.with_state(target))
                } else {
                    None
                }
            }
            Trans::Rule { target, follow, .. } => {
                let ctx = self.ctxs.singleton(Some(c.ctx), follow as i32);
                Some(Config { state: target, ctx, ..*c })
            }
            Trans::Precedence { target, precedence } => {
                if collect && in_context {
                    if full_ctx {
                        if Sem::Prec(precedence).eval(self.precedence) {
                            Some(c.with_state(target))
                        } else {
                            None
                        }
                    } else {
                        Some(Config { state: target, sem: c.sem.and(Sem::Prec(precedence)), ..*c })
                    }
                } else {
                    Some(c.with_state(target))
                }
            }
            Trans::NotSet { .. } | Trans::Wildcard { .. } => None,
        }
    }

    /// `getSynValidOrSemInvalidAltThatFinishedDecisionEntryRule`.
    fn syn_valid_or_sem_invalid_alt_that_finished(&self, configs: &ConfigSet) -> u32 {
        let (valid, invalid): (Vec<&Config>, Vec<&Config>) =
            configs.configs.iter().partition(|c| c.sem == Sem::None || c.sem.eval(self.precedence));
        let alt = self.alt_that_finished(&valid);
        if alt != 0 {
            return alt;
        }
        if !invalid.is_empty() {
            return self.alt_that_finished(&invalid);
        }
        0
    }

    /// `getAltThatFinishedDecisionEntryRule`.
    fn alt_that_finished(&self, configs: &[&Config]) -> u32 {
        let mut min = 0;
        for c in configs {
            let finished =
                c.outer_depth() > 0 || (self.atn.states[c.state].kind == RULE_STOP && self.ctxs.has_empty_path(c.ctx));
            if finished && (min == 0 || c.alt < min) {
                min = c.alt;
            }
        }
        min
    }

    /// `PredictionMode.getConflictingAltSubsets`: alternatives per (state, context).
    fn conflicting_alt_subsets(&self, configs: &ConfigSet) -> Vec<Alts> {
        let mut map: HashMap<(usize, CtxId), usize> = HashMap::default();
        let mut out: Vec<Alts> = Vec::new();
        for c in &configs.configs {
            let i = *map.entry((c.state, c.ctx)).or_insert_with(|| {
                out.push(0);
                out.len() - 1
            });
            out[i] |= 1 << c.alt;
        }
        out
    }

    /// `PredictionMode.hasSLLConflictTerminatingPrediction` (mode LL).
    fn has_sll_conflict_terminating_prediction(&self, configs: &ConfigSet) -> bool {
        let atn = self.atn;
        if configs.configs.iter().all(|c| atn.states[c.state].kind == RULE_STOP) {
            return true;
        }
        let has_conflict = self.conflicting_alt_subsets(configs).iter().any(|a| a.count_ones() > 1);
        if !has_conflict {
            return false;
        }
        // hasStateAssociatedWithOneAlt
        let mut by_state: HashMap<usize, Alts> = HashMap::default();
        for c in &configs.configs {
            *by_state.entry(c.state).or_insert(0) |= 1 << c.alt;
        }
        !by_state.values().any(|a| a.count_ones() == 1)
    }
}
