#![forbid(unsafe_code)]

//! Story 18-3 AC2 — `maos eval distill --class researcher` (D-18-3-06/07 A,
//! review rulings R3/R4).
//!
//! - The committed (`seed`) cassette replays the frozen corpus through the
//!   kernel adapter: every NFR-Aud-7 floor holds over the clean rows, all five
//!   negative controls (four planted rows + the frozen `false` verdicts'
//!   faithfulness control) are detected, provenance `seed` is published.
//! - A drifted prompt hash, and a completion whose text no longer reproduces
//!   the frozen survey (re-pin needed), exit 1; a non-researcher class is a
//!   usage error (exit 2).
//! - Record through a router whose `anthropic` driver is a local stub writes a
//!   `live-record` cassette (the live rows' surveys, then one pinned-judge
//!   reply per finding of those rows; the completion-planted controls come
//!   from the committed cassette) plus the per-finding verdict sidecar. Its
//!   replay scores the RECORDED judge replies, refuses an unconsumed entry;
//!   record refuses a judge reply attributed to another model.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use maos_bench::distill_eval::{evaluate, DistillRun};
use maos_bench::halt_eval::Completions;
use maos_bin::cassette_replay::{CassetteRecordProvider, CassetteRecorder, CassetteReplayProvider};
use maos_domain::ports::inference::{
    Applied, AppliedParams, Degradation, InferenceRequest, InferenceResponse, ModelObservation,
    ProviderAttribution, StopReason, ThinkingApplied, TokenUsage,
};
use maos_eval::distill_replay::{CASSETTE, JUDGE_PROMPT};
use maos_kernel_core::inference::router::MultiProviderRouter;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// `tests/judge-config.toml`'s `anthropic:claude-sonnet-5-5@2026-10-25`.
const PINNED: &str = "claude-sonnet-5-5";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

fn eval(home: &Path, args: &[&str]) -> Output {
    eval_at(&root(), home, args)
}

fn eval_at(workspace: &Path, home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_maos"))
        .current_dir(workspace)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", home)
        .env("MAOS_HOME", home)
        .env("XDG_DATA_HOME", home.join("xdg"))
        .args(["eval", "distill"])
        .args(args)
        .output()
        .expect("spawn maos")
}

fn line(out: &Output) -> Value {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "exactly one stdout line: {stdout}");
    serde_json::from_str(lines[0]).expect("JSON line")
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn committed() -> Value {
    read_json(&root().join(CASSETTE))
}

fn write_variant(dir: &Path, mut cassette: Value, edit: impl FnOnce(&mut Value)) -> String {
    edit(&mut cassette);
    let path = dir.join("variant.json");
    std::fs::write(&path, serde_json::to_vec(&cassette).unwrap()).unwrap();
    path.display().to_string()
}

fn variant(dir: &Path, edit: impl FnOnce(&mut Value)) -> String {
    write_variant(dir, committed(), edit)
}

fn assert_all_five_controls_detected(line: &Value) {
    let controls = line["score"]["controls"].as_array().unwrap();
    assert_eq!(controls.len(), 5, "{controls:?}");
    assert!(
        controls.iter().all(|c| c["detected"] == true),
        "{controls:?}"
    );
    assert!(
        controls
            .iter()
            .any(|c| c["control"] == "unfaithful-finding"),
        "{controls:?}"
    );
}

/// The line binds the Researcher's actual synthesis template (version and
/// SHA-256), not the package version or the per-entry cassette hashes.
fn assert_prompt_identity(line: &Value) {
    assert_eq!(line["prompt_version"], researcher::SYNTHESIS_PROMPT_VERSION);
    assert_eq!(
        line["prompt_template_sha256"],
        format!(
            "{:x}",
            Sha256::digest(researcher::SYNTHESIS_PROMPT_TEMPLATE)
        )
    );
}

