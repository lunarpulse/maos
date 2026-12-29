---
id: 8
type: story
title: "The A2A real case runs from outside and leaves a bundle whose words are recomputed from its rows"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-09]
okrs: [OKR-3, OKR-2]
invariants: [INV-4, INV-6, INV-7, INV-8, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/asks/entry-38.11.md, crates/maos-eval/fixtures/real-case-v2, tools/verify-evidence/verify.py, crates/maos-journey-test/tests, RELEASE-HOLDS.md, docs/controls/failure-modes.toml]
after: [2, 4, '36.3', '38.10', '38.11', '43.9']
refined: false
hitl: true
risk: high
---

# The A2A real case runs from outside and leaves a bundle whose words are recomputed from its rows

## Description

The first commit of this story is the fixture `real-case-v2` (Case 1 with its variants 1a and 1b, and Case 3) and its frozen row, after E38's freeze and 38.11. Run Case 1 against Docker Agent v1.174.0 as E38 hosts it with the a2a-sdk (OD-4 A): the caller verifies the Host's card under an out-of-band pin; the task completes; variant 1a kills the Host after the store accept commit and before any dispatch row and a same-`messageId` retry reads the one task; variant 1b kills it after a dispatch row and the task reads FAILED `interrupted_effect_unknown` with `retry: unknown`, the same-key retry returns the same word, and the backend shows each expected effect at most once. Case 3 shows a policy-denied effect and an over-budget refusal during a completing task. Export an E36 bundle, verify it with `tools/verify-evidence/verify.py`, then run `tools/verify-reach/verify_reach.py` (standard library only), the join J1 to J7 of the design, over the bundle, the callers' transcripts and the exported `table.json`. Add the RELEASE-HOLDS rows and boundaries and the control row `reach_case_join`; record the candidate OKR-3 case for E40.

## Requirements

- **E39-REQ-09a — The fixture first:** The first commit of the story shall be `real-case-v2` (Case 1 with variants 1a and 1b, and Case 3) and its frozen row, after E38's freeze and 38.11.
- **E39-REQ-09b — Case 1:** An independent a2a-sdk caller shall verify the Host's card under an out-of-band pin, send a task to Docker Agent v1.174.0 and read `WORKING` then `COMPLETED` with the corpus's answer; variant 1a kills the Host after the store accept commit and before any dispatch row; variant 1b kills it after a dispatch row and before the answer.
- **E39-REQ-09c — Retries:** In both variants a same-key retry shall return the one task; in 1b the word shall be `FAILED interrupted_effect_unknown` with `retry: unknown` (or E43's declared re-run) and the backend shall show each expected effect at most once and no second dispatch row.
- **E39-REQ-09d — Case 3:** A policy-denied effect and an over-budget refusal shall occur during a completing task; the bundle shall show them decided and never dispatched.
- **E39-REQ-09e — The bundle and the join:** The E36 verifier shall accept the exported bundle and `tools/verify-reach/verify_reach.py` shall pass J1 to J7, recomputing the words from rows with the exported `table.json`.
- **E39-REQ-09f — No rows per poll:** Ten pollers at 10 Hz for 60 s shall add no row.

## Acceptance from the design

- Kill points are named by row names in the record: variant 1a after `task.<id>:accepted` and before the first dispatch row; variant 1b after the first dispatch row and before the terminal commit.
- The record states which of the two card verifiers verified each card, the SDK's version and hash, and the Host's key id.
- RELEASE-HOLDS rows and boundaries of `contract.yaml` `claims_and_boundaries` are added; the five feature shapes compile; `cargo xtask check-failure-modes` passes.

## Invariants & Boundaries

- Binding invariants: `INV-4`, `INV-6`, `INV-7`, `INV-8`, `INV-11`.
- Must not change: the kernel (ledger 0), E36's and E43's frozen bytes, the operator door, the outcome of any terminal task.
- Every control row this story adds goes into `docs/controls/failure-modes.toml` in this story, closed, with its fault test and its planted red.

## Verification

The E36 verifier accepts the bundle; the join passes J1 to J7 on the clean run and fails by name on each planted case: a transcript terminal word that differs from the recomputed word; an INPUT_REQUIRED or blocked SUBMITTED word with no halt or hold raise row; a transcript path that leaves a terminal word; a card key id the caller did not verify; an extra dispatch row for the retried task; a text marker, token or idempotency key in a row; an operation row with no task id and attempt id, a completed task lacking decided, dispatched or settled rows for an expected effect, or a refused effect with a dispatched row. Ten pollers at 10 Hz for 60 s add no row. The five feature shapes compile (the faces are absent from `air-gap`), `cargo xtask check-failure-modes` passes with every E39 row, E36's and E43's journeys stay green. The record states which of the two implementations verified each card, the SDK's version and hash, and the kill points by row names.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#13-the-okr-3-case-and-its-evidence
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (case, evidence_join, measurement, claims_and_boundaries)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (evidence_bundle)
- tool — https://pypi.org/project/a2a-sdk/ (1.4.1, Apache-2.0, read 2026-12-25)
- tool — https://github.com/docker/docker-agent/releases/tag/v1.174.0 (read 2026-12-25)

## Notes

- Also depends on 38.11 (the directed-task runner, moved from E39's v1.0.0 39.7; E38 took it). Decided by the operator, 2026-12-25: OD-4 A, OD-5 A. This is the release journey and the Passable case; it needs the A2A lane only and never waits for MCP. The kill points are named so 'each effect once' is not the trivial case (review finding 7). The user judge's name is recorded by E40 (PRD OQ-14); this story grades nothing. No spend: E38's backend scripts the model turns.
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#17-stories-and-lanes
- Observed 2026-12-29 (story 39.0, a2a-sdk 1.4.1): the SDK client accepts a card with `securitySchemes` and no `securityRequirements`, but its `AuthInterceptor` then attaches no credential. Under OD-3 B the outside caller of the case must set the `Authorization` header itself.
