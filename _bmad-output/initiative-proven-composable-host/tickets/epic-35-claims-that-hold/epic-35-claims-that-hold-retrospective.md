---
epic: epic-35-claims-that-hold
date: 2026-12-22
verdict: accepted-with-open-items
criteria: declared
headless: false
---

# Epic 35 "Claims that hold" retrospective

## Epic summary

- Epic: [epic-35-claims-that-hold](epic-35-claims-that-hold.md), branch `proven-composable-host`, range `0b46de61..90aa80eb` (23 commits, 338 files, +45,547 / −2,076).
- Unfinished tickets (`pending_tickets`): none.
- All ten tickets are at `built` (state `review`). None is marked `done`.
- Going-in concerns: none given.

| Ticket | Story | Plan | Range measured | Commits | Review lenses recorded |
|---|---|---|---|---|---|
| 35.1 | Controls declare failure modes; one Host settings shape | [plan](tickets/story-every-control-declares-how-it-fails-and-the-host-has-one-set-plan.md) | `0b46de61..97de5f06` | 1 | quick |
| 35.4 | A Spirit starts only with a budget | [plan](tickets/story-a-spirit-starts-only-with-a-budget-or-with-a-logged-warning-plan.md) | `97de5f06..ee671569` | 2 | quick |
| 35.6 | Publisher pins | [plan](tickets/story-a-rewritten-package-and-pin-cannot-run-an-installed-spirit-plan.md) | `709511c7..a4e23454` | 2 | quick |
| 35.2 | One policed HTTP factory | [plan](tickets/story-every-http-request-the-host-makes-goes-through-one-policed-factory-plan.md) | `a4e23454..5d73ac40` | 6 | quick, security lens |
| 35.3 | Raw streams vetted | [plan](tickets/story-raw-stream-connections-are-vetted-and-the-outbound-hole-closes-plan.md) | `1224f9ae..0207d1e8` | 1 | quick |
| 35.5 | Worker spend held at the proxy | [plan](tickets/story-a-cli-worker-s-provider-spend-is-held-to-its-budget-at-the-e-plan.md) | `0207d1e8..daf32b56` | 3 | quick, security lens |
| 35.7 | `validate --host` equals boot | [plan](tickets/story-maos-spirit-validate-host-gives-the-verdict-boot-gives-plan.md) | `cd88c8de..c9e0f400` | 3 | quick, security lens |
| 35.8 | `preflight --upgrade` | [plan](tickets/story-an-operator-sees-every-upgrade-refusal-before-switching-bina-plan.md) | `c9e0f400..26834110` | 1 | quick |
| 35.9 | Remote operator door over TLS | [plan](tickets/story-a-remote-operator-directs-the-host-over-tls-with-a-per-reque-plan.md) | `26834110..78b0e3b0` | 2 | quick, security lens |
| 35.10 | Async driver on the shared listener | [plan](tickets/story-another-face-can-mount-on-the-shared-tls-listener-s-async-dr-plan.md) | `78b0e3b0..90aa80eb` | 1 | quick |

Ranges come from the story commit subjects, not from `baseline_revision` alone: 35.3 and 35.7 record the same baseline (`1224f9ae`), and so do 35.8 and 35.9 (`c9e0f400`). Build order: 35.1, 35.4, 35.6, 35.2, 35.3, 35.5, 35.7, 35.8, 35.9, 35.10.

Trace report: no uncovered requirement ids, no dangling covers or invariants, no unmapped OKRs, no cover drift, no missing plan links or context.

### Evidence inventory

| Evidence | State |
|---|---|
| Epic file, architecture doc, `contract.yaml`, ten story files, ten plans, commits and diffs | available |
| Run folders in the epic folder | none exist |
| Previous retrospective in this initiative | none: epic 35 is its first epic |
| Session logs | the orchestrating session's transcript exists; used only for the two process findings that say so |
| CI runs of this branch | none: the branch was never pushed |

