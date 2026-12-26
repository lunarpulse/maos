# Epic 36 audit baseline and append-cost spike record (story 36.0)

Status: **measured; the spike verdict is FAIL, and so is the re-measurement on the real cycle (section 9)** (session of 2026-12-24, commit `98d677e7`, workstation
assumption of OD-10). `steady` passes; `backfill` at the 20 ms window gap fails all three measures
on the paired condition; `backfill@200` (information) stays inside every bound. The machine was
not quiet during the session (section 2), which is why the rule carries a paired condition
(section 6). Every number below was computed by a script from `docs/testing/e36-paired-run.json`
(a copy of `target/e36/paired-run.json`, sha256 `d428871e44ccaa86815809a637a1c480a0ce135ba08c8a9ad57749f48bbccc94`;
its run log is `target/e36/paired-run.runs.jsonl`) and the machine's own tools; a JSON path
accompanies the figures. This is the file named by `contract.yaml` `retention.baseline_record`;
E36-REQ-01, E36-REQ-03 to E36-REQ-05 and E36-REQ-90 point at it.

## 1. What was measured

| Item | Value |
|---|---|
| Harness | `crates/maos-bench/src/bin/audit_append_harness/` (`main.rs`: run, second writer; `compare.rs`: paired driver). Spike mode: `spike.rs`, delivered only as `docs/testing/e36-append-cost-spike.patch` |
| Harness revision | `audit_append_harness` r1 |
| Commit hash of the measured tree | `98d677e78b3ea82415253cc1e1be72d880cea97b` (`git.head`). The driver recorded `git.dirty_files` = 1 at the start of the session and not the file's name; the baseline binary has sha256 `fa15d3f5c2e181029902d81244b69ecb4fc748e14cd649c1c465963aae8084c0` and the spike binary `4ae97fed25b2e1f3738380249f86151765f7f87381b12f5331942f7e11d87d10` (`binaries.*.sha256`) |
| Spike patch digest | sha256 `470687a66bf38d15186fd093a14f2a830bd3389e566cd3ae9d702ff575ecd8e1` (`sha256sum docs/testing/e36-append-cost-spike.patch`; the patch is unchanged since the spike binary was built, and its digest identifies the measured build) |
| Workload | The NFR-Perf-2 workload (`benches/iac_throughput_nfr_perf_2.rs`) on a real file: 4 producers, routed `TaskAssign` frames of one fixed payload size (256-byte goal, `--payload-bytes`), the real `IacBusAdapter` into a real `TransparencyLogAdapter::open(path)` (WAL SQLite file) |
| Length of a run | Until at least 100,000 rows are committed (`--rows`, the PRD floor) and at least 30 s have passed (`--min-secs`, so the 10 s steady spike cycle runs at least three times); a run that reaches `--max-secs` (3600) first, or commits fewer than `--rows`, **fails**. Commits are bound by fsync (`synchronous=FULL`): at 150 commits/s a 100,000-row run takes about 11 minutes, so `--max-secs` defaults to 3600; a smoke on this workstation (busy, btrfs, about 6 ms per fsync) is the reason for the figure |
| Counting rule (E36-REQ-90) | An append is counted only after its database commit. `deliver_typed` reaches `insert_routed_frame_correlated`; the routed write runs in one `BEGIN IMMEDIATE` transaction and returns `Written` only after `transaction.commit()` has returned, and a failed commit panics (the I2 halt) instead of returning. So a returned `Written` is a committed row. At the end of every run the harness counts rows through a fresh connection (the pinned reader still open): `rows after - rows before` must equal committed appends plus the second writer's rows, else the run exits non-zero |
| Latency | Per append, from just before `deliver_typed` to its return (includes the mailbox hand-off); P50, P99, max by nearest rank over all appends of the run |
| Throughput | Committed appends per second (`committed_per_s`) and, as its own metric, delivered frames per second (`delivered_per_s`: frames received by the worker mailboxes) |
| Warm-up | `--warmup-secs 5`, the same on both builds: producers and the second writer run untimed; then the counters restart behind a barrier (an append counts as measured if it started after it) and, on a spike build, the first spike cycle starts with the measured window. Warm-up appends are rows in the database and are counted in the row check, not in the results |
| Interference (every run, both builds, on by default) | A second OS process (the binary re-executing itself as `second-writer`) making one append attempt per 5 s tick (`--second-writer-rate 0.2`) through its own adapter with the adapter's default 5000 ms busy timeout (a missed tick is skipped, never caught up: a catch-up burst starves the producers); a connection holding a read transaction for the whole run (`--wal-reader`), its snapshot taken after one committed page so that it never holds read lock 0 (a run whose reader blocked every checkpoint fails). Only SQLITE_BUSY and SQLITE_LOCKED count as busy; any other error fails the run. Reported inside the measured window: attempts, commits, busy attempts and busy time (`interference.second_writer_window`). **Predeclared:** a run needs at least one attempt per 20 s on average, else it fails; commits are reported and compared between the builds as information. SQLite's lock is not fair between processes, so under four saturating producers the second process is often refused; a starved second process is a property of the Host under saturation, and this record states it with the numbers (section 4) |
| Run directory | `.e36-audit-harness/` in the repository checkout (the checkout's own disk; never `/tmp`, and not `target/`, which may be a symlink to the build disk, which SQLite's NOFOLLOW open also refuses). Each run's database sits in a temporary subdirectory removed at the end; `--dir` changes the place. The harness prints the filesystem and refuses tmpfs unless `--allow-tmpfs on` |
| Bytes per row | After the run, the pinned reader released and `PRAGMA wal_checkpoint(TRUNCATE)`: live bytes per row = (`page_count` − `freelist_count`) × `page_size` over all rows (ADR-072's count). Then a forced rotation through the adapter's own `rotate_through` with a throw-away sealer that calls the production `seal_segment` with a throw-away key (the production manifest type and serializer, real digests, an Ed25519 signature block, no `region`, `host` or predecessor): bytes per row = (live pages used + segment file + manifest) over all rows |

### Pragmas (read by the harness in every run; the same in all 30 runs)

`PRAGMA synchronous` and `secure_delete` are per connection, `journal_mode` is stored in the file.
The adapter sets no pragma of its own except `journal_mode=WAL`, so the harness reads them on a
second connection opened exactly the way `open_with_policy_and_timeout` opens the adapter's (same
flags, same 5000 ms busy timeout, then `journal_mode=WAL`). Spike builds additionally read them on
the adapter's own writer connection through the spike accessor and stop the run if the two differ
(`pragmas.on_adapter_connection` in the JSON).

