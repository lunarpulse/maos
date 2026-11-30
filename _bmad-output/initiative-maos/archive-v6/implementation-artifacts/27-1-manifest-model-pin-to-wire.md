---
story_key: 27-1-manifest-model-pin-to-wire
status: review
updated: 2026-11-21
dev_model_used: anthropic/claude-sonnet-5-5
baseline_commit: b990bdc1
kernel_grant: "kernel-core `inference/mod.rs` -1 line; kernel pin 26062 -> 26061, `set_hash` 97af61f5e61077fc1be810f9bb0786115dbccb29cb4e571e3ecc6e4abc847a74; `scripts/repin.py --apply` run against this key (27-1)."
review: "Non-author cross-family review (§A6 sense: author and reviewer are different model families): openai-codex/gpt-6.1-sol, two rounds (round 1 one P2, round 2 closed, verdict ship). The three-layer Blind Hunter / Edge Case Hunter / Acceptance Auditor net was NOT run."
---

# 27-1 — Manifest model pin reaches the wire

Status: review

> Retroactive record. The work was implemented and reviewed before this file existed; the story key was filed afterwards (2026-11-14) so the change has a tracker key. Facts below are copied from the implementer's and reviewer's evidence, which lives in a **local archive, not in git** (ruling B7a): `/home/lunarpulse/maos-evidence-archive/2026-11-14/s1-manifest-model-pin-evidence/` (`README.md`, `gpt-review.md`, `gpt-review-2.md`).

**Design source:** `_bmad-output/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md` §7 slice S1, operator ruling Q6 (§9). Epic: `_bmad-output/planning-artifacts/epics/epic-27-reasoning-model-adapter.md`.

> Operator, verbatim (2026-11-13): "q6 manifest pin overrides the code base or profile file."

## Story

As **the operator who pins a model in a Spirit manifest**,
I want **the admitted `(provider, model)` pin to be the model the wire serves, on every path that admits or stages a manifest**,
so that **the model I declared is the model that is called and billed, and a retired pin is refused before it can fail every live call.**

## Acceptance Criteria

1. The manifest pin is carried through admission and the binding into `options.model_id`, with precedence **pin > provider default**; a provider-only declaration stays provider-only (the driver default serves).
2. Several admitted models per provider are served (the Haiku default and the separately admitted Sonnet judge pin coexist); an unadmitted model gets no transport call.
3. The `InferenceCall` transparency-log intent records the served model, not the literal `default`.
4. A manifest pin that is retired or not in the currency allowlist is refused `model_not_admitted` on **every** admission and staging path (round-1 review finding P2-1), not only `load_admit_start`.
5. Gemini keeps its configured-model equality restriction.
6. Kernel-core changes only the served-model attribution (−1 line), with the authorized re-pin.

## Result (facts from the evidence)

- Researcher is now served `claude-sonnet-5-5` as pinned (before: the Anthropic driver default, Haiku); Butler and Orchestrator are served `claude-haiku-5-5`; a provider-only Orchestrator is served the driver default.
- One validation (`admission::check_pins` = `check_provider_pins` + `check_declared_pins`) runs before admission or successor commit on every path: `load_admit_start` (standalone, topology, door load, installed Spirits, cold-swap admission and restoration), shell Hello and one-shot Hello, control-Spirit admission, and the hot-swap successor factory on the door-staged snapshot.
- Pins are provider-scoped, not per-Spirit model isolation (reviewer conclusion; candidate D-row for design slice S4).
- Implementation is on merged main. Story-specific hosted evidence mapping is complete (2026-11-18, GLM: run 43571926114, `workspace-test-suite` job 132377962257, on `650efcff89c378c5007f10ede2614bac06d306b9`; JUnit `workspace-test-suite-junit`: `manifest_model_pin_s1` 7/7, zero skipped/red — workspace-target results, not a literal standalone cargo invocation). Review-contract closure remains pending under SCP 2026-11-17.

## Tasks / Subtasks

