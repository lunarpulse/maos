---
id: 6
type: story
title: "A rewritten package and pin cannot run an installed Spirit"
parent: epic-35-claims-that-hold
covers: [R4, R7]
after: [1]
refined: true
hitl: false
risk: medium
---

# A rewritten package and pin cannot run an installed Spirit

## Description

Installed Spirits boot only against publisher keys anchored in a root-owned pins file behind a domain port that E38 and E41 reuse, so rewriting both package and registry-root pin is refused and the publisher-pin hole closes. Story 7's preflight runs this check as a launch gate.

This story moves OKR-1 hole 4 (publisher pin) to closed, with its re-derived offline-verify leg, and moves epic R4 and R7 under INV-5 (fail closed) and INV-6 (no gaps). It adds the Host key `publisher_pins_file` to the settings shape story 1 landed, flips the `installed_publisher_pin` row of the failure-mode table from `open_hole` to `closed`, and closes hold row 22-9.f (the successor of row 17). Today boot compares the package publisher with the registry-root ledger `installed-pins.json`, which sits in the same root as the packages, and an absent pin admits.

## Requirements

Cites are measured at HEAD `97de5f06` (story 1's commit). Atomic criteria, numbered 1 to 14.

1. **The Host file names the pins file** (R4; epic C7)
   **Given** a Host file whose `[host]` table sets `publisher_pins_file`
   **When** `HostConfig::load` reads it
   **Then** the key reaches `MAOS_PUBLISHER_PINS_FILE`, a relative path resolves against the Host file's directory, an empty path is refused with `host_config_setting` and exit 78, and a set `MAOS_PUBLISHER_PINS_FILE` wins over the key
   **And** the key's absent class is `closed`, and the absent-class unit test's expected table lists it
   Cites: `crates/maos-bin/src/host_config.rs:76-129` (`HOST_SETTINGS`), `:197` (`HostSection`), `:561-566` (path closure), `:440-446` (`env_overlay`), `:757-783` (`EXPECTED`), `:786` (absent-class test).

2. **A pins file is read only when it is protected** (R4)
   **Given** `MAOS_PUBLISHER_PINS_FILE` (key or variable) naming a file
   **When** the Host boots
   **Then** the file is read once, through `operator_trust::read_installer_file` with a 262,144-byte bound, before any installed Spirit is admitted
   **And** a group- or world-writable file, a symlink, an untrusted owner or ancestor, or a file over the bound refuses the boot with `publisher_pins_unprotected` (the form of the refusal is D-35.6-02)
   Cites: `crates/maos-bin/src/operator_trust.rs:706-729`; pattern `crates/maos-bin/src/budget_policy.rs:196-220`; `contract.yaml:237-241`.

3. **A pins file is read only when it is valid** (R4)
   **Given** a protected pins file
   **When** the Host boots
   **Then** a missing or unreadable file, invalid JSON, an unknown field, `version` other than 1, a `kind` other than `spirit`, an `algorithm` other than `ed25519`, or a `public_key` that is not 32 bytes of hex refuses the boot with `publisher_pins_invalid` (entries that parse but are not usable: D-35.6-03)
   Cites: `contract.yaml:242-249` (schema, `unknown_fields: refused`); `crates/maos-registry/src/install.rs:240-245` (`InstalledLaunch.publisher: [u8; 32]`).

4. **No anchor refuses the Spirit** (R4)
   **Given** no pins file is configured, or the configured file has no `spirit` entry for an installed Spirit's name
   **When** the Host boots with that Spirit installed
   **Then** that Spirit is refused `installed_publisher_unanchored`, the refusal is journaled, and the Spirit is not loaded
   **And** under `maos serve` the Host is refused with `host_config_installed_refused` naming `installed_publisher_unanchored`, exit 78; under `maos shell` the other Spirits boot
   Cites: `crates/maos-bin/src/installed_spirits.rs:87-93` (refusal recorded, loop continues); `crates/maos-bin/src/host_config.rs:378-393` (`installed_refusal`); `crates/maos-bin/src/main.rs:5282-5289` (shell enumerates every install without a Host file).

5. **Rewriting both package and ledger is refused (hole 4 witness)** (R4)
   **Given** a pins file anchoring key A for a Spirit, and that Spirit's installed package re-signed by key B with `installed-pins.json` in the registry root rewritten to B
   **When** the Host boots
   **Then** the Spirit is refused `installed_publisher_mismatch`, the refusal is journaled, the Spirit is not loaded, and the other cast members boot under `maos shell`
   Cites: `crates/maos-bin/src/installed_spirits.rs:307-337` (`check_pin`, reads the ledger at `:319`); `crates/maos-registry/src/storage.rs:424-430` (`default_installed_publisher`); existing test `crates/maos-bin/tests/wasm_form_residuals_22_9.rs:352`; harness `crates/maos-bin/tests/support/installed_shell_20_9.rs:155-170` (`edit_pins`).

6. **The registry-root ledger is not read at boot** (R4)
   **Given** an installed Spirit whose package is signed by an anchored key
   **When** `installed-pins.json` is deleted, or rewritten to another publisher, before boot
   **Then** the Spirit boots to `Running`, and no boot journals `installed_publisher_pin_absent`
   **And** install still refuses a publisher change for a name and still records per-version digests
   Cites: `crates/maos-bin/src/installed_spirits.rs:319` (ledger read today), `:321-327` (absent pin admits today); `crates/maos-registry/src/storage.rs:553-669` (`install_package`), `:567-573` (publisher change refused); existing test `crates/maos-bin/tests/wasm_form_residuals_22_9.rs:393` (asserts the absent-pin admission this story removes).

7. **The pinned key and a rotated key boot** (R4)
   **Given** a pins file whose entry for a Spirit holds two keys
   **When** packages signed by the first key, and after rotation by the second key, are each booted
   **Then** each reaches `Running`
   **And** rotation follows the C-6 procedure: add the new key to the entry, `maos-registry-server release-pin <name>`, reinstall; a two-key fixture is committed under `crates/maos-bin/tests/fixtures/publisher-pins/`
   Cites: `crates/maos-registry/src/bin/server.rs:11,19-35` (`release-pin`); `crates/maos-registry/src/storage.rs:432-444` (`release_installed_pin`).

8. **The pin contract is a domain port** (R4; AD-22)
   **Given** `maos_domain::publisher_trust` with `PinKind`, `PublisherKey`, `PinRefusal::{Unanchored, Mismatch}` and `PublisherTrustPort { keys, check }` as `contract.yaml` writes them
   **When** a crate other than `maos-bin` depends on `maos-domain` alone
   **Then** it can call `keys(Spirit, name)` and get the anchored keys in file order, or `Unanchored` for an absent name; and `check` returns `Mismatch` for a key not in the entry and `Ok` for one in it
   **And** `maos-bin/src/publisher_trust.rs` implements the port from the file, and installed boot's refusal comes from this port's `check`, which journals nothing (story 7 calls it as a gate)
   Cites: `contract.yaml:250-262`; `crates/maos-domain/src/lib.rs:14-49` (module list, no `publisher_trust` today).

9. **Install prints the entry the operator adds** (R4; epic C8)
   **Given** a package installed with `maosctl spirit install <name>@<version>`
   **When** the install succeeds
   **Then** its output carries the pins-file entry for the package's publisher key (`kind` `spirit`, the name, `ed25519`, the key as hex), and the install writes nothing outside the registry root (output form: D-35.6-04)
   Cites: `crates/maos-cli/src/subcommands.rs:2850-2873` (prints the install summary JSON); `crates/maos-registry/src/install.rs:47` (`install`).

10. **Offline verify re-derives hole 4** (R7; C-8)
    **Given** `maos verify --offline` on any Host
    **When** the leg `claim.hole4.publisher_pin` runs
    **Then** it re-derives the witness in process through the production check over a scratch registry root holding a package re-signed by another key and a rewritten ledger, and reports `PASS` only when that package is refused `installed_publisher_mismatch`
    **And** the leg is an `id` in `verify_exercises::SPECS`, `maos verify --list` lists it, and the leg-id list pinned by `verify_25_1.rs` and the leg sentence of `docs/compliance/control-map.md` name it (leg shape: D-35.6-06; reading the Host's own pins file: D-35.6-05)
    Cites: `crates/maos-bin/src/verify_exercises.rs:38-47` (`Spec`), `:50` (`SPECS: [Spec; 13]`); `crates/maos-bin/src/verify.rs:165-178` (`leg_ids`); `crates/maos-bin/tests/verify_25_1.rs:26-44` (`LEGS`); `docs/compliance/control-map.md:34-35`.

11. **The failure-mode table says hole 4 is closed** (R7; epic C2)
    **Given** `docs/controls/failure-modes.toml` at the end of this story
    **When** `cargo xtask check-failure-modes` runs
    **Then** it passes with the `installed_publisher_pin` row `closed` (no `open_hole`), its `codes` exactly `installed_publisher_mismatch`, `installed_publisher_unanchored`, `publisher_pins_unprotected` and `publisher_pins_invalid`, its `tests` naming this story's witness tests, and its `undecidable` text describing the anchored check
    **And** hole 4 is `closed` with a `witness` `path::fn` and `verify_leg = "claim.hole4.publisher_pin"`, a `[[family]]` `publisher_pins_` exists with `publisher_pins_file` in its `ignore` list, and every production file holding one of the row's codes carries `// maos-control: installed_publisher_pin` (switch on the row: D-35.6-07)
    Cites: `docs/controls/failure-modes.toml:79-91` (row), `:128-134` (hole 4), `:164-176` (families); `xtask/src/check_failure_modes.rs:597-640` (closed-hole rules), `:643-720` (code scan).

12. **The hold ledger records the closing and what stays** (R7; epic C3)
    **Given** `RELEASE-HOLDS.md` at the end of this story
    **When** an operator reads rows 17 and 22-9.f
    **Then** 22-9.f, and row 17 that 22-9 already lifted into it, are recorded as closed by this story, and a boundary row says what stays: a writer with root or installer authority, a debug build (which trusts the invoking uid), and any launch path D-35.6-01 leaves outside (placement: D-35.6-08)
    Cites: `RELEASE-HOLDS.md:127` (row 17), `:190-191` (lifted by 22-9), `:203` (22-9.f).

13. **The new name and key are registered and recorded** (R4)
    **Given** `MAOS_PUBLISHER_PINS_FILE` and the key `publisher_pins_file`
    **When** `cargo xtask check-env-contract` runs
    **Then** it passes with the name registered, ADR-071 carries an amendment for the key (class, environment name, reader, protection, codes), and the operator page lists the key beside `budget_policy_file`
    Cites: `crates/maos-bin/src/env_contract.rs:969-973` (`MAOS_BUDGET_POLICY_FILE` entry to copy); `docs/adr/ADR-071-host-configuration-file.md:147` (story 1's amendment); `docs/maos.dev/run-maos.md:420,443,458`.

14. **Every boot test that installs a Spirit anchors it** (R4; INV-6)
    **Given** the tests that install a package and boot it
    **When** the focused suites run on the final tree
    **Then** each boots with a pins file anchoring its fixture publisher and keeps its own assertions; none passes by reading the registry-root ledger
    Cites: harness `crates/maos-bin/tests/support/installed_shell_20_9.rs:150-176` (`boot_installed`, `boot_installed_pinned`); candidate list in Notes.

## Constraints

- The pins file path key, schema and port are the contract E38 and E41 consume; change them only through the epic design (AD-22, C-6, `contract.yaml` `publisher_trust`).
- No warning release for the unanchored refusal (operator ruling E35-Q1, 2026-12-18); story 8's `maos preflight --upgrade` reports unanchored Spirits before the binary switch.
- Shared files (`main.rs`, `host_config.rs`, ADR-071, `admission.rs`, `verify_exercises.rs`, `failure-modes.toml`, `RELEASE-HOLDS.md`) take additions in this story's own functions, keys or rows; lanes 2-3, 4 and 6 land one at a time (epic Notes, story plan decision 2026-12-18).
- Kernel forecast: 0 tokei (epic C5). Method: read the files this story touches. None is under `crates/maos-kernel-core`; `check_pin` only names the kernel type `maos_kernel_core::iac::TransparencyLogAdapter` (`installed_spirits.rs:314`), unchanged. Measured at HEAD `97de5f06`: tokei 22,948 (alarm 23,000, envelope 24,000), physical pin 29,349 lines, set hash `aad75377…`. Landing task: measure with `check-kernel-baseline --json` and `kloc-check --json`; if either moves, re-pin with `scripts/repin.py` and write the HISTORY row in the same commit.
- Proof (`docs/testing/proof-contract.md`): at most one plant per criterion; one real-tree plant at close: make the anchored check admit every key, observe the AC5 witness test and `claim.hole4.publisher_pin` fail, restore with `git checkout --`, record the per-plant wall-clock.

## Boundaries

- Must not change: the registry-root ledger's install-time role (one publisher per name, per-version digests, publisher change refused at install) and `release_installed_pin`.
- Must not change: the uninstall cascade's use of `default_installed_publisher` for storage identity (`crates/maos-bin/src/main.rs:13181`); it is not boot.
- Must not change: signature, envelope and held-component verification in `verify_installed_launch` (`crates/maos-registry/src/install.rs:467-527`).
- Must not change: what existing `MAOS_*` names do; `maos run` reads no Host file and boots no installed Spirit (`main.rs:5282-5289`).
- Must not change: `RELEASE-HOLDS.md` rows other than 17, 22-9.f and the new boundary row.
- Out: AD-2 key ids (E36 derives them, E37 extends `algorithm`); `skill` and `tool` kinds (E41, E38); E44's setup writing entries.
- Touch point: story 7 calls the port's `check` as launch gate 2 (C-7); story 8's upgrade report lists unanchored Spirits (R8).
- Touch point: stories 2 and 4 also add `HOST_SETTINGS` keys and ADR-071 amendments; stories 3, 5, 7 and 9 also add `SPECS` legs.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/epic-35-claims-that-hold.md, sections Requirements (R4, R7), Constraints (C2, C3, C5, C7, C8), Notes (E35-Q1, story plan)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-6--publisher-pin-contract-area-a3-hole-4-consumed-by-e38-and-e41 (AD-22)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-2--host-configuration-shape-area-a0-lands-the-shape-each-area-adds-its-keys (`publisher_pins_file` row)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-8--claim-legs-in-maos-verify---offline-each-holes-area (`claim.hole4.publisher_pin`)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml (publisher_trust, host_configuration, failure_mode_table, verify_offline_legs)
- architecture — docs/adr/ADR-071-host-configuration-file.md, Amendment — Epic 35, story 35.1
- architecture — docs/testing/proof-contract.md, The rule; Plants
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-every-control-declares-how-it-fails-and-the-host-has-one-set-plan.md, Implementation Notes (what story 1 landed)

## Notes

- Risk medium: the change is narrow, but every installed-Spirit boot without an anchor is refused from this release on, so a wrong rule strands installed casts at upgrade.
- Reading (not open): C-8's table, `contract.yaml:303` and the entry's verify line all have this story build `claim.hole4.publisher_pin`, so the hole-4 flip and the row flip land here together; C-1 forbids a closed hole while its control is `open_hole`.
- Reading (not open): C-6 pairs "unprotected" with `publisher_pins_unprotected` and "unreadable or invalid" with `publisher_pins_invalid`; AC2 and AC3 follow that pairing.
- Assumption: the tests that install a package and boot it, and so need a pins file, are among (grep for install verbs at HEAD; which of them boot is not yet confirmed) `crates/maos-bin/tests/`: `consent_gate_21_7`, `spawned_installed_20_9`, `wasm_form_residuals_22_9` (all through `support/installed_shell_20_9.rs`), `directed_task_22_4`, `domain_spirit_22_7`, `installed_spirit_dispatch_20_1`, `one_daemon_one_door_16_1`, `otel_wiring_23_3`, `spawned_door_20_9`, `spawned_scope_17_3c`, `task_registry_22_4`, `validate_parity_22_7`, `verb_table_15_3`, `wasm_form_admission_17_3b`, `wasm_skill_authoring_20_8/signed.rs`; `crates/maos-journey-test/tests/butler_mcp_execution_23_9.rs`. A debug build trusts the invoking uid and a root-owned sticky `/tmp`, so a scratch pins file passes the reader (`operator_trust.rs:648-650`, `:731-734`).
- kloc forecast (method: read the touched files; production code, ungated, printed by `kloc-check`): `maos-domain` about +40 (new `publisher_trust.rs`); `maos-bin` about +230 to +310 (`publisher_trust.rs` reader and validation about 120 to 160, verify leg about 70 to 100, `host_config.rs` about +18, `main.rs` wiring about +10 to +20, `admission.rs` about +6, `env_contract.rs` +5, `check_pin` about 0); `maos-cli` or `maos-registry` about +5 to +15 (pin entry in the install output); `maos-kernel-core` 0. Tests add further lines in `maos-bin`.

### Open choices (D-rows; the operator rules, none is decided here)

| D-row | Question | Options | Recommendation | Evidence |
|---|---|---|---|---|
| D-35.6-01 | Does the anchored check cover only installed boot, or every launch of a signed registry package? | **A** installed boot only; the hold row names the other paths as a boundary. **B** every site that binds a registry publisher, through `GatedManifest::bind_registry_publisher`. **C** A now, B as a later ticket in this epic. | A | C-6 and R4 speak of boot ("Shown by boot refusing"); C-7 puts `maosctl load` outside "launch". Signed packages also launch without any pin today through `bind_registry_package_at` (`admission.rs:708-725`; `main.rs:1448,7162,7881,12333`), `bind_registry_launch` (`spirit_session.rs:1069-1087`; `main.rs:7876`) and `acquire_source_launch` (`main.rs:11923`, `:12146,12358,12389`), plus `main.rs:12281`. B refuses door loads of any signed package without an anchor, a wider behaviour change than E35-Q1 reviewed. |
| D-35.6-02 | How does a bad pins file refuse the boot? | **A** under `serve`, `HostConfig::check_publisher_pins()` after the overlay, `host_config_setting`, exit 78, the `publisher_pins_*` code first in the text; outside `serve`, the boot error carries the same code. **B** new `HostConfigKind` variants whose code is `publisher_pins_*`. **C** its own refusal path printing `publisher_pins_*`, exit 78, outside `HostConfigKind`. | A | Story 1's precedent: `check_budget_policy` maps the reader's errors to `host_config_setting` (`host_config.rs:341-347`, called at `main.rs:15347`); outside `serve` the budget policy fails the boot through `?` (`main.rs:2600`). `HostConfigKind` codes are all `host_config_*` (`host_config.rs:153-162`); B mixes two code families in one enum. |
| D-35.6-03 | What does the reader do with entries that parse but are not usable: the same `(kind, name)` twice, an entry with no keys, the same key twice in one entry? | **A** refuse the file `publisher_pins_invalid`. **B** merge duplicate entries, drop repeated keys, treat an empty entry as unanchored. | A | The contract refuses unknown fields and fixes the shape (`contract.yaml:242-249`); fail closed (INV-5, epic C2). An empty entry under B would make a Spirit look anchored in the file and refused at boot. |
| D-35.6-04 | In what form does `maosctl spirit install` give the pins-file entry? | **A** an additive `publisher_pin` object in the install summary JSON (`kind`, `name`, `keys: [{algorithm, public_key}]`), ready to paste. **B** a second line on stderr. **C** a separate verb that prints the entry for an installed name. | A | The install prints one JSON summary on stdout (`subcommands.rs:2862-2866`); additive fields keep it one document. C-6 says install "prints the pin entry" and writes nothing outside the registry root. |
| D-35.6-05 | Does `claim.hole4.publisher_pin` also judge the Host's own pins file? | **A** scratch only, as C-8 writes it. **B** also read the effective `MAOS_PUBLISHER_PINS_FILE` through the production reader and `FAIL` when it is configured but unprotected or invalid. **C** A, plus evidence text saying whether this Host names a pins file and how many entries it holds. | C | C-8 re-derives the witness on a scratch root; producers receive the effective settings read-only (`verify_exercises.rs:44-46`, `effective_settings.rs:13-17`). Absent means closed, so there is no weaker switch state to report as hole 3 must; boot already refuses a bad file. |
| D-35.6-06 | How does a claim leg fit `Spec`, if this is the first claim leg to land? | **A** reuse `Spec` unchanged: `invariant` holds the hole (`"hole 4"`), a failure is a `Violation { invariant, rule }` with static text. **B** add a field naming the leg kind (edits all 13 rows; contention with stories 3, 5, 7, 9). **C** a second array beside `SPECS`. | A | `Spec` fields at `verify_exercises.rs:38-47`; `Violation` is two `&'static str` (`crates/maos-domain/src/invariants/mod.rs:25-28`); `check-failure-modes` reads leg ids from `SPECS` only (`xtask/src/check_failure_modes.rs:395`, used at `:551-640`), so C fails the hole linkage. Lanes 2-3, 4 and 6 run in parallel, so any of stories 3, 5 or 6 may land the first claim leg. |
| D-35.6-07 | Does the `installed_publisher_pin` row carry a `switch` for `publisher_pins_file`? | **A** yes: `switch = { key = "publisher_pins_file", absent = "closed" }`, so the absent-class test binds the key to `closed`. **B** no switch; the key only names where the anchors live. | A | C-1 allows an optional `switch` (`key`, `absent`, `ruling`); the absent-class test requires every switch key to be `closed` or `budget_refusal` (`host_config.rs:795-822`). The key's absence decides the control's outcome (every installed Spirit refused). |
| D-35.6-08 | Where does the ledger record the closing and the boundary that stays? | **A** a new section "Claim boundaries — Epic 35 release" with a "Lifted by 35.6" note for 22-9.f (and row 17 through it) and a new row for what stays; whichever E35 story lands first creates the section. **B** rewrite 22-9.f in place as the remaining boundary. | A | Precedent: 22-9 lifted v1.0.0 rows into its own section with a note (`RELEASE-HOLDS.md:182-194`) and kept the old rows as GA notes. Story 5 also opens a hold row (hole 3, epic R7), so one E35 section serves both. |

No kernel D-row: the forecast is 0 and HEAD sits at 22,948 tokei, below the 23,000 alarm.

### Cites that drifted (design read at `35a799a9`; re-measured at HEAD `97de5f06`; the arch doc is not edited by this story)

| Cite in the design | Now |
|---|---|
| `installed_spirits.rs:305-336`, call `:318` | `check_pin` `:307-337` (marker `:310`); call site `:87`; ledger read `:319` |
| `admission.rs:436` (`installed_publisher_mismatch`) | code arm `:437` (marker `:436`); variant `:389` |
| `storage.rs:9-50,415-430` (pin location) | layout doc `:9-21`; `InstalledPin` `:29-35`; `load_pins_at` `:415-422`; `default_installed_publisher` `:424-430` |
| `storage.rs:553-662` (install refuses a publisher change) | `install_package` `:553-669`; refusal `:567-573` |
| `operator_trust.rs:700-738` (`read_installer_file`) | `:706-729` (fn `:714`) |
| `main.rs:5347` (installed boot) | `InstalledSpirits::boot` call `:5381`; install enumeration `:5282-5289` |
| `install.rs:467-526` (`verify_installed_launch`) | `:467-527` |
| `verify_exercises.rs:35-44`, producer `fn(&Path)` | `Spec` `:38-47`, producer `fn(&Path, &EffectiveSettings)` (story 1); `SPECS` `:50` |
| `host_config.rs:53-68` (`HOST_SETTINGS`, scalar pairs) | `:76-129`, rows `(key, env, Absent)` (story 1) |
| C-6 and `contract.yaml` `writer`: "`maos registry install` prints the pin entry" | no such verb; install is `maosctl spirit install` (`crates/maos-cli/src/subcommands.rs:2850-2873` calling `maos_registry::install::install`, `crates/maos-registry/src/install.rs:47`) |
| C-6 rotation: "`release_installed_pin` (existing)" | library `storage.rs:432-444`; the operator verb is `maos-registry-server release-pin <name>` (`crates/maos-registry/src/bin/server.rs:11,19-35`) |
| `RELEASE-HOLDS.md:127,203` | unchanged |

### Source observations

- Source conflict (wording, no behaviour at stake): C-1 lists `publisher_pins_` among the families, but story 1 seeded only `outbound_`, `budget_` and `installed_publisher_` (`failure-modes.toml:164-176`); this story adds `publisher_pins_` (AC11).
- Source conflict (wording): epic R4 and the entry say "closes rows 17 and 22-9.f"; row 17 (`RELEASE-HOLDS.md:127`) was already lifted by 22-9 into 22-9.f (`:190-191`), so 22-9.f is the live row (AC12).
- Source conflict (code against design): C-6 says install "prints the pin entry"; today the install summary carries no publisher key (`subcommands.rs:2862-2866`). AC9 adds it.
