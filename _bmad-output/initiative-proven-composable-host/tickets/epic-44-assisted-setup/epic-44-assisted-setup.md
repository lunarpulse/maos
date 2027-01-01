---
type: epic
title: "Assisted setup"
parent: initiative-proven-composable-host
covers: [R10]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml
refined: true
risk: high
---

# Assisted setup

Design version 1.1.0 (2026-12-25), revised after an independent review; the changes are listed in the architecture document, section 0.

## Description

An operator gets from an empty machine to a ready-to-use environment. This is E44 in the PRD's epic map. The assistant is an agent the operator already uses; it follows a setup skill, but every decision that matters is made by a deterministic `maos setup` command family in the `maos` binary, and the environment's own check, run by the harness from its own binary, not the assistant, says whether it is ready.

## Outcome

An operator on a clean Debian or Ubuntu machine tells their agent to follow the MAOS setup skill. The agent asks a few questions, shows a plan, and the operator types the release key, authenticates the package install and runs one `sudo` command that they confirm at their own terminal. The result is a hardened Host: a loopback door, an operator policy the operator approved, an explicit zero budget for every Spirit with refusal on, an empty publisher-pin list, no secret anywhere and every closed default still closed. `maos setup check` run by someone else reads `ready` under the local-default profile, and the time it took is on record.

## Key results

| Measure | Passable | Good | Excellent | Read point |
|---|---|---|---|---|
| OKR-8 ready environment (PRD) | An agent following the setup skill with defaults reaches an environment whose own check reads ready, with no manual step outside the skill's declared prompts and no command outside the declared list | The same in 30 minutes or less | In 10 minutes or less | Timed clean-machine runs of the scripted follower on a virtual machine, read when E44 exits. **No band is claimed** (OD-5, below) |

OD-5 (PRD OQ-4) was decided by the operator on 2026-12-25: no paid real-agent run, so OKR-8 is measured by the scripted follower only. **What the follower shows:** the skill's own steps, with only the four declared prompts, reach `ready` on a clean Debian 13 or Ubuntu 24.04 virtual machine by the harness's own check from its own binary, with every executed argv inside the declared list, on every release in CI, and a machine time that is a floor (an agent adds its own reading and model time). **What it does not show:** that any agent can follow the skill, that an agent makes no manual step, how long an agent takes, or an agent's name or version. **Band that may be claimed: none**, Passable included, because the PRD's bands are worded for an agent following the skill and a script is not an agent. The only time inference is one-sided: a follower time over 30 minutes shows Good cannot be reached on this skill, over 10 minutes that Excellent cannot; a time at or under either figure shows neither. The recorded reading is "OKR-8: not scored; scripted-follower floor T, ready", with the number of follower runs. The first follower run is the baseline floor whatever it reads. The PRD's OKR-8 stays unscored until a later version of the frozen set admits a real-agent run.

## Requirements

Each requirement has exactly one owning slice. The architecture document and `contract.yaml` give the detail.

- **E44-REQ-01 (44.0, INV-8):** The golden cases for the plan and the check, the declared prompt list and the timed-run protocol and an evaluator over run records shall be committed and frozen before any setup code, shall depend on nothing unbuilt, and shall be preceded by a recorded clean-machine `maos verify --offline` skip list.
- **E44-REQ-02 (44.1, INV-5, AD-15):** A closed answers document, carrying no path, no amount and no secret, shall become a deterministic, side-effect-free plan; a plan that would weaken a floor shall be refused by calling the Host's own constants and loaders; every Host key and every environment-only `MAOS_` name shall be classified, and one without a class shall fail the build.
- **E44-REQ-03 (44.2, INV-5, INV-6):** The environment check shall judge the real files and the service's own resolved environment under the service identity, over a per-profile required list that is a constant of the binary, treat a skipped required leg as not ready, and never read the plan, the receipt or the assistant's report as evidence.
- **E44-REQ-04 (44.3, INV-5):** One privileged, ordered, idempotent apply, confirmed by the operator at the terminal, shall write only what the constant profile names, through checked directory descriptors, and shall never edit a file that is neither identical to the plan nor listed by the receipt.
- **E44-REQ-05 (44.3, INV-3, INV-11):** The default setup shall perform no operator-only step: apply needs a controlling terminal and a typed confirmation, modules are proposals, the starter policy is approved by that confirmation, and no secret verb exists.
- **E44-REQ-06 (44.5, INV-5):** The setup skill shall name only setup verbs, read-only OS probes and exactly three privileged commands, hostile existing state shall not change the plan, and a scripted follower shall replay the skill with no model.
- **E44-REQ-07 (44.6, INV-4):** An empty machine shall reach a verified package, the default cast's manifests and the skill from a release key the operator typed, and the skill shall ship as a signed release subject.
- **E44-REQ-08 (44.7, INV-6):** The first timed clean-machine run on a virtual machine shall be recorded as the baseline, graded by a check the harness runs itself from its own verified binary, with an executed-argv record, the harness's own hashing of the installed binaries, the release journey of a second run, a hand edit and a hand-made Host.

