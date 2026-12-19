# Spirit evaluation protocol — how a prompt or a model is judged

One small, repeatable method (Story 28-1; operator ruling 2026-11-15, items 2, 4, 5): a labelled corpus split
into families, an offline replay in CI that a prompt change cannot pass without a live re-record, k live
repeats summarised with a mean and a Wilson interval, a reference-vs-candidate verdict, and floors that move
only from measurements. It reuses `maos eval halt|distill`; aggregation is offline (`xtask eval-report`).
`docs/research/nfr-onb-1-protocol.md` (the human cohort gate and its constants) is unchanged.

## 1. Corpus, families, hold-out

- **Corpus.** One JSONL file per class (Butler `spirits/butler/tests/fixtures/calendar-comms-v0.3.jsonl`, Orchestrator
  `…/halt-corpus-v0.1.jsonl`, Researcher `…/distill-corpus-v0.jsonl`); rows carry the label (`expected_halt`) and,
  for model-driven classes, the completion they replay. Corpora are SHA-pinned and are not edited by tuning.
- **Family** (derived, no corpus change; D-28-1-09 A): a halt row's family is the leading letters of its
  `scenario_id` (Butler: `cc`, `df`, `pb`, `tn`); a distill row's is its
  `control` (`clean` when null). `eval-report` prints the confusion matrix per family, so a regression names the
  scenario kind it came from.
- **Hold-out** (D-28-1-10 A): few-shot examples in a prompt come only from `<corpus>.train.jsonl`. Each class's baseline
  test (28-2 AC1, 28-3 AC1) refuses a train row whose `input` equals a test row's and a prompt file that contains a
  test row's input.

## 2. Replay binding and staleness

Offline replay is strict: every cassette entry carries the prompt's SHA-256 and length, and a drift refuses the run.
A class cassette is **stale** when (a) any entry's `prompt_sha256`/`prompt_len` differs from the current prompt, (b) its
`model_id` differs from the class's manifest pin (`provider.complete`), or (c) a GA class's cassette is not
`provenance: live-record`. A prompt change therefore turns CI red until a live re-record is promoted. Age is not a
correctness signal for a hash- and model-bound cassette: `cassette-age-gate` is unchanged (D-28-1-08 A).
The Orchestrator's hand-authored seed is an offline test fixture, not an exception to the model pin, a live run,
or evidence of provider accuracy or AC3. Offline replay verifies recorded behavior; it does not establish provider accuracy.
Scope (operator ruling D-28-1-R2 A, 2026-12-06): the no-seed-model-exemption rule applies to halt classes only. The model
pin is enforced for every halt class, whatever the cassette's provenance. The Researcher distill replay exempts a frozen
seed survey from the pin (`pinned: None`), so the hand-authored `provenance: seed` distill cassette replays offline; that
seed is offline fixture data, never live evidence, and the live-report provenance restrictions stay (a live report refuses
any non-`live-record` cassette).

## 3. The k-repeat live protocol

The on-demand `tier-2-rerecord` job (`journey-nightly.yml`; dispatch with `rerecord=true`) runs each class `repeats`
times (input, 1-10, default 5; D-28-1-02 A). Repeat *i* records `<cassette>.live.<i>.json` and appends its one stdout
line to `eval-results/<class>.results.jsonl`; exit 1 (a missed floor) is a measured result and the loop goes on. Then
`xtask eval-report --results … --repeats k --run-id <run>` writes `<class>.report.json`; the job uploads cassettes
and results together. A malformed completion no longer aborts a run: the row scores as **no halt** (what the shipped
Spirit does) and is listed in the line's `format_errors`; `format_error_rate` has floor 0 (D-28-1-05 A).
The line also carries `verdicts` (scenario id → halted).
Every repeat used as live evidence must have `live-record` provenance in its cassette, agreeing with its result line;
one live recording does not confer provenance on the rest. Halt repeats must use the same applicable calibrated
floors, and their reported scores, missed floors and pass values must agree with those floors. The halt aggregate
resolves the class's floors itself (the validated `spirits/<class>/eval/floors.toml` under `--root`, else the compiled
spec minima) and refuses result lines whose `floors` differ: a line cannot set the floors that gate its own aggregate.

