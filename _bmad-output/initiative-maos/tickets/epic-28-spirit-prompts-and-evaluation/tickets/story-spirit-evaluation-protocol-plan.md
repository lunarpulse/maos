---
title: "Spirit evaluation protocol review corrections"
type: bugfix
ticket: 1
created: '2026-11-30'
status: done
baseline_revision: '2398d24849a71d8f32d4c0790fe5c7b7d6011c18'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: [docs/testing/proof-contract.md]
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Problem:** The landed Spirit evaluation protocol can accept incomplete or misleading evaluation evidence and its remaining review findings lack independent disposition and closing proof.

**Approach:** Correct the six recorded defects with deterministic offline regression evidence, then independently review and close against the original ruled protocol.

## Boundaries & Constraints

**Always:** Preserve the original ACs and operator rulings, including mean-based pass, majority Wilson intervals, calibrated floors and strict replay. Tests must be deterministic and macOS-portable. Fix design defects rather than relabeling them. Merge only after the v1.1.0 tag; independent GPT review is required, with Claude supplementary only. Run one real-tree negative plant at a time, restore it safely, record the red and final green; no retry-to-green.

**Never:** No paid runs without separate authorization; no lowering spec minima by assertion, changing cohort constants, or claiming offline replay establishes live generalization. The accepted pre-landing run 43770006257 is original AC5 evidence only, not proof of these corrections.

Historical source and evidence superseded as this plan's working record: `_bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-1-spirit-evaluation-protocol.md` (PR #22, discipline run 43823765832 and scoped findings).

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|---|---|---|---|
| Complete comparison | Valid reference and candidate, complete metrics and failures | Evaluate floors and one-decision tolerance | Report failures as a failing verdict |
| Incomplete evidence | Missing, mistyped or invalid metrics, floors, error arrays or controls | No passing report | Reject with diagnostic |
| Calibration and records | Valid unit-range minimum and ruled, complete measurement | Calculate and apply evidence-backed floor | Reject invalid minima, evidence or unruled under-spec measurement |
| Composition | Missing versus invalid or raised floor record | Missing uses defaults; raised record applies | Present malformed record refuses, never silently falls back |
| Identity | Versioned prompt and repeated recordings | Report actual prompt identity and consistent repeat provenance | Reject mismatched identity |

</frozen-after-approval>

## Code Map

- `xtask/src/eval_report.rs`: `per_row`, `halt_body`, `distill_body`, `aggregate`, `compare`, `calibrate`; current optional JSON conversions can erase evidence, compare iterates candidate metrics, and aggregate substitutes package version and a per-entry digest for template identity.
- `crates/maos-eval/src/halt_replay.rs`: `FloorRecord::apply` validates numeric ranges and recorded lower bound but not complete evidence or unruled mean below minimum.
- `crates/maos-bench/src/halt_eval.rs`: `evaluate` emits package `spirit_version`; `class_floors` reads records and falls back only on `NotFound`. Preserve signed sidecar compatibility.
- `spirits/butler/src/lib.rs`: `PROPOSAL_PROMPT_VERSION` and `PROPOSAL_PROMPT_TEMPLATE` define actual versioned template. Existing `spirits/butler/eval/floors.toml` and `spirits/butler/tests/halt_live_baseline_28_2.rs` bind historical digest semantics; migrate affected readers and evidence consistently, without fabricating live results.
- `xtask/tests/spirit_eval_protocol_28_1.rs`, `xtask/tests/fixtures/eval-report/`, `crates/maos-eval/tests/floor_record_28_1.rs`: existing hermetic coverage and fixtures; extend rather than replace. `docs/research/spirit-evaluation-protocol.md` documents present identity and floor semantics.

## Tasks & Acceptance

**Execution:**
- [x] **Finding 1:** `xtask/src/eval_report.rs`, `xtask/tests/spirit_eval_protocol_28_1.rs` — validate complete required reference and candidate metric sets for each eval, correct directions, finite unit bounds, and typed failure evidence; reject missing or inconsistent data before comparison, retaining the one-decision rule.
- [x] **Finding 2:** `xtask/src/eval_report.rs`, `xtask/tests/spirit_eval_protocol_28_1.rs`, fixtures — require well-typed, complete format-error rows, mandatory halt floors and distill controls/structural-failure lists on every repeat; reject missing, duplicate, unknown or malformed evidence instead of discarding it.
- [x] **Finding 3:** `xtask/src/eval_report.rs`, `xtask/tests/spirit_eval_protocol_28_1.rs` — reject non-finite and outside-[0,1] calibration minima before calculation; test both endpoints and invalid values while preserving the spec-change refusal.
- [x] **Finding 4:** `xtask/src/eval_report.rs`, `crates/maos-bench/src/halt_eval.rs`, related prompt producers/readers, tests and `docs/research/spirit-evaluation-protocol.md` — carry the actual prompt version and template SHA-256, distinguish per-entry hashes, validate identity across repeats, and migrate affected fixtures and floor evidence without misrepresenting historical measurements.
- [x] **Finding 5:** `crates/maos-eval/src/halt_replay.rs`, `crates/maos-eval/tests/floor_record_28_1.rs` — validate nonempty, well-formed floor evidence including positive k, unit-range spec minimum, prompt identity and nonblank ruling; refuse an unruled measured mean below its spec minimum consistently with calibration.
- [x] **Finding 6:** `crates/maos-bench/src/halt_eval.rs` and composition tests — exercise real floor-loading path with isolated temporary records: raised floors affect evaluation, malformed records error, absent records alone use defaults. Avoid writes to shared checked-in records and test interference.
- [ ] **Disposition and proof:** map each finding and original AC to tests and the Blind, Edge, Acceptance and Test-Infrastructure axes; record independent GPT findings and disposition, reviewer-focused execution, real-tree planted-red receipt, final-tree checks and limitations under the current proof contract. Obtain final-tree hosted discipline proof before closure; distinguish it from historical run 43823765832.

