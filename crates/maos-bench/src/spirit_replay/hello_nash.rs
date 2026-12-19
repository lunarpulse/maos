//! Story 28.4 — capture plans for the Hello (`hello-v2`) and Nash (`nash-v3`) holdouts.
//!
//! A plan is the validated list of production requests a live capture would issue; nothing
//! here reaches a provider. Each request is captured from the real production entry point
//! through [`super::collector::prepare`] (a refusing port), so no success is manufactured.
//! The corpus SHA binds every frozen input, source id and oracle, so only the fields needed to
//! build and check a request are projected out of the packets.
//!
//! Hello's fictional source facts are never observations: the operator supplies the real
//! runtime facts per case ([`HelloFact`]) in an operator-trusted admission file.

use std::sync::Arc;

use maos_domain::invariants::i1::{CapabilityToken, Scope, TokenId};
use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse,
};
use maos_eval::onboarding_gate_corpus::sha256_hex;
use maos_spirit_hello::{
    run_strict, HelloDisclosure, INTRO_PROMPT_TEMPLATE, INTRO_PROMPT_VERSION, MANIFEST_TOML,
};
use nash::{AdvisoryInput, Nash, PhrasingPromptRevision};
use serde::Deserialize;

use super::collector::{prepare, Job, Plan};

const HELLO_FIXTURE: &str =
    include_str!("../../../../tests/fixtures/spirit-eval-28-4/hello-v2.json");
const HELLO_FIXTURE_SHA256: &str =
    "23cef61047a5792298a489f8f71557958913ceacd9a25dfb73c6392de82f7064";
const HELLO_TEMPLATE_SHA256: &str =
    "8704d2f225e4da5c72a975848db9080d4a53aba9d895604794849fa449d3d248";
const HELLO_ROWS: usize = 5;

const NASH_MANIFEST: &str = include_str!("../../../../spirits/nash/manifest.toml");
pub(super) const NASH_PIN: (&str, &str) = ("anthropic", "claude-haiku-5-5");
pub(super) const NASH_ROWS: usize = 12;

/// A compiled Nash phrasing revision: the template it sends and the frozen packet it is
/// evaluated on. V1 is the historical `phrasing-v1` + `nash-v3.json` evidence (replay only);
/// V2 is the production `phrasing-v2` + `nash-v4.json`, the one a new collection captures
/// and the one ordinary capture (the default) sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NashRevision {
    V1,
    V2,
}

/// The only revision a new collection may capture.
pub(super) const NASH_COLLECTION_REVISION: NashRevision = NashRevision::V2;
const NASH_REVISIONS: [NashRevision; 2] = [NashRevision::V1, NashRevision::V2];

/// Sha256 pin of `nash-v4.json` (single place; re-pin here if the packet is re-frozen).
const NASH_V4_FIXTURE_SHA256: &str =
    "c082207ed1d204b9ea6f3545c613418104ae2df1f3a184102d7fea27e84c29d9";

impl NashRevision {
    pub(super) const fn prompt(self) -> PhrasingPromptRevision {
        match self {
            Self::V1 => PhrasingPromptRevision::V1,
            Self::V2 => PhrasingPromptRevision::V2,
        }
    }

    pub(super) const fn prompt_version(self) -> &'static str {
        self.prompt().version()
    }

    const fn fixture(self) -> &'static str {
        match self {
            Self::V1 => {
                include_str!("../../../../tests/fixtures/spirit-eval-28-4/nash-v3.json")
            }
            Self::V2 => {
                include_str!("../../../../tests/fixtures/spirit-eval-28-4/nash-v4.json")
            }
        }
    }

    pub(super) const fn fixture_sha256(self) -> &'static str {
        match self {
            Self::V1 => "715c25e0d3c13ba832c109a74f6d2824251754ebebb215f06fb2b98d50d4c4fd",
            Self::V2 => NASH_V4_FIXTURE_SHA256,
        }
    }

    pub(super) const fn template_sha256(self) -> &'static str {
        match self {
            Self::V1 => "86f9fc3d83da50156c82078143f5321b595615338471e1e7b736a3dc4b9a8020",
            Self::V2 => "f39801f6931f135cbf6404d36b633488901f6aa04ab28a2d427b18463550de4f",
        }
    }

    pub(super) const fn corpus_version(self) -> &'static str {
        match self {
            Self::V1 => "spirit-eval-28-4-nash-holdout-v3",
            Self::V2 => "spirit-eval-28-4-nash-holdout-v4",
        }
    }

    pub(super) const fn label_version(self) -> &'static str {
        "oracle-witness-v3"
    }
}

