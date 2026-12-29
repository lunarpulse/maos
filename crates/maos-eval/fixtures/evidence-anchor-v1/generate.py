#!/usr/bin/env python3
"""Golden fixture generator for Epic 37, evidence-anchor-v1 (story 37.0).

Python >= 3.9, standard library only.  No clock, no randomness, no network, no
MAOS product code.  Byte truth: contract maos.e37.seams v1.1.0, the C2SP texts
tlog-witness, tlog-cosignature and signed-note v1.1.0, and RFC 6962 / RFC 9162
tree rules.  The frozen E36 generator is imported as a library.

Usage
    python3 generate.py                  write the directory this file lives in
    python3 generate.py --check          regenerate in memory, compare every byte
    python3 generate.py --out DIR        write the generated tree to DIR
    python3 generate.py --requests FILE  write the ML-DSA-44 signing requests to FILE

ML-DSA-44 signatures are never computed here.  An external signer reads the
requests file
    {"schema": "maos.mldsa-requests.v1",
     "requests": [{"label", "seed_hex", "message_hex", "context_hex"}]}
derives the key from the 32-byte FIPS 204 seed xi (seed_hex), signs message_hex
with pure ML-DSA.Sign under context_hex, and writes
inputs/crypto/mldsa-captured.json
    {"schema": "maos.mldsa-captured.v1", "producer": "<tool and version>",
     "signatures": [{"label", "seed_hex", "message_sha256", "context_hex",
                     "public_key_hex", "signature_hex"}]}
"""
from __future__ import annotations

import sys

sys.dont_write_bytecode = True  # neither this tree nor the frozen E36 tree may get a __pycache__

import argparse
import base64
import hashlib
import json
import os

HERE = os.path.dirname(os.path.abspath(__file__))
E36_DIR = os.path.join(os.path.dirname(HERE), "evidence-core-v1")
if not os.path.isfile(os.path.join(E36_DIR, "generate.py")):
    raise SystemExit("generate.py: the frozen E36 generator is not at %s" % E36_DIR)
sys.path.insert(0, E36_DIR)
import generate as e36  # noqa: E402

if getattr(e36, "REVISION", None) != "evidence-core-v1":
    raise SystemExit("generate.py: 'import generate' did not load the E36 generator")

# The integrator fills these three.
E36_COMMIT = "53b10f88bf392b7734be410c7f196a5342ebe1e6"
VERIFY_SHA = "4cea07cb8bfd10131c1f3d4e3e88370be02b170113600aca2215f3de5a09f5aa"
NOTE_SHA = "9e986bf1c03a8f73840b338cba0a4506716de38b79d6d9e06bc6c282d537ac6c"

REVISION = "evidence-anchor-v1"
CONTRACT_VERSION = "1.1.0"
MANIFEST_SCHEMA = "maos.golden-fixture.v1"
CAPTURE_REL = "inputs/crypto/mldsa-captured.json"
ACVP_REL = "inputs/crypto/acvp-ml-dsa-44-sigver.json"
SECOND_REL = "inputs/crypto/second-implementation.json"  # torchwood and crypto/mldsa, run outside
HAND_WRITTEN = ("LICENSES/Apache-2.0.txt", "README.md", "generate.py", CAPTURE_REL, ACVP_REL, SECOND_REL)
GENERATOR_AUTHOR = (
    "Murat, BMad Master Test Architect agent: a session separate from the builder of "
    "stories 37.6 and 37.7"
)
GENERATOR_METHOD = (
    "written from contract.yaml maos.e37.seams v1.1.0 and the public C2SP texts before any "
    "E37 product code existed; stdlib only; imports the frozen E36 fixture generator as a "
    "library; no MAOS product code read, imported or called; ML-DSA-44 signatures and the "
    "ACVP sigVer set are captured outside and kept byte for byte"
)

sha = e36.sha
b64 = e36.b64
pretty = e36.pretty
ORIGIN = e36.ORIGIN
OTHER_ORIGIN = e36.OTHER_ORIGIN

SEED_PREFIX = "maos-golden-evidence-anchor-v1/seed/"
T0 = 1_800_000_000  # the virtual Host clock; no real clock is read


def require(cond, msg):
    if not cond:
        raise SystemExit("generate.py: " + msg)


def read_disk(rel):
    with open(os.path.join(HERE, *rel.split("/")), "rb") as f:
        return f.read()


def on_disk(rel):
    return os.path.isfile(os.path.join(HERE, *rel.split("/")))


def u64be(n):
    return n.to_bytes(8, "big")


def flip(data, index):
    return data[:index] + bytes([data[index] ^ 1]) + data[index + 1 :]


# ---------------------------------------------------------------------------
# 1. ML-DSA-44: captured outside, looked up here
# ---------------------------------------------------------------------------

MLDSA_PK_BYTES = 1312
MLDSA_SIG_BYTES = 2420
MLDSA_PROBE = b"maos-golden-evidence-anchor-v1/mldsa-public-key-probe"
_MLDSA = {"requests": None, "capture": None}


def mldsa_seed(label):
    return sha((SEED_PREFIX + "mldsa-44/" + label).encode("utf-8"))


def _capture():
    if _MLDSA["capture"] is None:
        require(on_disk(CAPTURE_REL), "%s is missing; produce it from --requests" % CAPTURE_REL)
        doc = json.loads(read_disk(CAPTURE_REL).decode("utf-8"))
        require(doc.get("schema") == "maos.mldsa-captured.v1", "captured file: wrong schema")
        require(isinstance(doc.get("producer"), str) and doc["producer"], "captured file: no producer")
        table, pubs = {}, {}
        for e in doc["signatures"]:
            key = (e["label"], e["message_sha256"], e["context_hex"])
            require(key not in table, "captured file: duplicate entry for %s" % e["label"])
            require(e["seed_hex"] == mldsa_seed(e["label"]).hex(), "captured file: wrong seed for %s" % e["label"])
            pk, sig = bytes.fromhex(e["public_key_hex"]), bytes.fromhex(e["signature_hex"])
            require(len(pk) == MLDSA_PK_BYTES and len(sig) == MLDSA_SIG_BYTES, "captured file: wrong length")
            require(pubs.setdefault(e["label"], pk) == pk, "captured file: two public keys for %s" % e["label"])
            table[key] = (pk, sig)
        require(len(set(pubs.values())) == len(pubs), "captured file: two labels share a public key")
        _MLDSA["capture"] = (doc["producer"], table)
    return _MLDSA["capture"]


def mldsa(label, message, context=b""):
    """(public_key, signature) for one captured ML-DSA-44 signature."""
    key = (label, sha(message).hex(), context.hex())
    if _MLDSA["requests"] is not None:
        _MLDSA["requests"][key] = {
            "label": label,
            "seed_hex": mldsa_seed(label).hex(),
            "message_hex": message.hex(),
            "context_hex": context.hex(),
        }
        return bytes(MLDSA_PK_BYTES), bytes(MLDSA_SIG_BYTES)
    table = _capture()[1]
    require(key in table, "no captured signature for label=%s message_sha256=%s context=%s" % key)
    return table[key]


def mldsa_public(label):
    return mldsa(label, MLDSA_PROBE)[0]


def capture_producer():
    return "(requests mode)" if _MLDSA["requests"] is not None else _capture()[0]


# ---------------------------------------------------------------------------
# 2. cosignature formats, key ids, note lines, witnesses
# ---------------------------------------------------------------------------

T_LOG_ED25519, T_COSIG_ED25519, T_COSIG_MLDSA = 0x01, 0x04, 0x06


def cosig_message_ed25519(timestamp, origin, size, root):
    """type 0x04: 'cosignature/v1', 'time <t>', then the note text."""
    return b"cosignature/v1\ntime %d\n" % timestamp + e36.note_text(origin, size, root)


def cosig_message_mldsa(name, timestamp, origin, size, root, start=0):
    """type 0x06: the CosignedSubtree structure."""
    n, o = name.encode("utf-8"), origin.encode("utf-8")
    require(1 <= len(n) <= 255 and 1 <= len(o) <= 255, "name or origin length")
    return (
        b"subtree/v1\n\x00" + bytes([len(n)]) + n + u64be(timestamp) + bytes([len(o)]) + o
        + u64be(start) + u64be(size) + root
    )


def witness_id4(name, sigtype, pub):
    return sha(name.encode("utf-8") + b"\n" + bytes([sigtype]) + pub)[:4]


def vkey_string(name, sigtype, pub):
    return "%s+%s+%s" % (name, witness_id4(name, sigtype, pub).hex(), b64(bytes([sigtype]) + pub))


def maos_key_id(algorithm, pub):
    return sha(b"maos.key-id.v1\n" + algorithm.encode("ascii") + b"\n" + pub)[:16].hex()


def note_line(name, payload):
    return "\u2014 ".encode("utf-8") + name.encode("utf-8") + b" " + b64(payload).encode("ascii") + b"\n"


class Witness:
    """One cosigning key of a witness.  A dual-key witness is two objects with one name."""

    def __init__(self, label, name, sigtype=T_COSIG_ED25519):
        require(sigtype in (T_COSIG_ED25519, T_COSIG_MLDSA), "witness signature type")
        self.label, self.name, self.sigtype = label, name, sigtype
        if sigtype == T_COSIG_ED25519:
            self.algorithm = "Ed25519"
            self.seed = sha((SEED_PREFIX + "ed25519/" + label).encode("utf-8"))
            self._key = e36.Key(label, self.seed)
        else:
            self.algorithm = "ML-DSA-44"
            self.seed = mldsa_seed(label)
            self._key = None

    @property
    def pub(self):
        return self._key.pub if self._key else mldsa_public(self.label)

    @property
    def id4(self):
        return witness_id4(self.name, self.sigtype, self.pub)

    @property
    def vkey(self):
        return vkey_string(self.name, self.sigtype, self.pub)

    @property
    def key_id(self):
        return maos_key_id(self.algorithm, self.pub)

    def message(self, timestamp, size, root, origin=ORIGIN):
        if self.sigtype == T_COSIG_ED25519:
            return cosig_message_ed25519(timestamp, origin, size, root)
        return cosig_message_mldsa(self.name, timestamp, origin, size, root)

    def payload(self, timestamp, size, root, origin=ORIGIN):
        msg = self.message(timestamp, size, root, origin)
        sig = self._key.sign(msg) if self._key else mldsa(self.label, msg)[1]
        return self.id4 + u64be(timestamp) + sig

    def line(self, timestamp, size, branch="main", origin=ORIGIN, root=None):
        root = root_of(branch, size) if root is None else root
        return note_line(self.name, self.payload(timestamp, size, root, origin))


W1 = Witness("w1", "witness-one.example/maos-golden/w1")
W2 = Witness("w2", "witness-two.example/maos-golden/w2")
UNKNOWN = Witness("unknown", "unknown.example/maos-golden/u1")
W1_OTHER_KEY = Witness("w1-other-key", W1.name)
W1_PQ = Witness("w1-mldsa", W1.name, T_COSIG_MLDSA)
PQ_UTF8 = Witness("utf8-mldsa", "w\u00eftness.example/mldsa-\u03c0", T_COSIG_MLDSA)

URLS = {W1.name: "https://witness-one.example/maos", W2.name: "https://witness-two.example/maos"}

# ---------------------------------------------------------------------------
# 3. RFC 6962 tree over synthetic leaves, consistency proofs, notes, requests
# ---------------------------------------------------------------------------

FORKS = {"main": None, "fork-after-5": 5}
LEAF_RULE = (
    "leaf_hash(i) = SHA-256(0x00 || 'maos-golden-evidence-anchor-v1/<branch>/leaf/<i>'); "
    "branch is 'main', and a fork shares main's leaves below its fork point "
    "(fork-after-5 shares leaves 0..4); node = SHA-256(0x01 || left || right)"
)
_TREE = {}


def node_hash(left, right):
    return sha(b"\x01" + left + right)


def split(n):
    return 1 << ((n - 1).bit_length() - 1)


def leaf_hash(branch, i):
    if FORKS[branch] is not None and i < FORKS[branch]:
        branch = "main"
    return sha(b"\x00" + ("maos-golden-evidence-anchor-v1/%s/leaf/%d" % (branch, i)).encode("ascii"))


def tree_hash(branch, start, end):
    if end == start:
        return sha(b"")
    if end - start == 1:
        return leaf_hash(branch, start)
    key = (branch, start, end)
    if key not in _TREE:
        k = split(end - start)
        _TREE[key] = node_hash(tree_hash(branch, start, start + k), tree_hash(branch, start + k, end))
    return _TREE[key]


def root_of(branch, size):
    return tree_hash(branch, 0, size)


def proof_ranges(m, n):
    """RFC 6962 section 2.1.2: the leaf ranges whose hashes prove size m inside size n."""
    require(0 <= m <= n, "proof sizes")
    out = []

    def sub(m, start, end, complete):
        if m == end - start:
            if not complete:
                out.append((start, end))
            return
        k = split(end - start)
        if m <= k:
            sub(m, start, start + k, complete)
            out.append((start + k, end))
        else:
            sub(m - k, start + k, end, False)
            out.append((start, start + k))

    if 0 < m < n:
        sub(m, 0, n, True)
    return out


def proof(m, n, branch="main"):
    return [tree_hash(branch, s, e) for s, e in proof_ranges(m, n)]


def roots_from_proof(m, n, path, old_root):
    """RFC 9162 section 2.1.4.2 for 0 < m < n: (old root, new root, path consumed exactly)."""
    path = list(path)
    if m & (m - 1) == 0:
        path.insert(0, old_root)
    fn, sn = m - 1, n - 1
    while fn & 1:
        fn, sn = fn >> 1, sn >> 1
    fr = sr = path[0]
    for c in path[1:]:
        if sn == 0:
            return None, None, False
        if fn & 1 or fn == sn:
            fr, sr = node_hash(c, fr), node_hash(c, sr)
            while not fn & 1 and fn != 0:
                fn, sn = fn >> 1, sn >> 1
        else:
            sr = node_hash(sr, c)
        fn, sn = fn >> 1, sn >> 1
    return fr, sr, sn == 0


def consistency_ok(m, n, path, old_root, new_root):
    if m > n:
        return False
    if m == n:
        return not path and old_root == new_root
    if m == 0:
        return not path
    if not path:
        return False
    old, new, done = roots_from_proof(m, n, path, old_root)
    return done and old == old_root and new == new_root


def opaque_tree(m, n):
    """A consistent (proof, old root, new root) for sizes too large to build from leaves."""
    require(m & (m - 1) != 0, "opaque_tree needs m that is not a power of two")
    path = [sha((SEED_PREFIX + "opaque-node/%d-%d" % r).encode("ascii")) for r in proof_ranges(m, n)]
    old, new, done = roots_from_proof(m, n, path, b"")
    require(done, "opaque proof")
    return path, old, new


def host_note(size, root, origin=ORIGIN):
    return e36.signed_note(origin, size, root, [e36.KEY_E])


def note_of(size, branch="main", lines=(), origin=ORIGIN, root=None):
    """The stored note: the Host line, then witness lines in the order they were appended."""
    root = root_of(branch, size) if root is None else root
    return host_note(size, root, origin) + b"".join(lines)


def cp(size, branch="main", lines=(), root=None, signed_at=None):
    root = root_of(branch, size) if root is None else root
    d = {"size": size, "root": root.hex(), "note": note_of(size, branch, lines, root=root).decode("utf-8")}
    if signed_at is not None:
        d["signed_at_unix"] = signed_at
    return d


def request_body(old, path, note):
    return b"old %d\n" % old + b"".join(b64(h).encode("ascii") + b"\n" for h in path) + b"\n" + note


# ---------------------------------------------------------------------------
# 4. registry, cases, verdict and policy helpers
# ---------------------------------------------------------------------------

REGISTRY = []  # (case_id, group, fn)
GROUP_ORDER = [
    "crypto", "witness_wire", "host_scenarios", "offline", "verifier_witness",
    "tail", "algorithms", "inclusion_proof", "hostile", "air_gap",
]
# contract fixture.case_groups; slices B and C add their groups to this dict
CASE_GROUPS = {
    "crypto": """ed25519_cosignature_vectors ml_dsa_44_acvp_sigver_subset ml_dsa_44_torchwood_captured_lines
        cosignature_messages key_id_vectors_type_0x04_0x06 consistency_proof_vectors_across_sizes""".split(),
    "witness_wire": """request_old_zero request_with_proof request_proof_over_63 response_200_one_line
        response_200_two_witnesses response_200_unknown_key_ignored response_409_size response_409_twice
        response_422 response_403 response_404 response_400 response_429_retry_after response_oversize
        response_noncanonical_base64""".split(),
    "host_scenarios": """reachable_first_cosignature reachable_advances restart_between_send_and_store
        unreachable_refused unreachable_timeout unreachable_5xx rate_limited_is_not_unreachable
        recovered_after_outage stale_pointer_409_then_200 claims_ahead_printed_as_a_claim
        behind_witness_from_verified_pointer conflict_422_twice conflict_409_twice key_rejected_403
        origin_unknown_404 bad_signature_in_200 line_for_other_size timestamp_in_future_kept_with_skew_row
        duplicate_line old_size_inside_expired_block pinned_checkpoint_survives_prune proof_over_63_lines
        proof_self_verified_before_post hung_witness_does_not_delay_heads hung_dns_name_of_two_witnesses
        four_oh_nine_forever_no_spin export_ask_one_post_only export_wait_bounded_with_stuck_worker
        cut_back_to_witnessed_head_no_new_append restore_then_appends_past_witnessed_size_conflict
        clone_under_one_origin dual_key_witness_one_pointer append_unaffected_by_witness_state
        host_key_as_witness_refused_at_boot""".split(),
    "offline": """request_file_roundtrip import_ok import_other_origin import_other_size import_unknown_key
        import_flipped_bit import_409_body import_replay_older import_empty""".split(),
    "air_gap": """no_witness_configured_status air_gap_build_has_no_client
        offline_commands_open_no_socket""".split(),
}


