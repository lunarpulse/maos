# Release runbook: `v1.1.0` (2026-11-26)

Status: **preparation only.** Nothing here tags, pushes, dispatches a workflow or publishes. The orchestrator pushes the tag after every gate in section 10 is green at the exact candidate SHA. Author: `Rel110`. Date of facts: 2026-11-26.

Marking: `[OBSERVED]` = read from a file or a read-only `gh`/`curl` call during this preparation (command given). `[INFERENCE]` = my reading. `[UNVERIFIED]` = only a hosted run, `cargo`, or the operator can confirm. I ran no `git` command and no `cargo` command; the only network calls were read-only `gh pr list/view`, `gh run list`, `gh api` GETs and anonymous `curl` GETs against `ghcr.io`.

Sources read: `docs/release/{tag-procedure,lts-policy,decisions-2026-11-12,t3-shard-evidence-check-2026-11-23,v1.0.0,v1.0.0-rc.1,v1.0.0-rc.2}.md`, `.github/workflows/{release,container,fuzz-prerelease,repromotion,discipline}.yml` (gates read by name), `docs/runbooks/{provisioning-checklist,release-signing}.md`, `RELEASE-HOLDS.md`, `STABILITY.md`, `BREAKING.md`, `xtask/{abi-ratifications.toml,release-channel.toml}`, `crates/maos-bin/src/env_contract.rs`; in the docs worktree `ga-candidate-checklist-2026-11-23.md`, `ga-evidence-record-518435c3-2026-11-24.md`, `rc1-tag-record-2026-11-14.md`, `rc2-release-record-2026-11-15.md`, `v1.0.0-release-verification-2026-11-24.md`, `21-4-key-epic-21-close-checklist-2026-11-24.md`, `sprint-status.yaml`. The v1.0.0 tree `/home/lunarpulse/dev_ws-gasha` (its worktree `HEAD` file reads `518435c3e1f0f5da13cd9fd10232d2e0073c647a`) was read to diff against the code worktree `/home/lunarpulse/dev_ws-rel110`.

---

## 0. Decisions and findings that must be read first

