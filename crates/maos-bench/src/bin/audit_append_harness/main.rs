#![forbid(unsafe_code)]

//! Story 36.0 — the file-backed audit-append harness (E36-REQ-01, E36-REQ-90).
//!
//! The NFR-Perf-2 workload (`benches/iac_throughput_nfr_perf_2.rs`) moved onto a real
//! file-backed WAL `TransparencyLogAdapter`: `--producers` tasks deliver routed `TaskAssign`
//! frames of one fixed size through the real `IacBusAdapter`. An append is counted only after
//! its database commit, and the count is cross-checked against the rows in the database.
//!
//! Subcommands:
//! * `run`            one measured run; human summary on stderr, one JSON line on stdout.
//! * `compare`        the paired driver (`compare.rs`): alternates two builds of this binary.
//! * `prepare-prefill` build a pre-filled database once (`compare` copies it per run).
//! * `second-writer`  internal: the re-executed interference writer process.
//! * `witness`        internal: the loopback witness of `--witness` (story 37.9).
//!
//! Every run carries interference unless switched off: a second OS process writing rows at a
//! fixed rate through its own adapter, and a connection pinning a WAL read transaction.

mod compare;
mod stall;
mod witness;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_domain::frame::{
    FrameAddress, FramePayload, IacFrame, PosturePreferences, TaskAssignPayload,
};
use maos_domain::invariants::i1::IntentClass;
use maos_domain::invariants::i13::IntentLineage;
use maos_domain::invariants::i3::FrameOrigin;
use maos_kernel_core::iac::transparency_log::{
    RotationOutcome, SealedSegment, SegmentSealRequest, SegmentSealer,
};
use maos_kernel_core::iac::{
    AuditError, FrameKind as TlKind, FrameRowWrite, IacBusAdapter, Mailbox, TransparencyLogAdapter,
};
use maos_spirit_abi::identity::{FrameKind, SpiritId};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};

/// `rows` of the PRD floor: a baseline run appends at least this many rows.
const MIN_ROWS_DEFAULT: u64 = 100_000;
/// The adapter's own default: the second writer waits for the lock like a real CLI process.
const SECOND_WRITER_BUSY_TIMEOUT_MS: u64 = 5_000;
/// Predeclared floor of the interference: one attempt per this many seconds on average.
const SECOND_WRITER_MAX_GAP_SECS: f64 = 20.0;

// ── flags ────────────────────────────────────────────────────────────────────

/// `--key value` / `--key=value` flags. Every read removes the key, so `finish` can refuse
/// whatever nobody asked for.
pub struct Args(pub BTreeMap<String, String>);

impl Args {
    pub fn parse(mut raw: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut map = BTreeMap::new();
        while let Some(flag) = raw.next() {
            let key = flag
                .strip_prefix("--")
                .ok_or_else(|| format!("expected a --flag, got {flag:?}"))?;
            let (key, value) = match key.split_once('=') {
                Some((key, value)) => (key.to_string(), value.to_string()),
                None => {
                    let value = raw.next().ok_or_else(|| format!("--{key} needs a value"))?;
                    (key.to_string(), value)
                }
            };
            map.insert(key, value);
        }
        Ok(Self(map))
    }

    pub fn take<T: std::str::FromStr>(&mut self, key: &str, default: T) -> Result<T, String> {
        match self.0.remove(key) {
            None => Ok(default),
            Some(value) => value
                .parse()
                .map_err(|_| format!("--{key}: cannot parse {value:?}")),
        }
    }

    pub fn take_opt(&mut self, key: &str) -> Option<String> {
        self.0.remove(key)
    }

    pub fn take_switch(&mut self, key: &str, default: bool) -> Result<bool, String> {
        match self.0.remove(key).as_deref() {
            None => Ok(default),
            Some("on" | "true" | "1") => Ok(true),
            Some("off" | "false" | "0") => Ok(false),
            Some(other) => Err(format!("--{key}: expected on or off, got {other:?}")),
        }
    }

    pub fn finish(self) -> Result<(), String> {
        match self.0.keys().next() {
            Some(key) => Err(format!("unknown flag --{key}")),
            None => Ok(()),
        }
    }
}

struct Cfg {
    dir: Option<PathBuf>,
    rows: u64,
    min_secs: f64,
    max_secs: f64,
    warmup_secs: f64,
    producers: usize,
    payload_bytes: usize,
    prefill: u64,
    prefill_from: Option<PathBuf>,
    bytes: bool,
    second_writer: bool,
    second_rate: f64,
    wal_reader: bool,
    allow_tmpfs: bool,
    /// `steady` or `backfill`: run the real checkpoint cycle task of the Host (story 36.2-D) through
    /// the adapter at the production constants. Absent: the baseline, no evidence store.
    cycle: Option<String>,
    /// The signing interval of the cycle task (the heavier 10 s load of the spike by default).
    cycle_interval_secs: u64,
    /// Story 37.9: one of `witness::CONDITIONS`, only with `cycle`.
    witness: Option<String>,
    /// Absent: the cycle interval for `steady`, the production 300 s for `backfill`.
    witness_interval_secs: u64,
}

impl Cfg {
    fn parse(mut args: Args) -> Result<Self, String> {
        let cfg = Self {
            dir: args.take_opt("dir").map(PathBuf::from),
            rows: args.take("rows", MIN_ROWS_DEFAULT)?,
            min_secs: args.take("min-secs", 30.0)?,
            max_secs: args.take("max-secs", 3600.0)?,
            warmup_secs: args.take("warmup-secs", 5.0)?,
            producers: args.take("producers", 4)?,
            payload_bytes: args.take("payload-bytes", 256)?,
            prefill: args.take("prefill", 0)?,
            prefill_from: args.take_opt("prefill-from").map(PathBuf::from),
            bytes: args.take_switch("bytes", true)?,
            second_writer: args.take_switch("second-writer", true)?,
            // Rare on purpose. SQLite's lock is not fair between processes, so how many attempts of
            // a busy second writer get through depends on the build and on chance. One attempt per
            // 5 s touches under 1% of the appends either way: it cannot decide a comparison.
            second_rate: args.take("second-writer-rate", 0.2)?,
            wal_reader: args.take_switch("wal-reader", true)?,
            allow_tmpfs: args.take_switch("allow-tmpfs", false)?,
            cycle: args.take_opt("cycle"),
            cycle_interval_secs: args.take("cycle-interval-secs", 10)?,
            witness: args.take_opt("witness"),
            witness_interval_secs: args.take("witness-interval-secs", 0)?,
        };
        args.finish()?;
        if cfg.witness.is_some() && cfg.cycle.is_none() {
            return Err("--witness needs --cycle: a witness cosigns the cycle's heads".into());
        }
        if let Some(load) = &cfg.cycle {
            if load != "steady" && load != "backfill" {
                return Err(format!(
                    "--cycle: expected steady or backfill, got {load:?}"
                ));
            }
            if (load == "backfill") != (cfg.prefill > 0 || cfg.prefill_from.is_some()) {
                return Err(
                    "--cycle backfill needs a pre-filled log (--prefill or --prefill-from) and --cycle steady needs none"
                        .into(),
                );
            }
        }
        if cfg.producers == 0 || cfg.rows == 0 || cfg.second_rate <= 0.0 {
            return Err("--producers, --rows and --second-writer-rate must be positive".into());
        }
        Ok(cfg)
    }

