# evidence-core-v1: the Epic 36 golden fixture

Revision `evidence-core-v1`, written to `contract.yaml` v1.5.1 (`maos.e36.seams`,
`_bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/`).
It holds the input bytes and one expected verdict for each of the 180 cases named in the contract's
`fixture.cases`. The standalone verifier (story 36.1) and the Rust producer (story 36.2-A) are tested
against it; neither may change a byte of it.

## Who wrote it, and how

- **Author:** a build session separate from the story 36.1 verifier builder (Murat, the BMad Test
  Architect agent), so that the verifier cannot choose inputs that match itself (INV-8).
- **Method:** written from `contract.yaml` before any producer or verifier existed (v1.4.0 first, then
  v1.4.1, which ruled the readings the first pass had to choose, then v1.5.1, whose 14 added cases the
  last pass appended before the freeze). `generate.py` has its own RFC 8032
  signing, HKDF-SHA-256, typed-value encoder, leaf, tree, note, receipt, manifest, index, tar and JSON-line
  writers. It imports no MAOS code and calls no MAOS tool. For the Host segment manifest it read the
  `SegmentManifest` struct in `crates/maos-audit/src/segment.rs`; the signed projection is now fixed by
  `signature_list.segment_manifest.projection`, and the generator reproduces both of its check vectors.
  Before it writes anything it reproduces `leaf_and_tree.check_vector` (preimage, pc, `row_v1`, leaf, both
  record lines, the scrub receipt body, the gap leaf) and stops on any disagreement.
- Everything is built from constants: fixed seeds and salts, fixed times, no clock, no randomness, no
  locale or dict-order dependence. Runs under different `PYTHONHASHSEED`, `TZ` and `LANG` give identical bytes.

## Freeze rule

After story 36.0 closes this directory never changes. A different byte means a new version directory
(`evidence-core-v2`, with `maos.evidence-bundle.v2` read beside v1) and this one stays, with its dual-read
test (E36-REQ-33, -89). `cargo xtask check-fixture-frozen` guards it.

## Regenerate and check

```sh
python3 generate.py                             # write this directory (stale generated files are removed)
python3 generate.py --check                     # regenerate in memory, compare every byte, name each difference; exit 1 on any
python3 generate.py --against-contract C.yaml   # compare the case list with fixture.cases of C.yaml; exit 1 on a missing or extra case
python3 generate.py --out DIR                   # write the generated tree elsewhere (determinism tests)
```

`--check` needs neither the contract, the network nor the current directory, and writes nothing (no
`__pycache__`, which it also skips when it looks for extra files). It compares `inputs/` and `expected/`
(except the vector file below) and `manifest.json` byte for byte, and names a changed `generate.py`,
`README.md`, `LICENSES/Apache-2.0.txt` or vector file because it no longer matches the committed
`manifest.json`. It refuses symbolic links, to files and to directories: a checkout holding a link is not
this fixture. `--out` writes every inventoried file, the hand-written ones included. The generator needs
Python 3.9 or later and the standard library only.

Rows follow the Host: FrameKind numbers, a capability token that is NULL or a 32-byte BLOB, ULID-shaped frame
ids, JSON bodies; a scrub writes the Host's full-body tombstone and the marker row of
`transparency_log.rs:1338-1355, 2087-2141, 2802-2820`; only the contract's check vector keeps its own 17-byte
body. Unusual storage classes (REAL, non-UTF-8 TEXT, TEXT payload, BLOB in a TEXT column) appear in their named
cases and in the everything-at-once case `pass_with_scrub_and_rotation_exit_0`. Each bundle has one time line:
the head is signed a minute after the latest row or expiry it covers, and `created_at` is a second later.
The first manifest projection vector is a synthetic oracle: its file digests are hashes of labels.

## Layout and how to run a case

