//! `rows.jsonl`: the head root recomputed from what the bundle ships, and a verdict for every row.
//!
//! This is the same judgement the standalone verifier makes of a row (`verifier.procedure`,
//! records and counting), restricted to what replay needs: the position accounting and the id rule
//! that decide whether the shipped leaves lie under the signed head, and for each row below the
//! head its leaf, its scrub receipts and its payload state. Range and gap records contribute their
//! leaves and nodes to the root and nothing else; whether an expiry or a backfill was lawful is
//! the verifier's question, not replay's.
//!
//! The two implementations are tied by a test over the golden fixture (`history: host`): per row,
//! the verdict here and the verdict of `verify.py --rows` must be the same.

use std::collections::HashMap;

use maos_audit::release_verify::sha256_hex;
use maos_tlog::bundle::decode_base64_canonical;
use maos_tlog::{
    aligned_decomposition, ClearColumns, CommittedColumns, Frontier, Gap, GapReason, RawRow, Value,
};
use serde_json::{Map, Value as Json};

use super::container::Container;
use maos_audit::trust_file::TrustFile;

use super::receipts::{series, Receipts};
use super::{Code, Early};

/// What the bundle can say about a row's payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayloadState {
    /// The payload stands as it was leafed.
    Original,
    /// The row is below `leaf_count_at_backfill`: the payload is what the database held when the
    /// evidence store was activated, which may be a pre-upgrade redaction and not the original.
    HeldAtBackfill,
    /// A scrub replaced the body before the row was leafed, or after, keeping the five columns:
    /// the bundle vouches for the replacement.
    Replaced,
    /// A scrub erased the payload and its salt: nothing but the commitment is left.
    Erased,
}

impl PayloadState {
    /// The word the verifier's `payload_states` and replay's labels use.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::HeldAtBackfill => "held_at_backfill",
            Self::Replaced => "replaced",
            Self::Erased => "erased",
        }
    }
}

/// The verdict on one row record (`verify.py --rows`: `verdict` and `payload_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowVerdict {
    /// The recomputed leaf is the shipped one. Original, held at backfill or replaced.
    Verified(PayloadState),
    /// A `pc` record whose scrub receipt is signed: an erased payload, still a counted row.
    Scrubbed,
    /// The row does not check; the word is the verifier's class (`format`, `row_mismatch`,
    /// `chain_link`, `scrub_unreceipted`, `scrub_unrecorded`) or `id_rule`.
    Failed(&'static str),
    /// A row record at or beyond the head size: counted, never judged.
    Tail,
}

impl RowVerdict {
    /// The `(verdict, payload_state)` words of `verify.py --rows`.
    pub fn words(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::Verified(state) => ("verified", Some(state.as_str())),
            Self::Scrubbed => ("scrubbed", Some(PayloadState::Erased.as_str())),
            Self::Failed(_) => ("failed", None),
            Self::Tail => ("tail", None),
        }
    }
}

/// One row record and its verdict, in file order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowReport {
    pub index: u64,
    pub id: Option<i64>,
    pub verdict: RowVerdict,
}

/// What the row shows of the columns an entry is bound to.
#[derive(Debug, Default)]
pub(super) struct Shown {
    pub timestamp_ns: Option<i64>,
    pub spirit_pid: Option<i64>,
    pub boot_nonce: Option<i64>,
    /// The kind integer: a clear leaf column, printed in the trace as its dotted name.
    pub kind: Option<i64>,
    /// The intent as the row ships it; meaningful only where the commitment vouches for it.
    pub intent: Option<Vec<u8>>,
    pub payload: Option<Vec<u8>>,
}

/// A row the entries name.
#[derive(Debug)]
pub(super) struct Fact {
    pub index: u64,
    pub verdict: RowVerdict,
    pub shown: Shown,
}

/// What the scan of `rows.jsonl` found.
#[derive(Debug)]
pub(super) struct Scan {
    /// The leaves, gap leaves and range nodes of the records below the head size fold, in an
    /// unbroken sequence, into the head's root.
    pub root_ok: bool,
    /// The rows below the head the caller asked to keep, by frame id (32 lowercase hex).
    pub rows: HashMap<String, Fact>,
    /// The row records at or beyond the head the caller asked to keep: frame id to row index.
    pub tail: HashMap<String, u64>,
    /// Faults the verifier would reject the bundle for (a gap or range it cannot account for, a
    /// receipt that does not authenticate, no verified row): refused before any entry.
    pub rejected: Vec<(Code, String)>,
}

