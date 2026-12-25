---
type: epic
title: "Measured oversight: halt and stop"
parent: initiative-proven-composable-host
covers: [R8]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
refined: false
risk: high
---

# Measured oversight: halt and stop

## Description

The operator has numbers for halting and stopping. This is E42 in the PRD's epic map; its saved notes there seed its refinement.

## Outcome

The operator has numbers for halting and stopping.

## Done when

- OKR-5 reads Passable or better: halt precision and recall are published for one Spirit on a golden set declared in advance, with the over-halting rate on solvable tasks published beside them; OKR-6 reads Passable or better: the measured end-to-end stop P99 is published beside its declared bound.
- Every control in the failure-mode table at this epic's exit has its declared failure mode proven by fault injection; a control added later is proven by the epic that adds it (spine AD-11).
- This epic's kernel ledger nets to zero at its exit (spine AD-1).

## Boundaries

- Carrying a halt to remote callers belongs to E39.
- Task durability belongs to E43.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R8)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, section Epic map (E42)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-1, AD-11, AD-12, AD-13)

## Notes

- Open question (not decided for the operator; the [design](arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#3-operator-decisions), v1.1.0 after the independent review FableAnchor, has options, evidence and both recommendations for each): OD-1 which benchmark carries OKR-5, which Spirit is the reference, how many cases, which quotas and who labels (PRD OQ-5); OD-2 how OKR-5 and OKR-6 are graded, on which machine, with which declared stop bound (PRD OQ-4); OD-3 what an unresolved halt stops; OD-4 what counts as a further effect after a stop; OD-5 spend approval for the recorded halt run; OD-6 how far "every control proven by fault injection" reaches. Whether the 100 ms band is reachable (spine SQ-1) is not a decision: story 42.2 measures it first.
- Source conflict: the PRD (OKR-5 "today", line 73) and the spine (line 181) say only one Spirit can raise a halt; five Spirits carry an `[epistemic_policy]` (`spirits/butler/manifest.toml:81`, `mira` `:86`, `researcher` `:118`, `orchestrator` `:47`, `hello-spirit` `:37`), and `maos eval halt` already scores three classes on 30-row sets. The sets cannot carry OKR-5 (the Butler precision went from 0.652 to 1.0 on the same 30 rows, the Orchestrator cassette is a hand-authored seed, and the Butler result file is outside git), so the design builds a new frozen set rather than reading those figures. The PRD's "today" cell should be amended; this Note records it and does not do it.
- Source conflict (settled in `tickets/tickets.toml`, 2026-12-25): the top-level entry gave epic 42 the dependency on epic 39 "for the benchmark: a halt visible to remote callers". The halt score does not need a remote face; only the release journey does (42.9, after 39.2). The entry now says so and also declares epic 36 (36.2B, 36.2B2 and 36.3, the operations a stop is injected behind, used by 42.6) and epic 38 (38.9, the foreign-run hooks, used by 42.7); the ticket-level `after` ids are in the stories.
- Source conflict: the epic says "the failure-mode table at this epic's exit"; the main-line table has 8 control rows and none lists a fault-injection test, and the checker accepts an empty list (`xtask/src/check_failure_modes.rs:75`, `:666-668`). Seven of the fifteen control families AD-11 names have no row anywhere. OD-6 asks whether this epic adds the five that no other epic owns.
- Decision (architect, 2026-12-25; not an operator ruling): the claim for OKR-5 comes only from a first run of a frozen test split on a live record, published with its 95% interval, the confusion table and the over-halting rate; the three existing corpora stay as regression sets that always publish `claim: false`.
- Decision (architect, 2026-12-25; not an operator ruling): a stop is one host-side sequence in `maos-bin` over a Spirit's whole tree. It writes a durable intent first (the existing quarantine hold, so a stop survives a restart), kills the whole tree (container, cgroup or process group, never the direct child only), and reports `effective` only when the tree and the target's tasks are confirmed and the after-stop list is empty; without a pidfd or a tree primitive it is `incomplete`. The OKR-6 figure is a measured P99 from a harness outside the Host with unmediated effects, at least 299 stops per cell and a pre-declared extension, beside the declared sum of the step budgets. The kernel delta is forecast at 0 except one line in `base_command` that carries its own ledger entry.
- Decision (architect, 2026-12-25; not an operator ruling): the OKR-5 band is read on Butler's model-driven stratum, because its calendar-conflict halts are arithmetic; the claim is the first repeat of the first test run, and the test split is held as a digest commitment until the recorded run publishes it.
- Decision (architect, 2026-12-25; not an operator ruling): the epic is cut into ten stories, 42.0 to 42.9, table order is build order; the PRD sizes it at about 10. The review's twelve are merged in two places (the scorer with the recorded run, the gate with the five ruled rows). The stop scenarios (42.0) wait on no decision; the halt set (42.1) waits on OD-1.
- Finding, outside this epic: a Worker's grandchild survives a kill or an unload on the native tiers (T0 to T2); the smallest fix and a ready ticket text are in `asks/bug-worker-grandchild-survives-kill.md`.
- Ask to Epic 43: `asks/ask-e43-stop-reasons.md` (one additive stop reason, the use of its single terminal rule, and that its retry recheck reads the stop's hold). Ask to Epic 35: `asks/ask-e35-fault-injection-retrofit.md` (the eight main-line rows have no fault-injection test).
