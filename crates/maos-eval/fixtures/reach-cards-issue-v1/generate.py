#!/usr/bin/env python3
"""Build the frozen golden set for card issuance (scenarios.json, card_form.json).

Expected values come from a small model of the contract's card.issue section.
Assumptions that the contract does not settle are listed in OPEN_POINTS.

Usage: generate.py          write both files beside this script
       generate.py --check  rebuild in memory; exit 1 on any difference
"""

import json
import os
import sys

OPEN_POINTS = [
    "issuedAt: the contract removes only 'the epoch' from the hashed card set. If issuedAt is "
    "hashed, every boot is a change. If it is not hashed but is renewed on an unchanged boot, "
    "peers see equal epoch with different bytes (card_changed_without_epoch). Assumed: not "
    "hashed, and kept while the epoch is kept. Scenarios do not assert issuedAt.",
    "card_set_sha256 is assumed to exclude signatures and key ids, so stage, promote and abandon "
    "do not raise the epoch.",
    "First boot: there is no stored epoch or hash. Assumed: a change, with epoch = now.",
    "Order of signatures and row kids is not stated. Assumed: current key, then staged key.",
    "The boot row is 'once_per: boot' but has one alias field. One row per boot or per alias "
    "is open. Scenarios assert only epoch and kids, which are the same for each alias.",
    "Second stage while one is staged: assumed refused (create-by-link does not replace), "
    "and the first staged key stays.",
    "Promote with nothing staged: the result is not stated. Assumed ok=false, no state change.",
    "Abandon with nothing staged: the result is not stated (it could be an idempotent success). "
    "Assumed ok=false, no state change.",
    "The order of the staged-key check and the epoch write at boot is not stated. The broken-key "
    "scenarios therefore boot an unchanged card set.",
    "Abandon of a broken staged key is assumed to succeed and to let the next boot start. "
    "Promote of a broken staged key is not defined and not covered.",
    "Unwritable epoch store with an unchanged card set: assumed to start, because no write is "
    "needed. A writability probe at each boot would refuse instead. A first boot with an "
    "unwritable store is not covered.",
    "restore_epoch_file restores only the epoch file, not keys. The Host cannot detect the "
    "rollback: a card set equal to the restored hash is served at the lower epoch, and peers "
    "with a higher floor refuse it (card_rolled_back) until a later change or a floor reset.",
    "After a restore with a clock that is behind, an epoch already used for other card bytes can "
    "be issued again (card_changed_without_epoch at peers). Not covered.",
    "Whether promote enforces a boot after stage and the cache wait, or only the runbook does, "
    "is not stated. Scenarios always boot between stage and promote.",
    "A second promote when a .retired file already exists is not defined and not covered.",
    "Stage, promote and abandon before the first boot are not defined and not covered.",
    "Whether alias order changes the canonical card set is not stated. Not covered.",
    "max(stored + 1, now) above 2^53-1 is not defined and not covered.",
    "card_form rules cannot express 'no empty value anywhere', 'absent or non-empty', or the "
    "false values of the unchanged capabilities.",
    "card_form reading assumed: a non_empty rule requires the member in every parent that "
    "exists and is vacuous where the parent is missing; [] after securitySchemes (a map) means "
    "every value; params_keys is the exact key set.",
]

T0 = 1_800_000_000


def card(description, alias="alpha"):
    return {"alias": alias, "description": description}


def boot(now, *cards):
    return {"do": "boot", "now": now, "cards": list(cards)}


def break_key(how):
    return {"do": "break_staged_key", "how": how}


def restore(to_epoch):
    return {"do": "restore_epoch_file", "to_epoch": to_epoch}


STAGE = {"do": "stage"}
PROMOTE = {"do": "promote"}
ABANDON = {"do": "abandon"}
UNWRITABLE = {"do": "make_epoch_store_unwritable"}

A = card("first description")
B = card("second description")
C = card("third description")
BETA = card("beta description", "beta")
BETA2 = card("beta description, revised", "beta")


class HostModel:
    """The contract's issue rules over an initially empty data root."""

    def __init__(self):
        self.epoch = None
        self.card_set = None
        self.history = {}
        self.current = "K1"
        self.staged = None
        self.broken = False
        self.labels = 1
        self.writable = True

    def apply(self, step):
        return getattr(self, "do_" + step["do"])(step)

    def do_boot(self, step):
        refused = {"starts": False, "epoch_file": "unchanged"}
        if self.staged and self.broken:
            return refused
        card_set = sorted((c["alias"], c["description"]) for c in step["cards"])
        if card_set != self.card_set:
            if not self.writable:
                return refused
            now = step["now"]
            self.epoch = now if self.epoch is None else max(self.epoch + 1, now)
            self.card_set = card_set
            self.history[self.epoch] = card_set
        kids = [self.current] + ([self.staged] if self.staged else [])
        return {
            "starts": True,
            "epoch": self.epoch,
            "signed_by": kids,
            "row": {"epoch": self.epoch, "kids": list(kids)},
        }

    def do_stage(self, step):
        if self.staged:
            return {"ok": False}
        self.labels += 1
        self.staged = "K%d" % self.labels
        return {"ok": True}

    def do_promote(self, step):
        if not self.staged:
            return {"ok": False}
        if self.broken:
            raise ValueError("promote of a broken key is not defined")
        self.current, self.staged = self.staged, None
        return {"ok": True}

    def do_abandon(self, step):
        if not self.staged:
            return {"ok": False}
        self.staged, self.broken = None, False
        return {"ok": True}

    def do_break_staged_key(self, step):
        if not self.staged:
            raise ValueError("no staged key to break")
        self.broken = True
        return {}

    def do_make_epoch_store_unwritable(self, step):
        self.writable = False
        return {}

    def do_restore_epoch_file(self, step):
        to_epoch = step["to_epoch"]
        if to_epoch not in self.history or to_epoch >= self.epoch:
            raise ValueError("restore must go back to an earlier stored epoch")
        self.epoch = to_epoch
        self.card_set = self.history[to_epoch]
        return {}