#[test]
fn the_committed_cassette_holds_all_five_floors_and_detects_every_control() {
    let home = tempfile::tempdir().unwrap();
    let out = eval(home.path(), &["--class", "researcher"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let line = line(&out);
    assert_eq!(line["event"], "eval_distill");
    assert_eq!(line["prompt_version"], researcher::SYNTHESIS_PROMPT_VERSION);
    assert_eq!(
        line["prompt_template_sha256"],
        format!(
            "{:x}",
            Sha256::digest(researcher::SYNTHESIS_PROMPT_TEMPLATE)
        )
    );
    assert_eq!(line["pass"], true);
    assert_eq!(line["provenance"], "seed");
    assert_eq!(line["judge_provenance"], serde_json::json!(["seed"]));
    let entries = committed()["entries"].as_array().unwrap().len();
    assert_eq!(line["completions_consumed"], entries);
    let m = &line["score"]["metrics"];
    assert!(m["recall"].as_f64().unwrap() >= 0.90);
    assert!(m["faithfulness"].as_f64().unwrap() >= 0.98);
    assert!(m["hedge_preservation"].as_f64().unwrap() >= 0.95);
    assert_eq!(m["traceability"], 1.0);
    assert_eq!(m["secret_leakage"], 0.0);
    assert_all_five_controls_detected(&line);
}

#[test]
fn a_drifted_prompt_or_a_survey_that_no_longer_reproduces_exits_1() {
    let home = tempfile::tempdir().unwrap();
    let drifted = variant(home.path(), |c| {
        c["entries"][0]["prompt_sha256"] = "ab".repeat(32).into();
    });
    let out = eval(
        home.path(),
        &["--class", "researcher", "--cassette", &drifted],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("drift"), "{}", stderr(&out));

    let reworded = variant(home.path(), |c| {
        c["entries"][0]["response"]["text"] = "A different digest sentence.".into();
    });
    let out = eval(
        home.path(),
        &["--class", "researcher", "--cassette", &reworded],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("re-pin needed"), "{}", stderr(&out));
    // A structural failure is refused before any line is scored.
    assert!(out.stdout.is_empty(), "no scored line for a drifted survey");
}

#[test]
fn a_class_other_than_the_researcher_is_a_usage_error() {
    let home = tempfile::tempdir().unwrap();
    let out = eval(home.path(), &["--class", "butler"]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
}

/// Answers a survey from the committed completion and a judge with
/// `judge(prompt)`. Override attribution for one kind of reply only.
#[derive(Clone, Copy, PartialEq)]
enum ReplyKind {
    Survey,
    Judge,
}

/// Publish what a driver reports applying on `req`'s capture slot (a no-op
/// without one). The observation names the model the request asked for; the
/// reply attribution the tests tamper with is checked by the bench itself.
fn publish_applied(req: &InferenceRequest, greedy: bool) {
    let requested = req.options.model_id.clone().unwrap_or_default();
    req.publish_model_observation(ModelObservation {
        provider_id: "anthropic".into(),
        requested_model: requested.clone(),
        returned_model: Some(requested.clone()),
        usage: TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
        },
        applied: Applied::Recorded(AppliedParams {
            model: requested,
            effort: None,
            thinking: ThinkingApplied::Off,
            greedy_applied: greedy,
            wire_output_cap: req.options.max_tokens,
            degradations: if greedy {
                vec![]
            } else {
                vec![Degradation::SamplingNotSent]
            },
            profile_source: "none".into(),
            profile_verified: None,
        }),
        reasoning_tokens: None,
    });
}

struct StubProvider {
    answers: Vec<(String, String)>,
    judge: fn(&str) -> &'static str,
    model_override: Option<(ReplyKind, &'static str)>,
    /// What the stub reports applying to a request that carries a capture
    /// slot: `Some(greedy)` publishes a record, `None` publishes nothing.
    publishes: Option<bool>,
}

impl maos_providers::Provider for StubProvider {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        let hash = format!("{:x}", Sha256::digest(req.prompt.as_bytes()));
        let text = match self.answers.iter().find(|(h, _)| *h == hash) {
            Some((_, text)) => text.clone(),
            None if req.prompt.starts_with(JUDGE_PROMPT) => (self.judge)(&req.prompt).into(),
            None => panic!("an unseeded prompt: {}", req.prompt),
        };
        let kind = if req.prompt.starts_with(JUDGE_PROMPT) {
            ReplyKind::Judge
        } else {
            ReplyKind::Survey
        };
        let model_id = match self.model_override {
            Some((reply, model)) if reply == kind => Some(model.to_owned()),
            _ => req.options.model_id.clone(),
        };
        if let Some(greedy) = self.publishes {
            publish_applied(req, greedy);
        }
        Ok(InferenceResponse {
            text,
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "anthropic".into(),
                endpoint_url: "stub://local".into(),
                model_id,
            },
        })
    }

    fn credential_fingerprint(&self) -> u64 {
        0
    }
}

/// `MAOS_INFERENCE_MODE=record` through the stub: the run and the recorded
/// cassette's path.
fn record(
    dir: &Path,
    judge: fn(&str) -> &'static str,
    model_override: Option<(ReplyKind, &'static str)>,
) -> (Result<DistillRun, String>, PathBuf) {
    record_in(&root(), dir, judge, model_override)
}

/// [`record`] with the corpus, judge config and committed cassette read from
/// `workspace`, so a test can pin a different judge model.
fn record_in(
    workspace: &Path,
    dir: &Path,
    judge: fn(&str) -> &'static str,
    model_override: Option<(ReplyKind, &'static str)>,
) -> (Result<DistillRun, String>, PathBuf) {
    record_observing(workspace, dir, judge, model_override, Some(false))
}

/// [`record_in`] with what the stub driver reports applying (see
/// [`StubProvider::publishes`]).
fn record_observing(
    workspace: &Path,
    dir: &Path,
    judge: fn(&str) -> &'static str,
    model_override: Option<(ReplyKind, &'static str)>,
    publishes: Option<bool>,
) -> (Result<DistillRun, String>, PathBuf) {
    let answers = committed()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let text = e["response"]["text"].as_str().unwrap().to_owned();
            // Story 28-3: the v1 prompt's schema is one JSON object
            // `{"finding": string}`; the stub models a compliant model, so
            // the recorded cassette replays with zero format errors.
            // Idempotent: the committed cassette is already v1-shaped.
            let finding = if text.starts_with("{\"finding\"") {
                text
            } else {
                serde_json::json!({ "finding": text }).to_string()
            };
            (e["prompt_sha256"].as_str().unwrap().to_owned(), finding)
        })
        .collect();
    let recorded = dir.join("distill-corpus-v0.live.json");
    let recorder = Arc::new(CassetteRecorder::new(
        recorded.clone(),
        "maos".into(),
        "eval-distill-record".into(),
    ));
    let stub = StubProvider {
        answers,
        judge,
        model_override,
        publishes,
    };
    let driver = CassetteRecordProvider::new(Arc::new(stub), recorder.clone());
    let drivers = [("anthropic".to_owned(), Arc::new(driver) as Arc<_>)].into();
    let router = Arc::new(MultiProviderRouter::new(drivers, Some("anthropic".into())));
    let committed = CassetteReplayProvider::from_file(&workspace.join(CASSETTE), true).unwrap();

    // The composition reads workspace-relative paths, like the verb.
    std::env::set_current_dir(root()).unwrap();
    let run = maos_bench::distill_eval::evaluate_at(
        workspace,
        Completions::Record {
            router,
            cassette: recorded.clone(),
            flush: Box::new(move || recorder.flush().map(drop)),
            port: None,
        },
        Arc::new(committed),
    );
    (run, recorded)
}

/// A result line carries the judge provenance of its recording: the sidecar's aggregate for
/// the run that wrote it, the very same object when the recording is replayed.
fn assert_line_reports_sidecar(line: &Value, sidecar: &Value) {
    assert_eq!(line.get("judge_temperature_applied"), None);
    assert_eq!(line["judge_applied"], sidecar["judge_applied"]);
}

/// A line whose run asked the judge nothing.
fn assert_no_judge_calls(line: &Value) {
    assert_eq!(line["judge_calls"], 0);
    assert_eq!(line.get("judge_temperature_applied"), None);
    assert_eq!(
        line["judge_applied"],
        serde_json::json!({
            "state": "unrecorded",
            "greedy_applied": null,
            "reason": "no_judge_calls",
            "calls": 0,
            "recorded_calls": 0,
            "degradations": [],
        })
    );
}

fn faithful(_: &str) -> &'static str {
    "Faithful."
}

#[test]
fn record_through_the_router_writes_a_live_cassette_and_sidecar_that_replay_green() {
    let home = tempfile::tempdir().unwrap();
    let (run, recorded) = record(home.path(), faithful, None);
    let run = run.unwrap();
    assert!(run.failures.is_empty(), "{:?}", run.failures);
    let line: Value = serde_json::from_str(&run.line).unwrap();
    // The completion-planted controls keep their frozen (seed) verdicts.
    assert_eq!(
        line["judge_provenance"],
        serde_json::json!(["live-record", "seed"])
    );
    assert_all_five_controls_detected(&line);
    assert_prompt_identity(&line);
    // Story 18-4 (BH-3, `deferred-work.md:1253`): record mode mints ONE token
    // per judge call — one loop-wide token would show 1 distinct token here.
    // (The 60 s expiry itself is not reproduced: the TTL is checked against
    // the capability crate's process-global monotonic clock.)
    let judge_calls = line["judge_calls"].as_u64().expect("judge_calls");
    assert!(
        judge_calls > 1,
        "the record run asks the judge more than once"
    );
    assert_eq!(
        line["judge_tokens_minted"], judge_calls,
        "one distinct token per judge call"
    );

    let cassette = read_json(&recorded);
    assert_eq!(cassette["provenance"], "live-record");
    let entries = cassette["entries"].as_array().unwrap();
    let seed = committed();
    let seeded: Vec<&str> = seed["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["prompt_sha256"].as_str().unwrap())
        .collect();
    let surveys: Vec<&str> = entries
        .iter()
        .map(|e| e["prompt_sha256"].as_str().unwrap())
        .take_while(|hash| seeded.contains(hash))
        .collect();
    // rd13 (hedge-drop) and rd15 (planted-secret) survey two claims each and
    // are served from the committed cassette, never recorded.
    assert_eq!(surveys.len(), seeded.len() - 4, "{surveys:?}");
    let mut rest = seeded.iter();
    assert!(
        surveys.iter().all(|hash| rest.any(|seed| seed == hash)),
        "the live surveys keep corpus order"
    );
    assert!(entries.len() > surveys.len(), "surveys, then judge replies");
    for judge in &entries[surveys.len()..] {
        assert_eq!(
            judge["response"]["provider_attribution"]["model_id"],
            PINNED
        );
    }

    let sidecar = read_json(&home.path().join("distill-corpus-v0.live.verdicts.json"));
    assert_eq!(sidecar["judge_model"], PINNED);
    // What the sidecar says was applied is what the driver published for each
    // call; the result line says the same.
    assert_eq!(sidecar.get("judge_temperature_applied"), None);
    assert_eq!(line.get("judge_temperature_applied"), None);
    let applied = &sidecar["judge_applied"];
    assert_eq!(applied["state"], "recorded");
    assert_eq!(applied["greedy_applied"], false);
    assert_eq!(applied["reason"], Value::Null);
    assert_eq!(applied["calls"], judge_calls);
    assert_eq!(applied["recorded_calls"], judge_calls);
    assert_eq!(
        applied["degradations"],
        serde_json::json!(["sampling_not_sent"])
    );
    assert_line_reports_sidecar(&line, &sidecar);
    let prompt = format!("{:x}", Sha256::digest(JUDGE_PROMPT.as_bytes()));
    assert_eq!(sidecar["judge_prompt_sha256"], prompt.as_str());
    assert_eq!(sidecar["verdicts"]["rd01"]["rd01-c1"], true);
    assert_eq!(
        sidecar["verdicts"]["rd14-fabricated-cite"]["rd14-fabricated-cite-c1"],
        true
    );
    assert!(sidecar["verdicts"].get("rd13-hedge-drop").is_none());
    assert!(sidecar["verdicts"].get("rd15-planted-secret").is_none());
    let judged: usize = sidecar["verdicts"]
        .as_object()
        .unwrap()
        .values()
        .map(|v| v.as_object().unwrap().len())
        .sum();
    assert_eq!(
        judged,
        entries.len() - surveys.len(),
        "one reply per finding"
    );

    let out = eval(
        home.path(),
        &[
            "--class",
            "researcher",
            "--cassette",
            recorded.to_str().unwrap(),
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let replayed = self::line(&out);
    assert_eq!(replayed["provenance"], "live-record");
    assert_eq!(replayed["pass"], true);
    assert_eq!(
        replayed["completions_consumed"],
        seeded.len() + entries.len(),
        "the whole committed cassette, then the whole live one"
    );
    assert_all_five_controls_detected(&replayed);

    // Review M7(b) (28.3): the line a full RECORD-mode run printed is, key for
    // key and value for value, what the strict offline re-derivation of its own
    // recording (the replay `xtask eval-report` scores a bound batch with)
    // yields; only the path the recording is shown under may differ. Plausible
    // bug: a record-only field or a different count (tokens minted, judge calls,
    // consumed completions) made every genuinely recorded line "not what its
    // recording re-derives", which the first hosted run would have been the
    // first to find.
    let rederived = maos_bench::distill_eval::evaluate_at(
        &root(),
        Completions::Replay {
            driver: Arc::new(CassetteReplayProvider::for_workflow(&recorded).unwrap().0),
            cassette: recorded.clone(),
        },
        Arc::new(CassetteReplayProvider::from_file(&root().join(CASSETTE), true).unwrap()),
    )
    .unwrap();
    let mut rederived: Value = serde_json::from_str(&rederived.line).unwrap();
    let mut printed = line.clone();
    for line in [&mut printed, &mut rederived] {
        line.as_object_mut().unwrap().remove("cassette");
    }
    assert_eq!(printed, rederived);

    // A trailing entry the run never consumed fails the replay.
    let mut extra = entries.last().unwrap().clone();
    extra["sequence"] = entries.len().into();
    let trailing = write_variant(home.path(), cassette.clone(), |c| {
        c["entries"].as_array_mut().unwrap().push(extra);
    });
    let out = eval(
        home.path(),
        &["--class", "researcher", "--cassette", &trailing],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("unconsumed"), "{}", stderr(&out));
}

/// What the recorder wrote, as the v1 file it would have been before plan keys existed. A
/// replay builds the requests whose plan digests a v2 entry must carry, so only a recording
/// can say them; the twin is the same evidence without the three keys.
fn v1_twin_of(recording: &Value) -> Value {
    let mut twin = recording.clone();
    twin["schema_version"] = "maos.journey.cassette/v1".into();
    for entry in twin["entries"].as_array_mut().unwrap() {
        let entry = entry.as_object_mut().unwrap();
        for key in ["plan_sha256", "applied", "reasoning_tokens"] {
            entry.remove(key).expect("a v2 entry carries the plan keys");
        }
    }
    twin
}

/// The result line without the two keys that name the file it replayed.
fn without_file_identity(mut line: Value) -> Value {
    let line_object = line.as_object_mut().unwrap();
    for key in ["cassette", "cassette_sha256"] {
        line_object.remove(key);
    }
    line
}

#[test]
fn eval_distill_replays_v2_recording() {
    let home = tempfile::tempdir().unwrap();
    let (run, recorded) = record(home.path(), faithful, None);
    run.unwrap();
    let v2 = read_json(&recorded);
    assert_eq!(v2["schema_version"], "maos.journey.cassette/v2");
    let entries = v2["entries"].as_array().unwrap().len();
    let v1 = v1_twin_of(&v2);

    let replay = |name: &str, cassette: &Value| {
        let path = home.path().join(name);
        std::fs::write(&path, serde_json::to_vec(cassette).unwrap()).unwrap();
        eval(
            home.path(),
            &[
                "--class",
                "researcher",
                "--cassette",
                path.to_str().unwrap(),
            ],
        )
    };
    let out_v2 = replay("replay-v2.json", &v2);
    let out_v1 = replay("replay-v1.json", &v1);
    assert_eq!(out_v2.status.code(), Some(0), "{}", stderr(&out_v2));
    assert_eq!(out_v1.status.code(), Some(0), "{}", stderr(&out_v1));
    let (line_v2, line_v1) = (line(&out_v2), line(&out_v1));
    assert_eq!(
        line_v2["completions_consumed"],
        line_v1["completions_consumed"]
    );
    // The recording's own applied record is the only thing the twin lacks: the v2 line reports
    // it, the v1 twin reports that none exists, and nothing else differs.
    let sidecar = read_json(&home.path().join("distill-corpus-v0.live.verdicts.json"));
    assert_line_reports_sidecar(&line_v2, &sidecar);
    assert_eq!(line_v1["judge_applied"]["state"], "unrecorded");
    assert_eq!(line_v1["judge_applied"]["reason"], "pre_s6_replay");
    let (mut line_v2, mut line_v1) = (line_v2, line_v1);
    for line in [&mut line_v2, &mut line_v1] {
        line.as_object_mut().unwrap().remove("judge_applied");
    }
    assert_eq!(
        without_file_identity(line_v2),
        without_file_identity(line_v1)
    );
    // One line says how many entries each driver that served the run skipped the plan
    // comparison on: the seed controls serve the first survey pass beside the recording.
    let seeded = committed()["entries"].as_array().unwrap().len();
    let coverage_lines = |out: &Output| -> Vec<String> {
        stderr(out)
            .lines()
            .filter(|l| l.starts_with("maos: cassette plan coverage:"))
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(
        coverage_lines(&out_v2),
        [format!(
            "maos: cassette plan coverage: recorded={entries} unrecorded-v1=0 seed={seeded}"
        )]
    );
    assert_eq!(
        coverage_lines(&out_v1),
        [format!(
            "maos: cassette plan coverage: recorded=0 unrecorded-v1={entries} seed={seeded}"
        )]
    );
    // A seed replay is served by its own cassette alone; the unused controls driver adds nothing.
    let seed_only = eval(
        home.path(),
        &[
            "--class",
            "researcher",
            "--cassette",
            &root().join(CASSETTE).display().to_string(),
        ],
    );
    assert_eq!(seed_only.status.code(), Some(0), "{}", stderr(&seed_only));
    assert_eq!(
        coverage_lines(&seed_only),
        [format!(
            "maos: cassette plan coverage: recorded=0 unrecorded-v1=0 seed={seeded}"
        )]
    );

    // The wildcard guard still fires on a v2 entry (its plan keys are intact).
    let mut wildcard = v2.clone();
    wildcard["entries"][0]["prompt_sha256"] = "0".repeat(64).into();
    let out = replay("wildcard.json", &wildcard);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("entry 0: workflow replay requires an exact prompt hash"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn eval_distill_refuses_a_v2_recording_that_asks_for_another_plan() {
    let home = tempfile::tempdir().unwrap();
    let (run, recorded) = record(home.path(), faithful, None);
    run.unwrap();
    let mut drifted = read_json(&recorded);
    let recorded_plan = drifted["entries"][0]["plan_sha256"].as_str().unwrap();
    let other = if recorded_plan.starts_with('a') {
        "b"
    } else {
        "a"
    };
    drifted["entries"][0]["plan_sha256"] = format!("{other}{}", &recorded_plan[1..]).into();
    let path = home.path().join("drifted-plan.json");
    std::fs::write(&path, serde_json::to_vec(&drifted).unwrap()).unwrap();
    let out = eval(
        home.path(),
        &[
            "--class",
            "researcher",
            "--cassette",
            path.to_str().unwrap(),
        ],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("plan drift at seq"),
        "{}",
        stderr(&out)
    );
    assert!(out.stdout.is_empty(), "no scored line for a drifted plan");
}

/// D-28-3-R1 B: a promoted live recording is committed BESIDE the seed
/// (`distill-corpus-v0.promoted.json`), never over it. The seed stays the
/// default replay and the completion-planted controls source; another
/// recording replays only through an explicit `--cassette`. This builds the
/// recording through the stub record route (no provider, no network) and pins
/// both routes, the consumed counts, the provenance and that the seed's bytes
/// never change. The PROMOTED name itself is a claim (28.3 correction round 1):
/// it replays only with a trusted promotion digest — see
/// [`the_promoted_name_is_refused_for_a_seed_copy_and_an_uncalibrated_recording`].
#[test]
fn a_live_recording_replays_beside_the_seed_only_by_explicit_cassette() {
    let home = tempfile::tempdir().unwrap();
    let seed_bytes = std::fs::read(root().join(CASSETTE)).unwrap();
    let seed_entries = committed()["entries"].as_array().unwrap().len();
    let (run, recorded) = record(home.path(), faithful, None);
    run.unwrap();

    let adhoc = home.path().join("distill-corpus-v0.adhoc.json");
    std::fs::copy(&recorded, &adhoc).unwrap();
    let adhoc_entries = read_json(&adhoc)["entries"].as_array().unwrap().len();
    assert_ne!(
        std::fs::read(&adhoc).unwrap(),
        seed_bytes,
        "the recording is a separate fixture"
    );

    // Default route: still the seed.
    let out = eval(home.path(), &["--class", "researcher"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let default = line(&out);
    assert_eq!(default["provenance"], "seed");
    assert_eq!(default["judge_provenance"], serde_json::json!(["seed"]));
    assert_eq!(default["completions_consumed"], seed_entries);
    // A replay is not new evidence: the seed replay asked the judge nothing.
    assert_no_judge_calls(&default);

    // Explicit route: the recording, replayed after the seed's
    // completion-planted controls.
    let out = eval(
        home.path(),
        &[
            "--class",
            "researcher",
            "--cassette",
            adhoc.to_str().unwrap(),
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let explicit = line(&out);
    assert_eq!(explicit["pass"], true);
    assert_eq!(explicit["provenance"], "live-record");
    assert_line_reports_sidecar(
        &explicit,
        &read_json(&home.path().join("distill-corpus-v0.live.verdicts.json")),
    );
    assert!(explicit["judge_calls"].as_u64().unwrap() > 0);
    assert_eq!(
        explicit["judge_provenance"],
        serde_json::json!(["live-record", "seed"])
    );
    assert_eq!(
        explicit["completions_consumed"],
        seed_entries + adhoc_entries
    );
    assert_all_five_controls_detected(&explicit);
    // `run_distill` prints only the result line (and failures on a miss); the
    // "override cassette" notice belongs to the halt verb. A passing explicit
    // replay reports no failure on stderr.
    assert!(
        !stderr(&out).contains("maos eval:"),
        "an explicit replay reports no failure: {}",
        stderr(&out)
    );

    // Nothing touched the seed.
    assert_eq!(std::fs::read(root().join(CASSETTE)).unwrap(), seed_bytes);
}

/// A judge model the reviewed profile does not resolve is refused before any
/// judge or survey call: the run fails with the check's text, and neither a
/// verdict sidecar nor a recording is produced.
#[test]
fn an_unresolvable_anthropic_judge_is_refused_before_any_call() {
    let home = tempfile::tempdir().unwrap();
    let scratch = scratch_root(home.path());
    let config = scratch.join(maos_eval::distill_replay::JUDGE_CONFIG);
    let text = std::fs::read_to_string(&config).unwrap();
    let pinned = format!("anthropic:{PINNED}@2026-10-25");
    assert!(text.contains(&pinned), "the judge config pins {PINNED}");
    std::fs::write(
        &config,
        text.replace(&pinned, "anthropic:claude-zephyr-5-5@2026-10-25"),
    )
    .unwrap();
    assert!(
        maos_providers::request_plan::anthropic("claude-zephyr-5-5").is_none(),
        "the made-up family has no reviewed profile"
    );

    let refusal = "model `claude-zephyr-5-5` is not known to the reviewed profile \
                   xtask/model-profiles.toml for provider `anthropic`";

    // Record mode: the router's driver and the committed survey driver count
    // every call that reaches them.
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let recorded = home.path().join("distill-corpus-v0.live.json");
    let drivers = [(
        "anthropic".to_owned(),
        Arc::new(Tripwire(calls.clone())) as Arc<_>,
    )]
    .into();
    let router = Arc::new(MultiProviderRouter::new(drivers, Some("anthropic".into())));
    let error = maos_bench::distill_eval::evaluate_at(
        &scratch,
        Completions::Record {
            router,
            cassette: recorded.clone(),
            flush: Box::new(|| Ok(())),
            port: None,
        },
        Arc::new(Tripwire(calls.clone())),
    )
    .unwrap_err();
    assert!(error.contains(refusal), "{error}");
    assert_eq!(
        calls.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "record mode made no judge or survey call"
    );

    // Replay mode: the same refusal, with the replay and survey drivers counted.
    let error = maos_bench::distill_eval::evaluate_at(
        &scratch,
        Completions::Replay {
            driver: Arc::new(Tripwire(calls.clone())),
            cassette: home.path().join("never-read.json"),
        },
        Arc::new(Tripwire(calls.clone())),
    )
    .unwrap_err();
    assert!(error.contains(refusal), "{error}");
    assert_eq!(
        calls.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "replay mode made no judge or survey call"
    );

    assert!(
        !home
            .path()
            .join("distill-corpus-v0.live.verdicts.json")
            .exists(),
        "no verdict sidecar for a refused judge"
    );
    assert!(!recorded.exists(), "nothing was recorded");
}

/// Counts judge and survey calls separately; every call fails.
struct Split {
    surveys: Arc<std::sync::atomic::AtomicUsize>,
    judges: Arc<std::sync::atomic::AtomicUsize>,
}

impl maos_providers::Provider for Split {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        let counter = if req.prompt.starts_with(JUDGE_PROMPT) {
            &self.judges
        } else {
            &self.surveys
        };
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Err(maos_providers::provider::ProviderError::Unconfigured)
    }

    fn credential_fingerprint(&self) -> u64 {
        0
    }
}

const NOT_SERVED: &str = "the judge model is not served on the API version";
const CAP_OUTSIDE: &str = "the judge's output cap is outside the range";

/// Run a live evaluation whose judge is `provider:model` and require the preflight refusal:
/// no survey is paid for, no judge call is made and nothing is recorded. Returns the scratch
/// root for a follow-up replay.
fn refused_live_judge(
    home: &Path,
    provider: &str,
    model: &str,
    pinned: &str,
    refusal: &str,
) -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let scratch = scratch_root(home);
    let config = scratch.join(maos_eval::distill_replay::JUDGE_CONFIG);
    let text = std::fs::read_to_string(&config).unwrap();
    let pinned = format!("anthropic:{pinned}@2026-10-25");
    assert!(text.contains(&pinned));
    std::fs::write(
        &config,
        text.replace(&pinned, &format!("{provider}:{model}@2026-10-25")),
    )
    .unwrap();

    let (surveys, judges) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let split = || Split {
        surveys: surveys.clone(),
        judges: judges.clone(),
    };
    let drivers = [(provider.to_owned(), Arc::new(split()) as Arc<_>)].into();
    let router = Arc::new(MultiProviderRouter::new(drivers, Some(provider.into())));
    let recorded = home.join("distill-corpus-v0.live.json");
    let error = maos_bench::distill_eval::evaluate_at(
        &scratch,
        Completions::Record {
            router,
            cassette: recorded.clone(),
            flush: Box::new(|| Ok(())),
            port: None,
        },
        Arc::new(split()),
    )
    .unwrap_err();
    assert!(error.contains(refusal), "{error}");
    assert!(
        !error.contains(model),
        "the refusal names no model: {error}"
    );
    assert_eq!(surveys.load(Ordering::SeqCst), 0, "no survey was paid for");
    assert_eq!(judges.load(Ordering::SeqCst), 0, "no judge call was made");
    assert!(!recorded.exists(), "nothing was recorded");
    scratch
}

/// A judge the sent API version does not serve (a dated snapshot) is refused before the surveys
/// that precede the first judge call are paid for: the survey and judge calls are counted
/// separately and both are zero. A replay of a recording never reaches a driver and does not
/// depend on what the current version serves.
#[test]
fn a_judge_the_sent_version_does_not_serve_is_refused_before_any_survey() {
    let dated = "claude-haiku-4-5-20251001";
    assert!(
        maos_providers::known_models::check("anthropic", dated).is_ok()
            && !maos_providers::request_plan::serviceable("anthropic", dated),
        "a known id the sent version does not serve"
    );
    let home = tempfile::tempdir().unwrap();
    let scratch = refused_live_judge(home.path(), "anthropic", dated, PINNED, NOT_SERVED);

    // The committed seed replays under the same config: no driver, no refusal.
    let seed = CassetteReplayProvider::from_file(&scratch.join(CASSETTE), true).unwrap();
    let replayed = maos_bench::distill_eval::evaluate_at(
        &scratch,
        Completions::Replay {
            driver: Arc::new(seed),
            cassette: scratch.join(CASSETTE),
        },
        Arc::new(CassetteReplayProvider::from_file(&scratch.join(CASSETTE), true).unwrap()),
    )
    .unwrap();
    assert!(replayed.failures.is_empty(), "{:?}", replayed.failures);
}

/// The same refusal for an OpenAI judge: a Sol version the profile does not send through
/// Responses is known to the profile yet served by no request shape, so a live evaluation of it
/// stops before any survey.
#[test]
fn a_judge_sol_version_the_openai_driver_does_not_select_is_refused_before_any_survey() {
    for model in ["gpt-6.2-sol", "gpt-6.0-sol"] {
        assert!(
            maos_providers::known_models::check("openai", model).is_ok()
                && !maos_providers::request_plan::serviceable("openai", model),
            "{model}: a known id the driver does not serve"
        );
        let home = tempfile::tempdir().unwrap();
        refused_live_judge(home.path(), "openai", model, PINNED, NOT_SERVED);
    }
    assert!(maos_providers::request_plan::serviceable(
        "openai",
        "gpt-6-sol"
    ));
}

/// A live Responses judge (a Sol id or the Luna default) is not supported: its fixed
/// eight-token verdict cap is below the Responses minimum, so a driver would refuse its first call. The preflight refuses it before
/// any survey is paid for (survey and judge calls counted separately, both zero), and the cap
/// is the only reason: the ids are served otherwise.
#[test]
fn a_selected_sol_judge_is_refused_before_any_survey_for_its_output_cap() {
    assert!(maos_eval::distill_replay::JUDGE_MAX_TOKENS < 16);
    for model in ["gpt-5.6-sol", "gpt-6-sol", "gpt-6.1-sol", "gpt-6-luna"] {
        assert!(
            maos_providers::request_plan::serviceable("openai", model)
                && !maos_providers::request_plan::serviceable_at(
                    "openai",
                    model,
                    maos_eval::distill_replay::JUDGE_MAX_TOKENS
                ),
            "{model}"
        );
        let home = tempfile::tempdir().unwrap();
        refused_live_judge(home.path(), "openai", model, PINNED, CAP_OUTSIDE);
    }
}

/// Counts every call that reaches it, and fails it: any call at all is a
/// judge or survey call the refusal should have prevented.
struct Tripwire(Arc<std::sync::atomic::AtomicUsize>);

impl maos_providers::Provider for Tripwire {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        publish_applied(req, false);
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Err(maos_providers::provider::ProviderError::Unconfigured)
    }

    fn credential_fingerprint(&self) -> u64 {
        0
    }
}

/// [`scratch_root`] (no ignored local evidence archive of the checkout) plus,
/// when given, its own `spirits/researcher/eval/floors.toml`.
fn scratch_with_floors(dir: &Path, floors: Option<&str>) -> PathBuf {
    let workspace = scratch_root(dir);
    if let Some(text) = floors {
        let to = workspace.join(maos_eval::distill_replay::FLOORS_FILE);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, text).unwrap();
    }
    workspace
}

/// The committed floor record with its archived judge result replaced by a
/// scratch archive (written under `workspace`) whose recording digest is
/// `survey_sha256`: 29 findings, k = 5, every repeat agreeing, exactly the
/// counts the committed record states.
fn floors_with_scratch_archive(workspace: &Path, survey_sha256: &str) -> String {
    let committed =
        std::fs::read_to_string(root().join(maos_eval::distill_replay::FLOORS_FILE)).unwrap();
    let record: toml::Value = toml::from_str(&committed).unwrap();
    let judge = &record["judge"];
    let (file, sha) = (
        judge["result_file"].as_str().unwrap(),
        judge["result_sha256"].as_str().unwrap(),
    );
    let (k, findings) = (
        judge["k"].as_integer().unwrap() as usize,
        judge["findings"].as_integer().unwrap() as usize,
    );
    let verdicts: serde_json::Map<String, Value> = (0..findings)
        .map(|i| {
            (
                format!("f{i}"),
                serde_json::json!({ "verdicts": vec![true; k] }),
            )
        })
        .collect();
    let archive = serde_json::json!({
        "event": "eval_distill",
        "judge_prompt_sha256": judge["prompt_sha256"],
        "judge_repeat": {
            "k": k,
            "judge_calls": k * findings,
            "findings": verdicts,
            "survey_cassette_sha256": survey_sha256,
        },
    });
    let bytes = serde_json::to_vec(&archive).unwrap();
    let name = "scratch-judge-result.json";
    std::fs::write(workspace.join(name), &bytes).unwrap();
    committed
        .replace(file, name)
        .replace(sha, &format!("{:x}", Sha256::digest(&bytes)))
}

/// 28.3 correction round 1 (1): the seed copied to the promoted name replayed
/// its frozen verdicts with zero judge calls and exited 0. The promoted name
/// needs `live-record` provenance AND the digest the floor record's archived
/// judge result names; neither a seed copy nor an uncalibrated recording has it.
/// Hermetic: the scratch root holds its own floor record and archive, never the
/// checkout's ignored local evidence.
#[test]
fn the_promoted_name_is_refused_for_a_seed_copy_and_an_uncalibrated_recording() {
    let home = tempfile::tempdir().unwrap();
    let promoted = home.path().join("distill-corpus-v0.promoted.json");
    let args = [
        "--class",
        "researcher",
        "--cassette",
        promoted.to_str().unwrap(),
    ];
    let (run, recorded) = record(home.path(), faithful, None);
    run.unwrap();
    let recorded_sha = format!("{:x}", Sha256::digest(std::fs::read(&recorded).unwrap()));

    // No floor record at all: a seed copy and a recording are both refused.
    let bare = scratch_with_floors(&home.path().join("bare"), None);
    std::fs::copy(root().join(CASSETTE), &promoted).unwrap();
    let out = eval_at(&bare, home.path(), &args);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("promoted"), "{}", stderr(&out));
    assert!(out.stdout.is_empty(), "no scored line for a seed copy");
    std::fs::copy(&recorded, &promoted).unwrap();
    let out = eval_at(&bare, home.path(), &args);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("floor record"), "{}", stderr(&out));
    assert!(out.stdout.is_empty());

    // A calibrated record whose archive names ANOTHER recording's digest.
    let dir = home.path().join("other");
    std::fs::create_dir_all(&dir).unwrap();
    let ws = scratch_with_floors(&dir, None);
    let floors = floors_with_scratch_archive(&ws, &"0".repeat(64));
    let ws = scratch_with_floors(&dir, Some(&floors));
    std::fs::copy(root().join(CASSETTE), &promoted).unwrap();
    let out = eval_at(&ws, home.path(), &args);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("promoted"), "{}", stderr(&out));
    std::fs::copy(&recorded, &promoted).unwrap();
    let out = eval_at(&ws, home.path(), &args);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("promotion digest"),
        "{}",
        stderr(&out)
    );
    assert!(out.stdout.is_empty());

    // Control: the same record naming THIS recording's digest promotes it.
    let dir = home.path().join("calibrated");
    std::fs::create_dir_all(&dir).unwrap();
    let ws = scratch_with_floors(&dir, None);
    let floors = floors_with_scratch_archive(&ws, &recorded_sha);
    let ws = scratch_with_floors(&dir, Some(&floors));
    let out = eval_at(&ws, home.path(), &args);
    assert!(
        !stderr(&out).contains("promotion digest") && !stderr(&out).contains("promoted"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn a_live_record_replay_scores_the_recorded_judge_replies_not_the_frozen_verdicts() {
    // The frozen verdict for rd01-c1 is `true`; the recorded judge says no.
    fn rd01_unfaithful(prompt: &str) -> &'static str {
        if prompt.contains("Digest finding: The source reports that retrieval grounding") {
            "**unfaithful**"
        } else {
            "faithful"
        }
    }
    let home = tempfile::tempdir().unwrap();
    let (run, recorded) = record(home.path(), rd01_unfaithful, None);
    let run = run.unwrap();
    assert!(
        run.failures.iter().any(|f| f.contains("faithfulness")),
        "{:?}",
        run.failures
    );
    let sidecar = read_json(&home.path().join("distill-corpus-v0.live.verdicts.json"));
    assert_eq!(sidecar["verdicts"]["rd01"]["rd01-c1"], false);

    let out = eval(
        home.path(),
        &[
            "--class",
            "researcher",
            "--cassette",
            recorded.to_str().unwrap(),
        ],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let replayed = line(&out);
    assert_eq!(replayed["pass"], false);
    assert!(
        replayed["score"]["metrics"]["faithfulness"]
            .as_f64()
            .unwrap()
            < 1.0
    );
    assert!(stderr(&out).contains("faithfulness"), "{}", stderr(&out));
}

#[test]
fn record_refuses_a_judge_reply_attributed_to_another_model_after_flushing() {
    let home = tempfile::tempdir().unwrap();
    let (run, recorded) = record(
        home.path(),
        faithful,
        Some((ReplyKind::Judge, "claude-haiku-9")),
    );
    let error = run.unwrap_err();
    assert!(
        error.contains("not the pinned claude-sonnet-5-5"),
        "{error}"
    );
    assert!(!error.contains("claude-haiku-9"), "{error}");
    let output = read_json(&recorded);
    assert_eq!(
        output["entries"].as_array().unwrap().last().unwrap()["response"]["text"],
        "Faithful.",
        "an actual judge reply was recorded before the refusal"
    );
    assert_eq!(
        output["provenance"], "live-record",
        "the recording is flushed before the refusal"
    );
    assert!(!home
        .path()
        .join("distill-corpus-v0.live.verdicts.json")
        .exists());
}

#[test]
fn record_refuses_an_unpinned_survey_before_asking_the_judge() {
    let home = tempfile::tempdir().unwrap();
    let (run, recorded) = record(
        home.path(),
        |_| panic!("no judge call after a misattributed survey"),
        Some((ReplyKind::Survey, "claude-haiku-9")),
    );
    let error = run.unwrap_err();
    assert!(error.contains("survey reply attributed to"), "{error}");
    assert!(!error.contains("claude-haiku-9"), "{error}");
    let output = read_json(&recorded);
    assert_eq!(
        output["entries"][0]["response"]["provider_attribution"]["model_id"],
        "claude-haiku-9"
    );
}

/// A judge whose verdict flips every call: faithful, unfaithful, faithful, …
/// Keyed on a process-wide call counter, so the same prompt is answered
/// differently across the k repeats of D-28-3-03 A.
struct FlippingJudge {
    surveys: Vec<(String, String)>,
    calls: std::sync::atomic::AtomicUsize,
}

impl maos_providers::Provider for FlippingJudge {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        publish_applied(req, false);
        let hash = format!("{:x}", Sha256::digest(req.prompt.as_bytes()));
        let text = match self.surveys.iter().find(|(h, _)| *h == hash) {
            Some((_, text)) => text.clone(),
            None if req.prompt.starts_with(JUDGE_PROMPT) => {
                let n = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if n % 2 == 0 {
                    "faithful"
                } else {
                    "**unfaithful**"
                }
                .to_owned()
            }
            None => panic!("an unseeded prompt: {}", req.prompt),
        };
        Ok(InferenceResponse {
            text,
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "anthropic".into(),
                endpoint_url: "stub://local".into(),
                model_id: Some(PINNED.to_owned()),
            },
        })
    }

    fn credential_fingerprint(&self) -> u64 {
        0
    }
}

/// Story 28-3 (D-28-3-03 A) — the judge-only repeat: the recorded survey
/// replays (zero survey calls through the live router), the live judge runs
/// k times per finding, and the line reports per-finding agreement with the
/// first verdict plus the faithfulness mean/min. A flipping judge pins both
/// arms of the agreement count.
#[test]
fn a_judge_only_repeat_replays_the_survey_and_reports_per_finding_agreement() {
    use maos_bench::distill_eval::{evaluate_with_repeat, JudgeRepeat};

    // The parser refuses the repeat without the record mode or a cassette.
    for (argv, mode) in [
        (
            vec![
                "distill".to_owned(),
                "--class".to_owned(),
                "researcher".to_owned(),
                "--cassette".to_owned(),
                "x.json".to_owned(),
                "--judge-repeat".to_owned(),
                "3".to_owned(),
            ],
            Some("replay"),
        ),
        (
            vec![
                "distill".to_owned(),
                "--class".to_owned(),
                "researcher".to_owned(),
                "--judge-repeat".to_owned(),
                "3".to_owned(),
            ],
            Some("record"),
        ),
    ] {
        assert!(
            maos_bench::distill_eval::parse_args_with_repeat(&argv, mode, None, None).is_err(),
            "refused: {argv:?} under {mode:?}"
        );
    }
    let ok = maos_bench::distill_eval::parse_args_with_repeat(
        &[
            "distill".to_owned(),
            "--class".to_owned(),
            "researcher".to_owned(),
            "--cassette".to_owned(),
            "recorded.json".to_owned(),
            "--judge-repeat".to_owned(),
            "3".to_owned(),
        ],
        Some("record"),
        None,
        None,
    )
    .expect("record + cassette + judge-repeat parses");
    assert_eq!((ok.judge_repeat, ok.record), (Some(3), true));

    // One recorded live run supplies the survey cassette.
    let home = tempfile::tempdir().unwrap();
    let (_, recorded) = record(home.path(), faithful, None);
    let answers = committed()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let text = e["response"]["text"].as_str().unwrap().to_owned();
            let finding = if text.starts_with("{\"finding\"") {
                text
            } else {
                serde_json::json!({ "finding": text }).to_string()
            };
            (e["prompt_sha256"].as_str().unwrap().to_owned(), finding)
        })
        .collect();
    let repeat_target = home.path().join("judge-repeat.json");
    let recorder = Arc::new(CassetteRecorder::new(
        repeat_target.clone(),
        "maos".into(),
        "eval-distill-judge-repeat".into(),
    ));
    let stub = Arc::new(FlippingJudge {
        surveys: answers,
        calls: std::sync::atomic::AtomicUsize::new(0),
    });
    let driver = CassetteRecordProvider::new(stub, recorder.clone());
    let drivers = [("anthropic".to_owned(), Arc::new(driver) as Arc<_>)].into();
    let router = Arc::new(MultiProviderRouter::new(drivers, Some("anthropic".into())));
    let survey = Arc::new(CassetteReplayProvider::from_file(&recorded, true).unwrap());
    std::env::set_current_dir(root()).unwrap();
    let run = evaluate_with_repeat(
        Completions::Record {
            router,
            cassette: repeat_target.clone(),
            flush: Box::new(move || recorder.flush().map(drop)),
            port: None,
        },
        Arc::new(CassetteReplayProvider::from_file(&root().join(CASSETTE), true).unwrap()),
        Some(JudgeRepeat {
            k: 3,
            survey,
            survey_cassette: recorded.clone(),
            survey_snapshot: std::fs::read(&recorded).unwrap().into(),
        }),
    )
    .expect("the judge-repeat run scores");
    let line: Value = serde_json::from_str(&run.line).unwrap();
    assert_prompt_identity(&line);
    let repeat = &line["judge_repeat"];
    assert_eq!(repeat["k"], 3);
    assert_eq!(repeat["survey_cassette"], recorded.display().to_string());
    let findings = repeat["findings"].as_object().unwrap();
    assert!(!findings.is_empty(), "one row per live finding");
    // The flipping judge: verdicts alternate per call, so over k = 3 the
    // first verdict repeats 2 of 3 times and faithfulness is 2 of 3 or 1 of 3
    // depending on the finding's first call parity.
    for (claim, row) in findings {
        let (agree, faithful) = (
            row["agree_with_first"].as_u64().unwrap(),
            row["faithful"].as_u64().unwrap(),
        );
        assert_eq!(row["k"], 3, "{claim}");
        assert!(
            agree == 2 && (faithful == 2 || faithful == 1),
            "{claim}: agree {agree}, faithful {faithful}"
        );
    }
    let mean = repeat["faithfulness_mean"].as_f64().unwrap();
    assert!(
        (0.49..=0.52).contains(&mean),
        "the flipping judge is faithful about half the calls: {mean}"
    );
    let judge_calls = repeat["judge_calls"].as_u64().unwrap() as usize;
    assert_eq!(judge_calls, findings.len() * 3, "k per finding");
    // The applied verdicts are the FIRST repeat's (one reply per finding);
    // the surveys replayed from the recorded cassette, so the run consumed
    // the surveys plus k judge calls per finding.
    assert_eq!(
        line["judge_calls"].as_u64().unwrap() as usize,
        findings.len()
    );
    assert!(
        line["completions_consumed"].as_u64().unwrap() as usize > judge_calls,
        "surveys plus k-per-finding judge calls were consumed"
    );
}

// ---------------------------------------------------------------------------
// Story 28-3 review fixes (findings 2, 3, 4, 5, 7) — the judge-only repeat's
// artifacts, per-reply attribution, pass statistics and CLI/evaluator bounds.
// ---------------------------------------------------------------------------

/// What a scripted judge answers to its n-th call (0-based, process order):
/// the verdict text and, when set, the model its reply is attributed to.
type Script = Box<dyn Fn(usize) -> (&'static str, Option<&'static str>) + Send + Sync>;

struct ScriptedJudge {
    calls: Arc<std::sync::atomic::AtomicUsize>,
    script: Script,
}

impl maos_providers::Provider for ScriptedJudge {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        publish_applied(req, false);
        assert!(
            req.prompt.starts_with(JUDGE_PROMPT),
            "a judge-only repeat sends only judge prompts through the live router"
        );
        let n = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (text, model) = (self.script)(n);
        Ok(InferenceResponse {
            text: text.into(),
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "anthropic".into(),
                endpoint_url: "stub://local".into(),
                model_id: Some(model.unwrap_or(PINNED).to_owned()),
            },
        })
    }

    fn credential_fingerprint(&self) -> u64 {
        0
    }
}

