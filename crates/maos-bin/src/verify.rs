#![forbid(unsafe_code)]

//! Story 25.1 — `maos verify [--offline] [--allow-skip <leg-id>]...`.
//!
//! One inventory of legs (I1–I14, the sandbox-escape corpus identity and
//! enforcement, the audit-bundle signature) is evaluated to completion, every
//! verdict is printed once, and the same list is signed into
//! `<MAOS_HOME>/verify/verify-report.json`. A leg that cannot run is SKIPPED
//! with a reason and fails the run unless its exact id was allowed on this
//! invocation. Nothing here touches the network: assets come from an installed
//! directory, observations come from isolated local exercises.
//!
//! # Leg ids (published for 25.2)
//!
//! | id | meaning | source | evidence command |
//! |---|---|---|---|
//! | `invariant.i1`..`invariant.i14` (except i9) | the 21-10 predicate over an observation measured from its production adapter | local exercise, isolated state | `maos verify --offline` |
//! | `claim.hole4.publisher_pin` | a package re-signed by another key, with its registry-root ledger rewritten to match, is refused `installed_publisher_mismatch` by the production boot rule over a scratch registry root; the Host's own pins file is reported, not judged (Story 35.6) | local exercise, scratch registry root and pins | `maos verify --offline` |
//! | `claim.hole1.outbound` | an undeclared private or loopback answer is refused with an `outbound_*` code on every outbound path: each HTTP class through `outbound_io::for_class` (and `registry_port`), each stream class through `VettedAddrs` vetting, over a fixture resolver defined in the leg, and the same answer is admitted once its exact endpoint is declared; the Host's declarations are counted per class, never judged (Story 35.3). Without `network` the HTTP classes run the domain rule only | local exercise, fixture resolver and scratch declarations; no connection is made | `maos verify --offline` |
//! | `claim.hole3.metering` | an unbudgeted Spirit under `budget_refusal = refuse` is refused by `BudgetGate::standing`, the router guard refuses a zero budget `budget_zero`, and `WorkerMeter::begin` refuses a Worker attempt of a subject the ledger already halted `budget_halted`, over a scratch ledger and policy; the Host's own policy is named, never judged, and under `warn` (the v1.2.0 default) the evidence says this Host does not refuse unbudgeted Spirits. Without `network` only `BudgetGate::standing` is run (Story 35.5) | local exercise, scratch ledger and policy | `maos verify --offline` |
//! | `claim.hole5.launch_parity` | the launch gate list that `maos preflight` and `maos-spirit validate --host` run and the one installed boot runs give the same `(outcome, code, warnings)` for an accepted package, an unanchored publisher, a component that does not compile and a package that is both, over a scratch kernel and registry root, with the production runner compile child where one can run beside this executable, else the runner's own `compile_check` in this process (the evidence says which); the Host's own packages are never judged, and the accepted witness stops at boot's supervisor step, so real admission is the corpus' (`launch_parity_35_7`). Without `network` and `wasm-host` only the order of the pin and budget gates is judged (Story 35.7) | local exercise, scratch kernel, registry root and pins | `maos verify --offline` |
//! | `claim.hole2.operator` | an off-host operator reaches the Host only with a verified per-request assertion: the production loader refuses `[host.remote_door]` without SSO (`host_config_remote_door_sso`), and the production TLS listener with the door handler in `RemoteAssertion` mode refuses a request carrying a bearer 400 `operator_bearer_offhost` (with or without an assertion) and one carrying no assertion 401 `operator_assertion_required`, over a loopback scratch listener, scratch certificate and scripted verifier; the Host's own table is never read, only its SSO state is reported; a build without online adapters reports the loader's `remote_door_unsupported_build` refusal instead (Story 35.9) | local exercise, loopback TLS | `maos verify --offline` |
//! | `invariant.i9` | kernel-state scan counts | build-time install record (`i9/i9-scan-record.json`, digest pinned in the binary); not re-scanned on the host | `maos verify --offline` |
//! | `corpus.inventory` | the shipped escape corpus is exactly the pinned 24 executable scenarios plus the named withdrawal | installed assets, digest pinned | same |
//! | `corpus.enforcement` | each executable scenario is blocked inside verified T3 | confined T3 substrate (runtime, signed image lock, probe asset) | same |
//! | `audit.bundle` | the configured local audit export verifies under the local exporter identity | local export | same |
//!
//! Verdicts: `PASS`, `FAIL` (a predicate violation or a modified asset or a
//! bad signature), `SKIPPED` (evidence could not be measured; never a pass).
//! The report signature covers `maos.verify-report.v1\0 || canonical(payload)`
//! under the configured local audit signer (a distinct signature context from
//! audit bundles). Trust comes from the independently provisioned public key.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::effective_settings::EffectiveSettings;
use crate::verify_corpus;
use crate::verify_exercises::{self as exercises, I9_ID};

