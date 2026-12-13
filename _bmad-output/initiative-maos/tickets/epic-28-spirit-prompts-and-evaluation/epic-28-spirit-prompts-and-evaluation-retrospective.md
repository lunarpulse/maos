---
epic: epic-28-spirit-prompts-and-evaluation
date: 2026-12-10
verdict: rejected
criteria: declared
headless: true
---

# Spirit prompts and evaluation retrospective

## Epic summary and evidence inventory

This is a headless retrospective. The [epic](epic-28-spirit-prompts-and-evaluation.md#requirements) declares protocol, Butler, Researcher and four-Spirit requirements and explicit [completion criteria](epic-28-spirit-prompts-and-evaluation.md#done-when). Its preflight is historical; the [ticket registry](tickets/tickets.toml) and current plans govern current story state.

| Story | Current state | Plan evidence |
|---|---|---|
| 28.1, Spirit evaluation protocol | done; local-evidence ruling | [Plan](tickets/story-spirit-evaluation-protocol-plan.md) |
| 28.2, Butler halt prompt | done, earlier | [Plan](tickets/story-butler-halt-prompt-plan.md) |
| 28.3, Researcher distillation | built; live acceptance unfinished | [Plan](tickets/story-researcher-distill-prompt-plan.md) |
| 28.4, other Spirit prompts | blocked; unfinished | [Plan](tickets/story-other-spirits-prompts-and-evals-plan.md) |

The candidate integrates the earlier local work: protocol repairs, Researcher prompt and promotion route, and four-Spirit prompts, offline evaluations and live collector. The plans record planning baselines `2398d24849a71d8f32d4c0790fe5c7b7d6011c18` (28.1), none (28.2), `22a8a75fd4b89f60a52e17429845eb28f791c716` (28.3), and `9881cea615b29abb41d2497d7367b8e8f2dcc52d` (28.4). These are planning anchors, not established non-overlapping implementation ranges; the integrated candidate includes uncommitted corrections. No complete epic-wide diff or commit attribution was established, and no absence-of-defects conclusion follows. The 28.2 plan points to its historical closure instead of a build baseline. The epic lists no companions; no epic run folder is present. Private run artifacts and review session logs cited by plans were not independently inspected for this retrospective. The previous epic folder has no retrospective file.

**Integrated verification (2026-12-10):** Candidate `bmad/e28-integration` adopts the earlier local candidate onto the Epic 24–26 base; different-family reviews led to two correction rounds per story, fixing 12 blocking findings each for 28.1, 28.3 and 28.4; round 2 was verified by tests and plants, not re-reviewed. Extra Ollama receipt cardinality hardening remains open on the real path, where collection uses the kernel `IoSubsystemAdapter`. `cargo check --workspace --all-targets` clean; seven xtask gates pass; kernel 22,919 tokei unchanged (23,000 alarm, 81 headroom); no new external packages in `Cargo.lock`; no live or paid execution; hosted CI not run. Full `cargo test -p maos-bin --no-fail-fast` red only on known `spawned_scope_17_3c` (7) and `wasm_skill_authoring_20_8` (1), plus timing-flaky `worker_terminal_facts_17_7` (passed 2 of 3 reruns, pre-existing flake class). Workspace-wide per-package run red only on four known E23-origin reds: `manifest_refusal_wire_23_7` denial test, `fr4_classifier_16_2`, xtask rotation roster, and `container_packaging_22_3`.

The earlier Butler closure remains: **Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.** Its [plan](tickets/story-butler-halt-prompt-plan.md#boundaries--constraints) records the historical authorized k=5 run and the original local-evidence ruling, not a new run here.

## Findings

### Evidence and specification boundaries

1. **Unfinished acceptance.** The [epic](epic-28-spirit-prompts-and-evaluation.md#done-when) requires approved scope and applicable exits, as well as 28.4's per-Spirit criteria and authentic evidence audit. 28.3 and 28.4 remain unfinished; 28.1 is closed under the local-evidence ruling with deferred proof. Local implementation and controls cannot substitute for outstanding exits. **Disposition:** fix before epic acceptance; prevent recurrence by making evidence and authorization gates explicit at planning time.
2. **Replay is consistency, not capture provenance.** The [protocol plan](tickets/story-spirit-evaluation-protocol-plan.md#strict-halt-gate--approved-local-continuation) distinguishes retained-byte replay from independently captured provider evidence; the [Researcher plan](tickets/story-researcher-distill-prompt-plan.md#design-notes) distinguishes content hashes from independent invocations. Plain halt aggregation still counts separately named byte copies in k; strict comparison and calibration reject identical ordered recordings ([protocol implementation notes](tickets/story-spirit-evaluation-protocol-plan.md#implementation-notes)). **Disposition:** defer descriptive-aggregation repair under an explicit owner; retain the gate boundary. Prevention: require trusted repeat provenance, not filenames or hashes alone.
3. **The measured Orchestrator miss is real but bounded.** The earlier authorized r2 scored below floors on both pins; v2 r3 also missed on both, despite 24/24 valid replies per pin. Anthropic recall was 9/12 and precision 9/14; OpenAI recall was 0/12 and precision undefined. R3 reused the r2 corpus and is diagnostic, not fresh independent acceptance evidence; production remains v1 ([28.4 results](tickets/story-other-spirits-prompts-and-evals-plan.md#approved-v2-acquisition-r3--measured-floor-miss)). **Disposition:** fix through separately authorized tuning and fresh evidence, not a floor change. Prevention: preserve sealed holdouts and precommitted denominators.
4. **Other-Spirit admission remains open.** The [28.4 plan](tickets/story-other-spirits-prompts-and-evals-plan.md#implementation-notes) records bounded overlap checks rather than independent labels or training-exposure clearance, plus original Hello issuer-rationale conflicts and Nash specificity conflicts. Revised synthetic packets are not proof of real issuance; Hello needs case-bound runtime facts and exact receipts, while Mira and Nash need independent admission and Nash needs completion adjudication ([strict replay](tickets/story-other-spirits-prompts-and-evals-plan.md#local-strict-hello-and-nash-replay)). **Disposition:** defer live stages until independently resolved. Prevention: audit source facts and provenance before freezing acceptance corpora.
5. **Correction introduced new reviewable risk.** A different-family review rejected each of 28.1, 28.3 and 28.4; the integration record reports 12 blocking findings fixed per story across two correction rounds, with the second round verified by focused tests and plants but not re-reviewed. The [protocol](tickets/story-spirit-evaluation-protocol-plan.md#plan-change-log), [Researcher](tickets/story-researcher-distill-prompt-plan.md#plan-change-log), and [28.4](tickets/story-other-spirits-prompts-and-evals-plan.md#correction-round-2--grant-durability-pinned-archive-directory) plans record those rounds; 28.4 explicitly records rejection of six round-one delta items. **Disposition:** fix the review gap before any final-tree approval. Prevention: review correction deltas as well as original changes, and reserve an independent exact-landing-tree review.

### Process observations and limits

The prior candidate was adopted again rather than rebuilt; historical review is not review of the integrated final tree ([protocol review](tickets/story-spirit-evaluation-protocol-plan.md#review-triage-log), [Researcher review](tickets/story-researcher-distill-prompt-plan.md#review-triage-log)). Three parallel review lenses exposed different failure classes; the Researcher plan separately identifies GPT, non-GPT and fixture audit. The subsequent rejected delta shows that fixes can introduce defects at adjacent trust boundaries, not merely remove original defects. Session-level integration context reports that concurrent mutation plants led to an erroneous flaky-test attribution; the underlying session log was not available for independent inspection. Therefore treat that attribution as an unverified process observation, not an established test defect. Serialize one plant at a time, restore before the next, and preserve red and restored-green receipts; both [protocol](tickets/story-spirit-evaluation-protocol-plan.md#boundaries--constraints) and [Researcher](tickets/story-researcher-distill-prompt-plan.md#boundaries--constraints) plans require this discipline.

Architecture delta, duplication, size-growth and pattern-divergence analysis were not established across a complete diff. No new epic-wide adversarial, edge-case or verification-gap review was performed for this retrospective; the prior reviews and their stated scopes are not represented as one. Spec reconciliation above is limited to the epic and plans. No independent session-log or private-artifact audit was performed.

## Residual register

Owners are proposed roles, not assignments or authorizations. All rows are deferred unless explicitly described as a prerequisite to acceptance.

| Source / residual | Proposed owner | Trigger | Next action |
|---|---|---|---|
| [Researcher plan](tickets/story-researcher-distill-prompt-plan.md#implementation-notes): AC5–AC7 live acceptance, T4 paid dispatch, T5 calibration/promotion unauthorized and unrun; [28.4](tickets/story-other-spirits-prompts-and-evals-plan.md#local-implementation-and-current-disposition) live acceptance remains blocked | Operator / evaluation lead | Explicit separate authorization and cost ceiling, corrected eligible ref and receipts | Decide whether to authorize each live stage; if authorized, collect and retain authentic bound receipts and assess criteria; never infer authorization from local work. |
| [Orchestrator v2 result](tickets/story-other-spirits-prompts-and-evals-plan.md#approved-v2-acquisition-r3--measured-floor-miss): both pins miss | Prompt owner / operator | Approved tuning and independently admitted fresh holdout | Tune only on approved tuning data; retain production v1, request new collection authorization and evaluate without lowering minima. |
| [Admission](tickets/story-other-spirits-prompts-and-evals-plan.md#implementation-notes), [strict replay](tickets/story-other-spirits-prompts-and-evals-plan.md#local-strict-hello-and-nash-replay): Hello/Mira/Nash independent labels and exposure; Hello issuer-rationale conflicts and runtime facts; Nash specificity/adjudication | Corpus owner / operator | Independent review and source-fact ruling | Resolve conflicts with versioned approved evidence or independently labelled replacements; audit exposure, preserve frozen labels until an authorized re-freeze, and obtain actual runtime and served-pin receipts. |
| [Collector](tickets/story-other-spirits-prompts-and-evals-plan.md#correction-round-2--grant-durability-pinned-archive-directory): one-shot grant and private directory design; Linux `/proc` dependency, refusal of non-sticky group-writable ancestors, Ollama `x-request-id` cardinality, directory-sync failure not plantable in the recorded environment | Collector maintainer | Portability requirement, supported directory layout, receipt policy or test environment decision | Decide supported platforms and ancestor policy; validate header cardinality and test sync failure via a suitable controlled seam/environment without weakening fail-closed consumption. Re-review the security boundary. |
| [Protocol](tickets/story-spirit-evaluation-protocol-plan.md#implementation-notes): plain halt aggregate counts byte copies in k, though strict compare/calibration reject them | Evaluation protocol owner | Decision on historical report compatibility and provenance | Decide whether to reject or explicitly represent duplicates in descriptive aggregates; keep unverified reports out of gates and add consumer-visible coverage. |
| [28.4 residuals](tickets/story-other-spirits-prompts-and-evals-plan.md#correction-round-1--collector-authorization-private-archive-redaction-controls): fixture `basis` arrays contain local-reference notes; Butler `floors.toml` `result_file` contains a machine-specific path | Corpus / Butler gate owner | Approved evidence hygiene change | Neutralize fixture notes only with a deliberate re-freeze, update hashes and dependent evidence; separately replace the gate-parsed path through an agreed portable evidence contract. |
| [Protocol proof](tickets/story-spirit-evaluation-protocol-plan.md#tasks--acceptance), [Researcher constraints](tickets/story-researcher-distill-prompt-plan.md#boundaries--constraints): hosted discipline and independent final-tree review, v1.1.0 merge constraint | Release owner / independent reviewer | Eligible exact landing revision, release authorization and v1.1.0 tag | Obtain required independent review and hosted discipline proof on that revision; preserve the post-tag merge constraint and separately decide release/hosted/macOS legs. |
| [Protocol](tickets/story-spirit-evaluation-protocol-plan.md#plan-change-log), [Researcher](tickets/story-researcher-distill-prompt-plan.md#plan-change-log), [28.4](tickets/story-other-spirits-prompts-and-evals-plan.md#correction-round-2--grant-durability-pinned-archive-directory): round-two corrections tested but not independently re-reviewed | Independent different-family reviewer | Review authorization and stable candidate | Review each correction delta and integrated boundaries; report findings and dispositions without treating tests or plants as a review verdict. |
| Ollama real-path receipt cardinality: extra hardening does not establish real collection closure through the kernel `IoSubsystemAdapter` | Collector / kernel maintainer | Authorized real-path validation | Verify cardinality on the actual adapter path and independently review the resulting boundary. |
| Hello garbage-reply display: an ordinary Hello introduction displays a successful garbage model reply verbatim; only strict evaluation validates the canonical sentence; it cannot change the host-issued scope | Hello maintainer | Product decision on ordinary introduction validation | Decide whether ordinary introductions should validate or disclose malformed model replies; preserve host-issued scope. |

## Do not claim

- Do not generalize provider quality or independent holdout performance from offline replay or synthetic controls.
- Do not claim calibrated floors changed or that a floor miss authorizes lowering a minimum.
- Do not claim new paid evidence, hosted execution, promotion, or live acceptance from this session. Earlier authorized Orchestrator r1/r2/r3 and the historical Butler run are explicitly distinguished above; r1 produced no scored archive ([28.4 plan](tickets/story-other-spirits-prompts-and-evals-plan.md#authorized-run-outcome)).
- Do not claim that 28.3 or 28.4 satisfies a GA gate: neither is a GA gate; 28.1 and 28.2 are preconditions under the [epic constraints](epic-28-spirit-prompts-and-evaluation.md#constraints).

## Behavior verification

This retrospective did not itself execute runtime flows, tests, plants, paid calls, or hosted jobs. The integrated results above are reported integration evidence, not independently reproduced here. Offline conformance, prior live measurements and integrated verification are distinct evidence classes.

## Previous-retro follow-through

No previous retrospective file exists in the immediately preceding epic folder; there are no recorded previous-retro action items available to assess. This is not a claim that prior actions were completed.

## Action items

All proposed, not applied; owners are roles pending assignment.

1. **Release owner and independent reviewer:** review round-two deltas and the exact integrated landing tree; preserve independent-family requirements and obtain authorized final-tree hosted discipline proof before landing or release.
2. **Operator and evaluation lead:** decide separately on authentic Researcher AC5–AC7, T4 and T5 and each ordered 28.4 live stage, with eligible ref, budget and evidence retention; do not dispatch until explicitly authorized.
3. **Prompt and corpus owners:** address the Orchestrator v2 miss using approved tuning only; independently admit fresh evidence and resolve Hello, Mira and Nash source, exposure and adjudication blockers before subsequent stages.
4. **Collector maintainer:** disposition portability, ancestor policy, Ollama receipt cardinality and unplantable directory-sync failure; independently review one-shot authorization and private archive corrections.
5. **Protocol owner:** resolve the descriptive halt-copy k ambiguity without allowing unverified reports to gate.
6. **Corpus and Butler gate owners:** plan an explicit fixture re-freeze and portable floor evidence path, updating all bindings only under approval.
7. **Test lead:** isolate mutation plants, preserve red/restoration receipts and investigate suspected flaky failures against concurrent changes before categorizing them.

## Decision records

No decision record is written or approved in this headless retrospective. Potential trade-offs in strict replay and one-shot collection need an independent search for existing records and a verified decision-to-commit mapping before an ADR is proposed; missing range attribution prevents asserting that mapping here.

## Acceptance verdict

**Acceptance decision:** not accepted as a whole; 28.1 closed by operator standing delegation under the local-evidence ruling; 28.3 built, 28.4 blocked pending paid/live authorization and independent evidence. 28.2 remains done under its stated local-evidence ruling. The v1.1.0 merge constraint and deferred final-tree hosted discipline and independent review remain in force.

## Open questions

- Will the operator authorize Researcher paid/live work and the next ordered Spirit acquisition, on what eligible revision and with what cost ceilings?
- What approved corpus and runtime-fact rulings resolve Hello and Nash conflicts and independently admit all remaining cases?
- What platform, filesystem and provider receipt guarantees are required for collection, and how will directory-sync failure be exercised?
- Will the exact-landing revision satisfy independent review and hosted discipline?

## Assumptions

- The explicitly named epic folder is the selected epic; 28.1 closure is under the operator's standing delegation, not epic acceptance.
- The machine recommendation remains `rejected` for the epic as a whole.
- All seven action items and all residual-register owners and triggers are proposals, not approved assignments. No ADR is proposed or written without its missing source mapping and approval.
- The integration briefing supplies the three-story review counts, correction-round cap, prior-candidate adoption and concurrent-plant observation; plan citations independently support the narrower facts identified above. Private records were not available to independently substantiate every briefing detail.

## Update 2026-12-12

This update supersedes the earlier retrospective's dated status and unrun-evidence statements; Epic 28 remains `in-progress` and 28.4 remains `blocked`.

- **28.3 closed:** Done under the 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling) and 2026-12-12 local-record ruling R1, not hosted or billing evidence. Candidate `2f42f56b536961e9bc756e15509e334442da49ac`, run `local-20261212T202535Z`, attempt 1, clean tree: recall, faithfulness, hedge preservation and traceability 1.0, leakage 0.0, judge agreement 145/145 over 29 findings × k=5. Floors are the spec minima 0.90/0.98/0.95/1.00 and leakage ceiling 0.0; the promoted recording is beside the unchanged seed, and the 13-test Researcher exit target passed. The operator-run batch is one effective independent draw, not GitHub-authenticated; no variance estimate follows. The pinned judge's temperature was not applied on the wire. The required archive is an ignored local witness, not CI; no hosted dispatch or receipt exists. The candidate remains unmerged; tag, release approval, hosted/macOS legs and exact-landing review are deferred. See the [closure record](tickets/story-researcher-distill-prompt-plan.md#closure-2026-12-12).
- **28.4 measured:** Orchestrator v3 missed its floor: Anthropic precision 0.75 and OpenAI 18/24 fenced-JSON replies malformed under the strict parser. Mira had 0/12 valid answerable rows, abstaining instead of extracting. Nash had 11/12 rows free of unsupported assertions; one said “As the senior architect”; all other gates passed. The operator relaxed the stage chain for Mira and Nash. Hello was not run: Gemini/Kimi keys, a passing Orchestrator predecessor, runtime evidence and re-scoped Ollama acceptance criteria are needed. See the [28.4 plan](tickets/story-other-spirits-prompts-and-evals-plan.md).
- **Operator options:** accept the measurements and rescope; authorize per-Spirit tuning with fresh holdouts and new authorizations; or provision Hello keys. Total live spend was estimated under USD 4 of the USD 200 cap, not invoice-verified.
- **Lessons and limits:** Deterministic provider repeats make k>1 meaningless for estimating sampling variance. One vendor's fenced JSON breaks a strict parser. Family-template holdouts are structurally similar to TRAIN rows. Independent agent labelers agreed with the author on every row, but were not human and their judgments were partly rubric-driven.

## Update 2026-12-12 (final)

This final update supersedes earlier status, acceptance and unrun-evidence statements.

| Story | Outcome |
|---|---|
| 28.1 | done |
| 28.2 | done |
| 28.3 | done under local-evidence and local-record rulings |
| 28.4 | done under operator rescope: Orchestrator measured miss twice, Hello descoped, Mira and Nash met under evaluation-only v2 revisions |

**Acceptance decision: accepted with residuals.** Orchestrator AC1 remains unmet; Hello was not run; Mira and Nash v2 remain unadopted in production. One draw per cell supplies no variance estimate, and agent labels, family-template similarity and uncertifiable provider training exposure limit the evidence. Candidate remains unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review remain deferred. See the [28.4 plan](tickets/story-other-spirits-prompts-and-evals-plan.md#mira-v2-and-nash-v4-acquisitions-2026-12-12).

**Lessons.** TRAIN-only tuning cycles with independently reviewed fresh holdouts worked for Mira and Nash; Orchestrator missed twice. A prompt role line can be echoed as an unsupported assertion. Model-family-specific code fences can violate strict JSON format. Deterministic repeats do not establish sampling variance. Independent agent labelers rejected ambiguous rows authored by agents, improving the packets; they are not human labelers.

**Action items.** Separately adopt Mira and Nash v2 into production; provision Hello and resolve its predecessor, runtime evidence and Ollama scope; pin `mira-v2.json`, `nash-v4.json` and `orchestrator-v3.json` in the 29.2 hygiene ledger; redesign Orchestrator or choose an alternative pin under a new authorization.

2026-12-13: Mira/Nash v2 production adoption done in [Story 30.1](../epic-30-spirit-prompt-adoption/tickets/story-mira-signal-v2-and-nash-phrasing-v2-become-the-production-prompts-plan.md#closure-evidence-2026-12-13).
