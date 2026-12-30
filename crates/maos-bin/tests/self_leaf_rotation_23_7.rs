#![cfg(feature = "network")]
#![forbid(unsafe_code)]

//! Story 23-7 — hermetic production-path witnesses for revision 3 §5 (W1–W4) and the own-leaf
//! legs of AC2, on real `maos` daemons, real mTLS loopback and the existing operator door.
//!
//! Nothing here fabricates an outcome. The only things a test chooses are production inputs:
//! config files, signed manifests, certificate material, the per-boot nonce
//! (`MAOS_TEST_BOOT_NONCE`) and the moment an in-process authority delivers a signed reissue.
//! Consent is always `POST /v1/a2a/repins/<peer>` on the receiving daemon's own door, with the
//! nonce read back from that daemon's pending request. Durable state is read back with
//! `FilePinStore` after SIGTERM.
//!
//! Wall-clock rule: `eventually` is a deadline, not an assertion. The only intentional waits are
//! negative controls that must observe nothing across a full existing confirmation interval.

#[path = "support/rotation_23_7.rs"]
mod rotation_23_7;
#[path = "support/rotation_daemon_14_2a.rs"]
mod rotation_daemon;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use maos_a2a_core::PeerCertFingerprint;
use rotation_23_7::*;
use rotation_daemon::{mint_identity, Identity};

/// One confirmation interval (`(30 + 1) / 2 = 15 s`) plus margin: long enough that a negative
/// control observes at least one existing Pull attempt by every daemon.
const ONE_TICK: Duration = Duration::from_secs(20);

struct Host {
    name: &'static str,
    dir: PathBuf,
    id: Identity,
    relay: Relay,
}

fn host(root: &Path, name: &'static str) -> Host {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).expect("host dir");
    Host {
        name,
        id: mint_identity(&dir, name),
        relay: Relay::new(),
        dir,
    }
}

fn peer<'a>(
    host: &'a Host,
    declared: &'a PeerCertFingerprint,
    pinned: &'a PeerCertFingerprint,
    nonce: u64,
) -> PeerCfg<'a> {
    PeerCfg {
        name: host.name,
        endpoint: host.relay.endpoint(),
        declared,
        pinned,
        nonce,
    }
}

fn start(
    host: &Host,
    own: &Identity,
    manifest: &str,
    peers: Vec<PeerCfg<'_>>,
    nonce: u64,
) -> Daemon {
    let config = write_host(&HostCfg {
        name: host.name,
        dir: &host.dir,
        own,
        manifest,
        peers,
    });
    let daemon = boot_ok(host.name, &host.dir, &config, nonce);
    host.relay.point_at(daemon.a2a_port);
    daemon
}

fn scratch(tag: &str) -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix(&format!("maos-23-7-{tag}-"))
        .tempdir()
        .expect("scratch dir")
}

/// The operator-visible LOCAL receipt: `host`'s own daemon has applied or confirmed a manifest
/// artifact from `from` on its own authenticated receive path (never the remote Pull ACK, never
/// the peer's report), and its admission phase is `ready`.
async fn local_receipt_observed(label: &str, daemon: &Daemon, from: &str) -> u64 {
    eventually(label, TICK_BUDGET, || {
        let identity = daemon.self_identity();
        assert_eq!(
            identity["artifact_receipt_source"],
            "local_authenticated_artifact_apply_or_confirm"
        );
        (identity["admission_phase"] == "ready")
            .then(|| identity["artifact_receipt_clock_secs"][from].as_u64())
            .flatten()
    })
    .await
}

// ───────────────────────────── W1: alternate artifact holder ─────────────────────────────

