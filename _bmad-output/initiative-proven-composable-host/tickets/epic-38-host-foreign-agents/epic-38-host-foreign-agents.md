---
type: epic
title: "Host foreign agents"
parent: initiative-proven-composable-host
covers: [R4]
okrs: [OKR-3]
invariants: [INV-1, INV-2, INV-3, INV-4, INV-5, INV-6, INV-7, INV-8, INV-9, INV-10, INV-11]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/solution-design-next-initiative-effort/solution-design-next-initiative-effort.md
companions:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml
refined: true
risk: high
---

# Host foreign agents

## Description

An operator can run an agent MAOS did not define under the capability, budget, approval, logging and halt controls a native Spirit has. This is E38 in the PRD's epic map. The feature is not a process launcher: a foreign agent is untrusted, runs in a T3 container with no host workspace, and every effect it can cause is decided by the Host before it happens.

## Outcome

An operator admits a signed foreign package, starts it with a budget, and watches a real agent finish a local task. A permitted effect arrives once; a denied effect, an effect held by a halt or a pending approval, and an effect after a stop never arrive at the receiving end. The evidence bundle verifies offline and names every decision without carrying a payload.

## Key results

| Measure | Passable | Good | Excellent | Read point |
|---|---|---|---|---|
| E38 governed hosting | One real agent completes the frozen local case; every denied, held-then-refused and post-stop effect is absent at the receiving end; the bundle verifies offline | Passable for the container form, the ACP form and the WASM imports, each on its own declared path with its fault witnesses | Good, with the hostile-agent fixtures reproduced by a reviewer from the committed instructions | E38 exit. These bands read E38's delivery; they do not score OKR-3 |
| OKR-3 real cases | A hosted, governed, externally called case with a verifiable bundle | Three cases across two protocols | Good plus a case run by someone outside the project, subject to OQ-14 | E40 exit. E39 delivers outside calling; E40 scores operator, user and LLM judge on the same frozen cases |

## Requirements

Each requirement has exactly one owning story. A prerequisite may provide machinery but does not own the requirement.

- R1 (owner 38.1, parent R4, AD-6, INV-10): One additive compatibility bump lands before any other E38 code: manifest schema 10, `[cli_wrapper]` 3 and WIT `maos:spirit@2.5.0`, with the container form, the ACP wrapper protocol, the fs-root, model and tool declarations, and the `inference` and `tool-call` imports exactly as the contract states. Schema 9, wrapper 2 and WIT 2.4.0 guests keep running; `ABI_VERSION` stays 1; the stability and ABI baselines are regenerated.
- R2 (owner 38.2, AD-5, AD-7, AD-15, INV-5): An operator admits a foreign package through the one launch gate that preflight, `validate --host` and boot share. The gate checks publisher, signature, manifest, the Host's `foreign_agents` switch, a verified lock pin selected by name (not the default entry), executable shape, declared scopes, fs roots that overlap no protected root, tools the operator classified free, an image that declares no volume and no health check, and the AD-5 budget policy in both switch positions, and it yields one form-specific verified artifact that the launch uses unchanged. An undecidable or mismatched input refuses before a process exists.
- R3 (owner 38.3, AD-3, AD-7, INV-2, INV-3): Every network operation of a foreign run, free routes included, is decided by the Host and authorized at the moment the proxy sends it: the permit binds the vetted destination, the effective request and its buffered body, is used once, and is re-fenced against halt and stop at the send. Provider credentials go only to the exact vetted provider authority, and a refusal logs a closed reason and Host identifiers, never the requested destination. No decision means no send. The decision is logged before it can be acted on; halt and approval refuse immediately in this story.
- R4 (owner 38.4, INV-3, INV-5): An operation that needs approval, or that arrives during a native halt, is held and never forwarded; it is bound to its run, session and turn, decided again after the approval or halt resolves, and refused on denial, expiry, a lost approval store, invalidation by cancellation or stop, or a resolution that arrives afterwards.
- R5 (owner 38.5, AD-7, INV-2): A foreign container starts under T3 from the admitted pin with no retained host workspace and no ambient home, credentials or mount, a Host shim whose digest is verified, and private disposable scratch. The shim completes an authenticated handshake with the Host before it spawns the agent with an explicit descriptor allow-list, then relays bounded messages in both directions over a per-run frame stream and serves the in-container provider endpoint, so an unpredictable request reaches the agent and back and the agent's ordinary SDK, which never holds the run's proxy bearer, produces an authorised arrival at the upstream. The image must declare no volume and no health check. Unsupported confinement, a digest mismatch, a missing executable or a failed handshake refuses the start.
- R6 (owner 38.6, OQ-13, INV-11): The Host runs the Agent Client Protocol v1 client against an admitted agent. It parses each message before anything is journaled and persists only allow-listed events; it treats tool notifications as observations and executes nothing because of them; it answers permission requests by operator policy and never grants a remembered decision; it advertises no client capability it does not mediate and refuses any other request; cancelling a turn invalidates the turn's holds before it is acknowledged.
- R7 (owner 38.7, INV-3): The only durable file effects a foreign agent can have are Host-performed reads and writes beneath held directory handles of operator-granted roots that overlap no protected root, each decided and logged before it is performed and each write held on an approval bound to its turn, path, length and content and re-checked at the moment of writing.
- R8 (owner 38.8, AD-5, AD-3): A WASM guest with a declared model or tool import reaches inference and tools only through Host-mediated imports that check the manifest declaration, policy, approval, halt and, for inference, the budget guard, and log before delivery; each billable attempt has one debit owner. An undeclared, uncapped, unpriced or over-budget inference, and any tool the operator has not classified free, refuses.
- R9 (owner 38.9, AD-13, INV-3): A stop of a foreign run fences its operations first, then revokes run authority, cancels in-flight work and the ACP turn, terminates the process tree and verifies termination, through hooks E42's shared stop sequence calls. A dispatched, unsettled operation is recorded ambiguous, never retried and never reported retracted. This story builds no second stop sequence and declares no timing bound.
- R10 (owner 38.10, INV-4, INV-6, INV-11): The frozen local real case runs end to end with the real agent and a deterministic local backend. The receiving end matches the expected effects by content and Host-issued operation id: each allowed effect exactly once in order, and none of a denied, held-then-refused, budget-refused or post-stop effect; the exported bundle verifies offline; its decoded rows hold no payload; every unsupported path is a claim boundary in `RELEASE-HOLDS.md`.

