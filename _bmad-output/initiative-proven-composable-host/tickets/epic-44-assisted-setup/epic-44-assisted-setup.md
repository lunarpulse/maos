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

## Description

An operator gets from an empty machine to a ready-to-use environment. This is E44 in the PRD's epic map. The assistant is an agent the operator already uses; it follows a setup skill, but every decision that matters is made by a deterministic `maos setup` command family in the `maos` binary, and the environment's own check, not the assistant, says whether it is ready.

## Outcome

An operator on a clean Debian or Ubuntu machine tells their agent to follow the MAOS setup skill. The agent asks a few questions, shows a plan, and the operator authenticates one `sudo` command. The result is a hardened Host: a loopback door, an approved policy, an explicit budget for every Spirit with refusal on, publisher pins that only the operator added, no secret anywhere and every closed default still closed. `maos setup check` run by someone else reads `ready`, and the time it took is on record.

## Key results

| Measure | Passable | Good | Excellent | Read point |
|---|---|---|---|---|
| OKR-8 ready environment (PRD) | An agent following the setup skill with defaults reaches an environment whose own check reads ready, with no manual step outside the skill's declared prompts | The same in 30 minutes or less | In 10 minutes or less | Timed clean-machine runs, read when E44 exits |

How the bands are read over runs, and who pays for a real-agent run, is OD-5 (PRD OQ-4). The reading proposed there is three consecutive ready runs for Passable, a median of 30 minutes or less with none over 45 for Good, and a median of 10 minutes or less for Excellent. The first timed run is the baseline whatever it reads; nothing is compared to an earlier figure.

## Requirements

Each requirement has exactly one owning slice. The architecture document and `contract.yaml` give the detail.

- **E44-REQ-01 (44.0, INV-8):** The golden cases for the plan and the check, the timed-run protocol and an evaluator over run records shall be committed and frozen before any setup code, and shall depend on nothing unbuilt.
- **E44-REQ-02 (44.1, INV-5, AD-15):** A closed answers document shall become a deterministic, side-effect-free plan; a plan that would weaken a floor shall be refused by calling the Host's own constants and loaders; every Host key shall be classified, and a key without a class shall fail the build.
- **E44-REQ-03 (44.2, INV-5, INV-6):** The environment check shall judge the real files and a live boot over a closed leg list, treat a skipped leg as not ready, and never read the plan, the receipt or the assistant's report as evidence.
- **E44-REQ-04 (44.3, INV-5):** One privileged, ordered, idempotent apply shall write only what the plan names, refuse a stale plan, and never edit a file the receipt does not list as written by setup.
- **E44-REQ-05 (44.4, INV-3, INV-11):** Secret entry, publisher pins and policy approval shall be operator-only steps that need a terminal and a typed confirmation, and no secret shall reach a plan, receipt, log, argument or file.
- **E44-REQ-06 (44.5, INV-5):** The setup skill shall name only setup verbs and read-only OS probes, hostile existing state shall not change the plan, and a scripted follower shall replay the skill with no model.
- **E44-REQ-07 (44.6, INV-4):** An empty machine shall reach verified binaries and the skill from a release key the operator supplied, and the skill shall ship as a signed release subject.
- **E44-REQ-08 (44.7, INV-6):** The first timed clean-machine run shall be recorded as the baseline, graded by a check the harness runs itself, with the release journey of a second run, a hand edit and a hand-made Host.

## Story coverage

| Slice | Owns | After | Delivery |
|---|---|---|---|
| 44.0 | E44-REQ-01 | E35 | Frozen golden set, timed-run protocol, evaluator |
| 44.1 | E44-REQ-02 | 44.0 | Answers, `inspect`, `plan`, floors, key classification gate |
| 44.2 | E44-REQ-03 | 44.0, 44.1 | The environment check |
| 44.3 | E44-REQ-04 | 44.1, 44.2 | Privileged idempotent apply and the receipt |
| 44.4 | E44-REQ-05 | 44.3 | Secrets, pins and the policy hand-off as operator-only steps |
| 44.5 | E44-REQ-06 | 44.3, 44.4 | The skill, its lint, the injection test, the scripted follower |
| 44.6 | E44-REQ-07 | 44.5 | Bootstrap routes, key fingerprint check, the skill as a signed subject |
| 44.7 | E44-REQ-08 | 44.5, 44.6 | The timed baseline and the release journey |

