//! The part of `java.util.regex.Pattern` (JDK 25) that the expression of a glob can reach:
//! `RemoveQEQuoting`, the parser (`expr`, `sequence`, `group0`, `atom`, `closure`, `clazz`,
//! `range`, `escape`, `family` and the numeric escapes) and the nodes it builds (`Begin`,
//! `Dollar`, `Slice`, `CharProperty`, `NFCCharProperty`, `CharPropertyGreedy`, `Curly`, pure
//! groups with `Branch`), compiled with no flag or with `CANON_EQ` only.
//!
//! The parser keeps Java's cursor arithmetic (`peek`, `next`, `read`, `skip`, `unread` over the
//! code points with their double zero terminator), so that an expression is read, and rejected,
//! exactly where Java does. Two things are done another way, for the same answers: the groups
//! and the classes are read by loops instead of a recursion, and what is built is a list of
//! instructions that the matcher walks with a stack of its own and a table of the states it has
//! tried — Java's nodes call each other, which costs it its stack on a long pattern and
//! exponential time on one like `*a*a*a*b`.
//!
//! What `Globs` never writes is not here: the other group kinds, lazy and possessive
//! quantifiers, counted repetition, back references and the flags; reaching one of them is the
//! error [`NOT_SUPPORTED`]. Three things Java knows are not known here (see the parent module):
//! character names (`\N{…}`), character properties (`\p{…}`) and how deep the JVM's stack is.

use super::canon;

/// A syntax error's description (Java `PatternSyntaxException.getDescription()`).
pub(super) type Description = String;

type Parsed<T> = Result<T, Description>;

/// The description of a construct that `Globs.toUnixRegexPattern` cannot produce.
pub(super) const NOT_SUPPORTED: &str = "Pattern is not supported";

/// Whether canonical equivalence is built in. Not for wasm32: no matcher there is the macOS
/// JDK's (`Glob::canonical` does not exist there), and without this its tables would still be
/// in the module.
const CANONICAL: bool = cfg!(not(target_arch = "wasm32"));

/// An index into [`Program::preds`].
type PredId = usize;

/// A character predicate (Java `CharPredicate` and the lambdas of `Pattern` and
/// `CharPredicates`).
#[derive(Clone, Copy, Debug)]
enum Pred {
    /// `Single` / `SingleS`.
    Single(u32),
    /// `Range`.
    Range(u32, u32),
    /// A `BitClass`, by its index in [`Program::bits`]: a class's code points below 256, one
    /// bit each. Java keeps adding to the one object a class has, so what a predicate built
    /// earlier sees is the class's final set.
    Bits(usize),
    /// `union`.
    Union(PredId, PredId),
    /// `and`.
    And(PredId, PredId),
    /// `negate`.
    Not(PredId),
    /// `DOT`: anything but a line terminator.
    Dot,
    /// `ASCII_DIGIT` (`\d`).
    Digit,
    /// `ASCII_WORD` (`\w`).
    Word,
    /// `ASCII_SPACE` (`\s`).
    Space,
    /// `HorizWS` (`\h`).
    HorizWs,
    /// `VertWS` (`\v`).
    VertWs,
}

/// What a class or `.` matches, and how: one code point (`CharProperty`), or under `CANON_EQ`
/// a class's `NFCCharProperty`.
#[derive(Clone, Copy, Debug)]
struct Atom {
    pred: PredId,
    nfc: bool,
}

/// A parsed node that is no group.
#[derive(Debug)]
enum Node {
    /// `^` (`Begin`).
    Begin,
    /// `$` (`Dollar`, not multiline).
    Dollar,
    /// Literal code points (`Slice`, or a `CharProperty` of one `Single`).
    Chars(Vec<u32>),
    /// A class or `.`.
    One(Atom),
    /// A class or `.` followed by `*` (`CharPropertyGreedy`; `Curly` over an `NFCCharProperty`).
    Star(Atom),
}

/// One instruction of a compiled expression: a node with the instruction that follows it.
#[derive(Debug)]
enum Inst {
    Begin(usize),
    Dollar(usize),
    Chars(Vec<u32>, usize),
    One(Atom, usize),
    Star(Atom, usize),
    /// The alternatives of a group (Java `Branch`), each by its first instruction.
    Split(Vec<usize>),
    /// The end of the expression (Java `LastNode` under `matches()`).
    Accept,
}

/// The instruction [`Inst::Accept`], which every program starts with.
const ACCEPT: usize = 0;

/// The `next` of an instruction that is not known yet.
const PENDING: usize = usize::MAX;

/// A place that waits for the instruction that follows: an instruction's `next`, or an empty
/// alternative of a [`Inst::Split`] (which goes on directly, as in Java's `Branch`).
#[derive(Clone, Copy, Debug)]
enum Out {
    Next(usize),
    Alternative(usize, usize),
}

/// A part of the expression as instructions — a node, a sequence, a group: its first
/// instruction, if it has any, and the places that wait for what follows it.
#[derive(Debug, Default)]
struct Piece {
    entry: Option<usize>,
    outs: Vec<Out>,
    /// Whether several paths can reach what follows at one position: after a repetition, a
    /// class of several candidates or a group of alternatives.
    join: bool,
}

