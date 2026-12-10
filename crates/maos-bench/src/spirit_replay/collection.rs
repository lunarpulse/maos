//! Operator-authorized collection. Admission bytes are separate from the
//! resulting archive; neither a corpus hash nor a provider reply admits a row.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;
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
    plan: collector::Plan,
    run_id: String,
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
    let admitted = admit(
        class,
        admission_path,
        trusted_admission_sha256,
        hello_nash::hello,
    )?;
    Ok(Collection {
        plan: admitted.plan,
        run_id: admitted.run_id,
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
    if approved.predecessors.len() != stage
        || approved
            .predecessors
            .iter()
            .zip(ORDER)
            .any(|(receipt, expected)| {
                receipt.class != expected
                    || !digest(&receipt.archive_sha256)
                    || !seen.insert(&receipt.archive_sha256)
            })
    {
        return Err("admission must attest each preceding 28.4 stage in order with distinct archive digests".into());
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
            nash = hello_nash::load_nash()?;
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
    pub fn record(
        self,
        factory: impl FnOnce(BTreeSet<&str>) -> Result<BTreeMap<String, Arc<dyn Provider>>, String>,
        output: &Path,
    ) -> Result<CollectionReceipt, String> {
        use time::format_description::well_known::Rfc3339;
        let recorded_at = time::OffsetDateTime::now_utc()
            .replace_nanosecond(0)
            .map_err(|e| format!("collection timestamp: {e}"))?
            .format(&Rfc3339)
            .map_err(|e| format!("collection timestamp: {e}"))?;
        let class = self.plan.class;
        let cells = self.plan.jobs.len();
        let archive_sha256 =
            collector::capture(self.plan, output, &self.run_id, &recorded_at, factory)?;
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

    /// Collect through synthetic providers, returning the archive path and digest.
    fn collect(
        dir: &Path,
        revision: orchestrator::AmbiguityPromptRevision,
    ) -> (std::path::PathBuf, String) {
        let out = dir.join("captured.json");
        let matrix = orchestrator_collection_plan(revision).unwrap();
        assert_eq!(matrix.prompt_version, revision.version());
        let capture = admit_value(dir, &admission_for(&matrix)).unwrap();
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
                &out,
            )
            .unwrap();
        assert_eq!(a.1.load(Ordering::SeqCst), 24);
        assert_eq!(o.1.load(Ordering::SeqCst), 24);
        (out, receipt.archive_sha256)
    }

    #[test]
    fn admitted_orchestrator_collection_round_trips_through_production_replay() {
        for revision in super::super::PROMPT_REVISIONS {
            let dir = tempfile::tempdir().unwrap();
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

    #[test]
    fn mismatched_prompt_version_and_digest_are_refused_before_collection_and_replay() {
        use orchestrator::AmbiguityPromptRevision::{V1, V2};
        let v1 = orchestrator_collection_plan(V1).unwrap();
        let v2 = orchestrator_collection_plan(V2).unwrap();
        assert_ne!(v1.template_sha256, v2.template_sha256);

        // Admission: mixed, unknown, and drifted pairs never reach a plan.
        let dir = tempfile::tempdir().unwrap();
        let zeros = "0".repeat(64);
        for (version, digest) in [
            (v2.prompt_version, v1.template_sha256),
            (v1.prompt_version, v2.template_sha256),
            ("orchestrator-ambiguity/v3", v2.template_sha256),
            (v2.prompt_version, zeros.as_str()),
        ] {
            let mut decision = admission_for(&v2);
            decision["prompt_version"] = json!(version);
            decision["template_sha256"] = json!(digest);
            assert!(
                admit_value(dir.path(), &decision).is_err(),
                "{version} {digest}"
            );
        }

        // Replay: an otherwise valid archive relabelled to the other revision,
        // with its digest recomputed but its request hashes untouched, cannot score.
        for (recorded, relabel) in [(V1, &v2), (V2, &v1)] {
            let dir = tempfile::tempdir().unwrap();
            let (out, _) = collect(dir.path(), recorded);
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
                    "orchestrator-ambiguity/v3",
                    relabel.template_sha256.to_owned(),
                ),
                (
                    relabel.prompt_version,
                    if recorded == V1 {
                        v1.template_sha256
                    } else {
                        v2.template_sha256
                    }
                    .to_owned(),
                ),
            ] {
                assert!(rewrite(&mut archive, version, &digest).is_err());
            }
        }
    }
}