pub const REPORT_SCHEMA: &str = "maos.verify-report.v1";
/// Signature context: bytes prepended to the canonical payload before signing.
const REPORT_CONTEXT: &[u8] = b"maos.verify-report.v1\0";
const REPORT_FILE: &str = "verify-report.json";

pub const EXIT_OK: i32 = 0;
pub const EXIT_VERDICT: i32 = 1;
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_REPORT: i32 = 3;
/// The Host file named by `--config` was refused (the same exit `maos serve` gives, ADR-071 §4).
pub const EXIT_CONFIG: i32 = 78;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail,
    Skipped,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::Skipped => "SKIPPED",
        }
    }
}

/// One leg's outcome.
pub struct Leg {
    pub id: &'static str,
    pub title: &'static str,
    pub verdict: Verdict,
    pub source: &'static str,
    pub limit: &'static str,
    pub evidence: String,
    /// Why the leg failed or was skipped.
    pub reason: Option<String>,
    pub allowed: bool,
}

impl Leg {
    pub(crate) fn pass(
        id: &'static str,
        title: &'static str,
        source: &'static str,
        limit: &'static str,
        evidence: String,
    ) -> Self {
        Self::new(id, title, Verdict::Pass, source, limit, evidence, None)
    }

    pub(crate) fn fail(
        id: &'static str,
        title: &'static str,
        source: &'static str,
        limit: &'static str,
        reason: String,
    ) -> Self {
        Self::new(
            id,
            title,
            Verdict::Fail,
            source,
            limit,
            String::new(),
            Some(reason),
        )
    }

    pub(crate) fn skipped(
        id: &'static str,
        title: &'static str,
        source: &'static str,
        limit: &'static str,
        reason: String,
    ) -> Self {
        Self::new(
            id,
            title,
            Verdict::Skipped,
            source,
            limit,
            String::new(),
            Some(reason),
        )
    }

    fn new(
        id: &'static str,
        title: &'static str,
        verdict: Verdict,
        source: &'static str,
        limit: &'static str,
        evidence: String,
        reason: Option<String>,
    ) -> Self {
        Self {
            id,
            title,
            verdict,
            source,
            limit,
            evidence,
            reason,
            allowed: false,
        }
    }

    fn json(&self) -> Value {
        let mut leg = json!({
            "id": self.id,
            "title": self.title,
            "verdict": self.verdict.as_str(),
            "source": self.source,
            "limit": self.limit,
            "evidence": self.evidence,
            "allowed": self.allowed,
        });
        if let Some(reason) = &self.reason {
            leg["reason"] = json!(reason);
        }
        leg
    }
}

/// Every leg id in report order. The report, stdout and the tests read this.
pub fn leg_ids() -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = exercises::SPECS.iter().map(|s| s.id).collect();
    let at = ids
        .iter()
        .position(|id| *id == "invariant.i10")
        .unwrap_or(ids.len());
    ids.insert(at, I9_ID);
    ids.extend([
        verify_corpus::INVENTORY_ID,
        verify_corpus::ENFORCEMENT_ID,
        AUDIT_ID,
    ]);
    ids
}

pub const AUDIT_ID: &str = "audit.bundle";
const AUDIT_TITLE: &str = "audit export signature";
const AUDIT_SOURCE: &str = "local audit export verified with sealed_export::verify_bundle";
const AUDIT_LIMIT: &str = "the configured export only; a missing export is SKIPPED, never replaced by a fresh sample; the bundle's own attester key is not trusted";

#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    pub offline: bool,
    pub allow: Vec<String>,
    /// `--config <host.toml>`: resolve the effective settings the way `maos serve` does for this
    /// file. Without it the settings are the process environment alone.
    pub config: Option<PathBuf>,
}

pub const USAGE: &str = "usage: maos verify [--offline] [--config <host.toml>] [--allow-skip <leg-id>]...  (leg ids: see `maos verify --list`)";

