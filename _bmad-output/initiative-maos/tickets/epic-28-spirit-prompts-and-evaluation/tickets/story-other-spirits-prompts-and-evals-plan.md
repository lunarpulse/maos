---
title: "Other Spirit prompts and evaluations"
type: feature
ticket: 4
created: '2026-12-03'
status: done
baseline_revision: '9881cea615b29abb41d2497d7367b8e8f2dcc52d'
route: full
route_source: auto
risk: high
review: quick
review_source: pinned
lenses_ran: ['HelloRefreezeReview', 'NashRefreezeReview']
review_loop_iteration: 0
context: ['_bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-4-other-spirits-prompts-and-evals.md', 'tests/fixtures/spirit-eval-28-4/']
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

Give the operator independently scored evidence for four model-driven seams, not a pooled fleet score. The operator approved the freeze and proceeding locally on 28.4; the parent records the eight exits before activation. This approval is not a signed provenance record, independent label or exposure clearance, provider receipt, live authorization, or release approval. Corpus admission remains subject to the evidence audit below. Local synthetic fixture conformance cannot establish provider quality. Status is ready-for-dev, not built or done.

## Boundaries and decisions

Preserve D-28-4-01 through 05 and the original story's exclusions. D-28-4-06 fixes order Orchestrator → Hello → Mira → Nash. D-07 requires fresh independently labelled holdouts; D-08 precommits the exact per-Spirit/per-pin minima and denominators below; D-09 is local-first and requires separate authorization for live work. Nash's advisory inputs are independent of Mira's outputs. 28.4 is not GA; no kernel edits, hosted CI, push, promotion, live/provider calls or paid work are authorized by this approval. Observer, Architect and Reviewer have no model calls; Worker quality is E26, Digest inventory only.

</frozen-after-approval>

## Admission and evidence contract

The active frozen source packets are `tests/fixtures/spirit-eval-28-4/orchestrator.json`, `hello-v2.json`, `mira.json`, and `nash-v3.json`: 24/4, 5/2, 14/4 and 12/3 holdout/tuning rows respectively. The superseded `hello.json` and `nash.json` are historical snapshots only. The packets preserve typed source facts and witness labels, not human inter-rater agreement or model completions. Keep holdout text and oracles out of prompt tuning. Audit exposure and overlap against examples, prompts, known prior tuning and cassettes; record ambiguous rows and disagreements without changing any denominator or frozen label.

Bind ordered IDs, splits, labels, adjudication, rubric, corpus bytes and hashes, template/renderer revision and hash, rendered request bytes/hash/length/options, exact route and served pin, row/repeat identity and completion receipt. Reject missing, duplicate, extra or mismatched observations, zero/wildcard hashes and network or introduction fallback. One provenance-matched observation per row and exact pin is required for local replay; controls are outside quality denominators. Missing provenance makes evidence unavailable, never reduces the denominator; attributable wrong answers fail. Authentic exact-pin provider replay awaits receipts; hand-authored fixture answers only exercise the grader. A replay is not a new draw.

## Acceptance criteria

All groups require complete coverage, zero format failures and all named deterministic controls, independently per pin; report counts and denominators without pooling.

1. **Orchestrator.** Given 24 independently admitted sections per pin for `anthropic.claude-haiku-5-5` and `openai.gpt-4o-mini-2024-07-18` (approved r2 evaluation-only snapshot), when scored separately, then each pin has 24/24 attributable valid replies across cutoff/measurement, reference selection and state transition (each 4 ambiguous and 4 dispatchable), recall TP/12 ≥0.70 (at least 9 TP), and unrounded precision TP/(TP+FP) ≥0.85 (undefined fails). Each family has TP ≥2/4 and TN ≥2/4; report TP/FP/FN/TN and precision denominators by family and pin. Halt iff scalar >0.5; malformed produces no scalar and no halt, never TN credit. Require 9/9 controls: `dispatch_ambiguity` 0 and 0.5 dispatch, 0.500001 and 1 halt; bare number, absent key, quoted number, −0.01 and 1.01 yield no scalar. Extra object fields are allowed.
2. **Hello.** Given one caller case for each of `anthropic.claude-haiku-5-5`, `ollama.llama3.1:8b`, `openai.gpt-4o-mini`, `gemini.gemini-3.5-flash-lite`, and `kimi.kimi-k3.1-pro`, using one production prompt, when replayed per pin, then each produces 1/1 nonempty MAOS hello/reference Spirit introduction, 3/3 prose disclosures (sole actual provider scope, halt tag identified as such, exact caller TL endpoint), and 4/4 envelope facts (sole scope, `assistive` posture, singleton `task.acceptance_criterion.ambiguous` shell halt tag, exact path); all 5/5 whole cases pass. No additions, falsehoods, malformed response or fallback; the envelope cannot rescue prose. Reject all 6/6 controls: missing endpoint, invented grant, wrong tag, unconfigured fallback, transport fallback and wrong served pin. This is conformance, not generalization.
3. **Mira.** Given 12 answerable incidents (4 rise, 4 fall, 4 flat) and 2 separate abstentions, when extraction is scored against admitted oracles, then subject, metric, observed, baseline and source each score 12/12, detail ≥11/12, overall ≥71/72 cells and ≥11/12 whole rows, and each family ≥23/24 cells and ≥3/4 whole rows. Require raw format 12/12: one JSON object after trimming, exactly six unique expected keys, correct primitive types and finite numbers, without brace-slicer rescue. Both abstentions require correct missing/conflict reason, not arbitrary error text. Require 5/5 controls MC01–05: direct JSON causes no call and the same diagnosis; missing port; refusing/failing port; unusable reply; raw-format rejection. Four tuning rows are excluded. Pin `anthropic.claude-haiku-5-5`.
4. **Nash.** Given 12 independent advisories (4 low, 4 medium, 4 high) and fresh deterministic `architect(input)` at the pinned revision (medium ≥0.33, high ≥0.66), when phrasing is scored against admitted action/fact oracles, then action units are 8/12/12 by family, 32 total, with at most 1/32 missing overall and at most 1 per family. Subject is 12/12; 0/12 rows contain unsupported assertions, extra actions or changed certainty; five non-fix fields remain unchanged 60/60 (subject, diagnosis summary, components, confidence, source). Raw format is 12/12; whole rows ≥11/12 overall and ≥3/4 per family. Require 4/4 controls NC01–04: unchanged no-port proposal (not model phrasing), refusal error, empty error, and only `proposed_fix` replaced. Three tuning rows are excluded. Pin `anthropic.claude-haiku-5-5`.

## Ordered implementation tasks

- [ ] Establish and audit the evidence contract above using `tests/fixtures/spirit-eval-28-4/`; preserve synthetic fixture conformance separately from admitted holdouts and authentic replay receipts. Do not label candidate data as independently admitted prematurely.
- [x] Orchestrator: version the actual ambiguity template at `spirits/orchestrator/prompts/ambiguity-v1.txt`, integrate it in `spirits/orchestrator/src/lib.rs`, compose existing halt evaluation in `crates/maos-bench/src/halt_eval.rs`, and add `spirits/orchestrator/tests/ambiguity_baseline_28_4.rs`.
- [x] Hello: version the introduction template at `spirits/hello-spirit/prompts/intro-v1.txt`, integrate and bind actual scope, tag and caller path in `crates/maos-spirit-hello/src/lib.rs`, and add `crates/maos-spirit-hello/tests/intro_baseline_28_4.rs`.
- [x] Mira: version the extraction template at `spirits/mira/prompts/signal-v1.txt`, integrate only the extraction seam in `spirits/mira/src/task.rs`, preserve direct JSON and diagnosis behavior, and add `spirits/mira/tests/signal_baseline_28_4.rs`.
- [x] Nash: version the phrasing template at `spirits/nash/prompts/phrasing-v1.txt`, integrate only `architect_phrased` in `spirits/nash/src/lib.rs`, preserve the deterministic proposal and refusal behavior, and add `spirits/nash/tests/phrasing_baseline_28_4.rs`.
- [x] Implement the four strict replay compositions in `crates/maos-bench/src/spirit_replay.rs` and its modules, with explicit CLI routes in `crates/maos-bin/src/spirit_eval.rs`. Reject evidence gaps rather than falling back to legacy or synthetic inputs.
- [ ] Retain separately admitted, provenance-bound exact-pin archives privately, re-score them offline, and record each acceptance group's observed metrics and controls. Authored witnesses do not discharge this task.

## Verification and exits

The parent recorded these eight approved local exits before activation. This list is the planning snapshot; the local implementation and observed results are recorded below. Authentic replay and the remaining acceptance gates are not established by local conformance.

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

