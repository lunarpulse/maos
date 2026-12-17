use std::path::{Path, PathBuf};

const SCHEMA_V1: &str = "maos.journey.cassette/v1";
const SCHEMA_V2: &str = "maos.journey.cassette/v2";
/// The keys every v2 entry carries and no v1 entry has.
const PLAN_KEYS: [&str; 3] = ["plan_sha256", "applied", "reasoning_tokens"];

fn cassette_paths(root: &Path) -> Vec<PathBuf> {
    fn visit(directory: &Path, paths: &mut Vec<PathBuf>) {
        let entries = std::fs::read_dir(directory).expect("read cassette directory");
        for entry in entries {
            let path = entry.expect("read cassette entry").path();
            if path.is_dir() {
                visit(&path, paths);
            } else if path
                .extension()
                .is_some_and(|extension| extension == "json")
            {
                paths.push(path);
            }
        }
    }

    let mut paths = Vec::new();
    visit(root, &mut paths);
    paths.sort();
    paths
}

fn validate_corpus(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("cassette corpus is empty".into());
    }
    for path in paths {
        // A `<stem>.verdicts.json` sidecar is not a cassette, but it must sit beside one.
        if let Some(stem) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".verdicts.json"))
        {
            let sibling = path.with_file_name(format!("{stem}.json"));
            if !paths.contains(&sibling) {
                return Err(format!(
                    "sidecar {} has no sibling cassette {}",
                    path.display(),
                    sibling.display()
                ));
            }
            continue;
        }
        let data = std::fs::read(path)
            .map_err(|error| format!("read cassette {}: {error}", path.display()))?;
        let cassette: serde_json::Value = serde_json::from_slice(&data)
            .map_err(|error| format!("parse cassette {}: {error}", path.display()))?;
        match cassette
            .get("provenance")
            .and_then(serde_json::Value::as_str)
        {
            Some("seed" | "live-record") => {}
            _ => {
                return Err(format!(
                    "cassette {} has illegal provenance",
                    path.display()
                ));
            }
        }
        let schema = match cassette
            .get("schema_version")
            .and_then(serde_json::Value::as_str)
        {
            Some(schema @ (SCHEMA_V1 | SCHEMA_V2)) => schema,
            _ => {
                return Err(format!(
                    "cassette {} has an unsupported schema_version",
                    path.display()
                ));
            }
        };
        // An empty array is a cassette with no entries; an absent or mistyped one is not.
        let Some(entries) = cassette
            .get("entries")
            .and_then(serde_json::Value::as_array)
        else {
            return Err(format!(
                "cassette {} lacks an entries array",
                path.display()
            ));
        };
        for (index, entry) in entries.iter().enumerate() {
            if schema == SCHEMA_V2 {
                if let Some(key) = PLAN_KEYS.iter().find(|key| entry.get(**key).is_none()) {
                    return Err(format!(
                        "cassette {} entry {index} lacks the v2 plan key {key}",
                        path.display()
                    ));
                }
            } else if let Some(key) = PLAN_KEYS.iter().find(|key| entry.get(**key).is_some()) {
                return Err(format!(
                    "cassette {} entry {index} carries the v2 plan key {key} in a v1 file",
                    path.display()
                ));
            }
        }
    }
    Ok(())
}

#[test]
fn checked_in_cassettes_have_legal_provenance() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("cassettes");
    let paths = cassette_paths(&root);
    assert!(
        paths.len() >= 3,
        "cassette corpus denominator unexpectedly shrank: {}",
        paths.len()
    );
    validate_corpus(&paths).unwrap();
}

#[test]
fn corpus_gate_refuses_missing_and_illegal_provenance() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("cassette.json");
    for cassette in [
        serde_json::json!({"schema_version": "maos.journey.cassette/v1", "entries": []}),
        serde_json::json!({
            "schema_version": "maos.journey.cassette/v1",
            "provenance": "imported",
            "entries": []
        }),
    ] {
        std::fs::write(&path, serde_json::to_vec(&cassette).unwrap()).unwrap();
        let error = validate_corpus(std::slice::from_ref(&path)).unwrap_err();
        assert!(error.contains("provenance"), "unexpected error: {error}");
    }
    // The refusal names the file, never the value it found.
    let error = validate_corpus(std::slice::from_ref(&path)).unwrap_err();
    assert!(!error.contains("imported"), "{error}");
}