def scripts():
    staged_and_served = [boot(T0, A), STAGE, boot(T0 + 100, A)]
    out = [
        ("first-boot", [boot(T0, A)]),
        ("two-boots-no-change", [boot(T0, A), boot(T0 + 100, A)]),
        ("no-change-clock-behind", [boot(T0, A), boot(T0 - 3600, A)]),
        ("changed-description", [boot(T0, A), boot(T0 + 100, B)]),
        ("change-then-revert", [boot(T0, A), boot(T0 + 100, B), boot(T0 + 200, A)]),
        ("change-in-the-same-second", [boot(T0, A), boot(T0, B)]),
        ("change-with-clock-behind", [
            boot(T0, A), boot(T0 - 3600, B), boot(T0 - 3600, C), boot(T0 - 3600, C),
        ]),
        ("card-set-shares-one-epoch", [
            boot(T0, A, BETA), boot(T0 + 100, A, BETA2), boot(T0 + 200, A, BETA2),
        ]),
        ("card-added-then-removed", [
            boot(T0, A), boot(T0 + 100, A, BETA), boot(T0 + 200, A),
        ]),
        ("restore-then-later-clock-card-differs-from-restored", [
            boot(T0, A), boot(T0 + 100, B), restore(T0), boot(T0 + 200, B),
        ]),
        ("restore-then-later-clock-card-equals-restored", [
            boot(T0, A), boot(T0 + 100, B), restore(T0), boot(T0 + 200, A),
        ]),
        ("restore-then-clock-below-the-lost-epoch", [
            boot(T0, A), boot(T0 + 1000, B), restore(T0), boot(T0 + 500, B),
        ]),
        ("stage-then-boot", staged_and_served),
        ("stage-and-change-then-boot", [boot(T0, A), STAGE, boot(T0 + 100, B)]),
        ("promote-then-boot", staged_and_served + [PROMOTE, boot(T0 + 200, A)]),
        ("abandon-then-boot", staged_and_served + [ABANDON, boot(T0 + 200, A)]),
        ("abandon-then-stage-again", staged_and_served + [
            ABANDON, STAGE, boot(T0 + 200, A),
        ]),
        ("promote-then-stage-again", staged_and_served + [
            PROMOTE, STAGE, boot(T0 + 200, A),
        ]),
        ("second-stage-while-staged", [boot(T0, A), STAGE, STAGE, boot(T0 + 100, A)]),
        ("promote-with-nothing-staged", [boot(T0, A), PROMOTE, boot(T0 + 100, A)]),
        ("abandon-with-nothing-staged", [boot(T0, A), ABANDON, boot(T0 + 100, A)]),
        ("unwritable-store-changed-card-set", [boot(T0, A), UNWRITABLE, boot(T0 + 100, B)]),
        ("unwritable-store-unchanged-card-set", [boot(T0, A), UNWRITABLE, boot(T0 + 100, A)]),
    ]
    for how in ("garbage", "loose_mode", "wrong_curve"):
        out.append(("broken-staged-key-" + how.replace("_", "-"), [
            boot(T0, A), STAGE, break_key(how), boot(T0 + 100, A),
            ABANDON, boot(T0 + 200, A),
        ]))
    return out


def build_scenarios():
    scenarios = []
    for name, steps in scripts():
        host = HostModel()
        scenarios.append({
            "id": name,
            "steps": [dict(step, expect=host.apply(step)) for step in steps],
        })
    if len({s["id"] for s in scenarios}) != len(scenarios):
        raise ValueError("duplicate scenario id")
    return {"scenarios": scenarios}


def build_card_form():
    absent = [
        "securityRequirements",
        "skills[].securityRequirements",
        "capabilities.extensions[].required",
        "signatures[].header",
    ]
    non_empty = [
        "description",
        "supportedInterfaces",
        "capabilities",
        "capabilities.extensions",
        "capabilities.extensions[].uri",
        "capabilities.extensions[].description",
        "capabilities.extensions[].params",
        "skills",
        "skills[].tags",
        "securitySchemes[].mtlsSecurityScheme.description",
        "signatures",
        "signatures[].protected",
        "signatures[].signature",
    ]
    return {
        "forbidden": (
            [{"path": p, "rule": "absent"} for p in absent]
            + [{"path": p, "rule": "non_empty"} for p in non_empty]
        ),
        "extensions": [
            {
                "uri": "urn:maos:a2a:ext:needs-operator:v1",
                "params_keys": ["metadataKey", "replyToHeldTask", "resolver", "states"],
            },
            {
                "uri": "urn:maos:a2a:ext:card-epoch:v1",
                "params_keys": ["epoch", "issuedAt"],
            },
        ],
    }


def render(value):
    return (json.dumps(value, indent=2, sort_keys=True) + "\n").encode("utf-8")


def main(argv):
    if argv not in ([], ["--check"]):
        print("usage: generate.py [--check]", file=sys.stderr)
        return 2
    here = os.path.dirname(os.path.abspath(__file__))
    files = {
        "scenarios.json": render(build_scenarios()),
        "card_form.json": render(build_card_form()),
    }
    status = 0
    for name, data in files.items():
        path = os.path.join(here, name)
        if not argv:
            with open(path, "wb") as handle:
                handle.write(data)
            continue
        try:
            with open(path, "rb") as handle:
                found = handle.read()
        except OSError:
            found = None
        if found != data:
            print("differs: " + name, file=sys.stderr)
            status = 1
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
