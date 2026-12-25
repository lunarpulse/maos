#!/usr/bin/env python3
"""Verify Ed25519(SHA256(SHA256SUMS)) and exact, unique artifact names, then the evidence.

No downloaded executable is run by this verifier and it opens no network
connection. A caller must supply the release public key obtained from the
trusted, built release tooling.

Everything except the Ed25519 primitive uses the standard library only; the
Python standard library has no Ed25519, so `cryptography` is imported at the
moment a signature is checked and nowhere else. 
Evidence (SBOM and SLSA provenance companions) is judged per signed manifest:

* no companion listed anywhere: prints `evidence: none` and passes, unless
  `--require-evidence` is given, which fails;
* `--check-evidence`: when companions are listed, the whole evidence is
  verified; every listed file is hashed in either case;
* `--require-evidence`: a FULL release: both signed manifests (SHA256SUMS and
  SHA256SUMS-packages), every subject with its companions, and no unlisted
  primary asset beside them; `--binaries-only` scopes it to SHA256SUMS for the
  first phase of a release job;
* companions listed and none of these flags given: the named artifacts are
  verified as before and the evidence is reported as not checked.

Every file is opened once without following symbolic links; a companion is
hashed and parsed from the same bytes.
"""
import argparse
import hashlib
import json
import os
import pathlib
import re
import stat
import sys

STATEMENT_TYPE = "https://in-toto.io/Statement/v1"
PREDICATE_TYPE = "https://slsa.dev/provenance/v1"
LEVEL_CLAIM = "SLSA_BUILD_LEVEL_1"
CLASSES = ("binary", "package", "script", "recipe")
SBOM_SUFFIX = ".cdx.json"
PROVENANCE_SUFFIX = ".provenance.intoto.json"
SBOM_HASH_PROPERTY = "maos:sbom-sha256"
FLOOR_PROPERTY = "maos:python-floor"
DEFAULT_SUMS = "SHA256SUMS"
PACKAGES_SUMS = "SHA256SUMS-packages"
FULL_SUMS = (DEFAULT_SUMS, PACKAGES_SUMS)

