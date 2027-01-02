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

- R11 (owner 38.11, INV-2, INV-3, INV-5, INV-11; moved from E39's v1.0.0 39.7): A foreign Spirit is a directed-task target. One task is one fresh ACP session; the run's operation rows carry the task id and attempt id; `end_turn` alone completes a task, every other outcome maps through a closed table of existing reason words, and an unknown one never completes; agent text reaches the artifact only; a pending hold or a native halt keeps the task running and is readable by Spirit; the foreign class is never re-run. E38 builds the runner, E39 the faces.

## Entry condition

Before E38 starts, the versioned real-case corpus is committed and frozen in the existing fixture register, with an order rule that lists only paths new to E38 (the checker walks the whole history of each listed path), so every implementation commit is a descendant of the freeze commit. Story 38.1 runs the existing `cargo xtask check-fixture-frozen` in its verify line; no gate is written and no story owns the corpus. OD-1 to OD-4 are all ruled (operator, 2026-12-25), so nothing holds the freeze but the corpus work itself: it is a buildable task with a fixed file list, order and register rows in the architecture document ("The corpus freeze task"), and its first acceptance is the proof that the image digest reproduces. The spine's "first story" (AD-6) and "before E38's first story" (AD-12) both hold with 38.1 as the bump. Details are in the contract.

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
| 38.11 | R11 | 38.4, 38.5, 38.6, 38.9; E43.5 | a foreign agent as a directed-task target (moved from E39; E39's 39.8 and 39.9 follow it) |

38.8 may run beside 38.5 to 38.7: it touches `maos-wasm-host` and the router guard, not the proxy or launch code. The cross-epic prerequisites are in the story descriptions and the index entry, not in local `after` numbers.

## Real agent and paid model calls

No E38 story needs a paid model call. The real agent talks to the corpus backend, a local deterministic OpenAI-compatible server that answers `POST /v1/chat/completions` with scripted server-sent events, scripted tool calls and a final usage chunk, and fails the run on a request it has no script for. This is the replayed alternative: the agent's own record and replay flags exist on `run` and not on `serve acp` (`cmd/root/acp.go:32-33`), so replay is at the backend. A paid call can enter only through OD-4 B, once, to author the scripts; it is never a gate.

| Story | Real agent in its witnesses | Paid call | Replayed alternative |
|---|---|---|---|
| 38.1 | No | None | Not needed |
| 38.2 | Its image configuration only (`image inspect`) | None | Not needed |
| 38.3 | No | None | Listening stubs that count connections and bytes |
| 38.4 | No | None | The same stubs |
| 38.5 | Yes: first step, nonce round trip, one real SDK request | None | One scripted reply to one `chat/completions` request |
| 38.6 | Yes for the recorded transcripts; the hostile agent is a fixture | None | Transcripts recorded from the real agent against the scripted backend, replayed into the client |
| 38.7 | Yes for one read and one write turn; fixtures for the rest | None | Scripted tool-call turns for `read_file` and `write_file` |
| 38.8 | No (WASM guest) | None | A local stub for the model and tool endpoints |
| 38.9 | One stop of a real run; hostile children are fixtures | None | A scripted turn that holds a tool call open |
| 38.10 | Yes, every case | None | The full corpus script |
| 38.11 | Recorded real-agent transcript; stop reasons by fixture | None | The recorded transcript and the corpus backend script |

E40's scoring may use paid calls; that is not an E38 gate.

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
| OD-1 | Which real foreign agent, build and licence is the real case, and where may its image be staged? | A: an ACP agent whose licence allows redistribution and CI staging; the witness runs in CI. B: an agent with a private licence, installed on the operator's machine; the witness runs there and CI runs only the fake-agent controls, with that recorded as a claim boundary. C: defer E38 until an agent is chosen; no E38 story starts. | A if a suitable agent exists, else B. Decided by the operator, 2026-12-25: A, Docker Agent v1.174.0 (docker/docker-agent, Apache-2.0, tag commit `314c86f`). Its licence terms go into the corpus provenance before the freeze | Released; the corpus work is a buildable task (architecture document, "The corpus freeze task") |
| OD-2 | Which binary does the staged image carry? The publisher ships no checksum file, no signature and no attestation for the release binaries (contract `real_agent.release`). | A: the linux-amd64 release asset of tag v1.174.0, pinned by its GitHub-computed sha256 (`8cdfd58a…ea1eb`, 171,707,896 bytes) which a reviewer re-reads at freeze and every image build re-checks; the claim is "the published binary with this digest", not "signed by Docker". B: build the binary from the tag commit `314c86f` in MAOS CI with the Dockerfile's `CGO_ENABLED=0` stage and Go 1.27.4 (Dockerfile:3,24-33); needs the Go toolchain as a CI-only build tool, and its output differs from the release asset. C: take the binary out of the official image `docker/docker-agent:v1.174.0` by digest, whose publish build carries buildx provenance and an SBOM (ci.yml:464,520-521); needs a registry pull in CI and verification of that attestation. | Decided by the operator, 2026-12-25: A. The trust root is the digest MAOS records at freeze, not a publisher signature | Released; recorded in `agent.lock` and the claim boundaries of 38.10 |
| OD-3 | Where is the image built and staged, and what signs its lock entry? T3 never pulls (`--pull=never`, `argv.rs:74`), compares the local image digest with the signed lock (`spawn.rs:375-382`) and trusts only an Ed25519 lock under `MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX` (`image_verify.rs:17-27`). | A: CI builds the image from the frozen recipe (`FROM scratch`, the OD-2 binary, `LICENSE`, `agent.yaml`) with a fixed timestamp, loads it into the local rootless runtime and never pushes it; the lock entry is signed with a CI test key; the operator machine builds the same recipe and signs with the operator key; the image digest must reproduce, which is unconfirmed. B: build once and push to a project registry namespace; CI pulls by digest (needs CI network and credentials). C: commit an OCI archive of about 165 MB to the repository or LFS; no reproduction risk, a heavy tree. | Decided by the operator, 2026-12-25: A. The reproduction of the digest is unconfirmed, so its proof is the first acceptance of the corpus work; if it fails, OD-5 below is asked and the freeze waits | Released; see OD-5 for the failure case |
| OD-5 | Conditional, asked only if the first acceptance of the corpus work shows that the image digest does not reproduce between the CI runner and the operator machine (or between two clean CI runs). What then? | A: the frozen corpus records the inputs that do reproduce (binary sha256, recipe digest, per-layer diff ids) and no image digest; each machine builds, then signs its own lock entry from its local digest (CI test key, operator key); no cross-machine digest claim is made. B: take OD-3 option C for CI (committed OCI archive), keep A on the operator machine. C: fix the build (builder, flags) and repeat the proof; the freeze waits. | A if the diff ids reproduce and only the manifest does not; else C; B only on the operator's word | The corpus freeze, until the proof passes or this is ruled |
| OD-4 | May the scripted model turns of the corpus be authored from one paid recording? The agent's own record and replay flags are not on `serve acp`, so any recording would be made at the corpus backend. | A: no paid call anywhere in E38; the corpus author scripts the server-sent events and tool calls by hand and the real agent follows them. B: one operator-run session against a real provider under a stated budget cap, captured at the backend, redacted, and committed in the frozen corpus as the basis of the scripts. | Decided by the operator, 2026-12-25: B, one paid recording is allowed. The plan is fixed in the architecture document ("The OD-4 recording plan"); it runs only on the operator's go. Until then the corpus uses hand-written turns, and nothing in E38 depends on the recording | Nothing: the corpus freezes with hand-written turns; a recording replaces them only through a new corpus version |

Decided by the operator, 2026-12-25: OD-1 A, OD-2 A, OD-3 A, OD-4 B. The hosted real agent is Docker Agent v1.174.0 (docker/docker-agent, Apache-2.0). The 2026-12-24 shortlist's fallback, stippi/code-assistant (MIT), is not taken. No story starts before the corpus froze with its provenance and licence terms; the freeze holds on nothing but the corpus work, whose first acceptance is the digest-reproduction proof (OD-5 is asked only if it fails). What the real source and release say, with a link and line for each, is in the architecture document section "The real agent" and the contract's `real_agent`.

Decided here, not operator questions: ACP baseline is wire version 1 pinned to schema v1.39.0 (the spine fixes v1, `:334,:440`; v2 stays deferred until it freezes; the real agent is built on schema 0.13.5, so the client requires nothing added after it); the granted roots are `/tmp/roots/<name>` made by the shim, not `/roots/<name>` with `additionalDirectories`; the fs content bound is 128 KiB; `foreign_approval_hold_ms` is at most 300000; the client is written in the repository with no SDK (the spine prefers small pieces, `:338`, so no DEP-1 ruling is sought); foreign budget policy follows AD-5 in both positions (no spine amendment is requested); the corpus is an entry condition, not a story; credentials follow the vetted provider authority; no billable tools in this epic; the user judge's name is E40's (PRD OQ-14, needed before grading), so it holds no E38 story.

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

- Operator, 2026-12-31, decisions still to be built:
  - **Provider credential of a foreign run:** a Host-file table `"host:port" → openai | anthropic`. The kind picks the
    meter and the existing key (`MAOS_OPENAI_API_KEY`, `MAOS_ANTHROPIC_API_KEY`). An empty table sends no key anywhere.
    Boot launch wiring, 38.11 and 38.10 depend on it.
  - **What an approval of a file write shows:** the approval store gains a display-only field with the path and size;
    it is not written to any log row. Until it exists the operator sees only `fs.write`.
  - **What 38.8's `tool-call` runs:** the Host's MCP client. A `[host.foreign_tools]` entry also names the server and
    tool.
  - **Order:** Epic 44 is brought forward; these three are built after it. (Superseded for 38.8 by the 2027-01-01 ruling
    below: 38.8 is built after PR #111 and the boot wiring are merged, and does not wait for Epic 44.)
- Operator, 2026-12-31: the 38.1 ABI bump is ratified, the model tables stay at `[capabilities.required.inference]`
  and `[capabilities.required.tool_call]`, and one condition holds the v1.2.0 tag: story 38.8 exercises
  `maos:spirit@2.5.0`'s `inference` and `tool-call` with a real guest first (`RELEASE-HOLDS.md` row 38-1.a).
- Operator, 2026-12-31, later: that condition is withdrawn. The two interfaces ship in v1.2.0 as a preview without a
  compatibility promise, so 38.8 may still change them.
- Decided by the operator, 2026-12-25: OD-1 A (Docker Agent v1.174.0, Apache-2.0); OD-2 A (the pinned v1.174.0 release asset; the trust root is the digest MAOS records); OD-3 A (CI builds from the frozen recipe and never pushes; CI test key in CI, operator key on the operator machine; the digest must reproduce, still unconfirmed, and its proof is the first acceptance of the corpus work); OD-4 B (one paid recording is allowed, its plan is written, it waits for the operator's go, and everything else works with hand-written turns). Conditional: OD-5 only if the digest does not reproduce.
- E43 already names 22 failure reasons (`failure_reasons` in the E43 contract), so 38.11's stop-reason table uses existing words only, and E43 is asked in writing (`asks/ask-e43-foreign-class.md`) to let `is_known_class` accept `foreign.<spirit>`.
- Verified against the real thing (web only, 2026-12-25; links in the architecture document): the release ships bare binaries with no checksum, signature or attestation; the agent speaks ACP schema 0.13.5, not 1.39.0; it checks every root with a local `stat`, so virtual `/roots/<name>` cannot work and the roots become `/tmp/roots/<name>`; it offers `allow_always` and a synthetic `max_iterations` permission request, so options are chosen by kind; telemetry is on unless `TELEMETRY_ENABLED=false`; SIGTERM and `session/cancel` do not bound its shutdown, so the stop is a container kill; the meter needs `max_tokens` in the agent's model entry. Stories 38.1 to 38.10 were refined on these facts.
- Consequence of OD-1: Docker Agent speaks ACP only, so the `container` form (ADR-032 frames) has no real-agent witness; its controls are witnessed with a fixture ADR-032 container, which C3 keeps out of the real case, and `RELEASE-HOLDS.md` records the limit in 38.10.
- Decision (design D6): the frame stream rides the run's proxy socket; the T3 `--interactive` alternative is rejected with its +16 forecast and is not taken.
- Decision (design D1): both foreign forms run in T3 from a locked pin; a host-binary ACP form is not offered because no confinement exists for it.
- Decision (design D10): a proxy-originated attempt is debited by the Worker meter and a Host-originated one by the guarded router driver; never both.
- Decision (spine AD-5, `:217-221`): the same warning and refusal policy applies to foreign agents and model-import guests; foreign refusal is not unconditional.
- Ownership (PRD `:65,266-275`; E39 and E40 epics): E39 owns outside calling and E40 owns scoring, so no E38 assertion depends on either.
- Decided by the operator, 2027-01-01: 38.8 is built after PR #111 and the boot wiring (`pch/e38c`) are reviewed and merged, and includes its `maos-bin` side. An A2A peer's task for a foreign agent stays refused `peer_origin_unsupported`. The model a budgeted foreign Spirit is billed for is named in the Host file, not taken from its manifest; until that key exists its provider calls are refused `budget_model_unbound`.
- Built 38.8 (2027-01-01), two readings recorded for review. R8.07 `unpriced` needs a price list: with a budget policy loaded any unlisted model is refused, and with none loaded an unbudgeted guest's calls are unmetered, as R8.29 lets it start. R8.14 approval follows the kernel's rule for a Spirit (refused, then one retry after a yes), not 38.4's held connection, because the guest and its session wait inside one export. The router guard only bounds overshoot, so an import attempt also refuses `budget_exhausted` when its reservation does not fit; router and Worker attempts are unchanged.