- [x] Carry the pin from manifest to `options.model_id` (`maos-manifest`, `admission`, `researcher_root`, `orchestrator_root`, `shell_host` `BoundInference`, Butler seam).
- [x] Provider drivers serve any admitted model of their provider; `AdmittedModels` gate.
- [x] Real-binary and loopback tests (below).
- [x] Review round 1 P2 fixed (shared pin check on every path).
- [x] Kernel baseline re-pin against this key.
- [x] Map retained hosted evidence to the `manifest_model_pin_s1` exit (2026-11-18, GLM: run 43571926114, `workspace-test-suite` job 132377962257, on `650efcff89c378c5007f10ede2614bac06d306b9` with `b990bdc1` an ancestor; JUnit `workspace-test-suite-junit`: 7/7, zero skipped/red; workspace-target results — not a literal standalone cargo invocation, not a GA-candidate attestation); no missing hosted proof found to supplement — open review work (Test-Infrastructure inventory, focused execution) stays open.

## Review Findings

Reviewer: `openai-codex/gpt-6.1-sol` (read-only; no builds or paid calls). Implementer `anthropic/claude-sonnet-5-5` (agent `coder`, effort high) — a different model family.

| # | ID | Finding | Status | Resolution |
|---|---|---|---|---|
| 1 | R1-P2 | Round 1, P2 (confidence 0.97): the new pin check ran only in `load_admit_start`; Hello's shell/one-shot paths call `SecurityManagerAdapter::admit_spirit` directly and hot-swap successors pass `gate_staged` and the successor factory without it, so a successor pinning retired `claude-3-haiku-20240307` could replace a working Researcher and then fail every live call; explicit replay accepted the same pin. | closed | Fixed by one shared check on every path: `crates/maos-bin/src/admission.rs` (`check_pins`, `check_gated_pins`), `crates/maos-bin/src/main.rs` (shell/one-shot Hello, control Spirit, staged-successor factory), `crates/maos-bin/src/shell_host.rs`. Real-binary tests in `crates/maos-bin/tests/one_daemon_one_door_16_1.rs` (hot swap refused with the predecessor still serving; cold swap reverted; replay run and load) and `crates/maos-bin/tests/one_shot_hello.rs` (one-shot Hello). Round 2 verdict: P2 closed, no new findings. |

Counts after round 2: P0 0 · P1 0 · P2 0 · P3 0. Round 1 verdict: no-ship pending the admission-path fix. **Round 2 verdict: ship.** Round 2 noted two acknowledged, non-blocking items: the shell-Hello call has function-level but no real-binary regression test (the shell admits the compile-time embedded manifest), and cold swap refuses after the predecessor unload (documented design). The kernel re-pin and ceiling authorizations remain separate landing prerequisites.

**2026-11-20 scoped static review:** `AdapterS1Review` ran as `openai-codex/gpt-6.2-sol`, separate from the Sonnet 5.5 implementation and the archived GPT 6.1 review. Edge found one P2 (confidence 0.99): Butler selected its provider from the first declaration but missed a pin later in the same provider's declarations. The reviewed version was incorrect in that scope; Blind found no additional actionable issue. `AdapterPinCorrection` kept provider selection unchanged and resolves the selected provider's model through `pin_for`. The regression test asserts both the wire model and the Transparency Log model for a provider-only entry followed by a Sonnet pin. No post-fix independent verdict is recorded.

## Dev Agent Record

### Agent Model Used

Model: anthropic/claude-sonnet-5-5 (agent `coder`, effort high). Reviewer: openai-codex/gpt-6.1-sol (different family).

### Completion Notes List

