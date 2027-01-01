---
type: initiative
title: "MAOS: Proven and Composable Host"
parent: none
sources:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/solution-design-next-initiative-effort/solution-design-next-initiative-effort.md
risk: high
---

# MAOS: Proven and Composable Host

## Description

MAOS at `v1.1.0` has the mechanisms it set out to build and has not proven them. When this initiative is done, the claims MAOS already makes hold, a third party can verify its evidence, a Host runs and is reached by agents MAOS did not define, and an operator reaches a ready environment without assembling it by hand. The PRD holds the problem, journeys and epic map; the architecture spine holds the fifteen decisions the epics share.

## Outcome

An operator who runs a self-hosted Host for an audited team can defend what the Host claims, hand an auditor evidence they verify without trusting the Host, and bring the agents the team already uses under the same governance, graded by eight key results with Passable, Good and Excellent bands.

## Requirements

- R1 (E35; OKR-1): An operator can defend every claim the Host makes: every outbound path is policy-checked, the door authenticates a named operator, and no Spirit runs unmetered. Shown by the named claim holes closing, each with a re-derived witness.
- R2 (E36; OKR-2): An auditor can verify a Host's log offline up to the latest signed checkpoint, with no outside party needed. Shown by an evidence bundle that verifies with the standalone verifier.
- R3 (E37; OKR-2): A checkpoint carries an outside witness cosignature and signatures name their algorithm from a set. Shown by a cosigned checkpoint verifying offline and a truncated tail being detected in test.
- R4 (E38; OKR-3): An operator can run an agent MAOS did not define under policy and metering. Shown by one foreign agent running governed on a Host.
- R5 (E39; OKR-3): Another substrate can run a task on a MAOS agent over MCP or A2A. Shown by an outside caller completing a task and seeing a halt as a needs-input state, not a timeout.
- R6 (E40; OKR-3): A Spirit can leave the Host and a cloud control plane can see it. Shown by an exported Spirit image running elsewhere and a registry quarantine stopping the agent locally.
- R7 (E41; OKR-4): An unsigned or over-reaching skill or MCP server is stopped at admission. Shown by an unsigned skill being refused and a runtime test refusing a call outside a signed skill's manifest.
- R8 (E42; OKR-5, OKR-6): The operator has numbers for stopping. Shown by a measured stop bound. Halt precision and recall are not published (operator, 2027-01-01; backlog entries 6 and 7).
- R9 (E43; OKR-7, OKR-1): An accepted task survives a restart. Shown by every accepted task being re-run or explicitly failed after a kill with none duplicated, and a model checker passing log-before-deliver and idempotent acceptance.
- R10 (E44; OKR-8): An operator gets from an empty machine to a ready environment. Shown by the setup skill's scripted follower reaching, with defaults, an environment that passes its own check, with no manual step outside the skill. This gives a time floor and no OKR-8 band.

## Constraints

- C1 (INV-1): The kernel invariants I1 to I14 stay in force as defined in `docs/invariants/`.
- C2 (INV-2): No Spirit, Worker, foreign agent or skill produces an outbound effect on a path policy does not cover.
- C3 (INV-3): A foreign agent runs under the same capability mediation, logging, approval and halt as a native Spirit, with no exempt path.
- C4 (INV-4): Every evidence artifact added here verifies offline with a standalone verifier and names its signature algorithm.
- C5 (INV-5): Every control declares its failure mode and refuses the action it guards when it cannot decide. With the witness unreachable the Host keeps logging and never claims witnessing for those checkpoints.
- C6 (INV-6): No story closes on a stub, a placeholder or a claim without a re-derived witness. What is not built is a claim boundary in `RELEASE-HOLDS.md`.
- C7 (INV-7): Every story names the key result or invariant it moves.
- C8 (INV-8): No key result is graded by an evaluator whose golden set was not committed before the first story of the epic that moves it.
- C9 (INV-9): `maos-kernel-core` may cross its 23,000-line alarm; every story that grows it is paired with size-optimisation work; the 24,000 ceiling holds unless a further operator ruling raises it.
- C10 (INV-10): `ABI_VERSION` stays 1, the LTS commitments hold, and evidence already issued stays verifiable.
- C11 (INV-11): Task text and payloads are never written into signed, immutable records.

## Done when

