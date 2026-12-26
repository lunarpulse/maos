---
title: 'pch/36.5 Erasure, expiry and the retention floor never break the audit'
type: design-note
ticket: '5'
created: '2026-12-25'
status: done
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
---

# Plan and closure (Amelia). Written and edited statically: nothing was compiled or run (no cargo, rustc or docker). Every claim below is "built", never "passed".

## What was built

| Area | Change | Where |
|---|---|---|
| Floor 184, one constant | `KEEP_FLOOR_DAYS = 184`. Boot (file key and a held `MAOS_AUDIT_KEEP_DAYS`), `RotationPolicy::check`, the library call (`expire_segments*`, dormant and active) and `maosctl audit rotate` (offline reads `RotationPolicy::from_env`) all read it. | `rotation.rs`, `maos-cli/src/audit_rotation.rs`, `maos-bin/src/host_config.rs` |
| Boot refusal | `HostConfig::load_inner(.., enforce_keep_days)`: the file key and a non-empty `MAOS_AUDIT_KEEP_DAYS` go through `validate_setting("audit_keep_days", ..)`; the message names the key and 184. A garbage env value now refuses as well (was: a per-tick refusal in the loop). | `host_config.rs` |
| `preflight --upgrade` | `resolve_for_report` skips only the keep-days floor; `upgrade_report::build` pushes `audit_keep_days_below_floor` (failure, first in the list, fix names key, 184 and the env name) by calling boot's own `audit_keep_days_refusal`. | `host_config.rs`, `preflight_cmd.rs`, `upgrade_report.rs` |
| Unset keeps | Unchanged policy (`keep_days: None`); status reads `unbounded_unset`. | `retention_status.rs` |
| `ExpirySkip` surfaced | `ExpiryReport::refusal()`, `ExpirySkip::{describe, word}`; `rotate_once_gated` carries `skipped`; the Host loop logs the lines once per change (`changed`); `audit rotate` (door and offline) prints `explain_due` (read-only outlook), JSON key `segments_due_and_kept`. | `expiry.rs`, `maos-cli/src/audit_rotation.rs`, `maos-bin/src/audit_rotation.rs`, `subcommands.rs` |
| Wall clock | The `DueGate` guard also applies on a Host with no tree store (`expire_dormant` honours `options.admit`; it did not). | `expiry.rs` |
| Rotation-refused row | `RefusalTracker` (print once, row once per distinct reason, again after the refusal ended); `journal_rotation_refused` uses `try_journal` (panic caught, a full disk never stops the loop; the row is retried next tick). Intent `audit.rotation.refused`. | `maos-bin/src/audit_rotation.rs`, `retention_status.rs`, `checkpoint.rs` (`try_journal` is now `pub(super)`) |
| `maosctl audit status` | Door verb `GET /v1/audit/status` (a read: no operation id, no completion row; `OperatorCommandPort::audit_status`, default `None` = 404, `Some(Err)` = 503) with an offline fallback that opens the log read-only and writes nothing but dead exporters' partials. Exit 0 `bounded`/`unbounded_unset`, 1 any other state, 2 log cannot be opened. JSON on stdout, causes in words on stderr. | `maos-control/src/lib.rs`, `maos-cli/src/audit_status.rs`, `maos-bin/src/audit_status.rs`, `operator_door.rs` (one method), `cli.rs`, `subcommands.rs` |
| Status core | `TransparencyLogAdapter::retention_status(&StatusInputs) -> RetentionStatus`, `kept_due_segments`, `legal_hold_principals`, `disk_bound_bytes` with the baseline record's constants. The expiry outlook reuses `eligible()` so status and pass cannot disagree. | new `retention_status.rs`; `expiry.rs` (`expiry_outlook`); `rotation.rs` (`rotation_blocker_rowids`, shared with `rotation_floor`) |
| Stale partials | **Not removed by status** (review finding 9: a GET is a read). The Host removes them at its start and at every completed scrub; the offline case is served by the next export. The sentences that named status as a remover (contract `private_artifacts`, the arch text, story 36.3, claim row 36-3.l) are corrected. | `maos-cli/src/audit_status.rs`, texts |
| No key, backfill never ends | `summary` says in words: "Nothing expires: this Host has no evidence key, so its backfill cannot end and no head can be signed ..." when the key probe fails on an active store. | `retention_status.rs::summarise` |
| Docs / contract text | `RELEASE-HOLDS.md` row 22-6.b (184, no longer "at least 90"); run guide (key table, command table, floor text); `env_contract.rs` purpose text. The claim-row statements of 36.3 were checked: all present, none added (text test below). | |

