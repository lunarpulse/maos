#!/usr/bin/env python3
"""Builds the card cases of the frozen golden fixture (reach-v1).

Every expected verdict, floor_after presence and card_card_change_row value is
written by hand at its case. Nothing here verifies a card. The signed form of a
card that the two canonical rules treat differently is also written by hand.

Usage: generate.py [--check]
"""
import base64
import copy
import hashlib
import hmac
import json
import os
import sys

# ---------------------------------------------------------------- P-256 / ES256

P = 0xFFFFFFFF00000001000000000000000000000000FFFFFFFFFFFFFFFFFFFFFFFF
N = 0xFFFFFFFF00000000FFFFFFFFFFFFFFFFBCE6FAADA7179E84F3B9CAC2FC632551
G = (
    0x6B17D1F2E12C4247F8BCE6E563A440F277037D812DEB33A0F4A13945D898C296,
    0x4FE342E2FE1A7F9B8EE7EB4A7C0F9E162BCE33576B315ECECBB6406837BF51F5,
)


def _add(a, b):
    if a is None:
        return b
    if b is None:
        return a
    if a[0] == b[0]:
        if (a[1] + b[1]) % P == 0:
            return None
        slope = (3 * a[0] * a[0] - 3) * pow(2 * a[1], -1, P) % P
    else:
        slope = (b[1] - a[1]) * pow(b[0] - a[0], -1, P) % P
    x = (slope * slope - a[0] - b[0]) % P
    return (x, (slope * (a[0] - x) - a[1]) % P)


def _mul(k, point):
    result = None
    while k:
        if k & 1:
            result = _add(result, point)
        point = _add(point, point)
        k >>= 1
    return result


def _hmac(key, data):
    return hmac.new(key, data, hashlib.sha256).digest()


def ecdsa_sign(d, message):
    """ECDSA P-256 SHA-256 with the RFC 6979 nonce; returns r || s."""
    digest = hashlib.sha256(message).digest()
    e = int.from_bytes(digest, "big") % N
    seed = d.to_bytes(32, "big") + e.to_bytes(32, "big")
    v = b"\x01" * 32
    key = b"\x00" * 32
    for tag in (b"\x00", b"\x01"):
        key = _hmac(key, v + tag + seed)
        v = _hmac(key, v)
    while True:
        v = _hmac(key, v)
        k = int.from_bytes(v, "big")
        if 1 <= k < N:
            r = _mul(k, G)[0] % N
            s = pow(k, -1, N) * (e + r * d) % N
            if r and s:
                return r.to_bytes(32, "big") + s.to_bytes(32, "big")
        key = _hmac(key, v + b"\x00")
        v = _hmac(key, v)


def b64u(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


# ------------------------------------------------------------- RFC 8785 (JCS)

_ESCAPES = {'"': '\\"', "\\": "\\\\", "\b": "\\b", "\t": "\\t",
            "\n": "\\n", "\f": "\\f", "\r": "\\r"}


def _jcs_string(text):
    out = []
    for char in text:
        if char in _ESCAPES:
            out.append(_ESCAPES[char])
        elif ord(char) < 0x20:
            out.append("\\u%04x" % ord(char))
        else:
            out.append(char)
    return '"' + "".join(out) + '"'


def _jcs_text(value):
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, str):
        return _jcs_string(value)
    if isinstance(value, int):
        if abs(value) > 2 ** 53 - 1:
            raise ValueError("integer outside the exact range")
        return str(value)
    if isinstance(value, list):
        return "[" + ",".join(_jcs_text(item) for item in value) + "]"
    if isinstance(value, dict):
        keys = sorted(value, key=lambda k: k.encode("utf-16-be"))
        return "{" + ",".join(
            _jcs_string(k) + ":" + _jcs_text(value[k]) for k in keys) + "}"
    raise TypeError("a card does not use this value type: %r" % (value,))


