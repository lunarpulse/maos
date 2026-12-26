//! Story 43.0 — the task crash evaluator against the frozen fixture `task-crash-v1`.
//!
//! No test needs a Host, a network or a paid call. Fixture faults are planted in a copy of the real
//! directory; result-file faults are planted in a conforming result built from the real fixture.
//! The last group plants wrong evaluators (count-based, acknowledged-based, vocabulary-blind) and shows
//! each passes a result the real evaluator rejects, so the cases discriminate.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use maos_eval::task_crash::evaluate::{
    evaluate, expected_trigger, hooks_declared_in, Mode, Options, Report, NOT_REACHABLE_TEXT,
};
use maos_eval::task_crash::{Fixture, Results};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/task-crash-v1")
}

fn load() -> Fixture {
    Fixture::load(&fixture_dir()).expect("the frozen fixture loads")
}

// ---- planting faults in a copy of the fixture ----

fn files_under(dir: &Path, base: &Path, out: &mut Vec<String>) {
    for item in fs::read_dir(dir).unwrap() {
        let item = item.unwrap();
        let path = item.path();
        if item.file_type().unwrap().is_dir() {
            files_under(&path, base, out);
        } else {
            out.push(
                path.strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
}

fn copy_fixture() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let mut names = Vec::new();
    files_under(&fixture_dir(), &fixture_dir(), &mut names);
    for name in names {
        let to = tmp.path().join(&name);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(fixture_dir().join(&name), to).unwrap();
    }
    tmp
}

/// Recompute `manifest.json` from the files on disk, so a test can plant a semantic fault without also
/// tripping the digest check.
fn reseal(dir: &Path) {
    let path = dir.join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut names = Vec::new();
    files_under(dir, dir, &mut names);
    names.retain(|n| n != "manifest.json");
    names.sort();
    let files: Vec<Value> = names
        .iter()
        .map(|n| {
            let bytes = fs::read(dir.join(n)).unwrap();
            json!({"path": n, "sha256": format!("{:x}", Sha256::digest(&bytes)), "bytes": bytes.len()})
        })
        .collect();
    manifest["files"] = Value::Array(files);
    fs::write(path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
}

fn edit_json(dir: &Path, file: &str, change: impl FnOnce(&mut Value)) {
    let path = dir.join(file);
    let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut value);
    fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    reseal(dir);
}

fn entry_mut<'a>(cases: &'a mut Value, id: &str) -> &'a mut Value {
    cases["entries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|e| e["id"] == id)
        .unwrap_or_else(|| panic!("no entry {id}"))
}

// ---- fixture ----

#[test]
fn the_frozen_fixture_loads_and_every_declared_point_has_a_case() {
    let fx = load();
    assert!(!fx.cases.entries.is_empty());
    for point in &fx.boundaries.points {
        assert!(
            fx.cases.entries.iter().any(|e| e.point == point.point),
            "{} has no case",
            point.point
        );
    }
}

#[test]
fn a_one_byte_edit_is_caught_and_named() {
    let tmp = copy_fixture();
    let readme = tmp.path().join("README.md");
    let mut bytes = fs::read(&readme).unwrap();
    bytes.push(b' ');
    fs::write(&readme, bytes).unwrap();
    let err = Fixture::load(tmp.path()).unwrap_err();
    assert!(err.has("file-changed"), "{err}");
    assert!(err.to_string().contains("README.md"), "{err}");
}

#[test]
fn an_unlisted_file_and_a_missing_file_are_caught() {
    let tmp = copy_fixture();
    fs::write(tmp.path().join("extra.json"), "{}").unwrap();
    let err = Fixture::load(tmp.path()).unwrap_err();
    assert!(err.has("file-unlisted"), "{err}");

    let tmp = copy_fixture();
    fs::remove_file(tmp.path().join("bands.json")).unwrap();
    let err = Fixture::load(tmp.path()).unwrap_err();
    assert!(err.has("file-missing"), "{err}");
}

#[test]
fn an_empty_case_list_is_rejected_even_when_the_manifest_matches() {
    let tmp = copy_fixture();
    edit_json(tmp.path(), "cases.json", |v| v["entries"] = json!([]));
    let err = Fixture::load(tmp.path()).unwrap_err();
    assert!(err.has("cases-empty"), "{err}");
}

#[test]
fn a_declared_point_with_no_case_is_rejected() {
    let tmp = copy_fixture();
    edit_json(tmp.path(), "crash-boundary-manifest.json", |v| {
        v["points"].as_array_mut().unwrap().push(
            json!({"point": "planted.point.with_no_case", "kind": "kill", "hook_story": "43.2", "needs_source_hook": true, "fires_on": "planted"}),
        );
    });
    let err = Fixture::load(tmp.path()).unwrap_err();
    assert!(err.has("point-without-case"), "{err}");
}

#[test]
fn a_case_on_an_undeclared_point_is_rejected() {
    let tmp = copy_fixture();
    edit_json(tmp.path(), "cases.json", |v| {
        entry_mut(v, "K01")["point"] = json!("planted.undeclared.point");
    });
    let err = Fixture::load(tmp.path()).unwrap_err();
    assert!(err.has("point-undeclared"), "{err}");
}

#[test]
fn a_retry_case_under_a_recorded_od_1_a_contradicts_the_ruling() {
    let tmp = copy_fixture();
    edit_json(tmp.path(), "cases.json", |v| {
        v["rulings"]["OD-1"] = json!("A")
    });
    let err = Fixture::load(tmp.path()).unwrap_err();
    assert!(err.has("ruling-contradicted"), "{err}");
    assert!(err.to_string().contains("retry"), "{err}");
}

#[test]
fn unsupported_rulings_are_refused_not_guessed() {
    for (key, value) in [("OD-1", "C"), ("OD-2", "A"), ("OD-3", "B")] {
        let tmp = copy_fixture();
        edit_json(tmp.path(), "cases.json", |v| {
            v["rulings"][key] = json!(value)
        });
        let err = Fixture::load(tmp.path()).unwrap_err();
        assert!(err.has("ruling-unsupported"), "{key} {value}: {err}");
    }
}

#[test]
fn a_delivery_bound_above_one_for_an_unlisted_class_contradicts_od_2_b() {
    let tmp = copy_fixture();
    edit_json(tmp.path(), "cases.json", |v| {
        entry_mut(v, "K10")["tasks"][0]["deliveries"] = json!(2);
        entry_mut(v, "K10")["tasks"][0]["attempts"] = json!(2);
    });
    let err = Fixture::load(tmp.path()).unwrap_err();
    assert!(err.has("ruling-contradicted"), "{err}");
}

#[test]
fn a_permitted_outcome_outside_the_vocabulary_is_rejected() {
    let tmp = copy_fixture();
    edit_json(tmp.path(), "cases.json", |v| {
        entry_mut(v, "K10")["tasks"][0]["permitted"] = json!(["interrupted"]);
    });
    let err = Fixture::load(tmp.path()).unwrap_err();
    assert!(err.has("outcome-unknown"), "{err}");
}

#[test]
fn a_story_outside_the_ruled_slicing_is_rejected() {
    let tmp = copy_fixture();
    edit_json(tmp.path(), "cases.json", |v| {
        entry_mut(v, "K03")["story"] = json!("43.16")
    });
    let err = Fixture::load(tmp.path()).unwrap_err();
    assert!(err.has("story-unknown"), "{err}");
}

#[test]
fn a_setup_point_must_be_a_declared_kill_point() {
    let tmp = copy_fixture();
    edit_json(tmp.path(), "cases.json", |v| {
        entry_mut(v, "K35")["setup"]["point"] = json!("planted.undeclared")
    });
    assert!(Fixture::load(tmp.path())
        .unwrap_err()
        .has("point-undeclared"));
    let tmp = copy_fixture();
    edit_json(tmp.path(), "cases.json", |v| {
        entry_mut(v, "K35")["setup"]["point"] = json!("boot.no_runner")
    });
    assert!(Fixture::load(tmp.path()).unwrap_err().has("setup-not-kill"));
}

#[test]
fn a_case_cannot_precede_the_story_that_writes_its_hook() {
    let tmp = copy_fixture();
    // K03's point is hooked by 43.3.
    edit_json(tmp.path(), "cases.json", |v| {
        entry_mut(v, "K03")["story"] = json!("43.2")
    });
    assert!(Fixture::load(tmp.path())
        .unwrap_err()
        .has("story-before-hook"));
}

#[test]
fn an_attempt_delivered_once_per_delivery_is_an_invariant_of_the_set() {
    let tmp = copy_fixture();
    edit_json(tmp.path(), "cases.json", |v| {
        entry_mut(v, "K09")["tasks"][0]["attempts"] = json!(2)
    });
    assert!(Fixture::load(tmp.path())
        .unwrap_err()
        .has("ruling-contradicted"));
}

// ---- results ----

fn id_of(entry_id: &str, label: &str) -> String {
    format!("ID-{}-{label}", entry_id.replace('/', "_"))
}

/// A result that satisfies the fixture exactly. `baseline` runs only the cases the fixture says run today.
fn conforming(fx: &Fixture, baseline: bool) -> Value {
    let mut cases = Vec::new();
    for e in &fx.cases.entries {
        if baseline && !e.today.runs {
            cases.push(json!({"id": e.id, "status": "not_reachable"}));
            continue;
        }
        let mut ledger = Vec::new();
        let mut tasks = Vec::new();
        for t in &e.tasks {
            let id = id_of(&e.id, &t.label);
            ledger.push(json!({"id": id, "label": t.label}));
            let mut deliveries = serde_json::Map::new();
            // A legacy import's one delivery was made by the previous binary and is read from the seeded log.
            let legacy = if e.point == "migrate.mid_import" {
                t.deliveries
            } else {
                0
            };
            for attempt in 1..=(t.deliveries - legacy) {
                deliveries.insert(format!("attempt-{attempt}"), json!(1));
            }
            tasks.push(json!({
                "id": id,
                "acknowledged": !matches!(t.ack, maos_eval::task_crash::fixture::Ack::Never),
                "outcomes": [t.permitted[0]],
                "last_state": "terminal",
                "deliveries": deliveries,
                "legacy_deliveries": legacy,
                "effect_observations": if e.effect_receiver { json!(1) } else { Value::Null },
            }));
        }
        cases.push(json!({
            "id": e.id,
            "status": "reached",
            "trigger": if baseline {
                json!(e.today.trigger.map(|t| t.as_str()))
            } else {
                json!(expected_trigger(fx, e))
            },
            "ledger_at_kill": ledger,
            "ledger": ledger,
            "evidence": [{"name": "evidence.txt", "sha256": evidence_sha()}],
            "tasks": tasks,
            "observed": e.observations,
        }));
    }
    json!({
        "schema": "maos.task-crash.result.v1",
        "revision": fx.revision,
        "host": {"commit": "test", "build": "crash-points", "ledger_source": "task_store_ledger", "delivery_count_source": "runner"},
        "cases": cases,
    })
}

fn case_mut<'a>(results: &'a mut Value, id: &str) -> &'a mut Value {
    results["cases"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("no result for {id}"))
}

