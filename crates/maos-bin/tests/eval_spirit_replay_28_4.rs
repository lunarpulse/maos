#![forbid(unsafe_code)]

//! Story 28-4 — the shared `maos eval` replay CLI, at process level.
//!
//! ```text
//! MAOS_INFERENCE_MODE=replay maos eval halt    --class orchestrator
//! MAOS_INFERENCE_MODE=replay maos eval intro   --class hello-spirit
//! MAOS_INFERENCE_MODE=replay maos eval extract --class mira
//! MAOS_INFERENCE_MODE=replay maos eval phrase  --class nash
//!        [--archive <file> --archive-sha256 <trusted digest>]
//! ```
//!
//! Every case spawns `env!("CARGO_BIN_EXE_maos")` with an emptied environment,
//! a fresh isolated `HOME`/`MAOS_HOME`/XDG tree and no provider key. No archive
//! is invented here and no provider route is exercised: this file covers only
//! the absent-archive, blocked-admission and refusal exits. The legacy
//! cassette/implicit halt routes (19.1, 28.1) stay with their existing targets
//! (`eval_halt_orchestrator.rs`, `eval_halt_18_2.rs`, `eval_distill_18_3.rs`)
//! and are deliberately not re-run here.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The new replay verbs and the one class each accepts.
const VERBS: [(&str, &str); 4] = [
    ("halt", "orchestrator"),
    ("intro", "hello-spirit"),
    ("extract", "mira"),
    ("phrase", "nash"),
];

const REFROZEN: [(&str, &str, &str, &str); 2] = [
    (
        "intro",
        "hello-spirit",
        "hello-v2.json",
        "missing case-bound issuance",
    ),
    (
        "phrase",
        "nash",
        "nash-v3.json",
        "missing independently admitted holdouts",
    ),
];

/// A fresh isolated world: `HOME`, `MAOS_HOME` (not yet created) and XDG dirs.
struct World {
    dir: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn maos_home(&self) -> PathBuf {
        self.dir.path().join("maos-home")
    }

