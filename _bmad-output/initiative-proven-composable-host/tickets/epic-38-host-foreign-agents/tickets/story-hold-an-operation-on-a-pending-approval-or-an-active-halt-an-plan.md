---
title: "Hold an operation on a pending approval or an active halt, and decide it again after"
ticket: 4
status: built
---

## Decisions

- The request waits inside the gate's `decide`, which runs before any connection, so a held request keeps the
  agent's socket open and opens nothing upstream.
- An approval's class label names the run, the turn, the request's sequence and a digest of destination, method,
  head and body. A prompt left behind by a hold that ended releases nothing later.
- Past `foreign_approval_hold_ms` nothing releases the request, whatever it would resolve to.
- A halt raised after the permit refuses (`foreign_halt_active`); it does not open a second hold.

## Left to later stories

- 38.5 and 38.6 wire the run: the approval store, the hold window (`foreign::config::approval_hold`), the turn
  counter and its advance on cancel, and the ACP session in the binding (R4.05).
- A client that disconnects while held keeps its slot until the hold ends.
- The store has no way to withdraw a prompt, so one stays visible until its own 300 s window passes.

## Review

One independent model review of the source diff. Fixed: an approval could release a later request with the same
content; a turn ending after the decision did not stop the send; a resolution after the deadline still released;
the turn was read when the hold opened rather than when the request arrived; several hold endings wrote no row.
