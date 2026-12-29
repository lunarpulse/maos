//! Story 22-4 — directed task ingress against a real `maos serve` Host. A signed, installed
//! `recall_probe.wasm` component (it answers the shell request shape with `recall-probe ok`)
//! stands in the cast beside a native class; `maosctl ask` hands it tasks through the door and
//! `maosctl task show` reads them back, across SIGTERM and SIGKILL restarts. The queue bound,
//! the halt/orphan classification and the read-back rebuilds are proven in-process in
//! `task_registry_22_4.rs` (the 20-9 runner fault fixture is not wired into a serve cast).
#![cfg(all(target_os = "linux", feature = "network", feature = "wasm-host"))]
#![forbid(unsafe_code)]

#[path = "support/sso_principals_23_2.rs"]
mod sso;
#[path = "../../../tests/harness/registry_20_1.rs"]
mod support;

use rusqlite::{Connection, OpenFlags};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};
use support::{publish_artifact, root, sibling, InProcessServer, Scratch};

const PROBE: &str = "recall_probe.wasm";
const ID: &str = "probe-d";
const WAIT: Duration = Duration::from_secs(90);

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

/// A real `maos serve` Host over one installed probe, optionally beside a native class.
struct Host {
    scratch: Scratch,
    _server: InProcessServer,
    config: PathBuf,
    child: Option<Child>,
    /// The cast holds the native class `nash` beside the probe.
    native: bool,
    /// Extra environment for `maos serve` only (Story 23-2: the SSO configuration).
    serve_env: Vec<(&'static str, String)>,
    /// Story 24-1: with SSO on, the door credential every `maosctl` call carries by default (the
    /// Host's own principal) as `MAOS_OPERATOR_ASSERTION_FILE`. A call naming its own
    /// `--assertion-file` carries that one instead (the two never both reach the CLI).
    door_assertion: Option<String>,
}

impl Host {
    fn new(native: bool) -> Self {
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
        let mut cast = format!(
            "[host]\ninference_mode = 'replay'\npublisher_pins_file = '{}'\n\n[[host.spirits]]\ninstalled = '{ID}'\n",
            pins.display()
        );
        if native {
            cast.push_str(&format!(
                "\n[[host.spirits]]\nmanifest = '{}'\n",
                root().join("spirits/nash/manifest.toml").display()
            ));
        }
        let config = scratch.0.join("host.toml");
        std::fs::write(&config, cast).unwrap();
        Self {
            scratch,
            _server: server,
            config,
            child: None,
            native,
            serve_env: Vec::new(),
            door_assertion: None,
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
            // Story 23-2 hygiene: no ambient SSO configuration and no ambient audit key.
            .env_remove("MAOS_AUDIT_KEY")
            .current_dir(root());
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("MAOS_SSO_") {
                command.env_remove(&name);
            }
        }
        command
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
            .envs(
                self.serve_env
                    .iter()
                    .map(|(name, value)| (*name, value.as_str())),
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
        let mut command = self.command(&sibling("maosctl"));
        if let Some(file) = &self.door_assertion {
            if !args.contains(&"--assertion-file") {
                command.env("MAOS_OPERATOR_ASSERTION_FILE", file);
            }
        }
        command.args(args).output().unwrap()
    }

    fn agents(&self) -> Vec<String> {
        let out = self.ctl(&["agents"]);
        if !out.status.success() {
            return Vec::new();
        }
        // Story 22-5 widened the line to `id pid state ...`; the read-back here is id and state.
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

    /// The whole cast Running: the probe and, when the cast has one, `nash`. The cast is
    /// admitted in order, so a probe Running does not mean `nash` is even registered yet.
    fn await_running(&mut self) {
        let until = Instant::now() + WAIT;
        let mut want = vec![format!("{ID}\tRunning")];
        if self.native {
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
                "{ID} never reached Running\n{}",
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
        let mut parent_of = std::collections::HashMap::new();
        let mut comm_of = std::collections::HashMap::new();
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
            // `pid (comm) state ppid ...`: the comm may hold spaces, so split after the last `)`.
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
        assert!(ulid::Ulid::from_string(&id).is_ok(), "{id:?}");
        id
    }

    fn show(&self, id: &str) -> (Option<i32>, String, serde_json::Value) {
        self.show_as(id, None)
    }

    /// `maosctl task show` as the actor of the assertion file `as_actor` (a task is readable
    /// only by the operator that accepted it, Story 24-1), or as the Host's own principal.
    fn show_as(
        &self,
        id: &str,
        as_actor: Option<&str>,
    ) -> (Option<i32>, String, serde_json::Value) {
        let out = match as_actor {
            Some(file) => self
                .command(&sibling("maosctl"))
                .env("MAOS_OPERATOR_ASSERTION_FILE", file)
                .args(["task", "show", id])
                .output()
                .unwrap(),
            None => self.ctl(&["task", "show", id]),
        };
        let printed = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        let json = serde_json::from_str(&printed).unwrap_or(serde_json::Value::Null);
        (out.status.code(), printed, json)
    }

    /// The first `task show` of `id` whose state is not queued/running.
    fn finished(&self, id: &str) -> (String, serde_json::Value) {
        self.finished_as(id, None)
    }

    fn finished_as(&self, id: &str, as_actor: Option<&str>) -> (String, serde_json::Value) {
        let until = Instant::now() + WAIT;
        loop {
            let (code, printed, json) = self.show_as(id, as_actor);
            if code == Some(0) && !matches!(json["state"].as_str(), Some("queued" | "running")) {
                return (printed, json);
            }
            assert!(Instant::now() < until, "task {id} never ended: {printed}");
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

    fn count(&self, sql: &str, params: impl rusqlite::Params) -> i64 {
        self.journal()
            .query_row(sql, params, |row| row.get(0))
            .unwrap()
    }

    /// The id of the first attempt of task `id`: the `TaskAssign` frame id and the reply's correlation (story 43.5).
    fn first_attempt(&self, id: &str) -> String {
        let store = Connection::open_with_flags(
            self.scratch.0.join("home/.maos/tasks/task-store.sqlite3"),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .expect("the task store opens read-only");
        store.busy_timeout(Duration::from_secs(5)).unwrap();
        store
            .query_row(
                "SELECT attempt_id FROM attempt WHERE task_id = ?1 ORDER BY n LIMIT 1",
                [id],
                |row| row.get(0),
            )
            .expect("the task has an attempt")
    }

    /// `TaskAssign` rows whose frame id is the id of an attempt of task `id` (story 43.5: each dispatch has its own
    /// id, which the task store holds). Zero while no attempt has begun.
    fn task_assigns(&self, id: &str) -> i64 {
        let path = self.scratch.0.join("home/.maos/tasks/task-store.sqlite3");
        if !path.exists() {
            return 0;
        }
        let store = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .expect("the task store opens read-only");
        store.busy_timeout(Duration::from_secs(5)).unwrap();
        let mut statement = store
            .prepare("SELECT attempt_id FROM attempt WHERE task_id = ?1")
            .unwrap();
        let attempts: Vec<String> = statement
            .query_map([id], |row| row.get::<_, String>(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        attempts
            .iter()
            .map(|attempt| {
                let bytes = ulid::Ulid::from_string(attempt).unwrap().to_bytes();
                self.count(
                    "SELECT COUNT(*) FROM transparency_log WHERE frame_id = ?1 AND kind = 0",
                    [&bytes[..]],
                )
            })
            .sum()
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

#[test]
fn ask_returns_a_task_id_and_task_show_returns_the_answer() {
    let mut host = Host::new(false);
    host.boot();

    let id = host.ask(&["hello door"]);
    let (_, shown) = host.finished(&id);
    assert_eq!(shown["state"], "completed", "{shown}");
    assert_eq!(shown["result"], "recall-probe ok");
    assert_eq!(shown["task_id"], id.as_str());
    assert_eq!(shown["spirit_id"], ID);
    assert_eq!(shown["origin"], "door");
    assert!(shown["accepted_ns"].as_u64().unwrap() <= shown["ended_ns"].as_u64().unwrap());
    for absent in ["halt", "reason"] {
        assert!(
            shown.get(absent).is_none(),
            "{absent} on a completed task: {shown}"
        );
    }
    // The attempt id (not the task id) is the TaskAssign frame id; the reply row is labelled as a door task's.
    assert_eq!(host.task_assigns(&id), 1);
    let bytes = ulid::Ulid::from_string(&host.first_attempt(&id))
        .unwrap()
        .to_bytes();
    assert_eq!(
        host.count(
            "SELECT COUNT(*) FROM transparency_log WHERE correlation_id = ?1 AND kind = 1",
            [format!("maos.task-reply/{}", hex::encode(bytes))],
        ),
        1,
        "one reply row under maos.task-reply/<hex of the task id>"
    );

    // `--wait` prints the same object once the task ends.
    let out = host.ctl(&["ask", ID, "again", "--wait"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}\n{}",
        text(&out),
        host.stderr()
    );
    let waited: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(waited["state"], "completed");
    assert_eq!(waited["result"], "recall-probe ok");
    assert_ne!(
        waited["task_id"],
        id.as_str(),
        "an ask without a key is a new task"
    );

    // An id the Host never accepted.
    let unknown = ulid::Ulid::new().to_string();
    let out = host.ctl(&["task", "show", &unknown]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out).contains("task_not_found"), "{}", text(&out));
    host.stop("-TERM");
}

#[test]
fn every_ask_writes_one_completion_row_naming_its_task() {
    let mut host = Host::new(false);
    host.boot();
    let id = host.ask(&["audit me"]);

    // The row is written before the 200 that carried the id: no polling between the two.
    let intent: String = host
        .journal()
        .query_row(
            "SELECT intent FROM transparency_log WHERE intent LIKE 'operator.ask.%'",
            [],
            |row| row.get(0),
        )
        .expect("exactly one ask completion row");
    let operation_id = intent
        .strip_prefix("operator.ask.")
        .and_then(|rest| rest.strip_suffix(":completed"))
        .unwrap_or_else(|| panic!("intent {intent}"))
        .to_owned();
    assert!(operation_id.starts_with("op-"), "{operation_id}");
    let payload: Vec<u8> = host
        .journal()
        .query_row(
            "SELECT payload_redacted FROM transparency_log WHERE intent = ?1",
            [&intent],
            |row| row.get(0),
        )
        .unwrap();
    let receipt: serde_json::Value = serde_json::from_slice(&payload).unwrap();
    assert_eq!(receipt["task_id"], id.as_str(), "{receipt}");
    assert_eq!(receipt["verb"], "ask");
    assert_eq!(receipt["spirit_id"], ID);
    assert_eq!(receipt["operation_id"], operation_id.as_str());

    let out = host.ctl(&["audit", "query", "--intent-contains", &operation_id]);
    assert!(out.status.success(), "{}", text(&out));
    let rows: Vec<&str> = std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    assert_eq!(
        rows.len(),
        1,
        "exactly one row finds the operation id: {rows:?}"
    );
    assert!(rows[0].contains(&id), "and it names the task: {}", rows[0]);
    // The task's own rows are findable by its id.
    assert_eq!(
        host.count(
            "SELECT COUNT(*) FROM transparency_log WHERE intent = ?1",
            [format!("task.{id}:accepted")],
        ),
        1
    );
    host.stop("-TERM");
}

#[test]
fn refusals_are_typed_and_mint_no_task() {
    let mut host = Host::new(true);
    host.boot();
    let refused = |args: &[&str], code: &str| {
        let out = host.ctl(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {}", text(&out));
        assert!(
            text(&out).contains(code),
            "{args:?} wants {code}: {}",
            text(&out)
        );
        assert!(
            out.stdout.is_empty(),
            "{args:?}: a refusal prints no task id"
        );
    };
    refused(&["ask", "nobody", "x"], "spirit_not_loaded");
    refused(&["ask", "nash", "x"], "spirit_not_directable");
    refused(&["ask", ID, "   "], "invalid_task");
    assert_eq!(host.ctl(&["pause", ID]).status.code(), Some(0));
    refused(&["ask", ID, "x"], "spirit_not_running");
    assert_eq!(host.ctl(&["resume", ID]).status.code(), Some(0));

    // Nothing was accepted, and every refusal is recorded in its completion row.
    assert_eq!(
        host.count(
            "SELECT COUNT(*) FROM transparency_log WHERE intent LIKE 'task.%:accepted'",
            [],
        ),
        0
    );
    for code in [
        "spirit_not_loaded",
        "spirit_not_directable",
        "invalid_task",
        "spirit_not_running",
    ] {
        assert_eq!(
            host.count(
                "SELECT COUNT(*) FROM transparency_log WHERE intent LIKE ?1",
                [format!("operator.ask.%:{code}")],
            ),
            // The unknown id has no Spirit pid; its completion row is still written.
            1,
            "{code}"
        );
    }
    // The Host still serves: a task after the refusals completes.
    let id = host.ask(&["after the refusals"]);
    assert_eq!(host.finished(&id).1["state"], "completed");
    host.stop("-TERM");
}

#[test]
fn a_key_survives_a_restart() {
    let mut host = Host::new(false);
    host.boot();
    let first = host.ask(&["once", "--key", "retry.1"]);
    let same = host.ask(&["once", "--key", "retry.1"]);
    assert_eq!(first, same, "the same key is the same task");
    let (_, shown) = host.finished(&first);
    assert_eq!(shown["state"], "completed");
    assert_eq!(
        host.task_assigns(&first),
        1,
        "one TaskAssign row for that id"
    );
    let keyless_a = host.ask(&["once"]);
    let keyless_b = host.ask(&["once"]);
    assert_ne!(keyless_a, keyless_b, "asks without a key are independent");
    assert_ne!(keyless_a, first);

    host.stop("-KILL");
    host.boot();
    let again = host.ask(&["once", "--key", "retry.1"]);
    assert_eq!(again, first, "the key outlives a SIGKILL");
    assert_eq!(host.task_assigns(&first), 1, "still one TaskAssign row");
    // Design change (Story 43.3): the store, not the audit trail, owns the key, so a retry is no longer an
    // admission-time replay that writes nothing. Each retry (one live, one after the SIGKILL) is a replay of
    // the same task that writes its own completion row, and no `task.key.*` row exists any more.
    let replay_rows = host.count(
        "SELECT COUNT(*) FROM transparency_log WHERE intent LIKE 'operator.ask.%:completed' \
         AND CAST(payload_redacted AS TEXT) LIKE '%\"replayed\":true%'",
        [],
    );
    assert_eq!(
        replay_rows, 2,
        "one completion row per retry, both marked replayed"
    );
    let key_rows = host.count(
        "SELECT COUNT(*) FROM transparency_log WHERE intent LIKE 'task.key.%:accepted'",
        [],
    );
    assert_eq!(
        key_rows, 0,
        "the key lives in the task store, not in a log row"
    );
    // A different Spirit-scoped key is a new task.
    assert_ne!(host.ask(&["once", "--key", "retry.2"]), first);
    host.stop("-TERM");
}

#[test]
fn task_show_reads_the_store_after_a_restart() {
    let mut host = Host::new(false);
    host.boot();
    let done = host.ask(&["finish before the stop"]);
    let (done_printed, done_json) = host.finished(&done);
    assert_eq!(done_json["state"], "completed");

    // A SIGTERM drain: the same object, byte for byte.
    host.stop("-TERM");
    // Every handle on the audit writer is released at teardown, so the drain completes.
    assert!(
        !host.stderr().contains("drain timed out"),
        "{}",
        host.stderr()
    );
    host.boot();
    let (code, printed, _) = host.show(&done);
    assert_eq!(code, Some(0));
    assert_eq!(printed, done_printed, "after a SIGTERM drain");

    // A long task holds the Spirit; a second waits behind it; then SIGKILL. The turn must still
    // be running when the kill lands, and nothing about `recalls N` guarantees that: the session
    // protocol caps a turn at 64 recalls (`MAX_RECALLS_PER_TURN`), so a quick Host serves them,
    // ends the session on `recall budget exceeded`, and the task reads `orphaned` (AC7) before
    // the test's next `maosctl` spawn returns. Freeze the runner so the turn can neither finish
    // nor fail until the Host is killed.
    // The session must be ready (probe answered) before it is frozen, or the turn is never
    // delivered at all: one finished ask proves it.
    let warm = host.ask(&["warm the session"]);
    assert_eq!(host.finished(&warm).1["state"], "completed");
    let runners = host.runners();
    assert!(!runners.is_empty(), "no runner under the Host");
    Host::signal_pids(&runners, "-STOP");
    let slow = host.ask(&["recalls 300000"]);
    let until = Instant::now() + WAIT;
    while host.show(&slow).2["state"] != "running" {
        assert!(Instant::now() < until, "the slow task never ran");
        std::thread::sleep(Duration::from_millis(50));
    }
    // The audit writer is asynchronous: wait for the delivered TaskAssign row to be on disk, so
    // the kill cuts a turn whose delivery is already journaled.
    while host.task_assigns(&slow) == 0 {
        assert!(
            Instant::now() < until,
            "the slow task's TaskAssign row never landed"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let queued = host.ask(&["never delivered"]);
    assert_eq!(host.show(&queued).2["state"], "queued");
    host.stop("-KILL");
    Host::signal_pids(&runners, "-KILL");
    host.boot();
    let (_, after_kill, _) = host.show(&done);
    assert_eq!(after_kill, done_printed, "after a SIGKILL");
    // Design change (Story 43.3): a task read after a restart comes from the store and the interim boot rule
    // applies. The running one is failed `interrupted_effect_unknown` and never redelivered (it used to read
    // `interrupted`, which is no stored state); the accepted-never-started one is requeued and runs once.
    let (code, _, json) = host.show(&slow);
    assert_eq!(code, Some(0));
    assert_eq!(json["state"], "failed", "{slow}: {json}");
    assert_eq!(
        json["reason"], "interrupted_effect_unknown",
        "{slow}: {json}"
    );
    assert_eq!(json["spirit_id"], ID);
    assert!(json.get("result").is_none());
    let (_, ended) = host.finished(&queued);
    assert_eq!(
        ended["state"], "completed",
        "the queued task runs after the restart: {ended}"
    );
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(
        host.task_assigns(&queued),
        1,
        "the task that never started is delivered once"
    );
    assert_eq!(
        host.task_assigns(&slow),
        1,
        "a stop never re-runs a running task"
    );
    host.stop("-TERM");
}

// ── Story 23-2 AC3 — the per-request assertion, against a real daemon ───────────────────────
//
// The Host runs with SSO configured over a static JWKS and `MAOS_SSO_ASSERTION` = the environment
// principal. Every capability mint during a turn writes one `identity.asserted` row (kind 30)
// naming the principal it verified. `maosctl ask --assertion-file` carries a different one.

impl Host {
    fn with_sso(mut self) -> Self {
        self.serve_env = vec![
            ("MAOS_SSO_JWKS", sso::JWKS.to_owned()),
            ("MAOS_SSO_ISSUERS", sso::ISS.to_owned()),
            ("MAOS_SSO_AUDIENCE", sso::AUD.to_owned()),
            ("MAOS_SSO_ASSERTION", sso::TOKEN_ENV.to_owned()),
        ];
        self.door_assertion = Some(self.assertion_file("door-host.jwt", sso::TOKEN_ENV));
        self
    }

    /// A private (0600) file holding `token`, for `--assertion-file`.
    fn assertion_file(&self, name: &str, token: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let path = self.scratch.0.join(name);
        std::fs::write(&path, format!("{token}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        path.to_string_lossy().into_owned()
    }

    /// Every `identity.asserted` row so far, oldest first: (spirit pid, subject, issuer).
    fn identities(&self) -> Vec<(i64, String, String)> {
        let conn = self.journal();
        let mut statement = conn
            .prepare(
                "SELECT spirit_pid, payload_redacted FROM transparency_log \
                 WHERE kind = 30 ORDER BY rowid",
            )
            .unwrap();
        let rows = statement
            .query_map([], |row| {
                let pid: i64 = row.get(0)?;
                let payload: rusqlite::types::Value = row.get(1)?;
                Ok((pid, payload))
            })
            .unwrap();
        rows.map(|row| {
            let (pid, payload) = row.unwrap();
            let bytes = match payload {
                rusqlite::types::Value::Blob(bytes) => bytes,
                rusqlite::types::Value::Text(text) => text.into_bytes(),
                other => panic!("unexpected payload column: {other:?}"),
            };
            let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            (
                pid,
                json["subject"].as_str().unwrap().to_owned(),
                json["issuer"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
    }

    /// `maosctl ask --wait`, expecting a completed task.
    fn ask_completed(&self, args: &[&str]) -> serde_json::Value {
        let mut full = vec!["ask", ID];
        full.extend_from_slice(args);
        full.push("--wait");
        let out = self.ctl(&full);
        assert_eq!(
            out.status.code(),
            Some(0),
            "ask {args:?}: {}\n{}",
            text(&out),
            self.stderr()
        );
        let shown: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(shown["state"], "completed", "{shown}");
        shown
    }

    /// Rows of the audit store that carry `needle` in ANY column: every column of every table of
    /// the store, text or blob, compared as bytes (Story 23-2 F16a). A schema that grows a column
    /// is searched without a test edit.
    fn rows_containing(&self, needle: &str) -> i64 {
        let conn = self.journal();
        let tables: Vec<String> = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            )
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let mut total = 0;
        for table in tables {
            let columns: Vec<String> = conn
                .prepare(&format!("PRAGMA table_info(\"{table}\")"))
                .unwrap()
                .query_map([], |row| row.get(1))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            for column in columns {
                total += conn
                    .query_row(
                        &format!(
                            "SELECT COUNT(*) FROM \"{table}\" \
                             WHERE instr(CAST(\"{column}\" AS BLOB), CAST(?1 AS BLOB)) > 0"
                        ),
                        [needle],
                        |row| row.get::<_, i64>(0),
                    )
                    .unwrap();
            }
        }
        total
    }

    /// Files under the Host's scratch tree (its home, the audit store and its WAL, the
    /// stderr log, the journals) whose raw bytes carry `needle`. Only the exact input fixture
    /// `input` (the assertion file the test itself wrote) is left out: any other file, a `.jwt`
    /// included, that carries the needle is reported (Story 23-2 round 2, C3).
    fn files_containing(&self, needle: &str, input: &str) -> Vec<PathBuf> {
        fn walk(
            dir: &std::path::Path,
            needle: &[u8],
            input: &std::path::Path,
            found: &mut Vec<PathBuf>,
        ) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.is_dir() {
                    walk(&path, needle, input, found);
                } else if meta.is_file()
                    && path != input
                    && std::fs::read(&path)
                        .is_ok_and(|bytes| bytes.windows(needle.len()).any(|w| w == needle))
                {
                    found.push(path);
                }
            }
        }
        let mut found = Vec::new();
        walk(
            &self.scratch.0,
            needle.as_bytes(),
            std::path::Path::new(input),
            &mut found,
        );
        found
    }

    /// What the Spirit's GUEST was handed for each task that said `inbound`, oldest first (Story
    /// 23-2 round 3, P1-10): the probe component reports, as hex, the `Debug` text of the frame
    /// it received over the session bridge (sender, recipients, kind, intent, payload, origin,
    /// consent envelope, lineage). The report is read from the authorization row the session
    /// journals for the probe's emission; it is hex, so no journal redaction can hide a byte the
    /// guest received. The decoded text is what the bridge delivered, not what was journaled.
    fn delivered_to_the_spirit(&self) -> Vec<String> {
        fn reports(value: &serde_json::Value, out: &mut Vec<String>) {
            match value {
                serde_json::Value::Object(map) => {
                    let is_report =
                        map.get("event_type").and_then(|v| v.as_str()) == Some("recall.probe");
                    match map.get("data").and_then(|v| v.as_str()) {
                        Some(data) if is_report => out.push(data.to_owned()),
                        _ => map.values().for_each(|inner| reports(inner, out)),
                    }
                }
                serde_json::Value::Array(items) => items.iter().for_each(|i| reports(i, out)),
                _ => {}
            }
        }
        let conn = self.journal();
        let mut statement = conn
            .prepare(
                "SELECT CAST(payload_redacted AS BLOB) FROM transparency_log \
                 WHERE intent = 'spirit.frame.authorization' ORDER BY rowid",
            )
            .unwrap();
        let bodies: Vec<Vec<u8>> = statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let mut data = Vec::new();
        for body in bodies {
            if let Ok(json) = serde_json::from_slice::<serde_json::Value>(&body) {
                reports(&json, &mut data);
            }
        }
        data.iter()
            .flat_map(|report| report.lines())
            .filter_map(|line| line.strip_prefix("inbound "))
            .map(|groups| {
                let hex: String = groups.split_whitespace().collect();
                let bytes: Vec<u8> = (0..hex.len() / 2)
                    .map(|at| {
                        u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16)
                            .unwrap_or_else(|_| panic!("the guest's report is not hex: {hex:?}"))
                    })
                    .collect();
                String::from_utf8(bytes).expect("the guest's report is UTF-8 text")
            })
            .collect()
    }

    fn accepted_rows(&self) -> i64 {
        self.count(
            "SELECT COUNT(*) FROM transparency_log WHERE intent LIKE 'task.%:accepted'",
            [],
        )
    }
}

/// AC3 attribution: the mints of a task's turn verify THAT task's assertion and their
/// `identity.asserted` rows carry its `sub` and `iss`; the next task of another principal, and
/// the next without any assertion, each mint under their own principal and nobody else's.
///
/// Outside a door turn (Story 23-2 round 2, C2) the same Host takes ONE real mint: a Butler
/// loaded over the door runs an idle pass (`MAOS_IDLE_FAST`), whose `ProviderInfer` token is
/// minted through the root's governed issuance for Butler's own pid while no task is running.
/// That mint resolves the ENVIRONMENT assertion, and its `identity.asserted` row must name the
/// environment principal: a regression that refused every mint outside a directed turn leaves
/// no row and fails the wait.
#[test]
fn an_ask_with_its_own_assertion_mints_under_that_principal() {
    let mut host = Host::new(false).with_sso();
    host.serve_env.push(("MAOS_IDLE_FAST", "1".to_owned()));
    host.boot();
    assert!(
        host.identities().is_empty(),
        "a Host at rest has minted nothing"
    );
    for args in [
        &["load", "spirits/butler/manifest.toml"][..],
        &["start", "butler"][..],
    ] {
        let out = host.ctl(args);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {}", text(&out));
    }
    let until = Instant::now() + WAIT;
    let outside = loop {
        let rows = host.identities();
        if !rows.is_empty() {
            break rows;
        }
        assert!(
            Instant::now() < until,
            "no mint outside a directed turn produced an identity.asserted row\n{}",
            host.stderr()
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    for (_, subject, issuer) in &outside {
        assert_eq!(
            subject,
            sso::SUB_ENV,
            "a mint outside a turn is the environment's: {outside:?}"
        );
        assert_eq!(issuer, sso::ISS);
    }
    let alice = host.assertion_file("alice.jwt", sso::TOKEN_ALICE);
    let bob = host.assertion_file("bob.jwt", sso::TOKEN_BOB);
    let mut seen = host.identities().len();
    for (words, flag, want) in [
        ("on alice's behalf", Some(&alice), sso::SUB_ALICE),
        ("on bob's behalf", Some(&bob), sso::SUB_BOB),
        ("on the Host's behalf", None, sso::SUB_ENV),
        ("on alice's behalf again", Some(&alice), sso::SUB_ALICE),
    ] {
        match flag {
            Some(file) => host.ask_completed(&[words, "--assertion-file", file]),
            None => host.ask_completed(&[words]),
        };
        let rows = host.identities();
        let turn = &rows[seen..];
        assert!(
            !turn.is_empty(),
            "{words}: the turn minted at least once\n{}",
            host.stderr()
        );
        for (_, subject, issuer) in turn {
            assert_eq!(subject, want, "{words}: {rows:?}");
            assert_eq!(issuer, sso::ISS);
        }
        seen = rows.len();
    }
    host.stop("-TERM");
}

/// D-23-2-05 A: a task without an assertion uses the environment's, as before this story.
#[test]
fn an_ask_without_an_assertion_uses_the_environment() {
    let mut host = Host::new(false).with_sso();
    host.boot();
    let before = host.identities().len();
    host.ask_completed(&["no assertion carried"]);
    let rows = host.identities();
    assert!(rows.len() > before, "the turn minted\n{}", host.stderr());
    for (_, subject, issuer) in &rows[before..] {
        assert_eq!(subject, sso::SUB_ENV, "{rows:?}");
        assert_eq!(issuer, sso::ISS);
    }
    host.stop("-TERM");
}

/// AC3 refusal: an assertion that does not verify, or that a Host without SSO cannot verify, is
/// refused and nothing is queued. Story 24-1 moved the verdict to the door: the assertion is the
/// request's credential (`X-Maos-Operator-Assertion`), so a refused one is a 401 before any
/// admission, task or `operator.ask` receipt exists, and the refusal echoes none of it.
#[test]
fn an_invalid_assertion_is_refused_before_anything_is_queued() {
    for configured in [true, false] {
        let mut host = Host::new(false);
        if configured {
            host = host.with_sso();
        }
        host.boot();
        let token = if configured {
            sso::TOKEN_FORGED
        } else {
            sso::TOKEN_ALICE
        };
        let file = host.assertion_file("refused.jwt", token);
        let out = host.ctl(&["ask", ID, "refuse me", "--assertion-file", &file]);
        assert_eq!(out.status.code(), Some(77), "{}", text(&out));
        assert!(text(&out).contains("HTTP 401"), "{}", text(&out));
        for part in token.split('.').skip(1) {
            assert!(
                !text(&out).contains(part),
                "the refusal echoes the assertion"
            );
        }
        assert_eq!(host.accepted_rows(), 0, "nothing was queued");
        assert_eq!(
            host.count(
                "SELECT COUNT(*) FROM transparency_log WHERE intent LIKE ?1",
                ["operator.ask.%"],
            ),
            0,
            "a refused credential reaches no ask handler and writes no ask receipt"
        );
        // The Host is unharmed: an ask without an assertion still completes.
        host.ask_completed(&["still serving"]);
        host.stop("-TERM");
    }
}

/// AC3 confidentiality (canary): the carried assertion appears in no Transparency Log row (accept,
/// `TaskAssign`, reply, terminal, the `operator.ask` receipt), in no task body, no reply, no
/// error and no stderr; and it never reaches the Spirit: the probe component reports what its
/// GUEST was handed over the session bridge (Story 23-2 round 3, P1-10), and that frame is the
/// one an ask without an assertion produces, with no byte of the token, its header, claims or
/// signature anywhere in it.
#[test]
fn an_asks_assertion_appears_in_no_row_reply_or_error() {
    let mut host = Host::new(false).with_sso();
    host.boot();
    let file = host.assertion_file("alice.jwt", sso::TOKEN_ALICE);
    let parts: Vec<&str> = sso::TOKEN_ALICE.split('.').collect();
    let words = "inbound";

    let with = host.ask(&[words, "--assertion-file", &file]);
    let (shown_with, _) = host.finished_as(&with, Some(&file));
    let without = host.ask(&[words]);
    let (shown_without, _) = host.finished(&without);

    // The journal's `TaskAssign` row is the same either way ...
    let payload = |id: &str| -> Vec<u8> {
        let bytes = ulid::Ulid::from_string(&host.first_attempt(id))
            .unwrap()
            .to_bytes();
        host.journal()
            .query_row(
                "SELECT CAST(payload_redacted AS BLOB) FROM transparency_log \
                 WHERE frame_id = ?1 AND kind = 0",
                [&bytes[..]],
                |row| row.get(0),
            )
            .unwrap()
    };
    // Each names its own attempt; nothing else differs.
    let shape = |id: &str| -> serde_json::Value {
        let mut row: serde_json::Value = serde_json::from_slice(&payload(id)).unwrap();
        assert!(row["TaskAssign"]["attempt_id"].take().is_string(), "{row}");
        row
    };
    assert_eq!(shape(&with), shape(&without));

    // ... and so is the frame the GUEST received over the bridge, which carries none of the token.
    let delivered = host.delivered_to_the_spirit();
    assert_eq!(
        delivered.len(),
        2,
        "the guest reported both frames it was handed: {delivered:?}\n{}",
        host.stderr()
    );
    assert!(
        delivered
            .iter()
            .all(|frame| frame.contains("goal: \"inbound\"")),
        "the report is the task frame the guest received: {delivered:?}"
    );
    assert_eq!(
        delivered[0], delivered[1],
        "the guest was handed a different frame for the ask that carried an assertion"
    );
    for needle in [sso::TOKEN_ALICE, parts[0], parts[1], parts[2]] {
        assert!(
            delivered.iter().all(|frame| !frame.contains(needle)),
            "a frame delivered to the guest carries the assertion: {delivered:?}"
        );
    }

    // No row carries the token or either of its secret-bearing segments.
    for needle in [sso::TOKEN_ALICE, parts[1], parts[2]] {
        assert_eq!(
            host.rows_containing(needle),
            0,
            "a row carries the assertion"
        );
    }
    // No task body, no stderr.
    for surface in [&shown_with, &shown_without, &host.stderr()] {
        for needle in [sso::TOKEN_ALICE, parts[1], parts[2]] {
            assert!(!surface.contains(needle), "{surface}");
        }
    }
    // No file the Host left behind (the audit store and its WAL, the journals, the stderr log,
    // anything under its home, any other `.jwt`) carries it in any byte; only the exact input
    // fixture is excluded.
    for needle in [sso::TOKEN_ALICE, parts[1], parts[2]] {
        assert!(
            host.files_containing(needle, &file).is_empty(),
            "a file under the Host's tree carries the assertion: {:?}",
            host.files_containing(needle, &file)
        );
    }
    host.stop("-TERM");
}

/// AC3 replay (actor-scoped since 24-1): an idempotent replay by the same asker returns the first
/// task; another asker presenting the key gets a task of his own and does not re-bind it. The first task is still QUEUED (the Spirit is held by an earlier task of the
/// environment's principal) when the replay arrives, which is the state in which a replay could
/// re-bind a task that has not started: it must not, and the earlier task's turn must not run
/// under either asker.
#[test]
fn a_replay_with_a_different_assertion_returns_the_first_task() {
    let mut host = Host::new(false).with_sso();
    host.boot();
    let alice = host.assertion_file("alice.jwt", sso::TOKEN_ALICE);
    let bob = host.assertion_file("bob.jwt", sso::TOKEN_BOB);
    // The session must be ready (probe answered) before it is frozen.
    let warm = host.ask(&["warm the session"]);
    assert_eq!(host.finished(&warm).1["state"], "completed");
    let runners = host.runners();
    assert!(!runners.is_empty(), "no runner under the Host");
    Host::signal_pids(&runners, "-STOP");

    // The environment's task holds the Spirit: running, its turn frozen mid-flight.
    let holder = host.ask(&["holds the Spirit"]);
    let until = Instant::now() + WAIT;
    while host.show(&holder).2["state"] != "running" {
        assert!(Instant::now() < until, "the holding task never ran");
        std::thread::sleep(Duration::from_millis(50));
    }
    let before = host.identities().len();

    let first = host.ask(&["once", "--key", "replay-23-2", "--assertion-file", &alice]);
    assert_eq!(
        host.show_as(&first, Some(&alice)).2["state"],
        "queued",
        "behind the holder"
    );
    // Story 24-1 (D-24-1-07 A): the replay is actor-scoped. Bob presenting alice's key is a
    // different actor: he is never handed alice's task, and his ask does not re-bind it.
    let second = host.ask(&["once", "--key", "replay-23-2", "--assertion-file", &bob]);
    assert_ne!(
        first, second,
        "another actor's retry is never answered with alice's task"
    );
    // Alice's own retry, with the first task still queued, is the replay: the first task.
    let again = host.ask(&["once", "--key", "replay-23-2", "--assertion-file", &alice]);
    assert_eq!(
        first, again,
        "the same actor's replay returns the first task"
    );
    assert_eq!(
        host.show_as(&first, Some(&alice)).2["state"],
        "queued",
        "the replays arrived while the first task had not started"
    );

    Host::signal_pids(&runners, "-CONT");
    assert_eq!(host.finished(&holder).1["state"], "completed");
    assert_eq!(
        host.finished_as(&first, Some(&alice)).1["state"],
        "completed"
    );
    assert_eq!(
        host.finished_as(&second, Some(&bob)).1["state"],
        "completed"
    );
    let rows = host.identities();
    let turns = &rows[before..];
    assert!(!turns.is_empty(), "the turns minted");
    // The holder's turn precedes alice's, and alice's precedes bob's; no turn runs under the
    // wrong asker and nobody's rows are interleaved with another's.
    let subjects: Vec<&str> = turns.iter().map(|(_, s, _)| s.as_str()).collect();
    let alice_at = subjects
        .iter()
        .position(|s| *s == sso::SUB_ALICE)
        .expect("alice's task minted under alice");
    let bob_at = subjects
        .iter()
        .position(|s| *s == sso::SUB_BOB)
        .expect("bob's own task minted under bob");
    assert!(
        alice_at > 0 && alice_at < bob_at,
        "the holder, then alice, then bob: {subjects:?}"
    );
    assert!(
        subjects[..alice_at].iter().all(|s| *s == sso::SUB_ENV)
            && subjects[alice_at..bob_at]
                .iter()
                .all(|s| *s == sso::SUB_ALICE)
            && subjects[bob_at..].iter().all(|s| *s == sso::SUB_BOB),
        "each task minted under its own asker only: {subjects:?}"
    );
    host.stop("-TERM");
}

#[cfg(feature = "online-adapters")]
#[test]
fn a2a_peer_task_round_trips_through_the_real_installed_spirit() {
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
    use serde_json::{json, Value};
    use std::io::{Read as _, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;

    let mut host = Host::new(false);
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let server = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let peer = rcgen::generate_simple_self_signed(vec!["test-peer".into()]).unwrap();
    let home = &host.scratch.0;
    std::fs::write(home.join("listener.pem"), server.cert.pem()).unwrap();
    std::fs::write(home.join("listener.key"), server.key_pair.serialize_pem()).unwrap();
    let fingerprint = format!(
        "sha256:{}",
        hex::encode(ring::digest::digest(
            &ring::digest::SHA256,
            peer.cert.der().as_ref(),
        ))
    );
    let mut config = std::fs::OpenOptions::new()
        .append(true)
        .open(&host.config)
        .unwrap();
    write!(
        config,
        r#"
[host.a2a]
bind = "{addr}"
public_url = "https://{addr}"
tls_cert = "listener.pem"
tls_key = "listener.key"

[[host.a2a.expose]]
spirit = "{ID}"
alias = "public-probe"

[[host.a2a.peer]]
name = "test-peer"
cert_fingerprint = "{fingerprint}"
intents = {{ public-probe = ["a2a-task:send", "a2a-task:read"] }}
"#
    )
    .unwrap();
    drop(config);
    host.boot();

    let mut roots = rustls::RootCertStore::empty();
    roots.add(server.cert.der().clone()).unwrap();
    let client = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_root_certificates(roots)
    .with_client_auth_cert(
        vec![peer.cert.der().clone()],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(peer.key_pair.serialize_der())),
    )
    .unwrap();
    let client = Arc::new(client);
    let fetch = |verb: &str, path: &str, body: &str| -> String {
        let deadline = Instant::now() + Duration::from_secs(5);
        let tcp = loop {
            match TcpStream::connect_timeout(&addr, Duration::from_millis(200)) {
                Ok(socket) => break socket,
                Err(error) if Instant::now() >= deadline => panic!("{error}: {}", host.stderr()),
                Err(_) => std::thread::yield_now(),
            }
        };
        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        tcp.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
        let tls = rustls::ClientConnection::new(
            Arc::clone(&client),
            ServerName::try_from("localhost").unwrap(),
        )
        .unwrap();
        let mut stream = rustls::StreamOwned::new(tls, tcp);
        write!(stream, "{verb} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nA2A-Version: 1.0\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut response = String::new();
        if let Err(error) = stream.read_to_string(&mut response) {
            assert_eq!(
                error.kind(),
                std::io::ErrorKind::UnexpectedEof,
                "{response}"
            );
        }
        assert!(response.starts_with("HTTP/1.1 200 "), "{response}");
        response.split_once("\r\n\r\n").unwrap().1.to_owned()
    };
    let card_bytes = fetch("GET", "/.well-known/agent-card.json", "");
    let pub_jwk = std::fs::read(
        host.scratch
            .0
            .join("home/.maos/a2a/card-signing-key.pub.jwk"),
    )
    .unwrap();
    let key =
        maos_a2a_http::TrustedKey::from_jwk(&serde_json::from_slice(&pub_jwk).unwrap()).unwrap();
    let (card, _) = maos_a2a_http::verify_card_json(card_bytes.as_bytes(), &[key]).unwrap();
    assert_eq!(card["name"], "public-probe");
    assert!(
        !card_bytes.contains(ID),
        "card must not expose the installed Spirit id"
    );

    let request = json!({
        "jsonrpc":"2.0", "id":1, "method":"SendMessage",
        "params":{"message":{"messageId":"proof-1","role":"ROLE_USER","parts":[{"text":"hello peer"}]}}
    });
    let result: Value =
        serde_json::from_str(&fetch("POST", "/a2a/public-probe", &request.to_string())).unwrap();
    assert_eq!(
        result["result"]["task"]["status"]["state"], "TASK_STATE_COMPLETED",
        "{result}"
    );
    let id = result["result"]["task"]["id"].as_str().unwrap();
    let reply: Value = serde_json::from_str(&fetch(
        "POST",
        "/a2a/public-probe",
        &json!({"jsonrpc":"2.0","id":2,"method":"GetTask","params":{"id":id}}).to_string(),
    ))
    .unwrap();
    assert_eq!(
        reply["result"]["artifacts"][0]["parts"][0]["text"], "recall-probe ok",
        "{reply}"
    );
    let id_bytes = ulid::Ulid::from_string(&host.first_attempt(id))
        .unwrap()
        .to_bytes();
    assert_eq!(
        host.count(
            "SELECT COUNT(*) FROM transparency_log WHERE frame_id = ?1 AND kind = 0 AND origin = 1",
            [&id_bytes[..]]
        ),
        1
    );
    assert_eq!(host.count(
        "SELECT COUNT(*) FROM transparency_log AS acceptance JOIN transparency_log AS delivery ON delivery.frame_id = ?1 WHERE acceptance.intent = ?2 AND acceptance.rowid < delivery.rowid AND json_extract(CAST(acceptance.payload_redacted AS TEXT), '$.origin') = 'a2a' AND json_extract(CAST(acceptance.payload_redacted AS TEXT), '$.actor') = 'test-peer'",
        rusqlite::params![&id_bytes[..], format!("task.{id}:accepted")],
    ), 1);
    // The peer's `TaskAssign` row is journaled from the local shell pseudo-address, never from
    // the peer or the Spirit. The TL stores no lineage column, so the lineage is proven at its
    // two ends: the author mints exactly `[a2a-task:send]`, and the session claimed this very
    // frame (the answer above), which it does only for that exact origin and lineage.
    assert_eq!(
        host.count(
            "SELECT COUNT(*) FROM transparency_log WHERE frame_id = ?1 AND kind = 0 AND from_spirit_id = ?2",
            rusqlite::params![&id_bytes[..], maos_iac::adapter::mailbox::SHELL_REPLY_DESTINATION],
        ),
        1
    );
    let lineage = maos_bin::spirit_session::TurnAuthor::Peer {
        intent: maos_bin::directed_task::INTENT_A2A_SEND,
    }
    .lineage();
    assert_eq!(
        lineage
            .as_slice()
            .iter()
            .map(|intent| intent.as_str())
            .collect::<Vec<_>>(),
        vec!["a2a-task:send"]
    );
    // AC2 d: no task with an `a2a` accept row has a `HumanAuthored` `TaskAssign` row.
    let journal = host.journal();
    let mut accepts = journal
        .prepare(
            "SELECT intent FROM transparency_log WHERE intent LIKE 'task.%:accepted' AND json_extract(CAST(payload_redacted AS TEXT), '$.origin') = 'a2a'",
        )
        .unwrap();
    let a2a_tasks: Vec<String> = accepts
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|intent| {
            intent
                .unwrap()
                .trim_start_matches("task.")
                .trim_end_matches(":accepted")
                .to_owned()
        })
        .collect();
    assert!(a2a_tasks.contains(&id.to_owned()), "{a2a_tasks:?}");
    for task in &a2a_tasks {
        let bytes = ulid::Ulid::from_string(task).unwrap().to_bytes();
        let human_assigns: i64 = journal
            .query_row(
                "SELECT COUNT(*) FROM transparency_log WHERE frame_id = ?1 AND kind = 0 AND origin = 0",
                [&bytes[..]],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            human_assigns, 0,
            "a2a task {task} has a HumanAuthored TaskAssign"
        );
    }
}

/// Every file under `dir`, recursively.
fn files_under(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_under(&path));
        } else {
            found.push(path);
        }
    }
    found
}

fn holds(path: &std::path::Path, needle: &str) -> bool {
    std::fs::read(path).is_ok_and(|bytes| {
        bytes
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
    })
}

/// Story 43.7 — the task text and the answer of an installed Spirit and of native Mira reach no audit byte: no row, no
/// segment, no write-ahead log and no evidence bundle exported afterwards. The task store holds them sealed.
#[test]
fn task_text_and_answers_reach_no_audit_byte() {
    const TEXT: &str = "sentinel-task-text-5c1e";
    const SUBJECT: &str = "sentinel-subject-9a4d";
    let mut host = Host::new(false);
    let mut config = std::fs::read_to_string(&host.config).unwrap();
    config.push_str(&format!(
        "\n[[host.spirits]]\nmanifest = '{}'\n",
        root().join("spirits/mira/manifest.toml").display()
    ));
    std::fs::write(&host.config, config).unwrap();
    let key = host.scratch.0.join("audit.key");
    let generated = host
        .command(&sibling("maosctl"))
        .args(["audit", "keygen", "--output"])
        .arg(&key)
        .output()
        .unwrap();
    assert!(generated.status.success(), "keygen: {}", text(&generated));
    let key = key.to_str().unwrap().to_owned();
    host.serve_env.push(("MAOS_AUDIT_KEY", key.clone()));
    host.boot();

    let installed = host.ask_completed(&[TEXT]);
    assert_eq!(installed["result"], "recall-probe ok", "{installed}");
    let signal =
        format!(r#"{{"subject":"{SUBJECT}","metric":"queue_skew","observed":1.0,"baseline":1.0}}"#);
    let asked = host.ctl(&["ask", "mira", &signal, "--wait"]);
    assert_eq!(asked.status.code(), Some(0), "{}", text(&asked));
    let native: serde_json::Value = serde_json::from_slice(&asked.stdout).unwrap();
    let answer = native["result"].as_str().expect("Mira's answer");
    assert!(answer.contains(SUBJECT), "{answer}");

    host.stop("-TERM");

    // Offline, as an operator would after the run: sign a head over every row, then export the bundle.
    let bundle = host.scratch.0.join("bundle");
    let bundle_arg = bundle.to_str().unwrap().to_owned();
    for args in [
        &["audit", "checkpoint"][..],
        &["audit", "export-evidence", "--out", &bundle_arg],
    ] {
        let done = host
            .command(&sibling("maosctl"))
            .env("MAOS_AUDIT_KEY", &key)
            .args(args)
            .output()
            .unwrap();
        assert!(done.status.success(), "{args:?}: {}", text(&done));
    }
    let audit = host.scratch.0.join("home/.maos/audit");
    let mut scanned = files_under(&audit);
    scanned.extend(files_under(&bundle));
    assert!(
        scanned
            .iter()
            .any(|path| path.ends_with("transparency.sqlite")),
        "the log was scanned: {scanned:?}"
    );
    assert!(!files_under(&bundle).is_empty(), "the bundle was scanned");
    for path in &scanned {
        for needle in [TEXT, SUBJECT] {
            assert!(!holds(path, needle), "{needle} is in {}", path.display());
        }
    }
    // The store holds the content sealed: not as plaintext either.
    for path in files_under(&host.scratch.0.join("home/.maos/tasks")) {
        for needle in [TEXT, SUBJECT] {
            assert!(
                !holds(&path, needle),
                "{needle} is plaintext in {}",
                path.display()
            );
        }
    }
}
