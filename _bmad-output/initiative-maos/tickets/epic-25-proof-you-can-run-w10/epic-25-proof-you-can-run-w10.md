---
type: epic
title: "Proof You Can Run (W10)"
parent: initiative-maos
covers: [R3]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-25-proof-you-can-run-w10.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md"]
companions: []
after: [epic-24-multi-operator-control-plane-w9]
risk: high
---

# Proof You Can Run (W10)

## Description
Fourth Enterprise-Fit lane epic. A buyer verifies the guarantees on their own install and reads a control map. Created by correct-course 2026-11-13 (SCP 2026-11-13, operator-approved). 2 stories keep their original keys; the archived tracker is the status authority and records all of them as backlog.

## Outcome
An installed Host verifies its own guarantees offline and writes a signed report; every control-map row cites an invariant or gate and an evidence command.

## Requirements
- R1 (parent R3; v6 25-1-maos-verify): maos verify — closes FR75.
- R2 (parent R3; v6 25-2-control-map): Control map — closes NFR-Comp-6.

## Constraints
- Epic 24 closed and the Epic 24 retrospective preflights this epic (lane rule 6).
- External prerequisite: 21-10-invariant-ledger-proofs supplies the callable predicates 25.1 runs. It is outside this initiative; its archived status is not proof the predicates are callable at the base 25.1 starts from.
- Lane rules (SCP 2026-11-13 §4): adapters stay outside the kernel behind existing ports (24.3 is the only kernel-touching story); no new xtask gate; one hermetic exit per epic; each external standard pinned by version and re-read; a control is wired or labelled; each epic preflighted at the previous retrospective.
- Confidence rules 1–11 of the Epic 21 file bind and are not repeated.
- Kernel-Δ: Forecast 0 (lane rule 1).

## Done when
- Each story's original acceptance criteria hold with independent review and recorded limits.
- `maos verify --offline` passes. Created by 25.1 AC1; red at 1a57035e (no top-level verify verb, crates/maos-bin/src/verbs.rs:92-140). check-exit-commands reads the verb as owed by the open story named on the line.
- The epic retrospective is held as a refinement session that preflights the next epic; it is not implied by story completion.

## Boundaries
Closes: FR75, NFR-Comp-6. The migration changes records only; archived inputs are frozen evidence, not dispatch authority.

## References
- parent — _bmad-output/initiative-maos/initiative-maos.md, Requirements R3
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-25-proof-you-can-run-w10.md, Stories and Dependencies
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, epic-25
- proposal — _bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md, §3–§6

## Notes
- Unknown: Global migration hold; epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Decision: ticket risk is mapped from the original size (L→high, M→medium, S–M→low); it is a migration assessment, not a source ruling.
