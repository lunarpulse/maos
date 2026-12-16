---
title: 'Unknown model ids are refused before any network call'
type: feature
ticket: 5
created: '2026-12-16'
status: done
baseline_revision: 'a20419f943993909e55be51e372f9776a5edb7c9'
route: full
route_source: auto
risk: high
review: thorough
review_source: auto
lenses_ran: [strict-serving, offline-diff, eval-safety]
review_loop_iteration: 2
followup_review_recommended: false
context: ['{project-root}/docs/testing/proof-contract.md']
warnings: []
deferred: []
---

<intent-contract>

## Intent

Refuse model selectors that do not resolve to a reviewed exact entry or an eligible family version before provider transport. Give model-profile reviewers a deterministic before/after diff of every allowed id's resolved facts and provenance, checked against explicit change declarations.

## Boundaries & Constraints

**Always:** Preserve exact admitted request bytes, pin precedence, Gemini's configured pin requirement, separate Host admission, existing error mappings, image cap 140,022,361 B, and hermetic verification. Profile membership does not grant access.

**Never:** No kernel source, WIT, dependency or cassette-schema changes, paid provider calls, branch/PR CI, or release dispatch. Do not reinterpret keyless historical replay or link full profile compilation into the serving image.

## I/O & Edge-Case Matrix

| Scenario | Input | Observable result |
|---|---|---|
| No matching profile | Explicit pin or configured default for each provider; ordinary, recorded, and recording preflight | Zero transport; existing `ModelPinRefused` / `Unconfigured`, no selector echoed |
| Family coverage | Exact-only id, eligible forward version, or id below baseline with attempted exact overlay | Exact, inherited, or refused; invalid overlay fails offline validation |
| Judge recording | Live judge uses a nonmatching pin | Reject before survey spend; historical replay semantics unchanged |
| Profile change review | Two policy/profile snapshots and declared expected ids | Stable JSON of union of allowed identities with their before/after facts and provenance; missing, stale, malformed, or duplicate declarations fail closed |

</intent-contract>

## Code Map

- `crates/maos-providers/src/model_profiles.rs`, `model_profiles/wire_data.rs` and `build.rs`: keep the offline validator and generate inert provider-keyed matching data from the same facts.
- `crates/maos-providers/src/model_wire.rs`, `provider.rs` and live drivers: match exact/eligible family with no per-request allocation, then serialize existing wire rules; refuse before transport and recording authorization.
- `crates/maos-bench/src/distill_eval.rs`: check live judge before any inference, not replay.
- `xtask/src/model_profile_diff.rs`, `check_model_currency.rs` and `main.rs`: compare each side of the reviewed policy/profile inputs without provider calls.

## Tasks & Acceptance

- [x] Given unknown, cross-provider, and below-baseline selectors, prove zero requests through every live driver and live judge recording.
- [x] Given valid exact/family selectors, preserve existing request golden bytes and prove forward inheritance, provenance, and rejection of a below-baseline exact overlay.
- [x] Check deterministic diff, unexpected/stale declarations, invalid input, and policy add/remove.
- [x] Pass focused witnesses, one planted red, scoped prepush, and exact-SHA main CI.

## Implementation Notes

- Delegated ruling: retain current provider error contract (`ModelPinRefused` for explicit pins, `Unconfigured` for defaults). No change to kernel error or public receipt layout. Unknown Mythos IDs now refuse rather than using 31.4's temporary compatibility behavior; do not invent complete profiles or add any allowed id.
- `xtask model-profile-diff --before <profiles.toml> --after <profiles.toml> --before-policy <currency.toml> --after-policy <currency.toml> --expected-changes <impact.toml>` compares both sides. Example declaration: `expected_changes = [{ provider = "anthropic", id = "claude-sonnet-5-5" }]`. An intentional empty set is `expected_changes = []`.

## Plan Change Log

## Review Triage Log

- Preserved historical validation for the retired omission list without serving it (reported by two lenses).
- Migrated the Ollama witness to a real catalog ID, with a counterexample for the old unlisted model. Added the Gemini matching-pin refusal so its catalog check is exercised after configured-id equality.
- Required every shipped provider default on both diff sides and kept each in its own allowlist. Fixed the declaration ordering and independent Opus descendant expectations.
- Tested actual missing-file reads. Escaped programmatically decoded controls in validation diagnostics and rendered Unicode report strings as valid JSON escapes without changing parsed values.
- Corrected the stale historical-input field comment to match validation.

## Verification

- `cargo test --locked --offline -p maos-providers --test admitted_models_s1 --test model_profiles_s3c`, plus directly affected provider witnesses in both serializer modes.
- `cargo test --locked --offline -p xtask --test model_currency_gate --test model_profile_diff_s3c` and the real catalog gates.
- Host/eval and kernel-boundary test targets affected by the change; release size comparison, scoped prepush, then one hosted main run.

- Planted red: temporarily made the no-family/no-exact branch of `model_wire::policy` return the pass-through policy. `an_uncatalogued_or_below_baseline_pin_is_refused_by_every_driver_with_zero_io` failed with `anthropic: unexpected Ok(())` (exit 101, 15.46 s). Restored refusal in place.
- Integrated focused run: 325 tests passed (176 provider, one insertion-order golden, 104 Host/eval, 11 kernel boundary, 33 currency and facts diff). Rebuilt the canonical `maosctl` fixture. The real 31.4→31.5 diff returned 26 rows, zero unexpected changes and zero missing declarations.
- The first prepush rejected `expect` when decoding generated wire data. The runtime now caches a typed decode result, propagating a Serde build defect separately from an unknown selector. After this fix, 181 focused tests passed (86 provider, one insertion-order golden, 61 Host/eval, 33 currency and facts diff). The Serde gate passed without exemptions.
- Final prepush passed in 1,148 s: 49 pass, 5 explicit skips. Included scoped nextest, kernel libtest, model currency (27 pins across 19 files), composition root, ticket tree and the exact 29,349-line kernel pin. An earlier normal-concurrency run missed two unrelated verifier timing bounds; both passed in isolation, then all scoped tests passed with `NEXTEST_TEST_THREADS=6`. No tests, timeouts, cgroup rules or gates were changed for the retry.
- Final local x86-64 release `maos`: 61,147,368 B, up 9,968 B from 31.4. `nm` found no linked full profile validator, resolver or grammar compiler. Assuming other image bytes stay fixed projects 139,962,041 B against the unchanged cap (60,320 B headroom); hosted measurement remains authoritative.

## Auto Run Result

Status: done

- The five live provider identities refuse unknown or below-baseline selectors before either transport or recorded authorization. Historical replay and admitted request bytes were preserved. Operators can diff two reviewed profile/policy snapshots and gate the result by exact declared impact.
- Fast-forwarded only `main` to `8de5906fe5f6c97493c4770ce5c3f1afc4bc0b17`. [Exact main push CI, attempt 2](https://github.com/lunarpulse/maos/actions/runs/49853228938/attempts/2) passed the workspace suite, multi-tenant loom, container, ship-gate completeness, release-ready and aggregate. No branch or PR CI.
- Attempt 1 failed the loom gate because the existing `spawned_swap_20_9` timeout witness unexpectedly completed a swap. The witness passed in final local prepush (6,032 scoped tests, zero failures) and in the second hosted attempt. One retry of the same main-push workflow retained same-attempt signed evidence; no new code push, gate bypass, or changes to that test.
- The passing hosted container measured 139,954,277 B against 140,022,361 B (68,084 B headroom). The cap and kernel source pin were unchanged.