## Review pass 2026-12-25 (FableExpiry, twelve findings, Main's rulings)

| # | Fix | Test (planted red) |
|---|---|---|
| 1 | replay key = HMAC under a random secret in `forget_replay_secret`; both forms read; 36-3.n says what a retry does after a lost database; the 36.6-B plan table corrected | `retention_36_5.rs::the_forget_replay_key_is_an_hmac_under_a_secret_that_lives_only_in_the_live_database` (old SHA-256 again) |
| 2 | `complete_forget_intent` deletes the person's `uninstall_open` rows | `a_forget_clears_the_person_from_an_unfinished_uninstall` (drop the delete) |
| 3 | stored report loses `held_principal_ids`; the rest of the report checked, no other person | `the_stored_forget_report_names_no_one` (keep the key) |
| 4 | offline policy from `--config <host.toml>` (a set variable wins), else `policy_unknown` -> `degraded_unreadable` | `retention_active_36_5.rs::an_offline_status_reads_the_policy_from_the_host_file_and_never_guesses` (environment only) |
| 5 | below the floor `expire_active` runs with `threshold = i64::MIN`: `prepared` is undone, `receipted` finished, no receipt names a keep under the floor | `expiry_tests/machine.rs::a_call_under_the_floor_undoes_a_prepared_row_and_authorises_nothing` (old order) |
| 6 | aggregates on a read-only connection (no `count(*)`, no adapter mutex), one scan per segment for all holds and erasures together (`naming_scan`), the outlook reuses it (`Naming`); `rotation_cut` replaces `rotation_due` | `retention_36_5.rs::a_scaled_run_stays_under_the_bound_and_a_hold_says_the_bound_does_not_hold`: 96,000 rows, 39 segments, two holds and an erasure; status under 20 s and no append over 3 s (red: `count(*)` under the mutex again) |
| 7 | `degraded_expiry_overdue` (due for more than 3600 s and still there, any cause) and `degraded_over_bound`; both added to the contract list | `a_segment_due_for_longer_than_the_gate_period_is_degraded_until_it_expires` (leave the check out), `bytes_above_the_bound_under_its_conditions_are_degraded` (do not push it) |
| 8 | the hint "start the Host once" on a missing `forget_open` | read in the cause text |
| 9 | status removes nothing and no longer retries a WAL truncate (`rotation_cut`); the texts corrected | `the_status_removes_nothing_and_answers_on_a_read_only_disk` (call the removal again) |
| 10 | ADR amendment corrected in place, each correction marked and dated | text |
| 11 | the texts that said 90 (and the worked example of the baseline record, recomputed for 184) | `the_bound_formula_reproduces_the_baseline_records_worked_example` |
| 12 | a forget's or uninstall's owed truncate is `scrub_wal_pending`; the cap of four applies on a dormant Host | `a_forget_whose_wal_truncate_is_blocked_reads_scrub_wal_pending_until_it_ran` (leave `forget_truncate_pending` unset), `a_dormant_host_expires_at_most_four_segments_in_a_pass` (drop the truncate) |

Also: `door_status` no longer returns a `Result` (the 503 arm stays in the route for a port that can fail); `ExpiryOptions.max_new` stays (the dormant path reads it now). Still unverified by a compiler: all of the above.

