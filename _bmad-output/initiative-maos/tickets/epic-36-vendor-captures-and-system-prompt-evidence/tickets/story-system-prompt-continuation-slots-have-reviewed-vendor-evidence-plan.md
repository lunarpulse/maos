---
title: 'System prompt continuation slots have reviewed vendor evidence'
type: feature
ticket: '2'
created: '2026-12-19'
status: built
baseline_revision: '0bbd7086d86a3c00cfcaff795eae44f1883445e4'
route: full
route_source: pinned
risk: medium
review: review
review_source: pinned
lenses_ran: []
review_loop_iteration: 0
followup_review_recommended: true
context: []
warnings: []
deferred: []
---

<intent-contract>

## Intent

Record primary-source documentary evidence, not captures, for OpenAI Responses, Gemini generateContent, and Kimi Chat system prompt slots and opaque continuation artifacts. Distinguish direct source statements from examples, inferences and gaps, with exact scope and conservative transition decisions.

## Boundaries & Constraints

**Always:** Cite vendor text, dates and exact scope; preserve refusal and unchanged binding for unproven transitions; enumerate profile pins; document cache behavior separately; measure unchanged kernel baseline. Independent review is required for acceptance.

**Never:** Change code, profiles, the baseline pin, historical notes, CI, WIT, dependencies or story 34.2 D11; call live inference; implement 36.3.

</intent-contract>

## Code Map

- `xtask/model-profiles.toml` — exact provider defaults and Responses dialect pins; read only.
- `_bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/` — evidence format and prior documentary findings; preserve.
- `_bmad-output/initiative-maos/tickets/epic-36-vendor-captures-and-system-prompt-evidence/evidence/` — three new source notes.

## Tasks & Acceptance

- [x] Research and write `evidence/openai-system-prompt.md`, `evidence/gemini-system-prompt.md`, `evidence/kimi-system-prompt.md` under epic 36 with atomic rows, sourced scopes, unanswered questions and transition matrices.
- [x] Given current first-party documentation, when assessing each slot and initial/unchanged/changed/removed transition, then separate documented statements from unknown artifact validity and identify every exact profile pin.
- [x] Given a later implementation, when consuming evidence, then cite only exact supported row scope; continue refusal for unknown transitions and unchanged prompt binding.
- [x] Given completed notes, when an independent reviewer checks the actual sources and every row, then record their identity, date, findings and disposition. The orchestrator accepted the disposition of the remaining round-two fix.

## Implementation Notes

All three notes are documentary, with no live vendor calls. Vendor examples do not establish a universal guarantee. Supported rows establish only their exact literal documented claim and generic or model-specific scope: OpenAI O-01–O-05 and O-15–O-17 and O-19–O-25; Gemini G-01–G-04 and G-10–G-17; Kimi K-02–K-05 and K-09–K-13. 36.3 may consume these solely for that scope, not as evidence that any complete system-prompt-plus-opaque-state transition succeeds. Every prompt mutation/removal and opaque validity remains unknown; keep D11 refusal and unchanged-prompt binding. No operator policy change is inferred.

## Plan Change Log

The initial blocked state was superseded by the orchestrator's explicit instruction to implement directly and defer independent review to the orchestrator; no review was fabricated.

## Review Triage Log

Self-review 2026-12-19, Amelia362: source quotations checked against read pages, generic versus exact model scopes separated, examples retained as examples, cache effects separated from artifact validity. No claimed positive prompt transition supported.
 
Independent review round 1 by agent Review362 (2026-12-19): REJECT. Findings dispositioned in the individual notes: narrowed Gemini signature-validation scope, replaced OpenAI Agents-session cache quotation, recorded rejection and author dispositions, added Kimi exact-pin schema and corrected TTL scope, added scoped prefix and billing evidence and atomic model source rows.
 
Independent review round 2 by agent Review362 (2026-12-19): ACCEPT-WITH-FIXES; remaining fix applied in 69c5893f0385ad248baa380465a7eee934bab5e1; final orchestrator acceptance recorded.

## Verification

- Required evidence-file section check passed.
- Kernel source line measurement: before 29,349; after 29,349; delta 0.
- Kernel baseline gate passed: `env -u CI -u GITHUB_ACTIONS CARGO_TARGET_DIR=/mnt/build/cargo-maos-e314a CARGO_BUILD_JOBS=2 cargo run --locked --offline -p xtask -- check-kernel-baseline` (29,349 lines, 89 files, pinned 29,349).
- Manual independent row review: Review362 rejected round 1 and accepted round 2 with one fix; G-17 records the subsequently applied series-level minimum.

## Auto Run Result

Status: built
Independent review round 2 by agent Review362 (2026-12-19): ACCEPT-WITH-FIXES; remaining fix applied in 69c5893f0385ad248baa380465a7eee934bab5e1; final orchestrator acceptance recorded.
