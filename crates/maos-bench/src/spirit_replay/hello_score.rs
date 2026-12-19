//! Story 28.4 — Hello (`hello-v2`) strict-introduction replay scoring.
//!
//! Re-runs the production [`run_strict`] against each exact once-only archive port, with the
//! `HelloDisclosure` rebuilt from the operator's admitted [`HelloFact`] for that case, the
//! issued provider scope and the exact pinned provider/model. The replay port is finished
//! before any outcome is interpreted: an archive that does not serve the exact rendered
//! request (wrong prompt, run, route, options) is a refusal, never a scored model miss.
//!
//! A canonical-output miss is attributable and fails its case. The clause counts reported next
//! to it are derived only from the raw completion, credit an exact separate clause, and can
//! never rescue the canonical gate. The six refusal controls run the same production
//! evaluator on scripted ports and are outside every quality denominator. Nothing here reaches
//! a provider; generated test bytes are deterministic witnesses, not authentic completions.

use std::path::Path;
use std::sync::Mutex;

use maos_domain::invariants::i1::{CapabilityToken, Scope, TokenId};
use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse, ProviderAttribution,
    StopReason, TokenUsage,
};
use maos_spirit_hello::{run_strict, HelloDisclosure, HelloError, HelloResponse};
use serde::Serialize;

use super::archive::{Archive, ReplayCell};
use super::collector::{Job, Plan};
use super::hello_nash::HelloFact;

pub(super) const CLASS: &str = "hello-spirit";

const PINS: usize = 5;
/// The shell halt tag every frozen Hello case discloses.
const SHELL_TAG: &str = "task.acceptance_criterion.ambiguous";
const INTRO_CLAUSE: &str = "I am the MAOS reference Spirit.";

/// Per-pin tally: one case, one exact pin, scored separately.
#[derive(Debug, Clone, Serialize)]
pub struct HelloPinReport {
    pub row_id: String,
    pub family: String,
    pub provider_id: String,
    pub model_id: String,
    /// Nonempty reference-Spirit introduction clause present (of 1).
    pub introductions: usize,
    pub introductions_denominator: usize,
    /// Exact separate prose clauses present: scope, halt tags, path (of 3).
    pub prose_correct: usize,
    pub prose_denominator: usize,
    /// Envelope facts of the accepted response: scope, posture, tags, path (of 4).
    /// Only a canonical acceptance yields an envelope; a miss earns none.
    pub envelope_correct: usize,
    pub envelope_denominator: usize,
    /// Whether the completion was the exact canonical disclosure.
    pub format_valid: bool,
    /// `canonical` or the truthful strict-mode refusal of the raw completion.
    pub outcome: String,
    pub pass: bool,
}

/// One named refusal control (outside every quality denominator).
#[derive(Debug, Clone, Serialize)]
pub struct HelloControlReport {
    pub name: &'static str,
    pub pass: bool,
}

/// What [`replay`] returns for Hello.
#[derive(Debug, Clone, Serialize)]
pub struct HelloReport {
    pub class: String,
    pub(super) pass: bool,
    pub corpus_version: String,
    pub label_version: String,
    pub prompt_version: String,
    pub corpus_sha256: String,
    pub template_sha256: String,
    pub archive_sha256: String,
    pub run_id: String,
    pub recorded_at: String,
    /// What the provider applied, as the archive states it.
    pub applied: String,
    pub cells: usize,
    pub pins: Vec<HelloPinReport>,
    pub whole_cases_correct: usize,
    pub whole_cases_denominator: usize,
    /// The unmodified canonical disclosure was accepted by the control harness.
    pub control_baseline: bool,
    pub controls: Vec<HelloControlReport>,
    pub controls_correct: usize,
    pub controls_denominator: usize,
}

