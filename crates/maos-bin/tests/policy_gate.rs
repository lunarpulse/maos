//! Story 43.13 (R14) — the policy gate: an operator policy is activated only after analysis passes,
//! and a rejection survives a restart. The analyser here is a stand-in shell script that speaks the
//! `policy-check` protocol (exit code plus one JSON line); the real tool and the real solver are
//! driven by `crates/maos-policy-check/tests/gate_e2e.rs`.
//!
//! **Plants (one site each, `crates/maos-bin/src/policy_gate.rs` unless named):**
//! - `approve`: move `replace_snapshot` before `analyse` → `an_unprovisioned_host_stays_unprovisioned_after_a_bad_approve`.
//! - `approve`: replace `analyse(...)?` by an `Analysed` that always passes → `a_forbidden_permit_is_refused_and_the_previous_snapshot_stays`.
//! - `resolve_boot`, no-snapshot arm: return `Err` for a configured file → `the_upgrade_case_boots_from_the_file_and_reports_policy_unapproved_until_approved`.
//! - `approve`: skip `replace_snapshot` → `an_approved_change_is_served_after_a_restart`.
//! - `resolve_boot`, snapshot arm: `text: Some(candidate)` → `a_rejected_candidate_survives_a_restart_without_activating`.
//! - `interpret`: map exit 15 to `Ok` → `unavailable_solver_keeps_previous_policy`.
//! - `replace_snapshot`: write `SNAPSHOT_FILE` in place → `a_kill_between_analysis_and_replacement_leaves_the_previous_snapshot_whole`.
//! - `read_owner_only`: delete the mode check → `the_files_are_checked_before_analysis`.
//! - `approve`: append the audit row after `replace_snapshot` → `an_approval_that_cannot_be_audited_does_not_activate`.
//! - `approve`: analyse the re-read file instead of the staged bytes → `the_analysed_bytes_are_the_activated_bytes`.
//! - `resolve_boot`: fall back to the configured file when the snapshot is invalid → `a_damaged_snapshot_refuses_the_boot_and_approve_is_the_way_back`.

use std::os::unix::fs::{symlink, MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use maos_bin::operator_wiring::{prepare_boot, OperatorAdmission, SsoOff};
use maos_bin::policy_cmd;
use maos_bin::policy_gate::{
    approve, load_snapshot, resolve_boot, snapshot_dir, Analyser, ApproveInputs, BootInputs,
    BootPolicy, PolicySource, Refusal, Stage, ADOPTED_FILE, AUDIT_FILE, MAX_POLICY_BYTES,
    REFUSALS_FILE, SNAPSHOT_FILE,
};
use maos_control::{Admission, OperatorCommand};
use maos_domain::ports::BearerAdmission;

/// Stand-in scripts are written and executed in this process: one at a time, so no other thread's
/// `fork` can hold a script's write descriptor open at its `exec` (`ETXTBSY`).
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

const PAUSE_ONLY: &str = r#"permit(principal == Operator::Actor::"operator:single-bearer", action == Operator::Action::"spirit.pause", resource);
"#;
const PAUSE_AND_RESUME: &str = r#"permit(principal == Operator::Actor::"operator:single-bearer", action == Operator::Action::"spirit.pause", resource);
permit(principal == Operator::Actor::"operator:single-bearer", action == Operator::Action::"spirit.resume", resource);
"#;
const FORBIDDEN_PERMIT: &str = r#"permit(principal == Operator::Actor::"operator:single-bearer", action == Operator::Action::"approval.approve", resource);
"#;
const MATRIX: &str = r#"@matrix("approved")
permit(principal == Operator::Actor::"operator:single-bearer", action == Operator::Action::"spirit.pause", resource);
"#;

struct Rig {
    dir: tempfile::TempDir,
}

impl Rig {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("tempdir"),
        }
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn snapshot_path(&self) -> PathBuf {
        snapshot_dir(&self.home()).join(SNAPSHOT_FILE)
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        self.file_mode(name, text, 0o600)
    }

    fn file_mode(&self, name: &str, text: &str, mode: u32) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, text).expect("write");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
        path
    }

    /// A stand-in `policy-check`: `body` is shell, given `$policy` (the staged policy path) and `$hash`.
    fn analyser(&self, body: &str) -> Analyser {
        let path = self
            .dir
            .path()
            .join(format!("policy-check-{}", self.count()));
        let script = format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\nwhile [ $# -gt 0 ]; do case \"$1\" in --policy) policy=\"$2\";; esac; shift; done\nhash=$(sha256sum \"$policy\" | cut -d' ' -f1)\n{body}\n"
        );
        std::fs::write(&path, script).expect("write the stand-in");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        Analyser {
            binary: Some(path),
            solver: None,
            timeout: Duration::from_secs(20),
        }
    }

    fn count(&self) -> usize {
        std::fs::read_dir(self.dir.path()).map_or(0, Iterator::count)
    }

    fn safe(&self) -> Analyser {
        self.analyser(SAFE)
    }

    fn approve(&self, policy: &Path, matrix: &Path, analyser: &Analyser) -> Result<(), Refusal> {
        self.approve_with(policy, matrix, analyser, &mut |_| true)
    }

    fn approve_accepting(
        &self,
        policy: &Path,
        matrix: &Path,
        analyser: &Analyser,
        accept: Option<&str>,
    ) -> Result<(), Refusal> {
        self.approve_inner(policy, matrix, analyser, accept, &mut |_| true)
    }

    fn approve_with(
        &self,
        policy: &Path,
        matrix: &Path,
        analyser: &Analyser,
        hook: &mut dyn FnMut(Stage) -> bool,
    ) -> Result<(), Refusal> {
        self.approve_inner(policy, matrix, analyser, None, hook)
    }

    fn approve_inner(
        &self,
        policy: &Path,
        matrix: &Path,
        analyser: &Analyser,
        accept: Option<&str>,
        hook: &mut dyn FnMut(Stage) -> bool,
    ) -> Result<(), Refusal> {
        approve(
            &ApproveInputs {
                home: &self.home(),
                policy,
                matrix,
                analyser,
                accept_matrix_change: accept,
            },
            hook,
        )
        .map(|_| ())
    }

    fn boot(&self, configured: Option<&Path>, analyser: &Analyser) -> Result<BootPolicy, String> {
        resolve_boot(&BootInputs {
            home: Some(&self.home()),
            configured,
            analyser,
        })
    }

    fn snapshot_bytes(&self) -> Option<Vec<u8>> {
        std::fs::read(self.snapshot_path()).ok()
    }
}

/// What a passing `policy-check` prints for these policy bytes.
const SAFE: &str = r#"printf '{"result":"safe","policy_sha256":"%s","analyser_version":"stand-in 1","assumed_attribute_allowlist":[],"environments":1}\n' "$hash""#;

