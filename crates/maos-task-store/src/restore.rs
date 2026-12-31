//! Story 43.11 — is the store in step with the log? Judged at boot from the log's claims only, never from plain log
//! rows: a claim is retired before the task's ledger row may be pruned, so a healthy store always holds the ledger
//! row of any claim that survives, and pruned history can never look like a restore.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::error::{db, StoreError};
use crate::store::TaskStore;

/// The store id the sidecar marker of `dir` names, when a marker is there.
///
/// # Errors
/// The marker cannot be read.
pub fn marker_store_id(dir: &Path) -> Result<Option<String>, StoreError> {
    crate::store::read_marker(dir)
}

struct Row {
    terminal: bool,
    accepted_logged: bool,
    terminal_logged: bool,
    retiring_or_retired: bool,
    erasing: bool,
    resolution_logged: Option<bool>,
}

impl TaskStore {
    /// The newest commit of this store. It never goes backwards in the life of a store.
    ///
    /// # Errors
    /// The store is fenced or cannot be read.
    pub fn commit_seq(&self) -> Result<i64, StoreError> {
        // The writer raises a fence before it lets go of the connection: checked under it, the number read is durable.
        let conn = self.lock();
        self.fence.check()?;
        conn.query_row(
            "SELECT COALESCE(MAX(commit_seq), 0) FROM ledger",
            [],
            |row| row.get(0),
        )
        .map_err(db)
    }

    /// Whether this store is older than `recorded`, the newest commit the log knows of it: it was put back to an
    /// earlier point. The log records a commit before a task is delivered and before an erasure is complete, so
    /// such a store could run a delivered task again or show an erased answer.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn older_than(&self, recorded: i64) -> Result<Option<String>, StoreError> {
        let held = self.commit_seq()?;
        Ok((held < recorded).then(|| {
            format!("the task store is older than the log: it is at commit {held}, the log knows of {recorded}")
        }))
    }

    /// What is out of step between this store and the `claims` of the log, as `(task id, claim kind)` pairs; the
    /// claim of a store names it `store:<id>`. `None` is in step.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn out_of_step(&self, claims: &[(String, String)]) -> Result<Option<String>, StoreError> {
        let ledger: HashSet<String> = self.ledger()?.into_iter().map(|row| row.task_id).collect();
        let rows = self.restore_rows()?;
        let mut claimed: HashSet<(&str, &str)> = HashSet::with_capacity(claims.len());
        for (task, kind) in claims {
            claimed.insert((task.as_str(), kind.as_str()));
            if let Some(store) = task.strip_prefix("store:") {
                if kind == "store_opened" && store != self.store_id() {
                    return Ok(Some(format!(
                        "the log names task store {store}, this is task store {}",
                        self.store_id()
                    )));
                }
                continue;
            }
            let behind = |what: &str| {
                Ok(Some(format!(
                    "the task store is older than the log: {what} of task {task}"
                )))
            };
            if !ledger.contains(task) {
                return behind("it does not hold the acceptance");
            }
            let row = rows.get(task);
            match kind.as_str() {
                "terminal" if row.is_some_and(|row| !row.terminal) => {
                    return behind("it does not hold the end");
                }
                "halt_resolved"
                    if row.is_none_or(|row| !row.erasing && row.resolution_logged.is_none()) =>
                {
                    return behind("it does not hold the halt resolution");
                }
                _ => {}
            }
        }
        for (task, row) in &rows {
            if row.retiring_or_retired {
                continue;
            }
            let ahead = |what: &str| {
                Ok(Some(format!(
                    "the log is older than the task store: it holds no claim for {what} of task {task}"
                )))
            };
            if row.accepted_logged && !claimed.contains(&(task.as_str(), "accepted")) {
                return ahead("the acceptance");
            }
            if row.terminal_logged && !claimed.contains(&(task.as_str(), "terminal")) {
                return ahead("the end");
            }
            if row.resolution_logged == Some(true)
                && !claimed.contains(&(task.as_str(), "halt_resolved"))
            {
                return ahead("the halt resolution");
            }
        }
        Ok(None)
    }

    fn restore_rows(&self) -> Result<HashMap<String, Row>, StoreError> {
        self.fence.check()?;
        let conn = self.lock();
        let mut statement = conn
            .prepare(
                "SELECT t.task_id, t.state NOT IN ('accepted','running'), t.acceptance_logged,
                        t.claims_retiring OR t.claims_retired, t.erasing, r.logged, t.terminal_logged
                 FROM task t LEFT JOIN task_halt_resolution r ON r.task_id = t.task_id",
            )
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    Row {
                        terminal: row.get(1)?,
                        accepted_logged: row.get(2)?,
                        retiring_or_retired: row.get(3)?,
                        erasing: row.get(4)?,
                        resolution_logged: row.get(5)?,
                        terminal_logged: row.get(6)?,
                    },
                ))
            })
            .map_err(db)?
            .collect::<Result<HashMap<_, _>, _>>()
            .map_err(db)?;
        Ok(rows)
    }
}