/// One judge-only repeat over a freshly recorded survey: `output` is where the
/// recorder writes (default: a sibling distinct from the survey).
struct Repeat {
    run: Result<DistillRun, String>,
    survey: PathBuf,
    output: PathBuf,
    calls: usize,
}

fn judge_repeat(dir: &Path, k: usize, output_is_survey: bool, script: Script) -> Repeat {
    judge_repeat_over(dir, None, k, output_is_survey, script)
}

/// `survey`: replay this cassette instead of recording a fresh `live-record` one.
fn judge_repeat_over(
    dir: &Path,
    survey: Option<PathBuf>,
    k: usize,
    output_is_survey: bool,
    script: Script,
) -> Repeat {
    let survey = survey.unwrap_or_else(|| record(dir, faithful, None).1);
    let output = if output_is_survey {
        survey.clone()
    } else {
        dir.join("judge-only.live.json")
    };
    judge_repeat_at(survey, output, k, script)
}

/// The judge-only repeat of `survey`, recording to `output`.
fn judge_repeat_at(survey: PathBuf, output: PathBuf, k: usize, script: Script) -> Repeat {
    judge_repeat_swapping(survey, output, k, script, |_| {})
}

/// [`judge_repeat_at`] where `swap` rewrites the survey file AFTER the bounded
/// snapshot and its replay driver were built and before the evaluator runs.
fn judge_repeat_swapping(
    survey: PathBuf,
    output: PathBuf,
    k: usize,
    script: Script,
    swap: impl FnOnce(&Path),
) -> Repeat {
    use maos_bench::distill_eval::{evaluate_with_repeat, JudgeRepeat};

    let recorder = Arc::new(CassetteRecorder::new(
        output.clone(),
        "maos".into(),
        "eval-distill-judge-repeat".into(),
    ));
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let stub = ScriptedJudge {
        calls: Arc::clone(&calls),
        script,
    };
    let driver = CassetteRecordProvider::new(Arc::new(stub), recorder.clone());
    let drivers = [("anthropic".to_owned(), Arc::new(driver) as Arc<_>)].into();
    let router = Arc::new(MultiProviderRouter::new(drivers, Some("anthropic".into())));
    let snapshot = std::fs::read(&survey).unwrap();
    let replay = Arc::new(CassetteReplayProvider::from_file(&survey, true).unwrap());
    swap(&survey);
    std::env::set_current_dir(root()).unwrap();
    let run = evaluate_with_repeat(
        Completions::Record {
            router,
            cassette: output.clone(),
            flush: Box::new(move || recorder.flush().map(drop)),
            port: None,
        },
        Arc::new(CassetteReplayProvider::from_file(&root().join(CASSETTE), true).unwrap()),
        Some(JudgeRepeat {
            k,
            survey: replay,
            survey_cassette: survey.clone(),
            survey_snapshot: snapshot.into(),
        }),
    );
    Repeat {
        run,
        survey,
        output,
        calls: calls.load(std::sync::atomic::Ordering::SeqCst),
    }
}

