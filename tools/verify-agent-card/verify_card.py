#!/usr/bin/env python3
"""Independent verifier of signed A2A Agent Cards (card cases of reach-v1).

Usage:
    verify_card.py <case.json>
    verify_card.py --fixture <dir>

Standard library only. Written from the contract, A2A specification 8.4
(v1.0.1), a2a.proto and the case FORMAT.

Readings chosen where those texts leave room:
  * A `signatures` member that is not an array counts as absent (card_unsigned).
  * All signature entries are checked for shape before any key is tried.
  * The interface check passes if ANY JSONRPC 1.0 entry has the pinned origin.
  * A JSON null on a known, non-REQUIRED field means "not set" (ProtoJSON).
  * Members unknown to the proto are kept in the signed payload.
  * As in the FORMAT check order, floor checks (including
    card_floor_unwritable) come before the card_version check.
  * The OAuthFlows messages were not in the proto excerpt; their field table
    below is written from knowledge of a2a.proto and should be checked
    against the tag.
"""

import base64
import binascii
import calendar
import glob
import hashlib
import json
import os
import re
import sys
from decimal import Decimal
from urllib.parse import urlsplit

MAX_CARD_BYTES = 65536
MAX_SIGNATURES = 4
MAX_SAFE_INTEGER = 2 ** 53 - 1
EPOCH_URI = "urn:maos:a2a:ext:card-epoch:v1"


class Refusal(Exception):
    def __init__(self, code):
        super().__init__(code)
        self.code = code


# --------------------------------------------------------------------------
# Strict JSON

def _no_duplicates(pairs):
    out = {}
    for key, value in pairs:
        if key in out:
            raise ValueError("duplicate member: %r" % key)
        out[key] = value
    return out


def _finite_float(text):
    value = float(text)
    if value in (float("inf"), float("-inf")) or value != value:
        raise ValueError("number out of range")
    return value


def _bounded_int(text):
    value = int(text)
    float(value)  # OverflowError when it has no double representation
    return value


def _no_constant(text):
    raise ValueError("not JSON: %s" % text)


def strict_json(text):
    """Parse JSON; raise ValueError on anything that is not strict JSON."""
    try:
        value = json.loads(
            text,
            object_pairs_hook=_no_duplicates,
            parse_float=_finite_float,
            parse_int=_bounded_int,
            parse_constant=_no_constant,
        )
        # A lone surrogate escape cannot be encoded as UTF-8.
        json.dumps(value, ensure_ascii=False).encode("utf-8")
    except (OverflowError, RecursionError) as exc:
        raise ValueError(str(exc))
    return value


# --------------------------------------------------------------------------
# RFC 8785 JSON Canonicalization Scheme

def _es_number(value):
    """ECMAScript Number::toString for a finite number."""
    if isinstance(value, int):
        if abs(value) <= 2 ** 53:
            return str(value)
        value = float(value)
    if value == 0:
        return "0"
    sign = "-" if value < 0 else ""
    parts = Decimal(repr(abs(value))).as_tuple()
    digits = "".join(str(d) for d in parts.digits)
    exponent = parts.exponent
    stripped = digits.rstrip("0")
    exponent += len(digits) - len(stripped)
    digits = stripped
    k = len(digits)
    n = exponent + k
    if k <= n <= 21:
        body = digits + "0" * (n - k)
    elif 0 < n <= 21:
        body = digits[:n] + "." + digits[n:]
    elif -6 < n <= 0:
        body = "0." + "0" * (-n) + digits
    else:
        e = n - 1
        mantissa = digits[0] + ("." + digits[1:] if k > 1 else "")
        body = mantissa + "e" + ("+" if e >= 0 else "-") + str(abs(e))
    return sign + body


