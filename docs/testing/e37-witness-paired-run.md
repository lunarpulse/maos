# E37 story 37.9 — append latency and disk growth with witnessing on

The rule is E36's, unchanged (`e36-audit-baseline.md`, "paired run"): five counterbalanced pairs per load against the
no-evidence-store build of the same harness, in one session; per measure (append P50, append P99, committed appends per
second) allowed regression max(10%, baseline spread); median paired regression at most 10%, except `backfill`, whose
floors are 30% for append P99 and 15% for committed appends a second (the operator's OD-15 amendment of 2026-12-25,
`e36-audit-baseline.md` section 9.1; `compare` applies it and names the bound in every row); a run that beats the
baseline beyond the allowed bound is no pass.

**Who runs it:** the operator or Main, on the machine of E36 OD-10, after the code is built; never the building agent,
never CI (`contract.measurement.where_it_runs`). Each condition is one `compare` session of 20 runs; the two made so
far took 4 h 19 min and 3 h 53 min. No build, test suite or container build may run on the machine meanwhile.

## Build

```bash
# From a clean checkout. The baseline is the same binary run without --cycle, as in e36-audit-baseline.md section 9.
cargo build --release --locked -p maos-bench --features kernel_measurement --bin audit_append_harness
cp "${CARGO_TARGET_DIR:-target}/release/audit_append_harness" ./harness
```

## Run, one session per condition

```bash
H=./harness
for c in answers-1ms answers-2s never-answers refuses name-never-resolves always-409 one-of-two-black-holed; do
  $H compare --baseline "$H" --spike "$H" --pairs 5 --loads steady,backfill --cycle-interval-secs 10 \
     --dir <run directory on the OD-10 disk> --witness "$c" --out "e37-witness-$c.json"
done
# information only: the cycle with no witness
$H compare --baseline "$H" --spike "$H" --pairs 5 --loads steady,backfill --cycle-interval-secs 10 \
   --dir <run directory on the OD-10 disk> --out e37-witness-off.json
```

After an interruption only, repeat the same command with `--resume on`.

`--witness` applies to the measured arm only. The witness interval is the cycle interval under `steady` (10 s, the
worst case) and 300 s under `backfill` unless `--witness-interval-secs` says otherwise. The loopback witness is a
process of its own (`audit_append_harness witness`); `name-never-resolves` is a transport that never returns.

## Progress

Two of eight sessions are done, which is no verdict. The operator moved the rest to the backlog on 2026-12-31
(`_bmad-output/backlog/tickets.toml`, entry 2), and hold 37.l stands until all eight are done and pass.

2026-12-30, 11:10 to 19:27 UTC, commit `4c3d3a63`, harness sha256 `3136b9de...`, run directory on the Samsung 990 PRO.
The machine was sampled every 30 s (986 samples): no build tool was running in any of them. Reports and run logs:
`docs/testing/e37-witness-runs/`.

Median paired regression; a positive figure is a cost.

| Condition | Load | Append P50 | Append P99 | Committed/s | Tool verdict |
|---|---|---|---|---|---|
| `answers-1ms` | steady | +1.6% | +7.7% | +2.1% | pass |
| `answers-1ms` | backfill | +0.9% | +17.7% | +3.5% | pass |
| off (information) | steady | -5.6% | +5.3% | -6.6% | pass |
| off (information) | backfill | +0.8% | +20.5% | +1.3% | pass |

- **Backfill P99 passes only under the amended 30% floor.** It would fail a 10% rule. The cost is there without a witness
  too, so this run gives no sign that the witness causes it.
- **Bytes per row** after the forced rotation: 613.2 against 613.0 with the cycle and no witness, +0.04% (bound +2%).
- **Witness worker:** one thread; 69 to 79 posts in a steady run, 2 in a backfill run; resident memory 17.8 to 22.0 MB.
- **The machine is noisy.** The baseline spread is 25% to 40% and single pairs range from -26% to +67%, so the medians
  cannot resolve a cost of a few percent.
- **Appends over one second** happen in both arms, in 18 of 20 baseline runs and 18 of 20 cycle runs, and every one began
  in the first six seconds of its run. The stall samples show a thread waiting in `fsync` for the disk
  (`wait_dev_flush`, `folio_wait_bit_common`). The warm-up is 5 s, so a few fall inside the measured window: 4 cycle runs
  and no baseline run here, 2 and none in `e36-audit-baseline.md` section 9.2. Whether the cycle prolongs this start-up
  phase is not known.

- **An unexplained load shared the first session.** Between 11:13 and 13:40 UTC the 1-minute load rose above 8 in eleven
  bursts, up to 25; it stayed below 8 for the rest of that session and below 5 for the whole second one. The logs of the
  other agent sessions show no local build or test in that time, and two git commits, whose hook can rebuild a code graph;
  only one of them falls in a burst. The operator confirmed on 2026-12-31 that other dev containers were working on this
  workstation at the time; the watch could not see their processes, so no burst is matched to one of them. Pairs 0 to 2
  of `answers-1ms` ran wholly or partly in it; no run is dropped. From the next session on the log also records host-wide
  CPU use, disk writes, blocked processes and that hook.

**What the build covers.** The remaining sessions use the same binary, so that all eight compare. The harness measures
log appends beside the evidence cycle and dispatches no task. PR #99 (Epic 43, A2 and A3) adds one small log record to
each task dispatch; that cost is outside this measurement whichever build is used, and no figure here may be quoted for it.

**Machines tried (2026-12-31).** The operator asked to move the run off the workstation, because other dev containers
keep it busy. Two virtual machines on one Xeon E5-2678 v3 server were tried and not used. Their CPU is quiet (steal
0.01%), but not their disk: six identical runs without the cycle (`run --rows 40000`) committed 111 to 641 rows a second
with a P99 of 9 to 366 ms. After about 70 s of sustained synchronous writes the disk stalls for about 30 s; at 10 writes
a second it did not in 8 minutes. The two machines slow down together, so they appear to share the disk. A candidate
machine must pass this repeat test before any session. If the machine changes, all eight conditions are run on the new
one and the two sessions above stay as information.

Not run: `answers-2s`, `never-answers`, `refuses`, `name-never-resolves`, `always-409`, `one-of-two-black-holed`, and the
plant run.

## Report

Merge the sessions into `docs/testing/e37-witness-paired-run.json`: per load and condition the five paired values and
the median regression of the three measures; from each measured run its `witness` block (posts, state, worker
threads, resident memory, `tlog_checkpoint` note bytes) and, on the steady load, bytes per row after the forced
rotation. Judge bytes per row against the witness-off cycle (at most +2%), and the checkpoint bytes a day against the
closed form of the design, section 13. A failure stops the story for an operator decision.

## Planted reds

The story names a witness call inside the cycle thread and one shared thread for two witnesses. They are applied only
for a plant run; no patch is kept in the tree while the run has not been made, so that it cannot rot unnoticed.
