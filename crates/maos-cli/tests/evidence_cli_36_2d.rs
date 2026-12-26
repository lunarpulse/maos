//! Story 36.2-D: `maosctl audit checkpoint`, `resume` and `new-origin` against a real store on a
//! scratch home. The store is activated and signed by the adapter with the same key the commands
//! read (`MAOS_AUDIT_KEY`), as a stopped Host leaves it.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use maos_audit::host_signer::HostEvidenceSigner;
use maos_domain::invariants::i3::FrameOrigin;
use maos_iac::adapter::transparency_log::{
    open_log_connection, signer_state, EvidenceMode, FrameKind, LogRole, TransparencyLogAdapter,
};

const SEED: [u8; 32] = [0x61; 32];

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("home");
        let key = dir.path().join("audit-signing.key");
        let seed_hex: String = SEED.iter().map(|b| format!("{b:02x}")).collect();
        std::fs::write(&key, seed_hex).expect("key");
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).expect("mode");
        }
        std::fs::create_dir_all(dir.path().join("home/audit")).expect("audit dir");
        Self { dir }
    }

    fn audit(&self) -> PathBuf {
        self.dir.path().join("home/audit")
    }

    fn db(&self) -> PathBuf {
        self.audit().join("transparency.sqlite")
    }

    fn signer(&self) -> Arc<HostEvidenceSigner> {
        Arc::new(HostEvidenceSigner::new(
            self.audit(),
            None,
            Box::new(|| Ok(SEED)),
        ))
    }

    /// A store with two signed heads (30 and 45 leaves), left as a stopped Host leaves it.
    fn two_heads(&self) {
        let log = TransparencyLogAdapter::open(&self.db(), 1).expect("log");
        let append = |n: usize| {
            for i in 0..n {
                let _ = log.insert_frame_event(
                    FrameKind::TelemetryEvent,
                    0,
                    None,
                    "test.row",
                    format!("row {i}").as_bytes(),
                    FrameOrigin::Kernel,
                );
            }
        };
        append(30);
        let signer = self.signer();
        let recorder = Arc::clone(&signer);
        log.start_evidence(EvidenceMode::Activate, signer, &move || {
            recorder.record_keys()
        })
        .expect("start");
        log.run_cycle(&|| false).expect("first head");
        append(15);
        log.run_cycle(&|| false).expect("second head");
        log.release_cycle_lock();
    }

    fn maosctl(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_maosctl"))
            .args(args)
            .env("HOME", self.dir.path())
            .env("MAOS_HOME", self.dir.path().join("home"))
            .env("XDG_CONFIG_HOME", self.dir.path().join("config"))
            .env("XDG_DATA_HOME", self.dir.path().join("data"))
            .env("MAOS_AUDIT_KEY", self.dir.path().join("audit-signing.key"))
            .env_remove("MAOS_REGION_HOME")
            .output()
            .expect("run maosctl")
    }

    fn query<T: rusqlite::types::FromSql>(&self, sql: &str) -> T {
        open_log_connection(&self.db(), LogRole::ReadOnly)
            .expect("reader")
            .query_row(sql, [], |r| r.get(0))
            .expect("query")
    }

    /// The signed note of the head of `size`, written where `resume --head` reads it.
    fn note_of(&self, size: i64) -> PathBuf {
        let note: String = open_log_connection(&self.db(), LogRole::ReadOnly)
            .expect("reader")
            .query_row(
                "SELECT note FROM tlog_checkpoint WHERE size = ?1",
                [size],
                |r| r.get(0),
            )
            .expect("a head");
        let path = self.dir.path().join(format!("head-{size}.txt"));
        std::fs::write(&path, note).expect("note");
        path
    }
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn path_arg(path: &Path) -> &str {
    path.to_str().expect("utf-8 path")
}