## Story coverage

| Slice | Owns | After | Delivery |
|---|---|---|---|
| 44.0 | E44-REQ-01 | 35.10 | Frozen golden set, prompt list, timed-run protocol, evaluator, recorded clean-machine verify skip list |
| 44.1 | E44-REQ-02 | 44.0 | Answers, `inspect`, `plan`, floors, the two-table classification gate |
| 44.2 | E44-REQ-03 | 44.0, 44.1 | The environment check under the service identity |
| 44.3 | E44-REQ-04, E44-REQ-05 | 44.1, 44.2, 43.13 | Confirmed idempotent apply, the receipt, the policy key and starter |
| 44.5 | E44-REQ-06 | 44.3 | The skill, its lint, the injection test, the scripted follower |
| 44.6 | E44-REQ-07 | 44.5, 36.7 | Package route, typed-key verification, cast manifests in the package, the skill as a signed subject |
| 44.7 | E44-REQ-08 | 44.5, 44.6 | The timed baseline and the release journey |

Seven slices (44.4 is withdrawn and ids are not renumbered). PRD OQ-3 (not sized) is settled here. The index declares E44 after E35, E36 and E43: 44.6 waits on 36.7 (the release subjects file and its checker) and 44.3 on 43.13 (policy activation). E37, E38 and E41 each add keys and legs through the classification gate in their own stories and are not waited on.

## Operator decisions

Six questions, OD-2 to OD-7, all decided by the operator on 2026-12-25. Options, evidence and consequences are in the architecture document, section 3. OD-1 (the shape of the bootstrap, PRD OQ-1) is an architect matter and is settled by design: a skill over a deterministic `maos setup`.

| Id | Question | Recommendation | Holds |
|---|---|---|---|
| OD-2 | The meaning of the "connection red tapes" (PRD OQ-2) | Decided by the operator, 2026-12-25: A: the declarations and approvals the Host already requires, each named by the operator; none by default; proposals only | The skill's questions, the module proposals of 44.1 |
| OD-3 | The default budget setup writes (AD-5) | Decided by the operator, 2026-12-25: A: a fixed zero, a constant of the binary, not an answers field | 44.0, 44.1 |
| OD-4 | The trust root of the bootstrap | Decided by the operator, 2026-12-25: D: the operator types the raw release key; the package manager is the root on the package route | 44.6 |
| OD-5 | How OKR-8 is read over runs, who pays and where it runs (PRD OQ-4) | Decided by the operator, 2026-12-25, changed from the recommendation: no paid real-agent runs; the scripted follower only; no band claimed (see Key results) | 44.7, 44.0 |
| OD-6 | The operator policy of the default environment, and whether confirming apply approves the starter | Decided by the operator, 2026-12-25: D: a Host key read through the protected reader, a fixed read-mostly starter written by apply; the typed confirmation approves it | 44.3 |
| OD-7 | Whether the Host refuses an unprotected Host file that sets a closed or warn key (the plain read at `host_config.rs:422`) | Decided by the operator, 2026-12-25, changed from the recommendation: warn only, no refusal; the report line is already written on branch `pch/skill-gate`; the threat is recorded as open | Nothing in E44; E35's hold records the hole now |

## Boundaries

