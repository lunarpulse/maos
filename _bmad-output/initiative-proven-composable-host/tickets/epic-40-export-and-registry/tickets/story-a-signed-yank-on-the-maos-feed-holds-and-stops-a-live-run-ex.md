---
id: 3
type: story
title: "A signed yank on the MAOS feed holds and stops a live run exactly once, and a replay cannot undo the operator's release"
parent: epic-40-export-and-registry
covers: [E40-REQ-04, R6]
okrs: []
invariants: [INV-2, INV-5, INV-6]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/asks/ask-registry.md, crates/maos-registry/src/yank.rs, crates/maos-registry/src/yank_auth.rs, crates/maos-bin/src/yank_policy.rs, crates/maos-bin/src/quarantine.rs, crates/maos-bin/src/host_config.rs]
after: ['38.9', '42.4']
refined: false
hitl: false
risk: high
---

# A signed yank on the MAOS feed holds and stops a live run exactly once, and a replay cannot undo the operator's release

## Description

Add the Host key `stop_sources` (absent means no binding; each binding names `id`, a required `effect` of `warn` or `hold_and_stop` (never `auto_revoke`), `on_unverifiable` and `poll_seconds`; an unknown key or a missing effect is the boot refusal `stop_binding_invalid`) and bind the existing yank poller path to it. The effect comes from the binding, never from the entry. `hold_and_stop` writes the durable hold before the fence (existing `QuarantineGate::quarantine`), then calls E42's one stop sequence (42.4) and, for a foreign run, the container-kill stop (42.7 through 38.9). Idempotence and release are keyed by the signed `(public key, nonce)` and `(name, version)`: a repeat of an applied or released nonce is ignored with one row; `quarantine-release` records the nonce; a new nonce acts again; a remote lift is logged and ignored. An authorization past its 300000 ms lifetime still acts; one dated beyond the skew is refused. The status prints each source with its effect and `answering | stale | unconfigured` (stale = no verified answer for three intervals), and prints that the default `YankPolicy::Warn` stops nothing. Add `external_stop_authority`, `external_stop_replay` and `external_stop_source_unreachable` (the one `unwitnessed_continue`, OD-2) to the control table.

## Requirements

- **E40-REQ-04a — Effect from the binding:** An outside signal shall act only through a configured binding whose required effect is `warn` or `hold_and_stop`; the effect shall never come from the entry; `auto_revoke` shall not be an effect.
- **E40-REQ-04b — Authority and expiry:** An entry shall act when `verify_entry` accepts it, including an authorization past its lifetime; one dated beyond the skew shall be refused; a stranger or unmatched identity shall change nothing.
- **E40-REQ-04c — Replay:** Idempotence and release shall be keyed by the signed `(public key, nonce)` and `(name, version)`; a repeat of an applied or released nonce shall be ignored with one row; a new nonce shall act.
- **E40-REQ-04d — Release:** Only the door's `quarantine-release` shall remove a hold; a remote lift shall be logged and ignored.
- **E40-REQ-04e — Stop:** `hold_and_stop` shall write the durable hold before the fence and then call E42's stop sequence and, for a foreign run, the container-kill stop.
- **E40-REQ-04f — Status words:** The status shall print each source with its effect and `answering | stale | unconfigured`, shall say that `stale` detects silence and not withholding, and shall say that the default `warn` stops nothing.

## Verification

Over the frozen stop group, with a live foreign run of the real Docker Agent case: a publisher yank and an enrolled vetter yank with effect `hold_and_stop` hold and stop it, the hold durable before the fence; a stranger's entry and an unmatched identity change nothing; **an authorization expired by more than ten minutes still acts**; one dated beyond the skew is refused; the same signed entry re-served under a new sequence after `quarantine-release`, in the same process and after a restart, changes nothing and writes one `replay_ignored` row; a new nonce acts; a remote lift is ignored; a silent feed reads `stale` and the Host keeps running; an answering feed with an empty list reads `answering`, never clear. Planted reds: act on an entry whose authorization fails `verify_entry`; treat an expired-but-valid authorization as inert; take the effect from the entry; key idempotence by the server sequence; re-impose a hold after release from a repeated nonce; offer `auto_revoke`; report the source answering after its last poll failed; stop every agent on one failed poll. Kernel ledger: 0.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-5`, `INV-6`.
- Kernel ledger: forecast 0 tokei.
- Must not change: the kernel, the registry's package signature (D3), E36's frozen bytes.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#9-seam-s5-a-stop-from-outside-who-may-send-it-and-what-the-cloud-costs
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml (stop_binding, registry_holes_found)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-11, AD-13)

## Notes

- Decided by the operator, 2026-12-25: OD-2 A. v1.0.0's 40.5 without the StopSource port (one adapter). Verified before taking the review: verify_entry ignores expiry (yank_auth.rs:1-2, :158-180), the signed message omits the sequence (:35-52) and no nonce is remembered. The missing-head fix of asks/ask-registry.md is the registry owner's; the head-withholding cases are not frozen here. If the owner lands the nonce fix first this story only binds it.
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#14-slices-and-lanes
