//! The receipts of a bundle (`receipts.jsonl`, `unreceipted.jsonl`), read as the verifier reads them.
//!
//! Every receipt is parsed under its grammar, must name this log, and must authenticate under a
//! pinned key whose bound covers it; one that does not is a fault of the bundle, and the verifier
//! rejects such a bundle, so replay does too (`Receipts::faults`). What an authenticated receipt
//! then says is used in two places: a scrub receipt tells an erased or replaced row from an
//! original one and refuses a row whose scrub nobody signed (`series`); the expiry and backfill
//! receipts account for ranges and gaps (`rows::scan`); a resume receipt only has to be sound.

use std::collections::{HashMap, HashSet};

use maos_audit::signature::{verify_detached, Algorithm, KeyUse, PinnedKey, Purpose};
use serde_json::Value;

use super::container::Container;
use super::limits::over;
use super::rows::lower_hex;
use super::{Code, Early};

/// One authenticated scrub receipt.
#[derive(Debug, Clone)]
pub(super) struct ScrubReceipt {
    pub scrub_seq: u64,
    /// The payload commitment of the erased row; `None` while the five columns are still shipped.
    pub pc: Option<String>,
    pub replacement_sha256: String,
    pub prev_replacement_sha256: Option<String>,
    pub signed_at_size: u64,
    /// The pinned key that signed it, for its position bound.
    pub key: PinnedKey,
}

/// An authenticated expiry receipt: the range it accounts for and the manifest it names.
#[derive(Debug, Clone)]
pub(super) struct ExpiryReceipt {
    pub seq: u64,
    pub after_id: u64,
    pub first_id: u64,
    pub last_id: u64,
    pub row_count: u64,
    pub leaf_index: u64,
    pub leaf_count: u64,
    pub manifest_sha256: String,
    pub nodes_sha256: String,
}

/// The authenticated backfill receipt.
#[derive(Debug, Clone)]
pub(super) struct BackfillReceipt {
    pub gaps_sha256: String,
}

/// What a bundle's receipts say, and what is wrong with them.
#[derive(Debug, Default)]
pub(super) struct Receipts {
    pub scrub: HashMap<(i64, String), Vec<ScrubReceipt>>,
    /// Insertion ids of keyless scrubs the exporter listed in `unreceipted.jsonl` (an unsigned
    /// hint: it can only add a failure).
    pub unreceipted: HashSet<i64>,
    pub expiry: Vec<ExpiryReceipt>,
    pub backfill: Option<BackfillReceipt>,
    /// Faults that make the verifier reject the bundle, first one first.
    pub faults: Vec<(Code, String)>,
}

/// The head a bundle's receipts are checked against.
pub(super) struct HeadRef {
    pub size: u64,
    pub root: [u8; 32],
    pub boundary: u64,
}

pub(super) const SCRUB: &[(&str, &str)] = &[
    ("log_id", "h32"),
    ("insertion_id", "n"),
    ("frame_id", "h32"),
    ("scrub_seq", "n"),
    ("pc", "h64|none"),
    ("replacement_sha256", "h64"),
    ("prev_replacement_sha256", "h64|none"),
    ("signed_at_size", "n"),
];
const EXPIRY: &[(&str, &str)] = &[
    ("log_id", "h32"),
    ("seq", "n"),
    ("after_id", "n"),
    ("first_id", "n"),
    ("last_id", "n"),
    ("row_count", "n"),
    ("leaf_index", "n"),
    ("leaf_count", "n"),
    ("manifest_sha256", "h64"),
    ("nodes_sha256", "h64"),
    ("keep_days", "n"),
    ("now_ns", "n"),
    ("signed_at_size", "n"),
];
const BACKFILL: &[(&str, &str)] = &[
    ("log_id", "h32"),
    ("leaf_count_at_backfill", "n"),
    ("gaps_sha256", "h64"),
    ("signed_at_size", "n"),
];
const RESUME: &[(&str, &str)] = &[
    ("log_id", "h32"),
    ("resumed_size", "n"),
    ("resumed_root", "h64"),
    ("abandoned_size", "n|unknown"),
    ("abandoned_root", "h64|unknown"),
    ("signed_at_size", "n"),
];

