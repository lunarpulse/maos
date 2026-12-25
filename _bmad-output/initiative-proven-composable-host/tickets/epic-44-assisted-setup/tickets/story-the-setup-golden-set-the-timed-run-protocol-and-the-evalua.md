---
id: 0
type: story
title: "The setup golden set, the declared prompt list, the timed-run protocol and the evaluator are frozen before any setup code"
parent: epic-44-assisted-setup
covers: [E44-REQ-01]
okrs: [OKR-8]
invariants: [INV-8, INV-6]
context: [xtask/frozen-fixtures.toml, xtask/src/check_fixture_frozen.rs, crates/maos-eval/fixtures, crates/maos-bin/src/verify.rs]
after: ["35.10"]
refined: true
hitl: true
risk: high
---

# The setup golden set, the declared prompt list, the timed-run protocol and the evaluator are frozen before any setup code

Design 1.1.0. The refined entry is in `tickets.toml` (id 0); this file is the summary.

## Description

Record a clean-machine `maos verify --offline` run and its skip list first. Then commit `crates/maos-eval/fixtures/setup-v1/` in a preparatory commit: the plan, check and protocol cases (classes and leg ids only), `prompts.json` (the closed declared prompt list), the timed-run protocol and `evaluate.py`; register it in `xtask/frozen-fixtures.toml` with an `[[epic_order]]` rule over paths new to E44.

## Requirements

- **E44-REQ-01a:** The fixture, the prompt list and the protocol are frozen before any E44 code commit.
- **E44-REQ-01b:** No expected file holds a retention figure, an E43 code, an E36 field or an E38 path.
- **E44-REQ-01c:** The evaluator never reads the follower's final output; an undeclared prompt, an out-of-list argv or a run-installed grading binary makes the record a failed record; it admits only `scripted_follower` records, claims no band, and refuses a record that carries one (OD-5, decided 2026-12-25).
- **E44-REQ-01d:** The recorded clean-machine skip list is committed and the profile list of 44.2 derives from it.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-01a | One-byte edit; late commit | check-fixture-frozen fails | Test |
| E44-REQ-01b | 184 in an expected file | Scan fails | Test |
| E44-REQ-01c | Done at minute 10, check failed; undeclared prompt; argv outside list; a 31-minute and a 9-minute follower record; a record carrying a band; a non-follower runner | Not ready; failed record; refutes Good and Excellent; refutes nothing; refused; refused | Test |
| Planted reds | Evaluator reads the final output; fixture after code; a band claimed from a follower record | Each fails a named test | Planted red |

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/epic-44-assisted-setup.md, section Requirements
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (section 10)