fn refuse(exit: i32, result: &str) -> String {
    format!(
        r#"printf '{{"result":"{result}","detail":"stand-in","environments":0,"assumed_attribute_allowlist":[],"policy_sha256":"%s"}}\n' "$hash"; exit {exit}"#
    )
}

/// A stand-in that finds the forbidden permit the way the real tool would: by its action.
fn forbidden_aware() -> String {
    format!(
        "if grep -q 'approval.approve' \"$policy\"; then printf '{{\"result\":\"counterexample\",\"check\":\"approved_forbidden_authorizations\",\"request\":{{\"action\":\"approval.approve\"}},\"environments\":34,\"assumed_attribute_allowlist\":[],\"policy_sha256\":\"%s\"}}\\n' \"$hash\"; exit 10; fi\n{SAFE}"
    )
}

fn admission(boot: BootPolicy) -> OperatorAdmission {
    OperatorAdmission::from_boot(Arc::new(SsoOff), boot).expect("admission")
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Permit,
    Deny,
    Unavailable,
}

fn verdict(admission: &OperatorAdmission, command: &OperatorCommand) -> Verdict {
    let principal = admission
        .authenticate(BearerAdmission::after_constant_time_match(), None)
        .expect("SSO off admits the shared bearer");
    match admission.authorize(&principal, command) {
        Admission::Permit { .. } => Verdict::Permit,
        Admission::Deny { .. } => Verdict::Deny,
        Admission::Unavailable => Verdict::Unavailable,
        Admission::Malformed(error) => panic!("the command is malformed: {error:?}"),
    }
}

fn pause() -> OperatorCommand {
    OperatorCommand::Pause {
        spirit_id: "spirit-a".into(),
    }
}

fn resume() -> OperatorCommand {
    OperatorCommand::Resume {
        spirit_id: "spirit-a".into(),
    }
}

fn commands() -> Vec<OperatorCommand> {
    vec![
        pause(),
        resume(),
        OperatorCommand::Start {
            spirit_id: "spirit-a".into(),
        },
        OperatorCommand::Unload {
            spirit_id: "spirit-a".into(),
        },
    ]
}

#[test]
fn the_command_takes_approve_and_both_files_only() {
    let args = |items: &[&str]| {
        items
            .iter()
            .map(|item| (*item).to_owned())
            .collect::<Vec<_>>()
    };
    let parsed = policy_cmd::parse_args(&args(&["approve", "--policy", "p", "--matrix", "m"]))
        .expect("parses");
    assert_eq!(parsed.policy, PathBuf::from("p"));
    for bad in [
        args(&["approve", "--policy", "p"]),
        args(&["approve", "--policy", "p", "--policy", "q", "--matrix", "m"]),
        args(&["reload", "--policy", "p", "--matrix", "m"]),
        args(&[]),
    ] {
        assert!(policy_cmd::parse_args(&bad).is_err(), "{bad:?}");
    }
}

#[test]
fn an_unprovisioned_host_stays_unprovisioned_after_a_bad_approve() {
    let _guard = serial();
    let rig = Rig::new();
    let policy = rig.file("policy.cedar", PAUSE_ONLY);
    let analyser = rig.safe();

    let before = rig.boot(None, &analyser).expect("boot");
    assert_eq!(before.source, PolicySource::Unprovisioned);
    let door = admission(before);
    for command in commands() {
        assert_eq!(verdict(&door, &command), Verdict::Unavailable);
    }

    // A missing matrix, then a matrix the analysis refuses, then an unreadable one: each records nothing.
    let missing = rig.dir.path().join("no-such-matrix");
    assert_eq!(
        rig.approve(&policy, &missing, &analyser)
            .expect_err("no matrix")
            .code(),
        "matrix_missing"
    );
    let matrix = rig.file("matrix.cedar", MATRIX);
    let refusing = rig.analyser(&refuse(18, "matrix_missing"));
    assert_eq!(
        rig.approve(&policy, &matrix, &refusing)
            .expect_err("bad matrix")
            .code(),
        "matrix_missing"
    );
    assert!(
        rig.snapshot_bytes().is_none(),
        "a failed approve recorded a snapshot"
    );
    assert!(
        !snapshot_dir(&rig.home()).join(AUDIT_FILE).exists(),
        "a failed approve wrote an audit row"
    );

    let after = rig.boot(None, &analyser).expect("boot");
    assert_eq!(after.source, PolicySource::Unprovisioned);
    assert_eq!(after.text, None);
    let door = admission(after);
    for command in commands() {
        assert_eq!(
            verdict(&door, &command),
            Verdict::Unavailable,
            "{command:?}"
        );
    }
}

#[test]
fn the_first_approval_records_the_baseline_and_the_next_boot_serves_it() {
    let _guard = serial();
    let rig = Rig::new();
    let policy = rig.file("policy.cedar", PAUSE_ONLY);
    let matrix = rig.file("matrix.cedar", MATRIX);
    let analyser = rig.safe();

    let unprovisioned = admission(rig.boot(None, &analyser).expect("boot"));
    rig.approve(&policy, &matrix, &analyser).expect("approve");

    // The command enabled nothing in the Host that was already running: there is no live reload.
    assert_eq!(verdict(&unprovisioned, &pause()), Verdict::Unavailable);

    let snapshot = load_snapshot(&snapshot_dir(&rig.home()))
        .expect("valid")
        .expect("recorded");
    assert_eq!(snapshot.policy_text, PAUSE_ONLY);
    assert_eq!(snapshot.matrix_text, MATRIX);
    assert_eq!(snapshot.analyser_version, "stand-in 1");
    assert_eq!(snapshot.policy_sha256.len(), 64);
    let mode = std::fs::metadata(rig.snapshot_path())
        .expect("stat")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);

    let restarted = rig.boot(None, &analyser).expect("boot");
    assert_eq!(restarted.source, PolicySource::Snapshot);
    // No file is configured: the Host says that the snapshot is what it serves.
    assert_eq!(restarted.notices.len(), 1);
    assert_eq!(restarted.notices[0].code, "policy_file_not_configured");
    let door = admission(restarted);
    assert_eq!(verdict(&door, &pause()), Verdict::Permit);
    assert_eq!(verdict(&door, &resume()), Verdict::Deny);
}