## Entry condition

Before E38 starts, the versioned real-case corpus is committed and frozen in the existing fixture register, with an order rule that lists only paths new to E38 (the checker walks the whole history of each listed path), so every implementation commit is a descendant of the freeze commit. Story 38.1 runs the existing `cargo xtask check-fixture-frozen` in its verify line; no gate is written and no story owns the corpus. It needs OD-1 first. The spine's "first story" (AD-6) and "before E38's first story" (AD-12) both hold with 38.1 as the bump. Details are in the contract.

## Stories and order

| Story | Owns | After | Delivery |
|---|---|---|---|
| 38.1 | R1 | entry condition | the single manifest, wrapper and WIT bump |
| 38.2 | R2 | 38.1; E35.5, 35.6, 35.7 | admission and the verified artifact |
| 38.3 | R3 | 38.2; E35.3 | the operation gate bound to the send |
| 38.4 | R4 | 38.3 | approval and halt holds |
| 38.5 | R5 | 38.2, 38.3 | confined launch, handshake, frame stream and provider transport |
| 38.6 | R6 | 38.4, 38.5 | the ACP client and safe journaling |
| 38.7 | R7 | 38.4, 38.6 | durable file operations |
| 38.8 | R8 | 38.1, 38.3, 38.4 | WASM inference and tool imports |
| 38.9 | R9 | 38.4, 38.5, 38.6 | foreign-run stop hooks |
| 38.10 | R10 | 38.6 to 38.9; E36 verifier | the real-case journey and claim boundaries |

38.8 may run beside 38.5 to 38.7: it touches `maos-wasm-host` and the router guard, not the proxy or launch code. The cross-epic prerequisites are in the story descriptions and the index entry, not in local `after` numbers.

## Constraints

- C1 (INV-2, spine AD-3): No connection opens except through the policed paths; a foreign run's proxy has no pass-through mode and no profile without a gate.
- C2 (INV-5, spine AD-11): Each control adds a closed failure-mode row and a fault witness in its own story; a control that cannot decide refuses.
- C3 (INV-6): No story closes on a stub or an unwitnessed claim. A fake agent may test controls; it never counts as the real case. A fake provider is fine.
- C4 (INV-11): No task text, agent message, tool content, stderr text, request body or credential reaches a journal row, an error crossing a trust boundary or the signed record.
- C5 (INV-9, spine AD-1): Forecast kernel delta is zero for every story (design, kernel ledger). A story that needs a kernel line stops, forecasts, states the non-kernel alternative it rejected and brings a same-story offset; the baseline re-pin, I9 scan and trust-boundary review follow. Actual deltas are not measured here.
- C6 (INV-10, spine AD-6): `ABI_VERSION` stays 1 and the N-1 window holds.
- C7 (spine AD-15): New Host settings are additive keys and an absent key is closed. The one exception is the existing `budget_refusal` rule, which applies to foreign agents as the spine states.
- C8 (spine AD-5): The budget precondition and guard apply to foreign agents and model-import guests, in both positions of the switch.
- C9 (spine AD-13): The shared stop sequence and its bound belong to E42; E38 supplies the foreign-run hooks only.
- C10 (proof contract): The container form, the frame stream and the shim are trust-boundary paths and owe one other-family review.

