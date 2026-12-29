#![forbid(unsafe_code)]

//! Epic 37 release journey — `evidence_anchor_37` (story 37.10). Verification only.
//!
//! A real `maos serve` against litewitness, the pinned reference witness (operator ruling OD-1 A), under an
//! ssh-agent that holds its key:
//!
//! 1. the witness cosigns the Host's head; the export says so and verifies under an auditor's policy, also with
//!    `--witnessed-after`;
//! 2. the witness stopped: the export is `not externally witnessed` and fails the policy;
//! 3. the witness back: the next export is witnessed again;
//! 4. a shorter bundle against the Host-signed larger note is `truncated_tail`;
//! 5. one row is exported as an inclusion proof that `verify.py` and torchwood both read;
//! 6. the audit directory is restored to the first witnessed head: the witness refuses the refresh, the export
//!    names its claim, and the bundle does not pass for current.
//!
//! Prerequisites on `PATH`, built by the CI step from the pinned modules, never here: `litewitness`,
//! `witnessctl` (torchwood v0.11.0) and `tlogproof` (`tools/tlog-proof-reader`), with `ssh-agent`, `ssh-add`,
//! `ssh-keygen` and `python3`; `maos` and `maosctl` in the selected `target/debug`. With
//! `MAOS_JOURNEY_EVIDENCE_OUT` set, the cases are left under its `anchor/` for the clean-room job.

#[path = "support/binaries.rs"]
mod binaries;

use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use maos_journey_test::host::{text, workspace_root, Binaries, Host};
use maos_journey_test::wait_until;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};

const CASSETTE: &str = "crates/maos-journey-test/cassettes/j0/shell-intro.json";
const KEY_ENV: &str = "MAOS_AUDIT_KEY";
const OUT_ENV: &str = "MAOS_JOURNEY_EVIDENCE_OUT";
const WITNESS: &str = "witness.journey.example/w1";

fn run(command: &mut Command) -> Output {
    let out = command.output().unwrap_or_else(|error| {
        panic!("{command:?}: {error} (the journey's tools must be on PATH; see this file's head)")
    });
    assert!(out.status.success(), "{command:?}: {}", text(&out));
    out
}

struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// litewitness with its key in an ssh-agent of its own.
struct Witness {
    dir: PathBuf,
    port: u16,
    fingerprint: String,
    _agent: Killed,
    server: Option<Killed>,
}

impl Witness {
    fn new(dir: &Path, origin: &str, host_vkey: &str) -> Self {
        std::fs::create_dir_all(dir).expect("witness dir");
        let key = dir.join("key");
        run(Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&key));
        let listed = run(Command::new("ssh-keygen").arg("-lf").arg(&key));
        let fingerprint = String::from_utf8_lossy(&listed.stdout)
            .split_whitespace()
            .nth(1)
            .expect("a fingerprint")
            .to_owned();
        let socket = dir.join("agent.sock");
        let agent = Killed(
            Command::new("ssh-agent")
                .args(["-D", "-a"])
                .arg(&socket)
                .stdout(Stdio::null())
                .spawn()
                .expect("ssh-agent is on PATH"),
        );
        assert!(wait_until(10, "the agent socket", || socket.exists()));
        run(Command::new("ssh-add")
            .arg(&key)
            .env("SSH_AUTH_SOCK", &socket));
        let db = dir.join("witness.db");
        run(Command::new("witnessctl")
            .args(["add-log", "-db"])
            .arg(&db)
            .args(["-origin", origin]));
        run(Command::new("witnessctl")
            .args(["add-key", "-db"])
            .arg(&db)
            .args(["-origin", origin, "-key", host_vkey]));
        // A free port, released for the witness to take.
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .expect("a port")
            .port();
        Self {
            dir: dir.to_path_buf(),
            port,
            fingerprint,
            _agent: agent,
            server: None,
        }
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Start the server and return its verifier key, as it prints it.
    fn start(&mut self) -> String {
        let mut child = Command::new("litewitness")
            .args(["-name", WITNESS, "-db"])
            .arg(self.dir.join("witness.db"))
            .arg("-ssh-agent")
            .arg(self.dir.join("agent.sock"))
            .args(["-listen", &format!("127.0.0.1:{}", self.port)])
            .args(["-key", &self.fingerprint])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("litewitness is on PATH");
        let log = BufReader::new(child.stderr.take().expect("stderr"));
        let (send, receive) = mpsc::channel();
        // Keeps draining, so the witness never blocks on a full pipe.
        std::thread::spawn(move || {
            for line in log.lines().map_while(Result::ok) {
                if let Some((_, rest)) = line.split_once("vkeys=") {
                    let vkey = rest.trim_matches('"').split_whitespace().next();
                    let _ = send.send(vkey.unwrap_or_default().to_owned());
                }
            }
        });
        self.server = Some(Killed(child));
        let vkey = receive
            .recv_timeout(Duration::from_secs(20))
            .expect("litewitness prints its verifier key");
        assert!(
            wait_until(20, "the witness listening", || {
                std::net::TcpStream::connect(("127.0.0.1", self.port)).is_ok()
            }),
            "litewitness never listened"
        );
        vkey
    }

