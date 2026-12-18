---
id: 1
type: "story"
title: "Approve local topologies and hand off governed evidence"
parent: "epic-governed-workflow-runtime"
covers: ["R1"]
sources: ["examples/workflows/SESSION-HANDOFF.ko.md","examples/workflows/README.md","https://github.com/lunarpulse/maos/pull/24","https://github.com/lunarpulse/maos/pull/25"]
after: []
refined: true
hitl: false
risk: "high"
---

# Approve local topologies and hand off governed evidence

## Description

A business author plans and runs a digest-approved local topology. A reviewer consumes a typed, authorized evidence artifact instead of the source document.

## Requirements

- R1 (parent epic): The book-return and invoice examples run locally; revoking catalog authority prevents activation and a denied inference does not call the provider or reviewer.

## Boundaries

Historical scope only. This ticket does not authorize new live calls, deployment, or changes to supported models.

## References

- [Parent epic](../epic-governed-workflow-runtime.md)
- [Closure witness](../../../migration-record.md#closure-crosswalk)

## Notes

PR #25 merged as `de16fa0a`: the dependency gate that PR #24 waited on (Wasmtime patch, Chrono advisory exception, bench SLO test isolation); it contains no workflow change. PR #24 merged as `ea8c51b6` on top of it and extended the manifest scope guard to include the host (`fe6afbf6`). Handoff records matching producer and consumer digests and successful strict replay. No real model or business effect in the pilot.
