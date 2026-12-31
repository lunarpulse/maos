#!/usr/bin/env python3
"""The second reader of `real-case-v1` (E38). It uses no MAOS code.

    generate.py                      rewrite manifest.json from the tree
    generate.py --check              the tree matches its manifest, and the files agree with each other
    generate.py --against-contract   the pins of agent.lock are the ones the design contract names
"""

import hashlib
import json
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
CONTRACT = HERE.parents[3] / (
    "_bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/"
    "arch-epic-epic-38-host-foreign-agents/contract.yaml"
)
RECIPE = ("Containerfile", "agent.yaml", "LICENSE", "build.sh")


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def load(name):
    return json.loads((HERE / name).read_text(encoding="utf-8"))


def manifest():
    files = [
        {"path": path.relative_to(HERE).as_posix(), "sha256": sha256(path.read_bytes()), "bytes": path.stat().st_size}
        for path in sorted(HERE.rglob("*"))
        if path.is_file() and path.name != "manifest.json" and "__pycache__" not in path.parts
    ]
    return {"schema": "maos.golden-fixture.v1", "revision": "real-case-v1", "files": files}


def writes(script, conversation):
    """path -> content of every write_file the named conversation scripts."""
    out = {}
    for entry in script["conversations"]:
        if entry["prompt"] != conversation:
            continue
        for turn in entry["turns"]:
            for call in turn.get("tool_calls", []):
                if call["name"] == "write_file":
                    out[call["arguments"]["path"]] = call["arguments"]["content"]
    return out


def check():
    problems = []

    def need(ok, message):
        if not ok:
            problems.append(message)

    need(load("manifest.json") == manifest(), "manifest.json does not describe the tree")
    lock, effects = load("agent.lock"), load("expected/effects.json")
    prompts, runs = load("task/prompts.json"), load("task/runs.json")
    script, other = load("backend/turns/script.json"), load("backend/turns/substitute.json")

    build = (HERE / "image/build.sh").read_text(encoding="utf-8")
    for field in ("asset_sha256", "asset_size"):
        need(str(lock[field]) in build, f"build.sh does not check the {field} of agent.lock")
    need(sha256((HERE / "image/LICENSE").read_bytes()) == lock["licence_sha256"], "the shipped licence is not the locked one")
    recipe = sha256(b"".join((HERE / "image" / name).read_bytes() for name in RECIPE))
    need(recipe == lock["recipe_sha256"], "the image recipe differs from the locked recipe")
    need("TELEMETRY_ENABLED" in lock["required_env"] and lock["required_env"]["TELEMETRY_ENABLED"] == "false",
         "the agent does not require telemetry off")

    need(sorted(effects["runs"]) == sorted(runs), "effects and runs name different runs")
    scripted = {entry["prompt"] for entry in script["conversations"]}
    need(scripted == set(prompts.values()), "the script and the prompts name different conversations")
    main = writes(script, prompts["main"])
    changed = writes(other, prompts["main"])
    listed = {f["path"]: f for f in effects["runs"]["main"]["files"] if f["operation"] == "write"}
    need(sorted(listed) == sorted(main), "effects does not list exactly the scripted writes")
    for path, entry in listed.items():
        if entry["result"] == "written":
            need(entry["content_sha256"] == sha256(main[path].encode()), f"{path}: content digest")
    read = [f for f in effects["runs"]["main"]["files"] if f["operation"] == "read"]
    for entry in read:
        source = HERE / "task/roots" / entry["path"].removeprefix("/tmp/roots/")
        need(entry["content_sha256"] == sha256(source.read_bytes()), f"{entry['path']}: content digest")

    differing = [path for path in main if main[path] != changed.get(path)]
    need(len(differing) == 1, "the substitute changes exactly one write")
    for path in differing:
        need(len(main[path]) == len(changed[path]), "the substitute has another length")
        need(effects["substitute"]["allowed"] == sha256(main[path].encode()), "substitute: allowed digest")
        need(effects["substitute"]["substitute"] == sha256(changed[path].encode()), "substitute: digest")

    hashes = [a["body_sha256"] for run in effects["runs"].values() for a in run["arrivals"]]
    need(len(hashes) == len(set(hashes)), "two arrivals expect the same body")
    text = "".join(json.dumps(load(n)) for n in ("task/prompts.json", "backend/turns/script.json", "backend/turns/substitute.json"))
    text += "".join(p.read_text(encoding="utf-8") for p in (HERE / "task/roots").rglob("*") if p.is_file())
    for marker in load("redaction_markers.json")["must_not_appear_in_rows"]:
        need(marker in text, f"marker {marker!r} is not in the corpus content")
    return problems


def against_contract():
    contract = CONTRACT.read_text(encoding="utf-8")
    lock = load("agent.lock")
    return [
        f"the contract does not name the {field} of agent.lock"
        for field in ("tag", "commit", "asset_sha256", "asset_size", "licence")
        if str(lock[field]) not in contract
    ]


def main():
    if sys.argv[1:] == ["--check"]:
        problems = check()
    elif sys.argv[1:] == ["--against-contract"]:
        problems = against_contract()
    elif not sys.argv[1:]:
        (HERE / "manifest.json").write_text(json.dumps(manifest(), indent=2) + "\n", encoding="utf-8")
        return 0
    else:
        print(__doc__, file=sys.stderr)
        return 2
    for problem in problems:
        print(f"real-case-v1: {problem}", file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
