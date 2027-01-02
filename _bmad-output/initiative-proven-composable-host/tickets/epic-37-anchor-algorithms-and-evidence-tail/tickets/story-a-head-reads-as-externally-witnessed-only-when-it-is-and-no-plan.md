---
title: 'A head reads as externally witnessed only when it is, and no writer moves the witness state backwards'
type: bugfix
ticket: '12'
created: '2026-12-31'
status: built
baseline_revision: '49cba49c006b0a314a6199b15984268f96b64bd5'
route: full
route_source: auto
risk: high
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml
  - _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/epic-37-anchor-algorithms-and-evidence-tail-retrospective.md
  - docs/testing/proof-contract.md
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** E37-REQ-04, E37-REQ-05, E37-REQ-06, OKR-2, INV-4, INV-5, INV-6

**Problem:** Retrospective findings F1 and F3 to F11: the witness pointer can move backwards, a refused or repeated import writes, and "externally witnessed" can rest on an unposted head or an unverified line.

**Approach:** The online worker, the offline import and `resume` share one verified, monotonic attach path, and every witnessed statement rests on a verified line under a configured key.

## Boundaries & Constraints

**Always:** INV-4 offline verification (no socket in the offline path). INV-5 fail closed. INV-6 no witnessed claim without a witness. The pointer and resume checks run inside the write transaction that acts on them.

**Never:** No change to the `evidence-anchor-v1` or `evidence-core-v1` fixtures, verifier verdicts or the append path. No per-witness resolver, retry budget, claim width, response read cap or export backoff (37.13: F2, F12 to F15). No inclusion-proof eligibility, `verify.py` or v2 readers (37.14). No schema change.

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| E37-REQ-04j, 04k | Smaller cosignature | Stored size 8, then size 5, from each writer and both at once | Note and pointer unchanged at 8 | No error from the worker; import says `witness_import_stale` |
| E37-REQ-04l, 06i, 06j, 06o | Doubled or older line | Import a line twice; import an older line for the pointer head | One line per key; `lines_added` counts stored lines (0 for older); time does not move | Import succeeds |
| E37-REQ-04m | Import between guard and rewind | Higher witnessed head lands while `resume` signs | `resume` refuses without `--abandon-witnessed` | `checkpoint_resume_would_abandon_witnessed` |
| E37-REQ-05o, 05p | New head while a POST is out | Head forced mid-request | Result carries the posted size and root; the export head is posted within the export wait | Past the wait: `no answer` |
| E37-REQ-05x | No answer covers the export head | Silent witness, or only an earlier head answered | Export does not report `cosigned` | `no answer` or the witness code |
| E37-REQ-05q | Unverified line under a witness name | `resume` from such a note | Status, export summary and inclusion proof do not count it | n/a |
| E37-REQ-05r | Last witness removed | Status, then export | `none_configured`; no current witness listed | n/a |
| E37-REQ-06k | Refused imports | Older checkpoint, lost checkpoint, wrong request root | Database byte-identical | Existing `witness_import_*` code |
| E37-REQ-06l | Wrong request root | Request root differs from the stored root of that size | Import refused | `witness_import_unknown_size` |
| E37-REQ-06m | Self witness, offline | Witness keyed with the Host key, or named like the origin | `export-request` and `import` refuse it | Exit 2 |

</frozen-after-approval>

## Code Map

