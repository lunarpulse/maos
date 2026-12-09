---
id: 4
type: "bug"
title: "Keep inference call tokens valid through the drain window"
parent: "epic-governed-workflow-runtime"
covers: ["R4"]
sources: ["examples/workflows/README.md","https://github.com/lunarpulse/maos/pull/42","https://github.com/lunarpulse/maos/actions/runs/46194360131"]
after: [3]
refined: true
hitl: false
risk: "high"
---

# Keep inference call tokens valid through the drain window

## Description

The 150-second call token covers the existing 30-second hook deadline and 120-second drain without changing workflow routing or token revocation.

## Requirements

- R4 (parent epic): A 65-second provider response yields a case abstention and report; a 160-second provider response fails closed without a report.

## Boundaries

Historical scope only. This ticket does not authorize new live calls, deployment, or changes to supported models.

## References

- [Parent epic](../epic-governed-workflow-runtime.md)
- [Closure witness](../../../migration-record.md#closure-crosswalk)

## Notes

PR #42 merged as `2398d248`. Both injected-delay cases passed through the actual CLI and driver; the old 60-second token denied the delayed call. The scoped workflow CLI test targets and `main` discipline CI passed. No longer decision deadline or token revocation change.
