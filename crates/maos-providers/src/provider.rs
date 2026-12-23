//! Internal provider-driver abstraction.
//!
//! `Provider` is the uniform surface that `maos-providers` drivers implement.
//! It is deliberately narrower than `maos-domain::ports::InferencePort` —
//! the domain port carries capability/telemetry/audit concerns; the driver
//! trait is pure request/response translation over an injected transport.

use maos_domain::ports::inference::{
    Applied, AppliedParams, Degradation, InferenceRequest, InferenceResponse, ModelObservation,
    ThinkingApplied, Unsatisfiable,
};

/// One completion plus the vendor's own receipt for that exact wire exchange.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedCompletion {
    pub response: InferenceResponse,
    /// The vendor-issued identifier of the exchange: the response body id
    /// (`id` Anthropic/OpenAI-compatible, `responseId` Gemini) or a genuine
    /// `x-request-id` response header (Ollama behind a receipt-issuing
    /// endpoint). Never derived from the prompt, model or a timestamp.
    pub receipt_id: String,
}

/// Provider driver trait — implemented by each LLM backend (Anthropic, OpenAI, …).
///
/// Story 8.11 — `Send + Sync` so an `Arc<dyn Provider>` (hence `MultiProviderRouter`
/// and `InferencePortAdapter`) is `Send + Sync` and can be injected into a Spirit
/// dispatched across the multi-threaded runtime (the Researcher live-inference
/// seam). Every concrete driver is already thread-safe (stateless HTTP clients /
/// `Mutex`-wrapped state), so this only makes the existing guarantee explicit.
pub trait Provider: Send + Sync {
    /// Perform a single completion call.
    fn complete(&self, req: &InferenceRequest) -> Result<InferenceResponse, ProviderError>;

    /// Perform a single completion call and return the vendor's receipt for
    /// it. Only a driver that can attribute the exchange to the wire
    /// overrides this; the default refuses WITHOUT calling [`Self::complete`],
    /// so an unsupported driver never spends a request it cannot record.
    fn complete_recorded(
        &self,
        _req: &InferenceRequest,
    ) -> Result<RecordedCompletion, ProviderError> {
        Err(ProviderError::Serde(
            "provider does not support recorded completions".into(),
        ))
    }

    /// Side-effect-free check that `req`'s reasoning intent can be honored as
    /// asked by the model this driver would serve it with. A refusal here is
    /// exactly the refusal `complete` raises before any transport call, so a
    /// caller that reserves spend can decline first. The default accepts.
    fn check_intent(&self, _req: &InferenceRequest) -> Result<(), ProviderError> {
        Ok(())
    }

    /// Verify, before any call, that this driver can record `req`: a safe
    /// configured receipt endpoint and every driver-specific request
    /// constraint. The default refuses; a driver that overrides
    /// [`Self::complete_recorded`] MUST override this and call it first.
    fn check_recording(&self, _req: &InferenceRequest) -> Result<(), ProviderError> {
        Err(ProviderError::Serde(
            "provider does not support recorded completions".into(),
        ))
    }

    /// Story 6.4 / NFR-Scale-4 — return a 64-bit fingerprint of this driver's
    /// credential bytes for cross-credential isolation in the rate-limit
    /// bucket map. The default returns `u64::MAX` as a sentinel; each concrete
    /// provider MUST override with `first-8-bytes-of-sha256(api_key)`. The
    /// sentinel ensures that a driver forgetting to override shares a bucket
    /// only with other unconfigured drivers (same type), NOT with real keys.
    /// Ollama (which has no api_key) overrides with a hash of `base_url`.
    fn credential_fingerprint(&self) -> u64 {
        u64::MAX
    }

    /// What the recording behind a replay driver says each of its exchanges
    /// applied, in recording order. A live driver has no recording and answers
    /// `None`. This is evidence read from the recording, never an observation
    /// of the replayed call.
    fn recorded_applied(&self) -> Option<Vec<Applied>> {
        None
    }
}

/// Provider-level error — concrete variants, no blanket `#[from]`.
#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    /// HTTP transport failure.
    #[error("transport: {}", BoundedError(.0))]
    Transport(String),
    /// Provider returned a non-success status code.
    #[error("provider rejected: status={status}, body={}", BoundedError(.body))]
    ProviderRejected {
        status: u16,
        body: String,
        /// Validated `Retry-After` delay of a 429, in milliseconds; never body-derived.
        retry_after_ms: Option<u64>,
    },
    /// The requested model pin was refused locally before any transport call.
    /// Fieldless: neither the pin nor any status is echoed.
    #[error("requested model pin refused")]
    ModelPinRefused,
    /// Request or response body could not be serialized / deserialized.
    #[error("serde: {}", BoundedError(.0))]
    Serde(String),
    /// Provider is not configured (missing API key, etc.).
    #[error("unconfigured")]
    Unconfigured,
}

