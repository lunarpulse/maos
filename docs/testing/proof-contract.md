# Proof contract

Story `20-12-test-cost-budget-and-review-execution-contract` (2026-10-23), with the operator rulings for stories
`20-15-ci-build-once-nextest-archive` and `20-16-prepush-drift-gate` (2026-10-27). This page is the tracked
contract; the build and code-review customizations (`_bmad/custom/bmad-build.user.toml`,
`_bmad/custom/bmad-code-review.user.toml`) mirror it locally. `_bmad/` is gitignored, so those are per-checkout
copies, not the source of truth. The 20-15 and 20-16 sections state the ruled requirements, not evidence of landing
or passing runs.

Since the 2026-11-30 cutover, E0–E22 status is frozen in
`_bmad-output/implementation-artifacts/sprint-status.yaml`; E23+ status is the plan frontmatter `status` in
`_bmad-output/initiative-maos/`. Ticket references use the form `23.1`.

## The rule

**Proven-red on ONE image; green on the matrix once; a story owes one run on its final tree plus one planted-red run
on one image.**

- *Green on the matrix once.* `discipline.yml` runs every job (including the image matrices below) on a push to `main`
  and on `gh workflow run discipline.yml --ref <branch>`; a pull request runs the merge tier only (ADR-091). One full
  run on the story's final tree is the story's green proof. A story does not re-run the matrix to re-prove a tree that
  has not changed.