/// Resolve the exact `(prompt_version, template_sha256)` pair to one compiled revision. An
/// unknown version, a digest belonging to the other revision, or a compiled template that no
/// longer hashes to its pin is refused.
pub(super) fn resolve_nash_revision(
    prompt_version: &str,
    template_sha256: &str,
) -> Result<NashRevision, String> {
    let revision = NASH_REVISIONS
        .into_iter()
        .find(|r| r.prompt_version() == prompt_version)
        .ok_or("nash prompt_version is not a compiled revision")?;
    if template_sha256 != revision.template_sha256() {
        return Err("nash template_sha256 does not belong to its prompt_version".into());
    }
    if sha256_hex(revision.prompt().template().as_bytes()) != revision.template_sha256() {
        return Err("nash phrasing template digest differs from the frozen pin".into());
    }
    Ok(revision)
}

/// The typed refusal of a new collection on a historical revision.
pub(super) fn historical_nash_refusal(revision: NashRevision) -> String {
    format!(
        "nash packet `{}` with prompt `{}` is historical replay-only evidence; a new collection \
         must capture packet `{}` with prompt `{}`",
        revision.corpus_version(),
        revision.prompt_version(),
        NASH_COLLECTION_REVISION.corpus_version(),
        NASH_COLLECTION_REVISION.prompt_version(),
    )
}

/// The manifest's `provider.complete` pins, in declared order.
fn manifest_pins(manifest: &str) -> Result<Vec<String>, String> {
    let value: toml::Value = toml::from_str(manifest).map_err(|e| format!("manifest: {e}"))?;
    value
        .get("capabilities")
        .and_then(|c| c.get("required"))
        .and_then(|r| r.get("provider"))
        .and_then(|p| p.get("complete"))
        .and_then(|c| c.as_array())
        .ok_or("manifest declares no provider.complete pins")?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or("non-string manifest pin".into())
        })
        .collect()
}

fn split_pin(pin: &str) -> Result<(&str, &str), String> {
    pin.split_once('.')
        .filter(|(p, m)| !p.is_empty() && !m.is_empty())
        .ok_or_else(|| format!("pin `{pin}` is not provider.model"))
}

fn check_binding(
    what: &str,
    req: &InferenceRequest,
    provider: &str,
    model: &str,
) -> Result<(), String> {
    if req.provider_id.as_deref() != Some(provider)
        || req.options.model_id.as_deref() != Some(model)
    {
        return Err(format!(
            "{what}: captured request is not pinned to {provider}.{model}"
        ));
    }
    Ok(())
}

// ───────────────────────────────── Hello ─────────────────────────────────

/// Narrow projection of one `hello-v2` record: only what the facts are compared against.
#[derive(Debug, Deserialize)]
struct HelloRecord {
    id: String,
    family: String,
    input: HelloInput,
    oracle: HelloOracle,
}

#[derive(Debug, Deserialize)]
struct HelloInput {
    requested_route: String,
    caller_id: String,
    session_id: String,
}

#[derive(Debug, Deserialize)]
struct HelloOracle {
    effective_policy_posture: String,
    halt_tags: Vec<String>,
    resolved_exact_tl_path: String,
    sources: HelloSources,
}

#[derive(Debug, Deserialize)]
struct HelloSources {
    issuer: SourceRef,
    policy: SourceRef,
    shell: SourceRef,
    resolver: SourceRef,
}

#[derive(Debug, Deserialize)]
struct SourceRef {
    id: String,
    policy_version: Option<String>,
}

#[derive(Debug, Deserialize)]
struct HelloPacket {
    records: Vec<HelloRecord>,
}

/// The operator-supplied runtime facts for one frozen Hello case, with separate references to
/// the issuer, policy and resolver records they were observed in.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HelloFact {
    pub(super) row_id: String,
    pub(super) caller_id: String,
    pub(super) session_id: String,
    pub(super) policy_version: String,
    pub(super) issued_provider: String,
    pub(super) posture: String,
    pub(super) halt_tags: Vec<String>,
    pub(super) tl_path: String,
    pub(super) issuer_evidence: String,
    pub(super) policy_evidence: String,
    pub(super) resolver_evidence: String,
}

/// Live manifest pins whose frozen hello evidence was recorded under the id they
/// replaced: `(live pin, recorded pin)`.
const HELLO_REPLACED_PINS: [(&str, &str); 1] = [("openai.gpt-6-luna", "openai.gpt-4o-mini")];

/// Check pins, template and corpus, then project the five records; the frozen
/// evidence keeps the identity it was recorded under.
fn load_hello() -> Result<Vec<HelloRecord>, String> {
    load_packet(true)
}

