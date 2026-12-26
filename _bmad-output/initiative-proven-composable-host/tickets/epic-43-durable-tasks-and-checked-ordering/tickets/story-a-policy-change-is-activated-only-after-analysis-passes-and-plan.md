---
title: 'pch/43.13 A policy change is activated only after analysis passes, and a rejection survives a restart'
type: feature
ticket: 13
created: '2026-12-25'
status: built
baseline_revision: '0f6d3c2d'
route: full
route_source: auto
risk: high
review: quick
review_source: pinned
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/tickets/story-a-policy-change-is-activated-only-after-analysis-passes-and.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml
  - crates/maos-bin/src/operator_wiring.rs
  - crates/maos-policy-check/src/main.rs
  - docs/controls/failure-modes.toml
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** R14 (epic); INV-5 (fail closed), INV-7; OD-5 A (operator, 2026-12-24); contract `policy` (`matrix`, `refusal`, `activation`, `persistence`, `boundary`)

**Problem:** Boot reads the configured operator policy file and activates it unanalysed. Story 43.12 built the analyser (`policy-check`, symcc over a pinned cvc5) but nothing runs it before a policy goes live, nothing remembers which policy was approved, and a rejected replacement left in the file would be live after the next restart.

**Approach:** A local offline command, `maos policy approve --policy <file> --matrix <file>`, runs the analysis and records an approved snapshot (policy text and digest, matrix text and digest, analyser version) by temp file, fsync, atomic rename and directory fsync. Boot loads the snapshot, never the configured file; a differing configured file is a candidate that is analysed at boot and only produces a typed notice. A Host with a configured file and no snapshot boots from the file as today and reports `policy_unapproved`. The Host links neither symcc nor cvc5: it spawns `policy-check`.

