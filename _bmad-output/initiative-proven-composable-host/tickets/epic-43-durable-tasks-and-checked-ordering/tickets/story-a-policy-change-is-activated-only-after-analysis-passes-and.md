---
id: 13
type: story
title: "A policy change is activated only after analysis passes, and a rejection survives a restart"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R14]
okrs: [OKR-1]
invariants: [INV-5, INV-7]
context: [crates/maos-bin/src/operator_wiring.rs, crates/maos-bin/src/operator_door.rs, crates/maos-pdp/src/operator_policy.rs, docs/controls/failure-modes.toml]
after: [12]
refined: true
hitl: false
risk: high
---

# A policy change is activated only after analysis passes, and a rejection survives a restart

## Description

Activates an operator policy only after the out-of-process analysis of story 43.12 passes, and keeps a rejection across restarts. The local offline command `maos policy approve`, run by the Host's OS user over owner-only policy and matrix files, runs the analysis and records the approved snapshot (policy text, digest, matrix digest, analyser version) by atomic replacement. It is not a door verb, needs no Cedar action and starts nothing, so it enables no ordinary command; an unprovisioned Host stays unprovisioned and a Host upgraded with a configured file keeps booting from it and reports `policy_unapproved` until the command runs. Boot loads the approved snapshot, analyses a differing configured file as a candidate and, on refusal, keeps the snapshot with a typed warning. There is no live reload.

## Requirements

- **R14 (43.13; INV-5):** When an operator policy is changed, the Host shall activate it only if the out-of-process analysis passes the approved schema and property matrix, keep the previous approved snapshot otherwise, boot from the snapshot after a restart, and take its first baseline from a local offline command that enables no ordinary command.

## Acceptance from the design

- **Command.** `maos policy approve --policy <file> --matrix <file>` runs on the Host's machine as the Host's OS user over owner-only files (mode check, symlink refused, size cap as `MAX_POLICY_BYTES`), runs `policy-check` and records the snapshot. It is not a door verb, needs no Cedar action and starts no Host, so it cannot enable any ordinary command before approval.
- **Unprovisioned.** A Host with no policy file and no snapshot refuses every door command `operator_unavailable`, before and after an `approve` attempted with a bad matrix. A successful first approval records the baseline.
- **Upgrade.** A Host with a configured policy file and no snapshot keeps booting from that file as today (the operator already enabled it) and reports `policy_unapproved` until the command runs; the Host never activates a file it has not been told is approved except in this upgrade case.
- **Checks.** The analysis checks no evaluation errors, the matrix's approved forbidden authorizations and no unapproved widening against the matrix. An absent or unreadable matrix refuses any change (`matrix_missing`). A widening is an operator edit to the matrix first; the edit is audited (a metadata row naming the matrix digests, no policy text).
- **Snapshot.** The approved snapshot (text, digest, matrix digest, analyser version) is stored by the Host in its data root, mode 0600, written by temp file, fsync, atomic rename and directory fsync; killing the activation between analysis and replacement leaves the previous snapshot.
- **Refusals.** An erroring forbid, an unsupported construct, a counterexample, a timeout, an unknown solver result, an unavailable solver and a missing matrix each refuse the change, give a typed result and leave the previous snapshot active.
- **Boot.** Boot loads the snapshot, not the configured file. A configured file that differs from the snapshot is a candidate, analysed at boot; on refusal the snapshot stays active with a typed warning naming the rejection, so a rejected replacement survives a restart.
- **No live reload.** The workflow is: edit the file, run the command, restart. The door has no verb that changes the policy.
- **Boundary stated.** The gate proves only the encoded schema, properties and supported semantics; not authentication, entity completeness, policy intent or the Rust mapping. The claim rows say so.
- **Row.** `operator_policy_analysis` (`closed`; fault test `policy_gate::unavailable_solver_keeps_previous_policy`).

## Crash hooks and frozen cases

This story declares no crash-point hook and turns no frozen case green: policy cases are outside the crash fixture (the policy gate is not a graded key result). Its kill test (the activation killed between analysis and replacement) uses a test-only injection in the command, not a manifest point.

## Invariants & Boundaries