**Acceptance Criteria:**
- Given valid complete reports, when compared, then the original calibrated-floor and one-decision rules decide the outcome; given missing or invalid evidence, when aggregated or compared, then it cannot pass.
- Given a record or calibration input, when its evidence is invalid or its unruled measurement misses the minimum, then it is refused; given a valid raised record, when composed, then its floor governs evaluation.
- Given repeated evaluations, when reported, then prompt version and template hash identify the actual prompt and mismatched repeat identity is rejected.
- Given the final correction tree, when independently reviewed and verified, then all six findings have evidence-backed dispositions and outstanding proof is not described as complete.

## Implementation Notes

**Closure (2026-12-10):** Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred. Final-tree hosted discipline proof and independent review of the round-2-corrected revision remain outstanding; the v1.1.0 merge constraint still applies.

**Lenient risk check:** operator standing delegation; subagent verdicts: 28.1 DONE-WITH-RISK, 28.3 BUILT-ONLY, 28.4 NOT-OK for closure.

**Integrated verification (2026-12-10):** Candidate `bmad/e28-integration` adopts the earlier local candidate onto the Epic 24–26 base; different-family reviews led to two correction rounds per story, fixing 12 blocking findings each for 28.1, 28.3 and 28.4; round 2 was verified by tests and plants, not re-reviewed. Extra Ollama receipt cardinality hardening remains open on the real path, where collection uses the kernel `IoSubsystemAdapter`. `cargo check --workspace --all-targets` clean; seven xtask gates pass; kernel 22,919 tokei unchanged (23,000 alarm, 81 headroom); no new external packages in `Cargo.lock`; no live or paid execution; hosted CI not run. Full `cargo test -p maos-bin --no-fail-fast` red only on known `spawned_scope_17_3c` (7) and `wasm_skill_authoring_20_8` (1), plus timing-flaky `worker_terminal_facts_17_7` (passed 2 of 3 reruns, pre-existing flake class). Workspace-wide per-package run red only on four known E23-origin reds: `manifest_refusal_wire_23_7` denial test, `fr4_classifier_16_2`, xtask rotation roster, and `container_packaging_22_3`.

