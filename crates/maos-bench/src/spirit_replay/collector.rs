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
use std::path::{Path, PathBuf};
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

/// The only provider-failure detail that leaves the collector: a typed
/// category and, for a rejection, the HTTP status. Never the vendor's body,
/// request ids or any echoed request text.
fn failure_category(error: &maos_providers::ProviderError) -> String {
    use maos_providers::ProviderError;
    match error {
        ProviderError::Transport(_) => "transport failure".into(),
        ProviderError::ProviderRejected { status, .. } => {
            format!("provider rejected (HTTP {status})")
        }
        ProviderError::ModelPinRefused => "model pin refused".into(),
        ProviderError::Serde(_) => "response refused".into(),
        ProviderError::Unconfigured => "unconfigured".into(),
    }
}

/// The effective uid of this process (Linux: `/proc/self/status`).
pub(super) fn effective_uid() -> Result<u32, String> {
    let status = std::fs::read_to_string("/proc/self/status")
        .map_err(|e| format!("cannot determine the effective uid: {e}"))?;
    status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|ids| ids.split_whitespace().nth(1))
        .and_then(|euid| euid.parse().ok())
        .ok_or_else(|| "cannot determine the effective uid".to_string())
}

/// The approved private location for raw completions and receipt ids: an
/// existing directory with no group/other access, owned by the running user,
/// whose own path and ancestors contain no `.git` entry (never inside a
/// repository worktree) and are all owned by the user or root and not
/// group/other-writable (unless sticky), so nobody else can rename the
/// directory into a worktree. Returns the canonical path.
pub(super) fn private_dir(dir: &Path) -> Result<PathBuf, String> {
    let canonical = std::fs::canonicalize(dir)
        .ok()
        .filter(|p| p.is_dir())
        .ok_or_else(|| "private archive directory does not exist".to_string())?;
    check_location(&canonical)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let metadata =
            std::fs::metadata(&canonical).map_err(|e| format!("private archive directory: {e}"))?;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err("private archive directory must be owner-only (mode 0700)".into());
        }
        if metadata.uid() != effective_uid()? {
            return Err("private archive directory is not owned by the running user".into());
        }
    }
    #[cfg(not(unix))]
    return Err("private archive directory requires a unix host".into());
    Ok(canonical)
}

/// Whether `ancestor` holds a `.git` entry. Only `NotFound` means absent: an
/// error inspecting it is a refusal, never a pass.
fn git_entry(ancestor: &Path) -> Result<bool, String> {
    match ancestor.join(".git").symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!(
            "private archive directory: cannot inspect {}: {e}",
            ancestor.display()
        )),
    }
}

/// May a directory with this owner and mode rename its entries away (and so
/// move the archive directory) without being the user or root?
fn rename_authority_trusted(uid: u32, mode: u32, euid: u32) -> bool {
    (uid == euid || uid == 0) && (mode & 0o022 == 0 || mode & 0o1000 != 0)
}

/// Refuse a location inside a worktree or under an ancestor an untrusted
/// party could rename.
fn check_location(canonical: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    for ancestor in canonical.ancestors() {
        if git_entry(ancestor)? {
            return Err("private archive directory is inside a git worktree".into());
        }
    }
    let euid = effective_uid()?;
    for ancestor in canonical.ancestors() {
        let m = std::fs::metadata(ancestor)
            .map_err(|e| format!("private archive directory: {}: {e}", ancestor.display()))?;
        if !rename_authority_trusted(m.uid(), m.mode(), euid) {
            return Err(format!(
                "private archive directory ancestor {} has untrusted rename authority",
                ancestor.display()
            ));
        }
    }
    Ok(())
}