For Researcher (28-3), dispatch also requires `include_researcher=true`. Retain the `refreshed-cassettes` workflow
artifact, including `j-researcher/` (repeat cassettes and verdict sidecars) and `eval-results/` (result lines,
`researcher.dispatch.jsonl`, and per-invocation stdout/stderr). For local reporting, supply `--results` and
`--dispatch` from `eval-results/`, plus the actual workflow `--run-id`, `--run-attempt` and requested `--repeats`.
For a downloaded upload outside the workspace, point `--cassettes` at its root and preserve `j-researcher/` and
`eval-results/`. Strict offline re-scoring verifies the full batch, replaying each recorded survey and judge against
the corpus and checking derived results and dispatch bindings rather than trusting reported metrics alone. Each full
repeat must be an independent recording, not a duplicated artifact or repeated survey content.

The fixed-survey judge-only measurement uses full repeat 1 and a distinct judge cassette; its
`eval-results/researcher.judge-only.json` and `researcher.judge-only.dispatch.json` receipt are separate from the
full-repeat results and dispatch. Retain both along with the survey and judge cassettes for calibration evidence;
the judge-only measurement is not another full repeat. Authentic retained workflow dispatch evidence is required:
self-authored JSON and matching hashes alone are not independent evidence that the workflow invocations occurred.

**Structural failure is fail-closed (D-28-3-R2 B, ruled 2026-12-06).** A structural failure (a malformed survey
completion, a drifted or refused run, an undetected control) in ANY repeat, not only the designated repeat 1, fails
the whole aggregate: `--structure-only` fails, the judge-only leg is skipped and nothing is calibrated. A numeric
floor miss is a measured result that may average out over the repeats; a structural failure never does. No paid
smoke run or re-dispatch is implied by this rule.

