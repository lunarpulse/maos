#!/usr/bin/env python3
"""Second reader of the expected outcomes of task-crash-v1.

It derives each case's permitted outcomes and delivery count from the design's crash table
(section 9a, "Expected outcomes and deliveries", and the prose of the section 9 matrix) and compares
them with cases.json. It does not import, open or read generate.py: the fixture's outcome code and this
script are two independent readings of the same design text, so a transcription slip in one of them
fails here. Standard library only.

Usage (cwd = the repository root, as the register runs it):
    python3 crates/maos-eval/fixtures/task-crash-v1/tests/second_reader.py [--design FILE] [--fixture DIR]
Exit 0 when the two agree, 1 otherwise.
"""
from __future__ import annotations

import sys

sys.dont_write_bytecode = True

import argparse
import glob
import json
import os
import re

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_FIXTURE = os.path.dirname(HERE)
DESIGN_GLOB = ("_bmad-output/initiative-proven-composable-host/tickets/epic-43-*/arch-epic-*/"
               "arch-epic-epic-43-*.md")


def find_design(explicit):
    if explicit:
        return explicit
    root = DEFAULT_FIXTURE
    for _ in range(4):
        root = os.path.dirname(root)  # task-crash-v1 -> fixtures -> maos-eval -> crates -> repo root
    hits = glob.glob(os.path.join(root, DESIGN_GLOB))
    if len(hits) != 1:
        sys.exit("cannot find the design document (pass --design): " + str(hits))
    return hits[0]


def cells(line):
    parts = [c.strip() for c in line.strip().strip("|").split("|")]
    return parts


def read_design(path):
    text = open(path, encoding="utf-8").read().split("\n")
    table = []  # (entry id, label or None, outcomes, optional, deliveries)
    matrix = {}  # case -> prose of "restart does" and "caller sees"
    in_9a = False
    for line in text:
        if line.startswith("### 9a."):
            in_9a = True
            continue
        if in_9a and line.startswith("#"):
            in_9a = False
        if in_9a and line.startswith("| K"):
            c = cells(line)
            table.append(c)
        elif line.startswith("| K") and not in_9a:
            c = cells(line)
            if len(c) >= 6 and re.fullmatch(r"K\d\d", c[0]):
                matrix[c[0]] = " ".join(c[3:5])
    return table, matrix


def parse_table(rows):
    expected = {}  # (entry id, label or None) -> (set or None, optional, deliveries or None)
    for c in rows:
        key, outcomes, deliveries = c[0], c[1], c[2]
        label = None
        if "@" in key:
            key, label = key.split("@", 1)
        if outcomes == "none":
            expected[(key, label)] = (None, False, None)
            continue
        optional = outcomes.endswith("(optional)")
        outcomes = outcomes.replace("(optional)", "").strip()
        expected[(key, label)] = ({o.strip() for o in outcomes.split(",")}, optional, int(deliveries))
    return expected


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--design")
    ap.add_argument("--fixture", default=DEFAULT_FIXTURE)
    args = ap.parse_args(argv)
    table, matrix = read_design(find_design(args.design))
    expected = parse_table(table)
    cases = json.load(open(os.path.join(args.fixture, "cases.json"), encoding="utf-8"))["entries"]
    bad = []
    seen = set()
    for e in cases:
        if e["grading"] == "observations_only":
            if (e["id"], None) not in expected or expected[(e["id"], None)][0] is not None:
                bad.append(e["id"] + ": the design table does not say `none` for an observation-only case")
            seen.add((e["id"], None))
            continue
        for t in e["tasks"]:
            key = (e["id"], t["label"] if (e["id"], t["label"]) in expected else None)
            if key not in expected:
                bad.append("%s@%s: not in the design table" % (e["id"], t["label"]))
                continue
            seen.add(key)
            outcomes, optional, deliveries = expected[key]
            if outcomes is None:
                bad.append(e["id"] + ": the design says none, the fixture has a task")
                continue
            if set(t["permitted"]) != outcomes:
                bad.append("%s@%s: permitted %s, design %s" % (e["id"], t["label"], sorted(t["permitted"]), sorted(outcomes)))
            if t["required"] == optional:
                bad.append("%s@%s: required=%s, design optional=%s" % (e["id"], t["label"], t["required"], optional))
            if t["deliveries"] != deliveries or t["attempts"] != deliveries:
                bad.append("%s@%s: deliveries %s attempts %s, design %s" % (e["id"], t["label"], t["deliveries"], t["attempts"], deliveries))
    for key in expected:
        if key not in seen:
            bad.append("%s%s: in the design table, not in the fixture" % (key[0], "@" + key[1] if key[1] else ""))
    # The prose of the matrix: a code it names must be permitted for the case; `never <code>` must not be.
    universe = {"completed", "halted", "orphaned"}
    for outcomes, _, _ in expected.values():
        for o in outcomes or ():
            if o.startswith("failed:"):
                universe.add(o[len("failed:"):])
    by_case = {}
    for (key, _), (outcomes, _, _) in expected.items():
        by_case.setdefault(key.split("/")[0], set()).update(outcomes or ())
    for case, prose in sorted(matrix.items()):
        allowed = by_case.get(case, set())
        for m in re.finditer(r"(never )?`([a-z_]+)`", prose):
            token = m.group(2)
            if token not in universe:
                continue
            code = token if token in ("completed", "halted", "orphaned") else "failed:" + token
            if m.group(1):
                if code in allowed:
                    bad.append("%s: the matrix says never `%s` and the table permits it" % (case, token))
            elif code not in allowed and not re.search(r"as K\d\d", prose):
                bad.append("%s: the matrix names `%s` and the table does not permit it" % (case, token))
    for p in bad:
        print("FAIL:", p)
    print("second reader:", "FAILED" if bad else "ok", "(%d fixture entries, %d table rows)" % (len(cases), len(expected)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