/// Refuse header-unsafe credentials without formatting their bytes.
pub(crate) fn validate_api_key(
    key: maos_domain::ports::SecretKey,
    value: &str,
) -> Result<(), ProviderError> {
    if !value.is_empty() && value.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
        Ok(())
    } else {
        Err(ProviderError::Transport(format!(
            "{}: invalid credential bytes (value withheld)",
            key.as_str()
        )))
    }
}

struct BoundedError<'a>(&'a str);
impl std::fmt::Display for BoundedError<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use std::fmt::Write;
        let mut bytes = 0;
        for ch in self.0.chars() {
            bytes += ch.len_utf8();
            if bytes > 512 {
                break;
            }
            if !ch.is_control() {
                f.write_char(ch)?;
            }
        }
        Ok(())
    }
}

pub(crate) fn error_text(text: &str) -> String {
    BoundedError(text).to_string()
}

pub(crate) fn transport_error(error: maos_domain::ports::io_subsystem::IoError) -> ProviderError {
    // The policed port refuses a 3xx without following it and keeps its status: it is the
    // vendor's rejection, as the adapter's own 3xx answer is (no body, no `Location`).
    if let maos_domain::ports::io_subsystem::IoError::Transport(text) = &error {
        if let Some(Some(status)) = maos_domain::outbound::redirect_status(text) {
            return ProviderError::ProviderRejected {
                status,
                body: String::new(),
                retry_after_ms: None,
            };
        }
    }
    let text = match error {
        maos_domain::ports::io_subsystem::IoError::Transport(text) => text,
        other => other.to_string(),
    };
    ProviderError::Transport(error_text(&text))
}

/// A credential whose alphanumeric skeleton is shorter than this cannot be
/// told apart from vendor prose, so the excerpt is withheld. Real keys are far
/// longer (Anthropic `sk-ant-api03-…` ~108, OpenAI `sk-…` 48+, Gemini `AIza…`
/// 39, Kimi `sk-…` ~51).
const MIN_CREDENTIAL_SKELETON: usize = 16;
/// `maos-kernel-core` cuts a non-2xx body at this many bytes; a body this long
/// may be truncated.
const TRANSPORT_BODY_CAP: usize = 10 * 1024 * 1024;

/// The 2xx exchange of a POST, status checked. Any other status is a typed
/// [`ProviderError::ProviderRejected`] carrying a bounded (512-byte) excerpt of
/// the vendor's own error body (see [`rejection_excerpt`]), so its reason
/// survives and 4xx is never mistaken for a (retryable) transport fault.
/// `response_header` names the one response header the exchange carries back.
///
/// The kernel IO adapter never follows a redirect (21-12): a 3xx is a rejection
/// carrying its status, so a request and its credential reach only the pinned URL.
pub(crate) fn post_exchange(
    transport: &dyn maos_domain::ports::IoSubsystemPort,
    url: &str,
    body: &serde_json::Value,
    headers: &[(&str, &str)],
    response_header: &str,
) -> Result<maos_domain::ports::io_subsystem::HttpExchange, ProviderError> {
    let bytes = serde_json::to_vec(body).map_err(|e| ProviderError::Serde(e.to_string()))?;
    post_exchange_bytes(
        transport,
        url,
        &bytes,
        headers,
        response_header,
        Rejection::Excerpt,
    )
}

/// What a rejection keeps of the vendor's body.
#[derive(Clone, Copy)]
pub(crate) enum Rejection {
    /// The bounded, credential-checked excerpt of [`rejection_excerpt`].
    Excerpt,
    /// Nothing but the status and the validated retry delay: the request
    /// carried private state the vendor's message may quote.
    StatusOnly,
}

/// The fixed body of a rejection that keeps no excerpt.
const WITHHELD_BODY: &str = "[body withheld: the request carried private state]";

/// As [`post_exchange`], for a body already serialized.
pub(crate) fn post_exchange_bytes(
    transport: &dyn maos_domain::ports::IoSubsystemPort,
    url: &str,
    bytes: &[u8],
    headers: &[(&str, &str)],
    response_header: &str,
    rejection: Rejection,
) -> Result<maos_domain::ports::io_subsystem::HttpExchange, ProviderError> {
    let reply = transport
        .http_post_exchange(url, bytes, headers, response_header)
        .map_err(transport_error)?;
    if (200..=299).contains(&reply.status) {
        return Ok(reply);
    }
    Err(ProviderError::ProviderRejected {
        status: reply.status,
        body: match rejection {
            Rejection::Excerpt => rejection_excerpt(&reply.body, headers),
            Rejection::StatusOnly => WITHHELD_BODY.to_owned(),
        },
        retry_after_ms: (reply.status == 429
            && response_header.eq_ignore_ascii_case("retry-after"))
        .then(|| reply.header.as_deref().and_then(retry_after_ms))
        .flatten(),
    })
}