**`bound` is consistency, not authentication (D-28-3-R3 A, ruled 2026-12-06).** `evidence.class: "bound"` means the
batch is consistent with the receipts and digests it was given (run id, attempt, repeat count, commit, dispatch and
artifact digests). It does not authenticate those receipts as GitHub-origin evidence; offline tooling cannot, and the
report says so (`evidence.authenticated: false` and a `note`). At an authorized landing the acceptance checklist
(not code, and it needs network and repository access) is: from GitHub, compare the run's `event` (must be
`workflow_dispatch`), `head_sha` (equal to the receipts' `sha` and to the reviewed commit), `run_attempt` and
`conclusion` against the receipts; compare the retained artifact's id and digest against the uploaded
`refreshed-cassettes`; and archive that metadata with the evidence.

**Promoted Researcher recording (D-28-3-R1 B, ruled 2026-12-06).** The hand-authored seed cassette
`crates/maos-journey-test/cassettes/j-researcher/distill-corpus-v0.json` stays the default CI cassette and the
completion-planted controls source (offline fixture data, never live evidence). A promoted live recording is
committed beside it as `j-researcher/distill-corpus-v0.promoted.json` (`provenance: live-record`), never over it, and
is replayed only by an explicit `maos eval distill --class researcher --cassette <promoted>`, which prints numbers
only. The promoted recording is committed (2026-12-12): repeat 1 of the local-record batch
`local-20261212T202535Z` (`claude-sonnet-5-5`, v1 prompt; one effective independent draw, never hosted-authenticated),
with its `.promoted.verdicts.json` sidecar. Its name is a claim: it replays only when the floor record's archived judge
result (kept in the local evidence archive, outside git, under the workspace root) names its digest. The
retained 2026-11-15 live recording under `xtask/tests/fixtures/eval-report/` was recorded with the retired synthesis
template, so it is historical report evidence, not the promoted fixture.

### Local-record batches (operator ruling R1, 2026-12-12)

A Researcher batch may instead be recorded locally by the operator, with the operator's own credentials, no hosted dispatch and no push. `scripts/e28_local_record_researcher.sh` (run from the repository root with a built `maos`, an output directory that must not exist and k, default 5) runs k sequential full recordings (`maos eval distill --class researcher`, `MAOS_INFERENCE_MODE=record`, no retries; exit 1 is a measurement only with exactly one result line), then, with a built `xtask`, checks the set with `xtask eval-report --structure-only --provenance local-record` and only if all k repeats are structurally valid runs the judge-only leg (`--cassette <repeat 1> --judge-repeat k`). The report, `--calibrate` and `--require-archive` take `--provenance local-record` (default `hosted`) and apply the same checks as for a hosted batch: k, unique ordinals, the sha256 of every recording and result line, the no-duplicate-survey rule, replay-derived scores only, the judge-only receipt bound to designated repeat 1 and k, ordered judge replay and the promotion digest chain.

Each invocation writes a `maos.eval.dispatch/v1` receipt with `event: "local-record"` instead of `workflow_dispatch`; a hosted receipt is refused as local and the reverse, so batches cannot mix. Beyond the hosted fields a receipt retains the process evidence: argv, exit code, UTC start and end (invocations must not overlap and run in ordinal order), stdout and stderr files with their sha256, the sha256 of the `maos` binary, the git HEAD (40 hex), a `clean_worktree` flag and the host (`uname -srm`). All receipts of a batch, the judge-only receipt included, must agree on the binary, tree state and host. The run id names the local batch (`local-<UTC stamp>`), the attempt is 1. A batch recorded from a dirty worktree is reported with `clean_worktree: false` but calibrates and promotes nothing.

Reports carry `evidence.class: "local-record"`, `authenticated: false` and a note saying the evidence is operator-run and never authenticated as GitHub-origin. The limit is stated, not hidden: these are digests and process records the operator produced on their own machine, consistent with each other and with the replay, but nothing independent vouches for them or for the provider capture behind the recordings.

**Deterministic repeats (local-record only).** The survey requests use temperature 0, so a provider may answer all k repeats with byte-identical survey content. A local-record batch is accepted when either every repeat's ordered survey content is distinct (`evidence.deterministic_repeats: false`, `effective_independent_draws: k`) or all k repeats carry identical survey content and identical result lines apart from the recording's path and digest (`deterministic_repeats: true`, `effective_independent_draws: 1`, plus a `variance_note`). A partial duplicate (some identical, some different) stays refused as a possible copy, as does any duplicate in a hosted batch. Receipts must still be distinct per invocation (start time, stdout and stderr digests, ordinal, no overlap). The limit: a deterministic batch is one draw, so the variance across repeats cannot be estimated; its min, max, flip rate, majority and Wilson interval describe that one draw, a calibration from it records `effective_independent_draws: 1` and refuses any floor above the spec minimum (a margin that would rest on variance), and promotion still uses repeat 1. The judge's own variance is measured separately by `--judge-repeat`.

### 28.4 holdout acquisition

28.4 uses a separate, explicitly live command; the legacy `eval halt` and `eval distill` recorders do not collect these holdouts:

```sh
MAOS_INFERENCE_MODE=record maos eval collect --class orchestrator \
  --admission /private/review.json --admission-sha256 "$TRUSTED_ADMISSION_SHA256" \
  --private-dir /private/collect --out new.archive
```

`--private-dir` is an existing owner-only (0700) directory outside every git worktree (no ancestor has a `.git` entry); the collector writes its temporary and final archive only there, and `--out` is a plain file name inside it. Before each run the operator creates `authorize-<admission sha256>.json` in that directory: owner-only, `{"schema":"maos.spirit-collection-authorization.v1","run_id":…,"admission_sha256":…}` naming the admitted run id and the trusted digest. The collector verifies it before building any driver and atomically consumes it (a `.consumed` marker stays) before the first provider call, whatever the output name. A completed or failed acquisition cannot be repeated under the same admission; reuse is refused with a typed error until the operator authorizes a new run. A failed provider call reports only the cell, a failure category and the HTTP status, never the vendor body.

Use the independently reviewed `maos.spirit-collection-admission.v1` JSON. It names the `class`, `run_id`, `corpus_version`, `corpus_sha256`, `label_version`, `prompt_version`, `template_sha256`, `reviewer`, `label_evidence` and `exposure_evidence`. Its `cells` list contains every ordered `row_id`, `family`, `provider_id` and `model_id` (no tuning rows). `predecessors` is the exact preceding class list in Orchestrator → Hello → Mira → Nash order, each with a retained `archive_sha256`; it is empty for Orchestrator. The digest must be obtained from the trusted reviewer separately from the JSON. The collector checks correspondence to the frozen bytes and exact order; it cannot independently certify the reviewer's external attestations.

Hello also requires five ordered `hello` entries with `row_id`, `caller_id`, `session_id`, `policy_version`, `issued_provider`, `posture`, `halt_tags`, `tl_path`, and separate `issuer_evidence`, `policy_evidence` and `resolver_evidence` references. Its synthetic corpus is not runtime evidence. The Unix collector checks that the exact path names a readable SQLite audit file, not a symlink or a substitute path. Use the configured provider credentials through the environment; the collector does not start a Host or read the operator's keyring. Ollama requires an explicit `MAOS_OLLAMA_URL=http://127.0.0.1:11434` and a response with an upstream `x-request-id`; a plain response without an ID is refused. Exact served model IDs must match; aliases and inferred attribution do not count.

Successful collection creates a new `maos.spirit-replay-archive.v1` file, with one upstream receipt and the exact rendered request hash, length, routing and options per cell. Stdout is a receipt naming the admission and archive digests, not a score. No overwrite, fallback or retry occurs. On failure the requested final archive is not created; earlier provider calls in that batch can still have incurred cost. Keep the archive, its receipt and the admission out of public history. Replay of an Orchestrator or Mira archive also runs and reports its deterministic controls (nine completion controls per Orchestrator pin; MC01–MC05 for Mira) separately from the quality denominators; every control must pass for the class to pass.

Every replay report carries `applied`, the string `unrecorded:pre_s6_replay`: the v1 archive records the request side only (`max_tokens`, `temperature`, route, request digest), so what the provider applied (thinking state, effort, whether greedy decoding was honored) is not in the evidence. The recorded request `temperature` is what was asked, never a statement of what was applied, and no report treats it as a determinism claim. A completion cut off at `max_tokens` with no text is a recorded cell and scores as a wrong answer.

**Evaluations across the Anthropic API version change are not sampling-comparable.** The Anthropic driver sends `anthropic-version: 2026-10-21`, which removes `temperature`, `top_p` and `top_k` for every model. A judge or survey that requests temperature 0 is no longer sent that value: the request goes out with the vendor's documented default temperature of 1.0 (no numeric default for `top_p` or `top_k` is assumed), so the `judge_applied` of the recorded sidecar and of the result line (re-derived from the recording on replay) reports `greedy_applied: false` and the degradation `sampling_not_sent` for such a judge. An evaluation recorded before the change may differ from one recorded after it: the earlier driver put the requested `temperature` on the wire for Haiku 4.5, Opus 4.5, Opus 4.6 and Sonnet 4.6 (the exact and dated spellings of those ids), and sent none for the other ids, so only evaluations on those four models are known to have been sampled differently; compare an evaluation with another only when their `judge_applied` records agree. Archives and cassettes recorded earlier keep their bytes and their `unrecorded` applied state; nothing is inferred for them.

## 4. The result: `maos.eval.live/v1`

`class`, `eval` (`halt`|`distill`), `provider`, `model_id`, `prompt_version` (the producer's version of the actual
template), `prompt_sha256` (the actual template SHA-256, emitted as `prompt_template_sha256` in each result line),
`prompt_entries_sha256` (a separate digest of the first cassette's ordered per-entry prompt hashes), `corpus`,
`corpus_sha256`, `corpus_families`, `k`, `runs[]` (`cassette_sha256`, provenance, workflow run id),
`metrics{name: {mean, min, max, majority, n, wilson95, floor, direction, pass}}`,
`confusion_by_family{family: {tp, fp, tn, fn}}`, `majority_verdicts`, `flip_rows[]`, `flip_rate`,
`format_errors{count, rows}`, `tokens{input, output}`, `cost_usd`, `price_book`, `failures[]`, `pass`.

Repeats must agree on `prompt_version` and `prompt_template_sha256`. Rendered per-entry prompt hashes bind strict
replay but do not substitute for template identity. Researcher distill identifies the actual synthesis template;
result lines separately identify the judge prompt. Researcher's arithmetic halt evaluation has no prompt.

**A prompt-version label does not identify a template; its digest does.** `researcher-synthesis/v1` named two
texts: the retired one-line synthesis template the 2026-11-15 live run sent (`prompt_template_sha256`
`fd8ba031…`, historical; the retained line `researcher.k1.results.jsonl` keeps that label as recorded) and
`spirits/researcher/prompts/synthesis-v1.txt` (`489445b1…`), the template current runs send. A bound batch
re-derives each line and refuses one whose digest is not the current template's, whatever its label; an unbound line is
historical only. Recorded evidence is not relabelled: read the digest to tell which template a line measured.

- **Pass rule** (D-28-1-01 B): the *mean over the k repeats* meets the floor (`format_error_rate`: mean ≤ 0).
- **Interval:** Wilson 95 % over the per-row *majority* decision (a row halts when more than half of the repeats halted):
  the scenarios, not the repeats, are the sample. It is reported, not gated; with zero errors a lower bound ≥ 0.85 needs
  n ≥ 22, ≥ 0.90 needs n ≥ 35.
- **Flip rate:** the share of rows whose decision differs between repeats (behaviour stability).
- **Integrity:** the corpus and every cassette must match the SHA-256 in the result lines; each line's TP/FP/FN must
  match its own verdicts. Current `maos eval distill` (Researcher) lines carry the claim-level `decisions` behind
  their metrics: the report takes the per-claim *majority* of the repeats (claims for recall, faithfulness,
  traceability and leakage; hedges for hedge preservation), reports a Wilson 95 % interval over it with those majority
  counts as the denominators, and refuses a line whose metrics disagree with its own decisions. A report is wholly
  decided or wholly historical, never mixed. A historical (pre-28.3) line carries metric values only, so its report
  has mean/min/max against the NFR-Aud-7 constants, no interval and no confusion matrix; its `n` is derived from the
  corpus (the clean rows' 25 claims, and their 18 hedges for hedge preservation; findings are one per claim). A
  numeric miss is judged on the mean; a structural failure of *any* repeat (stale judge prompt, changed frozen
  survey, writer/cite disagreement) or an undetected negative control fails the aggregate (`failures[]`).

## 5. Comparing a model (D-28-1-06 B)

For halt, `xtask eval-report --reference a.json --candidate b.json` re-scores both reports' digest-checked cassettes
with the compiled evaluator and model/prompt pins, using the corpus and floor configuration in the operator-chosen
`--root` (default `.`). Use a trusted checkout: replay does not establish that the selected workspace's labels
or floors are authoritative. Retain the cassettes at their recorded paths under `--root`, or select their retained
directory with `--cassettes`. A missing or
incompatible recording, a measurement that does not rederive, or repeated copies of the same ordered
completions refuses the gate. A halt aggregate by itself is descriptive (`evidence.class: "unverified"`);
replay verifies consistency with retained bytes, not that they came from an independent live dispatch.

**AC6 is a named same-pin, same-prompt regression exception (operator ruling D-28-1-R1 A + C, 2026-12-06).** The gate
compares a candidate with a reference only when both are recorded under the single compiled manifest pin and the current
prompt. It is not a cross-model or cross-prompt comparison: a model or prompt change is judged only after it is the
compiled pin and has been re-recorded. A report compared with itself proves only that the gate accepts that report, not an
improvement. The reference is a k = 5 report re-derived offline from the retained recordings (a new local receipt, not the
archived `butler.report.json` relabelled); the procedure is in the 28.1 plan, "Re-derivation (run by the orchestrator)".

**What replay consistency does and does not prove.**

Replay consistency means the retained recording, replayed strictly under the current evaluator, pin, prompt, corpus and
validated floors, reproduces every reported number. It does not prove that the recording came from an independent live
provider capture: the pin, the provenance and the prompt hashes are values a cassette declares about itself, so an
authored cassette that declares them passes. Repeat independence is whole-tape content inequality only (file, digest
and ordered `(prompt_sha256, response.text)` signature): a copy with one edited reply counts as another repeat, and a
fully deterministic model would be refused. The descriptive aggregate (`--results` without a gate) is weaker still: for
halt it accepts byte-identical cassettes under different names, which the AC1 k = 3 fixture relies on. Because of this,
`maos.eval.compare/v1` and `maos.eval.calibration/v1` carry `evidence: {class: "replay-consistent", authenticated:
false, note: "replay consistency, not independently authenticated provider capture"}`; a pass is never provider
accuracy. The gate also compares same-pin, same-prompt evidence only (an unresolved operator decision, plan row
D-28-1-R1).

For Researcher,
use `xtask eval-report --reference a.json --candidate b.json --reference-evidence ref.evidence.json
--candidate-evidence cand.evidence.json`. Each strict evidence descriptor supplies root-relative `results` and
`dispatch` paths, an optional root-relative `artifacts` path, a non-empty `run_id`, and positive `run_attempt`
and `repeats` values. The evaluator strictly rederives both Researcher reports from their respective retained
inputs using the current checkout's sources; each rederived report must exactly match its supplied report before
comparison. A report's JSON claim that it was re-scored is not proof of that rederivation.

The comparison prints `maos.eval.compare/v1` (per-metric delta, rows whose majority decision changed, verdict)
and exits 1 when the candidate has any aggregate failure of its own (a missed floor, a malformed completion, an
undetected control, a structural failure) or any metric is worse than the reference by more than one decision,
1 / the reference's `n` (halt: the decision count of the metric; distill: the corpus-derived `n` above, e.g.
recall 24/25 against 1.0 passes, 23/25 does not). The reference is the `claude-haiku-5-5` result 28-2 records.

Historical reports remain inspectable but cannot pass either comparison gate without successful rederivation.
Pre-correction reports without `prompt_entries_sha256` are not template-bound comparison or calibration inputs.
Retain the original report rather than overwriting it. The gate refuses recordings that the currently supported
evaluator, pins and templates cannot replay exactly.

**Per-side configuration.** Two valid reports may have been derived under different floor records or price books.
Every descriptor path is relative to the common `--root`, which is the single trusted containment: it must not be
absolute, must not climb (`..`) and, once symlinks are resolved, must stay inside `--root`. `results`, `dispatch`,
`artifacts` and the cassettes the result lines name are always resolved there. Two further optional fields select
the side's configuration: `config_root` (a directory) holds that side's `spirits/researcher/eval/floors.toml`
(with its archive), `tests/judge-config.toml`, the corpus, the committed controls cassette and, by default,
`xtask/provider-pricing.toml`; `price_book` (a file) names that side's price book and overrides the default
(and a global `--pricing`). Both default to `--root`/the global default, so descriptors without them behave as
before. Each side is re-derived under its own selection by the same strict scorer and receipt checks; its report
must carry the corpus digest, prompt identity, class, floors (checked against the validated floor record and the
receipt-bound original line's `floors`) and the price-book SHA-256 of the exact bytes read once and priced, so
supplying the other side's configuration, none, or one outside `--root` refuses the comparison. This proves only
that a supported, equivalent observed configuration reproduces the report: the historical raw configuration bytes
(floor record, price book) that were in force when the lines were produced are not bound by the v1 receipts and
cannot be proven, and v1 receipts do not bind raw floor-record bytes.

## 6. Floors move only from measurements (D-28-1-03 A, D-28-1-04 A)

For halt, `xtask eval-report --calibrate --spec <minimum> --metric <name> --result <live.json>` or `--results`
with the retained cassettes re-scores the batch as above before printing
`floor = max(spec minimum, Wilson lower bound of the measured baseline, rounded down to 0.01)`. With `--results`,
each result line must agree with its own recording; matching aggregate totals cannot validate a swapped repeat.
`--spec` must be at least the class's own spec minimum for that metric (the tool resolves it; the argument cannot lower it), and a result line, report, receipt or archived judge result that repeats a JSON key at any depth is refused.
Historical or structurally invalid halt evidence cannot calibrate a floor. Distill calibration refuses a standalone aggregate
`--result`: use `--results` with retained dispatch, run identity, repeat count and artifacts so the aggregate is
rederived by strict local re-scoring. For judge evidence, place the retained
upload beneath `<root>/crates/maos-journey-test/cassettes/` and supply the separate `--judge-result`; do not mix that
line into `--results`. After installing the proposed floor record, verify the original dispatch-bound `--results`
batch with `--require-archive` (not with `--structure-only`, `--calibrate` or comparison flags). The archived
judge-only receipt must identify that dispatch and its designated first survey recording. Verification replays both
judge artifacts in order, re-derives the original measurement facts, and checks them against the installed floors
rather than copying the recording's old pass or floor claims. A measured mean below the spec minimum exits 1 and asks for an operator
spec-change D-row carrying the measurement, interval and rationale; a floor
is never lowered by assertion. The result is recorded in `spirits/<class>/eval/floors.toml` (`maos.eval.floors/v1`: per
metric `floor`, `spec_minimum`, `spec_source`, `measured_mean`, `wilson95`, `k`, `model_id`, `prompt_sha256`, `rule`,
`rationale`, `date`, `result_file`, optional `operator_ruling`). `maos eval halt` reads that file when it exists, else the
spec-minimum constants (`maos-eval`: NFR-Test-4, NFR-Onb-1, NFR-Aud-7). The rule is enforced at load: a floor below
the larger of its spec minimum, the compiled constant and the record's own Wilson lower bound (rounded down to 0.01) is
refused unless the record cites an operator ruling; a hand-edited floor therefore cannot go below what the stored
measurement supports.
For the Researcher, a ruling that lowers a floor below its evidence must also be on the committed list
`spirits/researcher/eval/floor-rulings.txt` (one decision id per line; empty today). A record naming an id that is not
listed is refused, whatever the id's shape and `ruling_sha256`; an entry is added only together with the operator ruling
that lowers the floor. Traceability is never lowered by any ruling.
The pre-correction Butler floor record preserves the digest from its archived live result (a digest of per-entry
prompt hashes); its source documents the template version and hash separately. This does not relabel the measurement.

## 7. Cost (D-28-1-07 A)

Input and output tokens are summed from the cassettes' per-entry `usage` and priced per (provider, model) from
`xtask/provider-pricing.toml`; a model the price book lacks is an error, not 0. First measurement: Butler on
`claude-haiku-5-5`, 30 completions, 10 349 / 8 157 tokens ≈ 0.0051 USD per pass; k = 5 costs cents.