/// Open the vetted directory once; every later file operation goes through
/// this descriptor (`/proc/self/fd/N/<name>`), never the pathname again.
#[cfg(target_os = "linux")]
fn pin_dir(canonical: &Path) -> Result<std::fs::File, String> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    let fail = |e: std::io::Error| format!("private archive directory: {e}");
    let dir = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(canonical)
        .map_err(fail)?;
    let held = dir.metadata().map_err(fail)?;
    let named = std::fs::metadata(canonical).map_err(fail)?;
    if (held.dev(), held.ino()) != (named.dev(), named.ino())
        || held.uid() != effective_uid()?
        || held.permissions().mode() & 0o077 != 0
    {
        return Err("private archive directory changed while it was being opened".into());
    }
    Ok(dir)
}

#[cfg(not(target_os = "linux"))]
fn pin_dir(_: &Path) -> Result<std::fs::File, String> {
    Err("private archive directory requires a linux host".into())
}

/// Path of `name` inside the pinned directory.
fn at(dir: &std::fs::File, name: &std::ffi::OsStr) -> PathBuf {
    use std::os::fd::AsRawFd;
    PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd())).join(name)
}

/// The pinned directory is still the vetted one, still at its canonical,
/// worktree-free, trusted location (not renamed or unlinked since).
#[cfg(target_os = "linux")]
fn verify_pinned(dir: &std::fs::File, canonical: &Path) -> Result<(), String> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::MetadataExt;
    let moved = || "private archive directory moved while collecting".to_string();
    let resolved =
        std::fs::read_link(format!("/proc/self/fd/{}", dir.as_raw_fd())).map_err(|_| moved())?;
    if resolved != canonical {
        return Err(moved());
    }
    check_location(&resolved)?;
    let held = dir.metadata().map_err(|_| moved())?;
    let named = std::fs::metadata(&resolved).map_err(|_| moved())?;
    if (held.dev(), held.ino()) != (named.dev(), named.ino()) {
        return Err(moved());
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn verify_pinned(_: &std::fs::File, _: &Path) -> Result<(), String> {
    Err("private archive directory requires a linux host".into())
}

/// The archive bytes staged in an unnamed inode of the pinned directory
/// (`O_TMPFILE`): the raw completions and receipt ids have no name in any
/// directory while the pinned location is not yet revalidated, so no process
/// kill can leave a named partial inside a worktree. [`Partial::publish`], run
/// only after the caller revalidated the pinned directory, copies the bytes to
/// a `.partial` name, links it to its final name without clobbering, and
/// removes the `.partial`.
struct Partial<'a> {
    dir: &'a std::fs::File,
    file: std::fs::File,
}

impl<'a> Partial<'a> {
    fn create(dir: &'a std::fs::File) -> Result<Self, String> {
        use std::os::fd::AsRawFd;
        let file = tempfile::tempfile_in(format!("/proc/self/fd/{}", dir.as_raw_fd()))
            .map_err(|e| format!("output tempfile: {e}"))?;
        Ok(Self { dir, file })
    }

