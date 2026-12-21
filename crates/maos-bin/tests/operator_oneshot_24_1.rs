//! Story 24.1 S4b (D-24-1-06 A, AC4) — the two direct one-shots (`legal-hold-release`,
//! `collective-erase`) admit the operator BEFORE their first effect.
//!
//! # What runs where
//! * **Real children** (`CARGO_BIN_EXE_maos`, isolated temp homes): the production resolver reads
//!   the installed registry at `/etc/maos/trust` and has NO override, so a test cannot install
//!   trust for a child. Every child therefore proves the *refusal* half end to end: no installed
//!   registry, a caller-selected policy / verifier / trust root, home/config indirection — each is
//!   a TRUST refusal (`operator_trust_*`, exit 78), never a downstream backend failure, with zero
//!   decision rows, zero effect and no credential canary anywhere.
//! * **In-process** (`operator_oneshot::admit` + `OperatorTrust::resolve_under` over a real
//!   installer-layout registry and a real Transparency Log): absent / unauthorized / permitted
//!   identities for each arm's request, distinct typed exits, decision rows, effect counters, and
//!   the installed-trust positive controls. The arm bodies are pinned by a source-order scan
//!   (admission strictly before the first effect).
//!
//! # Plants (documented, one site each; red test named)
//! * the release authority is the Host-global hold store, not the audit shard — in
//!   `main.rs`, `admit_direct_one_shot`, the anchor
//!   `        DirectEffect::Release { .. } => (global_dir, memory_db_path),` → replace
//!   `memory_db_path` with `audit_db_path`. Red:
//!   `tenant_shard_permit_cannot_authorize_the_global_hold_release`.
//! * admission before stateful boot — `main.rs`, the early call
//!   `        Some(plan) => Some(admit_direct_one_shot(` → replace with
//!   `        Some(plan) if std::env::var_os("MAOS_LOOM_POSTGRES").is_none() => Some(admit_direct_one_shot(`
//!   (a backend-configured child is then never admitted before the backend boot). Red:
//!   `a_denied_child_never_contacts_the_backend_or_binds_the_tenant`.
//! * redacted target — `operator_oneshot.rs`, the permit write
//!   `                    &crate::operator_wiring::durable_target(&target),\n                    action.key(),\n                )?;\n                Ok(Admitted {`
//!   → replace the target argument with `&target.key(),`. Red:
//!   `release_child_writes_a_joined_attributed_completion_and_redacted_rows`.
//! * joined completion — `operator_oneshot.rs`, `record_completion`, the line
//!   `        "operation_id": admitted.correlation,` → `        "operation_id": "none",`. Red:
//!   `a_completion_row_is_joined_to_its_decision_and_a_failed_append_is_typed`,
//!   `release_child_writes_a_joined_attributed_completion_and_redacted_rows`.
//! * failed append stays typed — `operator_oneshot.rs`, the last line of `record_completion`
//!   `    .map_err(|_| Refusal::new("operator_completion_receipt_missing", EXIT_RECEIPT_MISSING))`
//!   → `    .or(Ok(()))`. Red: `a_completion_row_is_joined_to_its_decision_and_a_failed_append_is_typed`.
//! * typed outage — `operator_oneshot.rs`, `verify_assertion`, the arm
//!   `            Ok(None) | Err(OperatorVerifyFailure::Unavailable) => Err(Refusal::new(` →
//!   `            Ok(None) => Err(Refusal::new(` and `Err(OperatorVerifyFailure::Invalid)` → `Err(_)`.
//!   Red: `a_verifier_that_fails_after_its_health_check_is_unavailable_not_invalid`.
//! * honor a caller policy — delete `"MAOS_PDP_POLICY_INLINE",` from `OVERRIDE_ENV`
//!   (`operator_trust.rs`). Red: `caller_selected_policy_is_a_trust_refusal_on_both_children`.
//! * honor a caller verifier — delete `"MAOS_SSO_JWKS",` from `OVERRIDE_ENV`. Red:
//!   `caller_selected_verifier_is_a_trust_refusal_on_both_children`.
#![cfg(all(feature = "network", unix))]

use std::cell::Cell;
use std::fs::{self, File};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::Mutex;

use maos_bin::operator_oneshot::{
    admit, Authority, Credentials, OneShotRequest, Refusal, EXIT_AUDIT, EXIT_FORBIDDEN, EXIT_TRUST,
    EXIT_UNAUTHENTICATED,
};
use maos_bin::operator_trust::{OperatorTrust, OVERRIDE_ENV};
use maos_domain::invariants::i4::ApprovalDecision;
use maos_domain::ports::{ActorProjection, DecisionStage, OperatorDecisionRecord};
use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

#[path = "support/operator_trust_fixture_24_1.rs"]
mod operator_trust_fixture_24_1;
use operator_trust_fixture_24_1::permit_single_bearer;

#[path = "support/operator_plane_support_24.rs"]
mod operator_plane_support_24;
#[path = "support/shell_world_16_2.rs"]
#[allow(dead_code)]
mod shell_world;
use operator_plane_support_24::*;

/// Env mutation and child spawns share the process environment: serialize every test.
static ENV: Mutex<()> = Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    ENV.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// The database artifact the in-process registry pins.
const DATABASE: &str = "transparency.sqlite";

fn authority(dir: &File) -> Authority<'_> {
    Authority {
        dir,
        database: std::ffi::OsStr::new(DATABASE),
        backend_uri: None,
    }
}

/// ES256 fixture (P-256, `kid` k1; exp 2100-01-01). Issuer `https://idp.example`, audience `maos`.
const JWKS: &str = r#"{"keys":[{"kty":"EC","crv":"P-256","kid":"k1","alg":"ES256","use":"sig","x":"ST8AiSRibQ2P4pD20pTvInCuo0kq20KbfcxSquutngk","y":"qQ6YLd3Wq-QnErsX4PAyl_3-UH134w7pm9UetwzHR6M"}]}"#;
const ALICE: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6ImsxIn0.eyJpc3MiOiJodHRwczovL2lkcC5leGFtcGxlIiwiYXVkIjoibWFvcyIsInN1YiI6ImFsaWNlIiwiZXhwIjo0MTAyNDQ0ODAwLCJpYXQiOjE3MDAwMDAwMDB9.21-FyRndJNdQoge_TNZ5yznmKqWbqzKIOjA1w3ohV5xjw97UMheVPudMMxngaS4nUUi8jnJV7getbC45iBv85g";
const BOB: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6ImsxIn0.eyJpc3MiOiJodHRwczovL2lkcC5leGFtcGxlIiwiYXVkIjoibWFvcyIsInN1YiI6ImJvYiIsImV4cCI6NDEwMjQ0NDgwMCwiaWF0IjoxNzAwMDAwMDAwfQ.mym7K6Ip4ZkDTQLpIwJxn0OqIxlrS8ek9fwX5-dDlNNiD8R6Vm6tItv7tT_DQ62Ft4ZDs_mvxhO2_6XFo6kdlA";
/// Alice's claims, audience `other` (valid signature).
const ALICE_WRONG_AUDIENCE: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6ImsxIn0.eyJpc3MiOiJodHRwczovL2lkcC5leGFtcGxlIiwiYXVkIjoib3RoZXIiLCJzdWIiOiJhbGljZSIsImV4cCI6NDEwMjQ0NDgwMCwiaWF0IjoxNzAwMDAwMDAwfQ.BemaNa5pILTnA0aiPJ9MWEQHNl5wSD0KQM6BxIr65eHOVcJ-4xsEhHnHKBReVWR-vhaIg7qLJW-8r5v47T2_Kg";
/// Alice's exact claims signed by a key the installer never pinned (a caller-selected key).
const ALICE_CALLER_KEY: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6ImsxIn0.eyJpc3MiOiJodHRwczovL2lkcC5leGFtcGxlIiwiYXVkIjoibWFvcyIsInN1YiI6ImFsaWNlIiwiZXhwIjo0MTAyNDQ0ODAwLCJpYXQiOjE3MDAwMDAwMDB9.5i2bwOZoIhzttPlKXwJHGxD1BBlJNevmVwV2AhVDO_tvw5nTYsdseMDty-tpiPbDsHjDBb78ySlB4z18vOG4Tg";

/// Alice (verified SSO) may release `held-principal` and erase one exact collective row; the shared
/// bearer may erase that row but not release. Nobody else holds a permit.
fn sso_policy() -> String {
    let alice = r#"Operator::Actor::"operator:sso:19:https://idp.example:alice""#;
    format!(
        r#"permit(principal == {alice}, action == Operator::Action::"legal_hold.release", resource == Operator::Resource::"legal_hold:{PRINCIPAL}");
permit(principal == {alice}, action == Operator::Action::"collective.erase", resource == Operator::Resource::"collective:({TENANT},{PID},default,{KEY})");
"#
    )
}

fn bearer_policy() -> String {
    format!(
        r#"permit(principal == Operator::Actor::"operator:single-bearer", action == Operator::Action::"collective.erase", resource == Operator::Resource::"collective:({TENANT},{PID},default,{KEY})");
"#
    )
}

// ------------------------------------------------------------------ in-process world

struct World {
    _tmp: tempfile::TempDir,
    trust: PathBuf,
    store: PathBuf,
    uid: u32,
    log: TransparencyLogAdapter,
}

impl World {
    fn new(sso_on: bool) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let trust = root.join("trust");
        let store = root.join("store");
        fs::create_dir(&trust).unwrap();
        fs::create_dir(&store).unwrap();
        fs::set_permissions(&trust, fs::Permissions::from_mode(0o755)).unwrap();
        let uid = fs::metadata(&root).unwrap().uid();
        let db = store.join("transparency.sqlite");
        let log = TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 1).unwrap();
        let world = Self {
            _tmp: tmp,
            trust,
            store,
            uid,
            log,
        };
        world.install(sso_on);
        world
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.trust.join(name);
        let _ = fs::remove_file(&path);
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    }

    fn install(&self, sso_on: bool) {
        self.write(
            "operator.cedar",
            &if sso_on {
                sso_policy()
            } else {
                bearer_policy()
            },
        );
        self.write("jwks.json", JWKS);
        let sso = if sso_on {
            json!({ "mode": "on", "issuers": ["https://idp.example"], "audience": "maos",
                    "algorithms": ["ES256"], "jwks_file": "jwks.json" })
        } else {
            json!({ "mode": "off" })
        };
        let registry = json!({ "version": 1, "stores": [{
            "store": self.store,
            "device": fs::metadata(&self.store).unwrap().dev(),
            "inode": fs::metadata(&self.store).unwrap().ino(),
            "database": DATABASE,
            "bearer_sha256": hex::encode(Sha256::digest(BEARER.as_bytes())),
            "policy_file": "operator.cedar",
            "sso": sso,
        }]});
        self.write("registry.json", &registry.to_string());
    }

    fn hold(&self) {
        self.log
            .place_legal_hold(PRINCIPAL, "case", None, 1)
            .unwrap();
    }

    fn rows(&self) -> Vec<ApprovalDecision> {
        self.log.query_approvals(None).unwrap()
    }

    fn decisions(&self) -> Vec<OperatorDecisionRecord> {
        self.rows()
            .iter()
            .filter_map(OperatorDecisionRecord::from_approval_decision)
            .collect()
    }

    /// The arm's admission, over this world's installed registry; `effect` runs only when it
    /// admits. Returns the typed refusal when it does not.
    fn run(
        &self,
        credentials: Credentials,
        request: &OneShotRequest,
        journal_ok: bool,
        effect: &dyn Fn(),
    ) -> Result<(), Refusal> {
        let store = File::open(&self.store).unwrap();
        admit(
            &authority(&store),
            &|id| OperatorTrust::resolve_under(&self.trust, self.uid, id),
            &|| Ok(credentials.clone()),
            request,
            "oneshot.test",
            &|row| {
                if journal_ok {
                    self.log
                        .insert_approval_decision(row)
                        .map_err(|error| error.to_string())
                } else {
                    Err("injected journal fault".to_owned())
                }
            },
        )
        .map(|_| effect())
    }
}

