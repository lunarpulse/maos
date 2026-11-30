# Epic 27 — Reasoning-Model Adapter

**Status:** `in-progress` — filed 2026-11-14 for two implemented slices; reconciled by SCP 2026-11-17. Design: `_bmad-output/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md` (rev 7; slices S1–S9 in §7; operator rulings Q1–Q7 in §9). `sprint-status.yaml` is authoritative.

**Wave:** none yet; S1 and S2 are filed as stories `27-1` and `27-2`; S3a–S9 are **not filed** (operator: they become Epic 27 stories after `v1.0.0` GA; each is created later by `bmad-create-story` under the project's creation contract, and gets its key then). · **Makes true:** The model a manifest pins is the model the wire serves, and what a provider reports as spend is recorded as spend; later slices make model-specific reasoning behaviour data (family-first profile file) behind a pure resolver.

**Closes:** operator ruling Q6 (manifest pin authoritative: pin > provider default; design §3.3 gaps G9, G12) → `27-1`; NFR-Cost-1 (design §3.3 gaps G4, G5, §5.5) → `27-2`. `27-2` is a `v1.0.0` GA precondition (`sprint-change-proposal-2026-11-13.md` §4; the GA set of ten stories includes S2).

**Hermetic exit command (CI, no secrets; red until green):**

```
cargo test -p maos-bin --test manifest_model_pin_s1   # 1 — a manifest model pin reaches the wire and the transparency log on every admission and staging path (27-1)
cargo test -p maos-providers --test usage_s2          # 2 — Anthropic usage fails closed, Gemini counts thoughts, Ollama absent counters are 0 and present-invalid is refused (27-2)
```

**Exit-block provenance (measured at the worktree `b990bdc1` plus the uncommitted S1/S2 files):**
- Lines 1 and 2 — both test targets exist (`crates/maos-bin/tests/manifest_model_pin_s1.rs`, `crates/maos-providers/tests/usage_s2.rs`); no token is owed. Hosted proof of both is **mapped** (2026-11-18, GLM, from the hosted run's JUnit artifact): run 43571926114, `workspace-test-suite` job 132377962257, on `650efcff89c378c5007f10ede2614bac06d306b9` (`b990bdc1` is an ancestor); `manifest_model_pin_s1` 7/7 and `usage_s2` 16/16, zero skipped, zero red. Those are workspace-target results inside the hosted workspace suite — not literal standalone invocations of the two commands above, and not a final GA candidate. The lines are the exit for the two filed stories only. Each later story (S3a–S9) adds its own line to this block when it is created.
- Shape: one `cargo test` line each with a trailing `#` comment; no secret, key, human, wall-clock or network (the tests use loopback or fake transports).

**Kernel-Δ:** `27-1` −1 line in `kernel-core` `inference/mod.rs` (kernel pin 26062 → 26061); `27-2` 0. Later slices forecast 0 (design §5.8; the `maos-providers` kloc raise needs a measured figure and an open story key).

**Confidence rules.** Rules 1–11 are those printed in `epic-21-multi-host-on-live-substrate-w6.md` under **Confidence rules** and **Confidence rule 11**; they bind here and are not repeated.

---

## Stories

| Key | Story | Closes · state |
|---|---|---|
| `27-1-manifest-model-pin-to-wire` | Manifest model pin reaches the wire on every admission and staging path (design S1) | Q6; G9, G12 · `done`. S-7a closure landed in [#66](https://github.com/lunarpulse/maos/pull/66) (`4c167d7f`); accepted review scope and recorded LOW gap are in the 21-4 checklist and tracker. |
| `27-2-provider-usage-fixes` | Provider usage fixes (design S2) | NFR-Cost-1; G4, G5 · `done` under the 2026-11-21 local-evidence ruling: independent static review and standalone `usage_s2` 16/16 on `008a3856`. Hosted target mapping remains older evidence, not final GA-candidate proof. |

Story files: `_bmad-output/implementation-artifacts/27-1-manifest-model-pin-to-wire.md` and `27-2-provider-usage-fixes.md` (retroactive records). Evidence (READMEs and GPT review rounds): local archive, not in git (ruling B7a) — `/home/lunarpulse/maos-evidence-archive/2026-11-14/s1-manifest-model-pin-evidence/` and `s2-usage-fixes-evidence/`.

### 27-1-manifest-model-pin-to-wire — Manifest model pin reaches the wire

*Closes · Δ:* operator ruling Q6 · design slice S1 · kernel-Δ −1 line.

- Carries the admitted `(provider, model)` from the manifest through admission and the binding into `options.model_id`; the manifest pin overrides the code defaults and the profile file; provider-only declarations stay provider-only; the judge keeps its separately admitted pin; the `InferenceCall` transparency-log intent records the served model.
- Implemented. Review: two GPT rounds, ship. Hosted proof: **mapped** (2026-11-18, GLM — run 43571926114, `workspace-test-suite` job 132377962257, on `650efcff89c378c5007f10ede2614bac06d306b9`, `b990bdc1` an ancestor; JUnit `workspace-test-suite-junit`: `manifest_model_pin_s1` 7/7, zero skipped/red; workspace-target results, not a literal standalone invocation, not a GA candidate). Test-Infrastructure coverage inventory and independent reviewer-side focused execution still pending.

### 27-2-provider-usage-fixes — Provider usage fixes

*Closes · Δ:* NFR-Cost-1 · design slice S2 · kernel-Δ 0 · **`v1.0.0` GA precondition** (SCP 2026-11-13).

- Anthropic usage fails closed (no more 0-token record, no `as u32` truncation); Gemini `output_tokens` = `candidatesTokenCount` + `thoughtsTokenCount` with `checked_add`; Ollama absent `omitempty` counters are 0 and present-invalid values are refused; OpenAI unchanged.
- The `reasoning_tokens` breakdown is deferred to design slice S4, because `TokenUsage` is a public `maos-domain` type.
- Implemented. Review: GPT, ship. Hosted proof: **mapped** (2026-11-18, GLM — run 43571926114, `workspace-test-suite` job 132377962257, on `650efcff89c378c5007f10ede2614bac06d306b9`, `b990bdc1` an ancestor; JUnit `workspace-test-suite-junit`: `usage_s2` 16/16, zero skipped/red; workspace-target results, not a literal standalone invocation, not a final GA candidate). Test-Infrastructure coverage inventory and independent reviewer-side focused execution still pending.

## Unfiled scope (design §7; no keys until each is created after GA)

| Slice | Scope (design §7) |
|---|---|
| S3a | Family-first profile file; `default_model` moves from `main.rs` into `[providers.<p>]`; currency gate switched to `default_model` |
| S3b | Resolver for sampling and the Anthropic off switch (replaces `NO_SAMPLING`/`thinking_off`/`accepts_sampling`) |
| S3c | Fail closed for ids with no grammar match and no exact entry (Q1) |
| S4 | Intent/`Applied` contract, caller migration, empty-text `Incomplete` handling; the `reasoning_tokens` breakdown deferred from `27-2` |
| S5 | OpenAI Responses (`store:false`) and a Kimi profile |
| S6 | Cassette v2 (after S4) |
| S7 | Anthropic `2026-10-21` flip (Q2) |
| S8 | Continuations (first multi-turn/tool story) |
| S9 | Model-profile steward (outside the runtime; after S3a) |

**Left out:** runtime model discovery (design option C); a runtime `WireDialect` trait framework (option B′); streaming.

## Dependencies

- `27-1` and `27-2` have no dependency on Epics 22–26. S3a–S9 start after `v1.0.0` (SCP 2026-11-13 §4); S3b–S3c follow S3a, S6 follows S4, S9 follows S3a (design §7).
- `26-3` takes its spend figure from `27-2`, which lands before GA (`epic-26-worker-fleet-w11.md` Dependencies).

## Course-correction reconciliation — 2026-11-18

Both implementations are on merged main. The historical cross-family review rounds and resolved findings stand; the Blind/Edge/Acceptance net was **not run**. Evidence mapping is complete for both stories (2026-11-18, GLM, from the hosted run's JUnit artifact; nothing rerun locally): run **43571926114**, `workspace-test-suite` job **132377962257**, on commit `650efcff89c378c5007f10ede2614bac06d306b9` (`b990bdc1` is an ancestor); JUnit artifact `workspace-test-suite-junit` records `manifest_model_pin_s1` **7/7** and `usage_s2` **16/16**, zero skipped, zero red — the exit targets themselves are green in the per-target JUnit record, not merely the aggregate. Those are workspace-target results inside the hosted workspace suite, not literal standalone invocations of the exit commands above and not a final GA candidate. Still open per story: inventory Test-Infrastructure coverage and independent reviewer-side focused execution; fill only missing evidence or review work before closure; no aggregate-only `done` flip; both stories stay `review`. `27-2` is the GA-required S2; S3a–S9 remain unfiled until after GA. See [SCP 2026-11-17](../sprint-change-proposal-2026-11-17.md#p4--epic-27-state-and-evidence-boundary).

The 2026-11-18 `review` entries above are historical. The Stories table and tracker reflect the later S1 and S2 closures. There are no new hosted receipts here, and S3a–S9 remain unfiled.
