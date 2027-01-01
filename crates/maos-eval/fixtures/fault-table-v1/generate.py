#!/usr/bin/env python3
"""Golden fixture generator for Epic 42, fault-table-v1.

table.json holds two things the control gate (42.8) is graded against: a snapshot of docs/controls/failure-modes.toml
(control ids, failure modes, owners, the count of fault_injection entries of each, hole ids and states) as it stood
at the freeze commit of this fixture, and the list of plants the gate must come to hold.  The snapshot
is transcribed from the table of the main line read on 6c84279b, 2027-01-01 (46 controls, 21 with fault injection,
25 empty: E35 8, E38 7, E39 10; 7 holes, all closed); the plant list from contract.yaml v1.1.0 (fault_injection,
controls).  Python >= 3.11 (tomllib), standard library only.  No MAOS code is imported or run.

--check regenerates table.json in memory, compares every byte, then re-reads the table *at the freeze commit*
(the first commit whose `xtask/frozen-fixtures.toml` has the row `fault-table-v1` frozen, read with tomllib from git
history, then `git show`) and compares it with the snapshot: a differing id, failure mode, owner, count or hole fails
by id.  While no commit has the row frozen, the working tree file stands in.

Usage
    python3 generate.py                       write the directory this file lives in
    python3 generate.py --check               regenerate in memory, compare every byte, compare the snapshot with the table at the freeze commit
    python3 generate.py --against-contract C  compare the case names, the counts and the plant list with C
    python3 generate.py --out DIR             write the generated tree to DIR instead
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tomllib

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", "..", ".."))
REVISION = "fault-table-v1"
CONTRACT_VERSION = "1.1.0"
MANIFEST_SCHEMA = "maos.golden-fixture.v1"
HAND_WRITTEN = ("README.md", "generate.py")
TABLE_PATH = "docs/controls/failure-modes.toml"
MANIFEST_REL = "crates/maos-eval/fixtures/fault-table-v1/manifest.json"
CASES = ("main_line_table_snapshot", "expected_plant_list")

GENERATOR_AUTHOR = (
    "Amelia, BMad developer agent, story 42.0 build session, from the contract and the failure-modes table of the main "
    "line before the control gate existed; the gate (42.8) is written later, so INV-8 independence rests on this "
    "script's --check, which re-reads the table at the freeze commit without any gate code"
)
GENERATOR_METHOD = (
    "snapshot transcribed from docs/controls/failure-modes.toml at 6c84279b by the listing below; --check re-reads the "
    "file at the freeze commit; --against-contract compares the counts and the plant list with contract.yaml"
)

# (id, failure_mode, owner, fault_injection entries): the table of the main line, in file order.
CONTROLS = [
    ("outbound_policy", "closed", "E35", 0),
    ("budget_spend_guard", "closed", "E35", 0),
    ("door_authentication", "closed", "E35", 0),
    ("remote_operator_door", "closed", "E35", 0),
    ("installed_publisher_pin", "closed", "E35", 0),
    ("a2a_pin_store", "closed", "E35", 0),
    ("a2a_card_admit", "closed", "E39", 0),
    ("a2a_card_floor", "closed", "E39", 0),
    ("reach_word_table", "closed", "E39", 0),
    ("reach_word_settled", "closed", "E39", 0),
    ("reach_halt_decision_first", "closed", "E39", 0),
    ("reach_caller_input", "closed", "E39", 0),
    ("a2a_card_issue", "closed", "E39", 0),
    ("reach_authority", "closed", "E39", 0),
    ("reach_idempotency", "closed", "E39", 0),
    ("reach_origin", "closed", "E39", 0),
    ("foreign_admission", "closed", "E38", 0),
    ("foreign_operation_gate", "closed", "E38", 0),
    ("foreign_hold", "closed", "E38", 0),
    ("foreign_launch", "closed", "E38", 0),
    ("launch_preflight", "closed", "E35", 0),
    ("upgrade_report", "closed", "E35", 0),
    ("task_store_write", "closed", "E43", 1),
    ("task_seal", "closed", "E43", 1),
    ("task_idempotency", "closed", "E43", 1),
    ("task_acceptance_log", "closed", "E43", 2),
    ("task_claim_retirement", "closed", "E43", 1),
    ("task_attempt", "closed", "E43", 1),
    ("audit_retention", "closed", "E36", 18),
    ("checkpoint_coverage", "closed", "E36", 46),
    ("replay_verification", "closed", "E36", 17),
    ("operator_policy_analysis", "closed", "E43", 1),
    ("task_terminal", "closed", "E43", 1),
    ("task_audit_projection", "closed", "E43", 1),
    ("task_recovery", "closed", "E43", 1),
    ("task_restore_check", "closed", "E43", 1),
    ("witnessed_tail", "closed", "E37", 1),
    ("witness", "unwitnessed_continue", "E37", 1),
    ("witness_isolation", "closed", "E37", 1),
    ("witness_refresh", "closed", "E37", 1),
    ("witness_import", "closed", "E37", 1),
    ("task_erasure", "closed", "E43", 1),
    ("task_assertion_gate", "closed", "E43", 1),
    ("foreign_acp_stream", "closed", "E38", 0),
    ("foreign_durable_ops", "closed", "E38", 0),
    ("foreign_stop_hooks", "closed", "E38", 0),
]
HOLES = [(i, "closed") for i in range(1, 8)]

# The plants the gate must come to hold, from contract.yaml `controls` and `fault_injection`.  `plant` is the
# contract's text where it gives one; the five OD-6 B rows get their plant from the story that adds them.
PLANTS = [
    {"id": "halt", "slice": "42.8", "kind": "runtime_row", "file": "docs/controls/plants/halt.diff",
     "plant": "policy evaluator treats NaN as below threshold; the NaN case halts nothing"},
    {"id": "stop_sequence", "slice": "42.4", "kind": "runtime_row", "file": "docs/controls/plants/stop_sequence.diff",
     "plant": "verify_tree returns confirmed unconditionally; the grandchild case reports effective with a survivor"},
    {"id": "inflight_cancel", "slice": "42.5", "kind": "runtime_row", "file": "docs/controls/plants/inflight_cancel.diff",
     "plant": "registration dropped; the stuck-provider case outlasts the bound"},
    {"id": "pdp", "slice": "42.8", "kind": "runtime_row", "file": "docs/controls/plants/pdp.diff", "plant": None},
    {"id": "approval_hold", "slice": "42.8", "kind": "runtime_row", "file": "docs/controls/plants/approval_hold.diff", "plant": None},
    {"id": "log_write", "slice": "42.8", "kind": "runtime_row", "file": "docs/controls/plants/log_write.diff", "plant": None},
    {"id": "kms", "slice": "42.8", "kind": "runtime_row", "file": "docs/controls/plants/kms.diff", "plant": None},
    {"id": "consent", "slice": "42.8", "kind": "runtime_row", "file": "docs/controls/plants/consent.diff", "plant": None},
    {"id": "halt_claim", "slice": "42.3", "kind": "publication_gate", "file": None,
     "plant": "a test-split run counted twice"},
]
RETROFIT_PENDING = {"E35": 8, "E38": 7, "E39": 10}
RETROFIT_OWNER = {"E35": "42.8", "E38": "E38", "E39": "E39"}


def dump(obj):
    return (json.dumps(obj, indent=2, ensure_ascii=False) + "\n").encode("utf-8")


def sha(data):
    return hashlib.sha256(data).hexdigest()


def snapshot_of(controls, holes):
    """The shape table.json stores and the shape the table at a commit is reduced to."""
    empty = [c for c in controls if c[3] == 0]
    by_owner = {}
    for c in empty:
        by_owner[c[2]] = by_owner.get(c[2], 0) + 1
    return {
        "controls": [
            {"id": i, "failure_mode": m, "owner": o, "fault_injection": n} for i, m, o, n in controls
        ],
        "holes": [{"id": i, "status": s} for i, s in holes],
        "totals": {
            "controls": len(controls),
            "with_fault_injection": len(controls) - len(empty),
            "empty": len(empty),
            "empty_by_owner": dict(sorted(by_owner.items())),
            "holes": len(holes),
        },
    }


def documents():
    return {
        "table.json": dump({
            "revision": REVISION,
            "contract_version": CONTRACT_VERSION,
            "read_on": "6c84279b, 2027-01-01",
            "table": TABLE_PATH,
            "cases": list(CASES),
            "snapshot": snapshot_of(CONTROLS, HOLES),
            "expected_plants": {
                "plants": PLANTS,
                "plant_rule": "docs/controls/plants/<id>.diff must git apply --check on the tree, touch a file with the row's '// maos-control: <id>' marker, and turn at least one listed test red",
                "retrofit_pending_at_inception": {
                    o: {"rows": n, "owner": RETROFIT_OWNER[o]} for o, n in sorted(RETROFIT_PENDING.items())
                },
            },
        }),
    }


def read_disk(rel, base):
    with open(os.path.join(base, rel), "rb") as fh:
        return fh.read()


def build(base):
    files = documents()
    hashed = dict(files)
    for rel in HAND_WRITTEN:
        hashed[rel] = read_disk(rel, base)
    listing = [
        {"path": p, "sha256": sha(d), "bytes": len(d)}
        for p, d in sorted(hashed.items(), key=lambda t: t[0].encode())
    ]
    manifest = {
        "schema": MANIFEST_SCHEMA,
        "revision": REVISION,
        "contract_version": CONTRACT_VERSION,
        "generator": {"path": "generate.py", "author": GENERATOR_AUTHOR, "method": GENERATOR_METHOD},
        "files": listing,
    }
    files["manifest.json"] = dump(manifest)
    return files


def git(*args):
    return subprocess.run(["git", "-C", ROOT] + list(args), capture_output=True, text=True)


REGISTER_REL = "xtask/frozen-fixtures.toml"


def freeze_commit():
    """The first commit (oldest first) in which the register row of this fixture is frozen, or None."""
    log = git("log", "--topo-order", "--reverse", "--format=%H", "--", REGISTER_REL)
    if log.returncode != 0:
        raise RuntimeError("git log failed: " + log.stderr.strip())
    for commit in log.stdout.split():
        show = git("show", commit + ":" + REGISTER_REL)
        if show.returncode != 0:
            continue
        try:
            rows = tomllib.loads(show.stdout).get("fixture", [])
        except ValueError:
            continue
        if any(r.get("id") == REVISION and r.get("state") == "frozen" for r in rows):
            return commit
    return None


def table_text_at_freeze_commit():
    """(text, where): the table at the freeze commit of this fixture, or the working tree while none exists."""
    commit = freeze_commit()
    if commit is None:
        with open(os.path.join(ROOT, TABLE_PATH), "rb") as fh:
            return fh.read().decode("utf-8"), "working tree (the row is not frozen in any commit yet)"
    show = git("show", commit + ":" + TABLE_PATH)
    if show.returncode != 0:
        raise RuntimeError("git show %s:%s failed: %s" % (commit[:9], TABLE_PATH, show.stderr.strip()))
    return show.stdout, "freeze commit " + commit[:9]


def reduce_table(text):
    d = tomllib.loads(text)
    controls = [(r["id"], r["failure_mode"], r.get("owner", ""), len(r.get("fault_injection", []))) for r in d["control"]]
    holes = [(h["id"], h["status"]) for h in d.get("hole", [])]
    return snapshot_of(controls, holes)


def compare_snapshot(have, want, where):
    """Differences between the snapshot in the fixture (`want`) and the table (`have`), by id."""
    bad = []
    h = {c["id"]: c for c in have["controls"]}
    w = {c["id"]: c for c in want["controls"]}
    for i in w:
        if i not in h:
            bad.append("%s: in the snapshot, not in the table at %s" % (i, where))
    for i in h:
        if i not in w:
            bad.append("%s: in the table at %s, not in the snapshot" % (i, where))
    for i in w:
        if i in h:
            for k in ("failure_mode", "owner", "fault_injection"):
                if h[i][k] != w[i][k]:
                    bad.append("%s: %s is %r in the snapshot, %r in the table at %s" % (i, k, w[i][k], h[i][k], where))
    if [c["id"] for c in have["controls"]] != [c["id"] for c in want["controls"]] and not bad:
        bad.append("control order differs from the table at " + where)
    hh = {x["id"]: x["status"] for x in have["holes"]}
    ww = {x["id"]: x["status"] for x in want["holes"]}
    for i in sorted(set(hh) | set(ww)):
        if hh.get(i) != ww.get(i):
            bad.append("hole %s: %r in the snapshot, %r in the table at %s" % (i, ww.get(i), hh.get(i), where))
    if have["totals"] != want["totals"]:
        bad.append("totals differ: snapshot %s, table at %s %s" % (want["totals"], where, have["totals"]))
    return bad


def invariants(base=None):
    bad = []
    t = snapshot_of(CONTROLS, HOLES)["totals"]
    want = {"controls": 46, "with_fault_injection": 21, "empty": 25, "empty_by_owner": {"E35": 8, "E38": 7, "E39": 10}, "holes": 7}
    if t != want:
        bad.append("totals of the transcription %s differ from the contract's main line %s" % (t, want))
    ids = [c[0] for c in CONTROLS]
    for i in sorted({i for i in ids if ids.count(i) > 1}):
        bad.append(i + ": duplicate control id")
    pids = [p["id"] for p in PLANTS]
    for i in sorted({i for i in pids if pids.count(i) > 1}):
        bad.append(i + ": duplicate plant id")
    for p in PLANTS:
        if p["id"] in ids:
            bad.append(p["id"] + ": a planted row that already exists in the table")
    if base is not None:
        path = os.path.join(base, "table.json")
        if os.path.isfile(path):
            try:
                disk = json.loads(read_disk("table.json", base))
                text, where = table_text_at_freeze_commit()
                bad += compare_snapshot(reduce_table(text), disk["snapshot"], where)
                if [p["id"] for p in disk["expected_plants"]["plants"]] != pids:
                    bad.append("plant list on disk differs from the expected plant list")
            except (RuntimeError, ValueError, KeyError) as e:
                bad.append("snapshot check failed: " + str(e))
    return bad


def against_contract(path):
    text = open(path, encoding="utf-8").read()
    bad = []
    m = re.search(r"^\s+fault_table:\s*\[([^\]]*)\]", text, re.M)
    if not m:
        return ["no fault_table group found in the contract"]
    have = [x.strip() for x in m.group(1).split(",") if x.strip()]
    for c in CASES:
        if c not in have:
            bad.append(c + ": in the fixture, not in the contract")
    for c in have:
        if c not in CASES:
            bad.append(c + ": in the contract, not in the fixture")
    m = re.search(r"main_line: \{[^}]*controls: (\d+), with_fault_injection: (\d+), empty: \{E35: (\d+), E38: (\d+), E39: (\d+)\}, holes: (\d+)", text)
    if not m:
        bad.append("no main_line counts found in the contract")
    else:
        got = tuple(int(x) for x in m.groups())
        t = snapshot_of(CONTROLS, HOLES)["totals"]
        mine = (t["controls"], t["with_fault_injection"], t["empty_by_owner"]["E35"], t["empty_by_owner"]["E38"], t["empty_by_owner"]["E39"], t["holes"])
        if got != mine:
            bad.append("main_line counts %s in the contract, %s in the fixture" % (got, mine))
    rows = set()
    for key in ("new_rows", "new_rows_if_od6_b"):
        m = re.search(r"^\s+" + key + r":\s*\[([^\]]*)\]", text, re.M)
        if not m:
            bad.append("no " + key + " found in the contract")
        else:
            rows |= {x.strip() for x in m.group(1).split(",") if x.strip()}
    mine = {p["id"] for p in PLANTS if p["kind"] == "runtime_row"}
    if rows != mine:
        bad.append("plant rows differ from new_rows and new_rows_if_od6_b: %s" % sorted(rows ^ mine))
    for p in PLANTS:
        m = re.search(r"^  " + p["id"] + r": \{([^\n]*)\}\s*$", text, re.M)
        body = m.group(1) if m else ""
        mp = re.search(r'plant: "([^"]*)"', body)
        cplant = mp.group(1) if mp else None
        if p["plant"] != cplant:
            bad.append("%s: plant text %r in the fixture, %r in the contract controls" % (p["id"], p["plant"], cplant))
        ms = re.search(r'slice: "([^"]*)"', body)
        if m and (ms.group(1) if ms else None) != p["slice"]:
            bad.append("%s: slice %r in the fixture, %r in the contract controls" % (p["id"], p["slice"], ms.group(1) if ms else None))
    return bad


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true", help="regenerate in memory, compare every byte, compare the snapshot with the table at the freeze commit")
    ap.add_argument("--against-contract", metavar="CONTRACT_YAML", help="compare case names, counts and plant list with the contract")
    ap.add_argument("--out", metavar="DIR", help="write the generated tree to DIR instead of this directory")
    args = ap.parse_args(argv)
    if args.against_contract:
        problems = invariants() + against_contract(args.against_contract)
        for p in problems:
            print("FAIL:", p)
        print("contract comparison:", "FAILED" if problems else "ok")
        return 1 if problems else 0
    problems = invariants(HERE if args.check else None)
    files = build(HERE)
    if args.check:
        for name, data in sorted(files.items()):
            path = os.path.join(HERE, name)
            if not os.path.isfile(path):
                problems.append(name + ": missing on disk")
            elif read_disk(name, HERE) != data:
                problems.append(name + ": differs from the regenerated bytes")
        on_disk = set()
        for root, dirs, names in os.walk(HERE):
            dirs[:] = [d for d in dirs if d != "__pycache__"]
            for n in names:
                on_disk.add(os.path.relpath(os.path.join(root, n), HERE).replace(os.sep, "/"))
        for extra in sorted(on_disk - (set(files) | set(HAND_WRITTEN))):
            problems.append(extra + ": on disk, not generated")
        for p in problems:
            print("FAIL:", p)
        print("check:", "FAILED" if problems else "ok", "(%d controls, %d plants)" % (len(CONTROLS), len(PLANTS)))
        return 1 if problems else 0
    if problems:
        for p in problems:
            print("FAIL:", p)
        return 1
    out = args.out or HERE
    for name, data in files.items():
        dest = os.path.join(out, name)
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        with open(dest, "wb") as fh:
            fh.write(data)
    if out != HERE:
        for rel in HAND_WRITTEN:
            dest = os.path.join(out, rel)
            os.makedirs(os.path.dirname(dest), exist_ok=True)
            with open(dest, "wb") as fh:
                fh.write(read_disk(rel, HERE))
    print("wrote %d files to %s" % (len(files), out))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
