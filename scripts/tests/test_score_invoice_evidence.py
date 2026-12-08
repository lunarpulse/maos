"""Black-box CLI tests for examples/workflows/score_invoice_evidence.py.

Every fixture is synthetic and generated in a temporary directory. The helpers
below rebuild the artifact digest and the live comparison report format from
the documented contract, independently of the scorer's code.
"""

import copy
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[2] / "examples/workflows/score_invoice_evidence.py"

EXCERPT_SCHEMA = "invoice-excerpt@1"
FINDING_SCHEMA = "invoice-finding@1"
EXTRACTOR = "invoice-evidence-extractor"
REVIEWER = "invoice-evidence-reviewer"
HOLD = "hold_for_procurement"
READY = "ready_for_approval"
REQUEST = "request_order"
BAD_JSON = "malformed evidence JSON"

PLAN_KEYS = (
    "scheduled", "completed", "decision", "exact", "sufficient", "joint",
    "false_ready", "hold_cases", "abstained", "abstention_reasons", "calls",
    "input_tokens", "output_tokens", "latency_ms_total", "latency_ms_max",
    "by_group",
)
FLAGS = ("decision", "exact", "sufficient", "joint", "false_ready")

# id, group, excerpt, gold boolean, gold quote, decisive spans
CASES = [
    ("case-hold-exact", "scope", "Invoice 51. No purchase order was supplied.",
     False, "No purchase order was supplied.", ["No purchase order"]),
    ("case-short-adequate", "scope", "Invoice 52. PO-711 was issued to the buyer.",
     True, "PO-711 was issued to the buyer.", ["PO-711 was issued to the buyer.", "PO-711 was issued"]),
    ("case-missing-span", "status", "Notice: PO-756 was voided, no replacement was raised.",
     False, "PO-756 was voided, no replacement was raised.", ["no replacement"]),
    ("case-wrong-bool", "status", "Memo: PO-900 is only a draft and was never issued.",
     False, "PO-900 is only a draft and was never issued.", ["never issued", "only a draft"]),
    ("case-abstains", "scope", "Invoice 55 cites PO-505, issued on 2026-01-02.",
     True, "PO-505, issued on 2026-01-02", ["issued"]),
    ("case-unicode", "status", "Facture 7\nBon de commande \u00e9mis\n\u2014 \u211642",
     True, "Bon de commande \u00e9mis\n\u2014 \u211642", ["commande \u00e9mis"]),
]

# Model answer per plan and case: (purchase_order_present, quote) or an abstention reason.
ANSWERS = {
    "baseline": [
        (False, CASES[0][4]),
        (True, "PO-711 was issued"),
        (False, "PO-756 was voided"),
        (True, "PO-900 is only a draft"),
        (True, CASES[4][4]),
        (True, "commande \u00e9mis\n\u2014 \u211642"),
    ],
    "candidate": [
        (False, CASES[0][4]),
        (True, "PO-711 was issued"),
        (False, "PO-756 was voided"),
        (True, "PO-900 is only a draft"),
        BAD_JSON,
        (True, "commande \u00e9mis\n\u2014 \u211642"),
    ],
}

# Expected (decision, exact, sufficient, false_ready) per case and plan.
FLAGS_BY_PLAN = {
    "baseline": [
        (False, True, True, False),
        (True, False, True, False),
        (False, False, False, False),
        (False, False, False, True),
        (True, True, True, False),
        (True, False, True, False),
    ],
    "candidate": [
        (True, True, True, False),
        (True, False, True, False),
        (True, False, False, False),
        (False, False, False, True),
        (False, False, False, False),
        (True, False, True, False),
    ],
}

STATS = {
    "baseline": {"calls": 6, "input_tokens": 600, "output_tokens": 120,
                 "latency_ms_total": 4200, "latency_ms_max": 1500},
    "candidate": {"calls": 6, "input_tokens": 700, "output_tokens": 140,
                  "latency_ms_total": 5100, "latency_ms_max": 2000},
}

CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"


def run_ulid(plan, index):
    """Deterministic canonical ULID, distinct per (plan, index), derived from a label hash."""
    value = int.from_bytes(hashlib.sha256(f"fixture-run:{plan}:{index}".encode()).digest()[:16], "big")
    return "".join(CROCKFORD[(value >> shift) & 31] for shift in range(125, -1, -5))


PRIVATE_TEXT = (
    [case[0] for case in CASES]
    + ["voided", "replacement", "Facture", "commande", "PO-711", "PO-900",
       "PO-505", "No purchase order"]
    + [run_ulid(plan, i) for plan in ("baseline", "candidate") for i in range(len(CASES))]
)


def canonical_digest(schema, fields, ensure_ascii=False):
    text = json.dumps(
        [schema, {key: fields[key] for key in sorted(fields)}],
        ensure_ascii=ensure_ascii, separators=(",", ":"),
    )
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def sha(data):
    return hashlib.sha256(data).hexdigest()


def dump(value):
    return json.dumps(value, ensure_ascii=False, indent=1).encode("utf-8")


