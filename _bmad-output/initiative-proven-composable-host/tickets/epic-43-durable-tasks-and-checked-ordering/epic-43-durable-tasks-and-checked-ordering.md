---
type: epic
title: "Durable tasks and checked ordering"
parent: initiative-proven-composable-host
covers: [R9]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/solution-design-next-initiative-effort/solution-design-next-initiative-effort.md
companions:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml
refined: true
risk: high
---

# Durable tasks and checked ordering

## Outcome

An accepted directed task survives a Host crash with exactly one visible outcome, a safe retry is really delivered, no task text or answer reaches a signed log row, and the orderings that claim rests on are checked by machine. No unqualified exactly-once external-effect claim is made. This is E43 in the PRD's epic map. It closes OKR-1 holes 6 (atomic door acceptance) and 7 (durable A2A `messageId` map) and moves OKR-7.

## Key results

| Measure | Passable | Good (target) | Excellent |
|---|---|---|---|
| OKR-7, release crash suite | Every committed task id has exactly one permitted outcome after recovery; zero duplicates under the OD-2 definition; the denominator is non-empty | Passable, plus every task in an operator-listed safe class (a valid deterministic signal that cannot call inference) is re-run and completed after a crash, and every other interrupted task fails with a typed reason | Good at every declared durable write boundary, with the ordering model checked and the suite's event order checked against it |
| OKR-1, release offline control map | E35 holes 1 to 3 closed | All seven closed, including holes 6 and 7, each with a re-derived witness | All seven held by fault injection in CI |

**Denominator.** The set of committed task ids, read from the task store's ledger by the evaluator, whatever any caller saw. A commit whose acknowledgement was lost, with no retry, is in it. Acknowledged ids are reported beside it, never instead. The run requires the committed set to equal the set of ids with exactly one permitted outcome, compares sets and not counts, and fails on an empty set. The crash suite is read per release; execution counts and effect observations are recorded separately.

**Outcome set.** `completed`, `failed` with a typed reason, `halted`, `orphaned` (the existing session-ended class). Retrying is not terminal. `interrupted` is never stored and never shown. An indeterminate outside effect is an explicit failure, not a claim that the effect did not occur.

**What E43 grades.** Release Good for OKR-1 needs all seven holes and Excellent needs all seven fault-tested in CI (PRD OKR table). E35 supplies five legs; E43 supplies two. The release check re-runs all seven on the release tree, fails on any missing or failed leg and keeps hole 3's configuration qualifier. The report says E43 closed its two, and separately what the initiative's band reads.

## Invariants and constraints

- I1 to I14, particularly I2 (log before delivery). Policy mediation, approval, budget and halt are rechecked on any permitted retry. Task text, answers and payloads are never in signed, immutable records, in any row kind (parent C1, C2, C11).
- SQLite standalone store and helper obey spine AD-8. A task, its door key or peer message id, its request fingerprint and its operation id commit together and are durable before any acknowledgement (AD-9). Task data is sealed at rest and joins erasure and purge.
- The task store and the transparency log are two durability domains and never one transaction. Recovery runs once at Host start, before intake, whatever runners are configured. An uncertain store or log state fails closed. E36 v1.4.1's writer interlock and rotation are binding.
- Golden cases, the crash-boundary manifest and the expected verdicts are frozen together in a preparatory commit after OD-1, OD-2 and OD-3 (ruled 2026-12-24) and before story 43.0's evaluator exists; a correction is a new version and an explicit regrade (INV-8, AD-12).
- Every positive kernel change offsets itself in the same story after the ADR-069 ruling; no in-place compaction credit; epic net <= 0, ceiling 24,000 (AD-1). Forecast zero.
- ABI 1, LTS and issued evidence stay verifiable. Every new control adds its failure-mode row and fault test (AD-11). No claim closes without a re-derived witness (INV-6). New network access is mediated (AD-3). Every evidence artifact added here verifies offline with a standalone verifier and names its signature algorithm (parent C4).

## Requirements

Each EARS requirement has exactly one owner. The design and `contract.yaml` give the detail.