fn creds(bearer: Option<&str>, assertion: Option<&str>) -> Credentials {
    Credentials {
        bearer: bearer.map(str::to_owned),
        assertion: assertion.map(str::to_owned),
    }
}

fn release() -> OneShotRequest {
    OneShotRequest::LegalHoldRelease {
        principal: PRINCIPAL.to_owned(),
    }
}

fn erase() -> OneShotRequest {
    OneShotRequest::CollectiveErase {
        tenant: TENANT.to_owned(),
        pid: PID,
        namespace: "default".to_owned(),
        key: KEY.to_owned(),
    }
}

fn refusal(result: Result<(), Refusal>) -> (String, i32) {
    let error = result.expect_err("must be refused");
    (error.code().to_owned(), error.exit_code())
}

// ---------------------------------------------------- in-process: negatives first

#[test]
fn absent_identity_is_refused_on_both_requests_with_no_row_and_no_effect() {
    let _g = lock();
    let world = World::new(true);
    world.hold();
    let effects = Cell::new(0u32);
    for request in [release(), erase()] {
        let got = refusal(world.run(creds(None, None), &request, true, &|| {
            effects.set(effects.get() + 1)
        }));
        assert_eq!(
            got,
            (
                "operator_credentials_missing".to_owned(),
                EXIT_UNAUTHENTICATED
            )
        );
        // A bearer without the assertion SSO requires is a distinct typed refusal.
        let got = refusal(world.run(creds(Some(BEARER), None), &request, true, &|| {
            effects.set(effects.get() + 1)
        }));
        assert_eq!(
            got,
            (
                "operator_assertion_required".to_owned(),
                EXIT_UNAUTHENTICATED
            )
        );
    }
    assert_eq!(effects.get(), 0, "a refused child reaches no effect");
    assert!(world.decisions().is_empty(), "nobody to attribute: no row");
    assert!(world.log.is_under_legal_hold(PRINCIPAL).unwrap());
}

#[test]
fn unverifiable_proof_is_refused_before_policy_on_both_requests() {
    let _g = lock();
    let world = World::new(true);
    let effects = Cell::new(0u32);
    let bump = || effects.set(effects.get() + 1);
    for request in [release(), erase()] {
        // Wrong bearer, even with Alice's valid assertion.
        assert_eq!(
            refusal(world.run(creds(Some(BAD_BEARER), Some(ALICE)), &request, true, &bump)),
            ("operator_bearer_invalid".to_owned(), EXIT_UNAUTHENTICATED)
        );
        // A caller-selected key, a wrong audience and garbage: all invalid, none authorizes.
        for bad in [ALICE_CALLER_KEY, ALICE_WRONG_AUDIENCE, ASSERTION_CANARY] {
            let got = refusal(world.run(creds(Some(BEARER), Some(bad)), &request, true, &bump));
            assert_eq!(
                got,
                (
                    "operator_assertion_invalid".to_owned(),
                    EXIT_UNAUTHENTICATED
                ),
                "{bad}"
            );
            assert!(!got.0.contains(bad), "the refusal never echoes the proof");
        }
    }
    assert_eq!(effects.get(), 0);
    assert!(world.decisions().is_empty());
}

#[test]
fn an_unexpected_assertion_is_refused_when_sso_is_explicitly_off() {
    let _g = lock();
    let world = World::new(false);
    let effects = Cell::new(0u32);
    let got = refusal(
        world.run(creds(Some(BEARER), Some(ALICE)), &erase(), true, &|| {
            effects.set(1)
        }),
    );
    assert_eq!(
        got,
        (
            "operator_assertion_unexpected".to_owned(),
            EXIT_UNAUTHENTICATED
        )
    );
    assert_eq!(effects.get(), 0);
    assert!(world.decisions().is_empty());
}

#[test]
fn an_unauthorized_identity_is_denied_with_a_journalled_denial_on_both_requests() {
    let _g = lock();
    let world = World::new(true);
    world.hold();
    let effects = Cell::new(0u32);
    let bump = || effects.set(effects.get() + 1);
    for (request, action, target) in [
        (
            release(),
            "legal_hold.release",
            "legal_hold:redacted".to_owned(),
        ),
        (
            erase(),
            "collective.erase",
            format!("collective:({TENANT},{PID},default,{KEY})"),
        ),
    ] {
        // Bob is authenticated (valid bearer + valid assertion) but holds no permit.
        let before = world.decisions().len();
        let got = refusal(world.run(creds(Some(BEARER), Some(BOB)), &request, true, &bump));
        assert_eq!(got, ("operator_forbidden".to_owned(), EXIT_FORBIDDEN));
        let rows = world.decisions();
        assert_eq!(rows.len(), before + 1, "exactly one denial row");
        let row = rows.last().unwrap();
        assert!(!row.allowed);
        assert_eq!(row.stage, DecisionStage::PolicyAdmission);
        assert_eq!(row.action, action);
        assert_eq!(row.target, target);
        assert!(
            !row.target.contains(PRINCIPAL),
            "no principal in a stored row"
        );
        assert_eq!(
            row.actor,
            ActorProjection::HumanSso {
                issuer: "https://idp.example".to_owned(),
                subject: "bob".to_owned()
            }
        );
    }
    assert_eq!(effects.get(), 0, "denied reaches none of release/erase");
    assert!(
        world.log.is_under_legal_hold(PRINCIPAL).unwrap(),
        "hold unchanged"
    );
}

#[test]
fn the_shared_bearer_is_denied_the_release_it_holds_no_permit_for() {
    let _g = lock();
    let world = World::new(false);
    world.hold();
    let got = refusal(world.run(creds(Some(BEARER), None), &release(), true, &|| {
        panic!("denied must not reach the release")
    }));
    assert_eq!(got, ("operator_forbidden".to_owned(), EXIT_FORBIDDEN));
    let row = world.decisions().pop().unwrap();
    assert_eq!(row.actor, ActorProjection::SingleBearer);
    assert!(!row.allowed);
    assert!(world.log.is_under_legal_hold(PRINCIPAL).unwrap());
}

#[test]
fn a_decision_that_cannot_be_made_durable_is_a_typed_audit_failure_with_no_effect() {
    let _g = lock();
    let world = World::new(true);
    world.hold();
    // Permitted identity, journal fault: the effect never runs.
    let got = refusal(
        world.run(creds(Some(BEARER), Some(ALICE)), &release(), false, &|| {
            panic!("a permit that is not durable must not reach the release")
        }),
    );
    assert_eq!(got, ("operator_audit_failed".to_owned(), EXIT_AUDIT));
    // Denied identity, journal fault: typed audit failure, NOT a journaled 403.
    let got = refusal(
        world.run(creds(Some(BEARER), Some(BOB)), &erase(), false, &|| {
            panic!("never")
        }),
    );
    assert_eq!(got, ("operator_audit_failed".to_owned(), EXIT_AUDIT));
    assert!(world.decisions().is_empty());
    assert!(world.log.is_under_legal_hold(PRINCIPAL).unwrap());
}

// ---------------------------------------------------- in-process: installed-trust positives

#[test]
fn a_permitted_identity_is_journalled_before_the_release_and_reaches_it() {
    let _g = lock();
    let world = World::new(true);
    world.hold();
    assert!(world.log.is_under_legal_hold(PRINCIPAL).unwrap());
    let order = Cell::new((0usize, false));
    let rows_at_effect = Cell::new(0usize);
    world
        .run(creds(Some(BEARER), Some(ALICE)), &release(), true, &|| {
            rows_at_effect.set(world.decisions().len());
            order.set((0, world.log.release_legal_hold(PRINCIPAL).unwrap()));
        })
        .expect("alice is permitted");
    assert_eq!(
        rows_at_effect.get(),
        1,
        "the decision row is durable before the effect"
    );
    assert!(order.get().1, "the guarded release ran");
    assert!(!world.log.is_under_legal_hold(PRINCIPAL).unwrap());
    let row = world.decisions().pop().unwrap();
    assert!(row.allowed);
    assert_eq!(row.action, "legal_hold.release");
    assert_eq!(row.join_key.split('-').next(), Some("oneshot.test"));
    assert_eq!(
        row.actor,
        ActorProjection::HumanSso {
            issuer: "https://idp.example".to_owned(),
            subject: "alice".to_owned()
        }
    );
}

#[test]
fn a_permitted_identity_reaches_the_erase_and_only_that_exact_target() {
    let _g = lock();
    let world = World::new(true);
    let effects = Cell::new(0u32);
    world
        .run(creds(Some(BEARER), Some(ALICE)), &erase(), true, &|| {
            effects.set(effects.get() + 1)
        })
        .expect("alice is permitted to erase the exact row");
    assert_eq!(effects.get(), 1);
    // Same actor, different key / namespace / pid: a different resource, no permit.
    for other in [
        OneShotRequest::CollectiveErase {
            tenant: TENANT.to_owned(),
            pid: PID,
            namespace: "default".to_owned(),
            key: "key-2".to_owned(),
        },
        OneShotRequest::CollectiveErase {
            tenant: TENANT.to_owned(),
            pid: PID,
            namespace: "coordination".to_owned(),
            key: KEY.to_owned(),
        },
        OneShotRequest::CollectiveErase {
            tenant: TENANT.to_owned(),
            pid: PID + 1,
            namespace: "default".to_owned(),
            key: KEY.to_owned(),
        },
        OneShotRequest::CollectiveErase {
            tenant: "team-b".to_owned(),
            pid: PID,
            namespace: "default".to_owned(),
            key: KEY.to_owned(),
        },
    ] {
        let got = refusal(
            world.run(creds(Some(BEARER), Some(ALICE)), &other, true, &|| {
                panic!("only the permitted triple reaches the erase")
            }),
        );
        assert_eq!(got.0, "operator_forbidden");
    }
    assert_eq!(effects.get(), 1);
}

#[test]
fn the_labelled_single_bearer_is_admitted_for_its_own_permit_with_sso_off() {
    let _g = lock();
    let world = World::new(false);
    let effects = Cell::new(0u32);
    world
        .run(creds(Some(BEARER), None), &erase(), true, &|| {
            effects.set(1)
        })
        .expect("single-bearer permit");
    assert_eq!(effects.get(), 1);
    let row = world.decisions().pop().unwrap();
    assert_eq!(row.actor, ActorProjection::SingleBearer);
    assert!(row.allowed);
}

#[test]
fn operator_allow_is_necessary_not_sufficient_the_guard_after_admission_still_decides() {
    let _g = lock();
    // Admission permits; the existing guard (here: the hold is gone) still answers `false`.
    let world = World::new(true);
    let released = Cell::new(Some(true));
    world
        .run(creds(Some(BEARER), Some(ALICE)), &release(), true, &|| {
            released.set(Some(world.log.release_legal_hold(PRINCIPAL).unwrap()));
        })
        .unwrap();
    assert_eq!(
        released.get(),
        Some(false),
        "no hold existed: the guard, not the operator, decided"
    );
}