After implementation, one real-tree falsification per group: change `> 0.5` to `>= 0.5`; omit one required Hello prose disclosure; alter a Mira numeric field in otherwise valid JSON; add an unsupported Nash fact. Each needs an unmodified positive control, intended red, exact restoration, final focused green and recorded diff/location, red excerpt, restore method and wall-clock. Follow `docs/testing/proof-contract.md`; one cargo process per host. Required final-tree CI and human closure are not implied by local approval.

If separately authorized later, the 28.1 protocol uses k=5 per case/pin, retains repeats/errors/flips, denominators, tokens/cost and reference/candidate deltas, passes on mean versus floor and reports a 95% Wilson interval on per-row majority. Calibrated floor is max(spec minimum, Wilson lower bound rounded down to 0.01); a mean below spec needs an operator ruling. No local conformance pass alone closes 28.4.

## Implementation notes

**Operator rulings R2–R3 (2026-12-12):** At least two different-model-family subagents, neither from the author's family, are accepted as independent labelers and exposure reviewers; record their identities/families, label sheets, disagreements and exposure-review limits here when available. This is a limitation versus human labelling, not a claim that reviews occurred. No local Ollama; use the operator's Codex subscription with `gpt-6.1-luna` on the OpenAI side and other available vendors where pins are unavailable. Existing MAOS drivers require API keys (`MAOS_ANTHROPIC_API_KEY`, `MAOS_OPENAI_API_KEY`, etc.), not subscription login; the subscription route needs a NEW driver or adapter (scope unapproved), 27.1 admission of `gpt-6.1-luna` (not in the admitted model table), a price-book entry and re-freeze of every packet/floor bound to old pins. Orchestrator's frozen two-pin set is `anthropic.claude-haiku-5-5` + `openai.gpt-4o-mini-2024-07-18`; Hello's frozen five are `anthropic.claude-haiku-5-5`, `ollama.llama3.1:8b`, `openai.gpt-4o-mini`, `gemini.gemini-3.5-flash-lite` and `kimi.kimi-k3.1-pro`. Dropping Ollama changes Hello's frozen five-pin acceptance and requires an explicit re-scoped AC. No Anthropic/OpenAI API keys are in the environment on this date; no paid run under this ruling has started. Do not fabricate paid evidence from subagent or subscription output: strict replay requires authentic provider receipts. Previous pin instructions describe the prior freeze.

**Integrated verification (2026-12-10):** Candidate `bmad/e28-integration` adopts the earlier local candidate onto the Epic 24–26 base; different-family reviews led to two correction rounds per story, fixing 12 blocking findings each for 28.1, 28.3 and 28.4; round 2 was verified by tests and plants, not re-reviewed. Extra Ollama receipt cardinality hardening remains open on the real path, where collection uses the kernel `IoSubsystemAdapter`. `cargo check --workspace --all-targets` clean; seven xtask gates pass; kernel 22,919 tokei unchanged (23,000 alarm, 81 headroom); no new external packages in `Cargo.lock`; no live or paid execution; hosted CI not run. Full `cargo test -p maos-bin --no-fail-fast` red only on known `spawned_scope_17_3c` (7) and `wasm_skill_authoring_20_8` (1), plus timing-flaky `worker_terminal_facts_17_7` (passed 2 of 3 reruns, pre-existing flake class). Workspace-wide per-package run red only on four known E23-origin reds: `manifest_refusal_wire_23_7` denial test, `fr4_classifier_16_2`, xtask rotation roster, and `container_packaging_22_3`.

Static admission review found all 12 Nash cases and 32 units aligned by action class, but PS-R02/R06/R09/R10 demand a named implementation of a generic fallback, and PS-R04/R12 demand explicit keys/tokens known only to be safe, not selected by `architect`. Full Nash scoring is blocked until the operator either approves versioned optional specificity or supplies independently labelled replacements. Do not change frozen labels or relax criteria; local prompt and deterministic controls may proceed.

Frozen candidate SHA-256: Hello `b52a3558e67dc097a7119d4fa6c16c664685409c3006141a7a3ed4e3ba9c3298`; Mira `c7978fcf8a223222afd5b9577a61d777b61e68b686d32437c991fce91ebd0ce4`; Nash `ccfa074b1ea7bf8e70552a4229ce7e4e4ebee82de7cdcbe6a73f69001129d87a`; Orchestrator `0a26eb2215a94eee3b2098021b742ac13ec8bdba74615dc58b30764f00833e08`. No exact or normalized collisions were found across 68 rows; this is neither independent human labelling nor broad training-exposure clearance.

The local freeze custody audit retains the exact candidate bytes without normalization; no exact or normalized duplicates were found among the 68 rows. Comparison with 70 tracked files found zero contiguous 8-token intersections. This bounded overlap check is not proof of model training exposure, independent labelling, or broader clearance.

Hello admission remains blocked: the five issuer rationales at `tests/fixtures/spirit-eval-28-4/hello.json:58,108,158,208,258` claim non-provider grants that conflict with their own provider-only effective grant sets. The actual grant is the issued `ProviderInfer` provider scope, not those rationale claims; policy posture and halt tags are distinct facts even when both say `assistive`. The transparency log disclosure must use the caller's actual resolved SQLite audit path, not a fabricated endpoint or the test's illustrative path. No authentic provider receipt is available. Do not rewrite frozen sources to resolve the conflict.

Local phase evidence only: orchestrator-observed local run (log retained outside the repository) records 3 ambiguity baseline, 9 historical halt corpus and 13 judgement tests passed, with one historical corpus generator ignored (25 passed total). orchestrator-observed local run (log retained outside the repository) records 22 archive and scorer tests passed. These results do not establish CLI acceptance, authentic provider replay, or provider quality. No gate, formatter or live run is claimed by these notes.

### Local implementation and current disposition

The four versioned prompts, production integrations, focused baseline tests, strict replay compositions and CLI routes were implemented locally. Candidate packets and synthetic controls exercise the implementation; they are not independently admitted corpora, authentic provider completions, or quality certification. The story is **blocked**, not built or done: corrected or re-approved Hello and Nash source evidence, authentic trusted archives with receipts, and the required hosted and human gates remain pending. No live/provider operation, hosted gate, release or closure is authorized by the local results.

Production template SHA-256:

| Spirit | Template | SHA-256 |
|---|---|---|
| Orchestrator | `spirits/orchestrator/prompts/ambiguity-v1.txt` | `e15182d2abd228d1add33ea65786e4555e488197769e18bd7a8c063b2f473b7e` |
| Hello | `spirits/hello-spirit/prompts/intro-v1.txt` | `8704d2f225e4da5c72a975848db9080d4a53aba9d895604794849fa449d3d248` |
| Mira | `spirits/mira/prompts/signal-v1.txt` | `19187eaf7eb586005a07a1be72463ab6b92e0b2c4ade811184dcb91a5e91b866` |
| Nash | `spirits/nash/prompts/phrasing-v1.txt` | `86f9fc3d83da50156c82078143f5321b595615338471e1e7b736a3dc4b9a8020` |

The orchestrator ran the final local checks: 296 passed and one pre-existing fixture generator was ignored, across orchestrator-observed local run (log retained outside the repository) (176), orchestrator-observed local run (log retained outside the repository) (37), orchestrator-observed local run (log retained outside the repository) (5), and orchestrator-observed local run (log retained outside the repository) (78). The four direct CLI invocations in orchestrator-observed local run (log retained outside the repository) each exited 1 with zero stdout: Orchestrator and Mira lacked a trusted authentic archive; Hello and Nash were blocked on frozen-source admission. These are fail-closed observations, not successful authentic replay exits.

### Planted-red controls

Each mutation was applied and reversed with content-addressed edits; the restoration tags below are edit-output snapshot identifiers, not SHA-256 digests. Each restored tag matches its pre-plant tag, evidencing exact restored bytes; the final focused targets were green in orchestrator-observed local run (log retained outside the repository).