def jcs(value):
    return _jcs_text(value).encode("utf-8")


def digest_of(form):
    return hashlib.sha256(jcs(form)).hexdigest()


# ----------------------------------------------------------------------- keys

def private_key(name):
    seed = hashlib.sha256(("reach-v1/card/" + name).encode("ascii")).digest()
    return int.from_bytes(seed, "big") % (N - 1) + 1


def public_jwk(name):
    x, y = _mul(private_key(name), G)
    return {"kty": "EC", "crv": "P-256",
            "x": b64u(x.to_bytes(32, "big")),
            "y": b64u(y.to_bytes(32, "big"))}


def thumbprint(name):
    """RFC 7638: the required EC members, which JCS orders and packs."""
    return b64u(hashlib.sha256(jcs(public_jwk(name))).digest())


def pin(name, retire_after=None):
    return {"jwk": public_jwk(name), "retire_after": retire_after}


# ---------------------------------------------------------------------- cards

NOW = "2026-12-29T00:00:00Z"
ORIGIN = "https://peer.example:8443"
EPOCH_URI = "urn:maos:a2a:ext:card-epoch:v1"
OPERATOR_URI = "urn:maos:a2a:ext:needs-operator:v1"
EPOCH_OLD = 1798300000
EPOCH_NEW = 1798400000


def make_card(description="A peer agent used by the golden card cases",
              epoch=None, url=ORIGIN + "/a2a", binding="JSONRPC"):
    """A card with no empty value and no default plain field, so that its
    specification form is the card itself without `signatures`."""
    capabilities = {"streaming": False, "pushNotifications": False,
                    "extendedAgentCard": False}
    if epoch is not None:
        capabilities["extensions"] = [{
            "uri": EPOCH_URI,
            "description": "monotone card epoch",
            "params": {"epoch": epoch, "issuedAt": "2026-12-28T00:00:00Z"},
        }]
    return {
        "name": "Peer Agent",
        "description": description,
        "supportedInterfaces": [{"url": url, "protocolBinding": binding,
                                 "protocolVersion": "1.0"}],
        "version": "1.2.3",
        "capabilities": capabilities,
        "defaultInputModes": ["text/plain"],
        "defaultOutputModes": ["text/plain"],
        "skills": [{"id": "echo", "name": "Echo",
                    "description": "Returns the text it receives",
                    "tags": ["echo"]}],
    }


def signature_entry(name, form, alg="ES256", extra=None):
    header = {"alg": alg, "typ": "JOSE", "kid": thumbprint(name)}
    header.update(extra or {})
    protected = b64u(json.dumps(header, separators=(",", ":")).encode("utf-8"))
    signing_input = (protected + "." + b64u(jcs(form))).encode("ascii")
    return {"protected": protected,
            "signature": b64u(ecdsa_sign(private_key(name), signing_input))}


def serialize(card):
    return json.dumps(card, separators=(",", ":"), ensure_ascii=False)


def signed(card, signers=("k1",), form=None, alg="ES256", extra=None):
    """The served text of `card`, signed over `form` (default: the card)."""
    form = card if form is None else form
    out = copy.deepcopy(card)
    out["signatures"] = [signature_entry(s, form, alg, extra) for s in signers]
    return serialize(out)


# -------------------------------------------------------------------- special

def spec_form_pair():
    """A card on which the two rules differ, and its specification form."""
    served = make_card()
    served["documentationUrl"] = ""
    served["securityRequirements"] = []
    served["capabilities"]["extensions"] = [{
        "uri": OPERATOR_URI,
        "description": "a task held for the operator reads input required",
        "required": False,
        "params": {"resolver": "operator", "replyToHeldTask": "unsupported"},
    }]
    served["skills"] = [{"id": "echo", "name": "Echo",
                         "description": "Returns the text it receives",
                         "tags": [], "examples": []}]

    form = make_card()
    form["documentationUrl"] = ""  # optional, explicitly set: stays
    form["capabilities"]["extensions"] = [{
        "uri": OPERATOR_URI,
        "description": "a task held for the operator reads input required",
        "params": {"resolver": "operator", "replyToHeldTask": "unsupported"},
    }]  # required:false is a default plain field: removed
    form["skills"] = [{"id": "echo", "name": "Echo",
                       "description": "Returns the text it receives",
                       "tags": []}]  # tags is REQUIRED: stays
    return served, form