#[test]
fn caller_selected_trust_inputs_are_refused_in_process_before_any_credential_is_read() {
    let _g = lock();
    let world = World::new(true);
    let read = Cell::new(0u32);
    for name in OVERRIDE_ENV {
        std::env::set_var(name, "/tmp/attacker-chosen");
        let store = File::open(&world.store).unwrap();
        let got = admit(
            &authority(&store),
            &|id| OperatorTrust::resolve_under(&world.trust, world.uid, id),
            &|| {
                read.set(read.get() + 1);
                Ok(creds(Some(BEARER), Some(ALICE)))
            },
            &release(),
            "oneshot.test",
            &|_| panic!("no row on a trust refusal"),
        );
        std::env::remove_var(name);
        let got = got.expect_err(name);
        assert_eq!(got.code(), "operator_trust_caller_override", "{name}");
        assert_eq!(got.exit_code(), EXIT_TRUST);
    }
    assert_eq!(
        read.get(),
        0,
        "credentials are read only after trust resolves"
    );
    assert!(world.decisions().is_empty());
}

#[test]
fn a_store_the_installer_never_registered_is_a_trust_refusal_with_valid_credentials() {
    let _g = lock();
    let world = World::new(true);
    let other = world.trust.parent().unwrap().join("other-store");
    fs::create_dir(&other).unwrap();
    let store = File::open(&other).unwrap();
    let got = admit(
        &authority(&store),
        &|id| OperatorTrust::resolve_under(&world.trust, world.uid, id),
        &|| panic!("credentials must not be read"),
        &release(),
        "oneshot.test",
        &|_| panic!("no row"),
    )
    .expect_err("unregistered");
    assert_eq!(got.code(), "operator_trust_store_not_registered");
    assert_eq!(got.exit_code(), EXIT_TRUST);
}

#[test]
fn credentials_never_reach_a_row_or_a_refusal() {
    let _g = lock();
    let world = World::new(true);
    let canary = format!("{BEARER}-never-journalled");
    let _ = world.run(creds(Some(&canary), Some(ALICE)), &release(), true, &|| {});
    let _ = world.run(creds(Some(BEARER), Some(BOB)), &release(), true, &|| {});
    let _ = world.run(
        creds(Some(BEARER), Some(ASSERTION_CANARY)),
        &release(),
        true,
        &|| {},
    );
    let dump = format!("{:?}", world.rows());
    for secret in [BEARER, ALICE, BOB, ASSERTION_CANARY, canary.as_str()] {
        assert!(
            !dump.contains(secret),
            "{secret} leaked into a decision row"
        );
    }
    assert_eq!(
        format!("{:?}", creds(Some(BEARER), Some(ALICE))),
        "Credentials(<redacted>)"
    );
}

// ------------------------------------------------------------------ real children

#[test]
fn release_arm_admits_before_the_release_and_the_child_refuses_without_trust() {
    let _g = lock();
    let child = Child::new();
    child.seed_hold();
    assert_eq!(child.holds(), 1);
    // Absent identity (no credential at all) and a caller offering every credential: both are the
    // same TRUST refusal (there is no installed registry for this store), never a release.
    for (label, command) in [
        ("absent", child.command("legal-hold-release")),
        (
            "credentialed",
            child.with_credentials(child.command("legal-hold-release")),
        ),
    ] {
        let mut command = command;
        let output = command.output().expect("run the release child");
        assert_trust_refusal(&output, Some("operator_trust_registry_missing"), label);
        assert_eq!(child.holds(), 1, "{label}: the hold is unchanged");
        assert_eq!(child.decision_rows(), 0, "{label}: no decision row");
        assert_no_canary(&child, &output, label);
    }
}

#[test]
fn erase_arm_refuses_before_backend_prerequisites() {
    let _g = lock();
    let child = Child::new();
    // The store exists: the child reaches trust resolution (a missing store is refused earlier,
    // by `an_unadmitted_direct_child_creates_no_store_directory`).
    fs::create_dir_all(child.audit_db().parent().unwrap()).unwrap();
    for (label, command) in [
        ("absent", child.command("collective-erase")),
        (
            "credentialed",
            child.with_credentials(child.command("collective-erase")),
        ),
    ] {
        let mut command = command;
        let output = command.output().expect("run the erase child");
        // The backend prerequisite (`MAOS_LOOM_POSTGRES`) is ALSO absent: the trust refusal
        // outranks it, so a denied child is distinguishable from a missing backend.
        assert_trust_refusal(&output, Some("operator_trust_registry_missing"), label);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !stderr.contains("requires MAOS_LOOM_POSTGRES"),
            "{label}: {stderr}"
        );
        assert_eq!(child.decision_rows(), 0, "{label}");
        assert_no_canary(&child, &output, label);
    }
}

fn caller_selected(names: &[&str], extra: &[(&str, String)], what: &str) {
    for mode in MODES {
        for name in names {
            let child = Child::new();
            child.seed_hold();
            let mut command = child.with_credentials(child.command(mode));
            for (key, value) in extra {
                command.env(key, value);
            }
            // A realistic caller-selected value: a permissive Cedar policy (inline or file), so
            // boot accepts it and the child reaches the arm's trust resolution.
            let policy_file = child.tmp.path().join("caller-policy.cedar");
            fs::write(&policy_file, PERMISSIVE).unwrap();
            let value = match *name {
                "MAOS_PDP_POLICY_INLINE" | "MAOS_PDP_POLICY" => PERMISSIVE.to_owned(),
                "MAOS_PDP_POLICY_FILE" => policy_file.display().to_string(),
                _ => "attacker-chosen".to_owned(),
            };
            command.env(name, value);
            let output = command.output().expect("run the child");
            assert_trust_refusal(
                &output,
                Some("operator_trust_caller_override"),
                &format!("{what} {name} on {mode}"),
            );
            assert_eq!(child.holds(), 1, "{what} {name} on {mode}: hold unchanged");
            assert_eq!(child.decision_rows(), 0);
            assert_no_canary(&child, &output, &format!("{what} {name} on {mode}"));
        }
    }
}

#[test]
fn caller_selected_policy_is_a_trust_refusal_on_both_children() {
    let _g = lock();
    caller_selected(
        &[
            "MAOS_PDP_POLICY_INLINE",
            "MAOS_PDP_POLICY_FILE",
            "MAOS_PDP_POLICY",
        ],
        &[],
        "caller policy",
    );
}

#[test]
fn caller_selected_verifier_is_a_trust_refusal_on_both_children() {
    let _g = lock();
    caller_selected(
        &[
            "MAOS_SSO_JWKS",
            "MAOS_SSO_ISSUERS",
            "MAOS_SSO_AUDIENCE",
            "MAOS_SSO_ALGS",
            "MAOS_SSO_DISCOVERY_ISSUER",
        ],
        &[],
        "caller verifier",
    );
}

#[test]
fn caller_selected_trust_root_is_a_trust_refusal_on_both_children() {
    let _g = lock();
    caller_selected(
        &["MAOS_OPERATOR_TRUST_DIR", "MAOS_OPERATOR_TRUST_REGISTRY"],
        &[],
        "caller trust root",
    );
}

#[test]
fn home_and_config_indirection_cannot_replace_the_trust_root() {
    let _g = lock();
    for mode in MODES {
        let child = Child::new();
        child.seed_hold();
        // A permissive, perfectly protected registry planted where a home/config redirect would
        // point a naive resolver.
        let fake = child.tmp.path().join("fake-etc").join("maos").join("trust");
        fs::create_dir_all(&fake).unwrap();
        // The redirected home's store exists (a direct child never creates one), so the child
        // reaches trust resolution and the fake registry is what it must not honour.
        fs::create_dir_all(child.tmp.path().join("fake-etc").join("audit")).unwrap();
        fs::write(
            fake.join("registry.json"),
            json!({"version":1,"stores":[{"store": child.audit_db().parent().unwrap(),
                "bearer_sha256": hex::encode(Sha256::digest(BAD_BEARER.as_bytes())),
                "policy_file":"operator.cedar","sso":{"mode":"off"}}]})
            .to_string(),
        )
        .unwrap();
        fs::write(
            fake.join("operator.cedar"),
            "permit(principal, action, resource);\n",
        )
        .unwrap();
        let mut command = child.with_credentials(child.command(mode));
        command
            .env("MAOS_HOME", child.tmp.path().join("fake-etc"))
            .env("XDG_CONFIG_DIRS", child.tmp.path().join("fake-etc"))
            .env("XDG_CONFIG_HOME", child.tmp.path().join("fake-etc"))
            .env("HOME", child.tmp.path().join("fake-etc"));
        let output = command.output().expect("run the child");
        assert_trust_refusal(&output, None, mode);
        assert_eq!(child.holds(), 1, "{mode}: nothing was released");
        assert_eq!(child.decision_rows(), 0, "{mode}");
        assert_no_canary(&child, &output, mode);
    }
}

// ------------------------------------------------------------------ real children, installed trust
//
// Trust is installed for the child through the DEBUG-BUILD-ONLY seam
// `MAOS_TEST_ONLY_OPERATOR_TRUST_DIR` (absent from release binaries); everything else is the
// production path.

#[test]
fn release_child_with_installed_trust_permitted_denied_and_absent() {
    let _g = lock();
    let release_policy =
        permit_single_bearer("legal_hold.release", &format!("legal_hold:{PRINCIPAL}"));

    // Absent identity: no bearer at all. Typed refusal, hold unchanged, no row.
    let child = Child::new();
    child.seed_hold();
    let trust = child.install(&release_policy);
    let output = child.run_as("legal-hold-release", &trust, None);
    assert_typed(
        &output,
        "operator_credentials_missing",
        EXIT_UNAUTHENTICATED,
        "absent",
    );
    assert_eq!((child.holds(), child.decision_rows()), (1, 0));

    // A bearer the installer never pinned: distinct code, still no effect or row.
    let output = child.run_as("legal-hold-release", &trust, Some(BAD_BEARER));
    assert_typed(
        &output,
        "operator_bearer_invalid",
        EXIT_UNAUTHENTICATED,
        "wrong bearer",
    );
    assert_eq!((child.holds(), child.decision_rows()), (1, 0));
    assert_no_canary(&child, &output, "wrong bearer");

    // Authenticated but unauthorized (the installed policy permits another principal only).
    let other = child.install(&permit_single_bearer(
        "legal_hold.release",
        "legal_hold:someone-else",
    ));
    let output = child.run_as("legal-hold-release", &other, Some(BEARER));
    assert_typed(
        &output,
        "operator_forbidden",
        EXIT_FORBIDDEN,
        "unauthorized",
    );
    assert_eq!(child.holds(), 1, "denied: the hold is unchanged");
    assert_eq!(child.decision_rows(), 1, "denied: exactly one denial row");

    // Permitted: reaches the guarded release, which removes the hold; one more (allowed) row.
    let trust = child.install(&release_policy);
    let output = child.run_as("legal-hold-release", &trust, Some(BEARER));
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let receipt: Value = serde_json::from_slice(&output.stdout).expect("release receipt");
    assert_eq!(receipt["released"], true);
    assert_eq!(child.holds(), 0, "permitted: the guarded release ran");
    assert_eq!(child.decision_rows(), 2);
}