| Pragma | Effective value |
|---|---|
| `synchronous` | 2 (FULL) (`pragmas.synchronous`, `synchronous_name`) |
| `journal_mode` | `wal` (`pragmas.journal_mode`) |
| `secure_delete` | 0 (`pragmas.secure_delete`) |
| `page_size` | 4096 (`pragmas.page_size`) |
| `wal_autocheckpoint` | 1000 pages (`pragmas.wal_autocheckpoint`) |
| SQLite version | 3.45.0 (`pragmas.sqlite_version`) |

Every spike run also carries `pragmas.on_adapter_connection`, read on the adapter's own writer
connection; its values equal the ones above in all 15 spike runs (the harness stops a run if they differ).

## 2. Machine and toolchain

Source: `machine` in the paired-run JSON (the same in every run) and the commands in the last column.

| Fact | Value | How collected |
|---|---|---|
| CPU | AMD Ryzen 9 7950X 16-Core Processor, 32 logical CPUs | `grep -m1 'model name' /proc/cpuinfo`; `nproc` (`machine.cpu`, `machine.logical_cpus`) |
| Memory | 65,554,076 kiB (about 62.5 GiB) | `grep MemTotal /proc/meminfo` (`machine.mem_total_kib`) |
| Disk (model, interface) | Samsung SSD 990 PRO 1TB, NVMe, not rotational (`ROTA` 0); the run report's `disk_model` is null | `lsblk -d -o NAME,MODEL,ROTA,TRAN` for `nvme1n1` |
| Filesystem and device of the run directory | btrfs on `/dev/nvme1n1p2`, directory `/home/lunarpulse/dev_ws/.e36-audit-harness` | `machine.filesystem`; `lsblk` shows `nvme1n1p2` mounted at `/home/lunarpulse/dev_ws` |
| Kernel | `Linux 7.3.9-2-cachyos #1 SMP PREEMPT_DYNAMIC Wed, 16 Dec 2026 12:40:33 +0000 x86_64` | `uname -srvm`; `machine.kernel` |
| CPU governor | `performance` | `cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor`; `machine.governor` |
| Load during the runs | **Not quiet.** The 1-minute load average at the start and end of the 30 runs (`load_1m`) ranged from 1.55 to 23.57 on 32 logical CPUs; steady baseline runs started at 5.28, 7.13, 15.78, 10.52 and 8.89. Other load shared the machine during the 357-minute session. The five steady baseline runs range from 171 to 103 commits/s and their spread is 37 to 88%; the load average shows the machine, not the harness, moved | `load_1m` of every run in the JSON; the session log `target/e36/paired-run.log` prints the load at each run |
| Toolchain | rustc 1.100.0 (0ef1bc386 2026-11-09), LLVM 23.1.5, host x86_64-unknown-linux-gnu; cargo 1.100.0 (3acc79c0c 2026-11-05); `rust-toolchain.toml` pins channel 1.100.0 | `rustc -Vv`, `cargo -V`, `rust-toolchain.toml` |
| Lock file | sha256 `73b1e68bb7c1f6039e5494eab01182822f72a7be6bc1cbe9b475fe69093068fc` (read on 2026-12-24, after the session, from the working tree) | `sha256sum Cargo.lock` |

## 3. Command lines

Binaries are copied out of the target directory because the spike build overwrites the baseline
build. `T` is the target directory (`${CARGO_TARGET_DIR:-target}`).

```sh
# 0. A clean tree at the measured commit.
git status --porcelain            # must print nothing
mkdir -p target/e36

# 1. Baseline build (release profile, locked lock file).
cargo build --release --locked -p maos-bench --features kernel_measurement --bin audit_append_harness
cp "$T/release/audit_append_harness" target/e36/harness-baseline

# 2. Five baseline runs, one JSON file each (summary lines go to stderr).
for i in 1 2 3 4 5; do
  target/e36/harness-baseline run > target/e36/baseline-run-$i.json
done

# 3. The spike build: apply the patch, build with the feature, reverse the patch.
git apply --check docs/testing/e36-append-cost-spike.patch
git apply docs/testing/e36-append-cost-spike.patch
cargo build --release --locked -p maos-bench --features kernel_measurement --bin audit_append_harness
cp "$T/release/audit_append_harness" target/e36/harness-spike
git apply -R docs/testing/e36-append-cost-spike.patch
git status --porcelain            # must print nothing

# 4. The paired run: steady, backfill (20 ms) and backfill@200 (information), five pairs,
#    alternating builds, fresh databases. Hours long (357 minutes in the recorded session);
#    the recorded JSON is kept as docs/testing/e36-paired-run.json. Every finished run is appended to
#    target/e36/paired-run.runs.jsonl, so an interrupted session continues with --resume on.
#    The table goes to a file by redirection, so the driver's exit status is the command's:
#    0 = no measured load beyond its bound, 1 = a bound failed or a verdict run failed,
#    2 = the harness could not run.
target/e36/harness-baseline compare \
  --baseline target/e36/harness-baseline --spike target/e36/harness-spike \
  --pairs 5 --out target/e36/paired-run.json > target/e36/paired-run.md
echo "compare exit status: $?"
# After an INTERRUPTION only: the same command line plus  --resume on . A session with a failed
# verdict run stays failed and is never retried (start a new session, new --out); a run log
# written for other binaries or flags is refused; a torn last line is recovered.
```

