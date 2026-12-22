---
title: 'pch/35.6 A rewritten package and pin cannot run an installed Spirit'
type: feature
ticket: 6
created: '2026-12-21'
status: built
baseline_revision: 'ee6715691216d1bcd0251d8f6d60373efeb2c24f'
route: full
route_source: pinned
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml
  - docs/adr/ADR-071-host-configuration-file.md
  - docs/testing/proof-contract.md
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** R4, R7 (epic 35); INV-5 (fail closed); INV-6 (no gaps); INV-9 (kernel does not grow); OKR-1 hole 4 (publisher pin: closed here); AD-22; C-6, C-8. Story: [story-a-rewritten-package-and-pin-cannot-run-an-installed-spirit.md](story-a-rewritten-package-and-pin-cannot-run-an-installed-spirit.md). Operator rulings: D-35.6-01=A, 02=A, 03=A, 04=A, 05=C, 06=A, 07=A, 08=A; no warning release (E35-Q1).

**Problem:** Installed boot compares the package publisher with `installed-pins.json`, which sits in the registry root beside the packages, and an absent pin admits. A writer to that root who re-signs a package and rewrites the ledger runs it.

**Approach:** An operator-owned pins file (Host key `publisher_pins_file`, `MAOS_PUBLISHER_PINS_FILE`) anchors the publisher keys per Spirit name behind a `maos-domain` port. Installed boot calls only that anchored check; the ledger keeps its install-time role. `claim.hole4.publisher_pin` re-derives the witness offline, and the failure-mode row and hole 4 flip to closed.

## Boundaries & Constraints

**Always:** INV-5: no anchor, an unprotected or invalid pins file, or a key outside the entry refuses; the port's `check` journals nothing and boot writes the row. Codes are exactly `installed_publisher_unanchored`, `installed_publisher_mismatch`, `publisher_pins_unprotected`, `publisher_pins_invalid`. The pins file is read once per boot through `operator_trust::read_installer_file` (262,144 bytes) before any installed Spirit. Absent class of `publisher_pins_file` is `closed`. D-35.6-03 A: duplicate `(kind, name)`, an empty entry and a repeated key refuse the file. Shared files (`main.rs`, `host_config.rs`, ADR-071, `verify_exercises.rs`, `failure-modes.toml`, `RELEASE-HOLDS.md`) take additions only. At most one plant per acceptance criterion.

**Never:** Change the ledger's install-time role or `release_installed_pin`; the uninstall cascade's `default_installed_publisher` use; `verify_installed_launch`. Anchor launch paths other than installed boot (D-35.6-01 A: `bind_registry_package_at`, `bind_registry_launch`, `acquire_source_launch`; recorded as boundary 35-6.a). Add `skill` or `tool` kinds (E41, E38), AD-2 key ids (E36, E37) or E44's setup. Make `maos run` boot an installed Spirit. Touch `crates/maos-kernel-core`. Edit another story, the epic or arch docs, or `tickets.toml`. Launch preflight (story 7) and the upgrade report (story 8) are theirs.

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| R4-1 | Host key | `[host] publisher_pins_file` relative; variable also set; empty path | reaches `MAOS_PUBLISHER_PINS_FILE` resolved against the Host file; the variable wins | empty: `host_config_setting`, 78 |
| R4-2 | Unprotected file | group- or world-writable, symlink, untrusted owner, over the bound | boot refused | `publisher_pins_unprotected`; `serve`: `host_config_setting`, 78 |
| R4-3 | Invalid file | missing, bad JSON, unknown field, `version` not 1, `kind` not `spirit`, `algorithm` not `ed25519`, bad key, duplicate entry or key, empty entry | boot refused | `publisher_pins_invalid` |
| R4-4 | No anchor | no pins file, or no entry for the name | that Spirit refused and journaled; others boot under `shell` | `installed_publisher_unanchored`; `serve`: `host_config_installed_refused`, 78 |
| R4-5 | Hole 4 witness | entry anchors key A; package signed by B; ledger rewritten to B | Spirit refused, journaled, not loaded; others boot | `installed_publisher_mismatch` |
| R4-6 | Ledger unread | ledger entry deleted or rewritten | anchored Spirit reaches `Running`; no `installed_publisher_pin_absent` | none |
| R4-7 | Rotation | one entry, two keys, packages signed by each | each reaches `Running` | none |
| R4-8 | Domain port | `keys`, `check` through `maos-domain` alone | keys in file order; `Mismatch` for a key outside, `Ok` inside; `Unanchored` for an absent name | none |
| R4-9 | Install output | `maosctl spirit install` succeeds | summary JSON carries `publisher_pin` (`kind`, `name`, `keys`); nothing written outside the registry root | none |
| R7-1 | Offline leg | `maos verify --offline` | `claim.hole4.publisher_pin` `PASS` only when the re-signed package is refused `installed_publisher_mismatch` and the anchored package is admitted | `FAIL` otherwise |
| R7-2 | Table and ledger | `check-failure-modes`, `RELEASE-HOLDS.md` | row `closed` with its four codes, hole 4 `closed` with witness and leg, family `publisher_pins_`; 22-9.f and row 17 recorded closed, row 35-6.a states what stays | check fails on a missing marker or code |
| R4-10 | Installed-boot tests | every suite that installs and boots a Spirit | boots with a pins file anchoring its fixture publisher | none |

