//! Story 22-6 (ADR-072) — the rotation driver shared by the Host daemon (its 60 s policy task and
//! the `audit rotate` door verb) and `maosctl audit rotate` when no daemon answers.
//!
//! The Host never writes an unsigned segment: [`DaemonSealer`] signs with the operator audit
//! seed (region-derived when the Host has a region). With no key, rotation is refused with a
//! typed line and the live log keeps growing; logging never fails because of sealing.

use maos_audit::segment::{
    expected_pubkey, parse_manifest, seal_segment, verify_manifest_signature, SealParams,
};
use maos_domain::region::Region;
use maos_iac::adapter::transparency_log::{
    ExpiryOptions, ExpirySkip, RotationError, RotationOutcome, SealedSegment, SegmentSealRequest,
    SegmentSealer, TransparencyLogAdapter, NEW_SEGMENTS_PER_PASS,
};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const ENV_ROTATE_BYTES: &str = "MAOS_AUDIT_ROTATE_BYTES";
pub const ENV_ROTATE_DAYS: &str = "MAOS_AUDIT_ROTATE_DAYS";
pub const ENV_KEEP_DAYS: &str = "MAOS_AUDIT_KEEP_DAYS";
/// D-22-6-08 A defaults: 256 MiB, 30 days; expiry is off unless `audit_keep_days` is set.
pub const DEFAULT_ROTATE_BYTES: u64 = 256 * 1024 * 1024;
pub const DEFAULT_ROTATE_DAYS: u64 = 30;
/// The retention floor: nothing younger than this many days is ever expired (184, one constant
/// in `maos-iac`; the environment, the Host file and the library call all read it).
pub const KEEP_DAYS_FLOOR: u64 = maos_iac::adapter::transparency_log::KEEP_FLOOR_DAYS;

/// The rotation policy: three `[host]` keys, each registered as one environment name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RotationPolicy {
    pub rotate_bytes: u64,
    pub rotate_days: u64,
    /// `None` = no expiry: MAOS deletes no audit record.
    pub keep_days: Option<u64>,
}

impl Default for RotationPolicy {
    fn default() -> Self {
        Self {
            rotate_bytes: DEFAULT_ROTATE_BYTES,
            rotate_days: DEFAULT_ROTATE_DAYS,
            keep_days: None,
        }
    }
}

impl RotationPolicy {
    /// Parse one setting; the same rule serves the Host file and the environment.
    pub fn check(name: &str, value: &str) -> Result<u64, String> {
        let parsed: u64 = value
            .trim()
            .parse()
            .map_err(|_| format!("{name} = {value:?}: must be a positive whole number"))?;
        if parsed == 0 {
            return Err(format!("{name} = {value:?}: must be greater than zero"));
        }
        if name == ENV_KEEP_DAYS && parsed < KEEP_DAYS_FLOOR {
            return Err(format!(
                "{name} = {value:?}: below the retention floor of {KEEP_DAYS_FLOOR} days; set audit_keep_days to {KEEP_DAYS_FLOOR} or more, or leave it unset to keep every segment"
            ));
        }
        Ok(parsed)
    }

    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Self, String> {
        let mut policy = Self::default();
        if let Some(value) = get(ENV_ROTATE_BYTES).filter(|v| !v.is_empty()) {
            policy.rotate_bytes = Self::check(ENV_ROTATE_BYTES, &value)?;
        }
        if let Some(value) = get(ENV_ROTATE_DAYS).filter(|v| !v.is_empty()) {
            policy.rotate_days = Self::check(ENV_ROTATE_DAYS, &value)?;
        }
        if let Some(value) = get(ENV_KEEP_DAYS).filter(|v| !v.is_empty()) {
            policy.keep_days = Some(Self::check(ENV_KEEP_DAYS, &value)?);
        }
        Ok(policy)
    }

    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(&|name| std::env::var(name).ok())
    }
}

/// Signs a finished segment with the operator audit seed.
#[derive(Debug)]
pub struct DaemonSealer {
    seed: [u8; 32],
    region: Option<Region>,
    host: Option<String>,
}

impl DaemonSealer {
    pub fn new(seed: [u8; 32], region: Option<Region>, host: Option<String>) -> Self {
        Self { seed, region, host }
    }