/// The head and the boundary a scan judges against.
pub(super) struct Context<'a> {
    pub head_size: u64,
    pub head_root: [u8; 32],
    /// `leaf_count_at_backfill`: rows below this index are held as at backfill.
    pub boundary: u64,
    pub receipts: &'a Receipts,
    pub trust: &'a TrustFile,
}

fn root_failure(detail: String) -> Early {
    Early::coded(Code::EvidenceRootMismatch, detail)
}

/// A lowercase hex string as bytes: an even length, no capital, no other character.
fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let digit = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    text.as_bytes()
        .chunks(2)
        .map(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?))
        .collect()
}

pub(super) fn fixed<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != 2 * N {
        return None;
    }
    unhex(text)?.try_into().ok()
}

/// Exactly `digits` characters of lowercase hex.
pub(super) fn lower_hex(text: &str, digits: usize) -> bool {
    text.len() == digits
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A column value as the database held it (`encodings.typed_json`).
enum Owned {
    Null,
    Integer(i64),
    Real(f64),
    Text(Vec<u8>),
    Blob(Vec<u8>),
}

impl Owned {
    fn value(&self) -> Value<'_> {
        match self {
            Self::Null => Value::Null,
            Self::Integer(n) => Value::Integer(*n),
            Self::Real(f) => Value::Real(*f),
            Self::Text(t) => Value::Text(t),
            Self::Blob(b) => Value::Blob(b),
        }
    }

    fn integer(&self) -> Option<i64> {
        match self {
            Self::Integer(n) => Some(*n),
            _ => None,
        }
    }

    fn bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Text(b) | Self::Blob(b) => Some(b),
            _ => None,
        }
    }
}

/// `encodings.typed_json`. A TEXT value that is valid UTF-8 is a plain string, never `{text_hex}`,
/// except in the payload column.
fn typed(json: &Json, text_hex_utf8_ok: bool) -> Option<Owned> {
    match json {
        Json::Null => Some(Owned::Null),
        Json::Number(n) => n.as_i64().map(Owned::Integer),
        Json::String(s) => Some(Owned::Text(s.as_bytes().to_vec())),
        Json::Object(o) if o.len() == 1 => {
            let (key, value) = o.iter().next()?;
            let text = value.as_str()?;
            match key.as_str() {
                "real_bits" => {
                    let bits = u64::from_be_bytes(fixed::<8>(text)?);
                    Some(Owned::Real(f64::from_bits(bits)))
                }
                "text_hex" => {
                    let bytes = unhex(text)?;
                    if !text_hex_utf8_ok && std::str::from_utf8(&bytes).is_ok() {
                        return None;
                    }
                    Some(Owned::Text(bytes))
                }
                "hex" => Some(Owned::Blob(unhex(text)?)),
                _ => None,
            }
        }
        _ => None,
    }
}

const ROW_ALWAYS: [&str; 9] = [
    "t",
    "index",
    "id",
    "frame_id",
    "timestamp_ns",
    "spirit_pid",
    "boot_nonce",
    "kind",
    "origin",
];
const ROW_SALT_THEN: [&str; 8] = [
    "from_spirit_id",
    "to_spirit_id",
    "capability_token",
    "intent",
    "correlation_id",
    "payload",
    "leaf",
    "salt",
];
const ROW_PC_THEN: [&str; 3] = ["payload", "leaf", "pc"];
const COMMITTED: [&str; 5] = [
    "from_spirit_id",
    "to_spirit_id",
    "capability_token",
    "intent",
    "correlation_id",
];

fn has_exactly(object: &Map<String, Json>, always: &[&str], then: &[&str]) -> bool {
    object.len() == always.len() + then.len()
        && always
            .iter()
            .chain(then)
            .all(|key| object.contains_key(*key))
}

/// A parsed row record: what the leaf is recomputed from and what the row shows.
struct Parsed {
    id: i64,
    frame_hex: String,
    is_salt: bool,
    pc: Option<String>,
    /// The payload when it is a BLOB string (the form a scrub receipt's digest is over).
    payload_blob: Option<Vec<u8>>,
    shipped_leaf: [u8; 32],
    computed_leaf: [u8; 32],
    shown: Shown,
}

