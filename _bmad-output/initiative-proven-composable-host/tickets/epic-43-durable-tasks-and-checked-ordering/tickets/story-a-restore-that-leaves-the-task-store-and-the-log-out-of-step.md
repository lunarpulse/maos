---
id: 11
type: story
title: "A restore that leaves the task store and the log out of step fences the Host"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R12]
okrs: [OKR-7]
invariants: [INV-5, INV-10]
context: [crates/maos-cli/src/backup.rs, crates/maos-cli/src/subcommands.rs, crates/maos-audit/src/backup.rs, RELEASE-HOLDS.md]
after: [10]
refined: true
hitl: false
risk: high
---

# A restore that leaves the task store and the log out of step fences the Host

## Description

Fences a Host whose task store and transparency log were restored out of step. The store joins the existing backup path with one generation manifest (store id, commit sequence and ledger digest, log row count and head, signer-state digest, segment-registry digest, sealing key id), a restore command checks it before the Host starts, and boot re-checks: it fences on a store older than the log (judged from claims only, never plain log rows, so ledger pruning cannot false-fence), on a log older than a store task that is neither retired nor retiring and has `acceptance_logged = 1`, on a missing or replaced store and on a missing sealing key. The restores that cannot be detected are written as claim boundaries and the downgrade is stated as unsupported and not prevented, detected only from surviving evidence.

## Requirements

- **R12 (43.11; INV-5):** When the Host is restored from backup, a generation manifest shall detect a task store out of step with the log, a missing store and a missing key, and fence; the undetectable paired restore and the unprevented downgrade (detected only from surviving evidence) shall be stated as claim boundaries.

## Acceptance from the design

- **Manifest.** A quiesced backup writes one generation manifest with: `store_id`, `store_commit_seq`, ledger digest, log row count and head, signer-state digest, segment-registry digest and the sealing key id. The task store, the live log and the signer state file are in the backup set, signer state first and then the database, the log's own order.
- **Restore command.** It checks the manifest and the live state before the Host starts and refuses, naming the mismatch, on a manifest with a segment or key-custody mismatch; a consistent restore boots.
- **Boot fences (typed codes, nothing created).** (1) A task store older than the log: a claim (accepted or terminal) names a task missing from the store ledger or less advanced than the claim; (2) a log older than the store: a task with `acceptance_logged = 1`, `claims_retired = 0`, `claims_retiring = 0` and no claim; (3) a missing store whose sidecar marker or `store_opened` claim names a `store_id` the open store lacks, and a replaced store; (4) a missing or unwrappable sealing key. A fenced boot starts nothing and an empty store is never created.
- **Claims only.** Store-older-than-log is judged from claims, never from plain log rows: claims retire (`claims_retired = 1`) before a ledger row is pruned and result retention is at least the replay window, so a healthy store always holds the ledger row of any surviving claim; a retired task never fences; a normal reboot after ledger pruning with the audit rows still present does not fence (K39).
- **Log alone rolled back.** A log restored alone to after acceptance and before dispatch leaves the store attempt `dispatch_possible = 1`; recovery reads the store, so an unsafe class fails and nothing is redelivered (K37).
- **Not detected, stated.** (a) The task store, the log, the signer state and the sidecar marker all restored to one earlier consistent point: tasks accepted since vanish from both, a keyed retry creates a new task and may repeat an effect, the log forks under the same origin; the operator keeps the manifest and a later head off-host; the test shows the Host boots and the claim row says so. (b) A log restored to just before an acceptance append with the store just before its marker is the ordinary missing-append crash: recovery appends one acceptance row and nothing was delivered.
- **Downgrade.** Unsupported and not prevented. The next new start scans the live log from the stored position and imports what it finds (a completed reply stays completed in the record), reporting `legacy_writer_detected`; it sees only surviving evidence, and a task an older binary accepted that rotated or expired before the upgrade is never seen. Both facts are in the claim row.
- **Claim rows.** `RELEASE-HOLDS.md` states the two undetectable restores and the downgrade limit.
- **Row.** `task_restore_check` (`closed`; fault test `task_restore::mismatched_generation_fences_start`).

