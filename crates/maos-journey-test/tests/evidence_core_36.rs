#![forbid(unsafe_code)]

//! Epic 36 exit journey — `evidence_core_36` (story 36.3, contract `epic_exit`, rulings r10 and n1 to n3).
//!
//! ONE test, ONE home. A real `maos serve` over a throw-away home runs its standing cast under
//! strict replay: no paid call, no network. `hello-spirit` is a `rust-inproc` class only `maos shell`
//! admits, so (OD-11) a real `maos shell` runs it on the SAME home under the J0 cassette between two
//! serve boots: its lifecycle rows and the halt it raises go to the same log, are signed by the next
//! head, and the `fresh` bundle is asserted to hold them. Every step below is a real process or the
//! production adapter over the Host's own files:
//!
//! 1. the Host boots; its evidence store is activated before its first row, so the log is a fresh
//!    one (`leaf_count_at_backfill` 0);
//! 2. `audit rotate` through the door verb, twice: two sealed segments (two generations);
//! 3. a row naming a principal in a sealed segment and one that no head covers yet, both scrubbed by
//!    `maosctl forget`: a scrub of a leafed row and of a row not yet leafed;
//! 4. an export raced by a scrub: it ends in a verifying bundle or a typed refusal, and no public
//!    partial bundle remains;
//! 5. `export-evidence` and `trust-file`: the fresh Host's bundle (verifier exit 0 at 100%), and the
//!    same bundle without `checkpoint.note` (exit 1, `evidence_required_missing`);
//! 6. the simulated-clock two-generation expiry, run by the production adapter over the stopped
//!    Host's files, then an export that carries both expired ranges (exit 0);
//! 7. downgrade, mutate, upgrade: a writer that does not know the interlock replaces a covered row;
//!    the next export is refused `evidence_store_diverged` and `new-origin` ends it;
//! 8. the export of the log activated over existing rows, with the two expired segments as gaps (exit 3).
//!
//! 9. (story 36.4, step 5b, which runs after step 5) a second export with `--since` the head the
//!    auditor saved before the scrubs: the clean-room verifier, given that note with
//!    `--consistent-with`, says `consistent`; given a note of the same size and origin signed over
//!    another root (a planted rewrite) it says `inconsistent_head`.
//!
//! 36.5 runs the whole journey on the final tree. When `MAOS_JOURNEY_EVIDENCE_OUT` names a directory,
//! each case (bundle, trust file, expected verdict, and for the two extension cases the note the
//! auditor supplies as `consistent-with.note`) is left there for the `evidence-clean-room` CI job,
//! which verifies them again in `--network=none` containers. Prerequisites are PREBUILT, never built here:
//! `maos` and `maosctl` in the selected `target/debug`.
//!
//! Where the story's wording could not be met as written: the rows that name a principal are appended
//! by the test through the same `INSERT` the Host uses (the J0 cassette answers one message; a message
//! that carries a principal would not replay), and one erasure is of a row the Host wrote itself
//! (`provider.ollama:...`, scrubbed by `forget --principal ollama`); the simulated clock is the `now`
//! argument of the production `expire_segments`, because a real `maos serve` reads the real clock and
//! its floor is 184 days.

#[path = "support/binaries.rs"]
mod binaries;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

use maos_audit::host_signer::HostEvidenceSigner;
use maos_cli::audit_rotation::DaemonSealer;
use maos_iac::adapter::transparency_log::{
    EvidenceMode, EvidenceStart, Stop, TransparencyLogAdapter,
};
use maos_journey_test::host::{text, workspace_root, Binaries, Host};
use maos_journey_test::{run_bounded, wait_until, AuditDb, JourneyWorld, Pty};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};

const CASSETTE: &str = "crates/maos-journey-test/cassettes/j0/shell-intro.json";
const KEY_ENV: &str = "MAOS_AUDIT_KEY";
const OUT_ENV: &str = "MAOS_JOURNEY_EVIDENCE_OUT";
const PRINCIPAL_LEAFED: &str = "journey.leafed@example.org";
const PRINCIPAL_UNLEAFED: &str = "journey.unleafed@example.org";
const PRINCIPAL_RACED: &str = "journey.raced@example.org";
const BANNER: &str = "maos shell — type @hello-spirit <msg>  (Ctrl-D to exit)";
const HELLO_MESSAGE: &str = "@hello-spirit refactor src/main.rs to be more idiomatic";
const DAY_NS: u64 = 86_400_000_000_000;
const FULL: &str = "100.0000";

