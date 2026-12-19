---
title: 'A reviewed profile file carries the provider default models'
type: feature
ticket: 3
created: '2026-12-15'
status: done
baseline_revision: '29a6a07bc8af96fa378df3df43a5ec4df5342884'
route: full
route_source: auto
risk: high
review: thorough
review_source: auto
lenses_ran: [profile-resolution, host-and-gate, vendor-evidence]
review_loop_iteration: 2
followup_review_recommended: false
context: ['docs/testing/proof-contract.md']
warnings: []
deferred: []
---

<intent-contract>

## Intent

Move provider model defaults to a reviewed, embedded profile TOML and deliver the S3a family-fact resolver. Cut serving, admission, offline currency checks, and evaluation over together without changing admitted request bytes.

## Boundaries & Constraints

**Always:** Preserve precedence `manifest pin > reviewed profile default > Unconfigured`; current hosted defaults and exact eval Orchestrator override stay the same. Pin policy remains in `model-currency.toml`, prices in `provider-pricing.toml`. Preserve Gemini's exact configured-pin check. No network discovery or live provider calls; external public documentation is evidence only. No kernel, ABI, dependency, feature or workflow changes. Main push is the sole hosted CI trigger.

**Never:** Wire profile parameters into provider request builders (31.4), add runtime unknown-family enforcement or diff (31.5), change retired/allowed policy, or propose unsupported vendor facts as verified.

## I/O & Edge-Case Matrix

| Given | When | Then |
|---|---|---|
| An explicit admitted pin differs from the profile default | Serving dispatches it | The captured wire body uses the pin; a provider-only declaration uses the reviewed default |
| A profile has no default and no pin is present | A served model must be selected | `Unconfigured`, not a hardcoded model |
| Family baseline, sparse version entries, and exact models | Resolve versions, snapshots, future ids, and overlays | Ordered merges, explicit metadata provenance, no backwards inheritance, ambiguous grammars fail at load |
| A bad profile default, an allowed but unresolvable id, or an unknown manifest/judge pin | Offline audit reads the worktree | The gate fails, naming the relevant file and source line |
| Eval Orchestrator or any other class selects OpenAI | Collector builds its driver | The dated holdout snapshot and normal profile default respectively remain unchanged |

</intent-contract>

## Code Map

- `crates/maos-providers/src/model_profiles.rs` and `xtask/model-profiles.toml`: design §5.4, `maos.model-profiles/v2`, typed validation and pure family/exact resolution. Re-verify dated vendor facts at source; no use in request normalization yet.
- `crates/maos-bin/src/model_profiles.rs`, `main.rs`, `admission.rs`, `spirit_eval/collect/drivers.rs`: existing `toml` parser, validated cached profile and coherent host/collector defaults; existing policy and endpoints unchanged.
- `xtask/src/check_model_currency.rs`: use the same parser via existing `maos-bin` dependency. Read the checked worktree's data (not the compiled-in copy); replace main constructor-literal source scan; preserve manifest and pricing scans and add judge config.

## Tasks & Acceptance

- [x] Profile engine and sourced catalog data: structural grammars, strict ordered boundaries, cumulative inheritance, exact overlays, and declared/inherited provenance with hermetic invalid-data witnesses.
- [x] Switch host catalog, live driver registration, admission and collector atomically. Witness exact pin, profile default and deliberate dated override without provider traffic.
- [x] Switch and harden the offline currency gate, including allowed/default/manifest/judge resolution and existing fail-closed price/manifest behavior.
- [x] Pass focused witnesses, prove at least one planted negative, and pass local and hosted landing gates.

## Implementation Notes