class Case:
    """files: name -> bytes; a name under inputs/ is shared, any other sits in the case directory.
    bundle: an e36.Bundle or a {member: bytes} dict.  inputs: further (shared) input paths."""

    def __init__(self, what, expected, files=None, inputs=None, bundle=None, args=(), history="host"):
        self.what, self.expected, self.bundle, self.history = what, expected, bundle, history
        self.files, self.inputs, self.args = files or {}, list(inputs or []), list(args)


def case(group, cid):
    def deco(fn):
        REGISTRY.append((cid, group, fn))
        return fn

    return deco


NOT_WITNESSED = "not externally witnessed"
WITNESSED = "externally witnessed"


def verdict(exit_code, classes=(), counts=None, payload_states=None, resumed=(),
            witness=NOT_WITNESSED, witness_checkpoint=None):
    """The seven compared keys of a verifier case."""
    d = e36.X(exit_code, classes, counts, payload_states, resumed)
    d["witness"] = witness
    d["witness_checkpoint"] = witness_checkpoint
    return d


def checkpoint_report(witness_size, head_size, quorum):
    require(quorum in ("met", "not_met", "not_checked"), "quorum value")
    return {"witness_size": witness_size, "head_size": head_size, "host_signature": "ok", "quorum": quorum}


def policy_text(witnesses, quorum, groups=(), logs=(), extra=()):
    """witnesses: [(name, vkey)] or [(name, vkey, url)]; groups: [(name, 'all'|'any'|k, [members])];
    logs: [(vkey,)] or [(vkey, url)]; quorum: a name, 'none', or None to leave the line out."""
    out = ["log " + " ".join(item) for item in logs]
    out += ["witness " + " ".join(item) for item in witnesses]
    out += ["group %s %s %s" % (name, rule, " ".join(members)) for name, rule, members in groups]
    out += list(extra)
    if quorum is not None:
        out.append("quorum %s" % quorum)
    return ("\n".join(out) + "\n").encode("utf-8")


# ---------------------------------------------------------------------------
# 5. scenario vocabulary (data-only groups)
# ---------------------------------------------------------------------------

CONVENTIONS = {
    "clock": "virtual; the Host clock is clock_unix + at_secs",
    "posts": "every POST the worker starts, in order; delivered false: the transport never hands it to a witness",
    "witness_script": "consumed in order by the POSTs to that witness; repeat true answers every further POST",
    "null": "no value",
}


def config_entry(*keys):
    name = keys[0].name
    return " ".join([name] + [k.vkey for k in keys] + [URLS[name]])


def config(entries, interval=300, timeout=15, export_wait=20):
    return {
        "audit_witnesses": [config_entry(*keys) for keys in entries],
        "audit_witness_interval_secs": interval,
        "audit_witness_timeout_secs": timeout,
        "audit_witness_export_wait_secs": export_wait,
    }


def seen(size, secs, branch="main"):
    """A verified cosigned pointer: (size, root, cosignature time)."""
    return (size, root_of(branch, size), T0 + secs)


def row(w, state, code=None, cosigned=None, claimed=None, sent=None, next_try=None):
    d = {
        "name": w.name, "state": state, "code": code,
        "cosigned_size": None, "cosigned_root": None, "cosigned_unix": None,
        "claimed_size": claimed, "sent_size": sent,
    }
    if cosigned is not None:
        d.update(cosigned_size=cosigned[0], cosigned_root=cosigned[1].hex(), cosigned_unix=cosigned[2])
    if next_try is not None:
        d["next_try_unix"] = next_try
    return d


def post(secs, w, old, note, path=(), delivered=True):
    return {
        "at_secs": secs, "witness": w.name, "url": URLS[w.name] + "/add-checkpoint",
        "delivered": delivered, "body": request_body(old, path, note).decode("utf-8"),
    }


def answer(status, body="", headers=None, **extra):
    d = {"status": status, "headers": headers or {}, "body": body}
    d.update(extra)
    return d


def ok(*lines, **extra):
    return answer(200, b"".join(lines).decode("utf-8"), **extra)


def claim(size, **extra):
    return answer(409, "%d\n" % size, {"Content-Type": "text/x.tlog.size"}, **extra)


def transport(kind, **extra):
    d = {"transport": kind}
    d.update(extra)
    return d


def ev(secs, event, **extra):
    d = {"at_secs": secs, "event": event}
    d.update(extra)
    return d


def jr(name, w=W1):
    return {"row": name, "witness": w.name}


def base_input(schema):
    return {
        "schema": schema,
        "origin": ORIGIN,
        "host_vkey": e36.KEY_E.vkey(ORIGIN),
        "clock_unix": T0,
        "leaf_rule": LEAF_RULE,
        "conventions": CONVENTIONS,
    }


def scen(rows, checkpoints, events, script, posts, after, journal=(), checkpoints_after=None,
         entries=((W1,),), interval=300, timeout=15, export_wait=20, given=None, expect=None):
    inp = base_input("maos.anchor-scenario.v1")
    inp["config"] = config(entries, interval, timeout, export_wait)
    inp["host_before"] = {"witness_rows": rows, "checkpoints": checkpoints}
    inp["witness_script"] = script
    inp["events"] = events
    if given:
        inp["given"] = given
    exp = {
        "schema": "maos.anchor-scenario-expected.v1",
        "posts": posts,
        "witnesses": after,
        "journal": list(journal),
        "checkpoints": checkpoints if checkpoints_after is None else checkpoints_after,
    }
    exp.update(expect or {})
    return inp, exp


def one(what, parts, files=None):
    inp, exp = parts
    all_files = {"scenario.json": pretty(inp)}
    all_files.update(files or {})
    return Case(what, exp, files=all_files)


def many(what, variants, files=None):
    """variants: [(name, (input, expected))], each run alone from its own state."""
    inp = {"schema": "maos.anchor-scenario-variants.v1", "variants": [dict(name=n, **p[0]) for n, p in variants]}
    exp = {
        "schema": "maos.anchor-scenario-variants-expected.v1",
        "variants": [dict(name=n, **p[1]) for n, p in variants],
    }
    return one(what, (inp, exp), files)


def interval_once(size, answers, after, journal=(), posts_old=0, **kw):
    """Never cosigned (or cosigned posts_old), one due interval, one head."""
    if posts_old:
        line = W1.line(T0 - 300, posts_old)
        before = [row(W1, "witnessing", cosigned=seen(posts_old, -300))]
        cps = [cp(posts_old, lines=[line]), cp(size)]
    else:
        before, cps = [row(W1, "never")], [cp(size)]
    posts = [post(0, W1, posts_old, note_of(size), proof(posts_old, size)) for _ in answers]
    return scen(before, cps, [ev(0, "interval")], {W1.name: answers}, posts, [after], journal, **kw)


# ---------------------------------------------------------------------------
# 6. crypto
# ---------------------------------------------------------------------------


def key_record(w):
    return {"vkey": w.vkey, "seed_hex": w.seed.hex(), "public_key_hex": w.pub.hex()}


def vector_case(what, vectors, keys, extra_input=None, inputs=None):
    """vectors: [(name, key, note bytes, line bytes, verdict)]"""
    inp = {"schema": "maos.cosignature-vectors.v1", "keys": [key_record(k) for k in keys]}
    inp.update(extra_input or {})
    inp["vectors"] = [
        {"name": n, "vkey": k.vkey, "note": note.decode("utf-8"), "line": line.decode("utf-8")}
        for n, k, note, line, _ in vectors
    ]
    exp = {"vectors": [{"name": n, "verdict": v} for n, _, _, _, v in vectors]}
    return Case(what, exp, files={"vectors.json": pretty(inp)}, inputs=inputs, history="verifier_only")


@case("crypto", "ed25519_cosignature_vectors")
def c_ed25519_vectors(cid):
    note8, note_big_root = note_of(8), sha((SEED_PREFIX + "opaque-root").encode("ascii"))
    root8 = root_of("main", 8)
    good = W1.payload(T0, 8, root8)

    def on8(name, payload, v, who=W1):
        return (name, W1, note8, note_line(who.name, payload), v)

    vectors = [
        on8("valid_w1_size_8", good, "valid"),
        ("valid_w2_nine_digit_size", W2, note_of(123456789, root=note_big_root),
         W2.line(T0 + 1, 123456789, root=note_big_root), "valid"),
        on8("flipped_signature_bit", flip(good, 12), "signature_invalid"),
        on8("timestamp_changed_after_signing", good[:4] + u64be(T0 + 1) + good[12:], "signature_invalid"),
        on8("signed_over_other_size", W1.payload(T0, 7, root_of("main", 7)), "signature_invalid"),
        on8("signed_over_other_root", W1.payload(T0, 8, root_of("fork-after-5", 8)), "signature_invalid"),
        on8("signed_over_other_origin", W1.payload(T0, 8, root8, OTHER_ORIGIN), "signature_invalid"),
        on8("payload_one_byte_short", good[:-1], "bad_payload_length"),
        on8("payload_one_byte_long", good + b"\x00", "bad_payload_length"),
        on8("unknown_name", UNKNOWN.payload(T0, 8, root8), "unknown_key", UNKNOWN),
        on8("same_name_other_key", W1_OTHER_KEY.payload(T0, 8, root8), "unknown_key", W1_OTHER_KEY),
    ]
    for name, key, note, line, v in vectors:
        if v in ("valid", "signature_invalid"):
            payload = base64.b64decode(line.split(b" ")[2])
            text = note.split(b"\n\n")[0] + b"\n"
            msg = b"cosignature/v1\ntime %d\n" % int.from_bytes(payload[4:12], "big") + text
            require(e36.ed_verify(key.pub, msg, payload[12:]) == (v == "valid"), "vector %s" % name)
    return vector_case("Type 0x04 cosignature lines: valid ones and one change each.", vectors, [W1, W2])


def acvp_vectors():
    if _MLDSA["requests"] is not None and not on_disk(ACVP_REL):
        return b"", []
    require(on_disk(ACVP_REL), "%s is missing" % ACVP_REL)
    data = read_disk(ACVP_REL)
    doc = json.loads(data.decode("utf-8"))
    if isinstance(doc, list):
        doc = doc[-1]
    out = []
    for g in doc.get("testGroups", []):
        if g.get("parameterSet") != "ML-DSA-44":
            continue
        for t in g["tests"]:
            require(isinstance(t.get("testPassed"), bool), "ACVP test without testPassed")
            require(all(k in t for k in ("tcId", "message", "signature")) and ("pk" in t or "pk" in g),
                    "ACVP test without tcId, pk, message or signature")
            out.append({
                "tg_id": g["tgId"], "tc_id": t["tcId"],
                "signature_interface": g.get("signatureInterface"), "pre_hash": g.get("preHash"),
                "valid": t["testPassed"],
                "used_by_maos": g.get("signatureInterface") == "external" and g.get("preHash") == "pure",
            })
    require({v["valid"] for v in out if v["used_by_maos"]} == {True, False},
            "ACVP set needs a passing and a failing ML-DSA-44 external/pure test")
    return data, out


@case("crypto", "ml_dsa_44_acvp_sigver_subset")
def c_acvp(cid):
    data, vectors = acvp_vectors()
    exp = {"source": ACVP_REL, "source_sha256": sha(data).hex(), "parameter_set": "ML-DSA-44", "vectors": vectors}
    return Case("NIST ACVP sigVer tests for ML-DSA-44; used_by_maos marks the external pure interface.",
                exp, inputs=[ACVP_REL], history="verifier_only")


@case("crypto", "ml_dsa_44_torchwood_captured_lines")
def c_torchwood(cid):
    note8, root8 = note_of(8), root_of("main", 8)
    good = W1_PQ.payload(T0, 8, root8)
    renamed = Witness("w1-mldsa", "renamed.example/maos-golden/w1", T_COSIG_MLDSA)
    vectors = [
        ("valid_size_8", W1_PQ, note8, note_line(W1_PQ.name, good), "valid"),
        ("valid_utf8_name_size_5", PQ_UTF8, note_of(5), PQ_UTF8.line(T0 + 1, 5), "valid"),
        ("valid_size_1100", W1_PQ, note_of(1100), W1_PQ.line(T0 + 2, 1100), "valid"),
        ("flipped_signature_bit", W1_PQ, note8, note_line(W1_PQ.name, flip(good, 12)), "signature_invalid"),
        ("timestamp_changed_after_signing", W1_PQ, note8,
         note_line(W1_PQ.name, good[:4] + u64be(T0 + 1) + good[12:]), "signature_invalid"),
        ("line_on_note_of_other_size", W1_PQ, note_of(7), note_line(W1_PQ.name, good), "signature_invalid"),
        ("same_key_under_other_name", renamed, note8,
         note_line(renamed.name, renamed.id4 + good[4:]), "signature_invalid"),
    ]
    return vector_case(
        "Type 0x06 lines from the captured second implementation; the message commits to the cosigner name.",
        vectors, [W1_PQ, PQ_UTF8, renamed],
        extra_input={"producer": capture_producer(), "context_hex": ""}, inputs=[CAPTURE_REL],
    )


SPEC_ROOT = base64.b64decode("CsUYapGGPo4dkMgIAUqom/Xajj7h2fB2MPA3j2jxq2I=")


@case("crypto", "cosignature_messages")
def c_messages(cid):
    items = [
        ("spec_example_inputs", "witness.example/w1", 1679315147, "example.com/behind-the-sofa", 20852163, SPEC_ROOT),
        ("maos_size_5", W1.name, T0, ORIGIN, 5, root_of("main", 5)),
        ("utf8_name", PQ_UTF8.name, T0, ORIGIN, 8, root_of("main", 8)),
        ("name_of_255_bytes", "w.example/" + "n" * 245, T0, ORIGIN, 8, root_of("main", 8)),
        ("large_size", W1.name, 1, ORIGIN, 2**63 - 1, root_of("main", 8)),
    ]
    inp = {"schema": "maos.cosignature-message-inputs.v1", "vectors": [
        {"name": n, "cosigner_name": c, "timestamp": t, "origin": o, "size": s, "root_base64": b64(r)}
        for n, c, t, o, s, r in items]}
    exp = {"vectors": [
        {"name": n,
         "type_0x04_message_hex": cosig_message_ed25519(t, o, s, r).hex(),
         "type_0x06_message_hex": cosig_message_mldsa(c, t, o, s, r).hex()}
        for n, c, t, o, s, r in items]}
    return Case("The signed bytes of both cosignature types.", exp,
                files={"vectors.json": pretty(inp)}, history="verifier_only")


@case("crypto", "key_id_vectors_type_0x04_0x06")
def c_key_ids(cid):
    items = [
        ("ed25519_w1", W1.name, W1), ("ed25519_w2", W2.name, W2),
        ("ed25519_w1_key_under_other_name", "other.example/maos-golden/w1", W1),
        ("mldsa_same_name_as_w1", W1_PQ.name, W1_PQ), ("mldsa_utf8_name", PQ_UTF8.name, PQ_UTF8),
    ]
    inp = {"schema": "maos.key-id-inputs.v1", "vectors": [
        {"name": n, "key_name": k, "signature_type": w.sigtype, "public_key_hex": w.pub.hex()}
        for n, k, w in items]}
    exp = {"vectors": [
        {"name": n, "algorithm": w.algorithm, "id4_hex": witness_id4(k, w.sigtype, w.pub).hex(),
         "vkey": vkey_string(k, w.sigtype, w.pub), "key_id": maos_key_id(w.algorithm, w.pub)}
        for n, k, w in items]}
    return Case("Note key id, verifier key string and MAOS key id for witness keys.", exp,
                files={"vectors.json": pretty(inp)}, history="verifier_only")