Analyses: aggregate views, spec reconciliation, `bmad-review` adversarial, edge-case and verification-gap lenses over the 19,076-line source diff, a hands-on behaviour check, and a test run of the affected crates with a base comparison. Every finding below marked "confirmed" was re-checked against source or reproduced. The others are reviewer reports with a source reference.

## Findings

Disposition: **fix now**, **defer**, or **accept**.

### Test results (confirmed by running)

Affected crates, `--no-fail-fast`, `erasure_live_20_11` excluded (it did not compile at base either). 7,689 tests run, 79 failed. The same tests were run at base `0b46de61`.

| Group | Tests | Cause |
|---|---|---|
| Fail at base too: provider goldens and bench (only when packages are built together) | 21 | feature unification |
| Fail at base too: `spawned_scope_17_3c`, `wasm_skill_authoring_20_8` | 8 | no delegated cgroup here |
| Fail at base too once the `target` symlink is reproduced: `eval_distill_18_3` | 39 | workstation: `target` points outside the workspace |
| **Caused by this epic** | **11** | below |

- **T1, fix now.** `erasure_uninstall_13_5b` (3 tests): uninstalling an unknown Spirit exits 5 `failed` ("unknown Spirit … in populated Transparency Log") instead of 4 `not_found`. Boot on a default Host now writes a `provider_endpoint_undeclared` row, so the log is never empty. Reproduced by hand. Story 35.2.
- **T2, fix now (needs a ruling).** `maos-kernel-core::io_redaction_and_status_20_4`: a provider redirect now reports `Transport("outbound_redirect_refused")`, not `ProviderRejected { status: 302 }`. Callers lose the status and the error class. Story 35.2.
- **T3, fix now.** `interop_session_23` and `a2a_v1_23_5::ac3`: an undeclared loopback A2A peer is refused. The behaviour is ruled (D-35.2-07); the journey inputs were not updated. The `ac3` cause is [INFERENCE] from its "card was never fetched" message.
- **T4, fix now.** `cost_docs_20_14`: story 35.5 removed the only "Worker CLI" sentence from `docs/maos.dev/run-maos.md` (`daf32b56`).
- **T5, fix now.** `online_adapters_23_0`: the pinned feature list lacks what 35.9 and 35.10 added to `online-adapters`. CI runs this test in a dedicated step (`.github/workflows/discipline.yml`).
- **T6, fix now.** `cohort_daemon_smoke_13_5c`: the source list has 83 files, `src/` has 98. Fifteen new files are outside that negative scan.
- **T7, fix now.** `bounded_postures_2b`: the test searches the source for `rest.parse::<SocketAddr>()`, which formatting split over two lines. Behaviour is unchanged (`transport.rs:1058-1065`).
- **T8, fix now.** `root_spawn_home_isolation_16_1`: `claims_hold_35.rs` spawns `maos` without naming a home in a form the scan accepts.

### Security and correctness

