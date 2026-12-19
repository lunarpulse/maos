---
id: 1
type: story
title: "Every control declares how it fails, and the Host has one settings shape"
parent: epic-35-claims-that-hold
covers: [R6]
after: []
refined: true
hitl: false
risk: medium
---

# Every control declares how it fails, and the Host has one settings shape

## Description

A machine-checked failure-mode table, seeded truthfully with today's controls and all seven holes open, and a host-file shape in which every setting declares what its absence means, with SSO and the budget policy file as keys. Every later E35 story, and E36 and E43, add rows and keys to these, and later hole legs read the Host-settings view of offline verify that this story adds.

This is the story E36 and E43 wait on (epic Notes, operator decision 2026-12-18). It moves epic R6 and invariant INV-5 (AD-11: every control declares its failure mode), changes no control's behaviour, and closes no hole: it records where each control stands today so the stories that close holes have rows to flip.

## Requirements

1. **The table holds today's controls truthfully** (R6)
   **Given** the tree at the end of this story
   **When** an operator reads `docs/controls/failure-modes.toml` (schema `maos.failure-modes.v1`)
   **Then** it has a row for each control seeded by the design: outbound policy where applied (`closed`), the budget spend guard (`open_hole` naming hole 3), loopback door authentication (`closed`), the installed publisher pin (`open_hole` naming hole 4) and the A2A pin store fence (`closed`)
   **And** each row names at least one existing test, its refusal codes and its owner, and the seven holes are listed with status `open`
   **And** the file follows the design's control, hole and code-family shapes exactly (field names, id pattern, allowed failure modes, required rulings), the code families of the seeded codes are listed, and a file with an unknown key or that cannot be read fails the check

2. **The check passes on the real tree** (R6)
   **Given** the tree at the end of this story
   **When** `cargo xtask check-failure-modes` runs
   **Then** it passes, and the `xtask-gates` job of the discipline workflow runs it and fails when it fails

3. **The check fails each kind of drift** (R6)
   **Given** the tree with one planted change at a time
   **When** `cargo xtask check-failure-modes` runs
   **Then** it fails, naming the cause, for each of: an enforcement-site marker naming no row; a row with no marker; a row whose named test function does not exist; a new string literal matching a code family (for example `"budget_planted"`) listed in no row; `unwitnessed_continue` on a control other than `witness`, or on `witness` with no ruling; a switch whose absent value opens the control with no ruling; an `open_hole` row naming a closed or missing hole; a hole whose controls name a row that does not exist; a closed hole with no witness, a witness function that does not exist, or an offline-verify leg that offline verify does not define or that is another hole's leg; a second enforcement site of a listed code in a file without that row's marker
   **And** the planted literal case is also run once on the real tree at story close, as the proof contract requires

4. **Every Host setting declares what its absence means** (R6; epic C7)
   **Given** the Host's setting list
   **When** its unit test runs
   **Then** every setting carries one absent class (`closed`, `default(<value>)` or `warn`) and the test passes
   **And** the classes match the design's table: `door_bind`, `budget_policy_file`, `sso_issuers`, `sso_audience`, `sso_jwks_file` and `sso_discovery_issuer` are `closed`; home, region, crypto provider, inference mode, audit rotation, `sso_algs` and the two JWKS timing keys are `default` with their documented values
   **And** the test fails when a setting has no class, when any setting other than `budget_refusal` is `warn`, or when a setting named by a failure-mode row's switch is neither `closed` nor `budget_refusal`

5. **List settings reach their environment name whole** (R6)
   **Given** a Host file whose list setting holds comma-free elements
   **When** `maos serve` starts
   **Then** the setting's environment name receives the elements joined by commas, in order
   **And** a list element containing a comma refuses boot with a typed `host_config_*` code and exit 78 before any store opens

6. **SSO is configured from the Host file** (R6)
   **Given** Host files for SSO disabled, static JWKS, discovery and an invalid combination (both JWKS file and discovery issuer, or issuers without audience)
   **When** each boots
   **Then** the effective operator-assertion verifier matches the one the same settings give through their `MAOS_SSO_*` environment names, and each invalid combination refuses boot with its existing code
   **And** each SSO key, set alone and with its `MAOS_SSO_*` variable also set, reaches the verifier with the variable's value winning; absent `sso_algs` gives RS256 and ES256, and absent timing keys keep today's discovery defaults
   **And** every combination other than none set, static (JWKS file, issuers, audience) or discovery (discovery issuer, issuers, audience) refuses boot; an issuer containing a comma is refused; a JWKS file over 64 KiB or not JSON is refused

7. **The budget policy file is a Host key without losing its protection** (R6)
   **Given** a Host file with `budget_policy_file` naming a policy
   **When** `maos serve` starts
   **Then** budgets behave exactly as with `MAOS_BUDGET_POLICY_FILE` set to that path, a set environment variable wins, and a set-but-empty path refuses boot
   **And** the policy file named by the key gets every protection it gets through the environment name today: trusted owner and ancestors, no symlink, not group- or world-writable, bounded read; each violation is refused

8. **Offline verify can read the effective settings** (R6; epic R7)
   **Given** a Host file and an environment override of one of its keys
   **When** `maos verify --offline` runs
   **Then** the settings its legs receive equal the ones boot resolves (the override included), legs can read them but not change them, and every existing leg's verdict is unchanged

9. **New names and keys are registered and recorded** (R6)
   **Given** the new environment names and keys
   **When** `cargo xtask check-env-contract` runs
   **Then** it passes with each new name registered, and ADR-071 carries an amendment for each key this story adds

## Constraints

- The table's path, schema and row fields are the contract E36, E43 and every later control story write to; change them only through the epic design (AD-16).
- Kernel forecast 0 tokei; record the measured delta (epic C5).

## Boundaries

- Must not change: any control's behaviour; the table records it.
- Must not change: what each existing `MAOS_*` environment name does, and `maos run` keeps reading no Host file.
- Must not change: the door's loopback-only default when `door_bind` is absent.
- Must not change: `RELEASE-HOLDS.md` rows; this story opens and closes no claim.
- Touch point: `budget_refusal`, `outbound_private`, `publisher_pins_file` and `[host.remote_door]` are added by stories 4, 2, 6 and 9, each with its ADR-071 amendment.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/epic-35-claims-that-hold.md, sections Requirements (R6, R7), Constraints (C2, C5, C7), Notes
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-1--failure-mode-table-and-its-minimum-check-area-a0-lands-first (AD-16)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-2--host-configuration-shape-area-a0-lands-the-shape-each-area-adds-its-keys (AD-17)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-8--claim-legs-in-maos-verify---offline-each-holes-area (settings view)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml (failure_mode_table, host_configuration)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-11, AD-15)
- architecture — docs/adr/ADR-071-host-configuration-file.md
- architecture — docs/testing/proof-contract.md

## Notes

- Risk medium: nothing here changes runtime behaviour, but a wrong table shape or path forces E36, E43 and every later control story to rework their rows.
- Decision (operator 2026-12-18, epic Notes): E36 and E43 wait only on this story; it lands first and alone.
- Decision (operator 2026-12-19): criteria approved after the independent ticket check's four fixes (table shape, full SSO matrix, absent classes and list joining, policy-file protections and read-only settings view).
