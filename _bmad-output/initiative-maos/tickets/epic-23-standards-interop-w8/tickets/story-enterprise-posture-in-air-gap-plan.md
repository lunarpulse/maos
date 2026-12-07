---
title: 'Enterprise posture in air-gap'
type: feature
ticket: 6
created: '2026-12-06'
status: done
baseline_revision: 'f41f79bb'
route: full
route_source: auto
risk: high
review: 'two independent reviews 2026-12-06; closable with listed changes'
review_source: 'orchestrator-assigned reviewers'
lenses_ran: [spec, security, tests, docs]
review_loop_iteration: 2
context: []
---

# Enterprise posture in air-gap

<!-- The draft below was written from the 23.4 worktree (head f3296e33, which carries uncommitted 23.4 work); the "Plan facts" cites are from that tree and several differ here (base f41f79bb): ent-1 :206 not :219, no `maos-siem/tls-sink` member in `online-adapters`, the profile CI step ends near :703. The Implementation Notes, Open D-rows and Verification sections are the current record. -->

## Intent

**Problem:** An operator in an enclave with no route out cannot yet read, or rely on, a statement of which enterprise controls (static-key SSO, at-rest seal, SIEM file sink) work with zero outbound connection attempts, which online adapters exist, and what each does when configured anyway. The existing netns witness runs only the plain replay session, never with enterprise variables set. Several documents still describe the retired `air-gap`-feature design.

**Approach:** Per the frozen design (`_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-6-enterprise-posture-in-air-gap.md`, D-23-6-01…11 confirmed as recommended, all A): deploy the shipped default build in a network namespace; prove the posture in a profile without `online-adapters` (`--no-default-features --features network,wasm-host`); add a posture boot line and a `--version` features line; add a second netns workload with the posture set; add a data-driven removability matrix; fix the contradicting docs (EN and KO).

## Boundaries & Constraints

**Always:** Preserve original AC1–AC7 and the later rulings (the frozen story governs; this plan only sequences it). Tests deterministic, no sleeps or elapsed-time assertions, every wait bounded. One negative plant at a time, recorded, removed, grep-verified absent. A hosted leg is never claimed from a local run. No secret, machine path or private evidence in the public repository; the witness key pair and master key are generated per run and never committed.

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

Residuals: netns witness and its hosted plants not run; cargo deny advisories fail identically on clean base and candidate (pre-existing wasmtime advisories); shellcheck not run (not installed); LOW findings L2, L4, L5, L7, L8 and L12 remain open. AC6 integration with 23.4 and the 23-6.b hold-row rewrite remain landing-time obligations.

**Never:** Add a feature, dependency, workspace member, env variable or CI file beyond the frozen design (D-23-6-06 and -09 add none beyond the boot/version lines; D-23-6-07 A keeps private-CA https held). Grow `maos-kernel-core` or `maos-domain`. Allowlist loopback or any destination in the trace classifier (D-23-6-05 A; AG-1 rule). Claim hosted evidence from a local run.

## Plan facts re-measured at the baseline (what already exists)

| Item | Finding at `f3296e33` |
|---|---|
| Feature graph | `crates/maos-bin/Cargo.toml`: `default = ["network", "online-adapters", "wasm-host"]` (`:15`); `online-adapters = ["network", "maos-secrets/http-kms", "maos-sso/discovery", "maos-siem/tls-sink"]` (`:35`) [`maos-siem/tls-sink` is 23.4-WIP: the frozen design pre-dates it]; `air-gap = []` (`:36`); `maos-secrets` non-optional (`:67`). So 23.2 (`maos-sso/discovery`) and 23.8 are on the base; 23.4's member is not yet landed. |
| Module gating | `enterprise_identity` is `#[cfg(feature = "network")]` (`crates/maos-bin/src/lib.rs:48-49`): the posture exists in every `network` build and no other. |
| Compile-shape build | `air_gap_run` refuses with `BuildShapeUnsupported` (`main.rs:1570-1572`); no posture there by design (D-20-2-01 A). |
| Posture boot line | `main.rs:2359`: `sso={}, kms={}, siem={}` exists. There is no compiled/configured adapter line and `print_version` prints only `maos <version>` (`verbs.rs:337-339`): AC4 / D-23-6-09 A is all new. |
| CI profile step | `discipline.yml:662-692` (`check-composition-root-completeness`): `cargo check ... --no-default-features --features network,wasm-host` and only the `online_adapters_23_0` tests (`:689-692`). No `airgap_posture_23_6` run. |
| Existing test | `crates/maos-bin/tests/online_adapters_23_0.rs` (pins the umbrella members; will need the 23.4 member updated by 23.4, not by this story). `airgap_posture_23_6.rs` does not exist. |
| Netns witness | Job `air-gap-netns-witness` (`discipline.yml:5029`, also listed as a needed job at `:5623`, `:5783`, `:6126`: do not rename). `tests/air-gap-netns-corroborate.sh` (54 lines) runs only the replay workload `maos init` + `maos shell` with `@hello-spirit hello`; its workload exports no `MAOS_SSO_*`, `MAOS_KMS_*` or `MAOS_SIEM_*` (`:14-17`), so "posture set, zero attempts" has never been witnessed. `tests/air-gap-trace.py` (57 lines) counts every `AF_INET`/`AF_INET6`/`<TCP|UDP>` line (`:14`), loopback included; it has `rows`, `canary` and `workload` modes and no kind-30 counter. |
| Runbooks | `docs/runbooks/ag-1-air-gap-deployment.md` (81 lines; correct on D-20-2-01 A, no enterprise section). `docs/runbooks/ent-1-enterprise-daemon-posture.md:219` still says air-gap builds cannot take the posture and that `maos-secrets` is compiled out (false for `maos-secrets`; the compile-shape build has no posture because it cannot boot). The file has uncommitted 23.4 edits. |
| Docs-site | `docs-site/docs/deploy/air-gap-deployment.md` and `topology.md` exist, with KO counterparts under `docs-site/i18n/ko/docusaurus-plugin-content-docs/current/deploy/`. The frozen design records them as contradicting D-20-2-01 A (`--features air-gap` as the security boundary, invented scopes); I did **not** re-read their bodies for this draft `[INFERENCE]` that the frozen finding still holds. |
| Release gate | `git tag` shows `v1.0.0` as the newest release tag; there is no `v1.1.0`. The epic says E23 merges wait for the `v1.1.0` tag (epic line 39). |

