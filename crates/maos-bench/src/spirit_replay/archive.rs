//! Story 28.4 — exact, no-network live-record archive intake.
//!
//! The archive is a single strict JSON document (`maos.spirit-replay-archive.v1`)
//! recorded from a live run. It is trusted only when its bytes hash to an
//! operator-supplied SHA-256 (`trusted_receipt_sha256`) that the archive itself
//! never supplies. Every recorded cell is bound to the actual rendered request
//! bytes (SHA-256 + length), the options, and the exact route (no fallback); a
//! completion is served only after the actual `InferenceRequest` matches.
//!
//! Schema (every object denies unknown fields):
//!
//! ```text
//! { "schema": "maos.spirit-replay-archive.v1",
//!   "provenance": "live-record",
//!   "recorded_at": "YYYY-MM-DDTHH:MM:SSZ", "run_id": "...",
//!   "class": "...", "corpus_version": "...", "corpus_sha256": "<64 hex>",
//!   "label_version": "...", "prompt_version": "...", "template_sha256": "<64 hex>",
//!   "cells": [ {
//!     "row_id": "...", "family": "...", "provider_id": "...", "model_id": "...",
//!     "repeat": 1,
//!     "request": { "sha256": "<64 hex>", "len": N, "max_tokens": N,
//!                  "temperature": null|F, "provider_id": "...",
//!                  "model_id": "...", "fallback_provider_ids": [] },
//!     "served": { "provider_id": "...", "model_id": "...",
//!                 "endpoint_url": "...", "receipt_id": "..." },
//!     "completion": { "text": "...", "stop_reason": "max_tokens"
//!                     | "stop_sequence" | "provider_stop:<x>",
//!                     "input_tokens": N, "output_tokens": N } } ] }
//! ```

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use maos_domain::ports::inference::{
    Applied, InferenceError, InferencePort, InferenceRequest, InferenceResponse,
    ProviderAttribution, StopReason, TokenUsage, UnrecordedWhy,
};
use maos_eval::onboarding_gate_corpus::sha256_hex;
use serde::{Deserialize, Serialize};

const SCHEMA: &str = "maos.spirit-replay-archive.v1";
const PROVENANCE: &str = "live-record";
/// Upper bound on the archive bytes read from disk.
pub(super) const MAX_ARCHIVE_BYTES: u64 = 16 * 1024 * 1024;

/// The frozen identity the archive must match exactly.
#[derive(Debug, Clone, Copy)]
pub(super) struct Expected<'a> {
    pub class: &'a str,
    pub corpus_version: &'a str,
    pub corpus_sha256: &'a str,
    pub label_version: &'a str,
    pub prompt_version: &'a str,
    pub template_sha256: &'a str,
    /// Ordered row × pin matrix, one repeat each.
    pub cells: &'a [Cell<'a>],
}