/// W1 — X has rotated and serves its CURRENT leaf as a real daemon. P missed X's reissue; Y
/// (nonrotating, holds the artifact) and Q (an independent healthy requester) are running. P→Y
/// and Y→P both need real nonce consent. P↔X is refused at TLS first; Y must stay up, keep
/// serving Q, and after consent the NEXT existing Pull from P must cause a NEW reverse Push that
/// P applies. Then P↔X ordinary frames are admitted both ways, P promotes X durably, and the
/// promoted record survives a controlled stop.
///
/// Proof boundary: ordinary frames here are sent by [`AppDriver`] — production transport
/// presenting the live daemon's installed leaf and boot nonce — into the REAL recipient daemon.
/// The sending daemon's own ordinary egress is exercised separately by
/// `t_23_7_a_sending_daemons_ordinary_dial_to_a_rotated_peer_is_refused_journaled_and_budgeted`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t_23_7_w1_alternate_holder_recovers_on_the_next_existing_pull_after_consent() {
    let root = scratch("w1");
    let (y, p, q, x) = (
        host(root.path(), "host-y"),
        host(root.path(), "host-p"),
        host(root.path(), "host-q"),
        host(root.path(), "host-x"),
    );
    let x_new = mint_identity(&x.dir, "host-x-next");
    let (ny, np, nq, nx) = (1101, 1102, 1103, 1104);
    let (stale_p_at_y, stale_y_at_p) = (9001, 9002);
    let signed = |version, x_fp: &PeerCertFingerprint| {
        manifest(
            version,
            LEASE_SECS,
            &[
                ("host-y", &y.id.fingerprint),
                ("host-p", &p.id.fingerprint),
                ("host-q", &q.id.fingerprint),
                ("host-x", x_fp),
            ],
        )
    };
    let v1 = signed(1, &x.id.fingerprint);
    let v2 = signed(2, &x_new.fingerprint);
    let (fy, fp, fq) = (&y.id.fingerprint, &p.id.fingerprint, &q.id.fingerprint);
    let (fx_old, fx_new) = (&x.id.fingerprint, &x_new.fingerprint);

    // X is the ROTATED host: a real daemon whose installed, served leaf is the declared one.
    let mut daemon_x = start(
        &x,
        &x_new,
        &v2,
        vec![
            peer(&y, fy, fy, ny),
            peer(&p, fp, fp, np),
            peer(&q, fq, fq, nq),
        ],
        nx,
    );
    assert_eq!(
        served_leaf(daemon_x.a2a_port, &p.id).as_ref(),
        Ok(fx_new),
        "X serves its current (rotated) leaf"
    );
    // Y holds v2 on disk. Its pin for P carries a nonce P will NOT present (P→Y needs consent);
    // its pins for Q and the rotated X are exact.
    let mut daemon_y = start(
        &y,
        &y.id,
        &v2,
        vec![
            peer(&p, fp, fp, stale_p_at_y),
            peer(&q, fq, fq, nq),
            peer(&x, fx_new, fx_new, nx),
        ],
        ny,
    );
    // Y must not reach P before P's boot Pull reaches Y: a Pull from Y would carry Y's new nonce,
    // invalidate P's pin for Y, and P could never dial Y again. Until step 1 the route to P is
    // closed; from then on Y's own pin for P is invalidated, so Y cannot dial P before consent.
    p.relay.sever(true);
    // Each daemon sweeps every 15 s from its own start, so this gap is how long step 3 has between
    // Y's sweep and P's. One daemon boot (about one POLL) is too short: a poll then sees both.
    tokio::time::sleep(Duration::from_secs(5)).await;
    // P is stale at v1: it pins the RETIRED X leaf, with X's live nonce, and a wrong nonce for Y.
    let mut daemon_p = start(
        &p,
        &p.id,
        &v1,
        vec![peer(&y, fy, fy, stale_y_at_p), peer(&x, fx_old, fx_old, nx)],
        np,
    );
    let p_at_v1 = AppDriver::speaking_for(&daemon_p, &p.id, &v1);
    let x_at_v2 = AppDriver::speaking_for(&daemon_x, &x_new, &v2);

    // 0. Initial P↔X refusal, at each daemon's own decision (not a Pull ACK).
    //    P's own dial of X is refused at P (it pins the retired leaf)…
    eventually("P's own dial of X is refused", TICK_BUDGET, || {
        daemon_p.self_identity()["last_pull_errors"]["host-x"]
            .as_str()
            .filter(|error| !error.is_empty())
            .map(|_| ())
    })
    .await;
    //    …a P-credential ordinary frame to the real X daemon dies on P's pin for the retired leaf…
    let error = refused(
        "P→X while P pins the retired X",
        &p_at_v1,
        &Wire::of(&daemon_x, fx_old, nx),
    )
    .await;
    assert!(is_wire_refusal(&error), "{error:?}");
    //    …and an X-credential ordinary frame is refused by the real P daemon at TLS.
    let error = refused(
        "X→P while P pins the retired X",
        &x_at_v2,
        &Wire::of(&daemon_p, fp, np),
    )
    .await;
    assert!(is_wire_refusal(&error), "{error:?}");
    assert!(
        daemon_p.pending_for("host-x").is_none() && daemon_x.pending_for("host-p").is_none(),
        "TLS refusal creates no pending re-pin"
    );
    assert!(daemon_p.windows().is_empty() && daemon_x.peer_version("host-p").is_none());

    // 1. P's boot Pull reaches Y with a NEW nonce: a real receiver-side pending detection.
    let pending = eventually("Y detects P's new nonce", TICK_BUDGET, || {
        daemon_y.pending_for("host-p")
    })
    .await;
    p.relay.sever(false);
    assert_eq!(nonce_of(&pending, "observed_boot_nonce"), np);
    assert_eq!(pending["pinned_fingerprint"], p.id.fingerprint.wire());
    assert!(
        daemon_p.windows().is_empty(),
        "P has not applied anything yet"
    );

    // 2. Omit P→Y consent across one full confirmation interval: P stays at v1, Y stays up,
    //    and P's ordinary frame is refused by Y's pin decision.
    never_dialed(
        "P applies without P→Y consent",
        ONE_TICK,
        &y.relay,
        || daemon_p.window_for("host-x"),
    )
    .await;
    assert!(daemon_y.alive() && daemon_p.alive() && daemon_x.alive());
    assert!(daemon_y.pending_for("host-p").is_some());
    let error = refused("P→Y before consent", &p_at_v1, &Wire::of(&daemon_y, fy, ny)).await;
    assert!(is_wire_refusal(&error), "{error:?}");

    // 3. Consent authorizes the nonce. P still must refresh its manifest.
    //
    //    ORDER MATTERS, and it is a property of the two independent 15 s sweeps, not of Y: once
    //    Y's own scheduled Pull is admitted by P it carries Y's restarted nonce, P's pin for Y is
    //    invalidated by that very frame, and P can no longer dial Y until P's own operator
    //    consents (step 6). So P's Pull must be the FIRST one to cross after Y's consent. Both
    //    sweeps have the same period, so consenting right after Y's sweep — and only when P did
    //    not sweep in the same poll — leaves P's next sweep strictly before Y's next one.
    //    Consenting at an arbitrary instant (e.g. right after the one-interval silence above,
    //    which ends just after P's sweep) hands the race to Y deterministically.
    let swept_by_y = |daemon_y: &Daemon| {
        daemon_y
            .log()
            .matches("cohort courier ScheduledPull for host-p failed:")
            .count()
    };
    let swept_by_p = |daemon_p: &Daemon| {
        daemon_p
            .log()
            .matches("cohort courier ScheduledPull for host-y failed:")
            .count()
    };
    let mut seen = (swept_by_y(&daemon_y), swept_by_p(&daemon_p));
    eventually(
        "a poll that sees Y's sweep and not P's",
        TICK_BUDGET,
        || {
            let now = (swept_by_y(&daemon_y), swept_by_p(&daemon_p));
            let before = std::mem::replace(&mut seen, now);
            (now.0 > before.0 && now.1 == before.1).then_some(())
        },
    )
    .await;
    assert_eq!(daemon_y.approve("host-p", np), 200);
    assert_eq!(nonce_of(&daemon_y.pin_row("host-p"), "boot_nonce"), np);
    assert!(daemon_y.pin_row("host-p")["invalidated"].is_null());

    // 4. P's next Pull admits a reverse Push. A pending nonce alone does not
    // distinguish it from Y's scheduled Pull, so verify the disposition at Y.
    let reverse = eventually("P detects Y's restarted nonce", TICK_BUDGET, || {
        daemon_p.pending_for("host-y")
    })
    .await;
    assert_eq!(nonce_of(&reverse, "observed_boot_nonce"), ny);
    eventually(
        "Y records the refused ReversePush to P",
        TICK_BUDGET,
        || {
            daemon_y
                .log()
                .contains("cohort courier ReversePush for host-p failed:")
                .then_some(())
        },
    )
    .await;
    assert!(
        daemon_p.windows().is_empty(),
        "the refused reverse Push applied nothing"
    );

    // 5. Failed reverse worker survival: Y is alive, answers on its door, and a healthy
    //    requester that connects AFTER the failure is served by a real reverse Push.
    assert!(
        daemon_y.alive(),
        "a refused reverse Push must not end Y's service"
    );
    let mut daemon_q = start(
        &q,
        &q.id,
        &v1,
        vec![peer(&y, fy, fy, ny), peer(&x, fx_old, fx_old, nx)],
        nq,
    );
    let window = eventually("Q applies Y's reverse Push", TICK_BUDGET, || {
        daemon_q.window_for("host-x")
    })
    .await;
    assert_eq!(window["next"], x_new.fingerprint.wire());
    assert!(
        daemon_p.windows().is_empty(),
        "P is still refused while Q is healthy"
    );
    assert!(daemon_y.alive() && daemon_q.alive());

    // 6. Operator consent at P for Y's observed nonce, then the NEXT existing Pull.
    assert_eq!(daemon_p.approve("host-y", ny), 200);
    let applied = eventually("P applies a NEW reverse Push", TICK_BUDGET, || {
        daemon_p.window_for("host-x")
    })
    .await;
    assert_eq!(applied["next"], x_new.fingerprint.wire());
    assert_eq!(applied["manifest_version"], 2);

    // 7. Both directions: Y sees P's subsequent Pull at the applied version.
    eventually("Y records P's Pull at v2", TICK_BUDGET, || {
        daemon_y
            .peer_version("host-p")
            .filter(|row| row["declared_version"] == 2 && row["valid"] == true)
    })
    .await;
    assert!(daemon_y.alive() && daemon_p.alive() && daemon_q.alive() && daemon_x.alive());

    // 8. Recovered P↔X ordinary traffic, window open: P now holds v2 and trusts X's new leaf.
    let p_at_v2 = AppDriver::speaking_for(&daemon_p, &p.id, &v2);
    admitted(
        "P→X after recovery",
        TICK_BUDGET,
        &p_at_v2,
        &Wire::of(&daemon_x, fx_new, nx),
    )
    .await;
    admitted(
        "X→P after recovery",
        TICK_BUDGET,
        &x_at_v2,
        &Wire::of(&daemon_p, fp, np),
    )
    .await;

    // 9. The production closer promotes X's new leaf at P; traffic still flows both ways.
    let g = maos_cohort::cold_deployment_t_grace() + Duration::from_secs((LEASE_SECS + 1) / 2);
    let promoted = eventually(
        "P promotes X's new leaf",
        g + Duration::from_secs(60),
        || {
            Some(daemon_p.pin_row("host-x")).filter(|row| {
                row["fingerprint"] == fx_new.wire() && row["generation"].as_u64() >= Some(1)
            })
        },
    )
    .await;
    assert!(promoted["invalidated"].is_null());
    admitted(
        "P→X after promotion",
        TICK_BUDGET,
        &p_at_v2,
        &Wire::of(&daemon_x, fx_new, nx),
    )
    .await;
    admitted(
        "X→P after promotion",
        TICK_BUDGET,
        &x_at_v2,
        &Wire::of(&daemon_p, fp, np),
    )
    .await;

    // 10. Exact durable tuple at P after a controlled stop: X's promotion survives.
    daemon_p.stop();
    let image = daemon_p.durable_image();
    assert_eq!(image.floor(), Some(expected_floor(&v2)));
    let pin_y = image.record("host-y");
    assert_eq!(pin_y.pin.boot_nonce, ny);
    assert!(pin_y.pin.invalidated.is_none());
    let record_x = image.record("host-x");
    assert!(record_x.promoted, "X's promotion is durable at P");
    assert_eq!(record_x.pin.fingerprint, *fx_new);
    assert_eq!(record_x.pin.boot_nonce, nx);
}

