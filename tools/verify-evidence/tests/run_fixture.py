#!/usr/bin/env python3
"""Run every case of the evidence-core fixture through verify.py and compare with expected/.

    python3 run_fixture.py --fixture <fixture dir> [--out results.json] [--verifier verify.py]
                           [--container IMAGE [--container-runtime docker]] [--jobs N]

The runner and the expected answers stay on the host; a verifier process sees only verify.py and the
inputs the current case declares (the bundle, the trust file, an earlier note). Without --container the
verifier runs as a subprocess in a temporary directory that holds exactly those files. With --container
it runs in one `docker run --rm --network=none --read-only --user 65532 --cap-drop=ALL
--security-opt=no-new-privileges` per case, with read-only mounts of exactly those files.

Per bundle case the runner compares the process exit status and the exit, classes, counts, payload_states
and resumed of the JSON verdict with expected/<case>.json, checks that the per-row output adds up to the
case's counts, shares and excluded ranges, and runs the text report once. A vector set case runs
`verify.py --check-vectors` on its vector file.

Exit status: 0 only when every case passed and at least one case ran; 1 otherwise. --out holds, per case,
the complete verifier verdict (machine-dependent values replaced by placeholders) and the five-field
projection, in canonical JSON, so two interpreters can be compared byte for byte.
"""
import argparse
import concurrent.futures
import json
import os
import shutil
import subprocess
import sys
import tempfile

KEYS = ("exit", "classes", "counts", "payload_states", "resumed")
VERDICT_KEYS = KEYS + ("schema", "head_size", "origin", "head_signed_at_ns", "head_keys", "witness", "freshness",
                       "backfill_boundary", "consistency", "shares", "rows", "excluded", "limits", "message")
SENTINEL = {"exit": 0, "classes": [], "counts": None, "payload_states": None, "resumed": []}
# the vector sets of fixture.vector_sets: case id -> (selection flags, vectors that must be checked)
VECTOR_SETS = {
    "nodes_digest_vectors": ([], None),
    "gaps_digest_vectors_incl_empty": ([], None),
    "rfc6962_vectors": ([], None),
    "manifest_projection_vectors": ([], None),
    "rfc8032_vectors": (["--vector-prefix", "rfc8032/"], 5),
    "cctv_edge_vectors": (["--vector-exclude-prefix", "rfc8032/"], 94),
}
ED25519_FILE = "inputs/crypto/ed25519-vectors.json"
ED25519_TOTAL = 99
PHRASES_HEAD = (
    "not externally witnessed",
    "freshness is not established",
    "origin and log id are Host-chosen",
    "held as at backfill",
    "signed by the Host's own key",
)
LIMITS_LINE = "maos evidence verifier: limits in force:"