/// One expected row × pin cell.
#[derive(Debug, Clone, Copy)]
pub(super) struct Cell<'a> {
    pub row_id: &'a str,
    pub family: &'a str,
    pub provider_id: &'a str,
    pub model_id: &'a str,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawArchive<T = String> {
    schema: String,
    provenance: String,
    recorded_at: String,
    run_id: String,
    class: String,
    corpus_version: String,
    corpus_sha256: String,
    label_version: String,
    prompt_version: String,
    template_sha256: String,
    cells: Vec<RawCell<T>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawCell<T = String> {
    row_id: String,
    family: String,
    provider_id: String,
    model_id: String,
    repeat: u32,
    request: RawRequest,
    served: RawServed,
    completion: RawCompletion<T>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawRequest {
    sha256: String,
    len: u64,
    max_tokens: u32,
    #[serde(deserialize_with = "required_nullable")]
    temperature: Option<f32>,
    provider_id: String,
    model_id: String,
    fallback_provider_ids: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawServed {
    provider_id: String,
    model_id: String,
    endpoint_url: String,
    receipt_id: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawCompletion<T = String> {
    text: T,
    stop_reason: String,
    input_tokens: u32,
    output_tokens: u32,
}

/// A verified archive: exact matrix, recorded identity and completions.
#[derive(Debug)]
pub(super) struct Archive {
    run_id: String,
    recorded_at: String,
    applied: Applied,
    cells: Vec<Arc<CellState>>,
}

/// Recorded cell plus its shared once-only consumption state.
#[derive(Debug)]
struct CellState {
    record: RawCell,
    called: AtomicBool,
    failure: Mutex<Option<String>>,
}

impl Archive {
    /// Number of cells in the exact matrix.
    pub(super) fn len(&self) -> usize {
        self.cells.len()
    }

    /// Actual live-run id recorded in the archive.
    pub(super) fn run_id(&self) -> &str {
        &self.run_id
    }

    /// Actual live-run timestamp recorded in the archive.
    pub(super) fn recorded_at(&self) -> &str {
        &self.recorded_at
    }

    /// What the provider applied, as far as this archive says: nothing. The format
    /// records the request side only, so every archive it admits reports the same
    /// unrecorded state and no report built from one can claim a recorded plan.
    pub(super) fn applied(&self) -> &Applied {
        &self.applied
    }

    #[cfg(test)]
    pub(super) fn with_applied(mut self, applied: Applied) -> Self {
        self.applied = applied;
        self
    }

    /// The single-use replay port for cell `index` (matrix order).
    ///
    /// Handles for the same index share one once-only state, so a cell can never
    /// be consumed twice through different handles.
    pub(super) fn port(&self, index: usize) -> Result<ReplayCell, String> {
        let state = self
            .cells
            .get(index)
            .ok_or_else(|| format!("archive cell index {index} out of range"))?;
        Ok(ReplayCell(Arc::clone(state)))
    }
}

/// Single-use replay port for one cell. `complete` must be called exactly once
/// with a request matching the recorded bytes, options and exact route.
#[derive(Debug, Clone)]
pub(super) struct ReplayCell(Arc<CellState>);

impl ReplayCell {
    /// Succeeds only if the cell was called exactly once and matched.
    pub(super) fn finish(&self) -> Result<(), String> {
        if let Some(f) = self
            .0
            .failure
            .lock()
            .map_err(|_| "replay state poisoned")?
            .clone()
        {
            return Err(f);
        }
        if !self.0.called.load(Ordering::SeqCst) {
            return Err(format!(
                "archive cell {}/{}/{} was never consumed",
                self.0.record.row_id, self.0.record.provider_id, self.0.record.model_id
            ));
        }
        Ok(())
    }

    fn refuse(&self, msg: String) -> InferenceError {
        if let Ok(mut f) = self.0.failure.lock() {
            if f.is_none() {
                *f = Some(msg.clone());
            }
        }
        InferenceError::MalformedResponse(msg)
    }

    fn check(&self, req: &InferenceRequest) -> Result<(), String> {
        let c = &self.0.record;
        let r = &c.request;
        let who = format!("{}/{}/{}", c.row_id, c.provider_id, c.model_id);
        let bytes = req.prompt.as_bytes();
        if bytes.len() as u64 != r.len {
            return Err(format!(
                "{who}: request length {} != recorded {}",
                bytes.len(),
                r.len
            ));
        }
        if sha256_hex(bytes) != r.sha256 {
            return Err(format!("{who}: request bytes hash differs from recorded"));
        }
        if req.options.max_tokens != r.max_tokens {
            return Err(format!("{who}: max_tokens differs from recorded"));
        }
        if req.options.temperature != r.temperature {
            return Err(format!("{who}: temperature differs from recorded"));
        }
        if req.options.model_id.as_deref() != Some(c.model_id.as_str()) {
            return Err(format!("{who}: actual model id is not the exact pin"));
        }
        if req.provider_id.as_deref() != Some(c.provider_id.as_str()) {
            return Err(format!("{who}: actual provider id is not the exact pin"));
        }
        if !req.fallback_provider_ids.is_empty() {
            return Err(format!("{who}: fallback providers are not allowed"));
        }
        Ok(())
    }
}

impl InferencePort for ReplayCell {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        if self.0.called.swap(true, Ordering::SeqCst) {
            return Err(self.refuse(format!(
                "archive cell {}/{}/{} called more than once",
                self.0.record.row_id, self.0.record.provider_id, self.0.record.model_id
            )));
        }
        self.check(&req).map_err(|m| self.refuse(m))?;
        let c = &self.0.record;
        let stop_reason = parse_stop(&c.completion.stop_reason)
            .ok_or_else(|| self.refuse("recorded stop_reason is invalid".into()))?;
        Ok(InferenceResponse {
            text: c.completion.text.clone(),
            stop_reason,
            usage: TokenUsage {
                input_tokens: c.completion.input_tokens,
                output_tokens: c.completion.output_tokens,
            },
            provider_attribution: ProviderAttribution {
                provider_id: c.served.provider_id.clone(),
                endpoint_url: c.served.endpoint_url.clone(),
                model_id: Some(c.served.model_id.clone()),
            },
        })
    }
}

fn parse_stop(s: &str) -> Option<StopReason> {
    match s {
        "max_tokens" => Some(StopReason::MaxTokens),
        "stop_sequence" => Some(StopReason::StopSequence),
        _ => s
            .strip_prefix("provider_stop:")
            .filter(|x| !x.trim().is_empty())
            .map(|x| StopReason::ProviderStop(x.to_string())),
    }
}

/// A valid, nonzero, lowercase 64-hex SHA-256.
fn valid_hash(h: &str) -> bool {
    h.len() == 64
        && h.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && h.bytes().any(|b| b != b'0')
}

fn nonblank(what: &str, v: &str) -> Result<(), String> {
    if v.trim().is_empty() || v.trim() != v {
        return Err(format!("{what} must be nonblank and trimmed"));
    }
    if v.contains('*') {
        return Err(format!("{what} must not contain a wildcard"));
    }
    Ok(())
}

fn not_fixture(what: &str, v: &str) -> Result<(), String> {
    let l = v.to_ascii_lowercase();
    if l.contains("fixture") || l.contains("seed") {
        return Err(format!("{what} marks fixture/seed data, not a live record"));
    }
    Ok(())
}

/// Deserializes a field that must be present but may be an explicit `null`
/// (serde otherwise treats a missing `Option` field as `None`).
fn required_nullable<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d)
}