/// Ordinary admission in both directions. Each direction retries inside its own bounded window
/// (`admitted`): a recipient that is still settling its lease or phase is "not yet", not a failure.
async fn ordinary_pair(a: (&Daemon, &Identity, u64), b: (&Daemon, &Identity, u64), manifest: &str) {
    let a_driver = AppDriver::speaking_for(a.0, a.1, manifest);
    let b_driver = AppDriver::speaking_for(b.0, b.1, manifest);
    let a_wire = Wire::of(a.0, &a.1.fingerprint, a.2);
    let b_wire = Wire::of(b.0, &b.1.fingerprint, b.2);
    tokio::join!(
        admitted(
            "ordinary admission in the forward direction",
            TICK_BUDGET,
            &a_driver,
            &b_wire
        ),
        admitted(
            "ordinary admission in the reverse direction",
            TICK_BUDGET,
            &b_driver,
            &a_wire
        ),
    );
}

// ─────────────────────────────── W2: sole holder ────────────────────────────────────────

/// W2 — X is the sole holder and already serves its new leaf. P is stopped and provisioned by
/// hand: signed manifest, both configuration surfaces naming the new X, X's live nonce, matching
/// own material. Boot alone is insufficient; X must approve P's new nonce and the subsequent
/// scheduled Pull plus reverse Push must complete.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t_23_7_w2_sole_holder_needs_both_surfaces_and_holder_consent() {
    let root = scratch("w2");
    let (x, p) = (host(root.path(), "host-x"), host(root.path(), "host-p"));
    let x_old = mint_identity(&x.dir, "host-x-retired");
    let (nx, np_old, np) = (2001, 2000, 2002);
    let v2 = manifest(
        2,
        LEASE_SECS,
        &[("host-x", &x.id.fingerprint), ("host-p", &p.id.fingerprint)],
    );
    let (fx, fp) = (&x.id.fingerprint, &p.id.fingerprint);

    let v1 = manifest(
        1,
        LEASE_SECS,
        &[("host-x", &x_old.fingerprint), ("host-p", fp)],
    );
    let mut stale = start(
        &p,
        &p.id,
        &v1,
        vec![peer(&x, &x_old.fingerprint, &x_old.fingerprint, nx)],
        np_old,
    );
    stale.stop();
    let stale_image = stale.durable_image();
    assert_eq!(stale_image.floor(), Some(expected_floor(&v1)));
    assert_eq!(
        stale_image.record("host-x").pin.fingerprint,
        x_old.fingerprint
    );

    let mut daemon_x = start(&x, &x.id, &v2, vec![peer(&p, fp, fp, np_old)], nx);
    assert_eq!(
        daemon_x.audit_rows("cohort:daemon-started").len(),
        1,
        "the holder's current instance is the one whose nonce P is provisioned with"
    );

    // Negative plants, one required surface omitted each: a distinct boot refusal, no peer effect.
    let plane_a_only = write_host(&HostCfg {
        name: p.name,
        dir: &p.dir,
        own: &p.id,
        manifest: &v2,
        peers: vec![PeerCfg {
            name: x.name,
            endpoint: x.relay.endpoint(),
            declared: fx,
            pinned: &x_old.fingerprint,
            nonce: nx,
        }],
    });
    let refused = boot(p.name, &p.dir, &plane_a_only, np).err().expect(
        "[[peers]] naming the new X while [[tcp.peer_pins]] still names the retired X must not boot",
    );
    assert!(
        refused.contains("tcp.peer_pins entry for cohort member host-x does not match"),
        "{refused}"
    );
    let plane_b_only = write_host(&HostCfg {
        name: p.name,
        dir: &p.dir,
        own: &p.id,
        manifest: &v2,
        peers: vec![PeerCfg {
            name: x.name,
            endpoint: x.relay.endpoint(),
            declared: &x_old.fingerprint,
            pinned: fx,
            nonce: nx,
        }],
    });
    let refused = boot(p.name, &p.dir, &plane_b_only, np).err().expect(
        "[[tcp.peer_pins]] naming the new X while [[peers]] still names the retired X must not boot",
    );
    assert!(
        refused.contains("file.peers entry for cohort member host-x does not match"),
        "{refused}"
    );
    assert!(
        daemon_x.pending_for("host-p").is_none(),
        "a refused boot dialed nothing"
    );

    // The provisioned boot.
    let mut daemon_p = start(&p, &p.id, &v2, vec![peer(&x, fx, fx, nx)], np);
    let pending = eventually("X detects P's new nonce", TICK_BUDGET, || {
        daemon_x.pending_for("host-p")
    })
    .await;
    assert_eq!(nonce_of(&pending, "observed_boot_nonce"), np);
    assert_eq!(nonce_of(&pending, "prior_boot_nonce"), np_old);
    let booted_x = daemon_x.latest_boot_nonce().expect("X's boot audit row");
    let booted_p = daemon_p.latest_boot_nonce().expect("P's boot audit row");
    assert_eq!(booted_x, nx);
    assert_eq!(booted_p, np);

    // Boot alone is insufficient: across a full interval X has recorded no Pull from P.
    never_dialed("X admits P without consent", ONE_TICK, &x.relay, || {
        daemon_x.peer_version("host-p")
    })
    .await;
    assert!(daemon_p.alive() && daemon_x.alive());

    // Consent at X, then the next existing Pull and its reverse Push.
    assert_eq!(
        nonce_of(&pending, "observed_boot_nonce"),
        booted_p,
        "X consents to the nonce P actually booted with"
    );
    assert_eq!(daemon_x.approve("host-p", booted_p), 200);
    eventually("X admits P's Pull at the signed tuple", TICK_BUDGET, || {
        daemon_x
            .peer_version("host-p")
            .filter(|row| row["declared_version"] == 2 && row["valid"] == true)
    })
    .await;
    local_receipt_observed(
        "P locally received X's artifact after the Pull",
        &daemon_p,
        "host-x",
    )
    .await;
    // X's lease can expire during the deliberate no-consent interval. Its
    // own receipt, not P's Pull ACK, proves the reverse lease renewal.
    local_receipt_observed("X renews from P after nonce repair", &daemon_x, "host-p").await;
    ordinary_pair((&daemon_p, &p.id, np), (&daemon_x, &x.id, nx), &v2).await;
    assert!(daemon_x.alive() && daemon_p.alive());

    daemon_p.stop();
    let image = daemon_p.durable_image();
    assert_eq!(image.floor(), Some(expected_floor(&v2)));
    assert_eq!(image.record("host-x").pin.fingerprint, *fx);
    assert_eq!(
        image.record("host-x").pin.boot_nonce,
        booted_x,
        "P's route to X is pinned to the nonce X actually booted with"
    );
    assert_eq!(
        (
            &image.record("host-x").anchor.0,
            image.record("host-x").anchor.1
        ),
        (fx, nx),
        "the reseeded anchor is the provisioned [[tcp.peer_pins]] entry"
    );
}

