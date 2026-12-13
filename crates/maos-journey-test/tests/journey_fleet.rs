#![forbid(unsafe_code)]

//! Epic 26 exit — the Worker fleet (Story 26.1 creates it; 26.2–26.4 append their sessions).
//! `cargo test -p maos-journey-test --test journey_fleet`.
//!
//! Real `maos run <topology> --epic <file> [--parallel N]` through the production binary on an
//! isolated home, each Worker the fixture CLI (`worker-cli-fixture`, selected by
//! `worker_cli::select_worker_cli`), no provider key, paid call or network service.
//!
//! * Worker runs need the signed T3 substrate (`require_t3`: a named local skip, never a green
//!   skip on a declared-capable runner). The refusal vectors fire before any Worker exists and
//!   run everywhere.
//! * Observables are the root's stdout events and the Transparency Log rows it wrote. Overlap is
//!   read from the Workers' own `fleet_worker_started` / `fleet_worker_finished` events, which
//!   the blocking thread prints around the real run (not from enqueue counts or wall time), and
//!   the delegation, distillate and completion evidence is joined from the log independently of
//!   the scheduler's own summary.
//! * The overlap of authority and budget is witnessed against the production mint and
//!   `BudgetControl` in `maos-bin`'s `fleet_overlap_26_1` (fixture Workers spend no provider
//!   tokens and a local run mints with no operator principal).
//!
//! Plants (NOT applied here — run against a green baseline, restore by hash; F4 spans 3 sites):
//! * **F1 (AC1)** `fleet.rs`, `next_ready`: `self.running >= self.slots` → `self.running >= 1`.
//!   Red: `bounded_and_serial` (peak 1, not 2).
//! * **F2 (AC2)** `fleet.rs`, `next_ready`: `.find(|&index| {` → `.skip(1).find(|&index| {`.
//!   Red: `fifty_complete_once`.
//! * **F3 (AC3)** `fleet.rs`, `required_prior`: `priors.get(ordinal - 1).and_then(Option::as_ref)` →
//!   `priors.iter().rev().find_map(Option::as_ref)`. Red: `dependent_receives_its_predecessor`.
//! * **F4 (fail closed)** three sites that together dispatch the dependent of a failed
//!   predecessor: `fleet.rs` `next_ready`: `self.state[p] == State::Committed` →
//!   `matches!(self.state[p], State::Committed | State::Failed)`; `fail`: delete
//!   `self.stopped = true;`; `main.rs` fleet head: delete `|| fleet_failure.is_some()`.
//!   Red: `failure_stops_dependents`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

#[path = "../../../tests/harness/t3_substrate.rs"]
mod t3_substrate;

#[path = "support/binaries.rs"]
mod binaries;

const MARKER: &str = "<!-- maos: independent -->";
const SLOW: &str = "delay-then-complete";
const FAILS: &str = "exit-nonzero";
/// `FrameKind::TaskAssign` / `TaskComplete` / `Distillate` (maos-iac TL codes).
const KIND_TASK_ASSIGN: i64 = 0;
const KIND_TASK_COMPLETE: i64 = 1;
const KIND_DISTILLATE: i64 = 11;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn add_t3_environment(command: &mut Command) {
    for key in [
        "MAOS_T3_RUNTIME",
        "MAOS_T3_IMAGE_LOCK_PATH",
        "MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX",
        "XDG_RUNTIME_DIR",
        "DBUS_SESSION_BUS_ADDRESS",
    ] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
}

