---
title: 'One resolver decides sampling and the Anthropic off switch'
type: feature
ticket: 4
created: '2026-12-16'
status: done
baseline_revision: 'cd764da241cb5cc03f941ea3a2e80e2d0430216f'
route: full
route_source: auto
risk: high
review: thorough
review_source: auto
lenses_ran: [structural-matcher, admitted-wire, historical-evidence]
review_loop_iteration: 2
followup_review_recommended: false
context: ['{project-root}/docs/testing/proof-contract.md']
warnings: []
deferred: []
---

<intent-contract>

## Intent

**Problem:** Anthropic's exact-id sampling and off-switch rules duplicate the audited profile file, and distill replay reports today's sampling decision as if it came from a historical request.

**Approach:** Compile a wire-only projection of the validated file and use one body planner for Anthropic transport and the live judge's temperature metadata. Keep existing admitted request bytes and caps unchanged.

## Boundaries & Constraints

**Always:** Hermetic byte witnesses, same `max_tokens`, model pins, Messages API version, auth, endpoint and admission policy. Retain the NFR-Ops-14 image cap of 140,022,361 B. No kernel growth or live vendor calls.

**Never:** No broadening admission, no strict unknown-model refusal before 31.5, no `Applied` or cassette migration before 32.2, no release or branch/PR CI. Do not mistake documented availability for a current request field or a reported result for measured provider behavior.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|---|---|---|---|
| Current requests | All 14 admitted Anthropic pins, selected dated IDs, configured defaults, absent and requested temperature | Bytes equal captured baseline wire requests | Any drift fails the golden |
| Switch and inheritance | Sonnet / Haiku 5.5 and later family-valid versions | `between_tools` / `disabled`; requested sampling omitted; requested cap preserved | Non-matches and below-baseline IDs keep pre-31.5 fallback |
| New judge | Record-mode judge transport | Sidecar and result indicate whether the planned request sent temperature | No successful live judge call means unrecorded |
| Historical judge | Seed, live cassette or judge-only archive replay | Explicit JSON `null`; do not rederive a historical wire option from current rules | Missing or non-boolean/non-null report field rejected; other strict archive checks unchanged |

</intent-contract>

## Code Map

- `xtask/model-profiles.toml` and `crates/maos-providers/src/model_profiles{.rs,/facts.rs,/grammar.rs}` own provider facts, structural selector resolution, cumulative boundaries and exact overlays.
- `crates/maos-providers/build.rs` compiles wire data into inert JSON consumed once per process. Serving and offline validation share one grammar and matcher; no runtime profile compilation or per-call allocation.
- `crates/maos-providers/src/anthropic.rs` and `anthropic_wire.rs` serialize the chosen transport fields. `maos-bench/src/distill_eval.rs` consumes that same plan with the judge's actual request options from `maos-eval/src/distill_replay.rs`.
- `xtask/src/eval_report.rs` handles historical temperature provenance without weakening receipt, digest, prompt, verdict, or score checks.

## Tasks & Acceptance

- [x] Capture and pin pre-cutover Anthropic bytes; validate all unchanged requests in `anthropic_5_5_live_leg_correction.rs`.
- [x] Switch the body to the compiled profile and prove switches, inheritance, unknown fallback, and caps through transport in `model_resolver_s3b.rs`.
- [x] Make prospective judge provenance share the wire plan, and prove live, historical, and report paths in `eval_distill_18_3.rs` and `spirit_eval_protocol_28_1.rs`.
- [x] Run focused tests, one planted negative, scoped prepush, and exact-SHA main CI before closing.

## Implementation Notes

- Decision (autonomous): preserve admitted bytes, not all potential future ids. Existing family facts apply to newly matched suffixes/versions; optional transport emission of the reviewed `thinking.off` value is distinct from capability and is selected only at today's Sonnet and Haiku 5.5 boundaries. Retain exact legacy Mythos sampling omissions in the profile file as non-admitting compatibility data. Other non-matches retain their old fallback until 31.5.
- Decision (autonomous): reuse the already-locked TOML parser and serialization/error crates as host-only build dependencies so the projection cannot drift. No new external crate or feature and no target-runtime parser edge. Avoid restoring the full validator to the image.
- Decision (autonomous): choose an explicit unknown value for replay now (`judge_temperature_applied: null`); defer `Applied` and rewriting historical cassettes to 32.2. Historical result booleans remain legible, not freshly rederived. Keep all other exact comparison and binding checks.
- Baseline captured with the real pre-cutover Anthropic driver and hermetic transport at `cd764da241cb5cc03f941ea3a2e80e2d0430216f`; 32 byte rows, SHA-256 `70c4ae6f5bf35d3df386bfef5195fb4a65af7f75052ebec1e1d6b294591c1395`.
- One planted red: inserted an exact `claude-sonnet-5-5-20261001` overlay with `sampling = "accepted"` and `emit_off = false` into the real profile. `pre_cutover_wire_bytes_are_unchanged` exited 101 after 3.83 s on that exact row: observed `temperature: 0.25` rather than the captured `thinking: between_tools`. Removed the overlay in place; the fixture was untouched.

