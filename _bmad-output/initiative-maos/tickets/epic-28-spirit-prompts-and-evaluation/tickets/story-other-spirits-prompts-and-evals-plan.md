---
title: "Other Spirit prompts and evaluations"
type: feature
ticket: 4
created: '2026-11-30'
status: draft
baseline_revision: '040b47ef5f84838d26462caa431e83a2d2f88835'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: ['{project-root}/_bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-4-other-spirits-prompts-and-evals.md']
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

Give the operator separate evidence for four model decisions, not one fleet score. Butler closure permits refinement. The original 28.4 acceptance condition still stands: approve per-Spirit criteria and enter the approved exits in E28 **before activation**. This draft does neither.

## Boundaries & Constraints

One existing story, not GA. Preserve D-28-4-01…05: Orchestrator first, Hello second. Observer, Architect and Reviewer have no model call; keep them out. Worker wraps a CLI (quality in E26); Digest is inventory only. No new model calls for controls. Local 28.1 corrections and 28.3 work are branch-only; do not depend on their promotion, spend authority or hosted evidence. Plan approval and any live authorization are separate.

</frozen-after-approval>

## Code Map — observed on main

| Spirit | Current seam and evidence limit |
|---|---|
| Orchestrator | `spirits/orchestrator/src/lib.rs:185–228`, `manifest.toml:39,53` in that Spirit: score in [0,1], halt above 0.5. `crates/maos-bench/src/halt_eval.rs:133–146`, `tests/corpora/MANIFEST.toml:155–161`: 30 rows (15 `am`, 15 `cl`), recall/precision minima 0.70/0.85. J1 Orchestrator cassette attributes responses to `hand-authored-seed`, not a manifest model. |
| Hello | `crates/maos-spirit-hello/src/lib.rs:79–128`: introduction is model text; disclosure fields are populated separately. `spirits/hello-spirit/manifest.toml:13,20`: Anthropic, Ollama, OpenAI, Gemini, Kimi pins. J0 and both provider intro cassettes have zero hashes at line 11. Archive replay cite `crates/maos-bin/src/cassette_replay.rs:151` → `:72–81,166–171` (exact mode rejects zeros; ordinary matching allows wildcard). |
| Mira / Nash | `spirits/mira/src/task.rs:27–32,150–204,218–219`: direct signal or one extraction before diagnosis. `spirits/nash/src/lib.rs:231–244,250–278`: optional completion replaces only `proposed_fix`. `spirits/{mira,nash}/manifest.toml` lines 61 and 57 respectively pin Haiku. The replayed severity labels at `tests/corpora/MANIFEST.toml:76` are not extraction or phrasing labels. |

Measurement on this checkout, not a new evaluation: `tests/corpora/MANIFEST.toml:70–76` describes 300 generated safety scenarios, 150 per Mira/Nash, with two replayed stand-in severity labels each; these are neither independent human extraction/phrasing annotations nor a live measurement. `tests/corpora/MANIFEST.toml:155–161` registers 30 Orchestrator sections, 15 halts and 15 dispatchable; the 30 seed completions do not establish generalization. `spirits/hello-spirit/manifest.toml:13` declares five exact provider/model pins, not five measured provider outcomes. The historical live figures in `_bmad-output/initiative-maos/archive-v6/planning-artifacts/decisions-2026-11-15-spirit-quality.md:3–8,22–25` concern Butler/Researcher, with corrections; they are not 28.4 receipts.

28.2 is done, permitting renewed preflight. Apply the already ruled 28.1 protocol (including strict model matching, k=5 for any authorized live run, mean-based pass, per-row-majority Wilson interval and calibrated floors) independently of whether the 28.1 correction branch is promoted. Do not treat an unfixed current implementation as satisfying a ruling: close any gap in this story's authorized implementation or stop; do not depend on branch promotion. D-28-4-01…05 remain accepted as recorded in the original story; Mira and Nash entered scope through D-28-4-02's existing model-call trigger, not a new ruling.

## Tasks & Acceptance — proposed, not approved exits

**Preflight and adoption.** Operator must separately approve each group's criteria and D-28-4-06…09; enter the approved `cargo test` and replay exit lines in the E28 parent before activation. This draft does not edit the parent or authorize activation, implementation, model calls, hosted CI, paid work or release execution. Approval or rejection of this snapshot must not rewrite historical results or convert seeds into live receipts. Implement Orchestrator first, Hello second; Mira→Nash is recommended but remains D-06. Each group is separately scored and its own exit must pass; no pooled fleet score can mask a miss.

