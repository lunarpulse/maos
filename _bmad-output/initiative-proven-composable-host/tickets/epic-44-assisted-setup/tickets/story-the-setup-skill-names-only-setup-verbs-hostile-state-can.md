---
id: 5
type: story
title: "The setup skill names only setup verbs and three privileged commands, hostile state cannot change the plan, and a scripted follower replays it with no model"
parent: epic-44-assisted-setup
covers: [E44-REQ-06]
okrs: [OKR-8]
invariants: [INV-5, INV-3]
context: [kit/spirit-author, packaging/verify-release.py, docs/maos.dev/install.md, crates/maos-bin/src/verbs.rs]
after: [3]
refined: true
hitl: false
risk: high
---

# The setup skill names only setup verbs and three privileged commands, hostile state cannot change the plan, and a scripted follower replays it with no model

Design 1.1.0. The refined entry is in `tickets.toml` (id 5).

## Description

`kit/setup/` holds `AGENTS.md`, `RUN-PROMPT.md`, the skill and `steps.json` with `run_by` per step. Operator prompt ids are limited to the frozen `prompts.json`. The lint allows setup verbs, the verifier, closed read-only probes and exactly three privileged commands. Apply and the live check are run by the operator. A scripted follower replays `steps.json` with a pty for the apply step.

## Requirements

- **E44-REQ-06a — Closed commands:** Any command outside the list, or a fourth privileged command, fails the lint.
- **E44-REQ-06b — Frozen prompts:** An id not in `prompts.json` fails a test.
- **E44-REQ-06c — Injection:** Hostile existing state changes neither the plan nor the steps.
- **E44-REQ-06d — Replay:** The scripted follower reaches a ready check with no model.
- **E44-REQ-06e — Agreement:** The prose and `steps.json` give the same command sequence.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-06a | `curl ... | sh`; extra sudo argument | Lint fails | Test |
| E44-REQ-06b | New prompt id | Test fails | Test |
| E44-REQ-06c | Comment in host.toml; hostile package name | Identical plan and steps | Test |
| E44-REQ-06d | Follower on a virtual machine | ready | Test |
| Planted reds | Fourth privileged command; comment reaches the plan | Each fails a named test | Planted red |

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (section 5, section 6 S5)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml (skill, privileged_commands)
