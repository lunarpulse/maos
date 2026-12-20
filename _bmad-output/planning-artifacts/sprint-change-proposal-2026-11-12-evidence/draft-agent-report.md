`_bmad-output/planning-artifacts/sprint-change-proposal-2026-11-12.md` is written (about 93 KB). Documents only; no existing file was edited and no `cargo` was run. The prebuilt `check-model-currency` passed at HEAD. It is a bmad-correct-course Batch proposal with the sections you listed. I did not re-read the file after writing it. Four `SECURITY.md` line cites and the `release.yml:347` cite were corrected by a single `sed`, whose result I did not confirm.

**Summary**
1. **Fourth input recorded.** The rulings and supersession tables include it. Items 1 and 3 are listed under §9 step 0 (before the rc.1 T3 dispatch, `NightlyOnDemand`). Haiku 5.5 is a post-tag step. The Haiku 5.5 API id and list price are not verified in the draft.
2. **Cron exposure.** `MAOS_ANTHROPIC_API_KEY` exists now (created 2026-11-12T14:40:57Z). Origin `582f9509` still lets `tier-2-rerecord` run on the 03:00 UTC cron, so the on-demand commit must be pushed first. Otherwise the operator deletes the secret or disables the workflow in the meantime.
3. **B1.** The edit is `release.yml:171` plus its comment at `:160-166`. `check-rc-readiness` and the label-reconcile step run for rc tags only, and the notes-file guard is rc-only too. A GA could publish with no notes today, so the proposal widens those steps to `ga`. The test at `release_gates_20_5r1.rs:310-316` must be inverted.
4. **B2/3.** "After 21-2" is already gone from the tracker at HEAD. It remains in epic-21 `:123` and `:128` and in `requirements-inventory.md:605-606`. A Postgres-free proof of 21-7 exists, because nothing in the ACP, MCP, A2A or IAC crates references Postgres and no production code installs a `ConsentGate`, so no D-row is needed.
5. **Story sections.** 21-9 already has its section and the security rows are already ACs. The gaps I found are an explicit cap on `[[schedule]]` count (AC8.7) and the missing export note (AC13). I drafted 21-7, 21-8 and the quarantine closure; 21-8 and the quarantine closure had no section at all. 21-10 splits into three stories.
6. **B5 first defect is stale.** `decommission_region_key` already returns `completed: false` (`regional_teardown.rs:156-165`), and the row was closed on 2026-10-15. The redirect-replay bug (`io/mod.rs:96-118`) is still open. The forget cascade is still open, but its row is owned by the parked `v25-erasure-crash-reconciliation`, which conflicts with "v25 out of scope".
7. **B6.** GitHub private vulnerability reporting is disabled on the repo, although `SECURITY.md` names it the primary channel. It must be enabled before the new wording lands. The LTS text is generated from a template in `xtask/src/stability_matrix.rs:227-236`, with a unit test at `:517-523`. `check_security_md.rs` requires four fixed H2 headings and a `1.0.x` table cell.
8. **B7.**
   - Tracked evidence files are 7,842 (ruling said 7,838); 647 MB.
   - Eight test files and one gate read specific evidence files, so an allow-list covers them.
   - The longest tracker row is 11,566 chars and 22 rows exceed 2,000.
   - 98 of 210 commits since 2026-10-22 touch `xtask/kloc.toml`.
   - 13 gates call `check_kernel_baseline::check()`.
9. **B8.**
   - Branch protection is `contexts=[]`, `strict=true`, `enforce_admins=false`, and the admin token bypasses it.
   - The 26 consecutive red runs reproduced.
   - The FR-live generator is a script plus a witness data file.
   - 107 test files spawn the built binary.
   - Epic 20 pace: 14 stories in 14 days, median 10 days created→done.
   - GA forecast ≈ 2026-11-27 to 2026-12-02, assuming an unobserved rc.1 tag around 2026-11-14.
10. **Section C** is put to the operator, recommending a post-GA labelled measurement (option B).

**For approval (23 items, §10).** The ones that change what ships or what is spent:
- **1:** turn the retro-preflight decisions file into a pointer to this SCP.
- **2:** cron exposure workaround (delete the secret or disable the workflow until the commit is pushed).
- **3:** also gate the first live step on `rerecord`.
- **4–5:** B1 label design and a PRD DELTA line for the perf criterion.
- **6:** the 21-7 GA clause.
- **7–8:** story cap and retro-cap deletion; 7c Option B (kernel pin retirement).
- **9–12:** split 21-10 into three; new key `21-12-…`; 21-1 cassette source; rc.2 as a second act on `ops-rc-signed-tag`.
- **13:** Haiku 5.5 timing.
- **14:** enable private vulnerability reporting before SECURITY.md lands.
- **15–17:** B5 first defect already fixed; re-own `:616`/`:617` from the parked key; remove the "classified EAR99" claim from the STABILITY export fence.
- **18:** branch protection (`aggregate` required, `strict=false`, `enforce_admins=true`) and the PR / fast-forward push flow.
- **19–21:** evidence allow-list, tracker cap, delete the 85 perf-runner rows.
- **22–23:** "first 30 minutes" and accept the forecast as baseline.

**Net `xtask` delta (physical lines, estimates)**
- **Option A** (hardfail retirement plus tracker cap): `xtask/src` ≈ +5 (+30 with the story cap) and `xtask/tests` ≈ −630. Not net-negative in `src`.
- **Option B** (also retire `check-kernel-baseline`, its 13 call sites and its test): `src` ≈ −578, `tests` ≈ −1,690. Only Option B satisfies the net-negative rule.

**Could not measure**
- Haiku 5.5 API id and list price.
- Whether the new API key works: run `43239794859` was still in progress when I last read it.
- GitHub's push-rejection behaviour under a required check (inferred, nothing mutated).
- The rc.1 tag date.
- The methods behind the ruling's counts: mine are 420 D-rows (409 unique), 85 perf-runner rows, 7,842 evidence files.
- Tokei-code deltas for `xtask`.
- The exact lines removed at the 13 call sites.
- The FR-live witness list.
- Cassette-age behaviour after promotion beyond the 14-day gate rule.