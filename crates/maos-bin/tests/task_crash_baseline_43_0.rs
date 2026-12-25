//! Story 43.0 — the crash-injection baseline: how today's Host fares when a real `maos serve` is
//! killed at an event its transparency log shows (the accept row, the `TaskAssign` row, the reply row).
//!
//! This is a measurement, not a gate. It runs the cases the frozen fixture `task-crash-v1` marks
//! `today.runs`, reports every other case `not_reachable` (no hook exists on this revision), writes the
//! result file `maos.task-crash.result.v1` and asserts only that each case it ran reached its kill event.
//! It never asserts what the Host did afterwards: that is recorded, and `task_crash_eval --mode baseline`
//! turns it into the report, which can never read as a pass. A kill by the log event is an approximation
//! of the contract's named point; each case's `stands_in` says how.
//!
//! The run boots several real Hosts, so it is `#[ignore]`d. Run it with
//! `cargo test -p maos-bin --test task_crash_baseline_43_0 -- --ignored --nocapture`; the result file is
//! written to `$MAOS_TASK_CRASH_OUT` or `target/tmp/task-crash-baseline.json`. Inference runs in replay
//! mode, so no paid call is made.
#![cfg(all(target_os = "linux", feature = "network", feature = "wasm-host"))]
#![forbid(unsafe_code)]

#[path = "../../../tests/harness/registry_20_1.rs"]
mod support;

use maos_eval::task_crash::fixture::{Entry, Trigger};
use maos_eval::task_crash::kill::{kill_when, KillError};
use maos_eval::task_crash::results::{
    CaseResult, HostInfo, LedgerEntry, Results, Status, TaskResult, RESULTS_SCHEMA,
};
use maos_eval::task_crash::Fixture;
use rusqlite::{Connection, OpenFlags};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};
use support::{publish_artifact, root, sibling, InProcessServer, Scratch};

const PROBE: &str = "recall_probe.wasm";
const ID: &str = "probe-d";
const WAIT: Duration = Duration::from_secs(90);
/// How long a task read after a restart may stay queued or running before it is recorded as it stands.
const SETTLE: Duration = Duration::from_secs(60);
/// The wait between the first read of a task after the restart and the read the result records.
const LATE_READ: Duration = Duration::from_secs(10);

fn manifest(id: &str) -> String {
    format!(
        r#"[class]
name = "{id}"
description = "directed task witness"
version = "1.0.0"
abi = "1.0"
manifest_schema_version = 7
min_substrate_version = "0.1.0-alpha.1"
forms = ["wasm-component"]
artifact = "dist/{PROBE}"
trust_tier = "public-untrusted"
[posture]
default = "assistive"
allowed_max = "assistive"
[output_shape]
required_fields = ["introduction"]
[budget]
context_window_size = 4096
time_cap_seconds = 30
[resources]
fd_max = 64
[sandbox]
tier = "T2"
[capabilities.required.iac]
send = ["spirit:peer"]
[capabilities.required.log]
recall = true
fetch = true
"#
    )
}