#[test]
fn erase_child_with_installed_trust_permitted_reaches_the_downstream_prerequisite() {
    let _g = lock();
    let target = format!("collective:({TENANT},{PID},default,{KEY})");
    let child = Child::new();

    // Absent identity.
    let trust = child.install(&permit_single_bearer("collective.erase", &target));
    let output = child.run_as("collective-erase", &trust, None);
    assert_typed(
        &output,
        "operator_credentials_missing",
        EXIT_UNAUTHENTICATED,
        "absent",
    );
    assert_eq!(child.decision_rows(), 0);

    // Unauthorized: the installed policy permits a different key. Typed denial, and the child
    // never reached the backend prerequisite.
    let other = child.install(&permit_single_bearer(
        "collective.erase",
        &format!("collective:({TENANT},{PID},default,key-2)"),
    ));
    let output = child.run_as("collective-erase", &other, Some(BEARER));
    assert_typed(
        &output,
        "operator_forbidden",
        EXIT_FORBIDDEN,
        "unauthorized",
    );
    assert!(!String::from_utf8_lossy(&output.stderr).contains("requires MAOS_LOOM_POSTGRES"));
    assert_eq!(child.decision_rows(), 1);

    // Permitted: admission passes and the child reaches the existing guarded branch, which stops
    // at the (absent here) collective backend: a DISTINCT downstream failure, not a denial.
    let trust = child.install(&permit_single_bearer("collective.erase", &target));
    let output = child.run_as("collective-erase", &trust, Some(BEARER));
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("collective erase requires MAOS_LOOM_POSTGRES"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout_code(&output).starts_with("<no typed refusal"),
        "not an admission refusal"
    );
    assert_eq!(
        child.decision_rows(),
        2,
        "the permit is durable before the downstream guard"
    );
}

// ------------------------------------------------------------------ structure

fn arm<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let from = source.find(start).expect(start);
    let to = from + source[from..].find(end).expect(end);
    &source[from..to]
}

fn before(haystack: &str, first: &str, second: &str) {
    let a = haystack
        .find(first)
        .unwrap_or_else(|| panic!("missing `{first}`"));
    let b = haystack
        .find(second)
        .unwrap_or_else(|| panic!("missing `{second}`"));
    assert!(a < b, "`{first}` must come before `{second}`");
}

/// The admission runs from ONE early call in `main`, before any stateful boot, and each arm
/// consumes the admitted decision rather than admitting itself.
#[test]
fn admission_precedes_every_stateful_boot_step_in_source() {
    let main = include_str!("../src/main.rs");
    let boot = &main[main.find("async fn main(").expect("main")..];
    assert_eq!(main.matches("admit_installed(").count(), 1);
    for later in [
        "open_stores(",
        "EnterpriseRuntime::from_env(",
        "write_tenant_binding(",
        "CapabilityRegistryAdapter::new(",
        "LoomLiteStore::new(",
        ".init_schema()",
    ] {
        before(boot, "admit_direct_one_shot(", later);
    }
    // The helper: parse (pure) and find the HELD handle of the effect's store, then admit; a
    // refusal leaves the process.
    let helper = arm(main, "fn admit_direct_one_shot(", "async fn main(");
    before(helper, "held_dir(", "admit_installed(");
    before(helper, "admit_installed(", "refusal.emit_and_exit()");
    assert!(!helper.contains("File::open("), "no reopened pathname");
    assert!(!helper.contains("let _ = refusal"));
}

#[test]
fn release_arm_consumes_the_admission_and_completes_after_the_effect() {
    let main = include_str!("../src/main.rs");
    let body = arm(
        main,
        "if mode == \"legal-hold-release\" {",
        "if mode == \"collective-erase\" {",
    );
    assert_eq!(body.matches("admit_installed(").count(), 0);
    before(body, "direct_admission", "release_legal_hold(");
    before(body, "release_legal_hold(", "record_completion(");
    assert!(body.contains("emit_receipt_missing_and_exit("));
}

#[test]
fn erase_arm_consumes_the_admission_before_every_effect() {
    let main = include_str!("../src/main.rs");
    let body = arm(
        main,
        "if mode == \"collective-erase\" {",
        "if mode == \"uninstall\" {",
    );
    assert_eq!(body.matches("admit_installed(").count(), 0);
    for effect in [
        "collective_port\n",
        "let store = collective_store",
        "register_spirit(",
        "crossed_row_origin(",
        "emit_collective_erase_reconciliation(",
        "erase_crossed_row(",
        "port.erase(",
    ] {
        before(body, "direct_admission", effect);
    }
    before(body, "port.erase(", "record_completion(");
    assert!(body.contains("emit_receipt_missing_and_exit("));
    // Placement/team/hold guards still run after admission: the existing prerequisites remain.
    for guard in [
        "collective erase requires MAOS_LOOM_POSTGRES",
        "collective erase requires a verified cohort tenant-map source",
        "collective erase requires MAOS_COHORT_DAEMON_CONFIG",
    ] {
        assert!(body.contains(guard), "{guard}");
    }
}

// ------------------------------------------------------------------ R1: authority, order, receipts

fn open_ro(db: &std::path::Path) -> Option<rusqlite::Connection> {
    db.exists().then(|| {
        rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open the store read-only")
    })
}

/// `(target, reasoning)` of every approval row in `db`, oldest first.
fn approval_rows(db: &std::path::Path) -> Vec<(String, String)> {
    let Some(conn) = open_ro(db) else {
        return Vec::new();
    };
    let Ok(mut statement) = conn.prepare(
        "SELECT target, COALESCE(reasoning, '') FROM approval_decision_log ORDER BY decision_id",
    ) else {
        return Vec::new();
    };
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// `(intent, payload)` of every one-shot completion frame in `db`.
fn completion_frames(db: &std::path::Path) -> Vec<(String, String)> {
    let Some(conn) = open_ro(db) else {
        return Vec::new();
    };
    let mut statement = conn
        .prepare(
            "SELECT intent, CAST(payload_redacted AS TEXT) FROM transparency_log \
             WHERE intent LIKE 'operator.oneshot.%'",
        )
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn has_tenant_binding(db: &std::path::Path) -> bool {
    open_ro(db).is_some_and(|conn| {
        conn.query_row(
            "SELECT count(*) FROM sqlite_master WHERE name = 'tenant_binding'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap()
            > 0
    })
}

/// The first stateful boot line (the capability registry): printed only by a child that was
/// admitted (or is not a direct one-shot).
const BOOT_MARKER: &str = "capability registry initialized";

/// A listener that counts every TCP connection made to it: the stand-in for a configured
/// PostgreSQL backend a denied child must never contact.
struct Tripwire {
    addr: std::net::SocketAddr,
    seen: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Tripwire {
    fn new() -> Self {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::Arc;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind the tripwire");
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let (seen, stop) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let worker = {
            let (seen, stop) = (Arc::clone(&seen), Arc::clone(&stop));
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            seen.fetch_add(1, Ordering::SeqCst);
                            drop(stream);
                        }
                        Err(_) => std::thread::sleep(std::time::Duration::from_millis(5)),
                    }
                }
            })
        };
        Self {
            addr,
            seen,
            stop,
            worker: Some(worker),
        }
    }

    fn url(&self) -> String {
        format!("postgres://maos:maos@{}/maos", self.addr)
    }

    /// Connections seen so far (call after the child exited).
    fn connections(mut self) -> usize {
        use std::sync::atomic::Ordering;
        std::thread::sleep(std::time::Duration::from_millis(150));
        self.stop.store(true, Ordering::SeqCst);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.seen.load(Ordering::SeqCst)
    }
}

fn shard_dir(child: &Child) -> PathBuf {
    let shard = child
        .audit_db()
        .parent()
        .unwrap()
        .join("teams")
        .join(TENANT);
    fs::create_dir_all(&shard).unwrap();
    shard
}

/// The child in tenant mode (backend configured, home team set) against `wire`.
fn tenant_child(
    child: &Child,
    mode: &str,
    wire: &Tripwire,
    trust: &operator_trust_fixture_24_1::InstalledTrust,
) -> std::process::Output {
    let mut command = child.command(mode);
    command
        .envs(maos_bin::outbound_io::declaration_env(
            None,
            Some(&wire.url()),
        ))
        .env("MAOS_LOOM_POSTGRES", wire.url())
        .env("MAOS_LOOM_HOME_TEAM", TENANT);
    trust.apply(&mut command, BEARER);
    command.output().expect("run the tenant child")
}

/// R1 (HIGH) — in tenant mode the audit shard and the Host-global hold store are DIFFERENT
/// directories, and the release deletes from the global one. The registry's verdict for the
/// shard cannot stand in for it: a shard-only registration is a trust refusal, and a shard
/// PERMIT paired with a global DENIAL is a denial.
#[test]
fn tenant_shard_permit_cannot_authorize_the_global_hold_release() {
    use operator_trust_fixture_24_1::InstalledTrust;
    let _g = lock();
    let child = Child::new();
    child.seed_hold();
    let global = child.audit_db().parent().unwrap().to_owned();
    let shard = shard_dir(&child);
    let shard_db = shard.join("transparency.sqlite");
    let permit = permit_single_bearer("legal_hold.release", &format!("legal_hold:{PRINCIPAL}"));
    let other = permit_single_bearer("legal_hold.release", "legal_hold:someone-else");

    // Only the shard is registered, and it PERMITS: not the hold authority.
    let trust = InstalledTrust::install_stores(child.tmp.path(), &[(&shard, &permit)], BEARER);
    let wire = Tripwire::new();
    let output = tenant_child(&child, "legal-hold-release", &wire, &trust);
    assert_typed(
        &output,
        "operator_trust_store_not_registered",
        EXIT_TRUST,
        "shard-only registry",
    );
    assert_eq!(child.holds(), 1, "the hold is unchanged");
    assert!(approval_rows(&shard_db).is_empty(), "no decision row");
    assert_eq!(wire.connections(), 0);

    // Both registered: the shard permits, the global store denies. The global verdict decides.
    let trust = InstalledTrust::install_stores(
        child.tmp.path(),
        &[(&shard, &permit), (&global, &other)],
        BEARER,
    );
    let wire = Tripwire::new();
    let output = tenant_child(&child, "legal-hold-release", &wire, &trust);
    assert_typed(
        &output,
        "operator_forbidden",
        EXIT_FORBIDDEN,
        "shard permit, global denial",
    );
    assert_eq!(child.holds(), 1, "the hold is unchanged");
    assert_eq!(approval_rows(&shard_db).len(), 1, "one denial row");
    assert_eq!(wire.connections(), 0);
}

