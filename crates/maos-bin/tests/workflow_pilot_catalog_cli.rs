//! DSA story 3.2: the pilot catalog stays bound to the qualified prompt and model.
//!
//! The binding values come from the operator-approved go decision in
//! `_bmad-output/initiative-dsa/.../story-record-the-charter-amendment-and-go-decision.md`.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use sha2::{Digest, Sha256};
use tempfile::{tempdir, TempDir};

const PILOT_CATALOG: &str = "catalog-pilot-haiku55.toml";
const QUALIFIED_PROVIDER: &str = "anthropic";
const QUALIFIED_MODEL: &str = "claude-haiku-5-5";
const QUALIFIED_PROMPT_SHA256: &str =
    "a672a542e0fe25c55e114abe45e9dd4cd8bd75587c96f4f5cfd5d10a32f187a7";
const REPLAY_TAPE: &str = "invoice-evidence-missing.cassette.json";

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/workflows")
        .join(name)
}

/// Checks the extractor pin and prompt digest of a catalog text.
fn binding_error(catalog: &str) -> Option<String> {
    let parsed: toml::Value = match toml::from_str(catalog) {
        Ok(value) => value,
        Err(error) => return Some(format!("catalog does not parse: {error}")),
    };
    let Some(rule) = parsed
        .get("agents")
        .and_then(|agents| agents.get("invoice-evidence-extractor"))
        .and_then(|agent| agent.get("rule"))
    else {
        return Some("extractor rule is missing".into());
    };
    let text = |key: &str| rule.get(key).and_then(toml::Value::as_str).unwrap_or("");
    if text("provider") != QUALIFIED_PROVIDER || text("model") != QUALIFIED_MODEL {
        return Some(format!(
            "extractor pin is {}/{}, expected {QUALIFIED_PROVIDER}/{QUALIFIED_MODEL}",
            text("provider"),
            text("model")
        ));
    }
    let digest = format!("{:x}", Sha256::digest(text("prompt").as_bytes()));
    (digest != QUALIFIED_PROMPT_SHA256)
        .then(|| format!("prompt digest is {digest}, expected {QUALIFIED_PROMPT_SHA256}"))
}

fn pilot_catalog() -> String {
    fs::read_to_string(example(PILOT_CATALOG)).unwrap()
}

#[test]
fn the_pilot_catalog_pins_the_qualified_prompt_and_model() {
    assert_eq!(binding_error(&pilot_catalog()), None);
}

#[test]
fn a_changed_prompt_or_pin_fails_the_binding() {
    let catalog = pilot_catalog();

    let edited_prompt =
        catalog.replacen("Read the invoice excerpt.", "Read the invoice excerpt!", 1);
    assert_ne!(edited_prompt, catalog);
    assert!(binding_error(&edited_prompt)
        .unwrap()
        .contains("prompt digest"));

    for (from, to) in [
        (
            "model = \"claude-haiku-5-5\"",
            "model = \"claude-haiku-4-5\"",
        ),
        ("provider = \"anthropic\"", "provider = \"ollama\""),
    ] {
        let edited_pin = catalog.replacen(from, to, 1);
        assert_ne!(
            edited_pin, catalog,
            "{from} must occur in the pilot catalog"
        );
        assert!(
            binding_error(&edited_pin)
                .unwrap()
                .contains("extractor pin"),
            "{to}"
        );
    }
}

fn setup() -> TempDir {
    let dir = tempdir().unwrap();
    let home = dir.path().join("maos");
    fs::create_dir(&home).unwrap();
    fs::copy(example(PILOT_CATALOG), home.join("workflow-catalog.toml")).unwrap();
    dir
}

#[derive(Clone, Copy)]
enum Mode<'a> {
    Rules,
    Replay(&'a Path),
    Live,
}