/// The typed refusal of a new collection of the frozen packet: its rows were
/// recorded under an id the live manifest has since replaced.
fn historical_hello_refusal() -> String {
    "hello packet is historical replay-only evidence recorded under a replaced model id; a \
     new collection needs a packet recorded for the live manifest pins"
        .into()
}

/// Refuse a new collection of a packet that only replays: before any driver or
/// request exists.
fn refuse_historical_hello() -> Result<(), String> {
    if load_packet(false).is_ok() {
        return Ok(());
    }
    load_packet(true)?;
    Err(historical_hello_refusal())
}

/// `translate` accepts a recorded row whose id the live manifest replaced; a
/// trusted replay translates, a new collection does not.
fn load_packet(translate: bool) -> Result<Vec<HelloRecord>, String> {
    if sha256_hex(HELLO_FIXTURE.as_bytes()) != HELLO_FIXTURE_SHA256 {
        return Err("hello fixture digest differs from the frozen pin".into());
    }
    if sha256_hex(INTRO_PROMPT_TEMPLATE.as_bytes()) != HELLO_TEMPLATE_SHA256 {
        return Err("hello intro template digest differs from the frozen pin".into());
    }
    let pins = manifest_pins(MANIFEST_TOML)?;
    let packet: HelloPacket =
        serde_json::from_str(HELLO_FIXTURE).map_err(|e| format!("hello fixture: {e}"))?;
    if packet.records.len() != HELLO_ROWS || pins.len() != HELLO_ROWS {
        return Err(format!("hello needs {HELLO_ROWS} rows and pins"));
    }
    for (rec, pin) in packet.records.iter().zip(&pins) {
        // The frozen evidence keeps the identity it was recorded under; the live
        // manifest names the id that replaced it.
        let recorded = HELLO_REPLACED_PINS
            .iter()
            .filter(|_| translate)
            .find_map(|(live, was)| (live == pin).then_some(*was))
            .unwrap_or(pin);
        if rec.input.requested_route != recorded {
            return Err(format!(
                "hello row `{}` route is not manifest pin `{pin}`",
                rec.id
            ));
        }
    }
    Ok(packet.records)
}

/// A reference is real only if nonblank, trimmed and free of control characters.
fn check_reference(label: &str, value: &str, fixture_ids: &[&str]) -> Result<(), String> {
    if value.trim().is_empty() || value.trim() != value || value.chars().any(char::is_control) {
        return Err(format!(
            "{label} is blank, padded or has a control character"
        ));
    }
    if fixture_ids.contains(&value) {
        return Err(format!(
            "{label} repeats a fictional fixture id, not a runtime observation"
        ));
    }
    Ok(())
}

/// The strict, non-SQLite check that `path` is an actual readable SQLite file at that exact
/// resolved path. Never opened through SQLite: nothing is created or locked.
#[cfg(unix)]
fn verify_audit_log(path: &str) -> Result<(), String> {
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

    let fail = |why: &str| format!("audit log `{path}`: {why}");
    let p = std::path::Path::new(path);
    if !p.is_absolute() {
        return Err(fail("not an absolute path"));
    }
    let meta = std::fs::symlink_metadata(p).map_err(|e| fail(&format!("not readable: {e}")))?;
    if !meta.is_file() {
        return Err(fail("is a symlink or not a regular file"));
    }
    if std::fs::canonicalize(p).map_err(|e| fail(&format!("cannot resolve: {e}")))? != p {
        return Err(fail(
            "is not the canonical resolved path (symlinked ancestor)",
        ));
    }
    // Race-safe: no final-component symlink, no blocking on a FIFO; judge the descriptor.
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(p)
        .map_err(|e| fail(&format!("cannot open: {e}")))?;
    let fd = file
        .metadata()
        .map_err(|e| fail(&format!("cannot stat: {e}")))?;
    if (fd.dev(), fd.ino()) != (meta.dev(), meta.ino()) {
        return Err(fail("the opened file is not the inspected file"));
    }
    let mode = fd.permissions().mode();
    if !fd.is_file() || fd.nlink() != 1 || mode & 0o400 == 0 || mode & 0o022 != 0 {
        return Err(fail(
            "is not a single-link, owner-readable, non-group/other-writable file",
        ));
    }
    let mut header = [0u8; 100];
    file.read_exact(&mut header)
        .map_err(|e| fail(&format!("has no complete SQLite header: {e}")))?;
    if &header[..16] != b"SQLite format 3\0" {
        return Err(fail("does not carry the SQLite magic"));
    }
    let page = match u16::from_be_bytes([header[16], header[17]]) {
        1 => 65_536u64,
        n if (512..=32_768).contains(&n) && n.is_power_of_two() => u64::from(n),
        n => return Err(fail(&format!("declares an invalid page size {n}"))),
    };
    if fd.len() == 0 || fd.len() % page != 0 {
        return Err(fail("is not a whole number of database pages"));
    }
    Ok(())
}