- **R1 (43.0; INV-8, OKR-7):** Before implementation begins, when the evaluator runs, it shall read a committed, versioned golden set and a crash-boundary manifest, reject an empty or modified set, compute the denominator from committed ids independently of responses, and record today's baseline without declaring it passing.
- **R2 (43.1; I2, AD-10):** When the finite ordering models run offline, they shall check store-before-log, acceptance row before assignment row before delivery, deliverable retries, one terminal outcome and recovery without a runner, across crashes and rotation, with an independent checkpoint action; every planted ordering fault shall produce a counterexample; a trace check shall validate the event order of real suite runs against the model's precedence table.
- **R3 (43.2; AD-8, AD-9):** When a task is accepted, the store shall commit the sealed task, its state, per-task key, scoped key mapping, request fingerprint and operation id in one transaction, with verified durability, before any acknowledgement; it shall fence on an ambiguous commit and refuse when sealing is unavailable.
- **R4 (43.3; AD-9):** When the door or an A2A peer submits a task, the Host shall accept it only through the store, check the request fingerprint inside the accept transaction, return the original task and original operation id on an identical retry, refuse a changed request as a typed conflict, import legacy keys and results, and detect tasks an older binary accepted afterwards.
- **R5 (43.4; I2, AD-9):** When a committed task lacks its acceptance row, the Host shall append exactly one redacted row through a fallible, E36-aware append-once operation with a permanent claim, before the task may be delivered, including after rotation and expiry, and shall count the claim in E36's rotation accounting.
- **R6 (43.5; OKR-7):** When an attempt is dispatched, it shall have its own durable id and a durable store marker for possible dispatch, so that an operator-authorised retry of a declared safe class is delivered under a new id, and a store marker committed before delivery means no log loss or expiry can make a possibly dispatched attempt look never sent.
- **R7 (43.6; OKR-7):** When a task ends, one store commit conditional on the current attempt shall record its outcome by a stated precedence of halt, answer, orphan and failure, publication shall be idempotent, the stored result shall be the redacted caller-facing text, and every read shall come through one path.
- **R8 (43.7; INV-11):** When a directed task is assigned or answered, the audit row shall hold metadata only, on both the installed and the native runner and in every exported evidence artifact, while the caller-facing result stays as peers see it today.
- **R9 (43.8; OKR-7, AD-9):** When the Host starts, recovery shall run once, with no runner required, writing missing rows, failing any task that needed an assertion, classifying each non-terminal task from its store dispatch marker and class, and failing every task whose target no longer exists, so no acknowledged task stays non-terminal.
- **R10 (43.9; OKR-1 holes 6 and 7):** When a door client retries a scoped key, or an A2A peer a scoped message id, after any acceptance or receipt crash boundary, restart or concurrent submission, the Host shall return the original task or a typed conflict and never accept a second task while the task is live or inside its published window; each hole closes only with its own offline witness.
- **R11 (43.10; INV-5, INV-11):** When task data is forgotten or purged, the Host shall erase sealed content, keys and indexes through a crash-recoverable protocol, fence and terminalize a live task before its mapping is replaced by a tombstone carrying its deadline, in one transaction, and refuse to report an unverifiable erasure complete.
- **R12 (43.11; INV-5):** When the Host is restored from backup, a generation manifest shall detect a task store out of step with the log, a missing store and a missing key, and fence; the undetectable paired restore and the unprevented downgrade (detected only from surviving evidence) shall be stated as claim boundaries.
- **R13 (43.12; INV-5):** Before any policy gate is built, the toolchain shall be pinned, run offline, and proven against the workspace's one Cedar version and the runtime's actual request environment.
- **R14 (43.13; INV-5):** When an operator policy is changed, the Host shall activate it only if the out-of-process analysis passes the approved schema and property matrix, keep the previous approved snapshot otherwise, boot from the snapshot after a restart, and take its first baseline from a local offline command that enables no ordinary command.
- **R15 (43.14; INV-4, INV-6):** The crash and model report, the `maos-policy-check` tool and the pinned cvc5 executable shall be release subjects that the current offline release verifier accepts and that fail on any change; the packages shall install the tool and solver so `maos policy approve` runs, with the solver's licence and digest pin recorded, and `maos preflight` shall say when either is absent or not the pinned one.
- **R16 (43.15; OKR-7, OKR-1):** When the release journey runs, it shall grade the frozen suite at every declared boundary, re-run all seven control-map legs, verify the model, trace and policy gates and the report, and record the kernel ledger.

## Story coverage