/// Unsigned ASCII decimal seconds with an optional fractional part
/// (`digits[.digits]`, SP/HTAB trimmed) as checked milliseconds, the fraction
/// truncated. Anything else (sign, exponent, date, overflow) is `None`.
fn retry_after_ms(value: &str) -> Option<u64> {
    let value = value.trim_matches(|c| c == ' ' || c == '\t');
    let (whole, fraction) = match value.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (value, None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) || fraction.is_some_and(|f| !digits(f)) {
        return None;
    }
    let mut seconds: u64 = 0;
    for b in whole.bytes() {
        seconds = seconds.checked_mul(10)?.checked_add(u64::from(b - b'0'))?;
    }
    let mut millis: u64 = 0;
    let mut fraction_digits = fraction.unwrap_or("").bytes();
    for scale in [100, 10, 1] {
        millis += fraction_digits.next().map_or(0, |b| u64::from(b - b'0')) * scale;
    }
    seconds.checked_mul(1000)?.checked_add(millis)
}

/// POST and return the body of a 2xx (see [`post_exchange`]).
pub(crate) fn post_json(
    transport: &dyn maos_domain::ports::IoSubsystemPort,
    url: &str,
    body: &serde_json::Value,
    headers: &[(&str, &str)],
) -> Result<Vec<u8>, ProviderError> {
    post_exchange(transport, url, body, headers, "retry-after").map(|reply| reply.body)
}

/// What one parsed exchange yields: the response, its body (for the wire id
/// and served model), the requested response header, what the request was
/// sent with and the reply's reasoning breakdown.
pub(crate) struct Wire {
    pub(crate) response: InferenceResponse,
    pub(crate) json: serde_json::Value,
    pub(crate) header: Option<String>,
    pub(crate) applied: AppliedParams,
    pub(crate) reasoning_tokens: Option<u32>,
}

/// Refuse `req` when it asks to `Refuse` what cannot be honored, naming only
/// the fixed setting name, never the model or any request text.
pub(crate) fn refuse_unsatisfiable(
    req: &InferenceRequest,
    degradations: &[Degradation],
) -> Result<(), ProviderError> {
    match degradations.first() {
        Some(first) if req.reasoning().if_unsatisfiable == Unsatisfiable::Refuse => {
            Err(ProviderError::Serde(format!(
                "reasoning intent unsatisfiable: {}",
                first.as_str()
            )))
        }
        _ => Ok(()),
    }
}

/// What a driver with no reviewed reasoning facts sends: the request as
/// built, with any effort it was asked for recorded as not carried (or
/// refused under [`Unsatisfiable::Refuse`]).
pub(crate) fn plain_applied(
    req: &InferenceRequest,
    model: &str,
) -> Result<AppliedParams, ProviderError> {
    let degradations: Vec<Degradation> = req
        .reasoning()
        .effort
        .map(|_| Degradation::EffortNotCarried)
        .into_iter()
        .collect();
    refuse_unsatisfiable(req, &degradations)?;
    Ok(AppliedParams {
        model: model.to_owned(),
        effort: None,
        thinking: ThinkingApplied::Unknown,
        greedy_applied: req.options.temperature == Some(0.0),
        wire_output_cap: req.options.max_tokens,
        degradations,
        profile_source: "none".into(),
        profile_verified: None,
    })
}

/// The reply's optional reasoning-token count at `path`, which sits inside
/// `output_tokens` and is never added to it. Absent (or inside a `null`
/// container) is `None`; a present container that is not an object is a typed
/// refusal; a present value must be a `u32` integer no larger
/// than `output_tokens`, else a typed refusal.
pub(crate) fn reasoning_breakdown(
    json: &serde_json::Value,
    path: &[&str],
    output_tokens: u32,
) -> Result<Option<u32>, ProviderError> {
    let key = path.join(".");
    let mut node = json;
    for (depth, part) in path.iter().enumerate() {
        match node.get(part) {
            None if node.is_object() => return Ok(None),
            Some(serde_json::Value::Null) if depth + 1 < path.len() => return Ok(None),
            Some(next) => node = next,
            // A present container that is not an object is malformed, not
            // absent; the value is never quoted.
            None => return Err(ProviderError::Serde(format!("invalid {key}"))),
        }
    }
    let count = node
        .as_u64()
        .ok_or_else(|| ProviderError::Serde(format!("invalid {key}")))?;
    let count =
        u32::try_from(count).map_err(|_| ProviderError::Serde(format!("{key} exceeds u32")))?;
    if count > output_tokens {
        return Err(ProviderError::Serde(format!(
            "{key} exceeds the output token count"
        )));
    }
    Ok(Some(count))
}

/// Parse a 2xx exchange body into the wire JSON. A repeated member name in any
/// object is refused: `serde_json::Value` keeps only the last duplicate, so a
/// conflicting served model or receipt id could otherwise pass exact-pin recording.
pub(crate) fn parse_body(body: &[u8]) -> Result<serde_json::Value, ProviderError> {
    use serde::de::Deserialize;
    let mut de = serde_json::Deserializer::from_slice(body);
    Unique::deserialize(&mut de)
        .and_then(|_| de.end())
        .map_err(|e| ProviderError::Serde(e.to_string()))?;
    serde_json::from_slice(body).map_err(|e| ProviderError::Serde(e.to_string()))
}