struct Journey {
    host: Host,
    binaries: Binaries,
    key: PathBuf,
    cases: PathBuf,
    work: PathBuf,
}

fn read_only(host: &Host) -> Connection {
    let conn = Connection::open_with_flags(
        host.journal_path(),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .expect("the audit store opens read-only");
    conn.busy_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    conn
}

fn count(host: &Host, sql: &str) -> i64 {
    read_only(host)
        .query_row(sql, [], |r| r.get(0))
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

/// Every `row` record of a directory bundle with its payload decoded (a BLOB is base64, a TEXT
/// value `{text_hex}`).
fn bundle_rows(bundle: &Path) -> Vec<(Value, Vec<u8>)> {
    use base64::Engine;
    let text = std::fs::read_to_string(bundle.join("rows.jsonl")).expect("rows.jsonl");
    text.lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("a row line"))
        .filter(|record| record["t"] == "row")
        .map(|record| {
            let payload = match &record["payload"] {
                Value::String(encoded) => base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .expect("base64 payload"),
                Value::Object(object) => {
                    hex::decode(object["text_hex"].as_str().expect("text_hex"))
                        .expect("hex payload")
                }
                _ => Vec::new(),
            };
            (record, payload)
        })
        .collect()
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("create");
    for entry in std::fs::read_dir(from).expect("read dir") {
        let entry = entry.expect("entry");
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy");
        }
    }
}

impl Journey {
    /// `maosctl args` under the Host's world and the operator audit key.
    fn ctl(&self, args: &[&str]) -> Output {
        self.host
            .command(&self.binaries.maosctl)
            .env(KEY_ENV, &self.key)
            .args(args)
            .output()
            .expect("maosctl runs")
    }

