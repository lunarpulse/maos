#!/usr/bin/env python3
"""Offline scorer for a live format-2 `maos workflow compare` invoice-evidence report.

    score_invoice_evidence.py --cases CASES --rubric RUBRIC --report REPORT \
        --manifest MANIFEST [--case-scores]

Standard library only; no network, no model calls. Prints one JSON object of
aggregate scores per plan (baseline, candidate) and exits 0, or prints a fixed
error line (no paths, text, labels or case IDs) and exits nonzero with no output.

Input validation. The whole bundle is checked before anything is printed:
  * Files are bounded JSON with no duplicate keys or NaN/Infinity. The manifest
    (`format` 1 plus lower-case 64-hex `cases_sha256`, `rubric_sha256`,
    `report_sha256`, `prompt_sha256`, `baseline_revision`, `candidate_revision`)
    must match the SHA-256 of the cases, rubric and report files and the report's
    revisions. The prompt digest is propagated, not verifiable here. The manifest
    is operator-trusted, not a signature.
  * Cases: MAOS comparison cases, each `{"id","input":{"excerpt"},"expect",
    "step_artifacts":[{"step":"extract","fields":{"purchase_order_present",
    "quote"}}]}`, with a bounded excerpt and a gold quote that is a substring of it.
    The rubric maps exactly those IDs to `{"group","sufficient_spans_any"}`; a
    group is one of scope/status/time/distractor, never equal to a case ID, and
    appears in `by_group`. Spans are distinct, nonblank (Rust `str::trim`
    White_Space), all present in the excerpt, and at least one is in the gold
    quote. Excerpts are limited to 400 characters (frozen bundles enforce their
    own tighter limit before inference).
  * Report: format 2, mode live, repeat 1, exact key sets, cases in file order,
    and every summary and per-case counter reconciled with counters re-derived
    from the per-run details.
  * Each completed run needs the ordered extract -> review receipts. The source
    digest is recomputed from the case excerpt. The extracted boolean and quote
    are reconstructed by hashing every bounded contiguous nonblank excerpt
    substring with both booleans against the extract output digest (the digest is
    the SHA-256 of compact UTF-8 JSON `[schema_id, fields]`, fields in lexical
    order); no match rejects the bundle. The review receipt must chain to that
    digest, and its route (`documented` <=> boolean true <=> the ready outcome)
    must agree with the observed outcome. A missing-order run must finish
    `request_order` (baseline) or `hold_for_procurement` (candidate).
  * An abstained run must carry a fixed report error label, a fixed
    `invoice-finding@1` output-schema error (reported as `invalid evidence
    artifact`), or the raw citation error (reported as `invalid citation`). It
    stays in every denominator, earns
    no credit and is counted by reason. Counters must satisfy 2*N <= the report
    cap, completed <= calls <= N per plan, zero calls imply zero tokens/latency,
    and max <= total <= max*calls otherwise.

Metrics: decision = outcome/path/step outcomes match the case; exact = boolean and
quote equal gold; sufficient = boolean equals gold and the quote contains any
rubric span; joint = decision and sufficient; false_ready = ready outcome on a
case whose expected outcome is not ready. `--case-scores` additionally prints
ordered per-case boolean flags with case IDs (private); never quotes or text.
"""
import argparse
import hashlib
import json
import re
import sys

READY = "ready_for_approval"
FINDING = "invoice-finding@1"
MAX_FILE = 4 << 20
MAX_EXCERPT = 400
STEPS = (("extract", "invoice-evidence-extractor", "invoice-excerpt@1"),
         ("review", "invoice-evidence-reviewer", FINDING))
ERRORS = {"provider transport error", "inference timeout", "provider response malformed",
          "rate limited", "incomplete response", "malformed evidence JSON",
          "unknown outcome", "hook did not complete", "hook deadline exceeded"}
