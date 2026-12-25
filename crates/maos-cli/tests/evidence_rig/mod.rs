//! A real Transparency Log, evidence store and exporter over a temporary directory, shared by the
//! tests of stories 36.4 and 36.6. The log is the production adapter, the sealer the Host's, the
//! evidence signer the Host's over a seed; the bundles are what `maosctl audit export-evidence`
//! writes. Nothing here is a mock of what is tested.
//!
//! (The same rig, in a smaller form, stands in `maos-bin/tests/evidence_export_36_3.rs`; that file
//! belongs to story 36.3 and is not edited here.)
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use maos_audit::host_signer::{pins_from_state, HostEvidenceSigner};
use maos_audit::signature::SignaturePolicy;
use maos_audit::trust_file::TrustFile;
use maos_cli::audit_rotation::DaemonSealer;
use maos_domain::invariants::i3::FrameOrigin;
use maos_iac::adapter::transparency_log::{
    EvidenceMode, EvidenceStart, ExportError, ExportOutcome, ExportRequest, FrameKind, Stop,
    TransparencyLogAdapter,
};
use maos_tlog::bundle::{index_signed_message, render_index_signature};
use maos_tlog::receipt::key_id;
use maos_tlog::signer::{Purpose, Signer};
use maos_tlog::{open_log_connection, origin_of, read_state, signer_state, LogRole};
use serde_json::{json, Value};

pub const SEED: [u8; 32] = [0x36; 32];
pub const DAY_NS: u64 = 86_400_000_000_000;

pub struct Rig {
    pub dir: tempfile::TempDir,
    pub audit: PathBuf,
    pub db: PathBuf,
    pub tl: Arc<TransparencyLogAdapter>,
    pub signer: Arc<HostEvidenceSigner>,
}

