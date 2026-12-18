---
id: 7
type: story
title: "Migrate the OpenAI default without rewriting evaluation evidence"
parent: epic-31-model-identity-and-profiles
covers: ["R3", "R5", "R6"]
after: [1, 2, 3, 4, 5, 6]
refined: true
hitl: true
risk: high
---

# Migrate the OpenAI default without rewriting evaluation evidence

## Description

Move the OpenAI profile default and shipped live-use pins off the model scheduled to shut down on 2027-01-14, while preserving measured holdout and replay evidence. Myoungki Jung must personally approve the exact steward decision before regeneration. Risk is high: a wrong pin, price, cap, or provenance can break serving or misstate cost and evaluation results.

## Requirements

1. **Evidence gate first** (R3, R6). **Given** the candidate `gpt-5.6-sol`, **when** the steward prepares the migration, **then** record dated primary-source evidence for its availability, Responses dialect, output cap, price and applicable price units and tiers, with a reviewed complete profile and currency-policy disposition. The reviewed 2026-12-18 wire evidence supports Responses and a 16–128,000 output-token range; the profile records those facts, but the shipped price book has no Sol row. No reviewed Sol price is established by the cited evidence. Stop without migration if current reliable price or any other necessary fact cannot be established; do not invent a rate. The existing wire evidence is documentation, not a live capture or guarantee of literal model echo.
2. **Human approval gate** (R3, R6). **Given** evidence supports the candidate and the profile change has been prepared, **when** the steward is about to regenerate the baseline or golden, **then** stop and ask Myoungki Jung to approve exactly `provider = "openai"`, `id = "default_model"`, `category = "default"`, `from = "gpt-4o-mini"`, `to = "gpt-5.6-sol"` in `xtask/model-profile-steward-decisions.toml`; the build never writes or impersonates the human approver. Resume only after the named human actually approves and the approval is recorded. Separately surface any price, pinned-behavior or retirement transition requiring a steward decision with its exact row and obtain named-human approval before regeneration; prior sampling approvals are not approval of these changes.
3. **Live selection and currency** (R3, R5). **Given** the approved change, **when** an unpinned OpenAI route is selected, **then** the profile default, host catalog, admission and live collector select `gpt-5.6-sol`; an explicit valid manifest pin still wins. Migrate shipped live-use manifest/catalog/example/template pins and their dependent assertions only where they are live configuration, keeping generated templates in sync. Verify every shipped live pin remains served and its capability authorization matches the selected route. Add an evidence-backed price-book entry if necessary without removing historical price rows; exact model matching must price the new route rather than silently charge zero. The offline currency and steward gates pass without pretending the old historical pin is live-available.
4. **Caps and preflight** (R5). **Given** a migrated live route, **when** its requested cap is outside 16–128,000 or its live judge cannot be served, **then** it refuses before a paid step, reservation or transport; no cap is silently raised or lowered. The existing eight-token judge is not serviceable on a Sol model: keep a served non-Sol judge if one exists and is properly reviewed, or refuse the configuration before any survey or paid work. Never claim a Sol judge is served merely because it is an allowed model. Counting transports, budget spies and credential-collision cases reach the driver's actual refusal on all driver and cassette/fixture replay paths, in the order prepare → check_intent → reserve.
5. **Evidence remains evidence** (R3, R6). **Given** the historical Orchestrator holdout, its calibration corpora, recordings, cassettes and Spirit archives, **when** the default migrates, **then** their pinned `gpt-4o-mini-2024-07-18` or original model identities, raw artifact bytes, results and committed cassette/archive bytes remain identical; replay stays possible without a live call. Record that the snapshot retires on 2027-01-14 and is historical, not a claim of live service. A new holdout model or recalibration is a separate paid-evaluation ticket requiring explicit operator spend approval; this story performs neither. Live evaluation reports observed requested and returned provenance and refuses an unservable configuration before any paid step.
6. **Observable parity and safe diagnostics** (R3, R5). **Given** the migration, **when** complete before/after request tables are compared, **then** the only changed default bytes are the explicitly stated OpenAI default-route delta; every other vendor's default bytes remain identical. Commit before-goldens first and pin their SHA-256; derive after-goldens from those bytes with the stated delta and compare complete tables, not samples. Keep documented-shape fixtures synthetic unless an actual vendor capture exists. Diagnostics and comments contain no ticket references or chronology and never echo model IDs, credentials, untrusted strings or artifact bytes. Retain raw artifact bytes. If any new enum/outcome variant is needed, grep every consumer and update all arms with zero kernel arms; stop instead if kernel changes are necessary.
7. **Proof** (R3, R5, R6). **Given** each new consumer-visible test, **when** its fix is planted out, **then** that test fails, and it passes restored. Every registered verification target runs at least one test. Record full touched-crate suite results compared to a baseline, the exact revision, nonzero test counts and all deviations; no kernel source change or baseline re-pin is permitted (hard stop with the precise reason), and no dependency, feature, WIT or CI change is permitted.