fn value_fits(kind: &str, text: &str) -> bool {
    kind.split('|').any(|alt| match alt {
        "none" | "unknown" => text == alt,
        // `0|[1-9][0-9]*` that fits a u64.
        "n" => {
            (text == "0" || (!text.starts_with('0') && !text.is_empty()))
                && text.bytes().all(|b| b.is_ascii_digit())
                && text.parse::<u64>().is_ok()
        }
        "h32" => lower_hex(text, 32),
        "h64" => lower_hex(text, 64),
        _ => false,
    })
}

/// A decimal field (`n` among its alternatives) longer than `limit` digits is an input limit; the
/// length of a hex field is not (a `log_id` or `frame_id` may be all decimal digits).
fn over_digits(shape: &str, text: &str, limit: usize) -> bool {
    shape.split('|').any(|alt| alt == "n")
        && text.len() > limit
        && text.bytes().all(|b| b.is_ascii_digit())
}

/// The fields of a receipt body under `grammar`, or `None` for any breach of it. A number of more
/// than `digits` digits is an input limit, raised at that field in file order, as the verifier does.
pub(super) fn fields(
    body: &str,
    kind: &str,
    grammar: &[(&str, &str)],
    digits: usize,
) -> Result<Option<HashMap<String, String>>, Early> {
    let Some(lines) = body
        .strip_suffix('\n')
        .map(|b| b.split('\n').collect::<Vec<_>>())
    else {
        return Ok(None);
    };
    if lines.len() != 1 + grammar.len() || lines[0] != format!("maos.receipt.{kind}.v1") {
        return Ok(None);
    }
    let mut out = HashMap::new();
    for (line, (name, shape)) in lines[1..].iter().zip(grammar) {
        let Some(value) = line
            .strip_prefix(name)
            .and_then(|rest| rest.strip_prefix('='))
        else {
            return Ok(None);
        };
        if over_digits(shape, value, digits) {
            return Err(over(format!(
                "a receipt number of more than {digits} digits"
            )));
        }
        if !value_fits(shape, value) {
            return Ok(None);
        }
        out.insert((*name).to_owned(), value.to_owned());
    }
    Ok(Some(out))
}

fn num(map: &HashMap<String, String>, name: &str) -> Option<u64> {
    map.get(name)?.parse().ok()
}

fn text(map: &HashMap<String, String>, name: &str) -> Option<String> {
    map.get(name).cloned()
}

fn optional(map: &HashMap<String, String>, name: &str) -> Option<Option<String>> {
    let value = map.get(name)?;
    Some((value != "none" && value != "unknown").then(|| value.clone()))
}

struct Trust<'a> {
    log_id: &'a str,
    keys: &'a [PinnedKey],
    accept: &'a [Algorithm],
    head: &'a HeadRef,
}

impl Receipts {
    fn fault(&mut self, code: Code, why: impl Into<String>) {
        self.faults.push((code, why.into()));
    }