/// One fleet run's world: an isolated home plus the topology and epic written into it.
struct World {
    home: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        Self {
            home: tempfile::TempDir::new().expect("isolated home"),
        }
    }

    /// A T3 `worker-cli-fixture` manifest — the known-admitting shape — in `mode`.
    fn worker_manifest(&self, mode: Option<&str>) -> PathBuf {
        let path = self
            .home
            .path()
            .join(format!("worker-{}.toml", mode.unwrap_or("default")));
        let argv = match mode {
            Some(mode) => format!("[\"--maos-worker\", \"--maos-fixture-mode={mode}\"]"),
            None => "[\"--maos-worker\"]".to_string(),
        };
        std::fs::write(
            &path,
            format!(
                "[cli_wrapper]\ncommand = \"worker-cli-fixture\"\nargv_prefix = {argv}\n\
                 output_shape_version = \"1.0.0\"\nskill_bundle = [\"maos-bridge\"]\n\
                 recovery_policy = \"respawn_fresh\"\n\n[cli_wrapper.posture]\n\
                 stdio_shape = \"ndjson_over_stdio\"\ncontrol_channel = \"signals\"\n\
                 shutdown_signal = \"SIGTERM\"\n\n[sandbox]\ntier = \"T3\"\n\n\
                 [author]\nname = \"MAOS Project\"\n"
            ),
        )
        .expect("write Worker manifest");
        path
    }

    /// The orchestrator, then `entries` — `Some(mode)` a host-bearing Worker, `None` a hostless
    /// class Spirit (the architect) — in order.
    fn topology(&self, entries: &[Option<Option<&str>>]) -> PathBuf {
        let root = workspace_root().display().to_string();
        let mut text = format!(
            "[topology]\nname = \"fleet-26-1\"\n\n[[topology.spirits]]\n\
             manifest = \"{root}/spirits/orchestrator/manifest.toml\"\n"
        );
        for entry in entries {
            match entry {
                Some(mode) => text.push_str(&format!(
                    "\n[[topology.spirits]]\nmanifest = \"{}\"\nhost = \"developer-remote-host\"\n",
                    self.worker_manifest(*mode).display()
                )),
                None => text.push_str(&format!(
                    "\n[[topology.spirits]]\nmanifest = \"{root}/spirits/architect/manifest.toml\"\n"
                )),
            }
        }
        let path = self.home.path().join("fleet.toml");
        std::fs::write(&path, text).expect("write topology");
        path
    }

    /// An epic with one section per `roots` flag; `true` declares the section independent.
    fn epic(&self, roots: &[bool]) -> PathBuf {
        let text: String = roots
            .iter()
            .enumerate()
            .map(|(k, root)| {
                let marker = if *root {
                    format!("{MARKER}\n")
                } else {
                    String::new()
                };
                format!(
                    "### Story {n}: fleet unit {n}\n{marker}Write `unit-{n}.md` stating its one \
                     fact.\n\n",
                    n = k + 1
                )
            })
            .collect();
        let path = self.home.path().join("epic.md");
        std::fs::write(&path, format!("# Fleet epic\n\nPreamble.\n\n{text}")).expect("write epic");
        path
    }

    fn command(&self) -> Command {
        let binary = binaries::resolve("maos", option_env!("CARGO_BIN_EXE_maos"));
        let profile = Path::new(&binary)
            .parent()
            .expect("profile directory")
            .to_path_buf();
        assert!(
            profile.join("worker-cli-fixture").exists(),
            "worker-cli-fixture is missing beside {binary}; run \
             `cargo build -p worker --bin worker-cli-fixture`"
        );
        let mut paths = vec![profile];
        paths.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        ));
        let mut command = Command::new(binary);
        command.env_clear();
        add_t3_environment(&mut command);
        command
            .env("PATH", std::env::join_paths(paths).expect("valid PATH"))
            .env(
                "HOME",
                t3_substrate::isolated_runtime_home(self.home.path()),
            )
            .env("XDG_DATA_HOME", self.home.path())
            .env("MAOS_HOME", self.home.path())
            .env("NO_COLOR", "1")
            .env_remove("MAOS_INFERENCE_MODE")
            .current_dir(workspace_root());
        command
    }

    fn assert_success(&self, output: &Output) {
        assert!(output.status.success(), "{}", text(output));
    }

    fn with_failure_diagnostic(&self, mut output: Output) -> Output {
        if !output.status.success() && std::env::var_os("CI").is_some() {
            output
                .stderr
                .extend_from_slice(format!("\n{}\n", self.runtime_diagnostic()).as_bytes());
        }
        output
    }

    /// Match runtime_command's cleared environment, not the test runner's.
    fn runtime_diagnostic(&self) -> String {
        let maos = self.command();
        let runtime_env: Vec<_> = maos
            .get_envs()
            .filter_map(|(key, value)| {
                let value = value?;
                [
                    "PATH",
                    "HOME",
                    "XDG_RUNTIME_DIR",
                    "DBUS_SESSION_BUS_ADDRESS",
                ]
                .iter()
                .any(|name| key == std::ffi::OsStr::new(name))
                .then(|| (key.to_owned(), value.to_owned()))
            })
            .collect();
        let xdg = runtime_env
            .iter()
            .find(|(key, _)| key == "XDG_RUNTIME_DIR")
            .map(|(_, value)| Path::new(value));
        let uid = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|text| {
                text.lines()
                    .find(|line| line.starts_with("Uid:"))
                    .and_then(|line| line.split_whitespace().nth(2))
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "unknown".to_string());
        let runtime = match std::env::var("MAOS_T3_RUNTIME").as_deref() {
            Ok("podman") => "/usr/bin/podman",
            Ok("docker") => "/usr/bin/docker",
            _ => return format!("T3 diagnostic: euid={uid}; unsupported runtime selection"),
        };
        let run = |args: &[&str]| match Command::new(runtime)
            .env_clear()
            .envs(runtime_env.iter().cloned())
            .current_dir(workspace_root())
            .args(args)
            .output()
        {
            Ok(result) => format!(
                "status {:?}\nstdout: {}\nstderr: {}",
                result.status,
                String::from_utf8_lossy(&result.stdout)
                    .chars()
                    .take(400)
                    .collect::<String>(),
                String::from_utf8_lossy(&result.stderr)
                    .chars()
                    .take(400)
                    .collect::<String>()
            ),
            Err(error) => format!("could not execute: {error}"),
        };
        format!(
            "T3 diagnostic: euid={uid}; XDG_RUNTIME_DIR set={} exists={}\n{runtime} --version: {}\n{runtime} info rootless: {}",
            xdg.is_some(), xdg.is_some_and(Path::exists),
            run(&["--version"]), run(&["info", "--format", "{{.Host.Security.Rootless}}"]),
        )
    }

    fn run(
        &self,
        topology: &Path,
        epic: &Path,
        extra: &[&str],
        workspace_slots: Option<usize>,
    ) -> Output {
        let mut command = self.command();
        if let Some(slots) = workspace_slots {
            t3_substrate::configure_workspace_with_slots(&mut command, self.home.path(), slots);
        }
        self.with_failure_diagnostic(
            command
                .arg("run")
                .arg(topology)
                .arg("--epic")
                .arg(epic)
                .args(extra)
                .arg("--once")
                .output()
                .expect("execute maos"),
        )
    }

    /// `(frame_id hex, spirit_pid, payload)` of every TL row of `kind`, journal order.
    fn rows(&self, kind: i64) -> Vec<(String, i64, Value)> {
        let db = self.home.path().join("audit").join("transparency.sqlite");
        if !db.exists() {
            return Vec::new();
        }
        let connection = rusqlite::Connection::open_with_flags(
            db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .expect("open the transparency log");
        let Ok(mut statement) = connection.prepare(
            "SELECT frame_id, spirit_pid, payload_redacted FROM transparency_log \
             WHERE kind = ?1 ORDER BY timestamp_ns, rowid",
        ) else {
            return Vec::new();
        };
        statement
            .query_map([kind], |row| {
                let frame_id: Vec<u8> = row.get(0)?;
                let payload: Vec<u8> = row.get(2)?;
                Ok((
                    hex(&frame_id),
                    row.get(1)?,
                    serde_json::from_slice(&payload).unwrap_or(Value::Null),
                ))
            })
            .expect("query rows")
            .collect::<Result<_, _>>()
            .expect("read rows")
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_of_array(value: &Value) -> String {
    let bytes: Vec<u8> = value
        .as_array()
        .expect("a byte array")
        .iter()
        .map(|b| b.as_u64().expect("a byte") as u8)
        .collect();
    hex(&bytes)
}

fn events(output: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn named<'a>(events: &'a [Value], name: &str) -> Vec<&'a Value> {
    events
        .iter()
        .filter(|e| e["event"].as_str() == Some(name))
        .collect()
}

fn index_of(events: &[Value], name: &str, section: u64) -> usize {
    events
        .iter()
        .position(|e| e["event"].as_str() == Some(name) && e["section"].as_u64() == Some(section))
        .unwrap_or_else(|| panic!("no `{name}` event for section {section}: {events:?}"))
}

fn sections_of(events: &[Value], name: &str) -> Vec<u64> {
    named(events, name)
        .iter()
        .map(|e| e["section"].as_u64().expect("section"))
        .collect()
}

/// Peak of live Workers, read in the order the root printed `start` and `end` events.
fn peak(events: &[Value], start: &str, end: &str) -> usize {
    let (mut live, mut peak) = (0usize, 0usize);
    for event in events {
        match event["event"].as_str() {
            Some(name) if name == start => {
                live += 1;
                peak = peak.max(live);
            }
            Some(name) if name == end => live = live.checked_sub(1).expect("end before start"),
            _ => {}
        }
    }
    assert_eq!(live, 0, "every started Worker ended: {events:?}");
    peak
}

fn text(output: &Output) -> String {
    format!(
        "status {:?}\nstderr:\n{}\nstdout:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    )
}

/// The TaskAssign row whose goal is section `section`'s.
fn assign_of(world: &World, section: u64) -> (String, i64, Value) {
    let needle = format!("### Story {section}: ");
    let rows: Vec<_> = world
        .rows(KIND_TASK_ASSIGN)
        .into_iter()
        .filter(|(_, _, p)| {
            p["TaskAssign"]["goal"]
                .as_str()
                .is_some_and(|g| g.contains(&needle))
        })
        .collect();
    assert_eq!(
        rows.len(),
        1,
        "exactly one task.assign for section {section}: {rows:?}"
    );
    rows.into_iter().next().expect("one row")
}

/// AC1 — more declared roots than slots overlap up to N and no further; N = 1 and the omitted
/// flag keep file order, one Worker at a time.
#[test]
fn bounded_and_serial() {
    if !t3_substrate::require_t3("fleet bounded fan-out") {
        return;
    }
    let slow = World::new();
    let topology = slow.topology(&[Some(Some(SLOW)); 4]);
    let epic = slow.epic(&[true; 4]);
    let output = slow.run(&topology, &epic, &["--parallel", "2"], Some(4));
    slow.assert_success(&output);
    let ev = events(&output);
    assert_eq!(
        peak(&ev, "fleet_worker_started", "fleet_worker_finished"),
        2,
        "{ev:?}"
    );
    let started = sections_of(&ev, "fleet_worker_started");
    assert_eq!(started[..2], [1, 2], "file order breaks ties: {started:?}");
    let mut all = started.clone();
    all.sort_unstable();
    assert_eq!(all, [1, 2, 3, 4], "every root ran");

    for extra in [&["--parallel", "1"][..], &[]] {
        let world = World::new();
        let topology = world.topology(&[Some(None); 4]);
        let epic = world.epic(&[true, false, false, false]);
        let output = world.run(&topology, &epic, extra, Some(4));
        world.assert_success(&output);
        let ev = events(&output);
        assert!(
            named(&ev, "fleet_worker_started").is_empty(),
            "the serial loop: {ev:?}"
        );
        assert_eq!(
            peak(&ev, "topology_worker_admit", "delegation_completed"),
            1,
            "{extra:?}"
        );
        assert_eq!(
            sections_of(&ev, "distillate_written"),
            [1, 2, 3, 4],
            "{extra:?}: file order"
        );
    }
}

/// AC2 — fifty declared roots at N = 50: every task completes exactly once. Elapsed time and the
/// workload are recorded, not bounded.
#[test]
fn fifty_complete_once() {
    if !t3_substrate::require_t3("fleet fifty-way fan-out") {
        return;
    }
    let world = World::new();
    let topology = world.topology(&vec![Some(None); 50]);
    let epic = world.epic(&[true; 50]);
    // Evidence only (no acceptance bound): the wall clock around the whole run.
    let began = std::time::Instant::now();
    let output = world.run(&topology, &epic, &["--parallel", "50"], Some(50));
    let elapsed = began.elapsed();
    world.assert_success(&output);
    eprintln!("fleet evidence: 50 fixture Workers, --parallel 50, elapsed {elapsed:?}");
    let ev = events(&output);

    let finished = named(&ev, "fleet_worker_finished");
    assert_eq!(finished.len(), 50, "{}", text(&output));
    let pids: std::collections::BTreeSet<i64> = finished
        .iter()
        .map(|e| e["spirit_pid"].as_i64().expect("pid"))
        .collect();
    assert_eq!(pids.len(), 50, "fifty distinct Worker subjects");
    assert!(
        finished.iter().all(|e| e["result"] == "completed"),
        "{finished:?}"
    );
    assert!(
        finished
            .iter()
            .all(|e| e.get("reason") == Some(&Value::Null)),
        "{finished:?}"
    );
    assert!(
        finished
            .iter()
            .all(|e| e.get("detail") == Some(&Value::Null)),
        "{finished:?}"
    );

    // The expected task ids are the delegations the log recorded; each is finished once.
    let assigns = world.rows(KIND_TASK_ASSIGN);
    let expected: std::collections::BTreeSet<String> =
        assigns.iter().map(|(frame, _, _)| frame.clone()).collect();
    assert_eq!(expected.len(), 50, "fifty distinct delegations");
    let done: Vec<String> = finished
        .iter()
        .map(|e| {
            e["task_id"]
                .as_str()
                .expect("task id")
                .replacen("delegation:", "", 1)
                .replace(':', "")
        })
        .collect();
    let done_set: std::collections::BTreeSet<String> = done.iter().cloned().collect();
    assert_eq!(done.len(), done_set.len(), "no task finished twice");
    assert_eq!(done_set, expected, "no missing or foreign task");
    // Durable terminal evidence: one distillate per Worker pid, one completion per delegation.
    let distillates = world.rows(KIND_DISTILLATE);
    let producers: std::collections::BTreeSet<i64> = distillates.iter().map(|r| r.1).collect();
    assert_eq!(
        (distillates.len(), producers),
        (50, pids),
        "one distillate per Worker subject"
    );
    assert!(world.rows(KIND_TASK_COMPLETE).len() >= 50);
}

/// AC3 — a dependent released after out-of-order finishes carries ITS predecessor's
/// distillate, not an interleaved sibling's.
#[test]
fn dependent_receives_its_predecessor() {
    if !t3_substrate::require_t3("fleet dependent input") {
        return;
    }
    let world = World::new();
    // Section 1 is a slow root; 2 follows 1 (unmarked); 3 is a fast root beside them.
    let topology = world.topology(&[Some(Some(SLOW)), Some(None), Some(None)]);
    let epic = world.epic(&[true, false, true]);
    let output = world.run(&topology, &epic, &["--parallel", "3"], Some(3));
    world.assert_success(&output);
    let ev = events(&output);
    // Out-of-order finish: 3 ends and is distilled while 1 still runs; 2 launches only after 1
    // is distilled, never earlier.
    assert!(index_of(&ev, "fleet_worker_finished", 3) < index_of(&ev, "fleet_worker_finished", 1));
    assert!(index_of(&ev, "distillate_written", 3) < index_of(&ev, "distillate_written", 1));
    assert!(index_of(&ev, "distillate_written", 1) < index_of(&ev, "fleet_worker_started", 2));
    assert!(index_of(&ev, "fleet_worker_started", 3) < index_of(&ev, "distillate_written", 1));

    let digest = |section| {
        let e = &ev[index_of(&ev, "distillate_written", section)];
        (
            e["digest_frame_id"].as_str().expect("digest").to_owned(),
            e["producer_pid"].as_i64(),
        )
    };
    let (d1, p1) = digest(1);
    let (d3, p3) = digest(3);
    assert_ne!((&d1, p1), (&d3, p3));
    let (_, _, second) = assign_of(&world, 2);
    let carried = &second["TaskAssign"]["prior_distillate_ref"];
    assert_eq!(
        hex_of_array(&carried["digest_frame_id"]),
        d1,
        "the predecessor's digest: {carried}"
    );
    assert_ne!(
        hex_of_array(&carried["digest_frame_id"]),
        d3,
        "never the sibling's"
    );
    // The referenced row is a Distillate produced by section 1's own Worker subject.
    let producer = world
        .rows(KIND_DISTILLATE)
        .into_iter()
        .find(|(frame, _, _)| *frame == d1)
        .expect("section 1's distillate row")
        .1;
    assert_eq!(Some(producer), p1);
    for root in [1, 3] {
        let (_, _, payload) = assign_of(&world, root);
        assert!(
            payload["TaskAssign"]["prior_distillate_ref"].is_null(),
            "root {root}: {payload}"
        );
    }
}

/// Fail closed — a predecessor with no usable distillate leaves its dependent unlaunched; the run
/// fails typed and accounts for the Workers already started.
#[test]
fn failure_stops_dependents() {
    if !t3_substrate::require_t3("fleet failed predecessor") {
        return;
    }
    let world = World::new();
    // 1 (root) exits non-zero; 2 follows 1; 3 is a slow root already running beside it.
    let topology = world.topology(&[Some(Some(FAILS)), Some(None), Some(Some(SLOW))]);
    let epic = world.epic(&[true, false, true]);
    let output = world.run(&topology, &epic, &["--parallel", "3"], Some(3));
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("section 1 (not_completed:process_crash"),
        "{}",
        text(&output)
    );
    let ev = events(&output);
    let failed = named(&ev, "fleet_worker_finished")
        .into_iter()
        .find(|event| event["section"] == 1)
        .expect("failed worker finished event");
    assert_eq!(failed["result"], "not_completed:process_crash");
    assert_eq!(failed["reason"], "not_completed:process_crash");
    assert_eq!(failed.get("detail"), Some(&Value::Null));
    let started = sections_of(&ev, "fleet_worker_started");
    assert!(
        !started.contains(&2),
        "the dependent never reached a Worker: {started:?}"
    );
    let drained = named(&ev, "fleet_drained");
    assert_eq!(drained.len(), 1, "{ev:?}");
    assert_eq!(drained[0]["sections_not_started"], serde_json::json!([2]));
    // The started sibling is accounted for, and no frame was ever assigned for section 2.
    assert!(
        sections_of(&ev, "fleet_worker_finished").contains(&3),
        "{ev:?}"
    );
    let goals: Vec<String> = world
        .rows(KIND_TASK_ASSIGN)
        .iter()
        .filter_map(|(_, _, p)| p["TaskAssign"]["goal"].as_str().map(str::to_owned))
        .collect();
    assert!(
        goals.iter().all(|g| !g.contains("### Story 2: ")),
        "{goals:?}"
    );
}

/// Refusals fire before any Worker exists, so these run everywhere.
#[test]
fn parallel_is_refused_before_any_worker_exists() {
    let world = World::new();
    let epic = world.epic(&[true, true]);
    let topology = world.topology(&[Some(None), Some(None)]);
    // A hostless entry between two Workers: no overlapping block.
    let split = world.topology(&[Some(None), None, Some(None)]);
    for (topology, epic, extra, needle) in [
        (&topology, &epic, &["--parallel", "0"][..], "--parallel"),
        (
            &topology,
            &epic,
            &["--parallel", "2", "--parallel", "3"][..],
            "twice",
        ),
        (&split, &epic, &["--parallel", "2"][..], "hostless entry"),
    ] {
        let output = world.run(topology, epic, extra, None);
        assert!(!output.status.success(), "{extra:?}: {}", text(&output));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(needle), "{extra:?}: {}", text(&output));
        let ev = events(&output);
        assert!(
            named(&ev, "fleet_worker_started").is_empty(),
            "{extra:?}: {ev:?}"
        );
        assert!(
            world.rows(KIND_TASK_ASSIGN).is_empty(),
            "{extra:?}: a frame was assigned"
        );
    }
    let output = world.with_failure_diagnostic(
        world
            .command()
            .args(["run"])
            .arg(&topology)
            .args(["--parallel", "2", "--once"])
            .output()
            .expect("execute maos"),
    );
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("--epic"),
        "{}",
        text(&output)
    );
}
