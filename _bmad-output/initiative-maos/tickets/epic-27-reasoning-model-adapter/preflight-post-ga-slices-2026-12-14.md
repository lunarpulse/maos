# Post-GA slices S3a–S9: preflight record (2026-12-14)

Re-measurement of the design's slice table (`../../archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md` §7) against revision `f9d3a8b9` (tag `v1.1.0`), done by three independent read-only passes before any slice was filed. Every `path:line` is as of that revision. Size bands are inference from measured files, not measured diffs; every named new test target below is proposed and does not exist yet. The filed tickets are in Epics 31–34; where a ticket and this record disagree, the ticket (after its own refinement) governs.

Common findings: the kernel stays at 22,919 tokei lines against the 23,000 alarm, so every slice is planned with zero kernel growth (even a line-neutral kernel edit changes the pinned file hash and needs baseline maintenance); the design's provider-crate size ceiling is obsolete; all new dependencies and features need a ruling.

## Cluster A — attribution, S3a, S3b, S3c, S9

## Common constraints and drift

- **Filing remains gated:** the epic requires post-GA retrospective refinement and approval before S3a–S9 are filed; S3b/S3c and S9 follow S3a. The attribution ownership proposal for S3c is still open, although the policy itself is ruled (`_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter.md:24-27,50-54`).
- **Kernel budget:** plan zero kernel growth. Even a line-neutral kernel edit changes the pinned file hash and requires baseline maintenance (`xtask/src/main.rs:409-420`). The current KLOC policy gates only kernel-core; the design’s claimed provider-crate ceiling is obsolete (`xtask/kloc.toml:1-6`).
- **Sizing is inference, not a measurement of proposed code.** Existing reference sizes: currency gate 454 physical lines, Anthropic driver 624, provider transport 563, eval driver factory 95. Test and fixture lines are excluded from the requested production-line bands.
- All commands below are **proposed hermetic verification**, not executed. Named new targets do not yet exist.

## S3a — family-first profile file and defaults

**Design.** Embed `xtask/model-profiles.toml`; resolve provider defaults, structural family grammars, baselines, cumulative version changes, exact overlays and declared/inherited provenance. Move model defaults out of code and switch the currency gate to profile defaults; do not change requests (`…/reasoning-model-adapter-design-2026-11-13.md:276-305,307-320,426-446,649`).

**Current state and drift.** Defaults remain in `main.rs:20285-20292`; registration and admission both use them (`crates/maos-bin/src/main.rs:4581-4612,4625-4657`). The newer standalone eval collector also consumes them, and deliberately selects a separate dated OpenAI orchestrator model (`crates/maos-bin/src/spirit_eval/collect/drivers.rs:47-87`). Admission embeds currency policy and treats Gemini specially (`crates/maos-bin/src/admission.rs:1157-1186`). The currency gate scans five constructor hosts and tuple constants, not profile defaults or the judge config (`xtask/src/check_model_currency.rs:18-29`). Its copy-tree fixture must migrate too (`xtask/tests/model_currency_gate.rs:24-49`).

**Touch / size.** [INFERENCE] **L**, not the design’s M: profile loader/matcher/merge in `maos-providers`, `xtask/model-profiles.toml`, `xtask/src/check_model_currency.rs`, `maos-bin/src/main.rs`, `admission.rs`, and `spirit_eval/collect/drivers.rs`; retain the orchestrator’s deliberate override. Profile parsing needs a dependency decision: `maos-providers` has no TOML dependency, while xtask does (`crates/maos-providers/Cargo.toml:10-20`; `xtask/Cargo.toml:34-48`). No new dependency or feature without a ruling.

**Kernel / interfaces.** No intended kernel edit; profile-file schema and gate contract are new/changed. No WIT change intended; run ABI/stability gates if implementation changes public interfaces.

**Ordering.** Before S3b, S3c and S9. The gate and all default consumers must cut over together.

**Acceptance criteria — proposed:**

1. Given a pin and a different provider default, when selected, then the pin reaches the request; without a pin the profile default does.  
   `cargo test --locked --offline -p maos-bin --test manifest_model_pin_s1`
2. Given family baselines, boundaries and exact overlays, when profiles resolve, then cumulative merges, provenance and ambiguity rejection match the design.  
   `cargo test --locked --offline -p maos-providers --test model_profiles_s3a` **(new target)**
3. Given an unknown/default/manifest/judge id or inconsistent profile data, when the offline currency gate runs, then it reports the applicable defect rather than silently passing.  
   `cargo test --locked --offline -p xtask --test model_currency_gate`
4. Given the collector’s orchestrator override and normal default, when its factory selects each, then neither selection changes during the migration.  
   `cargo test --locked --offline -p maos-bin --test residual_closure_29`

**Rulings / recommendation.** Resolve dependency placement and verify current vendor facts before populating profiles; the design explicitly marked OpenAI tier facts unverified (`…design…md:424`). **Re-cut:** separate profile machinery and default/gate cutover into independently reviewable work, but land the cutover atomically. Do not equate the gate’s allowlist with the runtime grammar.

## S3b — sampling/off resolver and judge provenance

**Design.** Replace `NO_SAMPLING`, `thinking_off` and `accepts_sampling` with profile-backed resolution, preserve caps and byte-identical request goldens, and source distill provenance from that resolver (`…design…md:649-650`).

**Current state.** All three stop-gaps still exist (`crates/maos-providers/src/anthropic.rs:136-188`). Distill computes a boolean independently, even when replay replaces the driver (`crates/maos-bench/src/distill_eval.rs:525-540`). Existing correction tests compare parsed JSON, **not bytes**, and explicitly expect unknown and future-family ids to keep temperature (`crates/maos-providers/tests/anthropic_5_5_live_leg_correction.rs:68-73,105-133`). That expectation conflicts with forward inheritance and eventual unknown-id refusal; “byte-identical for every old input” cannot coexist with those changes.