    /// The sealer the Host would use: the operator audit key (`--audit-key` is not a daemon
    /// input; `MAOS_AUDIT_KEY`, then the default location) and the Host's home region.
    pub fn from_host() -> Result<Self, String> {
        let seed = maos_domain::audit_key::load_audit_key_seed(&None)
            .map_err(|error| format!("operator audit key unavailable: {error}"))?;
        let region = crate::subcommands::resolve_region_home()
            .map_err(|error| format!("invalid region config: {error}"))?;
        Ok(Self::new(seed, region, None))
    }
}

impl SegmentSealer for DaemonSealer {
    fn seal(&self, request: &SegmentSealRequest) -> Result<SealedSegment, String> {
        let params = SealParams {
            seq: request.seq,
            file_name: request.file_name.clone(),
            after_rowid: request.after_rowid,
            first_rowid: request.first_rowid,
            last_rowid: request.last_rowid,
            row_count: request.row_count,
            min_timestamp_ns: request.min_timestamp_ns,
            max_timestamp_ns: request.max_timestamp_ns,
            prev_manifest_sha256: request.prev_manifest_sha256.clone(),
            replaces_manifest: request.replaces_manifest.clone(),
            scrubbed_frame_ids: request.scrubbed_frame_ids.clone(),
            region: self.region.clone(),
            host: self.host.clone(),
        };
        seal_segment(&request.segment_path, &params, &self.seed)
            .map(|(manifest, manifest_sha256)| SealedSegment {
                manifest,
                manifest_sha256,
            })
            .map_err(|error| error.to_string())
    }

    /// The signature check of a manifest this Host's audit key signs, for the copy an expiry
    /// archives: the key is the one that signs for the region the manifest claims.
    fn verify_manifest(&self, manifest: &[u8]) -> Result<(), String> {
        let parsed = parse_manifest(manifest).map_err(|error| error.to_string())?;
        let key = expected_pubkey(&self.seed, parsed.region.as_deref())
            .map_err(|error| error.to_string())?;
        verify_manifest_signature(&parsed, &key).map_err(|error| error.to_string())
    }
}

/// Install the Host's sealer on `tl`. `Err` carries the typed refusal line; the log keeps growing.
pub fn install_sealer(tl: &TransparencyLogAdapter) -> Result<(), String> {
    let sealer = DaemonSealer::from_host()?;
    tl.install_segment_sealer(std::sync::Arc::new(sealer))
        .map_err(|error| error.to_string())
}

/// What one rotation pass did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RotationReport {
    pub outcome: Option<RotationOutcome>,
    pub expired: Vec<u64>,
    /// Why each segment that is due by age stayed: the skips of an expiry pass, or (for the
    /// manual verb, which does not expire) the outlook of [`explain_due`].
    pub skipped: Vec<(u64, ExpirySkip)>,
}

/// One line per segment that is due and stays.
#[must_use]
pub fn skip_lines(skipped: &[(u64, ExpirySkip)]) -> Vec<String> {
    skipped
        .iter()
        .filter(|(_, skip)| !matches!(skip, ExpirySkip::NotDue))
        .map(|(seq, skip)| format!("audit segment {seq} is due and stays: {}", skip.describe()))
        .collect()
}

/// Why each segment due by age under the policy would stay, read-only. `holds` are the
/// principals of the legal holds as the caller read them. Empty when `keep_days` is unset.
///
/// # Errors
/// The log cannot be read; the caller must say so rather than print nothing.
pub fn explain_due(
    tl: &TransparencyLogAdapter,
    policy: &RotationPolicy,
    holds: &Result<Vec<String>, String>,
) -> Result<Vec<(u64, ExpirySkip)>, RotationError> {
    match policy.keep_days {
        Some(days) => tl.kept_due_segments(days, now_ns(), holds),
        None => Ok(Vec::new()),
    }
}

