//! The accept transaction: retry rules, conflicts, quotas, the replay window, the size cap and a full disk.

use rusqlite::{Connection, OpenFlags};

use super::kit::{count, door_key, end_task, request, Fixture, DAY_NS};
use crate::accept::{self, Context};
use crate::store::prepare_connection;
use crate::{AcceptRequest, Limits, Scope, ScopedKey, StoreConfig, StoreError, StoredState};

fn raw_connection(store: &crate::TaskStore) -> Connection {
    let conn = Connection::open_with_flags(
        store.dir().join(crate::store::DB_FILE),
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .expect("raw connection");
    prepare_connection(&conn).expect("prepare");
    conn
}

fn context(store: &crate::TaskStore) -> Context<'_> {
    Context {
        fence: &store.fence,
        keys: store.keys.as_ref(),
        idem: store.idem.as_ref(),
        clock: store.clock.as_ref(),
        config: &store.config,
    }
}

/// Several callers race on one scoped key, each on its own connection to the same file (as an operator tool or a
/// second connection would): the key lookup is inside `BEGIN IMMEDIATE`, so exactly one of them creates the task and
/// every caller holds the same id.
#[test]
fn concurrent_identical_requests_yield_one_task() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let cx = context(&store);
    let barrier = std::sync::Barrier::new(6);
    let outcomes: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..6)
            .map(|_| {
                scope.spawn(|| {
                    let mut conn = raw_connection(&store);
                    let req = request("one request", Some(door_key("K")));
                    barrier.wait();
                    accept::run(&mut conn, &cx, &req)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("thread"))
            .collect()
    });
    let accepted: Vec<_> = outcomes
        .iter()
        .map(|o| o.as_ref().expect("every caller succeeds"))
        .collect();
    assert!(
        accepted.iter().all(|a| a.task_id == accepted[0].task_id),
        "one id for every caller"
    );
    assert_eq!(
        accepted.iter().filter(|a| !a.replayed).count(),
        1,
        "exactly one caller created the task"
    );
    assert_eq!(count(&store, "task"), 1);
    assert_eq!(count(&store, "idem"), 1);
    assert_eq!(count(&store, "ledger"), 1);
}

#[test]
fn a_changed_request_under_a_known_key_is_a_typed_conflict_and_changes_nothing() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let first = store
        .accept(&request("original text", Some(door_key("K"))))
        .expect("accept");
    let conflict = store
        .accept(&request("changed text", Some(door_key("K"))))
        .expect_err("a conflict");
    assert_eq!(conflict, StoreError::KeyConflict);
    assert_eq!(conflict.code(), "key_conflict");
    assert_eq!(count(&store, "task"), 1);
    assert_eq!(
        store.request_text(&first.task_id).expect("read"),
        Some("original text".to_owned())
    );
    // Another spirit, another principal and another scope are other keys: no conflict.
    let other_spirit = AcceptRequest {
        spirit_id: "analyst",
        ..request("changed text", Some(door_key("K")))
    };
    assert!(!store.accept(&other_spirit).expect("other spirit").replayed);
    let peer = ScopedKey {
        scope: Scope::A2a,
        principal: "peer-1",
        key: "K",
        legacy_digest: None,
    };
    assert!(
        !store
            .accept(&request("changed text", Some(peer)))
            .expect("a2a scope")
            .replayed
    );
}

