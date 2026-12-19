# Epic 31 landing exits, re-verified at HEAD

**This is a re-verification at HEAD `84a099e21ffea519e4e5b06a2e5488efc627e0d8` on 2026-12-18, not the original landing run.** It answers retrospective findings F3 and the `## Rerun` blocker: it shows the `verify` exit of each Epic 31 ticket (31.1-31.6, from `tickets/tickets.toml`) passing hermetically at one current revision with nonzero test counts. It does not replace, and makes no claim about, the runs recorded in each plan at its own landing revision.

- Revision: `84a099e21ffea519e4e5b06a2e5488efc627e0d8` (branch `bmad/31.4-one-resolver`, worktree `/home/lunarpulse/dev_ws-e314`); source files at this revision include everything through the final 31.6 review fix, the 31.5 refusal work and the later epic 32-34 changes that share these crates.
- Date: 2026-12-18.
- Environment: `env -u CI -u GITHUB_ACTIONS CARGO_TARGET_DIR=/mnt/build/cargo-maos-e314 CARGO_BUILD_JOBS=4 cargo ... --locked --offline`, one session; `cargo build -p maos-bin -p maos-cli` was run first (already up to date).
- Every command of each ticket's `verify` was run; a command whose test count was zero would be reported as a failure. None was. The count is the sum of `test result: ok. N passed` lines of the command; identical commands shared by several tickets were run once and the result is repeated.

| Ticket | Command | Exit | Tests run (passed) |
|---|---|---|---|
| 31.1 | `cargo test ... -p maos-providers --test model_attribution_f1` | 0 | 5 |
| 31.1 | `cargo test ... -p maos-bin --test manifest_model_pin_s1` | 0 | 13 |
| 31.1 | `cargo test ... -p maos-bin --test model_attribution_cost_f1` | 0 | 3 |
| 31.1 | `cargo test ... -p maos-providers --test recorded_completion_28_4` | 0 | 14 |
| 31.2 | `cargo test ... -p maos-providers --test provider_refusals_f2_f4` | 0 | 6 |
| 31.2 | `cargo test ... -p maos-kernel-core --test inference_error_mapping_f2` | 0 | 5 |
| 31.3 | `cargo test ... -p maos-providers --test model_profiles_s3a` | 0 | 16 |
| 31.3 | `cargo test ... -p maos-bin --test manifest_model_pin_s1` | 0 | 13 |
| 31.3 | `cargo test ... -p xtask --test model_currency_gate` | 0 | 21 |
| 31.3 | `cargo test ... -p maos-bin --test residual_closure_29` | 0 | 43 |
| 31.4 | `cargo test ... -p maos-providers --test anthropic_5_5_live_leg_correction` | 0 | 33 |
| 31.4 | `cargo test ... -p maos-providers --test model_resolver_s3b` | 0 | 4 |
| 31.4 | `cargo test ... -p maos-bin --test eval_distill_18_3` | 0 | 54 |
| 31.4 | `cargo test ... -p maos-bin --test request_plan_parity_31_4` | 0 | 12 |
| 31.5 | `cargo test ... -p maos-providers --test admitted_models_s1` | 0 | 6 |
| 31.5 | `cargo test ... -p maos-providers --test model_profiles_s3c` | 0 | 4 |
| 31.5 | `cargo test ... -p maos-providers --test known_models_s5` | 0 | 7 |
| 31.5 | `cargo test ... -p maos-bin --test known_models_parity_31_5` | 0 | 4 |
| 31.5 | `cargo test ... -p maos-bin --test eval_distill_18_3` | 0 | 54 |
| 31.5 | `cargo test ... -p maos-providers --test anthropic_5_5_live_leg_correction` | 0 | 33 |
| 31.5 | `cargo test ... -p xtask --test model_currency_gate` | 0 | 21 |
| 31.5 | `cargo test ... -p xtask --test model_profile_diff_s3c` | 0 | 7 |
| 31.6 | `cargo test ... -p xtask --test model_profile_steward_s9` | 0 | 18 |
| 31.6 | `cargo test ... -p xtask --test model_profile_diff_s3c` | 0 | 7 |
| 31.6 | `cargo test ... -p xtask --test model_currency_gate` | 0 | 21 |

Other checks at the same revision:

| Command | Exit | Result |
|---|---|---|
| `cargo fmt --all --check` | 0 | clean |
| `cargo run -q -p xtask -- check-kernel-baseline` | 0 | `PASSED (maos-kernel-core/src = 29349 lines, 89 files, pinned 29349)` |

No failed tests; none of the known baseline reds or flaky tests is among the targets, so no rerun was needed.

## 31.6 final-fix coverage

The 31.6 plan's [review fix round](../tickets/story-the-model-profile-steward-procedure-plan.md#review-fix-round) says it was "applied without compiling or running anything". At this revision, after that fix and everything later, the 31.6 exit ran: `model_profile_steward_s9` 18 passed (1 ignored: `steward_regenerate_real_tree`, the explicit write helper, deliberately not run), `model_profile_diff_s3c` 7 passed, `model_currency_gate` 21 passed, all exit 0. Items from the fix round that this run exercised by name include `steward_audit_real_tree` (the new read-only audit), `the_real_tree_is_in_steady_state`, `a_failed_install_restores_every_file_and_leaves_no_staging` and `a_held_lock_refuses_regeneration_and_is_left_alone`. So the post-fix code compiles and its tests pass at this revision; this is not evidence of what the builder ran then.

## Limits

- Not run: hosted CI, the hosted container image-size measurement and `xtask prepush`. The [31.4 plan](../tickets/story-one-resolver-decides-sampling-and-the-anthropic-off-switch-plan.md#implementation-notes) records the same limit (hosted image measurement of the compact projection against the unchanged 140,022,361 B cap was deferred; "not run: `cargo run -p xtask -- prepush`, hosted CI and the hosted image measurement"). The 31.4 image-evidence limitation therefore stays open.
- Revision-specific: results hold for this HEAD only, and for this machine's cargo target directory and toolchain.
- Targets listed above only; the whole workspace suite and the baseline-red/flaky tests were not run.
- No live provider calls; all exits are hermetic.
