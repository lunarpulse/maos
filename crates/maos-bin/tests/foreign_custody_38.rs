#![cfg(all(target_os = "linux", feature = "network"))]

//! Stories 38.5, 38.9 and 38.11 — who still holds a foreign run: an unload by any route ends it, a run whose stream is
//! lost is torn down while idle, and a container that may exist is never taken for one that does not.

#[path = "support/foreign_38_2.rs"]
mod foreign;
#[path = "support/foreign_host_38.rs"]
mod rig;
#[path = "support/foreign_root_38.rs"]
mod root;

use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_bin::directed_task::{DirectedTasks, TaskLimits, TaskState};
use maos_bin::foreign::boot::ForeignHost;
use maos_bin::foreign::session::Session;
use maos_bin::installed_spirits::InstalledSpirits;
use maos_foreign_shim::wire::{self, Ack, Wire};

use root::{finished, operator_actor, stub_spawn, task_store, Journal, Root};

fn until(what: &str, within: Duration, done: impl Fn() -> bool) {
    let by = Instant::now() + within;
    while !done() {
        assert!(Instant::now() < by, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The rows of the foreign runs whose intent ends in `:<state>`.
/// The directories of runs, the start lock's file aside.
fn run_directories(root: &Root) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(root.state_root.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect()
}

fn rows(root: &Root, state: &str) -> usize {
    root.log
        .query_frames(Default::default())
        .unwrap()
        .iter()
        .filter(|row| {
            row.intent.starts_with("foreign.") && row.intent.ends_with(&format!(":{state}"))
        })
        .count()
}

struct Booted {
    root: Root,
    host: ForeignHost,
    tasks: Arc<DirectedTasks>,
    spirits: InstalledSpirits,
    _store: tempfile::TempDir,
}

impl Booted {
    async fn new(edit: impl FnOnce(&Root, &mut ForeignHost)) -> Self {
        let root = Root::new();
        let mut host = root.host(stub_spawn(&root.rig.path("")));
        edit(&root, &mut host);
        let (store_dir, store) = task_store();
        let tasks = DirectedTasks::new(Arc::new(Journal::default()), store, TaskLimits::default());
        let spirits = root.boot(&host, &tasks).await;
        Self {
            root,
            host,
            tasks,
            spirits,
            _store: store_dir,
        }
    }

    fn container(&self, file: &str) -> std::path::PathBuf {
        self.root.rig.path("container").join(file)
    }

    fn ask(&self, text: &str) -> String {
        self.tasks
            .accept(&operator_actor(), "agent", text, None, None)
            .unwrap()
            .task_id
    }

    fn ended(&self, task: &str) -> TaskState {
        finished(&self.tasks, task).state
    }

    /// No run, container, lease, pid or directory of the agent is left.
    fn nothing_left(&self) {
        until("the pid is withdrawn", Duration::from_secs(5), || {
            self.root.world.scheduler.resolve_pid("agent").is_none()
                && !self.root.world.pids.read().unwrap().contains_key("agent")
        });
        assert!(
            self.root.egress.leased().is_empty(),
            "the lease is released"
        );
        assert!(!self.container("exists").exists(), "the container is gone");
        assert!(!self.container("running").exists());
        assert_eq!(rows(&self.root, "stopped"), 1);
        until(
            "the run directory is removed",
            Duration::from_secs(5),
            || run_directories(&self.root).is_empty(),
        );
    }
}

/// R9.02: the scheduler's own unload, which every route ends in, and the verdict the operator's unload waits for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unload_ends_the_run_in_the_middle_of_a_prompt() {
    for asked_by_the_door in [false, true] {
        let booted = Booted::new(|_, _| {}).await;
        let pid = booted.root.world.scheduler.resolve_pid("agent").unwrap();
        let task = booted.ask("want-slow");
        until("the prompt is sent", Duration::from_secs(10), || {
            rows(&booted.root, "acp.prompt_sent") == 1
        });
        booted.root.world.scheduler.unload(pid).await.unwrap();
        if asked_by_the_door {
            let runs = Arc::clone(&booted.host.runs);
            let gone = tokio::task::spawn_blocking(move || runs.stop_pid(pid, "spirit_unloaded"))
                .await
                .unwrap();
            assert_eq!(gone, Some(true));
            assert!(
                !booted.container("exists").exists(),
                "gone when the unload answers"
            );
        }
        tokio::task::block_in_place(|| {
            assert_eq!(booted.ended(&task), TaskState::Failed);
            until("the run is stopped", Duration::from_secs(10), || {
                rows(&booted.root, "stopped") == 1
            });
            booted.nothing_left();
        });
        assert_eq!(
            booted.host.runs.stop_pid(pid, "again"),
            None,
            "nothing registered"
        );
        booted.spirits.join().await;
    }
}

/// A shim that dies between two tasks: the lease, the files and the container go then, not when the Host stops.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stream_lost_while_idle_tears_the_run_down() {
    let booted = Booted::new(|_, _| {}).await;
    tokio::task::block_in_place(|| {
        let first = booted.ask("say it");
        assert_eq!(booted.ended(&first), TaskState::Completed);
        let shim = std::fs::read_to_string(booted.container("running")).unwrap();
        let killed = std::process::Command::new("kill")
            .args(["-9", shim.trim()])
            .status()
            .unwrap();
        assert!(killed.success());
        until("the run is stopped", Duration::from_secs(10), || {
            rows(&booted.root, "stopped") == 1
        });
        booted.nothing_left();
        let later = booted.ask("say it");
        assert_eq!(booted.ended(&later), TaskState::Failed);
    });
    booted.spirits.join().await;
}

/// A container that the runtime would not remove at the stop is asked for again: the run ends, and its lease and files
/// go, without another start. So it does when somebody else's start was first to find the container gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_container_that_could_not_be_removed_is_tried_again() {
    for found_by_another in [false, true] {
        retried(found_by_another).await;
    }
}