pub fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos() as u64
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Rig {
    pub fn new() -> Self {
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

    /// `count` rows; the frame ids are returned in append order.
    pub fn append(&self, count: usize) -> Vec<[u8; 16]> {
        (0..count)
            .map(|n| {
                let _ = self.tl.insert_frame_event(
                    FrameKind::TelemetryEvent,
                    7,
                    None,
                    "test.row",
                    format!("row {n}").as_bytes(),
                    FrameOrigin::Kernel,
                );
                self.tl.last_frame_id()
            })
            .collect()
    }

    pub fn start(&self) {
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
    pub fn settle(&self) {
        for _ in 0..60 {
            let report = self.tl.run_cycle(&|| false).expect("cycle");
            if self.done() && !matches!(report.stop, Stop::AttemptsExhausted | Stop::Interrupted) {
                return;
            }
        }
        panic!("the backfill did not end");
    }

    /// Export to `name` under the rig's directory, with an optional entries file and an optional
    /// earlier head note (`--since`).
    pub fn export_with(
        &self,
        name: &str,
        audit_bundle: Option<&Path>,
        since: Option<Vec<u8>>,
    ) -> Result<(PathBuf, ExportOutcome), ExportError> {
        let out = self.dir.path().join(name);
        let audit = self.audit.clone();
        let signer = &self.signer;
        let check = |note: &[u8]| maos_cli::evidence::check_own_head(signer, &audit, note);
        let mut request = ExportRequest::new(out.clone(), &check);
        request.wait = std::time::Duration::ZERO;
        request.audit_bundle = audit_bundle.map(Path::to_path_buf);
        request.since = since;
        self.tl.export_evidence(&request).map(|outcome| (out, outcome))
    }

    pub fn export(&self, name: &str, audit_bundle: Option<&Path>) -> PathBuf {
        self.export_with(name, audit_bundle, None)
            .unwrap_or_else(|e| panic!("export {name}: {} {e}", e.code()))
            .0
    }

    /// The trust file of this Host, written where no bundle is.
    pub fn trust(&self) -> PathBuf {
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

    /// The 16 bytes of this log's id.
    pub fn log_id(&self) -> [u8; 16] {
        match signer_state::read(&self.audit) {
            signer_state::ReadOutcome::State(state) => state.log_id,
            other => panic!("{other:?}"),
        }
    }

    /// The origin of this log.
    pub fn origin(&self) -> String {
        match signer_state::read(&self.audit) {
            signer_state::ReadOutcome::State(state) => origin_of(&state.log_id),
            other => panic!("{other:?}"),
        }
    }

    /// The standalone verifier, with the trust file and optionally the auditor's earlier head.
    /// Returns the exit status, the JSON verdict and the text.
    pub fn verify(
        &self,
        bundle: &Path,
        earlier: Option<&Path>,
        text_report: bool,
    ) -> (i32, Value, String) {
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tools/verify-evidence/verify.py");
        let mut command = Command::new("python3");
        command.arg(script).arg("--trust").arg(self.trust());
        if !text_report {
            command.arg("--json");
        }
        if let Some(note) = earlier {
            command.arg("--consistent-with").arg(note);
        }
        let out = command.arg(bundle).output().expect("python3 runs");
        let shown = String::from_utf8_lossy(&out.stdout).into_owned();
        let verdict = serde_json::from_str(&shown).unwrap_or(Value::Null);
        (out.status.code().expect("an exit status"), verdict, shown)
    }

    /// The signed note and root the store holds for a head of `size`.
    pub fn head_note(&self, size: i64) -> (String, [u8; 32]) {
        let conn = open_log_connection(&self.db, LogRole::ReadOnly).expect("reader");
        let (note, root): (String, Vec<u8>) = conn
            .query_row(
                "SELECT note, root FROM tlog_checkpoint WHERE size = ?1",
                [size],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("a stored head");
        (note, root.try_into().expect("32 bytes"))
    }

    /// A write connection to the live log (the tree-store tables carry no writer trigger).
    pub fn writer(&self) -> rusqlite::Connection {
        open_log_connection(&self.db, LogRole::Live).expect("writer")
    }

    /// The entry the log's row of `frame` gives (`audit-bundle.v1.json` form).
    pub fn entry(&self, frame: &[u8; 16]) -> Value {
        let conn = open_log_connection(&self.db, LogRole::ReadOnly).expect("reader");
        let (ts, pid, boot, intent, payload): (i64, i64, i64, String, Option<Vec<u8>>) = conn
            .query_row(
                "SELECT timestamp_ns, spirit_pid, boot_nonce, intent, payload_redacted
                 FROM transparency_log WHERE frame_id = ?1",
                [frame.as_slice()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .expect("the row of the frame");
        json!({
            "frame_id": hex(frame),
            "timestamp_ns": ts,
            "spirit_pid": pid,
            "boot_nonce": boot,
            "kind": "telemetry.event",
            "intent": intent,
            "payload": String::from_utf8_lossy(&payload.unwrap_or_default()),
        })
    }

    /// A schema v1 audit bundle file of `entries`, written outside any bundle.
    pub fn entries_file(&self, name: &str, entries: &[Value]) -> PathBuf {
        let path = self.dir.path().join(format!("{name}.json"));
        let bundle = json!({
            "schema_version": "maos.audit-bundle.v1",
            "entries": entries,
            "i12_digest_refs": [],
            "i11_distilled_content": [],
        });
        std::fs::write(&path, serde_json::to_vec(&bundle).expect("json")).expect("entries");
        path
    }

    /// Replace members of a directory bundle and sign the index again with the Host's own key: what
    /// a Host that rewrote a row (or added a tail record) would ship. A member not listed yet is
    /// added to the inventory.
    pub fn rewrite(&self, bundle: &Path, members: &[(&str, Vec<u8>)]) {
        let index_path = bundle.join("evidence.json");
        let mut index: Value =
            serde_json::from_slice(&std::fs::read(&index_path).expect("index")).expect("json");
        for (name, bytes) in members {
            std::fs::write(bundle.join(name), bytes).expect("member");
            let files = index["files"].as_array_mut().expect("files");
            let entry = json!({
                "path": name,
                "sha256": maos_audit::release_verify::sha256_hex(bytes),
                "bytes": bytes.len(),
            });
            match files.iter_mut().find(|f| f["path"] == *name) {
                Some(slot) => *slot = entry,
                None => files.push(entry),
            }
        }
        index["files"]
            .as_array_mut()
            .expect("files")
            .sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
        let mut bytes = serde_json::to_vec(&index).expect("index json");
        bytes.push(b'\n');
        std::fs::write(&index_path, &bytes).expect("index");
        let signature = self
            .signer
            .sign(Purpose::Index, &index_signed_message(&bytes))
            .expect("sign")
            .into_iter()
            .next()
            .expect("one signature");
        std::fs::write(
            bundle.join("evidence.json.sig"),
            render_index_signature(&key_id(&signature.public_key), &signature.signature),
        )
        .expect("signature");
    }
}
