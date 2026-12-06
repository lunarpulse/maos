---
id: 3
type: story
title: "OpenTelemetry wiring and GenAI projection"
parent: epic-23-standards-interop-w8
covers: [R7]
sources: ["_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml"]
companions: []
after: [0, 8]
refined: true
hitl: false
risk: medium
---

# OpenTelemetry wiring and GenAI projection

## Description

Configured OTLP exports redacted GenAI task traces with matching cost-frame token counts.

## Requirements

Verify: Run the original AC1–AC10 trace, privacy, cursor and cost witnesses once prerequisites and hold clear.

The frozen original contains the complete, verbatim criteria and subcriteria; each reference below incorporates that criterion, not just its heading. Later operator rulings and review dispositions in Notes govern conflicts.

1. **AC1** (R7): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md#acceptance-criteria — original AC1 and all its subcriteria and proof obligations.
2. **AC2** (R7): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md#acceptance-criteria — original AC2 and all its subcriteria and proof obligations.
3. **AC3** (R7): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md#acceptance-criteria — original AC3 and all its subcriteria and proof obligations.
4. **AC4** (R7): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md#acceptance-criteria — original AC4 and all its subcriteria and proof obligations.
5. **AC5** (R7): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md#acceptance-criteria — original AC5 and all its subcriteria and proof obligations.
6. **AC6** (R7): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md#acceptance-criteria — original AC6 and all its subcriteria and proof obligations.
7. **AC7** (R7): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md#acceptance-criteria — original AC7 and all its subcriteria and proof obligations.
8. **AC8** (R7): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md#acceptance-criteria — original AC8 and all its subcriteria and proof obligations.
9. **AC9** (R7): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md#acceptance-criteria — original AC9 and all its subcriteria and proof obligations.
10. **AC10** (R7): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md#acceptance-criteria — original AC10 and all its subcriteria and proof obligations.

## Boundaries

Keep the parent epic’s lane, security, release and frozen-migration boundaries. Historical test reports are evidence of their stated revisions, not fresh verification.

## References

- parent — _bmad-output/initiative-maos/tickets/epic-23-standards-interop-w8/epic-23-standards-interop-w8.md, Requirements R7
- original story — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md, Acceptance Criteria and Decisions
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 23-3

## Notes

- Historical evidence: GenAI semantic conventions v0.1.0 at d0e74ba6c48b; OTLP/HTTP JSON, traces only; cursor idiom depends on 23-4. Operator-set endpoint does not require 23-0b.
- Decision (operator, 2026-12-05): start independent local projection on `main`; keep the original size gate before choosing and installing the exporter. Integrate the real 23.4 cursor/reader from an exact locally evidenced candidate if needed, and revalidate when it lands. D-23-4-06 A removes the SIEM floor, not the OTLP floor required by D-23-3-15 A; disposition and prove the OTLP-specific floor before closing AC7.