- **S1, fix now, confirmed by reproduction.** `preflight --upgrade` puts the offending line of a malformed `operator.toml` into the JSON report, including a credential in the registry URI (`upgrade_report.rs:386-396`). Story 35.8's review patch claimed no parser text from operator files is echoed.
- **R1, fix now, reproduced by the behaviour check.** `--upgrade` exits 0 while `serve` refuses: a declared loopback registry without `development_http`.
- **R2, fix now, confirmed.** `--upgrade` does not run the remote-door / A2A audience check that boot runs (`main.rs:11440-11484`), so a clean report can precede exit 78 `host_config_a2a`.
- **R3, fix now, confirmed.** An invalid MCP server policy flag is replaced by a strict policy and the endpoint is judged instead of reporting boot's refusal (`outbound_io.rs:405-411`).
- **R4, fix now, confirmed.** Cohort peer endpoints are split without checking the `tls://` scheme or `SocketAddr` form (`outbound_io.rs:529-534`); the transport rejects what the report admits.
- **R5, fix now, confirmed.** A malformed SIEM or Postgres setting disappears from the report instead of becoming a finding (`outbound_io.rs:618-625`).
- **R6, fix now, confirmed.** `log_path.exists()` treats an unreadable transparency log as an empty one, so recorded yanks vanish (`preflight_cmd.rs:341-348`).
- **R7, fix now, behaviour check.** With an encrypted-file secrets backend and an undeclared KMS endpoint, `--upgrade` exits 2 with no findings and no fix line.
- **R8, fix now, confirmed.** Three fix texts are wrong: manifest members are told to run `--installed <path>`; the old-default Ollama pin fix ignores an explicit `MAOS_OLLAMA_URL`; schema-1 Workers are told to add a budget entry that is never read (`upgrade_report.rs:637-750`).
- **R9, fix now (needs a ruling).** An undeclared Ollama default is a `failure` (exit 1) on every default Host, including one that never used Ollama, although `serve` only logs it. The guide defines failure as "the new release refuses it". This follows D-35.8-01 B.
- **R10, defer.** A mounted face that moves `AsyncConn` into another task keeps the socket open after shutdown; only its permit is freed. Recorded as a limit in ADR-077.
- **R11, accept.** `--upgrade` reports the cast, not every installed Spirit. Boot launches only the cast. R8's wording says "every installed Spirit".
- **R12, defer.** `read_private_key` uses `rustix` outside `cfg(unix)` (`host_remote_door.rs:229`), and `rustix` is a Unix-only dependency. A non-Unix build with online adapters cannot compile. No such build is in CI.
- **R13, defer.** `maosctl` maps a DNS failure for the remote door to exit 78 instead of 69, and tries only the first eight resolved addresses.

### Offline verification report accuracy (reviewer report; R14 confirmed)

- **R14, fix now.** The hole-5 leg's evidence always says "in-process compile", also when the sandboxed runner answered (`verify_exercises.rs:2665`).
- **R15, defer.** The hole-5 leg reads the Host's real archive directory (`verify_exercises.rs:2560`), so unrelated history can fail it.
- **R16, defer.** The hole-1 leg's declared witness accepts any non-policy error, returns SKIPPED after an already measured violation, and its limit text says no connection is made while the network build connects to a scratch listener.

### Operator messages (behaviour check)

- **M1, fix now.** `installed_publisher_unanchored`, the most likely upgrade refusal, never names `publisher_pins_file`.
- **M2, fix now.** `otlp_endpoint_refused` and `kms_endpoint_refused` name neither the endpoint nor `outbound_private`.
- **M3, defer.** `maosctl` https errors speak of "operator bearer" and "unreachable"; `publisher_pins_unprotected` does not say why; `maos verify` needs an audit key the guide does not mention; leg output on stderr carries no leg label; `docs-site/` copies of the run guide lack every new key.

### Verification gaps

- **V1, fix now, confirmed.** The prepush test leg stops at the `erasure_live_20_11` compile error, so **it executed no tests in any of the ten stories**. CI's workspace test builds the same target.
- **V2, fix now.** No CI job runs the remote-door witnesses without online adapters, or `door_https_no_tls_35_9` without default features. `verify_25_1` expects a PASS that a network-free build cannot produce.
- **V3, fix now, confirmed.** `check-failure-modes` accepts any function with the witness name, `#[test]` or not (`check_failure_modes.rs:174-182`).
- **V4, defer, confirmed.** The journey compares hole numbers, not leg ids, with the closed rows (`claims_hold_35.rs:611-620`).
- **V5, defer.** No live Worker makes a provider call: the class-to-spend binding of a spawned Worker is unproven (35.4 AC8, 35.8 AC19, in `deferred-work.md`).

### Aggregate views

- **Architecture, accept.** The one new production cross-crate edge is `maos-domain/tokio` (optional), ruled by the architecture doc. No new cycle.
- **Duplication, defer.** Endpoint parsing is written twice (consumers and the upgrade judge); R4 and R5 come from that. Protected-file readers and PEM loading differ for stated reasons or are shared.
- **Growth, defer.** `verify_exercises.rs` 3,541 lines (+1,502), `xtask/check_outbound_sites.rs` 1,813 (new), `tls_listener.rs` 1,129 (new), `host_config.rs` 1,076 (+559), `outbound_io.rs` 797 (new). `main.rs` is 20,414 lines but shrank by 136 in this epic.