fn parse(value: &Value) -> Results {
    Results::parse(&serde_json::to_vec(value).unwrap()).expect("a well-formed result file")
}

fn baseline() -> Options {
    Options {
        mode: Mode::Baseline,
        expect_tree_sha256: None,
        hooks_declared: None,
        evidence_dir: None,
        only: None,
    }
}

fn evidence_sha() -> String {
    format!("{:x}", Sha256::digest(b"evidence"))
}

/// A directory holding the one evidence file every conforming case names.
fn evidence_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("task-crash-evidence-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("evidence.txt"), b"evidence").unwrap();
        dir
    })
    .clone()
}

/// A source tree that declares every point of the fixture, the way a built hook would.
fn source_root_declaring(points: &[&str]) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("crates/fake/src");
    fs::create_dir_all(&src).unwrap();
    let list: Vec<String> = points.iter().map(|p| format!("\"{p}\"")).collect();
    fs::write(
        src.join("hooks.rs"),
        format!(
            "#[cfg(feature = \"crash-points\")]\npub const POINTS: &[&str] = &[{}];\n",
            list.join(", ")
        ),
    )
    .unwrap();
    tmp
}

fn grade_with(fx: &Fixture, declared: BTreeSet<String>) -> Options {
    Options {
        mode: Mode::Grade,
        expect_tree_sha256: Some(fx.tree_sha256.clone()),
        hooks_declared: Some(declared),
        evidence_dir: Some(evidence_dir()),
        only: None,
    }
}