/// Walks one JSON document and fails on a repeated member name in any object.
struct Unique;

impl<'de> serde::Deserialize<'de> for Unique {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(UniqueVisitor)
    }
}

struct UniqueVisitor;

impl<'de> serde::de::Visitor<'de> for UniqueVisitor {
    type Value = Unique;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("any JSON value without duplicate members")
    }

    fn visit_bool<E>(self, _: bool) -> Result<Unique, E> {
        Ok(Unique)
    }

    fn visit_unit<E>(self) -> Result<Unique, E> {
        Ok(Unique)
    }

    fn visit_u64<E>(self, _: u64) -> Result<Unique, E> {
        Ok(Unique)
    }

    fn visit_i64<E>(self, _: i64) -> Result<Unique, E> {
        Ok(Unique)
    }

    fn visit_f64<E>(self, _: f64) -> Result<Unique, E> {
        Ok(Unique)
    }

    fn visit_str<E>(self, _: &str) -> Result<Unique, E> {
        Ok(Unique)
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Unique, A::Error> {
        while seq.next_element::<Unique>()?.is_some() {}
        Ok(Unique)
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Unique, A::Error> {
        let mut seen = std::collections::HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key) {
                return Err(serde::de::Error::custom("duplicate member"));
            }
            map.next_value::<Unique>()?;
        }
        Ok(Unique)
    }
}

/// A configured endpoint safe to record against: `http(s)://host[:port][/path]`
/// with a host, no userinfo, query or fragment, and no whitespace or control
/// characters. Nothing of the URL is echoed in the refusal.
pub fn validate_receipt_endpoint(url: &str) -> Result<(), ProviderError> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    let authority = rest.map(|r| r.split('/').next().unwrap_or(""));
    let safe = authority.is_some_and(|a| {
        !a.is_empty()
            && !a.starts_with(':')
            && !url.contains(['@', '?', '#', '*', '\\'])
            && !fixture_marker(url)
            && !url.chars().any(|c| c.is_whitespace() || c.is_control())
    });
    if safe {
        Ok(())
    } else {
        Err(ProviderError::Serde(
            "endpoint is not a safe http(s) receipt endpoint".into(),
        ))
    }
}

fn fixture_marker(value: &str) -> bool {
    [b"fixture".as_slice(), b"seed".as_slice()]
        .iter()
        .any(|marker| {
            value
                .as_bytes()
                .windows(marker.len())
                .any(|part| part.eq_ignore_ascii_case(marker))
        })
}

/// Whether an upstream receipt is a bounded, printable, non-fixture token.
pub fn valid_vendor_receipt(id: &str) -> bool {
    (1..=256).contains(&id.len())
        && id.bytes().all(|b| (0x21..=0x7e).contains(&b) && b != b'*')
        && !fixture_marker(id)
}

/// Whether `id` is a bounded, audit-safe model token: 1..=256 bytes of ASCII
/// letters, digits and `._:/-`, not URL-shaped (no `://`). Slashes (namespaces)
/// and colons (Ollama tags) are kept. The length is checked before any scan.
pub(crate) fn audit_safe_model_id(id: &str) -> bool {
    (1..=256).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
        && !id.contains("://")
}

/// The model id a reply names, only when it satisfies [`audit_safe_model_id`].
/// Nothing is normalized.
pub(crate) fn returned_model(value: Option<&serde_json::Value>) -> Option<String> {
    value
        .and_then(serde_json::Value::as_str)
        .filter(|id| audit_safe_model_id(id))
        .map(str::to_owned)
}

/// Whether `model` equals `credential`, or (only for a credential of at least
/// [`MIN_CREDENTIAL_SKELETON`]) contains it verbatim or contains its
/// alphanumeric skeleton. A weaker credential can only match by exact
/// equality, so a single letter never overlaps a normal model id.
/// Allocation-free.
fn echoes_credential(model: &str, credential: &str) -> bool {
    if credential.is_empty() {
        return false;
    }
    if model == credential {
        return true;
    }
    if credential.len() >= MIN_CREDENTIAL_SKELETON && model.contains(credential) {
        return true;
    }
    let needle = || credential.bytes().filter(u8::is_ascii_alphanumeric);
    let wanted = needle().count();
    if wanted < MIN_CREDENTIAL_SKELETON {
        return false;
    }
    let hay = || model.bytes().filter(u8::is_ascii_alphanumeric);
    let have = hay().count();
    (0..=have.saturating_sub(wanted))
        .any(|i| hay().skip(i).zip(needle()).filter(|(a, b)| a == b).count() == wanted)
}