fn text(output: &Output) -> String {
    format!(
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Which Spirits the Host's cast holds: the installed probe, the native `nash`, or both.
#[derive(Clone, Copy)]
struct Cast {
    installed: bool,
    native: bool,
}

fn cast_text(pins: &std::path::Path, cast: Cast) -> String {
    let mut text = format!(
        "[host]\ninference_mode = 'replay'\npublisher_pins_file = '{}'\n",
        pins.display()
    );
    if cast.installed {
        text.push_str(&format!("\n[[host.spirits]]\ninstalled = '{ID}'\n"));
    }
    if cast.native {
        text.push_str(&format!(
            "\n[[host.spirits]]\nmanifest = '{}'\n",
            root().join("spirits/nash/manifest.toml").display()
        ));
    }
    text
}

/// A real `maos serve` Host over one installed probe, killed and restarted at will. The set-up follows
/// `directed_task_22_4.rs`, which proves the same Host under SIGKILL restarts.
struct Host {
    scratch: Scratch,
    _server: InProcessServer,
    config: PathBuf,
    pins: PathBuf,
    child: Option<Child>,
    cast: Cast,
}

impl Host {
    fn new(cast: Cast) -> Self {
        let scratch = Scratch::new();
        let server = InProcessServer::start(&scratch);
        let artifact = sibling(PROBE);
        let key = scratch.0.join("publisher.key");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(&key, "53".repeat(32)).unwrap();
            std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let package = scratch.0.join("package").join(ID);
        std::fs::create_dir_all(&package).unwrap();
        std::fs::copy(&artifact, package.join(PROBE)).unwrap();
        let published = package.join("manifest.toml");
        std::fs::write(&published, manifest(ID)).unwrap();
        let output = publish_artifact(
            &scratch,
            &sibling("maos-spirit"),
            &server.addr,
            &published,
            &artifact,
            &key,
        );
        assert!(output.status.success(), "publish: {}", text(&output));
        let install = scratch
            .command(&sibling("maosctl"))
            .args([
                "spirit",
                "install",
                &format!("{ID}@1.0.0"),
                "--registry-uri",
                &format!("http://{}/mcp", server.addr),
            ])
            .output()
            .unwrap();
        assert!(install.status.success(), "install: {}", text(&install));
        let _ = sibling("maos-wasm-runner");
        let init = scratch
            .command(std::path::Path::new(env!("CARGO_BIN_EXE_maos")))
            .args(["init", "--plain"])
            .output()
            .unwrap();
        assert!(init.status.success(), "init: {}", text(&init));
        let pins = support::anchor_fixture(&scratch, &[ID]);
        let config = scratch.0.join("host.toml");
        std::fs::write(&config, cast_text(&pins, cast)).unwrap();
        Self {
            scratch,
            _server: server,
            config,
            pins,
            child: None,
            cast,
        }
    }

    fn command(&self, program: &std::path::Path) -> Command {
        let mut command = self.scratch.command(program);
        command
            .env("MAOS_NOTIFY_DISABLE", "1")
            .env(
                "MAOS_OPERATOR_POLICY_FILE",
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/fixtures/operator-permit-all.cedar"
                ),
            )
            .env("MAOS_REGISTRY_URI", "")
            .env("MAOS_REGISTRY_YANK_POLL_INTERVAL_S", "300")
            .env("MAOS_YANK_POLICY", "warn")
            .env_remove("MAOS_INFERENCE_MODE")
            .env_remove("MAOS_LOOM_POSTGRES")
            .env_remove("MAOS_LOOM_HOME_TEAM")
            .env_remove("MAOS_CROSS_TEAM_SHARE_PEER")
            .env_remove("MAOS_AUDIT_KEY")
            .current_dir(root());
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("MAOS_SSO_") {
                command.env_remove(&name);
            }
        }
        command
    }

    /// Replace the cast the next `boot` serves (the previous run's tasks stay in the log).
    fn set_cast(&mut self, cast: Cast) {
        std::fs::write(&self.config, cast_text(&self.pins, cast)).unwrap();
        self.cast = cast;
    }

    fn boot(&mut self) {
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.scratch.0.join("serve.stderr"))
            .unwrap();
        let child = self
            .command(std::path::Path::new(env!("CARGO_BIN_EXE_maos")))
            .args(["serve", "--config"])
            .arg(&self.config)
            .env(
                "MAOS_REPLAY_CASSETTE",
                root().join("crates/maos-journey-test/cassettes/j-butler/on-idle-halt.json"),
            )
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .expect("spawn maos serve");
        self.child = Some(child);
        self.await_running();
    }

    fn stderr(&self) -> String {
        std::fs::read_to_string(self.scratch.0.join("serve.stderr")).unwrap_or_default()
    }

    fn ctl(&self, args: &[&str]) -> Output {
        self.command(&sibling("maosctl"))
            .args(args)
            .output()
            .unwrap()
    }

    fn agents(&self) -> Vec<String> {
        let out = self.ctl(&["agents"]);
        if !out.status.success() {
            return Vec::new();
        }
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|line| {
                let mut fields = line.split('\t');
                format!(
                    "{}\t{}",
                    fields.next().unwrap_or_default(),
                    fields.nth(1).unwrap_or_default()
                )
            })
            .collect()
    }

    fn await_running(&mut self) {
        let until = Instant::now() + WAIT;
        let mut want = Vec::new();
        if self.cast.installed {
            want.push(format!("{ID}\tRunning"));
        }
        if self.cast.native {
            want.push("nash\tRunning".to_owned());
        }
        loop {
            let agents = self.agents();
            if want.iter().all(|line| agents.contains(line)) {
                return;
            }
            if let Some(status) = self
                .child
                .as_mut()
                .and_then(|c| c.try_wait().ok().flatten())
            {
                panic!("maos serve exited early: {status}\n{}", self.stderr());
            }
            assert!(
                Instant::now() < until,
                "the cast never reached Running\n{}",
                self.stderr()
            );
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn stop(&mut self, signal: &str) {
        let mut child = self.child.take().expect("a running host");
        Command::new("kill")
            .args([signal, &child.id().to_string()])
            .status()
            .unwrap();
        let _ = child.wait();
    }

    /// The host's descendant `maos-wasm-runner` processes (the Spirit sessions).
    fn runners(&self) -> Vec<u32> {
        let root = self.child.as_ref().expect("a running host").id();
        let mut parent_of = BTreeMap::new();
        let mut comm_of = BTreeMap::new();
        for entry in std::fs::read_dir("/proc").unwrap().flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
                continue;
            };
            let Some(rest) = stat.rsplit_once(')').map(|(_, rest)| rest) else {
                continue;
            };
            if let Some(ppid) = rest
                .split_whitespace()
                .nth(1)
                .and_then(|p| p.parse::<u32>().ok())
            {
                parent_of.insert(pid, ppid);
                comm_of.insert(
                    pid,
                    std::fs::read_to_string(entry.path().join("comm")).unwrap_or_default(),
                );
            }
        }
        parent_of
            .keys()
            .copied()
            .filter(|pid| comm_of[pid].starts_with("maos-wasm-runn"))
            .filter(|pid| {
                let mut at = *pid;
                while let Some(&up) = parent_of.get(&at) {
                    if up == root {
                        return true;
                    }
                    at = up;
                }
                false
            })
            .collect()
    }

    fn signal_pids(pids: &[u32], signal: &str) {
        for pid in pids {
            let _ = Command::new("kill")
                .args([signal, &pid.to_string()])
                .status();
        }
    }

    /// `maosctl ask`, expecting acceptance; the printed task id.
    fn ask(&self, args: &[&str]) -> String {
        let mut full = vec!["ask", ID];
        full.extend_from_slice(args);
        let out = self.ctl(&full);
        assert!(
            out.status.success(),
            "ask {args:?}: {}\n{}",
            text(&out),
            self.stderr()
        );
        let id = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        assert_eq!(id.len(), 26, "a ULID task id: {id:?}");
        id
    }

    /// `maosctl ask` started and not waited for: two of them can then race on one key.
    fn ask_start(&self, args: &[&str]) -> Child {
        let mut full = vec!["ask", ID];
        full.extend_from_slice(args);
        self.command(&sibling("maosctl"))
            .args(full)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn maosctl ask")
    }

    fn show(&self, id: &str) -> (Option<i32>, serde_json::Value) {
        let out = self.ctl(&["task", "show", id]);
        let printed = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (
            out.status.code(),
            serde_json::from_str(&printed).unwrap_or(serde_json::Value::Null),
        )
    }

    /// The first `task show` of `id` that is not queued or running; the test's warm-up needs it.
    fn finished(&self, id: &str) -> serde_json::Value {
        let until = Instant::now() + WAIT;
        loop {
            let (code, json) = self.show(id);
            if code == Some(0) && !matches!(json["state"].as_str(), Some("queued" | "running")) {
                return json;
            }
            assert!(Instant::now() < until, "task {id} never ended: {json}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn journal(&self) -> Connection {
        let path = self.scratch.0.join("home/.maos/audit/transparency.sqlite");
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .expect("the audit store opens read-only");
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        conn
    }

    /// Task ids that have an accept row `task.<id>:accepted` (the door's key rows are `task.key.*`).
    fn accepted_ids(&self) -> BTreeSet<String> {
        let conn = self.journal();
        let mut stmt = conn
            .prepare(
                "SELECT intent FROM transparency_log \
                 WHERE intent LIKE 'task.%:accepted' AND intent NOT LIKE 'task.key.%'",
            )
            .unwrap();
        let intents: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        intents
            .iter()
            .filter_map(|i| i.strip_prefix("task.")?.strip_suffix(":accepted"))
            .filter(|id| id.len() == 26)
            .map(str::to_owned)
            .collect()
    }

    /// `TaskAssign` rows whose frame id is the task id.
    fn task_assigns(&self, id: &str) -> i64 {
        let bytes = ulid::Ulid::from_string(id).unwrap().to_bytes();
        self.journal()
            .query_row(
                "SELECT COUNT(*) FROM transparency_log WHERE frame_id = ?1 AND kind = 0",
                [&bytes[..]],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// Reply rows under `maos.task-reply/<hex of the task id>`.
    fn reply_rows(&self, id: &str) -> i64 {
        let bytes = ulid::Ulid::from_string(id).unwrap().to_bytes();
        self.journal()
            .query_row(
                "SELECT COUNT(*) FROM transparency_log WHERE correlation_id = ?1 AND kind = 1",
                [format!("maos.task-reply/{}", hex::encode(bytes))],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// Whether the kill event is readable in the log now.
    fn seen(&self, trigger: Trigger, watch: &[String], ignore: &BTreeSet<String>) -> bool {
        match trigger {
            Trigger::AcceptRow => self
                .accepted_ids()
                .iter()
                .any(|id| !ignore.contains(id) && (watch.is_empty() || watch.contains(id))),
            Trigger::AssignmentRow => watch.iter().any(|id| self.task_assigns(id) > 0),
            Trigger::ReplyRow => watch.iter().any(|id| self.reply_rows(id) > 0),
        }
    }

    /// SIGKILL the Host (and its Spirit sessions) the moment `trigger` is readable in the log.
    fn kill_at(
        &mut self,
        trigger: Trigger,
        watch: &[String],
        ignore: &BTreeSet<String>,
    ) -> Result<(), KillError> {
        let runners = self.runners();
        let mut child = self.child.take().expect("a running host");
        let killed = kill_when(&mut child, WAIT, || self.seen(trigger, watch, ignore));
        Host::signal_pids(&runners, "-KILL");
        killed.map(|_| ())
    }

    /// The log rows that exist for `ids` now, for the record.
    fn rows_for(&self, ids: &[String]) -> Vec<String> {
        let accepted = self.accepted_ids();
        let mut rows = Vec::new();
        for id in ids {
            if accepted.contains(id) {
                rows.push(format!("accept_row:{id}"));
            }
            if self.task_assigns(id) > 0 {
                rows.push(format!("assignment_row:{id}"));
            }
            if self.reply_rows(id) > 0 {
                rows.push(format!("reply_row:{id}"));
            }
        }
        rows
    }

    /// What `task show` says of `id` after the restart, as a result record. An outcome is recorded as the
    /// Host states it, `interrupted` included: the evaluator, not the harness, judges the vocabulary.
    fn read_task(&self, id: &str, acknowledged: bool) -> TaskResult {
        let until = Instant::now() + SETTLE;
        let (state, reason) = loop {
            let (code, json) = self.show(id);
            let state = if code == Some(0) {
                json["state"].as_str().unwrap_or("unreadable").to_owned()
            } else {
                format!("unreadable:{code:?}")
            };
            if !matches!(state.as_str(), "queued" | "running") || Instant::now() >= until {
                break (state, json["reason"].as_str().map(str::to_owned));
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let outcome = match state.as_str() {
            "completed" | "halted" | "orphaned" | "interrupted" => Some(state.clone()),
            "failed" => Some(format!(
                "failed:{}",
                reason.as_deref().unwrap_or("unspecified")
            )),
            _ => None,
        };
        let assigns = self.task_assigns(id);
        TaskResult {
            id: id.to_owned(),
            acknowledged,
            last_state: Some(state),
            outcomes: outcome.into_iter().collect(),
            // On this revision the attempt is the task: its id is the TaskAssign frame id.
            deliveries: if assigns > 0 {
                BTreeMap::from([(id.to_owned(), assigns as u32)])
            } else {
                BTreeMap::new()
            },
            effect_observations: None,
        }
    }

    /// The ledger as the log shows it now: with the Host dead this is the read at the kill.
    fn ledger_entries(
        &self,
        labels: &BTreeMap<String, String>,
        preparation: &BTreeSet<String>,
    ) -> Vec<LedgerEntry> {
        self.accepted_ids()
            .into_iter()
            .filter(|id| !preparation.contains(id))
            .map(|id| {
                let label = labels.get(&id).cloned().unwrap_or_else(|| "?".to_owned());
                LedgerEntry { id, label }
            })
            .collect()
    }

    /// The ledger and task records of the case after the restart. The ledger is every accept row in the
    /// log that is not a preparation task; an id the harness cannot label gets the label `?`.
    fn gather(
        &self,
        labels: &BTreeMap<String, String>,
        acknowledged: &BTreeSet<String>,
        preparation: &BTreeSet<String>,
    ) -> (Vec<LedgerEntry>, Vec<TaskResult>) {
        let mut ledger_ids: BTreeSet<String> = self.accepted_ids();
        for id in preparation {
            ledger_ids.remove(id);
        }
        let ledger: Vec<LedgerEntry> = ledger_ids
            .iter()
            .map(|id| LedgerEntry {
                id: id.clone(),
                label: labels.get(id).cloned().unwrap_or_else(|| "?".to_owned()),
            })
            .collect();
        let mut read: BTreeSet<&String> = ledger_ids.iter().collect();
        read.extend(acknowledged.iter());
        let ids: Vec<String> = read.into_iter().cloned().collect();
        // Read once, wait, read again: a task that is run late shows in the second read, so "never re-run"
        // is only ever claimed for what the second read shows.
        let _first: Vec<TaskResult> = ids
            .iter()
            .map(|id| self.read_task(id, acknowledged.contains(id)))
            .collect();
        std::thread::sleep(LATE_READ);
        let tasks = ids
            .iter()
            .map(|id| self.read_task(id, acknowledged.contains(id)))
            .collect();
        (ledger, tasks)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("--- maos serve stderr ---\n{}", self.stderr());
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

// ---- the cases ----

/// A case that could not run on this revision: no data, status `not_reachable`.
fn not_reachable(entry: &Entry) -> CaseResult {
    CaseResult {
        id: entry.id.clone(),
        status: Status::NotReachable,
        trigger: None,
        preparation_ids: Vec::new(),
        ledger: Vec::new(),
        ledger_at_kill: None,
        evidence: Vec::new(),
        tasks: Vec::new(),
        observed: Vec::new(),
        not_measured: Vec::new(),
        rows_at_kill: Vec::new(),
        note: entry.today.reason.clone(),
    }
}

/// Split the entry's required observations into measured-and-held, and not measured. An observation the
/// harness measured and found false is in neither list, so the evaluator reports it missing.
fn judge(entry: &Entry, measure: impl Fn(&str) -> Option<bool>) -> (Vec<String>, Vec<String>) {
    let mut observed = Vec::new();
    let mut not_measured = Vec::new();
    for name in &entry.observations {
        match measure(name) {
            Some(true) => observed.push(name.clone()),
            Some(false) => {}
            None => not_measured.push(name.clone()),
        }
    }
    (observed, not_measured)
}

struct Run {
    /// The ledger read while the Host was dead, before the restart.
    ledger_at_kill: Vec<LedgerEntry>,
    /// Where the kill landed, or why it did not.
    killed: Result<(), KillError>,
    rows_at_kill: Vec<String>,
    ledger: Vec<LedgerEntry>,
    tasks: Vec<TaskResult>,
}

fn finish(
    entry: &Entry,
    run: Run,
    preparation: BTreeSet<String>,
    measure: impl Fn(&Run, &str) -> Option<bool>,
) -> CaseResult {
    let trigger = entry.today.trigger.map(|t| t.as_str().to_owned());
    let (status, note) = match &run.killed {
        Ok(()) => (Status::Reached, entry.today.stands_in.clone()),
        Err(e) => (
            Status::NotReached,
            Some(format!("the kill event never came: {e}")),
        ),
    };
    let (observed, not_measured) = if status == Status::Reached {
        judge(entry, |name| measure(&run, name))
    } else {
        (Vec::new(), Vec::new())
    };
    CaseResult {
        id: entry.id.clone(),
        status,
        trigger,
        preparation_ids: preparation.into_iter().collect(),
        ledger: run.ledger,
        ledger_at_kill: Some(run.ledger_at_kill),
        evidence: Vec::new(),
        tasks: run.tasks,
        observed,
        not_measured,
        rows_at_kill: run.rows_at_kill,
        note,
    }
}

fn labels_of(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(id, label)| ((*id).to_owned(), (*label).to_owned()))
        .collect()
}

/// A terminal outcome is one the epic's vocabulary has: `interrupted` is how today's Host reads a task it lost
/// track of, and the epic says it is never stored and never shown, so it is not terminal here.
fn is_terminal(task: &TaskResult) -> bool {
    task.outcomes.iter().any(|o| o != "interrupted")
}

fn terminal_outcome(run: &Run, id: &str) -> bool {
    run.tasks.iter().any(|t| t.id == id && is_terminal(t))
}

/// K07: the client holds the acknowledgement; kill as soon as the accept row is readable.
fn k07(entry: &Entry) -> CaseResult {
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot();
    let id = host.ask(&["k07"]);
    let none = BTreeSet::new();
    let killed = host.kill_at(Trigger::AcceptRow, &[id.clone()], &none);
    let rows_at_kill = host.rows_for(&[id.clone()]);
    let ledger_at_kill = host.ledger_entries(&labels_of(&[(id.as_str(), "t1")]), &none);
    host.boot();
    let acked = BTreeSet::from([id.clone()]);
    let (ledger, tasks) = host.gather(&labels_of(&[(id.as_str(), "t1")]), &acked, &none);
    host.stop("-TERM");
    let run = Run {
        ledger_at_kill,
        killed,
        rows_at_kill,
        ledger,
        tasks,
    };
    finish(entry, run, none, |run, name| match name {
        "terminal_state_visible_on_get_after_restart" => Some(terminal_outcome(run, &id)),
        _ => None,
    })
}

/// K11, installed Spirit: the runner is frozen once the session is warm, a task is asked, and the Host is
/// killed as soon as its `TaskAssign` row is readable: a turn is running and unanswered.
fn k11_installed(entry: &Entry) -> CaseResult {
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot();
    let warm = host.ask(&["warm the session"]);
    let done = host.finished(&warm);
    assert_eq!(
        done["state"], "completed",
        "the warm-up task must complete: {done}"
    );
    let runners = host.runners();
    assert!(!runners.is_empty(), "no runner under the Host");
    Host::signal_pids(&runners, "-STOP");
    let id = host.ask(&["recalls 300000"]);
    let preparation = BTreeSet::from([warm]);
    let killed = host.kill_at(Trigger::AssignmentRow, &[id.clone()], &preparation);
    let rows_at_kill = host.rows_for(&[id.clone()]);
    let ledger_at_kill = host.ledger_entries(&labels_of(&[(id.as_str(), "t1")]), &preparation);
    host.boot();
    let acked = BTreeSet::from([id.clone()]);
    let (ledger, tasks) = host.gather(&labels_of(&[(id.as_str(), "t1")]), &acked, &preparation);
    host.stop("-TERM");
    let run = Run {
        ledger_at_kill,
        killed,
        rows_at_kill,
        ledger,
        tasks,
    };
    finish(entry, run, preparation, |run, name| match name {
        // On this revision the attempt is the task: one TaskAssign row per id is "no redelivery".
        "no_redelivery_after_restart" => Some(
            run.tasks
                .iter()
                .all(|t| t.deliveries.values().sum::<u32>() <= 1),
        ),
        _ => None,
    })
}

/// K12, unsafe class: kill as soon as the reply row of the task is readable.
fn k12_unsafe(entry: &Entry) -> CaseResult {
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot();
    let id = host.ask(&["k12"]);
    let none = BTreeSet::new();
    let killed = host.kill_at(Trigger::ReplyRow, &[id.clone()], &none);
    let rows_at_kill = host.rows_for(&[id.clone()]);
    let ledger_at_kill = host.ledger_entries(&labels_of(&[(id.as_str(), "t1")]), &none);
    host.boot();
    let acked = BTreeSet::from([id.clone()]);
    let (ledger, tasks) = host.gather(&labels_of(&[(id.as_str(), "t1")]), &acked, &none);
    host.stop("-TERM");
    let run = Run {
        ledger_at_kill,
        killed,
        rows_at_kill,
        ledger,
        tasks,
    };
    // Whether a caller saw an answer before the commit needs a watching caller this harness does not have.
    finish(entry, run, none, |_, _| None)
}

/// K20: two identical keyed asks race; kill at the first accept row; retry the key once after the restart.
fn k20(entry: &Entry) -> CaseResult {
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot();
    let args = ["k20", "--key", "k20"];
    let first = host.ask_start(&args);
    let second = host.ask_start(&args);
    let none = BTreeSet::new();
    let killed = host.kill_at(Trigger::AcceptRow, &[], &none);
    let rows_at_kill = host.rows_for(&host.accepted_ids().into_iter().collect::<Vec<_>>());
    let ledger_at_kill = host.ledger_entries(&BTreeMap::new(), &none);
    let mut printed: Vec<String> = Vec::new();
    // What each racing ask was told, so the record shows whether the second one arrived at all.
    let mut asks_note = Vec::new();
    for (n, child) in [first, second].into_iter().enumerate() {
        match child.wait_with_output() {
            Ok(out) => {
                let id = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                asks_note.push(format!(
                    "ask {}: {}",
                    n + 1,
                    text(&out).replace('\n', " | ")
                ));
                if out.status.success() && id.len() == 26 {
                    printed.push(id);
                }
            }
            Err(e) => asks_note.push(format!("ask {}: {e}", n + 1)),
        }
    }
    host.boot();
    let retry = host.ctl(&["ask", ID, "k20", "--key", "k20"]);
    let retried = String::from_utf8_lossy(&retry.stdout).trim().to_owned();
    let retry_note = format!(
        "retry under the key after the restart: {}",
        text(&retry).replace('\n', " | ")
    );
    if retry.status.success() && retried.len() == 26 {
        printed.push(retried);
    }
    // Every id a caller was given for the key is that key's task; any other id in the ledger is `?`.
    let acked: BTreeSet<String> = printed.iter().cloned().collect();
    let labels: BTreeMap<String, String> = acked
        .iter()
        .map(|id| (id.clone(), "t1".to_owned()))
        .collect();
    let (ledger, tasks) = host.gather(&labels, &acked, &none);
    host.stop("-TERM");
    let run = Run {
        ledger_at_kill,
        killed,
        rows_at_kill,
        ledger,
        tasks,
    };
    let mut result = finish(entry, run, none, |run, name| match name {
        "both_callers_same_task_id" => Some(!acked.is_empty() && acked.len() == 1),
        "one_task_per_scoped_key" => {
            Some(run.ledger.iter().filter(|e| e.label == "t1").count() == 1)
        }
        _ => None,
    });
    result.note = Some(format!(
        "{} {} {retry_note}",
        result.note.unwrap_or_default(),
        asks_note.join(" ")
    ));
    result
}

/// The K22 control: the same kill, then a restart with the SAME cast. It separates "the task is lost because
/// its Spirit left the cast" from "this Host never answers `task show` for such a task".
fn k22_control() -> String {
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot();
    let id = host.ask(&["k22 control"]);
    let none = BTreeSet::new();
    let killed = host.kill_at(Trigger::AcceptRow, &[id.clone()], &none);
    host.boot();
    let shown = host.ctl(&["task", "show", &id]);
    host.stop("-TERM");
    format!(
        "control, same cast after the restart (kill {}): {}",
        if killed.is_ok() {
            "landed"
        } else {
            "did not land"
        },
        text(&shown).replace('\n', " | ")
    )
}

/// K22, native only: kill at the accept row of a task for the installed Spirit, then restart a cast that
/// holds only the native Spirit, so the task's target is gone.
fn k22_native_only(entry: &Entry) -> CaseResult {
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot();
    let id = host.ask(&["k22"]);
    let none = BTreeSet::new();
    let killed = host.kill_at(Trigger::AcceptRow, &[id.clone()], &none);
    let rows_at_kill = host.rows_for(&[id.clone()]);
    let ledger_at_kill = host.ledger_entries(&labels_of(&[(id.as_str(), "t1")]), &none);
    host.set_cast(Cast {
        installed: false,
        native: true,
    });
    host.boot();
    let acked = BTreeSet::from([id.clone()]);
    let (ledger, tasks) = host.gather(&labels_of(&[(id.as_str(), "t1")]), &acked, &none);
    let shown = host.ctl(&["task", "show", &id]);
    host.stop("-TERM");
    let run = Run {
        ledger_at_kill,
        killed,
        rows_at_kill,
        ledger,
        tasks,
    };
    let mut result = finish(entry, run, none, |run, name| match name {
        "no_task_left_non_terminal" => Some(run.tasks.iter().all(is_terminal)),
        _ => None,
    });
    result.note = Some(format!(
        "{} task show after the restart: {} {}",
        result.note.unwrap_or_default(),
        text(&shown).replace('\n', " | "),
        k22_control()
    ));
    result
}

/// The cases this harness implements. The fixture's `today.runs` set must equal this list.
const IMPLEMENTED: [&str; 5] = [
    "K07",
    "K11/installed_unknown",
    "K12/unsafe_class",
    "K20",
    "K22/native_only",
];

fn commit_of_tree() -> String {
    Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_else(|| "unknown".to_owned())
}

#[test]
#[ignore = "measurement run: boots several real Hosts; see docs/testing/e43-task-crash-baseline.md"]
fn record_the_task_crash_baseline() {
    let fixture = Fixture::load(&root().join("crates/maos-eval/fixtures/task-crash-v1"))
        .expect("the frozen task-crash fixture loads");
    let runnable: BTreeSet<&str> = fixture
        .cases
        .entries
        .iter()
        .filter(|e| e.today.runs)
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(
        runnable,
        IMPLEMENTED.iter().copied().collect::<BTreeSet<_>>(),
        "the fixture's cases that run today and the cases this harness implements must be the same set"
    );

    let mut cases = Vec::new();
    for entry in &fixture.cases.entries {
        let case = match entry.id.as_str() {
            "K07" => k07(entry),
            "K11/installed_unknown" => k11_installed(entry),
            "K12/unsafe_class" => k12_unsafe(entry),
            "K20" => k20(entry),
            "K22/native_only" => k22_native_only(entry),
            _ => not_reachable(entry),
        };
        eprintln!(
            "{}: {:?}, ledger {:?}",
            case.id,
            case.status,
            case.ledger.iter().map(|l| &l.id).collect::<Vec<_>>()
        );
        cases.push(case);
    }
    let results = Results {
        schema: RESULTS_SCHEMA.to_owned(),
        revision: fixture.revision.clone(),
        host: HostInfo {
            commit: commit_of_tree(),
            build: "shipped".to_owned(),
            ledger_source: "transparency_log_accept_rows".to_owned(),
            delivery_count_source: "task_assign_rows".to_owned(),
        },
        cases,
    };
    let out = std::env::var_os("MAOS_TASK_CRASH_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("task-crash-baseline.json")
        });
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    std::fs::write(&out, serde_json::to_vec_pretty(&results).unwrap()).unwrap();
    eprintln!("result file: {}", out.display());

    // The harness's own integrity: every case it ran reached its kill event. What the Host then did is
    // recorded, never asserted.
    for case in &results.cases {
        let ran = IMPLEMENTED.contains(&case.id.as_str());
        let want = if ran {
            Status::Reached
        } else {
            Status::NotReachable
        };
        assert_eq!(case.status, want, "{}: {:?}", case.id, case.note);
    }
}
