---
id: 5
type: story
title: "Erasure, expiry and the retention floor never break the audit"
parent: epic-36-evidence-core
covers: [E36-REQ-36, E36-REQ-37, E36-REQ-40, E36-REQ-41, E36-REQ-42, E36-REQ-43, E36-REQ-54, E36-REQ-55, E36-REQ-56, E36-REQ-57, E36-REQ-59, E36-REQ-60, E36-REQ-67, E36-REQ-76, E36-REQ-79, E36-REQ-80, E36-REQ-128, E36-REQ-205, E36-REQ-206]
invariants: [INV-1, INV-5, INV-6, INV-7, INV-9, INV-10, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md, docs/adr/ADR-072-audit-store-rotation.md, RELEASE-HOLDS.md]
after: ['2B2', 3, 4, 6, 7]
refined: true
hitl: false
risk: high
---

# Erasure, expiry and the retention floor never break the audit

## Description

Closes the retention side of the epic and runs its exit checks on the final tree. The floor becomes 184 days: a smaller `audit_keep_days` refuses to boot and is named by `maos preflight --upgrade`; an unset value keeps everything and status reads unbounded. Expiry runs at the configured age and never earlier than the floor, a held segment stays, and an erasure still overrides the floor with its signed receipt. `maosctl audit status` reports bytes, the oldest retained row, the floor, the setting and the latest checkpoint, and reads degraded with its cause until every cause is gone. The story then confirms the claim rows, the kernel ledger, the feature shapes, the final paired benchmark and the full `discipline` run on the reviewed revision.

## Requirements

- **E36-REQ-36 — Floor at boot (OD-2, OD-4):** IF `audit_keep_days` is set below 184 days, THEN the Host shall refuse to boot with the `host_config_setting` refusal.
- **E36-REQ-37 — Floor at expiry (OD-2):** The Host shall expire no sealed segment whose newest row is younger than the larger of `audit_keep_days` and the floor.
- **E36-REQ-40 — Disk bound under conditions (OD-1):** WHERE `audit_keep_days` is set and nothing prevents expiry, the Host shall keep audit bytes at or under the baseline record's bound.
- **E36-REQ-41 — Unset means keep (OD-3):** WHERE `audit_keep_days` is unset, the Host shall expire no segment and report retention as unbounded.
- **E36-REQ-42 — Audit status:** WHEN the operator asks for audit status, the Host shall report bytes held, oldest retained row time, retention floor, expiry setting and latest checkpoint.
- **E36-REQ-43 — Upgrade report:** WHEN the operator runs `maos preflight --upgrade`, the report shall list an `audit_keep_days` value below the floor with its fix (OD-2, OD-4).
- **E36-REQ-54 — Kernel ledger:** Each story shall leave the measured `maos-kernel-core` tokei delta at zero or below, as `xtask kloc-check` measures it.
- **E36-REQ-55 — Claim rows:** WHEN a story closes or opens a claim, the story shall edit its `RELEASE-HOLDS.md` row, including the freshness boundary and the coverage boundary.
- **E36-REQ-56 — Feature shapes compile:** WHEN the epic exits, the `network`, `online-adapters` and `air-gap` feature shapes and the other shapes the workflow builds shall compile.
- **E36-REQ-57 — Full CI before built:** WHEN the last story of this epic lands, the `discipline` workflow shall show a successful result for every job on the reviewed revision.
- **E36-REQ-59 — Missing key and disk:** IF rotation is refused for lack of the audit key, THEN the Host shall write a rotation-refused row.
- **E36-REQ-60 — Erasure inside the floor (OD-9):** WHEN an erasure names rows younger than the floor, the Host shall scrub them regardless of the retention floor.
- **E36-REQ-67 — No runner is not green:** IF a `discipline` job is skipped, cancelled or got no runner, THEN the epic shall count that job as not passed.
- **E36-REQ-76 — Degraded retention shown (OD-1):** WHILE a hold, open erasure, rotation block or rotation refusal prevents expiry, audit status shall report degraded retention, its cause and segment span.
- **E36-REQ-79 — Expiry at the configured age:** WHEN a sealed segment's newest row is older than `audit_keep_days` and the floor and no hold names it, the Host shall expire it.
- **E36-REQ-80 — Holds keep segments:** The Host shall keep every sealed segment that holds a frame of a principal under legal hold or open erasure.
- **E36-REQ-128 — Bounded only when clear:** Audit status shall report retention as bounded only when no degraded condition applies.
- **E36-REQ-205 — Silent fork recorded:** `RELEASE-HOLDS.md` shall record that restoring database and signer state together is a silent fork, and that signer separation needs two principals.
- **E36-REQ-206 — Receipt attests the act:** `RELEASE-HOLDS.md` shall record that a receipt attests the act, not its authorisation.