    fn mode(&self) -> String {
        match &self.cycle {
            None => "baseline".into(),
            Some(load) => format!("cycle-{load}"),
        }
    }
}

// ── the workload ─────────────────────────────────────────────────────────────

fn make_frame(seq: u64, worker: usize, pad: &str) -> IacFrame {
    let mut frame_id = [0u8; 16];
    frame_id[0..8].copy_from_slice(&seq.to_le_bytes());
    frame_id[8..16].copy_from_slice(&(worker as u64).to_le_bytes());
    IacFrame {
        frame_id,
        timestamp_ns: 0,
        logical_clock: seq,
        from: FrameAddress {
            spirit_id: SpiritId::from("orchestrator"),
            host_id: None,
            role: None,
        },
        to: std::iter::once(FrameAddress {
            spirit_id: SpiritId::from(format!("worker-{worker}").as_str()),
            host_id: None,
            role: None,
        })
        .collect(),
        kind: FrameKind::TaskAssign,
        intent: IntentClass::Standard,
        payload: FramePayload::TaskAssign(TaskAssignPayload {
            // A fixed-width goal: every frame has the same payload size.
            goal: format!("{seq:012}{pad}"),
            scope: vec![],
            success_criteria: "ok".into(),
            posture_preferences: PosturePreferences::default(),
            prior_distillate_ref: None,
        }),
        auto_marker: FrameOrigin::HumanAuthored,
        consent_envelope: None,
        intent_lineage: IntentLineage::default(),
    }
}

/// Rows written straight into the table before the run (the backfill spike's pre-filled log;
/// applied equally to both sides of a pair). Same columns as the adapter's own insert.
fn prefill(db: &Path, rows: u64, payload_bytes: usize) -> Result<(), String> {
    const BATCH: u64 = 500_000;
    let mut conn = open_like_adapter(db)?;
    let payload = vec![b'p'; payload_bytes];
    let mut next = 0u64;
    while next < rows {
        let end = (next + BATCH).min(rows);
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        {
            let mut insert = tx
                .prepare_cached(
                    "INSERT INTO transparency_log (frame_id, timestamp_ns, spirit_pid, from_spirit_id,
                     to_spirit_id, boot_nonce, capability_token, kind, intent, correlation_id,
                     payload_redacted, origin) VALUES (?1, ?2, 0, 'orchestrator', 'worker-0', 0, NULL,
                     0, 'iac.frame.task_assign', NULL, ?3, 0)",
                )
                .map_err(|e| e.to_string())?;
            for n in next..end {
                let mut id = [0xFFu8; 16];
                id[8..].copy_from_slice(&n.to_be_bytes());
                insert
                    .execute(rusqlite::params![&id[..], n as i64, &payload[..]])
                    .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        next = end;
        if rows > 2 * BATCH && next.is_multiple_of(10 * BATCH) {
            eprintln!("prefill: {next} of {rows} rows");
        }
    }
    Ok(())
}

/// `prepare-prefill`: build a pre-filled database once; `run --prefill-from` starts every run
/// from a copy of it, so the prefill is neither paid nor different per run.
fn cmd_prepare_prefill(mut args: Args) -> Result<(), String> {
    let out = PathBuf::from(args.take_opt("out").ok_or("--out is required")?);
    let rows: u64 = args.take("rows", 0)?;
    let payload_bytes: usize = args.take("payload-bytes", 256)?;
    args.finish()?;
    for suffix in ["", "-wal", "-shm"] {
        let mut name = out.clone().into_os_string();
        name.push(suffix);
        let _ = std::fs::remove_file(name);
    }
    drop(TransparencyLogAdapter::open(&out, 1).map_err(|e| format!("open: {e:?}"))?);
    prefill(&out, rows, payload_bytes)?;
    let counted = count_rows(&out)?;
    if counted != rows {
        return Err(format!("prefill holds {counted} rows, wanted {rows}"));
    }
    // Last, and read-write: checkpoint(TRUNCATE), then the last connection closing removes the
    // -wal and -shm files, so the file alone holds every row.
    live_bytes(&out)?;
    println!(
        "{}",
        json!({ "out": out.display().to_string(), "rows": rows })
    );
    Ok(())
}

/// A copy of the template, as a reflink where the filesystem has them.
fn copy_template(template: &Path, db: &Path) -> Result<(), String> {
    let reflinked = Command::new("cp")
        .arg("--reflink=auto")
        .arg(template)
        .arg(db)
        .status()
        .is_ok_and(|status| status.success());
    if reflinked {
        return Ok(());
    }
    std::fs::copy(template, db)
        .map(|_| ())
        .map_err(|e| format!("copy {}: {e}", template.display()))
}

/// The 1-minute load average (first field of `/proc/loadavg`).
pub fn load_1m() -> Option<f64> {
    std::fs::read_to_string("/proc/loadavg")
        .ok()?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

// ── connections ──────────────────────────────────────────────────────────────

/// A connection opened the way `TransparencyLogAdapter::open_with_policy_and_timeout` opens its
/// own (through `maos_tlog::open_log_connection`, role `Live`): default flags plus `NOFOLLOW`, a
/// 5000 ms busy timeout, `PRAGMA secure_delete = ON`, then `PRAGMA journal_mode=WAL`. The harness
/// spells these out and does not call the opener, so that a change of the opener shows up as a
/// difference in the report (`pragmas`) and not silently in both. The adapter sets no other pragma,
/// so the per-connection `synchronous` of this connection is the one its writer connection has.
/// (Spike builds also read both on the adapter's own connection and refuse a difference.)
fn open_like_adapter(db: &Path) -> Result<Connection, String> {
    let conn =
        Connection::open_with_flags(db, OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW)
            .map_err(|e| format!("open {}: {e}", db.display()))?;
    conn.busy_timeout(Duration::from_millis(5000))
        .map_err(|e| e.to_string())?;
    conn.execute_batch("PRAGMA secure_delete = ON;")
        .map_err(|e| e.to_string())?;
    conn.query_row("PRAGMA journal_mode=WAL", [], |row| row.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    Ok(conn)
}

fn pragma_i64(conn: &Connection, name: &str) -> Result<i64, String> {
    conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
        .map_err(|e| format!("PRAGMA {name}: {e}"))
}

pub fn effective_pragmas(conn: &Connection) -> Result<Value, String> {
    let synchronous = pragma_i64(conn, "synchronous")?;
    let journal_mode: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .map_err(|e| e.to_string())?;
    let version: String = conn
        .query_row("SELECT sqlite_version()", [], |row| row.get(0))
        .map_err(|e| e.to_string())?;
    let names = ["OFF", "NORMAL", "FULL", "EXTRA"];
    Ok(json!({
        "synchronous": synchronous,
        "synchronous_name": names.get(synchronous as usize),
        "journal_mode": journal_mode,
        "secure_delete": pragma_i64(conn, "secure_delete")?,
        "page_size": pragma_i64(conn, "page_size")?,
        "wal_autocheckpoint": pragma_i64(conn, "wal_autocheckpoint")?,
        "sqlite_version": version,
    }))
}

fn count_rows(db: &Path) -> Result<u64, String> {
    let conn = Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|e| e.to_string())?;
    conn.busy_timeout(Duration::from_millis(5000))
        .map_err(|e| e.to_string())?;
    conn.query_row("SELECT count(*) FROM transparency_log", [], |row| {
        row.get::<_, i64>(0)
    })
    .map(|n| n as u64)
    .map_err(|e| e.to_string())
}

/// A read transaction held open until the returned connection is dropped: the WAL cannot be
/// reset past its snapshot for the whole run, as with a slow `export-evidence` or a shell
/// holding a query open.
///
/// The WAL must not be empty when the snapshot is taken. A reader of a fully checkpointed WAL
/// holds read lock 0, and then every automatic checkpoint (one per commit past 1000 frames) sorts
/// the whole WAL index before it finds that lock taken and gives up: a cost that grows with
/// the WAL and that a build writing its own tables first would never pay. So both builds commit
/// one page first; `cmd_run` checks afterwards that the reader pinned a WAL frame.
fn pin_wal_reader(db: &Path) -> Result<Connection, String> {
    let writer = open_like_adapter(db)?;
    let version = pragma_i64(&writer, "user_version")?;
    writer
        .execute_batch(&format!("PRAGMA user_version = {version}"))
        .map_err(|e| e.to_string())?;
    let conn = Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|e| e.to_string())?;
    conn.execute_batch("BEGIN").map_err(|e| e.to_string())?;
    // The snapshot is taken by the first read, not by BEGIN.
    conn.query_row("SELECT max(rowid) FROM transparency_log", [], |row| {
        row.get::<_, Option<i64>>(0)
    })
    .map_err(|e| e.to_string())?;
    Ok(conn)
}

/// `(frames in the WAL, frames copied into the database)` by a passive checkpoint.
fn wal_frames(db: &Path) -> Result<(i64, i64), String> {
    open_like_adapter(db)?
        .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
            Ok((row.get(1)?, row.get(2)?))
        })
        .map_err(|e| e.to_string())
}

