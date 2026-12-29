#!/usr/bin/env python3
"""Story 37.0 — E36's verdicts stay E36's on the anchor fixture.

    python3 run_anchor.py --fixture <evidence-anchor-v1> [--pinned | --verifier verify.py]
                          [--all [--only ID ...]] [--container IMAGE [--container-runtime docker]]

Judges every anchor case that passes no E37 flag and uses a v1 trust file, bundles whose notes carry
cosignature lines among them, and compares the verdict with expected/<case>.json. --pinned takes the verifier
of E36's exit commit from git and checks its digest against the fixture's `e36_fixture` pin: that old
verifier must still return the expected verdict. With no witness policy a verifier prints
`not externally witnessed` and nothing else about witnesses.

--all judges every case that runs verify.py, the E37 flags, trust v2 and the inclusion proofs among them
(stories 37.6 to 37.8), with `witness_checkpoint` and the printed warnings.

Exit status: 0 only when every such case passed and at least one of them carried a cosignature line.
"""
import argparse
import hashlib
import json
import os
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import run_fixture  # noqa: E402 — the one-case sandbox of the E36 runner

NEW_FLAGS = {"--witness-policy", "--witnessed-after", "--witness-checkpoint", "--inclusion-proof"}
# What a case's human text must say; its JSON verdict cannot show it.
PRINTED = {
    "trust_v2_empty_required_warns": "downgrade protection is off: required_algorithms is empty",
    "cut_back_to_witnessed_head_quorum_met_without_flag": "not that it is current",
}
EM_DASH = "\u2014".encode("utf-8")


def pinned_verifier(fixture, directory):
    """The verify.py of E36's exit commit, from git, if it is the pinned one."""
    with open(os.path.join(fixture, "manifest.json"), encoding="utf-8") as f:
        pin = json.load(f)["e36_fixture"]["verifier_at_e36_exit"]
    data = subprocess.run(["git", "-C", HERE, "show", "%s:tools/verify-evidence/verify.py" % pin["commit"]],
                          capture_output=True, check=True).stdout
    if hashlib.sha256(data).hexdigest() != pin["sha256_of_verify_py"]:
        sys.exit("run_anchor: the verifier at %s is not the pinned one" % pin["commit"])
    path = os.path.join(directory, "verify.py")
    with open(path, "wb") as f:
        f.write(data)
    return path


def eligible(fixture, case):
    """(bundle, cosigned) for a case an E36 verifier can judge, else None."""
    args = case["args"]
    if not args or args[0] != "--trust" or NEW_FLAGS & set(args):
        return None
    with open(os.path.join(fixture, args[1]), encoding="utf-8") as f:
        if json.load(f).get("schema") != "maos.verifier-trust.v1":
            return None
    bundles = [p for p in case["inputs"] if p.endswith("/bundle") or "/bundle." in p]
    if not bundles:
        return None
    note = os.path.join(fixture, bundles[0], "checkpoint.note")
    cosigned = False
    if os.path.isfile(note):
        with open(note, "rb") as f:
            cosigned = f.read().count(EM_DASH) > 1
    return bundles[0], cosigned


def every(_fixture, case):
    """(bundle or None, False) for a case --all judges: it runs verify.py under a trust file."""
    if not case["args"] or case["args"][0] != "--trust":
        return None
    bundles = [p for p in case["inputs"] if p.endswith("/bundle") or "/bundle." in p]
    return (bundles[0] if bundles else None), False


def judge(runner, fixture, case, bundle):
    with open(os.path.join(fixture, case["expected"]), encoding="utf-8") as f:
        expected = json.load(f)
    args = ([bundle] if bundle else []) + case["args"]
    status, out, err = runner.run(args + ["--json"], case["inputs"])
    try:
        got = json.loads(out)
    except ValueError:
        return ["no JSON verdict (exit %d): %s" % (status, err.strip()[-200:])]
    problems = ["%s: expected %r, got %r" % (k, expected[k], got.get(k))
                for k in run_fixture.KEYS if got.get(k) != expected[k]]
    if status != expected["exit"]:
        problems.append("exit status %d, expected %d" % (status, expected["exit"]))
    if expected["counts"] is not None:
        if got.get("witness") != expected["witness"]:
            problems.append("witness: expected %r, got %r" % (expected["witness"], got.get("witness")))
    if got.get("witness_checkpoint") != expected.get("witness_checkpoint"):
        problems.append("witness_checkpoint: expected %r, got %r"
                        % (expected.get("witness_checkpoint"), got.get("witness_checkpoint")))
    if case["id"] in PRINTED:
        _, out, err = runner.run(args, case["inputs"])
        if PRINTED[case["id"]] not in out + err:
            problems.append("not printed: %s" % PRINTED[case["id"]])
    if expected["counts"] is not None and not NEW_FLAGS & set(case["args"]):
        text = runner.run(args, case["inputs"])[1]
        witnessed = [line for line in text.splitlines() if "witness" in line.lower()]
        if not witnessed or any("not externally witnessed" not in line for line in witnessed):
            problems.append("witness text without a policy: %r" % witnessed)
    return problems


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--fixture", required=True)
    parser.add_argument("--verifier", default=os.path.join(HERE, "..", "verify.py"))
    parser.add_argument("--pinned", action="store_true")
    parser.add_argument("--all", action="store_true")
    parser.add_argument("--only", nargs="+")
    parser.add_argument("--container")
    parser.add_argument("--container-runtime", default="docker")
    a = parser.parse_args(argv)
    fixture = os.path.abspath(a.fixture)
    with open(os.path.join(fixture, "manifest.json"), encoding="utf-8") as f:
        cases = json.load(f)["cases"]
    with tempfile.TemporaryDirectory(prefix="evanchor-") as directory:
        os.chmod(directory, 0o755)  # the container user reads the pinned verifier
        verifier = pinned_verifier(fixture, directory) if a.pinned else os.path.abspath(a.verifier)
        runner = run_fixture.Runner(fixture, verifier, a.container, a.container_runtime)
        ran, cosigned_ran, failed = 0, 0, 0
        for case in cases:
            if a.only and case["id"] not in a.only:
                continue
            found = (every if a.all else eligible)(fixture, case)
            if found is None:
                continue
            bundle, cosigned = found
            ran += 1
            cosigned_ran += cosigned
            problems = judge(runner, fixture, case, bundle)
            failed += bool(problems)
            print("%s %s%s" % ("FAIL" if problems else "ok  ", case["id"], " (cosigned)" if cosigned else ""))
            for problem in problems:
                print("       " + problem)
    print("run_anchor: %d case(s), %d cosigned, %d failed (%s verifier)"
          % (ran, cosigned_ran, failed, "pinned E36" if a.pinned else "this tree's"))
    return 0 if ran and (cosigned_ran or a.all) and not failed else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
