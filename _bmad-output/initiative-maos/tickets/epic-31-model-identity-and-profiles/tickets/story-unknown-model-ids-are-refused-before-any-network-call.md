---
id: 5
type: story
title: "Unknown model ids are refused before any network call"
parent: epic-31-model-identity-and-profiles
covers: ["R5"]
context: ["xtask/model-profiles.toml", "xtask/model-currency.toml"]
after: [2, 4]
refined: true
hitl: false
risk: medium
---

# Unknown model ids are refused before any network call

## Description

Use 31.4's resolver to check the selected provider and model, including defaults and direct calls. Hand 32.1 a validated decision with declared or inherited provenance.

## Requirements

- **R5 — Unknown:** If neither a family grammar nor an exact entry matches, then the provider shall return `ModelPinRefused` before transport.
- **R5 — Minimum:** If a parsed version precedes its family baseline, then MAOS shall refuse it even with an exact overlay.
- **R5 — Inheritance:** When an eligible future version lacks a declaration, the resolver shall identify inherited facts as inherited.
- **R5 — Admission:** If policy excludes a pin, then MAOS shall refuse the pin regardless of profile resolution.
- **R5 — No substitution:** If profile validation fails, then MAOS shall not retry using a default or fallback provider.
- **R5 — Review:** The offline comparison shall identify changed facts and provenance for every affected allowed provider/model pair.
- **R5 — Enforcement:** If actual changes differ from declared changes, then the comparison shall fail with the differing pairs.

## Invariants & Boundaries

Use the existing non-retriable refusal, not a parse failure or a new kernel error. Keep missing configuration distinct. No new dialects, automatic policy edits or widened credentials. Preserve unchanged 31.4 captures for admitted models.

## Verification

| Case | Input | Expected observable output | Check |
|---|---|---|---|
| R5 | Unsupported pin or configured default, wrong provider, malformed suffix | Typed refusal; zero sends, retries or substitutions | Counting transport through host, direct driver, recording preflight, recorded completion and evaluation |
| R5 | Below-baseline ID with exact overlay; overlapping grammars; incomplete facts | Invalid data rejected; no dispatch | Mutated offline fixtures |
| R5 | Exact-only Ollama, declared family, approved future fixture, same future ID outside policy | Exact, declared, inherited, refused respectively | Compare runtime decision to offline resolution |
| R5 | Valid Gemini pin other than configured model; no pin or default | Gemini refusal; unconfigured result respectively | Existing provider controls |
| R5 | One declared change, one unexpected neighbor, one stale expectation | Only exact agreement passes; reordered inputs yield identical output | Compare two offline runs |
| R5 | Final serving image | Actual image size ≤ 140,022,361 bytes; an estimate is insufficient | Existing image gate at landing |

Verify: Run `cargo test --locked --offline -p maos-providers --test admitted_models_s1 --test model_profiles_s3c --test recorded_completion_28_4` and `cargo test --locked --offline -p xtask --test model_currency_gate --test model_profile_diff_s3c`. Add both `s3c` targets and exercise the real host and collector with `cargo test --locked --offline -p maos-bin --test manifest_model_pin_s1 --test residual_closure_29`. Require nonzero counts and a positive send control.

## References

- Parent — [Model identity and profiles](../epic-31-model-identity-and-profiles.md#requirements), R5 and Constraints.
- Design — [Reasoning-model adapter](../../../archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md), §§5.4, 5.9 and Q1.
- Policy and facts — `xtask/model-currency.toml`, `xtask/model-profiles.toml`.

## Notes

- Medium risk: treating grammar support as permission would bypass the pin policy. Compare both decisions independently.
