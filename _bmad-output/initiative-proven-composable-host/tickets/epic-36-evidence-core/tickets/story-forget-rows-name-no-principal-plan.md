---
title: 'pch/36.6-B Forget rows name no principal'
type: design-note
ticket: '6B'
created: '2026-12-25'
status: built
decision: 'OD-16, operator, 2026-12-25'
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
---

# Design (Winston). Written statically; nothing was compiled or run.

**Ruling.** New `principal.forget.intent`, `principal.forget` and `principal.forget.held` rows carry no principal id in clear or reversible form. Old rows stay; the disclosure texts stay for them.
**Rows.** Intent `{"reason","form":2}`. Completion: counts, frame ids, `reason`, `completed_from_intent`. Held: `{"hold_id","scope","reason","case_ref"|"status"}`; the hold row names the person. "Open" is still decided by `completed_from_intent`, so rotation's blocker, the partial indexes, export and expiry need no change.
**State.** `forget_open(intent_id PK, principal)` in the live log database, outside the tree. `begin_forget_intent` writes intent row and table row in one transaction; `complete_forget_intent` writes the completion row and deletes the table row in one transaction, then owes a WAL truncate (`secure_delete` is on). A kill leaves both or neither.
**Readers.** `outstanding_forget_intents(only)` keeps its signature: principal = legacy `principal_hex`, else `forget_open`; `only` is an equality, never a substring. Kernel resume, hold-first completion, rotation's protected set, the scrub's `forget_intent_of`, door `completed_forget` and export `erasure_open` all read through it. Messages say `intent <id>: <cause>`.

## Keyed digest or table: who can still confirm a guess
| Attacker | Keyed digest in the row (HMAC, Host key) | `forget_open`, cleared at completion |
|---|---|---|
| bundle or segment holder, no Host key | cannot | cannot |
| holder of the Host key and any bundle | can, for every row, forever; low-entropy ids fall to a dictionary | cannot |
| holder of a copy made while the forget is open | cannot without the key | can (that copy also holds the data) |
| holder of free pages, WAL, a copy made after completion | cannot | cannot (see residue) |
A digest outlives the forget and links one person's rows; the table is exposed only while open. Chosen: the table.

## Residue after the row is deleted
- **Free pages:** `secure_delete` zeroes the cell on delete; the key (`intent_id`) is not the id. No index holds the principal. A backup copies every page, so it holds the id only if made while the forget was open.
- **WAL:** frames written before the delete keep the old page image until a TRUNCATE checkpoint; `complete_forget_intent` runs one and keeps it owed if a reader blocks it (the same rule as a scrub's `scrub_wal_pending`). Until then a WAL copy holds the id.
- **Sealed segment:** none, by construction: rotation copies `transparency_log` rows only, and no row names the id. Old-form rows already in segments keep theirs.
- **Test:** `no_byte_of_the_id_survives_the_completion_…` scans the database file, its WAL and a copy of both for the id, with a positive control while open.

## Upgrade, downgrade, kills
Old-form intent open across the upgrade completes as before, its row untouched. An older Host reads a new intent as malformed: export refuses, expiry keeps every segment, the forget stays open for a current Host; a hold placed meanwhile is respected (the scrub returns `ErasurePending`). Kill points: after intent, after private delete, after index delete; the completion is atomic.

## Other rows a forget can write (contents)
`principal.forget.intent`, `principal.forget`, `principal.forget.held`: above. `distillate.redacted` `{forget_intent_id|spirit_id, redacted_distillate_frame_id}` and `frame.redacted` `{redacted_frame_id, original_kind}`: no id. `forget.purge.undelivered` `{spirit_pid, reason}`: none. `principal.uninstall.scope` `{spirit_id, principal_ids}`: **ids in clear**. `principal.uninstall.category` `{spirit_id, category, removals}` and `.frame_sweep_complete` `{through_rowid, …}`: frame ids and counts [INFERENCE: terminal `principal.uninstall.*` bodies not read]. `operator.forget.<op>:completed`: `completed_report` (a JSON byte array of the door report) is stored without `principal_id` and the receipt's copy from 36.6-B on, and `completed_forget` fills both from the caller's request (the digest lookup already matched it), so a replay answers byte for byte as before (unit tests, old stored form included); older rows keep both; correlation_id is the digest. Collective erase writes no forget row. Refusal and retry paths write no extra row (a retry reuses its intent).

## Keyed digest for `operator.forget.replay:` — cost
HMAC with a subkey of the audit seed (no new secret): ~25 lines in `forget_replay_key`. Costs: the subkey must be stable and backed up with the database (a lost key means a completed forget is no longer found, and a retry re-runs the cascade); a rotation needs a dual read; old digests stay unless rows are rewritten (not allowed). The stored report is already done.

# Kernel tokei (E36-REQ-54), counted by hand: code lines, no comments or blanks
`memory/mod.rs` +25 −39 = −14; `spill_test_faults.rs` +2; story total **−12**. The held-row journaling moved into the adapter (`journal_forget_held`) to get there.

# Cargo session
`cargo fmt --all -- --check`; `cargo test -p maos-kernel-core --test forget_rows_name_no_principal_36_6 --test forget_forward_completion_21_12`; `cargo test -p maos-iac --lib transparency_log` (and the 14-table test); `cargo test -p maos-bin --test evidence_claim_36_3 --test audit_rotation_22_6`; `cargo test -p maos-journey-test --test evidence_core_36`; `check-kernel-baseline --emit-pin`, `scripts/repin.py`, then `check-kernel-baseline`, `check-breaking-md`.

# Planted reds (apply one, expect its test red, revert)
completion payload regains `principal_id` → `a_kill_at_every_step…`; intent regains `principal_hex` → same; drop `DELETE FROM forget_open` → `no_byte_of_the_id…`; drop the table insert → `a_kill_at_every_step…`; ignore `principal_hex` → `an_old_form_intent…`; `instr()` for `=` → `two_open_forgets…`; `ErasurePending` as empty sweep → `two_open_forgets…`; print `{p}` in `complete_locked` → `a_hold_on_a_principal…`; held row regains `principal_id` → `a_held_row_names_the_hold…`.