/// R1 (HIGH) — a refused child stops BEFORE the stateful boot: it never contacts the configured
/// backend (so cannot create or alter schema there), never writes the tenant binding, and
/// returns its typed refusal rather than a backend failure. The permitted control proves the
/// boot marker is live: an admitted child does boot on. (The backend itself is reachable only
/// with a cohort bootstrap this fixture has none of, so the listener is a belt-and-braces guard;
/// the marker and the typed refusal are what discriminate the ordering.)
#[test]
fn a_denied_child_never_contacts_the_backend_or_binds_the_tenant() {
    use operator_trust_fixture_24_1::InstalledTrust;
    let _g = lock();
    let deny_release = permit_single_bearer("legal_hold.release", "legal_hold:someone-else");
    let deny_erase = permit_single_bearer(
        "collective.erase",
        &format!("collective:({TENANT},{PID},default,other-key)"),
    );
    for mode in MODES {
        let child = Child::new();
        child.seed_hold();
        let global = child.audit_db().parent().unwrap().to_owned();
        let shard = shard_dir(&child);
        let shard_db = shard.join("transparency.sqlite");
        let trust = InstalledTrust::install_stores(
            child.tmp.path(),
            &[(&shard, &deny_erase), (&global, &deny_release)],
            BEARER,
        );
        let wire = Tripwire::new();
        trust.pin_backend_of(&wire.url());
        let output = tenant_child(&child, mode, &wire, &trust);
        assert_typed(&output, "operator_forbidden", EXIT_FORBIDDEN, mode);
        assert_eq!(child.holds(), 1, "{mode}: nothing released");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !stderr.contains(BOOT_MARKER) && !stderr.contains("tenant map construction failed"),
            "{mode}: a denied child stops before the stateful boot: {stderr}"
        );
        assert_eq!(
            wire.connections(),
            0,
            "{mode}: a denied child never contacts the backend"
        );
        assert!(
            !has_tenant_binding(&shard_db),
            "{mode}: a denied child writes no tenant binding"
        );
        assert_eq!(approval_rows(&shard_db).len(), 1, "{mode}: one denial row");
    }

    // Control: an admitted release child goes on to the backend.
    let child = Child::new();
    child.seed_hold();
    let global = child.audit_db().parent().unwrap().to_owned();
    let shard = shard_dir(&child);
    let permit = permit_single_bearer("legal_hold.release", &format!("legal_hold:{PRINCIPAL}"));
    let trust = InstalledTrust::install_stores(
        child.tmp.path(),
        &[(&shard, &deny_erase), (&global, &permit)],
        BEARER,
    );
    let wire = Tripwire::new();
    let output = tenant_child(&child, "legal-hold-release", &wire, &trust);
    assert!(
        stdout_code(&output).starts_with("<no typed refusal"),
        "admitted, not refused: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // Past admission the child boots on; it stops at the missing cohort tenant-map source
    // (no cohort daemon here), which is exactly why the marker below is the ordering witness.
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(BOOT_MARKER),
        "an admitted child boots on: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = wire.connections();
}

/// R1 (MED) — the release child's decision rows never carry the legal-hold principal (permit
/// and deny alike), and the permitted release leaves ONE attributed completion frame whose
/// intent and payload join it to the decision row by the operation id.
#[test]
fn release_child_writes_a_joined_attributed_completion_and_redacted_rows() {
    let _g = lock();
    let child = Child::new();
    child.seed_hold();
    let db = child.audit_db();

    let denying = child.install(&permit_single_bearer(
        "legal_hold.release",
        "legal_hold:someone-else",
    ));
    let output = child.run_as("legal-hold-release", &denying, Some(BEARER));
    assert_typed(&output, "operator_forbidden", EXIT_FORBIDDEN, "denied");
    let rows = approval_rows(&db);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].0, "legal_hold:redacted",
        "the denial row is redacted"
    );
    assert!(
        completion_frames(&db).is_empty(),
        "a denial has no completion"
    );

    let permitting = child.install(&permit_single_bearer(
        "legal_hold.release",
        &format!("legal_hold:{PRINCIPAL}"),
    ));
    let output = child.run_as("legal-hold-release", &permitting, Some(BEARER));
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let receipt: Value = serde_json::from_slice(&output.stdout).expect("release receipt");
    let operation = receipt["operation_id"]
        .as_str()
        .expect("operation id")
        .to_owned();
    let rows = approval_rows(&db);
    assert_eq!(rows.len(), 2);
    for (target, reasoning) in &rows {
        assert_eq!(target, "legal_hold:redacted");
        assert!(!target.contains(PRINCIPAL) && !reasoning.contains(PRINCIPAL));
    }
    assert!(
        rows[1].1.ends_with(&format!("join={operation}")),
        "the permit row carries the operation id: {}",
        rows[1].1
    );
    let frames = completion_frames(&db);
    assert_eq!(frames.len(), 1, "one completion for the one release");
    assert_eq!(
        frames[0].0,
        format!("operator.oneshot.legal-hold-release.{operation}:released")
    );
    let payload: Value = serde_json::from_str(&frames[0].1).expect("completion payload");
    assert_eq!(payload["operation_id"], operation.as_str());
    assert_eq!(payload["actor"], "operator:single-bearer");
    assert_eq!(payload["action"], "legal_hold.release");
    assert_eq!(payload["target"], "legal_hold:redacted");
    assert_eq!(payload["outcome"], "released");
    assert!(
        !frames[0].1.contains(PRINCIPAL),
        "no principal in the receipt"
    );
}

/// R1 (MED) — in process: the completion joins its decision row, and a completion that cannot
/// be appended is the typed receipt-missing failure with its own exit code (never any of the
/// pre-effect refusals, never success).
#[test]
fn a_completion_row_is_joined_to_its_decision_and_a_failed_append_is_typed() {
    use maos_bin::operator_oneshot::{record_completion, EXIT_RECEIPT_MISSING};
    let _g = lock();
    let world = World::new(true);
    world.hold();
    let db = world.store.join("transparency.sqlite");
    let store = File::open(&world.store).unwrap();
    let admitted = admit(
        &authority(&store),
        &|id| OperatorTrust::resolve_under(&world.trust, world.uid, id),
        &|| Ok(creds(Some(BEARER), Some(ALICE))),
        &release(),
        "oneshot.test",
        &|row| {
            world
                .log
                .insert_approval_decision(row)
                .map_err(|error| error.to_string())
        },
    )
    .expect("alice is permitted");
    record_completion(&world.log, &admitted, &release(), 0, "released").expect("durable");
    let frames = completion_frames(&db);
    assert_eq!(frames.len(), 1);
    assert_eq!(
        frames[0].0,
        format!(
            "operator.oneshot.legal-hold-release.{}:released",
            admitted.correlation
        )
    );
    assert_eq!(
        world.decisions().pop().unwrap().join_key,
        admitted.correlation,
        "the completion's operation id IS the decision row's join key"
    );
    let payload: Value = serde_json::from_str(&frames[0].1).unwrap();
    assert_eq!(payload["operation_id"], admitted.correlation.as_str());
    assert_eq!(payload["target"], "legal_hold:redacted");

    // The completion store refuses the append: typed, distinct from every pre-effect refusal.
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuse_completion BEFORE INSERT ON transparency_log \
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    let error = record_completion(&world.log, &admitted, &release(), 0, "released")
        .expect_err("the append must fail");
    assert_eq!(
        (error.code(), error.exit_code()),
        ("operator_completion_receipt_missing", EXIT_RECEIPT_MISSING)
    );
    for refused in [
        EXIT_TRUST,
        EXIT_UNAUTHENTICATED,
        EXIT_FORBIDDEN,
        EXIT_AUDIT,
        maos_bin::operator_oneshot::EXIT_UNAVAILABLE,
        maos_bin::operator_oneshot::EXIT_MALFORMED,
    ] {
        assert_ne!(
            refused, EXIT_RECEIPT_MISSING,
            "receipt-missing is its own class"
        );
    }
}

/// R1 (MED) — a verifier that passed its health check and then cannot reach its keys is
/// UNAVAILABLE (exit 75); an assertion it refuses is INVALID (exit 76). The class comes from the
/// verifier's typed error, not from its wording.
#[test]
fn a_verifier_that_fails_after_its_health_check_is_unavailable_not_invalid() {
    use maos_bin::operator_oneshot::{verify_assertion, EXIT_UNAVAILABLE};
    use maos_domain::ports::{AuthenticatedPrincipal, IdentityAssertionPort, IdentityError};
    struct Failing(IdentityError);
    impl IdentityAssertionPort for Failing {
        fn verify(&self, _assertion: &str) -> Result<AuthenticatedPrincipal, IdentityError> {
            Err(self.0.clone())
        }
        fn is_healthy(&self) -> bool {
            true
        }
    }
    for (error, code, exit) in [
        (
            IdentityError::JwksUnavailable,
            "operator_verifier_unavailable",
            EXIT_UNAVAILABLE,
        ),
        (
            IdentityError::ClockUnavailable,
            "operator_verifier_unavailable",
            EXIT_UNAVAILABLE,
        ),
        (
            IdentityError::SignatureInvalid,
            "operator_assertion_invalid",
            EXIT_UNAUTHENTICATED,
        ),
        (
            IdentityError::Expired,
            "operator_assertion_invalid",
            EXIT_UNAUTHENTICATED,
        ),
    ] {
        let refusal = verify_assertion(std::sync::Arc::new(Failing(error.clone())), "a.b.c")
            .expect_err("never a principal");
        assert_eq!(
            (refusal.code(), refusal.exit_code()),
            (code, exit),
            "{error:?}"
        );
    }
}

#[test]
fn the_admission_module_reads_credentials_and_never_trust_from_the_environment() {
    let source = include_str!("../src/operator_oneshot.rs");
    let production: String = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    // Trust always comes from `OperatorTrust::resolve`; no path/env value selects it.
    assert!(production.contains("&OperatorTrust::resolve,"));
    assert!(!production.contains("resolve_under"));
    assert!(!production.contains("OVERRIDE_ENV"));
    for name in ["MAOS_PDP", "MAOS_SSO", "TRUST_DIR"] {
        assert!(!production.contains(name), "{name}");
    }
    // The only environment reads are the credential channels.
    assert_eq!(production.matches("std::env::var_os(").count(), 1);
    assert!(production.contains("ENV_TOKEN"));
}

// ------------------------------------------------------------------ R2 (group B)

/// R2 #2 (HIGH) — what SQLite opens by pathname must be the artifact the HELD directory handle
/// names: a directory (or the database file) swapped in between resolution and open is a typed
/// trust refusal, never silently used, and nothing is journaled to the impostor.
///
/// This pre-check test complements the stage-race tests below.
#[test]
fn an_artifact_replaced_between_resolution_and_open_is_never_used() {
    use maos_bin::operator_oneshot::open_verified_log;
    let _g = lock();
    let impostor = |dir: &std::path::Path| {
        let db = dir.join("transparency.sqlite");
        let log = TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 9).unwrap();
        log.place_legal_hold("impostor", "case", None, 1).unwrap();
    };
    let hold_names = |db: &std::path::Path| -> Vec<String> {
        maos_audit::list_legal_holds_readonly(db)
            .unwrap()
            .into_iter()
            .map(|hold| hold.principal_id)
            .collect()
    };
    for scenario in ["directory", "file"] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let store = root.join("store");
        fs::create_dir(&store).unwrap();
        let db = store.join("transparency.sqlite");
        {
            let real = TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 1).unwrap();
            real.place_legal_hold(PRINCIPAL, "case", None, 1).unwrap();
        }
        let held = File::open(&store).unwrap();
        // Control: an unreplaced artifact opens.
        let _ = open_verified_log(&held, &db, &held, &db, 2, &|| {})
            .expect("an unreplaced artifact opens");

        let moved = root.join("store-moved");
        let swap = || {
            if scenario == "directory" {
                fs::rename(&store, &moved).unwrap();
                fs::create_dir(&store).unwrap();
            } else {
                for suffix in ["", "-wal", "-shm"] {
                    let _ = fs::remove_file(store.join(format!("transparency.sqlite{suffix}")));
                }
            }
            impostor(&store);
        };
        let refusal = open_verified_log(&held, &db, &held, &db, 3, &swap)
            .err()
            .unwrap_or_else(|| panic!("{scenario}: the swapped-in artifact was opened"));
        assert_eq!(
            (refusal.code(), refusal.exit_code()),
            ("operator_trust_artifact_replaced", EXIT_TRUST),
            "{scenario}"
        );
        assert_eq!(
            hold_names(&db),
            ["impostor"],
            "{scenario}: the impostor is untouched"
        );
        assert!(
            approval_rows(&db).is_empty(),
            "{scenario}: nothing was journaled to the impostor"
        );
        if scenario == "directory" {
            assert_eq!(hold_names(&moved.join("transparency.sqlite")), [PRINCIPAL]);
        }
    }
}

