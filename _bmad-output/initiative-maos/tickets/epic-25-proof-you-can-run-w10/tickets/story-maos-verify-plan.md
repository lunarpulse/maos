---
title: 'maos verify'
type: feature
ticket: 1
created: '2026-12-08'
status: ready-for-dev
baseline_revision: '49addb732179e54ca212a0aa3e26bd6c9175c631'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: []
---

# 25.1 — maos verify

## Intent and boundaries

Give the buyer a signed account of **what this installation actually checked**, including what it could not check. Own [R1 / FR75](../epic-25-proof-you-can-run-w10.md#requirements), [leaf AC1–AC3](story-maos-verify.md#requirements) and the epic’s **one** exit, `maos verify --offline`. Publish the verdict IDs, meanings, limits and evidence command for 25.2; do not write its control map. No new dependency, feature, WIT surface, external standard, xtask gate, network service or Spirit-contract change. No cargo, source checkout or test binaries required on the buyer’s machine.

**Ordering:** `after: []` means no sibling prerequisite, not dispatch approval. Both entries stand independently; 25.2 cannot cite a green command until 25.1 lands. External 21-10 callable API is present (below). The [Epic 24 file](../../epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9.md) requires its outgoing retrospective at line 41; line 56 is the *incoming* Epic 23 preflight and line 139 the adopted build policy. No completed E24→E25 preflight or E24 closure at this base. Hold dispatch for both, operator rulings and re-pin evidence to the actual landing. The [Epic 23 retrospective](../../epic-23-standards-interop-w8/epic-23-standards-interop-w8-retrospective.md#carry-into-epic-24) distinguishes local evidence from formal closure and requires reached, hash-restored plants.

## Re-measurement (old → current)

- Frozen source under `_bmad-output/initiative-maos/archive-v6/`: `planning-artifacts/epics/epic-25-proof-you-can-run-w10.md:36–44,54–57` is the story keyed `25-1-maos-verify`; no separate archived implementation leaf for this key. `implementation-artifacts/sprint-status.yaml:433,472` distinguishes merged predicates from full ledger closure and records the historical backlog item.
- No top-level verify: `crates/maos-bin/src/verbs.rs:92–140` → `:58–70,90–157` (also Workflow and Serve). Nested backup verify `crates/maos-bin/src/main.rs:1607` → `:1609` → `:1775,1794`; not audit-bundle verification. Dispatch surfaces `main.rs:1693–1703,2063–2188`. Absence is a source finding, not a run.
- **21-10 callable: yes, all fourteen.** `implementation-artifacts/21-10-invariant-ledger-proofs.md:67,85` in the archive specifies `check(&Observation) -> Result<(), Violation>`. `crates/maos-bin/Cargo.toml:57` is a normal dependency; `crates/maos-domain/src/lib.rs:15` and `src/invariants/mod.rs:7–20` export the modules. Production definitions under `crates/maos-domain/src/invariants/`: `i1.rs:301`, `i2.rs:83`, `i3.rs:77`, `i4.rs:73`, `i5.rs:90`, `i6.rs:61`, `i7.rs:83`, `i8.rs:202`, `i9.rs:230`, `i10.rs:267`, `i11.rs:60`, `i12.rs:68`, `i13.rs:114`, `i14.rs:60`. No predicate extraction needed. **Callable ≠ observed:** e.g. I9 consumes scan counts (`i9.rs:216–230`), not a scanner. A passing empty vector or fabricated matching counts are not evidence. The tracker’s asserted ledger is not 14 guarantees.
- `crates/maos-eval/fixtures/t3-escape-corpus-v1` → unchanged directory, five categories **not five passing tests**. `crates/maos-eval/tests/t3_network_escape_executor.rs:4–5,341,449`: 24 executable cases plus one documented withdrawal from the original 25; accounting and enforcement are separate tests. `crates/maos-eval/src/t3_escape_corpus.rs:43` loads a directory; it does not execute it. `crates/maos-bin/Cargo.toml:146,151` puts eval under **dev** dependencies. Do not promote its benchmark feature or ship a test harness as the installed verifier.
- Existing normal dependencies: audit/domain/ring (`crates/maos-bin/Cargo.toml:55,57,117`). Audit authenticity: `crates/maos-audit/src/sealed_export.rs:296,336` signs/verifies bundles and `:632` canonicalizes values. Report signatures are a separate purpose. `crates/maos-domain/src/audit_key.rs:31,46,121` provides local seed loading, public-key derivation and permissions checks. Do not use backup consistency, a bundle-supplied public key alone, or release-signature success as an audit verdict.

## Decisions — ruled

| ID / question | Options | Recommendation and evidence |
|---|---|---|
| D-25-1-01 — what did a predicate observe? | A: use bounded local production-path exercises in isolated state, or install records when the predicate requires those; label source, scope and missing evidence per ID. B: require existing host history for every predicate; fresh hosts cannot complete. | **A.** FR75 says *own install*; pure `check` functions do not gather observations. Do not claim an exercise inspected the buyer’s prior history. No fixture-only substitute for an unavailable measurement. |
| D-25-1-02 — how are skips allowed? | A: repeatable exact stable leg ID on this invocation. B: explicit local per-posture list of IDs read at startup. | **A.** AC2 permits skips, not silent defaults. No wildcard, no implicit posture exemption, no waiver of FAIL, invalid IDs, report errors or tampering. Include allowance and reason in signed result. |
| D-25-1-03 — signing identity and destination | A: use configured local host audit signer with a distinct verify-report signature context; atomically publish in the local state directory. B: dedicated provisioned local report identity and operator-selected destination. | **A.** Installed loader and canonicalization already exist. Provision an isolated throwaway host identity for the hermetic run, never a shipped seed. Missing signer is a command failure, not an allowed skip. Print report location and public fingerprint; trust comes from independently provisioned public identity. |
| D-25-1-04 — how does installed corpus execution get its assets? | A: ship a pinned, version-matched read-only local corpus and existing confined verification assets with the artifact. B: require a separately provisioned version-matched offline evidence pack. | **A.** The loader needs files and the actual enforcement witness is currently test-side. Neither choice permits fetching images, building a probe on demand, executing caller-supplied commands, or equating parse-only with enforcement. Missing verified substrate is SKIPPED; a modified asset is FAIL. |
| D-25-1-05 — which audit bundle? | A: verify the configured local export against the trusted local exporter identity; for the clean hermetic install, provision an authentic isolated host export before invocation. B: produce an isolated export on demand from a local audited operation and verify it, explicitly labelled as a self-test. | **A.** `verify_bundle` accepts a separately provided key. Silently replacing a broken/missing buyer export with a new good sample would mask a real condition. |

- D-25-1-01 — RULED 2026-12-08: A as recommended — use bounded local production-path exercises or required install records; label source, scope and missing evidence per ID.
- D-25-1-02 — RULED 2026-12-08: A as recommended — allow skips by repeatable exact stable leg ID on this invocation.
- D-25-1-03 — RULED 2026-12-08: A as recommended — use the configured local host audit signer with a distinct verify-report signature context and atomic publication in the local state directory.
- D-25-1-04 — RULED 2026-12-08: A as recommended — ship a pinned, version-matched read-only local corpus and existing confined verification assets with the artifact.
- D-25-1-05 — RULED 2026-12-08: A as recommended — verify the configured local export against the trusted local exporter identity; provision an authentic isolated host export for the clean hermetic install.

## I/O and edge-case matrix

| Given / when | Required result |
|---|---|
| Installed healthy host, complete local inputs; run from an unrelated empty working directory | Print I1–I14 once each, corpus outcomes matching the pinned inventory (withdrawal explicitly identified with its historical reason, not counted as executed), and verified audit result. Report includes binary version, effective host posture, source/scope, reasons, allowances and those exact verdicts. Verify signature over all fields before accepting; exit 0. |
| An observation or local runtime is unavailable; another leg fails | Keep evaluating independent legs. Print SKIPPED with stable ID and specific safe reason; print FAIL for the failed check. Default nonzero. Allowing only the missing ID can clear only that skip, never a failure. Never suppress a missing row. |
| No signer, wrong bundle key, changed signed bytes, or unwritable destination | Nonzero; no unsigned success, stale file advertised as new, partial final report, key bytes, raw untrusted diagnostic or secret in output. Keep the old complete report if replacement fails. When signing works, preserve failing leg outcomes in the new report. |
| Network configured but unavailable; empty caches and local inputs sufficient | Same meaningful verdicts without remote fallback, DNS, image pulls, external KMS, exporter dial or daemon boot. A missing local input remains missing. Offline proof controls distinguish no connection attempted from a failed connection that was ignored. |

## Slices, acceptance and focused verification

Commands below are landing instructions, not runs at planning time. `verify_25_1` is the planned focused bin integration target, not an additional epic exit. Implement the ruled branches only.

1. **S1 — inventory and observations (AC1).** In `maos-bin` assemble an explicit I1–I14 inventory. For each ID map the actual typed fields to their local producer or isolated host operation, minimum nonempty evidence and recorded limit. Reuse domain checks unchanged. Exercise a real violation and absence for each adapter using bounded local input; reject fabricated or vacuous evidence. Do not infer install-wide enforcement from a sample. Agree stable IDs with 25.2.
2. **S2 — existing defensive checks (AC1/2).** Package and version-check the approved local assets; reuse existing confined validation only, never run corpus content outside its established isolation. Preserve existing safety preconditions; classify an unavailable substrate separately from an enforcement mismatch. Validate the exact inventory, not a nonzero count. Call the real sealed-bundle verifier on local data with independently trusted public key. No change to predicates, audit internals or kernel. Pin packaging manifest and versioned asset list before implementation; exercise from installed layout, not repository paths.
3. **S3 — CLI, aggregation and report (AC1/2/3).** Add verify to both existing dispatchers before daemon/adapters start. Bind default and `--offline` to local inputs; use one inventory for stdout and the signed payload. Evaluate all legs, apply the ruled skip policy, then sign and publish; only then return success. Report-signature verification must fail if version, posture or any verdict changes, even when substituted with another valid-looking value.
4. **S4 — artifact proof (after S1–S3).** Stage only installed files, trusted local host inputs, confined runtime assets and a temp writable state directory. No checkout, developer credentials, live clock dependency or paid services. Use a fresh locally generated key and an authentic isolated export. Check these original criteria:
   - **AC1 — command and signed report.** Given the fully provisioned isolated host, run **`maos verify --offline`** without skip allowances; require exit 0, complete exact ID inventory, expected observations and independent signature verification. `cargo test --locked -p maos-bin --test verify_25_1 signed_inventory -- --exact` checks stdout/report agreement, the withdrawn classification and rejection of tampering/wrong key. Also check the existing surface contract with `cargo test --locked -p maos-bin --test verb_table_15_3`. **Plant P1 (S3):** omit I14 from the production inventory; exact-ID assertion, not signature parsing, must turn red.
   - **AC2 — missing leg.** `cargo test --locked -p maos-bin --test verify_25_1 skip_policy -- --exact`: remove one required local input. Assert SKIPPED with reason in console and signed report, continued independent checks and nonzero; repeat with the ruled allowance for that ID, then with another failure present. Only the exactly allowed, otherwise healthy case succeeds. **Plant P2 (S3):** count an unallowed skip as success; the default exit assertion must turn red.
   - **AC3 — no network.** `cargo test --locked -p maos-bin --test verify_25_1 offline_artifact -- --exact`: exercise the installed command under external-egress denial with a local observer for attempted remote I/O, no ambient proxies/services and no remote credentials. Require successful complete local proof, zero attempted outbound calls by verifier/helpers (distinguish confined corpus observations from verifier dependencies), no silent download on a missing asset. Run on network-capable build as well as dispatch-checking air-gap: compile-out alone cannot prove the network build. **Plant P3 (S3):** route offline asset lookup through an observed remote resolver; the attempt counter/denial witness must turn red without sending traffic externally.

## Review, cost and landing

**Review tier: Light by projected diff, not by subject matter.** S1/S3 and S4 change `crates/maos-bin/{src,tests}` outside `cross_team_consent.rs`; S2 uses unmodified audit and containment APIs and existing corpus/packaging assets. No planned slice edits a glob in `docs/testing/trust-boundary-paths.txt:5–26`. Calling `maos-audit` is not editing it. Inspect actual diff including packaging at landing: any matching path (including release workflow, audit, escape detector, lockfile or repin script itself) changes tier to **Full**, one different-family static review, at most two correction rounds, surviving findings recorded. Do not count planned review as completed independent evidence.

Follow `docs/testing/proof-contract.md:28–35,95–109` and Epic 24 build policy. Build once; tests invoke built binaries, never cargo/rustc. Use controlled local state, bounded waits and focused assertions within the per-binary 30 s default; if actual confined execution exceeds budget, use the existing expensive-test accounting, not a weaker PASS. Three plants total, one batch on one local image, one mutation at a time from green; record reached assertion, wall time, hash restore and green rerun. Timeout/unrelated red is not evidence. One final local story suite against pinned known reds; CI deferred to release. Record exact artifact/revision and outcome separately from hosted, independent, release or closure claims.

**Forecast [INFERENCE], production only:** read the two dispatch paths, fourteen existing predicate entry points, test-only corpus accounting/execution and sealed-bundle/signing APIs above. Kernel **+0 tokei** in every slice, 22,868 → 22,868 (132 below alarm, 1,132 below envelope). S1 observation adapters +0.25–0.50 kloc; S2 asset binding, verification and packaging-side Rust +0.15–0.35; S3 CLI/report +0.12–0.25; S4 production +0. Total +0.52–1.10 kloc outside the kernel, excluding tests/assets. Remeasure after the observation map and asset contract, rather than charging unimplemented evidence collection to the kernel. Landing measures `check-kernel-baseline --json` and `kloc-check --json`; if a governed pin changes use `scripts/repin.py` and record the HISTORY row in that same commit. No prototype or budget exception.

**Risks / deferred:** A packaged predicate can be callable without a usable producer; missing evidence must never pass. A method withdrawal is not a blanket allowance for unexecuted cases. Hermetic exit remains owed until a full provisioned run without skip allowances succeeds. Keep the control map, ledger promotion, remote attestation, provider availability, release/tag and E24 formal closure outside this story.

## Implementation Notes

**Built (lane-2 worktree, branch `bmad/e24-lane2`, uncommitted at time of writing).**
- `crates/maos-bin/src/verify.rs`: `maos verify [--offline] [--allow-skip <leg-id>]…` — one leg inventory (`leg_ids()`: `invariant.i1`..`i14`, `corpus.inventory`, `corpus.enforcement`, `audit.bundle`), evaluated to completion, printed once and signed with the host audit signer under a distinct verify-report context; atomic publish in the state directory and re-verification from disk before success is printed. Exact-ID skip allowance only; FAIL, bad signer, bad bundle key and unwritable destination are never allowed.
- `verify_exercises.rs`: I1–I14 observation producers over bounded isolated local exercises (a real violation and an absence per adapter; unavailable observation → SKIPPED with reason). `verify_corpus.rs`: pinned asset manifest (`crates/maos-bin/verify-assets.manifest`, assets under `crates/maos-bin/verify-assets/`), I9 scan record, exact corpus inventory (withdrawn case named, not counted as executed) and confined enforcement leg; a missing asset dir is SKIPPED, a modified asset FAIL.
- Wiring: `verbs.rs` / `main.rs` / `lib.rs` (both dispatchers, before daemon start); `env_contract.rs` registers `MAOS_VERIFY_ASSETS`, `MAOS_VERIFY_AUDIT_BUNDLE`; `verb_table_15_3.rs` surface 11→12; `cohort_daemon_smoke_13_5c.rs` roster lists the three new files (67→70) and whitelists `verify_exercises.rs` for `manifest_scopes` (throwaway in-memory policy tables in isolated exercise state, never the daemon's).

**Verification (local, one image, `CARGO_TARGET_DIR=/mnt/build/cargo-maos-e24b`).** `cargo check --workspace --all-targets` green; `verify_25_1` 5/5 (`signed_inventory`, `skip_policy`, `offline_artifact`, `report_failures_leave_no_unsigned_success`, `manifest_matches_sources`); `verb_table_15_3` 7/7; `cohort_daemon_smoke_13_5c` 9 passed, 1 ignored (live Postgres). Hosted CI not run.

**Plants (one at a time from green, sources hash-restored, green rerun 5/5).**
- P1 omit `invariant.i14` from `leg_ids()` → `signed_inventory` red at the exact-ID assertion (verify_25_1.rs:275), 16 s wall.
- P2 count an unallowed skip as success → `skip_policy` red at the default-exit assertion (left 0, right 1; :439), 17 s.
- P3 resolve offline asset lookup through the proxy endpoint → `offline_artifact` red at the attempt counter (2 ≠ 0; :666), 18 s; traffic went only to the loopback observer.

**Residuals.** The hermetic exit (full provisioned run with no skip allowances) holds only where the confined T3 substrate is provisioned; `signed_inventory` allows the enforcement leg when it is not. No E24→E25 preflight or E24 closure exists at this base; dispatch/closure and the Review-tier diff inspection (Light vs Full) remain for the orchestrator. Release-artifact packaging of `verify-assets` into `share/maos/verify` is not implemented here; the tests stage that layout.
