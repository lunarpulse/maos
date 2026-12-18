---
id: 5
type: story
title: "Pin the call-token lifetime and drain bound with a regression test"
parent: epic-governed-workflow-runtime
covers: [R4]
sources: ["_bmad-output/initiative-dsa/tickets/epic-governed-workflow-runtime/epic-governed-workflow-runtime-retrospective.md","examples/workflows/README.md"]
after: [4]
refined: true
hitl: false
risk: medium
---

# Pin the call-token lifetime and drain bound with a regression test

## Description

A committed test proves that a slow but settled provider answer yields an abstention and a complete report, and an unsettled call fails closed with no report. The drain and token lifetime are injectable for the test, so it needs no 65 s or 160 s waits.

Ticket 1.4 fixed the token lifetime but landed no test; its 65 s and 160 s results exist only as a recorded one-time run (retrospective finding F1). This ticket closes that gap and nothing else.

## Requirements

1. **Slow but settled answer abstains** (R4)
   **Given** a live comparison against a fake provider that answers after the hook deadline but inside the drain
   **When** the comparison runs
   **Then** that case abstains with the fixed hook-deadline diagnostic
   **And** the report is complete and counts the call.

2. **The token outlives the answer** (R4)
   **Given** the same slow provider
   **When** the answer arrives
   **Then** the call's capability is still valid, so there is no governance abort and no "capability denied" outcome.

3. **An unsettled call fails closed** (R4)
   **Given** a fake provider that answers only after the drain has ended
   **When** the comparison runs
   **Then** it aborts with `an inference call did not settle` and prints no report.

4. **A shorter token or drain is caught** (R4)
   **Given** the token lifetime set below the hook deadline plus the drain, or the drain set below the delayed answer
   **When** the test runs
   **Then** it fails.

5. **Shipped values do not change** (R4)
   **Given** the binary built without the test overrides
   **When** it mints a call token and ends a run
   **Then** the hook deadline is 30 s, the drain is 120 s and the token lifetime is 150 s, and the lifetime is at least the deadline plus the drain.

## Boundaries

- Must not change: the 30-second hook deadline, workflow routing, token revocation, the call budget, or any supported-model pin.
- The override that makes the drain and lifetime injectable must be unreachable in a release build and from `maos workflow` arguments or environment.
- No new live provider calls: the test uses a local fake endpoint, as `workflow_live_cli.rs` does.

## References

- parent — [Governed workflow runtime](../epic-governed-workflow-runtime.md), R4
- retrospective — [Epic 1 retrospective](../epic-governed-workflow-runtime-retrospective.md), F1 and F3
- prior — [Keep inference call tokens valid through the drain window](bug-token-ttl-covers-drain-window.md)
- guide — examples/workflows/README.md, Limitations

## Notes

- Decision: 2026-12-18, the operator approved criteria 1-5 as written; the ticket stays in this epic and covers R4.
- Open question: does the dispatcher expose its 30 s hook deadline as a constant? If so, derive the token lifetime from it instead of the literal in `maos-bin` (retrospective F3); if not, leave the literal and say so in the plan. Answered during the work; it does not gate the start.
- Check beyond the criteria (risk is medium because it touches the capability lifetime): run the new test against the pre-fix 60 s token and confirm it fails.
- Risk reason: a wrong change here weakens a governance lifetime, but the work is test-led and the shipped values are pinned by criterion 5.
