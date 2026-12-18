---
title: "OpenAI is served through Responses with no server-side storage"
ticket: 1
status: ready-for-dev
---

## Auto Run Result

Status: blocked
Blocking condition: Evidence gate (AC2/D4) not cleared at HEAD 9ea92719: no checked-in reviewed vendor fact supports a Responses dialect for family gpt-sol (5.6, 6-sol, 6.1-sol). Missing: (1) profile dialect/Responses-support fact per version (xtask/model-profiles.toml [families.gpt-sol] carries only sampling/thinking/effort/max_output_tokens/docs URLs; providers.openai notes Chat usage key only); (2) reviewed Responses request wire schema: input representation (string vs message items), reasoning.effort object shape, sampling field names; (3) reviewed Responses receipt semantics (response id format as a genuine receipt) and returned-model/snapshot behavior; (4) reviewed response body shape for output text extraction and incomplete_details/output_tokens_details beyond design-doc prose. Design doc 2.2/5.3 supplies only max_output_tokens, store:false, incomplete reasons, usage key names; endpoint /v1/responses appears only in egress metering. Clears when: a human-reviewed, checked-in vendor evidence note (docs URLs captured with verified date) plus profile dialect fact covering those four items for each gpt-sol version, then re-run 33.1 (criterion-1 goldens first).

Inspected: xtask/model-profiles.toml (gpt-sol family and versions, providers.openai), the reasoning-model adapter design (sections 2.2, 5.3, Q7), epic-27 preflight S5, crates/maos-providers/src/openai.rs and provider.rs, crates/maos-bin/src/egress_usage.rs, ADR-046. No code, profile, or fixture change was made; no cargo run.