- Pin precedence, multi-pin admission and served-model attribution implemented as in the design's S1 slice; the judge keeps its separately admitted Sonnet pin.
- New tests: `crates/maos-bin/tests/manifest_model_pin_s1.rs` (6; real bindings, kernel dispatch, real Anthropic driver over the real IO adapter against a loopback server that records request bodies), `crates/maos-providers/tests/admitted_models_s1.rs` (6), a `maos-manifest` unit test for the provider-pin split, and the round-1 real-binary tests named above. Proven red: replacing `.with_model(model)` in `researcher_root::bind` with `.with_model(None…)` failed the Researcher test; restored.
- Orchestrator verification: see the evidence archive README §4–§5 (gates, kloc deltas). `xtask check-kernel-baseline` failed as expected until the −1 re-pin (26062 → 26061), applied against this key.
- Open risks recorded in the archive README §6: Researcher cost rises (Haiku 5.5 → Sonnet 5.5, design §8); allowlisted is not wire-compatible (design slice S3 owns profiles); third-party manifests with a retired pin are now refused; several pins for one provider: first declared wins.
- Implementation is on merged main; hosted proof mapping completed 2026-11-18 (GLM: run 43571926114, `workspace-test-suite` job 132377962257, `manifest_model_pin_s1` 7/7, zero skipped/red — workspace-target results). Review closure, Test-Infrastructure coverage inventory and reviewer-side focused execution remain open.
- **2026-11-20 focused local execution (orchestrator):** `manifest_model_pin_s1` **8/8** after the Butler correction. The historical hosted **7/7** predates the new regression; the static review reconciled the earlier archive's six with the hosted seven by identifying the added shared shell/minimal-staged validator. The archive's three restored plants cover Researcher binding, the staged successor guard and one-shot Hello; shell Hello refusal is helper-level only. No fresh plant or hosted run on the corrected tree is recorded. Acceptance and Test-Infrastructure dispositions, independent focused execution, the complete review artifact and closing checks remain open.

### File List

- crates/maos-bin/src/admission.rs (modified)
- crates/maos-bin/src/main.rs (modified)
- crates/maos-bin/src/orchestrator_root.rs (modified)
- crates/maos-bin/src/researcher_root.rs (modified)
- crates/maos-bin/src/shell_host.rs (modified)
- crates/maos-manifest/src/manifest.rs (modified)
- crates/maos-manifest/src/lib.rs (modified)
- crates/maos-providers/src/admitted.rs (modified)
- crates/maos-kernel-core/src/inference/mod.rs (modified; −1 line)
- xtask/kernel-core-baseline.toml (modified; re-pin)
- crates/maos-bin/tests/manifest_model_pin_s1.rs (new)
- crates/maos-providers/tests/admitted_models_s1.rs (new)
- crates/maos-bin/tests/one_daemon_one_door_16_1.rs (modified)
- crates/maos-bin/tests/one_shot_hello.rs (modified)
- _bmad-output/implementation-artifacts/27-1-manifest-model-pin-to-wire.md (new; this file)

The change landed in the same working tree as other slices (commit `b990bdc1` is a combined batch); the list is the S1-attributable files per the evidence README.

### Change Log

- 2026-11-13 — implemented and reviewed (GPT round 1: one P2; round 2: closed, ship).
- 2026-11-14 — story key filed in Epic 27; status `review`; hosted proof pending.
- 2026-11-18 — hosted evidence mapped (GLM): run 43571926114, `workspace-test-suite` job 132377962257, on `650efcff89c378c5007f10ede2614bac06d306b9` (`b990bdc1` an ancestor); JUnit `workspace-test-suite-junit`: `manifest_model_pin_s1` 7/7, zero skipped/red — workspace-target results, not a literal standalone cargo invocation, not a GA-candidate attestation. Mapping complete; status stays `review`.
- 2026-11-21 — independent static AC review and focused local execution recorded; registered-provider refusal fixed; status stays `review` pending the unregistered-provider pin ruling.
- 2026-11-25 — operator confirmed S-7a A with fallback B and S-7b B as recommended; the story stays `review` pending the pin disposition and two post-fix reviews.

## Course-correction reconciliation — 2026-11-18