| # | Finding | Evidence | Action |
|---|---|---|---|
| D-1 | **SEMVER, LOUD.** `v1.0.0 -> v1.1.0` carries one backward-incompatible manifest-acceptance change. Manifest schema goes 8 -> 9 (`22-9-manifest-schema-9`, ratified by PR #69), and a `[consent]` table is **refused below schema 9** (typed `manifest_section_invalid`). At `v1.0.0` `[consent.recall]` was "additive at every manifest schema" (`RELEASE-HOLDS.md` v1.0.0-scope row 14), so a `v1.0.0`-admitted manifest that declares `[consent]` at schema <= 8 is **refused by `v1.1.0`**. `NFR-Maint-5` (STABILITY.md "Deprecations") promises "2 minor releases of warning, then 1 major release to remove"; this change had no warning period and no `BREAKING.md` entry. Everything else is additive: `abi_version` stays `1`, `wit/` is byte-identical, `abi-baseline/` is byte-identical, and `22-9-manifest-schema-9` is the **only** ratification added since `v1.0.0`. | `diff` of `xtask/abi-ratifications.toml` proposal ids (`dev_ws-gasha` vs `dev_ws-rel110`): one added line `22-9-manifest-schema-9`; `diff -rq abi-baseline wit schemas` empty; `ABI_VERSION = 1` in both trees; `crates/maos-manifest/src/manifest.rs:351` `CONSENT_SINCE_SCHEMA = 9`, `:4667-4674` refusal; `BREAKING.md` identical in both trees (last entry 2026-10-14). | **Operator decision required, recorded before the tag:** (A) ship as `v1.1.0` with an ACTION REQUIRED upgrade note and a dated `BREAKING.md` entry (draft in section 5.4); the population hurt is Spirits that already declare `[consent]` at schema <= 8 [INFERENCE: small, the table shipped only in `v1.0.0`]. (B) renumber to `v2.0.0`. Mechanically either number works (`release.yml` classifies `^v[0-9]+\.[0-9]+\.[0-9]+$` as `kind=ga`; the LTS clock record must stay `v1.0.0`, `xtask/src/stability_matrix.rs:383`). The operator's 2026-11-26 "approved" names the number `v1.1.0`; this runbook assumes A and treats D-1 as a go/no-go line (G-02). |
| D-2 | The brief's "env vars 162 -> 165" is the Epic 23 increment only. Registered names: **126 at `v1.0.0` -> 165 now (+39)**. | `grep -c '^        name: "' crates/maos-bin/src/env_contract.rs`: 126 (`dev_ws-gasha`), 165 (`dev_ws-rel110`); `comm` of the two sorted name lists (appendix A); 22-1 recorded 156 at its landing. | Notes state 126 -> 165 and list the user-facing ones (section 5). |
| D-3 | Epic 21 is open, and a release is **consistent** with that. No gate reads `sprint-status.yaml` for a `kind=ga` tag: `check-rc-readiness` (the only tracker reader) is rc-only (`release.yml` runs it for `kind == 'rc'`; `tag-procedure.md`). `v1.0.0` already shipped with Epic 21 `in-progress`. What is **not** allowed is saying Epic 21 or Epic 22 is closed. | section 7 below; `sprint-status.yaml:414,438`. | Notes carry the Epic 21 open items under "Known issues" (section 5.3). |
| D-4 | **Applied in the `dev_ws-rel110` worktree (2026-11-26 update).** Release-notes text for schema 9 was stale after PR #69 (`RELEASE-HOLDS.md` row 22-9.b, the docs-site schema pages, the `abi-stability.md` EN/KO table rows `8`). PR #69 does not edit any of those lines (compared against `/home/lunarpulse/dev_ws-gov26`: `RELEASE-HOLDS.md` differs only in rows 23-2.e/f/g and the added `later-cohort-consent-verdict-version` row; `abi-stability.md` EN/KO differ only in my `kernel_version` row; `docs-site/docs/manifest/{index,v5,v7,v9}.md`, `docs-site/docs/migrate/index.md`, `docs-site/docs/cookbook/manifest-fields.md` and `docs/adr/ADR-012-...md` are byte-identical in both trees). So the edits ride in the version PR with no overlap with #69 and no patch note is needed. | `diff` / `cmp` of the two trees [OBSERVED 2026-11-26]; full file list in section 0A.4. | Merge the version PR on top of M1; `git rebase` is expected to apply without conflict [INFERENCE]. |
| D-5 | PR #69 is not governance-only: its tree differs from `main` also in `crates/maos-bin/src/{enterprise_identity,governed_digest_read,worker_spawn}.rs`, `tests/integration/onb_nfr2_timing.sh`, `docs/maos.dev/run-maos.md`, `docs-site/docs/run-maos.md`, `docs/adr/ADR-051-...`, `docs/runbooks/{ent-1-enterprise-daemon-posture,provisioning-checklist}.md`, `docs/testing/proof-contract.md`, `.gitignore`, and adds `docs/release/binary-size-attribution.md` and the `later-cohort-consent-verdict-version` hold row. | `diff -rq dev_ws-rel110 dev_ws-gov26` (excluding `target`, `.git`, `_bmad-output`, `graphify-out`, `node_modules`) [OBSERVED]. | #69 carries code, so it needs a full discipline round of its own and again at C. |
| D-6 | `ghcr.io/lunarpulse/maos` is **anonymously pullable already**: a token-less `https://ghcr.io/token?scope=repository:lunarpulse/maos:pull` returns a token and `tags/list` is HTTP 200 with `["main-bf3febe","sha256-a6d8a31b....sig"]`. The provisioning checklist row `GHCR package visibility and repository link` still says `absent`. | `curl` GETs on 2026-11-26 [OBSERVED]. | Post-tag: flip the row to `present` (docs). The v1.1.0 tag publishes `:v1.1.0` and the **first `:latest`**. |
| D-7 | The `release` environment still has **no required reviewers and no branch policy**. Pushing the tag is the publish action. | `gh api repos/lunarpulse/maos/environments/release --jq '{reviewers:[.protection_rules[]?|select(.type=="required_reviewers")],branch_policy:.deployment_branch_policy}'` -> `{"branch_policy":null,"reviewers":[]}` [OBSERVED 2026-11-26]. Secrets present by name: `CI_EVIDENCE_AUDIT_KEY`, `MAOS_ANTHROPIC_API_KEY`, `MAOS_RELEASE_PUBKEY`, `RELEASE_SIGNING_KEY` (names only, via `gh api .../actions/secrets --jq '.secrets[].name'`). | Notes keep the line `Release environment protection: NOT PROVISIONED`. |
| D-8 | `main` is at `41e9cd612217f012ecd406ccecadfa1c3dbe57c4` (PR #68) and its push-run discipline `45719218774` is `completed/success`. Open PRs: #69 (gov) and #42 (`dsa-token-ttl`, unrelated). | `gh run list --branch main`, `gh pr list --state open` [OBSERVED]. | #42 and every 23-x PR are frozen out until the tag (section 1.3). |

## 0A. Operator rulings of 2026-11-26, freeze, retry policy, hosted schedule (updated 2026-11-26 14:00 UTC; supersedes sections 0, 8 and 9 where they differ)

### 0A.1 The rulings (recorded as given to `Rel110`/`Rel110b`)

| # | Ruling | Consequence in this runbook |
|---|---|---|
| OR-1 | **Semver A.** Ship as `v1.1.0` with an ACTION REQUIRED upgrade note and a NEW `BREAKING.md` entry: a `[consent]` table below manifest schema 9 is now refused (`v1.0.0` admitted it at any schema). | D-1 is resolved to A. `BREAKING.md` entry dated 2026-11-26 written (worktree), notes section 5 carries the ACTION REQUIRED bullet with a link to it. The `v2.0.0` alternative in section 2 and the "D-1 decided `v2.0.0`" row of section 8 are void. G-02 is satisfied by the entry plus this ruling (quote the ruling in the post-tag record). |
| OR-2 | **Freeze `main` from the merge of PR #69 until the tag.** Only the version PR may merge. | 0A.2. |
| OR-3 | **Hosted-flake policy A: no retry-to-green.** A gate failing at the candidate SHA is root-caused first. Infrastructure-only failures (for example an action-download timeout) may be re-run **per job**. A failed gate postpones the tag. | 0A.3. |
| OR-4 | **The tag push is a separate explicit operator go**; request it only after G-02..G-25 are GO. | Record that approval under G-01 before pushing. P-01..P-05 are post-tag checks, not prerequisites for asking. |
| OR-5 (carried) | Binary size limit 41,943,040 B (40 MiB, one time); `ci-evidence-audit.key` removed from the tree; `CI_EVIDENCE_AUDIT_KEY` rotated 2026-11-26; PR #69 pending. | Notes section 5 ("Release binary size", "Removed tracked key; evidence key rotated"). The repository secret's `updated_at` is `2026-11-26T10:29:35Z` and `created_at` `2026-09-24T13:53:06Z` (`gh api repos/lunarpulse/maos/actions/secrets --jq '.secrets[]|[.name,.created_at,.updated_at]|@tsv'` [OBSERVED 2026-11-26 14:00 UTC]; metadata only, no value read). `RELEASE_SIGNING_KEY` and `MAOS_RELEASE_PUBKEY` `updated_at` is 2026-09-24 (unchanged). Old ledgers signed before the rotation are legacy; an execution claim needs independent run evidence. |

**2026-11-27 · PR #69 update.** Harness correction `659ddbe25cc442748555f98986770d4f38d4cdc9` was pushed as a new head, not a rerun of `7450b373`. Independent code re-review cleared the harness corrections. Local parallel `worker_terminal_facts_17_7`: 36 selected, 25 executed/passed, 11 explicit signed-T3 skips; hosted-roster contract: 5/5. [Exact-head Discipline run 46067974853](https://github.com/lunarpulse/maos/actions/runs/46067974853) was queued when bound. The branch was open; no merge, freeze, candidate selection or tag is implied by local results.

**Run 46067974853, attempt 1 — no-go.** The PR head was `659ddbe25c`; the hosted checkout was the PR merge tree (`8a8f2f76`). `check-multi-tenant-loom` passed (job `140737800127`), and the original Worker suite plus the cleanup regression passed **36/36 each, zero skips** in [Ubuntu 24.04](https://github.com/lunarpulse/maos/actions/runs/46067974853/job/140747996761) and [26.04](https://github.com/lunarpulse/maos/actions/runs/46067974853/job/140747996817). The distinct primary failure was [workspace-test-suite](https://github.com/lunarpulse/maos/actions/runs/46067974853/job/140737799823): verified JUnit artifact `15233886612` contains one failure among 6,847 selected tests. `story_13_5a_enterprise_governance_reaches_the_booted_cohort_daemon` failed its real client bind with `EADDRINUSE` after a probe socket released the selected port. This blocks the ship/aggregate gates; it is not an artifact-fetch failure and was not rerun.

**Next PR head `1525156fdb8dfdacad4b9ff0302b39197da7fb20`.** The test transport binds `:0` directly; the daemon receives the live peer endpoint before the governed read. Focused real-daemon tests passed 3/3 and rustfmt passed. [Discipline run 46074653667](https://github.com/lunarpulse/maos/actions/runs/46074653667) tests the new commit. Reuse no passes from an older head for release authorization.

**Run 46074653667, attempt 1 — no-go.** The checksum-verified workspace JUnit (`15237590304`) is 6,847/6,847, with the former Story 13.5a bind failure passing; `check-multi-tenant-loom` also passed. Worker terminal facts were 36/36 on Ubuntu 26.04 and 35/36 on Ubuntu 24.04. The [24.04 failure](https://github.com/lunarpulse/maos/actions/runs/46074653667/job/140774507637) was the planned unload with a panicking hook. Artifact `15236840896` shows private environment, successful bind in 731 ms, unload return after 10.035 s, and the 30 s Worker completion timeout with its runtime client in zombie state. The post-unload CID assertion passed; emergency cleanup succeeded. This disproves a complete S5 fix from environment isolation alone. A retained stream is a hypothesis, not an established cause; keep the gate and deadline, and do not rerun the same head.

**S5 diagnosis boundary.** Run 46074653667 completed `failure`; `release-ready` and `aggregate` failed, while both ship-gate jobs and `check-test-budget` passed. The zombie observation names the OCI attach client, not the payload. The stop assertion did not distinguish an absent CID from a present stopped CID. A verified unreaped client points toward a stall before `wait_and_finalize` reaps it; retained stream writers, output journaling, and early unwind remain distinct possibilities. The original scene did not record reader status or the finalization stage.

**Next discriminating evidence, not a waiver.** Use a signed Ubuntu 24.04 T3 runner. Record the actual stop-probe branch, identity of the attach client, and Worker thread at the existing watch boundary. Capture bounded wait-channel and matching pipe write-end metadata only on failure, before cleanup; omit payloads, argv and environment. If that evidence cannot distinguish pump receive, journal insert, and finalization, use fixed phase markers at those boundaries. A retained-writer regression must exercise the real streaming bridge and distinguish incomplete output from payload termination while verifying bounded reap and reader join. Do not extend the existing timeout or rerun the failed head as release proof.

**Local diagnostic candidate `cb8c246e40` (not pushed).** The S5 harness records the stop-probe branch, attach-client PID/parent/start time, stdout/stderr pipe inodes, and Worker wait channel. The timeout captures matching pipe write ends under a 200 ms scan budget before cleanup; unreadable or truncated observations are reported. An immediate Worker-return marker separates runtime execution from harness bookkeeping. Formatting and the test target build passed; a local subprocess smoke verified that both live pipe writers are found and disappear after reap. This is probe verification only, not a T3 reproduction or a production fix. The failed release head and all gates remain unchanged.

### 0A.2 Freeze procedure for `main`

**What counts as a merge to block (everything that moves `refs/heads/main`):** merging any PR (merge commit, squash or rebase) other than the version PR; a direct push or force push to `main`; a bot or auto-merge; a revert; a docs, tracker, `docs/release/*`, workflow or xtask change of any size. **Not blocked:** pushes to other branches, opening or updating PRs, `workflow_dispatch` runs on `main`, tag pushes (only the one `v1.1.0` tag after the operator's go), reads, and any commit to the docs worktree that is not pushed to `main` (process records stay out of `main`, section 1.3).

**Window.** Opens at the instant PR #69 merges (record `M1`). Closes only after the tag runs and the post-publication checks P-01..P-04 are green and the R2 record is written (a failed tag run leaves the window open: a new candidate needs the same quiet `main`). The version PR is the only merge allowed inside the window, and exactly once; if it needs a fixup, the fixup is a new version-PR commit before merge, never a second merge after it.

**Enforcement.** `main` branch protection today is `strict: true`, no required status checks, no required reviews, `enforce_admins: false`, no push restrictions, no rulesets, `allow_auto_merge: false` (`gh api repos/lunarpulse/maos/branches/main/protection`, `.../rulesets` [OBSERVED 2026-11-26]). **Nothing technical stops a merge; the freeze is the orchestrator's "no merges" discipline.** The orchestrator (a) merges nothing but #69 and the version PR, (b) tells every agent and the operator that PR #42 and all `23-x`/`28-x` branches stay open and unmerged, (c) checks before every gate that nothing moved:

```bash
repo=lunarpulse/maos
# M1 = merge commit of #69 (recorded at merge), V = version PR number, C = merge commit of V
gh api "repos/$repo/git/ref/heads/main" --jq .object.sha                                   # must equal M1 until V merges, then C
gh api "repos/$repo/compare/$M1...main" --jq '{ahead:.ahead_by,commits:[.commits[]|{sha:.sha[0:12],msg:(.commit.message|split("\n")[0])}]}'
                                                                                           # before V merges: ahead 0; after: ahead = the V merge commit (+ the V commits when merged as a merge commit)
gh pr list --repo $repo --state merged --limit 5 --json number,mergedAt,mergeCommit        # nothing but #69 and V after M1
gh pr list --repo $repo --state open --json number,title,headRefName                       # expect #42 (dsa-token-ttl, last updated 2026-11-22) and V
```

**Optional technical lock (operator decision, not done by me):** after V merges, `main` can be locked (`gh api -X PUT repos/lunarpulse/maos/branches/main/protection ...` with `lock_branch: true` needs the full protection body; read the current body first and re-send it unchanged apart from the lock). The tag push is not blocked by a branch lock and `workflow_dispatch` on `main` is not blocked; the lock must be lifted after the tag runs. Changing branch protection is a repository-settings change and needs its own operator go.

**PR #42 (`dsa-token-ttl`, "Keep a live-comparison call token valid for the whole drain window"):** `OPEN`, not draft, `mergeable: UNKNOWN`, last updated 2026-11-22 [OBSERVED `gh pr view 42`, 2026-11-26]. It is code, it is not in `v1.1.0`, it stays open; it is neither closed nor merged by the release. Only open PRs on 2026-11-26 14:00 UTC: #69 and #42 (`gh pr list --state open`). No `23-x` PR is open now; any that is opened later must not be merged inside the window.

### 0A.3 Retry policy A ("no retry-to-green")

1. **A red or cancelled gate at the candidate SHA `C` is read first.** Read the failing job log (`gh run view <run> --repo $repo --job <job> --log`), name the cause, and write it to the process record before anything is re-run. A cause that is a test assertion, a panic, a stall or timeout of the code under test, a gate refusal, a size or lock mismatch, or a new advisory is **not** infrastructure: the tag is postponed, the fix lands as a new branch and a new candidate, and every exact-SHA proof restarts (section 3). This includes the hosted-only stalls listed in notes section 6: they are known and unexplained, so a red there is a root-cause task, not a re-run.
2. **Infrastructure-only failures** (the job never ran the code under test: `Download action repository ...` timeout or 5xx, runner lost or "received a shutdown signal", apt/rustup/cargo-binstall download failure before the first project step, artifact upload/download service error, a GitHub-side cancellation) **may be re-run per job, once**: `gh api --method POST "repos/$repo/actions/jobs/$job_id/rerun"` (requests the selected job and its dependent jobs, as required by GitHub). `gh run rerun --failed` is not equivalent: it reruns all failed jobs in the run. Record the selected job, log URL and infrastructure signature before re-run; record the new attempt and exact SHA afterwards. A second infrastructure failure of the same job is escalated to the operator, not re-run.
3. **No rerun of a whole workflow to "see if it goes green"**, no second `discipline.yml` dispatch while a push run exists (it shadows the push run, checklist F7), no retry of a failed T3 link whose log shows a fuzzer finding, and no judgement by "it passed last time".
4. **Where it applies.** The policy is written for `C`. PR #69's head `7450b373` is not `C`, but the same discipline is applied to it because #69 must be green to merge (0A.5, B1).
5. A postponed tag is a normal outcome, not an incident; the operator is informed with the failing job, the cause, and the proposed fix.

### 0A.4 State of the preparation in `/home/lunarpulse/dev_ws-rel110` (uncommitted, branch `release-v1-1-0-prep-2026-11-26`)

Done (this update, no git, no cargo): `BREAKING.md` (new top entry dated 2026-11-26; the repo convention is `BREAKING.md` at the root, `check-breaking-md` requires a dated heading and a `**Migration:**` line, README/STABILITY/discipline.yml:220 reference it); `docs/release/v1.1.0.md` (ACTION REQUIRED bullet with the BREAKING link and the exact refusal text; container "anonymously pullable"; removed key + rotation + legacy ledgers; terminal-facts hosted observation in Known issues; appendix A with the 39 env names; the size-limit raise, 126 -> 165 count, "not in this release" and KMS/Epic 21 sections were already present); stale schema-9 text fixed in `RELEASE-HOLDS.md:197` (22-9.b: ratified 2026-11-26, incompatible with `v1.0.0`, successor "None"), `docs/adr/ADR-012-typed-intent-a2a-consent.md:26`, `docs-site/docs/manifest/{index.md,v3.md,v4.md,v5.md,v6.md,v7.md,v9.md}` (latest ratified = v9), `docs-site/docs/migrate/{index.md,abi-stability.md}` (constant `9`, `22-9` ratified, `21-9-manifest-schema-8` no longer "proposed"), `docs-site/docs/cookbook/manifest-fields.md`, and the KO mirrors of all of them (`docs-site/i18n/ko/docusaurus-plugin-content-docs/current/{manifest/{index,v3,v4,v5,v6,v7,v9}.md,migrate/{index,abi-stability}.md,cookbook/manifest-fields.md}`). Not changed on purpose: `xtask/abi-ratifications.toml` (PR #69 edits it: `22-9-manifest-schema-9` `status = "ratified"`, `ratified_at = "2026-11-26"`), `RELEASE-HOLDS.md` rows 23-2.* and the `later-cohort-consent-verdict-version` row (PR #69), `RELEASE-HOLDS.md` "Status" lines 9-30 (post-tag), `docs/release/tag-procedure.md` GA wording (optional), `STABILITY.md` prose "MAOS v1.0" (generated).

**Patch notes for lines PR #69 edits: none.** I compared the trees: every file above is either byte-identical in `dev_ws-gov26` or differs from `main` only in lines I did not touch. Not verified: `git rebase` of the worktree onto M1 [UNVERIFIED, no git run].

**Local preparation verified, not candidate evidence:** full `cargo metadata --locked --offline --format-version 1` resolved the workspace and reported `maos-bin` and `xtask` at `1.1.0`; the freshly built locked xtask passed `check-breaking-md` (4 dated entries) and `stability-matrix --check --json` (`passed:true`, `in_sync:true`). Reverify on candidate C. **Not verified:** docs-site build, links, or `gate:ko-coverage`.

Observed refinement of D-5: the `crates/maos-bin/src/{worker_spawn,governed_digest_read,enterprise_identity}.rs` edits of #69 are **comment-only** (`diff` of the two trees: 1, 2 and 1 changed comment lines, "operator acceptance NEEDED" -> "accepted by the operator 2026-11-26 as a documented limit"); `tests/integration/onb_nfr2_timing.sh` differs only in comments (the limit is read from `tests/integration/release-size-limit`). #69 therefore changes no executable code in `maos-bin`.

### 0A.5 Blockers observed 2026-11-26 14:00 UTC (before any tag work)

| # | Blocker | Evidence | Root-cause status |
|---|---|---|---|
| B1 | **PR #69 is not green and not merged.** Its latest full discipline run `45803017906` (head `7450b37362ceb1e9b8d69cf7a4aab98891d25738`, attempt 1) is `failure`: job `check-multi-tenant-loom` (job id `139851809650`) failed, which turned `release-ready`, `v1-0-ship-gate`, `v1-5-ship-gate` and `aggregate` red. The failing test binary is `worker_terminal_facts_17_7`: 30 passed, 5 failed in 92.72 s: `s3_external_sigkill_requires_pidfd_fact` ("root did not exit within its S3 deadline", `worker_terminal_facts_17_7.rs:281`), `s4_oom_marker_is_not_payload_evidence_alone` (`:133`, Worker exit row count 0, expected 1), `unload_scenes::s5_on_unload_over_budget_keeps_planned_container_ownership` and `...s5_on_unload_panic_before_stop_keeps_planned_container_ownership` ("real T3 Worker must bind before the planned unload", `unload_scenes.rs:266`), `root_crash::root_crash_retains_stopped_container_and_purge_reports_it` ("root published cli_wrapper_loaded with its CID: Disconnected", `root_crash.rs:69`). The earlier #69 run `45802076540` was `cancelled`. | `gh run view 45803017906 --repo lunarpulse/maos --json jobs`; `gh run view --repo lunarpulse/maos --job 139851809650 --log` [OBSERVED]. Main's last push-run discipline `45719218774` (head `41e9cd61`) was `success`, so these scenes do pass on other hosted runs. | **Open.** All five are T3 Worker terminal-facts scenes (S3/S5 are the hosted-only observations already in the notes; S3 is the pidfd follower fix of PR #67 that is not proven on a stalled hosted inspect). #69 changes no executable code (0A.4), so this is not caused by #69's diff [INFERENCE]; it is an unexplained hosted failure of the kind policy A says to root-cause, not to re-run (it is not infrastructure-only: the job ran the tests and they asserted). |
| B2 | `main` has no technical freeze (0A.2). | branch-protection read. | Operator may order the optional lock. |
| B3 | No T3 or rehearsal evidence exists for any SHA that can be `C` (by construction: `C` does not exist yet). | section 3. | n/a until the version PR merges. |
| B4 | The T3 wall time in section 3.4 was optimistic: the measured `v1.0.0` run `45229389084` took 11 h 12 min wall (17:35:50 -> 04:48:08), not about 6 h. The 30 link jobs of 5.0-5.4 h each started between 17:35 and 22:41, i.e. in waves [OBSERVED]; that fewer than 30 runners were free is my reading [INFERENCE]. | `gh run view 45229389084 --json jobs` [OBSERVED]. | Plan 7-12 h unless 30 runners are demonstrably free (0A.6). |
| B5 | Operator go for the tag is not given (OR-4) and PR #69's operator-accepted rows are not yet on `main`. | n/a | by design. |

**PR #69 investigation:** [the exact-head dedicated Epic 17 runs on 24.04](https://github.com/lunarpulse/maos/actions/runs/45803017906/job/139868505613) [and 26.04](https://github.com/lunarpulse/maos/actions/runs/45803017906/job/139868505617) each passed all 35 without skips; [workspace nextest](https://github.com/lunarpulse/maos/actions/runs/45803017906/job/139851809944) also passed the five named cases. The red [whole-package run](https://github.com/lunarpulse/maos/actions/runs/45803017906/job/139851809650) used parallel libtest threads in one process, not nextest's per-test process isolation. All relevant jobs verified delegation. Both S5 scenes mutate `HOME`, `MAOS_HOME`, `XDG_DATA_HOME`, and `PATH` across an asynchronous Worker run, and a panic can bypass restoration. This is a proven test-harness race; it is not a proven cause of S3/S4/root-crash, which set their child environments explicitly. The runner loses first-failure diagnostics, and provisioned Podman storage is shared even across isolated homes. Preserve the whole-package parallel gate; isolate the S5 environments and capture bounded, redacted phase diagnostics for all five cases before spending another full hosted round. No rerun authorized on the unchanged head.

### 0A.6 What runs hosted at each step, approximate wall time and runner need

Times are observed from the named runs; the planning figure is the observed value, not a promise.

| Step | Workflow / job | Trigger | Approx. wall | Runners | Observed from |
|---|---|---|---|---|---|
| 1 | `discipline.yml` on PR #69 (and the version PR) | `pull_request`, automatic on every head push | 65-70 min to green or red (PR runs: 65.7 min green `45709958092`; 69 min to red `45803017906`); longest single job about 33 min | 124 jobs per run (99 declared `ubuntu-24.04`, 1 `macos-latest` (`macos-check` about 12 min), matrix jobs for image/os); `docs-site` and `multi-provider` PR runs a few minutes; `release.yml` PR job is `skipped` unless the PR carries the `release-rehearsal` label [label name per `tag-procedure.md` step 6a, UNVERIFIED] | `gh run view 45719218774 --json jobs` (n=124, max job 2006 s) |
| 2 | `discipline.yml` push run on M1 (merge of #69) | `push` to `main`, automatic | about 55 min | same 124 jobs | push run `45719218774`: 23:10:11 -> 00:04:51 = 54.7 min |
| 3 | `discipline.yml` push run on `C` (merge of the version PR) | `push` to `main`, automatic (no dispatch) | about 55-65 min | same; it overlaps the T3 run (runner contention; the T3 run is the long pole, the push run is not rescheduled) | as above |
| 4 | `fuzz-prerelease.yml` (T3) | `workflow_dispatch` only, by the orchestrator at `C` | link jobs 5.0-5.4 h each (18,062-19,338 s, ceiling 355 min), then corpus-merge (1-45 min) and `t3-ledger-collect` (about 20 s). **Wall: 11.2 h measured when runners were limited; about 5.5-6 h if 30 runners are free** [INFERENCE] | 30 link jobs (6 targets x 5) `ubuntu-24.04`, plus 6 `corpus-merge` and 1 collector | run `45229389084` (17:35:50 -> 04:48:08); link start spread 17:35:53 -> 22:41:36 |
| 5 | `release.yml` counting rehearsal | `workflow_dispatch`, `dry_run=true`, after steps 3-4 are green on `C` | about 33 min (builds in parallel: linux-amd64 11 min, linux-arm64 23 min, darwin-arm64 13 min; then `sign-and-publish` 10 min) | 2 ubuntu-24.04 + 1 `macos-latest` in parallel, then 1 ubuntu-24.04 | run `45324443829` (04:09:48 -> 04:42:43 = 32.9 min) |
| 6 | `release.yml` tag run | `push` of tag `v1.1.0` (operator go) | about 25 min (ceilings: build 45 min, sign-and-publish 30 min) | same shape as step 5 | `v1.0.0` run `45334288218`: 05:34:40 -> 05:59:17 = 24.6 min |
| 7 | `container.yml` tag run | `push` of tag `v1.1.0`, starts together with step 6, waits for the signed release (up to 1 h) | about 30 min (ceiling 75 min) | 1 `ubuntu-24.04` build job and a `publication` job in the `release` environment (job layout from `container.yml` as read for 3.1/6.2; the multi-arch build mechanism is not verified) | `v1.0.0` run `45334288237`: 05:34:40 -> 06:03:12 = 28.5 min |
| - | Post-publication verification, post-tag record | local | 15-30 min | none hosted | section 6.3 |

**Scheduling consequences.** (1) Before the T3 dispatch check what else is running (`gh run list --repo $repo --status in_progress --json workflowName,headBranch`) and start no other workflow while T3 runs; runner contention is my reading of why the `v1.0.0` run took 11 h [INFERENCE]. (2) The version PR's merge triggers the push-run discipline; the T3 dispatch does not wait for it, but if the discipline run fails for a non-infrastructure cause, `C` is void and the T3 run is cancelled (`gh run cancel <id>`) to free the runners. (3) Total from the version PR merge to a published release: about 7-12 h if nothing fails (T3 + 33 min rehearsal + 25-30 min tag runs); plan a day. (4) No self-hosted or special runner is needed: `ubuntu-24.04` (about 30 concurrent for T3; about 125 jobs for a discipline run), `macos-latest` for the macOS build, GHCR through `GITHUB_TOKEN`.

---

## 1. What `v1.1.0` is

### 1.1 Identity

- Tag `v1.1.0`, workspace version `1.1.0` (no suffix) -> `release.yml` `kind=ga`, GitHub release is **not** a pre-release and becomes `latest` (`prerelease: contains(github.ref_name, '-')` is false), `container.yml` publishes `:v1.1.0` and `:latest`.
- It is the **second GA tag of the `v1.0` line**. It does **not** start a new LTS clock: only `v1.0.0` does (`docs/release/lts-policy.md` "When the clock starts"; `xtask/release-channel.toml` keeps `clock_start_tag = "v1.0.0"`, `clock_start_sha = "518435c3e1f0f5da13cd9fd10232d2e0073c647a"`; `stability_matrix.rs:383` refuses any other tag). Do **not** touch `xtask/release-channel.toml`.
- Precedent for the number: `sprint-status.yaml:438` "v1.1.0 (candidate ruled 2026-11-26; NO tag without an explicit go)"; the epic file's release-numbering D-row stayed open (`epic-22-always-on-host-w7.md:151-152`), so the number rests on the operator's 2026-11-26 "approved" only.

### 1.2 In the release (main after PR #69; every row is on `main` unless marked pending)

| Item | PR / merge SHA | What |
|---|---|---|
| Docs record of `v1.0.0` LTS clock | #53 `2ab35d3200f911e91f3187dca4ac0d427e458d6a` | `xtask/release-channel.toml`, `STABILITY.md` clock-start (already in the tree) |
| Epic 22 `22-1..22-6` | #54 `576bce7015e6b720ba81dccbf75bf8e72b7f6424` | host config and standing cast (`[host]` file, region boot check), service mode and probes (systemd unit, deb/rpm), image/compose/Helm, directed-task ingress (`maosctl ask`), agents list and session view, bounded audit store (rotation, signed segments) |
| Epic 22 `22-7..22-9` | #55 `0c1048d42a4e4237ed874d5ec21b7e53cb353d10` | Spirit authoring kit (`maos-spirit validate`, `examples/incident-triage-ts`), always-on scene (`journey_always_on`, J5, J4 pair), WASM form residuals incl. **manifest schema 9** |
| Decision 11 / WP-23 | #56 `3ef5e9136d99a759c85bceb5ab961488e9d8c53a` | non-kernel kloc ceilings removed (hygiene, no behaviour) |
| KMS boundary | #57 `2ded76f37674325b09ca3834bdc882fa4c90d83f` | `RELEASE-HOLDS.md` row 22 and the `v1.0.0` known-issue text |
| GHCR-only `container.yml` | #58 `bf3febef638523909397a85223481cb927ed43d1` | tag push publishes to GHCR or fails; no Docker Hub |
| S5 prompt-fail and replay test | #60 `cab31015d6939ab09bfce9822c3fb879d33fcca1`, #61 `09a13235cf1513b6fefd80647e1997e661dbbcf9` | test hardening (S5 root cause still open) |
| `23-0` online-adapters skeleton and outbound policy | #59 `86fc60205ff047ea61f27ceff773bbc504a24876` | `online-adapters` umbrella feature (default on), shared `maos_domain::outbound` policy |
| `23-8` external KMS adapter | #62 `6534038f428c378c643966026fac353ed0000242`, #63 `ceb3cc88b5cd4b7197af9d923ad9820bc646f89b` | `maos.kms.v1` sidecar over https; seal hook always present when KMS configured; fixes the `v1.0.0` Collective fail-open |
| `23-0b` outbound connection binding | #64 `7628b3b9d41e9da611efce2b4256ce1c5f572673` | host-name connections bound to the vetted addresses (`PolicedIo`) |
| Epic 21 close, code side | #65 `3cf16e2a422f6a7d83419d96975003ebc4abcd34` | owed plants (21-6 AC4, 21-3 AC1.g), waiver row 23, I14 ownership, hosted receipts |
| `27-1` pin closure | #66 `4c167d7fca9298a756de15ca5b9fb87c2e3148dc` | Butler pin after a provider-only entry, declared pins for known unregistered providers |
| S3 pidfd follower fix | #67 `982aae4e8b519367d311a1ab1b7906e5bbf3d15e` | a follower expiring at the deadline keeps the payload pidfd fact (**not yet proven on a genuinely stalled hosted inspect**) |
| `23-2` OIDC discovery and key rotation | #68 `41e9cd612217f012ecd406ccecadfa1c3dbe57c4` | `MAOS_SSO_DISCOVERY_ISSUER`, TTL and refresh bounds, cohort digest assertion path |
| Governance PR | #69 **OPEN** (merge SHA = M1, filled at merge) | size limit 41,943,040 B, `22-9-manifest-schema-9` ratified, 23-2 acceptance (+ code edits, D-5), `ci-evidence-audit.key` removed from the tree, `docs/release/binary-size-attribution.md`, hold row `later-cohort-consent-verdict-version` |
| Version and notes PR | to be opened from `dev_ws-rel110` (section 4) | version bump, `docs/release/v1.1.0.md` |

PR numbers/SHAs: `gh pr list --repo lunarpulse/maos --state merged --limit 30 --json number,title,mergeCommit` [OBSERVED 2026-11-26].

### 1.3 NOT in the release (and must not merge before the tag)

`23-1-mcp-oauth-client` (in development), `23-4` (split + fixes in progress; `sprint-status.yaml:456` "IMPLEMENTED but NOT MERGEABLE"), `23-5`, `23-6`, `23-7` (paused for design), `23-3` (ready-for-dev), `28-3` (parked), `later-*` rows, PR #42. Also not claimed: the Epic 23 exit `interop_session_23` (RELEASE-HOLDS v1.0.0-scope row 1 stays), certificate rotation of this host's own leaf (row 2, `23-7`), SAML/SCIM (23-2.d), the SIEM network sink (23-4), enterprise posture in air-gap (23-6).

**Freeze rule (candidate-SHA rule).** The candidate is **the `origin/main` tip immediately after the version PR merges, with PR #69 already merged and no other merge between #69 and the version PR.** From the #69 merge until the tag: **no push to `main`** (code, workflows, xtask, notes, docs, tracker and `docs/release/*` all count: every exact-SHA proof is bound to one commit; `tag-procedure.md` "Do not regenerate artifacts or edit files after the checklist"; checklist step 7). Process records go to the docs worktree, never `main`. If `main` moves after the T3 dispatch, the T3 chain, discipline and rehearsal are void for the new tip and everything in section 3 restarts (the `v1.0.0` precedent: `e51b6877` was voided by PR #52, `518435c3` became the candidate).

---

## 2. Semver rationale

| Surface | `v1.0.0` | now | Verdict |
|---|---|---|---|
| `abi_version` (`maos-spirit-abi`) | 1 | 1 | unchanged |
| `wit/` guest world | | byte-identical | unchanged |
| `abi-baseline/` | | byte-identical | unchanged |
| `manifest_schema_version` | 8 (`1..=8`) | **9** (`1..=9`), N-1 = 8 still loads | additive window, ratified `22-9-manifest-schema-9` (PR #69) |
| `[consent]` table below schema 9 | admitted | **refused** (`manifest_section_invalid`) | **incompatible tightening: D-1** |
| `[consent.recall]` recipient not a known id | admitted | refused at admission and swap (`consent_recipient_unknown`) | incompatible tightening, same row |
| `[cli_wrapper]` schema | 1..=2 | 1..=2 | unchanged (proposals `20-5-...` and `later-registry-quarantine-closure-...` are still `status = "proposed"` in `abi-ratifications.toml`, as at `v1.0.0`) |
| New env names | 126 | 165 | additive (section 5.2) |
| New default feature | `network`, `wasm-host` | + `online-adapters` | additive; changes what the default binary can do (KMS endpoint, SSO discovery) |
| Worker egress classifier | | `3fff::/20` now refused | behaviour tightening (23-0.b); nothing refused before is admitted |
| Audit store | no rotation | rotation/sealing policy (default 256 MiB or 30 days; deletes nothing unless `MAOS_AUDIT_KEEP_DAYS` set) | behaviour change, additive config |

Mechanical constraints on the number: none. The tag grammar, `kind=ga`, `docs/release/v<version>.md` and the GA `Perf verdicts: ABSENT` line are version-agnostic. **Recommendation:** `v1.1.0` is defensible only with D-1 (A) recorded (ACTION REQUIRED note + `BREAKING.md` entry); if the operator does not accept the `[consent]` floor as a minor-release change, the number is `v2.0.0` and the version PR changes to `2.0.0` (every `1.1.0` below becomes `2.0.0`; `STABILITY.md` prose "MAOS v1.0" is generated text and stays).

---

## 3. Pre-tag checklist (at the candidate SHA `C`)

Conventions used by every command below: `repo=lunarpulse/maos`; `C` = the 40-hex candidate; the `gh` token needs `actions: write` for dispatches (an agent CI-read token cannot dispatch, `decisions-2026-11-12.md`).

### 3.1 Which hosted workflows must be green for `C`

| # | Workflow / check | Trigger at `C` | Must read | How to verify |
|---|---|---|---|---|
| H1 | `discipline.yml` check-run **`aggregate`** | automatic: `on: push: branches: [main]` starts a full run when the version PR merges; `workflow_dispatch` also exists | `completed/success`, latest for `C` | 3.3 |
| H2 | `discipline.yml` check-run **`release-ready`** | same run | `completed/success` | 3.3 |
| H3 | `v1-0-ship-gate` job (a `needs` of `aggregate`) and `v1-5-ship-gate` job (advisory fan-in, **not** in `aggregate.needs`) | same run | `success` (v1-5 informational) | `gh run view <id> --json jobs` |
| H4 | `fuzz-prerelease.yml` (T3) | **`workflow_dispatch` only** | `t3-ledger-collect` success; 5 records per target at `C` | 3.4 |
| H5 | `release.yml` counting rehearsal (`dry_run=true`) | **`workflow_dispatch` only**, after H1/H2/H4 are green on `C` | whole run success incl. `build (aarch64-apple-darwin, darwin-arm64, macos-latest)` and the `Rehearsal verdict` summary | 3.5 |
| H6 | `repromotion.yml` | not required for `v1.1.0`: `nfr-rel-11-halt-receipt-999pct` and `expensive-tests` are back in `discipline.yml`/`release-ready` (PR #51 `e51b6877`; grep `discipline.yml:1493,1604,5738,5771`). No gate reads re-promotion evidence. | n/a | n/a |
| H7 | `container.yml` rehearsal | optional (`publish=false`): proves build+smoke against an **existing** release only, so it cannot run before the tag; skip | | |

`discipline` also needs, inside the run: `onb-nfr2-timing` (the size gate; limit `tests/integration/release-size-limit`, 41,943,040 after #69) and `cargo-install` (greps `maos --version` for the workspace version, follows the bump automatically).

### 3.2 Local, offline, at `C`

```bash
cd /home/lunarpulse/dev_ws-rel110   # or a clean checkout of C
test "$(git rev-parse HEAD)" = "$C" && test "$C" = "$(git rev-parse origin/main)"
cargo metadata --locked --offline --format-version 1 >/dev/null          # proves the hand-edited lockfiles
cargo run --locked -p xtask -- stability-matrix --check --json            # STABILITY.md == generator (kernel_version 1.1.0, channel GA)
grep -c '^version = "1.1.0"' Cargo.toml                                  # workspace version line present
grep -rl '"1.0.0"' --include=Cargo.lock . | head                         # every hit must be an external crate; see 4.2 awk
grep -x 'Perf verdicts: ABSENT' docs/release/v1.1.0.md
grep -x 'Release environment protection: NOT PROVISIONED' docs/release/v1.1.0.md
test -s docs/release/v1.1.0.md
```

`check-rc-readiness` is **not** run (its `version` leg needs `X.Y.Z-rc.N`; `release.yml` runs it for rc only; `tag-procedure.md`).

### 3.3 `aggregate` and `release-ready` at `C` (exact-SHA, latest)

```bash
for name in aggregate release-ready; do
  gh api "repos/$repo/commits/$C/check-runs?check_name=$name&filter=latest" \
    --jq '.check_runs[]|[.name,.status,.conclusion,.completed_at,.head_sha]|@tsv'
done
# the run that produced them (push event on C), attempt must be recorded:
gh run list --repo $repo --workflow discipline.yml --branch main --limit 20 \
  --json databaseId,headSha,event,status,conclusion,attempt \
  --jq "[.[]|select(.headSha==\"$C\")]"
gh run view <discipline_run_id> --repo $repo --json jobs \
  --jq '[.jobs[]|select(.name|test("^(v1-0-ship-gate|v1-5-ship-gate|aggregate|release-ready|onb-nfr2-timing)"))|{name,conclusion}]'
```

Judged rule: the **latest** check-run per name (`filter=latest`). A later dispatch of `discipline.yml` on `C` **shadows** an earlier green push run (checklist F7). Therefore: do **not** dispatch a second discipline run if the push run is green. If the push run is cancelled or red for an infrastructure cause (precedent: the push-run `discipline` `45699195211` on `3cf16e2a` is `cancelled` on `main`, [OBSERVED 2026-11-26 via `gh run list --branch main`]) the operator decides one dispatch (`gh workflow run discipline.yml --ref main`); that is the single run that counts, and `no retry-to-green` (repromotion rule) means a red dispatch voids `C`.

### 3.4 T3 fuzz chain at `C` (the long pole, about 6 h with 30 free runners [INFERENCE from `tag-procedure.md`; measured v1.0.0: run `45229389084`, 360,020 s per target])

```bash
gh workflow run fuzz-prerelease.yml --repo $repo --ref main
# select by commit, never by recency; retry up to 60 s for registration:
run_id=""; for _ in 1 2 3 4 5 6; do sleep 10
  run_id="$(gh run list --repo $repo --workflow fuzz-prerelease.yml --event workflow_dispatch --branch main --limit 20 \
    --json databaseId,headSha --jq "[.[]|select(.headSha==\"$C\")][0].databaseId // empty")"
  test -n "$run_id" && break; done; test -n "$run_id"
gh run watch "$run_id" --repo $repo --exit-status   # judge t3-ledger-collect; a red corpus-merge alone does not void evidence
gh run view "$run_id" --repo $repo --json jobs --jq '.jobs[]|[.name,.conclusion]|@tsv'
```

Expected jobs: 30 link jobs (6 targets x `fuzz-link-1..5`), 6 `corpus-merge`, 1 `t3-ledger-collect`. All 30 links must be `success` (the collector asserts it) even though the ledger judges only `manifest_parser`, `frame_deser`, `fuzz_exec_deps_parse_elf`. Dispatch only when ~30 runners are free. Then:

```bash
gh api -H "Accept: application/vnd.github.raw+json" \
  "repos/$repo/contents/fuzz-ledger.json?ref=fuzz-ledger" > /tmp/fuzz-ledger-C.json
jq --arg c "$C" '[.records[]|select(.commit==$c and .tier=="T3")]|group_by(.target)|map({target:.[0].target,links:length,seconds:(map(.cpu_seconds)|add)})' /tmp/fuzz-ledger-C.json   # jq paths [UNVERIFIED against the live file]
{ for name in aggregate release-ready; do
    gh api "repos/$repo/commits/$C/check-runs?check_name=$name&filter=latest"
  done; } | cargo run --locked -p xtask -- check-release-precondition --kind ga --fuzz-ledger /tmp/fuzz-ledger-C.json
```

Exit 0 required. (This local form has no perf leg; `release.yml` adds `check-perf-verdict --sha C` against the `perf-ledger` branch with `--perf-absent-ok`; an absent branch (HTTP 404) is an empty ledger.) Rule: 5 links of **one** run at exactly `C`, >= 86,400 libFuzzer-measured seconds per judged target.

### 3.5 Counting rehearsal (after 3.3 and 3.4 are green on `C`; a rehearsal dispatched earlier is red by design on the `discipline aggregate and ledgers` guard and does not count)

```bash
gh workflow run release.yml --repo $repo --ref main -f dry_run=true
run_id=""; for _ in 1 2 3 4 5 6; do sleep 10
  run_id="$(gh run list --repo $repo --workflow release.yml --event workflow_dispatch --branch main --limit 20 \
    --json databaseId,headSha --jq "[.[]|select(.headSha==\"$C\")][0].databaseId // empty")"
  test -n "$run_id" && break; done; test -n "$run_id"
gh run watch "$run_id" --repo $repo --exit-status
gh run view "$run_id" --repo $repo --json jobs --jq '.jobs[]|[.name,.conclusion]|@tsv'
```

Must show: `build (x86_64-unknown-linux-gnu)`, `build (aarch64-unknown-linux-gnu)`, `build (aarch64-apple-darwin, darwin-arm64, macos-latest)` success; `sign-and-publish` success; the step summary `Release rehearsal: NO GitHub Release was created` with every guard `success` or `skipped` (`rc tree readiness` is `skipped` for GA); `Rehearsal - every publish file pattern resolves` printed `all 26 publish file patterns resolve` [the count is my reading of the `files:` list: 15 binaries + 2 + `*.deb` + `*.rpm` + 2 + 5 = 26 patterns; 28 assets after glob expansion]. `dry_run=false` fails by design.

### 3.6 Last re-read

```bash
test "$(gh api repos/$repo/commits/main --jq .sha)" = "$C"       # main did not move
gh api repos/$repo/git/ref/tags/v1.1.0 2>&1 | grep -q 'Not Found'   # tag does not exist yet
gh api repos/$repo/actions/secrets --jq '.secrets[].name' | sort    # MAOS_RELEASE_PUBKEY and RELEASE_SIGNING_KEY present (names only)
gh pr list --repo $repo --state open --json number,title             # nothing release-affecting pending
```

---

## 4. The version-bump PR (from `/home/lunarpulse/dev_ws-rel110`)

### 4.1 Every file that carries the version

Derived from the `v1.0.0` precedent PR #50 (`9090b12c73b2e5dc4efa3b9ef0168b2b5d181cbf`, 14 files: `Cargo.lock` 49, `Cargo.toml` 1, `README.md` 4, `STABILITY.md` 2, fuzz locks 2+1+14+4, native-twin lock 5, two `abi-stability.md`, `tag-procedure.md`, `v1.0.0.md`, `release-signing.md`; `gh pr view 50 --json files`) plus two carriers added since (Helm chart, compose example):

| File | Lines | Edit | Pinned by a test? |
|---|---|---|---|
| `Cargo.toml` | 69 `version = "1.0.0"` | `1.1.0` | source of truth; read by `release.yml` rehearsal, `check-rc-readiness`, `render-packages` (`xtask/src/render_packages.rs:82`), `stability-matrix` |
| `Cargo.lock` | 49 workspace-crate entries (2510 ... 3390, `xtask` at 7021) | `1.1.0` | `--locked` builds (`release.yml` build job, `cargo metadata --locked --offline`) |
| `crates/maos-domain/fuzz/Cargo.lock` | 394, 422 | `1.1.0` | T3 builds |
| `crates/maos-exec-deps/fuzz/Cargo.lock` | 75 | `1.1.0` | T3 builds |
| `crates/maos-kernel-core/fuzz/Cargo.lock` | 707 719 728 744 757 775 788 795 799 820 873 887 897 909 | `1.1.0` | T3 builds |
| `crates/maos-manifest/fuzz/Cargo.lock` | 410 419 437 459 | `1.1.0` | T3 builds |
| `crates/maos-wasm-host/guests/equiv-fixture/native-twin/Cargo.lock` | 1023 1041 1045 1052 1059 | `1.1.0` | native-twin lock |
| `STABILITY.md` | 23 `kernel_version` | `1.1.0` (the row is generated by `stability-matrix`; the channel row stays `GA`; clock-start lines unchanged) | `stability-matrix --check` (byte equality; in `release-ready` as `check-stability-matrix`) |
| `packaging/helm/maos/Chart.yaml` | 6 `appVersion: "1.0.0"` | `"1.1.0"` | **yes**: `xtask/tests/container_packaging_22_3.rs::chart_version_and_values_match_the_contract` asserts `appVersion == [workspace.package].version`. Coordinated edit with `Cargo.toml` is **mandatory**. Chart `version: 0.1.0` (chart packaging version) unchanged [UNVERIFIED policy: nothing reads it] |
| `packaging/compose/compose.yaml` | 20 comment-like example `ghcr.io/lunarpulse/maos:v1.0.0` in the `:?` message | `v1.1.0` | no test pins the string (`grep -rn 'e\.g\. ghcr'` finds only the file) |
| `docs-site/docs/migrate/abi-stability.md` | 21 | `1.1.0` | docs-site gates (build/static) |
| `docs-site/i18n/ko/docusaurus-plugin-content-docs/current/migrate/abi-stability.md` | 22 | `1.1.0` | `gate:ko-coverage` |
| `README.md` | 452, 454-457 | status line `v1.1.0` (workspace `1.1.0`; `v1.0.0` remains the LTS-clock release), epics sentence, link to `docs/release/v1.1.0.md` | no test |
| `docs/release/v1.1.0.md` | new | the notes (section 5) | `release.yml` perf-label step, non-empty step, `body_path` |

Not changed, on purpose: `xtask/release-channel.toml` (LTS clock = `v1.0.0`), `rust-toolchain.toml` comment, `docs/maos.dev/install.md:5` (rc.2 history), `docs/release/v1.0.0*.md`, `v1.0.0-rc.*.md` (a test reads `v1.0.0-rc.2.md` by name: `xtask/tests/release_gates_20_5r1.rs:725`), crate-fixture strings `1.0.0` (Spirit versions, `output_shape_version`, `1.0.0-rc1` parser fixture), `xtask/tests/fixtures/eval-report/*` (recorded `maos_version`), `docs-site/package-lock.json`.

### 4.2 Does the build embed the version, and does any test pin it?

- **Embedded:** yes, through `env!("CARGO_PKG_VERSION")`: `maos --version` (`crates/maos-bin/src/verbs.rs:338` prints `maos 1.1.0`; `maosctl --version` via clap), `/v1/daemon` version (`operator_door.rs:3406`), MCP server info (`maos-mcp/.../streamable_http.rs:231`), telemetry scope (`maos-telemetry/src/otel_sink.rs:41`), purge receipt (`purge.rs:872`), `min_substrate_version` default (`main.rs:8891`), kernel admission leg (`maos-kernel-core/src/security/mod.rs:518`). `1.0.0` -> `1.1.0` is the same length, so the **size is unchanged** [INFERENCE; the size gate is measured on the hosted `onb-nfr2-timing` job].
- **Tests:** every test that compares a version reads it dynamically (`verb_table_15_3.rs:382`, `service_status_22_2.rs:180`, `abi_stability_admit.rs:136,146`, `container_packaging_22_3.rs`). The `1.0.0` literals in `crates/**/tests` and `main.rs` are Spirit/skill/`output_shape_version` data, not the product version. `xtask/tests/package_recipes_20_2.rs` and `rc_readiness_20_5.rs` build their own temp workspaces. `gen-abi-docs` reads the version but does not write it into the generated pages (the stdout manifest line only). **The one coordinated pin is `Chart.yaml` `appVersion`** (edited together). Grep-only proof; `cargo test` was not run [UNVERIFIED].
- Lockfile hand edit method (no `cargo`): only entries whose package has **no `source =` line** and `version = "1.0.0"` change; the rest of each `[[package]]` block is untouched. Check script (read-only), expected counts 49/2/1/14/4/5:

```bash
for f in Cargo.lock crates/maos-domain/fuzz/Cargo.lock crates/maos-exec-deps/fuzz/Cargo.lock \
         crates/maos-kernel-core/fuzz/Cargo.lock crates/maos-manifest/fuzz/Cargo.lock \
         crates/maos-wasm-host/guests/equiv-fixture/native-twin/Cargo.lock; do
  awk '/^name = /{n=$3} /^version = /{v=$3} /^source = /{s=1} /^$/{ if(!s && n!="" && v=="\"1.0.0\"") c++; n="";s=0;v=""} END{print c+0, FILENAME}' "$f"; done   # expect 0 after the edit
```

### 4.3 Text fixes for the same PR (APPLIED in the worktree on 2026-11-26, see 0A.4; kept for the record)

1. Schema 9 is ratified, not proposed: **done** for `RELEASE-HOLDS.md:197` (22-9.b), `docs-site/docs/manifest/{index,v9,v3,v4,v5,v6,v7}.md`, `docs-site/docs/migrate/index.md`, `docs-site/docs/cookbook/manifest-fields.md`, `docs-site/docs/migrate/abi-stability.md` (`:23` table row `9 (ratified)`, `:52`, `:115`), `docs/adr/ADR-012-typed-intent-a2a-consent.md:26` and the KO mirrors of the docs-site pages (`migrate/abi-stability.md:24,53,116`, `migrate/index.md`, `manifest/*`, `cookbook/manifest-fields.md`). No overlap with PR #69's edits (0A.4). Other `docs-site` pages that mention "schema 8" describe schema 8 itself (v8 page, lifecycle hooks, telemetry) and stay.
2. `RELEASE-HOLDS.md` "Status" lines 9-30 name `v1.0.0` as the only GA; update after the tag (post-tag record), not in `C`.
3. `BREAKING.md` dated entry for the `[consent]` floor: **done** (top entry `## 2026-11-26 — ...` with `**What changed.**`, `**Who is affected.**`, `**Detection.**` (exact refusal text from `ConsentSection::from_toml_str_at` and `AdmissionRefusal::SectionParse`), `**Why.**` and `**Migration:**`); `check-breaking-md` requires only the dated heading and the `**Migration:**` line.
4. `docs/release/tag-procedure.md` still words GA as `v1.0.0` only (title, intro, step 3). Optional doc-only edit; the workflows are version-agnostic.
5. `README.md:451-455` says "23 epics (0, 1a, 1b, 2-21); epics 0 through 21 are the v1.0.0 scope": covered by the README edit in 4.1.

### 4.4 State of the draft in `/home/lunarpulse/dev_ws-rel110` (UNCOMMITTED, not pushed; worktree is on `release-v1-1-0-prep-2026-11-26`)

Edited (the version carriers of 4.1, all of them): `Cargo.toml:69`; `Cargo.lock` (49), `crates/maos-domain/fuzz/Cargo.lock` (2), `crates/maos-exec-deps/fuzz/Cargo.lock` (1), `crates/maos-kernel-core/fuzz/Cargo.lock` (14), `crates/maos-manifest/fuzz/Cargo.lock` (4), `crates/maos-wasm-host/guests/equiv-fixture/native-twin/Cargo.lock` (5); `STABILITY.md:23`; `packaging/helm/maos/Chart.yaml:6` (coordinated with the Cargo version because `container_packaging_22_3` compares them); `packaging/compose/compose.yaml:20`; `docs-site/docs/migrate/abi-stability.md:21`; the KO mirror `:22`; `README.md:452-459`. New: `docs/release/v1.1.0.md` (it links `binary-size-attribution.md`, which exists only after PR #69 is merged into this branch).

Read-only check run after the edits (observed): for each of the six lockfiles the count of local (no `source =`) packages at `1.0.0` is 0 and at `1.1.0` is 49 / 2 / 1 / 14 / 4 / 5, and every edited line belongs to a `maos-*` or `xtask` package. `cargo metadata --locked --offline` was **not** run: [UNVERIFIED] until the orchestrator runs 3.2.

The notes now link the `BREAKING.md` entry in the ACTION REQUIRED bullet (done 2026-11-26).

---

## 5. Release notes outline for `docs/release/v1.1.0.md` (drafted in the code worktree)

Rules that bind the file (it ships inside `C`): the exact lines `Perf verdicts: ABSENT` and `Release environment protection: NOT PROVISIONED` each on a line of their own; the sentence "no external penetration test was performed; no ECCN determination was made; assurance is AI-agent review plus the hermetic CI proof only"; the Wasmtime-in-the-default-build statement; **no hosted run id** for `C` (they do not exist yet; the post-tag record carries them); no `14/14 guaranteed`; no NFR-Perf timing figure; no claim that Epic 21 or Epic 22 is closed.

Outline (matches `v1.0.0.md` sections 1-6):

1. **What this release is**: second GA of the `v1.0` line, `latest`, no new LTS clock, scope table (section 1.2), labels, invariant claim (14/14 `asserted`, unchanged), what is not claimed.
2. **Supported platforms and artifacts**: five binaries x three targets, signed `SHA256SUMS`, packages (`maos_1.1.0-1_*.deb`, `maos-1.1.0-1.*.rpm`) with `SHA256SUMS-packages`, rendered recipes, `verify-release.py`; container `ghcr.io/lunarpulse/maos:v1.1.0` and `:latest` (GHCR only, cosign keyless), conditions.
3. **Claim boundaries**: `v1.0.0` rows that still hold; the new rows by id (section 5.3).
4. **How to verify**: `maos --version` reports `1.1.0`; `verify-release.py`; `cosign verify` with the tag identity.
5. **Upgrade notes from `v1.0.0`**: 5.1 (manifest schema, **ACTION REQUIRED**), 5.2 (env names), 5.4 other behaviour changes.
6. **Known issues**: hosted observations, KMS boundary, Epic 21 open items, operator-accepted limits by row id, release-process limits.

### 5.1 Upgrade note: manifest schema (ACTION REQUIRED)

`manifest_schema_version` is 9 (window `1..=9`; schemas 1-8 still load). A manifest that declares a `[consent]` table must declare schema 9: below 9 it is refused at admission (`manifest_section_invalid`), where `v1.0.0` admitted it. `[consent.recall]` recipient ids must be an installed package, a host-file cast or topology member, or a loaded Spirit (`consent_recipient_unknown`), checked at admission and at a swap. `ABI_VERSION` and the guest wire are unchanged.

### 5.2 Upgrade note: environment names (126 -> 165)

`env_contract.rs` registered 126 names at `v1.0.0` and 165 now. New user-facing behaviour: audit store (`MAOS_AUDIT_ROTATE_BYTES`, `MAOS_AUDIT_ROTATE_DAYS`, `MAOS_AUDIT_KEEP_DAYS`), region (`MAOS_REGION_HOME`), KMS (`MAOS_KMS_ENDPOINT`, `MAOS_KMS_BEARER`, `MAOS_KMS_ALLOW_PRIVATE`), SSO discovery (`MAOS_SSO_DISCOVERY_ISSUER`, `MAOS_SSO_JWKS_TTL_SECS`, `MAOS_SSO_JWKS_MIN_REFRESH_SECS`), plus names registered when `check-env-contract` started scanning every `crates/*/src` and `spirits/*/src` (22-1). Full list: appendix A.

### 5.3 Known issues (content; every item traced to a file)

- **Hosted-only observations, open and unexplained** (state them as such): (1) the `arm-24.04` `spawned_scope_17_3c` T2 startup stall is unexplained; (2) the S5 `on_unload_panic` teardown stall (`worker_terminal_facts_17_7::unload_scenes::s5_on_unload_panic_before_stop_ke...`) is unexplained: PR #60 makes the test fail promptly and capture a stall dump, root cause open; (3) the S3 pidfd follower fix (PR #67) has not been proven on a genuinely stalled hosted inspect; (4) `22-9.d`/`22-9.h`: hosted SIGSEGV of the withdrawn timer runtime (run `45401774560`) was not reproduced locally.
- **KMS boundary** (rows 22, 23-8.a..h): `v1.0.0` fail-open of Collective rows with an unusable master key is fixed here (23-8.f), **only** here; sealed Collective rows are write-only (23-8.a); the KMS is as strong as the sidecar and endpoint (23-8.b); no host-name SSRF claim for the KMS endpoint (23-8.c); a KMS outage is a sealed-write outage (23-8.d); the air-gap profile has the local key only (23-8.e); no private-CA https (23-8.g); confidentiality needs a trusted wrapping endpoint (23-8.h). Rows already written in plaintext at `v1.0.0` stay plaintext until rewritten.
- **Epic 21 and Epic 22 are not closed.** 21-4 key `backlog` with residual register rows (OQ-2 `EXPECTED_GATES`, closure notes), 21-3 AC1.g and 21-6 AC4 plants were run on the developer workstation, not on the specified `ubuntu-24.04` image, and AC1.g re-detection is pin-store level, not a daemon dial (`epic-21-owed-plants-evidence/README.md`); the 21-12 AC1 plants and 21-7 AC1 plants were waived, not run (row 23); 21-7 F9 receipt is from `6534038f`, not the frozen SHA; the removal-sensitive admission test for `consent_recipient_unknown` is absent (a witness not shown to fail if the check were removed); I14 production cutover race and I9 production T3 caller are owned by `later-i14-hot-swap-cutover` and `later-24-1-i9-operational-t3-caller` (invariants stay `asserted`).
- **Operator-accepted limits by row id** (`RELEASE-HOLDS.md`): v1.0.0-scope rows 1-23; directed tasks `B1-B7`; audit store `22-6.a-e`; kit `K1-K6` (K1: the three agent runs are not recorded, **no `k` is stated**); WASM residuals `22-9.a-h`; Epic 23 `23-0.a-c`, `23-0b.a`, `23-8.a-h`, `23-2.a-g` and the separate story `later-cohort-consent-verdict-version` (23-2.g).
- **Not measured:** first 30 minutes (v1.0.0-scope row 6 says the released-image run follows the tag); J4 closure rate; every NFR-Perf figure (`Perf verdicts: ABSENT`).
- **Release process:** `release` environment unprotected; tap/AUR not published; Windows is not a target; no independent verification of the package signatures is claimed by the notes (the independent check is the post-tag step R1).
- **Housekeeping disclosed (superseded 2026-11-26 by OR-5):** `ci-evidence-audit.key` was removed from the tree by PR #69 and `CI_EVIDENCE_AUDIT_KEY` was **rotated on 2026-11-26** (secret `updated_at` `2026-11-26T10:29:35Z`); the old key stays in git history but no longer signs accepted evidence; ledgers signed before the rotation are legacy and an execution claim needs independent run evidence. It is not the release key (`RELEASE_SIGNING_KEY`). The notes carry exactly this.

### 5.4 `BREAKING.md` entry (the worktree file is authoritative; the block below is the earlier draft)

```markdown
## 2026-11-26 — `[consent]` requires manifest schema 9 (Story 22-9, `22-9-manifest-schema-9`)

`MANIFEST_SCHEMA_VERSION` is 9. A manifest that declares a `[consent]` table below schema 9 is refused at admission with a
typed `manifest_section_invalid` refusal; `v1.0.0` admitted it. A `[consent.recall]` recipient that is not an installed
package, a host-file cast or topology member, or a loaded Spirit is refused as `consent_recipient_unknown`.

**Migration:**

- Set `manifest_schema_version = 9` (or higher) in `[class]` for every Spirit that declares `[consent]`.
- Make every `[consent.recall]` recipient id an installed package, a cast or topology member, or a Spirit the Host loads.
- Manifests that declare no `[consent]` are unaffected at schemas 1 to 9.
```

---

## 6. Tag and publish

### 6.1 Cut the tag (orchestrator, after section 10 is all GO)

`v1.0.0` and both rcs were **ordinary lightweight tags** (`tag-procedure.md` "Cut the tag"; `rc1-tag-record`: "lightweight tag"; `ga-evidence-record` section 9: lightweight tag, `object.type == commit`, verified `gh api repos/lunarpulse/maos/git/ref/tags/v1.0.0 --jq .object` -> `{"sha":"518435c3e1f0f5da13cd9fd10232d2e0073c647a","type":"commit",...}` [OBSERVED 2026-11-26]). No Git tag signature exists or is verified; artifact signing runs in CI (`tag-procedure.md` dated notes 2026-11-12). Follow the same form:

```bash
tag=v1.1.0
test "$tag" = "v$(python3 -c 'import tomllib;print(tomllib.load(open("Cargo.toml","rb"))["workspace"]["package"]["version"])')"
git switch main && git fetch origin main && git pull --ff-only
test "$(git rev-parse HEAD)" = "$C" && test "$C" = "$(git rev-parse origin/main)"
git tag "$tag" "$C"
git push origin "refs/tags/$tag"        # pushes ONLY this ref; pushing the tag IS the publish action (release env has no reviewers)
```

No regeneration, no edits after the checklist. Force push, moving, deleting or re-cutting a tag and history rewrite are per-event operator asks (`tag-procedure.md` ruling-13 note).

### 6.2 What the tag push triggers (only these two; `docs-site.yml` and `discipline.yml` have no tag trigger)

1. **`release.yml`** (`on: push: tags: ['v*']`): `build` x3 (two ubuntu-24.04, one `macos-latest`, 45 min ceiling) -> `sign-and-publish` (environment `release`, 30 min ceiling): ancestry of `origin/main`; classify `kind=ga`; `Require successful main discipline aggregate` (check-runs `aggregate` AND `release-ready`, T3 chain from the `fuzz-ledger` branch tip, perf ledger `--perf-absent-ok`); notes perf-label step; sign `SHA256SUMS` with `RELEASE_SIGNING_KEY`; dev-key refusals (`bedd2ba6...69e7`); self-verify; render recipes; amd64/arm64 deb/rpm in pinned `ubuntu:24.04@sha256:` child-digest containers; sign and verify `SHA256SUMS-packages`; notes non-empty; `Create GitHub Release` (`softprops/action-gh-release`, `fail_on_unmatched_files`, `body_path: docs/release/v1.1.0.md`, `generate_release_notes: true` appended, `prerelease: false`).
2. **`container.yml`** (`on: push: tags: ['v*']`): waits up to one hour for the **signed** release of this exact SHA (`packaging/wait-release.sh`), re-verifies both manifests with the production key, builds and smokes without logging in, then `publication` (environment `release`, `packages: write`, `id-token: write`): pushes `linux/amd64,linux/arm64` to `ghcr.io/lunarpulse/maos:v1.1.0` and `:latest` and `cosign sign --yes ghcr.io/lunarpulse/maos@<digest>` keyless. A tag push that cannot publish **fails** (no skip).

Secrets used: `RELEASE_SIGNING_KEY` (64 lowercase hex Ed25519 seed; never print), `MAOS_RELEASE_PUBKEY` (embedded in the build; production key `84cffd596a2b556793615e01df6f6a431d8caa13527af352b33ecd2ecbddf40e`, observed in `rc2-release-record` and `v1.0.0-release-verification`). `GITHUB_TOKEN` only for GHCR.

Watch:

```bash
gh run list --repo $repo --event push --limit 10 --json databaseId,workflowName,headSha,status,conclusion \
  --jq ".[]|select(.headSha==\"$C\")"
gh run watch <release_run_id>   --repo $repo --exit-status    # expect about 30 min
gh run watch <container_run_id> --repo $repo --exit-status    # ceiling 75 min; waits for release first
```

### 6.3 Post-publication verification (how `v1.0.0` was verified: `v1.0.0-release-verification-2026-11-24.md`; same steps)

```bash
mkdir -p /tmp/v110/assets && cd /tmp/v110
gh release view v1.1.0 --repo $repo --json tagName,isPrerelease,isDraft,assets --jq '{tagName,isPrerelease,isDraft,assets:(.assets|length)}'  # prerelease false, draft false, 28
gh release download v1.1.0 --repo $repo -D assets --clobber
ls assets | wc -l                                                   # 28 (15 binaries + SHA256SUMS(+.sig) + 2 deb + 2 rpm + SHA256SUMS-packages(+.sig) + maos.rb PKGBUILD maos.spec debian-recipes.tar.gz verify-release.py)
cd assets && sha256sum -c SHA256SUMS && sha256sum -c SHA256SUMS-packages
chmod +x maosctl-linux-amd64 maos-linux-amd64
./maosctl-linux-amd64 release-pubkey                                # must equal 84cffd596a2b556793615e01df6f6a431d8caa13527af352b33ecd2ecbddf40e, never bedd2ba6...
./maos-linux-amd64 --version; ./maosctl-linux-amd64 --version       # maos 1.1.0 / maosctl 1.1.0
python3 verify-release.py --pubkey 84cffd596a2b556793615e01df6f6a431d8caa13527af352b33ecd2ecbddf40e <the 15 binary names>   # needs python `cryptography`
# package manifest: copy SHA256SUMS-packages{,.sig} over SHA256SUMS{,.sig} in a scratch dir (verify-release.py is hard-wired to those names) and verify the 9 package/recipe files
```

Container (GHCR; the anonymous probe in D-6 already works):

```bash
tok=$(curl -s 'https://ghcr.io/token?scope=repository:lunarpulse/maos:pull' | jq -r .token)
curl -s -H "Authorization: Bearer $tok" https://ghcr.io/v2/lunarpulse/maos/tags/list      # must list v1.1.0, latest and sha256-<digest>.sig
digest=$(curl -sI -H "Authorization: Bearer $tok" -H 'Accept: application/vnd.oci.image.index.v1+json' \
  https://ghcr.io/v2/lunarpulse/maos/manifests/v1.1.0 | awk -F': ' 'tolower($1)=="docker-content-digest"{print $2}' | tr -d '\r')   # [UNVERIFIED Accept form]
cosign verify \
  --certificate-identity "https://github.com/lunarpulse/maos/.github/workflows/container.yml@refs/tags/v1.1.0" \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  "ghcr.io/lunarpulse/maos@$digest"
```

The identity form is derived from the existing signature on `ghcr.io/lunarpulse/maos:main-bf3febe` (digest `sha256:a6d8a31b170f4220bc5f287d2042aa85cb7a268e77706967f84c16f2733ae419`): its Fulcio certificate (annotation `dev.sigstore.cosign/certificate` of manifest `sha256-a6d8a31b....sig`, decoded with `openssl x509 -text`) carries SAN URI `https://github.com/lunarpulse/maos/.github/workflows/container.yml@refs/heads/main`, OIDC issuer `https://token.actions.githubusercontent.com`, trigger `workflow_dispatch`, commit `bf3febef638523909397a85223481cb927ed43d1` [OBSERVED]. For the tag run the ref is `refs/tags/v1.1.0` [INFERENCE: not yet produced]; `cosign` is not installed on this host (`which cosign` empty), so use `sigstore/cosign-installer` or install it; never use a wildcard identity/issuer (`docs/maos.dev/install.md`). Run the image once: `docker run --rm ghcr.io/lunarpulse/maos@$digest --version` -> `maos 1.1.0`.

### 6.4 Post-tag record (R-phase; never edits the tagged commit)

- **No R1 LTS record** this time (`xtask/release-channel.toml` already names `v1.0.0`; do not edit).
- **R2** a docs-worktree record file (precedent `ga-evidence-record-518435c3-2026-11-24.md`): `C`, the run ids (discipline push run, T3, counting rehearsal, tag `release.yml`, tag `container.yml`), the check-run output, the ledger read, release URL, asset count, digest, cosign output, verification report, E-notes. A product-tree commit afterwards (RELEASE-HOLDS Status, `provisioning-checklist.md` GHCR row -> `present`, `docs/maos.dev/install.md` "no published image is claimed" wording) is a **separate PR after the tag**; it moves `main` after the tag, which is allowed.
- Operator-lane items the notes defer: `22-8` AC7 first-30-minutes run on the published image (row 6), `22-7` K1 agent runs (README `agent-runs-22-7: status=pending`), `later-binary-size-attribution`.
- Tracker: `sprint-status.yaml` rows `ops-ga-tag-after-holds` (meaning = cut `v1.0.0`; leave), epic-22 state, the stale `23-0`/`23-0b` `ready-for-dev` statuses (merged) are bookkeeping only.

---

## 7. Is a release consistent with the Epic 21 close checklist and `sprint-status.yaml`?

**Yes, with disclosure, and with one decision (D-1).**

- **Mechanically:** a `kind=ga` tag reads no tracker. Gates are `aggregate`, `release-ready`, the T3 ledger and the perf label. `check-rc-readiness` (the only tracker reader: Epic 20 stories done) never runs for GA. `v1.0.0` itself shipped with `epic-21: in-progress` (`sprint-status.yaml:414`).
- **Epic 21 close checklist (`21-4-key-epic-21-close-checklist-2026-11-24.md`) sections D and E:** A9 D4a is evidenced (hosted run `45551558726`, job `138993694324`), B3/B4 ledger and I14 ownership moved, B6 AC8e MET, B7 plants partly run (21-6 AC4, 21-3 AC1.g) and partly waived (row 23), B9/F9 receipt on `6534038f`, B11 27-1 merged (#66). **Still open per that checklist:** the 21-4 key (`backlog`: ledger/register references A1-A10), 22-9 ratification (done by #69), the removal-sensitive admission test, `27-1`'s post-fix GPT-family reviews, the hosted consent-witness receipt **at the frozen SHA** (the existing one is on `6534038f`; the discipline run at `C` will carry `consent_gate_21_7` again, cite it in the post-tag record). None of these is a tag gate; all go in "Known issues" and the notes must not say "Epic 21 closed".
- **Epic 22:** `epic-22: in-progress`; stories 22-1..22-9 `done`; `epic-22-retrospective` backlog; the epic's own exit `journey_always_on` exists (22-8) but AC7 (first 30 minutes on the released image) is an operator step that can only follow this release (RELEASE-HOLDS row 6). So "Epic 22 closed" must not be claimed either.
- **Deferred-ledger items a release requires:** none mechanically for GA. `deny.toml` ignored RUSTSEC ids need `deferred-work.md` rows only for `check-rc-readiness` (rc). `cargo-deny` is in `aggregate.needs`; a new advisory published between the PR merge and the discipline run turns it red at `C` (then section 8, first row: no tag, new candidate).
- **Size gate:** limit 41,943,040 B after #69 (raise recorded in `docs/release/binary-size-attribution.md`, attribution waived a second time; `later-binary-size-attribution` is the owed follow-up). Last measured stripped `maos` 39,035,352 B (23-2 final, `docs/release/binary-size-attribution.md` of #69) -> 2,907,688 B headroom [INFERENCE: other 23-x forecast growth does not apply, those stories are not in `C`]. Without #69 the **old** 39,069,022 B limit leaves 33,670 B: #69 must be merged before `C` or `onb-nfr2-timing` may go red.

---

## 8. Rollback and abort

Policy sources: `tag-procedure.md` ruling-13 note ("Force push, moving, deleting or re-cutting the tag, other tags and history rewrite remain per-event asks") and the rc.1 handling (`tag-procedure.md` dated note 2026-11-14; `rc1-tag-record-2026-11-14.md`: `v1.0.0-rc.1` stayed "an unpublished tag and is never moved or deleted"; the fix reached `main`, a new candidate got a new number `rc.2`).

| Stage | Failure | Action |
|---|---|---|
| Before the tag | any gate red/skipped, `main` moved, T3 or rehearsal red | **No tag.** Policy A (0A.3): read the failing job, root-cause it, then either (infrastructure-only) re-run that job once or (anything else) fix on a branch, merge (a **new** candidate, which needs the freeze lifted by the operator for that one merge) and restart every exact-SHA proof (section 3). Never tag a SHA lacking proof. No retry-to-green: a red dispatch is read and fixed, and a NEW dispatch is started. |
| After the tag push, `release.yml` red **before** `Create GitHub Release` (the rc.1 pattern: nothing published) | guard refusal, packaging error, runner failure | Nothing is published. **Never delete or move the tag silently.** Ask the operator: (a) one re-run of the failed job if the cause is plainly infrastructural (precedent: rc.1 attempt 2 was tried and failed identically), else (b) fix on `main`, new candidate, tag `v1.1.1` (the unpublished `v1.1.0` tag stays, exactly as `v1.0.0-rc.1` stayed). The post-tag record documents the orphan tag. |
| `release.yml` green, `container.yml` red | GHCR push, cosign, wait-release | Release stands (assets signed and verified). The container run is re-runnable by the operator; the image is a separate deliverable. If it cannot publish, the notes' container sentence is amended on the GitHub release (`gh release edit v1.1.0 --notes-file <file>`; the `v1.0.0` release body carried a known-issue addendum the same way) and a docs-only PR states it. `:latest` stays unmoved. |
| Published, then a defect is found | security or correctness | Do **not** delete the tag, release, assets or image tag. Add a dated known issue to the GitHub release body (precedent `v1.0.0` KMS addendum, PR #57), put the row in `RELEASE-HOLDS.md`, and ship `v1.1.1` through this same runbook. A compromised signing key: `docs/runbooks/release-signing.md` "Emergency rotation" (revoke secret, new key, re-sign, update `RELEASE_PUBKEY`, advisory in `SECURITY.md`). |
| (void: OR-1) D-1 decided `v2.0.0` after the PR merged | number change | Void since operator ruling OR-1 (semver A, `v1.1.0`). Kept only for the case that the operator reverses the ruling before the tag: re-run 4.1 with `2.0.0`; this is a new candidate (all proofs restart). After the tag: never rename; ship the next number. |

Abort criteria that stop the tag even with green checks: operator withdraws the per-tag authorization; evidence on a SHA other than `C`; `origin/main` tip != `C`; a workflow file changed after the dispatches; discovery that the notes claim something the evidence does not.

---

## 9. Order of operations

Shorthand: `repo=lunarpulse/maos`; `H69` = head SHA of PR #69 at merge; `M1` = merge commit of #69; `V` = number and `HV` = head SHA of the version PR; `C` = merge commit of `V`. Merge method for both PRs: ordinary merge commit (`v1.0.0` precedent: version PR #50 `9090b12c` has two parents) [OBSERVED `gh api repos/$repo/commits/9090b12c...` parents = 2]. Each numbered step says what must be true before the next one starts; a step that fails stops the sequence (0A.3). No step below pushes the tag except step 11, which needs the operator's separate go (OR-4).

1. **Rulings and go-conditions on record.** OR-1..OR-5 (0A.1) quoted in the process record. The tag go is **not** given yet.
2. **Make PR #69 green (B1).** Root-cause the five `worker_terminal_facts_17_7` failures on `7450b373` (0A.5): `gh run view --repo $repo --job 139851809650 --log`. Fix or explain on a branch that lands in #69 (a new head), or the operator decides how B1 is handled; do not merge a red #69 and do not re-run it to green. Required for merge: `aggregate`, `release-ready`, `docs-site` green on the final head:
   ```bash
   H69=$(gh pr view 69 --repo $repo --json headRefOid --jq .headRefOid)
   for n in aggregate release-ready; do gh api "repos/$repo/commits/$H69/check-runs?check_name=$n&filter=latest" --jq '.check_runs[]|[.name,.status,.conclusion,.head_sha]|@tsv'; done
   ```
3. **Freeze opens: merge #69.** Immediately before: `gh pr list --repo $repo --state open --json number,title` (expect #69, #42, the version PR if already opened) and tell the operator and agents the freeze starts now. Merge exactly the verified head:
   ```bash
   gh pr merge 69 --repo $repo --merge --match-head-commit "$H69"
   M1=$(gh pr view 69 --repo $repo --json mergeCommit --jq .mergeCommit.oid); echo "$M1"        # record M1
   test "$(gh api repos/$repo/git/ref/heads/main --jq .object.sha)" = "$M1"
   ```
4. **Verify M1.** The push-run `discipline.yml` on `M1` starts by itself (about 55 min). It is informational for `C`, but a non-infrastructure red here means the version PR must not land on it (OR-3: fix first). Check with the 3.3 query using `$M1`. The T3/rehearsal are **not** run on `M1`.
5. **Prepare the version PR from the worktree** (`/home/lunarpulse/dev_ws-rel110`, branch `release-v1-1-0-prep-2026-11-26`, uncommitted edits of 0A.4 and 4.1; the orchestrator runs the git and cargo commands, I ran none):
   Create the local version commit with OMP `commit.draft({repo: "/home/lunarpulse/dev_ws-rel110"})` and select only the reviewed release changes. Then run:
   ```bash
   cd /home/lunarpulse/dev_ws-rel110
   git fetch origin && git rebase "$M1"                                   # expected: no conflict [INFERENCE]
   cargo metadata --locked --offline --format-version 1 >/dev/null        # lockfiles
   cargo run --locked -p xtask -- stability-matrix --check --json         # STABILITY.md == generator
   cargo run --locked -p xtask -- check-breaking-md                       # dated entry has **Migration:**
   cargo run --locked -p xtask -- check-env-contract                      # 165 names registered
   grep -x 'Perf verdicts: ABSENT' docs/release/v1.1.0.md && grep -x 'Release environment protection: NOT PROVISIONED' docs/release/v1.1.0.md
   test -f docs/release/binary-size-attribution.md                         # exists only after #69 (the notes link it)
   git push -u origin release-v1-1-0-prep-2026-11-26
   gh pr create --repo $repo --base main --head release-v1-1-0-prep-2026-11-26 --title "Release v1.1.0: version, lockfiles, stability matrix, notes, BREAKING entry" --body-file <body>   # optionally --label release-rehearsal
   ```
6. **Version PR green.** The PR-event `discipline.yml` run (about 65 min), `docs-site` and `multi-provider` must be green on `HV`; under policy A a red is root-caused first and an infrastructure-only job failure is re-run once per job. No other merge happens meanwhile (0A.2 checks).
7. **Merge the version PR: `C` is created.** Immediately before: the 0A.2 checks show `main` == `M1`. Then:
   ```bash
   HV=$(gh pr view $V --repo $repo --json headRefOid --jq .headRefOid)
   gh pr merge $V --repo $repo --merge --match-head-commit "$HV"
   C=$(gh pr view $V --repo $repo --json mergeCommit --jq .mergeCommit.oid); echo "$C"           # record C
   test "$(gh api repos/$repo/git/ref/heads/main --jq .object.sha)" = "$C"
   gh api "repos/$repo/compare/$M1...$C" --jq '{ahead:.ahead_by,msgs:[.commits[].commit.message|split("\n")[0]]}'   # only the version PR's commits and its merge commit
   ```
8. **At `C`, in this order, at once:** (a) check runner availability (0A.6) and dispatch **T3**: `gh workflow run fuzz-prerelease.yml --repo $repo --ref main`, then select the run by `headSha == C` (3.4); (b) the push-run `discipline.yml` on `C` starts by itself: do **not** dispatch a second one while it exists; watch it (3.3): `aggregate` and `release-ready` must be `completed/success` for `C`. A non-infrastructure red at `C` voids `C`: cancel T3 (`gh run cancel`), root-cause, new candidate.
9. **When both are green (about 7-12 h later):** the local checks of 3.2 at `C`; the ledger read and `check-release-precondition --kind ga` (3.4); then the counting rehearsal (3.5, about 33 min). A red rehearsal postpones the tag (policy A).
10. **Re-read and GO/NO-GO (3.6, section 10).** `main` tip still `C`; tag absent; secrets present by name; open PRs unchanged. Present `C`, the run ids (discipline push run + attempt, T3 run, rehearsal run), the check-run output, and the section 10 table to the operator, and **ask for the explicit tag go**.
11. **Only after that message:** cut and push the tag (6.1, `git tag v1.1.0 "$C"` then `git push origin refs/tags/v1.1.0`). Watch `release.yml` (about 25 min) and `container.yml` (about 30 min) (6.2).
12. **Verify publication** (6.3: 28 assets, signatures, `--version`, GHCR `:v1.1.0` and `:latest`, `cosign verify`, anonymous pull).
13. **Post-tag record and lift the freeze.** Write R2 in the docs worktree (6.4). Only when P-01..P-04 are green and the record exists does the orchestrator announce that the freeze is over; then the follow-up docs PR (RELEASE-HOLDS Status, provisioning checklist GHCR row `present`, `install.md` wording), PR #42 and the `23-x` work may proceed.

Time budget (observed anchors in 0A.6): #69 round about 70 min + `M1` push run about 55 min + version PR round about 70 min; T3 7-12 h (measured 11.2 h at `v1.0.0`); rehearsal about 33 min; tag runs about 25-30 min. About 10-15 h from the first merge to a published release if nothing fails.

---

## 10. GO / NO-GO table (G-02..G-25 → request G-01 → publish → P-01..P-05)

| ID | Item | Evidence command / artifact | Who |
|---|---|---|---|
| G-01 | Operator per-tag authorization for `v1.1.0` recorded verbatim with date | quote in the post-tag record; orchestrator pastes the operator's message | Operator, Main |
| G-02 | D-1 resolved: OR-1 recorded (`v1.1.0`, semver A) with the ACTION REQUIRED note and the `BREAKING.md` entry | operator ruling 2026-11-26 quoted; `grep -n '^## 2026-11-26' BREAKING.md`; `grep -n 'ACTION REQUIRED' docs/release/v1.1.0.md`; `cargo run --locked -p xtask -- check-breaking-md` | Operator, Main |
| G-03 | PR #69 merged | `gh pr view 69 --repo $repo --json state,mergeCommit` -> `MERGED` | Main |
| G-04 | `tests/integration/release-size-limit` is `41943040` at `C` | `cat tests/integration/release-size-limit` | Main |
| G-05 | `xtask/abi-ratifications.toml` `22-9-manifest-schema-9` `status = "ratified"` at `C` | `grep -A5 'proposal_id = "22-9-manifest-schema-9"' xtask/abi-ratifications.toml` | Main |
| G-06 | `ci-evidence-audit.key` absent from the tree | `test ! -e ci-evidence-audit.key` | Main |
| G-07 | Freeze held: no commit on `main` between #69 and the version PR except the version PR; no open 23-x PR merged | `gh api repos/$repo/compare/<M1>...$C --jq '.commits|length'` (expect 1 or the version PR commits only), `gh pr list --state merged` | Main |
| G-08 | `C` == `origin/main` tip | `test "$(gh api repos/$repo/commits/main --jq .sha)" = "$C"` | Main |
| G-09 | Workspace version `1.1.0`, all lock entries consistent | `cargo metadata --locked --offline --format-version 1 >/dev/null` exit 0; awk check prints `0` per lockfile | Main |
| G-10 | `stability-matrix --check` | `cargo run --locked -p xtask -- stability-matrix --check --json` exit 0 | Main |
| G-11 | Helm `appVersion` equals the workspace version | `grep appVersion packaging/helm/maos/Chart.yaml` -> `"1.1.0"`; test `container_packaging_22_3` green in discipline | Main |
| G-12 | Notes file exists, non-empty, exact labels, no run ids, no `guaranteed`, Epic-closure claims absent | the three `grep -x` lines in 3.2; `grep -n 'closed\|guaranteed' docs/release/v1.1.0.md` reviewed | Main |
| G-13 | `aggregate` completed/success on `C` (latest) | 3.3 query | Main |
| G-14 | `release-ready` completed/success on `C` (latest) | 3.3 query | Main |
| G-15 | `v1-0-ship-gate` success; `v1-5-ship-gate` recorded; `onb-nfr2-timing` (size) success; `macos-check` outcome recorded (NOT APPLICABLE is not a pass; the rehearsal builds macOS) | `gh run view <id> --json jobs` | Main |
| G-16 | T3 chain: `t3-ledger-collect` success; all 30 link jobs success | 3.4 `gh run view` | Main, hosted |
| G-17 | `fuzz-ledger` has 5 T3 records at `C` per judged target, >= 86,400 s each | 3.4 jq | Main |
| G-18 | `check-release-precondition --kind ga` exit 0 | 3.4 command | Main |
| G-19 | Counting rehearsal at `C` fully green incl. macOS, packaging, guard table | 3.5 | Main, hosted |
| G-20 | `main` tip still `C` after the rehearsal | 3.6 | Main |
| G-21 | Tag `v1.1.0` does not exist | `gh api repos/$repo/git/ref/tags/v1.1.0` -> 404 | Main |
| G-22 | Secrets present (names) and `release` environment state recorded | `gh api repos/$repo/actions/secrets --jq '.secrets[].name'`; environment query (D-7) | Main |
| G-23 | No workflow file or xtask change between the T3 dispatch and the tag | `gh api repos/$repo/compare/$C...main --jq '.ahead_by'` -> 0 | Main |
| G-24 | Rollback owner and the no-delete policy acknowledged (section 8) | operator message | Operator |
| G-25 | Post-tag verification set ready: python `cryptography`, `cosign`, `/tmp/v110` | `which cosign; python3 -c 'import cryptography'` | Main |
| P-01 (post) | `release.yml` and `container.yml` tag runs success | 6.2 | Main |
| P-02 (post) | 28 assets, release `latest`, not draft/pre-release | 6.3 | Main |
| P-03 (post) | both signatures verify under the production key; every hash matches; `--version` 1.1.0 | 6.3 | Main (or independent verifier, as VerifyRelease for v1.0.0) |
| P-04 (post) | GHCR `:v1.1.0`, `:latest`, signature present; `cosign verify` exit 0 | 6.3 | Main |
| P-05 (post) | R2 record committed to the docs worktree with run ids | 6.4 | Scribe |

---

## Appendix A: environment names added since `v1.0.0` (39)

`MAOS_ACCESSIBILITY_SMOKE MAOS_AUDIT_KEEP_DAYS MAOS_AUDIT_KEY MAOS_AUDIT_ROTATE_BYTES MAOS_AUDIT_ROTATE_DAYS MAOS_AUTO_REVERT_FAST MAOS_BENCH_SPIRIT_BINARY MAOS_BIN_PATH MAOS_CRYPTO_PROVIDER MAOS_ERASURE_PROOFS_DIR MAOS_FIXTURE_SHAPE_VERSION MAOS_INSTALL_DRY_RUN MAOS_JOURNAL_PATH MAOS_KMS_ALLOW_PRIVATE MAOS_KMS_BEARER MAOS_KMS_ENDPOINT MAOS_MEMORY_ROOT MAOS_OPERATOR_HTTP_ENDPOINT MAOS_POSTURE_CEILING MAOS_REGION_HOME MAOS_REGISTRY_ALLOW_FORCE_TIER_AT_IMPORT MAOS_REGISTRY_ALLOW_UNSIGNED_LOCAL MAOS_REGISTRY_ORG_SIGNING_PUBKEY MAOS_REGISTRY_REQUIRE_SERVER_TIER_SIGNATURE MAOS_REGISTRY_T3_FOR_PUBLIC_UNTRUSTED MAOS_REGISTRY_TIER_FLOOR MAOS_REPO_ROOT MAOS_REVOCATION_FAST MAOS_SCHEDULE_FAST MAOS_SIEM_HOSTNAME MAOS_SSO_DISCOVERY_ISSUER MAOS_SSO_JWKS_MIN_REFRESH_SECS MAOS_SSO_JWKS_TTL_SECS MAOS_SUPERVISION_FAST MAOS_T3_IMAGE_LOCK_PATH MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX MAOS_T3_RUNTIME MAOS_TRIAL_PRODUCER_PUBKEY MAOS_TRIAL_PRODUCER_SEED`

(`comm -13` of the sorted `name:` lists of `dev_ws-gasha` (126) and `dev_ws-rel110` (165); none was removed. Many are test/bench or previously unregistered names that the 22-1 scanner widening registered; `purpose`/`stability` per name are in `crates/maos-bin/src/env_contract.rs`.)

## Appendix B: facts I could not verify

- Whether the hand-edited lockfiles satisfy `cargo metadata --locked --offline` (no `cargo` run).
- Whether `container_packaging_22_3` and the rest of the suite pass with `1.1.0` (no test run).
- The `jq` paths into `fuzz-ledger.json`, the `Accept` form for the GHCR manifest HEAD, and `cosign verify` for the tag identity (no `cosign` on the host).
- The exact count of hosted publish-file patterns (26 by my count of the `files:` list).
- Hosted T3 wall time and runner concurrency at `C`; whether `macos-scope` marks the version PR applicable.
- Which docs-site KO mirrors repeat the "proposed" schema-9 sentence.
- Operator intent behind "approved" with respect to the schema-9 floor (D-1).