// ─────────────────────────────── W3: rotating latch ─────────────────────────────────────

/// W3 — Y holds an open window for P. P restarts with a different nonzero nonce: the latch.
/// Same-leaf consent and the window's own expiry cannot clear it. Offline repair, one host at
/// a time, then each route's nonce and Pull/Push independently.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t_23_7_w3_a_rotating_latch_is_not_cleared_by_consent_or_expiry_only_by_offline_repair() {
    let root = scratch("w3");
    let (a, y, p) = (
        host(root.path(), "host-a"),
        host(root.path(), "host-y"),
        host(root.path(), "host-p"),
    );
    let p_new = mint_identity(&p.dir, "host-p-next");
    let (na, ny, np1, np2, np3, ny2) = (3001, 3002, 3003, 3004, 3005, 3006);
    let signed = |version, p_fp: &PeerCertFingerprint| {
        manifest(
            version,
            LEASE_SECS,
            &[
                ("host-a", &a.id.fingerprint),
                ("host-y", &y.id.fingerprint),
                ("host-p", p_fp),
            ],
        )
    };
    let v1 = signed(1, &p.id.fingerprint);
    let v2 = signed(2, &p_new.fingerprint);
    let (fa, fy, fp0, fp1) = (
        &a.id.fingerprint,
        &y.id.fingerprint,
        &p.id.fingerprint,
        &p_new.fingerprint,
    );

    let _daemon_a = start(
        &a,
        &a.id,
        &v2,
        vec![peer(&y, fy, fy, ny), peer(&p, fp1, fp1, np1)],
        na,
    );
    let mut daemon_y = start(
        &y,
        &y.id,
        &v1,
        vec![peer(&a, fa, fa, na), peer(&p, fp0, fp0, np1)],
        ny,
    );
    let opened = eventually(
        "Y applies A's reverse Push and opens P's window",
        TICK_BUDGET,
        || daemon_y.window_for("host-p"),
    )
    .await;
    assert_eq!(opened["next"], p_new.fingerprint.wire());
    let opened_at = Instant::now();

    // P restarts on its OLD leaf with a different nonzero nonce while the window is open.
    let mut daemon_p = start(&p, &p.id, &v1, vec![peer(&y, fy, fy, ny)], np2);
    let detected = eventually(
        "Y detects P's new nonce during the window",
        TICK_BUDGET,
        || daemon_y.pending_for("host-p"),
    )
    .await;
    assert_eq!(nonce_of(&detected, "observed_boot_nonce"), np2);
    assert!(
        daemon_y.window_for("host-p").is_none(),
        "the nonce mismatch removes the window"
    );
    assert!(!daemon_y.pin_row("host-p")["invalidated"].is_null());

    // Same-leaf re-pin cannot clear it: the first approval of the fresh pending request is a
    // store refusal (409) for the rotating detection, which consumes the request.
    let (status, body) = daemon_y.approve_response("host-p", np2);
    assert_eq!(status, 409, "a rotating latch is not approvable: {body}");
    assert_eq!(body["error"], "repin_refused_by_store", "{body}");
    assert!(
        body["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("rotating at detection")),
        "{body}"
    );
    assert!(!daemon_y.pin_row("host-p")["invalidated"].is_null());

    // Timer expiry cannot clear it: wait past the window's candidate G and look again.
    let g = maos_cohort::cold_deployment_t_grace() + Duration::from_secs((LEASE_SECS + 1) / 2);
    tokio::time::sleep((g + Duration::from_secs(2)).saturating_sub(opened_at.elapsed())).await;
    assert!(!daemon_y.pin_row("host-p")["invalidated"].is_null());
    assert_ne!(daemon_y.approve("host-p", np2), 200);
    assert_eq!(daemon_y.pin_row("host-p")["fingerprint"], fp0.wire());
    assert_eq!(daemon_y.pin_row("host-p")["generation"], 0);
    assert!(
        daemon_y.peer_version("host-p").is_none(),
        "P stays isolated"
    );

    // Offline repair, one host at a time. First P: stop, re-provision with its CURRENT
    // declaration (v2, new leaf, both surfaces, Y's pin deliberately stale: Y will restart).
    daemon_p.stop();
    let mut daemon_p = start(
        &p,
        &p_new,
        &v2,
        vec![peer(&y, fy, fy, ny), peer(&a, fa, fa, na)],
        np3,
    );
    assert_eq!(
        served_leaf(daemon_p.a2a_port, &a.id).as_ref(),
        Ok(fp1),
        "P serves the forward material"
    );
    // Then Y: stop, carry v2 and the new P anchor with P's CURRENT nonce, keep the pin file.
    daemon_y.stop();
    let mut daemon_y = start(
        &y,
        &y.id,
        &v2,
        vec![peer(&a, fa, fa, na), peer(&p, fp1, fp1, np3)],
        ny2,
    );
    let repaired = daemon_y.pin_row("host-p");
    assert_eq!(repaired["fingerprint"], fp1.wire());
    assert!(
        repaired["invalidated"].is_null(),
        "offline repair re-seeded the latched pin"
    );

    // Route P→Y: nonces match, so the Pull is admitted with no consent at all.
    eventually("Y admits P's Pull", TICK_BUDGET, || {
        daemon_y
            .peer_version("host-p")
            .filter(|row| row["valid"] == true)
    })
    .await;
    // Route Y→P: Y has a NEW nonce; P must detect it and consent, then the next Pull applies.
    let at_p = eventually("P detects Y's restarted nonce", TICK_BUDGET, || {
        daemon_p.pending_for("host-y")
    })
    .await;
    assert_eq!(nonce_of(&at_p, "observed_boot_nonce"), ny2);
    assert_eq!(daemon_p.approve("host-y", ny2), 200);
    local_receipt_observed(
        "P locally received Y's artifact after the Pull",
        &daemon_p,
        "host-y",
    )
    .await;
    local_receipt_observed("Y renews from P after offline repair", &daemon_y, "host-p").await;
    ordinary_pair((&daemon_p, &p_new, np3), (&daemon_y, &y.id, ny2), &v2).await;
    assert!(daemon_y.alive() && daemon_p.alive());
    daemon_p.stop();
    assert_eq!(daemon_p.durable_image().floor(), Some(expected_floor(&v2)));
}