## Decisions I took (flag for Winston or the operator)

1. **`degraded_unreadable`** (confirmed by the operator, with choices 2, 8 and 9, 2026-12-25) is a state added to `retention.status_states`. Without it a read that failed has no honest state (`bounded` would lie). Contract text needs one line; the state is listed in `STATE_ORDER` last and `unreadable` carries the list.
2. **A rotation blocker reads degraded only while rotation is due and its cut reaches the blocker** (`rotation_due(..) >= lowest blocker id`). A completed-forget marker stays in the log for good; reading degraded forever after any uninstall would make the state useless. The blockers are always listed in `rotation_blockers`.
3. **A hold or open erasure reads degraded only if a retained sealed segment names the principal** (or the hold/intent cannot be read: fail closed, every segment). A hold that names no segment prevents nothing.
4. **With `audit_keep_days` unset**, `degraded_hold`, `degraded_open_erasure` and `degraded_backfill` are listed but the state stays `unbounded_unset` (they only matter once expiry is on); every other cause (key, continuity, files, erasure recovery, blocked rotation, unreadable) wins over `unbounded_unset`.
5. **Rotation refusal** is evaluated live, not from the row: missing key -> `degraded_key_missing`; a refused policy -> `degraded_rotation_blocked`; the Host's current non-key refusal string (`audit_rotation::current_refusal`) -> `degraded_rotation_blocked`. The row (`audit.rotation.refused`) is the log-side record (E36-REQ-59); status does not depend on reading it back.
6. **`tail_size`** = (`leaf_count - signed_size`) + live rows with id above `leafed_through_id`: rows not yet covered by the latest signed head. `null` while dormant. `oldest_retained_row_time` and `latest_checkpoint_signed_at` are Unix nanoseconds (integers).
7. **Disk bound**: `rows_per_day` is observed (retained rows over the retained time span, at least one day); the live term is the record's floor plus `rows_per_day * rotate_days * live_bytes_per_row`; manifests `816 * (ceil((keep+span)/rotate_days)+1)`. Status prints `holds`, the unmet conditions, `bound_bytes` (null when not promised), `within_bound` and the constants. Bytes above the bound do not change the state (a segment that is due and not yet admitted is above it for an hour); `within_bound: false` is shown.
8. **Exit code of `audit status`** is mine (not in the story): 0 clear, 1 degraded, 2 cannot open. An offline status on a log it cannot read is exit 2, never a clean answer.
9. A **garbage** `MAOS_AUDIT_KEEP_DAYS` (not a number, zero) now refuses the boot too, same code.
10. **`audit rotate` still seals and does not expire**; it explains why each due segment stays (read-only outlook). It was not given an expiry pass: that would be a new way to delete from the CLI.

## Verification table -> tests (each with its planted red, for the cargo session)

