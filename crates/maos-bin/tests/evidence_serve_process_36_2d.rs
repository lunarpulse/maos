//! Story 36.2-D: a real `maos serve` process activates the evidence store, signs a head, is
//! killed, and the next process continues the same origin without a second backfill.
#![cfg(feature = "network")]

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use maos_iac::adapter::transparency_log::{
    inspect_signer, open_log_connection, signer_state, Inspection, LogRole,
};

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("home");
        let key = dir.path().join("audit-signing.key");
        let seed: String = [0x62u8; 32].iter().map(|b| format!("{b:02x}")).collect();
        std::fs::write(&key, seed).expect("key");
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).expect("mode");
        }
        std::fs::create_dir_all(dir.path().join("home")).expect("home dir");
        std::fs::write(dir.path().join("host.toml"), "[host]\n").expect("host file");
        Self { dir }
    }

    fn audit(&self) -> PathBuf {
        self.dir.path().join("home/audit")
    }

    fn serve(&self) -> Child {
        Command::new(env!("CARGO_BIN_EXE_maos"))
            .args(["serve", "--config"])
            .arg(self.dir.path().join("host.toml"))
            .env("HOME", self.dir.path())
            .env("MAOS_HOME", self.dir.path().join("home"))
            .env("XDG_DATA_HOME", self.dir.path().join("xdg"))
            .env("XDG_CONFIG_HOME", self.dir.path().join("config"))
            .env("MAOS_AUDIT_KEY", self.dir.path().join("audit-signing.key"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn maos serve")
    }

    /// `(heads, newest head size)` as the database holds them, or none while the store is absent.
    fn heads(&self) -> Option<(i64, i64)> {
        let db = self.audit().join("transparency.sqlite");
        let conn = open_log_connection(&db, LogRole::ReadOnly).ok()?;
        conn.query_row(
            "SELECT count(*), coalesce(max(size), 0) FROM tlog_checkpoint",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()
    }

    fn query<T: rusqlite::types::FromSql>(&self, sql: &str) -> T {
        open_log_connection(&self.audit().join("transparency.sqlite"), LogRole::ReadOnly)
            .expect("reader")
            .query_row(sql, [], |r| r.get(0))
            .expect("query")
    }
}

fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(45);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn kill(mut child: Child) {
    child.kill().expect("kill the Host");
    child.wait().expect("reap");
}

#[test]
fn a_served_host_signs_a_head_is_killed_and_the_next_process_continues_the_same_origin() {
    let home = Home::new();

    let first = home.serve();
    wait_for("the first head", || {
        home.heads().is_some_and(|(n, _)| n >= 1)
    });
    kill(first);
    let log_id: Vec<u8> = home.query("SELECT log_id FROM tlog_state");
    let (_, first_size) = home.heads().expect("heads");
    assert_eq!(
        home.query::<i64>("SELECT count(*) FROM tlog_receipt WHERE kind = 'backfill'"),
        1
    );

    // The next process finds a signed store and a signer file that agree (or settles the one
    // difference a kill leaves), signs again over the rows its own start appended, and does not
    // backfill again.
    let second = home.serve();
    wait_for("a head above the first", || {
        home.heads().is_some_and(|(_, size)| size > first_size)
    });
    kill(second);
    assert_eq!(
        home.query::<Vec<u8>>("SELECT log_id FROM tlog_state"),
        log_id
    );
    assert_eq!(
        home.query::<i64>("SELECT count(*) FROM tlog_receipt WHERE kind = 'backfill'"),
        1,
        "one backfill receipt for the origin's whole life"
    );
    let conn = open_log_connection(&home.audit().join("transparency.sqlite"), LogRole::ReadOnly)
        .expect("reader");
    let found = inspect_signer(&conn, &home.audit());
    assert!(
        matches!(
            found,
            Ok(Inspection::Healthy(_) | Inspection::DatabaseAhead { .. })
        ),
        "{found:?}"
    );
    assert!(matches!(
        signer_state::read(&home.audit()),
        signer_state::ReadOutcome::State(_)
    ));
}
