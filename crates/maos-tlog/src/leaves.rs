//! Leaf hashes recomputed from the store and the log: the [`LeafSource`] behind the signer-state
//! comparison, `resume` and the proofs of a later story.
//!
//! The tree stores no leaf hash (`leaf_hashes_stored: false`). A leaf position maps to an insertion
//! id through the gap rows (`tlog_gap`: every other position is the next row id), the row comes
//! from the host's raw reader, and its commitment from `tlog_salt` while the salt exists or from
//! `tlog_shred` after a scrub. A row that was changed after it was leafed (a replaced row) gives
//! another hash, so the tree that results does not reproduce the signed root: that is how
//! divergence is found.

use std::collections::BTreeMap;

use rusqlite::{params, Connection};

use crate::error::CycleError;
use crate::leaf::{Gap, GapReason, RawRow, Salt};
use crate::store::{leaf_kind, LeafKind, LeafSource};
use crate::tree::Hash;

/// Raw rows by insertion id, from sealed segments and the live log alike.
pub trait RowsById {
    /// Every row with an id in `first_id ..= last_id`, ascending. Ids with no row are absent.
    fn rows_between(&self, first_id: i64, last_id: i64) -> Result<Vec<RawRow>, CycleError>;
}

/// A [`LeafSource`] over the tree-store tables of `conn` and a row reader.
pub struct StoreLeaves<'a, R> {
    pub conn: &'a Connection,
    pub rows: R,
}

enum Position {
    Gap(Gap),
    Row(i64),
}

fn gap_of(after_id: i64, last_id: i64, reason: i64, evidence: &[u8]) -> Result<Gap, CycleError> {
    let reason = match reason {
        1 => GapReason::ExpiredBeforeTree,
        2 => GapReason::Unexplained,
        other => return Err(CycleError::Corrupt(format!("gap reason {other}"))),
    };
    let evidence = Hash::try_from(evidence)
        .map_err(|_| CycleError::Corrupt("a gap's evidence is not 32 bytes".into()))?;
    Ok(Gap::new(after_id, last_id, reason, evidence)?)
}

impl<R: RowsById> LeafSource for StoreLeaves<'_, R> {
    fn leaf_hashes(&self, start: u64, len: u64) -> Result<Vec<Hash>, CycleError> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let end = start
            .checked_add(len)
            .ok_or_else(|| CycleError::Corrupt("a leaf range overflows".into()))?;
        let to_i = |n: u64| i64::try_from(n).map_err(|e| CycleError::Corrupt(e.to_string()));
        let (start_i, end_i) = (to_i(start)?, to_i(end)?);

        let mut gaps: BTreeMap<u64, Gap> = BTreeMap::new();
        {
            let mut statement = self.conn.prepare_cached(
                "SELECT leaf_index, after_id, last_id, reason, evidence FROM tlog_gap
                 WHERE leaf_index >= ?1 AND leaf_index < ?2",
            )?;
            let mut found = statement.query(params![start_i, end_i])?;
            while let Some(row) = found.next()? {
                let index: i64 = row.get(0)?;
                let evidence: Vec<u8> = row.get(4)?;
                gaps.insert(
                    u64::try_from(index).map_err(|e| CycleError::Corrupt(e.to_string()))?,
                    gap_of(row.get(1)?, row.get(2)?, row.get(3)?, &evidence)?,
                );
            }
        }
        let mut cursor = match leaf_kind(self.conn, start)? {
            LeafKind::Row { insertion_id } => insertion_id,
            LeafKind::Gap { after_id, .. } => after_id + 1,
        };
        let mut positions = Vec::new();
        let (mut first_id, mut last_id) = (i64::MAX, i64::MIN);
        for position in start..end {
            if let Some(gap) = gaps.get(&position) {
                cursor = gap.last_id + 1;
                positions.push(Position::Gap(*gap));
            } else {
                first_id = first_id.min(cursor);
                last_id = last_id.max(cursor);
                positions.push(Position::Row(cursor));
                cursor += 1;
            }
        }
        if first_id > last_id {
            return Ok(positions
                .into_iter()
                .filter_map(|p| match p {
                    Position::Gap(gap) => Some(gap.leaf()),
                    Position::Row(_) => None,
                })
                .collect());
        }

        let rows: BTreeMap<i64, RawRow> = self
            .rows
            .rows_between(first_id, last_id)?
            .into_iter()
            .map(|row| (row.insertion_id(), row))
            .collect();
        let mut salts: BTreeMap<i64, Salt> = BTreeMap::new();
        {
            let mut statement = self.conn.prepare_cached(
                "SELECT insertion_id, salt FROM tlog_salt WHERE insertion_id BETWEEN ?1 AND ?2",
            )?;
            let mut found = statement.query(params![first_id, last_id])?;
            while let Some(row) = found.next()? {
                let id: i64 = row.get(0)?;
                let bytes: Vec<u8> = row.get(1)?;
                salts.insert(
                    id,
                    Salt::try_from(bytes.as_slice()).map_err(|_| {
                        CycleError::Corrupt(format!("tlog_salt {id} is not 16 bytes"))
                    })?,
                );
            }
        }
        let mut shreds: BTreeMap<i64, Hash> = BTreeMap::new();
        {
            let mut statement = self.conn.prepare_cached(
                "SELECT insertion_id, payload_commitment FROM tlog_shred
                 WHERE insertion_id BETWEEN ?1 AND ?2",
            )?;
            let mut found = statement.query(params![first_id, last_id])?;
            while let Some(row) = found.next()? {
                let id: i64 = row.get(0)?;
                let bytes: Vec<u8> = row.get(1)?;
                shreds.insert(
                    id,
                    Hash::try_from(bytes.as_slice()).map_err(|_| {
                        CycleError::Corrupt(format!("tlog_shred {id} is not 32 bytes"))
                    })?,
                );
            }
        }
        let mut leaves = Vec::with_capacity(positions.len());
        for position in positions {
            match position {
                Position::Gap(gap) => leaves.push(gap.leaf()),
                Position::Row(id) => {
                    let row = rows.get(&id).ok_or_else(|| {
                        CycleError::Corrupt(format!("row {id} is in the tree but not in the log"))
                    })?;
                    // A shredded commitment is final, as in the cycle.
                    let commitment = match (shreds.get(&id), salts.get(&id)) {
                        (Some(pc), _) => *pc,
                        (None, Some(salt)) => row.commitment(salt),
                        (None, None) => {
                            return Err(CycleError::Corrupt(format!(
                                "row {id} is in the tree but has neither a salt nor a commitment"
                            )))
                        }
                    };
                    leaves.push(row.leaf(&commitment));
                }
            }
        }
        Ok(leaves)
    }
}