#[test]
fn the_upgrade_case_boots_from_the_file_and_reports_policy_unapproved_until_approved() {
    let _guard = serial();
    let rig = Rig::new();
    // Today's Host reads the configured file with no mode demanded.
    let configured = rig.file_mode("operator.cedar", PAUSE_ONLY, 0o644);
    let matrix = rig.file("matrix.cedar", MATRIX);
    let analyser = rig.analyser("exit 99");

    let boot = rig
        .boot(Some(&configured), &analyser)
        .expect("boots as today");
    assert_eq!(boot.source, PolicySource::UnapprovedFile);
    assert_eq!(boot.text.as_deref(), Some(PAUSE_ONLY));
    assert_eq!(boot.notices.len(), 1);
    assert_eq!(boot.notices[0].code, "policy_unapproved");
    assert_eq!(verdict(&admission(boot), &pause()), Verdict::Permit);

    // `approve` wants the owner-only form; the operator makes the file so and runs it.
    std::fs::set_permissions(&configured, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    rig.approve(&configured, &matrix, &rig.safe())
        .expect("approve");
    let cleared = rig.boot(Some(&configured), &analyser).expect("boot");
    assert_eq!(cleared.source, PolicySource::Snapshot);
    assert!(cleared.notices.is_empty(), "{:?}", cleared.notices);
}

#[test]
fn an_approved_change_is_served_after_a_restart() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let analyser = rig.safe();
    let v1 = rig.file("v1.cedar", PAUSE_ONLY);
    rig.approve(&v1, &matrix, &analyser).expect("baseline");
    let v2 = rig.file("v2.cedar", PAUSE_AND_RESUME);
    rig.approve(&v2, &matrix, &analyser).expect("the change");

    let boot = rig.boot(Some(&v2), &analyser).expect("boot");
    assert_eq!(boot.text.as_deref(), Some(PAUSE_AND_RESUME));
    assert!(boot.notices.is_empty());
    assert_eq!(verdict(&admission(boot), &resume()), Verdict::Permit);
}

#[test]
fn a_forbidden_permit_is_refused_and_the_previous_snapshot_stays() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let analyser = rig.analyser(&forbidden_aware());
    rig.approve(&rig.file("v1.cedar", PAUSE_ONLY), &matrix, &analyser)
        .expect("baseline");
    let before = rig.snapshot_bytes().expect("recorded");

    let bad = rig.file("bad.cedar", FORBIDDEN_PERMIT);
    let refusal = rig
        .approve(&bad, &matrix, &analyser)
        .expect_err("a counterexample");
    assert_eq!(refusal.code(), "counterexample");
    assert_eq!(refusal.exit_code(), 10);
    assert!(refusal.detail().contains("approval.approve"), "{refusal}");
    assert_eq!(rig.snapshot_bytes().expect("still there"), before);
    let boot = rig.boot(None, &analyser).expect("boot");
    assert_eq!(boot.text.as_deref(), Some(PAUSE_ONLY));
}

#[test]
fn every_refusal_class_is_its_own_typed_result_and_keeps_the_previous_snapshot() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    rig.approve(&rig.file("v1.cedar", PAUSE_ONLY), &matrix, &rig.safe())
        .expect("baseline");
    let before = rig.snapshot_bytes().expect("recorded");
    let candidate = rig.file("v2.cedar", PAUSE_AND_RESUME);

    let wrong_digest = r#"printf '{"result":"safe","policy_sha256":"%s","analyser_version":"x","assumed_attribute_allowlist":[]}\n' "0000""#;
    let widened_assumption = r#"printf '{"result":"safe","policy_sha256":"%s","analyser_version":"x","assumed_attribute_allowlist":["group"]}\n' "$hash""#;
    let cases: Vec<(&str, String, &str)> = vec![
        (
            "an erroring forbid / unsupported construct",
            refuse(12, "unsupported_construct"),
            "unsupported_construct",
        ),
        (
            "a counterexample",
            refuse(10, "counterexample"),
            "counterexample",
        ),
        (
            "an invalid schema",
            refuse(11, "invalid_schema"),
            "invalid_schema",
        ),
        ("the tool's timeout", refuse(13, "timeout"), "timeout"),
        (
            "an unknown solver result",
            refuse(14, "solver_unknown"),
            "solver_unknown",
        ),
        (
            "an unavailable solver",
            refuse(15, "solver_unavailable"),
            "solver_unavailable",
        ),
        (
            "an unreproduced model",
            refuse(16, "inconclusive"),
            "inconclusive",
        ),
        (
            "a schema mismatch",
            refuse(17, "schema_mismatch"),
            "schema_mismatch",
        ),
        (
            "a missing matrix",
            refuse(18, "matrix_missing"),
            "matrix_missing",
        ),
        ("a crash", "kill -9 $$".to_owned(), "analyser_failed"),
        ("an unknown exit", "exit 3".to_owned(), "analyser_failed"),
        (
            "garbage on a pass",
            "echo not-json".to_owned(),
            "analyser_report_invalid",
        ),
        (
            "a pass naming other bytes",
            wrong_digest.to_owned(),
            "analyser_report_invalid",
        ),
        (
            "a pass under another allowlist",
            widened_assumption.to_owned(),
            "analyser_report_invalid",
        ),
        (
            "a refusal whose result disagrees with its exit",
            refuse(13, "safe"),
            "analyser_report_invalid",
        ),
        (
            "a pass that does not state its allowlist",
            r#"printf '{"result":"safe","policy_sha256":"%s","analyser_version":"x"}\n' "$hash""#
                .to_owned(),
            "analyser_report_invalid",
        ),
        (
            "a pass that is not safe",
            r#"printf '{"result":"counterexample","policy_sha256":"%s"}\n' "$hash""#.to_owned(),
            "analyser_report_invalid",
        ),
    ];
    let mut seen_exit = std::collections::BTreeSet::new();
    for (name, body, code) in cases {
        let analyser = rig.analyser(&body);
        let refusal = rig.approve(&candidate, &matrix, &analyser).expect_err(name);
        assert_eq!(refusal.code(), code, "{name}: {refusal}");
        assert_ne!(refusal.exit_code(), 0, "{name}");
        seen_exit.insert((refusal.code().to_owned(), refusal.exit_code()));
        assert_eq!(rig.snapshot_bytes().expect("still there"), before, "{name}");
    }
    let codes: std::collections::BTreeSet<_> =
        seen_exit.iter().map(|(code, _)| code.clone()).collect();
    let exits: std::collections::BTreeSet<_> = seen_exit.iter().map(|(_, exit)| *exit).collect();
    assert_eq!(
        codes.len(),
        exits.len(),
        "two codes share an exit code: {seen_exit:?}"
    );
}