```
manifest.json                       schema maos.golden-fixture.v1; every file except itself (path, sha256, bytes); the case list
generate.py  README.md              hand-written, hashed in manifest.json
inputs/trust/<name>.json            maos.verifier-trust.v1 files (shared by cases of the same trust)
inputs/cases/<case>/bundle/         a bundle directory; or bundle.tar / bundle.tar.gz for the container cases
inputs/cases/<case>/*.note          a saved head the auditor hands over with --consistent-with
inputs/vectors/*.json               vector sets (nodes_sha256, gaps_sha256, manifest projection, RFC 6962)
inputs/crypto/ed25519-vectors.json  the shared Ed25519 vector file (authored elsewhere, kept byte for byte)
expected/<case>.json                exit, classes, counts, payload_states, resumed
```

All paths in `manifest.json` are relative to this directory. A case is one verifier run with one expected
file (`fixture.one_run_per_case`): `python3 verify.py <args> --json <inputs[0]>`, with `args` from the
manifest, which are binding (`fixture.args`: `--trust <file>` first, then `--consistent-with` or a limit
flag). It passes when the five keys of the verifier's `--json` output equal `expected/<case>.json`. The
`what` of every case names the passing case it derives from and the change. A negative case differs from its
passing bundle in that one stated property; digests, roots, notes, receipts and the signed index are made valid
again unless the case says it leaves them untouched (`fixture.one_change`). Where the property is one keyless
operation that touches two files, `what` says so: `scrub_unreceipted_no_key` removes the scrub receipt and adds
the unsigned hint, `empty_log` removes every row, `unexplained_missing_segment` removes the range record, its
receipt and its manifest together. `deep_nesting` changes only the depth flag; the trust file is the first JSON
file over it.

### `history`

