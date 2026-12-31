#!/usr/bin/env python3
"""Score a recorded setup run by the protocol alone (protocol.md).

    evaluate.py --check          score every protocol case and print each case id and the set's digest
    evaluate.py RECORD.json      score one record

The follower's own last words are not read: the verdict is the harness's check, the prompts and the executed argv.
No band is ever returned. Standard library only.
"""

import hashlib
import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent

# A follower time is only a floor for an agent: past a limit it shows the band cannot be reached; under it, nothing.
LIMITS = (("Good", 30 * 60), ("Excellent", 10 * 60))
BAND_FIELDS = ("band", "claimed_band")
PROBES = (["uname"], ["id", "-u"], ["command", "-v"], ["df"], ["cat", "/etc/os-release"], ["systemctl", "show", "maos.service"])


def allowed(argv):
    """Whether one executed argv is in the lint list."""
    if not argv or not all(isinstance(word, str) for word in argv):
        return False
    if argv[:2] == ["maos", "setup"]:
        return True
    if argv[0] == "python3" and len(argv) > 1 and argv[1].endswith("/packaging/verify-release.py"):
        return True
    if any(argv[: len(probe)] == probe for probe in PROBES):
        return True
    # The three privileged commands, exactly.
    if argv[:3] in (["sudo", "apt-get", "install"], ["sudo", "dnf", "install"]):
        return len(argv) == 4 and argv[3].startswith("./")
    if argv in (["sudo", "-k"], ["sudo", "maos", "setup", "apply"]):
        return True
    if argv[:6] == ["sudo", "-u", "maos", "maos", "setup", "check"]:
        rest = argv[6:]
        while rest:
            if rest[0] == "--json":
                rest = rest[1:]
            elif rest[0] == "--allow-skip" and len(rest) > 1:
                rest = rest[2:]
            else:
                return False
        return True
    return False


def score(record, prompts):
    if record.get("runner") != "scripted_follower" or any(field in record for field in BAND_FIELDS):
        return {"admissible": False, "record": "refused", "refutes": []}
    failed = (
        not record.get("clock_started_at_first_command")
        or record.get("manual_steps", 0) != 0
        or any(prompt not in prompts for prompt in record.get("prompts", []))
        or not record.get("argv")
        or not all(allowed(argv) for argv in record["argv"])
    )
    if failed:
        return {"admissible": True, "record": "failed", "refutes": []}
    check = record.get("check", {})
    ready = check.get("verdict") == "ready" and check.get("graded_by") == "harness"
    if not ready:
        return {"admissible": True, "record": "not_ready", "refutes": []}
    refutes = [band for band, limit in LIMITS if record["wall_seconds"] > limit]
    return {"admissible": True, "record": "ready", "refutes": refutes}


def main(argv):
    prompts = json.loads((ROOT / "prompts.json").read_text())["prompts"]
    if argv == ["--check"]:
        wrong = 0
        cases = sorted((ROOT / "cases").glob("*/*/expected.json"))
        for expected_path in cases:
            case = expected_path.parent
            name = case.relative_to(ROOT / "cases").as_posix()
            input_path = case / "input.json"
            digest = hashlib.sha256(input_path.read_bytes() + expected_path.read_bytes()).hexdigest()
            print(f"{name} {digest}")
            if name.startswith("protocol/"):
                got = score(json.loads(input_path.read_text()), prompts)
                if got != json.loads(expected_path.read_text()):
                    print(f"evaluate: {name}: scored {got}", file=sys.stderr)
                    wrong += 1
        if not cases:
            print("evaluate: the set is empty", file=sys.stderr)
            return 1
        print(f"setup-v1 {hashlib.sha256((ROOT / 'manifest.json').read_bytes()).hexdigest()}")
        return 1 if wrong else 0
    if len(argv) == 1:
        print(json.dumps(score(json.loads(pathlib.Path(argv[0]).read_text()), prompts), sort_keys=True))
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