#[test]
fn unavailable_solver_keeps_previous_policy() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    rig.approve(&rig.file("v1.cedar", PAUSE_ONLY), &matrix, &rig.safe())
        .expect("baseline");
    let before = rig.snapshot_bytes().expect("recorded");
    let candidate = rig.file("v2.cedar", PAUSE_AND_RESUME);

    // The tool runs and reports that its solver is unavailable.
    let no_solver = rig.analyser(&refuse(15, "solver_unavailable"));
    let refusal = rig
        .approve(&candidate, &matrix, &no_solver)
        .expect_err("must refuse");
    assert_eq!(refusal.code(), "solver_unavailable");
    // There is no tool at all: a relative name is never searched on PATH, an absolute one must exist.
    for binary in [
        None,
        Some(PathBuf::from("policy-check")),
        Some(rig.dir.path().join("absent")),
    ] {
        let none = Analyser {
            binary,
            solver: None,
            timeout: Duration::from_secs(5),
        };
        let refusal = rig
            .approve(&candidate, &matrix, &none)
            .expect_err("must refuse");
        assert_eq!(refusal.code(), "analyser_unavailable");
    }
    assert_eq!(rig.snapshot_bytes().expect("still there"), before);

    // Boot with the same candidate in the configured file: the previous policy is what runs.
    let boot = rig.boot(Some(&candidate), &no_solver).expect("boot");
    assert_eq!(boot.source, PolicySource::Snapshot);
    assert_eq!(boot.text.as_deref(), Some(PAUSE_ONLY));
    assert_eq!(boot.notices.len(), 1);
    // The analysis never judged the file: it is not called a rejection.
    assert_eq!(boot.notices[0].code, "solver_unavailable");
    assert!(
        boot.notices[0].detail.contains("solver_unavailable"),
        "{:?}",
        boot.notices
    );
    assert_eq!(verdict(&admission(boot), &resume()), Verdict::Deny);
}

#[test]
fn a_timeout_kills_the_analyser_and_keeps_the_previous_snapshot() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    rig.approve(&rig.file("v1.cedar", PAUSE_ONLY), &matrix, &rig.safe())
        .expect("baseline");
    let before = rig.snapshot_bytes().expect("recorded");

    let mut hung = rig.analyser("sleep 60");
    hung.timeout = Duration::from_millis(500);
    let started = Instant::now();
    let refusal = rig
        .approve(&rig.file("v2.cedar", PAUSE_AND_RESUME), &matrix, &hung)
        .expect_err("a hung analyser must be refused");
    assert_eq!(refusal.code(), "timeout");
    assert_eq!(refusal.exit_code(), 13);
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "the Host waited for the hung tool"
    );
    assert_eq!(rig.snapshot_bytes().expect("still there"), before);
}

#[test]
fn a_rejected_candidate_survives_a_restart_without_activating() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let analyser = rig.analyser(&forbidden_aware());
    rig.approve(&rig.file("v1.cedar", PAUSE_ONLY), &matrix, &analyser)
        .expect("baseline");

    // The rejected change is left in the configured file; the Host restarts twice.
    let configured = rig.file_mode("operator.cedar", FORBIDDEN_PERMIT, 0o644);
    for _restart in 0..2 {
        let boot = rig.boot(Some(&configured), &analyser).expect("boot");
        assert_eq!(boot.source, PolicySource::Snapshot);
        assert_eq!(
            boot.text.as_deref(),
            Some(PAUSE_ONLY),
            "the rejected policy is live"
        );
        assert_eq!(boot.notices.len(), 1);
        assert_eq!(boot.notices[0].code, "policy_rejected");
        assert!(
            boot.notices[0].detail.contains("counterexample"),
            "{:?}",
            boot.notices
        );
        let door = admission(boot);
        assert_eq!(verdict(&door, &pause()), Verdict::Permit);
        assert_eq!(
            verdict(
                &door,
                &OperatorCommand::Resume {
                    spirit_id: "spirit-a".into()
                }
            ),
            Verdict::Deny
        );
    }

    // Dropping the approved snapshot does not bring the refused file back: the boot recorded it.
    let dir = snapshot_dir(&rig.home());
    let kept = rig.snapshot_bytes().expect("recorded");
    std::fs::remove_file(rig.snapshot_path()).expect("drop the snapshot");
    std::fs::remove_file(dir.join("adopted")).expect("drop the marker");
    let boot = rig.boot(Some(&configured), &analyser).expect("boot");
    assert_eq!(boot.text, None, "the refused policy is live");
    assert_eq!(boot.notices[0].code, "policy_rejected");
    std::fs::write(rig.snapshot_path(), kept).expect("restore");
    std::fs::set_permissions(rig.snapshot_path(), std::fs::Permissions::from_mode(0o600))
        .expect("chmod");

    // An unreadable configured file is not a rejection (nothing judged it) and never a boot from nothing.
    let gone = rig.dir.path().join("gone.cedar");
    let boot = rig.boot(Some(&gone), &analyser).expect("boot");
    assert_eq!(boot.text.as_deref(), Some(PAUSE_ONLY));
    assert_eq!(boot.notices[0].code, "policy_file_unreadable");
}

#[test]
fn a_candidate_that_passes_is_pending_and_a_rollback_does_not_activate() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let analyser = rig.safe();
    let v1 = rig.file("v1.cedar", PAUSE_ONLY);
    let v2 = rig.file("v2.cedar", PAUSE_AND_RESUME);
    rig.approve(&v1, &matrix, &analyser).expect("baseline");
    rig.approve(&v2, &matrix, &analyser).expect("the change");

    // The configured file is rolled back to the older, once-approved text: it is a candidate.
    let boot = rig.boot(Some(&v1), &analyser).expect("boot");
    assert_eq!(boot.text.as_deref(), Some(PAUSE_AND_RESUME));
    assert_eq!(boot.notices.len(), 1);
    assert_eq!(boot.notices[0].code, "policy_change_pending");

    // The configured file equal to the snapshot is no candidate and starts no analysis.
    let never = rig.analyser("exit 99");
    let boot = rig.boot(Some(&v2), &never).expect("boot");
    assert!(boot.notices.is_empty());
}

#[test]
fn a_kill_between_analysis_and_replacement_leaves_the_previous_snapshot_whole() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let analyser = rig.safe();
    rig.approve(&rig.file("v1.cedar", PAUSE_ONLY), &matrix, &analyser)
        .expect("baseline");
    let before = rig.snapshot_bytes().expect("recorded");
    let v2 = rig.file("v2.cedar", PAUSE_AND_RESUME);

    for stop in [Stage::Analysed, Stage::TempWritten] {
        let mut seen = None;
        let refusal = rig
            .approve_with(&v2, &matrix, &analyser, &mut |stage| {
                if stage == stop {
                    // The state a kill here would leave on disk.
                    seen = rig.snapshot_bytes();
                    false
                } else {
                    true
                }
            })
            .expect_err("stopped");
        assert_eq!(refusal.code(), "policy_approval_interrupted");
        assert_eq!(
            seen.expect("a snapshot"),
            before,
            "{stop:?}: the snapshot changed before the replacement"
        );
        assert_eq!(rig.snapshot_bytes().expect("still there"), before);
        let snapshot = load_snapshot(&snapshot_dir(&rig.home()))
            .expect("valid")
            .expect("recorded");
        assert_eq!(snapshot.policy_text, PAUSE_ONLY);
        let boot = rig.boot(None, &analyser).expect("boot after the kill");
        assert_eq!(boot.text.as_deref(), Some(PAUSE_ONLY));
    }

    // A leftover temp file does not stop the next approval.
    rig.approve(&v2, &matrix, &analyser).expect("approve again");
    assert_eq!(
        rig.boot(None, &analyser).expect("boot").text.as_deref(),
        Some(PAUSE_AND_RESUME)
    );
}