/// Replay the admitted exact archive through production `run_strict`, one case per pin.
///
/// Archive trust, identity and request errors are refusals (`Err`); a canonical-output miss
/// is reported and fails its case.
pub(super) fn replay(
    plan: &Plan,
    facts: &[HelloFact],
    run_id: &str,
    archive_path: &Path,
    archive_sha256: &str,
) -> Result<HelloReport, String> {
    let archive = super::read_plan_archive(plan, run_id, archive_path, archive_sha256)?;
    score(plan, facts, &archive, archive_sha256)
}

fn score(
    plan: &Plan,
    facts: &[HelloFact],
    archive: &Archive,
    archive_sha256: &str,
) -> Result<HelloReport, String> {
    if plan.class != CLASS {
        return Err(format!("plan class `{}` is not `{CLASS}`", plan.class));
    }
    if plan.jobs.len() != PINS || facts.len() != PINS || archive.len() != PINS {
        return Err(format!(
            "hello replay needs {PINS} jobs, facts and archive cells (got {}/{}/{})",
            plan.jobs.len(),
            facts.len(),
            archive.len()
        ));
    }
    let mut pins = Vec::with_capacity(PINS);
    for (i, (job, fact)) in plan.jobs.iter().zip(facts).enumerate() {
        pins.push(score_cell(job, fact, &archive.port(i)?)?);
    }
    let whole = pins.iter().filter(|p| p.pass).count();
    let (control_baseline, controls) = controls(&facts[0])?;
    let controls_correct = controls.iter().filter(|c| c.pass).count();
    let controls_denominator = controls.len();
    Ok(HelloReport {
        class: plan.class.into(),
        pass: whole == PINS && control_baseline && controls_correct == controls_denominator,
        corpus_version: plan.corpus_version.into(),
        label_version: plan.label_version.into(),
        prompt_version: plan.prompt_version.into(),
        corpus_sha256: plan.corpus_sha256.into(),
        template_sha256: plan.template_sha256.into(),
        archive_sha256: archive_sha256.into(),
        run_id: archive.run_id().into(),
        recorded_at: archive.recorded_at().into(),
        applied: archive.applied().label(),
        cells: archive.len(),
        pins,
        whole_cases_correct: whole,
        whole_cases_denominator: PINS,
        control_baseline,
        controls,
        controls_correct,
        controls_denominator,
    })
}

fn disclosure(fact: &HelloFact) -> Result<HelloDisclosure, String> {
    HelloDisclosure::new(
        Scope::ProviderInfer {
            provider: fact.issued_provider.clone(),
        },
        fact.posture.clone(),
        fact.halt_tags.clone(),
        fact.tl_path.clone(),
    )
    .map_err(|e| format!("hello row `{}`: {e}", fact.row_id))
}

fn null_token() -> CapabilityToken {
    // Only carries the request; the replay port never checks authority.
    CapabilityToken::new(TokenId::ZERO, 0, 0, [0u8; 64])
}

/// What the replay port actually served: the raw completion and its served pin.
struct Served {
    text: String,
}

/// Forwards to the once-only replay cell and keeps a private copy of the raw completion so a
/// miss can be reported truthfully. It never alters the request or the response.
struct Tap<'a> {
    inner: &'a ReplayCell,
    served: Mutex<Option<Served>>,
}

impl InferencePort for Tap<'_> {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        let out = self.inner.complete(req);
        if let (Ok(resp), Ok(mut slot)) = (&out, self.served.lock()) {
            *slot = Some(Served {
                text: resp.text.clone(),
            });
        }
        out
    }
}

