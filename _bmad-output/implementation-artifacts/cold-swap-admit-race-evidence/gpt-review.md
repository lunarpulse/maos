## Findings

### 1. [P1] Gate the boot helper behind the network feature
- **file_path:** `/home/lunarpulse/dev_ws/crates/maos-bin/src/main.rs`
- **line_start:** 10210
- **line_end:** 10217
- **priority:** 1
- **confidence:** 1.0

`admit_boot_spirit` is unconditional, but its signature and body reference `maos_bin::admission`, which is compiled out without `network` (`crates/maos-bin/src/lib.rs:8-9`). Consequently, the supported `--no-default-features` build cannot resolve these references, including the build exercised by `.github/workflows/discipline.yml:567`. Add `#[cfg(feature = "network")]` to the helper, matching its callers.

### 2. [P1] Serialize boot admission with per-Spirit door commands
- **file_path:** `/home/lunarpulse/dev_ws/crates/maos-bin/src/main.rs`
- **line_start:** 10225
- **line_end:** 10229
- **priority:** 1
- **confidence:** 0.99

Publishing the retained manifest here enables cold swap while the boot incarnation is still `Loaded` and admission is incomplete. The door already serves requests (`main.rs:3641-3721`), its command mutex excludes other door commands but not boot (`operator_door.rs:2655-2671`), and cold swap checks identity/restorability without requiring `Running` (`operator_door.rs:1494-1605`). A cold swap can therefore replace a constructible boot Spirit while the boot thread is preempted between this insertion and its `start`. When boot resumes, `start(old_pid)` fails with `NotLoaded`; the helper then deletes the successor’s record by shared Spirit id (`main.rs:10234-10238`), and the caller aborts the root (`main.rs:6890`, or topology teardown at `:6017-6186`). Previously, the missing record refused this early cold swap before unload. Hold the same per-Spirit command lock through boot admission and rollback.

## Requested analysis

### 1. Record before observable `Running`

**Yes for boot’s own start; not an unconditional global guarantee.**

The normal order is:

- `admission.rs:1270-1271`: await `scheduler.load_obj`.
- `admission.rs:1307`: synchronously invoke `on_loaded`; **no intervening `.await` after successful load returns**.
- `main.rs:10226`: insert the record.
- `admission.rs:1411`: await `scheduler.start`.
- `scheduler_loop.rs:410-415`: transition to `Running`, before awaiting `on_start` at `:430`.

Thus the original Mira test’s normal `await_running` path (`one_daemon_one_door_16_1.rs:175-189`) no longer outruns this insertion.

However, `load_obj` publishes the `Loaded` SCB at `scheduler_loop.rs:384`, then awaits `fire_on_load` at `:403`, **before returning to `on_loaded`**. The door can observe that SCB, and its `start` handler accepts `Loaded` and invokes `scheduler.start` (`operator_door.rs:924-978`). That pre-existing bypass can still produce `Running` before the callback. Separately, the patch newly enables early cold swap after insertion, as finding 2 describes.

### 2. Rollback and incarnation ownership

- Every ordinary returned failure after `on_loaded` reaches the helper’s conditional removal: storage binding (`admission.rs:1323-1326`), security admission (`:1364-1367`), and start (`:1411-1439`).
- `AlreadyLoaded` returns before the callback (`admission.rs:1274-1285`), so its false flag correctly preserves the existing record.
- Both boot arms use the helper (`main.rs:5981`, `:6869`); topology and standalone are separate manifest branches (`:5049`, `:6219`).
- **Preserving another live incarnation is not guaranteed.** The flag proves only that this invocation inserted something; removal does not check pid or record ownership. Concurrent replacement/re-admission can overwrite the entry before boot’s error cleanup removes it. Crash teardown also does not provide boot/door serialization (`crash_detector.rs:89-239`).

These statements concern returned errors, not panic or future cancellation.

### 3. Readers seeing `Loaded` records

The retained-map reader is `BinPrivateOpsImpl::admitted_manifest` (`main.rs:10634-10640`), consumed by cold swap at `operator_door.rs:1500`.

- **Cold swap:** unsafe early access, finding 2.
- **Hot swap/migrator:** write committed text through `record_upgraded_manifest`; they do not consume this early record.
- **Unload/inspect:** operate on scheduler state, not this map.

A manifest existing while `Loaded` is not inherently invalid—the unchanged door-load path intentionally records before its separate start (`main.rs:10525-10537`). The problem is exposing **unfinished boot admission** without shared command serialization.

### 4. AtomicBool, map, and scheduler concurrency

No new lock-order inversion is evident: the map write guard is released before pid fixups, admission, or scheduler operations; neither map guard spans an `.await`.

The local Release/Acquire flag is adequate for tracking whether this callback ran. It does **not** synchronize competing admissions, associate the entry with a pid, or make rollback conditional on continued ownership. The defect is lifecycle serialization, not atomic visibility.

### 5. Spawned-successor residual

The current sequence is `spawned_lifecycle.rs:717-725` (`StartNow`), readiness waiting through `:749`, then manifest recording at `main.rs:10580-10584`.

**It does not reproduce the same missing-record refusal through a subsequent door cold swap:** the originating swap retains both the per-Spirit permit (`operator_door.rs:2657`) and upgrade mutex (`:1428`) until recording finishes. Another mutating command waits or receives `spirit_busy`; inspection does not read this map. The predecessor’s retained entry also remains during replacement.

This residual is pre-existing and does **not independently block this RC**. Installed components lacking retained text (`installed_spirits.rs:90-102`) are likewise separate, unchanged behavior.

## Verdict

- **Counts:** P0 **0**, P1 **2**, P2 **0**.
- **overall_correctness:** incorrect
- **explanation:** The normal boot ordering fixes the reported Mira race, but the patch breaks non-network compilation and permits destructive cold swap against unfinished boot admission.
- **confidence:** 0.99
- **RC:** **NO SHIP**.

Read-only review; no cargo commands, tests, or writes performed.