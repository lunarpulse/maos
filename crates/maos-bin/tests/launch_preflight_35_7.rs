#![cfg(all(feature = "network", feature = "wasm-host", unix))]
//! Story 35.7 slice 3 — the launch gate list (AD-23): order, precedence, the disposition, the
//! read-only readers, and the no-write witness. The compile gate is injected; the sandboxed
//! runner child is slice 4's.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use maos_bin::budget_gate::{BudgetGate, RefusalMode};
use maos_bin::crypto_provider::SelectedCrypto;
#[path = "support/launch_host_35_7.rs"]
mod host;
use host::{echo, pins, Host};
use maos_bin::launch_preflight::{
    evaluate, Artifact, CompileCheck, CompileRefusal, CrlFile, Deps, Evaluation, FileHolds, Gate,
    HoldReader, LogYanks, Member, Outcome, RevocationReader, YankReader, YankRecord,
    CODE_COMPILE_FAILED, CODE_GATE_UNAVAILABLE, CODE_HELD, CODE_REVOKED,
};
use maos_bin::publisher_trust::PublisherPins;
use maos_domain::revocation::{
    canonical_entries_bytes, CrlId, RevocationEntry, RevocationOrigin, SignedRevocationList,
};
use maos_kernel_core::iac::TransparencyLogAdapter;
use maos_kernel_core::security::RingCryptoProvider;

struct Compile {
    verdict: Result<(), CompileRefusal>,
    calls: Cell<u32>,
}

impl Compile {
    fn ok() -> Self {
        Self {
            verdict: Ok(()),
            calls: Cell::new(0),
        }
    }
    fn refusing() -> Self {
        Self {
            verdict: Err(CompileRefusal {
                code: CODE_COMPILE_FAILED,
                detail: "does not compile".into(),
            }),
            calls: Cell::new(0),
        }
    }
}

impl CompileCheck for Compile {
    fn check(&self, _artifact: &Artifact) -> Result<(), CompileRefusal> {
        self.calls.set(self.calls.get() + 1);
        self.verdict.clone()
    }
}

struct Holds(Result<bool, String>);
impl HoldReader for Holds {
    fn is_held(&self, _: &str, _: &str) -> Result<bool, String> {
        self.0.clone()
    }
}
struct Yanks(Result<Option<YankRecord>, String>);
impl YankReader for Yanks {
    fn latest(&self, _: &str, _: &str) -> Result<Option<YankRecord>, String> {
        self.0.clone()
    }
}
struct Crl(Result<bool, String>);
impl RevocationReader for Crl {
    fn revoked(&self, _: &str, _: &str) -> Result<bool, String> {
        self.0.clone()
    }
}

/// Everything a case varies; defaults are an anchored, budgeted, unheld, unyanked member.
struct Case<'a> {
    pins: PublisherPins,
    budget: BudgetGate,
    known: &'a dyn Fn(&str) -> bool,
    holds: Holds,
    yanks: Yanks,
    crl: Crl,
    compile: Compile,
}

impl Case<'_> {
    /// `name` has a budget entry.
    fn new(pins: PublisherPins, name: &str) -> Self {
        let policy = maos_bin::budget_policy::BudgetPolicy::parse(&format!(
            r#"{{"version":1,"delta_ms":1000,"max_admissions":1,"max_outstanding":1,
                "max_attempt_micro_usd":1,"prices":[],
                "budgets":[{{"spirit":"{name}","limit_micro_usd":1}}]}}"#
        ))
        .unwrap();
        Self {
            pins,
            budget: BudgetGate::new(Some(Arc::new(policy)), RefusalMode::Warn),
            known: &|_| true,
            holds: Holds(Ok(false)),
            yanks: Yanks(Ok(None)),
            crl: Crl(Ok(false)),
            compile: Compile::ok(),
        }
    }

    fn run(&self, host: &Host, member: &Member) -> Evaluation {
        let log = TransparencyLogAdapter::open_read_only(&host.path("data/log.sqlite")).unwrap();
        let crypto = SelectedCrypto {
            name: "ring",
            version: "test",
            defaulted: false,
            provider: Arc::new(RingCryptoProvider),
        };
        let archive = host.path("archive");
        evaluate(
            member,
            &Deps {
                crypto: &crypto,
                pins: &self.pins,
                providers: None,
                log: &log,
                known_recipient: self.known,
                promotion_bus: true,
                wasm_engine: true,
                archive_root: &archive,
                budget: &self.budget,
                holds: &self.holds,
                yanks: &self.yanks,
                revocations: &self.crl,
                compile: &self.compile,
                foreign: None,
                grants: &maos_bin::foreign::config::ForeignGrants::default(),
            },
        )
    }
}

