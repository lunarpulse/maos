//! Story 43.11 — a task store and a log that were not restored together, on a real Host: files are swapped while the
//! Host is down, and the next start either refuses with the typed fence or, where the restore is consistent with
//! what the store recorded, decides from the store.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use maos_eval::task_crash::kill::announce;
use maos_eval::task_crash::results::{CaseResult, Status};
use rusqlite::Connection;

use crate::graded::{acknowledged_id, finals, finish_ask, labelled, not_reached, Out};
use crate::host::{Cast, Host, ID};

const INSTALLED: Cast = Cast {
    installed: true,
    native: false,
};
const DB: &str = "task-store.sqlite3";
const LOG: &str = "transparency.sqlite";

/// The files of one database (`name`, `name-wal`, `name-shm`) in `dir`.
struct Files {
    dir: PathBuf,
    held: Vec<(String, Vec<u8>)>,
    name: &'static str,
}

fn database(dir: PathBuf, name: &'static str) -> Files {
    let held = ["", "-wal", "-shm"]
        .iter()
        .filter_map(|suffix| {
            let file = format!("{name}{suffix}");
            std::fs::read(dir.join(&file))
                .ok()
                .map(|bytes| (file, bytes))
        })
        .collect();
    Files { dir, held, name }
}

fn remove(dir: &std::path::Path, name: &str) {
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(dir.join(format!("{name}{suffix}")));
    }
}

impl Files {
    /// Put these files back, and no other file of the same database.
    fn restore(&self) {
        remove(&self.dir, self.name);
        for (file, bytes) in &self.held {
            use std::os::unix::fs::PermissionsExt as _;
            let path = self.dir.join(file);
            std::fs::write(&path, bytes).expect("restore a file");
            // The store refuses a file group or other can read.
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                .expect("restore its mode");
        }
    }
}

fn store_files(host: &Host) -> Files {
    database(host.store_dir(), DB)
}

fn log_files(host: &Host) -> Files {
    database(host.scratch.0.join("home/.maos/audit"), LOG)
}

/// Start the Host and expect it to refuse: whether it exited naming the typed fence.
fn refuses(host: &mut Host) -> bool {
    let before = host.stderr().matches("task_store_out_of_step:").count();
    host.boot_armed(None, false);
    let code = host.wait_exit();
    code == Some(78) && host.stderr().matches("task_store_out_of_step:").count() > before
}

fn asked_and_finished(host: &mut Host, key: &str) -> Option<String> {
    let asked = host.ask_when_directable(&[ID, "restorable", "--key", key]);
    let id = acknowledged_id(&asked)?;
    host.finished(&id);
    Some(id)
}

/// A result of a case graded on its observations only: it names no task.
fn observed_only(
    out: &Out,
    case: &str,
    host: &Host,
    point: &str,
    observed: Vec<String>,
) -> CaseResult {
    let none = BTreeSet::new();
    CaseResult {
        id: case.to_owned(),
        status: Status::Reached,
        trigger: Some(format!("harness:{point}")),
        preparation_ids: Vec::new(),
        ledger: Vec::new(),
        ledger_at_kill: None,
        evidence: out.standard_evidence(case, host, &none, &none),
        tasks: Vec::new(),
        observed,
        not_measured: Vec::new(),
        rows_at_kill: Vec::new(),
        note: Some(
            host.stderr()
                .lines()
                .rev()
                .filter(|line| line.contains("task"))
                .take(3)
                .collect::<Vec<_>>()
                .join(" | "),
        ),
    }
}

/// The restored pair is refused twice; the matching pair put back starts.
fn fences_until_repaired(
    out: &Out,
    case: &str,
    host: &mut Host,
    point: &str,
    broken: &Files,
    repaired: &Files,
) -> CaseResult {
    broken.restore();
    let mut observed = Vec::new();
    let first = refuses(host);
    if first {
        observed.push("typed_fence_reported".to_owned());
    }
    let second = refuses(host);
    repaired.restore();
    host.boot();
    let started = !host.agents().is_empty();
    host.stop("-TERM");
    if first && second && started {
        observed.push("host_refuses_to_start_until_repaired".to_owned());
    }
    observed_only(out, case, host, point, observed)
}

pub(crate) fn k29(out: &Out) -> CaseResult {
    const POINT: &str = "restore.store_behind_log";
    let mut host = Host::new(INSTALLED);
    host.boot();
    host.stop("-TERM");
    let older = store_files(&host);
    host.boot();
    let Some(_) = asked_and_finished(&mut host, "k29") else {
        return not_reached(
            "K29",
            &announce(POINT),
            "the ask was not acknowledged".to_owned(),
        );
    };
    host.stop("-TERM");
    let newer = store_files(&host);
    fences_until_repaired(out, "K29", &mut host, POINT, &older, &newer)
}

pub(crate) fn k30(out: &Out) -> CaseResult {
    const POINT: &str = "restore.log_behind_store";
    let mut host = Host::new(INSTALLED);
    host.boot();
    host.stop("-TERM");
    let older = log_files(&host);
    host.boot();
    let Some(_) = asked_and_finished(&mut host, "k30") else {
        return not_reached(
            "K30",
            &announce(POINT),
            "the ask was not acknowledged".to_owned(),
        );
    };
    host.stop("-TERM");
    let newer = log_files(&host);
    fences_until_repaired(out, "K30", &mut host, POINT, &older, &newer)
}

