//! What the host's raw reader hands the cycle, and how a window becomes a run of leaves.
//!
//! One sequence by insertion id (E36-REQ-10): rows of sealed segments and of the live log are
//! one ordered list, and ids that are not rows are gap leaves, so the head size is a leaf count.

use crate::error::CycleError;
use crate::leaf::{Gap, GapReason, RawRow};
use crate::tree::Hash;

/// A registry row of an expired segment: its ids are in the tree as one reason-1 gap leaf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpiredRange {
    pub first_id: i64,
    pub last_id: i64,
    /// `manifest_sha256` of the registry row: the gap leaf's evidence.
    pub manifest_sha256: Hash,
}

/// A window of the log in insertion order, read from sealed segment files and the live log.
///
/// The window covers the ids `after_id + 1 ..= last_id`, where `after_id` is the id the cycle
/// asked to read after. The epoch and generation the commit transaction compares are not part of
/// it: the cycle reads them itself BEFORE it asks for the window, so a host cannot hand back
/// counters read after its rows (a scrub in between would then pass the guard).
#[derive(Debug, Clone)]
pub struct RawWindow {
    /// Ascending insertion ids.
    pub rows: Vec<RawRow>,
    /// Expired registry rows inside the window, ascending.
    pub expired: Vec<ExpiredRange>,
    /// The highest id the window covers: the last row, or the end of the last expired range.
    pub last_id: i64,
}

/// One leaf of a window, in leaf order.
#[derive(Debug)]
pub(crate) enum Step<'a> {
    Gap(Gap),
    Row(&'a RawRow),
}

/// Merge rows and expired ranges into leaves. Ids the window covers that are neither a row nor
/// an expired range become reason-2 gaps with zero evidence.
pub(crate) fn plan(after_id: i64, window: &RawWindow) -> Result<Vec<Step<'_>>, CycleError> {
    let bad = |why: String| CycleError::Window(why);
    let mut steps = Vec::with_capacity(window.rows.len() + window.expired.len());
    let mut cursor = after_id;
    let (mut r, mut e) = (0, 0);
    while r < window.rows.len() || e < window.expired.len() {
        let take_row = match (window.rows.get(r), window.expired.get(e)) {
            (Some(row), Some(range)) => row.insertion_id() < range.first_id,
            (Some(_), None) => true,
            (None, _) => false,
        };
        if take_row {
            let row = &window.rows[r];
            r += 1;
            let id = row.insertion_id();
            if id <= cursor {
                return Err(bad(format!("row {id} is not above id {cursor}")));
            }
            if id - cursor > 1 {
                steps.push(Step::Gap(Gap::new(
                    cursor,
                    id - 1,
                    GapReason::Unexplained,
                    [0u8; 32],
                )?));
            }
            steps.push(Step::Row(row));
            cursor = id;
        } else {
            let range = &window.expired[e];
            e += 1;
            if range.first_id > range.last_id || range.first_id <= cursor {
                return Err(bad(format!(
                    "expired range {}..={} does not follow id {cursor}",
                    range.first_id, range.last_id
                )));
            }
            if range.first_id - cursor > 1 {
                steps.push(Step::Gap(Gap::new(
                    cursor,
                    range.first_id - 1,
                    GapReason::Unexplained,
                    [0u8; 32],
                )?));
            }
            steps.push(Step::Gap(Gap::new(
                range.first_id - 1,
                range.last_id,
                GapReason::ExpiredBeforeTree,
                range.manifest_sha256,
            )?));
            cursor = range.last_id;
        }
    }
    if window.last_id < cursor {
        return Err(bad(format!(
            "the window ends at id {} below its last leaf at id {cursor}",
            window.last_id
        )));
    }
    if window.last_id > cursor {
        steps.push(Step::Gap(Gap::new(
            cursor,
            window.last_id,
            GapReason::Unexplained,
            [0u8; 32],
        )?));
    }
    Ok(steps)
}