def sdk_differs_pair():
    """A card with an empty REQUIRED field, and the SDK's form of it."""
    served = make_card()
    served["skills"] = [{"id": "echo", "name": "Echo",
                         "description": "Returns the text it receives",
                         "tags": []}]
    sdk_form = make_card()
    sdk_form["skills"] = [{"id": "echo", "name": "Echo",
                           "description": "Returns the text it receives"}]
    return served, sdk_form


def worked_example_pair():
    """The defaults of the 8.4.1 example, completed into a usable card."""
    rest = {
        "supportedInterfaces": [{"url": ORIGIN + "/a2a",
                                 "protocolBinding": "JSONRPC",
                                 "protocolVersion": "1.0"}],
        "version": "1.0.0",
        "defaultInputModes": ["text/plain"],
        "defaultOutputModes": ["text/plain"],
    }
    served = {"name": "Example Agent", "description": "",
              "capabilities": {"streaming": False, "pushNotifications": False,
                               "extensions": []},
              "skills": []}
    served.update(copy.deepcopy(rest))
    form = {"name": "Example Agent", "description": "",
            "capabilities": {"streaming": False, "pushNotifications": False},
            "skills": []}
    form.update(copy.deepcopy(rest))
    return served, form


def self_test():
    # RFC 6979 A.2.5, P-256 with SHA-256, message "sample".
    d = 0xC9AFA9D845BA75166B5C215767B1D6934E50C3DB36E89B127B8A622B120F6721
    expected = bytes.fromhex(
        "EFD48B2AACB6A8FD1140DD9CD45E81D69D2C877B56AAF991C34D0EA84EAF3716"
        "F7CB1C942D657C41D436C7A1B6E29F65F3E900DBB9AFF4064DC4AB2F843ACDA8")
    if ecdsa_sign(d, b"sample") != expected:
        raise AssertionError("ECDSA does not match the RFC 6979 vector")
    example = {"name": "Example Agent", "description": "",
               "capabilities": {"streaming": False,
                                "pushNotifications": False},
               "skills": []}
    if jcs(example) != (
            b'{"capabilities":{"pushNotifications":false,"streaming":false},'
            b'"description":"","name":"Example Agent","skills":[]}'):
        raise AssertionError("JCS does not match the specification example")


# ---------------------------------------------------------------------- cases

CASE_IDS = """pinned_key_ok unpinned_key retired_key_only
retiring_key_does_not_raise_floor dual_signed_ok tampered_card duplicate_member
header_jku header_jwk header_x5c header_crit unprotected_header five_signatures
unsigned alg_not_es256 spec_form_signed_ok sdk_form_signed_differs_refused
empty_extensions_array_ok epoch_first_sight epoch_raised epoch_rolled_back
epoch_same_different_bytes epoch_same_same_bytes no_epoch_changed_digest
etag_change_only epoch_malformed floor_unreadable floor_unwritable
card_version_mismatch interface_missing origin_mismatch card_too_large
spec_worked_example_canonical""".split()


def pretty(value):
    return (json.dumps(value, indent=2, sort_keys=True) + "\n").encode("utf-8")