### Spec reconciliation

- **Spec drift, reconcile.** `contract.yaml` omits the `postgres` class and `external_sites`; it says consent recipients count only earlier members, while the code also counts any installed package (ruled by 35.7); R5 promises more than the shipped `--host` guarantee; the async face receives `AsyncConn`, not `TlsStream`.
- **Records, fix now.** The plans say plants "not run" and reviews "owed" where the orchestrating session ran both (session transcript). The repository holds no evidence of either.

## Behaviour verification

Built `maos`, `maosctl` and `maos-spirit`, throwaway homes, no tracked file changed. Exercised: `serve` with each new Host key, budget `warn` and `refuse`, publisher pins, `preflight --config` and `--upgrade` against `serve`, `verify --offline` (all five hole legs PASS), the remote door with a real CA and ES256 assertions (bearer refused 400, missing assertion 401, valid assertion 200), and a v1.1-style Host file. `claims_hold_35` passed. Not exercised: live Workers, provider traffic, `spirit install` against a registry, Researcher or Butler casts, limits under load.

## Previous-retro follow-through

Nothing to follow through: this initiative has no previous epic folder and so no previous retrospective.

## Action items

Proposed, not applied. Owner "dev" means the normal build loop.

| # | Action | Findings | Owner | Blocks merge |
|---|---|---|---|---|
| A1 | Make the test leg run: fix the `erasure_live_20_11` compile error (pre-existing) so prepush and CI execute tests | V1 | dev | yes |
| A2 | Keep a boot-written provider row from turning `uninstall` of an unknown Spirit into `failed` | T1 | dev | yes |
| A3 | Rule on the redirect error class, then fix code or test | T2 | operator, dev | yes |
| A4 | Repair the remaining epic-caused test failures | T3–T8 | dev | yes |
| A5 | Never put operator-file parser text in the upgrade report; test with a canary | S1 | dev | yes |
| A6 | Make `--upgrade` agree with boot, reusing boot's parsers and checks | R1–R7 | dev | yes |
| A7 | Correct the report's fix texts and rule on the Ollama severity | R8, R9 | operator, dev | no |
| A8 | Name the key or declaration in the three upgrade refusals; correct the hole-5 evidence line | M1, M2, R14 | dev | no |
| A9 | Close the CI and witness-check gaps | V2, V3 | dev | no |
| A10 | Reconcile `contract.yaml`, epic R5 and R8 wording; record plants and reviews in the plans | spec drift, records | Sofia (`bmad-agent-po`) | no |
| P1 | Process: a failing compile in a test leg is "no test evidence". Attribute a red by running it at the base, not by its name. Two reds were called pre-existing during this epic and were not (`cost_docs_20_14`, `cohort_daemon_smoke_13_5c`) | V1, T4, T6 | orchestrator | — |
| P2 | Process: at story close run every test target of each touched crate, not only the story's own files; repo-wide pin and source-scan tests break silently otherwise | T3–T8 | orchestrator, story template | — |
| P3 | Process: a report that claims parity with boot needs one parser and one check list per setting, with a test that feeds the same bad input to both | R1–R5 | story template | — |

Deferred: R10, R12, R13, R15, R16, M3, V4, V5, the duplication and growth items.

## Decision records

One candidate passes the test: story 35.10 accounts for kernel-owned outbound sites with an `external_sites` table field instead of scanning kernel code, trading scanner completeness for an unchanged kernel pin ([plan](tickets/story-another-face-can-mount-on-the-shared-tls-listener-s-async-dr-plan.md), commit `90aa80eb`, C1, C5). Approved by the operator and written as [ADR-078](../../../../docs/adr/ADR-078-kernel-outbound-sites-are-named-not-scanned.md). The other major choices already have ADR-074 to ADR-077.

