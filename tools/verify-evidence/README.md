# verify-evidence: check a MAOS evidence bundle without MAOS

This page is for an auditor who has a MAOS evidence bundle and does **not** have MAOS installed.
You need Python 3.9 or later and the one file `verify.py`. It uses the Python standard library only,
reads no network, no clock and no file except the three inputs you name, and writes nothing unless you pass
`--rows FILE` (see "Per-row verdicts").

## What you need

1. **The bundle**: a directory, a `.tar` or a `.tar.gz` produced by `maosctl audit export-evidence`.
2. **The trust file** (`maos.verifier-trust.v1`): the list of signing keys *you* decide to trust, the
   signature algorithms you accept, and how many distinct signatures a head needs.
3. `verify.py` itself.

### Getting the trust file

The trust file must reach you by a route that is **not** the bundle. The Host's operator creates it with
`maosctl audit trust-file` (it writes `Ed25519` and one required signature when the Host has no other
policy). Check its key ids against a second source you trust (a signed release note, a call to the operator).
`verify.py` refuses a trust file, and a `--consistent-with` note, that lies inside the bundle directory (`trust_inside_bundle`). It never
takes a key, an algorithm or a threshold from the bundle, and it has no default for any of them.

The file is one JSON object with exactly these keys: `schema` (`maos.verifier-trust.v1`), `origin`
(`maos/tlog/v1/<32 hex>`), `keys`, `accept_algorithms` (a list, `["Ed25519"]`) and `required_signatures`.
Each entry of `keys` has `vkey` (`<name>+<8 hex id>+<base64 of 0x01 and the 32-byte public key>`), `use` (a
non-empty list of `checkpoint`, `receipt`, `manifest`) and optionally `valid_through_size` (a leaf count) and
`retired` (true/false). Any other field, an empty `use`, a repeated key, a small-order or non-canonical key,
or a key id that does not match its key makes the file unreadable and the run stops with exit 2. One empty value
is allowed: `accept_algorithms` may be `[]`. The file then loads and every signature fails with `policy_algorithm`
(exit 1), not `input_unreadable`.

## One worked command

```sh
python3 verify.py --trust trust.json bundle.tar.gz
echo "exit status: $?"
```

Add `--json` for the machine-readable verdict. Add `--consistent-with earlier.note` when you hold a signed
head from an earlier visit and want to check that this bundle's log extends it.

The first lines of the text report show the limits in force, the trust file and the keys it pins. A
passing run then prints, among others:

```
result: PASS (exit 0)
head: tree size 8 (leaf count); signing time as claimed by the Host: ...
signed by the Host's own key: <key id> (Ed25519)
origin and log id are Host-chosen: maos/tlog/v1/...
witness: not externally witnessed
freshness is not established: nothing here shows this is the Host's latest head
rows below index 0 held as at backfill (...)
consistency with an auditor-held head was not checked (no --consistent-with)
totals: verified 8, scrubbed 0, failed 0; unverified tail rows beyond the head: 0
share of head size: 8/8 = 100.0000%
share of the accounted denominator: 8/8 = 100.0000%
```

## Per-row verdicts

When the head is authenticated and the root is reproduced (exit 0, 3, or 1 with counts) the default report,
text and JSON, accounts for every row record below the head's size:

* verified rows are folded into runs of consecutive leaf indexes with the same payload state; a run prints its
  first and last leaf index, its first and last insertion id and the state;
* every other row (scrubbed, failed) is printed on its own with leaf index, id, verdict, payload state or class;
* rows beyond the head's size are given as a count (`tail`), never judged;
* every gap and range record is listed in leaf order with its ids, whether it was accepted, its class, and, for
  an accepted range, the `keep_days` and `now_ns` of its signed expiry receipt.

None of this appears on exit 2, or when the head or the root was not proven. `--rows FILE` writes one JSON line per
row record (`index`, `id`, `verdict`, `payload_state`, `class`; verdict `tail` at or above the head size) to a
temporary file beside FILE and renames it to FILE only when the root gate passed; on every other outcome no FILE
is left. The JSON verdict (`--json`) also carries `origin`, `head_signed_at_ns`, `head_keys`, `witness`,
`freshness`, `backfill_boundary`, `consistency` (`not_checked`, `consistent`, `inconsistent`, `refused`,
`undecided`), `shares`, `rows`, `excluded`, `limits` and `message`. Names taken from a bundle are quoted in the text
report, so a hostile member name cannot add a line or a terminal control.

## Backup order of the Host (for the operator)