## Plan Change Log

## Review Triage Log

### 2026-12-16 — Independent review

- Six findings: five medium, one low.
- `[medium] [patch]` Total position cap narrowed the offline grammar language, including unrelated providers. Keep offline matching unrestricted and size static scratch by the existing transport id limit instead.
- `[medium] [patch]` An explicit off switch could exceed a known default effort. Validate the merged default against the switch's ceiling; do not invent a default when undocumented.
- `[medium] [patch]` Non-Anthropic profiles accepted `emit_off = false`. Reject the field on those providers for either boolean.
- `[medium] [patch]` A duplicate golden row could hide a missing admitted pin. Pin the historical roster and require unique case labels; do not tie the historical fixture to future allowlist additions.
- `[low] [patch]` Below-baseline tests included declared models. Separate past supported shapes from unresolved cases.
- `[medium] [patch]` Bound replay success did not exercise a recorded boolean against a re-derived null. Construct those receipt-bound live fields before signing, leaving other replay facts exact.

- Second pass: two independent reviewers found no remaining defects in the matcher, build projection, profile switches, and record/replay evidence fixes.

- Local prepush caught two issues: the composition gate rejects unevaluated production `include!` expansions, and workspace feature unification enables `serde_json/preserve_order`. Switched the build artifact from source to inert JSON; kept the gate unchanged. Captured the same 32 baseline transport cases with insertion order on `cd764da241cb5cc03f941ea3a2e80e2d0430216f` (SHA-256 `afd3a759f9bb5e7219723d2c4c19be82557eec1475b309910eed2644fe5f619a`). The test checks the one byte fixture selected by the serializer's independent map-order probe; it does not normalize or accept either sequence per row.

## Verification

- `cargo test --locked --offline -p maos-providers --test anthropic_5_5_live_leg_correction --test model_resolver_s3b --test model_profiles_s3a`
- `cargo test --locked --offline -p maos-bin --test eval_distill_18_3`
- `cargo test --locked --offline -p xtask --test spirit_eval_protocol_28_1 --test model_currency_gate`
- `xtask check-model-currency`, `check-ticket-tree`, `check-kernel-baseline`, release image budget comparison, and scoped `xtask prepush`. Each named witness must run at least one test.

- After the inert projection correction, all 183 focused tests passed again, plus the insertion-order transport witness. Formatting, whitespace, unchanged composition and kernel gates, model currency (27 pins across 19 files), judge config and ticket tree passed. Independent review of the corrected artifact and fixtures found no remaining defects.
- Local `x86_64-unknown-linux-gnu` release `maos`: 61,137,400 B versus 61,059,928 B for 31.3 (+77,472 B). `nm` found no linked full profile validator, resolver or grammar compiler. Holding other layers and binaries fixed projects 139,948,185 B against the unchanged 140,022,361 B threshold (74,176 B headroom); hosted measurement remains authoritative.

## Auto Run Result

Status: done

- One audited, profile-backed plan controls Anthropic wire sampling and the off switch. The original admitted request bytes, endpoint, and model choices are preserved. Historical replay reports unknown temperature provenance without weakening archive identity or scoring checks.
- Local `prepush` exited 0 in 1,116 s (50 checks passed, four documented skips). The lockfile edge selected the workspace test leg; it passed, including the workspace serializer mode. The unchanged composition gate and `cargo deny` passed.
- The isolated branch fast-forwarded remote `main` to `4ab2b13d89669be853d3acb058f61766b43f7925`; the original checkout was left untouched because it carries local lockfile changes.
- [Hosted discipline #49813189580, attempt 1](https://github.com/lunarpulse/maos/actions/runs/49813189580/attempts/1) passed on that exact SHA. Workspace, multi-tenant Loom, ship-gate completeness, release-ready and aggregate passed. The [container gate](https://github.com/lunarpulse/maos/actions/runs/49813189580/job/153520827134) measured 139,952,073 B against the unchanged 140,022,361 B cap (70,288 B headroom).
- No hosted work-branch or PR jobs, live provider calls, or release/tag dispatches. This docs-only closure does not request another hosted run.
