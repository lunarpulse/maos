---
title: 'Provider refusals and partial answers carry the right type'
type: bugfix
ticket: 2
created: '2026-12-15'
status: done
baseline_revision: 'fb35331fec195edd45459ff41bb91583c60d59f3'
route: full
route_source: auto
risk: high
review: thorough
review_source: pinned
lenses_ran: [retry-boundary, pin-and-text]
review_loop_iteration: 2
followup_review_recommended: false
context: ['docs/testing/proof-contract.md']
warnings: []
deferred: []
---

<intent-contract>

## Intent

**Problem:** Pre-transport pin refusals look like malformed provider replies; one malformed Anthropic text block can be ignored beside valid text; a 429 loses its `Retry-After` header and trusts the error body instead.

**Approach:** Give the local pin refusal a dedicated type through the inference port, parse Anthropic text blocks atomically, and carry a validated header-derived delay separately from the sanitized rejection excerpt.

## Boundaries & Constraints

**Always:** The operator approved the narrowly scoped kernel error/retry edit and exact baseline re-pin while staying below 23,000 kernel tokei lines. Keep rejected pins non-retriable and withheld from error and inference intent. Preserve rate-limit and cost frame schemas, fallback status rules, existing successful requests/receipts, sandbox enforcement and vendor rejection scrubbing. GitHub CI runs only for the main landing.

**Never:** Add dependencies, environment knobs, features, gates, WIT changes, live provider calls, paid runs, unknown-family policy (31.5), or a larger kernel exception.

## I/O & Edge-Case Matrix

| Scenario | Input | Result |
|---|---|---|
| Local pin refusal | Unadmitted or invalid requested pin | `ModelPinRefused` before transport in ordinary/recorded paths; no fallback, no pin in diagnostics or intent |
| Malformed text | Declared Anthropic text block with missing, null, or non-string `text`, next to good text | Malformed response; neither an answer nor a receipt |
| Valid text | Ordered string blocks, including empty strings and other block kinds | Concatenate text as before; retain stop and billed usage |
| Header hint | 429 with valid elapsed seconds including zero or fractional seconds | Same checked milliseconds in reply and one rate-limited journal/frame; keep sanitized body unchanged |
| No usable header | 429 with missing, malformed, non-delta date or overflowing header, even when body looks like a delay | 5,000 ms fallback; `x-request-id` is not a retry header |
| Fallback | A retriable 429 followed by a successful configured fallback | Normal success; no terminal rate-limit frame for the intermediate exchange |

</intent-contract>

## Code Map

- `crates/maos-providers/src/{provider,admitted,gemini,ollama,anthropic}.rs`: shared live/recorded exchange, request pin validation, fallible Anthropic text parser.
- `crates/maos-domain/src/ports/inference.rs`, `crates/maos-kernel-core/src/inference/{mod,router}.rs`: public error mapping, inference intent, fallback classification, and existing kind-23 event.
- `crates/maos-bin/src/{budget_control,workflow}.rs`, `crates/maos-bench/src/spirit_replay/{collection,collector}.rs`: retain safe user diagnostics, existing workflow refusal policy, and all synthetic rejections.
- `xtask/kernel-core-baseline.toml`: refresh measured pin values only after formatting with `scripts/repin.py --apply --story 31.2`.

## Tasks & Acceptance

- [x] Wire typed model pin refusal through local live, recording, terminal inference and caller paths. Verify no wire calls or fallback.
- [x] Reject malformed Anthropic text regardless of position while preserving valid empty, ordered text and usage.
- [x] Carry only validated `Retry-After` delta seconds separately; verify synchronous, delivered and journaled delay plus fallback coverage.
- [x] Review, re-pin, prove at least one discriminating negative control, and pass scoped local and hosted landing gates.

## Implementation Notes

