---
id: 5
type: story
title: "An outside stop signal restricts through one port, from the MAOS feed, and never lifts"
parent: epic-40-export-and-registry
covers: [E40-REQ-06]
okrs: ["OKR-3"]
invariants: ["INV-3", "INV-5"]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml, crates/maos-bin/src/yank_policy.rs, crates/maos-bin/src/quarantine.rs, crates/maos-registry/src/yank.rs, crates/maos-registry/src/yank_auth.rs, crates/maos-bin/src/host_config.rs, docs/controls/failure-modes.toml]
after: [0, "38.9", "epic-42-measured-oversight-halt-and-stop"]
refined: false
hitl: false
risk: high
---

# An outside stop signal restricts through one port, from the MAOS feed, and never lifts

## Description

Add the `StopSource` port and the `stop_sources` host configuration key (absent means none; a binding names its effect; unknown fields refused at boot). Wire the existing MAOS yank feed as the first source: the entry's authority is verified by the existing `verify_entry`, the effect comes from the binding, the subject is matched to installed identities and live foreign runs, the durable hold is written first, and a foreign run is stopped through 38.9's `stop_foreign_run` (E42's sequence once it exists). A remote lift is logged and ignored. Add the status fields (source id, effect, last verified poll, cursor, state `current`, `stale` or `unconfigured`).

## Requirements

- **E40-REQ-06a — Authority:** No signal shall be constructible without the adapter's verification; an entry failing `verify_entry`, a stranger's key and an expired authorization shall change nothing and shall be logged.
- **E40-REQ-06b — Restrict only:** The only effect shall be hold and stop; no signal shall admit, install, update or un-quarantine, and the effect shall be read from the binding, never from the remote entry.
- **E40-REQ-06c — Idempotence:** A replay of the same `(source, subject, remote_ref)` shall add no second hold and no second stop; an unmatched subject shall log `unmatched` and shall not block other signals.
- **E40-REQ-06d — Freshness:** A source not verified for three poll intervals shall read `stale`; with `on_unverifiable = continue` (OD-2 A) the Host keeps running and the status says it is not protected by that source.
- **E40-REQ-06e — No default effect:** A binding without an `effect` shall refuse to boot `stop_binding_invalid`; the status shall print each source with its effect so a configured source with effect `warn` is never read as protection.
- **E40-REQ-06f — Foreign run:** A held identity with a live foreign run (the real Docker Agent case) shall have the run stopped through the 38.9 hook and any operation dispatched and unsettled recorded `ambiguous`, as E38 says.

## Acceptance from the design

- Until E42's stop-sequence slice exists the story calls 38.9's hook directly and says so; when it exists a one-line rewire is the only change (the planted red catches a second path).

## Invariants & Boundaries

- Binding invariants: `INV-3`, `INV-5`
- Must not change: `maos-kernel-core` and `xtask/kernel-core-baseline.toml` (forecast 0, AD-1); `tools/verify-evidence/verify.py`; the `SignedPackage` wire.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E40-REQ-06a | Publisher-signed, vetter-signed, stranger-signed, expired and replayed entries | Acted, acted, refused, refused, no second effect | Feed fixture from 40.0 |
| E40-REQ-06b | A remote lift; a remote record that names `auto-revoke` | Logged and ignored; the binding's effect applies | Rust test |
| E40-REQ-06d | Stop the feed for three intervals | State `stale`; hosts keep running; the row is written once per transition | Fake clock test |
| E40-REQ-06f | A bundle-verified run of the real case with the publisher yank | Zero arrivals after the stop; `ambiguous` recorded for the unsettled operation | Receiving-end harness of 38.10 |
| Planted red | Take the effect from the remote record; report `current` after a failed poll | The effect case and the stale case fail | Planted red |

Verify: Run the stop tests with the frozen feed fixture and the real-case harness (pass). Apply the planted edits (effect from the record; `current` after a failed poll; a remote lift applied); each case fails; revert.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#9-seam-s5-a-stop-from-outside-who-may-send-it-and-what-the-cloud-costs
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-11, AD-13)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (foreign_stop_hooks)

## Notes

- Waits on E42 by its epic slug in `after`; replace the slug with E42's stop-sequence slice id when E42 is sliced. `MAOS_YANK_POLICY` stays as it is (default `warn`); a binding supersedes it for the sources it names. Needs OD-2 for the unreachable-source mode; the story is built as A and a one-key change makes it B.