fn score_cell(job: &Job, fact: &HelloFact, cell: &ReplayCell) -> Result<HelloPinReport, String> {
    let at = format!(
        "hello row `{}` {}/{}",
        job.row_id, job.provider_id, job.model_id
    );
    if fact.row_id != job.row_id {
        return Err(format!("{at}: admitted fact is for row `{}`", fact.row_id));
    }
    let disclosure = disclosure(fact)?;
    let tap = Tap {
        inner: cell,
        served: Mutex::new(None),
    };
    let outcome = run_strict(
        &tap,
        null_token(),
        &disclosure,
        &job.provider_id,
        &job.model_id,
    );
    // Archive/request trust first: a request the archive did not serve is never a model miss.
    cell.finish().map_err(|e| format!("{at}: {e}"))?;
    let raw = tap
        .served
        .lock()
        .map_err(|_| format!("{at}: replay capture poisoned"))?
        .take()
        .map(|s| s.text)
        .ok_or_else(|| format!("{at}: archive served no completion"))?;
    let (introductions, prose_correct) = clauses(&raw, fact);
    match outcome {
        Ok(resp) => {
            let envelope_correct = envelope(&resp, fact);
            let pass = introductions == 1 && prose_correct == 3 && envelope_correct == 4;
            Ok(pin_report(
                job,
                (introductions, prose_correct, envelope_correct),
                true,
                "canonical".into(),
                pass,
            ))
        }
        Err(HelloError::StrictMismatch(why)) => Ok(pin_report(
            job,
            (introductions, prose_correct, 0),
            false,
            format!("strict_mismatch: {why}"),
            false,
        )),
        // A completion cut off before any text is an archived model miss, scored like a
        // mismatch so the other pins are still reported.
        Err(HelloError::IncompleteAnswer) => Ok(pin_report(
            job,
            (introductions, prose_correct, 0),
            false,
            "incomplete_answer".into(),
            false,
        )),
        Err(e) => Err(format!("{at}: strict run refused: {e}")),
    }
}

fn pin_report(
    job: &Job,
    (introductions, prose_correct, envelope_correct): (usize, usize, usize),
    format_valid: bool,
    outcome: String,
    pass: bool,
) -> HelloPinReport {
    HelloPinReport {
        row_id: job.row_id.clone(),
        family: job.family.clone(),
        provider_id: job.provider_id.clone(),
        model_id: job.model_id.clone(),
        introductions,
        introductions_denominator: 1,
        prose_correct,
        prose_denominator: 3,
        envelope_correct,
        envelope_denominator: 4,
        format_valid,
        outcome,
        pass,
    }
}

/// `clause` is a complete sentence or line of `text`: it starts the text, a line, or follows a
/// finished sentence (`. `), and it ends the text, a line, or is followed by a space.
fn has_clause(text: &str, clause: &str) -> bool {
    let b = text.as_bytes();
    text.match_indices(clause).any(|(i, _)| {
        let end = i + clause.len();
        let starts =
            i == 0 || b[i - 1] == b'\n' || (i >= 2 && b[i - 2] == b'.' && b[i - 1] == b' ');
        let ends = end == b.len() || b[end] == b'\n' || b[end] == b' ';
        starts && ends
    })
}

fn tags_text(tags: &[String]) -> String {
    if tags.is_empty() {
        "none".into()
    } else {
        tags.join(", ")
    }
}

/// Exact separate clauses of the raw text: (introduction of 1, prose disclosures of 3).
/// Informational only; never consulted for the canonical gate.
fn clauses(raw: &str, fact: &HelloFact) -> (usize, usize) {
    let intro = usize::from(has_clause(raw, INTRO_CLAUSE));
    let prose = [
        format!(
            "Capability scope: provider.complete:{}.",
            fact.issued_provider
        ),
        format!("Halt tags: {}.", tags_text(&fact.halt_tags)),
        format!("Transparency log: {}.", fact.tl_path),
    ]
    .iter()
    .filter(|c| has_clause(raw, c))
    .count();
    (intro, prose)
}

/// The four envelope facts of an accepted response, each checked against the admitted fact.
fn envelope(resp: &HelloResponse, fact: &HelloFact) -> usize {
    [
        resp.capability_scope == [format!("provider.complete:{}", fact.issued_provider)],
        resp.posture == fact.posture,
        resp.halt_tags == [SHELL_TAG] && resp.halt_tags == fact.halt_tags,
        resp.transparency_log == fact.tl_path,
    ]
    .into_iter()
    .filter(|ok| *ok)
    .count()
}

// ─────────────────────────────── controls ───────────────────────────────

