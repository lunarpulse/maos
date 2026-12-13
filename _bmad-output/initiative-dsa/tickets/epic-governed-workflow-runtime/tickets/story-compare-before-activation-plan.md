---
title: "Compare labeled candidates before activation"
type: feature
ticket: 2
status: done
context: ["_bmad-output/initiative-dsa/tickets/epic-governed-workflow-runtime/epic-governed-workflow-runtime.md","examples/workflows/SESSION-HANDOFF.ko.md","examples/workflows/README.md"]
---

## Intent

An operator compares the active plan and its proposed child on identical labeled cases without activating the child.

## Boundaries & Constraints

Imported as historical work, not a new implementation or acceptance run.

## Tasks & Acceptance

A missing-order reroute changes the labeled outcome, a planted wrong quote fails even with the right route, and the deployment database remains unchanged.

## Verification

PR #26 merged as `25536dec`. The handoff records 23 local passes and one PostgreSQL-dependent test skipped, unchanged deployment DB hash, and the hosted pass.

[Closure crosswalk](../../../migration-record.md#closure-crosswalk).