**Touch / size.** [INFERENCE] **M**, `maos-providers/src/anthropic.rs`, shared resolver, `maos-bench/src/distill_eval.rs`, correction and distill tests. Preserve known admitted wire bodies byte-for-byte; distinguish replayed historical provenance from a newly resolved plan rather than claiming historical wire evidence.

**Kernel / interfaces.** No kernel or WIT change intended. Judge sidecar currently has a boolean; an honest unknown/unrecorded value is a schema and consumer change if introduced here, otherwise coordinate with S4/S6 (`crates/maos-bench/src/distill_eval.rs:525-529`; `…design…md:203-205`).

**Ordering.** S3a first. Thinking-aware intent, explicit `Applied`, and historical replay semantics belong with S4/S6 unless explicitly pulled forward.

**Acceptance criteria — proposed:**

1. Given each currently admitted Anthropic request case, when resolved and serialized, then captured request **bytes** match checked-in pre-cutover goldens.  
   `cargo test --locked --offline -p maos-providers --test anthropic_5_5_live_leg_correction`
2. Given Sonnet 5.5 and Haiku 5.5, when constructing requests, then the respective `between_tools` and `disabled` switches are used and sampling remains omitted.  
   `cargo test --locked --offline -p maos-providers --test model_resolver_s3b` **(new target)**
3. Given a judge request, when producing new provenance, then its sampling-applied value comes from the same resolution used for the wire, not a separate model list.  
   `cargo test --locked --offline -p maos-bin --test eval_distill_18_3`
4. Given a historical replay without recorded applied parameters, when producing provenance, then it is not presented as newly observed wire evidence.  
   `cargo test --locked --offline -p maos-bin --test eval_distill_18_3`

**Ruling / recommendation.** Decide whether the replay provenance schema change is pulled forward or explicitly deferred to S4/S6; do not silently reinterpret historical records. **Re-cut** around known-admitted byte identity versus deliberate future/unknown-id behavior changes.

## S3c — unknown-id refusal and resolved-facts diff

**Design.** Reject before transport if neither grammar nor exact entry matches, or a family match is below baseline—even if an exact entry exists. Add deterministic before/after facts-and-provenance diff governed by `expected_changes` (`…design…md:295-310,535-553,651`).

**Current state.** Admission already blocks explicit non-allowlisted pins pre-transport, but this is not grammar validation: the default is automatically admitted and Gemini has an additional configured-model restriction (`crates/maos-providers/src/admitted.rs:23-38`; `crates/maos-bin/src/admission.rs:1175-1186`; `crates/maos-providers/src/gemini.rs:63-75`). Direct driver use and eval paths must also be covered. Forward inheritance changes the current unknown-model behavior noted under S3b.

**Touch / size.** [INFERENCE] **M–L** including runtime enforcement and a real diff tool, not the design’s S: provider registry/resolver and drivers, `xtask` gate/tool and test fixtures. Attribution is a separate cross-cutting story below; merging it here would obscure accounting and policy decisions.

**Kernel / interfaces.** No kernel growth for a provider-local refusal alone. A new `ProviderError::UnknownModel` requires a matching kernel error arm under the current exhaustive mapping (`crates/maos-kernel-core/src/inference/mod.rs:359-367`); avoid claiming zero kernel impact if a distinct end-to-end error is required. No WIT intended; profile and diff input schemas are new.

**Ordering.** S3a before runtime enforcement and diff; coordinate S3b’s changed future-family behavior. Diff tool is needed before S9 can enforce the steward procedure.

**Acceptance criteria — proposed:**

1. Given a nonmatching id, when a completion is requested, then it is refused and a counting mock records zero transport calls.  
   `cargo test --locked --offline -p maos-providers --test admitted_models_s1`
2. Given an exact-only id, forward family id, or below-baseline id with an exact entry, when resolved, then respectively exact, inherited, and refused results occur.  
   `cargo test --locked --offline -p maos-providers --test model_profiles_s3c` **(new target)**
3. Given overlapping grammars or incomplete merged facts, when the gate loads profiles, then it fails closed.  
   `cargo test --locked --offline -p xtask --test model_currency_gate`
4. Given profile changes affecting an undeclared allowed id, when the deterministic resolved-facts diff is checked, then it fails and names the unexpected id.  
   `cargo test --locked --offline -p xtask --test model_profile_diff_s3c` **(new target)**

**Ruling / recommendation.** Decide whether unknown-model must be a distinct public error, with its kernel and API implications. **Split** identity-attribution remediation from S3c; they share identity policy but not execution/accounting boundaries.

## S9 — model-profile steward

**Design.** An offline/out-of-runtime agent procedure gathers dated evidence, resolves and compares facts, uses narrow overlays absent evidence of a forward boundary, regenerates reviewed goldens, checks declared impact, and escalates default, price, pinned behavior and retirement changes (`…design…md:562-613,657`). List endpoints are permitted inputs, but unbilled status was an inference, not established (`…design…md:566-575`).

**Current state.** The existing currency gate is offline and cannot discover retirements (`xtask/src/check_model_currency.rs:11-16`). No profile file or profile-diff mechanism is established by the cited current implementation; S3a/S3c must provide them.

**Touch / size.** [INFERENCE] **S** production lines for procedure/template and fixture-driven automation, excluding generated data/goldens; `xtask` and the eventually approved steward location. No runtime or kernel code, WIT or ABI change intended; evidence-note and `expected_changes` formats are new artifacts.

**Ordering.** Start procedure after S3a; its full enforceable diff and golden workflow requires S3c and S3b respectively. Do not imply S9 can fully pass before those tools exist.

**Acceptance criteria — proposed:**

1. Given a proposed profile change with source quotes, URL, access date and endpoint excerpt, when evaluated, then its evidence note records each change without credentials.  
   `cargo test --locked --offline -p xtask --test model_profile_steward_s9` **(new target)**
2. Given evidence only for one snapshot, when classified, then the proposal uses an exact overlay rather than claiming a family-wide boundary.  
   `cargo test --locked --offline -p xtask --test model_profile_steward_s9`