STATUS = re.compile(r"provider rejected \(status [0-9]{1,3}\)")
HEX = re.compile(r"[0-9a-f]{64}")
ULID = re.compile(r"[0-7][0-9A-HJKMNP-TV-Z]{25}")
IDENT = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,95}")
GROUPS = ("scope", "status", "time", "distractor")
TERMINAL = {"baseline": "request_order", "candidate": "hold_for_procurement"}
CITATION = "citation must be a nonblank substring of the input source"
ARTIFACT = "invalid evidence artifact"
ARTIFACT_ERRORS = {FINDING + ": expected an object", FINDING + ": field set mismatch",
                   FINDING + ": missing purchase_order_present", FINDING + ": missing quote",
                   FINDING + ".purchase_order_present: expected bounded Bool",
                   FINDING + ".quote: expected bounded String",
                   FINDING + ": artifact exceeds size limit"}
WS = frozenset("\t\n\v\f\r \x85\xa0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007"
               "\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000")
KEYS = ("scheduled", "completed", "decision", "exact", "sufficient", "joint",
        "false_ready", "hold_cases", "abstained")
STATS = ("calls", "input_tokens", "output_tokens", "latency_ms_total", "latency_ms_max")


class Bad(Exception):
    pass


def need(ok):
    if not ok:
        raise Bad


def keys(obj, names):
    need(isinstance(obj, dict) and set(obj) == set(names.split()))
    return obj


def blank(v):
    return all(c in WS for c in v)


def text_of(v, limit=MAX_EXCERPT):
    need(isinstance(v, str) and not blank(v) and len(v) <= limit)
    return v


def ident(v):
    need(isinstance(v, str) and IDENT.fullmatch(v))
    return v


def ident_list(v):
    need(isinstance(v, list) and v)
    return [ident(x) for x in v]


def integer(v):
    need(type(v) is int and v >= 0)
    return v


def pairs(items):
    out = {}
    for key, value in items:
        need(key not in out)
        out[key] = value
    return out


def reject(_):
    raise Bad


def load(path):
    with open(path, "rb") as handle:
        data = handle.read(MAX_FILE + 1)
    need(len(data) <= MAX_FILE)
    return hashlib.sha256(data).hexdigest(), json.loads(
        data.decode("utf-8"), object_pairs_hook=pairs, parse_constant=reject)


def digest(schema, fields):
    return hashlib.sha256(json.dumps([schema, fields], ensure_ascii=False,
                                     separators=(",", ":")).encode()).hexdigest()


def parse_cases(cases, rubric):
    need(isinstance(cases, list) and 1 <= len(cases) <= 1024 and isinstance(rubric, dict))
    parsed = []
    seen = set()
    for raw in cases:
        keys(raw, "id input expect step_artifacts")
        cid = ident(raw["id"])
        need(cid not in seen)
        seen.add(cid)
        excerpt = text_of(keys(raw["input"], "excerpt")["excerpt"])
        expect = raw["expect"]
        need(isinstance(expect, dict) and "outcome" in expect
             and set(expect) <= {"outcome", "path", "step_outcomes"})
        path = ident_list(expect["path"]) if "path" in expect else None
        outcomes = ident_list(expect["step_outcomes"]) if "step_outcomes" in expect else None
        need(outcomes is None or (path is not None and len(path) == len(outcomes)))
        labels = raw["step_artifacts"]
        need(isinstance(labels, list) and len(labels) == 1)
        need(keys(labels[0], "step fields")["step"] == "extract")
        gold = keys(labels[0]["fields"], "purchase_order_present quote")
        need(type(gold["purchase_order_present"]) is bool)
        need(text_of(gold["quote"]) in excerpt)
        spec = keys(rubric.get(cid), "group sufficient_spans_any")
        need(spec["group"] in GROUPS)
        spans = spec["sufficient_spans_any"]
        need(isinstance(spans, list) and 1 <= len(spans) <= 16)
        for span in spans:
            need(text_of(span) in excerpt)
        need(len(set(spans)) == len(spans) and any(s in gold["quote"] for s in spans))
        parsed.append({"id": cid, "text": excerpt, "outcome": ident(expect["outcome"]),
                       "path": path, "step_outcomes": outcomes, "gold": gold,
                       "group": spec["group"], "spans": spans})
    need(len(rubric) == len(parsed) and not {p["group"] for p in parsed} & seen)
    return parsed


