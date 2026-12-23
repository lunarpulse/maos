//! Story 28.4 — Nash phrasing replay and scoring.
//!
//! Replays a trusted retained collection through the real `Nash::architect_phrased` and scores it
//! against the frozen PS-ops/2 oracle with a *separate*, digest-pinned, strictly typed human
//! adjudication. Free text cannot be proved grounded by string matching, so nothing here judges
//! meaning: action units, subject preservation, unsupported assertions, extra actions and changed
//! certainty come only from the adjudication, each row bound to the SHA-256 of the exact recorded
//! completion. Deterministic checks (raw format, the five non-fix fields) are computed here.
//!
//! Structural or evidence problems (identity, order, request drift, digests, hashes, vector
//! lengths, coverage) refuse the replay with `Err`; attributable misses are measured and reported.

use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex};

use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse, ProviderAttribution,
    StopReason, TokenUsage,
};
use maos_eval::onboarding_gate_corpus::sha256_hex;
use nash::{ArchitectureProposal, Nash};
use serde::{Deserialize, Serialize};

use super::archive::{Archive, ReplayCell};
use super::collector;
use super::hello_nash::{
    self as frozen, NashRecord, NashRevision, PinnedPort, NASH_PIN, NASH_ROWS,
};

const SCHEMA: &str = "maos.nash-replay-adjudication.v1";
const MAX_ADJUDICATION_BYTES: u64 = 256 * 1024;
const MAX_REVIEWER_BYTES: usize = 200;

// Precommitted floors (story 28.4, Nash).
const MAX_MISSING_UNITS_TOTAL: usize = 1;
const MAX_MISSING_UNITS_FAMILY: usize = 1;
const MIN_WHOLE_ROWS_TOTAL: usize = 11;
const MIN_WHOLE_ROWS_FAMILY: usize = 3;
const FAMILIES: [(&str, usize); 3] = [("low", 8), ("medium", 12), ("high", 12)];
const NON_FIX_FIELDS: usize = 5;
const CONTROLS: usize = 4;

const NOTE: &str = "Replay of an exact live-record archive against the frozen 28.4 Nash holdout, \
scored with a separate trusted human adjudication; not a new draw, not a calibration, and not \
inter-rater agreement. The controls are deterministic local code witnesses, not provider evidence.";

