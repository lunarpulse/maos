#!/usr/bin/env python3
"""Standalone verifier for a MAOS evidence bundle (maos.evidence-bundle.v1).

It needs Python 3.9 or later and the standard library only. It reads three
inputs: the bundle (a directory, a .tar or a .tar.gz), the auditor's trust file
(maos.verifier-trust.v1 or .v2) and, optionally, an earlier signed head. It never
reads the network, the clock, or keys and policy from the bundle.

    python3 verify.py --trust trust.json [--json] [--consistent-with earlier.note] BUNDLE
        [--witness-policy policy.txt [--witnessed-after UNIX]] [--witness-checkpoint larger.note]
    python3 verify.py --trust trust.json [--json] --inclusion-proof row.tlog-proof
        [--witness-policy policy.txt [--witnessed-after UNIX]]

Exit status: 0 full coverage, 1 a verification class failed, 2 could not run
(unreadable input, a limit, internal error), 3 pass resting on a backfill
attestation or on a resume receipt. See README.md for the verdict vocabulary.
"""
import argparse
import base64
import hashlib
import io
import json
import os
import re
import sys
import tarfile

SCHEMA_VERDICT = "maos.evidence-verdict.v1"
SCHEMA_INDEX = "maos.evidence-bundle.v1"
SCHEMA_TRUST = "maos.verifier-trust.v1"
SCHEMA_TRUST_V2 = "maos.verifier-trust.v2"
SCHEMA_MANIFEST = "maos.audit-segment.v1"
SCHEMA_MANIFEST_V2 = "maos.audit-segment.v2"
MANIFEST_V2_CONTEXT = b"maos.audit-signature.v2"
WITNESS_TEXT = "not externally witnessed"

CLASSES_EXIT_2 = frozenset(
    ["input_unreadable", "input_limit", "trust_inside_bundle", "internal_error"]
)

# Members up to CACHE_MEMBER_CAP stay in memory after the first pass, within CACHE_TOTAL_CAP.
CACHE_MEMBER_CAP = 8 << 20
CACHE_TOTAL_CAP = 256 << 20
CHUNK = 1 << 20

LIMITS = (
    ("tar_members", "--max-tar-members", 4096),
    ("member_bytes", "--max-member-bytes", 64 << 30),
    ("total_bytes", "--max-total-bytes", 128 << 30),
    ("line_bytes", "--max-line-bytes", 16 << 20),
    ("json_depth", "--max-json-depth", 16),
    ("integer_digits", "--max-integer-digits", 20),
    ("receipts", "--max-receipts", 10000000),
    ("document_bytes", "--max-document-bytes", 64 << 20),
)

ALLOWED_MEMBER = re.compile(
    r"evidence\.json|evidence\.json\.sig|checkpoint\.note|rows\.jsonl|receipts\.jsonl"
    r"|unreceipted\.jsonl|earlier\.note|consistency\.json|audit-bundle\.v1\.json"
    r"|manifests/[0-9]{10}\.manifest\.json"
)
ENVELOPE = ("evidence.json", "evidence.json.sig")
JSONL_MEMBERS = frozenset(
    ["evidence.json", "evidence.json.sig", "rows.jsonl", "receipts.jsonl",
     "unreceipted.jsonl", "consistency.json"]
)

RE_HEX32 = re.compile(r"[0-9a-f]{32}")
RE_HEX64 = re.compile(r"[0-9a-f]{64}")
RE_HEX_EVEN = re.compile(r"(?:[0-9a-f]{2})*")
RE_NUM = re.compile(r"0|[1-9][0-9]*")
RE_ORIGIN = re.compile(r"maos/tlog/v1/[0-9a-f]{32}")
RE_CREATED = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z")
RE_SIGLINE = re.compile("\u2014 ([^\\s+]+) ([A-Za-z0-9+/]+={0,2})")
RE_BRACKETS = re.compile(r'"[^"\\]*(?:\\.[^"\\]*)*"|[\[\]{}]')

U64_MAX = (1 << 64) - 1
I64_MIN = -(1 << 63)
I64_MAX = (1 << 63) - 1


class Halt(Exception):
    """The run ends here with exactly one class."""

    def __init__(self, cls, msg=""):
        Exception.__init__(self, cls, msg)
        self.cls = cls
        self.msg = msg


class Reject(Exception):
    """An object breaks the shape rules (class format)."""


# --------------------------------------------------------------------------
# Byte helpers


def u64(n):
    return n.to_bytes(8, "big")


def sha256(b):
    return hashlib.sha256(b).digest()


def b64canon(s):
    """Decode standard padded base64; the text must be what encoding gives back."""
    if type(s) is not str:
        raise Reject()
    try:
        raw = base64.b64decode(s, validate=True)
    except ValueError:
        raise Reject()
    if base64.b64encode(raw).decode("ascii") != s:
        raise Reject()
    return raw


def unhex(s, nbytes=None):
    """Lowercase even-length hex to bytes."""
    if type(s) is not str or RE_HEX_EVEN.fullmatch(s) is None:
        raise Reject()
    raw = bytes.fromhex(s)
    if nbytes is not None and len(raw) != nbytes:
        raise Reject()
    return raw


def is_utf8(b):
    try:
        b.decode("utf-8")
    except UnicodeDecodeError:
        return False
    return True


def as_int(v, lo=0, hi=U64_MAX):
    """A JSON integer in range. A boolean where an integer is expected is a strict-JSON refusal."""
    if type(v) is bool:
        raise Halt("input_unreadable", "a boolean stands where an integer is expected")
    if type(v) is not int or v < lo or v > hi:
        raise Reject()
    return v


def as_hex(v, rx):
    if type(v) is not str or rx.fullmatch(v) is None:
        raise Reject()
    return v


# --------------------------------------------------------------------------
# Ed25519 (RFC 8032) with the strict rules of the contract

