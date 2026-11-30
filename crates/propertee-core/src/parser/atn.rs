//! The reference parser's ATN: ANTLR 4.9.3 `ATNDeserializer` over the serialized ATN of the
//! generated `ProperTeeParser` ([`super::atn_data`]), plus `LL1Analyzer` (`ATN.nextTokens`) and
//! `ATN.getExpectedTokens`. The hand-written parser walks the same state numbers as the
//! generated code (`setState(N)`), so error sets and predictions come out of the same automaton.

use super::atn_data::SERIALIZED_ATN;
use std::sync::OnceLock;

pub(crate) const EOF: i32 = -1;
pub(crate) const EPSILON: i32 = -2;

// ATNState state types (Java `ATNState.*`; BASIC = 1, RULE_START = 2, TOKEN_START = 6 unused).
pub(crate) const BLOCK_START: u8 = 3;
pub(crate) const PLUS_BLOCK_START: u8 = 4;
pub(crate) const STAR_BLOCK_START: u8 = 5;
pub(crate) const RULE_STOP: u8 = 7;
pub(crate) const BLOCK_END: u8 = 8;
pub(crate) const STAR_LOOP_BACK: u8 = 9;
pub(crate) const STAR_LOOP_ENTRY: u8 = 10;
pub(crate) const PLUS_LOOP_BACK: u8 = 11;
pub(crate) const LOOP_END: u8 = 12;

/// A set of token types in `-2..=61` (ANTLR `IntervalSet` restricted to this grammar's
/// vocabulary: EPSILON, EOF and the 58 token types).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct TokSet(u64);

impl TokSet {
    pub(crate) const EMPTY: TokSet = TokSet(0);

    pub(crate) const fn from_bits(bits: u64) -> TokSet {
        TokSet(bits)
    }

    fn bit(t: i32) -> u64 {
        if (-2..=61).contains(&t) {
            1u64 << (t + 2)
        } else {
            0
        }
    }

    pub(crate) fn of(types: &[i32]) -> TokSet {
        TokSet(types.iter().fold(0, |m, &t| m | TokSet::bit(t)))
    }

    pub(crate) fn range(lo: i32, hi: i32) -> TokSet {
        let mut s = TokSet::EMPTY;
        for t in lo.max(-2)..=hi.min(61) {
            s.add(t);
        }
        s
    }

    pub(crate) fn contains(self, t: i32) -> bool {
        self.0 & TokSet::bit(t) != 0
    }

    pub(crate) fn add(&mut self, t: i32) {
        self.0 |= TokSet::bit(t);
    }

    pub(crate) fn add_all(&mut self, o: TokSet) {
        self.0 |= o.0;
    }

    pub(crate) fn remove(&mut self, t: i32) {
        self.0 &= !TokSet::bit(t);
    }

    /// Members in ascending order.
    pub(crate) fn iter(self) -> impl Iterator<Item = i32> {
        (0..64i32).filter(move |b| self.0 & (1u64 << b) != 0).map(|b| b - 2)
    }

    /// Java `IntervalSet.toString(Vocabulary)`: `{a, b, c}`, a single element bare, `{}` empty.
    pub(crate) fn display(self) -> String {
        if self.0 == 0 {
            return "{}".to_string();
        }
        let names: Vec<String> = self.iter().map(display_name).collect();
        if names.len() > 1 {
            format!("{{{}}}", names.join(", "))
        } else {
            names.concat()
        }
    }
}