| Story | Owning requirement | Moves | Slice and prerequisites |
|---|---|---|---|
| 43.0 | R1 | OKR-7, INV-8 | Frozen cases selected for the ruling, manifest, evaluator, baseline; after 35.1; OD-1, OD-2, OD-3 |
| 43.1 | R2 | OKR-7 Excellent, I2 | Models, trace check, proof-boundary ADR; after 43.0; OD-4 |
| 43.2 | R3 | OKR-7, INV-5 | Opener, sealed store, atomic accept (library); after 43.1 |
| 43.3 | R4 | OKR-1 groundwork, INV-5 | Intake cutover, migration, one-time open, published window; after 43.2 |
| 43.4 | R5 | I2, OKR-7 | Append-once, claims, one retirement rule; after 43.3, 36.2A and 36.2D |
| 43.5 | R6 | OKR-7 | Attempt identity, dispatch marker, safe-class gate; after 43.4; OD-1 |
| 43.6 | R7 | OKR-7 | Terminal authority for the current attempt, one read path; after 43.5 |
| 43.7 | R8 | INV-11 | Content out of every audit row; after 43.6 |
| 43.8 | R9 | OKR-7 | Boot recovery; after 43.7; OD-1, OD-2 |
| 43.9 | R10 | OKR-1 holes 6 and 7 | One external witness, two legs; after 43.8 |
| 43.10 | R11 | INV-5, INV-11 | Erasure and purge; after 43.8 |
| 43.11 | R12 | INV-5 | Backup manifest, restore check, downgrade statement; after 43.10 |
| 43.12 | R13 | INV-5 | Policy toolchain and schema proof; after 43.0; OD-5 |
| 43.13 | R14 | INV-5 | Policy activation and snapshot; after 43.12; OD-5 |
| 43.14 | R15 | INV-4, INV-6 | Report, policy tool and pinned solver as release subjects, packaged; after 43.9, 43.10, 43.11, 43.13 and 36.7 |
| 43.15 | R16 | OKR-7, OKR-1 | Release journey, verification only; after 43.14 |

Sixteen slices, 43.0 to 43.15, against the PRD's fifteen (range 10 to 21): the opener and key custody are separated from intake cutover; attempt identity precedes the terminal commit and the row projection because both name the attempt; the hole 6 and hole 7 witnesses are one build with two independently failing legs; the policy toolchain proof is separated from persistent activation; the report producer is its own build so the release journey only verifies. Stories 43.0 to 43.2 can start on E35's 35.1; 43.4 waits for E36's 36.2A (the rotation byte counter) and 36.2D (the interlock); 43.14 waits for 36.7. 43.12 and 43.13 touch other files and may run beside 43.3 to 43.11 once the 43.0 fixture commit exists (AD-12).

## Operator decisions

Only what the parents do not settle and an engineer cannot decide. All five rows were decided by the operator on 2026-12-24, each as recommended; no story is held by a decision.

| ID | Question | Options and consequence | Recommendation | Holds | Status |
|---|---|---|---|---|---|
| OD-1 (PRD OQ-9) | Which interrupted tasks may be re-run, and who lists them? | A: none; every interrupted task fails; OKR-7 Good re-run cannot be shown and the fixture selects the all-fail cases. B: the operator lists class ids in `[host.tasks].replay_safe_classes`; a class also needs its runner to declare it `side_effect_free` or `effect_keyed` for that input; everything else fails. The only class that can qualify is `native.mira.peer_signal`, work that provably cannot call inference (a valid deterministic signal, re-run with no inference port); free text can bill a provider call and never qualifies. Good is shown on that class only. C: re-run every interrupted task; duplicates of outside effects become possible. | B, with the empty list as the default | 43.0, 43.5, 43.8 | Decided by the operator, 2026-12-24: B, with the empty list as the default |
| OD-2 (PRD OQ-17) | What must not happen twice? | A: a task record only; ignores executions and effects. B: a task record per scoped key, a terminal outcome, a delivery of one attempt, or a delivery of a class not listed under OD-1; effect observations are counted only against a receiver that enforces the effect key. C: exactly-once for any outside effect; impossible without receiver cooperation. | B; C is excluded | 43.0, 43.8 | Decided by the operator, 2026-12-24: B |
| OD-3 (PRD OQ-16) | Is the slice count right? | A: sixteen stories, 43.0 to 43.15. B: another count; the tickets and manifest are re-cut before the fixture freezes, so a frozen manifest is never re-cut. | A | 43.0 | Decided by the operator, 2026-12-24: A, sixteen stories |
| OD-4 | May TLC (`tla2tools.jar`, pinned at v1.7.4) and a Java runtime enter the repository's tooling as an offline development and CI tool? (Spine: each new dependency needs a ruling before the story that adds it.) | A: approve for 43.1 only; never linked into a shipped binary; digest, license and offline run recorded by 43.1. B: refuse; the PRD still requires a model checker (PRD E43 outcome), so the operator must name another one before 43.1; otherwise Excellent's "ordering model checked" is not claimed and the PRD requirement is recorded as unmet. | A | 43.1 | Decided by the operator, 2026-12-24: A |
| OD-5 | May `cedar-policy-symcc`, a cvc5 executable and the workspace's Cedar upgrade to 4.16.0 be added? | A: approve for 43.12; symcc and cvc5 only in an out-of-process tool, the Cedar move in the workspace after a decision-identical corpus replay. B: refuse; the policy gate stays concrete-case tests only and no symbolic-analysis claim is made (R13 and R14 shrink to that, which needs the operator's explicit approval of the narrower scope). | A | 43.12, 43.13 | Decided by the operator, 2026-12-24: A |

