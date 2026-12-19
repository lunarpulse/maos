---
id: 3
type: story
title: "Supported continuation system prompts reach the vendor"
parent: epic-36-vendor-captures-and-system-prompt-evidence
covers: ["R3"]
after: [2]
refined: true
hitl: false
risk: high
review: deep
done_checkpoint: false
---
# Supported continuation system prompts reach the vendor

## Description
Lift 34.2 D11 only for the slot and transition combinations established by 36.2. High risk: stale or foreign signed state can be sent under a changed prompt.

## Acceptance criteria
1. **Given** reviewed evidence for a provider and an unchanged system prompt, **when** executing initial and resumed tool turns, **then** encode the exact prompt in the supported slot on each request where required and preserve original signed/reasoning artifact bytes, order and matching results (R3). If the evidence does not support even that path, retain refusal with zero sends.
2. **Given** missing, conflicting, or insufficient evidence for a wire or for changing/removing a prompt across a continuation, **when** that case is requested, **then** refuse before transport and reservation, drop unsafe held state under existing rules, and disclose no prompt, credential or artifact bytes. Permit a changed prompt only where reviewed evidence establishes the precise supported transition and the local binding rules safely permit it; otherwise keep binding to the unchanged prompt.
3. **Given** no prompt, unsupported driver, different owner/model/credential/tools, or malformed response, **when** exercised, **then** preserve existing behavior, owner isolation, staging, usage accounting, default wire bytes and typed refusal. Evidence for a slot is not evidence for an artifact across model or account switches.
4. **Given** fake transports, **when** tests inspect initial and resumed requests for all three wires, **then** cover correct slot placement, exact bytes and resends, changed and removed prompt, evidence-gap refusal, no-prompt controls, artifact mismatch and pre-reservation refusal with nonzero test counts. Include a real guarded-provider zero-send/zero-reservation witness and planted regressions for the new behavior.

## Boundaries and verification
Only providers and directly affected tests; no kernel growth, new dependency, WIT or CI edits. Before work, re-measure all cited files and forecast kernel delta zero; stop if impossible. Register exact focused filters and run the kernel baseline gate; extra high-risk review independently traces prompt binding and secrecy across both turns. No vendor call or audit-completeness claim.

## References
- Epic — `_bmad-output/initiative-maos/tickets/epic-36-vendor-captures-and-system-prompt-evidence/epic-36-vendor-captures-and-system-prompt-evidence.md`, R3 and D5.
- D11 — `_bmad-output/initiative-maos/tickets/epic-34-continuations/tickets/story-the-remaining-vendors-keep-their-continuation-artifacts.md`.

## Notes
- Filing measurements: `crates/maos-providers/src/tool_turn.rs` 1,224 lines, `openai.rs` 1,560, `gemini.rs` 450; re-measure locations and sizes at build time. Forecast kernel delta 0.