/// Parse argv after the verb. `Ok(None)` means `--list` was handled.
pub fn parse_args(args: &[String]) -> Result<Option<Args>, String> {
    let ids = leg_ids();
    let (mut offline, mut allow, mut config) = (false, Vec::new(), None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let value = match arg.as_str() {
            "--offline" => {
                offline = true;
                continue;
            }
            "--config" => {
                let path = it
                    .next()
                    .ok_or_else(|| "--config requires a Host file path".to_string())?;
                config = Some(PathBuf::from(path));
                continue;
            }
            "--list" => {
                for id in &ids {
                    println!("{id}");
                }
                return Ok(None);
            }
            "--allow-skip" => it
                .next()
                .cloned()
                .ok_or_else(|| "--allow-skip requires a leg id".to_string())?,
            other => match other.strip_prefix("--allow-skip=") {
                Some(value) => value.to_string(),
                None => match other.strip_prefix("--config=") {
                    Some(path) => {
                        config = Some(PathBuf::from(path));
                        continue;
                    }
                    None => return Err(format!("unknown argument '{other}'")),
                },
            },
        };
        if !ids.contains(&value.as_str()) {
            return Err(format!("'{value}' is not a leg id"));
        }
        if !allow.contains(&value) {
            allow.push(value);
        }
    }
    Ok(Some(Args {
        offline,
        allow,
        config,
    }))
}

/// The effective Host settings the legs read: with `--config`, the process environment filled by
/// the Host file exactly as `maos serve` fills it (`HostConfig::effective_settings`); without it,
/// the process environment alone. A Host file that fails `HostConfig::load` is refused here too;
/// `serve`'s older-file reconciliation (`reconcile_older_files`) does not run in `verify`.
fn resolve_settings(config: Option<&Path>) -> Result<EffectiveSettings, String> {
    let env = EffectiveSettings::from_process();
    let Some(path) = config else {
        return Ok(env);
    };
    #[cfg(feature = "network")]
    {
        crate::host_config::HostConfig::load(path)
            .map(|file| {
                if let Some(exposure) = file.exposure() {
                    eprintln!("maos verify: {}", exposure.line());
                }
                file.effective_settings(env)
            })
            .map_err(|error| error.to_string())
    }
    #[cfg(not(feature = "network"))]
    {
        let _ = (path, env);
        Err("--config needs a build with the network feature (this build has no Host file)".into())
    }
}