3. Given a price/default/pinned-behavior/retirement change, when classified, then the escalation list names it; unrelated unexpected resolved changes fail.  
   `cargo test --locked --offline -p xtask --test model_profile_steward_s9`
4. Given changed facts, when goldens regenerate against fixtures, then the reproducible diff is reviewable and never auto-approved.  
   `cargo test --locked --offline -p xtask --test model_profile_diff_s3c` **(new target)**

**Ruling / recommendation.** Operator decides whether and where scheduled network collection runs, and any spend authorization; runtime discovery remains excluded. **Keep, but stage delivery:** procedure first, enforceable regeneration/diff after S3b/S3c.

## Attribution defect cluster, re-measured

| Finding | Status at `f9d3a8b9` |
|---|---|
| **F1 — requested vs returned model** | **Still holds for ordinary OpenAI-compatible completions:** `exchange` passes the requested id into the parser, which writes it as attribution (`crates/maos-providers/src/openai.rs:95-105,120-126,176-180,208-219`); workflow compares that value against the pin (`crates/maos-bin/src/workflow.rs:848-858,876-883`). Gemini and Ollama ordinary parsers likewise attribute the requested id (`crates/maos-providers/src/gemini.rs:97-99,150-154,195-199`; `crates/maos-providers/src/ollama.rs:58-71,145-149,177-187`). **Important drift:** Anthropic now extracts the validated response model, or `None` (`crates/maos-providers/src/anthropic.rs:239-265`). The newer `complete_recorded` paths already demand exact response/request equality and a receipt; this does **not** protect ordinary `complete` (`crates/maos-providers/src/openai.rs:136-158`; `crates/maos-providers/src/provider.rs:301-320`). |
| **F2 — pin rejection is Serde** | **Still holds:** admission rejects an unadmitted pin as `ProviderError::Serde` before transport (`crates/maos-providers/src/admitted.rs:23-38`); kernel maps it to `MalformedResponse` (`crates/maos-kernel-core/src/inference/mod.rs:359-367`). Gemini has a second local `Serde` refusal (`crates/maos-providers/src/gemini.rs:63-75`). |
| **F3 — partial Anthropic text succeeds** | **Still holds:** malformed `type=text` blocks are filtered out; if another text block is valid, the valid fragments are concatenated and returned (`crates/maos-providers/src/anthropic.rs:203-220,254-265`). |
| **F4 — retry header lost** | **Still holds, with newer transport:** the driver asks for `retry-after`, but on non-2xx `post_exchange` retains only status and sanitized body (`crates/maos-providers/src/anthropic.rs:83-93`; `crates/maos-providers/src/provider.rs:146-163`). Kernel reads the body as the retry value and otherwise uses 5000 ms (`crates/maos-kernel-core/src/inference/mod.rs:338-355`). |
| **F5 — consumer accounting coverage** | **Still holds for the cited tests:** the Researcher test asserts wire and `InferenceCall` models, not cost frames (`crates/maos-bin/tests/manifest_model_pin_s1.rs:226-238,282-298`); the Gemini thoughts test asserts the driver’s `(5,29)` result (`crates/maos-providers/tests/usage_s2.rs:224-243`). Kernel emits cost dimensions and model separately (`crates/maos-kernel-core/src/inference/mod.rs:444-469`). This is a gap in those witnesses, not proof no other test covers cost frames. |

### Minimal F1 story proposal

**Contract.** Honor the ruling: record actual provider-requested and provider-returned ids separately, refuse an unapproved mismatch, and never authenticate old receipts retroactively (`_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter.md:51-54`). Apply to ordinary and recorded paths for all five provider identities, including missing/invalid returned ids; preserve existing exact recorded-receipt guarantees unless an approved alias policy explicitly changes them.

**Accounting boundary.** The cost payload’s **type** lives in `maos-domain`, not kernel: `schema_version`, `timestamp_ns`, `spirit_pid`, `provider`, one `model`, `principal`, `attribution_source`, `attribution_confidence`, `dimensions`, plus `CostFrameBody.task_ref` (`crates/maos-domain/src/cost.rs:92-111,121-132`). Kernel **constructs** it, with `model` from response attribution and `TokensIn`/`TokensOut` from response usage (`crates/maos-kernel-core/src/inference/mod.rs:444-470`). `InferenceCall` has no structured requested/returned fields: kernel constructs an intent string from provider and a single response model, falling back to request model or `"default"` (`crates/maos-kernel-core/src/inference/mod.rs:370-388`). `ProviderAttribution` currently has only one optional model (`crates/maos-domain/src/ports/inference.rs:121-130`).

A driver-level mismatch `Err` alone is insufficient: kernel cost frames are emitted only for `Ok` (`crates/maos-kernel-core/src/inference/mod.rs:391-392,444-483`), so it would lose accounting for a paid rejected answer. [INFERENCE] A possible **zero-kernel-growth** design is a non-kernel composition-root `InferencePort` wrapper that receives the successful, separately attributed response *after* kernel accounting, records a correlated requested/returned identity event, then refuses the caller-facing mismatch. It must cover every production and evaluation binding, obtain the actual default-selected request id, and prove reliable correlation; existing single-model cost and `InferenceCall` frames cannot themselves represent both ids. If the ruling requires both ids **inside those existing frames**, kernel construction and a versioned cost-frame/schema migration are required; no zero-kernel solution is established. Unknown or malformed returned identity must not be substituted with the requested id.

**Touch / size.** [INFERENCE] **L** across `maos-domain/src/ports/inference.rs`, all provider parsers and recorded paths, composition roots and consumers, plus accounting/provenance tests; potentially kernel and cost-schema readers if paired fields must live in existing frames. No WIT change intended, but public Rust/domain and possibly serialized cost schemas change; inspect ABI/stability gates. Separate F2–F4 stories unless explicitly approved: F2 typed kernel mapping and F4 retry representation each touch the kernel boundary.

**Acceptance criteria — proposed:**

1. Given a requested id and a different returned id, when ordinary completion runs, then both identities remain distinguishable, the caller receives refusal, and no response is attributed to the requested id as if returned.  
   `cargo test --locked --offline -p maos-providers --test model_attribution_f1` **(new target)**