Decision (operator, 2026-12-24): OD-1 B with the empty `[host.tasks].replay_safe_classes` list as the default; OD-2 B; OD-3 A, sixteen stories 43.0 to 43.15; OD-4 A, TLC for 43.1 only; OD-5 A, `cedar-policy-symcc`, cvc5 and Cedar 4.16.0 for 43.12. Stories 43.0, 43.1, 43.5, 43.8, 43.12 and 43.13 are released; the golden set freezes for OD-1 B (cases as listed) and OD-2 B (cases as listed).

Accepted (operator, 2026-12-30): the release journey of story 43.15, as recorded in `docs/testing/e43-release-journey.md` with its limits. OKR-1 reads Good; its Excellent band is not claimed. The record says the conditions of OKR-7's Excellent band are met. The operator also ruled that releases ship cvc5's licence texts and library sources (story 43.14).

**Decided here, not asked:** a live task's key mapping never expires, and the replay window (7 days, a host key) starts at the terminal commit and is published on both interfaces and in the claim rows; result retention (30 days) as a host key, with the Host refusing a window longer than retention; no client epoch; the initial policy baseline is provisioned by a local offline command (`maos policy approve`), not a door verb; downgrade unsupported and not prevented, with after-the-fact detection; the policy-matrix baseline and widening authority; one Cedar version for runtime and proof; the safe-class mechanism (runner declares, operator lists); a maximum of two dispatches per task. The design's decision table gives each reason. The starting bands (PRD), SQLite and fencing (AD-8), store before log before delivery (AD-9) and the kernel ceiling (AD-1) are settled by the parents and not reopened.

## Boundaries, decisions and risks

E39 owns remote presentation of task states; E42 owns stop bounds and halt durability; E36 owns checkpoint, rotation and its interlock; E43 consumes their contracts. E43 does not assert that a third-party effect happened exactly once and does not use the signed log as a task journal. A halt that exists only in the in-memory registry cannot be recovered after a kill; a task in that position reads `failed` and never `completed`, and halt durability is E42's.

Legacy retry identity is limited: keys still in the live log are imported with an unchecked fingerprint until the replay window ends; a late retry of any key after its post-terminal window is a new request, as published; keys rotated away are lost and no pre-cutover key is claimed crash-safe. An unkeyed retry after a lost acknowledgement can create a second task, disclosed in the claim row. Restoring the task store, the log, the signer state and the marker together to one earlier point cannot be detected and is disclosed. An older binary is not prevented from running; what it accepted is imported by its surviving outcome and reported at the next start, and rows that rotated away before the upgrade are never seen.

Risks: disk full or uncertain fsync fences acceptance; a lost sealing key blocks re-run and never licenses plaintext; the crash suite uses a build with the `crash-points` feature, not the shipped binary; a policy model can omit entities or actions; SQLite durability depends on storage honouring sync; E36 scheduling can delay 43.4; a new Cedar version may change a decision; TLC and SymCC availability, licenses and offline operation are unverified.

## Exit journey

The frozen fixture is committed before the evaluator. An operator submits concurrent keyed door and peer requests and kills the daemon at each declared point, restarts through rotation and recovery, and observes one task per key, one outcome per committed id, a delivered safe retry and typed failures for the rest. A planted text and answer sentinel is absent from every audit row, segment and export on both runners and present only in the sealed store. Offline verification shows holes 6 and 7 closed with the other five legs re-run; the model's mutants fail; a forbidden policy change yields a replayable counterexample and a rejected policy survives a restart; erasure removes sealed content within its documented limits; the restore check fences each detectable mismatch; the signed report and kernel ledger are published. No story or epic exits on a missing witness or an undecided hold.
