//! Operator-authorized collection. Admission bytes are separate from the
//! resulting archive; neither a corpus hash nor a provider reply admits a row.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use maos_eval::onboarding_gate_corpus::sha256_hex;
use maos_providers::Provider;
use serde::{Deserialize, Serialize};

use super::{collector, hello_nash, mira, orchestrator_collection_plan, resolve_revision};

const SCHEMA: &str = "maos.spirit-collection-admission.v1";
const MAX_ADMISSION: u64 = 64 * 1024;
const ORDER: [&str; 4] = ["orchestrator", "hello-spirit", "mira", "nash"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Admission {
    schema: String,
    class: String,
    run_id: String,
    corpus_version: String,
    corpus_sha256: String,
    label_version: String,
    prompt_version: String,
    template_sha256: String,
    reviewer: String,
    label_evidence: String,
    exposure_evidence: String,
    predecessors: Vec<Predecessor>,
    cells: Vec<AdmittedCell>,
    #[serde(default)]
    hello: Vec<hello_nash::HelloFact>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Predecessor {
    class: String,
    archive_sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdmittedCell {
    row_id: String,
    family: String,
    provider_id: String,
    model_id: String,
}

/// Entire frozen matrix, locally rendered and bound to an external admission.
/// The private fields prevent a caller from replacing reviewed requests.
pub struct Collection {
    class: &'static str,
    plan: collector::Plan,
    run_id: String,
    hello: Vec<hello_nash::HelloFact>,
    admission_sha256: String,
}

/// A local acquisition receipt, not a score or an assertion that labels are correct.
#[derive(Debug, Serialize)]
pub struct CollectionReceipt {
    class: &'static str,
    run_id: String,
    recorded_at: String,
    cells: usize,
    admission_sha256: String,
    archive_sha256: String,
}

const AUTHORIZATION_SCHEMA: &str = "maos.spirit-collection-authorization.v1";
const MAX_AUTHORIZATION: u64 = 4 * 1024;

/// Why an operator authorization did not permit a collection. Every variant is
/// raised before the first provider call except a failed consumption, which
/// also happens before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorizationError {
    /// The operator has not created the one-shot authorization for this admission.
    Missing,
    /// The file is not an owner-only regular file binding this run id and admission digest.
    Invalid,
    /// This admission's authorization was already spent; a new one needs the operator.
    AlreadyConsumed,
    /// The authorization could not be atomically consumed.
    Unconsumable,
}

impl std::fmt::Display for AuthorizationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Missing => "no operator authorization for this admission digest",
            Self::Invalid => {
                "operator authorization is not an owner-only file binding this run id and admission digest"
            }
            Self::AlreadyConsumed => {
                "operator authorization already consumed; the operator must authorize a new run"
            }
            Self::Unconsumable => "operator authorization could not be consumed",
        })
    }
}

/// Why a collection did not produce a receipt.
#[derive(Debug)]
pub enum CollectionError {
    /// The one-shot operator authorization refused the run.
    Unauthorized(AuthorizationError),
    /// Any other refusal or failure (already redacted to a safe message).
    Refused(String),
}

impl From<String> for CollectionError {
    fn from(message: String) -> Self {
        Self::Refused(message)
    }
}

impl std::fmt::Display for CollectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unauthorized(error) => error.fmt(f),
            Self::Refused(message) => f.write_str(message),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Authorization {
    schema: String,
    run_id: String,
    admission_sha256: String,
}

/// `(authorization, consumed marker)` for one admission digest, in the private directory.
fn authorization_paths(dir: &Path, admission_sha256: &str) -> (PathBuf, PathBuf) {
    (
        dir.join(format!("authorize-{admission_sha256}.json")),
        dir.join(format!("authorize-{admission_sha256}.consumed")),
    )
}

/// Check, without spending it, that the operator created an owner-only
/// authorization naming exactly this run id and admission digest.
fn verify_authorization(
    dir: &Path,
    admission_sha256: &str,
    run_id: &str,
) -> Result<Vec<u8>, AuthorizationError> {
    let (path, marker) = authorization_paths(dir, admission_sha256);
    match marker.symlink_metadata() {
        Ok(_) => return Err(AuthorizationError::AlreadyConsumed),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(AuthorizationError::Unconsumable),
    }
    let bytes = read_grant(&path)?;
    let granted: Authorization =
        serde_json::from_slice(&bytes).map_err(|_| AuthorizationError::Invalid)?;
    if granted.schema != AUTHORIZATION_SCHEMA
        || granted.run_id != run_id
        || granted.admission_sha256 != admission_sha256
    {
        return Err(AuthorizationError::Invalid);
    }
    Ok(bytes)
}

/// A grant is acceptable only as a regular file owned by the effective user,
/// with no group/other permission bits, within the size bound.
fn grant_metadata_ok(is_file: bool, uid: u32, mode: u32, len: u64, euid: u32) -> bool {
    is_file && uid == euid && mode & 0o077 == 0 && len <= MAX_AUTHORIZATION
}

/// Read a grant, judging type, owner, mode and size on the opened descriptor
/// (never the pathname) before reading any byte.
fn read_grant(path: &Path) -> Result<Vec<u8>, AuthorizationError> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                AuthorizationError::Missing
            } else {
                AuthorizationError::Invalid
            }
        })?;
    let metadata = file.metadata().map_err(|_| AuthorizationError::Invalid)?;
    let euid = collector::effective_uid().map_err(|_| AuthorizationError::Invalid)?;
    if !grant_metadata_ok(
        metadata.is_file(),
        metadata.uid(),
        metadata.mode(),
        metadata.len(),
        euid,
    ) {
        return Err(AuthorizationError::Invalid);
    }
    let mut bytes = Vec::new();
    file.take(MAX_AUTHORIZATION + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| AuthorizationError::Invalid)?;
    if bytes.len() as u64 > MAX_AUTHORIZATION {
        return Err(AuthorizationError::Invalid);
    }
    Ok(bytes)
}

/// Make a directory change durable.
fn sync_dir(dir: &Path) -> Result<(), AuthorizationError> {
    std::fs::File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(|_| AuthorizationError::Unconsumable)
}