## Acceptance from the design

- **Floor 184 (OD-2 B).** `KEEP_FLOOR_DAYS` is 184. `audit_keep_days` below it refuses to boot with the `host_config_setting` refusal naming the key and the floor; the value in `maosctl audit rotate` and the library call is refused the same way (E36-REQ-36).
- **Upgrade finding (OD-4 A).** `maos preflight --config <host.toml> --upgrade` lists an `audit_keep_days` below the floor, as a failure, with the line that fixes it, before the binaries are switched; it observes boot's decision and does not decide it (E36-REQ-43).
- **Unset keeps (OD-3 A).** With `audit_keep_days` unset no segment expires and status reads `unbounded_unset` (E36-REQ-41).
- **Expiry age.** A sealed segment expires when its newest row is older than the larger of `audit_keep_days` and the floor and no hold names it; at the floor plus one day under a 365-day setting nothing expires, after 365 days an eligible whole segment does, a held segment stays, and a hole in the middle of the retained history still verifies (E36-REQ-37, -79, -80).
- **Erasure inside the floor (OD-9 A).** A forget names rows younger than the floor and scrubs them, live and sealed, with a signed scrub receipt; the floor limits expiry only (E36-REQ-60).
- **Audit status.** `maosctl audit status` (a door verb with an offline fallback) reports `bytes_live`, `bytes_segments`, `bytes_tree_store`, `oldest_retained_row_time`, `floor_days`, `audit_keep_days`, `latest_checkpoint_size`, `latest_checkpoint_signed_at`, `tail_size`, `retention_state`, `observed_span_days_max`, `retained_age_days_max`, `rotation_blockers` and `backfill_progress` (E36-REQ-42).
- **Degraded, with its cause.** While a legal hold, an open erasure, a rotation blocker (`open_forget_intent`, `outstanding_redistill_request`, `completed_forget_marker`) or a rotation refusal prevents expiry, status reads the matching `degraded_*` state with the cause and the segment span; it reads `bounded` only when no degraded condition applies. The states of the other stories (`degraded_backfill`, `degraded_continuity`, `degraded_segment_files`, `degraded_erasure_recovery`, `degraded_key_missing`, `scrub_wal_pending`) come from the typed values those stories return (E36-REQ-76, -128).
- **Disk bound (OD-1 A).** Where `audit_keep_days` is set and nothing prevents expiry, audit bytes stay at or under the bound the formula of the baseline record gives: `rows_per_day * (keep_days + observed_span_days) * (row_bytes + salt_bytes) + live_bytes + manifests + tree_store`, with its constants from `docs/testing/e36-audit-baseline.md`; status shows the bound's conditions and the observed figures, not a promise under a hold, an open erasure, a missing key, an unset key, a rotation blocker or an unfinished backfill (E36-REQ-40).
- **Rotation refused for lack of the key.** When rotation is refused because the audit key is missing the Host writes a rotation-refused row, once per distinct reason (E36-REQ-59).
- **Exit checks, on the final tree.** (a) `RELEASE-HOLDS.md` states every key of `writer_interlock.erasure_limits`, the cost in `leaf_and_tree.retained_after_scrub.cost`, the paired-restore silent fork with the two-principal precondition (E36-REQ-205) and that a receipt attests the act, not its authorisation (E36-REQ-206); the row of Epic 22 that says the floor is 90 days is corrected; every story's row edit exists (E36-REQ-55). (b) The measured `maos-kernel-core` tokei delta is zero or below for each story and for the epic (E36-REQ-54). (c) The `network`, `online-adapters` and `air-gap` feature shapes and the other shapes the workflow builds compile (E36-REQ-56). (d) The journey `evidence_core_36` passes with every step of the contract, and the clean-room job verifies its bundle. (e) The paired benchmark of story 36.2-D is run again on the final tree and passes. (f) A full `discipline` run on the reviewed revision shows every job passed; a job skipped, cancelled or without a runner counts as not passed (E36-REQ-57, -67).
- **Compatibility at exit.** `ABI_VERSION` is 1, the ABI baseline is unchanged, v1.1 bundles and segment fixtures verify and read as one-element lists, and `schemas/audit-bundle.schema.json` is unchanged.
- **ADR-072.** The operator's dated amendment (floor, checkpoint coverage of rotation, scrub and expiry, expiry order and receipts, kept manifests, secure delete, the opener) exists before this story closes.