/// Entry for both dispatchers. Runs on a dedicated thread so it never nests a
/// runtime inside the network build's `#[tokio::main]`.
pub fn run_main(args: &[String]) -> i32 {
    let args = match parse_args(args) {
        Ok(Some(args)) => args,
        Ok(None) => return EXIT_OK,
        Err(message) => {
            eprintln!("maos verify: {message}\n{USAGE}");
            return EXIT_USAGE;
        }
    };
    let settings = match resolve_settings(args.config.as_deref()) {
        Ok(settings) => settings,
        Err(message) => {
            eprintln!("maos verify: {message}");
            return EXIT_CONFIG;
        }
    };
    let worker = std::thread::Builder::new()
        .name("maos-verify".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(move || run(&args, &settings));
    match worker.map(|handle| handle.join()) {
        Ok(Ok(code)) => code,
        _ => {
            eprintln!("maos verify: the verifier stopped unexpectedly; no report was published");
            EXIT_REPORT
        }
    }
}

fn run(args: &Args, settings: &EffectiveSettings) -> i32 {
    let home = match maos_domain::operator_door::maos_home() {
        Ok(Some(home)) => home,
        _ => {
            eprintln!("maos verify: no MAOS home directory to publish the report in");
            return EXIT_REPORT;
        }
    };
    let state = home.join("verify");
    if prepare_state_dir(&state).is_err() {
        eprintln!("maos verify: the report directory is not writable; no report was published");
        return EXIT_REPORT;
    }
    // A missing signer is a command failure, not an allowed skip.
    let seed = match maos_domain::audit_key::load_audit_key_seed(&None) {
        Ok(seed) => seed,
        Err(_) => {
            eprintln!(
                "maos verify: the local audit signer is unavailable (missing, insecure permissions or invalid); no report was published"
            );
            return EXIT_REPORT;
        }
    };
    let mut nonce = [0u8; 16];
    if getrandom::fill(&mut nonce).is_err() {
        eprintln!("maos verify: no entropy for the run id; no report was published");
        return EXIT_REPORT;
    }
    let run_id = hex::encode(nonce);
    let scratch = state.join(format!("scratch-{run_id}"));

    println!(
        "maos verify {} run {run_id} ({})",
        env!("CARGO_PKG_VERSION"),
        if args.offline { "offline" } else { "local" }
    );
    let legs = evaluate(&scratch, &home, &seed, &args.allow, settings);
    let _ = std::fs::remove_dir_all(&scratch);
    print_legs(&legs);

    let failed = legs.iter().any(|l| l.verdict == Verdict::Fail);
    let blocked = legs
        .iter()
        .any(|l| l.verdict == Verdict::Skipped && !l.allowed);
    let payload = payload(&run_id, args, &legs, !failed && !blocked);
    let public = maos_audit::sealed_export::derive_pubkey(&seed);
    let published = sign(&payload, &seed)
        .and_then(|signed| publish(&state, &run_id, &signed))
        .and_then(|path| {
            // Accept the report only after it verifies from disk under the
            // independently loaded signer identity.
            let bytes = std::fs::read(&path).map_err(|_| ReportError::Io)?;
            let read_back = verify_report(&bytes, &public)?;
            if read_back != payload {
                return Err(ReportError::Mismatch);
            }
            Ok(path)
        });
    let path = match published {
        Ok(path) => path,
        Err(error) => {
            eprintln!("maos verify: report not published: {error}");
            return EXIT_REPORT;
        }
    };
    let counts = |v: Verdict| legs.iter().filter(|l| l.verdict == v).count();
    println!(
        "result: {} ({} pass, {} fail, {} skipped of which {} allowed)",
        if failed || blocked { "FAIL" } else { "PASS" },
        counts(Verdict::Pass),
        counts(Verdict::Fail),
        counts(Verdict::Skipped),
        legs.iter().filter(|l| l.allowed).count()
    );
    println!("report: {}", path.display());
    println!("signer: {}", hex::encode(public));
    if failed || blocked {
        EXIT_VERDICT
    } else {
        EXIT_OK
    }
}

fn prepare_state_dir(state: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    // Created private; an existing directory keeps the operator's mode.
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(state)?;
    Ok(())
}

/// Evaluate every leg to completion, in `leg_ids()` order.
pub fn evaluate(
    scratch: &Path,
    home: &Path,
    seed: &[u8; 32],
    allow: &[String],
    settings: &EffectiveSettings,
) -> Vec<Leg> {
    let _ = std::fs::create_dir_all(scratch);
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let assets = verify_corpus::locate_assets();
    let mut legs = Vec::new();
    let mut corpus = None;
    for id in leg_ids() {
        let leg = if let Some(spec) = exercises::SPECS.iter().find(|s| s.id == id) {
            invariant_leg(spec, scratch, settings)
        } else if id == I9_ID {
            verify_corpus::i9_leg(assets.as_deref())
        } else if id == verify_corpus::INVENTORY_ID {
            // The validated scenarios flow on to enforcement; nothing is re-read.
            let (leg, verified) = verify_corpus::inventory_leg(assets.as_deref());
            corpus = verified;
            leg
        } else if id == verify_corpus::ENFORCEMENT_ID {
            verify_corpus::enforcement_leg(assets.as_deref(), corpus.as_ref(), scratch)
        } else {
            audit_leg(home, seed)
        };
        legs.push(leg);
    }
    std::panic::set_hook(previous_hook);
    for leg in &mut legs {
        leg.allowed = leg.verdict == Verdict::Skipped && allow.iter().any(|a| a == leg.id);
    }
    legs
}

fn invariant_leg(spec: &exercises::Spec, scratch: &Path, settings: &EffectiveSettings) -> Leg {
    let produced = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        (spec.produce)(scratch, settings)
    }));
    let source = spec.adapter;
    match produced {
        Ok(Ok(measured)) => match measured.judged {
            Ok(()) => Leg::pass(spec.id, spec.meaning, source, spec.limit, measured.evidence),
            Err(violation) => Leg::fail(
                spec.id,
                spec.meaning,
                source,
                spec.limit,
                format!("{}: {}", violation.invariant, violation.rule),
            ),
        },
        Ok(Err(exercises::Unavailable(reason))) => Leg::skipped(
            spec.id,
            spec.meaning,
            source,
            spec.limit,
            format!("observation unavailable: {reason}"),
        ),
        Err(_) => Leg::skipped(
            spec.id,
            spec.meaning,
            source,
            spec.limit,
            "observation unavailable: the exercise aborted".into(),
        ),
    }
}