class Runner:
    def __init__(self, fixture, verifier, container, runtime):
        self.fixture = fixture
        self.verifier = verifier
        self.container = container
        self.runtime = runtime

    # ---- one verifier process, seeing only verify.py and the declared inputs ----

    def run(self, verifier_args, declared, extra_out=None):
        """Run verify.py with verifier_args. declared: fixture-relative paths the case lists.

        Returns (exit status, stdout, stderr)."""
        declared = sorted(set(declared))
        if self.container:
            return self._run_container(verifier_args, declared)
        return self._run_subprocess(verifier_args, declared, extra_out)

    def _run_subprocess(self, verifier_args, declared, extra_out):
        root = tempfile.mkdtemp(prefix="evcase-")
        try:
            shutil.copyfile(self.verifier, os.path.join(root, "verify.py"))
            for rel in sorted(declared, key=lambda r: (not os.path.isdir(os.path.join(self.fixture, r)), r)):
                src = os.path.join(self.fixture, rel)
                dst = os.path.join(root, rel)
                if os.path.lexists(dst):
                    continue
                os.makedirs(os.path.dirname(dst), exist_ok=True)
                if os.path.isdir(src):
                    shutil.copytree(src, dst, symlinks=True)
                else:
                    shutil.copyfile(src, dst)
            args = list(verifier_args)
            if extra_out is not None:
                args += ["--rows", os.path.join(root, "rows.out")]
            p = subprocess.run([sys.executable, "-B", "verify.py"] + args, cwd=root, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, timeout=900)
            rows = None
            if extra_out is not None and os.path.exists(os.path.join(root, "rows.out")):
                with open(os.path.join(root, "rows.out"), "rb") as f:
                    rows = f.read().decode("utf-8")
            if extra_out is not None:
                extra_out.append(rows)
                extra_out.append(os.path.exists(os.path.join(root, "rows.out.partial")))
            return p.returncode, p.stdout.decode("utf-8", "replace"), p.stderr.decode("utf-8", "replace")
        finally:
            shutil.rmtree(root, ignore_errors=True)

    def _run_container(self, verifier_args, declared):
        cmd = [self.runtime, "run", "--rm", "--network=none", "--read-only", "--user", "65532", "--cap-drop=ALL",
               "--security-opt=no-new-privileges", "--workdir", "/case",
               "-v", "%s:/verify/verify.py:ro" % self.verifier]
        mounted = []
        for rel in sorted(declared, key=lambda r: (not os.path.isdir(os.path.join(self.fixture, r)), r)):
            if any(rel == m or rel.startswith(m + "/") for m in mounted):
                continue
            mounted.append(rel)
            cmd += ["-v", "%s:/case/%s:ro" % (os.path.join(self.fixture, rel), rel)]
        cmd += [self.container, "python3", "-B", "/verify/verify.py"] + list(verifier_args)
        p = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=900)
        return p.returncode, p.stdout.decode("utf-8", "replace"), p.stderr.decode("utf-8", "replace")


def declared_inputs(case):
    out = list(case["inputs"])
    args = case["args"]
    for flag in ("--trust", "--consistent-with"):
        if flag in args:
            out.append(args[args.index(flag) + 1])
    return out


def load_json(path):
    with open(path, "rb") as f:
        return json.loads(f.read().decode("utf-8"))


def scrub(value, subs):
    """Replace machine-dependent strings (a temporary root, the verifier path) by placeholders."""
    if isinstance(value, str):
        for old, new in subs:
            value = value.replace(old, new)
        return value
    if isinstance(value, list):
        return [scrub(v, subs) for v in value]
    if isinstance(value, dict):
        return dict((k, scrub(v, subs)) for k, v in value.items())
    return value