2. Given missing or invalid returned identity, when any provider returns a completion, then no identity is fabricated and the call is refused under the selected policy.  
   `cargo test --locked --offline -p maos-providers --test model_attribution_f1` **(new target)**
3. Given a paid canned mismatch with nonzero usage, when rejected, then accounting retains the returned identity or explicitly unknown identity and exact input/output tokens, without producing an accepted answer.  
   `cargo test --locked --offline -p maos-bin --test manifest_model_pin_s1`
4. Given a matching recorded completion or a mismatched/missing model or receipt, when recording, then existing receipt guarantees remain enforced and no historic receipt is reclassified.  
   `cargo test --locked --offline -p maos-providers --test recorded_completion_28_4`
5. Given Gemini candidates plus thoughts, when a canned completion reaches the accounting consumer, then `TokensOut` is their sum and `TokensIn` is preserved.  
   `cargo test --locked --offline -p maos-bin --test model_attribution_cost_f1` **(new target)**

**Operator choices still needed:** approved alias/mismatch mapping and ownership; where the durable paired record must reside; treatment and accounting of absent returned identity. These are distinct from the already ruled refusal and no-retroactive-authentication requirements.

## Cross-slice interactions

- S3a’s default migration must include the newer collector and admission catalog, not only `main.rs`; S3b must not accidentally turn a resolved plan into a claim about historical replay.
- S3b’s byte-identity guarantee must be scoped to admitted existing requests: S3c’s refusal and family inheritance deliberately invalidate existing unknown/future-id assertions.
- S9’s enforceable stewardship depends on S3c’s resolved-facts diff and S3b’s actual byte goldens; it cannot make those tools exist by procedure alone.
- F1 should be separately owned and completed before claiming model-attribution correctness. S3c’s identity refusal does not itself solve returned-model verification or paid mismatch accounting.
## Cluster B — S4, S5, S6, S7

## Shared baseline

- Epic 27 records S1 and S2 as done; S3a–S9 remain unfiled pending the prescribed retrospective refinement and approval. S2 fixed usage counting but did **not** add `reasoning_tokens`: today `TokenUsage` has only input and output counts (`_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter.md:16-27,34,40-54`; `crates/maos-domain/src/ports/inference.rs:112-119`).
- **Kernel budget:** 22,919 tokei lines against the 23,000 alarm; plan zero growth, not the design’s estimated ten-line addition (`_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter.md:36-41`; design `§5.8`, `_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md:499-504`).
- **Size bands below are inference, not measured diffs.** Source-surface measurements include `cassette_replay.rs` 593 lines, Spirit `archive.rs` 695, `distill_eval.rs` 1,350, `distill_replay.rs` 1,788, `anthropic.rs` 624 and `openai.rs` 454; these counts include tests. Commands below are proposed hermetic exits, **not run**.
- ABI/WIT changes are not established by these designs; any exposed change needs checking against the existing `stability-matrix` and `abi-diff` gates (`.github/workflows/discipline.yml:162-165,629`). All new dependencies/features require a ruling.

## S4 — intent, Applied, incomplete handling, judge contract

**Design.** Introduce reasoning/determinism intent and `Applied::{Recorded, Unrecorded}`; pre-S6 replay must return `PreS6Replay`, never invent historical settings. Keep current total ceilings, resolve thinking before sampling, return thinking-only cap exhaustion as `Ok(Incomplete{has_text:false})` with usage, and have callers fail *after accounting*. Change judge configuration to `prefer-greedy`, report actual application or null with reason; no determinism guarantee (`_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md:171-205,236-268,652,675-678`).

**Current state and drift.**

- Domain still exposes `max_tokens`, optional temperature and model ID; responses have no Applied, incomplete stop, or reasoning breakdown (`crates/maos-domain/src/ports/inference.rs:67-119`). Anthropic still has exact-ID `NO_SAMPLING` and `thinking_off` stop-gaps, and rejects *all* responses with no text block before usage is returned (`crates/maos-providers/src/anthropic.rs:136-188,192-219`). Kernel emits cost attribution only on `Ok`, so caller rejection must follow successful accounting (`crates/maos-kernel-core/src/inference/mod.rs:391-452,482-486`).
- Researcher reports context then accepts empty text; Butler and Orchestrator report context before parsing; ordinary Hello accepts empty text, while **new strict Hello** already checks the canonical introduction. These are now at `spirits/researcher/src/lib.rs:1364-1390`, `spirits/butler/src/lib.rs:1641-1663`, `spirits/orchestrator/src/lib.rs:522-545`, `crates/maos-spirit-hello/src/lib.rs:279-314,319-361`.
- The design’s caller audit is no longer exhaustive: Mira now parses model text and emits `signal_format_error` on empty output; Nash explicitly refuses empty text. Their production prompts and historical replay revisions are distinct (`spirits/mira/src/task.rs:338-374`; `spirits/nash/src/lib.rs:295-330`; `crates/maos-bench/src/spirit_replay/mira.rs:111-132`; `crates/maos-bench/src/spirit_replay/hello_nash.rs:39-50`). Preserve their failure semantics and assess whether typed incomplete diagnostics are required.
- Judge currently requests eight tokens at temperature zero; its verdict parser safely rejects invalid text without echoing it. Bench **infers** a boolean from `accepts_sampling`, rather than reading the actual response; sidecar and report store that boolean (`crates/maos-eval/src/distill_replay.rs:62-99,398-419,490-509`; `crates/maos-bench/src/distill_eval.rs:521-529,850-871,924`). The gate still requires temperature, top-p and seed, and `eval-report` requires a boolean: changing only the config or sidecar breaks downstream validation (`tests/judge-config.toml:4-10,24-50`; `xtask/src/check_judge_config.rs:104-130`; `xtask/src/eval_report.rs:2551-2566`; `.github/workflows/discipline.yml:264-267`).
- Spirit evaluation has a **separate**, strict `maos.spirit-replay-archive.v1`: it binds request hash, options and exact route, constructs `InferenceResponse` itself, and denies unknown fields. It must be migrated or explicitly retain truthful unrecorded semantics independently of journey cassette v2 (`crates/maos-bench/src/spirit_replay/archive.rs:1-28,71-129,211-269`).

