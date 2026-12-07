---
id: 4
type: story
title: "SIEM network sink and durable watermark"
parent: epic-23-standards-interop-w8
covers: [R5]
sources: ["_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark-evidence/README.md"]
companions: []
after: [0]
refined: true
hitl: false
risk: high
---

# SIEM network sink and durable watermark

## Description

A TLS-only SIEM network sink persists its network export cursor without falsely claiming collector receipt.

## Requirements

Verify: Exercise original AC1–AC9 subject to the confirmed file-sink scope cut and review post-round-9 evidence.

The frozen original contains the complete, verbatim criteria and subcriteria; each reference below incorporates that criterion, not just its heading. Later operator rulings and review dispositions in Notes govern conflicts.

1. **AC1** (R5): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark.md#acceptance-criteria — original AC1 and all its subcriteria and proof obligations.
2. **AC2** (R5): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark.md#acceptance-criteria — original AC2 and all its subcriteria and proof obligations.
3. **AC3** (R5): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark.md#acceptance-criteria — original AC3 and all its subcriteria and proof obligations.
4. **AC4** (R5): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark.md#acceptance-criteria — original AC4 and all its subcriteria and proof obligations.
5. **AC5** (R5): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark.md#acceptance-criteria — original AC5 and all its subcriteria and proof obligations.
6. **AC6** (R5): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark.md#acceptance-criteria — original AC6 and all its subcriteria and proof obligations.
7. **AC7** (R5): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark.md#acceptance-criteria — original AC7 and all its subcriteria and proof obligations.
8. **AC8** (R5): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark.md#acceptance-criteria — original AC8 and all its subcriteria and proof obligations.
9. **AC9** (R5): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark.md#acceptance-criteria — original AC9 and all its subcriteria and proof obligations.

## Boundaries

Keep the parent epic’s lane, security, release and frozen-migration boundaries. Historical test reports are evidence of their stated revisions, not fresh verification.

The legacy file sink and its durability follow-up are outside this story; only network frames carry externalId. A TLS close does not prove application receipt.

## References

- parent — _bmad-output/initiative-maos/tickets/epic-23-standards-interop-w8/epic-23-standards-interop-w8.md, Requirements R5
- original story — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark.md, Acceptance Criteria and Decisions
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 23-4
- provenance — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark-evidence/README.md

## Notes

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

- Historical evidence: Local merge 2775834e not pushed. D-23-4-16 A accepts crossed-close limitation; D-23-4-17 A permits a singleton up to and including 1 MiB, not above, and requires exact backlog. MAOS_SIEM_FILE keeps original append and process-local watermark; later-siem-file-sink-durability owns the split.
- Release holds: broader collector interoperability beyond the rsyslog witness, independent exact-landing-revision review and re-execution bound to a final-tree hash, macOS and hosted legs, and integrated final stripped size at landing remain open. The local final-edit record covers the additive-root plant and rotation checkpoint, cursor directory-sync and write-backpressure witnesses; it does not supply the final-tree hash.
- D-23-4-18 was ruled A on 2026-12-06: a collector that never answers `close_notify` stalls export after the first batch; the batch is resent every 60 s and on nudges with no backoff. The `siem_sink_no_close_notify` diagnostic makes this visible but not self-healing; up to 512 duplicate rows per attempt can accumulate without a lifetime bound. No code change.
