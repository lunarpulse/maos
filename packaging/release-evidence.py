#!/usr/bin/env python3
"""Generate and check the SBOM and SLSA provenance companions of a release.

The committed subject inventory (`packaging/release-subjects.json`) names every
primary subject, its class (binary, package, script or recipe) and the step
that signs it. For each step this tool writes

* one CycloneDX 1.5 SBOM per subject that is not a recipe, named
  `<subject>.cdx.json`, and
* one in-toto Statement v1 with a SLSA provenance v1 predicate for the whole
  step, named `<release>.<step>.provenance.intoto.json`,

then lists the companions in the step's sums file (the caller signs it).

Binary SBOMs list the normal and build crates `cargo metadata --locked` resolves for
the binary's package and target, with checksums from `Cargo.lock`. A second derivation,
`cargo tree --locked` for the same package and target, must find no crate the SBOM lacks;
the SBOM may list more (metadata resolves the workspace's feature set), which the
RELEASE-HOLDS row states. Package SBOMs are written only after the finished `.deb` or
`.rpm` is opened and the binaries it installs equal the signed inventory. Output is
deterministic: sorted keys and no wall clock.

Subcommands: `preflight`, `generate`, `check`.
"""
import argparse
import hashlib
import importlib.util
import io
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tarfile
import tomllib
import uuid

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
DEFAULT_INVENTORY = HERE / "release-subjects.json"
SCHEMA = "maos.release-subjects.v1"
BUILD_TYPE = "urn:maos:release:build:v1"
LOCAL_BUILDER = "urn:maos:builder:local"
TOOL = {"type": "application", "name": "maos-release-evidence", "version": "1"}
_NAME = re.compile(r"[A-Za-z0-9_.~+-]+")
_RELEASE = re.compile(r"[A-Za-z0-9_.+-]+")
_TREE_LINE = re.compile(r"(\S+) v(\d\S*)")
_FLOOR = re.compile(r"[0-9]+\.[0-9]+")


