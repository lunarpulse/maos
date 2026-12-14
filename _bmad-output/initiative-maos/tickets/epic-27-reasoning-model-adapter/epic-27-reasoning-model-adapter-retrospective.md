---
epic: epic-27-reasoning-model-adapter
date: 2026-12-14
verdict: accepted-with-open-items
criteria: declared
headless: true
---

# Epic 27 retrospective: model selection, usage attribution and the post-GA slices

This supersedes the 2026-12-01 draft (verdict rejected). That draft was an unpublished local file, never part of tracked history; its findings and action items are taken from it and every code claim was re-read independently at the current revision.

## Epic summary

- [27.1 manifest model pin reaches the wire](tickets/story-manifest-model-pin-to-wire-plan.md) and [27.2 provider usage is accurately accounted](tickets/story-provider-usage-fixes-plan.md): both `done`; `pending_tickets` is empty and nothing is at `built`.
- Both plans carry no `baseline_revision`, so no complete per-story diff range is claimed. The first implementation is in `b990bdc1` (a bundle of 81 files; its totals are not attributed to these two stories) and the S1 follow-up (known-provider pins validated irrespective of registration) is PR #66 / `4c167d7f`.
- Evidence inventory: the epic file, both stories and plans, the design (`archive-v6/.../reasoning-model-adapter-design-2026-11-13.md`), the 2026-12-01 draft, the code at `f9d3a8b9` (tag `v1.1.0`) and a three-way preflight of the unfiled design slices ([record](preflight-post-ga-slices-2026-12-14.md)). Missing: per-session logs, and any live provider or billing evidence (none was authorized or needed).

## Findings

All lines are as of `f9d3a8b9`. The 2026-12-01 draft cited an older revision; each finding was re-read at the current one.

| Lens | Finding | Source | Disposition |
|---|---|---|---|
| Adversarial and edge (F1) | OpenAI-compatible, Gemini and Ollama completions attribute the REQUESTED id to the response and the workflow compares that value with the pin, so a different returned model is never seen. Anthropic now extracts and validates the returned model, and the newer `complete_recorded` paths already require request and response equality, so the defect is the ordinary path of four providers. | `crates/maos-providers/src/openai.rs:95-105,120-126,176-180,208-219`; `gemini.rs:97-99,150-154,195-199`; `ollama.rs:58-71,145-149,177-187`; `crates/maos-bin/src/workflow.rs:848-858,876-883`; `anthropic.rs:239-265` | Defer to 31.1 (ruled policy 2026-12-06: record both, refuse an unapproved mismatch, never retroactively authenticate). A driver-only error would lose the cost of a paid rejected answer because the kernel emits cost frames only for `Ok` (`crates/maos-kernel-core/src/inference/mod.rs:391-392,444-483`), and the cost frame and `InferenceCall` each hold one model, so the paired record needs a ruled home. |
| Adversarial and edge (F2) | A pin rejected before transport is `ProviderError::Serde`, which the kernel maps to `MalformedResponse`. | `crates/maos-providers/src/admitted.rs:23-38`; `gemini.rs:63-75`; `crates/maos-kernel-core/src/inference/mod.rs:359-367` | Defer to 31.2 (a typed error needs an exhaustive kernel arm: ruling before building). |
| Edge (F3) | A malformed `type=text` block is dropped by `filter_map` and the remaining valid text is returned as a success. | `crates/maos-providers/src/anthropic.rs:203-220,254-265` | Defer to 31.2. |
| Adversarial and edge (F4) | The retry header is requested but not kept on non-2xx; the kernel reads the body as the delay and otherwise uses 5000 ms. | `anthropic.rs:83-93`; `crates/maos-providers/src/provider.rs:146-163`; `crates/maos-kernel-core/src/inference/mod.rs:338-355` | Defer to 31.2; not an S1/S2 token-accounting defect. |
| Verification gap (F5) | The Researcher pin test asserts the wire and `InferenceCall` models, not the cost frame; the Gemini thoughts test ends at the driver's `(5,29)`. | `crates/maos-bin/tests/manifest_model_pin_s1.rs:226-238,282-298`; `crates/maos-providers/tests/usage_s2.rs:224-243`; `crates/maos-kernel-core/src/inference/mod.rs:444-469` | Defer to 31.1 (observe the cost frame). This is a gap in those two witnesses, not proof that no other test covers cost frames. |
| Aggregate (architecture) | The two stories fold driver usage and attribution into the existing kernel cost frame in integer tokens; no separate billing unit. Newer code consumes the same defaults the design wanted to move: the eval collector selects its own dated orchestrator model. | `crates/maos-bin/src/spirit_eval/collect/drivers.rs:47-87`; `crates/maos-bin/src/main.rs:20285-20292` | Accept; recorded in Epic 31's preflight (31.3 is L, not M). |