- `crates/maos-tlog/src/exchange.rs` -- `store` and `attach`: online writer. `attempt`/`Attempt`: add the posted head. Per-key "newest line" dedup lives in `store`; it moves into the shared path.
- `crates/maos-tlog/src/offline.rs` -- `import`: stale check is outside the transaction, `register` commits even when `attach` fails, `added` is computed from text, request root is dropped.
- `crates/maos-tlog/src/witness_state.rs` -- `record_cosigned` is the only pointer writer, with no order check. `witnessed_above` stays row-based (removal of a witness keeps resume and prune protection).
- `crates/maos-tlog/src/resume.rs` -- `witnessed_above` runs before signing and before the transaction. Keep the `maos-control: witnessed_tail` marker with the moved check.
- `crates/maos-iac/src/adapter/transparency_log/witness.rs` -- `has_line` (name only), `witness_status`, `Done.head` (advertised after the attempt), `run_witness_loop` reuse rule.
- `.../transparency_log/export.rs` -- `cover` asks once; `witnessed_earlier` and `ExportedWitness` use `has_line` and all rows.
- `.../transparency_log/export/inclusion.rs` -- chooses the witnessed head with `has_line`.
- `crates/maos-cli/src/witness_cli.rs` -- `configured()` loads variable or Host file; CLI status adds `never` rows.
- `crates/maos-cli/src/{evidence.rs,audit_status.rs}` -- offline export, inclusion proof and status readers.
- `crates/maos-bin/src/witness_host.rs` -- `refuse_self`, `start`: Host configuration.

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-tlog/src/exchange.rs`, `witness_state.rs` -- one `store_cosigned` used by both writers: pointer check, attach, register, pointer write, all in one transaction, nothing written on refusal; keep the newest verified line per key; an unverified stored line never displaces a verified one; time = newest verified line on the head -- F3 to F6
- [x] `crates/maos-tlog/src/offline.rs` -- use it; match the request root; return the stored lines -- F4 to F6, F11
- [x] `crates/maos-tlog/src/resume.rs` -- guard inside the rewind transaction -- F7
- [x] `crates/maos-tlog/src/exchange.rs` -- move `refuse_self` here; `Attempt` records the posted head -- F1, F9
- [x] `crates/maos-iac/src/adapter/transparency_log/{witness,export}.rs`, `export/inclusion.rs` -- adapter holds the configured witnesses and verifier; one verified-line predicate replaces `has_line`; omit unconfigured witnesses; label answers by posted head; re-ask within the export wait -- F1, F8, F10
- [x] `crates/maos-bin/src/witness_host.rs`, `crates/maos-cli/src/{witness_cli,evidence,audit_status}.rs` -- set the configuration at Host start and in offline commands; refuse a self witness -- F9, F10
- [x] `crates/maos-tlog/src/tests/witness.rs`, `crates/maos-cli/tests/witness_offline_37_5.rs`, `inclusion_proof_37_8.rs`, `crates/maos-bin/tests/witness_host_37_4.rs` -- one test per matrix row
- [x] `RELEASE-HOLDS.md` -- narrow row 37.m by these findings

**Acceptance Criteria:**
- E37-REQ-04, 05, 06: WHEN a matrix row's test runs on `f05dda9a` where the retrospective marks the finding reproduced, the test shall fail, and after the change it shall pass.
- INV-4, INV-10: WHEN the frozen scenarios and both evidence fixtures run, their expected verdicts shall be unchanged.

## Implementation Notes

**Proof of the matrix (proof-contract, Plants).** The new tests use APIs that do not exist on `f05dda9a` (`set_witnesses`, `store_cosigned`, `Attempt.posted`), so they cannot compile there. Each finding was proven by a plant in the real tree instead: the fix undone in place, the named tests run, red seen, the file restored from a copy made before the run (the work is uncommitted, so `git checkout -- <file>` would lose it): `cp /tmp/plants/orig/<path> <path>`; after the last plant `md5sum -c /tmp/plants/before.md5` reported no difference. 12 plants, one cargo session at a time, wall-clock of the incremental build plus test run in brackets.

| Plant (file) | Finding and rows | Red test | First red excerpt |
|---|---|---|---|
| P1 no stale check in `store_cosigned`, no guard in `record_cosigned` [8 s] | F3; 04j, 04k, both writers at once | `a_smaller_cosignature_moves_neither_note_nor_pointer`, `the_worker_and_the_import_attaching_at_once_leave_the_larger_head` | `witness.rs:540 assertion left == right failed` |
| P2 `old >= time` arm off in `plan_attach` [11 s] | F4; 04l, 06j, 06o | `a_line_imported_twice_is_stored_once_and_an_older_one_not_at_all` | `witness.rs:558 assertion left == right failed` |
| P3 other lines of a key kept beside the winner [11 s] | F5, F8; 04l, 06i | that test and `a_line_that_does_not_verify_never_displaces_one_that_does` | `witness.rs:602 ... the forgery is gone` |
| P4 register before the attach is known possible [11 s] | F6; 06k | `a_head_the_store_does_not_hold_writes_nothing` | `witness.rs:862 ... no witness row, no note, no pointer` |
| P5 request root dropped in `import` [9 s] | F11; 06k, 06l | `a_refused_import_leaves_the_database_as_it_was` | `witness.rs:639 assertion failed: matches!(import(..Request(&tampered)), Err(UnknownSize(2100)))` |
| P6 `resume` checks before it signs, outside its transaction [9 s] | F7; 04m | `an_import_that_lands_while_resume_signs_is_not_abandoned` | `witness.rs:701 assertion failed: matches!(refused, Err(WouldAbandonWitnessed ..))` |
| P7b worker reuses the last attempt by "a head exists"; export trusts an answer whatever head it posted; no re-ask [39 s] | F1; 05o, 05p, 05x (earlier head only) | `an_export_reports_cosigned_only_for_the_head_that_was_posted`, `a_head_that_moves_after_the_refresh_...` | `witness_host_37_4.rs:649 left: (false, Some("cosigned")) right: (true, Some("cosigned"))` |
| P8 no re-ask (`reask_for` loop off) [42 s] | F1; 05o, 05p | `a_head_that_moves_after_the_refresh_is_posted_again_within_the_export_wait` | `witness_host_37_4.rs:649 assertion left == right failed` |
| P9 a signer name counts as a witness line [49 s] | F8; 05q | `a_line_nobody_verified_is_not_a_witness_and_a_removed_witness_is_not_current` | `witness_host_37_4.rs:571 assertion left == right failed` |
| P10 no filter to configured witnesses in the export summary [42 s] | F10; 05r | same test | `witness_host_37_4.rs:602 assertion failed: outcome.witnesses.is_empty()` |
| P11 `refuse_self` not called by the offline commands [12 s] | F9; 06m | `a_witness_named_like_the_origin_is_refused_by_every_verb`, `a_witness_keyed_with_the_host_key_is_refused_by_export_request_and_import` | `witness_offline_37_5.rs:238 assertion left == right failed: ["export-request", ...]` |
| P12 head note not read again after the re-ask [38 s] | found while writing the 05o/05p test: the bundle would ship the head without the line the re-ask attached | `a_head_that_moves_after_the_refresh_...` | `witness_host_37_4.rs:649 left: (false, Some("cosigned"))` |

**Not proven red by a plant:**
- P7 alone (only the worker's reuse rule undone) stayed green: the export's re-ask masks it, so the reuse rule is not separately falsified; F1 is proven through P7b and P8.
- 05x "silent witness": a silent witness was already reported `no answer` on `f05dda9a` (`a_witness_that_never_answers_...`); only the "earlier head answered" half is proven (P7b).
- 06k "lost checkpoint": refused by the reader-side check before and after the change; only the older-checkpoint and wrong-root halves are proven (P1 on the stale path, P5).
- 04k "no error from the worker" is asserted (`store` returns `Ok`), not separately planted.
- The acceptance wording "test fails on `f05dda9a`" was not run literally, for the compile reason above.

**Found on the way:** after a re-ask the export read the head note before the line was attached, so the bundle and `on_head` missed it; fixed in `cover` and covered by P12.

## Plan Change Log

## Review Triage Log

Quick lens, 2027-01-01 run, one row per finding (verdict; route; evidence).

| # | Finding | Verdict | Route | Evidence |
|---|---|---|---|---|
| 1 | Offline self-witness check passed when the audit seed or signer state could not be read | medium | patch | `configure` defaulted to no Host keys; now also reads the signer state's key records and refuses a torn state |
| 2 | Opening the log migrates it before an import is refused | low | rejected | every `maosctl` verb opens the log this way; the refused import itself writes nothing |
| 3 | A replayed import reset the worker's rate limit and pin | medium | patch | `record_cosigned` ran for an import that added nothing; now such an import writes nothing |
| 4 | A stale worker answer leaves `sent_size` set | low | rejected | needs a worker and an import to race; the next post replaces the pin |
| 5 | The export re-read the newest head and fell back to the note from before the attach | medium | patch | re-read by size and root |
| 6 | Every re-ask could post a newer head than the selected one | medium | patch | the export now takes the newer covering head a witness answered for; no test, no deterministic seam (see below) |
| 7 | A line restored by `resume` without a witness row showed `on_newest_head: false` and was missing from the export summary | medium | patch | both now come from the configured witnesses and verified lines |
| 8 | A witness on a never-activated log made status fail | medium | patch | reported `never` |
| 9 | The moving-head test could reuse the first answer | medium | patch | waits for the first attempt to finish |
| 10 | The refusal comparison skipped tables it could not read | low | patch | compares every table and fails on any error |
| 11 | Row 37.m calls F1 and F3 to F11 fixed without a red run on `f05dda9a` | low | rejected | the new tests use API that does not exist there and cannot compile; each finding is shown red by a plant in place (Implementation Notes) |

Not covered by a test: the switch to a newer covering head in `reask_for`. No hook lies between the head read of `cover` and the re-ask; covering it needs a test-only seam.

## Design Notes

- "Configured" offline means `MAOS_AUDIT_WITNESSES`, or the Host file where the command already takes `--config`. `export-evidence` and `inclusion-proof` offline read the variable only: unset, they report `not externally witnessed`. This is the fail-closed reading of 05q and 05r.
- A misconfigured or self witness makes offline read commands warn and count nothing; witness verbs exit 2.
- Labels are verified at read time, not stored as flags (contract `artifact`).
- Operator, 2026-12-31: plan approved; 37.12 no longer holds the v1.2.0 tag, implement after it. Re-check `RELEASE-HOLDS.md` row 37.m on current `main` first.
- High risk: the ticket requires one independent code review in a fresh context, recorded here.
- Shared host, one cargo session at a time: before each cargo command check `ps` for a running `cargo` of another session and wait until none is left. `crates/maos-tlog`, the adapter and CLI files of the Code Map were not changed on `main` between `f05dda9a` and `49cba49c`.

## Verification

**Commands:**
- `env -u CI -u GITHUB_ACTIONS cargo nextest run -p maos-tlog -p maos-audit` -- expected: pass, frozen scenarios unchanged
- `env -u CI -u GITHUB_ACTIONS cargo nextest run -p maos-cli --test witness_offline_37_5 --test inclusion_proof_37_8` and `-p maos-bin --test witness_host_37_4` -- expected: pass
- `cargo run -p xtask -- prepush` -- expected: exit 0