_NAME_CHARS = r"[A-Za-z0-9_.~+-]+"
_ENTRY = re.compile(r"([0-9a-f]{64})  (" + _NAME_CHARS + ")")
_ENVELOPE = re.compile(r"SHA256SUMS(-[A-Za-z0-9_]+)?(\.sig)?")
_GIT_COMMIT = re.compile(r"[0-9a-f]{40}")
_FLOOR = re.compile(r"[0-9]+\.[0-9]+")
_SERIAL = re.compile(r"urn:uuid:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
_HEX = re.compile(r"[0-9a-f]+")
# CycloneDX 1.5 enumerations used by the generated documents.
_COMPONENT_TYPES = (
    "application", "framework", "library", "container", "platform", "operating-system",
    "device", "device-driver", "firmware", "file", "machine-learning-model", "data",
)
_HASH_ALGORITHMS = (
    "MD5", "SHA-1", "SHA-256", "SHA-384", "SHA-512", "SHA3-256", "SHA3-384", "SHA3-512",
    "BLAKE2b-256", "BLAKE2b-384", "BLAKE2b-512", "BLAKE3",
)


def companion_kind(name):
    """Return 'sbom', 'provenance' or None for a file name."""
    if name.endswith(SBOM_SUFFIX):
        return "sbom"
    if name.endswith(PROVENANCE_SUFFIX):
        return "provenance"
    return None


def parse_manifest(manifest):
    entries = {}
    for line in manifest.decode("utf-8").splitlines():
        match = _ENTRY.fullmatch(line)
        if match is None or match[2] in entries:
            raise ValueError("malformed or duplicate SHA256SUMS entry")
        entries[match[2]] = match[1]
    return entries


def check_signature(pubkey, signature, manifest):
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

    Ed25519PublicKey.from_public_bytes(bytes.fromhex(pubkey)).verify(
        signature, hashlib.sha256(manifest).digest()
    )


def _need(condition, message):
    if not condition:
        raise ValueError(message)


# ------------------------------------------------------------ file access


def _alias(name):
    """GitHub stores a release asset named with `~` under a name with `.` instead."""
    return name.replace("~", ".")


def _open_regular(path, name):
    """Open `path` once, never through a symbolic link, only if it is a regular file."""
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    try:
        descriptor = os.open(path, flags)
    except OSError:
        raise ValueError(f"not a regular artifact: {name}") from None
    try:
        if not stat.S_ISREG(os.fstat(descriptor).st_mode):
            raise ValueError(f"not a regular artifact: {name}")
    except BaseException:
        os.close(descriptor)
        raise
    return os.fdopen(descriptor, "rb")


def _path_of(directory, name):
    path = directory / name
    if "~" in name and not os.path.lexists(path) and os.path.lexists(directory / _alias(name)):
        path = directory / _alias(name)
    return path


def regular_file_digest(directory, name):
    _need(pathlib.Path(name).name == name, f"not a regular artifact: {name}")
    with _open_regular(_path_of(directory, name), name) as artifact:
        return hashlib.file_digest(artifact, "sha256").hexdigest()


def read_checked(directory, name, expected):
    """The bytes of a listed file, read once and proven to be the listed digest."""
    _need(pathlib.Path(name).name == name, f"not a regular artifact: {name}")
    with _open_regular(_path_of(directory, name), name) as artifact:
        data = artifact.read()
    _need(hashlib.sha256(data).hexdigest() == expected, f"SHA256 mismatch: {name}")
    return data


def read_envelope(directory, name):
    _need(_ENVELOPE.fullmatch(name) is not None, f"not a manifest name: {name}")
    with _open_regular(directory / name, name) as handle:
        return handle.read()


def read_signed_manifest(directory, name, pubkey):
    manifest = read_envelope(directory, name)
    check_signature(pubkey, read_envelope(directory, name + ".sig"), manifest)
    return parse_manifest(manifest)


# ----------------------------------------------------------- the documents


def _load_json(blobs, name):
    try:
        return json.loads(blobs[name].decode("utf-8"))
    except (ValueError, UnicodeDecodeError) as error:
        raise ValueError(f"{name}: not valid JSON: {error}") from None


def _field(document, name, *path, kind=None):
    """Walk `path` through nested objects; every miss is one named ValueError."""
    value = document
    for key in path:
        if not isinstance(value, dict) or key not in value:
            raise ValueError(f"{name}: missing {'.'.join(path)}")
        value = value[key]
    if kind is not None and not isinstance(value, kind):
        raise ValueError(f"{name}: {'.'.join(path)} must be {kind.__name__}")
    return value


def check_statement(name, document, entries):
    """Validate one provenance statement; return {subject: class}."""
    _need(isinstance(document, dict), f"{name}: statement is not an object")
    _need(document.get("_type") == STATEMENT_TYPE, f"{name}: not an in-toto Statement v1")
    _need(
        document.get("predicateType") == PREDICATE_TYPE,
        f"{name}: predicate is not SLSA provenance v1",
    )
    subjects = _field(document, name, "subject", kind=list)
    _need(subjects, f"{name}: statement names no subject")
    named = []
    for item in subjects:
        _need(isinstance(item, dict), f"{name}: malformed subject entry")
        subject = item.get("name")
        digest = item.get("digest")
        _need(
            isinstance(subject, str) and isinstance(digest, dict)
            and isinstance(digest.get("sha256"), str),
            f"{name}: subject needs a name and a sha256 digest",
        )
        _need(subject not in named, f"{name}: subject listed twice: {subject}")
        _need(
            subject in entries and companion_kind(subject) is None,
            f"{name}: statement names a subject its manifest does not list: {subject}",
        )
        _need(
            digest["sha256"] == entries[subject],
            f"{name}: digest mismatch for subject {subject}",
        )
        named.append(subject)
    definition = _field(document, name, "predicate", "buildDefinition", kind=dict)
    _need(
        isinstance(definition.get("buildType"), str) and definition["buildType"],
        f"{name}: buildDefinition.buildType missing",
    )
    classes = _field(definition, name, "externalParameters", "classes", kind=dict)
    _need(
        sorted(classes) == sorted(named),
        f"{name}: classes must name exactly the statement subjects",
    )
    for subject, kind in classes.items():
        _need(kind in CLASSES, f"{name}: unclassified subject {subject}: {kind!r}")
    claim = _field(definition, name, "internalParameters", "buildLevelClaim")
    _need(claim == LEVEL_CLAIM, f"{name}: the offline layer claims only {LEVEL_CLAIM}")
    inputs = _field(definition, name, "resolvedDependencies", kind=list)
    _need(
        any(
            isinstance(item, dict)
            and isinstance(item.get("digest"), dict)
            and isinstance(item["digest"].get("gitCommit"), str)
            and _GIT_COMMIT.fullmatch(item["digest"]["gitCommit"])
            for item in inputs
        ),
        f"{name}: no source revision among the build inputs",
    )
    run = _field(document, name, "predicate", "runDetails", kind=dict)
    builder = _field(run, name, "builder", "id")
    _need(isinstance(builder, str) and builder, f"{name}: builder id missing")
    byproducts = _field(run, name, "byproducts", kind=list)
    recorded = {}
    for item in byproducts:
        _need(
            isinstance(item, dict) and isinstance(item.get("name"), str)
            and isinstance(item.get("digest"), dict) and isinstance(item["digest"].get("sha256"), str),
            f"{name}: malformed byproduct",
        )
        listed = item["name"]
        _need(
            companion_kind(listed) == "sbom" and listed in entries,
            f"{name}: byproduct {listed} is not an SBOM its manifest lists",
        )
        _need(item["digest"]["sha256"] == entries[listed], f"{name}: digest mismatch for byproduct {listed}")
        recorded[listed] = True
    for subject, kind in classes.items():
        if kind != "recipe":
            _need(
                subject + SBOM_SUFFIX in recorded,
                f"{name}: no byproduct digest for the SBOM of {subject}",
            )
    return classes


def _check_hashes(name, owner, hashes, required):
    _need(isinstance(hashes, list), f"{name}: {owner} hashes must be a list")
    for item in hashes:
        _need(
            isinstance(item, dict) and item.get("alg") in _HASH_ALGORITHMS
            and isinstance(item.get("content"), str) and _HEX.fullmatch(item["content"]),
            f"{name}: {owner} has a malformed hash entry",
        )
    _need(not required or hashes, f"{name}: {owner} needs a hash")


def _check_component(name, component, refs):
    """CycloneDX 1.5 component: `type` and `name` are required, plus the used optional keys."""
    _need(isinstance(component, dict), f"{name}: component is not an object")
    _need(component.get("type") in _COMPONENT_TYPES, f"{name}: component type missing or unknown: {component.get('name')!r}")
    _need(isinstance(component.get("name"), str) and component["name"], f"{name}: component name missing")
    _need(isinstance(component.get("version", ""), str), f"{name}: component version must be a string")
    ref = component.get("bom-ref")
    if ref is not None:
        _need(isinstance(ref, str) and ref and ref not in refs, f"{name}: bom-ref missing or duplicated: {ref!r}")
        refs.add(ref)
    _check_hashes(name, f"component {component['name']}", component.get("hashes", []), False)
    for item in component.get("properties", []):
        _need(
            isinstance(item, dict) and isinstance(item.get("name"), str) and isinstance(item.get("value", ""), str),
            f"{name}: component {component['name']} has a malformed property",
        )


def check_cyclonedx(name, document):
    """The required keys of CycloneDX 1.5 and the shapes of what the generator emits."""
    _need(isinstance(document, dict), f"{name}: SBOM is not an object")
    _need(document.get("bomFormat") == "CycloneDX", f"{name}: not a CycloneDX document")
    _need(document.get("specVersion") == "1.5", f"{name}: specVersion must be 1.5")
    serial = document.get("serialNumber")
    _need(serial is None or (isinstance(serial, str) and _SERIAL.fullmatch(serial)), f"{name}: malformed serialNumber")
    version = document.get("version", 1)
    _need(isinstance(version, int) and not isinstance(version, bool) and version >= 1, f"{name}: version must be a positive integer")
    refs = set()
    metadata = _field(document, name, "metadata", kind=dict)
    root = _field(metadata, name, "component", kind=dict)
    _check_component(name, root, refs)
    tools = metadata.get("tools")
    _need(tools is None or isinstance(tools, (dict, list)), f"{name}: metadata.tools has the wrong shape")
    if isinstance(tools, dict):
        for tool in tools.get("components", []):
            _need(isinstance(tool, dict) and tool.get("type") in _COMPONENT_TYPES and isinstance(tool.get("name"), str),
                  f"{name}: malformed tool component")
    components = document.get("components", [])
    _need(isinstance(components, list), f"{name}: components must be a list")
    for component in components:
        _check_component(name, component, refs)
    dependencies = document.get("dependencies", [])
    _need(isinstance(dependencies, list), f"{name}: dependencies must be a list")
    for item in dependencies:
        _need(isinstance(item, dict) and item.get("ref") in refs, f"{name}: dependency names an unknown ref")
        targets = item.get("dependsOn", [])
        _need(isinstance(targets, list) and all(t in refs for t in targets), f"{name}: dependsOn names an unknown ref")


def _sha256_hashes(name, component):
    hashes = component.get("hashes")
    _need(isinstance(hashes, list), f"{name}: component {component.get('name')!r} has no hashes")
    values = [
        item.get("content")
        for item in hashes
        if isinstance(item, dict) and item.get("alg") == "SHA-256"
    ]
    _need(len(values) == 1 and isinstance(values[0], str), f"{name}: component needs one SHA-256 hash")
    return values[0]


def _property(component, key):
    for item in component.get("properties", []):
        if isinstance(item, dict) and item.get("name") == key:
            return item.get("value")
    return None


def check_sbom(name, document, subject, digest, kind, digests):
    """Validate one CycloneDX 1.5 SBOM against its subject's class and digest."""
    check_cyclonedx(name, document)
    root = document["metadata"]["component"]
    _need(root.get("name") == subject, f"{name}: names {root.get('name')!r}, not its subject {subject}")
    _need(_sha256_hashes(name, root) == digest, f"{name}: digest mismatch for subject {subject}")
    components = document.get("components", [])
    if kind == "script":
        _need(not components, f"{name}: a script SBOM lists zero third-party components")
        floor = _property(root, FLOOR_PROPERTY)
        _need(isinstance(floor, str) and _FLOOR.fullmatch(floor), f"{name}: script SBOM lacks a Python floor")
        return
    _need(components, f"{name}: a {kind} SBOM needs at least one component")
    if kind != "package":
        return
    for component in components:
        payload = component["name"]
        recorded = _sha256_hashes(name, component)
        _need(
            payload in digests,
            f"{name}: payload binary {payload} is not covered by a verified manifest; pass its --sums too",
        )
        _need(recorded == digests[payload], f"{name}: digest mismatch for payload {payload}")
        sbom_name = payload + SBOM_SUFFIX
        _need(
            _property(component, SBOM_HASH_PROPERTY) == digests.get(sbom_name),
            f"{name}: payload {payload} names a different SBOM digest than {sbom_name}",
        )


def check_manifest_evidence(directory, sums, entries, digests, blobs):
    companions = sorted(n for n in entries if companion_kind(n))
    subjects = sorted(n for n in entries if not companion_kind(n))
    _need(subjects, f"{sums}: lists no subject")
    class_of = {}
    for name in companions:
        if companion_kind(name) != "provenance":
            continue
        classes = check_statement(name, _load_json(blobs, name), entries)
        for subject, kind in classes.items():
            _need(subject not in class_of, f"{sums}: subject in two statements: {subject}")
            class_of[subject] = kind
    for subject in subjects:
        _need(subject in class_of, f"{sums}: subject without provenance: {subject}")
        sbom = subject + SBOM_SUFFIX
        if class_of[subject] == "recipe":
            _need(sbom not in entries, f"{sums}: a recipe carries no SBOM: {sbom}")
        else:
            _need(sbom in entries, f"{sums}: subject without SBOM: {subject}")
    for name in companions:
        if companion_kind(name) != "sbom":
            continue
        subject = name[: -len(SBOM_SUFFIX)]
        _need(subject in class_of, f"{sums}: SBOM names no subject of this manifest: {name}")
        check_sbom(
            name,
            _load_json(blobs, name),
            subject,
            entries[subject],
            class_of[subject],
            digests,
        )
    return len(subjects), len(companions)


# ------------------------------------------------------------ the release


def hash_listed(directory, manifests):
    """Hash every listed file once; return ({name: digest}, {companion: bytes})."""
    digests, blobs = {}, {}
    for sums, entries in manifests.items():
        for name, expected in entries.items():
            _need(name not in digests, f"listed in two manifests: {name}")
            if companion_kind(name):
                blobs[name] = read_checked(directory, name, expected)
            else:
                _need(regular_file_digest(directory, name) == expected, f"SHA256 mismatch: {name}")
            digests[name] = expected
    return digests, blobs


def reject_unlisted(directory, digests, primary):
    """No companion (and, for a full release, no primary asset) may sit unlisted beside the release.

    A GitHub dot-name is accepted only for a listed tilde-name whose own file is absent.
    """
    known = set(digests) | {
        _alias(n) for n in digests if "~" in n and not os.path.lexists(directory / n)
    }
    envelope = {n for sums in FULL_SUMS for n in (sums, sums + ".sig")}
    for path in sorted(directory.iterdir()):
        name = path.name
        if name in known:
            continue
        if companion_kind(name):
            raise ValueError(f"evidence companion not listed in a signed manifest: {name}")
        if not primary or path.is_dir() and not path.is_symlink():
            continue
        if name not in envelope:
            raise ValueError(f"primary asset not listed in a signed manifest: {name}")


def verify_evidence(directory, manifests, digests=None, blobs=None):
    """Check the evidence of each manifest; listed files are hashed here unless already done."""
    directory = pathlib.Path(directory)
    if digests is None:
        digests, blobs = hash_listed(directory, manifests)
        reject_unlisted(directory, digests, False)
    subjects = companions = 0
    for sums, entries in manifests.items():
        found = check_manifest_evidence(directory, sums, entries, digests, blobs)
        subjects += found[0]
        companions += found[1]
    return subjects, companions


def verify(directory, pubkey, names, sums=None, evidence=None, binaries_only=False):
    """Verify signed manifests, the named artifacts and, by mode, the evidence.

    `evidence` is None, "check" or "require". Returns "none", "unchecked" or
    "verified". "require" means a full release (both manifests) unless
    `binaries_only` scopes it to SHA256SUMS.
    """
    directory = pathlib.Path(directory)
    _need(not binaries_only or evidence is not None, "--binaries-only scopes an evidence check")
    if sums is None:
        full = not binaries_only and (evidence == "require" or (evidence == "check" and (directory / PACKAGES_SUMS).exists()))
        sums = FULL_SUMS if full else (DEFAULT_SUMS,)
    sums = tuple(sums)
    _need(len(set(sums)) == len(sums), "the same manifest was named twice")
    absent = ()
    if evidence == "require":
        wanted = (DEFAULT_SUMS,) if binaries_only else FULL_SUMS
        _need(
            set(sums) == set(wanted),
            "--require-evidence verifies " + ("the binary manifest only" if binaries_only else "a full release")
            + f": --sums must be exactly {', '.join(wanted)}",
        )
        absent = tuple(n for n in sums if not os.path.lexists(directory / n))
        sums = tuple(n for n in sums if n not in absent)
    manifests = {name: read_signed_manifest(directory, name, pubkey) for name in sums}
    if absent:
        if not any(companion_kind(n) for entries in manifests.values() for n in entries):
            print("evidence: none")
            raise ValueError("evidence required, but the release lists no SBOM or provenance")
        raise ValueError(f"a full release needs its manifest(s): {', '.join(absent)}")
    if not names and evidence is None:
        raise ValueError("at least one artifact is required")
    listed = {}
    for entries in manifests.values():
        for name, digest in entries.items():
            if name in listed:
                raise ValueError(f"listed in two manifests: {name}")
            listed[name] = digest
    for name in names:
        if name not in listed or pathlib.Path(name).name != name:
            raise ValueError(f"missing exact manifest filename: {name}")
        if regular_file_digest(directory, name) != listed[name]:
            raise ValueError(f"SHA256 mismatch: {name}")
    if names:
        print("verified signature and exact artifact hashes: " + ", ".join(names))
    digests = blobs = None
    if evidence is not None:
        digests, blobs = hash_listed(directory, manifests)
        reject_unlisted(directory, digests, evidence == "require")
    if not any(companion_kind(name) for name in listed):
        print("evidence: none")
        if evidence == "require":
            raise ValueError("evidence required, but the release lists no SBOM or provenance")
        return "none"
    if evidence is None:
        print("evidence: listed, not checked (use --check-evidence or --require-evidence)")
        return "unchecked"
    subjects, companions = verify_evidence(directory, manifests, digests, blobs)
    print(
        f"evidence: verified, {subjects} subject(s), {companions} companion(s), "
        "SLSA Build L1 offline layer"
    )
    return "verified"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("--directory", default=".")
    parser.add_argument("--pubkey", required=True)
    parser.add_argument(
        "--sums",
        action="append",
        help=f"signed manifest to verify; repeatable (default {DEFAULT_SUMS}; "
        f"{DEFAULT_SUMS} and {PACKAGES_SUMS} under --require-evidence); its signature is NAME.sig",
    )
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--check-evidence", action="store_true", help="verify evidence when the release has it")
    group.add_argument("--require-evidence", action="store_true", help="fail unless the full release has verified evidence")
    parser.add_argument("--binaries-only", action="store_true", help="scope the evidence check to SHA256SUMS (first phase of a release job)")
    parser.add_argument("names", nargs="*")
    args = parser.parse_args()
    mode = "require" if args.require_evidence else "check" if args.check_evidence else None
    try:
        verify(args.directory, args.pubkey, args.names, args.sums, mode, args.binaries_only)
    except Exception as error:
        print(f"release verification refused: {type(error).__name__}: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