// ─────────────────────────────── W4: retired leaf ───────────────────────────────────────

/// W4 — Y already promoted P's new leaf; P still presents the old one. TLS refusal creates no
/// pending re-pin and P stays isolated. Valid forward material then gets real nonce consent,
/// Pull and reverse Push on the corrected route.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t_23_7_w4_a_retired_leaf_is_isolated_until_valid_forward_material_is_consented() {
    let root = scratch("w4");
    let (a, y, p) = (
        host(root.path(), "host-a"),
        host(root.path(), "host-y"),
        host(root.path(), "host-p"),
    );
    let p_new = mint_identity(&p.dir, "host-p-next");
    let (na, ny, np_old, np_fwd) = (4001, 4002, 4003, 4004);
    let signed = |version, p_fp: &PeerCertFingerprint| {
        manifest(
            version,
            LEASE_SECS,
            &[
                ("host-a", &a.id.fingerprint),
                ("host-y", &y.id.fingerprint),
                ("host-p", p_fp),
            ],
        )
    };
    let v1 = signed(1, &p.id.fingerprint);
    let v2 = signed(2, &p_new.fingerprint);
    let (fa, fy, fp0, fp1) = (
        &a.id.fingerprint,
        &y.id.fingerprint,
        &p.id.fingerprint,
        &p_new.fingerprint,
    );

    let _daemon_a = start(
        &a,
        &a.id,
        &v2,
        vec![peer(&y, fy, fy, ny), peer(&p, fp1, fp1, np_old)],
        na,
    );
    let mut daemon_y = start(
        &y,
        &y.id,
        &v1,
        vec![peer(&a, fa, fa, na), peer(&p, fp0, fp0, np_old)],
        ny,
    );
    eventually(
        "Y opens P's window from A's reverse Push",
        TICK_BUDGET,
        || daemon_y.window_for("host-p"),
    )
    .await;
    // The window closes on its production closer and the pin is PROMOTED (no waiting assertion:
    // this is a bounded observation of a state change).
    let g = maos_cohort::cold_deployment_t_grace() + Duration::from_secs((LEASE_SECS + 1) / 2);
    let promoted = eventually(
        "Y promotes P's new leaf",
        g + Duration::from_secs(60),
        || {
            Some(daemon_y.pin_row("host-p")).filter(|row| {
                row["fingerprint"] == fp1.wire() && row["generation"].as_u64() >= Some(1)
            })
        },
    )
    .await;
    assert!(promoted["invalidated"].is_null());

    let digest_intent = "cohort:peer-identity-refusals";
    assert!(daemon_y.audit_rows(digest_intent).is_empty());
    // P still presents the retired leaf: TLS refusal, no pending re-pin, no pin damage.
    let mut stale_p = start(&p, &p.id, &v1, vec![peer(&y, fy, fy, ny)], np_old);
    eventually("P's Pull is refused", TICK_BUDGET, || {
        stale_p.self_identity()["last_pull_errors"]["host-y"]
            .as_str()
            .filter(|error| !error.is_empty())
            .map(|_| ())
    })
    .await;
    assert!(
        daemon_y.pending_for("host-p").is_none(),
        "TLS refusal creates no pending re-pin"
    );
    assert!(daemon_y.pin_row("host-p")["invalidated"].is_null());
    assert!(daemon_y.peer_version("host-p").is_none());
    assert!(stale_p.alive() && daemon_y.alive());
    stale_p.stop();

    // Valid forward material: the CURRENT declaration, new nonce.
    let mut daemon_p = start(
        &p,
        &p_new,
        &v2,
        vec![peer(&y, fy, fy, ny), peer(&a, fa, fa, na)],
        np_fwd,
    );
    let pending = eventually("Y detects the corrected route's nonce", TICK_BUDGET, || {
        daemon_y.pending_for("host-p")
    })
    .await;
    assert_eq!(nonce_of(&pending, "observed_boot_nonce"), np_fwd);
    assert_eq!(pending["pinned_fingerprint"], fp1.wire());
    assert_eq!(daemon_y.approve("host-p", np_fwd), 200);

    eventually(
        "Y admits P's Pull on the corrected route",
        TICK_BUDGET,
        || {
            daemon_y
                .peer_version("host-p")
                .filter(|row| row["declared_version"] == 2 && row["valid"] == true)
        },
    )
    .await;
    local_receipt_observed(
        "P locally received Y's artifact after the Pull",
        &daemon_p,
        "host-y",
    )
    .await;
    ordinary_pair((&daemon_p, &p_new, np_fwd), (&daemon_y, &y.id, ny), &v2).await;
    eventually(
        "Y records an unattributed flat-listener refusal",
        Duration::from_secs(65),
        || {
            daemon_y.audit_rows(digest_intent).into_iter().find(|row| {
                serde_json::from_str::<serde_json::Value>(row).is_ok_and(|row| {
                    row["direction"] == "listen"
                        && row["buckets"].as_array().is_some_and(Vec::is_empty)
                        && row["overflow"][0].as_u64().is_some_and(|count| count >= 1)
                })
            })
        },
    )
    .await;

    daemon_y.stop();
    let image = daemon_y.durable_image();
    assert!(image.record("host-p").promoted, "durable promotion at Y");
    assert_eq!(image.record("host-p").pin.fingerprint, *fp1);
    daemon_p.stop();
    assert_eq!(daemon_p.durable_image().floor(), Some(expected_floor(&v2)));
}

