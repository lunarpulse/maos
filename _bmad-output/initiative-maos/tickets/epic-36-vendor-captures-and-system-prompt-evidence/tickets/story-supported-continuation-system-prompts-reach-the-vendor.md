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
Retain the existing refusal of unsupported system-prompt tool turns and make its evidence status clear without revealing the prompt. This is a small refusal-pinning and diagnostics story, not an authorization to send system prompts: stale or foreign opaque state under a changed prompt is high risk.

## Transition decision (R3)
The table applies to the exact pins and tool-turn surfaces in the cited notes. Initial means the first request of a tool turn, not an ordinary non-tool request. Unchanged means a resumed request with the same system prompt; changed means a different prompt; removed means a previously bound prompt is absent. A no-prompt initial request and its unchanged no-prompt continuation remain existing controls, not the removed transition.

| Vendor and exact surface | Initial with system prompt | Unchanged and resent | Changed | Removed |
|---|---|---|---|---|
| OpenAI Responses, stateless full-history function-tool turns, `gpt-5.6-sol`, `gpt-6-sol`, `gpt-6.1-sol`, `gpt-6-luna` | refuse — O-01/O-02 generic slots only; O-21–O-24 endpoint only | refuse — O-06/O-09/O-12/O-18 unknown | refuse — O-07/O-10/O-13 unknown | refuse — O-08/O-11/O-14 unknown |
| Gemini v1beta `generateContent`, signed function turns, `gemini-3.5-flash-lite` | refuse — G-01 generic slot only; G-14 identity only | refuse — G-05/G-06 unknown | refuse — G-07 unknown | refuse — G-08 unknown |
| Kimi Chat Completions tool turns, `kimi-k3.1-pro` | refuse — K-13 exact-pin initial role schema only | refuse — K-05 generic replay; K-06 composite unknown | refuse — K-07 unknown | refuse — K-08 unknown |

There are **no allow cells**. O-01 and G-01 establish generic initial slot descriptions, not exact-pin composite permission; K-13 establishes an exact-pin initial system role, but does not establish a continuation or opaque-state transition. D11/AC10 already refuses even the first tool-turn request with a system prompt, so no supported row requires changing that behavior or its goldens. Cache and billing evidence is not artifact-validity evidence. A removed or changed prompt on a previously bound artifact is refused under existing binding rules, even where that mismatch is detected before the prompt-specific guard.

## Acceptance criteria
**Operator scope decision 2026-12-19:** Live vendor captures and production-golden replacement are out of scope; vendor interoperability is unverified. No criterion below requires either, and all evidence-gated refusal, binding precedence, secrecy and zero-dispatch protections remain required.
1. **Evidence-gated refusal (R3).** **Given** each exact vendor surface and transition in the table, **when** a system-prompt tool turn or a changed/removed previously bound prompt is requested, **then** retain its tabled refusal, with no transport or reservation; retain the existing typed refusal and drop unsafe held state under existing rules. **And** the implementation identifies the relevant evidence rows and their unsupported/unknown status rather than inferring permission from initial slot placement.
2. **Sanitized diagnostic (R3).** **Given** a request refused specifically by the system-prompt evidence gate, **when** the refusal is reported, **then** its fixed diagnostic states that continuation evidence is insufficient and identifies the relevant vendor's evidence status or row IDs, without echoing prompt text, credentials, tool contents or artifact bytes. Binding-mismatch and other existing refusal precedence and sanitization remain intact.
3. **Preserved controls (R3).** **Given** no system prompt, an unsupported driver, a different owner, model, credential or tools, or a malformed response, **when** existing tool-turn paths are exercised, **then** preserve existing no-prompt behavior, binding and isolation, staging, usage accounting, typed refusals, raw artifact bytes and order, and default wire/golden bytes. Anthropic's existing system-prompt behavior remains unchanged.
4. **Focused proof (R3).** **Given** offline provider tests with fake transport, **when** the initial prompt refusal and unchanged, changed and removed continuation cases are exercised for each of the three vendors, **then** assert the applicable refusal and its evidence or binding reason, no wire send, and no-prompt controls; cover prompt secrecy using distinct sentinel text. Include a real guarded-provider witness proving zero sends and zero reservations, and exercise each vendor's prompt gate and diagnostic. Record exact nonzero test counts. Every new test must have a recorded planted red: identify the consumer-visible regression planted, the failing test and result, and its restoration in the build plan.
5. **Measurement and independent review (R3).** **Given** the baseline and focused changes, **when** measured before and after, **then** kernel source remains 29,349 lines with zero growth and the baseline gate passes; register focused test filters and results in the build plan. An independent high-risk review traces the evidence boundary, prompt binding, pre-reservation refusal and secrecy across initial and resumed turns.

## Boundaries and verification
Production code and tests changed for this story stay under `crates/maos-providers`; no kernel growth, Cargo, WIT or CI changes. Re-measure cited files and kernel before build and stop if the zero-growth boundary cannot be met. No vendor call, spend, newly asserted artifact validity, or audit-completeness claim. A later transition may become allowed only after a new reviewed evidence row establishes that exact pin, wire, transition and opaque-artifact validity, plus an explicit profile/decision row authorizing it; slot placement, caching or billing alone cannot do so.

## References
- Parent — `_bmad-output/initiative-maos/tickets/epic-36-vendor-captures-and-system-prompt-evidence/epic-36-vendor-captures-and-system-prompt-evidence.md`, R3, constraints and D5.
- Prior contract — `_bmad-output/initiative-maos/tickets/epic-34-continuations/tickets/story-the-remaining-vendors-keep-their-continuation-artifacts.md`, AC10 and D11.
- Evidence — `_bmad-output/initiative-maos/tickets/epic-36-vendor-captures-and-system-prompt-evidence/evidence/openai-system-prompt.md`, O-01–O-24 and Decision boundary.
- Evidence — `_bmad-output/initiative-maos/tickets/epic-36-vendor-captures-and-system-prompt-evidence/evidence/gemini-system-prompt.md`, G-01–G-08, G-14 and Decision boundary.
- Evidence — `_bmad-output/initiative-maos/tickets/epic-36-vendor-captures-and-system-prompt-evidence/evidence/kimi-system-prompt.md`, K-03, K-05–K-08, K-13 and Decision boundary.
- Evidence handoff — `_bmad-output/initiative-maos/tickets/epic-36-vendor-captures-and-system-prompt-evidence/tickets/story-system-prompt-continuation-slots-have-reviewed-vendor-evidence-plan.md`, Implementation Notes and Review Triage Log.

## Notes
- Decision: operator-delegated best judgment, operator instruction 2026-12-19: preserve D11 for all table cells; supported initial-slot rows do not authorize a tool-turn or continuation behavior change. Build refusal-pinning and sanitized diagnostics only.
- Measurements 2026-12-19: `crates/maos-providers/src/tool_turn.rs` 1,224 lines, `crates/maos-providers/src/openai.rs` 1,560, `crates/maos-providers/src/gemini.rs` 450. Forecast kernel delta 0; baseline 29,349 lines per the completed evidence handoff; re-measure at build start.
- High-risk extra check: independent review of prompt-binding precedence and diagnostic secrecy, beyond the focused tests.