@case("crypto", "consistency_proof_vectors_across_sizes")
def c_consistency(cid):
    pairs = [(0, 8), (1, 1), (1, 2), (1, 8), (2, 3), (3, 7), (4, 7), (6, 7), (7, 8), (8, 8), (5, 13),
             (63, 64), (64, 65), (255, 257), (700, 1100), (1023, 1025), (1024, 2000)]
    generated = []
    for m, n in pairs:
        require(consistency_ok(m, n, proof(m, n), root_of("main", m), root_of("main", n)), "pair %d %d" % (m, n))
        generated.append({"old_size": m, "new_size": n, "old_root": b64(root_of("main", m)),
                          "new_root": b64(root_of("main", n)), "proof": [b64(h) for h in proof(m, n)]})
    p, r5, r13 = proof(5, 13), root_of("main", 5), root_of("main", 13)
    r8 = root_of("main", 8)
    checks = [
        ("good", 5, 13, r5, r13, p, True),
        ("first_node_bit_flipped", 5, 13, r5, r13, [flip(p[0], 0)] + p[1:], False),
        ("last_node_dropped", 5, 13, r5, r13, p[:-1], False),
        ("node_appended", 5, 13, r5, r13, p + [p[-1]], False),
        ("wrong_old_root", 5, 13, root_of("main", 4), r13, p, False),
        ("wrong_new_root", 5, 13, r5, root_of("main", 12), p, False),
        ("sizes_swapped", 13, 5, r13, r5, p, False),
        ("old_zero_with_a_proof", 0, 13, sha(b""), r13, p, False),
        ("equal_size_other_root", 8, 8, r8, root_of("fork-after-5", 8), [], False),
    ]
    for name, m, n, a, b, path, want in checks:
        require(consistency_ok(m, n, path, a, b) is want, "consistency check %s" % name)
    inp = {"schema": "maos.consistency-inputs.v1", "leaf_rule": LEAF_RULE,
           "generate": [{"old_size": m, "new_size": n} for m, n in pairs],
           "verify": [{"name": name, "old_size": m, "new_size": n, "old_root": b64(a), "new_root": b64(b),
                       "proof": [b64(h) for h in path]} for name, m, n, a, b, path, _ in checks]}
    exp = {"generate": generated, "verify": [{"name": c[0], "valid": c[6]} for c in checks]}
    return Case("RFC 6962 consistency proofs across sizes, built and checked.", exp,
                files={"vectors.json": pretty(inp)}, history="verifier_only")


# ---------------------------------------------------------------------------
# 7. witness wire
# ---------------------------------------------------------------------------


@case("witness_wire", "request_old_zero")
def c_request_old_zero(cid):
    line = W1.line(T0, 5)
    return one("First request: 'old 0', no proof line, empty line, the stored note.",
               interval_once(5, [ok(line)], row(W1, "witnessing", cosigned=seen(5, 0)),
                             checkpoints_after=[cp(5, lines=[line])]))


@case("witness_wire", "request_with_proof")
def c_request_with_proof(cid):
    old1, other, new1 = W1.line(T0 - 300, 5), W2.line(T0 - 10, 13), W1.line(T0, 13)
    return one(
        "A request with proof lines; the note is sent with every signature line it holds.",
        scen([row(W1, "witnessing", cosigned=seen(5, -300)), row(W2, "witnessing", cosigned=seen(13, -10))],
             [cp(5, lines=[old1]), cp(13, lines=[other])], [ev(0, "interval")], {W1.name: [ok(new1)]},
             [post(0, W1, 5, note_of(13, lines=[other]), proof(5, 13))],
             [row(W1, "witnessing", cosigned=seen(13, 0)), row(W2, "witnessing", cosigned=seen(13, -10))],
             checkpoints_after=[cp(5, lines=[old1]), cp(13, lines=[other, new1])],
             entries=((W1,), (W2,))))


def huge(m, n):
    path, old, new = opaque_tree(m, n)
    return path, old, new, {"proof_nodes": [b64(h) for h in path], "tree": "opaque: the leaves do not exist"}


def too_long_parts():
    m, n = 2**62 + 1, 2**63 - 1
    path, old, new, given = huge(m, n)
    require(len(path) == 64, "expected a 64 line proof")
    before = (m, old, T0 - 300)
    return scen([row(W1, "witnessing", cosigned=before)], [cp(n, root=new)], [ev(0, "interval")],
                {W1.name: []}, [], [row(W1, "rejected", "witness_proof_too_long", cosigned=before)],
                given=given, expect={"proof_lines": 64, "proof_line_limit": 63})


@case("witness_wire", "request_proof_over_63")
def c_request_over_63(cid):
    m, n = 2**62 - 1, 2**62
    path, old, new, given = huge(m, n)
    require(len(path) == 63, "expected a 63 line proof")
    line = W1.line(T0, n, root=new)
    at_limit = scen(
        [row(W1, "witnessing", cosigned=(m, old, T0 - 300))], [cp(n, root=new)], [ev(0, "interval")],
        {W1.name: [ok(line)]}, [post(0, W1, m, note_of(n, root=new), path)],
        [row(W1, "witnessing", cosigned=(n, new, T0))],
        checkpoints_after=[cp(n, lines=[line], root=new)], given=given, expect={"proof_lines": 63})
    return many("63 proof lines are sent; 64 are not sent.",
                [("63_lines_sent", at_limit), ("64_lines_not_sent", too_long_parts())])


@case("witness_wire", "response_200_one_line")
def c_resp_one_line(cid):
    line = W1.line(T0, 8)
    return one("A 200 with one line of the configured key.",
               interval_once(8, [ok(line)], row(W1, "witnessing", cosigned=seen(8, 0)),
                             checkpoints_after=[cp(8, lines=[line])],
                             expect={"kept_lines": 1, "dropped_lines": 0}))


@case("witness_wire", "response_200_two_witnesses")
def c_resp_two(cid):
    a, b = W1.line(T0, 8), W2.line(T0 + 1, 8)
    return one(
        "Two witnesses answer for one head, the second after the first is stored; both lines are appended.",
        scen([row(W1, "never"), row(W2, "never")], [cp(8)],
             [ev(0, "interval", witness=W1.name), ev(1, "interval", witness=W2.name)],
             {W1.name: [ok(a)], W2.name: [ok(b)]},
             [post(0, W1, 0, note_of(8)), post(1, W2, 0, note_of(8, lines=[a]))],
             [row(W1, "witnessing", cosigned=seen(8, 0)), row(W2, "witnessing", cosigned=seen(8, 1))],
             checkpoints_after=[cp(8, lines=[a, b])], entries=((W1,), (W2,))))


@case("witness_wire", "response_200_unknown_key_ignored")
def c_resp_unknown(cid):
    mine = W1.line(T0, 8)
    return one("Lines of an unknown name and of the same name with another key are dropped.",
               interval_once(8, [ok(UNKNOWN.line(T0, 8), mine, W1_OTHER_KEY.line(T0, 8))],
                             row(W1, "witnessing", cosigned=seen(8, 0)),
                             checkpoints_after=[cp(8, lines=[mine])],
                             expect={"kept_lines": 1, "dropped_lines": 2}))


def retry_409_parts(expect=None):
    """cosigned 3, witness holds 5: 409, one retry from 5, 200."""
    old, new = W1.line(T0 - 300, 3), W1.line(T0, 8)
    return scen(
        [row(W1, "witnessing", cosigned=seen(3, -300))], [cp(3, lines=[old]), cp(8)], [ev(0, "interval")],
        {W1.name: [claim(5), ok(new)]},
        [post(0, W1, 3, note_of(8), proof(3, 8)), post(0, W1, 5, note_of(8), proof(5, 8))],
        [row(W1, "witnessing", cosigned=seen(8, 0))],
        checkpoints_after=[cp(3, lines=[old]), cp(8, lines=[new])], expect=expect)


def conflict_parts(first_old, answers, retry_old, claimed):
    """cosigned first_old, head 8, two answers in one attempt, then conflict."""
    old = W1.line(T0 - 300, first_old)
    return scen(
        [row(W1, "witnessing", cosigned=seen(first_old, -300))], [cp(first_old, lines=[old]), cp(8)],
        [ev(0, "interval")], {W1.name: answers},
        [post(0, W1, first_old, note_of(8), proof(first_old, 8)),
         post(0, W1, retry_old, note_of(8), proof(retry_old, 8))],
        [row(W1, "conflict", "witness_conflict", cosigned=seen(first_old, -300), claimed=claimed)],
        [jr("witness.conflict")])


@case("witness_wire", "response_409_size")
def c_resp_409(cid):
    return one("A 409 body is a decimal size and LF; it is used once as the next old size.",
               retry_409_parts(expect={"claimed_size_after_the_409": 5}))


@case("witness_wire", "response_409_twice")
def c_resp_409_twice(cid):
    return one("A witness older than v1.1.0 holds size 8 with another root and answers 409 for ever.",
               conflict_parts(5, [claim(8), claim(8)], 8, 8))


@case("witness_wire", "response_422")
def c_resp_422(cid):
    return one("422, the same request once more, 422: conflict.",
               conflict_parts(5, [answer(422), answer(422)], 5, None))


def rejected(status, code, old=0):
    before = seen(old, -300) if old else None
    return interval_once(8, [answer(status)], row(W1, "rejected", code, cosigned=before), posts_old=old)


@case("witness_wire", "response_403")
def c_resp_403(cid):
    return one("403: the witness trusts no key of this signature.", rejected(403, "witness_key_rejected"))


@case("witness_wire", "response_404")
def c_resp_404(cid):
    return one("404: the witness does not know the origin.", rejected(404, "witness_origin_unknown"))


@case("witness_wire", "response_400")
def c_resp_400(cid):
    return one("400: the witness calls the request malformed.", rejected(400, "witness_bad_request", old=5))


@case("witness_wire", "response_429_retry_after")
def c_resp_429(cid):
    variants = []
    for name, value, wait in (("retry_after_900", "900", 900), ("retry_after_5_does_not_shorten", "5", 300),
                              ("no_retry_after", None, 300)):
        headers = {} if value is None else {"Retry-After": value}
        variants.append((name, interval_once(
            8, [answer(429, headers=headers)],
            row(W1, "rate_limited", "witness_rate_limited", next_try=T0 + wait))))
    return many("429: rate limited; Retry-After only moves the next try later.", variants)


def padded_body(own_line, total):
    """own_line, then lines of unknown keys, so that the body is exactly total bytes."""
    unit = note_line("p" * 25, bytes(76))
    count = (total - len(own_line) - 111) // len(unit)
    last = total - len(own_line) - count * len(unit) - 110
    body = own_line + unit * count + note_line("q" * last, bytes(76))
    require(len(body) == total, "padded body length")
    return body


@case("witness_wire", "response_oversize")
def c_resp_oversize(cid):
    line = W1.line(T0, 8)
    files = {"response-65536.txt": padded_body(line, 65536), "response-65537.txt": padded_body(line, 65537)}
    at_cap = interval_once(8, [answer(200, body_file="response-65536.txt")],
                           row(W1, "witnessing", cosigned=seen(8, 0)),
                           checkpoints_after=[cp(8, lines=[line])])
    over = interval_once(8, [answer(200, body_file="response-65537.txt")],
                         row(W1, "rejected", "witness_bad_response"))
    for parts in (at_cap, over):
        for item in parts[0]["witness_script"][W1.name]:
            del item["body"]
    return many("A body of 65536 bytes is read; one byte more refuses the whole response.",
                [("at_the_cap", at_cap), ("one_over_the_cap", over)], files)


def noncanonical_b64(data):
    alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
    text = b64(data)
    require(text.endswith("=="), "need a padded encoding")
    i = len(text) - 3
    bad = text[:i] + alphabet[alphabet.index(text[i]) | 1] + text[i + 1 :]
    require(bad != text and base64.b64decode(bad) == data, "non-canonical form")
    return bad


@case("witness_wire", "response_noncanonical_base64")
def c_resp_noncanonical(cid):
    payload = W1.payload(T0, 8, root_of("main", 8))
    line = "\u2014 %s %s\n" % (W1.name, noncanonical_b64(payload))
    return one("A line whose base64 has a non-zero padding bit is not accepted.",
               interval_once(8, [answer(200, line)], row(W1, "rejected", "witness_bad_response")))


# ---------------------------------------------------------------------------
# 8. Host scenarios
# ---------------------------------------------------------------------------


@case("host_scenarios", "reachable_first_cosignature")
def h_first(cid):
    line = W1.line(T0, 5)
    return one("The first cosignature of a Host that has none.",
               interval_once(5, [ok(line)], row(W1, "witnessing", cosigned=seen(5, 0)),
                             checkpoints_after=[cp(5, lines=[line])]))


@case("host_scenarios", "reachable_advances")
def h_advances(cid):
    old, new = W1.line(T0 - 300, 5), W1.line(T0, 8)
    return one("The pointer advances from 5 to 8; the older note keeps its line.",
               scen([row(W1, "witnessing", cosigned=seen(5, -300))], [cp(5, lines=[old]), cp(8)],
                    [ev(0, "interval")], {W1.name: [ok(new)]},
                    [post(0, W1, 5, note_of(8), proof(5, 8))],
                    [row(W1, "witnessing", cosigned=seen(8, 0))],
                    checkpoints_after=[cp(5, lines=[old]), cp(8, lines=[new])]))


@case("host_scenarios", "restart_between_send_and_store")
def h_restart(cid):
    old, new = W1.line(T0 - 300, 3), W1.line(T0 + 300, 8)
    return one(
        "The process dies after the witness cosigned and before the store; after restart a 409 heals the pointer.",
        scen([row(W1, "witnessing", cosigned=seen(3, -300))], [cp(3, lines=[old]), cp(8)],
             [ev(0, "interval"), ev(1, "process_killed", point="after the witness cosigned, before the store"),
              ev(300, "restart"), ev(300, "interval")],
             {W1.name: [transport("answer_lost_with_the_process", witness_now_holds=8), claim(8), ok(new)]},
             [post(0, W1, 3, note_of(8), proof(3, 8)), post(300, W1, 3, note_of(8), proof(3, 8)),
              post(300, W1, 8, note_of(8))],
             [row(W1, "witnessing", cosigned=seen(8, 300))],
             checkpoints_after=[cp(3, lines=[old]), cp(8, lines=[new])],
             expect={"row_after_the_kill": row(W1, "witnessing", cosigned=seen(3, -300), sent=8)}))


def outage(answers, times, delivered):
    note = note_of(5)
    return scen([row(W1, "never")], [cp(5)], [ev(t, "interval") for t in times], {W1.name: answers},
                [post(t, W1, 0, note, delivered=delivered) for t in times],
                [row(W1, "unreachable", "witness_unreachable")], [jr("witness.unreachable")])


@case("host_scenarios", "unreachable_refused")
def h_refused(cid):
    return one("Connection refused twice: one journal row for the episode.",
               outage([transport("connection_refused"), transport("connection_refused")], [0, 300], False))


@case("host_scenarios", "unreachable_timeout")
def h_timeout(cid):
    return one("The witness takes the request and never answers within the timeout.",
               outage([transport("no_response_until_client_timeout")], [0], True))


@case("host_scenarios", "unreachable_5xx")
def h_5xx(cid):
    return one("503 and then 500 are unreachable.", outage([answer(503), answer(500)], [0, 300], True))


@case("host_scenarios", "rate_limited_is_not_unreachable")
def h_rate(cid):
    return one(
        "429 with Retry-After 900: no unreachable row and no POST at the next interval.",
        scen([row(W1, "never")], [cp(5)], [ev(0, "interval"), ev(300, "interval")],
             {W1.name: [answer(429, headers={"Retry-After": "900"})]}, [post(0, W1, 0, note_of(5))],
             [row(W1, "rate_limited", "witness_rate_limited", next_try=T0 + 900)]))


@case("host_scenarios", "recovered_after_outage")
def h_recovered(cid):
    line = W1.line(T0 + 600, 5)
    return one(
        "Two refusals then a 200: one unreachable row and one recovered row.",
        scen([row(W1, "never")], [cp(5)], [ev(t, "interval") for t in (0, 300, 600)],
             {W1.name: [transport("connection_refused"), transport("connection_refused"), ok(line)]},
             [post(0, W1, 0, note_of(5), delivered=False), post(300, W1, 0, note_of(5), delivered=False),
              post(600, W1, 0, note_of(5))],
             [row(W1, "witnessing", cosigned=seen(5, 600))],
             [jr("witness.unreachable"), jr("witness.recovered")],
             checkpoints_after=[cp(5, lines=[line])]))


@case("host_scenarios", "stale_pointer_409_then_200")
def h_stale(cid):
    return one("A stale pointer is corrected by one 409 and one retry.", retry_409_parts())


@case("host_scenarios", "claims_ahead_printed_as_a_claim")
def h_claims(cid):
    return one(
        "A 409 size above the head is printed as the witness's claim; no pointer moves and no retry is made.",
        interval_once(8, [claim(20)], row(W1, "claims_ahead", "witness_claims_ahead", claimed=20),
                      [jr("witness.claims_ahead")],
                      expect={"status": {"witness": W1.name, "cosigned_size": None, "claimed_size": 20,
                                         "claimed_size_is": "the witness's claim"}}))


@case("host_scenarios", "behind_witness_from_verified_pointer")
def h_behind(cid):
    return one(
        "The head (5) is below the verified cosigned size (8): no POST at either interval.",
        scen([row(W1, "witnessing", cosigned=seen(8, -600))], [cp(5)], [ev(0, "interval"), ev(300, "interval")],
             {W1.name: []}, [], [row(W1, "behind_witness", "witness_behind", cosigned=seen(8, -600))],
             [jr("witness.behind")]))


@case("host_scenarios", "conflict_422_twice")
def h_422(cid):
    return one("Two 422 answers in one attempt: conflict.",
               conflict_parts(3, [answer(422), answer(422)], 3, None))


@case("host_scenarios", "conflict_409_twice")
def h_409(cid):
    return one("A second 409 in one attempt: conflict; the pointer stays.",
               conflict_parts(3, [claim(5), claim(6)], 5, 6))