## Invariants & Boundaries

- Binding invariants: `INV-1` (kernel invariants hold (I2, log before deliver)), `INV-5` (fail closed), `INV-6` (no gaps in implementation), `INV-7` (no drift from the objectives), `INV-9` (kernel envelope), `INV-10` (compatibility), `INV-11` (payloads out of the signed log)
- Must not change: Erasure: a forget never waits for the floor; the floor limits expiry only.
- Must not change: Held segments: a segment holding a frame of a principal under legal hold or open erasure is never expired.
- Must not change: Evidence already issued: lowering nothing; a bundle and a segment issued before the floor change still verify, whatever days they were kept.
- Must not change: The kernel: `maos-kernel-core` gains no tokei line (zero forecast).
- Must not change: Earlier stories' tests: a test of 36.2-A to 36.7 is not narrowed to pass; one pinned to the old 90-day floor is updated, not deleted.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E36-REQ-36 | Boot with `audit_keep_days = 183`, then 184; the same values through `MAOS_AUDIT_KEEP_DAYS` and `maosctl audit rotate` | 183 refuses to boot with `host_config_setting` naming the key and 184; 184 boots | Host-config test (replaces the 89-day case in `host_config_22_1.rs`). Planted red: leave the constant at 90: the 183 case boots and the test fails |
| E36-REQ-43 | `maos preflight --config <host.toml> --upgrade` on a Host file with `audit_keep_days = 90` | A failure finding for `audit_keep_days` with its fix; the report's exit is non-zero; a file at 184 or unset lists none | Preflight test with the report JSON. Planted red: drop the finding: the test fails |
| E36-REQ-41 | Unset key, a segment older than a year, run the policy tick | No segment expires; status `retention_state = unbounded_unset` | Test. Planted red: default the key to the floor: the segment expires and the test fails |
| E36-REQ-37, E36-REQ-79, E36-REQ-80 | Simulated clock, `audit_keep_days = 365`: day 185, day 365, day 366; a held segment; a hole in the middle | Nothing expires at 185 or 365; an eligible whole segment expires at 366; the held segment stays; the remaining history verifies with a range in the middle | Simulated-clock test over the story-36.2-B2 state machine, then the verifier. Planted red: expire at the floor instead of the setting: day 185 expires and the test fails |
| E36-REQ-60 | Forget a principal whose rows are younger than the floor, live and in a sealed segment | The rows are scrubbed with signed receipts; no segment is expired; the floor changes nothing | Test. Planted red: make the scrub wait for the floor: the rows stay and the test fails |
| E36-REQ-42, E36-REQ-76, E36-REQ-128 | `maosctl audit status` in each state: clear, hold, open erasure, rotation blocker, rotation refusal, backfill, key missing, continuity break; and with `audit_keep_days` set and clear | Every contract field is printed; each condition prints its `degraded_*` state with the cause and the segment span; `bounded` appears only in the clear case | Status test per state. Planted red: report `bounded` under a hold: the test fails |
| E36-REQ-40 | Scaled run: set `audit_keep_days`, append for a simulated span, rotate and expire | Audit bytes stay at or under the bound of the baseline formula; with a hold the status says the bound does not hold | Scaled test with the baseline record's constants. Planted red: never expire: the bytes pass the bound and the test fails |
| E36-REQ-59 | Rotate with no audit key | One rotation-refused row per distinct reason, the log keeps growing | Test. Planted red: write a row per tick: the count assertion fails |
| E36-REQ-55, E36-REQ-205, E36-REQ-206 | Text check of `RELEASE-HOLDS.md` | Each erasure-limit key, the cost line, the paired-restore silent fork with two principals, the receipt-attests-the-act sentence and the corrected 184-day floor are present | Text test with the required phrases. Planted red: delete one: the test fails |
| E36-REQ-54 | `cargo xtask kloc-check` and `check-kernel-baseline` on the final tree against the pre-epic baseline | Delta zero or below | Gate run. Planted red: add a line to a kernel file: the gate fails |
| E36-REQ-56 | Build the five feature shapes (`air-gap` with no defaults, no defaults, `network`, `network,wasm-host` with no defaults, default) | All compile | Workflow steps and a local build of each. Planted red: break one shape's cfg: that build fails |
| Journey and benchmark at exit | Run `evidence_core_36` with every step and the paired benchmark of 36.2-D on the final tree | The journey passes; `steady` and `backfill` pass the paired rule | Journey test and `audit_append_harness compare`. Planted red: the 20 ms backfill gap: `backfill` fails |
| E36-REQ-57, E36-REQ-67 | The `discipline` workflow on the reviewed revision | Every job's result is success; none skipped, cancelled or runnerless; the run id and the conclusion are recorded in the plan | Hosted run read with `gh run view`. Planted red: none for the story; a skipped job is counted as not passed by the same read |

