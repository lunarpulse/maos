//! Story 43.11 — a task store and a log not restored together start nothing; the backup's generation manifest is
//! checked before anything is restored.

#[path = "../../../tests/harness/fixtures.rs"]
mod fixtures;

mod task_restore {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};
    use std::sync::Arc;
    use std::time::Duration;

    use maos_bin::directed_task::{TaskLog, TaskRecord, TaskState, TaskStoreState};
    use maos_bin::host_tasks::TasksSettings;
    use maos_bin::task_boot::open_and_import;
    use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
    use maos_task_store::{AcceptRequest, Limits, TaskStore};

    use super::fixtures;

    struct Home {
        dir: tempfile::TempDir,
    }

    impl Home {
        fn new() -> Self {
            Self {
                dir: tempfile::tempdir().expect("temp dir"),
            }
        }

        fn home(&self) -> PathBuf {
            self.dir.path().join("maos")
        }

        fn log_path(&self) -> PathBuf {
            self.home().join("audit/transparency.sqlite")
        }

        fn log(&self) -> TaskLog {
            std::fs::create_dir_all(self.home().join("audit")).expect("audit directory");
            TaskLog::new(Arc::new(
                TransparencyLogAdapter::open(&self.log_path(), 0x43_11).expect("the log"),
            ))
        }

        /// What a boot does with this home's store and log.
        fn boot(&self) -> TaskStoreState {
            let log = self.log();
            open_and_import(
                Some(&self.home()),
                &TasksSettings::default(),
                None,
                Arc::new(maos_kernel_core::security::RingCryptoProvider),
                Some(&log),
                Duration::ZERO,
            )
            .state
        }

        /// One task committed, its acceptance row and claim written, its marker set: a healthy pair.
        fn accept(&self, text: &str) {
            let TaskStoreState::Open(store) = self.boot() else {
                panic!("a fresh or healthy home opens");
            };
            let id = commit(&store, text);
            let written = self.log().write_accepted(
                &TaskRecord {
                    task_id: id.clone(),
                    spirit_id: "probe".to_owned(),
                    origin: "door".to_owned(),
                    actor: "op:alice".to_owned(),
                    state: TaskState::Queued,
                    result: None,
                    halt: None,
                    reason: None,
                    accepted_ns: 1,
                    ended_ns: None,
                    operation_id: Some("op".to_owned()),
                    replay_until_ns: None,
                },
                0,
            );
            assert!(written.is_ok(), "the acceptance row");
            store.mark_acceptance_logged(&id).expect("marker");
        }

        fn maosctl(&self, args: &[&str]) -> Output {
            Command::new(fixtures::profile_binary("maosctl"))
                .args(args)
                .env_clear()
                .env("HOME", self.dir.path())
                .env("MAOS_HOME", self.home())
                .output()
                .expect("maosctl")
        }
    }

    fn commit(store: &TaskStore, text: &str) -> String {
        store
            .accept(&AcceptRequest {
                origin: "door",
                actor: "op:alice",
                spirit_id: "probe",
                text,
                requires_assertion: false,
                class_id: "installed.probe",
                operation_id: "op",
                key: None,
                limits: Limits::default(),
            })
            .expect("commit")
            .task_id
    }

    fn out_of_step(state: TaskStoreState) -> String {
        match state {
            TaskStoreState::Refused(error @ maos_task_store::StoreError::OutOfStep(_)) => {
                error.to_string()
            }
            TaskStoreState::Refused(other) => panic!("refused for another reason: {other}"),
            TaskStoreState::Open(_) => panic!("a mismatched generation started"),
        }
    }

    fn beside(path: &Path, suffix: &str) -> PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    }

    fn copy_tree(from: &Path, to: &Path) {
        let _ = std::fs::remove_dir_all(to);
        std::fs::create_dir_all(to).expect("directory");
        std::fs::set_permissions(to, std::fs::metadata(from).expect("mode").permissions())
            .expect("directory mode");
        for entry in std::fs::read_dir(from).expect("read").map(Result::unwrap) {
            std::fs::copy(entry.path(), to.join(entry.file_name())).expect("copy");
        }
    }

    #[test]
    fn mismatched_generation_fences_start() {
        let home = Home::new();
        home.accept("first");
        let (store, audit) = (home.home().join("tasks"), home.home().join("audit"));
        let (old_store, old_audit) = (home.dir.path().join("s1"), home.dir.path().join("a1"));
        copy_tree(&store, &old_store);
        copy_tree(&audit, &old_audit);
        home.accept("second");
        let (new_store, new_audit) = (home.dir.path().join("s2"), home.dir.path().join("a2"));
        copy_tree(&store, &new_store);
        copy_tree(&audit, &new_audit);

        copy_tree(&old_store, &store);
        assert!(out_of_step(home.boot()).contains("older than the log"));
        copy_tree(&new_store, &store);
        copy_tree(&old_audit, &audit);
        assert!(out_of_step(home.boot()).contains("log is older"));
        copy_tree(&new_audit, &audit);
        assert!(matches!(home.boot(), TaskStoreState::Open(_)));

        // Both put back to one earlier point: nothing on the Host can tell (row 43-11.a).
        copy_tree(&old_store, &store);
        copy_tree(&old_audit, &audit);
        assert!(matches!(home.boot(), TaskStoreState::Open(_)));

        // A store whose key did not come back with it is not opened, and no new key is made.
        let key = home.home().join("secrets/task-store-master.key");
        std::fs::remove_file(&key).expect("lose the key");
        assert!(out_of_step(home.boot()).contains("sealing key"));
        assert!(!key.exists());
    }

    #[test]
    fn a_consistent_backup_restores_and_a_mismatch_is_refused_by_name() {
        let home = Home::new();
        home.accept("kept");
        let backups = home.dir.path().join("backups");
        std::fs::create_dir_all(&backups).expect("directory");
        let backup = backups.join("generation.sqlite");
        let dest = backup.to_str().expect("utf-8");
        let made = home.maosctl(&["backup", "create", "--dest", dest]);
        assert!(made.status.success(), "{made:?}");

        let lose = || {
            std::fs::remove_dir_all(home.home().join("tasks")).expect("lose the store");
            std::fs::remove_dir_all(home.home().join("audit")).expect("lose the log");
        };
        let target = home.log_path();
        let target = target.to_str().expect("utf-8");
        let restore = |home: &Home| {
            std::fs::create_dir_all(home.home().join("audit")).expect("audit directory");
            home.maosctl(&["backup", "restore", "--backup", dest, "--target", target])
        };
        let refused = |out: Output, what: &str| {
            assert!(!out.status.success(), "{out:?}");
            let said = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(said.contains(what), "{said}");
            assert!(
                !home.home().join("tasks").exists() && !home.log_path().exists(),
                "a refused restore writes nothing"
            );
        };

        lose();
        let manifest = backups.join("generation.sqlite.manifest.json");
        let original = std::fs::read_to_string(&manifest).expect("manifest");
        let mut tampered: serde_json::Value = serde_json::from_str(&original).expect("json");
        tampered["segment_registry_digest"] = "0000".into();
        std::fs::write(&manifest, tampered.to_string()).expect("tamper");
        refused(restore(&home), "segment_registry_digest");
        std::fs::write(&manifest, &original).expect("repair");

        let key = home.home().join("secrets/task-store-master.key");
        let held = std::fs::read(&key).expect("key");
        std::fs::write(&key, hex::encode([0x11u8; 32])).expect("another key");
        std::fs::remove_dir_all(home.home().join("audit")).expect("clean");
        refused(restore(&home), "key custody mismatch");
        std::fs::write(&key, held).expect("the key back");
        std::fs::remove_dir_all(home.home().join("audit")).expect("clean");

        // A write-ahead log a killed Host left would be replayed over the restored database.
        let tasks = home.home().join("tasks");
        std::fs::create_dir_all(&tasks).expect("directory");
        std::fs::write(tasks.join("task-store.sqlite3-wal"), b"stale").expect("a stale log");
        let out = restore(&home);
        assert!(!out.status.success(), "{out:?}");
        assert!(
            !home.log_path().exists(),
            "a refused restore writes nothing"
        );
        std::fs::remove_dir_all(&tasks).expect("clean");

        // A drill onto another path leaves the home as it is.
        let drill = home.dir.path().join("new/../drill/log.sqlite");
        let out = home.maosctl(&[
            "backup",
            "restore",
            "--backup",
            dest,
            "--target",
            drill.to_str().expect("utf-8"),
        ]);
        assert!(out.status.success(), "{out:?}");
        assert!(!home.home().join("tasks").exists(), "the home is untouched");
        assert!(home.dir.path().join("drill/log.sqlite.tasks").is_dir());

        // A create that stopped before its manifest is refused, never restored as a log alone.
        let unfinished = backups.join("generation.sqlite.incomplete");
        std::fs::write(&unfinished, b"").expect("unfinished");
        std::fs::remove_file(&manifest).expect("no manifest yet");
        refused(restore(&home), "never completed");
        std::fs::remove_file(&unfinished).expect("finished");
        std::fs::write(&manifest, &original).expect("the manifest");

        // With the store and the marker both gone, a boot creates nothing for the restore to trip over.
        std::fs::create_dir_all(home.home().join("audit")).expect("audit directory");
        let done = restore(&home);
        assert!(done.status.success(), "{done:?}");
        std::fs::remove_dir_all(home.home().join("tasks")).expect("lose the store");
        assert!(out_of_step(home.boot()).contains("there is none"));
        assert!(!home.home().join("tasks/task-store.sqlite3").exists());
        std::fs::remove_dir_all(home.home().join("audit")).expect("clean");
        let _ = std::fs::remove_dir_all(home.home().join("tasks"));
        std::fs::create_dir_all(home.home().join("audit")).expect("audit directory");
        let done = restore(&home);
        assert!(done.status.success(), "{done:?}");
        assert!(matches!(home.boot(), TaskStoreState::Open(_)));
    }

    /// A second create at the same place is refused and leaves the first backup as good as it was.
    #[test]
    fn a_repeated_create_does_not_spoil_the_backup() {
        let home = Home::new();
        home.accept("kept");
        let backup = home.dir.path().join("backups/log.sqlite");
        let dest = backup.to_str().expect("utf-8");
        let made = home.maosctl(&["backup", "create", "--dest", dest]);
        assert!(made.status.success(), "{made:?}");
        let again = home.maosctl(&["backup", "create", "--dest", dest]);
        assert!(!again.status.success(), "{again:?}");
        let good = || {
            let verified = home.maosctl(&["backup", "verify", "--backup", dest]);
            assert!(verified.status.success(), "{verified:?}");
        };
        good();
        // Nor does the marker of a create that lost a race for this place and was killed.
        std::fs::write(beside(&backup, ".incomplete"), b"").expect("marker");
        good();
    }

    /// A signer state a failed create left at the destination is not taken for the new backup's own.
    #[test]
    fn a_create_does_not_adopt_a_left_behind_signer_state() {
        let home = Home::new();
        home.accept("kept");
        let backup = home.dir.path().join("log.sqlite");
        std::fs::write(beside(&backup, ".signer-state"), b"another log's").expect("a state");
        let made = home.maosctl(&[
            "backup",
            "create",
            "--dest",
            backup.to_str().expect("utf-8"),
        ]);
        assert!(!made.status.success(), "{made:?}");
        assert!(!backup.exists());
    }

    /// The live log is there: another spelling of its path, through a directory that does not exist, does not hide it.
    #[test]
    fn a_restore_never_writes_over_a_log_that_is_there() {
        let home = Home::new();
        home.accept("kept");
        let backup = home.dir.path().join("backups/log.sqlite");
        let dest = backup.to_str().expect("utf-8");
        let made = home.maosctl(&["backup", "create", "--dest", dest]);
        assert!(made.status.success(), "{made:?}");
        home.accept("later");
        std::fs::remove_dir_all(home.home().join("tasks")).expect("lose the store");
        let before = std::fs::read(home.log_path()).expect("the log");
        let target = home.home().join("audit/new/../transparency.sqlite");
        let target = target.to_str().expect("utf-8");
        let out = home.maosctl(&["backup", "restore", "--backup", dest, "--target", target]);
        assert!(!out.status.success(), "{out:?}");
        assert_eq!(std::fs::read(home.log_path()).expect("the log"), before);
        assert!(!home.home().join("audit/new").exists());
    }

    /// While another create writes to a place, or after one stopped there, a create touches nothing.
    #[test]
    fn a_create_does_not_enter_a_place_another_create_holds() {
        let home = Home::new();
        home.accept("kept");
        let backup = home.dir.path().join("log.sqlite");
        let marker = home.dir.path().join("log.sqlite.incomplete");
        std::fs::write(&marker, b"").expect("another create");
        let made = home.maosctl(&[
            "backup",
            "create",
            "--dest",
            backup.to_str().expect("utf-8"),
        ]);
        assert!(!made.status.success(), "{made:?}");
        assert!(marker.exists() && !backup.exists());
    }

    /// The backup holds no signer state, and another log's state is where the restored log goes: it is not adopted.
    #[test]
    fn a_backup_without_a_signer_state_is_not_restored_beside_another_logs() {
        let home = Home::new();
        home.accept("kept");
        let state = home
            .home()
            .join("audit")
            .join(maos_iac::adapter::transparency_log::signer_state::SIGNER_STATE_NAME);
        assert!(!state.exists(), "this home never signed");
        let backup = home.dir.path().join("backups/log.sqlite");
        let dest = backup.to_str().expect("utf-8");
        let made = home.maosctl(&["backup", "create", "--dest", dest]);
        assert!(made.status.success(), "{made:?}");
        let log = home.log_path();
        let target = log.to_str().expect("utf-8");
        let restore = || home.maosctl(&["backup", "restore", "--backup", dest, "--target", target]);
        for left in [
            state,
            home.home().join("audit/transparency.sqlite.signer-state"),
        ] {
            for dir in ["tasks", "audit"] {
                let _ = std::fs::remove_dir_all(home.home().join(dir));
            }
            std::fs::create_dir_all(home.home().join("audit")).expect("audit directory");
            std::fs::write(&left, b"another log's").expect("a state left behind");
            let refused = restore();
            assert!(!refused.status.success(), "{refused:?}");
            assert!(!log.exists() && !home.home().join("tasks").exists());
            std::fs::remove_file(&left).expect("clean");
        }
        let done = restore();
        assert!(done.status.success(), "{done:?}");
    }

    /// A home team's Host keeps its log in the team's directory: a restore there is a live one.
    #[test]
    fn a_restore_onto_the_home_teams_log_restores_the_store_into_the_home() {
        let home = Home::new();
        home.accept("kept");
        let backup = home.dir.path().join("backups/log.sqlite");
        let dest = backup.to_str().expect("utf-8");
        let made = home.maosctl(&["backup", "create", "--dest", dest]);
        assert!(made.status.success(), "{made:?}");
        std::fs::remove_dir_all(home.home().join("tasks")).expect("lose the store");
        let target = home.home().join("audit/teams/security/transparency.sqlite");
        let _ = Command::new(fixtures::profile_binary("maosctl"))
            .args(["backup", "restore", "--backup", dest, "--target"])
            .arg(&target)
            .env_clear()
            .env("HOME", home.dir.path())
            .env("MAOS_HOME", home.home())
            .env("MAOS_LOOM_POSTGRES", "postgres://unused")
            .env("MAOS_LOOM_HOME_TEAM", "security")
            .output()
            .expect("maosctl");
        assert!(home
            .home()
            .join("tasks")
            .join(maos_task_store::DB_FILE)
            .exists());
        assert!(!target.with_file_name("transparency.sqlite.tasks").exists());
    }

    /// The live log named by a relative path is still the live log: the store goes into the home.
    #[test]
    fn a_relative_target_that_is_the_live_log_restores_the_store_into_the_home() {
        let home = Home::new();
        home.accept("kept");
        let backup = home.dir.path().join("backups/log.sqlite");
        let dest = backup.to_str().expect("utf-8");
        let made = home.maosctl(&["backup", "create", "--dest", dest]);
        assert!(made.status.success(), "{made:?}");
        std::fs::remove_dir_all(home.home().join("tasks")).expect("lose the store");
        std::fs::remove_dir_all(home.home().join("audit")).expect("lose the log");

        let done = Command::new(fixtures::profile_binary("maosctl"))
            .args(["backup", "restore", "--backup", dest])
            .args(["--target", "secrets/../audit/transparency.sqlite"])
            .current_dir(home.home())
            .env_clear()
            .env("HOME", home.dir.path())
            .env("MAOS_HOME", home.home())
            .output()
            .expect("maosctl");
        assert!(done.status.success(), "{done:?}");
        assert!(matches!(home.boot(), TaskStoreState::Open(_)));
    }
}
