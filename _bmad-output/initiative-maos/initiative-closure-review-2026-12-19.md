# MAOS initiative closure review — 2026-12-19

**Verdict: complete-with-open-items.** No evidenced initiative closure blocker remains under the recorded operator decisions and revised R9. This is qualified acceptance of the retained scope, not a production, release, live-vendor or compliance certification. The open items below remain open; closure does not turn deferred proof into passing evidence.

## Requirement coverage

The covering epics are those declared in their parent `covers` fields. All are `done`; their retrospective verdicts and qualifications are in the epic table below. The cited epic records contain the detailed exit evidence and decisions.

| Requirement | Covering epic(s) and retrospective verdict | Closure assessment |
|---|---|---|
| R1 — pinned enterprise interoperability and boundaries | E23: historical **rejected**, subsequently operator-approved closure | Covered at the accepted local-evidence level; `interop_session_23` is reported green in the E23 closure record. Rotation and landing evidence remain qualified. |
| R2 — operator attribution, decisions and policy | E24: historical **rejected**, subsequently accepted by operator delegation | Covered at the local-candidate level; the E24 retrospective records `operator_plane_24` 95 passing and carries residuals. |
| R3 — offline verification and evidence-grounded control map | E25: historical **rejected**, subsequently accepted by operator delegation | Covered with explicit limits: the no-skip offline exit was not demonstrated on a provisioned T3 host; missing enforcement is reported skipped/nonzero unless allowed. No stronger claim is made. |
| R4 — bounded parallel Worker fleet | E26: historical **rejected**, subsequently accepted by operator delegation | Covered at the local-evidence level; live overlap, crash cuts, egress and quota witnesses were not all demonstrated on that host and remain release/evidence limitations. |
| R5 — model pin and provider accounting; file later slices individually | E27: **accepted-with-open-items** | The operator closed the two filed slices and re-homed its post-GA scope to E31–E34; those and later R9 epics are done. |
| R6 — deterministic Spirit prompts and bounded, reviewed evaluation | E28: historical **rejected**, final update **accepted with residuals** | Accepted within the 2026-12-12 rescope and recorded provenance: Orchestrator remains v1, Hello descoped, and one draw per cell is not variance evidence. |
| R7 — selected residual closure or named carry-forward | E29: **accepted** | The selected local follow-ups and residual register are accepted by operator standing delegation; carry-forward is not proof of a fix. |
| R8 — adopt measured v2 prompts and preserve historical replay | E30: **accepted** | Production adoption and historical replay are recorded in E30's closure and retrospective. |
| R9 — reviewed model facts, reasoning, dialects, approved continuations and revised E36 | E31–E36: each **accepted-with-open-items** | All six are done under recorded exceptions and evidence limits. E36.1–36.3 are done; 36.4–36.7 were cancelled, not deferred. Live captures and production-golden replacement are not required; interoperability remains unverified. |

## Epic and retrospective inventory

Links point to the retrospective in each epic folder. Status is from the initiative-level `tickets.py status` query. Historical rejections are not silently relabelled: later decisions are stated separately.

| Epic | Status | Retrospective verdict and disposition |
|---|---|---|
| [E23 standards interoperability](tickets/epic-23-standards-interop-w8/epic-23-standards-interop-w8-retrospective.md) | done | No frontmatter verdict; text says **rejected**. Its later 2026-12-10 closure entry records operator approval of local evidence with risks and deferred landing/release proof. |
| [E24 operator plane](tickets/epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9-retrospective.md) | done | Frontmatter **rejected**; later operator-delegated acceptance with residuals, 2026-12-09. |
| [E25 offline verification](tickets/epic-25-proof-you-can-run-w10/epic-25-proof-you-can-run-w10-retrospective.md) | done | Frontmatter **rejected**; later operator-delegated acceptance with residuals, 2026-12-10; no-skip T3 exit remains unproven. |
| [E26 Worker fleet](tickets/epic-26-worker-fleet-w11/epic-26-worker-fleet-w11-retrospective.md) | done | Frontmatter **rejected**; later operator-delegated acceptance with residuals, 2026-12-10; live platform witnesses remain limited. |
| [E27 reasoning adapter](tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter-retrospective.md) | done | **accepted-with-open-items**; operator's 2026-12-14 scope decision overrides historical rejection. |
| [E28 Spirit evaluation](tickets/epic-28-spirit-prompts-and-evaluation/epic-28-spirit-prompts-and-evaluation-retrospective.md) | done | Frontmatter **rejected**; final 2026-12-12 update supersedes earlier acceptance status and says **accepted with residuals** under rescope. |
| [E29 residual closure](tickets/epic-29-residual-closure/epic-29-residual-closure-retrospective.md) | done | **accepted** under operator standing delegation with residuals. |
| [E30 prompt adoption](tickets/epic-30-spirit-prompt-adoption/epic-30-spirit-prompt-adoption-retrospective.md) | done | **accepted**. |
| [E31 model identity and profiles](tickets/epic-31-model-identity-and-profiles/epic-31-model-identity-and-profiles-retrospective.md) | done | **accepted-with-open-items**. |
| [E32 reasoning intent and replay](tickets/epic-32-reasoning-intent-and-replay/epic-32-reasoning-intent-and-replay-retrospective.md) | done | **accepted-with-open-items**. |
| [E33 provider dialects](tickets/epic-33-provider-dialects/epic-33-provider-dialects-retrospective.md) | done | **accepted-with-open-items**. |
| [E34 continuations](tickets/epic-34-continuations/epic-34-continuations-retrospective.md) | done | **accepted-with-open-items**. |
| [E35 adapter residuals](tickets/epic-35-reasoning-adapter-residuals/epic-35-reasoning-adapter-residuals-retrospective.md) | done | **accepted-with-open-items**. |
| [E36 capture tooling and prompt evidence](tickets/epic-36-vendor-captures-and-system-prompt-evidence/epic-36-vendor-captures-and-system-prompt-evidence-retrospective.md) | done | **accepted-with-open-items**, under the 2026-12-19 reduced scope. |