pub(crate) fn k31(out: &Out) -> CaseResult {
    const POINT: &str = "restore.store_missing_with_marker";
    let mut host = Host::new(INSTALLED);
    host.boot();
    let Some(_) = asked_and_finished(&mut host, "k31") else {
        return not_reached(
            "K31",
            &announce(POINT),
            "the ask was not acknowledged".to_owned(),
        );
    };
    host.stop("-TERM");
    let whole = store_files(&host);
    remove(&host.store_dir(), DB);
    let mut observed = Vec::new();
    let first = refuses(&mut host);
    if first {
        observed.push("typed_fence_reported".to_owned());
    }
    let second = refuses(&mut host);
    if !host.store_dir().join(DB).exists() {
        observed.push("empty_store_never_created".to_owned());
    }
    whole.restore();
    host.boot();
    let started = !host.agents().is_empty();
    host.stop("-TERM");
    if first && second && started {
        observed.push("host_refuses_to_start_until_repaired".to_owned());
    }
    observed_only(out, "K31", &host, POINT, observed)
}

/// The log restored alone to before the dispatch: the store's own attempt row decides, and nothing is sent again.
pub(crate) fn k37(out: &Out) -> CaseResult {
    const POINT: &str = "restore.log_only_rolled_back_before_dispatch";
    const ACKED: &str = "accept.after_response";
    const TURN: &str = "runner.mid_turn";
    let trigger = announce(POINT);
    let mut host = Host::new(INSTALLED);
    host.boot_armed(Some(ACKED), true);
    if !host.wait_directable(ID) {
        return not_reached("K37", &trigger, "the target never came up".to_owned());
    }
    let asking = host.ask_start(&["restorable", "--key", "k37"]);
    if !host.wait_announce(ACKED, Duration::from_secs(60)) {
        return not_reached("K37", &trigger, "the accept point never came".to_owned());
    }
    let asked = finish_ask(asking, Duration::from_secs(20));
    let Some(id) = acknowledged_id(&asked) else {
        let _ = host.kill_at_point(ACKED);
        return not_reached("K37", &trigger, "the ask was not acknowledged".to_owned());
    };
    if let Err(error) = host.kill_at_point(ACKED) {
        return not_reached("K37", &trigger, format!("{error:?}"));
    }
    // Accepted and nothing dispatched: the log this is restored to.
    let before_dispatch = log_files(&host);
    host.boot_armed(Some(TURN), false);
    if !host.wait_announce(TURN, Duration::from_secs(60)) {
        return not_reached("K37", &trigger, "the turn never ran".to_owned());
    }
    // The point is after the Host's delivery call: wait for the runner to have taken the frame.
    let until = Instant::now() + Duration::from_secs(30);
    while host.runner_deliveries(&id) == 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    if let Err(error) = host.kill_at_point(TURN) {
        return not_reached("K37", &trigger, format!("{error:?}"));
    }
    let delivered = host.runner_deliveries(&id);
    let at_kill = host.store_ledger();
    before_dispatch.restore();
    host.boot();
    host.finished(&id);
    std::thread::sleep(Duration::from_secs(1));
    let mut observed = Vec::new();
    if delivered == 1 && host.runner_deliveries(&id) == 1 {
        observed.push("zero_redeliveries".to_owned());
    }
    let acknowledged: BTreeSet<String> = [id].into();
    let (ids, ledger, tasks) = finals(&host, "t1", &acknowledged);
    CaseResult {
        id: "K37".to_owned(),
        status: Status::Reached,
        trigger: Some(format!("harness:{POINT}")),
        preparation_ids: Vec::new(),
        ledger,
        ledger_at_kill: Some(labelled(&at_kill, "t1")),
        evidence: out.standard_evidence("K37", &host, &at_kill, &ids),
        tasks,
        observed,
        not_measured: Vec::new(),
        rows_at_kill: Vec::new(),
        note: Some(format!("deliveries before the restore: {delivered}")),
    }
}

/// A task and its ledger row pruned past their retention while the log still holds their rows: a healthy reboot.
pub(crate) fn k39(out: &Out) -> CaseResult {
    const POINT: &str = "restore.after_ledger_pruning";
    let trigger = announce(POINT);
    let mut host = Host::new(INSTALLED);
    host.boot();
    let (Some(old), Some(newest)) = (
        asked_and_finished(&mut host, "k39-old"),
        asked_and_finished(&mut host, "k39-new"),
    ) else {
        return not_reached("K39", &trigger, "an ask was not acknowledged".to_owned());
    };
    host.stop("-TERM");
    // Past the replay window and the retention, as the clock would leave the first task.
    Connection::open(host.store_dir().join(DB))
        .expect("the store")
        .execute(
            "UPDATE task SET ended_ns = 1, replay_until_ns = 2 WHERE task_id = ?1",
            [&old],
        )
        .expect("age the task");
    // This boot retires its claims and prunes it.
    host.boot();
    host.stop("-TERM");
    let gone = !host.store_ledger().contains(&old) && host.store_ledger().contains(&newest);
    host.boot();
    let started = !host.agents().is_empty();
    let rows: i64 = host
        .journal()
        .query_row(
            "SELECT COUNT(*) FROM transparency_log WHERE intent LIKE ?1",
            [format!("task.{old}:%")],
            |row| row.get(0),
        )
        .expect("the audit rows");
    host.stop("-TERM");
    let mut observed = Vec::new();
    if gone && rows > 0 && started {
        observed.push("normal_start_no_fence".to_owned());
    }
    observed_only(out, "K39", &host, POINT, observed)
}