def _load_verifier():
    spec = importlib.util.spec_from_file_location("verify_release", HERE / "verify-release.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


V = _load_verifier()


def need(condition, message):
    if not condition:
        raise ValueError(message)


def sha256_bytes(data):
    return hashlib.sha256(data).hexdigest()


# ---------------------------------------------------------------- inventory


class Inventory:
    def __init__(self, document, digest):
        self.document = document
        self.digest = digest
        self.steps = {step: body["sums"] for step, body in document["steps"].items()}
        self.targets = document["targets"]
        self.subjects = document["subjects"]
        self.envelope = document["envelope"]
        # Story 36.3: published files outside the signed subject sums, covered by a sums file of their own.
        self.records = document.get("records", [])


VENDORED_KEYS = ("name", "version", "platform", "url", "sha256", "licence")
SOLVER_PINS = "crates/maos-policy-check/pins.json"


def load_inventory(path):
    raw = pathlib.Path(path).read_bytes()
    try:
        document = json.loads(raw)
    except ValueError as error:
        raise ValueError(f"subject inventory is not valid JSON: {error}") from None
    need(isinstance(document, dict) and document.get("schema") == SCHEMA, f"subject inventory schema must be {SCHEMA}")
    for key in ("steps", "targets", "companions", "envelope", "subjects"):
        need(key in document, f"subject inventory lacks {key}")
    subjects = document["subjects"]
    need(isinstance(subjects, list) and subjects, "subject inventory is empty")
    steps = document["steps"]
    need(
        isinstance(steps, dict) and steps
        and all(isinstance(b, dict) and isinstance(b.get("sums"), str) for b in steps.values()),
        "subject inventory steps must each name a sums file",
    )
    targets = document["targets"]
    need(isinstance(targets, dict) and targets, "subject inventory names no target")
    need(
        document["companions"]
        == {"sbom": "{subject}" + V.SBOM_SUFFIX, "provenance": "{release}.{step}" + V.PROVENANCE_SUFFIX},
        "subject inventory companion names differ from the names the verifier recognizes",
    )
    envelope = document["envelope"]
    need(isinstance(envelope, list) and all(isinstance(n, str) for n in envelope), "envelope must list file names")
    records = document.get("records", [])
    need(isinstance(records, list) and all(isinstance(n, str) for n in records), "records must list file names")
    seen = set()
    for subject in subjects:
        need(isinstance(subject, dict), "subject entry is not an object")
        label = subject.get("name") or subject.get("glob") or "?"
        kind = subject.get("class")
        need(kind in V.CLASSES, f"unclassified subject: {label}: class {kind!r} is not one of {', '.join(V.CLASSES)}")
        need(subject.get("step") in steps, f"subject {label} names an unknown step {subject.get('step')!r}")
        need(("name" in subject) != ("glob" in subject), f"subject {label} needs exactly one of name or glob")
        if "name" in subject:
            name = subject["name"]
            need(isinstance(name, str) and _NAME.fullmatch(name), f"subject name {name!r} is not a plain file name")
            need(V.companion_kind(name) is None and name not in envelope, f"subject {name} is a companion or envelope name")
            need(name not in seen, f"subject listed twice: {name}")
            seen.add(name)
        if kind == "binary":
            vendored = subject.get("vendored")
            need(
                isinstance(subject.get("cargo_package"), str) != isinstance(vendored, dict),
                f"binary {label} needs exactly one of cargo_package or vendored",
            )
            need(
                vendored is None or all(isinstance(vendored.get(k), str) and vendored[k] for k in VENDORED_KEYS),
                f"binary {label}: vendored needs {', '.join(VENDORED_KEYS)}",
            )
            need(subject.get("target") in targets, f"binary {label} names an unknown target")
            need(label.endswith("-" + targets[subject["target"]]), f"binary {label} does not carry its target suffix")
        elif kind == "script":
            need(isinstance(subject.get("source"), str), f"script {label} needs a source path")
            floor = subject.get("python_floor")
            need(isinstance(floor, str) and _FLOOR.fullmatch(floor), f"script {label} needs a python_floor such as 3.9")
            requires = subject.get("requires", [])
            need(
                isinstance(requires, list) and all(isinstance(r, str) for r in requires),
                f"script {label}: requires must list strings",
            )
        elif kind == "package":
            payload = subject.get("payload")
            need("glob" in subject and isinstance(payload, dict) and payload, f"package {label} needs a glob and a payload map")
            need(set(payload) <= set(targets.values()), f"package {label} payload names an unknown target suffix")
    return Inventory(document, sha256_bytes(raw))


def requested_triples(inv, text):
    triples = [t for t in text.split(",") if t]
    need(triples, "at least one target is required")
    for triple in triples:
        need(triple in inv.targets, f"unsupported release target {triple}")
    need(len(set(triples)) == len(triples), "duplicate release target")
    return triples


def resolve(inv, dist, step, triples):
    """The primary subjects of `step` for `triples`, as dicts sorted by name."""
    dist = pathlib.Path(dist)
    suffixes = {inv.targets[t] for t in triples}
    found = []
    for subject in inv.subjects:
        if subject["step"] != step:
            continue
        kind = subject["class"]
        if kind == "binary":
            if subject["target"] in triples:
                found.append({**subject, "suffix": inv.targets[subject["target"]]})
        elif kind != "package":
            found.append(dict(subject))
        else:
            declared = sorted(p.name for p in dist.glob(subject["glob"]) if p.is_file())
            payload_files = {}
            for suffix, pattern in subject["payload"].items():
                payload_files[suffix] = sorted(p.name for p in dist.glob(pattern) if p.is_file())
            for suffix, files in sorted(payload_files.items()):
                if suffix in suffixes:
                    need(len(files) == 1, f"expected exactly one {subject['glob']} package for {suffix}, found {files}")
                else:
                    need(not files, f"declared package(s) {', '.join(files)} present but not covered by requested targets")
            covered = {n for files in payload_files.values() for n in files}
            stray = sorted(set(declared) - covered)
            need(not stray, f"unclassified package payload: {', '.join(stray)}")
            for suffix, files in sorted(payload_files.items()):
                for name in files:
                    found.append({**subject, "name": name, "suffix": suffix})
    return sorted(found, key=lambda s: s["name"])


def inventory_binaries(inv, suffix):
    return sorted(s["name"] for s in inv.subjects if s["class"] == "binary" and inv.targets[s["target"]] == suffix)


# ---------------------------------------------------------------- preflight


def publish_patterns(workflow_text):
    """Every pattern of the one `files: |` block scalar, blank lines included."""
    lines = workflow_text.splitlines()
    starts = [i for i, line in enumerate(lines) if re.fullmatch(r" *files: \|", line)]
    need(len(starts) == 1, "expected exactly one publish `files: |` list in the workflow")
    indent = len(lines[starts[0]]) - len(lines[starts[0]].lstrip())
    patterns = []
    for line in lines[starts[0] + 1 :]:
        if not line.strip():
            continue
        if len(line) - len(line.lstrip()) <= indent:
            break
        text = line.strip()
        need(text.startswith("dist/"), f"unclassified subject: the release publishes {text}, which is not under dist/")
        patterns.append(text[len("dist/") :])
    need(patterns, "the publish file list is empty")
    return patterns


def preflight(inv, root, workflow_text=None):
    """Static checks: scripts have sources; the publish list and inventory agree."""
    root = pathlib.Path(root)
    for subject in inv.subjects:
        if subject["class"] == "script":
            need(
                (root / subject["source"]).is_file(),
                f"primary subject {subject['name']} has no source: {subject['source']} is missing",
            )
    if workflow_text is None:
        return
    patterns = publish_patterns(workflow_text)
    names = {s["name"] for s in inv.subjects if "name" in s}
    globs = {s["glob"] for s in inv.subjects if "glob" in s}
    covered = set()
    for pattern in patterns:
        if pattern in names or pattern in globs:
            covered.add(pattern)
        elif (
            pattern in inv.envelope
            or pattern in inv.records
            or pattern in ("*" + V.SBOM_SUFFIX, "*" + V.PROVENANCE_SUFFIX)
        ):
            continue
        else:
            raise ValueError(f"unclassified subject: the release publishes {pattern}, which the inventory does not name")
    for pattern in ("*" + V.SBOM_SUFFIX, "*" + V.PROVENANCE_SUFFIX):
        need(pattern in patterns, f"the release does not publish the evidence companions {pattern}")
    for name in list(inv.envelope) + list(inv.records):
        need(name in patterns, f"the release does not publish {name}")
    missing = sorted((names | globs) - covered)
    need(not missing, f"the inventory names subject(s) the release does not publish: {', '.join(missing)}")


# -------------------------------------------------------------------- cargo


class CargoSource:
    """The two cargo derivations; replaced by recorded samples in tests."""

    def __init__(self, root):
        self.root = pathlib.Path(root)
        self._metadata = {}

    def _run(self, args):
        result = subprocess.run(args, cwd=self.root, capture_output=True, text=True)
        need(result.returncode == 0, f"{' '.join(args)} failed: {result.stderr.strip()}")
        return result.stdout

    def metadata(self, triple):
        if triple not in self._metadata:
            self._metadata[triple] = json.loads(
                self._run(["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", triple])
            )
        return self._metadata[triple]

    def tree(self, package, triple):
        return self._run(
            ["cargo", "tree", "--locked", "-p", package, "--target", triple, "-e", "normal,build",
             "--prefix", "none", "--format", "{p}"]
        )


def read_lock(root):
    document = tomllib.loads((pathlib.Path(root) / "Cargo.lock").read_text(encoding="utf-8"))
    return {(p["name"], p["version"]): p for p in document.get("package", [])}


def _origin(source):
    if source is None:
        return "workspace"
    return "registry" if source.startswith("registry+") else "git" if source.startswith("git+") else "other"


def locked_closure(metadata, package, lock):
    """Components, edges and root ref of the normal and build closure of `package`."""
    packages = {p["id"]: p for p in metadata["packages"]}
    members = [i for i in metadata["workspace_members"] if packages[i]["name"] == package]
    need(len(members) == 1, f"the workspace has no unique package {package}")
    nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
    seen, stack, edges = set(), [members[0]], {}
    while stack:
        current = stack.pop()
        if current in seen:
            continue
        seen.add(current)
        need(current in nodes, f"cargo metadata has no resolve node for {current}")
        deps = []
        for dep in nodes[current]["deps"]:
            kinds = dep.get("dep_kinds") or [{"kind": None}]
            if any(k.get("kind") in (None, "build") for k in kinds):
                deps.append(dep["pkg"])
                stack.append(dep["pkg"])
        edges[current] = deps
    refs, components = {}, {}
    for ident in sorted(seen):
        meta = packages[ident]
        key = (meta["name"], meta["version"])
        need(key in lock, f"crate {key[0]} {key[1]} in cargo metadata is not in Cargo.lock")
        locked = lock[key]
        need(
            locked.get("source") == meta.get("source"),
            f"crate {key[0]} {key[1]}: source differs between Cargo.lock and cargo metadata",
        )
        ref = f"pkg:cargo/{key[0]}@{key[1]}"
        need(ref not in components, f"two locked crates share {ref}")
        refs[ident] = ref
        origin = _origin(meta.get("source"))
        component = {
            "type": "library",
            "bom-ref": ref,
            "name": key[0],
            "version": key[1],
            "purl": ref,
            "scope": "required",
            "properties": [{"name": "maos:origin", "value": origin}],
        }
        if meta.get("source"):
            component["properties"].append({"name": "maos:cargo-source", "value": meta["source"]})
        checksum = locked.get("checksum")
        need(origin != "registry" or checksum, f"registry crate {key[0]} {key[1]} has no checksum in Cargo.lock")
        if checksum:
            component["hashes"] = [{"alg": "SHA-256", "content": checksum}]
        components[ref] = component
    graph = {refs[i]: sorted(refs[d] for d in deps) for i, deps in edges.items()}
    return components, graph, refs[members[0]]


def tree_crates(text):
    return {m.groups() for m in (_TREE_LINE.match(line) for line in text.splitlines()) if m}


def require_tree_covered(sbom_crates, tree_text, label):
    """The second derivation: a crate `cargo tree` lists and the SBOM lacks fails."""
    tree = tree_crates(tree_text)
    need(tree, f"{label}: cargo tree listed no crate")
    missing = sorted(tree - set(sbom_crates))
    need(not missing, f"{label}: SBOM lacks crate(s) cargo tree lists: " + ", ".join(f"{n} {v}" for n, v in missing))


# ------------------------------------------------------------ package payloads


def _ar_members(data):
    need(data[:8] == b"!<arch>\n", "not a Debian package (ar magic missing)")
    position = 8
    while position + 60 <= len(data):
        header = data[position : position + 60]
        need(header[58:60] == b"`\n", "malformed ar member header")
        name = header[:16].decode("ascii", "replace").strip().rstrip("/")
        size = int(header[48:58].decode("ascii").strip())
        body = data[position + 60 : position + 60 + size]
        need(len(body) == size, "truncated ar member")
        yield name, body
        position += 60 + size + (size & 1)


def _deb_files(data):
    for name, body in _ar_members(data):
        if name.startswith("data.tar"):
            if name.endswith(".zst"):
                tool = shutil.which("zstd")
                need(tool is not None, f"{name} is zstd-compressed and no zstd tool is installed")
                result = subprocess.run([tool, "-dc"], input=body, capture_output=True)
                need(result.returncode == 0, f"zstd could not decompress {name}")
                body = result.stdout
            found = {}
            with tarfile.open(fileobj=io.BytesIO(body), mode="r:*") as archive:
                for member in archive:
                    if member.isreg():
                        found[member.name] = sha256_bytes(archive.extractfile(member).read())
            return found
    raise ValueError("Debian package has no data.tar member")


def _rpm_files(path):
    tool = shutil.which("rpm2cpio")
    need(tool is not None, "reading an RPM payload needs rpm2cpio, which is not installed")
    result = subprocess.run([tool, str(path)], capture_output=True)
    need(result.returncode == 0, f"rpm2cpio failed for {path.name}")
    data, found, position = result.stdout, {}, 0
    while True:
        header = data[position : position + 110]
        need(len(header) == 110 and header[:6] in (b"070701", b"070702"), "malformed cpio payload")
        fields = [int(header[6 + 8 * i : 14 + 8 * i], 16) for i in range(13)]
        mode, size, name_size = fields[1], fields[6], fields[11]
        name_end = position + 110 + name_size
        name = data[position + 110 : name_end - 1].decode("utf-8", "replace")
        position = (name_end + 3) & ~3
        body = data[position : position + size]
        need(len(body) == size, "truncated cpio member")
        position = (position + size + 3) & ~3
        if name == "TRAILER!!!":
            return found
        if (mode & 0o170000) == 0o100000:
            found[name] = sha256_bytes(body)


def installed_binaries(dist, name):
    """{program: sha256} of what a finished `.deb` or `.rpm` installs under /usr/bin, and the solver under
    /usr/libexec/maos (keyed `maos-cvc5`, as the inventory names it)."""
    path = pathlib.Path(dist) / name
    need(path.is_file() and not path.is_symlink(), f"not a regular artifact: {name}")
    if name.endswith(".deb"):
        files = _deb_files(path.read_bytes())
    elif name.endswith(".rpm"):
        files = _rpm_files(path)
    else:
        raise ValueError(f"{name}: not a .deb or .rpm package")
    installed = {}
    for member, digest in files.items():
        relative = member[2:] if member.startswith("./") else member.lstrip("/")
        if relative.startswith("usr/bin/") and "/" not in relative[len("usr/bin/") :]:
            installed[relative[len("usr/bin/") :]] = digest
        elif relative == "usr/libexec/maos/cvc5":
            installed["maos-cvc5"] = digest
    return installed


def require_installed(name, installed, expected):
    """`expected` is {program: sha256} from the signed binary inventory."""
    differing = [p for p in sorted(set(installed) & set(expected)) if installed[p] != expected[p]]
    need(
        installed == expected,
        f"{name}: installed binaries differ from the signed inventory (installed {sorted(installed)}, "
        f"expected {sorted(expected)}; differing digest: {differing})",
    )


# --------------------------------------------------------------------- SBOM


def _subject_component(name, kind, digest, ctype, extra=()):
    properties = [{"name": "maos:class", "value": kind}, *extra]
    return {
        "type": ctype,
        "bom-ref": f"subject:{name}",
        "name": name,
        "hashes": [{"alg": "SHA-256", "content": digest}],
        "properties": sorted(properties, key=lambda p: p["name"]),
    }


def _document(name, digest, root_component, components, dependencies):
    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "serialNumber": "urn:uuid:" + str(uuid.uuid5(uuid.NAMESPACE_URL, f"urn:maos:sbom:{name}:{digest}")),
        "metadata": {"component": root_component, "tools": {"components": [TOOL]}},
        "components": sorted(components, key=lambda c: c["bom-ref"]),
        "dependencies": sorted(dependencies, key=lambda d: d["ref"]),
    }