    fn publish(&mut self, base: &std::ffi::OsStr) -> Result<(), String> {
        use std::io::{Seek, SeekFrom};
        use std::os::unix::fs::OpenOptionsExt;
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let promote = |e: std::io::Error| format!("archive promote: {e}");
        self.file.seek(SeekFrom::Start(0)).map_err(promote)?;
        let mut named = std::ffi::OsString::from(".");
        named.push(base);
        named.push(format!(
            ".{}-{}.partial",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let mut staged = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(at(self.dir, &named))
            .map_err(promote)?;
        let result = std::io::copy(&mut self.file, &mut staged)
            .and_then(|_| staged.sync_all())
            .and_then(|()| std::fs::hard_link(at(self.dir, &named), at(self.dir, base)));
        let removed = std::fs::remove_file(at(self.dir, &named));
        result.map_err(promote)?;
        removed.map_err(promote)?;
        self.dir
            .sync_all()
            .map_err(|e| format!("archive directory sync: {e}"))
    }
}

/// Capture every cell of `plan` into a new archive at `output`; returns the
/// SHA-256 of the exact archive bytes.
///
/// All local validation (plan, run identity, requests, destination, private
/// tempfile) happens first. Only then is `factory` called, once, with the
/// distinct required provider ids to build credential-bearing drivers; every
/// required driver must be present before the first completion. `authorize`
/// runs once after the preflight and before the first completion. The
/// destination directory must be a private directory outside any git worktree
/// (see [`private_dir`]): the temporary and final files never leave it.
pub(super) fn capture(
    plan: Plan,
    output: &Path,
    run_id: &str,
    recorded_at: &str,
    factory: impl FnOnce(BTreeSet<&str>) -> Result<BTreeMap<String, Arc<dyn Provider>>, String>,
    authorize: impl FnOnce() -> Result<(), String>,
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
    let dir = private_dir(output.parent().unwrap_or_else(|| Path::new("")))?;
    let pinned = pin_dir(&dir)?;
    let output = dir.join(name);
    match std::fs::symlink_metadata(at(&pinned, name)) {
        Ok(_) => return Err(format!("output {} already exists", output.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("output {}: {e}", output.display())),
    }
    let mut tmp = Partial::create(&pinned)?;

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
                if matches!(e, maos_providers::ProviderError::ModelPinRefused) {
                    return format!(
                        "job {i} ({}/{}): recording preflight refused: model pin refused (nothing was called)",
                        j.row_id, j.provider_id
                    );
                }
                format!(
                    "job {i} ({}/{}/{}): recording preflight refused: {e} (nothing was called)",
                    j.row_id, j.provider_id, j.model_id
                )
            })?;
    }
    // The one-shot authorization is consumed after every local check and
    // before the first provider call; nothing after this point re-arms it.
    authorize()?;
    let mut responses: Vec<(InferenceResponse, String)> = Vec::with_capacity(plan.jobs.len());
    let mut receipts: HashSet<(&str, String)> = HashSet::new();
    let mut retained: u64 = 0;
    for (i, j) in plan.jobs.iter().enumerate() {
        let at = format!("job {i} ({}/{}/{})", j.row_id, j.provider_id, j.model_id);
        let driver = &drivers[&j.provider_id];
        let rec = driver.complete_recorded(&j.request).map_err(|e| {
            if matches!(e, maos_providers::ProviderError::ModelPinRefused) {
                return format!(
                    "job {i} ({}/{}): provider call failed: {}",
                    j.row_id,
                    j.provider_id,
                    failure_category(&e)
                );
            }
            format!("{at}: provider call failed: {}", failure_category(&e))
        })?;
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
        let mut w = std::io::BufWriter::new(&mut tmp.file);
        archive::write(&expected, run_id, recorded_at, &recorded, &mut w)?;
        w.flush().map_err(|e| format!("archive write: {e}"))?;
    }
    tmp.file
        .sync_all()
        .map_err(|e| format!("archive sync: {e}"))?;
    drop(recorded);
    drop(responses);
    let sha = archive::verify_written(&tmp.file, &expected)?;
    // The directory may have been renamed into a worktree while calls were in
    // flight: publish only if the pinned directory is still where it was vetted.
    verify_pinned(&pinned, &dir)?;
    tmp.publish(name)?;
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