#[test]
fn new_origin_finishes_in_one_command_with_a_signed_head_and_keeps_the_old_store() {
    let home = Home::new();
    home.two_heads();
    let old: Vec<u8> = home.query("SELECT log_id FROM tlog_state");

    let done = home.maosctl(&["audit", "new-origin"]);
    assert!(done.status.success(), "{}", text(&done));
    assert!(text(&done).contains("backfill finished"), "{}", text(&done));

    let new: Vec<u8> = home.query("SELECT log_id FROM tlog_state");
    assert_ne!(new, old);
    assert_eq!(home.query::<i64>("SELECT backfill_done FROM tlog_state"), 1);
    assert!(home.query::<i64>("SELECT count(*) FROM tlog_checkpoint") >= 1);
    assert_eq!(
        home.query::<i64>("SELECT count(*) FROM tlog_receipt WHERE kind = 'backfill'"),
        1
    );
    let retired = std::fs::read_dir(home.audit())
        .expect("audit dir")
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    assert!(
        retired.iter().any(|n| n.starts_with("tlog-store.retired-")),
        "{retired:?}"
    );
    assert!(
        retired
            .iter()
            .any(|n| n.contains("tlog-signer.state.retired-")),
        "{retired:?}"
    );

    // The new origin is healthy: a checkpoint over it signs and answers.
    let head = home.maosctl(&["audit", "checkpoint"]);
    assert!(head.status.success(), "{}", text(&head));
}

#[test]
fn resume_below_the_latest_head_needs_the_flag_and_names_what_it_abandoned() {
    let home = Home::new();
    home.two_heads();
    let earlier = home.note_of(30);

    let refused = home.maosctl(&["audit", "resume", "--head", path_arg(&earlier)]);
    assert_eq!(refused.status.code(), Some(1), "{}", text(&refused));
    assert!(
        text(&refused).contains("checkpoint_resume_would_abandon"),
        "{}",
        text(&refused)
    );
    assert_eq!(home.query::<i64>("SELECT count(*) FROM tlog_checkpoint"), 2);

    let done = home.maosctl(&[
        "audit",
        "resume",
        "--head",
        path_arg(&earlier),
        "--abandon-later-heads",
    ]);
    assert!(done.status.success(), "{}", text(&done));
    assert!(
        text(&done).contains("resumed at size 30; 1 later head(s) abandoned"),
        "{}",
        text(&done)
    );
    assert_eq!(home.query::<i64>("SELECT count(*) FROM tlog_checkpoint"), 1);
    assert_eq!(
        home.query::<i64>("SELECT count(*) FROM tlog_checkpoint_abandoned"),
        1
    );
    assert_eq!(home.query::<i64>("SELECT signed_size FROM tlog_state"), 30);
    let file = signer_state::read(&home.audit());
    assert!(matches!(
        &file,
        signer_state::ReadOutcome::State(s) if s.last.as_ref().map(|h| h.size) == Some(30)
    ));
}

#[test]
fn a_command_finds_a_running_hosts_lock_held_and_a_head_of_another_origin_is_refused() {
    let home = Home::new();
    home.two_heads();
    let earlier = home.note_of(30);

    // A Host holds the cycle lock: every offline command answers busy and changes nothing.
    let host = TransparencyLogAdapter::open(&home.db(), 2).expect("host adapter");
    let signer = home.signer();
    let recorder = Arc::clone(&signer);
    host.start_evidence(EvidenceMode::Activate, signer, &move || {
        recorder.record_keys()
    })
    .expect("host start");
    for args in [
        vec!["audit", "checkpoint"],
        vec!["audit", "new-origin"],
        vec![
            "audit",
            "resume",
            "--head",
            path_arg(&earlier),
            "--abandon-later-heads",
        ],
    ] {
        let out = home.maosctl(&args);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {}", text(&out));
        assert!(
            text(&out).contains("checkpoint_cycle_busy"),
            "{}",
            text(&out)
        );
    }
    assert_eq!(home.query::<i64>("SELECT count(*) FROM tlog_checkpoint"), 2);
    host.release_cycle_lock();
    drop(host);

    // A head of the same size from another origin is refused whatever its signature says.
    let note = std::fs::read_to_string(&earlier).expect("note");
    let origin_line = note.lines().next().expect("origin line").to_owned();
    let foreign = note.replacen(
        &origin_line,
        "maos/tlog/v1/00000000000000000000000000000001",
        1,
    );
    let foreign_path = home.dir.path().join("foreign.txt");
    std::fs::write(&foreign_path, foreign).expect("foreign note");
    let out = home.maosctl(&[
        "audit",
        "resume",
        "--head",
        path_arg(&foreign_path),
        "--abandon-later-heads",
    ]);
    assert!(!out.status.success(), "{}", text(&out));
    assert_eq!(home.query::<i64>("SELECT count(*) FROM tlog_checkpoint"), 2);
}
