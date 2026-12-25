//! Story 36.4 — `export-evidence --since <earlier.note>` (`evidence_bundle.export`, E36-REQ-19).
//!
//! The auditor holds a signed head from an earlier month. The exporter checks that note with the
//! Host's single head verifier, finds its size among the retained `tlog_checkpoint` rows and ships
//! two informational members: `earlier.note` (the note as the auditor gave it) and, when the
//! earlier size is smaller than the bundle head's, `consistency.json` (the RFC 9162 section 2.1.4.1
//! proof from that size to the bundle head). An earlier head of the same size needs no proof: the
//! verifier compares the two roots.
//!
//! The proof is built from `tlog_node`, the frontier, and the nodes and tiles stored at expiry
//! (`maos_tlog::since::answer_for`), so a size that lies inside an expired block is answered from
//! its tiles. The Host then checks the proof against its own two roots with
//! `maos_tlog::verify_consistency` before it ships it and refuses the export when its own check
//! fails: a damaged node is the Host's to find, not the auditor's.
//!
//! Nothing here writes to the store: a proof is read from the tree store and changes no leaf, head
//! or receipt.

use maos_tlog::bundle::consistency_json;
use maos_tlog::since::{answer_for, Since, StoredCheckpoint};
use maos_tlog::{verify_consistency, StoreLeaves};
use rusqlite::Connection;

use super::checkpoint::AdapterRows;
use super::export::{ExportError, HeadCheck};
use super::TransparencyLogAdapter;

/// The members `--since` adds to a bundle.
pub(super) struct SinceMembers {
    /// `earlier.note`: the auditor's note, byte for byte.
    pub note: Vec<u8>,
    /// `consistency.json`; `None` when the earlier head has the size of the bundle head.
    pub consistency: Option<Vec<u8>>,
}

/// The refusal for a note that cannot be answered, with its reason.
fn unavailable(reason: &'static str, detail: impl Into<String>) -> ExportError {
    ExportError::SinceUnavailable {
        reason,
        detail: detail.into(),
    }
}

/// The origin line of a note: its first line. A note that is not text has none.
fn origin_line(note: &[u8]) -> Option<&str> {
    std::str::from_utf8(note).ok()?.lines().next()
}

impl TransparencyLogAdapter {
    /// The members for `--since`, for a bundle whose head is `head` under `origin`.
    ///
    /// # Errors
    /// [`ExportError::SinceUnavailable`] with the reason `origin_mismatch` (the note is under
    /// another origin, checked before its signature), `note_refused` (the Host's head verifier
    /// refuses it), `abandoned`, or `unknown_or_pruned` (a size no table holds: pruned by
    /// retention, never signed by this Host, above the head, or a root this Host does not hold for
    /// that size); [`ExportError::StoreDiverged`] when the Host's own check of the proof fails;
    /// [`ExportError::StoreUnreadable`] when the store cannot give the nodes (tiles deleted).
    pub(super) fn since_members(
        &self,
        reader: &Connection,
        check_head: HeadCheck<'_>,
        note: &[u8],
        origin: &str,
        head: &StoredCheckpoint,
    ) -> Result<SinceMembers, ExportError> {
        if origin_line(note) != Some(origin) {
            return Err(unavailable(
                "origin_mismatch",
                format!("the earlier note is not under this Host's origin {origin}"),
            ));
        }
        let (size, root) = check_head(note).map_err(|why| unavailable("note_refused", why))?;
        let leaves = StoreLeaves {
            conn: reader,
            rows: AdapterRows(self),
        };
        match answer_for(reader, size, head.clone(), &leaves)? {
            Since::Unavailable(why) => Err(unavailable(
                why.as_str(),
                format!(
                    "this Host holds no retained head of size {size} that it can prove \
                     extension from"
                ),
            )),
            Since::Proof {
                earlier,
                head,
                consistency,
            } => {
                if earlier.root != root {
                    return Err(unavailable(
                        "unknown_or_pruned",
                        format!(
                            "the earlier note's root is not the root this Host holds for size {size}"
                        ),
                    ));
                }
                if earlier.size == head.size {
                    return Ok(SinceMembers {
                        note: note.to_vec(),
                        consistency: None,
                    });
                }
                if !verify_consistency(
                    earlier.size,
                    head.size,
                    &earlier.root,
                    &head.root,
                    &consistency,
                ) {
                    return Err(ExportError::StoreDiverged(format!(
                        "the consistency proof from size {} to size {} does not verify against \
                         the signed roots; a stored node is damaged",
                        earlier.size, head.size
                    )));
                }
                Ok(SinceMembers {
                    note: note.to_vec(),
                    consistency: Some(consistency_json(earlier.size, head.size, &consistency)),
                })
            }
        }
    }
}