fn gates(failures: &[maos_bin::launch_preflight::GateFailure]) -> Vec<Gate> {
    failures.iter().map(|failure| failure.gate).collect()
}

#[test]
fn an_anchored_budgeted_member_is_accepted_and_every_gate_ran() {
    let host = Host::new();
    let (member, key) = host.install("accepted", 0x61, "", &echo());
    let case = Case::new(pins(&[("accepted", &key)]), "accepted");
    let evaluation = case.run(&host, &member);
    let d = &evaluation.disposition;
    assert_eq!(d.outcome, Outcome::Accepted, "{:?}", d.failures);
    assert_eq!(d.code, None);
    assert!(d.failures.is_empty() && d.skipped.is_empty() && d.warnings.is_empty());
    assert_eq!(case.compile.calls.get(), 1, "the compile gate ran once");
    assert!(evaluation.launch.is_some_and(|l| l.artifact.is_some()));
}

#[test]
fn two_independent_failures_are_both_listed_in_list_order_and_the_first_gives_the_code() {
    let host = Host::new();
    let (member, _key) = host.install("two-fail", 0x62, "", &echo());
    // No pins entry for the member (gate 2) and a component that does not compile (gate 13).
    let mut case = Case::new(pins(&[]), "two-fail");
    case.compile = Compile::refusing();
    let d = case.run(&host, &member).disposition;
    assert_eq!(d.outcome, Outcome::Refused);
    assert_eq!(d.code, Some("installed_publisher_unanchored"));
    assert_eq!(
        gates(&d.failures),
        [Gate::PublisherPin, Gate::RunnerCompile]
    );
    assert_eq!(d.failures[1].code, CODE_COMPILE_FAILED);
    assert!(
        d.failures[0].detail.contains("publisher_pins_file"),
        "{}",
        d.failures[0].detail
    );
    assert!(d.skipped.is_empty());
}

#[test]
fn a_refused_manifest_skips_every_gate_that_needs_it() {
    let host = Host::new();
    let (member, key) = host.install(
        "bad-manifest",
        0x63,
        "[hot_swap]\nstate_schema_version = \"not-a-number\"\n",
        &echo(),
    );
    let case = Case::new(pins(&[("bad-manifest", &key)]), "bad-manifest");
    let d = case.run(&host, &member).disposition;
    assert_eq!(d.outcome, Outcome::Refused);
    assert_eq!(gates(&d.failures), [Gate::GateManifest], "{:?}", d.failures);
    assert_eq!(
        d.skipped,
        Gate::ALL[3..],
        "everything after the manifest gate"
    );
    assert_eq!(case.compile.calls.get(), 0);
}

#[test]
fn a_package_that_does_not_verify_skips_everything_after_the_first_gate() {
    let host = Host::new();
    let (mut member, key) = host.install("tampered", 0x64, "", &echo());
    let installed = member.manifest.parent().unwrap().to_path_buf();
    std::fs::write(installed.join("dist/spirit.wasm"), b"tampered").unwrap();
    member.name = "tampered".into();
    let case = Case::new(pins(&[("tampered", &key)]), "tampered");
    let d = case.run(&host, &member).disposition;
    assert_eq!(d.outcome, Outcome::Refused);
    assert_eq!(gates(&d.failures), [Gate::VerifyInstalledLaunch]);
    assert_eq!(d.skipped, Gate::ALL[1..]);
}

#[test]
fn a_consent_recipient_counts_by_the_hosts_rule() {
    let host = Host::new();
    let (member, key) = host.install(
        "sender",
        0x65,
        "[consent.recall]\nother = \"header_only\"\n",
        &echo(),
    );
    let mut case = Case::new(pins(&[("sender", &key)]), "sender");
    case.known = &|id| id == "other";
    let d = case.run(&host, &member).disposition;
    assert_eq!(d.outcome, Outcome::Accepted, "{:?}", d.failures);
    case.known = &|_| false;
    let d = case.run(&host, &member).disposition;
    assert_eq!(d.outcome, Outcome::Refused);
    assert_eq!(d.code, Some("consent_recipient_unknown"));
    assert_eq!(gates(&d.failures), [Gate::ConsentRecipients]);
}