    /// Nothing the run wrote under the isolated tree (no root, no sidecar).
    fn written(&self) -> Vec<PathBuf> {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                out.push(path.clone());
                if path.is_dir() {
                    walk(&path, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(self.dir.path(), &mut out);
        out
    }

    /// `maos eval <args>` with `mode` (if any) as `MAOS_INFERENCE_MODE` and
    /// `extra` environment on top of the cleared baseline.
    fn eval(&self, mode: Option<&str>, extra: &[(&str, &str)], args: &[&str]) -> Output {
        let cwd = self.dir.path().join("cwd");
        std::fs::create_dir_all(&cwd).unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_maos"));
        cmd.current_dir(&cwd)
            .arg("eval")
            .args(args)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.home())
            .env("MAOS_HOME", self.maos_home())
            .env("XDG_DATA_HOME", self.dir.path().join("xdg/data"))
            .env("XDG_CONFIG_HOME", self.dir.path().join("xdg/config"))
            .env("XDG_STATE_HOME", self.dir.path().join("xdg/state"))
            .env("XDG_CACHE_HOME", self.dir.path().join("xdg/cache"))
            .env("MAOS_OLLAMA_URL", "skip")
            .env("MAOS_SECRETS_BACKEND", "env");
        if let Some(mode) = mode {
            cmd.env("MAOS_INFERENCE_MODE", mode);
        }
        for (key, value) in extra {
            cmd.env(key, value);
        }
        cmd.output().expect("spawn maos")
    }

    fn replay(&self, args: &[&str]) -> Output {
        self.eval(Some("replay"), &[], args)
    }
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn class_args(verb: &str, class: &str) -> Vec<String> {
    vec![verb.to_owned(), "--class".to_owned(), class.to_owned()]
}

fn refs(args: &[String]) -> Vec<&str> {
    args.iter().map(String::as_str).collect()
}

/// A syntactically valid (64 lowercase hex, nonzero) trusted digest that
/// matches no archive, so it passes parsing and reaches admission/IO.
const DIGEST: &str = "1111111111111111111111111111111111111111111111111111111111111111";

/// The honest no-scoring statement a blocked admission prints; the only place
/// the words "model failure"/"exit pass" may appear, and only negated.
const NO_SCORING: &str =
    "all denominators withheld; no model failure counted; no exit pass claimed";

/// Words that would present a refusal as a model outcome or a quality result.
/// `allowed_no_scoring` permits exactly the negated `NO_SCORING` delimiter
/// line (admission blockers); everything else is scanned as-is.
fn assert_no_scoring_report(out: &Output, allowed_no_scoring: bool) {
    assert!(
        stdout(out).is_empty(),
        "a refusal must print no result on stdout: {}",
        stdout(out)
    );
    let mut text = format!("{}{}", stdout(out), stderr(out)).to_lowercase();
    if allowed_no_scoring {
        assert!(
            text.contains(NO_SCORING),
            "admission blocker must end with the no-scoring statement: {text}"
        );
        text = text.replace(NO_SCORING, "");
    }
    for word in [
        "quality pass",
        "passed",
        "floors held",
        "model failure",
        "model failed",
        "inference failed",
        "recall",
        "precision",
        "\"pass\"",
        "\"metrics\"",
        "\"denominator",
    ] {
        assert!(
            !text.contains(word),
            "refusal must not read as a result ({word:?}): {text}"
        );
    }
}

fn assert_no_model_or_quality_report(out: &Output) {
    assert_no_scoring_report(out, false);
}

fn assert_admission_blocker_report(out: &Output) {
    assert_no_scoring_report(out, true);
}

#[test]
fn orchestrator_and_mira_without_an_archive_exit_1_with_the_no_archive_diagnostic() {
    for (verb, class) in [("halt", "orchestrator"), ("extract", "mira")] {
        let world = World::new();
        let args = class_args(verb, class);
        let out = world.replay(&refs(&args));
        let err = stderr(&out).to_lowercase();
        assert_eq!(out.status.code(), Some(1), "{verb}/{class}: {err}");
        assert!(
            stdout(&out).is_empty(),
            "{verb}/{class}: stdout must be empty, got {}",
            stdout(&out)
        );
        assert!(
            err.contains("no authentic") && err.contains("archive"),
            "{verb}/{class}: expected the no-archive diagnostic, got {err}"
        );
        assert!(
            err.contains(class),
            "{verb}/{class}: diagnostic must name the class: {err}"
        );
        assert_no_model_or_quality_report(&out);
    }
}

#[test]
fn hello_and_nash_report_missing_authentic_evidence_for_the_refrozen_packets() {
    for (verb, class, packet, missing) in REFROZEN {
        let world = World::new();
        let args = class_args(verb, class);
        let out = world.replay(&refs(&args));
        let err = stderr(&out);
        assert_eq!(out.status.code(), Some(1), "{verb}/{class}: {err}");
        assert!(stdout(&out).is_empty(), "{verb}/{class}: {}", stdout(&out));
        assert!(
            err.to_lowercase().contains("admission"),
            "{verb}/{class}: must name the admission blocker: {err}"
        );
        assert!(err.contains(packet), "{verb}/{class}: wrong packet: {err}");
        assert!(
            err.contains(missing),
            "{verb}/{class}: missing blocker: {err}"
        );
        assert!(
            err.contains("authentic exact-pin replay"),
            "{verb}/{class}: {err}"
        );
        assert_admission_blocker_report(&out);
    }
}

/// Even with a paired archive the blocker is named first: the archive is not
/// consumed (it does not even need to exist).
#[test]
fn hello_and_nash_name_blockers_before_consuming_any_supplied_archive() {
    for (verb, class, packet, _) in REFROZEN {
        let world = World::new();
        let missing = world.dir.path().join("never-created.archive");
        let missing = missing.to_str().unwrap();
        let out = world.replay(&[
            verb,
            "--class",
            class,
            "--archive",
            missing,
            "--archive-sha256",
            DIGEST,
        ]);
        let err = stderr(&out);
        assert_eq!(out.status.code(), Some(1), "{verb}/{class}: {err}");
        assert!(stdout(&out).is_empty(), "{verb}/{class}: {}", stdout(&out));
        assert!(err.contains(packet), "{verb}/{class}: {err}");
        assert!(
            err.to_lowercase().contains("admission"),
            "{verb}/{class}: {err}"
        );
        assert!(
            !err.contains("never-created") && !err.to_lowercase().contains("no such file"),
            "{verb}/{class}: the archive must not be opened before the blocker: {err}"
        );
        assert_admission_blocker_report(&out);
    }
}

#[test]
fn the_new_verbs_refuse_with_2_outside_replay_before_any_root_is_built() {
    for (verb, class) in [
        ("intro", "hello-spirit"),
        ("extract", "mira"),
        ("phrase", "nash"),
    ] {
        for mode in [None, Some("live"), Some("record")] {
            let world = World::new();
            let args = class_args(verb, class);
            let out = world.eval(mode, &[], &refs(&args));
            assert_eq!(
                out.status.code(),
                Some(2),
                "{verb}/{class} mode={mode:?}: {}",
                stderr(&out)
            );
            assert!(stdout(&out).is_empty(), "{verb}/{class} mode={mode:?}");
            assert!(
                stderr(&out).contains("MAOS_INFERENCE_MODE=replay"),
                "{verb}/{class} mode={mode:?}: {}",
                stderr(&out)
            );
            assert!(
                !world.maos_home().exists() && !world.home().exists(),
                "{verb}/{class} mode={mode:?}: refused after touching a root: {:?}",
                world.written()
            );
        }
    }
}

#[test]
fn a_malformed_verb_or_class_exits_2_in_replay_mode() {
    let cases: [&[&str]; 9] = [
        &["frobnicate", "--class", "orchestrator"],
        &["halt", "--class", "nosuch"],
        &["halt", "--class", "mira"],
        &["intro", "--class", "orchestrator"],
        &["intro", "--class", "nash"],
        &["extract", "--class", "nash"],
        &["phrase", "--class", "mira"],
        &["phrase"],
        &["extract", "--class"],
    ];
    for args in cases {
        let world = World::new();
        let out = world.replay(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
        assert!(stdout(&out).is_empty(), "{args:?}");
        assert!(!world.maos_home().exists(), "{args:?}: built a root");
    }
}

#[test]
fn the_archive_flags_are_paired_or_exit_2() {
    for (verb, class) in VERBS {
        let world = World::new();
        let only_archive = world.replay(&[verb, "--class", class, "--archive", "/nonexistent/a"]);
        assert_eq!(
            only_archive.status.code(),
            Some(2),
            "{verb}: {}",
            stderr(&only_archive)
        );
        let only_digest = world.replay(&[verb, "--class", class, "--archive-sha256", DIGEST]);
        assert_eq!(
            only_digest.status.code(),
            Some(2),
            "{verb}: {}",
            stderr(&only_digest)
        );
        let dangling = world.replay(&[verb, "--class", class, "--archive"]);
        assert_eq!(dangling.status.code(), Some(2), "{verb}");
        let dangling = world.replay(&[
            verb,
            "--class",
            class,
            "--archive",
            "/nonexistent/a",
            "--archive-sha256",
        ]);
        assert_eq!(dangling.status.code(), Some(2), "{verb}");
        for out in [&only_archive, &only_digest, &dangling] {
            assert!(stdout(out).is_empty(), "{verb}");
        }
        assert!(!world.maos_home().exists(), "{verb}: built a root");
    }
}

/// A malformed or all-zero trusted digest is a usage error (2) before any
/// archive is touched, for every new verb.
#[test]
fn a_malformed_archive_digest_exits_2_before_any_io() {
    for (verb, class) in VERBS {
        for bad in [
            "",
            "abc",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "1111111111111111111111111111111111111111111111111111111111111111A",
            "GGGG111111111111111111111111111111111111111111111111111111111111",
            "AAAA111111111111111111111111111111111111111111111111111111111111",
        ] {
            let world = World::new();
            let out = world.replay(&[
                verb,
                "--class",
                class,
                "--archive",
                "/nonexistent/a",
                "--archive-sha256",
                bad,
            ]);
            assert_eq!(
                out.status.code(),
                Some(2),
                "{verb} {bad:?}: {}",
                stderr(&out)
            );
            assert!(stdout(&out).is_empty(), "{verb} {bad:?}");
            assert!(!world.maos_home().exists(), "{verb} {bad:?}: built a root");
        }
    }
}

/// A trusted archive that is missing or does not match its digest is an
/// evaluation failure (1), never a usage error and never a fallback.
#[test]
fn a_missing_or_mismatched_trusted_archive_exits_1_without_fallback() {
    for (verb, class) in [("halt", "orchestrator"), ("extract", "mira")] {
        let world = World::new();
        let missing = world.dir.path().join("absent.archive");
        let out = world.replay(&[
            verb,
            "--class",
            class,
            "--archive",
            missing.to_str().unwrap(),
            "--archive-sha256",
            DIGEST,
        ]);
        assert_eq!(out.status.code(), Some(1), "{verb}: {}", stderr(&out));
        assert!(stdout(&out).is_empty(), "{verb}: {}", stdout(&out));
        assert_no_model_or_quality_report(&out);

        let present = world.dir.path().join("present.archive");
        std::fs::write(&present, b"not an authentic archive").unwrap();
        let out = world.replay(&[
            verb,
            "--class",
            class,
            "--archive",
            present.to_str().unwrap(),
            "--archive-sha256",
            DIGEST,
        ]);
        assert_eq!(out.status.code(), Some(1), "{verb}: {}", stderr(&out));
        assert!(stdout(&out).is_empty(), "{verb}: {}", stdout(&out));
        assert_no_model_or_quality_report(&out);
    }
}

/// Explicit replay never falls back to the old seed, the cassette router or a
/// producer seed: a malformed seed, an exported cassette or strict flag leaves
/// the no-archive refusal at 1 with nothing on stdout.
#[test]
fn explicit_replay_never_falls_back_to_a_seed_or_a_cassette() {
    let cassette = "crates/maos-journey-test/cassettes/j1/orchestrator-halt-corpus-v0.1.json";
    let cases: [&[(&str, &str)]; 3] = [
        &[("MAOS_EVAL_PRODUCER_SEED", "not-hex")],
        &[
            ("MAOS_REPLAY_CASSETTE", cassette),
            ("MAOS_REPLAY_STRICT", "1"),
        ],
        &[
            ("MAOS_EVAL_PRODUCER_SEED", "zz"),
            ("MAOS_EVAL_PRODUCER_PUBKEY", "zz"),
            ("MAOS_REPLAY_CASSETTE", cassette),
        ],
    ];
    for extra in cases {
        for (verb, class) in [("halt", "orchestrator"), ("extract", "mira")] {
            let world = World::new();
            let out = world.eval(Some("replay"), extra, &[verb, "--class", class]);
            let err = stderr(&out);
            assert_eq!(out.status.code(), Some(1), "{verb} {extra:?}: {err}");
            assert!(
                stdout(&out).is_empty(),
                "{verb} {extra:?}: {}",
                stdout(&out)
            );
            assert!(
                err.to_lowercase().contains("archive"),
                "{verb} {extra:?}: {err}"
            );
            assert_no_model_or_quality_report(&out);
            assert!(
                !world.written().iter().any(|p| p
                    .extension()
                    .is_some_and(|e| e == "sha256" || e == "sidecar")),
                "{verb} {extra:?}: published evidence on a refusal: {:?}",
                world.written()
            );
        }
    }
}

/// Explicit replay for `halt --class orchestrator` always takes the strict
/// archive route: the legacy `--cassette` flag is refused with 2 and nothing
/// on stdout, never a fall-through to the old cassette route.
#[test]
fn explicit_replay_refuses_a_legacy_cassette_flag_on_halt_orchestrator() {
    let cassette = "crates/maos-journey-test/cassettes/j1/orchestrator-halt-corpus-v0.1.json";
    let cases: [&[&str]; 4] = [
        &["halt", "--class", "orchestrator", "--cassette", cassette],
        &["halt", "--class", "orchestrator", "--cassette"],
        &["halt", "--cassette", cassette, "--class", "orchestrator"],
        &["halt", "--class=orchestrator", "--cassette=x"],
    ];
    for args in cases {
        let world = World::new();
        let out = world.replay(args);
        let err = stderr(&out);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {err}");
        assert!(stdout(&out).is_empty(), "{args:?}: {}", stdout(&out));
        assert!(err.contains("--cassette"), "{args:?}: {err}");
        assert_no_model_or_quality_report(&out);
        assert!(!world.maos_home().exists(), "{args:?}: built a root");
    }
}

/// Explicit replay `halt` never falls through to the legacy parser on a
/// duplicate (either order), missing, unknown or malformed class or an
/// unrelated option: all exit 2 with nothing on stdout and no root built.
#[test]
fn explicit_replay_halt_refuses_ambiguous_class_selectors_before_legacy() {
    let cases: [&[&str]; 10] = [
        &["halt", "--class", "butler", "--class", "orchestrator"],
        &["halt", "--class", "orchestrator", "--class", "butler"],
        &["halt", "--class=butler", "--class=orchestrator"],
        &["halt", "--class", "butler", "--class", "butler"],
        &["halt"],
        &["halt", "--class"],
        &["halt", "--class", "nosuch"],
        &["halt", "--class", "butler", "--bogus"],
        &[
            "halt",
            "--class",
            "butler",
            "--cassette",
            "a",
            "--cassette",
            "b",
        ],
        &["halt", "--class", "butler", "--cassette"],
    ];
    for args in cases {
        let world = World::new();
        let out = world.replay(args);
        let err = stderr(&out);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {err}");
        assert!(stdout(&out).is_empty(), "{args:?}: {}", stdout(&out));
        assert_no_model_or_quality_report(&out);
        assert!(!world.maos_home().exists(), "{args:?}: built a root");
    }
}

/// The usage a refusal prints names the paired archive flags exactly.
#[test]
fn the_usage_names_the_paired_archive_flags() {
    let world = World::new();
    let out = world.replay(&["extract", "--class", "nosuch"]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(err.contains("--archive <file>"), "{err}");
    assert!(err.contains("--archive-sha256 <"), "{err}");
    for class in ["orchestrator", "hello-spirit", "mira", "nash"] {
        assert!(err.contains(class), "usage must name {class}: {err}");
    }
}

#[test]
fn collection_checks_the_frozen_admission_before_requiring_live_credentials() {
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};

    let world = World::new();
    {
        use std::os::unix::fs::PermissionsExt;
        // The collection directory must be owner-only.
        std::fs::set_permissions(world.dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let path = world.dir.path().join("review.json");
    let archive = world.dir.path().join("new.archive");
    let corpus: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/spirit-eval-28-4/orchestrator.json"
    ))
    .unwrap();
    let cells: Vec<_> = corpus["records"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|row| {
            [
                ("anthropic", "claude-haiku-5-5"),
                ("openai", "gpt-4o-mini-2024-07-18"),
            ]
            .map(|(p, m)| {
                json!({"row_id": row["id"], "family": row["family"], "provider_id": p, "model_id": m})
            })
        })
        .collect();
    let mut decision = json!({
        "schema": "maos.spirit-collection-admission.v1",
        "class": "orchestrator",
        "run_id": "offline-cli-test",
        "corpus_version": "spirit-eval-28-4-orchestrator-holdout-v1",
        "corpus_sha256": "9efca0f2c6d91dfef84f1d3e0c224f8f87322cb802a76ed82163126cdf1acad2",
        "label_version": "oracle-witness-v1",
        "prompt_version": orchestrator::AMBIGUITY_PROMPT_VERSION,
        "template_sha256": "e15182d2abd228d1add33ea65786e4555e488197769e18bd7a8c063b2f473b7e",
        "reviewer": "synthetic CLI control",
        "label_evidence": "synthetic test only",
        "exposure_evidence": "synthetic test only",
        "predecessors": [],
        "cells": cells
    });
    let save = |v: &Value| {
        let bytes = serde_json::to_vec(v).unwrap();
        let digest = format!("{:x}", Sha256::digest(&bytes));
        std::fs::write(&path, bytes).unwrap();
        digest
    };
    // The operator's one-shot authorization for each admission digest launched
    // (run id fixed by the admission above); `grant` turns that off.
    let grant = std::cell::Cell::new(true);
    let launch = |mode, extra, digest: &str| {
        if grant.get() {
            use std::os::unix::fs::PermissionsExt;
            let file = world.dir.path().join(format!("authorize-{digest}.json"));
            let consumed = world
                .dir
                .path()
                .join(format!("authorize-{digest}.consumed"));
            if !consumed.exists() {
                std::fs::write(
                    &file,
                    serde_json::to_vec(&json!({
                        "schema": "maos.spirit-collection-authorization.v1",
                        "run_id": "offline-cli-test",
                        "admission_sha256": digest,
                    }))
                    .unwrap(),
                )
                .unwrap();
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
            }
        }
        world.eval(
            mode,
            extra,
            &[
                "collect",
                "--class",
                "orchestrator",
                "--admission",
                path.to_str().unwrap(),
                "--admission-sha256",
                digest,
                "--private-dir",
                world.dir.path().to_str().unwrap(),
                "--out",
                "new.archive",
            ],
        )
    };
    let digest = save(&decision);
    // The r1 alias admission, otherwise identical, is refused at the ordered
    // matrix before any credential lookup.
    let mut alias = decision.clone();
    for cell in alias["cells"].as_array_mut().unwrap() {
        if cell["provider_id"] == "openai" {
            cell["model_id"] = json!("gpt-4o-mini");
        }
    }
    let out = launch(Some("record"), &[], &save(&alias));
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("entire ordered frozen matrix"),
        "{}",
        stderr(&out)
    );
    assert!(!stderr(&out).contains("no credential configured"));
    assert!(out.stdout.is_empty());
    assert!(!archive.exists());
    assert_eq!(save(&decision), digest, "dated admission restored");
    for mode in [None, Some("replay"), Some("live")] {
        let out = launch(mode, &[], &digest);
        assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
        assert!(stderr(&out).contains("explicit MAOS_INFERENCE_MODE=record"));
        assert!(out.stdout.is_empty());
    }
    let out = launch(
        Some("record"),
        &[("MAOS_REPLAY_CASSETTE", "wrong.json")],
        &digest,
    );
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(stderr(&out).contains("does not accept MAOS_REPLAY_CASSETTE"));
    let out = launch(Some("record"), &[], DIGEST);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("do not match the trusted bounded digest"));
    decision["cells"].as_array_mut().unwrap().swap(0, 1);
    let out = launch(Some("record"), &[], &save(&decision));
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("entire ordered frozen matrix"),
        "{}",
        stderr(&out)
    );
    decision["cells"].as_array_mut().unwrap().swap(0, 1);
    decision["run_id"] = json!("fixture-run");
    let out = launch(Some("record"), &[], &save(&decision));
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("run_id marks fixture"),
        "{}",
        stderr(&out)
    );
    decision["run_id"] = json!("offline-cli-test");
    let out = launch(Some("record"), &[], &save(&decision));
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("no credential configured for anthropic"),
        "{}",
        stderr(&out)
    );
    assert!(out.stdout.is_empty());
    assert!(!archive.exists());
    // Exact v2 version + hash is admitted and reaches the same credential
    // preflight (empty credentials, no archive). A v2 version paired with the
    // v1 digest (or v1 version with the v2 digest) fails before key lookup.
    const V2_VERSION: &str = "orchestrator-ambiguity/v2";
    const V2_HASH: &str = "bc5598c79bea8a3047e96f1e0e2063dbeb4d56edfdbf7bd65dc59d42d9fac693";
    let v1_hash = decision["template_sha256"].clone();
    let v1_version = decision["prompt_version"].clone();
    decision["prompt_version"] = json!(V2_VERSION);
    decision["template_sha256"] = json!(V2_HASH);
    let out = launch(Some("record"), &[], &save(&decision));
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("no credential configured for anthropic"),
        "{}",
        stderr(&out)
    );
    assert!(out.stdout.is_empty());
    assert!(!archive.exists());
    assert!(!world.maos_home().exists());
    decision["template_sha256"] = v1_hash;
    let out = launch(Some("record"), &[], &save(&decision));
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        !stderr(&out).contains("no credential configured"),
        "{}",
        stderr(&out)
    );
    assert!(out.stdout.is_empty());
    assert!(!archive.exists());
    assert!(!world.maos_home().exists());
    decision["prompt_version"] = v1_version;
    decision["template_sha256"] = json!(V2_HASH);
    let out = launch(Some("record"), &[], &save(&decision));
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        !stderr(&out).contains("no credential configured"),
        "{}",
        stderr(&out)
    );
    assert!(out.stdout.is_empty());
    assert!(!archive.exists());
    assert!(!world.maos_home().exists());

    // Without the operator's authorization nothing is attempted, even with the
    // otherwise-valid admission; credentials are not consulted first.
    decision["prompt_version"] = json!(orchestrator::AMBIGUITY_PROMPT_VERSION);
    decision["template_sha256"] =
        json!("e15182d2abd228d1add33ea65786e4555e488197769e18bd7a8c063b2f473b7e");
    let ungranted = save(&decision);
    let file = world.dir.path().join(format!("authorize-{ungranted}.json"));
    let _ = std::fs::remove_file(&file);
    grant.set(false);
    let out = launch(Some("record"), &[], &ungranted);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("no operator authorization"),
        "{}",
        stderr(&out)
    );
    assert!(!stderr(&out).contains("no credential configured"));
    // A private directory inside a git worktree is refused outright.
    std::fs::create_dir(world.dir.path().join(".git")).unwrap();
    grant.set(true);
    let out = launch(Some("record"), &[], &ungranted);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("inside a git worktree"),
        "{}",
        stderr(&out)
    );
    assert!(!archive.exists());
}

