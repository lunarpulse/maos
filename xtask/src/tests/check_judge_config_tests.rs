use super::*;
use std::path::PathBuf;

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("maos-cj-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn cleanup(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn empty_judge_config_passes() {
    let dir = tmp_dir("empty");
    let config = dir.join("judge-config.toml");
    fs::write(&config, "[judge]\n").unwrap();
    let identifiers = dir.join("identifiers.toml");
    fs::write(&identifiers, "direct_calls = []\n").unwrap();

    let report = check_judge_config(&config, &identifiers).unwrap();
    assert!(report.passed);
    assert_eq!(report.checked, 0);
    cleanup(&dir);
}

const HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// A `[judge.test]` row, `extra` appended as written.
fn row(determinism: &str, hash: &str, extra: &str) -> String {
    format!(
        "[judge.test]\nmodel = \"openai:gpt-4@2024-01-01\"\ndeterminism = \"{determinism}\"\n\
         {extra}retry_budget = 1\nprompt_version_hash = \"{hash}\"\nadded_in_story = \"0.3\"\n"
    )
}

fn check(name: &str, config: &str) -> Report {
    let dir = tmp_dir(name);
    let config_path = dir.join("judge-config.toml");
    fs::write(&config_path, config).unwrap();
    let identifiers = dir.join("identifiers.toml");
    fs::write(&identifiers, "direct_calls = []\n").unwrap();
    let report = check_judge_config(&config_path, &identifiers).unwrap();
    cleanup(&dir);
    report
}

#[test]
fn prefer_greedy_row_passes() {
    let report = check("greedy", &row("prefer-greedy", HASH, ""));
    assert!(report.passed, "{:?}", report.violations);
    assert_eq!(report.checked, 1);
}

#[test]
fn non_prefer_greedy_determinism_fails() {
    let report = check("determinism", &row("sampled", HASH, ""));
    assert!(!report.passed);
    let kinds: Vec<&str> = report.violations.iter().map(|v| v.kind.as_str()).collect();
    assert_eq!(kinds, ["determinism"]);
    let text = report.violations[0].to_string();
    assert!(!text.contains("sampled"), "{text}");
}

#[test]
fn a_sampling_key_is_an_unapplied_setting_named_and_never_echoed() {
    for (key, line, value) in [
        ("temperature", "temperature = 0.31337\n", "0.31337"),
        ("top_p", "top_p = 0.41414\n", "0.41414"),
        ("seed", "seed = 424242\n", "424242"),
    ] {
        let report = check(key, &row("prefer-greedy", HASH, line));
        assert!(!report.passed, "{key}");
        assert_eq!(report.violations.len(), 1, "{key}: {:?}", report.violations);
        let violation = &report.violations[0];
        assert_eq!(violation.kind, "unapplied_setting", "{key}");
        let text = violation.to_string();
        assert!(text.contains(&format!("`{key}`")), "{key}: {text}");
        assert!(text.contains("never applied"), "{key}: {text}");
        assert!(!text.contains(value), "{key}: {text}");
    }
}

#[test]
fn bad_prompt_hash_format_fails() {
    let report = check("hash", &row("prefer-greedy", "short", ""));
    assert!(!report.passed);
    let kinds: Vec<&str> = report.violations.iter().map(|v| v.kind.as_str()).collect();
    assert_eq!(kinds, ["prompt_version_hash"]);
}

#[test]
fn direct_call_identifier_in_test_code_fails() {
    let dir = tmp_dir("call");
    let config = dir.join("judge-config.toml");
    fs::write(&config, "[judge]\n").unwrap();
    let identifiers = dir.join("identifiers.toml");
    fs::write(&identifiers, r#"direct_calls = ["anthropic_messages"]"#).unwrap();

    let test_dir = dir.join("tests");
    fs::create_dir_all(&test_dir).unwrap();
    fs::write(
        test_dir.join("foo.rs"),
        r#"fn test() { anthropic_messages(); }"#,
    )
    .unwrap();

    let orig = std::env::current_dir().unwrap();
    std::env::set_current_dir(&dir).unwrap();
    let report = check_judge_config(&config, &identifiers).unwrap();
    std::env::set_current_dir(&orig).unwrap();

    assert!(!report.passed);
    assert!(report.violations.iter().any(|v| v.kind == "direct_call"));
    cleanup(&dir);
}

#[test]
fn json_round_trip() {
    let report = Report {
        passed: false,
        violations: vec![Violation {
            kind: "determinism".into(),
            judge: "test".into(),
            detail: "not prefer-greedy".into(),
            file: None,
            line: None,
        }],
        checked: 1,
    };
    let json = serde_json::to_string(&report).unwrap();
    let parsed: Report = serde_json::from_str(&json).unwrap();
    assert!(!parsed.passed);
    assert_eq!(parsed.violations.len(), 1);
}
