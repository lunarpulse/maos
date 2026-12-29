# E37 story 37.9 — append latency and disk growth with witnessing on

The rule is E36's, unchanged (`e36-audit-baseline.md`, "paired run"): five counterbalanced pairs per load against the
no-evidence-store build of the same harness, in one session; per measure (append P50, append P99, committed appends per
second) allowed regression max(10%, baseline spread); median paired regression at most 10%; a run that beats the
baseline beyond the allowed bound is no pass.

**Who runs it:** the operator or Main, on the machine of E36 OD-10, after the code is built; never the building agent,
never CI (`contract.measurement.where_it_runs`). Each condition is one `compare` session of a few hours.

## Build

```bash
# baseline: the harness of the tree before the evidence store (E36's baseline binary; see e36-audit-baseline.md)
cargo build --release -p maos-bench --features kernel_measurement --bin audit_append_harness
```

## Run, one session per condition

```bash
H=target/release/audit_append_harness
for c in answers-1ms answers-2s never-answers refuses name-never-resolves always-409 one-of-two-black-holed; do
  $H compare --baseline "$E36_BASELINE" --spike "$H" --loads steady,backfill --cycle-interval-secs 10 \
     --witness "$c" --out "e37-witness-$c.json"
done
# information only: the cycle with no witness
$H compare --baseline "$E36_BASELINE" --spike "$H" --loads steady,backfill --cycle-interval-secs 10 \
   --out e37-witness-off.json
```

`--witness` applies to the measured arm only. The witness interval is the cycle interval under `steady` (10 s, the
worst case) and 300 s under `backfill` unless `--witness-interval-secs` says otherwise. The loopback witness is a
process of its own (`audit_append_harness witness`); `name-never-resolves` is a transport that never returns.

## Report

Merge the sessions into `docs/testing/e37-witness-paired-run.json`: per load and condition the five paired values and
the median regression of the three measures; from each measured run its `witness` block (posts, state, worker
threads, resident memory, `tlog_checkpoint` note bytes) and, on the steady load, bytes per row after the forced
rotation. Judge bytes per row against the witness-off cycle (at most +2%), and the checkpoint bytes a day against the
closed form of the design, section 13. A failure stops the story for an operator decision.

## Planted reds

The story names a witness call inside the cycle thread and one shared thread for two witnesses. They are applied only
for a plant run; no patch is kept in the tree while the run has not been made, so that it cannot rot unnoticed.