def binary_sbom(subject, digest, source, lock):
    triple, package = subject["target"], subject["cargo_package"]
    components, graph, root_ref = locked_closure(source.metadata(triple), package, lock)
    require_tree_covered(
        {(c["name"], c["version"]) for c in components.values()}, source.tree(package, triple), subject["name"]
    )
    root = _subject_component(
        subject["name"], "binary", digest, "application",
        [{"name": "maos:cargo-package", "value": package}, {"name": "maos:target", "value": triple},
         {"name": "maos:sbom-scope", "value": "metadata closure; may list more than the build links"}],
    )
    dependencies = [{"ref": root["bom-ref"], "dependsOn": [root_ref]}]
    dependencies += [{"ref": ref, "dependsOn": deps} for ref, deps in graph.items()]
    return _document(subject["name"], digest, root, list(components.values()), dependencies)


def vendored_sbom(subject, digest, root):
    """A third-party executable that is never built here: its component is the pinned upstream archive."""
    name, vendored, triple = subject["name"], subject["vendored"], subject["target"]
    pins = json.loads((pathlib.Path(root) / SOLVER_PINS).read_text(encoding="utf-8"))["cvc5"]
    pin = pins["platforms"].get(vendored["platform"])
    need(pin is not None, f"{name}: no solver is pinned for {vendored['platform']}")
    need(
        (vendored["url"], vendored["sha256"], vendored["version"]) == (pin["url"], pin["archive_sha256"], pins["version"]),
        f"{name}: the inventory's upstream archive differs from {SOLVER_PINS}",
    )
    need("-gpl" not in vendored["url"].rsplit("/", 1)[-1], f"{name}: a GPL build of the solver is never shipped")
    need(digest == pin["executable_sha256"], f"{name}: the staged file is not the pinned executable")
    component = {
        "type": "application",
        "bom-ref": f"vendored:{vendored['name']}@{vendored['version']}",
        "name": vendored["name"],
        "version": vendored["version"],
        "hashes": [{"alg": "SHA-256", "content": vendored["sha256"]}],
        "licenses": [{"license": {"name": vendored["licence"]}}],
        "externalReferences": [{"type": "distribution", "url": vendored["url"]}],
    }
    root_component = _subject_component(name, "binary", digest, "application", [{"name": "maos:target", "value": triple}])
    dependencies = [{"ref": root_component["bom-ref"], "dependsOn": [component["bom-ref"]]}]
    return _document(name, digest, root_component, [component], dependencies)


