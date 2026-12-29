#!/usr/bin/env python3
"""Story 37.8 — the frozen inclusion proofs through torchwood, a C2SP implementation that shares no code with MAOS.

Builds ../torchwood (go.sum pins it) and runs it on the proofs of every evidence-anchor-v*. It must accept what
is sound and refuse what a signature or an audit path can show to be wrong. It cannot bind the leaf hash to the
record beside it, so `proof_record_tampered` is accepted by it and refused only by verify.py.

Exit status: 0 only when every listed case behaved so.
"""
import glob
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.join(HERE, "..", "..", "..")
# case -> whether torchwood accepts it
CASES = {
    "proof_valid_unwitnessed": True,
    "proof_valid_witnessed": True,
    "proof_for_scrubbed_row": True,
    "proof_record_tampered": True,
    "proof_cosignature_missing_under_policy": False,
    "proof_wrong_index": False,
    "proof_wrong_leaf_hash": False,
    "proof_checkpoint_tampered": False,
}


def main():
    fixtures = sorted(glob.glob(os.path.join(ROOT, "crates", "maos-eval", "fixtures", "evidence-anchor-v*")))
    failed = 0
    with tempfile.TemporaryDirectory(prefix="tlogproof-") as directory:
        tool = os.path.join(directory, "tlogproof")
        subprocess.run(["go", "build", "-mod=readonly", "-trimpath", "-o", tool, "."],
                       cwd=os.path.join(HERE, "..", "torchwood"), check=True)
        for fixture in fixtures:
            inputs = os.path.join(fixture, "inputs")
            for case, accepted in sorted(CASES.items()):
                files = os.path.join(inputs, "cases", case)
                args = [tool, os.path.join(files, "row.tlog-proof"), os.path.join(inputs, "trust", "standard.json")]
                policy = os.path.join(files, "policy.txt")
                if os.path.isfile(policy):
                    args.append(policy)
                result = subprocess.run(args, capture_output=True, text=True)
                ok = (result.returncode == 0) == accepted
                failed += not ok
                print("%s %s: %s" % ("ok  " if ok else "FAIL", case,
                                     result.stderr.strip() or "accepted"))
    print("run_torchwood: %d case(s), %d failed" % (len(CASES) * len(fixtures), failed))
    return 0 if fixtures and not failed else 1


if __name__ == "__main__":
    sys.exit(main())