fn parse_row(object: &Map<String, Json>) -> Option<Parsed> {
    let is_salt = has_exactly(object, &ROW_ALWAYS, &ROW_SALT_THEN);
    if !is_salt && !has_exactly(object, &ROW_ALWAYS, &ROW_PC_THEN) {
        return None;
    }
    let id = object.get("id")?.as_i64().filter(|id| *id >= 0)?;
    let Owned::Blob(frame) = typed(object.get("frame_id")?, false)? else {
        return None;
    };
    if frame.len() != 16 {
        return None;
    }
    let timestamp = typed(object.get("timestamp_ns")?, false)?;
    let pid = typed(object.get("spirit_pid")?, false)?;
    let boot = typed(object.get("boot_nonce")?, false)?;
    let kind = typed(object.get("kind")?, false)?;
    let origin = typed(object.get("origin")?, false)?;

    let payload_json = object.get("payload")?;
    let (payload, payload_blob) = match payload_json {
        Json::Object(o) if o.len() == 1 && o.contains_key("hex") => return None,
        Json::String(s) => {
            let bytes = decode_base64_canonical(s)?;
            (Owned::Blob(bytes.clone()), Some(bytes))
        }
        other => (typed(other, true)?, None),
    };
    let shipped_leaf = fixed::<32>(object.get("leaf")?.as_str()?)?;

    let clear = ClearColumns {
        frame_id: Value::Blob(&frame),
        timestamp_ns: timestamp.value(),
        spirit_pid: pid.value(),
        boot_nonce: boot.value(),
        kind: kind.value(),
        origin: origin.value(),
    };
    let mut intent_bytes = None;
    let (computed_leaf, pc) = if is_salt {
        let mut committed_owned = Vec::with_capacity(5);
        for name in COMMITTED {
            committed_owned.push(typed(object.get(name)?, false)?);
        }
        intent_bytes = committed_owned[3].bytes().map(<[u8]>::to_vec);
        let committed = CommittedColumns {
            from_spirit_id: committed_owned[0].value(),
            to_spirit_id: committed_owned[1].value(),
            capability_token: committed_owned[2].value(),
            intent: committed_owned[3].value(),
            correlation_id: committed_owned[4].value(),
            payload_redacted: payload.value(),
        };
        let row = RawRow::encode(id, &clear, &committed).ok()?;
        let salt = fixed::<16>(object.get("salt")?.as_str()?)?;
        (row.leaf(&row.commitment(&salt)), None)
    } else {
        let pc_text = object.get("pc")?.as_str()?;
        let commitment = fixed::<32>(pc_text)?;
        let committed = CommittedColumns {
            from_spirit_id: Value::Null,
            to_spirit_id: Value::Null,
            capability_token: Value::Null,
            intent: Value::Null,
            correlation_id: Value::Null,
            payload_redacted: Value::Null,
        };
        let row = RawRow::encode(id, &clear, &committed).ok()?;
        (row.leaf(&commitment), Some(pc_text.to_owned()))
    };
    Some(Parsed {
        id,
        frame_hex: hex(&frame),
        is_salt,
        pc,
        shown: Shown {
            timestamp_ns: timestamp.integer(),
            spirit_pid: pid.integer(),
            boot_nonce: boot.integer(),
            kind: kind.integer(),
            intent: intent_bytes,
            payload: payload.bytes().map(<[u8]>::to_vec),
        },
        payload_blob,
        shipped_leaf,
        computed_leaf,
    })
}

/// The first and last insertion id a record stands for (`verifier.procedure` id rule), or `None`
/// when its id fields are missing or are not integers.
fn ids_of(kind: &str, object: &Map<String, Json>) -> Option<(i64, i64)> {
    let int = |name: &str| object.get(name)?.as_i64();
    match kind {
        "row" => {
            let id = int("id")?;
            Some((id, id))
        }
        "gap" => Some((int("after_id")?.checked_add(1)?, int("last_id")?)),
        _ => Some((int("first_id")?, int("last_id")?)),
    }
}