| Row | Test | Planted red |
|---|---|---|
| E36-REQ-36 | `crates/maos-bin/tests/host_config_22_1.rs::the_retention_floor_is_184_in_the_file_and_in_the_environment` (also `audit_policy_keys_reach_their_registered_names_and_keep_days_has_a_floor`, `a_keep_days_below_ninety_refuses_the_binary_with_host_config_setting` (name kept; checks 184), `a_held_keep_days_below_the_floor_refuses_the_binary_even_with_a_fine_file`); library and CLI: `retention_36_5.rs::a_value_below_the_floor_is_refused_by_the_library_the_policy_and_the_environment` | leave `KEEP_FLOOR_DAYS` at 90 |
| E36-REQ-43 | `preflight_upgrade_35_8.rs::an_audit_keep_days_below_the_floor_is_a_failure_finding_with_its_fix` | drop the finding in `upgrade_report::build` |
| E36-REQ-41 | `retention_36_5.rs::an_unset_keep_days_expires_nothing_and_the_status_reads_unbounded_unset` | default the key to the floor |
| E36-REQ-37, -79 | `crates/maos-cli/tests/retention_active_36_5.rs::expiry_waits_for_the_setting_and_never_for_the_floor` | expire at the floor, not the setting |
| E36-REQ-80 | `retention_active_36_5.rs::a_held_segment_stays_and_a_hole_in_the_middle_of_the_history_verifies` | drop the hold check in `eligible` |
| E36-REQ-60 | `retention_active_36_5.rs::a_forget_inside_the_floor_scrubs_live_and_sealed_rows_and_expires_nothing` | make the scrub wait for / refuse young rows |
| E36-REQ-42, -76, -128 | `retention_36_5.rs::the_status_reads_bounded_only_when_nothing_prevents_expiry` (clear, hold, unreadable holds, key, refusal, policy), `an_open_erasure_and_its_rotation_blocker_read_degraded_with_their_cause`, `something_the_status_could_not_read_is_never_bounded`; active: `retention_active_36_5.rs::an_unfinished_backfill_reads_degraded_and_a_host_without_a_key_says_nothing_expires`, `a_status_of_a_stopped_host_reads_continuity_and_segment_files_from_the_files`, `a_status_during_a_rotation_always_answers`, `the_status_removes_nothing_and_answers_on_a_read_only_disk`; door: `crates/maos-control/tests/audit_status_route_36_5.rs::the_audit_status_is_an_authenticated_read_and_a_failed_status_is_not_a_200` | report `bounded` under a hold |
| E36-REQ-40 | `retention_36_5.rs::a_scaled_run_stays_under_the_bound_and_a_hold_says_the_bound_does_not_hold`, `the_bound_formula_reproduces_the_baseline_records_worked_example` | never expire |
| E36-REQ-59 | `retention_36_5.rs::a_rotation_refusal_writes_one_row_per_distinct_reason_and_the_log_keeps_growing` | a row per tick |
| ExpirySkip surfaced | `retention_36_5.rs::a_due_segment_that_stays_says_why` | drop skips in `rotate_once_gated` |
| Wall clock | `retention_36_5.rs::a_step_of_the_wall_clock_expires_nothing_before_the_second_check_an_hour_later` (+ the existing `due_gate_36_2b2.rs`) | ignore `admit` in `expire_dormant` |
| E36-REQ-55, -205, -206 | `crates/maos-bin/tests/release_holds_text_36_5.rs` (both tests) | delete one phrase from `RELEASE-HOLDS.md` |
| E36-REQ-54, -56, journey/benchmark, -57/-67 | commands below (cannot run now) | as in the story |

Pinned tests updated, none deleted: `host_config_22_1.rs` (89 -> 183/89 pair, 90 -> 184), `audit_rotation_22_6.rs` (floor constant, floor-1 refused), `dormant_evidence_36_2a.rs`, `siem_network_23_4.rs` (3 calls), `otel_wiring_23_3.rs` (184, +185 days), `tests/review.rs` (constant). `two_host_delegation_2b.rs` already used the constant. `docs/controls/failure-modes.toml` `audit_retention` row names the new tests.

## Exit checks: exact command list for the later cargo session (run in this order, on the reviewed revision, machine quiet)