fn maos(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_maos"));
    cmd.current_dir(dir)
        .env_clear()
        .env("HOME", dir)
        .env("MAOS_HOME", dir.join("maos"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("MAOS_SECRETS_BACKEND", "env");
    cmd
}

/// Number of inference audit rows in the home; every provider call writes one.
#[track_caller]
fn inference_rows(dir: &Path) -> usize {
    let out = maos(dir)
        .args([
            "audit",
            "query",
            "--intent-contains",
            "infer:",
            "--format",
            "ndjson",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|row| row["kind"] == "inference.call")
        .count()
}

fn workflow(
    dir: &Path,
    verb: &str,
    first: impl AsRef<OsStr>,
    second: impl AsRef<OsStr>,
    mode: Mode<'_>,
) -> Output {
    let mut cmd = maos(dir);
    match mode {
        Mode::Rules => {}
        Mode::Replay(tape) => {
            cmd.env("MAOS_INFERENCE_MODE", "replay")
                .env("MAOS_REPLAY_STRICT", "1")
                .env("MAOS_REPLAY_CASSETTE", tape);
        }
        Mode::Live => {
            // A closed loopback port satisfies "an explicitly configured provider" so the
            // compare-only refusal is the check under test; no call can leave the host.
            cmd.env("MAOS_INFERENCE_MODE", "live")
                .env("MAOS_OLLAMA_URL", "http://127.0.0.1:9");
        }
    }
    cmd.args(["workflow", verb]).arg(first).arg(second);
    cmd.output().unwrap()
}

#[track_caller]
fn record(out: &Output, field: &str) -> Value {
    assert!(out.status.success(), "{out:?}");
    std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|record| record.get(field).is_some())
        .unwrap_or_else(|| panic!("missing {field}: {out:?}"))
}

#[test]
fn the_pilot_catalog_plans_and_applies_under_strict_replay_without_a_provider() {
    let dir = setup();
    let tape = example(REPLAY_TAPE);
    let plan = record(
        &workflow(
            dir.path(),
            "plan",
            example("invoice-evidence.toml"),
            "pilot.json",
            Mode::Rules,
        ),
        "digest",
    );
    let extractor = &plan["packages"]["invoice-evidence-extractor"]["rule"];
    assert_eq!(extractor["provider"], QUALIFIED_PROVIDER);
    assert_eq!(extractor["model"], QUALIFIED_MODEL);

    // `apply` is admission only. No API key is in the environment and the strict tape holds no
    // entry for the pilot prompt, so a provider call would fail this command.
    let applied = workflow(
        dir.path(),
        "apply",
        "pilot.json",
        plan["digest"].as_str().unwrap(),
        Mode::Replay(&tape),
    );
    assert_eq!(
        record(&applied, "event")["event"],
        "workflow_activated",
        "{applied:?}"
    );
    assert_eq!(
        inference_rows(dir.path()),
        0,
        "apply must not call a provider"
    );
}

#[test]
fn workflow_run_refuses_live_mode_on_the_pilot_catalog() {
    let dir = setup();
    let tape = example(REPLAY_TAPE);
    let plan = record(
        &workflow(
            dir.path(),
            "plan",
            example("invoice-evidence.toml"),
            "pilot.json",
            Mode::Rules,
        ),
        "digest",
    );
    let applied = workflow(
        dir.path(),
        "apply",
        "pilot.json",
        plan["digest"].as_str().unwrap(),
        Mode::Replay(&tape),
    );
    assert!(applied.status.success(), "{applied:?}");

    let out = workflow(
        dir.path(),
        "run",
        "invoice-evidence",
        example("invoice-evidence-missing.json"),
        Mode::Live,
    );
    assert!(!out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("supported only by `workflow compare`"),
        "{out:?}"
    );
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .all(|line| serde_json::from_str::<Value>(line).is_err()),
        "no result record under live: {out:?}"
    );
    assert_eq!(
        inference_rows(dir.path()),
        0,
        "refusal must precede any call"
    );
}
