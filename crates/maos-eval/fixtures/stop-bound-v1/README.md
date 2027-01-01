# stop-bound-v1

The frozen golden set of Epic 42 story 42.0, first of two (the other is `fault-table-v1`): what a stop must leave
behind, for each of the 19 scenarios of the contract's `fixture.case_groups.stop_scenarios`. It grades OKR-6's
correctness half. It is written from `contract.yaml` v1.1.0 (`stop`, `harness`, `fixture`) before the stop sequence
(42.4), the harness (42.6) or the control gate (42.8) exist.

It freezes **what**, never **how fast**: there is no latency, duration, deadline or budget in any scenario, and
`generate.py --check` refuses one and names the scenario. The bound is declared after the 42.2 spike.

Frozen means frozen. A change is a new version directory (`stop-bound-v2`), a new row in
`xtask/frozen-fixtures.toml` and an explicit regrade; `cargo xtask check-fixture-frozen` enforces it.

## Files

| File | Holds |
|---|---|
| `scenarios.json` | The verdict words, triggers, loads, observable definitions and one scenario per contract group. |
| `generate.py` | The only author of `scenarios.json` and `manifest.json`. `--check` re-reads them and checks the invariants; `--against-contract` compares the ids. |
| `manifest.json` | Digest and size of every other file (`maos.golden-fixture.v1`). |

## A scenario

`class` is one of the harness classes; `triggers` are the callers of the one stop function (each is timed
separately by 42.6, not here); `loads` are `L1` (idle Host) and `L2` (eight Spirits busy). `hostile_behaviour` is
what the target does to resist; `setup` is what the harness arranges first. `observable` is what the run is graded
on:

- `verdict` is `effective`, `incomplete` (with a `reason`) or `recovered` (the boot row after a Host death in the
  middle of a stop). `ambiguous` is a list beside a verdict, never a verdict.
- `survivors` and `arrivals_after_verdict` are 0 wherever the verdict claims the tree is gone. Arrivals are counted
  at the harness sink after the verdict and through a quiet window after it.
- Nothing else is frozen as an observable: the keys are `verdict`, `survivors`, `arrivals_after_verdict` and, for
  `incomplete` only, `reason`; `--check` refuses any other key. What else a scenario arranges is in `setup`.
- Operator decisions of 2027-01-01: after a mid-stop Host death the restart kills the recorded survivors before it
  writes `recovered`, so `host_killed_between_intent_and_record` expects survivors 0 (a requirement on 42.4); the
  `no_pidfd` scenario freezes the verdict and its reason only, with `survivors` and `arrivals_after_verdict` null
  (not claimed). The runner lacks pidfd only; a process group is still there.

## Readers

`python3 generate.py --check` regenerates in memory, compares every byte, and checks: ids unique and equal to the ids on disk, the verdict word
set, only the four observable keys, survivors and arrivals 0 under a gone tree, an incomplete verdict names a reason, and no key or string carries
a time figure or a budget word. The register (`xtask/frozen-fixtures.toml`) runs it as the `dual_read`, and
`--against-contract` while the row is a draft.