impl RotationReport {
    pub fn to_json(&self) -> serde_json::Value {
        let (word, detail) = match &self.outcome {
            Some(RotationOutcome::Sealed(segment)) => (
                "sealed",
                serde_json::json!({
                    "seq": segment.seq,
                    "rows": segment.row_count,
                    "first_rowid": segment.first_rowid,
                    "last_rowid": segment.last_rowid,
                    "manifest_sha256": segment.manifest_sha256,
                }),
            ),
            Some(RotationOutcome::NothingToSeal { cut }) => {
                ("nothing_to_seal", serde_json::json!({ "cut": cut }))
            }
            Some(RotationOutcome::Deferred) => ("deferred", serde_json::Value::Null),
            None => ("not_due", serde_json::Value::Null),
        };
        let kept: Vec<_> = self
            .skipped
            .iter()
            .filter(|(_, skip)| !matches!(skip, ExpirySkip::NotDue))
            .map(|(seq, skip)| {
                serde_json::json!({"seq": seq, "reason": skip.word(), "detail": skip.describe()})
            })
            .collect();
        serde_json::json!({
            "outcome": word,
            "segment": detail,
            "expired_segments": self.expired,
            "segments_due_and_kept": kept,
            "terminal_code": 0,
        })
    }
}

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos() as u64)
}

/// One rotation pass. `force` seals everything the floors allow (the manual verb); otherwise
/// the policy decides. `floor` is the minimum committed cursor of every in-process tail
/// (`i64::MAX` when none). Expiry runs only when the policy sets `keep_days` and `expire` is set.
pub fn rotate_once(
    tl: &TransparencyLogAdapter,
    policy: &RotationPolicy,
    floor: i64,
    force: bool,
    expire: bool,
) -> Result<RotationReport, RotationError> {
    rotate_once_gated(tl, policy, floor, force, expire, None)
}

/// How long a segment must have been due, by a monotonic clock, before the Host's loop starts
/// its expiry: a step of the wall clock authorises nothing by itself.
pub const DUE_GATE_MIN_GAP: Duration = Duration::from_secs(3600);

/// The Host loop's guard on the wall clock: a segment is admitted to expiry only when it was due
/// on two checks at least [`DUE_GATE_MIN_GAP`] apart by this clock (`Instant`, which a step of
/// the wall clock does not move). The clock is injected so a test needs no hour of waiting.
pub struct DueGate {
    clock: Box<dyn Fn() -> Instant + Send + Sync>,
    min_gap: Duration,
    first_due: Mutex<HashMap<u64, Instant>>,
}

impl Default for DueGate {
    fn default() -> Self {
        Self::with_clock(Box::new(Instant::now), DUE_GATE_MIN_GAP)
    }
}

impl DueGate {
    pub fn with_clock(clock: Box<dyn Fn() -> Instant + Send + Sync>, min_gap: Duration) -> Self {
        Self {
            clock,
            min_gap,
            first_due: Mutex::new(HashMap::new()),
        }
    }

    /// Record this check and return the due seqs that have been due for `min_gap`. A seq that is
    /// not due now loses its first sighting: the two checks must both find it due.
    pub fn admit(&self, due: &[u64]) -> Vec<u64> {
        let now = (self.clock)();
        let mut seen = self
            .first_due
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        seen.retain(|seq, _| due.contains(seq));
        due.iter()
            .copied()
            .filter(|seq| {
                let first = *seen.entry(*seq).or_insert(now);
                now.saturating_duration_since(first) >= self.min_gap
            })
            .collect()
    }
}

/// [`rotate_once`] with the Host loop's guard on the wall clock: expiry starts only the segments
/// `gate` admits, and at most [`NEW_SEGMENTS_PER_PASS`] of them.
pub fn rotate_once_gated(
    tl: &TransparencyLogAdapter,
    policy: &RotationPolicy,
    floor: i64,
    force: bool,
    expire: bool,
    gate: Option<&DueGate>,
) -> Result<RotationReport, RotationError> {
    let now = now_ns();
    let cut = if force {
        Some(i64::MAX)
    } else {
        tl.rotation_due(Some(policy.rotate_bytes), Some(policy.rotate_days), now)?
    };
    let outcome = cut.map(|cut| tl.rotate_through(cut, floor)).transpose()?;
    let (expired, skipped) = match (expire, policy.keep_days) {
        (true, Some(days)) => {
            let admit = |due: &[u64]| gate.map_or_else(|| due.to_vec(), |g| g.admit(due));
            let options = ExpiryOptions {
                max_new: NEW_SEGMENTS_PER_PASS,
                admit: Some(&admit),
            };
            let report = tl.expire_segments_report_with(days, now, &options)?;
            if let Some(error) = report.refusal() {
                return Err(error);
            }
            (report.expired, report.skipped)
        }
        _ => (Vec::new(), Vec::new()),
    };
    Ok(RotationReport {
        outcome,
        expired,
        skipped,
    })
}