#[test]
fn corpus_gate_refuses_an_absent_or_mistyped_entries_array_and_stray_plan_keys() {
    for schema in [SCHEMA_V1, SCHEMA_V2] {
        for entries in [
            None,
            Some(serde_json::Value::Null),
            Some(serde_json::json!({})),
            Some(serde_json::json!("entries")),
        ] {
            let mut cassette = serde_json::json!({"schema_version": schema, "provenance": "seed"});
            if let Some(entries) = entries {
                cassette["entries"] = entries;
            }
            let error = gate(&cassette).unwrap_err();
            assert!(
                error.contains("lacks an entries array"),
                "{schema}: {error}"
            );
        }
        // A present, empty array is a legal cassette.
        gate(&serde_json::json!({"schema_version": schema, "provenance": "seed", "entries": []}))
            .unwrap();
    }
    // A v1 entry carries none of the v2 keys the runtime reader refuses there.
    for key in PLAN_KEYS {
        let mut entry = serde_json::json!({"sequence": 0});
        entry[key] = v2_entry()[key].clone();
        let error = gate(&serde_json::json!({
            "schema_version": SCHEMA_V1,
            "provenance": "seed",
            "entries": [serde_json::json!({"sequence": 0}), entry],
        }))
        .unwrap_err();
        assert!(
            error.contains("entry 1") && error.contains(&format!("plan key {key} in a v1 file")),
            "{key}: {error}"
        );
    }
}

#[test]
fn corpus_gate_refuses_an_empty_file_set() {
    let error = validate_corpus(&[]).unwrap_err();
    assert!(error.contains("empty"));
}

#[test]
fn corpus_gate_accepts_a_sidecar_only_beside_a_legal_cassette() {
    let directory = tempfile::tempdir().unwrap();
    let cassette = directory.path().join("x.promoted.json");
    let sidecar = directory.path().join("x.promoted.verdicts.json");
    std::fs::write(&sidecar, b"{}").unwrap();
    let error = validate_corpus(std::slice::from_ref(&sidecar)).unwrap_err();
    assert!(error.contains("no sibling cassette"), "{error}");
    std::fs::write(
        &cassette,
        br#"{"schema_version":"maos.journey.cassette/v1","provenance":"live-record","entries":[]}"#,
    )
    .unwrap();
    validate_corpus(&[cassette.clone(), sidecar.clone()]).unwrap();
    std::fs::write(&cassette, br#"{"entries":[]}"#).unwrap();
    assert!(validate_corpus(&[cassette, sidecar]).is_err());
}

fn v2_entry() -> serde_json::Value {
    serde_json::json!({
        "sequence": 0,
        "plan_sha256": "ab".repeat(32),
        "applied": "unrecorded:not_captured",
        "reasoning_tokens": null,
    })
}

fn gate(cassette: &serde_json::Value) -> Result<(), String> {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("cassette.json");
    std::fs::write(&path, serde_json::to_vec(cassette).unwrap()).unwrap();
    validate_corpus(std::slice::from_ref(&path))
}

#[test]
fn cassette_provenance_accepts_v2_seed_and_live_record() {
    for provenance in ["seed", "live-record"] {
        gate(&serde_json::json!({
            "schema_version": SCHEMA_V2,
            "provenance": provenance,
            "entries": [v2_entry()],
        }))
        .unwrap();
    }
}

#[test]
fn cassette_provenance_rejects_v2_missing_plan() {
    // Legal provenance and schema, so only the plan guard can refuse each of these.
    for key in PLAN_KEYS {
        let mut entry = v2_entry();
        entry.as_object_mut().unwrap().remove(key);
        let error = gate(&serde_json::json!({
            "schema_version": SCHEMA_V2,
            "provenance": "live-record",
            "entries": [v2_entry(), entry],
        }))
        .unwrap_err();
        assert!(
            error.contains("entry 1") && error.contains(&format!("plan key {key}")),
            "{key}: {error}"
        );
    }
    // Legal provenance and complete plan keys, so only the schema guard can refuse.
    for schema in ["maos.journey.cassette/v3", ""] {
        let error = gate(&serde_json::json!({
            "schema_version": schema,
            "provenance": "seed",
            "entries": [v2_entry()],
        }))
        .unwrap_err();
        assert!(error.contains("unsupported schema_version"), "{error}");
    }
    // A legal schema and complete plan keys, so only the provenance guard can refuse.
    let error = gate(&serde_json::json!({
        "schema_version": SCHEMA_V2,
        "provenance": "imported",
        "entries": [v2_entry()],
    }))
    .unwrap_err();
    assert!(error.contains("illegal provenance"), "{error}");
}

/// Cassettes committed outside the journey corpus and the example workflows, listed by
/// path so that neither a schema change nor a rename can take one out of the gate. The
/// verdict sidecars and every other fixture beside them are not cassettes.
const FIXTURE_CASSETTES: [&str; 5] = [
    "xtask/tests/fixtures/eval-report/distill-corpus-v0.live.json",
    "xtask/tests/fixtures/eval-report/halt-corpus-v0.3.live.json",
    "spirits/butler/tests/fixtures/halt-corpus-v0.3.drift-blind.json",
    "spirits/butler/tests/fixtures/halt-corpus-v0.3.precision-planted.json",
    "spirits/orchestrator/tests/fixtures/halt-corpus-v0.1.miss-twin.json",
];

/// Every committed cassette: the journey corpus, the example workflows' tapes and the
/// evaluation fixtures.
fn committed_cassette_files() -> Vec<PathBuf> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files: Vec<PathBuf> = cassette_paths(&manifest.join("cassettes"))
        .into_iter()
        .filter(|path| !path.to_string_lossy().ends_with(".verdicts.json"))
        .collect();
    let workflows = manifest.join("../../examples/workflows");
    for entry in std::fs::read_dir(&workflows).expect("read example workflows") {
        let path = entry.expect("read workflow entry").path();
        if path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with(".cassette.json"))
        {
            files.push(path);
        }
    }
    for fixture in FIXTURE_CASSETTES {
        let path = manifest.join("../..").join(fixture);
        assert!(path.is_file(), "committed cassette {fixture} is missing");
        files.push(path);
    }
    files.sort();
    files
}

