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
review: deep
done_checkpoint: false
---
# System prompt continuation slots have reviewed vendor evidence

## Description
Produce reviewed primary-source evidence, not a vendor capture. Risk is medium: misread guidance can narrow or overstate support.

## Acceptance criteria
1. **Given** current first-party vendor documentation, **when** reviewing OpenAI Responses `instructions` versus system input on stateless full-history tool continuation, Gemini `systemInstruction` on generateContent continuation, and Kimi Chat `role: system` on preserved-thinking continuation, **then** publish a note for each with verbatim short quotes, direct URLs, retrieval dates, API/version/model scope, and exact request slot (R2).
2. **Given** each wire, **when** reviewing a second request, **then** separately record whether slot content must be resent, may change, and whether a change invalidates or removes signed/encrypted artifacts; distinguish vendor-stated requirements, examples, observed facts, and inference. Identify unchanged-prompt support independently of changed-prompt support. Search relevant primary guides and references; document precise searched sources and explicit unknowns where no quote resolves a question.
3. **Given** the notes, **when** independently reviewed, **then** record reviewer, date and findings, including conflicting passages and a wire-by-wire support/refusal matrix for 36.3; no invented guarantee or live-interoperability claim. Resolve reviewer findings without requiring credentials.

## Boundaries and verification
No network calls to paid inference endpoints; public documentation retrieval only. Existing evidence notes remain historical, and unknown is an acceptable documentary outcome, not a guessed permission. Review all links and quotations; record the reviewer and retrieval date. Forecast kernel delta 0; no source changes.

## References
- Epic — `_bmad-output/initiative-maos/tickets/epic-36-vendor-captures-and-system-prompt-evidence/epic-36-vendor-captures-and-system-prompt-evidence.md`, R2 and D5.
- Prior evidence — `_bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/`.
