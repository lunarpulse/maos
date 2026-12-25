---
id: 3
type: story
title: "A peer's Agent Card is believed only under a pinned, unretired key, in epoch order"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-04]
okrs: [OKR-3]
invariants: [INV-2, INV-3, INV-5, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, crates/maos-a2a-http/src/jws.rs, crates/maos-a2a-http/src/jcs.rs, crates/maos-a2a-http/src/card.rs, crates/maos-bin/src/a2a_outbound.rs, crates/maos-bin/src/host_a2a.rs, crates/maos-persistence/src/lib.rs, docs/errors/error-catalog.json, crates/maos-a2a-http/tests/wire_and_cards.rs]
after: [0]
refined: false
hitl: false
risk: high
---

# A peer's Agent Card is believed only under a pinned, unretired key, in epoch order

## Description

Make signed Agent Card verification enforced in the outbound client: the specification's default-value rule and the SDK's empty-value rule applied together over a closed field table (so a card that agrees under both verifies, and one that does not is refused by name), pins as a list of one to three keys with optional `retire_after` (the single `key` stays; both together refuse boot), a key with `retire_after` verifying but never raising the floor, the epoch check against a per-peer floor file for cards that carry the MAOS epoch only, a journaled `a2a.card_change` row for any other card whose digest changed, an exact `card_version` check only where configured, the floor raised durably before the verdict row says `verified`, unsigned cache headers never consulted, and `maos a2a card-floor show|reset`. Write the standard-library verifier `tools/verify-agent-card/verify_card.py` (author is not the author of 39.4). Add the control rows `a2a_card_admit` and `a2a_card_floor` and the new verdict codes to the error catalog.

## Requirements

- **E39-REQ-04a — Both canonical rules:** The verifier shall apply the specification's default-value rule and the SDK's empty-value rule over a closed field table and refuse by name a card on which they disagree, keeping any member the table does not know.
- **E39-REQ-04b — Pinned and unretired:** A card shall pass only when a key from the peer's pin set (one to three keys, optional `retire_after`; both `key` and `keys` refuse boot) not retired by the Host clock verifies a signature; a key from the network shall never be added.
- **E39-REQ-04c — Epoch order, for epoch cards only:** A card with the MAOS epoch shall not carry a lower epoch than the floor, an equal epoch with different bytes shall be `card_changed_without_epoch`, and a card verified only by keys that have `retire_after` shall not raise the floor.
- **E39-REQ-04d — Other cards journaled:** A verified card without the epoch whose digest changed shall be journaled as one `a2a.card_change` row and not refused; an exact `card_version` shall be enforced only where configured.
- **E39-REQ-04e — Floor state:** The floor shall be one `0600` file per peer, written the `maos-persistence` way and raised before the verdict row says `verified`; an unreadable or unwritable floor shall send nothing.
- E39-REQ-04f — Unsigned metadata never decides; one verdict row per fetch before anything is sent.
- **E39-REQ-04g — Verbs and the independent verifier:** `maos a2a card-floor show|reset` shall exist and `tools/verify-agent-card/verify_card.py` shall verify with the standard library only and return the same codes.

## Verification

Every `cards_verify` case of `reach-v1` returns the expected verdict in the Rust client, in `tools/verify-agent-card` and in the a2a-sdk verifier where the case is one the SDK can express: pinned; unpinned; retired; dual-signed with one pinned key; tampered; duplicate members; `jku`, `jwk`, `x5c`, `crit`, an unprotected header; five signatures; a card agreeing under both canonical rules; a card whose two rules differ; lower epoch; same epoch with different bytes; a leaked retiring key signing epoch 2^53-1 (verifies, does not raise the floor, and the genuine card after it still passes); a card without the epoch whose digest changed (verifies, one `a2a.card_change` row). A floor survives a key rotation; an unreadable or unwritable floor sends nothing. Planted reds: accept a retired key; skip the epoch check; let an `ETag` decide; let a retiring key raise the floor; write the verdict row before the floor; treat an unreadable floor as first sight; refuse a card for a changed version it never promised; drop an unknown member from the signed bytes; follow a `jku`. Existing `verify_card` and outbound tests pass.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-3`, `INV-5`, `INV-10`.
- Kernel ledger: forecast 0 tokei.
- Must not change: the kernel, E36's or E43's frozen bytes, the operator door.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#7-seam-c1-signed-agent-card-verification-enforced
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (card)
- spec — https://github.com/a2aproject/A2A/blob/3303592588e388e62e0f69f701af531d2f4e3991/docs/specification.md (lines 2006-2056, 2117-2135, 2213; read 2026-12-25)
- spec — https://github.com/a2aproject/A2A/blob/3303592588e388e62e0f69f701af531d2f4e3991/specification/a2a.proto (read 2026-12-25)
- tool — https://github.com/a2aproject/a2a-python/blob/v1.4.1/src/a2a/utils/signing.py (lines 179-224, read 2026-12-25)

## Notes

- Runs beside 39.2 (no shared file). The order rule is enforced only for the MAOS epoch: a version floor turns an ordinary card edit into an outage (review finding 9). The stated limits go into RELEASE-HOLDS by 39.8.
- Slice context: _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#17-stories-and-lanes
