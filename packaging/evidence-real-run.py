#!/usr/bin/env python3
"""Story 36.3 (E36-REQ-24, E36-REQ-58): verify the evidence bundles of a real Host run and record
the verified share.

The input is the directory the `evidence_core_36` journey writes when `MAOS_JOURNEY_EVIDENCE_OUT` is
set: one sub-directory per case, each holding `bundle` (a directory, or `bundle.tar` / `bundle.tar.gz`),
`trust.json` and `expected.json` (`exit`, `classes`, and for a case that must verify completely the
two shares `of_head` and `of_accounted`), and optionally `consistent-with.note`, the earlier head an auditor holds
(the verifier then runs with `--consistent-with` and `expected.json` may name the `consistency` it must print). Each case is checked by running the standalone verifier,
`tools/verify-evidence/verify.py`, on it and comparing the exit status and the classes with what the
case expects. The release job records the result in `dist/evidence-real-run.json`; a case that does not
match, or a case that must verify completely and does not reach 100% of its denominator, fails the job.

Usage: evidence-real-run.py --cases <dir> [--verifier <verify.py>] [--record <file>]
Exit: 0 every case matched, 1 a case did not match or no case was found, 2 unusable input.
"""

import argparse
import json
import os
import subprocess
import sys

SCHEMA = "maos.real-run-evidence.v1"
FULL = "100.0000"


def find_bundle(case_dir):
    for name in ("bundle", "bundle.tar", "bundle.tar.gz"):
        path = os.path.join(case_dir, name)
        if os.path.exists(path):
            return path
    return None


def verify_case(verifier, case_dir):
    """Run the verifier on one case; return (result record, list of problems)."""
    with open(os.path.join(case_dir, "expected.json"), encoding="utf-8") as handle:
        expected = json.load(handle)
    bundle = find_bundle(case_dir)
    if bundle is None:
        return None, ["no bundle in " + case_dir]
    command = [sys.executable, verifier, "--trust", os.path.join(case_dir, "trust.json"), "--json"]
    # Story 36.4: the head note the auditor holds, delivered beside the bundle (never inside it).
    earlier = os.path.join(case_dir, "consistent-with.note")
    if os.path.isfile(earlier):
        command += ["--consistent-with", earlier]
    run = subprocess.run(
        command + [bundle],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    try:
        verdict = json.loads(run.stdout.decode("utf-8"))
    except ValueError:
        return None, ["the verifier printed no JSON verdict (exit %d): %s" % (run.returncode, run.stderr.decode("utf-8", "replace")[:200])]
    shares = verdict.get("shares") or {}
    record = {
        "exit": run.returncode,
        "expected_exit": expected.get("exit"),
        "classes": verdict.get("classes"),
        "of_head": (shares.get("of_head") or {}).get("percent"),
        "of_accounted": (shares.get("of_accounted") or {}).get("percent"),
        "consistency": verdict.get("consistency"),
    }
    problems = []
    if run.returncode != expected.get("exit"):
        problems.append("exit %s, expected %s" % (run.returncode, expected.get("exit")))
    if "classes" in expected and verdict.get("classes") != expected["classes"]:
        problems.append("classes %s, expected %s" % (verdict.get("classes"), expected["classes"]))
    for key in ("of_head", "of_accounted", "consistency"):
        if key in expected and record[key] != expected[key]:
            problems.append("%s is %s, expected %s" % (key, record[key], expected[key]))
    if expected.get("exit") == 0 and record["of_accounted"] != FULL:
        problems.append("a case that must verify completely reached %s of its accounted denominator, not %s" % (record["of_accounted"], FULL))
    return record, problems


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--cases", required=True)
    parser.add_argument("--verifier", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tools", "verify-evidence", "verify.py"))
    parser.add_argument("--record")
    parser.add_argument("--build", help="which build the journey measured (required with --record)")
    args = parser.parse_args(argv)
    if args.record and not args.build:
        parser.error("--record needs --build: the record says which build it measured")
    if not os.path.isdir(args.cases):
        print("evidence-real-run: %s is not a directory" % args.cases, file=sys.stderr)
        return 2
    names = sorted(n for n in os.listdir(args.cases) if os.path.isfile(os.path.join(args.cases, n, "expected.json")))
    if not names:
        print("evidence-real-run: no case in %s" % args.cases, file=sys.stderr)
        return 1
    cases, failed = {}, False
    for name in names:
        record, problems = verify_case(args.verifier, os.path.join(args.cases, name))
        cases[name] = record
        for problem in problems:
            failed = True
            print("evidence-real-run: case %s: %s" % (name, problem), file=sys.stderr)
        if record is not None:
            print("evidence-real-run: case %s: exit %s, of_head %s, of_accounted %s" % (name, record["exit"], record["of_head"], record["of_accounted"]))
    fresh = cases.get("fresh") or {}
    document = {
        "schema": SCHEMA,
        "verifier": "tools/verify-evidence/verify.py",
        "build": args.build,
        "cases": cases,
        "verified_share": fresh.get("of_head"),
    }
    if args.record:
        with open(args.record, "w", encoding="utf-8") as handle:
            json.dump(document, handle, indent=2, sort_keys=True)
            handle.write("\n")
    if document["verified_share"] != FULL:
        failed = True
        print("evidence-real-run: the verified share of the fresh Host's bundle is %s, not %s" % (document["verified_share"], FULL), file=sys.stderr)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