/// `'.'`-style literal names for token types 1..=53 (`ProperTeeParser._LITERAL_NAMES`).
const LITERAL_NAMES: [&str; 53] = [
    "'.'",
    "'='",
    "'('",
    "')'",
    "','",
    "':'",
    "'-'",
    "'*'",
    "'/'",
    "'%'",
    "'+'",
    "'$'",
    "'{'",
    "'}'",
    "'['",
    "'..'",
    "']'",
    "'>'",
    "'<'",
    "'=='",
    "'>='",
    "'<='",
    "'!='",
    "'if'",
    "'then'",
    "'elseif'",
    "'else'",
    "'end'",
    "'loop'",
    "'in'",
    "'do'",
    "'break'",
    "'continue'",
    "'function'",
    "'thread'",
    "'return'",
    "'not'",
    "'and'",
    "'or'",
    "'true'",
    "'false'",
    "'null'",
    "'infinite'",
    "'limit'",
    "'multi'",
    "'monitor'",
    "'debug'",
    "'import'",
    "'as'",
    "'onerror'",
    "'onstop'",
    "'otherwise'",
    "'::'",
];

/// Symbolic names for token types 54..=59.
const SYMBOLIC_NAMES: [&str; 6] = ["ID", "INTEGER", "STRING", "COMMENT", "BLOCK_COMMENT", "WS"];

/// `IntervalSet.elementName` / `VocabularyImpl.getDisplayName`.
pub(crate) fn display_name(t: i32) -> String {
    match t {
        EOF => "<EOF>".to_string(),
        EPSILON => "<EPSILON>".to_string(),
        1..=53 => LITERAL_NAMES[(t - 1) as usize].to_string(),
        54..=59 => SYMBOLIC_NAMES[(t - 54) as usize].to_string(),
        _ => t.to_string(),
    }
}

/// A transition (Java `Transition` subclasses); `target` is a state number.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Trans {
    Epsilon {
        target: usize,
        outermost_precedence_return: i32,
    },
    Range {
        target: usize,
        lo: i32,
        hi: i32,
    },
    /// `target` is the rule's start state; `follow` the state after the invocation.
    Rule {
        target: usize,
        rule: usize,
        precedence: i32,
        follow: usize,
    },
    Predicate {
        target: usize,
    },
    Atom {
        target: usize,
        label: i32,
    },
    Action {
        target: usize,
    },
    Set {
        target: usize,
        set: TokSet,
    },
    NotSet {
        target: usize,
        set: TokSet,
    },
    Wildcard {
        target: usize,
    },
    Precedence {
        target: usize,
        precedence: i32,
    },
}

impl Trans {
    pub(crate) fn target(&self) -> usize {
        match *self {
            Trans::Epsilon { target, .. }
            | Trans::Range { target, .. }
            | Trans::Rule { target, .. }
            | Trans::Predicate { target }
            | Trans::Atom { target, .. }
            | Trans::Action { target }
            | Trans::Set { target, .. }
            | Trans::NotSet { target, .. }
            | Trans::Wildcard { target }
            | Trans::Precedence { target, .. } => target,
        }
    }

    /// `Transition.isEpsilon()`.
    pub(crate) fn is_epsilon(&self) -> bool {
        matches!(
            self,
            Trans::Epsilon { .. }
                | Trans::Rule { .. }
                | Trans::Predicate { .. }
                | Trans::Action { .. }
                | Trans::Precedence { .. }
        )
    }

    /// `Transition.label()` (null for epsilon and wildcard transitions).
    fn label(&self) -> Option<TokSet> {
        match *self {
            Trans::Atom { label, .. } => Some(TokSet::of(&[label])),
            Trans::Range { lo, hi, .. } => Some(TokSet::range(lo, hi)),
            Trans::Set { set, .. } | Trans::NotSet { set, .. } => Some(set),
            _ => None,
        }
    }

    /// `Transition.matches(symbol, minVocabSymbol, maxVocabSymbol)`.
    pub(crate) fn matches(&self, symbol: i32, min: i32, max: i32) -> bool {
        match *self {
            Trans::Atom { label, .. } => label == symbol,
            Trans::Range { lo, hi, .. } => symbol >= lo && symbol <= hi,
            Trans::Set { set, .. } => set.contains(symbol),
            Trans::NotSet { set, .. } => symbol >= min && symbol <= max && !set.contains(symbol),
            Trans::Wildcard { .. } => symbol >= min && symbol <= max,
            _ => false,
        }
    }
}