## Work list

1. **T0 preconditions (offline-capable).** Re-measure every cite of the frozen story (it was written at `38f5f426`); run the AC7 `cargo check` build shapes on the base; run the D-23-6-04 A workload once **outside** a namespace to confirm the one-shot `MAOS_ONE_SHOT=hello-spirit` mints a governed token with `MAOS_SSO_ASSERTION` set and writes a kind-30 `identity.asserted` row. Recorded fallback: if the T0 one-shot cannot mint the governed token, STOP and report for an operator ruling; a shell-workload fallback is allowed only with that ruling.
2. **Posture visibility (AC4, D-23-6-09 A).** One boot line `compiled: <list|none>; configured: <list|none>` (compiled from `cfg!`, configured from the presence of each adapter's variables, never a value) beside `main.rs:2359`; a `features:` line in `print_version`, with the compile-shape `main()` choosing either unchanged output or `features: none` (one choice, recorded). `verb_table_15_3` and packaging version greps must stay green. Offline-implementable.
3. **Profile tests and removability matrix (AC1, AC3).** New `crates/maos-bin/tests/airgap_posture_23_6.rs`: (a) subprocess boot in the profile with static JWKS, local master key, `MAOS_SIEM_FILE`, encrypted-file backend, asserting `sso=true, kms=true, siem=true`, `compiled: none` and a new kind-30 row; (b) in-process seal round trip and a redacted SIEM file record through `EnterpriseRuntime`; (c) expired assertion: no kind-30 row, typed refusal; (d) a data-driven matrix, one row per landed online adapter (KMS endpoint, discovery issuer, and with 23.4 the SIEM endpoint `siem_endpoint_unsupported_build` once it lands), asserting the ruled outcome with zero connections to a loopback fixture listener (accept counter 0). ES256 test key via `ring`, generated in the test. Plus the CI profile step gaining the exact pass-count run. Offline-implementable and offline-runnable by the orchestrator; the proven-red plants (enable `online-adapters`; wrong-key assertion; KMS adapter outside the umbrella) are local, one at a time.
4. **Enterprise witness script and trace extension (AC2).** Second workload in `tests/air-gap-netns-corroborate.sh` (runtime key pair via `python3-cryptography`, ES256 assertion with `iat = now-5s`, `exp = now+600s`, random master key, files under the scratch `HOME`, private key and master key deleted before the artifact upload) and a kind-30 counter mode in `tests/air-gap-trace.py`. Writing the files and `bash -n` / `python3 -m py_compile` are offline; executing under a namespace is not (below).
5. **Docs EN and KO (AC5).** New "Enterprise posture in the enclave" section in AG-1 (the control table, the DNS rule, the unreachable-endpoint consequence, the D-23-6-06 matrix, static-JWKS rotation and the zero-leeway time-source requirement, the operator-built profile and its support statement, what the witness proves and does not); `ent-1` `:219` corrected; `docs-site` air-gap and topology pages rewritten with KO counterparts in the same change (KO coverage gate); `docs/reference/kms-wire-v1.md` wording; `run-maos` link texts. Every sentence must trace to a test, a code line or a claim-boundary row. Offline-implementable; the docs-site build and KO gate are hosted-or-orchestrator legs.
6. **Records (AC6)** by the integration owner at landing: ADR-051 amendment, ADR-057 note, `RELEASE-HOLDS.md` rows and the 23-0.c successor column. Hot files (`main.rs`, `verbs.rs`, `RELEASE-HOLDS.md`, ADR-051, `ent-1`, `discipline.yml`) need one integration owner and now also carry 23.4's uncommitted edits `[INFERENCE: conflict risk, from git status]`.

## Offline versus hosted-only

| Leg | Offline (this host or the orchestrator) | Hosted-only |
|---|---|---|
| Boot/version lines, profile tests, matrix, local proven reds, `cargo check` shapes, fmt, script syntax | yes | CI re-runs them |
| Docs EN/KO text and docs-site build and coverage gates | yes; local results recorded below | CI re-runs them |
| Netns witness with the posture set: zero `AF_INET`/`AF_INET6` attempts, **loopback included** | script and trace code only; execution needs `sudo -n unshare -n`, `setpriv`, `strace`, which the frozen story records absent on the authoring host and which I did not re-probe | yes: first evidence is the first hosted run of `air-gap-netns-witness` (budget one round) |
| Three hosted negative plants: existing `--plant-outbound`; product plant setting `MAOS_KMS_ENDPOINT` to a public literal HTTPS address; expired assertion failing the kind-30 check | expired plant run outside a namespace; public-endpoint plant not run outside a namespace | each hosted run once on the PR branch, recorded with its hosted run id, then removed |
| `lo` state in a fresh namespace on the runner | no | hosted `[INFERENCE]` that `lo` is down; the frozen story lists it unverified |
| Stripped size against `tests/integration/release-size-limit` | measurable only after a release build on the orchestrator | final number on landing |

## Dependency edges

`after: [2]` (tracker: OIDC discovery, 23.2). 23.2's `maos-sso/discovery` member is already on the base (`Cargo.toml:35`), so the start condition of D-23-6-03 A is met in the tree `[INFERENCE from the Cargo member, not from a merge record]`. 23.6 also reads the merged external-KMS story (23.8). 23.4's `maos-siem/tls-sink` member is an uncommitted edit of another story; the matrix row for the SIEM endpoint belongs to whichever of the two lands second. 23.1, 23.3, 23.5 each add their own matrix and witness rows in their own PRs (D-23-6-03 A). Release hold: epic line 39 and the 23.4 / 23.1 plans say merge only after the `v1.1.0` tag.

## Operator question (single)

**Q1.** The story's leaf says formal release closure and the `v1.1.0` tag precede E23 work resuming, while other E23 stories (for example 23.4, whose plan says "merge only after v1.1.0 tag and other release gates; hosted runs after tag") were cleared for local work with merge after the tag. May 23.6 be implemented locally now, with merge and all hosted runs only after the `v1.1.0` tag?

| Option | Consequence |
|---|---|
| **A. Local implementation now; merge and hosted runs after the tag.** Items 1–5 proceed on a branch; no push, no hosted witness, no landing before the tag. | Same treatment as 23.4 and 23.1: parallel offline progress, and the hosted witness (the only evidence for AC2) still runs once, after the tag. Cost: the branch conflicts with 23.4 on hot files and must be rebased after the release; the matrix SIEM row depends on 23.4's order of landing. |
| **B. Wait for the tag before any 23.6 code.** | No rebase or ordering risk with release work, but the long hosted-only legs start only after the tag, and the plan checkpoint and docs cannot be reviewed meanwhile. |
| **C. Docs and plan only now; code after the tag.** | Halfway: the EN/KO docs can be reviewed early, but they describe a boot line and a witness that do not exist yet, so the docs claims cannot be traced to tests until code lands (the frozen rule that every runbook sentence trace to evidence is not met). |

**Recommendation: A.** It is the already-applied precedent for sibling E23 stories, it changes no release artifact before the tag, and it keeps all claims unmerged until hosted evidence exists. Under A the T0 stop condition above still holds.

## Tasks & Acceptance

Unchanged from the frozen story (T0–T7, AC1–AC7); this plan adds only the sequencing above. Q1 is RULED option A (2026-12-06): implement locally now; merge, hosted legs, tag and release stay deferred. Status `done` is qualified by the local-evidence ruling and residuals in Boundaries & Constraints; it does not claim hosted CI or landing.

## T0 finding (by reading; the positive test confirms it locally)

The T0 token fallback was not needed. The one-shot `MAOS_ONE_SHOT=hello-spirit` arm mints through the governed path: `issue_enterprise_governed_capability(..., spirit_pid = 0, ...)` (the `hello-spirit` arm of `main.rs`, after the `identity` row) calls `issue_governed_capability` (`worker_spawn.rs`), which, when `enterprise_runtime.sso_configured()`, reads the assertion with `assertion_supply::supply(0)` (no turn scope exists for pid 0, so it returns the process environment's `MAOS_SSO_ASSERTION`), verifies it, mints, then `persist_identity_asserted` appends the kind-30 row (`append_identity_asserted`) to the Transparency Log under `MAOS_HOME`. The enterprise runtime is built from the environment before every one-shot dispatch (`main.rs`, `EnterpriseRuntime::from_env`). No shell workload fallback was implemented. Orchestrator-observed 2026-12-06: `airgap_posture_23_6` boots exactly this arm with SSO set and passes (one kind-30 row at pid 0). The hosted witness run of the same arm is still owed.

## Implementation Notes

Written in this candidate (uncommitted). Review round 1 fixes are folded in below.

- **AC4.** `enterprise_identity::online_adapters_line` / `online_adapters_line_from_env` and an `ONLINE_ADAPTERS` table (`kms-endpoint` ← `MAOS_KMS_ENDPOINT`, `oidc-discovery` ← `MAOS_SSO_DISCOVERY_ISSUER`); `main.rs` prints the line before the KMS selection, so a boot that refuses its configuration (exit 78) still shows it; a boot that does not reach the composition root (`init`, `--help`, `--version`) does not. `verbs::compiled_features` and a two-line `print_version` (`maos <version>`, then `features: <comma list>`; the compile-shape `main()` shares the function and prints `features: none`, the one recorded choice). `verb_table_15_3::version_flag_prints_the_version_line` was updated: it pinned the exact one-line output, so the frozen note "compares against `print_version` itself" no longer matched; it now pins line one and the `features: ` prefix. No new env variable, feature, dependency or kernel/domain code.
- **AC1/AC3/AC4 tests.** `crates/maos-bin/tests/airgap_posture_23_6.rs`, seven tests in either shape (the profile runs the matrix; the default build runs the control instead). Added after review: `unset_adapter_variables_start_no_adapter` (AC3 default-build clause: no KMS endpoint probe, discovery wiring never built, no `maos-sso*` thread on Linux); the seal test now drives `at_rest_seal_hook()`; the positive test also asserts `registry-fetch=disabled`, no `configured but down`, and that the exact supplied assertion never reaches stdout or stderr; every matrix row asserts its posture line. The discovery row's zero-connection count is vacuous (an `http` loopback issuer is refused before any socket in every build) and is documented as such; its proof is the reason string and the posture line. The compile-shape `features: none` output is pinned exactly in `verb_table_15_3` under `--no-default-features`: `the_posture_boots_from_local_material_and_writes_one_identity_row`, `an_expired_or_foreign_assertion_is_refused_and_leaves_no_identity_row`, `the_local_key_seal_round_trips_and_the_siem_file_receives_a_record`, `the_posture_line_lists_compiled_and_configured_adapters_and_never_a_value`, `version_names_the_compiled_features_of_this_build`, then profile only `every_online_adapter_is_absent_in_the_profile_and_dials_nothing` (data-driven `MATRIX`; KMS endpoint and discovery issuer; zero accepted connections on a loopback fixture) or default only `control_the_fixture_listener_sees_the_default_build_kms_probe`. ES256 key pair, JWKS and assertions are generated per run with `ring`; no sleep, outer 120 s deadline on every subprocess. The CI profile step (`discipline.yml`, `check-composition-root-completeness`) gained the run with the exact count `7 passed` and a by-name pin of the profile-only matrix test (the count is 7 in either shape, so the count alone cannot tell the shapes apart; this is the profile-shape proof the 23-0 shape pin also gives).
- **AC2 (written, deferred).** `tests/air-gap-netns-corroborate.sh`: new `--enterprise-workload` and `--both` branches (one namespace, one `strace`); runtime key pair via `python3-cryptography`, the private key never written to disk, assertion and master key files deleted before upload, a secret-leak grep over the uploaded logs, plants `--plant-endpoint` and `--plant-expired` beside `--plant-outbound`. After review: the outer script captures the workload status, runs the trace classifier unconditionally and only then fails on the status; `--plant-endpoint` skips the success assertions so the classifier alone judges it; `--plant-expired` is judged by the kind-30 assertion, which now precedes the exit-status assertion; the `registry-fetch=disabled` assertion is restored. `tests/air-gap-trace.py` gained the `identity` mode (kind-30 row count). `bash -n` and `python3 -m py_compile` were run after the last edit of the two files and exited 0; the witness itself was not executed and is **not claimed**.
- **AC5.** AG-1 gained "Enterprise posture in the enclave" and the enterprise-workload paragraph; ENT-1 limitation and `kms-wire-v1.md` corrected; `docs-site` air-gap and topology pages (and the deploy index lines) rewritten to D-20-2-01 A with the KO counterparts in the same change. Local docs-site build and gates passed as recorded below.
- **AC6 (done in the candidate, not at landing).** ADR-051 amendment, ADR-057 Consequence corrected with a dated note, `RELEASE-HOLDS.md` rows 23-6.a–23-6.f and the 23-0.c successor column. The integration owner re-checks them at landing because they sit in hot files that 23.4 also edits `[INFERENCE: rebase conflict risk]`.

## Open D-rows

- **D-23-6-12 (CLOSED, not needed).** `registry-fetch=disabled` is printed before the one-shot dispatch and asserted in the positive test and witness workload. The positive test passed in both shapes in the final-tree orchestrator-observed local run (hosted CI not run).
- **D-23-6-13 (CLOSED A, with consumers).** `--version` now prints two lines; line one is unchanged. Every consumer of `maos --version` output found by a repository-wide grep (scripts, docs, packaging, Homebrew, CI, `kit/`, `skills/`; archive and `_bmad-output` history excluded): `kit/spirit-author/AGENTS.md:24` and `kit/spirit-author/skills/maos-spirit-author/SKILL.md:19` parsed field 2 of every line and are fixed (`awk 'NR==1 {print $2}'`); `.github/workflows/discipline.yml` (`grep -F "$version"`), `container.yml` and `discipline.yml` `docker run ... --version` (exit status), `packaging/witness-deb.sh` (`grep -F`), `packaging/witness-recipe.sh` (exit status), `packaging/homebrew/maos.rb` and its pin in `packaging/test_release_20_2.py` (`assert_match "maos"`), and `docs/release/v1.0.0*.md` (historical) are unaffected. No Rust code parses the output.
- **D-23-6-14 (OPEN, no recommendation needed unless the matrix grows).** `ONLINE_ADAPTERS` lives in `enterprise_identity.rs`; each later adapter story must add its row there, in `MATRIX` and in `scrubbed_command`. Nothing enforces that mechanically (the frozen D-23-6-03 A relies on review).
- **Not proved, by design.** `maos serve`, the door and loopback sidecars under a namespace (RELEASE-HOLDS 23-6.e, 23-6.f). The plant table below is the T5 record; the "proven red" of AC1's first plant is not the `compiled: none` assertion (test and product share one cfg) but the by-name CI pin and the 23-0 shape pin.
- **S1 (GREEN survivor).** Adding `maos-sso/discovery` to the `network` feature in the profile shape left T6 green. It is an equivalent mutant, because the discovery wiring is selected by maos-bin's own `cfg(feature = "online-adapters")` (`enterprise_identity.rs` `from_env`, `start_discovering`), so adding `maos-sso/discovery` to `network` changes no code path in maos-bin and no test could go red. Separately, the discovery row's connection count is vacuous (`OutboundPolicy::strict()` refuses a loopback `http` issuer in every build); the reason string and posture line carry that row. This plant does not prove that the connection counter detects leakage; P9 below is the real AC3 plant.

## Plan Change Log

- 2026-12-06: drafted from the frozen design and a read of the base tree; no command was executed.
- 2026-12-06: Q1 ruled option A. T0 resolved by reading (no fallback). Locally achievable items written (AC1, AC3, AC4, AC5, AC6 text, AC2 script and trace code); AC2 execution and AC7 stay hosted/deferred. Status moved to `in-progress`; the story is not done.
- 2026-12-06: independent review identified H1–H4 and other findings; the candidate fixes and final-tree local results are recorded below. Hosted CI not run.

## Verification

2026-12-06, orchestrator-observed local run (hosted CI not run), final tree:

- After reviewer-driven rework, `airgap_posture_23_6` passed 7 tests in the default shape and 7 with `--no-default-features --features network,wasm-host`; both shapes also passed 7 tests each with a random `MAOS_AUDIT_KEY` of mode 0600. Local serial test execution took 3.36 s default and 1.44 s profile, below the 60 s budget; these are not nextest JUnit sums.
- P1, P1c, P2, P2b, P3, P3b, P4, P4b, P4c, P5, P5b, P6, P6b, P6c, P7c, P7d, P7, P7b, P8a, P8b and P9: 21 plants went red. P8a and P8b went red on `unset_adapter_variables_start_no_adapter` in both shapes. P9, adapted from the frozen AC3 plant, added `maos-secrets/http-kms` to `network` and re-gated KMS sites from `online-adapters` to `network`; it went red at the KMS-row assertion in `every_online_adapter_is_absent_in_the_profile_and_dials_nothing`, not at compilation. All plants were restored byte-identical. S1 remains an equivalent mutant as described above.
- AC4: `maos --version` output `maos 1.0.0` / `features: ...` passed every consumer grep and check: version grep, first-line check, two-line check, `features:` prefix, and the kit `awk 'NR==1 {print $2}'`. `verb_table_15_3` passed in both shapes.
- AC5: all `--features air-gap` mentions describe compile-shape control only; both `run-maos` links to `/deploy/air-gap-deployment` and their route target exist. With Node 20, docs-site `npm ci`, `npm run build`, `KO_COVERAGE_MIN=100 npm run gate:ko-coverage`, and `npm run gate:glossary-lock` passed.
- AC7 local workload outside a namespace, with Python `cryptography` in a throwaway venv: positive exit 0, posture `online adapters compiled: none; configured: none`, `sso=true, kms=true, siem=true`, kind-30 identity rows 0 -> 1. `--plant-expired` exited 1 with `no new kind-30 identity.asserted row`, kind-30 rows 0 -> 0: red by design. `--plant-endpoint` was not run outside a namespace because it uses a public address; the netns witness itself is hosted-only.
- `cargo fmt --all -- --check` and `bash -n` passed; shellcheck was not installed and was not run. `cargo deny check` advisories failed identically on clean base `f41f79bb` and candidate (pre-existing wasmtime advisories, not caused by this story); bans, licenses and sources passed.
- Stripped release size was 39,041,112 B against the in-tree limit 39,069,022 B (27,910 B headroom) and the 2026-12-06 ceiling 48,836,277 B. The five frozen AC7 cargo-check shapes (default, network, featureless, profile, air-gap) passed on base and candidate alike. Xtask `check-env-contract`, `check-kernel-baseline`, `kloc-check`, `check-composition-root-completeness`, and the ticket tree passed.
- Earlier local checks of maos-bin lib+bins+tests passed for default, network, profile and `--all-features`; featureless `--tests` failed on pre-existing unrelated test targets `bounded_postures_2b`, `butler_scene_18_4`, and `eval_distill_18_3` with unresolved imports including `maos_a2a_tcp` and `maos_bin::delegation`. The earlier post-edit `python3 -m py_compile` passed; no final-tree rerun is claimed.

**Independent review:** Claude Fable 5.2 reviewed the docs and ADR edits in a second independent review, report retained outside the repository, with verdict “closable with listed changes”. Its N1–N3 and witness items were applied and re-verified as recorded above. The prior review's H1–H4 fixes are incorporated.

**Deferred:** hosted witness and its three plants and hosted AC7 legs with run IDs; landing integration with 23.4 and the 23-6.b hold-row rewrite. The named residuals are in Boundaries & Constraints.

## AC1-AC7 readiness (2026-12-06)

Assessment against the story leaf and frozen original; local evidence is orchestrator-observed (hosted CI not run).

| AC | Readiness | Evidence and remaining obligation |
|---|---|---|
| AC1 | MET-LOCAL | Seven tests passed in each shape, including positive posture and identity row, seal hook and SIEM file, expired and foreign assertions; the profile CI step pins the count and matrix test name. |
| AC2 | DEFERRED-HOSTED | Witness and trace extension written; local positive and expired workloads and syntax check passed as recorded above. Netns witness and all three hosted plants remain unrun; no namespace zero-attempt claim is made. |
| AC3 | MET-LOCAL | Profile matrix and default unset-adapter control passed; P8a, P8b and the KMS outside-umbrella P9 went red. S1 is equivalent; discovery's zero-connection leg is vacuous. |
| AC4 | MET-LOCAL | Boot and features lines, both `verb_table_15_3` shapes and all listed version consumers passed. |
| AC5 | MET-LOCAL | Documentation, compile-shape mentions, both links and route target checked; Node 20 docs-site build and both gates passed. |
| AC6 | LANDING-TIME | ADR-051, ADR-057, 23-6.a–f and 23-0.c records are written in the candidate. Integrate and re-check with 23.4 using the landing path below; rewrite the 23-6.b hold row at landing. No landing is claimed. |
| AC7 | MET-LOCAL / DEFERRED-HOSTED | Local workload, expired plant, runtime, size, base/candidate shapes and checks are recorded above, with pre-existing advisory failure and unavailable shellcheck disclosed. Hosted and macOS legs remain deferred. |

Eligible for `done` under the 2026-12-06 local-evidence ruling: yes, with the hosted and landing-time obligations and named residuals retained; no new hosted or paid evidence is claimed.

## LOW findings left open (re-review), and why

- **L2** (typed SSO denial text and "redacted" SIEM record not asserted; the generic wrapper text and the frame prefix are): left open, the typed text needs the exact `main.rs` wrapper plus `enterprise_identity.rs` message and the redaction needs a redaction fixture; neither changes a ruled behaviour. Cheap follow-up.
- **L4** (row carries the test subject and issuer): left open; the row count and pid are asserted, the payload is redacted at export.
- **L5** (`version_names_the_compiled_features_of_this_build` hard-codes `wasm-host`): left open; the AC7 shape `--no-default-features --features network` is required for `cargo check` only.
- **L7** (`RELEASE-HOLDS.md` 23-0.c "since 23-8" and 23-8.e "Air-gap profile" wording; ADR-057 `:16`; AG-1 "cross-host A2A"; KO `deploy/index.md` "배포된"; `kit/spirit-author/AGENTS.md:14`): left open, wording in rows owned by other stories or cosmetic; to be done with the landing rewrite.
- **L8** (witness unset list by name, secret grep over three files, one trace for both workloads): left open; the unset list gains the 23.4/OTLP/MCP variables in the landing fixup, the key and assertion are per-run throwaways.
- **L12** (wall time against the 60 s budget): open finding; the orchestrator-observed local serial runs measured 3.36 s default and 1.44 s profile, both below budget, as recorded above.
- **N7** (unknown third argument) and **N9** (missing `cryptography`) are fixed in the witness script (usage error exit 2; `NOT RUN`/77 locally, hard failure in CI). **N8** comment reworded. **N10:** recorded 22-7 agent runs name a kit commit with the old one-line `awk`; the new expression gives the same result for one-line output, so no rerun is needed.

## Landing path with 23.4 (smallest)

Land 23.4 first (it owns the API change), rebase 23.6, then one 23.6 fixup commit. ADR-051 is the one certain textual conflict (both append a section at the end of the file: keep both in landing order). Fixup items: (1) add the SIEM adapter to `ONLINE_ADAPTERS` (its endpoint variable) and to `COMPILED`/the control string in the test; (2) update `airgap_posture_23_6.rs` for the 23.4 API: `from_env_with` gains a `siem` argument and `forward_audit_to_siem` changes signature and result; (3) add the `siem_endpoint_unsupported_build` (exit 78) row to `MATRIX`; (4) RELEASE-HOLDS 23-6.c, AG-1 and the docs-site pages: the SIEM row ("none in this build") and the CA-trust row/sentence gain the exception that the TLS sink has its own CA file; (5) the witness unset list gains the 23.4 `MAOS_SIEM_*` endpoint variables (and `MAOS_OTLP_*`, `MAOS_MCP_*`, `MAOS_SSO_JWKS_TTL_SECS`); (6) rewrite `RELEASE-HOLDS.md` row 23-6.b in the landing PR with the first hosted `air-gap-netns-witness` run id (it is the only place that says the second workload has not run hosted), and revisit the "tested in CI" present-tense wording; (7) the profile CI step's pass count (7) and the posture-line placement relative to 23.4's new `configure_siem_from_env()` exit (the line already sits above the KMS selection, so 23.4's second exit 78 shows it). If 23.6 lands first, the same six items move into 23.4's PR (D-23-6-03 A).

## Plant table (T5)

One mutation at a time, applied to a clean candidate and reverted before the next. Every anchor is a verbatim line that occurs exactly once in its file (checked with `grep -cF`, count 1). Paths are repository-relative. Shapes: **D** = default build, **P** = profile `--no-default-features --features network,wasm-host`. Unset `RUSTFLAGS` for the plants (a plant may leave an unused-variable warning). Commands, with the test name filter appended; `--locked` throughout:

- D: `cargo test --locked -p maos-bin --test airgap_posture_23_6 <test>`
- P: `cargo test --locked -p maos-bin --test airgap_posture_23_6 --no-default-features --features network,wasm-host <test>`
- V (verb table): `cargo test --locked -p maos-bin --test verb_table_15_3 version_flag_prints_the_version_line`, and the same with `--no-default-features`.

A plant that stays green is a survivor and is reported, not rewritten. A plant that does not compile proves nothing and is reported as such.

**T1 = `the_posture_boots_from_local_material_and_writes_one_identity_row`**

- **P1** file `crates/maos-bin/src/main.rs`. Anchor: `        maos_bin::enterprise_identity::online_adapters_line_from_env()`. Replace with: `        String::new()`. Must go red: T1 (the `online adapters ` and `COMPILED` assertion), in D and in P. Bug: the boot stops printing the posture line.
- **P1c** file `crates/maos-bin/src/enterprise_identity.rs`. Anchor: `        if let Some(db) = &self.audit_db_path {`. Replace with: `        if let Some(db) = None::<&PathBuf> {`. Must go red: T1 (`rows.len() == 1`), in D and in P. Bug: the identity.asserted row is never written. T2 stays green under this plant (it expects no row), as it should.

**T2 = `an_expired_or_foreign_assertion_is_refused_and_leaves_no_identity_row`**

- **P2** file `crates/maos-sso/src/lib.rs`. Anchor: `        validation.leeway = 0;`. Replace with: `        validation.leeway = 3600;`. Must go red: T2 expired leg (the mint succeeds), in D and in P. Bug: the zero-leeway rule is relaxed. Premise `[INFERENCE]`: the expired fixture is `assertion(700, -10)`, expiry ten seconds in the past, so any leeway above ten seconds accepts it.
- **P2b** file `crates/maos-sso/src/lib.rs`. Anchor: `        validation.validate_exp = true;`. Replace with the two lines `        validation.validate_exp = true;` and `        validation.insecure_disable_signature_validation();` (jsonwebtoken 9.3.1 in `Cargo.lock`). Must go red: T2 foreign-key leg (the stranger's assertion is accepted), in D and in P. Bug: the signature check falls open.

Commands for P1c, P2, P2b: D and P with the filter of the test named for them.

**T3 = `the_local_key_seal_round_trips_and_the_siem_file_receives_a_record`**

- **P3** file `crates/maos-bin/src/enterprise_identity.rs`. Anchor: `                seal_at_rest_opt(Some(kms.as_ref()), crypto.as_ref(), plaintext).map_err(|e| {` (the first occurrence, in `seal_row_at_rest`; the test no longer calls it, so target the same expression inside `at_rest_seal_hook` instead: its anchor is `                    seal_at_rest_opt(Some(kms.as_ref()), crypto.as_ref(), plaintext)` followed by `.map_err(|e| e.to_string())`). Replace with: `                Ok::<Vec<u8>, String>({ let _ = (kms, crypto); plaintext.to_vec() }).map_err(|e| {`. For the hook line the replacement must keep the following `.map_err(|e| e.to_string())` type-correct (for example `Ok::<Vec<u8>, std::convert::Infallible>({ let _ = (kms, crypto); plaintext.to_vec() })` followed by the unchanged `.map_err`). Must go red: T3 `assert_ne!(sealed, PLAINTEXT)`, in D and in P. Bug: the seal passes plaintext through.
- **P3b** file `crates/maos-bin/src/enterprise_identity.rs`. Anchor: `                    Ok(n) => Ok(n),`. Replace with: `                    Ok(_) => Ok(0),`. Must go red: T3 `assert_eq!(forwarded, 1)`, in D and in P. Bug: the SIEM forward reports no record.

**T4 = `the_posture_line_lists_compiled_and_configured_adapters_and_never_a_value`**

- **P4** file `crates/maos-bin/src/enterprise_identity.rs`. Anchor: `    format!("maos: online adapters compiled: {compiled}; configured: {configured}")`. Replace with: `    format!("maos: online adapters compiled: {compiled}; configured: none")`. Must go red: T4 `some.ends_with("configured: kms-endpoint")`, in D and in P (the unused `configured` is a warning only). Bug: the configured list is hard-coded.
- **P4b** file `crates/maos-bin/src/enterprise_identity.rs`. Anchor: `            .filter(|(_, variable)| is_set(variable))`. Replace with: `            .filter(|(_, variable)| *variable == "MAOS_KMS_ENDPOINT" && is_set(variable))`. Must go red: T4 (`asked` never holds `MAOS_SSO_DISCOVERY_ISSUER`), in D and in P. Bug: an adapter's variable is no longer consulted.
- **P4c** file `crates/maos-bin/src/enterprise_identity.rs`. Anchor: `    let compiled = if cfg!(feature = "online-adapters") {`. Replace with: `    let compiled = if true {`. Must go red: T4 `none.contains(COMPILED)` in **P only**; in D the plant is equivalent and stays green (the shape is the point, not a survivor). Also red in P: T1 and T6. Bug: the line stops following the build.

**T5 = `version_names_the_compiled_features_of_this_build`**

- **P5** file `crates/maos-bin/src/verbs.rs`. Anchor: `    if cfg!(feature = "online-adapters") {`. Replace with: `    if !cfg!(feature = "online-adapters") {`. Must go red: T5 `features:` line, in D (got `network,wasm-host`) and in P (got `network,online-adapters,wasm-host`). Bug: the features line drifts from the build. The V test stays green under P5 (it checks only the `features: ` prefix); T5 carries the content.
- **P5b** file `crates/maos-bin/src/verbs.rs`. Anchor: `    let _ = writeln!(out, "features: {features}");`. Replace with: `    let _ = &features;`. Must go red: T5 (second line missing), in D and in P, and the V test (see P7). Bug: line two is lost.

**T6 = `every_online_adapter_is_absent_in_the_profile_and_dials_nothing` (P only; D runs the control T7 instead)**

- **P6** file `crates/maos-bin/src/enterprise_identity.rs`. Anchor: `    ("oidc-discovery", "MAOS_SSO_DISCOVERY_ISSUER"),`. Replace with: delete the line. Must go red: T6 oidc row (`configured: oidc-discovery` missing), in P; in D, T1 (`COMPILED` lists both adapters) and T4 go red (D commands with those filters). Bug: an adapter is not registered in `ONLINE_ADAPTERS`.
- **P6b** file `crates/maos-bin/src/enterprise_identity.rs`. Anchor: `            Self::UnsupportedBuild => "kms_endpoint_unsupported_build",`. Replace with: `            Self::UnsupportedBuild => "kms_endpoint_unsupported",`. Must go red: T6 kms row (`stderr.contains(code)`), in P only. Bug: the ruled refusal code changes.
- **P6c** file `crates/maos-bin/src/enterprise_identity.rs`. Anchor: `    #[error("sso_discovery_needs_online_adapters")]`. Replace with: `    #[error("sso_discovery_unavailable")]`. Must go red: T6 oidc row (`stderr.contains(reason)`), in P only. Bug: the ruled down reason changes.
- **S1 (T6, zero-connection leg; GREEN survivor).** Adding `maos-sso/discovery` to the `network` feature left T6 green in the profile. It is an equivalent mutant: maos-bin gates its discovery code on its own `online-adapters` feature, so the Cargo change alters no path. (The discovery row's count is independently vacuous because a loopback `http` issuer is refused in every build.) Use P9 for the AC3 proven-red.

**T7 = `control_the_fixture_listener_sees_the_default_build_kms_probe` (D only)**

- **P7c** file `crates/maos-bin/src/enterprise_identity.rs`. Anchor: `    ("kms-endpoint", "MAOS_KMS_ENDPOINT"),`. Replace with: `    ("kms-endpoint", "MAOS_KMS_ENDPOINT_X"),`. Must go red: T7 posture assertion (`configured: kms-endpoint` absent), in D only; T4 also red in D and P.
- **P7d (red).** In `crates/maos-bin/src/enterprise_identity.rs`, replace `        self.kms_probe.clone()` with `        None`. The T7 `connections() >= 1` leg went red in the default shape.

**Changed verb-table assertion = `version_flag_prints_the_version_line` (V, both shapes)**

- **P7** file `crates/maos-bin/src/verbs.rs`. Anchor: `    let _ = writeln!(out, "features: {features}");`. Replace with that line followed by `    let _ = writeln!(out, "build: extra");`. Must go red: V (`lines.next()` is `Some("build: extra")`, not `None`), in default and `--no-default-features`. Bug: a third line breaks the packaging contract.
- **P7b** file `crates/maos-bin/src/verbs.rs`. Anchor: `    let _ = writeln!(out, "maos {}", env!("CARGO_PKG_VERSION"));`. Replace with: `    let _ = writeln!(out, "maos v{}", env!("CARGO_PKG_VERSION"));`. Must go red: V (line one), in both shapes; T5 also red in D and P. Bug: line one changes under the packaging greps.
- P5b is red in V too (the `features: ` prefix is missing), in both shapes.

Rows: P1, P1c, P2, P2b, P3, P3b, P4, P4b, P4c, P5, P5b, P6, P6b, P6c, P7c, P7d, P7, P7b, P8a, P8b and P9 (21 plants), all red; all restored byte-identical. S1 stayed green (equivalent mutant).

**T8 = `unset_adapter_variables_start_no_adapter` (D and P)**

The test calls `from_env_with` with a discovery factory that records a call, then runs the production constructor `from_env` over a process environment holding only a local key and a static key set, then scans `/proc/self/task` for a thread named `maos-sso*`. Its two `probe().is_none()` checks were removed (they held by construction).

- **P8a** file `crates/maos-bin/src/enterprise_identity.rs`. Anchor (count 1): `    if let Some(name) = env.invalid {`. Replace with the two lines `    let _ = discovery();` and `    if let Some(name) = env.invalid {`. Must go red: T8 `touched` assertion, in D and in P. Bug: the discovery wiring is built whether or not an issuer is configured.
- **P8b** file `crates/maos-bin/src/enterprise_identity.rs`. Anchor (count 1): `        let mut config = EnterpriseConfig::from_env();`. Replace with that line followed by `        std::thread::Builder::new().name("maos-sso-plant".to_owned()).spawn(|| loop { std::thread::park(); }).expect("plant");`. Must go red: T8 thread scan (Linux), in D and in P. Bug: a discovery-named thread starts with no issuer set.

**AC3 proven-red (KMS adapter compiled outside the umbrella) = P9 (P shape; red)**

The original AC3 plant, made concrete because a Cargo-only change is an equivalent mutant (maos-bin gates the KMS code on its own `online-adapters` cfg). Two parts together:
1. `crates/maos-bin/Cargo.toml`: after the `    "dep:maos-persistence",` line of the `network = [` list add `    "maos-secrets/http-kms",`.
2. `crates/maos-bin/src/enterprise_identity.rs`: change `feature = "online-adapters"` to `feature = "network"` (and `not(feature = "online-adapters")` to `not(feature = "network")`) at the KMS sites only: the `OutboundPolicy` import (`:39`), the `KmsError` import (`:43`), the `http` field of `ConfiguredKms` (`:876`), its uses (`:915`, `:919`, `:926`, `:1043`), `external_kms` (`:1048`) and its refusing twin (`:1116`), and `probe_outcome` (`:1093`). Leave the discovery sites (`:202-204`, `:1256-1270`, `:1388`, `:1428`) and the posture-line `cfg!` (`:1012`) untouched.
Observed red on the KMS-row assertion of `every_online_adapter_is_absent_in_the_profile_and_dials_nothing` in P, not a compile error. Both parts were restored byte-identical.
 