/// Preflight of the resolved `model` before any transport or recorded
/// authorization: it must be an audit-safe token, must not echo `credential`
/// (when the driver has one) and must be known to the reviewed profile for
/// `provider` ([`crate::known_models::check`]). Every driver entry point calls
/// this, so the rule lives in one place. A refusal is
/// [`ProviderError::ModelPinRefused`] when the request pins a model
/// (`req.options.model_id`), else [`ProviderError::Unconfigured`] (the
/// configured selector is unusable). Neither the model nor the credential
/// appears in the error: a pin may echo a credential, and a field on the
/// variant would be visible to the kernel.
pub(crate) fn validate_request_model(
    provider: &str,
    req: &InferenceRequest,
    model: &str,
    credential: Option<&str>,
) -> Result<(), ProviderError> {
    if audit_safe_model_id(model)
        && !credential.is_some_and(|c| echoes_credential(model, c))
        && crate::known_models::check(provider, model).is_ok()
    {
        return Ok(());
    }
    Err(refuse_model(req))
}

/// The refusal for a model the reviewed profile does not resolve: a pin the
/// request supplied, else the unusable configured selector. It carries no id.
pub(crate) fn refuse_model(req: &InferenceRequest) -> ProviderError {
    if req.options.model_id.is_some() {
        ProviderError::ModelPinRefused
    } else {
        ProviderError::Unconfigured
    }
}

/// Drop the attributed model when it echoes `credential` (see
/// [`echoes_credential`]), so a key echoed as a model id is never recorded.
/// Nothing of the model is kept or reported.
pub(crate) fn redact_model_credential(response: &mut InferenceResponse, credential: &str) {
    let Some(model) = response.provider_attribution.model_id.as_deref() else {
        return;
    };
    if echoes_credential(model, credential) {
        response.provider_attribution.model_id = None;
    }
}

/// Finish a live exchange. When the request carries an empty capture slot the
/// requested/returned pair is published and the raw reply is returned for
/// accounting even on a mismatch (the host refuses it after journaling).
/// Otherwise the returned model must be EXACTLY the requested one.
pub(crate) fn finish_live(
    req: &InferenceRequest,
    requested_model: &str,
    mut response: InferenceResponse,
    applied: AppliedParams,
    reasoning_tokens: Option<u32>,
) -> Result<InferenceResponse, ProviderError> {
    if req.captures_model_observation() {
        let matches = !requested_model.is_empty()
            && response.provider_attribution.model_id.as_deref() == Some(requested_model);
        let observation = ModelObservation {
            provider_id: response.provider_attribution.provider_id.clone(),
            requested_model: requested_model.to_owned(),
            usage: response.usage,
            returned_model: response.provider_attribution.model_id.clone(),
            applied: Applied::Recorded(applied),
            reasoning_tokens,
        };
        if req.publish_model_observation(observation) {
            if !matches {
                response.text.clear();
            }
            return Ok(response);
        }
    }
    if requested_model.is_empty()
        || response.provider_attribution.model_id.as_deref() != Some(requested_model)
    {
        return Err(ProviderError::Serde(
            "response model is missing or is not the requested model".into(),
        ));
    }
    Ok(response)
}

/// Bind `response` to its receipt for the recording path: the attributed
/// model must be present and EXACTLY the requested pin (no alias, no
/// fabricated fallback), and `receipt_id` must be a present, printable-ASCII
/// token of 1..=256 bytes with no wildcard. Nothing is substituted.
pub(crate) fn recorded(
    response: InferenceResponse,
    requested_model: &str,
    receipt_id: Option<&str>,
) -> Result<RecordedCompletion, ProviderError> {
    if response.provider_attribution.model_id.as_deref() != Some(requested_model)
        || requested_model.is_empty()
    {
        return Err(ProviderError::Serde(
            "response model is missing or is not the requested model".into(),
        ));
    }
    let receipt_id = receipt_id
        .filter(|id| valid_vendor_receipt(id))
        .ok_or_else(|| {
            ProviderError::Serde("response carries no valid vendor receipt id".into())
        })?;
    Ok(RecordedCompletion {
        response,
        receipt_id: receipt_id.to_owned(),
    })
}

