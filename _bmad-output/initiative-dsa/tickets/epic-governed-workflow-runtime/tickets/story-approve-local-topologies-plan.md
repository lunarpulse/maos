---
title: "Approve local topologies and hand off governed evidence"
type: feature
ticket: 1
status: done
context: ["_bmad-output/initiative-dsa/tickets/epic-governed-workflow-runtime/epic-governed-workflow-runtime.md","examples/workflows/SESSION-HANDOFF.ko.md","examples/workflows/README.md"]
---

## Intent

A business author plans and runs a digest-approved local topology. A reviewer consumes a typed, authorized evidence artifact instead of the source document.

## Boundaries & Constraints

Imported as historical work, not a new implementation or acceptance run.

## Tasks & Acceptance

The book-return and invoice examples run locally; revoking catalog authority prevents activation and a denied inference does not call the provider or reviewer.

## Verification

PR #25 merged as `de16fa0a`: the dependency gate that PR #24 waited on (Wasmtime patch, Chrono advisory exception, bench SLO test isolation); it contains no workflow change. PR #24 merged as `ea8c51b6` on top of it and extended the manifest scope guard to include the host (`fe6afbf6`). Handoff records matching producer and consumer digests and successful strict replay. No real model or business effect in the pilot.

[Closure crosswalk](../../../migration-record.md#closure-crosswalk).