/// Each file is v1 and the reader labels all of its entries `seed` (provenance `seed`) or
/// `unrecorded-v1`; a file that is not v1, or that reads otherwise, is named in the error.
fn check_v1_and_labeled(files: &[PathBuf]) -> Result<(), String> {
    for path in files {
        let shown = path.display();
        let cassette: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).map_err(|e| format!("{shown}: {e}"))?)
                .map_err(|e| format!("{shown}: {e}"))?;
        if cassette["schema_version"] != SCHEMA_V1 {
            return Err(format!("{shown} is not a v1 cassette"));
        }
        let entries = cassette["entries"].as_array().map_or(0, Vec::len);
        let coverage = maos_bin::cassette_replay::CassetteReplayPort::from_file(path, false)
            .map_err(|e| format!("{shown}: {e}"))?
            .plan_coverage();
        let expected = if cassette["provenance"] == "seed" {
            (0, 0, entries)
        } else {
            (0, entries, 0)
        };
        if (coverage.recorded, coverage.unrecorded_v1, coverage.seed) != expected {
            return Err(format!(
                "{shown} is labeled recorded={} unrecorded-v1={} seed={}, expected {expected:?}",
                coverage.recorded, coverage.unrecorded_v1, coverage.seed
            ));
        }
    }
    Ok(())
}

#[test]
fn committed_cassettes_stay_v1_and_labeled() {
    let files = committed_cassette_files();
    assert!(
        files.len() >= 23,
        "committed cassette denominator unexpectedly shrank: {}",
        files.len()
    );
    validate_corpus(&files).unwrap();
    check_v1_and_labeled(&files).unwrap();
}

#[test]
fn committed_cassettes_stay_v1_and_labeled_names_the_file_it_refuses() {
    let directory = tempfile::tempdir().unwrap();
    let write = |name: &str, cassette: serde_json::Value| {
        let path = directory.path().join(name);
        std::fs::write(&path, serde_json::to_vec(&cassette).unwrap()).unwrap();
        path
    };
    let v1_entry = serde_json::json!({
        "sequence": 0,
        "prompt_sha256": "ab".repeat(32),
        "prompt_len": 1,
        "response": {"text": "t"},
    });
    let seed = write(
        "seed.json",
        serde_json::json!({"schema_version": SCHEMA_V1, "provenance": "seed", "entries": [v1_entry]}),
    );
    let live = write(
        "live.json",
        serde_json::json!({"schema_version": SCHEMA_V1, "provenance": "live-record", "entries": [v1_entry]}),
    );
    check_v1_and_labeled(&[seed.clone(), live.clone()]).unwrap();
    let mut rewritten = v2_entry();
    rewritten["prompt_sha256"] = "ab".repeat(32).into();
    rewritten["prompt_len"] = 1.into();
    rewritten["response"] = serde_json::json!({"text": "t"});
    let v2 = write(
        "rewritten.json",
        serde_json::json!({"schema_version": SCHEMA_V2, "provenance": "live-record", "entries": [rewritten]}),
    );
    let error = check_v1_and_labeled(&[seed, live, v2]).unwrap_err();
    assert!(
        error.contains("rewritten.json is not a v1 cassette"),
        "{error}"
    );
}
