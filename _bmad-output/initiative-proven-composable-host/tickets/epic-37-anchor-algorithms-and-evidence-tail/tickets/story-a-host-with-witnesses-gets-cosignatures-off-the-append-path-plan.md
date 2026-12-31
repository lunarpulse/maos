---
title: "A Host with witnesses gets cosignatures off the append path, one thread per witness, and a hung, hostile or missing witness never blocks it"
ticket: 4
status: done
---
# 37.4 — build record

## Built

- `maos_tlog::exchange`: one attempt (request, 409/422 retry, backoff, verified store, journal rows owed).
- `maos-iac` `transparency_log/witness.rs`: one worker per witness with its own read connection, the adapter's write
  path, one in-flight slot shared with the export, `witness_status`.
- `maos-bin` `witness_host.rs`: the four Host keys and env names, boot refusals (self key, origin name, URL), the
  outbound class `witness` over `TimedHttp`, `maos serve` starts the threads.
- Export: the refresh between the forced head and its read, `earlier.note` from the last witnessed head, the summary;
  `maosctl audit status` gains a `witness` block; control rows `witness`, `witness_isolation`, `witness_refresh`.

## Differs from the story or the contract

- The state machine is in `maos-tlog`, not only `witness.rs`: the frozen scenarios drive it with synthetic trees.
- A consistency proof is computed from the tree when no checkpoint exists at the asked size. The frozen set needs it
  (`response_409_size` retries from a size the Host never signed); 37.3 had treated such a size as unprovable.
- `proof_from` still reads leaves through `read_range`, which takes the cycle's reader mutex for the registry, as the
  contract's `locks` rule names; no lock is held while a request is out.
- The P99 bound with a silent witness is not measured: the paired benchmark runs on the operator's machine with the
  other E36 measurements. The test shows heads and appends go on.
- No Host-level test drives a real `maos serve` against an HTTP witness; that lane is 37.10 (litewitness).
- A build without `network` says so at start and starts no worker; boot does not refuse (the fixture README leaves it
  open).

## Checks

The 44 frozen scenarios one worker decides (`witness_scenarios`), with three planted reds; five thread-level tests
(`witness_host_37_4`), the in-flight slot planted; `check-failure-modes`; the workspace gates.