// ───────────────────────────── own-leaf rotation (AC2) ──────────────────────────────────

const ZN: u64 = 5101;
const SN: u64 = 5102;

struct SelfWorld {
    _root: tempfile::TempDir,
    s: Daemon,
    own: Identity,
    old: PeerCertFingerprint,
    z: Authority,
    z_fp: PeerCertFingerprint,
    dir: PathBuf,
    _relays: (Relay, Relay),
}

impl SelfWorld {
    async fn new(tag: &str) -> Self {
        let root = scratch(tag);
        let s_host = host(root.path(), "host-s");
        let z_host = host(root.path(), "host-z");
        let old = s_host.id.fingerprint.clone();
        let z_fp = z_host.id.fingerprint.clone();
        let v1 = manifest(1, LEASE_SECS, &[("host-s", &old), ("host-z", &z_fp)]);
        let s = start(
            &s_host,
            &s_host.id,
            &v1,
            vec![peer(&z_host, &z_fp, &z_fp, ZN)],
            SN,
        );
        let z = Authority::bind(
            "host-z",
            z_host.id,
            ZN,
            "host-s",
            &format!("tls://127.0.0.1:{}", s.a2a_port),
            &old,
            SN,
        )
        .await;
        z_host.relay.point_at(z.port());
        let dir = s_host.dir.clone();
        Self {
            own: s_host.id,
            _root: root,
            s,
            old,
            z,
            z_fp,
            dir,
            _relays: (s_host.relay, z_host.relay),
        }
    }