struct Walk<'a> {
    ctx: &'a Context<'a>,
    frontier: Frontier,
    pos: u64,
    pred: Option<i64>,
    breach: bool,
    units_ok: bool,
    line: u64,
    rows: HashMap<String, Fact>,
    tail: HashMap<String, u64>,
    gaps: Vec<GapRec>,
    ranges: Vec<RangeRec>,
    dropped_scrub: bool,
    good_rows: u64,
}

struct GapRec {
    index: u64,
    after: i64,
    last: i64,
    reason: u64,
    evidence: [u8; 32],
    id_failed: bool,
}

struct RangeRec {
    index: u64,
    count: u64,
    first: i64,
    last: i64,
    nodes: Vec<(u64, [u8; 32])>,
    id_failed: bool,
}

impl Walk<'_> {
    fn record(
        &mut self,
        line: &[u8],
        retain: &dyn Fn(&str) -> bool,
        observe: &mut dyn FnMut(&RowReport),
    ) -> Result<(), Early> {
        self.line += 1;
        let record: Json = serde_json::from_slice(line)
            .map_err(|e| root_failure(format!("rows.jsonl line {} is not JSON: {e}", self.line)))?;
        let Some(object) = record.as_object() else {
            return Err(root_failure(format!(
                "rows.jsonl line {} is not an object",
                self.line
            )));
        };
        let kind = match object.get("t").and_then(Json::as_str) {
            Some(kind @ ("row" | "gap" | "range")) => kind,
            // A record of an unknown kind is `format` to the verifier, which refuses the bundle.
            _ => {
                return Err(root_failure(format!(
                    "rows.jsonl line {} is a record of an unknown kind",
                    self.line
                )))
            }
        };
        // A boolean stands in no column of a row: the verifier refuses the whole input (strict
        // JSON, `input_unreadable`), so replay refuses it too instead of judging the rows.
        if kind == "row" && object.values().any(Json::is_boolean) {
            return Err(Early::new(
                2,
                format!(
                    "rows.jsonl line {}: a boolean stands where a column value is expected",
                    self.line
                ),
            ));
        }
        let Some(index) = object.get("index").and_then(Json::as_u64) else {
            self.breach = true;
            self.units_ok = false;
            return Ok(());
        };
        if index >= self.ctx.head_size {
            if kind == "row" {
                let id = object.get("id").and_then(Json::as_i64);
                observe(&RowReport {
                    index,
                    id,
                    verdict: RowVerdict::Tail,
                });
                if let Some(frame) = tail_frame(object).filter(|frame| retain(frame)) {
                    self.tail.entry(frame).or_insert(index);
                }
            }
            return Ok(());
        }
        let width = if kind == "range" {
            match object.get("count").and_then(Json::as_u64) {
                Some(count) if count >= 1 => count,
                _ => {
                    self.breach = true;
                    self.units_ok = false;
                    return Ok(());
                }
            }
        } else {
            1
        };
        let end = index.checked_add(width);
        if index != self.pos || end.is_none_or(|end| end > self.ctx.head_size) {
            self.breach = true;
        }
        self.pos = end.unwrap_or(u64::MAX);

        let id_failed = match ids_of(kind, object) {
            None => {
                self.pred = None;
                true
            }
            Some((first, last)) => {
                // A gap needs last_id > after_id and a range last_id >= first_id: both read
                // `last < first` once a gap's first id is after_id + 1.
                let own = matches!(kind, "gap" | "range") && last < first;
                let against_pred = self.pred.is_some_and(|pred| {
                    pred.checked_add(1).is_some_and(|next| first > next) || first <= pred
                });
                self.pred = Some(last);
                own || against_pred
            }
        };
        match kind {
            "row" => self.row(object, index, id_failed, retain, observe),
            "gap" => self.gap(object, index, id_failed),
            _ => self.range(object, index, width, id_failed),
        }
        Ok(())
    }

    fn row(
        &mut self,
        object: &Map<String, Json>,
        index: u64,
        id_failed: bool,
        retain: &dyn Fn(&str) -> bool,
        observe: &mut dyn FnMut(&RowReport),
    ) {
        let id = object.get("id").and_then(Json::as_i64);
        let Some(parsed) = parse_row(object) else {
            match object
                .get("leaf")
                .and_then(Json::as_str)
                .and_then(fixed::<32>)
            {
                Some(leaf) => {
                    self.frontier.append_leaf(leaf);
                }
                None => self.units_ok = false,
            }
            observe(&RowReport {
                index,
                id,
                verdict: RowVerdict::Failed("format"),
            });
            return;
        };
        self.frontier.append_leaf(parsed.shipped_leaf);
        let verdict = match judge(&parsed, index, self.ctx, &mut self.dropped_scrub) {
            RowVerdict::Failed(class) => RowVerdict::Failed(class),
            _ if id_failed => RowVerdict::Failed("id_rule"),
            other => other,
        };
        if matches!(verdict, RowVerdict::Verified(_) | RowVerdict::Scrubbed) {
            self.good_rows += 1;
        }
        observe(&RowReport {
            index,
            id: Some(parsed.id),
            verdict,
        });
        if retain(&parsed.frame_hex) {
            self.rows.entry(parsed.frame_hex).or_insert(Fact {
                index,
                verdict,
                shown: parsed.shown,
            });
        }
    }

    fn gap(&mut self, object: &Map<String, Json>, index: u64, id_failed: bool) {
        let want = ["t", "index", "after_id", "last_id", "reason", "evidence"];
        let gap = (|| {
            if object.len() != want.len() || !want.iter().all(|key| object.contains_key(*key)) {
                return None;
            }
            let after = object.get("after_id")?.as_i64().filter(|n| *n >= 0)?;
            let last = object.get("last_id")?.as_i64().filter(|n| *n >= 0)?;
            let reason = match object.get("reason")?.as_u64()? {
                1 => GapReason::ExpiredBeforeTree,
                2 => GapReason::Unexplained,
                _ => return None,
            };
            let evidence = fixed::<32>(object.get("evidence")?.as_str()?)?;
            let code = object.get("reason")?.as_u64()?;
            Gap::new(after, last, reason, evidence)
                .ok()
                .map(|gap| (gap, after, last, code, evidence))
        })();
        match gap {
            Some((gap, after, last, reason, evidence)) => {
                self.frontier.append_leaf(gap.leaf());
                self.gaps.push(GapRec {
                    index,
                    after,
                    last,
                    reason,
                    evidence,
                    id_failed,
                });
            }
            None => self.units_ok = false,
        }
    }

    fn range(&mut self, object: &Map<String, Json>, index: u64, count: u64, id_failed: bool) {
        let want = ["t", "index", "count", "first_id", "last_id", "nodes"];
        let nodes = (|| {
            if object.len() != want.len() || !want.iter().all(|key| object.contains_key(*key)) {
                return None;
            }
            let first = object.get("first_id")?.as_i64().filter(|n| *n >= 0)?;
            let last = object.get("last_id")?.as_i64().filter(|n| *n >= 0)?;
            let list = object.get("nodes")?.as_array()?;
            let mut out = Vec::with_capacity(list.len());
            for node in list {
                let node = node.as_object()?;
                if node.len() != 2 {
                    return None;
                }
                let size = node.get("size")?.as_u64().filter(|size| *size >= 1)?;
                out.push((size, fixed::<32>(node.get("hash")?.as_str()?)?));
            }
            let end = index.checked_add(count)?;
            let canonical: Vec<u64> = aligned_decomposition(index, end)
                .iter()
                .map(|node| node.size)
                .collect();
            (canonical == out.iter().map(|(size, _)| *size).collect::<Vec<_>>())
                .then_some((out, first, last))
        })();
        let Some((nodes, first, last)) = nodes else {
            self.units_ok = false;
            return;
        };
        for (size, hash) in &nodes {
            let (size, hash) = (*size, *hash);
            if self
                .frontier
                .append_node(size.trailing_zeros(), hash)
                .is_err()
            {
                self.units_ok = false;
            }
        }
        self.ranges.push(RangeRec {
            index,
            count,
            first,
            last,
            nodes,
            id_failed,
        });
    }
}

