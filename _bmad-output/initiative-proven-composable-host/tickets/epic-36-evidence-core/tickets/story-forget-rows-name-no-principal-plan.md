---
title: 'pch/36.6-B Forget rows name no principal'
type: design-note
ticket: '6B'
created: '2026-12-25'
status: in-review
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
Two different things carry a principal in a way that outlives the row: the **id in the row** (the intent, the completion, the held row) and the **replay key of the door's completion row**. Chosen 2026-12-25 (operator): the rows carry no id (the `forget_open` table holds it while the forget is open), and the replay key is an HMAC-SHA-256 under a 32-byte random secret in one row of the live database.
| Who | Can confirm a guessed principal from the replay key (HMAC, secret in the live database) | Can read an id from `forget_open`, cleared at completion |
|---|---|---|
| bundle or segment holder, no database | cannot | cannot |
| holder of the live database (or a backup of it) | **can**: the secret is in it, so the key is a confirmation oracle for whoever has the file | only while the forget is open |
| holder of free pages, WAL, a copy made after completion | can if the copy holds the secret row (the live database does); cannot from free pages alone | cannot (see residue) |
Corrected: the earlier version of this table said the holder of the Host key "can" and a bundle holder "cannot", on the premise of an audit-seed subkey. The ruling moved the secret into the database so that a Host with no audit key forgets too; the consequence is that whoever holds the live database can confirm a guess, and nobody else can. Rows written before this story keep the old unsalted digest and anyone can confirm those.

