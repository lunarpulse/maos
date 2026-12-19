---
type: epic
title: "Governed workflow runtime"
parent: initiative-dsa
covers: [R1, R2]
sources:
  - _bmad-output/initiative-dsa/initiative-dsa.md
  - examples/workflows/SESSION-HANDOFF.ko.md
  - examples/workflows/README.md
after: []
refined: true
status: done
---

# Governed workflow runtime

## Description

Adopt the merged proof of local TOML workflow authoring, governed evidence handoff, and read-only candidate evaluation.

## Outcome

An operator can plan and approve a local workflow, exercise typed handoff with strict replay, and measure an unapplied candidate using explicitly bounded live inference.

## Requirements

- R1 (parent R1; PRs #24 and #25): Approve a digest-bound local topology; enforce current catalog permissions and typed, audited handoff.
- R2 (parent R1; PR #26): Compare baseline and candidate against identical labels without changing the deployment or exposing raw evidence in the comparison report.
- R3 (parent R2; PR #30): Use live inference only in `compare`; enforce exact pins and an explicit call cap; report metering and bounded outcome reasons.
- R4 (parent R2; PR #42): Abstain after the 30-second hook limit and drain in-flight work for up to 120 seconds with a valid call token; fail closed if the call does not settle.

## Done when

- The landed proof covers local execution, handoff authorization, no activation during comparison, and live call bounds.
- A delayed but settled provider response can yield an abstention and a complete comparison report; an unsettled response still fails closed.
- Operator closure records the exit evidence and remaining limitations. The imported leaves are done; this migration does not claim a separate epic retrospective.

## Boundaries

Single-host CLI, catalog-backed agents, no external effects, no kernel or ABI expansion. Runtime validates a nonblank verbatim substring, not whether it semantically supports a decision.

## References

- [Initiative](../../initiative-dsa.md)
- [Original handoff](../../../../examples/workflows/SESSION-HANDOFF.ko.md)
- [Migration evidence](../../migration-record.md#closure-crosswalk)

## Closure

Decision: 2026-12-19, the operator explicitly accepted ticket 1.5 as done and requested closure of Epic 1. All five tickets are done; the requirement evidence below, not the child count alone, supports closure.

| Requirement / exit criterion | Closure evidence |
|---|---|
| R1: approved local execution, permissions and typed handoff | PRs #24/#25 and the recorded workflow CLI/evidence checks in the [retrospective](epic-governed-workflow-runtime-retrospective.md#behavior-verification). PR #25 is the dependency gate only. |
| R2: compare without activation or raw evidence disclosure | PR #26 and the recorded comparison/isolation checks in the retrospective. |
| R3: opt-in, compare-only live calls with exact pins and a call cap | PR #30 and the recorded refusal, model-pin and accounting checks in the retrospective. |
| R4: deadline abstention, valid token through drain, fail-closed unsettled calls | [Ticket 1.5 plan](tickets/story-pin-the-call-token-lifetime-and-drain-bound-with-a-regressio-plan.md#operator-acceptance) records the committed fake-provider tests, exact minted-token check and planted regressions. [PR #75](https://github.com/lunarpulse/maos/pull/75) merged as `198962d513418a47eb4a83172deaeee236562033`. |
| Operator exit record and limitations | This closure, the [crosswalk](../../migration-record.md#closure-crosswalk), and the [retrospective closure addendum](epic-governed-workflow-runtime-retrospective.md#closure-addendum--2026-12-19). |

[Hosted discipline run 50485829599](https://github.com/lunarpulse/maos/actions/runs/50485829599) passed on PR head `f78a6422c5e1cb8353d0436613a300ee9906949c`, including `aggregate`, `workspace-test-suite`, `cargo-deny`, `macos-check` and `release-ready`.

Traceability limit: the imported plans for 1.1–1.4 do not repeat their requirement IDs, so `tickets.py trace` reports those historical plan-coverage gaps. Their leaf coverage, migration witnesses and retrospective checks provide the closure evidence above; the imported plans are not rewritten as new acceptance runs. Ticket 1.5 explicitly binds its plan to R4.

Limits remain unchanged: single-host CLI, compare-only live inference, no activation or external effects, and verbatim-substring validation rather than semantic support. The separate `multi-provider` workflow remains red with the pre-existing `TokenUsage.reasoning_tokens` compilation error; this closure does not claim all repository workflows are green. The release-only override test was compiled, not executed locally. No deployment, new model support, spend, or initiative closure is authorized.
