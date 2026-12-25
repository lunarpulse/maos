---
id: 4
type: story
title: "Secrets, publisher pins and the policy hand-off are operator-only steps the assistant cannot perform"
parent: epic-44-assisted-setup
covers: [E44-REQ-05]
okrs: [OKR-8]
invariants: [INV-3, INV-11, INV-5]
context: [crates/maos-secrets/src/lib.rs, crates/maos-bin/src/publisher_trust.rs, crates/maos-bin/src/operator_wiring.rs, crates/maos-bin/Cargo.toml]
after: [3]
refined: false
hitl: true
risk: high
---

# Secrets, publisher pins and the policy hand-off are operator-only steps the assistant cannot perform

## Description

`maos setup secret set NAME` reads the value from `/dev/tty` with echo off and stores it through the existing secret stores, printing only the name; without a controlling terminal it refuses `secret_needs_terminal`. `sudo maos setup pin add` shows the key's fingerprint, asks the operator to type it, and writes the root-owned pins file. `maos setup policy show` prints the starter policy (OD-6) and the exact E43 approval command; it approves nothing. `apply` refuses a plan that contains any of these steps.

## Requirements

- **E44-REQ-05a — Terminal only:** A secret is read from the controlling terminal only; standard input is never a source.
- **E44-REQ-05b — No leak:** The value is absent from every plan, receipt, log line, argument vector, answers file and output.
- **E44-REQ-05c — Pin confirmation:** A pin is written only after the operator types its fingerprint; the receipt marks it operator-confirmed; a hand-made pin is reported unattested, not failed.
- **E44-REQ-05d — Policy:** The starter policy is shown and never approved by setup.
- **E44-REQ-05e — Refusal in apply:** `apply` refuses a plan with an operator-only step.
- **E44-REQ-05f — No new crate:** The terminal read adds no crate to `Cargo.lock`; otherwise the step refuses and the slice records it.

## Acceptance from the design

- The default environment needs none of these steps.
- The claim boundary (a shared terminal) is written beside the code.

## Invariants & Boundaries

- Binding invariants: `INV-3`, `INV-11` (no payload in a record), `INV-5`.
- Open point: how the policy file reaches the Host (no Host key names it today).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-05a | A pty with a typed value; a pipe with no terminal | Stored, name only; `secret_needs_terminal` | Test with a pty |
| E44-REQ-05b | Scan of plan, receipt, log and `/proc/<pid>/cmdline` | No value | Scan test |
| E44-REQ-05c | Wrong and right typed fingerprint | Nothing written; pin written and marked | Test |
| E44-REQ-05e | A plan with a pin step | operator_only_step | Test |
| Planted reds | Perform a pin add from apply; read a secret from stdin; echo the value; approve from `policy show` | Each fails a named test | Planted red |

Verify: run the tests with a synthetic value, apply each planted red, revert.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/epic-44-assisted-setup.md, section Requirements
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (section 6 S4, section 8)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml (operator_only)