- Binding invariants: `INV-5` (fail closed), `INV-7` (no drift from the objectives)
- Must not change: Door commands: no verb is added or changed; an unprovisioned Host's refusals are exactly today's.
- Must not change: Today's boot for a Host with a configured file and no snapshot: it boots from the file.
- Must not change: The runtime evaluator and request shape (`OperatorPolicy`, `Entities::empty()`); the Host's dependency closure (no symcc, no cvc5 in `maos`).
- Must not change: The frozen fixture, the evaluator and the kernel.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req R14 (unprovisioned) | Host with no file and no snapshot; run `maos policy approve` with a bad matrix; then call each door command | Every command `operator_unavailable` before and after; the failed approve records nothing | Door tests. Planted red: let `approve` write the snapshot before analysis: a door command is enabled and the test fails |
| Req R14 (first baseline) | `maos policy approve` with a good policy and matrix | Snapshot recorded (digests, analyser version); the next boot serves it; the command itself enabled no door command | Command and boot test. Planted red: activate without the analysis: a forbidden permit is accepted and the next row fails |
| Req R14 (upgrade) | Host with a configured file and no snapshot | Boots as today and reports `policy_unapproved`; after `approve` the report clears | Boot test. Planted red: refuse to boot: the existing behaviour regresses and the test fails |
| Req R14 (approved change) | Edit the file within the matrix; approve; restart | Passes and the new snapshot is served | Test. Planted red: skip the replacement: the old policy is served and the test fails |
| Req R14 (forbidden permit) | A change that adds a forbidden permit | Counterexample (replayed through the real evaluator); the previous snapshot stays active | Test with the 43.12 tool. Planted red: activate on a counterexample: the test fails |
| Req R14 (refusals) | One input each: erroring forbid, unsupported construct, timeout, unknown solver result, unavailable solver, missing matrix | Each refuses with its typed result; previous snapshot active | Tests (the fault test `policy_gate::unavailable_solver_keeps_previous_policy` among them). Planted red: treat unavailable as pass: the test fails |
| Req R14 (restart with a rejected candidate) | A rejected change left in the configured file; restart | The Host serves the previous approved snapshot and reports the rejection | Boot test. Planted red: boot from the file: the rejected policy is live and the test fails |
| Req R14 (kill during activation) | Kill between analysis and the atomic replacement | Previous snapshot intact and complete | Fault test. Planted red: write in place: a torn snapshot and the test fails |
| Req R14 (widening) | Widen without editing the matrix; then edit the matrix and approve | The first refused (`unapproved widening`); the second passes with an audit row naming matrix digests, no policy text | Test. Planted red: accept the first: the test fails |
| Req R14 (files) | Policy file group-writable; symlinked; over the size cap | Refused before analysis | Test. Planted red: skip the mode check: the group-writable file is analysed and the test fails |
| Control | `cargo xtask check-failure-modes` | `operator_policy_analysis` is `closed` with an existing test; codes registered | Gate run. Planted red: name a missing test: the gate fails |

Verify: On an unprovisioned Host run `maos policy approve` with a bad matrix and see every door command still refused; approve a good policy and see it served after a restart; propose a forbidden permit and see a counterexample and the previous snapshot kept; leave a rejected candidate in the configured file, restart and see the previous snapshot served with the rejection reported; kill an approval mid-activation and see the previous snapshot intact.

## Code grounding

Opened in `/mnt/build/wt/e43` (branch `pch/e43`, story 43.0 built; stories 36.1, 36.2-A and 36.2-C merged, 36.2-B and 36.2-D not) on 2026-12-25. Where the story adds code the list names the file to create.

- `crates/maos-bin/src/operator_wiring.rs:35` `POLICY_FILE_ENV`, `:39` `MAX_POLICY_BYTES`, `:159-181` `from_env` and `from_policy_file` (an absent file leaves the policy unprovisioned and every command `operator_unavailable`), `:284-306` `load_policy_file` (the only reader of the configured file), `:316` `install`: boot loads the snapshot here instead.
- `crates/maos-pdp/src/operator_policy.rs:63` `new`, `:86` `load_policy` (text to policy set), `:120-153` the decision, `:155` `build_request`: unchanged runtime evaluator; the analyser input.
- `crates/maos-bin/src/operator_door.rs` (the door's command set: no policy verb is added) and `crates/maos-bin/src/main.rs` (subcommand table: no `policy` subcommand exists today; `maos policy approve` is added beside the existing offline commands such as `maos preflight`, `crates/maos-bin/src/preflight_cmd.rs`).
- The `policy-check` tool, pins and decision table of story 43.12; the Host data root helpers (`maos_home`) for the snapshot path.
- `docs/controls/failure-modes.toml` and `docs/errors/error-catalog.json`: the row and the codes (`policy_unapproved`, `policy_rejected`, refusals listed above).

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (requirements, key results, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#13-seam-c9-the-policy-gate
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (policy)

## Notes

- 2026-12-25 (built, pending the operator's confirmation): the "Must not change: today's boot for a Host with a configured file and no snapshot" row is narrowed. Such a Host still boots from the file and reports `policy_unapproved`, except for a file whose exact digest an analysis refused (`counterexample`, `unsupported_construct`; recorded by `maos policy approve`): that digest is not served after a restart, every door command is `operator_unavailable`, and the refusal and the boot notice name the ways back. The narrowing follows Main's ruling 1 on the review; it stands until the operator confirms or reverts it.
- Decision (operator, 2026-12-24): OD-5 A releases this story. A change is edit the file, run the command, restart; there is no live reload.
- Decision (operator, 2026-12-24): OD-5 A releases this story. The contract's earlier text said the baseline is provisioned through a door verb; the design replaced it with the local offline command because on an unprovisioned Host every door command is refused (`operator_wiring.rs:172-183`) and a door verb could not bootstrap itself. The command text of the entry is the ruling that stands.
- Contradiction, proposed ruling (Sofia, 2026-12-25): `contract.yaml` `engineer_decisions.policy_baseline` still says 'through a door verb'; `policy.matrix.baseline` and the design say the local command. The story follows the design and the entry; the stale contract line is the architect's to correct.
- Open assumption: the Host can read the snapshot from its data root at the point `operator_wiring::install` runs; the exact path is chosen with the Host home helpers.
- Open: where the matrix file is kept and who may widen it is the operator's; the story ships a sample matrix and its test, not a policy intent.
