//! Story 43.13 (R14) end to end: the Host's gate (`maos_bin::policy_gate`) over the real `policy-check`
//! binary and the pinned cvc5. Every result below is decided by the solver and the real evaluator;
//! the stand-in analyser tests of the gate's own states are in `crates/maos-bin/tests/policy_gate.rs`.
//!
//! **Plants (one site each):**
//! - `crates/maos-bin/src/policy_gate.rs`, `approve`: replace `analyse(...)?` by an `Analysed` that always
//!   passes → red: `a_forbidden_permit_has_a_replayed_counterexample_and_the_previous_snapshot_stays`.
//! - `crates/maos-policy-check/src/analysis.rs`, the widening check: skip it → red: `a_widening_is_refused_until_the_matrix_is_edited_and_the_edit_is_audited`.

mod support;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use maos_bin::operator_wiring::{OperatorAdmission, SsoOff};
use maos_bin::policy_gate::{
    approve, load_snapshot, resolve_boot, snapshot_dir, Analyser, ApproveInputs, BootInputs,
    BootPolicy, PolicySource, Refusal, AUDIT_FILE, SNAPSHOT_FILE,
};
use maos_control::{Admission, OperatorCommand};
use maos_domain::ports::BearerAdmission;
use support::{real_solver, FORBIDDEN_PERMIT, MATRIX, SAFE_POLICY};

/// The files `docs/samples/operator-policy/` ships: what an operator starts from.
const SAMPLE_MATRIX: &str = include_str!("../../../docs/samples/operator-policy/matrix.cedar");
const SAMPLE_POLICY: &str = include_str!("../../../docs/samples/operator-policy/operator.cedar");

const PAUSE_AND_RESUME_MATRIX: &str = r#"
@matrix("forbidden")
permit(principal, action == Operator::Action::"approval.approve", resource)
  when { context.actor_kind == "single_bearer" };

@matrix("approved")
permit(principal == Operator::Actor::"operator:single-bearer",
       action == Operator::Action::"spirit.pause", resource);
@matrix("approved")
permit(principal == Operator::Actor::"operator:single-bearer",
       action == Operator::Action::"spirit.resume", resource);
"#;

const PAUSE_AND_RESUME: &str = r#"
permit(principal == Operator::Actor::"operator:single-bearer",
       action == Operator::Action::"spirit.pause", resource);
permit(principal == Operator::Actor::"operator:single-bearer",
       action == Operator::Action::"spirit.resume", resource);
"#;

struct World {
    dir: tempfile::TempDir,
    analyser: Analyser,
}

impl World {
    fn new() -> Option<Self> {
        let solver = real_solver()?;
        Some(Self {
            dir: tempfile::tempdir().expect("tempdir"),
            analyser: Analyser {
                binary: Some(PathBuf::from(env!("CARGO_BIN_EXE_maos-policy-check"))),
                solver: Some(solver),
                timeout: Duration::from_secs(300),
            },
        })
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, text).expect("write");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        path
    }

    fn approve(&self, policy: &Path, matrix: &Path) -> Result<(), Refusal> {
        self.approve_accepting(policy, matrix, None)
    }

    fn approve_accepting(
        &self,
        policy: &Path,
        matrix: &Path,
        accept: Option<&str>,
    ) -> Result<(), Refusal> {
        approve(
            &ApproveInputs {
                home: &self.home(),
                policy,
                matrix,
                analyser: &self.analyser,
                accept_matrix_change: accept,
            },
            &mut |_| true,
        )
        .map(|_| ())
    }

    fn boot(&self, configured: Option<&Path>) -> BootPolicy {
        resolve_boot(&BootInputs {
            home: Some(&self.home()),
            configured,
            analyser: &self.analyser,
        })
        .expect("boot")
    }

    fn snapshot_bytes(&self) -> Vec<u8> {
        std::fs::read(snapshot_dir(&self.home()).join(SNAPSHOT_FILE)).expect("snapshot")
    }

    fn audit_rows(&self) -> Vec<serde_json::Value> {
        std::fs::read_to_string(snapshot_dir(&self.home()).join(AUDIT_FILE))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).expect("a JSON row"))
            .collect()
    }
}

fn permits(boot: BootPolicy, command: &OperatorCommand) -> bool {
    let admission = OperatorAdmission::from_boot(Arc::new(SsoOff), boot).expect("admission");
    let principal = admission
        .authenticate(BearerAdmission::after_constant_time_match(), None)
        .expect("principal");
    matches!(
        admission.authorize(&principal, command),
        Admission::Permit { .. }
    )
}

fn resume() -> OperatorCommand {
    OperatorCommand::Resume {
        spirit_id: "spirit-a".into(),
    }
}

fn sha256(text: &str) -> String {
    maos_policy_check::pins::sha256_hex(text.as_bytes())
}

#[test]
fn a_good_policy_is_approved_by_the_real_analysis_and_served_after_a_restart() {
    let Some(world) = World::new() else { return };
    let matrix = world.file("matrix.cedar", MATRIX);
    let policy = world.file("policy.cedar", SAFE_POLICY);
    assert!(
        world.boot(None).text.is_none(),
        "an unprovisioned Host serves nothing before the first approval"
    );
    world
        .approve(&policy, &matrix)
        .expect("a policy equal to the baseline passes");

    let snapshot = load_snapshot(&snapshot_dir(&world.home()))
        .expect("valid")
        .expect("recorded");
    assert_eq!(snapshot.policy_sha256, sha256(SAFE_POLICY));
    assert_eq!(snapshot.matrix_sha256, sha256(MATRIX));
    assert!(
        snapshot.analyser_version.contains("cvc5 1.3.1"),
        "{}",
        snapshot.analyser_version
    );
    let boot = world.boot(None);
    assert_eq!(boot.source, PolicySource::Snapshot);
    assert!(permits(
        boot,
        &OperatorCommand::Pause {
            spirit_id: "spirit-a".into()
        }
    ));
}