def _jcs_text(value):
    if value is None:
        return "null"
    if value is True:
        return "true"
    if value is False:
        return "false"
    if isinstance(value, str):
        return json.dumps(value, ensure_ascii=False)
    if isinstance(value, (int, float)):
        return _es_number(value)
    if isinstance(value, list):
        return "[" + ",".join(_jcs_text(v) for v in value) + "]"
    if isinstance(value, dict):
        keys = sorted(value, key=lambda k: k.encode("utf-16-be"))
        return "{" + ",".join(
            json.dumps(k, ensure_ascii=False) + ":" + _jcs_text(value[k])
            for k in keys) + "}"
    raise TypeError("not a JSON value")


def jcs(value):
    return _jcs_text(value).encode("utf-8")


# --------------------------------------------------------------------------
# AgentCard field types, from the proto.
# Each field is (cardinality, type, presence).
#   cardinality: ONE, REP (repeated), MAP
#   presence: REQ  REQUIRED, always stays
#             EXP  explicit presence (`optional`, singular message, oneof)
#             IMP  implicit presence: removed when it holds the default

ONE, REP, MAP = "one", "repeated", "map"
REQ, EXP, IMP = "required", "explicit", "implicit"
STR, BOOL, STRUCT = "string", "bool", "struct"

PROTO = {
    "AgentCard": {
        "name": (ONE, STR, REQ),
        "description": (ONE, STR, REQ),
        "supportedInterfaces": (REP, "AgentInterface", REQ),
        "provider": (ONE, "AgentProvider", EXP),
        "version": (ONE, STR, REQ),
        "documentationUrl": (ONE, STR, EXP),
        "capabilities": (ONE, "AgentCapabilities", REQ),
        "securitySchemes": (MAP, "SecurityScheme", IMP),
        "securityRequirements": (REP, "SecurityRequirement", IMP),
        "defaultInputModes": (REP, STR, REQ),
        "defaultOutputModes": (REP, STR, REQ),
        "skills": (REP, "AgentSkill", REQ),
        "iconUrl": (ONE, STR, EXP),
    },
    "AgentInterface": {
        "url": (ONE, STR, REQ),
        "protocolBinding": (ONE, STR, REQ),
        "tenant": (ONE, STR, IMP),
        "protocolVersion": (ONE, STR, REQ),
    },
    "AgentProvider": {
        "url": (ONE, STR, REQ),
        "organization": (ONE, STR, REQ),
    },
    "AgentCapabilities": {
        "streaming": (ONE, BOOL, EXP),
        "pushNotifications": (ONE, BOOL, EXP),
        "extensions": (REP, "AgentExtension", IMP),
        "extendedAgentCard": (ONE, BOOL, EXP),
    },
    "AgentExtension": {
        "uri": (ONE, STR, IMP),
        "description": (ONE, STR, IMP),
        "required": (ONE, BOOL, IMP),
        "params": (ONE, STRUCT, EXP),
    },
    "AgentSkill": {
        "id": (ONE, STR, REQ),
        "name": (ONE, STR, REQ),
        "description": (ONE, STR, REQ),
        "tags": (REP, STR, REQ),
        "examples": (REP, STR, IMP),
        "inputModes": (REP, STR, IMP),
        "outputModes": (REP, STR, IMP),
        "securityRequirements": (REP, "SecurityRequirement", IMP),
    },
    "SecurityRequirement": {"schemes": (MAP, "StringList", IMP)},
    "StringList": {"list": (REP, STR, IMP)},
    "SecurityScheme": {
        "apiKeySecurityScheme": (ONE, "APIKeySecurityScheme", EXP),
        "httpAuthSecurityScheme": (ONE, "HTTPAuthSecurityScheme", EXP),
        "oauth2SecurityScheme": (ONE, "OAuth2SecurityScheme", EXP),
        "openIdConnectSecurityScheme":
            (ONE, "OpenIdConnectSecurityScheme", EXP),
        "mtlsSecurityScheme": (ONE, "MutualTlsSecurityScheme", EXP),
    },
    "APIKeySecurityScheme": {
        "description": (ONE, STR, IMP),
        "location": (ONE, STR, REQ),
        "name": (ONE, STR, REQ),
    },
    "HTTPAuthSecurityScheme": {
        "description": (ONE, STR, IMP),
        "scheme": (ONE, STR, REQ),
        "bearerFormat": (ONE, STR, IMP),
    },
    "OAuth2SecurityScheme": {
        "description": (ONE, STR, IMP),
        "flows": (ONE, "OAuthFlows", REQ),
        "oauth2MetadataUrl": (ONE, STR, IMP),
    },
    "OpenIdConnectSecurityScheme": {
        "description": (ONE, STR, IMP),
        "openIdConnectUrl": (ONE, STR, REQ),
    },
    "MutualTlsSecurityScheme": {"description": (ONE, STR, IMP)},
    "OAuthFlows": {
        "authorizationCode": (ONE, "AuthorizationCodeOAuthFlow", EXP),
        "clientCredentials": (ONE, "ClientCredentialsOAuthFlow", EXP),
        "implicit": (ONE, "ImplicitOAuthFlow", EXP),
        "password": (ONE, "PasswordOAuthFlow", EXP),
        "deviceCode": (ONE, "DeviceCodeOAuthFlow", EXP),
    },
    "AuthorizationCodeOAuthFlow": {
        "authorizationUrl": (ONE, STR, REQ),
        "tokenUrl": (ONE, STR, REQ),
        "refreshUrl": (ONE, STR, IMP),
        "scopes": (MAP, STR, REQ),
        "pkceRequired": (ONE, BOOL, IMP),
    },
    "ClientCredentialsOAuthFlow": {
        "tokenUrl": (ONE, STR, REQ),
        "refreshUrl": (ONE, STR, IMP),
        "scopes": (MAP, STR, REQ),
    },
    "ImplicitOAuthFlow": {
        "authorizationUrl": (ONE, STR, IMP),
        "refreshUrl": (ONE, STR, IMP),
        "scopes": (MAP, STR, IMP),
    },
    "PasswordOAuthFlow": {
        "tokenUrl": (ONE, STR, IMP),
        "refreshUrl": (ONE, STR, IMP),
        "scopes": (MAP, STR, IMP),
    },
    "DeviceCodeOAuthFlow": {
        "deviceAuthorizationUrl": (ONE, STR, REQ),
        "tokenUrl": (ONE, STR, REQ),
        "refreshUrl": (ONE, STR, IMP),
        "scopes": (MAP, STR, REQ),
    },
}