fn timestamp_ok(t: &str) -> bool {
    let b = t.as_bytes();
    let shape = b.len() == 20
        && b.iter().enumerate().all(|(i, &c)| match i {
            4 | 7 => c == b'-',
            10 => c == b'T',
            13 | 16 => c == b':',
            19 => c == b'Z',
            _ => c.is_ascii_digit(),
        });
    if !shape {
        return false;
    }
    let n = |r: std::ops::Range<usize>| t[r].parse::<u32>().unwrap_or(u32::MAX);
    let (year, month, day) = (n(0..4), n(5..7), n(8..10));
    let (hour, min, sec) = (n(11..13), n(14..16), n(17..19));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year != 0 && (1..=days).contains(&day) && hour <= 23 && min <= 59 && sec <= 59
}

pub(super) fn validate_expected(e: &Expected<'_>) -> Result<(), String> {
    for (w, v) in [
        ("expected class", e.class),
        ("expected corpus_version", e.corpus_version),
        ("expected label_version", e.label_version),
        ("expected prompt_version", e.prompt_version),
    ] {
        nonblank(w, v)?;
    }
    if !valid_hash(e.corpus_sha256) || !valid_hash(e.template_sha256) {
        return Err("expected corpus/template hash must be valid nonzero sha256".into());
    }
    if e.cells.is_empty() {
        return Err("expected cell matrix is empty".into());
    }
    for (i, c) in e.cells.iter().enumerate() {
        for (w, v) in [
            ("row_id", c.row_id),
            ("family", c.family),
            ("provider_id", c.provider_id),
            ("model_id", c.model_id),
        ] {
            nonblank(&format!("expected cell {i} {w}"), v)?;
        }
        if e.cells[..i].iter().any(|p| {
            p.row_id == c.row_id && p.provider_id == c.provider_id && p.model_id == c.model_id
        }) {
            return Err(format!("expected cell {i} duplicates an earlier row × pin"));
        }
    }
    Ok(())
}

