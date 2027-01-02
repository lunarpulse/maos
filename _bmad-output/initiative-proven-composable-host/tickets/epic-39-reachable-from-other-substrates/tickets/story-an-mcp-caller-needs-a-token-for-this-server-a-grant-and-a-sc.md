---
id: 6
type: story
title: "An MCP caller needs a token for this server, a grant and a scope"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-07]
okrs: [OKR-3]
invariants: [INV-2, INV-3, INV-5]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, crates/maos-bin/src/a2a_authority.rs, crates/maos-bin/src/a2a_listener.rs, crates/maos-bin/src/tls_listener.rs, crates/maos-domain/src/ports/identity_assertion.rs, crates/maos-sso/src/lib.rs]
after: [5]
refined: false
hitl: false
risk: high
---

# An MCP caller needs a token for this server, a grant and a scope

## Description

Give the MCP face its real authorization: RFC 9728 protected-resource metadata, `401` with a `resource_metadata` challenge, the audience check against the canonical resource URI claimed in the audience registry, verifier selection by unverified `iss`, enrolment by the configured `(issuer, subject)` table with an optional client-id pin and default deny, effective rights = grant intersected with token scopes read from the string `scope` claim (an array-valued `scp` is joined in `maos-sso`, additively, in this story, or the caller has no scopes and is refused), and refusal of the `X-Maos-Operator-Assertion` header by name, before authentication, as a counter and no row. Lift the consent and quota path out of `A2aAuthority` into one `ReachAuthority` both faces call. A caller name present on both faces refuses boot. Add the control row `reach_authority`.

## Requirements

- **E39-REQ-07a — Resource server:** The face shall serve RFC 9728 protected-resource metadata and answer a missing or invalid token `401` with the `resource_metadata` challenge.
- **E39-REQ-07b — Audience:** The token's audience shall be the canonical resource URI, claimed in the audience registry; a door token or another face's token shall be refused.
- **E39-REQ-07c — Enrolment:** A caller shall be enrolled by a configured `(issuer, subject)` table with an optional client-id pin, default deny; a name on both faces shall refuse boot.
- **E39-REQ-07d — Scopes:** Effective rights shall be the grant intersected with the `scope` claim; an array-valued `scp` shall be joined in `maos-sso`, additively, or give no scopes.
- **E39-REQ-07e — No oracle:** The `X-Maos-Operator-Assertion` header shall be refused by name before authentication as a counter and no row; the door bearer shall not be recognised.
- **E39-REQ-07f — One consent path:** `ReachAuthority` shall be the one consent and quota path for both faces; a denial shall write the same rupture row as A2A.

## Acceptance from the design

- A door token and a garbage token are refused alike (no oracle).
- An array-valued `scp` works after the join and is refused before it.
- Control row `reach_authority` is added; one other-family reviewer reads the trust boundary.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-3`, `INV-5`.
- Must not change: the kernel (ledger 0), E36's and E43's frozen bytes, the operator door, the outcome of any terminal task.
- Every control row this story adds goes into `docs/controls/failure-modes.toml` in this story, closed, with its fault test and its planted red.

## Verification

Over a real connection: a valid token with a grant and the `maos.task.run` scope creates a task; a missing or wrong-audience token is 401 with the challenge; a token minted for the door is refused by audience; a token without the scope cannot run the tool whatever the table grants; a token whose scopes arrive as an array `scp` works after the join and is refused before it; a client-id mismatch is refused; the operator assertion header is refused by name; the door bearer is not recognised (a door token and a garbage token are refused alike, so there is no verification oracle); two enrolled names on both faces refuse boot; a denial writes the same rupture row as A2A. Planted reds: accept the header; recognise the door bearer; union scopes with the grant; accept a wrong audience; boot with the shared name; read the principal's `iss` before it verifies. The A2A tests pass through `ReachAuthority`. Trust-boundary review by one other-family reviewer is part of done.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#6-seam-v3-who-may-call-and-with-what-authority
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (authority, mcp_face.authorization)
- spec — https://github.com/modelcontextprotocol/modelcontextprotocol/blob/5f5440bb26a62e2cf3440b92da5a667efa03b267/docs/specification/2026-07-28/basic/authorization/index.mdx (lines 120, 285; read 2026-12-25)

## Notes

- Review of the trust boundary by another model family (2027-01-01, OpenAI Codex, by reading, of `ef08afd0`; the code is written by Claude). Verdict: "do not sign off Story 39.6 at `ef08afd0`", no blocker, four major and nine minor findings. Report: `/mnt/build/reviews/e39-2027-01-01-fixes/E39TrustBoundary.md` on the build host. Answered by commit `088db823`:
  - fixed, each with a test that fails without the fix: two static keys of one `kid`; the tool list and the token's scope; an owner check before the result is opened; repeated JSON members on MCP and repeated `Content-Type` and `A2A-Version` on A2A; a notification version that is not a string; the operator-assertion header counted on every path;
  - stated as a limit in the contract (`recorded_boundaries`) and, where an operator can act on it, in the manual: a configured `audience`; a client name given to another identity; A2A listing; verification, shutdown and rate-table bounds on A2A; the unknown alias in a denial row;
  - not changed: a static key marked `use: "enc"`. The operator accepted on 2026-11-26 that the static key set does not read `use` (ADR-051);
  - a string `scp` is accepted on purpose and documented in the manual.
- The review's finding 12: refusing 'the door bearer' would be an oracle; refusal is by header name only. `maos-sso/src/lib.rs:426-428` keeps only string claims, so an array `scp` gives every call 403 until this story joins it. RFC 9728's path rules for a resource with a path component are unconfirmed (read in this story).
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#17-stories-and-lanes