## Residue after the row is deleted
- **Free pages:** `secure_delete` zeroes the cell on delete; the key (`intent_id`) is not the id. No index holds the principal. A backup copies every page, so it holds the id only if made while the forget was open.
- **WAL:** frames written before the delete keep the old page image until a TRUNCATE checkpoint; `complete_forget_intent` runs one and keeps it owed if a reader blocks it (the same rule as a scrub's `scrub_wal_pending`). Until then a WAL copy holds the id.
- **Sealed segment:** none, by construction: rotation copies `transparency_log` rows only, and no row names the id. Old-form rows already in segments keep theirs.
- **Test:** `no_byte_of_the_id_survives_the_completion_…` scans the database file, its WAL and a copy of both for the id, with a positive control while open.

## Upgrade, downgrade, kills
Old-form intent open across the upgrade completes as before, its row untouched. An older Host reads a new intent as malformed: export refuses, expiry keeps every segment, the forget stays open for a current Host; a hold placed meanwhile is respected (the scrub returns `ErasurePending`). Kill points: after intent, after private delete, after index delete; the completion is atomic.

## Other rows a forget can write (contents)
`principal.forget.intent`, `principal.forget`, `principal.forget.held`: above. `distillate.redacted` `{forget_intent_id|spirit_id, redacted_distillate_frame_id}` and `frame.redacted` `{redacted_frame_id, original_kind}`: no id. `forget.purge.undelivered` `{spirit_pid, reason}`: none. `principal.uninstall.*` (operator ruling, same day): `.scope` `{spirit_id, form:2}` (was `principal_ids`), its frame id is the scope id; `.category` `{spirit_id, category, removals}` and `.frame_sweep_complete` `{through_rowid,…}`: frame ids, counts; terminal `erased` `{spirit_id, proof_path, erased_principals:n}`, `held` now counts (was id lists), `failed` `{error}` with the id-naming messages reworded; `not-found`: spirit only. Open state: `uninstall_open(scope_id, spirit_id, principal)`, written with the scope row, deleted with the `erased` row in one transaction (`journal_uninstall_terminal`); held and failed keep it. Resume is the operator's rerun: `maos_audit::uninstall_principal_scope` reads old rows (`principal_ids`) and the table, so an uninstall open across the upgrade completes. Not covered: the proof-bundle file, the operator's answer. `operator.forget.<op>:completed`: `completed_report` (a JSON byte array of the door report) is stored without `principal_id` and the receipt's copy from 36.6-B on, and `completed_forget` fills both from the caller's request (the digest lookup already matched it), so a replay answers byte for byte as before (unit tests, old stored form included); older rows keep both; correlation_id is the digest. Collective erase writes no forget row. Refusal and retry paths write no extra row (a retry reuses its intent).

## The replay key as built (review of 36.5/36.6-B, rulings 1 to 3)
`TransparencyLogAdapter::forget_replay_key` = HMAC-SHA-256 (`ring`) over `"maos.operator.forget.v2"`, the length-prefixed principal and the reason, keyed by `forget_replay_secret(id = 1, secret BLOB(32))`, created in one `BEGIN IMMEDIATE` transaction at first use from `SystemRandom`; stored as `operator.forget.replay2:<hex>`. `completed_forget` looks up the new form and then the old `operator.forget.replay:` form, so an old completed forget replays. A database that is lost or restored from before the secret has another secret: a retry finds no completion row, runs the forget again (idempotent) and writes a new completion row; this is said in claim row 36-3.n. The secret is in no segment, bundle or log row (test). It is in a `maosctl backup` of the live database.
**Finding 2:** `complete_forget_intent` deletes the principal's `uninstall_open` rows in the same transaction (the principal is read from the `forget_open` row), so a held or failed uninstall no longer keeps the id of a person a forget has since erased. **Finding 3:** the stored report loses `held_principal_ids` as well as the two `principal_id` slots; I looked at the rest of the report (`forget.receipt` counts and frame ids, `redistill_outcomes` frame ids and reasons, `held_frame_ids`, `malformed_frame_ids`, scrub counters): no other person.

# Kernel tokei (E36-REQ-54), counted by hand: code lines, no comments or blanks
`memory/mod.rs` +25 −39 = −14; `spill_test_faults.rs` +2; story total **−12**. The held-row journaling moved into the adapter (`journal_forget_held`) to get there.

# Cargo session
`cargo fmt --all -- --check`; `cargo test -p maos-kernel-core --test forget_rows_name_no_principal_36_6 --test forget_forward_completion_21_12`; `cargo test -p maos-iac --lib transparency_log` (and the 14-table test); `cargo test -p maos-bin --test evidence_claim_36_3 --test audit_rotation_22_6 --test uninstall_scope_36_6b --test erasure_uninstall_13_5b`; `cargo test -p maos-journey-test --test evidence_core_36`; `check-kernel-baseline --emit-pin`, `scripts/repin.py`, then `check-kernel-baseline`, `check-breaking-md`.

# Planted reds (apply one, expect its test red, revert)
review findings (`crates/maos-bin/tests/retention_36_5.rs`): replay key back to the unsalted SHA-256 → `the_forget_replay_key_is_an_hmac…`; drop the `uninstall_open` delete in `complete_forget_intent` → `a_forget_clears_the_person_from_an_unfinished_uninstall`; keep `held_principal_ids` in the stored report → `the_stored_forget_report_names_no_one`; completion payload regains `principal_id` → `a_kill_at_every_step…`; intent regains `principal_hex` → same; drop `DELETE FROM forget_open` → `no_byte_of_the_id…`; drop the table insert → `a_kill_at_every_step…`; ignore `principal_hex` → `an_old_form_intent…`; `instr()` for `=` → `two_open_forgets…`; `ErasurePending` as empty sweep → `two_open_forgets…`; print `{p}` in `complete_locked` → `a_hold_on_a_principal…`; held row regains `principal_id` → `a_held_row_names_the_hold…`; scope row regains `principal_ids` or the reader drops `form == 2`/the table → `a_new_scope_row_names_no_principal…`; drop the `DELETE FROM uninstall_open` → `no_byte_of_a_principal_survives…`; delete on every terminal row → same first test (held keeps the scope); skip old-form rows → `an_uninstall_left_open_in_the_old_form…`; keep the id lists in the `held` row → review of `run_uninstall_cascade` (no unit seam: [INFERENCE] `erasure_uninstall_13_5b` needs a row-body assertion added in the cargo session).
