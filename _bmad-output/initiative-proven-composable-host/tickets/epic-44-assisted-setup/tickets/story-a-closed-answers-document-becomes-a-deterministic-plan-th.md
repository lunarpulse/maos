---
id: 1
type: story
title: "A closed answers document becomes a deterministic plan that refuses to weaken a floor, and every Host key and environment switch is classified"
parent: epic-44-assisted-setup
covers: [E44-REQ-02]
okrs: [OKR-8]
invariants: [INV-5]
context: [crates/maos-bin/src/verbs.rs, crates/maos-bin/src/host_config.rs, crates/maos-bin/src/budget_policy.rs, crates/maos-bin/src/effective_settings.rs, crates/maos-bin/src/outbound_io.rs, xtask/src]
after: [0]
refined: true
hitl: false
risk: high
---

# A closed answers document becomes a deterministic plan that refuses to weaken a floor, and every Host key and environment switch is classified

Design 1.1.0. The refined entry is in `tickets.toml` (id 1).

## Description

`maos setup inspect` and `maos setup plan` in a new `maos-bin` module. The answers carry a profile, install, cast and modules and nothing else: no path, no amount, no secret. The plan is the constant profile's ordered steps, a proposals list and a digest, printed on standard output. Floors call the Host's own constants. The classification gate covers `HOST_SETTINGS` and the environment-only and mirrored `MAOS_` names.

## Requirements

- **E44-REQ-02a — Purity:** The plan is byte-identical twice and in a no-network sandbox.
- **E44-REQ-02b — Floors:** A request below a floor is refused `floor_violation`; the number comes from the loader.
- **E44-REQ-02c — Closed input:** Any path, amount or secret-named field is refused.
- **E44-REQ-02d — Injection:** `inspect` returns classified values only; a hostile comment changes nothing.
- **E44-REQ-02e — Classification:** An unclassified Host key or environment switch fails the build.
- **E44-REQ-02f — One rule for done:** Identical bytes read done; other bytes with no receipt entry read foreign.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-02a | Default answers twice | Equal digest | Test |
| E44-REQ-02b | Retention one below the constant | floor_violation | Test |
| E44-REQ-02c | `home` field | answers_invalid | Test |
| E44-REQ-02e | Unclassified key; unlisted `MAOS_` read | Gate fails | Test |
| Planted reds | Floor copied; clock read; row missing | Each fails a named test | Planted red |

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (section 6 S1)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml (profile, answers, floors, classification)
