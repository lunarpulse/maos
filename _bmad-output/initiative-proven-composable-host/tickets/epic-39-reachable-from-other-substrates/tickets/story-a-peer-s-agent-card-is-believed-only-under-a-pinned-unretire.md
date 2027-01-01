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

Make signed Agent Card verification enforced in the outbound client: the specification's procedure (default values removed over a closed field table) and nothing else, pins as a list of one to three keys with optional `retire_after` (the single `key` stays; both together refuse boot), a key with `retire_after` verifying but never raising the floor, the epoch check against a per-peer floor file for cards that carry the MAOS epoch only, a journaled `a2a.card_change` row for any other card whose digest changed, an exact `card_version` check only where configured, the floor raised durably before the verdict row says `verified`, unsigned cache headers never consulted, and `maos a2a card-floor show|reset`. Write the standard-library verifier `tools/verify-agent-card/verify_card.py` (author is not the author of 39.4). Add the control rows `a2a_card_admit` and `a2a_card_floor`, and the verdict codes to those rows and the manual (ruled by the operator, 2027-01-01: not to the generated error catalogue).

## Requirements

- **E39-REQ-04a — The specification's procedure:** The verifier shall remove default values over a closed field table as A2A 8.4.1 states, keeping any member the table does not know.
- **E39-REQ-04b — Pinned and unretired:** A card shall pass only when a key from the peer's pin set (one to three keys, optional `retire_after`; `key` and `keys` together refuse boot) not retired by the Host clock verifies a signature; a key from the network shall never be added.
- **E39-REQ-04c — Epoch order, for epoch cards only:** A card with the MAOS epoch shall not carry a lower epoch than the floor; an equal epoch with different bytes shall be `card_changed_without_epoch`; a card verified only by keys that have `retire_after` shall not raise the floor.
- **E39-REQ-04d — Other cards journaled:** A verified card that is not the last one seen and does not raise the floor shall be journaled as one `a2a.card_change` row per change and not refused; a change whose row cannot be written shall send nothing and be journaled by the next fetch; an exact `card_version` shall be enforced only where configured.
- **E39-REQ-04e — Floor state:** The floor shall be one `0600` file per peer, written the `maos-persistence` way and raised before the verdict row says `verified`; an unreadable or unwritable floor shall send nothing.
- **E39-REQ-04f — One verdict:** Unsigned metadata shall never decide; exactly one verdict row shall be written per fetch before anything is sent.
- **E39-REQ-04g — Verbs and the independent verifier:** `maos a2a card-floor show|reset` shall exist and `tools/verify-agent-card/verify_card.py` shall verify with the standard library only and return the same codes.

## Acceptance from the design

- The specification's worked example and a card signed over the SDK's form are golden cases.
- Control rows `a2a_card_admit` and `a2a_card_floor` are added; today's header refusals stay.
- The stated limits (first sight sets the floor; a restore resets it; a card without the epoch is not order-checked) go into the story record.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-3`, `INV-5`, `INV-10`.
- Must not change: the kernel (ledger 0), E36's and E43's frozen bytes, the operator door, the outcome of any terminal task.
- Every control row this story adds goes into `docs/controls/failure-modes.toml` in this story, closed, with its fault test and its planted red.

## Verification

Every `cards_verify` case of `reach-v1` returns the expected verdict in the Rust client, in `tools/verify-agent-card` and in the a2a-sdk verifier where the case is one the SDK can express: pinned; unpinned; retired; dual-signed with one pinned key; tampered; duplicate members; `jku`, `jwk`, `x5c`, `crit`, an unprotected header; five signatures; a card agreeing under both canonical rules; a card whose two rules differ (verified by the specification's form only); lower epoch; same epoch with different bytes; a leaked retiring key signing epoch 2^53-1 (verifies, does not raise the floor, and the genuine card after it still passes); a card without the epoch whose digest changed (verifies, one `a2a.card_change` row). A floor survives a key rotation; an unreadable or unwritable floor sends nothing. Planted reds: accept a retired key; skip the epoch check; let an `ETag` decide; let a retiring key raise the floor; write the verdict row before the floor; treat an unreadable floor as first sight; refuse a card for a changed version it never promised; drop an unknown member from the signed bytes; follow a `jku`. Existing `verify_card` and outbound tests pass.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#7-seam-c1-signed-agent-card-verification-enforced
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (card)
- spec — https://github.com/a2aproject/A2A/blob/3303592588e388e62e0f69f701af531d2f4e3991/docs/specification.md (lines 2006-2056, 2117-2135, 2213; read 2026-12-25)
- spec — https://github.com/a2aproject/A2A/blob/3303592588e388e62e0f69f701af531d2f4e3991/specification/a2a.proto (read 2026-12-25)
- tool — https://github.com/a2aproject/a2a-python/blob/v1.4.1/src/a2a/utils/signing.py (lines 179-224, read 2026-12-25)

## Notes

- Runs beside 39.2: it shares no file with it. The order rule is enforced only for the MAOS epoch (review finding 9: a version floor turns an ordinary card edit into an outage while the Host takes only an origin-pinned URL from the card). The stated limits (first sight sets the floor; a restore resets it; a card without the epoch is not order-checked) go into RELEASE-HOLDS by 39.8. Open: none of its own; OD-3 is 39.4's.
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#17-stories-and-lanes
- Decision: ruled by the operator, 2026-12-29: verification applies the specification's procedure only; the earlier refusal of a card on which the two rules disagree is withdrawn. A peer on a release before this story is refused until it upgrades.