/// Read and verify the archive at `path` against the operator-provided
/// `trusted_receipt_sha256` and the frozen `expected` identity/matrix.
pub(super) fn read(
    path: &Path,
    expected: &Expected<'_>,
    trusted_receipt_sha256: &str,
) -> Result<Archive, String> {
    validate_expected(expected)?;
    read_selected(path, trusted_receipt_sha256, |_, _| Ok(((), *expected))).map(|(_, a)| a)
}

/// Like [`read`], but the frozen expectation is chosen from the archive's own
/// recorded `(prompt_version, template_sha256)` by `select`, only after the
/// operator digest matched one bounded snapshot. The archive is parsed once and
/// its complete identity and matrix verified against the selected expectation
/// before any cell can be consumed; `select` must accept only compiled pairs.
pub(super) fn read_selected<'e, R>(
    path: &Path,
    trusted_receipt_sha256: &str,
    select: impl FnOnce(&str, &str) -> Result<(R, Expected<'e>), String>,
) -> Result<(R, Archive), String> {
    if !valid_hash(trusted_receipt_sha256) {
        return Err("trusted receipt sha256 must be 64 lowercase hex and nonzero".into());
    }
    let file = std::fs::File::open(path).map_err(|e| format!("archive open: {e}"))?;
    let bytes = read_bounded(file)?;
    if sha256_hex(&bytes) != trusted_receipt_sha256 {
        return Err("archive bytes do not match the trusted receipt sha256".into());
    }
    let raw: RawArchive =
        serde_json::from_slice(&bytes).map_err(|e| format!("archive schema: {e}"))?;
    let (selected, expected) = select(&raw.prompt_version, &raw.template_sha256)?;
    validate_expected(&expected)?;
    verify(&raw, &expected)?;
    let archive = Archive {
        run_id: raw.run_id,
        recorded_at: raw.recorded_at,
        applied: Applied::Unrecorded {
            why: UnrecordedWhy::PreS6Replay,
        },
        cells: raw
            .cells
            .into_iter()
            .map(|record| {
                Arc::new(CellState {
                    record,
                    called: AtomicBool::new(false),
                    failure: Mutex::new(None),
                })
            })
            .collect(),
    };
    Ok((selected, archive))
}

fn read_bounded(reader: impl Read) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_ARCHIVE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("archive read: {e}"))?;
    if bytes.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err(format!("archive exceeds {MAX_ARCHIVE_BYTES} bytes"));
    }
    Ok(bytes)
}

fn decode(bytes: &[u8], expected: &Expected<'_>) -> Result<RawArchive, String> {
    let raw = serde_json::from_slice(bytes).map_err(|e| format!("archive schema: {e}"))?;
    verify(&raw, expected)?;
    Ok(raw)
}

/// Validate and hash the same bounded snapshot of the writer's open file.
/// This is a producer receipt, not the digest trust decision made by `read`.
pub(super) fn verify_written(
    mut file: &std::fs::File,
    expected: &Expected<'_>,
) -> Result<String, String> {
    use std::io::Seek;
    file.rewind().map_err(|e| format!("archive rewind: {e}"))?;
    let bytes = read_bounded(file)?;
    decode(&bytes, expected)?;
    Ok(sha256_hex(&bytes))
}

