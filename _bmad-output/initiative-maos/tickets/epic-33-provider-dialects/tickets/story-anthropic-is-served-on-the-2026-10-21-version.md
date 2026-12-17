---
id: 3
type: story
title: "Anthropic is served on the 2026-10-21 version"
parent: epic-33-provider-dialects
covers: ["R3"]
after: ["31.4", "32.1"]
refined: true
hitl: true
risk: medium
---

# Anthropic is served on the 2026-10-21 version

## Description

The Anthropic version changes independently, after request cleanup, with reviewed request goldens and truthful judge provenance. A person must provide and approve the missing version-specific thinking and output-cap facts before implementation; this is a clean stop, not permission to infer them from the older API. The 32.2 judge provenance must be present before the judge criterion can pass.

## Acceptance criteria

1. **Vendor-fact gate — first, before any fixture, profile, header or production edit (R3).** Given the checked-in reviewed material, when the builder checks the 2026-10-21 contract, then stop with exactly `blocked on operator ruling: vendor facts for 2026-10-21 not in reviewed material`. The design's version row establishes that `temperature`, `top_p`, and `top_k` are rejected on every model and that omitted sampling defaults include temperature 1.0; its generic thinking and `max_tokens` rows and the model profile do not explicitly establish that the existing thinking controls and cap semantics apply under this version. Neither their silence nor a profile for the 2023 header proves compatibility. To clear the block, an operator supplies checked-in, reviewed vendor material explicitly covering 2026-10-21 for the supported models and request shapes: allowed thinking fields and switches, their interactions and defaults, output-cap field and inclusion/limit semantics, and the all-model sampling removals and defaults. The operator records the sources, review and a ruling stating the precise allowable wire delta here; resolve any conflict with the criteria before work resumes. No network, vendor probe, live call, or guessed semantics. If reviewed facts require additional body changes, stop for a scope ruling rather than silently broadening this story.

2. **Pre-cutover bytes (R3), conditional on clearing criterion 1.** Given the unchanged current tree, when work starts, then capture through a counting fake transport and commit byte goldens of the current header and bodies before production changes. Preserve and independently verify the existing 31.4 body fixture; additionally capture any current cases it does not cover: admitted 4.x and 5.x models, temperature absent, zero and nonzero, default and explicit thinking intents, both an existing thinking switch and no switch, and multiple caps. Record the capture revision and cases. Preserve the old fixtures, never overwrite or re-bless them. No capture requires a live request.

3. **Version and exact reviewed delta (R3).** Given the cleared facts and pre-cutover cases, when each admitted Anthropic call is sent, then the header is `anthropic-version: 2026-10-21`, and the body contains none of `temperature`, `top_p`, `top_k` regardless of model, thinking or requested value. Subject to the cleared facts explicitly confirming compatibility, retain precisely the resolved thinking and `max_tokens` values and every other body byte; otherwise criterion 1's stop applies. Derive expected after-goldens from the 31.4 and newly captured before bytes by removing only temperature where present; compare the live bytes to these separately reviewed expectations, not regenerated output. Assert a structural before/after delta and header independently; test a 4.x case that previously carried temperature and a 5.x case that did not. Preserve unknown-model refusal and the exact pinned model. Parity against the full resolver covers every declared Anthropic id if the projection or profile changes; distinguish model-level facts from the version-wide sampling override.

4. **Truthful applied plan and early refusal (R3).** Given a valid Anthropic request with temperature `Some(0.0)` or `Some(0.25)`, when it is resolved, then the omitted request is recorded as `SamplingNotSent`, `greedy_applied` is false, and thinking and wire cap report what was actually sent; no temperature means no sampling degradation. With `DegradeAndRecord` the request can proceed; with `Refuse`, `check_intent` and the normal path return the same sanitized refusal before transport and before budget reservation. A counting transport and budget spy prove both remain zero; use otherwise valid inputs so another guard cannot cause the result. Test with a credential equal to the model id and with untrusted prompt text: no refusal or diagnostic echoes model ids, credentials or untrusted strings. Review every consumer of any new enum/outcome variant; avoid adding one if the existing representation suffices.

