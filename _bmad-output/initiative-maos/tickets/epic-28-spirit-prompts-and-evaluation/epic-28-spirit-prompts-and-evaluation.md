---
type: epic
title: "Spirit prompts and evaluation"
parent: initiative-maos
covers: [R6]
sources: [_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-28-spirit-prompts-and-evaluation.md, _bmad-output/initiative-maos/archive-v6/planning-artifacts/decisions-2026-11-15-spirit-quality.md, _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml]
companions: []
after: []
status: in-progress
risk: high
---

# Spirit prompts and evaluation

## Description
Version and hash-bind model-driven Spirit prompts and measure them using the ruled offline replay and repeated-live evaluation protocol.

## Outcome
Operators can judge prompt and model behavior against measured floors, with a Butler live pass before GA.

## Requirements
- R1 (parent R6; 28-1): families, held-out training, strict replay, k-repeat measurements, model comparison, calibrated floors and cost.
- R2 (parent R6; 28-2; NFR-Test-4, NFR-Onb-1): Butler's reference-model halt prompt and calibrated live evaluation.
- R3 (parent R6; 28-3; NFR-Aud-7): Researcher synthesis preserves hedges and records judge variance with five-metric evaluation.
- R4 (parent R6; 28-4; NFR-Test-4): Orchestrator model-driven ambiguity evaluation and calibrated halt floors.
- R5 (parent R6; 28-4): Hello prompt and per-provider golden evaluations with non-wildcard hash binding.
- R6 (parent R6; 28-4, D-28-4-02): evaluate Mira incident-to-signal extraction and Nash faithful phrasing as model-driven seams, preserving deterministic paths.

## Constraints
28.1 and 28.2 are GA preconditions; 28.3 is GA-recommended, not a GA gate; 28.4 is not GA. Paid dispatches require separate operator authorization. Calibration must not lower spec minima by assertion. Each acceptance criterion remains as recorded in its frozen original, not superseded by this summary.

**Build status (2026-12-10):** 28.1 done under local-evidence ruling; 28.2 done; 28.3 built; 28.4 blocked. This is not a GA gate satisfier; paid/live work is unauthorized. The following preflight is historical.

## Done when
- The protocol and filed prompt stories satisfy their approved scope and applicable hermetic exits; Butler's live evaluation meets calibrated floors before GA.
- 28.4 meets the approved per-Spirit criteria and exits below, subject to corpus admission and authentic evidence audit, then is accepted.
- Epic retrospective follows accepted scope and exits, not the 28.4 preflight.

## Boundaries
Exclude sampling-parameter determinism, provider structured-output modes, model-graded halt judge, NFR-Aud-8 corpus growth, and extra story keys. Observer, Architect and Reviewer lack model calls; Worker quality belongs to E26; Digest is inventory only. 28.4 starts after Butler closure and renewed preflight; historical Mira/Nash classification was superseded in the 41e9cd61 inventory.

## Preflight (Epic 26 outgoing)