    fn boot(&mut self) {
        self.host.boot();
        let host = &self.host;
        assert!(
            wait_until(40, "the cast and the evidence store", || {
                let agents = host.agents();
                agents.len() == 2
                    && agents.iter().all(|(_, state)| state == "Running")
                    && Connection::open_with_flags(
                        host.journal_path(),
                        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
                    )
                    .and_then(|c| {
                        c.query_row("SELECT backfill_done FROM tlog_state", [], |r| {
                            r.get::<_, i64>(0)
                        })
                    })
                    .is_ok_and(|done| done == 1)
            }),
            "the Host never came up with its evidence store active (agents {:?}, tlog_state {:?})\n{}",
            self.host.agents(),
            Connection::open_with_flags(
                self.host.journal_path(),
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .and_then(|c| c.query_row("SELECT backfill_done FROM tlog_state", [], |r| r.get::<_, i64>(0))),
            self.host.stderr()
        );
    }

    /// A real `maos shell` over THIS home runs `hello-spirit` under the J0 cassette (no paid call):
    /// the Host is stopped, the shell appends the Spirit's own rows to the same log, the halt it
    /// raises is resolved over the shell's door, and EOF unloads the Spirit. Returns the halt id.
    fn hello_spirit_session(&mut self) -> String {
        self.host.stop();
        let maos = self.binaries.maos.to_string_lossy().into_owned();
        let maosctl = self.binaries.maosctl.to_string_lossy().into_owned();
        let world = JourneyWorld::builder()
            .audit(AuditDb::temp())
            .cassette(&workspace_root().join(CASSETTE).to_string_lossy())
            .env("MAOS_INFERENCE_MODE", "replay")
            .env("MAOS_HOME", &self.host.home.to_string_lossy())
            .build();
        let pty = Pty::spawn(&maos, &world);
        assert!(
            pty.wait_for_screen(&[BANNER], std::time::Duration::from_secs(20)),
            "the shell never showed its banner:\n{}",
            pty.screen().text()
        );
        assert!(
            wait_until(30, "hello-spirit Running", || {
                let out = run_bounded(
                    &world,
                    &maosctl,
                    &["spirit", "inspect", "hello-spirit"],
                    &[],
                    60,
                    "inspect",
                );
                out.code == Some(0) && out.stdout.contains("lifecycle_state: Running")
            }),
            "hello-spirit never ran:\n{}",
            pty.screen().text()
        );
        pty.send_line(HELLO_MESSAGE);
        assert!(
            pty.wait_for_screen(
                &["[HALT task.acceptance_criterion.ambiguous]"],
                std::time::Duration::from_secs(20)
            ),
            "no halt line:\n{}",
            pty.screen().text()
        );
        let screen = pty.screen().text().to_string();
        let start = screen.find("halt ").expect("the halt line renders") + "halt ".len();
        let halt_id: String = screen[start..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        assert_eq!(halt_id.len(), 26, "a ULID: {screen}");
        let resolve = run_bounded(
            &world,
            &maosctl,
            &[
                "halt",
                "resolve",
                &halt_id,
                "--spirit",
                "hello-spirit",
                "--kind",
                "provided-context",
                "--text",
                "idiomatic = clippy-clean, no unwrap",
            ],
            &[],
            60,
            "halt resolve",
        );
        assert_eq!(
            resolve.code,
            Some(0),
            "{}\n{}",
            resolve.stdout,
            resolve.stderr
        );
        assert!(
            pty.wait_for_screen(
                &["Hello! I am the MAOS hello-spirit reference implementation."],
                std::time::Duration::from_secs(20)
            ),
            "the Spirit did not proceed:\n{}",
            pty.screen().text()
        );
        pty.send_eof();
        let status = pty.wait().expect("the shell exits");
        assert!(status.success(), "the shell exits 0");
        halt_id
    }

    /// Rows a Host component would append: kind 3, kernel-visible origin, the given body.
    fn plant(&self, bodies: &[String]) {
        let conn = Connection::open(self.host.journal_path()).expect("the live log");
        conn.busy_timeout(std::time::Duration::from_secs(30))
            .unwrap();
        for body in bodies {
            conn.execute(
                "INSERT INTO transparency_log
                    (frame_id, timestamp_ns, spirit_pid, from_spirit_id, to_spirit_id, boot_nonce,
                     capability_token, kind, intent, correlation_id, payload_redacted, origin)
                 VALUES (randomblob(16), CAST(strftime('%s','now') AS INTEGER) * 1000000000, 0,
                         'journey', '', 0, NULL, 3, 'journey.row', NULL, ?1, 1)",
                [body.as_bytes()],
            )
            .expect("plant a row");
        }
    }

    fn segments(&self) -> i64 {
        count(&self.host, "SELECT count(*) FROM transparency_log_segments")
    }

    /// `audit rotate` through the door until one more segment exists.
    fn rotate(&self) {
        let want = self.segments() + 1;
        assert!(
            wait_until(90, "a sealed segment", || {
                let out = self.ctl(&["audit", "rotate"]);
                assert!(out.status.success(), "audit rotate: {}", text(&out));
                self.segments() >= want
            }),
            "the rotation sealed nothing\n{}",
            self.host.stderr()
        );
    }

    fn export(&self, name: &str) -> (Output, PathBuf) {
        let out = self.work.join(name);
        let output = self.ctl(&["audit", "export-evidence", "--out", &out.to_string_lossy()]);
        (output, out)
    }

    fn export_ok(&self, name: &str) -> PathBuf {
        let (output, out) = self.export(name);
        assert!(output.status.success(), "export {name}: {}", text(&output));
        let report: Value = serde_json::from_slice(&output.stdout).expect("the export prints JSON");
        assert!(
            report["warning"].as_str().is_some_and(
                |w| w.contains("five committed columns") && w.contains("forget completion row")
            ),
            "the export warns: {report}"
        );
        assert!(!out.with_extension("partial").exists());
        out
    }

    /// The trust file of this Host's current origin, written beside the bundle, not in it.
    fn trust(&self, bundle: &Path, name: &str) -> PathBuf {
        let index: Value =
            serde_json::from_slice(&std::fs::read(bundle.join("evidence.json")).expect("index"))
                .expect("index json");
        let log_id = index["origin"]
            .as_str()
            .and_then(|o| o.strip_prefix("maos/tlog/v1/"))
            .expect("an origin")
            .to_owned();
        let path = self.work.join(format!("{name}-trust.json"));
        let out = self.ctl(&[
            "audit",
            "trust-file",
            "--log-id",
            &log_id,
            "--output",
            &path.to_string_lossy(),
        ]);
        assert!(out.status.success(), "trust-file: {}", text(&out));
        path
    }

    /// The standalone verifier; `earlier` is a head note the auditor holds (`--consistent-with`).
    fn verify(&self, trust: &Path, bundle: &Path, earlier: Option<&Path>) -> (i32, Value, String) {
        let script = workspace_root().join("tools/verify-evidence/verify.py");
        let mut command = Command::new("python3");
        command.arg(script).arg("--trust").arg(trust).arg("--json");
        if let Some(note) = earlier {
            command.arg("--consistent-with").arg(note);
        }
        let out = command.arg(bundle).output().expect("python3 runs");
        let shown = String::from_utf8_lossy(&out.stdout).into_owned();
        let verdict = serde_json::from_str(&shown).unwrap_or(Value::Null);
        (out.status.code().expect("an exit status"), verdict, shown)
    }

    /// Verify one case and leave it for the clean room.
    fn case(&self, name: &str, bundle: &Path, trust: &Path, expected: Value) -> Value {
        self.case_with(name, bundle, trust, None, expected)
    }

    /// As [`Self::case`], with the head note the auditor supplies: verified with
    /// `--consistent-with`, the verdict's `consistency` is compared when `expected` names one, and
    /// the note is left in the case directory as `consistent-with.note`.
    fn case_with(
        &self,
        name: &str,
        bundle: &Path,
        trust: &Path,
        earlier: Option<&Path>,
        expected: Value,
    ) -> Value {
        let (exit, verdict, shown) = self.verify(trust, bundle, earlier);
        if let Some(want) = expected.get("consistency") {
            assert_eq!(&verdict["consistency"], want, "case {name}: {shown}");
        }
        assert_eq!(
            Some(exit),
            expected["exit"].as_i64().map(|e| e as i32),
            "case {name}: {shown}"
        );
        assert_eq!(
            verdict["classes"], expected["classes"],
            "case {name}: {shown}"
        );
        for share in ["of_head", "of_accounted"] {
            if let Some(want) = expected.get(share) {
                assert_eq!(
                    &verdict["shares"][share]["percent"], want,
                    "case {name} {share}: {shown}"
                );
            }
        }
        let case = self.cases.join(name);
        std::fs::create_dir_all(&case).expect("case dir");
        copy_tree(bundle, &case.join("bundle"));
        std::fs::copy(trust, case.join("trust.json")).expect("trust");
        if let Some(note) = earlier {
            std::fs::copy(note, case.join("consistent-with.note")).expect("the auditor's note");
        }
        std::fs::write(case.join("expected.json"), expected.to_string()).expect("expected");
        verdict
    }
}

/// The production adapter over the stopped Host's files, with the operator key: what an offline
/// `maosctl audit` verb and the Host itself use.
fn offline_adapter(host: &Host, key: &Path) -> (TransparencyLogAdapter, Arc<HostEvidenceSigner>) {
    let db = host.journal_path();
    let seed = maos_domain::audit_key::load_audit_key_seed(&Some(key.to_path_buf()))
        .expect("the audit key");
    let tl = TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 0x36).expect("open");
    tl.install_segment_sealer(Arc::new(DaemonSealer::new(seed, None, None)))
        .expect("sealer");
    let audit = db.parent().expect("audit dir").to_path_buf();
    let signer = Arc::new(HostEvidenceSigner::new(
        audit,
        None,
        Box::new(move || Ok(seed)),
    ));
    let recorder = Arc::clone(&signer);
    match tl
        .start_evidence(
            EvidenceMode::Attach,
            Arc::clone(&signer) as Arc<dyn maos_tlog::signer::Signer + Send + Sync>,
            &move || recorder.record_keys(),
        )
        .expect("attach")
    {
        EvidenceStart::Running { .. } => {}
        other => panic!("the evidence store did not attach: {other:?}"),
    }
    (tl, signer)
}

#[test]
fn evidence_core_36() {
    let root = workspace_root();
    let binaries = Binaries {
        maos: PathBuf::from(binaries::resolve("maos", option_env!("CARGO_BIN_EXE_maos"))),
        maosctl: PathBuf::from(binaries::resolve("maosctl", None)),
    };
    let mut host = Host::new(binaries.clone(), root.join(CASSETTE), "");
    let key = host.dir.join("audit.key");
    let keygen = host.ctl(&["audit", "keygen", "--output", &key.to_string_lossy()]);
    assert!(keygen.status.success(), "keygen: {}", text(&keygen));
    // One checkpoint a day: the Host signs at boot and then only when an export forces a head, so
    // a row planted between two exports really is not covered yet.
    host.write_config_with("audit_checkpoint_interval_secs = 86400\n", "");
    host.set_boot_env(KEY_ENV, &key.to_string_lossy());
    let work = host.dir.join("work");
    std::fs::create_dir_all(&work).expect("work dir");
    let cases = std::env::var_os(OUT_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| host.dir.join("cases"));
    std::fs::create_dir_all(&cases).expect("cases dir");
    let mut j = Journey {
        host,
        binaries,
        key,
        cases,
        work,
    };

    // 1. A real Host, a fresh log.
    j.boot();
    let backfill: String = read_only(&j.host)
        .query_row(
            "SELECT body FROM tlog_receipt WHERE kind = 'backfill'",
            [],
            |r| r.get(0),
        )
        .expect("the one backfill receipt");
    assert!(
        backfill.contains("leaf_count_at_backfill=0"),
        "a fresh Host activates before its first row, so nothing is backfilled: {backfill}\n{}",
        j.host.stderr()
    );

    // 2. Two generations of sealed segments, a principal row in the first.
    j.plant(&[
        format!("generation one names {PRINCIPAL_LEAFED}"),
        "generation one filler".to_owned(),
    ]);
    j.rotate();
    j.plant(&[
        "generation two filler".to_owned(),
        "generation two filler b".to_owned(),
    ]);
    j.rotate();
    assert_eq!(j.segments(), 2);

    // hello-spirit, for real: its own rows (admit, load, the halt it raises) go to this log.
    let halt_id = j.hello_spirit_session();
    j.boot();

    // 3. The row that is leafed, then the row no head covers, then a forget that scrubs both.
    let warmup = j.export_ok("warmup");
    assert!(warmup.join("evidence.json").is_file());
    // The auditor keeps this head, outside the bundle, before anything is scrubbed (story 36.4).
    let auditor_head = j.work.join("auditor-head-before-the-scrubs.note");
    std::fs::copy(warmup.join("checkpoint.note"), &auditor_head).expect("save the head");
    j.plant(&[format!("not yet leafed names {PRINCIPAL_UNLEAFED}")]);
    let covered_before = count(&j.host, "SELECT signed_size FROM tlog_state");
    for principal in [PRINCIPAL_LEAFED, PRINCIPAL_UNLEAFED] {
        let forget = j.ctl(&["forget", "--principal", principal]);
        assert!(
            forget.status.success(),
            "forget {principal}: {}",
            text(&forget)
        );
    }
    let scrubbed = count(&j.host, "SELECT count(*) FROM tlog_shred");
    assert!(
        scrubbed >= 1,
        "a leafed row was scrubbed, its commitment is kept (shred rows: {scrubbed}, signed size {covered_before})"
    );
    assert!(
        count(
            &j.host,
            "SELECT count(*) FROM tlog_receipt WHERE kind = 'scrub'"
        ) >= 1,
        "and its scrub is receipted"
    );

    // A row the Host wrote itself: its boot names the model provider it could not reach
    // (`provider.ollama:provider_endpoint_undeclared`, a kind 4 row with `"provider":"ollama"`).
    // The principal rows above are planted (the J0 cassette answers one message, so a message that
    // carries a principal would not replay); this erasure is of a row the Host wrote.
    //
    // A dead exporter's private partial bundle (its marker holds no flock): a forget that completes
    // removes it and says so in its answer.
    let dead = j.work.join("dead.tar.partial");
    std::fs::write(&dead, b"a payload this forget is about to scrub").expect("a dead partial");
    let exports = j
        .host
        .journal_path()
        .parent()
        .expect("audit dir")
        .join("exports");
    std::fs::create_dir_all(&exports).expect("exports dir");
    std::fs::write(
        exports.join("9-9-9.marker"),
        format!("{}\n", dead.display()),
    )
    .expect("marker");
    let before = count(&j.host, "SELECT count(*) FROM tlog_shred");
    let forget = j.ctl(&[
        "forget",
        "--principal",
        "ollama",
        "--reason",
        "journey: a row the Host wrote",
    ]);
    assert!(
        forget.status.success(),
        "forget of a Host-written row: {}",
        text(&forget)
    );
    assert!(
        count(&j.host, "SELECT count(*) FROM tlog_shred") > before,
        "the Host's own row was scrubbed and keeps its commitment"
    );
    assert!(
        !dead.exists(),
        "a forget that completes removes a dead exporter's partial bundle"
    );
    assert!(
        text(&forget).contains("export_partials_removed"),
        "and reports it: {}",
        text(&forget)
    );

    // 4. An export raced by a scrub.
    j.plant(&[format!("raced row names {PRINCIPAL_RACED}")]);
    let raced_out = j.work.join("raced");
    let exporter = j
        .host
        .command(&j.binaries.maosctl)
        .env(KEY_ENV, &j.key)
        .args(["audit", "export-evidence", "--out"])
        .arg(&raced_out)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the racing export");
    let forget = j.ctl(&["forget", "--principal", PRINCIPAL_RACED]);
    assert!(
        forget.status.success(),
        "the racing forget: {}",
        text(&forget)
    );
    let raced = exporter.wait_with_output().expect("the racing export ends");
    assert!(
        !j.work.join("raced.partial").exists(),
        "no public partial bundle remains: {}",
        text(&raced)
    );
    if raced.status.success() {
        let trust = j.trust(&raced_out, "raced");
        let (exit, _, shown) = j.verify(&trust, &raced_out, None);
        assert!(
            matches!(exit, 0 | 3),
            "a bundle that was published verifies: {shown}"
        );
    } else {
        let said = String::from_utf8_lossy(&raced.stderr).into_owned();
        assert!(
            [
                "evidence_export_raced_erasure",
                "evidence_export_erasure_open"
            ]
            .iter()
            .any(|code| said.contains(code)),
            "a raced export is refused with a typed code: {said}"
        );
        assert!(!raced_out.exists(), "a refused export published nothing");
    }

    // Two rows that stay in the live log, unscrubbed, for the whole journey.
    j.plant(&["live filler a".to_owned(), "live filler b".to_owned()]);

    // 5. The fresh Host's bundle, the trust file and the clean-room verdict.
    let fresh = j.export_ok("fresh");
    {
        let rows = bundle_rows(&fresh);
        let contains =
            |payload: &[u8], needle: &str| String::from_utf8_lossy(payload).contains(needle);
        // hello-spirit's own rows are in the bundle: its lifecycle rows and the halt it raised.
        assert!(
            rows.iter()
                .any(|(r, p)| r["kind"] == 7 && contains(p, "\"spirit_id\":\"hello-spirit\"")),
            "no lifecycle row of hello-spirit in the fresh bundle"
        );
        assert!(
            rows.iter()
                .any(|(r, p)| r["kind"] == 3 && contains(p, &halt_id)),
            "the halt hello-spirit raised ({halt_id}) is not in the fresh bundle"
        );
        // Story 36.6-B (operator ruling, 2026-12-25): rows the kernel writes for a forget after that
        // change carry no id. The `principal.forget` row names its intent and the
        // `principal.forget.intent` row names nobody, so the forgotten principals' ids are in no
        // row of the bundle, readable or as the colon-grouped hex of the principal key. Rows
        // written before the change carry the id (claim 36-3.n); this Host wrote none.
        let completions = rows
            .iter()
            .filter(|(r, _)| r["intent"] == "principal.forget")
            .count();
        assert!(
            completions >= 3,
            "one principal.forget row per forgotten principal, found {completions}"
        );
        for principal in [PRINCIPAL_LEAFED, PRINCIPAL_UNLEAFED, PRINCIPAL_RACED] {
            let grouped = principal
                .as_bytes()
                .chunks(8)
                .map(hex::encode)
                .collect::<Vec<_>>()
                .join(":");
            let mut intents: Vec<String> = rows
                .iter()
                .filter(|(_, p)| contains(p, principal) || contains(p, &grouped))
                .map(|(r, _)| r["intent"].as_str().unwrap_or_default().to_owned())
                .collect();
            intents.sort();
            assert!(
                intents.is_empty(),
                "the rows of the fresh bundle that carry {principal}: {intents:?}"
            );
        }
    }
    let trust = j.trust(&fresh, "fresh");
    let verdict = j.case(
        "fresh",
        &fresh,
        &trust,
        json!({"exit": 0, "classes": [], "of_head": FULL, "of_accounted": FULL}),
    );
    assert!(
        verdict["counts"]["scrubbed"].as_i64().unwrap_or(0) >= 1,
        "{verdict}"
    );
    // The same bundle without its checkpoint note: a typed failure, not a pass.
    let headless = j.work.join("headless");
    copy_tree(&fresh, &headless);
    std::fs::remove_file(headless.join("checkpoint.note")).expect("remove the note");
    j.case(
        "no-note",
        &headless,
        &trust,
        json!({"exit": 1, "classes": ["evidence_required_missing"]}),
    );

    // 5b. Story 36.4: this month extends last month, across the scrubs of step 3. The second export
    // names the head saved before them; the clean-room verifier, given that note, finds the proof.
    let extended = j.work.join("extended");
    let since = j.ctl(&[
        "audit",
        "export-evidence",
        "--out",
        &extended.to_string_lossy(),
        "--since",
        &auditor_head.to_string_lossy(),
    ]);
    assert!(since.status.success(), "export --since: {}", text(&since));
    for member in ["earlier.note", "consistency.json"] {
        assert!(extended.join(member).is_file(), "{member} is in the bundle");
    }
    let extended_trust = j.trust(&extended, "extended");
    // Without the flag the verifier counts nothing: the verdict is the bundle's own and says so.
    let (exit, verdict, shown) = j.verify(&extended_trust, &extended, None);
    assert_eq!(exit, 0, "{shown}");
    assert_eq!(verdict["consistency"], "not_checked", "{shown}");
    let verdict = j.case_with(
        "extended",
        &extended,
        &extended_trust,
        Some(&auditor_head),
        json!({"exit": 0, "classes": [], "of_accounted": FULL, "consistency": "consistent"}),
    );
    assert!(
        verdict["counts"]["scrubbed"].as_i64().unwrap_or(0) >= 1,
        "the scrubbed rows show as erased: {verdict}"
    );
    // A planted rewrite: a note of the same size and origin, signed over another root.
    let earlier = std::fs::read(&auditor_head).expect("the saved head");
    let parsed = maos_audit::note::Note::parse(&earlier).expect("a note");
    let mut rewritten_root = *parsed.root();
    rewritten_root[0] ^= 0xff;
    let seed =
        maos_domain::audit_key::load_audit_key_seed(&Some(j.key.clone())).expect("the audit key");
    let evidence_key =
        maos_audit::evidence_key::EvidenceKey::derive(&seed).expect("the evidence key");
    let rewritten = maos_audit::note::Note::sign(
        parsed.origin(),
        parsed.size(),
        &rewritten_root,
        &[evidence_key.signing_key()],
    )
    .expect("a signed note over another history");
    let rewritten_path = j.work.join("auditor-head-rewritten.note");
    std::fs::write(&rewritten_path, rewritten).expect("write the note");
    j.case_with(
        "extended-rewritten",
        &extended,
        &extended_trust,
        Some(&rewritten_path),
        json!({"exit": 1, "classes": ["inconsistent_head"], "consistency": "inconsistent"}),
    );

    // 6. Two generations of expiry on a simulated clock, over the stopped Host's files.
    j.host.stop();
    // A forget with no Host running is a one-shot of `maosctl`, not the door: the cleanup of a dead
    // exporter's partial bundle is the adapter's, so it happens there too.
    {
        let dead = j.work.join("dead-offline.tar.partial");
        std::fs::write(&dead, b"a payload the offline forget is about to scrub").expect("partial");
        let exports = j
            .host
            .journal_path()
            .parent()
            .expect("audit dir")
            .join("exports");
        std::fs::create_dir_all(&exports).expect("exports dir");
        std::fs::write(
            exports.join("9-9-8.marker"),
            format!("{}\n", dead.display()),
        )
        .expect("marker");
        let principal = "journey.offline@example.org";
        j.plant(&[format!("offline forget names {principal}")]);
        let forget = j.ctl(&["forget", "--principal", principal]);
        assert!(
            forget.status.success(),
            "the offline forget: {}",
            text(&forget)
        );
        assert!(
            !dead.exists(),
            "an offline forget that completes removes a dead exporter's partial bundle: {}",
            text(&forget)
        );
    }
    {
        let (tl, _signer) = offline_adapter(&j.host, &j.key);
        for _ in 0..40 {
            let report = tl.run_cycle(&|| false).expect("a covering head");
            if !matches!(report.stop, Stop::AttemptsExhausted | Stop::Interrupted) {
                break;
            }
        }
        // A year and more later: both generations are older than the 184 day floor.
        let far = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos() as u64
            + 400 * DAY_NS;
        let expired = tl
            .expire_segments(184, far)
            .expect("the simulated-clock expiry");
        assert_eq!(expired, vec![1, 2], "both generations expire");
    }
    j.boot();
    let expired_bundle = j.export_ok("expired");
    let trust = j.trust(&expired_bundle, "expired");
    let verdict = j.case(
        "expired",
        &expired_bundle,
        &trust,
        // The expired positions are accounted by their ranges and are not verified rows, so the
        // share of the head is below 100% and the share of the accounted denominator is not.
        json!({"exit": 0, "classes": [], "of_accounted": FULL}),
    );
    assert!(
        verdict["counts"]["expired"].as_i64().unwrap_or(0) >= 4,
        "{verdict}"
    );

    // 7. Downgrade, mutate, upgrade.
    j.host.stop();
    {
        let old_binary =
            Connection::open(j.host.journal_path()).expect("a writer without the interlock");
        old_binary
            .busy_timeout(std::time::Duration::from_secs(30))
            .unwrap();
        let update = old_binary.execute(
            "UPDATE transparency_log SET intent = 'x' WHERE rowid = 1",
            [],
        );
        assert!(
            update
                .as_ref()
                .is_err_and(|e| e.to_string().contains("maos_tlog_writer")),
            "the interlock stops an UPDATE: {update:?}"
        );
        // The one mutation a guard cannot stop: replace a covered row in place.
        old_binary
            .execute(
                "INSERT OR REPLACE INTO transparency_log
                    (rowid, frame_id, timestamp_ns, spirit_pid, from_spirit_id, to_spirit_id,
                     boot_nonce, capability_token, kind, intent, correlation_id, payload_redacted, origin)
                 SELECT rowid, frame_id, timestamp_ns, spirit_pid, from_spirit_id, to_spirit_id,
                        boot_nonce, capability_token, kind, intent, correlation_id,
                        X'7265706c6163656420756e646572206120646f776e6772616465', origin
                 FROM transparency_log WHERE rowid = (SELECT max(rowid) FROM transparency_log WHERE CAST(payload_redacted AS TEXT) = 'live filler b')",
                [],
            )
            .expect("an old binary replaces a covered row");
    }
    j.boot();
    let (refused, refused_out) = j.export("replaced");
    assert!(!refused.status.success(), "{}", text(&refused));
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("evidence_store_diverged"),
        "the replaced row is found by the export's recompute: {}",
        text(&refused)
    );
    assert!(!refused_out.exists() && !j.work.join("replaced.partial").exists());

    // The operator ends the break explicitly: a new origin, backfilled over the existing rows.
    j.host.stop();
    let new_origin = j.ctl(&["audit", "new-origin"]);
    assert!(
        new_origin.status.success(),
        "new-origin: {}",
        text(&new_origin)
    );
    j.boot();
    let backfilled = j.export_ok("backfilled");
    let trust = j.trust(&backfilled, "backfilled");
    j.case(
        "activated-over-rows",
        &backfilled,
        &trust,
        json!({"exit": 3, "classes": [], "of_accounted": FULL}),
    );
    j.host.stop();
}
