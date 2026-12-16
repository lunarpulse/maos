//! Structural model-id grammars (design §5.4).
//!
//! A grammar is literal ASCII segments, typed placeholders and optional
//! groups: `claude-opus-{major}[-{minor}][-{date8}]`.
//!
//! * `{major}`, `{minor}` — one or two ASCII digits;
//! * `{date8}` — exactly eight ASCII digits;
//! * `{tier}` — one member of the family's closed `tiers` list;
//! * `[...]` — an optional group (nestable).
//!
//! A grammar compiles to a Glushkov automaton (one state per consumed
//! position, no epsilon edges). That makes two load-time questions exact
//! rather than sampled:
//!
//! * whether two grammars can match one id is non-emptiness of the language
//!   intersection, decided by product reachability;
//! * whether one grammar can parse one id two ways is reachability of an
//!   accepting product state after the two paths diverged.
//!
//! Matching is whole-string and structural; no substring or prefix test.

use super::ProfileError;
use crate::model_identity::MAX_MODEL_ID_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Class {
    Byte(u8),
    Digit,
}

impl Class {
    fn accepts(self, b: u8) -> bool {
        match self {
            Class::Byte(c) => c == b,
            Class::Digit => b.is_ascii_digit(),
        }
    }

    fn intersects(self, other: Class) -> bool {
        match (self, other) {
            (Class::Byte(a), Class::Byte(b)) => a == b,
            (Class::Byte(c), Class::Digit) | (Class::Digit, Class::Byte(c)) => c.is_ascii_digit(),
            (Class::Digit, Class::Digit) => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Role {
    Literal,
    Major,
    Minor,
    Date8,
    Tier,
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct Position {
    class: Class,
    role: Role,
}

impl Position {
    pub(crate) const fn new(class: Class, role: Role) -> Self {
        Self { class, role }
    }
}

enum Node {
    Pos(usize),
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Opt(Box<Node>),
}

/// The structured parts of an id that matched a grammar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Captures {
    pub major: u32,
    /// `None` when the id carries no minor group; callers treat it as 0.
    pub minor: Option<u32>,
    /// The `{date8}` digits when the id carries a snapshot date.
    pub date8: Option<[u8; 8]>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Grammar {
    positions: Vec<Position>,
    first: Vec<usize>,
    follow: Vec<Vec<usize>>,
    accepting: Vec<bool>,
}

struct Builder<'a> {
    src: &'a [u8],
    at: usize,
    tiers: &'a [String],
    positions: Vec<Position>,
    major: usize,
    minor: usize,
    date8: usize,
    tier: usize,
}

fn invalid(grammar: &str, why: impl std::fmt::Display) -> ProfileError {
    ProfileError::Invalid(format!("grammar `{grammar}`: {why}"))
}

impl Builder<'_> {
    fn push(&mut self, class: Class, role: Role) -> Node {
        self.positions.push(Position { class, role });
        Node::Pos(self.positions.len() - 1)
    }

    fn digits(&mut self, count_min: usize, count_max: usize, role: Role) -> Node {
        let mut seq = Vec::new();
        for i in 0..count_max {
            let p = self.push(Class::Digit, role);
            seq.push(if i < count_min {
                p
            } else {
                Node::Opt(Box::new(p))
            });
        }
        Node::Seq(seq)
    }

    fn parse_seq(&mut self, grammar: &str, depth: usize) -> Result<Node, ProfileError> {
        let mut items = Vec::new();
        while self.at < self.src.len() {
            let c = self.src[self.at];
            match c {
                b']' => {
                    if depth == 0 {
                        return Err(invalid(grammar, "unmatched `]`"));
                    }
                    return Ok(Node::Seq(items));
                }
                b'[' => {
                    self.at += 1;
                    let group = self.parse_seq(grammar, depth + 1)?;
                    if self.at >= self.src.len() {
                        return Err(invalid(grammar, "unterminated `[`"));
                    }
                    self.at += 1; // consume `]`
                    if matches!(&group, Node::Seq(v) if v.is_empty()) {
                        return Err(invalid(grammar, "empty optional group"));
                    }
                    items.push(Node::Opt(Box::new(group)));
                }
                b'{' => {
                    let rest = &self.src[self.at + 1..];
                    let end = rest
                        .iter()
                        .position(|b| *b == b'}')
                        .ok_or_else(|| invalid(grammar, "unterminated `{`"))?;
                    let name = std::str::from_utf8(&rest[..end]).unwrap_or("");
                    self.at += end + 2;
                    let node = match name {
                        "major" => {
                            if depth != 0 {
                                return Err(invalid(
                                    grammar,
                                    "`{major}` must not sit inside an optional group",
                                ));
                            }
                            self.major += 1;
                            self.digits(1, 2, Role::Major)
                        }
                        "minor" => {
                            self.minor += 1;
                            self.digits(1, 2, Role::Minor)
                        }
                        "date8" => {
                            self.date8 += 1;
                            self.digits(8, 8, Role::Date8)
                        }
                        "tier" => {
                            self.tier += 1;
                            if self.tiers.is_empty() {
                                return Err(invalid(
                                    grammar,
                                    "`{tier}` needs a non-empty `tiers` list",
                                ));
                            }
                            let mut alts = Vec::new();
                            for tier in self.tiers {
                                let mut seq = Vec::new();
                                for b in tier.bytes() {
                                    seq.push(self.push(Class::Byte(b), Role::Tier));
                                }
                                alts.push(Node::Seq(seq));
                            }
                            Node::Alt(alts)
                        }
                        other => {
                            return Err(invalid(
                                grammar,
                                format!("unknown placeholder `{{{other}}}`"),
                            ))
                        }
                    };
                    items.push(node);
                }
                b'}' => return Err(invalid(grammar, "unmatched `}`")),
                0x21..=0x7e => {
                    self.at += 1;
                    items.push(self.push(Class::Byte(c), Role::Literal));
                }
                _ => {
                    return Err(invalid(
                        grammar,
                        "literals must be printable ASCII without spaces",
                    ))
                }
            }
        }
        if depth != 0 {
            return Err(invalid(grammar, "unterminated `[`"));
        }
        Ok(Node::Seq(items))
    }
}

struct Analysis {
    nullable: bool,
    first: Vec<usize>,
    last: Vec<usize>,
}

fn analyze(node: &Node, follow: &mut [Vec<usize>]) -> Analysis {
    match node {
        Node::Pos(p) => Analysis {
            nullable: false,
            first: vec![*p],
            last: vec![*p],
        },
        Node::Opt(inner) => {
            let mut a = analyze(inner, follow);
            a.nullable = true;
            a
        }
        Node::Alt(alts) => {
            let mut out = Analysis {
                nullable: false,
                first: vec![],
                last: vec![],
            };
            for alt in alts {
                let a = analyze(alt, follow);
                out.nullable |= a.nullable;
                out.first.extend(a.first);
                out.last.extend(a.last);
            }
            out
        }
        Node::Seq(items) => {
            let mut acc = Analysis {
                nullable: true,
                first: vec![],
                last: vec![],
            };
            for item in items {
                let b = analyze(item, follow);
                for &l in &acc.last {
                    follow[l].extend(b.first.iter().copied());
                }
                let first = if acc.nullable {
                    let mut f = acc.first.clone();
                    f.extend(b.first.iter().copied());
                    f
                } else {
                    acc.first.clone()
                };
                let last = if b.nullable {
                    let mut l = b.last.clone();
                    l.extend(acc.last.iter().copied());
                    l
                } else {
                    b.last.clone()
                };
                acc = Analysis {
                    nullable: acc.nullable && b.nullable,
                    first,
                    last,
                };
            }
            acc
        }
    }
}

impl Grammar {
    /// Compile `text`. `tiers` is the family's closed tier enum.
    pub(super) fn compile(text: &str, tiers: &[String]) -> Result<Self, ProfileError> {
        if text.is_empty() {
            return Err(invalid(text, "empty grammar"));
        }
        for (i, tier) in tiers.iter().enumerate() {
            if tier.is_empty()
                || !tier
                    .bytes()
                    .all(|b| (0x21..=0x7e).contains(&b) && !b"{}[]".contains(&b))
            {
                return Err(invalid(
                    text,
                    format!("tier `{tier}` is not printable ASCII literal text"),
                ));
            }
            if tiers[..i].contains(tier) {
                return Err(invalid(text, format!("duplicate tier `{tier}`")));
            }
        }
        let mut b = Builder {
            src: text.as_bytes(),
            at: 0,
            tiers,
            positions: Vec::new(),
            major: 0,
            minor: 0,
            date8: 0,
            tier: 0,
        };
        let root = b.parse_seq(text, 0)?;
        if b.major != 1 {
            return Err(invalid(text, "needs exactly one `{major}`"));
        }
        for (name, n) in [("minor", b.minor), ("date8", b.date8), ("tier", b.tier)] {
            if n > 1 {
                return Err(invalid(
                    text,
                    format!("`{{{name}}}` appears more than once"),
                ));
            }
        }
        if b.tier == 0 && !tiers.is_empty() {
            return Err(invalid(
                text,
                "`tiers` is declared but the grammar has no `{tier}`",
            ));
        }
        let mut follow = vec![Vec::new(); b.positions.len()];
        let a = analyze(&root, &mut follow);
        for f in &mut follow {
            f.sort_unstable();
            f.dedup();
        }
        let mut first = a.first;
        first.sort_unstable();
        first.dedup();
        let mut accepting = vec![false; b.positions.len()];
        for l in a.last {
            accepting[l] = true;
        }
        Ok(Grammar {
            positions: b.positions,
            first,
            follow,
            accepting,
        })
    }

    fn start(&self) -> usize {
        self.positions.len()
    }

    fn succ(&self, state: usize) -> &[usize] {
        if state == self.start() {
            &self.first
        } else {
            &self.follow[state]
        }
    }

    fn is_accepting(&self, state: usize) -> bool {
        // `{major}` is mandatory, so the start state never accepts.
        state != self.start() && self.accepting[state]
    }

    /// Whole-string structural match; `None` when `id` is outside the language.
    pub(super) fn parse(&self, id: &str) -> Option<Captures> {
        parse_table(self, id)
    }

    /// Whole-string structural match for a transport-sized model id; `None`
    /// when `id` is empty, longer than [`MAX_MODEL_ID_BYTES`] or the
    /// position count, or outside the language. Allocation-free.
    pub(crate) fn parse_wire(&self, id: &str) -> Option<Captures> {
        let bytes = id.as_bytes();
        if bytes.is_empty()
            || bytes.len() > self.positions.len()
            || bytes.len() > MAX_MODEL_ID_BYTES
        {
            return None;
        }
        search_on_stack(self, bytes)
    }

    /// Can one id be parsed in two different ways by this grammar?
    pub(super) fn is_self_ambiguous(&self) -> bool {
        use std::collections::HashSet;
        let n = self.positions.len() + 1;
        let mut seen: HashSet<(usize, usize, bool)> = HashSet::new();
        let mut stack = vec![(self.start(), self.start(), false)];
        seen.insert(stack[0]);
        while let Some((a, b, diverged)) = stack.pop() {
            if diverged && self.is_accepting(a) && self.is_accepting(b) {
                return true;
            }
            for &qa in self.succ(a) {
                for &qb in self.succ(b) {
                    if !self.positions[qa]
                        .class
                        .intersects(self.positions[qb].class)
                    {
                        continue;
                    }
                    let next = (qa, qb, diverged || qa != qb);
                    debug_assert!(qa < n && qb < n);
                    if seen.insert(next) {
                        stack.push(next);
                    }
                }
            }
        }
        false
    }

    /// Exact language-intersection test: can any id match both grammars?
    pub(super) fn intersects(&self, other: &Grammar) -> bool {
        use std::collections::HashSet;
        let mut seen: HashSet<(usize, usize)> = HashSet::new();
        let mut stack = vec![(self.start(), other.start())];
        seen.insert(stack[0]);
        while let Some((a, b)) = stack.pop() {
            if self.is_accepting(a) && other.is_accepting(b) {
                return true;
            }
            for &qa in self.succ(a) {
                for &qb in other.succ(b) {
                    if self.positions[qa]
                        .class
                        .intersects(other.positions[qb].class)
                        && seen.insert((qa, qb))
                    {
                        stack.push((qa, qb));
                    }
                }
            }
        }
        false
    }
}

/// Whole-string match by iterative depth-first search over the acyclic
/// automaton. An id that is empty or longer than the position count cannot
/// match and bails first. Otherwise the path is at most `bytes.len()` deep:
/// ids up to [`MAX_MODEL_ID_BYTES`] (everything the transport admits) use
/// fixed stack scratch with no heap; only longer offline ids use scratch
/// sized to the input. Both run the same matcher [`search`].
///
/// The first accepted path is the only one because a validated automaton has
/// a unique path per `(depth, state)`: were two equal-prefix paths to reach
/// one state at one depth they would share the same productive suffix and the
/// grammar would be ambiguous, which load-time validation rejects. So each
/// `(depth, state)` is explored at most once and there is no repeated
/// traversal.
fn parse_table(table: &Grammar, id: &str) -> Option<Captures> {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > table.positions.len() {
        return None;
    }
    if bytes.len() <= MAX_MODEL_ID_BYTES {
        search_on_stack(table, bytes)
    } else {
        let mut states = vec![0usize; bytes.len() + 1];
        let mut cursor = vec![0usize; bytes.len() + 1];
        search(table, bytes, &mut states, &mut cursor)
    }
}

fn search_on_stack(table: &Grammar, bytes: &[u8]) -> Option<Captures> {
    let mut states = [0usize; MAX_MODEL_ID_BYTES + 1];
    let mut cursor = [0usize; MAX_MODEL_ID_BYTES + 1];
    search(table, bytes, &mut states, &mut cursor)
}

/// The matcher proper; `states` and `cursor` hold at least `bytes.len() + 1`
/// entries of `(state, next-successor)` per depth.
fn search(
    table: &Grammar,
    bytes: &[u8],
    states: &mut [usize],
    cursor: &mut [usize],
) -> Option<Captures> {
    states[0] = table.start();
    cursor[0] = 0;
    let mut depth = 0usize;
    loop {
        if depth == bytes.len() {
            // `{major}` is mandatory, so the start state never accepts.
            if depth > 0 && table.accepting[states[depth]] {
                return capture(table, bytes, &states[1..=depth]);
            }
        } else {
            let succ = table.succ(states[depth]);
            let mut i = cursor[depth];
            while i < succ.len() && !table.positions[succ[i]].class.accepts(bytes[depth]) {
                i += 1;
            }
            if i < succ.len() {
                cursor[depth] = i + 1;
                states[depth + 1] = succ[i];
                cursor[depth + 1] = 0;
                depth += 1;
                continue;
            }
        }
        if depth == 0 {
            return None;
        }
        depth -= 1;
    }
}

fn capture(table: &Grammar, bytes: &[u8], path: &[usize]) -> Option<Captures> {
    let (mut major, mut minor, mut has_minor) = (0u32, 0u32, false);
    let (mut date, mut date_len) = ([0u8; 8], 0usize);
    for (&state, &byte) in path.iter().zip(bytes) {
        match table.positions[state].role {
            Role::Major => major = major.checked_mul(10)?.checked_add(u32::from(byte - b'0'))?,
            Role::Minor => {
                has_minor = true;
                minor = minor.checked_mul(10)?.checked_add(u32::from(byte - b'0'))?;
            }
            Role::Date8 => {
                *date.get_mut(date_len)? = byte;
                date_len += 1;
            }
            Role::Literal | Role::Tier => {}
        }
    }
    Some(Captures {
        major,
        minor: has_minor.then_some(minor),
        date8: (date_len == 8).then_some(date),
    })
}