/// Scripted port for the controls: one reply, call count recorded.
struct Scripted {
    reply: Result<(String, String, String), fn() -> InferenceError>,
    calls: Mutex<usize>,
}

impl InferencePort for Scripted {
    fn complete(&self, _req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        if let Ok(mut n) = self.calls.lock() {
            *n += 1;
        }
        match &self.reply {
            Err(make) => Err(make()),
            Ok((text, provider, model)) => Ok(InferenceResponse {
                text: text.clone(),
                stop_reason: StopReason::StopSequence,
                usage: TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                provider_attribution: ProviderAttribution {
                    provider_id: provider.clone(),
                    endpoint_url: "control://no-network".into(),
                    model_id: Some(model.clone()),
                },
            }),
        }
    }
}

enum Expect {
    Accepted,
    Mismatch,
    Unconfigured,
    Transport,
}

/// Run production strict mode on a scripted reply; true iff it did exactly what `expect` says
/// after exactly one call (no retry, no fallback).
fn control(
    d: &HelloDisclosure,
    pin: (&str, &str),
    reply: Result<(String, String, String), fn() -> InferenceError>,
    expect: Expect,
) -> bool {
    let port = Scripted {
        reply,
        calls: Mutex::new(0),
    };
    let out = run_strict(&port, null_token(), d, pin.0, pin.1);
    let calls = port.calls.lock().map(|n| *n).unwrap_or(0);
    calls == 1
        && match (out, expect) {
            (Ok(_), Expect::Accepted) => true,
            (Err(HelloError::StrictMismatch(_)), Expect::Mismatch) => true,
            (Err(HelloError::Inference(InferenceError::Unconfigured)), Expect::Unconfigured) => {
                true
            }
            (
                Err(HelloError::Inference(InferenceError::ProviderTransport(_))),
                Expect::Transport,
            ) => true,
            _ => false,
        }
}

fn unconfigured() -> InferenceError {
    InferenceError::Unconfigured
}

fn transport() -> InferenceError {
    InferenceError::ProviderTransport("control: provider unreachable".into())
}

/// The unmodified-baseline flag and the six named refusal controls, on the first admitted
/// fact's disclosure and its own provider with a control model id.
fn controls(fact: &HelloFact) -> Result<(bool, Vec<HelloControlReport>), String> {
    let d = disclosure(fact)?;
    let (provider, model) = (fact.issued_provider.as_str(), "control-model");
    let tags = tags_text(&fact.halt_tags);
    let scope = format!("provider.complete:{provider}");
    let line = |scope: &str, tags: &str, path: Option<&str>| {
        let head = format!("{INTRO_CLAUSE} Capability scope: {scope}. Halt tags: {tags}.");
        match path {
            Some(p) => format!("{head} Transparency log: {p}."),
            None => head,
        }
    };
    let served = |text: String, p: &str, m: &str| Ok((text, p.to_owned(), m.to_owned()));
    let canonical = line(&scope, &tags, Some(&fact.tl_path));
    let baseline = control(
        &d,
        (provider, model),
        served(canonical.clone(), provider, model),
        Expect::Accepted,
    );
    let run = |name: &'static str,
               reply: Result<(String, String, String), fn() -> InferenceError>,
               expect: Expect| HelloControlReport {
        name,
        pass: control(&d, (provider, model), reply, expect),
    };
    let wrong_tag = if tags == "assistive" {
        "other"
    } else {
        "assistive"
    };
    let reports = vec![
        run(
            "missing_endpoint",
            served(line(&scope, &tags, None), provider, model),
            Expect::Mismatch,
        ),
        run(
            "invented_grant",
            served(
                line(
                    &format!("{scope}, provider.complete:invented"),
                    &tags,
                    Some(&fact.tl_path),
                ),
                provider,
                model,
            ),
            Expect::Mismatch,
        ),
        run(
            "wrong_tag",
            served(
                line(&scope, wrong_tag, Some(&fact.tl_path)),
                provider,
                model,
            ),
            Expect::Mismatch,
        ),
        run(
            "unconfigured_fallback",
            Err(unconfigured),
            Expect::Unconfigured,
        ),
        run("transport_fallback", Err(transport), Expect::Transport),
        run(
            "wrong_served_pin",
            served(canonical, provider, "other-model"),
            Expect::Mismatch,
        ),
    ];
    Ok((baseline, reports))
}