**Boundaries.** Always: INV-5; the analysed bytes are the activated bytes (one read, one digest, the staged copy is what the tool reads, the tool's report must name that digest); `OperatorPolicy`, `Entities::empty()` and the empty attribute allowlist unchanged. Never: a door verb, a Cedar action, a live reload; a configured file activated once a snapshot exists; linking `cedar-policy-symcc`, a cvc5 binding or `maos-policy-check` into `maos-bin`.

## I/O & Edge-Case Matrix

| ID | Scenario | Expected | Control |
|----|----------|----------|---------|
| A1 | No file, no snapshot; `approve` with a bad matrix | every door command `operator_unavailable` before and after; nothing recorded | `policy_gate.rs::an_unprovisioned_host_stays_unprovisioned_after_a_bad_approve` |
| A2 | First approval | snapshot recorded, served at the next boot; a Host already running is not changed | `the_first_approval_records_the_baseline_and_the_next_boot_serves_it` |
| A3 | Configured file, no snapshot | boots from the file, `policy_unapproved`; clears after `approve` | `the_upgrade_case_boots_from_the_file_and_reports_policy_unapproved_until_approved` |
| A4 | Edit within the matrix, approve, restart | new snapshot served | `an_approved_change_is_served_after_a_restart` |
| A5 | Forbidden permit | counterexample replayed by the real evaluator; previous snapshot kept | `a_forbidden_permit_is_refused_and_the_previous_snapshot_stays`; real solver: `gate_e2e.rs::a_forbidden_permit_has_a_replayed_counterexample_and_the_previous_snapshot_stays` |
| A6 | Each refusal class (counterexample, invalid schema, unsupported construct, timeout, unknown, unavailable solver, inconclusive, schema mismatch, missing matrix; crash, report that disagrees) | its own code and exit code; previous snapshot kept | `every_refusal_class_is_its_own_typed_result_and_keeps_the_previous_snapshot`, `unavailable_solver_keeps_previous_policy` (the row's fault test), `a_timeout_kills_the_analyser_and_keeps_the_previous_snapshot` |
| A7 | Rejected candidate left in the file; restart twice | snapshot served, `policy_rejected` each time | `a_rejected_candidate_survives_a_restart_without_activating`; real solver: `gate_e2e.rs::a_rejected_candidate_left_in_the_configured_file_is_judged_by_the_real_analysis_at_every_boot` |
| A8 | Kill between analysis and replacement | previous snapshot whole | `a_kill_between_analysis_and_replacement_leaves_the_previous_snapshot_whole` (test-only stage hook, not a manifest point) |
| A9 | Widening without a matrix edit; then the edit | first refused; second passes with a row naming matrix digests, no text | `gate_e2e.rs::a_widening_is_refused_until_the_matrix_is_edited_and_the_edit_is_audited` |
| A10 | Group-writable, world-readable, symlinked, over-cap, non-regular policy or matrix | refused before analysis | `the_files_are_checked_before_analysis` |
| A11 | File edited in place between analysis and activation; rollback to an older file; two approvals at once; policy the Host's loader refuses; unauditable approval; damaged snapshot | analysed bytes activated; rollback is only a candidate; second approval refused (`policy_approval_busy`); never recorded; not activated; boot refused with the way back named | `the_analysed_bytes_are_the_activated_bytes`, `a_candidate_that_passes_is_pending_and_a_rollback_does_not_activate`, `two_approvals_at_once_the_second_is_refused_and_changes_nothing`, `a_policy_the_hosts_loader_refuses_is_never_recorded`, `an_approval_that_cannot_be_audited_does_not_activate`, `a_damaged_snapshot_refuses_the_boot_and_approve_is_the_way_back` |
| A12 | Row | `operator_policy_analysis` `closed`, fault test named | `check-failure-modes` |

</frozen-after-approval>

## Code Map

Read at HEAD `0f6d3c2d` plus this story's tree.

- `crates/maos-bin/src/policy_gate.rs` (new) -- `Analyser` (spawns `policy-check` with an empty environment, its own process group, a Host wall-clock kill, stdout capped), `analyse`/`interpret` (only exit 0 + `safe` + the digest of the staged bytes + the empty allowlist passes), `Snapshot`, `load_snapshot`, `approve` (read once owner-only, Host loader check, lock, analyse, audit row, replace), `resolve_boot`, `read_configured` (today's reader, moved from `operator_wiring.rs`). Carries the `// maos-control: operator_policy_analysis` marker and every code literal of the row.
- `crates/maos-bin/src/policy_cmd.rs` (new) -- `maos policy approve` argument parsing and exit codes; `verbs.rs` row `policy` (network build), `main.rs` arms, `lib.rs` modules.
- `crates/maos-bin/src/operator_wiring.rs` -- `from_env` resolves the MAOS home and the analyser, calls `resolve_boot`, prints each notice to stderr, builds the admission with `from_boot`; `from_policy_file` and the one `Self::new(verifier, policy, Vec::new())` call (now in `compose`) are unchanged in effect.
- `crates/maos-policy-check/src/main.rs` -- every report line also carries `policy_sha256` (of the policy bytes the run read) and `analyser_version`.
- `crates/maos-policy-check/tests/gate_e2e.rs`, `crates/maos-bin/tests/policy_gate.rs` (stand-in analyser), `verb_table_15_3.rs` (14 verbs); `crates/maos-policy-check/Cargo.toml` dev-depends on `maos-bin` (the edge points away from the Host).
- `docs/controls/failure-modes.toml` row; `BREAKING.md` 2026-12-25 entry.

## Tasks & Acceptance

- [x] Gate module, command, boot wiring, verb row, tool report fields.
- [x] Tests per criterion (see the matrix); planted red per control, restored and `cmp`-checked.
- [x] Row `operator_policy_analysis`, BREAKING.md.
- [ ] Packaging `policy-check` and the pinned cvc5 beside `maos`: no story owns it (see the review fixes); until one does, `approve` needs `POLICY_CHECK_BIN` and `POLICY_CHECK_CVC5`.

## Implementation Notes

- **Choices (fail closed, report to the operator).** (1) Boot never activates a configured file once a snapshot exists, even a candidate that passes analysis: it reports `policy_change_pending` until `approve` records it. (2) With a snapshot and no `MAOS_OPERATOR_POLICY_FILE`, the snapshot is served (unsetting the variable no longer unprovisions the Host). (3) A damaged, unprotected or altered snapshot refuses the boot (`policy_snapshot_invalid`, exit 78) and never falls back to the configured file; `approve` is the way back and does not read the old snapshot. (4) A rejection is not stored: it is derived again at every boot from the file that is still there, against the matrix recorded in the snapshot, so a failed `approve` records nothing. (5) Boot analysis is bounded at 30 s; any analyser failure at boot is a `policy_rejected` notice with the refusal class, never a boot failure. (6) `approve` also loads the policy through the Host's own loader before analysis, so a snapshot the next boot would refuse is never recorded (the 43.12 load guard, e.g. a variadic `isInRange`).
- The audit row is an append-only JSON line file (`operator-policy/approvals.jsonl`, mode 0600, fsynced before the snapshot is replaced), not a Transparency Log row: the command opens no store and starts no Host. A kill after the row and before the rename leaves a row whose digests do not match the snapshot; the snapshot is the truth.
- The matrix text is stored in the snapshot so boot can analyse a candidate; it is operator-edited policy, not a secret.
- The one-shot operator admission (`operator_oneshot.rs`, installer-pinned trust record) and the enterprise PDP adapter read their own policy sources and are not changed by this story.

## Review fixes (session 2, FablePolicy-2 and Main's rulings; written, NOT yet compiled or run: the machine is reserved for a cost run)

- **Ruling 1.** A refusal that judged the policy (`counterexample`, `unsupported_construct`) is recorded by policy digest and code in `operator-policy/refused.json`, with or without a snapshot. Boot never serves a digest with a recorded refusal: with no snapshot it serves nothing and reports `policy_rejected` naming the two ways back; with a snapshot it reports `policy_rejected` with the recorded code and runs no analysis. A digest nobody refused still boots with `policy_unapproved` (the upgrade path). `operator-policy/adopted` is written by the first approval; a missing snapshot after it is `policy_snapshot_invalid`. The false "never analysed" text is gone. Choice: only the two judging classes are recorded, so an absent solver, a timeout or a crash can never lock a Host out of its own file.
- **Rulings 2, 3.** The snapshot and the row record the analyser's path and sha256; the analyser, the solver and the snapshot (file and directory) must be owned by root or the Host user with no group or other write; `--analyser` is deleted. The row says integrity rests on that ownership.
- **Ruling 4.** Two rows per approval (`approving` before the replace, `approved` after it), each with uid and user name and the analyser; the Host writes one `operator.policy_boot` Transparency Log row at boot (`OperatorDoor::record_policy_boot`).
- **Rulings 5, 6.** Control row, BREAKING.md, the ENT-2 runbook (section 1 and new 1a) and the `MAOS_OPERATOR_POLICY_FILE` text in `env_contract.rs` are corrected; a snapshot served with no file configured prints `policy_file_not_configured`; the two ungated sources (one-shot trust-record policy, enterprise PDP) are named; rollback and removal are documented (remove `approved.json` and `adopted`; the marker then no longer blocks the boot).
- **Ruling 7.** Only `TMPDIR` is forwarded to the tool; the `policy_snapshot_invalid` message lists the prerequisites; `approve` refuses (`policy_home_not_yours`) when the MAOS home is not the caller's. **Packaging of `policy-check` and cvc5: no story in the contract owns it** (searched `contract.yaml`, `tickets.toml`, the 43.14 and 43.15 entries: nothing names it). It needs an owner.
- **Ruling 8.** `policy_rejected` only for a judging analysis; every other outcome carries its own code (`solver_unavailable`, `timeout`, `analyser_unavailable`, `policy_file_unreadable`, ...). **Ruling 9.** The refusal prints both digests; a changed matrix needs `--accept-matrix-change <sha256>`. **Findings 10-12.** A report must state its allowlist; the snapshot is encoded-size checked and read back through the boot's checks before the rename, the temp file is removed on error and stale ones are swept; the tool gets SIGTERM before SIGKILL, the report read is bounded, 4 KiB of stderr is kept in the reason.
- **Deleted.** `OperatorAdmission::boot`/`boot_policy`, `from_env`, `from_policy_file` (three test call sites now use `from_boot`), `--analyser`, `Analysed.environments`. Kept, bounded: the boot-time candidate analysis now runs in a named background thread after boot has decided, so it never delays the door.
- **Shipped sample.** `docs/samples/operator-policy/matrix.cedar` and `operator.cedar`, held by `gate_e2e.rs::the_shipped_sample_matrix_approves_the_shipped_sample_policy`.
- **Not done:** Ctrl-C on `approve` still leaves the tool running to its own deadline and the staged inputs in `TMPDIR`; the Host's SIGKILL still leaks the tool's solver copy; no memory limit on the solver. Findings 2/3's TOCTOU between hashing the analyser and executing it is covered only by the ownership rule.

## Verification

Observed in this worktree (shared target `/mnt/build/wt-target/43.0`; `touch` of `maos-control/src/lib.rs` was needed after sibling builds): `cargo test -p maos-bin --test policy_gate` 18 passed; `cargo test -p maos-policy-check` all green with the real cvc5 (`POLICY_CHECK_CVC5=/mnt/build/cvc5-1.3.1/cvc5`), `gate_e2e` 4 passed in 0.4 s; `verb_table_15_3` 7; `operator_plane_24` 127, `operator_oneshot_24_1` 50, `operator_door_24_1` 19, `operator_remote_auth_35_9` 3; `cargo test -p maos-pdp` green including the replay of the 630 recorded decisions (`operator_decision_table`: no difference). Gates passing: `check-failure-modes`, `check-env-contract`, `check-dependency-closure` (`maos-bin` 0 violations), `check-breaking-md`, `check-ticket-tree`, `check-serde-error-handling`, `check-workspace-count` (64), `check-j1-two-host-signed-run`. rustfmt clean on every touched file; clippy shows nothing on the new lines (pre-existing errors in `purge.rs` and `main.rs` stop `--all-targets` and `--bins`).

Planted reds, each failing its named test and restored with `cmp`: approve writes the snapshot before analysis; approve skips analysis; refuse to boot on the upgrade case; skip the replacement; boot from the file on a rejection; treat exit 15 as pass; write the snapshot in place; skip the mode check; audit after replacement; re-read the file after analysis; fall back to the file on a damaged snapshot; shared instead of exclusive lock; skip the loader check; skip the digest check; skip the allowlist check; skip the widening check (real solver); name a missing fault test (`check-failure-modes` fails); add `maos-policy-check` to `maos-bin` (`check-dependency-closure` fails).

## Plan Change Log

- 2026-12-25: the contract's `engineer_decisions.policy_baseline` still says "through a door verb"; the design and the story say the local command, which is what is built. The line is the architect's to correct.

## Questions for the approver

- None blocking. Packaging `policy-check` and the pinned cvc5 into the release is open (see Tasks).
