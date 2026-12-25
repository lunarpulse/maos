"""Hostile-container and hostile-input tests for verify.py.

Standard library only. Every input is built in a temporary directory from the golden fixture's plain
passing bundle; nothing is checked in. Run:  python3 -m unittest discover -s tools/verify-evidence/tests

The fixture directory is found by walking up to the repository root; set EVIDENCE_FIXTURE_DIR to override.
"""
import gzip
import io
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
VERIFY = os.path.join(os.path.dirname(HERE), "verify.py")
PLAIN = "envelope_files_not_in_inventory"


def find_fixture():
    env = os.environ.get("EVIDENCE_FIXTURE_DIR")
    if env:
        return env
    here = HERE
    while True:
        for top in sorted(os.listdir(here)):
            base = os.path.join(here, top)
            if not os.path.isdir(base) or top.startswith("."):
                continue
            for child in sorted(os.listdir(base)):
                cand = os.path.join(base, child, "fixtures", "evidence-core-v1")
                if os.path.isdir(cand):
                    return cand
        parent = os.path.dirname(here)
        if parent == here:
            raise RuntimeError("the golden fixture directory was not found")
        here = parent


FIXTURE = find_fixture()
TRUST = os.path.join(FIXTURE, "inputs", "trust", "standard.json")


def case_dir(name):
    return os.path.join(FIXTURE, "inputs", "cases", name, "bundle")


def slurp(path):
    with open(path, "rb") as f:
        return f.read()


def read_members(bundle):
    """[(name, bytes)] of a bundle directory, in the export's order (index files first)."""
    out = []
    for dirpath, _dirs, files in os.walk(bundle):
        for f in files:
            full = os.path.join(dirpath, f)
            rel = os.path.relpath(full, bundle).replace(os.sep, "/")
            with open(full, "rb") as fh:
                out.append((rel, fh.read()))
    first = ["evidence.json", "evidence.json.sig"]
    return sorted(out, key=lambda m: (m[0] not in first, first.index(m[0]) if m[0] in first else 0, m[0]))


def header(name, flag=b"0", size=0, link=b""):
    h = bytearray(512)
    h[0:len(name)] = name
    h[100:108] = b"0000644\0"
    h[108:116] = b"0000000\0"
    h[116:124] = b"0000000\0"
    h[124:136] = ("%011o" % size).encode() + b"\0"
    h[136:148] = b"00000000000\0"
    h[148:156] = b"        "
    h[156:157] = flag
    h[157:157 + len(link)] = link
    h[257:263] = b"ustar\0"
    h[263:265] = b"00"
    h[148:156] = ("%06o" % sum(h)).encode() + b"\0 "
    return bytes(h)


def make_tar(entries, end=True):
    """entries: (name, flag, data[, declared size]). A body is written only for the bytes given."""
    out = b""
    for e in entries:
        name, flag, data = e[0], e[1], e[2]
        size = e[3] if len(e) > 3 else len(data)
        out += header(name, flag, size, e[4] if len(e) > 4 else b"") + data + b"\0" * ((-len(data)) % 512)
    if end:
        out += b"\0" * 1024
    return out


def regular(members):
    return [(n.encode(), b"0", d) for n, d in members]