/// An ATN state (Java `ATNState` and subclasses, flattened).
#[derive(Debug)]
pub(crate) struct State {
    pub kind: u8,
    pub rule: usize,
    pub trans: Vec<Trans>,
    /// `ATNState.epsilonOnlyTransitions` (false for a state without transitions).
    pub epsilon_only: bool,
    /// `BlockStartState.endState`.
    pub end_state: usize,
    /// `StarLoopEntryState.isPrecedenceDecision`.
    pub precedence_decision: bool,
}

/// The deserialized ATN plus each state's `nextTokenWithinRule` set.
pub(crate) struct Atn {
    pub states: Vec<State>,
    pub rule_to_stop: Vec<usize>,
    pub decision_to_state: Vec<usize>,
    pub max_token_type: i32,
    next_tokens: Vec<TokSet>,
}

/// The parser ATN (built once).
pub(crate) fn atn() -> &'static Atn {
    static ATN: OnceLock<Atn> = OnceLock::new();
    ATN.get_or_init(Atn::deserialize)
}

impl Atn {
    /// Java `ATNDeserializer.deserialize` for a version-3 parser ATN (no lexer actions, no
    /// rule-bypass transitions), followed by `markPrecedenceDecisions`.
    fn deserialize() -> Atn {
        let mut data: Vec<i32> = SERIALIZED_ATN.iter().map(|&u| u as i32).collect();
        for d in data.iter_mut().skip(1) {
            *d = (*d - 2) & 0xFFFF;
        }
        let mut p = 1 + 8; // version, UUID
        let mut next = || {
            let v = data.get(p).copied().unwrap_or(0);
            p += 1;
            v
        };
        let _grammar_type = next();
        let max_token_type = next();

        // STATES
        let nstates = next() as usize;
        let mut states: Vec<State> = Vec::with_capacity(nstates);
        let mut end_states: Vec<(usize, usize)> = Vec::new();
        for i in 0..nstates {
            let kind = next() as u8;
            if kind == 0 {
                // ATNState.INVALID_TYPE: a null placeholder
                states.push(State {
                    kind,
                    rule: 0,
                    trans: Vec::new(),
                    epsilon_only: false,
                    end_state: 0,
                    precedence_decision: false,
                });
                continue;
            }
            let rule = next();
            let rule = if rule == 0xFFFF { 0 } else { rule as usize };
            if kind == LOOP_END {
                let _loop_back = next();
            } else if matches!(kind, BLOCK_START | PLUS_BLOCK_START | STAR_BLOCK_START) {
                end_states.push((i, next() as usize));
            }
            states.push(State {
                kind,
                rule,
                trans: Vec::new(),
                epsilon_only: false,
                end_state: 0,
                precedence_decision: false,
            });
        }
        for (s, e) in end_states {
            states[s].end_state = e;
        }
        let non_greedy = next();
        for _ in 0..non_greedy {
            next();
        }
        let nprec = next();
        let mut prec_starts = Vec::new();
        for _ in 0..nprec {
            prec_starts.push(next() as usize);
        }

        // RULES
        let nrules = next() as usize;
        let mut rule_to_start = Vec::with_capacity(nrules);
        for _ in 0..nrules {
            rule_to_start.push(next() as usize);
        }
        let left_recursive: Vec<bool> = rule_to_start.iter().map(|s| prec_starts.contains(s)).collect();
        let mut rule_to_stop = vec![0usize; nrules];
        for (i, s) in states.iter().enumerate() {
            if s.kind == RULE_STOP {
                rule_to_stop[s.rule] = i;
            }
        }

        // MODES (none for a parser)
        let nmodes = next();
        for _ in 0..nmodes {
            next();
        }

        // SETS: BMP sets, then SMP sets (32-bit bounds)
        let mut sets: Vec<TokSet> = Vec::new();
        for wide in [false, true] {
            let nsets = next();
            for _ in 0..nsets {
                let nintervals = next();
                let mut set = TokSet::EMPTY;
                if next() != 0 {
                    set.add(EOF);
                }
                for _ in 0..nintervals {
                    let (lo, hi) = if wide {
                        let lo = next() | (next() << 16);
                        let hi = next() | (next() << 16);
                        (lo, hi)
                    } else {
                        (next(), next())
                    };
                    set.add_all(TokSet::range(lo, hi));
                }
                sets.push(set);
            }
        }

        // EDGES
        let nedges = next();
        for _ in 0..nedges {
            let (src, trg, ttype, a1, a2, a3) = (next() as usize, next() as usize, next(), next(), next(), next());
            let t = match ttype {
                1 => Trans::Epsilon { target: trg, outermost_precedence_return: -1 },
                2 => Trans::Range { target: trg, lo: if a3 != 0 { EOF } else { a1 }, hi: a2 },
                3 => Trans::Rule { target: a1 as usize, rule: a2 as usize, precedence: a3, follow: trg },
                4 => Trans::Predicate { target: trg },
                5 => Trans::Atom { target: trg, label: if a3 != 0 { EOF } else { a1 } },
                6 => Trans::Action { target: trg },
                7 => Trans::Set { target: trg, set: sets.get(a1 as usize).copied().unwrap_or_default() },
                8 => Trans::NotSet { target: trg, set: sets.get(a1 as usize).copied().unwrap_or_default() },
                9 => Trans::Wildcard { target: trg },
                _ => Trans::Precedence { target: trg, precedence: a1 },
            };
            add_transition(&mut states, src, t);
        }

        // Rule stop states return to every follow state (derived, not serialized).
        let mut returns = Vec::new();
        for s in &states {
            for t in &s.trans {
                if let Trans::Rule { target, rule, precedence, follow } = *t {
                    let opr = if left_recursive[states[target].rule] && precedence == 0 { rule as i32 } else { -1 };
                    returns.push((
                        rule_to_stop[rule],
                        Trans::Epsilon { target: follow, outermost_precedence_return: opr },
                    ));
                }
            }
        }
        for (stop, t) in returns {
            add_transition(&mut states, stop, t);
        }

        // DECISIONS
        let ndecisions = next();
        let mut decision_to_state = Vec::new();
        for _ in 0..ndecisions {
            decision_to_state.push(next() as usize);
        }

        // markPrecedenceDecisions
        for i in 0..states.len() {
            if states[i].kind != STAR_LOOP_ENTRY || !left_recursive[states[i].rule] {
                continue;
            }
            if let Some(last) = states[i].trans.last() {
                let le = &states[last.target()];
                if le.kind == LOOP_END
                    && le.epsilon_only
                    && le.trans.first().is_some_and(|t| states[t.target()].kind == RULE_STOP)
                {
                    states[i].precedence_decision = true;
                }
            }
        }

        let mut atn = Atn { states, rule_to_stop, decision_to_state, max_token_type, next_tokens: Vec::new() };
        atn.next_tokens = (0..atn.states.len()).map(|s| atn.look(s, None)).collect();
        atn
    }