def script_sbom(subject, digest):
    properties = [{"name": V.FLOOR_PROPERTY, "value": subject["python_floor"]}]
    properties += [{"name": "maos:runtime-requires", "value": r} for r in sorted(subject.get("requires", []))]
    root = _subject_component(subject["name"], "script", digest, "file", properties)
    return _document(subject["name"], digest, root, [], [{"ref": root["bom-ref"], "dependsOn": []}])


def package_sbom(subject, digest, payload):
    """`payload` is [(binary name, binary digest, binary SBOM digest)]."""
    root = _subject_component(subject["name"], "package", digest, "file")
    components = [
        {
            "type": "application",
            "bom-ref": f"payload:{name}",
            "name": name,
            "hashes": [{"alg": "SHA-256", "content": bin_digest}],
            "properties": [{"name": V.SBOM_HASH_PROPERTY, "value": sbom_digest}],
        }
        for name, bin_digest, sbom_digest in payload
    ]
    dependencies = [{"ref": root["bom-ref"], "dependsOn": sorted(c["bom-ref"] for c in components)}]
    return _document(subject["name"], digest, root, components, dependencies)


# -------------------------------------------------------------- provenance


def build_context(root, env):
    revision = env.get("GITHUB_SHA")
    if not revision:
        result = subprocess.run(["git", "-C", str(root), "rev-parse", "HEAD"], capture_output=True, text=True)
        need(result.returncode == 0, f"no source revision: GITHUB_SHA unset and git failed: {result.stderr.strip()}")
        revision = result.stdout.strip()
    need(re.fullmatch(r"[0-9a-f]{40}", revision) is not None, f"source revision is not a full git commit: {revision!r}")
    server = env.get("GITHUB_SERVER_URL", "https://github.com")
    repository = env.get("GITHUB_REPOSITORY")
    uri = f"git+{server}/{repository}" if repository else "git+urn:maos:source:local"
    if env.get("GITHUB_REF"):
        uri += "@" + env["GITHUB_REF"]
    builder = f"{server}/{env['GITHUB_WORKFLOW_REF']}" if env.get("GITHUB_WORKFLOW_REF") else LOCAL_BUILDER
    metadata = {}
    if repository and env.get("GITHUB_RUN_ID"):
        metadata["invocationId"] = (
            f"{server}/{repository}/actions/runs/{env['GITHUB_RUN_ID']}/attempts/{env.get('GITHUB_RUN_ATTEMPT', '1')}"
        )
    return {"revision": revision, "source_uri": uri, "builder": builder, "metadata": metadata}