@case("host_scenarios", "key_rejected_403")
def h_403(cid):
    return one("403 puts the witness in state rejected.", rejected(403, "witness_key_rejected"))


@case("host_scenarios", "origin_unknown_404")
def h_404(cid):
    return one("404 puts the witness in state rejected.", rejected(404, "witness_origin_unknown"))


@case("host_scenarios", "bad_signature_in_200")
def h_bad_sig(cid):
    payload = flip(W1.payload(T0, 8, root_of("main", 8)), 12)
    return one("A 200 whose line fails verification stores nothing.",
               interval_once(8, [ok(note_line(W1.name, payload))], row(W1, "rejected", "witness_bad_response")))


@case("host_scenarios", "line_for_other_size")
def h_other_size(cid):
    return one("A 200 whose line cosigns size 7 for a sent head of size 8 stores nothing.",
               interval_once(8, [ok(W1.line(T0, 7))], row(W1, "rejected", "witness_bad_response")))


@case("host_scenarios", "timestamp_in_future_kept_with_skew_row")
def h_skew(cid):
    variants = []
    for name, ahead, skewed in (("ahead_300_no_row", 300, False), ("ahead_301_row", 301, True),
                                ("ahead_3600_row", 3600, True)):
        line = W1.line(T0 + ahead, 8)
        after = row(W1, "witnessing", "witness_clock_skew" if skewed else None, cosigned=seen(8, ahead))
        variants.append((name, interval_once(
            8, [ok(line)], after, [jr("witness.clock_skew")] if skewed else [],
            checkpoints_after=[cp(8, lines=[line])])))
    return many("A future timestamp never drops a valid line; more than 300 s ahead journals a row.", variants)


@case("host_scenarios", "duplicate_line")
def h_duplicate(cid):
    stored, later, earlier = W1.line(T0 - 300, 8), W1.line(T0, 8), W1.line(T0 - 100, 8)
    return one(
        "One response carries two lines of one key, the later first: the note keeps one line, the latest.",
        scen([row(W1, "witnessing", cosigned=seen(8, -300))], [cp(8, lines=[stored])], [ev(0, "export")],
             {W1.name: [ok(later, earlier)]}, [post(0, W1, 8, note_of(8, lines=[stored]))],
             [row(W1, "witnessing", cosigned=seen(8, 0))], checkpoints_after=[cp(8, lines=[later])],
             expect={"lines_of_this_key_in_the_note": 1}))


@case("host_scenarios", "old_size_inside_expired_block")
def h_expired(cid):
    old, new = W1.line(T0 - 300, 700), W1.line(T0, 1100)
    return one(
        "The old size 700 lies inside an expired block; the proof comes from tiles and equals the full-tree proof.",
        scen([row(W1, "witnessing", cosigned=seen(700, -300))], [cp(700, lines=[old]), cp(1100)],
             [ev(0, "interval")], {W1.name: [ok(new)]},
             [post(0, W1, 700, note_of(1100), proof(700, 1100))],
             [row(W1, "witnessing", cosigned=seen(1100, 0))],
             checkpoints_after=[cp(700, lines=[old]), cp(1100, lines=[new])],
             given={"expired_leaf_ranges": [{"first": 0, "end_exclusive": 1024}]}))