    fn roster(&self, s_fp: &PeerCertFingerprint) -> [(&'static str, PeerCertFingerprint); 2] {
        [("host-s", s_fp.clone()), ("host-z", self.z_fp.clone())]
    }

    fn declare(&self, version: u64, s_fp: &PeerCertFingerprint) -> String {
        let roster = self.roster(s_fp);
        manifest(
            version,
            LEASE_SECS,
            &[(roster[0].0, &roster[0].1), (roster[1].0, &roster[1].1)],
        )
    }

    async fn push(&self, version: u64, s_fp: &PeerCertFingerprint) {
        self.z
            .push(&self.declare(version, s_fp), "host-s")
            .await
            .unwrap_or_else(|error| panic!("signed reissue v{version} must be delivered: {error}"));
    }

    fn served(&self) -> PeerCertFingerprint {
        served_leaf(self.s.a2a_port, &self.z.identity).expect("a fresh handshake succeeds")
    }

    fn declared_short(&self) -> String {
        self.s.self_identity()["declared"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    fn serving_short(&self) -> String {
        self.s.self_identity()["serving"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    fn started_once(&self) -> bool {
        self.s.audit_rows("cohort:daemon-started").len() == 1
    }
}

/// AC2(a) — material for the declared leaf is ALREADY installed when the declaration moves:
/// the reconcile publishes on that signed move itself, with no restart and no later tick.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t_23_7_immediate_material_is_published_on_the_declaration_move() {
    let mut w = SelfWorld::new("self-immediate").await;
    let next = mint_identity(&w.dir, "host-s-next");
    assert_eq!(w.served(), w.old, "boot constructs the declared leaf");

    install_material(&next, &w.own);
    assert_eq!(
        w.served(),
        w.old,
        "files alone do not publish without a declaration"
    );

    w.push(2, &next.fingerprint).await;
    eventually("the declaration moved", TICK_BUDGET, || {
        (w.declared_short() == next.fingerprint.short()).then_some(())
    })
    .await;
    // A tight budget, far below the 15 s confirmation interval: publication is not tick-driven.
    eventually(
        "the listener serves the new leaf",
        Duration::from_secs(8),
        || (w.served() == next.fingerprint).then_some(()),
    )
    .await;
    assert_eq!(w.serving_short(), next.fingerprint.short());
    assert!(w.s.alive() && w.started_once(), "no restart was needed");
    assert!(
        w.s.log()
            .contains("cohort local leaf reconciliation: Published {"),
        "typed reconcile outcome on stderr"
    );
}

/// AC2(b) — the declaration moves first, the files arrive later: the old leaf keeps serving and
/// the diagnostics say diverged; the NEXT existing confirmation tick publishes, without restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t_23_7_late_material_is_published_on_the_next_confirmation_tick() {
    let mut w = SelfWorld::new("self-late").await;
    let next = mint_identity(&w.dir, "host-s-next");

    w.push(2, &next.fingerprint).await;
    eventually("the declaration moved", TICK_BUDGET, || {
        (w.declared_short() == next.fingerprint.short()).then_some(())
    })
    .await;
    assert_eq!(
        w.served(),
        w.old,
        "Pending: the old files mean the old leaf keeps serving"
    );
    assert_eq!(w.serving_short(), w.old.short());
    assert_eq!(w.s.self_identity()["verdict"], "diverged");
    assert!(
        w.s.log()
            .contains("cohort local leaf reconciliation: Pending {"),
        "typed reconcile outcome on stderr"
    );

    install_material(&next, &w.own);
    eventually(
        "the confirmation tick publishes the late files",
        TICK_BUDGET,
        || (w.served() == next.fingerprint).then_some(()),
    )
    .await;
    assert_eq!(w.serving_short(), next.fingerprint.short());
    assert!(
        w.s.alive() && w.started_once(),
        "no restart and no second reissue"
    );
    assert!(w
        .s
        .log()
        .contains("cohort local leaf reconciliation: Published {"));
}

/// AC2(c) — files naming a THIRD leaf are refused: the old leaf keeps serving across a full
/// confirmation interval, and only the declared material ever publishes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t_23_7_a_third_leaf_is_refused_and_only_the_declared_leaf_publishes() {
    let mut w = SelfWorld::new("self-third").await;
    let declared = mint_identity(&w.dir, "host-s-declared");
    let third = mint_identity(&w.dir, "host-s-third");

    w.push(2, &declared.fingerprint).await;
    eventually("the declaration moved", TICK_BUDGET, || {
        (w.declared_short() == declared.fingerprint.short()).then_some(())
    })
    .await;
    install_material(&third, &w.own);
    never("the listener serves the third leaf", ONE_TICK, || {
        let seen = w.served();
        (seen != w.old).then_some(seen)
    })
    .await;
    assert_eq!(w.s.self_identity()["verdict"], "diverged");
    assert!(
        w.s.log()
            .contains("cohort local leaf reconciliation: ThirdLeaf {"),
        "typed reconcile outcome on stderr"
    );

    install_material(&declared, &w.own);
    eventually("the declared leaf publishes", TICK_BUDGET, || {
        (w.served() == declared.fingerprint).then_some(())
    })
    .await;
    assert!(w.s.alive() && w.started_once());
}

/// AC2(e) — moved generation: material prepared for an EARLIER declaration never publishes after
/// the declaration moved on, and a return to that fingerprint through an intervening declaration
/// publishes only against the fresh declaration.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t_23_7_a_moved_declaration_invalidates_earlier_prepared_material() {
    let mut w = SelfWorld::new("self-moved").await;
    let b = mint_identity(&w.dir, "host-s-b");
    let c = mint_identity(&w.dir, "host-s-c");

    w.push(2, &b.fingerprint).await;
    eventually("declared B", TICK_BUDGET, || {
        (w.declared_short() == b.fingerprint.short()).then_some(())
    })
    .await;
    w.push(3, &c.fingerprint).await;
    eventually("declared C", TICK_BUDGET, || {
        (w.declared_short() == c.fingerprint.short()).then_some(())
    })
    .await;

    // B's files arrive only now, after B stopped being declared.
    install_material(&b, &w.own);
    never(
        "the listener serves B for a superseded declaration",
        ONE_TICK,
        || {
            let seen = w.served();
            (seen != w.old).then_some(seen)
        },
    )
    .await;

    // Intervening declaration back to the serving leaf, then B again: now B is the fresh target.
    w.push(4, &w.old.clone()).await;
    eventually("declared the serving leaf again", TICK_BUDGET, || {
        (w.declared_short() == w.old.short()).then_some(())
    })
    .await;
    assert_eq!(w.served(), w.old);
    w.push(5, &b.fingerprint).await;
    eventually(
        "B publishes against the fresh declaration",
        TICK_BUDGET,
        || (w.served() == b.fingerprint).then_some(()),
    )
    .await;
    assert!(w.s.alive() && w.started_once());
}

// ───────────── the SENDING daemon's own ordinary outbound dial to a rotated peer ─────────────

/// Intents the sender-witness hosts consent to: the readonly frames of the other witnesses and
/// the digest read whose correlated REPLY a daemon dials out by itself.
const SENDER_INTENTS: [&str; 2] = ["readonly", "cohort:digest-read"];

/// The signed lease of the sender witness. The 3600 s code-owned maximum keeps the confirmation
/// sweep (`(3600 + 1) / 2` s) and the stale-lease wall out of the observation, so the only
/// repeating outbound work in the window is the digest reply service loop.
const SENDER_LEASE_SECS: u64 = 3600;

fn start_with_intents(
    host: &Host,
    own: &Identity,
    manifest: &str,
    peers: Vec<PeerCfg<'_>>,
    nonce: u64,
    intents: &[&str],
) -> Daemon {
    let config = write_host_with_intents(
        &HostCfg {
            name: host.name,
            dir: &host.dir,
            own,
            manifest,
            peers,
        },
        intents,
    );
    let daemon = boot_ok(host.name, &host.dir, &config, nonce);
    host.relay.point_at(daemon.a2a_port);
    daemon
}

/// AC4/AC5 dial side, from the SENDING daemon's own egress. S is a real `maos` daemon that still
/// pins R's retired leaf; R is a real daemon that has rotated and serves its new leaf. The only
/// thing the test does is ask S, as the production digest requester, for a digest read with the
/// credentials S still trusts. S's own service loop then dials the correlated reply back to R's
/// configured route through `route_outbound` — an ORDINARY dial, not a courier slot — and R's
/// listener presents the rotated leaf.
///
/// Observed, as COUNTS (no wall-clock bound): the reply is attempted exactly once and abandoned
/// (one rate-limited log line, no requeue); that one attempt opens exactly one connection at R's
/// relay and journals exactly one typed `ConsentRupture` row through the daemon's real rupture
/// sink (class `peer_identity_unverified`: the fixture has no CA roots, so D-R20 forbids the
/// post-grace class); S's pin for R is untouched; and R never admits a frame from S.
///
/// Proof boundary: the digest REQUEST is sent by [`AppDriver`] (a second client with R's retired
/// credentials), because no daemon-origin verb sends an ordinary frame without a live Postgres
/// collective store (`MAOS_CROSS_TEAM_SHARE_PEER`). The reply dial IS the sending daemon's own.
/// The per-destination dial budget at its call site is witnessed separately by
/// `ordinary_dial_budget_23_7`, because one requester cannot send more than 100 requests per 30 s.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t_23_7_a_sending_daemons_ordinary_dial_to_a_rotated_peer_is_refused_journaled_and_budgeted(
) {
    let root = scratch("sender");
    let (s, r) = (host(root.path(), "host-s"), host(root.path(), "host-r"));
    let r_new = mint_identity(&r.dir, "host-r-next");
    let (ns, nr) = (6001, 6002);
    let (fs, fr_old, fr_new) = (&s.id.fingerprint, &r.id.fingerprint, &r_new.fingerprint);
    let signed = |version, r_fp: &PeerCertFingerprint| {
        manifest_with_intents(
            version,
            SENDER_LEASE_SECS,
            &[("host-s", fs), ("host-r", r_fp)],
            &SENDER_INTENTS,
        )
    };
    let (v1, v2) = (signed(1, fr_old), signed(2, fr_new));

    // R has rotated: its installed, served leaf is the declared new one.
    let mut daemon_r = start_with_intents(
        &r,
        &r_new,
        &v2,
        vec![peer(&s, fs, fs, ns)],
        nr,
        &SENDER_INTENTS,
    );
    assert_eq!(
        served_leaf(daemon_r.a2a_port, &s.id).as_ref(),
        Ok(fr_new),
        "R serves its rotated leaf"
    );
    // S never learned of the rotation: v1, and a pin on R's retired leaf with R's live nonce.
    let mut daemon_s = start_with_intents(
        &s,
        &s.id,
        &v1,
        vec![peer(&r, fr_old, fr_old, nr)],
        ns,
        &SENDER_INTENTS,
    );

    // S's own boot Pull to R has finished (refused at R's rotated leaf), so everything counted
    // from here on belongs to the digest reply. The confirmation sweep is 1800 s away.
    eventually("S's boot Pull to R is refused", TICK_BUDGET, || {
        daemon_s.self_identity()["last_pull_errors"]["host-r"]
            .as_str()
            .filter(|error| !error.is_empty())
            .map(|_| ())
    })
    .await;
    let dial_rows = |daemon: &Daemon| -> Vec<(String, String, String)> {
        daemon
            .rupture_rows()
            .into_iter()
            .filter(|(intent, direction, _)| {
                intent == maos_cohort::PEER_IDENTITY_REFUSAL_INTENT && direction == "dial@host-r"
            })
            .collect()
    };
    let rows_before = dial_rows(&daemon_s).len();
    let accepted_before = r.relay.accepted();

    // The request: R's retired credentials match S's pin and nonce, so S admits it (a decoded ACK).
    let requester = AppDriver::speaking_for(&daemon_r, &r.id, &v1);
    let to_s = Wire::of(&daemon_s, fs, ns);
    let deadline = Instant::now() + TICK_BUDGET;
    let request_id = loop {
        match requester.request_digest(&to_s).await {
            Ok(id) => break id,
            Err(error) if Instant::now() >= deadline => {
                panic!("S never admitted the digest request within {TICK_BUDGET:?}: {error}")
            }
            Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
        }
    };
    assert!(!request_id.is_empty());

    // S owes one reply, dials it out by itself, is refused by R's rotated leaf and abandons it.
    eventually(
        "S abandons its reply after one attempt",
        TICK_BUDGET,
        || {
            daemon_s
                .log()
                .contains("cohort digest reply to host-r abandoned after one attempt")
                .then_some(())
        },
    )
    .await;
    assert!(
        !daemon_s
            .log()
            .contains("cohort digest reply service failed"),
        "the reply is not a service failure and is not retried"
    );

    // Counts, not times: one attempt is one connection and one typed row.
    assert_eq!(
        r.relay.accepted() - accepted_before,
        1,
        "exactly one ordinary dial reached R's route"
    );
    let rows = dial_rows(&daemon_s);
    assert_eq!(
        rows.len() - rows_before,
        1,
        "exactly one typed row: {rows:?}"
    );
    assert!(
        rows.iter().all(|(_, _, payload)| {
            payload.contains("peer_identity_unverified")
                && !payload.contains("cert_post_grace_reject")
        }),
        "no CA roots are configured, so the class is the unverified one"
    );

    // Nothing was admitted, nothing was repaired by the refusal, nobody died.
    assert!(daemon_s.alive() && daemon_r.alive());
    let pin = daemon_s.pin_row("host-r");
    assert_eq!(pin["fingerprint"], fr_old.wire(), "S's pin is untouched");
    assert!(pin["invalidated"].is_null());
    assert!(
        daemon_r.peer_version("host-s").is_none() && daemon_r.pending_for("host-s").is_none(),
        "R admitted no frame from S and holds no re-pin request for it"
    );
}