def provenance_statement(inv, step, release, triples, subjects, digests, context, root, extra_inputs, byproducts):
    lock_digest = sha256_bytes((pathlib.Path(root) / "Cargo.lock").read_bytes())
    inputs = [
        {"name": "source", "uri": context["source_uri"], "digest": {"gitCommit": context["revision"]}},
        {"name": "Cargo.lock", "digest": {"sha256": lock_digest}},
        {"name": "release-subjects.json", "digest": {"sha256": inv.digest}},
    ]
    toolchain = pathlib.Path(root) / "rust-toolchain.toml"
    if toolchain.is_file():
        inputs.append({"name": "rust-toolchain.toml", "digest": {"sha256": sha256_bytes(toolchain.read_bytes())}})
    inputs += [{"name": n, "digest": {"sha256": d}} for n, d in sorted(extra_inputs.items())]
    run = {"builder": {"id": context["builder"]}, "byproducts": [
        {"name": n, "digest": {"sha256": d}} for n, d in sorted(byproducts.items())
    ]}
    if context["metadata"]:
        run["metadata"] = context["metadata"]
    return {
        "_type": V.STATEMENT_TYPE,
        "subject": [{"name": s["name"], "digest": {"sha256": digests[s["name"]]}} for s in subjects],
        "predicateType": V.PREDICATE_TYPE,
        "predicate": {
            "buildDefinition": {
                "buildType": BUILD_TYPE,
                "externalParameters": {
                    "classes": {s["name"]: s["class"] for s in subjects},
                    "inventory": "packaging/release-subjects.json",
                    "release": release,
                    "step": step,
                    "targets": sorted(triples),
                },
                "internalParameters": {
                    "buildLevelClaim": V.LEVEL_CLAIM,
                    "generator": "packaging/release-evidence.py",
                },
                "resolvedDependencies": sorted(inputs, key=lambda i: i["name"]),
            },
            "runDetails": run,
        },
    }