#[test]
fn an_identical_retry_returns_the_original_task_operation_id_and_window() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let first = store
        .accept(&request("text", Some(door_key("K"))))
        .expect("accept");
    assert!(!first.replayed);
    assert_eq!(first.operation_id, "op-1");
    // A retry carries its own operation id; the answer names the original's.
    let retry_request = AcceptRequest {
        operation_id: "op-2",
        ..request("text", Some(door_key("K")))
    };
    let retry = store.accept(&retry_request).expect("retry");
    assert!(retry.replayed);
    assert_eq!(
        (retry.task_id.as_str(), retry.operation_id.as_str()),
        (first.task_id.as_str(), "op-1")
    );
    assert_eq!(retry.state, StoredState::Accepted);
    assert_eq!(retry.replay_until_ns, None);

    // After the terminal commit the window is published, and the key maps until it closes.
    let ended = fixture.clock.now();
    end_task(&store, &first.task_id, "completed", ended, 7 * DAY_NS);
    fixture.clock.advance(7 * DAY_NS - 1);
    let inside = store.accept(&retry_request).expect("inside the window");
    assert!(inside.replayed);
    assert_eq!(inside.task_id, first.task_id);
    assert_eq!(inside.replay_until_ns, Some(ended + 7 * DAY_NS));
    fixture.clock.advance(1);
    let after = store.accept(&retry_request).expect("after the window");
    assert!(!after.replayed, "past the window the key is a new request");
    assert_ne!(after.task_id, first.task_id);
    assert_eq!(after.operation_id, "op-2");
    assert_eq!(
        count(&store, "idem"),
        1,
        "the expired mapping was replaced, not duplicated"
    );
}

#[test]
fn a_live_task_keeps_its_key_mapping_past_the_replay_window() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let first = store
        .accept(&request("text", Some(door_key("K"))))
        .expect("accept");
    store
        .lock()
        .execute(
            "UPDATE task SET state = 'running' WHERE task_id = ?1",
            [&first.task_id],
        )
        .expect("start");
    fixture.clock.advance(8 * DAY_NS);
    let retry = store
        .accept(&request("text", Some(door_key("K"))))
        .expect("day eight");
    assert!(retry.replayed);
    assert_eq!(retry.task_id, first.task_id);
    assert_eq!(retry.state, StoredState::Running);
    assert_eq!(count(&store, "task"), 1);
}

#[test]
fn an_unkeyed_request_is_always_a_fresh_task() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let a = store.accept(&request("same", None)).expect("first");
    let b = store.accept(&request("same", None)).expect("second");
    assert_ne!(a.task_id, b.task_id);
    assert_eq!(count(&store, "idem"), 0);
    assert_eq!(count(&store, "ledger"), 2);
}

#[test]
fn a_legacy_digest_finds_an_imported_mapping_and_compares_no_fingerprint() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let legacy = [9u8; 32];
    let now = fixture.clock.now();
    {
        let conn = store.lock();
        conn.execute(
            "INSERT INTO task (task_id, spirit_id, origin, actor, state, accepted_ns, ended_ns, operation_id,
                               requires_assertion, class_id, seal_version, seal_key_id, replay_until_ns, commit_seq)
             VALUES ('01LEGACY', 'worker', 'door', 'op:alice', 'completed', ?1, ?1, 'legacy-op', 0, 'installed.worker', 1, 'none', ?2, 1)",
            rusqlite::params![now, now + 7 * DAY_NS],
        )
        .expect("legacy task");
        conn.execute("INSERT INTO ledger (task_id, commit_seq, terminal_code) VALUES ('01LEGACY', 1, 'completed')", [])
            .expect("ledger");
        conn.execute(
            "INSERT INTO idem (scope, key_digest, legacy_digest, task_id, created_ns) VALUES ('door', x'00', ?1, '01LEGACY', ?2)",
            rusqlite::params![&legacy[..], now],
        )
        .expect("legacy key");
    }
    let key = ScopedKey {
        scope: Scope::Door,
        principal: "op:alice",
        key: "K",
        legacy_digest: Some(&legacy[..]),
    };
    // Any text matches: the imported row has no fingerprint to compare.
    let retry = store
        .accept(&request("whatever the caller sends", Some(key)))
        .expect("retry");
    assert!(retry.replayed && retry.fingerprint_unchecked);
    assert_eq!(
        (retry.task_id.as_str(), retry.operation_id.as_str()),
        ("01LEGACY", "legacy-op")
    );
    assert_eq!(
        store
            .replay_of(&request("whatever the caller sends", Some(key)))
            .expect("replay_of")
            .map(|found| found.task_id),
        Some("01LEGACY".to_owned())
    );
    assert_eq!(count(&store, "task"), 1);
}

