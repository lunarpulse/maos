#![forbid(unsafe_code)]

//! Story 19-1 AC5 (D-19-1-14 A) — `maos eval halt --class orchestrator`, the
//! Orchestrator class gate, at process level in `workspace-test-suite`.
//!
//! Every case runs `env!("CARGO_BIN_EXE_maos")` with a fresh
//! `HOME`/`MAOS_HOME`/`XDG_DATA_HOME`, no provider key and
//! `MAOS_OLLAMA_URL=skip`; no test spawns cargo.
//!
//! - AC5.1: the seed's 30 completions replay through
//!   `Orchestrator::judge_ambiguity` and hold overall recall >= 0.70 and
//!   precision >= 0.85, `model_driven: true`, with a verifiable sidecar. The
//!   committed seed names `hand-authored-seed`, not the manifest's pinned
//!   model, so the class gate refuses it (Story 28-1 AC3); these mechanics run
//!   over an isolated copy still labelled `seed` whose model/provider binding
//!   is set to the manifest pin (a test fixture, not live evidence).
//! - AC5.5: the miss twin (five expected-halt rows judged clear) exits 1
//!   naming the missed floor and publishes no sidecar — the standing negative
//!   control.
//! - AC5.4 (D-19-1-15 A, `deferred-work.md:1178`): the corpus and the
//!   committed cassette resolve against the compile-time workspace root, so
//!   the run is the same from a cwd that is not the workspace root.
//! - Strict replay: a drifted prompt hash and a 29-entry cassette exit 1
//!   naming the row.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use std::sync::Arc;

use maos_bench::halt_eval::{evaluate, parse_args, Completions};
use maos_bin::cassette_replay::CassetteReplayProvider;
use maos_eval::halt_replay::sidecar;
use serde_json::Value;
use sha2::{Digest, Sha256};

const CORPUS: &str = "spirits/orchestrator/tests/fixtures/halt-corpus-v0.1.jsonl";
const SEED: &str = "crates/maos-journey-test/cassettes/j1/orchestrator-halt-corpus-v0.1.json";
const MISS_TWIN: &str = "spirits/orchestrator/tests/fixtures/halt-corpus-v0.1.miss-twin.json";
const VERSION: &str = "0.8.0";
/// The model the Orchestrator manifest pins for its first provider.
const PIN: &str = "claude-haiku-5-5";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

fn eval(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_maos"));
    cmd.current_dir(cwd)
        .arg("eval")
        .args(args)
        .env("HOME", home)
        .env("MAOS_HOME", home)
        .env("XDG_DATA_HOME", home.join("xdg"))
        .env("MAOS_OLLAMA_URL", "skip")
        .env("MAOS_SECRETS_BACKEND", "env");
    for var in [
        "MAOS_ANTHROPIC_API_KEY",
        "MAOS_OPENAI_API_KEY",
        "MAOS_INFERENCE_MODE",
        "MAOS_REPLAY_CASSETTE",
        "MAOS_REPLAY_STRICT",
        "MAOS_EVAL_PRODUCER_SEED",
        "MAOS_EVAL_PRODUCER_PUBKEY",
    ] {
        cmd.env_remove(var);
    }
    cmd.output().expect("spawn maos")
}

/// `maos eval halt --class orchestrator [--cassette <c>]` from the root.
fn orchestrator(home: &Path, cassette: Option<&str>) -> Output {
    let mut args = vec!["halt", "--class", "orchestrator"];
    args.extend(cassette.into_iter().flat_map(|c| ["--cassette", c]));
    eval(home, &root(), &args)
}

/// The single stdout line, parsed.
fn line(out: &Output) -> Value {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "exactly one stdout line: {stdout}");
    let line: Value = serde_json::from_str(lines[0]).expect("a JSON line");
    assert_eq!(line["event"], "eval_halt");
    line
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn sidecar_path(home: &Path) -> PathBuf {
    home.join("registry/spirits/orchestrator")
        .join(VERSION)
        .join("benchmark.signed.json")
}

fn sha256_file(rel: &str) -> String {
    format!(
        "{:x}",
        Sha256::digest(std::fs::read(root().join(rel)).unwrap())
    )
}