- 26.1 delivers concurrent Worker fan-out and the fixture CLI `journey_fleet` exit; 26.2 adds crash reconciliation, 26.3 meters observable Worker egress usage, and 26.4 adds workspace quota. Worker is a CLI wrapper, not another model-driven prompt in 28.4; its fixture makes no provider call. These fleet witnesses do not establish Spirit prompt quality or live evaluation.
- 27.2's provider usage fixes establish canned-transport counting semantics, not billing reconciliation. 26.3 Worker spend remains unpriced until a daemon-configured model is bound; raw usage is priced at read time and must not be double-debited to 24.6 budgets. Guarded priced driver budgets are not a CLI egress enforcement claim. Paid evaluation still needs separate authorization and a cost ceiling.
- On this host signed-T3/XFS-quota live overlap, crash, egress and quota witnesses skip; release holds 10 and 20 remain open. The hermetic `cargo test -p maos-journey-test --test journey_fleet` passes with live legs skipping; [integrated verification](../epic-26-worker-fleet-w11/epic-26-worker-fleet-w11-retrospective.md#epic-summary-and-evidence-inventory) records the candidate, gates and baseline reds. Kernel: 22,919 tokei against the 23,000 alarm, 81 lines headroom; Epic 26 added zero.
- Readiness: **28.1 draft needs refinement/approval** for offline protocol corrections and final-tree proof; its plan requires independent GPT review and final-tree hosted discipline proof, and merge only after v1.1.0. **28.2 done**, no dispatch; its local-evidence closure is not new hosted or paid evidence. **28.3 draft needs refinement/approval** for no-spend evidence corrections; merge is after v1.1.0, and live acceptance requires separate authorization. **28.4 needs ruling**: Butler closure permits preflight, not activation; approve D-28-4-06–09 and per-Spirit criteria and enter approved exits here first. It is not a GA gate.
- Dispatch-ready list: send 28.1 and 28.3 drafts for refinement/approval and a no-spend build route, respecting their review and merge constraints; send 28.4 to the operator for the specified rulings and approved exits. No draft is ready for development by this preflight alone; do not dispatch live, hosted or paid work on its authority.

## References
- parent — _bmad-output/initiative-maos/initiative-maos.md, Requirements R6
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-28-spirit-prompts-and-evaluation.md
- ruling — _bmad-output/initiative-maos/archive-v6/planning-artifacts/decisions-2026-11-15-spirit-quality.md
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml

## Notes
- Exit: `cargo test -p xtask --test spirit_eval_protocol_28_1`.
- Exit: `cargo test -p butler --test halt_live_baseline_28_2`.
- Exit: `MAOS_INFERENCE_MODE=replay maos eval halt --class butler`.
- Exit: `cargo test -p researcher --test distill_live_baseline_28_3`.
- Exit: `MAOS_INFERENCE_MODE=replay maos eval distill --class researcher`.
- 28.4 approved local exits, recorded before activation; these are requirements, not reported results:
  - `env -u CI -u GITHUB_ACTIONS cargo test -p orchestrator --test ambiguity_baseline_28_4 --locked --offline`
  - `MAOS_INFERENCE_MODE=replay maos eval halt --class orchestrator`
  - `env -u CI -u GITHUB_ACTIONS cargo test -p maos-spirit-hello --test intro_baseline_28_4 --locked --offline`
  - `MAOS_INFERENCE_MODE=replay maos eval intro --class hello-spirit`
  - `env -u CI -u GITHUB_ACTIONS cargo test -p mira --test signal_baseline_28_4 --locked --offline`
  - `MAOS_INFERENCE_MODE=replay maos eval extract --class mira`
  - `env -u CI -u GITHUB_ACTIONS cargo test -p nash --test phrasing_baseline_28_4 --locked --offline`
  - `MAOS_INFERENCE_MODE=replay maos eval phrase --class nash`
- Source conflict: epic historical table says 28.2 review; current tracker and closure record say done.

## Paid-run readiness (authorized 2026-12-10, cap USD 200)

The operator authorizes local paid 28.3 AC5–AC7, including calibration and promotion, then 28.4 in Orchestrator → Hello → Mira → Nash order, with a total USD 200 ceiling. Earlier statements above and in the plans that all paid work is unauthorized are historical. This is not authorization to publish, push, merge, tag, release, dispatch hosted workflows, or fabricate hosted provenance. No credentials were supplied; no new measurement or acceptance is claimed.

### Operator rulings (2026-12-12)

- **R1 — 28.3 AC5 route:** Under the local-evidence ruling, five full local survey recordings and five judge passes over the fixed survey using `maos eval distill ... --judge-repeat 5`, with operator-supplied credentials, no hosted dispatch and no push, are accepted as the AC5/calibration/promotion evidence route. This is a route ruling, not a claim that recordings or acceptance exist. Before T5, calibration/archive tooling that currently demands hosted dispatch/run-attempt receipts needs a story-scoped adaptation for a typed `local-record` provenance class and retained process evidence; never invent hosted receipts. The earlier hosted-only blocker below is superseded by this ruling, not by an implemented adaptation.
- **R2 — 28.4 independence:** At least two subagents from different model families, neither from the author's family, are accepted as independent labelers and exposure reviewers. Record their identities and families, label sheets, disagreements and limits in the plan. Agent labelling is a stated limitation versus human labelling; no completed review is implied.
- **R3 — pricing and pins:** No local Ollama. Use the operator's Codex subscription with `gpt-6.1-luna` on the OpenAI side; substitute other available vendors where a pin is unavailable. **Consequences and open blockers:** MAOS provider drivers authenticate using API keys such as `MAOS_ANTHROPIC_API_KEY` and `MAOS_OPENAI_API_KEY`; a subscription login is not an API key and cannot be used by the existing drivers. The subscription model requires a NEW inference driver or adapter (scope not yet approved), admission of `gpt-6.1-luna` under 27.1 pin admission rules (it is not in the admitted model table), a price-book entry and re-freezing every packet and floor bound to old pins. The frozen Orchestrator two-pin set is `anthropic.claude-haiku-5-5` + `openai.gpt-4o-mini-2024-07-18`; the frozen Hello five-pin set is `anthropic.claude-haiku-5-5`, `ollama.llama3.1:8b`, `openai.gpt-4o-mini`, `gemini.gemini-3.5-flash-lite`, and `kimi.kimi-k3.1-pro`. Dropping Ollama changes Hello's frozen five-pin acceptance and requires an explicit re-scoped AC. No Anthropic or OpenAI API credentials exist in the environment on 2026-12-12; no paid run under this ruling has started. Never fabricate paid-run evidence from subagent or subscription output: strict replay requires authentic provider receipts. Earlier pin and Ollama instructions below describe the previous freeze, not authorization to bypass these blockers.

### Preconditions and operator actions

- Freeze and independently review the exact local candidate and outstanding 28.3 evidence/plant obligations; check the current corpus, seed controls, prompt/judge hashes, floor records, price book, executable and fresh output destinations offline. The current corrected tree is not the old public ref. The declined hosted workflow bundles journey recording and Butler passes before Researcher; do not dispatch it.
- Operator supplies credentials in the process environment, not in files or command arguments: export `MAOS_SECRETS_BACKEND=env`. Researcher survey **and** judge use `MAOS_ANTHROPIC_API_KEY` and `anthropic.claude-sonnet-5-5`. Orchestrator needs that key for `anthropic.claude-haiku-5-5` and `MAOS_OPENAI_API_KEY` for `openai.gpt-4o-mini-2024-07-18`. Mira and Nash use the Anthropic key and Haiku 5.5.
- Hello needs those Anthropic and OpenAI keys (`openai.gpt-4o-mini`, the alias, not the Orchestrator snapshot), `MAOS_GEMINI_API_KEY` for `gemini.gemini-3.5-flash-lite`, `MAOS_KIMI_API_KEY` for `kimi.kimi-k3.1-pro`, and explicit `MAOS_OLLAMA_URL` for `ollama.llama3.1:8b`. Ollama must return a genuine upstream request ID; plain Ollama without one is refused. Check eligibility without contacting providers; exact served identities and receipts remain runtime requirements.
- 28.4 admission requires independently labelled fresh holdouts, separate exposure/overlap review by a human or independent-family reviewer, exact frozen corpus/label/template hashes, ordered row/family/provider/model cells with no tuning rows, and separately trusted admission SHA-256. Record reviewer, label and exposure evidence, and predecessor archive digests. Each predecessor must have a retained passing archive and receipt before advancing; a floor miss is a measurement, not permission to proceed.
- Orchestrator v2 r3 reused the prior holdout: Haiku recall 9/12 but precision 9/14; OpenAI recall 0/12 and undefined precision. Both missed; production remains v1. Before any new Orchestrator acquisition: approved tuning using TRAIN only, a **fresh** independently labelled and exposure-reviewed holdout, supported frozen corpus/template binding, and a new one-shot admission. Agents can draft a v3 candidate from TRAIN and prepare a fresh holdout for independent labelling without spend; human/independent reviewers must label and review exposure, and the operator must approve tuning, admission and any needed refreeze/implementation changes. Existing v2 admission is consumed, and current compiled bindings do not automatically admit a new v3/holdout.
- Hello also needs independently verified case-bound issuer, policy, resolver and actual canonical SQLite audit paths for all five cases; resolve the documented fictional-value/path conflict by an explicit evidence ruling. Mira needs independently admitted 12 answerable plus two abstention cases; Nash needs 12 independently admitted advisories, deterministic-fix evidence and independent post-capture adjudication. Synthetic packets are not runtime evidence. Confirm the open Ollama receipt-cardinality hardening before Hello.

### Local sequence: 28.3

The CLI has `--judge-repeat`, **not** `--repeats` or `--judge-only`. From the trusted worktree root, with an already-built network-enabled `maos`, operator-provided environment and five distinct nonexistent output names:

```sh
i=1 # Set to 1, then 2, 3, 4, 5 in order, only after inspecting each result.
MAOS_INFERENCE_MODE=record MAOS_REPLAY_CASSETTE="researcher-live-$i.json" \
  maos eval distill --class researcher > "researcher-$i.stdout" 2> "researcher-$i.stderr"
```

Retain all five cassettes, sidecars, stdout/stderr, timestamps and independent execution evidence privately. Exit 1 with exactly one valid result line can be a numerical floor miss; exit 1 without a line is a refusal. Before proceeding, independently strict-replay and inspect **all** five full recordings and exact controls; any structural failure stops judge-only and calibration. A simple shell loop does not itself enforce this stop: the operator must run/check each iteration separately or use a fail-closed supervisor.

```sh
MAOS_INFERENCE_MODE=record MAOS_REPLAY_CASSETTE=researcher-judge-live.json \
  maos eval distill --class researcher --cassette researcher-live-1.json --judge-repeat 5 \
  > researcher-judge.stdout 2> researcher-judge.stderr
```

This produces five judge passes over the fixed first survey, not five more full runs. Retain its distinct judge cassette and result. **Acceptance blocker:** local recordings are feasible, but the approved AC5 and `eval-report` bound calibration/archive route require authentic hosted dispatch/run-attempt receipts. Local stdout, hashes or invented `workflow_dispatch` receipts cannot satisfy that contract; obtain an explicit acceptance/evidence-route ruling or approved tooling change before spending, calibration or promotion. Once a legitimate route exists, rederive the batch and judge agreement, calibrate each metric without lowering spec minima by assertion, archive both recordings and evidence, select the median live recording, install it beside the unchanged seed as `distill-corpus-v0.promoted.json`, explicitly replay it with `MAOS_INFERENCE_MODE=replay maos eval distill --class researcher --cassette <promoted>`, and complete the ruled re-pins and checks. Publication remains excluded.

### Local sequence: 28.4

For each class in order, after all preceding acceptance gates pass, the operator prepares an existing owner-only 0700 private directory outside every worktree and creates an owner-only `authorize-<admission-sha256>.json` there containing `{"schema":"maos.spirit-collection-authorization.v1","run_id":"<admitted-run-id>","admission_sha256":"<trusted-admission-sha256>"}`. Record the trusted admission SHA separately from the file, the authorization-file SHA and its custody. Use a fresh admission and authorization per acquisition; the collector consumes the authorization before the first call.

```sh
MAOS_INFERENCE_MODE=record maos eval collect --class <class> \
  --admission <reviewed-admission> --admission-sha256 <trusted-admission-sha256> \
  --private-dir <private-dir> --out <new-archive-name>
MAOS_INFERENCE_MODE=replay maos eval <verb> --class <class> \
  --archive <private-archive> --archive-sha256 <trusted-archive-sha256> <extra-flags>
```

Use `orchestrator`/`halt`, `hello-spirit`/`intro`, `mira`/`extract`, `nash`/`phrase`, respectively. Hello and Nash replay additionally require `--admission <reviewed-admission> --admission-sha256 <trusted-admission-sha256>`; Nash also requires `--adjudication <independent-adjudication> --adjudication-sha256 <trusted-adjudication-sha256>`. Retain private admissions, consumed markers, capture receipts, archives and replay reports; record each archive SHA independently for the next admission. No legacy halt recorder substitutes for `collect`.

### Cost envelope and stop rule

The price book `xtask/provider-pricing.toml` gives USD per million input/output tokens: Sonnet 2/10, Haiku 0.10/0.50 (≤100k prompt tier), OpenAI alias 0.15/0.60, Gemini 0.30/2.50, Kimi 2/10. The dated OpenAI snapshot and Ollama lack exact price-book entries: obtain operator-approved exact pricing and account for local Ollama cost before authorizing those stages; never silently price an unlisted pin as zero.

Planning-only upper scenarios below assume **at most 10,000 input tokens per request**, maximum output tokens, no retries and these book rates; verify rendered lengths/tokenization and actual provider pricing independently before spending. These are not hard worst-case bounds: input tokens, vendor billing and unpriced pins are not enforced by this estimate. Historical Researcher recording used 58 requests, max recorded prompt 588 bytes, 6,144 input and 1,662 output tokens (~$0.029), but used the retired template; current sizes can differ. One byte/token or other verified conservative tokenizer bound must cover each rendered request before applying the assumption.

| Stage | Request/count arithmetic, assumed upper scenario (USD) | Recommended sub-cap |
|---|---|---:|
| 28.3 | 145 survey × 256 output + 290 judge × 8 output; `(435×10,000×2 + (145×256+290×8)×10)/1,000,000 = $9.0944` | $100 |
| Orchestrator | 24 per pin × 64 output: `24×(10,000×0.10+64×0.50 + 10,000×0.15+64×0.60)/1,000,000 = $0.0617`; snapshot assumed alias rate, unverified | $30 |
| Hello | one each of four priced pins × 256 output: `(10,000×2.55+256×13.60)/1,000,000 = $0.0290`, **plus unpriced Ollama** | $30 |
| Mira | 14 Haiku × 400 output: `14×(10,000×0.10+400×0.50)/1,000,000 = $0.0168` | $20 |
| Nash | 12 Haiku × 300 output: `12×(10,000×0.10+300×0.50)/1,000,000 = $0.0138` | $20 |

Sub-caps total $200, not additional authorization. Confidence is low for prospective costs and none for an unconditional worst case; require provider-side spending limits or a verified pre-call upper bound covering the entire acquisition and remaining cap, including previously incurred charges. Stop before a stage if its bound exceeds its sub-cap or remaining total. Stop on any failure, refusal, missing receipt, structural defect, floor miss, budget breach or uncertain spend; no paid retries or smoke runs. One acquisition per authorization, including failed/partial acquisitions; a fresh admission and explicit operator decision are required for any later acquisition.

## Execution status (2026-12-12)

The operator authorized paid local evaluation, cap USD 200, with keys supplied in the process environment; nothing was hosted or pushed. Estimated total live spend was under USD 4, not invoice-verified. Story 28.3 is `done` under the local-evidence and local-record rulings; 28.4 remains `blocked`, and Epic 28 stays `in-progress`.

28.3's deterministic temperature-0 survey repeats constitute one effective independent draw, not independent variance evidence; calibration and promotion were completed under the local-record ruling. 28.4's Orchestrator v3 acquisition missed its floor; the operator relaxed the stage chain for Mira and Nash, which were measured but missed their gates. Hello was not run. Production remains v1. Evidence and limitations are recorded in the respective plans; further acquisitions require new authorization.

E28 closure decisions for the operator:

- **28.3 deterministic repeats:** accepted as one effective independent draw with explicit disclosure; no variance estimate or hosted authentication is claimed.
- **28.4:** accept as measured and rescope, or authorize per-Spirit TRAIN-only tuning with fresh holdouts, independent labels and exposure review, and new authorizations. The operator already relaxed the chain for Mira and Nash; Hello still needs a passing Orchestrator predecessor.
- **Hello pins:** resolve the dropped-Ollama re-scope; Gemini and Kimi keys are not provisioned.

- **28.3 T5 disposition:** Done under `local-record`, with the deterministic-repeat ruling accepting one effective draw. Calibrated floors are at spec minima; the promoted recording is committed beside the seed, and `distill_live_baseline_28_3` is green. Judge agreement was 145/145 across 29 findings × k=5. The report estimates about USD 0.36 for the five recordings. The first batch, run1, was superseded because its receipts bound an older HEAD and binary; run2 used candidate `2f42f56b536961e9bc756e15509e334442da49ac`. Estimated extra cost across both batches was under USD 3.
- **Updated 28.4:** The operator relaxed the chain for independent Mira and Nash acquisitions; Hello still needs a passing Orchestrator archive. Mira's one 14-cell acquisition had strict replay exit 1, `pass: false`: raw format 0/12, cells 0/72, whole rows 0/12, abstentions 2/2 and controls 5/5. Nash's one 12-cell acquisition had strict replay exit 1, `pass: false`, solely because one row asserted an unsupported senior-architect role (11/12 assertion-free); all other gates passed. Neither was retried. See the [28.4 plan](tickets/story-other-spirits-prompts-and-evals-plan.md#mira-and-nash-acquisitions-r1-2026-12-12) for admission, exposure and adjudication evidence.
- **28.4 disposition:** AC1 has two measured Orchestrator misses; AC2 Hello was not run; AC3 Mira and AC4 Nash are measured misses. All remain unmet, 28.4 remains `blocked`, and Epic 28 remains `in-progress`. Hello needs unprovisioned Gemini/Kimi keys, a passing Orchestrator archive, runtime issuance evidence and a dropped-Ollama AC re-scope.
- **Operator options, not a decision:** accept 28.4 as measured and rescope/close with residuals; or authorize a new TRAIN-only prompt-tuning cycle per Spirit with fresh holdout, new labels and exposure review, and new one-shot authorization, Mira first then Nash; or obtain Gemini/Kimi keys and a Hello re-scope.