def recover(text, targets):
    """Map each target extract digest to (boolean, quote) by hashing excerpt substrings."""
    want = {bytes.fromhex(t) for t in targets}
    found = {}
    if not want:
        return found
    escaped = [json.dumps(c, ensure_ascii=False)[1:-1].encode() for c in text]
    offset = [0]
    visible = [0]
    for part, char in zip(escaped, text):
        offset.append(offset[-1] + len(part))
        visible.append(visible[-1] + (char not in WS))
    raw = b"".join(escaped)
    prefix = b'["' + FINDING.encode() + b'",{"purchase_order_present":'
    bases = [(flag, hashlib.sha256(prefix + flag + b',"quote":"')) for flag in (b"true", b"false")]
    for i in range(len(text)):
        for j in range(i + 1, len(text) + 1):
            if visible[j] == visible[i]:
                continue
            for flag, base in bases:
                h = base.copy()
                h.update(raw[offset[i]:offset[j]])
                h.update(b'"}]')
                if h.digest() in want:
                    want.discard(h.digest())
                    found[h.hexdigest()] = (flag == b"true", text[i:j])
                    if not want:
                        return found
    return found


def parse_detail(case, plan, detail):
    """Validate one run detail. Return (abstain_reason, None) or (None, receipts/outcome)."""
    need(isinstance(detail, dict))
    if "error" in detail:
        keys(detail, "passed error")
        need(detail["passed"] is False and isinstance(detail["error"], str)
             and (detail["error"] in ERRORS or detail["error"] == CITATION
                  or detail["error"] in ARTIFACT_ERRORS or STATUS.fullmatch(detail["error"])))
        error = detail["error"]
        return ("invalid citation" if error == CITATION
                else ARTIFACT if error in ARTIFACT_ERRORS else error), None
    keys(detail, "passed decision observed_outcome path run_id evidence artifact_checks")
    need(isinstance(detail["run_id"], str) and ULID.fullmatch(detail["run_id"]))
    path = detail["path"]
    need(isinstance(path, list) and len(path) == 2)
    for receipt, (step, package, schema) in zip(path, STEPS):
        keys(receipt, "step package version from_step input_schema input_digest "
                      "output_schema output_digest elapsed_ns outcome route")
        need(receipt["step"] == step and receipt["package"] == package
             and receipt["input_schema"] == schema and receipt["output_schema"] == FINDING
             and isinstance(receipt["version"], str) and receipt["version"]
             and HEX.fullmatch(receipt["input_digest"]) and HEX.fullmatch(receipt["output_digest"])
             and isinstance(receipt["outcome"], str))
        integer(receipt["elapsed_ns"])
    first, second = path
    final = detail["observed_outcome"]
    need(first["from_step"] is None and second["from_step"] == "extract"
         and first["outcome"] == "finding_ready" and first["route"] == {"step": "review"}
         and second["outcome"] in ("documented", "missing_order")
         and second["route"] == {"finish": final} and ident(final)
         and (second["outcome"] == "documented") == (final == READY)
         and (final == READY or final == TERMINAL[plan]))
    need(first["input_digest"] == digest("invoice-excerpt@1", {"excerpt": case["text"]}))
    need(second["input_digest"] == second["output_digest"] == first["output_digest"])
    return None, detail


