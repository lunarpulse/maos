#![forbid(unsafe_code)]

//! Story 37.4 — the witness workers of a Host, over the real adapter: a hung witness delays no head, export or
//! other witness; an export shares the request in flight; with no witness a Host says it is not externally
//! witnessed; and a Host never witnesses itself. The exchange itself is held to the frozen scenarios in
//! `maos-tlog`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ed25519_dalek::{Signer as _, SigningKey};
use maos_audit::cosignature::CosignatureVerifier;
use maos_audit::host_signer::{pins_from_state, HostEvidenceSigner};
use maos_audit::signature::SignaturePolicy;
use maos_audit::trust_file::TrustFile;
use maos_bin::witness_host::{refuse_self, refuse_urls};
use maos_cli::audit_rotation::DaemonSealer;
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::outbound_declaration::Declarations;
use maos_iac::adapter::transparency_log::{
    EvidenceMode, EvidenceStart, ExportError, ExportOutcome, ExportRequest, ExportedWitness,
    FrameKind, Stop, TransparencyLogAdapter,
};
use maos_tlog::exchange::{NoReply, Reply, Transport, Witness};
use maos_tlog::signer::Signer;
use maos_tlog::witness::{
    checkpoint_of, ed25519_message, CosignatureType, SignatureLine, WitnessKey,
};
use maos_tlog::{open_log_connection, origin_of, read_state, signer_state, LogRole};

const SEED: [u8; 32] = [0x36; 32];

struct Rig {
    dir: tempfile::TempDir,
    audit: PathBuf,
    db: PathBuf,
    tl: Arc<TransparencyLogAdapter>,
    signer: Arc<HostEvidenceSigner>,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let audit = dir.path().join("audit");
        std::fs::create_dir_all(&audit).expect("audit dir");
        let db = audit.join("transparency.sqlite");
        let tl = Arc::new(
            TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 0x36).expect("open"),
        );
        tl.install_segment_sealer(Arc::new(DaemonSealer::new(SEED, None, None)))
            .expect("sealer");
        let signer = Arc::new(HostEvidenceSigner::new(
            audit.clone(),
            None,
            Box::new(|| Ok(SEED)),
        ));
        Self {
            dir,
            audit,
            db,
            tl,
            signer,
        }
    }

    /// `count` rows, the frame ids returned.
    fn append(&self, count: usize) {
        for n in 0..count {
            let _ = self.tl.insert_frame_event(
                FrameKind::TelemetryEvent,
                7,
                None,
                "test.row",
                format!("row {n}").as_bytes(),
                FrameOrigin::Kernel,
            );
        }
    }

    fn start(&self) {
        let recorder = Arc::clone(&self.signer);
        match self
            .tl
            .start_evidence(
                EvidenceMode::Activate,
                Arc::clone(&self.signer) as Arc<dyn Signer + Send + Sync>,
                &move || recorder.record_keys(),
            )
            .expect("start")
        {
            EvidenceStart::Running { .. } => {}
            other => panic!("the evidence store did not start: {other:?}"),
        }
    }

    fn done(&self) -> bool {
        let conn = open_log_connection(&self.db, LogRole::ReadOnly).expect("reader");
        read_state(&conn)
            .expect("state")
            .is_some_and(|s| s.backfill_done)
    }

    /// Cycle until the backfill ended and the tree reaches every row.
    fn settle(&self) {
        for _ in 0..60 {
            let report = self.tl.run_cycle(&|| false).expect("cycle");
            if self.done() && !matches!(report.stop, Stop::AttemptsExhausted | Stop::Interrupted) {
                return;
            }
        }
        panic!("the backfill did not end");
    }

    fn export_checked(
        &self,
        out: &Path,
        check_signer: &HostEvidenceSigner,
    ) -> Result<ExportOutcome, ExportError> {
        let audit = self.audit.clone();
        let check = |note: &[u8]| maos_cli::evidence::check_own_head(check_signer, &audit, note);
        let mut request = ExportRequest::new(out.to_path_buf(), &check);
        request.wait = std::time::Duration::ZERO;
        self.tl.export_evidence(&request)
    }

    /// The trust file of this Host, written where the bundle is not.
    fn trust(&self) -> PathBuf {
        let state = match signer_state::read(&self.audit) {
            signer_state::ReadOutcome::State(state) => state,
            other => panic!("{other:?}"),
        };
        let origin = origin_of(&state.log_id);
        let pins = pins_from_state(&origin, &state).expect("pins");
        let file = TrustFile::for_host(&origin, pins, &SignaturePolicy::default())
            .expect("trust file")
            .render()
            .expect("render");
        let outside = self.dir.path().join("auditor");
        std::fs::create_dir_all(&outside).expect("auditor dir");
        let path = outside.join("trust.json");
        std::fs::write(&path, file).expect("trust");
        path
    }

    fn verify(&self, bundle: &Path) -> (i32, serde_json::Value, String) {
        let script =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/verify-evidence/verify.py");
        let out = Command::new("python3")
            .arg(script)
            .arg("--trust")
            .arg(self.trust())
            .arg("--json")
            .arg(bundle)
            .output()
            .expect("python3 runs");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let verdict = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
        (out.status.code().expect("an exit status"), verdict, text)
    }
}

