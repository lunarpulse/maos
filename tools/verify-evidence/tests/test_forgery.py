"""Evidence-level forgeries against verify.py.

A dishonest Host holds its signing keys, so every forgery here is a complete bundle that is re-signed
where the Host could re-sign. The fixture's private test seeds are not readable without opening the
fixture generator, so the builder below mints fresh keys and writes a matching trust file: the bundles are
built from scratch in a temporary directory (nothing is checked in) by a small independent producer.

Each forgery asserts an exit status and failure classes from the contract and never accepts exit 0 or 3.
Run:  python3 -m unittest discover -s tools/verify-evidence/tests -p 'test_forgery.py'
"""
import base64
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import verify  # noqa: E402  (group arithmetic and tree hashing only; vectors check both)

VERIFY = os.path.join(os.path.dirname(HERE), "verify.py")
LOG = "00112233445566778899aabbccddeeff"
OTHER_LOG = "ffeeddccbbaa99887766554433221100"
ORIGIN = "maos/tlog/v1/" + LOG
EMPTY = hashlib.sha256(b"").hexdigest()


def sha(b):
    return hashlib.sha256(b).digest()


def u64(n):
    return n.to_bytes(8, "big")


# ---------------------------------------------------------------- keys and signing


def sign(seed, msg):
    h = hashlib.sha512(seed).digest()
    a = (int.from_bytes(h[:32], "little") & ((1 << 254) - 8)) | (1 << 254)
    pk = verify._encode(verify._mul(verify._B, a))
    r = int.from_bytes(hashlib.sha512(h[32:] + msg).digest(), "little") % verify._L
    big_r = verify._encode(verify._mul(verify._B, r))
    k = int.from_bytes(hashlib.sha512(big_r + pk + msg).digest(), "little") % verify._L
    return big_r + ((r + k * a) % verify._L).to_bytes(32, "little")


class Key:
    def __init__(self, label, uses, **extra):
        self.seed = sha(label.encode())
        h = hashlib.sha512(self.seed).digest()
        a = (int.from_bytes(h[:32], "little") & ((1 << 254) - 8)) | (1 << 254)
        self.pk = verify._encode(verify._mul(verify._B, a))
        self.key_id = verify.key_id_of(self.pk)
        self.id4 = sha(ORIGIN.encode() + b"\n\x01" + self.pk)[:4]
        self.uses = uses
        self.extra = extra

    def vkey(self):
        return "%s+%s+%s" % (ORIGIN, self.id4.hex(), base64.b64encode(b"\x01" + self.pk).decode())

    def sign(self, msg):
        return sign(self.seed, msg)


HEAD = Key("head", ["checkpoint", "receipt"])
HEAD2 = Key("head2", ["checkpoint"])
MANI = Key("manifest", ["manifest"])
RECV_ONLY = Key("receipt-only", ["receipt"])
UNPINNED = Key("unpinned", ["checkpoint", "receipt"])


def trust_doc(keys=(HEAD, MANI), required=1, origin=ORIGIN, accept=("Ed25519",), overrides=None):
    ks = []
    for k in keys:
        e = {"vkey": k.vkey(), "use": k.uses}
        e.update(overrides.get(k, {}) if overrides else {})
        e.update(k.extra)
        ks.append(e)
    return {"schema": "maos.verifier-trust.v1", "origin": origin, "keys": ks, "accept_algorithms": list(accept),
            "required_signatures": required}


# ---------------------------------------------------------------- typed values, rows, trees


def enc(v):
    if v is None:
        return b"\x00"
    if isinstance(v, int):
        return b"\x01" + v.to_bytes(8, "big", signed=True)
    if isinstance(v, str):
        b = v.encode()
        return b"\x03" + u64(len(b)) + b
    return b"\x04" + u64(len(v)) + v


def jv(v):
    if isinstance(v, bytes):
        return {"hex": v.hex()}
    return v