- Every key result except OKR-8 reads Passable or better at the read point the PRD names for it, with Good as the target, each graded on a golden set committed before its epic started. OKR-8 is recorded as "not scored; scripted-follower floor T, ready" with the baseline report committed; it is not counted as met.
- The evidence checks hold together: the named claim holes are closed in `RELEASE-HOLDS.md` and the offline control map (OKR-1), and a real-case evidence bundle verifies offline up to the latest checkpoint with an outside cosignature (OKR-2).
- At E40's exit the operator, a user and an LLM judge have scored at least one real case of a foreign agent hosted, governed and called from outside (OKR-3). At their own epics' exits, unsigned skills and tools are refused (OKR-4) and a timed clean-machine run reaches a ready environment (OKR-8).
- The measured stop P99 is published against its declared bound (OKR-5 reads `Not published`: halt precision and recall are in the backlog, operator, 2027-01-01), and the crash-injection suite shows every accepted task with an explicit outcome and no duplicate (OKR-5, OKR-6, OKR-7).
- Each epic's kernel ledger nets to zero at its exit (spine AD-1).

## Boundaries

- Out: first-outside-user measurements and listings; workload identity and delegation chains; a microVM tier, disconnected-first operation, memory provenance, a regulatory evidence pack and a stand-alone gateway.
- Never: a MAOS-only receipt format; per-row post-quantum signatures; the signed log used as the task journal; a MAOS-run marketplace or visual builder; checked invariants presented as a selling point.
- Touch point: `README.md` kernel line figure — stale at 22,143, corrected outside any epic; owner: operator (spine SQ-2).
- Touch point: `docs/adr/ADR-069-kernel-core-envelope-through-v1.md` — receives the 2026-12-18 kernel ruling as a dated amendment with a decisions record, before the first story that grows the kernel; owner: operator (PRD OQ-6, spine SQ-6).
- Touch point: release `v1.2.0` — carries the audit v2 schemas and the single manifest and WIT bump; owner: the operator's release process (spine AD-6).
- Must not change: the log is written before delivery; payloads stay redacted out of the signed log; `ABI_VERSION` stays 1; evidence bundles already issued stay verifiable.
- Tracer path: E35's outbound slice lets E38 host a foreign agent under policy, E39 lets an outside caller reach it, E36 and E37 make the run verifiable, and that one run is the first real case for OKR-3.

## References

- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, sections OKRs, Invariants, Shared nouns and seams, Journeys, Epic map, Deferred decisions and risks
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-1 to AD-15), sections Contract index, Capability map, Explicitly deferred decisions, Open questions
- architecture — _bmad-output/initiative-proven-composable-host/solution-design-next-initiative-effort/solution-design-next-initiative-effort.md, section Cost and effort

## Notes

