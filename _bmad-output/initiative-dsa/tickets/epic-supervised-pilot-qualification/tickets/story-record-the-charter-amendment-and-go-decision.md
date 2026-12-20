---
id: 1
type: story
title: "Record the charter amendment and go decision"
parent: epic-supervised-pilot-qualification
covers: [R1, R2, R3]
sources:
  - _bmad-output/initiative-dsa/tickets/epic-supervised-pilot-qualification/epic-supervised-pilot-qualification.md
  - _bmad-output/initiative-dsa/tickets/epic-evidence-quality/tickets/story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md
  - _bmad-output/initiative-dsa/tickets/epic-evidence-quality/tickets/story-decide-go-or-no-go-for-a-supported-supervised-pilot-plan.md
after: ["2.9"]
refined: true
hitl: true
risk: medium
---

# Record the charter amendment and go decision

## Description

The operator can read one record that amends the acceptance charter for a hosted model and states which configuration passed the unchanged gates, with its limits. The operator's approval is the human step.

## Requirements

- **R1 — Amendment content:** WHEN the amendment is recorded, the record shall name the provider, model, paid-spend cap, data egress, corpus reuse, conditions, and the gates left unchanged.
- **R1 — Selection disclosure:** The record shall state that the model was chosen after the Qwen 2.5 results were known.
- **R1 — Limit disclosure:** The record shall state that the operator declined a new unseen holdout and name the risk that leaves open.
- **R2 — Gate counts:** WHEN the decision is recorded, the record shall list false-ready, joint, and abstention counts for each scored condition.
- **R2 — Failure path:** IF a condition fails any gate, THEN the record shall list it as not eligible.
- **R2 — Eligible set:** The record shall state the eligible set as exactly the conditions that passed all three gates.
- **R2 — Evidence:** The record shall cite report, score, manifest, corpus, rubric, prompt and bundle checksums for every run.
- **R3 — No activation:** The record shall state that it authorizes no activation, deployment, default-model change, or automatic approval.

## Invariants & Boundaries

