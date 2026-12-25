//! What every graded case needs: the evidence directory, task records read at the runner's count, and the ledger
//! labelled by the one request the case issues.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::{Child, Output};
use std::time::{Duration, Instant};

use maos_eval::task_crash::results::{CaseResult, Evidence, LedgerEntry, Status, TaskResult};
use sha2::{Digest, Sha256};

use crate::host::Host;

/// The directory of one graded run.
pub(crate) struct Out {
    pub(crate) dir: PathBuf,
}

impl Out {
    pub(crate) fn new(dir: PathBuf) -> Self {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("evidence")).unwrap();
        Self { dir }
    }

    pub(crate) fn evidence_dir(&self) -> PathBuf {
        self.dir.join("evidence")
    }

    /// Write one evidence file of `case` and return its name and the digest of its bytes.
    pub(crate) fn evidence(&self, case: &str, what: &str, bytes: &[u8]) -> Evidence {
        let name = format!("{case}.{what}");
        std::fs::write(self.evidence_dir().join(&name), bytes).unwrap();
        Evidence {
            name,
            sha256: format!("{:x}", Sha256::digest(bytes)),
        }
    }

    /// Keep the ordering trace the Host wrote beside its store (`maos.task-trace.v1`, every life of the Host) under
    /// `traces/<case>.jsonl`, for `cargo xtask check-trace`. It is not evidence the evaluator grades.
    pub(crate) fn keep_trace(&self, case: &str, host: &Host) {
        let Ok(bytes) = std::fs::read(host.store_dir().join("task-trace.jsonl")) else {
            return;
        };
        let dir = self.dir.join("traces");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{case}.jsonl")), bytes).unwrap();
    }

    /// The evidence every case keeps: the Host's whole standard output and the two ledger reads.
    pub(crate) fn standard_evidence(
        &self,
        case: &str,
        host: &Host,
        at_kill: &BTreeSet<String>,
        finally: &BTreeSet<String>,
    ) -> Vec<Evidence> {
        self.keep_trace(case, host);
        vec![
            self.evidence(case, "stdout.txt", host.stdout_text().as_bytes()),
            self.evidence(
                case,
                "ledger-at-kill.json",
                &serde_json::to_vec(at_kill).unwrap(),
            ),
            self.evidence(
                case,
                "ledger-final.json",
                &serde_json::to_vec(finally).unwrap(),
            ),
        ]
    }
}

/// Every id in `ids` labelled `label`: a case that issues requests under one label has no other task, so the
/// label comes from what the harness asked for and not from any answer.
pub(crate) fn labelled(ids: &BTreeSet<String>, label: &str) -> Vec<LedgerEntry> {
    ids.iter()
        .map(|id| LedgerEntry {
            id: id.clone(),
            label: label.to_owned(),
        })
        .collect()
}

/// The task as the Host reads it after the final restart, with deliveries counted at the runner. The deliveries are
/// read after a short wait, so a delivery made late is in the count.
pub(crate) fn read_task(host: &Host, id: &str, acknowledged: bool) -> TaskResult {
    let mut task = host.read_task(id, acknowledged);
    std::thread::sleep(Duration::from_secs(2));
    let delivered = host.runner_deliveries(id);
    task.deliveries = if delivered > 0 {
        BTreeMap::from([(id.to_owned(), delivered)])
    } else {
        BTreeMap::new()
    };
    task
}

/// Wait for a started `maosctl ask` to exit and return what it printed; a child that outlives `timeout` is killed.
pub(crate) fn finish_ask(mut child: Child, timeout: Duration) -> Output {
    let until = Instant::now() + timeout;
    loop {
        if child.try_wait().ok().flatten().is_some() {
            return child.wait_with_output().expect("the ask's output");
        }
        if Instant::now() >= until {
            let _ = child.kill();
            return child.wait_with_output().expect("the ask's output");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The task id an acknowledged ask printed.
pub(crate) fn acknowledged_id(output: &Output) -> Option<String> {
    let id = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && id.len() == 26).then_some(id)
}

/// A case whose point never came: reported `not_reached`, never graded as if it had.
pub(crate) fn not_reached(id: &str, trigger: &str, why: String) -> CaseResult {
    CaseResult {
        id: id.to_owned(),
        status: Status::NotReached,
        trigger: Some(trigger.to_owned()),
        preparation_ids: Vec::new(),
        ledger: Vec::new(),
        ledger_at_kill: None,
        evidence: Vec::new(),
        tasks: Vec::new(),
        observed: Vec::new(),
        not_measured: Vec::new(),
        rows_at_kill: Vec::new(),
        note: Some(why),
    }
}

/// The ledger and task records after the final restart, for a case with one label.
pub(crate) fn finals(
    host: &Host,
    label: &str,
    acknowledged: &BTreeSet<String>,
) -> (BTreeSet<String>, Vec<LedgerEntry>, Vec<TaskResult>) {
    let ids = host.store_ledger();
    let ledger = labelled(&ids, label);
    let mut read: BTreeSet<&String> = ids.iter().collect();
    read.extend(acknowledged.iter());
    let tasks = read
        .into_iter()
        .map(|id| read_task(host, id, acknowledged.contains(id)))
        .collect();
    (ids, ledger, tasks)
}

/// Whether a task reads as ended with a terminal outcome of the epic's vocabulary.
pub(crate) fn is_terminal(task: &TaskResult) -> bool {
    task.outcomes.iter().any(|o| o != "interrupted")
}