```sh
# 0. Build once, targeted; fix compile errors (nothing here was compiled).
cargo check --locked -p maos-iac -p maos-cli -p maos-control -p maos-bin --tests
# 1. The story's own tests (each binary under 60 s summed).
cargo test --locked -p maos-bin --test retention_36_5 --test release_holds_text_36_5 --test host_config_22_1 --test audit_rotation_22_6 --test dormant_evidence_36_2a --test siem_network_23_4 --test otel_wiring_23_3 --test two_host_delegation_2b
cargo test --locked -p maos-bin --features network,wasm-host --test preflight_upgrade_35_8 -- an_audit_keep_days_below_the_floor
cargo test --locked -p maos-cli --test retention_active_36_5 --test due_gate_36_2b2 --test evidence_since_36_4
cargo test --locked -p maos-control --test audit_status_route_36_5
cargo test --locked -p maos-iac --lib -- review expiry_tests
# 2. Planted reds: for each red above apply it, run the named test, see it fail, restore the source.
# 3. Gates.
cargo xtask check-failure-modes
cargo xtask check-env-contract
cargo xtask check-kernel-baseline
cargo xtask kloc-check                      # E36-REQ-54: kernel tokei delta zero or below, per story and for the epic
cargo xtask check-test-budget               # see the open item on maos-iac lib
cargo xtask check-ticket-tree
cargo xtask check-fixture-frozen
cargo xtask check-log-openers
cargo xtask check-workspace-count
cargo xtask check-dependency-closure
cargo xtask check-serde-error-handling
cargo xtask check-breaking-md
# 4. Feature shapes (E36-REQ-56): five builds.
cargo check --locked -p maos-bin --no-default-features --features air-gap --lib --bins --tests
cargo check --locked -p maos-bin --no-default-features --lib --bins --tests
cargo check --locked -p maos-bin --no-default-features --features network --lib --bins --tests
cargo check --locked -p maos-bin --no-default-features --features network,wasm-host --lib --bins --tests
cargo check --locked --workspace --all-targets
# 5. Compatibility at exit.
cargo test --locked -p maos-bin --no-default-features --features network,wasm-host --test online_adapters_23_0
cargo run -p xtask -- abi-diff --base abi-baseline/v1-pre-bump.txt --json   # ABI_VERSION 1, baseline unchanged
git diff --exit-code -- schemas/audit-bundle.schema.json
# 6. Journey (builds maos and maosctl first), then the paired benchmark on the final tree.
cargo build --locked -p maos-bin -p maos-cli --bins
cargo test --locked -p maos-journey-test --test evidence_core_36
cargo build --release --locked -p maos-bench --features kernel_measurement --bin audit_append_harness
target/release/audit_append_harness compare ...   # exact line: docs/testing/e36-audit-baseline.md section 3; steady and backfill must pass the paired rule
# 7. Hosted run (operator): gh run list --workflow discipline.yml --commit <sha>; gh run view <id> --json conclusion,jobs
#    every job success; skipped, cancelled or runnerless counts as not passed (E36-REQ-57, -67).
#    Recorded 2026-12-26: run 51898399460 on a8c1aef6, conclusion success on attempt 4, 125 jobs, none skipped or
#    cancelled. Attempts 1 to 3 failed check-test-budget only: a suite over its limit on a slow hosted runner (a
#    different suite each time). Merged as PR #81 (53b10f88).
```

## ADR-072 amendment: ADOPTED by the operator, 2026-12-25, and written into `docs/adr/ADR-072-audit-store-rotation.md`

Checked against the code before writing: item 2 was made exact (the cycle leafs sealed segments; rotation and reseal bump `registry_generation`); item 8 named the wrong Decision items (it is items 5 and 7, now struck through in place); item 1 gained the garbage-value sentence and item 7 the route, `degraded_unreadable`, blocker rule and exit codes. Items 3 to 6 were true as stated. The text below is the original proposal.