- **Annotations (E39 ask).** A `halt_resolved` claim with no resolution row, and a logged resolution row with no claim (neither retired nor retiring), fence as the acceptance cases do. A settled outside word has no log copy, so a store restored to before a served word can serve a different one: a disclosed limit like the paired restore, not a detected case. Planted red: a resolution row with a missing claim that does not fence.

## Crash hooks and frozen cases

This story declares no source hook (every point with `hook_story` 43.11 is a restore point driven by files: `restore.store_behind_log`, `restore.log_behind_store`, `restore.store_missing_with_marker`, `restore.log_only_rolled_back_before_dispatch`, `restore.after_ledger_pruning`; none has `needs_source_hook`). The harness restores or deletes files while the Host is stopped, then starts it.

Frozen cases this story turns green: **K29** (store older than the log; typed fence, no task graded), **K30** (log older than the store; typed fence), **K31** (store missing with the marker; typed fence, no empty store created), **K37** (log restored alone to before dispatch; `failed:interrupted_effect_unknown`, 1 delivery, zero redeliveries) and **K39** (reboot after task and ledger pruning with audit rows present; healthy, not fenced). The restore cases that stop the Host (K29, K30, K31, K39) are graded on observations only, such as `typed_fence_reported`.

Grading rule (proposed, Sofia 2026-12-25): the evaluator has no subset mode and a graded run with a missing case is an integrity failure, so a story turns its cases green by their `task_crash::kNN_*` tests in `crates/maos-bin/tests/task_crash/`, each of which builds a one-case result file and asserts its permitted set with the evaluator library; the full `task_crash_eval --mode grade` run is story 43.15's.

## Invariants & Boundaries

- Binding invariants: `INV-5` (fail closed), `INV-10` (compatibility)
- Must not change: `maosctl backup create|verify|restore` for a Host with no task store: the log-only backup, its Merkle verification and its exit codes behave as before.
- Must not change: Retired tasks: nothing a retired task leaves behind can fence a Host.
- Must not change: The log and the store: this story reads and compares; it rewrites neither.
- Must not change: The frozen fixture, the evaluator and the kernel.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req R12 (K29) | Restore an older task store beside a newer log; start | Fenced with a typed code; nothing created or started | Graded `k29_*` (observation `typed_fence_reported`). Planted red: judge from plain log rows: K39 fences falsely and its test fails |
| Req R12 (K30) | Restore an older log beside a newer store with a task at `acceptance_logged = 1`, not retired, no claim | Fenced, typed code | Graded `k30_*`. Planted red: ignore `claims_retiring`: a task mid-retirement fences and the retirement test fails |
| Req R12 (K31) | Delete the store and keep the sidecar marker | Fenced; no empty store created | Graded `k31_*`. Planted red: create an empty store: the test finds a file and fails |
| Req R12 (K37) | Restore the log alone to after acceptance and before dispatch; start | The unsafe task fails `interrupted_effect_unknown`; zero redeliveries (receiver count 1) | Graded `k37_*`. Planted red (mutant `log_only_restore_authorises_redelivery`): read the log for dispatch: a second delivery and the test fails |
| Req R12 (K39) | Prune task and ledger rows past retention with their audit rows still present; reboot | Normal start, no fence | Graded `k39_*`. Planted red: fence on a log row with no ledger row: the reboot fences and the test fails |
| Req R12 (retired) | Reboot on day eight with a retired task | Healthy | Test (shared with K36). Planted red: require the claim of a retired task: it fences and the test fails |
| Req R12 (manifest) | A consistent restore from a manifest; a manifest with a segment-registry digest mismatch; with another key custody id | Boots; refused naming the mismatch; refused | Restore command tests. Planted red: skip the registry digest: the mismatch boots and the test fails |
| Req R12 (paired restore) | Restore store, log, signer state and marker together to one earlier point | The Host boots (not detected); the claim row says so | Test asserts the boot and a text test asserts the row; it is not reported as a pass of detection. Planted red: delete the sentence: the text test fails |
| Req R12 (downgrade) | Append an accepted row with an old-binary path; restart; and one whose segment rotated away before the upgrade | The first is imported and reported `legacy_writer_detected`; the second is not seen; both stated in the claim row | Tests. Planted red: claim detection of the rotated-away row: the row text test fails |
| Req R12 (key) | Remove the sealing key material | Fenced at boot | Test. Planted red: boot and fail later at first use: the boot assertion fails |
| Control | `cargo xtask check-failure-modes` | `task_restore_check` `closed` with an existing test | Gate run. Planted red: name a missing test: the gate fails |

