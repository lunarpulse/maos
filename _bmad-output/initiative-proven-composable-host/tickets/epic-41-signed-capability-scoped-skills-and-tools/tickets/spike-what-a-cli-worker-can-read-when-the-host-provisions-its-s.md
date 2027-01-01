---
id: 7
type: spike
title: "Spike: what a CLI Worker can read when the Host provisions its skills into a per-run home (PRD OQ-11)"
parent: epic-41-signed-capability-scoped-skills-and-tools
covers: [E41-REQ-08]
okrs: [OKR-4]
invariants: [INV-2, INV-3]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md, crates/maos-bin/src/worker_spawn.rs, crates/maos-bin/src/worker_cli.rs, crates/maos-kernel-core/src/lifecycle/cli_wrapper/runtime.rs]
after: [2]
refined: false
hitl: true
risk: medium
---

# Spike: what a CLI Worker can read when the Host provisions its skills into a per-run home (PRD OQ-11)

## Description

Deferrable and off the release path. The operator decided OD-4 A on 2026-12-25: no per-skill narrowing inside Workers is claimed, Good is claimed and Excellent stays unclaimed and unworded. This spike produces the evidence that could later reopen Excellent. It changes no product behaviour.

## Requirements

- **E41-REQ-08a — Control and provisioned runs:** With the fixture Worker CLI and then each supported CLI (`crates/maos-bin/src/worker_cli.rs:943`), a planted ambient skill, plugin and MCP server shall be visible in a control run and shall be recorded, for a process Worker and for a container (T3) Worker separately, as read or not read in a run whose home is a per-run directory the Host owns and provisions from the store with `maos_skill::verified::load`.
- **E41-REQ-08b — Settings:** For each ambient source still read, the note shall name the setting, flag or sandbox that removes it and the command that showed it.
- **E41-REQ-08c — Change and execution:** The note shall record whether the provisioned skill can change under the CLI and whether a `!` line or an `allowed-tools` field in a provisioned body is acted on; it specifies, and builds only if provisioning is sufficient, the refusal of a skill whose entry frontmatter carries `allowed-tools`, `hooks` or `shell`.
- **E41-REQ-08d — One sentence:** The note shall end in one sentence: provisioning is or is not sufficient for the supported CLIs.

## Acceptance from the design

- The fixture leg is a repeatable test; a live run with a real CLI is paid, local and opt-in (`MAOS_LIVE_AGENT`, `worker_spawn.rs:1462-1467`) and needs the operator. A scratch home is used; the operator's own is never edited. A process Worker's `HOME` is the Host's own today (`worker_spawn.rs:1485`); a T3 payload gets only the environment and mounts the launch names (`crates/maos-kernel-core/src/lifecycle/cli_wrapper/runtime.rs:695-715`).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E41-REQ-08a | Fixture Worker, ambient skill planted | Visible in the control run, invisible in the provisioned run | Test under `crates/maos-bin/tests` |
| E41-REQ-08b to E41-REQ-08d | Each supported CLI | A dated note with commands and the closing sentence | Review of the note |

Verify: Run the fixture test (control visible, provisioned invisible) and read the note: a claim not shown stays unclaimed.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md#9-seam-s6-skills-inside-cli-workers-prd-oq-11
- external — https://code.claude.com/docs/en/skills (read 2026-12-25)
- external — https://agentskills.io/specification (read 2026-12-25)

## Notes

- The behaviour of the supported CLIs under settings that disable ambient sources is unconfirmed until this spike runs.
