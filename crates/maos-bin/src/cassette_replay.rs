use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse, ProviderAttribution,
    StopReason, TokenUsage,
};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};

fn cassette_fingerprint(path: &std::path::Path) -> u64 {
    let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
    u64::from_be_bytes(
        digest[..8]
            .try_into()
            .expect("SHA-256 digest always contains eight bytes"),
    )
}

pub struct CassetteReplayPort {
    entries: Vec<CassetteEntry>,
    cursor: Mutex<usize>,
    strict: bool,
}

struct CassetteEntry {
    prompt_sha256: String,
    prompt_len: usize,
    response: InferenceResponse,
}

impl CassetteReplayPort {
    pub fn from_file(path: &std::path::Path, strict: bool) -> Result<Self, String> {
        let data =
            std::fs::read_to_string(path).map_err(|e| format!("cassette read: {path:?}: {e}"))?;
        Self::parse(&data, strict, false)
    }

    fn parse(data: &str, strict: bool, exact: bool) -> Result<Self, String> {
        let root: serde_json::Value =
            serde_json::from_str(data).map_err(|e| format!("cassette parse: {e}"))?;

        let schema = root
            .get("schema_version")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if schema != "maos.journey.cassette/v1" {
            return Err(format!(
                "cassette: unsupported schema_version '{schema}' (expected maos.journey.cassette/v1)"
            ));
        }
        if let Some(provenance) = root.get("provenance") {
            match provenance.as_str() {
                Some("seed" | "live-record") => {}
                _ => {
                    return Err(format!(
                        "cassette: illegal provenance {provenance} (expected seed or live-record)"
                    ));
                }
            }
        }

        let entries_arr = root
            .get("entries")
            .and_then(|v| v.as_array())
            .ok_or("cassette: missing 'entries' array")?;

        let mut entries = Vec::with_capacity(entries_arr.len());
        for (i, e) in entries_arr.iter().enumerate() {
            let prompt_sha256 = e
                .get("prompt_sha256")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if exact
                && (prompt_sha256.len() != 64
                    || !prompt_sha256
                        .bytes()
                        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                    || prompt_sha256.bytes().all(|b| b == b'0'))
            {
                return Err(format!(
                    "cassette entry {i}: workflow replay requires an exact prompt hash"
                ));
            }
            let prompt_len = if exact {
                e.get("prompt_len")
                    .and_then(|v| v.as_u64())
                    .filter(|n| *n > 0)
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| {
                        format!(
                            "cassette entry {i}: workflow replay requires a positive integral prompt length"
                        )
                    })?
            } else {
                e.get("prompt_len").and_then(|v| v.as_u64()).unwrap_or(0) as usize
            };
            let resp = e
                .get("response")
                .ok_or_else(|| format!("cassette entry {i}: missing 'response'"))?;
            let text = resp
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let stop_reason = match resp
                .get("stop_reason")
                .and_then(|v| v.as_str())
                .unwrap_or("stop_sequence")
            {
                "max_tokens" => StopReason::MaxTokens,
                "stop_sequence" => StopReason::StopSequence,
                other => StopReason::ProviderStop(other.to_string()),
            };
            let usage_obj = resp.get("usage");
            let usage = TokenUsage {
                input_tokens: usage_obj
                    .and_then(|u| u.get("input_tokens"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as u32,
                output_tokens: usage_obj
                    .and_then(|u| u.get("output_tokens"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as u32,
            };
            let attr_obj = resp.get("provider_attribution");
            let provider_attribution = ProviderAttribution {
                provider_id: attr_obj
                    .and_then(|a| a.get("provider_id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("replay")
                    .to_string(),
                endpoint_url: attr_obj
                    .and_then(|a| a.get("endpoint_url"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("cassette://replay")
                    .to_string(),
                model_id: attr_obj
                    .and_then(|a| a.get("model_id"))
                    .and_then(|v| v.as_str())
                    .map(String::from),
            };
            entries.push(CassetteEntry {
                prompt_sha256,
                prompt_len,
                response: InferenceResponse {
                    text,
                    stop_reason,
                    usage,
                    provider_attribution,
                },
            });
        }

        Ok(Self {
            entries,
            cursor: Mutex::new(0),
            strict,
        })
    }

    fn complete_ref(&self, req: &InferenceRequest) -> Result<InferenceResponse, String> {
        let mut cursor = self.cursor.lock().unwrap_or_else(|e| e.into_inner());
        let idx = *cursor;
        if idx >= self.entries.len() {
            let message = format!(
                "cassette replay: exhausted ({} entries consumed, no more available)",
                self.entries.len()
            );
            eprintln!("maos: CASSETTE EXHAUSTED — {message}");
            return Err(message);
        }
        let entry = &self.entries[idx];

        let mut hasher = Sha256::new();
        hasher.update(req.prompt.as_bytes());
        let actual_hash = hex::encode(hasher.finalize());
        let actual_len = req.prompt.len();

        if entry.prompt_sha256 != "0000000000000000000000000000000000000000000000000000000000000000"
            && (entry.prompt_sha256 != actual_hash || entry.prompt_len != actual_len)
        {
            let message = format!(
                "cassette drift at seq {idx}: expected sha256={} len={}, got sha256={actual_hash} len={actual_len}",
                entry.prompt_sha256, entry.prompt_len
            );
            if self.strict {
                eprintln!("maos: CASSETTE STRICT ERROR — {message}");
                return Err(message);
            }
            eprintln!("maos: CASSETTE DRIFT WARNING — {message}");
        }

        *cursor = idx + 1;
        Ok(entry.response.clone())
    }
}

impl InferencePort for CassetteReplayPort {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        self.complete_ref(&req)
            .map_err(InferenceError::ProviderTransport)
    }
}

/// Provider-level replay adapter used by the shared multi-provider router.
pub struct CassetteReplayProvider {
    replay: CassetteReplayPort,
    credential_fingerprint: u64,
}

impl CassetteReplayProvider {
    pub fn from_file(path: &std::path::Path, strict: bool) -> Result<Self, String> {
        CassetteReplayPort::from_file(path, strict).map(|replay| Self {
            replay,
            credential_fingerprint: cassette_fingerprint(path),
        })
    }

    pub fn for_workflow(path: &std::path::Path) -> Result<(Self, String), String> {
        let bytes = std::fs::read(path).map_err(|e| format!("cassette read: {path:?}: {e}"))?;
        Self::for_workflow_bytes(path, &bytes)
    }

    /// Build a strict workflow replay provider from an already-bounded local
    /// byte snapshot; returns the provider and the SHA-256 of the bytes.
    pub fn for_workflow_bytes(
        path: &std::path::Path,
        bytes: &[u8],
    ) -> Result<(Self, String), String> {
        let data = std::str::from_utf8(bytes)
            .map_err(|e| format!("cassette read: {path:?}: invalid UTF-8: {e}"))?;
        let replay = Self {
            replay: CassetteReplayPort::parse(data, true, true)?,
            credential_fingerprint: cassette_fingerprint(path),
        };
        Ok((replay, hex::encode(Sha256::digest(bytes))))
    }
}

impl maos_providers::Provider for CassetteReplayProvider {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        // Review D2 (15-6 §A6): exhaustion and strict drift must surface as
        // `ProviderError::Serde` → `InferenceError::MalformedResponse`. The
        // former `Transport` mapping let `maos-spirit-hello`'s fallback arm
        // convert a failed explicit replay into a canned "provider
        // unreachable" success with exit 0; `MalformedResponse` propagates.
        self.replay
            .complete_ref(req)
            .map_err(maos_providers::provider::ProviderError::Serde)
    }

    fn credential_fingerprint(&self) -> u64 {
        self.credential_fingerprint
    }
}

/// Shared record sink for every provider key in a router.
pub struct CassetteRecorder {
    path: std::path::PathBuf,
    state: Mutex<RecorderState>,
    spirit_id: String,
    session: String,
}

struct RecorderState {
    entries: Vec<serde_json::Value>,
    flushed_entries: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlushOutcome {
    Written { entries: usize },
    AlreadyFlushed { entries: usize },
}

impl CassetteRecorder {
    pub fn new(path: std::path::PathBuf, spirit_id: String, session: String) -> Self {
        Self {
            path,
            state: Mutex::new(RecorderState {
                entries: Vec::new(),
                flushed_entries: 0,
            }),
            spirit_id,
            session,
        }
    }

    fn record(&self, req: &InferenceRequest, response: &InferenceResponse) {
        let mut hasher = Sha256::new();
        hasher.update(req.prompt.as_bytes());
        let prompt_sha256 = hex::encode(hasher.finalize());
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sequence = state.entries.len();
        state.entries.push(serde_json::json!({
            "sequence": sequence,
            "prompt_sha256": prompt_sha256,
            "prompt_len": req.prompt.len(),
            "response": {
                "text": response.text,
                "stop_reason": match &response.stop_reason {
                    StopReason::MaxTokens => "max_tokens",
                    StopReason::StopSequence => "stop_sequence",
                    StopReason::ProviderStop(reason) => reason,
                },
                "usage": {
                    "input_tokens": response.usage.input_tokens,
                    "output_tokens": response.usage.output_tokens,
                },
                "provider_attribution": {
                    "provider_id": response.provider_attribution.provider_id,
                    "endpoint_url": response.provider_attribution.endpoint_url,
                    "model_id": response.provider_attribution.model_id,
                },
            },
        }));
    }

    pub fn flush(&self) -> Result<FlushOutcome, String> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.entries.is_empty() {
            return Err(
                "cassette record flush refused: zero successful inference responses".into(),
            );
        }
        if state.flushed_entries == state.entries.len() {
            return Ok(FlushOutcome::AlreadyFlushed {
                entries: state.entries.len(),
            });
        }
        // AC4 / review P4: the top-level `model_id` is the real model the
        // first recorded response attributed itself to — never a placeholder.
        let model_id = state
            .entries
            .first()
            .and_then(|entry| entry.get("response"))
            .and_then(|response| response.get("provider_attribution"))
            .and_then(|attribution| attribution.get("model_id"))
            .and_then(|value| value.as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| "unattributed".into());
        let cassette = serde_json::json!({
            "schema_version": "maos.journey.cassette/v1",
            "provenance": "live-record",
            "recorded_at": chrono_stub(),
            "model_id": model_id,
            "spirit_id": self.spirit_id,
            "session": self.session,
            "entries": &state.entries,
        });
        let serialized = serde_json::to_string_pretty(&cassette)
            .map_err(|error| format!("cassette serialization failed: {error}"))?;
        write_replacing(&self.path, &serialized)
            .map_err(|error| format!("cassette record write failed: {error}"))?;
        state.flushed_entries = state.entries.len();
        Ok(FlushOutcome::Written {
            entries: state.entries.len(),
        })
    }
}

/// Write `bytes` to `path` through a fresh temp file and a rename: the rename
/// replaces whatever sits at `path` — a symlink included, dangling or not —
/// instead of following it, so a link planted after the destination was checked
/// cannot redirect (or truncate) another file.
fn write_replacing(path: &std::path::Path, bytes: &str) -> std::io::Result<()> {
    use std::io::Write;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    file.write_all(bytes.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&temp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}

impl Drop for CassetteRecorder {
    fn drop(&mut self) {
        if let Err(error) = self.flush() {
            eprintln!("maos: cassette recorder drop backstop: {error}");
        }
    }
}

/// Legacy port-level recorder retained for the unset compatibility path.
pub struct CassetteRecordPort {
    inner: Box<dyn InferencePort + Send + Sync>,
    recorder: Arc<CassetteRecorder>,
}

/// Whether a successful reply may be recorded. A published observation decides
/// (its returned model must be the requested one). A slot the driver left empty
/// carries no attribution of its own, so the reply's own attribution must name
/// the model the request pinned; a request without a slot is not held to it.
fn attributed_to_pin(req: &InferenceRequest, response: &InferenceResponse) -> bool {
    match req.model_observation() {
        Some(seen) => seen.matches(),
        None if req.captures_model_observation() => {
            let pinned = req.options.model_id.as_deref();
            pinned.is_some() && response.provider_attribution.model_id.as_deref() == pinned
        }
        None => true,
    }
}

impl CassetteRecordPort {
    pub fn new(
        inner: Box<dyn InferencePort + Send + Sync>,
        path: std::path::PathBuf,
        spirit_id: String,
        session: String,
    ) -> Self {
        Self {
            inner,
            recorder: Arc::new(CassetteRecorder::new(path, spirit_id, session)),
        }
    }
}

impl Drop for CassetteRecordPort {
    fn drop(&mut self) {
        if let Err(error) = self.recorder.flush() {
            eprintln!("maos: {error}");
        }
    }
}

impl InferencePort for CassetteRecordPort {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        let response = self.inner.complete(req.clone())?;
        if attributed_to_pin(&req, &response) {
            self.recorder.record(&req, &response);
        }
        Ok(response)
    }
}

/// Provider-level recording adapter used by every existing router key.
pub struct CassetteRecordProvider {
    inner: Arc<dyn maos_providers::Provider>,
    recorder: Arc<CassetteRecorder>,
    credential_fingerprint: u64,
}

impl CassetteRecordProvider {
    pub fn new(inner: Arc<dyn maos_providers::Provider>, recorder: Arc<CassetteRecorder>) -> Self {
        let credential_fingerprint = cassette_fingerprint(&recorder.path);
        Self {
            inner,
            recorder,
            credential_fingerprint,
        }
    }
}

impl maos_providers::Provider for CassetteRecordProvider {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        let response = self.inner.complete(req)?;
        // A captured pair that does not match is a refused reply, never a recorded success.
        if attributed_to_pin(req, &response) {
            self.recorder.record(req, &response);
        }
        Ok(response)
    }

    fn credential_fingerprint(&self) -> u64 {
        self.credential_fingerprint
    }
}

fn chrono_stub() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // Convert unix timestamp to YYYY-MM-DD using civil calendar arithmetic.
    // Algorithm adapted from Howard Hinnant's public-domain `civil_from_days`.
    let days = secs / 86400;
    let (y, m, d) = civil_from_days(days as i64);
    format!("{y:04}-{m:02}-{d:02}T00:00:00Z")
}

/// Convert day-number since Unix epoch (1970-01-01 = day 0) to (year, month, day).
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let noe = z - era * 146097;
    let yoe = (noe - noe / 1460 + noe / 36524 - noe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = noe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::invariants::i1::CapabilityToken;
    use maos_domain::ports::inference::InferenceOptions;

    fn test_token() -> CapabilityToken {
        use maos_domain::invariants::i1::TokenId;
        CapabilityToken::new(TokenId([0u8; 16]), 0, u64::MAX, [0u8; 64])
    }

    fn test_cassette() -> std::path::PathBuf {
        static NEXT_CASSETTE_TEST_ID: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(0);
        let id = NEXT_CASSETTE_TEST_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("maos-cassette-test-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.json");
        let data = serde_json::json!({
            "schema_version": "maos.journey.cassette/v1",
            "recorded_at": "2026-06-11T00:00:00Z",
            "model_id": "test",
            "spirit_id": "test",
            "session": "test",
            "entries": [
                {
                    "sequence": 0,
                    "prompt_sha256": "0000000000000000000000000000000000000000000000000000000000000000",
                    "prompt_len": 0,
                    "response": {
                        "text": "test response",
                        "stop_reason": "stop_sequence",
                        "usage": {"input_tokens": 10, "output_tokens": 5},
                        "provider_attribution": {
                            "provider_id": "replay",
                            "endpoint_url": "cassette://test",
                            "model_id": "test"
                        }
                    }
                }
            ]
        });
        std::fs::write(&path, serde_json::to_string(&data).unwrap()).unwrap();
        path
    }

    fn make_req(prompt: &str) -> InferenceRequest {
        InferenceRequest::new(
            0,
            test_token(),
            prompt.to_string(),
            InferenceOptions::default(),
            None,
            vec![],
        )
    }

    #[test]
    fn replay_serves_sequenced_entries() {
        let path = test_cassette();
        let port = CassetteReplayPort::from_file(&path, false).unwrap();
        let resp = port.complete(make_req("anything")).unwrap();
        assert_eq!(resp.text, "test response");
    }

    #[test]
    fn replay_exhausted_returns_error() {
        let path = test_cassette();
        let port = CassetteReplayPort::from_file(&path, false).unwrap();
        port.complete(make_req("a")).unwrap();
        let err = port.complete(make_req("b")).unwrap_err();
        assert!(matches!(err, InferenceError::ProviderTransport(_)));
    }

    #[test]
    fn strict_mode_rejects_hash_mismatch() {
        let dir = std::env::temp_dir().join("maos-cassette-strict");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("strict.json");
        let data = serde_json::json!({
            "schema_version": "maos.journey.cassette/v1",
            "recorded_at": "2026-06-11T00:00:00Z",
            "model_id": "test",
            "spirit_id": "test",
            "session": "test",
            "entries": [{
                "sequence": 0,
                "prompt_sha256": "aaaa000000000000000000000000000000000000000000000000000000000000",
                "prompt_len": 999,
                "response": {
                    "text": "resp",
                    "stop_reason": "stop_sequence",
                    "usage": {"input_tokens": 1, "output_tokens": 1},
                    "provider_attribution": {
                        "provider_id": "replay",
                        "endpoint_url": "cassette://test"
                    }
                }
            }]
        });
        std::fs::write(&path, serde_json::to_string(&data).unwrap()).unwrap();
        let port = CassetteReplayPort::from_file(&path, true).unwrap();
        let err = port.complete(make_req("wrong prompt")).unwrap_err();
        assert!(matches!(err, InferenceError::ProviderTransport(_)));
    }
}