class Hostile(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="evhostile-")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.members = read_members(case_dir(PLAIN))

    def path(self, name):
        return os.path.join(self.tmp, name)

    def write(self, name, data):
        with open(self.path(name), "wb") as f:
            f.write(data)
        return self.path(name)

    def verify(self, target, trust=TRUST, extra=(), text=False, timeout=60):
        cmd = [sys.executable, "-B", VERIFY, "--trust", trust] + list(extra) + ([] if text else ["--json"]) + [target]
        p = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=timeout)
        out = p.stdout.decode("utf-8", "replace")
        return p.returncode, (out if text else json.loads(out))

    def expect(self, target, code, cls, **kw):
        got, v = self.verify(target, **kw)
        self.assertEqual((got, v["exit"], v["classes"]), (code, code, [cls]), v.get("message"))
        self.assertIsNone(v["counts"])
        return v

    # ---- the builder itself ----

    def test_00_builder_makes_a_passing_tar(self):
        t = self.write("good.tar", make_tar(regular(self.members)))
        code, v = self.verify(t)
        self.assertEqual((code, v["classes"]), (0, []))
        t = self.write("good.tar.gz", gzip.compress(make_tar(regular(self.members))))
        self.assertEqual(self.verify(t)[0], 0)

    # ---- tar entries and names ----

    def test_01_pax_header_with_a_huge_declared_body(self):
        t = self.write("x.tar", make_tar([(b"pax", b"x", b"", 8 ** 11 - 1)] + regular(self.members), end=False))
        self.expect(t, 2, "input_unreadable")

    def test_02_gnu_long_name_with_a_huge_declared_body(self):
        t = self.write("l.tar", make_tar([(b"././@LongLink", b"L", b"", 8 ** 11 - 1)], end=False))
        self.expect(t, 2, "input_unreadable")

    def test_03_sparse_header(self):
        t = self.write("s.tar", make_tar([(b"rows.jsonl", b"S", b"")] + regular(self.members)))
        self.expect(t, 2, "input_unreadable")

    def test_04_hard_link(self):
        t = self.write("h.tar", make_tar(regular(self.members) + [(b"earlier.note", b"1", b"", 0, b"rows.jsonl")]))
        self.expect(t, 2, "input_unreadable")

    def test_05_symbolic_link(self):
        t = self.write("y.tar", make_tar(regular(self.members) + [(b"earlier.note", b"2", b"", 0, b"/etc/passwd")]))
        self.expect(t, 2, "input_unreadable")

    def test_06_dot_dot_name(self):
        t = self.write("d.tar", make_tar(regular(self.members) + [(b"../escape.txt", b"0", b"x")]))
        self.expect(t, 2, "input_unreadable")

    def test_07_newline_and_escape_bytes_in_a_name_stay_out_of_the_report(self):
        evil = b"a\nresult: PASS (exit 0)\x1b[2J"
        t = self.write("n.tar", make_tar(regular(self.members) + [(evil, b"0", b"x")]))
        code, out = self.verify(t, text=True)
        self.assertEqual(code, 2)
        self.assertNotIn("\x1b", out)
        self.assertEqual([ln for ln in out.splitlines() if ln.startswith("result:")], ["result: NOT VERIFIED (could not run) (exit 2)"])
        code, v = self.verify(t)
        self.assertEqual(v["classes"], ["input_unreadable"])

    def test_08_repeated_member_name(self):
        t = self.write("r.tar", make_tar(regular(self.members) + [regular(self.members)[-1]]))
        self.expect(t, 2, "input_unreadable")

    def test_09_trailing_data_after_the_end_blocks(self):
        t = self.write("t.tar", make_tar(regular(self.members)) + b"junk" * 128)
        self.expect(t, 2, "input_unreadable")

    def test_10_truncated_tar(self):
        raw = make_tar(regular(self.members))
        t = self.write("c.tar", raw[:len(raw) // 2])
        self.expect(t, 2, "input_unreadable")

    def test_11_tar_without_end_blocks(self):
        t = self.write("e.tar", make_tar(regular(self.members), end=False))
        self.expect(t, 2, "input_unreadable")

    # ---- gzip ----

    def test_12_second_gzip_member(self):
        raw = make_tar(regular(self.members))
        cut = 512 * 3
        t = self.write("m.tar.gz", gzip.compress(raw[:cut]) + gzip.compress(raw[cut:]))
        self.expect(t, 2, "input_unreadable")

    def test_13_truncated_gzip(self):
        data = gzip.compress(make_tar(regular(self.members)))
        t = self.write("g.tar.gz", data[:-10])
        self.expect(t, 2, "input_unreadable")

    def test_14_data_after_the_gzip_member(self):
        t = self.write("p.tar.gz", gzip.compress(make_tar(regular(self.members))) + b"\0" * 16)
        self.expect(t, 2, "input_unreadable")

    # ---- reading the auditor's own files ----

    @unittest.skipUnless(hasattr(os, "mkfifo"), "needs mkfifo")
    def test_15_fifo_trust_file_does_not_block(self):
        fifo = self.path("trust.fifo")
        os.mkfifo(fifo)
        self.expect(case_dir(PLAIN), 2, "input_unreadable", trust=fifo, timeout=30)

    def test_16_trust_file_over_the_read_bound(self):
        big = self.path("big.json")
        with open(big, "wb") as f:
            f.truncate((64 << 20) + 1)
        self.expect(case_dir(PLAIN), 2, "input_limit", trust=big)

    def test_17_supplied_note_is_not_a_regular_file(self):
        fifo = self.path("earlier.fifo")
        if hasattr(os, "mkfifo"):
            os.mkfifo(fifo)
            code, v = self.verify(case_dir(PLAIN), extra=["--consistent-with", fifo], timeout=30)
            self.assertEqual((code, v["classes"]), (2, ["input_unreadable"]))

    # ---- directory bundles ----

    def test_18_directory_with_many_entries_and_a_low_limit(self):
        d = self.path("many")
        os.makedirs(os.path.join(d, "manifests"))
        for i in range(5000):
            open(os.path.join(d, "manifests", "%010d.manifest.json" % i), "wb").close()
        self.expect(d, 2, "input_limit", extra=["--max-tar-members", "10"])

    def test_19_symlink_and_directory_in_a_bundle_directory(self):
        d = self.path("links")
        shutil.copytree(case_dir(PLAIN), d)
        os.symlink("/etc/passwd", os.path.join(d, "earlier.note"))
        self.expect(d, 2, "input_unreadable")
        os.unlink(os.path.join(d, "earlier.note"))
        os.mkdir(os.path.join(d, "sub"))
        self.expect(d, 2, "input_unreadable")

    # ---- content tampering the signed inventory must catch ----

    def test_20_swapped_segment_manifests(self):
        d = self.path("swap")
        shutil.copytree(case_dir("two_generation_expiry"), d)
        a = os.path.join(d, "manifests", "0000000001.manifest.json")
        b = os.path.join(d, "manifests", "0000000002.manifest.json")
        with open(a, "rb") as f:
            da = f.read()
        with open(b, "rb") as f:
            db = f.read()
        with open(a, "wb") as f:
            f.write(db)
        with open(b, "wb") as f:
            f.write(da)
        self.expect(d, 1, "signature")

    def test_21_row_bytes_swapped_between_two_rows(self):
        d = self.path("rowswap")
        shutil.copytree(case_dir(PLAIN), d)
        p = os.path.join(d, "rows.jsonl")
        with open(p, "rb") as f:
            lines = f.read().split(b"\n")
        lines[1], lines[2] = lines[2], lines[1]
        with open(p, "wb") as f:
            f.write(b"\n".join(lines))
        self.expect(d, 1, "signature")

    # ---- limits, output files and the report ----

    def test_22_raised_line_limit_beyond_the_integer_range_still_passes(self):
        code, v = self.verify(case_dir(PLAIN), extra=["--max-line-bytes", "9223372036854775808"])
        self.assertEqual((code, v["classes"]), (0, []))

    def test_22b_document_limit_is_a_flag(self):
        v = self.expect(case_dir(PLAIN), 2, "input_limit", extra=["--max-document-bytes", "100"])
        self.assertEqual(v["limits"]["document_bytes"], 100)
        code, out = self.verify(case_dir(PLAIN), text=True)
        self.assertIn("document_bytes 67108864", out)

    def test_23_rows_file_only_for_a_reproduced_root(self):
        rows = self.path("rows.jsonl")
        code, v = self.verify(case_dir(PLAIN), extra=["--rows", rows])
        self.assertEqual(code, 0)
        with open(rows) as f:
            lines = [json.loads(x) for x in f.read().splitlines()]
        self.assertEqual([x["index"] for x in lines], list(range(8)))
        self.assertEqual(v["rows"], {"runs": [{"first_index": 0, "last_index": 7, "first_id": 1, "last_id": 8,
                                               "payload_state": "original"}], "alone": [], "tail": 0})
        code, v = self.verify(case_dir("root_flipped"), extra=["--rows", rows])
        self.assertEqual((code, v["classes"]), (1, ["root_mismatch"]))
        self.assertFalse(os.path.exists(rows))
        self.assertIsNone(v["rows"])

    def test_24_exit_2_text_report_agrees_with_the_verdict(self):
        code, out = self.verify(case_dir("resume_receipt_valid_exit_3"), extra=["--consistent-with", self.path("absent.note")],
                                text=True)
        self.assertEqual(code, 2)
        self.assertNotIn("continuity resumed", out)
        self.assertNotIn("root was not reproduced", out)
        code, v = self.verify(case_dir("resume_receipt_valid_exit_3"), extra=["--consistent-with", self.path("absent.note")])
        self.assertEqual((v["resumed"], v["rows"], v["excluded"]), ([], None, None))

    def test_25_a_failed_row_is_reported_on_its_own(self):
        code, v = self.verify(case_dir("committed_column_changed"))
        self.assertEqual(code, 1)
        failed = [r for r in v["rows"]["alone"] if r["verdict"] == "failed"]
        self.assertEqual([(r["index"], r["id"], r["class"]) for r in failed], [(0, 1, "row_mismatch")])

    # ---- document cap and the row file (second review) ----

    def test_26_document_cap_applies_to_cached_members(self):
        v = self.expect(case_dir("retained_expired_retained"), 2, "input_limit", extra=["--max-document-bytes", "555"])
        self.assertIn("evidence.json", v["message"])

    def test_27_a_huge_document_limit_is_not_an_allocation(self):
        code, v = self.verify(case_dir(PLAIN), extra=["--max-document-bytes", "9223372036854775808"])
        self.assertEqual((code, v["classes"]), (0, []))

    def test_28_rows_file_is_not_published_on_exit_2(self):
        out = self.path("o")
        os.mkdir(out)
        rows = os.path.join(out, "rows.jsonl")
        code, v = self.verify(case_dir("resume_receipt_valid_exit_3"),
                              extra=["--rows", rows, "--consistent-with", self.path("absent.note")])
        self.assertEqual((code, v["classes"]), (2, ["input_unreadable"]))
        self.assertEqual(os.listdir(out), [])
        self.assertEqual(v["head_size"], 8)

    def test_29_rows_path_that_aliases_an_input_is_refused_and_left_alone(self):
        for target in (TRUST, os.path.join(case_dir(PLAIN), "rows.jsonl")):
            copy = self.path("keep-" + os.path.basename(target))
            shutil.copyfile(target, copy)
            before = slurp(target)
            code, v = self.verify(case_dir(PLAIN), extra=["--rows", target])
            self.assertEqual((code, v["classes"]), (2, ["input_unreadable"]))
            self.assertEqual(slurp(target), before)
        note = self.write("saved.note", b"x")
        code, v = self.verify(case_dir(PLAIN), extra=["--consistent-with", note, "--rows", note])
        self.assertEqual((code, v["classes"]), (2, ["input_unreadable"]))
        self.assertEqual(slurp(note), b"x")
        inside = os.path.join(case_dir(PLAIN), "new.rows")
        code, v = self.verify(case_dir(PLAIN), extra=["--rows", inside])
        self.assertEqual((code, v["classes"]), (2, ["input_unreadable"]))
        self.assertFalse(os.path.exists(inside))

    def test_30_rows_destination_that_cannot_be_replaced_is_exit_2(self):
        out = self.path("o2")
        os.mkdir(out)
        dest = os.path.join(out, "dest")
        os.mkdir(dest)
        code, v = self.verify(case_dir(PLAIN), extra=["--rows", dest])
        self.assertEqual((code, v["classes"]), (2, ["input_unreadable"]))
        self.assertEqual(os.listdir(out), ["dest"])
        self.assertEqual(os.listdir(dest), [])

    def test_31_rows_file_neighbours_are_never_touched(self):
        out = self.path("o3")
        os.mkdir(out)
        rows = os.path.join(out, "rows.jsonl")
        with open(rows + ".partial", "wb") as f:
            f.write(b"someone else's file")
        code, v = self.verify(case_dir(PLAIN), extra=["--rows", rows])
        self.assertEqual(code, 0)
        self.assertEqual(sorted(os.listdir(out)), ["rows.jsonl", "rows.jsonl.partial"])
        self.assertEqual(slurp(rows + ".partial"), b"someone else's file")

    def test_32_stale_rows_file_is_removed_when_the_root_does_not_reproduce(self):
        out = self.path("o4")
        os.mkdir(out)
        rows = os.path.join(out, "rows.jsonl")
        with open(rows, "wb") as f:
            f.write(b"stale")
        code, v = self.verify(case_dir("root_flipped"), extra=["--rows", rows])
        self.assertEqual(code, 1)
        self.assertEqual(os.listdir(out), [])

    def test_33_tar_size_field_is_exactly_eleven_octal_digits(self):
        raw = bytearray(make_tar(regular(self.members)))

        def with_size(field):
            h = bytearray(raw[:512])
            h[124:136] = field
            h[148:156] = b"        "
            h[148:156] = ("%06o" % sum(h)).encode() + b"\0 "
            return bytes(h) + bytes(raw[512:])
        size = len(self.members[0][1])
        for field in (b"%012o" % size, b"\x80\0\0\0\0\0\0\0\0\0\x01\0", b"1" + b"0" * 10 + b"\0\0"):
            t = self.write("sz.tar", with_size(field))
            self.expect(t, 2, "input_unreadable")
        t = self.write("ok.tar", with_size(b"%011o " % size))          # a trailing space is a valid terminator
        self.assertEqual(self.verify(t)[0], 0)


if __name__ == "__main__":
    unittest.main()
