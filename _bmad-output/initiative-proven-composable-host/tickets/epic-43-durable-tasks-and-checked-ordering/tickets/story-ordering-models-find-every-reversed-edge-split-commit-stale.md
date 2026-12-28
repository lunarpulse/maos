---
id: 1
type: story
title: "Ordering models find every reversed edge, split commit, stale attempt and double terminal"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R2]
okrs: [OKR-7]
invariants: [INV-1, INV-8]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml, crates/maos-iac/src/adapter.rs, crates/maos-bin/src/directed_task.rs]
after: [0]
refined: true
hitl: false
risk: high
---

# Ordering models find every reversed edge, split commit, stale attempt and double terminal

## Description

Writes the ordering of a directed task down as a finite model and has a machine check it. With TLC v1.7.4 and a pinned JRE run offline from `docs/formal/`, the model keeps the store commit, the acceptance append, the marker, the enqueue, the attempt, the dispatch marker, the assignment row, the mailbox delivery, the reply, the terminal commit by attempt, the terminal append, crash, recovery without a runner, rotation with expiry, claim retirement and an independent checkpoint as separate actions. Every invariant of the contract holds, and each of the fifteen planted mutants produces a counterexample. A new `cargo xtask check-trace` validates the event order of real runs against the model's precedence table. A proof-boundary ADR says what the model, the trace check and the crash suite each prove and what none proves. Any design flaw the model exposes is settled with the architect before story 43.2 starts.

## Requirements

- **R2 (43.1; I2, AD-10):** When the finite ordering models run offline, they shall check store-before-log, acceptance row before assignment row before delivery, deliverable retries, one terminal outcome and recovery without a runner, across crashes and rotation, with an independent checkpoint action; every planted ordering fault shall produce a counterexample; a trace check shall validate the event order of real suite runs against the model's precedence table.

## Acceptance from the design

- **Tool pinned (OD-4 A, operator 2026-12-24).** TLC `tla2tools.jar` v1.7.4, SHA-256 `936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88` (the downloaded file, 2026-12-25; v1.8.0 and its digest `14609307…` were dropped because the v1.8.0 assets were re-uploaded after that digest was recorded), and a compatible JRE are obtained, their digests, licenses and export-control record are written to `docs/formal/README.md`, and the run needs no network. They are dev and CI tools only; no shipped binary links or bundles them.
- **Model.** `docs/formal/` holds the specification and its configuration. The actions are separate: client request, store commit, acceptance append, marker, enqueue, begin attempt, dispatch marker, assignment row, mailbox delivery, reply produced, terminalize by attempt, terminal append, crash, recover, rotate-and-expire, claim retirement and checkpoint. Bounds: two callers, two keys, two tasks, at most two attempts per task, two crashes, one rotation (contract `model.bounds`).
- **Invariants.** The pinned command passes all fourteen: `unique_scoped_accept`, `one_acceptance_row_per_task`, `store_commit_before_acceptance_row`, `acceptance_row_before_assignment_row`, `assignment_row_before_delivery`, `retry_attempt_is_deliverable`, `only_current_attempt_terminalizes`, `claimed_dispatch_survives_expiry`, `one_terminal_per_task`, `completed_has_stored_result`, `recovery_never_completes`, `no_delivery_after_terminal`, `checkpoint_covers_committed_rows_only`, `recovery_classifies_every_task_without_runner`.
- **Mutants.** Each of the fifteen mutants in `contract.yaml` `model.mutants` is a switch in the specification and yields a counterexample trace under the same command; a mutant that passes fails the story.
- **Independence.** A reachability run shows a state with delivery done and the checkpoint behind it; delivery never waits for a checkpoint (AD-10).
- **Transition-to-code map.** `docs/formal/transition-map.md` maps each model action to the code site that will perform it (the sites of design sections 4 to 8) and to the trace event it emits; a later story that adds a write adds its row and its emitter in the same story.
- **Trace format and check.** `xtask check-trace <trace.jsonl>` reads JSON lines `maos.task-trace.v1` (event name, task id, attempt id where one exists, monotonic sequence number) and fails, naming the first violated edge, on any event order the precedence table forbids. It accepts a synthetic good trace and rejects a reversed one for every edge. It validates only the runs it is given; it needs no Host in this story.
- **Boundary ADR.** One ADR states: safety in the modelled finite space under atomic durable commits and a single store writer; what `check-trace` adds (the order of the runs executed); what neither proves (refinement of the Rust, hardware durability, liveness, external exactly-once, a paired restore).
- **Registration.** `check-trace` is registered as the other gates are (`xtask/src/main.rs`, `xtask/gate-registry.toml`, `xtask/release-ready-required.toml`, `xtask/src/prepush.rs`, `discipline.yml`), and a CI job runs TLC offline from the pinned artifacts.
- **Design settled before 43.2.** A flaw the model exposes goes to the architect; the contract or design is revised and the story records the decision with its date before story 43.2 starts.