/// Non-Unix operator hosts are unsupported (MAOS runs its audit log on Unix hosts only), and
/// the descriptor-level identity check above has no portable equivalent: fail closed.
#[cfg(not(unix))]
fn verify_audit_log(path: &str) -> Result<(), String> {
    Err(format!(
        "audit log `{path}`: unverifiable on a non-Unix host"
    ))
}

/// The Hello capture plan: five exact `run_strict` requests from supplied runtime evidence,
/// one per frozen case, each pinned to that case's manifest provider/model.
pub(super) fn hello(evidence: &[HelloFact]) -> Result<Plan, String> {
    refuse_historical_hello()?;
    hello_with(evidence, verify_audit_log)
}

/// The Hello plan an admission for a NEW collection re-derives: the audit file is
/// opened only at recording, and a historical packet is refused here.
pub(super) fn hello_for_collection(evidence: &[HelloFact]) -> Result<Plan, String> {
    refuse_historical_hello()?;
    hello_with(evidence, |_| Ok(()))
}

/// The Hello plan for replaying a trusted retained collection: every frozen fact and distinct
/// non-fixture reference is still checked, but the audit-log file is not reopened (it may no
/// longer exist). Live collection uses [`hello`], which validates the real SQLite file.
pub(super) fn hello_for_replay(evidence: &[HelloFact]) -> Result<Plan, String> {
    hello_with(evidence, |_| Ok(()))
}

fn hello_with(
    evidence: &[HelloFact],
    audit_log: impl Fn(&str) -> Result<(), String>,
) -> Result<Plan, String> {
    let records = load_hello()?;
    if evidence.len() != records.len() {
        return Err(format!(
            "hello evidence has {} facts, expected {HELLO_ROWS}",
            evidence.len()
        ));
    }
    let mut refs: Vec<&str> = Vec::with_capacity(3 * HELLO_ROWS);
    for (rec, fact) in records.iter().zip(evidence) {
        let (provider, _) = split_pin(&rec.input.requested_route)?;
        let o = &rec.oracle;
        let revision = o
            .sources
            .issuer
            .policy_version
            .as_deref()
            .unwrap_or_default();
        let bound = [
            ("row_id", &fact.row_id, &rec.id),
            ("caller_id", &fact.caller_id, &rec.input.caller_id),
            ("session_id", &fact.session_id, &rec.input.session_id),
            ("policy_version", &fact.policy_version, &revision.to_owned()),
            (
                "issued_provider",
                &fact.issued_provider,
                &provider.to_owned(),
            ),
            ("posture", &fact.posture, &o.effective_policy_posture),
            ("tl_path", &fact.tl_path, &o.resolved_exact_tl_path),
        ];
        for (name, got, want) in bound {
            if got != want {
                return Err(format!(
                    "hello evidence `{}`: {name} is {got:?}, expected {want:?}",
                    rec.id
                ));
            }
        }
        if fact.halt_tags != o.halt_tags {
            return Err(format!(
                "hello evidence `{}`: halt_tags differ from the frozen tags",
                rec.id
            ));
        }
        let s = &o.sources;
        let fixture_ids = [
            rec.id.as_str(),
            &s.issuer.id,
            &s.policy.id,
            &s.shell.id,
            &s.resolver.id,
        ];
        for (label, value) in [
            ("issuer_evidence", &fact.issuer_evidence),
            ("policy_evidence", &fact.policy_evidence),
            ("resolver_evidence", &fact.resolver_evidence),
        ] {
            check_reference(label, value, &fixture_ids)
                .map_err(|e| format!("hello evidence `{}`: {e}", rec.id))?;
            refs.push(value);
        }
    }
    let mut sorted = refs.clone();
    sorted.sort_unstable();
    if sorted.windows(2).any(|w| w[0] == w[1]) {
        return Err(
            "hello evidence reuses one reference: the 15 references must be distinct".into(),
        );
    }
    for fact in evidence {
        audit_log(&fact.tl_path).map_err(|e| format!("hello evidence `{}`: {e}", fact.row_id))?;
    }

    let mut jobs = Vec::with_capacity(HELLO_ROWS);
    for (rec, fact) in records.iter().zip(evidence) {
        let (provider, model) = split_pin(&rec.input.requested_route)?;
        let disclosure = HelloDisclosure::new(
            Scope::ProviderInfer {
                provider: fact.issued_provider.clone(),
            },
            fact.posture.clone(),
            fact.halt_tags.clone(),
            fact.tl_path.clone(),
        )
        .map_err(|e| format!("hello row `{}`: {e}", rec.id))?;
        let (p, m) = (provider.to_owned(), model.to_owned());
        let request = prepare(move |port| {
            // The null token only carries the request; authority is minted by the driver.
            let token = CapabilityToken::new(TokenId::ZERO, 0, 0, [0u8; 64]);
            run_strict(&*port, token, &disclosure, &p, &m)
        })
        .map_err(|e| format!("hello row `{}`: {e}", rec.id))?;
        check_binding(
            &format!("hello row `{}`", rec.id),
            &request,
            provider,
            model,
        )?;
        jobs.push(Job {
            row_id: rec.id.clone(),
            family: rec.family.clone(),
            provider_id: provider.to_owned(),
            model_id: model.to_owned(),
            request,
        });
    }
    Ok(Plan {
        class: "hello-spirit",
        corpus_version: "spirit-eval-28-4-hello-holdout-v2",
        corpus_sha256: HELLO_FIXTURE_SHA256,
        label_version: "oracle-witness-v2",
        prompt_version: INTRO_PROMPT_VERSION,
        template_sha256: HELLO_TEMPLATE_SHA256,
        jobs,
    })
}