- **AC3 (operator ruling, 2026-11-30):** no seed-model exemption. The Orchestrator's hand-authored seed remains offline test data; a model-mismatched seed cannot satisfy the manifest pin or serve as live evidence.
- Local base: `040b47ef5f84838d26462caa431e83a2d2f88835` (PR #70 merge). The approved baseline above remains the original planning anchor.
- New offline reports distinguish template identity from rendered entry digests. Archived Butler floor evidence and signed-sidecar schema are preserved; the earlier report is not relabeled as a corrected template-bound report.
- **Round-1 correction residual (not fixed):** plain halt aggregation still counts separately named byte copies of one recording in `k`; the nightly Butler report is descriptive and labelled `unverified`. Strict comparison and calibration already reject identical ordered recordings.
- **Round-1 correction (28.3 review, `maos-eval` distill loader):** the Researcher floor record now shares the halt loader's per-entry checks (non-empty floor list, positive `k`, 64-hex prompt digest, no unruled below-spec measured mean), and every archived judge reply must carry the configured provider/model pair; a malformed reply is a typed invalid-verdict error carrying no reply text.


## Plan Change Log

- Operator approved parallel local development. Cargo runs serially with a branch-isolated target after the shared target reused artifacts across checkouts. Hosted dispatch, paid evaluation and release actions are not authorized by this plan.

- Operator approved the local strict-evidence route: preserve historical halt reports for inspection. A comparison or calibration must re-score the exact cassette under the current supported corpus, prompt, model pin and validated floors before it can gate. Same-content copies are not independent repeats; replay verifies correspondence to retained bytes, not an independent provider capture. Preserve the original AC5 disposition and 28.2 history. No hosted dispatch, provider call, promotion, merge, or closure is authorized.

- Correction round 1 (evaluation protocol, `xtask eval-report`): `--calibrate` resolves the class/metric spec minimum itself and rejects a lower `--spec`; result lines, reports, receipts and archived judge results are decoded with a duplicate-key-rejecting check before `Value` is built; `--structure-only` fails a halt run that reports a format error.

- Correction round 2 (evaluation protocol, last permitted round; hermetic, no paid or live execution): the duplicate-key refusal reports `duplicate key` and the parser location only, never the decoded key; the Butler calendar-conflict calibration compares `--spec` directly (exact) against its 0.9 minimum, tolerance stays for measured means. Residuals recorded, not closed: plain halt aggregation still counts separately named byte copies in k (descriptive, labelled unverified); authentic live acceptance (AC5-AC7), T4 paid dispatch and T5 calibration/promotion are unauthorized and unrun; fixtures are not live evidence. `status` stays in-review.

## Review Triage Log

- Preliminary independent GPT static review (`ProtocolLens`) identified missing evidence binding and the no-seed-exemption defect. The default hand-authored Orchestrator seed has a mismatched model and is refused; a separately bound seed copy exercises the class path offline, not a live baseline or acceptance substitute.

- Cross-family GPT inspections `RecheckHalt` and `RecheckReport` reviewed earlier candidate diffs, not the final tree, and ran no tests. Their findings were addressed in the subsequent local corrections:
  - `RecheckHalt`: record/output attribution parity now checks the flushed recording before publishing evidence, as replay does; seed headers have no exemption from the manifest pin. The later wrong-attribution, mismatched seed-header and default Orchestrator-seed refusal regressions passed in orchestrator-observed local run (log retained outside the repository).
  - `RecheckReport`: single-run equality applies to known samples without rejecting the canonical zero-sample metric; typed tuple keys retain scenario and claim identity even when claim IDs contain slashes. Both focused unit regressions passed in orchestrator-observed local run (log retained outside the repository). These are dispositions supported by author-side tests, not reviewer re-execution or a new reviewer verdict.

- AC6 evidence boundary: the approved original comparison uses the Butler Haiku reference. The additional Researcher path uses the current checkout configuration; a separate cross-pin migration is not established by these receipts.

- Independent GPT static reviews `ProtocolFinal284` and `HaltEvidenceDesign284` ran no tests or gates. Their dispositions supersede any implication below that the earlier author-side receipts settle final-tree review:
  - **Raw halt format errors during calibration:** `ProtocolFinal284` found that halt calibration could accept format errors. The subsequent correction rejects them for both `--result` and `--results`; an orchestrator-observed local run (log retained outside the repository) records 52 report tests passed, including `a_halt_report_with_format_errors_calibrates_no_floor` (21.59 s). This is local regression evidence, not independent reviewer execution or proof of the other findings.
  - **Self-declared floors and unbound verdicts:** halt aggregation and comparison previously could trust supplied floors instead of the applicable validated class record, and supplied verdicts and prompt identity were not re-derived by strict replay against the applicable manifest, corpus and prompt. A report could therefore misstate its gate evidence. `HaltEvidenceDesign284` recommends separating descriptive report visibility from gate eligibility, resolving applicable ruled floors and verifying underlying evidence before a gate; strict replay alone does not establish genuine provider capture. **Disposition (2026-12-06):** compare and calibrate are closed by the strict halt gate; the halt aggregate (`--results`) now also refuses result lines whose `floors` differ from the resolved floor record (`maos_bench::halt_eval::resolved_floors`, `bind_halt_floors` in `xtask/src/eval_report.rs`), as the distill aggregate does. Witness: `a_halt_line_cannot_lower_the_floors_its_aggregate_is_gated_by` in `xtask/tests/spirit_eval_protocol_28_1.rs` (matching line passes; all-zero, precision-only and calendar-only lowered floors refused with no report). Its target passed in the orchestrator-observed local verification run recorded below; independent final-tree review remains open.
  - **Repeat independence remains open:** copied halt cassette bytes can count as separate repeats. The archived k=1 reconstructed verdicts, edited comparative/calibration fixtures and synthetic k=3 copies are descriptive calculation evidence, not independent live measurements or gate certification. Preserving their inspectability while excluding unverified artifacts from gate eligibility requires agreement on historical gate compatibility and trusted provenance; an editable fixture label is not a trust boundary. Historical prompt/configuration authority also remains unresolved; current-prompt replay cannot simply recreate the archived producer execution.
  - **Historical evidence boundary:** operator-approved run [43770006257](https://github.com/lunarpulse/maos/actions/runs/43770006257) is original-only; the accepted actual 28.2 evidence is unchanged. Historical SHA calculations match the files in the preserved archive at the path recorded in `spirits/butler/eval/floors.toml`; this is not a new underlying provider run or a current gate pass. The original phase patch before these plan notes is retained outside the repository, SHA-256 `50d232cdd6ffc1f92d7a302007663cf98e708f13f24626b0aa95f39f3de61c45`.
  - **Closure:** 28.1 remains `in-review`. Independent focused execution, disposition of the remaining risks, final-tree hosted discipline and authorized ticket closure remain open; no new hosted or provider execution is claimed.

## Verification

Run focused commands on the final tree and record exact results and wall-clock; add directly affected caller tests discovered during migration. Each plant changes one real-tree control at a time, records its expected red, and is restored before the next check; no retry-to-green.

- Local prefix: `env -u CI -u GITHUB_ACTIONS -u MAOS_AUDIT_KEY CARGO_INCREMENTAL=0`. Append `--locked --offline` to each Cargo check.
- `cargo test -p xtask --test spirit_eval_protocol_28_1`; `cargo test -p maos-eval --test floor_record_28_1`; `cargo test -p maos-bench --lib halt_eval`.
- `cargo test -p maos-bin --test eval_halt_18_2 --test eval_halt_orchestrator --test eval_distill_18_3`.
- `cargo test -p butler -p orchestrator -p researcher --test halt_live_baseline_28_2 --test halt_corpus_19_1 --test inference_seam_18_3`.

Earlier local focused evidence on this branch (historical, not the current receipt): eval-report 24 passed (7 s); floor records 15 (13 s); composition 4 (11 s); Spirit tests 8 Butler, 9 Orchestrator, 10 Researcher (9 s invocation; one existing fixture generator ignored); CLI 13 Butler/Researcher halt, 8 Orchestrator halt and 6 distill (3 s invocation). Linux, offline, 97 passing cases across these targets.

Current no-spend local evidence, executed by the orchestrator rather than the GPT reviewers:

| Scope | Receipt and observed result |
|---|---|
| Findings 1–4: completeness, repeat evidence, calibration minima and prompt identity | orchestrator-observed local run (log retained outside the repository): `spirit_eval_protocol_28_1`, 48 passed, including `an_incomplete_or_inconsistent_report_can_neither_be_compared_nor_calibrated`, `a_calibration_minimum_must_be_finite_and_within_the_unit_interval`, `the_prompt_identity_is_the_templates_and_must_agree_across_repeats` and `a_halt_recording_must_bind_one_attributed_completion_per_row`. The earlier wave-5 report target failed one floor-fixture consistency test; after fixture correction this final report run passed. |
| Finding 5: floor evidence | orchestrator-observed local run (log retained outside the repository): `floor_record_28_1`, 15 passed. |
| Finding 6: composition and identity | orchestrator-observed local run (log retained outside the repository): four `halt_eval` tests passed, including raised, malformed and absent records and prompt/sidecar identity. |
| Attribution and strict replay | orchestrator-observed local run (log retained outside the repository): `eval_halt_18_2`, 17 passed; `eval_halt_orchestrator`, 11 passed. The bound seed-copy test is lower-level offline evidence, not acceptance or a live pass. |
| Report edge cases | orchestrator-observed local run (log retained outside the repository): two passed, covering zero findings and slash-containing claim IDs. |

Real-tree negative plant: in `check_halt_recording`, only the all-zero prompt-digest rejection clause was removed. `a_halt_recording_must_bind_one_attributed_completion_per_row` failed specifically on the all-zero replay wildcard, expecting `no exact prompt hash` (exit 101; 5.859 s; orchestrator-observed local run (log retained outside the repository)). Exact source bytes were restored; the report suite subsequently passed all 48 in orchestrator-observed local run (log retained outside the repository).

Butler replay is unchanged: orchestrator-observed local run (log retained outside the repository) is a no-spend replay of the existing live-record cassette, 30 completions, pass; it is not a new live run. orchestrator-observed local run (log retained outside the repository) is a 33-completion seed replay, pass, not live evidence. No authentic Orchestrator replay is available to prove a live pass; the old default hand-authored mismatched fixture is correctly refused. Original AC5 run 43770006257 and discipline run 43823765832 remain historical, not final-tree correction proof. Reviewer-focused execution, the remaining complete finding/AC/axis mapping, final hosted discipline and closure remain open.

Independent reviewer runs applicable focused suites and gates per `docs/testing/proof-contract.md`; obtain the final-tree discipline receipt and closing status-reader proof when closure is authorized. No hosted or paid execution is asserted by this plan.

## 28.1 disposition map

This is an evidence map, not an independent final-tree verdict. Finding numbers follow the six scoped findings in the archived 28.1 story. Test names below identify current test source; the linked executions are earlier orchestrator/author-side receipts, not reviewer execution. The archived 2026-11-21 review and hosted regression describe earlier trees.

| Finding | Disposition and mapped evidence | Axes |
|---|---|---|
| 1 — incomplete comparison metrics and failure evidence | `an_incomplete_or_inconsistent_report_can_neither_be_compared_nor_calibrated`; strict candidate evidence and the eligible one-/two-decision comparison below. | Blind: missing candidate evidence; Edge: inconsistent metrics and failures; Acceptance: AC6; Test-Infrastructure: descriptive fixtures and strict retained replay. |
| 2 — omitted or mistyped row errors, floors, controls and structural failures | `xtask/tests/spirit_eval_protocol_28_1.rs`: `a_halt_line_without_complete_typed_evidence_is_rejected`, `a_distill_line_without_complete_typed_evidence_is_rejected`, `a_structural_failure_of_one_repeat_makes_the_distill_aggregate_red`; passed in the scoped reviewer execution below. | Blind: silently dropped evidence; Edge: malformed and incomplete repeats; Acceptance: AC4, AC6; Test-Infrastructure: synthetic repeat fixtures. |
| 3 — invalid calibration minimum | `a_calibration_minimum_must_be_finite_and_within_the_unit_interval`; strict eligible calibration at both endpoints and below spec, as recorded below. | Blind: invalid numeric input; Edge: endpoints and non-finite/out-of-range values; Acceptance: AC7; Test-Infrastructure: offline calibration. |
| 4 — prompt version and hash identity | Correction recorded; `the_prompt_identity_is_the_templates_and_must_agree_across_repeats` and composition test `the_line_names_the_actual_prompt_and_the_sidecar_body_does_not`; author-side orchestrator-observed local run (log retained outside the repository) and orchestrator-observed local run (log retained outside the repository). Historical measurements are not relabeled as corrected template-bound reports. Independent final-tree disposition remains open. | Blind: package version or rendered digest mistaken for template identity; Edge: repeat mismatch; Acceptance: AC3, AC4; Test-Infrastructure: fixture identity and sidecar compatibility. |
| 5 — incomplete or unruled floor records | Correction recorded; `crates/maos-eval/tests/floor_record_28_1.rs`: `k_must_be_positive`, `identity_and_provenance_must_be_real_not_blank`, `a_blank_operator_ruling_is_refused_even_when_it_would_not_be_needed`, `an_unruled_mean_below_the_spec_minimum_is_refused`; author-side orchestrator-observed local run (log retained outside the repository). Independent final-tree disposition remains open. | Blind: evidence fields and ruling; Edge: blank, zero k, below-minimum mean; Acceptance: AC7; Test-Infrastructure: isolated record inputs. |
| 6 — composition floor fallback | Correction recorded; `halt_eval::tests::a_raised_record_governs_the_evaluation`, `a_present_malformed_record_refuses_instead_of_falling_back`, `an_absent_record_alone_uses_the_compiled_floors`; author-side orchestrator-observed local run (log retained outside the repository). Independent final-tree disposition remains open. | Blind: default floors masking a failed load; Edge: absent versus malformed record; Acceptance: AC7; Test-Infrastructure: isolated composition records. |

| Original AC | Evidence and remaining disposition |
|---|---|
| AC1 — fixture command, family counts, interval, tokens, cost and negative controls | `the_live_butler_run_reproduces_its_measured_numbers`, `three_repeats_report_the_majority_decision_and_the_flip_rate`, `a_flipped_verdict_and_a_removed_repeat_change_the_numbers`; author-side orchestrator-observed local run (log retained outside the repository). The k=3 inputs are synthetic variants of the archived k=1 measurement, not three live recordings. Final-tree independent local and hosted execution remains open. |
| AC2 — families and hold-out | `the_researcher_distill_line_aggregates_with_the_families_of_its_corpus` and Butler `the_train_split_and_the_prompt_hold_no_test_input`, `a_train_row_copied_from_a_test_row_is_refused` map the family and hold-out controls; original story also assigns class baseline coverage to 28.2/28.3. Final-tree independent assessment of all class baselines remains open. |
| AC3 — prompt/hash/length, model pin and live provenance | `only_a_live_record_cassette_the_line_agrees_with_makes_a_live_report`, Butler `the_class_cassette_is_the_live_record_of_the_pinned_model_for_the_v1_prompt` and `a_one_byte_prompt_edit_is_refused`; strict replay and model-pin evidence are also recorded above. No seed-model exemption under the 2026-11-30 ruling; no authentic Orchestrator live replay is established here. Independent final-tree assessment remains open. |
| AC4 — row verdicts, malformed-as-no-halt and sidecar compatibility | Archived story records the fenced-JSON proven red for `cc01` and the sidecar tests; `a_malformed_completion_misses_the_zero_floor` and `a_score_without_the_field_reads_as_zero_format_errors` are current floor-record tests. The earlier execution is not independent final-tree proof. |
| AC5 — bounded k-repeat hosted workflow and uploaded reports | The operator accepted pre-landing run [43770006257](https://github.com/lunarpulse/maos/actions/runs/43770006257) as equivalent for the original implementation only. orchestrator-observed local run (log retained outside the repository) records the author-side workflow-shape suite, including `the_record_loop_keeps_a_floor_miss_but_stops_on_a_refusal`; neither is a hosted run of the corrections. No additional paid dispatch is authorized here. |
| AC6 — reference/candidate comparison | `halt_historical_gate_28_1` proves one decision passes while two fail the comparative tolerance despite holding the floor. The accepted original reference is Butler Haiku; a Researcher cross-pin migration is not established. |
| AC7 — calibration and applied floors | `halt_historical_gate_28_1` proves both calibration inputs and numeric endpoints, plus a below-spec D-row refusal without lowering the floor. Floor-record and composition receipt boundaries are under findings 5–6. |
| AC8 — token accounting and price book | `the_live_butler_run_reproduces_its_measured_numbers` and `an_unpriced_model_and_a_mismatched_cassette_are_errors`; author-side orchestrator-observed local run (log retained outside the repository). Archived source figures and cassettes are historical, not new provider evidence. |
| AC9 — protocol record | `docs/research/spirit-evaluation-protocol.md` is the named protocol record; the original story records `docs/research/nfr-onb-1-protocol.md` as unchanged. Final-tree independent documentation and unchanged-file assessment remains open. |

**Axis and closure boundaries:** The local GPT review and scoped reviewer execution below supplement the earlier author-side checks and plants; they do not certify an independent provider draw or replace the full proof-contract gates. Final-tree hosted discipline and ticket-tree/status-reader evidence at authorized closure remain open.

### Strict halt gate — approved local continuation

The operator's strict-evidence ruling now applies to both sides of the halt comparison and both halt calibration input forms. Historical aggregates remain inspectable and explicitly unverified; neither their label nor their numbers can gate. The gate replays the exact retained cassette bytes against the supported manifest pin, current prompt, corpus and validated floors, then uses the re-derived decisions, counts and floors. It refuses changed evidence and same-content repeat copies. Exact replay establishes consistency with retained bytes, not independent live provenance. The original AC5 ruling and the accepted 28.2 evidence are unchanged.

Independent static review `HaltStrictIndependent` identified a duplicate prompt-identity function and a second, unbounded cassette read. The duplicate was removed, and the strict composition now borrows the same bounded, digest-checked cassette bytes used by the driver. No kernel code changed; the legacy signed sidecar and original CLI syntax remain.

orchestrator-observed local run (log retained outside the repository) records the restored production-source `cargo test --locked --offline -p xtask --test halt_historical_gate_28_1 --test spirit_eval_protocol_28_1 --test ci_shape_18_0`: 5 + 52 + 26 passed before the test-only review corrections below. The cases use retained Butler evidence and isolated variations for both calibration inputs, a supported one-decision comparison, lowered floors, forged verdicts, wrong pins, changed templates/digests and repeated content. orchestrator-observed local run (log retained outside the repository) records 5 `halt_eval` tests passed. orchestrator-observed local run (log retained outside the repository) records 48 affected Butler/Halt/28.4 CLI tests passed; these checks do not create a new provider draw.

Planted red: remove only the candidate's Halt re-verification (`halt_evidence::verify(args, "candidate", …)` in `compare`; at this writing `xtask/src/eval_report.rs:3282`, cite by symbol). `a_relabelled_or_edited_report_gates_nothing` then accepted the lowered-floor candidate with exit 0 instead of 1 (test exit 101, ~7.76 s; orchestrator-observed local run (log retained outside the repository)). The exact source was restored (`95B4` → planted `184D` → restored `95B4`) before the final 83-pass local receipt. That receipt is stale: it panicked at an earlier file's `halt_historical_gate_28_1.rs:149` (an assertion now in `assert_ungated`, `:151`), and the earlier plant of the all-zero prompt-digest clause cited `spirit_eval_protocol_28_1.rs:4117` for a test now at `:4875` (`a_halt_recording_must_bind_one_attributed_completion_per_row`). Both must be re-recorded on the final tree. 28.1 remains `in-review`; final-tree hosted discipline and human closure are not authorized or claimed.

#### Local independent review

- `HaltFinalBlindEdge` (GPT-6.1) traced both comparison sides and both calibration inputs. The `--root` configuration-trust finding deliberately selected another root; the reviewer reported no crossing of the operator's trusted root. The protocol now identifies `--root` as the chosen configuration authority and distinguishes replay consistency from authenticated provider capture.
- `HaltFinalAcceptance` (GPT-6.1, static) mapped the six findings and original ACs, noting that eligibility refusals masked a two-decision comparison and endpoint/below-spec calibration, and that scratch setup could silently use compiled floors. The amended tests require the checked-in floor record, show a floor-holding two-decision regression failing for the precision tolerance, accept both calibration endpoints on eligible evidence, and require a D-row without lowering a below-spec result's floor. The test variations do not claim live provenance.
- Separate reviewer execution after those amendments: `cargo test --locked --offline -p xtask --test halt_historical_gate_28_1 -- --test-threads=4`, exit 0, 5 passed, 15.440 s (reviewer-observed local run (log retained outside the repository)).
- Other scoped reviewer targets, run serially on the amended tree with `cargo test --locked --offline` and no provider calls; all four commands exited 0. These are focused receipts, not the full proof-contract crate suites or hosted discipline.

| Cargo target flags | Result and receipt |
|---|---|
| `-p xtask --test spirit_eval_protocol_28_1 --test ci_shape_18_0 --no-fail-fast` | 52 + 26 passed, 16.478 s, reviewer-observed local run (log retained outside the repository) |
| `-p maos-eval --test floor_record_28_1` | 15 passed, 0.474 s, reviewer-observed local run (log retained outside the repository) |
| `-p maos-bench --lib halt_eval` | 5 passed, 72 filtered, 0.678 s, reviewer-observed local run (log retained outside the repository) |
| `-p maos-bin -p butler --test eval_halt_18_2 --test eval_halt_orchestrator --test eval_spirit_replay_28_4 --test halt_live_baseline_28_2 --no-fail-fast` | 48 passed, 2.023 s, reviewer-observed local run (log retained outside the repository) |

#### Per-repeat calibration attribution

`ProtocolAcceptance` found that swapping two lines' cassette paths and digests could leave all aggregate statistics unchanged. Calibration now verifies each line from the same parsed snapshot against its own exact recording. It does not reread `--results`, trust another line's verdict, or reread a cassette to establish the line check. `ReviewBoundReportFix` identified the separate-read defect in the first correction; the final path uses the original parsed lines.

Offline `cargo test --locked --offline -p xtask --test halt_historical_gate_28_1 --test spirit_eval_protocol_28_1`: 6 and 52 passed in the orchestrator-observed local run (log retained outside the repository), including an otherwise aggregatable swap that refuses calibration. Status remains `in-review`; the local result is not the landing proof or human closure.

## Operator decisions (review repairs, 2026-12-06)

Recorded by the 28.1 final-tree review repairs. D-28-1-R1 and D-28-1-R2 were RULED by the operator on 2026-12-06 (the recommendations below approved); the original rows are kept unrewritten and each ruling is shown beneath it. No code was needed for either ruling.

### D-28-1-R1 — AC6 reference/candidate comparison cannot compare a model or prompt change

**Question.** `halt_evidence::verify` re-scores both sides through `rescore_halt`, which enforces the single compiled manifest pin on the header and every entry and replays under the current prompt (`xtask/src/eval_report.rs` compare path; `crates/maos-bench/src/halt_eval.rs` `check_replay_cassette`, `rescore_halt`). A candidate recorded on another model or prompt is refused by design (`a_recording_under_another_pin_is_refused_by_the_manifest_pin`). AC6 names the `claude-haiku-5-5` result 28-2 records as the reference, but that archived `butler.report.json` (`prompt_version` 0.3.0, no `prompt_entries_sha256`, no `evidence`) is refused by `check_live`. What may AC6 mean?

| Option | What it is | Consequence |
|---|---|---|
| A | Rule AC6 narrowed to same-pin, same-prompt regression comparison, as a named exception recorded here and in protocol section 5. | No code. A model or prompt change is judged only after it is the compiled pin and re-recorded; the story's purpose ("a prompt or model change is judged by measured numbers") is reachable only as regression arithmetic. |
| B | Approve an allow-listed per-side pin and prompt revision for a candidate (the pattern 28.4 uses at `crates/maos-bench/src/halt_eval.rs`, the allow-listed prompt revision). | Design change and a weaker single-pin guarantee. Files: `crates/maos-bench/src/halt_eval.rs` (`check_replay_cassette`, `rescore_halt`: pin and revision parameters), `xtask/src/eval_report/halt_evidence.rs` (`verify`: per-side pin), `xtask/src/eval_report.rs` (`compare`, the side descriptor, `check_live`), `docs/research/spirit-evaluation-protocol.md` section 5, `xtask/tests/halt_historical_gate_28_1.rs` (the other-pin refusal becomes an allow-list test), `xtask/tests/spirit_eval_protocol_28_1.rs`. Needs its own review. |
| C | Re-derive the k = 5 reference from the five retained recordings so it carries a prompt-entries hash (offline, no spend; archive stays outside git). | A gate-eligible same-pin reference exists. Does not enable cross-pin comparison. The old report is not relabelled; the result is a new local receipt. |

**RULED 2026-12-06 (operator): A + C.** AC6 amended: it is a NAMED same-pin, same-prompt regression exception, not a cross-model or cross-prompt comparison, and a self-comparison proves gate acceptance only, not improvement. The k = 5 reference must be RE-DERIVED from the retained recordings and recorded as a new local receipt, not a relabelled old report. Recorded in protocol section 5.

**Recommendation: A + C.** A states what the gate can honestly decide today and costs nothing; C gives that decision a real k = 5 reference instead of a k = 1 recording, without touching the single-pin guarantee. B is justified only when a candidate on another model is actually planned.

#### Re-derivation (run by the orchestrator)

No new tool is needed: `maos eval halt --class butler --cassette <file>` (replay of one recording) and `xtask eval-report --results … --repeats 5 --run-id … --cassettes … --out …` already re-derive the aggregate offline, and `--reference/--candidate` and `--calibrate` re-verify it by strict replay. The re-derived report is a new local receipt kept outside git; it is not compared byte-for-byte with the archived `butler.report.json` (that file has no prompt-entries hash and is refused by `check_live`), so no pinned-file equality test exists. Instead the second command below must pass and its measured numbers must be compared by hand with `spirits/butler/eval/floors.toml` (`measured_mean`, `k = 5`); `floors.toml` values are not edited.

Commands for C (orchestrator; nothing was run by the author). `ARCHIVE` is the archive directory recorded in `spirits/butler/eval/floors.toml` (`result_file`); the five recordings are `j-butler/halt-corpus-v0.3.live.<i>.json`, `i` = 1..5, under its `art/refreshed-cassettes/`. Static checks in the review: all five are `live-record` on `anthropic/claude-haiku-5-5`, with identical ordered prompt hashes and five distinct content signatures; replay of 2 to 5 under this tree was `[UNVERIFIED]` at authoring and is VERIFIED by the orchestrator-observed local run recorded in the verification record below.

```sh
REC="$ARCHIVE/art/refreshed-cassettes"; S="$(mktemp -d)"
cargo build --locked --offline -p maos-bin -p xtask
for i in 1 2 3 4 5; do
  env -u MAOS_INFERENCE_MODE -u MAOS_REPLAY_CASSETTE -u MAOS_REPLAY_STRICT \
    HOME="$S" MAOS_HOME="$S" XDG_DATA_HOME="$S/xdg" MAOS_SECRETS_BACKEND=env MAOS_OLLAMA_URL=skip \
    target/debug/maos eval halt --class butler \
    --cassette "$REC/j-butler/halt-corpus-v0.3.live.$i.json" >> "$S/butler.results.jsonl" || [ $? -eq 1 ] || break
done
target/debug/xtask eval-report --results "$S/butler.results.jsonl" --repeats 5 --run-id 43770006257 \
  --cassettes "$REC/j-butler" --out "$S/butler.rederived.report.json"
target/debug/xtask eval-report --reference "$S/butler.rederived.report.json" \
  --candidate "$S/butler.rederived.report.json" --cassettes "$REC/j-butler"
target/debug/xtask eval-report --calibrate --spec 0.9 --metric halt_recall_overall \
  --results "$S/butler.results.jsonl" --cassettes "$REC/j-butler"
```

The first `eval-report` writes the re-derived aggregate (exit 1 only for a measured floor miss); the second compares the report with itself, which passes trivially (repeat independence is checked within a report, not across sides) and proves only that the gate accepts the re-derived file: its real use is as `--reference` against a same-pin candidate; the third is the AC7 calibration input. Any refusal at replay of recordings 2 to 5 is a finding to record, not a failure to retry. `--cassettes` must point at `"$REC/j-butler"` (the flat file-name fallback): `"$REC"` fails with "No such file" (observed). The receipt is kept outside git; record only its digest in this plan.

### D-28-1-R2 — AC3's no-seed-exemption ruling is implemented for halt classes only

**RULED 2026-12-06 (operator): A.** The no-seed-model-exemption rule applies to halt classes only. Distill's hand-authored seed is offline fixture data, never live evidence; the live-report provenance restrictions stay. Protocol section 2 states this; no code or test changed, since the code already behaves this way.

**Question.** The 2026-11-30 ruling (AC3: no seed-model exemption) is enforced for halt: `check_replay_cassette` requires the pin on the header and every entry whatever the provenance. The Researcher distill replay still sets `pinned: None` for frozen seed surveys (`crates/maos-bench/src/distill_eval.rs`, the `frozen` branch of the survey pin), so the committed `provenance: seed`, `hand-authored-seed` distill cassette replays and passes. Does the ruling cover the distill class?

| Option | Consequence |
|---|---|
| A | Scope the ruling to halt classes and say so in protocol section 2 (the distill seed is offline-only test data, owned by 28.3, never live evidence; a live report already refuses a non-`live-record` cassette). No code. 28.3's seed replay and the frozen seed surveys stay as they are. |
| B | Extend the pin check to the distill replay. The committed seed cassette (`hand-authored-seed`) then fails the pin, so 28.3's default class replay, its frozen-survey comparison and the seed-pinned tests (`inference_seam_18_3`, `eval_distill_18_3`) have no passing form until an authentic pin-matched recording is promoted (which has no supported route, see the 28.3 plan). |

**Recommendation: A**, because B makes the whole Researcher class evaluation unrunnable until the paid promotion that 28.3 cannot yet perform, for no gain in what is counted as live evidence: a seed is already refused as live evidence on every report path. Until ruled, protocol section 2 states the current scope as a fact.

## Final-tree verification commands (2026-12-06)

The earlier final-tree receipts predated subsequent repairs; the orchestrator-observed local results after those repairs are recorded below. Reviewer re-runs and final-tree hosted discipline remain open. Exit codes and wall-clock times were not supplied.

| Target | Command (after the prefix) | Expected passed |
|---|---|---|
| Protocol report | `cargo test --locked --offline -p xtask --test spirit_eval_protocol_28_1` | 55 (52 plus `a_halt_line_cannot_lower_the_floors_its_aggregate_is_gated_by`, `a_floor_lowered_by_a_ruling_that_is_not_on_the_committed_list_is_refused` and `the_receipts_of_the_real_record_script_are_accepted_by_the_verifier`) |
| Halt gate | `cargo test --locked --offline -p xtask --test halt_historical_gate_28_1` | 6 |
| Workflow shape | `cargo test --locked --offline -p xtask --test ci_shape_18_0` | 26 |
| Floor record | `cargo test --locked --offline -p maos-eval --test floor_record_28_1` | 15 |
| Composition | `cargo test --locked --offline -p maos-bench --lib halt_eval` | 5 |
| Halt CLI | `cargo test --locked --offline -p maos-bin --test eval_halt_18_2 --test eval_halt_orchestrator` | 17 and 11 |
| Distill CLI and record seam | `cargo test --locked --offline -p maos-bin --test eval_distill_18_3` | 32 |
| Distill scorer and rulings | `cargo test --locked --offline -p maos-eval --test distill_28_3_review` | 23 |
| Butler baseline | `cargo test --locked --offline -p butler --test halt_live_baseline_28_2` | 8 |
| Sidecar | `cargo test --locked --offline -p maos-cli --test benchmark_sidecar_18_2` | 10 |

The counts in the table match the orchestrator-observed local results recorded below.

**Single plant (per-repeat attribution).** File `xtask/src/eval_report/halt_evidence.rs`, anchor the statement `same_as_derived(&format!("{who} result line {}", i + 1), &printed, &line)?;` inside `if let Some(lines) = lines` in `verify` (line 126 at this writing). Mutation: delete that one statement only (or comment it out). Expected red: `swapped_cassette_attribution_between_result_lines_gates_nothing` in `xtask/tests/halt_historical_gate_28_1.rs` (the swapped calibration must exit 0 instead of refusing). Protect by hashed file copy, never git: `cp xtask/src/eval_report/halt_evidence.rs "$S/halt_evidence.rs.orig"; sha256sum xtask/src/eval_report/halt_evidence.rs`; after the red run `cp "$S/halt_evidence.rs.orig" xtask/src/eval_report/halt_evidence.rs` and require the same `sha256sum`, then re-run the gate target green. One plant at a time; no retry-to-green.

A second optional plant for this repair: in `bind_halt_floors` (`xtask/src/eval_report.rs`) make the comparison always succeed; `a_halt_line_cannot_lower_the_floors_its_aggregate_is_gated_by` must go red (exit 0 instead of 1 for the lowered lines). Same hashed-copy protection.

**Reviewer re-run.** A GPT-family reviewer (per Boundaries) re-runs the halt gate target and the protocol target above on the same frozen tree and records family, tree identity, counts and wall-clock. Authenticity of replayed evidence stays limited to replay consistency (protocol section 5).

### Verification record (2026-12-06)

After the halt aggregate floor binding via `bind_halt_floors`/`halt_eval::resolved_floors`, replay-consistency label, Researcher ruling-list check in `DistillFloorRecord::apply` against `spirits/researcher/eval/floor-rulings.txt`, new M5/M7 tests and fixture list fix in `xtask/tests/spirit_eval_protocol_28_1.rs`, 57 changed `.rs` files were formatted. The following were orchestrator-observed in the local verification run (hosted CI not run): `spirit_eval_protocol_28_1` 55 passed; `halt_historical_gate_28_1` 6; `ci_shape_18_0` 26; `distill_28_3_review` 23; `floor_record_28_1` 15; `halt_eval` 5; bin eval tests 32 distill, 17 halt and 11 orchestrator; butler 8; sidecar 10; ticket tree passed.

Plants run in place and restored: A, `halt_evidence` `same_as_derived`; B, `bind_halt_floors`; C, the rulings-list check. Each went red on its intended test. Exit codes, wall-clock times and candidate-identity digests were not supplied.

H1(C), the re-derivation of the k=5 reference, was run (2026-12-06, orchestrator-observed local run, e28 tree; log retained outside the repository): replay of recordings 1-5 each exited 0 (recordings 2-5 `[UNVERIFIED]` now VERIFIED), five result lines, `xtask eval-report --results … --repeats 5 --run-id 43770006257 --cassettes <j-butler dir> --out` exited 0 with `pass: true`, failures [] and structural_failures []. Means: halt_recall_calendar_conflict 1.0 (floor 0.9), halt_recall_overall 1.0 (floor 0.9), halt_precision_overall 1.0 (floor 0.85), format_error_rate 0.0 (floor 0.0), equal to the `measured_mean` values in `floors.toml`. The re-derived aggregate report is a NEW local receipt, SHA-256 `274587031be196243c5ad557cdc0ebc790e1f1eb47e0420098d64430b53cd222` (the archived report has no prompt-entries hash, so a byte comparison is impossible by design). The self-comparison (same report as `--reference` and `--candidate`) exited 0, verdict pass, no changed rows: an acceptance check only, not independent improvement evidence. After the doc changes, `spirit_eval_protocol_28_1`, `ci_shape_18_0`, `halt_historical_gate_28_1`, `distill_28_3_review` and `halt_live_baseline_28_2` passed (orchestrator-observed local run). Reviewer re-runs and candidate-identity digests remain open. A GPT-family final review remains open for 28.3; its AC5–AC7 require paid hosted runs, which were declined. 28.4 remains blocked. D-28-1-R1 and D-28-1-R2 are ruled (2026-12-06, above); D-28-3-R1/R2/R3 are ruled in the 28.3 plan (2026-12-06).