/// A loopback witness in process: it cosigns whatever note it is sent, after `delay`.
struct Cosigner {
    key: SigningKey,
    name: String,
    delay: Duration,
    posts: Arc<AtomicUsize>,
}

fn key_of(name: &str) -> (SigningKey, WitnessKey) {
    let key = SigningKey::from_bytes(&[name.len() as u8; 32]);
    let public = WitnessKey {
        name: name.to_owned(),
        kind: CosignatureType::Ed25519,
        public_key: key.verifying_key().to_bytes().to_vec(),
    };
    (key, public)
}

impl Transport for Cosigner {
    fn post(&mut self, _url: &str, body: &[u8]) -> Result<Reply, NoReply> {
        self.posts.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(self.delay);
        let body = std::str::from_utf8(body).expect("utf-8");
        let note = &body[body.find("\n\n").expect("the blank line") + 2..];
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_secs();
        let text = checkpoint_of(note).expect("a note").text;
        let mut payload = key_of(&self.name).1.key_id().to_vec();
        payload.extend_from_slice(&time.to_be_bytes());
        payload.extend_from_slice(&self.key.sign(&ed25519_message(time, text)).to_bytes());
        let line = SignatureLine {
            name: self.name.clone(),
            payload,
        };
        Ok(Reply {
            status: 200,
            retry_after_secs: None,
            body: line.encode().into_bytes(),
        })
    }
}

/// Start the worker of `name`; it answers after `delay`. Returns the count of its POSTs.
fn worker(
    rig: &Rig,
    name: &str,
    delay: Duration,
    export_wait: Duration,
    shutdown: &Arc<AtomicBool>,
) -> Arc<AtomicUsize> {
    let posts = Arc::new(AtomicUsize::new(0));
    let (key, public) = key_of(name);
    let config = Witness {
        name: name.to_owned(),
        keys: vec![public],
        url: "http://127.0.0.1:1".to_owned(),
        interval_secs: 3600,
    };
    let mut transport = Cosigner {
        key,
        name: name.to_owned(),
        delay,
        posts: Arc::clone(&posts),
    };
    let asks = rig.tl.witness_mailbox(name, export_wait);
    let (tl, shutdown) = (Arc::clone(&rig.tl), Arc::clone(shutdown));
    std::thread::spawn(move || {
        tl.run_witness_loop(
            &config,
            &mut transport,
            &CosignatureVerifier,
            &asks,
            &shutdown,
            &|line| eprintln!("witness: {line}"),
        );
    });
    posts
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn named<'a>(outcome: &'a ExportOutcome, name: &str) -> &'a ExportedWitness {
    outcome
        .witnesses
        .iter()
        .find(|w| w.name == name)
        .unwrap_or_else(|| panic!("no {name} in {:?}", outcome.witnesses))
}

#[test]
fn a_witness_that_never_answers_delays_no_head_no_export_and_no_other_witness() {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    rig.append(5);
    rig.settle();
    let shutdown = Arc::new(AtomicBool::new(false));
    let wait = Duration::from_secs(3);
    let hung = worker(
        &rig,
        "w.example/hung",
        Duration::from_secs(3600),
        wait,
        &shutdown,
    );
    let answering = worker(&rig, "w.example/answering", Duration::ZERO, wait, &shutdown);
    until("both first requests", || {
        hung.load(Ordering::SeqCst) == 1 && answering.load(Ordering::SeqCst) == 1
    });
    // Appends and heads go on while one request is out.
    rig.append(5);
    rig.settle();

    let out = rig.dir.path().join("bundle");
    let started = Instant::now();
    let outcome = rig.export_checked(&out, &rig.signer).expect("export");
    assert!(
        started.elapsed() < wait + Duration::from_secs(10),
        "the export waited {:?}",
        started.elapsed()
    );
    let answered = named(&outcome, "w.example/answering");
    assert_eq!(
        (answered.on_head, answered.answer.as_deref()),
        (true, Some("cosigned"))
    );
    let silent = named(&outcome, "w.example/hung");
    assert_eq!(
        (silent.on_head, silent.answer.as_deref()),
        (false, Some("no answer"))
    );
    assert_eq!(
        hung.load(Ordering::SeqCst),
        1,
        "never a second request beside it"
    );
    let report = maos_cli::evidence::export_report(&outcome);
    assert_eq!(report["witness"], "externally witnessed");
    // The E36 verifier reads a note with a witness line as it read the Host's own.
    let (code, _, text) = rig.verify(&out);
    assert_eq!(code, 0, "{text}");
    shutdown.store(true, Ordering::SeqCst);
}