    fn stop(&mut self) {
        self.server = None;
    }
}

struct Journey {
    host: Host,
    binaries: Binaries,
    key: PathBuf,
    work: PathBuf,
    cases: PathBuf,
}

fn read_only(path: &Path) -> Option<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("dir");
    for entry in std::fs::read_dir(from).expect("read").flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().expect("type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else if entry.file_type().expect("type").is_file() {
            std::fs::copy(entry.path(), target).expect("copy");
        }
    }
}

impl Journey {
    fn ctl(&self, args: &[&str]) -> Output {
        self.host
            .command(&self.binaries.maosctl)
            .env(KEY_ENV, &self.key)
            .args(args)
            .output()
            .expect("maosctl runs")
    }

    /// Wait for the door as well as the store: before the door listens `maosctl` answers offline, and an
    /// offline export asks no witness.
    fn boot(&mut self) {
        self.host.boot();
        let host = &self.host;
        let journal = host.journal_path();
        assert!(
            wait_until(40, "the cast, the door and the evidence store", || {
                let agents = host.agents();
                agents.len() == 2
                    && agents.iter().all(|(_, state)| state == "Running")
                    && read_only(&journal)
                        .and_then(|c| {
                            c.query_row("SELECT backfill_done FROM tlog_state", [], |r| {
                                r.get::<_, i64>(0)
                            })
                            .ok()
                        })
                        .is_some_and(|done| done == 1)
            }),
            "the Host never came up:\n{}",
            host.stderr()
        );
    }

    fn plant(&self, count: usize) -> i64 {
        let conn = Connection::open(self.host.journal_path()).expect("the live log");
        conn.busy_timeout(Duration::from_secs(30)).expect("timeout");
        for n in 0..count {
            conn.execute(
                "INSERT INTO transparency_log
                    (frame_id, timestamp_ns, spirit_pid, from_spirit_id, to_spirit_id, boot_nonce,
                     capability_token, kind, intent, correlation_id, payload_redacted, origin)
                 VALUES (randomblob(16), CAST(strftime('%s','now') AS INTEGER) * 1000000000, 0,
                         'journey', '', 0, NULL, 3, 'journey.row', NULL, ?1, 1)",
                [format!("row {n}").as_bytes()],
            )
            .expect("plant a row");
        }
        conn.last_insert_rowid()
    }

    /// Export through the door; the bundle and the printed summary.
    fn export(&self, name: &str) -> (PathBuf, Value) {
        let out = self.work.join(name);
        let output = self.ctl(&["audit", "export-evidence", "--out", &out.to_string_lossy()]);
        assert!(output.status.success(), "export {name}: {}", text(&output));
        let report = serde_json::from_slice(&output.stdout).expect("the export prints JSON");
        (out, report)
    }