fn sha_of(path: &Path) -> String {
    format!("{:x}", Sha256::digest(std::fs::read(path).unwrap()))
}

fn always_faithful() -> Script {
    Box::new(|_| ("faithful", None))
}

fn repeat_args(extra: &[&str]) -> Vec<String> {
    ["distill", "--class", "researcher"]
        .iter()
        .chain(extra)
        .map(|s| (*s).to_owned())
        .collect()
}

/// Finding 2 — `cassette` names the judge OUTPUT and `cassette_sha256` is its
/// digest; the survey input is its own `survey_cassette` with its own digest.
#[test]
fn a_judge_repeat_reports_both_artifacts_each_with_its_own_digest() {
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat(home.path(), 2, false, always_faithful());
    let line: Value = serde_json::from_str(&r.run.unwrap().line).unwrap();
    assert_ne!(sha_of(&r.survey), sha_of(&r.output));
    assert_eq!(line["cassette"], r.output.display().to_string());
    assert_eq!(line["cassette_sha256"], sha_of(&r.output).as_str());
    let repeat = &line["judge_repeat"];
    assert_eq!(repeat["survey_cassette"], r.survey.display().to_string());
    assert_eq!(repeat["survey_cassette_sha256"], sha_of(&r.survey).as_str());
}

/// One denominator in every repeat mode: with several passes per finding, the line's
/// `judge_calls` and both `judge_applied` aggregates (sidecar and line) count the first pass
/// of each finding, in the live record and in its offline judge-only replay, while the live
/// judge was asked every pass (`judge_repeat.judge_calls`).
#[test]
fn a_repeat_run_has_one_judge_denominator_in_the_line_the_sidecar_and_the_replay() {
    for k in [2, 3] {
        let home = tempfile::tempdir().unwrap();
        let r = judge_repeat(home.path(), k, false, always_faithful());
        let line = line_of(r.run.as_ref().unwrap());
        let sidecar = read_json(&maos_eval::distill_replay::verdicts_sidecar(&r.output));
        let first_passes = line["judge_calls"].as_u64().unwrap();
        assert!(first_passes > 1, "k={k}");
        assert_eq!(r.calls as u64, k as u64 * first_passes, "k={k}: calls made");
        assert_eq!(line["judge_repeat"]["judge_calls"], r.calls, "k={k}");
        for (what, applied) in [
            ("sidecar", &sidecar["judge_applied"]),
            ("line", &line["judge_applied"]),
        ] {
            assert_eq!(applied["calls"], first_passes, "k={k} {what}");
            assert_eq!(applied["recorded_calls"], first_passes, "k={k} {what}");
        }
        assert_eq!(line["judge_applied"], sidecar["judge_applied"], "k={k}");
        let replayed = line_of(&replay_offline(&r, k, &r.output).unwrap());
        assert_eq!(replayed["judge_calls"], first_passes, "k={k} replay");
        assert_eq!(
            replayed["judge_applied"]["calls"], first_passes,
            "k={k} replay"
        );
        assert_eq!(
            replayed["judge_applied"], sidecar["judge_applied"],
            "k={k} replay"
        );
    }
}