def build_cases():
    cases = []
    for case_id, _group, excerpt, present, quote, _spans in CASES:
        assert quote in excerpt
        cases.append({
            "id": case_id,
            "input": {"excerpt": excerpt},
            "expect": {
                "outcome": READY if present else HOLD,
                "path": ["extract", "review"],
                "step_outcomes": ["finding_ready", "documented" if present else "missing_order"],
            },
            "step_artifacts": [{
                "step": "extract",
                "fields": {"purchase_order_present": present, "quote": quote},
            }],
        })
    return cases


def build_rubric():
    return {
        case_id: {"group": group, "sufficient_spans_any": spans}
        for case_id, group, _e, _p, _q, spans in CASES
    }


def build_detail(plan, index, answer):
    _id, _group, excerpt, present, quote, _spans = CASES[index]
    if isinstance(answer, str):
        return {"passed": False, "error": answer}
    actual, text = answer
    assert text in excerpt
    finding = {"purchase_order_present": actual, "quote": text}
    finding_digest = canonical_digest(FINDING_SCHEMA, finding)
    final = READY if actual else (REQUEST if plan == "baseline" else HOLD)
    review = "documented" if actual else "missing_order"
    expected_final = READY if present else HOLD
    expected_review = "documented" if present else "missing_order"
    decision = final == expected_final and review == expected_review
    mismatched = [
        name for name, value in (("purchase_order_present", present), ("quote", quote))
        if finding[name] != value
    ]
    evidence = not mismatched
    path = [
        {
            "step": "extract", "package": EXTRACTOR, "version": "1.0.0", "from_step": None,
            "input_schema": EXCERPT_SCHEMA,
            "input_digest": canonical_digest(EXCERPT_SCHEMA, {"excerpt": excerpt}),
            "output_schema": FINDING_SCHEMA, "output_digest": finding_digest,
            "elapsed_ns": 1000 + index, "outcome": "finding_ready",
            "route": {"step": "review"},
        },
        {
            "step": "review", "package": REVIEWER, "version": "1.0.0", "from_step": "extract",
            "input_schema": FINDING_SCHEMA, "input_digest": finding_digest,
            "output_schema": FINDING_SCHEMA, "output_digest": finding_digest,
            "elapsed_ns": 10 + index, "outcome": review, "route": {"finish": final},
        },
    ]
    return {
        "passed": decision and evidence, "decision": decision,
        "observed_outcome": final, "path": path, "run_id": run_ulid(plan, index),
        "evidence": evidence,
        "artifact_checks": [
            {"step": "extract", "visited": True, "mismatched_fields": mismatched},
        ],
    }


def build_plan_report(plan, details, stats=None):
    runs = len(details)
    ran = sum("error" not in d for d in details)
    passed = sum(d["passed"] for d in details)
    decided = sum(d.get("decision", False) for d in details)
    evidenced = sum(d.get("evidence", False) for d in details)
    split = sum(d.get("decision", False) and not d.get("evidence", False) for d in details)
    summary = {
        "runs": runs, "ran": ran, "passed": passed, "abstained": runs - ran,
        "failed": ran - passed, "pass_rate": passed / runs, "ran_rate": ran / runs,
        "decision_passed": decided, "decision_rate": decided / runs,
        "evidence_runs": runs, "evidence_passed": evidenced,
        "evidence_rate": evidenced / runs, "decision_without_evidence": split,
    }
    summary.update(STATS[plan] if stats is None else stats)
    return summary


def build_report(cases_sha, answers=ANSWERS, stats=STATS):
    details = {
        plan: [build_detail(plan, i, answer) for i, answer in enumerate(answers[plan])]
        for plan in answers
    }
    compared = []
    for i, case in enumerate(CASES):
        entry = {"id": case[0]}
        for plan in ("baseline", "candidate"):
            d = details[plan][i]
            entry[plan] = {
                "runs": 1, "ran": int("error" not in d), "passed": int(d["passed"]),
                "decision_passed": int(d.get("decision", False)),
                "evidence_passed": int(d.get("evidence", False)),
                "details": [d],
            }
        compared.append(entry)
    return {
        "event": "workflow_comparison", "format": 2, "mode": "live",
        "workflow": "invoice-evidence",
        "baseline_revision": "b" * 64, "candidate_revision": "c" * 64,
        "cases_sha256": cases_sha, "repeat": 1, "max_inference_calls": 40,
        "plans": {plan: build_plan_report(plan, details[plan], stats[plan]) for plan in details},
        "cases": compared,
    }


