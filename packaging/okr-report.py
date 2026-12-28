#!/usr/bin/env python3
"""Story 43.14: the crash and model report of a release, `maos-okr-report.json`.

    okr-report.py merge-crash --graded DIR --out DIR
        one result set for the evaluator from the per-case directories of the crash suite
    okr-report.py build --inputs DIR --shipped-binary FILE --out FILE
        the report, from the result files `packaging/okr-inputs.sh` leaves in DIR

Every section names its result, the SHA-256 of the file it was read from and what it does not
show. A missing or unreadable input is a failure and no report is written; a section that did
not pass is written as such and the command exits 1, so a release never publishes it quietly.
The report is signed like every package-step subject, by the release key (Ed25519, checked by
`verify-release.py`), never by the evidence key.
"""
import argparse
import hashlib
import json
import pathlib
import re
import shutil
import subprocess
import sys

SCHEMA = "maos.okr-report.v1"
ERASURE_CASES = ("K24", "K25", "K26", "K27", "K28", "K38/late_runner_result", "K38/retry_during_window")
RESTORE_CASES = ("K29", "K30", "K31", "K37", "K39")
ROOT = pathlib.Path(__file__).resolve().parents[1]
NO_CRASH_POINTS = ROOT / "scripts/check-release-no-crash-points.sh"
MUTANTS = ROOT / "docs/formal/mutants.tsv"
MODELS = ("model-intake", "model-recovery", "model-erase")
SUITE_RESULT = re.compile(r"^test result: (\w+)\. (\d+) passed", re.M)
POLICY_SUITES = 3
TEST_LINE = re.compile(r"^test (\S+)(?: - should panic)? \.\.\. (ok|FAILED|ignored)", re.M)


class Refused(Exception):
    pass


def need(condition, message):
    if not condition:
        raise Refused(message)


def read(inputs, name):
    path = inputs / name
    need(path.is_file() and path.stat().st_size > 0, f"missing result file: {path}")
    data = path.read_bytes()
    return data, {"file": name, "sha256": hashlib.sha256(data).hexdigest()}


def read_json(inputs, name):
    data, source = read(inputs, name)
    return json.loads(data), source


def section(passed, source, result, limits):
    return {"passed": bool(passed), "source": source, "result": result, "limits": limits}


def merge_crash(graded, out):
    """Concatenate the per-case results. A case graded twice keeps its own directory's copy: every directory was
    asserted by the test that wrote it before this runs (`okr-inputs.sh` stops on a failed test)."""
    graded, out = pathlib.Path(graded), pathlib.Path(out)
    # The single-case directories first: the multi-case one re-runs some of them.
    paths = sorted(graded.glob("*/results.json"), key=lambda p: (p.parent.name == "aggregate", p.parent.name))
    need(paths, f"no crash-suite result under {graded}")
    shutil.rmtree(out, ignore_errors=True)
    (out / "evidence").mkdir(parents=True)
    merged, seen = None, set()
    for path in paths:
        document = json.loads(path.read_text(encoding="utf-8"))
        if merged is None:
            merged = {**document, "cases": []}
        need(document["host"] == merged["host"], f"{path}: a result of another Host or revision")
        for case in document["cases"]:
            if case["id"] in seen:
                continue
            seen.add(case["id"])
            merged["cases"].append(case)
            for item in case["evidence"]:
                shutil.copyfile(path.parent / "evidence" / item["name"], out / "evidence" / item["name"])
    (out / "results.json").write_text(json.dumps(merged), encoding="utf-8")
    return len(seen)


def crash_section(report, results, source):
    keep = (
        "fixture", "host", "denominator", "outcomes_by_code", "deliveries_per_task", "boundaries_exercised",
        "boundaries_not_reachable", "bands", "not_selected", "unknown_outcomes",
    )
    result = {key: report[key] for key in keep}
    result["verdict"] = report["verdict"]
    result["deliveries_per_attempt"] = {
        attempt: count
        for case in results["cases"] for task in case.get("tasks", ()) for attempt, count in task["deliveries"].items()
    }
    passed = report["verdict"] == "pass" and report["mode"] == "grade" and not report["not_selected"]
    return section(passed, source, result, [
        "The suite runs a `crash-points` build of the Host; the shipped binary has no crash point.",
        "A crash is a killed process on a healthy disk: no torn write below SQLite and no power loss is shown.",
        "Delivery counts are what the runner observed; no external effect is claimed exactly once.",
    ])


def cases_section(report, source, ids, limits):
    status = {case["id"]: case["status"] for case in report["cases"]}
    result = {case: status.get(case, "not_run") for case in ids}
    return section(all(value == "passed" for value in result.values()), source, result, limits)


def trace_section(document, source):
    result = {"traces": len(document["traces"]), "edges_exercised": document["edges_exercised"]}
    return section(document["passed"] and result["traces"] > 0, source, result, [
        "The order of the events the suite recorded is checked against the precedence table, not every order "
        "the Host can produce.",
    ])


def expected_mutants():
    """{summary row: invariant} of every counted mutant of the committed table."""
    expected = {}
    for line in MUTANTS.read_text(encoding="utf-8").splitlines():
        if not line.strip() or line.startswith(("#", "plant_")):
            continue
        name, _, _, invariant, only = line.split("\t")
        expected[f"mutant-{name}" + ("" if only == "-" else f"-only-{only}")] = invariant
    return expected