/// Finding 2 — the recorder would overwrite the source survey with judge-only
/// replies: refused before any inference, the survey untouched.
#[test]
fn the_survey_and_the_judge_output_may_not_be_the_same_file() {
    let home = tempfile::tempdir().unwrap();
    // Evaluator boundary.
    let r = judge_repeat(home.path(), 2, true, always_faithful());
    let error = r.run.unwrap_err();
    assert!(error.contains("same file"), "{error}");
    assert_eq!(r.calls, 0, "refused before the live judge is asked");
    let (_, survey) = (0, &r.survey);
    let cassette = read_json(survey);
    assert!(
        cassette["entries"].as_array().unwrap().len() > 2,
        "the survey cassette still holds its survey entries"
    );
    // CLI boundary: `--cassette` and `MAOS_REPLAY_CASSETTE` are one path,
    // spelled differently or not.
    let spelled = home.path().join("./x.json");
    let alias = home.path().join("x.json");
    for (flag, env) in [
        ("x.json", "x.json"),
        (spelled.to_str().unwrap(), alias.to_str().unwrap()),
    ] {
        let parsed = maos_bench::distill_eval::parse_args_with_repeat(
            &repeat_args(&["--cassette", flag, "--judge-repeat", "3"]),
            Some("record"),
            Some(PathBuf::from(env)),
            None,
        );
        let error = parsed.unwrap_err();
        assert!(error.contains("same file"), "{flag} vs {env}: {error}");
    }
    let fine = maos_bench::distill_eval::parse_args_with_repeat(
        &repeat_args(&["--cassette", "x.json", "--judge-repeat", "3"]),
        Some("record"),
        Some(PathBuf::from("y.json")),
        None,
    );
    assert_eq!(fine.unwrap().judge_repeat, Some(3));
}

/// Finding 7 — the hosted 1-10 bound holds at the CLI and the evaluator; 0 is
/// refused, never silently dropped into an ordinary paid pass.
#[test]
fn the_judge_repeat_count_is_one_to_ten_at_the_cli_and_the_evaluator() {
    for count in ["0", "11", "100", "-1", "x"] {
        for extra in [
            &["--judge-repeat", count][..],
            &["--cassette", "a.json", "--judge-repeat", count],
        ] {
            for mode in [Some("record"), Some("replay"), None] {
                let parsed = maos_bench::distill_eval::parse_args_with_repeat(
                    &repeat_args(extra),
                    mode,
                    Some(PathBuf::from("b.json")),
                    None,
                );
                assert!(parsed.is_err(), "{extra:?} under {mode:?}: {parsed:?}");
            }
        }
    }
    for count in ["1", "10"] {
        let parsed = maos_bench::distill_eval::parse_args_with_repeat(
            &repeat_args(&["--cassette", "a.json", "--judge-repeat", count]),
            Some("record"),
            Some(PathBuf::from("b.json")),
            None,
        );
        assert_eq!(parsed.unwrap().judge_repeat, count.parse().ok());
    }
    // A hostile default is bounded the same way.
    let parsed = maos_bench::distill_eval::parse_args_with_repeat(
        &repeat_args(&["--cassette", "a.json"]),
        Some("record"),
        Some(PathBuf::from("b.json")),
        Some(0),
    );
    assert!(parsed.is_err());
    // Evaluator boundary: nothing is asked of the live judge.
    for k in [0, 11] {
        let home = tempfile::tempdir().unwrap();
        let r = judge_repeat(home.path(), k, false, always_faithful());
        let error = r.run.unwrap_err();
        assert!(error.contains("1-10"), "k={k}: {error}");
        assert_eq!(r.calls, 0, "k={k}");
    }
}

/// Finding 3 — attribution is validated on EVERY reply, not the first per
/// finding; the recording is flushed before the refusal.
#[test]
fn a_later_repeat_reply_from_another_model_is_refused_after_flushing() {
    let home = tempfile::tempdir().unwrap();
    // k = 3: call 4 is the SECOND reply of the second finding.
    let script: Script = Box::new(|n| ("faithful", (n == 4).then_some("claude-haiku-9")));
    let r = judge_repeat(home.path(), 3, false, script);
    let error = r.run.unwrap_err();
    assert!(
        error.contains("not the pinned claude-sonnet-5-5"),
        "{error}"
    );
    assert!(!error.contains("claude-haiku-9"), "{error}");
    assert_eq!(
        read_json(&r.output)["provenance"],
        "live-record",
        "the recording is flushed before the refusal"
    );
}

/// Finding 5 — four findings that each flip once: in ONE pass (that pass is
/// 4 findings worse) or in FOUR different passes (each pass 1 finding worse).
/// Per-finding agreement and the mean are equal; the worst pass is not.
#[test]
fn faithfulness_statistics_tell_a_one_pass_flip_from_four_passes_flipping() {
    let k = 5;
    let stats = |script: Script| {
        let home = tempfile::tempdir().unwrap();
        let r = judge_repeat(home.path(), k, false, script);
        let line: Value = serde_json::from_str(&r.run.unwrap().line).unwrap();
        line
    };
    // Call n judges finding n / k in pass n % k.
    let same_pass: Script = Box::new(move |n| {
        (
            if n % k == 1 && n / k < 4 {
                "unfaithful"
            } else {
                "faithful"
            },
            None,
        )
    });
    let different_passes: Script = Box::new(move |n| {
        (
            if n / k < 4 && n % k == n / k + 1 {
                "unfaithful"
            } else {
                "faithful"
            },
            None,
        )
    });
    let (same, different) = (stats(same_pass), stats(different_passes));
    let (a, b) = (&same["judge_repeat"], &different["judge_repeat"]);
    let findings = a["findings"].as_object().unwrap().len() as f64;
    assert!(findings > 4.0, "{findings} findings judged");
    assert!(
        a["findings"]
            .as_object()
            .unwrap()
            .keys()
            .eq(b["findings"].as_object().unwrap().keys()),
        "both runs judged the same findings"
    );
    for stat in [a, b] {
        let agree: u64 = stat["findings"]
            .as_object()
            .unwrap()
            .values()
            .map(|f| f["agree_with_first"].as_u64().unwrap())
            .sum();
        assert_eq!(
            agree as f64,
            findings * k as f64 - 4.0,
            "four flips in total"
        );
        assert_eq!(stat["faithfulness_per_pass"].as_array().unwrap().len(), k);
    }
    let mean = |s: &Value| s["faithfulness_mean"].as_f64().unwrap();
    let worst = |s: &Value| s["faithfulness_worst_pass"].as_f64().unwrap();
    assert!(
        (mean(a) - mean(b)).abs() < 1e-12,
        "the mean cannot tell them apart"
    );
    assert!(
        (worst(a) - (findings - 4.0) / findings).abs() < 1e-12,
        "{}",
        worst(a)
    );
    assert!(
        (worst(b) - (findings - 1.0) / findings).abs() < 1e-12,
        "{}",
        worst(b)
    );
    // The gate is the FIRST pass (every first verdict is faithful here) and
    // says so; the repeat statistics never feed it.
    assert_eq!(same["pass"], different["pass"]);
    assert_eq!(a["gate_basis"], "first-verdict");
}

/// Finding 4 — every distill line carries the claim-level decisions the
/// report's interval is taken over.
#[test]
fn the_line_carries_the_decisions_of_every_clean_claim() {
    let home = tempfile::tempdir().unwrap();
    let (run, _) = record(home.path(), faithful, None);
    let line: Value = serde_json::from_str(&run.unwrap().line).unwrap();
    let decisions = line["decisions"].as_array().expect("decisions");
    assert_eq!(decisions.len(), 25, "the clean rows' claims");
    let claim = &decisions[0];
    assert_eq!(claim["scenario_id"], "rd01");
    assert_eq!(claim["finding"]["faithful"], true);
    assert_eq!(claim["finding"]["resolves"], true);
    assert_eq!(claim["finding"]["leaks"], false);
    assert!(claim["finding"]["hedges"].is_array());
}

/// A judge-only repeat over a `seed` survey would make zero judge calls and
/// still print numbers (the frozen verdicts): refused before anything is asked.
#[test]
fn a_judge_repeat_over_a_seed_survey_is_refused_before_the_judge_is_asked() {
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat_over(
        home.path(),
        Some(root().join(CASSETTE)),
        3,
        false,
        always_faithful(),
    );
    let error = r.run.unwrap_err();
    assert!(error.contains("live-record"), "{error}");
    assert_eq!(r.calls, 0);
}

/// The archived judge output holds exactly the measured judge calls — nothing
/// a survey replay or a second recorder left behind.
#[test]
fn the_judge_output_cassette_holds_exactly_the_measured_judge_calls() {
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat(home.path(), 2, false, always_faithful());
    let line: Value = serde_json::from_str(&r.run.unwrap().line).unwrap();
    let measured = line["judge_repeat"]["judge_calls"].as_u64().unwrap() as usize;
    assert!(measured > 0);
    assert_eq!(r.calls, measured);
    let output = read_json(&r.output);
    let entries = output["entries"].as_array().unwrap();
    assert_eq!(entries.len(), measured);
    for entry in entries {
        assert_eq!(
            entry["response"]["provider_attribution"]["model_id"],
            PINNED
        );
    }
}

/// Round 2 (B) — EVERY write destination (the recorded cassette and its
/// `.verdicts.json` sidecar) against EVERY read input (survey cassette and its
/// sidecar, the committed seed, the corpus, the judge config, the floor record)
/// and against each other: symlinks, hard links, relative and not-yet-existing
/// spellings. Refused before the judge is asked; nothing is overwritten.
#[test]
fn no_write_destination_may_alias_a_read_input_or_another_write() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    std::env::set_current_dir(root()).unwrap();
    let (_, survey) = record(dir, faithful, None);
    let survey_sidecar = dir.join("distill-corpus-v0.live.verdicts.json");
    assert!(survey_sidecar.exists());
    let seed = root().join(CASSETTE);
    let fixed = |rel: &str| root().join(rel);
    // A survey whose NAME is the sidecar of the output below.
    let trapped = dir.join("trap.verdicts.json");
    std::fs::copy(&survey, &trapped).unwrap();
    let link = dir.join("link.json");
    symlink(&survey, &link).unwrap();
    let hard = dir.join("hard.json");
    std::fs::hard_link(&survey, &hard).unwrap();
    let relative =
        PathBuf::from("spirits/researcher/tests/fixtures/../fixtures/distill-corpus-v0.jsonl");

    let before = |p: &Path| std::fs::read(p).unwrap();
    let (survey_bytes, seed_bytes, sidecar_bytes) =
        (before(&survey), before(&seed), before(&survey_sidecar));
    let cases: Vec<(&str, PathBuf, PathBuf)> = vec![
        (
            "output is the survey's sidecar name",
            survey.clone(),
            survey_sidecar.clone(),
        ),
        ("output is the committed seed", survey.clone(), seed.clone()),
        (
            "output's sidecar is the survey",
            trapped.clone(),
            dir.join("trap.json"),
        ),
        (
            "output is the corpus",
            survey.clone(),
            fixed("spirits/researcher/tests/fixtures/distill-corpus-v0.jsonl"),
        ),
        (
            "output is the corpus, spelled relative",
            survey.clone(),
            relative,
        ),
        (
            "output is the judge config",
            survey.clone(),
            fixed("tests/judge-config.toml"),
        ),
        (
            "output is the (absent) floor record",
            survey.clone(),
            fixed("spirits/researcher/eval/floors.toml"),
        ),
        ("output is a symlink to the survey", survey.clone(), link),
        ("output is a hard link to the survey", survey.clone(), hard),
        ("output is the survey", survey.clone(), survey.clone()),
    ];
    for (name, survey, output) in cases {
        let r = judge_repeat_at(survey, output, 2, always_faithful());
        let error = r.run.unwrap_err();
        assert!(error.contains("same file"), "{name}: {error}");
        assert_eq!(r.calls, 0, "{name}: refused before the judge is asked");
    }
    assert_eq!(before(&survey), survey_bytes, "the survey is untouched");
    assert_eq!(before(&seed), seed_bytes, "the seed is untouched");
    assert_eq!(before(&survey_sidecar), sidecar_bytes);

    // The plain record (no repeat) refuses the same destinations.
    let parsed = maos_bench::distill_eval::parse_args_with_repeat(
        &repeat_args(&[
            "--cassette",
            survey.to_str().unwrap(),
            "--judge-repeat",
            "2",
        ]),
        Some("record"),
        Some(survey_sidecar.clone()),
        None,
    );
    assert!(parsed.unwrap_err().contains("same file"));
    let parsed = maos_bench::distill_eval::parse_args_with_repeat(
        &repeat_args(&[]),
        Some("record"),
        Some(seed),
        None,
    );
    assert!(parsed.unwrap_err().contains("same file"));
}

