---
type: epic
title: "Worker Fleet (W11)"
parent: initiative-maos
covers: [R4]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md"]
companions: []
after: []
risk: high
status: done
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
- Lane rules (SCP 2026-11-13 §4): adapters stay outside the kernel behind existing ports; 24.3 and the narrowly scoped 25.3 T3 create fix are kernel changes; no new xtask gate; one hermetic exit per epic; each external standard pinned by version and re-read; a control is wired or labelled; each epic preflighted at the previous retrospective.
- Confidence rules 1–11 of the Epic 21 file bind and are not repeated.
- Kernel-Δ: forecast 0 for all four stories; 22,919 tokei, 81 below the 23,000 alarm. Estimated maos-bin production growth: 26.1 +180–350, 26.2 +250–600, 26.3 +200–450, 26.4 +100–250 lines.

## Done when
- Each story's original acceptance criteria hold with independent review and recorded limits.
- `cargo test -p maos-journey-test --test journey_fleet` passes. Created by 26.1 AC1; red at 1a57035e (no such target). Workers run the fixture CLI (`crates/maos-bin/src/worker_cli.rs:943–944`); the topology Worker is at `crates/maos-bin/src/main.rs:6479`.
- The epic retrospective is held as a refinement session that preflights the next epic; it is not implied by story completion.

## Boundaries
Closes: NFR-Perf-8, FR73 (Worker metering). Re-owned: RELEASE-HOLDS row 10 → 26.2; deferred-work "Worker CLI spend through the egress proxy does not produce cost frames" → 26.3; RELEASE-HOLDS row 20 → 26.4. The migration changes records only; archived inputs are frozen evidence, not dispatch authority.

## References
- parent — _bmad-output/initiative-maos/initiative-maos.md, Requirements R4
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md, Stories and Dependencies
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, epic-26
- proposal — _bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md, §3–§6

