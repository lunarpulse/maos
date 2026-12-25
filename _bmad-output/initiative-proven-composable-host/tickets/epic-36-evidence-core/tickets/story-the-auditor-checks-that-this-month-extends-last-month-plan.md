---
title: 'pch/36.4 The auditor checks that this month extends last month'
type: feature
ticket: 4
created: '2026-12-25'
status: built
route: full
risk: medium
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
---

## Intent

**Traces:** E36-REQ-19, -29, -30, -105; INV-4, INV-5, INV-6; C-4, C-5, AD-28, AD-34; ruling r8.
Story: [story-the-auditor-checks-that-this-month-extends-last-month.md](story-the-auditor-checks-that-this-month-extends-last-month.md).

**Approach:** `export-evidence --since <note>` reads the auditor's note, checks origin (before signature) and signature with the Host's head verifier, asks the store (`since::answer_for`) for a proof to the head the bundle ships, checks the proof with `verify_consistency` against the Host's own roots, and ships `earlier.note` and (smaller sizes only) `consistency.json` as informational inventory members. The verifier is not touched.

## Code Map

- `crates/maos-tlog/src/since.rs`: `answer_for(conn, earlier, head, leaves)`; `answer` calls it with the advertised head; the proof reads `ExpiredNodes::load` (tiles stored at expiry), not `StoreNodes`.
- `crates/maos-tlog/src/bundle.rs`: `consistency_json`.
- `crates/maos-iac/src/adapter/transparency_log/{export.rs,export_since.rs(new),checkpoint.rs,transparency_log.rs}`: `ExportRequest.since`, `ExportError::SinceUnavailable` (`evidence_since_unavailable`, reasons `abandoned`, `unknown_or_pruned`, `origin_mismatch`, `note_refused`), the members, the index's witness list.
- `crates/maos-cli/src/{cli,evidence,subcommands}.rs`, `crates/maos-control/src/lib.rs`, `crates/maos-bin/src/{operator_door,evidence_cycle}.rs`: `--since` through the door.
- `RELEASE-HOLDS.md` row 36-3.b (extension is not freshness; E37 owns a truncated tail), `docs/maos.dev/run-maos.md`, `docs/controls/failure-modes.toml` (tests under `checkpoint_coverage`).
- `crates/maos-journey-test/tests/evidence_core_36.rs` step 5b; `packaging/evidence-real-run.py` and `discipline.yml` pass `consistent-with.note` to the clean room.
- Tests: `maos-cli/tests/evidence_since_36_4.rs`, `maos-iac/.../expiry_tests/since.rs`, `maos-tlog/src/tests/evidence.rs` (appended).

## Decisions

- Reasons follow ruling r8 (`unknown_or_pruned`), not the story's separate `pruned` and `unknown`: the store keeps no record of pruned sizes.
- A note whose root differs from the root the Host holds for that size is `unknown_or_pruned`; one whose size has an abandoned row under another root is `abandoned`.
- Equal sizes ship `earlier.note` only; the verifier compares the roots.

## Commands (not run)

`cargo test -p maos-cli --test evidence_since_36_4`; `cargo test -p maos-iac --lib expiry_tests::since export_tests`; `cargo test -p maos-tlog --lib tests::evidence`; `cargo test -p maos-control --test operator_authz_24_1`; `cargo test -p maos-journey-test --test evidence_core_36` (prebuilt `maos`, `maosctl`); `python3 -m unittest packaging/test_evidence_real_run_36_3.py`.

## Planted reds

1. Tiles ignored: `answer_for` builds with `StoreNodes`: the expiry test and the e2e tiles test fail.
2. Abandoned ignored: drop the abandoned lookups in `answer_for`: the rewound-history test (second half).
3. Self-check skipped: remove the `verify_consistency` call in `since_members`: the wrong-node test gets a bundle instead of `evidence_store_diverged`.
4. Proof file for equal sizes: return `Some(consistency_json(..))` for equal sizes: the equal-size test.
5. Origin unchecked: remove the `origin_line` guard: the foreign-origin case answers another reason.
6. Delete the sentence in 36-3.b: the claim-row text test.
7. Rewrite a leaf in the store before the proof (REQ-29's red): the export refuses (`evidence_store_diverged`) before the verifier can print `INCONSISTENT`; the verifier's own `INCONSISTENT` is covered by the rewritten-note cases (equal-size test, journey `extended-rewritten`).

## Review round (2026-12-25)

- Finding 4: the three texts that said an auditor holding an abandoned head sees `inconsistent_head` (resume output, `cli.rs`, `run-maos.md`, row 36-3.g) now say no proof is issued, `--since` answers `evidence_since_unavailable` (`abandoned`), the verifier cannot decide (`evidence_required_missing`), and the resume receipt names the head. The 36-3.g text is pinned in the claim-row test.
- Finding 5: `answer_for(conn, size, earlier_root, head, leaves)`: `abandoned` only when the abandoned table holds that size under that root; a stored head of that size with another root than the auditor's is `unknown_or_pruned`; the `other_root` query is gone.
- Finding 8: `--since` is read by `read_earlier_note` (absolute, `open_regular_file`: no link, no FIFO, 64 MiB cap), and `earlier.note` ships the Host's stored copy. `open_regular_file` was added to `maos-tlog/src/partials.rs` with the name and signature of the one in the 36.3 tree.
- Finding 11: the clean-room loop requires a case with `consistent-with.note` and an expected `consistency`; the floor is 4 cases.
- E36-REQ-30 on a rewritten log: a covered row's leaf changed in the bundle, the head signed again under the same origin and key, the saved head older: the verifier ends `inconsistent_head`.
- Planted reds F4 (text), F5 (root ignored), F8 (links followed): all caught.