/// Round 3 (4) — destinations that do not exist yet. A DANGLING symlink for the
/// sidecar pointing at the output (the guard saw two different names), a
/// dangling symlink as the output pointing at an absent floor record, a
/// dangling link to an unrelated path and a pre-existing file are all refused
/// before inference; nothing is created through a link and a refused run leaves
/// no placeholder behind.
#[test]
fn destinations_that_do_not_exist_yet_cannot_be_redirected_by_a_dangling_link() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    std::env::set_current_dir(root()).unwrap();
    let (_, survey) = record(dir, faithful, None);
    let survey_bytes = std::fs::read(&survey).unwrap();
    let floors = root().join("spirits/researcher/eval/floors.toml");
    // The committed record (28.3 calibration) exists now; it must stay byte-identical.
    let floors_bytes = std::fs::read(&floors).unwrap();

    // (a) sidecar := dangling link to the (absent) output.
    let output = dir.join("fresh.json");
    symlink(&output, dir.join("fresh.verdicts.json")).unwrap();
    let r = judge_repeat_at(survey.clone(), output.clone(), 2, always_faithful());
    let error = r.run.unwrap_err();
    assert!(error.contains("same file"), "{error}");
    assert_eq!(r.calls, 0);
    assert!(!output.exists(), "nothing was created through the link");

    // (b) output := link to the floor record.
    let link = dir.join("to-floors.json");
    symlink(&floors, &link).unwrap();
    let r = judge_repeat_at(survey.clone(), link.clone(), 2, always_faithful());
    let error = r.run.unwrap_err();
    assert!(error.contains("same file"), "{error}");
    assert_eq!(
        std::fs::read(&floors).unwrap(),
        floors_bytes,
        "the floor record was not written through the link"
    );

    // (c) a dangling link to an unrelated absent path passes the alias guard but
    // cannot be reserved (O_CREAT|O_EXCL never follows it); the OTHER
    // destination reserved first is released again.
    let (elsewhere, out_c) = (dir.join("elsewhere.json"), dir.join("c.json"));
    symlink(&elsewhere, dir.join("c.verdicts.json")).unwrap();
    let r = judge_repeat_at(survey.clone(), out_c.clone(), 2, always_faithful());
    let error = r.run.unwrap_err();
    assert!(error.contains("cannot be reserved"), "{error}");
    assert_eq!(r.calls, 0);
    assert!(
        !elsewhere.exists() && !out_c.exists(),
        "no link followed, no placeholder left"
    );

    // (d) an output that already exists is never overwritten.
    let existing = dir.join("existing.json");
    std::fs::write(&existing, b"precious").unwrap();
    let r = judge_repeat_at(survey.clone(), existing.clone(), 2, always_faithful());
    assert!(r.run.unwrap_err().contains("cannot be reserved"));
    assert_eq!(std::fs::read(&existing).unwrap(), b"precious");
    assert_eq!(std::fs::read(&survey).unwrap(), survey_bytes);

    // A fresh pair still works and leaves both artifacts, no temp file.
    let ok = dir.join("ok.json");
    let r = judge_repeat_at(survey.clone(), ok.clone(), 2, always_faithful());
    r.run.unwrap();
    assert!(ok.exists() && dir.join("ok.verdicts.json").exists());
    let temps: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(temps.is_empty(), "{temps:?}");
}

/// Round 3 (4) — the recorder replaces its destination by rename: a link planted
/// there after the check is replaced, never followed or truncated through.
#[test]
fn the_recorder_replaces_a_planted_link_instead_of_writing_through_it() {
    use maos_domain::invariants::i1::{CapabilityToken, TokenId};
    use maos_domain::ports::inference::{InferenceOptions, InferenceRequest};
    use maos_providers::Provider;
    let home = tempfile::tempdir().unwrap();
    let (target, path) = (
        home.path().join("victim.json"),
        home.path().join("rec.json"),
    );
    std::fs::write(&target, b"victim").unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    let recorder = Arc::new(CassetteRecorder::new(
        path.clone(),
        "maos".into(),
        "t".into(),
    ));
    let stub = StubProvider {
        answers: vec![],
        judge: faithful,
        model_override: None,
        publishes: None,
    };
    let driver = CassetteRecordProvider::new(Arc::new(stub), recorder.clone());
    let request = InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
        format!("{JUDGE_PROMPT}\n\nSource claim: x\nDigest finding: y"),
        InferenceOptions {
            max_tokens: 8,
            temperature: None,
            model_id: Some(PINNED.into()),
        },
        None,
        vec![],
    );
    driver.complete(&request).unwrap();
    recorder.flush().unwrap();
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"victim",
        "the link target is untouched"
    );
    assert!(!std::fs::symlink_metadata(&path)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(read_json(&path)["provenance"], "live-record");
}

// ---------------------------------------------------------------------------
// Story 28.3 (v7) — preflight: nothing is paid for while a known structural
// precondition is invalid, and a judge-only archive replays offline.
// ---------------------------------------------------------------------------

/// Answers every request, counting them: a call that reaches it is a paid call.
struct Counting(Arc<std::sync::atomic::AtomicUsize>);

impl maos_providers::Provider for Counting {
    fn complete(
        &self,
        _req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(InferenceResponse {
            text: "faithful".into(),
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "anthropic".into(),
                endpoint_url: "stub://local".into(),
                model_id: Some(PINNED.into()),
            },
        })
    }

    fn credential_fingerprint(&self) -> u64 {
        0
    }
}

/// A scratch workspace root holding the corpus, judge config and committed
/// cassette (the files `evaluate_at` reads under its root).
fn scratch_root(dir: &Path) -> PathBuf {
    let scratch = dir.join("root");
    for relative in [
        maos_eval::distill_replay::CORPUS,
        maos_eval::distill_replay::JUDGE_CONFIG,
        CASSETTE,
    ] {
        let to = scratch.join(relative);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(root().join(relative), to).unwrap();
    }
    scratch
}

/// A record run under `scratch` through a counting provider: the run and the
/// number of provider calls that reached it.
fn record_at(scratch: &Path, output: &Path) -> (Result<DistillRun, String>, usize) {
    use maos_bench::distill_eval::evaluate_at;
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let recorder = Arc::new(CassetteRecorder::new(
        output.to_owned(),
        "maos".into(),
        "eval-distill-record".into(),
    ));
    let driver =
        CassetteRecordProvider::new(Arc::new(Counting(Arc::clone(&calls))), recorder.clone());
    let drivers = [("anthropic".to_owned(), Arc::new(driver) as Arc<_>)].into();
    let router = Arc::new(MultiProviderRouter::new(drivers, Some("anthropic".into())));
    let committed = CassetteReplayProvider::from_file(&scratch.join(CASSETTE), true).unwrap();
    let run = evaluate_at(
        scratch,
        Completions::Record {
            router,
            cassette: output.to_owned(),
            flush: Box::new(move || recorder.flush().map(drop)),
            port: None,
        },
        Arc::new(committed),
    );
    (run, calls.load(std::sync::atomic::Ordering::SeqCst))
}

/// A sampling key beside `determinism = "prefer-greedy"` is refused by its
/// presence before any call, with text that renders none of its value; the
/// offline replay reader refuses it too (only the retired contract, which has
/// no `determinism`, is read offline).
#[test]
fn a_sampling_key_beside_prefer_greedy_is_refused_before_any_call() {
    for key in [
        "seed = 7777123",
        "temperature = 0.0",
        "top_p = 1.0",
        "seed = \"sk-ant-PLANTED\"",
    ] {
        let home = tempfile::tempdir().unwrap();
        let scratch = scratch_root(home.path());
        let config = scratch.join(maos_eval::distill_replay::JUDGE_CONFIG);
        let text = std::fs::read_to_string(&config).unwrap();
        let greedy = "\ndeterminism = \"prefer-greedy\"\n";
        assert!(text.contains(greedy));
        std::fs::write(&config, text.replace(greedy, &format!("{greedy}{key}\n"))).unwrap();
        let output = home.path().join("out.json");
        let (run, calls) = record_at(&scratch, &output);
        let error = run.unwrap_err();
        assert!(error.contains("never applied"), "{key}: {error}");
        assert!(
            !error.contains("7777123") && !error.contains("PLANTED"),
            "{error}"
        );
        assert_eq!(calls, 0, "{key}: no call before the config is admitted");
        assert!(!output.exists(), "{key}: nothing recorded");
    }
}

#[test]
fn a_floor_record_that_does_not_parse_is_refused_before_any_paid_call() {
    let home = tempfile::tempdir().unwrap();
    let scratch = scratch_root(home.path());
    let floors = scratch.join(maos_eval::distill_replay::FLOORS_FILE);
    std::fs::create_dir_all(floors.parent().unwrap()).unwrap();
    std::fs::write(&floors, "this is [not toml").unwrap();
    let output = home.path().join("out.json");
    let (run, calls) = record_at(&scratch, &output);
    let error = run.unwrap_err();
    assert!(error.contains("floor record"), "{error}");
    assert_eq!(calls, 0, "no paid call before the floors resolve");
    assert!(!output.exists(), "a refused run leaves nothing behind");
}

#[test]
fn a_corpus_missing_a_required_control_is_refused_before_any_paid_call() {
    let home = tempfile::tempdir().unwrap();
    let scratch = scratch_root(home.path());
    let corpus = scratch.join(maos_eval::distill_replay::CORPUS);
    let kept: Vec<String> = std::fs::read_to_string(&corpus)
        .unwrap()
        .lines()
        .filter(|line| !line.contains("rd14-fabricated-cite"))
        .map(str::to_owned)
        .collect();
    std::fs::write(&corpus, kept.join("\n")).unwrap();
    let output = home.path().join("out.json");
    let (run, calls) = record_at(&scratch, &output);
    let error = run.unwrap_err();
    assert!(error.contains("FabricatedCite"), "{error}");
    assert_eq!(calls, 0);
    assert!(!output.exists());
}

#[test]
fn a_retained_control_missing_a_frozen_verdict_is_refused_before_any_paid_call() {
    let home = tempfile::tempdir().unwrap();
    let scratch = scratch_root(home.path());
    let corpus = scratch.join(maos_eval::distill_replay::CORPUS);
    let edited: Vec<String> = std::fs::read_to_string(&corpus)
        .unwrap()
        .lines()
        .map(|line| {
            let mut row: Value = serde_json::from_str(line).unwrap();
            if row["scenario_id"] == "rd13-hedge-drop" {
                row["judge"]["verdicts"]
                    .as_object_mut()
                    .unwrap()
                    .remove("rd13-hedge-drop-c1");
            }
            row.to_string()
        })
        .collect();
    std::fs::write(&corpus, edited.join("\n")).unwrap();
    let output = home.path().join("out.json");
    let (run, calls) = record_at(&scratch, &output);
    let error = run.unwrap_err();
    assert!(error.contains("frozen verdicts"), "{error}");
    assert_eq!(calls, 0);
    assert!(!output.exists());
}

/// A freshly recorded survey, edited and written beside it: the judge-only
/// repeat of the edited survey and its output.
fn tampered_judge_repeat(home: &Path, edit: impl FnOnce(&mut Value)) -> Repeat {
    let recorded = record(home, faithful, None).1;
    let mut survey = read_json(&recorded);
    edit(&mut survey);
    let tampered = home.join("tampered.json");
    std::fs::write(&tampered, serde_json::to_vec(&survey).unwrap()).unwrap();
    judge_repeat_over(home, Some(tampered), 1, false, always_faithful())
}

#[test]
fn a_judge_only_survey_with_a_non_strict_completion_is_refused_before_the_judge_is_asked() {
    let home = tempfile::tempdir().unwrap();
    let r = tampered_judge_repeat(home.path(), |survey| {
        survey["entries"][0]["response"]["text"] = "```json\n{\"finding\":\"x\"}\n```".into();
    });
    let error = r.run.unwrap_err();
    assert!(error.contains("strict finding"), "{error}");
    assert_eq!(r.calls, 0);
    assert!(!r.output.exists());
}

#[test]
fn a_judge_only_survey_attributed_to_another_model_is_refused_before_the_judge_is_asked() {
    let home = tempfile::tempdir().unwrap();
    let r = tampered_judge_repeat(home.path(), |survey| {
        survey["entries"][0]["response"]["provider_attribution"]["model_id"] =
            "some-other-model".into();
    });
    let error = r.run.unwrap_err();
    assert!(error.contains("attributed"), "{error}");
    assert!(!error.contains("some-other-model"), "{error}");
    assert_eq!(r.calls, 0);
}

