#!/usr/bin/env python3
"""Story 36.3 (E36-REQ-58): the release step that verifies a real Host run and records its share.

The cases are golden fixture bundles (a Host could have produced each), laid out the way the
`evidence_core_36` journey lays out `MAOS_JOURNEY_EVIDENCE_OUT`. Run: python3 -m unittest packaging/test_evidence_real_run_36_3.py
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
FIXTURE = os.path.join(ROOT, "crates", "maos-eval", "fixtures", "evidence-core-v1", "inputs")
SCRIPT = os.path.join(ROOT, "packaging", "evidence-real-run.py")


def lay_out(cases, name, fixture_case, expected):
    case = os.path.join(cases, name)
    os.makedirs(case)
    shutil.copytree(os.path.join(FIXTURE, "cases", fixture_case, "bundle"), os.path.join(case, "bundle"))
    shutil.copy(os.path.join(FIXTURE, "trust", "standard.json"), os.path.join(case, "trust.json"))
    with open(os.path.join(case, "expected.json"), "w", encoding="utf-8") as handle:
        json.dump(expected, handle)
    return case


def run(cases, record):
    return subprocess.run(
        [sys.executable, SCRIPT, "--cases", cases, "--record", record, "--build", "a test build"],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )


class RealRunShare(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.tmp)
        self.cases = os.path.join(self.tmp, "cases")
        self.record = os.path.join(self.tmp, "record.json")

    def test_a_complete_real_run_is_recorded_at_one_hundred_percent(self):
        lay_out(self.cases, "fresh", "scrub_with_receipt", {"exit": 0, "classes": []})
        lay_out(self.cases, "backfilled", "pass_after_backfill_no_gaps_exit_3", {"exit": 3, "classes": []})
        done = run(self.cases, self.record)
        self.assertEqual(done.returncode, 0, done.stderr.decode())
        with open(self.record, encoding="utf-8") as handle:
            record = json.load(handle)
        self.assertEqual(record["verified_share"], "100.0000")
        self.assertEqual(record["build"], "a test build")
        self.assertEqual(record["cases"]["backfilled"]["exit"], 3)

    def test_one_corrupted_row_fails_the_step_and_the_share_is_not_recorded_as_complete(self):
        case = lay_out(self.cases, "fresh", "scrub_with_receipt", {"exit": 0, "classes": []})
        rows = os.path.join(case, "bundle", "rows.jsonl")
        with open(rows, "rb") as handle:
            data = handle.read()
        # One changed byte inside a row: the signed index no longer vouches for the member.
        marker = b'"kind":'
        at = data.index(marker) + len(marker)
        data = data[:at] + (b"9" if data[at:at + 1] != b"9" else b"8") + data[at + 1:]
        with open(rows, "wb") as handle:
            handle.write(data)
        done = run(self.cases, self.record)
        self.assertNotEqual(done.returncode, 0)
        with open(self.record, encoding="utf-8") as handle:
            record = json.load(handle)
        self.assertNotEqual(record["verified_share"], "100.0000")

    def test_a_case_that_matches_nothing_is_not_a_pass(self):
        os.makedirs(self.cases)
        self.assertEqual(run(self.cases, self.record).returncode, 1)


class RecordNeedsItsBuild(unittest.TestCase):
    def test_a_record_that_does_not_say_which_build_it_measured_is_refused(self):
        done = subprocess.run(
            [sys.executable, SCRIPT, "--cases", ".", "--record", "r.json"], capture_output=True
        )
        self.assertEqual(done.returncode, 2)
        self.assertIn(b"--build", done.stderr)


class WorkflowsNameTheirRequirements(unittest.TestCase):
    """The workflows state the required cases themselves; they do not read them from the artifact."""

    def read(self, name):
        path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".github", "workflows", name)
        with open(path, encoding="utf-8") as handle:
            return " ".join(handle.read().split())

    def test_the_clean_room_requires_fresh_at_one_hundred_percent_by_name(self):
        text = self.read("discipline.yml")
        self.assertIn("for required in fresh activated-over-rows no-note", text)
        self.assertIn('fresh) jq -e \'.exit == 0 and .classes == [] and .shares.of_head.percent == "100.0000" and .shares.of_accounted.percent == "100.0000"\'', text)

    def test_the_release_signs_the_record_and_says_which_build_it_measured(self):
        text = self.read("release.yml")
        self.assertIn('.cases.fresh.of_head == "100.0000"', text)
        self.assertIn("--sha256sums dist/SHA256SUMS-evidence-real-run", text)
        self.assertIn("dist/SHA256SUMS-evidence-real-run.sig", text)
        self.assertIn("--build", text)


if __name__ == "__main__":
    unittest.main()