- Decision (2026-12-15, operator): approve 31.2's minimal kernel error mapping, retry decision and baseline re-pin; no change to the alarm or runtime limits.
- Decision (2026-12-15, delegated): accept unsigned decimal delta seconds, with optional fractional part truncated to milliseconds and checked arithmetic. Unsupported HTTP-date syntax and other unusable hints take the 5,000 ms fallback. Preserve the body excerpt; never parse it as policy.
- The workflow keeps pre-wire refusal as a per-case failure; it does not reuse 31.1's post-wire governance-abort marker.

## Plan Change Log

## Review Triage Log

### 2026-12-15 — Independent review

- Redact the model from collector pin-refusal diagnostics at preflight and recording, without removing useful job context or changing other errors.
- Do not fall back to caller-supplied model text in a failed inference intent. A budget guard can reject a request before provider pin validation.
- Discard repeated `Retry-After` fields at the HTTP extraction boundary. A duplicate or unsupported hint uses the same default as an absent hint.
- Invalid configured defaults remain an unconfigured-provider failure; only explicit bad pins receive the new refusal type.
- Both independent lenses re-reviewed the corrections and reported no remaining findings within scope.

## Verification

- `cargo test --locked --offline -p maos-providers --test provider_refusals_f2_f4`
- `cargo test --locked --offline -p maos-kernel-core --test inference_error_mapping_f2`
- Regressions for already filed provider and kernel witnesses, then measured kernel pin/boundary checks, `xtask check-ticket-tree`, and scoped `xtask prepush`.

- Planted one red in `crates/maos-providers/src/provider.rs`: set the rejection's header delay to `None`. The exact `retry_after_is_header_derived_and_body_is_unchanged` case failed (`None` vs `Some(2000)`, Cargo exit 101, 9 s). Restored the header extraction in place before the green checks.
- Provider refusal witness (6), kernel inference mapping witness (5), kernel loopback I/O witness (8), timed HTTP unit slice (14), and replay collector refusal witness (1) all passed. Provider fixture replay (3) and kernel fixture replay routing (5) passed with `fixture_replay` enabled. Manifest-pin (10), workflow live CLI (8), and model-attribution cost (3) caller tests passed.
- `scripts/repin.py --apply --story 31.2`: 29,349 physical lines across 89 files; 22,948 Tokei lines, 52 below the 23,000-line alarm. Service boundary unchanged; `xtask check-kernel-baseline` and `xtask check-ticket-tree` passed.
- First scoped `prepush` rejected seven `maos verify` cases because the installed I9 scan record still named the previous kernel set. Re-ran `xtask check-empty-kernel --json` on the kernel and the three recorded controls: 0 real and clean-control violations; 1 each for the planted state and undocumented exemption. Refreshed the record's kernel set hash and manifest digest without changing the scan policy or the verifier.
- The refreshed I9 asset passed all 17 corpus unit cases and all 8 `verify_25_1` integration cases, including rejection of stale and modified evidence.

## Auto Run Result

Status: done

- Typed local pin refusals stop before transport; malformed Anthropic text cannot become a partial success. Terminal 429 errors and frames use the same validated header delay or the 5,000 ms fallback. A successful fallback emits no terminal rate-limit frame.
- Final scoped `xtask prepush --json` exited 0 in 991 s: 49 checks passed, 5 explicit skips. The hosted delegated cgroup checks were unchanged. No live provider calls or spend.
- Landed on `main` at `fc8b066e05b3370b604092b4f42fe0ab785ce2be`. [Hosted discipline, attempt 1](https://github.com/lunarpulse/maos/actions/runs/49542758786/attempts/1) passed `workspace-test-suite` and all other executed jobs, but `macos-check` was cancelled before runner allocation. Retried that job and its dependants, not the full matrix and not a new push.
- [Hosted discipline, attempt 2](https://github.com/lunarpulse/maos/actions/runs/49542758786/attempts/2) passed on the same SHA, including `macos-check`, `release-ready`, and `aggregate`. The closing commit changes only this plan and does not start another hosted run.
