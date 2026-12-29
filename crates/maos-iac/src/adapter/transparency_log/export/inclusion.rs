//! Story 37.8 — one logged row as a `c2sp.org/tlog-proof@v1` file: the row record as `rows.jsonl` writes it,
//! the audit path of its leaf, and the newest stored head that covers it, preferring one a witness cosigned.
//! Read-only. It is an inclusion proof, not a receipt: it says that the row is in the tree the head signs.

use maos_tlog::witness::tlog_proof;
use maos_tlog::witness_state::witnesses;
use maos_tlog::{inclusion_proof, ExpiredNodes, StoreLeaves};

use super::*;
use crate::adapter::transparency_log::checkpoint::AdapterRows;
use crate::adapter::transparency_log::witness::has_line;

/// The row to prove.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowSelector {
    InsertionId(i64),
    FrameId([u8; 16]),
}

/// A finished proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InclusionProof {
    /// The `.tlog-proof` file.
    pub file: String,
    pub insertion_id: i64,
    pub leaf_index: u64,
    pub head_size: u64,
    /// The head carries a witness line, verified when it was stored.
    pub witnessed: bool,
}

fn unavailable(reason: &'static str, detail: impl Into<String>) -> ExportError {
    ExportError::NotProvable {
        reason,
        detail: detail.into(),
    }
}