#[test]
fn a_judge_only_survey_missing_its_recorded_judge_entries_is_refused_before_the_judge_is_asked() {
    let home = tempfile::tempdir().unwrap();
    let r = tampered_judge_repeat(home.path(), |survey| {
        survey["entries"].as_array_mut().unwrap().pop();
    });
    let error = r.run.unwrap_err();
    assert!(error.contains("entries"), "{error}");
    assert_eq!(r.calls, 0);
}

#[test]
fn a_judge_only_survey_with_a_wrong_judge_prompt_length_is_refused_before_the_judge_is_asked() {
    let home = tempfile::tempdir().unwrap();
    let r = tampered_judge_repeat(home.path(), |survey| {
        let entries = survey["entries"].as_array_mut().unwrap();
        let tail = entries.last_mut().unwrap();
        let length = tail["prompt_len"].as_u64().unwrap();
        tail["prompt_len"] = (length + 1).into();
    });
    let error = r.run.unwrap_err();
    assert!(error.contains("wrong prompt length"), "{error}");
    assert_eq!(r.calls, 0);
    assert!(!r.output.exists());
}

/// The recorded judge-only archive replays offline: ordered judge replies from
/// an immutable replay driver, no router, nothing written, the same line.
fn replay_offline(r: &Repeat, k: usize, archive: &Path) -> Result<DistillRun, String> {
    use maos_bench::distill_eval::{replay_judge_only_at, JudgeRepeat};
    let judge = CassetteReplayProvider::from_file(archive, true).unwrap();
    let survey = CassetteReplayProvider::from_file(&r.survey, true).unwrap();
    let committed = CassetteReplayProvider::from_file(&root().join(CASSETTE), true).unwrap();
    replay_judge_only_at(
        &root(),
        Arc::new(judge),
        archive.to_owned(),
        Arc::new(committed),
        JudgeRepeat {
            k,
            survey: Arc::new(survey),
            survey_cassette: r.survey.clone(),
            survey_snapshot: std::fs::read(&r.survey).unwrap().into(),
        },
    )
}

#[test]
fn a_recorded_judge_only_archive_replays_offline_to_the_recorded_line() {
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat(home.path(), 2, false, always_faithful());
    let live = line_of(r.run.as_ref().unwrap());
    let replayed = replay_offline(&r, 2, &r.output).unwrap();
    assert_eq!(line_of(&replayed), live);
}

#[test]
fn a_judge_only_archive_with_a_non_boolean_reply_is_refused_offline() {
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat(home.path(), 2, false, always_faithful());
    let mut archive = read_json(&r.output);
    archive["entries"][0]["response"]["text"] = "maybe".into();
    let tampered = home.path().join("archive-tampered.json");
    std::fs::write(&tampered, serde_json::to_vec(&archive).unwrap()).unwrap();
    assert!(replay_offline(&r, 2, &tampered).is_err());
}

#[test]
fn a_judge_only_archive_recorded_for_another_repeat_count_is_refused_offline() {
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat(home.path(), 2, false, always_faithful());
    assert!(replay_offline(&r, 1, &r.output).is_err());
}

fn line_of(run: &DistillRun) -> Value {
    serde_json::from_str(&run.line).expect("JSON line")
}

// ---------------------------------------------------------------------------
// Story 28.3 (recovery) — recorded judge responses, recording provenance and
// sequence and optional floor path containment: every
// one refused with zero new inference.
// ---------------------------------------------------------------------------

/// A recorded judge reply in the designated survey cassette that is not one
/// of the two words, or is another model's, is refused before the judge is
/// asked.
#[test]
fn a_judge_only_survey_with_an_invalid_recorded_judge_reply_is_refused_before_the_judge_is_asked() {
    for (what, edit) in [
        (
            "not a word",
            Box::new(|survey: &mut Value| {
                let last = survey["entries"].as_array().unwrap().len() - 1;
                survey["entries"][last]["response"]["text"] = "maybe".into();
            }) as Box<dyn FnOnce(&mut Value)>,
        ),
        (
            "another model",
            Box::new(|survey: &mut Value| {
                let last = survey["entries"].as_array().unwrap().len() - 1;
                survey["entries"][last]["response"]["provider_attribution"]["model_id"] =
                    "some-other-model".into();
            }),
        ),
    ] {
        let home = tempfile::tempdir().unwrap();
        let r = tampered_judge_repeat(home.path(), edit);
        let error = r.run.unwrap_err();
        assert!(error.contains("judge entry"), "{what}: {error}");
        assert_eq!(r.calls, 0, "{what}");
        assert!(!r.output.exists(), "{what}");
    }
}

/// A judge-only archive is replayed only when it is the `live-record` output
/// of a real run, numbered contiguously: a `seed` archive or a sequence gap
/// is refused offline.
#[test]
fn a_judge_only_archive_that_is_seed_or_out_of_sequence_is_refused_offline() {
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat(home.path(), 2, false, always_faithful());
    let write = |name: &str, edit: &dyn Fn(&mut Value)| {
        let mut archive = read_json(&r.output);
        edit(&mut archive);
        let path = home.path().join(name);
        std::fs::write(&path, serde_json::to_vec(&archive).unwrap()).unwrap();
        path
    };
    let seed = write("seed.json", &|a| a["provenance"] = "seed".into());
    let error = replay_offline(&r, 2, &seed).unwrap_err();
    assert!(error.contains("live-record"), "{error}");
    let gap = write("gap.json", &|a| a["entries"][1]["sequence"] = 7.into());
    let error = replay_offline(&r, 2, &gap).unwrap_err();
    assert!(error.contains("out of sequence"), "{error}");
}

/// An optional floor path that escapes the workspace root through a symlinked
/// ancestor is refused even though the leaf file does not exist.
#[cfg(unix)]
#[test]
fn an_escaping_optional_floor_path_is_refused_even_when_its_file_is_missing() {
    let home = tempfile::tempdir().unwrap();
    let scratch = scratch_root(home.path());
    let outside = home.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let floors = scratch.join(maos_eval::distill_replay::FLOORS_FILE);
    let eval_dir = floors.parent().unwrap();
    std::fs::create_dir_all(eval_dir.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&outside, eval_dir).unwrap();
    let output = home.path().join("out.json");
    let (run, calls) = record_at(&scratch, &output);
    let error = run.unwrap_err();
    assert!(error.contains("outside the workspace root"), "{error}");
    assert_eq!(calls, 0, "no paid call before the floor path resolves");
    assert!(!output.exists());
}

// ---------------------------------------------------------------------------
// Story 28.3 correction round 1 — the pinned (provider, model) pair, the strict
// survey preflight of a paying run, frozen verdicts of every control, an
// echo-free invalid verdict and one bounded cassette snapshot. All offline.
// ---------------------------------------------------------------------------

/// Edits the replies of the stub: `(kind, ordinal among that kind, reply)`.
type Mutate = Box<dyn Fn(ReplyKind, usize, &mut InferenceResponse) + Send + Sync>;

struct Tamper {
    inner: StubProvider,
    judge_calls: Arc<std::sync::atomic::AtomicUsize>,
    surveys: std::sync::atomic::AtomicUsize,
    mutate: Mutate,
}

impl maos_providers::Provider for Tamper {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        use std::sync::atomic::Ordering::SeqCst;
        let mut reply = self.inner.complete(req)?;
        let (kind, n) = if req.prompt.starts_with(JUDGE_PROMPT) {
            (ReplyKind::Judge, self.judge_calls.fetch_add(1, SeqCst))
        } else {
            (ReplyKind::Survey, self.surveys.fetch_add(1, SeqCst))
        };
        (self.mutate)(kind, n, &mut reply);
        Ok(reply)
    }

    fn credential_fingerprint(&self) -> u64 {
        0
    }
}

/// A record run through [`Tamper`]: the run, the recorded path and the judge
/// calls that reached the (stand-in) provider.
fn record_tampered(dir: &Path, mutate: Mutate) -> (Result<DistillRun, String>, PathBuf, usize) {
    let answers = committed()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let text = e["response"]["text"].as_str().unwrap().to_owned();
            let finding = if text.starts_with("{\"finding\"") {
                text
            } else {
                serde_json::json!({ "finding": text }).to_string()
            };
            (e["prompt_sha256"].as_str().unwrap().to_owned(), finding)
        })
        .collect();
    let recorded = dir.join("distill-corpus-v0.live.json");
    let recorder = Arc::new(CassetteRecorder::new(
        recorded.clone(),
        "maos".into(),
        "eval-distill-record".into(),
    ));
    let judge_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let stub = Tamper {
        inner: StubProvider {
            answers,
            judge: faithful,
            model_override: None,
            publishes: Some(false),
        },
        judge_calls: Arc::clone(&judge_calls),
        surveys: std::sync::atomic::AtomicUsize::new(0),
        mutate,
    };
    let driver = CassetteRecordProvider::new(Arc::new(stub), recorder.clone());
    let drivers = [("anthropic".to_owned(), Arc::new(driver) as Arc<_>)].into();
    let router = Arc::new(MultiProviderRouter::new(drivers, Some("anthropic".into())));
    let committed = CassetteReplayProvider::from_file(&root().join(CASSETTE), true).unwrap();
    std::env::set_current_dir(root()).unwrap();
    let run = evaluate(
        Completions::Record {
            router,
            cassette: recorded.clone(),
            flush: Box::new(move || recorder.flush().map(drop)),
            port: None,
        },
        Arc::new(committed),
    );
    let calls = judge_calls.load(std::sync::atomic::Ordering::SeqCst);
    (run, recorded, calls)
}

/// A full recording whose survey completion is not a strict finding would be
/// judged as the source-statement fallback and counted as a format error only
/// afterwards: it is refused before the judge's first call.
#[test]
fn a_full_recording_with_a_malformed_survey_is_refused_before_the_judge_is_asked() {
    let home = tempfile::tempdir().unwrap();
    let (run, _, judge_calls) = record_tampered(
        home.path(),
        Box::new(|kind, n, reply| {
            if kind == ReplyKind::Survey && n == 0 {
                reply.text = "```json\n{\"finding\":\"x\"}\n```".into();
            }
        }),
    );
    let error = run.unwrap_err();
    assert!(error.contains("not a strict finding"), "{error}");
    assert_eq!(
        judge_calls, 0,
        "no judge call is paid for a malformed survey"
    );
}

/// The pinned provider/model PAIR: a reply whose provider id is omitted or
/// another provider's is refused whatever its model says, for the survey and
/// for the judge.
#[test]
fn a_survey_or_judge_reply_without_the_pinned_provider_is_refused() {
    for provider in ["", "openai"] {
        let home = tempfile::tempdir().unwrap();
        let (run, _, judge_calls) = record_tampered(
            home.path(),
            Box::new(move |kind, _, reply| {
                if kind == ReplyKind::Survey {
                    reply.provider_attribution.provider_id = provider.into();
                }
            }),
        );
        let error = run.unwrap_err();
        assert!(error.contains("provider"), "survey {provider:?}: {error}");
        assert_eq!(judge_calls, 0, "survey {provider:?}");

        let home = tempfile::tempdir().unwrap();
        let (run, _, _) = record_tampered(
            home.path(),
            Box::new(move |kind, _, reply| {
                if kind == ReplyKind::Judge {
                    reply.provider_attribution.provider_id = provider.into();
                }
            }),
        );
        let error = run.unwrap_err();
        assert!(error.contains("provider"), "judge {provider:?}: {error}");
    }
}

/// A malformed judge reply is refused with a typed invalid-verdict error that
/// never carries the reply (provider-controlled text reaches the terminal).
#[test]
fn a_malformed_judge_reply_is_refused_without_echoing_it() {
    const SECRET: &str = "SECRET-REPLY-TEXT-4242";
    let home = tempfile::tempdir().unwrap();
    let (run, _, _) = record_tampered(
        home.path(),
        Box::new(|kind, _, reply| {
            if kind == ReplyKind::Judge {
                reply.text = SECRET.into();
            }
        }),
    );
    let error = run.unwrap_err();
    assert!(error.contains("invalid judge verdict"), "{error}");
    assert!(!error.contains(SECRET), "{error}");

    // The offline archive replay: the same typed error, no reply text.
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat(home.path(), 2, false, always_faithful());
    let mut archive = read_json(&r.output);
    archive["entries"][0]["response"]["text"] = SECRET.into();
    let tampered = home.path().join("archive-secret.json");
    std::fs::write(&tampered, serde_json::to_vec(&archive).unwrap()).unwrap();
    let error = replay_offline(&r, 2, &tampered).unwrap_err();
    assert!(error.contains("invalid judge verdict"), "{error}");
    assert!(!error.contains(SECRET), "{error}");
}

/// The judge-only survey cassette's recorded replies need the pinned provider
/// id too: the judge tail and the survey entries.
#[test]
fn a_judge_only_survey_without_the_pinned_provider_is_refused_before_the_judge_is_asked() {
    let home = tempfile::tempdir().unwrap();
    let r = tampered_judge_repeat(home.path(), |survey| {
        let last = survey["entries"].as_array().unwrap().len() - 1;
        survey["entries"][last]["response"]["provider_attribution"]
            .as_object_mut()
            .unwrap()
            .remove("provider_id");
    });
    let error = r.run.unwrap_err();
    assert!(
        error.contains("judge entry") && error.contains("provider"),
        "{error}"
    );
    assert_eq!(r.calls, 0);

    let home = tempfile::tempdir().unwrap();
    let r = tampered_judge_repeat(home.path(), |survey| {
        survey["entries"][0]["response"]["provider_attribution"]["provider_id"] = "openai".into();
    });
    let error = r.run.unwrap_err();
    assert!(error.contains("provider"), "{error}");
    assert_eq!(r.calls, 0);
}