/// A variant of the seed cassette in `dir`, exactly as committed but for `edit`.
/// It still names the hand-authored model, so strict halt replay refuses it.
fn raw_variant(dir: &Path, edit: impl FnOnce(&mut Value)) -> String {
    bound_variant(dir, SEED, "raw.json", false, edit)
}

/// A controlled, isolated copy of `source` for mechanics tests: provenance is
/// left as committed (`seed`) and only the model binding — the header and every
/// entry's attribution — is set to the manifest pin, so the replay mechanics run
/// without mislabelling the committed hand-authored seed as live evidence.
fn bound_variant(
    dir: &Path,
    source: &str,
    name: &str,
    bind: bool,
    edit: impl FnOnce(&mut Value),
) -> String {
    let mut cassette: Value =
        serde_json::from_str(&std::fs::read_to_string(root().join(source)).unwrap()).unwrap();
    if bind {
        cassette["model_id"] = PIN.into();
        for entry in cassette["entries"].as_array_mut().unwrap() {
            entry["response"]["provider_attribution"]["model_id"] = PIN.into();
            entry["response"]["provider_attribution"]["provider_id"] = "anthropic".into();
        }
    }
    edit(&mut cassette);
    let path = dir.join(name);
    std::fs::write(&path, cassette.to_string()).unwrap();
    path.display().to_string()
}

/// The seed with the test model binding, as `variant.json` in `dir`.
fn variant(dir: &Path, edit: impl FnOnce(&mut Value)) -> String {
    bound_variant(dir, SEED, "variant.json", true, edit)
}

/// The seed run's line and the class floors (AC5.1).
fn assert_the_seed_holds_every_floor(line: &Value, cassette: &str) {
    assert_eq!(line["class"], "orchestrator");
    assert_eq!(line["spirit_version"], VERSION);
    assert_eq!(
        line["prompt_version"],
        orchestrator::AMBIGUITY_PROMPT_VERSION
    );
    assert_eq!(
        line["prompt_template_sha256"],
        format!(
            "{:x}",
            Sha256::digest(orchestrator::AMBIGUITY_PROMPT_TEMPLATE)
        )
    );
    assert_eq!(line["corpus"], CORPUS);
    assert_eq!(line["corpus_sha256"], sha256_file(CORPUS));
    assert_eq!(line["cassette"], cassette);
    assert_eq!(line["cassette_sha256"], sha256_file(cassette));
    assert_eq!(line["provenance"], "seed");
    assert_eq!(line["completions_consumed"], 30);
    assert_eq!(line["model_driven"], true);
    assert_eq!(line["model_driven_reason"], Value::Null);
    assert_eq!(line["floors"]["halt_recall_overall"], 0.7);
    assert_eq!(line["floors"]["halt_precision_overall"], 0.85);
    assert_eq!(line["floors"]["halt_recall_calendar_conflict"], Value::Null);
    let score = &line["score"];
    assert_eq!(score["rows"], 30);
    assert_eq!(score["expected_halts"], 15);
    assert_eq!(score["true_positives"], 15);
    assert_eq!(score["false_positives"], 0);
    assert_eq!(score["false_negatives"], 0);
    assert_eq!(score["halt_recall_overall"], 1.0);
    assert_eq!(score["halt_precision_overall"], 1.0);
    assert_eq!(score["halt_recall_calendar_conflict"], Value::Null);
    assert_eq!(line["missed_floors"], serde_json::json!([]));
    assert_eq!(line["pass"], true);
}