def _is_default(value, cardinality, kind):
    if cardinality == REP:
        return isinstance(value, list) and not value
    if cardinality == MAP:
        return isinstance(value, dict) and not value
    if kind == STR:
        return value == ""
    if kind == BOOL:
        return value is False
    return False


def _strip_field(value, cardinality, kind):
    if kind not in PROTO:
        return value
    if cardinality == REP and isinstance(value, list):
        return [strip_defaults(v, kind) for v in value]
    if cardinality == MAP and isinstance(value, dict):
        return {k: strip_defaults(v, kind) for k, v in value.items()}
    if cardinality == ONE:
        return strip_defaults(value, kind)
    return value


def strip_defaults(value, message):
    if not isinstance(value, dict):
        return value
    fields = PROTO[message]
    out = {}
    for name, item in value.items():
        if name not in fields:
            out[name] = item
            continue
        cardinality, kind, presence = fields[name]
        if item is None and presence != REQ:
            continue
        if presence == IMP and _is_default(item, cardinality, kind):
            continue
        out[name] = _strip_field(item, cardinality, kind)
    return out


def without_signatures(card):
    return {k: v for k, v in card.items() if k != "signatures"}


def spec_payload(card):
    return jcs(strip_defaults(without_signatures(card), "AgentCard"))


_EMPTY = object()


def _clean_empty(value):
    if isinstance(value, dict):
        out = {}
        for key, item in value.items():
            cleaned = _clean_empty(item)
            if cleaned is not _EMPTY:
                out[key] = cleaned
        return out if out else _EMPTY
    if isinstance(value, list):
        items = [_clean_empty(v) for v in value]
        items = [v for v in items if v is not _EMPTY]
        return items if items else _EMPTY
    if isinstance(value, str) and value == "":
        return _EMPTY
    return value


