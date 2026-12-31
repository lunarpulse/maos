//! ADR-091 — the two tiers of `discipline.yml`: a pull request runs the jobs `merge-ready` needs, a push to
//! `main` runs every job. Parses the real workflow and executes the real verdict script.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use serde_json::json;
use serde_yaml::Value;

const RELEASE_TIER: &str = "${{ github.event_name != 'pull_request' }}";
/// The release tier for a job that also judges a red suite.
const RELEASE_TIER_AFTER_RED: &str = "${{ !cancelled() && github.event_name != 'pull_request' }}";
const FAN_INS: [&str; 4] = [
    "merge-ready",
    "v1-0-ship-gate",
    "aggregate",
    "release-ready",
];
/// Runs on a pull request although it needs release-tier jobs: it is `!cancelled()`, so skipped needs do not skip it.
const RUNS_WITHOUT_ITS_NEEDS: &str = "check-ship-gate-completeness";

/// The test binaries of the jobs ADR-091 retired. `workspace-test-suite` is what runs them now.
const REHOMED: [&str; 11] = [
    "crates/maos-kernel-core/tests/intent_lineage_corpus_v0.rs",
    "crates/maos-a2a/tests/cross_host_consent_v1.rs",
    "crates/maos-a2a/tests/restart_invalidates_pin_nfr_rel_6.rs",
    "crates/maos-a2a/tests/cert_rotation_chaos_3_host.rs",
    "crates/maos-eval/tests/intent_lineage_corpus_load.rs",
    "crates/maos-eval/tests/onb_1_self_trial.rs",
    "crates/maos-providers/tests/rate_limit_isolation_nfr_scale_4.rs",
    "crates/maos-spirit-abi/tests/manifest_n_minus_1_test.rs",
    "crates/maos-manifest/tests/manifest_n_minus_1_compat.rs",
    "crates/maos-registry/tests/fr59_yank_propagation_within_5min_test.rs",
    "xtask/src/tests/check_multi_provider_drift_tests.rs",
];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn workflow(file: &str) -> Value {
    let text = fs::read_to_string(root().join(".github/workflows").join(file)).unwrap();
    serde_yaml::from_str(&text).unwrap()
}

fn jobs() -> Value {
    workflow("discipline.yml")["jobs"].clone()
}

fn needs(job: &Value) -> BTreeSet<String> {
    match &job["needs"] {
        Value::String(one) => BTreeSet::from([one.clone()]),
        Value::Sequence(many) => many
            .iter()
            .map(|need| need.as_str().unwrap().to_owned())
            .collect(),
        _ => BTreeSet::new(),
    }
}

#[test]
fn every_job_is_in_exactly_one_tier() {
    let jobs = jobs();
    let merge = needs(&jobs["merge-ready"]);
    for (name, job) in jobs.as_mapping().unwrap() {
        let name = name.as_str().unwrap();
        if FAN_INS.contains(&name) {
            continue;
        }
        // `macos-check` carries the condition of the scope job it needs, and is skipped with it.
        let tier = if name == "macos-check" {
            &jobs["macos-scope"]
        } else {
            job
        };
        let release_only = matches!(
            tier["if"].as_str(),
            Some(RELEASE_TIER | RELEASE_TIER_AFTER_RED)
        );
        assert_ne!(
            merge.contains(name),
            release_only,
            "{name}: list it in merge-ready.needs, or give it `if: {RELEASE_TIER}`"
        );
    }
}

/// A merge-tier job that needs a release-tier job is skipped on every pull request, so the pull request could never
/// be green. One that needs a merge-tier job is fine.
#[test]
fn no_merge_tier_job_waits_for_a_job_a_pull_request_skips() {
    let jobs = jobs();
    let merge = needs(&jobs["merge-ready"]);
    for name in &merge {
        if name == RUNS_WITHOUT_ITS_NEEDS {
            assert_eq!(
                jobs[name.as_str()]["if"].as_str(),
                Some("${{ !cancelled() }}")
            );
            continue;
        }
        for need in needs(&jobs[name.as_str()]) {
            assert!(
                merge.contains(&need),
                "{name} needs {need}, which a pull request skips"
            );
        }
    }
}