/// The bounded excerpt of a rejection `body`: detect a credential echo and
/// withhold, otherwise render and truncate. Nothing is redacted in place, so
/// no spelling of a key can survive by being split, escaped or re-joined.
///
/// A credential's *skeleton* is its ASCII-alphanumeric characters in order
/// (every non-benign header value, and the `Bearer` token). Separators,
/// controls, markers and escape punctuation are dropped from both sides, so a
/// key interleaved with any of them still matches. The excerpt is withheld
/// (status kept) when a skeleton occurs in the skeleton of the raw body, of
/// what would be shown, or of the decoded JSON scalars walked in **document
/// order** (not `Value` order, which sorts members): keys, strings and numbers;
/// strings and numbers; strings alone (decoded: `\/`, `\uXXXX` and controls are
/// already resolved). A masked vendor echo (`sk-abc***xyz`) does not match and
/// stays readable; a false positive costs only the excerpt (that includes a
/// duplicate member the parser discards: it is walked, though not rendered).
///
/// It is also withheld when a skeleton is under [`MIN_CREDENTIAL_SKELETON`], the
/// body reaches the transport cap, the body looks like JSON (first
/// non-whitespace byte `{` or `[`) but does not parse (truncated, or nested
/// past serde_json's recursion limit, so it cannot be walked), or the body is
/// not JSON yet has a `\` (an escape such as `\u0073` or `\n` that this code
/// cannot decode).
///
/// Shown text: JSON is re-rendered compactly from the parsed value (discarded
/// duplicate members are gone), any other body is lossy UTF-8; control
/// characters become spaces; then a UTF-8-safe cut at 512 bytes.
fn rejection_excerpt(body: &[u8], headers: &[(&str, &str)]) -> String {
    let benign = ["content-type", "accept", "anthropic-version"];
    let secrets: Vec<String> = headers
        .iter()
        .filter(|(name, _)| !benign.iter().any(|b| name.eq_ignore_ascii_case(b)))
        .flat_map(|&(_, value)| [value, value.rsplit(' ').next().unwrap_or(value)])
        .filter(|secret| !secret.is_empty())
        .map(skeleton)
        .collect();
    let withhold = |why: &str| format!("[body withheld: {why}]");
    if secrets.iter().any(|s| s.len() < MIN_CREDENTIAL_SKELETON) {
        return withhold("a request credential is too weak to check for echoes");
    }
    if body.len() >= TRANSPORT_BODY_CAP {
        return withhold("body reached the transport size cap");
    }
    let lossy = String::from_utf8_lossy(body);
    let (shown, decoded) = match serde_json::from_slice::<serde_json::Value>(body) {
        Ok(mut json) => {
            let Some(seen) = walk(body) else {
                return withhold("unparsable body");
            };
            scrub(&mut json);
            (json.to_string(), seen)
        }
        // Looks like JSON yet does not parse (truncated, or nested past the
        // recursion limit): its fields cannot be walked, so fail closed.
        Err(_) if looks_like_json(body) => return withhold("unparsable JSON body"),
        Err(_) if body.contains(&b'\\') => return withhold("unparsable body with escapes"),
        Err(_) => (blank(&lossy), Seen::default()),
    };
    let haystacks = [
        skeleton(&lossy),
        skeleton(&shown),
        decoded.keys_and_scalars,
        decoded.scalars,
        decoded.strings,
    ];
    if secrets
        .iter()
        .any(|s| haystacks.iter().any(|h| h.contains(s.as_str())))
    {
        return withhold("credential echo detected");
    }
    let mut end = shown.len().min(512);
    while !shown.is_char_boundary(end) {
        end -= 1;
    }
    shown[..end].to_owned()
}

/// The first non-whitespace byte of `body` opens a JSON object or array.
fn looks_like_json(body: &[u8]) -> bool {
    matches!(
        body.iter().find(|b| !b.is_ascii_whitespace()),
        Some(b'{' | b'[')
    )
}

/// The ASCII-alphanumeric characters of `text`, in order.
fn skeleton(text: &str) -> String {
    text.chars().filter(char::is_ascii_alphanumeric).collect()
}

/// `text` with every control character replaced by a space.
fn blank(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// [`blank`] every decoded string value and object key of `value` (display only).
fn scrub(value: &mut serde_json::Value) {
    use serde_json::Value;
    match value {
        Value::String(text) => *text = blank(text),
        Value::Array(items) => items.iter_mut().for_each(scrub),
        Value::Object(map) => {
            *map = std::mem::take(map)
                .into_iter()
                .map(|(key, mut v)| {
                    scrub(&mut v);
                    (blank(&key), v)
                })
                .collect();
        }
        _ => {}
    }
}

/// Skeletons of the decoded scalars of a JSON document, in **document
/// order** (`serde_json::Value` sorts object members, which would put a
/// later field's value before an earlier one's).
#[derive(Default)]
struct Seen {
    /// Keys, strings and numbers.
    keys_and_scalars: String,
    /// Strings and numbers (a split over fields has other fields' keys
    /// between the pieces in `keys_and_scalars` only).
    scalars: String,
    /// Strings only (unrelated numbers may sit between the pieces).
    strings: String,
}

impl Seen {
    fn key(&mut self, key: &str) {
        self.keys_and_scalars.push_str(&skeleton(key));
    }

    fn string(&mut self, text: &str) {
        let skeleton = skeleton(text);
        self.keys_and_scalars.push_str(&skeleton);
        self.scalars.push_str(&skeleton);
        self.strings.push_str(&skeleton);
    }

    fn number(&mut self, text: &str) {
        let skeleton = skeleton(text);
        self.keys_and_scalars.push_str(&skeleton);
        self.scalars.push_str(&skeleton);
    }
}

/// Walks one JSON document in order, recording into a [`Seen`]; booleans and
/// `null` are skipped. Depth is bounded by serde_json's recursion limit.
struct Walk<'a>(&'a mut Seen);