/// Hello/Nash admitted replay: the admission is validated before any scorer is
/// reached, so absent or tampered evidence is a failure (1) with no report.
#[test]
fn admitted_hello_and_nash_deny_missing_or_malformed_evidence_with_1() {
    for (verb, class) in [("intro", "hello-spirit"), ("phrase", "nash")] {
        let world = World::new();
        let archive = world.dir.path().join("evidence.archive");
        std::fs::write(&archive, b"not an authentic archive").unwrap();
        let missing = world.dir.path().join("absent-admission.json");
        let adjudication = world.dir.path().join("adjudication.json");
        std::fs::write(&adjudication, b"not an adjudication").unwrap();
        let present = world.dir.path().join("admission.json");
        std::fs::write(&present, b"{\"not\":\"an admission\"}").unwrap();
        for (admission, expected) in [
            (&missing, "admission file"),
            (&present, "do not match the trusted bounded digest"),
        ] {
            let mut args = vec![
                verb,
                "--class",
                class,
                "--admission",
                admission.to_str().unwrap(),
                "--admission-sha256",
                DIGEST,
                "--archive",
                archive.to_str().unwrap(),
                "--archive-sha256",
                DIGEST,
            ];
            if class == "nash" {
                args.extend([
                    "--adjudication",
                    adjudication.to_str().unwrap(),
                    "--adjudication-sha256",
                    DIGEST,
                ]);
            }
            let out = world.replay(&args);
            assert_eq!(out.status.code(), Some(1), "{verb}: {}", stderr(&out));
            assert_no_model_or_quality_report(&out);
            assert!(
                stderr(&out).contains(expected),
                "{verb}: expected `{expected}`: {}",
                stderr(&out)
            );
        }
        assert!(!world.maos_home().exists());
    }
}