- Decision (operator 2026-12-18): ten epics, Winston's nine as filed plus assisted setup; E35 goes first.
- Decision (operator 2026-12-18): build order is E35, E36, E43, E37, E38, E39, E41, E42, E40, E44. E43 moves ahead of its PRD position because E39 and E42 wait on it, and E42 moves ahead of E40 because E40's registry quarantine uses the stop sequence E42 builds. Epic ids 35 to 44 match the PRD's E-numbers.
- Decision (operator 2026-12-18): E36 and E43 declare a need on E35's first control story only (the failure-mode table and the host configuration shape); E39 also waits on E38's hosted agent and E36's evidence bundle, which the PRD map does not list.
- Decision (operator 2026-12-18): epics with no link that edit the same crates (E38 with E42, E39 with E41, E41 with E42) and E44's use of configuration from E36 to E38 are settled as ordered lanes when each epic's stories are planned; no epic-level links are added for them.
- Decision (operator 2026-12-18): the OKR bands are the starting contract; each epic's inception sharpens the bands it moves (PRD OQ-4).
- Decision (operator 2026-12-18): kernel growth is approved past the alarm with paired size-optimisation work, net zero per epic (C9, spine AD-1).
- Decision (operator 2026-12-18): PRD OQ-7, OQ-8 and OQ-12 and the algorithm half of OQ-10 are settled by spine AD-4, AD-5, AD-6 and AD-2; storage stays on SQLite with Turso as a spike (AD-8).
- Decision (operator 2026-12-18): the PRD, spine and effort assessment were moved into this container from `initiative-maos/`; `initiative-maos` stays the active initiative while E31 to E34 are in flight.
- Decision (operator 2026-12-18, PRD OQ-6, spine SQ-6): the kernel ruling is recorded as a dated amendment to ADR-069 with a decisions record; every story that grows the kernel brings its own delta to zero or below in the same story by re-homing or removing kernel production code, and compaction in place does not count.
- Decision (operator 2026-12-18, spine SQ-4): one release of warning; in v1.2.0 an unbudgeted Spirit starts with a warning and a log row with the refusal off by default, and the release after v1.2.0 refuses by default.
- Decision (operator 2026-12-18, spine SQ-5): CLI Workers' provider spend is held to a budget at the egress proxy, not only observed; the budget precondition holds unchanged for the first-party cast and for Spirits started by `maos run`.
- Decision (operator 2026-12-18, PRD OQ-4): for E35, OKR-1 Passable is the outbound, operator and metering holes and Good is its five holes; the initiative's Good reads once E43 closes the two idempotency holes.
- Decision (operator 2026-12-19): with E35 planned, each epic's need on E35 names the exact E35 entries: E36 and E43 on 35.1, E37 on 35.2, E38 on 35.3 and 35.5, E39 on 35.2 and 35.10, E42 on 35.9; E44 keeps all of E35. When each epic is planned, its first stories carry these refs in `after`, so it can start before E35 is done.
- Assumption: each epic's `risk` is a best guess from the effort assessment's confidence ratings until the epic is sliced.
- Assumption: a native Spirit's run on a real Host counts as the real case for OKR-2 at E36's exit; the foreign-agent bundle is verified at E40's exit.
- Open question: setup time has never been measured, so the counter-metric "hardening must not lengthen setup" has no baseline until E44's first timed run; E35 to E38 cannot show non-regression before then.
- Open question: whether `v1.2.0` carries both the audit v2 schemas and the manifest bump (spine SQ-3), and which witness to test against (PRD OQ-10); E37 waits.
- Decision (E38 inception, 2026-12-24, PRD OQ-13 in part): E38's ACP baseline is wire version 1 pinned to schema v1.39.0 and ACP v2 stays deferred until it freezes; E38 does not wait for v2.
- Open question: which cloud registry first (PRD OQ-13); E40 waits.
- Open question: which real foreign agent is E38's real case (E38 OD-1); a shortlist was delivered 2026-12-24 (recommendation Docker Agent v1.174.0, Apache-2.0; fallback stippi/code-assistant, MIT) and the operator's choice is pending; E38 waits.
- Open question: who the "users" are that judge real cases while outside users are out of scope (PRD OQ-14); OKR-3's grading at E40's exit waits.
- Open question: whether narrowing covers skills inside CLI Workers, which decides OKR-4's Excellent band (PRD OQ-11); E41 waits.
- Decision (operator 2026-12-25, E42 OD-1 A, PRD OQ-5): halt accuracy is read on the repository's own set `halt-accuracy-v1` with Butler as the reference Spirit; the second labeller is still to be named, before the set is frozen.
- Open question: whether the 100 ms stop band is reachable (spine SQ-1); E42 waits, with no spend before.
- Decision (operator 2026-12-31, after E44 OD-5): R10 is shown by the setup skill's scripted follower and not by an agent. It does not show that any agent can follow the skill.
- Decision (operator 2026-12-31): Done when excepts OKR-8, because the PRD words its bands for an agent and E44 OD-5 approves no agent run. The initiative can close with OKR-8 "not scored"; no report may say that all key results were met. An agent run approved later is scored against the PRD's bands as they stand.
- Decision (operator 2026-12-24, E43 OD-1, OD-2, PRD OQ-9, OQ-17): interrupted tasks are re-run only for classes the operator lists in `[host.tasks].replay_safe_classes`, the list empty by default and a class also needing its runner to declare it side-effect-free or effect-keyed; a duplicate is a second task record per scoped key, a second terminal outcome, a second delivery of one attempt, or a delivery of an unlisted class.
- Open question: E44 has no size and no bootstrap design, and "connection red tapes" is not defined (PRD OQ-1, OQ-2, OQ-3); E44 waits.
- Decision (operator 2026-12-24, E43 OD-3, PRD OQ-16): E43 is sixteen stories, 43.0 to 43.15.
- Open question: E40 at four stories falls outside the six to eleven the effort assessment states (PRD OQ-16); its inception waits.
- Open question: no date or builders were given (PRD OQ-15); scheduling the first wave waits.
