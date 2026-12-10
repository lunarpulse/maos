//! Story 28.4 — local live-record collector.
//!
//! Executes one recorded provider call per planned row × pin cell, in plan
//! order, and writes the result in the exact `archive` schema. It never scores,
//! retries, falls back, or overwrites. All validation that can run without
//! inference (plan, route, pins, drivers, output location) runs first; the
//! finished bytes are re-read through the strict archive reader before an
//! atomic non-clobbering promotion, so a failed run leaves no final archive.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse,
};
use maos_providers::Provider;

use super::archive::{self, Cell, Expected, Recorded};

/// One planned cell: the real rendered request and its exact pin.
pub(super) struct Job {
    pub row_id: String,
    pub family: String,
    pub provider_id: String,
    pub model_id: String,
    pub request: InferenceRequest,
}

/// The frozen identity and ordered cell list to capture.
pub(super) struct Plan {
    pub class: &'static str,
    pub corpus_version: &'static str,
    pub corpus_sha256: &'static str,
    pub label_version: &'static str,
    pub prompt_version: &'static str,
    pub template_sha256: &'static str,
    pub jobs: Vec<Job>,
}

/// Port that records the request it is handed and never produces a response.
#[derive(Default)]
struct CapturePort(Mutex<Vec<InferenceRequest>>);

impl InferencePort for CapturePort {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        if let Ok(mut v) = self.0.lock() {
            v.push(req);
        }
        Err(InferenceError::Unconfigured)
    }
}

/// Run `run` against a port that captures the production-rendered request and
/// returns no response, then return exactly that one request. No network is
/// touched; zero or several requests are refused.
pub(super) fn prepare<T>(
    run: impl FnOnce(Arc<dyn InferencePort + Send + Sync>) -> T,
) -> Result<InferenceRequest, String> {
    let port = Arc::new(CapturePort::default());
    let _ = run(port.clone());
    let mut seen = port
        .0
        .lock()
        .map_err(|_| "capture port poisoned".to_string())?;
    if seen.len() != 1 {
        return Err(format!(
            "expected exactly one rendered request, captured {}",
            seen.len()
        ));
    }
    Ok(seen.remove(0))
}

/// Validate one job's request against its pin before any inference.
fn check_job(i: usize, j: &Job) -> Result<(), String> {
    let at = format!("job {i} ({}/{}/{})", j.row_id, j.provider_id, j.model_id);
    let r = &j.request;
    if r.prompt.is_empty() {
        return Err(format!("{at}: rendered prompt is empty"));
    }
    if r.provider_id.as_deref() != Some(j.provider_id.as_str()) {
        return Err(format!("{at}: request provider is not the exact pin"));
    }
    if r.options.model_id.as_deref() != Some(j.model_id.as_str()) {
        return Err(format!("{at}: request model is not the exact pin"));
    }
    if !r.fallback_provider_ids.is_empty() {
        return Err(format!("{at}: fallback providers are not allowed"));
    }
    if r.options.max_tokens == 0 {
        return Err(format!("{at}: max_tokens must be nonzero"));
    }
    if r.options.temperature.is_some_and(|t| !t.is_finite()) {
        return Err(format!("{at}: temperature must be finite"));
    }
    Ok(())
}