Every case in `manifest.json` has `history`. `host` means a Host could have produced the bundle with all its
markers and heads (the trust file and the flags are the auditor's side and do not count). `verifier_only` means
it could not, and the last sentence of `what` gives the reason (a tampered file, a fixed vector row, two head
keys, consistency.json without earlier.note, no marker row after a scrub, a bounded receipt key, raw-SQLite
storage classes). Story 36.2 may use only `host` cases as producer oracles. The segment manifests' file, content
and frame-id digests are synthetic in every case (hashes of labels, not of segment files); the manifest
projection and signature are what the cases test.

### Verdict keys

Classes are sorted in ascending byte order. `counts` and `payload_states` are null when the run ended at
stage a or b of `verifier.procedure` or when the root was not reproduced (`verifier.json_verdict.counts`).

### Vector sets

Six cases are vector sets, not verifier runs (`fixture.vector_sets`): `nodes_digest_vectors`,
`gaps_digest_vectors_incl_empty`, `manifest_projection_vectors`, `rfc6962_vectors`, `rfc8032_vectors`,
`cctv_edge_vectors`. Their inputs are vector files that carry their own expected values, and their expected
file is the sentinel of `verifier.json_verdict.vector_set_sentinel`. `rfc8032_vectors` is the five vectors of
the Ed25519 file whose id starts with `rfc8032/`; `cctv_edge_vectors` is every other vector of that file.

## Rules and readings

The fixture states no reading of its own. The rules that decide each verdict are in the contract:
`verifier.procedure` (one order of checks, stages a to c), `verifier.json_verdict`, `verifier.class_exit`,
`evidence_bundle.accounting` (structure, id rules, gaps, ranges, root gate), `verifier_trust_file`
(refusals, origin equality, head policy, key bounds), `receipts` (authentication, unused receipts, backfill
rules), `signature_list.segment_manifest` (projection, verification, failure class),
`verifier.hostile_input` (tar form, limit flags), and `fixture` (case list, polarity, the 24 readings
`readings_ruled_v1_4_1` with their keys).

## Groups and counts

| group | cases | notes |
| --- | ---: | --- |
| pass | 8 | exit 0 with scrub and expiry; exit 3 after backfill without gaps; exit 3 with a pre-tree gap; plain bundle as tar and as tar.gz; JSON white space and escapes; a second expiry receipt for one range |
| signature_and_policy | 34 | head signature, key use and policy; refused trust files; note grammar; manifest signatures and projection vectors |
| tree | 26 | leaf and commitment bytes, storage classes, retired keys, root, gaps and size, the vector row as salt and pc record |
| accounting | 25 | backfill receipts, gaps, id continuity, expired ranges, digest vectors, empty and unexplained logs |
| scrub | 22 | receipt chains and joins, record shapes, replaced rows, saved heads |
| consistency | 11 | supplied earlier heads, expired blocks, other origin, equal size |
| resume | 7 | resume receipts, exit 3, abandoned heads |
| index | 16 | the signed index and its inventory, trust file shape, receipt thresholds |
| hostile | 26 | strict JSON, encodings, tar and gzip, limits, truncation |
| tail | 2 | rows past the head |
| crypto | 3 | RFC 8032, CCTV and speccheck edge vectors, RFC 6962 |
| **total** | **180** | |

Six of the 180 cases are vector sets; the other 174 are bundle runs. Total size: about 1.8 MB in 1086
files (`generate.py` about 183 KB, `ed25519-vectors.json` 59 KB; `du` shows more because of block rounding).
`oversize_total` and `line_too_long` are small generated files run with lowered limits, never 128 GiB or
16 MiB files.

## Crypto vectors: sources and licences

`inputs/crypto/ed25519-vectors.json` (schema `maos-ed25519-vectors/v1`, 99 vectors, written by another author)
is the one vector file the Python verifier and the Rust dalek test both run (E36-REQ-116). It is the case
input of `rfc8032_vectors` and `cctv_edge_vectors`. Its sources:

- **RFC 8032 section 7.1** (https://www.rfc-editor.org/rfc/rfc8032.txt, January 2017). IETF Trust Legal
  Provisions; code components under Revised BSD; the test vectors are public protocol data.
- **C2SP CCTV ed25519 vectors**, revision `b88c4b206254ac543df240097e0f1fcc6a664821`
  (https://github.com/C2SP/CCTV/blob/b88c4b206254ac543df240097e0f1fcc6a664821/ed25519/ed25519vectors.json).
  BSD-3-Clause. The notice the licence requires us to keep:

  > Copyright 2019 Google LLC
  > Copyright 2022 Filippo Valsorda
  >
  > Redistribution and use in source and binary forms, with or without modification, are permitted provided
  > that the following conditions are met:
  >
  > * Redistributions of source code must retain the above copyright notice, this list of conditions and the
  >   following disclaimer.
  > * Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the
  >   following disclaimer in the documentation and/or other materials provided with the distribution.
  > * Neither the name of Google LLC nor the names of its contributors may be used to endorse or promote
  >   products derived from this software without specific prior written permission.
  >
  > THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED
  > WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
  > PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE FOR ANY
  > DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
  > PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
  > HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
  > NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
  > POSSIBILITY OF SUCH DAMAGE.

  The vector file keeps the first vector for every distinct combination of upstream flag set, verdict and
  rejecting rule (914 upstream); `msg` is stored as hex of its UTF-8 bytes.
- **Taming the many EdDSAs** (ed25519-speccheck), revision `65519336fda78a3d016e947df6d82848aca0c9da`
  (https://github.com/novifinancial/ed25519-speccheck/blob/65519336fda78a3d016e947df6d82848aca0c9da/cases.json).
  Apache-2.0; a copy of the licence text is `LICENSES/Apache-2.0.txt` in this directory; the repository has no `NOTICE` file. All 12
  cases of `cases.json`, in file order.
- **Derived** vectors (bit flips of message, R and s; `s + L`; `s = L`; length changes) are computed from
  RFC 8032 TEST 2 in this repository; each vector's `reason` states the derivation.

The vectors in `inputs/vectors/rfc6962.json` are generated here: the eight well-known Certificate
Transparency test leaves (empty string, 00, 10, 2021, 3031, 40414243, 5051525354555657, 60..6f) hashed with
RFC 6962 rules; the roots agree with the published CT test roots. No third-party text is copied.
