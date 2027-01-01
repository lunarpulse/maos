---
id: 6
type: story
title: "The Host reports what it mediates per class, what is signed and by whom, lists each upgrade case with its fix, makes an unadmitted configured server loud, and refuses by default"
parent: epic-41-signed-capability-scoped-skills-and-tools
covers: [E41-REQ-07]
okrs: [OKR-4]
invariants: [INV-5, INV-6, INV-7]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml, crates/maos-bin/src/upgrade_report.rs, crates/maos-bin/src/launch_preflight.rs, crates/maos-bin/src/outbound_io.rs, crates/maos-cli/src/subcommands.rs, _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml, docs/controls/failure-modes.toml]
after: [2, 3, "38.2"]
refined: false
hitl: false
risk: medium
---

# The Host reports what it mediates per class, what is signed and by whom, lists each upgrade case with its fix, makes an unadmitted configured server loud, and refuses by default

## Description

The reading of OKR-4 and the upgrade path. Today, after an upgrade without preflight, boot is green and each configured MCP server reads "unconfigured" (`crates/maos-bin/src/mcp_live.rs:62-76`). This story makes that loud (OD-2 D, decided 2026-12-25), prints the denominator per class so that 100% of an empty set shows as empty, and prints the two signer figures (OD-1 C).

## Requirements

- **E41-REQ-07a — Inventory:** `maosctl skills audit --json` shall print, per class, the denominator, the admitted and signed (key id, algorithm, signed on this Host), the refused with codes and the not-mediated list, built from the sources of contract `inventory`: the eight servers with a non-empty URI (`Judge::mcp_endpoints`, `outbound_io.rs:374-386`; resource URI rows only, not the OAuth issuer rows it also returns), the skills used by an admitted Spirit and those admitted in the ledger, the registry clients as a classified row, and the `foreign_tools` names as OD-11 rules (recommended: a classified row outside the denominator).
- **E41-REQ-07b — Two figures:** The reading shall print the count signed by a third party and the count signed on this Host, and the distinct signer key ids.
- **E41-REQ-07c — Narrowing counts:** The reading shall print the number of Spirits whose effective set is smaller than the declared one and, per Spirit, the counts of declared and effective scopes of the four kinds.
- **E41-REQ-07d — Loud:** Each configured-but-unadmitted server shall be a needs-you item (a sixth inbox class) and boot shall print one summary line with the counts.
- **E41-REQ-07e — Upgrade report:** `maos preflight --upgrade` shall list each unsigned skill in use, each capability outside the four kinds and each configured-but-unadmitted server with its fix, write nothing under the data root, exit non-zero while one would refuse, and agree with what boot then does.
- **E41-REQ-07f — Adopt:** `maosctl skills adopt` and `maosctl tools adopt [--from-listing <file>]` shall draft a manifest (the latter with the projected schemas) for the operator to review, never sign, and never write outside the directory named.
- **E41-REQ-07g — No denominator from the ledger alone:** A configured server with no manifest shall be in the denominator.

## Acceptance from the design

- Good is worded as two runtime tests; the narrowed-Spirit count is printed beside it and is zero outside fixtures until a Spirit lists a skill. The band text is PROPOSED and the operator ratifies it at inception (PRD OQ-4).
- Boot's own decision stays authoritative over the report (E35 rule).
- The inbox's classes are a closed set that the client checks (`crates/maos-cli/src/inbox.rs:11`, `:95-118`): an older `maosctl` cannot read a snapshot with a sixth class. The plan says what it prints, and the upgrade note says to upgrade `maosctl` with the Host.

## Invariants & Boundaries

- Binding invariants: `INV-5`, `INV-6`, `INV-7`
- Must not change: `maos-kernel-core`; the E35 upgrade report's existing findings and exit rule.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E41-REQ-07a, E41-REQ-07g | A fixture Host with a ninth configured server, a configured server with no manifest, a skill listed with no manifest | Each in its class's denominator; the unsigned in `refused` with codes; the figure is not 100% | Fixture Host |
| E41-REQ-07a | An empty class | Printed as empty | Same |
| E41-REQ-07b | A set signed on this Host and one by another key | Two figures and the key ids | Same |
| E41-REQ-07d | Boot with a configured unadmitted server | The summary line and a needs-you item | Boot test |
| E41-REQ-07e | The same Host before the binary switch | Each case with its fix; nothing written; non-zero exit; boot agrees | Preflight test |
| E41-REQ-07f | `tools adopt --from-listing` of the recorded listing, signed by the operator | Verifies; not suspended by the first check | Round-trip test |
| Planted red | Build the denominator from the ledger alone | The unadmitted server vanishes and the case fails | Planted red |

Verify: Run the inventory and preflight tests (pass), apply the planted edit (the case fails), revert, and run `cargo xtask check-failure-modes` (pass).

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md#4-which-skills-and-tools-the-host-mediates-and-which-it-does-not
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md#11-upgrade-for-an-operator-who-uses-unsigned-skills-and-unadmitted-servers-today
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml (inventory, measurement)

## Notes

- Code anchors: the upgrade report builder is `crates/maos-bin/src/upgrade_report.rs:284`, its MCP loop `:459-489`; the failure-mode row `upgrade_report` is `docs/controls/failure-modes.toml:494-535`.
- 38.2 is done. `ForeignGrants` answers whether a name is free and lists nothing (`crates/maos-bin/src/foreign/config.rs:301`), so this story adds the enumeration.
- Decided by the operator, 2026-12-25, and shaping this story: OD-1 C (two figures), OD-2 D (closed, no warning release, loud), OD-3 A (no stdio users, so nothing breaks).