Verify: Boot with `audit_keep_days = 90` and see the refusal naming 184; run `maos preflight --upgrade` on that file and see the finding with its fix; on a simulated clock see nothing expire at 185 days under a 365-day setting and an eligible segment expire after 365; run `maosctl audit status` under a hold and see a degraded state with its cause; see the `discipline` workflow green with no skipped job on the reviewed revision.

## Code grounding

Opened in `/mnt/build/wt/36.2A` (HEAD `b6a9613a`, stories 36.1, 36.2-A and 36.2-C merged; uncommitted edits in `maos-tlog` and `log_connection.rs` were present when read, so lines in those files may move); lines are those of that tree on 2026-12-25. Where this story adds code the list names the file to create.

- `crates/maos-iac/src/adapter/transparency_log/rotation.rs:26` `KEEP_FLOOR_DAYS` (90), `:252` the error text, `:1043` the check in `expire_segments`; `crates/maos-cli/src/audit_rotation.rs:21-22` `KEEP_DAYS_FLOOR`, `:53-55` the message, `:75` `from_env`, `:196` the expiry call; `crates/maos-bin/src/host_config.rs:21` (the doc line 'at least 90'), `:930-945` boot validation; `crates/maos-bin/src/env_contract.rs:1046` the variable's purpose text.
- Tests pinned to 90: `crates/maos-bin/tests/host_config_22_1.rs:447` ('expiry floor is 90 days'), `crates/maos-bin/tests/audit_rotation_22_6.rs:847` ('On at 90 days'), `crates/maos-bin/tests/dormant_evidence_36_2a.rs:135` ('the aged segment goes at 90 days'), `crates/maos-bin/tests/two_host_delegation_2b.rs:1968-1983` (uses the constant); docs: `docs/maos.dev/run-maos.md:433`, `:463`, `docs/adr/ADR-072-audit-store-rotation.md:53`, `RELEASE-HOLDS.md:162` row 22-6.b ('at least 90').
- `crates/maos-bin/src/upgrade_report.rs:44` `SCHEMA`, `:100` `Finding`, `:282` `build`, the finding codes at `:52-71` and the `Severity::Failure` findings (for example `:512`, `:531`): where the `audit_keep_days` finding goes; its fix line follows the pattern of the others.
- `crates/maos-bin/src/audit_rotation.rs:114` `check_once`, `:145` `spawn_rotation_task` (rotation refusal printed with `eprintln!` today; the row is new), `:182` `rotate_now`; `crates/maos-iac/src/adapter/transparency_log/rotation.rs:647` `rotation_due`, `:699-745` the rotation blockers (`open_forget_intent`, `completed_forget_marker`), `:1042` `expire_segments`.
- `crates/maos-cli/src/cli.rs:536` `AuditQuery` (no `Status` yet: `maosctl audit status` is new), `crates/maos-cli/src/subcommands.rs:4795-4810` `audit_rotate` (the door-verb pattern), `crates/maos-control/src/lib.rs:395` `OperatorCommand`, `crates/maos-bin/src/operator_door.rs:1434`, `:4806`: the status verb; the typed state values it composes come from stories 36.2-B, 36.2-B2 and 36.2-D.
- `docs/testing/e36-audit-baseline.md` (constants for the disk-bound formula) and `docs/testing/e36-paired-run.json`; `crates/maos-bench/src/bin/audit_append_harness/compare.rs`: the final paired run.
- `xtask/src/kloc_check.rs` (`kernel_ceiling`, the only ceiling), the `check-kernel-baseline` gate (`xtask/src/main.rs:460`), `xtask/kloc.toml`: the kernel ledger; `.github/workflows/discipline.yml:730-752` (the `network,wasm-host` shape builds) and the other shape steps: the feature-shape check.
- `RELEASE-HOLDS.md` (the story-36.3 section from story 36.2-D and 36.3, and the Epic 22 row 22-6.b); `docs/adr/ADR-072-audit-store-rotation.md`: the operator's amendment; `crates/maos-journey-test/tests/evidence_core_36.rs`: the exit journey.
- `docs/controls/failure-modes.toml` and `xtask/src/check_failure_modes.rs`: both rows (`checkpoint_coverage`, `audit_retention`) exist, are `closed` and name tests that exist (E36-REQ-13 lives in 36.2-D; this story re-runs the gate).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/epic-36-evidence-core.md, sections Requirements, Constraints, Operator decisions
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-6--retention-expiry-and-the-disk-bound-ad-30 (C-6, AD-30)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-8--control-rows-ad-31 (C-8, AD-31)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-2--tree-store-cycle-backfill-and-append-path-cost-ad-26 (C-2, AD-26)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-12--activation-order-and-epic-exit-ad-36 (exit journey and claim row)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#story-acceptance (per-story acceptance table)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (retention, epic_exit, control_rows)
- prd — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md#chunky-story-slice-map (story map and requirement ownership)

