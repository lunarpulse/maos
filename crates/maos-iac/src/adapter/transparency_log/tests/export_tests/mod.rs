//! Tests of story 36.3 at the adapter: what an export writes, what it refuses, how it publishes
//! against a scrub from another process and what it leaves behind when it dies. The fixtures build a
//! log over real files, activate the evidence store through `start_evidence` and sign with a real
//! Ed25519 key that can be taken away. The standalone verifier is run on these bundles by
//! `maos-bin/tests/evidence_export_36_3.rs`; here the bundle is read as bytes.

use super::scrub_tests::{scrub, Fx, Row};
use super::*;
use maos_tlog::signer_state::{self, Head, Phase, ReadOutcome};
use maos_tlog::{KeySignature, Purpose, SignedHead, Signer};
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

mod bundle;
mod cleanup;
mod race;
mod refusals;

/// The seed of the evidence key every fixture and every child process uses.
pub(super) const SEED: u8 = 0x36;

/// An evidence key that can be taken away, and the signer file writer of the Host's signer.
pub(super) struct Key {
    pair: Ed25519KeyPair,
    pub available: AtomicBool,
    dir: PathBuf,
}

impl Key {
    pub fn new(dir: &Path) -> Arc<Self> {
        Arc::new(Self {
            pair: Ed25519KeyPair::from_seed_unchecked(&[SEED; 32]).expect("seed"),
            available: AtomicBool::new(true),
            dir: dir.to_path_buf(),
        })
    }
}

impl Signer for Key {
    fn sign(&self, _purpose: Purpose<'_>, message: &[u8]) -> Result<Vec<KeySignature>, String> {
        if !self.available.load(Ordering::SeqCst) {
            return Err("the evidence key was removed".into());
        }
        Ok(vec![KeySignature {
            public_key: self
                .pair
                .public_key()
                .as_ref()
                .try_into()
                .map_err(|_| "key")?,
            signature: self
                .pair
                .sign(message)
                .as_ref()
                .try_into()
                .map_err(|_| "signature")?,
        }])
    }

    fn persist_state(&self, head: &SignedHead<'_>) -> Result<(), String> {
        let ReadOutcome::State(mut state) = signer_state::read(&self.dir) else {
            return Err("no signer state".into());
        };
        state.phase = Phase::Active;
        state.last = Some(Head {
            size: head.size,
            root: *head.root,
            frontier: head.frontier.to_vec(),
        });
        signer_state::write(&self.dir, &state).map_err(|e| e.to_string())
    }
}

/// The Host's check of a head, as far as an adapter test can make it: the size line of the note and
/// the root the store keeps for that size. (The verifier's `verify_strict` is the job of the
/// maos-bin test, which has the signature code.)
pub(super) fn check_from_store(db: &Path, note: &[u8]) -> Result<(u64, [u8; 32]), String> {
    let text = std::str::from_utf8(note).map_err(|e| e.to_string())?;
    let size: u64 = text
        .lines()
        .nth(1)
        .ok_or("the note has no size line")?
        .parse()
        .map_err(|_| "the size line is not a number")?;
    let conn = open_log_connection(db, LogRole::ReadOnly).map_err(|e| e.to_string())?;
    let root: Vec<u8> = conn
        .query_row(
            "SELECT root FROM tlog_checkpoint WHERE size = ?1",
            [i64::try_from(size).map_err(|e| e.to_string())?],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok((
        size,
        root.try_into().map_err(|_| "the root is not 32 bytes")?,
    ))
}

/// What a test changes in the default request.
#[derive(Default)]
pub(super) struct Opts<'a> {
    pub observer: Option<&'a dyn Fn(ExportStage, u32)>,
    pub limit: Option<u64>,
    pub wait: Option<Duration>,
    pub audit_bundle: Option<PathBuf>,
}

/// A log with an evidence store started over it, and a directory the bundles go to.
pub(super) struct Ex {
    pub fx: Fx,
    pub key: Arc<Key>,
    pub out: PathBuf,
}

impl Ex {
    /// A dormant log with a sealer; nothing is started yet.
    pub fn new() -> Self {
        let fx = Fx::dormant();
        let key = Key::new(fx.dir.path());
        let out = fx.dir.path().join("bundles");
        std::fs::create_dir_all(&out).expect("bundles dir");
        Self { fx, key, out }
    }