#[test]
fn an_active_hold_is_held_and_a_held_member_that_does_not_compile_is_refused() {
    let host = Host::new();
    let (member, key) = host.install("held", 0x66, "", &echo());
    let mut case = Case::new(pins(&[("held", &key)]), "held");
    case.holds = Holds(Ok(true));
    let d = case.run(&host, &member).disposition;
    assert_eq!((d.outcome, d.code), (Outcome::Held, Some(CODE_HELD)));
    assert!(d.failures.is_empty());
    case.compile = Compile::refusing();
    let d = case.run(&host, &member).disposition;
    assert_eq!(
        (d.outcome, d.code),
        (Outcome::Refused, Some(CODE_COMPILE_FAILED))
    );
}

#[test]
fn a_recorded_yank_warns_or_revokes_and_an_unreadable_record_refuses() {
    let host = Host::new();
    let (member, key) = host.install("yanked", 0x67, "", &echo());
    let mut case = Case::new(pins(&[("yanked", &key)]), "yanked");
    case.yanks = Yanks(Ok(Some(YankRecord::Warned)));
    let d = case.run(&host, &member).disposition;
    assert_eq!(d.outcome, Outcome::Accepted);
    assert_eq!(d.warnings, ["yanked"]);
    case.yanks = Yanks(Ok(Some(YankRecord::AutoRevokeRequested)));
    let d = case.run(&host, &member).disposition;
    assert_eq!((d.outcome, d.code), (Outcome::Refused, Some(CODE_REVOKED)));
    case.yanks = Yanks(Err("the log is unreadable".into()));
    let d = case.run(&host, &member).disposition;
    assert_eq!(
        (d.outcome, d.code),
        (Outcome::Refused, Some(CODE_GATE_UNAVAILABLE))
    );
    assert_eq!(gates(&d.failures), [Gate::YankDisposition]);
}

#[test]
fn a_revocation_the_host_would_apply_refuses_and_an_unverifiable_list_does_not_admit() {
    let host = Host::new();
    let (member, key) = host.install("revoked", 0x68, "", &echo());
    let seed = [7u8; 32];
    let keypair = ring::signature::Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
    let anchor: [u8; 32] = ring::signature::KeyPair::public_key(&keypair)
        .as_ref()
        .try_into()
        .unwrap();
    let entries =
        vec![RevocationEntry::new("revoked", ">=1.0.0,<2.0.0", "compromised", None).unwrap()];
    let signature: [u8; 64] = maos_domain::ports::CryptoProvider::sign_capability_token(
        &RingCryptoProvider,
        &seed,
        &canonical_entries_bytes(&entries).unwrap(),
    )
    .unwrap()
    .try_into()
    .unwrap();
    let list = SignedRevocationList::new(
        CrlId::from_entries(&entries).unwrap(),
        1,
        0,
        RevocationOrigin::Operator,
        entries,
        signature,
        anchor,
    )
    .unwrap();
    std::fs::write(
        host.path("crl/latest.signed.json"),
        serde_json::to_vec(&list).unwrap(),
    )
    .unwrap();
    let mut case = Case::new(pins(&[("revoked", &key)]), "revoked");
    let verified = CrlFile::read(&host.path("crl"), Some(&anchor), &RingCryptoProvider);
    assert_eq!(verified.revoked("revoked", "1.0.0"), Ok(true));
    assert_eq!(verified.revoked("revoked", "2.0.0"), Ok(false));
    assert_eq!(verified.revoked("other", "1.0.0"), Ok(false));
    // A list signed by a key other than the anchor is an error, never "no list".
    let wrong_anchor = CrlFile::read(&host.path("crl"), Some(&[9u8; 32]), &RingCryptoProvider);
    assert!(wrong_anchor.revoked("revoked", "1.0.0").is_err());
    let no_anchor = CrlFile::read(&host.path("crl"), None, &RingCryptoProvider);
    assert!(no_anchor.revoked("revoked", "1.0.0").is_err());
    // An absent file is no list.
    let none = CrlFile::read(&host.path("nowhere"), None, &RingCryptoProvider);
    assert_eq!(none.revoked("revoked", "1.0.0"), Ok(false));

    case.crl = Crl(verified.revoked("revoked", "1.0.0"));
    let d = case.run(&host, &member).disposition;
    assert_eq!((d.outcome, d.code), (Outcome::Refused, Some(CODE_REVOKED)));
    case.crl = Crl(wrong_anchor.revoked("revoked", "1.0.0"));
    let d = case.run(&host, &member).disposition;
    assert_eq!(
        (d.outcome, d.code),
        (Outcome::Refused, Some(CODE_GATE_UNAVAILABLE))
    );
}