/// On a pull request `merge-ready` judges the time budget itself, with the inputs and the command of the
/// `check-test-budget` job that `main` runs. It must do so after the verdict on its needs: a cancelled run would
/// otherwise build while the next one waits.
#[test]
fn a_pull_request_judges_the_time_budget_as_main_does() {
    let jobs = jobs();
    let merge = &jobs["merge-ready"];
    assert!(needs(merge).contains("workspace-test-suite"));
    assert!(!needs(merge).contains("check-test-budget"));
    assert!(merge["continue-on-error"].is_null());

    let mut steps = merge["steps"].as_sequence().unwrap().clone();
    let verdict = steps.remove(0);
    assert!(verdict["env"]["NEEDS_JSON"].is_string());
    assert!(verdict["if"].is_null() && verdict["continue-on-error"].is_null());
    for step in &mut steps {
        assert_eq!(
            step.as_mapping_mut().unwrap().remove("if"),
            Some(Value::from("${{ github.event_name == 'pull_request' }}"))
        );
    }

    let mut main = jobs["check-test-budget"]["steps"]
        .as_sequence()
        .unwrap()
        .clone();
    // `workspace-test-suite` runs the vectors on a pull request.
    let vectors = main.pop().unwrap();
    assert!(vectors["run"]
        .as_str()
        .unwrap()
        .contains("check_test_budget_proven_red"));
    assert_eq!(steps, main);
}

#[test]
fn main_judges_everything_a_pull_request_does() {
    let jobs = jobs();
    let mut main = needs(&jobs["aggregate"]);
    main.extend(needs(&jobs["v1-0-ship-gate"]));
    let missing: Vec<_> = needs(&jobs["merge-ready"])
        .difference(&main)
        .cloned()
        .collect();
    assert!(
        missing.is_empty(),
        "in merge-ready but not reached by aggregate: {missing:?}"
    );
}

/// Run the real verdict script; every job is `success` but the overrides.
fn judge(overrides: &[(&str, serde_json::Value)]) -> (bool, String) {
    let jobs = jobs();
    let mut context = serde_json::Map::new();
    for name in needs(&jobs["merge-ready"]) {
        context.insert(name, json!({"result": "success", "outputs": {}}));
    }
    for (name, value) in overrides {
        assert!(
            context.insert((*name).into(), value.clone()).is_some(),
            "{name}"
        );
    }
    let script = jobs["merge-ready"]["steps"][0]["run"].as_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new("bash")
        .args(["-c", script])
        .env("NEEDS_JSON", serde_json::Value::Object(context).to_string())
        .env("GITHUB_STEP_SUMMARY", dir.path().join("summary"))
        .output()
        .expect("bash");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.success(), text)
}

#[test]
fn the_verdict_is_red_on_every_result_but_success() {
    let (green, text) = judge(&[]);
    assert!(green, "{text}");
    for result in ["failure", "cancelled", "skipped", "abandoned"] {
        let (green, text) = judge(&[("workspace-test-suite", json!({"result": result}))]);
        assert!(!green, "{result}: {text}");
        assert!(
            text.contains(&format!("workspace-test-suite={result}")),
            "{text}"
        );
    }
}

/// `discipline.yml` does not run for a pull request that changes only ticket documents, so `ticket-docs.yml` reports
/// `merge-ready` there. With different path lists a pull request could get no verdict at all.
#[test]
fn a_ticket_document_pull_request_gets_its_verdict_from_ticket_docs() {
    let docs = workflow("ticket-docs.yml");
    let paths = &docs["on"]["pull_request"]["paths"];
    assert!(paths.is_sequence());
    assert_eq!(
        *paths,
        workflow("discipline.yml")["on"]["pull_request"]["paths-ignore"]
    );
    let job = &docs["jobs"]["ticket-tree"];
    assert_eq!(
        job["name"].as_str(),
        Some("${{ needs.scope.outputs.docs_only == 'true' && 'merge-ready' || 'ticket-tree' }}")
    );
    assert_eq!(
        job["if"].as_str(),
        Some("${{ !cancelled() }}"),
        "a skipped required check counts as passed"
    );
}

