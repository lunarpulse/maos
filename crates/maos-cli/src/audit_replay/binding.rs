//! Entries against rows (`replay.entry_binding`, `replay.entry_list`).
//!
//! An entry matches a row by `frame_id`. It must equal the row's `timestamp_ns`, `spirit_pid` and
//! `boot_nonce` and, on an `original` or `held_at_backfill` row (where the recomputed commitment
//! vouches for them), `intent` and the payload. `from_spirit_id`, `to_spirit_id`,
//! `correlation_id` and `origin` are not bound. A row a scrub erased or replaced still has its
//! time, pid and boot nonce compared; its intent and payload are unverifiable and the entry is
//! labelled so.
//!
//! The entry list is resolved to row indices before any entry is replayed: an entry without a row
//! is missing evidence (never a tail), a repeated entry or one out of order rejects the bundle,
//! and rows the list skips inside its span are reported.

use maos_audit::AuditEntry;

use super::rows::{Fact, PayloadState, RowVerdict, Scan};
use super::{Code, Failure};

/// Where an entry's row lies.
pub(super) enum Place<'a> {
    /// Below the head: a row the signed head covers.
    Row(&'a Fact),
    /// At or beyond the head size: shipped, but under no signature.
    Tail,
}

pub(super) struct Located<'a> {
    pub entry: &'a AuditEntry,
    pub index: u64,
    pub place: Place<'a>,
}

/// What a verified entry is labelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Label {
    Original,
    HeldAtBackfill,
    /// An erased or replaced row: intent and payload are not verifiable.
    PayloadUnverifiable(PayloadState),
}

/// Resolve every entry to its row, then check the list is a strictly increasing run. Returns the
/// located entries and the lines that report omitted rows.
///
/// # Errors
/// [`Code::EvidenceRowMissing`] for an entry with no row in the bundle,
/// [`Code::EvidenceEntryDuplicate`] for a repeated row and [`Code::EvidenceEntryOrder`] for a
/// descending one.
pub(super) fn locate<'a>(
    entries: &'a [AuditEntry],
    scan: &'a Scan,
) -> Result<(Vec<Located<'a>>, Vec<String>), Failure> {
    let mut located: Vec<Located<'a>> = Vec::with_capacity(entries.len());
    let mut omitted = Vec::new();
    let mut previous: Option<u64> = None;
    for (n, entry) in entries.iter().enumerate() {
        let number = n + 1;
        let frame = entry.frame_id_hex.as_str();
        let (index, place) = if let Some(fact) = scan.rows.get(frame) {
            (fact.index, Place::Row(fact))
        } else if let Some(&index) = scan.tail.get(frame) {
            (index, Place::Tail)
        } else {
            return Err(Failure::new(
                Code::EvidenceRowMissing,
                format!(
                    "entry {number} (frame {frame}) has no row in the bundle: its row was \
                     expired, is a gap, was never shipped or is not in this log"
                ),
            ));
        };
        if let Some(before) = previous {
            if index == before {
                return Err(Failure::new(
                    Code::EvidenceEntryDuplicate,
                    format!("entry {number} (frame {frame}) repeats row {index}"),
                ));
            }
            if index < before {
                return Err(Failure::new(
                    Code::EvidenceEntryOrder,
                    format!(
                        "entry {number} (frame {frame}) is row {index}, after row {before}: the \
                         entries are not a strictly increasing run"
                    ),
                ));
            }
            if index - before > 1 {
                omitted.push(format!(
                    "the entries omit rows {} to {} between entry {n} and entry {number}",
                    before + 1,
                    index - 1
                ));
            }
        }
        previous = Some(index);
        located.push(Located {
            entry,
            index,
            place,
        });
    }
    Ok((located, omitted))
}

/// The binding of one entry to a row below the head.
///
/// # Errors
/// [`Code::EvidenceRootMismatch`] when the row itself fails its check,
/// [`Code::EvidenceSignatureFailed`] when a scrub of it is not signed, and
/// [`Code::EvidenceEntryMismatch`] when the entry differs from the row.
pub(super) fn bind(entry: &AuditEntry, fact: &Fact) -> Result<Label, Failure> {
    let index = fact.index;
    let state = match fact.verdict {
        RowVerdict::Verified(state) => state,
        RowVerdict::Scrubbed => PayloadState::Erased,
        RowVerdict::Failed(class) => {
            let code = match class {
                "scrub_unrecorded" | "scrub_unreceipted" | "chain_link" => {
                    Code::EvidenceSignatureFailed
                }
                _ => Code::EvidenceRootMismatch,
            };
            return Err(Failure::new(
                code,
                format!("row {index} does not check against the signed head ({class})"),
            ));
        }
        RowVerdict::Tail => {
            return Err(Failure::new(
                Code::EvidenceRootMismatch,
                format!("row {index} is a tail record where the head covers it"),
            ))
        }
    };
    let shown = &fact.shown;
    let mismatch = |what: &str| {
        Failure::new(
            Code::EvidenceEntryMismatch,
            format!("the entry's {what} differs from row {index}"),
        )
    };
    // A column the row does not show as an integer matches no entry value.
    let same = |shown: Option<i64>, entry: Option<i64>| shown.is_some() && shown == entry;
    if !same(shown.timestamp_ns, i64::try_from(entry.timestamp_ns).ok()) {
        return Err(mismatch("timestamp_ns"));
    }
    if !same(shown.spirit_pid, Some(i64::from(entry.spirit_pid))) {
        return Err(mismatch("spirit_pid"));
    }
    if !same(shown.boot_nonce, i64::try_from(entry.boot_nonce).ok()) {
        return Err(mismatch("boot_nonce"));
    }
    // The trace prints the kind and classes its frame by it.
    if shown.kind.map(maos_audit::kind_to_string).as_deref() != Some(entry.kind.as_str()) {
        return Err(mismatch("kind"));
    }
    match state {
        PayloadState::Replaced | PayloadState::Erased => Ok(Label::PayloadUnverifiable(state)),
        PayloadState::Original | PayloadState::HeldAtBackfill => {
            if shown.intent.as_deref() != Some(entry.intent.as_bytes()) {
                return Err(mismatch("intent"));
            }
            if shown.payload.as_deref().unwrap_or_default() != entry.payload.as_bytes() {
                return Err(mismatch("payload"));
            }
            Ok(if state == PayloadState::Original {
                Label::Original
            } else {
                Label::HeldAtBackfill
            })
        }
    }
}

impl Label {
    /// The words on the entry's stderr line.
    pub(super) fn text(self) -> String {
        match self {
            Self::Original => "verified (original)".to_owned(),
            Self::HeldAtBackfill => "verified (held_at_backfill: the payload is bound to the \
                bytes held when the evidence store was activated; they may be a pre-upgrade \
                redaction and not the original)"
                .to_owned(),
            Self::PayloadUnverifiable(state) => format!(
                "payload_unverifiable (the row is {}: the entry's intent and payload cannot be \
                 verified; time, pid and boot nonce were compared)",
                state.as_str()
            ),
        }
    }
}