/// The parser of one expression (Java `Pattern.compile()` after `normalize`).
struct Parser {
    /// The expression's code points and two zeros (Java `temp`).
    temp: Vec<u32>,
    cursor: usize,
    /// Java `patternLength`, in code points.
    len: usize,
    canon_eq: bool,
    insts: Vec<Inst>,
    /// The instructions that several paths can reach at one position.
    joined: Vec<usize>,
    preds: Vec<Pred>,
    bits: Vec<[u64; 4]>,
    /// The predicate an `escape` of a predefined class left (Java's field `predicate`).
    predicate: Option<PredId>,
    /// The node an `escape` outside a class left (Java's double return through `root`).
    root: Option<Node>,
}

/// A character class being read: the locals of one Java `clazz` call.
struct Class {
    /// Whether the class ends by consuming its `]`: not for the right-hand side of `&&` written
    /// without brackets (`abc&&def`), which ends where the class around it does.
    consume: bool,
    prev: Option<PredId>,
    curr: Option<PredId>,
    /// The class's bits, by its index in [`Parser::bits`].
    bits: usize,
    is_neg: bool,
    has_bits: bool,
    /// While the classes right of a `&&` are read: their union so far.
    right: Option<Option<PredId>>,
}

fn is_ascii_digit(ch: u32) -> bool {
    (0x30..=0x39).contains(&ch)
}

fn is_ascii_alpha(ch: u32) -> bool {
    (0x41..=0x5a).contains(&ch) || (0x61..=0x7a).contains(&ch)
}

/// `ASCII.isHexDigit`.
fn is_hex_digit(ch: u32) -> bool {
    is_ascii_digit(ch) || (0x41..=0x46).contains(&ch) || (0x61..=0x66).contains(&ch)
}

/// `ASCII.toDigit` of a hexadecimal digit.
fn to_digit(ch: u32) -> u32 {
    char::from_u32(ch).and_then(|c| c.to_digit(16)).unwrap_or(0)
}

/// `'0' <= ch <= '7'` (Java `((ch-'0')|('7'-ch)) >= 0`).
fn is_octal_digit(ch: u32) -> bool {
    (0x30..=0x37).contains(&ch)
}

fn is(ch: u32, c: char) -> bool {
    ch == c as u32
}