def judge(case, detail, found):
    """Re-derive the verdict for a completed run; check the reported flags."""
    first, second = detail["path"]
    actual, quote = found[first["output_digest"]]
    need((second["outcome"] == "documented") == actual)
    gold = case["gold"]
    steps, outcomes = [first["step"], second["step"]], [first["outcome"], second["outcome"]]
    decision = (detail["observed_outcome"] == case["outcome"]
                and case["path"] in (None, steps) and case["step_outcomes"] in (None, outcomes))
    wrong = [name for name, value in (("purchase_order_present", actual), ("quote", quote))
             if gold[name] != value]
    exact = not wrong
    check = detail["artifact_checks"]
    need(isinstance(check, list) and len(check) == 1)
    keys(check[0], "step visited mismatched_fields")
    need(check[0]["step"] == "extract" and check[0]["visited"] is True
         and isinstance(check[0]["mismatched_fields"], list)
         and sorted(check[0]["mismatched_fields"]) == sorted(wrong))
    need(detail["decision"] is decision and detail["evidence"] is exact
         and detail["passed"] is (decision and exact))
    sufficient = actual == gold["purchase_order_present"] and any(s in quote for s in case["spans"])
    return {"completed": True, "decision": decision, "exact": exact, "sufficient": sufficient,
            "joint": decision and sufficient,
            "false_ready": case["outcome"] != READY and detail["observed_outcome"] == READY}


def metrics(rows):
    out = {"scheduled": len(rows), "abstained": sum(r["reason"] is not None for r in rows),
           "hold_cases": sum(r["hold"] for r in rows)}
    for key in KEYS[1:7]:
        out[key] = sum(r[key] for r in rows)
    return out


def same(actual, expected, count=False):
    need(type(actual) is not bool and actual == expected and (not count or type(actual) is int))


def score(cases, rubric, report, files):
    cases = parse_cases(cases, rubric)
    report = keys(report, "event format mode workflow baseline_revision candidate_revision "
                          "cases_sha256 repeat max_inference_calls plans cases")
    need(report["event"] == "workflow_comparison" and type(report["format"]) is int
         and report["format"] == 2 and report["mode"] == "live"
         and type(report["repeat"]) is int and report["repeat"] == 1)
    ident(report["workflow"])
    need(integer(report["max_inference_calls"]) > 0)
    for name in ("cases_sha256", "baseline_revision", "candidate_revision"):
        need(report[name] == files[name])
    entries = report["cases"]
    need(isinstance(entries, list) and len(entries) == len(cases))
    rows = {"baseline": [], "candidate": []}
    run_ids = set()
    for case, entry in zip(cases, entries):
        keys(entry, "id baseline candidate")
        need(entry["id"] == case["id"])
        parsed = {}
        for plan in rows:
            side = keys(entry[plan], "runs ran passed decision_passed evidence_passed details")
            need(isinstance(side["details"], list) and len(side["details"]) == 1)
            parsed[plan] = (side, *parse_detail(case, plan, side["details"][0]))
            if parsed[plan][2]:
                need(parsed[plan][2]["run_id"] not in run_ids)
                run_ids.add(parsed[plan][2]["run_id"])
        found = recover(case["text"], [d["path"][0]["output_digest"]
                                       for _, reason, d in parsed.values() if d])
        for plan, (side, reason, detail) in parsed.items():
            if reason is None:
                need(detail["path"][0]["output_digest"] in found)
                row = judge(case, detail, found)
                row["reason"] = None
            else:
                row = dict.fromkeys(("completed", "decision", "exact", "sufficient", "joint",
                                     "false_ready"), False)
                row["reason"] = reason
            row.update(id=case["id"], group=case["group"], hold=case["outcome"] != READY)
            passed = row["decision"] and row["exact"]
            for key, value in (("runs", 1), ("ran", row["completed"]), ("passed", passed),
                               ("decision_passed", row["decision"]),
                               ("evidence_passed", row["exact"])):
                same(side[key], int(value), True)
            rows[plan].append(row)
    plans = keys(report["plans"], "baseline candidate")
    result = {}
    for plan, plan_rows in rows.items():
        total = metrics(plan_rows)
        n, ran = len(plan_rows), total["completed"]
        passed = sum(r["decision"] and r["exact"] for r in plan_rows)
        exact = total["exact"]
        summary = keys(plans[plan], "runs ran passed abstained failed pass_rate ran_rate "
                       "decision_passed decision_rate evidence_runs evidence_passed evidence_rate "
                       "decision_without_evidence " + " ".join(STATS))
        for key, value in (
                ("runs", n), ("ran", ran), ("passed", passed), ("abstained", n - ran),
                ("failed", ran - passed), ("pass_rate", passed / n), ("ran_rate", ran / n),
                ("decision_passed", total["decision"]), ("decision_rate", total["decision"] / n),
                ("evidence_runs", n), ("evidence_passed", exact), ("evidence_rate", exact / n),
                ("decision_without_evidence",
                 sum(r["decision"] and not r["exact"] for r in plan_rows))):
            same(summary[key], value, not key.endswith("_rate"))
        for key in STATS:
            integer(summary[key])
        calls, total_ms, max_ms = (summary[k] for k in ("calls", "latency_ms_total", "latency_ms_max"))
        counted = ran + sum(r["reason"] not in (None, "hook did not complete",
                                                "hook deadline exceeded") for r in plan_rows)
        need(2 * n <= report["max_inference_calls"] and counted <= calls <= n)
        if calls:
            need(max_ms <= total_ms <= max_ms * calls)
        else:
            need(not (total_ms or max_ms or summary["input_tokens"] or summary["output_tokens"]))
        reasons = {}
        for row in plan_rows:
            if row["reason"]:
                reasons[row["reason"]] = reasons.get(row["reason"], 0) + 1
        groups = sorted({r["group"] for r in plan_rows})
        result[plan] = dict(total, abstention_reasons=reasons,
                            **{k: summary[k] for k in STATS},
                            by_group={g: metrics([r for r in plan_rows if r["group"] == g])
                                      for g in groups})
    return result, rows