/// Misplaced, partial or incomplete admitted-evidence flags are syntax errors.
#[test]
fn admitted_evidence_flags_are_paired_and_class_scoped_or_exit_2() {
    let world = World::new();
    let file = world.dir.path().join("evidence.json");
    std::fs::write(&file, b"{}").unwrap();
    let f = file.to_str().unwrap();
    let cases: Vec<Vec<&str>> = vec![
        // Unpaired admission or adjudication.
        vec!["intro", "--class", "hello-spirit", "--admission", f],
        vec![
            "intro",
            "--class",
            "hello-spirit",
            "--admission-sha256",
            DIGEST,
        ],
        vec!["phrase", "--class", "nash", "--adjudication", f],
        vec!["phrase", "--class", "nash", "--adjudication-sha256", DIGEST],
        // Malformed digests.
        vec![
            "intro",
            "--class",
            "hello-spirit",
            "--admission",
            f,
            "--admission-sha256",
            "nothex",
            "--archive",
            f,
            "--archive-sha256",
            DIGEST,
        ],
        // Admission without its archive pair.
        vec![
            "intro",
            "--class",
            "hello-spirit",
            "--admission",
            f,
            "--admission-sha256",
            DIGEST,
        ],
        // Nash needs the adjudication pair with the admission.
        vec![
            "phrase",
            "--class",
            "nash",
            "--admission",
            f,
            "--admission-sha256",
            DIGEST,
            "--archive",
            f,
            "--archive-sha256",
            DIGEST,
        ],
        // Adjudication is Nash-only.
        vec![
            "intro",
            "--class",
            "hello-spirit",
            "--admission",
            f,
            "--admission-sha256",
            DIGEST,
            "--archive",
            f,
            "--archive-sha256",
            DIGEST,
            "--adjudication",
            f,
            "--adjudication-sha256",
            DIGEST,
        ],
        // Admission flags belong to Hello/Nash only.
        vec![
            "halt",
            "--class",
            "orchestrator",
            "--admission",
            f,
            "--admission-sha256",
            DIGEST,
            "--archive",
            f,
            "--archive-sha256",
            DIGEST,
        ],
        vec![
            "extract",
            "--class",
            "mira",
            "--admission",
            f,
            "--admission-sha256",
            DIGEST,
            "--archive",
            f,
            "--archive-sha256",
            DIGEST,
        ],
        vec![
            "halt",
            "--class",
            "researcher",
            "--admission",
            f,
            "--admission-sha256",
            DIGEST,
        ],
    ];
    for args in cases {
        let out = world.replay(&args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
        assert!(stdout(&out).is_empty(), "{args:?}: {}", stdout(&out));
    }
    assert!(!world.maos_home().exists());
}