## Notes

- Name in the PRD and the design: story 36.5.
- Decision (operator, 2026-12-23): OD-9 A: erasure overrides the retention floor with a signed scrub receipt.
- Decision (Winston, architect, 2026-12-23; design v1.4.0): the exit checks confirm that the RELEASE-HOLDS.md claim row states each key of contract writer_interlock.erasure_limits and the cost in leaf_and_tree.retained_after_scrub.cost (the five committed columns of an erased row cannot be verified).
- Decision (operator, 2026-12-24): OD-1 A: a measured bound under stated conditions with an explicit degraded status. OD-2 B: the floor is 184 days. OD-3 A: an unset `audit_keep_days` keeps forever and status reads unbounded. OD-4 A: a value below the floor refuses to boot and `maos preflight --upgrade` names it first.
- Decision (architect, 2026-12-25, contract v1.6.0 `story_rulings_v1_6_0` r7, r9, r13, proposed by Sofia and confirmed; the ADR-072 amendment and the hosted `discipline` run stay with the operator): 'named first' in OD-4 A is read as before the upgrade (the preflight tells the operator before the boot refuses). The finding is also a failure-severity finding, so it sorts with the other failures at the head of the report. If the operator meant first in list order among all findings, the report's ordering needs one more rule.
- Decision (architect, 2026-12-25, contract v1.6.0 `story_rulings_v1_6_0` r7, r9, r13, proposed by Sofia and confirmed; the ADR-072 amendment and the hosted `discipline` run stay with the operator): the design says audit status is composed here from conditions other stories produce. Stories 36.2-B, 36.2-B2 and 36.2-D return those conditions as typed values; this story builds the command and the `bounded` rule. Until it lands there is no status command, so no earlier story's acceptance can be read through one.
- Decision (architect, 2026-12-25, contract v1.6.0 `story_rulings_v1_6_0` r7, r9, r13, proposed by Sofia and confirmed; the ADR-072 amendment and the hosted `discipline` run stay with the operator): E36-REQ-205 and -206 are owned here, and the claim row is written in story 36.3. This story's exit check is that the row, on the final tree, contains each statement; it adds a missing one and rewrites none.
- Decision (architect, 2026-12-25, contract v1.6.0 `story_rulings_v1_6_0` r7, r9, r13, proposed by Sofia and confirmed; the ADR-072 amendment and the hosted `discipline` run stay with the operator): the epic's Done-when asks for a paired run at exit, and E36-REQ-03 to -05 belong to story 36.2-D. No requirement id owns the exit run; it is an acceptance line of this story and fails the epic when it fails.
- Operator-owned inputs the story cannot make: the ADR-072 amendment (the epic lists it as an operator touch point owned before this story closes) and the hosted `discipline` run (hosted CI is an operator approval, separate from epic status). The story's work is to have both checked and recorded; if either is missing the story is blocked and says which, with the evidence it did collect.
- The contract's `retention.floor_days` still says `pending: PRD OD-2 (B recommended; 180 if A)` although the operator decided B (184) on 2026-12-24; the architecture also reads 'PRD OD-2 recommended'. The decision stands; the contract text was corrected in v1.6.0 (2026-12-25).
- Assumption: the floor is a count of whole days of 86,400 seconds, as `DAY_NS` is today; there is no calendar-month arithmetic (the rejected option C).
- Assumption: the final `discipline` run is on the revision the reviewers read; a later commit starts a new run.