`run` flags (all optional): `--dir`, `--rows 100000`, `--min-secs 30`, `--max-secs 3600`,
`--warmup-secs 5`, `--producers 4`, `--payload-bytes 256`, `--prefill 0`, `--prefill-from <template>`,
`--bytes on|off`, `--second-writer on|off`, `--second-writer-rate 0.2`, `--wal-reader on|off`,
`--allow-tmpfs off`; spike build only: `--spike none|steady|backfill`, `--spike-interval-secs 10`,
`--spike-gap-ms 20`. Every run's JSON records the 1-minute load average at its start and end
(`load_1m`). `prepare-prefill --out <file> --rows N` builds a pre-filled database once.

`compare` flags: `--baseline`, `--spike` (binaries), `--pairs 5`, `--out`, `--loads`
(default `steady,backfill,backfill@200`; `backfill@<ms>` is the same spike code with a window gap of
that many ms), `--resume on`, `--min-commit-rate 100`, `--backfill-prefill N`,
`--spike-interval-secs`; every other flag is handed unchanged to both builds. It prints the git
HEAD and the sha256 of both binaries (and stores them in the JSON), prints one progress line per
run (load average, commits/s, latencies). Positions are counterbalanced: the steady pair
alternates (baseline first on even pairs, last on odd ones); the backfill group (baseline, 20 ms,
200 ms) rotates cyclically per pair, so each scored run takes every position.

The story verdict is printed only when `steady` and `backfill` (20 ms) both ran with at least 5
pairs; any other subset prints `exploratory, no verdict` (its per-load tables still print, and
the exit status is 1 if a measured load is beyond its bound). A failed verdict run ends the
session at once and the session's verdict is FAIL; a failed run of an information-only load
(`backfill@200`) is recorded and the session goes on.

How the backfill load is fed: the backfill spike leafs up to 1,024 rows per gap (51,200 rows/s at
20 ms), so the log must hold more rows than it can consume in the slowest run. The default
prefill is 1.1 x 51,200 rows/s x max(`--rows` / `--min-commit-rate`, `--min-secs`) = 1.1 x 51,200 x
1,000 s, about 56 million rows (about 28 GB at about 500 B per row), sized for a disk that commits
only 100 appends/s; a faster disk simply leaves rows unread. The database is built once
(`prepare-prefill`, in the run directory, reused by name) and every backfill run, baseline included,
starts from a copy of it (`cp --reflink=auto`: instant on btrfs and xfs, a full copy elsewhere, and
the driver warns when reflink is unavailable). Backfill runs skip the bytes-per-row phase
(`--bytes off`), because rotating tens of millions of rows would dominate them; bytes per row come
from the steady runs. `--backfill-prefill` overrides the size.

All backfill variants of a pair share one baseline run (same prefill). Verdict loads are
`steady` and `backfill` (20 ms); `backfill@200` shows what the obvious design lever (a slower
backfill) would cost and **never changes the verdict**.

Bytes per row on its own (for example after a change to the append path): any `run` prints it; the
JSON has `bytes.live_bytes_per_row`, `bytes.after_rotation.bytes_per_row` and
`bytes.disk_bound_inputs`.

```sh
target/e36/harness-baseline run | jq '.bytes'
```

## 4. Baseline results (five runs, no spike)

Source: `loads.steady.baseline_runs[0..4].run` in `docs/testing/e36-paired-run.json`; the five steady
baseline runs are the story's five baseline runs (they ran alternately with the spike runs, in
pairs). Spread = (max − min) / median over the five runs. Each run had `config.rows` 100,000, a
warm-up of 5 s, four producers, a 256-byte payload, the second writer and the pinned reader.

| Run | Committed appends | Elapsed s | Committed/s | Delivered frames/s | P50 µs | P99 µs | Max µs | Second-writer rows |
|---|---|---|---|---|---|---|---|---|
| 1 | 100,003 | 584.6 | 171.1 | 171.1 | 23,045 | 29,782 | 72,509 | 4 |
| 2 | 100,003 | 720.2 | 138.8 | 139.0 | 29,897 | 40,583 | 89,052 | 4 |
| 3 | 100,003 | 816.4 | 122.5 | 122.6 | 33,118 | 47,346 | 359,042 | 18 |
| 4 | 100,003 | 974.7 | 102.6 | 102.8 | 34,755 | 70,784 | 245,776 | 8 |
| 5 | 100,003 | 791.4 | 126.4 | 126.6 | 31,680 | 46,607 | 113,342 | 0 |
| **Median** | 100,003 | 791.4 | 126.4 | 126.6 | 31,680 | 46,607 | 113,342 | 4 |
| **Spread** | 0.0% | 49.3% | 54.2% | 53.9% | 37.0% | 88.0% | 252.8% | n/a |

Allowed regression for the paired comparison = max(10%, spread) per measure (PRD, Regression
bounds). For `steady`: append P50 37.0%, append P99 88.0%, committed throughput 54.2%
(`loads.steady.verdicts[*].allowed`); for `backfill` (its own baseline runs, `loads.backfill.verdicts[*].allowed`):
35.3%, 80.5%, 46.7%. These are wide because the machine was busy (section 2), and the paired condition (section 6) does
not depend on them. The row check of E36-REQ-90 holds in the five runs: rows added to the database
(`rows.after - rows.before`) = counted appends + `rows.second_writer` + `rows.warm_up_committed`
(for run 1, 100,847 = 100,003 + 4 + 840); all 30 runs of the session have `ok` true and no `failures`.