**Impact and ordering.** **L**, re-cut from design’s M: domain, providers, all callers, `maos-bin` replay, `maos-bench` Spirit archive/collector and distill, `maos-eval`, judge config, `xtask` validator/report and test fixtures. **Kernel: yes** if new provider error variants or TL/telemetry Applied propagation are delivered as designed: the exhaustive mapping and log are in `crates/maos-kernel-core/src/inference/mod.rs:359-389`. Zero growth requires a reviewed relocation/refactoring or a scope ruling; do not silently omit provenance. Rust domain contract, judge/report schema and potentially Spirit archive schema change; WIT impact unverified. S3a/S3b profile/resolver first; S4 must precede S6. Preserve existing caps, including Hello 256, Butler 512, Mira 400, Nash 300 and judge 8 at cited caller locations.

**Acceptance exits** — new test names are proposed filters in existing package library targets:

1. Given thinking enabled and greedy requested, when resolved, then sampling is omitted and degradation recorded, or refused under `Refuse`: `cargo test -p maos-providers --lib thinking_aware_sampling`.
2. Given Anthropic thinking-only `max_tokens`, when parsed, then an empty incomplete response retains billed usage: `cargo test -p maos-providers --lib thinking_only_incomplete_preserves_usage`.
3. Given empty incomplete responses, when Researcher, Butler, Orchestrator and Hello consume them, then each fails explicitly after applicable context accounting: `cargo test -p researcher --lib researcher_survey_rejects_empty_incomplete_after_usage && cargo test -p butler --lib butler_empty_incomplete_is_typed_not_a_parse_error && cargo test -p orchestrator --lib orchestrator_empty_incomplete_is_typed_not_a_parse_error && cargo test -p maos-spirit-hello --lib hello_empty_incomplete_is_an_error_not_an_empty_introduction`.
4. Given an incomplete judge response and an unrecorded replay, when evaluated, then the judge refuses it without echoing provider text and provenance is null with reason, not inferred: `cargo test -p maos-eval --lib judge_empty_incomplete_is_refused_with_reason && cargo test -p maos-bench --lib judge_unrecorded_applied_is_null`.
5. Given the new judge contract and replay fixtures, when checked, then the gate and report accept truthful new provenance and reject invalid values: `cargo test -p xtask --test check_judge_config_integration && cargo test -p maos-bin --test eval_distill_18_3 && cargo test -p maos-bin --test eval_spirit_replay_28_4`.

**Rulings/risks.** Product: confirm typed incomplete handling for Mira/Nash and how historical report consumers distinguish null/mixed Applied values; no change to Q3–Q5 is implied. Engineering: Spirit archive’s strict option comparison cannot simply interpret a historical temperature as newly observed wire behavior. Audit all response constructors and exhaustive matches. Preserve frozen packet bytes and disclosure behavior.

**Disposition: re-cut.** Separate contract/resolver and caller/accounting migration from judge/evaluation-protocol migration, but make their landing order explicit and ensure each intermediate revision compiles and records honest provenance. The design’s M estimate misses new archive and report consumers.

## S5 — OpenAI Responses and Kimi Chat

**Design.** Add OpenAI Responses with `store:false`, generic typed invalid requests and incomplete handling, including empty output with usage; retain Kimi on Chat with `max_completion_tokens`, reasoning effort and fixed sampling omitted (`_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md:251-274,653,680`).

**Current state.** `OpenAiProvider` currently serves both OpenAI and compatible Kimi through `/v1/chat/completions`, sends `max_tokens` and optional temperature, and expects `choices[0].message.content` (`crates/maos-providers/src/openai.rs:18-25,45-74,95-122,145-170,176-206`). Both `complete` and `complete_recorded` share the exchange; the latter validates the returned model and vendor receipt, important for the newer evaluation protocol (`crates/maos-providers/src/openai.rs:102-127,131-158`; `crates/maos-providers/tests/recorded_completion_28_4.rs:1-5`). S2’s usage parsing is present; optional reasoning breakdown is not (`crates/maos-providers/src/openai.rs:204-214`; `crates/maos-domain/src/ports/inference.rs:112-119`).

**Impact and ordering.** **M [inference]**, potentially L if receipt/protocol migration is coupled: `maos-providers/src/openai.rs`, profile/resolver, canned wire tests and recorded-completion tests; new domain error/usage fields depend on S4. **Kernel: yes** if adding the designed new typed provider errors, because of its exhaustive mapping (`crates/maos-kernel-core/src/inference/mod.rs:359-367`); no growth budget. No intended WIT change; external wire schema changes substantially. S3a profiles and S4 intent/Incomplete/Applied should land first; preserve the 2026-12-06 requested-versus-returned model ruling (`_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter.md:51-54`).

**Acceptance exits:**

1. Given an OpenAI Responses request, when sent through a fake transport, then `/v1/responses` receives the resolved model and `store:false`: `cargo test -p maos-providers --test openai_round_trip_test responses_store_false`.
2. Given a Responses max-output incomplete with no visible text, when parsed, then it is `Ok` incomplete with usage; partial text remains available: `cargo test -p maos-providers --test openai_round_trip_test responses_incomplete`.
3. Given a Kimi pin, when resolved and sent, then Chat uses `max_completion_tokens` and supported effort while fixed sampling fields are absent: `cargo test -p maos-providers --test kimi_round_trip_test kimi_reasoning_wire`.
4. Given a canned 400 or a recorded completion, when processed, then rejection is typed and sanitized, and returned model/receipt checks remain enforced: `cargo test -p maos-providers --test error_body_rejection_live_leg && cargo test -p maos-providers --test recorded_completion_28_4`.

