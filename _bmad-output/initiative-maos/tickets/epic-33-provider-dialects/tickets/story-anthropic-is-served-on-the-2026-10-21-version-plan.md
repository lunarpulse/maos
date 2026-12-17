---
title: "Anthropic is served on the 2026-10-21 version"
ticket: 3
status: blocked
blocked_at: "2026-12-17"
blocked_reason: "blocked on operator ruling: vendor facts for 2026-10-21 not in reviewed material"
---

## Auto Run Result

Status: blocked
Blocking condition: blocked on operator ruling: vendor facts for 2026-10-21 not in reviewed material

Evidence inventory at build-start HEAD 9ea927199300b666eb55a8b94c71cfb9b29c423e (no code, fixture, profile, header or golden was changed):

- `_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md` (version row, lines 19, 52, 248, 667, 675): establishes only that `temperature`, `top_p`, `top_k` are removed (400 on every model) under `2026-10-21`, that omitted sampling defaults include temperature 1.0, and two message-block rules. It says nothing about thinking fields or switches, or about `max_tokens` inclusion/limit semantics under this version.
- `xtask/model-profiles.toml`: `[providers.anthropic] api_version = "2023-06-01"`; per-model facts are verified 2026-12-15 against the old header. No 2026-10-21 contract.
- `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md` (S7, historical) and `epic-33-provider-dialects.md` (R3): restate the flip as a slice; supply no version-specific thinking or cap facts.
- Repo-wide search for `2026-10-21` in docs, xtask, crates and tickets found no reviewed vendor material beyond the above; no operator ruling is recorded in the story Notes or epic.

What clears the block: an operator checks in reviewed vendor material explicitly covering `2026-10-21` for the supported models and request shapes (allowed thinking fields/switches, interactions and defaults; output-cap field and inclusion/limit semantics; all-model sampling removals and defaults), records the sources, review and a ruling stating the precise allowable wire delta in the story, and resolves any conflict with the criteria. Then re-dispatch the build.
