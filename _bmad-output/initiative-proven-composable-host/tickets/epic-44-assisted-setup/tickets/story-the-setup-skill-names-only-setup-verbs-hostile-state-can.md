---
id: 5
type: story
title: "The setup skill names only setup verbs, hostile state cannot change the plan, and a scripted follower replays it with no model"
parent: epic-44-assisted-setup
covers: [E44-REQ-06]
okrs: [OKR-8]
invariants: [INV-5, INV-3]
context: [kit/spirit-author, packaging/verify-release.py, docs/maos.dev/install.md, crates/maos-bin/src/verbs.rs]
after: [3, 4]
refined: false
hitl: false
risk: high
---

# The setup skill names only setup verbs, hostile state cannot change the plan, and a scripted follower replays it with no model

## Description

Writes `kit/setup/` beside `kit/spirit-author/`: `AGENTS.md`, `RUN-PROMPT.md`, `skills/maos-setup/SKILL.md` (Agent Skills format) and `steps.json`. The skill asks the closed questions, writes the answers file, runs `plan`, shows the plan and digest, starts `sudo maos setup apply` on the operator's go, runs `check --live` and reports its output verbatim. Builds the lint over the closed command list and the scripted follower that executes `steps.json` with fixture answers for each declared prompt.

## Requirements

- **E44-REQ-06a — Closed commands:** Every command is a setup verb, an install verification command, `verify-release.py`, or a read-only OS probe from a closed list; no pipe to a shell, no eval, no other `sudo`, no network fetch beyond the named release assets.
- **E44-REQ-06b — Prose equals data:** The command sequence of `SKILL.md` equals that of `steps.json`.
- **E44-REQ-06c — Declared prompts:** The prompts the follower answers equal those marked `operator_prompt`.
- **E44-REQ-06d — Injection:** An existing Host file comment or a package name that carries an instruction changes neither the plan nor the steps.
- **E44-REQ-06e — Verbatim report:** The skill tells the agent to show the plan digest and proposals and to report the check output unedited.
- **E44-REQ-06f — No model:** The scripted follower reaches a ready check with no model.

## Acceptance from the design

- The follower runs in the clean-root container and ends ready.
- The lint passes the shipped skill and fails each planted edit by name.

## Invariants & Boundaries

- Binding invariants: `INV-5`, `INV-3`.
- Not claimed: a skill text altered before the operator reads it.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-06a | The planted edits | Lint fails each by name | Lint test |
| E44-REQ-06b | One command changed in prose only | Comparison fails | Test |
| E44-REQ-06d | The hostile-state cases | Identical plan and steps | Test |
| E44-REQ-06f | The follower, default answers | ready; prompt list equals declared | Clean-root container |
| Planted reds | A download piped to a shell; an eval; another `sudo`; a step that skips `plan`; a comment reaching the plan | Each fails a named test | Planted red |

Verify: run the follower and the lint, apply each planted red, revert.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/epic-44-assisted-setup.md, section Requirements
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (section 6 S5)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml (skill)