/// Capture every cell of `plan` into a new archive at `output`; returns the
/// SHA-256 of the exact archive bytes.
///
/// All local validation (plan, run identity, requests, destination, private
/// tempfile) happens first. Only then is `factory` called, once, with the
/// distinct required provider ids to build credential-bearing drivers; every
/// required driver must be present before the first completion.
pub(super) fn capture(
    plan: Plan,
    output: &Path,
    run_id: &str,
    recorded_at: &str,
    factory: impl FnOnce(BTreeSet<&str>) -> Result<BTreeMap<String, Arc<dyn Provider>>, String>,
) -> Result<String, String> {
    let cells: Vec<Cell<'_>> = plan
        .jobs
        .iter()
        .map(|j| Cell {
            row_id: &j.row_id,
            family: &j.family,
            provider_id: &j.provider_id,
            model_id: &j.model_id,
        })
        .collect();
    let expected = Expected {
        class: plan.class,
        corpus_version: plan.corpus_version,
        corpus_sha256: plan.corpus_sha256,
        label_version: plan.label_version,
        prompt_version: plan.prompt_version,
        template_sha256: plan.template_sha256,
        cells: &cells,
    };
    archive::validate_expected(&expected)?;
    archive::validate_run(run_id, recorded_at)?;
    for (i, j) in plan.jobs.iter().enumerate() {
        check_job(i, j)?;
    }

    let name = output
        .file_name()
        .ok_or_else(|| "output path has no file name".to_string())?;
    let dir = match output.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    if !dir.is_dir() {
        return Err(format!("output directory {} does not exist", dir.display()));
    }
    match std::fs::symlink_metadata(output) {
        Ok(_) => return Err(format!("output {} already exists", output.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("output {}: {e}", output.display())),
    }
    let mut tmp = tempfile::Builder::new()
        .prefix(&format!(".{}.", name.to_string_lossy()))
        .suffix(".partial")
        .tempfile_in(dir)
        .map_err(|e| format!("output tempfile: {e}"))?;

    let required: BTreeSet<&str> = plan.jobs.iter().map(|j| j.provider_id.as_str()).collect();
    let drivers = factory(required)?;
    // Provider-side recording preflight for every job before the first call.
    for (i, j) in plan.jobs.iter().enumerate() {
        drivers
            .get(j.provider_id.as_str())
            .ok_or_else(|| {
                format!(
                    "no driver for provider {} (nothing was called)",
                    j.provider_id
                )
            })?
            .check_recording(&j.request)
            .map_err(|e| {
                format!(
                    "job {i} ({}/{}/{}): recording preflight refused: {e} (nothing was called)",
                    j.row_id, j.provider_id, j.model_id
                )
            })?;
    }
    let mut responses: Vec<(InferenceResponse, String)> = Vec::with_capacity(plan.jobs.len());
    let mut receipts: HashSet<(&str, String)> = HashSet::new();
    let mut retained: u64 = 0;
    for (i, j) in plan.jobs.iter().enumerate() {
        let at = format!("job {i} ({}/{}/{})", j.row_id, j.provider_id, j.model_id);
        let driver = &drivers[&j.provider_id];
        let rec = driver
            .complete_recorded(&j.request)
            .map_err(|e| format!("{at}: provider call failed: {e}"))?;
        retained = retained.saturating_add(archive::retained_len(&rec.response, &rec.receipt_id));
        if retained > archive::MAX_ARCHIVE_BYTES {
            return Err(format!(
                "{at}: recorded responses exceed {} bytes",
                archive::MAX_ARCHIVE_BYTES
            ));
        }
        let a = &rec.response.provider_attribution;
        if a.provider_id != j.provider_id || a.model_id.as_deref() != Some(j.model_id.as_str()) {
            return Err(format!("{at}: served provider/model is not the exact pin"));
        }
        archive::validate_served(&a.endpoint_url, &rec.receipt_id)
            .map_err(|e| format!("{at}: {e}"))?;
        if !receipts.insert((j.provider_id.as_str(), rec.receipt_id.clone())) {
            return Err(format!("{at}: duplicate receipt id for this provider"));
        }
        responses.push((rec.response, rec.receipt_id));
    }

    let recorded: Vec<Recorded<'_>> = plan
        .jobs
        .iter()
        .zip(&responses)
        .map(|(j, (response, receipt_id))| Recorded {
            request: &j.request,
            response,
            receipt_id,
        })
        .collect();
    {
        let mut w = std::io::BufWriter::new(tmp.as_file_mut());
        archive::write(&expected, run_id, recorded_at, &recorded, &mut w)?;
        w.flush().map_err(|e| format!("archive write: {e}"))?;
    }
    tmp.as_file()
        .sync_all()
        .map_err(|e| format!("archive sync: {e}"))?;
    drop(recorded);
    drop(responses);
    let sha = archive::verify_written(tmp.as_file(), &expected)?;
    tmp.persist_noclobber(output)
        .map_err(|e| format!("archive promote: {}", e.error))?;
    Ok(sha)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use maos_domain::invariants::i1::{CapabilityToken, TokenId};
    use maos_domain::ports::inference::{
        InferenceOptions, ProviderAttribution, StopReason, TokenUsage,
    };
    use maos_eval::onboarding_gate_corpus::sha256_hex;
    use maos_providers::provider::{ProviderError, RecordedCompletion};

    use super::*;

    const CORPUS: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const TEMPLATE: &str = "2222222222222222222222222222222222222222222222222222222222222222";
    const AT: &str = "2026-12-01T10:20:30Z";

    struct Mock {
        provider: String,
        model: String,
        endpoint: String,
        receipts: Vec<String>,
        calls: AtomicUsize,
        preflight_fail: bool,
        text_len: usize,
    }

    impl Mock {
        fn new(provider: &str, model: &str, receipts: &[&str]) -> Arc<Self> {
            Arc::new(Self {
                provider: provider.into(),
                model: model.into(),
                endpoint: "https://api.example.test/v1".into(),
                receipts: receipts.iter().map(|s| s.to_string()).collect(),
                calls: AtomicUsize::new(0),
                preflight_fail: false,
                text_len: 0,
            })
        }
        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl Provider for Mock {
        fn complete(&self, _: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(ProviderError::Unconfigured)
        }
        fn check_recording(&self, _: &InferenceRequest) -> Result<(), ProviderError> {
            if self.preflight_fail {
                Err(ProviderError::Unconfigured)
            } else {
                Ok(())
            }
        }
        fn complete_recorded(
            &self,
            req: &InferenceRequest,
        ) -> Result<RecordedCompletion, ProviderError> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst);
            let receipt_id = self
                .receipts
                .get(n)
                .cloned()
                .ok_or(ProviderError::Unconfigured)?;
            Ok(RecordedCompletion {
                response: InferenceResponse {
                    text: if self.text_len > 0 {
                        "x".repeat(self.text_len)
                    } else {
                        format!("answer {}", req.prompt)
                    },
                    stop_reason: StopReason::StopSequence,
                    usage: TokenUsage {
                        input_tokens: 7,
                        output_tokens: 3,
                    },
                    provider_attribution: ProviderAttribution {
                        provider_id: self.provider.clone(),
                        endpoint_url: self.endpoint.clone(),
                        model_id: Some(self.model.clone()),
                    },
                },
                receipt_id,
            })
        }
    }

    #[test]
    fn preflight_rejection_at_later_job_precedes_every_call() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("archive.json");
        let a = Mock::new("pa", "ma", &["ra1"]);
        let mut b = Mock::new("pb", "mb", &["rb1"]);
        Arc::get_mut(&mut b).unwrap().preflight_fail = true;
        let err = capture(
            plan(two_jobs()),
            &out,
            "run-1",
            AT,
            fac(drivers(&[("pa", &a), ("pb", &b)])),
        )
        .unwrap_err();
        assert!(err.contains("preflight"), "{err}");
        assert_eq!((a.calls(), b.calls()), (0, 0));
        assert!(dir_is_empty(dir.path()));
    }

    #[test]
    fn over_limit_response_stops_before_later_calls() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("archive.json");
        let mut a = Mock::new("pa", "ma", &["ra1"]);
        Arc::get_mut(&mut a).unwrap().text_len = archive::MAX_ARCHIVE_BYTES as usize + 1;
        let b = Mock::new("pb", "mb", &["rb1"]);
        let err = capture(
            plan(two_jobs()),
            &out,
            "run-1",
            AT,
            fac(drivers(&[("pa", &a), ("pb", &b)])),
        )
        .unwrap_err();
        assert!(err.contains("exceed"), "{err}");
        assert_eq!((a.calls(), b.calls()), (1, 0));
        assert!(dir_is_empty(dir.path()));
    }

    fn job(row: &str, provider: &str, model: &str) -> Job {
        Job {
            row_id: row.into(),
            family: "fa".into(),
            provider_id: provider.into(),
            model_id: model.into(),
            request: InferenceRequest::new(
                1,
                CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
                format!("prompt {row} {model}"),
                InferenceOptions {
                    max_tokens: 64,
                    temperature: Some(0.0),
                    model_id: Some(model.into()),
                },
                Some(provider.into()),
                Vec::new(),
            ),
        }
    }

    fn plan(jobs: Vec<Job>) -> Plan {
        Plan {
            class: "orchestrator",
            corpus_version: "c1",
            corpus_sha256: CORPUS,
            label_version: "l1",
            prompt_version: "p1",
            template_sha256: TEMPLATE,
            jobs,
        }
    }

    fn fac(
        m: BTreeMap<String, Arc<dyn Provider>>,
    ) -> impl FnOnce(BTreeSet<&str>) -> Result<BTreeMap<String, Arc<dyn Provider>>, String> {
        move |_| Ok(m)
    }

    fn drivers(ms: &[(&str, &Arc<Mock>)]) -> BTreeMap<String, Arc<dyn Provider>> {
        ms.iter()
            .map(|(k, m)| (k.to_string(), Arc::clone(*m) as Arc<dyn Provider>))
            .collect()
    }

    fn two_jobs() -> Vec<Job> {
        vec![job("r1", "pa", "ma"), job("r1", "pb", "mb")]
    }

    fn dir_is_empty(d: &Path) -> bool {
        std::fs::read_dir(d).unwrap().next().is_none()
    }

    #[test]
    fn positive_capture_reads_back_through_archive() {
        let (a, b) = (
            Mock::new("pa", "ma", &["ra1"]),
            Mock::new("pb", "mb", &["rb1"]),
        );
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("archive.json");
        let sha = capture(
            plan(two_jobs()),
            &out,
            "run-1",
            AT,
            fac(drivers(&[("pa", &a), ("pb", &b)])),
        )
        .unwrap();
        assert_eq!((a.calls(), b.calls()), (1, 1));
        assert_eq!(sha, sha256_hex(&std::fs::read(&out).unwrap()));
        let jobs = two_jobs();
        let cells: Vec<Cell<'_>> = jobs
            .iter()
            .map(|j| Cell {
                row_id: &j.row_id,
                family: &j.family,
                provider_id: &j.provider_id,
                model_id: &j.model_id,
            })
            .collect();
        let expected = Expected {
            class: "orchestrator",
            corpus_version: "c1",
            corpus_sha256: CORPUS,
            label_version: "l1",
            prompt_version: "p1",
            template_sha256: TEMPLATE,
            cells: &cells,
        };
        let arch = archive::read(&out, &expected, &sha).unwrap();
        assert_eq!(
            (arch.len(), arch.run_id(), arch.recorded_at()),
            (2, "run-1", AT)
        );
        let r = arch
            .port(1)
            .unwrap()
            .complete(jobs[1].request.clone())
            .unwrap();
        assert_eq!(r.text, "answer prompt r1 mb");

        // Existing target is never overwritten and nothing is called.
        let before = std::fs::read(&out).unwrap();
        let err = capture(
            plan(two_jobs()),
            &out,
            "run-2",
            AT,
            fac(drivers(&[("pa", &a), ("pb", &b)])),
        )
        .unwrap_err();
        assert!(err.contains("already exists"), "{err}");
        assert_eq!((a.calls(), b.calls()), (1, 1));
        assert_eq!(std::fs::read(&out).unwrap(), before);
    }

    #[test]
    fn missing_driver_or_bad_plan_makes_zero_calls() {
        let a = Mock::new("pa", "ma", &["ra1"]);
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("archive.json");
        let err = capture(
            plan(two_jobs()),
            &out,
            "run-1",
            AT,
            fac(drivers(&[("pa", &a)])),
        )
        .unwrap_err();
        assert!(err.contains("no driver"), "{err}");

        let mut fallback = two_jobs();
        fallback[1].request.fallback_provider_ids = vec!["pa".into()];
        let mut wrong_model = two_jobs();
        wrong_model[1].model_id = "other".into();
        let mut nan = two_jobs();
        nan[1].request.options.temperature = Some(f32::NAN);
        for jobs in [
            fallback,
            wrong_model,
            nan,
            vec![job("r1", "pa", "ma"), job("r1", "pa", "ma")],
        ] {
            let b = Mock::new("pb", "mb", &["rb1"]);
            let ds = drivers(&[("pa", &a), ("pb", &b)]);
            assert!(capture(plan(jobs), &out, "run-1", AT, fac(ds)).is_err());
            assert_eq!(b.calls(), 0);
        }
        assert!(capture(
            plan(two_jobs()),
            &out,
            "fixture-run",
            AT,
            fac(drivers(&[
                ("pa", &a),
                ("pb", &Mock::new("pb", "mb", &["x"]))
            ]))
        )
        .is_err());
        assert_eq!(a.calls(), 0);
        assert!(dir_is_empty(dir.path()));
    }

    #[test]
    fn factory_runs_only_after_local_validation_with_distinct_providers() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("archive.json");
        let invoked = AtomicUsize::new(0);
        let count = |_: BTreeSet<&str>| -> Result<BTreeMap<String, Arc<dyn Provider>>, String> {
            invoked.fetch_add(1, Ordering::SeqCst);
            Err("factory must not run".into())
        };
        // Malformed run, malformed job, missing directory, existing target.
        assert!(capture(plan(two_jobs()), &out, "fixture-run", AT, count).is_err());
        let mut bad = two_jobs();
        bad[0].request.options.max_tokens = 0;
        assert!(capture(plan(bad), &out, "run-1", AT, count).is_err());
        assert!(capture(plan(two_jobs()), &out, "run-1", "bad-time", count).is_err());
        let nodir = dir.path().join("missing").join("archive.json");
        assert!(capture(plan(two_jobs()), &nodir, "run-1", AT, count).is_err());
        std::fs::write(&out, b"x").unwrap();
        assert!(capture(plan(two_jobs()), &out, "run-1", AT, count).is_err());
        assert_eq!(invoked.load(Ordering::SeqCst), 0);
        std::fs::remove_file(&out).unwrap();

        // Valid: factory called once with the distinct provider set; its
        // error is returned and leaves nothing behind.
        let seen = Mutex::new(Vec::new());
        let jobs = vec![job("r1", "pa", "ma"), job("r2", "pa", "ma")];
        let err = capture(plan(jobs), &out, "run-1", AT, |req| {
            seen.lock()
                .unwrap()
                .push(req.into_iter().map(String::from).collect::<Vec<_>>());
            Err("no credentials".into())
        })
        .unwrap_err();
        assert_eq!(err, "no credentials");
        assert_eq!(*seen.lock().unwrap(), vec![vec!["pa".to_string()]]);
        assert!(dir_is_empty(dir.path()));
    }

    #[test]
    fn mid_run_failures_leave_no_output() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("archive.json");
        let cases: [(&str, Arc<Mock>); 4] = [
            ("missing receipt", Mock::new("pb", "mb", &[""])),
            ("exhausted", Mock::new("pb", "mb", &[])),
            ("false attribution", Mock::new("other", "mb", &["rb1"])),
            ("duplicate receipt", Mock::new("pb", "mb", &["ra1"])),
        ];
        for (label, b) in cases {
            // Duplicate case: both jobs on provider pa share a receipt.
            let a = Mock::new("pa", "ma", &["ra1", "ra1"]);
            let jobs = if label == "duplicate receipt" {
                vec![job("r1", "pa", "ma"), job("r2", "pa", "ma")]
            } else {
                two_jobs()
            };
            let ds = drivers(&[("pa", &a), ("pb", &b)]);
            assert!(
                capture(plan(jobs), &out, "run-1", AT, fac(ds)).is_err(),
                "{label}"
            );
            assert!(dir_is_empty(dir.path()), "{label}");
        }
        let b = Mock::new("pb", "mb", &["rb1"]);
        let mut insecure = Mock::new("pa", "ma", &["ra1"]);
        Arc::get_mut(&mut insecure).unwrap().endpoint = "ftp://nope".into();
        assert!(capture(
            plan(two_jobs()),
            &out,
            "run-1",
            AT,
            fac(drivers(&[("pa", &insecure), ("pb", &b)]))
        )
        .is_err());
        assert_eq!(b.calls(), 0);
        assert!(dir_is_empty(dir.path()));
    }

    #[test]
    fn prepare_captures_exactly_one_request_without_success() {
        let jobs = two_jobs();
        let req = jobs[0].request.clone();
        let got = prepare(|port| {
            assert!(port.complete(req.clone()).is_err());
        })
        .unwrap();
        assert_eq!(got, req);
        assert!(prepare(|_| ()).is_err());
        assert!(prepare(|port| {
            let _ = port.complete(req.clone());
            let _ = port.complete(req.clone());
        })
        .is_err());
    }
}