fn all_points(fx: &Fixture) -> BTreeSet<String> {
    fx.boundaries
        .points
        .iter()
        .map(|p| p.point.clone())
        .collect()
}

fn grade(fx: &Fixture, results: &Value) -> Report {
    evaluate(fx, &parse(results), &grade_with(fx, all_points(fx)))
}

fn record(fx: &Fixture, results: &Value) -> Report {
    evaluate(fx, &parse(results), &baseline())
}

#[test]
fn a_conforming_graded_run_passes_and_reports_the_denominator_beside_the_acknowledged() {
    let fx = load();
    let report = grade(&fx, &conforming(&fx, false));
    assert!(
        report.ok(),
        "{:#?}",
        report.all_findings().collect::<Vec<_>>()
    );
    assert_eq!(report.verdict, "pass");
    assert!(report.cases.iter().all(|c| c.status == "passed"));
    // K04 commits a task no caller saw acknowledged: it is in the denominator and not in the acknowledged set.
    let lost = id_of("K04", "t1");
    assert!(report.denominator.committed.contains(&lost));
    assert!(report
        .denominator
        .committed_not_acknowledged
        .contains(&lost));
    assert!(!report.denominator.acknowledged.contains(&lost));
    assert_eq!(report.bands["passable"], "met");
    assert!(report.bands["excellent"].starts_with("not_graded_here"));
}

#[test]
fn a_baseline_that_matches_every_expectation_still_cannot_pass() {
    let fx = load();
    let report = record(&fx, &conforming(&fx, true));
    assert!(
        report.ok(),
        "{:#?}",
        report
            .all_findings()
            .filter(|f| f.fatal)
            .collect::<Vec<_>>()
    );
    assert_eq!(report.verdict, "baseline_recorded");
    for case in &report.cases {
        assert!(
            !case.status.contains("pass"),
            "{}: {}",
            case.id,
            case.status
        );
    }
    assert!(report.bands.values().all(|b| b == "not_graded"));
    assert!(!serde_json::to_string(&report).unwrap().contains("\"pass\""));
}

#[test]
fn a_point_without_a_hook_is_reported_not_reachable_and_never_passed() {
    let fx = load();
    let report = record(&fx, &conforming(&fx, true));
    let k10 = report.case("K10").unwrap();
    assert_eq!(k10.status, NOT_REACHABLE_TEXT);
    assert!(report
        .boundaries_not_reachable
        .contains(&"dispatch.after_marker".to_owned()));
    // The same result graded as a release is a failure: a graded run reaches every declared point.
    let graded = grade(&fx, &conforming(&fx, true));
    assert!(!graded.ok());
    assert!(graded.has("not-reachable"));
}