- *Proven-red on one image.* A planted mutation proves its control can fail. It is run once, on one image
  (`ubuntu-24.04` unless the plant's subject is image-specific), and recorded once under
  `_bmad-output/implementation-artifacts/<story>-evidence/` for historical stories, or alongside the E23+ ticket.
- *Before* (17-8): three full runs × four images = **6.3 job-hours** for one story's exit-line proof
  (`17-8-evidence/ci/run-c1-attempt2.json`, `run-c2.json`, `run-c3.json`).

## Plants (AC7)

- In place in the real tree; restored with `git checkout -- <file>` / `git stash`; rebuilt incrementally. Never a
  workspace copy, never a git worktree built into the shared target dir, never a second `CARGO_TARGET_DIR`.
- At most **one plant per AC** by default; more only where no gate or test can otherwise falsify the AC, each named.
- The Dev Agent Record, or E23+ plan evidence, states the plant count and the per-plant wall-clock.
- `profile.dev` uses `debug = "line-tables-only"` and `split-debuginfo = "unpacked"`, so the relink a plant forces
  writes less.

## Review re-execution (AC5)

- The reviewer re-runs the **focused suites** of the crates the diff touches and the gates those crates enrol, and
  names them with wall-clock in the Review section, or the E23+ plan's review evidence. A focused suite is
  `cargo nextest run -p <crate> --locked`; when the diff touches `maos-kernel-core`, add
  `cargo test -p maos-kernel-core --lib` (nextest's `default-filter` excludes those unit tests — they share one
  process-global clock base and run under libtest).
- The **workspace suite runs in CI**, not as a separate review re-execution. The required pre-push command below is
  an exception: it includes a local workspace suite before a story-tree push and does not replace CI proof.
- Mutation re-plants are recorded once by the dev pass; the review repeats one only for a disputed finding.
- **Closing a ticket re-runs the tree-bound tests that read its status.** Before the closing commit changing an
  E23+ plan `status` to `done`, run the ticket-tree gate and the relevant status readers. For frozen E0–E22 history,
  the former sprint-key rule required, before closing,
  `cargo nextest run -p xtask --locked --test recovery_lane_ceiling_rule`. (It keeps the ADR-069 envelope/alarm
  checks (24,000 / 23,000) and pins that the kernel row is the only `kloc.toml` ceiling; the per-crate ceilings were
  removed by operator decision 11 (WP-23), so the d11 ceiling ratchet and the cited-open-story rule no longer exist.
  20-12's xtask-ceiling red that motivated this rule is history, not a current failure mode.)
- **A manifest or admission change widens the focused set to every reader of it.** When the diff changes a checked-in
  manifest (`spirits/*/manifest.toml`, `examples/*/manifest.toml`) or the manifest/capability parser
  (`crates/maos-manifest/src`, `capabilities_required_to_scopes`), the focused set adds every test file that names
  that manifest or parser (`grep -rlE '<manifest path>|from_toml_str|gate_manifest|capabilities_required_to_scopes'
  crates/*/tests spirits/*/tests`), `cargo test -p maos-kernel-core --test spirit_boundary_invariants` and
  `cargo run -p xtask -- check-corpus`. (17-11's review patches added `openai` to the Researcher manifest and refused
  an empty provider prefix; the focused set passed and the landing-tree workspace run found two reds.)
- **Review by path (operator decision 5, 2026-11-23; replaces the reviewer-model, tiering, per-use-permission and
  four-layer rules).** A PR whose diff matches a glob in [`trust-boundary-paths.txt`](trust-boundary-paths.txt) owes
  one static review by a model family other than the author's, with at most two correction rounds. The PR body carries
  a `Reviewed-by-family: <family>` line. Findings that survive the second round become issues labelled
  `review-finding`. The operator waives the review with one PR comment. No other PR owes a review: CI is the gate.
  Honest limit: the `Reviewed-by-family:` line proves a review was claimed, not that it was independent; that needs a
  second identity. No CI step checks the line (no new gate).

### Retrospective size trend table

Since operator decision 11 (lean-gates WP-23, confirmed 2026-11-24) `xtask/kloc.toml` holds one row, the
`maos-kernel-core` envelope (ADR-069); every other crate is measured and printed by `xtask kloc-check`, never gated,
and a landing re-pins only the kernel exact pin (`xtask bless`, or `scripts/repin.py --apply`: values only, no per-landing
HISTORY block; history is the commit message). To keep the growth visible without a ceiling, every epic
retrospective produces one row of this table (documentation only: no gate reads it), measured on the retrospective
commit after `cargo fmt --all` with the prebuilt xtask and `tokei` 14.0.0:

```
git rev-parse --short=8 HEAD                          # the measured sha
xtask kloc-check --json                               # per_crate."maos-kernel-core", per_crate."maos-bin", aggregate
tokei xtask/src                                       # xtask src: Rust "Code" of the Total row
tokei xtask/tests                                     # xtask tests: Rust "Code" of the Total row
xtask check-kernel-baseline --json                    # kernel physical lines ("actual-lines"), the exact pin
```

| Retrospective | sha | kernel tokei | maos-bin | xtask src | xtask tests | aggregate |
|---|---|---|---|---|---|---|

`kernel tokei`, `maos-bin` and `aggregate` are the `kloc-check --json` values (`per_crate."maos-kernel-core"`,
`per_crate."maos-bin"`, `aggregate`); `xtask src` and `xtask tests` are the `tokei` Code totals of the two
directories (the `xtask` crate row of `kloc-check` counts production source only, so tests are tracked here, not
against a ceiling). Run `xtask check-kernel-baseline --json` in the same session and note the kernel physical line
count beside the row when the kernel pin moved during the epic. Append the row; never edit an earlier one.

## Test cost (AC1/AC2)

- `cargo nextest run --workspace --locked --no-fail-fast --profile ci` is the CI workspace command
  (`workspace-test-suite`), run in two shards that split the integration tests by the first letter of the target name.
  The junit of each (`target/nextest/ci/junit.xml`) feeds `cargo run -p xtask -- check-test-budget --junit <path>
  --junit <path>`, which judges them as one suite: a step of `merge-ready` on a pull request, the job
  `check-test-budget` on `main` (ADR-091). Shard 1 also runs `cargo test --locked --workspace --doc`
  (nextest does not run doctests) and `cargo test -p maos-kernel-core --lib`; neither is in the junit budget.
- Every test binary's Σ per-test time has a budget in `xtask/test-budgets.toml` (`default_seconds`; an
  `[[exception]]` names `binary`, `seconds`, `reason`, `owner`). Over budget is a warning. More than twice the budget
  is red, and so is a stale row (operator ruling 2026-12-29: runner speed must not block a merge). The gate is
  blocking at v1.0 since `18-0-green-main-ci-baseline` (operator ruling R3 2026-10-24).
- A pull request that changes only `_bmad-output/initiative-*/` Markdown or `tickets.toml` files runs
  `ticket-docs.yml` (the ticket-tree check, reported as `merge-ready`), not `discipline.yml`. The push to `main` always
  runs `discipline.yml`.
- No test spawns `cargo` (`Command::new("cargo")`, `env!("CARGO")`, `var("CARGO")`/`var_os("CARGO")`),
  `rustc` or `trybuild` unless the line before the call says `// expensive: <reason>`, the test is
  `#[ignore = "expensive: <reason>"]`, and its binary is listed in `[[expensive]]`
  (`cargo run -p xtask -- check-test-cost`). The `[[expensive]]` rows with `job = "expensive-tests"` run in that job,
  exactly that list, with `--run-ignored ignored-only`; every other row names the dedicated job that provisions its
  substrate and runs its ignored tests there (`--ignored`/`--include-ignored`, directly or through that job's gate).
  The `expensive-tests` job runs in `.github/workflows/discipline.yml` and is in `aggregate.needs` and
  `release-ready.needs` (it ran nightly in `ci-nightly.yml` under the CI release-ready program W3 and returned for GA;
  `repromotion.yml` is its 10-green dispatch); `check-test-cost` resolves a row's `job` in `discipline.yml` or
  `ci-nightly.yml`.
- A cargo call that compiles nothing — `cargo tree`, `cargo metadata`, `cargo locate-project`, `cargo pkgid` — says
  `// cargo-query: <reason>` on the line before instead, and stays in the default run (no `#[ignore]`).
  `cargo public-api` builds rustdoc JSON and stays expensive.
- Fixture binaries are built once by `cargo run -p xtask -- build-test-fixtures` (manifest at
  `$MAOS_FIXTURE_DIR/manifest.json` — an absolute path — default `<target>/maos-fixtures/`). A missing or stale
  fixture fails with that command in its message. For entries without a source tree ID, any recorded
  `.rs`/`.toml`/`.wit` input newer than the build makes the fixture stale; tree-ID provenance is specified below.

## Build once (20-15)

The ruled contract for the bucket consumers is one producer per architecture per discipline run: build on
`ubuntu-24.04` and `ubuntu-24.04-arm`, then consume the matching architecture's artifacts on both images of that
architecture. The same source tree, package set, features and profile as the original invocation are required;
workspace feature unification means a workspace archive must not replace a package-specific archive.

- Keep the original invocation families separate: `maos-bin` with `network,wasm-host`; `maos-bin` with `network`;
  `maos-kernel-core`; the `maos-wasm-host` T2 suite; `maos-escape-detector`; the combined `maos-host` /
  `maos-wasm-host` suites; and the standalone native-twin package. `workspace-test-suite` remains its own
  workspace build, not a package-specific consumer.
- Also produce, per architecture, a file artifact containing the fixture manifest and every listed artifact,
  including standalone probes outside `target/`, plus the release `maos` (wasm-host) and `maos-wasm-runner`
  binaries and debug `maos` and `maosctl`. Restore these at their identical absolute paths. The producer and the
  five selected consumer job families explicitly set `MAOS_FIXTURE_TRANSPORT=1`; this mode is also passed into
  systemd canary units. The producer requires a clean source checkout and seals each manifest entry with the source
  tree ID (`git rev-parse HEAD^{tree}`) and artifact identity. Transport consumers require and verify that provenance,
  including for manifest-owned profile fixtures `maosctl` and `worker-cli-fixture`: absent, corrupt or unsealed
  entries cannot downgrade to presence-only checks. Separately built, unregistered product binaries may still use
  the existing presence-only profile lookup.
  Ordinary own-build jobs and local callers, including CI jobs outside the selected consumers, retain the mtime
  staleness rule; `CI` or `GITHUB_ACTIONS` alone does not enable transport mode.
- Transport is run-scoped `actions/upload-artifact@v4` / `download-artifact@v4`, named with bundle, architecture
  and `github.sha`, with one-day retention and `if-no-files-found: error`; never use `actions/cache` for bundles.
  Consumers download their own architecture's artifacts from the same SHA. Extract nextest archives at the
  producer's `$GITHUB_WORKSPACE` path using `--extract-to` and `--workspace-remap`; hosted evidence must establish
  the path and 24.04-built binary compatibility on 26.04 for both architectures.
- Consumers `wasm-host-tests`, `cgroup-ceiling-delegated`, `cgroup-ceiling-undelegated`, and `epic-17-exit` run
  their archives with `cargo-nextest nextest run --archive-file`; `epic-18-exit` consumes debug binaries only.
  Pin one nextest version, `0.9.149`, for producers and consumers. Preserve test counts and marker specs, using
  `--color never` for parsed output and `--test-threads 1` / `--no-capture` where the original suite requires
  serial execution / captured markers.
- Consumers install no Rust toolchain and use no rust-cache; set `RUSTC`, `CARGO_BUILD_RUSTC` and `CARGO` to
  `/bin/false` at job level (all three denied). No `cargo build`, `cargo test`, or `cargo run` is permitted in a consumer: a missing
  artifact or attempted compile must fail, never silently rebuild. A failed producer skips its consumers and the
  fan-in fails closed. Keep consumer job names, image matrices, step names, count and marker pins,
  `aggregate.needs`, and the workspace junit feeding `check-test-budget`.
- Rootless canaries inside compiler-denied consumers use the same-run `network,wasm-host` archive through
  `MAOS_CGROUP_CANARY_ARCHIVE`; a missing or invalid override is red, never permission to compile. The workspace
  job and local callers without compiler denial retain their separate compiling canary mode.
- Consumer logs and externally directed scene outputs live under `RUNNER_TEMP`, outside the checkout. Existing
  test-owned Cargo scratch outputs may remain under ignored `target/tmp`; stage them under `RUNNER_TEMP` when
  uploading alongside those logs so artifact layout stays coherent. Do not weaken tree-ID provenance or ignore
  arbitrary untracked files to accommodate a consumer's own outputs.

## Mira and Nash prompt adoption (Story 30.1)

As of Story 30.1, the production Mira prompt is `signal-v2` (SHA-256
`4b34e1073478eaa7ff4a405808b20f063e6682c2dbd43f5011eda18552c31bfb`), bound to the current packet
`mira-v2.json`; the production Nash prompt is `phrasing-v2` (SHA-256
`f39801f6931f135cbf6404d36b633488901f6aa04ab28a2d427b18463550de4f`), bound to `nash-v4.json`.
The historical pairs are replay-only: Mira `signal-v1` (SHA-256
`19187eaf7eb586005a07a1be72463ab6b92e0b2c4ade811184dcb91a5e91b866`) with `mira.json`, and Nash
`phrasing-v1` (SHA-256 `86f9fc3d83da50156c82078143f5321b595615338471e1e7b736a3dc4b9a8020`) with
`nash-v3.json`. New admissions refuse the historical pairs.

The adoption rests on the 2026-12-12 local live measurements: one draw per cell, with agent-family independent labels
and adjudication. They were operator-run locally, not hosted evidence or billing evidence. No post-adoption live smoke
was run; it was optional and unauthorized.

The no-spend commands for this adoption are:

```sh
cargo test -p mira
cargo test -p nash
cargo test -p maos-bench
cargo test -p maos-bin --test native_task_22_8 --test eval_spirit_replay_28_4 --test residual_closure_29 --test manifest_model_pin_s1 --test smoke_mira_nash_tcp_8_13
MAOS_INFERENCE_MODE=replay cargo test -p maos-journey-test --test journey_always_on
```

## Standing local verification set (Epic 29, Story 29.4)

The integrated cross-epic local set for E24–E28. Reviews still select touched suites and the default pre-push stays
scoped to changed packages and direct dependants (above), so a change that breaks a cross-crate journey owned by
another epic is not seen by either; this block is the runnable list that closes that gap (the E26 retrospective's
omitted `maos-journey-test`). It is not a CI gate, not a replacement for the sprint-era lists, and every row is local,
offline and credential-free: no `--ignored`, no `--allow-skip`, no `record`/`live` inference mode, no provider key.
`crates/maos-bin/tests/residual_closure_29/verification_set_29_4.rs` parses this exact block (commented lines are
ignored; a filtered package, an extra flag or a live mode is a different selection) and names any required selection
that is missing.

```sh
# Cross-cutting: the whole journey package, older journeys included.
cargo test --locked --offline -p maos-journey-test
# E24
cargo test --locked --offline -p maos-bin --test operator_plane_24
# E25 (the offline verifier without --allow-skip; run after `cargo build -p maos-bin`)
cargo test --locked --offline -p maos-bin --test verify_25_1
cargo test --locked --offline -p maos-bin --test control_map_25
maos verify --offline
# E26
cargo test --locked --offline -p maos-journey-test --test journey_fleet
# E27
cargo test --locked --offline -p maos-bin --test manifest_model_pin_s1
cargo test --locked --offline -p maos-providers --test usage_s2
# E28 hermetic targets
cargo test --locked --offline -p xtask --test spirit_eval_protocol_28_1
cargo test --locked --offline -p butler --test halt_live_baseline_28_2
cargo test --locked --offline -p researcher --test distill_live_baseline_28_3
cargo test --locked --offline -p orchestrator --test ambiguity_baseline_28_4
cargo test --locked --offline -p maos-spirit-hello --test intro_baseline_28_4
cargo test --locked --offline -p mira --test signal_baseline_28_4
cargo test --locked --offline -p nash --test phrasing_baseline_28_4
# E28 filed CLI witnesses (replay only)
MAOS_INFERENCE_MODE=replay maos eval halt --class butler
MAOS_INFERENCE_MODE=replay maos eval distill --class researcher
MAOS_INFERENCE_MODE=replay maos eval halt --class orchestrator
MAOS_INFERENCE_MODE=replay maos eval intro --class hello-spirit
MAOS_INFERENCE_MODE=replay maos eval extract --class mira
MAOS_INFERENCE_MODE=replay maos eval phrase --class nash
# E35 (claims that hold, story 35.10): the exit journey, each closed hole's witness target (holes 1 to 5), the
# async TLS driver, and the gates that hold the failure-mode table and the outbound sites to the code.
cargo test --locked --offline -p maos-journey-test --test claims_hold_35
cargo test --locked --offline -p maos-bin --test outbound_streams_35_3
cargo test --locked --offline -p maos-bin --test remote_door_35_9
cargo test --locked --offline -p maos-bin --test egress_budget_35_5
cargo test --locked --offline -p maos-bin --test wasm_form_residuals_22_9
cargo test --locked --offline -p maos-bin --test launch_parity_35_7
cargo test --locked --offline -p maos-bin --test tls_async_35_10
cargo run --locked --offline -p xtask -- check-failure-modes
cargo run --locked --offline -p xtask -- check-outbound-sites
# E36 story 36.0: frozen golden fixtures (raw bytes, tree digest, no edit of a frozen row, kept versions, dual read) and
# golden-commit-before-implementation order. Needs full git history and python3; `--print-digest <id>` prints a digest.
cargo run --locked --offline -p xtask -- check-fixture-frozen
# E36 story 36.2-B (E36-REQ-155, E36-REQ-156): every place production code opens a SQLite database (`Connection::open*`,
# `ATTACH`, wrappers) is the one opener (`maos_tlog::open_log_connection`, which sets secure_delete) or a `not_log` entry of
# `xtask/log-openers.toml` with a reason. A log or segment site has no entry; the gate cannot tell a log from another
# database, so a `not_log` entry is a reviewed claim.
cargo run --locked --offline -p xtask -- check-log-openers
# E36 story 36.1: the standalone evidence verifier (`tools/verify-evidence/verify.py`) imports only the contract allow-list,
# loads no code dynamically, names no producer path and shares no source with the fixture generator. Needs python3.
cargo run --locked --offline -p xtask -- check-verifier-independence
# Air-gap (Story 29.6): the named compile control, then both posture profiles. The control is compile-only;
# the posture runs are the executed evidence, so a zero-test pass of `air-gap` alone is not a substitute.
cargo check --locked --offline -p maos-bin --bin maos --no-default-features --features air-gap
env -u CI cargo test --locked --offline -p maos-bin --test airgap_posture_23_6
env -u CI cargo test --locked --offline -p maos-bin --no-default-features --features network,wasm-host --test airgap_posture_23_6
```

Record executed/ignored/substrate-only counts per command. Limits of a green local run:

- `cargo test -p PACKAGE` is not a substitute for a named `--test TARGET`, and a zero-test filter is not evidence.
- `maos verify --offline` without `--allow-skip` is the filed E25 exit. Without confined T3 enforcement it reports
  SKIPPED and exits nonzero; that is not a no-skip pass. The offline witness is recorded separately from `verify_25_1`.
- `journey_fleet` is the fixture CLI with no provider; the signed-T3 and XFS legs are not exercised here. Do not run
  it again when its exact result is already in the package run.
- E27 rows are the two filed slices, not whole-epic acceptance. E28 rows are hermetic baselines: no ignored, live or
  paid activation, and no 28.4 acceptance. `distill_live_baseline_28_3` is a real green hermetic row: it pins the
  committed Researcher floors, the promoted `live-record` recording and the v1 prompt, and refuses a seed recording, a
  one-byte prompt edit, a missing judge agreement and a floor that is lowered or above its evidence. Its evidence is
  `local-record` (operator-run, not authenticated as hosted evidence, not billing proof) and ONE effective independent
  draw (`effective_independent_draws: 1`: the five deterministic repeats are identical); it is neither hosted
  authentication nor a measure of run-to-run variance. The target never reads the local evidence archive.
- E35 rows (story 35.10): `claims_hold_35` is also inside the package row above (the second run is the named
  selection, not new evidence). The five hole witnesses run in process and over loopback with scratch
  certificates; the budgeted-Worker live tests of `worker_budget_subject_35_5` are T3-gated (`MAOS_T3_RUNTIME`),
  print `SKIP:` without the substrate and are not in this set. The two `xtask` rows read source and the failure-mode
  table; they run no test and are not a substitute for the witnesses.
- Green local tests are not hosted, billing or enforcement proof.

### Known environment-bound reds (not fixed, masked or counted as passes)

Entries 1 and 2 are host-substrate failures recorded by the E25/E26 retrospectives and the Story 26.2 handoff inventory.

1. **`maos-bin` / `spawned_scope_17_3c` (seven tests).** Signature: panic
   `MAOS_17_2_CGROUP_MODE is required: environment variable not found` from `cgroup_test_mode()`
   (`crates/maos-bin/tests/spawned_scope_17_3c.rs`) when the variable is unset. Failing tests:
   `admitted_t2_echo_enforces_exact_live_caps_in_delegated_mode`,
   `fast_t2_crash_then_restart_orders_one_downgrade_after_crash`,
   `memory_only_t2_live_child_has_exact_rlimits_and_mode_truthful_journal`,
   `resource_downgrade_append_panic_follows_live_child_observer_installation`,
   `resource_downgrade_memory_only_is_persisted_for_each_fast_t2_restart`,
   `resource_downgrade_no_resource_or_fd_only_t2_spawn_emits_no_row`,
   `resource_downgrade_strict_cpu_pid_and_failed_t2_spawns_emit_no_row`.
   Outside the local pre-push default described below, an unset variable still produces this failure. An explicit
   `MAOS_17_2_CGROUP_MODE=undelegated` run exercises only the undelegated branches and is **not** delegated
   proof. Real ceilings need a local Linux host with a writable delegated cgroup v2 and `cpu memory pids` controllers,
   run through `scripts/run_cgroup_ceiling_17_2.py run --mode delegated` and followed by its `check-log` no-skip,
   count and required-name controls (Story 26.2 plan, handoff inventory rows 1–7 and its delegated commands).
   Rerun trigger: any change under the spawned-scope, cgroup or resource-downgrade paths, or a move to a delegated
   host. Unproven until then: live CPU, memory and PID ceilings.
2. **`maos-bin` / `wasm_skill_authoring_20_8`, only
   `signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper`.** Signature:
   `cli bridge sandbox refused: … declared CPU or PID cap requires a writable delegated cgroup`. A mode variable does
   not supply that resource. Rerun
   `cargo test -p maos-bin --test wasm_skill_authoring_20_8 signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper -- --exact`
   inside the delegated runner above on a host with writable delegated cgroup v2 (handoff inventory row 8). A
   publisher or tamper assertion failure after admission is **not** this environmental red. Unproven until then:
   verified-publisher journaling and tamper rejection under a real delegated cgroup.

For every rerun compare the test identity **and the first causal failure**, not binary names or counts alone. The
local pre-push exception below skips only the exact witness in entry 2 in undelegated mode; it is reported as skipped,
not passed. Neither entry may be reported as delegated proof from an undelegated or unprovisioned host.

## Pre-push (20-16)

Before **every push of a story tree**, require `cargo run -p xtask -- prepush` to exit 0. Record its exit and
wall-clock in the story's Dev Agent Record or the E23+ plan before the landing push. It mirrors CI's drift classes; the landing CI
run remains authoritative, and a local pass does not prove substrate-dependent marker values.

- **Default run is scoped (lean-gates WP-11, operator decision 6, 2026-11-23).** It runs `cargo fmt --all -- --check`, the
  gate loop, `cargo nextest run --locked` over `-p <changed workspace members and their direct dependants>`
  (members come from the merge-base diff; a dependant is any workspace package with a path dependency on a changed
  member), `cargo test -p maos-kernel-core --lib` only when the kernel changed, `cargo deny check` when `Cargo.lock` or
  `deny.toml` changed, and the docs legs when the docs trigger fires. A change no single member owns (`Cargo.toml`,
  `Cargo.lock`, `rust-toolchain.toml`, `.config/`) scopes to the whole workspace. **The trade, stated:** a broken
  test in a crate the diff does not touch is NOT seen by the scoped run (green scoped, red under `--full` and in CI).
- `--full` keeps the former default: the test leg unsets `CI` and `GITHUB_ACTIONS` and runs
  `cargo nextest run --workspace --locked --no-fail-fast`, `cargo test -p maos-kernel-core --lib` **unconditionally**,
  and `cargo test --workspace --doc`, plus the binary-size, test-budget and CI-pin legs below. The workspace
  resolution covers cross-crate scanners; nextest excludes kernel-core lib tests and does not run doctests.
  Substrate-dependent local skips are counted and printed, not treated as CI coverage.
- **Local cgroup ruling (operator decision, 2026-12-15).** The default and `--full` local pre-push test legs may run
  selected `maos-bin` tests without a delegated cgroup: they set `MAOS_17_2_CGROUP_MODE=undelegated` only when it is
  unset, preserving an explicitly supplied mode. In undelegated mode they skip and explicitly report only
  `wasm_skill_authoring_20_8::signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper`;
  every other selected test remains selected. The witness remains required in the hosted delegated lane and in
  explicit local delegated mode. This local exception changes neither runtime cgroup enforcement nor release and
  hosted CI requirements, and an undelegated local pass is not delegated proof.
- The aggregate self-executes the gates with their CI arguments: `stability-matrix --check`, `error-catalog-check`,
  `gen-abi-docs --check`, `check-serde-error-handling`, `check-workspace-count`, `check-manifest-schema-version`,
  `check-skill-schema`, `check-coverage-matrix-completeness`, `check-test-cost`, `check-env-contract`,
  `check-unsafe`, `check-service-boundary`, `check-kernel-baseline`, `kloc-check`, `check-breaking-md`,
  `check-composition-root-completeness`, `check-pub-field-constructors`, `check-dependency-closure`,
  `coverage-matrix`, and `check-corpus`; it also runs `cargo fmt --all -- --check`.
  Story 20-3b also pins standalone Blocking aggregate invocations: `abi-diff --base abi-baseline/v1-pre-bump.txt`,
  `check-empty-kernel`, `check-loom`, `check-fr47`, `check-a2a-sender-completeness`, `check-judge-config`,
  `check-security-md`, `templates-regen --check`, `corpus-staleness`,
  `calibrate --corpus calibration-seed-v0.1 --n 100 --p 0.95`, `check-ship-gate-completeness`,
  `check-pentest-gate`, `check-third-party-trial`, `check-trial-attestation`, `check-red-team-gate`,
  `check-migration-merkle`, `nfr-onb-1-gate --check`, and `cassette-age-gate`.
  The migration leg needs the same deterministic million-row corpus that CI generates before invoking it.
  On a fresh local checkout, provision it once with
  `env -u CI -u GITHUB_ACTIONS cargo run --locked --release -p maos-loom-lite --example generate_migration_corpus -- --out "$PWD/tests/corpora/migration-corpus-1e6.sqlite"`
  from the workspace root, or generate it elsewhere and set `MAOS_MIGRATION_CORPUS` to that absolute path.
  This is the real pinned corpus, not a reduced substitute; absence or oracle drift remains RED.
  The pin reads aggregate dependencies and executable xtask invocations, not summary-table echo strings.
  Assignment-prefixed and `env` commands and backslash continuations are parsed;
  other executable xtask shell shapes fail closed. Gate arguments are compared
  after whitespace/`--json` normalization: `--check` and baseline/calibration
  values remain binding. Explicit auxiliary exceptions are the NFR-Test-3
  `--dry-run` soft-floor measurement and expensive-suite selector discovery;
  fixture producer `--only`/`--release` setup is covered by the full local build,
  not treated as an alternative invocation of a Blocking gate.
  Explicit no-standalone-form exclusions: invariant-lock's PR/reviewer/journal context, the Epic-19 scene/twin
  reconciliation, target-matrix/signing release dry-runs, and the junit
  budget gate (already conditionally mirrored over fresh local junit). None is downgraded to advisory in CI.
  The release-binary mock scan (`check-mock-not-in-release`) is no longer a discipline job: `release.yml` runs it
  on every shipped `maos` binary.
  Hosted twin (CI release-ready program W2, 2026-11-15): the deterministic xtask gates listed above run on the hosted
  side as named steps of ONE job, `xtask-gates` (xtask built once; every gate step runs even when an earlier one is red,
  and the job then fails listing each step that did not pass; no `continue-on-error`, no retry), and the `maos-bin`
  smokes as named steps of `smoke-suite`. A gate's step name is its gate name, the command and `--json` output are the
  ones the per-gate job ran, and `check-ship-gate-completeness` enrols the ship gates that live there by step name.
  `check-workspace-count` and `check-corpus` stay
  jobs because other jobs `needs` them. The pin above reads the steps of `xtask-gates` exactly as it read the old jobs.
  Release gating (CI release-ready program W4, 2026-11-15; operator decision 1 of
  `_bmad-output/planning-artifacts/decisions-2026-11-14-release-ci.md`): `discipline.yml` has a second fan-in,
  `release-ready`, the release-critical SUBSET of `aggregate`. Neither runs on a pull request, whose verdict is
  `merge-ready` (ADR-091). `release-ready.needs` is `aggregate.needs` (with `v1-0-ship-gate` expanded into the jobs it fans in)
  minus the exclusion table `RELEASE_READY_EXCLUDED` in `xtask/src/check_ship_gate_completeness.rs`, one reason per row
  (merge-hygiene gates the plan names: `check-fuzz-targets`, `fuzz-build`, `check-env-contract`,
  `check-loom-substrate-drift`, `check-ship-gate-completeness`,
  `check-test-cost`, `check-test-budget`);
  `check-ship-gate-completeness` fails when the workflow drifts from the table or when a release-critical gate
  (`RELEASE_READY_R_SET`, including `check-stability-matrix`, `check-breaking-md`, `check-export-control`,
  `check-ko-coverage` and `workspace-test-suite`) is excluded. A red excluded `xtask-gates` STEP does not red
  `release-ready` but is printed in its job summary and as a warning; the excluded jobs are neither waited for nor read
  there. `check-release-precondition --kind <rc|ga|alpha>` picks the check-run(s) judged: a release candidate requires
  `release-ready`; GA requires `aggregate` (strict) AND `release-ready`; the alpha line requires `aggregate`; an
  unclassified kind is refused. Every check name is queried with the server-side `check_name=<name>&filter=latest`
  filter, and a run under any other name never matches.
  Build-free docs checks include route-manifest parity, glossary, anchors and ko coverage
  (`KO_COVERAGE_MIN=100`). The CI pin reader compares test-bound count pins against `cargo nextest list`, marker
  specs against emission-site counts, and checks color settings on parsed cargo/nextest output; it covers recognised
  count/marker shapes only, so a pin in an unrecognised shape is not checked locally. Marker handling
  (20-16 D-02 operator addendum 2026-10-27, C): a statically determinate marker is compared exactly; a marker
  emitted only dynamically is a named indeterminate SKIP; a marker with no emission site is RED. Actual marker
  values, including dynamic counts, remain CI-only, and CI's runtime marker pins are not weakened.
  Deprecation policy is enforced by the existing `stability-matrix --check` leg; the obsolete empty-channel
  check and its CR-2 exception retired in Story 20-3b.
  The 20-3b coverage spike selected NO-GO, so the hand-kept matrix and its completeness leg remain live.
  The error-catalog copied-binary fallback selects the nearest cwd ancestor
  containing a workspace manifest and `xtask/`. This is a **cwd trust
  assumption**, not authentication of the repository root: invoke it inside
  the intended trusted checkout. A hostile cwd tree can supply those markers
  and select a counterfeit workspace; the fallback does not authenticate a
  checkout, publisher or ownership boundary.
  Private spill identity publication uses POSIX `linkat` no-replace, not
  filesystem-specific `renameat2` flags. Fresh creation and reads work when
  NFS returns `EBADF` for an exclusive lock on a read-only directory handle.
  Legacy **empty** identity-sidecar recovery still requires a real exclusive
  lock: without one it refuses with a typed storage error naming the guarded
  directory/sidecar path, rather than unlinking a concurrent publisher's metadata.
  Creation and forget clean stale identity temps only under that lock; missing
  sidecars with no value files are removable debris, while unlabelled values
  fail closed with their path.
  `clippy-advisory` (a nightly job in `ci-nightly.yml` since W3) is deliberately outside this Blocking mirror and `aggregate.needs`: its non-denying
  `cargo clippy --workspace --all-targets --locked --message-format=json` output is checked by
  `clippy-ratchet --input <jsonl>` against `xtask/clippy-baseline.toml` (hosted: 1383 warning occurrences,
  897 source-distinct, measured by hosted run 41305010381 job `clippy-advisory`, ratcheted down from the 20-3b hosted
  figures 1456/904 of run 41233186774; hosted CI is the authority and
  a local toolchain may count lower). Both count ceilings ratchet; repeated library/lib-test emissions count separately.
  Source-distinct keys are package, level, code, message and primary source start/end ranges; target and
  secondary spans are excluded. Lower the pins when debt is intentionally reduced; do not increase them
  to hide newly introduced warnings. A failed/malformed/truncated clippy run cannot count as zero debt.
- Determine changes from `git merge-base origin/main HEAD` through HEAD, plus the working tree and untracked files;
  never fetch, and print the base SHA and its age. Run the release build, strip and size check (the one limit in `tests/integration/release-size-limit`) when
  `Cargo.toml`, `Cargo.lock`, `crates/maos-bin/**`, or a maos-bin dependency changes; run a fresh Docusaurus build
  and `gate-routes.js` when `docs-site/**`, `docs/errors/**`, or `xtask/error-catalog.toml` changes; run
  `cargo deny check` when `Cargo.lock` or `deny.toml` changes. Each untriggered conditional leg prints a named skip
  and reason. Required tools missing on a triggered leg are red, including missing `cargo-deny` for a lockfile
  change; a check that cannot run is never reported as passing. Local nextest-junit `check-test-budget` is advisory,
  because local timings are not CI timings.
- Exit 0 reports checks run, skips with reasons and wall-clock; exit 1 reports each failing check as
  `RED <check> — <artifact> — <pin or expected/actual>`. `--json` emits the same records. Do not silently leave
  tracked files modified by a leg: restore or report them.

## Local profile (AC3)

With `CI` and `GITHUB_ACTIONS` unset, a substrate-dependent test prints one `SKIP: <prerequisite>` line and passes;
with either set, the same test fails closed exactly as before (`tests/harness/ci.rs`). The dev container does not
export `CI`; the agent harness's tool shell does, so agents run local suites as
`env -u CI -u GITHUB_ACTIONS cargo …`.

## Image matrices (AC4)

A matrix stays only where the image is the test's subject (kernel, seccomp, cgroup v2, OCI runtime, WASM runtime of
that image); every other job runs one image. Each kept matrix carries its one-line reason in `discipline.yml`:

| Job | Images | Kept because |
|---|---|---|
| `t3-escape-corpus` | 2 × x64 | T3 containment is the image's kernel + OCI runtime (user namespaces, seccomp, netns). |
| `t3-smoke-busybox` | 2 × x64 | the live T3 boundary (uid/gid, netns) is the image's runtime. |
| `epic-17-exit` | 2 × x64 | the Epic-17 exit lines are product claims per shipped T3 image. |
| `cgroup-ceiling-delegated` | 4 | cgroup v2 delegation is the image's systemd + kernel. |
| `cgroup-ceiling-undelegated` | 4 | the Delegate=no fallback is enforced by the image's systemd; the negative control is per image. |
| `wasm-host-tests` | 4 | T2 seccomp and the WASM runtime are per kernel/arch (R17-50, exit line 3). |

`release-dry-run` is a *target* matrix (the release artifact per target triple), not an image matrix.