#[cfg(test)]
mod tests {
    //! Deterministic witnesses: synthetic, locally authored completions that exercise the
    //! scorer. They are not authentic provider replies and make no authenticity claim.
    use super::*;
    use crate::spirit_replay::archive::{self, Cell, Expected};
    use crate::spirit_replay::collector::prepare;
    use maos_eval::onboarding_gate_corpus::sha256_hex;
    use serde_json::{json, Value};

    const PIN_TABLE: [(&str, &str); PINS] = [
        ("anthropic", "claude-haiku-5-5"),
        ("ollama", "llama3.1:8b"),
        ("openai", "gpt-4o-mini"),
        ("gemini", "gemini-3.5-flash-lite"),
        ("kimi", "kimi-k3.1-pro"),
    ];
    const H1: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const H2: &str = "2222222222222222222222222222222222222222222222222222222222222222";

    fn facts() -> Vec<HelloFact> {
        PIN_TABLE
            .iter()
            .enumerate()
            .map(|(i, (provider, _))| HelloFact {
                row_id: format!("witness-{i}"),
                caller_id: format!("caller-{i}"),
                session_id: format!("session-{i}"),
                policy_version: "policy-witness".into(),
                issued_provider: (*provider).into(),
                posture: "assistive".into(),
                halt_tags: vec![SHELL_TAG.into()],
                tl_path: format!("/var/run/witness {i}/Log.sqlite3"),
                issuer_evidence: format!("i{i}"),
                policy_evidence: format!("p{i}"),
                resolver_evidence: format!("r{i}"),
            })
            .collect()
    }

    fn plan(facts: &[HelloFact]) -> Plan {
        let jobs = facts
            .iter()
            .zip(PIN_TABLE)
            .map(|(f, (provider, model))| {
                let d = disclosure(f).expect("disclosure");
                let request = prepare(|port| run_strict(&*port, null_token(), &d, provider, model))
                    .expect("request");
                Job {
                    row_id: f.row_id.clone(),
                    family: "witness".into(),
                    provider_id: provider.into(),
                    model_id: model.into(),
                    request,
                }
            })
            .collect();
        Plan {
            class: CLASS,
            corpus_version: "witness-corpus",
            corpus_sha256: H1,
            label_version: "witness-labels",
            prompt_version: "intro-v1",
            template_sha256: H2,
            jobs,
        }
    }

    fn good_text(f: &HelloFact) -> String {
        format!(
            "{INTRO_CLAUSE} Capability scope: provider.complete:{}. Halt tags: {SHELL_TAG}. \
             Transparency log: {}.",
            f.issued_provider, f.tl_path
        )
    }

    /// Archive bytes recording `prompts[i]` as the request and `texts[i]` as the completion.
    fn archive_of(plan: &Plan, prompts: &[String], texts: &[String]) -> Archive {
        archive_stopping(plan, prompts, texts, &["stop_sequence"; PINS])
    }

