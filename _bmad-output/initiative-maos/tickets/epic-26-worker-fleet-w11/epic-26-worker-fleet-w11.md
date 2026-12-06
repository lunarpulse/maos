---
type: epic
title: "Worker Fleet (W11)"
parent: initiative-maos
covers: [R4]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md"]
companions: []
after: []
risk: high
---

# Worker Fleet (W11)

## Description
Fifth and last Enterprise-Fit lane epic. Many CLI-wrapped Workers in parallel, metered, capped, crash-safe. Created by correct-course 2026-11-13 (SCP 2026-11-13, operator-approved). 4 stories keep their original keys; the archived tracker is the status authority and records all of them as backlog.

## Outcome
Declared-independent Worker sections run in parallel without dropped tasks; delegation crashes reconcile; Worker egress spend is metered; Worker workspaces are size-capped.

## Requirements
- R1 (parent R4; v6 26-1-concurrent-worker-fanout): Concurrent Worker fan-out — closes NFR-Perf-8.
- R2 (parent R4; v6 26-2-crash-safe-delegation-reconciliation): Crash-safe delegation reconciliation — closes RELEASE-HOLDS row 10.
- R3 (parent R4; v6 26-3-worker-egress-usage-metering): Worker egress usage metering — closes deferred-work "Worker CLI spend through the egress proxy does not produce cost frames"; FR73 (metering).
- R4 (parent R4; v6 26-4-worker-workspace-size-cap): Worker workspace size cap — closes RELEASE-HOLDS row 20.

## Constraints
- Epic 25 closed and the Epic 25 retrospective preflights this epic (lane rule 6).
- 26.3 takes its spend figure from 27.2 (reasoning-model adapter S2).
- ADR-046 amendment: 24.6, 26.3.
- Left out: vendor KMS backends; Worker CLI adapters beyond codex and claude; an evaluation gate at admission; a graphical console; a non-loopback operator door; messaging gateways (FR54 stays v2.5).
- Lane rules (SCP 2026-11-13 §4): adapters stay outside the kernel behind existing ports (24.3 is the only kernel-touching story); no new xtask gate; one hermetic exit per epic; each external standard pinned by version and re-read; a control is wired or labelled; each epic preflighted at the previous retrospective.
- Confidence rules 1–11 of the Epic 21 file bind and are not repeated.
- Kernel-Δ: Forecast 0.

## Done when
- Each story's original acceptance criteria hold with independent review and recorded limits.
- `cargo test -p maos-journey-test --test journey_fleet` passes. Created by 26.1 AC1; red at 1a57035e (no such target). Workers run the fixture CLI (crates/maos-bin/src/worker_cli.rs:944).
- The epic retrospective is held as a refinement session that preflights the next epic; it is not implied by story completion.

## Boundaries
Closes: NFR-Perf-8, FR73 (Worker metering). Re-owned: RELEASE-HOLDS row 10 → 26.2; deferred-work "Worker CLI spend through the egress proxy does not produce cost frames" → 26.3; RELEASE-HOLDS row 20 → 26.4. The migration changes records only; archived inputs are frozen evidence, not dispatch authority.

## References
- parent — _bmad-output/initiative-maos/initiative-maos.md, Requirements R4
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md, Stories and Dependencies
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, epic-26
- proposal — _bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md, §3–§6

## Notes
- Unknown: Epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Decision (operator 2026-11-30): 26.2 and 26.4 (RELEASE-HOLDS rows 10 and 20) are pulled forward into the next bundled release and do not wait on E25. Their preflight happens at their own refinement instead of the E25 retrospective (explicit lane-rule-6 exception). 26.1 and 26.3 still wait on E25 through their own `after`.
- Decision: ticket risk is mapped from the original size (L→high, M→medium, S–M→low); it is a migration assessment, not a source ruling.
- Decision: 26.2 and 26.4 use their story-specific verify witnesses and landing gates; `journey_fleet` remains the 26.1-owned epic exit. Refine 26.1 to cover delegation crash reconciliation and workspace quota refusal in the fleet journey.