## Behavior verification

At `f9d3a8b9`, offline, no provider call and no spend:

- `cargo test -p maos-providers --test usage_s2`: 16/16 passed.
- `cargo test -p maos-bin --test manifest_model_pin_s1`: 10/10 passed.
- Hosted `discipline` also passed on this revision (run `49239707355`, attempt 2); that is workspace-level evidence, not a standalone invocation of these two exits.

These witness canned transports and loopback requests: they are not evidence of production provider attribution or billing.

## Previous-retro follow-through

The previous retrospective is the unpublished 2026-12-01 draft of this epic (no tracked revision exists, so its action list is as that draft recorded it). Its three action items:

1. Clarify requested versus actual model attribution and observe the cost frame (development owner): not landed; F1 and F5 still hold at `f9d3a8b9`. Filed as 31.1.
2. Separate pre-transport refusals from provider response errors and prevent Anthropic partial success (development owner): not landed; F2 and F3 still hold. Filed as 31.2.
3. Re-review the design's slice table against current source, then approve keep, change or exclude, preserving S3a-before-S3b/S3c/S9 and S4-before-S6 (PO and operator): landed 2026-12-14. The preflight found the table sound in order but under-sized and mis-cut in places (S3a is L, S4 is L, S5 and S6 split by artifact), and the slices were filed as Epics 31-34.

## Action items

1. Development owner (31.1): record requested and returned models separately and observe the cost frame; operator rulings on alias mapping, the paired record's home and absent returned ids come first. Proposed and filed, not applied.
2. Development owner (31.2): typed pin refusal, no partial Anthropic success, retry hint; kernel-arm ruling first. Proposed and filed, not applied.
3. PO and operator: rule on the profile parser's dependency (31.3), unknown-model public error (31.5), Spirit archive migration (32.4), Responses migration scope (33.1), and the first continuation consumer (34.1).
4. Process lesson: a migrated epic whose scope is "later slices, unfiled" can only close by re-homing them; file them with the preflight when the gate (GA, retrospective) is met rather than keeping the epic open.

## Decision records

None passes the test. The attribution ruling (2026-12-06) and the 27.2 local-evidence acceptance are already recorded in the epic file and were not re-recorded; this retrospective proposes no new ADR.

## Acceptance verdict

**accepted-with-open-items** (criteria declared). Machine verdict: **rejected**, because the epic's second `Done when` line (post-GA scope completed) was not met by the filed stories alone. A human decision overrides it: on 2026-12-14 the operator closed the epic on 27.1 and 27.2 and re-homed R3 into Epics 31-34, so the criteria as amended in the epic file are met: both filed stories satisfy their recorded exits (re-run above), and the retrospective and acceptance are recorded. The open items are the attribution and provider-error findings F1-F5, deferred and tracked in 31.1 and 31.2, and every later slice, tracked in Epics 31-34.

## Open questions

- Which alias or mismatch mapping is approved, and where the paired requested/returned record lives (31.1).
- Whether unknown-model refusal needs a new public error and a kernel arm (31.2, 31.5).
- Which consumer, provider and tool operation make the continuation trigger true (34.1).

## Assumptions

- Headless run; the epic reference `epic-27-reasoning-model-adapter` resolved to this folder. `pending_tickets` is empty.
- The operator's 2026-12-14 instruction to close the epic and file the slices is treated as the human decision that overrides the machine verdict and approves the filed scope; no slice was approved beyond the thin entries filed.
- Findings F1-F5 were taken from the 2026-12-01 draft and each was re-read at `f9d3a8b9` by an independent read-only pass; any claim not re-confirmed there was dropped.
- Sizes in the preflight are inference from measured files, not measured diffs.