@case("host_scenarios", "pinned_checkpoint_survives_prune")
def h_prune(cid):
    day = (T0 // 86400 - 10) * 86400
    times = {1: day + 100, 2: day + 200, 3: day + 300, 4: day + 400,
             5: day + 86400 + 100, 6: day + 86400 + 200, 7: T0 - 3600, 8: T0 - 60}
    line = W1.line(times[2], 2)
    cps = {s: cp(s, lines=[line] if s == 2 else [], signed_at=t) for s, t in times.items()}
    pointer = row(W1, "witnessing", cosigned=(2, root_of("main", 2), times[2]), sent=3)
    retained = [2, 3, 4, 6, 7, 8]
    return one(
        "Pruning keeps the cosigned size and the size being sent besides the newest of each old day.",
        scen([pointer], [cps[s] for s in sorted(cps)], [ev(0, "checkpoint_prune")], {W1.name: []}, [],
             [pointer], checkpoints_after=[cps[s] for s in retained],
             expect={"retained_sizes": retained, "pruned_sizes": [1, 5]}))


@case("host_scenarios", "proof_over_63_lines")
def h_over_63(cid):
    return one("A proof of 64 lines is not sent.", too_long_parts())


@case("host_scenarios", "proof_self_verified_before_post")
def h_self_verify(cid):
    old = W1.line(T0 - 300, 5)
    require((6, 8) in proof_ranges(5, 8), "node used by the proof")
    return one(
        "A corrupted stored node makes the proof fail its own check: nothing is sent.",
        scen([row(W1, "witnessing", cosigned=seen(5, -300))], [cp(5, lines=[old]), cp(8)], [ev(0, "interval")],
             {W1.name: []}, [],
             [row(W1, "rejected", "witness_size_unprovable", cosigned=seen(5, -300))],
             given={"fault": {"stored_node_leaf_range": [6, 8], "corruption": "bit 0 of byte 0 flipped"}}))


def isolation(first_transport):
    """HARD: two witnesses, the first never completes; the second and the heads go on."""
    b5, b6, b7 = W2.line(T0, 5), W2.line(T0 + 10, 6), W2.line(T0 + 20, 7)
    return scen(
        [row(W1, "never"), row(W2, "never")], [cp(5)],
        [ev(0, "interval", order=[W1.name, W2.name]), ev(10, "append_and_sign_head", size=6),
         ev(10, "interval"), ev(20, "append_and_sign_head", size=7), ev(20, "interval"), ev(25, "observe")],
        {W1.name: [transport(first_transport)], W2.name: [ok(b5), ok(b6), ok(b7)]},
        [post(0, W1, 0, note_of(5), delivered=False), post(0, W2, 0, note_of(5)),
         post(10, W2, 5, note_of(6), proof(5, 6)), post(20, W2, 6, note_of(7), proof(6, 7))],
        [row(W1, "unreachable", "witness_unreachable"), row(W2, "witnessing", cosigned=seen(7, 20))],
        [jr("witness.unreachable")],
        checkpoints_after=[cp(5, lines=[b5]), cp(6, lines=[b6]), cp(7, lines=[b7])],
        entries=((W1,), (W2,)), interval=10,
        expect={"head_sizes_signed_at_secs": [[0, 5], [10, 6], [20, 7]], "heads_delayed": False,
                "appends_refused": 0, "max_in_flight_per_witness": 1})


@case("host_scenarios", "hung_witness_does_not_delay_heads")
def h_black_hole(cid):
    return one("HARD: one black-holed witness of two. The other cosigns every interval; heads are not delayed.",
               isolation("connect_black_holed"))


@case("host_scenarios", "hung_dns_name_of_two_witnesses")
def h_dns(cid):
    return one("HARD: a witness name that never resolves. The other witness and the heads go on.",
               isolation("dns_never_returns"))


@case("host_scenarios", "four_oh_nine_forever_no_spin")
def h_409_forever(cid):
    old = W1.line(T0 - 300, 3)
    starts = [0, 15, 45, 105, 225]
    posts = []
    for t in starts:
        posts += [post(t, W1, 3, note_of(8), proof(3, 8)), post(t, W1, 5, note_of(8), proof(5, 8))]
    return one(
        "HARD: a witness that answers 409 for ever. Attempts follow the backoff; no spin; the pointer stays.",
        scen([row(W1, "witnessing", cosigned=seen(3, -300))], [cp(3, lines=[old]), cp(8)],
             [ev(0, "run_virtual_clock", until_secs=240), ev(100, "append", rows=3)],
             {W1.name: [claim(5, repeat=True)]}, posts,
             [row(W1, "conflict", "witness_conflict", cosigned=seen(3, -300), claimed=5, next_try=T0 + 465)],
             [jr("witness.conflict")], interval=10,
             expect={"attempt_starts_secs": starts, "posts_per_attempt": 2, "appends_accepted": 3}))


def export_result(size, note, arrived, code, returned, **extra):
    d = {"head_size": size, "head_note": note.decode("utf-8"), "returned_at_secs": returned,
         "refresh": [{"witness": W1.name, "arrived": arrived, "code": code}]}
    d.update(extra)
    return d


@case("host_scenarios", "export_ask_one_post_only")
def h_one_post(cid):
    line = W1.line(T0 + 5, 5)
    return one(
        "An export asks while the request for the same head is in flight: one POST.",
        scen([row(W1, "never")], [cp(5)], [ev(0, "interval"), ev(1, "export")],
             {W1.name: [ok(line, after_secs=5)]}, [post(0, W1, 0, note_of(5))],
             [row(W1, "witnessing", cosigned=seen(5, 5))], checkpoints_after=[cp(5, lines=[line])],
             expect={"export": export_result(5, note_of(5, lines=[line]), True, None, 5)}))


@case("host_scenarios", "export_wait_bounded_with_stuck_worker")
def h_export_wait(cid):
    old = W1.line(T0 - 600, 5)
    note = note_of(5, lines=[old])
    return one(
        "The worker is stuck in name resolution: the export returns at its own wait with the old line.",
        scen([row(W1, "witnessing", cosigned=seen(5, -600))], [cp(5, lines=[old])], [ev(0, "export")],
             {W1.name: [transport("dns_never_returns")]}, [post(0, W1, 5, note, delivered=False)],
             [row(W1, "witnessing", cosigned=seen(5, -600), sent=5)], timeout=120,
             expect={"export": export_result(5, note, False, "witness_unreachable", 20)}))


@case("host_scenarios", "cut_back_to_witnessed_head_no_new_append")
def h_cut_back(cid):
    old = W1.line(T0 - 7200, 5)
    note = note_of(5, lines=[old])
    return one(
        "HARD: database cut back to a witnessed head, no new append. The witness refuses the refresh.",
        scen([row(W1, "witnessing", cosigned=seen(5, -7200))], [cp(5, lines=[old])], [ev(0, "export")],
             {W1.name: [claim(8)]}, [post(0, W1, 5, note)],
             [row(W1, "claims_ahead", "witness_claims_ahead", cosigned=seen(5, -7200), claimed=8)],
             [jr("witness.claims_ahead")],
             given={"history": "the witness cosigned size 5 at clock_unix-7200 and size 8 at clock_unix-3600; "
                               "then log and tlog_witness were restored to the size 5 state",
                    "witness_holds": {"size": 8, "root": root_of("main", 8).hex()}},
             expect={"export": export_result(5, note, False, "witness_claims_ahead", 0, forced_head_signed=False),
                     "auditor": {"witnessed_after_unix": T0 - 3600, "with_the_flag": "witness_stale",
                                 "without_the_flag": WITNESSED}}))


@case("host_scenarios", "restore_then_appends_past_witnessed_size_conflict")
def h_restore(cid):
    old = W1.line(T0 - 7200, 5)
    note = note_of(10, "fork-after-5")
    return one(
        "Restore to size 5, then other appends to 10: 409 with 8, then 422 from 8: conflict.",
        scen([row(W1, "witnessing", cosigned=seen(5, -7200))],
             [cp(5, lines=[old]), cp(10, "fork-after-5")], [ev(0, "interval")],
             {W1.name: [claim(8), answer(422)]},
             [post(0, W1, 5, note, proof(5, 10, "fork-after-5")),
              post(0, W1, 8, note, proof(8, 10, "fork-after-5"))],
             [row(W1, "conflict", "witness_conflict", cosigned=seen(5, -7200), claimed=8)],
             [jr("witness.conflict")],
             given={"witness_holds": {"size": 8, "root": root_of("main", 8).hex()}}))


@case("host_scenarios", "clone_under_one_origin")
def h_clone(cid):
    old = W1.line(T0 - 300, 5)
    return one(
        "Another copy of the log got size 12 cosigned: claims_ahead, printed as a claim, pointer unmoved.",
        scen([row(W1, "witnessing", cosigned=seen(5, -300))], [cp(5, lines=[old]), cp(8)], [ev(0, "interval")],
             {W1.name: [claim(12)]}, [post(0, W1, 5, note_of(8), proof(5, 8))],
             [row(W1, "claims_ahead", "witness_claims_ahead", cosigned=seen(5, -300), claimed=12)],
             [jr("witness.claims_ahead")]))


@case("host_scenarios", "dual_key_witness_one_pointer")
def h_dual(cid):
    ed, pq = W1.line(T0, 5), W1_PQ.line(T0, 5)
    return one(
        "A witness with an Ed25519 and an ML-DSA-44 key: two lines, one row, one pointer.",
        scen([row(W1, "never")], [cp(5)], [ev(0, "interval")], {W1.name: [ok(ed, pq)]},
             [post(0, W1, 0, note_of(5))], [row(W1, "witnessing", cosigned=seen(5, 0))],
             checkpoints_after=[cp(5, lines=[ed, pq])], entries=((W1, W1_PQ),),
             expect={"witness_row_count": 1}))


@case("host_scenarios", "append_unaffected_by_witness_state")
def h_appends(cid):
    variants = []
    for state, code in (("unreachable", "witness_unreachable"), ("rate_limited", "witness_rate_limited"),
                        ("behind_witness", "witness_behind"), ("claims_ahead", "witness_claims_ahead"),
                        ("conflict", "witness_conflict"), ("rejected", "witness_key_rejected")):
        current = row(W1, state, code,
                      cosigned=seen(100, -300) if state == "behind_witness" else None,
                      claimed=100 if state == "claims_ahead" else None, next_try=T0 + 3600)
        variants.append((state, scen(
            [current], [cp(5)], [ev(0, "append", rows=3), ev(0, "sign_head", size=8)], {W1.name: []}, [],
            [current], checkpoints_after=[cp(5), cp(8)],
            expect={"appends_accepted": 3, "appends_refused": 0, "head_size": 8})))
    return many("Appends and heads go on in every failure state.", variants)


@case("host_scenarios", "host_key_as_witness_refused_at_boot")
def h_self_witness(cid):
    url = URLS[W1.name]
    items = [
        ("evidence_key", "%s %s %s" % (W1.name, vkey_string(W1.name, T_COSIG_ED25519, e36.KEY_E.pub), url)),
        ("manifest_key", "%s %s %s" % (W1.name, vkey_string(W1.name, T_COSIG_ED25519, e36.KEY_M.pub), url)),
        ("name_is_the_origin", "%s %s %s" % (ORIGIN, vkey_string(ORIGIN, T_COSIG_ED25519, W1.pub), url)),
    ]
    variants = []
    for name, entry in items:
        inp = base_input("maos.anchor-boot.v1")
        inp["config"] = {"audit_witnesses": [entry]}
        inp["host_keys"] = {"evidence_public_key_hex": e36.KEY_E.pub.hex(),
                            "manifest_public_key_hex": e36.KEY_M.pub.hex()}
        exp = {"boot": "refused", "workers_started": 0, "posts": [], "witnesses": [], "journal": []}
        variants.append((name, (inp, exp)))
    return many("A Host is never its own witness: boot refuses.", variants)


# ---------------------------------------------------------------------------
# 9. offline
# ---------------------------------------------------------------------------


def cli(*words):
    return ["maosctl", "audit", "witness"] + list(words)


def import_cmd(response, *rest):
    return cli("import", "--witness", W1.name, "--response", response, *rest)


def step(result, code, rows, checkpoints, **extra):
    d = {"result": result, "code": code, "witnesses": rows, "checkpoints": checkpoints}
    d.update(extra)
    return d


def offline(what, rows, checkpoints, steps, files=None):
    """steps: [(argv, expected)] run in order on one Host."""
    inp = base_input("maos.anchor-offline.v1")
    inp["config"] = config(((W1,),))
    inp["host_before"] = {"witness_rows": rows, "checkpoints": checkpoints}
    inp["steps"] = [{"argv": argv} for argv, _ in steps]
    exp = {"schema": "maos.anchor-offline-expected.v1", "steps": [e for _, e in steps],
           "posts": [], "sockets_opened": 0, "journal": []}
    return one(what, (inp, exp), files)


def refused(what, code, response, argv_tail=("--size", "8"), extra=None, more_files=None):
    """A Host with head 8 and no cosignature; one import that changes nothing."""
    rows, cps = [row(W1, "never")], [cp(8)]
    files = {"response.txt": response}
    files.update(more_files or {})
    return offline(what, rows, cps,
                   [(import_cmd("response.txt", *argv_tail),
                     step("refused", code, rows, cps, **(extra or {})))], files)


@case("offline", "request_file_roundtrip")
def o_roundtrip(cid):
    old, new = W1.line(T0 - 300, 5), W1.line(T0, 8)
    before = [row(W1, "witnessing", cosigned=seen(5, -300))]
    after = [row(W1, "witnessing", cosigned=seen(8, 0))]
    cps = [cp(5, lines=[old]), cp(8)]
    done = [cp(5, lines=[old]), cp(8, lines=[new])]
    first = request_body(5, proof(5, 8), note_of(8))
    zero = request_body(0, [], note_of(8, lines=[new]))
    return offline(
        "export-request writes the exact add-checkpoint body; its answer is imported; --old 0 is honoured.",
        before, cps,
        [(cli("export-request", "--witness", W1.name, "--out", "request.txt"),
          step("written", None, before, cps, file="request.txt", file_body=first.decode("utf-8"))),
         (import_cmd("response.txt", "--request", "request.txt"), step("imported", None, after, done)),
         (cli("export-request", "--witness", W1.name, "--old", "0", "--out", "request-old-zero.txt"),
          step("written", None, after, done, file="request-old-zero.txt", file_body=zero.decode("utf-8")))],
        {"response.txt": new})


@case("offline", "import_ok")
def o_ok(cid):
    line = W1.line(T0, 8)
    after, done = [row(W1, "witnessing", cosigned=seen(8, 0))], [cp(8, lines=[line])]
    argv = import_cmd("response.txt", "--size", "8")
    return offline("A carried 200 body is imported; importing it again adds no line.",
                   [row(W1, "never")], [cp(8)],
                   [(argv, step("imported", None, after, done, lines_added=1)),
                    (argv, step("imported", None, after, done, lines_added=0))],
                   {"response.txt": line})


@case("offline", "import_other_origin")
def o_origin(cid):
    request = request_body(0, [], note_of(8, origin=OTHER_ORIGIN))
    return refused("The request file belongs to another origin.", "witness_import_origin",
                   W1.line(T0, 8, origin=OTHER_ORIGIN), ("--request", "request.txt"),
                   more_files={"request.txt": request})


@case("offline", "import_other_size")
def o_size(cid):
    rows, cps = [row(W1, "never")], [cp(8)]
    return offline(
        "An answer for size 7 against a request for 8; then --size 7, which no stored checkpoint has.",
        rows, cps,
        [(import_cmd("response.txt", "--request", "request.txt"),
          step("refused", "witness_import_no_valid_line", rows, cps)),
         (import_cmd("response.txt", "--size", "7"),
          step("refused", "witness_import_unknown_size", rows, cps))],
        {"request.txt": request_body(0, [], note_of(8)), "response.txt": W1.line(T0, 7)})


@case("offline", "import_unknown_key")
def o_unknown(cid):
    return refused("No line is of a configured key of this witness.", "witness_import_no_valid_line",
                   UNKNOWN.line(T0, 8) + W1_OTHER_KEY.line(T0, 8))


@case("offline", "import_flipped_bit")
def o_flip(cid):
    payload = flip(W1.payload(T0, 8, root_of("main", 8)), 12)
    return refused("One flipped signature bit.", "witness_import_no_valid_line", note_line(W1.name, payload))


@case("offline", "import_409_body")
def o_409(cid):
    old = W1.line(T0 - 300, 5)
    rows, cps = [row(W1, "witnessing", cosigned=seen(5, -300))], [cp(5, lines=[old]), cp(8)]
    return offline(
        "A carried 409 body is refused; its size is printed as the witness's claim.", rows, cps,
        [(import_cmd("response.txt", "--size", "8"),
          step("refused", "witness_import_old_size_mismatch", rows, cps,
               printed_claimed_size=6, printed_regenerate_command_old=6))],
        {"response.txt": b"6\n"})


@case("offline", "import_replay_older")
def o_replay(cid):
    newest = W1.line(T0 - 300, 8)
    rows, cps = [row(W1, "witnessing", cosigned=seen(8, -300))], [cp(5), cp(8, lines=[newest])]
    return offline("A valid answer for size 5 after size 8 is verified as cosigned.", rows, cps,
                   [(import_cmd("response.txt", "--size", "5"),
                     step("refused", "witness_import_stale", rows, cps))],
                   {"response.txt": W1.line(T0 - 600, 5)})


@case("offline", "import_empty")
def o_empty(cid):
    return refused("An empty response file.", "witness_import_no_valid_line", b"")


# ---------------------------------------------------------------------------
# 10. air gap
# ---------------------------------------------------------------------------


@case("air_gap", "no_witness_configured_status")
def a_none(cid):
    inp = base_input("maos.anchor-airgap.v1")
    inp.update(build="default", config={}, host_before={"witness_rows": [], "checkpoints": [cp(5)]},
               steps=[{"argv": ["maosctl", "audit", "status"]}, {"argv": cli("status")}])
    exp = {"witness_status": "none_configured", "workers_started": 0, "witnesses": [], "posts": [],
           "sockets_opened": 0, "journal": [], "checkpoints": [cp(5)]}
    return one("audit_witnesses absent: no witness, no worker, no network.", (inp, exp))


@case("air_gap", "air_gap_build_has_no_client")
def a_no_client(cid):
    rows = [row(W1, "never")]
    inp = base_input("maos.anchor-airgap.v1")
    inp.update(build="air-gap: network feature off", config=config(((W1,),)),
               host_before={"witness_rows": rows, "checkpoints": [cp(5)]},
               steps=[{"event": "start"}, {"event": "interval"}])
    exp = {"witness_http_client_compiled": False, "workers_started": 0, "posts": [], "sockets_opened": 0,
           "offline_commands_present": ["export-request", "import", "status"],
           "witnesses": rows, "journal": [], "checkpoints": [cp(5)]}
    return one("The air-gap build holds no witness HTTP client; the offline commands are present.", (inp, exp))


@case("air_gap", "offline_commands_open_no_socket")
def a_no_socket(cid):
    line = W1.line(T0, 8)
    never, after = [row(W1, "never")], [row(W1, "witnessing", cosigned=seen(8, 0))]
    body = request_body(0, [], note_of(8))
    return offline(
        "export-request, import and status, each with a witness configured, open no socket.",
        never, [cp(8)],
        [(cli("export-request", "--witness", W1.name, "--out", "request.txt"),
          step("written", None, never, [cp(8)], file="request.txt", file_body=body.decode("utf-8"))),
         (import_cmd("response.txt", "--request", "request.txt"),
          step("imported", None, after, [cp(8, lines=[line])])),
         (cli("status"), step("status", None, after, [cp(8, lines=[line])]))],
        {"response.txt": line})


# ---------------------------------------------------------------------------
# 11. verifier witness checks and truncated tail (slice B)
# ---------------------------------------------------------------------------

CASE_GROUPS["verifier_witness"] = """policy_absent_unchanged policy_quorum_none single_witness_met k_of_n_met
    nested_groups_met not_met_one_of_two bad_cosignature_flipped_bit cosignature_other_size
    cosignature_other_root unknown_witness_line_ignored line_wrong_length policy_dup_key policy_syntax_errors
    policy_comments_tabs_opaque_names policy_member_in_two_groups_refused policy_unpinned_log_ignored
    policy_inside_bundle policy_witness_is_host_key_refused policy_witness_named_by_origin_refused
    mldsa_witness_met mldsa_and_ed25519_group_all ed25519_forged_group_all_fails timestamps_printed_not_judged
    witnessed_after_met witnessed_after_stale cut_back_to_witnessed_head_quorum_met_without_flag""".split()
CASE_GROUPS["tail"] = """witness_checkpoint_larger_host_signed_truncated_tail
    witness_checkpoint_larger_cosignatures_stripped witness_checkpoint_equal_same_root
    witness_checkpoint_equal_other_root witness_checkpoint_smaller_with_proof witness_checkpoint_smaller_no_proof
    witness_checkpoint_smaller_bad_proof witness_checkpoint_other_origin witness_checkpoint_bad_host_signature
    witness_checkpoint_inside_bundle bundled_earlier_note_witnessed_through""".split()

W3 = Witness("w3", "witness-three.example/maos-golden/w3")
W4 = Witness("w4", "witness-four.example/maos-golden/w4")


def vw_root(n):
    """Root of the first n rows of the E36 plain bundle."""
    return e36.mth([e36.leaf_of(e36.std_row(i)) for i in range(1, n + 1)])


def vw_bundle(n=8, lines=None):
    """An E36 plain bundle; lines(b) gives note lines appended after the Host line, before the index is made."""
    b = e36.plain(n)
    if lines is not None:
        def append(members):
            require(b.root == vw_root(b.size), "the bundle root is not the root of the plain rows")
            members["checkpoint.note"] += b"".join(lines(b))

        b.hooks_members.append(append)
    return b


def vw_by(*pairs):
    """Genuine cosignatures of the bundle head; pairs of (witness, time)."""
    return lambda b: [w.line(at, b.size, root=b.root) for w, at in pairs]


def vw_changed(w, change):
    """A line under w's name whose payload is change(genuine payload for the bundle head)."""
    return lambda b: [note_line(w.name, change(w.payload(T0, b.size, b.root)))]


def vw_note(size, root=None, by=(), origin=ORIGIN):
    """A note the auditor holds: the Host line, then the cosignatures of (witness, time) pairs."""
    root = vw_root(size) if root is None else root
    return host_note(size, root, origin) + b"".join(
        w.line(at, size, origin=origin, root=root) for w, at in by)


def vw_policy(quorum, *named, **kw):
    """named: (policy name, Witness) pairs."""
    return policy_text([(n, w.vkey) for n, w in named], quorum, **kw)


def vw_pass(witness=WITNESSED, report=None, n=8):
    return verdict(0, counts=e36.C(verified=n), payload_states=e36.S(original=n),
                   witness=witness, witness_checkpoint=report)


def vw_fail(classes, witness=NOT_WITNESSED, report=None):
    return verdict(1, classes, e36.C(verified=8), e36.S(original=8),
                   witness=witness, witness_checkpoint=report)


def vw_unreadable():
    return verdict(2, ["input_unreadable"])


def vw_e36_case(cid):
    for found, _, fn in e36.REGISTRY:
        if found == cid:
            return fn(cid)
    raise SystemExit("generate.py: the frozen E36 generator has no case %s" % cid)


def vw_like_e36(cid, witness=NOT_WITNESSED, report=None):
    """Exit and classes of a frozen E36 case; counts are those of the 8-row bundle when E36 counts at all."""
    x = vw_e36_case(cid).expected
    counted = x["counts"] is not None
    return verdict(x["exit"], x["classes"], e36.C(verified=8) if counted else None,
                   e36.S(original=8) if counted else None, witness=witness, witness_checkpoint=report)


def vw_e36_bad_head_classes():
    """The classes the frozen E36 cases give a head whose only line of the pinned key does not verify."""
    hint = e36.KEY_E.id4(ORIGIN)
    found = {}
    for cid, group, fn in list(e36.REGISTRY):
        if group != "signature_and_policy":
            continue
        c = fn(cid)
        if not isinstance(c.bundle, e36.Bundle) or c.form != "dir" or c.trust != e36.T_STD or c.args:
            continue
        text, _, sigs = c.bundle.build().get("checkpoint.note", b"").partition(b"\n\n")
        results = []
        for line in sigs.split(b"\n"):
            parts = line.split(b" ")
            if len(parts) != 3:
                continue
            try:
                raw = base64.b64decode(parts[2], validate=True)
            except ValueError:
                continue
            if len(raw) == 68 and raw[:4] == hint:
                results.append(e36.ed_verify(e36.KEY_E.pub, text + b"\n", raw[4:]))
        if results and not any(results):
            found[cid] = tuple(c.expected["classes"])
    require(len(set(found.values())) == 1,
            "need one agreed E36 verdict for a head signature that does not verify, got %r" % found)
    return list(next(iter(found.values())))


def vw_case(cid, what, expected, bundle, policy=None, note=None, after=None, flags=(), history="host"):
    """The policy and the witness note are written beside the bundle directory, never inside it."""
    base = e36.cdir(cid)
    files = {e36.T_STD: e36.TRUST_FILES["standard"]}
    args = ["--trust", e36.T_STD]
    if policy is not None:
        files["policy.txt"] = policy
        args += ["--witness-policy", base + "/policy.txt"]
    if after is not None:
        args += ["--witnessed-after", str(after)]
    if note is not None:
        files["witness-checkpoint.note"] = note
        args += ["--witness-checkpoint", base + "/witness-checkpoint.note"]
    return Case(what, expected, files=files, bundle=bundle, args=args + list(flags), history=history)


# ---- group verifier_witness ------------------------------------------------


@case("verifier_witness", "policy_absent_unchanged")
def v_absent(cid):
    def lines(b):
        return [W1.line(T0, b.size, root=b.root),
                note_line(W2.name, flip(W2.payload(T0, b.size, b.root), 44))]

    return vw_case(
        cid,
        "No --witness-policy: exit 0 and 'not externally witnessed' exactly as E36, although the note holds a "
        "good line and a broken one, because no witness class is reachable without the flag.",
        vw_pass(NOT_WITNESSED), vw_bundle(lines=lines), history="verifier_only")


@case("verifier_witness", "policy_quorum_none")
def v_none(cid):
    return vw_case(
        cid,
        "The policy says 'quorum none': exit 0 and not externally witnessed, because the policy requires no "
        "witness even though a listed witness cosigned the head.",
        vw_pass(NOT_WITNESSED), vw_bundle(lines=vw_by((W1, T0))), policy=vw_policy("none", ("w1", W1)))


@case("verifier_witness", "single_witness_met")
def v_single(cid):
    return vw_case(
        cid, "The one required witness cosigned the head: exit 0, externally witnessed.",
        vw_pass(), vw_bundle(lines=vw_by((W1, T0))), policy=vw_policy("w1", ("w1", W1)))


@case("verifier_witness", "k_of_n_met")
def v_k_of_n(cid):
    return vw_case(
        cid, "Group 2 of three witnesses with genuine lines of the first and third: the quorum is met, exit 0.",
        vw_pass(), vw_bundle(lines=vw_by((W1, T0), (W3, T0 + 1))),
        policy=vw_policy("two", ("w1", W1), ("w2", W2), ("w3", W3), groups=[("two", "2", ["w1", "w2", "w3"])]))


@case("verifier_witness", "nested_groups_met")
def v_nested(cid):
    return vw_case(
        cid,
        "Quorum is all of (2 of w1, w2, w3) and w4; w2, w3 and w4 cosigned, so the inner group and then the "
        "outer one are met: exit 0.",
        vw_pass(), vw_bundle(lines=vw_by((W2, T0), (W3, T0 + 1), (W4, T0 + 2))),
        policy=vw_policy("top", ("w1", W1), ("w2", W2), ("w3", W3), ("w4", W4),
                         groups=[("pair", "2", ["w1", "w2", "w3"]), ("top", "all", ["pair", "w4"])]))


@case("verifier_witness", "not_met_one_of_two")
def v_not_met(cid):
    return vw_case(
        cid,
        "Group all of two witnesses and only one cosigned: witness_quorum, exit 1, with the counts of the "
        "otherwise good bundle.",
        vw_fail(["witness_quorum"]), vw_bundle(lines=vw_by((W1, T0))),
        policy=vw_policy("both", ("w1", W1), ("w2", W2), groups=[("both", "all", ["w1", "w2"])]))


def vw_bad_line(cid, what, lines, classes):
    return vw_case(cid, what, vw_fail(classes), vw_bundle(lines=lines),
                   policy=vw_policy("w1", ("w1", W1)), history="verifier_only")


@case("verifier_witness", "bad_cosignature_flipped_bit")
def v_flipped(cid):
    return vw_bad_line(
        cid,
        "The required witness's line has one signature bit flipped: witness_signature, and the quorum is not "
        "met because a failing line counts for nothing.",
        vw_changed(W1, lambda p: flip(p, 44)), ["witness_quorum", "witness_signature"])


@case("verifier_witness", "cosignature_other_size")
def v_other_size(cid):
    return vw_bad_line(
        cid,
        "A genuine cosignature of the size-7 head sits on the size-8 note: it fails over the stored note, so "
        "witness_signature and witness_quorum.",
        lambda b: [W1.line(T0, 7, root=vw_root(7))], ["witness_quorum", "witness_signature"])


@case("verifier_witness", "cosignature_other_root")
def v_other_root(cid):
    return vw_bad_line(
        cid,
        "A genuine cosignature of another size-8 root sits on this head: it fails over the stored note, so "
        "witness_signature and witness_quorum.",
        lambda b: [W1.line(T0, b.size, root=sha(b"another size-8 root"))],
        ["witness_quorum", "witness_signature"])


@case("verifier_witness", "unknown_witness_line_ignored")
def v_unknown(cid):
    def lines(b):
        return [UNKNOWN.line(T0, b.size, root=b.root),
                note_line(UNKNOWN.name, flip(UNKNOWN.payload(T0, b.size, b.root), 44)),
                W1_OTHER_KEY.line(T0, b.size, root=b.root),
                W1.line(T0, b.size, root=b.root)]

    return vw_case(
        cid,
        "Lines of an unlisted name, one of them broken, and a line with the witness's name under another key "
        "are not candidates; the genuine line meets the quorum: exit 0.",
        vw_pass(), vw_bundle(lines=lines), policy=vw_policy("w1", ("w1", W1)))


@case("verifier_witness", "line_wrong_length")
def v_length(cid):
    return vw_bad_line(
        cid,
        "A line matching the witness by name and id4 has a 75-byte payload where type 0x04 has 76: format, "
        "and the quorum is not met.",
        vw_changed(W1, lambda p: p[:-1]), ["format", "witness_quorum"])


@case("verifier_witness", "policy_dup_key")
def v_dup_key(cid):
    other = "other.example/maos-golden/w1"
    policy = policy_text([("w1", W1.vkey), ("w1-again", vkey_string(other, T_COSIG_ED25519, W1.pub))], "w1")
    return vw_case(
        cid,
        "One public key is listed under two witness names, which would let one signer count twice: the policy "
        "is refused, input_unreadable, exit 2.",
        vw_unreadable(), vw_bundle(lines=vw_by((W1, T0))), policy=policy)


@case("verifier_witness", "policy_syntax_errors")
def v_syntax(cid):
    return vw_case(
        cid,
        "An otherwise good policy holds the unknown line 'threshold 1': any other line is refused, "
        "input_unreadable, exit 2.",
        vw_unreadable(), vw_bundle(lines=vw_by((W1, T0))),
        policy=vw_policy("w1", ("w1", W1), extra=["threshold 1"]))


@case("verifier_witness", "policy_comments_tabs_opaque_names")
def v_lexical(cid):
    composed, decomposed, group = "t\u00e9moin", "te\u0301moin", "\u03c0-quorum"
    policy = (
        "# comments, blank lines, tabs and non-ASCII names\n"
        "\n"
        " \t # an indented comment\n"
        "witness\t%s\t%s\thttps://witness-one.example/maos\n"
        "witness  %s \t %s  \t\n"
        "\n"
        "group \t%s  all\t%s %s\t \n"
        "quorum\t %s \n"
    ) % (composed, W1.vkey, decomposed, W2.vkey, group, composed, decomposed, group)
    return vw_case(
        cid,
        "Comments, blank lines, runs of spaces and tabs and trailing white space are accepted, and two names "
        "that differ only in Unicode normalisation are two names: the quorum is met, exit 0.",
        vw_pass(), vw_bundle(lines=vw_by((W1, T0), (W2, T0 + 1))), policy=policy.encode("utf-8"))


@case("verifier_witness", "policy_member_in_two_groups_refused")
def v_two_groups(cid):
    return vw_case(
        cid,
        "Witness w1 is a member of two groups; a name is a group member at most once, so the policy is refused: "
        "input_unreadable, exit 2.",
        vw_unreadable(), vw_bundle(lines=vw_by((W1, T0), (W2, T0), (W3, T0))),
        policy=vw_policy("top", ("w1", W1), ("w2", W2), ("w3", W3),
                         groups=[("g1", "any", ["w1", "w2"]), ("g2", "any", ["w1", "w3"]),
                                 ("top", "all", ["g1", "g2"])]))


@case("verifier_witness", "policy_unpinned_log_ignored")
def v_unpinned_log(cid):
    b = vw_bundle(lines=vw_by((W1, T0)))
    b.hooks_note.append(
        lambda lines, text: lines.append((e36.KEY_U.pub, e36.KEY_U.id4(ORIGIN), e36.KEY_U.sign(text))))
    logs = [(e36.KEY_U.vkey(ORIGIN), "https://log.example/unpinned"), (e36.KEY_E.vkey(ORIGIN),)]
    return vw_case(
        cid,
        "A policy log line names a key the trust file does not pin, and the head also carries that key's line: "
        "both are ignored, the pinned Host line and the witness decide, exit 0.",
        vw_pass(), b, policy=vw_policy("w1", ("w1", W1), logs=logs), history="verifier_only")


@case("verifier_witness", "policy_inside_bundle")
def v_policy_inside(cid):
    policy = vw_policy("w1", ("w1", W1))
    b = vw_bundle(lines=vw_by((W1, T0)))
    b.hooks_final.append(lambda files: files.__setitem__("policy.txt", policy))
    return vw_case(
        cid,
        "--witness-policy points at a file inside the bundle directory: the party under audit would choose the "
        "witnesses, so trust_inside_bundle as for a trust file.",
        vw_like_e36("trust_inside_bundle"), b,
        flags=["--witness-policy", e36.cdir(cid) + "/bundle/policy.txt"], history="verifier_only")


@case("verifier_witness", "policy_witness_is_host_key_refused")
def v_host_key(cid):
    name, key = W1.name, e36.KEY_M

    def lines(b):
        sig = key.sign(cosig_message_ed25519(T0, ORIGIN, b.size, b.root))
        return [note_line(name, witness_id4(name, T_COSIG_ED25519, key.pub) + u64be(T0) + sig)]

    return vw_case(
        cid,
        "The policy's witness key is the manifest key pinned in the trust file, and its cosignature verifies: "
        "a Host is not its own witness, so the policy is refused, input_unreadable.",
        vw_unreadable(), vw_bundle(lines=lines),
        policy=policy_text([("w1", vkey_string(name, T_COSIG_ED25519, key.pub))], "w1"),
        history="verifier_only")


@case("verifier_witness", "policy_witness_named_by_origin_refused")
def v_origin_name(cid):
    named = Witness("w1", ORIGIN)
    return vw_case(
        cid,
        "The witness vkey's name is the log origin, and its cosignature verifies: the policy is refused, "
        "input_unreadable.",
        vw_unreadable(), vw_bundle(lines=vw_by((named, T0))), policy=vw_policy("w1", ("w1", named)),
        history="verifier_only")


@case("verifier_witness", "mldsa_witness_met")
def v_mldsa(cid):
    return vw_case(
        cid, "The required witness key is ML-DSA-44 (type 0x06) and its line verifies: exit 0.",
        vw_pass(), vw_bundle(lines=vw_by((W1_PQ, T0))), policy=vw_policy("pq", ("pq", W1_PQ)))


def vw_dual_policy():
    return vw_policy("dual", ("w1-ed25519", W1), ("w1-mldsa", W1_PQ),
                     groups=[("dual", "all", ["w1-ed25519", "w1-mldsa"])])


@case("verifier_witness", "mldsa_and_ed25519_group_all")
def v_dual(cid):
    return vw_case(
        cid, "Group all of one witness's Ed25519 and ML-DSA-44 keys and both lines verify: exit 0.",
        vw_pass(), vw_bundle(lines=vw_by((W1, T0), (W1_PQ, T0))), policy=vw_dual_policy())


@case("verifier_witness", "ed25519_forged_group_all_fails")
def v_dual_forged(cid):
    return vw_case(
        cid,
        "A forger who holds only the witness's Ed25519 key makes a line that verifies and no ML-DSA-44 line: "
        "group all is not met, witness_quorum.",
        vw_fail(["witness_quorum"]), vw_bundle(lines=vw_by((W1, T0))), policy=vw_dual_policy())


def vw_both():
    return vw_policy("both", ("w1", W1), ("w2", W2), groups=[("both", "all", ["w1", "w2"])])


@case("verifier_witness", "timestamps_printed_not_judged")
def v_times(cid):
    return vw_case(
        cid,
        "One cosignature says time 1 and the other a time in the year 2100: without --witnessed-after the "
        "verifier prints both and judges neither, because it reads no clock. Exit 0.",
        vw_pass(), vw_bundle(lines=vw_by((W1, 1), (W2, 4102444800))), policy=vw_both())


@case("verifier_witness", "witnessed_after_met")
def v_after_met(cid):
    return vw_case(
        cid, "--witnessed-after equals the cosignature time; 'at least' includes equality: exit 0.",
        vw_pass(), vw_bundle(lines=vw_by((W1, T0))), policy=vw_policy("w1", ("w1", W1)), after=T0)


@case("verifier_witness", "witnessed_after_stale")
def v_after_stale(cid):
    return vw_case(
        cid,
        "Both witnesses of a group all cosigned, one of them one second before --witnessed-after: the lines "
        "present meet the quorum and the fresh ones do not, so witness_stale.",
        vw_fail(["witness_stale"]), vw_bundle(lines=vw_by((W1, T0), (W2, T0 - 1))), policy=vw_both(), after=T0)


@case("verifier_witness", "cut_back_to_witnessed_head_quorum_met_without_flag")
def v_cut_back(cid):
    return vw_case(
        cid,
        "A log cut back to a witnessed size-5 head still carries its old cosignature: without "
        "--witnessed-after or a larger note the verifier can only say a witness saw this head. Exit 0.",
        vw_pass(n=5), vw_bundle(5, lines=vw_by((W1, T0 - 7200))), policy=vw_policy("w1", ("w1", W1)))


# ---- group tail ------------------------------------------------------------


def vw_tail(cid, what, expected, note, bundle=None, policy=True):
    """By default the bundle head (size 8) is cosigned by w1 and the policy requires w1."""
    bundle = vw_bundle(lines=vw_by((W1, T0))) if bundle is None else bundle
    return vw_case(cid, what, expected, bundle, note=note,
                   policy=vw_policy("w1", ("w1", W1)) if policy else None)


def vw_with_proof():
    b = vw_bundle(lines=vw_by((W1, T0)))
    e36._cons_member(b, 5)
    return b


@case("tail", "witness_checkpoint_larger_host_signed_truncated_tail")
def t_larger(cid):
    return vw_tail(
        cid,
        "The auditor supplies a Host-signed, cosigned size-10 note for a bundle that ends at 8: truncated_tail; "
        "the head itself still meets the quorum.",
        vw_fail(["truncated_tail"], WITNESSED, checkpoint_report(10, 8, "met")),
        vw_note(10, by=((W1, T0 + 600),)))


@case("tail", "witness_checkpoint_larger_cosignatures_stripped")
def t_stripped(cid):
    return vw_tail(
        cid,
        "The larger note has its cosignature lines stripped: truncated_tail on the Host signature alone; the "
        "note's quorum is reported as not met and adds no class.",
        vw_fail(["truncated_tail"], WITNESSED, checkpoint_report(10, 8, "not_met")),
        vw_note(10))


@case("tail", "witness_checkpoint_equal_same_root")
def t_equal(cid):
    return vw_tail(
        cid,
        "The supplied note has the head's size and root and no policy is given: consistent, exit 0, the note's "
        "quorum is not checked and nothing is claimed as witnessed.",
        vw_pass(NOT_WITNESSED, checkpoint_report(8, 8, "not_checked")),
        vw_note(8, by=((W1, T0),)), bundle=vw_bundle(), policy=False)


@case("tail", "witness_checkpoint_equal_other_root")
def t_fork(cid):
    return vw_tail(
        cid,
        "The supplied note has size 8 and another root, signed by the Host and cosigned: two heads of one "
        "size, inconsistent_head.",
        vw_fail(["inconsistent_head"], WITNESSED, checkpoint_report(8, 8, "met")),
        vw_note(8, root=sha(b"another size-8 root"), by=((W1, T0),)))


@case("tail", "witness_checkpoint_smaller_with_proof")
def t_smaller(cid):
    return vw_tail(
        cid,
        "The supplied note has size 5 and consistency.json proves 5 to 8: the head extends it, exit 0.",
        vw_pass(WITNESSED, checkpoint_report(5, 8, "met")),
        vw_note(5, by=((W1, T0 - 300),)), bundle=vw_with_proof())


@case("tail", "witness_checkpoint_smaller_no_proof")
def t_no_proof(cid):
    return vw_tail(
        cid,
        "The supplied note has size 5 and the bundle ships no consistency.json: the needed proof is absent, "
        "evidence_required_missing.",
        vw_like_e36("earlier_smaller_missing_proof", WITNESSED, checkpoint_report(5, 8, "met")),
        vw_note(5, by=((W1, T0 - 300),)))


@case("tail", "witness_checkpoint_smaller_bad_proof")
def t_bad_proof(cid):
    return vw_tail(
        cid,
        "The supplied cosigned size-5 root is not a prefix of this log, so the bundle's 5-to-8 proof fails "
        "against it: inconsistent_head.",
        vw_fail(["inconsistent_head"], WITNESSED, checkpoint_report(5, 8, "met")),
        vw_note(5, root=sha(b"another size-5 root"), by=((W1, T0 - 300),)), bundle=vw_with_proof())


@case("tail", "witness_checkpoint_other_origin")
def t_origin(cid):
    return vw_tail(
        cid,
        "The larger supplied note is signed by the Host key under another origin: it says nothing about this "
        "log, so origin_mismatch and no truncated_tail.",
        vw_like_e36("earlier_note_other_origin", WITNESSED),
        vw_note(10, by=((W1, T0 + 600),), origin=OTHER_ORIGIN))


@case("tail", "witness_checkpoint_bad_host_signature")
def t_bad_sig(cid):
    root = vw_root(10)
    text = e36.note_text(ORIGIN, 10, root)
    sig = flip(e36.KEY_E.sign(text), 32)
    require(not e36.ed_verify(e36.KEY_E.pub, text, sig), "the flipped Host signature still verifies")
    note = e36.note_bytes(ORIGIN, 10, root, [(e36.KEY_E.pub, e36.KEY_E.id4(ORIGIN), sig)])
    return vw_tail(
        cid,
        "The larger note's Host signature does not verify although a witness line does: the note fails the "
        "head policy, so the signature class of E36 and no truncated_tail.",
        vw_fail(vw_e36_bad_head_classes(), WITNESSED),
        note + W1.line(T0 + 600, 10, root=root))


@case("tail", "witness_checkpoint_inside_bundle")
def t_inside(cid):
    b = vw_with_proof()
    b.extra["earlier.note"] = vw_note(5, by=((W1, T0 - 300),))
    return vw_case(
        cid,
        "--witness-checkpoint points at the bundle's own earlier.note: a note from the party under audit is "
        "not the auditor's, so it is refused as a trust input inside the bundle.",
        vw_like_e36("consistent_with_inside_bundle"), b,
        flags=["--witness-checkpoint", e36.cdir(cid) + "/bundle/earlier.note"])


@case("tail", "bundled_earlier_note_witnessed_through")
def t_earlier(cid):
    b = vw_bundle()
    b.extra["earlier.note"] = vw_note(5, by=((W1, T0 - 300),))
    e36._cons_member(b, 5)
    return vw_case(
        cid,
        "The bundled earlier.note (size 5) meets the quorum and the head (size 8) has no cosignature: "
        "witnessed through 5 only, and the head fails the policy with witness_quorum.",
        vw_fail(["witness_quorum"]), b, policy=vw_policy("w1", ("w1", W1)))


# ---------------------------------------------------------------------------
# 12. algorithms, inclusion proof, hostile inputs (slice C)
# ---------------------------------------------------------------------------

CASE_GROUPS["algorithms"] = """trust_v1_loads_unchanged trust_v2_ml_dsa_head_passes
    trust_v2_required_algorithm_missing_policy_downgrade trust_v2_empty_required_warns trust_v2_stripped_pq_line
    trust_v2_refused_by_e36_verifier ml_dsa_signature_one_bit_flip ml_dsa_wrong_context ml_dsa_wrong_length
    manifest_v2_ml_dsa_entry manifest_v2_entry_stripped_under_requirement
    manifest_v1_unchanged_when_ml_dsa_off""".split()
CASE_GROUPS["inclusion_proof"] = """proof_valid_unwitnessed proof_valid_witnessed proof_wrong_index
    proof_wrong_leaf_hash proof_record_tampered proof_checkpoint_tampered proof_cosignature_missing_under_policy
    proof_extra_not_base64 proof_too_long proof_for_scrubbed_row proof_for_row_in_gap_refused""".split()
CASE_GROUPS["hostile"] = """policy_line_too_long policy_nesting_of_groups_deep
    note_with_64_lines_32_dual_key_witnesses note_at_the_document_limit tlog_proof_oversize
    response_body_oversize""".split()

# ---- group algorithms ------------------------------------------------------

ALG_CONTEXT = b"maos.audit-signature.v2"
ALG_BOTH = ("Ed25519", "ML-DSA-44")
HOST_PQ = Witness("host-mldsa-note", ORIGIN, T_COSIG_MLDSA)
HOST_PQ_UNPINNED = Witness("host-mldsa-note-unpinned", ORIGIN, T_COSIG_MLDSA)
MANIFEST_PQ = Witness("host-mldsa-manifest", ORIGIN, T_COSIG_MLDSA)


def alg_pq_line(b, make=None, drop_ed=False, key=HOST_PQ):
    """Add the Host's type 0x06 line (name: the origin, time: the head's signing second) before the index is made."""
    def hook(lines, text):
        at = b.head_ns // 1_000_000_000
        payload = key.payload(at, b.size, b.root) if make is None else make(at, b.size, b.root)
        if drop_ed:
            del lines[:]
        lines.append((key.pub, payload[:4], payload[4:]))

    b.hooks_note.append(hook)
    return b


def alg_trust(name, required, accept=ALG_BOTH, pq_note=True, pq_manifest=False):
    keys = e36.std_keys()
    if pq_note:
        keys.append(e36.TK(e36.KEY_E, ["checkpoint"], vkey=HOST_PQ.vkey))
    if pq_manifest:
        keys.append(e36.TK(e36.KEY_M, ["manifest"], vkey=MANIFEST_PQ.vkey))
    doc = e36.trust_doc(ORIGIN, keys, accept=accept,
                        extra_top={"schema": "maos.verifier-trust.v2", "required_algorithms": list(required)})
    return "inputs/trust/%s.json" % name, pretty(doc)


def alg_case(cid, what, expected, bundle, trust, history="verifier_only"):
    path, data = trust
    return Case(what, expected, files={path: data}, bundle=bundle, args=["--trust", path], history=history)


def alg_bad_head_verdict():
    """The verdict of the frozen E36 cases whose only head line of the pinned key does not verify."""
    classes = vw_e36_bad_head_classes()
    hint = e36.KEY_E.id4(ORIGIN)
    counted = {}
    for cid, group, fn in list(e36.REGISTRY):
        if group != "signature_and_policy":
            continue
        c = fn(cid)
        if not isinstance(c.bundle, e36.Bundle) or c.form != "dir" or c.trust != e36.T_STD or c.args:
            continue
        if sorted(c.expected["classes"]) != sorted(classes):
            continue
        text, _, sigs = c.bundle.build().get("checkpoint.note", b"").partition(b"\n\n")
        results = []
        for line in sigs.split(b"\n"):
            parts = line.split(b" ")
            if len(parts) != 3:
                continue
            try:
                raw = base64.b64decode(parts[2], validate=True)
            except ValueError:
                continue
            if len(raw) == 68 and raw[:4] == hint:
                results.append(e36.ed_verify(e36.KEY_E.pub, text + b"\n", raw[4:]))
        if results and not any(results):
            counted[cid] = c.expected["counts"] is not None
    require(len(set(counted.values())) == 1, "E36 bad head cases disagree on counting: %r" % counted)
    if next(iter(counted.values())):
        return vw_fail(classes)
    return verdict(1, classes)


@case("algorithms", "trust_v1_loads_unchanged")
def g_v1(cid):
    return vw_case(
        cid,
        "A v1 trust file and a head with the Host's Ed25519 line and an ML-DSA-44 line: the v1 file loads "
        "unchanged, pins no ML-DSA key, so the 0x06 line is of an unknown key and is ignored: exit 0.",
        vw_pass(NOT_WITNESSED), alg_pq_line(e36.plain(8)), history="verifier_only")


@case("algorithms", "trust_v2_ml_dsa_head_passes")
def g_head(cid):
    return alg_case(
        cid,
        "A v2 trust file requires Ed25519 and ML-DSA-44 and the head carries a verifying line of each pinned "
        "Host key: exit 0.",
        vw_pass(NOT_WITNESSED), alg_pq_line(e36.plain(8)), alg_trust("anchor-v2-both", ALG_BOTH))


@case("algorithms", "trust_v2_required_algorithm_missing_policy_downgrade")
def g_missing(cid):
    return alg_case(
        cid,
        "The trust file requires ML-DSA-44; the head's only 0x06 line is of a key that is not pinned, so no "
        "counted signature carries ML-DSA-44 although the Ed25519 head policy passes: policy_downgrade, exit 1.",
        vw_fail(["policy_downgrade"]), alg_pq_line(e36.plain(8), key=HOST_PQ_UNPINNED),
        alg_trust("anchor-v2-both", ALG_BOTH))


@case("algorithms", "trust_v2_empty_required_warns")
def g_empty(cid):
    return alg_case(
        cid,
        "required_algorithms is empty and the head is Ed25519 only: exit 0, and the verifier must print "
        "'downgrade protection is off: required_algorithms is empty' because nothing requires ML-DSA-44.",
        vw_pass(NOT_WITNESSED), e36.plain(8), alg_trust("anchor-v2-empty-required", ()), history="host")


@case("algorithms", "trust_v2_stripped_pq_line")
def g_stripped(cid):
    return alg_case(
        cid,
        "The ML-DSA-44 line was removed from checkpoint.note and the index re-issued; the Ed25519 line still "
        "verifies, but the trust file requires ML-DSA-44: policy_downgrade, exit 1.",
        vw_fail(["policy_downgrade"]), e36.plain(8), alg_trust("anchor-v2-both", ALG_BOTH))


@case("algorithms", "trust_v2_refused_by_e36_verifier")
def g_e36_refuses(cid):
    return alg_case(
        cid,
        "A v2 trust file that requires only Ed25519, over a plain bundle: the NEW verifier loads it and exits 0. "
        "The E36 verifier must refuse the same file as input_unreadable (exit 2), because it does not know the "
        "schema maos.verifier-trust.v2.",
        vw_pass(NOT_WITNESSED), e36.plain(8),
        alg_trust("anchor-v2-ed25519-only", ("Ed25519",), accept=("Ed25519",), pq_note=False), history="host")


def alg_bad_pq_case(cid, what, make):
    return alg_case(cid, what, alg_bad_head_verdict(), alg_pq_line(e36.plain(8), make=make, drop_ed=True),
                    alg_trust("anchor-v2-mldsa-required", ("ML-DSA-44",)))


@case("algorithms", "ml_dsa_signature_one_bit_flip")
def g_flip(cid):
    return alg_bad_pq_case(
        cid,
        "The head's only line is the pinned ML-DSA-44 key's, with one signature bit flipped: it does not verify, "
        "so the head fails exactly as an E36 head whose only signature is bad. Exit 1.",
        lambda at, size, root: flip(HOST_PQ.payload(at, size, root), 12))


@case("algorithms", "ml_dsa_wrong_context")
def g_context(cid):
    def make(at, size, root):
        sig = mldsa(HOST_PQ.label, HOST_PQ.message(at, size, root), ALG_CONTEXT)[1]
        return HOST_PQ.id4 + u64be(at) + sig

    return alg_bad_pq_case(
        cid,
        "The head's ML-DSA-44 signature was made with the manifest context maos.audit-signature.v2; a note "
        "signature uses the empty context, so it does not verify and the head fails. Exit 1.",
        make)


@case("algorithms", "ml_dsa_wrong_length")
def g_length(cid):
    return alg_case(
        cid,
        "The pinned ML-DSA-44 key's line has a 2431-byte payload where type 0x06 has 2432: format; it counts "
        "for nothing, so the required ML-DSA-44 is also missing: policy_downgrade. Exit 1.",
        vw_fail(["format", "policy_downgrade"]),
        alg_pq_line(e36.plain(8), make=lambda at, size, root: HOST_PQ.payload(at, size, root)[:-1]),
        alg_trust("anchor-v2-both", ALG_BOTH))


def alg_manifest_v2(with_pq):
    """Turn the E36 v1 manifest into v2: no signature_block, signatures over the v2 projection digest."""
    def edit(data):
        m = json.loads(data.decode("utf-8"))
        m["schema_version"] = "maos.audit-segment.v2"
        del m["signature_block"]
        digest = sha(e36.manifest_preimage(m))
        entries = [{"algorithm": "Ed25519", "key_id": e36.KEY_M.key_id,
                    "signature": e36.KEY_M.sign(digest).hex()}]
        if with_pq:
            entries.append({"algorithm": "ML-DSA-44", "key_id": MANIFEST_PQ.key_id,
                            "signature": mldsa(MANIFEST_PQ.label, digest, ALG_CONTEXT)[1].hex()})
        m["signatures"] = entries
        return json.dumps(m, indent=2, ensure_ascii=False).encode("utf-8")

    return edit


def alg_expired_bundle(with_pq):
    lay = e36.layout(e36.RER, opts={1: {"edit": alg_manifest_v2(with_pq)}})
    return alg_pq_line(lay.apply(e36.Bundle([])))


@case("algorithms", "manifest_v2_ml_dsa_entry")
def g_manifest_v2(cid):
    x = vw_e36_case("retained_expired_retained").expected
    return alg_case(
        cid,
        "The expired range's manifest is maos.audit-segment.v2 with verifying Ed25519 and ML-DSA-44 entries "
        "(context maos.audit-signature.v2) and the head carries both Host lines: the range is accepted as in "
        "E36's retained_expired_retained.",
        verdict(x["exit"], x["classes"], x["counts"], x["payload_states"], x["resumed"]),
        alg_expired_bundle(True), alg_trust("anchor-v2-both-manifest", ALG_BOTH, pq_manifest=True))


@case("algorithms", "manifest_v2_entry_stripped_under_requirement")
def g_manifest_stripped(cid):
    x = vw_e36_case("retained_expired_retained").expected
    counts = dict(x["counts"])
    counts["unaccounted"] += counts["expired"]
    counts["expired"] = 0
    return alg_case(
        cid,
        "The v2 manifest has lost its ML-DSA-44 entry (expiry receipt and index re-issued over the stripped "
        "file) while the trust file requires ML-DSA-44: the manifest is refused, so the expiry is not recorded "
        "and its positions are unaccounted. Exit 1.",
        verdict(1, ["expiry_unrecorded"], counts, x["payload_states"]),
        alg_expired_bundle(False), alg_trust("anchor-v2-both-manifest", ALG_BOTH, pq_manifest=True))


@case("algorithms", "manifest_v1_unchanged_when_ml_dsa_off")
def g_manifest_v1(cid):
    c = vw_e36_case("retained_expired_retained")
    require(c.trust == e36.T_STD, "retained_expired_retained no longer uses the standard trust file")
    x = c.expected
    return vw_case(
        cid,
        "With ML-DSA signing off the Host writes v1 manifests and a v1 trust file; this is E36's "
        "retained_expired_retained and the new verifier must give E36's verdict.",
        verdict(x["exit"], x["classes"], x["counts"], x["payload_states"], x["resumed"]), c.bundle)


# ---- group inclusion_proof -------------------------------------------------


def ip_path(m, leaves):
    """RFC 6962 section 2.1.1 audit path of leaf m."""
    if len(leaves) <= 1:
        return []
    k = split(len(leaves))
    if m < k:
        return ip_path(m, leaves[:k]) + [e36.mth(leaves[k:])]
    return ip_path(m - k, leaves[k:]) + [e36.mth(leaves[:k])]


def ip_root(index, size, leaf_hash, path):
    """RFC 9162 section 2.1.3.2: the root the path reaches, or None."""
    if index >= size:
        return None
    fn, sn, r = index, size - 1, leaf_hash
    for h in path:
        if sn == 0:
            return None
        if fn & 1 or fn == sn:
            r = node_hash(h, r)
            while not fn & 1 and fn != 0:
                fn, sn = fn >> 1, sn >> 1
        else:
            r = node_hash(r, h)
        fn, sn = fn >> 1, sn >> 1
    return r if sn == 0 else None


def ip_parts(b, index=None, leaf=None, kind=None):
    """What a proof of one rows.jsonl record of bundle b is made of."""
    built = b.build()
    lines = built["rows.jsonl"].split(b"\n")[:-1]
    positions, pos = [], 0
    for it in b.items:
        if it.make(pos) is not None:
            positions.append((pos, it.kind))
        pos += len(it.leaves)
    require(len(positions) == len(lines), "rows.jsonl does not hold one line per shown item")
    shown = {p: (k, line) for (p, k), line in zip(positions, lines)}
    if leaf is not None:
        found = [p for p in shown if p < b.size and b.leaves[p] == leaf]
        require(len(found) == 1, "need exactly one record with that leaf")
        index = found[0]
    if kind is not None:
        found = sorted(p for p in shown if p < b.size and shown[p][0] == kind)
        require(found, "no %s record under the head" % kind)
        index = found[0]
    require(index in shown, "no record at leaf index %r" % index)
    leaves = b.leaves[: b.size]
    leaf_hash = e36.mth(leaves[index : index + 1])
    path = ip_path(index, leaves)
    require(ip_root(index, b.size, leaf_hash, path) == b.root, "audit path does not reach the signed root")
    return {"index": index, "size": b.size, "root": b.root, "leaves": leaves, "leaf_hash": leaf_hash,
            "line": shown[index][1], "path": path, "note": built["checkpoint.note"]}


def ip_record(index, leaf_hash, line):
    """Canonical object, keys ascending; the row record is spliced in byte for byte."""
    return (b'{"leaf_hash":"' + leaf_hash.hex().encode("ascii") + b'","leaf_index":%d,"record":' % index
            + line + b',"schema":"maos.inclusion-record.v1"}')


def ip_file(p, extra=None):
    if extra is None:
        extra = b64(ip_record(p["index"], p["leaf_hash"], p["line"]))
    head = "c2sp.org/tlog-proof@v1\nextra %s\nindex %d\n" % (extra, p["index"])
    hashes = "".join(b64(h) + "\n" for h in p["path"])
    return (head + hashes + "\n").encode("ascii") + p["note"]


def ip_case(cid, what, expected, data, policy=None, history="host", flags=()):
    """--inclusion-proof FILE stands where the bundle argument would."""
    base = e36.cdir(cid)
    files = {e36.T_STD: e36.TRUST_FILES["standard"], "row.tlog-proof": data}
    args = ["--trust", e36.T_STD, "--inclusion-proof", base + "/row.tlog-proof"]
    if policy is not None:
        files["policy.txt"] = policy
        args += ["--witness-policy", base + "/policy.txt"]
    return Case(what, expected, files=files, args=args + list(flags), history=history)


def ip_unbound_classes():
    """The class the frozen E36 fixture gives a signed root that the shown rows do not hash to."""
    found = {}
    for cid, _, fn in list(e36.REGISTRY):
        c = fn(cid)
        if isinstance(c.bundle, e36.Bundle) and c.bundle.root_override is not None:
            found[cid] = frozenset(c.expected["classes"])
    require(found, "no frozen E36 case signs a root other than the rows' root")
    alone = {s for s in found.values() if len(s) == 1}
    common = next(iter(alone)) if len(alone) == 1 else frozenset.intersection(*found.values())
    require(len(common) == 1, "need one E36 class for an unbound root, got %r" % found)
    return sorted(common)


@case("inclusion_proof", "proof_valid_unwitnessed")
def p_valid(cid):
    return ip_case(
        cid,
        "A proof of the row at leaf index 4 under a Host-signed size-8 head: signature, recomputed leaf and audit "
        "path all hold: exit 0, not externally witnessed, since no policy is given.",
        verdict(0), ip_file(ip_parts(e36.plain(8), 4)))


@case("inclusion_proof", "proof_valid_witnessed")
def p_witnessed(cid):
    p = ip_parts(e36.plain(8), 4)
    note = p["note"] + W1.line(T0, p["size"], root=p["root"])
    return ip_case(
        cid,
        "The same proof whose checkpoint carries the required witness's cosignature: exit 0, externally "
        "witnessed, because the quorum is met on the proof's checkpoint.",
        verdict(0, witness=WITNESSED), ip_file(dict(p, note=note)), policy=vw_policy("w1", ("w1", W1)))


@case("inclusion_proof", "proof_wrong_index")
def p_index(cid):
    p = ip_parts(e36.plain(8), 4)
    require(ip_root(5, p["size"], p["leaf_hash"], p["path"]) != p["root"], "index 5 still reaches the root")
    return ip_case(
        cid,
        "The index line and leaf_index both say 5 for the leaf at 4: the audit path does not reach the signed "
        "root at that position, so the record is not proven there. Exit 1.",
        verdict(1, ip_unbound_classes()), ip_file(dict(p, index=5)), history="verifier_only")


@case("inclusion_proof", "proof_wrong_leaf_hash")
def p_leaf(cid):
    p = ip_parts(e36.plain(8), 4)
    other = e36.mth(p["leaves"][5:6])
    require(other != p["leaf_hash"], "leaf hashes are equal")
    return ip_case(
        cid,
        "leaf_hash in the extra line is that of another row; the leaf recomputed from the record differs, so "
        "the unauthenticated field must not be trusted. Exit 1.",
        verdict(1, ip_unbound_classes()), ip_file(dict(p, leaf_hash=other)), history="verifier_only")


@case("inclusion_proof", "proof_record_tampered")
def p_record(cid):
    p = ip_parts(e36.plain(8), 4)
    ts = e36.std_row(5).timestamp_ns[1]
    old = b'"timestamp_ns":%d' % ts
    require(p["line"].count(old) == 1, "timestamp_ns not found once in the record")
    line = p["line"].replace(old, b'"timestamp_ns":%d' % (ts + 1))
    return ip_case(
        cid,
        "timestamp_ns in the record is one higher than what was logged, leaf_hash and path untouched: the leaf "
        "recomputed by the E36 rules is not the proven one. Exit 1.",
        verdict(1, ip_unbound_classes()), ip_file(dict(p, line=line)), history="verifier_only")


@case("inclusion_proof", "proof_checkpoint_tampered")
def p_checkpoint(cid):
    honest = ip_parts(e36.plain(8), 4)
    forged = ip_parts(e36.Bundle([e36.row_item(e36.std_row(i, 2 if i == 5 else 1)) for i in range(1, 9)]), 4)
    require(forged["root"] != honest["root"], "forged root equals the honest one")
    sig = e36.KEY_E.sign(e36.note_text(ORIGIN, 8, honest["root"]))
    require(not e36.ed_verify(e36.KEY_E.pub, e36.note_text(ORIGIN, 8, forged["root"]), sig),
            "the old signature verifies over the forged root")
    note = e36.note_bytes(ORIGIN, 8, forged["root"], [(e36.KEY_E.pub, e36.KEY_E.id4(ORIGIN), sig)])
    return ip_case(
        cid,
        "Record, leaf hash, path and checkpoint root are replaced consistently, but the Host signature is the one "
        "over the true root: the proof is internally sound and the checkpoint is not signed. Exit 1.",
        verdict(1, vw_e36_bad_head_classes()), ip_file(dict(forged, note=note)), history="verifier_only")


@case("inclusion_proof", "proof_cosignature_missing_under_policy")
def p_missing(cid):
    return ip_case(
        cid,
        "The policy requires w1 and the proof's checkpoint holds only the Host line: witness_quorum, exit 1.",
        verdict(1, ["witness_quorum"]), ip_file(ip_parts(e36.plain(8), 4)),
        policy=vw_policy("w1", ("w1", W1)))


@case("inclusion_proof", "proof_extra_not_base64")
def p_extra(cid):
    return ip_case(
        cid,
        "The extra line holds characters outside the base64 alphabet: the file breaks its grammar: format, "
        "exit 1.",
        verdict(1, ["format"]), ip_file(ip_parts(e36.plain(8), 4), extra="not*base64*"),
        history="verifier_only")


@case("inclusion_proof", "proof_too_long")
def p_long(cid):
    p = ip_parts(e36.plain(8), 4)
    path = p["path"] + [sha(b"surplus proof node %d" % i) for i in range(64 - len(p["path"]))]
    require(len(path) == 64, "need 64 proof lines")
    return ip_case(
        cid,
        "64 proof lines: no tree below 2^63 leaves has a path longer than 63, and this size-8 tree needs 3: "
        "format, exit 1.",
        verdict(1, ["format"]), ip_file(dict(p, path=path)), history="verifier_only")


@case("inclusion_proof", "proof_for_scrubbed_row")
def p_scrubbed(cid):
    b, r4, _ = e36.scrub_base()
    return ip_case(
        cid,
        "The record of a scrubbed row, as rows.jsonl writes it, still recomputes to the logged leaf: inclusion "
        "is proven, exit 0. A proof carries no receipts, so it says nothing about why the payload is gone.",
        verdict(0), ip_file(ip_parts(b, leaf=e36.leaf_of(r4))))


@case("inclusion_proof", "proof_for_row_in_gap_refused")
def p_gap(cid):
    b = vw_e36_case("pass_with_pre_tree_gap_exit_3").bundle
    return ip_case(
        cid,
        "The record offered is a gap record, not a row record: the leaf is in the tree but no logged row is "
        "proven by it, so the file is refused: format, exit 1.",
        verdict(1, ["format"]), ip_file(ip_parts(b, kind="gap")), history="verifier_only")


# ---- group hostile ---------------------------------------------------------

# The E36 verifier reads a document whole up to --max-document-bytes (default 64 MiB); the two limit cases
# lower it, so that the fixture stays small and the limit they name is the one in force.
HX_DOCUMENT_LIMIT = 1 << 20
HX_LIMIT_FLAGS = ("--max-document-bytes", str(HX_DOCUMENT_LIMIT))


@case("hostile", "policy_line_too_long")
def x_long_line(cid):
    return vw_case(
        cid,
        "A policy holds one line of 1048576 octets that is no policy keyword: whatever the line limit, the file "
        "is refused without a crash: input_unreadable, exit 2.",
        vw_unreadable(), vw_bundle(lines=vw_by((W1, T0))),
        policy=vw_policy("w1", ("w1", W1), extra=["x" * (1 << 20)]), history="verifier_only")


@case("hostile", "policy_nesting_of_groups_deep")
def x_deep(cid):
    depth = 2000
    groups = [("g1", "any", ["w1"])] + [("g%d" % i, "any", ["g%d" % (i - 1)]) for i in range(2, depth + 1)]
    return vw_case(
        cid,
        "2000 groups, each holding the one before it: over the limit of 32 groups, so the policy is refused "
        "without recursion failure: input_unreadable, exit 2.",
        vw_unreadable(), vw_bundle(lines=vw_by((W1, T0))),
        policy=vw_policy("g%d" % depth, ("w1", W1), groups=groups), history="verifier_only")


@case("hostile", "note_with_64_lines_32_dual_key_witnesses")
def x_dual_keys(cid):
    pairs = []
    for i in range(1, 33):
        name = "dual-%02d.example/maos-golden/w" % i
        pairs.append((Witness("dual-%02d" % i, name), Witness("dual-%02d-mldsa" % i, name, T_COSIG_MLDSA)))

    def lines(b):
        out = []
        for ed, pq in pairs:
            out += [ed.line(T0, b.size, root=b.root), pq.line(T0, b.size, root=b.root)]
        require(len(out) == 64, "need 64 witness lines")
        return out

    named = [("e%02d" % i, pairs[i - 1][0]) for i in range(1, 17)]
    named += [("p%02d" % i, pairs[i - 1][1]) for i in range(17, 33)]
    return vw_case(
        cid,
        "64 cosignature lines of 32 dual-key witnesses; the policy names 32 keys (Ed25519 of the first 16, "
        "ML-DSA-44 of the last 16) in a group all. The note has no line cap, the other 32 lines are of unlisted "
        "keys, and every listed key verifies: exit 0.",
        vw_pass(), vw_bundle(lines=lines),
        policy=vw_policy("all32", *named, groups=[("all32", "all", [n for n, _ in named])]))


@case("hostile", "note_at_the_document_limit")
def x_note_limit(cid):
    b = vw_bundle(lines=vw_by((W1, T0)))
    b.hooks_members.append(
        lambda m: m.update({"checkpoint.note": padded_body(m["checkpoint.note"], HX_DOCUMENT_LIMIT)}))
    return vw_case(
        cid,
        "checkpoint.note is exactly %d bytes, padded with lines of unknown keys after the Host and witness "
        "lines: at the limit it is read whole, the unknown lines are ignored: exit 0." % HX_DOCUMENT_LIMIT,
        vw_pass(), b, policy=vw_policy("w1", ("w1", W1)), flags=HX_LIMIT_FLAGS, history="verifier_only")


@case("hostile", "tlog_proof_oversize")
def x_proof_oversize(cid):
    p = ip_parts(e36.plain(8), 4)
    prefix = len(ip_file(p)) - len(p["note"])
    data = ip_file(dict(p, note=padded_body(p["note"], HX_DOCUMENT_LIMIT + 1 - prefix)))
    require(len(data) == HX_DOCUMENT_LIMIT + 1, "proof file length")
    x = vw_e36_case("member_bytes_limit").expected
    return ip_case(
        cid,
        "An otherwise valid proof file one byte over %d bytes: it is refused for its size, as E36 refuses an "
        "input over a byte limit, and is not judged." % HX_DOCUMENT_LIMIT,
        verdict(x["exit"], x["classes"]), data, history="verifier_only", flags=HX_LIMIT_FLAGS)


@case("hostile", "response_body_oversize")
def x_response(cid):
    total = 16 * 65536
    name = "response-%d.txt" % total
    inp, exp = interval_once(8, [answer(200, body_file=name)], row(W1, "rejected", "witness_bad_response"))
    for item in inp["witness_script"][W1.name]:
        del item["body"]
    return one(
        "A 200 body of %d bytes that begins with a valid line: the Host reads no more than 65536 bytes, refuses "
        "the whole response and stores nothing, because a cut body is not a response." % total,
        (inp, exp), {name: padded_body(W1.line(T0, 8), total)})


# === SLICE B AND C CASES ARE APPENDED ABOVE main() ===


# ---------------------------------------------------------------------------
# assembly
# ---------------------------------------------------------------------------


def self_test():
    w = Witness("self-test", "w.example/" + "a" * 38)
    size, root = 123456789, root_of("main", 7)
    payload = w.payload(T0, size, root)
    require(len(w.name) == 48 and len(ORIGIN) == 45, "name lengths")
    require(payload[:4] == sha(w.name.encode() + b"\n\x04" + w.pub)[:4], "key hint")
    require(len(payload) == 76 and len(b64(payload)) == 104, "type 0x04 lengths")
    require(e36.ed_verify(w.pub, cosig_message_ed25519(T0, ORIGIN, size, root), payload[12:]),
            "own cosignature does not verify")
    require(len(note_line(w.name, payload)) == 158, "type 0x04 line bytes")
    require(len(host_note(size, root)) == 245, "Host-only note bytes")
    pq = bytes(4 + 8 + MLDSA_SIG_BYTES)
    require(len(pq) == 2432 and len(b64(pq)) == 3244, "type 0x06 lengths")
    require(len(note_line(w.name, pq)) == 3298 and len(note_line(ORIGIN, pq)) == 3295, "type 0x06 line bytes")
    # signed-note v1.1.0 example verifier key
    name, hint, key = "example.com/foo+530d903a+AekyeRrm56hApGFkyQR4ZCbV54Id2LKaANYcrnKv3U2k".split("+", 2)
    raw = base64.b64decode(key)
    require(raw[0] == T_LOG_ED25519 and witness_id4(name, raw[0], raw[1:]).hex() == hint, "signed-note key id")
    # tlog-cosignature v1.1.0 example signature input
    want = (b"cosignature/v1\ntime 1679315147\nexample.com/behind-the-sofa\n20852163\n"
            b"CsUYapGGPo4dkMgIAUqom/Xajj7h2fB2MPA3j2jxq2I=\n")
    require(cosig_message_ed25519(1679315147, "example.com/behind-the-sofa", 20852163, SPEC_ROOT) == want,
            "cosignature message example")
    for n in range(1, 18):
        for m in range(1, n):
            require(consistency_ok(m, n, proof(m, n), root_of("main", m), root_of("main", n)), "proof self-test")


def check_case_list():
    ids = [cid for cid, _, _ in REGISTRY]
    require(len(ids) == len(set(ids)), "a case id is registered twice")
    groups = {g for _, g, _ in REGISTRY} | set(CASE_GROUPS)
    for group in sorted(groups):
        have = sorted(cid for cid, g, _ in REGISTRY if g == group)
        want = sorted(CASE_GROUPS.get(group, []))
        require(have == want, "group %s differs from the contract: missing %s, extra %s"
                % (group, sorted(set(want) - set(have)), sorted(set(have) - set(want))))


def generated_cases():
    files, cases = {}, []
    for cid, group, fn in sorted(REGISTRY, key=lambda t: GROUP_ORDER.index(t[1])):
        c = fn(cid)
        base = "inputs/cases/%s" % cid
        inputs = []
        if c.bundle is not None:
            built = c.bundle.build() if isinstance(c.bundle, e36.Bundle) else c.bundle
            for name, data in built.items():
                files["%s/bundle/%s" % (base, name)] = data
            inputs.append("%s/bundle" % base)
            if isinstance(c.bundle, e36.Bundle) and c.expected.get("counts") is not None:
                e36._check_expected(cid, c.expected, c.bundle.size)
        for name, data in sorted(c.files.items()):
            rel = name if name.startswith("inputs/") else "%s/%s" % (base, name)
            require(files.setdefault(rel, data) == data, "two contents for %s" % rel)
            inputs.append(rel)
        inputs += c.inputs
        require(inputs, "case %s has no input" % cid)
        files["expected/%s.json" % cid] = pretty(c.expected)
        cases.append({"id": cid, "group": group, "what": c.what, "history": c.history, "inputs": inputs,
                      "args": c.args, "expected": "expected/%s.json" % cid})
    return files, cases


def tree_sha256(root):
    paths, links = e36.walk_disk(root)
    require(not links, "symlink in %s: %s" % (root, links))
    require(paths, "empty directory %s" % root)
    digest = hashlib.sha256()
    for rel in sorted(paths, key=lambda p: p.encode("utf-8")):
        with open(os.path.join(root, *rel.split("/")), "rb") as f:
            data = f.read()
        digest.update(rel.encode("utf-8") + b"\x00" + sha(data).hex().encode("ascii") + b"\n")
    return digest.hexdigest()


def e36_pin():
    return {
        "directory": "crates/maos-eval/fixtures/evidence-core-v1/",
        "tree_sha256": tree_sha256(E36_DIR),
        "verifier_at_e36_exit": {"commit": E36_COMMIT, "sha256_of_verify_py": VERIFY_SHA},
        "rust_note_writer_sha256": NOTE_SHA,
    }


def second_implementation_agrees(files):
    """E37-REQ-01f: the recorded verdicts of the second implementation judge these very bytes and agree."""
    record = json.loads(read_disk(SECOND_REL).decode("utf-8"))
    require(record.get("schema") == "maos.second-implementation.v1", "second implementation: wrong schema")
    for rel, digest in record["files"].items():
        data = files[rel] if rel in files else read_disk(rel)
        require(sha(data).hex() == digest, "second implementation judged other bytes of %s: run it again" % rel)
    verdicts = record["verdicts"]
    for cid in ("ed25519_cosignature_vectors", "ml_dsa_44_torchwood_captured_lines"):
        expected = json.loads(files["expected/%s.json" % cid].decode("utf-8"))["vectors"]
        require(set(verdicts[cid]) == {v["name"] for v in expected}, "second implementation: %s case list" % cid)
        for v in expected:
            require(verdicts[cid][v["name"]] == (v["verdict"] == "valid"),
                    "second implementation disagrees on %s/%s" % (cid, v["name"]))
    keys = verdicts["key_id_vectors_type_0x04_0x06"]
    require(keys and all(keys.values()), "second implementation disagrees on a key id")
    acvp = verdicts["ml_dsa_44_acvp_sigver_subset"]
    for v in acvp_vectors()[1]:
        require(acvp.get(str(v["tc_id"])) == v["valid"], "second implementation disagrees on ACVP tcId %d" % v["tc_id"])


def build_all():
    self_test()
    check_case_list()
    files, cases = generated_cases()
    hand = {rel: read_disk(rel) for rel in HAND_WRITTEN if on_disk(rel)}
    entries = dict(files)
    entries.update(hand)
    if _MLDSA["requests"] is None:
        second_implementation_agrees(files)
    manifest = {
        "schema": MANIFEST_SCHEMA,
        "revision": REVISION,
        "contract_version": CONTRACT_VERSION,
        "generator": {"path": "generate.py", "author": GENERATOR_AUTHOR, "method": GENERATOR_METHOD},
        "e36_fixture": e36_pin(),
        "files": [{"path": p, "sha256": sha(d).hex(), "bytes": len(d)}
                  for p, d in sorted(entries.items(), key=lambda t: t[0].encode("utf-8"))],
        "cases": cases,
    }
    files["manifest.json"] = pretty(manifest)
    return files, hand


def write_file(root, rel, data):
    path = os.path.join(root, *rel.split("/"))
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)