**Rulings/risks.** `store:false` is already ruled, not a universal retention guarantee. Product decision: whether all eligible OpenAI pins move to Responses at once or profile-select dialects; preserve Kimi separately. Validate actual vendor field semantics during implementation rather than infer error subtypes from message text.

**Disposition: re-cut into Responses and Kimi if independently testable**, sharing S3/S4 prerequisites; receipt validation and accounting belong in each change, not a deferred follow-up.

## S6 — journey cassette v2 and replay provenance

**Design.** After S4, record canonical plan digest, Applied and reasoning usage; one-time rewrite v1 to v2, label historical entries `unrecorded-v1` or seed, skip strict plan comparison only for those, and report the exception. Synthetic continuation handles contain no sensitive bytes; sending one must be refused (`_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md:485-497,654`).

**Current state and drift.**

- Journey replay accepts only `maos.journey.cassette/v1`; strict mode compares prompt hash/length, not wire plan. Recorder writes v1, response stop reason as a string and two usage counters (`crates/maos-bin/src/cassette_replay.rs:36-57,96-123,160-193,291-317,344-352`).
- Distill and halt evaluate cassette entries directly; `xtask` report/evidence readers also inspect prompt hashes and entries. Migration must include these readers, committed journey cassettes and generated test variants—not just `CassetteReplayProvider` (`crates/maos-eval/src/distill_replay.rs:35-41,387-395`; `crates/maos-bench/src/distill_eval.rs:950-955,1306`; `crates/maos-bench/src/halt_eval.rs:799`; `xtask/src/eval_report.rs:1741-1744,2223-2228`; `xtask/src/eval_report/halt_evidence.rs:177-188`). Existing cassette families include `j0`, `j1`, `j5`, `j-butler`, `j-researcher`, and `providers` (`crates/maos-eval/src/distill_replay.rs:35-38`; `crates/maos-bench/src/halt_eval.rs:89-106,137`).
- Spirit archive is **not** journey cassette v1: strict schema, independent writer/replayer, trusted external archive SHA and exact option checks (`crates/maos-bench/src/spirit_replay/archive.rs:1-28,71-129,211-269,625-683`). Explicit Spirit replay refuses fallback to legacy cassette (`crates/maos-bin/tests/eval_spirit_replay_28_4.rs:435-444,480-481`). It needs a separately specified Applied/option evolution, not blind inclusion in a journey rewrite.
- Frozen packets in `tests/fixtures/spirit-eval-28-4/` are corpus/label custody artifacts, not journey cassettes: 29.2 asserts exact byte transforms and immutable-base comparisons. Rewriting them to “v2 cassette” would invalidate custody (`crates/maos-bin/tests/residual_closure_29/frozen_packet_hygiene_29_2.rs:1-5,15-25,113-140`). Mira/Nash bind compiled prompt revisions to corresponding packets (`crates/maos-bench/src/spirit_replay/mira.rs:111-132`; `crates/maos-bench/src/spirit_replay/hello_nash.rs:39-50`).

**Impact and ordering.** **L [inference]** if all consumers and independent Spirit archive compatibility are included, versus design M; split by format. Journey: `maos-bin`, `maos-bench` halt/distill, `maos-eval`, `xtask` report/evidence and `crates/maos-journey-test/cassettes`. Spirit archive: `maos-bench/src/spirit_replay/{archive,collector,...}` and its test consumers. **Kernel: no** for serialization/replay alone; any additional TL Applied propagation is S4’s kernel issue. Journey cassette schema changes; Spirit archive schema/receipt policy is a separate decision; no WIT change identified. Requires S4 and profile/resolver; continuation details must coordinate with S8, which is explicitly later (`design:485-497,654-656`).

**Acceptance exits:**

1. Given a newly recorded journey cassette, when replayed, then Applied, incomplete stop and usage round-trip and strict changed-plan replay fails: `cargo test -p maos-bin --lib cassette_v2_round_trip_and_plan_drift`.
2. Given migrated seed and live v1 entries, when replayed, then each retains the correct unrecorded reason and only those entries skip plan comparison: `cargo test -p maos-bin --lib cassette_v2_unrecorded_history`.
3. Given migrated distill and halt cassettes, when evaluated without network, then their readers consume all expected entries and preserve evidence checks: `cargo test -p maos-bin --test eval_distill_18_3 && cargo test -p maos-bench --lib halt_eval`.
4. Given an old Spirit archive and a changed request, when replayed, then no wire plan is invented and exact archive validation still rejects drift: `cargo test -p maos-bench --lib spirit_replay::archive::archive_tests`.
5. Given frozen packets and Spirit replay, when the relevant tests run, then custody and no-legacy-fallback remain intact: `cargo test -p maos-bin --test residual_closure_29 frozen_packet_hygiene_29_2 && cargo test -p maos-bin --test eval_spirit_replay_28_4`.

**Rulings/risks.** Decide whether historical strict Spirit archives remain readable as unrecorded or get a separately versioned migration; changing their bytes invalidates externally trusted SHA receipts (`crates/maos-bench/src/spirit_replay/archive.rs:1-8,398-406`). Do not relabel old live captures as newly authenticated plans. S8 has not introduced continuation bytes yet: implement only a truthful schema/contract appropriate to its eventual ordering, rather than fabricate continuations now.

**Disposition: re-cut** into journey cassette migration and separately governed Spirit archive evolution; preserve packet custody rather than merge unrelated formats.

## S7 — Anthropic version flip

**Design.** Independently reviewed switch to `anthropic-version: 2026-10-21`, after request cleanup and reviewed goldens; the design notes that sampling is removed on all Anthropic profiles for this version and that allowed 4.x pins lose temperature lowering (`_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md:245-248,655,667-668,675`).

**Current state.** Header remains `2023-06-01`; request generation still relies on old exact-ID sampling/off-switch rules (`crates/maos-providers/src/anthropic.rs:76-93,136-188`). Existing correction and receipt tests give fake-transport seams (`crates/maos-providers/tests/anthropic_5_5_live_leg_correction.rs:16,96,127,157`; `crates/maos-providers/tests/recorded_completion_28_4.rs:1-5`).