/// Spend the authorization atomically, permanently and durably. A hard link
/// claims whatever entry is current and creates the consumed marker only if
/// absent (so of two racing runs exactly one wins and a replay of the same
/// file is refused); the claimed file must still be exactly the verified
/// grant, else the run is refused and the replacement removed (the marker
/// stays, so nothing is re-armed). The directory is synced after the marker
/// exists and after the grant is removed, so a crash cannot resurrect the
/// grant, and a sync failure refuses dispatch. The marker stays, so no later
/// failure re-arms the run and the output path plays no part.
fn consume_authorization(
    dir: &Path,
    admission_sha256: &str,
    verified: &[u8],
) -> Result<(), AuthorizationError> {
    let (path, marker) = authorization_paths(dir, admission_sha256);
    std::fs::hard_link(&path, &marker).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => AuthorizationError::AlreadyConsumed,
        std::io::ErrorKind::NotFound => AuthorizationError::Missing,
        _ => AuthorizationError::Unconsumable,
    })?;
    sync_dir(dir)?;
    let claimed_is_verified = read_grant(&marker).is_ok_and(|claimed| claimed == verified);
    let removed = std::fs::remove_file(&path);
    sync_dir(dir)?;
    if !claimed_is_verified {
        return Err(AuthorizationError::Invalid);
    }
    removed.map_err(|_| AuthorizationError::Unconsumable)
}

/// The archive's file name inside the private directory: one plain component.
fn archive_name(name: &str) -> Result<&str, String> {
    let mut parts = Path::new(name).components();
    match (parts.next(), parts.next()) {
        (Some(std::path::Component::Normal(only)), None)
            if only == name && !name.starts_with("authorize-") && !name.starts_with('.') =>
        {
            Ok(name)
        }
        _ => Err("--out must be a plain file name inside the private directory".into()),
    }
}

fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && s.bytes().any(|b| b != b'0')
}

fn evidence_text(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.contains('*') && !s.chars().any(char::is_control)
}

/// Load explicitly trusted, independently reviewed admission. The digest must
/// come from the operator, not be taken from the file being verified. Evidence
/// references and predecessor receipts are the reviewer's attestations; this
/// verifies exact binding, not the truth of those external attestations.
pub fn admit_collection(
    class: &str,
    admission_path: &Path,
    trusted_admission_sha256: &str,
) -> Result<Collection, String> {
    // The Hello audit file the admission names is opened only in `record`,
    // after the operator grant has been verified.
    let admitted = admit(
        class,
        admission_path,
        trusted_admission_sha256,
        hello_nash::hello_for_collection,
    )?;
    if class == "nash"
        && admitted.plan.prompt_version != hello_nash::NASH_COLLECTION_REVISION.prompt_version()
    {
        let revision = hello_nash::resolve_nash_revision(
            admitted.plan.prompt_version,
            admitted.plan.template_sha256,
        )?;
        return Err(hello_nash::historical_nash_refusal(revision));
    }
    Ok(Collection {
        class: admitted.plan.class,
        plan: admitted.plan,
        run_id: admitted.run_id,
        hello: admitted.hello,
        admission_sha256: trusted_admission_sha256.to_owned(),
    })
}

/// An admission that passed every check: the re-derived frozen plan, the
/// admitted run id and the reviewer's Hello runtime facts (Hello only).
pub(super) struct Admitted {
    pub plan: collector::Plan,
    pub run_id: String,
    pub hello: Vec<hello_nash::HelloFact>,
    pub nash: Vec<hello_nash::NashRecord>,
}

/// Admission for replay: identical validation, but the Hello plan is re-derived
/// from the attested facts without reopening the audit database.
pub(super) fn admit_replay(
    class: &str,
    admission_path: &Path,
    trusted_admission_sha256: &str,
) -> Result<Admitted, String> {
    admit(
        class,
        admission_path,
        trusted_admission_sha256,
        hello_nash::hello_for_replay,
    )
}