## 5. Bytes per row and the disk bound

Source: `loads.steady.baseline_runs[*].bytes` (the baseline build, no salts, no tree store) and
`loads.steady.spike_runs[*].bytes` (the spike build, which writes `tlog_salt` and tree rows);
backfill runs skip the phase (`bytes` is null).

| Measure | Median of five runs | Notes |
|---|---|---|
| Rows in the database | 100,665 (baseline); 100,659 (spike) | all rows, second writer's and warm-up's included; `bytes.rows` |
| Live bytes per row (pages used − free list, after checkpoint) | 644.0 (baseline); 669.4 (spike) | `bytes.live_bytes_per_row` |
| Bytes per row after forced rotation (live + segment + manifest) | 587.1 (baseline); 612.5 (spike) | `bytes.after_rotation.bytes_per_row` |
| Segment file bytes per sealed row | 561.41 (baseline); 561.46 (spike) | `bytes.disk_bound_inputs.row_bytes_sealed` |
| Manifest bytes per segment (production shape: `seal_segment`, first segment, no region or host) | 816 | `bytes.disk_bound_inputs.manifest_bytes_per_segment` |
| Live bytes left after rotation (one row, registry, free pages excluded) | 2,592,768 (baseline); 5,156,864 (spike, which also holds the tree store and salt tables' pages) | `bytes.disk_bound_inputs.live_bytes_floor_after_rotation` |

The disk bound (`contract.yaml` `retention.disk_bound`, conditional on no hold, no open erasure, key
present, keep set, no rotation blocker, backfill done):

```
total_bytes = rows_per_day * (keep_days + observed_span_days) * (row_bytes + salt_bytes)
              + live_bytes + manifests + tree_store
```

Inputs, with the constants this record supplies (medians of the five steady spike runs, `loads.steady.spike_runs[*].bytes`, because only the spike build writes salts and the tree store):

| Symbol | Meaning | Value |
|---|---|---|
| `row_bytes` | sealed bytes per row (`row_bytes_sealed`) | 561.46 |
| `salt_bytes` | `tlog_salt` bytes per SALTED row: `bytes.disk_bound_inputs.salt_bytes_per_row` (table bytes over the actual `tlog_salt` row count, `salt_rows`; `salt_coverage` reports salted rows over all rows, since a steady cycle leaves later appends unleafed at shutdown); the store counter's design value is 16 + 48 = 64 | 25.12 (`salt_bytes_per_row`; `salt_coverage` 0.9967, `salt_rows` 100,314); the measured value is below the design's 64 |
| `live_bytes` | live file used pages: `live_bytes_floor_after_rotation` plus one rotation window of rows × `live_bytes_per_row` | 5,156,864 + rotation window rows × 669.43 |
| `manifests` | manifest bytes per segment × segments retained | 816 × segments retained |
| `tree_store` | `tlog_node` + `tlog_checkpoint` + `tlog_state` bytes only (`bytes.disk_bound_inputs.tree_store_bytes`; salts are their own term), forever; per salted row in `tree_store_bytes_per_salted_row` (design estimate about 50 KB per million rows for nodes) | 36,864 bytes over 100,314 salted rows = 0.3675 bytes per salted row (about 367 KB per million rows, above the design's estimate of about 50 KB per million rows for nodes; the figure comes from a 100,000-row log, three tables of 36,864 bytes in all) |
| `rows_per_day`, `keep_days`, `observed_span_days` | configuration, not measured | operator input |

Worked example (recomputed 2026-12-25 for the 184-day floor; the 90-day figures it replaces are in the
history of this file): `rows_per_day` = 1,000,000, `keep_days` = 184, `observed_span_days` = `rotate_days` = 30
(`audit_rotate_days` default, ADR-072), so 214 days of sealed rows and 9 segments retained (the formula
counts one more than the whole segments):

- sealed rows and salts: 1,000,000 × 214 × (561.46 + 25.12) = 125,528,120,000 bytes
- live: 5,156,864 + (1,000,000 × 30 rows) × 669.43 = 20,088,056,864 bytes
- manifests: 816 × 9 = 7,344 bytes
- tree store: 0.3675 × 1,000,000 × 214 = 78,645,000 bytes
- **total = 145,694,829,208 bytes, about 145.7 GB** (computed from the rounded constants of the table; `disk_bound_bytes` in `retention_status.rs` returns this figure)

The sealed term dominates. The operator inputs are the three configuration values; the constants are
the ones in the table.

The 10% bytes-per-row bound of the PRD is judged on the baseline against the candidate revision's
bytes per row in the same way, separately from the latency verdict. The spike's bytes per row are
printed by `compare` as information only: salts add bytes by design.

## 6. The append-cost spike (verdict FAIL)

What it is: the design's checkpoint cycle (C-2) driven beside the append path, with a second
writer process and a pinned WAL reader present, recording the effective `synchronous` and
`secure_delete` (section 1) in the same runs. Because its window transaction must run under the
adapter's fair mutex, which production code must not expose, the spike is a patch
(`docs/testing/e36-append-cost-spike.patch`, `git apply --check` clean on this tree): it adds
`TransparencyLogAdapter::e36_spike_with_writer` in `maos-iac`, `spike.rs` and its hooks in the
harness's `main.rs` and the
`sha2` and `ed25519-dalek` dependencies (already in `Cargo.lock`) with their lock entries. The
committed tree contains no spike code, feature or `cfg`, so `cargo fmt --all` and `--all-features`
builds are unaffected.
A plain second connection was rejected as the writer: SQLite's busy back-off would measure
something the design does not do.

Per window (up to 1,024 rows, at most one per 20 ms): read raw rows on a separate read connection
outside any lock; compute, per row, the two hashes of contract.yaml v1.4.1 `leaf_and_tree` (the
salted commitment `pc` over the salt, the six committed columns and the payload, then the leaf over
the clear fields and `pc`, in the contract's typed-value encoding; the check vector is asserted at
spike start), the aligned 1,024-leaf subtree roots and the frontier; then ONE write transaction under the fair mutex
that re-reads `tlog_state` and the overlapping `tlog_op` rows and writes `tlog_salt` rows,
`tlog_node` rows and the `tlog_state` update (discard and redo, three attempts a tick). At the end
of a cycle: an Ed25519-signed note, then one transaction under the mutex inserts the
`tlog_checkpoint` row and sets `tlog_state.signed_*`, then the signer file is written in the run
directory (temporary file, fsync, rename, fsync of the directory). Mutex wait and transaction time
are timestamped separately for windows and checkpoints; the signer file has its own timer.

| Load | Definition |
|---|---|
| `steady` | A cycle every 10 s (`audit_checkpoint_interval_secs` minimum), the first at the start of the measured window, each catching up to the target id it captured at its start |
| `backfill` | Windows back to back at the 20 ms cadence for the whole run over a log pre-filled with `--backfill-prefill` rows so it never runs dry; an intermediate head every 100 windows (contract `intermediate_heads`) |
| `backfill@200` | The same code with a 200 ms gap (`--spike-gap-ms 200`): information for the operator if the 20 ms cadence fails the bound, never part of the verdict |

Every spike run prints windows committed, rows leafed, mutex wait, window transaction time,
checkpoint transaction time, signer-file time, checkpoints and discarded windows (`interference.spike`
in this session's JSON; the tool's own "Spike work" table looks under `spike`, so it printed NaN, and the medians below were computed from `interference.spike` instead). A run with zero windows, a steady run with
no checkpoint (or a backfill run of 100 or more windows with none), or a backfill run that caught
up with the log is an error and fails the comparison.

### Rule and verdict

All loads are reported. **The story's rule applies to BOTH `steady` and `backfill` (20 ms gap): each
must pass, with at least 5 pairs.** `backfill@200` is reported as information and never changes the
verdict; a subset of loads or fewer pairs prints `exploratory, no verdict`. For each load and for each of append P50, append P99 and committed throughput: median of the
five baseline runs, median of the five spike runs, the baseline's run-to-run spread, allowed
regression = max(10%, spread); the measure passes if the spike's median is no worse than the
baseline's by more than the allowed regression. Two conditions were added before the recorded
session, both stricter: the median of the five per-pair regressions must be at most 10% (runs of a pair
are neighbours in time, so drift of the machine cancels), and a spike that beats the baseline beyond
the allowed regression is no pass, because the baseline then pays a cost the spike does not. The rule is deliberately conservative: any measure
failing fails the load, any load failing fails the spike, and any failed run fails the comparison
(positions are counterbalanced: steady alternates, the backfill group rotates cyclically; each run uses a fresh database; a failed verdict run ends the session as FAIL and is never retried).
A failed spike stops 36.2A, 36.2B, 36.2B2 and 36.2D for an operator decision and design revision;
it does not adopt per-window salts or give up per-row shredding silently.

The table is the one `compare` printed (`target/e36/paired-run.md`), from `loads.<load>.verdicts[*]`
of `docs/testing/e36-paired-run.json` (the run log is `target/e36/paired-run.runs.jsonl`). Five
pairs per load; the baseline of `backfill` and `backfill@200` is the same five backfill baseline runs.

| Load | Measure | Baseline median | Spike median | Baseline spread | Allowed | Regression | Paired regression | Verdict |
|---|---|---|---|---|---|---|---|---|
| steady | append P50 (ns) | 31,680,375 | 31,496,660 | 37.0% | 37.0% | -0.6% | -3.6% | pass |
| steady | append P99 (ns) | 46,607,028 | 42,112,192 | 88.0% | 88.0% | -9.6% | -4.9% | pass |
| steady | committed appends/s | 126 | 130 | 54.2% | 54.2% | -2.5% | -5.8% | pass |
| backfill (20 ms) | append P50 (ns) | 32,511,767 | 41,212,072 | 35.3% | 35.3% | +26.8% | +24.1% | **FAIL** |
| backfill (20 ms) | append P99 (ns) | 43,896,365 | 57,805,606 | 80.5% | 80.5% | +31.7% | +41.0% | **FAIL** |
| backfill (20 ms) | committed appends/s | 127 | 98 | 46.7% | 46.7% | +22.7% | +20.0% | **FAIL** |
| backfill@200 (information) | append P50 (ns) | 32,511,767 | 33,207,529 | 35.3% | 35.3% | +2.1% | -1.0% | within bound |
| backfill@200 (information) | append P99 (ns) | 43,896,365 | 51,941,521 | 80.5% | 80.5% | +18.3% | +6.9% | within bound |
| backfill@200 (information) | committed appends/s | 127 | 118 | 46.7% | 46.7% | +7.0% | +1.7% | within bound |

Reading the table. `steady` passes, and the spike is slightly better than the baseline on every
measure, which is noise on a busy machine (no measure is better than the baseline beyond its allowed
bound). `backfill` fails because the median of the five per-pair regressions is above the 10% limit
on all three measures (+24.1%, +41.0%, +20.0%). The plain rule alone (median against median, bound
max(10%, spread)) would have passed `backfill` at 20 ms: its regressions of +26.8%, +31.7% and
+22.7% are inside the allowed 35.3%, 80.5% and 46.7%, because the baseline's spread over the five
runs was 33 to 88% (the machine was not quiet, section 2). The paired condition, added before the
session, decides: the two runs of a pair are neighbours in time, so the machine's drift cancels
inside a pair, and what is left is the spike's own cost, which at the 20 ms cadence is 20% to 41%.
`backfill@200` stays inside every bound of the same rule, plain and paired.

Spike work done, medians of the five spike runs of each load, from `loads.<load>.spike_runs[*].interference.spike`
(times in ms; each counter's median is taken separately):

| Load | Windows committed | Rows leafed | Checkpoints | Mutex wait | Window txn | Checkpoint txn | Signer file |
|---|---|---|---|---|---|---|---|
| steady | 155 | 100,314 | 78 | 6,879 | 1,229 | 613 | 1,465 |
| backfill (20 ms) | 24,493 | 25,080,832 | 244 | 717,647 | 206,822 | 2,011 | 5,405 |
| backfill@200 | 4,251 | 4,353,024 | 42 | 123,320 | 36,218 | 354 | 1,006 |

No window was discarded in any run (`windows_discarded` 0). At 20 ms the spike committed 24,493
windows in the median run against 4,251 at 200 ms: a window holds at most 1,024 rows, so the 20 ms
cadence leafed 25 million rows and its window transactions took 207 s in total. Spike bytes per row (information, steady runs; salts add bytes by design): live 669.4
against 644.0 for the baseline (+3.9%), after forced rotation 612.5 against 587.1 (+4.3%), both
inside the PRD's 10%.

**Verdict: FAIL** (`verdict` and `pass` false in the JSON; five pairs, both verdict loads ran).
`steady` passes; `backfill` at the 20 ms gap fails append P50, append P99 and committed throughput.

What the FAIL means. The story's rule stops 36.2A, 36.2B, 36.2B2 and 36.2D for an operator decision
and a design revision; none of them starts on this result, and per-row shredding is not given up
silently nor are per-window salts adopted. The information load says where the lever is: the same
spike code with a 200 ms window gap costs +2.1%, +18.3% and +7.0% (medians) and -1.0%, +6.9% and
+1.7% (paired), inside every bound, at one tenth of the leafing rate (at most 5,120 rows/s against
51,200 rows/s). That measurement never changes the verdict; it informs the decision and is
no ruling.

Second writer, inside the measured window (medians of the five runs of each build, from
`interference.second_writer_window`; busy time is the time spent waiting on SQLITE_BUSY):

| Load | Baseline attempts | Spike attempts | Baseline commits | Spike commits | Baseline busy ms | Spike busy ms |
|---|---|---|---|---|---|---|
| steady | 79 | 77 | 4 | 3 | 360,408 | 375,477 |
| backfill | 83 | 111 | 8 | 13 | 375,345 | 460,476 |
| backfill@200 | 83 | 89 | 8 | 10 | 375,345 | 400,473 |

Under four saturating producers the second process is refused most of the time on both builds
(commits are 3 to 13 of 77 to 111 attempts); the spike does not change that materially, and the
predeclaration of section 1 (at least one attempt per 20 s) holds: 77 to 111 attempts in runs of
roughly 585 to 1,060 s.

### Two earlier sessions, and why neither counts

Both ran on 2026-12-24 with a fault in this harness, and neither gives a verdict.

1. Commit `e64c3037`, second writer at 20 attempts/s: stopped after 9 of 25 runs because the backfill
   baseline (78 commits/s) was slower than the spike it was compared with (125 to 140). The second
   writer committed 23,762 rows in that run and 60 to 264 in the others, and was taken for the
   cause. That was wrong: it was a symptom of the fault below.
2. Commit `2faac157`, second writer at one attempt per 5 s: 25 of 25 runs, and the tool printed
   "pass". The verdict is rejected. The backfill spike had 39% MORE throughput than its baseline (96
   against 69 commits/s), which work added on top of the same appends cannot do.

The fault: on a pre-filled log the baseline's pinned reader took its snapshot while the WAL was
empty. Such a reader holds SQLite's read lock 0, and then the automatic checkpoint after each commit
sorts the whole WAL index before it finds the lock taken and gives up (`walCheckpoint` in SQLite 3.45.0
builds its iterator first). The cost grows with the WAL. The spike build creates its own tables
first, so its reader pinned a WAL frame and it never paid. Both builds now commit one page before the
reader pins, a run fails if its reader blocked every checkpoint, and two short baseline runs over the
56,320,000-row log then gave 170 and 166 commits/s against 175 and 165 on an empty one.

The rule was made stricter before the next session (section above): the median per-pair regression
must be at most 10%, and a spike that beats its baseline beyond the bound is no pass.

Two facts about the Host stand on their own. A long read that starts when the log is fully
checkpointed (an export, an open shell query) slows every commit more and more until it ends. A second process
that writes without pause for more than 5 s halts the Host (the I2 panic after the busy timeout).

### Where the spike departs from the design's cycle

- The leaf is the frozen v1.4.1 encoding (two hashes per row, typed values); the salt is stored in
  `tlog_salt` but no `tlog_shred` row is written.
- The raw reader is a read-only connection of the harness, not the `maos-iac` raw reader; no
  sealed segment is read (the log is live-only during a run).
- `mutation_epoch` and `registry_generation` stay 0 and `tlog_op` is empty, so the commit guard runs
  its three reads but never discards; the redo path costs nothing here and is not exercised.
- Salts come from `/dev/urandom`; stored-salt reuse for rows leafed but not yet signed is not
  exercised (no row is leafed twice).
- No gap leaves (backfill reasons 1 and 2), no receipts, no `tlog_shred`, no cycle `flock` (none of
  these is on the append path's cost).
- The checkpoint note is synthetic and signed with one Ed25519 key (threshold 1), not the frozen
  note; the signer file carries a small JSON body, not the C-11 fields and checksum.
- Backfill's 51,200 rows/s comes from the 20 ms window cadence alone; no further rate limiter.

## 7. Reproducing the baseline in minutes

1. Quiet machine, clean tree at the commit above, same disk for the repository.
2. Section 3 step 1 (one build), then five `run`s with `run > target/e36/baseline-run-$i.json`; each takes `rows / commits-per-second` (see section 1 for the fsync caveat).
3. Compare each run with the record: committed/s, P50 and P99 inside the recorded spread
   (the paired run is the arbiter, absolute numbers only inform on a different machine).

```sh
python3 - <<'PY'
import json, statistics as st
runs = [r["run"] for r in json.load(open("docs/testing/e36-paired-run.json"))["loads"]["steady"]["baseline_runs"]]
for key in ("committed_per_s", "delivered_per_s", "p50_ns", "p99_ns"):
    v = [r[key] for r in runs]; m = st.median(v)
    print(f"{key:16} median {m:14.1f}  spread {(max(v) - min(v)) / m:6.1%}")
PY
```

## 8. Known gaps and open items

- The machine was not quiet (section 2); absolute numbers inform only. The paired condition, not the
  absolute baseline, decides the verdict; a rerun on a quiet machine is not part of this record.
- The driver recorded one dirty file at the start of the session and not its name; the measured
  binaries are identified by their sha256 (section 1).
- The tool's "Spike work" table printed NaN for this session because the counters sit under
  `interference.spike` in the run reports; section 6 gives the medians read from there. The patch
  file is not altered, because its digest identifies the measured build.
- The run report's `disk_model` is null; the disk model in section 2 comes from `lsblk`.
- The baseline runs of the steady load were interleaved with the spike runs, not run as a separate
  block of five; their commit rate fell from 171 to 103 per second as the machine got busier.
- Operator decision on the FAIL (section 6), 2026-12-24: OD-15 A: backfill windows start at least 200 ms after the previous window ended (17M rows about an hour, 56M about four hours); steady catch-up stays 20 ms; the figures hold for the measured machine and load only; 36.2-D re-measures on the real implementation with the committed rule and a failure there stops that story.
- If `cargo fmt` rewraps the harness, regenerate the patch from the formatted tree:
  `git apply docs/testing/e36-append-cost-spike.patch; git add -N crates/maos-bench/src/bin/audit_append_harness/spike.rs; cargo fmt -p maos-bench -p maos-iac; git diff -- Cargo.lock crates/maos-bench/Cargo.toml crates/maos-bench/src/bin/audit_append_harness/main.rs crates/maos-bench/src/bin/audit_append_harness/spike.rs crates/maos-iac/src/adapter/transparency_log.rs > docs/testing/e36-append-cost-spike.patch; git apply -R docs/testing/e36-append-cost-spike.patch` (run with the harness already committed, so the diff holds only the patch).

## 9. Re-measurement on the real cycle (story 36.2-D, load definition)

Status: **measured: FAIL on both loads** (2026-12-25, commit `5af52a76`, harness sha256 `05e95b70...`, five pairs of each load,
09:55 to 15:10 UTC, no build of this session running). Report: `docs/testing/e36-paired-run-real-cycle.json`. Under OD-15
story 36.2-D stops for an operator decision.

| Load | Measure | Baseline median | Cycle median | Baseline spread | Regression | Median paired | Verdict |
|---|---|---|---|---|---|---|---|
| steady | append P50 | 33.4 ms | 31.9 ms | 35.4% | -4.6% | -2.5% | pass |
| steady | append P99 | 63.9 ms | 69.6 ms | 63.9% | +8.9% | +24.5% | FAIL |
| steady | committed/s | 112 | 114 | 61.4% | -2.0% | +16.8% | FAIL |
| backfill | append P50 | 32.8 ms | 34.4 ms | 3.5% | +4.7% | +4.7% | pass |
| backfill | append P99 | 69.0 ms | 83.9 ms | 11.2% | +21.6% | +16.3% | FAIL |
| backfill | committed/s | 111 | 104 | 10.4% | +6.2% | +12.3% | FAIL |

What the figures do and do not show. **Backfill:** P99 is above the 10% bound in every one of the five pairs (+14.8, +21.6,
+16.3, +15.7, +27.5%), so this is not noise. **Steady:** the pairs scatter from -6.8% to +102.6% with a 64% baseline spread;
the rule fails, but this machine cannot resolve the steady effect.

**Unexplained stall.** In `steady/1/steady` one append took 213.7 s and the run 1,528 s against about 930 s. The second writer
process committed 76 rows in that run against about 10 elsewhere, so the database stayed writable while the measured process
was stuck, and the 1-minute load rose from 26 to 350. Whether the cycle, the harness or the machine caused it is not known.

**Aborted run, 2026-12-25 06:01 to 06:43 UTC (commit `7b8376a8`, harness sha256 `e5a0bf7e...`).** It was
started while compiler jobs of other stories ran on the same machine, against the rule above, and was
stopped after the first of ten pairs. It gives no verdict and none of its runs is reused. The pair is
kept here because it was unfavourable, and the repeat must not look like a chosen result:

| Run | Commits/s | P50 | P99 | 1-minute load, start to end |
|---|---|---|---|---|
| steady/0/baseline | 156 | 24.3 ms | 46.2 ms | 19.68 to 20.28 |
| steady/0/steady | 103 | 34.2 ms | 73.6 ms | 20.28 to 27.02 |

Whether the difference is the cycle or the builds cannot be told from this pair. The repeat runs the
full five pairs of both loads, and its verdict stands whichever way it falls. A failure stops the story for an operator decision; the next lever is a larger
backfill gap, never the 20 ms.

What changed in the load definition, and nothing else:

| Item | Spike (section 6) | Real cycle (this section) |
|---|---|---|
| What runs beside the producers | the patched spike code, `--spike steady\|backfill` | the cycle task `maos serve` runs (`TransparencyLogAdapter::run_checkpoint_loop`), started by the committed harness with `--cycle steady\|backfill` over the Host's own signer (a fixed test seed): activation, the raw reader over sealed segments and the live log, one transaction per window under the fair mutex, heads, the backfill receipt and the signer file |
| Binaries of a pair | a baseline build and a patched build | any build of the harness without `--cycle` (the baseline: no evidence store) and the committed harness with it; both may be the same binary |
| `steady` | a cycle every 10 s | the same: `--cycle steady --cycle-interval-secs 10` (the production default is 60 s, so the measured load is the heavier one); the log starts empty, so every window is steady, and the production steady gap (20 ms start to start) and the backlog rule (a backlog of more than 16 windows paces by the backfill gap) apply |
| `backfill` | windows at a 20 ms gap, informational variants `backfill@<ms>` | windows at the production backfill gap, 200 ms after the end of the previous window; no variant: the gap is a constant of the cycle code and no flag changes it. The log is pre-filled by the harness's formula (`--backfill-prefill`, default 1.1 x 5,120 rows/s x the slowest run, about 6 million rows) and the cycle backfills it while the producers append |
| Interference | a second writer process and a pinned WAL reader | unchanged |
| Rule | five pairs, counterbalanced, allowed regression max(10%, baseline spread) per measure, median paired regression at most 10%, no pass beyond the bound in the other direction | unchanged |
| Report of the cycle | `spike` object (windows, mutex wait, transaction times) | `cycle` object: `windows`, `rows_leafed`, `checkpoints`, `backfill_done`, `leafed_through_id`, `backfill_target_id`, `receipts`, `failed_rows` (a run with a `checkpoint.failed` row fails the row-count check) |

Commands (replace the build steps of section 3 step 3: no patch is applied):

```sh
cargo build --release -p maos-bench --features kernel_measurement --bin audit_append_harness
cp target/release/audit_append_harness target/e36/harness-real
# baseline: the same binary, run without --cycle
target/e36/harness-real compare \
  --baseline target/e36/harness-real --spike target/e36/harness-real \
  --pairs 5 --loads steady,backfill --cycle-interval-secs 10 \
  --dir /mnt/build/e36-run --out docs/testing/e36-paired-run-real-cycle.json
```

Also recorded with the report: resident memory of the cycle process while it backfills (the
window holds up to 1,024 rows with no bound by bytes in the contract; the committed reader stops a
window at 32 MiB of payload, `WINDOW_BYTES_CAP`, and the measurement says whether that figure is
needed), the interval and the catch-up gap the run used, and the bytes per row including
checkpoint data against the disk bound of section 5.

### 9.1 Operator rulings on the cost failure (2026-12-25, OD-15 amendment)

The one-time backfill has bounds of its own: **append P99 at most +30%** and **committed appends a
second at most 15% lower** while the Host backfills. Append P50 of `backfill` and every measure of
`steady` keep 10%. `steady` is re-measured on this machine with ten pairs and the stall watch on (the
watch is always on in the committed harness: every append of 1 s or more is logged with the machine's
load and pressure). The committed `compare` applies the floor per load and measure (`floor_for`: 30%
for `backfill` P99, 15% for `backfill` throughput, 10% for the rest), holds the median per-pair
regression to the same floor, and names the bound in every table row and in the JSON (`bound`, `floor`).

Run 2 against the new bounds. Its run log is kept beside the report
(`docs/testing/e36-paired-run-real-cycle.runs.jsonl`), and `compare --resume on` over a copy of it, with no new run, judges:
`backfill` **pass** (P50 +4.7%; P99 +21.6% and +16.3% paired against 30%; committed/s +6.2% and +12.3% paired against 15%),
`steady` **fail** (P99 +24.5% paired, committed/s +16.8% paired, against 10%, with a 64% baseline spread). `steady` is
re-measured with ten pairs.

### 9.2 Steady re-measured with ten pairs: pass

2026-12-26 00:14 to 04:43 UTC, commit `117d3843`, harness sha256 `27c65448...`, no build of this session running. Report
`docs/testing/e36-paired-run-steady-10.json`, run log beside it (`.runs.jsonl`). One load was run, so the tool prints
"exploratory, no verdict" overall; the `steady` row is judged by the unchanged 10% rule.

| Measure | Baseline median | Cycle median | Baseline spread | Regression | Median paired | Verdict |
|---|---|---|---|---|---|---|
| append P50 | 32.5 ms | 32.5 ms | 36.0% | -0.1% | +0.0% | pass |
| append P99 | 65.7 ms | 67.9 ms | 64.8% | +3.3% | +1.9% | pass |
| committed/s | 121 | 121 | 52.6% | +0.2% | +0.8% | pass |

**What the medians hide.** The machine has a fast and a slow state (baseline P99 27 to 42 ms against 62 to 70 ms). In the
three pairs whose baseline ran in the fast state the cycle run's P99 was higher by 95%, 55% and 70%; in the other seven it
differed by -2% to +4%. The same happened in the one fast pair of the five-pair run (+103%). Picking pairs by the baseline's
speed biases the comparison, so this is not a measured effect; it is not excluded either. A Host on a fast disk may pay
more than the median says.

**Stalls.** Two appends of 20 runs x 100,000 took over 1 s (1.79 s and 1.67 s, both in cycle runs); the 213 s stall of
section 9 did not recur and its cause stays unknown. The adapter mutex was held per window write for 8.4 ms at P50 and
17 ms at P99 (first cycle run).