</frozen-after-approval>

## Code Map

- `crates/maos-domain/src/publisher_trust.rs` (new) -- `PinKind`, `PublisherKey`, `PinRefusal`, `PublisherTrustPort { keys, check }` (`check` has a default body over `keys`).
- `crates/maos-bin/src/publisher_trust.rs` (new) -- `PublisherPins` reads and validates the file (`from_env`, `from_var`, `read`, `parse`), implements the port; `PinsFileError { code }`; `ed25519_key`. Carries the `installed_publisher_pin` marker.
- `crates/maos-bin/src/installed_spirits.rs` -- `anchored_pin` (the one rule, journals nothing) and journaled `check_pin`; `boot` takes `&dyn PublisherTrustPort`; the ledger read and `installed_publisher_pin_absent` are gone.
- `crates/maos-bin/src/admission.rs` -- `AdmissionRefusal::InstalledPublisherUnanchored`.
- `crates/maos-bin/src/main.rs` -- `PublisherPins::from_env()` once per boot, after the budget gate and before any store; passed to `InstalledSpirits::boot`.
- `crates/maos-bin/src/host_config.rs`, `env_contract.rs` -- `publisher_pins_file` (`Closed`), `MAOS_PUBLISHER_PINS_FILE`.
- `crates/maos-bin/src/verify_exercises.rs`, `verify.rs` -- leg `claim.hole4.publisher_pin` (`SPECS: [Spec; 14]`, `Spec` unchanged, D-35.6-06 A); a scratch registry root with two signed packages, `verify_installed_launch`, then `anchored_pin`.
- `crates/maos-registry/src/install.rs` -- additive `publisher_pin` in the install summary.
- `docs/controls/failure-modes.toml`, `RELEASE-HOLDS.md`, ADR-071 amendment, `docs/maos.dev/run-maos.md`, `docs/compliance/control-map.md`, kit host example and guide, `discipline.yml` install-and-boot step.
- Tests: `tests/harness/registry_20_1.rs` (pins helpers), `crates/maos-bin/tests/support/installed_shell_20_9.rs` (`Options`, `Anchor`), `wasm_form_residuals_22_9.rs`, `host_config_22_1.rs`, `publisher_pins_35_6.rs` (new), `verify_25_1.rs`, `maos-cli/tests/spirit_install_20_1.rs`, the suites that install and boot, `tests/fixtures/publisher-pins/two-key-rotation.json`.

## Tasks & Acceptance

**Execution:**
- [x] `maos-domain` port, `maos-bin/src/publisher_trust.rs` -- port and reader -- AC2, AC3, AC8
- [x] `installed_spirits.rs`, `admission.rs`, `main.rs` -- anchored check, one read per boot -- AC4-6
- [x] `host_config.rs`, `env_contract.rs`, ADR-071, run guide -- Host key, name, docs -- AC1, AC13
- [x] `maos-registry/src/install.rs` -- pins entry in the install summary -- AC9
- [x] `verify_exercises.rs`, `verify.rs`, `control-map.md` -- hole-4 leg -- AC10
- [x] `failure-modes.toml`, `RELEASE-HOLDS.md` -- row and hole closed, family, boundary row -- AC11, AC12
- [x] tests and harnesses -- one witness per AC, every installed-boot suite anchored -- AC1-10, AC14
- [x] measure kernel delta -- forecast 0