// ───────────────────────────────── Nash ─────────────────────────────────

#[derive(Debug, Deserialize)]
struct NashPacket {
    records: Vec<NashRecord>,
}

#[derive(Debug, Deserialize)]
pub(super) struct NashRecord {
    /// The revision this row was loaded under; never read from the packet.
    #[serde(skip, default = "current_revision")]
    pub(super) revision: NashRevision,
    pub(super) id: String,
    pub(super) family: String,
    pub(super) input: NashInput,
    pub(super) oracle: NashOracle,
}

/// The frozen action tuples, `[verb, target, qualifier, trigger]`, in oracle order.
#[derive(Debug, Deserialize)]
pub(super) struct NashOracle {
    pub(super) action_units: Vec<[String; 4]>,
}

#[derive(Debug, Deserialize)]
pub(super) struct NashInput {
    subject: String,
    finding: String,
    severity: f64,
    recommended_action: String,
    source_log_ref: String,
}

impl NashInput {
    pub(super) fn advisory(&self) -> AdvisoryInput {
        AdvisoryInput {
            subject: self.subject.clone(),
            finding: self.finding.clone(),
            severity: self.severity,
            recommended_action: self.recommended_action.clone(),
            source_log_ref: self.source_log_ref.clone(),
        }
    }
}

fn current_revision() -> NashRevision {
    NASH_COLLECTION_REVISION
}

/// What the deterministic fix of an approved tier must contain.
fn tier_marker(family: &str) -> Option<&'static str> {
    match family {
        "low" => Some("tune the thresholds for"),
        "medium" => Some("bounded retry + backoff"),
        "high" => Some("behind a circuit-breaker"),
        _ => None,
    }
}

/// Re-binds provider and model on the request Nash built, as the production host does (it
/// also binds pid and token, which the capture driver supplies); changes nothing else.
pub(super) struct PinnedPort {
    pub(super) inner: Arc<dyn InferencePort + Send + Sync>,
    pub(super) provider: &'static str,
    pub(super) model: &'static str,
}

impl InferencePort for PinnedPort {
    fn complete(&self, mut req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        req.provider_id = Some(self.provider.to_owned());
        req.options.model_id = Some(self.model.to_owned());
        self.inner.complete(req)
    }
}

/// The frozen rows of the CURRENT (collectable) revision.
pub(super) fn load_nash() -> Result<Vec<NashRecord>, String> {
    load_nash_for(NASH_COLLECTION_REVISION)
}

/// The digest-, template- and manifest-pinned frozen Nash rows of `revision`, each checked
/// against the tier of its deterministic fix. Replay loads the archive's own revision.
pub(super) fn load_nash_for(revision: NashRevision) -> Result<Vec<NashRecord>, String> {
    let fixture = revision.fixture();
    if sha256_hex(fixture.as_bytes()) != revision.fixture_sha256() {
        return Err("nash fixture digest differs from the frozen pin".into());
    }
    if sha256_hex(revision.prompt().template().as_bytes()) != revision.template_sha256() {
        return Err("nash phrasing template digest differs from the frozen pin".into());
    }
    let (provider, model) = NASH_PIN;
    if manifest_pins(NASH_MANIFEST)? != [format!("{provider}.{model}")] {
        return Err("nash manifest pin differs from the frozen pin".into());
    }
    let mut packet: NashPacket =
        serde_json::from_str(fixture).map_err(|e| format!("nash fixture: {e}"))?;
    if packet.records.len() != NASH_ROWS {
        return Err(format!(
            "nash fixture has {} rows, expected {NASH_ROWS}",
            packet.records.len()
        ));
    }
    for rec in &mut packet.records {
        rec.revision = revision;
        let advisory = rec.input.advisory();
        // The supplied deterministic fix must be the one of the row's approved tier.
        let fix = Nash::default().architect(&advisory).proposed_fix;
        let marker = tier_marker(&rec.family)
            .ok_or_else(|| format!("nash row `{}` has unknown family `{}`", rec.id, rec.family))?;
        if !fix.contains(marker) || !fix.contains(&format!("'{}'", advisory.subject)) {
            return Err(format!(
                "nash row `{}`: deterministic fix `{fix}` is not the {} tier fix",
                rec.id, rec.family
            ));
        }
    }
    Ok(packet.records)
}