# ---------------------------------------------------------------- generate


def dump(document):
    return (json.dumps(document, indent=2, sort_keys=True) + "\n").encode("utf-8")


def write_bytes(path, data):
    temp = path.with_name(path.name + ".tmp")
    temp.write_bytes(data)
    temp.replace(path)


def merge_sums(dist, sums_name, additions):
    """List `additions` in the sums file, sorted; a stale signature is removed."""
    path = dist / sums_name
    entries = V.parse_manifest(path.read_bytes())
    entries.update(additions)
    write_bytes(path, "".join(f"{entries[n]}  {n}\n" for n in sorted(entries)).encode("utf-8"))
    stale = dist / (sums_name + ".sig")
    if stale.exists():
        stale.unlink()


def subject_digests(dist, subjects):
    return {s["name"]: V.regular_file_digest(dist, s["name"]) for s in subjects}


def agree_with_sums(sums_name, listed, digests):
    subjects = {n: h for n, h in listed.items() if V.companion_kind(n) is None}
    stray = sorted(set(subjects) - set(digests))
    need(not stray, f"unclassified subject(s) in {sums_name}: {', '.join(stray)}")
    absent = sorted(set(digests) - set(subjects))
    need(not absent, f"primary subject(s) not listed in {sums_name}: {', '.join(absent)}")
    for name, digest in sorted(digests.items()):
        need(subjects[name] == digest, f"{name}: digest differs from {sums_name}")