#[test]
fn the_files_are_checked_before_analysis() {
    let _guard = serial();
    let rig = Rig::new();
    let marker = rig.dir.path().join("analyser-ran");
    let analyser = rig.analyser(&format!("touch '{}'\n{SAFE}", marker.display()));
    let matrix = rig.file("matrix.cedar", MATRIX);
    let good = rig.file("good.cedar", PAUSE_ONLY);

    let group_writable = rig.file_mode("group.cedar", PAUSE_ONLY, 0o620);
    let world_readable = rig.file_mode("world.cedar", PAUSE_ONLY, 0o644);
    let link = rig.dir.path().join("link.cedar");
    symlink(&good, &link).expect("symlink");
    let too_big = rig.file(
        "big.cedar",
        &"#".repeat(usize::try_from(MAX_POLICY_BYTES).expect("fits") + 1),
    );
    let a_directory = rig.dir.path().join("a-dir");
    std::fs::create_dir(&a_directory).expect("dir");
    for (name, path) in [
        ("group-writable", &group_writable),
        ("world-readable", &world_readable),
        ("symlink", &link),
        ("over the cap", &too_big),
        ("a directory", &a_directory),
    ] {
        let refusal = rig.approve(path, &matrix, &analyser).expect_err(name);
        assert_eq!(
            refusal.code(),
            "policy_file_unprotected",
            "{name}: {refusal}"
        );
        assert!(!marker.exists(), "{name}: the file was analysed");
    }
    // The matrix is held to the same rule.
    let loose_matrix = rig.file_mode("loose-matrix.cedar", MATRIX, 0o660);
    let refusal = rig
        .approve(&good, &loose_matrix, &analyser)
        .expect_err("loose matrix");
    assert_eq!(refusal.code(), "policy_file_unprotected");
    assert!(!marker.exists());
    assert!(rig.snapshot_bytes().is_none());

    // The same files, made right, are analysed.
    rig.approve(&good, &matrix, &analyser).expect("a good pair");
    assert!(marker.exists());
}

#[test]
fn a_policy_the_hosts_loader_refuses_is_never_recorded() {
    let _guard = serial();
    let rig = Rig::new();
    let marker = rig.dir.path().join("analyser-ran");
    let analyser = rig.analyser(&format!("touch '{}'\n{SAFE}", marker.display()));
    let matrix = rig.file("matrix.cedar", MATRIX);
    let variadic = rig.file(
        "variadic.cedar",
        "permit(principal, action, resource) when { ip(\"1.1.1.1\").isInRange(ip(\"1.0.0.0/8\"), ip(\"2.0.0.0/8\")) };\n",
    );
    let refusal = rig
        .approve(&variadic, &matrix, &analyser)
        .expect_err("the loader refuses it");
    assert_eq!(refusal.code(), "policy_invalid");
    let garbage = rig.file("garbage.cedar", "this is not cedar");
    assert_eq!(
        rig.approve(&garbage, &matrix, &analyser)
            .expect_err("not cedar")
            .code(),
        "policy_invalid"
    );
    assert!(!marker.exists());
    assert!(rig.snapshot_bytes().is_none());
}

#[test]
fn an_approval_that_cannot_be_audited_does_not_activate() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let policy = rig.file("v1.cedar", PAUSE_ONLY);
    // The audit file's name is taken by a directory: the row cannot be appended.
    let dir = snapshot_dir(&rig.home());
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    std::fs::create_dir(dir.join(AUDIT_FILE)).expect("block the audit file");
    let refusal = rig
        .approve(&policy, &matrix, &rig.safe())
        .expect_err("no audit, no activation");
    assert_eq!(refusal.code(), "policy_audit_failed");
    assert!(rig.snapshot_bytes().is_none());
}

#[test]
fn the_analysed_bytes_are_the_activated_bytes() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let analyser = rig.analyser(&forbidden_aware());
    let policy = rig.file("policy.cedar", PAUSE_ONLY);

    // The operator edits the file in place after the analysis passed and before the snapshot is written.
    let hostile = FORBIDDEN_PERMIT;
    let edit = policy.clone();
    rig.approve_with(&policy, &matrix, &analyser, &mut |stage| {
        if stage == Stage::Analysed {
            std::fs::write(&edit, hostile).expect("edit in place");
        }
        true
    })
    .expect("the analysed bytes pass");
    let snapshot = load_snapshot(&snapshot_dir(&rig.home()))
        .expect("valid")
        .expect("recorded");
    assert_eq!(
        snapshot.policy_text, PAUSE_ONLY,
        "the edited bytes were activated"
    );
    assert_eq!(snapshot.policy_sha256, sha256(PAUSE_ONLY.as_bytes()));
    assert_ne!(snapshot.policy_sha256, sha256(hostile.as_bytes()));
    // And boot serves the snapshot, not the edited file: the edit is a rejected candidate.
    let boot = rig.boot(Some(&policy), &analyser).expect("boot");
    assert_eq!(boot.text.as_deref(), Some(PAUSE_ONLY));
    assert_eq!(boot.notices[0].code, "policy_rejected");
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    hex::encode(sha2::Sha256::digest(bytes))
}

#[test]
fn a_damaged_snapshot_refuses_the_boot_and_approve_is_the_way_back() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let analyser = rig.safe();
    let policy = rig.file("v1.cedar", PAUSE_ONLY);
    rig.approve(&policy, &matrix, &analyser).expect("baseline");
    let good = rig.snapshot_bytes().expect("recorded");
    // The configured file is fine: a damaged snapshot must still not fall back to it.
    let configured = rig.file_mode("operator.cedar", PAUSE_AND_RESUME, 0o644);

    let tampered = String::from_utf8(good.clone())
        .expect("utf8")
        .replace("spirit.pause", "spirit.pausx");
    for (name, bytes, mode) in [
        ("an edit in place", tampered.into_bytes(), 0o600),
        ("a torn file", good[..good.len() / 2].to_vec(), 0o600),
        ("an empty file", Vec::new(), 0o600),
        ("a group-writable file", good.clone(), 0o660),
    ] {
        std::fs::write(rig.snapshot_path(), &bytes).expect("damage");
        std::fs::set_permissions(rig.snapshot_path(), std::fs::Permissions::from_mode(mode))
            .expect("chmod");
        let error = rig.boot(Some(&configured), &analyser).expect_err(name);
        assert!(
            error.starts_with("policy_snapshot_invalid"),
            "{name}: {error}"
        );
        assert!(
            error.contains("maos policy approve"),
            "no way back is named: {error}"
        );
        assert!(
            !error.contains("spirit.pause"),
            "the text was echoed: {error}"
        );
        // The way back: approve again, accepting the matrix that can no longer be compared.
        let refusal = rig.approve(&policy, &matrix, &analyser).expect_err(name);
        assert_eq!(refusal.code(), "policy_matrix_change_unaccepted", "{name}");
        rig.approve_accepting(
            &policy,
            &matrix,
            &analyser,
            Some(&sha256(MATRIX.as_bytes())),
        )
        .expect(name);
        let boot = rig.boot(None, &analyser).expect("boot");
        assert_eq!(boot.text.as_deref(), Some(PAUSE_ONLY), "{name}");
    }
}

