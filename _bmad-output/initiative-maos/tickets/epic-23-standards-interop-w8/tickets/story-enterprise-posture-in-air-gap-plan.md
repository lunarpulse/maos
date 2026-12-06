---
title: 'Enterprise posture in air-gap'
type: feature
ticket: 6
created: '2026-12-06'
status: draft
baseline_revision: 'f3296e3309af234e8ea0da30f0c2bff5fa836c0c'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: []
---

# Enterprise posture in air-gap

<!-- Draft for the operator's plan checkpoint. Nothing here is implemented, approved or measured by running code. Cites were re-read at the baseline revision in the 23.4 worktree (which carries uncommitted 23.4 work; cites that depend on it are marked [23.4-WIP]). Nothing was built or run. -->

## Intent

**Problem:** An operator in an enclave with no route out cannot yet read, or rely on, a statement of which enterprise controls (static-key SSO, at-rest seal, SIEM file sink) work with zero outbound connection attempts, which online adapters exist, and what each does when configured anyway. The existing netns witness runs only the plain replay session, never with enterprise variables set. Several documents still describe the retired `air-gap`-feature design.

**Approach:** Per the frozen design (`_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-6-enterprise-posture-in-air-gap.md`, D-23-6-01…11 confirmed as recommended, all A): deploy the shipped default build in a network namespace; prove the posture in a profile without `online-adapters` (`--no-default-features --features network,wasm-host`); add a posture boot line and a `--version` features line; add a second netns workload with the posture set; add a data-driven removability matrix; fix the contradicting docs (EN and KO).

## Boundaries & Constraints

**Always:** Preserve original AC1–AC7 and the later rulings (the frozen story governs; this plan only sequences it). Tests deterministic, no sleeps or elapsed-time assertions, every wait bounded. One negative plant at a time, recorded, removed, grep-verified absent. A hosted leg is never claimed from a local run. No secret, machine path or private evidence in the public repository; the witness key pair and master key are generated per run and never committed.

**Never:** Add a feature, dependency, workspace member, env variable or CI file beyond the frozen design (D-23-6-06 and -09 add none beyond the boot/version lines; D-23-6-07 A keeps private-CA https held). Grow `maos-kernel-core` or `maos-domain`. Allowlist loopback or any destination in the trace classifier (D-23-6-05 A; AG-1 rule). Mark this story `done`.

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
| Docs EN/KO text | yes | docs-site build and KO coverage gate |
| Netns witness with the posture set: zero `AF_INET`/`AF_INET6` attempts, **loopback included** | script and trace code only; execution needs `sudo -n unshare -n`, `setpriv`, `strace`, which the frozen story records absent on the authoring host and which I did not re-probe | yes: first evidence is the first hosted run of `air-gap-netns-witness` (budget one round) |
| Three hosted negative plants (existing `--plant-outbound` still fails; the product plant with an enterprise endpoint set; the third plant of AC2 `[INFERENCE]` not re-read in full here: the frozen AC2 line is truncated in the artifact I read; Main must confirm its text from the frozen file before the checkpoint) | the plant code is written offline, but is not exercised | each run once on the PR branch, recorded with its hosted run id, then removed |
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

Unchanged from the frozen story (T0–T7, AC1–AC7); this plan adds only the sequencing above. Acceptance for this draft is the operator's answer to Q1 and approval of the plan at the checkpoint. Nothing is claimed beyond: status `draft`, no code written.

## Implementation Notes

Not started. The 23-6 ticket file remains `not started`.

## Plan Change Log

- 2026-12-06: drafted from the frozen design and a read of the base tree; no command was executed.

## Verification

None yet. Required at landing per frozen AC7: build shapes, `check-composition-root-completeness`, `check-env-contract`, the new test binary, the profile CI step, script syntax checks, KO/docs-site gates, stripped size, one hosted `air-gap-netns-witness` round with both workloads, the hosted plants, independent review from a different model family, and landed/hosted proof or a named operator exception (`docs/testing/proof-contract.md`).