def canon(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode() + b"\n"


def tree_root(hashes):
    return verify.root_from_units((1, h) for h in hashes)


def consistency_proof(leaves, m):
    def sub(m, d, b):
        n = len(d)
        if m == n:
            return [] if b else [tree_root(d)]
        k = 1
        while k * 2 < n:
            k *= 2
        if m <= k:
            return sub(m, d[:k], b) + [tree_root(d[k:])]
        return sub(m - k, d[k:], False) + [tree_root(d[:k])]
    return sub(m, leaves, True)


def row_spec(i, **kw):
    """Spec of the row at leaf index i (insertion id i + 1)."""
    s = {"index": i, "id": i + 1, "frame": sha(b"frame%d" % i)[:16], "ts": 1700000000000000000 + i * 1000,
         "pid": 4100 + i, "nonce": 42, "kind": 7, "origin": 3, "from": "alpha", "to": "beta", "cap": None,
         "intent": "task.run", "corr": "c%d" % i, "payload": b'{"n":%d}' % i, "salt": sha(b"salt%d" % i)[:16],
         "scrubbed": None, "tail": False}
    s.update(kw)
    return s


def commitment(s):
    return sha(b"maos.tlog.payload.v1\x00" + s["salt"] + enc(s["from"]) + enc(s["to"]) + enc(s["cap"])
               + enc(s["intent"]) + enc(s["corr"]) + enc(s["payload"]))


def row_leaf(s, pc=None):
    c = bytes.fromhex(pc) if pc else commitment(s)
    data = (b"MAOSROW1" + u64(s["id"]) + enc(s["frame"]) + enc(s["ts"]) + enc(s["pid"]) + enc(s["nonce"])
            + enc(s["kind"]) + enc(s["origin"]) + c)
    return sha(b"\x00" + data)


def row_record(s, leaf=None):
    head = {"t": "row", "index": s["index"], "id": s["id"], "frame_id": jv(s["frame"]), "timestamp_ns": s["ts"],
            "spirit_pid": s["pid"], "boot_nonce": s["nonce"], "kind": s["kind"], "origin": s["origin"]}
    lf = (leaf or row_leaf(s)).hex()
    if s["scrubbed"] is not None:
        head.update({"payload": base64.b64encode(s["scrubbed"]).decode(), "leaf": lf, "pc": commitment(s).hex()})
        return head
    head.update({"from_spirit_id": s["from"], "to_spirit_id": s["to"], "capability_token": jv(s["cap"]),
                 "intent": s["intent"], "correlation_id": s["corr"],
                 "payload": base64.b64encode(s["payload"]).decode(), "leaf": lf, "salt": s["salt"].hex()})
    return head


def gap_leaf(after, last, reason, evidence):
    return sha(b"\x00MAOSGAP1" + u64(after) + u64(last) + bytes([reason]) + evidence)


# ---------------------------------------------------------------- receipts


FIELDS = {
    "scrub": ["log_id", "insertion_id", "frame_id", "scrub_seq", "pc", "replacement_sha256",
              "prev_replacement_sha256", "signed_at_size"],
    "expiry": ["log_id", "seq", "after_id", "first_id", "last_id", "row_count", "leaf_index", "leaf_count",
               "manifest_sha256", "nodes_sha256", "keep_days", "now_ns", "signed_at_size"],
    "backfill": ["log_id", "leaf_count_at_backfill", "gaps_sha256", "signed_at_size"],
    "resume": ["log_id", "resumed_size", "resumed_root", "abandoned_size", "abandoned_root", "signed_at_size"],
}


def receipt(kind, signer=HEAD, body=None, **f):
    f.setdefault("log_id", LOG)
    if body is None:
        body = "maos.receipt.%s.v1\n" % kind + "".join(
            "%s=%s\n" % (k, "none" if f[k] is None else f[k]) for k in FIELDS[kind])
    return {"type": kind, "body": body, "key_id": signer.key_id,
            "signature": signer.sign(body.encode()).hex()}


def backfill(count=0, gaps=EMPTY, size=0, **kw):
    return receipt("backfill", leaf_count_at_backfill=count, gaps_sha256=gaps, signed_at_size=size, **kw)


def scrub_receipt(s, seq=1, pc="auto", prev=None, size=None, **kw):
    repl = sha(s["scrubbed"]).hex()
    fields = dict(insertion_id=s["id"], frame_id=s["frame"].hex(), scrub_seq=seq,
                  pc=commitment(s).hex() if pc == "auto" else pc, replacement_sha256=repl,
                  prev_replacement_sha256=prev, signed_at_size=s["index"] if size is None else size)
    fields.update(kw)
    return receipt("scrub", **fields)


# ---------------------------------------------------------------- the bundle builder


class Bundle:
    """An honest eight-row log; a forgery edits the pieces and emit() signs what the Host could sign."""

    def __init__(self, n=8):
        self.rows = [row_spec(i) for i in range(n)]
        self.records = None            # explicit record list overrides self.rows
        self.units = None              # explicit (size, hash) units overrides the derived ones
        self.head_size = None
        self.receipts = [backfill()]
        self.boundary = 0
        self.note_signers = [HEAD]
        self.note_origin = ORIGIN
        self.note_root = None
        self.note_text = None          # raw note bytes override
        self.index_signer = HEAD
        self.index_over = {}
        self.omit_from_index = set()
        self.members = {}              # extra members: name -> bytes
        self.manifest_signer = MANI
        self.trust = trust_doc()
        self.consistent_with = None
        self.transform = {}            # member name -> function applied to its bytes before hashing
        self.range_fields = None

    def positions(self):
        recs = self.records if self.records is not None else [row_record(s) for s in self.rows]
        return recs

    def emit(self, root):
        os.makedirs(os.path.join(root, "bundle", "manifests"), exist_ok=True)
        d = os.path.join(root, "bundle")
        if self.records is None:
            recs = [row_record(s) for s in self.rows]
            units = [(1, bytes.fromhex(r["leaf"])) for r in recs if not self.rows[recs.index(r)]["tail"]]
            head = len(units)
        else:
            recs, units = self.records, self.units
            head = sum(u[0] for u in units)
        if self.head_size is not None:
            head = self.head_size
        root_hash = self.note_root or tree_root_units(units)
        body = "%s\n%d\n%s\n" % (self.note_origin, head, base64.b64encode(root_hash).decode())
        if self.note_text is not None:
            note = self.note_text
        else:
            note = body.encode() + b"\n"
            for k in sorted(self.note_signers, key=lambda k: k.pk):
                note += "\u2014 %s %s\n".encode() % (self.note_origin.encode(), base64.b64encode(
                    k.id4 + k.sign(body.encode())).encode() if False else base64.b64encode(
                    k.id4 + k.sign(body.encode())))
        members = {"checkpoint.note": note, "rows.jsonl": b"".join(canon(r) for r in recs),
                   "receipts.jsonl": b"".join(canon(r) for r in self.receipts)}
        members.update(self.members)
        for name, fn in self.transform.items():
            members[name] = fn(members[name])
        listed = [n for n in sorted(members) if n not in self.omit_from_index]
        index = {"schema": "maos.evidence-bundle.v1", "origin": ORIGIN, "head_size": head,
                 "head_root": root_hash.hex(), "head_signed_at_ns": 1700000100000000000,
                 "files": [{"path": n, "sha256": sha(members[n]).hex(), "bytes": len(members[n])} for n in listed],
                 "checkpoint_required": True,
                 "witness": [{"note": "checkpoint.note", "status": "not externally witnessed"}],
                 "backfill": {"leaf_count_at_backfill": self.boundary}, "created_at": "2023-11-14T22:15:00Z",
                 "producer_version": "forgery-suite"}
        index.update(self.index_over)
        ev = canon(index)
        sig = self.index_signer.sign(b"maos.evidence-index.v1\n" + sha(ev))
        members["evidence.json"] = ev
        members["evidence.json.sig"] = canon({"key_id": self.index_signer.key_id, "signature": sig.hex()})
        for name, data in members.items():
            path = os.path.join(d, *name.split("/"))
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "wb") as f:
                f.write(data)
        return d