/// A run whose Spirit was unloaded while the runtime refuses to remove its container. The run has let go of its
/// directory: whoever looks for it finds the container in the way.
async fn unconfirmed() -> (Booted, u32) {
    let booted = Booted::new(|root, _| {
        std::fs::write(root.rig.path("container/rm-fails"), "").unwrap();
    })
    .await;
    let pid = booted.root.world.scheduler.resolve_pid("agent").unwrap();
    booted.root.world.scheduler.unload(pid).await.unwrap();
    let runs = Arc::clone(&booted.host.runs);
    let gone = tokio::task::spawn_blocking(move || runs.stop_pid(pid, "spirit_unloaded"))
        .await
        .unwrap();
    assert_eq!(
        gone,
        Some(false),
        "the unload does not claim what is not known"
    );
    tokio::task::block_in_place(|| {
        assert_eq!(rows(&booted.root, "stopped"), 0);
        assert_eq!(booted.root.egress.leased(), [pid]);
        until(
            "the container is in the way",
            Duration::from_secs(10),
            || !look(&booted),
        );
    });
    (booted, pid)
}

fn look(booted: &Booted) -> bool {
    maos_bin::foreign::launch::reconcile(
        booted.root.state_root.path(),
        &booted.host.runtime,
        &booted.root.egress,
    )
    .is_ok()
}

/// Longer than the pause between two looks of an ended run.
const A_LOOK: Duration = Duration::from_secs(3);

/// That the run's directory cannot be seen says nothing about its container.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_state_directory_that_went_away_does_not_end_a_run() {
    let (booted, pid) = unconfirmed().await;
    tokio::task::block_in_place(|| {
        let state = booted.root.state_root.path();
        let away = state.with_extension("away");
        std::fs::rename(state, &away).unwrap();
        std::thread::sleep(A_LOOK);
        let (stopped, gone) = (
            rows(&booted.root, "stopped"),
            booted.host.runs.stop_pid(pid, "again"),
        );
        std::fs::rename(&away, state).unwrap();
        assert_eq!((stopped, gone), (0, Some(false)));
        std::fs::remove_file(booted.container("rm-fails")).unwrap();
        until("the run is stopped", Duration::from_secs(15), || {
            rows(&booted.root, "stopped") == 1
        });
        booted.nothing_left();
    });
    booted.spirits.join().await;
}