    /// One line of `receipts.jsonl`.
    fn take(&mut self, line: &[u8], trust: &Trust<'_>, limits_digits: usize) -> Result<(), Early> {
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            self.fault(Code::EvidenceIndexUnreadable, "a receipt is not JSON");
            return Ok(());
        };
        let parsed = (|| {
            let object = value.as_object()?;
            if object.len() != 4 {
                return None;
            }
            let kind = object.get("type")?.as_str()?;
            let grammar = match kind {
                "scrub" => SCRUB,
                "expiry" => EXPIRY,
                "backfill" => BACKFILL,
                "resume" => RESUME,
                _ => return None,
            };
            let body = object.get("body")?.as_str()?;
            let key_id = object.get("key_id")?.as_str()?;
            let signature = object.get("signature")?.as_str()?;
            if !lower_hex(key_id, 32) || !lower_hex(signature, 128) {
                return None;
            }
            Some((kind, grammar, body, key_id, signature))
        })();
        let Some((kind, grammar, body, key_id, signature)) = parsed else {
            self.fault(
                Code::EvidenceIndexUnreadable,
                "a receipt breaks its grammar",
            );
            return Ok(());
        };
        let Some(map) = fields(body, kind, grammar, limits_digits)? else {
            self.fault(
                Code::EvidenceIndexUnreadable,
                "a receipt breaks its grammar",
            );
            return Ok(());
        };
        if map.get("log_id").map(String::as_str) != Some(trust.log_id) {
            self.fault(
                Code::EvidenceSignatureFailed,
                "origin_mismatch: a receipt names another log",
            );
            return Ok(());
        }
        let kind_name: &str = kind;
        if let Err(why) = verify_detached(
            &Purpose::Receipt { kind: kind_name },
            body.as_bytes(),
            key_id,
            signature,
            trust.keys,
            trust.accept,
            None,
        ) {
            self.fault(
                Code::EvidenceSignatureFailed,
                format!("a {kind} receipt does not authenticate: {why}"),
            );
            return Ok(());
        }
        let Some(key) = trust
            .keys
            .iter()
            .find(|key| key.key_id == key_id && key.is_eligible(KeyUse::Receipt))
        else {
            self.fault(Code::EvidenceSignatureFailed, "a receipt key is not pinned");
            return Ok(());
        };
        self.keep(kind, &map, key, trust.head);
        Ok(())
    }

    /// Sort an authenticated receipt into its place, with its key's bound.
    fn keep(&mut self, kind: &str, map: &HashMap<String, String>, key: &PinnedKey, head: &HeadRef) {
        let numbers =
            |names: &[&str]| -> Option<Vec<u64>> { names.iter().map(|n| num(map, n)).collect() };
        match kind {
            "scrub" => {
                let (Some(id), Some(seq), Some(size), Some(frame), Some(pc), Some(rep), Some(prev)) = (
                    num(map, "insertion_id"),
                    num(map, "scrub_seq"),
                    num(map, "signed_at_size"),
                    text(map, "frame_id"),
                    optional(map, "pc"),
                    text(map, "replacement_sha256"),
                    optional(map, "prev_replacement_sha256"),
                ) else {
                    return;
                };
                let Ok(id) = i64::try_from(id) else { return };
                self.scrub
                    .entry((id, frame))
                    .or_default()
                    .push(ScrubReceipt {
                        scrub_seq: seq,
                        pc,
                        replacement_sha256: rep,
                        prev_replacement_sha256: prev,
                        signed_at_size: size,
                        key: key.clone(),
                    });
            }
            "expiry" => {
                let Some(n) = numbers(&[
                    "seq",
                    "after_id",
                    "first_id",
                    "last_id",
                    "row_count",
                    "leaf_index",
                    "leaf_count",
                ]) else {
                    return;
                };
                let (Some(manifest), Some(nodes)) =
                    (text(map, "manifest_sha256"), text(map, "nodes_sha256"))
                else {
                    return;
                };
                let last_leaf = n[5].saturating_add(n[6]).saturating_sub(1);
                if key.covers_leaf_index(last_leaf).is_err() {
                    self.fault(
                        Code::EvidenceSignatureFailed,
                        "key_retired: an expiry receipt lies beyond its key's bound",
                    );
                    return;
                }
                self.expiry.push(ExpiryReceipt {
                    seq: n[0],
                    after_id: n[1],
                    first_id: n[2],
                    last_id: n[3],
                    row_count: n[4],
                    leaf_index: n[5],
                    leaf_count: n[6],
                    manifest_sha256: manifest,
                    nodes_sha256: nodes,
                });
            }
            "backfill" => {
                let (Some(size), Some(count), Some(gaps)) = (
                    num(map, "signed_at_size"),
                    num(map, "leaf_count_at_backfill"),
                    text(map, "gaps_sha256"),
                ) else {
                    return;
                };
                if key.covers(Some(size)).is_err() {
                    self.fault(
                        Code::EvidenceSignatureFailed,
                        "key_retired: a backfill receipt lies beyond its key's bound",
                    );
                    return;
                }
                if self.backfill.is_some() {
                    self.fault(
                        Code::EvidenceIndexUnreadable,
                        "more than one backfill receipt",
                    );
                    return;
                }
                if count != head.boundary {
                    self.fault(
                        Code::EvidenceIndexUnreadable,
                        "the index and the backfill receipt state another boundary",
                    );
                }
                self.backfill = Some(BackfillReceipt { gaps_sha256: gaps });
            }
            _ => {
                let (Some(size), Some(resumed), Some(root)) = (
                    num(map, "signed_at_size"),
                    num(map, "resumed_size"),
                    text(map, "resumed_root"),
                ) else {
                    return;
                };
                if key.covers(Some(size)).is_err() {
                    self.fault(
                        Code::EvidenceSignatureFailed,
                        "key_retired: a resume receipt lies beyond its key's bound",
                    );
                } else if resumed > head.size
                    || (resumed == head.size && root != super::rows::hex(&head.root))
                {
                    self.fault(
                        Code::EvidenceIndexUnreadable,
                        "a resume receipt names a head the bundle does not extend",
                    );
                }
            }
        }
    }

    /// Read `receipts.jsonl` and, when present, `unreceipted.jsonl`. `log_id` is the 32 hex
    /// characters of the trust file's origin.
    pub(super) fn load(
        container: &Container,
        log_id: &str,
        keys: &[PinnedKey],
        accept: &[Algorithm],
        head: &HeadRef,
    ) -> Result<Self, Early> {
        let mut out = Self::default();
        let trust = Trust {
            log_id,
            keys,
            accept,
            head,
        };
        let limits = container.limits();
        let mut count = 0u64;
        container.lines("receipts.jsonl", &mut |line| {
            count += 1;
            if count > limits.receipts {
                return Err(over(format!("more than {} receipts", limits.receipts)));
            }
            out.take(line, &trust, limits.integer_digits)
        })?;
        if out.backfill.is_none() {
            out.fault(
                Code::EvidenceIndexUnreadable,
                "the bundle carries no authenticated backfill receipt",
            );
        }
        container.lines("unreceipted.jsonl", &mut |line| {
            // Exactly `{"id": <integer>}`: another shape is a fault of the bundle (`format`).
            let id = serde_json::from_slice::<Value>(line).ok().and_then(|v| {
                let object = v.as_object().filter(|o| o.len() == 1)?;
                let id = object.get("id")?;
                id.as_i64().or_else(|| id.as_u64().map(|_| -1))
            });
            match id {
                Some(id) => {
                    out.unreceipted.insert(id);
                }
                None => out.fault(
                    Code::EvidenceIndexUnreadable,
                    "unreceipted.jsonl holds a line that is not exactly {\"id\": n}",
                ),
            }
            Ok(())
        })?;
        Ok(out)
    }
}