    /// `ATN.nextTokens(s)`: the tokens that can follow `s` within its rule (EPSILON when the rule
    /// can end).
    pub(crate) fn next_tokens(&self, s: usize) -> TokSet {
        self.next_tokens.get(s).copied().unwrap_or_default()
    }

    /// The follow state of the rule invocation at `invoking_state`.
    pub(crate) fn follow_of(&self, invoking_state: usize) -> usize {
        match self.states.get(invoking_state).and_then(|s| s.trans.first()) {
            Some(Trans::Rule { follow, .. }) => *follow,
            _ => invoking_state,
        }
    }

    /// `ATN.getExpectedTokens(stateNumber, context)`; `ctx` lists the invoking states of the
    /// active rule contexts, outermost first (the root context is not listed).
    pub(crate) fn expected_tokens(&self, state: usize, ctx: &[usize]) -> TokSet {
        let mut following = self.next_tokens(state);
        if !following.contains(EPSILON) {
            return following;
        }
        let mut expected = following;
        expected.remove(EPSILON);
        for &invoking in ctx.iter().rev() {
            if !following.contains(EPSILON) {
                break;
            }
            following = self.next_tokens(self.follow_of(invoking));
            expected.add_all(following);
            expected.remove(EPSILON);
        }
        if following.contains(EPSILON) {
            expected.add(EOF);
        }
        expected
    }