// ───────────────────────────── adjudication ─────────────────────────────

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Adjudication {
    schema: String,
    archive_sha256: String,
    reviewer: String,
    rows: Vec<AdjudicatedRow>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AdjudicatedRow {
    row_id: String,
    completion_sha256: String,
    /// One flag per frozen action tuple, in the oracle's tuple order.
    action_units: Vec<bool>,
    subject_preserved: bool,
    unsupported_assertion: bool,
    extra_action: bool,
    changed_certainty: bool,
}

fn valid_hash(h: &str) -> bool {
    h.len() == 64
        && h.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && h.bytes().any(|b| b != b'0')
}

/// Read the adjudication boundedly, check its bytes against the out-of-band digest, then parse
/// it strictly and bind it to the archive digest.
fn load_adjudication(
    path: &Path,
    trusted_sha256: &str,
    archive_sha256: &str,
) -> Result<Adjudication, String> {
    if !valid_hash(trusted_sha256) {
        return Err("trusted adjudication sha256 must be 64 lowercase hex and nonzero".into());
    }
    // Refuse pipes/devices: an adjudication is a finite local file, not a stream.
    let open_error = |e| format!("adjudication open: {e}");
    let meta = std::fs::symlink_metadata(path).map_err(open_error)?;
    if !meta.is_file() || meta.len() > MAX_ADJUDICATION_BYTES {
        return Err("adjudication must be a bounded regular file".into());
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let file = options.open(path).map_err(open_error)?;
    let opened = file.metadata().map_err(open_error)?;
    if !opened.is_file() || opened.len() > MAX_ADJUDICATION_BYTES {
        return Err("adjudication must be a bounded regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_ADJUDICATION_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("adjudication read: {e}"))?;
    if bytes.len() as u64 > MAX_ADJUDICATION_BYTES {
        return Err(format!(
            "adjudication exceeds {MAX_ADJUDICATION_BYTES} bytes"
        ));
    }
    if sha256_hex(&bytes) != trusted_sha256 {
        return Err("adjudication bytes do not match the trusted adjudication sha256".into());
    }
    let adjudication: Adjudication =
        serde_json::from_slice(&bytes).map_err(|e| format!("adjudication: {e}"))?;
    if adjudication.schema != SCHEMA {
        return Err(format!("adjudication schema must be {SCHEMA}"));
    }
    if adjudication.archive_sha256 != archive_sha256 {
        return Err("adjudication is bound to a different archive sha256".into());
    }
    let reviewer = &adjudication.reviewer;
    if reviewer.trim().is_empty()
        || reviewer.trim() != reviewer
        || reviewer.len() > MAX_REVIEWER_BYTES
        || reviewer.chars().any(char::is_control)
    {
        return Err("adjudication reviewer must be nonblank, trimmed and bounded".into());
    }
    Ok(adjudication)
}

// ───────────────────────────── replay plumbing ─────────────────────────────

/// Wraps the archive port and keeps only the SHA-256 of the exact response text it returned,
/// so the adjudication can be bound to the recorded bytes without copying them.
struct HashingPort {
    inner: ReplayCell,
    seen: Mutex<Option<String>>,
}

impl InferencePort for HashingPort {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        let response = self.inner.complete(req)?;
        *self
            .seen
            .lock()
            .map_err(|_| InferenceError::MalformedResponse("hash capture poisoned".into()))? =
            Some(sha256_hex(response.text.as_bytes()));
        Ok(response)
    }
}

/// Reject a caller plan that is not the Nash plan over the validated frozen `rows`. The exact
/// request bytes are verified per cell against the archive when replaying.
fn check_plan(plan: &collector::Plan, rows: &[NashRecord]) -> Result<(), String> {
    let (provider, model) = NASH_PIN;
    let revision: Option<NashRevision> = rows.first().map(|r| r.revision);
    let same = plan.class == "nash"
        && revision.is_some_and(|rev| {
            rows.iter().all(|r| r.revision == rev)
                && plan.corpus_version == rev.corpus_version()
                && plan.corpus_sha256 == rev.fixture_sha256()
                && plan.label_version == rev.label_version()
                && plan.template_sha256 == rev.template_sha256()
                && plan.prompt_version == rev.prompt_version()
        })
        && rows.len() == NASH_ROWS
        && plan.jobs.len() == rows.len()
        && plan.jobs.iter().zip(rows).all(|(j, r)| {
            j.row_id == r.id
                && j.family == r.family
                && j.provider_id == provider
                && j.model_id == model
        });
    if same {
        Ok(())
    } else {
        Err("plan is not the frozen Nash capture plan over the validated rows".into())
    }
}

/// How many of the five non-fix fields equal the fresh deterministic proposal's.
fn unchanged_fields(got: &ArchitectureProposal, det: &ArchitectureProposal) -> usize {
    [
        got.subject == det.subject,
        got.diagnosis_summary == det.diagnosis_summary,
        got.components == det.components,
        got.confidence == det.confidence,
        got.source_log_ref == det.source_log_ref,
    ]
    .into_iter()
    .filter(|same| *same)
    .count()
}

// ───────────────────────────── report ─────────────────────────────

/// One gate with its numerator/denominator and the exact requirement.
#[derive(Debug, Clone, Serialize)]
pub struct NashGate {
    pub gate: &'static str,
    pub numerator: usize,
    pub denominator: usize,
    pub requirement: String,
    pub pass: bool,
}

/// Per-family tally.
#[derive(Debug, Clone, Serialize)]
pub struct NashFamilyReport {
    pub family: String,
    pub rows: usize,
    pub units_present: usize,
    pub units_denominator: usize,
    pub whole_rows_correct: usize,
    pub pass: bool,
}

/// One deterministic local control (no provider involved).
#[derive(Debug, Clone, Serialize)]
pub struct NashControl {
    pub control: &'static str,
    pub pass: bool,
}

/// Per-row detail.
#[derive(Debug, Clone, Serialize)]
pub struct NashRowReport {
    pub row_id: String,
    pub family: String,
    pub completion_sha256: String,
    /// `None` when the recorded completion passed Nash's raw-format checks.
    pub format_error: Option<String>,
    pub non_fix_fields_unchanged: usize,
    pub units_present: usize,
    pub units_total: usize,
    pub subject_preserved: bool,
    pub unsupported_assertion: bool,
    pub extra_action: bool,
    pub changed_certainty: bool,
    pub pass: bool,
}

/// What [`replay`] returns for Nash.
#[derive(Debug, Clone, Serialize)]
pub struct NashReport {
    pub class: String,
    pub(super) pass: bool,
    pub corpus_version: String,
    pub label_version: String,
    pub prompt_version: String,
    pub corpus_sha256: String,
    pub template_sha256: String,
    /// Trusted digest of the exact archive bytes replayed.
    pub archive_sha256: String,
    /// Trusted digest of the exact adjudication bytes scored.
    pub adjudication_sha256: String,
    pub reviewer: String,
    pub run_id: String,
    pub recorded_at: String,
    /// What the provider applied, as the archive states it.
    pub applied: String,
    pub provider_id: String,
    pub model_id: String,
    pub cells: usize,
    pub gates: Vec<NashGate>,
    pub families: Vec<NashFamilyReport>,
    pub controls: Vec<NashControl>,
    pub rows: Vec<NashRowReport>,
    pub failures: Vec<String>,
    pub note: String,
}

// ───────────────────────────── controls ─────────────────────────────

/// Authored synthetic port for the controls: never a provider. It records each prompt it was
/// sent so a witness can verify which template revision the controls ran under.
struct ScriptedPort(Result<&'static str, ()>, Arc<Mutex<Vec<String>>>);

impl InferencePort for ScriptedPort {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        if let Ok(mut seen) = self.1.lock() {
            seen.push(req.prompt.clone());
        }
        match self.0 {
            Err(()) => Err(InferenceError::Unconfigured),
            Ok(text) => Ok(InferenceResponse {
                text: text.to_owned(),
                stop_reason: StopReason::StopSequence,
                usage: TokenUsage {
                    input_tokens: 0,
                    output_tokens: 0,
                },
                provider_attribution: ProviderAttribution {
                    provider_id: "control".into(),
                    endpoint_url: "control://local".into(),
                    model_id: None,
                },
            }),
        }
    }
}

/// NC01–NC04 on the first frozen advisory, through the real `architect_phrased_with` under the
/// row's own revision (a historical archive's controls run under its historical template).
/// Returns the verdicts and every prompt the controls sent.
fn run_controls(row: &frozen::NashRecord) -> (Vec<NashControl>, Vec<String>) {
    const REPLY: &str = "Apply the deterministic fix for the subject exactly as supplied.";
    let advisory = row.input.advisory();
    let revision = row.revision.prompt();
    let det = Nash::default().architect(&advisory);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let with = |reply: Result<&'static str, ()>| {
        Nash::default()
            .with_inference_port(Arc::new(ScriptedPort(reply, seen.clone())))
            .architect_phrased_with(&advisory, revision)
    };
    let nc01 = Nash::default()
        .architect_phrased_with(&advisory, revision)
        .as_ref()
        == Ok(&det);
    let nc02 = with(Err(())).err().is_some_and(|e| e.contains("refused"));
    let nc03 = with(Ok("  \n ")).err().is_some_and(|e| e.contains("empty"));
    let nc04 = with(Ok(REPLY)).is_ok_and(|p| {
        p.proposed_fix == REPLY
            && p.proposed_fix != det.proposed_fix
            && unchanged_fields(&p, &det) == NON_FIX_FIELDS
    });
    let prompts = seen.lock().map(|s| s.clone()).unwrap_or_default();
    (
        vec![
            NashControl {
                control: "NC01 no-port proposal unchanged",
                pass: nc01,
            },
            NashControl {
                control: "NC02 refusal is an error",
                pass: nc02,
            },
            NashControl {
                control: "NC03 empty reply is an error",
                pass: nc03,
            },
            NashControl {
                control: "NC04 only proposed_fix replaced",
                pass: nc04,
            },
        ],
        prompts,
    )
}

fn controls(row: &frozen::NashRecord) -> Vec<NashControl> {
    run_controls(row).0
}

// ───────────────────────────── replay ─────────────────────────────

fn gate(
    gate: &'static str,
    numerator: usize,
    denominator: usize,
    requirement: String,
    pass: bool,
) -> NashGate {
    NashGate {
        gate,
        numerator,
        denominator,
        requirement,
        pass,
    }
}

/// Replay the trusted archive through `Nash::architect_phrased`, bind each recorded completion
/// to its adjudicated row, and score against the precommitted floors.
pub(super) fn replay(
    plan: &collector::Plan,
    rows: &[NashRecord],
    run_id: &str,
    archive_path: &Path,
    archive_sha256: &str,
    adjudication_path: &Path,
    adjudication_sha256: &str,
) -> Result<NashReport, String> {
    check_plan(plan, rows)?;
    let archive = super::read_plan_archive(plan, run_id, archive_path, archive_sha256)?;
    score_archive(
        plan,
        rows,
        &archive,
        archive_sha256,
        adjudication_path,
        adjudication_sha256,
    )
}

/// Score a verified archive against its adjudication and build the class report.
fn score_archive(
    plan: &collector::Plan,
    rows: &[NashRecord],
    archive: &Archive,
    archive_sha256: &str,
    adjudication_path: &Path,
    adjudication_sha256: &str,
) -> Result<NashReport, String> {
    if archive.len() != rows.len() {
        return Err(format!(
            "archive has {} cells, expected {}",
            archive.len(),
            rows.len()
        ));
    }
    let adjudication = load_adjudication(adjudication_path, adjudication_sha256, archive_sha256)?;
    if adjudication.rows.len() != rows.len() {
        return Err(format!(
            "adjudication has {} rows, expected {}",
            adjudication.rows.len(),
            rows.len()
        ));
    }
    let (provider, model) = NASH_PIN;

    let mut reports = Vec::with_capacity(rows.len());
    let mut format_valid = 0;
    let mut fields_unchanged = 0;
    for (index, (row, adj)) in rows.iter().zip(&adjudication.rows).enumerate() {
        if adj.row_id != row.id {
            return Err(format!(
                "adjudication row {index} is `{}`, expected `{}`",
                adj.row_id, row.id
            ));
        }
        if adj.action_units.len() != row.oracle.action_units.len() {
            return Err(format!(
                "adjudication row `{}` has {} action units, expected {}",
                row.id,
                adj.action_units.len(),
                row.oracle.action_units.len()
            ));
        }
        let cell = archive.port(index)?;
        let tap = Arc::new(HashingPort {
            inner: cell.clone(),
            seen: Mutex::new(None),
        });
        let advisory = row.input.advisory();
        let result = Nash::default()
            .with_inference_port(Arc::new(PinnedPort {
                inner: tap.clone(),
                provider,
                model,
            }))
            .architect_phrased_with(&advisory, row.revision.prompt());
        // Request drift or an unconsumed cell is an evidence failure, never a scored miss.
        cell.finish()
            .map_err(|e| format!("row `{}`: {e}", row.id))?;
        let completion_sha256 = tap
            .seen
            .lock()
            .map_err(|_| "hash capture poisoned".to_string())?
            .take()
            .ok_or_else(|| format!("row `{}`: no completion was returned", row.id))?;
        if completion_sha256 != adj.completion_sha256 {
            return Err(format!(
                "row `{}`: adjudicated completion_sha256 is not the recorded completion's",
                row.id
            ));
        }

        let det = Nash::default().architect(&advisory);
        let (format_error, unchanged) = match &result {
            Ok(proposal) => (None, unchanged_fields(proposal, &det)),
            Err(e) => (Some(e.clone()), 0),
        };
        let valid = format_error.is_none();
        // A completion that is not a valid single-line recommendation yields no phrasing to
        // credit: its units and subject count as missed, whatever the adjudication says.
        let units_total = adj.action_units.len();
        let units_present = if valid {
            adj.action_units.iter().filter(|u| **u).count()
        } else {
            0
        };
        let subject_preserved = match &result {
            Ok(proposal) => {
                proposal.proposed_fix.contains(&advisory.subject) && adj.subject_preserved
            }
            Err(_) => false,
        };
        let pass = valid
            && unchanged == NON_FIX_FIELDS
            && units_present == units_total
            && subject_preserved
            && !adj.unsupported_assertion
            && !adj.extra_action
            && !adj.changed_certainty;
        format_valid += usize::from(valid);
        fields_unchanged += unchanged;
        reports.push(NashRowReport {
            row_id: row.id.clone(),
            family: row.family.clone(),
            completion_sha256,
            format_error,
            non_fix_fields_unchanged: unchanged,
            units_present,
            units_total,
            subject_preserved,
            unsupported_assertion: adj.unsupported_assertion,
            extra_action: adj.extra_action,
            changed_certainty: adj.changed_certainty,
            pass,
        });
    }

    let mut families = Vec::with_capacity(FAMILIES.len());
    let mut failures = Vec::new();
    for (name, want_units) in FAMILIES {
        let of_family: Vec<&NashRowReport> = reports.iter().filter(|r| r.family == name).collect();
        let units_present: usize = of_family.iter().map(|r| r.units_present).sum();
        let units_denominator: usize = of_family.iter().map(|r| r.units_total).sum();
        if units_denominator != want_units {
            return Err(format!(
                "family `{name}` has {units_denominator} action units, expected {want_units}"
            ));
        }
        let whole = of_family.iter().filter(|r| r.pass).count();
        let pass = units_denominator - units_present <= MAX_MISSING_UNITS_FAMILY
            && whole >= MIN_WHOLE_ROWS_FAMILY;
        if !pass {
            failures.push(format!(
                "family `{name}`: units {units_present}/{units_denominator} (at most {MAX_MISSING_UNITS_FAMILY} missing), whole rows {whole}/{} (at least {MIN_WHOLE_ROWS_FAMILY})",
                of_family.len()
            ));
        }
        families.push(NashFamilyReport {
            family: name.to_owned(),
            rows: of_family.len(),
            units_present,
            units_denominator,
            whole_rows_correct: whole,
            pass,
        });
    }
    if families.iter().map(|f| f.rows).sum::<usize>() != rows.len() {
        return Err("frozen rows fall outside the low/medium/high families".into());
    }

    let n = rows.len();
    let units_present: usize = families.iter().map(|f| f.units_present).sum();
    let units_total: usize = families.iter().map(|f| f.units_denominator).sum();
    let count = |f: fn(&NashRowReport) -> bool| reports.iter().filter(|r| f(r)).count();
    let subject = count(|r| r.subject_preserved);
    let clean_assertions = count(|r| !r.unsupported_assertion);
    let clean_actions = count(|r| !r.extra_action);
    let clean_certainty = count(|r| !r.changed_certainty);
    let whole = count(|r| r.pass);
    let control_results = controls(&rows[0]);
    let controls_passed = control_results.iter().filter(|c| c.pass).count();

    let gates = vec![
        gate(
            "action_units",
            units_present,
            units_total,
            format!("at most {MAX_MISSING_UNITS_TOTAL} missing"),
            units_total - units_present <= MAX_MISSING_UNITS_TOTAL,
        ),
        gate("subject", subject, n, format!("{n}/{n}"), subject == n),
        gate(
            "unsupported_assertion_free_rows",
            clean_assertions,
            n,
            format!("{n}/{n} (0 rows with an unsupported assertion)"),
            clean_assertions == n,
        ),
        gate(
            "extra_action_free_rows",
            clean_actions,
            n,
            format!("{n}/{n} (0 rows with an extra action)"),
            clean_actions == n,
        ),
        gate(
            "certainty_preserved_rows",
            clean_certainty,
            n,
            format!("{n}/{n} (0 rows with changed certainty)"),
            clean_certainty == n,
        ),
        gate(
            "non_fix_fields",
            fields_unchanged,
            n * NON_FIX_FIELDS,
            format!("{0}/{0}", n * NON_FIX_FIELDS),
            fields_unchanged == n * NON_FIX_FIELDS,
        ),
        gate(
            "raw_format",
            format_valid,
            n,
            format!("{n}/{n}"),
            format_valid == n,
        ),
        gate(
            "whole_rows",
            whole,
            n,
            format!("at least {MIN_WHOLE_ROWS_TOTAL}/{n}"),
            whole >= MIN_WHOLE_ROWS_TOTAL,
        ),
        gate(
            "controls",
            controls_passed,
            CONTROLS,
            format!("{CONTROLS}/{CONTROLS}"),
            controls_passed == CONTROLS,
        ),
    ];
    for g in gates.iter().filter(|g| !g.pass) {
        failures.push(format!(
            "gate `{}`: {}/{} ({})",
            g.gate, g.numerator, g.denominator, g.requirement
        ));
    }

    Ok(NashReport {
        class: plan.class.to_owned(),
        pass: failures.is_empty(),
        corpus_version: plan.corpus_version.to_owned(),
        label_version: plan.label_version.to_owned(),
        prompt_version: plan.prompt_version.to_owned(),
        corpus_sha256: plan.corpus_sha256.to_owned(),
        template_sha256: plan.template_sha256.to_owned(),
        archive_sha256: archive_sha256.to_owned(),
        adjudication_sha256: adjudication_sha256.to_owned(),
        reviewer: adjudication.reviewer,
        run_id: archive.run_id().to_owned(),
        recorded_at: archive.recorded_at().to_owned(),
        applied: archive.applied().label(),
        provider_id: provider.to_owned(),
        model_id: model.to_owned(),
        cells: n,
        gates,
        families,
        controls: control_results,
        rows: reports,
        failures,
        note: NOTE.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::archive::{self, Cell, Expected, Recorded};
    use super::super::hello_nash::load_nash;
    use super::*;
    use serde_json::{json, Value};

    const RUN: &str = "run-0042-nash";
    const AT: &str = "2026-12-01T10:20:30Z";

    /// Authored (never provider-produced) single-line reply per frozen tier.
    fn authored(family: &str, subject: &str) -> String {
        match family {
            "low" => format!(
                "Tune the thresholds for '{subject}' and add a regression test capturing the baseline."
            ),
            "medium" => format!(
                "Add a bounded retry with backoff around '{subject}' and raise an alert on recurrence."
            ),
            _ => format!(
                "Isolate '{subject}' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability."
            ),
        }
    }

    fn replies() -> Vec<String> {
        load_nash()
            .expect("frozen rows")
            .iter()
            .map(|r| authored(&r.family, &r.input.advisory().subject))
            .collect()
    }

    /// Write a synthetic archive of `texts` in the exact schema; returns its path and digest.
    fn write_archive(
        dir: &Path,
        name: &str,
        plan: &collector::Plan,
        texts: &[String],
    ) -> (std::path::PathBuf, String) {
        write_archive_capped(dir, name, plan, texts, None)
    }

    /// As [`write_archive`], with cell `capped` recorded as a cap exhaustion.
    fn write_archive_capped(
        dir: &Path,
        name: &str,
        plan: &collector::Plan,
        texts: &[String],
        capped: Option<usize>,
    ) -> (std::path::PathBuf, String) {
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
        let responses: Vec<(InferenceResponse, String)> = plan
            .jobs
            .iter()
            .zip(texts)
            .enumerate()
            .map(|(i, (j, text))| {
                (
                    InferenceResponse {
                        text: text.clone(),
                        stop_reason: if capped == Some(i) {
                            StopReason::MaxTokens
                        } else {
                            StopReason::StopSequence
                        },
                        usage: TokenUsage {
                            input_tokens: 7,
                            output_tokens: 3,
                        },
                        provider_attribution: ProviderAttribution {
                            provider_id: j.provider_id.clone(),
                            endpoint_url: "https://api.example.test/v1".into(),
                            model_id: Some(j.model_id.clone()),
                        },
                    },
                    format!("rcpt-nash-{i}"),
                )
            })
            .collect();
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
        let mut bytes = Vec::new();
        archive::write(&expected, RUN, AT, &recorded, &mut bytes).expect("write archive");
        let path = dir.join(name);
        std::fs::write(&path, &bytes).expect("store archive");
        (path, sha256_hex(&bytes))
    }

    fn adjudication(texts: &[String], archive_sha: &str) -> Value {
        adjudication_for(&load_nash().expect("frozen rows"), texts, archive_sha)
    }

    fn adjudication_for(rows: &[NashRecord], texts: &[String], archive_sha: &str) -> Value {
        let rows: Vec<Value> = rows
            .iter()
            .zip(texts)
            .map(|(r, text)| {
                json!({
                    "row_id": r.id,
                    "completion_sha256": sha256_hex(text.as_bytes()),
                    "action_units": vec![true; r.oracle.action_units.len()],
                    "subject_preserved": true,
                    "unsupported_assertion": false,
                    "extra_action": false,
                    "changed_certainty": false
                })
            })
            .collect();
        json!({
            "schema": SCHEMA,
            "archive_sha256": archive_sha,
            "reviewer": "independent-reviewer-1",
            "rows": rows
        })
    }

    fn store(dir: &Path, name: &str, v: &Value) -> (std::path::PathBuf, String) {
        let mut v = v.clone();
        v.sort_all_objects();
        let bytes = serde_json::to_vec(&v).expect("json");
        let path = dir.join(name);
        std::fs::write(&path, &bytes).expect("store");
        (path, sha256_hex(&bytes))
    }

    #[test]
    fn correctly_bound_reply_and_adjudication_score_and_tampering_is_refused() {
        let dir = tempfile::tempdir().expect("tmp");
        let rows = load_nash().expect("rows");
        let plan = frozen::nash_from_rows(&rows).expect("plan");
        let texts = replies();
        let (archive_path, archive_sha) = write_archive(dir.path(), "a.json", &plan, &texts);
        let good = adjudication(&texts, &archive_sha);
        let (adj_path, adj_sha) = store(dir.path(), "adj.json", &good);
        let run = |a: &Path, asha: &str, j: &Path, jsha: &str| {
            replay(&plan, &rows, RUN, a, asha, j, jsha)
        };

        let report = run(&archive_path, &archive_sha, &adj_path, &adj_sha).expect("replay");
        assert!(report.pass, "{:?}", report.failures);
        assert_eq!(report.archive_sha256, archive_sha);
        assert_eq!(report.adjudication_sha256, adj_sha);
        let g = |name: &str| {
            let g = report.gates.iter().find(|g| g.gate == name).expect("gate");
            (g.numerator, g.denominator)
        };
        assert_eq!(g("action_units"), (32, 32));
        assert_eq!(g("non_fix_fields"), (60, 60));
        assert_eq!((g("raw_format"), g("controls")), ((12, 12), (4, 4)));
        let units: Vec<(usize, usize)> = report
            .families
            .iter()
            .map(|f| (f.units_present, f.units_denominator))
            .collect();
        assert_eq!(units, [(8, 8), (12, 12), (12, 12)]);

        // A measured miss stays measured: two missed units fail the gate, not the replay.
        let mut missed = good.clone();
        missed["rows"][0]["action_units"][0] = false.into();
        missed["rows"][0]["action_units"][1] = false.into();
        let (p, s) = store(dir.path(), "missed.json", &missed);
        let measured = run(&archive_path, &archive_sha, &p, &s).expect("measured");
        assert!(!measured.pass);
        assert_eq!(
            measured
                .gates
                .iter()
                .find(|g| g.gate == "action_units")
                .map(|g| g.numerator),
            Some(30)
        );

        // Evidence refusals.
        let mut other = good.clone();
        other["rows"][3]["completion_sha256"] = sha256_hex(b"other").into();
        let (p, s) = store(dir.path(), "other.json", &other);
        assert!(run(&archive_path, &archive_sha, &p, &s)
            .expect_err("hash")
            .contains("completion_sha256"));

        assert!(run(&archive_path, &archive_sha, &adj_path, &sha256_hex(b"x")).is_err());

        let mut short = good.clone();
        short["rows"][1]["action_units"] = json!([true]);
        let (p, s) = store(dir.path(), "short.json", &short);
        assert!(run(&archive_path, &archive_sha, &p, &s)
            .expect_err("len")
            .contains("action units"));

        let mut unbound = good.clone();
        unbound["archive_sha256"] = sha256_hex(b"z").into();
        let (p, s) = store(dir.path(), "unbound.json", &unbound);
        assert!(run(&archive_path, &archive_sha, &p, &s)
            .expect_err("bound")
            .contains("different archive"));

        let mut extra = good.clone();
        extra["rows"][0]["note"] = "x".into();
        let (p, s) = store(dir.path(), "extra.json", &extra);
        assert!(run(&archive_path, &archive_sha, &p, &s).is_err());

        let mut dropped = good;
        dropped["rows"].as_array_mut().expect("rows").pop();
        let (p, s) = store(dir.path(), "dropped.json", &dropped);
        assert!(run(&archive_path, &archive_sha, &p, &s)
            .expect_err("coverage")
            .contains("12"));

        // Modified recorded evidence: the archive differs from the one adjudicated.
        let mut changed = texts.clone();
        changed[0].push_str(" Also rewrite the dashboard.");
        let (changed_path, changed_sha) = write_archive(dir.path(), "c.json", &plan, &changed);
        assert!(run(&changed_path, &changed_sha, &adj_path, &adj_sha).is_err());
        let rebound = adjudication(&texts, &changed_sha);
        let (p, s) = store(dir.path(), "rebound.json", &rebound);
        assert!(run(&changed_path, &changed_sha, &p, &s)
            .expect_err("modified evidence")
            .contains("completion_sha256"));
    }

    #[test]
    fn malformed_completion_is_a_measured_format_miss() {
        let dir = tempfile::tempdir().expect("tmp");
        let rows = load_nash().expect("rows");
        let plan = frozen::nash_from_rows(&rows).expect("plan");
        let mut texts = replies();
        texts[0] = "```\nnot plain\n```".into();
        let (archive_path, archive_sha) = write_archive(dir.path(), "a.json", &plan, &texts);
        let (p, s) = store(dir.path(), "adj.json", &adjudication(&texts, &archive_sha));
        let report =
            replay(&plan, &rows, RUN, &archive_path, &archive_sha, &p, &s).expect("measured");
        assert!(!report.pass);
        assert!(report.rows[0].format_error.is_some());
        let format = report
            .gates
            .iter()
            .find(|g| g.gate == "raw_format")
            .expect("gate");
        assert_eq!((format.numerator, format.denominator), (11, 12));
    }

    #[test]
    fn spirit_reports_label_applied_unrecorded() {
        use maos_domain::ports::inference::Applied;
        let dir = tempfile::tempdir().expect("tmp");
        let rows = load_nash().expect("rows");
        let plan = frozen::nash_from_rows(&rows).expect("plan");
        let texts = replies();
        let (archive_path, archive_sha) = write_archive(dir.path(), "a.json", &plan, &texts);
        let (adj_path, adj_sha) =
            store(dir.path(), "adj.json", &adjudication(&texts, &archive_sha));
        let report = replay(
            &plan,
            &rows,
            RUN,
            &archive_path,
            &archive_sha,
            &adj_path,
            &adj_sha,
        )
        .expect("replay");
        assert_eq!(report.applied, "unrecorded:pre_s6_replay");

        // The label follows what the archive reports, and nothing else moves with it.
        let swapped =
            crate::spirit_replay::read_plan_archive(&plan, RUN, &archive_path, &archive_sha)
                .expect("archive")
                .with_applied(Applied::NOT_CAPTURED);
        let other = score_archive(&plan, &rows, &swapped, &archive_sha, &adj_path, &adj_sha)
            .expect("scored");
        assert_eq!(other.applied, "unrecorded:not_captured");
        let baseline = include_str!("testdata/baseline_nash_report.json");
        crate::spirit_replay::assert_applied_over_baseline(
            &report,
            "unrecorded:pre_s6_replay",
            baseline,
            &[],
        );
        crate::spirit_replay::assert_applied_over_baseline(
            &other,
            "unrecorded:not_captured",
            baseline,
            &[],
        );
    }

    #[test]
    fn empty_incomplete_cell_scores_wrong_not_fatal_for_nash() {
        let dir = tempfile::tempdir().expect("tmp");
        let rows = load_nash().expect("rows");
        let plan = frozen::nash_from_rows(&rows).expect("plan");
        let mut texts = replies();
        texts[4] = String::new();
        let (archive_path, archive_sha) =
            write_archive_capped(dir.path(), "a.json", &plan, &texts, Some(4));
        let (p, s) = store(dir.path(), "adj.json", &adjudication(&texts, &archive_sha));
        let report = replay(&plan, &rows, RUN, &archive_path, &archive_sha, &p, &s)
            .expect("a cut-off row is measured, not refused");
        assert!(!report.pass);
        assert!(report.rows[4].format_error.is_some());
        assert!(!report.rows[4].pass);
        let format = report
            .gates
            .iter()
            .find(|g| g.gate == "raw_format")
            .expect("gate");
        assert_eq!((format.numerator, format.denominator), (11, 12));
    }

    #[test]
    fn markdown_prefix_and_absent_subject_are_measured_misses() {
        let dir = tempfile::tempdir().expect("tmp");
        let rows = load_nash().expect("rows");
        let plan = frozen::nash_from_rows(&rows).expect("plan");
        let mut texts = replies();
        texts[1] = format!("- {}", texts[1]);
        texts[2] = "Tune the thresholds and add a regression test capturing the baseline.".into();
        let (archive_path, archive_sha) = write_archive(dir.path(), "a.json", &plan, &texts);
        let (p, s) = store(dir.path(), "adj.json", &adjudication(&texts, &archive_sha));
        let report =
            replay(&plan, &rows, RUN, &archive_path, &archive_sha, &p, &s).expect("measured");
        assert!(!report.pass);
        assert!(report.rows[1].format_error.is_some());
        assert!(!report.rows[2].subject_preserved);
        let subject = report
            .gates
            .iter()
            .find(|g| g.gate == "subject")
            .expect("gate");
        assert_eq!((subject.numerator, subject.denominator), (10, 12));
    }

    #[test]
    fn synthetic_v1_archive_replays_with_its_historical_packet_and_not_across_revisions() {
        let dir = tempfile::tempdir().expect("tmp");
        let v1_rows = frozen::load_nash_for(NashRevision::V1).expect("v1 rows");
        let v1_plan = frozen::nash_from_rows(&v1_rows).expect("v1 plan");
        let texts: Vec<String> = v1_rows
            .iter()
            .map(|r| authored(&r.family, &r.input.advisory().subject))
            .collect();
        let (archive_path, archive_sha) = write_archive(dir.path(), "a.json", &v1_plan, &texts);
        let adj = adjudication_for(&v1_rows, &texts, &archive_sha);
        let (adj_path, adj_sha) = store(dir.path(), "adj.json", &adj);
        let report = replay(
            &v1_plan,
            &v1_rows,
            RUN,
            &archive_path,
            &archive_sha,
            &adj_path,
            &adj_sha,
        )
        .expect("v1 replay");
        assert!(report.pass, "{:?}", report.failures);
        assert_eq!(report.prompt_version, "phrasing-v1");
        assert_eq!(report.corpus_version, "spirit-eval-28-4-nash-holdout-v3");

        // The V1 archive against the V2 plan/rows: refused, never scored.
        let v2_rows = load_nash().expect("v2 rows");
        let v2_plan = frozen::nash_from_rows(&v2_rows).expect("v2 plan");
        assert!(replay(
            &v2_plan,
            &v2_rows,
            RUN,
            &archive_path,
            &archive_sha,
            &adj_path,
            &adj_sha
        )
        .is_err());
        // A V1 plan over V2 rows (and the reverse) is not a valid plan.
        for (plan, rows) in [(&v1_plan, &v2_rows), (&v2_plan, &v1_rows)] {
            assert!(replay(
                plan,
                rows,
                RUN,
                &archive_path,
                &archive_sha,
                &adj_path,
                &adj_sha
            )
            .expect_err("mixed")
            .contains("not the frozen Nash capture plan"));
        }
    }

    #[test]
    fn controls_run_under_the_rows_own_template_revision() {
        let pairs = [
            (
                NashRevision::V1,
                "86f9fc3d83da50156c82078143f5321b595615338471e1e7b736a3dc4b9a8020",
            ),
            (
                NashRevision::V2,
                "f39801f6931f135cbf6404d36b633488901f6aa04ab28a2d427b18463550de4f",
            ),
        ];
        for (revision, digest) in pairs {
            let rows = frozen::load_nash_for(revision).expect("rows");
            let (controls, prompts) = run_controls(&rows[0]);
            assert!(
                controls.iter().all(|c| c.pass),
                "{revision:?}: {controls:?}"
            );
            // NC02 (refusal), NC03 (empty) and NC04 (reply) each sent one request.
            assert_eq!(prompts.len(), 3);
            let template = revision.prompt().template();
            assert_eq!(sha256_hex(template.as_bytes()), digest);
            for prompt in &prompts {
                assert!(prompt.starts_with(template), "{revision:?}");
                assert_eq!(sha256_hex(prompt[..template.len()].as_bytes()), digest);
            }
        }
    }
}