#[test]
fn quotas_are_counted_from_non_terminal_rows_inside_the_transaction() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let limits = Limits {
        spirit_queued: Some(2),
        host_active: Some(3),
        ..Limits::default()
    };
    let with = |text: &'static str, spirit: &'static str| AcceptRequest {
        spirit_id: spirit,
        limits,
        ..request(text, None)
    };
    let first = store.accept(&with("a", "worker")).expect("1");
    store.accept(&with("b", "worker")).expect("2");
    let refused = store
        .accept(&with("c", "worker"))
        .expect_err("spirit bound");
    assert_eq!(
        refused,
        StoreError::QuotaExceeded {
            scope: "spirit",
            limit: 2
        }
    );
    // A task that ends frees its place; another Spirit is counted on its own.
    end_task(
        &store,
        &first.task_id,
        "completed",
        fixture.clock.now(),
        DAY_NS,
    );
    store.accept(&with("c", "worker")).expect("a place freed");
    store
        .accept(&with("d", "analyst"))
        .expect("third active across the host");
    let host = store.accept(&with("e", "analyst")).expect_err("host bound");
    assert_eq!(
        host,
        StoreError::QuotaExceeded {
            scope: "host",
            limit: 3
        }
    );
    assert_eq!(count(&store, "task"), 4, "a refused accept wrote nothing");

    let a2a = AcceptRequest {
        origin: "a2a",
        actor: "peer-1",
        limits: Limits {
            peer_active: Some(1),
            ..Limits::default()
        },
        ..request("p", None)
    };
    store.accept(&a2a).expect("first peer task");
    let peer = store.accept(&a2a).expect_err("peer bound");
    assert_eq!(
        peer,
        StoreError::QuotaExceeded {
            scope: "a2a_peer",
            limit: 1
        }
    );
}

/// Callers of both outside faces share one room in a Spirit's queue, and never take the operator door's part. What is
/// counted per caller and across the Host stays apart: the same name on the other face is another caller.
#[test]
fn both_outside_origins_share_the_room_of_a_spirit_and_leave_the_door_its_own() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let from = |origin: &'static str, spirit_id: &'static str| AcceptRequest {
        origin,
        actor: "acme",
        spirit_id,
        limits: Limits {
            peer_spirit_active: Some(2),
            peer_active: Some(2),
            peer_host_active: Some(3),
            ..Limits::default()
        },
        ..request("p", None)
    };
    let refused = |origin, spirit_id| match store.accept(&from(origin, spirit_id)) {
        Err(StoreError::QuotaExceeded { scope, limit }) => (scope, limit),
        other => panic!("{origin} on {spirit_id}: {other:?}"),
    };
    store.accept(&from("a2a", "worker")).expect("half the room");
    store
        .accept(&from("mcp", "worker"))
        .expect("the other half");
    assert_eq!(refused("mcp", "worker"), ("mcp_spirit", 2));
    assert_eq!(refused("a2a", "worker"), ("a2a_spirit", 2));
    store
        .accept(&request("the door's own", None))
        .expect("the door is not in the room");

    store
        .accept(&from("mcp", "analyst"))
        .expect("one task each on A2A and MCP so far");
    assert_eq!(refused("mcp", "analyst"), ("mcp_peer", 2));
    store
        .accept(&from("a2a", "analyst"))
        .expect("the same name on A2A has its own count");
    let other = AcceptRequest {
        actor: "other",
        ..from("mcp", "third")
    };
    store.accept(&other).expect("third MCP task of the Host");
    let full = store.accept(&AcceptRequest {
        actor: "another",
        ..from("mcp", "third")
    });
    assert!(
        matches!(
            full,
            Err(StoreError::QuotaExceeded {
                scope: "mcp_host",
                limit: 3
            })
        ),
        "{full:?}"
    );
}