/// Another Host that is starting, or is suspended while it does, does not keep this one from stopping.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_lock_held_elsewhere_does_not_hold_up_the_hosts_stop() {
    let (booted, _) = unconfirmed().await;
    let starting = std::fs::File::open(booted.root.state_root.path().join("starting")).unwrap();
    starting.lock().unwrap();
    tokio::time::sleep(A_LOOK).await;
    let joined = tokio::time::timeout(Duration::from_secs(10), booted.spirits.join()).await;
    drop(starting);
    assert!(joined.is_ok(), "the Host waits for somebody else's start");
}

async fn retried(found_by_another: bool) {
    let (booted, pid) = unconfirmed().await;
    tokio::task::block_in_place(|| {
        std::fs::remove_file(booted.container("rm-fails")).unwrap();
        if found_by_another {
            assert!(look(&booted), "the container is gone");
        }
        until("the run is stopped", Duration::from_secs(15), || {
            rows(&booted.root, "stopped") == 1
        });
        booted.nothing_left();
    });
    assert_eq!(booted.host.runs.stop_pid(pid, "again"), None);
    booted.spirits.join().await;
}

/// `create` failed after the runtime made the container: the refusal says so, the lease stays with the Host, and the
/// next start removes the container by the name written before it could exist.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_create_without_a_receipt_is_not_taken_for_no_container() {
    let booted = Booted::new(|root, _| {
        std::fs::write(root.rig.path("container/no-receipt"), "").unwrap();
    })
    .await;
    assert!(booted.spirits.refusal_code("agent").is_some());
    assert!(booted.container("exists").exists());
    let kept = run_directories(&booted.root);
    assert_eq!(kept.len(), 1, "the directory that names it stays");
    let name = std::fs::read_to_string(kept[0].join("owner")).unwrap();

    assert_eq!(
        booted.spirits.refusal_code("agent").as_deref(),
        Some("foreign_container_residue")
    );
    let first = booted.root.egress.leased();
    assert_eq!(first.len(), 1, "the lease stays with the container");

    std::fs::remove_file(booted.container("no-receipt")).unwrap();
    let again = booted.root.boot(&booted.host, &booted.tasks).await;
    assert_eq!(again.refusal_code("agent"), None);
    let second = booted.root.egress.leased();
    assert_eq!(second.len(), 1, "and goes with it: {second:?}");
    assert_ne!(first, second);
    assert!(!kept[0].exists());
    let calls = std::fs::read_to_string(booted.container("calls")).unwrap();
    assert!(
        calls.contains(&format!("rm --force --volumes {name}")),
        "{calls}"
    );
    again.join().await;
    booted.spirits.join().await;
}

/// What an earlier Host process left: removed before anything new starts, and while it cannot be, nothing starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_container_of_an_ended_host_is_gone_before_a_new_run_starts() {
    let leave = |root: &Root, name: &str| {
        let left = root.state_root.path().join("left");
        std::fs::create_dir(&left).unwrap();
        std::fs::write(left.join("owner"), name).unwrap();
        std::fs::write(root.rig.path("container/exists"), "").unwrap();
    };
    let name = "maos-foreign-run-0123456789abcdef";
    let stuck = Booted::new(|root, _| {
        leave(root, name);
        std::fs::write(root.rig.path("container/rm-fails"), "").unwrap();
    })
    .await;
    assert_eq!(
        stuck.spirits.refusal_code("agent").as_deref(),
        Some("foreign_container_residue")
    );
    let calls = std::fs::read_to_string(stuck.container("calls")).unwrap();
    assert!(!calls.contains("create"), "{calls}");

    std::fs::remove_file(stuck.container("rm-fails")).unwrap();
    let clear = stuck.root.boot(&stuck.host, &stuck.tasks).await;
    assert_eq!(clear.refusal_code("agent"), None);
    assert!(!stuck.root.state_root.path().join("left").exists());
    clear.join().await;
    stuck.spirits.join().await;
}