**Impact and ordering.** **S [inference]**, assuming S3/S4 cleanup and goldens exist: provider header/version profile and reviewed request goldens, plus any judge provenance expectations whose actual sampling changes. **Kernel: no** for the header/request-only flip; no intended WIT or persisted schema change, although recorded Applied values and evaluation outcomes can change. Requires S3b/S4 request cleanup and goldens; separately reviewed under ruled Q2.

**Acceptance exits:**

1. Given a fake Anthropic transport, when an allowed model is called, then the captured version header is `2026-10-21`: `cargo test -p maos-providers --test anthropic_5_5_live_leg_correction anthropic_version_2026_10_21`.
2. Given representative 4.x and 5.x profiles, when requests are built, then reviewed goldens omit forbidden sampling and retain the resolved thinking/cap: `cargo test -p maos-providers --test anthropic_5_5_live_leg_correction anthropic_2026_goldens`.
3. Given recorded completion mode, when the new-version fake response is parsed, then model and receipt validation still hold: `cargo test -p maos-providers --test recorded_completion_28_4`.

**Rulings/risks.** Q2 already authorizes separate review; updated vendor documentation and exact golden diffs still need review. Sampling changes can affect quality/evaluation comparability; no live re-record or spend is part of these hermetic exits.

**Disposition: keep separate as designed.**

## Cross-slice interactions

- S4’s truthful response-level Applied is the prerequisite for S6; S5’s Responses incomplete handling reuses S4 accounting and caller failure behavior. S7 changes actual sampling, so Applied and reviewed goldens must reflect the new version.
- The current judge report’s boolean is derived from model capability, not the call; both S4 and S7 must stop presenting that inference as observation (`crates/maos-bench/src/distill_eval.rs:525-529`; `xtask/src/eval_report.rs:2551-2566`).
- Journey v2, externally hash-bound Spirit archives, and frozen evaluation packets are three distinct artifacts. Their migrations have different trust and compatibility implications; a single bulk JSON rewrite would destroy evidence provenance.
## Cluster C — S8 and grouping

## S8 — continuations

**Recommendation: re-cut S8 into an end-to-end tracer and subsequent vendor extensions, but keep it explicitly deferred until an approved MAOS-native multi-turn/tool consumer exists.** The trigger is not merely a second operator or A2A task, an MCP call, or a Worker CLI session: it is an approved consumer that passes an assistant/tool history through the MAOS inference port. The first S8 story should deliver one real, hermetically tested tool turn through that consumer and one provider, including safe replay and binding; follow-on stories extend the same contract to the remaining vendor continuation kinds. Do not file a standalone “continuation types” layer with no consumer. [INFERENCE]

### Design and current state

- The design makes S8 the **last, L-sized slice** and the first multi-turn/tool story. It retains Anthropic thinking and redacted-thinking blocks, OpenAI output items, Gemini generateContent parts with signatures, and Kimi’s full assistant message; artifacts stay memory-only, with a conversation-prefix digest and account scope. A mismatch drops the artifact and records the drop (`_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md:468-483,641-657`).
- **The premise still exists.** `InferencePort::complete` accepts one prompt string, and its response has text, stop reason, usage and attribution—no messages, tools, continuation or `Applied` (`crates/maos-domain/src/ports/inference.rs:17-45,67-99`). Anthropic builds one user message and extracts only text; OpenAI, Gemini and Ollama also build one user message (`crates/maos-providers/src/anthropic.rs:174-219`, `crates/maos-providers/src/openai.rs:162-189`, `crates/maos-providers/src/gemini.rs:139-147`, `crates/maos-providers/src/ollama.rs:128-153`).
- **Drift does not itself close the gap.** Story 23.9’s Butler test fetches MCP data, constructs a proposal prompt and sends that prompt to a fake Ollama model; this is MCP execution around a completion, not evidence of provider tool-call continuation (`crates/maos-journey-test/tests/butler_mcp_execution_23_9.rs:91-113`). Codex Worker CLI runs an external `codex exec --json` process with a task argument; its event stream and proxy boundary are distinct from the MAOS inference contract (`crates/maos-bin/src/worker_cli.rs:658-691,721-728`). The Epic 26 fixture makes no provider call (`_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter.md:36-39`).
- Operator and peer asks can invoke the same session turn machinery, but the directed task passes a text goal, not a provider continuation. Peer turns have separate authorship/consent lineage and no operator assertion; this distinction must not be erased by any future session binding (`crates/maos-bin/src/installed_spirits.rs:267-290,385-429,454-503`). **[INFERENCE]** Session/task continuity is therefore not proof of provider conversation continuity.
- Replay is now also constrained by newer workflow behavior: exact workflow replay requires a nonzero prompt hash and positive length; current replay compares prompt hash/length, and recording writes cassette v1 without continuation or plan (`crates/maos-bin/src/cassette_replay.rs:66-95,160-193,291-317,344-351`). S6 must preserve those workflow constraints while adding plan-aware replay; S8 must not make replay handles transmissible to a live provider.

### Scope, size and boundaries