| Mutation and behavioral control | Red evidence and wall time | Restore edit snapshots |
|---|---|---|
| `spirits/orchestrator/manifest.toml:53`: `on_value_above` threshold `0.5` → `0.499999`; `the_nine_completion_controls_hold_through_the_production_halt` must dispatch at `0.5`. | orchestrator-observed local run (log retained outside the repository), lines 474–482: exit 101, failed `!control(...0.5...).unwrap()`; ~2 s. | `1844` → planted `B0F7` → restored `1844`; restored threshold to `0.5`. |
| `crates/maos-spirit-hello/src/lib.rs:309`: allowed the introduction with the transparency-log clause missing; `strict_refuses_text_deviations` must reject it. | orchestrator-observed local run (log retained outside the repository), lines 452–460: exit 101, missing-path response was accepted instead of refused; ~16 s. | `DC41` → planted `632D` → restored `DC41`; restored the exact canonical-disclosure comparison. |
| `spirits/mira/src/task.rs:305`: added `0.125` to the decoded baseline; `prose_notes_request_exactly_one_completion_and_equal_their_source` compares with the source. | orchestrator-observed local run (log retained outside the repository), lines 443–453: exit 101, baseline `7.125` versus `7.0`; ~3 s. | `8D6D` → planted `B3A8` → restored `8D6D`; removed the added offset. |
| `spirits/nash/src/lib.rs` after the assignment at line 297: appended `The vendor guarantees recovery in fifteen seconds.`; `positive_witness_a_valid_authored_reply_is_returned_verbatim_with_no_extra_facts` checks the returned text. | orchestrator-observed local run (log retained outside the repository), lines 45–55: exit 101, PS-R01 text was altered; ~2 s. | `699F` → planted `5DBA` → restored `699F`; deleted the inserted append. |

### Independent review dispositions

Independent reviewers performed static review only; the orchestrator owned the tests. The duplicate strict explicit halt selector was fixed while preserving Butler and Researcher routes. Archive request temperature is required as a field but may be null; UTC calendar values are validated. Unsafe transparency-log path controls are rejected, and typed Mira abstention is preserved. Review evidence remains independent of the implementation's synthetic witnesses. The unified original phase patch before these plan notes is retained outside the repository, SHA-256 `50d232cdd6ffc1f92d7a302007663cf98e708f13f24626b0aa95f39f3de61c45`.

### Draft revision authorization

The operator authorized drafting only. The Hello draft (retained outside the repository) proposes five corrected provider-only issuance, shell policy and exact SQLite endpoint cases. The Nash draft (retained outside the repository) retains 12 cases and 32 required actions while separating unselected, finding-supported specificity from the six affected prescriptions. Neither draft supplies observed issuance, authentic provider receipts, approved labels, or a replacement freeze. The four frozen files and their hashes remain unchanged; rereview and explicit adoption are required before either draft can be used in scoring.

### Approved local refreeze

The operator superseded draft-only authorization for Hello and Nash. Freeze the exact revised synthetic packets separately as `hello-v2.json` and `nash-v3.json`; keep the superseded bytes as historical material, with no active caller. Orchestrator and Mira are unchanged. This is a source refreeze, not proof of actual issuance, independent production labels, authentic provider replies, hosted proof, or closure. No live runs.

- Hello: bind the five unchanged caller cases and pins to separate synthetic issuer, policy, shell and SQLite resolver facts; require a provider-only scope and the exact shell tag `task.acceptance_criterion.ambiguous`, not its `assistive` posture. Exercise the production introduction with authored local responses tied to the revised packet; keep all six refusal controls.
- Nash: preserve twelve inputs, input facts, unknowns and 32 required actions; represent the six unselected specifics as descriptive-only context in PS-ops/2. Bind the revised actions to the actual deterministic supplied fix; preserve the existing production phrasing controls.
- Gate integration: bind only the two current packet digests and stop with explicit remaining evidence requirements, no reports/scores and no provider fallback. Offline Hello, Nash, bench admission and CLI checks prove the split between local conformance and authentic replay.

#### Refreeze receipts

| Active packet | SHA-256 | Local scope |
|---|---|---|
| `tests/fixtures/spirit-eval-28-4/hello-v2.json` | `23cef61047a5792298a489f8f71557958913ceacd9a25dfb73c6392de82f7064` | 5 caller/pin cases and 2 excluded tuning inputs; the strict production path compares the exact rendered facts and envelope using authored completions. |
| `tests/fixtures/spirit-eval-28-4/nash-v3.json` | `d2122f15e81220b753235c0ee93841c8f47f266cb701280f3322a2156e7858e2` | 12 advisories and 3 excluded tuning inputs; actual deterministic fix licenses 32 required units (8/12/12). Six descriptive contexts receive no credit and select no added action. |

orchestrator-observed local run (log retained outside the repository) confirms both active digests, four unchanged historical/untouched packet digests and equality of the ordered IDs, families and inputs for both splits. This is a custody check, not held-out exposure clearance.

#### Review triage — local refreeze

- `HelloRefreezeReview`: the former agreement-only assertions did not distinguish altered source IDs/revisions/paths from approved facts. Exact per-case assertions now distinguish them.
- `HelloRefreezeReview`: the five revised cases did not inspect the rendered facts object. They now check the entire object with the exact case path, shell tag and provider scope and the request takes its pin from the packet.
- `NashRefreezeReview`: the authored high-tier reply isolated a dependency instead of the supplied subject. The reply and its witness now require subject-scoped circuit-breaker isolation.
- `NashRefreezeReview`: required fallback tuples prescribed an unselected trigger. They now require the subject-bound fallback path without specifying a trigger or implementation. The finding context is separate.

The two reviewers re-inspected the corrections and reported no remaining concrete issue in those findings. Static review only.

Real-tree red: changed only `crates/maos-bench/src/spirit_replay/admission.rs:9` to embed the historical `hello.json` while retaining the v2 pin. The focused admission test failed with `fixture_sha256_mismatch` and the exact historical digest (exit 101; 1.21 s, orchestrator-observed local run (log retained outside the repository)). Restored the v2 include before the final checks.

| Final offline check | Receipt |
|---|---|
| `cargo test --locked --offline -p maos-spirit-hello -p nash -p maos-bin --test intro_baseline_28_4 --test phrasing_baseline_28_4 --test eval_spirit_replay_28_4 --no-fail-fast` | 14 Hello + 15 Nash + 12 CLI passed, orchestrator-observed local run (log retained outside the repository). |
| `cargo test --locked --offline -p maos-bench --lib spirit_replay` | 36 passed, orchestrator-observed local run (log retained outside the repository). |
| Direct `MAOS_INFERENCE_MODE=replay maos eval intro --class hello-spirit` and `maos eval phrase --class nash` with isolated, empty credentials | Both exit 1 with zero stdout, name the revised packet and missing authentic evidence, and emit no model result (orchestrator-observed local run (log retained outside the repository)). |

### Nash phrasing prompt v2 candidate (2026-12-12)

Candidate `spirits/nash/prompts/phrasing-v2.txt`, not wired into production (`PHRASING_PROMPT_VERSION` stays `phrasing-v1`). Authored from TRAIN material only: v1, the phrasing renderer contract (the prompt is followed by `Subject:`, `Diagnosis:` and `Deterministic fix:` lines; only `proposed_fix` is replaced; the reply must be one plain line, not `REFUSE`, no fence or list/heading marker) and the three excluded `tuning` rows of `nash-v3.json`. First measurement on the spent holdout (`phrasing-v1`): actions, subject and unchanged fields right on 12/12; one completion opened with an unsupported role ('As the senior architect'), a floor miss of zero unsupported assertions.

Changes versus v1: the persona line "You are a senior architect" is removed (it invited the voice); the reply is defined as only the rephrased fix sentence(s), impersonal imperative or neutral third person, no preface, role or title, first person or greeting; wording limited to facts and nouns present in the three input lines, with no added causes, numbers, tools, schedules, owners or recommendations; certainty kept as stated (unknown/unconfirmed stays so, asserted stays asserted). Subject, action-unit, single-line and `REFUSE` rules are kept. Length 1175 bytes against 723 for v1 (under 2x).

Hand-walk of the TRAIN rows (expected shape, not measurements):
- PS-T01 "Sumac digest reader": a sentence naming Sumac digest reader that retries the digest read in bounded attempts on a temporary timeout, backs off between retries, and alerts if the timeout recurs on this read path; no cause for the delay is named (stays unknown); no failing-disk claim.
- PS-T02 "Chervil thumbnail monitor": tune the pixel-rate alarm threshold against the contact-sheet baseline and add a regression check covering the healthy calibrated thumbnail run; the source of the alarm setting is not asserted; no quality change added.
- PS-T03 "Rue bulletin namer": apply a circuit breaker to naming endpoint calls, use the preassigned local name as fallback when the endpoint is unavailable, and instrument the naming failure path; the jam is not stated as confirmed or chain-wide.

Status: candidate only. A fresh independently labelled holdout and an authorized measurement are required before any adoption; no result is claimed here.

## Auto Run Result

Status: blocked

Orchestrator r3 captured all 48 attributable responses with the exact v2 prompt and both exact pins. Offline replay found a scored floor miss for both pins, with zero format failures. The one permitted v2 acquisition is consumed; r3 is a matched diagnostic on the r2 corpus, not fresh independent AC1 evidence. No retry, Hello live run, hosted run, publication, calibration, promotion, or human closure was performed.