    /// `LL1Analyzer.LOOK(s, null, ctx)`: `ctx` = None is the null (rule-local) context;
    /// Some(stack) is the full parser context (invoking states, outermost first).
    ///
    /// `_LOOK`'s depth-first recursion runs on an explicit stack in exactly the recursive order
    /// (the `lookBusy` set and the `calledRuleStack` bits make the result order-sensitive): with
    /// the full context of a deeply nested error it would otherwise recurse through every level.
    pub(crate) fn look(&self, s: usize, ctx: Option<&[usize]>) -> TokSet {
        let mut look = TokSet::EMPTY;
        let start = match ctx {
            None => LookCtx { stack: Vec::new(), full: false },
            Some(c) => LookCtx { stack: c.iter().map(|&i| self.follow_of(i)).collect(), full: true },
        };
        let mut busy = std::collections::HashSet::new();
        let mut called = vec![false; self.rule_to_stop.len()];
        let mut work = vec![Look::Enter(s, start)];
        while let Some(w) = work.pop() {
            match w {
                Look::Called(rule, value) => called[rule] = value,
                Look::Enter(s, ctx) => {
                    if !busy.insert((s, ctx.clone())) {
                        continue;
                    }
                    let st = &self.states[s];
                    if st.kind != RULE_STOP {
                        work.push(Look::Transitions(s, ctx, 0));
                        continue;
                    }
                    if ctx.stack.is_empty() {
                        // null context: EPSILON; EMPTY (full) context: EOF (addEOF)
                        look.add(if ctx.full { EOF } else { EPSILON });
                        continue;
                    }
                    // pop the return state with the rule's called bit cleared, then restore it
                    work.push(Look::Called(st.rule, called[st.rule]));
                    called[st.rule] = false;
                    let mut parent = ctx;
                    let ret = parent.stack.pop().unwrap_or(s);
                    work.push(Look::Enter(ret, parent));
                }
                Look::Transitions(s, ctx, from) => {
                    let st = &self.states[s];
                    for (i, t) in st.trans.iter().enumerate().skip(from) {
                        match *t {
                            Trans::Rule { target, follow, .. } => {
                                let r = self.states[target].rule;
                                if called[r] {
                                    continue;
                                }
                                let mut inner = ctx.clone();
                                inner.stack.push(follow);
                                called[r] = true;
                                work.push(Look::Transitions(s, ctx, i + 1));
                                work.push(Look::Called(r, false));
                                work.push(Look::Enter(target, inner));
                                break;
                            }
                            _ if t.is_epsilon() => {
                                // epsilon, action, predicate and precedence transitions
                                work.push(Look::Transitions(s, ctx.clone(), i + 1));
                                work.push(Look::Enter(t.target(), ctx));
                                break;
                            }
                            Trans::Wildcard { .. } => look.add_all(TokSet::range(1, self.max_token_type)),
                            Trans::NotSet { set, .. } => {
                                let mut all = TokSet::range(1, self.max_token_type);
                                for x in set.iter() {
                                    all.remove(x);
                                }
                                look.add_all(all);
                            }
                            _ => {
                                if let Some(set) = t.label() {
                                    look.add_all(set);
                                }
                            }
                        }
                    }
                }
            }
        }
        look
    }
}

/// A pending step of [`Atn::look`].
enum Look {
    /// `_LOOK(s, ctx)` on first visit.
    Enter(usize, LookCtx),
    /// Continue `_LOOK`'s transition loop of state `.0` at transition `.2`.
    Transitions(usize, LookCtx, usize),
    /// Set `calledRuleStack[rule]` (the `finally` after a rule invocation or return).
    Called(usize, bool),
}

