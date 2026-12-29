---
title: 'pch/43.11 A restore that leaves the task store and the log out of step fences the Host'
type: feature
ticket: 11
created: '2026-12-28'
status: in-review
baseline_revision: 'd113f5c5'
route: full
risk: high
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/tickets/story-a-restore-that-leaves-the-task-store-and-the-log-out-of-step.md
  - crates/maos-task-store/src/restore.rs
  - crates/maos-task-store/src/generation.rs
  - crates/maos-cli/src/backup.rs
---

# What changed

- Boot judges the store against the log's claims before the legacy import; a missing database beside its marker and a
  missing local key are judged before the open, so no fence has to be cleared by hand.
- A daemon exits 78 on an out-of-step store.
- `maosctl backup create|verify|restore` carries the store, its marker and a generation manifest.
- Graded K29, K30, K31, K37, K39; control `task_restore_check`; hold row 43-11.a.

# Decisions and deviations

1. **A quiesced backup means the Host is stopped** (the store's lifetime lock), as the story's open assumption
   allows.
2. **A KMS custody is not checked by the restore command**, which has no KMS port; the Host's open fails there.
3. **A terminal marker without its claim does not fence**: the design names the acceptance marker only.
4. **No test asserts the claim row's text**: it would test source text.
5. The four observation-only cases cannot satisfy the evaluator's run-wide denominator rule alone; their tests drop
   that one finding. Story 43.15's full run has the denominator.
6. K23's seed now leaves the old binary's rows without claims, which no binary without a store ever wrote.

# Review (one fresh-context pass)

- Fixed: a restore could place the database beside a write-ahead log a killed Host left; an interrupted
  `backup create` verified as a log-only backup; with database and marker both gone, boot created an empty store that
  then blocked the restore; a differing live signer state was silently kept; a restore to a scratch path wrote into
  the live home; the manifest was read through a predictable shared temporary path; the daemon's exit test matched
  any mention of the sidecar marker.
- Not defects: a binary without a store writes no claims and the import marks its tasks retired; a task row never
  goes while its claims survive.
- Limit kept (decision 3): an older log missing only a terminal claim starts.
