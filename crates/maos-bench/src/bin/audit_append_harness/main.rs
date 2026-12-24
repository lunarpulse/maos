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
//!
//! Every run carries interference unless switched off: a second OS process writing rows at a
//! fixed rate through its own adapter, and a connection pinning a WAL read transaction.

mod compare;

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
    FrameKind as TlKind, FrameRowWrite, IacBusAdapter, Mailbox, TransparencyLogAdapter,
};
use maos_spirit_abi::identity::{FrameKind, SpiritId};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};

/// `rows` of the PRD floor: a baseline run appends at least this many rows.
const MIN_ROWS_DEFAULT: u64 = 100_000;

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
    producers: usize,
    payload_bytes: usize,
    prefill: u64,
    prefill_from: Option<PathBuf>,
    bytes: bool,
    second_writer: bool,
    second_rate: f64,
    wal_reader: bool,
    allow_tmpfs: bool,
}

impl Cfg {
    fn parse(mut args: Args) -> Result<Self, String> {
        let cfg = Self {
            dir: args.take_opt("dir").map(PathBuf::from),
            rows: args.take("rows", MIN_ROWS_DEFAULT)?,
            min_secs: args.take("min-secs", 30.0)?,
            max_secs: args.take("max-secs", 3600.0)?,
            producers: args.take("producers", 4)?,
            payload_bytes: args.take("payload-bytes", 256)?,
            prefill: args.take("prefill", 0)?,
            prefill_from: args.take_opt("prefill-from").map(PathBuf::from),
            bytes: args.take_switch("bytes", true)?,
            second_writer: args.take_switch("second-writer", true)?,
            second_rate: args.take("second-writer-rate", 20.0)?,
            wal_reader: args.take_switch("wal-reader", true)?,
            allow_tmpfs: args.take_switch("allow-tmpfs", false)?,
        };
        args.finish()?;
        if cfg.producers == 0 || cfg.rows == 0 || cfg.second_rate <= 0.0 {
            return Err("--producers, --rows and --second-writer-rate must be positive".into());
        }
        Ok(cfg)
    }

