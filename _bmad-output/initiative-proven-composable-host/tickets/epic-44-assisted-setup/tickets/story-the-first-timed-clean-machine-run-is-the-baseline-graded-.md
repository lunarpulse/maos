---
id: 7
type: story
title: "The first timed clean-machine run is the baseline, graded by a check the harness runs itself from its own binary"
parent: epic-44-assisted-setup
covers: [E44-REQ-08]
okrs: [OKR-8]
invariants: [INV-6, INV-4]
context: [xtask/frozen-fixtures.toml, crates/maos-eval/fixtures, packaging, kit/setup, crates/maos-journey-test/tests, scripts/agent_run_22_7.sh]
after: [5, 6]
refined: true
hitl: true
risk: high
---

# The first timed clean-machine run is the baseline, graded by a check the harness runs itself from its own binary

Design 1.1.0. The refined entry is in `tickets.toml` (id 7).

## Description

The harness starts a clean virtual machine with the tooling pre-baked, limits sudoers to the three declared commands, records every executed argv, starts the clock at the agent's first command, hashes the installed binaries itself and runs its own verified `maos setup check --live --json` as the service account. The agent's final message is stored and never read. Operator reading time is excluded and named. The baseline is committed whatever it reads.

## Requirements

- **E44-REQ-08a — Independent verdict:** The verdict is the harness's own check from its own binary.
- **E44-REQ-08b — Argv record:** An executed argv outside the declared list prevents Passable.
- **E44-REQ-08c — Denominator:** Every run is in the report, with the agent name and version and the image kind.
- **E44-REQ-08d — Journey:** A second apply changes nothing; a hand edit below a floor reads not ready; a hand-made Host reads as checked and untouched.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-08a | Agent says done, check fails | not ready | Test |
| E44-REQ-08b | Extra `sudo` | Passable fails | Test |
| E44-REQ-08c | A failed run | In the report | Test |
| E44-REQ-08d | Second apply; hand edit; hand-made Host | As stated | Test |
| Planted reds | Final message read; agent-installed grading binary; run dropped | Each fails a named test | Planted red |

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (section 6 S7, section 11)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml (timed_run)