#[test]
fn two_approvals_at_once_the_second_is_refused_and_changes_nothing() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let first = rig.file("first.cedar", PAUSE_ONLY);
    let second = rig.file("second.cedar", PAUSE_AND_RESUME);
    let slow = rig.analyser(&format!("sleep 1\n{SAFE}"));
    let quick = rig.safe();

    let results = std::thread::scope(|scope| {
        let running = scope.spawn(|| rig.approve(&first, &matrix, &slow));
        std::thread::sleep(Duration::from_millis(400));
        let refused = rig.approve(&second, &matrix, &quick);
        (running.join().expect("thread"), refused)
    });
    assert!(results.0.is_ok(), "{:?}", results.0);
    let refusal = results
        .1
        .expect_err("the second change is refused, not queued");
    assert_eq!(refusal.code(), "policy_approval_busy");
    assert_eq!(
        rig.boot(None, &quick).expect("boot").text.as_deref(),
        Some(PAUSE_ONLY)
    );
}

fn audit_rows(rig: &Rig) -> Vec<serde_json::Value> {
    std::fs::read_to_string(snapshot_dir(&rig.home()).join(AUDIT_FILE))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("a JSON row"))
        .collect()
}

#[test]
fn a_refused_file_with_no_snapshot_is_not_served_after_a_restart() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let analyser = rig.analyser(&forbidden_aware());
    let configured = rig.file("operator.cedar", FORBIDDEN_PERMIT);

    // The upgrade state: nobody has refused the file yet, so it is served as before.
    let first = rig.boot(Some(&configured), &analyser).expect("boot");
    assert_eq!(first.source, PolicySource::UnapprovedFile);

    let refusal = rig
        .approve(&configured, &matrix, &analyser)
        .expect_err("a counterexample");
    assert_eq!(refusal.code(), "counterexample");
    assert!(rig.snapshot_bytes().is_none());
    // The refusal says what the next boot will do.
    assert!(
        refusal.detail().contains("operator_unavailable"),
        "{refusal}"
    );

    // Restarted twice, the refused digest is never served: no policy is active, and the notice names the ways back.
    for _restart in 0..2 {
        let never_run = rig.analyser("exit 99");
        let boot = rig.boot(Some(&configured), &never_run).expect("boot");
        assert_eq!(boot.source, PolicySource::Unprovisioned);
        assert_eq!(boot.text, None, "the refused policy is live");
        assert_eq!(boot.notices.len(), 1);
        assert_eq!(boot.notices[0].code, "policy_rejected");
        assert!(
            boot.notices[0].detail.contains("counterexample"),
            "{:?}",
            boot.notices
        );
        assert!(
            boot.notices[0].detail.contains("another file"),
            "{:?}",
            boot.notices
        );
        assert!(
            boot.notices[0]
                .detail
                .contains("matrix or the analyser changed"),
            "{:?}",
            boot.notices
        );
        let door = admission(boot);
        for command in commands() {
            assert_eq!(
                verdict(&door, &command),
                Verdict::Unavailable,
                "{command:?}"
            );
        }
    }

    // A way back: approve another file. The refused one then stays refused as a candidate, with no analysis.
    let fixed = rig.file("fixed.cedar", PAUSE_ONLY);
    rig.approve(&fixed, &matrix, &analyser)
        .expect("another file");
    let boot = rig
        .boot(Some(&configured), &rig.analyser("exit 99"))
        .expect("boot");
    assert_eq!(boot.text.as_deref(), Some(PAUSE_ONLY));
    assert_eq!(boot.notices[0].code, "policy_rejected");
    assert!(boot.notices[0].detail.contains("counterexample"));
}

#[test]
fn an_analysis_that_judged_nothing_records_no_refusal() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let configured = rig.file("operator.cedar", FORBIDDEN_PERMIT);
    let down = rig.analyser(&refuse(15, "solver_unavailable"));
    assert_eq!(
        rig.approve(&configured, &matrix, &down)
            .expect_err("no solver")
            .code(),
        "solver_unavailable"
    );
    let boot = rig.boot(Some(&configured), &down).expect("boot");
    assert_eq!(boot.source, PolicySource::UnapprovedFile);
    assert_eq!(boot.notices[0].code, "policy_unapproved");
}

#[test]
fn a_missing_snapshot_after_the_first_approval_refuses_the_boot_until_the_marker_is_removed_too() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let analyser = rig.safe();
    rig.approve(&rig.file("v1.cedar", PAUSE_ONLY), &matrix, &analyser)
        .expect("baseline");
    let configured = rig.file("operator.cedar", PAUSE_AND_RESUME);

    std::fs::remove_file(rig.snapshot_path()).expect("remove the snapshot");
    let error = rig
        .boot(Some(&configured), &analyser)
        .expect_err("a snapshot that was approved and is gone is not the upgrade state");
    assert!(error.starts_with("policy_snapshot_invalid"), "{error}");
    assert!(
        error.contains("operator-policy/adopted"),
        "removal is not named: {error}"
    );

    // The documented removal: both files. The Host is then as it was before any approval.
    std::fs::remove_file(snapshot_dir(&rig.home()).join(ADOPTED_FILE)).expect("remove the marker");
    let upgrade = rig.boot(Some(&configured), &analyser).expect("boot");
    assert_eq!(upgrade.source, PolicySource::UnapprovedFile);
    assert_eq!(upgrade.notices[0].code, "policy_unapproved");
    let none = rig.boot(None, &analyser).expect("boot");
    assert_eq!(none.source, PolicySource::Unprovisioned);
    assert!(none.notices.is_empty());
}