## Operator decisions

| ID | Question | Options and consequences | Recommendation | Holds |
|---|---|---|---|---|
| OD-1 | Which real foreign agent, build and licence is the real case, and where may its image be staged? | A: an ACP agent whose licence allows redistribution and CI staging; the witness runs in CI. B: an agent with a private licence, installed on the operator's machine; the witness runs there and CI runs only the fake-agent controls, with that recorded as a claim boundary. C: defer E38 until an agent is chosen; no E38 story starts. | A if a suitable agent exists, else B; the choice and the agent's licence terms go into the corpus provenance before the freeze | The entry condition, so every story |

Open (2026-12-24): OD-1 is not ruled. A shortlist of ACP agents whose licence allows redistribution and CI staging was delivered 2026-12-24 (recommendation Docker Agent v1.174.0, Apache-2.0; fallback stippi/code-assistant, MIT); the operator's choice is pending; no story starts before the choice and its licence terms are in the corpus provenance.

Decided here, not operator questions: ACP baseline is wire version 1 pinned to schema v1.39.0 (the spine fixes v1, `:334,:440`; v2 stays deferred until it freezes); the client is written in the repository with no SDK (the spine prefers small pieces, `:338`, so no DEP-1 ruling is sought); foreign budget policy follows AD-5 in both positions (no spine amendment is requested); the corpus is an entry condition, not a story; credentials follow the vetted provider authority; no billable tools in this epic; the user judge's name is E40's (PRD OQ-14, needed before grading), so it holds no E38 story.

## Boundaries

- E39 owns outside calling and halt carry; E40 owns export, the registry and the three-judge scoring including any local LLM judge; E41 owns signed skill and tool admission, so no claim is made here that a foreign agent's private skills are signed or scoped; E42 owns the shared stop sequence and its measured bound.
- Out: the container form has no durable file effect; no tool is billable (only operator-classified free tools are admitted); ACP `terminal/*` and other unadvertised client methods are refused; there is no host-binary ACP form; ACP v2; paid inference; the retained workspace of existing Workers (E35 governs them).
- Touch point: `docs/adr/ADR-069-kernel-core-envelope-through-v1.md` needs the 2026-12-18 amendment only if a story proves it needs a kernel line; owner: operator.
- Touch point: `xtask/frozen-fixtures.toml` and `crates/maos-eval/fixtures/real-case-v1/`; owner: operator with the corpus author.
- Must not change: the log is written before delivery; payloads stay out of signed records; existing CLI Worker behaviour.

## Done when

- E38 governed hosting reads Passable or better, Good the target, each with its receiving-end witness.
- The entry condition held before 38.1, and the frozen corpus is unchanged at exit.
- Each control this epic adds has its failure-mode row and a named fault witness; `RELEASE-HOLDS.md` records every unsupported path.
- The epic exits through the hermetic journey of 38.10; the five feature shapes, air-gap included, still compile.
- The kernel ledger shows each story at zero or below with actuals measured as the gate measures.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R4)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, sections OKRs (OKR-3), Invariants, Epic map (E38), Open questions (OQ-13, OQ-14)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-1, AD-3, AD-5, AD-6, AD-7, AD-11, AD-12, AD-13, AD-15)
- architecture — _bmad-output/initiative-proven-composable-host/solution-design-next-initiative-effort/solution-design-next-initiative-effort.md, section Per-capability architecture (C2-3)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents.md; contract.yaml beside it
- neighbours — E35 contract.yaml (publisher_trust, launch_preflight, failure_mode_table, host_configuration); E36 contract.yaml (evidence_bundle, verifier); E42 epic (shared stop)

## Notes

- Open (OD-1, 2026-12-24): which real agent is the real case is not ruled; a shortlist was delivered 2026-12-24 (recommendation Docker Agent v1.174.0, Apache-2.0; fallback stippi/code-assistant, MIT); the operator's choice is pending.
- Decision (design D6): the frame stream rides the run's proxy socket; the T3 `--interactive` alternative is rejected with its +16 forecast and is not taken.
- Decision (design D1): both foreign forms run in T3 from a locked pin; a host-binary ACP form is not offered because no confinement exists for it.
- Decision (design D10): a proxy-originated attempt is debited by the Worker meter and a Host-originated one by the guarded router driver; never both.
- Decision (spine AD-5, `:217-221`): the same warning and refusal policy applies to foreign agents and model-import guests; foreign refusal is not unconditional.
- Ownership (PRD `:65,266-275`; E39 and E40 epics): E39 owns outside calling and E40 owns scoring, so no E38 assertion depends on either.