fn audit_leg(home: &Path, seed: &[u8; 32]) -> Leg {
    use maos_audit::sealed_export::{verify_bundle, AuditBundle};
    let skip = |reason: &str| {
        Leg::skipped(
            AUDIT_ID,
            AUDIT_TITLE,
            AUDIT_SOURCE,
            AUDIT_LIMIT,
            reason.into(),
        )
    };
    let fail = |reason: &str| {
        Leg::fail(
            AUDIT_ID,
            AUDIT_TITLE,
            AUDIT_SOURCE,
            AUDIT_LIMIT,
            reason.into(),
        )
    };
    let path = match std::env::var_os("MAOS_VERIFY_AUDIT_BUNDLE").filter(|v| !v.is_empty()) {
        Some(path) => PathBuf::from(path),
        None => home.join("audit-export").join("audit-bundle.json"),
    };
    const MAX_BUNDLE: u64 = 256 * 1024 * 1024;
    let bytes = match std::fs::metadata(&path) {
        Ok(meta) if meta.is_file() && meta.len() <= MAX_BUNDLE => match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => return skip("the configured audit export cannot be read"),
        },
        Ok(_) => {
            return fail("the configured audit export is not a regular file within the size bound")
        }
        Err(_) => return skip("no audit export at the configured location"),
    };
    let bundle: AuditBundle = match serde_json::from_slice(&bytes) {
        Ok(bundle) => bundle,
        Err(_) => return fail("the audit export is not a valid bundle document"),
    };
    // The key is the local exporter identity, never the bundle's own key.
    let public = match &bundle.region {
        Some(tag) => match maos_domain::region::Region::canonicalize(tag) {
            Ok(region) => maos_audit::sealed_export::derive_region_pubkey(seed, &region),
            Err(_) => return fail("the audit export names an invalid region"),
        },
        None => maos_audit::sealed_export::derive_pubkey(seed),
    };
    match verify_bundle(&bundle, &public) {
        Ok(()) => Leg::pass(
            AUDIT_ID,
            AUDIT_TITLE,
            AUDIT_SOURCE,
            AUDIT_LIMIT,
            format!(
                "{} entries, export_seq {}, signature verified against the local exporter identity",
                bundle.entries.len(),
                bundle.freshness.export_seq
            ),
        ),
        Err(_) => {
            fail("the audit export signature does not verify under the local exporter identity")
        }
    }
}

fn print_legs(legs: &[Leg]) {
    for leg in legs {
        let verdict = if leg.allowed {
            "SKIPPED(allowed)"
        } else {
            leg.verdict.as_str()
        };
        println!("{verdict:<16} {:<22} {}", leg.id, leg.title);
        match (&leg.reason, leg.evidence.is_empty()) {
            (Some(reason), _) => println!("                 reason: {reason}"),
            (None, false) => println!("                 evidence: {}", leg.evidence),
            _ => {}
        }
        println!(
            "                 source: {}; limit: {}",
            leg.source, leg.limit
        );
    }
}

// ─── report ────────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq, Eq)]
pub enum ReportError {
    Io,
    Encode,
    Signature,
    Mismatch,
}

impl std::fmt::Display for ReportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Io => "the report could not be written or read back",
            Self::Encode => "the report could not be encoded",
            Self::Signature => "the report signature does not verify",
            Self::Mismatch => "the published report differs from the verdicts printed",
        })
    }
}

fn payload(run_id: &str, args: &Args, legs: &[Leg], passed: bool) -> Value {
    let mut allowances: Vec<&String> = args.allow.iter().collect();
    allowances.sort();
    json!({
        "schema": REPORT_SCHEMA,
        "run_id": run_id,
        "version": env!("CARGO_PKG_VERSION"),
        "posture": {
            "build": if cfg!(feature = "network") { "network" } else { "air-gap" },
            "offline": args.offline,
        },
        "allowances": allowances,
        "legs": legs.iter().map(Leg::json).collect::<Vec<_>>(),
        "result": if passed { "pass" } else { "fail" },
    })
}

/// The exact bytes the signature covers: the context, then the canonical
/// payload text exactly as it sits in the document.
fn signed_bytes(canonical_payload: &[u8]) -> Vec<u8> {
    let mut bytes = REPORT_CONTEXT.to_vec();
    bytes.extend_from_slice(canonical_payload);
    bytes
}

