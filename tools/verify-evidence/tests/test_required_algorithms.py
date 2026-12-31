"""A trust file that requires ML-DSA-44 is applied to every note and manifest, not only to the head.

The notes are the frozen both-algorithms bundle of evidence-anchor-v1 (its head carries an Ed25519 and an
ML-DSA-44 line), with the ML-DSA-44 line removed from the note under test.
"""
import contextlib
import io
import json
import os
import shutil
import tempfile
import unittest
from unittest import mock

import test_forgery as forgery
from test_forgery import verify
from test_hostile import FIXTURE

ANCHOR = os.path.join(os.path.dirname(FIXTURE), "evidence-anchor-v1", "inputs")
BUNDLE = os.path.join(ANCHOR, "cases", "trust_v2_ml_dsa_head_passes", "bundle")
BOTH = os.path.join(ANCHOR, "trust", "anchor-v2-both.json")


def run(args):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = verify.main(args + ["--json"])
    return code, json.loads(out.getvalue())["classes"]


def without_ml_dsa(note):
    kept = [ln for ln in note.decode().splitlines(True) if len(ln) < 2000]
    assert len(kept) == len(note.decode().splitlines()) - 1, "one ML-DSA-44 line"
    return "".join(kept).encode()


class RequiredAlgorithms(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="evreq-")
        self.addCleanup(shutil.rmtree, self.tmp, True)

    def path(self, name, data):
        path = os.path.join(self.tmp, name)
        with open(path, "wb") as f:
            f.write(data)
        return path

    def test_a_supplied_note_needs_every_required_algorithm(self):
        with open(os.path.join(BUNDLE, "checkpoint.note"), "rb") as f:
            full = f.read()
        for flag in ("--consistent-with", "--witness-checkpoint"):
            for note, want in ((full, (0, [])), (without_ml_dsa(full), (1, ["policy_downgrade"]))):
                with self.subTest(flag=flag, want=want):
                    args = ["--trust", BOTH, flag, self.path("saved.note", note), BUNDLE]
                    self.assertEqual(run(args), want)

    def ed25519_only(self, bundle, required, extra=()):
        """The verdict of an Ed25519-only bundle whose head alone is taken to carry the required algorithms."""
        doc = forgery.trust_doc()
        doc.update(schema="maos.verifier-trust.v2", required_algorithms=required)
        trust = self.path("trust.json", json.dumps(doc).encode())
        root = tempfile.mkdtemp(dir=self.tmp)
        path = bundle.emit(root)
        real, calls = verify.head_policy, []

        def head_policy(note, trust, bad):
            keys, cls = real(note, trust, bad)
            calls.append(note)
            if len(calls) == 1 and keys is not None:
                keys = keys + [mock.Mock(algorithm="ML-DSA-44", vkey="stand-in", key_id="00" * 16)]
            return keys, cls

        with mock.patch.object(verify, "head_policy", head_policy):
            return run(["--trust", trust, *extra, path])

    def test_a_v1_manifest_needs_every_required_algorithm(self):
        for required, want in ((["Ed25519"], []), (["Ed25519", "ML-DSA-44"], ["policy_downgrade"])):
            with self.subTest(required=required):
                bundle = forgery.with_range(forgery.Bundle())
                self.assertEqual(self.ed25519_only(bundle, required), (1 if want else 0, want))

    def test_a_bundled_earlier_note_needs_every_required_algorithm(self):
        for required, want in ((["Ed25519"], []), (["Ed25519", "ML-DSA-44"], ["policy_downgrade"])):
            with self.subTest(required=required):
                bundle = forgery.Bundle()
                leaves = [forgery.row_leaf(s) for s in bundle.rows]
                earlier = forgery.tree_root(leaves[:5])
                body = "%s\n5\n%s\n" % (forgery.ORIGIN, forgery.base64.b64encode(earlier).decode())
                line = forgery.base64.b64encode(forgery.HEAD.id4 + forgery.HEAD.sign(body.encode())).decode()
                bundle.members["earlier.note"] = ("%s\n\u2014 %s %s\n" % (body, forgery.ORIGIN, line)).encode()
                bundle.members["consistency.json"] = forgery.canon({"earlier_size": 5, "head_size": 8, "proof": [
                    p.hex() for p in forgery.consistency_proof(leaves, 5)]})
                bundle.index_over["witness"] = [{"note": n, "status": "not externally witnessed"}
                                                for n in ("checkpoint.note", "earlier.note")]
                # the bundled note is read only under a witness policy
                policy = ["--witness-policy", self.path("policy.txt", b"quorum none\n")]
                self.assertEqual(self.ed25519_only(bundle, required, policy), (1 if want else 0, want))


if __name__ == "__main__":
    unittest.main()