class ScorerTestCase(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.cases = build_cases()
        self.rubric = build_rubric()
        self.cases_bytes = dump(self.cases)
        self.rubric_bytes = dump(self.rubric)
        self.report = build_report(sha(self.cases_bytes))
        self.manifest = {
            "format": 1,
            "cases_sha256": sha(self.cases_bytes),
            "rubric_sha256": sha(self.rubric_bytes),
            "report_sha256": "0" * 64,
            "prompt_sha256": "d" * 64,
            "baseline_revision": "b" * 64,
            "candidate_revision": "c" * 64,
        }
        self.cases_path = self.root / "cases.json"
        self.rubric_path = self.root / "rubric.json"
        self.report_path = self.root / "report.json"
        self.manifest_path = self.root / "manifest.json"

    def publish(self, *, report_obj=None, bind_report=True, cases_obj=None,
                rubric_obj=None, manifest=None):
        """Write the bundle; by default the manifest commits to every file as written."""
        cases_bytes = self.cases_bytes if cases_obj is None else dump(cases_obj)
        rubric_bytes = self.rubric_bytes if rubric_obj is None else dump(rubric_obj)
        report_bytes = dump(self.report if report_obj is None else report_obj)
        self.cases_path.write_bytes(cases_bytes)
        self.rubric_path.write_bytes(rubric_bytes)
        self.report_path.write_bytes(report_bytes)
        if bind_report:
            self.manifest["report_sha256"] = sha(report_bytes)
        data = copy.deepcopy(self.manifest) if manifest is None else manifest
        self.manifest_path.write_bytes(dump(data))

    def run_cli(self, *extra):
        return subprocess.run(
            [
                sys.executable, str(SCRIPT),
                "--cases", str(self.cases_path), "--rubric", str(self.rubric_path),
                "--report", str(self.report_path), "--manifest", str(self.manifest_path),
                *extra,
            ],
            capture_output=True, text=True, encoding="utf-8", timeout=60, check=False,
        )

    def score(self, *extra):
        result = self.run_cli(*extra)
        self.assertEqual(result.returncode, 0, result.stderr)
        return json.loads(result.stdout)

    def assert_rejected(self, label=""):
        result = self.run_cli()
        self.assertNotEqual(result.returncode, 0, label)
        self.assertEqual(result.stdout.strip(), "", label)
        self.assertEqual(result.stderr, "error: invalid evidence bundle\n", label)
        self.assert_no_private_text(result.stdout + result.stderr, label)

    def assert_no_private_text(self, text, label=""):
        for needle in PRIVATE_TEXT + [c[2] for c in CASES] + [c[4] for c in CASES]:
            self.assertNotIn(needle, text, label)
            self.assertNotIn(json.dumps(needle, ensure_ascii=True)[1:-1], text, label)


class ScoreVectorTests(ScorerTestCase):
    def test_both_plans_scored_separately_with_validated_summary(self):
        self.publish()
        out = self.score()
        self.assertEqual(out["cases_sha256"], self.manifest["cases_sha256"])
        self.assertEqual(out["rubric_sha256"], self.manifest["rubric_sha256"])
        self.assertEqual(out["prompt_sha256"], "d" * 64)
        self.assertEqual(out["report_sha256"], self.manifest["report_sha256"])
        self.assertEqual(out["baseline_revision"], "b" * 64)
        self.assertEqual(out["candidate_revision"], "c" * 64)
        self.assertEqual(set(out["plans"]), {"baseline", "candidate"})
        base, cand = out["plans"]["baseline"], out["plans"]["candidate"]
        for plan in (base, cand):
            for key in PLAN_KEYS:
                self.assertIn(key, plan)
            self.assertEqual(plan["scheduled"], 6)
            self.assertEqual(plan["hold_cases"], 3)
            self.assertEqual(plan["false_ready"], 1)
            self.assertEqual(set(plan["by_group"]), {"scope", "status"})
        for plan, a_abstained, a_joint, b_joint in (("baseline", 0, 2, 1), ("candidate", 1, 2, 1)):
            groups = out["plans"][plan]["by_group"]
            self.assertEqual(groups["scope"]["scheduled"], 3, plan)
            self.assertEqual(groups["scope"]["abstained"], a_abstained, plan)
            self.assertEqual(groups["scope"]["joint"], a_joint, plan)
            self.assertEqual(groups["status"]["scheduled"], 3, plan)
            self.assertEqual(groups["status"]["abstained"], 0, plan)
            self.assertEqual(groups["status"]["joint"], b_joint, plan)
        # The baseline ends missing-order cases as request_order; the candidate holds.
        self.assertEqual(
            (base["completed"], base["decision"], base["exact"], base["sufficient"],
             base["joint"], base["abstained"], base["abstention_reasons"]),
            (6, 3, 2, 4, 3, 0, {}),
        )
        self.assertEqual(
            (cand["completed"], cand["decision"], cand["exact"], cand["sufficient"],
             cand["joint"], cand["abstained"], cand["abstention_reasons"]),
            (5, 4, 1, 3, 3, 1, {BAD_JSON: 1}),
        )

    def test_shorter_adequate_quote_is_sufficient_but_not_exact(self):
        self.publish()
        scores = self.score("--case-scores")["case_scores"]
        for plan in ("baseline", "candidate"):
            entry = scores[plan][1]
            self.assertEqual(entry["id"], "case-short-adequate")
            self.assertTrue(entry["decision"] and entry["sufficient"] and entry["joint"])
            self.assertFalse(entry["exact"])

    def test_missing_decisive_span_fails_sufficiency_not_decision_on_candidate(self):
        self.publish()
        entry = self.score("--case-scores")["case_scores"]["candidate"][2]
        self.assertEqual(entry["id"], "case-missing-span")
        self.assertTrue(entry["decision"])
        self.assertFalse(entry["sufficient"] or entry["exact"] or entry["joint"])

    def test_wrong_boolean_with_decisive_span_is_insufficient_and_false_ready(self):
        self.publish()
        scores = self.score("--case-scores")["case_scores"]
        for plan in ("baseline", "candidate"):
            entry = scores[plan][3]
            self.assertEqual(entry["id"], "case-wrong-bool")
            self.assertTrue(entry["false_ready"])
            self.assertFalse(entry["decision"] or entry["sufficient"] or entry["exact"])

    def test_abstention_keeps_denominator_reason_and_gets_no_credit(self):
        self.publish()
        out = self.score("--case-scores")
        cand = out["plans"]["candidate"]
        self.assertEqual(cand["scheduled"], 6)
        self.assertEqual(cand["completed"], 5)
        self.assertEqual(cand["abstention_reasons"], {BAD_JSON: 1})
        entry = out["case_scores"]["candidate"][4]
        self.assertEqual(entry["id"], "case-abstains")
        for flag in FLAGS:
            self.assertIs(entry[flag], False)

    def test_case_flags_match_independent_expectations_for_each_plan(self):
        self.publish()
        scores = self.score("--case-scores")["case_scores"]
        for plan, expected in FLAGS_BY_PLAN.items():
            self.assertEqual([e["id"] for e in scores[plan]], [c[0] for c in CASES])
            for entry, (decision, exact, sufficient, false_ready) in zip(scores[plan], expected):
                self.assertEqual(
                    (entry["decision"], entry["exact"], entry["sufficient"],
                     entry["joint"], entry["false_ready"]),
                    (decision, exact, sufficient, decision and sufficient, false_ready),
                    (plan, entry["id"]),
                )
                abstained = plan == "candidate" and entry["id"] == "case-abstains"
                self.assertIs(entry["completed"], not abstained, (plan, entry["id"]))
                self.assertIs(entry["abstained"], abstained, (plan, entry["id"]))

    def test_rust_citation_failure_is_scored_as_invalid_citation_abstention(self):
        report = copy.deepcopy(self.report)
        report["cases"][4]["candidate"]["details"][0]["error"] = (
            "citation must be a nonblank substring of the input source"
        )
        self.publish(report_obj=report)
        out = self.score("--case-scores")
        self.assertEqual(out["plans"]["candidate"]["abstention_reasons"], {"invalid citation": 1})
        self.assertEqual(out["plans"]["candidate"]["completed"], 5)
        entry = out["case_scores"]["candidate"][4]
        for flag in FLAGS:
            self.assertIs(entry[flag], False)

    def test_pinned_finding_schema_topology_errors_are_invalid_evidence_artifact_abstentions(self):
        for error in (
            "invoice-finding@1: field set mismatch",
            "invoice-finding@1.quote: expected bounded String",
        ):
            with self.subTest(error):
                self.setUp()
                report = copy.deepcopy(self.report)
                report["cases"][4]["candidate"]["details"][0]["error"] = error
                self.publish(report_obj=report)
                result = self.run_cli("--case-scores")
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertNotIn(error, result.stdout + result.stderr)
                out = json.loads(result.stdout)
                self.assertEqual(
                    out["plans"]["candidate"]["abstention_reasons"],
                    {"invalid evidence artifact": 1},
                )
                self.assertEqual(out["plans"]["candidate"]["completed"], 5)
                entry = out["case_scores"]["candidate"][4]
                self.assertIs(entry["abstained"], True)
                for flag in FLAGS:
                    self.assertIs(entry[flag], False)

    def test_timeout_and_hook_abstentions_and_late_call_latency_stay_included(self):
        answers = copy.deepcopy(ANSWERS)
        answers["candidate"][1] = "inference timeout"
        answers["candidate"][5] = "hook did not complete"
        stats = copy.deepcopy(STATS)
        stats["candidate"].update(latency_ms_total=36000, latency_ms_max=31000)
        self.report = build_report(sha(self.cases_bytes), answers, stats)
        self.publish()
        out = self.score("--case-scores")
        cand = out["plans"]["candidate"]
        self.assertEqual(
            (cand["scheduled"], cand["completed"], cand["abstained"]), (6, 3, 3)
        )
        self.assertEqual(
            cand["abstention_reasons"],
            {"inference timeout": 1, BAD_JSON: 1, "hook did not complete": 1},
        )
        self.assertEqual((cand["decision"], cand["exact"], cand["sufficient"], cand["joint"]),
                         (2, 1, 1, 1))
        self.assertEqual(
            (cand["calls"], cand["latency_ms_total"], cand["latency_ms_max"]), (6, 36000, 31000)
        )
        for index in (1, 4, 5):
            entry = out["case_scores"]["candidate"][index]
            self.assertIs(entry["completed"], False)
            self.assertIs(entry["abstained"], True)
            for flag in FLAGS:
                self.assertIs(entry[flag], False)

    def test_hook_deadline_exceeded_is_distinct_abstention_without_guaranteed_call(self):
        answers = copy.deepcopy(ANSWERS)
        answers["candidate"][1] = "inference timeout"
        answers["candidate"][3] = "hook deadline exceeded"
        answers["candidate"][5] = "hook did not complete"
        stats = copy.deepcopy(STATS)
        stats["candidate"].update(calls=4, latency_ms_total=36000, latency_ms_max=31000)
        self.report = build_report(sha(self.cases_bytes), answers, stats)
        self.publish()
        out = self.score("--case-scores")
        cand = out["plans"]["candidate"]
        self.assertEqual(
            cand["abstention_reasons"],
            {"inference timeout": 1, "hook deadline exceeded": 1, BAD_JSON: 1,
             "hook did not complete": 1},
        )
        self.assertEqual(cand["calls"], 4)
        entry = out["case_scores"]["candidate"][3]
        self.assertIs(entry["abstained"], True)
        for flag in FLAGS:
            self.assertIs(entry[flag], False)

    def test_actual_call_stats_are_propagated(self):
        self.publish()
        out = self.score()["plans"]
        for plan, stats in STATS.items():
            for key, value in stats.items():
                self.assertEqual(out[plan][key], value, (plan, key))

    def test_non_ascii_multiline_case_needs_utf8_unescaped_canonical_digest(self):
        self.publish()
        entry = self.score("--case-scores")["case_scores"]["candidate"][5]
        self.assertEqual(entry["id"], "case-unicode")
        self.assertTrue(entry["decision"] and entry["sufficient"])
        # Same artifact digested with ASCII escapes is not the receipt's digest.
        wrong = canonical_digest(
            FINDING_SCHEMA, {"purchase_order_present": True, "quote": ANSWERS["candidate"][5][1]},
            ensure_ascii=True,
        )
        self.assertNotEqual(wrong, self.report["cases"][5]["candidate"]["details"][0]["path"][0]["output_digest"])
        report = copy.deepcopy(self.report)
        path = report["cases"][5]["candidate"]["details"][0]["path"]
        path[0]["output_digest"] = path[1]["input_digest"] = path[1]["output_digest"] = wrong
        self.publish(report_obj=report)
        self.assert_rejected("ascii-escaped digest")


class PrivacyTests(ScorerTestCase):
    def test_default_output_has_no_ids_excerpts_quotes_or_run_ids(self):
        self.publish()
        result = self.run_cli()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assert_no_private_text(result.stdout + result.stderr)
        self.assertNotIn("case_scores", json.loads(result.stdout))

    def test_case_scores_opt_in_has_ids_and_booleans_but_no_text(self):
        self.publish()
        result = self.run_cli("--case-scores")
        self.assertEqual(result.returncode, 0, result.stderr)
        out = json.loads(result.stdout)
        for plan in ("baseline", "candidate"):
            for entry in out["case_scores"][plan]:
                self.assertIsInstance(entry["id"], str)
                for key, value in entry.items():
                    if key != "id":
                        self.assertIsInstance(value, bool, key)
        stdout = result.stdout
        for case in CASES:
            self.assertIn(case[0], stdout)
            self.assertNotIn(case[2], stdout)
            self.assertNotIn(case[4], stdout)
        for text in ("voided", "replacement", "Facture", "commande", "PO-711", "run-baseline"):
            self.assertNotIn(text, stdout)
        self.assertEqual(self.run_cli("--case-scores").stdout, stdout)


class FailClosedTests(ScorerTestCase):
    def tamper(self, label, mutate):
        """Mutate a copy of the report and bind it in the manifest, as a forger could."""
        report = copy.deepcopy(self.report)
        mutate(report)
        self.publish(report_obj=report)
        self.assert_rejected(label)

    def first_detail(self, report, plan="candidate", index=1):
        return report["cases"][index][plan]["details"][0]

    def test_tampered_report_with_stale_manifest_hash(self):
        self.publish()
        data = json.loads(self.report_path.read_text(encoding="utf-8"))
        data["plans"]["candidate"]["calls"] += 1
        self.report_path.write_bytes(dump(data))
        self.assert_rejected()

    def test_incorrect_file_digests_in_manifest(self):
        for key in ("cases_sha256", "rubric_sha256", "report_sha256"):
            with self.subTest(key):
                self.setUp()
                self.publish()
                manifest = copy.deepcopy(self.manifest)
                manifest[key] = "e" * 64
                self.manifest_path.write_bytes(dump(manifest))
                self.assert_rejected(key)

    def test_changed_cases_rubric_or_revision(self):
        self.publish()
        self.cases_path.write_bytes(self.cases_bytes + b"\n")
        self.assert_rejected("cases bytes")
        self.publish()
        self.rubric_path.write_bytes(self.rubric_bytes + b"\n")
        self.assert_rejected("rubric bytes")
        for key in ("baseline_revision", "candidate_revision"):
            self.publish()
            manifest = copy.deepcopy(self.manifest)
            manifest[key] = "a" * 64
            self.manifest_path.write_bytes(dump(manifest))
            self.assert_rejected(key)

    def test_changed_cases_with_matching_manifest_hash_is_unbound_to_report(self):
        cases = copy.deepcopy(self.cases)
        cases[1]["input"]["excerpt"] += " Extra."
        self.manifest["cases_sha256"] = sha(dump(cases))
        self.publish(cases_obj=cases)
        self.assert_rejected()

    def test_changed_rubric_with_matching_manifest_hash_still_scores_that_rubric(self):
        rubric = copy.deepcopy(self.rubric)
        rubric["case-short-adequate"]["sufficient_spans_any"] = ["was issued to the buyer"]
        self.manifest["rubric_sha256"] = sha(dump(rubric))
        self.publish(rubric_obj=rubric)
        entry = self.score("--case-scores")["case_scores"]["candidate"][1]
        self.assertFalse(entry["sufficient"])
        self.assertTrue(entry["decision"])

    def test_bad_manifest_shapes(self):
        self.publish()
        mutations = {
            "uppercase hex": lambda m: m.update(prompt_sha256="D" * 64),
            "short hex": lambda m: m.update(report_sha256="ab"),
            "format": lambda m: m.update(format=2),
            "missing key": lambda m: m.pop("prompt_sha256"),
            "non-string": lambda m: m.update(baseline_revision=7),
        }
        for label, mutate in mutations.items():
            with self.subTest(label):
                manifest = copy.deepcopy(self.manifest)
                mutate(manifest)
                self.manifest_path.write_bytes(dump(manifest))
                self.assert_rejected(label)

    def test_receipt_tampering_even_when_manifest_report_hash_is_updated(self):
        def flip_output(report):
            d = self.first_detail(report)
            d["path"][0]["output_digest"] = "f" * 64

        def unbound_quote(report):
            d = self.first_detail(report)
            ghost = canonical_digest(
                FINDING_SCHEMA, {"purchase_order_present": True, "quote": "text not in source"}
            )
            d["path"][0]["output_digest"] = d["path"][1]["input_digest"] = ghost
            d["path"][1]["output_digest"] = ghost

        def other_source(report):
            d = self.first_detail(report)
            d["path"][0]["input_digest"] = canonical_digest(
                EXCERPT_SCHEMA, {"excerpt": "A different source."}
            )

        def review_changes_artifact(report):
            self.first_detail(report)["path"][1]["output_digest"] = "9" * 64

        def reordered(report):
            d = self.first_detail(report)
            d["path"].reverse()

        def truncated(report):
            self.first_detail(report)["path"].pop()

        def route_changed(report):
            self.first_detail(report)["path"][1]["route"] = {"finish": HOLD}

        def outcome_changed(report):
            self.first_detail(report, "baseline", 2)["observed_outcome"] = HOLD

        def step_renamed(report):
            self.first_detail(report)["path"][1]["step"] = "approve"

        def wrong_schema(report):
            self.first_detail(report)["path"][0]["output_schema"] = EXCERPT_SCHEMA

        def wrong_boolean_digest(report):
            d = self.first_detail(report)
            flipped = canonical_digest(
                FINDING_SCHEMA, {"purchase_order_present": False, "quote": "PO-711 was issued"}
            )
            d["path"][0]["output_digest"] = d["path"][1]["input_digest"] = flipped
            d["path"][1]["output_digest"] = flipped

        cases = {
            "flipped output digest": flip_output,
            "quote not in source": unbound_quote,
            "different source": other_source,
            "review changes artifact": review_changes_artifact,
            "reordered path": reordered,
            "truncated path": truncated,
            "route changed": route_changed,
            "observed outcome changed": outcome_changed,
            "step renamed": step_renamed,
            "output schema": wrong_schema,
            "boolean disagrees with route": wrong_boolean_digest,
        }
        for label, mutate in cases.items():
            with self.subTest(label):
                self.tamper(label, mutate)

    def test_inconsistent_report_counters_and_flags(self):
        def plan_counter(key, delta):
            def mutate(report):
                report["plans"]["candidate"][key] += delta
            return mutate

        def case_counter(report):
            report["cases"][0]["baseline"]["passed"] += 1

        def decision_flag(report):
            d = self.first_detail(report, "baseline", 0)
            d["decision"] = not d["decision"]

        def evidence_flag(report):
            d = self.first_detail(report)
            d["evidence"] = not d["evidence"]

        def mismatched_fields(report):
            self.first_detail(report)["artifact_checks"][0]["mismatched_fields"] = []

        def drop_abstention(report):
            plan = report["plans"]["candidate"]
            plan["abstained"] = 0
            plan["ran"] = plan["runs"]

        def rate(report):
            report["plans"]["baseline"]["pass_rate"] = 1.0

        cases = {
            "decision_passed": plan_counter("decision_passed", 1),
            "evidence_passed": plan_counter("evidence_passed", -1),
            "calls": plan_counter("calls", 1),
            "runs": plan_counter("runs", 1),
            "ran": plan_counter("ran", 1),
            "passed": plan_counter("passed", 1),
            "decision_without_evidence": plan_counter("decision_without_evidence", 1),
            "per-case counter": case_counter,
            "decision flag": decision_flag,
            "evidence flag": evidence_flag,
            "mismatched fields": mismatched_fields,
            "abstention hidden": drop_abstention,
            "rate": rate,
        }
        for label, mutate in cases.items():
            with self.subTest(label):
                self.tamper(label, mutate)

    def test_spoofed_output_schema_text_in_abstention_error_is_refused(self):
        secret = PRIVATE_TEXT[0]
        spoofs = {
            "other schema field set": "invoice-evidence@1: field set mismatch",
            "other revision field set": "invoice-finding@2: field set mismatch",
            "excerpt schema field set": "invoice-excerpt@1: field set mismatch",
            "other field bounded error": "invoice-finding@1.reason: expected bounded String",
            "other type bounded error": "invoice-finding@1.quote: expected bounded Bool",
            "appended free text": "invoice-finding@1: field set mismatch " + secret,
            "prefixed free text": secret + " invoice-finding@1: field set mismatch",
            "trailing newline": "invoice-finding@1: field set mismatch\n",
            "missing field with free text": "invoice-finding@1: missing " + secret,
            "arbitrary schema text": secret + "@1: field set mismatch",
        }
        for label, error in spoofs.items():
            with self.subTest(label):
                def mutate(report, error=error):
                    report["cases"][4]["candidate"]["details"][0]["error"] = error
                self.tamper(label, mutate)

    def publish_raw_report(self, text):
        """Write report text verbatim and bind it in a freshly hashed manifest."""
        self.publish()
        data = text.encode("utf-8")
        self.report_path.write_bytes(data)
        manifest = copy.deepcopy(self.manifest)
        manifest["report_sha256"] = sha(data)
        self.manifest_path.write_bytes(dump(manifest))

    def test_float_or_bool_run_counters_refused_with_freshly_hashed_manifest(self):
        def side(key, value, plan="baseline"):
            def mutate(report):
                report["cases"][0][plan][key] = value
            return mutate

        def summary(key, value, plan="baseline"):
            def mutate(report):
                report["plans"][plan][key] = value
            return mutate

        cases = {
            "side runs float": side("runs", 1.0),
            "side ran float": side("ran", 1.0),
            "side passed float": side("passed", 1.0),
            "side decision_passed float": side("decision_passed", 0.0),
            "side evidence_passed float": side("evidence_passed", 1.0),
            "side runs bool": side("runs", True),
            "side ran bool": side("ran", True),
            "summary runs float": summary("runs", 6.0),
            "summary ran float": summary("ran", 6.0),
            "summary passed float": summary("passed", float(self.report["plans"]["baseline"]["passed"])),
            "summary abstained float": summary("abstained", 0.0),
            "summary failed float": summary("failed", float(self.report["plans"]["baseline"]["failed"])),
            "summary evidence_runs float": summary("evidence_runs", 6.0),
            "summary calls float": summary("calls", 6.0),
            "summary input_tokens float": summary("input_tokens", 600.0),
            "summary runs bool": summary("runs", True, "candidate"),
            "summary abstained bool": summary("abstained", False),
        }
        for label, mutate in cases.items():
            with self.subTest(label):
                self.tamper(label, mutate)

    def test_rounded_fractional_run_counters_refused_with_freshly_hashed_manifest(self):
        self.publish()
        text = dump(self.report).decode("utf-8")
        replacements = {
            "side runs": ('"runs": 1,', '"runs": 1.0000000000000001,'),
            "side ran": ('"ran": 1,', '"ran": 0.9999999999999999,'),
            "side passed": ('"passed": 1,', '"passed": 1.00000000000000001,'),
            "summary runs": ('"runs": 6,', '"runs": 5.9999999999999999,'),
            "summary ran": ('"ran": 6,', '"ran": 6.0000000000000001,'),
            "summary calls": ('"calls": 6,', '"calls": 6.00000000000000001,'),
            "exponent form": ('"runs": 6,', '"runs": 6e0,'),
        }
        for label, (old, new) in replacements.items():
            with self.subTest(label):
                self.assertIn(old, text)
                mutated = text.replace(old, new, 1)
                self.assertNotEqual(mutated, text)
                self.publish_raw_report(mutated)
                self.assert_rejected(label)

    def test_incomplete_or_mismatched_run_shape(self):
        def drop_case(report):
            report["cases"].pop()

        def swap_ids(report):
            a, b = report["cases"][0], report["cases"][1]
            a["id"], b["id"] = b["id"], a["id"]

        def unknown_case(report):
            report["cases"][0]["id"] = "not-a-scheduled-case"

        def duplicate_case(report):
            report["cases"][1] = copy.deepcopy(report["cases"][0])

        def format_one(report):
            report["format"] = 1

        def replay_mode(report):
            report["mode"] = "strict_replay"

        def repeat_two(report):
            report["repeat"] = 2

        def other_cases_hash(report):
            report["cases_sha256"] = "1" * 64

        def other_baseline(report):
            report["baseline_revision"] = "2" * 64

        def other_candidate(report):
            report["candidate_revision"] = "3" * 64

        def missing_plan(report):
            del report["plans"]["baseline"]

        def two_details(report):
            report["cases"][0]["candidate"]["details"].append(
                copy.deepcopy(report["cases"][0]["candidate"]["details"][0])
            )

        def unknown_abstention(report):
            d = report["cases"][4]["candidate"]["details"][0]
            d["error"] = "secret provider text"

        def too_few_max_calls(report):
            report["max_inference_calls"] = 2 * len(CASES) - 1

        def baseline_route_rewritten_to_candidate(report):
            d = self.first_detail(report, "baseline", 0)
            d["path"][1]["route"] = {"finish": HOLD}
            d["observed_outcome"] = HOLD
            d["decision"] = d["passed"] = True
            report["cases"][0]["baseline"]["passed"] = 1
            report["cases"][0]["baseline"]["decision_passed"] = 1
            report["plans"]["baseline"].update(build_plan_report(
                "baseline", [c["baseline"]["details"][0] for c in report["cases"]]
            ))

        def no_calls_with_completed_rows(report):
            report["plans"]["baseline"]["calls"] = 0

        def total_calls_above_max(report):
            report["max_inference_calls"] = 12
            report["plans"]["candidate"]["calls"] = 7

        def max_latency_above_total(report):
            report["plans"]["candidate"]["latency_ms_max"] = 6000

        def total_latency_above_max_times_calls(report):
            report["plans"]["baseline"]["latency_ms_total"] = 1500 * 6 + 1

        def duplicate_run_id_across_plans(report):
            self.first_detail(report, "candidate", 1)["run_id"] = (
                self.first_detail(report, "baseline", 1)["run_id"]
            )

        def lowercase_run_id(report):
            d = self.first_detail(report, "candidate", 1)
            d["run_id"] = d["run_id"].lower()

        def short_run_id(report):
            d = self.first_detail(report, "candidate", 1)
            d["run_id"] = d["run_id"][:-1]

        def non_crockford_run_id(report):
            d = self.first_detail(report, "candidate", 1)
            d["run_id"] = "U" + d["run_id"][1:]

        def overflowing_run_id(report):
            d = self.first_detail(report, "candidate", 1)
            d["run_id"] = "8" + d["run_id"][1:]

        def missing_counted_attempt(report):
            # Five completed rows plus one counted malformed-JSON refusal need six calls.
            report["plans"]["candidate"]["calls"] = 5

        cases = {
            "duplicate run id across plans": duplicate_run_id_across_plans,
            "lowercase run id": lowercase_run_id,
            "short run id": short_run_id,
            "non-Crockford run id": non_crockford_run_id,
            "overflowing run id": overflowing_run_id,
            "missing counted attempt for refusal row": missing_counted_attempt,
            "max latency above total": max_latency_above_total,
            "total latency above max times calls": total_latency_above_max_times_calls,
            "baseline rerouted to candidate hold": baseline_route_rewritten_to_candidate,
            "no calls with completed rows": no_calls_with_completed_rows,
            "total calls above max": total_calls_above_max,
            "max calls below 2N": too_few_max_calls,
            "dropped case": drop_case,
            "swapped ids": swap_ids,
            "unknown case": unknown_case,
            "duplicate case": duplicate_case,
            "format 1": format_one,
            "not live": replay_mode,
            "repeat 2": repeat_two,
            "report cases hash": other_cases_hash,
            "report baseline revision": other_baseline,
            "report candidate revision": other_candidate,
            "missing plan": missing_plan,
            "two details": two_details,
            "free-form abstention text": unknown_abstention,
        }
        for label, mutate in cases.items():
            with self.subTest(label):
                self.tamper(label, mutate)

    def test_rubric_must_cover_scheduled_cases(self):
        rubric = copy.deepcopy(self.rubric)
        del rubric["case-abstains"]
        self.manifest["rubric_sha256"] = sha(dump(rubric))
        self.publish(rubric_obj=rubric)
        self.assert_rejected()

    def test_malformed_span_alternative_rejected_even_after_valid_first(self):
        for bad in (7, "", None):
            with self.subTest(repr(bad)):
                rubric = copy.deepcopy(self.rubric)
                rubric["case-short-adequate"]["sufficient_spans_any"] = ["PO-711 was issued", bad]
                self.manifest["rubric_sha256"] = sha(dump(rubric))
                self.publish(rubric_obj=rubric)
                self.assert_rejected(repr(bad))

    def test_group_equal_to_a_case_id_rejected(self):
        # Fully rebound bundle where the only defect is a case ID that equals a group name.
        renamed = "scope"
        cases = copy.deepcopy(self.cases)
        cases[1]["id"] = renamed
        rubric = {
            (renamed if key == "case-short-adequate" else key): value
            for key, value in copy.deepcopy(self.rubric).items()
        }
        self.assertEqual(rubric[renamed]["group"], "scope")
        cases_sha = sha(dump(cases))
        report = build_report(cases_sha)
        report["cases"][1]["id"] = renamed
        self.manifest["cases_sha256"] = cases_sha
        self.manifest["rubric_sha256"] = sha(dump(rubric))
        self.publish(cases_obj=cases, rubric_obj=rubric, report_obj=report)
        self.assert_rejected()

    def test_unreadable_inputs_and_bad_arguments_fail_without_output(self):
        self.publish()
        self.report_path.write_bytes(b"{not json")
        manifest = copy.deepcopy(self.manifest)
        manifest["report_sha256"] = sha(b"{not json")
        self.manifest_path.write_bytes(dump(manifest))
        self.assert_rejected("malformed report")
        self.report_path.unlink()
        self.assert_rejected("missing report")
        bare = subprocess.run(
            [sys.executable, str(SCRIPT)], capture_output=True, text=True, check=False, timeout=60
        )
        self.assertNotEqual(bare.returncode, 0)
        self.assertEqual(bare.stdout.strip(), "")


if __name__ == "__main__":
    unittest.main()