/// The leaf index of insertion id `id`: every id is one leaf, except inside a gap (one leaf for all of its
/// ids) or an expired range. A row in either cannot be proven.
fn leaf_index_of(id: i64, gaps: &[(u64, Gap)], ranges: &[RangeInfo]) -> Result<u64, ExportError> {
    enum Run<'a> {
        Gap(&'a Gap),
        Range(&'a RangeInfo),
    }
    let mut runs: Vec<(u64, Run<'_>)> = gaps
        .iter()
        .map(|(at, gap)| (*at, Run::Gap(gap)))
        .chain(ranges.iter().map(|r| (r.leaf_index, Run::Range(r))))
        .collect();
    runs.sort_by_key(|(at, _)| *at);
    // The next insertion id and the leaf it would take.
    let (mut next_id, mut next_leaf) = (1i64, 0u64);
    for (at, run) in runs {
        let rows = at.saturating_sub(next_leaf);
        if id < next_id.saturating_add_unsigned(rows) {
            break;
        }
        match run {
            Run::Gap(gap) => {
                if id <= gap.last_id {
                    return Err(unavailable(
                        "gap",
                        format!("insertion id {id} is in a gap of the log: no row was leafed"),
                    ));
                }
                (next_id, next_leaf) = (gap.last_id + 1, at + 1);
            }
            Run::Range(range) => {
                if id <= range.last_id {
                    return Err(unavailable(
                        "expired",
                        format!("insertion id {id} is in an expired range: its row is deleted"),
                    ));
                }
                (next_id, next_leaf) = (range.last_id + 1, at + range.count);
            }
        }
    }
    Ok(next_leaf + u64::try_from(id - next_id).unwrap_or(0))
}

/// The insertion id of a frame, in the live log or a retained sealed file.
fn id_of_frame(
    live: &Connection,
    sources: &[SourceFile],
    frame: &[u8; 16],
) -> Result<i64, ExportError> {
    for source in sources {
        let file = source.conn.as_ref().unwrap_or(live);
        let found: Option<i64> = file
            .query_row(
                "SELECT rowid FROM transparency_log WHERE frame_id = ?1 AND rowid > ?2 AND rowid <= ?3",
                params![&frame[..], source.after, source.last],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = found {
            return Ok(id);
        }
    }
    Err(unavailable(
        "unknown_row",
        "no retained row has that frame id",
    ))
}

impl TransparencyLogAdapter {
    /// The `.tlog-proof` of one row. Refused while an erasure is open, for a row no head covers yet and for one
    /// that is in a gap or an expired range.
    pub fn inclusion_proof(&self, row: RowSelector) -> Result<InclusionProof, ExportError> {
        let live_path = self.live_path()?;
        let reader = open_log_connection(&live_path, LogRole::ReadOnly)?;
        self.refuse_if_erasure_open(&reader)?;
        let (epoch, generation) = counters(&reader)?;
        let target = in_read(&reader, || Ok(high_water_on(&reader)?))?;
        let captured = Captured {
            epoch,
            generation,
            target,
        };
        let newest = advertised_head(&reader)?.ok_or(ExportError::NoHead)?;
        let snapshot = self.snapshot(&reader, &captured, newest.size)?;
        let id = match row {
            RowSelector::InsertionId(id) if id >= 1 => id,
            RowSelector::InsertionId(_) => {
                return Err(unavailable("unknown_row", "insertion ids start at 1"))
            }
            RowSelector::FrameId(frame) => id_of_frame(&reader, &snapshot.sources, &frame)?,
        };
        let index = leaf_index_of(id, &snapshot.gaps, &snapshot.ranges)?;
        if index >= newest.size {
            return Err(unavailable(
                "not_covered",
                format!("no signed head covers insertion id {id} yet"),
            ));
        }
        // The newest head a witness saw that still covers the row, else the newest head.
        let names: Vec<String> = witnesses(&reader)?.into_iter().map(|w| w.name).collect();
        let witnessed_size: Option<i64> = {
            let mut statement = reader.prepare(
                "SELECT size, note FROM tlog_checkpoint WHERE size > ?1 ORDER BY size DESC",
            )?;
            let mut found = statement.query([i64::try_from(index).unwrap_or(i64::MAX)])?;
            let mut chosen = None;
            while let Some(row) = found.next()? {
                let note: String = row.get(1)?;
                if names.iter().any(|name| has_line(&note, name)) {
                    chosen = Some(row.get(0)?);
                    break;
                }
            }
            chosen
        };
        let head = match witnessed_size {
            Some(size) => reader.query_row(
                "SELECT size, root, note, signed_at_ns FROM tlog_checkpoint WHERE size = ?1",
                [size],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, Vec<u8>>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                },
            )?,
            None => (
                i64::try_from(newest.size).unwrap_or(i64::MAX),
                newest.root.to_vec(),
                newest.note.clone(),
                newest.signed_at_ns,
            ),
        };
        let size = u64::try_from(head.0).unwrap_or(0);
        let root = Hash::try_from(head.1.as_slice()).map_err(|_| {
            ExportError::StoreUnreadable("a checkpoint root is not 32 bytes".into())
        })?;
        let mut cursor = Cursor {
            sources: snapshot.sources,
            at: 0,
            after: id - 1,
            upto: id,
            queue: VecDeque::new(),
        };
        let found = cursor.next(&reader, &captured)?.filter(|row| row.id == id);
        let Some(found) = found else {
            return Err(unavailable(
                "unknown_row",
                format!("the log holds no row for insertion id {id}"),
            ));
        };
        let mut line = Vec::with_capacity(1024);
        let leaf = found.record(&mut line, index)?;
        let leaves = StoreLeaves {
            conn: &reader,
            rows: AdapterRows(self),
        };
        let source = ExpiredNodes::load(&reader, &leaves)?;
        let path = inclusion_proof(&source, index, size)
            .map_err(|error| ExportError::StoreUnreadable(format!("the audit path: {error:?}")))?;
        if !maos_tlog::verify_inclusion(index, size, &leaf, &path, &root) {
            return Err(ExportError::StoreDiverged(format!(
                "the row at leaf {index} does not prove into the head of size {size}"
            )));
        }
        let record = std::str::from_utf8(&line)
            .map_err(|_| ExportError::StoreUnreadable("a row record is not text".into()))?;
        let leaf_hex: String = leaf.iter().map(|b| format!("{b:02x}")).collect();
        // Canonical: the keys in order, the record byte for byte as rows.jsonl has it.
        let extra = format!(
            "{{\"leaf_hash\":\"{leaf_hex}\",\"leaf_index\":{index},\"record\":{},\
             \"schema\":\"maos.inclusion-record.v1\"}}",
            record.trim_end_matches('\n')
        );
        Ok(InclusionProof {
            file: tlog_proof(extra.as_bytes(), index, &path, &head.2),
            insertion_id: id,
            leaf_index: index,
            head_size: size,
            witnessed: witnessed_size.is_some(),
        })
    }
}