fn admit(
    class: &str,
    admission_path: &Path,
    trusted_admission_sha256: &str,
    hello_plan: fn(&[hello_nash::HelloFact]) -> Result<collector::Plan, String>,
) -> Result<Admitted, String> {
    let stage = ORDER
        .iter()
        .position(|&id| id == class)
        .ok_or_else(|| format!("unknown 28.4 collection class `{class}`"))?;
    if !digest(trusted_admission_sha256) {
        return Err("admission sha256 must be nonzero lowercase 64-hex".into());
    }
    // Refuse pipes/devices: a decision is a finite local file, not a stream.
    let open_error = |e| format!("admission file: {e}");
    let metadata = std::fs::symlink_metadata(admission_path).map_err(open_error)?;
    if !metadata.is_file() || metadata.len() > MAX_ADMISSION {
        return Err("admission must be a bounded regular file".into());
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let file = options.open(admission_path).map_err(open_error)?;
    let opened = file.metadata().map_err(open_error)?;
    if !opened.is_file() || opened.len() > MAX_ADMISSION {
        return Err("admission must be a bounded regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_ADMISSION + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("admission read: {e}"))?;
    if bytes.len() as u64 > MAX_ADMISSION || sha256_hex(&bytes) != trusted_admission_sha256 {
        return Err("admission bytes do not match the trusted bounded digest".into());
    }
    let approved: Admission =
        serde_json::from_slice(&bytes).map_err(|e| format!("admission schema: {e}"))?;
    if approved.schema != SCHEMA || approved.class != class {
        return Err("admission schema or class does not match this collection".into());
    }
    for (name, value) in [
        ("run_id", &approved.run_id),
        ("reviewer", &approved.reviewer),
        ("label_evidence", &approved.label_evidence),
        ("exposure_evidence", &approved.exposure_evidence),
    ] {
        if !evidence_text(value) {
            return Err(format!("admission must identify {name}"));
        }
    }
    let mut seen = BTreeSet::new();
    // Only Hello is chained (behind a passing Orchestrator archive); the
    // Orchestrator, Mira and Nash stages are independent and attest nothing.
    let expected: &[&str] = if class == "hello-spirit" {
        &["orchestrator"]
    } else {
        &[]
    };
    if approved.predecessors.len() != expected.len()
        || approved
            .predecessors
            .iter()
            .zip(expected)
            .any(|(receipt, expected)| {
                receipt.class != *expected
                    || !digest(&receipt.archive_sha256)
                    || !seen.insert(&receipt.archive_sha256)
            })
    {
        return Err(format!(
            "admission predecessors for `{class}` must be exactly {expected:?} with distinct archive digests"
        ));
    }
    if class != "hello-spirit" && !approved.hello.is_empty() {
        return Err("Hello runtime facts are only valid for the Hello stage".into());
    }
    let mut nash = Vec::new();
    let plan = match class {
        "orchestrator" => {
            // The exact trusted pair selects a compiled revision before any
            // request is rendered; mixed, unknown or drifted pairs stop here.
            let revision = resolve_revision(&approved.prompt_version, &approved.template_sha256)?;
            orchestrator_collection_plan(revision)
        }
        "hello-spirit" => hello_plan(&approved.hello),
        "mira" => mira::collection_plan(),
        "nash" => {
            // The exact trusted pair selects the revision, so a retained archive replays
            // under its own packet; `admit_collection` refuses a historical one.
            let revision = hello_nash::resolve_nash_revision(
                &approved.prompt_version,
                &approved.template_sha256,
            )?;
            nash = hello_nash::load_nash_for(revision)?;
            hello_nash::nash_from_rows(&nash)
        }
        _ => unreachable!("class checked by ORDER"),
    }?;
    for (name, actual, expected) in [
        (
            "corpus_version",
            &approved.corpus_version,
            plan.corpus_version,
        ),
        ("corpus_sha256", &approved.corpus_sha256, plan.corpus_sha256),
        ("label_version", &approved.label_version, plan.label_version),
        (
            "prompt_version",
            &approved.prompt_version,
            plan.prompt_version,
        ),
        (
            "template_sha256",
            &approved.template_sha256,
            plan.template_sha256,
        ),
    ] {
        if actual != expected {
            return Err(format!(
                "admission {name} does not match the compiled, frozen source"
            ));
        }
    }
    if approved.cells.len() != plan.jobs.len()
        || approved.cells.iter().zip(&plan.jobs).any(|(a, j)| {
            a.row_id != j.row_id
                || a.family != j.family
                || a.provider_id != j.provider_id
                || a.model_id != j.model_id
        })
    {
        return Err("admission cells do not match the entire ordered frozen matrix".into());
    }
    Ok(Admitted {
        plan,
        run_id: approved.run_id,
        hello: approved.hello,
        nash,
    })
}

impl Collection {
    /// Acquire one completion per admitted cell. No report is emitted on failure.
    /// Configure the exact drivers only after local preflight; there is no router.
    ///
    /// `private_dir` is the operator-private directory (owner-only, outside any
    /// git worktree) holding the one-shot authorization
    /// `authorize-<admission sha256>.json` and receiving the archive as
    /// `out_name`. The authorization is verified before any driver exists and
    /// atomically consumed before the first provider call, whatever `out_name`.
    pub fn record(
        self,
        factory: impl FnOnce(BTreeSet<&str>) -> Result<BTreeMap<String, Arc<dyn Provider>>, String>,
        private_dir: &Path,
        out_name: &str,
    ) -> Result<CollectionReceipt, CollectionError> {
        use time::format_description::well_known::Rfc3339;
        let name = archive_name(out_name)?;
        let dir = collector::private_dir(private_dir)?;
        let recorded_at = time::OffsetDateTime::now_utc()
            .replace_nanosecond(0)
            .map_err(|e| format!("collection timestamp: {e}"))?
            .format(&Rfc3339)
            .map_err(|e| format!("collection timestamp: {e}"))?;
        super::archive::validate_run(&self.run_id, &recorded_at)?;
        // The grant is verified before anything the admission merely names
        // (the Hello audit file) is opened.
        let granted = verify_authorization(&dir, &self.admission_sha256, &self.run_id)
            .map_err(CollectionError::Unauthorized)?;
        let plan = if self.class == "hello-spirit" {
            hello_nash::hello(&self.hello)?
        } else {
            self.plan
        };
        let class = plan.class;
        let cells = plan.jobs.len();
        let spent = std::cell::Cell::new(None);
        let outcome = collector::capture(
            plan,
            &dir.join(name),
            &self.run_id,
            &recorded_at,
            factory,
            || {
                consume_authorization(&dir, &self.admission_sha256, &granted).map_err(|error| {
                    spent.set(Some(error));
                    error.to_string()
                })
            },
        );
        let archive_sha256 = match outcome {
            Ok(sha) => sha,
            Err(message) => {
                return Err(spent.take().map_or(
                    CollectionError::Refused(message),
                    CollectionError::Unauthorized,
                ))
            }
        };
        Ok(CollectionReceipt {
            class,
            run_id: self.run_id,
            recorded_at,
            cells,
            admission_sha256: self.admission_sha256,
            archive_sha256,
        })
    }
}

#[cfg(test)]
mod tests {
    use maos_domain::ports::inference::{
        InferenceRequest, InferenceResponse, ProviderAttribution, StopReason, TokenUsage,
    };
    use maos_providers::{ProviderError, RecordedCompletion};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// A fresh owner-only directory (the archive directory must be private).
    fn private_tempdir() -> tempfile::TempDir {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    /// A synthetic wire at the provider boundary; never a provider run.
    struct AllHalt(&'static str, AtomicUsize);

    impl Provider for AllHalt {
        fn complete(&self, _: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
            panic!("collection must use the receipt-bearing method")
        }

        fn check_recording(&self, _: &InferenceRequest) -> Result<(), ProviderError> {
            Ok(())
        }

        fn complete_recorded(
            &self,
            req: &InferenceRequest,
        ) -> Result<RecordedCompletion, ProviderError> {
            assert_eq!(req.provider_id.as_deref(), Some(self.0));
            let ordinal = self.1.fetch_add(1, Ordering::SeqCst);
            Ok(RecordedCompletion {
                receipt_id: format!("test-message-{ordinal}"),
                response: InferenceResponse {
                    text: r#"{"dispatch_ambiguity":0.75}"#.into(),
                    stop_reason: StopReason::StopSequence,
                    usage: TokenUsage {
                        input_tokens: 9,
                        output_tokens: 3,
                    },
                    provider_attribution: ProviderAttribution {
                        provider_id: self.0.into(),
                        endpoint_url: format!("https://{}.invalid", self.0),
                        model_id: req.options.model_id.clone(),
                    },
                },
            })
        }
    }

    fn admission_for(matrix: &collector::Plan) -> serde_json::Value {
        let cells: Vec<_> = matrix.jobs.iter().map(|j| json!({
            "row_id": j.row_id, "family": j.family, "provider_id": j.provider_id, "model_id": j.model_id,
        })).collect();
        json!({
            "schema": SCHEMA, "class": matrix.class, "run_id": "local-test-control",
            "corpus_version": matrix.corpus_version, "corpus_sha256": matrix.corpus_sha256,
            "label_version": matrix.label_version, "prompt_version": matrix.prompt_version,
            "template_sha256": matrix.template_sha256, "cells": cells, "predecessors": [],
            "reviewer": "test only", "label_evidence": "test only", "exposure_evidence": "test only",
        })
    }

    fn admit_value(dir: &Path, decision: &serde_json::Value) -> Result<Collection, String> {
        let path = dir.join("review.json");
        let bytes = serde_json::to_vec(decision).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        admit_collection("orchestrator", &path, &sha256_hex(&bytes))
    }

    /// The operator's one-shot authorization for `collection`, owner-only.
    fn authorize(dir: &Path, collection: &Collection) {
        use std::os::unix::fs::PermissionsExt;
        let (path, _) = authorization_paths(dir, &collection.admission_sha256);
        std::fs::write(
            &path,
            serde_json::to_vec(&json!({
                "schema": AUTHORIZATION_SCHEMA,
                "run_id": collection.run_id,
                "admission_sha256": collection.admission_sha256,
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    /// Collect through synthetic providers, returning the archive path and digest.
    fn collect(
        dir: &Path,
        revision: orchestrator::AmbiguityPromptRevision,
    ) -> (std::path::PathBuf, String) {
        let out = dir.join("captured.json");
        let matrix = super::super::orchestrator_plan(revision).unwrap();
        assert_eq!(matrix.prompt_version, revision.version());
        let capture = if revision == super::super::COLLECTION_REVISION {
            admit_value(dir, &admission_for(&matrix)).unwrap()
        } else {
            // A historical archive can no longer be admitted; build one for replay only.
            assert!(admit_value(dir, &admission_for(&matrix)).is_err());
            Collection {
                class: "orchestrator",
                plan: matrix,
                run_id: "local-test-control".into(),
                hello: Vec::new(),
                admission_sha256: sha256_hex(revision.version().as_bytes()),
            }
        };
        authorize(dir, &capture);
        let a = Arc::new(AllHalt("anthropic", AtomicUsize::new(0)));
        let o = Arc::new(AllHalt("openai", AtomicUsize::new(0)));
        let receipt = capture
            .record(
                |pins| {
                    assert_eq!(pins, BTreeSet::from(["anthropic", "openai"]));
                    Ok(BTreeMap::from([
                        ("anthropic".into(), a.clone() as Arc<dyn Provider>),
                        ("openai".into(), o.clone() as Arc<dyn Provider>),
                    ]))
                },
                dir,
                "captured.json",
            )
            .unwrap();
        assert_eq!(a.1.load(Ordering::SeqCst), 24);
        assert_eq!(o.1.load(Ordering::SeqCst), 24);
        (out, receipt.archive_sha256)
    }

    #[test]
    fn admitted_orchestrator_collection_round_trips_through_production_replay() {
        for revision in super::super::PROMPT_REVISIONS {
            let dir = private_tempdir();
            let (out, digest) = collect(dir.path(), revision);
            let super::super::ReplayReport::Orchestrator(report) =
                super::super::replay("orchestrator", &out, &digest).unwrap()
            else {
                panic!("wrong report class");
            };
            assert_eq!(report.prompt_version, revision.version());
            assert_eq!(report.template_sha256, super::super::template_pin(revision));
            assert!(!report.pass, "the synthetic all-halt run misses precision");
            for pin in report.pins {
                assert_eq!(
                    (pin.counts.tp, pin.counts.fp, pin.valid_replies),
                    (12, 12, 24)
                );
            }
        }
    }

    /// The collected archive with cell `index` rewritten as a thinking-only cap
    /// exhaustion (`max_tokens`, empty text), stored beside it with its digest.
    fn with_capped_cell(path: &Path, index: usize) -> (PathBuf, String) {
        let mut doc: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        doc["cells"][index]["completion"]["text"] = json!("");
        doc["cells"][index]["completion"]["stop_reason"] = json!("max_tokens");
        let bytes = serde_json::to_vec(&doc).unwrap();
        let capped = path.with_file_name("capped.json");
        std::fs::write(&capped, &bytes).unwrap();
        (capped, sha256_hex(&bytes))
    }

    #[test]
    fn empty_incomplete_cell_scores_wrong_not_fatal_for_orchestrator() {
        let dir = private_tempdir();
        let revision = super::super::COLLECTION_REVISION;
        let (out, _) = collect(dir.path(), revision);
        let pins = super::super::ORCHESTRATOR_PINS.len();
        let (capped, digest) = with_capped_cell(&out, 0);
        let super::super::ReplayReport::Orchestrator(report) =
            super::super::replay("orchestrator", &capped, &digest)
                .expect("a cut-off cell is scored, not refused")
        else {
            panic!("wrong report class");
        };
        assert!(!report.pass);
        assert_eq!(report.pins.len(), pins);
        // The cut-off cell is a malformed reply on its pin; the other pin is untouched.
        assert_eq!(report.pins[0].valid_replies, 23);
        assert_eq!(report.pins[1].valid_replies, 24);
        assert_eq!(report.pins[0].counts.tp + report.pins[0].counts.fp, 23);
        assert_eq!(
            (report.pins[1].counts.tp, report.pins[1].counts.fp),
            (12, 12)
        );
    }

    #[test]
    fn spirit_reports_label_applied_unrecorded() {
        use maos_domain::ports::inference::Applied;
        let dir = private_tempdir();
        let revision = super::super::COLLECTION_REVISION;
        let (out, digest) = collect(dir.path(), revision);
        let super::super::ReplayReport::Orchestrator(report) =
            super::super::replay("orchestrator", &out, &digest).unwrap()
        else {
            panic!("wrong report class");
        };
        assert_eq!(report.applied, "unrecorded:pre_s6_replay");

        // The label follows what the archive reports, and nothing else moves with it.
        let packet = super::super::packet_for(revision);
        let matrix = super::super::Matrix::load(packet).unwrap();
        let cells = matrix.cells().unwrap();
        let expected = super::super::archive::Expected {
            class: super::super::ORCHESTRATOR,
            corpus_version: packet.corpus_version,
            corpus_sha256: packet.sha256,
            label_version: packet.label_version,
            prompt_version: revision.version(),
            template_sha256: super::super::template_pin(revision),
            cells: &cells,
        };
        let archive = super::super::archive::read(&out, &expected, &digest)
            .unwrap()
            .with_applied(Applied::NOT_CAPTURED);
        let other =
            super::super::score_orchestrator(revision, &matrix.rows, &archive, &digest).unwrap();
        assert_eq!(other.applied, "unrecorded:not_captured");
        let baseline = include_str!("testdata/baseline_orchestrator_report.json");
        crate::spirit_replay::assert_applied_over_baseline(
            &report,
            "unrecorded:pre_s6_replay",
            baseline,
            &["archive_sha256", "recorded_at"],
        );
        crate::spirit_replay::assert_applied_over_baseline(
            &other,
            "unrecorded:not_captured",
            baseline,
            &["archive_sha256", "recorded_at"],
        );
    }

    #[test]
    fn historical_packets_and_foreign_cells_are_refused_for_a_new_collection() {
        use orchestrator::AmbiguityPromptRevision::{V1, V2, V3};
        let dir = private_tempdir();
        let current = orchestrator_collection_plan(V3).unwrap();
        admit_value(dir.path(), &admission_for(&current)).expect("v3 admits");

        // The historical (v1/v2-era) packet is refused with its typed reason.
        for revision in [V1, V2] {
            let plan = super::super::orchestrator_plan(revision).unwrap();
            let refusal = admit_value(dir.path(), &admission_for(&plan))
                .err()
                .unwrap();
            assert!(refusal.contains("historical replay-only"), "{refusal}");
        }

        // A v3 admission carrying an old corpus identity, wrong label, or a
        // swapped template pair never reaches a plan.
        let old = super::super::orchestrator_plan(V2).unwrap();
        for (field, value) in [
            ("corpus_version", json!(old.corpus_version)),
            ("corpus_sha256", json!(old.corpus_sha256)),
            ("label_version", json!("oracle-witness-v0")),
            ("prompt_version", json!(old.prompt_version)),
            ("template_sha256", json!(old.template_sha256)),
        ] {
            let mut decision = admission_for(&current);
            decision[field] = value;
            assert!(admit_value(dir.path(), &decision).is_err(), "{field}");
        }

        // Cells: the exact 48 are admitted; an old-packet row, a tuning row,
        // a reordered pair, a wrong or aliased model, a drop or an extra are not.
        let cells = admission_for(&current)["cells"].clone();
        let tuning = {
            let packet: serde_json::Value =
                serde_json::from_str(super::super::HOLDOUT_V3_PACKET.fixture).unwrap();
            packet["tuning"][0].clone()
        };
        let cell_edits: Vec<Box<dyn Fn(&mut Vec<serde_json::Value>)>> = vec![
            Box::new(|c| c[0]["row_id"] = json!(super::super::HISTORICAL_PACKET.row_ids[0])),
            Box::new(move |c| {
                c[0]["row_id"] = tuning["id"].clone();
                c[1]["row_id"] = tuning["id"].clone();
            }),
            Box::new(|c| c.swap(0, 1)),
            Box::new(|c| c.swap(0, 2)),
            Box::new(|c| c[1]["model_id"] = json!("gpt-4o-mini")),
            Box::new(|c| c[0]["family"] = json!("weather")),
            Box::new(|c| {
                c.pop();
            }),
            Box::new(|c| c.push(c[0].clone())),
        ];
        for (index, edit) in cell_edits.iter().enumerate() {
            let mut decision = admission_for(&current);
            let mut edited = cells.as_array().unwrap().clone();
            edit(&mut edited);
            decision["cells"] = json!(edited);
            assert!(
                admit_value(dir.path(), &decision).is_err(),
                "cell edit {index}"
            );
        }
        let exact = cells.as_array().unwrap();
        assert_eq!(exact.len(), 48);
        for (i, cell) in exact.iter().enumerate() {
            let pin = if i % 2 == 0 {
                ("anthropic", "claude-haiku-5-5")
            } else {
                ("openai", "gpt-4o-mini-2024-07-18")
            };
            assert_eq!(
                (&cell["provider_id"], &cell["model_id"]),
                (&json!(pin.0), &json!(pin.1))
            );
        }
    }

    #[test]
    fn mismatched_prompt_version_and_digest_are_refused_before_collection_and_replay() {
        use super::super::orchestrator_plan;
        use orchestrator::AmbiguityPromptRevision::{V1, V2, V3};
        let plans = [V1, V2, V3].map(|r| orchestrator_plan(r).unwrap());
        let [v1, v2, v3] = &plans;
        assert_ne!(v1.template_sha256, v3.template_sha256);
        assert_ne!(v2.template_sha256, v3.template_sha256);

        // Admission: mixed, unknown, and drifted pairs never reach a plan.
        let dir = private_tempdir();
        let zeros = "0".repeat(64);
        for (version, digest) in [
            (v3.prompt_version, v1.template_sha256),
            (v3.prompt_version, v2.template_sha256),
            (v1.prompt_version, v3.template_sha256),
            (v2.prompt_version, v3.template_sha256),
            ("orchestrator-ambiguity/v4", v3.template_sha256),
            (v3.prompt_version, zeros.as_str()),
        ] {
            let mut decision = admission_for(v3);
            decision["prompt_version"] = json!(version);
            decision["template_sha256"] = json!(digest);
            assert!(
                admit_value(dir.path(), &decision).is_err(),
                "{version} {digest}"
            );
        }

        // Replay: an otherwise valid archive relabelled to another revision,
        // with its digest recomputed but its request hashes untouched, cannot score.
        for (recorded, relabel) in [(V1, v2), (V2, v3), (V3, v1), (V3, v2)] {
            let dir = private_tempdir();
            let (out, _) = collect(dir.path(), recorded);
            let own = orchestrator_plan(recorded).unwrap();
            let mut archive: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
            let rewrite = |archive: &mut serde_json::Value, version: &str, digest: &str| {
                archive["prompt_version"] = json!(version);
                archive["template_sha256"] = json!(digest);
                let bytes = serde_json::to_vec(archive).unwrap();
                std::fs::write(&out, &bytes).unwrap();
                super::super::replay("orchestrator", &out, &sha256_hex(&bytes))
            };
            assert!(
                rewrite(
                    &mut archive,
                    relabel.prompt_version,
                    relabel.template_sha256
                )
                .is_err(),
                "relabelled archive must not score"
            );
            for (version, digest) in [
                (relabel.prompt_version, "0".repeat(64)),
                (
                    "orchestrator-ambiguity/v4",
                    relabel.template_sha256.to_owned(),
                ),
                (relabel.prompt_version, own.template_sha256.to_owned()),
            ] {
                assert!(rewrite(&mut archive, version, &digest).is_err());
            }
        }
    }

    /// A defect in the V3 packet must not block an intact historical archive,
    /// and must fail a V3 archive closed.
    #[test]
    fn replay_validates_only_the_packet_bound_to_the_archives_revision() {
        use orchestrator::AmbiguityPromptRevision::{V1, V2, V3};
        let tampered_v3 = |packet: &'static super::super::Packet| {
            if std::ptr::eq(packet, &super::super::HOLDOUT_V3_PACKET) {
                let mut bytes = packet.fixture.as_bytes().to_vec();
                let at = bytes.iter().position(|b| *b == b'e').unwrap();
                bytes[at] = b'f';
                super::super::Matrix::load_from(
                    packet,
                    &String::from_utf8(bytes).unwrap(),
                    packet.sha256,
                )
            } else {
                super::super::Matrix::load(packet)
            }
        };
        for revision in [V1, V2, V3] {
            let dir = private_tempdir();
            let (out, digest) = collect(dir.path(), revision);
            let replayed = super::super::replay_orchestrator_with(&out, &digest, tampered_v3);
            if revision == V3 {
                assert!(replayed.unwrap_err().contains("digest differs"));
            } else {
                assert_eq!(replayed.unwrap().prompt_version, revision.version());
            }
        }
    }

    /// Rejects every call with a vendor body that echoes request text.
    struct Rejecting(AtomicUsize);

    impl Provider for Rejecting {
        fn complete(&self, _: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
            panic!("collection must use the receipt-bearing method")
        }

        fn check_recording(&self, _: &InferenceRequest) -> Result<(), ProviderError> {
            Ok(())
        }

        fn complete_recorded(
            &self,
            _: &InferenceRequest,
        ) -> Result<RecordedCompletion, ProviderError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(ProviderError::ProviderRejected {
                status: 503,
                body: "req_LEAK echoed task text".into(),
                retry_after_ms: None,
            })
        }
    }

    /// One admitted attempt against `provider`; the admission file is identical every time.
    fn attempt(
        dir: &Path,
        out_name: &str,
        provider: Arc<dyn Provider>,
        grant: bool,
    ) -> Result<CollectionReceipt, CollectionError> {
        let revision = super::super::COLLECTION_REVISION;
        let matrix = orchestrator_collection_plan(revision).unwrap();
        let collection = admit_value(dir, &admission_for(&matrix)).unwrap();
        if grant {
            authorize(dir, &collection);
        }
        collection.record(
            |_| {
                Ok(BTreeMap::from([
                    ("anthropic".into(), provider.clone()),
                    ("openai".into(), provider.clone()),
                ]))
            },
            dir,
            out_name,
        )
    }

    #[test]
    fn authorization_is_spent_once_per_admission_whatever_the_output_name() {
        use std::os::unix::fs::PermissionsExt;
        let dir = private_tempdir();
        let spy = Arc::new(Rejecting(AtomicUsize::new(0)));

        // Without the operator's file nothing runs.
        assert!(matches!(
            attempt(dir.path(), "a.json", spy.clone(), false),
            Err(CollectionError::Unauthorized(AuthorizationError::Missing))
        ));
        // A file that is group-readable or names another run is refused.
        let matrix = orchestrator_collection_plan(super::super::COLLECTION_REVISION).unwrap();
        let collection = admit_value(dir.path(), &admission_for(&matrix)).unwrap();
        authorize(dir.path(), &collection);
        let (path, marker) = authorization_paths(dir.path(), &collection.admission_sha256);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(matches!(
            attempt(dir.path(), "a.json", spy.clone(), false),
            Err(CollectionError::Unauthorized(AuthorizationError::Invalid))
        ));
        let wrong = std::fs::read_to_string(&path)
            .unwrap()
            .replace("local-test-control", "other-run");
        std::fs::write(&path, wrong).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(matches!(
            attempt(dir.path(), "a.json", spy.clone(), false),
            Err(CollectionError::Unauthorized(AuthorizationError::Invalid))
        ));
        assert_eq!(spy.0.load(Ordering::SeqCst), 0);
        assert!(!marker.exists());

        // A failed acquisition spends the authorization (one call, no retry)...
        let err = attempt(dir.path(), "a.json", spy.clone(), true).unwrap_err();
        let CollectionError::Refused(message) = err else {
            panic!("a provider failure is a refusal, not an authorization error");
        };
        assert!(
            message.contains("503") && !message.contains("LEAK"),
            "{message}"
        );
        assert_eq!(spy.0.load(Ordering::SeqCst), 1);
        assert!(marker.exists() && !path.exists());
        // ...and a different --out cannot buy the matrix again.
        for name in ["b.json", "a.json"] {
            assert!(matches!(
                attempt(dir.path(), name, spy.clone(), false),
                Err(CollectionError::Unauthorized(
                    AuthorizationError::AlreadyConsumed
                ))
            ));
        }
        assert_eq!(spy.0.load(Ordering::SeqCst), 1);
        // Even a re-created file for the same admission stays spent.
        authorize(dir.path(), &collection);
        assert!(matches!(
            attempt(dir.path(), "c.json", spy.clone(), false),
            Err(CollectionError::Unauthorized(
                AuthorizationError::AlreadyConsumed
            ))
        ));
        assert_eq!(spy.0.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_successful_collection_cannot_be_repeated_under_another_output_name() {
        let dir = private_tempdir();
        let (out, _) = collect(dir.path(), super::super::COLLECTION_REVISION);
        assert!(out.exists());
        let spy = Arc::new(Rejecting(AtomicUsize::new(0)));
        assert!(matches!(
            attempt(dir.path(), "again.json", spy.clone(), false),
            Err(CollectionError::Unauthorized(
                AuthorizationError::AlreadyConsumed
            ))
        ));
        assert_eq!(spy.0.load(Ordering::SeqCst), 0);
        assert!(!dir.path().join("again.json").exists());
    }

    #[test]
    fn output_name_stays_inside_the_private_directory() {
        let dir = private_tempdir();
        let spy = Arc::new(Rejecting(AtomicUsize::new(0)));
        for name in [
            "../x.json",
            "/tmp/x.json",
            "sub/x.json",
            ".hidden",
            "..",
            "authorize-x.json",
            "",
        ] {
            assert!(
                matches!(
                    attempt(dir.path(), name, spy.clone(), true),
                    Err(CollectionError::Refused(_))
                ),
                "{name}"
            );
        }
        assert_eq!(spy.0.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn grant_metadata_requires_regular_file_owned_by_us_without_group_or_other_bits() {
        assert!(grant_metadata_ok(true, 1000, 0o100600, 10, 1000));
        assert!(
            !grant_metadata_ok(false, 1000, 0o600, 10, 1000),
            "not a file"
        );
        assert!(
            !grant_metadata_ok(true, 1001, 0o600, 10, 1000),
            "foreign owner"
        );
        assert!(!grant_metadata_ok(true, 1000, 0o640, 10, 1000), "group bit");
        assert!(!grant_metadata_ok(true, 1000, 0o602, 10, 1000), "other bit");
        assert!(!grant_metadata_ok(
            true,
            1000,
            0o600,
            MAX_AUTHORIZATION + 1,
            1000
        ));
    }

    #[test]
    fn a_grant_replaced_after_verification_is_refused_and_leaves_nothing_armed() {
        let dir = private_tempdir();
        let matrix = orchestrator_collection_plan(super::super::COLLECTION_REVISION).unwrap();
        let collection = admit_value(dir.path(), &admission_for(&matrix)).unwrap();
        authorize(dir.path(), &collection);
        let verified =
            verify_authorization(dir.path(), &collection.admission_sha256, &collection.run_id)
                .unwrap();
        let (path, marker) = authorization_paths(dir.path(), &collection.admission_sha256);
        // Swap in a different (even owner-only) file between verification and claim.
        std::fs::remove_file(&path).unwrap();
        authorize(dir.path(), &collection);
        let mut swapped = std::fs::read(&path).unwrap();
        swapped.push(b'\n');
        std::fs::write(&path, swapped).unwrap();
        assert_eq!(
            consume_authorization(dir.path(), &collection.admission_sha256, &verified),
            Err(AuthorizationError::Invalid)
        );
        assert!(!path.exists(), "the replacement is not left armed");
        assert!(matches!(
            verify_authorization(dir.path(), &collection.admission_sha256, &collection.run_id),
            Err(AuthorizationError::AlreadyConsumed)
        ));
        assert!(marker.exists());
    }

    #[test]
    fn a_symlinked_grant_is_invalid() {
        let dir = private_tempdir();
        let matrix = orchestrator_collection_plan(super::super::COLLECTION_REVISION).unwrap();
        let collection = admit_value(dir.path(), &admission_for(&matrix)).unwrap();
        authorize(dir.path(), &collection);
        let (path, _) = authorization_paths(dir.path(), &collection.admission_sha256);
        let real = dir.path().join("real.json");
        std::fs::rename(&path, &real).unwrap();
        std::os::unix::fs::symlink(&real, &path).unwrap();
        assert_eq!(
            verify_authorization(dir.path(), &collection.admission_sha256, &collection.run_id),
            Err(AuthorizationError::Invalid)
        );
    }

    fn admit_class(
        dir: &Path,
        class: &str,
        decision: &serde_json::Value,
        hello_plan: fn(&[hello_nash::HelloFact]) -> Result<collector::Plan, String>,
    ) -> Result<Admitted, String> {
        let path = dir.join("review.json");
        let bytes = serde_json::to_vec(decision).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        admit(class, &path, &sha256_hex(&bytes), hello_plan)
    }

    fn stub_hello_plan(_: &[hello_nash::HelloFact]) -> Result<collector::Plan, String> {
        orchestrator_collection_plan(super::super::COLLECTION_REVISION)
    }

    fn chain(classes: &[&str]) -> serde_json::Value {
        json!(classes
            .iter()
            .enumerate()
            .map(|(i, class)| json!({"class": class, "archive_sha256": format!("{:x}", i + 1).repeat(64)}))
            .collect::<Vec<_>>())
    }

    #[test]
    fn mira_and_nash_are_independent_while_hello_needs_the_orchestrator_archive() {
        let dir = private_tempdir();
        let mira = mira::collection_plan().unwrap();
        let nash_plan = hello_nash::nash_from_rows(&hello_nash::load_nash().unwrap()).unwrap();
        for (class, plan) in [("mira", &mira), ("nash", &nash_plan)] {
            let decision = admission_for(plan);
            admit_class(dir.path(), class, &decision, stub_hello_plan)
                .unwrap_or_else(|e| panic!("{class} with [] must admit: {e}"));
            for stale in [
                chain(&["orchestrator"]),
                chain(&["orchestrator", "hello-spirit"]),
                chain(&["orchestrator", "hello-spirit", "mira"]),
            ] {
                let mut decision = admission_for(plan);
                decision["predecessors"] = stale;
                let refusal = admit_class(dir.path(), class, &decision, stub_hello_plan)
                    .err()
                    .unwrap();
                assert!(refusal.contains("predecessors"), "{class}: {refusal}");
            }
        }

        let mut hello = admission_for(
            &orchestrator_collection_plan(super::super::COLLECTION_REVISION).unwrap(),
        );
        hello["class"] = json!("hello-spirit");
        let refusal = admit_class(dir.path(), "hello-spirit", &hello, stub_hello_plan)
            .err()
            .unwrap();
        assert!(refusal.contains("predecessors"), "{refusal}");
        hello["predecessors"] = chain(&["orchestrator"]);
        admit_class(dir.path(), "hello-spirit", &hello, stub_hello_plan)
            .expect("Hello with [orchestrator] admits");
        hello["predecessors"] = chain(&["mira"]);
        let refusal = admit_class(dir.path(), "hello-spirit", &hello, stub_hello_plan)
            .err()
            .unwrap();
        assert!(refusal.contains("predecessors"), "{refusal}");
    }

    #[test]
    fn hello_audit_file_is_not_opened_before_the_grant_is_verified() {
        let dir = private_tempdir();
        let matrix = orchestrator_collection_plan(super::super::COLLECTION_REVISION).unwrap();
        // A Hello collection whose (empty) facts could never pass the audit check.
        let collection = Collection {
            class: "hello-spirit",
            plan: matrix,
            run_id: "local-test-control".into(),
            hello: Vec::new(),
            admission_sha256: "1".repeat(64),
        };
        let spy = Arc::new(Rejecting(AtomicUsize::new(0)));
        let result = collection.record(
            |_| {
                Ok(BTreeMap::from([(
                    "anthropic".into(),
                    spy.clone() as Arc<dyn Provider>,
                )]))
            },
            dir.path(),
            "a.json",
        );
        assert!(matches!(
            result,
            Err(CollectionError::Unauthorized(AuthorizationError::Missing))
        ));
        assert_eq!(spy.0.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn nash_v1_admission_replays_but_a_new_collection_is_refused_with_a_typed_reason() {
        use super::hello_nash::NashRevision;
        let dir = private_tempdir();
        let v1 = hello_nash::nash_from_rows(&hello_nash::load_nash_for(NashRevision::V1).unwrap())
            .unwrap();
        let v2 = hello_nash::nash_from_rows(&hello_nash::load_nash().unwrap()).unwrap();
        let write = |decision: &serde_json::Value| {
            let path = dir.path().join("nash-admission.json");
            let bytes = serde_json::to_vec(decision).unwrap();
            std::fs::write(&path, &bytes).unwrap();
            (path, sha256_hex(&bytes))
        };

        let (path, sha) = write(&admission_for(&v1));
        let replayed = admit_replay("nash", &path, &sha).expect("retained V1 admission replays");
        assert_eq!(replayed.plan.prompt_version, "phrasing-v1");
        assert_eq!(replayed.nash.len(), 12);
        let refusal = admit_collection("nash", &path, &sha)
            .err()
            .expect("historical");
        assert!(refusal.contains("historical replay-only"), "{refusal}");
        assert!(refusal.contains("nash-holdout-v4"), "{refusal}");

        let (path, sha) = write(&admission_for(&v2));
        assert_eq!(
            admit_collection("nash", &path, &sha)
                .expect("current")
                .plan
                .prompt_version,
            "phrasing-v2"
        );

        // A V2 prompt on the V1 packet, or the V2 template digest on the V1 prompt, is refused.
        let mut mixed = admission_for(&v2);
        mixed["corpus_sha256"] = json!(v1.corpus_sha256);
        let (path, sha) = write(&mixed);
        assert!(admit_collection("nash", &path, &sha).is_err());
        let mut wrong = admission_for(&v2);
        wrong["template_sha256"] = json!(v1.template_sha256);
        let (path, sha) = write(&wrong);
        assert!(admit_replay("nash", &path, &sha).is_err());
    }

    /// The frozen Hello packet was recorded under an id the live manifest has
    /// since replaced: trusted replay still derives its plan under the recorded
    /// identity, but a new collection of it is refused at admission and at
    /// recording, with no driver ever created.
    #[test]
    fn a_new_hello_collection_of_the_replaced_identity_packet_is_refused_before_any_driver() {
        let dir = private_tempdir();
        let facts = hello_nash::frozen_facts();
        let replay = hello_nash::hello_for_replay(&facts).expect("trusted replay derives a plan");
        let recorded: BTreeSet<_> = replay.jobs.iter().map(|job| job.model_id.clone()).collect();

        let mut decision = admission_for(&replay);
        decision["predecessors"] = chain(&["orchestrator"]);
        decision["hello"] = json!(facts
            .iter()
            .map(|fact| json!({
                "row_id": fact.row_id, "caller_id": fact.caller_id,
                "session_id": fact.session_id, "policy_version": fact.policy_version,
                "issued_provider": fact.issued_provider, "posture": fact.posture,
                "halt_tags": fact.halt_tags, "tl_path": fact.tl_path,
                "issuer_evidence": fact.issuer_evidence,
                "policy_evidence": fact.policy_evidence,
                "resolver_evidence": fact.resolver_evidence,
            }))
            .collect::<Vec<_>>());
        let path = dir.path().join("hello-admission.json");
        let bytes = serde_json::to_vec(&decision).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let sha = sha256_hex(&bytes);
        admit_replay("hello-spirit", &path, &sha).expect("a retained admission replays");
        let refusal = admit_collection("hello-spirit", &path, &sha)
            .err()
            .expect("a new collection of the historical packet");
        assert!(refusal.contains("historical replay-only"), "{refusal}");
        for model in &recorded {
            assert!(!refusal.contains(model.as_str()), "{refusal}");
        }

        // A collection built around it anyway reaches recording with a valid
        // grant and is refused before the driver factory runs.
        let collection = Collection {
            class: "hello-spirit",
            plan: replay,
            run_id: "local-test-control".into(),
            hello: facts,
            admission_sha256: "1".repeat(64),
        };
        authorize(dir.path(), &collection);
        let factories = AtomicUsize::new(0);
        let result = collection.record(
            |_| {
                factories.fetch_add(1, Ordering::SeqCst);
                Ok(BTreeMap::new())
            },
            dir.path(),
            "a.json",
        );
        match result {
            Err(CollectionError::Refused(message)) => {
                assert!(message.contains("historical replay-only"), "{message}");
            }
            other => panic!("{:?}", other.err()),
        }
        assert_eq!(factories.load(Ordering::SeqCst), 0, "a driver was created");
        let (grant, marker) = authorization_paths(dir.path(), &"1".repeat(64));
        assert!(grant.exists() && !marker.exists(), "the grant was spent");
    }
}
