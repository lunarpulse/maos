#!/usr/bin/env python3
"""Golden fixture generator for Epic 36, evidence-core-v1.

Everything under inputs/ and expected/ and manifest.json is built here from
constants.  Python >= 3.9, standard library only.  No clock, no randomness, no
locale, no hash-order dependence, no MAOS code and no MAOS tool.

The only source of byte truth is
_bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/
arch-epic-epic-36-evidence-core/contract.yaml (v1.5.1).  Every section below
names the contract part it implements.  The RFC 8032 signing, HKDF, typed
values, leaf, tree, note, receipt, manifest, index, tar and JSON-line writers
are written from that text; the Host segment manifest shape (a v1 JSON struct,
signed over the sha256 of its key-sorted compact JSON without signature_block
and signatures) was read from crates/maos-audit/src/segment.rs.

Usage
    python3 generate.py                       write the directory this file lives in
    python3 generate.py --check               regenerate in memory, compare every byte
    python3 generate.py --against-contract C  compare the case list with fixture.cases of C
    python3 generate.py --out DIR             write the generated tree to DIR instead
"""
from __future__ import annotations

import sys

sys.dont_write_bytecode = True  # --check must never write into the tree

import argparse
import base64
import dataclasses
import datetime
import re
import hashlib
import hmac
import json
import os
import struct
import zlib

REVISION = "evidence-core-v1"
CONTRACT_VERSION = "1.5.1"
MANIFEST_SCHEMA = "maos.golden-fixture.v1"
HERE = os.path.dirname(os.path.abspath(__file__))
VECTORS_REL = "inputs/crypto/ed25519-vectors.json"  # authored elsewhere; kept byte for byte
HAND_WRITTEN = ("LICENSES/Apache-2.0.txt", "README.md", "generate.py", VECTORS_REL)  # hashed from disk, never generated
GENERATOR_AUTHOR = (
    "Murat, BMad Master Test Architect agent: a build session separate from the "
    "story 36.1 verifier builder"
)
GENERATOR_METHOD = (
    "written from contract.yaml v1.5.1 (and the Host segment manifest struct in "
    "crates/maos-audit/src/segment.rs) before any producer or verifier existed; stdlib "
    "only; no MAOS code imported or called; reproduces leaf_and_tree.check_vector "
    "and aborts on a disagreement"
)

# ---------------------------------------------------------------------------
# 0. small helpers
# ---------------------------------------------------------------------------


def sha(b: bytes) -> bytes:
    return hashlib.sha256(b).digest()


def u64(n: int) -> bytes:
    return struct.pack(">Q", n)


def b64(b: bytes) -> str:
    return base64.b64encode(b).decode("ascii")


EMPTY_SHA = sha(b"")
assert EMPTY_SHA.hex() == "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"

# ---------------------------------------------------------------------------
# 1. canonical JSON lines (contract encodings.json_lines)
# ---------------------------------------------------------------------------


def jstr(s: str) -> str:
    out = ['"']
    for ch in s:
        o = ord(ch)
        if ch == '"':
            out.append('\\"')
        elif ch == "\\":
            out.append("\\\\")
        elif o == 8:
            out.append("\\b")
        elif o == 12:
            out.append("\\f")
        elif o == 10:
            out.append("\\n")
        elif o == 13:
            out.append("\\r")
        elif o == 9:
            out.append("\\t")
        elif o < 0x20:
            out.append("\\u%04x" % o)
        else:  # non-ASCII is written as UTF-8; the solidus and 0x7F are not escaped
            out.append(ch)
    out.append('"')
    return "".join(out)


def canon(v) -> str:
    """One JSON value, no whitespace, keys in insertion order (the contract's order)."""
    if v is None:
        return "null"
    if v is True:
        return "true"
    if v is False:
        return "false"
    if isinstance(v, int):
        return str(v)
    if isinstance(v, str):
        return jstr(v)
    if isinstance(v, (list, tuple)):
        return "[" + ",".join(canon(x) for x in v) + "]"
    if isinstance(v, dict):
        return "{" + ",".join(jstr(k) + ":" + canon(x) for k, x in v.items()) + "}"
    raise TypeError("not a canonical JSON value: %r" % (v,))


def jline(v) -> bytes:
    return canon(v).encode("utf-8") + b"\n"


def jsonl(values) -> bytes:
    return b"".join(jline(v) for v in values)


def pretty(v) -> bytes:
    """Human-readable JSON for files the contract does not freeze (trust files, expected files)."""
    return (json.dumps(v, indent=2, ensure_ascii=False) + "\n").encode("utf-8")


# ---------------------------------------------------------------------------
# 2. Ed25519 (RFC 8032), HKDF-SHA-256 (RFC 5869), key ids (signature_list, evidence_subkey)
# ---------------------------------------------------------------------------

_P = 2**255 - 19
_L = 2**252 + 27742317777372353535851937790883648493
_D = -121665 * pow(121666, _P - 2, _P) % _P


def _inv(x):
    return pow(x, _P - 2, _P)


def _padd(p, q):
    a = (p[1] - p[0]) * (q[1] - q[0]) % _P
    b = (p[1] + p[0]) * (q[1] + q[0]) % _P
    c = 2 * p[3] * q[3] * _D % _P
    d = 2 * p[2] * q[2] % _P
    e, f, g, h = b - a, d - c, d + c, b + a
    return (e * f % _P, g * h % _P, f * g % _P, e * h % _P)


def _pmul(s, p):
    r = (0, 1, 1, 0)
    while s > 0:
        if s & 1:
            r = _padd(r, p)
        p = _padd(p, p)
        s >>= 1
    return r


def _peq(p, q):
    return (p[0] * q[2] - q[0] * p[2]) % _P == 0 and (p[1] * q[2] - q[1] * p[2]) % _P == 0


