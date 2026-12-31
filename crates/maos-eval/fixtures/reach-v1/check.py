#!/usr/bin/env python3
"""Second reader of `reach-v1`'s shape (standard library only): pins are commits, every case has its expected file, and
every citation points inside a pinned file. Verdicts are read by tools/verify-agent-card/verify_card.py and the bytes by
the two generators' --check.
"""

import json
import pathlib
import re
import sys

HERE = pathlib.Path(__file__).resolve().parent
GROUPS = ("cards", "wire/mcp", "authority", "structure")


def main():
    problems = []
    pins = json.loads((HERE / "manifest.json").read_text(encoding="utf-8"))["pins"]
    lines = {}
    for name, pin in pins.items():
        if not re.fullmatch(r"[0-9a-f]{40}", pin["commit"]):
            problems.append(f"pin {name}: {pin['commit']!r} is not a commit")
        for read, meta in pin["files"].items():
            if not re.fullmatch(r"[0-9a-f]{64}", meta["sha256"]):
                problems.append(f"pin {name}: {read} has no sha256")
            name = read.rsplit("/", 1)[-1]
            lines[name] = max(lines.get(name, 0), meta["lines"])  # two pinned files are both `index.mdx`
    for group in GROUPS:
        inputs = sorted(path.name for path in (HERE / group).glob("*.json"))
        expected = sorted(path.name for path in (HERE / "expected" / group).glob("*.json"))
        if not inputs:
            problems.append(f"{group}: no case")
        for name in sorted(set(inputs) ^ set(expected)):
            problems.append(f"{group}/{name}: a case and its expected file must both exist")
        for name in inputs:
            clause = json.loads((HERE / group / name).read_text(encoding="utf-8")).get("clause", "")
            if not clause:
                problems.append(f"{group}/{name}: no clause")
            if "7.6.4" in clause:
                problems.append(f"{group}/{name}: section 7.6.4 does not exist at the pinned commit")
            for read, first, last in re.findall(r"([A-Za-z0-9_.-]+\.(?:md|mdx|proto)):(\d+)(?:-(\d+))?", clause):
                if read not in lines:
                    problems.append(f"{group}/{name}: cites {read}, which is not pinned")
                elif int(last or first) > lines[read]:
                    problems.append(f"{group}/{name}: {read}:{last or first} is past its {lines[read]} lines")
    for problem in problems:
        print(f"reach-v1: {problem}", file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