fn swapped_database_with_preopened_original(which: &str) {
    use maos_bin::operator_oneshot::open_verified_log_with_hook;
    use maos_iac::adapter::transparency_log::OpenStage;
    let _guard = lock();
    let tmp = tempfile::tempdir().unwrap();
    let audit_dir = tmp.path().join("audit");
    let global_dir = tmp.path().join("global");
    fs::create_dir(&audit_dir).unwrap();
    fs::create_dir(&global_dir).unwrap();
    let audit = audit_dir.join("transparency.sqlite");
    let global = global_dir.join("transparency.sqlite");
    drop(TransparencyLogAdapter::open_with_global_legal_holds(&audit, &global, 1).unwrap());
    let (target, dir) = if which == "audit" {
        (&audit, &audit_dir)
    } else {
        (&global, &global_dir)
    };
    let original = File::open(target).unwrap();
    let replacement = dir.join("replacement.sqlite");
    {
        let conn = rusqlite::Connection::open(&replacement).unwrap();
        conn.execute_batch("CREATE TABLE impostor (id INTEGER);")
            .unwrap();
    }
    let before = fs::read(&replacement).unwrap();
    let moved = dir.join("original.sqlite");
    let audit_handle = File::open(&audit_dir).unwrap();
    let global_handle = File::open(&global_dir).unwrap();
    let stage_to_swap = if which == "audit" {
        OpenStage::BeforeMainOpen
    } else {
        OpenStage::BeforeGlobalAttach
    };
    let last_stage = Cell::new(None);
    let mut swap = |stage| {
        last_stage.set(Some(stage));
        if stage == stage_to_swap {
            fs::rename(target, &moved).unwrap();
            fs::rename(&replacement, target).unwrap();
        }
    };
    let refusal = open_verified_log_with_hook(
        &audit_handle,
        &audit,
        &global_handle,
        &global,
        2,
        &|| {},
        &mut swap,
    )
    .err()
    .expect("swapped artifact must be refused");
    assert_eq!(
        (refusal.code(), refusal.exit_code()),
        ("operator_trust_artifact_replaced", EXIT_TRUST)
    );
    assert_eq!(
        last_stage.get(),
        Some(if which == "audit" {
            OpenStage::AfterMainOpen
        } else {
            OpenStage::AfterGlobalAttach
        }),
        "refusal must come from the post-open attribution stage"
    );
    assert_eq!(
        fs::read(target).unwrap(),
        before,
        "replacement must not be opened or mutated"
    );
    if which == "audit" {
        let wal = target.with_file_name("transparency.sqlite-wal");
        assert!(fs::metadata(wal).map_or(true, |meta| meta.len() == 0));
    }
    let conn = rusqlite::Connection::open(target).unwrap();
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "delete");
    let holds: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name='legal_holds'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(holds, 0);
    assert!(
        original.metadata().is_ok(),
        "unrelated original descriptor remained open"
    );
}

#[test]
fn swapped_audit_artifact_is_refused_with_preexisting_original_fd() {
    swapped_database_with_preopened_original("audit");
}

#[test]
fn swapped_global_artifact_is_refused_without_mutating_replacement() {
    swapped_database_with_preopened_original("global");
}

#[test]
fn bound_log_with_equal_basenames_remains_usable() {
    use maos_bin::operator_oneshot::open_verified_log_with_hook;
    use maos_iac::adapter::transparency_log::OpenStage;
    let _guard = lock();
    let root = tempfile::tempdir().unwrap();
    let audit_dir = root.path().join("audit");
    let global_dir = root.path().join("global");
    fs::create_dir(&audit_dir).unwrap();
    fs::create_dir(&global_dir).unwrap();
    let audit = audit_dir.join("audit.sqlite");
    let global = global_dir.join("audit.sqlite");
    let audit_handle = File::open(&audit_dir).unwrap();
    let global_handle = File::open(&global_dir).unwrap();
    let unrelated_path = root.path().join("unrelated");
    fs::write(&unrelated_path, b"unrelated").unwrap();
    let preexisting = File::open(&unrelated_path).unwrap();
    let mut unrelated = None;
    let mut hook = |stage| {
        if stage == OpenStage::BeforeMainOpen {
            unrelated = Some(
                std::thread::spawn(move || File::open("/dev/null").unwrap())
                    .join()
                    .unwrap(),
            );
        }
    };
    let log = open_verified_log_with_hook(
        &audit_handle,
        &audit,
        &global_handle,
        &global,
        1,
        &|| {},
        &mut hook,
    )
    .unwrap();
    assert!(unrelated.unwrap().metadata().is_ok());
    assert!(preexisting.metadata().is_ok());
    log.place_legal_hold("principal", "case", None, 1).unwrap();
    drop(log);
    let holds = maos_audit::list_legal_holds_readonly(&global).unwrap();
    assert_eq!(holds[0].principal_id, "principal");
}

fn assert_uninitialized_impostor(path: &std::path::Path, before: &[u8]) {
    assert_eq!(fs::read(path).unwrap(), before, "impostor bytes changed");
    let conn =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let count: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name='transparency_log'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0, "impostor received audit initialization");
}

#[test]
fn new_unrelated_regular_descriptor_is_a_trust_refusal() {
    use maos_bin::operator_oneshot::open_verified_log_with_hook;
    use maos_iac::adapter::transparency_log::OpenStage;
    let _guard = lock();
    let root = tempfile::tempdir().unwrap();
    let audit = root.path().join("audit.sqlite");
    let unrelated = root.path().join("other");
    fs::write(&unrelated, b"other").unwrap();
    let held = File::open(root.path()).unwrap();
    let mut file = None;
    let last_stage = Cell::new(None);
    let mut hook = |stage| {
        last_stage.set(Some(stage));
        if stage == OpenStage::BeforeMainOpen {
            let path = unrelated.clone();
            file = Some(
                std::thread::spawn(move || File::open(path).unwrap())
                    .join()
                    .unwrap(),
            );
        }
    };
    let err = open_verified_log_with_hook(&held, &audit, &held, &audit, 1, &|| {}, &mut hook)
        .err()
        .expect("new unrelated regular file must refuse");
    assert_eq!(
        (err.code(), err.exit_code()),
        ("operator_trust_artifact_replaced", EXIT_TRUST)
    );
    assert_eq!(last_stage.get(), Some(OpenStage::AfterMainOpen));
    assert!(file.unwrap().metadata().is_ok());
}

#[test]
fn symlink_swap_cannot_skip_global_binding() {
    use maos_bin::operator_oneshot::open_verified_log_with_hook;
    use maos_iac::adapter::transparency_log::OpenStage;
    use std::os::unix::fs::symlink;
    let _guard = lock();
    for swap_stage in [OpenStage::AfterMainOpen, OpenStage::BeforeGlobalAttach] {
        let root = tempfile::tempdir().unwrap();
        let audit = root.path().join("audit.sqlite");
        let global = root.path().join("global.sqlite");
        for path in [&audit, &global] {
            let conn = rusqlite::Connection::open(path).unwrap();
            conn.execute_batch("CREATE TABLE sentinel (id INTEGER);")
                .unwrap();
        }
        let held = File::open(root.path()).unwrap();
        let last_stage = Cell::new(None);
        let mut hook = |stage| {
            last_stage.set(Some(stage));
            if stage == swap_stage {
                fs::remove_file(&global).unwrap();
                symlink(&audit, &global).unwrap();
            }
        };
        let err = open_verified_log_with_hook(&held, &audit, &held, &global, 1, &|| {}, &mut hook)
            .err()
            .expect("global symlink swap must be refused");
        assert_eq!(
            (err.code(), err.exit_code()),
            ("operator_trust_artifact_replaced", EXIT_TRUST)
        );
        assert_eq!(
            last_stage.get(),
            Some(if swap_stage == OpenStage::BeforeGlobalAttach {
                OpenStage::BeforeGlobalAttach
            } else {
                OpenStage::AfterMainOpen
            })
        );
        let conn = rusqlite::Connection::open(&audit).unwrap();
        let count: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'legal_holds'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 0);
    }
}

#[test]
fn unchanged_invalid_global_database_is_an_audit_failure() {
    use maos_bin::operator_oneshot::{open_verified_log, EXIT_AUDIT};
    let _guard = lock();
    let root = tempfile::tempdir().unwrap();
    let audit = root.path().join("audit.sqlite");
    let global = root.path().join("global.sqlite");
    fs::write(&global, b"not a sqlite database").unwrap();
    let held = File::open(root.path()).unwrap();
    let err = open_verified_log(&held, &audit, &held, &global, 1, &|| {})
        .err()
        .expect("invalid global database must fail");
    assert_eq!(
        (err.code(), err.exit_code()),
        ("operator_audit_failed", EXIT_AUDIT)
    );
}

#[test]
fn renamed_impostor_is_not_masked_by_concurrent_original_open() {
    use maos_bin::operator_oneshot::open_verified_log_with_hook;
    use maos_iac::adapter::transparency_log::OpenStage;
    let _guard = lock();
    let root = tempfile::tempdir().unwrap();
    let audit = root.path().join("audit.sqlite");
    let original = root.path().join("original.sqlite");
    let impostor = root.path().join("impostor.sqlite");
    let displaced = root.path().join("displaced.sqlite");
    for path in [&audit, &impostor] {
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute_batch("CREATE TABLE sentinel (id INTEGER);")
            .unwrap();
    }
    let before = fs::read(&impostor).unwrap();
    let held = File::open(root.path()).unwrap();
    let mut benign = None;
    let last_stage = Cell::new(None);
    let mut hook = |stage| {
        last_stage.set(Some(stage));
        match stage {
            OpenStage::BeforeMainOpen => {
                let path = audit.clone();
                benign = Some(
                    std::thread::spawn(move || File::open(path).unwrap())
                        .join()
                        .unwrap(),
                );
                fs::rename(&audit, &original).unwrap();
                fs::rename(&impostor, &audit).unwrap();
            }
            OpenStage::AfterMainOpen => {
                fs::rename(&audit, &displaced).unwrap();
                fs::rename(&original, &audit).unwrap();
            }
            _ => {}
        }
    };
    let err = open_verified_log_with_hook(&held, &audit, &held, &audit, 1, &|| {}, &mut hook)
        .err()
        .expect("renamed impostor must be refused");
    assert_eq!(
        (err.code(), err.exit_code()),
        ("operator_trust_artifact_replaced", EXIT_TRUST)
    );
    assert_eq!(last_stage.get(), Some(OpenStage::AfterMainOpen));
    assert_uninitialized_impostor(&displaced, &before);
    assert!(benign.unwrap().metadata().is_ok());
}