_P = 2 ** 255 - 19
_L = 2 ** 252 + 27742317777372353535851937790883648493
_D = (-121665 * pow(121666, _P - 2, _P)) % _P
_SQRT_M1 = pow(2, (_P - 1) // 4, _P)


def _decode_point(s):
    """Canonical decoding: y < p, on the curve, no sign bit with x = 0. None if refused."""
    if len(s) != 32:
        return None
    y = int.from_bytes(s, "little")
    sign = y >> 255
    y &= (1 << 255) - 1
    if y >= _P:
        return None
    x2 = (y * y - 1) * pow(_D * y * y + 1, _P - 2, _P) % _P
    if x2 == 0:
        if sign:
            return None
        x = 0
    else:
        x = pow(x2, (_P + 3) // 8, _P)
        if (x * x - x2) % _P:
            x = x * _SQRT_M1 % _P
        if (x * x - x2) % _P:
            return None
        if (x & 1) != sign:
            x = _P - x
    return (x, y, 1, x * y % _P)


def _add(p, q):
    a = (p[1] - p[0]) * (q[1] - q[0]) % _P
    b = (p[1] + p[0]) * (q[1] + q[0]) % _P
    c = 2 * _D * p[3] * q[3] % _P
    d = 2 * p[2] * q[2] % _P
    e, f, g, h = b - a, d - c, d + c, b + a
    return (e * f % _P, g * h % _P, f * g % _P, e * h % _P)


def _dbl(p):
    a = p[0] * p[0] % _P
    b = p[1] * p[1] % _P
    c = 2 * p[2] * p[2] % _P
    h = a + b
    e = h - (p[0] + p[1]) ** 2
    g = a - b
    f = c + g
    return (e * f % _P, g * h % _P, f * g % _P, e * h % _P)


def _mul(p, k):
    r = (0, 1, 1, 0)
    for bit in bin(k)[2:]:
        r = _dbl(r)
        if bit == "1":
            r = _add(r, p)
    return r


def _encode(p):
    """RFC 8032 point encoding: little-endian y with the parity of x in the top bit."""
    zinv = pow(p[2], _P - 2, _P)
    x = p[0] * zinv % _P
    y = p[1] * zinv % _P
    return (y | ((x & 1) << 255)).to_bytes(32, "little")


def _small_order(p):
    q = _dbl(_dbl(_dbl(p)))
    return q[0] % _P == 0 and (q[1] - q[2]) % _P == 0


_BY = 4 * pow(5, _P - 2, _P) % _P
_B = _decode_point(_BY.to_bytes(32, "little"))


def public_key_ok(pk):
    """True when pk is a canonical Ed25519 point of no small order."""
    p = _decode_point(pk)
    return p is not None and not _small_order(p)


def ed25519_verify(pk, msg, sig):
    """Strict verification: s < L, canonical R and A, no small order, cofactorless equation."""
    if len(pk) != 32 or len(sig) != 64:
        return False
    a = _decode_point(pk)
    r = _decode_point(sig[:32])
    if a is None or r is None:
        return False
    s = int.from_bytes(sig[32:], "little")
    if s >= _L:
        return False
    if _small_order(a) or _small_order(r):
        return False
    k = int.from_bytes(hashlib.sha512(sig[:32] + pk + msg).digest(), "little") % _L
    return _encode(_mul(_B, s)) == _encode(_add(r, _mul(a, k)))


# --------------------------------------------------------------------------
# ML-DSA-44 verification (FIPS 204, pure external interface with context). Public data only.

_Q = 8380417
_ZETAS = tuple(pow(1753, int("{:08b}".format(i)[::-1], 2), _Q) for i in range(256))


def _ntt(a):
    w = list(a)
    m, n = 0, 128
    while n:
        for start in range(0, 256, 2 * n):
            m += 1
            z = _ZETAS[m]
            for j in range(start, start + n):
                t = z * w[j + n] % _Q
                w[j + n] = (w[j] - t) % _Q
                w[j] = (w[j] + t) % _Q
        n >>= 1
    return w


def _intt(a):
    w = list(a)
    m, n = 256, 1
    while n < 256:
        for start in range(0, 256, 2 * n):
            m -= 1
            z = _Q - _ZETAS[m]
            for j in range(start, start + n):
                t = w[j]
                w[j] = (t + w[j + n]) % _Q
                w[j + n] = (t - w[j + n]) * z % _Q
        n <<= 1
    return [x * 8347681 % _Q for x in w]


def _bits(data, width):
    """256 little-endian fields of width bits."""
    x = int.from_bytes(data, "little")
    mask = (1 << width) - 1
    return [(x >> (width * i)) & mask for i in range(256)]


def _rej_ntt(seed):
    n = 840
    while True:
        s = hashlib.shake_128(seed).digest(n)
        out = [c for c in (int.from_bytes(s[i:i + 3], "little") & 0x7FFFFF for i in range(0, n, 3)) if c < _Q]
        if len(out) >= 256:
            return out[:256]
        n += 168


def _sample_in_ball(seed):
    n = 272
    while True:
        s = hashlib.shake_256(seed).digest(n)
        signs = int.from_bytes(s[:8], "little")
        c = [0] * 256
        pos = 8
        for i in range(217, 256):
            while pos < n and s[pos] > i:
                pos += 1
            if pos == n:
                break
            j = s[pos]
            pos += 1
            c[i] = c[j]
            c[j] = -1 if (signs >> (i - 217)) & 1 else 1
        else:
            return c
        n += 136


# Expanded keys, so a note or manifest set signed by one key expands it once. A trust file and a policy name at
# most a few dozen keys; the cache starts over if a hostile input names more.
_ML_DSA_KEYS = {}


def _ml_dsa_key(pk):
    """(A-hat, NTT(t1 * 2^d), tr) of a public key."""
    known = _ML_DSA_KEYS.get(pk)
    if known is not None:
        return known
    a_hat = tuple(tuple(_rej_ntt(pk[:32] + bytes([s, r])) for s in range(4)) for r in range(4))
    t1_hat = tuple(_ntt([v << 13 for v in _bits(pk[32 + 320 * i:352 + 320 * i], 10)]) for i in range(4))
    if len(_ML_DSA_KEYS) >= 128:
        _ML_DSA_KEYS.clear()
    known = _ML_DSA_KEYS[pk] = (a_hat, t1_hat, hashlib.shake_256(pk).digest(64))
    return known


def ml_dsa_44_verify(public_key: bytes, message: bytes, context: bytes, signature: bytes) -> bool:
    if len(public_key) != 1312 or len(signature) != 2420 or len(context) > 255:
        return False
    challenge = signature[:32]
    z = []
    for i in range(4):
        poly = [(1 << 17) - v for v in _bits(signature[32 + 576 * i:608 + 576 * i], 18)]
        if max(poly) >= (1 << 17) - 78 or min(poly) <= 78 - (1 << 17):
            return False
        z.append(poly)
    y = signature[2336:]
    hints, index = [], 0
    for i in range(4):
        end = y[80 + i]
        if end < index or end > 80:
            return False
        part = y[index:end]
        if any(a >= b for a, b in zip(part, part[1:])):
            return False
        hints.append(frozenset(part))
        index = end
    if any(y[index:80]):
        return False
    a_hat, t1_hat, tr = _ml_dsa_key(bytes(public_key))
    mu = hashlib.shake_256(tr + b"\x00" + bytes([len(context)]) + context + message).digest(64)
    c_hat = _ntt(_sample_in_ball(challenge))
    z_hat = [_ntt(p) for p in z]
    packed = b""
    for row, t1, hint in zip(a_hat, t1_hat, hints):
        w = _intt([(a0 * b0 + a1 * b1 + a2 * b2 + a3 * b3 - c * t) % _Q
                   for a0, a1, a2, a3, b0, b1, b2, b3, c, t in zip(*row, *z_hat, c_hat, t1)])
        acc = 0
        for n, r in enumerate(w):
            r0 = r % 190464
            if r0 > 95232:
                r0 -= 190464
            if r - r0 == _Q - 1:
                r1, r0 = 0, r0 - 1
            else:
                r1 = (r - r0) // 190464
            if n in hint:
                r1 = (r1 + 1) % 44 if r0 > 0 else (r1 - 1) % 44
            acc |= r1 << (6 * n)
        packed += acc.to_bytes(192, "little")
    return hashlib.shake_256(mu + packed).digest(32) == challenge


# --------------------------------------------------------------------------
# RFC 6962 hashing, RFC 9162 proofs

EMPTY_ROOT = sha256(b"")


def leaf_hash(data):
    return sha256(b"\x00" + data)


def node_hash(left, right):
    return sha256(b"\x01" + left + right)


class Fold:
    """Folds (size, hash) units, given left to right, into the RFC 6962 root without keeping them.

    Units are aligned perfect subtrees; memory is one hash per set bit of the position."""

    def __init__(self):
        self.stack = []
        self.broken = False

    def add(self, size, h):
        stack = self.stack
        stack.append((size, h))
        while len(stack) >= 2 and stack[-1][0] == stack[-2][0]:
            s2, h2 = stack.pop()
            s1, h1 = stack.pop()
            stack.append((s1 + s2, node_hash(h1, h2)))

    def bad(self):
        self.broken = True

    def root(self):
        if not self.stack:
            return EMPTY_ROOT
        acc = self.stack[-1][1]
        for _, h1 in reversed(self.stack[:-1]):
            acc = node_hash(h1, acc)
        return acc


def root_from_units(units):
    """Root over (size, hash) units given left to right. Units are aligned perfect subtrees."""
    stack = []
    for size, h in units:
        stack.append((size, h))
        while len(stack) >= 2 and stack[-1][0] == stack[-2][0]:
            s2, h2 = stack.pop()
            s1, h1 = stack.pop()
            stack.append((s1 + s2, node_hash(h1, h2)))
    if not stack:
        return EMPTY_ROOT
    _, acc = stack.pop()
    while stack:
        _, h1 = stack.pop()
        acc = node_hash(h1, acc)
    return acc


def aligned_sizes(start, end):
    """Canonical maximal aligned decomposition of leaf positions [start, end) as sizes."""
    sizes = []
    a = start
    while a < end:
        s = 1
        while a % (s * 2) == 0 and a + s * 2 <= end:
            s *= 2
        sizes.append(s)
        a += s
    return sizes


def _audit_root(leaf, index, size, path):
    """Root implied by an audit path, built by the RFC 6962 split of the range; None if the path has the wrong length."""
    if size == 1:
        return leaf if not path else None
    if not path:
        return None
    split = 1
    while split * 2 < size:
        split *= 2
    top = path[-1]
    if index < split:
        inner = _audit_root(leaf, index, split, path[:-1])
        return None if inner is None else node_hash(inner, top)
    inner = _audit_root(leaf, index - split, size - split, path[:-1])
    return None if inner is None else node_hash(top, inner)


def verify_inclusion(leaf, index, size, path, root):
    return index < size and _audit_root(leaf, index, size, list(path)) == root


def verify_consistency(first, second, first_root, second_root, proof):
    if first > second:
        return False
    if first == second:
        return not proof and first_root == second_root
    if first == 0:
        return not proof and first_root == EMPTY_ROOT
    path = list(proof)
    if first & (first - 1) == 0:
        path.insert(0, first_root)
    if not path:
        return False
    fn, sn = first - 1, second - 1
    while fn & 1:
        fn >>= 1
        sn >>= 1
    fr = sr = path[0]
    for c in path[1:]:
        if sn == 0:
            return False
        if fn & 1 or fn == sn:
            fr = node_hash(c, fr)
            sr = node_hash(c, sr)
            if not fn & 1:
                while fn and not fn & 1:
                    fn >>= 1
                    sn >>= 1
        else:
            sr = node_hash(sr, c)
        fn >>= 1
        sn >>= 1
    return fr == first_root and sr == second_root and sn == 0


# --------------------------------------------------------------------------
# Strict JSON


class Strict:
    """Strict JSON loader: duplicate keys, NaN, floats, lone surrogates, depth and digit limits."""

    def __init__(self, lim):
        self.lim = lim
        self.decoder = json.JSONDecoder(
            object_pairs_hook=self._pairs,
            parse_float=self._float,
            parse_int=self._int,
            parse_constant=self._const,
        )

    @staticmethod
    def _pairs(pairs):
        d = {}
        for k, v in pairs:
            if k in d:
                raise Halt("input_unreadable", "duplicate key in JSON")
            d[k] = v
        return d

    @staticmethod
    def _float(s):
        raise Halt("input_unreadable", "a number with a fraction or exponent")

    @staticmethod
    def _const(s):
        raise Halt("input_unreadable", "NaN or Infinity in JSON")

    def _int(self, s):
        digits = s[1:] if s.startswith("-") else s
        if len(digits) > self.lim.integer_digits:
            raise Halt("input_limit", "integer of more than %d digits" % self.lim.integer_digits)
        if s == "-0":
            raise Halt("input_unreadable", "minus zero")
        return int(s)

    def loads(self, data, what):
        try:
            text = data.decode("utf-8")
        except UnicodeDecodeError:
            raise Halt("input_unreadable", what + ": not UTF-8")
        if text.startswith("\ufeff"):
            raise Halt("input_unreadable", what + ": byte order mark")
        maxd = self.lim.json_depth
        # The top-level value counts 1 and each array or object inside adds 1. A text with
        # no more brackets than the limit cannot nest deeper than the limit.
        if maxd < 1 or text.count("[") + text.count("{") > maxd:
            depth = 0
            deepest = 1
            for m in RE_BRACKETS.finditer(text):
                t = m.group()
                if t == "[" or t == "{":
                    depth += 1
                    if depth > deepest:
                        deepest = depth
                elif t == "]" or t == "}":
                    depth -= 1
            if deepest > maxd:
                raise Halt("input_limit", what + ": nesting deeper than %d" % maxd)
        try:
            value = self.decoder.decode(text)
        except Halt:
            raise
        except RecursionError:
            raise Halt("input_limit", what + ": nesting too deep")
        except ValueError:
            raise Halt("input_unreadable", what + ": not valid JSON")
        if "\\u" in text:
            self._no_lone_surrogate(value, what)
        return value

    @staticmethod
    def _no_lone_surrogate(value, what):
        stack = [value]
        while stack:
            x = stack.pop()
            if type(x) is str:
                try:
                    x.encode("utf-8")
                except UnicodeEncodeError:
                    raise Halt("input_unreadable", what + ": lone surrogate")
            elif type(x) is list:
                stack.extend(x)
            elif type(x) is dict:
                for k, v in x.items():
                    stack.append(k)
                    stack.append(v)


# --------------------------------------------------------------------------
# Limits


class Limits:
    def __init__(self, tar_members, member_bytes, total_bytes, line_bytes, json_depth, integer_digits, receipts,
                 document_bytes):
        self.document_bytes = document_bytes
        self.tar_members = tar_members
        self.member_bytes = member_bytes
        self.total_bytes = total_bytes
        self.line_bytes = line_bytes
        self.json_depth = json_depth
        self.integer_digits = integer_digits
        self.receipts = receipts

    def as_dict(self):
        return {
            "tar_members": self.tar_members,
            "member_bytes": self.member_bytes,
            "total_bytes": self.total_bytes,
            "line_bytes": self.line_bytes,
            "json_depth": self.json_depth,
            "integer_digits": self.integer_digits,
            "receipts": self.receipts,
            "document_bytes": self.document_bytes,
        }

    def describe(self):
        return ", ".join("%s %d" % kv for kv in self.as_dict().items())


# --------------------------------------------------------------------------
# Trust file


class Key:
    def __init__(self):
        self.vkey = ""
        self.name = ""
        self.id4 = b""
        self.pk = b""
        self.algorithm = None
        self.key_id = None
        self.uses = ()
        self.vts = None
        self.retired = False

    def out_of_bound(self, kind, value):
        """True when the key cannot vouch at this position. kind: 'count' or 'index'."""
        if self.retired:
            return True
        if self.vts is None:
            return False
        if kind == "count":
            return value > self.vts
        return value >= self.vts


class Trust:
    def __init__(self):
        self.path = ""
        self.origin = ""
        self.keys = []
        self.accept = []
        self.required = 0
        self.required_algorithms = None    # None: a v1 file
        self.by_key_id = {}

    @property
    def log_id(self):
        return self.origin[len("maos/tlog/v1/"):]


def key_id_of(pk, algorithm="Ed25519"):
    return sha256(b"maos.key-id.v1\n" + algorithm.encode("ascii") + b"\n" + pk)[:16].hex()


def id4_of(name, type_byte, pk):
    return sha256(name.encode("utf-8") + b"\n" + bytes([type_byte]) + pk)[:4]


def load_trust(path, strict):
    def refuse(rule):
        raise Halt("input_unreadable", "trust file %s: %s" % (esc(path), rule))

    obj = strict.loads(read_whole_file(path, "trust file", strict.lim.document_bytes), "trust file")
    v2 = type(obj) is dict and obj.get("schema") == SCHEMA_TRUST_V2
    want = {"schema", "origin", "keys", "accept_algorithms", "required_signatures"}
    if v2:
        want.add("required_algorithms")
    if type(obj) is not dict or set(obj) != want:
        refuse("top-level keys must be exactly schema, origin, keys, accept_algorithms, required_signatures"
               " (and required_algorithms in a v2 file)")
    if not v2 and obj["schema"] != SCHEMA_TRUST:
        refuse("schema is not %s or %s" % (SCHEMA_TRUST, SCHEMA_TRUST_V2))
    t = Trust()
    t.path = path
    if type(obj["origin"]) is not str or RE_ORIGIN.fullmatch(obj["origin"]) is None:
        refuse("origin must be maos/tlog/v1/<32 lowercase hex>")
    t.origin = obj["origin"]
    known = ("Ed25519", "ML-DSA-44") if v2 else ("Ed25519",)
    algs = obj["accept_algorithms"]
    if type(algs) is not list or any(type(a) is not str or a not in known for a in algs):
        refuse("accept_algorithms must be a list of known algorithm names (%s)" % ", ".join(known))
    t.accept = list(algs)
    if v2:
        req = obj["required_algorithms"]
        if type(req) is not list or any(type(a) is not str or a not in known for a in req):
            refuse("required_algorithms must be a list of known algorithm names (%s)" % ", ".join(known))
        t.required_algorithms = list(req)
    keys = obj["keys"]
    if type(keys) is not list:
        refuse("keys must be a list")
    seen_pk = set()
    for entry in keys:
        if type(entry) is not dict or not {"vkey", "use"} <= set(entry) or not set(entry) <= {"vkey", "use", "valid_through_size", "retired"}:
            refuse("a key entry needs vkey and use and holds no other field than valid_through_size and retired")
        k = Key()
        vk = entry["vkey"]
        if type(vk) is not str:
            refuse("vkey must be a string")
        parts = vk.split("+", 2)
        if len(parts) != 3 or not parts[0] or re.fullmatch(r"[^\s+]+", parts[0]) is None:
            refuse("vkey must be <name>+<8 hex>+<base64>")
        if re.fullmatch(r"[0-9a-f]{8}", parts[1]) is None:
            refuse("vkey id must be 8 lowercase hex characters")
        try:
            raw = b64canon(parts[2])
        except Reject:
            refuse("vkey key text is not canonical base64")
        if len(raw) < 2:
            refuse("vkey key text is too short")
        type_byte, pk = raw[0], raw[1:]
        if type_byte == 1:
            if len(pk) != 32:
                refuse("an Ed25519 key is 32 bytes")
            if not public_key_ok(pk):
                refuse("public key is small-order or not canonical")
            k.algorithm = "Ed25519"
            k.key_id = key_id_of(pk)
        elif type_byte == 6 and v2:
            if len(pk) != 1312:
                refuse("an ML-DSA-44 key is 1312 bytes")
            k.algorithm = "ML-DSA-44"
            k.key_id = key_id_of(pk, k.algorithm)
        if id4_of(parts[0], type_byte, pk) != bytes.fromhex(parts[1]):
            refuse("vkey id is not derived from the key")
        if pk in seen_pk:
            refuse("a public key is pinned twice")
        seen_pk.add(pk)
        k.vkey, k.name, k.id4, k.pk = vk, parts[0], bytes.fromhex(parts[1]), pk
        use = entry["use"]
        if type(use) is not list or not use or any(type(u) is not str or u not in ("checkpoint", "receipt", "manifest") for u in use):
            refuse("use must be a non-empty list of checkpoint, receipt, manifest")
        k.uses = tuple(use)
        if "valid_through_size" in entry:
            v = entry["valid_through_size"]
            if type(v) is not int or v < 0 or v > U64_MAX:
                refuse("valid_through_size must be a non-negative integer")
            k.vts = v
        if "retired" in entry:
            if type(entry["retired"]) is not bool:
                refuse("retired must be true or false")
            k.retired = entry["retired"]
        t.keys.append(k)
        if k.key_id is not None:
            t.by_key_id[k.key_id] = k
    rs = obj["required_signatures"]
    ncp = sum(1 for k in t.keys if "checkpoint" in k.uses)
    if type(rs) is not int or rs < 1 or rs > ncp:
        refuse("required_signatures must be an integer from 1 to the number of checkpoint keys")
    t.required = rs
    return t


# --------------------------------------------------------------------------
# Checkpoint note


class Note:
    def __init__(self, origin, size, root, body, sigs):
        self.origin = origin
        self.size = size
        self.root = root
        self.body = body
        self.sigs = sigs


def parse_note(data):
    """The grammar of checkpoint_note.parser_strict. Raises Reject on any breach."""
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        raise Reject()
    if not text.endswith("\n"):
        raise Reject()
    lines = text.split("\n")[:-1]
    if len(lines) < 5 or lines[3] != "":
        raise Reject()
    origin, size, root = lines[0], lines[1], lines[2]
    if re.fullmatch(r"\S+", origin) is None:
        raise Reject()
    if RE_NUM.fullmatch(size) is None or len(size) > 20 or int(size) > U64_MAX:
        raise Reject()
    root_raw = b64canon(root)
    if len(root_raw) != 32:
        raise Reject()
    sigs = []
    for ln in lines[4:]:
        m = RE_SIGLINE.fullmatch(ln)
        if m is None:
            raise Reject()
        raw = b64canon(m.group(2))
        if len(raw) < 5:
            raise Reject()
        sigs.append((m.group(1), raw))
    body = (origin + "\n" + size + "\n" + root + "\n").encode("utf-8")
    return Note(origin, int(size), root_raw, body, sigs)


def ml_dsa_line_ok(pk, name, raw, note):
    """A type 0x06 line (id4, timestamp, signature) over the CosignedSubtree of the whole tree, empty context."""
    n, o = name.encode("utf-8"), note.origin.encode("utf-8")
    if len(n) > 255 or len(o) > 255:
        return False
    msg = (b"subtree/v1\n\x00" + bytes([len(n)]) + n + raw[4:12] + bytes([len(o)]) + o + u64(0)
           + u64(note.size) + note.root)
    return ml_dsa_44_verify(pk, msg, b"", raw[12:])


def head_policy(note, trust, bad):
    """Returns (counted_keys, None) on a pass or (None, class). One class for a note.

    An ML-DSA-44 line of a wrong length counts for nothing; on a pass it adds format to bad."""
    cands, seen = [], set()
    for name, raw in note.sigs:
        keys = [k for k in trust.keys if "checkpoint" in k.uses and k.name == name and k.id4 == raw[:4]]
        if keys and (name, raw) not in seen:
            seen.add((name, raw))
            cands.append((raw, keys))
    if not cands:
        return None, "key_unknown"
    noted_alg = noted_retired = malformed = False
    counted = {}
    for raw, keys in cands:
        usable = [k for k in keys if k.algorithm is not None and k.algorithm in trust.accept]
        if not usable:
            noted_alg = True
            continue
        sized = [k for k in usable if len(raw) == (2432 if k.algorithm == "ML-DSA-44" else 68)]
        if not sized:
            if any(k.algorithm != "ML-DSA-44" for k in usable):
                return None, "signature"
            malformed = True
            continue
        good = [k for k in sized if (ml_dsa_line_ok(k.pk, k.name, raw, note) if k.algorithm == "ML-DSA-44"
                                     else ed25519_verify(k.pk, note.body, raw[4:]))]
        if not good:
            return None, "signature"
        key = good[0]
        if key.out_of_bound("count", note.size):
            noted_retired = True
            continue
        counted[key.pk] = key
    if len(counted) >= trust.required:
        if malformed:
            bad.add("format")
        return sorted(counted.values(), key=lambda k: k.pk), None
    if noted_alg:
        return None, "policy_algorithm"
    if noted_retired:
        return None, "key_retired"
    return None, "format" if malformed else "policy_threshold"


def missing_algorithms(trust, verified):
    """The algorithms the trust file requires and no verified signature has."""
    return set(trust.required_algorithms or ()) - verified


def single_signature(trust, key_id, msg, sig, use):
    """The class of the first failing step, or None. Position is checked by the caller."""
    key = trust.by_key_id.get(key_id)
    if key is None or use not in key.uses:
        return None, "key_unknown"
    if key.algorithm is None or key.algorithm not in trust.accept:
        return None, "policy_algorithm"
    if not ed25519_verify(key.pk, msg, sig):
        return None, "signature"
    return key, None


# --------------------------------------------------------------------------
# Witness policy (C2SP tlog-policy) and cosignatures (C2SP tlog-cosignature)

POLICY_CAP = 32
RE_POLICY_CONTROL = re.compile(rb"[\x00-\x08\x0b-\x1f\x7f]")


class Witness:
    def __init__(self, name, key_name, type_byte, pk):
        self.name = name
        self.key_name = key_name
        self.type_byte = type_byte
        self.pk = pk


class Policy:
    def __init__(self):
        self.path = ""
        self.sha256 = ""
        self.groups = []      # (name, k, members) in definition order
        self.quorum = None    # None: quorum none
        self.by_line = {}     # (key name, id4) -> witnesses

    def met(self, names):
        have = set(names)
        for name, k, members in self.groups:
            if sum(1 for m in members if m in have) >= k:
                have.add(name)
        return self.quorum in have

    def under(self):
        """The quorum name and every name below it."""
        names = {self.quorum}
        for name, _k, members in reversed(self.groups):
            if name in names:
                names.update(members)
        return names


def policy_vkey(token, refuse):
    try:
        parts = token.decode("utf-8").split("+", 2)
    except UnicodeDecodeError:
        refuse("a vkey is not UTF-8")
    if len(parts) != 3 or re.fullmatch(r"[^\s+]+", parts[0]) is None or re.fullmatch(r"[0-9a-f]{8}", parts[1]) is None:
        refuse("a vkey must be <name>+<8 hex>+<base64>")
    try:
        raw = b64canon(parts[2])
    except Reject:
        refuse("vkey key text is not canonical base64")
    if len(raw) < 2:
        refuse("vkey key text is too short")
    type_byte, pk = raw[0], raw[1:]
    if type_byte in (1, 4) and (len(pk) != 32 or not public_key_ok(pk)):
        refuse("an Ed25519 key is 32 bytes, canonical and not of small order")
    if type_byte == 6 and len(pk) != 1312:
        refuse("an ML-DSA-44 key is 1312 bytes")
    id4 = bytes.fromhex(parts[1])
    if type_byte in (1, 4, 6) and id4_of(parts[0], type_byte, pk) != id4:
        refuse("vkey id is not derived from the key")
    return parts[0], type_byte, pk, id4


def load_policy(path, trust, lim):
    def refuse(rule):
        raise Halt("input_unreadable", "witness policy %s: %s" % (esc(path), rule))

    def limit(rule):
        raise Halt("input_limit", "witness policy: more than %s" % rule)

    data = read_whole_file(path, "witness policy", lim.document_bytes)
    if RE_POLICY_CONTROL.search(data) is not None:
        refuse("a control character other than tab and newline")
    pol = Policy()
    pol.path = path
    pol.sha256 = sha256(data).hex()
    names = {b"none"}
    grouped, logs, witnesses = set(), set(), set()
    quorum_lines = 0
    for line in io.BytesIO(data):
        line = line.rstrip(b"\n")
        if len(line) > lim.line_bytes:
            limit("%d bytes in a line" % lim.line_bytes)
        line = line.strip(b" \t")
        if not line or line.startswith(b"#"):
            continue
        # A valid line has far fewer fields; a longer one ends in a field that names nothing.
        f = re.split(rb"[ \t]+", line, maxsplit=2 * POLICY_CAP + 8)
        if f[0] == b"log" and len(f) in (2, 3):
            pk = policy_vkey(f[1], refuse)[2]
            if pk in logs:
                refuse("a log key is listed twice")
            logs.add(pk)
            if len(logs) > POLICY_CAP:
                refuse("more than %d logs" % POLICY_CAP)
        elif f[0] == b"witness" and len(f) in (3, 4):
            key_name, type_byte, pk, id4 = policy_vkey(f[2], refuse)
            if f[1] in names:
                refuse("a name is defined twice")
            if pk in witnesses:
                refuse("a witness key is listed twice")
            if key_name == trust.origin or any(k.pk == pk for k in trust.keys):
                refuse("a witness has a key the trust file pins, or the origin as its name")
            names.add(f[1])
            witnesses.add(pk)
            if len(witnesses) > POLICY_CAP:
                refuse("more than %d witnesses" % POLICY_CAP)
            pol.by_line.setdefault((key_name, id4), []).append(Witness(f[1], key_name, type_byte, pk))
        elif f[0] == b"group" and len(f) >= 4:
            name, how, members = f[1], f[2], f[3:]
            if name in names:
                refuse("a name is defined twice")
            for m in members:
                if m == b"none" or m not in names:
                    refuse("a group member is not defined above")
                if m in grouped:
                    refuse("a name is a group member twice")
                grouped.add(m)
            if how == b"all":
                k = len(members)
            elif how == b"any":
                k = 1
            elif re.fullmatch(rb"[0-9]{1,4}", how) is not None and 1 <= int(how) <= len(members):
                k = int(how)
            else:
                refuse("a group threshold must be all, any or 1 to the number of members")
            names.add(name)
            pol.groups.append((name, k, members))
            if len(pol.groups) > POLICY_CAP:
                refuse("more than %d groups" % POLICY_CAP)
        elif f[0] == b"quorum" and len(f) == 2:
            quorum_lines += 1
            if quorum_lines > 1:
                refuse("two quorum lines")
            if f[1] != b"none":
                if f[1] not in names:
                    refuse("the quorum name is not defined above")
                pol.quorum = f[1]
        else:
            refuse("a line that is not a log, witness, group or quorum line")
    if quorum_lines != 1:
        refuse("no quorum line")
    return pol


def cosignatures(note, policy):
    """([(witness, time)] of the verified lines, failure classes) for the policy witnesses on a note."""
    lines, bad, seen = [], set(), set()
    for name, raw in note.sigs:
        if (name, raw) in seen:
            continue
        seen.add((name, raw))
        known = [w for w in policy.by_line.get((name, raw[:4]), ()) if w.type_byte in (4, 6)]
        if not known:
            continue
        sized = [w for w in known if len(raw) == (2432 if w.type_byte == 6 else 76)]
        if not sized:
            bad.add("format")
            continue
        ts = int.from_bytes(raw[4:12], "big")
        msg = b"cosignature/v1\ntime %d\n" % ts + note.body
        good = [w for w in sized if (ml_dsa_line_ok(w.pk, w.key_name, raw, note) if w.type_byte == 6
                                     else ed25519_verify(w.pk, msg, raw[12:]))]
        if not good:
            bad.add("witness_signature")
        lines.extend((w, ts) for w in good)
    return lines, bad


def judge_quorum(policy, lines, after):
    """'met', 'stale', 'not_met', or 'not_checked' for quorum none."""
    if policy.quorum is None:
        return "not_checked"
    if not policy.met(w.name for w, _t in lines):
        return "not_met"
    if after is not None and not policy.met(w.name for w, t in lines if t >= after):
        return "stale"
    return "met"


# --------------------------------------------------------------------------
# Inclusion-proof export (C2SP tlog-proof)

SCHEMA_INCLUSION = "maos.inclusion-record.v1"
PROOF_MAGIC = b"c2sp.org/tlog-proof@v1"
PROOF_PATH_CAP = 63


def parse_tlog_proof(data, lim):
    """(extra bytes, leaf index, audit path, note bytes); the extra line is required here. Reject on a breach."""
    head, sep, note = data.partition(b"\n\n")
    if not sep or head.count(b"\n") > PROOF_PATH_CAP + 2:
        raise Reject()
    lines = head.split(b"\n")
    if any(len(x) > lim.line_bytes for x in lines):
        raise Halt("input_limit", "a line of the inclusion proof is longer than %d bytes" % lim.line_bytes)
    if len(lines) < 3 or lines[0] != PROOF_MAGIC or not lines[1].startswith(b"extra ") \
            or not lines[2].startswith(b"index "):
        raise Reject()
    num = lines[2][6:].decode("latin-1")
    if RE_NUM.fullmatch(num) is None or len(num) > 20 or int(num) > U64_MAX:
        raise Reject()
    path = [b64canon(x.decode("latin-1")) for x in lines[3:]]
    if any(len(h) != 32 for h in path):
        raise Reject()
    return b64canon(lines[1][6:].decode("latin-1")), int(num), path, note


# --------------------------------------------------------------------------
# Container: directory, tar, tar.gz


def esc(s):
    """Printable ASCII form of untrusted text, for messages and report lines."""
    out = []
    for ch in s:
        o = ord(ch)
        if 32 <= o < 127:
            out.append(ch)
        elif o < 256:
            out.append("\\x%02x" % o)
        elif o < 0x10000:
            out.append("\\u%04x" % o)
        else:
            out.append("\\U%08x" % o)
    return "".join(out)


def open_regular(path, what, nofollow=False):
    """Open a regular file for reading without ever blocking on a FIFO or following a link."""
    flags = os.O_RDONLY
    if hasattr(os, "O_NONBLOCK"):
        flags |= os.O_NONBLOCK
    if nofollow and hasattr(os, "O_NOFOLLOW"):
        flags |= os.O_NOFOLLOW
    try:
        fd = os.open(path, flags)
    except OSError:
        raise Halt("input_unreadable", "%s: cannot open %s" % (what, esc(path)))
    try:
        if (os.fstat(fd).st_mode & 0o170000) != 0o100000:
            raise Halt("input_unreadable", "%s: %s is not a regular file" % (what, esc(path)))
        return os.fdopen(fd, "rb")
    except BaseException:
        os.close(fd)
        raise


def read_whole_file(path, what, cap):
    """At most cap bytes (the document limit) of a regular file; one more byte is a limit."""
    f = open_regular(path, what)
    parts = []
    got = 0
    try:
        while True:
            chunk = f.read(min(CHUNK, cap + 1 - got))
            if not chunk:
                break
            got += len(chunk)
            if got > cap:
                raise Halt("input_limit", "%s: larger than %d bytes" % (what, cap))
            parts.append(chunk)
    except OSError:
        raise Halt("input_unreadable", "%s: cannot read %s" % (what, esc(path)))
    finally:
        f.close()
    return b"".join(parts)


class Slice(io.RawIOBase):
    """Read-only window [start, start + size) of a seekable stream."""

    def __init__(self, fo, start, size):
        io.RawIOBase.__init__(self)
        self.fo = fo
        self.start = start
        self.size = size
        self.pos = 0

    def readable(self):
        return True

    def readinto(self, b):
        n = min(len(b), self.size - self.pos)
        if n <= 0:
            return 0
        self.fo.seek(self.start + self.pos)
        data = self.fo.read(n)
        b[:len(data)] = data
        self.pos += len(data)
        return len(data)


class GzOpener(tarfile.TarFile):
    """Only a gzip byte stream is wanted from the library: no header is ever parsed by it."""

    def next(self):
        return None


RE_OCTAL = re.compile(rb"[0-7]{11}")


def tar_header(blk):
    """(name, size) of a ustar header block that holds a regular file, or None for a zero block.

    Every other entry type is refused here, before any body is read."""
    if blk.count(0) == 512:
        return None
    field = blk[148:156].strip(b"\0 ")
    if re.fullmatch(rb"[0-7]+", field) is None:
        raise Halt("input_unreadable", "tar header checksum is not octal")
    if int(field, 8) != sum(blk[:148]) + 256 + sum(blk[156:]):
        raise Halt("input_unreadable", "tar header checksum differs")
    if blk[257:262] != b"ustar":
        raise Halt("input_unreadable", "tar header is not ustar")
    if blk[156:157] not in (b"0", b"\0"):
        raise Halt("input_unreadable", "tar entry type %s is not a regular file" % esc(repr(blk[156:157])))
    size = blk[124:135]
    if RE_OCTAL.fullmatch(size) is None or blk[135:136] not in (b"\0", b" "):
        raise Halt("input_unreadable", "tar entry size is not an 11-digit octal ustar field")
    name = blk[0:100].split(b"\0")[0]
    prefix = blk[345:500].split(b"\0")[0]
    if prefix:
        name = prefix + b"/" + name
    return name.decode("latin-1"), int(size, 8)


class Container:
    def __init__(self, path, lim):
        self.path = path
        self.lim = lim
        self.form = ""
        self.names = []
        self.sizes = {}
        self.digest = {}
        self.cache = {}
        self._cache_bytes = 0
        self._total = 0
        self._paths = {}
        self._where = {}
        self._fo = None
        self._tf = None

    # ---- scanning (first pass: limits, form rules, digests) ----

    def scan(self):
        path = self.path
        if os.path.isdir(path):
            self.form = "directory"
            self._scan_dir()
        elif os.path.isfile(path):
            self._fo = open_regular(path, "bundle")
            try:
                magic = self._fo.read(2)
                self._fo.seek(0)
            except OSError:
                raise Halt("input_unreadable", "cannot read " + esc(path))
            if magic == b"\x1f\x8b":
                self.form = "tar.gz"
                self._scan_tar(True)
            else:
                self.form = "tar"
                self._scan_tar(False)
        else:
            raise Halt("input_unreadable", "bundle not found: " + esc(path))

    def _admit(self, name, size):
        if len(self.names) + 1 > self.lim.tar_members:
            raise Halt("input_limit", "more than %d members" % self.lim.tar_members)
        if size > self.lim.member_bytes:
            raise Halt("input_limit", "member %s is larger than %d bytes" % (esc(name), self.lim.member_bytes))
        if self._total + size > self.lim.total_bytes:
            raise Halt("input_limit", "members total more than %d bytes" % self.lim.total_bytes)

    def _scan_dir(self):
        found = []
        limit = self.lim.tar_members

        def walk(rel, full, top):
            try:
                it = os.scandir(full)
            except OSError:
                raise Halt("input_unreadable", "cannot list " + esc(full))
            with it:
                for e in it:
                    name = rel + e.name
                    if e.is_symlink():
                        raise Halt("input_unreadable", "symbolic link in the bundle: " + esc(name))
                    if e.is_dir(follow_symlinks=False):
                        if top and e.name == "manifests":
                            walk("manifests/", e.path, False)
                            continue
                        raise Halt("input_unreadable", "directory in the bundle: " + esc(name))
                    if not e.is_file(follow_symlinks=False):
                        raise Halt("input_unreadable", "not a regular file: " + esc(name))
                    if ALLOWED_MEMBER.fullmatch(name) is None:
                        raise Halt("input_unreadable", "name outside the allow-list: " + esc(name))
                    found.append((name, e.path))
                    if len(found) > limit:
                        raise Halt("input_limit", "more than %d members" % limit)

        walk("", self.path, True)
        found.sort()
        for name, full in found:
            f = open_regular(full, "member " + name, True)
            try:
                size = os.fstat(f.fileno()).st_size
                self._admit(name, size)
                self._paths[name] = full
                self._consume(name, f, size)
            except OSError:
                raise Halt("input_unreadable", "cannot read member " + esc(name))
            finally:
                f.close()

    def _scan_tar(self, gz):
        fo = self._fo
        try:
            if gz:
                self._tf = GzOpener.gzopen(self.path, "r", fileobj=fo)
                fo = self._tf.fileobj
            pos = 0
            while True:
                blk = fo.read(512)
                if len(blk) != 512:
                    raise Halt("input_unreadable", "the tar archive is cut or has no end marker")
                head = tar_header(blk)
                if head is None:
                    break
                name, size = head
                if ALLOWED_MEMBER.fullmatch(name) is None:
                    raise Halt("input_unreadable", "name outside the allow-list: " + esc(name))
                if name in self.sizes:
                    raise Halt("input_unreadable", "repeated member name: " + esc(name))
                self._admit(name, size)
                start = pos + 512
                self._where[name] = (start, size)
                self._consume(name, Slice(fo, start, size), size)
                pad = (-size) % 512
                if size + pad and len(fo.read(pad)) != pad:
                    raise Halt("input_unreadable", "the tar archive is cut inside a member")
                pos = start + size + pad
            self._tar_end(fo, pos + 512, gz)
        except Halt:
            raise
        except Exception:
            raise Halt("input_unreadable", "the container cannot be read as a tar" + (".gz" if gz else ""))

    def _tar_end(self, fo, after_first, gz):
        """A second zero block, then only zero bytes; a gzip file holds exactly one member."""
        rest = 0
        while True:
            chunk = fo.read(CHUNK)
            if not chunk:
                break
            if chunk.strip(b"\0"):
                raise Halt("input_unreadable", "data after the end of the tar archive")
            rest += len(chunk)
            if after_first + rest > self.lim.total_bytes + (1 << 20):
                raise Halt("input_limit", "padding after the archive is too long")
        if rest < 512:
            raise Halt("input_unreadable", "the tar archive has no end marker")
        if gz:
            raw = self._fo
            raw.seek(-4, 2)
            isize = int.from_bytes(raw.read(4), "little")
            if (after_first + rest) & 0xFFFFFFFF != isize:
                raise Halt("input_unreadable", "gzip holds more than one member or data after its member")

    def _consume(self, name, f, size):
        h = hashlib.sha256()
        n = 0
        cur = 0
        jsonl = name in JSONL_MEMBERS
        maxline = self.lim.line_bytes
        small = size <= CACHE_MEMBER_CAP and size <= self.lim.document_bytes
        keep = [] if (small and self._cache_bytes + size <= CACHE_TOTAL_CAP) else None
        while True:
            chunk = f.read(CHUNK)
            if not chunk:
                break
            n += len(chunk)
            if n > self.lim.member_bytes or self._total + n > self.lim.total_bytes:
                raise Halt("input_limit", "member %s exceeds a size limit" % esc(name))
            h.update(chunk)
            if jsonl:
                parts = chunk.split(b"\n")
                if len(parts) == 1:
                    cur += len(chunk)
                else:
                    if cur + len(parts[0]) > maxline:
                        raise Halt("input_limit", "a line of %s is longer than %d bytes" % (name, maxline))
                    for p in parts[1:-1]:
                        if len(p) > maxline:
                            raise Halt("input_limit", "a line of %s is longer than %d bytes" % (name, maxline))
                    cur = len(parts[-1])
                if cur > maxline:
                    raise Halt("input_limit", "a line of %s is longer than %d bytes" % (name, maxline))
            if keep is not None:
                keep.append(chunk)
        if n != size:
            raise Halt("input_unreadable", "member %s is shorter than its header says" % esc(name))
        self._total += n
        self.names.append(name)
        self.sizes[name] = n
        self.digest[name] = (h.hexdigest(), n)
        if keep is not None:
            self.cache[name] = b"".join(keep)
            self._cache_bytes += n

    # ---- reading (later passes) ----

    def has(self, name):
        return name in self.sizes

    def stream(self, name):
        if name in self.cache:
            return io.BytesIO(self.cache[name])
        if self.form == "directory":
            return open_regular(self._paths[name], "member " + name, True)
        fo = self._tf.fileobj if self._tf is not None else self._fo
        start, size = self._where[name]
        return io.BufferedReader(Slice(fo, start, size))

    def read_whole(self, name):
        """The member's bytes; a member over the document limit is a limit."""
        if self.sizes[name] > self.lim.document_bytes:
            raise Halt("input_limit", "member %s is larger than %d bytes to read whole" % (name, self.lim.document_bytes))
        if name in self.cache:
            return self.cache[name]
        f = self.stream(name)
        try:
            return f.read()
        finally:
            f.close()

    def lines(self, name):
        """Yield the lines of a member without their LF; a cut last line is input_unreadable."""
        maxline = self.lim.line_bytes
        ask = min(maxline, self.sizes[name]) + 2
        f = self.stream(name)
        try:
            while True:
                line = f.readline(ask)
                if not line:
                    return
                has_lf = line.endswith(b"\n")
                if len(line) - (1 if has_lf else 0) > maxline:
                    raise Halt("input_limit", "a line of %s is longer than %d bytes" % (name, maxline))
                if not has_lf:
                    raise Halt("input_unreadable", "%s: the last line is not closed by LF" % name)
                yield line[:-1]
        finally:
            f.close()

    def single_line_json(self, name, strict):
        data = self.read_whole(name)
        if not data.endswith(b"\n"):
            raise Halt("input_unreadable", "%s: the line is not closed by LF" % name)
        if data.count(b"\n") != 1:
            raise Halt("input_unreadable", "%s: must be one JSON line" % name)
        return strict.loads(data, name)

    def close(self):
        for f in (self._tf, self._fo):
            if f is not None:
                try:
                    f.close()
                except Exception:
                    pass


# --------------------------------------------------------------------------
# Typed values, rows, receipts


def typed_json(v, text_hex_utf8_ok=False):
    """The typed encoding of a JSON-shaped column value (leaf_and_tree.typed_value)."""
    if v is None:
        return b"\x00"
    t = type(v)
    if t is bool:
        raise Halt("input_unreadable", "a boolean stands where a column value is expected")
    if t is int:
        if v < I64_MIN or v > I64_MAX:
            raise Reject()
        return b"\x01" + v.to_bytes(8, "big", signed=True)
    if t is str:
        b = v.encode("utf-8")
        return b"\x03" + u64(len(b)) + b
    if t is dict and len(v) == 1:
        (k, x), = v.items()
        if k == "real_bits":
            return b"\x02" + unhex(x, 8)
        if k == "text_hex":
            b = unhex(x)
            if not text_hex_utf8_ok and is_utf8(b):
                raise Reject()
            return b"\x03" + u64(len(b)) + b
        if k == "hex":
            b = unhex(x)
            return b"\x04" + u64(len(b)) + b
    raise Reject()


ROW_ALWAYS = ("t", "index", "id", "frame_id", "timestamp_ns", "spirit_pid", "boot_nonce", "kind", "origin")
ROW_SALT_KEYS = frozenset(ROW_ALWAYS + ("from_spirit_id", "to_spirit_id", "capability_token", "intent",
                                        "correlation_id", "payload", "leaf", "salt"))
ROW_PC_KEYS = frozenset(ROW_ALWAYS + ("payload", "leaf", "pc"))
COMMITTED = ("from_spirit_id", "to_spirit_id", "capability_token", "intent", "correlation_id")
CLEAR = ("timestamp_ns", "spirit_pid", "boot_nonce", "kind", "origin")


class Row:
    pass


def parse_row(rec):
    """Shape checks and the recomputed leaf of a row record. Raises Reject on a breach."""
    keys = set(rec)
    if keys == ROW_SALT_KEYS:
        is_salt = True
    elif keys == ROW_PC_KEYS:
        is_salt = False
    else:
        raise Reject()
    r = Row()
    r.is_salt = is_salt
    r.id = as_int(rec["id"])
    frame = typed_json(rec["frame_id"])
    if frame[0] != 4 or len(frame) != 9 + 16:
        raise Reject()
    r.frame_hex = frame[9:].hex()
    clear = b"".join(typed_json(rec[c]) for c in CLEAR)
    pay = rec["payload"]
    r.payload = None
    if type(pay) is dict and set(pay) == {"hex"}:
        raise Reject()                     # a BLOB payload has one form: the base64 string
    if type(pay) is str:
        r.payload = b64canon(pay)
        pay_enc = b"\x04" + u64(len(r.payload)) + r.payload
    else:
        pay_enc = typed_json(pay, True)
    leaf = rec["leaf"]
    if type(leaf) is not str or RE_HEX64.fullmatch(leaf) is None:
        raise Reject()
    r.pc = None
    if is_salt:
        salt = unhex(rec["salt"], 16)
        committed = b"".join(typed_json(rec[c]) for c in COMMITTED)
        commitment = sha256(b"maos.tlog.payload.v1\x00" + salt + committed + pay_enc)
    else:
        if type(rec["pc"]) is not str or RE_HEX64.fullmatch(rec["pc"]) is None:
            raise Reject()
        r.pc = rec["pc"]
        commitment = bytes.fromhex(r.pc)
    row_v1 = b"MAOSROW1" + u64(r.id) + frame + clear + commitment
    r.computed_leaf = leaf_hash(row_v1).hex()
    return r


RECEIPT_GRAMMAR = {
    "scrub": (("log_id", "h32"), ("insertion_id", "n"), ("frame_id", "h32"), ("scrub_seq", "n"),
              ("pc", "h64|none"), ("replacement_sha256", "h64"), ("prev_replacement_sha256", "h64|none"),
              ("signed_at_size", "n")),
    "expiry": (("log_id", "h32"), ("seq", "n"), ("after_id", "n"), ("first_id", "n"), ("last_id", "n"),
               ("row_count", "n"), ("leaf_index", "n"), ("leaf_count", "n"), ("manifest_sha256", "h64"),
               ("nodes_sha256", "h64"), ("keep_days", "n"), ("now_ns", "n"), ("signed_at_size", "n")),
    "backfill": (("log_id", "h32"), ("leaf_count_at_backfill", "n"), ("gaps_sha256", "h64"),
                 ("signed_at_size", "n")),
    "resume": (("log_id", "h32"), ("resumed_size", "n"), ("resumed_root", "h64"), ("abandoned_size", "n|unknown"),
               ("abandoned_root", "h64|unknown"), ("signed_at_size", "n")),
}


def _receipt_value(kind, text, digits):
    for alt in kind.split("|"):
        if alt == "none" or alt == "unknown":
            if text == alt:
                return None
        elif alt == "n":
            if re.fullmatch(r"[0-9]+", text) is not None and len(text) > digits:
                raise Halt("input_limit", "a receipt number of more than %d digits" % digits)
            if RE_NUM.fullmatch(text) and int(text) <= U64_MAX:
                return int(text)
        elif alt == "h32":
            if RE_HEX32.fullmatch(text):
                return text
        elif alt == "h64":
            if RE_HEX64.fullmatch(text):
                return text
    raise Reject()


class Receipt:
    pass


def parse_receipt(obj, digits):
    if type(obj) is not dict or set(obj) != {"type", "body", "key_id", "signature"}:
        raise Reject()
    rc = Receipt()
    rc.type = obj["type"]
    if type(rc.type) is not str or rc.type not in RECEIPT_GRAMMAR:
        raise Reject()
    body = obj["body"]
    if type(body) is not str or not body.endswith("\n"):
        raise Reject()
    lines = body.split("\n")[:-1]
    grammar = RECEIPT_GRAMMAR[rc.type]
    if len(lines) != 1 + len(grammar) or lines[0] != "maos.receipt.%s.v1" % rc.type:
        raise Reject()
    rc.f = {}
    for ln, (name, kind) in zip(lines[1:], grammar):
        prefix = name + "="
        if not ln.startswith(prefix):
            raise Reject()
        rc.f[name] = _receipt_value(kind, ln[len(prefix):], digits)
    rc.key_id = as_hex(obj["key_id"], RE_HEX32)
    rc.sig = bytes.fromhex(as_hex(obj["signature"], re.compile(r"[0-9a-f]{128}")))
    try:
        rc.body = body.encode("utf-8")
    except UnicodeEncodeError:
        raise Reject()
    rc.key = None
    return rc


# --------------------------------------------------------------------------
# Manifests


MANIFEST_INT_U64 = ("seq", "row_count")
MANIFEST_INT_I64 = ("after_rowid", "first_rowid", "last_rowid", "min_timestamp_ns", "max_timestamp_ns")
MANIFEST_STR = ("file", "file_sha256", "content_digest", "merkle_root")
MANIFEST_OPT_STR = ("prev_manifest_sha256", "region", "host")
MANIFEST_OPT_LIST = ("supersedes", "scrubbed_frame_ids")


def manifest_projection(obj, schema=SCHEMA_MANIFEST):
    """The signed projection of a manifest object: (preimage bytes, digest) or None if no manifest of the schema."""
    if type(obj) is not dict or obj.get("schema_version") != schema:
        return None
    keep = {"schema_version": schema}
    for k in MANIFEST_INT_U64 + MANIFEST_INT_I64:
        v = obj.get(k)
        lo, hi = (0, U64_MAX) if k in MANIFEST_INT_U64 else (I64_MIN, I64_MAX)
        if type(v) is not int or v < lo or v > hi:
            return None
        keep[k] = v
    for k in MANIFEST_STR:
        if type(obj.get(k)) is not str:
            return None
        keep[k] = obj[k]
    for k in MANIFEST_OPT_STR:
        v = obj.get(k)
        if v is None:
            continue
        if type(v) is not str:
            return None
        keep[k] = v
    for k in MANIFEST_OPT_LIST:
        if k not in obj:
            continue
        v = obj[k]
        if type(v) is not list or any(type(x) is not str for x in v):
            return None
        if v:
            keep[k] = v
    pre = json.dumps(keep, ensure_ascii=False, separators=(",", ":"), sort_keys=True).encode("utf-8")
    return pre, sha256(pre)


def real_time(text):
    """True when an RFC 3339 UTC time to the second (YYYY-MM-DDTHH:MM:SSZ) names a real date and time."""
    y, mo, d = int(text[0:4]), int(text[5:7]), int(text[8:10])
    hh, mi, ss = int(text[11:13]), int(text[14:16]), int(text[17:19])
    leap = y % 4 == 0 and (y % 100 != 0 or y % 400 == 0)
    days = (31, 29 if leap else 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31)
    return 1 <= mo <= 12 and 1 <= d <= days[mo - 1] and hh <= 23 and mi <= 59 and ss <= 59


def manifest_v2_signature_ok(obj, digest, trust):
    """A v2 manifest: a non-empty signature list, no signature_block, every required algorithm verified."""
    sigs = obj.get("signatures")
    if "signature_block" in obj or type(sigs) is not list or not sigs:
        return False
    if any(type(e) is not dict or e.get("algorithm") not in ("Ed25519", "ML-DSA-44") for e in sigs):
        return False
    good = set()
    for e in sigs:
        alg, kid, sg = e["algorithm"], e.get("key_id"), e.get("signature")
        if alg in good or type(kid) is not str or type(sg) is not str or RE_HEX32.fullmatch(kid) is None:
            continue
        if len(sg) != (4840 if alg == "ML-DSA-44" else 128) or RE_HEX_EVEN.fullmatch(sg) is None:
            continue
        key = trust.by_key_id.get(kid)
        if key is None or "manifest" not in key.uses or key.retired:
            continue
        if key.algorithm != alg or alg not in trust.accept:
            continue
        raw = bytes.fromhex(sg)
        if (ml_dsa_44_verify(key.pk, digest, MANIFEST_V2_CONTEXT, raw) if alg == "ML-DSA-44"
                else ed25519_verify(key.pk, digest, raw)):
            good.add(alg)
    return bool(good) and not missing_algorithms(trust, good)


def manifest_signature_ok(obj, digest, trust):
    """signature_list.segment_manifest.verify"""
    if "signatures" in obj:
        sigs = obj["signatures"]
        if type(sigs) is not list:
            return False
        for e in sigs:
            if type(e) is not dict:
                continue
            kid, sg = e.get("key_id"), e.get("signature")
            if type(kid) is not str or type(sg) is not str or RE_HEX32.fullmatch(kid) is None:
                continue
            if re.fullmatch(r"[0-9a-f]{128}", sg) is None:
                continue
            key = trust.by_key_id.get(kid)
            if key is None or "manifest" not in key.uses or key.retired:
                continue
            if key.algorithm is None or key.algorithm not in trust.accept or e.get("algorithm") != key.algorithm:
                continue
            if ed25519_verify(key.pk, digest, bytes.fromhex(sg)):
                return True
        return False
    blk = obj.get("signature_block")
    if type(blk) is not dict:
        return False
    pub, sg = blk.get("attester_pubkey"), blk.get("signature")
    if type(pub) is not str or type(sg) is not str:
        return False
    if re.fullmatch(r"[0-9a-f]{64}", pub) is None or re.fullmatch(r"[0-9a-f]{128}", sg) is None:
        return False
    pk = bytes.fromhex(pub)
    for key in trust.keys:
        if key.pk == pk and "manifest" in key.uses and not key.retired and key.algorithm is not None \
                and key.algorithm in trust.accept:
            return ed25519_verify(pk, digest, bytes.fromhex(sg))
    return False


# --------------------------------------------------------------------------
# The verification run


def _share(num, den):
    if den <= 0:
        return None
    return {"numerator": num, "denominator": den, "percent": "%d.%04d" % divmod(num * 1000000 // den, 10000)}


class Run:
    def __init__(self, args, lim, out):
        self.args = args
        self.lim = lim
        self.out = out
        self.strict = Strict(lim)
        self.classes = set()
        self.trust = None
        self.cont = None
        self.head_size = None
        self.head_signed_at_ns = None
        self.head_keys = []
        self.head_classes = set()
        self.index_key = None
        self.boundary = None
        self.counts = None
        self.payload_states = None
        self.resumed = []
        self.expiries = []
        self.excluded = []
        self.consistency = "not checked"
        self.tail_rows = 0
        self.notes = []
        self.root_ok = False
        self.runs = []
        self.individual = []
        self.rows_fh = None
        self.rows_partial = None
        self.rows_checked = False
        self._gaps_digest = hashlib.sha256()
        self.policy = None
        self.head_note = None
        self.witness_state = None
        self.witness_lines = []
        self.witnessed_through = None
        self.witness_checkpoint = None
        self.witness_checkpoint_text = None
        self.earlier_text = None
        self.proof_row = None

    def _exclude(self, kind, first_index, last_index, first_id, last_id, accepted, cls, keep_days=None, now_ns=None):
        self.excluded.append({"kind": kind, "first_index": first_index, "last_index": last_index,
                              "first_id": first_id, "last_id": last_id, "accepted": accepted, "class": cls,
                              "keep_days": keep_days, "now_ns": now_ns})

    def _note_row(self, index, rid, verdict, state, cls):
        """Account one judged row: runs of consecutive verified rows, every other row on its own."""
        if type(rid) is not int:
            rid = None
        if self.rows_fh is not None:
            self.rows_fh.write(json.dumps({"index": index, "id": rid, "verdict": verdict, "payload_state": state,
                                           "class": cls}, separators=(",", ":")) + "\n")
        if verdict == "tail":
            return
        if verdict == "verified":
            last = self.runs[-1] if self.runs else None
            if last is not None and last["payload_state"] == state and last["last_index"] == index - 1:
                last["last_index"] = index
                last["last_id"] = rid
            else:
                self.runs.append({"first_index": index, "last_index": index, "first_id": rid, "last_id": rid,
                                  "payload_state": state})
        else:
            self.individual.append({"index": index, "id": rid, "verdict": verdict, "payload_state": state,
                                    "class": cls})

    def open_rows(self):
        if self.args.rows is None:
            return
        base = os.path.abspath(self.args.rows)
        for _ in range(16):
            name = os.path.join(os.path.dirname(base), ".%s.%s.tmp" % (os.path.basename(base), os.urandom(6).hex()))
            try:
                fd = os.open(name, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            except FileExistsError:
                continue
            except OSError:
                raise Halt("input_unreadable", "cannot create a temporary file for " + esc(self.args.rows))
            self.rows_partial = name
            self.rows_fh = os.fdopen(fd, "w", encoding="utf-8", newline="\n")
            return
        raise Halt("input_unreadable", "cannot create a temporary file for " + esc(self.args.rows))

    def check_rows_target(self):
        """The row file may never alias an input: refused before anything is written."""
        a = self.args
        if a.rows is None:
            return
        target = os.path.realpath(a.rows)
        others = (a.consistent_with, a.witness_policy, a.witness_checkpoint)
        for p in [a.bundle, a.trust] + [p for p in others if p is not None]:
            real = os.path.realpath(p).rstrip(os.sep)
            same = False
            try:
                same = os.path.exists(a.rows) and os.path.exists(p) and os.path.samefile(a.rows, p)
            except OSError:
                pass
            if same or target == real or target.startswith(real + os.sep):
                raise Halt("input_unreadable", "--rows names an input or a path inside the bundle: " + esc(a.rows))
        self.rows_checked = True

    def finish_rows(self, keep):
        """Publish the row file (rename of the temporary file) only when keep; else leave no file.

        A failure to close or rename is a Halt (exit 2) after the temporary file is removed."""
        if self.args.rows is None or not self.rows_checked:
            return
        fh, self.rows_fh = self.rows_fh, None
        partial, self.rows_partial = self.rows_partial, None
        failed = False
        try:
            if fh is not None:
                fh.close()
            if keep and partial is not None:
                os.replace(partial, self.args.rows)
                partial = None
        except OSError:
            failed = True
        if partial is not None:
            try:
                os.remove(partial)
            except OSError:
                pass
        if failed:
            raise Halt("input_unreadable", "cannot write " + esc(self.args.rows))
        if not keep:
            try:
                os.remove(self.args.rows)
            except OSError:
                pass

    # ---- stage a and b ----

    def stage_a(self):
        a = self.args
        bundle = a.bundle
        if bundle is not None and os.path.isdir(bundle):
            b = os.path.realpath(bundle).rstrip(os.sep)
            t = os.path.realpath(a.trust)
            if t == b or t.startswith(b + os.sep):
                raise Halt("trust_inside_bundle", "the trust file lies inside the bundle directory")
            for p, what in ((a.consistent_with, "the supplied head"), (a.witness_policy, "the witness policy"),
                            (a.witness_checkpoint, "the witness checkpoint")):
                if p is None:
                    continue
                n = os.path.realpath(p)
                if n == b or n.startswith(b + os.sep):
                    raise Halt("trust_inside_bundle", what + " lies inside the bundle directory")
        self.trust = load_trust(a.trust, self.strict)
        if a.witness_policy is not None:
            self.policy = load_policy(a.witness_policy, self.trust, self.lim)
        if bundle is None:
            return
        self.cont = Container(bundle, self.lim)
        self.cont.scan()

    def stage_proof(self):
        """--inclusion-proof: the checkpoint, its witnesses, then the leaf of the record against the audit path."""
        trust = self.trust
        data = read_whole_file(self.args.inclusion_proof, "inclusion proof", self.lim.document_bytes)
        try:
            extra, index, path, note_bytes = parse_tlog_proof(data, self.lim)
            note = parse_note(note_bytes)
        except Reject:
            raise Halt("format", "the file breaks the tlog-proof or checkpoint note grammar")
        if note.origin != trust.origin:
            raise Halt("origin_mismatch", "the note origin differs from the trust file origin")
        keys, cls = head_policy(note, trust, self.classes)
        if cls is not None:
            raise Halt(cls, "the checkpoint signature policy is not met")
        if missing_algorithms(trust, {k.algorithm for k in keys}):
            self.classes.add("policy_downgrade")
        self.head_keys, self.head_note, self.head_size, self.head_root = keys, note, note.size, note.root
        if self.policy is not None:
            self._witness_head()
        obj = self.strict.loads(extra, "the extra line")
        try:
            if type(obj) is not dict or set(obj) != {"schema", "leaf_index", "leaf_hash", "record"} \
                    or obj["schema"] != SCHEMA_INCLUSION:
                raise Reject()
            stated_index = as_int(obj["leaf_index"])
            stated_leaf = as_hex(obj["leaf_hash"], RE_HEX64)
            rec = obj["record"]
            if type(rec) is not dict or rec.get("t") != "row":
                raise Reject()
            r = parse_row(rec)
            row_index = as_int(rec["index"])
        except Reject:
            self.classes.add("format")
            return
        leaf = r.computed_leaf
        if leaf != stated_leaf or leaf != rec["leaf"] \
                or not verify_inclusion(bytes.fromhex(leaf), index, note.size, path, note.root):
            self.classes.add("root_mismatch")
        elif stated_index != index or row_index != index:
            self.classes.add("format")
        else:
            self.proof_row = (index, r.id, r.is_salt)

    def stage_b(self):
        c, trust = self.cont, self.trust
        if not (c.has("evidence.json") and c.has("evidence.json.sig")):
            raise Halt("evidence_required_missing", "evidence.json or evidence.json.sig is absent")
        idx_bytes = c.read_whole("evidence.json")
        index = c.single_line_json("evidence.json", self.strict)
        try:
            idx = self._index_shape(index)
        except Reject:
            raise Halt("format", "evidence.json does not have the shape of maos.evidence-bundle.v1")
        if idx["origin"] != trust.origin:
            raise Halt("origin_mismatch", "the index origin differs from the trust file origin")
        sigobj = c.single_line_json("evidence.json.sig", self.strict)
        try:
            if type(sigobj) is not dict or set(sigobj) != {"key_id", "signature"}:
                raise Reject()
            kid = as_hex(sigobj["key_id"], RE_HEX32)
            sg = bytes.fromhex(as_hex(sigobj["signature"], re.compile(r"[0-9a-f]{128}")))
        except Reject:
            raise Halt("format", "evidence.json.sig does not have the shape of the index signature")
        msg = b"maos.evidence-index.v1\n" + sha256(idx_bytes)
        key, cls = single_signature(trust, kid, msg, sg, "receipt")
        if cls is None and key.out_of_bound("count", idx["head_size"]):
            cls = "key_retired"
        if cls is not None:
            raise Halt(cls, "the index signature is refused")
        self.index_key = key
        self._inventory(idx)
        for need in ("checkpoint.note", "rows.jsonl", "receipts.jsonl"):
            if need not in idx["listed"]:
                raise Halt("evidence_required_missing", need + " is not listed in the signed index")
        try:
            note = parse_note(c.read_whole("checkpoint.note"))
        except Reject:
            raise Halt("format", "checkpoint.note breaks the note grammar")
        if note.origin != trust.origin:
            raise Halt("origin_mismatch", "the note origin differs from the trust file origin")
        if note.size != idx["head_size"] or note.root.hex() != idx["head_root"]:
            raise Halt("format", "the index head differs from checkpoint.note")
        keys, cls = head_policy(note, trust, self.head_classes)
        if cls is not None:
            raise Halt(cls, "the head signature policy is not met")
        if missing_algorithms(trust, {k.algorithm for k in keys}):
            self.head_classes.add("policy_downgrade")
        self.head_keys = keys
        self.head_note = note
        self.head_size = note.size
        self.head_root = note.root
        self.head_signed_at_ns = idx["head_signed_at_ns"]
        self.boundary = idx["backfill"]
        self.created_at = idx["created_at"]

    def _index_shape(self, ix):
        want = {"schema", "origin", "head_size", "head_root", "head_signed_at_ns", "files",
                "checkpoint_required", "witness", "backfill", "created_at", "producer_version"}
        if type(ix) is not dict or set(ix) != want or ix["schema"] != SCHEMA_INDEX:
            raise Reject()
        out = {}
        out["origin"] = as_hex(ix["origin"], RE_ORIGIN)
        out["head_size"] = as_int(ix["head_size"])
        out["head_root"] = as_hex(ix["head_root"], RE_HEX64)
        out["head_signed_at_ns"] = as_int(ix["head_signed_at_ns"], I64_MIN)
        files = ix["files"]
        if type(files) is not list:
            raise Reject()
        listed = {}
        order = []
        for f in files:
            if type(f) is not dict or set(f) != {"path", "sha256", "bytes"} or type(f["path"]) is not str:
                raise Reject()
            as_hex(f["sha256"], RE_HEX64)
            as_int(f["bytes"])
            order.append(f["path"])
            listed.setdefault(f["path"], f)
        out["files"] = files
        out["order"] = order
        out["listed"] = listed
        if ix["checkpoint_required"] is not True:
            raise Reject()
        wit = ix["witness"]
        if type(wit) is not list:
            raise Reject()
        for w in wit:
            if type(w) is not dict or set(w) != {"note", "status"} or type(w["note"]) is not str \
                    or w["status"] != WITNESS_TEXT:
                raise Reject()
        if [w["note"] for w in wit] != [n for n in ("checkpoint.note", "earlier.note") if n in listed]:
            raise Reject()
        bf = ix["backfill"]
        if type(bf) is not dict or set(bf) != {"leaf_count_at_backfill"}:
            raise Reject()
        out["backfill"] = as_int(bf["leaf_count_at_backfill"])
        ca = ix["created_at"]
        if type(ca) is not str or RE_CREATED.fullmatch(ca) is None or not real_time(ca):
            raise Reject()
        out["created_at"] = ca
        pv = ix["producer_version"]
        if type(pv) is not str or not 1 <= len(pv) <= 64 or any(not 0x20 <= ord(ch) <= 0x7E for ch in pv):
            raise Reject()
        return out

    def _inventory(self, idx):
        c = self.cont
        order = idx["order"]
        keyed = [p.encode("utf-8") for p in order]
        bad = any(keyed[i] >= keyed[i + 1] for i in range(len(keyed) - 1))
        if bad or len(set(order)) != len(order) \
                or any(ALLOWED_MEMBER.fullmatch(p) is None or p in ENVELOPE for p in order):
            raise Halt("format", "the inventory is unsorted, repeats a path, or lists a path outside the allow-list")
        for name in c.names:
            if name not in ENVELOPE and name not in idx["listed"]:
                raise Halt("format", "member %s is not in the signed inventory" % name)
        for p in order:
            if not c.has(p):
                raise Halt("evidence_required_missing", "listed member %s is absent" % p)
        for p in order:
            digest, n = c.digest[p]
            f = idx["listed"][p]
            if digest != f["sha256"] or n != f["bytes"]:
                raise Halt("signature", "member %s differs from the signed inventory" % p)

    # ---- stage c ----

    def stage_c(self):
        c, trust = self.cont, self.trust
        self.classes = set(self.head_classes)
        self.open_rows()
        self._receipts()
        self._unreceipted()
        self._records()
        self._root_gate()
        if self.args.consistent_with is not None:
            self._consistency()
        if self.policy is not None:
            self._witness_head()
            self._bundled_note()
        if self.args.witness_checkpoint is not None:
            self._witness_checkpoint()
        counts = self.counts
        if self.root_ok:
            if self.head_size == 0:
                self.classes.add("empty_head")
            elif counts["verified"] + counts["scrubbed"] == 0:
                self.classes.add("no_verified_rows")

    def _receipts(self):
        c, trust, lim = self.cont, self.trust, self.lim
        self.scrub = {}
        self.expiry_rc = []
        self.backfill_rc = []
        self.resume_rc = []
        n = 0
        for line in c.lines("receipts.jsonl"):
            n += 1
            if n > lim.receipts:
                raise Halt("input_limit", "more than %d receipts" % lim.receipts)
            obj = self.strict.loads(line, "receipts.jsonl")
            try:
                rc = parse_receipt(obj, lim.integer_digits)
            except Reject:
                self.classes.add("format")
                continue
            if rc.f["log_id"] != trust.log_id:
                self.classes.add("origin_mismatch")
                continue
            key, cls = single_signature(trust, rc.key_id, rc.body, rc.sig, "receipt")
            if cls is not None:
                self.classes.add(cls)
                continue
            rc.key = key
            f = rc.f
            if rc.type == "scrub":
                self.scrub.setdefault((f["insertion_id"], f["frame_id"]), []).append(rc)
                continue
            if rc.type == "expiry":
                bad = key.out_of_bound("index", f["leaf_index"] + f["leaf_count"] - 1)
            else:
                bad = key.out_of_bound("count", f["signed_at_size"])
            if bad:
                self.classes.add("key_retired")
                continue
            if rc.type == "resume" and (f["resumed_size"] > self.head_size or (
                    f["resumed_size"] == self.head_size and f["resumed_root"] != self.head_root.hex())):
                self.classes.add("format")
                continue
            if rc.type == "expiry":
                self.expiry_rc.append(rc)
                self.expiries.append({"seq": f["seq"], "keep_days": f["keep_days"], "now_ns": f["now_ns"]})
            elif rc.type == "backfill":
                self.backfill_rc.append(rc)
            else:
                self.resume_rc.append(rc)
        if len(self.backfill_rc) != 1:
            self.classes.add("evidence_required_missing")
            self.the_backfill = None
        else:
            self.the_backfill = self.backfill_rc[0]
            if self.the_backfill.f["leaf_count_at_backfill"] != self.boundary:
                self.classes.add("format")
        self.resumed = []
        for rc in self.resume_rc:
            f = rc.f
            self.resumed.append({
                "resumed_size": f["resumed_size"],
                "resumed_root": f["resumed_root"],
                "abandoned_size": f["abandoned_size"],
                "abandoned_root": f["abandoned_root"],
            })

    def _unreceipted(self):
        self.unreceipted = set()
        if not self.cont.has("unreceipted.jsonl"):
            return
        for line in self.cont.lines("unreceipted.jsonl"):
            obj = self.strict.loads(line, "unreceipted.jsonl")
            try:
                if type(obj) is not dict or set(obj) != {"id"}:
                    raise Reject()
                self.unreceipted.add(as_int(obj["id"]))
            except Reject:
                self.classes.add("format")

    def _series(self, joined):
        """(usable receipts, latest, chain_ok) for the scrub receipts that join one row."""
        usable = []
        for rc in joined:
            f = rc.f
            if f["pc"] is not None:
                bad = rc.key.out_of_bound("index", self._row_index)
            else:
                bad = rc.key.out_of_bound("count", f["signed_at_size"])
            if bad:
                self.classes.add("key_retired")
                continue
            usable.append(rc)
        if not usable:
            return usable, None, True
        ordered = sorted(usable, key=lambda r: r.f["scrub_seq"])
        latest = ordered[-1]
        ok = [r.f["scrub_seq"] for r in ordered] == list(range(1, len(ordered) + 1))
        if ok:
            prev = None
            pc_seen = None
            for r in ordered:
                if r.f["prev_replacement_sha256"] != prev:
                    ok = False
                    break
                prev = r.f["replacement_sha256"]
                pc = r.f["pc"]
                if pc is not None:
                    if pc_seen is not None and pc != pc_seen:
                        ok = False
                        break
                    pc_seen = pc
                elif pc_seen is not None:
                    ok = False
                    break
        return usable, latest, ok

    def _judge_row(self, r, index):
        """(verdict, payload_state, class) for a parsed row."""
        self._row_index = index
        joined = self.scrub.get((r.id, r.frame_hex), [])
        usable, latest, chain_ok = self._series(joined)
        if usable and r.payload is None:
            return "failed", None, "format"
        if r.is_salt and latest is not None and latest.f["pc"] is not None:
            return "failed", None, "format"
        if usable and not chain_ok:
            return "failed", None, "chain_link"
        if r.id in self.unreceipted:
            return "failed", None, "scrub_unreceipted"
        replacement_ok = None
        if r.is_salt:
            if latest is not None:
                replacement_ok = sha256(r.payload).hex() == latest.f["replacement_sha256"]
        else:
            if latest is None or latest.f["pc"] != r.pc:
                return "failed", None, "scrub_unrecorded"
            replacement_ok = sha256(r.payload).hex() == latest.f["replacement_sha256"]
        if replacement_ok is False or r.computed_leaf != r.shipped_leaf:
            return "failed", None, "row_mismatch"
        if not r.is_salt:
            return "scrubbed", "erased", None
        if latest is not None:
            return "verified", "replaced", None
        if index < self.boundary:
            return "verified", "held_at_backfill", None
        return "verified", "original", None

    def _records(self):
        c, lim = self.cont, self.lim
        head = self.head_size
        counts = {"verified": 0, "scrubbed": 0, "failed": 0, "expired": 0, "gap": 0, "unaccounted": 0, "tail": 0}
        states = {"original": 0, "held_at_backfill": 0, "replaced": 0, "erased": 0}
        self.counts, self.payload_states = counts, states
        units = Fold()
        usable_units = True
        breach = False
        pos = 0
        pred = 0
        gaps = []            # reason-1 gap records: (index, after, last, evidence bytes)
        gap_slots = []       # [(units position, gap dict)]
        for line in c.lines("rows.jsonl"):
            rec = self.strict.loads(line, "rows.jsonl")
            kind = rec.get("t") if type(rec) is dict else None
            if kind not in ("row", "gap", "range"):
                self.classes.add("format")
                continue
            index = rec.get("index")
            if type(index) is bool:
                raise Halt("input_unreadable", "a boolean stands where an integer is expected")
            if type(index) is not int or index < 0 or index > U64_MAX:
                self.classes.add("format")
                breach = True
                usable_units = False
                continue
            if index >= head:
                if kind == "row":
                    counts["tail"] += 1
                    self._note_row(index, rec.get("id"), "tail", None, None)
                else:
                    self.classes.add("format")
                continue
            # a record below the head size
            width = 1
            count = None
            if kind == "range":
                count = rec.get("count")
                if type(count) is bool:
                    raise Halt("input_unreadable", "a boolean stands where an integer is expected")
                if type(count) is not int or count < 1:
                    self.classes.add("format")
                    breach = True
                    usable_units = False
                    continue
                width = count
            if index != pos or index + width > head:
                breach = True
            pos = index + width
            ids = self._ids(kind, rec)
            id_cls = None
            if ids is None:
                self.classes.add("format")
                pred = None
            else:
                first, last = ids
                if kind == "gap" and not last > rec["after_id"]:
                    id_cls = "format"
                elif kind == "range" and last < first:
                    id_cls = "format"
                if pred is not None:
                    if first > pred + 1:
                        id_cls = id_cls or "gap_unexplained"
                    elif first <= pred:
                        id_cls = "format"
                pred = last
                if id_cls:
                    self.classes.add(id_cls)
            if kind == "row":
                self._do_row(rec, index, id_cls or ("format" if ids is None else None), units, counts, states)
            elif kind == "gap":
                self._do_gap(rec, index, id_cls or ("format" if ids is None else None), units, counts, gaps, gap_slots)
            else:
                ok_units = self._do_range(rec, index, count, id_cls or ("format" if ids is None else None), units,
                                          counts)
                if not ok_units:
                    usable_units = False
        if pos != head:
            breach = True
        if breach:
            self.classes.add("position_unaccounted")
        # reason-1 gaps are decided after the last record
        digest_ok = False
        bf = self.the_backfill
        if bf is not None:
            digest_ok = self._gaps_digest.hexdigest() == bf.f["gaps_sha256"]
            if not digest_ok:
                self.classes.add("gap_unexplained")
        for g in gap_slots:
            if g["failed"]:
                continue
            if g["reason"] == 1 and g["index"] < self.boundary and digest_ok:
                counts["gap"] += 1
                self._exclude("gap", g["index"], g["index"], g["after"] + 1, g["last"], True, None)
            else:
                counts["unaccounted"] += 1
                self.classes.add("gap_unexplained")
                self._exclude("gap", g["index"], g["index"], g["after"] + 1, g["last"], False, "gap_unexplained")
        self.excluded.sort(key=lambda e: e["first_index"])
        self._units = units
        self._structure_ok = not breach and usable_units and not units.broken

    @staticmethod
    def _ids(kind, rec):
        try:
            if kind == "row":
                v = [rec["id"]]
                for x in v:
                    if type(x) is bool:
                        raise Halt("input_unreadable", "a boolean stands where an integer is expected")
                    if type(x) is not int:
                        return None
                return v[0], v[0]
            if kind == "gap":
                a, b = rec["after_id"], rec["last_id"]
                for x in (a, b):
                    if type(x) is bool:
                        raise Halt("input_unreadable", "a boolean stands where an integer is expected")
                    if type(x) is not int:
                        return None
                return a + 1, b
            a, b = rec["first_id"], rec["last_id"]
            for x in (a, b):
                if type(x) is bool:
                    raise Halt("input_unreadable", "a boolean stands where an integer is expected")
                if type(x) is not int:
                    return None
            return a, b
        except KeyError:
            return None

    def _do_row(self, rec, index, id_cls, units, counts, states):
        try:
            r = parse_row(rec)
        except Reject:
            counts["failed"] += 1
            self.classes.add("format")
            self._note_row(index, rec.get("id"), "failed", None, "format")
            leaf = rec.get("leaf")
            if type(leaf) is str and RE_HEX64.fullmatch(leaf) is not None:
                units.add(1, bytes.fromhex(leaf))
            else:
                units.bad()
            return
        r.shipped_leaf = rec["leaf"]
        units.add(1, bytes.fromhex(r.shipped_leaf))
        verdict, state, cls = self._judge_row(r, index)
        if cls is not None:
            self.classes.add(cls)
        if verdict == "failed" or id_cls:
            counts["failed"] += 1
            self._note_row(index, r.id, "failed", None, cls or id_cls)
        else:
            counts[verdict] += 1
            states[state] += 1
            self._note_row(index, r.id, verdict, state, None)

    def _do_gap(self, rec, index, id_failed, units, counts, gaps, gap_slots):
        want = {"t", "index", "after_id", "last_id", "reason", "evidence"}
        try:
            if set(rec) != want:
                raise Reject()
            after = as_int(rec["after_id"])
            last = as_int(rec["last_id"])
            reason = as_int(rec["reason"], 1, 2)
            evidence = bytes.fromhex(as_hex(rec["evidence"], RE_HEX64))
        except Reject:
            self.classes.add("format")
            counts["unaccounted"] += 1
            self._exclude("gap", index, index, None, None, False, "format")
            units.bad()
            return
        leaf = leaf_hash(b"MAOSGAP1" + u64(after) + u64(last) + bytes([reason]) + evidence)
        units.add(1, leaf)
        g = {"index": index, "after": after, "last": last, "reason": reason, "evidence": evidence,
             "failed": id_failed}
        if reason == 1:
            self._gaps_digest.update(u64(index) + u64(after) + u64(last) + b"\x01" + evidence)
        if reason == 2:
            self.classes.add("gap_unexplained")
        if id_failed:
            counts["unaccounted"] += 1
            self._exclude("gap", index, index, after + 1, last, False,
                          "gap_unexplained" if reason == 2 else id_failed)
        else:
            gap_slots.append(g)

    def _do_range(self, rec, index, count, id_failed, units, counts):
        want = {"t", "index", "count", "first_id", "last_id", "nodes"}
        try:
            if set(rec) != want:
                raise Reject()
            first = as_int(rec["first_id"])
            last = as_int(rec["last_id"])
            nodes = rec["nodes"]
            if type(nodes) is not list:
                raise Reject()
            parsed = []
            for n in nodes:
                if type(n) is not dict or set(n) != {"size", "hash"}:
                    raise Reject()
                parsed.append((as_int(n["size"], 1), bytes.fromhex(as_hex(n["hash"], RE_HEX64))))
            if [s for s, _h in parsed] != aligned_sizes(index, index + count):
                raise Reject()
        except Reject:
            self.classes.add("format")
            counts["unaccounted"] += count
            self._exclude("range", index, index + count - 1, None, None, False, "format")
            return False
        for size, h in parsed:
            units.add(size, h)
        cls, rc = self._range_class(index, count, first, last, parsed)
        if cls is not None:
            self.classes.add(cls)
        if cls is not None or id_failed:
            counts["unaccounted"] += count
            self._exclude("range", index, index + count - 1, first, last, False, cls or id_failed)
        else:
            counts["expired"] += count
            self._exclude("range", index, index + count - 1, first, last, True, None,
                          rc.f["keep_days"], rc.f["now_ns"])
        return True

    def _range_class(self, index, count, first, last, parsed):
        digest = hashlib.sha256()
        for size, h in parsed:
            digest.update(u64(size) + h)
        nodes_hex = digest.hexdigest()
        matching = [c for c in self.expiry_rc
                    if c.f["leaf_index"] == index and c.f["leaf_count"] == count and c.f["first_id"] == first
                    and c.f["last_id"] == last and c.f["nodes_sha256"] == nodes_hex]
        if not matching:
            return "expiry_unreceipted", None
        # every matching receipt is tried, so the verdict never depends on their order
        verdicts = [self._receipt_manifest(c) for c in matching]
        for cls, c in verdicts:
            if cls is None:
                return None, c
        if any(cls == "policy_downgrade" for cls, _c in verdicts):
            return "policy_downgrade", None
        return "expiry_unrecorded", None

    def _receipt_manifest(self, rc):
        f = rc.f
        name = "manifests/%010d.manifest.json" % f["seq"]
        if f["seq"] > 9999999999 or not self.cont.has(name):
            return "expiry_unrecorded", None
        data = self.cont.read_whole(name)
        if hashlib.sha256(data).hexdigest() != f["manifest_sha256"]:
            return "expiry_unrecorded", None
        obj = self.strict.loads(data, name)
        v2 = type(obj) is dict and obj.get("schema_version") == SCHEMA_MANIFEST_V2
        proj = manifest_projection(obj, SCHEMA_MANIFEST_V2 if v2 else SCHEMA_MANIFEST)
        check = manifest_v2_signature_ok if v2 else manifest_signature_ok
        if proj is None or not check(obj, proj[1], self.trust):
            return "expiry_unrecorded", None
        if not v2 and missing_algorithms(self.trust, {"Ed25519"}):
            return "policy_downgrade", None    # a v1 manifest carries Ed25519 signatures only
        if obj["after_rowid"] != f["after_id"] or obj["first_rowid"] != f["first_id"] \
                or obj["last_rowid"] != f["last_id"] or obj["row_count"] != f["row_count"]:
            return "expiry_unrecorded", None
        return None, rc

    def _root_gate(self):
        self.root_ok = False
        if not self._structure_ok:
            self.counts = None
            self.payload_states = None
            return
        root = self._units.root()
        if root != self.head_root:
            self.classes.add("root_mismatch")
            self.counts = None
            self.payload_states = None
            return
        self.root_ok = True

    def _consistency(self):
        data = read_whole_file(self.args.consistent_with, "the supplied head", self.lim.document_bytes)
        note, cls, text = self._signed_note(data)
        if cls is None:
            if note.size > self.head_size:
                cls, text = "inconsistent_head", "INCONSISTENT: the supplied head is larger than the bundle head"
            else:
                cls, text = self._extends(note)
        if cls is not None:
            self.classes.add(cls)
        self.consistency = text

    def _signed_note(self, data):
        """(note, None, None) for a note of this origin that passes the head policy, else (None, class, text)."""
        try:
            note = parse_note(data)
        except Reject:
            return None, "format", "refused: the supplied note breaks the note grammar"
        if note.origin != self.trust.origin:
            return None, "origin_mismatch", "refused: the supplied note has another origin"
        keys, cls = head_policy(note, self.trust, self.classes)
        if cls is None and missing_algorithms(self.trust, {k.algorithm for k in keys}):
            cls = "policy_downgrade"
        if cls is not None:
            return None, cls, "refused: the supplied note fails the signature policy (%s)" % cls
        return note, None, None

    def _extends(self, note):
        """(class or None, text): does the bundle head extend a signed note that is not larger?"""
        head = self.head_size
        if note.size == head:
            if note.root != self.head_root:
                return "inconsistent_head", "INCONSISTENT: equal sizes, different roots"
            return None, "consistent: the supplied head is the bundle head"
        if not self.cont.has("consistency.json"):
            return "evidence_required_missing", "not decided: consistency.json is absent"
        obj = self.cont.single_line_json("consistency.json", self.strict)
        try:
            if type(obj) is not dict or set(obj) != {"earlier_size", "head_size", "proof"}:
                raise Reject()
            es, hs = as_int(obj["earlier_size"]), as_int(obj["head_size"])
            if type(obj["proof"]) is not list:
                raise Reject()
            proof = [bytes.fromhex(as_hex(p, RE_HEX64)) for p in obj["proof"]]
        except Reject:
            return "format", "refused: consistency.json has an unusable shape"
        if es != note.size or hs != head:
            return "evidence_required_missing", "not decided: consistency.json is for other sizes"
        if verify_consistency(note.size, head, note.root, self.head_root, proof):
            return None, "consistent: proof from size %d to size %d verifies" % (note.size, head)
        return "inconsistent_head", "INCONSISTENT: the proof does not verify"

    # ---- witnesses ----

    def _witness_head(self):
        self.witness_lines, bad = cosignatures(self.head_note, self.policy)
        self.classes |= bad
        self.witness_state = judge_quorum(self.policy, self.witness_lines, self.args.witnessed_after)
        if self.witness_state == "met":
            self.witnessed_through = self.head_size
        elif self.witness_state == "stale":
            self.classes.add("witness_stale")
        elif self.witness_state == "not_met":
            self.classes.add("witness_quorum")

    def _note_quorum(self, note):
        lines, bad = cosignatures(note, self.policy)
        self.classes |= bad
        return judge_quorum(self.policy, lines, self.args.witnessed_after)

    def _through(self, size):
        if self.witnessed_through is None or size > self.witnessed_through:
            self.witnessed_through = size

    def _bundled_note(self):
        c = self.cont
        if not (c.has("earlier.note") and c.has("consistency.json")):
            return
        note, cls, text = self._signed_note(c.read_whole("earlier.note"))
        if cls is None:
            if note.size > self.head_size:
                cls, text = "inconsistent_head", "INCONSISTENT: it is larger than the bundle head"
            else:
                cls, text = self._extends(note)
        self.earlier_text = text
        if cls is not None:
            self.classes.add(cls)
        elif self._note_quorum(note) == "met":
            self._through(note.size)

    def _witness_checkpoint(self):
        data = read_whole_file(self.args.witness_checkpoint, "the witness checkpoint", self.lim.document_bytes)
        note, cls, text = self._signed_note(data)
        if cls is not None:
            self.classes.add(cls)
            self.witness_checkpoint_text = text
            return
        state = "not_checked" if self.policy is None else self._note_quorum(note)
        head = self.head_size
        if note.size > head:
            # decided by the Host's signature alone; the note's quorum is no condition
            cls = "truncated_tail"
            text = "TRUNCATED TAIL: the Host signed size %d and the bundle ends at size %d" % (note.size, head)
        else:
            cls, text = self._extends(note)
            if cls is None and state == "met" and note.size < head:
                self._through(note.size)
        if cls is not None:
            self.classes.add(cls)
        self.witness_checkpoint_text = text
        self.witness_checkpoint = {"witness_size": note.size, "head_size": head, "host_signature": "ok",
                                   "quorum": "not_met" if state == "stale" else state}


# --------------------------------------------------------------------------
# Verdict and report


def civil_utc(ns):
    secs = ns // 1000000000
    days, rem = divmod(secs, 86400)
    z = days + 719468
    era = z // 146097
    doe = z - era * 146097
    yoe = (doe - doe // 1460 + doe // 36524 - doe // 146096) // 365
    y = yoe + era * 400
    doy = doe - (365 * yoe + yoe // 4 - yoe // 100)
    mp = (5 * doy + 2) // 153
    d = doy - (153 * mp + 2) // 5 + 1
    m = mp + 3 if mp < 10 else mp - 9
    if m <= 2:
        y += 1
    return "%04d-%02d-%02dT%02d:%02d:%02dZ" % (y, m, d, rem // 3600, rem % 3600 // 60, rem % 60)


def consistency_code(text):
    for prefix, code in (("refused", "refused"), ("INCONSISTENT", "inconsistent"), ("consistent", "consistent"),
                         ("not decided", "undecided")):
        if text.startswith(prefix):
            return code
    return "not_checked"


def build_verdict(run, classes, exit_code, message):
    counts, states = run.counts, run.payload_states
    auth = run.head_size is not None and exit_code != 2
    judged = auth and counts is not None
    shares = None
    if judged:
        good = counts["verified"] + counts["scrubbed"]
        shares = {
            "of_head": _share(good, run.head_size),
            "of_accounted": _share(good, run.head_size - counts["gap"] - counts["expired"]),
        }
    return {
        "schema": SCHEMA_VERDICT,
        "exit": exit_code,
        "classes": sorted(classes),
        "head_size": run.head_size,
        "counts": counts,
        "payload_states": states,
        "resumed": run.resumed if auth else [],
        "origin": run.trust.origin if auth else None,
        "head_signed_at_ns": run.head_signed_at_ns if auth else None,
        "head_keys": [{"key_id": k.key_id, "algorithm": k.algorithm} for k in run.head_keys] if auth else None,
        "witness": ("externally witnessed" if auth and run.witness_state == "met" else WITNESS_TEXT)
        if auth or run.args.witness_policy is not None or run.args.witness_checkpoint is not None
        or run.args.inclusion_proof is not None else None,
        "witnesses": [{"name": w.key_name, "key_type": "0x%02x" % w.type_byte,
                       "algorithm": "ML-DSA-44" if w.type_byte == 6 else "Ed25519", "size": run.head_size,
                       "timestamp_unix": t} for w, t in run.witness_lines] if auth else [],
        "witnessed_through": run.witnessed_through if auth else None,
        "witness_policy_sha256": run.policy.sha256 if run.policy is not None else None,
        "witness_checkpoint": run.witness_checkpoint if auth else None,
        "required_algorithms": run.trust.required_algorithms if auth else None,
        "freshness": "freshness not established" if auth else None,
        "backfill_boundary": run.boundary if auth else None,
        "consistency": (consistency_code(run.consistency) if run.args.consistent_with is not None
                        else "not_checked") if auth else None,
        "shares": shares,
        "rows": {"runs": run.runs, "alone": run.individual, "tail": counts["tail"]} if judged else None,
        "excluded": run.excluded if judged else None,
        "limits": run.lim.as_dict(),
        "message": message,
    }


def witness_line(run):
    p = run.policy
    if p is None:
        return WITNESS_TEXT
    if p.quorum is None:
        return WITNESS_TEXT + " (the policy requires none)"
    if run.witness_state != "met":
        return WITNESS_TEXT

    def shown(name):
        return esc(name.decode("utf-8", "backslashreplace"))

    after = run.args.witnessed_after
    under = p.under()
    used = [(w, t) for w, t in run.witness_lines if w.name in under and (after is None or t >= after)]
    text = ("externally witnessed: quorum %s met by %s; cosignature times as signed by the witnesses: %s "
            "(a witness's claim)" % (shown(p.quorum), ", ".join(dict.fromkeys(shown(w.name) for w, _t in used)),
                                     ", ".join(str(t) for _w, t in used)))
    if after is None:
        text += "; a quorum shows a witness saw this head at some time, not that it is current"
    return text


def report_text(run, verdict):
    t = run.trust
    lines = []
    add = lines.append
    add("result: " + {0: "PASS", 1: "FAIL", 2: "NOT VERIFIED (could not run)", 3: "PASS WITH ATTESTATION ONLY"}[verdict["exit"]]
        + " (exit %d)" % verdict["exit"])
    if verdict["classes"]:
        add("failure classes: " + ", ".join(verdict["classes"]))
    if verdict["message"]:
        add("detail: " + esc(verdict["message"]))
    if verdict["exit"] == 2:
        add("no verdict: the run stopped before it could report a head, a row or a total")
        return lines
    if run.head_size is None:
        add("head: not authenticated; no row verdict, count or share is reported")
        return lines
    proof = run.args.inclusion_proof is not None
    if proof:
        add("head: tree size %d (leaf count); an inclusion proof carries no signing time" % run.head_size)
    else:
        add("head: tree size %d (leaf count); signing time as claimed by the Host: %d ns (%s)"
            % (run.head_size, run.head_signed_at_ns,
               civil_utc(run.head_signed_at_ns) if run.head_signed_at_ns >= 0 else "before 1970"))
    ks = ", ".join("%s (%s)" % (k.key_id or k.vkey, k.algorithm) for k in run.head_keys)
    add("signed by the Host's own key: %s" % ks)
    add("origin and log id are Host-chosen: %s" % t.origin)
    add("witness: " + witness_line(run))
    w = run.witnessed_through
    if w is not None and w < run.head_size:
        add("witnessed through size %d of %d; the last %d leaves are Host-signed only"
            % (w, run.head_size, run.head_size - w))
    if run.earlier_text is not None:
        add("bundled earlier note: " + run.earlier_text)
    if run.witness_checkpoint_text is not None:
        add("witness checkpoint: " + run.witness_checkpoint_text)
    if run.witness_checkpoint is not None:
        add("quorum on the witness checkpoint (reported apart): " + run.witness_checkpoint["quorum"])
    add("freshness is not established: nothing here shows this is the Host's latest head")
    if proof:
        if run.proof_row is None:
            add("no row is proven by this file")
        else:
            index, rid, is_salt = run.proof_row
            add("row: leaf index %d id %d: included under this head" % (index, rid))
            if not is_salt:
                add("the row is scrubbed: the leaf binds its payload commitment, not the payload bytes in this file")
        add("an inclusion proof is not an agent receipt: it carries no receipts and does not show that the action "
            "was authorised")
        return lines
    add("rows below index %d held as at backfill (first attested at backfill, not provable here)" % run.boundary)
    if run.args.consistent_with is None:
        add("consistency with an auditor-held head was not checked (no --consistent-with)")
    else:
        add("consistency with the supplied head: " + run.consistency)
        add("supplied head: " + WITNESS_TEXT)
    for r in run.resumed:
        aband = "last abandoned size %s, root %s" % (r["abandoned_size"], r["abandoned_root"]) \
            if r["abandoned_size"] is not None else "abandoned head unknown"
        add("continuity resumed at size %d; heads above it abandoned (%s)" % (r["resumed_size"], aband))
    counts = run.counts
    if counts is None:
        add("no row verdict, count or share: the head's root was not reproduced from the shipped rows")
    else:
        for r in verdict["rows"]["runs"]:
            add("rows: leaf indexes %d..%d ids %s..%s: %d verified, payload state %s"
                % (r["first_index"], r["last_index"], r["first_id"], r["last_id"],
                   r["last_index"] - r["first_index"] + 1, r["payload_state"]))
        for r in verdict["rows"]["alone"]:
            add("row: leaf index %d id %s: %s%s%s" % (r["index"], r["id"], r["verdict"],
                                                    "" if r["payload_state"] is None else ", payload state " + r["payload_state"],
                                                    "" if r["class"] is None else ", class " + r["class"]))
        add("totals: verified %d, scrubbed %d, failed %d; unverified tail rows beyond the head: %d"
            % (counts["verified"], counts["scrubbed"], counts["failed"], counts["tail"]))
        add("excluded positions: expired %d, gap %d, unaccounted %d" % (counts["expired"], counts["gap"], counts["unaccounted"]))
        ps = run.payload_states
        add("payload states: original %d, held_at_backfill %d, replaced %d, erased %d"
            % (ps["original"], ps["held_at_backfill"], ps["replaced"], ps["erased"]))
        sh = verdict["shares"]
        for label, key in (("share of head size", "of_head"), ("share of the accounted denominator", "of_accounted")):
            s = sh[key]
            add("%s: %s" % (label, "n/a (denominator 0)" if s is None else
                            "%d/%d = %s%%" % (s["numerator"], s["denominator"], s["percent"])))
        for e in run.excluded:
            add("excluded: %s, leaf indexes %d..%d%s: %s%s" % (
                e["kind"], e["first_index"], e["last_index"],
                "" if e["first_id"] is None else ", ids %d..%d" % (e["first_id"], e["last_id"]),
                "accepted" if e["accepted"] else "NOT accepted",
                "" if e["class"] is None else " (" + e["class"] + ")"))
    for e in sorted(run.expiries, key=lambda e: e["seq"]):
        add("expiry %d as signed: keep_days %d, now_ns %d (the Host's claim, not checked against this clock)"
            % (e["seq"], e["keep_days"], e["now_ns"]))
    return lines


def header_lines(run):
    out = ["maos evidence verifier: limits in force: " + run.lim.describe()]
    return out


def trust_lines(t):
    out = ["trust file: %s (origin %s; accepts %s; requires %d distinct checkpoint signature(s))"
           % (esc(t.path), t.origin, ",".join(t.accept) or "no algorithm", t.required)]
    if t.required_algorithms is not None:
        out.append("trust file required_algorithms: %s" % (",".join(t.required_algorithms) or "none"))
        if not t.required_algorithms:
            out.append("downgrade protection is off: required_algorithms is empty")
    for k in t.keys:
        out.append("pinned key: %s use %s%s%s" % (
            k.key_id or ("type-%s" % k.vkey), "+".join(k.uses),
            "" if k.vts is None else " valid_through_size %d" % k.vts, " retired" if k.retired else ""))
    return out


def execute(args, lim):
    run = Run(args, lim, sys.stdout)
    text = not args.json
    if text:
        for ln in header_lines(run):
            print(ln)
    exit_code = 1
    message = ""
    try:
        run.check_rows_target()
        run.stage_a()
        if text:
            for ln in trust_lines(run.trust):
                print(ln)
            if run.policy is not None:
                print("witness policy: %s (sha256 %s)" % (esc(run.policy.path), run.policy.sha256))
            if run.cont is None:
                print("inclusion proof: %s" % esc(args.inclusion_proof))
            else:
                print("bundle: %s (%s, %d members)" % (esc(args.bundle), run.cont.form, len(run.cont.names)))
        if run.cont is None:
            run.stage_proof()
        else:
            run.stage_b()
            run.stage_c()
        classes = set(run.classes)
        if classes:
            exit_code = 1
        elif (run.boundary or 0) > 0 or run.resumed:
            exit_code = 3
        else:
            exit_code = 0
    except Halt as h:
        classes = {h.cls}
        message = h.msg
        exit_code = 2 if h.cls in CLASSES_EXIT_2 else 1
        run.counts = None
        run.payload_states = None
    except Exception as e:  # every exception is a failure class, never a pass
        classes = {"internal_error"}
        message = "unexpected %s while verifying" % type(e).__name__
        exit_code = 2
        run.counts = None
        run.payload_states = None
    finally:
        if run.cont is not None:
            run.cont.close()
    try:
        run.finish_rows(run.root_ok and exit_code != 2)
    except Halt as h:
        classes, message, exit_code = {h.cls}, h.msg, 2
        run.counts = None
        run.payload_states = None
    verdict = build_verdict(run, classes, exit_code, message)
    if args.json:
        sys.stdout.write(json.dumps(verdict, ensure_ascii=True, separators=(",", ":")) + "\n")
    else:
        for ln in report_text(run, verdict):
            print(ln)
    return exit_code


# --------------------------------------------------------------------------
# Vector sets (the fixture's crypto, digest and projection vectors)


def _vec_ed25519(doc, select):
    failed = []
    n = 0
    for v in doc["vectors"]:
        if not select(v["id"]):
            continue
        n += 1
        try:
            got = ed25519_verify(bytes.fromhex(v["public_key"]), bytes.fromhex(v["message"]),
                                 bytes.fromhex(v["signature"]))
        except ValueError:
            got = False
        if got != (v["expected"] == "accept"):
            failed.append(v["id"])
    return n, failed


def _vec_digest(doc, field):
    failed = []
    for i, v in enumerate(doc["vectors"]):
        buf = b""
        if field == "gaps":
            for g in v["gaps"]:
                buf += u64(g["leaf_index"]) + u64(g["after_id"]) + u64(g["last_id"]) + bytes([g["reason"]]) \
                    + bytes.fromhex(g["evidence"])
        else:
            for nd in v["nodes"]:
                buf += u64(nd["size"]) + bytes.fromhex(nd["hash"])
        if (sha256(buf).hex() == v["sha256"]) != v["valid"]:
            failed.append(v.get("name", str(i)))
    return len(doc["vectors"]), failed


def _vec_tree(doc):
    failed = []
    n = 0
    leaves = [bytes.fromhex(x) for x in doc["leaves_hex"]]
    hashes = [leaf_hash(x) for x in leaves]
    n += 1
    if [h.hex() for h in hashes] != doc["leaf_hashes"]:
        failed.append("leaf_hashes")
    roots = {}
    for r in doc["roots"]:
        n += 1
        roots[r["size"]] = bytes.fromhex(r["root"])
        if root_from_units((1, h) for h in hashes[:r["size"]]) != roots[r["size"]]:
            failed.append("root %d" % r["size"])
    for p in doc["inclusion"]:
        n += 1
        ok = verify_inclusion(hashes[p["index"]], p["index"], p["size"], [bytes.fromhex(x) for x in p["path"]],
                              roots[p["size"]])
        if not ok:
            failed.append("inclusion %d/%d" % (p["index"], p["size"]))
    for p in doc["consistency"]:
        n += 1
        ok = verify_consistency(p["first"], p["second"], roots[p["first"]], roots[p["second"]],
                                [bytes.fromhex(x) for x in p["proof"]])
        if not ok:
            failed.append("consistency %d/%d" % (p["first"], p["second"]))
    for p in doc["negative"]:
        n += 1
        if p["kind"] == "inclusion":
            got = verify_inclusion(hashes[p["index"]], p["index"], p["size"], [bytes.fromhex(x) for x in p["path"]],
                                   roots[p["size"]])
        else:
            got = verify_consistency(p["first"], p["second"], roots[p["first"]], roots[p["second"]],
                                     [bytes.fromhex(x) for x in p["proof"]])
        if got != p["valid"]:
            failed.append("negative %s" % p["kind"])
    return n, failed


def _vec_manifest(doc, strict):
    failed = []
    for v in doc["vectors"]:
        kind = v["kind"]
        ok = False
        if kind == "projection":
            proj = manifest_projection(strict.loads(v["manifest"].encode("utf-8"), "manifest vector"))
            ok = proj is not None and proj[0].decode("utf-8") == v["preimage"] and proj[1].hex() == v["digest"]
        elif kind == "wrong_projection":
            proj = manifest_projection(strict.loads(v["manifest"].encode("utf-8"), "manifest vector"))
            pk, sg = bytes.fromhex(v["public_key"]), bytes.fromhex(v["signature"])
            ok = (proj is not None and proj[0].decode("utf-8") != v["wrong_preimage"]
                  and proj[1].hex() != v["wrong_digest"]
                  and ed25519_verify(pk, proj[1], sg)
                  and not ed25519_verify(pk, bytes.fromhex(v["wrong_digest"]), sg))
        elif kind == "not_a_manifest":
            ok = manifest_projection(strict.loads(v["manifest"].encode("utf-8"), "manifest vector")) is None
        elif kind == "signature_message":
            pk = bytes.fromhex(v["public_key"])
            digest = bytes.fromhex(v["digest"])
            pre_ok = sha256(v["preimage"].encode("utf-8")) == digest
            on_digest = ed25519_verify(pk, digest, bytes.fromhex(v["signature_over_digest"]))
            on_pre = ed25519_verify(pk, digest, bytes.fromhex(v["signature_over_preimage"]))
            pre_msg = ed25519_verify(pk, v["preimage"].encode("utf-8"), bytes.fromhex(v["signature_over_preimage"]))
            claim = v["verifies"]
            ok = (pre_ok and on_digest == claim["signature_over_digest_on_digest"]
                  and on_pre == claim["signature_over_preimage_on_digest"] and pre_msg
                  and on_digest and not on_pre)
        if not ok:
            failed.append(v["id"])
    return len(doc["vectors"]), failed


def check_vectors(path, prefix, exclude_prefix, lim):
    strict = Strict(lim)
    doc = strict.loads(read_whole_file(path, "vector file", lim.document_bytes), "vector file")
    if doc.get("schema") == "maos-ed25519-vectors/v1":
        kind = "ed25519"

        def select(i):
            if prefix is not None and not i.startswith(prefix):
                return False
            return not (exclude_prefix is not None and i.startswith(exclude_prefix))

        n, failed = _vec_ed25519(doc, select)
    elif doc.get("schema") == "maos-golden-vectors/v1":
        kind = doc["kind"]
        if kind == "gaps_sha256":
            n, failed = _vec_digest(doc, "gaps")
        elif kind == "nodes_sha256":
            n, failed = _vec_digest(doc, "nodes")
        elif kind == "rfc6962":
            n, failed = _vec_tree(doc)
        elif kind == "manifest_projection":
            n, failed = _vec_manifest(doc, strict)
        else:
            raise Halt("input_unreadable", "unknown vector kind " + str(kind))
    else:
        raise Halt("input_unreadable", "unknown vector file schema")
    ok = n > 0 and not failed
    return {"schema": "maos.vector-verdict.v1", "kind": kind, "checked": n, "failed": failed, "ok": ok}


# --------------------------------------------------------------------------
# Command line


def _natural(s):
    try:
        v = int(s)
    except ValueError:
        raise argparse.ArgumentTypeError("not a decimal integer: " + s)
    if v < 0:
        raise argparse.ArgumentTypeError("must not be negative")
    return v


def build_parser():
    p = argparse.ArgumentParser(
        prog="verify.py",
        description="Verify a MAOS evidence bundle offline against the auditor's trust file.")
    p.add_argument("bundle", nargs="?", help="bundle directory, .tar or .tar.gz")
    p.add_argument("--trust", help="the auditor's maos.verifier-trust.v1 file (outside the bundle)")
    p.add_argument("--json", action="store_true", help="print the JSON verdict instead of the text report")
    p.add_argument("--consistent-with", dest="consistent_with", metavar="EARLIER.NOTE",
                   help="a signed head the auditor holds; check that the bundle head extends it")
    p.add_argument("--witness-policy", dest="witness_policy", metavar="FILE",
                   help="a C2SP tlog-policy file; its quorum must be met by cosignatures on the bundle head")
    p.add_argument("--witnessed-after", dest="witnessed_after", type=_natural, metavar="UNIX",
                   help="with --witness-policy: the quorum needs cosignature times of at least UNIX seconds")
    p.add_argument("--witness-checkpoint", dest="witness_checkpoint", metavar="NOTE",
                   help="a larger or other signed note obtained outside the bundle; detects a cut or forked log")
    p.add_argument("--inclusion-proof", dest="inclusion_proof", metavar="FILE",
                   help="verify one .tlog-proof export instead of a bundle")
    for name, flag, default in LIMITS:
        p.add_argument(flag, dest=name, type=_natural, default=default, metavar="N",
                       help="limit %s (default %d)" % (name, default))
    p.add_argument("--rows", metavar="FILE",
                   help="write one JSON line per row record (index, id, verdict, payload_state, class) to FILE; "
                        "the file exists only when the root gate passed")
    p.add_argument("--check-vectors", dest="check_vectors", metavar="FILE",
                   help="check one vector file (Ed25519, digests, RFC 6962, manifest projection) and exit")
    p.add_argument("--vector-prefix", dest="vector_prefix", help="with --check-vectors: only ids starting with this")
    p.add_argument("--vector-exclude-prefix", dest="vector_exclude_prefix",
                   help="with --check-vectors: skip ids starting with this")
    return p


def main(argv=None):
    parser = build_parser()
    args = parser.parse_args(argv)
    if hasattr(sys, "set_int_max_str_digits"):
        sys.set_int_max_str_digits(0)
    lim = Limits(args.tar_members, args.member_bytes, args.total_bytes, args.line_bytes, args.json_depth,
                 args.integer_digits, args.receipts, args.document_bytes)
    if args.check_vectors is not None:
        try:
            res = check_vectors(args.check_vectors, args.vector_prefix, args.vector_exclude_prefix, lim)
            code = 0 if res["ok"] else 1
        except Halt as h:
            res = {"schema": "maos.vector-verdict.v1", "ok": False, "failed": [h.cls], "checked": 0, "kind": None}
            code = 2
        except Exception:
            res = {"schema": "maos.vector-verdict.v1", "ok": False, "failed": ["internal_error"], "checked": 0,
                   "kind": None}
            code = 2
        sys.stdout.write(json.dumps(res, separators=(",", ":")) + "\n")
        return code
    if args.inclusion_proof is not None:
        if args.trust is None:
            parser.error("--trust is required")
        if any(v is not None for v in (args.bundle, args.consistent_with, args.witness_checkpoint, args.rows)):
            parser.error("--inclusion-proof takes no bundle, --consistent-with, --witness-checkpoint or --rows")
    elif args.bundle is None or args.trust is None:
        parser.error("a bundle path and --trust are required")
    if args.witnessed_after is not None and args.witness_policy is None:
        parser.error("--witnessed-after needs --witness-policy")
    return execute(args, lim)


if __name__ == "__main__":
    sys.exit(main())