fn verify(a: &RawArchive, e: &Expected<'_>) -> Result<(), String> {
    if a.schema != SCHEMA {
        return Err(format!("archive schema must be {SCHEMA}"));
    }
    if a.provenance != PROVENANCE {
        return Err(format!(
            "archive provenance must be {PROVENANCE} (fixture/seed data refused)"
        ));
    }
    if !timestamp_ok(&a.recorded_at) {
        return Err("archive recorded_at must be a UTC RFC3339 timestamp".into());
    }
    nonblank("archive run_id", &a.run_id)?;
    not_fixture("archive run_id", &a.run_id)?;
    for (w, got, want) in [
        ("class", &a.class, e.class),
        ("corpus_version", &a.corpus_version, e.corpus_version),
        ("corpus_sha256", &a.corpus_sha256, e.corpus_sha256),
        ("label_version", &a.label_version, e.label_version),
        ("prompt_version", &a.prompt_version, e.prompt_version),
        ("template_sha256", &a.template_sha256, e.template_sha256),
    ] {
        if got != want {
            return Err(format!("archive {w} differs from the frozen expectation"));
        }
    }
    if a.cells.len() != e.cells.len() {
        return Err(format!(
            "archive has {} cells; the exact matrix has {}",
            a.cells.len(),
            e.cells.len()
        ));
    }
    let mut receipts: HashSet<(&str, &str)> = HashSet::new();
    for (i, (c, x)) in a.cells.iter().zip(e.cells).enumerate() {
        let at = format!("archive cell {i}");
        if c.row_id != x.row_id
            || c.family != x.family
            || c.provider_id != x.provider_id
            || c.model_id != x.model_id
        {
            return Err(format!(
                "{at}: row/family/pin differs from expected matrix order"
            ));
        }
        if c.repeat != 1 {
            return Err(format!("{at}: repeat must be exactly 1"));
        }
        let r = &c.request;
        if !valid_hash(&r.sha256) {
            return Err(format!("{at}: request sha256 must be valid and nonzero"));
        }
        if r.len == 0 {
            return Err(format!("{at}: request length must be nonzero"));
        }
        if r.max_tokens == 0 {
            return Err(format!("{at}: request max_tokens must be nonzero"));
        }
        if r.temperature.is_some_and(|t| !t.is_finite()) {
            return Err(format!("{at}: request temperature must be finite"));
        }
        if r.provider_id != c.provider_id || r.model_id != c.model_id {
            return Err(format!("{at}: recorded request route is not the exact pin"));
        }
        if !r.fallback_provider_ids.is_empty() {
            return Err(format!("{at}: recorded request has fallback providers"));
        }
        let s = &c.served;
        if s.provider_id != c.provider_id || s.model_id != c.model_id {
            return Err(format!("{at}: served provider/model is not the exact pin"));
        }
        validate_served(&s.endpoint_url, &s.receipt_id).map_err(|m| format!("{at}: {m}"))?;
        if !receipts.insert((s.provider_id.as_str(), s.receipt_id.as_str())) {
            return Err(format!("{at}: receipt id repeats for this provider"));
        }
        if parse_stop(&c.completion.stop_reason).is_none() {
            return Err(format!("{at}: completion stop_reason is invalid"));
        }
    }
    Ok(())
}

/// One actually-executed cell: the exact request that was sent, the exact
/// upstream response, and the provider's receipt id.
pub(super) struct Recorded<'a> {
    pub request: &'a InferenceRequest,
    pub response: &'a InferenceResponse,
    pub receipt_id: &'a str,
}

/// Run identity checks the reader will apply, so a capture can fail before any
/// inference instead of after it.
pub(super) fn validate_run(run_id: &str, recorded_at: &str) -> Result<(), String> {
    if !timestamp_ok(recorded_at) {
        return Err("recorded_at must be a UTC RFC3339 timestamp".into());
    }
    nonblank("run_id", run_id)?;
    not_fixture("run_id", run_id)
}

/// Endpoint/receipt trust checks for one served response (no whitespace or
/// control bytes, http(s) scheme with a host, no userinfo, no fixture marker).
pub(super) fn validate_served(endpoint_url: &str, receipt_id: &str) -> Result<(), String> {
    use maos_providers::provider::{valid_vendor_receipt, validate_receipt_endpoint};
    validate_receipt_endpoint(endpoint_url).map_err(|e| format!("served endpoint_url: {e}"))?;
    if !valid_vendor_receipt(receipt_id) {
        return Err("served receipt_id is not a valid upstream receipt token".into());
    }
    Ok(())
}