/// The frame id of a row record at or beyond the head: only the strict `{hex}` form counts.
fn tail_frame(object: &Map<String, Json>) -> Option<String> {
    let value = object.get("frame_id")?.as_object()?;
    if value.len() != 1 {
        return None;
    }
    let text = value.get("hex")?.as_str()?;
    (fixed::<16>(text).is_some()).then(|| text.to_owned())
}

/// `_judge_row` of the verifier: the verdict of a parsed row below the head.
fn judge(row: &Parsed, index: u64, ctx: &Context<'_>, dropped_scrub: &mut bool) -> RowVerdict {
    let joined = if ctx.receipts.scrub.is_empty() {
        &[][..]
    } else {
        ctx.receipts
            .scrub
            .get(&(row.id, row.frame_hex.clone()))
            .map_or(&[][..], Vec::as_slice)
    };
    let series = series(joined, index);
    *dropped_scrub |= series.dropped;
    if series.usable && row.payload_blob.is_none() {
        return RowVerdict::Failed("format");
    }
    if row.is_salt && series.latest.is_some_and(|latest| latest.pc.is_some()) {
        return RowVerdict::Failed("format");
    }
    if series.usable && !series.chain_ok {
        return RowVerdict::Failed("chain_link");
    }
    if ctx.receipts.unreceipted.contains(&row.id) {
        return RowVerdict::Failed("scrub_unreceipted");
    }
    let replacement_ok = if row.is_salt {
        series.latest.map(|latest| {
            row.payload_blob
                .as_deref()
                .is_some_and(|payload| sha256_hex(payload) == latest.replacement_sha256)
        })
    } else {
        match series.latest {
            Some(latest) if latest.pc == row.pc => Some(
                row.payload_blob
                    .as_deref()
                    .is_some_and(|payload| sha256_hex(payload) == latest.replacement_sha256),
            ),
            _ => return RowVerdict::Failed("scrub_unrecorded"),
        }
    };
    if replacement_ok == Some(false) || row.computed_leaf != row.shipped_leaf {
        return RowVerdict::Failed("row_mismatch");
    }
    if !row.is_salt {
        return RowVerdict::Scrubbed;
    }
    if series.latest.is_some() {
        return RowVerdict::Verified(PayloadState::Replaced);
    }
    if index < ctx.boundary {
        RowVerdict::Verified(PayloadState::HeldAtBackfill)
    } else {
        RowVerdict::Verified(PayloadState::Original)
    }
}

