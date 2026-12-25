---
title: 'pch/36.2-A Dormant evidence infrastructure'
type: feature
ticket: '2A'
created: '2026-12-25'
status: built
route: full
risk: medium
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/tickets/story-dormant-evidence-infrastructure.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md
  - docs/testing/e36-append-cost-spike.patch
  - docs/testing/e36-audit-baseline.md
  - crates/maos-eval/fixtures/evidence-core-v1/
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** E36-REQ-10, -14, -32, -137, -164, -168, -202; INV-4, INV-6, INV-7, INV-11; AD-25, AD-26; C-1, C-2, C-11; OD-15 A (contract v1.5.x).

**Problem:** The evidence tree has no code: no leaf encoding, no tree, no proofs, no note, no tables, no cycle. Epic 36's later stories (hooks, activation) need all of it, proved against the fixture, before anything can touch a Host.

**Approach:** One new crate, `maos-tlog`, holds the pure leaf, tree, proof and note code (feature-free) and, behind the default feature `store`, the tree-store tables, the cycle with its pace rule and the signer seam. A second part, in `maos-iac`, `maos-persistence` and `xtask`, adds the one log-connection opener, the store counter, an advisory-lock helper and a temporary gate `check-log-openers`. Nothing in a running Host calls any of it.

## Boundaries & Constraints

**Always:** After this story alone a Host holds no `tlog_state`, no signer file, no cycle task, no trigger and no head; rotation, scrub and expiry behave as before. The claim is "no evidence head issued". The cycle never hashes or signs while it holds the log mutex or a write transaction. The fixture is read, never written. The gate does not claim E36-REQ-155 or -156 (story 36.2-B).

**Never:** Wire the Host, install triggers, create `tlog_state` in production, touch the kernel (zero tokei), add a Host key for either window gap.

## I/O & Edge-Case Matrix

| ID | Scenario | Expected | Error handling |
| --- | --- | --- | --- |
| REQ-32/168/202 | Every `history: host` fixture case (35: 31 directories and 4 tar or tar.gz containers, all read) | leaf, root and note bytes equal the fixture's; REAL is 8 bit-pattern bytes; commitment is 32 raw bytes | a different byte stops the test |
| REQ-10/137 | ids 1 to 100 expired, id 101 live; rows in a sealed table and the live table | two leaves, head size 2, `leafed_through_id` 101; one sequence by id | id hole with no registry row: reason-2 gap leaf |
| Pace | window of 500 ms; discarded attempt; steady; after `backfill_done` | backfill: start at least 200 ms after the previous END; steady: 20 ms start to start; constants asserted | none |
| Resume | kill after each window; rows appended while down | resumes at `leafed_through_id`, stops at `backfill_target_id`, same root as an uninterrupted run | none |
| Discard | epoch or generation moves between read and write | discard and redo (three attempts a tick); a `tlog_op` overlap stalls the window, never skips it | none |
| REQ-14 | every table and column; a head written | exact contract columns; sentinel text found in no tree-store column | none |
| REQ-164 | store of 20,000 rows | counted bytes do not follow the evidence tables | none |

</frozen-after-approval>

## Code Map