#[test]
fn an_export_takes_the_answer_of_the_request_already_out() {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    rig.append(5);
    rig.settle();
    let shutdown = Arc::new(AtomicBool::new(false));
    let posts = worker(
        &rig,
        "w.example/slow",
        Duration::from_secs(3),
        Duration::from_secs(20),
        &shutdown,
    );
    until("the first request", || posts.load(Ordering::SeqCst) == 1);
    let outcome = rig
        .export_checked(&rig.dir.path().join("bundle"), &rig.signer)
        .expect("export");
    let slow = named(&outcome, "w.example/slow");
    assert_eq!(
        (slow.on_head, slow.answer.as_deref()),
        (true, Some("cosigned"))
    );
    assert_eq!(posts.load(Ordering::SeqCst), 1, "one POST for both");
    shutdown.store(true, Ordering::SeqCst);
}

#[test]
fn a_host_with_no_witness_says_it_is_not_externally_witnessed() {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    rig.append(5);
    rig.settle();
    let out = rig.dir.path().join("bundle");
    let outcome = rig.export_checked(&out, &rig.signer).expect("export");
    assert!(outcome.witnesses.is_empty());
    let report = maos_cli::evidence::export_report(&outcome);
    assert_eq!(report["witness"], "not externally witnessed");
    let (status, lines) = rig.tl.witness_status().expect("status");
    assert_eq!(status["witness_status"], "none_configured");
    assert!(lines.is_empty());
}

#[test]
fn a_submission_url_is_https_or_a_declared_loopback() {
    let witness = |url: &str| Witness {
        name: "w.example/w1".to_owned(),
        keys: Vec::new(),
        url: url.to_owned(),
        interval_secs: 300,
    };
    let none = Declarations::default();
    let declared = Declarations::parse("witness=http://127.0.0.1:8080").expect("declaration");
    assert!(refuse_urls(&[witness("https://w.example/log")], &none).is_ok());
    assert!(refuse_urls(&[witness("http://127.0.0.1:8080/log")], &declared).is_ok());
    for (url, declarations) in [
        ("http://127.0.0.1:8080/log", &none),
        ("http://127.0.0.1:8081/log", &declared),
        ("http://w.example:8080/log", &declared),
        ("ftp://w.example/log", &declared),
    ] {
        assert!(refuse_urls(&[witness(url)], declarations).is_err(), "{url}");
    }
}

#[test]
fn a_witness_that_is_this_host_is_refused() {
    let rig = Rig::new();
    let keys: Vec<Vec<u8>> = rig
        .signer
        .current_keys()
        .expect("keys")
        .iter()
        .map(|k| k.public_key.to_vec())
        .collect();
    assert_eq!(keys.len(), 2, "the evidence key and the manifest key");
    let witness = |name: &str, public_key: Vec<u8>| Witness {
        name: name.to_owned(),
        keys: vec![WitnessKey {
            name: name.to_owned(),
            kind: CosignatureType::Ed25519,
            public_key,
        }],
        url: "https://w.example/log".to_owned(),
        interval_secs: 300,
    };
    let origin = origin_of(&[7; 16]);
    for key in &keys {
        let refused = refuse_self(
            &[witness("w.example/w1", key.clone())],
            &keys,
            Some(&origin),
        );
        assert!(refused.is_err_and(|why| why.contains("cannot witness itself")));
    }
    let refused = refuse_self(&[witness(&origin, vec![1; 32])], &keys, Some(&origin));
    assert!(refused.is_err_and(|why| why.contains("own origin")));
    assert!(refuse_self(
        &[witness("w.example/w1", vec![1; 32])],
        &keys,
        Some(&origin)
    )
    .is_ok());
}