/// Scan `rows.jsonl`. `retain` says which rows (by frame id) to keep for entry binding;
/// `observe` sees every row record, in file order.
///
/// # Errors
/// A line that is not a JSON object ([`Code::EvidenceRootMismatch`]), or an unreadable member.
pub(super) fn scan(
    container: &Container,
    ctx: &Context<'_>,
    retain: &dyn Fn(&str) -> bool,
    observe: &mut dyn FnMut(&RowReport),
) -> Result<Scan, Early> {
    let mut walk = Walk {
        ctx,
        frontier: Frontier::new(),
        pos: 0,
        pred: Some(0),
        breach: false,
        units_ok: true,
        line: 0,
        rows: HashMap::new(),
        tail: HashMap::new(),
        gaps: Vec::new(),
        ranges: Vec::new(),
        dropped_scrub: false,
        good_rows: 0,
    };
    let present = container.lines("rows.jsonl", &mut |line| walk.record(line, retain, observe))?;
    if !present {
        return Err(Early::coded(
            Code::EvidenceRowMissing,
            "rows.jsonl is absent".into(),
        ));
    }
    let structure_ok = !walk.breach && walk.pos == ctx.head_size && walk.units_ok;
    let root_ok = structure_ok
        && walk.frontier.size() == ctx.head_size
        && walk.frontier.root() == ctx.head_root;
    let rejected = if root_ok {
        rejections(container, ctx, &walk)?
    } else {
        Vec::new()
    };
    Ok(Scan {
        root_ok,
        rows: walk.rows,
        tail: walk.tail,
        rejected,
    })
}

