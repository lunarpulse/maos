---
title: 'pch/43.10 Forgetting and purge remove sealed task content and keep no resurrectable retry'
type: feature
ticket: 10
created: '2026-12-28'
status: in-review
baseline_revision: '2322d660'
route: full
risk: high
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/tickets/story-forgetting-and-purge-remove-sealed-task-content-and-keep-no.md
  - crates/maos-task-store/src/erase.rs
  - crates/maos-bin/src/directed_task/erasure.rs
---

# What changed

- Store: `begin_erasure`, `erase_content`, `erase_mapping`, `truncate_wal`, `complete_erasure`, `sweep_expired`;
  schema 3 (`ledger_summary`, `published_window`).
- Host: `erase_actor`, recovery finishes pending erasures before intake, the idle sweep finishes and expires.
- `forget` (door and offline) erases the principal's tasks; `maos purge` names the store and its master key.
- Hooks `erase.after_intent`, `after_content_delete`, `after_mapping_delete_and_tombstone`, `before_wal_truncate`,
  `after_complete`, `live_task`; graded K24 to K28 and K38; control `task_erasure`; hold row 43-10.a.

# Decisions and deviations

1. **The identity `forget` erases is the submitting actor** (`task.actor == principal`). The design names no mapping
   from a data-subject principal to a task; a subject mentioned in another actor's task text is not found (row
   43-10.a). **Operator question.**
2. Tasks are erased only after the memory cascade answers `Erased`: a legal hold keeps them.
3. **K38 uses an input hook** although the manifest says none is needed: a late result can only come from the turn
   itself.
4. A retention sweep never removes the newest ledger row, so the commit sequence never goes backwards.
5. The Host records its replay window in the store, so the offline `forget` gives a task it ends the published window.
6. `maos_uninstall_16_4` exempts the master key's file name from its `sk-` receipt check.

# Verification (2026-12-28)

Graded set 42 of 42 (traces pass); `verify_25_1` in three feature profiles; `claims_hold_35`; store, purge, uninstall,
air-gap and task-log suites.

# Review (one fresh-context pass)

- Fixed: the retention sweep could remove a task whose erasure was still pending; a sweep left removed pages in the
  write-ahead log; a task erased before its acceptance row was written never got rows and was never swept; an
  annotation could be written for an erased task; a store no Host had opened since schema 3 gave the default replay
  window; the offline path applied the default size limit.
- Fixed, not exercised by a test: the cached-`forget` branch now asks for a legal hold before erasing tasks. The real
  Host test shows a held principal's tasks are kept, through the cascade's own refusal.
- Not defects: claim retirement is keyed by task id, not by `idem`; reply rows hold a length only (43.7);
  `ForgetOutcome` has no third variant.