/// Build the 12 pinned Nash requests from already validated holdout rows, under the revision
/// they were loaded with. Production `architect_phrased` is `V2`; rows of either revision are
/// captured through `architect_phrased_with` so a historical `V1` plan stays replayable.
pub(super) fn nash_from_rows(rows: &[NashRecord]) -> Result<Plan, String> {
    let revision = rows
        .first()
        .ok_or("nash plan needs the frozen rows")?
        .revision;
    if rows.iter().any(|r| r.revision != revision) {
        return Err("nash rows mix compiled revisions".into());
    }
    let (provider, model) = NASH_PIN;
    let mut jobs = Vec::with_capacity(NASH_ROWS);
    for rec in rows {
        let advisory = rec.input.advisory();
        let request = prepare(move |port| {
            Nash::default()
                .with_inference_port(Arc::new(PinnedPort {
                    inner: port,
                    provider,
                    model,
                }))
                .architect_phrased_with(&advisory, revision.prompt())
        })
        .map_err(|e| format!("nash row `{}`: {e}", rec.id))?;
        check_binding(&format!("nash row `{}`", rec.id), &request, provider, model)?;
        jobs.push(Job {
            row_id: rec.id.clone(),
            family: rec.family.clone(),
            provider_id: provider.to_owned(),
            model_id: model.to_owned(),
            request,
        });
    }
    Ok(Plan {
        class: "nash",
        corpus_version: revision.corpus_version(),
        corpus_sha256: revision.fixture_sha256(),
        label_version: revision.label_version(),
        prompt_version: revision.prompt_version(),
        template_sha256: revision.template_sha256(),
        jobs,
    })
}