#[test]
fn swapped_directory_with_same_inode_is_refused_after_open() {
    use maos_bin::operator_oneshot::open_verified_log_with_hook;
    use maos_iac::adapter::transparency_log::OpenStage;
    let _guard = lock();
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("store");
    let moved = root.path().join("old");
    fs::create_dir(&dir).unwrap();
    let db = dir.join("audit.sqlite");
    drop(TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 1).unwrap());
    let held = File::open(&dir).unwrap();
    let before = fs::read(&db).unwrap();
    let last_stage = Cell::new(None);
    let mut swap = |stage| {
        last_stage.set(Some(stage));
        if stage == OpenStage::BeforeMainOpen {
            fs::rename(&dir, &moved).unwrap();
            fs::create_dir(&dir).unwrap();
            fs::hard_link(moved.join("audit.sqlite"), &db).unwrap();
        }
    };
    let err = open_verified_log_with_hook(&held, &db, &held, &db, 2, &|| {}, &mut swap)
        .err()
        .expect("directory swap must be refused");
    assert_eq!(
        (err.code(), err.exit_code()),
        ("operator_trust_artifact_replaced", EXIT_TRUST)
    );
    assert_eq!(last_stage.get(), Some(OpenStage::AfterMainOpen));
    assert_eq!(fs::read(&db).unwrap(), before);
}

#[test]
fn hardlinked_global_name_is_not_consulted_after_binding() {
    use maos_bin::operator_oneshot::open_verified_log_with_hook;
    use maos_iac::adapter::transparency_log::OpenStage;
    let _guard = lock();
    let root = tempfile::tempdir().unwrap();
    let audit = root.path().join("audit.sqlite");
    let global = root.path().join("global.sqlite");
    drop(TransparencyLogAdapter::open_with_global_legal_holds(&audit, &audit, 1).unwrap());
    fs::hard_link(&audit, &global).unwrap();
    let replacement = root.path().join("replacement.sqlite");
    let conn = rusqlite::Connection::open(&replacement).unwrap();
    conn.execute_batch("CREATE TABLE impostor (id INTEGER);")
        .unwrap();
    drop(conn);
    let before = fs::read(&replacement).unwrap();
    let held = File::open(root.path()).unwrap();
    let mut stages = Vec::new();
    let mut swap = |stage| {
        stages.push(stage);
        if stage == OpenStage::BeforeMainOpen {
            fs::rename(&replacement, &global).unwrap();
        }
    };
    let log = open_verified_log_with_hook(&held, &audit, &held, &global, 2, &|| {}, &mut swap)
        .expect("the pinned single artifact remains usable");
    log.place_legal_hold("principal", "case", None, 1).unwrap();
    drop(log);
    assert_eq!(fs::read(&global).unwrap(), before);
    assert_eq!(
        stages,
        [
            OpenStage::BeforeMainOpen,
            OpenStage::AfterMainOpen,
            OpenStage::AfterInit
        ]
    );
    assert_eq!(
        maos_audit::list_legal_holds_readonly(&audit).unwrap()[0].principal_id,
        "principal"
    );
}

#[test]
fn symlinked_ancestor_of_same_artifact_is_not_consulted_after_binding() {
    use maos_bin::operator_oneshot::open_verified_log_with_hook;
    use maos_iac::adapter::transparency_log::OpenStage;
    use std::os::unix::fs::symlink;
    let _guard = lock();
    let root = tempfile::tempdir().unwrap();
    let store = root.path().join("store");
    let impostor = root.path().join("impostor");
    let alias = root.path().join("alias");
    fs::create_dir(&store).unwrap();
    fs::create_dir(&impostor).unwrap();
    symlink(&store, &alias).unwrap();
    let audit = store.join("audit.sqlite");
    let global = alias.join("audit.sqlite");
    drop(TransparencyLogAdapter::open_with_global_legal_holds(&audit, &audit, 1).unwrap());
    let replacement = impostor.join("audit.sqlite");
    let conn = rusqlite::Connection::open(&replacement).unwrap();
    conn.execute_batch("CREATE TABLE impostor (id INTEGER);")
        .unwrap();
    drop(conn);
    let before = fs::read(&replacement).unwrap();
    let held = File::open(&store).unwrap();
    let mut stages = Vec::new();
    let mut swap = |stage| {
        stages.push(stage);
        if stage == OpenStage::BeforeMainOpen {
            fs::remove_file(&alias).unwrap();
            symlink(&impostor, &alias).unwrap();
        }
    };
    let log = open_verified_log_with_hook(&held, &audit, &held, &global, 2, &|| {}, &mut swap)
        .expect("the pinned single artifact remains usable");
    log.place_legal_hold("principal", "case", None, 1).unwrap();
    drop(log);
    assert_eq!(fs::read(&replacement).unwrap(), before);
    assert_eq!(
        stages,
        [
            OpenStage::BeforeMainOpen,
            OpenStage::AfterMainOpen,
            OpenStage::AfterInit
        ]
    );
    assert_eq!(
        maos_audit::list_legal_holds_readonly(&audit).unwrap()[0].principal_id,
        "principal"
    );
}

#[test]
fn concurrent_original_open_does_not_hide_a_swap() {
    use maos_bin::operator_oneshot::open_verified_log_with_hook;
    use maos_iac::adapter::transparency_log::OpenStage;
    let _guard = lock();
    let root = tempfile::tempdir().unwrap();
    let audit = root.path().join("audit.sqlite");
    drop(TransparencyLogAdapter::open_with_global_legal_holds(&audit, &audit, 1).unwrap());
    let replacement = root.path().join("replacement.sqlite");
    let conn = rusqlite::Connection::open(&replacement).unwrap();
    conn.execute_batch("CREATE TABLE sentinel (id INTEGER);")
        .unwrap();
    drop(conn);
    let before = fs::read(&replacement).unwrap();
    let held = File::open(root.path()).unwrap();
    let mut other = None;
    let last_stage = Cell::new(None);
    let mut swap = |stage| {
        last_stage.set(Some(stage));
        if stage == OpenStage::BeforeMainOpen {
            let path = audit.clone();
            other = Some(
                std::thread::spawn(move || File::open(path).unwrap())
                    .join()
                    .unwrap(),
            );
            fs::rename(&replacement, &audit).unwrap();
        }
    };
    let err = open_verified_log_with_hook(&held, &audit, &held, &audit, 2, &|| {}, &mut swap)
        .err()
        .expect("concurrent open must not hide the swap");
    assert_eq!(
        (err.code(), err.exit_code()),
        ("operator_trust_artifact_replaced", EXIT_TRUST)
    );
    assert_eq!(last_stage.get(), Some(OpenStage::AfterMainOpen));
    assert_uninitialized_impostor(&audit, &before);
    assert!(other.unwrap().metadata().is_ok());
}

/// R2 #3 (HIGH) — a collective erase is bound to the PostgreSQL authority, not just its audit
/// shard: the backend named by `MAOS_LOOM_POSTGRES` must be the installer-pinned host, port and
/// database, compared BEFORE any connection. No pin, another server with the same database name,
/// another port or another database is a typed trust refusal with no decision row, no
/// connection and no connection string in the output; the pinned backend is admitted.
///
/// **Plant (one site):** `operator_oneshot.rs`, `admit`, the anchor
/// `        if let (OneShotRequest::CollectiveErase { .. }, Some(backend)) =` → replace the whole
/// `if let ... { record.verify_backend(backend)...?; }` block with nothing. Red: this test.
#[test]
fn a_collective_erase_is_refused_unless_the_backend_is_the_pinned_one() {
    use operator_trust_fixture_24_1::InstalledTrust;
    let _g = lock();
    let child = Child::new();
    child.seed_hold();
    let global = child.audit_db().parent().unwrap().to_owned();
    let shard = shard_dir(&child);
    let shard_db = shard.join("transparency.sqlite");
    let permit = permit_single_bearer(
        "collective.erase",
        &format!("collective:({TENANT},{PID},default,{KEY})"),
    );
    let trust = InstalledTrust::install_stores(
        child.tmp.path(),
        &[(&shard, &permit), (&global, &permit)],
        BEARER,
    );
    let wire = Tripwire::new();
    let port = wire.addr.port();
    let cases: [(&str, Option<(&str, u16, &str)>, &str); 4] = [
        ("no pin", None, "operator_trust_backend_pin_missing"),
        (
            "another server, same database name",
            Some(("203.0.113.9", port, "maos")),
            "operator_trust_backend_mismatch",
        ),
        (
            "another port",
            Some(("127.0.0.1", port.wrapping_add(1), "maos")),
            "operator_trust_backend_mismatch",
        ),
        (
            "another database",
            Some(("127.0.0.1", port, "other")),
            "operator_trust_backend_mismatch",
        ),
    ];
    for (label, pin, code) in cases {
        if let Some((host, pin_port, database)) = pin {
            trust.pin_backend(host, pin_port, database);
        }
        let output = tenant_child(&child, "collective-erase", &wire, &trust);
        assert_typed(&output, code, EXIT_TRUST, label);
        for stream in [&output.stdout, &output.stderr] {
            assert!(
                !String::from_utf8_lossy(stream).contains("maos:maos@"),
                "{label}: the connection string is never printed"
            );
        }
        assert!(
            approval_rows(&shard_db).is_empty(),
            "{label}: no decision row"
        );
        assert!(!has_tenant_binding(&shard_db), "{label}");
    }
    assert_eq!(
        wire.connections(),
        0,
        "no refused child contacts the backend"
    );

    // Control: the pinned backend is admitted (the decision row is durable).
    let wire = Tripwire::new();
    trust.pin_backend_of(&wire.url());
    let output = tenant_child(&child, "collective-erase", &wire, &trust);
    assert!(
        stdout_code(&output).starts_with("<no typed refusal"),
        "the pinned backend is admitted: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(approval_rows(&shard_db).len(), 1);
    let _ = wire.connections();
}

/// R2 #6 (HIGH) — the required post-erase `collective.operator.erase` frame is a FALLIBLE
/// append: a refused write is the typed incomplete-evidence refusal (no unwind past the answer
/// that carries the operation id and the effect result). The failure is injected at THAT writer
/// only (a trigger on its intent); the completion writer is unaffected.
///
/// **Plant (one site):** `operator_oneshot.rs`, `record_erase_audit`, the call
/// `    log.try_insert_kernel_event_returning_id(` → `    Ok(log.insert_kernel_event_returning_id(`
/// (with its closing `)` and the dropped `.map_err`), i.e. the panicking writer. Red: this test.
#[test]
fn a_failed_post_erase_audit_frame_is_the_typed_receipt_missing_not_an_unwind() {
    use maos_bin::operator_oneshot::{
        record_completion, record_erase_audit, Admitted, EXIT_RECEIPT_MISSING,
    };
    use maos_domain::ports::{BearerAdmission, OperatorPrincipal};
    let _g = lock();
    let world = World::new(false);
    let db = world.store.join("transparency.sqlite");
    let frames = |intent: &str| -> i64 {
        open_ro(&db)
            .unwrap()
            .query_row(
                "SELECT count(*) FROM transparency_log WHERE intent = ?1",
                [intent],
                |row| row.get(0),
            )
            .unwrap()
    };
    let id = record_erase_audit(&world.log, 7, b"{}").expect("a healthy writer is durable");
    assert_eq!(id.len(), 16);
    assert_eq!(frames("collective.operator.erase"), 1);

    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuse_erase_audit BEFORE INSERT ON transparency_log \
             WHEN NEW.intent = 'collective.operator.erase' \
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        record_erase_audit(&world.log, 7, b"{}")
    }));
    let refusal = outcome
        .expect("the post-erase audit write must not unwind")
        .expect_err("a refused append is a typed refusal");
    assert_eq!(
        (refusal.code(), refusal.exit_code()),
        ("operator_completion_receipt_missing", EXIT_RECEIPT_MISSING)
    );
    assert_eq!(
        frames("collective.operator.erase"),
        1,
        "nothing was appended"
    );

    // The injection is at THAT writer: the completion append still works.
    let admitted = Admitted {
        principal: OperatorPrincipal::single_bearer(BearerAdmission::after_constant_time_match()),
        correlation: "oneshot.test-1".to_owned(),
    };
    record_completion(&world.log, &admitted, &erase(), 7, "erased")
        .expect("the completion writer is unaffected");
}