The Host's signer state (`tlog-signer.state`) and its database must be backed up in one order: **signer state first,
then the database.** A database restored alone breaks continuity at the next start (`checkpoint_continuity_broken`).
A database restored together with the signer state of the same moment is a silent fork under the same origin: nothing
in the Host sees it, and only an auditor who holds a later head (`--consistent-with`) does. The signer state protects
the log only when the database writer and the signer-file owner are two different operating-system principals.

## What a pass proves, and what it does not

A pass (exit 0 or 3) proves, offline:

* the head (tree size, root) carries enough valid signatures from keys **you** pinned, under your policy;
* every file in the bundle is the file the signed index lists (byte for byte);
* the shipped rows, gaps and expired ranges rebuild exactly that root, so each verified row is the row
  that was signed into the head, and every position up to the head's size is accounted for: a verified row,
  a scrubbed row backed by a signed scrub receipt, a gap listed in the signed backfill receipt, or a range of
  expired rows backed by a signed expiry receipt and a signed segment manifest;
* an earlier head you hold (with `--consistent-with`) is a prefix of this log.

A pass does **not** prove:

* **Freshness.** The head is signed by the Host's own key. Nothing shows it is the newest head, that no later
  head exists, or that the Host did not show a different log to someone else. Only a head you saved earlier
  (`--consistent-with`) or an external witness (not yet part of this version) narrows that. Every report
  says so: `freshness is not established`.
* **The Host's honesty.** The origin and the log id are chosen by the Host. A Host that holds its own signing key
  can sign any log; it cannot change a log you already hold a head of without `inconsistent_head`.
* **Authorisation.** A receipt says the Host performed a scrub or an expiry, not that it was allowed to.
* **Anything below the backfill boundary.** Rows below index N were first attested when the tree was
  built over an existing database (`held_at_backfill`). They are not provable here. That is why a clean run
  over such a log exits 3, not 0.
* **Witnessing.** `not externally witnessed` is printed for every head: no verified witness signature exists
  in this version.
* **Anything about the verifier's own machine.** If `verify.py` or the trust file was swapped, nothing holds.

## Exit status

| exit | meaning |
| ---: | --- |
| 0 | full coverage: every position accounted, no failure, and the log was never built over a backfill |
| 1 | a verification class failed (see the class names below) |
| 2 | the run could not read an input, a limit was exceeded, or an internal error occurred; no verdict |
| 3 | everything passes, but part of the history rests on the backfill attestation or continuity was resumed |

A pass is never reported when anything went wrong: every unexpected exception ends in exit 2 with class
`internal_error`.

## Verdict vocabulary

Row verdicts: `verified`, `scrubbed` (the payload was erased and a signed receipt names the commitment), `failed`.
Positions that are not rows: `expired` (inside a receipted range), `gap` (explained by the backfill receipt),
`unaccounted`. Rows beyond the head's size are `tail`: counted apart, never judged, outside the verified share.

Payload states of verified or scrubbed rows: `original`, `held_at_backfill`, `replaced` (leafed after a scrub, as the
scrub left it), `erased`.

Failure classes (the `classes` list of the JSON verdict, sorted):

| class | exit | meaning |
| --- | ---: | --- |
| `signature` | 1 | a signature, or the bytes a signed index vouches for, do not verify |
| `key_unknown` | 1 | no signature line or key id matches a key you pinned for that use |
| `key_retired` | 1 | the key is retired or the position lies at or beyond its `valid_through_size` |
| `policy_algorithm` | 1 | the signing key's algorithm is not in `accept_algorithms` |
| `policy_threshold` | 1 | fewer distinct valid keys than `required_signatures` |
| `policy_downgrade` | 1 | the head, a note you supply, the bundled earlier note or a v1 segment manifest lacks a signature of an algorithm in `required_algorithms` |
| `origin_mismatch` | 1 | index, note or receipt names another origin or log id than your trust file |
| `root_mismatch` | 1 | the shipped leaves do not rebuild the signed root |
| `row_mismatch` | 1 | a row does not match its leaf, or its replacement body does not match its receipt |
| `scrub_unrecorded` | 1 | an erased row has no valid signed scrub receipt naming it |
| `scrub_unreceipted` | 1 | the Host reports a scrub done without a key, so no receipt exists |
| `chain_link` | 1 | the scrub receipts of a row do not form an unbroken series |
| `expiry_unreceipted` | 1 | an expired range has no valid signed expiry receipt |
| `expiry_unrecorded` | 1 | an expired range lacks its signed segment manifest or the manifest disagrees |
| `gap_unexplained` | 1 | row ids are missing and nothing signed explains them |
| `position_unaccounted` | 1 | a position up to the head size is not a row, gap or range |
| `empty_head` | 1 | the head's tree size is 0 |
| `no_verified_rows` | 1 | the head is not empty but no row verified or scrubbed |
| `inconsistent_head` | 1 | the head you hold is not a prefix of this log |
| `format` | 1 | a well-formed but wrong record, key set, length, hex case or base64 |
| `evidence_required_missing` | 1 | a signed or required file is absent (index signature, a listed member, backfill receipt, proof) |
| `input_unreadable` | 2 | JSON, tar or gzip the strict reader refuses; an unreadable trust file |
| `input_limit` | 2 | a limit below was exceeded |
| `trust_inside_bundle` | 2 | the trust file or the `--consistent-with` note lies inside the bundle directory |
| `internal_error` | 2 | the verifier itself failed |