## Acceptance verdict

**Rejected** (machine verdict, declared criteria). The operator confirmed it on 2026-12-22 and ordered A1 to A6 fixed on this branch. Rulings for the fixes: T2, restore the previous error class and status while still refusing the redirect; R9, warning unless the cast or settings use Ollama, then failure.

| Done when | State |
|---|---|
| OKR-1 holes 1–5 closed, each with its witness | the table and witnesses hold; hole 3's live Worker and hole 5's accepted-witness admission are unproven |
| `verify --offline` and `RELEASE-HOLDS.md` show each closed hole | met |
| Failure-mode table, its check, outbound gate fails a planted connect | met; the check does not require the witness to be a test (V3) |
| Hermetic journey; feature shapes compile | met |
| `preflight --upgrade` ships with the refusals | **not met**: it can report clean for a Host that boot refuses (R1, R2) and it can print a credential (S1) |
| Kernel ledger nets to zero or below | met: 22,948 tokei, delta 0 |

Blocking: 11 test failures caused by the epic, including a changed exit code and a changed provider error class (T1, T2) against C6; S1; R1 to R7 against R8.

## Remediation (same day, after the verdict)

Commits `6b52bf4f` (A1–A4) and `2c21c60d` (A5, A6, ruling R9).

- **A1–A4.** The `erasure_live_20_11` compile error is gone, so the test leg runs: 9,658 tests in prepush. `uninstall` of an unknown Spirit exits 4 again. A refused redirect carries its status again and is still not followed. The other epic-caused test failures are repaired.
- **A5, A6, R9.** Operator-file parse errors report a fixed reason and position. The upgrade report uses boot's registry port, audience check, MCP policy and cohort, SIEM and Postgres parsers. With the encrypted-file secrets backend it reports provider checks as unjudged, as a failure. The undeclared Ollama default is a warning unless the Host uses Ollama.
- **Review.** `gpt-6.1-terra` reviewed both batches and found three more defects (encrypted-backend credentials judged from the environment, a missing KMS source reported as a warning, a `[host.a2a]` value echoed). All three were patched. The patches had no second review.
- **Verification.** Affected crates, `--no-fail-fast`: 7,709 tests, 68 failed, none new against the base. 29 fail at base and 39 are the workstation `eval_distill` artifact. The nine gates run separately pass. Prepush still has three red steps, all present at base: `check-pub-field-constructors`, `fmt` (`xtask/src/main.rs`) and the test leg (the failures above).
- **Without a test:** R6 (an unreadable log cannot be produced through the binary), and no revert check was run for most of the new tests.
- **Still open:** A7 fix texts (R8), A8, A9, A10, and the deferred findings.

**Re-judged: accepted with open items** (operator, 2026-12-22, after A1–A6 and R9). The operator ordered A7–A10 fixed on this branch. The rejection above is the verdict on `90aa80eb`.

**A7–A10**, commit `b90a6bff`:

