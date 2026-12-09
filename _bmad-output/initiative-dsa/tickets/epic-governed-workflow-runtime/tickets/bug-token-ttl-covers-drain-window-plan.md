---
title: "Keep inference call tokens valid through the drain window"
type: bugfix
ticket: 4
status: done
context: ["_bmad-output/initiative-dsa/tickets/epic-governed-workflow-runtime/epic-governed-workflow-runtime.md","examples/workflows/README.md"]
---

## Intent

The 150-second call token covers the existing 30-second hook deadline and 120-second drain without changing workflow routing or token revocation.

## Boundaries & Constraints

Imported as historical work, not a new implementation or acceptance run.

## Tasks & Acceptance

A 65-second provider response yields a case abstention and report; a 160-second provider response fails closed without a report.

## Verification

PR #42 merged as `2398d248`. Both injected-delay cases passed through the actual CLI and driver; the old 60-second token denied the delayed call. The scoped workflow CLI test targets and `main` discipline CI passed. No longer decision deadline or token revocation change.

[Closure crosswalk](../../../migration-record.md#closure-crosswalk).