#[test]
fn a_missing_case_fails_every_mode() {
    let fx = load();
    let mut results = conforming(&fx, true);
    results["cases"]
        .as_array_mut()
        .unwrap()
        .retain(|c| c["id"] != "K07");
    let report = record(&fx, &results);
    assert!(report.has("case-missing"));
    assert!(!report.ok());
    assert_eq!(report.verdict, "invalid_baseline");

    let mut results = conforming(&fx, false);
    results["cases"]
        .as_array_mut()
        .unwrap()
        .retain(|c| c["id"] != "K03");
    assert!(!grade(&fx, &results).ok());
}

#[test]
fn zero_cases_fail_every_mode() {
    let fx = load();
    let mut results = conforming(&fx, false);
    results["cases"] = json!([]);
    assert!(record(&fx, &results).has("results-empty"));
    assert!(!record(&fx, &results).ok());
    assert!(!grade(&fx, &results).ok());
}

#[test]
fn an_extra_committed_id_fails_a_graded_run_and_is_recorded_by_a_baseline() {
    let fx = load();
    let plant = |results: &mut Value, id: &str| {
        let case = case_mut(results, id);
        case["ledger"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "ID-extra", "label": "zz"}));
        case["tasks"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "ID-extra", "acknowledged": true, "outcomes": ["completed"]}));
    };
    let mut results = conforming(&fx, false);
    plant(&mut results, "K03");
    let graded = grade(&fx, &results);
    assert!(graded.has("ledger-label-undeclared"));
    assert!(!graded.ok());

    let mut results = conforming(&fx, true);
    plant(&mut results, "K07");
    let recorded = record(&fx, &results);
    assert!(recorded.has("ledger-label-undeclared"));
    assert!(
        recorded.ok(),
        "a baseline records a second task, it does not refuse to record"
    );
    assert_eq!(
        recorded.case("K07").unwrap().status,
        "differs_from_frozen_expectation"
    );
}

#[test]
fn an_id_with_an_outcome_that_the_ledger_never_held_fails_every_mode() {
    let fx = load();
    let mut results = conforming(&fx, true);
    case_mut(&mut results, "K07")["tasks"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "ID-ghost", "acknowledged": false, "outcomes": ["completed"]}));
    let report = record(&fx, &results);
    assert!(report.has("id-outside-ledger"));
    assert!(!report.ok());
    assert_eq!(report.case("K07").unwrap().status, "invalid_result");
}

#[test]
fn an_unknown_outcome_fails_a_graded_run_and_is_listed_by_a_baseline() {
    let fx = load();
    for code in ["interrupted", "failed:made_up_reason", "queued"] {
        let mut results = conforming(&fx, false);
        case_mut(&mut results, "K10")["tasks"][0]["outcomes"] = json!([code]);
        let graded = grade(&fx, &results);
        assert!(graded.has("unknown-outcome"), "{code}");
        assert!(!graded.ok(), "{code}");

        let mut results = conforming(&fx, true);
        case_mut(&mut results, "K11/installed_unknown")["tasks"][0]["outcomes"] = json!([code]);
        let recorded = record(&fx, &results);
        assert!(
            recorded.ok(),
            "{code}: a baseline records today's `interrupted`"
        );
        assert_eq!(recorded.unknown_outcomes.len(), 1, "{code}");
    }
}

#[test]
fn a_case_whose_point_never_came_fails_a_graded_run() {
    let fx = load();
    let mut results = conforming(&fx, false);
    let case = case_mut(&mut results, "K15/completed");
    *case = json!({"id": "K15/completed", "status": "not_reached"});
    let graded = grade(&fx, &results);
    assert!(graded.has("not-reached"));
    assert!(!graded.ok());
    assert_eq!(graded.case("K15/completed").unwrap().status, "not reached");
}

#[test]
fn a_committed_task_nobody_saw_acknowledged_and_with_no_outcome_fails() {
    let fx = load();
    let mut results = conforming(&fx, false);
    // K04 commits t1 and the caller never sees an acknowledgement; drop everything read for it.
    case_mut(&mut results, "K04")["tasks"] = json!([]);
    let graded = grade(&fx, &results);
    assert!(graded.has("committed-without-outcome"));
    assert!(!graded.ok());

    let mut results = conforming(&fx, false);
    case_mut(&mut results, "K04")["tasks"][0]["outcomes"] = json!([]);
    assert!(grade(&fx, &results).has("committed-without-outcome"));
}

#[test]
fn an_acknowledged_id_missing_from_the_ledger_fails() {
    let fx = load();
    let mut results = conforming(&fx, false);
    case_mut(&mut results, "K03")["ledger"] = json!([]);
    let graded = grade(&fx, &results);
    assert!(graded.has("acknowledged-not-in-ledger"));
    assert!(graded.has("required-label-missing"));
    assert!(!graded.ok());
}

#[test]
fn a_second_task_for_one_scoped_key_fails() {
    let fx = load();
    let mut results = conforming(&fx, false);
    let case = case_mut(&mut results, "K20");
    case["ledger"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "ID-twin", "label": "t1"}));
    case["tasks"].as_array_mut().unwrap().push(json!({"id": "ID-twin", "acknowledged": true, "outcomes": ["completed"], "deliveries": {"attempt-1": 1}}));
    let graded = grade(&fx, &results);
    assert!(graded.has("label-duplicated"));
    assert!(!graded.ok());
}

