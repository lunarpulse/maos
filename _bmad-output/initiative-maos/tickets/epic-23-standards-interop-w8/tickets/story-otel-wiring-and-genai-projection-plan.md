---
title: "OpenTelemetry wiring and GenAI projection"
type: feature
ticket: 3
status: ready-for-dev
blocked_at: "2026-11-29"
blocked_reason: "Global migration hold; 23-4 cursor and floor idiom must land and be usable; dependency order is not evidence of merge."
risk: medium
---

# OpenTelemetry wiring and GenAI projection — migrated historical plan

## Intent

Configured OTLP exports redacted GenAI task traces with matching cost-frame token counts.

## Boundaries & Constraints

The exact original acceptance criteria and decisions remain in _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md#acceptance-criteria; preserve all subcriteria and later rulings. This record does not represent a new plan approval.

## Implementation Notes

GenAI semantic conventions v0.1.0 at d0e74ba6c48b; OTLP/HTTP JSON, traces only; cursor idiom depends on 23-4. Operator-set endpoint does not require 23-0b.

## Verification

Run the original AC1–AC10 trace, privacy, cursor and cost witnesses once prerequisites and hold clear.

Historical tracker: _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml.