- `crates/maos-tlog/src/{value,leaf,tree,proof,note,signer}.rs` -- pure part (`sha2`, `base64`): typed values, `RawRow`, commitment, row and gap leaves, `Frontier` (completed 1,024-leaf nodes, aligned subtree splice), RFC 9162 proofs and verifiers, note assembly, `Signer` trait with `persist_state`.
- `crates/maos-tlog/src/{schema,state,window,pace,cycle,error}.rs` -- feature `store` (`rusqlite`, `getrandom`): 11 tables, `tlog_state` access, window planner (gap leaves), clock and pace constants, `Cycler::run` / `publish_head` over `CycleHost`.
- `crates/maos-tlog/src/store.rs` -- for 36.2-B, B2 and D: `charge_row`/`release_row` (every evidence row kind), `bump_mutation_epoch`/`bump_registry_generation`, `rewind`, `leaf_kind`/`locate` (leaf position and insertion id), `StoreNodes` (proofs from `tlog_node` plus a host `LeafSource`); `tree.rs` adds `aligned_decomposition`. `crates/maos-tlog/src/testkit.rs` (feature `test-kit`, dev-dependencies only): `TestHost`, `ManualClock`, `FakeSigner`, `SeqSalts`.
- `crates/maos-tlog/tests/` -- `leaf_vectors`, `tree_proofs` (sizes 0 to 300 against a naive tree), `fixture_host_cases`, `note_format` (parsed by `maos-audit`'s strict reader); `src/tests/` -- cycle tests on a temporary SQLite file with a manual clock.
- Registration: `Cargo.toml`, `Cargo.lock`, `STABILITY.md` and the sentinel in `4-kernel-design.md` (62 members), `README.md`.
- Opener part (AmeliaOpener, `history`/`agent://AmeliaOpener`): `crates/maos-iac/src/adapter/transparency_log/log_connection.rs` (the opener), `rotation.rs` `rotation_due` (calls `maos_tlog::counted_used_bytes`; the iac copy `store_counter.rs` was deleted), `crates/maos-iac/tests/rotation_store_counter_36_2a.rs`, `crates/maos-persistence/src/advisory_lock.rs`, `xtask/src/check_log_openers.rs` with `xtask/log-openers.toml` (41 legacy entries and the opener), `crates/maos-bin/tests/dormant_evidence_36_2a.rs`.

## Tasks & Acceptance

- [x] Leaf, tree, proofs, note, signer trait, tables, cycle: fixture and naive-tree tests green.
- [x] Pace, resume, discard-and-redo, stall, salt reuse: unit tests on a temporary database, injected clock, nothing sleeps.
- [x] Opener, one counter owner (`maos-tlog`), lock helper, temporary gate; dormancy test; workspace count 62.
- [x] Feature split: `--no-default-features` builds and passes the pure tests; its dependency tree is `sha2` and `base64`.

## Verification

Observed (cargo session of 2026-12-25, `env -u CI -u GITHUB_ACTIONS cargo --locked`):
- `cargo test -p maos-tlog`: see Review 1 below for the counts after the fixes; `--no-default-features`: the four integration binaries passed.
- `cargo clippy -p maos-tlog --all-targets --no-deps -- -D warnings` and `--no-default-features`: clean. `cargo fmt -p maos-tlog --check`: clean. (Without `--no-deps` clippy stops at pre-existing lints in `maos-spirit-abi`.)
- Gates: `check-workspace-count` (62/62), `check-dependency-closure`, `check-fixture-frozen`, `check-log-openers`, `check-kernel-baseline` (29,349 lines): PASSED.
- Planted reds, each restored: gap 200 ms to 20 ms; backfill target ignored; epoch guard dropped; `tlog_op` check dropped; stored salts ignored; signing inside the write closure; REAL as integer; BLOB tag before the commitment; TEXT tag changed; `payload` column added; `store_bytes` not maintained. Every one failed a named test. Opener part: planted `Connection::open` (gate), `secure_delete` removed, counter bypassed, `NOFOLLOW` removed, `tlog_state` created early: all red (see AmeliaOpener's report).

## Design Notes

**Dependency direction.** `maos-tlog` does not depend on `maos-audit` (E36-INV-1 concerns the Python verifier only; `maos-iac` must not link `maos-audit`). `maos-audit` is a dev-dependency used for the fixture key and the strict note reader. Two note writers now exist (`maos_audit::note::Note::sign`, `maos_tlog::assemble_note`); a test requires them to agree byte for byte.

**Contract sentence to change (`tree_store.pure_crate`).** It reads `depends_on: [sha2]`. Now: the tree, leaf, proof and note code need `sha2` and `base64`; the tables and cycle (default feature `store`) add `rusqlite` and `getrandom`. Suggested text: `pure_crate: {path: crates/maos-tlog, pure_depends_on: [sha2, base64], feature_store_adds: [rusqlite, getrandom]}`.

**E36-REQ-164: one counter owner, overhead 8.** `maos_tlog::counted_used_bytes` is the only counter; `maos-iac` depends on `maos-tlog` and `rotation_due` calls it (no cycle: `maos-tlog` has only a dev-dependency on `maos-audit`; `check-dependency-closure` and `check-kernel-baseline` pass although `maos-kernel-core` reaches `maos-iac`). The iac copy (`store_counter.rs`: counter, `charge_row`, `release_row`, its own `ROW_OVERHEAD_BYTES`) is deleted; nothing called the two writers, and the cycle maintains `store_bytes` itself. Its `rotation_due` tests live on in `maos-iac/tests/rotation_store_counter_36_2a.rs` (plus a NULL counter case). `ROW_OVERHEAD_BYTES` is 8 (contract ruling 2026-12-25). Measured on 1,000,000 appended rows: `tlog_salt` 25.2 bytes per row (24 column bytes), `tlog_shred` 50.7 (48; 56.3 inserted in random order), `tlog_node` 41.9 (40). With the earlier 48 the counter took out 72 bytes for a salt that occupies 25 and byte rotation fired late. Disclosure is in the doc comment of `counted_used_bytes`.

**Decisions where the documents were silent.** One reason-1 gap leaf per expired registry row, a reason-2 leaf for any id hole, in every window; backfill target is `backfill_target_id` and the cycle never sets `backfill_done` (36.2-D does, in the receipt's transaction, via `mark_backfill_done`); a fresh Host signs a size-0 head; a backfill tick that gave up after three discards signs nothing; a stalled window still gets a head up to the stall; a discarded attempt counts as a window for the 200 ms gap; a rewind (resume) must delete `tlog_node` and `tlog_gap` rows above the rewound size and keep salts (the inserts are plain, so a conflict is an error). `RawWindow` has `last_id` and `expired[]`, its first id is always `after_id + 1`.

**Test finding.** A path for tree size 3 verifies at size 4 for leaf 0 (the last sibling is opaque), as RFC 9162 allows; the size is bound only through the root. The test no longer asserts otherwise.

## Review 1 (FableTlog, verdict merge): what changed and what is carried

Fixed here: (1) `Cycler::run_until(.., should_stop)` checked before every window, `Stop::Interrupted`; (2) `rewind` over two blocks and a gap, counter released; (3) `rule_sign_only_an_extension`: `Continuity` for a leaf count below `signed_size` or the same size under another root, `TreeState.signed_frontier`; (4) the store helpers and the test kit above; (5) the cycle reads `mutation_epoch` and `registry_generation` itself BEFORE it asks the host for rows (`RawWindow` no longer carries them, so a host cannot read them late), and a steady tick reads a window once more before it commits a reason-2 gap; (6) the counter test has a lower bound and the disclosure says the counter over-subtracts about 7 bytes a row (116 MB late at 17M rows, 381 MB at 56M); (7) `CycleError::SignerStatePending { head, message }` when the head is stored and the signer file is not; (8) `Stop::Empty` and no head after `AttemptsExhausted` or an empty read, a size-0 head only for a target of 0; (9) `tlog_op.first_id` and `last_id` are NOT NULL (the layout is not frozen) and a moved store is discarded before a blocking op is reported; (11) the gate resolves `Self::open` in an impl for `Connection`, any file's private alias of `Connection` reached as `crate::Db::open`, `#[path]` and `include!` files outside `src`, and treats the dev-only feature `test-kit` as test code; `log_connection.rs` says NOFOLLOW refuses a link in any path component. Planted red for each rule: removing the stop check, the node delete in `rewind`, either continuity branch, the counter order, the hole re-read, the `SignerStatePending` mapping, the head rule after `Empty`/`AttemptsExhausted`, `NOT NULL`, the guard order, overhead 48, `charge_row`, alignment, the `tlog_node` lookup, the gap sum in `leaf_kind`, `Self` resolution, global aliases, `#[path]`/`include!`: each failed a named test.

Notes for story 36.2-D (no code here):
- **Finding 10, memory.** `load_stored` selects salts and shred rows by the id span of a window; one expired range of millions of ids loads every leftover salt in it. `read_window` has no byte cap and `RawRow::encode` copies each payload, so a window is up to 1,024 times the largest payload. D's host must bound the window by bytes as well as rows, and keep sealed-segment connections open across windows (the trait is one call per window). Time over sealed segments is unmeasured until the raw reader exists.
- **Finding 12, pace.** The steady gap is 20 ms start to start and a window took about 41 ms in the spike, so a steady catch-up of a backlog runs back to back (after a 3.7 h backfill at about 130 rows a second, about 1.7M rows, roughly 70 s): D's paired measurement must include that tail. Any scrub bumps the one epoch and discards the window in flight; three discards end the tick, so D must re-tick at once after `AttemptsExhausted`, or a backfill idles for a whole interval (up to 86,400 s).
- **Byte rotation fires late** by the amount in finding 6; D's missed-rotation test must expect it.
- **E36-REQ-14 and `tlog_op.replacements`.** The column holds the exact replacement bodies of a sealed scrub (kind 28 and 29 replacements are record content). 36.2-B must rule whether that is "a payload in a tree-store table" and say so in the claim; `schema.rs` says "tombstones" and is only true for full-body scrubs.
- **E36-REQ-10** is proved against a `sealed_log` table in one file; the raw reader over registry segment files, and the dormancy of a started Host, are D's to prove.

## Risk Register

| # | Risk | Likelihood | Mitigation |
| --- | --- | --- | --- |
| 1 | The counter is an estimate, a few bytes per row either way | certain | disclosed; one owner, one constant |
| 2 | Hand-edited `Cargo.lock` entry | low | `--locked` builds passed |
| 3 | Two note writers drift | low | byte-equality test against `Note::sign` |
| 4 | 36.2-D needs per-window `INSERT` conflicts on rewind handled | medium | documented rule above |