/// The end of the stream is noticed although nobody takes the agent's messages.
#[test]
fn a_full_queue_does_not_hide_a_lost_stream() {
    let (host, mut shim) = UnixStream::pair().unwrap();
    let lost = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&lost);
    let talking = std::thread::spawn(move || {
        wire::write_frame(&mut shim, wire::HELLO, b"nonce").unwrap();
        let _ = wire::read_frame(&mut shim).unwrap();
        wire::write_frame(&mut shim, wire::AGENT_ERR_COUNT, &[0; 16]).unwrap();
        for _ in 0..200 {
            if wire::write_frame(&mut shim, wire::AGENT_OUT, b"{}").is_err() {
                break;
            }
        }
    });
    let ack = Ack {
        bearer: String::new(),
        provider: String::new(),
        listen: String::new(),
        roots_base: String::new(),
        roots: Vec::new(),
        env: Vec::new(),
        command: Vec::new(),
        wire: Wire::Lines,
    };
    let _session = Session::open(
        host,
        "nonce",
        &ack,
        Instant::now() + Duration::from_secs(5),
        move || seen.store(true, Ordering::Release),
    )
    .map_err(|refusal| refusal.detail)
    .unwrap();
    talking.join().unwrap();
    until("the loss is noticed", Duration::from_secs(8), || {
        lost.load(Ordering::Acquire)
    });
}

/// An unload that comes while the agent is being started: it answers only once nothing of the start is left, and the
/// member is refused, not published.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unload_during_the_start_takes_the_start_back() {
    for (early, stuck) in [(true, false), (false, false), (false, true)] {
        let root = Root::new();
        let host = root.host(stub_spawn(&root.rig.path("")));
        if early {
            // The container is still being created.
            std::fs::write(root.rig.path("container/create-slow"), "").unwrap();
        } else {
            // It runs, and its agent does not answer `initialize`.
            let script = root.rig.path("agent.sh");
            let text = std::fs::read_to_string(&script).unwrap();
            let deaf = text.replace(
                "*'\"method\":\"initialize\"'*)",
                "*'\"method\":\"initialize\"'*) sleep 20;",
            );
            assert_ne!(deaf, text);
            std::fs::write(&script, deaf).unwrap();
        }
        if stuck {
            std::fs::write(root.rig.path("container/rm-fails"), "").unwrap();
        }
        let (_store, store) = task_store();
        let tasks = DirectedTasks::new(Arc::new(Journal::default()), store, TaskLimits::default());
        let calls =
            || std::fs::read_to_string(root.rig.path("container/calls")).unwrap_or_default();
        let unload = async {
            let by = Instant::now() + Duration::from_secs(10);
            while !(if early {
                calls().contains("create ")
            } else {
                rows(&root, "started") == 1
            }) {
                assert!(Instant::now() < by, "the start never came that far");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let pid = root.world.scheduler.resolve_pid("agent").unwrap();
            root.world.scheduler.unload(pid).await.unwrap();
            let runs = Arc::clone(&host.runs);
            let gone = tokio::task::spawn_blocking(move || runs.stop_pid(pid, "spirit_unloaded"))
                .await
                .unwrap();
            assert_eq!(gone, Some(!stuck), "early: {early}");
            assert_eq!(root.rig.path("container/exists").exists(), stuck);
        };
        let (spirits, ()) = tokio::join!(root.boot(&host, &tasks), unload);
        let code = if stuck {
            "foreign_container_residue"
        } else {
            "foreign_launch_failed"
        };
        if early || stuck {
            assert_eq!(spirits.refusal_code("agent").as_deref(), Some(code));
        }
        assert!(spirits.refusal_code("agent").is_some(), "early: {early}");
        assert_eq!(rows(&root, "ready"), 0);
        assert!(root.world.scheduler.resolve_pid("agent").is_none());
        assert!(!root.world.pids.read().unwrap().contains_key("agent"));
        // What is not confirmed gone keeps its lease and the directory that names it.
        assert_eq!(root.egress.leased().is_empty(), !stuck);
        assert_eq!(run_directories(&root).is_empty(), !stuck);
        spirits.join().await;
    }
}
