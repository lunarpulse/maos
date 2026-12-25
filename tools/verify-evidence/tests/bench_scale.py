"""Time and peak memory of verify.py over a synthetic bundle of N rows (a plain log, fresh Host, directory form).

    python3 bench_scale.py N [--dir DIR] [--keep]

The bundle is written row by row (nothing is held), signed with the fresh keys of test_forgery.py, then verified
by one child process. The child's peak resident set comes from getrusage, so run one size per invocation.
"""
import argparse
import base64
import hashlib
import json
import os
import resource
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import test_forgery as T  # noqa: E402


def build(n, d):
    os.makedirs(d)
    fold = T.verify.Fold()
    sha = hashlib.sha256()
    size = 0
    with open(os.path.join(d, "rows.jsonl"), "wb") as f:
        for i in range(n):
            s = T.row_spec(i)
            leaf = T.row_leaf(s)
            fold.add(1, leaf)
            line = T.canon(T.row_record(s, leaf))
            sha.update(line)
            size += len(line)
            f.write(line)
    root = fold.root()
    body = "%s\n%d\n%s\n" % (T.ORIGIN, n, base64.b64encode(root).decode())
    note = body.encode() + b"\n" + ("\u2014 %s %s\n" % (T.ORIGIN, base64.b64encode(
        T.HEAD.id4 + T.HEAD.sign(body.encode())).decode())).encode()
    receipts = T.canon(T.backfill())
    members = {"checkpoint.note": note, "receipts.jsonl": receipts}
    for name, data in members.items():
        with open(os.path.join(d, name), "wb") as f:
            f.write(data)
    files = sorted([{"path": k, "sha256": hashlib.sha256(v).hexdigest(), "bytes": len(v)} for k, v in members.items()]
                   + [{"path": "rows.jsonl", "sha256": sha.hexdigest(), "bytes": size}], key=lambda e: e["path"])
    index = {"schema": "maos.evidence-bundle.v1", "origin": T.ORIGIN, "head_size": n, "head_root": root.hex(),
             "head_signed_at_ns": 1700000100000000000, "files": files, "checkpoint_required": True,
             "witness": [{"note": "checkpoint.note", "status": "not externally witnessed"}],
             "backfill": {"leaf_count_at_backfill": 0}, "created_at": "2023-11-14T22:15:00Z",
             "producer_version": "bench"}
    ev = T.canon(index)
    with open(os.path.join(d, "evidence.json"), "wb") as f:
        f.write(ev)
    sig = T.HEAD.sign(b"maos.evidence-index.v1\n" + hashlib.sha256(ev).digest())
    with open(os.path.join(d, "evidence.json.sig"), "wb") as f:
        f.write(T.canon({"key_id": T.HEAD.key_id, "signature": sig.hex()}))
    return size


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("rows", type=int)
    ap.add_argument("--dir")
    ap.add_argument("--keep", action="store_true")
    a = ap.parse_args()
    root = a.dir or tempfile.mkdtemp(prefix="evbench-")
    os.makedirs(root, exist_ok=True)
    bundle = os.path.join(root, "bundle")
    t0 = time.perf_counter()
    size = build(a.rows, bundle)
    t1 = time.perf_counter()
    trust = os.path.join(root, "trust.json")
    with open(trust, "w") as f:
        json.dump(T.trust_doc(), f)
    t2 = time.perf_counter()
    p = subprocess.run([sys.executable, "-B", T.VERIFY, "--trust", trust, "--json", bundle], stdout=subprocess.PIPE)
    t3 = time.perf_counter()
    peak = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss          # KiB on Linux
    v = json.loads(p.stdout.decode())
    print(json.dumps({"rows": a.rows, "rows_jsonl_bytes": size, "exit": p.returncode, "verified": v["counts"]["verified"],
                      "verify_seconds": round(t3 - t2, 2), "microseconds_per_row": round((t3 - t2) * 1e6 / a.rows, 1),
                      "peak_rss_mib": round(peak / 1024, 1), "build_seconds": round(t1 - t0, 1)}))
    if not a.keep:
        shutil.rmtree(root, ignore_errors=True)


if __name__ == "__main__":
    main()