def payload_expected(inv, dist, suffix):
    """{program: digest} for the binaries the package of `suffix` must install."""
    return {name[: -len(suffix) - 1]: V.regular_file_digest(dist, name) for name in inventory_binaries(inv, suffix)}


def generate(inv, dist, step, release, triples, source, root, env):
    dist = pathlib.Path(dist)
    need(step in inv.steps, f"unknown step {step}")
    need(_RELEASE.fullmatch(release) is not None, f"release name {release!r} is not a plain file token")
    subjects = resolve(inv, dist, step, triples)
    need(subjects, f"no primary subject resolves for step {step}: the inventory is empty for these targets")
    sums_name = inv.steps[step]
    need((dist / sums_name).is_file(), f"{sums_name} must exist before its evidence is generated")
    digests = subject_digests(dist, subjects)
    agree_with_sums(sums_name, V.parse_manifest((dist / sums_name).read_bytes()), digests)
    lock = read_lock(root) if any("cargo_package" in s for s in subjects) else None
    outputs = {}
    extra_inputs = {}
    for subject in subjects:
        kind, name = subject["class"], subject["name"]
        if kind == "recipe":
            continue
        if kind == "binary" and "vendored" in subject:
            document = vendored_sbom(subject, digests[name], root)
        elif kind == "binary":
            document = binary_sbom(subject, digests[name], source, lock)
        elif kind == "script":
            shipped = (pathlib.Path(root) / subject["source"]).read_bytes()
            need(sha256_bytes(shipped) == digests[name], f"{name}: the staged script differs from {subject['source']}")
            document = script_sbom(subject, digests[name])
        else:
            expected = payload_expected(inv, dist, subject["suffix"])
            need(expected, f"{name}: the inventory lists no payload binary for {subject['suffix']}")
            require_installed(name, installed_binaries(dist, name), expected)
            payload = []
            for binary in inventory_binaries(inv, subject["suffix"]):
                need((dist / (binary + V.SBOM_SUFFIX)).is_file(), f"{name}: payload binary {binary} has no SBOM in {dist}")
                bin_digest = V.regular_file_digest(dist, binary)
                payload.append((binary, bin_digest, V.regular_file_digest(dist, binary + V.SBOM_SUFFIX)))
                extra_inputs[binary] = bin_digest
            document = package_sbom(subject, digests[name], payload)
        outputs[name + V.SBOM_SUFFIX] = dump(document)
    context = build_context(root, env)
    byproducts = {n: sha256_bytes(d) for n, d in outputs.items()}
    statement = provenance_statement(
        inv, step, release, triples, subjects, digests, context, root, extra_inputs, byproducts
    )
    outputs[f"{release}.{step}{V.PROVENANCE_SUFFIX}"] = dump(statement)
    for name, data in outputs.items():
        write_bytes(dist / name, data)
    merge_sums(dist, sums_name, {n: sha256_bytes(d) for n, d in outputs.items()})
    return sorted(outputs)


# ------------------------------------------------------------------- check