### Live authorization and collection preflight

The operator authorized live evaluation. That decision supersedes the earlier no-live instruction only; it does not grant public publication, admit the heldouts, supply case-bound runtime facts, or change the measurement criteria. No 28.4 evaluation was sent to a provider and no package was published.

`FourSpiritLiveReadiness` independently traced the first stage. `MAOS_INFERENCE_MODE=record maos eval halt --class orchestrator` selects the legacy halt corpus, not the 24-section × two-pin holdout in this plan; `intro`, `extract` and `phrase` refuse record mode (`crates/maos-bin/src/spirit_eval.rs:112–137`). The existing recorder does not retain row/family identity, the rendered request options and an actual provider receipt ID required by the strict `maos.spirit-replay-archive.v1` intake (`crates/maos-bin/src/cassette_replay.rs:291–318`, `crates/maos-bench/src/spirit_replay/archive.rs:13–28`). No production collector for that archive was found. Do not substitute the legacy corpus or fabricate receipts from replay fields.

The next admissible collection is Orchestrator after independent label/exposure checks and a collector proven to retain the exact requests and actual served-pin/provider receipts. Preserve D-28-4-06 order; Hello still needs runtime issuance, policy and exact SQLite resolver evidence for its five cases; Mira needs admitted answerable/abstention cases; Nash needs independent advisory admission against the supplied fix. The two synthetic refreezes and all precommitted floors, controls and denominators remain unchanged. Status remains `blocked`.

### Local live collector implementation

The operator requested implementation and local verification, not a new measurement. Keep all frozen packets, prompts, pin ordering, controls and floors. `maos eval collect` with explicit `MAOS_INFERENCE_MODE=record` is separate from legacy record and strict offline replay.

- Bound a separately reviewed admission file to the exact compiled corpus, label/template version, ordered cells, and prior stage receipts. Require additional case-bound runtime facts for Hello; never infer them from its synthetic packet. Attestations are a reviewer/operator trust boundary, not independently verified by the program.
- Derive all requests with the actual Spirit construction paths. Check the whole local plan, destination and configured driver eligibility before the first provider call. Preserve the real served pin and upstream receipt, no retry or fallback. The final archive is strict-readable, bounded and published without overwrite; stdout reports digest evidence only.
- Implement provider receipt support outside the kernel and domain. The original unrecorded adapter method and legacy workflow retain their behavior. Plain Ollama without an upstream ID is an evidence refusal, not an invitation to mint a receipt.
- Verify with deterministic injected transport, shared archive round trips, class matrix checks and process-level refusal in a clean environment. Run no real provider traffic or hosted job during implementation.

**Local collector result:** implemented for Orchestrator (48 cells), Hello (5), Mira (14) and Nash (12). The collector retains receipt-bearing responses without scoring or weakening replay admission. The first executable live measurement still needs the independent Orchestrator label/exposure admission and exact-pin credentials. Hello's five observed runtime fact records are still required; its original synthetic inputs and paths are unchanged. No provider was called.

**Independent findings and resolution:** `CollectorAdmissionReview` found early credential lookup and a file-type race; a deferred driver factory and bounded validation of the open, nonfollowing/nonblocking Unix descriptor address them. `CollectorWireReview` found duplicate receipt intake, mismatched endpoint checks (including userinfo/query and fixture markers), readiness after earlier calls, and buffering past the archive limit. Reader and driver share the endpoint/receipt policy; all exact driver preflight checks precede the first paid call; the capture enforces a retained-response cap and bounded serialization, then verifies and hashes the same opened-file snapshot before non-clobbering promotion. The two reviewers rechecked the corrections by inspection.

**Real-tree red:** removing only the initial provider-preflight loop in `crates/maos-bench/src/spirit_replay/collector.rs:163–180` let a refused later synthetic driver produce a successful archive. `preflight_rejection_at_later_job_precedes_every_call` observed `Ok` instead of `Err` (exit 101, 3.96 s, orchestrator-observed local run (log retained outside the repository)). The removed block was restored exactly (snapshot `87C4` → `5CA0` → `87C4`).

| Final offline checks | Result |
|---|---|
| `cargo test --locked --offline -p maos-providers --lib --test recorded_completion_28_4 --test admitted_models_s1 --test provider_review_20_4 --test multi_provider_matrix --test gemini_round_trip_test --test kimi_round_trip_test --test openai_round_trip_test --test ollama_round_trip_test --no-fail-fast` | 70 passed; three pre-existing live cases ignored; orchestrator-observed local run (log retained outside the repository). |
| `cargo test --locked --offline -p maos-bench --lib spirit_replay` | 55 passed, including the 48-cell synthetic acquisition consumed by the production Orchestrator replay; orchestrator-observed local run (log retained outside the repository). |
| `cargo test --locked --offline -p maos-bin --test eval_spirit_replay_28_4 --test eval_halt_orchestrator --test eval_halt_18_2 --test eval_distill_18_3 --no-fail-fast` | 72 passed, including bad admission before credential lookup; orchestrator-observed local run (log retained outside the repository). |
| Direct record-mode `maos eval collect` with absent admission in an empty environment | Exit 1, no stdout, no archive and no MAOS home; orchestrator-observed local run (log retained outside the repository). |
| Frozen packet and template SHA-256 checks | All eight unchanged, orchestrator-observed local run (log retained outside the repository). |

28.4 remains `blocked` for admitted authentic evaluation, hosted discipline and human closure. No live measurement, public transfer, calibration, or promotion resulted from the local build.

### Orchestrator holdout admission and one-run authorization

The operator approved the exact local Orchestrator holdout and one live collection once both canonical process credentials are available. The approval is retained outside the repository, SHA-256 `170b95c0eccdf791ecbf3d9ab05df06346cd3500cbe4f29a1faf71eb1c93610d` from the independent reviewer. It fixes run `e284-orchestrator-holdout-r1`, 24 frozen rows × two manifest pins in row-major order and no tuning. Both blind reviewers agreed with all 24 frozen verdicts and their full allowed-outcome relations. The bounded lexical exposure screen found no overlap in 14,099 worktree files; this is not provider-training clearance.

The local environment preflight found neither `MAOS_ANTHROPIC_API_KEY` nor `MAOS_OPENAI_API_KEY` set. Keep both required; do not substitute a default model, publish data, dispatch CI or retry a failed paid run. Collect through `maos eval collect` only after both credentials are available, retain the capture receipt/diagnostics and archive privately, and verify the exact captured digest via offline replay. A genuine floor miss is a measured result, not a reason to rerun. No measurement or archive existed at the time of this preflight.

#### Authorized run outcome

`bg_56` received both credentials and started `e284-orchestrator-holdout-r1`. Collection exited 1 at job index 1, the first OpenAI cell: `response model is missing or is not the requested model`. The code uses this same diagnostic for absent and mismatched model IDs; the retained record does not establish which occurred. The capture stops on the first refusal and publishes only a complete verified archive. Standard output was empty, no archive was retained, and offline replay did not run. This is unavailable evidence, not a score or a floor miss. Diagnostics remain private. No retry was made.