#[test]
fn a_forbidden_permit_has_a_replayed_counterexample_and_the_previous_snapshot_stays() {
    let Some(world) = World::new() else { return };
    let matrix = world.file("matrix.cedar", MATRIX);
    world
        .approve(&world.file("v1.cedar", SAFE_POLICY), &matrix)
        .expect("baseline");
    let before = world.snapshot_bytes();

    let refusal = world
        .approve(&world.file("bad.cedar", FORBIDDEN_PERMIT), &matrix)
        .expect_err("the bearer may approve: forbidden");
    assert_eq!(refusal.code(), "counterexample");
    assert_eq!(refusal.exit_code(), 10);
    assert!(
        refusal
            .detail()
            .contains("approved_forbidden_authorizations"),
        "{refusal}"
    );
    assert!(refusal.detail().contains("approval.approve"), "{refusal}");
    assert_eq!(world.snapshot_bytes(), before);
    assert_eq!(
        world.audit_rows().len(),
        2,
        "a refusal wrote an approval row"
    );
    assert!(!permits(
        world.boot(None),
        &OperatorCommand::Resume {
            spirit_id: "spirit-a".into()
        }
    ));
}

#[test]
fn a_widening_is_refused_until_the_matrix_is_edited_and_the_edit_is_audited() {
    let Some(world) = World::new() else { return };
    let matrix = world.file("matrix.cedar", MATRIX);
    world
        .approve(&world.file("v1.cedar", SAFE_POLICY), &matrix)
        .expect("baseline");
    let wider = world.file("wider.cedar", PAUSE_AND_RESUME);
    let before = world.snapshot_bytes();

    // Widened without editing the matrix: refused as an unapproved widening.
    let refusal = world
        .approve(&wider, &matrix)
        .expect_err("unapproved widening");
    assert_eq!(refusal.code(), "counterexample");
    assert!(
        refusal
            .detail()
            .contains("no_unapproved_widening_against_matrix"),
        "{refusal}"
    );
    assert_eq!(world.snapshot_bytes(), before);
    assert!(
        !permits(world.boot(Some(&wider)), &resume()),
        "the widening is live"
    );

    // The operator edits the matrix first, then approves.
    let widened_matrix = world.file("matrix.cedar", PAUSE_AND_RESUME_MATRIX);
    let accepted = sha256(PAUSE_AND_RESUME_MATRIX);
    let refusal = world
        .approve(&wider, &widened_matrix)
        .expect_err("a changed matrix is not taken silently");
    assert_eq!(refusal.code(), "policy_matrix_change_unaccepted");
    world
        .approve_accepting(&wider, &widened_matrix, Some(&accepted))
        .expect("the matrix now approves it");
    let rows = world.audit_rows();
    assert_eq!(rows.len(), 4, "approving and approved, twice");
    let last = &rows[3];
    assert_eq!(last["event"], "operator_policy_approved");
    assert_eq!(last["matrix_sha256"], sha256(PAUSE_AND_RESUME_MATRIX));
    assert_eq!(last["previous_matrix_sha256"], sha256(MATRIX));
    assert_eq!(last["matrix_changed"], true);
    assert_eq!(last["policy_sha256"], sha256(PAUSE_AND_RESUME));
    let raw = std::fs::read_to_string(snapshot_dir(&world.home()).join(AUDIT_FILE)).expect("rows");
    for text in [PAUSE_AND_RESUME, SAFE_POLICY, "permit(", "spirit.pause"] {
        assert!(
            !raw.contains(text.trim()),
            "the audit row holds policy text: {raw}"
        );
    }
    assert!(permits(world.boot(None), &resume()));
}

#[test]
fn a_rejected_candidate_left_in_the_configured_file_is_judged_by_the_real_analysis_at_every_boot() {
    let Some(world) = World::new() else { return };
    let matrix = world.file("matrix.cedar", MATRIX);
    world
        .approve(&world.file("v1.cedar", SAFE_POLICY), &matrix)
        .expect("baseline");
    let configured = world.file("operator.cedar", FORBIDDEN_PERMIT);
    for _restart in 0..2 {
        let boot = world.boot(Some(&configured));
        assert_eq!(boot.source, PolicySource::Snapshot);
        assert_eq!(boot.text.as_deref(), Some(SAFE_POLICY));
        assert_eq!(boot.notices.len(), 1);
        assert_eq!(boot.notices[0].code, "policy_rejected");
        assert!(
            boot.notices[0].detail.contains("counterexample"),
            "{:?}",
            boot.notices
        );
    }
}

#[test]
fn the_shipped_sample_matrix_approves_the_shipped_sample_policy() {
    let Some(world) = World::new() else { return };
    let matrix = world.file("matrix.cedar", SAMPLE_MATRIX);
    let policy = world.file("operator.cedar", SAMPLE_POLICY);
    world
        .approve(&policy, &matrix)
        .expect("the files an operator starts from pass");
    let boot = world.boot(Some(&policy));
    assert_eq!(boot.source, PolicySource::Snapshot);
    assert!(boot.notices.is_empty(), "{:?}", boot.notices);
}