/// `LL1Analyzer` context: a return-state stack (top last) over either the null context
/// (`full == false`) or `PredictionContext.EMPTY`.
#[derive(Clone, PartialEq, Eq, Hash)]
struct LookCtx {
    stack: Vec<usize>,
    full: bool,
}

/// `ATNState.addTransition`: duplicate edges are dropped; mixing epsilon and non-epsilon edges
/// clears `epsilonOnlyTransitions`.
fn add_transition(states: &mut [State], src: usize, t: Trans) {
    let target = t.target();
    let Some(s) = states.get_mut(src) else { return };
    if s.trans.is_empty() {
        s.epsilon_only = t.is_epsilon();
    } else if s.epsilon_only != t.is_epsilon() {
        s.epsilon_only = false;
    }
    let dup = s.trans.iter().any(|e| {
        e.target() == target
            && ((e.label().is_some() && t.label().is_some() && e.label() == t.label())
                || (e.is_epsilon() && t.is_epsilon()))
    });
    if !dup {
        s.trans.push(t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atn_shape() {
        let atn = atn();
        assert_eq!(atn.states.len(), 412);
        assert_eq!(atn.max_token_type, 59);
        assert_eq!(atn.rule_to_stop.len(), 28);
        assert_eq!(atn.decision_to_state.len(), 47);
        assert_eq!(atn.decision_to_state[34], 311);
        assert!(atn.states[311].precedence_decision);
        assert!(atn.states[161].precedence_decision);
        assert!(!atn.states[1].epsilon_only); // the root's stop state has no transitions
    }

    /// `ATN.nextTokens(s)` of some states, as printed by the reference ATN (IntervalSet.toString).
    #[test]
    fn next_tokens_match_reference() {
        let r = |lo: i32, hi: i32| TokSet::range(lo, hi);
        let mut s311 = TokSet::of(&[EPSILON, 1, 38, 39]);
        s311.add_all(r(7, 11));
        s311.add_all(r(18, 23));
        assert_eq!(atn().next_tokens(311), s311); // expression loop: operators or end
        assert_eq!(atn().next_tokens(181), r(26, 28)); // elseif / else / end
        assert_eq!(atn().next_tokens(74), TokSet::of(&[1, 49])); // import: '.' or 'as'
        let mut s20 = TokSet::of(&[EPSILON, 3, 7, 13, 15, 24, 29, 45, 47]);
        s20.add_all(r(32, 37));
        s20.add_all(r(40, 42));
        s20.add_all(r(50, 51));
        s20.add_all(r(53, 56));
        assert_eq!(atn().next_tokens(20), s20); // block start: FIRST(statement) or empty
        assert_eq!(atn().next_tokens(89), TokSet::of(&[EPSILON, 52])); // after an assignment: 'otherwise' or end
        let mut s144 = TokSet::of(&[3, 7, 13, 15, 36, 37]);
        s144.add_all(r(31, 33));
        s144.add_all(r(40, 42));
        s144.add_all(r(53, 56));
        assert_eq!(atn().next_tokens(144), s144); // FIRST(fallback)
        assert_eq!(atn().next_tokens(134), TokSet::of(&[31, 54])); // a fallback block: its name or 'do'
        assert_eq!(atn().next_tokens(411), TokSet::EMPTY);
    }

    #[test]
    fn expected_tokens_display() {
        assert_eq!(TokSet::of(&[EOF, 3, 54]).display(), "{<EOF>, '(', ID}");
        assert_eq!(TokSet::of(&[28]).display(), "'end'");
        assert_eq!(TokSet::of(&[50, 51, 52, 53, 59]).display(), "{'onerror', 'onstop', 'otherwise', '::', WS}");
        assert_eq!(TokSet::EMPTY.display(), "{}");
    }
}