## Notes
- Refinement remeasured cites at `8233ef9d56`: live delegation hold `RELEASE-HOLDS.md:90` (archive `:91`); live Worker workspace hold `RELEASE-HOLDS.md:100` (archive `:101`); Worker CLI spend `_bmad-output/implementation-artifacts/deferred-work.md:1519` (archive `:1543`).
- **Closure (2026-12-10):** Epic 26 stories 26.1-26.4 are done by operator standing delegation after a lenient subagent risk check (26.1 DONE-WITH-RISK, 26.2 DONE-WITH-RISK, 26.3 initially NOT-OK on two points then fixed/recorded: unlisted provider routes now write a typed `route_unmetered` unknown row; crash-before-observer-finish accepted as residual with revisit trigger write-ahead attempt journal story; 26.4 DONE-WITH-RISK), at the level of local candidate implementation and recorded local evidence; residuals in the [retrospective register](epic-26-worker-fleet-w11-retrospective.md#residual-register) are accepted for carry-forward. Live Worker overlap (26.1), crash cuts (26.2), egress live legs (26.3) and quota witnesses (26.4) were NOT demonstrated: this host has no signed-T3/XFS substrate and they skip; RELEASE-HOLDS rows 10 (26.2) and 20 (26.4) stay OPEN. The epic hermetic exit `cargo test -p maos-journey-test --test journey_fleet` passes with live legs skipping (hermetic witnesses green). Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.
- **Integrated verification:** See the [integrated evidence](epic-26-worker-fleet-w11-retrospective.md#epic-summary-and-evidence-inventory) for candidate `bmad/e26-integration`, clean workspace check, seven passing xtask gates, unchanged kernel measurement, baseline test failures and the absence of hosted CI.
- Decision (operator 2026-11-30): 26.2 and 26.4 (RELEASE-HOLDS rows 10 and 20) are pulled forward into the next bundled release and do not wait on E25. Their own plans supply their specific preflights (explicit lane-rule-6 exception). E25 closure is recorded for 26.1 and 26.3.
- Decision: ticket risk is mapped from the original size (L→high, M→medium, S–M→low); it is a migration assessment, not a source ruling.

## Preflight (Epic 25 outgoing)

**Scope and gate.** Epic 25 was closed by operator delegation on 2026-12-10 at the level of local candidate implementation and recorded local evidence, with residuals carried in its [retrospective register](../epic-25-proof-you-can-run-w10/epic-25-proof-you-can-run-w10-retrospective.md#residual-register). The declared no-skip `maos verify --offline` exit has not been demonstrated: on this host missing T3 enforcement is reported SKIPPED with a nonzero exit unless explicitly allowed; revisit when a provisioned confined T3 host is available. This handoff is not release authorization. Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

**Integrated verification:** Candidate branch `bmad/e24-integration` at `8101ab1624` (plus docs commit that follows); `cargo check --workspace --all-targets` clean; full `cargo test -p maos-bin --no-fail-fast` after fixture rebuild red only on known pre-existing `spawned_scope_17_3c` (7 failed) and `wasm_skill_authoring_20_8` (1 failed); `-p maos-kernel-core` all green; `verify_25_1` 9 passed, 1 ignored; `control_map_25` 1 passed; T3 argv tests pass; gates check-ticket-tree/env-contract/test-cost/dependency-closure/kernel-baseline/kloc-check/service-boundary pass; kernel 22,919 tokei (alarm 23,000, ceiling 24,000; 81 headroom). Hosted CI not run, deferred to release. No-skip `maos verify --offline` exit not demonstrated on this host: provisioned confined T3 substrate needed (residual). `done` requires a human and the qualifier text in the Epic 25 file / Epic 24 closure style.

**Dependencies and claim boundaries.** [24.1](../epic-24-multi-operator-control-plane-w9/tickets/story-operator-principal-and-door-authz-plan.md) supplies operator principal × verb × target authorization; [24.5](../epic-24-multi-operator-control-plane-w9/tickets/story-per-spirit-pdp-subjects-plan.md) supplies governed per-Spirit PDP subjects; [24.6](../epic-24-multi-operator-control-plane-w9/tickets/story-budgets-as-policy-plan.md) supplies budget policy and reservation accounting. Preserve those identities and authorization boundaries in fleet work: 24.5's demonstrated door producer is human-only and production operator attribute allowlists are not provisioned; 24.6 does not cross-check kernel cost frames against its ledger and its overshoot bound assumes an honest provider. Do not claim billing reconciliation from these mechanisms.

[25.1](../epic-25-proof-you-can-run-w10/tickets/story-maos-verify-plan.md#implementation-notes) supplies `maos verify` and binds its I9 scan record to the kernel baseline `set_hash`: any pin move requires a fresh scan, record update and manifest re-pin. Its round-1 review rejected eleven blocking findings, fixed at `100a77ba`; the delta review rejected six, fixed in round 2, exhausting the correction cap. Its offline witness observes proxy traffic only and may omit enforcement; a no-skip exit needs a provisioned confined T3 substrate, while the probe pin row and release packaging of `verify-assets` remain outstanding. Lock absence is recognized by kernel error text. [25.3](../epic-25-proof-you-can-run-w10/tickets/story-t3-offline-image-create-plan.md#implementation-notes) adds `--pull=never` to shared T3 create and re-binds I9; Full review approved. Its scope is T3-specific, not other direct creates in the impostor fixture or CI image checks; no live Docker witness exists and the test does not assert the flag immediately follows `create`. Preserve these limits when fleet execution or verification relies on T3.

[25.2](../epic-25-proof-you-can-run-w10/tickets/story-control-map-plan.md#implementation-notes) was unblocked on 2026-12-09 with `mapped; primary text not verified locally` labels; its Light review rejected three findings, since fixed. Clause locators and AIUC-1 candidate E015 remain unverified; fleet documentation must not turn the map into a verified compliance claim.

**Kernel budget.** The integrated measurement is 22,919 tokei, including 25.3's +1, against the unchanged 23,000 alarm and 24,000 ceiling: **81 lines to alarm**. E26 forecasts zero kernel growth; its plans must keep changes outside the kernel where possible and measure any kernel change against this headroom. Stop for an operator ruling before crossing the alarm; no ceiling waiver is implied. D-P-08 remains open. Re-bind I9 whenever the kernel pin moves, even below the alarm.

### Story readiness

All four plans are `ready-for-dev`; readiness is not implementation or evidence of a passing exit. The 26.3 directed dependency on 26.1 still governs dispatch.

| Story | Verdict | Work and carry-forward |
|---|---|---|
| [26.1 — concurrent fan-out](tickets/story-concurrent-worker-fanout.md) | **ready-for-dev**; E25 closure recorded | Create `journey_fleet` in AC1; preserve per-Spirit identity, authorization and budget attribution across concurrent Workers. Do not treat the absent historical exit as green. |
| [26.2 — crash-safe reconciliation](tickets/story-crash-safe-delegation-reconciliation.md) | **ready-for-dev**; pulled forward with its own preflight | E25 wait was expressly excepted. Address durable attribution and replay boundaries; 24.5's receiver-restart replay limit must not be assumed closed. |
| [26.3 — egress metering](tickets/story-worker-egress-usage-metering.md) | **ready-for-dev**; E25 closure recorded; after 26.1 | [27.2](../epic-27-reasoning-model-adapter/tickets/story-provider-usage-fixes-plan.md) is locally done under its recorded ruling, not proof of billing reconciliation. Preserve unknown usage, per-Worker attribution and the 24.6 ledger/frame and provider-ceiling limits. |
| [26.4 — workspace cap](tickets/story-worker-workspace-size-cap.md) | **ready-for-dev**; pulled forward with its own preflight | E25 wait was expressly excepted. Apply RELEASE-HOLDS row 20 and its proven-red vector; preserve T3 no-pull scope and kernel budget. |

### Dispatch-ready ordering

- Dispatch 26.2 and 26.4 with separate ownership of shared Worker paths; their pull-forward exception does not waive their own preflights.
- Dispatch 26.1 to create `journey_fleet`; dispatch 26.3 after 26.1, confirming the 27.2 interface. Its local done record does not establish a live billed-provider result. Parallel implementation is conditional on non-conflicting file ownership and reconciled shared contracts.
- D-P-09 is **ruled**: 26.3 depends on 26.1, which creates `journey_fleet` first. Coordinate the shared exit for the other stories; do not declare their required exit passed before it exists and runs. An alarm-crossing kernel plan likewise needs a ruling rather than an assumed exception.
- Decision: 26.2 and 26.4 use their story-specific verify witnesses and landing gates; `journey_fleet` remains the 26.1-owned epic exit. Refine 26.1 to cover delegation crash reconciliation and workspace quota refusal in the fleet journey.