impl<'de> serde::de::DeserializeSeed<'de> for Walk<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for Walk<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E>(self, n: u64) -> Result<(), E> {
        self.0.number(&n.to_string());
        Ok(())
    }

    fn visit_i64<E>(self, n: i64) -> Result<(), E> {
        self.0.number(&n.to_string());
        Ok(())
    }

    fn visit_f64<E>(self, n: f64) -> Result<(), E> {
        if let Some(number) = serde_json::Number::from_f64(n) {
            self.0.number(&number.to_string());
        }
        Ok(())
    }

    fn visit_str<E>(self, text: &str) -> Result<(), E> {
        self.0.string(text);
        Ok(())
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while seq.next_element_seed(Walk(&mut *self.0))?.is_some() {}
        Ok(())
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            self.0.key(&key);
            map.next_value_seed(Walk(&mut *self.0))?;
        }
        Ok(())
    }
}

/// The document-order [`Seen`] of `body`, or `None` when it does not parse.
fn walk(body: &[u8]) -> Option<Seen> {
    use serde::de::DeserializeSeed;
    let mut seen = Seen::default();
    let mut de = serde_json::Deserializer::from_slice(body);
    Walk(&mut seen).deserialize(&mut de).ok()?;
    de.end().ok()?;
    Some(seen)
}

/// A provider-reported token count: a non-negative integer that fits `u32`, else refused.
pub fn usage_count(usage: Option<&serde_json::Value>, key: &str) -> Result<u32, ProviderError> {
    let count = usage
        .and_then(|u| u.get(key))
        .and_then(|v| v.as_u64())
        .ok_or_else(|| ProviderError::Serde(format!("missing or invalid usage.{key}")))?;
    u32::try_from(count).map_err(|_| ProviderError::Serde(format!("usage.{key} exceeds u32")))
}

