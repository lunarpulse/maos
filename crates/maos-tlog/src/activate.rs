//! Activation: the one step that switches evidence on (`signer_state.first_activation_order`,
//! C-12, E36-REQ-207, -208), and `new-origin`, the one way a new origin starts (E36-REQ-144).
//!
//! The order is the point: (1) the signer file in phase `bootstrap` with the new `log_id` is
//! durable before anything else changes; (2) the tree store, `tlog_state` with the same `log_id`,
//! no signed size and the highest insertion id present as `backfill_target_id`, in one
//! transaction; (3) the writer-interlock triggers. The first head follows from the cycle: its
//! checkpoint transaction, then the signer file in phase `active`. A kill between any two writes
//! leaves one row of the table in `continuity`, and activation run again continues with the
//! recorded `log_id` and rebuilds a half-built store; it never starts a second backfill over an
//! active signer and never mints a second origin without `new-origin`.
//!
//! The caller has taken the cycle lock and has finished boot recovery. Activation refuses while a
//! `tlog_op` is pending: an operation begun on a dormant store has no receipts, and once the store
//! exists recovery would demand one for every replacement.

use std::path::Path;

use rusqlite::{Connection, TransactionBehavior};

use crate::continuity::{inspect, Inspection};
use crate::error::CycleError;
use crate::op::check_activation_allowed;
use crate::retired_store::keep_retired_store;
use crate::schema::{create_tables, TABLES};
use crate::signer_state::{self, Head, Phase, ReadOutcome, SignerState};
use crate::state::{insert_state, read_state};

/// The writer-interlock triggers: name, event, table. Each aborts when the connection lacks
/// `maos_tlog_writer()`. A guard, not a barrier (`writer_interlock.status`).
pub const TRIGGERS: [(&str, &str, &str); 4] = [
    ("maos_tlog_guard_log_update", "UPDATE", "transparency_log"),
    ("maos_tlog_guard_log_delete", "DELETE", "transparency_log"),
    (
        "maos_tlog_guard_segments_delete",
        "DELETE",
        "transparency_log_segments",
    ),
    (
        "maos_tlog_guard_segments_expire",
        "UPDATE OF expired_at_ns",
        "transparency_log_segments",
    ),
];

/// A fresh `log_id` from the operating system's CSPRNG.
pub fn random_log_id() -> Result<[u8; 16], CycleError> {
    let mut id = [0u8; 16];
    getrandom::fill(&mut id).map_err(|e| CycleError::Host(format!("log id: {e}")))?;
    Ok(id)
}

fn table_exists(conn: &Connection, table: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [table],
        |row| row.get(0),
    )
}

/// Install the four triggers on every guarded table that exists. Safe to repeat.
pub fn install_triggers(conn: &Connection) -> rusqlite::Result<()> {
    for (name, event, table) in TRIGGERS {
        if table_exists(conn, table)? {
            conn.execute_batch(&format!(
                "CREATE TRIGGER IF NOT EXISTS {name} BEFORE {event} ON {table}
                 BEGIN SELECT RAISE(ABORT, 'writer not tlog-aware')
                       WHERE maos_tlog_writer() IS NOT 1; END;"
            ))?;
        }
    }
    Ok(())
}

/// Which of the four triggers are missing from a database whose tables exist.
pub fn missing_triggers(conn: &Connection) -> rusqlite::Result<Vec<&'static str>> {
    let mut missing = Vec::new();
    for (name, _, table) in TRIGGERS {
        if table_exists(conn, table)? {
            let present: bool = conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = ?1)",
                [name],
                |row| row.get(0),
            )?;
            if !present {
                missing.push(name);
            }
        }
    }
    Ok(missing)
}

/// A durable step of activation, reported to the hook after it completed. The kill tests stop
/// here: the hook returns an error to stand for a process that died after that step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The signer file in phase `bootstrap` is durable.
    MarkerDurable,
    /// The tree store and `tlog_state` are committed.
    StoreCreated,
    /// The triggers are installed.
    TriggersInstalled,
}

/// What activation did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activation {
    pub log_id: [u8; 16],
    pub backfill_target_id: i64,
    /// An interrupted activation was continued (or restarted) rather than begun.
    pub continued: bool,
}

fn io_error(error: std::io::Error) -> CycleError {
    CycleError::Host(format!("signer state file: {error}"))
}

/// Drop every tree-store table except `tlog_op` and build them again with a fresh `tlog_state`
/// row, in one transaction.
fn rebuild_store(
    conn: &mut Connection,
    log_id: &[u8; 16],
    backfill_target_id: i64,
) -> Result<(), CycleError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for table in TABLES {
        if table != "tlog_op" {
            tx.execute_batch(&format!("DROP TABLE IF EXISTS {table};"))?;
        }
    }
    create_tables(&tx)?;
    insert_state(&tx, log_id, backfill_target_id)?;
    charge_surviving_task_claims(&tx)?;
    tx.commit()?;
    Ok(())
}

/// The task claims (`transparency_log_task_events`, owned by `maos-iac`, never dropped by a rebuild) that were charged
/// to the counter before it was reset: charge them again, so their retirement later releases bytes the counter holds
/// and does not floor at zero while rotation fires early. A claim written before activation carries
/// `counted_bytes = 0`, was never charged and is not charged now.
fn charge_surviving_task_claims(tx: &rusqlite::Transaction<'_>) -> Result<(), CycleError> {
    let has_claims: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'transparency_log_task_events')",
        [],
        |row| row.get(0),
    )?;
    if !has_claims {
        return Ok(());
    }
    tx.execute(
        "UPDATE tlog_state SET store_bytes = store_bytes + (
             SELECT COALESCE(SUM(counted_bytes + ?1), 0) FROM transparency_log_task_events WHERE counted_bytes > 0
         ) WHERE id = 1",
        [crate::schema::ROW_OVERHEAD_BYTES],
    )?;
    Ok(())
}

