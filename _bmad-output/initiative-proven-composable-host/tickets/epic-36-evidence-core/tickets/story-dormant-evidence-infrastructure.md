---
id: '2A'
type: story
title: "Dormant evidence infrastructure"
parent: epic-36-evidence-core
covers: [E36-REQ-10, E36-REQ-14, E36-REQ-32, E36-REQ-137, E36-REQ-164, E36-REQ-168, E36-REQ-202]
invariants: [INV-4, INV-6, INV-7, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md, crates/maos-iac/src/adapter/transparency_log.rs, crates/maos-iac/src/adapter/transparency_log/rotation.rs, crates/maos-audit/src/segment.rs, docs/controls/failure-modes.toml]
after: [0, '35.1']
refined: true
hitl: false
risk: medium
---

# Dormant evidence infrastructure

## Description

Adds the tree crate, table definitions, cycle code, signer trait and the one log-connection opener with a gate that freezes today's call sites, none of it wired into a running Host. After this story alone no evidence head exists and the append path is untouched.

## Requirements

- **E36-REQ-10 — One sequence across rotation:** The Host shall cover rows in sealed segments and in the live log as one ordered sequence by insertion id.
- **E36-REQ-14 — No payload in a checkpoint:** The Host shall write no task text and no payload into a checkpoint or a tree-store table.
- **E36-REQ-32 — Producer and verifier agree:** WHEN CI runs, the Host's checkpoint producer shall reproduce the fixture's checkpoint bytes.
- **E36-REQ-137 — Size is the leaf count:** The checkpoint size shall be the leaf count, never an insertion id.
- **E36-REQ-164 — Rotation trigger:** The Host shall not count evidence tables toward the rotation byte trigger.
- **E36-REQ-168 — REAL leaf encoding:** The leaf shall hash a SQLite REAL value in a log row as its 8-byte IEEE-754 big-endian bit pattern.
- **E36-REQ-202 — Raw commitment bytes:** The payload commitment shall be 32 raw bytes with no tag or length.

## Acceptance from the design

- After this story alone, a Host shall hold no `tlog_state` table, no signer state file, no cycle task, no trigger and no advertised head.
- After this story alone, ordinary rotation, scrub and expiry shall behave exactly as before.
- The story's claim shall read "no evidence head issued", never "offline verification passes".
- The temporary gate shall permit only the inventoried existing call sites and shall reject any new outside call; it shall not claim to prove E36-REQ-155 or E36-REQ-156.
- The crate shall reproduce the note bytes and leaf bytes of the fixture that story 36.0 committed, in a Rust unit test.
- The story shall add the new crate to the workspace count that `check-workspace-count` reads.
- A backfill window shall start at least 200 ms after the previous one ended, proved with an injected clock, and a backfill shall resume through `tlog_state.backfill_target_id`.

## Invariants & Boundaries

- Binding invariants: `INV-1` (kernel invariants hold (I2, log before deliver)), `INV-4` (verifiable offline), `INV-6` (no gaps in implementation), `INV-7` (no drift from the objectives), `INV-11` (payloads out of the signed log)
- Must not change: Host behaviour: nothing is created in a Host and nothing starts; the log stays exactly as before.
- Must not change: The kernel: `maos-kernel-core` gains no tokei line (zero forecast).
- Must not change: The fixture: the producer reproduces it and never edits it.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E36-REQ-32, E36-REQ-168, E36-REQ-202 | Rust unit test over the fixture's rows, including a REAL value and the raw commitment | Note bytes and leaf bytes equal the fixture's; REAL hashes as its 8-byte big-endian bit pattern; the commitment is 32 raw bytes with no tag or length | `cargo test -p maos-tlog` |
| E36-REQ-10, E36-REQ-137 | Rows across a sealed segment and the live log; ids 1 to 100 gone, id 101 live | One sequence ordered by insertion id; the head size is the leaf count (2) | Crate unit test |
| E36-REQ-14 | Inspect the table definitions and any checkpoint write | No task text and no payload in a checkpoint or tree-store table | Schema test over the definitions |
| Temporary gate | Plant a new `Connection::open` of a log or segment path outside the opener | `cargo xtask check-log-openers` permits only the inventoried existing call sites and fails the planted new call, naming the file and function; it does not prove E36-REQ-155 or E36-REQ-156, which story 36.2B proves | Planted-edit negative run |
| E36-REQ-164 | Dormant store counters over a database with large evidence tables | `rotation_due` does not count evidence tables toward the byte trigger | Unit test on the counter |
| Dormancy | Start the Host, rotate, scrub and expire | No `tlog_state`, signer file, cycle task, trigger or head; behaviour as before | Dormancy test |

Verify: Run `cargo test -p maos-tlog` and see the fixture's note and leaf bytes reproduced; start a Host on a throw-away data root, rotate, scrub and expire, and see no `tlog_state` table, no `tlog-signer.state` file and no advertised head; plant an unlisted `Connection::open` and see `cargo xtask check-log-openers` fail.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/epic-36-evidence-core.md, sections Requirements, Constraints, Operator decisions
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-1--what-a-leaf-commits-to-ad-25 (C-1, AD-25)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-2--tree-store-cycle-backfill-and-append-path-cost-ad-26 (C-2, AD-26)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-10--mutation-protocol-erasure-hardening-and-publication-ad-35 (C-10, AD-35)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#codebase-grounding (codebase grounding)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#story-acceptance (per-story acceptance table)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (leaf_and_tree, tree_store, writer_interlock)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#story-map (story map and order)

## Notes

- Name in the PRD and the design: story 36.2-A.
- Decision (Sofia, 2026-12-23, after independent check TREE-2): E36-REQ-155 and E36-REQ-156 move to story 36.2B, because a gate that only freezes today's call sites cannot prove that every log and segment connection sets `secure_delete`. This story builds the opener and a temporary gate that permits only the inventoried existing call sites and rejects any new outside call; 36.2B migrates all existing call sites, removes the exemptions and proves both requirements. The Host is not wired here.
- Decision (operator, 2026-12-24): OD-15 A: backfill windows start at least 200 ms after the previous window ended (17M rows about an hour, 56M about four hours); steady catch-up stays 20 ms; the figures hold for the measured machine and load only; 36.2-D re-measures on the real implementation with the committed rule and a failure there stops that story.
- Design v1.5.0 (2026-12-24): backfill pace is tested with an injected clock (a window starts at least 200 ms after the previous one ended) and a backfill resumes through `tlog_state.backfill_target_id`.
- Assumption: this story starts only if the append-cost spike in 36.0 passed; a failed spike stops it until the design is revised.
- Assumption: adding the crate requires updating the declared member count read by `check-workspace-count` in the same story.
- Assumption: this story confirms an existing file-lock helper in the workspace, else adds a small one in `maos-persistence` (design, section Stack); the locks themselves are used from 36.2-B on.
- The design's shared-file rule applies: new code goes in new modules; `subcommands.rs`, `transparency_log.rs` and `rotation.rs` take dispatch and hooks only.