def build_cards():
    self_test()
    files = {}
    seen = []

    def add(case_id, clause, card_text, verdict, floor_after, change_row,
            keys=None, floor=None, floor_writable=True, etag=None,
            card_version=None):
        too_large = len(card_text.encode("utf-8")) > 65536
        if too_large != (case_id == "card_too_large"):
            raise AssertionError("unexpected card size in " + case_id)
        seen.append(case_id)
        files["cards/%s.json" % case_id] = pretty({
            "case": case_id,
            "clause": clause,
            "now": NOW,
            "peer": {"keys": keys if keys is not None else [pin("k1")],
                     "card_version": card_version, "origin": ORIGIN},
            "floor": floor,
            "floor_writable": floor_writable,
            "etag": etag,
            "card": card_text,
        })
        files["expected/cards/%s.json" % case_id] = pretty({
            "verdict": verdict,
            "floor_after": floor_after,
            "card_change_row": change_row,
        })

    verify = "contract card.verify"
    order = "contract card.order_rules"
    canonical = "A2A specification.md:2006-2056"
    plain = make_card()

    # Keys and signatures.
    add("pinned_key_ok", verify, signed(plain),
        "verified", None, False)
    add("unpinned_key", verify, signed(plain, signers=("k2",)),
        "card_key_unknown", None, False)
    add("retired_key_only", "contract card.keys_config", signed(plain),
        "card_key_retired", None, False,
        keys=[pin("k1", retire_after=NOW)])  # the boundary: <= now

    retiring_floor = {"epoch": EPOCH_OLD,
                      "card_sha256": digest_of(make_card(epoch=EPOCH_OLD))}
    add("retiring_key_does_not_raise_floor", order,
        signed(make_card(epoch=EPOCH_NEW)),
        "verified", retiring_floor, True,
        keys=[pin("k1", retire_after="2027-01-15T00:00:00Z"), pin("k2")],
        floor=retiring_floor)

    add("dual_signed_ok", "contract card.issue.rotation",
        signed(plain, signers=("k2", "k1")),
        "verified", None, False)

    tampered = json.loads(signed(plain))
    tampered["description"] = "A description changed after signing"
    add("tampered_card", "A2A specification.md:2117-2135",
        serialize(tampered),
        "card_signature_invalid", None, False)

    # A last-member-wins parser would see the signed name and accept.
    duplicated = '{"name":"Shadow Agent",' + signed(plain)[1:]
    add("duplicate_member", verify, duplicated,
        "card_malformed", None, False)

    add("header_jku", verify,
        signed(plain, extra={"jku": "https://attacker.example/jwks.json"}),
        "card_header_untrusted", None, False)
    add("header_jwk", verify,
        signed(plain, extra={"jwk": public_jwk("k1")}),
        "card_header_untrusted", None, False)
    add("header_x5c", verify,
        signed(plain, extra={"x5c": ["MIIBfixtureCertificate"]}),
        "card_header_untrusted", None, False)
    add("header_crit", verify,
        signed(plain, extra={"crit": ["exp"]}),
        "card_header_untrusted", None, False)

    unprotected = json.loads(signed(plain))
    unprotected["signatures"][0]["header"] = {"kid": thumbprint("k1")}
    add("unprotected_header", verify, serialize(unprotected),
        "card_header_untrusted", None, False)

    add("five_signatures", verify,
        signed(plain, signers=("k1", "k2", "k3", "k4", "k5")),
        "card_unsigned", None, False)
    add("unsigned", verify, serialize(plain),
        "card_unsigned", None, False)
    add("alg_not_es256", verify, signed(plain, alg="ES384"),
        "card_algorithm_refused", None, False)

    # Canonical form.
    served, form = spec_form_pair()
    add("spec_form_signed_ok", canonical, signed(served, form=form),
        "verified", None, False)
    served, sdk_form = sdk_differs_pair()
    add("sdk_form_signed_differs_refused", canonical,
        signed(served, form=sdk_form),
        "card_signature_invalid", None, False)
    served = make_card()
    served["capabilities"]["extensions"] = []
    add("empty_extensions_array_ok", canonical,
        signed(served, form=make_card()),
        "verified", None, False)

    # Epoch and floor.
    old_card = make_card(epoch=EPOCH_OLD)
    new_card = make_card(epoch=EPOCH_NEW)
    old_floor = {"epoch": EPOCH_OLD, "card_sha256": digest_of(old_card)}
    new_floor = {"epoch": EPOCH_NEW, "card_sha256": digest_of(new_card)}

    add("epoch_first_sight", order, signed(new_card),
        "verified", new_floor, False)
    add("epoch_raised", order, signed(new_card),
        "verified", new_floor, False, floor=old_floor)
    add("epoch_rolled_back", order, signed(old_card),
        "card_rolled_back", new_floor, False, floor=new_floor)
    changed = make_card(description="Changed under the same epoch",
                        epoch=EPOCH_NEW)
    add("epoch_same_different_bytes", order, signed(changed),
        "card_changed_without_epoch", new_floor, False, floor=new_floor)
    add("epoch_same_same_bytes", order, signed(new_card),
        "verified", new_floor, False, floor=new_floor)

    # A stored floor, then a card that no longer carries an epoch.
    add("no_epoch_changed_digest", order, signed(plain),
        "verified", old_floor, True, floor=old_floor)
    add("etag_change_only", verify, signed(new_card),
        "verified", new_floor, False, floor=new_floor,
        etag='"a-different-etag"')
    add("epoch_malformed", order,
        signed(make_card(epoch=str(EPOCH_NEW))),
        "card_epoch_malformed", None, False)
    # FORMAT types floor_after as null or an object, so an unreadable floor,
    # which holds no readable value before or after, is written as null.
    add("floor_unreadable", "contract card.floor_file", signed(new_card),
        "card_floor_unreadable", None, False, floor="unreadable")
    add("floor_unwritable", "contract card.floor_file", signed(new_card),
        "card_floor_unwritable", old_floor, False, floor=old_floor,
        floor_writable=False)

    # A refusal after the epoch check must not have raised the floor.
    add("card_version_mismatch", "contract card.keys_config",
        signed(new_card),
        "card_version_mismatch", old_floor, False, floor=old_floor,
        card_version="9.9.9")

    # Interface and size.
    add("interface_missing", verify, signed(make_card(binding="GRPC")),
        "card_interface_missing", None, False)
    add("origin_mismatch", verify,
        signed(make_card(url="https://peer.example:9443/a2a")),
        "card_origin_mismatch", None, False)
    add("card_too_large", verify,
        signed(make_card(description="x" * 70000)),
        "card_too_large", None, False)

    served, form = worked_example_pair()
    add("spec_worked_example_canonical", canonical,
        signed(served, form=form),
        "verified", None, False)

    if sorted(seen) != sorted(CASE_IDS):
        raise AssertionError("the built cases differ from the case list")
    return files


# ----------------------------------------------------------------------- main

def check(root, files):
    problems = []
    for rel in sorted(files):
        path = os.path.join(root, *rel.split("/"))
        if not os.path.isfile(path):
            problems.append("missing: " + rel)
            continue
        with open(path, "rb") as handle:
            if handle.read() != files[rel]:
                problems.append("different: " + rel)
    for sub in ("cards", "expected/cards"):
        top = os.path.join(root, *sub.split("/"))
        for directory, _, names in os.walk(top):
            for name in names:
                path = os.path.join(directory, name)
                rel = os.path.relpath(path, root).replace(os.sep, "/")
                if rel not in files:
                    problems.append("extra: " + rel)
    for line in sorted(problems):
        print(line)
    return 1 if problems else 0


def main(argv):
    if argv not in ([], ["--check"]):
        print("usage: generate.py [--check]", file=sys.stderr)
        return 2
    root = os.path.dirname(os.path.abspath(__file__))
    files = build_cards()
    if argv:
        return check(root, files)
    for rel, data in sorted(files.items()):
        path = os.path.join(root, *rel.split("/"))
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as handle:
            handle.write(data)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
