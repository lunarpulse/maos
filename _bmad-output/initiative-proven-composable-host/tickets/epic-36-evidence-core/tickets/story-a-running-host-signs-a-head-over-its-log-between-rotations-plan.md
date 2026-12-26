---
title: 'pch/36.2-D A running Host signs a head over its log between rotations'
type: feature
ticket: '2D'
created: '2026-12-26'
status: built
baseline_revision: 'b87cc8ed'
route: full
route_source: auto
risk: high
review: independent
review_source: pinned
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/tickets/story-a-running-host-signs-a-head-over-its-log-between-rotations.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** E36-REQ-03 to -07, -11 to -13, -85, -86, -117, -118, -120, -121, -123 to -125, -133, -134, -141 to -144, -165, -172 to -184, -187; INV-1, INV-4 to INV-7, INV-9, INV-10; contract v1.6.1, `story_rulings_v1_6_0` r6, r7, r8, r14.

**Problem:** The tree store, the cycle and the scrub and expiry hooks exist but nothing runs them: a Host signs no head, keeps no signer state and cannot say what it does after a restore or a key change.

**Approach:** `maos serve` (only) activates the store: marker first, tables second, triggers third, then a backfill at the committed pace with one backfill receipt, then a head every `audit_checkpoint_interval_secs`. The signer state file lives beside the database and is compared with it at every start. `maosctl audit checkpoint`, `resume` and `new-origin` are offline. The cycle runs on its own thread over the live log and sealed segments through a raw reader.

## Boundaries & Constraints

**Always:** a Host with no active evidence store behaves as before; no signing, hashing or tree work under the log mutex or in a write transaction; one `unwrap`-free production path; `maos-kernel-core` gains no line; no new dependency.

**Never:** activate in `maos run`; weaken a continuity check to let a start through; edit a frozen fixture.

## I/O & Edge-Case Matrix

The story's Verification table is the matrix; each row has a test named in Tasks.

</frozen-after-approval>

## Code Map

- `crates/maos-tlog/src`: `signer_state.rs`, `continuity.rs`, `activate.rs`, `resume.rs`, `cycle_lock.rs`, `prune.rs`, `since.rs`, `leaves.rs`; `cycle.rs` (per-window pace, one backfill receipt), `pace.rs`, `store.rs`.
- `crates/maos-iac/src/adapter/transparency_log/checkpoint.rs`: raw reader, cycle host, start, loop, forced checkpoint, status.
- `crates/maos-audit/src/host_signer.rs`: the Host's evidence signer and the trust-file pins.
- `crates/maos-cli/src/evidence.rs`, `backup.rs`: the three verbs; signer state saved before the database.
- `crates/maos-bin/src/evidence_cycle.rs`, `host_config.rs`, `env_contract.rs`; `crates/maos-bench` harness `--cycle`; `docs/controls/failure-modes.toml` (`checkpoint_coverage`).

## Tasks & Acceptance

- [x] Activation order and kills after each step: `tests::evidence::activation_writes_marker_then_store_then_triggers_and_a_kill_after_each_continues_with_one_log_id`; policy guard: `evidence_serve_36_2d::activation_refuses_a_policy_the_host_cannot_meet_…`.
- [x] Continuity matrix, store divergence, forged head, resume to either of two heads, new-origin, pruning, `since`: `tests::evidence::*`.
- [x] Backfill receipt, backlog pace rule, disk full, second writer with a pinned WAL reader, saturating append load, cycle lock with a killed child: `tests::evidence::*`.
- [x] Adapter: heads over sealed segments and the live log, key removed mid-run, segment files, pending operation, forced checkpoint, stop request, the five downgrade cases, a real kill during a backfill, rotation trigger with a large store: `checkpoint_tests::{cycle,downgrade}`.
- [x] Standalone verifier accepts a head the real loop signed: `evidence_serve_36_2d`; backup order and key pins: `backup_signer_state_36_2d`, `host_signer_pins_36_2d`.
- [x] The paired measurement: five pairs of each load (2026-12-25) failed; the operator ruled a bound of its own for the one-time backfill (OD-15 amendment), which those runs pass; steady passed with ten pairs on 2026-12-26 (`docs/testing/e36-audit-baseline.md` sections 9, 9.1, 9.2).