def sdk_payload(card):
    cleaned = _clean_empty(without_signatures(card))
    return jcs({} if cleaned is _EMPTY else cleaned)


# --------------------------------------------------------------------------
# base64url, keys, ES256

_B64URL = re.compile(r"[A-Za-z0-9_-]*")


def b64url_encode(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def b64url_decode(text):
    """Unpadded, canonical base64url only; ValueError otherwise."""
    if not isinstance(text, str) or not _B64URL.fullmatch(text):
        raise ValueError("not base64url")
    if len(text) % 4 == 1:
        raise ValueError("bad base64url length")
    try:
        data = base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))
    except binascii.Error as exc:
        raise ValueError(str(exc))
    if b64url_encode(data) != text:
        raise ValueError("non-canonical base64url")
    return data


P = 0xffffffff00000001000000000000000000000000ffffffffffffffffffffffff
N = 0xffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551
B = 0x5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b
G = (0x6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296,
     0x4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5)


def on_curve(point):
    x, y = point
    if not (0 <= x < P and 0 <= y < P):
        return False
    return (y * y - (x * x * x - 3 * x + B)) % P == 0


def point_add(a, b):
    """Affine addition; None is the point at infinity."""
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
    y = (slope * (a[0] - x) - a[1]) % P
    return (x, y)


def point_mul(k, point):
    result = None
    for bit in bin(k)[2:]:
        result = point_add(result, result)
        if bit == "1":
            result = point_add(result, point)
    return result


def es256_verify(public, message, signature):
    if public is None or len(signature) != 64 or not on_curve(public):
        return False
    r = int.from_bytes(signature[:32], "big")
    s = int.from_bytes(signature[32:], "big")
    if not (1 <= r < N and 1 <= s < N):
        return False
    z = int.from_bytes(hashlib.sha256(message).digest(), "big")
    w = pow(s, -1, N)
    point = point_add(point_mul(z * w % N, G), point_mul(r * w % N, public))
    return point is not None and point[0] % N == r


def jwk_point(jwk):
    """The public point of a P-256 JWK, or None when it is not usable."""
    try:
        if jwk["kty"] != "EC" or jwk["crv"] != "P-256":
            return None
        x = b64url_decode(jwk["x"])
        y = b64url_decode(jwk["y"])
    except (KeyError, TypeError, ValueError):
        return None
    if len(x) != 32 or len(y) != 32:
        return None
    point = (int.from_bytes(x, "big"), int.from_bytes(y, "big"))
    return point if on_curve(point) else None


def thumbprint(jwk):
    """RFC 7638 thumbprint of an EC JWK."""
    members = {name: jwk.get(name) for name in ("crv", "kty", "x", "y")}
    return b64url_encode(hashlib.sha256(jcs(members)).digest())


# --------------------------------------------------------------------------
# Time and origin

_UTC = re.compile(
    r"([0-9]{4})-([0-9]{2})-([0-9]{2})T([0-9]{2}):([0-9]{2}):([0-9]{2})"
    r"(\.[0-9]+)?(?:Z|\+00:00)")


def utc_instant(text):
    match = _UTC.fullmatch(text)
    if not match:
        raise ValueError("not an ISO 8601 UTC time: %r" % text)
    fields = tuple(int(match.group(i)) for i in range(1, 7))
    fraction = Decimal("0" + (match.group(7) or ""))
    return (calendar.timegm(fields + (0, 0, 0)), fraction)


def origin(url):
    """(scheme, host, port), or None when the URL has no usable origin."""
    if not isinstance(url, str) or "\\" in url:
        return None
    if any(ord(c) <= 0x20 or ord(c) == 0x7f for c in url):
        return None
    try:
        parts = urlsplit(url)
        scheme = parts.scheme.lower()
        host = parts.hostname
        port = parts.port
    except ValueError:
        return None
    if not scheme or not host:
        return None
    if port is None:
        port = {"https": 443, "http": 80}.get(scheme)
    return (scheme, host.lower(), port)