**Identity and corpus contract, before tuning.**
- [ ] For each Spirit, version the actual fixed-section template and record template SHA-256, corpus version and content SHA-256, ordered row IDs/families and label version. For every rendered request record its SHA-256 and byte length, relevant request options and exact manifest provider/model identity; bind each cassette entry and completion to the row, request and actual model provenance. Hash the actual rendered bytes, not only the template. Reject zero/wildcard hashes, absent/duplicate/extra rows, changed requests/options, unknown families, wrong model, inconsistent repeats and missing provenance before scoring. Strict replay must not fall back to network or Hello's unconfigured introduction. A seed's `hand-authored-seed` attribution must remain truthful; it may exercise mechanics, but cannot be relabelled as a manifest model or pass model-match/live quality.
- [ ] Freeze separate train/tuning and holdout sets before tuning, with input hashes and family membership; reject duplicate or normalized-equivalent input overlap and holdout text embedded in prompts or examples. Record who labelled each row, evidence and independently assigned labels, including explicit format-error and disagreement labels, adjudication and rationale; freeze the resulting oracle and hash. Report disagreements and exclusions with denominators, never silently resolve or discard them. No model is called to create the deterministic controls. D-07 must determine the actual eligible rows, family coverage and sizes; absent a ruling there is no approved holdout.
- [ ] Separate hard structural/control proposals from quality floors: complete identity and row coverage, zero format errors, exact deterministic controls and no fabricated disclosures/facts are proposed fail-closed gates, not measured performance. Report per-family numerators/denominators, errors and aggregate metrics; an empty or missing stratum cannot pass. Quality minima for Hello, Mira and Nash require D-08; the Orchestrator's existing recall 0.70 and precision 0.85 remain independent spec minima. Calibrate only with authorized measurements under 28.1: max(spec minimum, measured Wilson lower bound rounded down to 0.01); a mean below spec requires an operator spec-change ruling, never an asserted lower floor.

**Ordered implementation on a later authorized build:**
- [ ] **1. Orchestrator:** version `ambiguity_prompt` in `spirits/orchestrator/src/lib.rs`; reuse the production judgement/kernel halt composition in `crates/maos-bench/src/halt_eval.rs` and add `spirits/orchestrator/tests/ambiguity_baseline_28_4.rs` (proposed). Given labelled ambiguous and dispatchable holdout sections, when replayed, report TP/FP/FN/TN, recall and precision by family and overall. Exactly 0.5 does not halt; above 0.5 does. Malformed output writes no scalar, counts as no halt and independently fails the proposed zero-format-error gate. Both existing minima must pass alongside any higher calibrated floor.
- [ ] **2. Hello:** version/bind actual capability scope, halt tags and caller's TL endpoint in `crates/maos-spirit-hello/src/lib.rs` (`run` → `run_prompt`); add `crates/maos-spirit-hello/tests/intro_baseline_28_4.rs` (proposed). Given at least one labelled golden for each of the five exact pins, score the **introduction text**, not merely the separately populated envelope, for all supplied scope, tags and endpoint and for invented claims. Missing provider, wrong request/model, omission, invention or fallback fails the proposed hard golden contract. Five goldens test disclosure mechanics, not broad provider quality.
- [ ] **3/4. Mira (recommended first):** version only `signal_of`'s extraction prompt in `spirits/mira/src/task.rs`; add `spirits/mira/tests/signal_baseline_28_4.rs` (proposed). For each labelled prose incident compare subject, metric, observed, baseline, detail and source reference with the frozen field oracle; report field and whole-row correctness and errors by family. Given the corresponding valid direct JSON, assert zero model calls and identical diagnosis. An unusable completion must error, not diagnose; test invalid format and missing/invalid fields as separately labelled failures.
- [ ] **3/4. Nash:** version only `Nash::architect_phrased`'s prompt in `spirits/nash/src/lib.rs`; add `spirits/nash/tests/phrasing_baseline_28_4.rs` (proposed). For each labelled advisory compare the completion with `architect`'s deterministic proposal and frozen action/fact keys; report omission, addition, format and whole-row results by family. Proposed hard controls require unchanged subject, diagnosis, source, components and confidence; no port returns exactly the deterministic proposal, and refusal or empty reply errors rather than passing. A plausible but invented fact is a failure.

Route the three proposed replay verbs at the existing `VerbName::Eval` branch (`crates/maos-bin/src/main.rs:1965–1997`). Export their compositions from `crates/maos-bench/src/lib.rs` beside `halt_eval`; proposed file `crates/maos-bench/src/spirit_replay.rs`. Preserve existing halt/distill dispatch and reuse existing replay/reporting machinery; no new evaluation framework. Implement required identity and evidence validation locally if the current machinery cannot enforce the already ruled contract.

## Verification — future local commands, not results

Nothing in this section was run for this documentation snapshot. Existing focused witnesses below are grounded in paths present on this checkout; their current coverage is seam/regression coverage, not the proposed 28.4 exits or live quality. Run only after implementation is authorized, with one cargo process and the local environment:

