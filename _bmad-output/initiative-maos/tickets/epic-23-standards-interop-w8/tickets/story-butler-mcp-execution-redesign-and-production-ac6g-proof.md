---
id: 9
type: story
title: "Butler MCP execution redesign and production AC6g proof"
parent: epic-23-standards-interop-w8
covers: [R4]
after: [1]
refined: false
hitl: true
risk: high
---

# Butler MCP execution redesign and production AC6g proof

## Description

The Butler runs paired MCP reads on the host idle callback with one firing deadline, cancellation bound to its runtime and a typed terminal Director result, proven in production by AC6g.

## Requirements

Verify: Original 23-1 AC6g in production; RevButlerDesign P1s resolved; kernel delta measured under ADR-069; independent design and evidence review.

## References

- parent — _bmad-output/initiative-maos/tickets/epic-23-standards-interop-w8/epic-23-standards-interop-w8.md

## Notes

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

- Design input: archive-v6/planning-artifacts/23-1-butler-mcp-execution-design-2026-11-26.md. RevButlerDesign verdict fix-first, five P1s: bind cancellation to the exact runtime before queueing under the SCB gate; release workers, one slot per lane, execution lease; serialize actual publication; keep topology out of AC6g; Director typed terminal result not_dispatched / remote_outcome_unknown with MayHaveSent and no replay.
- Landing: the candidate stays local; merge, tag and release are separate operator approvals, and the 2026-12-06 ruling places merge at the operator-chosen landing, not after any particular tag.
