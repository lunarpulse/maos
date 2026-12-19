---
id: 4
type: story
title: "One resolver decides sampling and the Anthropic off switch"
parent: epic-31-model-identity-and-profiles
covers: ["R4"]
context: ["xtask/model-profiles.toml", "xtask/model-currency.toml", "tests/judge-config.toml"]
after: [3]
refined: true
hitl: false
risk: medium
---

# One resolver decides sampling and the Anthropic off switch

## Description

Replace independent model lists with one reviewed decision for the Anthropic request and its judge. Prove compatibility before changing which IDs are accepted.

## Requirements

- **R4 — Compatibility:** For every admitted Anthropic ID, the driver shall preserve the original serialized request for identical inputs.
- **R4 — Shared decision:** When preparing a new judge request, the judge shall use the same sampling decision as the sending driver.
- **R4 — Caps:** The driver shall preserve the requested output ceiling regardless of the thinking switch.
- **R4 — Non-policy change:** The direct driver shall preserve existing behavior for unknown and future IDs until 31.5.
- **R4 — Replay compatibility:** For unchanged replay fixtures, the judge shall preserve the legacy report output until the 32.2 schema change.

## Invariants & Boundaries

Do not change allowed IDs, endpoints, API version, defaults, replay files or the report schema. A documented ability to disable thinking does not by itself request that switch. Preserve 31.3's image limit.

## Verification

Capture raw request bodies on the pre-change revision for every allowed Anthropic ID, including the default and dated pin. Exercise each ID with temperature present and absent. Hold all inputs fixed within each before/after pair; compare bytes, not parsed JSON. Review captures before changing the resolver.

| Case | Input | Expected observable output | Check |
|---|---|---|---|
| R4 | Sonnet 5.5 judge, temperature 0, cap 8 | `between_tools`, no temperature, cap 8; judge agrees | Capture and judge record |
| R4 | Haiku 5.5 default; Opus 5 and Sonnet 5 controls | `disabled` for Haiku; no additional switch for either control | Raw body comparison |
| R4 | Allowed 4.x with and without temperature; dated snapshot | Same field presence and values as before | Ordinary and recorded requests |
| R4 | Unknown ID and future Sonnet 5.6 direct calls | Prior request behavior; neither becomes an admitted pin | Existing correction cases |
| R4 | Historical replay of the same fixture | Unchanged legacy boolean; explicitly classify it as inference in the evidence record, not wire proof | Distill replay |
| R4 | Final serving image | Actual image size ≤ 140,022,361 bytes; an estimate is insufficient | Existing image gate at landing |

Verify: Run `cargo test --locked --offline -p maos-providers --test anthropic_5_5_live_leg_correction --test model_resolver_s3b` and `cargo test --locked --offline -p maos-bin --test eval_distill_18_3`. Add `model_resolver_s3b` in this story. Require nonzero counts per target and a failing comparison on a changed switch.

## References

- Parent — [Model identity and profiles](../epic-31-model-identity-and-profiles.md#requirements), R4 and Preflight.
- Design — [Post-GA preflight](../../epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md), S3b.
- Inputs — `xtask/model-currency.toml`, `xtask/model-profiles.toml`, `tests/judge-config.toml`.

## Notes

- Medium risk: a changed switch can exhaust the judge's eight-token budget even when JSON remains valid.