#[test]
fn the_budget_gate_warns_under_warn_and_refuses_under_refuse() {
    let host = Host::new();
    let (member, key) = host.install("unbudgeted", 0x69, "", &echo());
    let mut case = Case::new(pins(&[("unbudgeted", &key)]), "unbudgeted");
    case.budget = BudgetGate::new(None, RefusalMode::Warn);
    let d = case.run(&host, &member).disposition;
    assert_eq!(d.outcome, Outcome::Accepted);
    assert_eq!(d.warnings, ["unbudgeted"]);
    assert_eq!(d.effects.len(), 1, "the row boot writes comes back as data");
    case.budget = BudgetGate::new(None, RefusalMode::Refuse);
    let d = case.run(&host, &member).disposition;
    assert_eq!(
        (d.outcome, d.code),
        (Outcome::Refused, Some("budget_absent"))
    );
    assert_eq!(gates(&d.failures), [Gate::BudgetStanding]);
}

#[test]
fn file_holds_read_the_store_without_creating_it() {
    let host = Host::new();
    let path = host.path("quarantine/holds.json");
    let absent = FileHolds::read(Some(&path));
    assert_eq!(absent.is_held("a", "1.0.0"), Ok(false));
    assert!(!path.exists() && !path.parent().unwrap().exists());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        r#"{"schema_version":1,"holds":[{"spirit_id":"a","version":"1.0.0","origin":"x","cause":"y","publisher":null}]}"#,
    )
    .unwrap();
    let held = FileHolds::read(Some(&path));
    assert_eq!(held.is_held("a", "1.0.0"), Ok(true));
    assert_eq!(held.is_held("a", "2.0.0"), Ok(false));
    std::fs::write(&path, b"not json").unwrap();
    assert!(FileHolds::read(Some(&path)).is_held("a", "1.0.0").is_err());
}

/// Every file under `root` with its bytes, in path order.
fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.insert(path.clone(), Vec::new());
                walk(&path, out);
            } else {
                out.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, &mut out);
    out
}

#[test]
fn evaluating_a_member_writes_nothing_under_the_host_roots() {
    let host = Host::new();
    // A member with a warn-budget (an effect), under a live log writer: the roots must not move.
    let (member, key) = host.install("quiet", 0x6a, "", &echo());
    let mut case = Case::new(pins(&[("quiet", &key)]), "quiet");
    case.budget = BudgetGate::new(None, RefusalMode::Warn);
    let before = tree(host.dir.path());
    let evaluation = case.run(&host, &member);
    assert_eq!(evaluation.disposition.outcome, Outcome::Accepted);
    assert!(!evaluation.disposition.effects.is_empty());
    drop(evaluation);
    assert_eq!(tree(host.dir.path()), before, "the roots changed");
}

#[test]
fn yank_rows_the_runtime_wrote_are_read_back_latest_wins() {
    use maos_kernel_core::iac::transparency_log::FrameKind;
    let host = Host::new();
    let row = |outcome: &str, version: &str| {
        let payload = serde_json::json!({
            "spirit_id": "yanked", "version": version, "origin": "Registry",
            "publisher": "00", "cause": "test", "outcome": outcome,
        });
        let _ = host.writer().insert_frame_event(
            FrameKind::SpiritRevoked,
            0,
            None,
            "registry-yank-policy",
            payload.to_string().as_bytes(),
            maos_domain::invariants::i3::FrameOrigin::Kernel,
        );
    };
    row("warned", "1.0.0");
    row("warned", "2.0.0");
    row("auto-revoke-requested", "1.0.0");
    let log = TransparencyLogAdapter::open_read_only(&host.path("data/log.sqlite")).unwrap();
    let yanks = LogYanks::read(&log);
    assert_eq!(
        yanks.latest("yanked", "1.0.0"),
        Ok(Some(YankRecord::AutoRevokeRequested)),
        "the later row of an identity wins"
    );
    assert_eq!(
        yanks.latest("yanked", "2.0.0"),
        Ok(Some(YankRecord::Warned))
    );
    assert_eq!(yanks.latest("yanked", "3.0.0"), Ok(None));
    assert_eq!(yanks.latest("other", "1.0.0"), Ok(None));
}
