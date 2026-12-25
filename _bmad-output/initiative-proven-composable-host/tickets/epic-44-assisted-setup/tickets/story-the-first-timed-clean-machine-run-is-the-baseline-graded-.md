---
id: 7
type: story
title: "The first timed clean-machine run is the baseline, graded by a check the harness runs itself"
parent: epic-44-assisted-setup
covers: [E44-REQ-08]
okrs: [OKR-8]
invariants: [INV-6, INV-4]
context: [xtask/frozen-fixtures.toml, crates/maos-eval/fixtures, packaging, kit/setup, crates/maos-journey-test/tests, scripts/agent_run_22_7.sh]
after: [5, 6]
refined: false
hitl: true
risk: high
---

# The first timed clean-machine run is the baseline, graded by a check the harness runs itself

## Description

Builds the timed harness (modelled on `scripts/agent_run_22_7.sh`) and runs it. It starts a clean image with no MAOS, hands the agent `RUN-PROMPT.md`, starts the clock at the agent's first command and, when the agent stops, runs `maos setup check --live --json` itself in a fresh process; the verdict is that process's exit code and the agent's final message is stored and never read. A scripted responder answers only the prompts `steps.json` declares. It records wall time, step times, manual-step count, the agent's reported name and version, the check document and the report and receipt digests, never the transcript or a typed secret. The control run is the scripted follower; the three real-agent runs are a paid evaluation under OD-5. Then the release journey: a second apply changes nothing, a hand edit below a floor reads not ready, a hand-made Host is checked and untouched. The first reading is committed as the baseline report.

## Requirements

- **E44-REQ-08a — Independent verdict:** The harness's own check decides; no verdict code reads the agent's message.
- **E44-REQ-08b — Whole denominator:** Every run is in the report, failed runs included, with the run count stated.
- **E44-REQ-08c — Declared prompts only:** A manual step is any input outside the declared prompts and is counted.
- **E44-REQ-08d — Journey:** A second apply changes no byte; a hand edit below a floor reads not ready; a hand-made compliant Host is byte-identical after a setup run.
- **E44-REQ-08e — Baseline:** The report is the first reading and compares to nothing; it states which image kind each run used.
- **E44-REQ-08f — Approval:** No real-agent run starts before the operator's approval and spend ceiling.

## Acceptance from the design

- The control run reads ready by the harness's check and the 44.0 evaluator prints its band.
- A planted agent that says done at minute 10 while the check fails scores not ready.

## Invariants & Boundaries

- Binding invariants: `INV-6`, `INV-4`.
- Not recorded by design: the agent transcript and any typed secret.
- Not claimed: one run as a distribution; a container as a virtual machine.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-08a | Control run; a planted done-but-failing agent | ready; not ready | Harness and evaluator |
| E44-REQ-08b | A failed run | Present in the report | Report check |
| E44-REQ-08d | Second apply; edit below the floor; hand-made Host | Equal hashes; not ready; untouched | Clean-root container |
| Planted reds | Read the final message as the verdict; drop a failed run; rewrite on a second apply | Each fails a named test | Planted red |

Verify: run the control run and the journey, apply each planted red, revert; the real-agent runs wait for the operator.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/epic-44-assisted-setup.md, section Requirements
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (section 6 S7, sections 8 and 11)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml (timed_run)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md (OKR-8, UJ-4)