All 14 retrospectives exist. E23–E26 and E28 have rejected historical machine verdicts, but their later recorded, qualified operator acceptance or rescope is the applicable disposition; E27's historical rejection was also superseded by a specific operator decision. These do not materially invalidate a retained initiative requirement under those decisions, although E25 and E26's unproven live/no-skip aspects remain explicit limitations, not demonstrated capabilities. No retrospective is missing.

## Board and traceability

Read-only `uv run --quiet _bmad/method/scripts/tickets.py status`, `trace`, and `next` were run from the worktree on 2026-12-19. Status reports all 14 epics done, 62 done stories and four dropped stories; no status/state drift, ready entries, unrefined epics, ordering conflicts, or unpinned/undeclared dependencies. `next` reports empty ready-to-refine, ready-to-start, in-progress, blocked and dependency-conflict lists. Initiative trace declares R1–R9, with `uncovered_ids`, `dangling_covers` and `covers_drift` empty.

Trace is **not globally clean**: it reports literal plan-ID `plan_coverage` gaps across epics and E27's epic-local uncovered R3. These are pre-existing metadata/legacy conventions, not evidence of missing retained initiative coverage: E27's R3 is its post-GA scope, explicitly re-homed by the 2026-12-14 decision to E31–E34 under initiative R9; each is now done. Plan links and acceptance records remain the evidence rather than the literal ID check. No trace metadata was changed.

## Verification evidence

- This review ran `env -u CI CARGO_TARGET_DIR=/mnt/build/cargo-maos-e314 cargo run -q --locked --offline -p xtask -- check-kernel-baseline`: **PASSED**, 29,349 source lines in 89 files, pin 29,349. Compiler warnings were emitted.
- This review ran `git diff --stat e64da496..HEAD -- crates/maos-kernel-core xtask/kernel-core-baseline.toml Cargo.toml Cargo.lock wit .github`: **empty**. Contrary to the anticipated approved kernel fixture change, none appears in this exact range and path set; do not infer a fixture diff from it. The [E36 retrospective](tickets/epic-36-vendor-captures-and-system-prompt-evidence/epic-36-vendor-captures-and-system-prompt-evidence-retrospective.md) records the same observation for its earlier endpoint.
- [E36 final verification](tickets/epic-36-vendor-captures-and-system-prompt-evidence/evidence/final-verification-2026-12-19.md), at code `cd455129` and ticket commits through `90fc3492`, reports formatting and kernel checks passed, 1,421 xtask tests passed, 325 provider library tests passed, domain and other targets green, and 2,139 `maos-bin` passes with eight failures. The [E35 baseline comparison](tickets/epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md) has the identical eight failing names; both set differences are empty. This supports **no new failing test names**, not a clean suite or proof that every possible regression is absent. These historical tests were not rerun by this review.

## Open limitations and non-blockers

- Hosted CI, `xtask prepush`, container image size, exact-landing review, and applicable hosted/macOS or release legs are not established by this review; E36 final verification explicitly did not run the first three. Merge and push were done after this review, on 2026-12-20, without a PR: the final scope was merged into `origin/main` by fast-forward push as `26de9f48` (our 31.4–36 implementation supersedes the earlier 31.4–32.1 implementation on that line), and local planning commits followed as `0b46de61`. The first hosted `discipline` runs on those commits were red: JSON key order of provider request bodies depended on `serde_json/preserve_order` (enabled by `cedar-policy-core` in whole-workspace builds), the `check-pub-field-constructors` gate did not see `InferenceRequest::new`, `erasure_live_20_11` no longer compiled, and the container image exceeded its NFR-Ops-14 bound; the operator approved raising that bound to 154,360,178 B on 2026-12-20. The fix landed as separate commits on `main` the same day. The `check-multi-tenant-loom` failure in `spawned_swap_20_9` was one timing failure that passed 10 of 10 on rerun. Release/tag approvals and E23/E26 release holds remain separate.
- No live vendor capture exists. Synthetic fixtures stay labelled synthetic; neither continuation nor wire-fact vendor interoperability is verified. The cancelled 36.4–36.7 work and production-golden replacement are not outstanding closure requirements or authorized spend.
- The eight baseline `maos-bin` failures remain: seven T2/cgroup/sandbox-related tests and one signed-manifest installation test, as named in the final verification. They are not repaired by equal failure sets.
- E23's TLS validity-clock/rotation and Butler residuals, E25's provisioned-host no-skip evidence, E26's live Worker and quota witnesses, E28's Orchestrator/Hello and evaluation provenance limits, and the other retrospective residual registers remain as recorded. See their linked records for owners, triggers and precise boundaries; proposed role owners are not necessarily confirmed individual assignments. E28's Mira/Nash production adoption was subsequently completed in E30.
- E31–E36 retain their recorded open items and specific operator exceptions, including synthetic-only continuation evidence, audit/system-prompt limits, and bounded offline capture schema/privacy limitations. The 42 delegated model-profile steward decision rows were ratified by the operator; that ratification is not a general future approval or a substitute for unperformed human review.

**Blockers:** none identified against the retained, operator-qualified scope. Optional future evidence or release work requires its own authorization and must not be represented as completed here.