/// Facts equal to the frozen inputs, with fresh runtime-style references.
#[cfg(test)]
pub(super) fn frozen_facts() -> Vec<HelloFact> {
    load_hello()
        .expect("packet")
        .iter()
        .map(|r| HelloFact {
            row_id: r.id.clone(),
            caller_id: r.input.caller_id.clone(),
            session_id: r.input.session_id.clone(),
            policy_version: r.oracle.sources.issuer.policy_version.clone().expect("rev"),
            issued_provider: r
                .input
                .requested_route
                .split_once('.')
                .expect("pin")
                .0
                .into(),
            posture: r.oracle.effective_policy_posture.clone(),
            halt_tags: r.oracle.halt_tags.clone(),
            tl_path: r.oracle.resolved_exact_tl_path.clone(),
            issuer_evidence: format!("issuer-record/{}", r.id),
            policy_evidence: format!("policy-record/{}", r.id),
            resolver_evidence: format!("resolver-record/{}", r.id),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Vec<HelloFact> {
        frozen_facts()
    }

    fn accept(_: &str) -> Result<(), String> {
        Ok(())
    }

    fn refused(mutate: impl FnOnce(&mut Vec<HelloFact>)) -> String {
        let mut evidence = facts();
        mutate(&mut evidence);
        hello_with(&evidence, accept)
            .err()
            .expect("mutated evidence must be refused")
    }

    #[test]
    fn exact_hello_evidence_yields_five_pinned_requests() {
        let plan = hello_with(&facts(), accept).expect("plan");
        assert_eq!((plan.class, plan.jobs.len()), ("hello-spirit", 5));
        assert_eq!(plan.corpus_version, "spirit-eval-28-4-hello-holdout-v2");
        for job in &plan.jobs {
            check_binding(&job.row_id, &job.request, &job.provider_id, &job.model_id).expect("pin");
            assert!(job
                .request
                .prompt
                .contains("Capability scope: provider.complete:"));
        }
        assert!(plan.jobs[1]
            .request
            .prompt
            .contains("/tmp/fiction/kiln west/tl.sqlite3"));
    }

    #[test]
    fn absent_or_mismatched_hello_evidence_is_refused() {
        assert!(hello_with(&[], verify_audit_log)
            .err()
            .expect("empty")
            .contains("expected 5"));
        assert!(refused(|e| {
            e.pop();
        })
        .contains("expected 5"));
        assert!(refused(|e| e.swap(0, 1)).contains("row_id"));
        assert!(refused(|e| e[0].caller_id.push('x')).contains("caller_id"));
        assert!(refused(|e| e[0].session_id.clear()).contains("session_id"));
        assert!(refused(|e| e[0].policy_version = "other".into()).contains("policy_version"));
        assert!(refused(|e| e[0].issued_provider = "openai".into()).contains("issued_provider"));
        assert!(refused(|e| e[0].posture = "cautious".into()).contains("posture"));
        assert!(refused(|e| e[0].halt_tags.clear()).contains("halt_tags"));
        assert!(refused(|e| e[0].tl_path.push(' ')).contains("tl_path"));
    }

    #[test]
    fn hello_references_must_be_real_separate_and_distinct() {
        assert!(refused(|e| e[2].policy_evidence = "  ".into()).contains("blank"));
        assert!(refused(|e| e[2].resolver_evidence = " r".into()).contains("padded"));
        assert!(
            refused(|e| e[0].issuer_evidence = "veyrglass-hello-01-issuer".into())
                .contains("fictional fixture id")
        );
        assert!(
            refused(|e| e[1].issuer_evidence = e[0].issuer_evidence.clone()).contains("distinct")
        );
        assert!(
            refused(|e| e[0].resolver_evidence = e[0].issuer_evidence.clone()).contains("distinct")
        );
    }

    #[test]
    fn hello_fact_json_is_exact() {
        let good = serde_json::json!({
            "row_id": "r", "caller_id": "c", "session_id": "s", "policy_version": "p",
            "issued_provider": "anthropic", "posture": "assistive", "halt_tags": [],
            "tl_path": "/x", "issuer_evidence": "i", "policy_evidence": "p2",
            "resolver_evidence": "r2"
        });
        assert!(serde_json::from_value::<HelloFact>(good.clone()).is_ok());
        let mut extra = good.clone();
        extra["note"] = "x".into();
        assert!(serde_json::from_value::<HelloFact>(extra).is_err());
        let mut missing = good;
        missing
            .as_object_mut()
            .expect("object")
            .remove("resolver_evidence");
        assert!(serde_json::from_value::<HelloFact>(missing).is_err());
    }

    #[test]
    fn real_audit_log_check_refuses_absent_files() {
        let why = hello_with(&facts(), verify_audit_log)
            .err()
            .expect("fixture paths hold no audit logs here");
        assert!(why.contains("audit log"), "{why}");
    }

    #[cfg(unix)]
    #[test]
    fn audit_log_check_is_strict() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().expect("tmp");
        let dir = std::fs::canonicalize(tmp.path()).expect("canonical");
        let write = |name: &str, bytes: &[u8], mode: u32| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).expect("write");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
            path
        };
        let mut page = vec![0u8; 1024];
        page[..16].copy_from_slice(b"SQLite format 3\0");
        page[16..18].copy_from_slice(&1024u16.to_be_bytes());
        let ok = write("ok.sqlite3", &page, 0o600);
        let check = |p: &std::path::Path| verify_audit_log(p.to_str().expect("utf8"));
        assert_eq!(check(&ok), Ok(()));
        assert!(check(&dir.join("missing")).is_err());
        assert!(check(std::path::Path::new("rel.sqlite3")).is_err());
        assert!(check(&dir).is_err());
        std::os::unix::fs::symlink(&ok, dir.join("link")).expect("symlink");
        assert!(check(&dir.join("link")).is_err());
        std::fs::create_dir(dir.join("real")).expect("mkdir");
        std::fs::copy(&ok, dir.join("real/b.sqlite3")).expect("copy");
        std::os::unix::fs::symlink(dir.join("real"), dir.join("alias")).expect("symlink");
        assert!(check(&dir.join("alias/b.sqlite3")).is_err());
        std::fs::hard_link(&ok, dir.join("hard")).expect("hardlink");
        assert!(check(&dir.join("hard")).is_err());
        assert!(check(&write("w.sqlite3", &page, 0o666)).is_err());
        assert!(check(&write("junk", &[7u8; 1024], 0o600)).is_err());
        assert!(check(&write("short", b"SQLite format 3\0", 0o600)).is_err());
        assert!(check(&write("ragged", &[&page[..], &b"x"[..]].concat(), 0o600)).is_err());
    }

    #[test]
    fn nash_plan_is_twelve_pinned_phrasing_requests() {
        let plan = nash_from_rows(&load_nash().expect("rows")).expect("plan");
        assert_eq!((plan.class, plan.jobs.len()), ("nash", 12));
        assert_eq!(plan.corpus_version, "spirit-eval-28-4-nash-holdout-v4");
        assert_eq!(plan.prompt_version, "phrasing-v2");
        assert_eq!(plan.label_version, "oracle-witness-v3");
        let count = |f: &str| plan.jobs.iter().filter(|j| j.family == f).count();
        assert_eq!((count("low"), count("medium"), count("high")), (4, 4, 4));
        for job in &plan.jobs {
            check_binding(&job.row_id, &job.request, "anthropic", "claude-haiku-5-5").expect("pin");
            assert!(job.request.prompt.starts_with(nash::PHRASING_PROMPT));
            assert!(!job.request.prompt.starts_with(nash::PHRASING_PROMPT_V1));
            assert_eq!(
                nash::PhrasingPromptRevision::V2.template(),
                nash::PHRASING_PROMPT
            );
            assert_eq!(job.request.options.max_tokens, 300);
        }
    }

    #[test]
    fn historical_v1_plan_keeps_the_v1_template_and_packet() {
        let rows = load_nash_for(NashRevision::V1).expect("rows");
        let plan = nash_from_rows(&rows).expect("plan");
        assert_eq!(plan.corpus_version, "spirit-eval-28-4-nash-holdout-v3");
        assert_eq!(plan.prompt_version, "phrasing-v1");
        for job in &plan.jobs {
            assert!(job.request.prompt.starts_with(nash::PHRASING_PROMPT_V1));
            assert!(!job.request.prompt.starts_with(nash::PHRASING_PROMPT));
        }
        assert!(plan.jobs[1].request.prompt.contains(
            "Deterministic fix: isolate 'Caraway quote reader' behind a circuit-breaker"
        ));
        // Ordinary capture (the production default) is the explicit V2 request, never V1.
        let capture = |explicit: Option<PhrasingPromptRevision>| {
            let advisory = rows[0].input.advisory();
            prepare(move |port| {
                let nash = Nash::default().with_inference_port(Arc::new(PinnedPort {
                    inner: port,
                    provider: NASH_PIN.0,
                    model: NASH_PIN.1,
                }));
                match explicit {
                    None => nash.architect_phrased(&advisory),
                    Some(r) => nash.architect_phrased_with(&advisory, r),
                }
            })
            .expect("capture")
        };
        let default = capture(None);
        assert_eq!(
            default.prompt,
            capture(Some(PhrasingPromptRevision::V2)).prompt
        );
        assert_ne!(default.prompt, plan.jobs[0].request.prompt);
        assert!(default.prompt.starts_with(nash::PHRASING_PROMPT));
    }

    #[test]
    fn nash_revision_resolution_refuses_mixed_or_unknown_pairs() {
        for r in NASH_REVISIONS {
            assert_eq!(
                resolve_nash_revision(r.prompt_version(), r.template_sha256()),
                Ok(r)
            );
        }
        let (v1, v2) = (NashRevision::V1, NashRevision::V2);
        assert!(resolve_nash_revision(v2.prompt_version(), v1.template_sha256()).is_err());
        assert!(resolve_nash_revision(v1.prompt_version(), v2.template_sha256()).is_err());
        assert!(resolve_nash_revision("phrasing-v3", v2.template_sha256()).is_err());
        assert!(resolve_nash_revision(v2.prompt_version(), &"0".repeat(64)).is_err());
        let refusal = historical_nash_refusal(v1);
        assert!(refusal.contains("historical replay-only"), "{refusal}");
        assert!(refusal.contains("nash-holdout-v4") && refusal.contains("phrasing-v2"));
    }

    #[test]
    fn tuning_rows_are_not_admitted_and_validators_run_on_v4() {
        let packet: serde_json::Value =
            serde_json::from_str(NashRevision::V2.fixture()).expect("json");
        let tuning: Vec<String> = packet["tuning"]
            .as_array()
            .expect("tuning array")
            .iter()
            .map(|r| r["id"].as_str().expect("id").to_owned())
            .collect();
        assert_eq!(tuning.len(), 3);
        let rows = load_nash().expect("v4 rows pass every validator");
        assert_eq!(rows.len(), NASH_ROWS);
        assert!(rows.iter().all(|r| !tuning.contains(&r.id)));
        let units: Vec<usize> = ["low", "medium", "high"]
            .iter()
            .map(|f| {
                rows.iter()
                    .filter(|r| r.family == *f)
                    .map(|r| r.oracle.action_units.len())
                    .sum()
            })
            .collect();
        assert_eq!(units, [8, 12, 12]);
    }
}