fn stop_text(s: &StopReason) -> String {
    match s {
        StopReason::MaxTokens => "max_tokens".into(),
        StopReason::StopSequence => "stop_sequence".into(),
        StopReason::ProviderStop(x) => format!("provider_stop:{x}"),
    }
}

/// Bytes a recorded response will retain until the archive is written; the
/// collector sums these to refuse an over-limit run before further calls.
pub(super) fn retained_len(r: &InferenceResponse, receipt_id: &str) -> u64 {
    const CELL_ENVELOPE: usize = 1024;
    let a = &r.provider_attribution;
    let stop = match &r.stop_reason {
        StopReason::ProviderStop(x) => x.len(),
        _ => 0,
    };
    (CELL_ENVELOPE
        + r.text.len()
        + stop
        + a.provider_id.len()
        + a.endpoint_url.len()
        + a.model_id.as_deref().map_or(0, str::len)
        + receipt_id.len()) as u64
}

/// Writer that fails once more than `left` bytes would be written.
struct Limited<W> {
    inner: W,
    left: u64,
}

impl<W: Write> Write for Limited<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if buf.len() as u64 > self.left {
            return Err(std::io::Error::other(format!(
                "archive exceeds {MAX_ARCHIVE_BYTES} bytes"
            )));
        }
        self.left -= buf.len() as u64;
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Stream actually-recorded cells to `out` in the exact archive schema,
/// never exceeding the reader's maximum and without copying completion text.
/// The caller must re-read the result through [`read`] before trusting it.
pub(super) fn write(
    e: &Expected<'_>,
    run_id: &str,
    recorded_at: &str,
    recorded: &[Recorded<'_>],
    out: &mut impl Write,
) -> Result<(), String> {
    if recorded.len() != e.cells.len() {
        return Err("recorded cell count differs from the expected matrix".into());
    }
    let cells = e
        .cells
        .iter()
        .zip(recorded)
        .map(|(x, r)| RawCell {
            row_id: x.row_id.into(),
            family: x.family.into(),
            provider_id: x.provider_id.into(),
            model_id: x.model_id.into(),
            repeat: 1,
            request: RawRequest {
                sha256: sha256_hex(r.request.prompt.as_bytes()),
                len: r.request.prompt.len() as u64,
                max_tokens: r.request.options.max_tokens,
                temperature: r.request.options.temperature,
                provider_id: r.request.provider_id.clone().unwrap_or_default(),
                model_id: r.request.options.model_id.clone().unwrap_or_default(),
                fallback_provider_ids: r.request.fallback_provider_ids.clone(),
            },
            served: RawServed {
                provider_id: r.response.provider_attribution.provider_id.clone(),
                model_id: r
                    .response
                    .provider_attribution
                    .model_id
                    .clone()
                    .unwrap_or_default(),
                endpoint_url: r.response.provider_attribution.endpoint_url.clone(),
                receipt_id: r.receipt_id.into(),
            },
            completion: RawCompletion {
                text: r.response.text.as_str(),
                stop_reason: stop_text(&r.response.stop_reason),
                input_tokens: r.response.usage.input_tokens,
                output_tokens: r.response.usage.output_tokens,
            },
        })
        .collect();
    let raw = RawArchive {
        schema: SCHEMA.into(),
        provenance: PROVENANCE.into(),
        recorded_at: recorded_at.into(),
        run_id: run_id.into(),
        class: e.class.into(),
        corpus_version: e.corpus_version.into(),
        corpus_sha256: e.corpus_sha256.into(),
        label_version: e.label_version.into(),
        prompt_version: e.prompt_version.into(),
        template_sha256: e.template_sha256.into(),
        cells,
    };
    let limited = Limited {
        inner: out,
        left: MAX_ARCHIVE_BYTES,
    };
    serde_json::to_writer(limited, &raw).map_err(|er| format!("archive write: {er}"))
}

#[cfg(test)]
#[path = "archive_tests.rs"]
mod archive_tests;