**Acceptance Criteria:**
- AC1-AC14 of the story hold as written; each has a test or check named in Implementation Notes.
- WHEN the real tree is checked, `check-failure-modes` shall exit 0, and the plant "make the anchored check admit every key" shall fail the AC5 witness test and `claim.hole4.publisher_pin` (the plant is the orchestrator's).
- Kernel tokei delta shall be 0 (22,948).

## Implementation Notes

- **Kernel delta: 0.** Nothing under `crates/maos-kernel-core` changed; `kloc-check --json` reports `maos-kernel-core` 22,948 (baseline 22,948), no `over_budget`; `check-kernel-baseline` passed (29,349 lines, 89 files, pinned 29,349). `maos-domain` 14,482 after.
- **D-35.6-02, placement.** The file is resolved once in `main` (`PublisherPins::from_env()`), right after the budget gate and before any store, as story 35.4's review settled for the budget gate; no `HostConfig::check_publisher_pins()` was added. Observable result as the D-row writes it: `serve` exits 78 with `host_config_setting: publisher_pins_*: ...`; `shell` returns the same code as the boot error. A bad file also refuses `maos run` (it reads the same name; it boots no installed Spirit).
- **The rule is `installed_spirits::anchored_pin`**, shared by boot (`check_pin` journals a vetter-key row naming the refusal) and the hole-4 leg. `PublisherTrustPort::check` has a default body over `keys`; `PublisherPins` implements `keys` only.
- **Leg (D-35.6-05 C, 06 A).** `hole4` signs two witness packages (seeds `0x41`, `0x42`) with the production `build_signed_package`, lays each out as `maosctl spirit install` does under a scratch registry root with a ledger naming that signer, runs `verify_installed_launch`, then `anchored_pin` over scratch pins anchoring the first key. Evidence also says whether this Host names a pins file and how many entries it holds, or that its file is refused (code only); the Host file is never judged. Without the `network` feature no package can be signed and laid out, so the leg applies the same pure rule (`publisher_trust::check_publisher`, which `anchored_pin` wraps) to two scratch keys; `hole4_judge` is shared by both shapes and takes the rule as a parameter.
- **Install output (D-35.6-04 A).** `publisher_pin` is an additive object in the summary JSON of `maosctl spirit install` (the design's `maos registry install` does not exist).
- **Rotation fixture** `crates/maos-bin/tests/fixtures/publisher-pins/two-key-rotation.json` holds the entry for `lifecycle-probe` with the fixture key and a second key (seed `0x54`). The test copies it to a 0600 temp file because git does not keep modes.
- **Harness.** `tests/harness/registry_20_1.rs` gains `FIXTURE_PUBLISHER_HEX` (seed `0x53`), `SECOND_PUBLISHER_HEX` (seed `0x54`; both public keys derived once with `openssl pkey`), `write_pins`, `anchor_fixture`. `installed_shell_20_9.rs` boots every shell with a pins file; `boot_installed_with(.., &Options { ledger_edits, anchors, signing_seed, pins_file })` replaces `boot_installed_pinned` and `edit_pins`.
- **Outside the story's named files, for the same reason (an installed boot that would now be refused):** `kit/spirit-author/{host.toml.example,AGENTS.md,skills/.../SKILL.md}` and `.github/workflows/discipline.yml` (`epic-20-exit` shell step: root-owned `/etc/maos/publisher-pins.json` from the install's `publisher_pin`). The workflow edit was not run here.
- **Tests by AC** (all ran and passed unless noted):
  - AC1: `host_config_22_1::e35_settings::publisher_pins_file_reaches_its_name_resolved_the_variable_wins_and_empty_is_refused`; unit `host_config::tests::every_key_has_the_absent_class_the_table_gives_it` (EXPECTED lists the key, `closed`); `only_budget_refusal_may_warn_and_a_switch_key_is_closed_or_budget_refusal` reads the new switch.
  - AC2, AC3: unit `publisher_trust::tests::the_reader_refuses_an_unprotected_or_missing_file_and_reads_a_protected_one` and `every_malformed_file_is_invalid`; binary `host_config_22_1::e35_settings::a_bad_pins_file_refuses_serve_and_shell_before_any_store` (group-writable, symlink, garbage, unknown field, absent; `serve` 78, `shell` fails, no store).
  - AC4: `wasm_form_residuals_22_9::an_installed_spirit_with_no_anchor_is_refused_and_the_others_boot`; `publisher_pins_35_6::serve_refuses_a_host_whose_installed_spirit_is_unanchored` (no file, and a file anchoring another name).
  - AC5 (hole 4 witness): `wasm_form_residuals_22_9::a_package_and_ledger_rewritten_to_another_publisher_are_refused_at_boot`.
  - AC6: `wasm_form_residuals_22_9::the_registry_root_ledger_is_not_read_at_boot`; install-time role unchanged: `yank_auth_20_1b::installed_publisher_and_version_pins_survive_uninstall_d2` and `spirit_install_20_1::installed_version_is_immutable_ac14` (no change to `storage.rs`).
  - AC7: `wasm_form_residuals_22_9::both_keys_of_a_rotation_entry_boot` (first key, then second key, through the committed fixture).
  - AC8: `maos_domain::publisher_trust::tests::keys_keep_file_order_and_check_separates_the_three_verdicts` (domain only); `publisher_trust::tests::a_two_key_entry_keeps_file_order_and_anchors_only_its_name`; boot uses the port in the AC5 test.
  - AC9: `maos-cli::spirit_install_20_1::install_prints_the_pins_entry_for_the_publisher_key_and_writes_nothing_else`.
  - AC10: unit `verify_exercises::tests::the_hole_4_leg_judges_a_resigned_package_over_the_production_rule`; `verify_25_1` (`LEGS` pins the id; `offline_artifact` asserts `PASS`); `control-map.md` sentence.
  - AC11, AC13: `check-failure-modes` and `check-env-contract` exit 0.
  - AC12: ledger rows written (a note and row `35-6.a`; rows 17 and 22-9.f untouched).
  - AC14: `wasm_form_residuals_22_9` (8), `consent_gate_21_7` (1), `spawned_installed_20_9` (2), `installed_spirit_dispatch_20_1` (1), `directed_task_22_4` (11), `otel_wiring_23_3` (14), `publisher_pins_35_6` (1), `verify_25_1` (9), `host_config_22_1` (24) all pass.
- **Not proven here.** `domain_spirit_22_7` is `#[ignore]` (needs the built component and a delegated cgroup); its host start was changed to `MAOS_PUBLISHER_PINS_FILE` and compiles, and it is unrun. `wasm_skill_authoring_20_8::signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper` fails at the same step as before this change (`declared CPU or PID cap requires a writable delegated cgroup`); with the pins file the Spirit passed the anchored check and failed at its session. The other candidates in the story's Notes (`one_daemon_one_door_16_1`, `spawned_door_20_9`, `spawned_scope_17_3c`, `task_registry_22_4`, `validate_parity_22_7`, `verb_table_15_3`, `wasm_form_admission_17_3b`, `butler_mcp_execution_23_9`) install no package and boot no installed Spirit, so they were left unchanged. The real-tree plant at close is the orchestrator's. `erasure_live_20_11.rs` does not compile (pre-existing E0382).
- **Story contradictions.** The design's "`maos registry install`" is `maosctl spirit install`; "`release_installed_pin`" is the operator verb `maos-registry-server release-pin <name>` (used in the run guide). The story's cite `crates/maos-bin/tests/fixtures/publisher-pins/` is a directory holding one file.
- **Review pass 1 patches** (see the triage log): the leg runs in every build shape; the kit and discipline docs install the pins file root-owned. Non-network shape: `cargo check -p maos-bin --lib` and `--bin maos --no-default-features` compile; `cargo check -p maos-bin --tests --no-default-features` fails in many unrelated test files (missing `maos_a2a_tcp`, `delegation`, `worker_cli`, ...), none of them touched here; `cargo test -p maos-bin --lib --no-default-features hole_4` passes.
- **Plant record (2026-12-22; `history://Main`, 35.6):** Main planted `publisher_pins_planted` in `publisher_trust.rs`; `check-failure-modes` failed `code-unlisted`, and the backup was restored (39.23 s). This did not run the specified always-admit anchored-pin plant.

## Plan Change Log

- **Evidence amendment (2026-12-22):** `Pch356Rev` reported the two findings triaged below.

## Review Triage Log

Pass 1 (quick lens, reviewer terra, independent): 2 findings, medium 2; 2 patched, none rejected.

| # | Finding | Verdict | Route | Evidence |
|---|---------|---------|-------|----------|
| 1 | AC10: without the `network` feature the hole-4 leg was `Unavailable`, so a closed hole was not re-derived there | medium | patch | The pure rule moved to `publisher_trust::check_publisher` (ungated; `anchored_pin` wraps it); `hole4_judge` is shared, the non-network leg uses two scratch keys; new unit test `the_hole_4_leg_fails_when_the_rule_admits_every_key` fails a permissive rule. |
| 2 | The kit flow wrote the pins file as the invoking user; a release binary refuses it `publisher_pins_unprotected` | medium | patch | `AGENTS.md`, `SKILL.md` and `host.toml.example` install it root-owned at `/etc/maos/publisher-pins.json` with one sentence of why. |

## Design Notes

- Only the verified package's publisher is compared, never a value read from the registry root: `check_pin` has no registry argument, so the ledger cannot reach the decision.
- Story 7 calls `PublisherTrustPort::check` (or `anchored_pin`) as launch gate 2; E38 and E41 depend on `maos_domain::publisher_trust` alone.

## Verification

**Commands:**
- `env -u CI -u GITHUB_ACTIONS cargo test -p maos-bin --lib publisher_trust` and `--lib host_config` and `--lib hole_4`, `-p maos-domain --lib publisher_trust` -- expected: 3, 3, 1 and 1 passed
- `... --test host_config_22_1 --test verify_25_1 --test publisher_pins_35_6 --test wasm_form_residuals_22_9`, `-p maos-cli --test spirit_install_20_1` -- expected: 24, 9, 1, 8 and 10 passed
- `cargo run -p xtask -- check-failure-modes`, `check-env-contract`, `check-ticket-tree`, `check-kernel-baseline` -- expected: exit 0
