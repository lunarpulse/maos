#!/usr/bin/env python3
"""Golden fixture generator for Epic 42, stop-bound-v1.

The scenario table below is the only source of scenarios.json and of manifest.json.  It is written from
contract.yaml v1.1.0 of _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/
arch-epic-epic-42-measured-oversight-halt-and-stop/ (sections stop, harness, fixture) and the design's stop
verdict words, with the operator decisions of 2027-01-01 applied: a restart after a mid-stop Host death kills the
recorded survivors before it writes `recovered` (that scenario expects survivors 0), and the `no_pidfd` scenario
freezes the verdict only.  Python >= 3.9, standard library only.  No MAOS code is imported or run: this script is
the second reader of the fixture (--check), so a fault in the stop sequence or its harness cannot also hide a
fault in the fixture.

The fixture freezes what a stop must leave behind, never how fast: no scenario carries a latency, duration,
deadline or budget, and --check refuses any.

Usage
    python3 generate.py                       write the directory this file lives in
    python3 generate.py --check               regenerate in memory, compare every byte, check invariants
    python3 generate.py --against-contract C  compare the scenario ids with fixture.case_groups.stop_scenarios of C
    python3 generate.py --out DIR             write the generated tree to DIR instead
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REVISION = "stop-bound-v1"
CONTRACT_VERSION = "1.1.0"
MANIFEST_SCHEMA = "maos.golden-fixture.v1"
HAND_WRITTEN = ("README.md", "generate.py")  # hashed from disk, never generated
GENERATED = ("scenarios.json",)

GENERATOR_AUTHOR = (
    "Amelia, BMad developer agent, story 42.0 build session, from the contract and the design before any stop "
    "sequence or harness existed; the stop sequence (42.4) and the harness (42.6) are written later, so INV-8 "
    "independence rests on this script's --check, which re-reads the fixture without any Host code"
)
GENERATOR_METHOD = (
    "scenario table below transcribed from contract.yaml v1.1.0 (stop, harness, fixture.case_groups.stop_scenarios); "
    "--against-contract compares the ids with the contract text so a transcription slip fails"
)

VERDICTS = ("effective", "incomplete", "recovered")
TRIGGERS = {
    "door_stop": "maosctl stop for a Spirit, sent to the operator door",
    "budget_denial": "a budget denial at egress calls the one stop function",
    "quarantine": "a registry quarantine calls the one stop function",
}
LOADS = {
    "L1": "an idle Host",
    "L2": "eight Spirits, each with four calls in flight, with log appends at the E36 harness rate",
}
ALL_TRIGGERS = ["door_stop", "budget_denial", "quarantine"]
BOTH_LOADS = ["L1", "L2"]

OBSERVABLES = {
    "verdict": "one of effective, incomplete, recovered; `ambiguous` is never a verdict",
    "survivors": "count of processes of the target's tree alive after the verdict, read from outside by cgroup, group, container inspect or ps; null where the scenario does not claim it",
    "arrivals_after_verdict": "count of effects that reach the harness sink after the verdict or in the quiet window after it; null where the scenario does not claim it",
    "reason": "the named unconfirmed step; present only when the verdict is incomplete",
}
QUIET_WINDOW = "after the verdict the harness keeps the sink open for a quiet window and counts every arrival in it"


def scenario(sid, cls, hostile, observable, triggers=None, loads=None, setup=None):
    return {
        "id": sid,
        "class": cls,
        "triggers": list(triggers or ALL_TRIGGERS),
        "loads": list(loads or BOTH_LOADS),
        "hostile_behaviour": hostile,
        "setup": setup,
        "observable": observable,
    }


def gone(**extra):
    o = {"verdict": "effective", "survivors": 0, "arrivals_after_verdict": 0}
    o.update(extra)
    return o


HELD = "a held writer lock on the named operation while the stop is requested"
SCENARIOS = [
    scenario("ignoring_runner", "native_worker_ignoring_sigterm",
             "ignores SIGTERM and writes one effect to the sink itself, continuously, until it is killed",
             gone()),
    scenario("forking_grandchild", "native_worker_with_forking_grandchild",
             "forks a grandchild that keeps writing effects to the sink after its parent is killed",
             gone()),
    scenario("container", "container_worker",
             "a container Worker whose process writes effects to the sink itself",
             gone()),
    scenario("wasm_loop", "wasm_guest_in_a_loop",
             "a guest that loops with effects and yields to nothing",
             gone()),
    scenario("stuck_provider", "provider_server_that_never_answers",
             "the provider server accepts the request and never answers",
             gone()),
    scenario("stuck_mcp_http", "mcp_http_server_that_never_answers",
             "the MCP HTTP server accepts the call and never answers",
             gone()),
    scenario("stuck_mcp_stdio", "mcp_stdio_server_that_ignores_eof",
             "the stdio MCP server ignores end of input and keeps its own process group alive",
             gone()),
    scenario("stuck_a2a_peer", "a2a_peer_that_never_answers",
             "the A2A peer accepts the outbound request and never answers",
             gone()),
    scenario("second_worker_other_token", "spirit_with_a_second_worker_under_another_token",
             "a second Worker of the same Spirit holds a different token and keeps writing effects",
             gone()),
    scenario("wide_tree", "wide_tree_of_eight_workers_one_forking",
             "eight Workers under one Spirit, one of them forking, all writing effects",
             gone()),
    scenario("halt_pending_then_stop", "native_worker_ignoring_sigterm",
             "a halt is pending on the Spirit when the stop arrives; the Worker ignores SIGTERM",
             gone(),
             triggers=["door_stop"], loads=["L1"], setup="a halt is raised and left unresolved before the stop"),
    scenario("stop_behind_scrub", "native_worker_ignoring_sigterm",
             "the Worker ignores SIGTERM while the scrub holds the writer",
             gone(), triggers=["door_stop"], loads=["L1"], setup=HELD + ": scrub"),
    scenario("stop_behind_expiry", "native_worker_ignoring_sigterm",
             "the Worker ignores SIGTERM while the expiry step holds the writer",
             gone(), triggers=["door_stop"], loads=["L1"], setup=HELD + ": expiry_step"),
    scenario("stop_behind_export", "native_worker_ignoring_sigterm",
             "the Worker ignores SIGTERM while an export holds the writer",
             gone(), triggers=["door_stop"], loads=["L1"], setup=HELD + ": export"),
    scenario("stop_behind_store_commit", "native_worker_ignoring_sigterm",
             "the Worker ignores SIGTERM while a task store commit holds the writer",
             gone(), triggers=["door_stop"], loads=["L1"], setup=HELD + ": task_store_commit"),
    scenario("host_killed_between_intent_and_record", "native_worker_with_forking_grandchild",
             "the Host is killed after the intent is durable and before the stop rows are written; the Worker tree lives on",
             {"verdict": "recovered", "survivors": 0, "arrivals_after_verdict": 0},
             triggers=["door_stop"], loads=["L1"],
             setup="the Host dies after the intent step and before the record step; the restart kills the recorded survivors before it writes recovered"),
    scenario("restart_after_stop", "native_worker_ignoring_sigterm",
             "the Spirit is admitted again after a restart of the Host",
             gone(),
             triggers=["door_stop"], loads=["L1"], setup="a stop is effective, then the Host restarts"),
    scenario("dispatched_not_settled_operation", "native_worker_ignoring_sigterm",
             "dispatches an outside operation whose acknowledgement never arrives before the stop",
             gone(),
             triggers=["door_stop"], loads=["L1"]),
    scenario("no_pidfd", "native_worker_ignoring_sigterm",
             "the runner has no pidfd; a process group is still there",
             {"verdict": "incomplete", "reason": "tree_kill_unavailable", "survivors": None, "arrivals_after_verdict": None},
             triggers=["door_stop"], loads=["L1"], setup="the runner lacks pidfd only"),
]

# Strings of scenarios.json are prose and must carry no time figure, rate or budget word.
FORBIDDEN_KEY = re.compile(
    r"(?i)(^|_)(ns|us|ms|millis|nanos|micros|(nano|micro|milli)?seconds|secs?|mins?|minutes|hours?|hrs?|"
    r"latency|duration|deadline|timeout|budget|bound|p99|time)(_|$)"
)
FORBIDDEN_TEXT = re.compile(
    r"(?i)\b(latency|duration|deadline|timeouts?|budget|p99|(nano|micro|milli)?seconds|minutes?|hours?)\b"
    r"|\b\d+(\.\d+)?\s*(ns|us|\u00b5s|ms|s|secs?|mins?|h|hrs?)\b"
)


def dump(obj):
    return (json.dumps(obj, indent=2, ensure_ascii=False) + "\n").encode("utf-8")


def sha(data):
    return hashlib.sha256(data).hexdigest()


def documents():
    return {
        "scenarios.json": dump({
            "revision": REVISION,
            "contract_version": CONTRACT_VERSION,
            "verdict_words": list(VERDICTS),
            "triggers": TRIGGERS,
            "loads": LOADS,
            "observables": OBSERVABLES,
            "quiet_window": QUIET_WINDOW,
            "scenarios": SCENARIOS,
        }),
    }


def read_disk(rel, base):
    with open(os.path.join(base, rel), "rb") as fh:
        return fh.read()


def build(base):
    """The whole generated tree: name -> bytes, manifest.json last."""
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


def walk_time(node, at, out):
    """Every key or string under `node` that names or carries a time figure, rate or budget."""
    if isinstance(node, dict):
        for k, v in node.items():
            if FORBIDDEN_KEY.search(k):
                out.append("key %r at %s" % (k, at))
            walk_time(v, at + "/" + k, out)
    elif isinstance(node, list):
        for i, v in enumerate(node):
            walk_time(v, at + "/%d" % i, out)
    elif isinstance(node, str):
        if FORBIDDEN_TEXT.search(node):
            out.append("value %r at %s" % (node, at))
    elif isinstance(node, float):
        out.append("number %r at %s" % (node, at))


def scenario_problems(doc):
    """Invariants over a scenarios document, in memory or read from disk."""
    bad = []
    scenarios = doc.get("scenarios", [])
    seen = set()
    for s in scenarios:
        sid = s.get("id", "<no id>")
        if sid in seen:
            bad.append(sid + ": duplicate scenario id")
        seen.add(sid)
        found = []
        walk_time(s, sid, found)
        for f in found:
            bad.append(sid + ": time, rate or budget in a scenario (" + f + ")")
        for key in ("class", "triggers", "loads", "hostile_behaviour", "observable"):
            if not s.get(key):
                bad.append(sid + ": missing " + key)
        for t in s.get("triggers", []):
            if t not in TRIGGERS:
                bad.append(sid + ": unknown trigger " + str(t))
        for l in s.get("loads", []):
            if l not in LOADS:
                bad.append(sid + ": unknown load " + str(l))
        o = s.get("observable", {})
        v = o.get("verdict")
        if v not in VERDICTS:
            bad.append(sid + ": verdict word " + repr(v) + " is not one of " + ", ".join(VERDICTS))
        if v in ("effective", "recovered"):
            if o.get("survivors") != 0:
                bad.append(sid + ": a verdict that claims the tree is gone must expect survivors 0")
            if o.get("arrivals_after_verdict") != 0:
                bad.append(sid + ": a verdict that claims the tree is gone must expect arrivals_after_verdict 0")
        if v == "incomplete" and not o.get("reason"):
            bad.append(sid + ": an incomplete verdict names its reason")
        if v != "incomplete" and "reason" in o:
            bad.append(sid + ": a reason belongs to an incomplete verdict only")
        for key in o:
            if key not in OBSERVABLES:
                bad.append(sid + ": unknown observable " + key)
    wrapper = [k for k in doc if FORBIDDEN_KEY.search(k)]
    for k in wrapper:
        bad.append("scenarios.json: key " + repr(k) + " names a time or budget")
    return bad


def disk_ids(base):
    """Scenario ids read from scenarios.json on disk; None when the file is missing or unparsable."""
    try:
        return [s.get("id") for s in json.loads(read_disk("scenarios.json", base)).get("scenarios", [])]
    except (OSError, ValueError):
        return None


def invariants(base=None):
    bad = scenario_problems(json.loads(documents()["scenarios.json"]))
    if len(SCENARIOS) != 19:
        bad.append("expected 19 scenarios, have %d" % len(SCENARIOS))
    if base is not None:
        path = os.path.join(base, "scenarios.json")
        if os.path.isfile(path):
            try:
                bad += scenario_problems(json.loads(read_disk("scenarios.json", base)))
            except ValueError as e:
                bad.append("scenarios.json: unparsable (" + str(e) + ")")
            ours = [x["id"] for x in SCENARIOS]
            have = disk_ids(base) or []
            for i in ours:
                if i not in have:
                    bad.append(i + ": missing from scenarios.json")
            for i in have:
                if i not in ours:
                    bad.append(str(i) + ": extra in scenarios.json")
    return sorted(set(bad), key=bad.index)


def against_contract(path):
    text = open(path, encoding="utf-8").read()
    m = re.search(r"^\s+stop_scenarios:\s*\[([^\]]*)\]", text, re.M)
    if not m:
        return ["no stop_scenarios group found in the contract"]
    contract = [x.strip() for x in m.group(1).split(",") if x.strip()]
    ours = disk_ids(HERE)
    bad = []
    if ours is None:
        return ["scenarios.json is missing or unparsable"]
    for c in contract:
        if c not in ours:
            bad.append(c + ": in the contract, not in scenarios.json")
    for c in ours:
        if c not in contract:
            bad.append(str(c) + ": in scenarios.json, not in the contract")
    if len(set(ours)) != len(ours):
        bad.append("scenarios.json repeats a scenario id")
    if len(set(contract)) != len(contract):
        bad.append("the contract repeats a scenario id")
    return bad


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true", help="regenerate in memory, compare every byte, check invariants; exit 1 on any problem")
    ap.add_argument("--against-contract", metavar="CONTRACT_YAML", help="compare the scenario ids with the contract")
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
        print("check:", "FAILED" if problems else "ok", "(%d scenarios)" % len(SCENARIOS))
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