/// R2 #8 (MED) — an unsuccessful one-shot that ALSO loses its completion keeps its operation id:
/// the typed incomplete-evidence answer (exit 73, the effect result and operation id), not the
/// bare effect error. With the completion durable the original error stays the answer.
///
/// **Plant (one site):** `main.rs`, the release arm's error branch, the anchor
/// `                    if let Err(refusal) = maos_bin::operator_oneshot::record_completion(` directly
/// under `// when the completion is durable.` → `let _ = ...record_completion(` (drop the
/// `if let Err(refusal)` handling). Red: this test.
#[test]
fn a_failed_release_that_also_loses_its_completion_keeps_the_operation_id() {
    use maos_bin::operator_oneshot::EXIT_RECEIPT_MISSING;
    let _g = lock();
    let child = Child::new();
    child.seed_hold();
    let db = child.audit_db();
    let trust = child.install(&permit_single_bearer(
        "legal_hold.release",
        &format!("legal_hold:{PRINCIPAL}"),
    ));
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER refuse_release BEFORE DELETE ON legal_holds \
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();

    // The release fails; its `failed` completion is durable: the original error, exit 1.
    let output = child.run_as("legal-hold-release", &trust, Some(BEARER));
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let frames = completion_frames(&db);
    assert_eq!(frames.len(), 1);
    assert!(frames[0].0.ends_with(":failed"), "{}", frames[0].0);

    // The completion append is refused too.
    conn.execute_batch(
        "CREATE TRIGGER refuse_completion BEFORE INSERT ON transparency_log \
         WHEN NEW.intent LIKE 'operator.oneshot.%' \
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();
    let output = child.run_as("legal-hold-release", &trust, Some(BEARER));
    assert_eq!(
        output.status.code(),
        Some(EXIT_RECEIPT_MISSING),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    let last = text.lines().last().expect("a typed answer on stdout");
    let answer: Value = serde_json::from_str(last).expect("typed JSON answer");
    assert_eq!(answer["admission"], "completed_receipt_missing");
    assert_eq!(answer["code"], "operator_completion_receipt_missing");
    assert_eq!(answer["effect"]["outcome"], "failed");
    let operation = answer["operation_id"].as_str().expect("operation id");
    let rows = approval_rows(&db);
    assert!(
        rows.last()
            .unwrap()
            .1
            .ends_with(&format!("join={operation}")),
        "the answer's operation id joins the decision row: {rows:?}"
    );
    assert_eq!(child.holds(), 1, "the hold is unchanged");
}

/// R2 #11 (MED) — an unadmitted direct child creates NO store directory: its lock acquisition
/// only locks what exists, and a store that does not exist cannot be a registered authority.
///
/// **Plant (one site):** `main.rs`, the lock-set choice
/// `        let acquired = if governed_direct {` → `        let acquired = if false {`.
/// Red: this test.
#[test]
fn an_unadmitted_direct_child_creates_no_store_directory() {
    let _g = lock();
    for mode in MODES {
        let child = Child::new();
        let created = child.data_home.join("maos");
        assert!(!created.exists());
        let output = child
            .with_credentials(child.command(mode))
            .output()
            .expect("run the child");
        assert_trust_refusal(&output, Some("operator_trust_store_unidentifiable"), mode);
        assert!(
            !created.exists(),
            "{mode}: an unadmitted child created {created:?}"
        );
    }
}

/// R2 #11 (MED) — the tenant preflight's state-sensitive diagnostic is not shown to a caller who
/// has not authenticated: a wrong bearer gets the typed credential refusal and no tenant text;
/// the authenticated operator gets the preflight refusal (and no decision row).
///
/// **Plant (one site):** `main.rs`, the boot block `    if !governed_direct {` (the create-dirs +
/// `tenant_phase_a(&audit_db_path)?` block) → `    if true {`. Red: this test.
#[test]
fn a_tenant_preflight_refusal_is_shown_only_after_authentication() {
    use operator_trust_fixture_24_1::InstalledTrust;
    let _g = lock();
    let child = Child::new();
    child.seed_hold();
    let global = child.audit_db().parent().unwrap().to_owned();
    let shard = shard_dir(&child);
    let shard_db = shard.join("transparency.sqlite");
    // The shard artifact is bound to ANOTHER team.
    drop(TransparencyLogAdapter::open(&shard_db, 1).unwrap());
    maos_audit::write_tenant_binding(
        &shard_db,
        &maos_domain::team::TeamId::new("team-z").unwrap(),
        None,
    )
    .unwrap();
    let permit = permit_single_bearer(
        "collective.erase",
        &format!("collective:({TENANT},{PID},default,{KEY})"),
    );
    let trust = InstalledTrust::install_stores(
        child.tmp.path(),
        &[(&shard, &permit), (&global, &permit)],
        BEARER,
    );
    let wire = Tripwire::new();
    trust.pin_backend_of(&wire.url());

    // A caller with the wrong bearer: the typed credential refusal, no tenant state.
    let mut command = child.command("collective-erase");
    command
        .envs(maos_bin::outbound_io::declaration_env(
            None,
            Some(&wire.url()),
        ))
        .env("MAOS_LOOM_POSTGRES", wire.url())
        .env("MAOS_LOOM_HOME_TEAM", TENANT);
    trust.apply(&mut command, BAD_BEARER);
    let output = command.output().expect("run the child");
    assert_typed(
        &output,
        "operator_bearer_invalid",
        EXIT_UNAUTHENTICATED,
        "unauthenticated",
    );
    let shown = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !shown.contains("Phase A") && !shown.contains("tenant Transparency Log"),
        "tenant state shown to an unauthenticated caller: {shown}"
    );

    // The authenticated operator is told, and no decision row was written.
    let output = tenant_child(&child, "collective-erase", &wire, &trust);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Phase A"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(approval_rows(&shard_db).is_empty(), "no decision row");
    let _ = wire.connections();
}

/// R2 #15 (MED) — one execution mode is resolved first: `maos run` combined with a governed
/// one-shot is the typed incompatible-invocation refusal BEFORE any decision row or stateful
/// boot, even for a caller who would be admitted.
///
/// **Plant (one site):** `main.rs`, the anchor
/// `        maos_bin::operator_oneshot::invocation_incompatible().emit_and_exit();` → delete it.
/// Red: this test (the permitted child journals an allow row first).
#[test]
fn run_combined_with_a_governed_one_shot_is_refused_before_any_decision_row() {
    use maos_bin::operator_oneshot::EXIT_INVOCATION;
    let _g = lock();
    for (mode, action, resource) in [
        (
            "legal-hold-release",
            "legal_hold.release",
            format!("legal_hold:{PRINCIPAL}"),
        ),
        (
            "collective-erase",
            "collective.erase",
            format!("collective:({TENANT},{PID},default,{KEY})"),
        ),
    ] {
        let child = Child::new();
        child.seed_hold();
        let trust = child.install(&permit_single_bearer(action, &resource));
        let mut command = child.command(mode);
        trust.apply(&mut command, BEARER);
        command.args(["run", "manifest.toml"]);
        let output = command.output().expect("run the child");
        assert_typed(
            &output,
            "operator_invocation_incompatible",
            EXIT_INVOCATION,
            mode,
        );
        assert_eq!(child.decision_rows(), 0, "{mode}: no decision row");
        assert_eq!(child.holds(), 1, "{mode}: nothing released");
        assert!(
            !String::from_utf8_lossy(&output.stderr).contains(BOOT_MARKER),
            "{mode}: no stateful boot"
        );
    }
}

/// R2 #15 (MED) — a missing, unparsable or unsupported request argument is the typed
/// `operator_target_malformed` refusal (before trust, credentials and any state) and never
/// echoes the offending value.
///
/// **Plant (one site):** `main.rs`, `parse_direct_one_shot`, the namespace arm anchor
/// `                _ => return Err(malformed_target()),` → `                _ => std::process::exit(1),`
/// (an untyped exit). Red: this test (the namespace cases lose their typed code).
#[test]
fn malformed_request_arguments_are_a_typed_refusal_that_echoes_nothing() {
    use maos_bin::operator_oneshot::EXIT_MALFORMED;
    let _g = lock();
    let canary = "canary-arg-5521";
    let cases: [(&str, &str, Option<&str>); 7] = [
        ("collective-erase", "MAOS_COLLECTIVE_ERASE_PID", None),
        (
            "collective-erase",
            "MAOS_COLLECTIVE_ERASE_PID",
            Some(canary),
        ),
        (
            "collective-erase",
            "MAOS_COLLECTIVE_ERASE_NAMESPACE",
            Some(canary),
        ),
        (
            "collective-erase",
            "MAOS_COLLECTIVE_ERASE_NAMESPACE",
            Some("principal"),
        ),
        ("collective-erase", "MAOS_COLLECTIVE_ERASE_KEY", None),
        ("legal-hold-release", "MAOS_LEGAL_HOLD_PRINCIPAL", None),
        (
            "legal-hold-release",
            "MAOS_LEGAL_HOLD_PRINCIPAL",
            Some("   "),
        ),
    ];
    for (mode, name, value) in cases {
        let label = format!("{mode} {name}={value:?}");
        let child = Child::new();
        let mut command = child.with_credentials(child.command(mode));
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
        let output = command.output().expect("run the child");
        assert_typed(&output, "operator_target_malformed", EXIT_MALFORMED, &label);
        for stream in [&output.stdout, &output.stderr] {
            assert!(
                !String::from_utf8_lossy(stream).contains(canary),
                "{label}: the offending value is echoed"
            );
        }
        assert!(
            !child.data_home.join("maos").exists(),
            "{label}: a malformed request touches no state"
        );
    }
}

/// R2 #6/#8/#15 — structure: the erase arm writes its audit frame through the fallible writer,
/// both error arms handle the completion result, and the mode is resolved before the lock set.
#[test]
fn the_arms_use_the_fallible_writer_and_propagate_receipts() {
    let main = include_str!("../src/main.rs");
    let erase = arm(
        main,
        "if mode == \"collective-erase\" {",
        "if mode == \"uninstall\" {",
    );
    assert!(!erase.contains("insert_kernel_event_returning_id("));
    assert!(erase.contains("record_erase_audit("));
    let release = arm(
        main,
        "if mode == \"legal-hold-release\" {",
        "if mode == \"collective-erase\" {",
    );
    for body in [erase, release] {
        assert!(
            !body.contains("let _ = maos_bin::operator_oneshot::record_completion"),
            "a completion result is discarded"
        );
    }
    let boot = &main[main.find("async fn main(").expect("main")..];
    before(
        boot,
        "invocation_incompatible()",
        "acquire_existing_store_lock_set(",
    );
    before(
        boot,
        "map(parse_direct_one_shot)",
        "acquire_existing_store_lock_set(",
    );
    before(
        boot,
        "acquire_existing_store_lock_set(",
        "admit_direct_one_shot(",
    );
}
