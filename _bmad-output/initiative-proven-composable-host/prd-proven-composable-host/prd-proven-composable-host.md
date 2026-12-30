---
title: "MAOS: Proven and Composable Host"
template: prd
label: "Initiative PRD"
version: 1.5.0
status: final
created: "2026-12-18"
updated: "2026-12-30"
sources:
  - _bmad-output/initiative-maos/research-agent-substrate-landscape-and-maos-next/research-agent-substrate-landscape-and-maos-next.md
  - _bmad-output/initiative-proven-composable-host/solution-design-next-initiative-effort/solution-design-next-initiative-effort.md
  - _bmad-output/initiative-maos/initiative-maos.md
  - _bmad-output/initiative-maos/archive-v6/planning-artifacts/prd/executive-summary.md
  - _bmad-output/initiative-maos/archive-v6/planning-artifacts/prd/success-criteria.md
  - docs/invariants/
  - operator answers, 2026-12-18 (four batches)
reviewed: "Standard depth: one combined rubric and fresh-reader pass by a separate reviewer; nine findings, all settled"
---

# MAOS: Proven and Composable Host

## Table of Contents

- [Problem and users](#problem-and-users): who this is for, what it costs them, why now
- [OKRs](#okrs): eight key results with three bands each, counter-metrics, who judges
- [Scope and non-goals](#scope-and-non-goals): in, later, never; what changes in the existing product; size
- [Invariants](#invariants): eleven pass-or-fail rules every epic inherits, including the kernel ruling
- [Shared nouns and seams](#shared-nouns-and-seams): the nouns several epics touch, and the outside systems
- [Journeys](#journeys): four end-to-end flows with the epic that carries each step
- [Epic map](#epic-map): E35 to E44, sizes, what each needs, the first epic
- [Deferred decisions and risks](#deferred-decisions-and-risks): seventeen open questions with owners, risks to the whole
- [Assumptions](#assumptions): what John guessed and the operator has not confirmed

## Problem and users

**Readers and inputs.** For the operator, Sofia when she slices, Winston, and the coding agents that build under it. It builds on the [research report](../../initiative-maos/research-agent-substrate-landscape-and-maos-next/research-agent-substrate-landscape-and-maos-next.md) (section C2, items 1, 2, 3, 5, 6, 7 and 9), [Winston's effort assessment](../solution-design-next-initiative-effort/solution-design-next-initiative-effort.md), the [current initiative ticket](../../initiative-maos/initiative-maos.md) and the [source PRD](../../initiative-maos/archive-v6/planning-artifacts/prd/index.md).

**The problem.** MAOS at `v1.1.0` has the mechanisms it set out to build and has not proven them. Its fourteen kernel invariants are recorded as asserted. Three of its own claims have recorded holes: outbound policy does not cover provider, registry and MCP endpoints, the control door does not authenticate the operator, and a Spirit without a budget is unmetered. The audit log is signed per segment at rotation with no external anchor. A team cannot bring an agent MAOS did not define. A directed task does not survive a restart. Standing a Host up is manual.

**Who has it worst.** An operator who runs a self-hosted Host for a team that gets audited (the enterprise-server journey in the source PRD). In the operator's words, the cost today is "setting up? and connection red tapes?". What they want instead is "a ready to use environment".

**What this is.** One initiative that makes MAOS's existing claims hold, makes its evidence checkable by a third party, lets it host and be reached by agents it did not define, and gets an operator to a ready environment without assembling it by hand.

**Why now.** Signed agent records are turning into a shared feature: a cloud vendor announced one in October 2026 and an IETF draft specifies receipts. No self-hosted form of the hyperscalers' managed runtimes was found. The window for a self-hosted Host whose claims hold is open and narrowing (research report, cross-dimension insight 1).

**Not served here.** A first outside user, third-party authors as a growth target, and anyone who needs a managed cloud service.

## OKRs

**What the operator asked to see proven:** "show enterprise level, prove with real cases and definitive evidences. me and users and llm judges will judge them. evaluator required with golden sets earlier declared."

The operator accepted the bands below on 2026-12-18 as the starting contract. Each epic's inception sharpens the bands that epic moves (OQ-4). "Today" comes from the research report and Winston's assessment.

**Objective 1. An auditor can check what a Host did without trusting the Host.**

| Id | Measure | Today | Passable | Good | Excellent | How it is measured, and when | Epics |
|---|---|---|---|---|---|---|---|
| **OKR-1 Claims without holes** | Named claim holes closed, each with a re-derived witness | 7 open | Outbound, operator and metering holes closed | All 7 closed | All 7 held by a fault-injection test in CI | `RELEASE-HOLDS.md` rows and the `maos verify --offline` control map; read at each release bundle | E35, E43 |
| **OKR-2 Evidence a third party can verify** | Share of logged actions that verify offline up to the latest signed checkpoint | Rows unsigned until rotation; no anchor; replay does not verify | 100% up to the latest checkpoint, with the project's standalone verifier | Plus an external witness cosignature, and a truncated tail is detected in test | Verified by a tool this project did not write | Verification run over a real-case evidence bundle; read per release | E36, E37 |

**Objective 2. An operator can stand a Host up, run an agent MAOS did not define under the same governance, and reach it from another substrate.**

| Id | Measure | Today | Passable | Good | Excellent | How it is measured, and when | Epics |
|---|---|---|---|---|---|---|---|
| **OKR-3 Real cases** | Real cases run end to end: a foreign agent hosted, governed, called from outside, leaving a verifiable evidence bundle | 0 | 1 case | 3 cases across 2 protocols | Good, plus 1 of the cases run by someone outside the project (not agreed until OQ-14 settles) | Each case scored against a golden set by the operator, a user and an LLM judge; read when E40 exits | E38, E39, E40 |
| **OKR-4 Admitted skills and tools are signed and scoped** | Share of admitted skills and MCP servers with a verified signature and a declared capability manifest | Skills are opaque and unsigned | 100% for tools MAOS mediates; unsigned is refused | Plus the Spirit's token is narrowed to the manifest while the skill runs, for MAOS-mediated tools and WASM guests | Plus skills inside CLI Workers | Admission log, plus a runtime test that a call outside the manifest is refused; read per release | E41 |
| **OKR-8 Ready environment** | Time from an empty machine to an environment that passes its own check | Never measured; setup is manual | Reached by an agent following the setup skill with defaults, with no manual step outside it | In 30 minutes or less | In 10 minutes or less | Timed runs of the setup skill's scripted follower on a clean machine; read when E44 exits. A script is not an agent, so these runs give a floor and no band: OKR-8 reads "not scored" until the operator approves an agent run (E44 OD-5) | E44 |

**Objective 3. Oversight is measured, not asserted.**

| Id | Measure | Today | Passable | Good | Excellent | How it is measured, and when | Epics |
|---|---|---|---|---|---|---|---|
| **OKR-5 Halt accuracy** | Precision and recall of a halt, per halt-capable reference Spirit, on the repository's own frozen golden set `halt-accuracy-v1`, labelled by the operator and a second labeller blind to the Spirit, read on the model-driven stratum and published with its 95% interval | Not published; only one Spirit can raise a halt | Published for 1 Spirit | Precision at or above 0.80 | Precision at or above 0.90, recall published beside it | Evaluator run on a golden set declared in advance; read when E42 exits | E42 |
| **OKR-6 Stop bound** | Time from revocation to no further effects from in-flight work, P99 | Not measured | Measured and published with a declared bound | At or under 1 s | At or under 100 ms | Stop-latency harness in CI; read per release | E42 |
| **OKR-7 Tasks survive a crash** | Share of accepted tasks that, after a daemon crash, are re-run or explicitly failed, with no duplicates (what counts as a duplicate is OQ-17) | Interrupted tasks are not re-run; two idempotency gaps | 100% get an explicit outcome and 0 duplicates in the crash-injection suite | Plus re-run according to a declared policy | Holds for a kill at every write boundary, with the ordering model-checked | Crash-injection suite; read per release | E43 |

**Counter-metrics.**

- **Kernel crate lines** keep OKR-1, OKR-3 and OKR-6 honest: every story that grows `maos-kernel-core` owes size-optimisation work (INV-9).
- **Setup time (OKR-8)** keeps OKR-1 and OKR-2 honest: hardening must not lengthen setup.
- **Over-halting on solvable tasks** keeps OKR-5 honest.
- **Log write latency and disk growth** keep OKR-2 honest.

## Scope and non-goals

**In now.**

- Close the recorded holes in claims MAOS already makes.
- Evidence a third party can verify: signed checkpoints, an external anchor, more than one signature algorithm, verification on replay, receipt export, retention, SBOM and SLSA.
- Host agents MAOS did not define, and be reachable and portable from other substrates.
- Signed, capability-scoped skills and tools.
- Measured halt and a provable stop.
- Durable tasks and checked ordering invariants.
- Assisted setup to a ready-to-use environment.

**Later, with what would bring each in.**

- First-outside-user measurements and listings: once OKR-3 has a real case to show.
- Workload identity and delegation chains: when a named adopter needs it, or the cloud registry in E40 requires it.
- A microVM tier, disconnected-first operation, memory provenance, a regulatory evidence pack, a stand-alone gateway: each stays a spike in the research report.

**Never.**

- A MAOS-only receipt format, or per-row post-quantum signatures.
- The signed log used as the task journal.
- A MAOS-run marketplace or a visual builder.
- Checked invariants presented as a selling point.

**What changes in the existing product.**

| | Items |
|---|---|
| Stays as it is | Spirit ABI 1 and the LTS commitments in `STABILITY.md`; the definitions of I1 to I14; the proof contract; the three postures; the existing Spirits |
| Changes | Outbound policy coverage; door authentication; task acceptance; audit segment and bundle schemas to v2; manifest schema 9 to 10; WIT 2.4.0 to 2.5.0; the kernel line alarm (INV-9) |
| Added | Hosting foreign agents; reachability and export; signed checkpoints and an external anchor; a task store; skill and tool admission; published halt and stop measures; checked orderings; assisted setup |
| Must not change | The log is written before delivery; payloads stay redacted out of the signed log; `ABI_VERSION` stays 1; evidence bundles already issued stay verifiable |

**Size.** Winston sizes the first nine epics at about 78 stories, range 57 to 106. E44 is not sized (OQ-3). Epics 23 to 30 delivered 37 stories between them, so this is more than twice everything the current tree has finished. Winston's order is three waves. Wave 1 is the release to prove first: the outbound, metering, pin and validation slices of E35, E36, the store and accept work in E43 with its ordering model, and the policy analysis in E43. E35's off-host door comes in wave 2. The epic map names which slice of E35 each later epic waits for.

## Invariants

The operator's words: "you know it. composable. auditable, governance of enterprise level. no gaps in implementation. no drift from the objectives." The operator accepted all eleven rules on 2026-12-18.

- **INV-1 — Kernel invariants inherited:** I1 to I14 stay in force as defined in `docs/invariants/`.
- **INV-2 — Mediated or refused:** no Spirit, Worker, foreign agent or skill produces an outbound effect on a path that policy does not cover.
- **INV-3 — Same governance for foreign agents:** an agent MAOS did not define runs under the same capability mediation, logging, approval and halt as a native Spirit, with no exempt path.
- **INV-4 — Verifiable offline:** every evidence artifact this initiative adds verifies offline with a standalone verifier and names its signature algorithm.
- **INV-5 — Fail closed:** every control declares its failure mode, and a control that cannot decide refuses the action it guards. When the external witness cannot be reached, the Host keeps working and logging, marks those checkpoints as not externally witnessed, and never claims witnessing for them.
- **INV-6 — No gaps in implementation:** no story closes on a stub, a placeholder, or a claim without a re-derived witness. What is not built is recorded as a claim boundary in `RELEASE-HOLDS.md`.
- **INV-7 — No drift from the objectives:** every story names the key result or invariant it moves. Work that moves none is not filed under this initiative.
- **INV-8 — Golden sets first:** no key result is graded by an evaluator whose golden set was not committed before the first story of the epic that moves it.
- **INV-9 — Kernel envelope:** `maos-kernel-core` may cross its 23,000-line alarm during this initiative (operator ruling, 2026-12-18). Every story that grows it is paired with size-optimisation work. The 24,000 ceiling holds unless a further operator ruling raises it because optimisation cannot hold it. Recorded size is 22,918 lines.
- **INV-10 — Compatibility:** `ABI_VERSION` stays 1, the LTS commitments hold, and evidence already issued stays verifiable.
- **INV-11 — Payloads out of the signed log:** task text and payloads are never written into signed, immutable records.

## Shared nouns and seams

| Noun | What it is | Major states | Record held by | Epics |
|---|---|---|---|---|
| Host | One MAOS daemon and its data root | running, quiesced | The Host | all |
| Spirit | An agent loaded against the Spirit ABI | loaded, running, paused, halted, unloaded | Lifecycle journal | all |
| Worker | A subprocess that runs a delegated task | bound, running, exited, orphaned | Transparency Log | E35, E38, E43 |
| Foreign agent | An agent MAOS did not define, hosted on this Host as a container Spirit or an ACP Worker | admitted, running, stopped, refused | Transparency Log | E38, E39, E41, E42 |
| Exported Spirit | A MAOS Spirit packaged to run on another runtime; once it runs there, that runtime governs it, not this Host | packaged, published | OCI registry | E40 |
| Transparency Log | The record written before any delivery | live, rotated | `maos-iac` | E35, E36, E37, E43 |
| Checkpoint | A signed head of the log between rotations (new) | signed, cosigned, anchored | `maos-audit` | E36, E37 |
| Evidence bundle | An export a third party verifies offline | issued, verified, refused | `maos-audit` | E36, E37, E42 |
| Directed task | Work addressed to a Spirit | accepted, queued, running, completed, failed, halted, interrupted | Task store (new) | E39, E42, E43 |
| Capability token | The scoped right to act | minted, narrowed, revoked, expired | Kernel | E35, E41, E42 |
| Skill or tool manifest | A signed declaration of what a skill or MCP server may do (new) | admitted, refused, revoked | Registry | E38, E41 |
| Halt | A stop raised for lack of grounds | raised, resolved three ways | Transparency Log | E39, E42 |
| Stop | A revocation that prevents further effects | requested, effective | Transparency Log | E35, E40, E42 |
| Claim boundary | A recorded limit on what MAOS asserts | open, closed with a witness | `RELEASE-HOLDS.md` | E35, E36, E43 |
| Golden set | Cases and expected outcomes, committed before build | declared, frozen, used | The repository | E39, E42, E44 |

```mermaid
stateDiagram-v2
  [*] --> accepted
  accepted --> queued
  queued --> running
  running --> completed
  running --> failed
  running --> halted
  running --> interrupted: daemon crash
  interrupted --> queued: re-run by policy
  interrupted --> failed: explicit failure
  completed --> [*]
  failed --> [*]
  halted --> [*]
```

*A directed task's lifecycle. The two exits from `interrupted` are new; today an interrupted task stays interrupted.*

**Seams.**

| Outside system | What crosses | Who owns the other side |
|---|---|---|
| Witness for log checkpoints (C2SP format) | Checkpoints out, cosignatures in | A witness operator, not chosen (OQ-10) |
| MCP clients and servers (revision 2026-07-28) | Tool calls in both directions, `input_required` results | The MCP project |
| A2A peers (1.0.x) | Tasks, signed Agent Cards, the input-required state | The A2A project |
| ACP agents and the ACP Registry | Prompt turns, permission requests, stop reasons | Zed and JetBrains; v2 is not frozen |
| A cloud agent registry | Registration out, quarantine signal in | AWS, Google or Microsoft, not chosen (OQ-13) |
| OAuth and OIDC providers | User-delegated tokens, operator assertions | The adopter's identity team |
| OCI registries | Exported Spirit images, SBOM and provenance | The registry operator |
| Cedar | Operator policy and its symbolic analysis | The Cedar project |
| Agents that run the setup skill | The skill in, a checked environment out | Whichever agent the operator already uses (OQ-1) |

```mermaid
flowchart LR
  subgraph Host
    K[Kernel: capability mediation]
    L[Transparency Log and checkpoints]
    T[Task store]
    S[Spirits and foreign agents]
  end
  S --> K --> L
  K --> T
  L -- checkpoints --> W[Witness]
  W -- cosignatures --> L
  C[MCP, A2A and ACP callers] -- tasks, halt states --> K
  K -- tool calls --> M[MCP servers]
  R[Cloud registry] -- quarantine --> K
  K -- registration --> R
  L -- evidence bundle --> A[Auditor's verifier]
  I[OAuth and OIDC] -- tokens --> K
  X[Agent running the setup skill] -- assembles and checks --> Host
```

*What moves between a Host and the systems outside this work.*

## Journeys

The operator accepted UJ-1 to UJ-3 as John structured them and asked for UJ-4.

- **UJ-1 — Bring an agent we already use.** Dana, an operator for an audited team, starts with an agent her team already runs elsewhere. She gets it running on her Host under her policy. Steps: admit the agent as a container Spirit or an ACP Worker (E38); a skill it wants is refused for a missing signature, then admitted once signed (E41); every outbound call it makes is policy-checked and metered (E35); a colleague's tool calls it over MCP or A2A (E39).
- **UJ-2 — Hand the auditor proof.** The team's auditor starts with a question about what an agent did last month. They get an evidence bundle they verify on their own machine. Steps: Dana exports the bundle (E36); the auditor's verifier checks signatures and checkpoints offline (E36), then the external cosignature (E37); the control map shows which claims are closed and which are boundaries (E35).
- **UJ-3 — Something goes wrong and stays under control.** Dana starts with a Host that crashed mid-task and an agent that later lacks grounds to continue. She gets explicit outcomes and a stop she can time. Steps: after restart every accepted task is re-run or explicitly failed (E43); the agent halts and the remote caller sees a needs-input state, not a timeout (E42, E39); Dana revokes it and the stop takes effect within the published bound (E42).
- **UJ-4 — From an empty machine to a ready environment.** Dana starts with no MAOS installed. She gets "a ready to use environment". Steps: an agent she already uses follows the MAOS setup skill, interactively, with defaults (E44); the environment checks itself and reports what is ready (E44); the door, policy and metering it sets up are the hardened ones (E35). Unresolved: the flow presumes Dana already has an agent that can follow a skill before any Host exists (OQ-1).

## Epic map

Ten epics, numbered after the current E34: Winston's nine as the operator chose, plus assisted setup. The nine sum to Winston's 78 stories. Where he sized a whole capability, the per-epic counts are John's split of his breakdown table.

| Epic | From research item | Stories | Needs first |
|---|---|---|---|
| E35 Claims that hold | 1 | 10 (8 to 13) | nothing |
| E36 Evidence core | 2 | about 7 | nothing |
| E37 Anchor, algorithms and evidence tail | 2 | about 10 | E35's outbound slice; E36 |
| E38 Host foreign agents | 3 | 8 | E35's outbound and metering slices |
| E39 Reachable from other substrates | 3 | 7 | E35's outbound slice and door listener; E43 |
| E40 Export and registry | 3 | 4 | E38, E39 |
| E41 Signed, capability-scoped skills and tools | 5 | 7 (5 to 10) | E37's signature envelope; E38 |
| E42 Measured oversight: halt and stop | 6 | 10 (7 to 14) | E35's door; E43; E39 for the benchmark |
| E43 Durable tasks and checked ordering | 7 and 9 | 15 (10 to 21) | nothing |
| E44 Assisted setup | operator, 2026-12-18 | not sized | all of E35 |

### E35 — Claims that hold
Closes the recorded holes for an operator who must defend what the Host claims. Checkable outcome: every outbound path is policy-checked, the door authenticates a named operator, and no Spirit runs unmetered. Moves OKR-1.

Saved for this epic:
- Outbound policy on provider, registry and configured MCP endpoints.
- A named, authenticated operator at an off-host door. Winston: build the TLS listener once, here, and reuse it in E39.
- Every Spirit metered, with a budget that fails closed.
- A publisher pin that resists a registry-root writer.
- Validation that guarantees launch.

### E36 — Evidence core
Gives an auditor a log they can verify up to a signed head, with no outside party needed. Checkable outcome: a bundle verifies offline up to the latest signed checkpoint. Moves OKR-2 to Passable.

Saved for this epic:
- Signed checkpoints between rotations; verification on replay.
- Retention floor of six months or more with bounded disk.
- SBOM and SLSA provenance.

### E37 — Anchor, algorithms and evidence tail
Adds an outside witness and a second signature algorithm. Checkable outcome: a checkpoint carries an external cosignature and a truncated tail is detected. Moves OKR-2 to Good.

Saved for this epic:
- External anchor in the C2SP checkpoint and witness format, with an offline mode.
- A set of signature algorithms in place of the single `Ed25519` value; sign checkpoints, not rows.
- Receipt export in a format other tools read.
- The witness gaps on I1, I2 and I4.
- Winston: the shared signature envelope is decided here and E41 reuses it.

### E38 — Host foreign agents
Lets an operator run an agent MAOS did not define. Checkable outcome: one foreign agent runs under policy and metering. Moves OKR-3.

Saved for this epic:
- Container Spirit form; ACP client; model and tool imports for the WASM form.

### E39 — Reachable from other substrates
Lets another substrate call a MAOS agent and see its state. Checkable outcome: an outside caller runs a task over MCP or A2A and sees a halt as a needs-input state. Moves OKR-3.

Saved for this epic:
- MCP server face and MCP 2026-07-28 conformance; user-delegated OAuth.
- A2A conformance with enforced signed-card verification.
- Carry a halt to remote callers over A2A, MCP and ACP.

### E40 — Export and registry
Lets a Spirit leave and lets a cloud control plane see the Host. Checkable outcome: an exported Spirit image runs elsewhere, and a registry quarantine stops the agent locally. Moves OKR-3.

Saved for this epic:
- Export a Spirit as a container image with an A2A card.
- Register in a cloud registry and treat its quarantine as a local stop.

### E41 — Signed, capability-scoped skills and tools
Stops an unsigned or over-reaching skill or MCP server at admission. Checkable outcome: an unsigned skill is refused, and a signed one runs with the Spirit's token narrowed to its manifest. Moves OKR-4.

Saved for this epic:
- Signature and declared capability manifest at admission.
- Token narrowed to the manifest while the skill runs.
- Propose the signature extension to the Agent Skills project.

### E42 — Measured oversight: halt and stop
Gives the operator numbers for halting and stopping. Checkable outcome: published halt precision and recall for one Spirit, and a measured stop bound. Moves OKR-5 and OKR-6.

Saved for this epic:
- Halt accuracy on the repository's own golden set, declared in advance (OQ-5, settled).
- Revocation that prevents further effects from in-flight work within a measured time.
- A declared failure mode for every control, proven by fault injection.

### E43 — Durable tasks and checked ordering
Makes an accepted task survive a restart and checks the orderings that claim rests on. Checkable outcome: after a kill, every accepted task is re-run or explicitly failed, none is duplicated, and a model checker passes log-before-deliver and idempotent acceptance. Moves OKR-7 and OKR-1.

Saved for this epic:
- A sealed task store holding task text and state, joined to the log by task ID.
- Re-run or explicitly fail interrupted tasks; wait for fsync on accept.
- Atomic accept and idempotency-key rows; a durable A2A `messageId` map.
- Model-check log-before-deliver and idempotent task acceptance, before the store design is final.
- Cedar symbolic analysis of operator policy changes; state the proof boundary.

### E44 — Assisted setup
Gets an operator from an empty machine to a ready environment. Checkable outcome: the setup skill's scripted follower reaches an environment that passes its own check, with no manual step outside the skill. Measures the OKR-8 floor; claims no OKR-8 band.

Saved for this epic:
- "a ready to use environent."
- "not sure how we provide an agent before maos environment is up. chicken and egg problem.."
- "could be skill for other agents to follow an set up interactively with defaults."
- "auto assemble environment with agentic intelligence can be great."

**First epic: E35**, the operator's choice. Its outbound slice gates E37, E38 and E39, its metering slice gates E38, and its door gates E39 and E42.

## Deferred decisions and risks

| Id | Decision or question | Who settles it | Needed by |
|---|---|---|---|
| **OQ-1 Setup bootstrap** | How an agent helps before a Host exists. The operator's candidate is a skill that other agents follow | Winston, at E44's inception | Before E44 is sliced |
| **OQ-2 Connection red tape** | Which approvals and connections the operator means | Operator | E44's inception |
| **OQ-3 Size of E44** | Not sized by Winston | Winston | Before E44 is scheduled |
| **OQ-4 Band sharpening** | Each epic's inception sharpens the bands it moves | Operator | Each epic's inception |
| **OQ-5 Halt benchmark** | Settled 2026-12-25 (E42 OD-1 A): no public benchmark; the repository's own set `halt-accuracy-v1`, with Butler as the reference Spirit. The second labeller is not named yet | Operator | The labeller: before E42 freezes the set |
| **OQ-6 Kernel ruling record** | Enter the 2026-12-18 ruling where the project records rulings, and define what size-optimisation work is owed per story | Operator | Before the first story that grows the kernel |
| **OQ-7 Off-host door** | TLS with an operator assertion, or mutual TLS | Operator, security reviewer | E35 |
| **OQ-8 Unmetered Spirits** | Refused, or given a default cap | Operator | E35 |
| **OQ-9 Re-run policy** | Which interrupted tasks may be re-run, and who flags them | Operator | E43 |
| **OQ-10 Witness and algorithms** | Which witness to test against, and whether ML-DSA is required on day one | Operator | E37 |
| **OQ-11 Narrowing inside CLI Workers** | Whether token narrowing covers skills MAOS cannot observe | Winston | E41 |
| **OQ-12 LTS and schema bumps** | Whether the schema and WIT bumps fit the LTS commitment | Operator | Before E37 and E38 |
| **OQ-13 Registry and ACP v2** | Which cloud registry first; whether to wait for ACP v2 to freeze | Operator | E40 for the registry, E38 for ACP |
| **OQ-14 Who the users are** | The operator named "users" as judges; outside users are out of scope | Operator | Before OKR-3 is graded |
| **OQ-15 Dates and builders** | No date or team was given | Operator | Before wave 1 is scheduled |
| **OQ-16 Epic sizes** | Winston's text says six to eleven stories per epic; his breakdown gives four (E40) to fifteen (E43) | Operator, with Winston | E40's and E43's inception |
| **OQ-17 Duplicates after a crash** | What must not happen twice: a task record, an execution, or an outside effect | Operator | E43's inception |

**Risks to the whole.**

- **Size.** About 78 stories plus an unsized epic, against 37 delivered so far. Handling: build in Winston's three waves and prove wave 1 first.
- **Kernel growth.** The crate is 82 lines under its alarm, and the capabilities' worst cases sum to about 700 lines. Handling: INV-9 and OQ-6.
- **Unfrozen standards.** ACP v2, the C2SP editor's copies and the IETF receipt draft can change. Handling: start with A2A and MCP, which are frozen, and keep a seam.
- **Evidence may not differentiate.** The research red team found a vendor announcement and competing projects, and buyer demand is not established. Handling: build it because the claims need it, and do not promise differentiation.
- **Judges.** LLM judges are only as good as their golden sets. Handling: INV-8.
- **Halt golden set.** The project writes and labels its own set, so the score is not comparable with outside results. Handling: a labeller blind to the Spirit, and a test split sealed before the first run (OQ-5).
- **Setup has no design.** E44 rests on an idea with an unsolved bootstrap. Handling: OQ-1 before it is sliced.

## Assumptions

John's guesses that the operator has not confirmed one by one. The operator accepted the OKR tables as a starting contract, so the numbers below are sharpened at inception under OQ-4.

- **Problem and users:** "connection red tapes" is read as the approvals needed before a Host may connect to a team's systems (OQ-2).
- **OKR-3, Excellent:** a case run by someone outside the project may not apply while outside users are out of scope (OQ-14).
- **OKR-5, Good:** the 0.80 precision floor is taken from the source PRD's 80% halt-acceptance target.
- **OKR-6:** the 1 s and 100 ms bounds are John's numbers.
- **OKR-8:** the 30-minute band is the source PRD's first-30-minutes test; the 10-minute band is John's.
- **Scope, what changes:** the manifest, WIT and audit schema version bumps are as Winston proposes them.
- **Shared nouns:** golden sets are kept in the repository. An exported Spirit is governed by the runtime that runs it, not by the Host it came from.
- **Epic map:** the story counts for E36 to E40 and for E43 are John's split of Winston's per-capability breakdown.