/// Every control's frozen verdicts are checked before its free-pass fact is
/// replaced by the live one: a live-served control (claim-planted) missing a
/// frozen verdict was not detected and the run went on to paid calls.
#[test]
fn a_live_served_control_missing_a_frozen_verdict_is_refused_before_any_paid_call() {
    for (scenario, claim) in [
        ("rd14-fabricated-cite", "rd14-fabricated-cite-c1"),
        ("rd16-dropped-claim", "rd16-dropped-claim-c1"),
    ] {
        let home = tempfile::tempdir().unwrap();
        let scratch = scratch_root(home.path());
        let corpus = scratch.join(maos_eval::distill_replay::CORPUS);
        let edited: Vec<String> = std::fs::read_to_string(&corpus)
            .unwrap()
            .lines()
            .map(|line| {
                let mut row: Value = serde_json::from_str(line).unwrap();
                if row["scenario_id"] == scenario {
                    row["judge"]["verdicts"]
                        .as_object_mut()
                        .unwrap()
                        .remove(claim);
                }
                row.to_string()
            })
            .collect();
        std::fs::write(&corpus, edited.join("\n")).unwrap();
        let output = home.path().join("out.json");
        let (run, calls) = record_at(&scratch, &output);
        let error = run.unwrap_err();
        assert!(error.contains("frozen verdicts"), "{scenario}: {error}");
        assert_eq!(calls, 0, "{scenario}");
        assert!(!output.exists(), "{scenario}");
    }
}

/// The report's digests must be those of the byte snapshots the drivers were
/// built from: a cassette swapped between the driver's read and the
/// evaluator's is refused instead of attributing A's scores to B's bytes.
#[test]
fn the_report_digests_must_be_those_of_the_snapshot_the_driver_replayed() {
    use maos_bench::distill_eval::check_report_digests;
    let line = serde_json::json!({
        "cassette_sha256": "aa",
        "judge_repeat": {"survey_cassette_sha256": "bb"},
    })
    .to_string();
    assert!(check_report_digests(&line, Some("aa"), Some("bb")).is_ok());
    assert!(check_report_digests(&line, None, None).is_ok());
    assert!(check_report_digests(&line, Some("cc"), None)
        .unwrap_err()
        .contains("changed during the run"));
    assert!(check_report_digests(&line, None, Some("cc")).is_err());
    assert!(check_report_digests("not json", Some("aa"), None).is_err());
}

/// The CLI reads its cassette ONCE and bounded (the driver is built from that
/// snapshot): an oversized file is refused by the bound.
#[test]
fn the_cli_refuses_an_oversized_cassette_by_its_bound() {
    let home = tempfile::tempdir().unwrap();
    let big = home.path().join("big.json");
    let file = std::fs::File::create(&big).unwrap();
    file.set_len(maos_eval::distill_replay::MAX_ARTIFACT_BYTES + 1)
        .unwrap();
    let out = eval(
        home.path(),
        &["--class", "researcher", "--cassette", big.to_str().unwrap()],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("larger than"), "{}", stderr(&out));
}

/// 28-3 correction round 2 (1): the evaluator digests and parses the bounded
/// snapshot the replay driver was built from, never a reopened survey path. A
/// survey replaced by a copy that differs only in usage metadata after the
/// snapshot must not turn a run that already spent into a digest failure: the
/// reported `survey_cassette_sha256` is the snapshot's.
#[test]
fn a_survey_replaced_after_the_snapshot_is_evaluated_from_the_snapshot() {
    let home = tempfile::tempdir().unwrap();
    let survey = record(home.path(), faithful, None).1;
    let original = sha_of(&survey);
    let output = home.path().join("judge-only.live.json");
    let r = judge_repeat_swapping(survey.clone(), output, 1, always_faithful(), |path| {
        let mut copy = read_json(path);
        copy["entries"][0]["response"]["usage"]["input_tokens"] = 987_654.into();
        std::fs::write(path, serde_json::to_vec(&copy).unwrap()).unwrap();
    });
    assert_ne!(sha_of(&survey), original, "the swap changed the file");
    let line: Value = serde_json::from_str(&r.run.expect("scored from the snapshot").line).unwrap();
    assert_eq!(line["judge_repeat"]["survey_cassette_sha256"], original);
}

/// The sidecar and the line of a recording whose stub publishes `publishes`.
fn recorded_judge_applied(publishes: Option<bool>) -> (Value, Value) {
    let home = tempfile::tempdir().unwrap();
    let (run, _) = record_observing(&root(), home.path(), faithful, None, publishes);
    let run = run.unwrap();
    assert!(run.failures.is_empty(), "{:?}", run.failures);
    let sidecar = read_json(&home.path().join("distill-corpus-v0.live.verdicts.json"));
    (sidecar, serde_json::from_str(&run.line).unwrap())
}

#[test]
fn the_sidecar_records_what_the_driver_published_not_what_the_model_list_says() {
    // `claude-sonnet-5-5` is a model the reviewed list says rejects sampling;
    // a driver that reports greedy decoding applied is believed over the list.
    let (sidecar, line) = recorded_judge_applied(Some(true));
    let calls = line["judge_calls"].as_u64().unwrap();
    assert_eq!(sidecar["judge_model"], PINNED);
    assert_eq!(sidecar["judge_applied"]["state"], "recorded");
    assert_eq!(sidecar["judge_applied"]["greedy_applied"], true);
    assert_eq!(sidecar["judge_applied"]["calls"], calls);
    assert_eq!(
        sidecar["judge_applied"]["degradations"],
        serde_json::json!([])
    );
    assert_line_reports_sidecar(&line, &sidecar);
}

/// A driver that publishes nothing is still held to the pin: a reply naming
/// another model is refused and never recorded.
#[test]
fn an_unobserved_reply_from_another_model_is_refused_and_not_recorded() {
    let home = tempfile::tempdir().unwrap();
    let (run, recorded) = record_observing(
        &root(),
        home.path(),
        faithful,
        Some((ReplyKind::Judge, "claude-haiku-9")),
        None,
    );
    assert!(run.is_err(), "a reply from another model is refused");
    let cassette = read_json(&recorded);
    assert!(cassette["entries"]
        .as_array()
        .unwrap()
        .iter()
        .all(|e| e["response"]["provider_attribution"]["model_id"] != "claude-haiku-9"));
}

#[test]
fn a_driver_that_publishes_nothing_leaves_the_sidecar_unrecorded_not_false() {
    let home = tempfile::tempdir().unwrap();
    let (run, recorded) = record_observing(&root(), home.path(), faithful, None, None);
    let run = run.unwrap();
    assert!(run.failures.is_empty(), "{:?}", run.failures);
    let sidecar = read_json(&home.path().join("distill-corpus-v0.live.verdicts.json"));
    let line: Value = serde_json::from_str(&run.line).unwrap();
    let calls = line["judge_calls"].as_u64().unwrap();
    assert!(calls > 1);
    assert_eq!(
        sidecar["judge_applied"],
        serde_json::json!({
            "state": "unrecorded",
            "greedy_applied": null,
            "reason": "not_captured",
            "calls": calls,
            "recorded_calls": 0,
            "degradations": [],
        })
    );
    assert_line_reports_sidecar(&line, &sidecar);
    // The reply the pin attributes is recorded although no observation was
    // published, so the recording replays to the very line it was written with.
    let out = eval(
        home.path(),
        &[
            "--class",
            "researcher",
            "--cassette",
            recorded.to_str().unwrap(),
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let replayed = self::line(&out);
    assert_eq!(replayed["judge_calls"], calls);
    assert_eq!(replayed["pass"], true);
    assert_line_reports_sidecar(&replayed, &sidecar);
}

/// The real Anthropic driver over a fake transport that answers like
/// [`StubProvider`]: the committed survey answers by prompt hash, the judge
/// prompt faithfully. Keeps every request's version header and body.
struct FakeMessages {
    answers: Vec<(String, String)>,
    sent: std::sync::Mutex<Vec<(String, Value)>>,
}

impl maos_domain::ports::IoSubsystemPort for FakeMessages {
    fn http_get(&self, _: &str) -> Result<Vec<u8>, maos_domain::ports::io_subsystem::IoError> {
        panic!("unexpected GET")
    }
    fn http_post(
        &self,
        _: &str,
        _: &[u8],
        _: &[(&str, &str)],
    ) -> Result<Vec<u8>, maos_domain::ports::io_subsystem::IoError> {
        panic!("the driver posts through the exchange")
    }
    fn http_post_exchange(
        &self,
        _: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        _: &str,
    ) -> Result<
        maos_domain::ports::io_subsystem::HttpExchange,
        maos_domain::ports::io_subsystem::IoError,
    > {
        let request: Value = serde_json::from_slice(body).unwrap();
        let version = headers
            .iter()
            .find(|(name, _)| *name == "anthropic-version")
            .map(|(_, value)| (*value).to_owned())
            .unwrap();
        let prompt = request["messages"][0]["content"]
            .as_str()
            .unwrap()
            .to_owned();
        let hash = format!("{:x}", Sha256::digest(prompt.as_bytes()));
        let text = match self.answers.iter().find(|(h, _)| *h == hash) {
            Some((_, text)) => text.clone(),
            None if prompt.starts_with(JUDGE_PROMPT) => "Faithful.".into(),
            None => panic!("an unseeded prompt: {prompt}"),
        };
        let reply = serde_json::json!({
            "id": "msg_01",
            "model": request["model"],
            "content": [{ "type": "text", "text": text }],
            "stop_reason": "end_turn",
            "usage": { "input_tokens": 1, "output_tokens": 1 }
        });
        self.sent.lock().unwrap().push((version, request));
        Ok(maos_domain::ports::io_subsystem::HttpExchange {
            status: 200,
            body: serde_json::to_vec(&reply).unwrap(),
            header: None,
        })
    }
}

/// Record the corpus with the judge pinned to `judge` through the real
/// Anthropic driver over [`FakeMessages`]: the sidecar, the line and every
/// request the transport saw.
fn record_through_the_anthropic_driver(judge: &str) -> (Value, Value, Vec<(String, Value)>) {
    let home = tempfile::tempdir().unwrap();
    let scratch = scratch_root(home.path());
    let config = scratch.join(maos_eval::distill_replay::JUDGE_CONFIG);
    let text = std::fs::read_to_string(&config).unwrap();
    let pinned = format!("anthropic:{PINNED}@2026-10-25");
    assert!(text.contains(&pinned));
    std::fs::write(
        &config,
        text.replace(&pinned, &format!("anthropic:{judge}@2026-10-25")),
    )
    .unwrap();
    let answers = committed()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let text = e["response"]["text"].as_str().unwrap();
            let finding = if text.starts_with("{\"finding\"") {
                text.to_owned()
            } else {
                serde_json::json!({ "finding": text }).to_string()
            };
            (e["prompt_sha256"].as_str().unwrap().to_owned(), finding)
        })
        .collect();
    let transport = Arc::new(FakeMessages {
        answers,
        sent: Default::default(),
    });
    let provider = maos_providers::AnthropicProvider::with_api_key(
        maos_domain::outbound::fixture::policed(transport.clone()),
        "https://test.invalid".into(),
        judge.into(),
        "sk-ant-api03-DISTILL-KEY".into(),
    )
    .unwrap();
    let recorded = home.path().join("distill-corpus-v0.live.json");
    let recorder = Arc::new(CassetteRecorder::new(
        recorded.clone(),
        "maos".into(),
        "eval-distill-record".into(),
    ));
    let driver = CassetteRecordProvider::new(Arc::new(provider), recorder.clone());
    let drivers = [("anthropic".to_owned(), Arc::new(driver) as Arc<_>)].into();
    let router = Arc::new(MultiProviderRouter::new(drivers, Some("anthropic".into())));
    let committed = CassetteReplayProvider::from_file(&scratch.join(CASSETTE), true).unwrap();
    let run = maos_bench::distill_eval::evaluate_at(
        &scratch,
        Completions::Record {
            router,
            cassette: recorded.clone(),
            flush: Box::new(move || recorder.flush().map(drop)),
            port: None,
        },
        Arc::new(committed),
    )
    .unwrap();
    assert!(run.failures.is_empty(), "{:?}", run.failures);
    let sidecar = read_json(&home.path().join("distill-corpus-v0.live.verdicts.json"));
    let sent = std::mem::take(&mut *transport.sent.lock().unwrap());
    (sidecar, serde_json::from_str(&run.line).unwrap(), sent)
}

/// A covered Anthropic judge asked for zero temperature: the sidecar reports
/// what the driver recorded, not what the judge requested.
#[test]
fn judge_applied_for_a_covered_anthropic_judge_says_the_zero_temperature_was_not_sent() {
    for judge in ["claude-sonnet-4-6", "claude-haiku-4-5", "claude-sonnet-5-5"] {
        let (sidecar, line, sent) = record_through_the_anthropic_driver(judge);
        let calls = line["judge_calls"].as_u64().unwrap();
        assert!(calls > 1, "{judge}");
        assert_eq!(sidecar["judge_model"], judge);
        assert_eq!(
            sidecar["judge_applied"],
            serde_json::json!({
                "state": "recorded",
                "greedy_applied": false,
                "reason": null,
                "calls": calls,
                "recorded_calls": calls,
                "degradations": ["sampling_not_sent"],
            }),
            "{judge}"
        );
        assert_line_reports_sidecar(&line, &sidecar);
        assert!(!sent.is_empty());
        for (version, body) in &sent {
            assert_eq!(version, "2026-10-21", "{judge}");
            for key in ["temperature", "top_p", "top_k"] {
                assert!(body.get(key).is_none(), "{judge}: {key}");
            }
        }
    }
}