// ── the second writer process ────────────────────────────────────────────────

struct SecondWriter {
    child: Child,
    out: BufReader<ChildStdout>,
}

impl SecondWriter {
    /// Re-execute this binary as `second-writer`; returns once the child holds its own adapter.
    fn spawn(db: &Path, rate: f64) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut child = Command::new(exe)
            .arg("second-writer")
            .arg("--db")
            .arg(db)
            .args(["--rate", &rate.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("spawn second writer: {e}"))?;
        let mut out = BufReader::new(child.stdout.take().ok_or("no child stdout")?);
        let mut line = String::new();
        out.read_line(&mut line).map_err(|e| e.to_string())?;
        if line.trim() != "ready" {
            return Err(format!("second writer did not become ready: {line:?}"));
        }
        Ok(Self { child, out })
    }

    fn tell(&mut self, word: &[u8]) -> Result<(), String> {
        let stdin = self.child.stdin.as_mut().ok_or("no child stdin")?;
        stdin
            .write_all(word)
            .and_then(|()| stdin.flush())
            .map_err(|e| e.to_string())
    }

    /// Start writing (warm-up included).
    fn go(&mut self) -> Result<(), String> {
        self.tell(b"go\n")
    }

    /// The measured window starts now: the child zeroes its in-window counters.
    fn mark(&mut self) -> Result<(), String> {
        self.tell(b"mark\n")
    }

    /// Close its stdin (the stop signal) and return its counters.
    fn finish(mut self) -> Result<Value, String> {
        drop(self.child.stdin.take());
        let mut line = String::new();
        self.out.read_line(&mut line).map_err(|e| e.to_string())?;
        let status = self.child.wait().map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("second writer exited with {status}"));
        }
        serde_json::from_str::<Value>(line.trim())
            .map_err(|_| format!("second writer printed no counters: {line:?}"))
    }
}

