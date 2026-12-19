---
id: 2
type: story
title: "Ship a pilot catalog bound to the qualified prompt and model"
parent: epic-supervised-pilot-qualification
covers: [R4, R5]
sources:
  - _bmad-output/initiative-dsa/tickets/epic-supervised-pilot-qualification/epic-supervised-pilot-qualification.md
  - _bmad-output/initiative-dsa/tickets/epic-supervised-pilot-qualification/tickets/story-record-the-charter-amendment-and-go-decision.md
  - examples/workflows/README.md
context:
  - examples/workflows/catalog.toml
  - examples/workflows/catalog-live.toml
  - crates/maos-bin/tests/workflow_evidence_cli.rs
  - crates/maos-bin/tests/workflow_live_cli.rs
after: [1]
refined: true
hitl: false
risk: medium
---

# Ship a pilot catalog bound to the qualified prompt and model

## Description

An operator can copy a pilot catalog that pins the qualified prompt digest and model, and a test fails when either changes. The README states how supervised pilot use works and where it stops.

## Requirements

- **R4 — Pin:** The pilot catalog shall pin the evidence extractor to provider `anthropic` and model `claude-haiku-5-5`.
- **R4 — Prompt binding:** The pilot catalog extractor prompt shall have the SHA-256 `a672a542e0fe25c55e114abe45e9dd4cd8bd75587c96f4f5cfd5d10a32f187a7` over its UTF-8 bytes.
- **R4 — Drift:** IF the extractor prompt or model pin in the pilot catalog changes, THEN the binding test shall fail.
- **R4 — Admission:** WHEN an operator copies the pilot catalog into a MAOS home, plan and apply under strict replay shall admit the topology without a provider call.
- **R4 — Compare only:** IF `workflow run` is started with `MAOS_INFERENCE_MODE=live` on the pilot catalog, THEN the CLI shall refuse before any provider call.
- **R5 — Procedure:** The README shall state that pilot use is compare-only, with a call cap, synthetic excerpts, and human review of every route and abstention.
- **R5 — Stop rule:** The README shall state the stop rule: stop pilot use after any false-ready route on a labeled hold case.
- **R5 — Disclosure:** The README shall state that pilot calls send excerpts to the Anthropic API and need a per-use operator approval.

## Invariants & Boundaries

- Must not change: `examples/workflows/catalog.toml`, `catalog-live.toml`, any replay cassette, the 30-second hook deadline, the model allowlist, the shipped timing values, or the compare-only live rule.
- Must not add: an environment variable, argument, or default that selects the pilot catalog or this model implicitly.
- Must not contain: any case text, label, rubric span or per-case output from the private v5 corpus. The prompt text is the only input taken from the evaluation bundle.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| R4 pin | Pilot catalog parsed | Extractor provider is `anthropic`, model is `claude-haiku-5-5` | Automated test |
| R4 prompt binding | Pilot catalog extractor prompt | SHA-256 equals the qualified digest | Automated test |
| R4 drift | One character of the prompt or the model changed in a temporary copy | Binding test fails | Planted-failure run |
| R4 admission | Copy into a fresh MAOS home; plan; apply under strict replay | Exit 0; plan lists the pinned model; no provider call | CLI test |
| R4 compare only | `workflow run` with live mode | Nonzero exit, fixed refusal, zero provider calls | CLI test |
| R5 procedure, stop rule and disclosure | README | All three statements present | Read |

Verify: Plan and apply the pilot catalog in a temporary MAOS home under strict replay and see the pinned model in the plan; then change one prompt character in a copy and see the binding test fail.

## References

- parent — [Epic 3](../epic-supervised-pilot-qualification.md), R4 and R5
- decision — [Story 3.1 go decision](story-record-the-charter-amendment-and-go-decision.md#decision--go-eligibility)
- guide — [Workflows README](../../../../../examples/workflows/README.md)

## Notes

- Decision (2026-12-19): The qualified prompt text comes from the operator-local file `/mnt/build/dsa-eval-private/unseen-v5-haiku55/prompt-revised.txt`. The builder reads only that file from the bundle and must not open `cases.json` or `rubric.json`.
- Decision (2026-12-19): The shipped example catalog and its cassettes stay untouched because their prompt hashes pin the replay demos.
- Risk reason: a wrong binding could let an unqualified prompt or model pass as the qualified pilot configuration. Check beyond the criteria: plant a one-character prompt change and confirm the test goes red before restoring it.