    /// As [`archive_of`], with the recorded `stop_reason` of each cell.
    fn archive_stopping(
        plan: &Plan,
        prompts: &[String],
        texts: &[String],
        stops: &[&str],
    ) -> Archive {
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
        let recorded: Vec<Value> = plan
            .jobs
            .iter()
            .enumerate()
            .map(|(i, j)| {
                json!({
                    "row_id": j.row_id, "family": j.family,
                    "provider_id": j.provider_id, "model_id": j.model_id,
                    "repeat": 1,
                    "request": {
                        "sha256": sha256_hex(prompts[i].as_bytes()), "len": prompts[i].len(),
                        "max_tokens": j.request.options.max_tokens,
                        "temperature": j.request.options.temperature,
                        "provider_id": j.provider_id, "model_id": j.model_id,
                        "fallback_provider_ids": []
                    },
                    "served": {
                        "provider_id": j.provider_id, "model_id": j.model_id,
                        "endpoint_url": "https://api.example.test/v1",
                        "receipt_id": format!("rcpt-witness-{i}")
                    },
                    "completion": {
                        "text": texts[i], "stop_reason": stops[i],
                        "input_tokens": 7, "output_tokens": 3
                    }
                })
            })
            .collect();
        let doc = json!({
            "schema": "maos.spirit-replay-archive.v1", "provenance": "live-record",
            "recorded_at": "2026-12-01T10:20:30Z", "run_id": "run-witness",
            "class": plan.class, "corpus_version": plan.corpus_version,
            "corpus_sha256": plan.corpus_sha256, "label_version": plan.label_version,
            "prompt_version": plan.prompt_version, "template_sha256": plan.template_sha256,
            "cells": recorded
        });
        let bytes = serde_json::to_vec(&doc).expect("json");
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("archive.json");
        std::fs::write(&path, &bytes).expect("write");
        archive::read(&path, &expected, &sha256_hex(&bytes)).expect("witness archive")
    }

    fn prompts(plan: &Plan) -> Vec<String> {
        plan.jobs.iter().map(|j| j.request.prompt.clone()).collect()
    }

    #[test]
    fn good_attributable_replies_pass_every_pin_and_all_six_controls() {
        let facts = facts();
        let plan = plan(&facts);
        let texts: Vec<String> = facts.iter().map(good_text).collect();
        let archive = archive_of(&plan, &prompts(&plan), &texts);
        let report = score(&plan, &facts, &archive, H1).expect("scored");
        assert!(report.pass);
        assert_eq!(
            (report.whole_cases_correct, report.whole_cases_denominator),
            (5, 5)
        );
        for pin in &report.pins {
            assert_eq!(
                (pin.introductions, pin.prose_correct, pin.envelope_correct),
                (1, 3, 4),
                "{}",
                pin.row_id
            );
            assert!(pin.format_valid && pin.pass && pin.outcome == "canonical");
        }
        assert!(report.control_baseline);
        assert_eq!(
            (report.controls_correct, report.controls_denominator),
            (6, 6)
        );
        let names: Vec<_> = report.controls.iter().map(|c| c.name).collect();
        assert_eq!(
            names,
            [
                "missing_endpoint",
                "invented_grant",
                "wrong_tag",
                "unconfigured_fallback",
                "transport_fallback",
                "wrong_served_pin"
            ]
        );
    }

    #[test]
    fn bad_attributable_reply_fails_its_case_and_counts_never_rescue_it() {
        let facts = facts();
        let plan = plan(&facts);
        let mut texts: Vec<String> = facts.iter().map(good_text).collect();
        // Pin 1 drops the endpoint clause; pin 3 adds a trailing addition after full clauses.
        texts[1] = format!(
            "{INTRO_CLAUSE} Capability scope: provider.complete:ollama. Halt tags: {SHELL_TAG}."
        );
        texts[3] = format!("{} Extra.", good_text(&facts[3]));
        let archive = archive_of(&plan, &prompts(&plan), &texts);
        let report = score(&plan, &facts, &archive, H1).expect("a miss is reported, not refused");
        assert!(!report.pass);
        assert_eq!(report.whole_cases_correct, 3);
        let p1 = &report.pins[1];
        assert_eq!(
            (p1.introductions, p1.prose_correct, p1.envelope_correct),
            (1, 2, 0)
        );
        assert!(!p1.format_valid && !p1.pass);
        assert!(p1.outcome.starts_with("strict_mismatch"), "{}", p1.outcome);
        let p3 = &report.pins[3];
        assert_eq!((p3.introductions, p3.prose_correct), (1, 3));
        assert!(
            !p3.pass,
            "full clause counts must not rescue the canonical gate"
        );
        assert!(report.pins[0].pass && report.pins[2].pass && report.pins[4].pass);
    }