## Boundaries

- No provider calls, live evaluation, spend, runtime discovery, fallback or silent model substitution. Human approval is not permission for a paid evaluation.
- Do not retire/remove historical policy or pricing needed to replay or account for past evidence; distinguish retained offline compatibility from a live serviceability guarantee. Do not change existing calibration results or historical report claims.
- Preserve explicit user pins and other vendors' behavior; migrate only shipped live-use defaults, not arbitrary historical tests or fixtures that intentionally exercise the legacy dialect.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-31-model-identity-and-profiles/epic-31-model-identity-and-profiles.md`, R3, R5, R6 and Constraints.
- retrospective — `_bmad-output/initiative-maos/tickets/epic-31-model-identity-and-profiles/epic-31-model-identity-and-profiles-retrospective.md`, F2 and Rerun.
- prior plan — `_bmad-output/initiative-maos/tickets/epic-31-model-identity-and-profiles/tickets/story-a-reviewed-profile-file-carries-the-provider-default-models-plan.md`, Implementation Notes and Open item accepted at epic close; the operator's 2026-12-18 filing ruling supersedes that proposed acceptance.
- wire evidence — `_bmad-output/initiative-maos/tickets/epic-33-provider-dialects/evidence/openai-responses-wire-2026-12-18.md`, gate inventory and Not found.
- continuation evidence — `_bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/openai-responses-continuation-2026-12-18.md`, scope and boundaries.
- prior plan — `_bmad-output/initiative-maos/tickets/epic-33-provider-dialects/tickets/story-openai-is-served-through-responses-with-no-server-side-storage-plan.md`, review fixes and judge limit.

## Notes

- Decision D1 (2026-12-18, operator): do not accept retirement migration as an open item; file this story first. This supersedes the earlier unapproved proposed acceptance, not the historical text of that plan.
- Decision D2 (2026-12-18, delegated): target `gpt-5.6-sol`, already selected for Responses and admitted in currency policy, rather than the vendor-suggested Luna, which is not in the selected Responses set. Its price is not reviewed in the shipped book; criterion 1 is a real stop gate, not an assertion that the price is known.
- Decision D3 (2026-12-18, delegated): preserve the exact holdout and all replay evidence; changing the model changes measured calibration, so a separate spend-approved measurement is required.
- Decision D4 (2026-12-18, delegated): do not automatically switch the eight-token judge to Sol or raise its cap; preflight refusal preserves truthful serviceability and avoids paying for surveys that cannot be judged.
- Inventory at filing: profile default `xtask/model-profiles.toml:17`; allowed legacy pins `xtask/model-currency.toml:124-125`; price rows `xtask/provider-pricing.toml:29-40`; live manifests `spirits/hello-spirit/manifest.toml:13`, `spirits/orchestrator/manifest.toml:39`, `spirits/researcher/manifest.toml:49`; historical holdout `crates/maos-bench/src/halt_eval.rs:924`; replay/score configuration `crates/maos-bench/src/spirit_replay.rs:189`, `crates/maos-bench/src/spirit_replay/hello_score.rs:501`. Classify these last replay paths and all `rg` hits before changing them: they may encode measured evidence rather than live defaults. Test and fixture occurrences include attribution, legacy Chat dialect and recorded identities and must not be globally replaced. `tests/fixtures/spirit-eval-28-4/hello*.json` are historical recordings; preserve their bytes. Re-scan manifests, templates, examples, catalogs, judge defaults, tests and all recordings at implementation time, document each classification, and preserve any measured corpus.
- Extra high-risk check: independently review the complete route-to-price and preflight matrix, including each shipped manifest and live evaluation entry, against the final recorded decision rows.

## Verification

Each command below is registered in the entry; the first is a new integration target to be written with nonzero tests covering the migration, authorization, historical byte preservation and actual-driver preflight. Existing named targets already contain tests; record their counts on the implementation revision, and treat zero as failure.

- `cargo test --locked --offline -p maos-bin --test openai_default_migration_31_7`
- `cargo test --locked --offline -p maos-providers --test openai_round_trip_test`
- `cargo test --locked --offline -p xtask --test model_currency_gate`
- `cargo test --locked --offline -p xtask --test model_profile_steward_s9`
- `cargo test --locked --offline -p maos-bin --test eval_distill_18_3`
- `cargo test --locked --offline -p maos-bin --test residual_closure_29`

Additionally run whole suites of each touched crate and compare failures to its baseline. Known maos-bin baseline reds: `crypto_real_boot_20_13`, `directed_task_22_4`, `spawned_scope_17_3c`, `wasm_skill_authoring_20_8`; known flakes: `stub_scenes::deadlines_kill_is_bounded_and_verdict_is_shared`, `spawned_lifecycle_20_9`, `external_kms_wiring_23_8`. Do not classify a new failure as baseline without comparison. Measure kernel source delta as zero. These are future build checks, not results claimed by filing.