Eight slices. PRD OQ-3 (not sized) is settled here: the PRD gave no count, E41 took seven and E43 sixteen. Cross-epic prerequisites are named in each slice's `needs`, not in `after`, because the index declares E44 after E35 only: E36 (evidence signer, retention floor 184), E37 (witness module), E38 (foreign-agent module), E41 (tools module) and E43 (policy approval) each add keys and legs through the classification gate in 44.1 and the leg table in 44.2.

## Operator decisions

Six rows, none decided. Options, evidence and consequences are in the architecture document, section 3.

| Id | Question | Recommendation | Holds |
|---|---|---|---|
| OD-1 | The shape of the bootstrap (PRD OQ-1) | B: a skill over a deterministic `maos setup` | 44.1 onward |
| OD-2 | What the "connection red tapes" are (PRD OQ-2) | A: the declarations and approvals the Host already requires, each named and confirmed by the operator, none by default | 44.4, the skill's questions |
| OD-3 | The default budget setup writes (AD-5) | A: zero until a provider is added, then the operator states the amount | 44.1, 44.0 |
| OD-4 | The trust root of the bootstrap | A: a fingerprint the operator supplies from a source they trust | 44.6 |
| OD-5 | How OKR-8 is read over runs and who pays for real-agent runs (PRD OQ-4) | A: scripted follower in CI, three operator-approved real-agent runs for the reading | 44.7, 44.0 |
| OD-6 | The operator policy of the default environment | B: a fixed read-mostly starter the operator approves | 44.4 |

## Boundaries

- E35 owns the door, policy and metering themselves; this epic only produces a Host file and files that use them, and checks them.
- E36, E37, E38, E41 and E43 own their controls; this epic owns only that each of their Host keys is classified and that their check legs are added by their own stories.
- E40's registry and export are not set up here.
- Out: a user-mode install (release builds read the budget and pins files only when root owns them), a MAOS-hosted setup agent, a network download inside any MAOS binary, continuous compliance monitoring, a Windows or macOS target.
- Must not change: any fail-closed default, the 184-day retention floor, the `budget_refusal` rule, the publisher pin rule, the closed state of skills, tools, foreign agents and witnesses.

## Done when

- OKR-8 reads Passable or better by the reading OD-5 fixes, with the baseline report committed.
- The environment it assembles uses the hardened door, policy and metering and writes an explicit default budget (AD-5), and its check reads `ready` in a process the harness starts.
- Each of the thirteen controls has its failure-mode row and a named fault test; `RELEASE-HOLDS.md` records every not-claimed line of the contract.
- The kernel ledger shows zero for every slice, by the path-scoped exit test.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R10)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, sections OKRs (OKR-8), Epic map (E44), UJ-4, Deferred decisions (OQ-1 to OQ-4)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-3, AD-5, AD-11, AD-12, AD-15; the AI boundary row for the setup agent)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md; contract.yaml beside it

## Notes

- The operator's saved notes (PRD E44): "a ready to use environment"; the chicken and egg of providing an agent before a Host exists; "a skill for other agents to follow, interactively, with defaults"; "auto assemble environment with agentic intelligence". The design answers them as: the agent is the operator's own, the skill is its script, and the intelligence is bounded to turning the operator's words into a closed answers document.
- Lessons carried from the E38 and E41 reviews: no state reads as good when it is not (a skipped leg is not ready); no word changes after it was served (the plan digest is fixed and `apply` refuses a stale plan); no rule a real system cannot pass (the plan is checked against the Host's loaders); no claim with a zero denominator (the baseline states its run count); no golden value frozen against something unbuilt (44.0 holds classes, never a number from E36 or E43); few operator questions (six); few slices (eight).
- What Epic 38 adds to a setup: a rootless runtime, a staged image, a signed image lock and its trust anchor, the foreign-agent keys and the agent's own telemetry switch. All of it is a closed module the operator enables; setup never holds the lock-signing key.
