//! The result file a harness writes after running the declared cases against a real Host.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const RESULTS_SCHEMA: &str = "maos.task-crash.result.v1";

#[derive(Debug, thiserror::Error)]
pub enum ResultsError {
    #[error("cannot read the result file {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("the result file does not parse: {0}")]
    Parse(String),
    #[error("the result file's schema is {found:?}, not \"maos.task-crash.result.v1\"")]
    Schema { found: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Results {
    pub schema: String,
    /// The fixture revision these results answer.
    pub revision: String,
    pub host: HostInfo,
    pub cases: Vec<CaseResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostInfo {
    /// The commit of the tree the Host under test was built from.
    pub commit: String,
    /// `shipped` or `crash-points`: whether the build carried the crash-point hooks.
    pub build: String,
    /// Where the committed ids were read from: `task_store_ledger`, or on a revision with no task store
    /// `transparency_log_accept_rows`.
    pub ledger_source: String,
    /// `runner` (counted at the receiving runner) or, on a revision with no runner-side count,
    /// `task_assign_rows`. A graded run accepts only `runner`.
    pub delivery_count_source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaseResult {
    /// A fixture entry id such as `K12/unsafe_class`.
    pub id: String,
    pub status: Status,
    /// The log event or crash point the kill was made at, when the case ran.
    #[serde(default)]
    pub trigger: Option<String>,
    /// Tasks the harness itself created to prepare the run (a warm-up); excluded from the case.
    #[serde(default)]
    pub preparation_ids: Vec<String>,
    /// Every task id the ledger holds for the case, each with the label the harness resolved it to
    /// through a channel that is not the Host's response.
    #[serde(default)]
    pub ledger: Vec<LedgerEntry>,
    /// The same read made while the Host was dead, before the restart; `None` when it was not made. Every id
    /// in it must still be in `ledger` with the same label.
    #[serde(default)]
    pub ledger_at_kill: Option<Vec<LedgerEntry>>,
    /// Raw artefacts of the run (the ledger dumps, the Host's output) and the digests of their bytes; a graded
    /// run recomputes them.
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    /// What the harness learned of each task it could read an outcome for.
    #[serde(default)]
    pub tasks: Vec<TaskResult>,
    #[serde(default)]
    pub observed: Vec<String>,
    /// Required observations the harness did not measure; reported, never treated as held.
    #[serde(default)]
    pub not_measured: Vec<String>,
    /// Which log rows existed when the kill landed, for the record.
    #[serde(default)]
    pub rows_at_kill: Vec<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The point was hit (or its stand-in event seen) and the Host was killed or faulted there.
    Reached,
    /// The harness tried and the point never came.
    NotReached,
    /// The harness did not try: no hook exists on this revision.
    NotReachable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    /// A file name relative to the evidence directory.
    pub name: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerEntry {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskResult {
    pub id: String,
    /// Whether any caller saw this id acknowledged.
    pub acknowledged: bool,
    /// Terminal outcomes read after the final restart: `completed`, `halted`, `orphaned`,
    /// `failed:<reason>`. Empty while the task is not terminal.
    #[serde(default)]
    pub outcomes: Vec<String>,
    /// The last state read, for a task with no outcome.
    #[serde(default)]
    pub last_state: Option<String>,
    /// Deliveries per attempt id (the task id itself on a revision with no attempts).
    #[serde(default)]
    pub deliveries: BTreeMap<String, u32>,
    /// Deliveries made by the previous binary, read from the legacy log the case seeded (the assignment rows that
    /// were already there before this Host ran). Only a case that is a legacy import may carry one; the evaluator
    /// refuses it anywhere else. It is graded added to the runner count, and both numbers are reported.
    #[serde(default)]
    pub legacy_deliveries: u32,
    /// Effect observations at a receiver that enforces the effect key; `None` when there is no receiver.
    #[serde(default)]
    pub effect_observations: Option<u32>,
}

impl Results {
    pub fn parse(bytes: &[u8]) -> Result<Self, ResultsError> {
        let results: Self =
            serde_json::from_slice(bytes).map_err(|e| ResultsError::Parse(e.to_string()))?;
        if results.schema != RESULTS_SCHEMA {
            return Err(ResultsError::Schema {
                found: results.schema,
            });
        }
        Ok(results)
    }

    pub fn load(path: &Path) -> Result<Self, ResultsError> {
        let bytes = std::fs::read(path).map_err(|source| ResultsError::Read {
            path: path.display().to_string(),
            source,
        })?;
        Self::parse(&bytes)
    }
}