def tree_root_units(units):
    return verify.root_from_units(units)


def manifest_file(seq, after, first, last, count, signer=MANI, algorithm="Ed25519", extra=None, mode="list"):
    obj = {"schema_version": "maos.audit-segment.v1", "seq": seq, "file": "%010d.sqlite" % seq, "after_rowid": after,
           "first_rowid": first, "last_rowid": last, "row_count": count, "min_timestamp_ns": 1, "max_timestamp_ns": 2,
           "file_sha256": "00" * 32, "content_digest": "11" * 32, "merkle_root": "22" * 32, "host": "forger"}
    digest = verify.manifest_projection(obj)[1]
    sig = signer.sign(digest).hex()
    if mode == "list":
        obj["signatures"] = [{"algorithm": algorithm, "key_id": signer.key_id, "signature": sig}]
    elif mode == "null_with_block":
        obj["signatures"] = None
        obj["signature_block"] = {"algorithm": "Ed25519", "attester_pubkey": signer.pk.hex(), "signature": sig}
    obj.update(extra or {})
    return json.dumps(obj, indent=2).encode()


def with_range(b, count=3, start=1, signer_receipt=HEAD, manifest_signer=MANI, manifest_kw=None, **over):
    """Replace the rows at leaf indexes start .. start+count-1 by one expired range with honest receipt and manifest."""
    rows = b.rows
    leaves = [row_leaf(s) for s in rows[start:start + count]]
    sizes = verify.aligned_sizes(start, start + count)
    nodes, at = [], 0
    for size in sizes:
        nodes.append((size, tree_root(leaves[at:at + size])))
        at += size
    first, last = rows[start]["id"], rows[start + count - 1]["id"]
    rec = {"t": "range", "index": start, "count": count, "first_id": first, "last_id": last,
           "nodes": [{"size": s, "hash": h.hex()} for s, h in nodes]}
    mf = manifest_file(1, first - 1, first, last, count, manifest_signer, **(manifest_kw or {}))
    digest = hashlib.sha256()
    for s, h in nodes:
        digest.update(u64(s) + h)
    fields = dict(seq=1, after_id=first - 1, first_id=first, last_id=last, row_count=count, leaf_index=start,
                  leaf_count=count, manifest_sha256=sha(mf).hex(), nodes_sha256=digest.hexdigest(), keep_days=365,
                  now_ns=1700000050000000000, signed_at_size=start + count)
    fields.update(over)
    b.range_fields = dict(fields)
    b.records = [row_record(s) for s in rows[:start]] + [rec] + [row_record(s) for s in rows[start + count:]]
    b.units = [(1, row_leaf(s)) for s in rows[:start]] + nodes + [(1, row_leaf(s)) for s in rows[start + count:]]
    b.members["manifests/0000000001.manifest.json"] = mf
    b.receipts.append(receipt("expiry", signer_receipt, **fields))
    return b