/// The signature block of a report document; nothing else may appear in it.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SignatureBlock {
    algorithm: String,
    context: String,
    public_key: String,
    signature: String,
}

/// The exact payload span and signature block of a report document laid out as
/// `{"payload":<object>,"signature":<block>}` and nothing else: any other
/// layout, unsigned extension or reordering is refused.
fn split_envelope(bytes: &[u8]) -> Option<(&[u8], SignatureBlock)> {
    const HEAD: &[u8] = br#"{"payload":"#;
    const MID: &[u8] = br#","signature":"#;
    let rest = bytes.strip_prefix(HEAD)?;
    if rest.first() != Some(&b'{') {
        return None;
    }
    let (mut depth, mut in_string, mut escaped, mut end) = (0usize, false, false, None);
    for (index, &byte) in rest.iter().enumerate() {
        if in_string {
            match (escaped, byte) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    end = Some(index + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    let (payload, tail) = rest.split_at(end?);
    let block = tail.strip_prefix(MID)?.strip_suffix(b"}")?;
    Some((payload, serde_json::from_slice(block).ok()?))
}

/// The signed report document for `payload`: the canonical payload text is
/// embedded verbatim, so the signed bytes are the document's payload bytes.
pub fn sign(payload: &Value, seed: &[u8; 32]) -> Result<Vec<u8>, ReportError> {
    let key = ring::signature::Ed25519KeyPair::from_seed_unchecked(seed)
        .map_err(|_| ReportError::Signature)?;
    let canonical =
        maos_audit::sealed_export::canonicalize_value(payload).map_err(|_| ReportError::Encode)?;
    let signature = key.sign(&signed_bytes(&canonical));
    use ring::signature::KeyPair;
    let block = json!({
        "algorithm": "Ed25519",
        "context": REPORT_SCHEMA,
        "public_key": hex::encode(key.public_key().as_ref()),
        "signature": hex::encode(signature.as_ref()),
    });
    let block = serde_json::to_vec(&block).map_err(|_| ReportError::Encode)?;
    let mut document = br#"{"payload":"#.to_vec();
    document.extend_from_slice(&canonical);
    document.extend_from_slice(br#","signature":"#);
    document.extend_from_slice(&block);
    document.push(b'}');
    Ok(document)
}

/// Verify a report document against an independently provisioned public key
/// and return its payload. The key inside the document is never trusted. The
/// signature is checked over the payload's exact bytes before the payload is
/// interpreted; the document may carry nothing but the payload and signature,
/// and the payload must be the canonical text that was signed (so duplicate
/// keys or any other re-encoding are refused).
pub fn verify_report(bytes: &[u8], expected_public: &[u8; 32]) -> Result<Value, ReportError> {
    let (raw, block) = split_envelope(bytes).ok_or(ReportError::Signature)?;
    if block.algorithm != "Ed25519"
        || block.context != REPORT_SCHEMA
        || block.public_key != hex::encode(expected_public)
    {
        return Err(ReportError::Signature);
    }
    let signature = hex::decode(&block.signature).map_err(|_| ReportError::Signature)?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, expected_public)
        .verify(&signed_bytes(raw), &signature)
        .map_err(|_| ReportError::Signature)?;
    // Authentic bytes; now interpret them, refusing anything that is not the
    // canonical encoding of what it parses to.
    let payload: Value = serde_json::from_slice(raw).map_err(|_| ReportError::Signature)?;
    let canonical =
        maos_audit::sealed_export::canonicalize_value(&payload).map_err(|_| ReportError::Encode)?;
    if canonical != raw || payload.get("schema").and_then(Value::as_str) != Some(REPORT_SCHEMA) {
        return Err(ReportError::Signature);
    }
    Ok(payload)
}

/// Write beside the destination and rename: the previous complete report
/// survives any failure, and the final name never holds a partial file.
fn publish(state: &Path, run_id: &str, document: &[u8]) -> Result<PathBuf, ReportError> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let temporary = state.join(format!(".{REPORT_FILE}.{run_id}.tmp"));
    let destination = state.join(REPORT_FILE);
    let written = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(document)?;
        file.sync_all()?;
        std::fs::rename(&temporary, &destination)?;
        std::fs::File::open(state)?.sync_all()
    })();
    match written {
        Ok(()) => Ok(destination),
        Err(_) => {
            let _ = std::fs::remove_file(&temporary);
            Err(ReportError::Io)
        }
    }
}