5. **Judge provenance and evaluation comparability (R3).** Given the 32.2 `judge_applied` path and an admitted Anthropic judge that previously sent zero temperature, when an evaluation uses the new version with a fake recorded provider, then both per-evaluation output and sidecar report the actual recorded sampling (`greedy_applied: false` and `sampling_not_sent` where requested), never the requested setting as a fact. Preserve recorded/missing/mixed and replay provenance semantics; do not invent applied data for old cassettes. Include a user-facing evaluation note that pre- and post-flip Anthropic evaluations may not be sampling-comparable: requested zero is no longer sent and the vendor default includes temperature 1.0. No live re-record or spend. New report/archive/cassette fields, if demonstrably necessary, are additive and scoped; frozen evidence retains its bytes.

6. **Regression and exit (R3).** Given fake transport fixtures, when both completion paths run, then response parsing, usage, stop reason, exact returned-model/receipt validation and other providers' request bytes remain unchanged. Planted reds demonstrate that reintroducing temperature, changing thinking or cap, claiming greedy applied, changing the header, and skipping the early refusal each fails its specific test after confirming the plant altered the observed outcome. Every cargo test filter in `verify` must execute at least one test; zero matches is failure. No new variant is introduced without checking every consumer and the kernel stop below.

## Boundaries and stop conditions

- Boundary A: criterion 1 is currently blocked. A human reviews and records the missing vendor facts and resulting delta before any implementation or golden capture.
- Boundary B: criterion 2 commits current bytes; only then may the header and sampling cutover proceed under criteria 3–4. Boundary C: criteria 5–6, provenance and regression evidence.
- No changes to other provider dialects, pin policy, price, continuation, frozen packets, existing Spirit archives or cassette bytes. No live vendor calls or spend. Comments and diagnostics contain no ticket references or chronology.
- Forecast kernel delta: **0 lines** (`crates/maos-kernel-core/src` baseline 29,349). If a kernel source change, baseline change, new error requiring a kernel arm, or a new dependency is unavoidable, stop for an explicit operator ruling; no kernel exception is delegated. Medium risk: the live-vendor protocol and evaluation sampling change. `hitl` remains true for the required source review and ruling.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-33-provider-dialects/epic-33-provider-dialects.md`, R3 and Constraints.
- design — `_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md`, §2.1 version, thinking and cap rows; §5.2 sampling; §7 S7 and Q2; §9 comparability.
- profile — `xtask/model-profiles.toml`, `[providers.anthropic]` and Claude families; reviewed per-model facts, not a 2026 version contract.
- preflight — `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md`, S7 (historical; re-measure before building).
- current fixtures — `crates/maos-providers/tests/fixtures/anthropic_wire_goldens_31_4.txt`.

## Notes

- Decision (2026-12-17, delegated for 33.3), D1: the checked-in version row proves the sampling delta but does not explicitly bind generic thinking and cap facts to the new header; stop pending reviewed version-specific evidence instead of guessing. Rationale: an accepted body on the old version does not establish acceptance on the new one.
- Decision (2026-12-17, delegated for 33.3), D2: independently derive after-goldens from the committed before-goldens plus the approved delta; never re-bless generated output. Rationale: a changed implementation cannot approve its own output.
- Decision (2026-12-17, delegated for 33.3), D3: judge provenance describes actual sampling, and evaluation notes flag the comparability break. Rationale: requested greedy sampling is not actual greedy sampling.
- Re-measured at refinement: `crates/maos-providers/src/anthropic.rs:118` sends the old header; `:155` preflights through the resolver; `:276-286` resolves sampling, `:302-324` records it. `crates/maos-bin/src/budget_control.rs:567` calls `check_intent` before reservation. `crates/maos-bin/tests/eval_distill_18_3.rs:458-468` exercises judge applied provenance. The 31.4 fixture includes old 4.x bodies with temperature as well as 5.x bodies without it. Current profile provider version remains `2023-06-01`; updating it must not misrepresent unreviewed model facts.
- Verify after the human gate clears: `cargo test --locked --offline -p maos-providers --test anthropic_5_5_live_leg_correction anthropic_version_2026_10_21 && cargo test --locked --offline -p maos-providers --test anthropic_5_5_live_leg_correction anthropic_2026_goldens && cargo test --locked --offline -p maos-providers --test recorded_completion_28_4 && cargo test --locked --offline -p maos-bin --test eval_distill_18_3 judge_applied && cargo test --locked --offline -p maos-bin --test request_plan_parity_31_4 && cargo run --locked --offline -p xtask -- check-kernel-baseline`. Proposed filters require at least one test each; include the early-refusal/budget and planted-red coverage under the first two filters or add explicit nonzero filters to the entry and this line.