def cmd_write(root):
    files, hand = build_all()
    keep = set(files) | set(HAND_WRITTEN)
    if os.path.isdir(root):
        stale, links = e36.walk_disk(root)
        for rel in stale + links:
            if rel not in keep and rel.split("/")[0] in ("inputs", "expected"):
                os.remove(os.path.join(root, *rel.split("/")))
    for rel, data in files.items():
        write_file(root, rel, data)
    for dp, _, _ in os.walk(root, topdown=False):
        if dp != root and not os.listdir(dp):
            os.rmdir(dp)
    if os.path.abspath(root) != HERE:
        for rel, data in hand.items():
            write_file(root, rel, data)
    print("wrote %d generated files to %s" % (len(files), root))
    return 0


def cmd_check():
    files, hand = build_all()
    problems = ["missing: %s" % rel for rel in HAND_WRITTEN if rel not in hand]
    disk, links = e36.walk_disk(HERE)
    problems += ["symlink: %s" % rel for rel in links]
    for rel, data in sorted(files.items()):
        parts = rel.split("/")
        if any(os.path.islink(os.path.join(HERE, *parts[:k])) for k in range(1, len(parts) + 1)):
            continue
        if not on_disk(rel):
            problems.append("missing: %s" % rel)
        elif read_disk(rel) != data:
            problems.append("differs: %s" % rel)
    expect = set(files) | set(HAND_WRITTEN)
    problems += ["extra: %s" % rel for rel in disk if rel not in expect]
    if on_disk("manifest.json"):
        try:
            committed = {e["path"]: e["sha256"]
                         for e in json.loads(read_disk("manifest.json").decode("utf-8"))["files"]}
        except (ValueError, KeyError, TypeError) as exc:
            committed = {}
            problems.append("unreadable: manifest.json (%s)" % exc)
        for rel in HAND_WRITTEN:
            if rel in hand and committed.get(rel) not in (None, sha(hand[rel]).hex()):
                problems.append("differs from manifest.json: %s" % rel)
    for line in problems:
        print(line)
    if problems:
        print("check FAILED: %d problem(s)" % len(problems))
        return 1
    print("check ok: %d generated files and %d hand-written files match" % (len(files), len(HAND_WRITTEN)))
    return 0


def cmd_requests(path):
    _MLDSA["requests"] = {}
    self_test()
    check_case_list()
    generated_cases()
    requests = [_MLDSA["requests"][k] for k in sorted(_MLDSA["requests"])]
    with open(path, "wb") as f:
        f.write(pretty({"schema": "maos.mldsa-requests.v1", "requests": requests}))
    print("wrote %d ML-DSA-44 signing requests to %s" % (len(requests), path))
    return 0


def main(argv):
    ap = argparse.ArgumentParser(description="Golden fixture generator, evidence-anchor-v1.")
    mode = ap.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="regenerate in memory and compare every byte")
    mode.add_argument("--out", metavar="DIR", help="write the generated tree to DIR")
    mode.add_argument("--requests", metavar="FILE", help="write the ML-DSA-44 signing requests")
    a = ap.parse_args(argv)
    if a.requests:
        return cmd_requests(a.requests)
    if a.check:
        return cmd_check()
    return cmd_write(os.path.abspath(a.out) if a.out else HERE)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