fn finish(
    conn: &mut Connection,
    log_id: [u8; 16],
    high_water: &mut dyn FnMut() -> Result<i64, CycleError>,
    hook: &mut dyn FnMut(Step) -> Result<(), CycleError>,
    continued: bool,
) -> Result<Activation, CycleError> {
    hook(Step::MarkerDurable)?;
    let backfill_target_id = high_water()?;
    rebuild_store(conn, &log_id, backfill_target_id)?;
    hook(Step::StoreCreated)?;
    install_triggers(conn)?;
    hook(Step::TriggersInstalled)?;
    Ok(Activation {
        log_id,
        backfill_target_id,
        continued,
    })
}

/// Activate the evidence store of `conn`'s database, keeping its signer state in `dir`.
///
/// `new_log_id` is used only when no marker exists yet. `high_water` returns the highest
/// insertion id present across sealed segments, expired ranges and the live log; it is called
/// after the marker is durable and its answer is the backfill target.
///
/// # Errors
/// A pending `tlog_op`; an active store (call `inspect` first); a state that ends continuity.
pub fn activate(
    conn: &mut Connection,
    dir: &Path,
    new_log_id: [u8; 16],
    high_water: &mut dyn FnMut() -> Result<i64, CycleError>,
    hook: &mut dyn FnMut(Step) -> Result<(), CycleError>,
) -> Result<Activation, CycleError> {
    check_activation_allowed(conn)?;
    let (log_id, marker_needed, continued) = match inspect(conn, dir)? {
        Inspection::Dormant => (new_log_id, true, false),
        Inspection::Interrupted {
            log_id,
            marker_durable: true,
        } => (log_id, false, true),
        Inspection::Interrupted {
            marker_durable: false,
            ..
        } => (new_log_id, true, true),
        Inspection::Healthy(_) | Inspection::DatabaseAhead { .. } => {
            return Err(CycleError::Host(
                "the evidence store is already active".into(),
            ))
        }
        Inspection::Broken(broken) => return Err(CycleError::Continuity(broken.to_string())),
    };
    if marker_needed {
        signer_state::write(dir, &SignerState::bootstrap(log_id)).map_err(io_error)?;
    }
    finish(conn, log_id, high_water, hook, continued)
}

/// What `new-origin` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewOrigin {
    /// The origin that ended, when a readable signer state named one.
    pub old_log_id: Option<[u8; 16]>,
    pub activation: Activation,
}

/// Start a new origin: keep the old signer state as a marked copy, write a new marker with
/// `new_log_id` (the key list carries over), then rebuild the tree store under it. Continuity
/// with every earlier head ends. A log that has scrubbed rows and expired ranges is no obstacle.
///
/// # Errors
/// A pending `tlog_op`, or `new_log_id` equal to the origin it would end.
pub fn new_origin(
    conn: &mut Connection,
    dir: &Path,
    new_log_id: [u8; 16],
    high_water: &mut dyn FnMut() -> Result<i64, CycleError>,
    hook: &mut dyn FnMut(Step) -> Result<(), CycleError>,
) -> Result<NewOrigin, CycleError> {
    check_activation_allowed(conn)?;
    let mut marker = SignerState::bootstrap(new_log_id);
    let mut old_log_id = None;
    let db = read_state(conn)?;
    if db.as_ref().is_some_and(|db| db.log_id == new_log_id) {
        return Err(CycleError::Host("a new origin needs a new log id".into()));
    }
    // What the origin being ended leaves is kept before anything is dropped: its tree store
    // (`kept_forever`) and its signer state, marked retired. The retired state is what lets a
    // restart tell a killed `new-origin` from a stale marker (`inspect`); when the state file is
    // not readable it is written from the database's own signed head.
    if let Some(db) = &db {
        keep_retired_store(conn, dir, &db.log_id)?;
    }
    match signer_state::read(dir) {
        ReadOutcome::State(old) => {
            if old.log_id == new_log_id {
                return Err(CycleError::Host("a new origin needs a new log id".into()));
            }
            signer_state::keep_retired(dir, &old).map_err(io_error)?;
            marker.keys = old.keys.clone();
            old_log_id = Some(old.log_id);
        }
        _ => {
            if let Some(db) = &db {
                let last = match (db.signed_size, db.signed_root, &db.signed_frontier) {
                    (Some(size), Some(root), Some(frontier)) => Some(Head {
                        size,
                        root,
                        frontier: frontier.to_bytes(),
                    }),
                    _ => None,
                };
                let from_database = SignerState {
                    phase: if last.is_some() {
                        Phase::Active
                    } else {
                        Phase::Bootstrap
                    },
                    retired: true,
                    log_id: db.log_id,
                    last,
                    keys: Vec::new(),
                };
                signer_state::keep_retired(dir, &from_database).map_err(io_error)?;
                old_log_id = Some(db.log_id);
            }
        }
    }
    signer_state::write(dir, &marker).map_err(io_error)?;
    let activation = finish(conn, new_log_id, high_water, hook, false)?;
    Ok(NewOrigin {
        old_log_id,
        activation,
    })
}