def run(args):
    hashes = {}
    docs = {}
    for name in ("cases", "rubric", "report", "manifest"):
        hashes[name], docs[name] = load(getattr(args, name))
    manifest = keys(docs["manifest"], "format cases_sha256 rubric_sha256 report_sha256 "
                                      "prompt_sha256 baseline_revision candidate_revision")
    need(type(manifest["format"]) is int and manifest["format"] == 1)
    for key, value in manifest.items():
        need(key == "format" or (isinstance(value, str) and HEX.fullmatch(value)))
    for name in ("cases", "rubric", "report"):
        need(manifest[name + "_sha256"] == hashes[name])
    plans, rows = score(docs["cases"], docs["rubric"], docs["report"], manifest)
    out = {"cases_sha256": manifest["cases_sha256"], "rubric_sha256": manifest["rubric_sha256"],
           "report_sha256": manifest["report_sha256"], "prompt_sha256": manifest["prompt_sha256"],
           "baseline_revision": manifest["baseline_revision"],
           "candidate_revision": manifest["candidate_revision"], "plans": plans}
    if args.case_scores:
        flags = ("completed", "decision", "exact", "sufficient", "joint", "false_ready")
        out["case_scores"] = {
            plan: [dict({k: r[k] for k in flags}, id=r["id"], abstained=r["reason"] is not None)
                   for r in plan_rows] for plan, plan_rows in rows.items()}
    return json.dumps(out, sort_keys=True, separators=(",", ":"))


class Parser(argparse.ArgumentParser):
    def error(self, message):
        sys.stderr.write("error: invalid arguments\n")
        sys.exit(2)


def main(argv=None):
    parser = Parser(description="Score invoice-evidence live comparison reports offline.",
                    allow_abbrev=False)
    for name in ("cases", "rubric", "report", "manifest"):
        parser.add_argument("--" + name, required=True)
    parser.add_argument("--case-scores", action="store_true",
                        help="also print ordered per-case flags with case IDs (private)")
    args = parser.parse_args(argv)
    try:
        output = run(args)
    except Exception:
        sys.stderr.write("error: invalid evidence bundle\n")
        return 1
    print(output)
    return 0


if __name__ == "__main__":
    sys.exit(main())