#[test]
fn an_erased_key_is_refused_until_its_tombstone_expires() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let digest = store.idem.as_ref().expect("digest secret").scoped_digest(
        Scope::Door,
        "op:alice",
        "worker",
        "K",
    );
    let until = fixture.clock.now() + 3 * DAY_NS;
    store
        .lock()
        .execute(
            "INSERT INTO tombstone (scope, key_digest, expires_ns) VALUES ('door', ?1, ?2)",
            rusqlite::params![digest, until],
        )
        .expect("tombstone");
    let refused = store
        .accept(&request("text", Some(door_key("K"))))
        .expect_err("erased");
    assert_eq!(refused, StoreError::KeyErased { until_ns: until });
    assert_eq!(count(&store, "task"), 0);
    fixture.clock.advance(3 * DAY_NS);
    let fresh = store
        .accept(&request("text", Some(door_key("K"))))
        .expect("after expiry");
    assert!(!fresh.replayed);
    assert_eq!(
        count(&store, "tombstone"),
        0,
        "the expired tombstone is removed"
    );
}

/// At `max_store_bytes` accept refuses, every earlier task stays readable and nothing live is evicted, even a
/// terminal task that could have made room.
#[test]
fn at_max_store_bytes_accept_refuses_and_evicts_nothing() {
    let fixture = Fixture::new();
    let config = StoreConfig {
        max_store_bytes: 256 * 1024,
        ..fixture.config()
    };
    let store = fixture
        .try_open(config, Some(super::kit::keys_over(&fixture.kms)))
        .expect("open");
    let filler = "x".repeat(2_000);
    let mut accepted = Vec::new();
    let refusal = loop {
        let text = format!("{filler}{}", accepted.len());
        match store.accept(&request(&text, None)) {
            Ok(done) => accepted.push((done.task_id, text)),
            Err(error) => break error,
        }
        assert!(accepted.len() < 1_000, "the cap never bit");
    };
    assert_eq!(refusal, StoreError::Full);
    assert_eq!(refusal.code(), "task_store_full");
    assert!(accepted.len() >= 2);
    // The oldest task ends: it would be the one to evict, and it must stay. Ending frees text inside pages, not
    // whole pages, so the stored size is unchanged and accept is still refused.
    end_task(
        &store,
        &accepted[0].0,
        "completed",
        fixture.clock.now(),
        DAY_NS,
    );
    assert_eq!(
        store
            .accept(&request("one more", None))
            .expect_err("still full"),
        StoreError::Full
    );
    assert_eq!(
        count(&store, "task"),
        i64::try_from(accepted.len()).expect("small")
    );
    assert_eq!(
        count(&store, "ledger"),
        i64::try_from(accepted.len()).expect("small")
    );
    for (id, text) in accepted.iter().skip(1) {
        assert_eq!(
            store.request_text(id).expect("readable").as_deref(),
            Some(text.as_str())
        );
    }
    assert!(
        store.task(&accepted[0].0).expect("read").is_some(),
        "the first task is still there"
    );
}

/// A disk that fills mid-transaction (SQLite reports it as SQLITE_FULL, as for ENOSPC) refuses the accept, writes
/// nothing, raises no fence (the state is known: nothing committed), keeps every earlier task, and accepts again
/// once there is room.
#[test]
fn a_full_disk_refuses_without_a_fence_and_keeps_every_earlier_task() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let first = store
        .accept(&request("first task", Some(door_key("K1"))))
        .expect("first");
    let pages: i64 = store
        .lock()
        .query_row("PRAGMA page_count", [], |row| row.get(0))
        .expect("pages");
    store
        .lock()
        .execute_batch(&format!("PRAGMA max_page_count = {pages};"))
        .expect("shrink the room");
    let big = "y".repeat(256 * 1024);
    let refused = store
        .accept(&request(&big, Some(door_key("K2"))))
        .expect_err("the disk is full");
    assert_eq!(refused, StoreError::Full);
    assert_eq!(count(&store, "task"), 1);
    assert_eq!(count(&store, "idem"), 1);
    assert_eq!(count(&store, "task_key"), 1);
    assert_eq!(
        store.request_text(&first.task_id).expect("read").as_deref(),
        Some("first task")
    );
    store
        .lock()
        .execute_batch("PRAGMA max_page_count = 1000000;")
        .expect("room again");
    let second = store
        .accept(&request(&big, Some(door_key("K2"))))
        .expect("accepts again once there is room");
    assert!(!second.replayed);
    assert_eq!(count(&store, "task"), 2);
}