#[test]
fn a_second_terminal_outcome_fails() {
    let fx = load();
    let mut results = conforming(&fx, false);
    case_mut(&mut results, "K15/completed")["tasks"][0]["outcomes"] =
        json!(["completed", "completed"]);
    assert!(grade(&fx, &results).has("second-outcome"));
}

#[test]
fn an_outcome_outside_the_permitted_set_fails() {
    let fx = load();
    let mut results = conforming(&fx, false);
    // K10: an unsafe class killed after its dispatch marker must fail, never complete.
    case_mut(&mut results, "K10")["tasks"][0]["outcomes"] = json!(["completed"]);
    let graded = grade(&fx, &results);
    assert!(graded.has("outcome-not-permitted"));
    assert!(!graded.ok());
}

#[test]
fn deliveries_are_exact_so_a_made_up_or_a_repeated_run_fails() {
    let fx = load();
    // K10 is an unsafe class killed after its dispatch marker: nothing was delivered, and a delivery is a duplicate.
    let mut results = conforming(&fx, false);
    case_mut(&mut results, "K10")["tasks"][0]["deliveries"] = json!({"attempt-1": 1});
    assert!(grade(&fx, &results).has("deliveries-mismatch"));

    // A re-run that never happened: an answer made up from a reply row has no delivery.
    for id in [
        "K09",
        "K11/native_peer_signal",
        "K12/peer_signal_safe",
        "K32",
    ] {
        let mut results = conforming(&fx, false);
        case_mut(&mut results, id)["tasks"][0]["deliveries"] = json!({});
        let graded = grade(&fx, &results);
        assert!(graded.has("deliveries-mismatch"), "{id}");
        assert_eq!(graded.bands["good"], "not_met", "{id}");
    }

    // One attempt delivered twice is a duplicate even when the total matches the bound.
    let mut results = conforming(&fx, false);
    case_mut(&mut results, "K32")["tasks"][0]["deliveries"] = json!({"attempt-1": 2});
    let graded = grade(&fx, &results);
    assert!(graded.has("attempt-delivered-twice"));
    assert!(graded.has("attempts-mismatch"));
    assert!(!graded.has("deliveries-mismatch"));

    // One delivery where a re-run needs two.
    let mut results = conforming(&fx, false);
    case_mut(&mut results, "K12/peer_signal_safe")["tasks"][0]["deliveries"] =
        json!({"attempt-1": 1});
    assert!(grade(&fx, &results).has("deliveries-mismatch"));
}

#[test]
fn an_effect_seen_twice_at_a_receiver_fails_and_a_missing_receiver_is_not_a_pass() {
    // No v1 case has a receiver; plant one in a copy of the fixture.
    let tmp = copy_fixture();
    edit_json(tmp.path(), "cases.json", |v| {
        entry_mut(v, "K11/installed_unknown")["effect_receiver"] = json!(true);
    });
    let fx = Fixture::load(tmp.path()).unwrap();
    let mut results = conforming(&fx, false);
    case_mut(&mut results, "K11/installed_unknown")["tasks"][0]["effect_observations"] = json!(2);
    assert!(grade(&fx, &results).has("effect-duplicated"));

    let mut results = conforming(&fx, false);
    case_mut(&mut results, "K11/installed_unknown")["tasks"][0]["effect_observations"] =
        Value::Null;
    let graded = grade(&fx, &results);
    assert!(graded.has("effect-unobserved"));
    assert!(!graded.ok());
}

#[test]
fn a_graded_run_proves_how_it_was_made() {
    let fx = load();
    let with = |change: &dyn Fn(&mut Value)| {
        let mut results = conforming(&fx, false);
        change(&mut results);
        grade(&fx, &results)
    };
    assert!(with(&|r| r["host"]["build"] = json!("shipped")).has("host-build"));
    assert!(
        with(&|r| r["host"]["ledger_source"] = json!("transparency_log_accept_rows"))
            .has("ledger-source")
    );
    assert!(
        with(&|r| r["host"]["delivery_count_source"] = json!("task_assign_rows"))
            .has("delivery-source")
    );
    assert!(with(&|r| case_mut(r, "K03")["trigger"] = json!("accept_row")).has("trigger-mismatch"));
    assert!(with(&|r| case_mut(r, "K03")["trigger"] = Value::Null).has("trigger-mismatch"));
    // A setup case is stopped at its setup point, not at its own.
    assert!(with(
        &|r| case_mut(r, "K35")["trigger"] = json!("crash-point recovery.requires_assertion")
    )
    .has("trigger-mismatch"));
    assert!(
        with(&|r| case_mut(r, "K03")["preparation_ids"] = json!(["ID-hidden"]))
            .has("preparation-undeclared")
    );
    assert!(with(&|r| case_mut(r, "K03")["evidence"] = json!([])).has("evidence-missing"));
    assert!(
        with(&|r| case_mut(r, "K03")["evidence"][0]["sha256"] = json!("0".repeat(64)))
            .has("evidence-digest-mismatch")
    );
    assert!(
        with(&|r| case_mut(r, "K03")["evidence"][0]["name"] = json!("../etc/passwd"))
            .has("evidence-unreadable")
    );
    assert!(
        with(&|r| case_mut(r, "K03")["evidence"][0]["name"] = json!("absent.txt"))
            .has("evidence-unreadable")
    );
    let clean = with(&|_| {});
    assert!(
        clean.ok(),
        "{:#?}",
        clean.all_findings().collect::<Vec<_>>()
    );
}

