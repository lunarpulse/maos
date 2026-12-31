---
title: "Authorize every foreign network send with a permit bound to the actual request"
ticket: 3
status: built
---

## Decisions

- The permit keeps the vetted address set and requires equality at departure instead of hashing sorted addresses:
  `VettedAddrs` exposes none by design.
- The departure check reads the head from the buffer being written; only the Host's own lines follow it.
- Operation ids are written 8-4-4-4-12: the log redacts a bare run of 32 hex digits.
- The Host's gate writes with `try_insert_kernel_event_returning_id`; the plain writer halts the Host on failure.
- Policy and approval are the kernel's `PolicyTable` decision for `net.https` on the run's pid; a halt is any
  pending halt the registry holds for that pid.
- The corpus agent already sets `max_tokens: 1024` (`image/agent.yaml`), so R3.40 needed no change.

## Left to later stories

- 38.5 builds the run: it registers the run's scopes in the policy table, gives the gate its stop flag and binds the
  proxy with `ProxyGuard::bind_foreign`. Until then nothing in the Host constructs `HostGate` outside its tests.
- A proxy stopped after a decision and before departure leaves only the `decided` row; 38.9's stop hooks close it.
- The meter's own rows for a foreign run (R3.36–R3.38) are to be checked when the run binds a meter.

## Review

One independent model review of the source diff. Fixed: the permit was checked against a buffer other than the one
written; halt and stop not re-read after the departure row or before the connect; an encoded reply recorded settled
early; a sent request also recorded refused; a bad token reported as out of scope; the witness header not limited to
loopback; a non-bearer credential accepted; a foreign refusal dropped when the log failed or the proxy stopped.