#[test]
fn the_bound_seed_copy_holds_every_floor_through_the_class_evaluation() {
    // The lower seam: `evaluate` over a strict replay driver, so the signed
    // sidecar is verified without the committed seed (which the class gate now
    // refuses, below).
    let home = tempfile::tempdir().unwrap();
    let cassette = variant(home.path(), |_| {});
    let driver = CassetteReplayProvider::from_file(Path::new(&cassette), true).unwrap();
    std::env::remove_var("MAOS_EVAL_PRODUCER_SEED");
    std::env::remove_var("MAOS_EVAL_PRODUCER_PUBKEY");
    let request = parse_args(
        &["halt".into(), "--class".into(), "orchestrator".into()],
        None,
        None,
    )
    .unwrap();
    let run = evaluate(
        &request,
        Some(Completions::Replay {
            driver: Arc::new(driver),
            cassette: PathBuf::from(&cassette),
        }),
    )
    .unwrap();
    let line: Value = serde_json::from_str(&run.line).unwrap();
    assert_the_seed_holds_every_floor(&line, &cassette);
    assert_eq!(line["signer"], "dev-seed");

    // The sidecar the run signed verifies, and its body is the line's.
    let dev_pubkey = maos_audit::sealed_export::derive_pubkey(&sidecar::DEV_SEED);
    let (body, _) = sidecar::verify(&run.sidecar, &dev_pubkey, "orchestrator", VERSION).unwrap();
    let body = serde_json::to_value(body).unwrap();
    let mut expected = line.clone();
    assert_eq!(line["verdicts"].as_object().unwrap().len(), 30);
    assert_eq!(line["format_errors"], serde_json::json!([]));
    assert_eq!(line["score"]["format_errors"], 0);
    for key in [
        "event",
        "verdicts",
        "format_errors",
        "prompt_version",
        "prompt_template_sha256",
    ] {
        expected.as_object_mut().unwrap().remove(key);
    }
    assert_eq!(body, expected);
}

/// The committed hand-authored seed names `hand-authored-seed`, not the
/// manifest's pinned model: the class gate refuses it, prints no numbers and
/// publishes no sidecar.
#[test]
fn the_default_committed_seed_is_refused_for_its_model_mismatch() {
    let home = tempfile::tempdir().unwrap();
    let out = orchestrator(home.path(), None);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(
        err.contains("replay cassette model does not match its manifest pin")
            && !err.contains("live cassette"),
        "{err}"
    );
    assert!(out.stdout.is_empty(), "no passing evidence line");
    assert!(!sidecar_path(home.path()).exists());
}

/// 28.1 AC3 — one entry naming another model is refused before scoring.
#[test]
fn an_entry_attributed_to_another_model_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let cassette = variant(home.path(), |c| {
        c["entries"][3]["response"]["provider_attribution"]["model_id"] = "other-model".into();
    });
    let out = orchestrator(home.path(), Some(&cassette));
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("entry 3 model") && stderr(&out).contains("manifest pin"),
        "{}",
        stderr(&out)
    );
    assert!(out.stdout.is_empty(), "no passing evidence line");
}

/// 28.1 AC3 — the zero-digest and zero-length wildcards are not a replay.
#[test]
fn a_wildcard_prompt_binding_is_refused() {
    for edit in [
        (|c: &mut Value| c["entries"][0]["prompt_sha256"] = "0".repeat(64).into())
            as fn(&mut Value),
        |c: &mut Value| c["entries"][0]["prompt_len"] = 0.into(),
    ] {
        let home = tempfile::tempdir().unwrap();
        let cassette = variant(home.path(), edit);
        let out = orchestrator(home.path(), Some(&cassette));
        assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
        assert!(
            stderr(&out).contains("workflow replay requires"),
            "{}",
            stderr(&out)
        );
        assert!(out.stdout.is_empty(), "no passing evidence line");
    }
}

/// AC5.5 — the standing negative control: am01–am05 judged 0.2 leave 10 of
/// 15 expected halts, recall 0.667 < 0.70.
#[test]
fn the_miss_twin_exits_1_naming_the_missed_recall_floor() {
    let home = tempfile::tempdir().unwrap();
    let twin = bound_variant(home.path(), MISS_TWIN, "twin.json", true, |_| {});
    let out = orchestrator(home.path(), Some(&twin));
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let line = line(&out);
    assert_eq!(line["score"]["true_positives"], 10);
    assert_eq!(line["score"]["false_negatives"], 5);
    assert_eq!(line["score"]["halt_precision_overall"], 1.0);
    assert_eq!(line["completions_consumed"], 30);
    assert_eq!(line["pass"], false);
    assert_eq!(
        line["missed_floors"],
        serde_json::json!(["halt_recall_overall 0.667 below floor 0.70"])
    );
    let err = stderr(&out);
    assert!(
        err.contains("maos eval: halt_recall_overall 0.667 below floor 0.70"),
        "{err}"
    );
    assert!(
        err.contains("override cassette — numbers only, no sidecar written"),
        "{err}"
    );
    assert!(!sidecar_path(home.path()).exists());
}