#[test]
fn a_task_lost_at_a_kill_and_recreated_under_its_key_is_caught() {
    let fx = load();
    // The ledger read while the Host was dead held one id; after the restart the keyed retry minted another.
    let mut results = conforming(&fx, false);
    let case = case_mut(&mut results, "K03");
    case["ledger_at_kill"] = json!([{"id": "ID-first", "label": "t1"}]);
    let graded = grade(&fx, &results);
    assert!(graded.has("task-lost-across-restart"));
    assert!(!graded.ok());

    let mut results = conforming(&fx, false);
    case_mut(&mut results, "K03")["ledger_at_kill"][0]["label"] = json!("t9");
    assert!(grade(&fx, &results).has("task-relabelled-across-restart"));

    // A killed case without the read fails a graded run; a baseline may lack it.
    let mut results = conforming(&fx, false);
    case_mut(&mut results, "K03")["ledger_at_kill"] = Value::Null;
    assert!(grade(&fx, &results).has("ledger-at-kill-missing"));
    let mut results = conforming(&fx, true);
    case_mut(&mut results, "K07")["ledger_at_kill"] = Value::Null;
    assert!(!record(&fx, &results).has("ledger-at-kill-missing"));
}

#[test]
fn an_observation_that_was_not_measured_is_never_counted_as_held() {
    let fx = load();
    let mut results = conforming(&fx, true);
    let case = case_mut(&mut results, "K12/unsafe_class");
    case["observed"] = json!([]);
    case["not_measured"] = json!(["no_caller_saw_terminal_answer_before_commit"]);
    let recorded = record(&fx, &results);
    assert!(recorded.has("observation-unmeasured"));
    assert!(recorded.ok());

    let mut graded_results = conforming(&fx, false);
    let case = case_mut(&mut graded_results, "K17");
    case["observed"] = json!([]);
    case["not_measured"] = json!(["answer_seen_survives_restart"]);
    let graded = grade(&fx, &graded_results);
    assert!(graded.has("observation-unmeasured"));
    assert!(graded.has("observation-missing"));
    assert!(!graded.ok());

    let mut bad = conforming(&fx, true);
    case_mut(&mut bad, "K12/unsafe_class")["observed"] = json!(["made_up_observation"]);
    let report = record(&fx, &bad);
    assert!(report.has("observation-unknown"));
    assert!(!report.ok());
}

#[test]
fn a_hookless_point_cannot_be_claimed_reached_and_a_declared_hook_cannot_be_skipped() {
    let fx = load();
    // K10 has no stand-in today: claiming it reached needs a hook in the source.
    let reached = |results: &mut Value| {
        *case_mut(results, "K10") = json!({
            "id": "K10", "status": "reached",
            "ledger": [{"id": "ID-k10", "label": "t1"}],
            "tasks": [{"id": "ID-k10", "acknowledged": true, "outcomes": ["failed:interrupted_effect_unknown"], "deliveries": {"a": 1}}],
            "observed": ["no_redelivery_after_restart"],
        });
    };
    let mut results = conforming(&fx, true);
    reached(&mut results);
    assert!(
        record(&fx, &results).has("reached-without-hook"),
        "no source scan: no proof"
    );
    let none_declared = Options {
        hooks_declared: Some(BTreeSet::new()),
        ..baseline()
    };
    assert!(evaluate(&fx, &parse(&results), &none_declared).has("reached-without-hook"));
    let declared = Options {
        hooks_declared: Some(BTreeSet::from(["dispatch.after_marker".to_owned()])),
        ..baseline()
    };
    assert!(!evaluate(&fx, &parse(&results), &declared).has("reached-without-hook"));

    // The stale direction: the hook exists and the case still says not reachable.
    let stale = evaluate(&fx, &parse(&conforming(&fx, true)), &declared);
    assert!(stale.has("hook-present-case-not-run"));
    assert!(!stale.ok());
}

#[test]
fn hooks_are_found_by_their_quoted_names_outside_this_crate() {
    let fx = load();
    let root = source_root_declaring(&["task_store.commit.sync_fault", "terminal.sync_fault"]);
    // This crate's own files and any crate's tests name points without declaring a hook.
    for (rel, point) in [
        ("crates/maos-eval/src/mine.rs", "terminal.after_commit"),
        ("crates/fake/tests/t.rs", "accept.after_marker"),
    ] {
        let path = root.path().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("const P: &str = \"{point}\";\n")).unwrap();
    }
    // A comment that names a point, and a file that never mentions the feature, declare nothing.
    for (rel, text) in [
        (
            "crates/fake/src/comment.rs",
            "#[cfg(feature = \"crash-points\")]\n// \"accept.after_marker\"\n",
        ),
        (
            "crates/fake/src/nofeature.rs",
            "const P: &str = \"erase.after_intent\";\n",
        ),
    ] {
        let path = root.path().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let found = hooks_declared_in(root.path(), &fx).unwrap();
    assert_eq!(
        found,
        BTreeSet::from([
            "task_store.commit.sync_fault".to_owned(),
            "terminal.sync_fault".to_owned()
        ])
    );
    // A root that is not a workspace is an error, never "no hooks".
    let empty = tempfile::tempdir().unwrap();
    assert!(hooks_declared_in(empty.path(), &fx).is_err());
    fs::create_dir_all(empty.path().join("crates")).unwrap();
    assert!(hooks_declared_in(empty.path(), &fx).unwrap().is_empty());
}