/// The usable receipts of one row, the latest of them, and whether their chain holds
/// (`verifier.procedure` scrub series): sequence numbers 1, 2, 3 without a gap, each
/// `prev_replacement_sha256` the last one's replacement, and one `pc` throughout.
pub(super) struct Series<'a> {
    pub latest: Option<&'a ScrubReceipt>,
    pub usable: bool,
    pub chain_ok: bool,
    /// A receipt of this row was left out because its key does not cover the row (`key_retired`).
    pub dropped: bool,
}

pub(super) fn series<'a>(joined: &'a [ScrubReceipt], row_index: u64) -> Series<'a> {
    let mut usable: Vec<&ScrubReceipt> = joined
        .iter()
        .filter(|receipt| {
            // A key bounds a pc receipt by the row's position and the others by the count they
            // declare themselves.
            if receipt.pc.is_some() {
                receipt.key.covers_leaf_index(row_index).is_ok()
            } else {
                receipt.key.covers(Some(receipt.signed_at_size)).is_ok()
            }
        })
        .collect();
    if usable.is_empty() {
        return Series {
            latest: None,
            usable: false,
            chain_ok: true,
            dropped: !joined.is_empty(),
        };
    }
    usable.sort_by_key(|receipt| receipt.scrub_seq);
    let mut ok = usable
        .iter()
        .zip(1u64..)
        .all(|(receipt, expected)| receipt.scrub_seq == expected);
    if ok {
        let mut prev: Option<&str> = None;
        let mut pc_seen: Option<&str> = None;
        for receipt in &usable {
            if receipt.prev_replacement_sha256.as_deref() != prev {
                ok = false;
                break;
            }
            prev = Some(receipt.replacement_sha256.as_str());
            match (receipt.pc.as_deref(), pc_seen) {
                (Some(pc), Some(seen)) if pc != seen => {
                    ok = false;
                    break;
                }
                (Some(pc), _) => pc_seen = Some(pc),
                (None, Some(_)) => {
                    ok = false;
                    break;
                }
                (None, None) => {}
            }
        }
    }
    Series {
        latest: usable.last().copied(),
        usable: true,
        chain_ok: ok,
        dropped: usable.len() != joined.len(),
    }
}
