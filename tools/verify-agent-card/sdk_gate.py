#!/usr/bin/env python3
"""Story 39.4's gate: a card this Host signed verifies, under each pinned key, in the reference SDK (a2a-sdk, pinned by
hash in requirements-sdk.txt) and in the standard-library verifier. The two signing rules must therefore agree.

    sdk_gate.py <directory holding card.json and pins.json>
"""

import json
import pathlib
import subprocess
import sys
import tempfile

from a2a.types import AgentCard
from a2a.utils import signing
from google.protobuf.json_format import ParseDict
from jwt import PyJWK

HERE = pathlib.Path(__file__).resolve().parent


def main(directory):
    raw = (directory / "card.json").read_text(encoding="utf-8")
    pins = json.loads((directory / "pins.json").read_text(encoding="utf-8"))
    card = json.loads(raw)
    if not pins or len(card.get("signatures", [])) != len(pins):
        raise SystemExit("the gate needs one pin per signature, and at least one")
    interface = card["supportedInterfaces"][0]["url"]
    origin = "/".join(interface.split("/")[:3])
    for pin in pins:
        key = PyJWK(dict(pin), algorithm="ES256")
        message = ParseDict(card, AgentCard(), ignore_unknown_fields=False)
        signing.create_signature_verifier(lambda kid, jku, key=key: key, ["ES256"])(message)
        case = {
            "case": "host-card", "clause": "contract card.issue", "now": "2030-01-01T00:00:00Z",
            "peer": {"keys": [{"jwk": pin, "retire_after": None}], "card_version": None, "origin": origin},
            "floor": None, "floor_writable": True, "etag": None, "card": raw,
        }
        with tempfile.NamedTemporaryFile("w", suffix=".json", encoding="utf-8") as handle:
            json.dump(case, handle)
            handle.flush()
            out = subprocess.run(
                [sys.executable, str(HERE / "verify_card.py"), handle.name], capture_output=True, text=True, check=True
            )
        verdict = json.loads(out.stdout.strip().splitlines()[0])["verdict"]
        if verdict != "verified":
            raise SystemExit(f"verify_card.py refuses the Host's card: {verdict}")
    print(f"the Host's card verifies under {len(pins)} pinned key(s) in a2a-sdk and verify_card.py")


if __name__ == "__main__":
    main(pathlib.Path(sys.argv[1]))
