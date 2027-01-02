//! The real `maos serve` Host of the task-crash suites: installed once, booted, killed and read back through the
//! operator tools. Shared by the baseline measurement (`task_crash_baseline_43_0.rs`) and the graded run
//! (`task_crash/`), which differ only in what they arm and what they read. The module that includes this file
//! must also hold `support` (`tests/harness/registry_20_1.rs`) at its crate root.
#![allow(dead_code)]

use rusqlite::{Connection, OpenFlags};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::support;
use crate::support::{publish_artifact, root, sibling, InProcessServer, Scratch};
use maos_eval::task_crash::fixture::Trigger;
use maos_eval::task_crash::kill::{kill_when, KillError};
use maos_eval::task_crash::results::{LedgerEntry, TaskResult};

pub(crate) const PROBE: &str = "recall_probe.wasm";
pub(crate) const ID: &str = "probe-d";
pub(crate) const WAIT: Duration = Duration::from_secs(90);
/// How long a task read after a restart may stay queued or running before it is recorded as it stands.
pub(crate) const SETTLE: Duration = Duration::from_secs(60);
/// The wait between the first read of a task after the restart and the read the result records.
pub(crate) const LATE_READ: Duration = Duration::from_secs(10);

pub(crate) fn manifest(id: &str) -> String {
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

pub(crate) fn text(output: &Output) -> String {
    format!(
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Which Spirits the Host's cast holds: the installed probe, the native `nash`, or both.
#[derive(Clone, Copy)]
pub(crate) struct Cast {
    pub(crate) installed: bool,
    pub(crate) native: bool,
}

/// The signal masks of `pid` and, per thread, its name, state and kernel wait channel; empty without `/proc`.
fn thread_states(pid: u32) -> String {
    let read = |path: String| std::fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = read(format!("/proc/{pid}/status"))
        .lines()
        .filter(|line| line.starts_with("Sig") || line.starts_with("ShdPnd"))
        .map(str::to_owned)
        .collect();
    if let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) {
        for task in tasks.flatten() {
            let tid = task.file_name().to_string_lossy().into_owned();
            let at = format!("/proc/{pid}/task/{tid}");
            let stat = read(format!("{at}/stat"));
            let state = stat
                .rsplit_once(") ")
                .and_then(|(_, rest)| rest.split(' ').next())
                .unwrap_or("?");
            lines.push(format!(
                "thread {tid} {} {state} wchan={}",
                read(format!("{at}/comm")).trim_end(),
                read(format!("{at}/wchan")),
            ));
        }
    }
    lines.join("\n")
}

pub(crate) fn cast_text(pins: &std::path::Path, cast: Cast) -> String {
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
pub(crate) struct Host {
    pub(crate) scratch: Scratch,
    pub(crate) _server: InProcessServer,
    pub(crate) config: PathBuf,
    pub(crate) pins: PathBuf,
    pub(crate) child: Option<Child>,
    pub(crate) cast: Cast,
}

impl Host {
    pub(crate) fn new(cast: Cast) -> Self {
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

    pub(crate) fn command(&self, program: &std::path::Path) -> Command {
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
            .env_remove("MAOS_CRASH_POINT")
            .current_dir(root());
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("MAOS_SSO_") {
                command.env_remove(&name);
            }
        }
        command
    }

    /// Replace the cast the next `boot` serves (the previous run's tasks stay in the log).
    pub(crate) fn set_cast(&mut self, cast: Cast) {
        std::fs::write(&self.config, cast_text(&self.pins, cast)).unwrap();
        self.cast = cast;
    }

    pub(crate) fn boot(&mut self) {
        self.boot_armed(None, true);
    }

    /// Start `maos serve`. With `point` the Host is armed to stop (kill point) or fail (fault point) there; its
    /// standard output is appended to `serve.stdout` for the whole life of the scratch home, so the announce
    /// line and the delivery lines of every Host life are in one file. `ready` waits for the cast to run.
    pub(crate) fn boot_armed(&mut self, point: Option<&str>, ready: bool) {
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.scratch.0.join("serve.stderr"))
            .unwrap();
        let out = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.stdout_path())
            .unwrap();
        let mut command = self.command(std::path::Path::new(env!("CARGO_BIN_EXE_maos")));
        command
            .args(["serve", "--config"])
            .arg(&self.config)
            .env(
                "MAOS_REPLAY_CASSETTE",
                root().join("crates/maos-journey-test/cassettes/j-butler/on-idle-halt.json"),
            )
            .stdout(Stdio::from(out))
            .stderr(log);
        if let Some(point) = point {
            command.env("MAOS_CRASH_POINT", point);
        }
        self.child = Some(command.spawn().expect("spawn maos serve"));
        if ready {
            self.await_running();
        }
    }

    pub(crate) fn stdout_path(&self) -> PathBuf {
        self.scratch.0.join("serve.stdout")
    }

    /// Everything the Host printed on standard output, every life of it.
    pub(crate) fn stdout_text(&self) -> String {
        std::fs::read_to_string(self.stdout_path()).unwrap_or_default()
    }

    /// Whether the Host has printed the announce line of `point`.
    pub(crate) fn announced(&self, point: &str) -> bool {
        let wanted = maos_eval::task_crash::kill::announce(point);
        self.stdout_text()
            .lines()
            .any(|line| line.trim_end() == wanted)
    }

    /// Wait for the announce line of `point`. A fault point is waited for and the Host is left running.
    pub(crate) fn wait_announce(&self, point: &str, timeout: Duration) -> bool {
        let until = Instant::now() + timeout;
        while Instant::now() < until {
            if self.announced(point) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// The ids a delivery of task `task_id` may carry as its frame id: the ids of its attempts in the task store
    /// (each dispatch has its own id, story 43.5), and the task id itself for a task an older binary dispatched.
    /// Read-only, safe on a dead Host and on a live one.
    pub(crate) fn delivery_ids(&self, task_id: &str) -> Vec<String> {
        let mut ids = vec![task_id.to_owned()];
        let path = self.store_dir().join("task-store.sqlite3");
        if path.exists() {
            let conn = Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .expect("the task store opens read-only");
            conn.busy_timeout(Duration::from_secs(5)).unwrap();
            let mut stmt = conn
                .prepare("SELECT attempt_id FROM attempt WHERE task_id = ?1 ORDER BY n")
                .unwrap();
            let attempts: Vec<String> = stmt
                .query_map([task_id], |row| row.get::<_, String>(0))
                .unwrap()
                .filter_map(Result::ok)
                .collect();
            ids.extend(attempts);
        }
        ids
    }

    /// Deliveries of task `id` counted at the receiving end of the Host's delivery: the `task-delivery <id>`
    /// lines the session loop prints when it takes the frame for the runner, over every life of the Host and
    /// every attempt of the task.
    pub(crate) fn runner_deliveries(&self, id: &str) -> u32 {
        let wanted: Vec<String> = self
            .delivery_ids(id)
            .iter()
            .map(|delivery| format!("task-delivery {delivery}"))
            .collect();
        self.stdout_text()
            .lines()
            .filter(|line| wanted.iter().any(|want| line.trim_end() == want))
            .count() as u32
    }

    /// Deliveries per attempt id, counted at the runner (see [`Self::runner_deliveries`]); an id with none is absent.
    pub(crate) fn runner_deliveries_by_attempt(&self, task_id: &str) -> BTreeMap<String, u32> {
        let stdout = self.stdout_text();
        self.delivery_ids(task_id)
            .into_iter()
            .filter_map(|delivery| {
                let wanted = format!("task-delivery {delivery}");
                let count = stdout
                    .lines()
                    .filter(|line| line.trim_end() == wanted)
                    .count() as u32;
                (count > 0).then_some((delivery, count))
            })
            .collect()
    }

    /// The task store's directory in this home.
    pub(crate) fn store_dir(&self) -> PathBuf {
        self.scratch.0.join("home/.maos/tasks")
    }

    /// The ids in the task store's ledger, read from its file; empty when there is no store file. Safe on a dead
    /// Host (the read at the kill) and on a live one.
    pub(crate) fn store_ledger(&self) -> BTreeSet<String> {
        let path = self.store_dir().join("task-store.sqlite3");
        if !path.exists() {
            return BTreeSet::new();
        }
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .expect("the task store opens read-only");
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        let mut stmt = conn.prepare("SELECT task_id FROM ledger").unwrap();
        let ids: BTreeSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        ids
    }

    /// SIGKILL the Host (and its Spirit sessions) once it has printed the announce line of kill point `point`.
    pub(crate) fn kill_at_point(&mut self, point: &str) -> Result<(), KillError> {
        let runners = self.runners();
        let mut child = self.child.take().expect("a running host");
        let killed = kill_when(&mut child, WAIT, || self.announced(point));
        Host::signal_pids(&runners, "-KILL");
        killed.map(|_| ())
    }

    pub(crate) fn stderr(&self) -> String {
        std::fs::read_to_string(self.scratch.0.join("serve.stderr")).unwrap_or_default()
    }

    pub(crate) fn ctl(&self, args: &[&str]) -> Output {
        self.command(&sibling("maosctl"))
            .args(args)
            .output()
            .unwrap()
    }

    pub(crate) fn agents(&self) -> Vec<String> {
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

    pub(crate) fn await_running(&mut self) {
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

    /// Wait for a Host that refuses to start to exit; its exit code, or `None` when it is still running after the
    /// wait (it is then killed).
    pub(crate) fn wait_exit(&mut self) -> Option<i32> {
        let mut child = self.child.take()?;
        let until = Instant::now() + WAIT;
        loop {
            if let Ok(Some(status)) = child.try_wait() {
                return status.code();
            }
            if Instant::now() >= until {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Send `signal` and wait for the Host to exit. A Host still running after [`WAIT`] is killed and reported with
    /// what its threads were doing, so a shutdown hang fails its case instead of running into the CI job limit.
    pub(crate) fn stop(&mut self, signal: &str) {
        let mut child = self.child.take().expect("a running host");
        Command::new("kill")
            .args([signal, &child.id().to_string()])
            .status()
            .unwrap();
        let until = Instant::now() + WAIT;
        while child.try_wait().expect("the host's status").is_none() {
            if Instant::now() >= until {
                let threads = thread_states(child.id());
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "maos serve did not exit within {WAIT:?} of {signal}\n{threads}\n{}",
                    self.stderr()
                );
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The host's descendant `maos-wasm-runner` processes (the Spirit sessions).
    pub(crate) fn runners(&self) -> Vec<u32> {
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

    pub(crate) fn signal_pids(pids: &[u32], signal: &str) {
        for pid in pids {
            let _ = Command::new("kill")
                .args([signal, &pid.to_string()])
                .status();
        }
    }

    /// Wait until `spirit` is listed `Running` (the native Spirit may come after the ones the boot waits for).
    pub(crate) fn wait_directable(&self, spirit: &str) -> bool {
        let want = format!("{spirit}\tRunning");
        let until = Instant::now() + WAIT;
        while !self.agents().contains(&want) {
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // Registration for directed tasks follows the start.
        std::thread::sleep(Duration::from_secs(1));
        true
    }

    /// `maosctl ask`, repeated while the target is still coming up: the native Spirit is loaded and registered after
    /// the installed ones the boot waits for, and a refused ask mints nothing.
    pub(crate) fn ask_when_directable(&self, args: &[&str]) -> Output {
        let mut full = vec!["ask"];
        full.extend_from_slice(args);
        let until = Instant::now() + WAIT;
        loop {
            let out = self.ctl(&full);
            let said = String::from_utf8_lossy(&out.stderr);
            let coming_up = !out.status.success()
                && [
                    "spirit_not_loaded",
                    "spirit_not_running",
                    "spirit_not_directable",
                ]
                .iter()
                .any(|code| said.contains(code));
            if !coming_up || Instant::now() >= until {
                return out;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// `maosctl ask`, expecting acceptance; the printed task id.
    pub(crate) fn ask(&self, args: &[&str]) -> String {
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
    pub(crate) fn ask_start(&self, args: &[&str]) -> Child {
        let mut full = vec!["ask", ID];
        full.extend_from_slice(args);
        self.command(&sibling("maosctl"))
            .args(full)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn maosctl ask")
    }

    pub(crate) fn show(&self, id: &str) -> (Option<i32>, serde_json::Value) {
        let out = self.ctl(&["task", "show", id]);
        let printed = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (
            out.status.code(),
            serde_json::from_str(&printed).unwrap_or(serde_json::Value::Null),
        )
    }

    /// The first `task show` of `id` that is not queued or running; the test's warm-up needs it.
    pub(crate) fn finished(&self, id: &str) -> serde_json::Value {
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

    pub(crate) fn journal(&self) -> Connection {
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
    pub(crate) fn accepted_ids(&self) -> BTreeSet<String> {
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

    /// Live rows `task.<id>:accepted` in the log: the acceptance row of the task (one, once logged; none after
    /// its segment expired).
    pub(crate) fn accept_rows(&self, id: &str) -> i64 {
        self.journal()
            .query_row(
                "SELECT COUNT(*) FROM transparency_log WHERE intent = ?1",
                [format!("task.{id}:accepted")],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// The frame id the permanent claim of `(id, event_kind)` names, or `None` when there is no claim.
    pub(crate) fn claim_frame(&self, id: &str, event_kind: &str) -> Option<Vec<u8>> {
        self.journal()
            .query_row(
                "SELECT frame_id FROM transparency_log_task_events WHERE task_id = ?1 AND event_kind = ?2",
                [id, event_kind],
                |row| row.get(0),
            )
            .ok()
    }

    /// `maosctl` started and not waited for (a verb that blocks on the Host, such as a rotation that stops at a crash
    /// point).
    pub(crate) fn ctl_start(&self, args: &[&str]) -> Child {
        self.command(&sibling("maosctl"))
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn maosctl")
    }

    /// `TaskAssign` rows whose frame id is the task id (a task an older binary dispatched) or the id of one of its
    /// attempts.
    pub(crate) fn task_assigns(&self, id: &str) -> i64 {
        self.delivery_ids(id)
            .iter()
            .map(|delivery| {
                let bytes = ulid::Ulid::from_string(delivery).unwrap().to_bytes();
                self.journal()
                    .query_row(
                        "SELECT COUNT(*) FROM transparency_log WHERE frame_id = ?1 AND kind = 0",
                        [&bytes[..]],
                        |row| row.get::<_, i64>(0),
                    )
                    .unwrap()
            })
            .sum()
    }

    /// Reply rows under `maos.task-reply/<hex of the frame id>`, for the task id and every attempt id.
    pub(crate) fn reply_rows(&self, id: &str) -> i64 {
        self.delivery_ids(id)
            .iter()
            .map(|delivery| {
                let bytes = ulid::Ulid::from_string(delivery).unwrap().to_bytes();
                self.journal()
                    .query_row(
                        "SELECT COUNT(*) FROM transparency_log WHERE correlation_id = ?1 AND kind = 1",
                        [format!("maos.task-reply/{}", hex::encode(bytes))],
                        |row| row.get::<_, i64>(0),
                    )
                    .unwrap()
            })
            .sum()
    }

    /// Whether the kill event is readable in the log now.
    pub(crate) fn seen(
        &self,
        trigger: Trigger,
        watch: &[String],
        ignore: &BTreeSet<String>,
    ) -> bool {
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
    pub(crate) fn kill_at(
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
    pub(crate) fn rows_for(&self, ids: &[String]) -> Vec<String> {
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
    pub(crate) fn read_task(&self, id: &str, acknowledged: bool) -> TaskResult {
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
        TaskResult {
            id: id.to_owned(),
            acknowledged,
            last_state: Some(state),
            outcomes: outcome.into_iter().collect(),
            // Each attempt has its own id, which is its TaskAssign frame id (story 43.5); a task an older binary
            // dispatched is its own attempt.
            deliveries: self
                .delivery_ids(id)
                .into_iter()
                .filter_map(|delivery| {
                    let bytes = ulid::Ulid::from_string(&delivery).ok()?.to_bytes();
                    let rows = self
                        .journal()
                        .query_row(
                            "SELECT COUNT(*) FROM transparency_log WHERE frame_id = ?1 AND kind = 0",
                            [&bytes[..]],
                            |row| row.get::<_, i64>(0),
                        )
                        .ok()?;
                    (rows > 0).then_some((delivery, rows as u32))
                })
                .collect(),
            effect_observations: None,
            legacy_deliveries: 0,
        }
    }

    /// The ledger as the log shows it now: with the Host dead this is the read at the kill.
    pub(crate) fn ledger_entries(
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
    pub(crate) fn gather(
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