    /// A fresh owner-only directory (the archive directory must be private).
    fn private_tempdir() -> tempfile::TempDir {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    /// The production `capture` with an always-granting authorization.
    fn capture(
        plan: Plan,
        output: &Path,
        run_id: &str,
        recorded_at: &str,
        factory: impl FnOnce(BTreeSet<&str>) -> Result<BTreeMap<String, Arc<dyn Provider>>, String>,
    ) -> Result<String, String> {
        super::capture(plan, output, run_id, recorded_at, factory, || Ok(()))
    }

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
        reject: Option<u16>,
        pin_refused_at: Option<bool>,
        /// Serve a thinking-only cap exhaustion: no text, `max_tokens`.
        capped: bool,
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
                reject: None,
                pin_refused_at: None,
                capped: false,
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
            if self.pin_refused_at == Some(true) {
                Err(ProviderError::ModelPinRefused)
            } else if self.preflight_fail {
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
            if self.pin_refused_at == Some(false) {
                return Err(ProviderError::ModelPinRefused);
            }
            if let Some(status) = self.reject {
                return Err(ProviderError::ProviderRejected {
                    status,
                    body: "req_ECHO_42 task text SECRET-TASK".into(),
                    retry_after_ms: None,
                });
            }
            let receipt_id = self
                .receipts
                .get(n)
                .cloned()
                .ok_or(ProviderError::Unconfigured)?;
            Ok(RecordedCompletion {
                response: InferenceResponse {
                    text: if self.capped {
                        String::new()
                    } else if self.text_len > 0 {
                        "x".repeat(self.text_len)
                    } else {
                        format!("answer {}", req.prompt)
                    },
                    stop_reason: if self.capped {
                        StopReason::MaxTokens
                    } else {
                        StopReason::StopSequence
                    },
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
        let dir = private_tempdir();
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
    fn model_pin_refusal_diagnostics_omit_the_pin_on_both_paths() {
        const PIN: &str = "secret-pin-model";
        for preflight in [true, false] {
            let dir = private_tempdir();
            let out = dir.path().join("archive.json");
            let mut a = Mock::new("pa", PIN, &["ra1"]);
            Arc::get_mut(&mut a).unwrap().pin_refused_at = Some(preflight);
            let authorized = std::cell::Cell::new(0usize);
            let err = super::capture(
                plan(vec![job("r1", "pa", PIN)]),
                &out,
                "run-1",
                AT,
                fac(drivers(&[("pa", &a)])),
                || {
                    authorized.set(authorized.get() + 1);
                    Ok(())
                },
            )
            .unwrap_err();
            assert!(!err.contains(PIN), "{err}");
            assert!(err.contains("job 0 (r1/pa)"), "{err}");
            assert!(err.contains("model pin refused"), "{err}");
            if preflight {
                assert_eq!((authorized.get(), a.calls()), (0, 0));
            } else {
                assert_eq!((authorized.get(), a.calls()), (1, 1));
            }
            assert!(dir_is_empty(dir.path()));
        }
    }

    #[test]
    fn over_limit_response_stops_before_later_calls() {
        let dir = private_tempdir();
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
        let dir = private_tempdir();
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
    fn empty_incomplete_cell_scores_wrong_not_fatal_when_collected() {
        let a = Mock::new("pa", "ma", &["ra1"]);
        let mut b = Mock::new("pb", "mb", &["rb1"]);
        Arc::get_mut(&mut b).unwrap().capped = true;
        let dir = private_tempdir();
        let out = dir.path().join("archive.json");
        let sha = capture(
            plan(two_jobs()),
            &out,
            "run-1",
            AT,
            fac(drivers(&[("pa", &a), ("pb", &b)])),
        )
        .expect("a capped empty completion is recorded, not a halted run");
        assert_eq!((a.calls(), b.calls()), (1, 1));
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
        let r = arch
            .port(1)
            .unwrap()
            .complete(jobs[1].request.clone())
            .unwrap();
        assert_eq!(
            (r.text.as_str(), r.stop_reason),
            ("", StopReason::MaxTokens)
        );
    }

    #[test]
    fn missing_driver_or_bad_plan_makes_zero_calls() {
        let a = Mock::new("pa", "ma", &["ra1"]);
        let dir = private_tempdir();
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
        let dir = private_tempdir();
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
        let dir = private_tempdir();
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
    fn provider_failure_leaks_only_cell_category_and_status() {
        let dir = private_tempdir();
        let out = dir.path().join("archive.json");
        let mut a = Mock::new("pa", "ma", &["ra1"]);
        Arc::get_mut(&mut a).unwrap().reject = Some(429);
        let b = Mock::new("pb", "mb", &["rb1"]);
        let err = capture(
            plan(two_jobs()),
            &out,
            "run-1",
            AT,
            fac(drivers(&[("pa", &a), ("pb", &b)])),
        )
        .unwrap_err();
        assert!(err.contains("r1/pa/ma") && err.contains("429"), "{err}");
        assert!(!err.contains("ECHO") && !err.contains("SECRET"), "{err}");
        assert!(dir_is_empty(dir.path()));
    }

    #[test]
    fn archive_directory_must_be_private_and_outside_any_worktree() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        let inside = repo.join("nested");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(&inside).unwrap();
        let open = root.path().join("open");
        std::fs::create_dir(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
        for dir in [&inside, &repo] {
            // Owner-only, so only the worktree rule can refuse them.
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let invoked = AtomicUsize::new(0);
        let count = |_: BTreeSet<&str>| -> Result<BTreeMap<String, Arc<dyn Provider>>, String> {
            invoked.fetch_add(1, Ordering::SeqCst);
            Err("factory must not run".into())
        };
        for (dir, reason) in [
            (&inside, "git worktree"),
            (&repo, "git worktree"),
            (&open, "owner-only"),
        ] {
            let err =
                capture(plan(two_jobs()), &dir.join("a.json"), "run-1", AT, count).unwrap_err();
            assert!(err.contains(reason), "{err}");
            assert!(
                std::fs::read_dir(dir)
                    .unwrap()
                    .all(|e| matches!(e.unwrap().file_name().to_str(), Some(".git" | "nested"))),
                "nothing is written to a refused directory"
            );
        }
        assert_eq!(invoked.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn authorization_is_consumed_after_preflight_and_before_the_first_call() {
        let dir = private_tempdir();
        let out = dir.path().join("archive.json");
        let a = Mock::new("pa", "ma", &["ra1"]);
        let mut b = Mock::new("pb", "mb", &["rb1"]);
        Arc::get_mut(&mut b).unwrap().preflight_fail = true;
        let consumed = AtomicUsize::new(0);
        let grant = || {
            consumed.fetch_add(1, Ordering::SeqCst);
            Ok(())
        };
        // A refused preflight (nothing called) does not spend the authorization.
        assert!(super::capture(
            plan(two_jobs()),
            &out,
            "run-1",
            AT,
            fac(drivers(&[("pa", &a), ("pb", &b)])),
            grant
        )
        .is_err());
        assert_eq!(consumed.load(Ordering::SeqCst), 0);

        // The authorization runs before any completion, and its refusal stops the run.
        let (a, b) = (
            Mock::new("pa", "ma", &["ra1"]),
            Mock::new("pb", "mb", &["rb1"]),
        );
        let err = super::capture(
            plan(two_jobs()),
            &out,
            "run-1",
            AT,
            fac(drivers(&[("pa", &a), ("pb", &b)])),
            || {
                assert_eq!(a.calls() + b.calls(), 0, "consumed before the first call");
                Err("authorization already consumed".into())
            },
        )
        .unwrap_err();
        assert!(err.contains("consumed"), "{err}");
        assert_eq!((a.calls(), b.calls()), (0, 0));
        assert!(dir_is_empty(dir.path()));
    }

    #[test]
    fn rename_authority_needs_user_or_root_and_no_open_write_without_sticky() {
        assert!(rename_authority_trusted(1000, 0o755, 1000));
        assert!(rename_authority_trusted(0, 0o755, 1000));
        assert!(rename_authority_trusted(0, 0o1777, 1000));
        assert!(
            !rename_authority_trusted(1001, 0o755, 1000),
            "foreign owner"
        );
        assert!(
            !rename_authority_trusted(1000, 0o775, 1000),
            "group-writable"
        );
        assert!(
            !rename_authority_trusted(1000, 0o757, 1000),
            "other-writable"
        );
        assert!(
            !rename_authority_trusted(0, 0o777, 1000),
            "open, not sticky"
        );
    }

    #[test]
    fn an_unreadable_git_probe_is_a_refusal_not_absence() {
        use std::os::unix::fs::PermissionsExt;
        if effective_uid().unwrap() == 0 {
            return; // root reads through mode 000
        }
        let root = tempfile::tempdir().unwrap();
        let sealed = root.path().join("sealed");
        std::fs::create_dir(&sealed).unwrap();
        std::fs::set_permissions(&sealed, std::fs::Permissions::from_mode(0)).unwrap();
        let probe = git_entry(&sealed);
        std::fs::set_permissions(&sealed, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(probe.is_err(), "{probe:?}");
        assert!(matches!(git_entry(&sealed), Ok(false)));
    }

    #[test]
    fn directory_renamed_into_a_worktree_during_calls_publishes_nothing() {
        let root = private_tempdir();
        let arch = root.path().join("arch");
        let repo = root.path().join("repo");
        std::fs::create_dir(&arch).unwrap();
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&arch, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::fs::set_permissions(&repo, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let (a, b) = (
            Mock::new("pa", "ma", &["ra1"]),
            Mock::new("pb", "mb", &["rb1"]),
        );
        let err = super::capture(
            plan(two_jobs()),
            &arch.join("archive.json"),
            "run-1",
            AT,
            fac(drivers(&[("pa", &a), ("pb", &b)])),
            || {
                std::fs::rename(&arch, repo.join("arch")).unwrap();
                Ok(())
            },
        )
        .unwrap_err();
        assert!(err.contains("moved"), "{err}");
        assert!(dir_is_empty(&repo.join("arch")), "no partial or final file");
    }

    /// A provider that lists a directory on every recorded call, then delegates.
    struct Spy {
        inner: Arc<Mock>,
        watch: PathBuf,
        seen: Mutex<Vec<Vec<String>>>,
    }

    impl Provider for Spy {
        fn complete(&self, r: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
            self.inner.complete(r)
        }
        fn check_recording(&self, r: &InferenceRequest) -> Result<(), ProviderError> {
            self.inner.check_recording(r)
        }
        fn complete_recorded(
            &self,
            r: &InferenceRequest,
        ) -> Result<RecordedCompletion, ProviderError> {
            let names = std::fs::read_dir(&self.watch)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            self.seen.lock().unwrap().push(names);
            self.inner.complete_recorded(r)
        }
    }

    /// Review (29.5 fix round): nothing named is staged before the pinned
    /// directory is revalidated. After the directory is moved into a worktree
    /// (a kill at any later point leaves what is there), the repository-side
    /// location holds no entry at each provider call, and none at the end.
    #[test]
    fn no_named_partial_exists_in_a_directory_moved_into_a_worktree() {
        let root = private_tempdir();
        let arch = root.path().join("arch");
        let repo = root.path().join("repo");
        std::fs::create_dir(&arch).unwrap();
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&arch, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::fs::set_permissions(&repo, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let spy = |inner: Arc<Mock>| {
            Arc::new(Spy {
                inner,
                watch: repo.join("arch"),
                seen: Mutex::new(Vec::new()),
            })
        };
        let (a, b) = (
            spy(Mock::new("pa", "ma", &["ra1"])),
            spy(Mock::new("pb", "mb", &["rb1"])),
        );
        let map: BTreeMap<String, Arc<dyn Provider>> = [
            ("pa".to_string(), Arc::clone(&a) as Arc<dyn Provider>),
            ("pb".to_string(), Arc::clone(&b) as Arc<dyn Provider>),
        ]
        .into();
        let err = super::capture(
            plan(two_jobs()),
            &arch.join("archive.json"),
            "run-1",
            AT,
            fac(map),
            || {
                std::fs::rename(&arch, repo.join("arch")).unwrap();
                Ok(())
            },
        )
        .unwrap_err();
        assert!(err.contains("moved"), "{err}");
        for s in [&a, &b] {
            let seen = s.seen.lock().unwrap();
            assert_eq!(seen.len(), 1);
            assert!(seen[0].is_empty(), "named entry in the worktree: {seen:?}");
        }
        assert!(dir_is_empty(&repo.join("arch")));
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