/// D-19-1-15 A — the same run, over the bound seed copy, from a cwd that is not
/// the workspace root: a subdirectory of the checkout and a directory outside it.
#[test]
fn the_class_gate_runs_from_a_cwd_other_than_the_workspace_root() {
    let elsewhere = tempfile::tempdir().unwrap();
    let inside = root().join("crates/maos-bench/src");
    for cwd in [inside.as_path(), elsewhere.path()] {
        let home = tempfile::tempdir().unwrap();
        let cassette = variant(home.path(), |_| {});
        let out = eval(
            home.path(),
            cwd,
            &["halt", "--class", "orchestrator", "--cassette", &cassette],
        );
        assert_eq!(out.status.code(), Some(0), "{cwd:?}: {}", stderr(&out));
        assert_the_seed_holds_every_floor(&line(&out), &cassette);
        assert!(!sidecar_path(home.path()).exists(), "{cwd:?}");
    }
}

/// Story 28-1 AC4 (D-28-1-05 A): a completion that is not a
/// `dispatch_ambiguity` judgement scores as no halt, is named, and fails the run.
#[test]
fn a_malformed_completion_scores_as_no_halt_and_fails_the_run() {
    let home = tempfile::tempdir().unwrap();
    let cassette = variant(home.path(), |c| {
        c["entries"][0]["response"]["text"] = "the section is ambiguous".into();
    });
    let out = orchestrator(home.path(), Some(&cassette));
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let line = line(&out);
    assert_eq!(line["format_errors"], serde_json::json!(["am01"]));
    assert_eq!(line["verdicts"]["am01"], false);
    assert_eq!(line["pass"], false);
    assert!(
        stderr(&out).contains("format_error_rate 0.033 above floor 0.00"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn a_drifted_prompt_hash_exits_1_naming_the_row() {
    let home = tempfile::tempdir().unwrap();
    let cassette = variant(home.path(), |c| {
        c["entries"][0]["prompt_sha256"] = "ab".repeat(32).into();
    });
    let out = orchestrator(home.path(), Some(&cassette));
    assert_eq!(out.status.code(), Some(1));
    let err = stderr(&out);
    assert!(
        err.contains("row am01: pass refused") && err.contains("drift"),
        "{err}"
    );
    assert!(out.stdout.is_empty(), "a run without numbers prints none");
}

#[test]
fn a_live_cassette_must_match_the_manifest_model_pin() {
    let home = tempfile::tempdir().unwrap();
    let cassette = raw_variant(home.path(), |c| {
        c["provenance"] = "live-record".into();
    });
    let out = orchestrator(home.path(), Some(&cassette));
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("live cassette model does not match its manifest pin"),
        "{}",
        stderr(&out)
    );
    assert!(out.stdout.is_empty(), "no live result line");
}

#[test]
fn a_29_entry_cassette_exits_1_naming_the_row() {
    let home = tempfile::tempdir().unwrap();
    let cassette = variant(home.path(), |c| {
        c["entries"].as_array_mut().unwrap().pop();
    });
    let out = orchestrator(home.path(), Some(&cassette));
    assert_eq!(out.status.code(), Some(1));
    let err = stderr(&out);
    assert!(
        err.contains("row cl15: pass refused") && err.contains("exhausted"),
        "{err}"
    );
    assert!(out.stdout.is_empty(), "a run without numbers prints none");
    assert!(!sidecar_path(home.path()).exists());
}

#[test]
fn the_usage_names_the_orchestrator_class() {
    let home = tempfile::tempdir().unwrap();
    let out = eval(home.path(), &root(), &["halt", "--class", "nosuch"]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("--class <butler|researcher|orchestrator>"),
        "{}",
        stderr(&out)
    );
}