- **[INFERENCE] L (>500 production lines) for the whole original S8:** contract and consumer changes in `crates/maos-domain/src/ports/inference.rs`, provider builders/parsers and profile facts in `crates/maos-providers`, replay/recording in `crates/maos-bin/src/cassette_replay.rs`, and the chosen real consumer. Measured source files are already substantial: Anthropic 624 lines, OpenAI 454, Gemini 235, Ollama 374, cassette replay 593; these are file lengths, **not estimates of changed lines**. The design independently sizes S8 L (`…/reasoning-model-adapter-design-2026-11-13.md:641-656`).
- **Kernel-core: flag as potentially touched, not yet proven necessary.** Its adapter currently passes the request by reference to a provider and returns the response (`crates/maos-kernel-core/src/inference/mod.rs:277-278,324-336`), so passive propagation may be possible without growth. New error mapping or logging semantics could require changes (`:359-389`). The epic records only 81 lines of headroom and says avoid assuming kernel growth (`…/epic-27-reasoning-model-adapter.md:36-40`). Require a zero-growth design or an explicit ruling before kernel edits.
- **Schema:** S6 cassette v2 and S8 continuation metadata/plan-digest semantics are affected (`…/reasoning-model-adapter-design-2026-11-13.md:485-497`). **ABI/WIT:** domain Rust contract definitely changes; whether a particular consumer needs a guest-visible WIT change is unverified and depends on the chosen consumer. If it does, the ABI baseline and stability-matrix gates apply (`docs/adr/ADR-052-frozen-kernel-conformance-suite-infrastructure.md:18-28`, `xtask/src/stability_matrix.rs:3-10`). No new dependency or feature is authorized.
- **Ordering:** S8 follows S4’s `Applied`/intent contract and S6’s cassette v2; S6 follows S4. S8 also needs S3a profile facts and whichever provider implementation the tracer uses; OpenAI Responses specifically needs S5. The design places S8 last (`…/reasoning-model-adapter-design-2026-11-13.md:205,468-497,641-657`; epic `:26-27`).

### Acceptance criteria for the re-cut

The following are **proposed new hermetic integration targets**, not existing files; each command is an exact target to create. No live provider or spend is needed.

1. **Given** a fixture tool turn with thinking and redacted-thinking blocks, **when** the selected provider completes the next turn, **then** the exact ordered artifacts and tool history reach the fake transport and the consumer receives the final answer.  
   `cargo test -p maos-providers --test continuation_s8 tool_turn_round_trip`

2. **Given** a continuation and a changed system prompt, tools, earlier history, provider/model, or account scope, **when** continuation is attempted, **then** the incompatible artifact is not transmitted and `Applied` explicitly records the dropped state; a tool turn requiring that state must not falsely report success.  
   `cargo test -p maos-providers --test continuation_s8 binding_mismatch_is_recorded`

3. **Given** vendor fixtures, **when** continuations are captured and reused, **then** Anthropic block order, OpenAI items, Gemini generateContent part signatures, and Kimi full assistant messages retain their required representation; Kimi reasoning is not answer text. The first tracer covers its selected provider; this criterion closes the vendor-extension stories.  
   `cargo test -p maos-providers --test continuation_s8 vendor_artifacts`

4. **Given** a cassette recorded with a continuation, **when** it is replayed, **then** only kind/digest/length are persisted, plan drift is detected, and a synthetic handle is refused before live transport.  
   `cargo test -p maos-bin --test continuation_replay_s8`

5. **Given** a human or peer task using the selected consumer, **when** another principal or task attempts to reuse its continuation, **then** state is not crossed and the result is explicit, without logging artifact bytes.  
   `cargo test -p maos-bin --test continuation_isolation_s8`

### Rulings and risks

- **Product choice:** identify the first real consumer, provider and tool operation; decide whether a binding mismatch should fail the turn or permit a fresh turn. Recording a drop alone is insufficient where the vendor requires the artifact for that tool turn. [INFERENCE]
- **Security/identity choice:** the existing credential fingerprint is a 64-bit rate-bucket fingerprint, not a proven vendor account identity (`crates/maos-providers/src/provider.rs:55-63`). Establish acceptable account isolation, key rotation behavior, and human/peer/session ownership before relying on it.
- The design says memory-only/no logging, but the kernel logs `req.prompt` (`crates/maos-kernel-core/src/inference/mod.rs:375-388`): ensure the new representation cannot place sensitive continuation bytes in that field. [INFERENCE]
- Prefix-check behavior differs even within a family, so continuation facts require per-version review rather than assuming S3a’s single-turn inheritance is sufficient (`…/reasoning-model-adapter-design-2026-11-13.md:414`).
- S4 must add an explicit continuation-drop degradation to `Applied`; the illustrative S4 structure lists general degradations but does not define the complete S8 mismatch policy (`…/reasoning-model-adapter-design-2026-11-13.md:189-197,468-483`).

## Proposed grouping of S3a–S9

The current epic says these slices require post-GA retrospective refinement and approval before filing, and explicitly keeps S3b/S3c/S9 after S3a and S6 after S4 (`…/epic-27-reasoning-model-adapter.md:24-27,40-42,50-54`). The design’s slice table is ordered, says S7 is separate, and puts S8 last (`…/reasoning-model-adapter-design-2026-11-13.md:641-657,674-680`). The following is a **proposed three-epic cut**, not a claim of approval:

1. **Profile-governed model selection and behavior:** S3a → S3b and S3c; S9 after S3a. Bundle profiles/defaults with a real selection/refusal and sampling outcome, with steward work supporting that outcome. **Tracer first:** S3a → S3c, proving an admitted manifest pin resolves to a profile and an unknown ID is refused before transport; it exercises the highest-risk identity/configuration boundary. The outstanding requested-versus-returned attribution ownership must be ruled; the epic proposes S3c but does not claim the fix landed (`…/epic-27-reasoning-model-adapter.md:50-54`).
2. **Observable reasoning and replay:** S4 → S6; S5 after S4 for the Responses incomplete/usage contract; S7 as its **own reviewed story**, after request cleanup and goldens. `after`: epic 1’s S3a/S3b; S6 after S4; S7 after the cleanup/golden story. This yields an observable, replayable provider call rather than separate horizontal contract and cassette epics.
3. **Safe multi-turn and tools:** S8 tracer → vendor extensions, deferred until the consumer trigger above. `after`: S4, S6, the selected provider’s S5 where applicable, and completion of the preceding reviewed slices. Preserve S8 as the final slice family; do not infer that existing CLI or task sessions satisfy the trigger.

**Cross-slice interaction:** S4’s `Applied` must be extensible enough to report S8 drops; S6 must reserve digest-only, synthetic-safe replay semantics without inventing historical settings; S3a profiles must later acquire reviewed continuation-specific facts; S5’s Responses implementation must preserve items needed by S8 rather than reducing them irreversibly to text. These are sequencing constraints, not evidence that those unfiled slices already exist.