#[test]
fn a_graded_run_needs_the_register_digest_and_the_source_root() {
    let fx = load();
    let results = parse(&conforming(&fx, false));
    let bare = Options {
        mode: Mode::Grade,
        expect_tree_sha256: None,
        hooks_declared: None,
        evidence_dir: None,
        only: None,
    };
    let report = evaluate(&fx, &results, &bare);
    assert!(report.has("evidence-dir-required"));
    assert!(report.has("tree-digest-required"));
    assert!(report.has("source-root-required"));
    assert!(!report.ok());
}

#[test]
fn a_fixture_that_is_not_the_registered_one_fails() {
    let fx = load();
    let mut options = grade_with(&fx, all_points(&fx));
    options.expect_tree_sha256 = Some("0".repeat(64));
    let report = evaluate(&fx, &parse(&conforming(&fx, false)), &options);
    assert!(report.has("fixture-digest-mismatch"));
    assert!(!report.ok());
}

#[test]
fn an_empty_denominator_fails_a_graded_run() {
    let fx = load();
    let mut results = conforming(&fx, false);
    for case in results["cases"].as_array_mut().unwrap() {
        case["ledger"] = json!([]);
        case["tasks"] = json!([]);
    }
    assert!(grade(&fx, &results).has("denominator-empty"));
}

#[test]
fn wrong_result_files_are_refused() {
    let fx = load();
    assert!(Results::parse(b"not json").is_err());
    let mut unknown_field = conforming(&fx, true);
    unknown_field["surprise"] = json!(1);
    assert!(Results::parse(&serde_json::to_vec(&unknown_field).unwrap()).is_err());
    let mut wrong_schema = conforming(&fx, true);
    wrong_schema["schema"] = json!("maos.task-crash.result.v0");
    assert!(Results::parse(&serde_json::to_vec(&wrong_schema).unwrap()).is_err());
    let mut unknown_status = conforming(&fx, true);
    case_mut(&mut unknown_status, "K07")["status"] = json!("passed");
    assert!(Results::parse(&serde_json::to_vec(&unknown_status).unwrap()).is_err());

    let mut wrong_revision = conforming(&fx, true);
    wrong_revision["revision"] = json!("task-crash-v0");
    assert!(record(&fx, &wrong_revision).has("revision-mismatch"));
    let mut unknown_case = conforming(&fx, true);
    unknown_case["cases"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "K99", "status": "not_reachable"}));
    assert!(record(&fx, &unknown_case).has("case-unknown"));
    let mut duplicate = conforming(&fx, true);
    let again = case_mut(&mut duplicate, "K10").clone();
    duplicate["cases"].as_array_mut().unwrap().push(again);
    assert!(record(&fx, &duplicate).has("case-duplicate"));
}

// ---- planted wrong evaluators ----
//
// Each stands for a plausible shortcut. The planted result passes the shortcut and fails the real
// evaluator, which is what shows the case discriminates between them.

/// Passes when each case's ledger holds as many ids as the manifest declares tasks: compares counts.
fn wrong_count_only(fx: &Fixture, results: &Value) -> bool {
    results["cases"].as_array().unwrap().iter().all(|c| {
        let entry = fx.entry(c["id"].as_str().unwrap()).unwrap();
        c["ledger"].as_array().map_or(0, Vec::len) == entry.tasks.len()
    })
}

/// Passes when every acknowledged task has exactly one outcome: takes the acknowledged ids as the denominator.
fn wrong_acknowledged_denominator(results: &Value) -> bool {
    results["cases"].as_array().unwrap().iter().all(|c| {
        c["tasks"].as_array().is_none_or(|tasks| {
            tasks
                .iter()
                .filter(|t| t["acknowledged"] == true)
                .all(|t| t["outcomes"].as_array().map_or(0, Vec::len) == 1)
        })
    })
}

/// Passes when every task has exactly one outcome, whatever the code: blind to the vocabulary.
fn wrong_vocabulary_blind(results: &Value) -> bool {
    results["cases"].as_array().unwrap().iter().all(|c| {
        c["tasks"].as_array().is_none_or(|tasks| {
            tasks
                .iter()
                .all(|t| t["outcomes"].as_array().map_or(0, Vec::len) == 1)
        })
    })
}

