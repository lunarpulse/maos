"""Contract v1.5.1 rulings for the standalone verifier, written from the contract text and built from scratch
with the independent producer of test_forgery.py (no fixture case is read).

Run:  python3 -m unittest discover -s tools/verify-evidence/tests -p 'test_contract_151.py'
"""
import base64
import json
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import test_forgery as T  # noqa: E402
from test_forgery import ORIGIN, Bundle, row_leaf, row_record, row_spec  # noqa: E402


def note_for(b, size, origin=ORIGIN, signer=T.HEAD):
    leaves = [row_leaf(s) for s in b.rows[:size]]
    text = "%s\n%d\n%s\n" % (origin, size, base64.b64encode(T.tree_root(leaves)).decode())
    line = "\u2014 %s %s\n" % (origin, base64.b64encode(signer.id4 + signer.sign(text.encode())).decode())
    return text.encode() + b"\n" + line.encode()


class Contract151(T.Runner):
    def write_note(self, name, data):
        path = os.path.join(self.tmp, name)
        with open(path, "wb") as f:
            f.write(data)
        return path

    # ---- 2, 3: inputs that crashed

    def test_origin_with_a_non_ascii_character_is_origin_mismatch(self):
        b = Bundle()
        saved = self.write_note("e.note", note_for(b, 5, origin=ORIGIN + "\u00e9"))
        v = self.refused(b, ["origin_mismatch"], extra=["--consistent-with", saved], exact=True)
        self.assertEqual(v["counts"]["verified"], 8)                    # a supplied note never changes counts
        c = Bundle()
        c.note_origin = ORIGIN + "\u00e9"
        self.refused(c, ["origin_mismatch"])

    def test_receipt_type_that_is_not_a_string_is_format(self):
        for odd in ([], {}, 7, None):
            b = Bundle()
            r = T.backfill()
            b.receipts = [r, dict(r, type=odd)]
            self.refused(b, ["format"])

    # ---- 4: the verifier reads any valid JSON form of a line

    def test_json_white_space_and_escapes_in_the_lines_are_read(self):
        def loosen(data):
            out = b""
            for line in data.split(b"\n")[:-1]:
                text = json.dumps(json.loads(line), ensure_ascii=True, separators=(", ", ": ")).replace("/", "\\/")
                out += text.encode() + b"\r\n"
            return out
        b = Bundle()
        b.transform = {"rows.jsonl": loosen, "receipts.jsonl": loosen}
        code, v = self.run_bundle(b)
        self.assertEqual((code, v["classes"], v["counts"]["verified"]), (0, [], 8))

    def test_blank_line_in_rows_is_still_unreadable(self):
        b = Bundle()
        b.transform = {"rows.jsonl": lambda d: d + b"\n"}
        code, v = self.run_bundle(b)
        self.assertEqual((code, v["classes"]), (2, ["input_unreadable"]))

    # ---- 5: a supplied head inside the bundle; its witness marker

    def test_supplied_head_inside_the_bundle_is_refused(self):
        b = Bundle()
        code, v = self.run_bundle(b, extra=["--consistent-with", "{bundle}/checkpoint.note"])
        self.assertEqual((code, v["classes"]), (2, ["trust_inside_bundle"]))

    def test_supplied_head_is_reported_as_not_witnessed(self):
        b = Bundle()
        saved = self.write_note("saved.note", note_for(b, 5))
        b.members["consistency.json"] = T.canon({"earlier_size": 5, "head_size": 8, "proof": [
            p.hex() for p in T.consistency_proof([row_leaf(s) for s in b.rows], 5)]})
        code, out = self.run_bundle(b, extra=["--consistent-with", saved], text=True)
        self.assertEqual(code, 0)
        self.assertIn("consistency with the supplied head: consistent", out)
        self.assertIn("supplied head: not externally witnessed", out)

    # ---- 6: the index's witness list and created_at

    def test_witness_list_must_equal_the_notes_listed(self):
        for wit in ([], [{"note": "nonexistent.note", "status": "not externally witnessed"}] * 3,
                    [{"note": "checkpoint.note", "status": "not externally witnessed"}] * 2):
            b = Bundle()
            b.index_over = {"witness": wit}
            self.refused(b, ["format"])
        b = Bundle()
        b.members["earlier.note"] = b"x"                        # listed, so the list needs a second entry
        self.refused(b, ["format"])
        b.index_over = {"witness": [{"note": "checkpoint.note", "status": "not externally witnessed"},
                                    {"note": "earlier.note", "status": "not externally witnessed"}]}
        code, v = self.run_bundle(b)
        self.assertEqual((code, v["classes"]), (0, []))

    def test_created_at_must_be_a_real_time(self):
        for bad in ("9999-99-99T99:99:99Z", "2023-02-29T00:00:00Z", "2023-04-31T00:00:00Z", "2023-11-14T24:00:00Z",
                    "2023-11-14T23:60:00Z", "2023-11-14T23:59:60Z", "2023-00-10T00:00:00Z"):
            b = Bundle()
            b.index_over = {"created_at": bad}
            self.refused(b, ["format"])
        for good in ("2024-02-29T23:59:59Z", "2000-02-29T00:00:00Z"):
            b = Bundle()
            b.index_over = {"created_at": good}
            self.assertEqual(self.run_bundle(b)[0], 0)

    # ---- 7: the digest of the gaps is always compared

    def test_backfill_gaps_digest_is_compared_with_no_gap_shipped(self):
        b = Bundle()
        b.boundary = 3
        b.receipts = [T.backfill(count=3, gaps=T.sha(b"one gap").hex())]
        v = self.refused(b, ["gap_unexplained"])
        self.assertEqual(v["counts"]["verified"], 8)
        self.assertEqual(v["payload_states"]["held_at_backfill"], 3)
        ok = Bundle()
        ok.boundary = 3
        ok.receipts = [T.backfill(count=3)]
        self.assertEqual(self.run_bundle(ok)[0], 3)

    # ---- 8: a range is accepted if any matching receipt passes, in any order

    def test_range_verdict_does_not_depend_on_receipt_order(self):
        for bad_first in (True, False):
            b = T.with_range(Bundle(), 3, 1)
            good = b.receipts[-1]
            bad = T.receipt("expiry", T.HEAD, **dict(b.range_fields, seq=2))     # its manifest member is absent
            b.receipts = [b.receipts[0]] + ([bad, good] if bad_first else [good, bad])
            code, v = self.run_bundle(b)
            self.assertEqual((code, v["classes"], v["counts"]["expired"]), (0, [], 3), bad_first)

    # ---- 12: manifest and payload forms, reason-2 gap, resume content, receipt digits

    def test_manifest_entry_with_a_foreign_algorithm_is_invalid(self):
        self.refused(T.with_range(Bundle(), 3, 1, manifest_kw={"algorithm": "RSA-PSS-4096"}), ["expiry_unrecorded"])

    def test_manifest_signatures_null_does_not_fall_back_to_the_block(self):
        self.refused(T.with_range(Bundle(), 3, 1, manifest_kw={"mode": "null_with_block"}), ["expiry_unrecorded"])

    def test_float_under_an_unknown_manifest_key_is_unreadable(self):
        b = T.with_range(Bundle(), 3, 1, manifest_kw={"extra": {"x_future": 1.5}})
        code, v = self.run_bundle(b)
        self.assertEqual((code, v["classes"], v["head_size"]), (2, ["input_unreadable"], 8))
        ok = T.with_range(Bundle(), 3, 1, manifest_kw={"extra": {"x_future": 15}})
        self.assertEqual(self.run_bundle(ok)[0], 0)

    def test_blob_payload_in_hex_object_form_is_format(self):
        b = Bundle()
        recs = [row_record(s) for s in b.rows]
        recs[2]["payload"] = {"hex": b.rows[2]["payload"].hex()}
        b.records = recs
        b.units = [(1, bytes.fromhex(r["leaf"])) for r in recs]
        v = self.refused(b, ["format"])
        self.assertEqual((v["counts"]["verified"], v["counts"]["failed"]), (7, 1))

    def test_reason_2_gap_that_breaks_the_id_rule_raises_both_classes(self):
        b = Bundle()
        recs = [row_record(s) for s in b.rows[:3]]
        recs.append({"t": "gap", "index": 3, "after_id": 1, "last_id": 5, "reason": 2, "evidence": "00" * 32})
        tail = [row_spec(i, id=i + 3) for i in range(4, 8)]
        recs += [row_record(s) for s in tail]
        b.records = recs
        b.units = [(1, bytes.fromhex(r["leaf"])) for r in recs[:3]] + [(1, T.gap_leaf(1, 5, 2, bytes(32)))] \
            + [(1, row_leaf(s)) for s in tail]
        v = self.refused(b, ["format", "gap_unexplained"])
        self.assertEqual(v["counts"]["unaccounted"], 1)

    def test_resume_receipt_content_is_checked_against_the_head(self):
        def resume(size, root):
            return T.receipt("resume", resumed_size=size, resumed_root=root, abandoned_size="unknown", abandoned_root="unknown",
                             signed_at_size=min(size, 8))
        honest = Bundle()
        head_root = T.tree_root([row_leaf(s) for s in honest.rows]).hex()
        for rc in (resume(9, T.sha(b"r").hex()), resume(8, T.sha(b"other root").hex())):
            b = Bundle()
            b.receipts.append(rc)
            v = self.refused(b, ["format"])
            self.assertEqual(v["resumed"], [])
        b = Bundle()
        b.receipts.append(resume(8, head_root))                      # at the head with the head's own root
        code, v = self.run_bundle(b)
        self.assertEqual((code, len(v["resumed"])), (3, 1))
        b = Bundle()
        b.receipts.append(resume(5, T.sha(b"earlier root").hex()))   # below the head: not checked here
        self.assertEqual(self.run_bundle(b)[0], 3)

    def test_receipt_number_of_21_digits_is_a_limit(self):
        b = Bundle()
        b.receipts = [T.backfill(size=10 ** 20)]
        code, v = self.run_bundle(b)
        self.assertEqual((code, v["classes"], v["head_size"]), (2, ["input_limit"], 8))
        ok = Bundle()
        ok.receipts = [T.backfill(size=10 ** 19)]                      # 20 digits: inside the limit
        self.assertEqual(self.run_bundle(ok)[1]["classes"], [])

    # ---- 11: folding leaves as rows arrive

    def test_fold_equals_the_root_of_the_kept_leaves(self):
        leaves = [T.sha(b"leaf%d" % i) for i in range(70)]
        for n in range(0, 70):
            fold = T.verify.Fold()
            for h in leaves[:n]:
                fold.add(1, h)
            self.assertEqual(fold.root(), T.tree_root(leaves[:n]), n)
        fold = T.verify.Fold()                                       # aligned nodes are folded like leaves
        for size, h in [(2, T.tree_root(leaves[0:2])), (1, leaves[2])]:
            fold.add(size, h)
        self.assertEqual(fold.root(), T.tree_root(leaves[:3]))


if __name__ == "__main__":
    unittest.main()