/// The text of code points for a description (Java `new String(temp, i, n)`).
fn text(points: &[u32]) -> String {
    points.iter().map(|&p| char::from_u32(p).unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

/// Java `Pattern.RemoveQEQuoting`: `\Q…\E` rewritten with every quoted character escaped.
/// `temp` is the expression without its terminator.
fn remove_qe_quoting(temp: Vec<u32>) -> Vec<u32> {
    let len = temp.len();
    let at = |i: usize| temp.get(i).copied().unwrap_or(0);
    let mut i = 0;
    while i + 1 < len {
        if !is(temp[i], '\\') {
            i += 1;
        } else if !is(temp[i + 1], 'Q') {
            i += 2;
        } else {
            break;
        }
    }
    if i + 1 >= len {
        return temp; // no \Q sequence found
    }
    let mut out: Vec<u32> = temp[..i].to_vec();
    i += 2;
    let mut in_quote = true;
    let mut begin_quote = true;
    while i < len {
        let c = temp[i];
        i += 1;
        if c >= 0x80 || is_ascii_alpha(c) {
            out.push(c);
        } else if is_ascii_digit(c) {
            if begin_quote {
                // A \u or \x escape could be before this quote: the digit must not join it.
                out.extend_from_slice(&['\\' as u32, 'x' as u32, '3' as u32]);
            }
            out.push(c);
        } else if !is(c, '\\') {
            if in_quote {
                out.push('\\' as u32);
            }
            out.push(c);
        } else if in_quote {
            if is(at(i), 'E') {
                i += 1;
                in_quote = false;
            } else {
                out.extend_from_slice(&['\\' as u32, '\\' as u32]);
            }
        } else if is(at(i), 'Q') {
            i += 1;
            in_quote = true;
            begin_quote = true;
            continue;
        } else {
            out.push(c);
            if i != len {
                out.push(temp[i]);
                i += 1;
            }
        }
        begin_quote = false;
    }
    out
}

impl Parser {
    fn pred(&mut self, p: Pred) -> PredId {
        self.preds.push(p);
        self.preds.len() - 1
    }

    fn at(&self, i: usize) -> u32 {
        self.temp.get(i).copied().unwrap_or(0)
    }

    /// Java `peek`.
    fn peek(&self) -> u32 {
        self.at(self.cursor)
    }

    /// Java `read` (and `readEscaped`: there is no COMMENTS flag).
    fn read(&mut self) -> u32 {
        let ch = self.at(self.cursor);
        self.cursor += 1;
        ch
    }

    /// Java `next` (and `nextEscaped`).
    fn next(&mut self) -> u32 {
        self.cursor += 1;
        self.at(self.cursor)
    }

    /// Java `skip`.
    fn skip(&mut self) -> u32 {
        let ch = self.at(self.cursor + 1);
        self.cursor += 2;
        ch
    }

    /// Java `unread`.
    fn unread(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    /// The instruction of `node`, waiting for what follows it.
    fn emit(&mut self, node: Node) -> Piece {
        let (inst, join) = match node {
            Node::Begin => (Inst::Begin(PENDING), false),
            Node::Dollar => (Inst::Dollar(PENDING), false),
            Node::Chars(points) => (Inst::Chars(points, PENDING), false),
            Node::One(atom) => (Inst::One(atom, PENDING), atom.nfc),
            Node::Star(atom) => (Inst::Star(atom, PENDING), true),
        };
        self.insts.push(inst);
        let at = self.insts.len() - 1;
        Piece { entry: Some(at), outs: vec![Out::Next(at)], join }
    }

    /// What follows `piece` is the instruction `next`.
    fn connect(&mut self, piece: &Piece, next: usize) {
        for out in &piece.outs {
            match (*out, self.insts.get_mut(out.at())) {
                (Out::Alternative(_, k), Some(Inst::Split(entries))) => entries[k] = next,
                (_, Some(Inst::Begin(n) | Inst::Dollar(n) | Inst::Chars(_, n) | Inst::One(_, n) | Inst::Star(_, n))) => *n = next,
                _ => {}
            }
        }
        if piece.join && !piece.outs.is_empty() {
            self.joined.push(next);
        }
    }

    /// `piece` after what `sequence` has.
    fn append(&mut self, sequence: &mut Piece, piece: Piece) {
        let Some(entry) = piece.entry else {
            return; // a group of nothing
        };
        self.connect(sequence, entry);
        if sequence.entry.is_none() {
            sequence.entry = Some(entry);
        }
        sequence.outs = piece.outs;
        sequence.join = piece.join;
    }

    /// The alternatives of an expression as one piece (Java `Branch`; one alternative is itself).
    fn branch(&mut self, mut alternatives: Vec<Piece>) -> Piece {
        if alternatives.len() <= 1 {
            return alternatives.pop().unwrap_or_default();
        }
        let at = self.insts.len();
        let mut entries = Vec::with_capacity(alternatives.len());
        let mut outs = Vec::new();
        for (k, alternative) in alternatives.into_iter().enumerate() {
            match alternative.entry {
                Some(entry) => {
                    entries.push(entry);
                    outs.extend(alternative.outs);
                }
                None => {
                    entries.push(PENDING);
                    outs.push(Out::Alternative(at, k));
                }
            }
        }
        self.insts.push(Inst::Split(entries));
        Piece { entry: Some(at), outs, join: true }
    }

    /// Java `expr`, `sequence` and `group0`: the whole expression, as instructions that end in
    /// [`ACCEPT`]; the first of them is returned.
    ///
    /// In Java the three call each other once for each group. A glob's groups do not nest, but
    /// its expression's can (a quotation can hide the end of one group and the start of
    /// another), as deep as the pattern is long. So this is one loop over the groups that are
    /// open, innermost last, and it builds no tree.
    fn expr(&mut self) -> Parsed<usize> {
        /// A group being read (the expression itself is the first): the alternatives it has
        /// and the sequence it is in.
        #[derive(Default)]
        struct Open {
            alternatives: Vec<Piece>,
            sequence: Piece,
        }
        let mut open = vec![Open::default()];
        loop {
            let ch = self.peek();
            let node = match char::from_u32(ch) {
                Some('(') => {
                    // group0: `(?:` is the one group kind a glob's expression has
                    if !is(self.next(), '?') {
                        return Err(NOT_SUPPORTED.to_string());
                    }
                    match char::from_u32(self.skip()) {
                        Some(':') => {}
                        // the other kinds, and the flags that `(?` can be followed by
                        Some('=' | '!' | '>' | '<' | ')' | '-' | 'i' | 'm' | 's' | 'd' | 'u' | 'c' | 'x' | 'U') => {
                            return Err(NOT_SUPPORTED.to_string());
                        }
                        Some('$' | '@') => return Err("Unknown group type".to_string()),
                        // no flag and no `:` — where canonical equivalence made a group of the
                        // `:` and a combining mark after it (see `canon`)
                        _ => return Err("Unknown inline modifier".to_string()),
                    }
                    open.push(Open::default());
                    continue;
                }
                Some('|') => {
                    // expr: the next alternative
                    self.next();
                    if let Some(group) = open.last_mut() {
                        let sequence = std::mem::take(&mut group.sequence);
                        group.alternatives.push(sequence);
                    }
                    continue;
                }
                Some(')') | Some('\0') if is(ch, ')') || self.cursor >= self.len => {
                    // the sequence ends here, and so does the expression it is in
                    let Some(mut group) = open.pop() else {
                        return Err(NOT_SUPPORTED.to_string());
                    };
                    group.alternatives.push(group.sequence);
                    let piece = self.branch(group.alternatives);
                    let Some(outer) = open.last_mut() else {
                        // the whole expression: the caller looks at what is left of the pattern
                        self.connect(&piece, ACCEPT);
                        return Ok(piece.entry.unwrap_or(ACCEPT));
                    };
                    if !is(self.read(), ')') {
                        return Err("Unclosed group".to_string()); // Java `accept(')', …)`
                    }
                    // a group handles its own closure: there is none after a glob's
                    if matches!(char::from_u32(self.peek()), Some('*' | '?' | '+' | '{')) {
                        return Err(NOT_SUPPORTED.to_string());
                    }
                    let mut sequence = std::mem::take(&mut outer.sequence);
                    self.append(&mut sequence, piece);
                    if let Some(outer) = open.last_mut() {
                        outer.sequence = sequence;
                    }
                    continue;
                }
                Some('[') => {
                    let pred = self.clazz()?;
                    Node::One(Atom { pred, nfc: self.canon_eq })
                }
                Some('\\') => {
                    let escaped = self.next();
                    if is(escaped, 'p') || is(escaped, 'P') {
                        let mut one_letter = true;
                        if is(self.next(), '{') {
                            one_letter = false;
                        } else {
                            self.unread();
                        }
                        let pred = self.family(one_letter)?;
                        Node::One(Atom { pred, nfc: self.canon_eq })
                    } else {
                        self.unread();
                        self.atom()?
                    }
                }
                Some('^') => {
                    self.next();
                    Node::Begin
                }
                Some('$') => {
                    self.next();
                    Node::Dollar
                }
                Some('.') => {
                    self.next();
                    let pred = self.pred(Pred::Dot);
                    Node::One(Atom { pred, nfc: false })
                }
                Some(c @ ('?' | '*' | '+')) => {
                    self.next();
                    return Err(format!("Dangling meta character '{c}'"));
                }
                // a dangling ] or } is a literal, like everything else
                _ => self.atom()?,
            };
            let node = self.closure(node)?;
            let piece = self.emit(node);
            if let Some(group) = open.last_mut() {
                let mut sequence = std::mem::take(&mut group.sequence);
                self.append(&mut sequence, piece);
                if let Some(group) = open.last_mut() {
                    group.sequence = sequence;
                }
            }
        }
    }

    /// Java `atom`: a run of literal characters.
    fn atom(&mut self) -> Parsed<Node> {
        let mut buffer: Vec<u32> = Vec::new();
        let mut prev = self.cursor;
        let mut ch = self.peek();
        loop {
            match char::from_u32(ch) {
                Some('*' | '+' | '?' | '{') => {
                    if buffer.len() > 1 {
                        self.cursor = prev; // unwind one character: the quantifier is its own
                        buffer.pop();
                    }
                    break;
                }
                Some('$' | '.' | '^' | '(' | '[' | '|' | ')') => break,
                Some('\\') => {
                    let escaped = self.next();
                    if is(escaped, 'p') || is(escaped, 'P') {
                        if !buffer.is_empty() {
                            self.unread(); // the slice first
                            break;
                        }
                        let mut one_letter = true;
                        if is(self.next(), '{') {
                            one_letter = false;
                        } else {
                            self.unread();
                        }
                        let pred = self.family(one_letter)?;
                        return Ok(Node::One(Atom { pred, nfc: self.canon_eq }));
                    }
                    self.unread();
                    prev = self.cursor;
                    let first = buffer.is_empty();
                    match self.escape(false, first, false)? {
                        Some(point) => {
                            buffer.push(point);
                            ch = self.peek();
                            continue;
                        }
                        None if first => {
                            return self.root.take().ok_or_else(|| NOT_SUPPORTED.to_string());
                        }
                        None => {
                            self.cursor = prev; // unwind the escape: the slice first
                            break;
                        }
                    }
                }
                Some('\0') if self.cursor >= self.len => break,
                _ => {
                    prev = self.cursor;
                    buffer.push(ch);
                    ch = self.next();
                }
            }
        }
        Ok(Node::Chars(buffer))
    }

    /// Java `closure` and `curly`: `*` after a class or `.` is all that a glob's expression has.
    fn closure(&mut self, prev: Node) -> Parsed<Node> {
        match char::from_u32(self.peek()) {
            Some('*') => {
                let ch = self.next(); // Java `qtype`
                if is(ch, '?') || is(ch, '+') {
                    return Err(NOT_SUPPORTED.to_string());
                }
                match prev {
                    Node::One(atom) => Ok(Node::Star(atom)),
                    _ => Err(NOT_SUPPORTED.to_string()),
                }
            }
            Some('?' | '+' | '{') => Err(NOT_SUPPORTED.to_string()),
            _ => Ok(prev),
        }
    }

    /// `left` and `right` as one predicate (Java `union`), or `right` where there is no `left`.
    fn union(&mut self, left: Option<PredId>, right: PredId) -> PredId {
        match left {
            None => right,
            Some(left) => self.pred(Pred::Union(left, right)),
        }
    }

    /// The start of a Java `clazz` call: a class opened on top of `open`, the cursor moved onto
    /// its first character (past a `^` that negates it), which is returned.
    fn open_class(&mut self, open: &mut Vec<Class>, consume: bool) -> u32 {
        self.bits.push([0; 4]);
        let bits = self.bits.len() - 1;
        let mut is_neg = false;
        let mut ch = self.next();
        // negates if first in a class, otherwise a literal
        if is(ch, '^') && self.cursor > 0 && is(self.at(self.cursor - 1), '[') {
            ch = self.next();
            is_neg = true;
        }
        open.push(Class { consume, prev: None, curr: None, bits, is_neg, has_bits: false, right: None });
        ch
    }

    /// Java `clazz`: a character class, the cursor on its `[`.
    ///
    /// Java calls itself for a class nested in a class and for each class right of `&&`, until
    /// its stack ends: then the description is `Stack overflow during pattern compilation` (for
    /// a few thousand classes, fewer the deeper the call). Here the classes being read are a
    /// stack of their own (`open`, innermost last), so a class nests as deep as the expression
    /// does, and Java's description of the depth is not given; a glob's classes are two deep
    /// where it is not an error anyway (see the parent module).
    fn clazz(&mut self) -> Parsed<PredId> {
        let mut open: Vec<Class> = Vec::new();
        let mut ch = self.open_class(&mut open, true);
        loop {
            let at = open.len() - 1;
            if let Some(right) = open[at].right {
                // the classes right of `&&`, up to the `]` or `&` after them
                if !is(ch, ']') && !is(ch, '&') {
                    let bracketed = is(ch, '[');
                    if !bracketed {
                        self.unread(); // abc&&def
                    }
                    ch = self.open_class(&mut open, bracketed);
                    continue;
                }
                let class = &mut open[at];
                class.right = None;
                if class.has_bits {
                    // bits used, union has high precedence
                    let b = self.pred(Pred::Bits(class.bits));
                    match class.prev {
                        None => {
                            class.prev = Some(b);
                            class.curr = Some(b);
                        }
                        Some(p) => class.prev = Some(self.pred(Pred::Union(p, b))),
                    }
                    class.has_bits = false;
                }
                if right.is_some() {
                    class.curr = right;
                }
                match (class.prev, class.curr) {
                    (None, _) => match right {
                        None => return Err("Bad class syntax".to_string()),
                        Some(r) => class.prev = Some(r),
                    },
                    (Some(_), None) => return Err("Bad intersection syntax".to_string()),
                    (Some(p), Some(c)) => class.prev = Some(self.pred(Pred::And(p, c))),
                }
                continue;
            }
            match char::from_u32(ch) {
                Some('[') => {
                    ch = self.open_class(&mut open, true);
                    continue;
                }
                Some('&') => {
                    ch = self.next();
                    if is(ch, '&') {
                        ch = self.next();
                        open[at].right = Some(None);
                        continue;
                    }
                    // a literal &
                    self.unread();
                }
                Some('\0') if self.cursor >= self.len => return Err("Unclosed character class".to_string()),
                Some(']') if open[at].prev.is_some() || open[at].has_bits => {
                    let Some(class) = open.pop() else {
                        return Err(NOT_SUPPORTED.to_string()); // never: a class is open
                    };
                    if class.consume {
                        self.next();
                    }
                    let mut pred = match class.prev {
                        None => self.pred(Pred::Bits(class.bits)),
                        Some(p) if class.has_bits => {
                            let b = self.pred(Pred::Bits(class.bits));
                            self.pred(Pred::Union(p, b))
                        }
                        Some(p) => p,
                    };
                    if class.is_neg {
                        pred = self.pred(Pred::Not(pred));
                    }
                    // the end of a call: its value goes to the class that made it
                    let Some(outer) = open.last_mut() else {
                        return Ok(pred);
                    };
                    match outer.right {
                        // one more class right of `&&`
                        Some(right) => outer.right = Some(Some(self.union(right, pred))),
                        // a class nested in the class
                        None => {
                            outer.curr = Some(pred);
                            outer.prev = Some(self.union(outer.prev, pred));
                        }
                    }
                    ch = self.peek();
                    continue;
                }
                _ => {}
            }
            let curr = self.range(open[at].bits)?;
            let class = &mut open[at];
            class.curr = curr;
            match curr {
                None => class.has_bits = true, // the bits used
                Some(member) => class.prev = Some(self.union(class.prev, member)),
            }
            ch = self.peek();
        }
    }

    /// Java `bitsOrSingle`: `None` when the code point went into the class's bits.
    fn bits_or_single(&mut self, bits: usize, ch: u32) -> Option<PredId> {
        if ch < 256 {
            self.bits[bits][(ch / 64) as usize] |= 1 << (ch % 64);
            return None;
        }
        Some(self.pred(Pred::Single(ch)))
    }

    /// Java `range`: one character, range or escape of a class.
    fn range(&mut self, bits: usize) -> Parsed<Option<PredId>> {
        let mut ch = self.peek();
        if is(ch, '\\') {
            ch = self.next();
            if is(ch, 'p') || is(ch, 'P') {
                let mut one_letter = true;
                if is(self.next(), '{') {
                    one_letter = false;
                } else {
                    self.unread();
                }
                return self.family(one_letter).map(Some);
            }
            // an ordinary escape
            let is_range = is(self.at(self.cursor + 1), '-');
            self.unread();
            match self.escape(true, true, is_range)? {
                Some(point) => ch = point,
                None => return Ok(self.predicate),
            }
        } else {
            self.next();
        }
        if is(self.peek(), '-') {
            let end_range = self.at(self.cursor + 1);
            if is(end_range, '[') {
                return Ok(self.bits_or_single(bits, ch));
            }
            if !is(end_range, ']') {
                self.next();
                // an escape that is a predefined class is no end of a range: Java's -1 < ch
                let end = if is(self.peek(), '\\') {
                    self.escape(true, false, true)?
                } else {
                    Some(self.read())
                };
                return match end {
                    Some(m) if m >= ch => Ok(Some(self.pred(Pred::Range(ch, m)))),
                    _ => Err("Illegal character range".to_string()),
                };
            }
        }
        Ok(self.bits_or_single(bits, ch))
    }

    /// The predicate of a predefined class escape (`\d`, `\s`, …): Java sets `predicate` and,
    /// outside a class, `root`, and returns -1.
    fn predefined(&mut self, inclass: bool, create: bool, class: Pred, negated: bool) -> Option<u32> {
        if create {
            let mut pred = self.pred(class);
            if negated {
                pred = self.pred(Pred::Not(pred));
            }
            self.predicate = Some(pred);
            if !inclass {
                self.root = Some(Node::One(Atom { pred, nfc: false }));
            }
        }
        None
    }

    /// Java `escape`: the code point an escape sequence stands for, or `None` (Java's -1) for
    /// one that is not a single character. The cursor is on the backslash.
    fn escape(&mut self, inclass: bool, create: bool, is_range: bool) -> Parsed<Option<u32>> {
        let ch = self.skip();
        let Some(c) = char::from_u32(ch) else {
            return Ok(Some(ch));
        };
        match c {
            '0' => return self.o().map(Some),
            // back references, anchors and boundaries: not in a class, and never in a glob's
            // expression outside one
            '1'..='9' | 'A' | 'B' | 'G' | 'R' | 'X' | 'Z' | 'b' | 'k' | 'z' => {
                if !inclass {
                    return Err(NOT_SUPPORTED.to_string());
                }
            }
            'D' => return Ok(self.predefined(inclass, create, Pred::Digit, true)),
            'H' => return Ok(self.predefined(inclass, create, Pred::HorizWs, true)),
            'N' => return self.n().map(Some),
            'S' => return Ok(self.predefined(inclass, create, Pred::Space, true)),
            'V' => return Ok(self.predefined(inclass, create, Pred::VertWs, true)),
            'W' => return Ok(self.predefined(inclass, create, Pred::Word, true)),
            'a' => return Ok(Some(0x07)),
            'c' => return self.c().map(Some),
            'd' => return Ok(self.predefined(inclass, create, Pred::Digit, false)),
            'e' => return Ok(Some(0x1b)),
            'f' => return Ok(Some(0x0c)),
            'h' => return Ok(self.predefined(inclass, create, Pred::HorizWs, false)),
            'n' => return Ok(Some(0x0a)),
            'r' => return Ok(Some(0x0d)),
            's' => return Ok(self.predefined(inclass, create, Pred::Space, false)),
            't' => return Ok(Some(0x09)),
            'u' => return self.u().map(Some),
            'v' => {
                // \v is VT as the start or end of a range, the vertical whitespace otherwise
                if is_range {
                    return Ok(Some(0x0b));
                }
                return Ok(self.predefined(inclass, create, Pred::VertWs, false));
            }
            'w' => return Ok(self.predefined(inclass, create, Pred::Word, false)),
            'x' => return self.x().map(Some),
            // the other letters are not escapes
            'C' | 'E' | 'F' | 'I' | 'J' | 'K' | 'L' | 'M' | 'O' | 'P' | 'Q' | 'T' | 'U' | 'Y' => {}
            'g' | 'i' | 'j' | 'l' | 'm' | 'o' | 'p' | 'q' | 'y' => {}
            _ => return Ok(Some(ch)),
        }
        Err("Illegal/unsupported escape sequence".to_string())
    }

    /// Java `c`: a control escape.
    fn c(&mut self) -> Parsed<u32> {
        if self.cursor < self.len {
            return Ok(self.read() ^ 64);
        }
        Err("Illegal control escape sequence".to_string())
    }

    /// Java `o`: an octal escape.
    fn o(&mut self) -> Parsed<u32> {
        let n = self.read();
        if is_octal_digit(n) {
            let m = self.read();
            if is_octal_digit(m) {
                let o = self.read();
                if is_octal_digit(o) && n <= '3' as u32 {
                    return Ok((n - 0x30) * 64 + (m - 0x30) * 8 + (o - 0x30));
                }
                self.unread();
                return Ok((n - 0x30) * 8 + (m - 0x30));
            }
            self.unread();
            return Ok(n - 0x30);
        }
        Err("Illegal octal escape sequence".to_string())
    }

    /// Java `x`: a hexadecimal escape.
    fn x(&mut self) -> Parsed<u32> {
        let mut n = self.read();
        if is_hex_digit(n) {
            let m = self.read();
            if is_hex_digit(m) {
                return Ok(to_digit(n) * 16 + to_digit(m));
            }
        } else if is(n, '{') && is_hex_digit(self.peek()) {
            let mut ch: u32 = 0;
            loop {
                n = self.read();
                if !is_hex_digit(n) {
                    break;
                }
                ch = (ch << 4) + to_digit(n);
                if ch > 0x10ffff {
                    return Err("Hexadecimal codepoint is too big".to_string());
                }
            }
            if !is(n, '}') {
                return Err("Unclosed hexadecimal escape sequence".to_string());
            }
            return Ok(ch);
        }
        Err("Illegal hexadecimal escape sequence".to_string())
    }

    /// Java `uxxxx`.
    fn uxxxx(&mut self) -> Parsed<u32> {
        let mut n = 0;
        for _ in 0..4 {
            let ch = self.read();
            if !is_hex_digit(ch) {
                return Err("Illegal Unicode escape sequence".to_string());
            }
            n = n * 16 + to_digit(ch);
        }
        Ok(n)
    }

    /// Java `u`: a Unicode escape, or two that are a surrogate pair.
    fn u(&mut self) -> Parsed<u32> {
        let n = self.uxxxx()?;
        if (0xd800..=0xdbff).contains(&n) {
            let cur = self.cursor;
            if is(self.read(), '\\') && is(self.read(), 'u') {
                let n2 = self.uxxxx()?;
                if (0xdc00..=0xdfff).contains(&n2) {
                    return Ok(0x10000 + ((n - 0xd800) << 10) + (n2 - 0xdc00));
                }
            }
            self.cursor = cur;
        }
        Ok(n)
    }

    /// Java `N`: a character by its Unicode name. The names are not known here: every name is
    /// unknown.
    fn n(&mut self) -> Parsed<u32> {
        if is(self.read(), '{') {
            let i = self.cursor;
            while !is(self.read(), '}') {
                if self.cursor >= self.len {
                    return Err("Unclosed character name escape sequence".to_string());
                }
            }
            let name = text(&self.temp[i..self.cursor - 1]);
            return Err(format!("Unknown character name [{name}]"));
        }
        Err("Illegal character name escape sequence".to_string())
    }

    /// Java `family`: a character property (`\p{…}`, `\pL`). The properties are not known here:
    /// every well-formed one is unknown, with Java's description of an unknown one.
    fn family(&mut self, single_letter: bool) -> Parsed<PredId> {
        self.next();
        let name = if single_letter {
            let c = self.at(self.cursor);
            self.read();
            text(&[c])
        } else {
            let i = self.cursor;
            // Java marks the end of the expression with a } so that this loop ends
            while self.cursor < self.len && !is(self.temp[self.cursor], '}') {
                self.cursor += 1;
            }
            self.cursor += 1;
            let j = self.cursor;
            if j > self.len {
                return Err("Unclosed character family".to_string());
            }
            if i + 1 >= j {
                return Err("Empty character family".to_string());
            }
            text(&self.temp[i..j - 1])
        };
        match name.split_once('=') {
            // \p{name=value}
            Some((name, value)) => {
                Err(format!("Unknown Unicode property {{name=<{}>, value=<{value}>}}", name.to_lowercase()))
            }
            None => Err(format!("Unknown character property name {{{name}}}")),
        }
    }
}

impl Out {
    /// The instruction that waits.
    fn at(self) -> usize {
        match self {
            Out::Next(at) | Out::Alternative(at, _) => at,
        }
    }
}

/// A compiled expression (Java `Pattern`).
#[derive(Debug)]
pub(super) struct Program {
    insts: Vec<Inst>,
    start: usize,
    preds: Vec<Pred>,
    bits: Vec<[u64; 4]>,
    /// For each instruction that several paths can reach at one position, its row in the
    /// matcher's table of states already tried.
    joins: Vec<Option<usize>>,
    join_count: usize,
}

impl Program {
    /// Java `Pattern.compile(expr)`, or with `canon_eq` `Pattern.compile(expr, CANON_EQ)`:
    /// `expr` as UTF-16 code units.
    pub(super) fn compile(expr: &[u16], canon_eq: bool) -> Result<Program, Description> {
        let mut points: Vec<u32> = char::decode_utf16(expr.iter().copied())
            .map(|unit| unit.map_or_else(|e| u32::from(e.unpaired_surrogate()), u32::from))
            .collect();
        let canon_eq = CANONICAL && canon_eq;
        if canon_eq {
            points = canon::normalize(&points)?;
        }
        let mut temp = remove_qe_quoting(points);
        let len = temp.len();
        temp.extend_from_slice(&[0, 0]); // Java's double zero termination
        let mut parser = Parser {
            temp,
            cursor: 0,
            len,
            canon_eq,
            insts: vec![Inst::Accept],
            joined: Vec::new(),
            preds: Vec::new(),
            bits: Vec::new(),
            predicate: None,
            root: None,
        };
        let start = parser.expr()?;
        // the extra characters of the pattern
        if parser.len != parser.cursor {
            if is(parser.peek(), ')') {
                return Err("Unmatched closing ')'".to_string());
            }
            if parser.cursor == parser.len + 1 && parser.len > 0 && is(parser.temp[parser.len - 1], '\\') {
                return Err("Unescaped trailing backslash".to_string());
            }
            return Err("Unexpected internal error".to_string());
        }
        let mut joins = vec![None; parser.insts.len()];
        let mut join_count = 0;
        for at in parser.joined {
            if joins[at].is_none() {
                joins[at] = Some(join_count);
                join_count += 1;
            }
        }
        Ok(Program { insts: parser.insts, start, preds: parser.preds, bits: parser.bits, joins, join_count })
    }

    /// Java `CharPredicate.is`.
    fn is(&self, mut pred: PredId, ch: u32) -> bool {
        // the left side of a union or an intersection is the class so far, however long: a loop
        loop {
            match self.preds[pred] {
                Pred::Single(c) => return ch == c,
                Pred::Range(lower, upper) => return lower <= ch && ch <= upper,
                Pred::Bits(b) => return ch < 256 && self.bits[b][(ch / 64) as usize] & (1 << (ch % 64)) != 0,
                Pred::Union(left, right) => {
                    if self.is(right, ch) {
                        return true;
                    }
                    pred = left;
                }
                Pred::And(left, right) => {
                    if !self.is(right, ch) {
                        return false;
                    }
                    pred = left;
                }
                Pred::Not(p) => return !self.is(p, ch),
                Pred::Dot => return ch != 0x0a && ch != 0x0d && (ch | 1) != 0x2029 && ch != 0x85,
                Pred::Digit => return is_ascii_digit(ch),
                Pred::Word => return is_ascii_digit(ch) || is_ascii_alpha(ch) || ch == '_' as u32,
                Pred::Space => return ch == 0x20 || (0x09..=0x0d).contains(&ch),
                Pred::HorizWs => {
                    return matches!(ch, 0x09 | 0x20 | 0xa0 | 0x1680 | 0x180e | 0x2000..=0x200a | 0x202f | 0x205f | 0x3000)
                }
                Pred::VertWs => return matches!(ch, 0x0a..=0x0d | 0x85 | 0x2028 | 0x2029),
            }
        }
    }

    /// Where the atom's matches of the code points at `pos` end, longest first. One code point
    /// that the predicate accepts; under `CANON_EQ` (Java `NFCCharProperty.match`) the grapheme
    /// cluster at `pos` if it is that code point alone, else each of its prefixes of two code
    /// points or more whose NFC form is one code point that the predicate accepts.
    fn ends(&self, atom: Atom, name: &[u32], pos: usize, out: &mut Vec<usize>) {
        out.clear();
        if pos >= name.len() {
            return;
        }
        if !(CANONICAL && atom.nfc) {
            if self.is(atom.pred, name[pos]) {
                out.push(pos + 1);
            }
            return;
        }
        let mut j = canon::next_boundary(name, pos, name.len());
        if j == pos + 1 {
            // a grapheme of one code point: taken as it is
            if self.is(atom.pred, name[pos]) {
                out.push(j);
            }
            return;
        }
        while pos + 1 < j {
            if let [composed] = canon::nfc(&name[pos..j])[..] {
                if self.is(atom.pred, composed) {
                    out.push(j);
                }
            }
            j -= 1;
        }
    }

    /// Java `Matcher.matches()`: whether the whole of `name` matches.
    ///
    /// Java's nodes call each other, one frame a node, and give up a path by returning; this
    /// keeps the states still to try — an instruction and a position — on a stack of its own.
    /// A state reached a second time, through another split of the same characters, is given up
    /// at once: the first visit tries everything that follows from it. Nothing a node does
    /// depends on how it was reached, so the answer is Java's, without the time Java takes for
    /// patterns like `*a*a*a*a*b`.
    pub(super) fn matches(&self, name: &[u32]) -> bool {
        let width = name.len() + 1;
        let mut tried = vec![0u64; (self.join_count * width).div_ceil(64)];
        let mut states: Vec<(usize, usize)> = vec![(self.start, 0)];
        let mut ends: Vec<usize> = Vec::new();
        while let Some((mut at, mut pos)) = states.pop() {
            loop {
                if let Some(row) = self.joins[at] {
                    let bit = row * width + pos;
                    if tried[bit / 64] & (1 << (bit % 64)) != 0 {
                        break;
                    }
                    tried[bit / 64] |= 1 << (bit % 64);
                }
                match &self.insts[at] {
                    Inst::Accept => {
                        if pos == name.len() {
                            return true;
                        }
                        break;
                    }
                    Inst::Begin(next) => {
                        if pos != 0 {
                            break;
                        }
                        at = *next;
                    }
                    Inst::Dollar(next) => {
                        if !at_dollar(name, pos) {
                            break;
                        }
                        at = *next;
                    }
                    Inst::Chars(points, next) => {
                        if !name[pos..].starts_with(points) {
                            break;
                        }
                        pos += points.len();
                        at = *next;
                    }
                    Inst::One(atom, next) => {
                        self.ends(*atom, name, pos, &mut ends);
                        let Some((&longest, shorter)) = ends.split_first() else {
                            break;
                        };
                        states.extend(shorter.iter().rev().map(|&end| (*next, end)));
                        pos = longest;
                        at = *next;
                    }
                    Inst::Star(atom, next) => {
                        // as many as there are, each taking the longest it can (an iteration
                        // is not tried again in another way), then one fewer at a time
                        loop {
                            self.ends(*atom, name, pos, &mut ends);
                            let Some(&end) = ends.first() else {
                                break;
                            };
                            states.push((*next, pos));
                            pos = end;
                        }
                        at = *next;
                    }
                    Inst::Split(entries) => {
                        let Some((&first, rest)) = entries.split_first() else {
                            break;
                        };
                        states.extend(rest.iter().rev().map(|&entry| (entry, pos)));
                        at = first;
                    }
                }
            }
        }
        false
    }
}

/// Java `Dollar.match` (not multiline): at the end, or before the line terminator that ends
/// the input.
fn at_dollar(name: &[u32], pos: usize) -> bool {
    match &name[pos..] {
        [] => true,
        [0x0a] => !(pos > 0 && name[pos - 1] == 0x0d), // not between \r and \n
        [0x0d] | [0x85] | [0x2028] | [0x2029] => true,
        [0x0d, 0x0a] => true,
        _ => false,
    }
}