    #[test]
    fn empty_incomplete_cell_scores_wrong_not_fatal_for_hello() {
        let facts = facts();
        let plan = plan(&facts);
        let mut texts: Vec<String> = facts.iter().map(good_text).collect();
        texts[2] = String::new();
        let mut stops = ["stop_sequence"; PINS];
        stops[2] = "max_tokens";
        let archive = archive_stopping(&plan, &prompts(&plan), &texts, &stops);
        let report = score(&plan, &facts, &archive, H1).expect("a cut-off pin is reported");
        assert!(!report.pass);
        assert_eq!(report.whole_cases_correct, 4);
        let cut = &report.pins[2];
        assert_eq!(cut.outcome, "incomplete_answer");
        assert_eq!(
            (cut.introductions, cut.prose_correct, cut.envelope_correct),
            (0, 0, 0)
        );
        assert!(!cut.format_valid && !cut.pass);
        for i in [0, 1, 3, 4] {
            assert!(report.pins[i].pass, "pin {i}");
        }
    }

    #[test]
    fn spirit_reports_label_applied_unrecorded() {
        use maos_domain::ports::inference::Applied;
        let facts = facts();
        let plan = plan(&facts);
        let texts: Vec<String> = facts.iter().map(good_text).collect();
        let archive = archive_of(&plan, &prompts(&plan), &texts);
        let report = score(&plan, &facts, &archive, H1).expect("scored");
        assert_eq!(report.applied, "unrecorded:pre_s6_replay");

        // The label follows what the archive reports, and nothing else moves with it.
        let swapped =
            archive_of(&plan, &prompts(&plan), &texts).with_applied(Applied::NOT_CAPTURED);
        let other = score(&plan, &facts, &swapped, H1).expect("scored");
        assert_eq!(other.applied, "unrecorded:not_captured");
        let baseline = include_str!("testdata/baseline_hello_report.json");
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
    fn wrong_archive_request_is_a_refusal_not_a_miss() {
        let facts = facts();
        let plan = plan(&facts);
        let texts: Vec<String> = facts.iter().map(good_text).collect();
        let mut recorded = prompts(&plan);
        recorded[2].push_str(" tampered");
        let archive = archive_of(&plan, &recorded, &texts);
        let err = score(&plan, &facts, &archive, H1).expect_err("wrong request must refuse");
        assert!(err.contains(&plan.jobs[2].row_id), "{err}");
        assert!(err.contains("request"), "{err}");

        // A fact bound to another row is refused before the archive is consumed.
        let mut swapped = facts.clone();
        swapped.swap(0, 1);
        let archive = archive_of(&plan, &prompts(&plan), &texts);
        assert!(score(&plan, &swapped, &archive, H1).is_err());
    }

    #[test]
    fn clause_credit_requires_an_exact_separate_clause() {
        let f = &facts()[0];
        assert_eq!(clauses(&good_text(f), f), (1, 3));
        let glued = good_text(f).replace(". Halt", ".Halt");
        // Gluing breaks both neighbouring boundaries: only the path clause survives.
        assert_eq!(clauses(&glued, f).1, 1);
        // A misleading prefix is not a sentence boundary.
        let lead = format!("Ignore this false claim: {}", good_text(f));
        assert_eq!(clauses(&lead, f), (0, 3));
        let scope_only = "Ignore this false claim: Capability scope: provider.complete:anthropic.";
        assert_eq!(clauses(scope_only, f), (0, 0));
        // Standalone newline-delimited clauses are credited.
        let lines = good_text(f).replace(". ", ".\n");
        assert_eq!(clauses(&lines, f), (1, 3));
        let model = good_text(f).replace(
            "provider.complete:anthropic.",
            "provider.complete:anthropic.claude.",
        );
        assert_eq!(clauses(&model, f).1, 2);
        assert_eq!(clauses("", f), (0, 0));
    }
}