## Crash hooks and frozen cases

This story declares no crash-point hook and turns no frozen case (K01 to K41) green: its subject is the model, the trace check and the ADR. The frozen manifest lists no point with `hook_story` 43.1. The trace check is the consumer of the events the later hooks and emitters produce; the first real suite trace is checked from 43.2 on (architect, 2026-12-25).

## Invariants & Boundaries

- Binding invariants: `INV-1` (kernel invariants hold (I2, log before deliver)), `INV-8` (golden sets first)
- Must not change: Production code: no Host, store or log code changes; the story adds `docs/formal/`, an xtask gate, one ADR and CI wiring.
- Must not change: The frozen fixture `task-crash-v1` and `xtask/frozen-fixtures.toml`: read only.
- Must not change: The shipped binaries: TLC and the JRE never enter a Cargo dependency, a package or a release subject.
- Must not change: The kernel: `maos-kernel-core` gains no tokei line (zero forecast).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req R2 (invariants) | The pinned offline command over the specification, no network (`unshare -n` or a `--network=none` container) | All fourteen invariants hold; TLC prints the explored state count and exits 0 | CI job and a local run. Planted red: weaken one invariant (drop `no_delivery_after_terminal`): the mutant that depends on it stops producing a counterexample and the mutant check fails |
| Req R2 (mutants) | Run each of the fifteen mutants under the same command | Each yields a counterexample trace naming the violated invariant; the run records trace length | Script that loops over `model.mutants`. Planted red: a sixteenth mutant that changes nothing: it passes and the script fails it |
| Req R2 (reversed edges) | The mutants `assignment_before_acceptance_row`, `acceptance_row_before_store_commit`, `delivery_before_assignment_row` and `split_key_and_task_commit` | Each reversed edge fails its own invariant | Subset of the mutant run. Planted red: swap an edge in the specification back: the counterexample disappears and the subset fails |
| Req R2 (stale attempt, double terminal) | Mutants `stale_attempt_terminalizes`, `two_terminal_writers`, `retry_reuses_task_id_as_frame_id` | Counterexamples show a second terminal, a stale terminal, an undeliverable retry | Same run. Planted red: guard the terminal on state only: `stale_attempt_terminalizes` is no longer found and the check fails |
| Req R2 (independence of the checkpoint) | Reachability run for delivery done with the checkpoint behind | TLC reports the state reachable | Run with an invariant that says the opposite. Planted red: add a delivery guard on the checkpoint: the state is unreachable and the run fails |
| Req R2 (trace check) | `cargo xtask check-trace` over a synthetic good trace and one trace per forbidden edge (reversed order of each pair the precedence table lists) | The good trace passes; each reversed one fails naming its edge and sequence number; an unknown event, a missing attempt id and a non-increasing sequence are refused | Unit tests of the gate. Planted red: drop one row of the precedence table: its reversed trace passes and the test fails |
| Req R2 (map) | Compare `docs/formal/transition-map.md` with the model's action list | Every action has a code site and an event name; no event name appears twice | Script. Planted red: delete a row: the script fails |
| Req R2 (offline, pinned) | Replace the jar with a file of another digest; run with the network blocked | The run refuses a digest mismatch; with the right jar it needs no network | Script. Planted red: skip the digest check: the wrong jar runs and the test fails |
| Boundary ADR | Read the ADR | It lists what the model, the trace check and the crash suite prove and the six exclusions of `model.exclusions` | Reading, then a text test for the exclusion list. Planted red: delete one exclusion: the text test fails |

Verify: Run the pinned TLC command offline over `docs/formal/` and see every invariant hold; run the mutant script and see one counterexample per mutant; run `cargo xtask check-trace` on the synthetic good trace (passes) and on a reversed one (fails naming the edge); read the ADR's list of what is not proved.