/// The second writer process. One attempt per tick on an adapter with a short busy timeout
/// (SQLite's lock is not fair between processes, so under four saturating producers this writer
/// is often refused: that is a property of the Host under saturation, and is counted, not
/// hidden). A missed tick is skipped, never caught up: a catch-up burst starves the producers.
/// Only SQLITE_BUSY and SQLITE_LOCKED count as busy; any other error ends the run.
fn cmd_second_writer(mut args: Args) -> Result<(), String> {
    let db = PathBuf::from(args.take_opt("db").ok_or("--db is required")?);
    let rate: f64 = args.take("rate", 0.2)?;
    args.finish()?;
    // A different boot nonce keeps kernel-minted frame ids apart from the parent's.
    let log = TransparencyLogAdapter::open_with_busy_timeout(&db, 2, SECOND_WRITER_BUSY_TIMEOUT_MS)
        .map_err(|e| format!("open: {e:?}"))?;
    println!("ready");
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    let go = Arc::new(AtomicBool::new(false));
    let mark = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    {
        let (go, mark, stop) = (Arc::clone(&go), Arc::clone(&mark), Arc::clone(&stop));
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                match line.as_str() {
                    "go" => go.store(true, Ordering::SeqCst),
                    "mark" => mark.store(true, Ordering::SeqCst),
                    _ => {}
                }
            }
            stop.store(true, Ordering::SeqCst); // EOF: the parent is done
        });
    }
    while !go.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(1));
    }
    let tick = Duration::from_secs_f64(1.0 / rate);
    let payload = vec![b's'; 128];
    let mut next = Instant::now();
    let (mut attempts, mut commits, mut busy, mut busy_ns) = (0u64, 0u64, 0u64, 0u64);
    let mut commits_total = 0u64;
    while !stop.load(Ordering::SeqCst) {
        let now = Instant::now();
        if now < next {
            std::thread::sleep((next - now).min(Duration::from_millis(5)));
            continue;
        }
        if mark.swap(false, Ordering::SeqCst) {
            (attempts, commits, busy, busy_ns) = (0, 0, 0, 0);
        }
        let began = Instant::now();
        // Not transactional: the insert autocommits before it returns.
        let result = log.try_insert_kernel_event_returning_id(
            2,
            TlKind::TelemetryEvent,
            None,
            "bench.second_writer",
            &payload,
        );
        let took = began.elapsed().as_nanos() as u64;
        // An attempt that ends after the stop belongs to no window (its row is still counted
        // in `commits_total`, which the row check needs).
        let in_window = !stop.load(Ordering::SeqCst);
        match result {
            Ok(_) => {
                commits_total += 1;
                if in_window {
                    attempts += 1;
                    commits += 1;
                }
            }
            Err(AuditError::SqliteWriteFatal(rusqlite::Error::SqliteFailure(error, _)))
                if matches!(
                    error.code,
                    rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                ) =>
            {
                if in_window {
                    attempts += 1;
                    busy += 1;
                    busy_ns += took;
                }
            }
            Err(other) => return Err(format!("second writer append failed: {other}")),
        }
        next += tick;
        while next <= Instant::now() {
            next += tick; // skip missed ticks
        }
    }
    println!(
        "{}",
        json!({
            "attempts": attempts, "commits": commits, "busy": busy, "busy_ms": busy_ns as f64 / 1e6,
            "commits_total": commits_total,
        })
    );
    Ok(())
}

// ── the measured window ──────────────────────────────────────────────────────

struct Measured {
    committed: u64,
    duplicates: u64,
    errors: u64,
    lat_ns: Vec<u64>,
    elapsed: Duration,
    received_at_end: u64,
    received_final: u64,
    timed_out: bool,
    /// Appends committed during the untimed warm-up (rows in the database, not in the results).
    warm_committed: u64,
    second: Option<Value>,
    rows_before: u64,
    rows_after: u64,
    /// `wal_frames` with the reader still pinned.
    wal: (i64, i64),
    /// Appends over a second, and what the machine and this process were doing meanwhile.
    stalls: Value,
}