    /// As [`Ex::new`], with the segment sealer of the expiry fixtures: its manifests name their row
    /// ids and carry a signature its verifier accepts, which an expiry requires.
    pub fn with_expiry_sealer() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = dir.path().join("transparency.sqlite");
        let log = super::scrub_tests::open_adapter(&db);
        log.install_segment_sealer(super::expiry_tests::TestSealer::new())
            .expect("sealer");
        let fx = Fx {
            dir,
            db,
            log,
            signer: super::scrub_tests::TestSigner::new(5),
            cycle_key: super::scrub_tests::TestSigner::new(5),
            sealer: super::scrub_tests::TestSealer::new(),
        };
        let key = Key::new(fx.dir.path());
        let out = fx.dir.path().join("bundles");
        std::fs::create_dir_all(&out).expect("bundles dir");
        Self { fx, key, out }
    }

    /// Activate the store (the rows already in the log are backfilled), without leafing any row.
    pub fn start(&self) {
        match self
            .fx
            .log
            .start_evidence(EvidenceMode::Activate, self.key.clone(), &|| Ok(()))
            .expect("start")
        {
            EvidenceStart::Running { .. } => {}
            other => panic!("the evidence store did not start: {other:?}"),
        }
    }

    /// Run the cycle until the backfill has ended and a head covers every row.
    pub fn settle(&self) {
        for _ in 0..40 {
            let report = self.fx.log.run_cycle(&|| false).expect("cycle");
            if self.fx.state().backfill_done
                && !matches!(report.stop, Stop::AttemptsExhausted | Stop::Interrupted)
            {
                return;
            }
        }
        panic!("the backfill did not end");
    }

    /// `n` rows with sentinels in every committed column, ids from the current end.
    pub fn put(&self, numbers: std::ops::RangeInclusive<u8>) -> Vec<Row> {
        numbers
            .map(|n| {
                let row = Row::sentinel(n);
                self.fx.put(&row);
                row
            })
            .collect()
    }

    /// Export `name` with the default request.
    pub fn export(&self, name: &str) -> Result<ExportOutcome, ExportError> {
        self.export_opts(name, Opts::default())
    }

    pub fn export_opts(&self, name: &str, opts: Opts<'_>) -> Result<ExportOutcome, ExportError> {
        let db = self.fx.db.clone();
        let check = move |note: &[u8]| check_from_store(&db, note);
        let mut request = ExportRequest::new(self.out.join(name), &check);
        // A test never waits for a backfill that nothing advances.
        request.wait = opts.wait.unwrap_or(Duration::ZERO);
        request.observer = opts.observer;
        if let Some(limit) = opts.limit {
            request.archive_member_limit = limit;
        }
        request.audit_bundle = opts.audit_bundle;
        self.fx.log.export_evidence(&request)
    }

    /// Nothing of an export is left: no public name, no `.partial`, no spool, no marker.
    pub fn assert_nothing_left(&self) {
        let left: Vec<String> = std::fs::read_dir(&self.out)
            .expect("bundles dir")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        assert!(left.is_empty(), "an export left {left:?}");
        let markers = std::fs::read_dir(self.fx.dir.path().join(maos_tlog::partials::EXPORTS_DIR))
            .map(|d| {
                d.filter_map(Result::ok)
                    .filter(|e| e.file_name().to_string_lossy().ends_with(".marker"))
                    .count()
            })
            .unwrap_or(0);
        assert_eq!(markers, 0, "an export left its marker");
    }

    pub fn bundle(&self, name: &str) -> Bundle {
        Bundle {
            root: self.out.join(name),
        }
    }
}

/// A bundle in directory form.
pub(super) struct Bundle {
    pub root: PathBuf,
}

impl Bundle {
    pub fn bytes(&self, member: &str) -> Vec<u8> {
        std::fs::read(self.root.join(member)).unwrap_or_else(|e| panic!("{member}: {e}"))
    }

    pub fn text(&self, member: &str) -> String {
        String::from_utf8(self.bytes(member)).expect("utf-8")
    }

    pub fn index(&self) -> serde_json::Value {
        serde_json::from_slice(&self.bytes("evidence.json")).expect("index json")
    }

    /// Every file under the bundle, relative, sorted.
    pub fn names(&self) -> Vec<String> {
        fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).expect("dir") {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    walk(&path, base, out);
                } else {
                    out.push(
                        path.strip_prefix(base)
                            .expect("inside")
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &self.root, &mut out);
        out.sort();
        out
    }

    /// The lines of `rows.jsonl` as JSON values.
    pub fn rows(&self) -> Vec<serde_json::Value> {
        self.text("rows.jsonl")
            .lines()
            .map(|l| serde_json::from_str(l).expect("row line"))
            .collect()
    }

    /// Every byte of every member, for a scan.
    pub fn everything(&self) -> Vec<u8> {
        self.names().iter().flat_map(|n| self.bytes(n)).collect()
    }
}

pub(super) fn contains(haystack: &[u8], needle: &str) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
}

pub(super) fn scrub_row(ex: &Ex, row: &Row) {
    scrub(&ex.fx, &row.frame_id, 3);
}
