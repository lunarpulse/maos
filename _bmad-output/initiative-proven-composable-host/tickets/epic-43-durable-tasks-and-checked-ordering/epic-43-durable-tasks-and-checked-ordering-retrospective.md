---
epic: epic-43-durable-tasks-and-checked-ordering
date: 2026-12-30
verdict: accepted-with-open-items
criteria: declared
headless: true
---

# Epic 43 retrospective: durable tasks and checked ordering

The operator decided on 2026-12-30: the epic stays accepted, on the condition that actions A1 to A4 land before a v1.2.0 tag (A4 was added on 2026-12-31). This overrides the machine verdict, which was `rejected` because four declared requirements were not fully met (R4, R9, R12, R16). See [Acceptance verdict](#acceptance-verdict). No release carries this code: the last tag is v1.1.0.

## Epic summary

- Tickets, all `done`: 43.0 to 43.15. `pending_tickets` is empty.
- Merged in PR #83 (`0ccbb473`), PR #84 (`6a5602a1`) and PR #85 (`7c8549a0`): 52 commits tagged `pch/43`. PR #92 (`95b17d15`) added the licence work of 43.14 and the acceptance record.
- Size over `crates`, `xtask`, `packaging`, `.github`, `scripts` and `docs`: PR #83 41,560 insertions in 219 files (some commits are another change, `skill-gate`); PR #85 9,701 insertions in 131 files.
- `tickets.py trace`: no uncovered requirement, no dangling cover. The epic file declares no `OKR` or `INV` ids of its own, so the tool lists every story's `invariants` as dangling; the ids belong to the initiative.
- Evidence read: the epic file, the design and contract, all plans, the merged diffs, CI runs, `docs/testing/e43-release-journey.md`.
- Review: four fresh-context reviewers read the merged code across story boundaries (task lifecycle; erasure, restore and policy; the proof itself; the 16 requirements). Main then opened the cited code for every finding below. F1 to F3 were then reproduced by failing tests on `9fef8bf4`, through the Host's own start path (`open_and_import`). The others are confirmed by reading only.
- Missing evidence: no session logs were read. Plans of 43.0 and 43.15 hold no build or review record. Apart from those four tests, nothing was run for this retrospective.

## Findings

### Product defects at the boundary between two stories

| # | Finding | Source | Requirement | Disposition |
|---|---|---|---|---|
| F1 | **A Host that runs longer than result retention mistakes its own tasks for an older binary's at the next start.** The log position moves only at boot, so the scan reads every task accepted since the last start. The importer looks only in the `task` table. Retention (30 days by default) has deleted the row. If the task's ledger row is kept, which is so for the newest one, the insert breaks the ledger's primary key: the store is refused at every boot, and the daemon runs without task intake. Otherwise the expired task comes back as a legacy task and `legacy_writer_detected` is reported falsely. Needs the acceptance row to be still in the live log. No test crossed retention with a boot. Stories 43.3 and 43.10. Reproduced: `UNIQUE constraint failed: ledger.task_id`, and a false `legacy_writer_detected`. | `task_boot.rs:263-338`, `intake.rs:404-420`, `erase.rs:351-360`, `schema.rs:80` | R4, R9 | fixed, PR #95 (`d6558b10`), A1 |
| F2 | **A task store restored alone to an earlier point can run a task again.** Save the store while a task waits, let the task be delivered, stop the Host before its end commits, put the old store back. The start check compares claims only. The acceptance claim matches and there is no terminal claim, so the store passes and the task is dispatched again. The assignment row in the log proves the first delivery; nothing reads it. K37 covers the mirror case, the log restored alone. Reproduced: a second attempt of a marked task begins. | `restore.rs:33-94`, `attempts.rs:68-73` | R12, OKR-7 | fix now, A2 |
| F3 | **A task store restored alone brings a forgotten answer back.** `forget` leaves nothing in the log that the start check reads. The old store, with the sealed answer and its key, is in step and `task show` opens the answer. Hold 43-10.a says backups are not erased; it does not say that a one-sided restore passes the check. Reproduced: the old store starts and reads the erased answer. | `erase.rs`, `restore.rs:33-94`, `RELEASE-HOLDS.md` 43-10.a and 43-11.a | R11, R12 | fix now, A2 |
| F4 | A log restored to before a terminal row, with a current store, starts. The plan of 43.11 records this ("the design names the acceptance marker only"), and the report states it. Recovery never rewrites the missing row, because the store says it is logged. | `restore.rs:76-91`, `log_markers.rs:68` | R7, R12 | decide with A2 |
| F5 | The replay rule is not checked again at dispatch. Recovery puts an interrupted safe task back to `accepted`. If the Host stops again and the operator removes the class or lowers `max_dispatches` before the next start, the task is still dispatched. | `recovery.rs:115-128, 165-178`, `directed_task.rs:740-770, 1330-1345` | R6 | fix now, A3 |
| F6 | One failed store read in `release` leaves an acknowledged task unqueued until the next start. An identical retry does not queue it. | `directed_task.rs:1179-1186`, `operator_door.rs:4356-4365` | R9 | fix now, A3 |
| F7 | Deferred work can stop. (a) A scan error in `log_halt_resolutions` does not set `rows_owed` again. (b) Owed rows and the sweep run only while a queue is empty, so a queued task of a paused Spirit blocks them. (c) A halt resolved after its task's claims are retired never gets its log row. (d) A read error in `publish` ends without the wake, and the retry path does not wake. | `acceptance.rs:203-235`, `directed_task.rs:1279-1320, 1724-1737`, `annotations.rs:100-105` | R7, R9 | fix now, A3 |
| F8 | A halt recorded between the halt check and the terminal commit loses to the answer. The window holds the sealing call. | `directed_task.rs:1559-1618` | R7 | defer, A3 |
| F9 | Backup and restore. (a) Restoring a backup that lies beside a log copies that directory's current signer state, not the one the manifest verified. (b) Repeating `backup create` on an existing backup leaves an `.incomplete` file, and the good backup is then refused. (c) `--target` is compared as text with the default path, so a relative path to the live log restores the store beside it, not into the home. | `backup.rs:130-148, 483-489, 551-558, 598-604` | R12 | fix now, A4 |
| F10 | Offline `forget` reports nothing pending when the store file is missing but its marker is there. | `erasure.rs:133-136` | R11 | fix now, A4 |
| F11 | The policy tool is hashed by path and then started by path. Replacing it between the two runs a tool whose digest is not the recorded one. The plan of 43.13 records this and relies on file ownership. | `policy_gate.rs:528-550, 620-629` | R14 | accept, recorded in the plan |

### The proof claims more than it measures

None of these shows that a task was lost or ran twice. They show that the suite would not notice in the cases named.

| # | Finding | Source | Disposition |
|---|---|---|---|
| F12 | K01 kills the Host before the commit. If the first request had already been acknowledged, the case would still pass: the first answer is used only in a note. | `cases/k01.rs:28-68` | fix now, A5 |
| F13 | `published_once` is defined as "Peers saw one terminal publication". The harness derives it from the count of terminal log rows; no peer is counted. | `cases/terminal.rs:157-160`, `observations.json` | fix now, A5 |
| F14 | "Exactly one permitted outcome" is one final read per task, so a second terminal write to the same state cannot show. Completed native tasks have no trace event for their end. The store's conditional commit is tested separately. | `task_crash_host.rs:739-764`, `docs/formal/transition-map.md` | fix now, A5 |
| F15 | The assignment row and the delivery are traced together, in fixed order, after the call that does both has returned. The trace cannot show the reverse order. | `installed_spirits.rs:578-594` | fix now, A5 |
| F16 | A missing trace file is skipped silently, and nobody compares the traces with the graded cases. | `graded.rs:42-50`, `okr-report.py` `trace_section` | fix now, A5 |
| F17 | K12 reads an RPC error as an empty state, which counts as "no caller saw a terminal answer". | `cases/peer.rs:117-122, 279-283` | fix now, A5 |
| F18 | The journey does not run the seven control-map legs, and the report has no section for them. R16 asks for a journey that fails on a missing leg. The legs do pass in the workspace suite (`claims_hold_35`), in CI. | `packaging/okr-inputs.sh`, `okr-report.py` `build` | fix now, A5 |
| F19 | The report does not check that its crash report and raw results belong to each other or to the commit it names. The normal script clears its directory first. | `okr-report.py` `build`, `crash_section` | defer, A5 |
| F20 | The crash-point scanner lists 18 points and none of the later stories' (`erase.*`, `terminal.*`, `publish.*`, `recovery.*`). Its generic text `crash-point ` still finds a normal instrumented build. | `check-release-no-crash-points.sh:15-39`, `crash_points.rs` | fix now, A5 |
| F21 | **The real report has never been built by `release.yml`.** Both rehearsals on this epic (52369273913, 52375142433) lost the macOS build to a missing runner, so `okr-report` and `sign-and-publish` were skipped. The journey record says only that `release.yml` had not run on its tree. | those two runs | fix now, A6 |

### Shape and process

| # | Finding | Source | Disposition |
|---|---|---|---|
| F22 | `directed_task.rs` is 2,321 lines with seven responsibilities, `policy_gate.rs` 1,719 with six. | line counts at `95b17d15` | defer, A7 |
| F23 | The licence record missed glibc, which is inside the Linux solver; it was found only when the operator asked why the licence matters. Fixed in PR #92. | `7516b6dc` | done |
| F24 | Every story had review or tests that passed. F1 to F3 each need two stories to go wrong. No story owned "run past retention, then restart" or "restore one side only". | F1 to F3 | process, P1 |
| F25 | Main recommended acceptance of the journey from its text, without checking what each number measures. | this session, 2026-12-29 | process, P2 |

## Behaviour verification

Only F1 to F3 were exercised, by tests over the real store, log and start path, not by a running daemon. Existing evidence:

- `discipline` run 52426368634 on `7c8549a0`: 128 jobs, all successful, among them the real crash suite.
- `discipline` run 52764574484 on `032d2689` (after PR #92): all jobs that apply were successful, macOS and the deb and rpm builds among them.
- The journey of 2026-12-28 on `65de259b`: 51 cases, 39 of 39 crash points, 50 committed tasks, zero duplicate deliveries. F12 to F17 say what these numbers do not cover.

## Previous-retro follow-through

Epic 36's retrospective.

| Item | Landed | Source |
|---|---|---|
| A1, cheaper suites or higher budgets (operator, dev) | yes for `spirit_eval_protocol_28_1` (152.0 s to 64.2 s hosted); the gate now warns first. `request_plan_parity_31_4` unchanged | PR #88 `4efef133`, `6e8e06b4` |
| A2, review of the `uninstall_runs` scoping and the per-load bound (dev) | no evidence found | none |
| A3, steady load on a quiet fast-disk host, in 37.9 (dev) | in progress | the paired run of 2026-12-30 |
| A4, one capped reader for operator paths (dev) | no: both readers remain | `export.rs:1044`, `export_since.rs:54` |
| A5, split `transparency_log.rs` when E37 changes it (dev) | no: 5,062 lines, and E37 changed it | `d5697f30` |

## Action items

A1 to A4 are conditions of the v1.2.0 tag (operator, 2026-12-30; A4 added 2026-12-31). All four are done and in v1.2.0: A1 in PR #95, A2 and A3 in PR #99, A4 in PR #104. A6 is done: rehearsal run 53123221894 and the tag run 53132340059 built the report and ran `sign-and-publish` (2027-01-01). A5 and A7 are proposed.

| # | Action | Findings | Owner |
|---|---|---|---|
| A1 (done, PR #95) | Skip the Host's own acceptance rows in the legacy import, and check the ledger before inserting. Test: accept, finish, pass retention, restart; with the task newest and not newest | F1 | dev |
| A2 (done, PR #99) | Refuse to start over a task store that is older than what the log knows of it (operator, 2026-12-30). Refuse a log put back alone to before a terminal row too (operator, 2026-12-31) | F2, F3, F4 | dev |
| A3 (done, PR #99) | Check the replay rule at dispatch; make release independent of a second read; run owed work on its own timer; one completion path that always wakes; order the last halt check with the commit | F5 to F8 | dev |
| A4 (done, PR #104) | Restore the verified signer sidecar; check for an existing backup before the marker; compare resolved paths; report a missing store with a marker as pending | F9, F10 | dev |
| A5 | Make the suite measure what it names, run the seven legs in the journey, tie the report to its inputs, read the scanner's list from the manifest. Then run the journey again and correct its record | F12 to F20 | dev, operator (new acceptance) |
| A6 (done) | One complete release rehearsal with `okr-report` and `sign-and-publish` before the tag | F21 | operator |
| A7 | Split `directed_task.rs` when A3 changes it | F22 | dev |
| P1 | Give each epic with stored state one story that owns lifetimes across stories: past every retention, two restarts, one side restored | F24 | operator, story author |
| P2 | Before recommending an acceptance, check for each headline number which line of code measures it | F25 | main agent |

## Decision records

Proposed, none written.

| Decision | Where | Approved |
|---|---|---|
| The start check compares claims, not assignment rows, and does not require the terminal claim | plan of 43.11, `cfca71b7` | not asked; A2 may change it |
| A Host upgraded with a policy file and no approval serves that file and reports `policy_unapproved` | plan of 43.13, `614ae419` | not asked |

## Acceptance verdict

Declared criteria: the requirements R1 to R16 of the epic file.

| Requirement | State |
|---|---|
| R1, R3, R5, R8, R10, R13, R14, R15 | met on the evidence read. Limits: R1 by F12; R8's test of every export format was not found; R14 with F11 and R15's presence-only check of the policy tool, both recorded in the plans |
| R2 | met with a deviation: the trace cannot show one of its edges (F15), and native completions are not traced |
| R4, R9 | **not met** after result retention (F1); R9 also F6 |
| R6, R7 | met in the normal and single-crash paths; gaps F5, F7, F8 |
| R11 | met for the live store; F3 and F10 are the gaps |
| R12 | **not met**: a store out of step with the log starts (F2, F3) |
| R16 | **not met** as written: the journey does not re-run the seven legs (F18), and its suite does not measure two of its named observations (F13, F14) |
| Kernel: epic net zero or below | met: no kernel file in the epic's diffs |

**Accepted with open items** (operator, 2026-12-30), on condition that A1 to A4 land before a v1.2.0 tag. The machine verdict was **rejected**. The central path holds in the evidence: 39 crash points, one crash each, nothing lost and nothing delivered twice. The failures are at long lifetimes and one-sided restores, which no test covered.

## Open questions

None. The operator ruled on F4 on 2026-12-31: such a log refuses the start.

## Assumptions

- The epic was taken from the operator's instruction to proceed after accepting 43.15.
- The machine verdict followed the rule that an unmet declared requirement is `rejected`. The operator decided afterwards, in the session.
- No team discussion (headless). Action items and decision records are proposals.
