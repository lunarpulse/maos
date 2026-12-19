---
id: 6
type: story
title: "The model-profile steward procedure"
parent: epic-31-model-identity-and-profiles
covers: ["R6"]
context: ["xtask/model-profiles.toml", "xtask/model-currency.toml"]
after: [3]
refined: true
hitl: true
risk: low
---

# The model-profile steward procedure

## Description

The operator reviews the two OpenAI IDs whose checked-in evidence records a 2027-01-14 shutdown. Document a repeatable offline comparison and escalate the default and the evaluation holdout separately.

## Requirements

- **R6 — Inventory:** The reviewer shall identify each affected model's exact ID, consumer, policy status, cited source, verification date and recorded shutdown date.
- **R6 — Disposition:** The operator shall record an owner, decision deadline and next action for each exposure before the recorded shutdown.
- **R6 — Conflict:** If the profile and currency policy disagree, then the reviewer shall escalate the discrepancy without changing either file.
- **R6 — Evidence:** If vendor availability cannot be confirmed offline, then the review shall distinguish that uncertainty from policy acceptance.

## Invariants & Boundaries

Read only the existing inputs. No replacement selection, price edit, holdout substitution, golden regeneration, scheduled collection, new gate, network call or spend. Independent of 31.4 and 31.5.

## Verification

| Case | Input | Expected observable output | Check |
|---|---|---|---|
| R6 | `gpt-4o-mini` | OpenAI default; operator and serving owner see the default exposure | Compare profile default to policy |
| R6 | `gpt-4o-mini-2024-07-18` | Separate Orchestrator evaluation pin; evaluation owner sees comparability and custody risk | Compare collector selection to the dated pin |
| R6 | Both still allowed despite the recorded shutdown | Two escalations, not proof of live availability or an automatic change | Reconcile dated source notes with gate output |

Verify: Run `cargo run --locked --offline -p xtask -- check-model-currency`. A second reader must reproduce both rows from the same revision and the 2026-12-15 profile citations. A green gate alone does not close this ticket. Record the operator's disposition in the story plan.

## References

- Parent — [Model identity and profiles](../epic-31-model-identity-and-profiles.md#preflight), R6 and Preflight.
- Policy and evidence — `xtask/model-currency.toml`, OpenAI; `xtask/model-profiles.toml`, OpenAI default and exact models.
- Consumer — [31.3 plan](story-a-reviewed-profile-file-carries-the-provider-default-models-plan.md), collector override and verification.

## Notes

- Low implementation risk: the review changes no runtime behavior. Escalate promptly; an unresolved replacement is not permission to use a different model.