def _recover_x(y, sign):
    if y >= _P:
        return None
    x2 = (y * y - 1) * _inv(_D * y * y + 1) % _P
    if x2 == 0:
        return None if sign else 0
    x = pow(x2, (_P + 3) // 8, _P)
    if (x * x - x2) % _P:
        x = x * pow(2, (_P - 1) // 4, _P) % _P
    if (x * x - x2) % _P:
        return None
    if (x & 1) != sign:
        x = _P - x
    return x


_GY = 4 * _inv(5) % _P
_GX = _recover_x(_GY, 0)
_G = (_GX, _GY, 1, _GX * _GY % _P)


def _compress(p):
    zi = _inv(p[2])
    x, y = p[0] * zi % _P, p[1] * zi % _P
    return (y | ((x & 1) << 255)).to_bytes(32, "little")


def _decompress(s):
    y = int.from_bytes(s, "little")
    sign = y >> 255
    y &= (1 << 255) - 1
    x = _recover_x(y, sign)
    return None if x is None else (x, y, 1, x * y % _P)


def _sha512(b):
    return hashlib.sha512(b).digest()


def ed_public(seed: bytes) -> bytes:
    h = _sha512(seed)
    a = int.from_bytes(h[:32], "little")
    a &= (1 << 254) - 8
    a |= 1 << 254
    return _compress(_pmul(a, _G))


def ed_sign(seed: bytes, msg: bytes) -> bytes:
    h = _sha512(seed)
    a = int.from_bytes(h[:32], "little")
    a &= (1 << 254) - 8
    a |= 1 << 254
    pub = _compress(_pmul(a, _G))
    r = int.from_bytes(_sha512(h[32:] + msg), "little") % _L
    rr = _compress(_pmul(r, _G))
    k = int.from_bytes(_sha512(rr + pub + msg), "little") % _L
    return rr + ((r + k * a) % _L).to_bytes(32, "little")


def ed_verify(pub: bytes, msg: bytes, sig: bytes) -> bool:
    """The contract's rules: lengths, s < L, canonical R and A, small order refused, cofactorless."""
    if len(pub) != 32 or len(sig) != 64:
        return False
    a, r = _decompress(pub), _decompress(sig[:32])
    if a is None or r is None:
        return False
    s = int.from_bytes(sig[32:], "little")
    if s >= _L:
        return False
    for pt in (a, r):
        e = _pmul(8, pt)
        if e[0] % _P == 0 and (e[1] - e[2]) % _P == 0:
            return False
    k = int.from_bytes(_sha512(sig[:32] + pub + msg), "little") % _L
    return _peq(_pmul(s, _G), _padd(r, _pmul(k, a)))


def hkdf_sha256(ikm: bytes, info: bytes, length: int = 32, salt: bytes = b"") -> bytes:
    prk = hmac.new(salt or b"\x00" * 32, ikm, hashlib.sha256).digest()
    out, t, i = b"", b"", 1
    while len(out) < length:
        t = hmac.new(prk, t + info + bytes([i]), hashlib.sha256).digest()
        out += t
        i += 1
    return out[:length]


_SIGN_CACHE = {}


class Key:
    """An Ed25519 key pair from a 32-byte seed."""

    def __init__(self, name: str, seed: bytes):
        assert len(seed) == 32
        self.name, self.seed = name, seed
        self.pub = ed_public(seed)
        # signature_list.key_id: hex(SHA-256('maos.key-id.v1' 0x0A 'Ed25519' 0x0A public_key)[:16])
        self.key_id = sha(b"maos.key-id.v1\nEd25519\n" + self.pub)[:16].hex()

    def sign(self, msg: bytes) -> bytes:
        k = (self.seed, msg)
        if k not in _SIGN_CACHE:
            sig = ed_sign(self.seed, msg)
            assert ed_verify(self.pub, msg, sig)
            _SIGN_CACHE[k] = sig
        return _SIGN_CACHE[k]

    def id4(self, origin: str) -> bytes:
        # checkpoint_note.id4: SHA-256(origin 0x0A 0x01 public_key)[:4]
        return sha(origin.encode() + b"\n\x01" + self.pub)[:4]

    def vkey(self, origin: str) -> str:
        # verifier_trust_file.vkey_exact
        return "%s+%s+%s" % (origin, self.id4(origin).hex(), b64(b"\x01" + self.pub))


def _seed(label: str) -> bytes:
    return sha(("maos-golden-evidence-core-v1/seed/" + label).encode())


AUDIT_SEED = _seed("audit-base")  # the Host's audit seed: signs segment manifests (base key)
EVIDENCE_SEED = hkdf_sha256(AUDIT_SEED, b"maos.evidence.v1", 32)  # evidence_subkey.derivation_exact
KEY_E = Key("evidence", EVIDENCE_SEED)  # heads, receipts, bundle index
KEY_M = Key("manifest", AUDIT_SEED)  # segment manifests
KEY_F = Key("second-checkpoint", _seed("second-checkpoint"))  # second head key (threshold 2)
KEY_R = Key("receipt-bounded", _seed("receipt-bounded"))  # receipt key pinned with valid_through_size
KEY_H = Key("head-only", _seed("head-only"))  # checkpoint-only key (retired_key case)
KEY_U = Key("unknown", _seed("unknown"))  # never pinned
KEY_O = Key("other", _seed("other"))  # signs where another key's hint stands (wrong_key)
SMALL_ORDER_PUB = b"\x01" + b"\x00" * 31  # the identity point, order 1


# ---------------------------------------------------------------------------
# 3. typed values, row_v1, commitment, gap leaf (contract leaf_and_tree)
# ---------------------------------------------------------------------------


def NULL():
    return ("null", None)


def INT(n):
    return ("int", n)


def REAL(bits):
    return ("real", bits)


def TEXT(s):
    return ("text", s.encode("utf-8") if isinstance(s, str) else bytes(s))


def BLOB(b):
    return ("blob", bytes(b))


def real_bits(x: float) -> int:
    return struct.unpack(">Q", struct.pack(">d", x))[0]


def enc(v) -> bytes:
    t, x = v
    if t == "null":
        return b"\x00"
    if t == "int":
        return b"\x01" + struct.pack(">q", x)
    if t == "real":
        return b"\x02" + u64(x)
    if t == "text":
        return b"\x03" + u64(len(x)) + x
    if t == "blob":
        return b"\x04" + u64(len(x)) + x
    raise ValueError(t)


@dataclasses.dataclass(frozen=True)
class Row:
    id: int
    frame_id: tuple
    timestamp_ns: tuple
    spirit_pid: tuple
    boot_nonce: tuple
    kind: tuple
    origin: tuple
    from_spirit_id: tuple
    to_spirit_id: tuple
    capability_token: tuple
    intent: tuple
    correlation_id: tuple
    payload: tuple
    salt: bytes


def commitment(r: Row) -> bytes:
    """pc = SHA-256('maos.tlog.payload.v1' 0x00 salt typed(from) typed(to) typed(cap) typed(intent) typed(corr) typed(payload))"""
    assert len(r.salt) == 16
    pre = (
        b"maos.tlog.payload.v1\x00"
        + r.salt
        + enc(r.from_spirit_id)
        + enc(r.to_spirit_id)
        + enc(r.capability_token)
        + enc(r.intent)
        + enc(r.correlation_id)
        + enc(r.payload)
    )
    return sha(pre)


def commitment_preimage(r: Row) -> bytes:
    return (
        b"maos.tlog.payload.v1\x00"
        + r.salt
        + enc(r.from_spirit_id)
        + enc(r.to_spirit_id)
        + enc(r.capability_token)
        + enc(r.intent)
        + enc(r.correlation_id)
        + enc(r.payload)
    )


def row_v1(r: Row, commit: bytes) -> bytes:
    """MAOSROW1 || u64be(id) || typed(frame_id) .. typed(origin) || 32 RAW commitment bytes."""
    return (
        b"MAOSROW1"
        + u64(r.id)
        + enc(r.frame_id)
        + enc(r.timestamp_ns)
        + enc(r.spirit_pid)
        + enc(r.boot_nonce)
        + enc(r.kind)
        + enc(r.origin)
        + commit
    )


def leaf_of(r: Row, commit: bytes = None) -> bytes:
    return sha(b"\x00" + row_v1(r, commitment(r) if commit is None else commit))


def gap_leaf(after_id: int, last_id: int, reason: int, evidence: bytes) -> bytes:
    assert len(evidence) == 32
    data = b"MAOSGAP1" + u64(after_id) + u64(last_id) + bytes([reason]) + evidence
    assert len(data) == 57
    return sha(b"\x00" + data)


# ---------------------------------------------------------------------------
# 4. tree (encodings.tree, RFC 6962 hashing, RFC 9162 proofs)
# ---------------------------------------------------------------------------


def node_hash(left: bytes, right: bytes) -> bytes:
    return sha(b"\x01" + left + right)


def _split(n: int) -> int:
    return 1 << ((n - 1).bit_length() - 1)  # largest power of two smaller than n


def mth(leaves) -> bytes:
    """RFC 6962 MTH over already hashed leaves."""
    n = len(leaves)
    if n == 0:
        return EMPTY_SHA
    if n == 1:
        return leaves[0]
    k = _split(n)
    return node_hash(mth(leaves[:k]), mth(leaves[k:]))


def aligned(a: int, b: int):
    """encodings.tree.aligned_decomposition: [(start, size)] covering [a, b)."""
    out = []
    while a < b:
        s = 1
        while a % (s * 2) == 0 and a + s * 2 <= b:
            s *= 2
        out.append((a, s))
        a += s
    return out


def nodes_for(start: int, leaves):
    """Canonical maximal aligned nodes [(size, hash)] for leaf positions start .. start+len(leaves)."""
    return [(s, mth(leaves[a - start : a - start + s])) for a, s in aligned(start, start + len(leaves))]


def nodes_sha256(nodes) -> bytes:
    return sha(b"".join(u64(s) + h for s, h in nodes))


def gaps_sha256(gaps) -> bytes:
    """gaps: [(leaf_index, after_id, last_id, reason, evidence32)] of reason 1, in leaf order."""
    return sha(b"".join(u64(i) + u64(a) + u64(l) + bytes([r]) + e for i, a, l, r, e in gaps))


def inclusion_path(m: int, leaves):
    n = len(leaves)
    if n == 1:
        return []
    k = _split(n)
    if m < k:
        return inclusion_path(m, leaves[:k]) + [mth(leaves[k:])]
    return inclusion_path(m - k, leaves[k:]) + [mth(leaves[:k])]


def verify_inclusion(index, size, leaf, path, root) -> bool:
    if index >= size:
        return False
    fn, sn, r = index, size - 1, leaf
    for p in path:
        if sn == 0:
            return False
        if fn & 1 or fn == sn:
            r = node_hash(p, r)
            if not fn & 1:
                while not fn & 1 and fn != 0:
                    fn >>= 1
                    sn >>= 1
        else:
            r = node_hash(r, p)
        fn >>= 1
        sn >>= 1
    return sn == 0 and r == root


def _subproof(m, d, b):
    n = len(d)
    if m == n:
        return [] if b else [mth(d)]
    k = _split(n)
    if m <= k:
        return _subproof(m, d[:k], b) + [mth(d[k:])]
    return _subproof(m - k, d[k:], False) + [mth(d[:k])]


def consistency_proof(m: int, leaves):
    """RFC 9162 section 2.1.4.1 between sizes m and len(leaves)."""
    assert 0 < m <= len(leaves)
    return _subproof(m, leaves, True)


def verify_consistency(m, n, first, second, proof) -> bool:
    """RFC 9162 section 2.1.4.2."""
    if m == n:
        return first == second and not proof
    if m == 0 or m > n:
        return False
    path = list(proof)
    if m & (m - 1) == 0:
        path = [first] + path
    if not path:
        return False
    fn, sn = m - 1, n - 1
    while fn & 1:
        fn >>= 1
        sn >>= 1
    fr = sr = path[0]
    for c in path[1:]:
        if sn == 0:
            return False
        if fn & 1 or fn == sn:
            fr, sr = node_hash(c, fr), node_hash(c, sr)
            if not fn & 1:
                while not fn & 1 and fn != 0:
                    fn >>= 1
                    sn >>= 1
        else:
            sr = node_hash(sr, c)
        fn >>= 1
        sn >>= 1
    return fr == first and sr == second and sn == 0


# ---------------------------------------------------------------------------
# 5. checkpoint note (checkpoint_note) and trust file (verifier_trust_file)
# ---------------------------------------------------------------------------

LOG_ID = bytes.fromhex("00112233445566778899aabbccddeeff")  # the contract's example log_id
ORIGIN = "maos/tlog/v1/" + LOG_ID.hex()
OTHER_LOG_ID = bytes.fromhex("ffeeddccbbaa99887766554433221100")
OTHER_ORIGIN = "maos/tlog/v1/" + OTHER_LOG_ID.hex()


def note_text(origin: str, size: int, root: bytes) -> bytes:
    return ("%s\n%d\n%s\n" % (origin, size, b64(root))).encode("ascii")


def note_bytes(origin: str, size: int, root: bytes, lines) -> bytes:
    """lines: [(pub32, id4, sig64)]; signature lines in ascending order of the public key bytes."""
    out = note_text(origin, size, root) + b"\n"
    for pub, i4, sig in sorted(lines, key=lambda t: t[0]):
        out += b"\xe2\x80\x94 " + origin.encode() + b" " + b64(i4 + sig).encode("ascii") + b"\n"
    return out


def signed_note(origin: str, size: int, root: bytes, signers) -> bytes:
    text = note_text(origin, size, root)
    return note_bytes(origin, size, root, [(k.pub, k.id4(origin), k.sign(text)) for k in signers])


@dataclasses.dataclass
class TK:
    """One key entry of a trust file."""

    key: Key
    use: list
    valid_through_size: int = None
    retired: bool = None
    vkey: str = None
    extra: dict = None
    pub_override: bytes = None


def trust_doc(origin, keys, accept=("Ed25519",), required=1, drop=(), extra_top=None):
    items = []
    for t in keys:
        if t.pub_override is not None:  # a key that is not one of ours (small order)
            vkey = "%s+%s+%s" % (
                origin,
                sha(origin.encode() + b"\n\x01" + t.pub_override)[:4].hex(),
                b64(b"\x01" + t.pub_override),
            )
        else:
            vkey = t.key.vkey(origin)
        d = {"vkey": t.vkey or vkey, "use": list(t.use)}
        if t.valid_through_size is not None:
            d["valid_through_size"] = t.valid_through_size
        if t.retired is not None:
            d["retired"] = t.retired
        if t.extra:
            d.update(t.extra)
        items.append(d)
    doc = {
        "schema": "maos.verifier-trust.v1",
        "origin": origin,
        "keys": items,
        "accept_algorithms": list(accept),
        "required_signatures": required,
    }
    if extra_top:
        doc.update(extra_top)
    for k in drop:
        del doc[k]
    return doc


def std_keys():
    return [TK(KEY_E, ["checkpoint", "receipt"]), TK(KEY_M, ["manifest"])]


TRUST_FILES = {}  # name -> bytes, written to inputs/trust/<name>.json


def use_trust(name: str, doc: dict) -> str:
    data = pretty(doc)
    assert TRUST_FILES.get(name, data) == data, name
    TRUST_FILES[name] = data
    return "inputs/trust/%s.json" % name


T_STD = use_trust("standard", trust_doc(ORIGIN, std_keys()))

# ---------------------------------------------------------------------------
# 6. receipts (receipts) and manifests (signature_list.segment_manifest)
# ---------------------------------------------------------------------------


class Rcpt:
    def __init__(self, typ, fields, key, sort):
        self.type, self.fields, self.key, self.sort = typ, list(fields), key, sort
        self.body = "maos.receipt.%s.v1\n" % typ + "".join("%s=%s\n" % (k, v) for k, v in self.fields)
        self.sig = key.sign(self.body.encode("utf-8"))

    def line(self):
        return {"type": self.type, "body": self.body, "key_id": self.key.key_id, "signature": self.sig.hex()}

    def flipped(self):
        bad = bytearray(self.sig)
        bad[10] ^= 0x01
        self.sig = bytes(bad)
        return self


_RANK = {"backfill": 0, "resume": 1, "expiry": 2, "scrub": 3}  # receipts.file_form order


def rcpt_backfill(count, gaps, signed_at, key=None):
    return Rcpt(
        "backfill",
        [
            ("log_id", LOG_ID.hex()),
            ("leaf_count_at_backfill", count),
            ("gaps_sha256", gaps_sha256(gaps).hex()),
            ("signed_at_size", signed_at),
        ],
        key or KEY_E,
        (0,),
    )


def rcpt_scrub(row: Row, seq, pc_hex, repl: bytes, prev_hex, signed_at, key=None, log_id=None):
    return Rcpt(
        "scrub",
        [
            ("log_id", (log_id or LOG_ID).hex()),
            ("insertion_id", row.id),
            ("frame_id", row.frame_id[1].hex()),
            ("scrub_seq", seq),
            ("pc", pc_hex or "none"),
            ("replacement_sha256", sha(repl).hex()),
            ("prev_replacement_sha256", prev_hex or "none"),
            ("signed_at_size", signed_at),
        ],
        key or KEY_E,
        (row.id, seq),
    )


def rcpt_expiry(seq, after_id, first_id, last_id, count, leaf_index, manifest_sha, nodes, keep_days, now_ns, signed_at, key=None):
    rc = Rcpt(
        "expiry",
        [
            ("log_id", LOG_ID.hex()),
            ("seq", seq),
            ("after_id", after_id),
            ("first_id", first_id),
            ("last_id", last_id),
            ("row_count", count),
            ("leaf_index", leaf_index),
            ("leaf_count", count),
            ("manifest_sha256", manifest_sha.hex()),
            ("nodes_sha256", nodes_sha256(nodes).hex()),
            ("keep_days", keep_days),
            ("now_ns", now_ns),
            ("signed_at_size", signed_at),
        ],
        key or KEY_E,
        (seq,),
    )
    rc.at = now_ns  # the expiry is the latest event this receipt stands for
    return rc


def rcpt_resume(resumed_size, resumed_root, abandoned_size, abandoned_root, signed_at, key=None, order=0):
    return Rcpt(
        "resume",
        [
            ("log_id", LOG_ID.hex()),
            ("resumed_size", resumed_size),
            ("resumed_root", resumed_root.hex()),
            ("abandoned_size", "unknown" if abandoned_size is None else abandoned_size),
            ("abandoned_root", "unknown" if abandoned_root is None else abandoned_root.hex()),
            ("signed_at_size", signed_at),
        ],
        key or KEY_E,
        (order,),
    )


MANIFEST_KNOWN = (
    "after_rowid", "content_digest", "file", "file_sha256", "first_rowid", "host", "last_rowid", "max_timestamp_ns",
    "merkle_root", "min_timestamp_ns", "prev_manifest_sha256", "region", "row_count", "schema_version",
    "scrubbed_frame_ids", "seq", "supersedes",
)  # signature_list.segment_manifest.projection.preimage_key_order


def manifest_preimage(m: dict) -> bytes:
    """projection: known fields only, absent/null optional strings and empty lists omitted, keys ascending, no trailing LF."""
    keep = {k: m[k] for k in MANIFEST_KNOWN if k in m}
    for k in ("prev_manifest_sha256", "region", "host"):
        if keep.get(k) is None:
            keep.pop(k, None)
    for k in ("supersedes", "scrubbed_frame_ids"):
        if k in keep and not isinstance(keep[k], list):
            raise ValueError("not a v1 manifest: %s is not a list" % k)
        if not keep.get(k):
            keep.pop(k, None)
    return ("{" + ",".join(jstr(k) + ":" + canon(keep[k]) for k in sorted(keep)) + "}").encode("utf-8")


def make_manifest(seq, after, first, last, count, min_ts, max_ts, prev_sha=None, strip=False, unknown=False, sigmode="both"):
    """A v1 segment manifest as maos-audit writes it (pretty JSON, no trailing LF), dual-written
    with signature_block and the new signatures list; signed with the base key."""
    m = {
        "schema_version": "maos.audit-segment.v1",
        "seq": seq,
        "file": "%010d.sqlite" % seq,
        "after_rowid": after,
        "first_rowid": first,
        "last_rowid": last,
        "row_count": count,
        "min_timestamp_ns": min_ts,
        "max_timestamp_ns": max_ts,
        "file_sha256": sha(b"golden segment file %d" % seq).hex(),
        "content_digest": sha(b"golden content digest %d" % seq).hex(),
        "merkle_root": sha(b"golden frame-id merkle root %d" % seq).hex(),
    }
    if prev_sha:
        m["prev_manifest_sha256"] = prev_sha
    m["host"] = "golden-host"
    digest = sha(manifest_preimage(m))  # Ed25519 signs the 32 raw digest bytes
    sig = KEY_M.sign(digest)
    mode = "none" if strip else sigmode
    block = {"algorithm": "Ed25519", "attester_pubkey": KEY_M.pub.hex(), "signature": sig.hex()}
    good = [{"algorithm": "Ed25519", "key_id": KEY_M.key_id, "signature": sig.hex()}]
    bad = bytearray(sig)
    bad[10] ^= 1
    if mode in ("both", "block_only", "empty_list_block", "bad_list_block"):
        m["signature_block"] = block
    if mode in ("both", "list_only"):
        m["signatures"] = good
    elif mode == "empty_list_block":
        m["signatures"] = []
    elif mode == "bad_list_block":
        m["signatures"] = [{"algorithm": "Ed25519", "key_id": KEY_M.key_id, "signature": bytes(bad).hex()}]
    if unknown:
        m["x_unknown_field"] = {"note": "dropped by the struct-driven canonicalisation", "n": 1}
    return json.dumps(m, indent=2, ensure_ascii=False).encode("utf-8")


# ---------------------------------------------------------------------------
# 7. rows used by the cases
# ---------------------------------------------------------------------------

T0 = 1_700_000_000_000_000_000
CV_BODY = bytes.fromhex("7b227265646163746564223a747275657d")  # {"redacted":true}: the contract check vector's own 17-byte body
SCRUB_REASON = "forget"


def tombstone(kind: int, reason: str = SCRUB_REASON) -> bytes:
    """The full-body replacement the Host writes (transparency_log.rs:2087-2095): serde_json of
    {"redacted":true,"reason":..,"original_kind":..} with object keys in ascending order."""
    k = '"Distillate"' if kind == 11 else str(kind)
    return ('{"original_kind":%s,"reason":%s,"redacted":true}' % (k, jstr(reason))).encode("utf-8")


def tomb(r: "Row") -> bytes:
    return tombstone(r.kind[1])


# kind 28 (GovernanceEvent): the ABI-extension row exactly as maos-bin admission.rs:203-219 writes it: GovernanceEventPayload
# {recorded_at_ns, effective_at_ns, event: AbiExtension(AbiExtensionProposal)} in struct order, intent governance:abi-extension,
# spirit_pid 0, kernel origin, empty endpoints, no token, no correlation (maos-domain governance.rs:29-43, 255-270).
def gov_body(recorded_ns: int, summary: str = "alpha", covered=("GovernanceEvent kind",)) -> bytes:
    event = '{"governance_type":"AbiExtension","proposal_id":"9.3b-fr62-kernel-repin","summary":%s,"adr_ref":"ADR-045","status":"proposed","covered_changes":%s}' % (jstr(summary), canon(list(covered)))
    return ('{"recorded_at_ns":%d,"effective_at_ns":%d,"event":%s}' % (recorded_ns, recorded_ns + 86_400_000_000_000, event)).encode("utf-8")


def _sorted_canon(v) -> str:
    if isinstance(v, dict):
        return "{" + ",".join(jstr(k) + ":" + _sorted_canon(v[k]) for k in sorted(v)) + "}"
    if isinstance(v, list):
        return "[" + ",".join(_sorted_canon(x) for x in v) + "]"
    return canon(v)


def gov_redact(body: bytes, who, reason: str = SCRUB_REASON) -> bytes:
    """What the Host leaves of a kind 28 body after a dimensional scrub (transparency_log.rs:2737-2820, 2802-2820): the value
    walk replaces every string that names a principal with [REDACTED] except the held fields (governance_type, and status of an
    AbiExtension), then adds redacted and redaction_reason; serde_json::Value writes keys in ascending order."""
    v = json.loads(body.decode("utf-8"))

    def walk(x):
        if isinstance(x, dict):
            return {k: walk(y) for k, y in x.items()}
        if isinstance(x, list):
            return [walk(y) for y in x]
        if isinstance(x, str) and x in who:
            return "[REDACTED]"
        return x

    held = {k: v["event"][k] for k in ("governance_type", "status")}
    out = walk(v)
    out["event"].update(held)
    out["redacted"] = True
    out["redaction_reason"] = reason
    return _sorted_canon(out).encode("utf-8")


def cost_body(ts: int, pid: int, v: int = 1, principal: str = "gamma") -> bytes:
    """The inference-cost record of maos-kernel-core inference/mod.rs:451-476 (CostFrameBody, struct order, schema_version 2)."""
    return (
        '{"schema_version":2,"timestamp_ns":%d,"spirit_pid":%d,"provider":"local","model":"m-1","principal":{"kind":"Resolved","principal_id":%s},'
        '"attribution_source":"write_target_proxy","attribution_confidence":"exact","dimensions":{"tokens_in":%d,"tokens_out":%d}}'
        % (ts, pid, jstr(principal), 100 + v, 40 + v)
    ).encode("utf-8")


def std_row(i: int, v: int = 1, at: int = None, **over) -> Row:
    """A log row as the Host writes it: FrameKind numbers, a capability token that is NULL or a 32-byte BLOB,
    JSON bodies, empty strings, NULLs, UTF-8 text; frame ids are ULID-shaped (48-bit millisecond time, 80 bits)."""
    p = i % 8
    ts = T0 + i * 250_000_000 + (i * 7919) % 1000 if at is None else at
    frame = (ts // 1_000_000).to_bytes(6, "big") + sha(("maos-golden/frame/%d/%d" % (v, i)).encode())[:10]
    salt = sha(("maos-golden/salt/%d/%d" % (v, i)).encode())[:16]
    origin, cap, corr = 1, NULL(), NULL()
    token = BLOB(sha(b"capability token/%d/%d" % (v, i)))
    if p == 0:  # TaskAssign
        kind, frm, to, intent = 0, "alpha", "beta", "task.assign"
        corr = TEXT("corr-%04d" % i)
        payload = b'{"task":"summarise","n":%d,"v":%d}' % (i, v)
    elif p == 1:  # CapabilityInvocation, written by the kernel
        kind, origin, frm, to, intent = 7, 3, "beta", "", "capability.invoke"
        cap = token
        payload = b'{"op":"file.read","path":"notes/today.md","ok":true,"v":%d}' % v
    elif p == 2:  # TaskComplete
        kind, frm, to, intent = 1, "gamma", "alpha", "task.complete"
        corr = TEXT("task-%d" % i)
        payload = ('{"result":"naïve – 完了 ✓","v":%d}' % v).encode("utf-8")
    elif p == 3:  # SpiritAdmitted
        kind, origin, frm, to, intent = 19, 3, "", "", "lifecycle.load"
        corr = TEXT("")
        payload = b'{"spirit":"hello-spirit","admitted":true,"v":%d}' % v
    elif p == 4:  # TaskAssign with UTF-8 names
        kind, frm, to, intent = 0, "δelta", "alpha", "task.assign"
        corr = TEXT("corr-%04d" % i)
        payload = ('{"task":"review","who":"ünï","v":%d}' % v).encode("utf-8")
    elif p == 5:  # InferenceCall
        kind, frm, to, intent = 9, "alpha", "gamma", "inference.call"
        cap = token
        payload = b'{"provider":"local","tokens":%d,"v":%d}' % (100 + i, v)
    elif p == 6:  # TaskComplete
        kind, frm, to, intent = 1, "beta", "alpha", "task.complete"
        corr = TEXT("task-%d" % i)
        payload = b'{"result":"done","n":%d,"v":%d}' % (i, v)
    else:  # CostAttribution, written by the kernel after an inference call
        kind, origin, frm, to, intent = 29, 3, "", "", "cost:inference-attribution"
        payload = cost_body(ts, 4100 + i % 3, v)
    r = Row(
        id=i,
        frame_id=BLOB(frame),
        timestamp_ns=INT(ts),
        spirit_pid=INT(4100 + i % 3),
        boot_nonce=INT(42 if i < 500 else 43),
        kind=INT(kind),
        origin=INT(origin),
        from_spirit_id=TEXT(frm),
        to_spirit_id=TEXT(to),
        capability_token=cap,
        intent=TEXT(intent),
        correlation_id=corr,
        payload=BLOB(payload),
        salt=salt,
    )
    return dataclasses.replace(r, **over) if over else r


def gov_row(i: int, v: int = 1, covered=("GovernanceEvent kind",)) -> Row:
    """A kind 28 ABI-extension row; a dimensional scrub keeps its five committed columns."""
    r = std_row(i, v)
    return dataclasses.replace(
        r,
        spirit_pid=INT(0),
        kind=INT(28),
        origin=INT(3),
        from_spirit_id=TEXT(""),
        to_spirit_id=TEXT(""),
        capability_token=NULL(),
        intent=TEXT("governance:abi-extension"),
        correlation_id=NULL(),
        payload=BLOB(gov_body(r.timestamp_ns[1], "alpha", covered)),
    )


def marker_row(i: int, scrubbed: Row) -> Row:
    """The row a live scrub appends (transparency_log.rs:1338-1355, 2117-2141): TaskComplete, kernel origin,
    spirit_pid 0, intent frame.redacted, body {"original_kind":..,"redacted_frame_id":..}; informational, never evidence."""
    body = ('{"original_kind":%d,"redacted_frame_id":"%s"}' % (scrubbed.kind[1], scrubbed.frame_id[1].hex())).encode()
    return std_row(
        i,
        spirit_pid=INT(0),
        kind=INT(1),
        origin=INT(3),
        from_spirit_id=TEXT(""),
        to_spirit_id=TEXT(""),
        capability_token=NULL(),
        intent=TEXT("frame.redacted"),
        correlation_id=NULL(),
        payload=BLOB(body),
    )


def scrubbed_as_left(r: Row, body: bytes = None) -> Row:
    """scrub.rewrites.full_body: what a full-body scrub leaves in the five committed columns."""
    return dataclasses.replace(
        r,
        from_spirit_id=TEXT(""),
        to_spirit_id=TEXT(""),
        capability_token=NULL(),
        intent=TEXT("frame.scrubbed"),
        correlation_id=NULL(),
        payload=BLOB(tomb(r) if body is None else body),
    )


def check_row() -> Row:
    """leaf_and_tree.check_vector.inputs."""
    return Row(
        id=101,
        frame_id=BLOB(bytes(range(16))),
        timestamp_ns=INT(1700000000000000000),
        spirit_pid=INT(7),
        boot_nonce=INT(42),
        kind=INT(3),
        origin=INT(1),
        from_spirit_id=TEXT("alpha"),
        to_spirit_id=TEXT(""),
        capability_token=NULL(),
        intent=TEXT("delegate"),
        correlation_id=NULL(),
        payload=BLOB(bytes.fromhex("7b226b223a317d")),
        salt=bytes.fromhex("a0a1a2a3a4a5a6a7a8a9aaabacadaeaf"),
    )


# ---------------------------------------------------------------------------
# 8. records (evidence_bundle.rows_jsonl) and items (one item = one or more leaf positions)
# ---------------------------------------------------------------------------


def jv(v):
    """encodings.typed_json."""
    t, x = v
    if t == "null":
        return None
    if t == "int":
        return x
    if t == "real":
        return {"real_bits": "%016x" % x}
    if t == "text":
        try:
            return x.decode("utf-8")
        except UnicodeDecodeError:
            return {"text_hex": x.hex()}
    return {"hex": x.hex()}


def jp(v):
    """payload: a JSON string is base64 of a BLOB, TEXT is always {text_hex}."""
    t, x = v
    if t == "blob":
        return b64(x)
    if t == "text":
        return {"text_hex": x.hex()}
    return jv(v)


def _clear(index, r: Row):
    return [
        ("t", "row"),
        ("index", index),
        ("id", r.id),
        ("frame_id", jv(r.frame_id)),
        ("timestamp_ns", jv(r.timestamp_ns)),
        ("spirit_pid", jv(r.spirit_pid)),
        ("boot_nonce", jv(r.boot_nonce)),
        ("kind", jv(r.kind)),
        ("origin", jv(r.origin)),
    ]


def salt_record(index, r: Row, leaf: bytes):
    return dict(
        _clear(index, r)
        + [
            ("from_spirit_id", jv(r.from_spirit_id)),
            ("to_spirit_id", jv(r.to_spirit_id)),
            ("capability_token", jv(r.capability_token)),
            ("intent", jv(r.intent)),
            ("correlation_id", jv(r.correlation_id)),
            ("payload", jp(r.payload)),
            ("leaf", leaf.hex()),
            ("salt", r.salt.hex()),
        ]
    )


def pc_record(index, r: Row, payload, leaf: bytes, pc: bytes):
    return dict(_clear(index, r) + [("payload", jp(payload)), ("leaf", leaf.hex()), ("pc", pc.hex())])


class Item:
    """leaves: the leaf hashes this item occupies; make(index) -> the rows.jsonl record."""

    def __init__(self, leaves, make, row=None, kind="row", gap=None):
        self.leaves, self.make, self.row, self.kind, self.gap = list(leaves), make, row, kind, gap
        self.ts = 0  # the latest row time (ns) this item stands for; 0 when it has none


def row_item(row: Row, shape="salt", payload=None, ship: Row = None, leaf=None, commit: bytes = None) -> Item:
    """row: the values the leaf commits to.  shape 'pc' ships the pc record with `payload` (the
    replacement body).  ship: a different row to ship (clear fields / values) than the committed one.
    leaf / commit override the honest leaf and commitment."""
    c = commitment(row) if commit is None else commit
    lf = leaf_of(row, c) if leaf is None else leaf
    sh = ship or row
    if shape == "salt":
        it = Item([lf], lambda i: salt_record(i, sh, lf), row)
    else:
        it = Item([lf], lambda i: pc_record(i, sh, payload, lf, c), row)
    if row.timestamp_ns[0] == "int":
        it.ts = row.timestamp_ns[1]
    return it


def gap_item(after_id, last_id, reason, evidence: bytes) -> Item:
    lf = gap_leaf(after_id, last_id, reason, evidence)
    rec = lambda i: {
        "t": "gap",
        "index": i,
        "after_id": after_id,
        "last_id": last_id,
        "reason": reason,
        "evidence": evidence.hex(),
    }
    return Item([lf], rec, kind="gap", gap=(after_id, last_id, reason, evidence))


def range_item(leaves, first_id, last_id, nodes_override=None, ts=0) -> Item:
    def rec(i):
        nodes = nodes_override if nodes_override is not None else nodes_for(i, leaves)
        return {
            "t": "range",
            "index": i,
            "count": len(leaves),
            "first_id": first_id,
            "last_id": last_id,
            "nodes": [{"size": s, "hash": h.hex()} for s, h in nodes],
        }

    it = Item(leaves, rec, kind="range")
    it.ts = ts
    return it


# ---------------------------------------------------------------------------
# 9. bundles (evidence_bundle) and containers
# ---------------------------------------------------------------------------

ENVELOPE = ("evidence.json", "evidence.json.sig")
def rfc3339(ns: int) -> str:
    t = datetime.datetime(1970, 1, 1) + datetime.timedelta(seconds=ns // 1_000_000_000)
    return t.strftime("%Y-%m-%dT%H:%M:%SZ")


class Bundle:
    """A bundle under construction.  build() renders every member, then seals the index.

    Hooks let a case change exactly one thing and still get everything else valid again:
    hooks_records (list of record dicts), hooks_note (signature lines), hooks_members (bytes of
    members before the index is made), hooks_index (the index dict), hooks_final (all files)."""

    def __init__(self, items, backfill_count=0, head_size=None, signers=None, backfill="auto"):
        self.items = list(items)
        self.head_size = head_size
        self.signers = signers or [KEY_E]
        self.receipts = []
        self.extra = {}
        self.unreceipted = None
        self.backfill_count = backfill_count
        self.backfill = backfill
        self.backfill_key = KEY_E
        self.backfill_signed_at = None
        self.backfill_gaps = None  # None = every reason-1 gap of the items
        self.index_key = KEY_E
        self.note_origin = ORIGIN
        self.root_override = None
        self.hooks_records, self.hooks_note, self.hooks_members = [], [], []
        self.hooks_index, self.hooks_final = [], []
        self.drop = set()
        self.skip_inventory = set()
        self.no_witness = set()
        self.leaves = []
        self.event_times = []  # times of events in the history whose evidence a case omits (an expiry whose receipt is not shipped)
        self.head_ns = T0
        self.export_ns = T0
        self.size = 0
        self.root = EMPTY_SHA
        self.files = {}

    def add(self, *receipts):
        self.receipts.extend(receipts)
        return self

    def build(self):
        records, leaves, gaps = [], [], []
        for it in self.items:
            index = len(leaves)
            rec = it.make(index)
            if rec is not None:  # a hidden item occupies leaf positions but ships no record
                records.append(rec)
            if it.kind == "gap" and it.gap[2] == 1:
                gaps.append((index, it.gap[0], it.gap[1], it.gap[2], it.gap[3]))
            leaves.extend(it.leaves)
        self.leaves = leaves
        self.size = len(leaves) if self.head_size is None else self.head_size
        # one time line from the history of the case, before any omission: the head is signed a minute after the latest
        # row, expiry (shipped or not) it covers; rows at or above the head size were appended after it and before the export
        covered, tail, pos = [], [], 0
        for it in self.items:
            (covered if pos < self.size else tail).append(it.ts)
            pos += len(it.leaves)
        times = covered + list(self.event_times) + [getattr(r, "at", 0) for r in self.receipts]
        self.head_ns = (max(times) if max(times, default=0) else T0) + 60_000_000_000
        self.export_ns = max([self.head_ns] + tail) + 1_000_000_000
        self.root = self.root_override or mth(leaves[: self.size])
        for h in self.hooks_records:
            h(records)
        receipts = list(self.receipts)
        if self.backfill == "auto":
            g = gaps if self.backfill_gaps is None else self.backfill_gaps
            signed = self.backfill_count if self.backfill_signed_at is None else self.backfill_signed_at
            receipts.append(rcpt_backfill(self.backfill_count, g, signed, self.backfill_key))
        receipts.sort(key=lambda r: (_RANK[r.type], r.sort))
        members = {}
        text = note_text(self.note_origin, self.size, self.root)
        lines = [(k.pub, k.id4(self.note_origin), k.sign(text)) for k in self.signers]
        for h in self.hooks_note:
            h(lines, text)
        members["checkpoint.note"] = note_bytes(self.note_origin, self.size, self.root, lines)
        members["rows.jsonl"] = jsonl(records)
        members["receipts.jsonl"] = jsonl([r.line() for r in receipts])
        if self.unreceipted is not None:
            members["unreceipted.jsonl"] = jsonl([{"id": i} for i in self.unreceipted])
        members.update(self.extra)
        for h in self.hooks_members:
            h(members)
        for name in self.drop:
            members.pop(name, None)
        self.files = seal(members, self)
        for h in self.hooks_final:
            h(self.files)
        return self.files


def seal(members, b: Bundle):
    inv = [
        {"path": p, "sha256": sha(d).hex(), "bytes": len(d)}
        for p, d in sorted(members.items(), key=lambda t: t[0].encode())
        if p not in b.skip_inventory
    ]
    witness = [
        {"note": n, "status": "not externally witnessed"}
        for n in ("checkpoint.note", "earlier.note")
        if n in members and n not in b.no_witness
    ]
    idx = {
        "schema": "maos.evidence-bundle.v1",
        "origin": ORIGIN,
        "head_size": b.size,
        "head_root": b.root.hex(),
        "head_signed_at_ns": b.head_ns,
        "files": inv,
        "checkpoint_required": True,
        "witness": witness,
        "backfill": {"leaf_count_at_backfill": b.backfill_count},
        "created_at": rfc3339(b.export_ns),
        "producer_version": "golden-fixture-generator-1",
    }
    for h in b.hooks_index:
        h(idx)
    ev = jline(idx)
    sig = b.index_key.sign(b"maos.evidence-index.v1\n" + sha(ev))
    out = dict(members)
    out["evidence.json"] = ev
    out["evidence.json.sig"] = jline({"key_id": b.index_key.key_id, "signature": sig.hex()})
    return out


def tar_bytes(members, typeflags=None, links=None, trailing=b"") -> bytes:
    """A ustar archive written by hand: members is an ordered list of (name, data)."""
    out = b""
    for name, data in members:
        flag = (typeflags or {}).get(name, b"0")
        link = (links or {}).get(name, "")
        hdr = bytearray(512)
        hdr[0 : len(name.encode())] = name.encode()
        hdr[100:108] = b"0000644\x00"
        hdr[108:116] = b"0000000\x00"
        hdr[116:124] = b"0000000\x00"
        hdr[124:136] = b"%011o\x00" % (0 if flag == b"2" else len(data))
        hdr[136:148] = b"00000000000\x00"
        hdr[148:156] = b"        "
        hdr[156:157] = flag
        hdr[157 : 157 + len(link.encode())] = link.encode()
        hdr[257:263] = b"ustar\x00"
        hdr[263:265] = b"00"
        hdr[148:156] = b"%06o\x00 " % sum(hdr)
        out += bytes(hdr)
        if flag != b"2":
            out += data + b"\x00" * (-len(data) % 512)
    return out + b"\x00" * 1024 + trailing


def gzip_member(data: bytes) -> bytes:
    """A gzip member made of stored deflate blocks: deterministic on every zlib."""
    out = b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x00\x03"
    chunks = [data[i : i + 65535] for i in range(0, len(data), 65535)] or [b""]
    for n, c in enumerate(chunks):
        out += bytes([1 if n == len(chunks) - 1 else 0]) + struct.pack("<HH", len(c), len(c) ^ 0xFFFF) + c
    return out + struct.pack("<II", zlib.crc32(data) & 0xFFFFFFFF, len(data) & 0xFFFFFFFF)


# ---------------------------------------------------------------------------
# 10. layouts with expired ranges (receipts.expiry, manifests)
# ---------------------------------------------------------------------------

KEEP_DAYS = 365


class Layout:
    def __init__(self):
        self.items, self.manifests, self.receipts, self.ranges, self.times = [], {}, [], [], []

    def apply(self, b: Bundle):
        b.items = list(self.items)
        b.event_times.extend(self.times)
        b.receipts.extend(self.receipts)
        b.extra.update(self.manifests)
        return b


def layout(spec, v=1, opts=None) -> Layout:
    """spec: ("rows", ids) | ("range", ids) | ("items", [Item]).  A range becomes one range record,
    one signed manifest and one expiry receipt; the full leaves are generated here and dropped.
    opts[seq]: row_count, strip, unknown, nodes, manifest (False = ship none), receipt (False), edit (manifest bytes -> bytes)."""
    opts = opts or {}
    lay, pos, seq, prev = Layout(), 0, 0, None
    for kind, arg in spec:
        if kind == "rows":
            for i in arg:
                lay.items.append(row_item(std_row(i, v)))
                pos += 1
        elif kind == "items":
            for it in arg:
                lay.items.append(it)
                pos += len(it.leaves)
        else:
            seq += 1
            o = opts.get(seq, {})
            ids = list(arg)
            rows = [std_row(i, v) for i in ids]
            leaves = [leaf_of(r) for r in rows]
            nodes = o.get("nodes") or nodes_for(pos, leaves)
            ts = [r.timestamp_ns[1] for r in rows]
            lay.items.append(range_item(leaves, ids[0], ids[-1], o.get("nodes"), ts=max(ts)))
            man = make_manifest(
                seq, ids[0] - 1, ids[0], ids[-1], o.get("row_count", len(ids)), min(ts), max(ts),
                prev, strip=o.get("strip", False), unknown=o.get("unknown", False), sigmode=o.get("sigmode", "both"),
            )
            if "edit" in o:  # a change to the manifest file; the receipt below is made over the changed bytes
                man = o["edit"](man)
            prev = sha(man).hex()
            if o.get("manifest", True):
                lay.manifests["manifests/%010d.manifest.json" % seq] = man
            rc = rcpt_expiry(
                seq, ids[0] - 1, ids[0], ids[-1], len(ids), pos, sha(man), o.get("receipt_nodes") or nodes, KEEP_DAYS,
                max(ts) + (KEEP_DAYS + 30) * 86400 * 10**9, pos + len(ids),
            )
            lay.times.append(rc.at)  # the expiry happened whether or not its receipt is shipped
            if o.get("receipt", True):
                lay.receipts.append(rc)
            lay.ranges.append({"seq": seq, "pos": pos, "ids": ids, "nodes": nodes, "manifest": man, "receipt": rc})
            pos += len(ids)
    return lay


# ---------------------------------------------------------------------------
# 11. expected verdicts (verifier.json_verdict) and the case registry
# ---------------------------------------------------------------------------


def C(**kw):
    d = {"verified": 0, "scrubbed": 0, "failed": 0, "expired": 0, "gap": 0, "unaccounted": 0, "tail": 0}
    d.update(kw)
    return d


def S(**kw):
    d = {"original": 0, "held_at_backfill": 0, "replaced": 0, "erased": 0}
    d.update(kw)
    return d


def X(code, classes=(), counts=None, states=None, resumed=()):
    return {"exit": code, "classes": sorted(classes), "counts": counts, "payload_states": states, "resumed": list(resumed)}


def X2(cls):
    """exit 2: no verdict, nothing counted."""
    return X(2, [cls])


VECTOR_SET = X(0)  # contract verifier.json_verdict.vector_set_sentinel: no verifier run; the values are in the vectors file


class Case:
    def __init__(self, what, expected, bundle=None, trust=T_STD, args=(), form="dir", files=None, inputs=None):
        self.what, self.expected, self.bundle, self.trust = what, expected, bundle, trust
        self.args, self.form, self.files, self.inputs = list(args), form, files or {}, inputs


REGISTRY = []  # (id, group, fn)


def case(group, cid):
    def deco(fn):
        REGISTRY.append((cid, group, fn))
        return fn

    return deco


def cdir(cid):
    return "inputs/cases/%s" % cid


def plain(n=8, v=1, **kw) -> Bundle:
    return Bundle([row_item(std_row(i, v)) for i in range(1, n + 1)], **kw)


# ---------------------------------------------------------------------------
# 12. cases
# ---------------------------------------------------------------------------

PLAIN = "envelope_files_not_in_inventory"  # the plain passing bundle most cases derive from
PLAIN_X = X(0, counts=C(verified=8), states=S(original=8))


def scrub_base(v=1):
    """scrub_with_receipt: ids 1-8, id 4 scrubbed (pc record + receipt), id 5 is the marker row."""
    r4 = std_row(4, v)
    items = []
    for i in range(1, 9):
        if i == 4:
            items.append(row_item(r4, "pc", BLOB(tomb(r4))))
        elif i == 5:
            items.append(row_item(marker_row(5, r4)))
        else:
            items.append(row_item(std_row(i, v)))
    b = Bundle(items)
    rc = rcpt_scrub(r4, 1, commitment(r4).hex(), tomb(r4), None, 4)
    return b, r4, rc


SCRUB_X = X(0, counts=C(verified=7, scrubbed=1), states=S(original=7, erased=1))


def edit_line(members, name, n, fn):
    lines = members[name].split(b"\n")
    lines[n] = fn(lines[n])
    members[name] = b"\n".join(lines)


# ---- group pass -----------------------------------------------------------


@case("pass", "pass_with_scrub_and_rotation_exit_0")
def _(cid):
    r10 = std_row(10)
    it10 = row_item(r10, "pc", BLOB(tomb(r10)))
    rc = rcpt_scrub(r10, 1, commitment(r10).hex(), tomb(r10), None, 10)
    exotic = [
        row_item(std_row(9, payload=TEXT(b'{"k":9}'))),  # payload stored as TEXT
        it10,
        row_item(std_row(11, intent=TEXT(b"task.compl\xe9te"))),  # TEXT that is not UTF-8
        row_item(std_row(12, correlation_id=REAL(real_bits(2.5)))),  # REAL
        row_item(marker_row(13, r10)),
    ]
    lay = layout([("rows", [1]), ("range", range(2, 9)), ("items", exotic)])
    b = lay.apply(Bundle([])).add(rc)
    return Case(
        "Fresh Host (leaf_count_at_backfill 0). The everything-at-once log. Leaves: row id 1; ids 2-8 expired as one range (7 leaves: nodes of size 1, 2, 4) with signed manifest and expiry receipt; "
        "id 9 with a TEXT payload ({text_hex}); id 10 scrubbed (pc record + scrub receipt, signed_at_size 10); id 11 with a non-UTF-8 TEXT intent ({text_hex}); id 12 with a REAL correlation_id ({real_bits}); "
        "id 13 is the scrub marker row. Head size 13. Exit 0.",
        X(0, counts=C(verified=5, scrubbed=1, expired=7), states=S(original=5, erased=1)),
        b,
    )


@case("pass", "pass_after_backfill_no_gaps_exit_3")
def _(cid):
    b = plain(8, backfill_count=3)
    return Case(
        "Derives from %s: the backfill receipt says leaf_count_at_backfill 3 (no gaps), so leaf indexes 0-2 are held_at_backfill. Exit 3." % PLAIN,
        X(3, counts=C(verified=8), states=S(original=5, held_at_backfill=3)),
        b,
    )


@case("pass", "pass_with_pre_tree_gap_exit_3")
def _(cid):
    ev = sha(b"registry manifest of the ids 1-4 segment")
    items = [gap_item(0, 4, 1, ev)] + [row_item(std_row(i)) for i in range(5, 11)]
    b = Bundle(items, backfill_count=4)
    return Case(
        "Leaf 0 is a reason-1 gap (ids 1-4 expired before the tree, evidence = manifest_sha256 of the registry row) listed in the backfill receipt "
        "(leaf_count_at_backfill 4); leaves 1-6 are ids 5-10; leaves 1-3 are held_at_backfill. Head size 7. Exit 3.",
        X(3, counts=C(verified=6, gap=1), states=S(original=3, held_at_backfill=3)),
        b,
    )


# ---- group signature_and_policy -------------------------------------------


@case("signature_and_policy", "signature_flipped")
def _(cid):
    b = plain(8)

    def flip(lines, text):
        pub, i4, sig = lines[0]
        bad = bytearray(sig)
        bad[5] ^= 0x01
        lines[0] = (pub, i4, bytes(bad))

    b.hooks_note.append(flip)
    return Case("Derives from %s: one bit of the head's 64-byte signature is flipped; the index is re-issued over the changed note and re-signed (an untouched index would fail the inventory check before the head is looked at); rows and receipts are untouched." % PLAIN, X(1, ["signature"]), b)


@case("signature_and_policy", "wrong_key")
def _(cid):
    b = plain(8)

    def swap(lines, text):
        lines[0] = (KEY_E.pub, KEY_E.id4(ORIGIN), KEY_O.sign(text))

    b.hooks_note.append(swap)
    return Case("Derives from %s: the signature line carries the pinned key's id4 but the signature was made by another key. The hint matches a pinned key, the signature does not verify." % PLAIN, X(1, ["signature"]), b)


@case("signature_and_policy", "unknown_key")
def _(cid):
    b = plain(8, signers=[KEY_U])
    return Case("Derives from %s: the head is validly signed by a key that is not pinned (its id4 matches no pinned key); the rest of the bundle is signed by the pinned key." % PLAIN, X(1, ["key_unknown"]), b)


@case("signature_and_policy", "retired_key")
def _(cid):
    b = plain(8, signers=[KEY_H])
    t = use_trust("head-key-retired", trust_doc(ORIGIN, [TK(KEY_H, ["checkpoint"], retired=True), TK(KEY_E, ["receipt"]), TK(KEY_M, ["manifest"])]))
    return Case("Derives from %s: the head is signed by a checkpoint-only key (receipts and index stay with the receipt key) that the trust file marks retired: true. The signature itself is valid." % PLAIN, X(1, ["key_retired"]), b, trust=t)


@case("signature_and_policy", "origin_other")
def _(cid):
    b = plain(8)
    b.hooks_index.append(lambda idx: idx.update(origin=OTHER_ORIGIN))
    return Case("Derives from %s: evidence.json names another origin than the note's origin line (the index is re-signed). contract evidence_bundle.index_fields.origin: origin_mismatch." % PLAIN, X(1, ["origin_mismatch"]), b)


@case("signature_and_policy", "algorithm_not_accepted")
def _(cid):
    b = plain(8)
    t = use_trust("accept-none", trust_doc(ORIGIN, std_keys(), accept=()))
    return Case("Derives from %s: the trust file's accept_algorithms is the empty list, so the pinned Ed25519 key is not an accepted algorithm. (contract verifier_trust_file.fields.accept_algorithms)" % PLAIN, X(1, ["policy_algorithm"]), b, trust=t)


def _two_keys(extra_keys=()):
    return [TK(KEY_E, ["checkpoint", "receipt"]), TK(KEY_F, ["checkpoint"]), TK(KEY_M, ["manifest"])] + list(extra_keys)


@case("signature_and_policy", "threshold_two_with_one_key")
def _(cid):
    b = plain(8)
    t = use_trust("threshold-two", trust_doc(ORIGIN, _two_keys(), required=2))
    return Case("Derives from %s: the trust file pins two checkpoint keys and requires 2 signatures; the note carries one valid signature (from a pinned key)." % PLAIN, X(1, ["policy_threshold"]), b, trust=t)


@case("signature_and_policy", "threshold_two_with_two_keys")
def _(cid):
    b = plain(8, signers=[KEY_E, KEY_F])
    t = use_trust("threshold-two", trust_doc(ORIGIN, _two_keys(), required=2))
    return Case("Derives from threshold_two_with_one_key: the note carries both signatures (lines in ascending public-key order); receipts and index carry one signature. Exit 0.", X(0, counts=C(verified=8), states=S(original=8)), b, trust=t)


@case("signature_and_policy", "duplicate_pinned_key")
def _(cid):
    b = plain(8)
    t = use_trust("duplicate-key", trust_doc(ORIGIN, std_keys() + [TK(KEY_E, ["checkpoint", "receipt"])]))
    return Case("Derives from %s: the trust file pins the same public key twice (identical entries). Loading refuses it: exit 2 (contract verifier_trust_file.refused)." % PLAIN, X2("input_unreadable"), b, trust=t)


@case("signature_and_policy", "small_order_pinned_key")
def _(cid):
    b = plain(8)
    t = use_trust("small-order-key", trust_doc(ORIGIN, std_keys() + [TK(KEY_E, ["checkpoint"], pub_override=SMALL_ORDER_PUB)]))
    return Case("Derives from %s: the trust file additionally pins the identity point (order 1) as a public key, with a correctly derived vkey id. Loading refuses it: exit 2 (contract verifier_trust_file.refused)." % PLAIN, X2("input_unreadable"), b, trust=t)


@case("signature_and_policy", "vkey_id_not_derived")
def _(cid):
    b = plain(8)
    good = KEY_E.vkey(ORIGIN)
    bad = good.replace("+%s+" % KEY_E.id4(ORIGIN).hex(), "+%s+" % bytes(x ^ 0xFF for x in KEY_E.id4(ORIGIN)).hex(), 1)
    assert bad != good
    t = use_trust("vkey-id-not-derived", trust_doc(ORIGIN, [TK(KEY_E, ["checkpoint", "receipt"], vkey=bad), TK(KEY_M, ["manifest"])]))
    return Case("Derives from %s: the pinned vkey's 8-hex id is not the SHA-256-derived id4 of its key. Loading refuses it: exit 2 (contract verifier_trust_file.refused)." % PLAIN, X2("input_unreadable"), b, trust=t)


@case("signature_and_policy", "trust_inside_bundle")
def _(cid):
    b = plain(8)
    b.extra["audit-bundle.v1.json"] = TRUST_FILES["standard"]
    return Case(
        "Derives from %s: the trust file handed to the verifier is the member audit-bundle.v1.json (an allow-listed, correctly inventoried member path, so the container is otherwise valid). exit 2, trust_inside_bundle." % PLAIN,
        X2("trust_inside_bundle"),
        b,
        trust="%s/bundle/audit-bundle.v1.json" % cdir(cid),
    )


@case("signature_and_policy", "trust_required_fields_missing")
def _(cid):
    b = plain(8)
    t = use_trust("no-required-signatures", trust_doc(ORIGIN, std_keys(), drop=("required_signatures",)))
    return Case("Derives from %s: the trust file lacks required_signatures (no verifier default). Loading refuses it: exit 2 (contract verifier_trust_file.refused)." % PLAIN, X2("input_unreadable"), b, trust=t)


@case("signature_and_policy", "signatures_stripped_from_manifest")
def _(cid):
    lay = layout([("rows", [1]), ("range", range(2, 9)), ("rows", [9, 10])], opts={1: {"strip": True}})
    return Case(
        "Derives from retained_expired_retained: the manifest carries neither signatures nor signature_block (the expiry receipt is re-signed over the changed manifest bytes). "
        "The range has no manifest valid under a manifest key: expiry_unrecorded (contract signature_list.segment_manifest.failure_class).",
        X(1, ["expiry_unrecorded"], C(verified=3, unaccounted=7), S(original=3)),
        lay.apply(Bundle([])),
    )


@case("signature_and_policy", "manifest_with_unknown_field")
def _(cid):
    lay = layout([("rows", [1]), ("range", range(2, 9)), ("rows", [9, 10])], opts={1: {"unknown": True}})
    return Case(
        "Derives from retained_expired_retained: the manifest file holds one extra field x_unknown_field. The signed digest is over the struct without unknown fields, so the signature still holds; "
        "the receipt's manifest_sha256 is over the file bytes as shipped. Exit 0.",
        X(0, counts=C(verified=3, expired=7), states=S(original=3)),
        lay.apply(Bundle([])),
    )


# ---- group tree ----------------------------------------------------------


def _check_bundle(pc_form):
    row = check_row()
    ev = sha(b"registry manifest of the ids 1-100 segment")
    gap = gap_item(0, 100, 1, ev)
    items = [gap, row_item(row, "pc", BLOB(CV_BODY)) if pc_form else row_item(row)]
    b = Bundle(items, backfill_count=1)
    if pc_form:
        b.add(rcpt_scrub(row, 1, commitment(row).hex(), CV_BODY, None, 2))
    return b


@case("tree", "commitment_check_vector")
def _(cid):
    return Case(
        "The row of leaf_and_tree.check_vector (id 101, frame 000102..0f, salt a0a1..af) as a salt record at leaf index 1 behind a reason-1 gap (ids 1-100; size 2; leaf_count_at_backfill 1). "
        "Its leaf is ea8d3745...890e. Exit 3. Its pc-record twin is the case commitment_check_vector_pc.",
        X(3, counts=C(verified=1, gap=1), states=S(original=1)),
        _check_bundle(False),
    )


@case("tree", "committed_column_changed")
def _(cid):
    b = plain(8)
    b.hooks_records.append(lambda recs: recs[0].update(intent=recs[0]["intent"][:-1] + "f"))
    old = std_row(1).intent[1].decode()
    return Case("Derives from %s: one byte of intent changed on the salt record of id 1 (%s -> %sf); the shipped leaf is the original one." % (PLAIN, old, old[:-1]), X(1, ["row_mismatch"], C(verified=7, failed=1), S(original=7)), b)


@case("tree", "salt_record_lacks_committed_field")
def _(cid):
    b = plain(8)
    b.hooks_records.append(lambda recs: recs[2].pop("correlation_id"))
    return Case("Derives from %s: the salt record of id 3 has no correlation_id key (record_shapes.violation)." % PLAIN, X(1, ["format"], C(verified=7, failed=1), S(original=7)), b)


@case("tree", "payload_text_storage_class")
def _(cid):
    items = [row_item(std_row(i)) for i in range(1, 9)]
    items[5] = row_item(std_row(6, payload=TEXT(b'{"k":6}')))
    return Case("Derives from %s: the payload of id 6 is stored as TEXT, shipped as {text_hex} and hashed with the TEXT tag 0x03. Verified." % PLAIN, PLAIN_X, Bundle(items))


@case("tree", "commitment_field_raw_32_bytes")
def _(cid):
    b = plain(6, v=2)
    return Case("A second plain log (ids 1-6, row variant 2, other frames and salts): the leaf hashes row_v1 whose last 32 bytes are the raw commitment with no tag and no length (118 bytes for 16-byte frame_id and INTEGER clear columns). A typed BLOB commitment gives other leaves.", X(0, counts=C(verified=6), states=S(original=6)), b)


def _bounded(v, name):
    return use_trust(name, trust_doc(ORIGIN, std_keys() + [TK(KEY_R, ["receipt"], valid_through_size=v)]))


@case("tree", "receipt_key_retired_below_leaf_index")
def _(cid):
    b = _two_receipts(key2=KEY_R)
    return Case(
        "Derives from receipt_key_just_inside_bound (passing): the receipt key's valid_through_size is 2 instead of 4, below the leaf index 3 of the scrubbed row. Seq 1 (the pinned receipt key) stays valid; the seq 2 receipt counts for nothing. Contract leaf_and_tree.verdicts_by_record.bad_receipt.",
        X(1, ["key_retired"], C(verified=7, scrubbed=1), S(original=7, erased=1)),
        b,
        trust=_bounded(2, "receipt-bound-2"),
    )


@case("tree", "receipt_pc_none_signed_at_size_edge")
def _(cid):
    r4 = std_row(4)
    left = scrubbed_as_left(r4)
    items = [row_item(left) if i == 4 else row_item(std_row(i)) for i in range(1, 9)]
    b = Bundle(items)
    b.add(rcpt_scrub(left, 1, None, left.payload[1], None, 3, key=KEY_R))
    return Case(
        "Derives from replaced_row_leafed_as_left: its scrub receipt (pc none) is signed by a receipt key pinned with valid_through_size 3 and carries signed_at_size 3. "
        "For pc none the checked position is signed_at_size and the bound is inclusive (signed_at_size <= valid_through_size): valid. Exit 0.",
        X(0, counts=C(verified=8), states=S(original=7, replaced=1)),
        b,
        trust=_bounded(3, "receipt-bound-3"),
    )


@case("tree", "backfill_receipt_under_retired_key")
def _(cid):
    b = plain(8, backfill_count=3)
    b.backfill_key = KEY_R
    return Case(
        "Derives from pass_after_backfill_no_gaps_exit_3: the one backfill receipt (count 3, signed_at_size 3) is signed by a receipt key pinned with valid_through_size 2; 3 > 2. "
        "A receipt past its key bound counts for nothing, so no authenticated backfill receipt is left: key_retired and evidence_required_missing (contract receipts.backfill_receipt_rules). The boundary 3 is the index's.",
        X(1, ["evidence_required_missing", "key_retired"], C(verified=8), S(original=5, held_at_backfill=3)),
        b,
        trust=_bounded(2, "receipt-bound-2"),
    )


@case("tree", "root_flipped")
def _(cid):
    b = plain(8)
    flipped = bytearray(mth([leaf_of(std_row(i)) for i in range(1, 9)]))
    flipped[0] ^= 0x01
    b.root_override = bytes(flipped)
    return Case("Derives from %s: the head root is changed by one bit; the note is re-signed and evidence.json head_root re-issued and re-signed, so the root of the shipped leaves is the only thing that disagrees." % PLAIN, X(1, ["root_mismatch"]), b)


@case("tree", "row_byte_changed")
def _(cid):
    b = plain(8)
    b.hooks_records.append(lambda recs: recs[2].update(timestamp_ns=recs[2]["timestamp_ns"] + 1))
    return Case("Derives from %s: timestamp_ns of id 3 (a clear field) is one higher in the record; the shipped leaf is the original one." % PLAIN, X(1, ["row_mismatch"], C(verified=7, failed=1), S(original=7)), b)


@case("tree", "row_deleted")
def _(cid):
    b = plain(8)
    b.hooks_records.append(lambda recs: recs.pop(4))
    return Case("Derives from %s: the record for leaf index 4 (id 5) is removed from rows.jsonl; the head still says 8. Ids: 6 follows 4 and a position is missing (contract evidence_bundle.accounting.structure, id_rules); the root is not recomputed, counts null." % PLAIN, X(1, ["gap_unexplained", "position_unaccounted"]), b)


@case("tree", "row_reordered")
def _(cid):
    b = plain(8)

    def swap(recs):
        a, c = dict(recs[3]), dict(recs[4])
        a["index"], c["index"] = 4, 3
        recs[3], recs[4] = c, a

    b.hooks_records.append(swap)
    return Case("Derives from %s: the records of ids 4 and 5 trade places (index fields follow, so the file stays in index order); every leaf is its own row's honest leaf, the order is not the head's. Ids run 1, 2, 3, 5, 4, 6, 7, 8: a skipped id, a descending id, a skipped id (contract evidence_bundle.accounting.id_rules), and the root differs; counts null." % PLAIN, X(1, ["format", "gap_unexplained", "root_mismatch"]), b)


@case("tree", "leaf_changed")
def _(cid):
    items = [row_item(std_row(i)) for i in range(1, 9)]
    items[2] = row_item(std_row(3), leaf=sha(b"a leaf that is not this row's"))
    return Case("Derives from %s: the shipped leaf of id 3 is another hash; the head root and note are recomputed over the shipped leaves (so root_mismatch cannot fire), the recomputed leaf of the row differs." % PLAIN, X(1, ["row_mismatch"], C(verified=7, failed=1), S(original=7)), Bundle(items))


@case("tree", "salt_wrong_length")
def _(cid):
    b = plain(8)
    b.hooks_records.append(lambda recs: recs[2].update(salt=recs[2]["salt"][:30]))
    return Case("Derives from %s: the salt of id 3 is 15 bytes (30 hex characters). length_checks: format." % PLAIN, X(1, ["format"], C(verified=7, failed=1), S(original=7)), b)


@case("tree", "frame_id_wrong_length")
def _(cid):
    items = [row_item(std_row(i)) for i in range(1, 9)]
    items[2] = row_item(std_row(3, frame_id=BLOB(std_row(3).frame_id[1][:15])))
    return Case("Derives from %s: the frame_id of id 3 is a 15-byte BLOB; the leaf, root and note are recomputed over that row, so the length rule is the only fault." % PLAIN, X(1, ["format"], C(verified=7, failed=1), S(original=7)), Bundle(items))


@case("tree", "pc_wrong_length")
def _(cid):
    b, r4, rc = scrub_base()
    pc31 = commitment(r4)[:31]
    b.items[3] = row_item(r4, "pc", BLOB(tomb(r4)), commit=pc31)
    b.add(rc)
    return Case("Derives from scrub_with_receipt: the pc record of id 4 carries a 31-byte pc (62 hex characters); its leaf is made over that commitment so the length rule is the only fault. The receipt still names the 32-byte pc.", X(1, ["format"], C(verified=7, failed=1), S(original=7)), b)


@case("tree", "text_column_invalid_utf8")
def _(cid):
    items = [row_item(std_row(i)) for i in range(1, 9)]
    items[1] = row_item(std_row(2, intent=TEXT(b"deleg\xe9ate")))
    return Case("Derives from %s: the intent of id 2 is TEXT whose bytes are not UTF-8 (deleg E9 ate); it is shipped as {text_hex} and hashed as raw bytes with the TEXT tag. Verified." % PLAIN, PLAIN_X, Bundle(items))


@case("tree", "blob_in_text_column")
def _(cid):
    items = [row_item(std_row(i)) for i in range(1, 9)]
    items[2] = row_item(std_row(3, intent=BLOB(b"delegate")))
    return Case("Derives from %s: the intent of id 3 is stored as a BLOB although the column is declared TEXT; shipped as {hex}, hashed with the BLOB tag 0x04. Verified." % PLAIN, PLAIN_X, Bundle(items))


@case("tree", "real_column_value")
def _(cid):
    items = [row_item(std_row(i)) for i in range(1, 9)]
    items[1] = row_item(std_row(2, timestamp_ns=REAL(real_bits(1700000000.25))))
    items[5] = row_item(std_row(6, correlation_id=REAL(real_bits(3.5))))
    return Case("Derives from %s: timestamp_ns of id 2 (a clear column) and correlation_id of id 6 (a committed column) hold REAL values, shipped as {real_bits} and hashed with tag 0x02 and the big-endian bit pattern. Verified." % PLAIN, PLAIN_X, Bundle(items))


@case("tree", "size_is_leaf_count_with_leading_gap")
def _(cid):
    ev = sha(b"registry manifest of the ids 1-100 segment, second fixture")
    b = Bundle([gap_item(0, 100, 1, ev), row_item(std_row(101))], backfill_count=1)
    return Case("Ids 1-100 are gone (one reason-1 gap leaf listed in the backfill receipt), id 101 is live: two leaves, the note says size 2, never 101. Exit 3 (leaf_count_at_backfill 1).", X(3, counts=C(verified=1, gap=1), states=S(original=1)), b)


@case("tree", "zero_verified_rows")
def _(cid):
    ev = sha(b"registry manifest of the ids 1-100 segment, third fixture")
    b = Bundle([gap_item(0, 100, 1, ev)], backfill_count=1)
    return Case("Head size 1 and the only leaf is an accepted reason-1 gap: positive head size, zero verified or scrubbed rows. no_verified_rows (exit 1).", X(1, ["no_verified_rows"], C(gap=1), S()), b)


@case("tree", "replace_or_replace_same_id")
def _(cid):
    items = [row_item(std_row(i)) for i in range(1, 9)]
    other = std_row(4, v=9, timestamp_ns=INT(std_row(4).timestamp_ns[1] + 5_000_000))  # same insertion id, other frame, time, payload and salt
    items[3] = row_item(std_row(4), ship=other)
    return Case("Derives from %s: id 4 was replaced in the log database (INSERT OR REPLACE, same id, other frame_id, time, columns, payload and salt) after its leaf was signed into the head; the shipped leaf is the original one." % PLAIN, X(1, ["row_mismatch"], C(verified=7, failed=1), S(original=7)), Bundle(items))


# ---- group accounting ------------------------------------------------------


@case("accounting", "backfill_receipt_absent")
def _(cid):
    b = plain(8, backfill=None)
    return Case("Derives from %s: receipts.jsonl holds no backfill receipt (the file is empty); the index still says leaf_count_at_backfill 0." % PLAIN, X(1, ["evidence_required_missing"], C(verified=8), S(original=8)), b)


@case("accounting", "backfill_receipt_duplicated")
def _(cid):
    b = plain(8)
    b.add(rcpt_backfill(0, [], 0))
    return Case("Derives from %s: the same backfill receipt (identical line, count 0, signed_at_size 0) is shipped twice. Exactly one is required; an implementation must not deduplicate identical receipts." % PLAIN, X(1, ["evidence_required_missing"], C(verified=8), S(original=8)), b)


@case("accounting", "gap_index_above_backfill_boundary")
def _(cid):
    ev = sha(b"registry manifest of ids 4-5")
    ids = [1, 2, 3, None, 6, 7, 8, 9]
    items = [gap_item(3, 5, 1, ev) if i is None else row_item(std_row(i)) for i in ids]
    b = Bundle(items, backfill_count=2)
    return Case(
        "Leaves: ids 1-3, a reason-1 gap (ids 4-5) at leaf index 3, ids 6-9. The backfill receipt lists that gap (gaps_sha256 matches) but says leaf_count_at_backfill 2, so the gap's leaf index 3 is not below it. gap_unexplained.",
        X(1, ["gap_unexplained"], C(verified=7, unaccounted=1), S(original=5, held_at_backfill=2)),
        b,
    )


def _nodes_vectors():
    lay = layout([("rows", [1]), ("range", range(2, 9)), ("rows", [9, 10])])
    nodes7 = lay.ranges[0]["nodes"]
    lay2 = layout([("range", range(1, 6)), ("range", range(6, 12)), ("rows", [12, 13, 14])])
    all_leaves = [leaf_of(std_row(i)) for i in range(1, 1025)]
    block = nodes_for(0, all_leaves)
    one = [(1, leaf_of(std_row(1)))]
    enc_nodes = lambda ns: [{"size": s, "hash": h.hex()} for s, h in ns]
    good = [
        ("empty list", [], None),
        ("one node of size 1", one, None),
        ("canonical decomposition of leaves 1-7 (sizes 1, 2, 4): the retained_expired_retained range", nodes7, None),
        ("two_generation_expiry first range, leaves 0-4 (sizes 4, 1)", lay2.ranges[0]["nodes"], None),
        ("two_generation_expiry second range, leaves 5-10 (sizes 1, 2, 2, 1)", lay2.ranges[1]["nodes"], None),
        ("one aligned block of 1024 leaves", block, None),
    ]
    vecs = [{"name": n, "nodes": enc_nodes(ns), "sha256": nodes_sha256(ns).hex(), "valid": True} for n, ns, _ in good]
    swapped = list(reversed(nodes7))
    vecs.append({"name": "nodes in the wrong order, digest of the leaf order claimed", "nodes": enc_nodes(swapped), "sha256": nodes_sha256(nodes7).hex(), "valid": False})
    vecs.append({"name": "size encoded as u32 instead of u64", "nodes": enc_nodes(nodes7), "sha256": sha(b"".join(struct.pack(">I", s) + h for s, h in nodes7)).hex(), "valid": False})
    vecs.append({"name": "hash of the first node flipped by one bit", "nodes": enc_nodes([(nodes7[0][0], bytes([nodes7[0][1][0] ^ 1]) + nodes7[0][1][1:])] + nodes7[1:]), "sha256": nodes_sha256(nodes7).hex(), "valid": False})
    vecs.append({"name": "empty list claimed with a non-empty digest", "nodes": [], "sha256": nodes_sha256(nodes7).hex(), "valid": False})
    return {
        "schema": "maos-golden-vectors/v1",
        "kind": "nodes_sha256",
        "rule": "receipts.digests.nodes_sha256: SHA-256 over, for each node in leaf order, u64be(size) || 32-byte hash. valid is whether the claimed sha256 equals that digest of nodes.",
        "vectors": vecs,
    }


@case("accounting", "nodes_digest_vectors")
def _(cid):
    return Case(
        "VECTOR SET, not a bundle run: positive and negative nodes_sha256 vectors in inputs/vectors/nodes-sha256.json (the empty list e3b0c442..., the ranges of retained_expired_retained and two_generation_expiry, a 1024 block; wrong order, u32 size, flipped hash). "
        "The expected file is the vector-set sentinel (contract verifier.json_verdict.vector_set_sentinel).",
        VECTOR_SET, None, files={"inputs/vectors/nodes-sha256.json": pretty(_nodes_vectors())}, inputs=["inputs/vectors/nodes-sha256.json"],
    )


def _gaps_vectors():
    e = lambda s: sha(s.encode())
    enc_g = lambda gs: [{"leaf_index": i, "after_id": a, "last_id": l, "reason": r, "evidence": ev.hex()} for i, a, l, r, ev in gs]
    g1 = [(0, 0, 4, 1, e("registry manifest of the ids 1-4 segment"))]
    g2 = [(0, 0, 100, 1, e("a")), (3, 105, 130, 1, e("b"))]
    g3 = [(4294967296, 18446744073709551000, 18446744073709551614, 1, bytes(range(32)))]
    vecs = [
        {"name": "empty list", "gaps": [], "sha256": gaps_sha256([]).hex(), "valid": True},
        {"name": "one reason-1 gap (pass_with_pre_tree_gap_exit_3)", "gaps": enc_g(g1), "sha256": gaps_sha256(g1).hex(), "valid": True},
        {"name": "two gaps in leaf order", "gaps": enc_g(g2), "sha256": gaps_sha256(g2).hex(), "valid": True},
        {"name": "u64 fields above 2^32", "gaps": enc_g(g3), "sha256": gaps_sha256(g3).hex(), "valid": True},
        {"name": "two gaps in the wrong order, digest of the leaf order claimed", "gaps": enc_g(list(reversed(g2))), "sha256": gaps_sha256(g2).hex(), "valid": False},
        {"name": "empty list claimed with the digest of one gap", "gaps": [], "sha256": gaps_sha256(g1).hex(), "valid": False},
        {"name": "reason written as u32", "gaps": enc_g(g1), "sha256": sha(u64(0) + u64(0) + u64(4) + struct.pack(">I", 1) + g1[0][4]).hex(), "valid": False},
    ]
    return {
        "schema": "maos-golden-vectors/v1",
        "kind": "gaps_sha256",
        "rule": "receipts.digests.gaps_sha256: SHA-256 over, for each reason-1 gap in leaf order, u64be(leaf_index) || u64be(after_id) || u64be(last_id) || u8(reason) || 32-byte evidence. valid is whether the claimed sha256 equals that digest of gaps.",
        "vectors": vecs,
    }


@case("accounting", "gaps_digest_vectors_incl_empty")
def _(cid):
    return Case(
        "VECTOR SET, not a bundle run: positive and negative gaps_sha256 vectors in inputs/vectors/gaps-sha256.json, the empty list (e3b0c442...) included. The expected file is the vector-set sentinel (contract verifier.json_verdict.vector_set_sentinel).",
        VECTOR_SET, None, files={"inputs/vectors/gaps-sha256.json": pretty(_gaps_vectors())}, inputs=["inputs/vectors/gaps-sha256.json"],
    )


RER = [("rows", [1]), ("range", range(2, 9)), ("rows", [9, 10])]
RER_X = X(0, counts=C(verified=3, expired=7), states=S(original=3))


@case("accounting", "retained_expired_retained")
def _(cid):
    lay = layout(RER)
    return Case(
        "Fresh Host. Leaf 0 is id 1; leaves 1-7 are ids 2-8, expired: one range record (7 leaves, nodes of size 1, 2, 4), a signed manifest, an expiry receipt; leaves 8-9 are ids 9-10. "
        "The full leaves are generated here and dropped; only the three nodes are shipped. Head size 10. Exit 0.",
        RER_X,
        lay.apply(Bundle([])),
    )


@case("accounting", "two_generation_expiry")
def _(cid):
    lay = layout([("range", range(1, 6)), ("range", range(6, 12)), ("rows", [12, 13, 14])])
    return Case(
        "Fresh Host. Two expiries one after the other: ids 1-5 (leaves 0-4, nodes 4+1, seq 1) and ids 6-11 (leaves 5-10, nodes 1+2+2+1, seq 2, manifest chained by prev_manifest_sha256), then ids 12-14 live. Two manifests, two expiry receipts. Head size 14. Exit 0.",
        X(0, counts=C(verified=3, expired=11), states=S(original=3)),
        lay.apply(Bundle([])),
    )


@case("accounting", "unexplained_missing_segment")
def _(cid):
    lay = layout(RER)
    rng = lay.items[1]
    hidden = Item(rng.leaves, lambda i: None, kind="hidden")
    hidden.ts = rng.ts
    lay.items[1] = hidden
    lay.manifests, lay.receipts = {}, []  # the range record, its receipt and its manifest are all gone; the expiry still happened
    b = lay.apply(Bundle([]))
    return Case("Derives from retained_expired_retained: the range record, its expiry receipt and its manifest are all removed and nothing replaces them (the head still covers the 7 leaves). Ids 2-8 (leaves 1-7) appear in rows.jsonl as nothing at all: no rows, no gap, no range. Id 9 follows id 1 and seven positions are missing: gap_unexplained and position_unaccounted; the root is not recomputed, counts null (contract evidence_bundle.accounting.structure, id_rules, root_gate).", X(1, ["gap_unexplained", "position_unaccounted"]), b)


@case("accounting", "empty_log")
def _(cid):
    b = Bundle([])
    return Case("Derives from %s: every row is removed and the head size is 0 (root = SHA-256 of the empty string, note and index re-issued, rows.jsonl empty, the fresh-Host backfill receipt kept). empty_head." % PLAIN, X(1, ["empty_head"], C(), S()), b)


@case("accounting", "gap_reason_2")
def _(cid):
    items = [row_item(std_row(i)) for i in (1, 2, 3)] + [gap_item(3, 5, 2, bytes(32))] + [row_item(std_row(i)) for i in (6, 7, 8)]
    return Case("Fresh Host. Ids 1-3, a reason-2 (unexplained) gap for ids 4-5 with 32 zero bytes of evidence, ids 6-8. gap_unexplained always.", X(1, ["gap_unexplained"], C(verified=6, unaccounted=1), S(original=6)), Bundle(items))


@case("accounting", "gap_reason_1_without_backfill_receipt")
def _(cid):
    ev = sha(b"registry manifest of ids 4-5")
    items = [row_item(std_row(i)) for i in (1, 2, 3)] + [gap_item(3, 5, 1, ev)] + [row_item(std_row(i)) for i in (6, 7, 8)]
    b = Bundle(items, backfill_count=4)
    b.backfill_gaps = []
    return Case(
        "Ids 1-3, a reason-1 gap (ids 4-5) at leaf index 3, ids 6-8. A backfill receipt exists (leaf_count_at_backfill 4, so the gap is below the boundary) but its gaps_sha256 is the digest of the empty list: "
        "the gap is not listed in the valid backfill receipt (contract receipts.backfill_receipt_rules).",
        X(1, ["gap_unexplained"], C(verified=6, unaccounted=1), S(original=3, held_at_backfill=3)),
        b,
    )


@case("accounting", "gap_overlap")
def _(cid):
    e1, e2 = sha(b"manifest ids 3-5"), sha(b"manifest ids 4-8")
    items = [row_item(std_row(1)), row_item(std_row(2)), gap_item(2, 5, 1, e1), gap_item(3, 8, 1, e2), row_item(std_row(9)), row_item(std_row(10))]
    b = Bundle(items, backfill_count=4)
    return Case(
        "Ids 1-2, a reason-1 gap for ids 3-5, a second reason-1 gap for ids 4-8 (after_id 3 is not the previous gap's last id 5: the ranges overlap), ids 9-10. Both gaps are listed in the backfill receipt (count 4). "
        "The later gap's first id lies at or below the predecessor (the earlier gap's last id): format for that gap, which counts unaccounted (contract evidence_bundle.accounting.id_rules).",
        X(1, ["format"], C(verified=4, gap=1, unaccounted=1), S(original=2, held_at_backfill=2)),
        b,
    )


@case("accounting", "range_without_receipt")
def _(cid):
    lay = layout(RER, opts={1: {"receipt": False}})
    return Case("Derives from retained_expired_retained: the expiry receipt is not in receipts.jsonl; the signed manifest and the range record are. expiry_unreceipted; the 7 positions are unaccounted.", X(1, ["expiry_unreceipted"], C(verified=3, unaccounted=7), S(original=3)), lay.apply(Bundle([])))


@case("accounting", "range_manifest_missing")
def _(cid):
    lay = layout(RER, opts={1: {"manifest": False}})
    return Case("Derives from retained_expired_retained: manifests/0000000001.manifest.json is not shipped (and not in the inventory); the receipt names its sha256. expiry_unrecorded.", X(1, ["expiry_unrecorded"], C(verified=3, unaccounted=7), S(original=3)), lay.apply(Bundle([])))


@case("accounting", "range_manifest_mismatch")
def _(cid):
    lay = layout(RER, opts={1: {"row_count": 6}})
    return Case("Derives from retained_expired_retained: the signed manifest says row_count 6 for a range of 7 (receipt re-signed over the manifest's sha256, so only the manifest disagrees with the range). expiry_unrecorded.", X(1, ["expiry_unrecorded"], C(verified=3, unaccounted=7), S(original=3)), lay.apply(Bundle([])))


@case("accounting", "range_nodes_misaligned")
def _(cid):
    leaves = [leaf_of(std_row(i)) for i in range(2, 9)]
    bad = [(2, mth(leaves[0:2])), (4, mth(leaves[2:6])), (1, mth(leaves[6:7]))]  # sizes sum to 7 but start at index 1
    lay = layout(RER, opts={1: {"nodes": bad}})
    return Case("Derives from retained_expired_retained: the range's nodes are sizes 2, 4, 1 starting at leaf index 1 (a size-2 node cannot start at an odd index), with honest hashes of those leaf spans; receipt nodes_sha256 re-signed over the shipped nodes. Not the canonical aligned decomposition: format; the root is not recomputed, counts null (contract evidence_bundle.accounting.range, root_gate).", X(1, ["format"]), lay.apply(Bundle([])))


@case("accounting", "range_nodes_not_maximal")
def _(cid):
    leaves = [leaf_of(std_row(i)) for i in range(2, 9)]
    fine = [(1, mth(leaves[0:1])), (1, mth(leaves[1:2])), (1, mth(leaves[2:3])), (4, mth(leaves[3:7]))]  # [2] and [3] split from [2,4)
    lay = layout(RER, opts={1: {"nodes": fine}})
    return Case("Derives from retained_expired_retained: the node [2,4) is shipped as two nodes of size 1. Every node is a real aligned node of the tree (the splice would still give the head root) and the receipt is re-signed over the shipped nodes, but the decomposition is not maximal: format; the root is not recomputed, counts null (contract evidence_bundle.accounting.range, root_gate).", X(1, ["format"]), lay.apply(Bundle([])))


# ---- group scrub -----------------------------------------------------------


@case("scrub", "pc_record_carries_committed_field")
def _(cid):
    b, r4, rc = scrub_base()
    b.add(rc)
    b.hooks_records.append(lambda recs: recs[3].update(intent="delegate"))
    return Case("Derives from scrub_with_receipt: the pc record of id 4 also carries an intent key. record_shapes.violation: format.", X(1, ["format"], C(verified=7, failed=1), S(original=7)), b)


@case("scrub", "salt_record_with_pc_receipt")
def _(cid):
    b, r4, rc = scrub_base()
    b.items[3] = row_item(r4)
    b.add(rc)
    return Case("Derives from scrub_with_receipt: id 4 is shipped as its salt record (all values original, honest leaf) while its latest receipt carries a pc: format (a salt cannot exist after its commitment was shredded).", X(1, ["format"], C(verified=7, failed=1), S(original=7)), b)


@case("scrub", "replaced_row_leafed_as_left")
def _(cid):
    r4 = std_row(4)
    left = scrubbed_as_left(r4)
    items = [row_item(left) if i == 4 else row_item(std_row(i)) for i in range(1, 9)]
    b = Bundle(items)
    b.add(rcpt_scrub(left, 1, None, left.payload[1], None, 3))
    return Case(
        "Derives from %s: id 4 was scrubbed before it was leafed and leafed as the scrub left it: its five committed columns hold the scrub constants ('', '', NULL, frame.scrubbed, NULL) and the payload is the Host full-body tombstone for its kind, shipped as a salt record; "
        "its receipt (pc none, signed_at_size 3 = the last head before the row) has replacement_sha256 of that body. Verified, payload_state replaced." % PLAIN,
        X(0, counts=C(verified=8), states=S(original=7, replaced=1)),
        b,
    )


@case("scrub", "pre_upgrade_scrub_held_at_backfill")
def _(cid):
    items = [row_item(std_row(i)) for i in range(1, 9)]
    items[1] = row_item(std_row(2, payload=BLOB(tomb(std_row(2)))))
    b = Bundle(items, backfill_count=3)
    return Case(
        "Derives from pass_after_backfill_no_gaps_exit_3 (leaf_count_at_backfill 3): id 2 (leaf index 1, below the boundary) was scrubbed before the upgrade, so at backfill it held the Host tombstone body and its original committed columns, "
        "and was leafed as held. A salt record, no receipt, index below the boundary: verified, held_at_backfill. Exit 3. Only the payload of id 2 differs from the parent.",
        X(3, counts=C(verified=8), states=S(original=5, held_at_backfill=3)),
        b,
    )


@case("scrub", "scrub_series_none_then_pc")
def _(cid):
    r4 = std_row(4)
    left = scrubbed_as_left(r4)
    items = [row_item(left, "pc", BLOB(left.payload[1])) if i == 4 else row_item(std_row(i)) for i in range(1, 9)]
    b = Bundle(items)
    repl = sha(left.payload[1]).hex()
    b.add(rcpt_scrub(left, 1, None, left.payload[1], None, 3), rcpt_scrub(left, 2, commitment(left).hex(), left.payload[1], repl, 8))
    return Case("Derives from scrub_with_receipt (without the marker row): id 4 was scrubbed before its leafing (seq 1, pc none, signed_at_size 3), leafed as left, and scrubbed again (seq 2, pc = its commitment, prev_replacement_sha256 linked). A series may start with pc none and later carry a pc: scrubbed, erased.", X(0, counts=C(verified=7, scrubbed=1), states=S(original=7, erased=1)), b)


def _two_receipts(prev=None, seq2=2, key2=None):
    b, r4, rc1 = scrub_base()
    pc = commitment(r4).hex()
    rc2 = rcpt_scrub(r4, seq2, pc, tomb(r4), prev if prev is not None else sha(tomb(r4)).hex(), 8, key=key2)
    b.add(rc1, rc2)
    return b


@case("scrub", "scrub_receipt_chain_broken")
def _(cid):
    b = _two_receipts(prev=sha(b"not the previous replacement").hex())
    return Case("Derives from scrub_with_receipt: a second receipt (seq 2) whose prev_replacement_sha256 is not seq 1's replacement_sha256. chain_link.", X(1, ["chain_link"], C(verified=7, failed=1), S(original=7)), b)


@case("scrub", "scrub_series_seq_gap")
def _(cid):
    b = _two_receipts(seq2=3)
    return Case("Derives from scrub_with_receipt: a second receipt with scrub_seq 3 and none with 2 (the chain link itself is right). chain_link.", X(1, ["chain_link"], C(verified=7, failed=1), S(original=7)), b)


@case("scrub", "scrub_with_receipt")
def _(cid):
    b, r4, rc = scrub_base()
    b.add(rc)
    return Case("Fresh Host. Ids 1-8; id 4 (a TaskAssign) is scrubbed: a pc record whose body is the Host's full-body tombstone {original_kind,reason,redacted} (transparency_log.rs:2087-2095), with a scrub receipt (seq 1, pc, replacement_sha256, prev none, signed_at_size 4, the last head before the scrub); id 5 is the marker row the Host appends (TaskComplete, kernel origin, spirit_pid 0, intent frame.redacted, body {original_kind, redacted_frame_id}). Exit 0.", SCRUB_X, b)


@case("scrub", "scrub_marker_row_only")
def _(cid):
    b, r4, rc = scrub_base()
    return Case("Derives from scrub_with_receipt: the scrub receipt is removed; the pc record and the marker row stay. A marker row is never evidence: scrub_unrecorded.", X(1, ["scrub_unrecorded"], C(verified=7, failed=1), S(original=7)), b)


@case("scrub", "scrub_receipt_pc_mismatch")
def _(cid):
    b, r4, _rc = scrub_base()
    b.add(rcpt_scrub(r4, 1, sha(b"some other commitment").hex(), tomb(r4), None, 4))
    return Case("Derives from scrub_with_receipt: the receipt names a different pc than the record's. scrub_unrecorded.", X(1, ["scrub_unrecorded"], C(verified=7, failed=1), S(original=7)), b)


@case("scrub", "scrub_replacement_hash_mismatch")
def _(cid):
    b, r4, rc = scrub_base()
    b.add(rc)
    b.items[3] = row_item(r4, "pc", BLOB(b'{"redacted":false}'))
    return Case("Derives from scrub_with_receipt: the pc record's payload is the 18-byte body {\"redacted\":false}, so SHA-256(payload) is not the receipt's replacement_sha256 (the pc matches). row_mismatch.", X(1, ["row_mismatch"], C(verified=7, failed=1), S(original=7)), b)


@case("scrub", "scrub_arbitrary_payload")
def _(cid):
    r4 = std_row(4)
    left = scrubbed_as_left(r4)
    arbitrary = scrubbed_as_left(r4, b'{"redacted":"yes, trust me"}')
    items = [row_item(arbitrary) if i == 4 else row_item(std_row(i)) for i in range(1, 9)]
    b = Bundle(items)
    b.add(rcpt_scrub(left, 1, None, left.payload[1], None, 3))
    return Case("Derives from replaced_row_leafed_as_left: the row was leafed with another body than the receipt's replacement_sha256 covers (leaf honest for the shipped values). Replaced state needs SHA-256(payload) == replacement_sha256: row_mismatch.", X(1, ["row_mismatch"], C(verified=7, failed=1), S(original=7)), b)


@case("scrub", "scrub_changes_metadata")
def _(cid):
    b, r4, rc = scrub_base()
    b.add(rc)
    b.items[3] = row_item(r4, "pc", BLOB(tomb(r4)), ship=dataclasses.replace(r4, timestamp_ns=INT(r4.timestamp_ns[1] + 1)))
    return Case("Derives from scrub_with_receipt: the scrub also changed timestamp_ns of id 4 (one of the seven clear fields) in what is shipped; the leaf is the original one. row_mismatch.", X(1, ["row_mismatch"], C(verified=7, failed=1), S(original=7)), b)


@case("scrub", "scrub_unreceipted_no_key")
def _(cid):
    b, r4, rc = scrub_base()
    b.unreceipted = [4]
    return Case("Derives from scrub_with_receipt: the scrub receipt is removed (a live scrub with no audit key) and unreceipted.jsonl (the unsigned hint, in the signed inventory) lists id 4. scrub_unreceipted precedes scrub_unrecorded.", X(1, ["scrub_unreceipted"], C(verified=7, failed=1), S(original=7)), b)


@case("scrub", "replaced_before_first_leaf")
def _(cid):
    r4 = gov_row(4)
    repl = gov_redact(r4.payload[1], ["alpha"])
    dim = dataclasses.replace(r4, payload=BLOB(repl))
    items = [row_item(dim) if i == 4 else row_item(std_row(i)) for i in range(1, 9)]
    b = Bundle(items)
    b.add(rcpt_scrub(dim, 1, None, repl, None, 3))
    return Case("Derives from replaced_row_leafed_as_left but dimensional: id 4 is a kind 28 ABI-extension row (as maos-bin admission.rs writes it, summary alpha) scrubbed before its leafing; a dimensional scrub keeps the five committed columns, so the salt record ships them as they were and the body is the Host's dimensional replacement (summary becomes [REDACTED]; redacted and redaction_reason are added). Receipt pc none, signed_at_size 3. Verified, replaced.", X(0, counts=C(verified=8), states=S(original=7, replaced=1)), b)


@case("scrub", "repeated_scrub_kind_28")
def _(cid):
    # two independent subjects match the row: alpha in summary, beta in covered_changes; each forget scrubs it once and appends a marker
    r4 = gov_row(4, covered=("beta",))
    r1 = gov_redact(r4.payload[1], ["alpha"])
    r2 = gov_redact(r1, ["beta"])
    items = []
    for i in range(1, 9):
        if i == 4:
            items.append(row_item(r4, "pc", BLOB(r2)))
        elif i in (5, 6):
            items.append(row_item(marker_row(i, r4)))
        else:
            items.append(row_item(std_row(i)))
    b = Bundle(items)
    pc = commitment(r4).hex()
    b.add(rcpt_scrub(r4, 1, pc, r1, None, 4), rcpt_scrub(r4, 2, pc, r2, sha(r1).hex(), 5))
    return Case("Derives from scrub_with_receipt (id 4 is a kind 28 ABI-extension row naming two subjects, alpha in the summary and beta in covered_changes): a forget of alpha scrubs it (seq 1, last head size 4, marker id 5), then a forget of beta scrubs the already-redacted body again (seq 2, last head size 5, replacement differs, prev linked, same pc, marker id 6). Both markers are shipped. Scrubbed, erased.", X(0, counts=C(verified=7, scrubbed=1), states=S(original=7, erased=1)), b)


def _saved_head(unrelated):
    b, r4, rc = scrub_base()
    b.add(rc)
    if unrelated:
        b.items[1] = row_item(std_row(2, v=9))  # another row 2, honestly leafed into this head
    true_leaves = [leaf_of(std_row(i)) for i in range(1, 5)]  # the head saved at size 4: before the scrub and its marker (id 5)
    earlier = signed_note(ORIGIN, 4, mth(true_leaves), [KEY_E])
    _cons_member(b, 4)
    return b, earlier


@case("scrub", "saved_head_then_lawful_scrub_consistent")
def _(cid):
    b, earlier = _saved_head(False)
    p = "%s/auditor-head-size-4.note" % cdir(cid)
    return Case("Derives from scrub_with_receipt: the auditor saved the size-4 head before the scrub and its marker (root over the four original leaves; the scrub receipt says size 4 was the last head). The bundle holds the lawful scrub and consistency.json (4 -> 8); the auditor passes the saved note with --consistent-with. A scrub changes no leaf. Exit 0.", SCRUB_X, b, args=["--consistent-with", p], files={"auditor-head-size-4.note": earlier})


@case("scrub", "saved_head_then_unrelated_change_inconsistent")
def _(cid):
    b, earlier = _saved_head(True)
    p = "%s/auditor-head-size-4.note" % cdir(cid)
    return Case("Derives from saved_head_then_lawful_scrub_consistent: the Host's covered row id 2 is now another row (honestly leafed into this head, head re-signed; consistency.json is the true proof of the new tree). The auditor's saved size-4 root is not a prefix of it: inconsistent_head.", X(1, ["inconsistent_head"], C(verified=7, scrubbed=1), S(original=7, erased=1)), b, args=["--consistent-with", p], files={"auditor-head-size-4.note": earlier})


@case("scrub", "forged_marker_and_shred")
def _(cid):
    b, r4, rc = scrub_base()
    b.add(rc)
    forged = sha(b"forged pc")
    b.items[3] = row_item(r4, "pc", BLOB(tomb(r4)), commit=forged, leaf=leaf_of(r4))
    return Case("Derives from scrub_with_receipt: the pc record's pc is forged (the receipt still names the real commitment), the honest leaf stays; the marker row is present. scrub_unrecorded and row_mismatch both apply to the row; the precedence rule (format, chain_link, scrub_unreceipted, scrub_unrecorded, row_mismatch) picks scrub_unrecorded.", X(1, ["scrub_unrecorded"], C(verified=7, failed=1), S(original=7)), b)


# ---- group consistency -----------------------------------------------------


def _earlier(leaves, m, signers=(KEY_E,), origin=ORIGIN):
    return signed_note(origin, m, mth(leaves[:m]), list(signers))


def _cons_member(b, m):
    def prep(members):
        leaves = [leaf for it in b.items for leaf in it.leaves][: b.size]
        members["consistency.json"] = jline({"earlier_size": m, "head_size": len(leaves), "proof": [h.hex() for h in consistency_proof(m, leaves)]})

    b.hooks_members.append(prep)


@case("consistency", "earlier_head_size_3_inside_expired_1024_block")
def _(cid):
    lay = layout([("range", range(1, 1025)), ("rows", range(1025, 1029))])
    b = lay.apply(Bundle([]))
    leaves = [leaf_of(std_row(i)) for i in range(1, 1029)]
    p = "%s/auditor-head-size-3.note" % cdir(cid)
    _cons_member(b, 3)
    return Case(
        "Ids 1-1024 are one aligned 1024-leaf block, expired: one range record with a single node of size 1024, signed manifest, expiry receipt (the 1024 leaves are generated here and dropped); ids 1025-1028 live; head size 1028. "
        "The auditor holds the size-3 head, which lies inside the expired block; consistency.json is the RFC 9162 proof 3 -> 1028 (nodes inside the block). Exit 0.",
        X(0, counts=C(verified=4, expired=1024), states=S(original=4)),
        b,
        args=["--consistent-with", p],
        files={"auditor-head-size-3.note": _earlier(leaves, 3)},
    )


def _plain_leaves(n=8):
    return [leaf_of(std_row(i)) for i in range(1, n + 1)]


@case("consistency", "consistent_with_supplied_head")
def _(cid):
    b = plain(8)
    _cons_member(b, 5)
    p = "%s/auditor-head-size-5.note" % cdir(cid)
    return Case("Derives from %s: consistency.json (5 -> 8) added; the auditor passes the size-5 head it saved (an earlier prefix of this log) with --consistent-with. Exit 0." % PLAIN, PLAIN_X, b, args=["--consistent-with", p], files={"auditor-head-size-5.note": _earlier(_plain_leaves(), 5)})


@case("consistency", "bundled_earlier_note_without_flag")
def _(cid):
    b = plain(8)
    fork = signed_note(ORIGIN, 5, sha(b"a root that is not a prefix of this log"), [KEY_E])
    b.extra["earlier.note"] = fork
    _cons_member(b, 5)
    return Case("Derives from consistent_with_supplied_head: no --consistent-with flag; the bundle itself ships earlier.note (a validly signed size-5 head whose root is NOT a prefix of this log) and consistency.json (the true 5 -> 8 proof). Only an auditor-supplied head counts, so nothing fails; the verifier prints that consistency was not checked. Exit 0.", PLAIN_X, b)


@case("consistency", "earlier_size_equal")
def _(cid):
    b = plain(8)
    p = "%s/auditor-head-size-8.note" % cdir(cid)
    fork = signed_note(ORIGIN, 8, sha(b"another size-8 root"), [KEY_E])
    return Case("Derives from %s: the auditor's saved head has the same size 8 and another root (validly signed). Equal sizes need equal roots: inconsistent_head." % PLAIN, X(1, ["inconsistent_head"], C(verified=8), S(original=8)), b, args=["--consistent-with", p], files={"auditor-head-size-8.note": fork})


@case("consistency", "earlier_size_larger")
def _(cid):
    b = plain(8)
    p = "%s/auditor-head-size-10.note" % cdir(cid)
    big = signed_note(ORIGIN, 10, sha(b"a size-10 root"), [KEY_E])
    return Case("Derives from %s: the auditor's saved head has size 10 > the bundle's head size 8 (validly signed). inconsistent_head." % PLAIN, X(1, ["inconsistent_head"], C(verified=8), S(original=8)), b, args=["--consistent-with", p], files={"auditor-head-size-10.note": big})


@case("consistency", "earlier_head_inside_expired_subtree")
def _(cid):
    lay = layout(RER)
    b = lay.apply(Bundle([]))
    leaves = [leaf_of(std_row(i)) for i in range(1, 11)]
    _cons_member(b, 4)
    p = "%s/auditor-head-size-4.note" % cdir(cid)
    return Case("Derives from retained_expired_retained: the auditor's saved head has size 4, which lies inside the expired range (leaves 1-7); consistency.json is the 4 -> 10 proof, whose nodes include hashes of leaves the bundle no longer ships. Exit 0.", RER_X, b, args=["--consistent-with", p], files={"auditor-head-size-4.note": _earlier(leaves, 4)})


@case("consistency", "earlier_note_other_origin")
def _(cid):
    b = plain(8)
    _cons_member(b, 5)
    p = "%s/auditor-head-size-5.note" % cdir(cid)
    return Case("Derives from consistent_with_supplied_head: the supplied size-5 note is a true prefix of this log, validly signed by the pinned key, but under another origin line. The earlier note is checked under the same trust file and origin: origin_mismatch (contract verifier.consistency.earlier_note_checked).", X(1, ["origin_mismatch"], C(verified=8), S(original=8)), b, args=["--consistent-with", p], files={"auditor-head-size-5.note": _earlier(_plain_leaves(), 5, origin=OTHER_ORIGIN)})


# ---- group resume ---------------------------------------------------------

ABANDONED_ROOT = sha(b"root of the abandoned size-7 head")


def _resume_bundle(abandoned=True, key=None, flip=False):
    b = plain(8)
    leaves = _plain_leaves()
    rc = rcpt_resume(5, mth(leaves[:5]), 7 if abandoned else None, ABANDONED_ROOT if abandoned else None, 5, key=key)
    b.add(rc.flipped() if flip else rc)
    entry = {
        "resumed_size": 5,
        "resumed_root": mth(leaves[:5]).hex(),
        "abandoned_size": 7 if abandoned else None,
        "abandoned_root": ABANDONED_ROOT.hex() if abandoned else None,
    }
    return b, entry


@case("resume", "resume_receipt_valid_exit_3")
def _(cid):
    b, e = _resume_bundle()
    return Case("Derives from %s: one resume receipt (resumed_size 5 with the true root of the first 5 leaves, abandoned_size 7 and its root, signed_at_size 5), valid. Continuity was resumed: exit 3 where it would have been 0." % PLAIN, X(3, counts=C(verified=8), states=S(original=8), resumed=[e]), b)


@case("resume", "resume_receipt_bad_signature")
def _(cid):
    b, e = _resume_bundle(flip=True)
    return Case("Derives from resume_receipt_valid_exit_3: one bit of the resume receipt's signature flipped. signature. The receipt counts for nothing and is not listed in resumed (contract verifier.json_verdict.resumed).", X(1, ["signature"], C(verified=8), S(original=8)), b)


@case("resume", "resume_receipt_abandoned_unknown")
def _(cid):
    b, e = _resume_bundle(abandoned=False)
    return Case("Derives from resume_receipt_valid_exit_3: abandoned_size and abandoned_root are the literal word unknown. Valid; exit 3; the JSON carries null for both (contract verifier.json_verdict.resumed).", X(3, counts=C(verified=8), states=S(original=8), resumed=[e]), b)


@case("resume", "resume_receipt_key_retired")
def _(cid):
    b, e = _resume_bundle(key=KEY_R)
    return Case("Derives from resume_receipt_valid_exit_3: the resume receipt is signed by a receipt key pinned with valid_through_size 2; its checked position signed_at_size 5 is above the bound. key_retired. Not listed in resumed (contract verifier.json_verdict.resumed).", X(1, ["key_retired"], C(verified=8), S(original=8)), b, trust=_bounded(2, "receipt-bound-2"))


@case("resume", "abandoned_head_inconsistent_with_supplied_head")
def _(cid):
    b, e = _resume_bundle()
    _cons_member(b, 7)
    p = "%s/auditor-abandoned-head-size-7.note" % cdir(cid)
    ab = signed_note(ORIGIN, 7, ABANDONED_ROOT, [KEY_E])
    return Case("Derives from resume_receipt_valid_exit_3: the auditor holds the validly signed size-7 head that the resume receipt names as abandoned (root not a prefix of the resumed log); consistency.json is the true 7 -> 8 proof. inconsistent_head.", X(1, ["inconsistent_head"], C(verified=8), S(original=8), [e]), b, args=["--consistent-with", p], files={"auditor-abandoned-head-size-7.note": ab})


# ---- group index -----------------------------------------------------------


@case("index", "index_signature_stripped")
def _(cid):
    b = plain(8)
    b.hooks_final.append(lambda f: f.pop("evidence.json.sig"))
    return Case("Derives from %s: evidence.json.sig is not in the bundle. evidence_required_missing." % PLAIN, X(1, ["evidence_required_missing"]), b)


@case("index", "index_modified")
def _(cid):
    b = plain(8)
    def bump(f):
        old = f["evidence.json"]
        m = re.search(rb'"created_at":"[0-9TZ:-]+(\d)Z"', old)
        new = old[: m.start(1)] + (b"0" if m.group(1) != b"0" else b"1") + old[m.end(1) :]
        f["evidence.json"] = new

    b.hooks_final.append(bump)
    return Case("Derives from %s: the last digit of the seconds in created_at in evidence.json is changed (to 0, or to 1 when it was 0); evidence.json.sig is the original. The signature does not cover the bytes shown: signature." % PLAIN, X(1, ["signature"]), b)


@case("index", "member_not_in_index")
def _(cid):
    b = plain(8)
    b.extra["audit-bundle.v1.json"] = jline({"schema_version": "maos.audit-bundle.v1"})
    b.skip_inventory.add("audit-bundle.v1.json")
    return Case("Derives from %s: a member with an allowed name (audit-bundle.v1.json) is in the bundle but not in the signed inventory. format." % PLAIN, X(1, ["format"]), b)


@case("index", "checkpoint_required_but_missing")
def _(cid):
    b = plain(8)
    b.drop.add("checkpoint.note")
    b.no_witness.add("checkpoint.note")
    return Case("Derives from %s: checkpoint.note is not shipped (inventory and witness list re-issued without it, index re-signed); checkpoint_required is true. Nothing is listed or signed to judge a head by: evidence_required_missing, null counts (contract evidence_bundle.index_fields.checkpoint_required, verifier.procedure b6)." % PLAIN, X(1, ["evidence_required_missing"]), b)


@case("index", "envelope_files_not_in_inventory")
def _(cid):
    return Case("The plain passing bundle: fresh Host, ids 1-8, head size 8, one backfill receipt. evidence.json and evidence.json.sig are present and are (as the contract says) not in the inventory, which lists checkpoint.note, receipts.jsonl and rows.jsonl exactly once: they are not 'members not in the signed index'. Exit 0.", PLAIN_X, plain(8))


@case("index", "trust_use_empty")
def _(cid):
    b = plain(8)
    t = use_trust("use-empty", trust_doc(ORIGIN, [TK(KEY_E, []), TK(KEY_M, ["manifest"])]))
    return Case("Derives from %s: a pinned key has use: []. Loading refuses it: exit 2 (contract verifier_trust_file.refused)." % PLAIN, X2("input_unreadable"), b, trust=t)


@case("index", "trust_unknown_field")
def _(cid):
    b = plain(8)
    t = use_trust("key-unknown-field", trust_doc(ORIGIN, [TK(KEY_E, ["checkpoint", "receipt"], extra={"comment": "not a field of maos.verifier-trust.v1"}), TK(KEY_M, ["manifest"])]))
    return Case("Derives from %s: a key entry has an unknown field. Loading refuses it: exit 2 (contract verifier_trust_file.refused)." % PLAIN, X2("input_unreadable"), b, trust=t)


@case("index", "receipt_key_above_bound")
def _(cid):
    b = _two_receipts(key2=KEY_R)
    return Case("Derives from receipt_key_just_inside_bound (passing): the receipt key's valid_through_size is 3 instead of 4 and the scrubbed row sits at leaf index 3: index < bound is required, so index == bound is outside it. key_retired.", X(1, ["key_retired"], C(verified=7, scrubbed=1), S(original=7, erased=1)), b, trust=_bounded(3, "receipt-bound-3"))


@case("index", "receipts_need_one_signature_only")
def _(cid):
    b, r4, rc = scrub_base()
    b.add(rc)
    b.signers = [KEY_E, KEY_F]
    t = use_trust("threshold-two", trust_doc(ORIGIN, _two_keys(), required=2))
    return Case("Derives from scrub_with_receipt under a trust file that requires 2 signatures: the head carries both, the scrub receipt, the backfill receipt and the index carry one (a threshold of 2 applies to heads only). Exit 0.", SCRUB_X, b, trust=t)


# ---- group hostile ---------------------------------------------------------

STRICT = X2("input_unreadable")


def _rows_edit(b, n, fn):
    b.hooks_members.append(lambda m: edit_line(m, "rows.jsonl", n, fn))


def set_raw(line: bytes, key: str, raw: bytes) -> bytes:
    """Replace the raw JSON text of the (integer) value of `"key":` in one record line."""
    k = b'"%s":' % key.encode()
    a = line.index(k) + len(k)
    e = a
    while line[e : e + 1] not in (b",", b"}"):
        e += 1
    return line[:a] + raw + line[e:]


def dup_key(line: bytes, key: str) -> bytes:
    """Write `"key":value` twice in a row."""
    k = b'"%s":' % key.encode()
    a = line.index(k)
    e = a + len(k)
    while line[e : e + 1] not in (b",", b"}"):
        e += 1
    return line[:e] + b"," + line[a:e] + line[e:]


@case("hostile", "json_duplicate_keys")
def _(cid):
    b = plain(8)
    _rows_edit(b, 1, lambda l: dup_key(l, "kind"))
    return Case("Derives from %s: the record of id 2 has the key kind twice (index re-signed). The strict loader refuses duplicate keys: input_unreadable, exit 2." % PLAIN, STRICT, b)


@case("hostile", "json_nan")
def _(cid):
    b = plain(8)
    _rows_edit(b, 2, lambda l: set_raw(l, "spirit_pid", b"NaN"))
    return Case("Derives from %s: spirit_pid of id 3 is the token NaN. input_unreadable, exit 2." % PLAIN, STRICT, b)


@case("hostile", "json_float_where_integer")
def _(cid):
    b = plain(8)
    _rows_edit(b, 3, lambda l: set_raw(l, "spirit_pid", b"4101.0"))
    return Case("Derives from %s: spirit_pid of id 4 is 4101.0 (a float). input_unreadable, exit 2." % PLAIN, STRICT, b)


@case("hostile", "bool_as_integer")
def _(cid):
    b = plain(8)
    _rows_edit(b, 4, lambda l: set_raw(l, "boot_nonce", b"true"))
    return Case("Derives from %s: boot_nonce of id 5 is the boolean true. input_unreadable, exit 2." % PLAIN, STRICT, b)


@case("hostile", "deep_nesting")
def _(cid):
    b = plain(8)
    return Case("Derives from %s: the bundle is untouched; the verifier runs with --max-json-depth 3. The trust file (depth 4: object, keys, key object, use list) is the first JSON file over the limit; the bundle's deepest file, evidence.json, has depth 3. input_limit, exit 2 (contract verifier.hostile_input.limit_flags, class_exit.strict_json_failure)." % PLAIN, X2("input_limit"), b, args=["--max-json-depth", "3"])


@case("hostile", "huge_integer")
def _(cid):
    b = plain(8)
    _rows_edit(b, 6, lambda l: set_raw(l, "spirit_pid", b"1234567890123456789012345"))
    return Case("Derives from %s: spirit_pid of id 7 has 25 digits (limit 20). input_limit, exit 2." % PLAIN, X2("input_limit"), b)


def _noncanonical_b64(s: str) -> str:
    alpha = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
    pad = len(s) - len(s.rstrip("="))
    assert pad in (1, 2)
    v = alpha.index(s[-pad - 1])
    unused = 4 if pad == 2 else 2
    assert v & ((1 << unused) - 1) == 0
    out = s[: -pad - 1] + alpha[v | 1] + s[-pad:]
    assert base64.b64decode(out) == base64.b64decode(s) and b64(base64.b64decode(out)) != out
    return out


@case("hostile", "base64_noncanonical")
def _(cid):
    b = plain(8)
    n = next(i for i in range(1, 9) if len(std_row(i).payload[1]) % 3)
    good = b64(std_row(n).payload[1])

    def edit(recs):
        assert recs[n - 1]["payload"] == good
        recs[n - 1]["payload"] = _noncanonical_b64(good)

    b.hooks_records.append(edit)
    return Case("Derives from %s: the payload of id %d is base64 with non-zero unused trailing bits (decodes to the same bytes but does not re-encode to the same text). format." % (PLAIN, n), X(1, ["format"], C(verified=7, failed=1), S(original=7)), b)


@case("hostile", "hex_uppercase")
def _(cid):
    b = plain(8)
    b.hooks_records.append(lambda recs: recs[4].update(salt=recs[4]["salt"].upper()))
    return Case("Derives from %s: the salt of id 5 is written in uppercase hex. format." % PLAIN, X(1, ["format"], C(verified=7, failed=1), S(original=7)), b)


def export_members(files):
    """verifier.hostile_input.tar_written_by_the_export: evidence.json, evidence.json.sig, then the inventory order."""
    rest = sorted((n for n in files if n not in ENVELOPE), key=lambda n: n.encode())
    return [(n, files[n]) for n in list(ENVELOPE) + rest]


def _plain_tar(extra_members=(), flags=None, links=None, trailing=b"", skip=()):
    b = plain(8)
    files = b.build()
    ms = [(n, d) for n, d in export_members(files) if n not in skip]
    ms += list(extra_members)
    return tar_bytes(ms, flags, links, trailing), b


@case("hostile", "tar_duplicate_member")
def _(cid):
    data, b = _plain_tar(extra_members=[("rows.jsonl", plain(8).build()["rows.jsonl"])])
    return Case("Derives from %s, shipped as a .tar: rows.jsonl appears twice (identical bytes). Member names must be unique: input_unreadable, exit 2 (contract verifier.hostile_input.tar)." % PLAIN, STRICT, form="raw:tar", bundle=data)


@case("hostile", "tar_symlink")
def _(cid):
    b = plain(8)
    b.extra["earlier.note"] = b""
    files = b.build()
    data = tar_bytes(export_members(files), {"earlier.note": b"2"}, {"earlier.note": "/etc/passwd"})
    return Case("Derives from %s, shipped as a .tar: the member earlier.note (an allowed name, listed in the inventory as empty) is a symbolic link to /etc/passwd. Regular files only: input_unreadable, exit 2 (contract verifier.hostile_input.tar)." % PLAIN, STRICT, form="raw:tar", bundle=data)


@case("hostile", "tar_dotdot")
def _(cid):
    data, b = _plain_tar(extra_members=[("../escape.txt", b"outside\n")])
    return Case("Derives from %s, shipped as a .tar: one extra member is named ../escape.txt. input_unreadable, exit 2 (contract verifier.hostile_input.tar)." % PLAIN, STRICT, form="raw:tar", bundle=data)


@case("hostile", "tar_trailing_data")
def _(cid):
    data, b = _plain_tar(trailing=b"trailing garbage after the end-of-archive blocks\n".ljust(512, b"\x01"))
    return Case("Derives from %s, shipped as a .tar: 512 non-zero bytes follow the two zero blocks that end the archive. input_unreadable, exit 2 (contract verifier.hostile_input.tar)." % PLAIN, STRICT, form="raw:tar", bundle=data)


@case("hostile", "gzip_multi_member")
def _(cid):
    data, b = _plain_tar()
    cut = 512 * 7 + 100
    gz = gzip_member(data[:cut]) + gzip_member(data[cut:])
    return Case("Derives from %s as a .tar.gz: the tar stream is split across two concatenated gzip members. No multi-member gzip: input_unreadable, exit 2 (contract verifier.hostile_input.tar)." % PLAIN, STRICT, form="raw:tar.gz", bundle=gz)


@case("hostile", "line_too_long")
def _(cid):
    items = [row_item(std_row(i)) for i in range(1, 9)]
    items[3] = row_item(std_row(4, payload=BLOB(sha(b"filler").hex().encode() * 40)))  # 2560-byte BLOB: a ~3.4 KB line
    return Case("Derives from %s: the record of id 4 carries a 2560-byte payload (a line of about 3.4 KB, the others stay under 800 bytes), run with --max-line-bytes 2048 (contract verifier.hostile_input.limit_flags). input_limit, exit 2." % PLAIN, X2("input_limit"), Bundle(items), args=["--max-line-bytes", "2048"])


@case("hostile", "oversize_total")
def _(cid):
    data, b = _plain_tar()
    return Case("Derives from %s as a .tar.gz of about 8 KB of members, run with --max-total-bytes 4096 (contract verifier.hostile_input.limit_flags). input_limit, exit 2." % PLAIN, X2("input_limit"), form="raw:tar.gz", bundle=gzip_member(data), args=["--max-total-bytes", "4096"])


@case("hostile", "truncated_rows")
def _(cid):
    b = plain(8)

    def cut(m):
        m["rows.jsonl"] = m["rows.jsonl"][:-300]

    b.hooks_members.append(cut)
    return Case("Derives from %s: rows.jsonl ends 300 bytes early, in the middle of the record of id 8 (no closing brace, no LF); the index is re-signed over the shortened file. Text that is not JSON: input_unreadable, exit 2 (contract encodings.json_lines.form)." % PLAIN, STRICT, b)


@case("hostile", "unknown_record_kind")
def _(cid):
    b = plain(8)
    b.hooks_members.append(lambda m: m.update({"rows.jsonl": m["rows.jsonl"] + jline({"t": "bogus", "index": 8})}))
    return Case("Derives from %s: one extra record after the last row has t = bogus (at index 8, so every head position stays accounted). unknown_kind: format." % PLAIN, X(1, ["format"], C(verified=8), S(original=8)), b)


@case("hostile", "unparsable_index")
def _(cid):
    b = plain(8)
    b.hooks_final.append(lambda f: f.update(_bad_index(f, b)))
    return Case("Derives from %s: evidence.json is the text 'this is not JSON' and evidence.json.sig signs exactly those bytes. input_unreadable, exit 2." % PLAIN, STRICT, b)


def _bad_index(f, b):
    ev = b"this is not JSON\n"
    sig = b.index_key.sign(b"maos.evidence-index.v1\n" + sha(ev))
    return {"evidence.json": ev, "evidence.json.sig": jline({"key_id": b.index_key.key_id, "signature": sig.hex()})}


@case("hostile", "lone_surrogate")
def _(cid):
    b = plain(8)
    _rows_edit(b, 5, lambda l: l.replace(b'"intent":"task.complete"', b'"intent":"task.\\ud800complete"', 1))
    return Case("Derives from %s: the intent of id 6 holds the escape \\ud800 (a lone surrogate). input_unreadable, exit 2." % PLAIN, STRICT, b)


# ---- group tail ------------------------------------------------------------


def tail_items(head_ids, tail_ids):
    """Rows appended after the head was signed: dated after it (the head is signed a minute after the latest covered row) and before the export."""
    head = max(std_row(i).timestamp_ns[1] for i in head_ids) + 60_000_000_000
    return [row_item(std_row(i, at=head + (k + 1) * 1_000_000_000)) for k, i in enumerate(tail_ids)]


@case("tail", "rows_past_head_counted_apart")
def _(cid):
    b = Bundle([row_item(std_row(i)) for i in range(1, 9)] + tail_items(range(1, 9), (9, 10)), head_size=8)
    return Case("Derives from %s: rows.jsonl also holds the honest records of ids 9-10 at leaf indexes 8-9, at or above head size 8 (rows appended after the head was signed). Counted apart as tail; no failure. Exit 0." % PLAIN, X(0, counts=C(verified=8, tail=2), states=S(original=8)), b)


# ---- group crypto -----------------------------------------------------------


def _rfc6962():
    msgs = [b"", b"\x00", b"\x10", b" !", b"01", b"@ABC", b"PQRSTUVW", b"`abcdefghijklmno"]
    lh = [sha(b"\x00" + m) for m in msgs]
    roots = [{"size": n, "root": mth(lh[:n]).hex()} for n in range(0, 9)]
    inc, con = [], []
    for n in range(1, 9):
        for i in range(n):
            path = inclusion_path(i, lh[:n])
            assert verify_inclusion(i, n, lh[i], path, mth(lh[:n]))
            inc.append({"index": i, "size": n, "path": [h.hex() for h in path]})
    for n in range(1, 9):
        for m in range(1, n + 1):
            proof = consistency_proof(m, lh[:n])
            assert verify_consistency(m, n, mth(lh[:m]), mth(lh[:n]), proof)
            con.append({"first": m, "second": n, "proof": [h.hex() for h in proof]})
    neg = []
    p = inclusion_path(2, lh[:5])
    neg.append({"kind": "inclusion", "index": 2, "size": 5, "path": [bytes([p[0][0] ^ 1]).hex() + p[0][1:].hex()] + [h.hex() for h in p[1:]], "valid": False})
    neg.append({"kind": "inclusion", "index": 3, "size": 5, "path": [h.hex() for h in p], "valid": False})
    q = consistency_proof(3, lh[:7])
    neg.append({"kind": "consistency", "first": 3, "second": 7, "proof": [h.hex() for h in q[:-1]], "valid": False})
    neg.append({"kind": "consistency", "first": 3, "second": 7, "proof": [h.hex() for h in q] + [h.hex() for h in q[:1]], "valid": False})
    neg.append({"kind": "consistency", "first": 4, "second": 7, "proof": [h.hex() for h in q], "valid": False})
    assert not verify_inclusion(3, 5, lh[2], p, mth(lh[:5]))
    return {
        "schema": "maos-golden-vectors/v1",
        "kind": "rfc6962",
        "rule": "RFC 6962 hashing (leaf 0x00, node 0x01) over SHA-256; inclusion proofs verified as RFC 9162 2.1.3.2 and consistency proofs as 2.1.4.2. Positive vectors: every one holds. Negative vectors (valid false) must be refused.",
        "leaves_hex": [m.hex() for m in msgs],
        "leaf_hashes": [h.hex() for h in lh],
        "roots": roots,
        "inclusion": inc,
        "consistency": con,
        "negative": neg,
    }


@case("crypto", "rfc8032_vectors")
def _(cid):
    return Case("VECTOR SET, not a bundle run: the five vectors of inputs/crypto/ed25519-vectors.json whose id starts with rfc8032/ (RFC 8032 section 7.1 TESTs 1, 2, 3, 1024, SHA(abc)); each states its expected accept or reject. The expected file is the vector-set sentinel (contract verifier.json_verdict.vector_set_sentinel).", VECTOR_SET, None, inputs=[VECTORS_REL])


@case("crypto", "cctv_edge_vectors")
def _(cid):
    return Case("VECTOR SET, not a bundle run: the other 94 vectors of inputs/crypto/ed25519-vectors.json (CCTV and 'Taming the many EdDSAs' edge vectors: non-canonical R and A, s >= L, small order, cofactored-only; bit flips of message, R and s; wrong key and signature lengths). The expected file is the vector-set sentinel (contract verifier.json_verdict.vector_set_sentinel).", VECTOR_SET, None, inputs=[VECTORS_REL])


@case("crypto", "rfc6962_vectors")
def _(cid):
    return Case("VECTOR SET, not a bundle run: inputs/vectors/rfc6962.json holds the Certificate Transparency reference leaves (8) with every root, every inclusion proof and every consistency proof for sizes up to 8 (RFC 6962 hashing, RFC 9162 proofs), plus refused negatives. The expected file is the vector-set sentinel (contract verifier.json_verdict.vector_set_sentinel).", VECTOR_SET, None, files={"inputs/vectors/rfc6962.json": pretty(_rfc6962())}, inputs=["inputs/vectors/rfc6962.json"])


# ---- cases added in contract v1.4.1 (fixture.cases_added_v1_4_1), in the contract's order ---------


def raw_note(text: bytes, signers, blank=True, extra=b""):
    """A note built by hand: `text` is the three signed lines; extra lines are appended as they are."""
    out = text + (b"\n" if blank else b"")
    for k in sorted(signers, key=lambda k: k.pub):
        out += b"\xe2\x80\x94 " + ORIGIN.encode() + b" " + b64(k.id4(ORIGIN) + k.sign(text)).encode() + b"\n"
    return out + extra


def foreign_line(raw: bytes) -> bytes:
    return b"\xe2\x80\x94 witness.example/w1 " + b64(raw).encode() + b"\n"


@case("pass", "pass_as_tar")
def _(cid):
    data = tar_bytes(export_members(plain(8).build()))
    return Case("Derives from %s: the same member bytes shipped as bundle.tar in the form of verifier.hostile_input.tar_written_by_the_export (evidence.json, evidence.json.sig, then the inventory order; mode 0644, ids and times 0). Exit 0." % PLAIN, PLAIN_X, form="raw:tar", bundle=data)


@case("pass", "pass_as_tar_gz")
def _(cid):
    data = gzip_member(tar_bytes(export_members(plain(8).build())))
    return Case("Derives from pass_as_tar: that tar in one gzip member (mtime 0, no file name). Exit 0.", PLAIN_X, form="raw:tar.gz", bundle=data)


@case("signature_and_policy", "trust_origin_other")
def _(cid):
    t = use_trust("origin-other", trust_doc(OTHER_ORIGIN, [TK(KEY_E, ["checkpoint", "receipt"], vkey=KEY_E.vkey(ORIGIN)), TK(KEY_M, ["manifest"], vkey=KEY_M.vkey(ORIGIN))]))
    return Case("Derives from %s: the bundle is untouched; the trust file origin-other.json is standard.json with only origin changed to %s (the vkeys keep their names). origin_mismatch at the index (verifier.procedure b3)." % (PLAIN, OTHER_ORIGIN), X(1, ["origin_mismatch"]), plain(8), trust=t)


@case("signature_and_policy", "head_signed_by_receipt_only_key")
def _(cid):
    t = use_trust("head-key-receipt-only", trust_doc(ORIGIN, [TK(KEY_E, ["receipt"]), TK(KEY_F, ["checkpoint"]), TK(KEY_M, ["manifest"])]))
    return Case("Derives from %s: the bundle is untouched; the trust file head-key-receipt-only.json pins the bundle's signing key with use [receipt] only and a second key, which signs nothing, with use [checkpoint]. The head line matches no checkpoint key: key_unknown." % PLAIN, X(1, ["key_unknown"]), plain(8), trust=t)


@case("signature_and_policy", "manifest_key_wrong_use")
def _(cid):
    t = use_trust("manifest-key-receipt-use", trust_doc(ORIGIN, [TK(KEY_E, ["checkpoint", "receipt"]), TK(KEY_M, ["receipt"]), TK(KEY_F, ["manifest"])]))
    lay = layout(RER)
    return Case("Derives from retained_expired_retained: the bundle is untouched; the trust file manifest-key-receipt-use.json pins the manifest's signing key with use [receipt] only and another key, which signs nothing, with use [manifest]. The manifest has no valid signature under a manifest key: expiry_unrecorded.", X(1, ["expiry_unrecorded"], C(verified=3, unaccounted=7), S(original=3)), lay.apply(Bundle([])), trust=t)


@case("signature_and_policy", "failed_head_reports_no_row_class")
def _(cid):
    b = plain(8)

    def flip(lines, text):
        pub, i4, sig = lines[0]
        bad = bytearray(sig)
        bad[5] ^= 0x01
        lines[0] = (pub, i4, bytes(bad))

    b.hooks_note.append(flip)
    b.hooks_records.append(lambda recs: recs[0].update(intent=recs[0]["intent"][:-1] + "f"))
    return Case("Derives from %s with two faults on purpose: one bit of the head signature is flipped (index re-issued over the changed note) and one byte of intent is changed on the salt record of id 1 with its original leaf. The run ends at the head: signature alone, no row class, null counts." % PLAIN, X(1, ["signature"]), b)


@case("signature_and_policy", "note_size_leading_zero")
def _(cid):
    b = plain(8)
    b.hooks_members.append(lambda m: m.update({"checkpoint.note": raw_note(("%s\n08\n%s\n" % (ORIGIN, b64(b.root))).encode(), [KEY_E])}))
    return Case("Derives from %s: the size line reads 08; the note is signed over that text; the index is re-issued over the note. format." % PLAIN, X(1, ["format"]), b)


@case("signature_and_policy", "note_missing_blank_line")
def _(cid):
    b = plain(8)
    b.hooks_members.append(lambda m: m.update({"checkpoint.note": raw_note(note_text(ORIGIN, 8, b.root), [KEY_E], blank=False)}))
    return Case("Derives from %s: the empty line between the root line and the signature line is removed; the signature is valid over the three body lines; the index is re-issued. format." % PLAIN, X(1, ["format"]), b)


@case("signature_and_policy", "note_duplicate_signature_line")
def _(cid):
    b = plain(8)
    b.hooks_note.append(lambda lines, text: lines.append(lines[0]))
    t = use_trust("threshold-two", trust_doc(ORIGIN, _two_keys(), required=2))
    return Case("Derives from threshold_two_with_two_keys: the note carries the first key's valid signature line twice and no line of the second key; the index is re-issued. A key counts once: policy_threshold.", X(1, ["policy_threshold"]), b, trust=t)


@case("signature_and_policy", "note_unknown_signer_line_ignored")
def _(cid):
    b = plain(8)
    b.hooks_members.append(lambda m: m.update({"checkpoint.note": m["checkpoint.note"] + foreign_line(bytes(range(76)))}))
    return Case("Derives from %s: one more signature line follows the valid one: name witness.example/w1, base64 of 76 fixed bytes (a 4-byte hint and 72 bytes); the index is re-issued. A signer the trust file does not know is ignored. Exit 0." % PLAIN, PLAIN_X, b)


@case("signature_and_policy", "note_malformed_signature_line")
def _(cid):
    b = plain(8)
    b.hooks_members.append(lambda m: m.update({"checkpoint.note": m["checkpoint.note"] + foreign_line(b"\x00\x00\x00")}))
    return Case("Derives from %s: one more signature line follows the valid one: name witness.example/w1 and the base64 text AAAA (3 bytes, less than a hint and one byte); the index is re-issued. format." % PLAIN, X(1, ["format"]), b)


CV1_PREIMAGE = '{"after_rowid":1,"content_digest":"e66d1d875302e4dcd119f80a0e9b55f8349eae91acf254209c85cc4f0187a6c3","file":"0000000001.sqlite","file_sha256":"80edc8274fbbad61f27d92f5ccc34d6b4d18d683047664ced40fe673ce0680f4","first_rowid":2,"host":"golden-host","last_rowid":8,"max_timestamp_ns":1700000002000000352,"merkle_root":"3cb44fe2e714e617735fbd74c8a0ca1e9f27b23a8d52dd1f9b6484f0ff632ebb","min_timestamp_ns":1700000000500000838,"row_count":7,"schema_version":"maos.audit-segment.v1","seq":1}'
CV1_DIGEST = "45ea19c62b725e9c0b01b426e190f08abef7363716bae1f4342bcd1bbcdad7cb"
CV2_PREIMAGE = '{"after_rowid":1,"content_digest":"0000000000000000000000000000000000000000000000000000000000000004","file":"0000000002.sqlite","file_sha256":"0000000000000000000000000000000000000000000000000000000000000005","first_rowid":2,"host":"golden-host","last_rowid":8,"max_timestamp_ns":1700000002000000352,"merkle_root":"0000000000000000000000000000000000000000000000000000000000000003","min_timestamp_ns":1700000000500000838,"prev_manifest_sha256":"0000000000000000000000000000000000000000000000000000000000000002","region":"eu-central","row_count":7,"schema_version":"maos.audit-segment.v1","scrubbed_frame_ids":["000102030405060708090a0b0c0d0e0f"],"seq":2,"supersedes":["0000000000000000000000000000000000000000000000000000000000000001"]}'
CV2_DIGEST = "8e39cd05d7cc24c0f6e6dc5feaf759394a42c08af2cd481d00d921e2779f8a6d"


def _manifest_vectors():
    text1 = layout(RER).manifests["manifests/0000000001.manifest.json"].decode("utf-8")
    m1 = json.loads(text1)
    pre1 = manifest_preimage(m1)
    assert pre1.decode() == CV1_PREIMAGE and sha(pre1).hex() == CV1_DIGEST
    d2 = json.loads(CV2_PREIMAGE)
    m2 = {k: d2[k] for k in reversed(list(d2))}  # keys in the reverse order, plus an unknown key
    m2["x_unknown"] = {"n": 1}
    pre2 = manifest_preimage(m2)
    assert pre2.decode() == CV2_PREIMAGE and sha(pre2).hex() == CV2_DIGEST
    m3 = dict(m1)
    m3.update(prev_manifest_sha256=None, region=None, supersedes=[], scrubbed_frame_ids=[])
    assert manifest_preimage(m3) == pre1
    wrong4 = ("{" + ",".join(jstr(k) + ":" + canon(m1[k]) for k in sorted(m1)) + "}").encode()  # keeps signature_block and signatures
    order = ["schema_version", "seq", "file", "after_rowid", "first_rowid", "last_rowid", "row_count", "min_timestamp_ns", "max_timestamp_ns", "file_sha256", "content_digest", "merkle_root", "prev_manifest_sha256", "supersedes", "scrubbed_frame_ids", "region", "host"]
    wrong5 = ("{" + ",".join(jstr(k) + ":" + canon(m1[k]) for k in order if k in m1) + "}").encode()  # declaration order
    m6 = dict(m1)
    m6["supersedes"] = None
    sig_digest = bytes.fromhex(m1["signature_block"]["signature"])
    vectors = [
        {"id": "check-vector-1", "kind": "projection", "manifest": text1, "preimage": CV1_PREIMAGE, "digest": CV1_DIGEST, "note": "SYNTHETIC ORACLE: the manifest of retained_expired_retained. Its file_sha256, content_digest and merkle_root are hashes of labels, not of a real segment; the contract fixes these values, and a Host producer is not expected to reproduce them"},
        {"id": "check-vector-2", "kind": "projection", "manifest": json.dumps(m2, indent=2, ensure_ascii=False), "preimage": CV2_PREIMAGE, "digest": CV2_DIGEST, "note": "every optional field present; keys in reverse order; unknown key x_unknown"},
        {"id": "null-and-empty-optionals", "kind": "projection", "manifest": json.dumps(m3, indent=2, ensure_ascii=False), "preimage": CV1_PREIMAGE, "digest": CV1_DIGEST, "note": "vector 1 with prev_manifest_sha256 null, region null, supersedes [] and scrubbed_frame_ids []: same preimage"},
        {"id": "signature-fields-kept", "kind": "wrong_projection", "manifest": text1, "wrong_preimage": wrong4.decode(), "wrong_digest": sha(wrong4).hex(), "public_key": KEY_M.pub.hex(), "signature": m1["signature_block"]["signature"], "note": "a preimage that keeps signature_block and signatures is not the projection; the signature does not verify over its digest"},
        {"id": "declaration-order", "kind": "wrong_projection", "manifest": text1, "wrong_preimage": wrong5.decode(), "wrong_digest": sha(wrong5).hex(), "public_key": KEY_M.pub.hex(), "signature": m1["signature_block"]["signature"], "note": "keys in struct declaration order are not the projection; the signature does not verify over its digest"},
        {"id": "supersedes-null", "kind": "not_a_manifest", "manifest": json.dumps(m6, indent=2, ensure_ascii=False), "reason": "supersedes is null, not a list: no v1 manifest"},
        {"id": "signature-over-preimage", "kind": "signature_message", "public_key": KEY_M.pub.hex(), "preimage": CV1_PREIMAGE, "digest": CV1_DIGEST, "signature_over_digest": sig_digest.hex(), "signature_over_preimage": KEY_M.sign(pre1).hex(), "verifies": {"signature_over_digest_on_digest": True, "signature_over_preimage_on_digest": False}, "note": "the signed message is the 32 raw digest bytes, not the preimage"},
    ]
    assert ed_verify(KEY_M.pub, sha(pre1), sig_digest) and not ed_verify(KEY_M.pub, sha(pre1), KEY_M.sign(pre1))
    return {
        "schema": "maos-golden-vectors/v1",
        "kind": "manifest_projection",
        "rule": "signature_list.segment_manifest.projection: the preimage and digest a verifier must compute from the manifest text, the projections it must not use, a file that is no v1 manifest, and the signed message.",
        "vectors": vectors,
    }


@case("signature_and_policy", "manifest_projection_vectors")
def _(cid):
    return Case("VECTOR SET, not a bundle run: inputs/vectors/manifest-projection.json, the seven vectors of signature_list.segment_manifest.projection.vector_set_required (both check vectors, null and empty optionals, two wrong projections, a file that is no v1 manifest, the signed message). Expected file: the vector-set sentinel.", VECTOR_SET, None, files={"inputs/vectors/manifest-projection.json": pretty(_manifest_vectors())}, inputs=["inputs/vectors/manifest-projection.json"])


@case("tree", "commitment_check_vector_pc")
def _(cid):
    return Case("Derives from commitment_check_vector: the vector row as a pc record with its scrub receipt (signed_at_size 2); the record line and the receipt body are byte-equal to leaf_and_tree.check_vector. Exit 3: scrubbed, erased.", X(3, counts=C(scrubbed=1, gap=1), states=S(erased=1)), _check_bundle(True))


@case("tree", "text_hex_valid_utf8_in_text_column")
def _(cid):
    b = plain(8)
    b.hooks_records.append(lambda recs: recs[1].update(intent={"text_hex": b"task.complete".hex()}))
    return Case("Derives from %s: the intent of id 2 is shipped as {text_hex} of its valid UTF-8 bytes (a TEXT value has one JSON form); the leaf is the honest one. format." % PLAIN, X(1, ["format"], C(verified=7, failed=1), S(original=7)), b)


@case("tree", "row_leaf_wrong_length")
def _(cid):
    b = plain(8)
    b.hooks_records.append(lambda recs: recs[2].update(leaf=recs[2]["leaf"][:-2]))
    return Case("Derives from %s: the leaf of id 3 is 62 hex characters (its last byte dropped); the index is re-issued over rows.jsonl. format; no usable leaf, so the root is not recomputed and counts are null." % PLAIN, X(1, ["format"]), b)


@case("accounting", "row_id_skipped")
def _(cid):
    items = [row_item(std_row(i)) for i in (1, 2, 3, 4, 6, 7, 8, 9)]
    return Case("Derives from %s: the rows at leaf indexes 4 to 7 carry ids 6 to 9 (there is no id 5); leaves, root, note and index are made over them. The row with id 6 follows id 4: gap_unexplained." % PLAIN, X(1, ["gap_unexplained"], C(verified=7, failed=1), S(original=7)), Bundle(items))


@case("accounting", "row_id_duplicated")
def _(cid):
    items = [row_item(std_row(i)) for i in (1, 2, 3, 4)] + [row_item(std_row(4, v=2))] + [row_item(std_row(i)) for i in (5, 6, 7)]
    return Case("Derives from %s: the rows at leaf indexes 3 and 4 both carry id 4 (different frame ids), the rows at 5 to 7 carry ids 5 to 7; leaves, root, note and index are made over them. The second id 4 is at or below its predecessor: format." % PLAIN, X(1, ["format"], C(verified=7, failed=1), S(original=7)), Bundle(items))


@case("accounting", "row_id_skipped_after_range")
def _(cid):
    lay = layout([("rows", [1]), ("range", range(2, 9)), ("rows", [10, 11])])
    return Case("Derives from retained_expired_retained: the rows at leaf indexes 8 and 9 carry ids 10 and 11 (the range is ids 2 to 8); leaves, root, note and index are made over them. The row with id 10 follows the range's last id 8: gap_unexplained.", X(1, ["gap_unexplained"], C(verified=2, failed=1, expired=7), S(original=2)), lay.apply(Bundle([])))


@case("accounting", "range_first_id_skips")
def _(cid):
    lay = layout([("rows", [1]), ("range", range(3, 10)), ("rows", [10, 11])])
    return Case("Derives from retained_expired_retained: the range record, its expiry receipt and its manifest all say ids 3 to 9 (after 2) and the rows at leaf indexes 8 and 9 carry ids 10 and 11; everything is signed consistently, so only id 2 is missing. The range's first id skips: gap_unexplained, its 7 positions unaccounted.", X(1, ["gap_unexplained"], C(verified=3, unaccounted=7), S(original=3)), lay.apply(Bundle([])))


@case("accounting", "index_backfill_differs_from_receipt")
def _(cid):
    b = plain(8, backfill_count=3)
    b.hooks_index.append(lambda idx: idx.update(backfill={"leaf_count_at_backfill": 0}))
    return Case("Derives from pass_after_backfill_no_gaps_exit_3: backfill.leaf_count_at_backfill in evidence.json is 0 (index re-signed); the backfill receipt still says 3. format; the boundary used is the index's 0, so every row is original.", X(1, ["format"], C(verified=8), S(original=8)), b)


@case("scrub", "scrub_receipt_other_log_id")
def _(cid):
    b, r4, _rc = scrub_base()
    b.add(rcpt_scrub(r4, 1, commitment(r4).hex(), tomb(r4), None, 4, log_id=OTHER_LOG_ID))
    return Case("Derives from scrub_with_receipt: the scrub receipt's log_id is %s; it is validly signed by the pinned receipt key. origin_mismatch for the receipt, which counts for nothing: scrub_unrecorded for the row." % OTHER_LOG_ID.hex(), X(1, ["origin_mismatch", "scrub_unrecorded"], C(verified=7, failed=1), S(original=7)), b)


@case("scrub", "scrub_receipt_ids_of_two_rows")
def _(cid):
    b, r4, _rc = scrub_base()
    mixed = dataclasses.replace(r4, frame_id=std_row(6).frame_id)
    b.add(rcpt_scrub(mixed, 1, commitment(r4).hex(), tomb(r4), None, 4))
    return Case("Derives from scrub_with_receipt: the scrub receipt keeps insertion_id 4, the pc and the replacement_sha256 of the scrubbed row, and its frame_id is that of the row with id 6; re-signed. It joins no record (a join needs both), so id 4 has no receipt: scrub_unrecorded, and the receipt raises nothing.", X(1, ["scrub_unrecorded"], C(verified=7, failed=1), S(original=7)), b)


@case("scrub", "receipt_signed_by_checkpoint_only_key")
def _(cid):
    b, r4, _rc = scrub_base()
    b.add(rcpt_scrub(r4, 1, commitment(r4).hex(), tomb(r4), None, 4, key=KEY_F))
    t = use_trust("second-key-checkpoint-only", trust_doc(ORIGIN, std_keys() + [TK(KEY_F, ["checkpoint"])]))
    return Case("Derives from scrub_with_receipt: the scrub receipt is signed by a second key that the trust file second-key-checkpoint-only.json pins with use [checkpoint] only (standard.json plus that key, required_signatures 1). key_unknown for the receipt, which counts for nothing: scrub_unrecorded.", X(1, ["key_unknown", "scrub_unrecorded"], C(verified=7, failed=1), S(original=7)), b, trust=t)


@case("consistency", "earlier_size_equal_same_root")
def _(cid):
    b = plain(8)
    p = "%s/auditor-head-size-8.note" % cdir(cid)
    return Case("Derives from %s: the auditor supplies a byte copy of the bundle's own checkpoint.note; the bundle has no consistency.json. Equal sizes with equal roots: exit 0." % PLAIN, PLAIN_X, b, args=["--consistent-with", p], files={"auditor-head-size-8.note": signed_note(ORIGIN, 8, mth(_plain_leaves()), [KEY_E])})


@case("index", "envelope_file_listed_in_inventory")
def _(cid):
    b = plain(8)
    size = len(jline({"key_id": "0" * 32, "signature": "0" * 128}))

    def add(idx):
        idx["files"].append({"path": "evidence.json.sig", "sha256": "0" * 64, "bytes": size})
        idx["files"].sort(key=lambda e: e["path"].encode())

    b.hooks_index.append(add)
    return Case("Derives from %s: files also lists evidence.json.sig with its real byte count and 64 zeros as sha256 (a true digest cannot exist: the signature depends on the index); the index is re-signed. A listed envelope file: format, null counts." % PLAIN, X(1, ["format"]), b)


@case("index", "member_changed_after_signing")
def _(cid):
    b = plain(8)
    ts = std_row(3).timestamp_ns[1]

    def edit(files):
        old = b'"timestamp_ns":%d' % ts
        assert files["rows.jsonl"].count(old) == 1
        files["rows.jsonl"] = files["rows.jsonl"].replace(old, b'"timestamp_ns":%d' % (ts + 1))

    b.hooks_final.append(edit)
    return Case("Derives from %s: timestamp_ns of id 3 is one higher in rows.jsonl; evidence.json and evidence.json.sig are left untouched. The signed inventory does not vouch for the bytes shown: signature, null counts." % PLAIN, X(1, ["signature"]), b)


@case("index", "listed_member_absent")
def _(cid):
    b = plain(8)
    b.hooks_final.append(lambda f: f.pop("receipts.jsonl"))
    return Case("Derives from %s: receipts.jsonl is deleted from the bundle; evidence.json and evidence.json.sig are left untouched. A listed member is absent: evidence_required_missing, null counts." % PLAIN, X(1, ["evidence_required_missing"]), b)


@case("index", "index_head_differs_from_note")
def _(cid):
    b = plain(8)
    b.hooks_index.append(lambda idx: idx.update(head_size=7))
    return Case("Derives from %s: head_size in evidence.json is 7 (index re-signed); the note says 8. format, null counts." % PLAIN, X(1, ["format"]), b)


@case("hostile", "rows_final_lf_missing")
def _(cid):
    b = plain(8)
    b.hooks_members.append(lambda m: m.update({"rows.jsonl": m["rows.jsonl"][:-1]}))
    return Case("Derives from %s: the final LF of rows.jsonl is removed (the last record is complete JSON); the index is re-issued. A line not closed by LF: input_unreadable, exit 2." % PLAIN, STRICT, b)


# ---- cases added after the lens review of v1.4.1 (all verdicts follow from rules already in the contract) ----

RER_FAIL = X(1, ["expiry_unrecorded"], C(verified=3, unaccounted=7), S(original=3))


@case("signature_and_policy", "manifest_signatures_empty_list_with_block")
def _(cid):
    lay = layout(RER, opts={1: {"sigmode": "empty_list_block"}})
    return Case("Derives from retained_expired_retained: the manifest carries signatures: [] and a valid signature_block. An empty list is no valid signature and suppresses the fallback to the block (contract signature_list.segment_manifest.verify): expiry_unrecorded.", RER_FAIL, lay.apply(Bundle([])))


@case("signature_and_policy", "manifest_signatures_invalid_with_block")
def _(cid):
    lay = layout(RER, opts={1: {"sigmode": "bad_list_block"}})
    return Case("Derives from retained_expired_retained: the manifest carries a non-empty signatures list whose one entry has a flipped signature, and a valid signature_block. The list takes precedence and holds no valid entry: expiry_unrecorded.", RER_FAIL, lay.apply(Bundle([])))


@case("signature_and_policy", "manifest_signature_block_only")
def _(cid):
    lay = layout(RER, opts={1: {"sigmode": "block_only"}})
    return Case("Derives from retained_expired_retained: the manifest has no signatures key, only the legacy signature_block (valid, pubkey of the pinned manifest key). Exit 0.", RER_X, lay.apply(Bundle([])))


@case("signature_and_policy", "manifest_signatures_list_only")
def _(cid):
    lay = layout(RER, opts={1: {"sigmode": "list_only"}})
    return Case("Derives from retained_expired_retained: the manifest has a valid signatures list (key_id of the pinned manifest key) and no signature_block. Exit 0.", RER_X, lay.apply(Bundle([])))


@case("signature_and_policy", "index_signed_by_key_without_receipt_use")
def _(cid):
    b = plain(8)
    b.index_key = KEY_F
    t = use_trust("second-key-checkpoint-only", trust_doc(ORIGIN, std_keys() + [TK(KEY_F, ["checkpoint"])]))
    return Case("Derives from %s: evidence.json.sig is made by a second key that the trust file second-key-checkpoint-only.json pins with use [checkpoint] only; the head is signed by the pinned key as before. The index needs a receipt-use key: key_unknown at stage b4, null counts." % PLAIN, X(1, ["key_unknown"]), b, trust=t)


@case("signature_and_policy", "index_signer_bound_equal_head_size")
def _(cid):
    b = plain(8)
    b.index_key = KEY_R
    return Case("Derives from %s: the index is signed by a receipt key pinned with valid_through_size 8 (trust file receipt-bound-8.json); head_size 8 <= 8 (contract receipt_key_bound.index_position). Exit 0." % PLAIN, PLAIN_X, b, trust=_bounded(8, "receipt-bound-8"))


@case("signature_and_policy", "index_signer_bound_one_past")
def _(cid):
    b = plain(8)
    b.index_key = KEY_R
    return Case("Derives from index_signer_bound_equal_head_size: the index signer's valid_through_size is 7 (receipt-bound-7.json) and head_size is 8. key_retired at stage b4, null counts.", X(1, ["key_retired"]), b, trust=_bounded(7, "receipt-bound-7"))


@case("accounting", "expiry_receipt_nodes_digest_differs")
def _(cid):
    leaves = [leaf_of(std_row(i)) for i in range(2, 9)]
    fine = [(1, mth(leaves[0:1])), (1, mth(leaves[1:2])), (1, mth(leaves[2:3])), (4, mth(leaves[3:7]))]
    lay = layout(RER, opts={1: {"receipt_nodes": fine}})
    return Case("Derives from retained_expired_retained: the range ships the canonical nodes (they reproduce the head root) but the signed expiry receipt names the nodes_sha256 of another list of nodes (the same leaves split finer). The receipt does not join the range: expiry_unreceipted; the 7 positions are unaccounted.", X(1, ["expiry_unreceipted"], C(verified=3, unaccounted=7), S(original=3)), lay.apply(Bundle([])))


@case("consistency", "earlier_note_bad_signature")
def _(cid):
    b = plain(8)
    _cons_member(b, 5)
    p = "%s/auditor-head-size-5.note" % cdir(cid)
    note = bytearray(_earlier(_plain_leaves(), 5))
    # flip one bit inside the base64 of the signature line (the 4-byte hint stays right)
    i = note.rindex(b" ") + 12
    note[i] = ord("B") if note[i] != ord("B") else ord("C")
    return Case("Derives from consistent_with_supplied_head: the supplied size-5 note is a true prefix, right origin, but its signature is damaged (one base64 character of the signature changed). The note is read like the head: signature, and the supplied note authenticates nothing; counts stay (a supplied note never changes counts).", X(1, ["signature"], C(verified=8), S(original=8)), b, args=["--consistent-with", p], files={"auditor-head-size-5.note": bytes(note)})


@case("consistency", "earlier_smaller_missing_proof")
def _(cid):
    b = plain(8)
    p = "%s/auditor-head-size-5.note" % cdir(cid)
    return Case("Derives from consistent_with_supplied_head: consistency.json is not in the bundle; the supplied size-5 note is a true prefix and authentic. An earlier note smaller than the head needs the proof file: evidence_required_missing (not inconsistent_head).", X(1, ["evidence_required_missing"], C(verified=8), S(original=8)), b, args=["--consistent-with", p], files={"auditor-head-size-5.note": _earlier(_plain_leaves(), 5)})


@case("tail", "tail_row_that_would_fail_below_head")
def _(cid):
    items = [row_item(std_row(i)) for i in range(1, 9)] + tail_items(range(1, 9), (9, 10))
    first = items[8].ts
    items[8] = row_item(std_row(3, v=5, at=first), leaf=sha(b"a leaf that is not this row's"))
    b = Bundle(items, head_size=8)
    return Case("Derives from rows_past_head_counted_apart: of its two tail records the first (leaf index 8, head size 8) now carries id 3 (a descending id) and a leaf that is not its row's, at the same time; below the head it would fail twice. The second tail record is unchanged. A tail row is counted and never judged. Exit 0, tail 2.", X(0, counts=C(verified=8, tail=2), states=S(original=8)), b)


def _export_tar(b):
    return tar_bytes(export_members(b.build()))


@case("hostile", "tar_members_limit")
def _(cid):
    return Case("Derives from pass_as_tar (5 members): run with --max-tar-members 4. input_limit, exit 2.", X2("input_limit"), form="raw:tar", bundle=_export_tar(plain(8)), args=["--max-tar-members", "4"])


@case("hostile", "member_bytes_limit")
def _(cid):
    return Case("Derives from %s: the bundle is untouched; run with --max-member-bytes 2048 (rows.jsonl is about 3.9 KB, no other member is over). input_limit, exit 2." % PLAIN, X2("input_limit"), plain(8), args=["--max-member-bytes", "2048"])


@case("hostile", "integer_digits_limit")
def _(cid):
    return Case("Derives from %s: the bundle is untouched; run with --max-integer-digits 18 (head_signed_at_ns and every timestamp_ns have 19 digits). input_limit, exit 2." % PLAIN, X2("input_limit"), plain(8), args=["--max-integer-digits", "18"])


@case("hostile", "receipts_limit")
def _(cid):
    b, r4, rc = scrub_base()
    b.add(rc)
    return Case("Derives from scrub_with_receipt (two receipts): run with --max-receipts 1. input_limit, exit 2.", X2("input_limit"), b, args=["--max-receipts", "1"])


@case("index", "receipt_key_just_inside_bound")
def _(cid):
    b = _two_receipts(key2=KEY_R)
    return Case("Derives from scrub_with_receipt: a second scrub receipt (seq 2, same pc and replacement, prev linked) is signed by a receipt key pinned with valid_through_size 4 (receipt-bound-4.json); the scrubbed row sits at leaf index 3 < 4, just inside the bound. The passing control of receipt_key_retired_below_leaf_index and receipt_key_above_bound. Exit 0.", SCRUB_X, b, trust=_bounded(4, "receipt-bound-4"))


# A gzip member that is really deflate-compressed (level 9, zlib 1.3.1, once, by Python's zlib; header mtime 0, no file name, XFL 2, OS 3)
# holding the tar of pass_as_tar. It is a fixed literal so that no committed byte depends on the zlib version the generator runs under;
# the generator only decompresses it (decompression is version independent) and checks the result against the tar it builds.
PASS_TAR_GZ_DEFLATE_B64 = (
    "H4sIAAAAAAACA+1a2VIbSRb1s7/CodcBnPtChB+8gUU3ohvbgJieIHJFBaWlpRJCOBwxHzGfMt8xHzFfMqckbGEsa+iebjqih4yQ"
    "qqglMyvPPeeeWyJdFDH1Qto4G/V7j36fRtCUELMt2u0tFYJ/2p8fp0Qw8egJeXQPbTyq3BDDP/r/bB8ao9BJXdfYbHRdf7SRruNh"
    "3Y97sUwbF7Sx1ugPi9Oid33J06rsnz69oE+BHGWMcyGkVEprY6x1zvsQYkwpZ9zYSS6ejIqr1Ng0138N+/0KPbmUgydExGS4dFwR"
    "y51IIkdhtBKa8GSUtpGrnAMNGIUanohnmobIiFaLzk97KZ646qQ3amxSPQ8hxeZbLtlaIxdlwrm/fmgMXNXB2HjgcD7oF71qo9ev"
    "EroadRyTCqdYCpYozkQ9ns2CJU1y4lZpTygmaEU2KSctorKRRIGt0JitdVlqyhz68tOqHo5x/XHt85DDFFIxqEYzmpU3R7Qxy4BH"
    "ltqmbIUShDNCsaM0V9yKFFXUluroWYiaWS999tZk7wQVnNnFiIKomyP2J0tG05FkKqnLLEqsKsWoLkfplTBJUBmo84RnyVhg6D8R"
    "y3IIlFsWXKI6iBujMW0+/m3txmKeDNPP42KYYmOzGo7TWmNSVL00mi/9bKGXLn3lqjGuqa94ki6rNOy5spw+ub4ZvdWjeBfOgWPZ"
    "2PzQKJPLJ6E/xoiAfXGGfMRshslVs3iowSSMr1O6TsU7xjapACbHGHEw7MdxSMOTizQcFf06rk/7JaJ+PReX1XiY1k9TLw1d1R+u"
    "08bHx39q/qeb+r8BNt2//hOm5S39p6D4g/7fj/6fp+lJEWtuJsUU8YHlLIhP3isXvadWOskF46EmK9TW1RSppYRnl5NxSqqsg3FR"
    "UBYjN5k75QwRVBlPbLYQSMYyE8lznaGpJqcUNAvBCWWsk8RLTlJ0InrHIaSJU8ifCEFQp6wm0kUtdXaGBhIipJ86aSLxf3Zm3k+7"
    "Jch/hP9Dlr7Nf6CsHvh/H+0XObrH5vHwYjp50VKvDs/aO3vn8gfajOfhldpOsXXx9MXkbLf9w+mo96bVfNN+9vjxv//+jye/aIQn"
    "7avT764iKZu+811s/vx979LvW/nzd6fy6QHh+r3en2yl6eszXR38SLe2rorWDh82J7vPBd17Wdp9uRPHB2cH/Zee/eXgcOd9t/38"
    "zTjQ/O757rMHvfi6fWlM/5D6D25d3ea/4g/8v6f8X00HdTr/7KNhtvtx+qkevI6PjU+nURD+1AOZYRme/Tcy48KlVv0Z+al36gaj"
    "k3lZ8ixxT4IQDFUNaj0qUJL4LAJ6Uyh1GCoNh+IkoTay3nIB42CltdRrI5k3Uv7UW1SBdbFZ94/H+LXGRlBjaebKGpz3RPPgjONM"
    "mZAozsWMos9oy7zVUnFUgc5yEyJlJqJWCwqdusBToIrC3OgUJQo5uBuUjYZS47QTDsWepgbz0qj1gqGeqshyjNESea/GZlEm/n5j"
    "rOY/JUx9xX9C+QP/74n/85cFIEHRi+kSdTT2QBu61shD100zDn1odOpTDUKNDzlJZTLimDnGiNOR0uCVsiKjWF9rVEU3YVG7gy9e"
    "yaDMk/W3pRZ0GxTDojoZ1F0LSmitOf3qpNdHJVq/WgB5MZnGpl68e+L1dPrdk+tbZ8T2qarfuFT9L47iSHAD54uyqKYnVf889RYP"
    "AI557RPRERbTe6mdNcEKR0wMUiaqmJfSZUdC5sHLwLDHojTeOM8JDfUDwiynXr1si2E2it4FBqqH7g+HqXRV0e/NptMbl+VaY+Cm"
    "Zd/Vs0vTnYvwsqma3eOB334/Dt2DzvHL5qjZe9GJ26fFXrEz9ny/DFNLPNvvpLeymp3v2mHzbEBC76D8/uUOa571L/OPz55hyFpl"
    "0bOE7NigWLBGR6Uki44oDeGk0rFkZdYG6pyTJ9BW5120zLikoYKou6SpX6mNXFk/V7Q+a4rnZ1Q76B4UDzKfOCoxTtABFGpJ3NB5"
    "3LCVcVO/UyPME2NyNsCA5miUNKviZhY2xHDzVdywb8UNXcQNXRI3p67bXRI4rhx03NLomYP4GffKjc43Qr87KFO1DPPZBeuscQv3"
    "6fFRi/o3P84wboe9i9h9fyr6L9819w7HZ3tvVad4VfR2dovl+HIXMmPGkJBCTIy5gIWsX0cGo6KwUVpZ/5FYYBoBzZFUtLCZZpoC"
    "wJcLfLllCIgUtSFJ8xhpMFlQbpHGHcuaLMeXzfHlK/F1SPzEBKIod1xrnjk+NqzCV8v5t/4KX/JNfO1qYbijKNyCtSxyCtNQpo0Z"
    "ZktwvY3oVdgup+5ohmj/+PBy5Kf08zGg2DnepoP4Zr8Eg1V8s0OP306KWDTV7hG5gSwjSP+wOUw6p0FjiBBMgkzJ0ZgAoIF7YQwG"
    "gTiYLSK8lpR46XGQw3KkG8yFWYnBgbtgmvIhGUeZjYDDJ6k5XY4snyMrViLrk+E5cZ0QWVFIrznXodaCbyJLr+29VndXfLKauf/6"
    "Zyqr/5m6blT7vWUA1wfWMWdxG2nSPmpBf/sF9Jq5wwPeLIAk61zUxyb6cjxR5hu8FQoKB3fMgaNVtU0UMJh17kHahLHkhJmap8bT"
    "6KiULCfQmRIOyYvJkgW6SnFtPSIDokyjQZ6yNjMArpWzAnGwFF0xR1euRBeyISlygcC3gieNhohs8yp05/kcqnN3Xbar0f2E4i1w"
    "P8n1t7N6zEjqQmVjPJKJ5dzZZD1hzlIdOFXKIfM5cMYJqBOLGSlR1wyKMO7SkC+yetHLaTh7Jx7crB66Q0qfhK5FWCBtF3Vqv7xo"
    "s63RLES27fD4UF7VYbH76j3SfLvYO9uyi/AAepJCzpHiWJBEQeMpAsZaXxOX+zpuUB5lnqDWVhAUSMbbyKLIiUSmF+EhEGBUJe2c"
    "scL7GET9u02AxXHJGK6Wh4ech4daGR4Rs0yZY+mCZgLFTHAwBSvDY562JRW/QNZXh8dyu/cbZ221KmufeybLGlYPmFvFUi2H0voA"
    "mVQ6s6SjAafB2mBJCgCUBQgnBSJW0ExottEGGEykTFDQmngjS2uuAtXcUFhtgkQK8wUQea4dqyKSLYdTzeHUK+FMEbW0iiYx57Ki"
    "JImMwFmp5fMsLTi/u5az3yVLh/6o2vzM0XVXVcPCj2sU70bVqzbrlP5wK8fuwTSw8qLGcndG1bIC1qR9SCdHbE7Z1tXzye6r2Qf7"
    "72f7rVe7V1D66zy/n7E9x7Vk993zSxz/phT4Q3t+fDip46j6/t3rYn5tOW6zctKuj/dGhWPluPYKzXKnRLiMMMfz+t7wZmfgu61B"
    "2N4aHbHZeMUx26r84esiw1O0j/YJ+iri0f4AMZpxLw3dVllfF/nOIG4f5Li9NT1mB+SIv5h63pF1v7fvazM7Pu6WmKc8O35bz/9A"
    "tA9bpL72uF4fSJk7tOMwbao6K3pWlb7Xyu5QQNZeT3bfLiTvCHOIeJbWqy37ZUbMzkfltWFcchK9MxnfFmIlI4PcsWQYgYoHRwis"
    "S/3bkI4ppEhydkmKG35Hm9o0oZRDVUFjsC7izky0Sx7+VrjlHNFzjpiVHMkQX3joQAJycxCSK28gyis4cvOfDu6aEcmvyojXSvhb"
    "uR3zbbfDDxBjW4jz1mfd23u5TPcCKnsmKHyOh31FMW09LIyDrw8ci8chNFhVJhXyB2Wa+xlkjCcvPCRNLDBFEe5J9kwEyJxzHFHh"
    "oDsKKU8qlcTDD38P7aE9tIf2G7T/AEAAAzEAKgAA"
)


@case("pass", "pass_as_tar_gz_deflate")
def _(cid):
    import gzip

    tar = tar_bytes(export_members(plain(8).build()))
    data = base64.b64decode("".join(PASS_TAR_GZ_DEFLATE_B64))
    assert gzip.decompress(data) == tar, "the deflate literal no longer holds the tar of pass_as_tar: regenerate it (see the comment above)"
    return Case("Derives from pass_as_tar_gz: the same tar in one gzip member whose deflate stream is really compressed (not stored blocks); the member is a fixed literal (zlib 1.3.1, level 9, noted in generate.py). Exit 0.", PLAIN_X, form="raw:tar.gz", bundle=data)


# ---- cases of contract v1.5.1 (cases_added_v1_5_1) ---------------------------
# Defined last: inside a group the manifest lists cases in definition order, so the earlier cases keep their place.


def _loose_json_lines(members):
    """rows.jsonl and receipts.jsonl as a producer would not write them but any JSON reader accepts: ensure_ascii escapes,
    ', ' and ': ' separators, every solidus escaped, CR before each LF.  Values, signatures and heads are unchanged."""
    for name in ("rows.jsonl", "receipts.jsonl"):
        out = b""
        for line in members[name].split(b"\n")[:-1]:
            text = json.dumps(json.loads(line.decode("utf-8")), ensure_ascii=True, separators=(", ", ": "))
            out += text.replace("/", "\\/").encode("ascii") + b"\r\n"
        members[name] = out


@case("pass", "rows_jsonl_white_space_and_escapes")
def _(cid):
    b = plain(8)
    b.hooks_members.append(_loose_json_lines)
    return Case(
        "Derives from %s: rows.jsonl and receipts.jsonl are rewritten as json.dumps(ensure_ascii=True, separators=(', ', ': ')) with every solidus in a string escaped as \\/ and a CR before each LF; keys, values, leaves, receipts, signatures and heads are unchanged; the index is re-issued over the new bytes. "
        "The verifier reads JSON, not the producer's byte form (contract encodings.json_lines.verifier_reading). Exit 0." % PLAIN,
        PLAIN_X,
        b,
    )


@case("pass", "range_two_receipts_bad_then_good")
def _(cid):
    lay = layout(RER)
    r = lay.ranges[0]
    good = r["receipt"]
    other = rcpt_expiry(2, 1, 2, 8, 7, 1, sha(b"a manifest no member of this bundle carries"), r["nodes"], KEEP_DAYS, good.at, 8)
    other.sort = (0,)  # before the genuine receipt in receipts.jsonl
    lay.receipts.append(other)
    return Case(
        "Derives from retained_expired_retained: receipts.jsonl gains, BEFORE the genuine expiry receipt, a second authenticated expiry receipt for the same range (same leaf_index, leaf_count, first_id, last_id and nodes_sha256; seq 2, one higher than the genuine one; "
        "a manifest_sha256 no member matches, and no manifests/ member carries seq 2); the index is re-issued. Candidates are all matching authenticated receipts and the range passes if any candidate does: order never matters. Exit 0 as the source "
        "(contract evidence_bundle.accounting.range).",
        RER_X,
        lay.apply(Bundle([])),
    )


@case("index", "index_witness_list_empty")
def _(cid):
    b = plain(8)
    b.hooks_index.append(lambda idx: idx.update(witness=[]))
    return Case("Derives from %s: witness in evidence.json is [] while checkpoint.note is listed in files; the index is re-signed. The witness list must equal the notes listed in files: format, a gate failure with null counts (contract evidence_bundle.index_fields.witness, verifier.procedure b2)." % PLAIN, X(1, ["format"]), b)


@case("index", "index_created_at_invalid")
def _(cid):
    b = plain(8)
    b.hooks_index.append(lambda idx: idx.update(created_at="9999-99-99T99:99:99Z"))
    return Case("Derives from %s: created_at in evidence.json is 9999-99-99T99:99:99Z (the right length and pattern, no real date); the index is re-signed. format, a gate failure with null counts (contract evidence_bundle.index_fields.created_at, verifier.procedure b2)." % PLAIN, X(1, ["format"]), b)


@case("accounting", "backfill_receipt_gaps_digest_differs_no_gaps")
def _(cid):
    b = plain(8, backfill_count=3)
    b.backfill_gaps = [(0, 0, 0, 1, bytes(32))]  # the digest of one gap record the bundle does not ship
    return Case(
        "Derives from pass_after_backfill_no_gaps_exit_3: the backfill receipt's gaps_sha256 is the SHA-256 of one gap record (u64be(0) || u64be(0) || u64be(0) || u8(1) || 32 zero bytes) instead of the empty-list digest; the receipt is re-signed; the bundle ships no gap. "
        "The digest is compared whether or not a gap is shipped, so the class stands alone and no count changes: gap_unexplained, verified 8, original 5, held_at_backfill 3 (contract receipts.backfill_receipt_rules).",
        X(1, ["gap_unexplained"], C(verified=8), S(original=5, held_at_backfill=3)),
        b,
    )


@case("accounting", "gap_reason_2_with_overlap")
def _(cid):
    items = [row_item(std_row(i)) for i in (1, 2, 3)] + [gap_item(2, 5, 2, bytes(32))] + [row_item(std_row(i)) for i in (6, 7, 8)]
    return Case(
        "Derives from gap_reason_2: the reason-2 gap's after_id is 2 instead of 3, so its first id (3) is at or below the predecessor (id 3); last_id stays 5; leaves, root, note and index are made over it. "
        "The id rule is independent of the record's own checks: format (first at or below the predecessor) beside gap_unexplained (reason 2); the gap's position is unaccounted as in gap_reason_2 (contract evidence_bundle.accounting.id_rules.independent, reason_2_beside_id_rule).",
        X(1, ["format", "gap_unexplained"], C(verified=6, unaccounted=1), S(original=6)),
        Bundle(items),
    )


def _manifest_edit(fn):
    def edit(man: bytes) -> bytes:
        m = json.loads(man.decode("utf-8"))
        fn(m)
        return json.dumps(m, indent=2, ensure_ascii=False).encode("utf-8")  # the form make_manifest writes

    return edit


def _rer_manifest(fn):
    return layout(RER, opts={1: {"edit": _manifest_edit(fn)}}).apply(Bundle([]))


@case("signature_and_policy", "manifest_signature_algorithm_other")
def _(cid):
    b = _rer_manifest(lambda m: m.update(signatures=[{"algorithm": "RSA-PSS-4096", "key_id": KEY_M.key_id, "signature": m["signature_block"]["signature"]}]))
    return Case(
        "Derives from retained_expired_retained: in the manifest, signatures is one entry {algorithm: RSA-PSS-4096, key_id: the manifest key's id, signature: the valid hex signature} and signature_block stays; the expiry receipt's manifest_sha256 is updated and the receipt re-signed; the index is re-issued. "
        "The entry's algorithm string must equal the pinned key's name exactly, so the only entry is invalid and a non-empty list never falls back to the block: expiry_unrecorded (contract signature_list.segment_manifest.verify, precedence).",
        X(1, ["expiry_unrecorded"], C(verified=3, unaccounted=7), S(original=3)),
        b,
    )


@case("signature_and_policy", "manifest_signatures_null_with_block")
def _(cid):
    b = _rer_manifest(lambda m: m.update(signatures=None))
    return Case(
        "Derives from retained_expired_retained: in the manifest, signatures is null and signature_block stays valid; the receipt and the index follow as in manifest_signature_algorithm_other. "
        "A present non-list is no valid signature and never a fallback to the block: expiry_unrecorded (contract signature_list.segment_manifest.precedence).",
        X(1, ["expiry_unrecorded"], C(verified=3, unaccounted=7), S(original=3)),
        b,
    )


@case("hostile", "manifest_unknown_key_with_float")
def _(cid):
    b = _rer_manifest(lambda m: m.update(x_future=1.5))
    return Case(
        "Derives from retained_expired_retained: the manifest gains the unknown key x_future with the value 1.5 (the signed projection drops it, so the signature stays valid); the receipt and the index follow as above. "
        "A bare float is refused wherever it stands, also under a key the reader drops: input_unreadable, exit 2 (E36-REQ-170; contract verifier.hostile_input.json, class_exit.strict_json_failure).",
        STRICT,
        b,
    )


@case("tree", "payload_blob_hex_object_form")
def _(cid):
    b = plain(8)
    b.hooks_records.append(lambda recs: recs[2].update(payload={"hex": std_row(3).payload[1].hex()}))
    return Case(
        "Derives from %s: the payload of the row with id 3 is written as the object {hex: <the same bytes in lowercase hex>} instead of a base64 string; the value, the leaf and the root are unchanged; the index is re-issued. "
        "A BLOB payload has one form, the base64 string: the row is failed with format (contract evidence_bundle.rows_jsonl.row.payload)." % PLAIN,
        X(1, ["format"], C(verified=7, failed=1), S(original=7)),
        b,
    )


def _resume_variant(resumed_size, resumed_root):
    b = plain(8)
    b.add(rcpt_resume(resumed_size, resumed_root, None, None, resumed_size))
    return b


@case("resume", "resume_receipt_size_above_head")
def _(cid):
    b = _resume_variant(9, sha(b"a root of size 9"))
    return Case(
        "Derives from resume_receipt_valid_exit_3: the resume receipt has resumed_size 9 = head_size + 1 (any resumed_root, abandoned fields unknown); signed_at_size follows it; the receipt is re-signed. "
        "An authenticated resume receipt above the head is format, is not listed in resumed and gives no exit 3 (contract receipts.resume_receipt.content_check, procedure c7).",
        X(1, ["format"], C(verified=8), S(original=8)),
        b,
    )


@case("resume", "resume_receipt_same_size_other_root")
def _(cid):
    b = _resume_variant(8, sha(b"not the root of the head"))
    return Case(
        "Derives from resume_receipt_valid_exit_3: the resume receipt has resumed_size 8 = head_size and a resumed_root that is 64 hex characters other than head_root; abandoned fields unknown; the receipt is re-signed. "
        "A resume at the head must name the head's root: format, not listed in resumed, no exit 3 (contract receipts.resume_receipt.content_check, procedure c7).",
        X(1, ["format"], C(verified=8), S(original=8)),
        b,
    )


@case("hostile", "receipt_number_too_many_digits")
def _(cid):
    b = plain(8, backfill_count=3)
    b.backfill_signed_at = 10**20  # 1 followed by twenty zeros: 21 digits
    return Case(
        "Derives from pass_after_backfill_no_gaps_exit_3: in the backfill receipt body signed_at_size is 1 followed by twenty zeros (21 digits); the receipt is re-signed; the default limits are in force. "
        "The integer_digits limit applies to every number of a receipt body: input_limit, exit 2 (contract receipts.body_grammar).",
        X2("input_limit"),
        b,
    )


@case("consistency", "consistent_with_inside_bundle")
def _(cid):
    b = plain(8)
    b.extra["earlier.note"] = _earlier(_plain_leaves(), 5)
    _cons_member(b, 5)
    return Case(
        "Derives from consistent_with_supplied_head: the saved size-5 head (a true prefix, validly signed) is shipped inside the bundle as earlier.note beside consistency.json, and --consistent-with names that bundled note. "
        "An input the auditor supplies must not come from the bundle it checks: trust_inside_bundle, exit 2, whatever the note holds (contract verifier.procedure a1; the class covers every auditor-supplied input found inside the bundle).",
        X2("trust_inside_bundle"),
        b,
        args=["--consistent-with", "%s/bundle/earlier.note" % cdir(cid)],
    )



# ---------------------------------------------------------------------------
# 13. self test: the contract's check vector, and primitives
# ---------------------------------------------------------------------------


def self_test():
    # RFC 8032 section 7.1 TEST 1
    s = bytes.fromhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
    assert ed_public(s).hex() == "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
    assert ed_sign(s, b"").hex() == (
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
    )
    r = check_row()
    must = {
        "preimage": "6d616f732e746c6f672e7061796c6f61642e763100a0a1a2a3a4a5a6a7a8a9aaabacadaeaf030000000000000005616c7068610300000000000000000003000000000000000864656c6567617465000400000000000000077b226b223a317d",
        "pc": "0800d6a51704c3236b4e5bffedb12282fe90c7635c4bfec6a5cbc654dc25d12f",
        "row_v1": "4d414f53524f57310000000000000065040000000000000010000102030405060708090a0b0c0d0e0f0117979cfe362a000001000000000000000701000000000000002a0100000000000000030100000000000000010800d6a51704c3236b4e5bffedb12282fe90c7635c4bfec6a5cbc654dc25d12f",
        "leaf": "ea8d37456a568f96df1b96e4e4322f7d5aa8cbd5850c9a53613242878ebc890e",
    }
    got = {
        "preimage": commitment_preimage(r).hex(),
        "pc": commitment(r).hex(),
        "row_v1": row_v1(r, commitment(r)).hex(),
        "leaf": leaf_of(r).hex(),
    }
    assert len(commitment_preimage(r)) == 95 and len(row_v1(r, commitment(r))) == 118
    for k in must:
        if got[k] != must[k]:
            sys.exit("check_vector disagrees on %s:\n  contract %s\n  here     %s" % (k, must[k], got[k]))
    salt_line = '{"t":"row","index":1,"id":101,"frame_id":{"hex":"000102030405060708090a0b0c0d0e0f"},"timestamp_ns":1700000000000000000,"spirit_pid":7,"boot_nonce":42,"kind":3,"origin":1,"from_spirit_id":"alpha","to_spirit_id":"","capability_token":null,"intent":"delegate","correlation_id":null,"payload":"eyJrIjoxfQ==","leaf":"ea8d37456a568f96df1b96e4e4322f7d5aa8cbd5850c9a53613242878ebc890e","salt":"a0a1a2a3a4a5a6a7a8a9aaabacadaeaf"}'
    assert canon(salt_record(1, r, leaf_of(r))) == salt_line, "salt_record_line"
    assert sha(CV_BODY).hex() == "5b7076e2eb054e162c9dbe130bf76cd0579bf10e48948befe1e6d84797ff5424"
    pc_line = '{"t":"row","index":1,"id":101,"frame_id":{"hex":"000102030405060708090a0b0c0d0e0f"},"timestamp_ns":1700000000000000000,"spirit_pid":7,"boot_nonce":42,"kind":3,"origin":1,"payload":"eyJyZWRhY3RlZCI6dHJ1ZX0=","leaf":"ea8d37456a568f96df1b96e4e4322f7d5aa8cbd5850c9a53613242878ebc890e","pc":"0800d6a51704c3236b4e5bffedb12282fe90c7635c4bfec6a5cbc654dc25d12f"}'
    assert canon(pc_record(1, r, BLOB(CV_BODY), leaf_of(r), commitment(r))) == pc_line, "pc_record_line"
    rc = rcpt_scrub(r, 1, commitment(r).hex(), CV_BODY, None, 2)
    want = '"maos.receipt.scrub.v1\\nlog_id=00112233445566778899aabbccddeeff\\ninsertion_id=101\\nframe_id=000102030405060708090a0b0c0d0e0f\\nscrub_seq=1\\npc=0800d6a51704c3236b4e5bffedb12282fe90c7635c4bfec6a5cbc654dc25d12f\\nreplacement_sha256=5b7076e2eb054e162c9dbe130bf76cd0579bf10e48948befe1e6d84797ff5424\\nprev_replacement_sha256=none\\nsigned_at_size=2\\n"'
    assert canon(rc.body) == want and len(rc.body.encode()) == 331, "scrub_receipt_body_json_string"
    assert gap_leaf(0, 100, 1, bytes(32)).hex() == "bcb8df70623ff66500d0f8f49c5f3816d1a6445d73797ac0e3535cbe86688d69", "gap_leaf"
    # tree self checks (RFC 9162 algorithms agree with each other)
    lv = [sha(bytes([i])) for i in range(11)]
    for n in range(1, 12):
        for m in range(1, n + 1):
            assert verify_consistency(m, n, mth(lv[:m]), mth(lv[:n]), consistency_proof(m, lv[:n]))
    assert [x for x in aligned(1, 8)] == [(1, 1), (2, 2), (4, 4)]


# ---------------------------------------------------------------------------
# 14. assembling the fixture
# ---------------------------------------------------------------------------


# history: `host` when a Host could have produced the bundle with all its markers and heads (the trust file and the flags are the
# auditor's side and do not count); `verifier_only` otherwise, and `what` then says why. Story 36.2 uses only `host` cases as producer oracles.
HOST_CASES = {
    "envelope_files_not_in_inventory", "pass_after_backfill_no_gaps_exit_3", "pass_with_pre_tree_gap_exit_3", "pass_as_tar",
    "pass_as_tar_gz", "pass_as_tar_gz_deflate", "retained_expired_retained", "two_generation_expiry",
    "size_is_leaf_count_with_leading_gap", "zero_verified_rows", "scrub_with_receipt", "repeated_scrub_kind_28",
    "resume_receipt_valid_exit_3", "resume_receipt_abandoned_unknown", "trust_origin_other", "head_signed_by_receipt_only_key",
    "manifest_key_wrong_use", "duplicate_pinned_key", "small_order_pinned_key", "vkey_id_not_derived",
    "trust_required_fields_missing", "trust_use_empty", "trust_unknown_field", "algorithm_not_accepted",
    "threshold_two_with_one_key", "earlier_size_equal", "earlier_size_equal_same_root", "earlier_size_larger",
    "earlier_smaller_missing_proof", "deep_nesting", "member_bytes_limit", "integer_digits_limit", "receipts_limit",
    "tar_members_limit", "rows_past_head_counted_apart",
}
NO_MARKER = "the scrub left no marker row in the bundle (a Host appends one in the same transaction)"
NO_EARLIER_NOTE = "consistency.json is shipped without earlier.note (a --since export ships both)"
BOUNDED = "a bounded receipt key signs a second receipt or the index, and no second marker or head follows"
VERIFIER_ONLY_REASON = {
    "pass_with_scrub_and_rotation_exit_0": "REAL, non-UTF-8 TEXT and TEXT-payload values, which only raw SQLite writes",
    "threshold_two_with_two_keys": "two checkpoint keys sign the head; a v1 Host has one evidence key",
    "receipts_need_one_signature_only": "two checkpoint keys sign the head; a v1 Host has one evidence key",
    "commitment_check_vector": "the vector row has a fixed frame id and salt",
    "commitment_check_vector_pc": "the vector row has a fixed frame id and salt",
    "replaced_row_leafed_as_left": NO_MARKER,
    "replaced_before_first_leaf": NO_MARKER,
    "scrub_series_none_then_pc": NO_MARKER,
    "pre_upgrade_scrub_held_at_backfill": NO_MARKER,
    "consistent_with_supplied_head": NO_EARLIER_NOTE,
    "earlier_head_size_3_inside_expired_1024_block": NO_EARLIER_NOTE,
    "earlier_head_inside_expired_subtree": NO_EARLIER_NOTE,
    "saved_head_then_lawful_scrub_consistent": NO_EARLIER_NOTE,
    "receipt_key_just_inside_bound": BOUNDED,
    "index_signer_bound_equal_head_size": BOUNDED,
    "empty_log": "a Host refuses to export a log with no head (evidence_export_no_head)",
    "trust_inside_bundle": "a trust file is not a bundle member",
    "consistent_with_inside_bundle": "the auditor's saved head is a bundle member",
}
VECTOR_SETS = {"nodes_digest_vectors", "gaps_digest_vectors_incl_empty", "manifest_projection_vectors", "rfc6962_vectors", "rfc8032_vectors", "cctv_edge_vectors"}


def history_of(cid, c):
    if cid in HOST_CASES:
        return "host", c.what
    if cid in VECTOR_SETS:
        reason = "a vector set is not a bundle"
    else:
        reason = VERIFIER_ONLY_REASON.get(cid, "the bundle differs from a Host export by the change stated above, which no Host writes")
    return "verifier_only", "%s History: verifier_only (%s)." % (c.what, reason)


GROUP_ORDER = ["pass", "signature_and_policy", "tree", "accounting", "scrub", "consistency", "resume", "index", "hostile", "tail", "crypto"]


def finalize_registry():
    REGISTRY.sort(key=lambda t: GROUP_ORDER.index(t[1]))  # stable: definition order inside a group


def generated_cases():
    """Run every case: returns (files, manifest_cases)."""
    finalize_registry()
    files, cases = {}, []
    for cid, group, fn in REGISTRY:
        c = fn(cid)
        base = cdir(cid)
        inputs = []
        if c.bundle is not None:
            if c.form == "dir":
                assert isinstance(c.bundle, Bundle), cid
                for name, data in c.bundle.build().items():
                    files["%s/bundle/%s" % (base, name)] = data
                inputs.append("%s/bundle" % base)
                _check_expected(cid, c.expected, c.bundle.size)
            else:
                ext = c.form.split(":")[1]  # a hand-made archive, shipped as it is
                files["%s/bundle.%s" % (base, ext)] = c.bundle
                inputs.append("%s/bundle.%s" % (base, ext))
        for name, data in c.files.items():  # a name under inputs/ is shared; any other sits in the case directory
            files[name if name.startswith("inputs/") else "%s/%s" % (base, name)] = data
        inputs += c.inputs or []
        assert inputs, cid
        files["expected/%s.json" % cid] = pretty(c.expected)
        history, what = history_of(cid, c)
        cases.append(
            {
                "id": cid,
                "group": group,
                "what": what,
                "history": history,
                "inputs": inputs,
                "args": [] if c.bundle is None else ["--trust", c.trust] + c.args,
                "expected": "expected/%s.json" % cid,
            }
        )
    for name, data in TRUST_FILES.items():
        files["inputs/trust/%s.json" % name] = data
    return files, cases


def _check_expected(cid, x, head):
    if x["counts"] is not None:
        tot = sum(v for k, v in x["counts"].items() if k != "tail")
        assert tot == head, "%s: counts sum %d != head size %d" % (cid, tot, head)
        assert sum(x["payload_states"].values()) == x["counts"]["verified"] + x["counts"]["scrubbed"], cid


def read_disk(rel):
    with open(os.path.join(HERE, *rel.split("/")), "rb") as f:
        return f.read()


def build_all():
    self_test()
    files, cases = generated_cases()
    hand = {}
    for rel in HAND_WRITTEN:
        p = os.path.join(HERE, *rel.split("/"))
        if os.path.isfile(p):
            hand[rel] = read_disk(rel)
    entries = {}
    entries.update(files)
    entries.update(hand)
    manifest = {
        "schema": MANIFEST_SCHEMA,
        "revision": REVISION,
        "contract_version": CONTRACT_VERSION,
        "generator": {"path": "generate.py", "author": GENERATOR_AUTHOR, "method": GENERATOR_METHOD},
        "files": [
            {"path": p, "sha256": sha(d).hex(), "bytes": len(d)}
            for p, d in sorted(entries.items(), key=lambda t: t[0].encode())
        ],
        "cases": cases,
    }
    files["manifest.json"] = pretty(manifest)
    return files, hand, manifest


def walk_disk(root):
    """(files, links): every file and every symlink (to a file or a directory) under root, links not followed;
    a __pycache__ directory (a real one) is skipped only at the fixture root and directly under LICENSES, never inside inputs/ or expected/."""
    out, links = [], []
    for dp, dn, fn in os.walk(root, followlinks=False):
        here = os.path.relpath(dp, root).replace(os.sep, "/")
        for d in sorted(dn):  # links first: a link named __pycache__ is still a link
            if os.path.islink(os.path.join(dp, d)):
                links.append(os.path.relpath(os.path.join(dp, d), root).replace(os.sep, "/"))
        dn[:] = sorted(d for d in dn if not os.path.islink(os.path.join(dp, d)) and not (d == "__pycache__" and here in (".", "LICENSES")))
        for f in sorted(fn):
            rel = os.path.relpath(os.path.join(dp, f), root).replace(os.sep, "/")
            (links if os.path.islink(os.path.join(dp, f)) else out).append(rel)
    return out, links


def cmd_write(root):
    files, hand, _ = build_all()
    keep = set(files) | set(HAND_WRITTEN)
    if os.path.isdir(root):
        stale, links = walk_disk(root)
        for rel in stale + links:
            if rel not in keep and rel.split("/")[0] in ("inputs", "expected"):
                os.remove(os.path.join(root, *rel.split("/")))
    for rel, data in files.items():
        p = os.path.join(root, *rel.split("/"))
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "wb") as f:
            f.write(data)
    if os.path.isdir(root):  # drop directories left empty
        for dp, dn, fn in os.walk(root, topdown=False):
            if dp != root and not os.listdir(dp):
                os.rmdir(dp)
    if os.path.abspath(root) != HERE:  # --out: every inventoried file must be there, the hand-written ones too
        for rel, data in hand.items():
            p = os.path.join(root, *rel.split("/"))
            os.makedirs(os.path.dirname(p), exist_ok=True)
            with open(p, "wb") as f:
                f.write(data)
    print("wrote %d generated files to %s" % (len(files), root))
    return 0


def cmd_check():
    files, hand, manifest = build_all()
    problems = []
    for rel in HAND_WRITTEN:
        if rel not in hand:
            problems.append("missing: %s" % rel)
    disk, links = walk_disk(HERE)
    expect = set(files) | set(HAND_WRITTEN)
    for rel in links:
        problems.append("symlink: %s" % rel)  # a link is never the same fixture: the directory verifier refuses it
    for rel, data in sorted(files.items()):
        p = os.path.join(HERE, *rel.split("/"))
        if os.path.islink(p) or any(os.path.islink(os.path.join(HERE, *rel.split("/")[:k])) for k in range(1, len(rel.split("/")))):
            continue  # already reported as a symlink
        if not os.path.isfile(p):
            problems.append("missing: %s" % rel)
        elif read_disk(rel) != data:
            problems.append("differs: %s" % rel)
    for rel in disk:
        if rel not in expect:
            problems.append("extra: %s" % rel)
    # hand-written files are not generated: say which of them no longer matches the committed manifest
    if os.path.isfile(os.path.join(HERE, "manifest.json")):
        try:
            committed = {e["path"]: e["sha256"] for e in json.loads(read_disk("manifest.json").decode("utf-8"))["files"]}
        except Exception as exc:  # noqa: BLE001 - report any unreadable manifest as a problem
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


def contract_cases(path):
    """The fixture.cases block of contract.yaml: {group: [ids]}, read with a small line parser."""
    with open(path, encoding="utf-8") as f:
        lines = f.read().split("\n")
    out, state = {}, 0
    for line in lines:
        if state == 0:
            if line.rstrip() == "fixture:" or line.startswith("fixture:"):
                state = 1
        elif state == 1:
            if line.startswith("  cases:"):
                state = 2
            elif line and not line.startswith(" "):
                break
        elif state == 2:
            if not line.startswith("    "):
                break
            key, _, rest = line.strip().partition(":")
            rest = rest.strip()
            assert rest.startswith("[") and rest.endswith("]"), line
            out[key] = [x.strip() for x in rest[1:-1].split(",") if x.strip()]
    if not out:
        raise SystemExit("no fixture.cases block found in %s" % path)
    return out


def cmd_against_contract(path):
    finalize_registry()
    want = contract_cases(path)
    have = {}
    for cid, group, _fn in REGISTRY:
        have.setdefault(group, []).append(cid)
    want_ids = {c: g for g, ids in want.items() for c in ids}
    have_ids = {c: g for g, ids in have.items() for c in ids}
    problems = []
    for c in sorted(set(want_ids) - set(have_ids)):
        problems.append("missing case (in contract, not generated): %s" % c)
    for c in sorted(set(have_ids) - set(want_ids)):
        problems.append("extra case (generated, not in contract): %s" % c)
    for c in sorted(set(want_ids) & set(have_ids)):
        if want_ids[c] != have_ids[c]:
            problems.append("group differs for %s: contract %s, generator %s" % (c, want_ids[c], have_ids[c]))
    dup = sorted({c for c in have_ids if [x[0] for x in REGISTRY].count(c) > 1})
    for c in dup:
        problems.append("case generated more than once: %s" % c)
    for line in problems:
        print(line)
    if problems:
        return 1
    print("cases match fixture.cases: %d cases in %d groups" % (len(have_ids), len(have)))
    return 0


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--check", action="store_true", help="regenerate in memory and compare every byte; exit 1 on any difference")
    ap.add_argument("--against-contract", metavar="CONTRACT_YAML", help="compare the case list with fixture.cases")
    ap.add_argument("--out", metavar="DIR", help="write the generated tree to DIR instead of this directory")
    a = ap.parse_args(argv)
    if a.against_contract:
        return cmd_against_contract(a.against_contract)
    if a.check:
        return cmd_check()
    return cmd_write(os.path.abspath(a.out) if a.out else HERE)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
