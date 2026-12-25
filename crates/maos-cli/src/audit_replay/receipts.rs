//! The scrub receipts of a bundle: the signed statements that say a row's payload was erased or
//! replaced (`receipts.scrub`, `evidence_bundle.rows_jsonl`).
//!
//! Replay needs them for one thing: to tell an erased or replaced row from an original one, and to
//! refuse a row whose scrub nobody signed. An expiry, backfill or resume receipt does not bear on
//! an entry and is not read here; the standalone verifier judges those.
//!
//! A receipt that does not authenticate (another log, an unknown key, a bad signature) is dropped,
//! exactly as the verifier drops it: the row it would have explained then fails.

use std::collections::{HashMap, HashSet};

use maos_audit::signature::{verify_detached, Algorithm, KeyUse, PinnedKey, Purpose};
use serde_json::Value;

use super::container::Container;
use super::Stop;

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

/// The authenticated scrub receipts by `(insertion id, frame id as hex)`, and the insertion ids of
/// keyless scrubs the exporter listed in `unreceipted.jsonl` (an unsigned hint: it can only add a
/// failure).
#[derive(Debug, Default)]
pub(super) struct Receipts {
    pub scrub: HashMap<(i64, String), Vec<ScrubReceipt>>,
    pub unreceipted: HashSet<i64>,
}

fn lower_hex(text: &str, digits: usize) -> bool {
    text.len() == digits
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `h64|none` of the grammar: 64 lowercase hex, or the word `none`.
fn hash_or_none(text: &str) -> Option<Option<String>> {
    if text == "none" {
        Some(None)
    } else if lower_hex(text, 64) {
        Some(Some(text.to_owned()))
    } else {
        None
    }
}

fn number(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The fields of a scrub receipt body in the contract's order
/// (`receipts.scrub`): `None` for any breach of the grammar.
struct Body {
    insertion_id: u64,
    frame_id: String,
    scrub_seq: u64,
    pc: Option<String>,
    replacement_sha256: String,
    prev_replacement_sha256: Option<String>,
    signed_at_size: u64,
}

fn parse_body(body: &str, log_id: &str) -> Option<Body> {
    let text = body.strip_suffix('\n')?;
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() != 9 || lines[0] != "maos.receipt.scrub.v1" {
        return None;
    }
    let field = |i: usize, name: &str| lines[i].strip_prefix(name)?.strip_prefix('=');
    if field(1, "log_id")? != log_id {
        return None;
    }
    let frame_id = field(3, "frame_id")?;
    if !lower_hex(frame_id, 32) {
        return None;
    }
    let replacement = field(6, "replacement_sha256")?;
    if !lower_hex(replacement, 64) {
        return None;
    }
    Some(Body {
        insertion_id: number(field(2, "insertion_id")?)?,
        frame_id: frame_id.to_owned(),
        scrub_seq: number(field(4, "scrub_seq")?)?,
        pc: hash_or_none(field(5, "pc")?)?,
        replacement_sha256: replacement.to_owned(),
        prev_replacement_sha256: hash_or_none(field(7, "prev_replacement_sha256")?)?,
        signed_at_size: number(field(8, "signed_at_size")?)?,
    })
}

/// One line of `receipts.jsonl` as the scrub receipt it holds, when it holds one that
/// authenticates under `keys`.
fn scrub_receipt(
    line: &[u8],
    log_id: &str,
    keys: &[PinnedKey],
    accept: &[Algorithm],
) -> Option<((i64, String), ScrubReceipt)> {
    let value: Value = serde_json::from_slice(line).ok()?;
    let object = value.as_object()?;
    if object.len() != 4 || object.get("type")?.as_str()? != "scrub" {
        return None;
    }
    let body = object.get("body")?.as_str()?;
    let key_id = object.get("key_id")?.as_str()?;
    let signature = object.get("signature")?.as_str()?;
    let parsed = parse_body(body, log_id)?;
    verify_detached(
        &Purpose::Receipt { kind: "scrub" },
        body.as_bytes(),
        key_id,
        signature,
        keys,
        accept,
        None,
    )
    .ok()?;
    let key = keys
        .iter()
        .find(|key| key.key_id == key_id && key.is_eligible(KeyUse::Receipt))?
        .clone();
    let insertion_id = i64::try_from(parsed.insertion_id).ok()?;
    Some((
        (insertion_id, parsed.frame_id),
        ScrubReceipt {
            scrub_seq: parsed.scrub_seq,
            pc: parsed.pc,
            replacement_sha256: parsed.replacement_sha256,
            prev_replacement_sha256: parsed.prev_replacement_sha256,
            signed_at_size: parsed.signed_at_size,
            key,
        },
    ))
}

impl Receipts {
    /// Read `receipts.jsonl` and, when present, `unreceipted.jsonl`. `log_id` is the 32 hex
    /// characters of the trust file's origin.
    pub(super) fn load(
        container: &Container,
        log_id: &str,
        keys: &[PinnedKey],
        accept: &[Algorithm],
    ) -> Result<Self, Stop> {
        let mut out = Self::default();
        let mut count = 0u64;
        container.lines("receipts.jsonl", &mut |line| {
            count += 1;
            if count > container.limits().receipts {
                return Err(super::limits::over(format!(
                    "more than {} receipts",
                    container.limits().receipts
                )));
            }
            if let Some((joined, receipt)) = scrub_receipt(line, log_id, keys, accept) {
                out.scrub.entry(joined).or_default().push(receipt);
            }
            Ok(())
        })?;
        container.lines("unreceipted.jsonl", &mut |line| {
            let id = serde_json::from_slice::<Value>(line)
                .ok()
                .and_then(|v| v.as_object()?.get("id")?.as_i64());
            if let Some(id) = id {
                out.unreceipted.insert(id);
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
    }
}