pub(crate) fn vendor_stop(reason: &str) -> maos_domain::ports::inference::StopReason {
    maos_domain::ports::inference::StopReason::ProviderStop(
        if reason.len() > 64 {
            "vendor stop reason exceeded 64 bytes"
        } else {
            reason
        }
        .into(),
    )
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    use maos_domain::invariants::i1::{CapabilityToken, TokenId};
    use maos_domain::ports::inference::{
        Applied, AppliedParams, InferenceOptions, InferenceRequest, ModelObservation,
    };
    use maos_domain::ports::io_subsystem::IoError;
    use maos_domain::ports::IoSubsystemPort;

    /// Answers every POST with a canned body; counts calls and keeps the bodies.
    pub(crate) struct Canned {
        reply: Vec<u8>,
        calls: AtomicUsize,
        bodies: Mutex<Vec<serde_json::Value>>,
    }

    impl Canned {
        pub(crate) fn new(reply: &serde_json::Value) -> Arc<Self> {
            Arc::new(Self {
                reply: serde_json::to_vec(reply).unwrap(),
                calls: AtomicUsize::new(0),
                bodies: Mutex::default(),
            })
        }

        pub(crate) fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }

        pub(crate) fn bodies(&self) -> Vec<serde_json::Value> {
            self.bodies.lock().unwrap().clone()
        }
    }

    impl IoSubsystemPort for Canned {
        fn http_get(&self, _url: &str) -> Result<Vec<u8>, IoError> {
            unimplemented!()
        }

        fn http_post(
            &self,
            _url: &str,
            body: &[u8],
            _headers: &[(&str, &str)],
        ) -> Result<Vec<u8>, IoError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.bodies
                .lock()
                .unwrap()
                .push(serde_json::from_slice(body).unwrap());
            Ok(self.reply.clone())
        }
    }

    pub(crate) fn request(options: InferenceOptions) -> InferenceRequest {
        InferenceRequest::new(
            7,
            CapabilityToken::new(TokenId::ZERO, 7, 0, [0; 64]),
            "PROMPT-TEXT-MARKER".into(),
            options,
            None,
            Vec::new(),
        )
    }

    /// Exercise resumed prompt transitions through a real driver with synthetic
    /// prompt-bound state. The existing production gate cannot mint that state.
    pub(crate) fn assert_system_prompt_transitions(
        provider: &dyn super::Provider,
        transport: &Canned,
        endpoint: &str,
        generation: maos_domain::ports::continuation::CredentialGeneration,
        surface: &crate::tool_turn::Surface<'_>,
        base: InferenceRequest,
    ) {
        use crate::tool_turn::{hold, BindingParts, Vetted};
        use maos_domain::ports::continuation::{
            AuthenticatedScope, ContinuationOutcome, ContinuationRefusal, ContinuationRequest,
            OwnerAuthority, ToolDefinition,
        };

        let original = "SYSTEM-ORIGINAL-SENTINEL";
        let changed = "SYSTEM-CHANGED-SENTINEL";
        let artifact = b"ARTIFACT-PRIVATE-SENTINEL";
        let tools = vec![ToolDefinition {
            name: "calendar".into(),
            description: "TOOL-PRIVATE-SENTINEL".into(),
            input_schema: serde_json::json!({"type":"object"}),
        }];
        let owner = OwnerAuthority::new(|_| {
            Some(AuthenticatedScope {
                principal: "alice".into(),
                task: "task".into(),
            })
        })
        .owner_of(&base.capability_token);
        let context = BindingParts {
            provider: surface.provider,
            endpoint,
            model: surface.model,
            thinking: surface.thinking,
            setting: surface.setting,
            api_version: surface.api_version,
            generation: generation.bound_bytes(),
            principal: "alice",
            task: "task",
            spirit_pid: base.spirit_pid,
            prompt: &base.prompt,
            system: Some(original),
            tools: &tools,
        }
        .digest();
        let held = hold(
            surface.kind,
            artifact,
            &Vetted {
                context,
                resumed: false,
                calls: Vec::new(),
            },
        );
        for system in [Some(original), Some(changed), None] {
            for preflight in [true, false] {
                let req = base.clone().with_continuation(ContinuationRequest::resumed(
                    owner.clone(),
                    system.map(str::to_owned),
                    tools.clone(),
                    held.clone(),
                    vec![],
                ));
                let result = if preflight {
                    provider.check_intent(&req)
                } else {
                    provider.complete(&req).map(drop)
                };
                let Err(super::ProviderError::Serde(message)) = result else {
                    panic!("expected typed continuation refusal: {result:?}");
                };
                for secret in [
                    original,
                    changed,
                    "ARTIFACT-PRIVATE-SENTINEL",
                    "TOOL-PRIVATE-SENTINEL",
                    "credential-sentinel",
                ] {
                    assert!(!message.contains(secret), "{message}");
                }
                let outcome = req.continuation().unwrap().outcome();
                if system == Some(original) {
                    assert!(
                        message.contains("continuation evidence is insufficient"),
                        "{message}"
                    );
                    assert!(matches!(
                        outcome,
                        Some(ContinuationOutcome::Refused(ContinuationRefusal::Malformed))
                    ));
                } else {
                    assert_eq!(message, "request refused: continuation binding_mismatch");
                    assert!(matches!(
                        outcome,
                        Some(ContinuationOutcome::Dropped(
                            ContinuationRefusal::BindingMismatch
                        ))
                    ));
                }
                assert_eq!(transport.calls(), 0);
            }
        }
    }

    /// `req` with an empty capture slot installed, and the slot.
    pub(crate) fn captured(
        req: InferenceRequest,
    ) -> (InferenceRequest, Arc<OnceLock<ModelObservation>>) {
        let slot = Arc::new(OnceLock::new());
        (req.with_model_observation(Arc::clone(&slot)), slot)
    }

    /// The `AppliedParams` a driver published into `slot`.
    pub(crate) fn published(slot: &OnceLock<ModelObservation>) -> AppliedParams {
        match &slot
            .get()
            .expect("the driver published an observation")
            .applied
        {
            Applied::Recorded(params) => params.clone(),
            other => panic!("expected a recorded Applied, got {other:?}"),
        }
    }
}

#[cfg(test)]
mod breakdown_tests {
    use super::*;
    use serde_json::json;

    const PATH: [&str; 3] = ["usage", "completion_tokens_details", "reasoning_tokens"];

    fn parsed(json: serde_json::Value) -> Result<Option<u32>, ProviderError> {
        reasoning_breakdown(&json, &PATH, 80)
    }

    #[test]
    fn reasoning_breakdown_is_none_when_the_reply_does_not_say() {
        for reply in [
            json!({}),
            json!({"usage": {}}),
            json!({"usage": {"completion_tokens_details": null}}),
            json!({"usage": {"completion_tokens_details": {}}}),
        ] {
            assert_eq!(parsed(reply.clone()).unwrap(), None, "{reply}");
        }
    }

    #[test]
    fn reasoning_breakdown_is_the_reported_count_including_zero() {
        for (count, expected) in [(0, 0), (50, 50), (80, 80)] {
            let reply =
                json!({"usage": {"completion_tokens_details": {"reasoning_tokens": count}}});
            assert_eq!(parsed(reply).unwrap(), Some(expected));
        }
    }

    #[test]
    fn reasoning_breakdown_refuses_a_present_value_that_is_not_a_plausible_count() {
        for bad in [
            json!(81),
            json!(-1),
            json!(1.5),
            json!("50"),
            json!(null),
            json!(u64::from(u32::MAX) + 1),
        ] {
            let reply = json!({"usage": {"completion_tokens_details": {"reasoning_tokens": bad}}});
            assert!(
                matches!(parsed(reply.clone()), Err(ProviderError::Serde(_))),
                "{reply}"
            );
        }
    }
}
