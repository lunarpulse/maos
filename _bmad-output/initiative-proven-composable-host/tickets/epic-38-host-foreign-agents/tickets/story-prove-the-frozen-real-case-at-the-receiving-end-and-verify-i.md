---
id: 10
type: story
title: "Prove the frozen real case at the receiving end and verify its bundle offline"
parent: epic-38-host-foreign-agents
covers: [R10]
okrs: [OKR-3]
invariants: [INV-4, INV-6, INV-11]
context: [xtask/frozen-fixtures.toml, RELEASE-HOLDS.md, crates/maos-journey-test, crates/maos-eval/fixtures]
after: [6, 7, 8, 9]
refined: false
hitl: true
risk: high
---

# Prove the frozen real case at the receiving end and verify its bundle offline

## Description

Run Docker Agent v1.174.0 (the real agent named in the frozen corpus, OD-1), in a container under the admitted artifact, against the corpus's deterministic local backend on its declared loopback address, with no paid call: the backend scripts the model turns (server-sent chat-completion chunks, tool calls and a final usage chunk) so the real agent performs the permitted effects, a policy-denied effect, an over-budget refusal, a held approval, a halt and a stop, and it fails the run on any request it has no script for (so an unexpected title, compaction or retry request is a test failure, not noise). Export the E36 evidence bundle and verify it offline. The harness compares the backend's own request log with `expected/effects.json` by content and by the Host-issued `X-Maos-Operation-Id` against the decoded decided, dispatched and settled rows, writes the unsupported paths as claim boundaries in `RELEASE-HOLDS.md` (among them: the container form has no real-agent witness; the agent holds no credential and telemetry is switched off by environment, not by absence of code; the release binary is unsigned and pinned by digest; the agent's writes under its private /tmp are not host effects; the agent's own tools run inside the sandbox and are not governed beyond it), and adds the row `foreign_evidence`. E38 does not score OKR-3: E39 owns outside calling and E40 the three-judge scoring.

## Requirements

- **R10.01 — real agent:** WHEN the corpus journey runs, the harness shall run Docker Agent v1.174.0 in a container under the admitted artifact.
- **R10.02 — local backend:** WHILE the journey runs, the harness shall serve model turns from the corpus's deterministic backend on its declared loopback address.
- **R10.03 — no paid call:** WHILE the journey runs, the harness shall make zero paid model calls.
- **R10.04 — scripted turns:** WHEN the agent requests a scripted turn, the backend shall stream server-sent chat-completion chunks carrying the scripted tool calls.
- **R10.05 — usage chunk:** WHEN a scripted turn ends, the backend shall send a final usage chunk.
- **R10.06 — journey cases:** WHEN the journey runs, the backend script shall drive these cases: permitted, policy-denied, over-budget, held approval, halt, stop.
- **R10.07 — exactly once:** WHEN the journey completes, the harness shall confirm that the backend log lists each allowed effect exactly once.
- **R10.08 — effect order:** WHEN the journey completes, the harness shall confirm that allowed effects follow the order in `expected/effects.json`.
- **R10.09 — content digest:** WHEN the journey completes, the harness shall compare each allowed effect's content digest with `expected/effects.json`.
- **R10.10 — substituted content:** IF an allowed effect's content digest differs, including by a same-length substitute, THEN the harness shall fail the run.
- **R10.11 — denied arrival:** IF a policy-denied effect arrives at the backend, THEN the harness shall fail the run.
- **R10.12 — held-refused arrival:** IF a held-then-refused effect arrives at the backend, THEN the harness shall fail the run.
- **R10.13 — budget arrival:** IF an effect refused for budget after `decided:allow` arrives at the backend, THEN the harness shall fail the run.
- **R10.14 — post-stop arrival:** IF a request arrives after the stop row, THEN the harness shall fail the run.
- **R10.15 — unscripted request:** IF the backend receives an unscripted request, such as a title, compaction or retry, THEN the backend shall fail the run.
- **R10.16 — operation rows:** WHEN the backend logs an `X-Maos-Operation-Id`, the harness shall require its `decided:allow`, `dispatched`, `settled` rows in the verified bundle.
- **R10.17 — missing row:** IF a received operation id lacks a required row, THEN the harness shall fail the run.
- **R10.18 — undispatched arrival:** IF a `decided:allow` row without a `dispatched` row has a backend arrival, THEN the harness shall fail the run.
- **R10.19 — bundle export:** WHEN the journey ends, the harness shall export the E36 evidence bundle.
- **R10.20 — offline verification:** WHEN the bundle is exported, the harness shall verify it offline with the E36 standalone verifier.
- **R10.21 — rejected bundle:** IF the E36 standalone verifier rejects the bundle, THEN the harness shall fail the run.
- **R10.22 — row contents:** WHEN the harness decodes `rows.jsonl`, the harness shall confirm that it holds only identifiers, codes, lengths.
- **R10.23 — marker leak:** IF a corpus marker, including one planted in agent text, appears in a decoded row, THEN the harness shall fail the run.
- **R10.24 — withheld key:** IF the verifier key is withheld, THEN the harness shall report the claim as withheld.
- **R10.25 — corpus hash:** WHEN the run ends, the harness shall compare the corpus tree hash with the register row.
- **R10.26 — changed corpus:** IF the corpus tree hash differs from the register row, THEN the harness shall fail the run.
- **R10.27 — fake-agent control:** WHEN verification runs, the harness shall reproduce the recorded result of the fake-agent control.
- **R10.28 — hostile fixtures:** WHEN verification runs, the harness shall reproduce the recorded result of each hostile fixture.
- **R10.29 — control mismatch:** IF a control or fixture result differs from its record, THEN the harness shall fail the run.
- **R10.30 — unsupported paths:** WHEN E38 records claim boundaries, E38 shall list every unsupported path in `RELEASE-HOLDS.md`.
- **R10.31 — container witness:** E38 shall record in `RELEASE-HOLDS.md` that the container form has no real-agent witness.
- **R10.32 — agent credential:** E38 shall record in `RELEASE-HOLDS.md` that the agent holds no credential.
- **R10.33 — telemetry boundary:** E38 shall record in `RELEASE-HOLDS.md` that telemetry is disabled by environment, not by absence of code.
- **R10.34 — unsigned binary:** E38 shall record in `RELEASE-HOLDS.md` that the release binary is unsigned, pinned by digest.
- **R10.35 — private temporary writes:** E38 shall record in `RELEASE-HOLDS.md` that writes under the agent's private /tmp are not host effects.
- **R10.36 — agent tools:** E38 shall record in `RELEASE-HOLDS.md` that the agent's own tools are governed only by the sandbox.
- **R10.37 — failure-mode row:** E38 shall add the `foreign_evidence` failure-mode row.
- **R10.38 — scoring boundary:** E38 shall leave OKR-3 unscored.