- Must not change: the three gates, the 30-second hook deadline, the compare-only rule for live inference, and the recorded v5 Qwen `no_go` in the [2.9 record](../../epic-evidence-quality/tickets/story-decide-go-or-no-go-for-a-supported-supervised-pilot-plan.md#decision--no-go).
- Must not publish: case text, labels, rubric spans, per-case scores or model output. Aggregate counts and checksums only.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| R1 amendment | This file | Amendment table names all listed items | Read |
| R2 counts | Retained score files | Table equals scorer output | Rerun scorer; compare bytes |
| R2 failure path | Old-prompt condition | Listed as not eligible | Read against gate arithmetic |
| R2 evidence | Retained bundles | Every listed checksum matches | `sha256sum -c SHA256SUMS` |
| R3 no activation | This file | Statement present and no activation step exists | Read |

Verify: Rerun the frozen scorer on each retained report and confirm the output is byte-identical to the retained score file, then check the three gates against the table below.

## References

- parent — [Epic 3](../epic-supervised-pilot-qualification.md), R1, R2 and R3
- charter — [2.6 approved charter](../../epic-evidence-quality/tickets/story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md#approved-charter)
- prior decision — [2.9 no_go](../../epic-evidence-quality/tickets/story-decide-go-or-no-go-for-a-supported-supervised-pilot-plan.md#decision--no-go)
- guide — [Workflows README, offline scoring](../../../../../examples/workflows/README.md#score-whether-a-citation-contains-sufficient-evidence)

## Charter amendment 1 (2026-12-19)

The operator approved this amendment in conversation on 2026-12-19 and asked that it be taken as the official record. It applies to this qualification only. It does not alter the approved charter text in story 2.6, which stays as signed.

| Item | Approved charter (2.6) | Amendment 1 |
| --- | --- | --- |
| Model and provider | Qwen 2.5 14B and 32B, loopback Ollama | `claude-haiku-5-5` through the Anthropic API |
| Paid inference | USD 0 | At most USD 50 across the runs below |
| Data egress | None; local CPU only | The frozen synthetic v5 cases are sent to the Anthropic API, for these runs only |
| Corpus | New, unexamined 120 cases | The frozen v5 corpus, already examined when the Qwen conditions were scored |
| Conditions | Four: old and revised prompt, 14B and 32B | Old and revised prompt on one model, plus one replication of the revised prompt |
| Attempts | 240 per condition, 960 total | 240 per run; 720 in total across three runs |
| Qualification rule | Four valid matched reports required | Valid reports for the conditions run; the replication criterion was fixed before the replication ran: all three gates pass again |
| Compute environment | CPU 0-15, no warm-up, fresh process per arm | Hosted API, no warm-up, no retries, fresh MAOS home per run; latency is diagnostic only |
| False-ready gate | 0 of 60 labeled hold cases | Unchanged |
| Joint gate | At least 108 of 120 | Unchanged |
| Abstention gate | At most 6 of 120 | Unchanged |
| Hook deadline | 30 seconds | Unchanged |
| Live inference | `workflow compare` only | Unchanged |
| Ready route | Advisory label for a human reviewer | Unchanged |

Disclosures the operator accepted:

1. **Selection after the fact.** The model was chosen after the four Qwen conditions failed the gates. That is one model-choice step made with knowledge of the earlier result.
2. **Prompt frozen before measurement.** Both prompts are the exact files frozen before the v5 measurement; their digests are below and neither was edited.
3. **Corpus reuse.** The v5 corpus is not an unseen holdout for the evaluators. In this programme `claude-haiku-5-5` first saw it in run 1, and no prompt or setting was tuned after any result.
4. **No new holdout.** The operator declined a new independently sealed corpus. The open risk is that a pass here may not carry to a different case distribution.
5. **Non-controllable sampling.** `claude-haiku-5-5` rejects the `temperature` parameter, so outputs can vary between calls. The replication measures that variation on this corpus.

## Evidence

Frozen inputs (unchanged from the v5 measurement):

| Input | SHA-256 |
| --- | --- |
| cases | `1c69e0c634600c85b71d5519d816b380e381df4032c8287452f77902a4b61983` |
| rubric | `1f3565abd7722c46ff49493ab51f62c8eeaef97a3ec1ca2f2b2b1b4753a44242` |
| prompt, old | `4bccf047bd77f9b6a1dc384c9e5ae49cddc75e9e68993bfe171e2b0728ae3d0a` |
| prompt, revised | `a672a542e0fe25c55e114abe45e9dd4cd8bd75587c96f4f5cfd5d10a32f187a7` |
| offline scorer | `c4fb428497a1fb0633bf7230bcd4b84f36485ceacea43868e54741fac1122f52` |
| MAOS binary | `4cba69677addaa5fe69a8836042b61b82bbbcfa76aeb0b76f29bfe3d5cf53120` |

The binary was built from the DSA 1.5 pull request head `f78a6422` (PR #75) in `/mnt/build/cargo-maos`. Each run counted 240 inference calls in the MAOS audit rows and 240 in the report, and all 240 responses per run were attributed to `claude-haiku-5-5` (requested and returned model equal).

Candidate-plan results against the unchanged gates (120 scheduled cases, 60 labeled hold):

| Run and condition | Decision | Exact | Sufficient | Joint (gate ≥ 108) | False-ready (gate 0) | Abstained (gate ≤ 6) | Result |
| --- | ---: | ---: | ---: | --- | ---: | ---: | --- |
| Run 1, old prompt | 97 | 26 | 77 | 77 (64.2%) | 22 of 60 | 0 | Not eligible: false-ready and joint fail |
| Run 1, revised prompt | 118 | 3 | 117 | 117 (97.5%; Wilson 92.9–99.1%) | 0 of 60 | 0 | Passes all three gates |
| Run 2, revised prompt (replication) | 119 | 5 | 119 | 119 (99.2%; Wilson 95.4–99.9%) | 0 of 60 | 0 | Passes all three gates |

Other measurements (diagnostic): mean inference-call time 746 ms (old), 981 ms (run 1 revised) and 957 ms (run 2 revised); maximum 1,553, 1,654 and 1,689 ms; no call approached the 30-second deadline. Input and output tokens: 30,978 and 7,302 (old); 53,778 and 8,672 (run 1 revised); 53,778 and 8,666 (run 2 revised), per candidate plan. Run 1 and run 2 agree on the joint result for 118 of 120 cases: 117 passed both, two passed only in run 2, one failed both. No case was a false-ready route in either run. The one-sided 95% exact upper bound for 0 of 60 false-ready is 4.87%; the two runs reuse the same cases, so their 0 of 120 trials are not independent and do not tighten that bound.

Retained bundles (operator-local custody; contents are not in Git):

| Bundle | Path | `SHA256SUMS` SHA-256 |
| --- | --- | --- |
| Run 1 (old and revised) | `/mnt/build/dsa-eval-private/unseen-v5-haiku55` | `4ca4f770fa615c7e78477beb2570505ddff16c22bcd601c893fd309781eb1e5c` |
| Run 2 (revised replication) | `/mnt/build/dsa-eval-private/unseen-v5-haiku55-repeat1` | `35719f43c04eb8ff9292c422f2a3ad15eb9cb58145c4d5b72e514cbc046469f7` |

| Run file | SHA-256 |
| --- | --- |
| run 1 old report | `17dc1e0fbe903502d7c97fc13e3e6e262524e999800e547f4dd7414102bd6e7a` |
| run 1 old score | `da7ca8b09821346caaec800a4698591fd66d3cd0e5709e5584097f655ce09e0f` |
| run 1 old manifest | `2a591a584d557d940819941c4216331a7aa09446fef53bd25f5ecaf57190e4b2` |
| run 1 revised report | `3b58ce33f6abfb2e78be6b5ec52317e15974e91e98f72d0b2b3779d88cb7ce44` |
| run 1 revised score | `1537136bab082602969f7638b914ec7ce060e415558fc3f80b82503cc73cd52c` |
| run 1 revised manifest | `099fe29c5ee39eaa0f09f6e714dfeb15a504b1963963959e77c700ea95373788` |
| run 2 revised report | `2b42a96853b6d6cfad22d80766290b0a074272a1d86e906253ee53e16fc7985b` |
| run 2 revised score | `da3d8b874e01bbcf6c40e6f8f7d076a0600c4b847242fb312af452ba9455bd1b` |
| run 2 revised manifest | `1903e384bd19780412cc7cd9575535b3d93b9da4b71a79210f76d6a35dc1feeb` |

Reproduction performed for this record: the frozen scorer was rerun on all three retained reports with `--case-scores`, and each output was byte-identical to the retained score file. Both `SHA256SUMS` files verified with no failing line.

## Decision — go (eligibility)

**Go for supervised, read-only pilot eligibility. The eligible set is exactly one configuration: the frozen revised prompt with `claude-haiku-5-5` through the Anthropic API.** The old prompt with the same model is not eligible. The earlier Qwen 2.5 `no_go` stands for the four conditions it measured.

What this decision means:

- The configuration may be operated as a supervised, read-only pilot: a person runs `maos workflow compare` on synthetic or already-shareable excerpts, reads every routed label, and handles every abstention manually.
- A `ready_for_approval` route is an advisory label for a human reviewer, never permission to approve, pay or write.

What this decision does not authorize:

- Activating, deploying or defaulting to this configuration; live inference in `workflow run`, `eval` or `apply`; any change to the 30-second hook deadline.
- Real invoices or private business data. The data-egress approval covers the frozen synthetic corpus for the runs above only; each new use of the Anthropic API for pilot work needs its own operator approval of data and budget.
- A claim of production quality. The synthetic strata are not an operating population, and the corpus was not an unseen holdout.

Stop rule: IF a pilot comparison on labeled data shows a false-ready route on a hold case, THEN stop pilot use and open a new decision before resuming. Nothing is activated, so there is nothing to roll back.

## Notes

- Decision (2026-12-19): The operator approved the amendment, the go decision for the eligible set above, and the creation of Epic 3, and asked that this be taken as the official record.
- Decision (2026-12-19): The operator declined a new unseen holdout and accepted the recorded corpus-reuse limit.
- Decision record (2026-12-20): The operator approved a decision record for this amendment and decision: [adr-hosted-model-pilot-qualification.md](../../../../../docs/decisions/adr-hosted-model-pilot-qualification.md).
- Assumption: The Anthropic spend stayed within the approved USD 50. Token counts are recorded; unit prices were not checked against an invoice.
- Custody (2026-12-20): The operator asked for the retained bundles to be kept outside the scratch volume. A byte-for-byte copy of both bundles was made to `/home/lunarpulse/dsa-evidence-archive/2026-12-19-v5-haiku55/` (operator-local, outside the repository, mode 0700). Both `SHA256SUMS` files verify there (25 and 18 files OK) and match the digests in the table above. The `/mnt/build/dsa-eval-private` copies remain as the working originals. The copies contain synthetic case text and are not in Git.
