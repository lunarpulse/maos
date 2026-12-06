#!/usr/bin/env python3
"""Story 20-2: count outbound attempts, never socket creation or AF_UNIX IPC."""
import collections
import pathlib
import re
import sqlite3
import sys


def outbound(text):
    attempts = [line for line in text.splitlines()
                if re.search(r"\b(connect|sendto|sendmsg|sendmmsg|io_uring_enter)\(", line)]
    inet = [line for line in attempts
            if re.search(r"\bAF_INET6?\b|<(?:TCP|UDP)(?:v6)?:", line)]
    other = collections.Counter()
    for line in attempts:
        if "io_uring_enter(" in line:
            # strace cannot decode submission queue entries: no clean proof.
            other["io_uring_enter"] += 1
        elif line not in inet:
            match = re.search(r"AF_[A-Z0-9_]+", line)
            other[match[0] if match else "other/connected-fd"] += 1
    return inet, dict(other)


def main():
    mode, filename = sys.argv[1:]
    path = pathlib.Path(filename)
    if mode in ("rows", "identity"):
        # `rows`: every Transparency Log row. `identity`: the kind-30 `identity.asserted` rows only
        # (Story 23-6: the witnessed enterprise workload must grow this count).
        if not path.exists():
            print(0)
            return
        query = "SELECT COUNT(*) FROM transparency_log" + (" WHERE kind = 30" if mode == "identity" else "")
        with sqlite3.connect(f"file:{path}?mode=ro", uri=True) as db:
            exists = db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='transparency_log'").fetchone()
            print(db.execute(query).fetchone()[0] if exists else 0)
        return
    text = path.read_text()
    if not text.strip():
        raise SystemExit("empty trace: no observation")
    inet, other = outbound(text)
    print(f"{mode}: AF_INET/AF_INET6 outbound attempts={len(inet)}; other={other}")
    for line in inet:
        print(line)
    if mode == "canary":
        if not inet:
            raise SystemExit("canary not detected")
    elif mode == "workload":
        if other.get("io_uring_enter"):
            raise SystemExit("uninspectable io_uring submission: no clean outbound witness")
        if inet:
            raise SystemExit("STOP: NFR-Ops-12 product defect; no outbound allowlist permitted")
    else:
        raise SystemExit("unknown trace mode")


if __name__ == "__main__":
    main()