# ---------------------------------------------------------------- the tests


class Runner(unittest.TestCase):
    """Builds a bundle in a temporary directory and runs verify.py over it."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="evforge-")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.n = 0

    def run_bundle(self, b, extra=(), trust=None, text=False):
        self.n += 1
        root = os.path.join(self.tmp, "c%d" % self.n)
        os.makedirs(root)
        d = b.emit(root)
        extra = [x.replace("{bundle}", d) for x in extra]
        tpath = os.path.join(self.tmp, "trust%d.json" % self.n)
        with open(tpath, "w") as f:
            json.dump(trust if trust is not None else b.trust, f)
        p = subprocess.run([sys.executable, "-B", VERIFY, "--trust", tpath] + ([] if text else ["--json"])
                           + list(extra) + [d], stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=60)
        return p.returncode, (p.stdout.decode() if text else json.loads(p.stdout.decode()))

    def refused(self, b, classes, code=1, exact=True, **kw):
        got, v = self.run_bundle(b, **kw)
        self.assertNotIn(got, (0, 3), "a forgery passed: %s" % json.dumps(v["classes"]))
        self.assertEqual((got, v["exit"]), (code, code), v["classes"])
        if exact:
            self.assertEqual(v["classes"], sorted(classes))
        else:
            for c in classes:
                self.assertIn(c, v["classes"])
        return v


class Forgery(Runner):
    # honest control: the builder produces bundles the verifier accepts

    def test_00_honest_bundle_passes(self):
        code, v = self.run_bundle(Bundle())
        self.assertEqual((code, v["classes"], v["counts"]["verified"]), (0, [], 8))

    def test_00b_honest_scrub_and_range_pass(self):
        b = Bundle()
        b.rows[5]["scrubbed"] = b'{"redacted":true}'
        b.receipts.append(scrub_receipt(b.rows[5]))
        with_range(b, 3, 1)
        code, v = self.run_bundle(b)
        self.assertEqual((code, v["classes"], v["counts"]["scrubbed"], v["counts"]["expired"]), (0, [], 1, 3))

    # ---- receipts

    def scrubbed_bundle(self):
        b = Bundle()
        b.rows[3]["scrubbed"] = b'{"redacted":true}'
        return b

    def test_01_receipt_for_another_row(self):
        b = self.scrubbed_bundle()
        other = dict(b.rows[2], scrubbed=b'{"redacted":true}')       # a receipt that names row id 3
        b.receipts.append(scrub_receipt(other))
        # row 3 is a salt record under a receipt that carries a pc (format); row 4 has no receipt
        self.refused(b, ["format", "scrub_unrecorded"])

    def test_02_receipt_with_the_right_id_and_a_foreign_frame(self):
        b = self.scrubbed_bundle()
        b.receipts.append(scrub_receipt(b.rows[3], frame_id=sha(b"other")[:16].hex()))
        self.refused(b, ["scrub_unrecorded"])

    def test_03_scrub_receipt_signed_by_the_manifest_key(self):
        b = self.scrubbed_bundle()
        b.receipts.append(scrub_receipt(b.rows[3]))
        b.receipts[-1] = receipt("scrub", MANI, **dict((k, v) for k, v in zip(FIELDS["scrub"], [
            LOG, 4, b.rows[3]["frame"].hex(), 1, commitment(b.rows[3]).hex(), sha(b.rows[3]["scrubbed"]).hex(), None,
            3])))
        self.refused(b, ["key_unknown", "scrub_unrecorded"])

    def test_04_scrub_receipt_of_another_log(self):
        b = self.scrubbed_bundle()
        b.receipts.append(scrub_receipt(b.rows[3], log_id=OTHER_LOG))
        self.refused(b, ["origin_mismatch", "scrub_unrecorded"])

    def test_05_scrub_receipt_names_another_commitment(self):
        b = self.scrubbed_bundle()
        b.receipts.append(scrub_receipt(b.rows[3], pc=sha(b"forged").hex()))
        self.refused(b, ["scrub_unrecorded"])

    def test_06_replacement_hash_of_another_body(self):
        b = self.scrubbed_bundle()
        b.receipts.append(scrub_receipt(b.rows[3], replacement_sha256=sha(b"something else").hex()))
        self.refused(b, ["row_mismatch"])

    def test_07_scrub_chain_with_a_wrong_previous_hash(self):
        b = self.scrubbed_bundle()
        b.receipts.append(scrub_receipt(b.rows[3]))
        b.receipts.append(scrub_receipt(b.rows[3], seq=2, prev=sha(b"not the first").hex()))
        self.refused(b, ["chain_link"])

    def test_08_receipt_key_bound_edge(self):
        b = self.scrubbed_bundle()
        b.receipts.append(scrub_receipt(b.rows[3]))
        # the key may vouch for leaf indexes below 3; the scrubbed row sits at index 3
        b.trust = trust_doc(keys=(HEAD, MANI, RECV_ONLY))
        b.receipts[-1] = receipt("scrub", RECV_ONLY, **dict(zip(FIELDS["scrub"], [
            LOG, 4, b.rows[3]["frame"].hex(), 1, commitment(b.rows[3]).hex(), sha(b.rows[3]["scrubbed"]).hex(), None,
            3])))
        b.trust = trust_doc(keys=(HEAD, MANI, Key("receipt-only", ["receipt"], valid_through_size=3)))
        self.refused(b, ["key_retired", "scrub_unrecorded"])

    def test_09_backfill_receipt_with_a_wrong_count(self):
        b = Bundle()
        b.receipts = [backfill(count=5)]
        self.refused(b, ["format"])

    def test_10_backfill_receipt_signed_by_an_unpinned_key(self):
        b = Bundle()
        b.receipts = [backfill(signer=UNPINNED)]
        self.refused(b, ["evidence_required_missing", "key_unknown"])

    def test_11_second_backfill_receipt(self):
        b = Bundle()
        b.receipts = [backfill(), backfill()]
        self.refused(b, ["evidence_required_missing"])

    def test_12_resume_receipt_of_another_log(self):
        b = Bundle()
        b.receipts.append(receipt("resume", log_id=OTHER_LOG, resumed_size=5, resumed_root=sha(b"r").hex(),
                                  abandoned_size=7, abandoned_root=sha(b"a").hex(), signed_at_size=5))
        self.refused(b, ["origin_mismatch"])

    # ---- expiry ranges

    def test_13_range_overlapping_retained_rows(self):
        b = with_range(Bundle(), 3, 1)
        b.records.insert(2, row_record(b.rows[2]))        # a retained row inside the expired range
        b.units.insert(1 + 2, (1, row_leaf(b.rows[2])))
        self.refused(b, ["position_unaccounted"], exact=False)

    def test_14_range_without_its_manifest(self):
        b = with_range(Bundle(), 3, 1)
        del b.members["manifests/0000000001.manifest.json"]
        self.refused(b, ["expiry_unrecorded"])

    def test_15_range_manifest_signed_by_the_receipt_key(self):
        b = with_range(Bundle(), 3, 1, manifest_signer=HEAD)
        self.refused(b, ["expiry_unrecorded"])

    def test_16_expiry_receipt_for_other_nodes(self):
        b = with_range(Bundle(), 3, 1, nodes_sha256=sha(b"other nodes").hex())
        self.refused(b, ["expiry_unreceipted"])

    def test_17_range_ids_shifted(self):
        b = with_range(Bundle(), 3, 1)
        b.records[1]["first_id"] += 1
        b.records[1]["last_id"] += 1
        self.refused(b, ["expiry_unreceipted"], exact=False)

    def test_18_expiry_receipt_signed_beyond_the_key_bound(self):
        b = with_range(Bundle(), 3, 1, signer_receipt=Key("receipt-only", ["receipt"]))
        b.trust = trust_doc(keys=(HEAD, MANI, Key("receipt-only", ["receipt"], valid_through_size=3)))
        # the range's last leaf index is 3, so a bound of 3 (indexes 0-2) refuses it
        self.refused(b, ["key_retired", "expiry_unreceipted"])

    # ---- the head, the index and the inventory

    def test_19_threshold_two_with_one_key_twice(self):
        b = Bundle()
        b.trust = trust_doc(keys=(HEAD, HEAD2, MANI), required=2)
        body = "%s\n8\n%s\n" % (ORIGIN, base64.b64encode(bytes.fromhex(
            "00" * 32)).decode())
        b.note_signers = [HEAD]
        got = Bundle()
        got.trust = b.trust
        # a note that repeats the first key's line
        sample = got
        root = tree_root_units([(1, row_leaf(s)) for s in sample.rows])
        text = "%s\n8\n%s\n" % (ORIGIN, base64.b64encode(root).decode())
        line = "\u2014 %s %s\n" % (ORIGIN, base64.b64encode(HEAD.id4 + HEAD.sign(text.encode())).decode())
        sample.note_text = text.encode() + b"\n" + line.encode() * 2
        self.refused(sample, ["policy_threshold"])

    def test_20_head_signed_by_a_receipt_only_key(self):
        b = Bundle()
        b.trust = trust_doc(keys=(RECV_ONLY, HEAD2, MANI))
        b.note_signers = [RECV_ONLY]
        b.index_signer = RECV_ONLY
        self.refused(b, ["key_unknown"])

    def test_21_index_signed_by_a_checkpoint_only_key(self):
        b = Bundle()
        b.trust = trust_doc(keys=(HEAD, HEAD2, MANI))
        b.note_signers = [HEAD]
        b.index_signer = HEAD2
        self.refused(b, ["key_unknown"])

    def test_22_head_signed_by_an_unpinned_key(self):
        b = Bundle()
        b.note_signers = [UNPINNED]
        self.refused(b, ["key_unknown"])

    def test_23_index_names_fewer_files(self):
        b = Bundle()
        b.omit_from_index = {"rows.jsonl"}
        self.refused(b, ["format"])                       # a member present and not listed (b5) comes before b6
        c = Bundle()
        c.members["earlier.note"] = b"x"
        c.omit_from_index = {"earlier.note"}
        self.refused(c, ["format"])

    def test_24_index_claims_no_checkpoint_is_required(self):
        b = Bundle()
        b.index_over = {"checkpoint_required": False}
        self.refused(b, ["format"])

    def test_25_head_size_in_the_index_differs_from_the_note(self):
        b = Bundle()
        b.index_over = {"head_size": 7}
        self.refused(b, ["format"])

    def test_26_two_heads_in_one_note(self):
        b = Bundle()
        root = tree_root_units([(1, row_leaf(s)) for s in b.rows])
        text = "%s\n8\n%s\n" % (ORIGIN, base64.b64encode(root).decode())
        line = "\u2014 %s %s\n" % (ORIGIN, base64.b64encode(HEAD.id4 + HEAD.sign(text.encode())).decode())
        b.note_text = (text.encode() + b"\n" + line.encode()) * 2
        self.refused(b, ["format"])

    def test_27_signed_head_over_a_root_that_is_not_the_logs(self):
        b = Bundle()
        b.note_root = sha(b"another log")
        b.index_over = {"head_root": sha(b"another log").hex()}
        self.refused(b, ["root_mismatch"])

    # ---- rows

    def test_28_changed_committed_column_with_the_old_leaf(self):
        b = Bundle()
        recs = [row_record(s) for s in b.rows]
        recs[2]["intent"] = "task.forged"
        b.records = recs
        b.units = [(1, bytes.fromhex(r["leaf"])) for r in recs]
        self.refused(b, ["row_mismatch"])

    def test_29_salt_swapped_between_two_rows(self):
        b = Bundle()
        recs = [row_record(s) for s in b.rows]
        recs[1]["salt"], recs[2]["salt"] = recs[2]["salt"], recs[1]["salt"]
        b.records = recs
        b.units = [(1, bytes.fromhex(r["leaf"])) for r in recs]
        self.refused(b, ["row_mismatch"])

    def test_30_duplicate_insertion_id(self):
        b = Bundle()
        b.rows[4] = row_spec(4, id=4)            # re-leafed honestly, signed, but the id repeats
        self.refused(b, ["format", "gap_unexplained"])     # the repeated id, then the id that skips

    def test_31_leaves_reordered_and_re_signed(self):
        b = Bundle()
        b.rows[3], b.rows[4] = row_spec(3, id=5, frame=b.rows[4]["frame"]), row_spec(4, id=4, frame=b.rows[3]["frame"])
        self.refused(b, ["format", "gap_unexplained"])

    def test_32_row_relabelled_as_a_tail_row(self):
        b = Bundle()
        recs = [row_record(s) for s in b.rows]
        recs[5]["index"] = 99
        b.records = recs
        b.units = [(1, bytes.fromhex(r["leaf"])) for r in recs]
        b.head_size = 8
        self.refused(b, ["gap_unexplained", "position_unaccounted"], exact=False)

    def test_33_gap_not_listed_in_the_backfill_receipt(self):
        b = Bundle()
        recs = [row_record(s) for s in b.rows[:3]]
        recs.append({"t": "gap", "index": 3, "after_id": 3, "last_id": 5, "reason": 1, "evidence": "ab" * 32})
        tail = [row_spec(i, id=i + 3) for i in range(4, 8)]
        recs += [row_record(s) for s in tail]
        b.records = recs
        b.units = [(1, bytes.fromhex(r["leaf"])) for r in recs[:3]] + [(1, gap_leaf(3, 5, 1, bytes.fromhex("ab" * 32)))] \
            + [(1, row_leaf(s)) for s in tail]
        b.boundary = 4
        b.receipts = [backfill(count=4, gaps=EMPTY)]
        self.refused(b, ["gap_unexplained"])

    def test_34_unexplained_gap(self):
        b = Bundle()
        recs = [row_record(s) for s in b.rows[:3]]
        recs.append({"t": "gap", "index": 3, "after_id": 3, "last_id": 5, "reason": 2, "evidence": "00" * 32})
        tail = [row_spec(i, id=i + 3) for i in range(4, 8)]
        recs += [row_record(s) for s in tail]
        b.records = recs
        b.units = [(1, bytes.fromhex(r["leaf"])) for r in recs[:3]] + [(1, gap_leaf(3, 5, 2, bytes(32)))] \
            + [(1, row_leaf(s)) for s in tail]
        self.refused(b, ["gap_unexplained"])

    # ---- the auditor's earlier head

    def test_35_forged_history_against_a_saved_head(self):
        honest = Bundle()
        honest_leaves = [row_leaf(s) for s in honest.rows]
        earlier_root = tree_root(honest_leaves[:5])
        text = "%s\n5\n%s\n" % (ORIGIN, base64.b64encode(earlier_root).decode())
        note = text.encode() + b"\n" + ("\u2014 %s %s\n" % (ORIGIN, base64.b64encode(
            HEAD.id4 + HEAD.sign(text.encode())).decode())).encode()
        path = os.path.join(self.tmp, "saved.note")
        with open(path, "wb") as f:
            f.write(note)
        forged = Bundle()
        forged.rows[1] = row_spec(1, intent="task.rewritten")        # row 2 rewritten, honestly re-leafed
        fl = [row_leaf(s) for s in forged.rows]
        proof = consistency_proof(fl, 5)
        forged.members["consistency.json"] = canon({"earlier_size": 5, "head_size": 8, "proof": [p.hex() for p in proof]})
        self.refused(forged, ["inconsistent_head"], extra=["--consistent-with", path])
        # and the honest proof of the honest tree does not help the forged head either
        forged.members["consistency.json"] = canon({"earlier_size": 5, "head_size": 8, "proof": [
            p.hex() for p in consistency_proof(honest_leaves, 5)]})
        self.refused(forged, ["inconsistent_head"], extra=["--consistent-with", path])

    def test_36_trust_file_of_another_origin(self):
        b = Bundle()
        b.trust = trust_doc(origin="maos/tlog/v1/" + OTHER_LOG)
        self.refused(b, ["origin_mismatch"])


if __name__ == "__main__":
    unittest.main()
