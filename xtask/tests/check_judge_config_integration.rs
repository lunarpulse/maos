use std::process::Command;

fn xtask() -> Command {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
}

#[test]
fn violation_judge_config_fails() {
    let output = xtask()
        .args([
            "check-judge-config",
            "--config",
            "xtask/tests/fixtures/violation-judge-config/judge-config.toml",
            "--identifiers",
            "xtask/judge-direct-call-identifiers.toml",
        ])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
        .output()
        .expect("xtask should run");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "expected failure, got success. stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("NFR-Test-1 violation: judge"),
        "expected 'NFR-Test-1 violation: judge' in stderr, got:\n{stderr}"
    );
    assert!(
        stderr.contains("has a determinism other than \"prefer-greedy\""),
        "expected the determinism violation in stderr, got:\n{stderr}"
    );
}

#[test]
fn clean_judge_config_passes() {
    let output = xtask()
        .args([
            "check-judge-config",
            "--config",
            "xtask/tests/fixtures/clean-judge-config/judge-config.toml",
            "--identifiers",
            "xtask/judge-direct-call-identifiers.toml",
        ])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
        .output()
        .expect("xtask should run");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "expected success, got failure. stderr:\n{stderr}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("PASSED"),
        "expected PASSED in stdout, got:\n{stdout}"
    );
}

#[test]
fn real_judge_config_passes() {
    let output = xtask()
        .args(["check-judge-config", "--json"])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
        .output()
        .expect("xtask should run");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr:\n{stderr}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["passed"], true, "{report}");
    assert!(report["checked"].as_u64().unwrap() >= 1, "{report}");
}

/// The violation kinds the gate reports for `config`, run from the repo root.
fn violation_kinds(config: &std::path::Path) -> Vec<(String, String)> {
    let output = xtask()
        .args(["check-judge-config", "--json", "--config"])
        .arg(config)
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
        .output()
        .expect("xtask should run");
    assert!(!output.status.success(), "a refused config exits non-zero");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    report["violations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            (
                v["kind"].as_str().unwrap().to_owned(),
                v["detail"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn an_otherwise_valid_real_config_is_refused_for_exactly_the_guard_it_breaks() {
    let clean = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tests/judge-config.toml"
    ))
    .unwrap();
    let dir = std::env::temp_dir().join(format!("maos-judge-real-copy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, from, to, want) in [
        (
            "top-p",
            "\ndeterminism = \"prefer-greedy\"\n",
            "\ndeterminism = \"prefer-greedy\"\ntop_p = 1.0\n",
            ("unapplied_setting", "top_p"),
        ),
        (
            "determinism",
            "\ndeterminism = \"prefer-greedy\"",
            "\ndeterminism = \"greedy\"",
            ("determinism", "not prefer-greedy"),
        ),
    ] {
        let copy = clean.replacen(from, to, 1);
        assert_ne!(
            copy, clean,
            "{name}: the copy differs from the clean config"
        );
        let path = dir.join(format!("{name}.toml"));
        std::fs::write(&path, copy).unwrap();
        assert_eq!(
            violation_kinds(&path),
            vec![(want.0.to_owned(), want.1.to_owned())],
            "{name}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn violation_judge_direct_call_fails() {
    // Create a temp directory with a tests/ subdirectory so the AST scan
    // picks up the fixture file.
    let tmp = std::env::temp_dir().join(format!("maos-judge-direct-call-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::create_dir_all(tmp.join("tests")).unwrap();
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/violation-judge-direct-call/some_test.rs"
        ),
        tmp.join("tests/some_test.rs"),
    )
    .unwrap();

    let output = xtask()
        .args([
            "check-judge-config",
            "--config",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/clean-judge-config/judge-config.toml"
            ),
            "--identifiers",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/judge-direct-call-identifiers.toml"
            ),
        ])
        .current_dir(&tmp)
        .output()
        .expect("xtask should run");

    let _ = std::fs::remove_dir_all(&tmp);

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "expected failure, got success. stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("NFR-Test-1 violation: direct judge-LLM call"),
        "expected direct judge-LLM call violation in stderr, got:\n{stderr}"
    );
}

#[test]
fn clean_judge_direct_call_passes() {
    let tmp = std::env::temp_dir().join(format!(
        "maos-judge-direct-call-clean-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::create_dir_all(tmp.join("tests")).unwrap();
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/clean-judge-direct-call/some_test.rs"
        ),
        tmp.join("tests/some_test.rs"),
    )
    .unwrap();

    let output = xtask()
        .args([
            "check-judge-config",
            "--config",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/clean-judge-config/judge-config.toml"
            ),
            "--identifiers",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/judge-direct-call-identifiers.toml"
            ),
        ])
        .current_dir(&tmp)
        .output()
        .expect("xtask should run");

    let _ = std::fs::remove_dir_all(&tmp);

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "expected success, got failure. stderr:\n{stderr}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("PASSED"),
        "expected PASSED in stdout, got:\n{stdout}"
    );
}
