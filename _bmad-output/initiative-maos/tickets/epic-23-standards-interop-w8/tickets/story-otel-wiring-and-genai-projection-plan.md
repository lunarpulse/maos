---
title: "OpenTelemetry wiring and GenAI projection"
type: feature
ticket: 3
status: in-progress
route: full
route_source: auto
baseline_revision: f41f79bb419c1cfdfbf5e6d7fcdeb839ccdbcbcd
risk: medium
---

# OpenTelemetry wiring and GenAI projection — migrated historical plan

## Intent

Configured OTLP exports redacted GenAI task traces with matching cost-frame token counts.

## Boundaries & Constraints

The exact original acceptance criteria and decisions remain in _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md#acceptance-criteria; preserve all subcriteria and later rulings. This record does not represent a new plan approval.

## Implementation Notes

GenAI semantic conventions v0.1.0 at d0e74ba6c48b. Local branch `bmad/23.3-otel-local` starts the typed projection and privacy slice from main. The original size-first decision still controls transport adoption. Bind integration to 23.4's actual ordered cursor/reader only from a recorded revision plus delta and focused evidence; maintain OTLP's own acknowledgement and cursor namespace. 23.4 explicitly has no floor, so retain and disposition the OTLP-owned bounded floor and `otel.gap` required by D-23-3-15 A rather than wait for a merger to create one.

## Verification

Run focused local trace, paired-cost and privacy controls as each component lands. Before landing, revalidate 23.4 integration, AC7 restart/gap and bad early-cursor witnesses, the size decision and all other original AC1–AC10 requirements. No hosted work or production collector was authorized.

Historical tracker: _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml.