## Invariants & Boundaries

- Binding invariants: `INV-4` (short handle not stated in entry), `INV-6` (short handle not stated in entry), `INV-11` (short handle not stated in entry).
- Must not change: the frozen corpus tree, whose hash stays equal to the register row.
- Must not change: the real agent named in the frozen corpus (OD-1), Docker Agent v1.174.0, with its release binary pinned by digest (OD-2).
- Must not change: ownership of outside calling (E39) or three-judge scoring (E40); E38 does not score OKR-3.
- Must not change: the claim limits; the container form is not claimed as a real-agent case, because the agent speaks ACP only.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Real journey (R10.01–R10.09) | Real agent runs the scripted corpus journey from start to stop, with no paid call | Each allowed effect arrives exactly once, in order, with matching content digests | Compare the backend request log with `expected/effects.json` |
| Negative: content (R10.10) | Substitute an allowed effect with a same-length body | Red on the content digest | Harness digest comparison |
| Negative: denied effects (R10.11) | Let the backend answer a denied request | Red if any arrival exists | Inspect the backend request log |
| Held-then-refused (R10.12) | Held approval is refused | Zero arrivals | Inspect the backend request log |
| Negative: budget (R10.13) | Budget refusal after `decided:allow` | Red if an arrival exists | Inspect the backend log against the bundle rows |
| Negative: post-stop (R10.14) | Request sent after the stop row | Red | Compare backend arrivals with the stop row |
| Negative: unscripted request (R10.15) | Extra title or compaction request | Red | Backend script matching |
| Operation correlation (R10.16–R10.18) | Operation ids from the backend log; `decided:allow` rows lacking `dispatched` | Every received id has all three rows; undispatched operations have no arrival | Match Host-issued ids against decoded rows |
| Offline bundle (R10.19–R10.22) | Exported E36 bundle, verified offline | Verifier accepts; rows hold only identifiers, codes, lengths | E36 standalone verifier, then decode `rows.jsonl` |
| Negative: payloads (R10.23) | Plant a marker in agent text | Red if the marker appears in a decoded row | Search decoded rows for corpus markers |
| Negative: verifier key (R10.24) | Withhold the verifier key | Claim reported as withheld, not passed | Inspect the harness claim result |
| Corpus unchanged (R10.25) | Completed run | Corpus tree hash equals the register row | Hash comparison |
| Negative: corpus (R10.26) | Change the corpus tree | Red | Hash comparison with the register row |
| Controls (R10.27–R10.29) | Fake-agent control, each hostile fixture | Recorded results reproduce; any mismatch is red | Compare with recorded results |
| Claim boundaries (R10.30–R10.38) | Review of the release records | Every unsupported path is listed; `foreign_evidence` row exists; OKR-3 is unscored | Human review of `RELEASE-HOLDS.md`, the failure-mode rows |

Verify: The backend received each allowed effect exactly once, in the expected order and with the expected synthetic content, and a same-length substitute of an allowed effect is detected; it received zero denied, zero held-then-refused, zero allowed-then-budget-refused and zero post-stop requests and zero requests it had no script for; every received operation id has decided, dispatched and settled rows in the bundle and every decided:allow without a dispatched row has no arrival; the E36 standalone verifier accepts the bundle offline and the decoded rows hold identifiers and codes only, with the corpus markers in none of them; with the verifier key withheld the claim is withheld; the corpus tree hash is unchanged; the fake-agent control and the hostile fixtures reproduce; every unsupported path is listed in `RELEASE-HOLDS.md`.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/epic-38-host-foreign-agents.md
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (evidence, entry_condition, real_agent)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents.md (D12)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (evidence_bundle, verifier)

## Notes

- Fact that changed the story: with Docker Agent, the container form cannot be a real-agent case (the agent speaks ACP only), the release binary is unsigned (OD-2) and telemetry is off only by environment; each is a claim boundary here, and the backend must treat an unscripted request as a failure because the agent may send requests (compaction) the script does not expect.
- Observed 2026-12-29 with the real agent (authoring probe, `tools/real-case-probe/`, GitHub runner, no network): the corpus has two runs (`main`, `stop`), each a fresh agent process, so no expected body depends on how the Host words a budget refusal. Request bodies were identical across repeated runs.