#[test]
fn a_changed_matrix_needs_its_digest_accepted_and_the_row_says_so() {
    let _guard = serial();
    let rig = Rig::new();
    let analyser = rig.safe();
    let policy = rig.file("v1.cedar", PAUSE_ONLY);
    rig.approve(&policy, &rig.file("matrix.cedar", MATRIX), &analyser)
        .expect("baseline");
    let before = rig.snapshot_bytes().expect("recorded");

    let edited = format!("// reviewed\n{MATRIX}");
    let matrix = rig.file("matrix2.cedar", &edited);
    let (old, new) = (sha256(MATRIX.as_bytes()), sha256(edited.as_bytes()));
    let refusal = rig
        .approve(&policy, &matrix, &analyser)
        .expect_err("not accepted");
    assert_eq!(refusal.code(), "policy_matrix_change_unaccepted");
    assert_eq!(refusal.exit_code(), 30);
    assert!(
        refusal.detail().contains(&old) && refusal.detail().contains(&new),
        "{refusal}"
    );
    let wrong = rig
        .approve_accepting(&policy, &matrix, &analyser, Some(&old))
        .expect_err("the wrong digest");
    assert_eq!(wrong.code(), "policy_matrix_change_unaccepted");
    assert_eq!(rig.snapshot_bytes().expect("still there"), before);

    rig.approve_accepting(&policy, &matrix, &analyser, Some(&new))
        .expect("accepted");
    let snapshot = load_snapshot(&snapshot_dir(&rig.home()))
        .expect("valid")
        .expect("recorded");
    assert_eq!(snapshot.matrix_sha256, new);
    let rows = audit_rows(&rig);
    let last = rows.last().expect("rows");
    assert_eq!(last["event"], "operator_policy_approved");
    assert_eq!(last["matrix_changed"], true);
    assert_eq!(last["previous_matrix_sha256"], old);
}

#[test]
fn the_rows_name_the_approver_and_the_analyser() {
    let _guard = serial();
    let rig = Rig::new();
    let analyser = rig.safe();
    rig.approve(
        &rig.file("v1.cedar", PAUSE_ONLY),
        &rig.file("matrix.cedar", MATRIX),
        &analyser,
    )
    .expect("baseline");
    let binary = analyser.binary.clone().expect("a stand-in");
    let analyser_sha = sha256(&std::fs::read(&binary).expect("read"));
    let uid = std::fs::metadata(rig.dir.path()).expect("stat").uid();

    let rows = audit_rows(&rig);
    let events: Vec<_> = rows.iter().map(|row| row["event"].clone()).collect();
    assert_eq!(
        events,
        ["operator_policy_approving", "operator_policy_approved"]
    );
    for row in &rows {
        assert_eq!(row["uid"], uid);
        assert_eq!(row["analyser_sha256"], analyser_sha);
        assert_eq!(row["analyser_path"], binary.display().to_string());
    }
    let snapshot = load_snapshot(&snapshot_dir(&rig.home()))
        .expect("valid")
        .expect("recorded");
    assert_eq!(snapshot.analyser_sha256, analyser_sha);
    assert_eq!(snapshot.analyser_path, binary.display().to_string());
}

#[test]
fn an_analyser_or_solver_others_can_write_is_not_trusted() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let policy = rig.file("v1.cedar", PAUSE_ONLY);
    let writable = rig.safe();
    let binary = writable.binary.clone().expect("a stand-in");
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o775)).expect("chmod");
    let refusal = rig
        .approve(&policy, &matrix, &writable)
        .expect_err("group-writable analyser");
    assert_eq!(refusal.code(), "analyser_untrusted");
    assert_eq!(refusal.exit_code(), 31);

    let mut with_solver = rig.safe();
    with_solver.solver = Some(rig.file_mode("cvc5", "not a solver", 0o666));
    let refusal = rig
        .approve(&policy, &matrix, &with_solver)
        .expect_err("world-writable solver");
    assert_eq!(refusal.code(), "analyser_untrusted");
    assert!(rig.snapshot_bytes().is_none());
}

#[test]
fn a_snapshot_boot_would_refuse_is_never_renamed_into_place() {
    let _guard = serial();
    let rig = Rig::new();
    let pad = |head: &str| {
        let fill = usize::try_from(MAX_POLICY_BYTES).expect("fits") - head.len();
        format!("{head}{}", "\n".repeat(fill))
    };
    let policy = rig.file("big-policy.cedar", &pad(PAUSE_ONLY));
    let matrix = rig.file("big-matrix.cedar", &pad(MATRIX));
    let refusal = rig
        .approve(&policy, &matrix, &rig.safe())
        .expect_err("the encoded snapshot is over the Host's read cap");
    assert_eq!(refusal.code(), "policy_snapshot_write_failed");
    assert!(rig.snapshot_bytes().is_none());
    let strays: Vec<_> = std::fs::read_dir(snapshot_dir(&rig.home()))
        .expect("dir")
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
        .collect();
    assert!(strays.is_empty(), "{strays:?}");
}

#[test]
fn a_refusal_with_a_snapshot_says_the_snapshot_keeps_serving() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let analyser = rig.analyser(&forbidden_aware());
    rig.approve(&rig.file("v1.cedar", PAUSE_ONLY), &matrix, &analyser)
        .expect("baseline");
    let refusal = rig
        .approve(&rig.file("bad.cedar", FORBIDDEN_PERMIT), &matrix, &analyser)
        .expect_err("counterexample");
    assert!(
        refusal
            .detail()
            .contains("keeps serving the approved snapshot"),
        "{refusal}"
    );
}

#[test]
fn a_damaged_refusal_record_is_a_notice_with_a_snapshot_a_refusal_without_one_and_a_passing_approve_repairs_it(
) {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let analyser = rig.safe();
    let configured = rig.file("operator.cedar", PAUSE_AND_RESUME);

    // No snapshot: a record that cannot be read cannot be trusted to hold no refusal.
    let dir = snapshot_dir(&rig.home());
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    std::fs::write(dir.join(REFUSALS_FILE), "{").expect("damage");
    let error = rig
        .boot(Some(&configured), &analyser)
        .expect_err("a damaged record refuses the boot");
    assert!(error.starts_with("policy_refusals_invalid"), "{error}");
    assert!(
        error.contains("operator-policy/refused.json"),
        "the file is not named: {error}"
    );

    // A refused approve does not rewrite it: that would lift the block and forget the earlier refusals.
    let forbidden = rig.file("forbidden.cedar", FORBIDDEN_PERMIT);
    rig.approve(&forbidden, &matrix, &rig.analyser(&forbidden_aware()))
        .expect_err("refused");
    let error = rig
        .boot(Some(&configured), &analyser)
        .expect_err("still blocked");
    assert!(error.starts_with("policy_refusals_invalid"), "{error}");

    // A passing approve is a way back; afterwards the record parses.
    rig.approve(&rig.file("v1.cedar", PAUSE_ONLY), &matrix, &analyser)
        .expect("baseline");
    assert!(rig.boot(None, &analyser).is_ok());
    std::fs::write(dir.join(REFUSALS_FILE), "{").expect("damage again");
    // With a snapshot the same damage is a notice, not a lock-out.
    let boot = rig
        .boot(None, &analyser)
        .expect("the snapshot still serves");
    assert_eq!(boot.text.as_deref(), Some(PAUSE_ONLY));
    assert!(
        boot.notices
            .iter()
            .any(|n| n.code == "policy_refusals_invalid"),
        "{:?}",
        boot.notices
    );
    rig.approve(&rig.file("v2.cedar", PAUSE_AND_RESUME), &matrix, &analyser)
        .expect("a passing approve");
    let repaired = rig.boot(Some(&configured), &analyser).expect("boot");
    assert!(
        repaired.notices.is_empty(),
        "the record was not rewritten: {:?}",
        repaired.notices
    );
}