# --------------------------------------------------------------------------
# Verification steps

def parse_card(text):
    raw = text.encode("utf-8", "surrogatepass")
    if len(raw) > MAX_CARD_BYTES:
        raise Refusal("card_too_large")
    try:
        card = strict_json(raw.decode("utf-8"))
    except ValueError:
        raise Refusal("card_malformed")
    if not isinstance(card, dict):
        raise Refusal("card_malformed")
    return card


def parse_signature_entry(entry):
    """Return (protected string, signature bytes, kid or None)."""
    if not isinstance(entry, dict):
        raise Refusal("card_malformed")
    if "header" in entry:
        raise Refusal("card_header_untrusted")
    if set(entry) != {"protected", "signature"}:
        raise Refusal("card_malformed")
    try:
        signature = b64url_decode(entry["signature"])
        header_bytes = b64url_decode(entry["protected"])
        header = strict_json(header_bytes.decode("utf-8"))
    except ValueError:
        raise Refusal("card_malformed")
    if len(signature) != 64 or not isinstance(header, dict):
        raise Refusal("card_malformed")
    if set(header) - {"alg", "kid", "typ"}:
        raise Refusal("card_header_untrusted")
    if header.get("alg") != "ES256":
        raise Refusal("card_algorithm_refused")
    if "typ" in header and header["typ"] != "JOSE":
        raise Refusal("card_malformed")
    if "kid" in header and not isinstance(header["kid"], str):
        raise Refusal("card_malformed")
    return entry["protected"], signature, header.get("kid")


def check_signatures(card, payload, keys, now):
    """Return the pinned key records under which some entry verified."""
    entries = card.get("signatures")
    if not isinstance(entries, list) or not 1 <= len(entries) <= MAX_SIGNATURES:
        raise Refusal("card_unsigned")

    instant = utc_instant(now)
    live = [k for k in keys
            if k.get("retire_after") is None
            or utc_instant(k["retire_after"]) > instant]
    if not live:
        raise Refusal("card_key_retired")

    parsed = [parse_signature_entry(e) for e in entries]
    pinned = [(k, jwk_point(k["jwk"]), thumbprint(k["jwk"])) for k in live]
    thumbprints = {t for _, _, t in pinned}
    body = b64url_encode(payload)

    verified = {}
    named_key_failed = False
    for protected, signature, kid in parsed:
        signing_input = (protected + "." + body).encode("ascii")
        matched = False
        for index, (record, point, _) in enumerate(pinned):
            if es256_verify(point, signing_input, signature):
                matched = True
                verified[index] = record
        if not matched and kid in thumbprints:
            named_key_failed = True
    if named_key_failed:
        raise Refusal("card_signature_invalid")
    if not verified:
        raise Refusal("card_key_unknown")
    return list(verified.values())


def check_interface(card, pinned_origin):
    interfaces = card.get("supportedInterfaces")
    if not isinstance(interfaces, list):
        interfaces = []
    matching = [i for i in interfaces
                if isinstance(i, dict)
                and i.get("protocolBinding") == "JSONRPC"
                and i.get("protocolVersion") == "1.0"]
    if not matching:
        raise Refusal("card_interface_missing")
    wanted = origin(pinned_origin)
    if wanted is None or all(origin(i.get("url")) != wanted for i in matching):
        raise Refusal("card_origin_mismatch")


def epoch_extension(card):
    capabilities = card.get("capabilities")
    if not isinstance(capabilities, dict):
        return None
    extensions = capabilities.get("extensions")
    if not isinstance(extensions, list):
        return None
    for extension in extensions:
        if isinstance(extension, dict) and extension.get("uri") == EPOCH_URI:
            return extension
    return None