```sh
env -u CI -u GITHUB_ACTIONS cargo test -p orchestrator --test halt_corpus_19_1 --locked --offline
env -u CI -u GITHUB_ACTIONS cargo test -p maos-bin --test eval_halt_orchestrator --locked --offline
env -u CI -u GITHUB_ACTIONS cargo test -p maos-spirit-hello --test hello_spirit_16_2 --locked --offline
env -u CI -u GITHUB_ACTIONS cargo test -p mira --test task_handler_22_8 --locked --offline
env -u CI -u GITHUB_ACTIONS cargo test -p nash --test phrasing_22_8 --locked --offline
MAOS_INFERENCE_MODE=replay maos eval halt --class orchestrator
```

The following **proposed** exact exits require their named targets/verbs to be implemented and the operator to approve them and enter them in E28; the existing Orchestrator replay command above is repeated as its proposed exit, not asserted to pass strict new identity requirements with the current seed:

```sh
env -u CI -u GITHUB_ACTIONS cargo test -p orchestrator --test ambiguity_baseline_28_4 --locked --offline
MAOS_INFERENCE_MODE=replay maos eval halt --class orchestrator
env -u CI -u GITHUB_ACTIONS cargo test -p maos-spirit-hello --test intro_baseline_28_4 --locked --offline
MAOS_INFERENCE_MODE=replay maos eval intro --class hello-spirit
env -u CI -u GITHUB_ACTIONS cargo test -p mira --test signal_baseline_28_4 --locked --offline
MAOS_INFERENCE_MODE=replay maos eval extract --class mira
env -u CI -u GITHUB_ACTIONS cargo test -p nash --test phrasing_baseline_28_4 --locked --offline
MAOS_INFERENCE_MODE=replay maos eval phrase --class nash
```

**Proposed falsification, not executed:** one real-tree plant per group after implementation, each with a matching unmodified positive control: (1) change Orchestrator's `> 0.5` boundary to `>= 0.5`, expect the boundary witness red; (2) omit a required Hello disclosure from an otherwise valid introduction, expect the golden red; (3) alter an extracted Mira numeric field while preserving valid JSON, expect the field oracle red; (4) add an unlabelled fact to Nash's otherwise valid phrasing, expect the fact oracle red. Each must demonstrate the named test fails for the intended reason, then restore the exact pre-plant bytes and rerun the focused green; one plant at a time, record diff/location, red excerpt, safe restore method, final green and wall-clock. Preserve pre-existing edits when restoring; follow `docs/testing/proof-contract.md:16–33`. These concepts are not red or green receipts. Final-tree hosted proof and any new live/paid execution require separate authorization and their own actual receipts.

## Open Questions — operator rulings required; none settled

| D-28-4 | Individually actionable choice; recommendation and consequence |
|---|---|
| 06 Order after Hello | Choose Mira→Nash or Nash→Mira. Recommend Mira first because her advisory supplies Nash's input; each still has an independent oracle and exit. Either choice follows Orchestrator then Hello and grants no further authority. |
| 07 Held-out corpora | Approve new independently labelled holdouts, or independently relabel eligible existing rows and reserve disjoint training examples; specify exact per-Spirit row IDs, family strata, sizes, label/adjudication procedure and freeze hashes. Recommend considering the 30 Orchestrator `am`/`cl` rows and five Hello pin strata, plus unseen Mira incident families (shifts/unchanged readings) and Nash advisory families (severity-selected fixes). Prior exposure must be assessed before calling any existing row held out; no adequate coverage is currently proven. |
| 08 Floors | Approve named metric definitions and class/model-specific spec minima before measurement, or defer numerical acceptance pending a separate ruling. Recommend precommitting minima and denominators; retain Orchestrator's 0.70/0.85 spec minima and the proposed hard structural controls separately. No measured Hello/Mira/Nash quality floor is established; apply the ruled 28.1 calibration only to authorized baseline evidence. |
| 09 Live exit | Choose local-first with live decision deferred, or separately authorize a named k=5 live measurement with exact class/model pairs, frozen corpus/request hashes, environment, cost ceiling and evidence destination. Recommend local-first. A plan approval is not authorization for any new live, hosted, paid or release run. If later authorized, retain all repeats, per-row results and flips, mean versus floor, majority Wilson interval, tokens/cost and reference/candidate deltas; without receipts there is no live pass. Local success alone does not close 28.4 or waive ruled quality criteria. |

Forecast [INFERENCE], from the prompt, replay and CLI seams: kernel Δ0; roughly +150–350 non-kernel production Rust lines for three eval compositions, scoring and routing, excluding fixtures. At landing measure `check-kernel-baseline --json` and `kloc-check --json`. No kernel change is authorized here. If one becomes necessary, stop for separate approval; only on an authorized landing re-pin values with `scripts/repin.py --apply` and record history in the commit message, not a HISTORY block (`docs/testing/proof-contract.md:71–74`).

## Implementation Notes

## Plan Change Log

## Review Triage Log