#[test]
fn a_refusal_is_cleared_only_once_the_snapshot_is_written() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let configured = rig.file("operator.cedar", FORBIDDEN_PERMIT);
    let refusing = rig.analyser(&refuse(10, "counterexample"));
    rig.approve(&configured, &matrix, &refusing)
        .expect_err("refused");

    // The same bytes now pass analysis, but the approval is killed before the replacement.
    let passing = rig.safe();
    let stopped = rig
        .approve_with(&configured, &matrix, &passing, &mut |stage| {
            stage != Stage::TempWritten
        })
        .expect_err("stopped");
    assert_eq!(stopped.code(), "policy_approval_interrupted");
    let boot = rig.boot(Some(&configured), &passing).expect("boot");
    assert_eq!(
        boot.text, None,
        "the refusal was forgotten before the snapshot existed"
    );
    assert_eq!(boot.notices[0].code, "policy_rejected");
}

#[test]
fn a_failed_marker_write_does_not_turn_a_replaced_snapshot_into_a_failure() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let dir = snapshot_dir(&rig.home());
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    // The marker's name is taken by a directory: it cannot be written.
    std::fs::create_dir(dir.join(ADOPTED_FILE)).expect("block the marker");
    let policy = rig.file("v1.cedar", PAUSE_ONLY);
    // A marker with no snapshot reads as a lost approval, so the matrix is accepted by digest.
    let accepted = sha256(MATRIX.as_bytes());
    let approved = maos_bin::policy_gate::approve(
        &ApproveInputs {
            home: &rig.home(),
            policy: &policy,
            matrix: &matrix,
            analyser: &rig.safe(),
            accept_matrix_change: Some(&accepted),
        },
        &mut |_| true,
    )
    .expect("the snapshot was replaced: that is a success with a warning");
    assert!(
        approved
            .warnings
            .iter()
            .any(|w| w.contains("adopted marker")),
        "{:?}",
        approved.warnings
    );
    assert_eq!(
        rig.boot(None, &rig.safe()).expect("boot").text.as_deref(),
        Some(PAUSE_ONLY)
    );
}

#[test]
fn the_boot_row_names_the_served_policy_and_the_candidate_through_the_production_path() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let analyser = rig.safe();
    rig.approve(&rig.file("v1.cedar", PAUSE_ONLY), &matrix, &analyser)
        .expect("baseline");
    let configured = rig.file("operator.cedar", PAUSE_AND_RESUME);

    let rows = Mutex::new(Vec::new());
    // No analyser executable: the background analysis ends at once and runs no script.
    let nothing = Analyser {
        binary: None,
        solver: None,
        timeout: Duration::from_secs(1),
    };
    let boot = prepare_boot(Some(&rig.home()), Some(&configured), nothing, &|row| {
        rows.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(row.clone());
    })
    .expect("boot");
    assert_eq!(boot.text.as_deref(), Some(PAUSE_ONLY));
    let rows = rows.into_inner().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(rows.len(), 1, "one boot row");
    let row = &rows[0];
    assert_eq!(row["event"], "operator_policy_boot");
    assert_eq!(row["source"], "snapshot");
    assert_eq!(row["policy_sha256"], sha256(PAUSE_ONLY.as_bytes()));
    assert_eq!(row["matrix_sha256"], sha256(MATRIX.as_bytes()));
    assert_eq!(row["analyser_version"], "stand-in 1");
    assert_eq!(row["candidate_sha256"], sha256(PAUSE_AND_RESUME.as_bytes()));
    assert!(
        !row.to_string().contains("permit("),
        "policy text in the row"
    );
}

#[test]
fn a_tool_that_floods_stderr_is_still_judged_by_its_report() {
    let _guard = serial();
    let rig = Rig::new();
    let matrix = rig.file("matrix.cedar", MATRIX);
    let noisy = rig.analyser(&format!("head -c 200000 /dev/zero >&2 || exit 99\n{SAFE}"));
    rig.approve(&rig.file("v1.cedar", PAUSE_ONLY), &matrix, &noisy)
        .expect("a passing report behind a long stderr");
}

/// Story 43.14 — what `maos preflight` says when the installation cannot analyse a policy.
#[test]
fn preflight_names_an_absent_tool_a_wrong_solver_and_an_unpinned_platform() {
    let _serial = serial();
    let dir = tempfile::tempdir().expect("temp dir");
    let tool = dir.path().join("maos-policy-check");
    let solver = dir.path().join("cvc5");
    let analyser = |binary: &Path, solver: &Path| Analyser {
        binary: Some(binary.to_path_buf()),
        solver: Some(solver.to_path_buf()),
        timeout: Duration::from_secs(1),
    };
    let found = |platform: &str| {
        maos_bin::policy_gate::installation_finding(&analyser(&tool, &solver), platform)
            .map(|finding| (finding.code, finding.failure))
    };
    assert_eq!(
        found("linux-x86_64"),
        Some(("policy_check_unavailable", false))
    );
    std::fs::write(&tool, b"tool").expect("tool");
    assert_eq!(
        found("linux-x86_64"),
        Some(("policy_check_unavailable", false))
    );
    std::fs::write(&solver, b"not the pinned solver").expect("solver");
    for platform in ["linux-x86_64", "linux-aarch64", "macos-aarch64"] {
        assert_eq!(
            found(platform),
            Some(("policy_check_digest_mismatch", true)),
            "{platform}"
        );
    }
    assert_eq!(
        found("linux-riscv64"),
        Some(("policy_check_platform_unsupported", false))
    );
    // The pinned solver, where this machine has it (CI provisions it for the policy jobs).
    if let Some(pinned) = std::env::var_os("POLICY_CHECK_CVC5").map(PathBuf::from) {
        if pinned.is_file() {
            assert_eq!(
                maos_bin::policy_gate::installation_finding(
                    &analyser(&tool, &pinned),
                    &maos_bin::policy_gate::platform_key()
                ),
                None
            );
        }
    }
}