def check_floor(card, digest, case, verified_keys):
    """Return (floor after, whether the floor was raised)."""
    floor = case["floor"]
    extension = epoch_extension(card)
    if extension is None:
        return floor, False
    params = extension.get("params")
    epoch = params.get("epoch") if isinstance(params, dict) else None
    if type(epoch) is not int or not 0 <= epoch <= MAX_SAFE_INTEGER:
        raise Refusal("card_epoch_malformed")
    if floor == "unreadable":
        raise Refusal("card_floor_unreadable")
    if floor is not None:
        if epoch < floor["epoch"]:
            raise Refusal("card_rolled_back")
        if epoch == floor["epoch"]:
            if digest != floor["card_sha256"]:
                raise Refusal("card_changed_without_epoch")
            return floor, False
    if all(k.get("retire_after") is not None for k in verified_keys):
        return floor, False
    if not case["floor_writable"]:
        raise Refusal("card_floor_unwritable")
    return {"epoch": epoch, "card_sha256": digest}, True


def verify(case):
    """Return (result in the expected shape, rules-agree flag or None)."""
    floor = case["floor"]
    peer = case["peer"]
    agree = None
    try:
        card = parse_card(case["card"])
        try:
            payload = spec_payload(card)
            agree = payload == sdk_payload(card)
        except RecursionError:
            raise Refusal("card_malformed")
        keys = check_signatures(card, payload, peer["keys"], case["now"])
        check_interface(card, peer["origin"])
        digest = hashlib.sha256(payload).hexdigest()
        floor_after, raised = check_floor(card, digest, case, keys)
        wanted = peer.get("card_version")
        if wanted is not None and card.get("version") != wanted:
            raise Refusal("card_version_mismatch")
    except Refusal as refusal:
        # An "unreadable" floor has no value to report.
        return ({"verdict": refusal.code, "floor_after": None if floor == "unreadable" else floor,
                 "card_change_row": False}, agree)
    change = (isinstance(floor, dict) and not raised
              and digest != floor["card_sha256"])
    return ({"verdict": "verified", "floor_after": floor_after,
             "card_change_row": change}, agree)


# --------------------------------------------------------------------------
# Command line

def load_file(path):
    with open(path, "rb") as handle:
        return strict_json(handle.read().decode("utf-8"))


def agree_word(agree):
    return "n/a" if agree is None else ("yes" if agree else "no")


def stable(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"))


def run_fixture(directory):
    paths = sorted(glob.glob(
        os.path.join(glob.escape(directory), "cards", "*.json")))
    if not paths:
        print("no card case under %s" % directory)
        return 1
    failures = 0
    for path in paths:
        name = os.path.basename(path)
        case_id = name[:-len(".json")]
        expected_path = os.path.join(directory, "expected", "cards", name)
        try:
            result, agree = verify(load_file(path))
            got = stable(result)
            if not os.path.isfile(expected_path):
                failures += 1
                print("%s MISSING expected file; got %s same_bytes=%s"
                      % (case_id, got, agree_word(agree)))
                continue
            expected = stable(load_file(expected_path))
        except Exception as exc:  # a broken case must not hide the others
            failures += 1
            print("%s ERROR %s: %s" % (case_id, type(exc).__name__, exc))
            continue
        if got == expected:
            print("%s ok %s same_bytes=%s"
                  % (case_id, result["verdict"], agree_word(agree)))
        else:
            failures += 1
            print("%s DIFF expected %s got %s same_bytes=%s"
                  % (case_id, expected, got, agree_word(agree)))
    print("%d case(s), %d failure(s)" % (len(paths), failures))
    return 1 if failures else 0


def main(argv):
    if len(argv) == 2 and argv[0] == "--fixture":
        return run_fixture(argv[1])
    if len(argv) != 1 or argv[0].startswith("-"):
        print("usage: verify_card.py <case.json> | --fixture <dir>",
              file=sys.stderr)
        return 2
    try:
        result, agree = verify(load_file(argv[0]))
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as exc:
        print("bad case file: %s: %s" % (type(exc).__name__, exc),
              file=sys.stderr)
        return 2
    print(json.dumps(result))
    # stderr, so that stdout stays exactly the expected shape.
    print("spec and SDK canonical rules give the same bytes: %s"
          % agree_word(agree), file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
