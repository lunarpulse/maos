---
id: 2
type: story
title: "System prompt continuation slots have reviewed vendor evidence"
parent: epic-36-vendor-captures-and-system-prompt-evidence
covers: ["R2"]
after: []
refined: true
hitl: false
risk: medium
review: review
done_checkpoint: true
---
# System prompt continuation slots have reviewed vendor evidence

## Description
Produce three independently reviewed, primary-source evidence notes for the system-prompt slot and continuation transitions, not vendor captures. Medium risk: an overstated documentary claim could cause a later implementation to send a prompt with invalid opaque state.

## Acceptance criteria
1. **Given** publicly accessible current first-party vendor documentation, **when** researching the three existing continuation wires, **then** use web search and read the relevant vendor references, guides and model cards; write one note each at `evidence/openai-system-prompt.md`, `evidence/gemini-system-prompt.md` and `evidence/kimi-system-prompt.md` under this epic. Follow the epic 34 evidence style: short verbatim quotations, direct source URLs, retrieval dates, API/version and model scope, searched sources and queries, `Not found`, and a `Decision boundary` section (R2). Do not substitute a search result snippet for reading the source.
2. **Given** each wire, **when** evaluating slot placement and continuation, **then** cover OpenAI Responses request-level `instructions` and developer/system input items in stateless full-history function-tool turns with opaque reasoning items; Gemini `systemInstruction` with `generateContent`, function calls and thought signatures; and Kimi Chat `system` role messages with reasoning and `reasoning_content` in preserved assistant-message tool continuations. For each distinct slot and applicable model/API scope separately assess initial placement, resend on each continuation, unchanged prompt, changed prompt and removal, and whether changes invalidate, remove, or leave validity of signed/opaque artifacts unknown. A documented slot alone does not establish a safe transition.
3. **Given** the declared models in `xtask/model-profiles.toml`, **when** mapping each finding, **then** enumerate the relevant exact current pins and distinguish generic API guidance from a model-specific statement; explicitly flag any pin or version to which applicability is not established. Examine documented caching or billing effects separately, including scope and conditions, or list them as not found. Do not infer model support, a price, a cache hit, or live interoperability from a generic example.
4. **Given** any factual claim in a note, **when** it is presented in the table, prose or decision boundary, **then** identify it as either a direct short verbatim quotation with URL and retrieval date, or a precisely labelled inference with explicit source row IDs and reasoning; do not present an inference as vendor text. Record examples as examples rather than universal guarantees. For every unanswered or conflicting question list the sources and search terms checked, label the gap or conflict, and state that not found is not proof of absence.
5. **Given** each note's evidence table, **when** a downstream reader cites a claim, **then** each atomic row has a stable vendor-prefixed ID, question/claim, slot and initial/unchanged/changed/removed transition, API/version and exact model scope, classification (`quote`, `inference`, or `not found`), verbatim quote with direct URL and retrieval date or explicit source-row IDs and reasoning, support status (`supported`, `unsupported`, `unknown`, or `conflicting`), and reviewer finding. Use `N/A` only where a field genuinely does not apply. Mark a row `supported` only where the cited direct vendor quotation establishes that exact positive claim and its scope; inference, examples alone, missing information and conflicts are not permission. Negative vendor statements can support the precise negative claim, not a positive transition.
6. **Given** the completed notes, **when** an independent reviewer checks the actual sources and every row, **then** record reviewer identity, review date, findings and their disposition; reconcile conflicting passages or mark the relevant rows `conflicting`. Each `Decision boundary` includes a slot-by-slot and model-scoped matrix for initial, unchanged, changed and removed prompts, resend and artifact validity, citing row IDs and identifying support or refusal/unknown. Story 36.3 may consume only claims marked `supported`, for precisely their cited scope; an unsupported or unknown transition retains the existing refusal and unchanged-prompt binding. No credentials or live inference call are needed.

## Boundaries
Documentary evidence only: no provider, profile, kernel or other code change, fixture or capture, no paid inference calls, and no change to 34.2's ratified D11/AC10 refusal. A future implementation belongs to 36.3. Preserve historical evidence notes and the existing audit limitation. No dependency, WIT, CI, or baseline-pin edits.

## Verification
From the project root, check the required notes and sections, then manually review each row against its public source, retrieval date, model scope, status and decision matrix; record reviewer and disposition in each note:

```sh
for f in _bmad-output/initiative-maos/tickets/epic-36-vendor-captures-and-system-prompt-evidence/evidence/{openai,gemini,kimi}-system-prompt.md; do test -s "$f" && grep -q 'Not found' "$f" && grep -q 'Decision boundary' "$f" || exit 1; done
cargo run --locked --offline -p xtask -- check-kernel-baseline
```

Measure kernel source lines before and after with `find crates/maos-kernel-core/src -name '*.rs' -type f -print0 | xargs -0 cat | wc -l`; both must be 29,349, delta 0, and the unchanged pin must pass the baseline gate. Stop if growth is necessary. The section check is not a substitute for source and independent review.

## References
- parent — `_bmad-output/initiative-maos/tickets/epic-36-vendor-captures-and-system-prompt-evidence/epic-36-vendor-captures-and-system-prompt-evidence.md`, R2, Constraints and D5.
- prior decision — `_bmad-output/initiative-maos/tickets/epic-34-continuations/tickets/story-the-remaining-vendors-keep-their-continuation-artifacts.md`, AC10 and D11; its `-plan.md`, D11 and Operator ratification.
- evidence format — `_bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/openai-responses-continuation-2026-12-18.md`, table, Not found and decision boundaries; companion Gemini and Kimi notes in the same directory.
- current model scope — `xtask/model-profiles.toml`, OpenAI Responses dialect overlays, Gemini and Kimi provider/family declarations.
- kernel pin — `xtask/kernel-core-baseline.toml`, `src_lines`.

## Notes
| Decision | Ruling | Reason |
|---|---|---|
| D1 | Operator instruction 2026-12-19: use best judgment; use only direct first-party evidence for `supported`, with scope and review recorded. | Inference and examples can guide research but cannot authorize an unproven wire transition. |
| D2 | Operator instruction 2026-12-19: use best judgment; unknown, conflicting, and undocumented changes or removals remain refused in 36.3; unchanged binding remains. | Slot placement does not establish artifact validity after a prompt change. |
| D3 | Operator instruction 2026-12-19: use best judgment; independent review may be performed without credentials; this story records no live observation. | Public documentation and live vendor evidence are separate gates. |

Measured current context: `openai_tool_turn.rs` 323 lines, `gemini_tool_turn.rs` 351, `kimi_tool_turn.rs` 291, shared `tool_turn.rs` 1,224, domain `ports/continuation.rs` 832, `xtask/model-profiles.toml` 321; re-measure relevant citations at execution. Forecast kernel delta 0.