> **Amendment 2026-12-__ (Epic 36, evidence core) — proposed text.**
> 1. **Floor.** The expiry floor is 184 days (operator decision OD-2 B, 2026-12-24), replacing 90. `audit_keep_days` below it, in the Host file or in `MAOS_AUDIT_KEEP_DAYS`, refuses the boot (`host_config_setting`); `maos preflight --upgrade` lists it first. Unset keeps every segment and `maosctl audit status` reads `unbounded_unset`.
> 2. **Checkpoint coverage.** Rotation, scrub and expiry are covered by signed heads of the tree store: a segment is sealed under the tree, a scrub rewrites its commitments and signs a receipt, an expiry signs a receipt over the range it removes.
> 3. **Expiry order and receipts.** `prepared` (archive the manifest, rebuild every leaf of the range against a covering signed root), `receipted` (one transaction re-reads holds and open erasures, signs the receipt, stores nodes and tiles), `unlinking`, `done`. A hold before the receipt stops the expiry; after it, recovery finishes.
> 4. **Kept manifests.** `segments/expired/<seq>.manifest.json`, the expiry receipts and the tree nodes are kept for good.
> 5. **Secure delete.** Log and segment databases are opened with `secure_delete` on through the one opener; a sealed scrub reseals by copy, update, `VACUUM INTO` and rename.
> 6. **The opener.** One connection opener (`maos_tlog::open_log_connection`), gated by `cargo xtask check-log-openers`.
> 7. **Status.** `maosctl audit status` is a door read with an offline fallback; it reads `bounded` only when nothing is degraded and everything was read; the disk bound of `docs/testing/e36-audit-baseline.md` is promised only under its stated conditions.
> 8. Consequence: items 3 and 5 of the Decision list ("floor 90", "below 90 is a refusal") are superseded by item 1 of this amendment; segments sealed before the floor change still verify.

## API signatures I was unsure of (all unverified by a compiler)

- `retention_status.rs`: `use super::*` brings `Connection`, `OptionalExtension`, `Path`, `AuditError`, `SegmentRef`, `ExpirySkip`, `RotationError`, `KEEP_FLOOR_DAYS`; `ContinuityBreak: Display` (checked); `PendingScrub` fields `seq, op_id, first_id, last_id, phase` (checked); `Self::read_legal_holds`, `Self::segment_mentions`, `Self::outstanding_forget_intents_on` are private/`pub(super)` and I call them from a descendant module (legal in Rust, never compiled).
- `expiry.rs::expiry_outlook` builds `Pass { dir, reader, keep_days, now_ns, threshold, protected }` by hand; matches the struct as read, never compiled.
- `rotation_due(&self, ..)` takes `&self` and calls `retry_wal_truncate`; status calls it (the Host's own tick does every 60 s).
- `HostConfig::load_inner` closure typing for `held` in the new host_config test (`|value: &'static str| move |name: &str| ..`).
- `maos_audit::list_legal_holds_readonly` returns `Vec<LegalHoldRow{principal_id,..}>` (checked in source).
- `door_client::Response::{status, body_json()}` and `DoorError::{ConnectRefused, NotInitialized(_)}` as used by `durable_verb` (checked).
- `Response::error(503, code, &str)` in `maos-control` (checked: `fn error(status: u16, code: &str, detail: &str)`).
- Tests: `rig.verify` exit 0 and `counts.expired > 0` for the held/hole bundle (the 36.2-B2 test shows it for a test-kit store; the rig store was not run); `scrub_forget_frames` returns the 5-tuple (checked in `dormant_evidence_36_2a.rs`); read-only copy opens in a `0o555` directory may fail on SQLite's `-shm` (the test accepts "cannot open" as the honest outcome and skips when privileged); the scaled test assumes about 270 bytes per row so that 1,200 days exceed the bound by about 40 percent (if the red does not bite, raise `PER_DAY`).
- The scaled test inserts rows with raw SQL: the live table has no extra NOT NULL column beyond the twelve listed (read in `SEGMENT_SCHEMA_SQL`, same shape as the live table).

## Open items

- ADR-072 amendment: done (operator ruling 2026-12-25). BREAKING.md entry and contract `status_states`/`status_command` added the same day.
- **Hosted `discipline` run:** done, 51898399460 (see the exit checks, step 7).
- `check-test-budget`: `maos-iac` lib is already over 60 s (207 s, per the 36.2-B2 report); my additions to that crate are in-crate only in `review.rs` (one constant). No new in-crate test module.
- Claim-row phrases are read from `RELEASE-HOLDS.md` while WinstonForget edits row 36-3.n; the text test names `forget rows written before story 36.6-B carry the principal's id readable`: re-run it after that edit.