/// What the verifier raises beside its row verdicts, for a bundle whose root reproduces: faults in
/// the receipts, a gap or range nothing accounts for, an empty head or no verified row, a scrub
/// receipt its key does not cover. Replay refuses such a bundle before any entry.
fn rejections(
    container: &Container,
    ctx: &Context<'_>,
    walk: &Walk<'_>,
) -> Result<Vec<(Code, String)>, Early> {
    let mut out: Vec<(Code, String)> = ctx.receipts.faults.clone();
    let mut reject = |code: Code, why: &str| out.push((code, why.to_owned()));
    if walk.dropped_scrub {
        reject(
            Code::EvidenceSignatureFailed,
            "key_retired: a scrub receipt lies beyond its key's bound",
        );
    }
    if ctx.head_size == 0 {
        reject(
            Code::EvidenceRootMismatch,
            "empty_head: the head covers no leaf",
        );
    } else if walk.good_rows == 0 {
        reject(
            Code::EvidenceRootMismatch,
            "no_verified_rows: no row of the head verifies",
        );
    }
    // Gaps: a gap of reason 1 is accepted when it lies below the boundary and the digest over every
    // such gap is the one the backfill receipt signed; reason 2 never is.
    let mut digest_input = Vec::new();
    for gap in walk.gaps.iter().filter(|g| g.reason == 1) {
        digest_input.extend_from_slice(&gap.index.to_be_bytes());
        digest_input.extend_from_slice(&gap.after.to_be_bytes());
        digest_input.extend_from_slice(&gap.last.to_be_bytes());
        digest_input.push(1);
        digest_input.extend_from_slice(&gap.evidence);
    }
    let digest_ok = ctx
        .receipts
        .backfill
        .as_ref()
        .is_some_and(|b| sha256_hex(&digest_input) == b.gaps_sha256);
    if ctx.receipts.backfill.is_some() && !digest_ok {
        reject(
            Code::EvidenceRootMismatch,
            "gap_unexplained: the gaps are not the ones the backfill receipt lists",
        );
    }
    for gap in &walk.gaps {
        if gap.id_failed || gap.reason != 1 || gap.index >= ctx.boundary || !digest_ok {
            reject(
                Code::EvidenceRootMismatch,
                "gap_unexplained: a gap nothing accounts for",
            );
        }
    }
    for range in &walk.ranges {
        if range.id_failed {
            reject(
                Code::EvidenceRootMismatch,
                "gap_unexplained: a range breaks the id sequence",
            );
            continue;
        }
        let mut nodes = Vec::new();
        for (size, hash) in &range.nodes {
            nodes.extend_from_slice(&size.to_be_bytes());
            nodes.extend_from_slice(hash);
        }
        let nodes_digest = sha256_hex(&nodes);
        let matching: Vec<_> = ctx
            .receipts
            .expiry
            .iter()
            .filter(|r| {
                r.leaf_index == range.index
                    && r.leaf_count == range.count
                    && i64::try_from(r.first_id).ok() == Some(range.first)
                    && i64::try_from(r.last_id).ok() == Some(range.last)
                    && r.nodes_sha256 == nodes_digest
            })
            .collect();
        if matching.is_empty() {
            reject(
                Code::EvidenceSignatureFailed,
                "expiry_unreceipted: a range with no signed expiry receipt",
            );
            continue;
        }
        let mut recorded = false;
        for receipt in matching {
            recorded |= manifest_ok(container, ctx.trust, receipt)?;
        }
        if !recorded {
            reject(
                Code::EvidenceSignatureFailed,
                "expiry_unrecorded: a range whose signed manifest is missing or does not match",
            );
        }
    }
    Ok(out)
}

/// The manifest an expiry receipt names: shipped, with the digest the receipt states, signed under
/// a pinned manifest key, and describing the same ids.
fn manifest_ok(
    container: &Container,
    trust: &TrustFile,
    receipt: &super::receipts::ExpiryReceipt,
) -> Result<bool, Early> {
    if receipt.seq > 9_999_999_999 {
        return Ok(false);
    }
    let Some(bytes) = container.read(&format!("manifests/{:010}.manifest.json", receipt.seq))?
    else {
        return Ok(false);
    };
    if sha256_hex(&bytes) != receipt.manifest_sha256 {
        return Ok(false);
    }
    container.limits().check_json(&bytes, "a manifest")?;
    container.limits().check_strict(&bytes, "a manifest")?;
    let Ok(manifest) = maos_audit::segment::parse_manifest(&bytes) else {
        return Ok(false);
    };
    let signed = trust.manifest_pins().iter().any(|key| {
        maos_audit::segment::verify_manifest_signature_accepting(
            &manifest,
            key,
            &trust.accept_algorithms,
        )
        .is_ok()
    });
    let same = i64::try_from(receipt.after_id).ok() == Some(manifest.after_rowid)
        && i64::try_from(receipt.first_id).ok() == Some(manifest.first_rowid)
        && i64::try_from(receipt.last_id).ok() == Some(manifest.last_rowid)
        && receipt.row_count == manifest.row_count;
    Ok(signed && same)
}