fn measure(cfg: &Cfg, tl: &Arc<TransparencyLogAdapter>, db: &Path) -> Result<Measured, String> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(cfg.producers + 1)
        .build()
        .map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let timed_out = Arc::new(AtomicBool::new(false));
    let committed = Arc::new(AtomicU64::new(0));
    let received = Arc::new(AtomicU64::new(0));
    let pad = "x".repeat(cfg.payload_bytes.saturating_sub(12));
    let (rows_goal, min_run, max_run) = (
        cfg.rows,
        Duration::from_secs_f64(cfg.min_secs),
        Duration::from_secs_f64(cfg.max_secs),
    );
    rt.block_on(async {
        let metrics = Arc::new(maos_kernel_core::telemetry::iac_rt::IacRtMetrics::new());
        let adapter = Arc::new(IacBusAdapter::new(
            Arc::new(Mailbox::new(metrics)),
            Arc::clone(tl),
        ));
        for worker in 0..cfg.producers {
            let mut handle = adapter
                .register_spirit_typed(&SpiritId::from(format!("worker-{worker}").as_str()))
                .map_err(|e| format!("register worker: {e:?}"))?;
            let received = Arc::clone(&received);
            tokio::spawn(async move {
                while handle.recv().await.is_some() {
                    received.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
        // Interference starts only after setup; both are quiet until `go`.
        let mut second = cfg
            .second_writer
            .then(|| SecondWriter::spawn(db, cfg.second_rate))
            .transpose()?;
        let reader = cfg.wal_reader.then(|| pin_wal_reader(db)).transpose()?;
        let rows_before = count_rows(db)?;
        if let Some(second) = second.as_mut() {
            second.go()?;
        }
        // The same untimed warm-up on every build: producers and the second writer run, nothing
        // is measured; then the counters restart behind the barrier below. An append counts as
        // measured if it STARTED after the barrier.
        let epoch = Instant::now();
        let watch = stall::StallWatch::new(cfg.producers, epoch);
        if let Some(second) = second.as_ref() {
            watch.second_writer_pid(second.child.id());
        }
        let watchdog = watch.watch();
        let measured_from_ns = Arc::new(AtomicU64::new(0));
        let measuring = Arc::new(AtomicBool::new(false));
        let warm_committed = Arc::new(AtomicU64::new(0));
        let mut producers = Vec::with_capacity(cfg.producers);
        for worker in 0..cfg.producers {
            let watch = Arc::clone(&watch);
            let (adapter, stop, timed_out, committed) = (
                Arc::clone(&adapter),
                Arc::clone(&stop),
                Arc::clone(&timed_out),
                Arc::clone(&committed),
            );
            let (measured_from_ns, measuring, warm_committed) = (
                Arc::clone(&measured_from_ns),
                Arc::clone(&measuring),
                Arc::clone(&warm_committed),
            );
            let since_barrier = move || {
                let now = epoch.elapsed().as_nanos() as u64;
                Duration::from_nanos(now.saturating_sub(measured_from_ns.load(Ordering::Acquire)))
            };
            let pad = pad.clone();
            producers.push(tokio::spawn(async move {
                let mut lat = Vec::new();
                let (mut duplicates, mut errors, mut seq) = (0u64, 0u64, 0u64);
                while !stop.load(Ordering::Relaxed) {
                    seq += 1;
                    let frame = make_frame(seq, worker, &pad);
                    let measured = measuring.load(Ordering::Acquire);
                    let began = Instant::now();
                    watch.begin(worker);
                    let result = adapter
                        .deliver_typed(frame, 0, None)
                        .await
                        .map(|write| write.into_inner());
                    let took = began.elapsed();
                    watch.end(worker, took, measured);
                    match result {
                        // E36-REQ-90: count only after the database commit. `deliver_typed`
                        // reaches `insert_routed_frame_correlated`, whose routed write runs in
                        // one `BEGIN IMMEDIATE` transaction and returns `Written` only after
                        // `transaction.commit()?` has returned; a failed commit panics (the
                        // I2 halt) instead of returning. So an `Ok(Written)` that comes back
                        // here is a committed row. (No DRR scheduler is installed, which would
                        // move the write to another thread.) The end-of-run row count through
                        // a fresh connection checks this claim.
                        Ok(FrameRowWrite::Written) if measured => {
                            lat.push(took.as_nanos() as u64);
                            let n = committed.fetch_add(1, Ordering::Relaxed) + 1;
                            if n >= rows_goal && since_barrier() >= min_run {
                                stop.store(true, Ordering::Relaxed);
                            }
                        }
                        Ok(FrameRowWrite::Written) => {
                            warm_committed.fetch_add(1, Ordering::Relaxed);
                        }
                        Ok(_) => duplicates += 1,
                        Err(_) => errors += 1,
                    }
                    if measured && since_barrier() >= max_run {
                        timed_out.store(true, Ordering::Relaxed);
                        stop.store(true, Ordering::Relaxed);
                    }
                }
                (lat, duplicates, errors)
            }));
        }
        if cfg.warmup_secs > 0.0 {
            tokio::time::sleep(Duration::from_secs_f64(cfg.warmup_secs)).await;
        }
        // The barrier: measurement starts here.
        let received_mark = received.load(Ordering::Relaxed);
        measured_from_ns.store(epoch.elapsed().as_nanos() as u64, Ordering::Release);
        let start = Instant::now();
        measuring.store(true, Ordering::Release);
        if let Some(second) = second.as_mut() {
            second.mark()?;
        }
        let (mut lat_ns, mut duplicates, mut errors) = (Vec::new(), 0, 0);
        for producer in producers {
            let (lat, dup, err) = producer.await.map_err(|e| format!("producer: {e}"))?;
            lat_ns.extend(lat);
            duplicates += dup;
            errors += err;
        }
        let elapsed = start.elapsed();
        stop.store(true, Ordering::Relaxed);
        let stalls = watch.finish(watchdog);
        let received_at_end = received.load(Ordering::Relaxed) - received_mark;
        let second = second.map(SecondWriter::finish).transpose()?;
        let drain_until = Instant::now() + Duration::from_secs(2);
        while received.load(Ordering::Relaxed)
            < warm_committed.load(Ordering::Relaxed) + committed.load(Ordering::Relaxed)
            && Instant::now() < drain_until
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let rows_after = count_rows(db)?; // a fresh connection, the reader still pinned
        let wal = wal_frames(db)?;
        drop(reader);
        Ok(Measured {
            committed: committed.load(Ordering::Relaxed),
            duplicates,
            errors,
            lat_ns,
            elapsed,
            received_at_end,
            received_final: received.load(Ordering::Relaxed) - received_mark,
            timed_out: timed_out.load(Ordering::Relaxed),
            warm_committed: warm_committed.load(Ordering::Relaxed),
            second,
            rows_before,
            rows_after,
            wal,
            stalls,
        })
    })
}

fn percentile(sorted: &[u64], q: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = (q * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

// ── bytes per row ────────────────────────────────────────────────────────────

/// `(page_size, pages used = page_count - freelist_count, file bytes)` after a WAL checkpoint
/// with every reader gone: the live bytes as ADR-072 counts them.
fn live_bytes(db: &Path) -> Result<(u64, u64, u64), String> {
    let conn = open_like_adapter(db)?;
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .map_err(|e| e.to_string())?;
    let page_size = pragma_i64(&conn, "page_size")? as u64;
    let used = pragma_i64(&conn, "page_count")? - pragma_i64(&conn, "freelist_count")?;
    let file = std::fs::metadata(db).map_err(|e| e.to_string())?.len();
    Ok((page_size, used as u64 * page_size, file))
}

/// Bytes per table and index (`dbstat`), when this SQLite build has the virtual table.
fn table_bytes(db: &Path) -> Value {
    let Ok(conn) = open_like_adapter(db) else {
        return Value::Null;
    };
    let Ok(mut statement) = conn.prepare("SELECT name, sum(pgsize) FROM dbstat GROUP BY name")
    else {
        return Value::Null;
    };
    let Ok(rows) = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    }) else {
        return Value::Null;
    };
    Value::Object(
        rows.flatten()
            .map(|(name, bytes)| (name, json!(bytes)))
            .collect(),
    )
}

/// Seals a segment through the production `seal_segment` with a throw-away key, so the manifest
/// has exactly the production shape and size: the production serializer and field set, real
/// digests, an Ed25519 `signature_block`, no `region` or `host` (a Host without either) and no
/// predecessor for the first segment.
#[derive(Debug)]
struct ThrowAwaySealer;

impl SegmentSealer for ThrowAwaySealer {
    fn seal(&self, request: &SegmentSealRequest) -> Result<SealedSegment, String> {
        let params = maos_audit::segment::SealParams {
            seq: request.seq,
            file_name: request.file_name.clone(),
            after_rowid: request.after_rowid,
            first_rowid: request.first_rowid,
            last_rowid: request.last_rowid,
            row_count: request.row_count,
            min_timestamp_ns: request.min_timestamp_ns,
            max_timestamp_ns: request.max_timestamp_ns,
            prev_manifest_sha256: request.prev_manifest_sha256.clone(),
            replaces_manifest: request.replaces_manifest.clone(),
            scrubbed_frame_ids: request.scrubbed_frame_ids.clone(),
            region: None,
            host: None,
        };
        let (manifest, manifest_sha256) =
            maos_audit::segment::seal_segment(&request.segment_path, &params, &[0x36; 32])
                .map_err(|e| e.to_string())?;
        Ok(SealedSegment {
            manifest,
            manifest_sha256,
        })
    }
}

/// Rows of `table`, or `None` when the database has no such table.
fn table_rows(db: &Path, table: &str) -> Option<u64> {
    open_like_adapter(db)
        .ok()?
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get::<_, i64>(0)
        })
        .ok()
        .map(|n| n as u64)
}

fn dir_bytes(dir: Option<&Path>, suffix: &str) -> u64 {
    let Some(entries) = dir.and_then(|dir| std::fs::read_dir(dir).ok()) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(suffix))
        .filter_map(|entry| entry.metadata().ok())
        .map(|meta| meta.len())
        .sum()
}

/// The cycle task on its own thread, with the flag that ends it.
struct CycleTask {
    shutdown: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
    /// What the loop reported, with the milliseconds since the task started.
    lines: Arc<std::sync::Mutex<Vec<Value>>>,
}

