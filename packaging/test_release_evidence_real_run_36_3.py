#!/usr/bin/env python3
"""Story 36.3 (N2): the real-run record is covered by a signed sums file, and the shipped verifier
checks it.

No cargo, docker or network. A complete `dist` is built as release.yml builds it (the synthetic signed
two-manifest release of the 36.7 fixture, then the record and its sums file signed with the release
key) and `packaging/verify-release.py --require-evidence` runs over it. The publish list is read from
release.yml itself: a file added to it that no signed sums file covers fails here.
"""
import hashlib
import json
import pathlib
import re
import unittest

import test_release_evidence_36_7 as base
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

ROOT = base.ROOT
verifier = base.verifier
RECORD = verifier.RECORD
RECORD_SUMS = verifier.RECORD_SUMS
WORKFLOW = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")


def publish_patterns(text):
    """The `files: |` block of the publish step, the `dist/` prefix removed."""
    lines = text.splitlines()
    start = next(i for i, line in enumerate(lines) if re.fullmatch(r" *files: \|", line))
    indent = len(lines[start]) - len(lines[start].lstrip())
    out = []
    for line in lines[start + 1 :]:
        if not line.strip():
            continue
        if len(line) - len(line.lstrip()) <= indent:
            break
        out.append(line.strip().removeprefix("dist/"))
    return out


class RealRunRecord(base.Fixture):
    def stage_record(self, key=None, listed=(RECORD,)):
        (self.dist / RECORD).write_text(
            json.dumps({"schema": "maos.evidence-real-run.v1", "verified_share": "100.0000", "build": "test"}) + "\n"
        )
        self.write_sums(RECORD_SUMS, list(listed))
        manifest = (self.dist / RECORD_SUMS).read_bytes()
        (self.dist / (RECORD_SUMS + ".sig")).write_bytes((key or self.key).sign(hashlib.sha256(manifest).digest()))

    def complete_dist(self):
        self.build_release()
        self.stage_record()

    def covered(self):
        names = set()
        for sums in ("SHA256SUMS", "SHA256SUMS-packages", RECORD_SUMS):
            names |= set(verifier.parse_manifest((self.dist / sums).read_bytes()))
            names |= {sums, sums + ".sig"}
        return names

    def uncovered(self, patterns):
        """Files of dist that the publish list names and no signed sums file covers."""
        covered = self.covered()
        found = set()
        for pattern in patterns:
            for path in self.dist.glob(pattern):
                if path.is_file() and path.name not in covered:
                    found.add(path.name)
        return sorted(found)

    def test_a_complete_dist_verifies_and_every_published_file_is_covered(self):
        self.complete_dist()
        self.assertEqual(self.uncovered(publish_patterns(WORKFLOW)), [])
        self.assertEqual(self.verify("require"), "verified")
        self.assertIn(RECORD, publish_patterns(WORKFLOW))

    def test_a_file_added_to_the_publish_list_and_not_covered_fails(self):
        self.complete_dist()
        (self.dist / "extra-report.json").write_text("{}\n")
        patterns = publish_patterns(WORKFLOW) + ["extra-report.json"]
        self.assertEqual(self.uncovered(patterns), ["extra-report.json"])
        self.refuses("primary asset not listed in a signed manifest: extra-report.json", self.verify, "require")

    def test_the_record_without_its_signed_sums_is_refused(self):
        self.complete_dist()
        for name in (RECORD_SUMS, RECORD_SUMS + ".sig"):
            (self.dist / name).unlink()
        self.refuses("not covered by its signed sums", self.verify, "require")

    def test_the_sums_without_the_record_is_refused(self):
        self.complete_dist()
        (self.dist / RECORD).unlink()
        self.refuses("not covered by its signed sums", self.verify, "require")

    def test_a_record_changed_after_it_was_signed_is_refused(self):
        self.complete_dist()
        (self.dist / RECORD).write_text('{"verified_share": "100.0000", "edited": true}\n')
        self.refuses(f"SHA256 mismatch: {RECORD}", self.verify, "require")

    def test_a_record_signed_by_another_key_is_refused(self):
        self.build_release()
        self.stage_record(key=Ed25519PrivateKey.from_private_bytes(bytes(range(1, 33))))
        with self.assertRaises(Exception):
            self.verify("require")

    def test_the_sums_file_must_list_exactly_the_record(self):
        self.build_release()
        (self.dist / "other.json").write_text("{}\n")
        self.stage_record(listed=(RECORD, "other.json"))
        self.refuses("must list exactly", self.verify, "require")

    def test_a_release_without_a_record_still_verifies(self):
        self.build_release()
        self.assertEqual(self.verify("require"), "verified")

    def test_the_job_runs_the_shipped_verifier_after_the_last_file_lands_in_dist(self):
        verify_run = WORKFLOW.index("verify-release.py --directory dist")
        record_written = WORKFLOW.index("dist/SHA256SUMS-evidence-real-run.sig\n          cargo run")
        self.assertGreater(verify_run, record_written)
        self.assertGreater(verify_run, WORKFLOW.index("evidence-real-run.py --cases"))
        self.assertLess(verify_run, WORKFLOW.index("name: Require the release notes file"))


if __name__ == "__main__":
    unittest.main()