def check(inv, dist, sums_names, triples, source, root):
    """Unsigned rehearsal of the offline verifier plus the inventory and cargo checks."""
    dist = pathlib.Path(dist)
    by_sums = {sums: step for step, sums in inv.steps.items()}
    manifests = {}
    for sums in sums_names:
        need(sums in by_sums, f"{sums} is not a sums file of the inventory")
        need((dist / sums).is_file(), f"{sums} is missing")
        manifests[sums] = V.parse_manifest((dist / sums).read_bytes())
    V.verify_evidence(dist, manifests)
    lock = None
    for sums, entries in manifests.items():
        step = by_sums[sums]
        subjects = resolve(inv, dist, step, triples)
        need(subjects, f"no primary subject resolves for step {step}: the inventory is empty for these targets")
        agree_with_sums(sums, entries, subject_digests(dist, subjects))
        classes = {}
        for name in sorted(entries):
            if V.companion_kind(name) == "provenance":
                statement = json.loads((dist / name).read_text(encoding="utf-8"))
                classes.update(statement["predicate"]["buildDefinition"]["externalParameters"]["classes"])
        for subject in subjects:
            name = subject["name"]
            need(
                classes.get(name) == subject["class"],
                f"{name}: provenance classifies it as {classes.get(name)!r}, the inventory as {subject['class']!r}",
            )
            if subject["class"] == "script":
                sbom = json.loads((dist / (name + V.SBOM_SUFFIX)).read_text(encoding="utf-8"))
                floor = [p["value"] for p in sbom["metadata"]["component"]["properties"] if p["name"] == V.FLOOR_PROPERTY]
                need(floor == [subject["python_floor"]], f"{name}: SBOM Python floor {floor} differs from the inventory {subject['python_floor']}")
            if subject["class"] != "binary" or "vendored" in subject:
                continue
            lock = lock or read_lock(root)
            document = json.loads((dist / (name + V.SBOM_SUFFIX)).read_text(encoding="utf-8"))
            crates = {(c["name"], c["version"]) for c in document.get("components", [])}
            closure, _, _ = locked_closure(source.metadata(subject["target"]), subject["cargo_package"], lock)
            missing = sorted({(c["name"], c["version"]) for c in closure.values()} - crates)
            need(
                not missing,
                f"{name}: SBOM lacks crate(s) of its locked build inventory: "
                + ", ".join(f"{n} {v}" for n, v in missing),
            )
            require_tree_covered(crates, source.tree(subject["cargo_package"], subject["target"]), name)


# --------------------------------------------------------------------- CLI


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("--inventory", default=str(DEFAULT_INVENTORY))
    parser.add_argument("--root", default=str(ROOT), help="source tree holding Cargo.lock")
    commands = parser.add_subparsers(dest="command", required=True)
    pre = commands.add_parser("preflight", help="inventory and publish-list checks, no dist needed")
    pre.add_argument("--workflow", help="release workflow whose files: list must match the inventory")
    gen = commands.add_parser("generate", help="write the companions of one step and list them in its sums file")
    gen.add_argument("--step", required=True)
    gen.add_argument("--dist-dir", default="dist")
    gen.add_argument("--release", required=True)
    gen.add_argument("--targets", required=True)
    chk = commands.add_parser("check", help="verify the evidence of the named sums files (unsigned)")
    chk.add_argument("--dist-dir", default="dist")
    chk.add_argument("--sums", action="append", required=True)
    chk.add_argument("--targets", required=True)
    args = parser.parse_args(argv)
    try:
        inv = load_inventory(args.inventory)
        if args.command == "preflight":
            workflow = pathlib.Path(args.workflow).read_text(encoding="utf-8") if args.workflow else None
            preflight(inv, args.root, workflow)
            print(f"release evidence preflight: {len(inv.subjects)} inventory entr(ies) classified")
        elif args.command == "generate":
            triples = requested_triples(inv, args.targets)
            names = generate(inv, args.dist_dir, args.step, args.release, triples, CargoSource(args.root), args.root, os.environ)
            print(f"release evidence: wrote {len(names)} companion(s) for step {args.step}")
        elif args.command == "check":
            check(inv, args.dist_dir, args.sums, requested_triples(inv, args.targets), CargoSource(args.root), args.root)
            print("release evidence check: PASS")
    except Exception as error:
        print(f"release evidence refused: {type(error).__name__}: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