    /// Verify with `flags` and leave the case for the clean room. `flags` name files of the case directory.
    fn case(
        &self,
        name: &str,
        bundle: Option<&Path>,
        files: &[(&str, &Path)],
        flags: &[&str],
    ) -> (i32, Value) {
        let case = self.cases.join(name);
        std::fs::create_dir_all(&case).expect("case dir");
        for (as_name, from) in files {
            std::fs::copy(from, case.join(as_name)).expect("case file");
        }
        let mut args: Vec<String> = Vec::new();
        if let Some(bundle) = bundle {
            copy_tree(bundle, &case.join("bundle"));
            args.push("bundle".to_owned());
        }
        args.extend(flags.iter().map(|f| (*f).to_owned()));
        let out = Command::new("python3")
            .arg(workspace_root().join("tools/verify-evidence/verify.py"))
            .args(&args)
            .arg("--json")
            .current_dir(&case)
            .output()
            .expect("python3 runs");
        let shown = String::from_utf8_lossy(&out.stdout).into_owned();
        let verdict: Value =
            serde_json::from_str(&shown).unwrap_or_else(|_| panic!("case {name}: {}", text(&out)));
        let exit = out.status.code().expect("status");
        std::fs::write(case.join("args"), args.join("\n") + "\n").expect("args");
        std::fs::write(
            case.join("expected.json"),
            json!({ "exit": exit, "classes": verdict["classes"], "witness": verdict["witness"] })
                .to_string(),
        )
        .expect("expected");
        (exit, verdict)
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs()
}

fn classes(verdict: &Value) -> Vec<&str> {
    verdict["classes"]
        .as_array()
        .expect("classes")
        .iter()
        .filter_map(Value::as_str)
        .collect()
}

#[test]
fn evidence_anchor_37() {
    let root = workspace_root();
    let binaries = Binaries {
        maos: PathBuf::from(binaries::resolve("maos", option_env!("CARGO_BIN_EXE_maos"))),
        maosctl: PathBuf::from(binaries::resolve("maosctl", None)),
    };
    let mut host = Host::new(binaries.clone(), root.join(CASSETTE), "");
    let key = host.dir.join("audit.key");
    let keygen = host.ctl(&["audit", "keygen", "--output", &key.to_string_lossy()]);
    assert!(keygen.status.success(), "keygen: {}", text(&keygen));
    // One checkpoint a day: heads are signed at boot and by an export, so what is witnessed is what was exported.
    let base = "audit_checkpoint_interval_secs = 86400\n";
    host.write_config_with(base, "");
    host.set_boot_env(KEY_ENV, &key.to_string_lossy());
    let work = host.dir.join("work");
    std::fs::create_dir_all(&work).expect("work");
    let cases = std::env::var_os(OUT_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| host.dir.join("cases"))
        .join("anchor");
    let mut j = Journey {
        host,
        binaries,
        key,
        work,
        cases,
    };

    // The origin and the Host's verifier key exist only once the Host has run.
    j.boot();
    j.host.stop();
    let log_id: Vec<u8> = read_only(&j.host.journal_path())
        .expect("reader")
        .query_row("SELECT log_id FROM tlog_state", [], |r| r.get(0))
        .expect("log id");
    let log_id: String = log_id.iter().map(|b| format!("{b:02x}")).collect();
    let origin = format!("maos/tlog/v1/{log_id}");
    let trust = j.work.join("trust.json");
    let made = j.ctl(&[
        "audit",
        "trust-file",
        "--log-id",
        &log_id,
        "--output",
        &trust.to_string_lossy(),
    ]);
    assert!(made.status.success(), "trust-file: {}", text(&made));
    let pins: Value = serde_json::from_slice(&std::fs::read(&trust).expect("trust")).expect("json");
    let host_vkey = pins["keys"]
        .as_array()
        .expect("keys")
        .iter()
        .find(|k| {
            k["use"]
                .as_array()
                .is_some_and(|u| u.contains(&json!("checkpoint")))
        })
        .and_then(|k| k["vkey"].as_str())
        .expect("the checkpoint key")
        .to_owned();

    let mut witness = Witness::new(&j.host.dir.join("witness"), &origin, &host_vkey);
    let witness_vkey = witness.start();
    let url = witness.url();
    j.host.write_config_with(
        &format!(
            "{base}audit_witnesses = ['{WITNESS} {witness_vkey} {url}']\naudit_witness_interval_secs = 10\n\
             audit_witness_timeout_secs = 5\naudit_witness_export_wait_secs = 30\n\
             outbound_private = ['witness={url}']\n"
        ),
        "",
    );
    let policy = j.work.join("policy.txt");
    std::fs::write(&policy, format!("witness w1 {witness_vkey}\nquorum w1\n")).expect("policy");
    let with_policy = ["--trust", "trust.json", "--witness-policy", "policy.txt"];
    let files: [(&str, &Path); 2] = [("trust.json", &trust), ("policy.txt", &policy)];

    // 1. Witnessed.
    let started = now_secs().to_string();
    j.boot();
    j.plant(10);
    let (a, report) = j.export("a");
    assert_eq!(
        report["witness"],
        "externally witnessed",
        "{report}\n{}",
        j.host.stderr()
    );
    let (exit, verdict) = j.case("witnessed", Some(&a), &files, &with_policy);
    assert_eq!(
        (exit, &verdict["witness"]),
        (0, &json!("externally witnessed")),
        "{verdict}"
    );
    let fresh = [with_policy.as_slice(), &["--witnessed-after", &started]].concat();
    let (exit, verdict) = j.case("witnessed-after", Some(&a), &files, &fresh);
    assert_eq!(exit, 0, "{verdict}");

    // The audit directory as it stood at that head, for step 6.
    j.host.stop();
    let audit = j
        .host
        .journal_path()
        .parent()
        .expect("audit dir")
        .to_path_buf();
    let kept = j.work.join("audit-at-a");
    copy_tree(&audit, &kept);
    j.boot();

    // 2. The witness is gone.
    witness.stop();
    j.plant(40);
    let (b, report) = j.export("b");
    assert_eq!(report["witness"], "not externally witnessed", "{report}");
    let (exit, verdict) = j.case("witness-gone", Some(&b), &files, &with_policy);
    assert_eq!(exit, 1, "{verdict}");
    assert!(classes(&verdict).contains(&"witness_quorum"), "{verdict}");
    let (exit, verdict) = j.case(
        "witness-gone-no-policy",
        Some(&b),
        &files[..1],
        &["--trust", "trust.json"],
    );
    assert_eq!(
        (exit, &verdict["witness"]),
        (0, &json!("not externally witnessed")),
        "{verdict}"
    );

    // 3. The witness is back.
    witness.start();
    let row = j.plant(10);
    let back = now_secs().to_string();
    let (c, report) = j.export("c");
    assert_eq!(
        report["witness"],
        "externally witnessed",
        "{report}\n{}",
        j.host.stderr()
    );
    let (exit, verdict) = j.case("witness-back", Some(&c), &files, &fresh);
    assert_eq!(exit, 0, "{verdict}");

    // 4. The shorter bundle against the Host-signed larger note.
    let larger = c.join("checkpoint.note");
    let (exit, verdict) = j.case(
        "truncated-tail",
        Some(&a),
        &[files[0], files[1], ("larger.note", &larger)],
        &[
            with_policy.as_slice(),
            &["--witness-checkpoint", "larger.note"],
        ]
        .concat(),
    );
    assert_eq!(exit, 1, "{verdict}");
    assert!(classes(&verdict).contains(&"truncated_tail"), "{verdict}");

    // 5. One row, read by the standalone verifier and by torchwood.
    let proof = j.work.join("row.tlog-proof");
    let out = j.ctl(&[
        "audit",
        "inclusion-proof",
        "--insertion-id",
        &row.to_string(),
        "--out",
        &proof.to_string_lossy(),
    ]);
    assert!(out.status.success(), "inclusion-proof: {}", text(&out));
    let (exit, verdict) = j.case(
        "inclusion-proof",
        None,
        &[files[0], files[1], ("row.tlog-proof", &proof)],
        &[
            with_policy.as_slice(),
            &["--inclusion-proof", "row.tlog-proof"],
        ]
        .concat(),
    );
    assert_eq!(
        (exit, &verdict["witness"]),
        (0, &json!("externally witnessed")),
        "{verdict}"
    );
    run(Command::new("tlogproof").args([&proof, &trust, &policy]));

    // 6. Cut back to the head of step 1, which the witness has left behind.
    j.host.stop();
    std::fs::remove_dir_all(&audit).expect("remove");
    copy_tree(&kept, &audit);
    j.boot();
    let (d, report) = j.export("d");
    assert_eq!(
        report["witnesses"][0]["refresh"],
        "witness_claims_ahead",
        "{report}\n{}",
        j.host.stderr()
    );
    let current = [with_policy.as_slice(), &["--witnessed-after", &back]].concat();
    let (exit, verdict) = j.case("cut-back", Some(&d), &files, &current);
    assert_eq!(exit, 1, "{verdict}");
    assert!(
        classes(&verdict)
            .iter()
            .any(|c| matches!(*c, "witness_quorum" | "witness_stale")),
        "{verdict}"
    );
    j.host.stop();
}