/// Run the real scope script against a `gh` that answers with `changed`; `None` is a failing API call.
fn docs_only(changed: Option<&str>) -> Option<String> {
    use std::os::unix::fs::PermissionsExt;
    let docs = workflow("ticket-docs.yml");
    let script = docs["jobs"]["scope"]["steps"][0]["run"].as_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let gh = dir.path().join("gh");
    fs::write(
        &gh,
        "#!/bin/sh\n[ -n \"${CHANGED+x}\" ] || exit 1\nprintf '%s' \"$CHANGED\"\n",
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").unwrap()
    );
    let output = dir.path().join("output");
    let mut bash = Command::new("bash");
    bash.args(["-c", script])
        .env("PATH", path)
        .env("FILES_URL", "unused")
        .env("RUNNER_TEMP", dir.path())
        .env("GITHUB_OUTPUT", &output)
        .env_remove("CHANGED");
    if let Some(changed) = changed {
        bash.env("CHANGED", changed);
    }
    let ran = bash.output().expect("bash");
    ran.status
        .success()
        .then(|| fs::read_to_string(output).unwrap().trim().to_owned())
}

#[test]
fn only_a_diff_of_ticket_documents_alone_is_docs_only() {
    let yes = Some("docs_only=true".to_owned());
    let no = Some("docs_only=false".to_owned());
    let story = "_bmad-output/initiative-pch/epic-36/story-1.md\n";
    assert_eq!(docs_only(Some(story)), yes);
    assert_eq!(
        docs_only(Some(
            "_bmad-output/initiative-pch/README.md\n_bmad-output/initiative-pch/epic-36/tickets.toml\n"
        )),
        yes
    );
    for other in [
        "xtask/src/main.rs",
        "docs/adr/index.md",
        "_bmad-output/planning-artifacts/plan.md",
        "_bmad-output/initiative-pch/epic-36/run.sh",
        "_bmad-output/initiative-pch/epic-36/my-tickets.toml",
        "x/_bmad-output/initiative-pch/story.md",
    ] {
        assert_eq!(docs_only(Some(&format!("{story}{other}\n"))), no, "{other}");
    }
    assert_eq!(docs_only(Some("")), no, "no files listed");
    assert_eq!(docs_only(None), None, "a failed API call fails the job");
}

/// Shard 1 leaves out what shard 2 selects, by the same pattern. With two patterns a test could be in neither shard, and
/// nothing would be red.
#[test]
fn the_two_shards_of_the_workspace_suite_are_the_whole_suite() {
    let jobs = jobs();
    let job = &jobs["workspace-test-suite"];
    assert_eq!(
        job["strategy"]["matrix"]["shard"],
        serde_yaml::from_str::<Value>("[1, 2]").unwrap()
    );
    let step = job["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|step| step["env"]["SHARD_2_TESTS"].is_string())
        .unwrap();
    let run = step["run"].as_str().unwrap();
    // The selection of the real step, with the runner stubbed out.
    let select = run
        .lines()
        .take_while(|line| !line.contains("cargo nextest run"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(run.contains("cargo nextest run --workspace \"${select[@]}\" --locked"));
    let selected = |shard: &str| {
        let output = Command::new("bash")
            .args([
                "-c",
                &format!("{select}\nprintf '%s\\n' \"${{select[@]}}\""),
            ])
            .env("SHARD", shard)
            .env("SHARD_2_TESTS", "PATTERN")
            .output()
            .expect("bash");
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(selected("1"), "-E\nnot (kind(test) & binary(#PATTERN))\n");
    assert_eq!(selected("2"), "--test\nPATTERN\n");
}

/// The retired jobs named these binaries, so deleting one was a red job. The suite would not notice.
#[test]
fn the_tests_of_the_retired_jobs_still_run_in_the_workspace_suite() {
    for path in REHOMED {
        let source = fs::read_to_string(root().join(path))
            .unwrap_or_else(|error| panic!("{path}: {error}; ADR-091 relies on it"));
        assert!(source.contains("#[test]") || source.contains("#[tokio::test"));
        assert!(
            !source.contains("#[ignore"),
            "{path}: an ignored test does not run in workspace-test-suite; ADR-091 relies on it"
        );
    }
}