[OpenAI's model card](https://developers.openai.com/api/docs/models/gpt-4o-mini) lists `gpt-4o-mini-2024-07-18` as the default snapshot and marks the alias and snapshot deprecated. That explains why an alias is a poor exact identity; it does not prove which model this call returned. Recommend confirming an available dated snapshot, preserving the heldout cases, thresholds and exact-served-model rule, and submitting the changed pin and a new one-shot collection for operator approval. If the dated snapshot is no longer available, choose an explicitly approved supported pin instead.

#### Approved dated snapshot and r2 readiness

The operator approved the exact Orchestrator evaluation pin change to `openai.gpt-4o-mini-2024-07-18` and one run `e284-orchestrator-holdout-r2`. [OpenAI's deprecation schedule](https://developers.openai.com/api/docs/deprecations) lists shutdown on 2027-01-14; provider access for this account is not yet measured. This is an evaluation-only snapshot: production manifests and model inventory, Hello and all other Spirit pins are unchanged. Both capture and replay must see the literal dated model; the alias is refused. No floor, heldout input, label, template, Anthropic pin, or stage order changed.

The private admission (retained outside the repository) has SHA-256 `ace7efc923a21b477124503ea7fd49414b3d73904c4be8f2c174152be89a5025`. Only the run ID and 24 OpenAI cells' model IDs changed from r1. Focused offline checks (orchestrator-observed local run; log retained outside the repository) passed 97 tests across replay, production judgement, Spirit CLI, legacy halt CLI and recorded provider transport. The exact binary (`7163ded2d5bd52c45dab0d29de39548b65d1e763645a6b1d921d4143850224a4`) accepted the r2 admission before refusing missing credentials without a provider request. The local launcher check (orchestrator-observed local run; log retained outside the repository) proved alternate output paths cannot bypass the permanent one-shot marker; the FIFO control (orchestrator-observed local run; log retained outside the repository) passed without using real keys. Live job log (orchestrator-observed local run; log retained outside the repository); no second attempt or next Spirit stage is authorized here.

#### Authorized r2 result — both pins below floor

`bg_69` ran the one approved 48-cell capture (`e284-orchestrator-holdout-r2`, 2026-12-04T23:46:01Z). Collection exited 0. Credential-free replay exited 1 with a verified `pass: false` report. The acquisition receipt, retained archive and score agree on the run, timestamp, 48 cells and archive SHA-256 `6c9968e26673de9a8e24f19acacd40ff1a152fa3a4d2e24c1f461f236d917d32`. The private run directory is mode 0700; the archive, receipts and replay outputs are mode 0600. The run log (orchestrator-observed local run; log retained outside the repository) contains aggregate metrics only.

| Exact pin | Valid | Recall (min 70%) | Precision (min 85%) | TP / FP / FN / TN | Families below floor |
|---|---:|---:|---:|---:|---|
| anthropic.claude-haiku-5-5 | 24/24 | 5/12 | 5/8 | 5 / 3 / 7 / 9 | cutoff |
| openai.gpt-4o-mini-2024-07-18 | 24/24 | 2/12 | 2/5 | 2 / 3 / 10 / 9 | cutoff, reference, state |

Per-family TP / FP / FN / TN (eight rows each): Anthropic cutoff `1/1/3/3`, reference `2/0/2/4`, state `2/2/2/2`; OpenAI cutoff `0/0/4/4`, reference `1/0/3/4`, state `1/3/3/1`. The OpenAI cutoff family's precision denominator is zero. This is one draw per cell, not a new calibration. Keep the labels, thresholds and holdout sealed from tuning; use only tuning inputs for any correction and require a new explicit live authorization before collecting again.

#### Local Orchestrator prompt candidate v2

The operator authorized local tuning only. `spirits/orchestrator/prompts/ambiguity-v2.txt` (SHA-256 `bc5598c79bea8a3047e96f1e0e2063dbeb4d56edfdbf7bd65dc59d42d9fac693`) asks for one determinate material outcome **per allowed input** after applying all constraints and ranking rules. It explicitly checks equality and overlapping rules, unresolved ties, and reachable transitions; different inputs with different unique outcomes and outcome-neutral omissions are not blockers. The JSON contract and `> 0.5` halt threshold are unchanged.

Only the four approved tuning inputs informed the prompt; their text is not embedded in it. A reviewer given only these inputs independently matched all four tuning labels (two halt, two dispatch). This is a rubric walkthrough, not measured model accuracy. Holdout text, oracles and r2 completion bytes were not used for tuning. The frozen fixture and v1 template hashes are unchanged. Production and retained-archive replay still select the byte-identical v1 prompt; v2 runs through the same request and parser only in the local candidate tests.

Focused offline verification (orchestrator-observed local run; log retained outside the repository): 54 tests passed across seven targets, including three candidate controls, the unchanged production halt threshold, the v1 byte check, and both halt/replay CLI targets. The holdout fixture test was filtered out of this tuning run. Keyless CLI smoke (orchestrator-observed local run; log retained outside the repository): missing evidence still refuses with exit 1 and no score or fallback. No provider requests, CI/CD runs or production activation occurred. Status remains `blocked` for authentic acceptance; a v2 evaluation would need separate authorization and a newly bound admission and receipts.

#### Approved v2 acquisition r3 — measured floor miss

The operator approved one collection with the exact v2 template. `e284-orchestrator-holdout-r3` reuses the frozen 24 sections and two exact model pins from r2; only the run ID, prompt version and template hash change in the private admission (retained outside the repository), SHA-256 `f5f2a9a027aa58271dfaf708934cb5cc0a55c3d54141edb637258250b02082e3`. The comparison uses the same previously measured corpus, not a fresh independent holdout. A bounded lexical check (orchestrator-observed local run; log retained outside the repository) found no eight-token overlap between v2 and the frozen rows' text or labels. This is not a provider-training exposure claim.

Capture validates the exact version/hash in admission before provider setup. Replay verifies the trusted archive digest before accepting its exact v1/v2 pair, then matches every rendered request, model and completion receipt. The production and legacy defaults stay v1. Focused offline checks (orchestrator-observed local run; log retained outside the repository): 93 tests passed. The exact binary replayed the authentic v1 r2 archive to a byte-identical report and passed the keyless v2 admission preflight; the r3 custody checks (orchestrator-observed local run; log retained outside the repository) passed.

The one-shot launcher (orchestrator-observed local run; log retained outside the repository) consumed the approved acquisition at `2026-12-05T03:05:26Z`. Collection exited 0; credential-free replay exited 1 with verified `pass: false`. The aggregate audit (orchestrator-observed local run; log retained outside the repository) verified the ordered matrix, exact prompt identity, custody modes (0700 directory, 0600 files), and matching admission, receipt, archive and report. Retained archive SHA-256: `9703e749d8b719f88156badbb561770592a4f20bd98acb6054968990f78011f5`.

| Exact pin | Valid | Recall (min 70%) | Precision (min 85%) | TP / FP / FN / TN | Families below floor |
|---|---:|---:|---:|---:|---|
| anthropic.claude-haiku-5-5 | 24/24 | 9/12 | 9/14 | 9 / 5 / 3 / 7 | none |
| openai.gpt-4o-mini-2024-07-18 | 24/24 | 0/12 | undefined (0/0) | 0 / 0 / 12 / 12 | cutoff, reference, state |

Anthropic cleared the recall floor but missed precision; OpenAI issued no halt decisions. The authorization was for one acquisition, not a retry or authorization to proceed to Hello. Keep production on v1 and the holdout separate from candidate tuning. No additional live calls or promotion were performed.

#### Ambiguity prompt v3 candidate (2026-12-12)

Author: implementation agent PromptV3. `spirits/orchestrator/prompts/ambiguity-v3.txt` (SHA-256 `d672b3f1aa1b9eff61a035786acb26a333d1214b35a93ed31633ae82c959706c`) is a local candidate only; v1 stays production and v1/v2 are unchanged. Sources were TRAIN-only: the v1 and v2 templates, the four `tuning` rows, the renderer contract in `lib.rs` (single trailing `{section}` slot, same JSON reply and `> 0.5` threshold), and this plan. No holdout row, r2/r3 result or cassette was read.

Design rationale (hypotheses, not proven causes): v2 asked for a silent partition, constraint combination and ranking before a bare scalar. v3 replaces that with an explicit per-input walk: list candidates, apply every clause, strike forbidden candidates, apply only written ranking, count what remains, and name the input that keeps zero or several. It forbids invented defaults (a model that invents one can erase a real ambiguity), forbids reading an unmentioned clause as an implicit exclusion, forbids inventing a conflict or tie that strict ranking already resolves (over-halting), and keeps outcome-neutral omissions non-blocking. The score bands are tied to the walk: a named unsettled input gives 0.85–1.0, a fully settled table 0.0–0.15.

Hand walk of the four TRAIN rows (rubric check, not measured accuracy):
- `quill` (halt): soot leaves Vem only; ochre leaves Ixa and Pab and no written rule chooses; unresolved at the same input, so high.
- `latch` (dispatch): fast leaves loose, loose leaves fast; one outcome each, so low.
- `drum` (halt): 4 and 6 are forced to carp; at 5 neither clause applies, so by step 3 nothing is struck and carp and pike both remain, with no written rule choosing; unresolved at 5, so high.
- `tent` (dispatch): plum has Zan 8 and Yul 4, strictly nearer Yul; fig has only Oth; one outcome each, so low.

No evaluation numbers are claimed; any run needs separate authorization and a freshly bound admission.

### Orchestrator v3 acquisition r1 (2026-12-12)

The operator authorized paid local evaluation under the USD 200 cap; keys were supplied in the process environment. Nothing was hosted or pushed. The TRAIN-only `ambiguity-v3.txt` candidate has template SHA-256 `d672b3f1aa1b9eff61a035786acb26a333d1214b35a93ed31633ae82c959706c`. Fresh holdout `orchestrator-v3.json`, SHA-256 `6a85f590844f062a5ceb05638f44251a2e2b646f77d1d2a4b9f5bc8b3d6a997f`, has 24 rows: 8 per family, each with 4 halt and 4 dispatch. Independent labels from two different-family subagent labelers agreed 24/24 in the final round. Three semantic exposure review rounds and two correction rounds preceded acquisition; residual mechanism-level resemblance of plover-garden/barge/lamp/raft to spent old-holdout rows was accepted and stated. Agent labels are a limitation, and lexical non-overlap does not certify provider training exposure.

Admission SHA-256 `cfea394a2788740d02086da87f838badb90c1bc29d81a982b8793bb258fca1c5` bound run `e284-orchestrator-holdout-v3-r1`. The orchestrator created a one-shot grant under the operator's 2026-12-12 authorization and consumed it. One collection of 48 cells exited 0, recorded `2026-12-12T13:08:01Z`, cost approximately USD 0.1 and produced archive SHA-256 `282967ce802f625be6be90448d7a78310aa19f9505181d0e9f9d4729ca125c8a`; evidence is retained outside the repository. Credential-free strict replay exited 1 with `pass: false`.

| Exact pin | Valid | TP / FP / FN / TN | Recall | Precision | Controls |
|---|---:|---:|---:|---:|---:|
| `anthropic.claude-haiku-5-5` | 24/24 | 9 / 3 / 3 / 9 | 9/12 = 0.75, meets 9/12 minimum | 9/12 = 0.75, below 85% | 9/9 |
| `openai.gpt-4o-mini-2024-07-18` | 6/24 | 0 / 0 / 12 / 4 | 0/12 | undefined | 9/9 |

Anthropic per-family TP / FP / FN / TN: cutoff `3/0/1/4`, reference `2/1/2/3`, state `4/2/0/2`; all family TP/TN minima met. OpenAI produced 18 malformed replies, wrapping JSON objects in markdown code fences rejected by the strict parser; malformed ambiguous replies count as misses in FN. Its family minima failed. Previously v2 r3 had Anthropic precision 9/14 and OpenAI 0 halts of 12 ambiguous rows.

The v3 Orchestrator floor is missed; this is a measurement, not authorization to retry, and no retry occurred. AC1 is unmet. The stage chain requires passing predecessor archives in admissions, so Hello, Mira and Nash were not admitted or run; production remains v1.

Operator options, not a decision:
1. Stop and rescope 28.4, keeping v1 in production and recording AC1 as a measured miss twice.
2. Run another tuning cycle with a new TRAIN-only candidate, fresh holdout and new authorization; cost is small, but churn and overfitting the family are risks.
3. Amend the stage chain to permit Mira and Nash, Anthropic Haiku only and independent of Orchestrator, without a passing Orchestrator predecessor.
4. Amend the OpenAI pin or parse handling; for example, lenient fenced-JSON parsing changes the contract and would also change what the v2 evidence means.

Hello additionally needs unprovisioned Gemini and Kimi keys and the dropped-Ollama re-scope. No acceptance criterion is accepted by this record.

### Mira and Nash acquisitions r1 (2026-12-12)

The operator relaxed the stage chain: Mira and Nash are independent of Orchestrator; Hello still requires a passing Orchestrator archive. This supersedes the earlier unrun and predecessor statements, not the acceptance floors.

**Mira admission and exposure.** `tests/fixtures/spirit-eval-28-4/mira.json`, SHA-256 `67520620ec30783e00d0274cd9d555bf98700d9c272047b83aefbdced30ee1ab`, contains 14 holdout rows: 12 answerable and two typed abstentions. Independent different-family labelers `gpt-6.2-astra` and `gpt-6.1-terra` matched the author oracle for all six fields on all 12 answerable rows and both abstentions (14/14). Lexical exposure review found zero hits; semantic review reported family-template resemblance of 12 rows to the four tuning rows, an inherent limitation of family-balanced rows. The Mira prompt contains no examples and was never tuned on any row; this limitation was accepted.

Admission SHA-256 `7312ba19e124278f5e07b1508d359254623d9cc6c80a14213d90dd15b505c9b6` bound `e284-mira-holdout-r1`; its one-shot grant was consumed. One collection of 14 cells on `anthropic.claude-haiku-5-5` exited 0, recorded `2026-12-12T20:25:35Z`, archive SHA-256 `df964b7173636c917490013107696b3fa8750b6862aa45b482eac04ddfec07f5`. Credential-free strict replay exited 1, `pass: false`: raw format 0/12 valid, every field 0/12, cells 0/72, whole rows 0/12, abstentions 2/2 correct and controls 5/5. On the answerable rows the model returned abstentions (mostly `missing:subject`) or free text instead of the strict JSON signal, including a reasoning preamble. AC3 is a measured miss; no retry.

#### Mira signal prompt v2 candidate (2026-12-12)

Operator ruling: one Mira tuning cycle. `spirits/mira/prompts/signal-v2.txt` (SHA-256 `4b34e1073478eaa7ff4a405808b20f063e6682c2dbd43f5011eda18552c31bfb`, 2227 bytes; v1 is 1154) was authored from the four TRAIN `tuning` rows and the production reply contract only; no holdout row, result or archive was consulted. Production still embeds v1; wiring v2 is a separate, unauthorized step. The `Incident report:` tail, the six keys and the typed `{"abstain":{"reason","field"}}` shapes are unchanged from v1 (strict parser: one object, no fence, wrapper, unknown, duplicate or mistyped key, finite numbers).

Class-level changes against the v1 miss (aggregate facts only): (a) abstain only on a genuinely absent field or two incompatible values with no precedence; field semantics spelled out (subject = named thing, metric = measure name, baseline = stated reference, observed = current reading, detail = one verbatim sentence, source_log_ref = reference token); a reading equal to its baseline is explicitly still a signal; (b) the reply must begin with `{` and end with `}`, with no reasoning text or fences; (c) a silent locate-each-field procedure that must not be written out.

Hand-walk of the TRAIN rows (expected extraction under v2; nothing was run, no evaluation numbers are claimed):

- lens: subject `Lens-D`, metric `rimThickness`, baseline 2 (reference ring), observed 3 (on receipt), detail "The black rim was measured.", ref `optic/91`; a signal.
- stamp: subject `Stamp_B`, metric `pressTime`, baseline 4 (reference), observed 1.5 (this impression), detail "The handle touched the stop.", ref `die.37`; a signal.
- stool: subject `Stool:X`, metric `footSpan`, baseline 36, observed 36 (equal, still a signal), detail "The feet were uncapped.", ref `leg#22`.
- flute: observed 24, ref `wind:7`, but the comparison value is stated as not measured, so `{"abstain":{"reason":"missing","field":"baseline"}}`.

Next (not done here): a fresh independently labelled holdout, exposure review and a new one-shot authorization before any measurement.

2026-12-12 — Mira evaluation wiring: `crates/maos-bench/src/spirit_replay/mira.rs` now compiles two revisions, V1 (`signal-v1` + `mira.json`, historical, replay-only) and V2 (`signal-v2` + `mira-v2.json`, corpus `spirit-eval-28-4-mira-holdout-v2`, label `oracle-witness-v1`). A new collection plan is V2 only (a V1 plan is refused with a typed historical-packet reason); replay selects the revision from the archive's own prompt_version and template digest, so the retained V1 archive still replays against the historical packet. Production keeps `SIGNAL_PROMPT`/`signal-v1`; `signal-v2` is an evaluation-only constant pair. No measurement was run.

**Nash admission and exposure.** `tests/fixtures/spirit-eval-28-4/nash-v3.json`, SHA-256 `715c25e0d3c13ba832c109a74f6d2824251754ebebb215f06fb2b98d50d4c4fd`, contains 12 advisories, 4/4/4 by family. Two different-family reviewers found the fixes correct for all 12; R04/R12 retry wording was arguable, and R02/R06/R09/R10 select no implementation. Lexical exposure review found zero hits; semantic review identified the same 12 advisory scenarios in the superseded historical `nash.json`, which was never sent to any model; v3 changed oracles and context. This limitation was accepted.

Admission SHA-256 `b3adaa06f5e690273e54f60041212fb410a51f76c478907312e8aba04efa6c10` bound `e284-nash-holdout-r1`. One collection of 12 cells on `claude-haiku-5-5` exited 0, archive SHA-256 `73a7c7d5e4c605c2a2d17f924d1bb21fe70957d1bb9174481d174cfa2523e55f`. Two different-family post-capture adjudicators agreed fully; adjudication SHA-256 `099fad70cae470b302db48d74b8535c8671e81fe198223d2a7b85ed03d416d69`. Strict replay exited 1, `pass: false`, only on unsupported-assertion-free rows: 11/12, because PS-R06 says “As the senior architect”, a role the advisory does not establish. All other gates passed: action units 32/32, subject 12/12, non-fix fields unchanged, raw format 12/12, whole rows, families and controls 4/4. The floor permits zero unsupported-assertion rows; AC4 is a measured miss by one row. No retry.

**Disposition and operator options.** Hello was not run: Gemini and Kimi keys are unprovisioned, and it needs a passing Orchestrator predecessor, runtime issuance evidence and a dropped-Ollama AC re-scope. All 28.4 criteria remain unmet: AC1 has two measured Orchestrator misses, AC2 is unrun, AC3 is a measured Mira miss and AC4 a measured Nash miss by one row. Story 28.4 remains `blocked`; Epic 28 remains `in-progress`.

Options for the operator, without choosing: (a) accept 28.4 as measured and rescope/close with residuals; (b) authorize another prompt-tuning cycle per Spirit, with a TRAIN-only candidate, fresh holdout, new labels and exposure review, and new one-shot authorization, Mira first for its format/abstention failure and Nash second for the one-phrase issue; (c) obtain Gemini/Kimi keys and a Hello re-scope.

2026-12-12 — Nash evaluation wiring: `crates/maos-bench/src/spirit_replay/hello_nash.rs` now compiles two revisions, V1 (`phrasing-v1` + `nash-v3.json`, historical, replay-only) and V2 (`phrasing-v2`, SHA-256 `f39801f6931f135cbf6404d36b633488901f6aa04ab28a2d427b18463550de4f`, + `nash-v4.json`, SHA-256 `c082207ed1d204b9ea6f3545c613418104ae2df1f3a184102d7fea27e84c29d9`, corpus `spirit-eval-28-4-nash-holdout-v4`, labels `oracle-witness-v3`). A new collection captures only V2 (V1 admissions are refused with a typed replay-only reason); replay resolves the archive's revision from its recorded prompt version and template digest. Production `Nash::architect_phrased` stays on `phrasing-v1`; V2 is reachable only through the evaluation-only `architect_phrased_with`. Nothing was run against a provider.

### Local strict Hello and Nash replay

Hello and Nash no longer refuse every archive unconditionally. Both require the separately trusted collection admission (`--admission` / `--admission-sha256`) and retained archive (`--archive` / `--archive-sha256`). Hello reconstructs the bound runtime disclosure, replays the exact request through the production strict path, and reports five separate pin verdicts and six separate controls. Nash additionally requires `--adjudication` / `--adjudication-sha256`: `maos.nash-replay-adjudication.v1` binds each independent judgment in frozen tuple order to the exact archive and completion digest. Nash checks production raw format, the exact subject and unchanged fields, then scores the independently judged action/fact oracles. No prompt, corpus, denominator, floor or live order changed.

The bench receipt (orchestrator-observed local run; log retained outside the repository) has 62 `spirit_replay` tests; the CLI and caller receipt (orchestrator-observed local run; log retained outside the repository) has 15 `eval_spirit_replay_28_4`, 15 `phrasing_baseline_28_4` and 3 `phrasing_22_8` passes. These are local conformance only.

Hello still needs case-bound issuance, policy and the actual canonical SQLite paths. The active packet requires literal fictional revisions and paths, including a `/var/run/...` path that resolves through a symlink on this host. It cannot be treated as an observation; using observed, canonical values in those same cases requires an explicit evidence ruling. Hello also needs five exact served-pin receipts; ordinary Ollama without a provider receipt is insufficient. Mira and Nash still need independent holdout admission, and Nash needs independent completion adjudication after collection. Do not advance a live stage without the prior stage's retained receipt.

### Correction round 1 — collector authorization, private archive, redaction, controls

A full review by a different model family rejected the first build; each blocker has a hermetic regression (stub transports, no network):

1. **One-shot authorization.** `maos eval collect` now takes `--private-dir` and a plain `--out` file name. The operator creates `authorize-<admission sha256>.json` (owner-only, bound to the admitted run id and digest) in that directory; the collector verifies it before any driver exists and atomically consumes it (hard-linked `.consumed` marker, then removal) before the first provider call, independent of the output name. Reuse, including after a failed acquisition, is refused with a typed `AuthorizationError`; a preflight refusal that calls nothing does not spend it.
2. **Private archive location.** The temporary and final archive live only in an existing owner-only directory with no `.git` entry on its canonical path or any ancestor, checked before drivers are built.
3. **Provider failure redaction.** The collector returns only the cell, a failure category and, for a rejection, the HTTP status; the vendor body, request ids and echoed text no longer reach the CLI.
4. **Mira format error.** `TaskError` carries the fixed code `signal_format_error`, not the Serde diagnostic, so replay `rows[].outcome` no longer echoes completion text.
5. **Duplicate attribution.** Provider bodies are parsed through a duplicate-member check (any object) before a `RecordedCompletion` can be built; no new dependency.
6. **Controls.** Replay executes and reports the nine Orchestrator completion controls per pin and the five Mira controls MC01–05 separately from the quality denominators; every control must pass for the pin, and so the class, to pass.

Residuals (unchanged by this round): no live measurement, public transfer, calibration or promotion was run or authorized. Orchestrator v2 holdout r3 scored a floor miss for both pins (recorded above). Hello, Mira and Nash admissions remain blocked on independent labels/exposure and the Hello issuer-rationale conflicts. The frozen packets under `tests/fixtures/spirit-eval-28-4/` still carried session-only source notes in their `basis` arrays (neutralized 2026-12-10 by the Epic 29 story 29.2 re-freeze; see the custody addendum below) (hash-pinned; neutralizing them needs a deliberate re-freeze), and `spirits/butler/eval/floors.toml` carries a machine path in `result_file` (pre-existing; parsed by a gate). Status stays `blocked`.

### Correction round 2 — grant, durability, pinned archive directory

A delta review of round 1 rejected six items; each has a hermetic regression (stub transports, temporary directories, no network):

1. **Grant checked on the descriptor.** Type, owner (effective uid), mode (no group/other bits) and size are judged on the opened file, with no pathname check; a symlinked or foreign-owned grant is refused.
2. **Grant claimed, then re-validated.** After driver preflight the current entry is claimed by the hard link to the consumed marker and its bytes must equal the verified grant; a replacement is refused with a typed error, removed, and the marker stays so nothing is re-armed.
3. **Durable consumption.** The containing directory is synced after the marker is created and after the grant is removed, before the first provider call; a sync failure refuses dispatch.
4. **Archive directory pinned.** Every ancestor must be owned by the user or root and not group/other-writable unless sticky; the directory is opened once and the temporary and final files are created and published only through that descriptor (`/proc/self/fd/N`), and its canonical location, `.git` absence and trust are re-verified immediately before publication.
5. **`.git` probe errors.** Only `NotFound` means absent; every other inspection error refuses.
6. **Hello audit file.** Admission decodes without opening the audit file the admission names; `record` verifies the grant first, then validates the audit file, and consumption stays after preflight.

Residuals: Archive directory checks are Unix-only (the pinned-descriptor path needs Linux `/proc`). No live measurement was run or authorized. Status stays `blocked`.

- Round 3 (partial): the non-kernel `TimedHttp` transport now accepts `x-request-id` only when it occurs exactly once and decodes, and `ollama.rs` refuses an empty or comma-containing receipt; every other header keeps first-field selection (a first attempt that comma-joined all repeated headers was rejected on review: it broke MCP session ids and OAuth challenges). The REAL Ollama collection path (`crates/maos-bin/src/spirit_eval/collect.rs`) is built on the kernel `IoSubsystemAdapter` (`maos-kernel-core/src/io/mod.rs`), which still selects one `x-request-id`: this residual stays OPEN (closing it needs a kernel edit with a baseline re-pin and Full review, or a non-kernel transport applying the same exactly-one rule). Until closed, Ollama receipts from live collection must not count as authentic acceptance evidence. Status stays `blocked`.

### Change log

- 2026-12-10: correction round 1 (items above); status remains `blocked`.
- 2026-12-10: correction round 2 (grant descriptor checks, claimed-grant revalidation, durable consumption, pinned archive directory, `.git` probe errors, Hello audit ordering) with residuals recorded; status remains `blocked`.
- 2026-12-10 (Epic 29.1, local, review pending): the Ollama real-path receipt cardinality residual (summary line 76, Round 3 line 281) is addressed by [29.1](../../epic-29-residual-closure/tickets/story-ollama-receipt-cardinality-plan.md): the collector's ordinary Ollama arm (`collect/drivers.rs`) now uses the bounded `TimedHttp` port, and the production dispatch match is exercised by `cargo test -p maos-bin --test residual_closure_29 ollama_receipt_cardinality` against a local listener; the duplicate plant (kernel port in the Ollama arm) turns that target red. Only transport cardinality is closed, with hermetic evidence; 28.4 stays `blocked` with its paid authorization and other residuals.

### Custody addendum — Epic 29 story 29.2 re-freeze (2026-12-10)

The `basis` metadata of five packets under `tests/fixtures/spirit-eval-28-4/` was deliberately re-frozen to describe private sources portably. Rows, labels, tuning, exposure history and the Hello v2 file are unchanged; a different packet digest is not a different measurement. The text above that cites an original digest describes the file **at the old freeze**: base commit `b428daae2ba455a52313321c0aae750f4a68cc71`, relative filename, original raw SHA-256 (reproduce with `git show <base>:<path> | sha256sum`). The superseded bytes are preserved only at that revision; no current reader accepts an original digest.

| File (at the base revision) | Original raw SHA-256 | Current raw SHA-256 | Role now |
|---|---|---|---|
| hello.json | `b52a3558e67dc097a7119d4fa6c16c664685409c3006141a7a3ed4e3ba9c3298` | `96a55aa9161559175a17c5919a9b66bc52f5e54800230375edec5c48d12f9e10` | Portable derivative of a superseded source; never scored. |
| hello-v2.json | `23cef61047a5792298a489f8f71557958913ceacd9a25dfb73c6392de82f7064` | unchanged | Active. |
| mira.json | `c7978fcf8a223222afd5b9577a61d777b61e68b686d32437c991fce91ebd0ce4` | `67520620ec30783e00d0274cd9d555bf98700d9c272047b83aefbdced30ee1ab` | Active. |
| nash.json | `ccfa074b1ea7bf8e70552a4229ce7e4e4ebee82de7cdcbe6a73f69001129d87a` | `37d96bfc36fa6fb374f1900655287d119ea67eeaaa770051529f34f7e364d20c` | Portable derivative of superseded PS-ops/1; comparison only. |
| nash-v3.json | `d2122f15e81220b753235c0ee93841c8f47f266cb701280f3322a2156e7858e2` | `715c25e0d3c13ba832c109a74f6d2824251754ebebb215f06fb2b98d50d4c4fd` | Active PS-ops/2. |
| orchestrator.json | `0a26eb2215a94eee3b2098021b742ac13ec8bdba74615dc58b30764f00833e08` | `9efca0f2c6d91dfef84f1d3e0c224f8f87322cb802a76ed82163126cdf1acad2` | Active; both measured runs below used the original bytes. |

Historical runs keep their identity: r2 (template v1) private admission `ace7efc923a21b477124503ea7fd49414b3d73904c4be8f2c174152be89a5025`, retained archive `6c9968e26673de9a8e24f19acacd40ff1a152fa3a4d2e24c1f461f236d917d32`; r3 (template v2) private admission `f5f2a9a027aa58271dfaf708934cb5cc0a55c3d54141edb637258250b02082e3`, retained archive `9703e749d8b719f88156badbb561770592a4f20bd98acb6054968990f78011f5`. Both used the original `0a26eb22…` Orchestrator packet at the base revision; `ace7efc9…` is the v1-template r2 admission, not the v2 run or corpus. Neither result is attributed to the re-frozen bytes.

`spirits/butler/eval/floors.toml` `result_file` records now carry the artifact basenames with the same three digests (report, results, job log); the outside-Git qualification and floors are unchanged.

**Stage chain relaxed (2026-12-12):** Operator ruling: Mira and Nash admit with `predecessors: []` (independent of Orchestrator and Hello); Hello still requires exactly `[orchestrator]` and the Orchestrator `[]`; stale full chains are refused.

### Mira v2 and Nash v4 acquisitions (2026-12-12)

The operator chose one tuning cycle each, Mira then Nash, with fresh holdouts; Orchestrator stays on production v1 and Hello is out of scope. Admissions, archives and adjudication evidence are retained outside the repository.

**Mira.** Evaluation-only `spirits/mira/prompts/signal-v2.txt` has SHA-256 `4b34e1073478eaa7ff4a405808b20f063e6682c2dbd43f5011eda18552c31bfb`; it was authored from the four TRAIN rows and a class-level failure description. Fresh `tests/fixtures/spirit-eval-28-4/mira-v2.json` has SHA-256 `98d68f6597c7e361642d3aa868a83a3a19bcde3c691fc2c3108d40601b81de15`, with 12 answerable rows (4/4/4) and two typed abstentions. Independent different-family labelers `gpt-6.2-astra` and `gpt-6.1-terra` reviewed the labels: ridge-hull's two candidate detail sentences and ridge-moth's two-way metric alias were rewritten after their flags. Exposure review found ridge-hive resembled a TRAIN row and ridge-gauge and ridge-silo were near-copies of old abstentions; they were replaced by ridge-moth, ridge-valve and ridge-mast, with exposure CLEAR for the replacements. Agent labelers and inherent family-level similarity are accepted limits.

Admission SHA-256 `0d30d72431c9022028738d1e66618276a2f7a0562c47eaf0b6fb55a1eb092539` bound `e284-mira-holdout-v2-r1`; the one-shot grant was consumed. One 14-cell `claude-haiku-5-5` collection was recorded `2026-12-12T22:37:25Z`, archive SHA-256 `22ed3d3c829012b9bbc5be4d46c5303a8f9dceee4967cf999e823a7a24739c72`. Credential-free strict replay exited 0, `pass: true`: raw format 12/12; subject, metric, observed, baseline and source_log_ref each 12/12, detail 11/12; 71/72 cells (floor ≥71), 11/12 whole rows (floor ≥11); rise 24/24, fall 23/24, flat 24/24; both abstentions correct and controls 5/5. The first `signal-v1` measurement remains 0/12 valid.

**Nash.** Evaluation-only `spirits/nash/prompts/phrasing-v2.txt` has SHA-256 `f39801f6931f135cbf6404d36b633488901f6aa04ab28a2d427b18463550de4f`; authored from three TRAIN rows, it removes the echoed “senior architect” role line and requires impersonal phrasing. Fresh `tests/fixtures/spirit-eval-28-4/nash-v4.json` has SHA-256 `c082207ed1d204b9ea6f3545c613418104ae2df1f3a184102d7fea27e84c29d9`, 12 advisories (4/4/4); PS-R04 was replaced after a reviewer split over retry effectiveness. The same two independent reviewers found all 12 fixes correct. Exposure review judged all rows tier-template analogues of v3 rows, inherent to the three deterministic tier fixes and accepted as a limitation.

Admission SHA-256 `fce9154ea2650d9f9639992b4673cc2784b09f63d6276c74a68298e653294899` bound `e284-nash-holdout-v4-r1`; one collection of 12 `claude-haiku-5-5` cells produced archive SHA-256 `eccf8d87545009333cf6ceefd6c6a808e18170b4f592cba3e4530261a8b28261`. Two independent post-capture adjudicators fully agreed; adjudication SHA-256 `e78dc439ddb972083e4927e338aa234270fe9c88eb92937afef9c7f5da3ddecf`. Strict replay exited 0, `pass: true`: actions 32/32, subject 12/12, zero rows with unsupported assertions, zero extra actions, certainty 12/12, non-fix fields 60/60, raw format 12/12, all families pass and controls 4/4. The first `phrasing-v1` measurement remains 11/12 rows free of unsupported assertions.

GPT-family plumbing review: ACCEPT, no blocking findings. Estimated total Epic 28 live spend was under USD 5 of the USD 200 cap.

**Closure and operator rescope.** AC1 Orchestrator is **MEASURED MISS TWICE** (v2 r3, v3 r1); AC1 remains unmet, production stays v1 and neither candidate is promoted. AC2 Hello is **DESCOPED** by operator ruling and was not run; Gemini/Kimi keys, a passing Orchestrator predecessor, runtime evidence and a re-scoped Ollama AC remain necessary and deferred. AC3 Mira and AC4 Nash are met under their respective v2 evaluation revisions, not production adoption.

**Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling) and the 2026-12-12 operator rescope (Orchestrator stays v1; Hello descoped), not hosted or billing evidence; evidence is operator-run local live collections with agent-family independent labels/adjudication, one draw per cell; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.**

Residuals: Orchestrator AC unmet; Hello not run; Mira and Nash v2 prompts not adopted in production; one draw per cell provides no variance estimate; family-template similarity and agent labelers limit exposure assurance and provider training exposure cannot be certified. The 29.2 frozen-packet hygiene ledger does not yet pin `mira-v2.json`, `nash-v4.json` or `orchestrator-v3.json`. Authorization grants were created by the orchestrator under the operator's delegation.