The 2026-11-14 hosted-pending entry is historical. The two cross-family review rounds and their dispositions stand. The Blind/Edge/Acceptance net was **not run**. Inventory Test-Infrastructure coverage and independent reviewer-side focused execution; route missing coverage and execution to the independent reviewer. Map retained run/job/SHA and actual target invocation to `manifest_model_pin_s1`; a green aggregate alone does not prove the target ran. Record required closing checks before `done`. The story remains `review` under [SCP 2026-11-17](../planning-artifacts/sprint-change-proposal-2026-11-17.md#p4--epic-27-state-and-evidence-boundary).

Evidence mapping complete — 2026-11-18 (GLM, read from the hosted run's JUnit artifact; nothing rerun locally): run **43571926114**, `workspace-test-suite` job **132377962257**, on commit `650efcff89c378c5007f10ede2614bac06d306b9` (`b990bdc1` is an ancestor). JUnit artifact `workspace-test-suite-junit` records the `manifest_model_pin_s1` target **7/7 — zero skipped, zero red**: the exit target itself is green in the per-target JUnit record, not merely the aggregate. Clarification: these are workspace-target results, **not** a literal standalone `cargo test -p maos-bin --test manifest_model_pin_s1` invocation and **not** a final GA candidate. Count note: the 2026-11-14 archive record listed 6 tests in this target; the hosted artifact records 7 (delta not reconciled in this mapping). Still open before `done`: Test-Infrastructure coverage inventory, independent reviewer-side focused execution, the not-run Blind/Edge/Acceptance net, and the required closing checks. Status stays `review`.

## 2026-11-21 independent review and closure

The independent GLM-5.3-flash light-reviewer (not the Sonnet authoring family) was read-only. The review was static: it mapped each AC to the code location, the test and a would-fail-if-removed verdict. The orchestrator, not the reviewer, then ran the focused suites locally using a clean target directory; each command exited 0:

- `cargo test -p maos-bin --test manifest_model_pin_s1` — 8/8.
- `cargo test -p maos-bin --test one_shot_hello one_shot_hello_refuses_a_retired_model_pin_under_explicit_replay -- --exact` — 1/1.
- `cargo test -p maos-providers --test admitted_models_s1` — 6/6.

**AC verdicts:** AC2, AC3 and AC5 proven. AC1 weak: the wire behavior is proven, but the Hello test constructs `BoundInference` itself. AC6 weak on historical scope and authorization.

**AC4 — fixed 2026-11-21 (registered providers):** `check_provider_pins` in `crates/maos-bin/src/admission.rs` returned `provider_unavailable` instead of `model_not_admitted` for a registered provider with a retired or unlisted explicit model pin. The one-line fix returns `AdmissionRefusal::ModelNotAdmitted`; two assertions in `crates/maos-bin/tests/manifest_model_pin_s1.rs` were updated: the loop over `claude-3-haiku-20240307`, `claude-sonnet-9` and `gpt-4o-mini`, and the staged-successor `[providers]` assertion.

**AC4 — open operator ruling:** As disclosed in the evidence archive, `check_declared_pins` in `admission.rs` filters with `.filter(|p| p.registered)`, leaving a known-but-unregistered provider's pin unvalidated. **A:** validate known providers regardless of registration. **B:** accept and document the limit as an AC4 carve-out. Neither option has been ruled. Under the 2026-11-21 local-evidence ruling, the story stays `review` pending this decision.

**AC4 — LOW, open test gap:** No negative control exercises the shell-entry call site (`main.rs` around line 4593), which gates a compile-time `include_str!` manifest. A test needs a production override seam or a second fixture build.

## 2026-11-25 operator rulings (“as recommended”)

- **S-7a — CONFIRMED A, fallback B.** Validate pins for known providers regardless of registration. If A requires a model list for unregistered providers, take B instead: document that a manifest model pin naming a known-but-unregistered provider is not validated at admission, with this story as owner. No separate backlog key is needed for the ruled fallback.
- **S-7b — CONFIRMED B.** Accept the four existing reviews as the closing review record; a new three-layer review is not required. The 2026-11-21 GLM review does not count as independent, notwithstanding the historical wording above. The shell-entry negative control at `main.rs` around line 4593 remains a documented LOW gap: the helper control does not exercise that call site.
- Status remains `review`: record the S-7a outcome and obtain two post-fix GPT-family reviews from a different family than the implementer before marking it done.
