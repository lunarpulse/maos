---
id: 2
type: "story"
title: "Compare labeled candidates before activation"
parent: "epic-governed-workflow-runtime"
covers: ["R2"]
sources: ["examples/workflows/SESSION-HANDOFF.ko.md","examples/workflows/README.md","https://github.com/lunarpulse/maos/pull/26","https://github.com/lunarpulse/maos/actions/runs/44904813136"]
after: [1]
refined: true
hitl: false
risk: "medium"
---

# Compare labeled candidates before activation

## Description

An operator compares the active plan and its proposed child on identical labeled cases without activating the child.

## Requirements

- R2 (parent epic): A missing-order reroute changes the labeled outcome, a planted wrong quote fails even with the right route, and the deployment database remains unchanged.

## Boundaries

Historical scope only. This ticket does not authorize new live calls, deployment, or changes to supported models.

## References

- [Parent epic](../epic-governed-workflow-runtime.md)
- [Closure witness](../../../migration-record.md#closure-crosswalk)

## Notes

PR #26 merged as `25536dec`. The handoff records 23 local passes and one PostgreSQL-dependent test skipped, unchanged deployment DB hash, and the hosted pass.
