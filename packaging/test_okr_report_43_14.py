#!/usr/bin/env python3
"""Story 43.14: the crash and model report names every section, and refuses to pass without its inputs."""
import importlib.util
import json
import pathlib
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("okr_report", HERE / "okr-report.py")
okr = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(okr)

SECTIONS = ["crash_suite", "erasure", "kernel_ledger", "model", "policy", "restore", "shipped_binary", "trace"]


def crash_report():
    ids = okr.ERASURE_CASES + okr.RESTORE_CASES
    return {
        "verdict": "pass", "mode": "grade", "not_selected": [], "fixture": {"entries": len(ids)},
        "host": {"build": "crash-points"}, "denominator": {"committed": ["t"]}, "outcomes_by_code": {"completed": 1},
        "deliveries_per_task": {"t": 1}, "boundaries_exercised": ["accept.after_response"],
        "boundaries_not_reachable": [], "bands": {"good": "met"}, "unknown_outcomes": [],
        "cases": [{"id": case, "status": "passed"} for case in ids],
    }


INPUTS = {
    "crash-report.json": json.dumps(crash_report()),
    "trace.json": json.dumps({"passed": True, "edges_exercised": 21, "traces": [{"trace": "a", "passed": True}]}),
    "crash-results.json": json.dumps({"cases": [{"id": "K01", "tasks": [{"deliveries": {"attempt": 1}}]}]}),
    "model-summary.tsv": "".join(
        f"{name}\t{status}\t1\t1\t1\t1s\n" for name, status in
        [*((model, "pass") for model in okr.MODELS), *okr.expected_mutants().items(),
         ("mutant-plant_nothing", "no-counterexample"), ("reach-none", "reachable")]),
    "policy-tests.log": "test a_forbidden_permit_is_refused ... ok\ntest result: ok. 1 passed; 0 failed\n" * 3,
    "kernel-previous.json": json.dumps({"tag": "v1.1.0", "source_lines": 90}),
    "kernel-baseline.json": json.dumps({"passed": True, "actual-lines": 100, "pinned-lines": 100}),
    "kloc.json": json.dumps({"passed": True, "kernel_ceiling": 24000, "per_crate": {"maos-kernel-core": 100}}),
    "revision.txt": "0123abc\n",
}


class Report(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = pathlib.Path(directory.name)
        for name, text in INPUTS.items():
            (self.root / name).write_text(text)
        self.binary = self.root / "maos-linux-amd64"
        self.binary.write_bytes(b"\x7fELF a host without hooks")
        self.out = self.root / "maos-okr-report.json"

    def run_build(self):
        return okr.main(["build", "--inputs", str(self.root), "--shipped-binary", str(self.binary), "--out", str(self.out)])

    def test_every_section_is_present_with_its_result_source_and_limits(self):
        self.assertEqual(self.run_build(), 0)
        report = json.loads(self.out.read_text())
        self.assertEqual(sorted(report["sections"]), SECTIONS)
        for name, value in report["sections"].items():
            with self.subTest(name):
                self.assertTrue(value["passed"])
                self.assertTrue(value["result"] and value["limits"] and value["source"])
        self.assertEqual(report["signing"]["algorithm"], "Ed25519")
        self.assertIn("crash-points", report["caveat"])
        self.assertEqual(report["revision"], "0123abc")

    def test_a_mutant_the_model_run_left_out_fails_the_section(self):
        lines = INPUTS["model-summary.tsv"].splitlines(keepends=True)
        (self.root / "model-summary.tsv").write_text("".join(l for l in lines if "stale_attempt" not in l))
        self.assertEqual(self.run_build(), 1)

    def test_a_missing_input_writes_no_report(self):
        for name in INPUTS:
            with self.subTest(name):
                (self.root / name).unlink()
                self.assertEqual(self.run_build(), 1)
                self.assertFalse(self.out.exists())
                (self.root / name).write_text(INPUTS[name])

    def test_a_failed_input_fails_its_section_and_the_command(self):
        bad = {
            "crash_suite": ("crash-report.json", json.dumps({**crash_report(), "not_selected": ["K01"]})),
            "trace": ("trace.json", json.dumps({"passed": False, "edges_exercised": 0, "traces": [{}]})),
            "model": ("model-summary.tsv", INPUTS["model-summary.tsv"].replace("\tunique_scoped_accept\t", "\tno-counterexample\t")),
            "policy": ("policy-tests.log", "test a ... ok\ntest result: ok. 1 passed; 0 failed\n" * 2),
            "kernel_ledger": ("kloc.json", json.dumps(
                {"passed": True, "kernel_ceiling": 99, "per_crate": {"maos-kernel-core": 100}})),
        }
        for section, (name, text) in bad.items():
            with self.subTest(section):
                (self.root / name).write_text(text)
                self.assertEqual(self.run_build(), 1)
                self.assertFalse(json.loads(self.out.read_text())["sections"][section]["passed"])
                (self.root / name).write_text(INPUTS[name])

    def test_a_crash_point_in_the_shipped_binary_fails_the_report(self):
        self.binary.write_bytes(b"\x7fELF crash-point accept.after_response")
        self.assertEqual(self.run_build(), 1)
        self.assertFalse(json.loads(self.out.read_text())["sections"]["shipped_binary"]["passed"])

    def test_a_case_graded_twice_is_merged_once(self):
        graded = self.root / "graded"
        for directory, case in (("K01", "K01"), ("aggregate", "K01"), ("K02", "K02")):
            (graded / directory / "evidence").mkdir(parents=True)
            (graded / directory / "evidence" / f"{case}.log").write_text(directory)
            (graded / directory / "results.json").write_text(json.dumps(
                {"host": {"commit": "a"}, "cases": [{"id": case, "evidence": [{"name": f"{case}.log"}]}]}))
        self.assertEqual(okr.merge_crash(graded, self.root / "merged"), 2)
        self.assertEqual((self.root / "merged/evidence/K01.log").read_text(), "K01")


if __name__ == "__main__":
    unittest.main()