/// The seed of the harness's evidence key: the signature work is real, the key is a test key.
const CYCLE_SEED: [u8; 32] = [0x36; 32];

fn start_cycle(
    tl: &Arc<TransparencyLogAdapter>,
    audit_dir: &Path,
    interval_secs: u64,
) -> CycleTask {
    use maos_audit::host_signer::HostEvidenceSigner;
    use maos_kernel_core::iac::transparency_log::CheckpointInterval;
    let signer = Arc::new(HostEvidenceSigner::new(
        audit_dir.to_path_buf(),
        None,
        Box::new(|| Ok(CYCLE_SEED)),
    ));
    let shutdown = Arc::new(AtomicBool::new(false));
    let lines = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    let thread = {
        let (tl, shutdown, lines) = (Arc::clone(tl), Arc::clone(&shutdown), Arc::clone(&lines));
        let began = Instant::now();
        std::thread::Builder::new()
            .name(stall::CYCLE_THREAD.into())
            .spawn(move || {
                let recorder = Arc::clone(&signer);
                tl.run_checkpoint_loop(
                    CheckpointInterval::Every(Duration::from_secs(interval_secs)),
                    signer,
                    &move || recorder.record_keys(),
                    &shutdown,
                    &|line| {
                        eprintln!("cycle: {line}");
                        if let Ok(mut lines) = lines.lock() {
                            if lines.len() < 500 {
                                lines.push(json!({
                                    "ms": began.elapsed().as_millis() as u64,
                                    "line": line,
                                }));
                            }
                        }
                    },
                );
            })
            .expect("the cycle thread starts")
    };
    CycleTask {
        shutdown,
        thread,
        lines,
    }
}

/// Stop the cycle task and read what it did from the database.
fn finish_cycle(
    task: CycleTask,
    tl: &Arc<TransparencyLogAdapter>,
    db: &Path,
    load: &str,
    interval_secs: u64,
) -> Result<Value, String> {
    task.shutdown.store(true, Ordering::SeqCst);
    tl.request_checkpoint_stop();
    task.thread
        .join()
        .map_err(|_| "the cycle task panicked".to_string())?;
    let stats = tl.cycle_write_stats();
    let conn = open_like_adapter(db)?;
    let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap_or(0) };
    let leafed = count("SELECT coalesce(leafed_through_id, 0) FROM tlog_state");
    Ok(json!({
        "load": load,
        "interval_secs": interval_secs,
        "leafed_through_id": leafed,
        "rows_leafed": count("SELECT coalesce(leaf_count, 0) FROM tlog_state"),
        "windows": (count("SELECT coalesce(leaf_count, 0) FROM tlog_state") as f64 / 1024.0).ceil(),
        "backfill_done": count("SELECT coalesce(backfill_done, 0) FROM tlog_state"),
        "backfill_target_id": count("SELECT coalesce(backfill_target_id, 0) FROM tlog_state"),
        "checkpoints": count("SELECT count(*) FROM tlog_checkpoint"),
        "receipts": count("SELECT count(*) FROM tlog_receipt WHERE kind = 'backfill'"),
        "failed_rows": count("SELECT count(*) FROM transparency_log WHERE intent = 'checkpoint.failed'"),
        "write_stats": {
            "note": "per window write: wait for and hold of the adapter mutex (the hold spans BEGIN IMMEDIATE, the inserts and the commit with its fsync)",
            "writes": stats.writes,
            "wait_ns": {"p50": stats.wait_p50_ns, "p99": stats.wait_p99_ns, "max": stats.wait_max_ns},
            "hold_ns": {"p50": stats.hold_p50_ns, "p99": stats.hold_p99_ns, "max": stats.hold_max_ns, "total": stats.hold_total_ns},
        },
        "reported": task.lines.lock().map(|l| l.clone()).unwrap_or_default(),
    }))
}

/// Live bytes per row, then bytes per row after rotating (almost) the whole log into one sealed
/// segment through the adapter's own `rotate_through`, manifest included, plus the inputs of the
/// disk-bound formula of contract.yaml `retention.disk_bound`.
fn bytes_section(tl: &TransparencyLogAdapter, db: &Path, rows: u64) -> Result<Value, String> {
    let (page_size, live, file) = live_bytes(db)?;
    let tables = table_bytes(db);
    let per_row = |bytes: u64| bytes as f64 / rows as f64;
    tl.install_segment_sealer(Arc::new(ThrowAwaySealer))
        .map_err(|e| e.to_string())?;
    // The cut is bounded by the log's own floor (high-water row minus one): the live tail is one row.
    let sealed = match tl
        .rotate_through(i64::MAX, i64::MAX)
        .map_err(|e| format!("rotate_through: {e}"))?
    {
        RotationOutcome::Sealed(segment) => segment,
        other => return Err(format!("forced rotation did not seal: {other:?}")),
    };
    let (_, live_after, file_after) = live_bytes(db)?;
    let segments = tl.segments_dir();
    let segment_bytes = dir_bytes(segments, ".sqlite");
    let manifest_bytes = dir_bytes(segments, ".manifest.json");
    // The tree store of the disk bound: nodes, checkpoints and state. Salts are their own term
    // and `tlog_op` is empty outside an erasure.
    let store: u64 = ["tlog_node", "tlog_checkpoint", "tlog_state"]
        .iter()
        .filter_map(|name| tables[*name].as_u64())
        .sum();
    let salt = tables["tlog_salt"].as_u64();
    // Per salted (leafed) row: a steady cycle leaves later appends unleafed at shutdown.
    let salt_rows = table_rows(db, "tlog_salt");
    Ok(json!({
        "rows": rows,
        "page_size": page_size,
        "live_used_bytes": live,
        "live_file_bytes": file,
        "live_bytes_per_row": per_row(live),
        "after_rotation": {
            "sealed_rows": sealed.row_count,
            "live_used_bytes": live_after,
            "live_file_bytes": file_after,
            "segment_bytes": segment_bytes,
            "manifest_bytes": manifest_bytes,
            "bytes_per_row": per_row(live_after + segment_bytes + manifest_bytes),
            "sealed_bytes_per_sealed_row":
                (segment_bytes + manifest_bytes) as f64 / sealed.row_count.max(1) as f64,
        },
        "table_bytes": tables,
        "disk_bound_inputs": {
            "formula": "rows_per_day * (keep_days + observed_span_days) * (row_bytes + salt_bytes) + live_bytes + manifests + tree_store",
            "row_bytes_sealed": (segment_bytes as f64) / sealed.row_count.max(1) as f64,
            "manifest_bytes_per_segment": manifest_bytes,
            "rows_in_measured_segment": sealed.row_count,
            "live_bytes_floor_after_rotation": live_after,
            "salt_rows": salt_rows,
            "salt_coverage": salt_rows.map(|n| n as f64 / rows as f64),
            "salt_bytes_per_row": salt.zip(salt_rows).filter(|(_, n)| *n > 0).map(|(bytes, n)| bytes as f64 / n as f64),
            "tree_store_tables": ["tlog_node", "tlog_checkpoint", "tlog_state"],
            "tree_store_bytes": (store > 0).then_some(store),
            "tree_store_bytes_per_salted_row": (store > 0).then(|| salt_rows.filter(|n| *n > 0).map(|n| store as f64 / n as f64)).flatten(),
        },
    }))
}