- **A7, A8.** The three fix texts clear their findings. The unanchored-publisher refusal names `publisher_pins_file`. OTLP and KMS refusals name scheme, host and port, and `outbound_private`. The hole-5 evidence says which runner answered.
- **A9.** CI runs the remote-door witnesses without online adapters and without default features. `check-failure-modes` rejects a witness that cannot run.
- **A10.** `contract.yaml` and epic R5 and R8 match the code. The plans record the plants and reviews the session transcripts show. Not evidenced, and left open: the 35.4 `budget_absent`, 35.6 always-admit pin, 35.7 compile-case-and-leg and 35.10 handshake-timeout plants, and separate other-family reviews for 35.3 and 35.10.
- **Review.** `gpt-6.1-terra` found four defects (a `\` path shown as part of an endpoint host, two witness-detection errors, a wrong mixed-runner evidence line). All four were patched. The patches had no second review.
- **Verification.** 7,720 tests in the affected crates, 68 failed, none new against the base. Nine gates pass. The new CI steps were run locally only.
- **Still open:** the deferred findings (R10, R12, R13, R15, R16, M3, V4, V5, duplication, growth).

## CI on PR #78 (first run of the branch)

The first run of `discipline` (2026-12-22) had 13 red jobs. Local verification had not shown any of the causes:

- `InstalledSpirits::boot` gained two arguments in 35.7; a feature-gated test support file was never compiled locally.
- `claims_hold_35` needs `maos-wasm-runner` and `maos-spirit` beside `maos`; the workstation had both, the CI jobs did not.
- The J1 two-host gate still named the connect call that 35.3 replaced.
- A loopback Postgres (13.6b journey) and the epic-17 echo destination now need an `outbound_private` declaration. A shipped `worker-sandbox.toml` run needs `worker_egress=http://127.0.0.1:18081`.
- The release binary grew from 46,601,032 B to 63,497,440 B: the 35.7 hole-5 `compile_check` fallback links the WebAssembly compiler into `maos`. The operator raised the release limit to 62 MiB and the image bound to 179,721,549 B; the fallback stays.
- The `--compile-check` limits used a glibc-only type, so the workspace did not compile for macOS. The `macos-check` job never got a runner in three attempts; the error was found by running its two `cargo check` commands on Linux with a stub C compiler.

The fixes are on the branch. The second run passed every job that got a runner.

Process: run the branch in CI before the epic is closed. An unpushed branch had no feature-gated, fresh-runner or cross-platform evidence.

### Later runs, the `abandoned` gate hole and the macOS ruling (2026-12-23)

- **Runs.** Run 51249389800 (`76e12380`), three attempts, and run 51300845091 (`398f9aa5`), two attempts: every job passed except `macos-check`, which no hosted macOS runner picked up in any attempt ("The job was not acquired by Runner of type hosted even after multiple attempts"). It last ran and passed on `main` on 2026-12-20 (run 50633960870).
- **Gate hole found.** `aggregate`, `release-ready` and the v1.0 and v1.5 ship gates were green in those attempts. GitHub reports a job that never got a runner to its dependents as `abandoned`, and the four gates tested only for `failure`, `cancelled` and `skipped`. The release precondition reads `aggregate` and `release-ready`, so a commit whose macOS guard never ran could look releasable.
- **Fix, on this branch.** All four gates now treat every result except `success` as red; the one exemption is still `macos-check` skipped as not applicable. The executed gate tests cover `abandoned`, and two of them fail when the old `aggregate` rule is put back. From here on a missing macOS runner makes `aggregate` and `release-ready` red.
- **Ruling (operator, 2026-12-23).** If `macos-check` gets no runner again, PR #78 merges on the Linux cross-check. A red `aggregate` caused only by `macos-check=abandoned` is accepted for this merge; any other red job is not.
- **Linux cross-check.** On the tree of the gate fix, with rustc 1.100.0 on x86_64 Linux and stub `cc` and `ar`, the job's two commands exit 0: `cargo check --locked --workspace --all-targets --target aarch64-apple-darwin` and `cargo check --locked -p maos-bin -p maos-wasm-host --all-targets --target aarch64-apple-darwin`. Before `398f9aa5` they failed with E0425 on `libc::__rlimit_resource_t`.
- **What it does not show.** No C or assembly was compiled for macOS, nothing was linked or run there, and the job's `recall_wire` tests ran on Linux only (7 passed).
- **Outcome.** The ruling was not needed. Run 51334479728 (`bb3b83bf`) passed all 124 jobs: a hosted macOS runner took `macos-check`, and both `cargo check` commands and the `recall_wire` tests passed on it. PR #78 merged on that run as `611b6aa1` (2026-12-23). Row 35-0.a, added to `RELEASE-HOLDS.md` before that run, is removed. The release rehearsal before a tag stays mandatory.

## Open questions

- Should the 21 provider and bench failures that appear only in a combined build be fixed now? They predate the epic.