- Decision (2026-12-15, autonomous): `maos-providers` owns typed profile deserialization, validation, and the embedded source. Parse TOML in `maos-bin` using its existing parser; `xtask` calls the same parser through its existing `maos-bin` dependency. No manifest, lockfile, feature or kernel pin change required. This resolves parser placement without a dependency waiver.
- Decision (2026-12-15, autonomous): preserve the existing OpenAI default and exact Orchestrator holdout for this byte-preserving cutover. OpenAI [publishes a 2027-01-14 shutdown](https://developers.openai.com/api/docs/deprecations#2026-10-14-gpt-4-series-model-deprecations) for both `gpt-4o-mini` and `gpt-4o-mini-2024-07-18`, with `gpt-6-luna` as its suggested replacement. The serving/default and holdout migration needs a separate policy decision before that date; this gate checks reviewed pin policy, not live availability.
- Decision (2026-12-15, autonomous): distinguish ignored and unverified sampling; represent Ollama's runtime-configured output cap and undocumented thinking explicitly. Unpublished effort defaults remain absent. For OpenAI, the usage key describes the current Chat Completions dialect, not Responses; the non-reasoning GPT-4o mini profiles remove the key.

## Plan Change Log

- Main attempt 1: [`d23bf7023cbd1b838c81ed0226b09242151c4a40`](https://github.com/lunarpulse/maos/actions/runs/49574439146/attempts/1) passed `workspace-test-suite` after local `prepush` passed (48 checks, 6 skips, 1,298 s). The image was 140,302,801 B against the unchanged 140,022,361 B cap (280,440 B over). The prior green image was 139,779,893 B. `macos-check` was separately cancelled before runner allocation.
- Decision: retain full profile validation in the offline audit. The Host and collector only select defaults in S3a, so they read a checked default-model projection of the same embedded TOML instead of linking the whole family resolver. No image limit, feature, or CI change. The projection and full parser must agree on every shipped default and reject malformed selectors.
- The exact first-run artifact had 364,079 B of unique profile-related text symbols. The corrected local x86-64 release `maos`, built with the same pinned Rust toolchain and release target, measured 61,059,928 B unstripped versus 61,440,392 B for the hosted red artifact. `nm` found no linked full resolver entry points or grammar symbols.
- Holding the other layers/binaries fixed gives a 139,922,337 B local image estimate (100,024 B below the cap); this is not a hosted image measurement. After correction, the provider profile (11), manifest pin and projection parity (13), residual collector/replay (43), and currency gate (21) tests passed again, as did `check-model-currency`.

## Review Triage Log

### 2026-12-15 — Independent profile, integration, and vendor-data review

- A required continuation kind must resolve explicitly. Record `none` for OpenAI Chat and Ollama; do not put Responses continuation facts in a Chat profile.
- Allow a family baseline to clear an optional provider fact. Ordinary completeness checks still reject clearing required facts.
- Preserve the structurally matched snapshot date on family paths, including an exact overlay.
- Reject a version boundary that only changes metadata; list additional declarations on the prior equivalent entry.
- Require a nonempty HTTPS authority for a citation.
- Keep registered pin-capable drivers usable when no default is configured. An unpinned call then refuses before transport. Gemini still admits only its configured model.
- Retain the currency-policy entry even when a provider has neither a key nor a default so retired pins cannot pass initial or staged admission.
- Carry invalid defaults as typed errors so the currency gate can report the real declaration and policy verdict.
- Use parsed TOML spans for defaults and allowed rows, including quoted provider keys.
- Record Kimi K3.1 Pro's Chat Completions reasoning-token key from the vendor example.
- An exact overlay may coexist with the same ID in a family entry's `declares`; the overlay wins. Reject duplicate declarations within the same layer.

### 2026-12-15 — Focused re-review and corrections

- Reject authority userinfo, including hostless `https://reviewer@/guide`; regression is part of the metadata witness.
- Reject missing or malformed runtime currency allowlists before serving. A syntactically valid pin without a default remains tested against its provider policy.
- Use each judge and `allowed` value's own TOML span, including escaped spellings and duplicate values. Retirement expectations are provider-specific.
- The collector witness now sends a valid synthetic receipt token through the real recording parser; it still performs no provider calls.

## Verification

- `cargo test --locked --offline -p maos-providers --test model_profiles_s3a`
- `cargo test --locked --offline -p maos-bin --test manifest_model_pin_s1 --test residual_closure_29`
- `cargo test --locked --offline -p xtask --test model_currency_gate`
- Run the named targets with nonzero case counts, `xtask check-model-currency`, `xtask check-ticket-tree`, and scoped `xtask prepush` before pushing `main`.

- Planted one red in the family-path `ModelProfiles::resolve` exact-overlay branch, temporarily preventing the exact hit. An exact id that was also declared reported `unit@2.2` instead of `models:unit-2-2-20260101`; the exact overlay witness failed with exit 101 in 9 s. Restored the direct exact-hit branch in place.
- All named exits executed and passed: `model_profiles_s3a` (11), `manifest_model_pin_s1` (11), `residual_closure_29` (43; built `maosctl` via `maos-cli` first), and `model_currency_gate` (21). `check-model-currency` audited 27 pins across 19 files. Suite also covered the provider error/receipt regressions and the composition endpoint and source-roster witnesses. `check-ticket-tree` and `check-kernel-baseline` passed with the unchanged 29,349-line kernel pin.

## Auto Run Result

Status: done

- Provider model defaults and documented facts live in the reviewed data file. Runtime selection, admission, collector, and offline currency audit use it without adding a dependency or changing kernel code. Existing request normalization, provider endpoints, and the exact Orchestrator holdout are preserved.
- Corrected `main` landing `417dc5460b0969121d6a0bfb8e52c9afb59d4527`: local scoped `prepush` exited 0 in 935 s (48 checks passed; 6 explicit skips). The prior local journey failure came from a stale canonical `maosctl`; rebuilt that fixture normally and re-ran the A2A and Butler witnesses. No CI or test exclusion was added.
- [Hosted discipline, attempt 1](https://github.com/lunarpulse/maos/actions/runs/49605662992/attempts/1) passed the image limit but hit a certificate-rotation timeout and a Butler isolation witness failure. Both jobs passed on [attempt 2](https://github.com/lunarpulse/maos/actions/runs/49605662992/attempts/2); the signed evidence gate correctly refused ledgers from mixed attempts.
- [Hosted discipline, attempt 3](https://github.com/lunarpulse/maos/actions/runs/49605662992/attempts/3) passed on that same SHA with a complete same-attempt ledger set. `workspace-test-suite`, `check-multi-tenant-loom`, `check-ship-gate-completeness`, `release-ready`, and `aggregate` passed. The container measured 139,870,713 B against the unchanged 140,022,361 B cap (151,648 B headroom).
- No hosted branch or PR jobs, no live provider calls, and no release/tag. This closing commit changes only this plan and does not request another hosted run.

## Open item accepted at epic close (2026-12-18)

The OpenAI default (`default_model = "gpt-4o-mini"`, `xtask/model-profiles.toml`), the currency policy's allowed list (`gpt-4o-mini` and `gpt-4o-mini-2024-07-18`, `xtask/model-currency.toml`) and the Orchestrator holdout (`ORCHESTRATOR_OPENAI_EVAL_MODEL = "gpt-4o-mini-2024-07-18"`, `crates/maos-bench/src/halt_eval.rs`) still use `gpt-4o-mini`. The vendor retirement is dated 2027-01-14 per the Implementation Notes above.

Ruling: no default or holdout migration is made now. The steward's currency gate and escalation procedure (31.6) are the mechanism that surfaces the retirement; a migration needs a named-human escalation decision before 2027-01-14. A currency gate is not a live availability guarantee.

This is an orchestrator ruling recorded as an accepted open item. It has not been approved by the operator; the operator is asked to confirm it.