Verify: Run the graded `task_crash` tests K29, K30, K31, K37 and K39: each restore that is out of step fences with a typed code and creates nothing, a log restored alone redelivers nothing, and a reboot after pruning with audit rows present does not fence; restore a consistent manifest and see it boot; read the claim row for the paired restore and the downgrade.

## Code grounding

Opened in `/mnt/build/wt/e43` (branch `pch/e43`, story 43.0 built; stories 36.1, 36.2-A and 36.2-C merged, 36.2-B and 36.2-D not) on 2026-12-25. Where the story adds code the list names the file to create.

- `crates/maos-cli/src/subcommands.rs:987-1040` `dispatch_backup` (`BackupOp::Create`, `Verify`, `Restore`), `:1054` `verify_backup_via_cold_restore`; `crates/maos-cli/src/backup.rs:62` `backup_transparency_log` (online backup of the one live log file), `:118` `cold_restore_to_temp`, `:128` `cold_restore_to_temp_for_team`, `:159` `backup_team_provenance`; `crates/maos-audit/src/backup.rs:39` `compute_merkle_root`, `:73` `verify_backup_integrity`, `:90` `verify_rpo`: the path the store joins. Today it backs up the live log only; sealed segments and the signer state are not in it (`RELEASE-HOLDS.md` 22-6.e).
- `crates/maos-task-store` (`meta.store_id`, ledger digest, `commit_seq`, markers) and the sidecar marker of 43.3; the `store_opened` claim and the retirement markers of 43.4; the log's `transparency_log_task_events`.
- E36's signer state file `<audit dir>/tlog-signer.state` and `transparency_log_segments` registry (story 36.2-D): their digests enter the manifest; neither exists in this branch before 36.2-D, so the manifest records an absent signer state for a non-activated Host.
- `crates/maos-bin/src/main.rs` (the single boot point of 43.3): the boot fence; `RELEASE-HOLDS.md:147-149` rows B5 to B7 and the Epic 22 backup row 22-6.e: claim rows to edit; `docs/controls/failure-modes.toml`: `task_restore_check`.
- `crates/maos-eval/fixtures/task-crash-v1/observations.json` (the two restore cases no case grades, and `typed_fence_reported`) and cases K29, K30, K31, K37, K39.

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (requirements, key results, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#11-seam-c7-backup-restore-and-downgrade
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (restore)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (threat_model.holds_against.paired_restore_of_database_and_signer_state)

## Notes

- Contradiction, proposed ruling (Sofia, 2026-12-25): the design says the store 'joins the existing backup path' with one manifest over the store, the live log, the signer state and the segment registry, but `maosctl backup` copies one SQLite file with the online backup API and verifies its Merkle root; no manifest, sealed segment or signer state is part of it (`backup.rs:62`). The story therefore adds a manifest-writing backup mode and the restore check beside the existing commands and leaves the existing command's behaviour unchanged for a Host without a store (must-not-change above).
- Contradiction, proposed ruling: the manifest includes the signer-state digest, which exists only after story 36.2-D activates a Host; a Host never activated records `signer_state: absent` and the check treats absence as consistent.
- Not detectable by design: the paired restore; the claim row, not a passing test, carries it. Operator advice kept in the row: keep the manifest and a later head off-host.
- Open assumption: a quiesced backup can be taken while the Host runs by holding the store's lifetime lock briefly or by requiring the Host to be stopped; the story picks one and states it in the run guide.