#[test]
fn a_count_based_evaluator_is_fooled_by_swapped_ids_and_the_real_one_is_not() {
    let fx = load();
    let mut results = conforming(&fx, false);
    // The ledger holds one id, the harness read the outcome of another: the counts agree, the sets do not.
    let case = case_mut(&mut results, "K03");
    case["ledger"][0]["id"] = json!("ID-other");
    assert!(
        wrong_count_only(&fx, &results),
        "the planted result must fool a count comparison"
    );
    let graded = grade(&fx, &results);
    assert!(!graded.ok());
    assert!(graded.has("committed-without-outcome"));
}

#[test]
fn an_acknowledged_denominator_is_fooled_by_a_lost_acknowledgement_and_the_real_one_is_not() {
    let fx = load();
    let mut results = conforming(&fx, false);
    case_mut(&mut results, "K04")["tasks"] = json!([]);
    assert!(
        wrong_acknowledged_denominator(&results),
        "nobody saw K04's task, so a caller-based denominator never asks for it"
    );
    assert!(grade(&fx, &results).has("committed-without-outcome"));
}

#[test]
fn a_vocabulary_blind_evaluator_accepts_interrupted_and_the_real_one_does_not() {
    let fx = load();
    let mut results = conforming(&fx, false);
    case_mut(&mut results, "K10")["tasks"][0]["outcomes"] = json!(["interrupted"]);
    assert!(wrong_vocabulary_blind(&results));
    assert!(grade(&fx, &results).has("unknown-outcome"));
}

#[test]
fn a_subset_run_grades_only_what_it_names_and_never_reads_as_the_whole_set() {
    let fx = load();
    let subset = |ids: &[&str]| {
        let mut options = grade_with(&fx, all_points(&fx));
        options.only = Some(ids.iter().map(|s| (*s).to_owned()).collect());
        options
    };
    // The harness implements K03 and K04 and reports nothing else.
    let mut results = conforming(&fx, false);
    results["cases"]
        .as_array_mut()
        .unwrap()
        .retain(|c| c["id"] == "K03" || c["id"] == "K04");
    let report = evaluate(&fx, &parse(&results), &subset(&["K03", "K04"]));
    assert!(
        report.ok(),
        "{:#?}",
        report.all_findings().collect::<Vec<_>>()
    );
    assert_eq!(report.case("K03").unwrap().status, "passed");
    assert_eq!(report.case("K10").unwrap().status, "not_selected");
    assert_eq!(report.not_selected.len(), fx.cases.entries.len() - 2);
    assert_eq!(report.bands["passable"], "not_graded_subset");

    // A selected case that is wrong fails; a case outside the selection is ignored even when wrong.
    case_mut(&mut results, "K03")["tasks"][0]["outcomes"] = json!(["failed:erased"]);
    assert!(!evaluate(&fx, &parse(&results), &subset(&["K03", "K04"])).ok());
    assert!(evaluate(&fx, &parse(&results), &subset(&["K04"])).ok());

    // A selected case with no result is missing; an unknown selection is refused.
    let missing = evaluate(&fx, &parse(&results), &subset(&["K05"]));
    assert!(missing.has("case-missing"));
    assert!(evaluate(&fx, &parse(&results), &subset(&["K99"])).has("only-unknown"));
}

#[test]
fn a_legacy_delivery_is_graded_added_to_the_runner_count_and_only_in_a_legacy_import() {
    let fx = load();
    // K23's l1 was delivered once by the previous binary and not by this Host: 1 + 0.
    let clean = grade(&fx, &conforming(&fx, false));
    assert!(
        clean.ok(),
        "{:#?}",
        clean.all_findings().collect::<Vec<_>>()
    );
    let l1 = id_of("K23", "l1");
    assert_eq!(clean.legacy_deliveries_per_task.get(&l1), Some(&1));
    assert_eq!(clean.deliveries_per_task.get(&l1), Some(&1));

    // A second delivery by this Host (1 legacy + 1 runner = 2) fails, and the message prints both numbers.
    let mut results = conforming(&fx, false);
    case_mut(&mut results, "K23")["tasks"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|t| t["id"] == l1.as_str())
        .unwrap()["deliveries"] = json!({"attempt-1": 1});
    let graded = grade(&fx, &results);
    assert!(graded.has("deliveries-mismatch"));
    let detail = graded
        .all_findings()
        .find(|f| f.kind == "deliveries-mismatch")
        .unwrap()
        .detail
        .clone();
    assert!(
        detail.contains("1 at the runner") && detail.contains("1 by the previous binary"),
        "{detail}"
    );
    assert!(graded.has("attempts-mismatch"));
    assert!(!graded.ok());

    // The legacy count is refused anywhere else, in a baseline too.
    for baseline in [false, true] {
        let mut results = conforming(&fx, baseline);
        let case = case_mut(&mut results, if baseline { "K07" } else { "K03" });
        case["tasks"][0]["legacy_deliveries"] = json!(1);
        let report = if baseline {
            record(&fx, &results)
        } else {
            grade(&fx, &results)
        };
        assert!(
            report.has("legacy-deliveries-undeclared"),
            "baseline {baseline}"
        );
        assert!(!report.ok());
    }
    // A legacy count of zero in the legacy case is the plain runner count: the l2 task has none.
    assert_eq!(clean.deliveries_per_task.get(&id_of("K23", "l2")), Some(&0));
}