def model_section(text, source):
    rows = [line.split("\t") for line in text.splitlines() if line]
    need(rows and all(len(row) == 6 for row in rows), "the model summary is not six tab-separated columns")
    found = {row[0]: row[1] for row in rows}
    expected = expected_mutants()
    models = {name: found.get(name, "not_run") for name in MODELS}
    mutants = {name: found.get(name, "not_run") for name in expected}
    reach = found.get("reach-none", "not_run")
    passed = set(models.values()) == {"pass"} and bool(expected) and mutants == expected and reach == "reachable"
    return section(passed, source, {"models": models, "mutants": mutants, "reachability": reach}, [
        "TLC checks a finite model of the ordering, not the code; `docs/formal/transition-map.md` is the link.",
    ])


def policy_section(text, source):
    outcomes = TEST_LINE.findall(text)
    suites = SUITE_RESULT.findall(text)
    need(outcomes and suites, "the policy log holds no test result")
    result = {
        "suites": len(suites),
        "passed": sum(int(count) for _, count in suites),
        "failed": sorted(name for name, outcome in outcomes if outcome == "FAILED"),
        "ignored": sorted(name for name, outcome in outcomes if outcome == "ignored"),
    }
    passed = (
        len(suites) == POLICY_SUITES and all(status == "ok" for status, _ in suites)
        and result["passed"] > 0 and not result["failed"] and not result["ignored"]
    )
    return section(passed, source, result, [
        "The analysis covers the operator policy of the operator door, not the enterprise PDP or the "
        "installer-pinned one-shot policy.",
    ])


def kernel_section(baseline, ledger, previous, source):
    counted = ledger["per_crate"]["maos-kernel-core"]
    result = {
        "kernel_core_counted_lines": counted,
        "kernel_ceiling": ledger["kernel_ceiling"],
        "source_lines": baseline["actual-lines"],
        "previous_release": previous["tag"],
        "delta_from_previous_release": baseline["actual-lines"] - previous["source_lines"],
    }
    passed = baseline["passed"] and ledger["passed"] and counted <= ledger["kernel_ceiling"]
    return section(passed, source, result, ["Lines of source, not of behavior."])


def binary_section(binary):
    binary = pathlib.Path(binary)
    need(binary.is_file(), f"missing shipped binary: {binary}")
    checked = subprocess.run([str(NO_CRASH_POINTS), str(binary)], capture_output=True, text=True)
    digest = hashlib.sha256(binary.read_bytes()).hexdigest()
    result = {"check": "check-release-no-crash-points", "exit": checked.returncode}
    return section(checked.returncode == 0, {"file": binary.name, "sha256": digest}, result, [
        "One binary is scanned, the Linux amd64 Host of this release, for the named crash points.",
    ])


def build(inputs, shipped_binary):
    inputs = pathlib.Path(inputs)
    crash, crash_source = read_json(inputs, "crash-report.json")
    results, results_source = read_json(inputs, "crash-results.json")
    trace, trace_source = read_json(inputs, "trace.json")
    previous, previous_source = read_json(inputs, "kernel-previous.json")
    model, model_source = read(inputs, "model-summary.tsv")
    policy, policy_source = read(inputs, "policy-tests.log")
    baseline, baseline_source = read_json(inputs, "kernel-baseline.json")
    ledger, ledger_source = read_json(inputs, "kloc.json")
    revision, _ = read(inputs, "revision.txt")
    sections = {
        "crash_suite": crash_section(crash, results, {"report": crash_source, "results": results_source}),
        "trace": trace_section(trace, trace_source),
        "model": model_section(model.decode(), model_source),
        "policy": policy_section(policy.decode(), policy_source),
        "erasure": cases_section(crash, crash_source, ERASURE_CASES, [
            "Erasure removes sealed task content from the store and its published window; backups an operator "
            "made before it still hold it.",
        ]),
        "restore": cases_section(crash, crash_source, RESTORE_CASES, [
            "The store and the log restored out of step refuse the start when an acknowledged task is missing "
            "from either; an older log missing only a terminal claim is not fenced.",
        ]),
        "kernel_ledger": kernel_section(baseline, ledger, previous, {
            "baseline": baseline_source, "kloc": ledger_source, "previous": previous_source,
        }),
        "shipped_binary": binary_section(shipped_binary),
    }
    return {
        "schema": SCHEMA,
        "revision": revision.decode().strip(),
        "signing": {
            "algorithm": "Ed25519",
            "key": "the release key that signs SHA256SUMS-packages; not the evidence key, which refuses this use",
        },
        "caveat": "the suite binary carries the `crash-points` feature and the shipped binary does not",
        "passed": all(value["passed"] for value in sections.values()),
        "sections": sections,
    }


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    merge = commands.add_parser("merge-crash")
    merge.add_argument("--graded", required=True)
    merge.add_argument("--out", required=True)
    make = commands.add_parser("build")
    make.add_argument("--inputs", required=True)
    make.add_argument("--shipped-binary", required=True)
    make.add_argument("--out", required=True)
    args = parser.parse_args(argv)
    try:
        if args.command == "merge-crash":
            print(f"okr report: {merge_crash(args.graded, args.out)} case(s) merged")
            return 0
        report = build(args.inputs, args.shipped_binary)
    except (Refused, KeyError, TypeError, ValueError, OSError) as error:
        print(f"okr report refused: {type(error).__name__}: {error}", file=sys.stderr)
        return 1
    pathlib.Path(args.out).write_text(json.dumps(report, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    failed = sorted(name for name, value in report["sections"].items() if not value["passed"])
    if failed:
        print(f"okr report: FAILED section(s): {', '.join(failed)}", file=sys.stderr)
        return 1
    print("okr report: every section passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