When the head is not authenticated (a signature, key, origin or inventory failure), or when the root could not
be rebuilt, the verdict carries **no** row verdict, count or share (`counts` is `null`): a row cannot be
trusted under a head that was not proven. The run stops at the first failing check of the gate and reports that
one class; after the head is authenticated, every failure found is listed.

## Limits (hostile input)

The defaults are shown at the start of every run and can be raised or lowered with a flag that takes one decimal
integer: `--max-tar-members` (4096), `--max-member-bytes` (64 GiB), `--max-total-bytes` (128 GiB),
`--max-line-bytes` (16 MiB), `--max-json-depth` (16), `--max-integer-digits` (20), `--max-receipts` (10,000,000) and
`--max-document-bytes` (64 MiB: the largest file or member read whole, such as the trust file, a note, `evidence.json`,
a manifest or a vector file). `rows.jsonl`, `receipts.jsonl` and `unreceipted.jsonl` are streamed.
Members are read in a stream and checked while they are read, before any allocation.
Only these file names are accepted in a bundle: `evidence.json`, `evidence.json.sig`, `checkpoint.note`,
`rows.jsonl`, `receipts.jsonl`, `unreceipted.jsonl`, `earlier.note`, `consistency.json`, `audit-bundle.v1.json`
and `manifests/<10 digits>.manifest.json`; a tar may hold regular files only. The verifier parses each 512-byte tar
header itself and refuses any entry type except a regular file (so pax, GNU long-name, sparse, link, device and
directory entries) before it reads a body. The trust file and a supplied note must be regular files; a FIFO or a
device is refused, never waited on. A gzip file must hold exactly one member. A tar or tar.gz member stops at
8 GiB - 1 (a ustar size field of exactly 11 octal digits; any other form is `input_unreadable`); a larger bundle is a
directory.

Lines of `rows.jsonl`, `receipts.jsonl` and the other JSON-lines files are read as JSON: any valid white space
(space, tab, CR before the LF) and any valid string escape (`\uXXXX`, `\/`) is accepted, because the signed digest
covers the bytes as shipped. A line not closed by LF, a blank line, a duplicate key and a float are refused
(`input_unreadable`). A number in a receipt body has at most 20 digits (`--max-integer-digits`; more is `input_limit`).

## Checking the verifier itself

`tests/run_fixture.py` is for whoever maintains the verifier, not for an auditor. It runs `verify.py` over the golden
fixture and compares every case with its expected verdict, with the per-row output, the shares and the excluded
ranges. A verifier process sees only `verify.py` and the inputs of its case:

```sh
python3 tests/run_fixture.py --fixture <fixture dir> [--out results.json] [--jobs N]
python3 tests/run_fixture.py --fixture <fixture dir> --container python:3.12-slim   # one container per case
```

`python3 -m unittest discover -s tests` builds hostile archives and files in a temporary directory (pax and GNU
headers, links, `..`, escape bytes in a name, a second gzip member, truncation, a FIFO) and checks that each ends in
`input_unreadable` or `input_limit` and never in a pass.

`verify.py --check-vectors <file>` checks one vector file (Ed25519, digests, RFC 6962 proofs, manifest projection).
The Ed25519 rules are strict: `s < L`, canonical encodings of key and signature point, no small-order key or point,
and the cofactorless equation.

## Speed and memory

Measured with `tests/bench_scale.py` (Python 3.13, one nice'd process, a plain fresh-Host log in the directory form, one
`rows.jsonl` of about 440 bytes per row and no manifests, one signature check for the head and one for the index):

| rows | `rows.jsonl` | verify time | per row | peak resident memory |
| ---: | ---: | ---: | ---: | ---: |
| 80,000 | 35 MB | 1.0 s | 12.7 us | 27 MiB |
| 1,000,000 | 447 MB | 12.3 s | 12.3 us | 28 MiB |

Leaves are folded into the tree root as rows arrive, so memory does not grow with the number of rows; only rows that
are not plain verified rows (scrubbed, failed) and excluded ranges are kept for the report. These figures are one
machine and one interpreter; they are a measurement, not a promise.