## Code grounding

Opened in `/mnt/build/wt/e43` (branch `pch/e43`, HEAD `9abd128b`, story 43.0 built) on 2026-12-25. Where the story adds code the list names the file to create.

- `xtask/src/main.rs:565` `check-fixture-frozen` and `:574` `check-log-openers` (the `#[command(name = ...)]` pattern for a new gate), `xtask/gate-registry.toml:72-80`, `xtask/release-ready-required.toml:134-135`, `xtask/src/prepush.rs:41-42` (gate to watched file), `.github/workflows/discipline.yml:130-131`, `:222-230` (outputs and steps of `xtask-gates`): where `check-trace` is registered. The story also adds a CI job for TLC; `xtask/release-ready-required.toml` lists required jobs.
- `crates/maos-iac/src/adapter.rs:1209` the router's `FrameRowWrite::Written` branch (delivery only after the row write), `:743` `deliver_typed`, `:815` `deliver_typed_inner`, `:1178` and `:1710` `drr.submit_correlated`: the assignment-row-before-delivery edge the model's action `assignment_row` and `mailbox_delivery` stand for.
- `crates/maos-iac/src/adapter/mailbox.rs:280-300` `validate` (a reply whose correlation is another attempt's is refused): the wire half of `only_current_attempt_terminalizes`.
- `crates/maos-bin/src/directed_task.rs:1012` `pump`, `:1128` `finish`, `:1299` `write_row`, `:1312` `write_accepted`, `:1506` `read_back`, `crates/maos-bin/src/installed_spirits.rs:497` `run_turn`, `crates/maos-bin/src/native_task.rs:299` `MiraRunner`: the code the transition map names (today's single terminal path and the replay of a reply row by `read_back`, which the mutants `recovery_completes_from_reply_row` and `two_terminal_writers` stand for).
- `crates/maos-iac/src/adapter/transparency_log/rotation.rs` (segment expiry deletes `transparency_log_sealed_ids`) and `crates/maos-tlog/src/cycle.rs` `publish_head`: the rotation and checkpoint actions and the mutants `claim_deleted_at_expiry` and `checkpoint_covers_uncommitted_row`.
- `crates/maos-eval/src/task_crash/kill.rs` `announce` (`crash-point <name>`): the line a hook prints, the first event source `check-trace` can read once hooks exist (43.2 onward).
- `docs/adr/index.md` and `docs/adr/ADR-078-kernel-outbound-sites-are-named-not-scanned.md` (last number in this tree): the ADR's home and form. New: `docs/formal/` (specification, config, README, `transition-map.md`), `xtask/src/check_trace.rs`.
- Environment: no `java` is on this workstation (`which java` returned nothing on 2026-12-25), so the JRE is a real new tool for the machine and the CI image, not something already present.

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (requirements, key results, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#12-seam-c8-ordering-models
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (model)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-9, AD-10)
- tool — https://api.github.com/repos/tlaplus/tlaplus/releases/tags/v1.7.4 (read 2026-12-25)

## Notes

- Decision (operator, 2026-12-24): OD-4 A approves TLC and a Java runtime for this story only. The assignment row and the mailbox delivery are separate model actions, and each reversed edge is a mutant. A refusal of OD-4 does not waive the PRD's model-checking requirement; another checker must be ruled before this story.
- Decision (architect, 2026-12-25, agent WinstonE43): the ADR number is the next free number at merge, noting that E36's design reserves ADR-079 onward; the trace format is JSONL `maos.task-trace.v1` defined here; each story that adds a write adds its emitter and a transition-to-code row; the check on a real suite trace starts at 43.2.
- Open assumption: JRE version, license and an air-gapped CI image are unverified until this story runs; the plan checkpoint holds until they are recorded. A refusal of OD-4 would not waive the PRD's model-checking requirement; it was decided A.
- Assumption: TLC v1.7.4 can check the stated bounds in CI time. If the state space is too large the story reports the size and asks the architect for a tighter bound; it does not widen the checker's own limits silently.
- Contract detail to confirm at pickup: the contract lists thirteen mutants in the prose of the design and fifteen in `model.mutants`; this story uses the fifteen of the contract (the epic entry's verify list also counts fifteen).