    fn mode(&self) -> String {
        "baseline".into()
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
/// own: default flags plus `NOFOLLOW`, a 5000 ms busy timeout, then `PRAGMA journal_mode=WAL`.
/// The adapter sets no other pragma, so the per-connection `synchronous` and `secure_delete`
/// of this connection are the ones its writer connection has. (Spike builds also read both on
/// the adapter's own connection and refuse a difference.)
fn open_like_adapter(db: &Path) -> Result<Connection, String> {
    let conn =
        Connection::open_with_flags(db, OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW)
            .map_err(|e| format!("open {}: {e}", db.display()))?;
    conn.busy_timeout(Duration::from_millis(5000))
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
fn pin_wal_reader(db: &Path) -> Result<Connection, String> {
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

    fn go(&mut self) -> Result<(), String> {
        let stdin = self.child.stdin.as_mut().ok_or("no child stdin")?;
        stdin
            .write_all(b"go\n")
            .and_then(|()| stdin.flush())
            .map_err(|e| e.to_string())
    }

    /// Close its stdin (the stop signal) and return the rows it committed.
    fn finish(mut self) -> Result<(u64, u64), String> {
        drop(self.child.stdin.take());
        let mut line = String::new();
        self.out.read_line(&mut line).map_err(|e| e.to_string())?;
        let status = self.child.wait().map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("second writer exited with {status}"));
        }
        let report = serde_json::from_str::<Value>(line.trim()).ok();
        report
            .as_ref()
            .and_then(|v| Some((v["rows"].as_u64()?, v["busy_failures"].as_u64()?)))
            .ok_or_else(|| format!("second writer printed no row count: {line:?}"))
    }
}

fn cmd_second_writer(mut args: Args) -> Result<(), String> {
    let db = PathBuf::from(args.take_opt("db").ok_or("--db is required")?);
    let rate: f64 = args.take("rate", 20.0)?;
    args.finish()?;
    // A different boot nonce keeps kernel-minted frame ids apart from the parent's.
    let log = TransparencyLogAdapter::open(&db, 2).map_err(|e| format!("open: {e:?}"))?;
    println!("ready");
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    let go = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    {
        let (go, stop) = (Arc::clone(&go), Arc::clone(&stop));
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                if line.is_ok_and(|line| line == "go") {
                    go.store(true, Ordering::SeqCst);
                }
            }
            stop.store(true, Ordering::SeqCst); // EOF: the parent is done
        });
    }
    while !go.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(1));
    }
    // The pause follows each attempt. A writer that catches up a missed schedule writes back to
    // back for seconds, and the producers then wait out their own busy timeout: the run would
    // measure this loop, not the append path.
    let pause = Duration::from_secs_f64(1.0 / rate);
    let payload = vec![b's'; 128];
    // Against four saturating producers this writer can wait out its whole 5000 ms busy timeout;
    // the adapter then panics (the I2 halt). Here that is a measured event, not the end of the
    // run: count it, keep writing. A failed insert wrote nothing.
    std::panic::set_hook(Box::new(|_| {}));
    let (mut rows, mut busy_failures) = (0u64, 0u64);
    while !stop.load(Ordering::SeqCst) {
        // Not transactional: the insert autocommits before it returns.
        let attempt = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            log.insert_frame_event(
                TlKind::TelemetryEvent,
                2,
                None,
                "bench.second_writer",
                &payload,
                FrameOrigin::Kernel,
            )
        }));
        match attempt {
            Ok(_) => rows += 1,
            Err(_) => busy_failures += 1,
        }
        let due = Instant::now() + pause;
        while !stop.load(Ordering::SeqCst) {
            let now = Instant::now();
            if now >= due {
                break;
            }
            std::thread::sleep((due - now).min(Duration::from_millis(5)));
        }
    }
    println!(
        "{}",
        json!({ "rows": rows, "busy_failures": busy_failures })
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
    second_rows: Option<(u64, u64)>,
    rows_before: u64,
    rows_after: u64,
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
        let start = Instant::now();
        let mut producers = Vec::with_capacity(cfg.producers);
        for worker in 0..cfg.producers {
            let (adapter, stop, timed_out, committed) = (
                Arc::clone(&adapter),
                Arc::clone(&stop),
                Arc::clone(&timed_out),
                Arc::clone(&committed),
            );
            let pad = pad.clone();
            producers.push(tokio::spawn(async move {
                let mut lat = Vec::new();
                let (mut duplicates, mut errors, mut seq) = (0u64, 0u64, 0u64);
                while !stop.load(Ordering::Relaxed) {
                    seq += 1;
                    let frame = make_frame(seq, worker, &pad);
                    let began = Instant::now();
                    let result = adapter
                        .deliver_typed(frame, 0, None)
                        .await
                        .map(|write| write.into_inner());
                    let took = began.elapsed();
                    match result {
                        // E36-REQ-90: count only after the database commit. `deliver_typed`
                        // reaches `insert_routed_frame_correlated`, whose routed write runs in
                        // one `BEGIN IMMEDIATE` transaction and returns `Written` only after
                        // `transaction.commit()?` has returned; a failed commit panics (the
                        // I2 halt) instead of returning. So an `Ok(Written)` that comes back
                        // here is a committed row. (No DRR scheduler is installed, which would
                        // move the write to another thread.) The end-of-run row count through
                        // a fresh connection checks this claim.
                        Ok(FrameRowWrite::Written) => {
                            lat.push(took.as_nanos() as u64);
                            let n = committed.fetch_add(1, Ordering::Relaxed) + 1;
                            if n >= rows_goal && start.elapsed() >= min_run {
                                stop.store(true, Ordering::Relaxed);
                            }
                        }
                        Ok(_) => duplicates += 1,
                        Err(_) => errors += 1,
                    }
                    if start.elapsed() >= max_run {
                        timed_out.store(true, Ordering::Relaxed);
                        stop.store(true, Ordering::Relaxed);
                    }
                }
                (lat, duplicates, errors)
            }));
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
        let received_at_end = received.load(Ordering::Relaxed);
        let second_rows = second.map(SecondWriter::finish).transpose()?;
        let drain_until = Instant::now() + Duration::from_secs(2);
        while received.load(Ordering::Relaxed) < committed.load(Ordering::Relaxed)
            && Instant::now() < drain_until
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let rows_after = count_rows(db)?; // a fresh connection, the reader still pinned
        drop(reader);
        Ok(Measured {
            committed: committed.load(Ordering::Relaxed),
            duplicates,
            errors,
            lat_ns,
            elapsed,
            received_at_end,
            received_final: received.load(Ordering::Relaxed),
            timed_out: timed_out.load(Ordering::Relaxed),
            second_rows,
            rows_before,
            rows_after,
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

/// A sealer that signs nothing. Its manifest has the field set and field lengths of a real
/// `maos.audit-segment.v1` manifest with a signature block, so manifest bytes are realistic;
/// the digests are zero-filled because computing them is not what is measured.
#[derive(Debug)]
struct ThrowAwaySealer;

impl SegmentSealer for ThrowAwaySealer {
    fn seal(&self, request: &SegmentSealRequest) -> Result<SealedSegment, String> {
        let zeros = "0".repeat(64);
        let manifest = serde_json::to_vec_pretty(&json!({
            "schema_version": "maos.audit-segment.v1",
            "seq": request.seq,
            "file": request.file_name,
            "after_rowid": request.after_rowid,
            "first_rowid": request.first_rowid,
            "last_rowid": request.last_rowid,
            "row_count": request.row_count,
            "min_timestamp_ns": request.min_timestamp_ns,
            "max_timestamp_ns": request.max_timestamp_ns,
            "file_sha256": zeros,
            "content_digest": zeros,
            "merkle_root": zeros,
            "prev_manifest_sha256": request.prev_manifest_sha256,
            "signature_block": {
                "algorithm": "ed25519",
                "key_id": "0".repeat(16),
                "signature": "0".repeat(128),
            },
        }))
        .map_err(|e| e.to_string())?;
        Ok(SealedSegment {
            manifest,
            manifest_sha256: zeros,
        })
    }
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
    let store: u64 = tables.as_object().map_or(0, |tables| {
        tables
            .iter()
            .filter(|(name, _)| name.starts_with("tlog_"))
            .filter_map(|(_, bytes)| bytes.as_u64())
            .sum()
    });
    let salt = tables["tlog_salt"].as_u64();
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
            "salt_bytes_per_row": salt.map(|bytes| bytes as f64 / rows as f64),
            "tree_store_bytes_per_row": (store > 0).then(|| store as f64 / rows as f64),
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

    let m = measure(&cfg, &tl, &db)?;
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
    let (second_rows, second_busy) = m.second_rows.unwrap_or((0, 0));
    let delta = m.rows_after.saturating_sub(m.rows_before);
    if m.rows_after < m.rows_before || delta != m.committed + second_rows {
        failures.push(format!(
            "row count mismatch: database grew by {delta} rows, harness counted {} committed + {second_rows} second-writer",
            m.committed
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
            "second_writer": cfg.second_writer, "second_writer_rate": cfg.second_rate,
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
        },
        "rows": {
            "before": m.rows_before, "after": m.rows_after,
            "second_writer": second_rows, "second_writer_busy_failures": second_busy,
            "prefill": prefill_rows,
        },
        "bytes": bytes,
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
        other => Err(format!(
            "unknown subcommand {other:?}; use run, compare or second-writer (see the record docs/testing/e36-audit-baseline.md)"
        )),
    });
    result.unwrap_or_else(|error| {
        eprintln!("audit_append_harness: {error}");
        ExitCode::from(2)
    })
}