def percent(num, den):
    return "%d.%04d" % divmod(num * 1000000 // den, 10000)


def check_rows(got, expected, rows_text, rows_partial_left, local):
    """The per-row output must add up to the case's own counts, shares and excluded ranges."""
    problems = []
    counts = expected["counts"]
    judged = counts is not None and expected["exit"] != 2
    if not judged:
        if got.get("rows") is not None or got.get("excluded") is not None:
            problems.append("rows or excluded present although the case has no counts")
        if local and (rows_text is not None or rows_partial_left):
            problems.append("a rows file exists although no verdict with counts was reported")
        return problems
    rows = got.get("rows")
    if not isinstance(rows, dict) or "runs" not in rows or "alone" not in rows or "tail" not in rows:
        return ["rows missing although the root was reproduced"]
    ver = scr = fail = 0
    states = {"original": 0, "held_at_backfill": 0, "replaced": 0, "erased": 0}
    last = -1
    for r in rows["runs"]:
        n = r["last_index"] - r["first_index"] + 1
        if n < 1 or r["first_index"] <= last:
            problems.append("run %s is not a consecutive ascending run" % json.dumps(r))
        last = r["last_index"]
        ver += n
        states[r["payload_state"]] += n
    if rows["tail"] != counts["tail"]:
        problems.append("tail count %r, expected %d" % (rows["tail"], counts["tail"]))
    for r in rows["alone"]:
        if r["verdict"] == "scrubbed":
            scr += 1
            states[r["payload_state"]] += 1
        elif r["verdict"] == "failed":
            fail += 1
            if r["class"] is None:
                problems.append("failed row %s has no class" % r["index"])
        else:
            problems.append("unknown row verdict " + json.dumps(r))
    if (ver, scr, fail) != (counts["verified"], counts["scrubbed"], counts["failed"]):
        problems.append("row output adds up to verified %d scrubbed %d failed %d, expected %d %d %d"
                        % (ver, scr, fail, counts["verified"], counts["scrubbed"], counts["failed"]))
    for k, v in states.items():
        if v != expected["payload_states"][k]:
            problems.append("row output holds %d rows in state %s, expected %d" % (v, k, expected["payload_states"][k]))
    for r in rows["alone"]:
        if r["verdict"] == "verified":
            problems.append("a verified row outside a run: " + json.dumps(r))
    head = sum(counts[k] for k in ("verified", "scrubbed", "failed", "expired", "gap", "unaccounted"))
    if got.get("head_size") != head:
        problems.append("head_size %r, expected %d" % (got.get("head_size"), head))
    good = counts["verified"] + counts["scrubbed"]
    for key, den in (("of_head", head), ("of_accounted", head - counts["gap"] - counts["expired"])):
        s = (got.get("shares") or {}).get(key, "absent")
        want = None if den <= 0 else {"numerator": good, "denominator": den, "percent": percent(good, den)}
        if s != want:
            problems.append("share %s is %s, expected %s" % (key, json.dumps(s), json.dumps(want)))
    totals = {"expired": 0, "gap": 0, "unaccounted": 0}
    previous = -1
    for e in got.get("excluded") or []:
        n = e["last_index"] - e["first_index"] + 1
        if e["first_index"] <= previous:
            problems.append("excluded records are not in leaf order")
        previous = e["last_index"]
        if not e["accepted"]:
            totals["unaccounted"] += n
            if e["class"] is None:
                problems.append("a refused %s record names no class" % e["kind"])
        elif e["kind"] == "gap":
            totals["gap"] += n
        else:
            totals["expired"] += n
            if e["keep_days"] is None or e["now_ns"] is None:
                problems.append("an accepted range lacks its signed keep_days and now_ns")
    for k, v in totals.items():
        if v != counts[k]:
            problems.append("excluded records cover %d %s positions, expected %d" % (v, k, counts[k]))
    if local:
        if rows_text is None:
            problems.append("no rows file although the root was reproduced")
        else:
            lines = [json.loads(x) for x in rows_text.splitlines()]
            if len(lines) != ver + scr + fail + counts["tail"]:
                problems.append("rows file has %d lines, expected %d" % (len(lines), ver + scr + fail + counts["tail"]))
            if [x["index"] for x in lines] != sorted(x["index"] for x in lines):
                problems.append("rows file is not in index order")
            by_index = dict((x["index"], x) for x in lines)
            for r in rows["alone"]:
                if by_index.get(r["index"]) != r:
                    problems.append("rows file line differs from the report for index %s" % r["index"])
            for r in rows["runs"]:
                for i in range(r["first_index"], r["last_index"] + 1):
                    x = by_index.get(i)
                    if x is None or x["verdict"] != "verified" or x["payload_state"] != r["payload_state"]:
                        problems.append("rows file disagrees with run at index %d" % i)
                        break
                if by_index.get(r["first_index"], {}).get("id") != r["first_id"] \
                        or by_index.get(r["last_index"], {}).get("id") != r["last_id"]:
                    problems.append("run ids differ from the rows file")
    return problems


def bundle_case(runner, case, expected, local):
    problems = []
    args = list(case["args"])
    target = case["inputs"][0]
    declared = declared_inputs(case)
    if not os.path.exists(os.path.join(runner.fixture, target)):
        return None, None, ["input missing: " + target]
    extra = [] if local else None
    code, out, err = runner.run(args + ["--json", target], declared, extra)
    try:
        got = json.loads(out)
    except ValueError:
        return None, None, ["no JSON verdict on stdout (exit %d)" % code]
    for k in VERDICT_KEYS:
        if k not in got:
            problems.append("verdict lacks the key " + k)
    if got.get("exit") != code:
        problems.append("JSON exit %r differs from process exit %d" % (got.get("exit"), code))
    if code != expected["exit"]:
        problems.append("process exit %d, expected %d" % (code, expected["exit"]))
    if got.get("schema") != "maos.evidence-verdict.v1":
        problems.append("schema %r" % got.get("schema"))
    observed = dict((k, got.get(k)) for k in KEYS)
    for k in KEYS:
        if k in got and observed[k] != expected[k]:
            problems.append("%s: got %s, expected %s" % (k, json.dumps(observed[k]), json.dumps(expected[k])))
    if got.get("classes") != sorted(set(got.get("classes") or [])):
        problems.append("classes are not unique and sorted")
    if expected["exit"] == 2:
        for k in ("counts", "origin", "head_signed_at_ns", "head_keys", "witness", "freshness", "backfill_boundary",
                  "consistency", "shares", "rows", "excluded"):
            if got.get(k) is not None:
                problems.append("exit 2 verdict carries " + k)
        if got.get("resumed"):
            problems.append("exit 2 verdict carries a resume")
    problems += check_rows(got, expected, extra[0] if extra else None, bool(extra and extra[1]), local)

    # the text report: same exit status, limits first, the lines the contract says are always printed
    tcode, tout, _terr = runner.run(args + [target], declared)
    if tcode != code:
        problems.append("text report exit %d, JSON run exit %d" % (tcode, code))
    if not tout.startswith(LIMITS_LINE):
        problems.append("text report does not begin with the limits in force")
    authenticated = expected["exit"] in (0, 3) or expected["counts"] is not None
    ran_to_end = expected["exit"] != 2
    if authenticated:
        if got.get("head_size") is None or not got.get("head_keys") or got.get("origin") is None:
            problems.append("an authenticated case carries no head size, signing keys or origin")
        if got.get("witness") != "not externally witnessed" or got.get("freshness") != "freshness not established":
            problems.append("JSON verdict lacks the witness or freshness statement")
    if ran_to_end and (authenticated or got.get("head_size") is not None):
        for ph in PHRASES_HEAD:
            if ph not in tout:
                problems.append("text report lacks %r" % ph)
        flagged = "--consistent-with" in args
        want = "consistency with the supplied head" if flagged else \
            "consistency with an auditor-held head was not checked"
        if want not in tout:
            problems.append("text report lacks %r" % want)
        if flagged != (got.get("consistency") not in (None, "not_checked")):
            problems.append("JSON consistency field disagrees with the flag")
        if expected["resumed"] and "continuity resumed at size" not in tout:
            problems.append("text report lacks the resume line")
        if expected["counts"] is None and ("totals:" in tout or "share of" in tout):
            problems.append("text report prints totals or a share without counts")
        if expected["counts"] is not None:
            for needle in ("totals:", "share of head size", "share of the accounted denominator"):
                if needle not in tout:
                    problems.append("text report lacks %r" % needle)
    if expected["exit"] == 2:
        for needle in ("totals:", "continuity resumed", "share of"):
            if needle in tout:
                problems.append("exit 2 text report prints %r" % needle)
    elif not authenticated and got.get("head_size") is None and "head: not authenticated" not in tout:
        problems.append("text report does not say the head was not authenticated")
    for line in tout.splitlines():
        if any(ord(ch) < 32 and ch != "\t" for ch in line) or "\x1b" in line:
            problems.append("text report holds a control character")
            break
    subs = [(runner.fixture, "<fixture>"), (runner.verifier, "<verifier>")]
    return observed, scrub(got, subs), problems


def vector_case(runner, case, expected):
    problems = []
    if expected != SENTINEL:
        problems.append("expected file is not the vector-set sentinel")
    flags, must = VECTOR_SETS[case["id"]]
    target = case["inputs"][0]
    if not os.path.exists(os.path.join(runner.fixture, target)):
        return None, None, ["input missing: " + target]
    code, out, err = runner.run(["--check-vectors", target] + flags, [target])
    try:
        got = json.loads(out)
    except ValueError:
        return None, None, ["no JSON result from the vector check (exit %d)" % code]
    if code != 0 or not got.get("ok"):
        problems.append("vectors failed: %s" % json.dumps(got.get("failed")))
    if got.get("checked", 0) < 1 or (must is not None and got.get("checked") != must):
        problems.append("checked %r vectors, expected %r" % (got.get("checked"), must if must else ">0"))
    result = {"vector_set": True, "checked": got.get("checked"), "ok": bool(got.get("ok")), "failed": got.get("failed")}
    return result, result, problems


def one_case(runner, case, local):
    cid = case["id"]
    try:
        exp_path = os.path.join(runner.fixture, case["expected"])
        if not os.path.exists(exp_path):
            return cid, None, None, ["expected file missing"]
        expected = load_json(exp_path)
        if cid in VECTOR_SETS:
            projection, full, problems = vector_case(runner, case, expected)
        else:
            projection, full, problems = bundle_case(runner, case, expected, local)
    except Exception as e:  # a harness fault is a failed case, never a pass
        return cid, None, None, ["harness error: %s" % type(e).__name__]
    return cid, projection, full, problems


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--fixture", required=True, help="the fixture directory (holds manifest.json)")
    ap.add_argument("--out", help="write the canonical result file here")
    ap.add_argument("--verifier", help="path of verify.py (default: the one above this directory)")
    ap.add_argument("--container", metavar="IMAGE", help="run each case in one container of this image")
    ap.add_argument("--container-runtime", default="docker", help="container runtime binary (default docker)")
    ap.add_argument("--jobs", type=int, default=1, help="cases run at once (default 1)")
    a = ap.parse_args(argv)
    here = os.path.dirname(os.path.abspath(__file__))
    verifier = os.path.abspath(a.verifier) if a.verifier else os.path.join(os.path.dirname(here), "verify.py")
    fixture = os.path.abspath(a.fixture)
    runner = Runner(fixture, verifier, a.container, a.container_runtime)
    local = not a.container

    manifest = load_json(os.path.join(fixture, "manifest.json"))
    cases = manifest["cases"]
    ids = [c["id"] for c in cases]
    failures = []
    if len(set(ids)) != len(ids):
        failures.append("manifest.json lists a case id twice")
    listed = set(os.path.basename(c["expected"])[:-5] for c in cases)
    on_disk = set(n[:-5] for n in os.listdir(os.path.join(fixture, "expected")) if n.endswith(".json"))
    for n in sorted(listed - on_disk):
        failures.append("expected file missing for a listed case: " + n)
    for n in sorted(on_disk - listed):
        failures.append("expected file without a case: " + n)

    jobs = max(1, a.jobs)
    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
        outcomes = list(pool.map(lambda c: one_case(runner, c, local), cases))   # manifest order
    results = {}
    passed = 0
    for cid, projection, full, problems in outcomes:
        results[cid] = {"projection": projection, "verdict": full} if projection is not None else {"error": "no result"}
        if problems:
            failures.extend("%s: %s" % (cid, p) for p in problems)
        else:
            passed += 1

    ed_note = "not run"
    ed_path = os.path.join(fixture, ED25519_FILE)
    if os.path.exists(ed_path):
        code, out, _err = runner.run(["--check-vectors", ED25519_FILE], [ED25519_FILE])
        try:
            got = json.loads(out)
        except ValueError:
            got = {}
        ed_note = "%d of %d" % (got.get("checked", 0) - len(got.get("failed", [])) if got else 0, ED25519_TOTAL)
        if code != 0 or got.get("checked") != ED25519_TOTAL or got.get("failed"):
            failures.append("ed25519 vector file: " + ed_note)
    else:
        failures.append("ed25519 vector file missing")

    total = len(cases)
    if total == 0:
        failures.append("the manifest lists no case")
    if a.out:
        doc = {"cases_run": total, "passed": passed, "results": results}
        with open(a.out, "w", encoding="utf-8", newline="\n") as f:
            f.write(json.dumps(doc, sort_keys=True, separators=(",", ":"), ensure_ascii=True) + "\n")
    print("fixture cases: %d of %d passed" % (passed, total))
    print("ed25519 vectors: %s" % ed_note)
    for line in failures:
        print("FAIL " + line)
    return 0 if not failures and total > 0 and passed == total else 1


if __name__ == "__main__":
    sys.exit(main())