// ── machine and filesystem ───────────────────────────────────────────────────

pub fn cmd_out(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn fs_info(dir: &Path) -> Value {
    let path = dir.to_string_lossy();
    let source = cmd_out("df", &["--output=source", &path])
        .and_then(|text| text.lines().nth(1).map(|line| line.trim().to_string()));
    let disk_model = source
        .as_deref()
        .and_then(|source| cmd_out("lsblk", &["-sndo", "MODEL", source]))
        .and_then(|text| {
            text.lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(String::from)
        });
    json!({
        "dir": path,
        "fs_type": cmd_out("stat", &["-f", "-c", "%T", &path]),
        "source": source,
        "disk_model": disk_model,
    })
}

pub fn machine_facts(dir: &Path) -> Value {
    let read = |path: &str| std::fs::read_to_string(path).ok();
    let cpu = read("/proc/cpuinfo").and_then(|text| {
        text.lines()
            .find(|line| line.starts_with("model name"))
            .and_then(|line| {
                line.split_once(':')
                    .map(|(_, name)| name.trim().to_string())
            })
    });
    let mem_kib = read("/proc/meminfo").and_then(|text| {
        text.lines()
            .find(|line| line.starts_with("MemTotal"))
            .and_then(|line| line.split_whitespace().nth(1).map(String::from))
    });
    json!({
        "cpu": cpu,
        "logical_cpus": std::thread::available_parallelism().map(|n| n.get()).ok(),
        "mem_total_kib": mem_kib,
        "kernel": read("/proc/sys/kernel/osrelease").map(|s| s.trim().to_string()),
        "governor": read("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
            .map(|s| s.trim().to_string()),
        "filesystem": fs_info(dir),
    })
}

/// The default run directory sits in the repository checkout, on the repository's own disk (not
/// in `/tmp`, often tmpfs, and not in `target/`, which can be a symlink to the build disk). Each
/// run's database lives in a temporary subdirectory that is removed when the run ends.
pub fn base_dir(requested: Option<&Path>) -> PathBuf {
    requested
        .map(Path::to_path_buf)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.e36-audit-harness"))
}

// ── one run ──────────────────────────────────────────────────────────────────

fn cmd_run(args: Args) -> Result<ExitCode, String> {
    let cfg = Cfg::parse(args)?;
    let base = base_dir(cfg.dir.as_deref());
    std::fs::create_dir_all(&base).map_err(|e| format!("{}: {e}", base.display()))?;
    // SQLite's NOFOLLOW open refuses a path with a symlink in ANY component (`target` is one
    // here), so open the database through the resolved path.
    let base = base
        .canonicalize()
        .map_err(|e| format!("{}: {e}", base.display()))?;
    let fs = fs_info(&base);
    eprintln!("run directory {} on {fs}", base.display());
    if fs["fs_type"].as_str() == Some("tmpfs") && !cfg.allow_tmpfs {
        return Err("the run directory is on tmpfs, which has no fsync cost; pass --dir on a real disk (or --allow-tmpfs on)".into());
    }
    let tmp = tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(&base)
        .map_err(|e| e.to_string())?;
    let db = tmp.path().join("tlog.sqlite");
    let load_start = load_1m();
    if let Some(template) = &cfg.prefill_from {
        copy_template(template, &db)?;
    }
    let tl = Arc::new(TransparencyLogAdapter::open(&db, 1).map_err(|e| format!("open: {e:?}"))?);
    if cfg.prefill > 0 {
        prefill(&db, cfg.prefill, cfg.payload_bytes)?;
    }
    let prefill_rows = count_rows(&db)?;
    let pragmas = effective_pragmas(&open_like_adapter(&db)?)?;

    // The real cycle task: the loop `maos serve` runs, started on this adapter with the Host's own
    // signer over a fixed seed. It activates the evidence store (a backfill of the pre-filled log
    // for `backfill`) and runs while the producers append.
    let cycle_task = cfg
        .cycle
        .as_ref()
        .map(|_| start_cycle(&tl, tmp.path(), cfg.cycle_interval_secs));
    let witnesses = match &cfg.witness {
        None => None,
        Some(condition) => {
            let interval = match (cfg.witness_interval_secs, cfg.cycle.as_deref()) {
                (0, Some("steady")) => cfg.cycle_interval_secs,
                (0, _) => 300,
                (secs, _) => secs,
            };
            Some(witness::start(&tl, condition, interval)?)
        }
    };
    let m = measure(&cfg, &tl, &db)?;
    let cycle_report = match cycle_task {
        None => Value::Null,
        Some(task) => finish_cycle(
            task,
            &tl,
            &db,
            cfg.cycle.as_deref().unwrap_or(""),
            cfg.cycle_interval_secs,
        )?,
    };
    let witness_report = match witnesses {
        None => Value::Null,
        Some(witnesses) => {
            let bytes = open_like_adapter(&db)?
                .query_row(
                    "SELECT coalesce(sum(length(note)), 0) FROM tlog_checkpoint",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            witnesses.finish(&tl, bytes)?
        }
    };
    let mut failures: Vec<String> = Vec::new();
    let mut lat = m.lat_ns.clone();
    lat.sort_unstable();
    let secs = m.elapsed.as_secs_f64();
    if m.timed_out {
        failures.push(format!(
            "reached --max-secs with {} committed appends of {} wanted",
            m.committed, cfg.rows
        ));
    }
    if m.committed < cfg.rows {
        failures.push(format!(
            "{} committed appends is below the minimum of {} rows",
            m.committed, cfg.rows
        ));
    }
    if m.duplicates + m.errors > 0 {
        failures.push(format!(
            "{} duplicate and {} failed deliveries",
            m.duplicates, m.errors
        ));
    }
    let second = m.second.clone().unwrap_or(Value::Null);
    let second_rows = second["commits_total"].as_u64().unwrap_or(0);
    // A witness worker journals its own episode rows beside the appends.
    let journaled: u64 = match witness_report {
        Value::Null => 0,
        _ => open_like_adapter(&db)?
            .query_row(
                "SELECT count(*) FROM transparency_log WHERE intent LIKE 'witness.%'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .map_or(0, |n| u64::try_from(n).unwrap_or(0)),
    };
    let delta = m
        .rows_after
        .saturating_sub(m.rows_before)
        .saturating_sub(journaled);
    if m.rows_after < m.rows_before || delta != m.warm_committed + m.committed + second_rows {
        failures.push(format!(
            "row count mismatch: database grew by {delta} rows, harness counted {} warm-up + {} committed + {second_rows} second-writer",
            m.warm_committed, m.committed
        ));
    }
    // Predeclared: the interference must be present at a minimum rate, else the run says nothing.
    let attempts_floor = (secs / SECOND_WRITER_MAX_GAP_SECS).floor();
    if cfg.second_writer && second["attempts"].as_f64().unwrap_or(0.0) < attempts_floor {
        failures.push(format!(
            "the second writer made {} attempts in {secs:.0} s; a run needs at least {attempts_floor}",
            second["attempts"]
        ));
    }
    // Nothing copied: the reader sits on read lock 0 (see `pin_wal_reader`) and the run paid for it.
    if cfg.wal_reader && m.wal.1 <= 0 {
        failures.push(format!(
            "the pinned reader blocked every checkpoint: {} WAL frames, {} copied",
            m.wal.0, m.wal.1
        ));
    }
    let rows_total = m.rows_after;
    let bytes = match cfg.bytes.then(|| bytes_section(&tl, &db, rows_total)) {
        None => Value::Null,
        Some(Ok(bytes)) => bytes,
        Some(Err(error)) => {
            failures.push(format!("bytes per row: {error}"));
            Value::Null
        }
    };
    let report = json!({
        "mode": cfg.mode(),
        "ok": failures.is_empty(),
        "failures": failures,
        "config": {
            "rows": cfg.rows, "min_secs": cfg.min_secs, "max_secs": cfg.max_secs,
            "producers": cfg.producers, "payload_bytes": cfg.payload_bytes, "prefill": prefill_rows,
            "prefill_from": cfg.prefill_from.as_ref().map(|p| p.display().to_string()),
            "bytes": cfg.bytes,
            "warmup_secs": cfg.warmup_secs,
            "second_writer": cfg.second_writer, "second_writer_rate": cfg.second_rate,
            "second_writer_busy_timeout_ms": SECOND_WRITER_BUSY_TIMEOUT_MS,
            "wal_reader": cfg.wal_reader,
        },
        "machine": machine_facts(&base),
        "load_1m": { "start": load_start, "end": load_1m() },
        "pragmas": pragmas,
        "run": {
            "committed_appends": m.committed,
            "elapsed_s": secs,
            "committed_per_s": m.committed as f64 / secs,
            "delivered_frames": m.received_at_end,
            "delivered_frames_final": m.received_final,
            "delivered_per_s": m.received_at_end as f64 / secs,
            "p50_ns": percentile(&lat, 0.50),
            "p99_ns": percentile(&lat, 0.99),
            "max_ns": lat.last().copied().unwrap_or(0),
            "over_100ms": lat.iter().filter(|ns| **ns >= 100_000_000).count(),
            "over_1s": lat.iter().filter(|ns| **ns >= 1_000_000_000).count(),
        },
        "rows": {
            "before": m.rows_before, "after": m.rows_after,
            "second_writer": second_rows, "warm_up_committed": m.warm_committed,
            "prefill": prefill_rows,
        },
        "interference": {
            "second_writer_window": second,
            "wal_frames": m.wal.0, "wal_frames_copied": m.wal.1,
        },
        "bytes": bytes,
        "cycle": cycle_report,
        "witness": witness_report,
        "stalls": m.stalls,
    });
    eprintln!(
        "{}: {} commits in {secs:.1}s = {:.0}/s committed, {:.0}/s delivered; P50 {:.0} us, P99 {:.0} us, max {:.0} us; {} rows; synchronous={} journal_mode={} secure_delete={} page_size={} sqlite {}",
        cfg.mode(),
        m.committed,
        m.committed as f64 / secs,
        m.received_at_end as f64 / secs,
        percentile(&lat, 0.50) as f64 / 1e3,
        percentile(&lat, 0.99) as f64 / 1e3,
        lat.last().copied().unwrap_or(0) as f64 / 1e3,
        m.rows_after,
        report["pragmas"]["synchronous_name"],
        report["pragmas"]["journal_mode"],
        report["pragmas"]["secure_delete"],
        report["pragmas"]["page_size"],
        report["pragmas"]["sqlite_version"],
    );
    if !bytes_is_null(&report) {
        eprintln!(
            "bytes per row: live {:.1}; after rotation {:.1} (segment {} B + manifest {} B + live {} B over {} rows)",
            report["bytes"]["live_bytes_per_row"].as_f64().unwrap_or(0.0),
            report["bytes"]["after_rotation"]["bytes_per_row"].as_f64().unwrap_or(0.0),
            report["bytes"]["after_rotation"]["segment_bytes"],
            report["bytes"]["after_rotation"]["manifest_bytes"],
            report["bytes"]["after_rotation"]["live_used_bytes"],
            rows_total,
        );
    }
    for failure in report["failures"].as_array().into_iter().flatten() {
        eprintln!("FAILED: {failure}");
    }
    println!("{report}");
    Ok(if report["ok"] == true {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn bytes_is_null(report: &Value) -> bool {
    report["bytes"].is_null()
}

fn main() -> ExitCode {
    let mut argv = std::env::args().skip(1);
    let command = argv.next().unwrap_or_default();
    let result = Args::parse(argv).and_then(|args| match command.as_str() {
        "run" => cmd_run(args),
        "compare" => compare::cmd_compare(args),
        "prepare-prefill" => cmd_prepare_prefill(args).map(|()| ExitCode::SUCCESS),
        "second-writer" => cmd_second_writer(args).map(|()| ExitCode::SUCCESS),
        "witness" => witness::cmd_witness(args),
        other => Err(format!(
            "unknown subcommand {other:?}; use run, compare or second-writer (see the record docs/testing/e36-audit-baseline.md)"
        )),
    });
    result.unwrap_or_else(|error| {
        eprintln!("audit_append_harness: {error}");
        ExitCode::from(2)
    })
}