## Implementation Notes

- *Recorded segment size* is the SQLite header page count times page size; the registry records none. A WAL-mode or non-authoritative header passes on existence only.
- *`since`:* `unknown_or_pruned` and `abandoned`; the store keeps no record of pruned sizes, so the two are not told apart.
- *Offline verbs:* `checkpoint`, `resume`, `new-origin` take `tlog.cycle.lock` and answer `checkpoint_cycle_busy` while a Host runs. The door verb comes with the exporter.
- *Window bound:* 1,024 rows and 32 MiB of payload, at least one row. The 32 MiB cap is not measured.
- *Backfill receipt* sets `signed_at_size` to the leaf count at backfill and marks `backfill_done` in the transaction that stores it.
- *`audit_checkpoint_interval_secs`:* 10 to 86400 or `none`; absent is 60; `none` activates nothing.
- Not built: `maosctl audit status` (r7), a million-row counter test, a `maos serve` subprocess test, CLI tests of `resume` and `new-origin`.

## Review pass (independent review of d258e4cd)

Rules the review added, each with a test that fails without it (planted red run):

- **One history per origin.** A bootstrap marker beside a signed store of another id is `log_id_mismatch` unless `new-origin` retired that id (`tlog-signer.state.retired-<id>`): `a_bootstrap_marker_of_another_id_never_makes_a_signed_store_be_rebuilt`, and the adapter case in `checkpoint_tests::review`. `new-origin` writes the retired state from the database when the signer file is unreadable.
- **Nothing under `kept_forever` is deleted.** `new-origin` copies `tlog_node`, `tlog_expired`, `tlog_receipt`, the heads, the abandoned heads and `tlog_state` to `tlog-store.retired-<id>.sqlite` (whole file or none) before it drops the store: `new_origin_keeps_the_nodes_the_receipts_and_the_heads_of_the_origin_it_ends`.
- **`new-origin` ends in one command.** An unsigned store of the recorded id is attached and backfilled, not refused, and a restarted Host continues it instead of rebuilding: `new_origin_then_attach_…`, `a_restart_after_a_killed_new_origin_…`, `evidence_cli_36_2d`.
- **`resume` reads the signer's last head.** The latest signed size is the larger of the database's and the file's; the file's head goes into the receipt and the abandoned set; a note of another origin is refused; a lost key list is reported: `resume_reads_the_signers_last_head_…`, `resume_refuses_a_head_of_another_origin_…`. `since` answers `abandoned` for a size a resume gave up even above the head, and for a size abandoned and signed again; `unknown_or_pruned` otherwise (contract r8 changed to say so).
- **Signer refuses.** `persist_state` refuses a smaller size or another root for a size already signed; a forced checkpoint compares the file first.
- **Lock.** A serving Host holds `tlog.cycle.lock` whenever the store exists, also with the cycle off.
- **Heads while reading.** Any tick signs a head every 100 windows, not only a backfill.
- **Windows.** A window opens at most one sealed file and ends with it.
- **Scrub completion forces a checkpoint** (after the scrub's locks are gone).
- **Operator lines.** Segment faults, backfill start, progress (1 min), finish, and gap leaves of reason 2 are reported; `CycleReport.unexplained_gaps`.
- **Failure rows.** A `checkpoint.failed` row that could not be written leaves the episode unannounced and no `checkpoint.recovered` follows; a tick that gave up on discards waits 250 ms.
- **Tested end to end:** a real `maos serve` is killed and restarted (`evidence_serve_process_36_2d`); the CLI verbs run against a scratch home.

Deleted: the steady re-read on a hole, the per-tick connection in `settle`, `EvidenceStart::Running.activated`. Kept: `Cycler::run` (about 40 test sites) and `release_cycle_lock` (tests).

Not built: the million-row counter test (leafing a million rows in a debug test build does not fit in 60 s; the counter is checked at 2,100 rows in `store.rs`); the pause after discarded attempts has no test.