- E35 owns the door, policy and metering themselves; this epic produces a Host file and the files that use them, one Host key (`operator_policy_file`) with its loader line, and checks them. The plain read of the Host file is an E35 hold recorded outside this epic.
- E36, E37, E38, E41 and E43 own their controls; this epic owns only that each of their Host keys and environment switches is classified and that their check legs are added by their own stories.
- E40's registry and export are not set up here.
- Out: a user-mode install, a MAOS-hosted setup agent, a network download inside any MAOS binary, continuous compliance monitoring, a Windows or macOS target, the binary-set and container install routes as setup routes, a secret or pin command, evidence outside the profile (audit bundle export, T3 corpus enforcement), which the check prints as out of profile.
- Must not change: any fail-closed default, the retention floor, the `budget_refusal` rule, the publisher pin rule, the closed state of skills, tools, foreign agents and witnesses.

## Done when

- OKR-8 is recorded as "not scored; scripted-follower floor T, ready" (OD-5 decided 2026-12-25; no band claimed), with the baseline report committed.
- The environment it assembles uses the hardened door, policy and metering and writes an explicit default budget (AD-5), and its check, started by the harness from its own binary, reads `ready`.
- Each of the fifteen controls has its failure-mode row and a named fault test; `RELEASE-HOLDS.md` records every not-claimed line of the contract.
- The kernel ledger shows zero for every slice, by the path-scoped exit test.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R10)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, sections OKRs (OKR-8), Epic map (E44), UJ-4, Deferred decisions (OQ-1 to OQ-4)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-3, AD-5, AD-11, AD-12, AD-15; the AI boundary row for the setup agent)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md; contract.yaml beside it

## Notes

- Decided by the operator, 2026-12-25: OD-2 A, OD-3 A, OD-4 D and OD-6 D as recommended; OD-5 changed (no paid real-agent run; the scripted follower is the whole OKR-8 measurement); OD-7 changed (warn only, no refusal). Work only paid runs needed is removed: the three-run median reading, the over-45-minute case, the agent name and version fields, the operator spend ceiling and the real-agent runs of 44.7.
- Open by the OD-7 ruling: a writer of the Host file can delete or weaken a closed or warn key through the plain read, and in user mode a same-uid Worker is such a writer. Nothing in E44 or E35 closes it; it is a not-claimed line in `RELEASE-HOLDS.md`.
- Consequence for the PRD: OKR-8's Passable, Good and Excellent need an agent and stay unscored; the PRD owner decides whether to reword them.

- The operator's saved notes (PRD E44): "a ready to use environment"; the chicken and egg of providing an agent before a Host exists; "a skill for other agents to follow, interactively, with defaults"; "auto assemble environment with agentic intelligence". The design answers them as: the agent is the operator's own, the skill is its script, and the intelligence is bounded to turning the operator's words into a closed answers document.
- Lessons carried from the E38 and E41 reviews and from this epic's own review: no state reads as good when it is not (a skipped required leg is not ready, and `ready` must be reachable on a clean machine); no word changes after it was served; no rule a real system cannot pass; no claim with a zero denominator; no golden value frozen against something unbuilt; no approval the assistant can give itself; no evidence the agent controls; few operator questions (six); few slices (seven).
- What Epic 38 adds to a setup: a rootless runtime, a staged image, a signed image lock and its trust anchor, the foreign-agent keys and the agent's own telemetry switch. All of it is a closed module the operator enables; setup never holds the lock-signing key.
- Measured 2027-01-01 (story 44.0), the published v1.1.0 package on clean x86_64 and aarch64 runners: `maos init` mints no audit signer and `maos verify --offline` publishes no report until `maosctl audit keygen` ran; after it 13 legs pass and 4 are skipped, `invariant.i9` and `corpus.inventory` because the package ships no verify asset directory. Records: `crates/maos-eval/fixtures/setup-v1/observed/`.
- Decided by the operator, 2027-01-01: setup's apply step runs the keygen as the `maos` account; the package ships the verify assets (44.6) and `invariant.i9` and `corpus.inventory` belong to the profile; the golden set is frozen only after v1.2.0 is published, observed again and read by the operator. Open for 44.0's author: the profile's `verify_legs` is computed from the observation today, so it must add the two legs the package will newly make pass, and the observation after v1.2.0 says which `claim.*` legs join.
