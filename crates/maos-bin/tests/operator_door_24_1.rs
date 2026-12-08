//! Story 24.1 (S3b) — the door's operator admission, through the PRODUCTION loopback listener.
//!
//! Real pieces: `OperatorHttpServer` over a TCP socket, the real `OperatorDoor` over a real
//! scheduler and stores, the real `OperatorAdmission` with a REAL Cedar policy file written to a
//! temp dir. Scripted pieces (the only ones): the assertion verifier (a table from assertion text
//! to a verified principal, so no hosted identity provider is needed), the door probe (barriers
//! and write-fault injection at the four admission/receipt boundaries), and a counting wrapper
//! around the door port (so "zero submissions" is a counter, not an inference).
//!
//! Rows are inspected in the SQLite stores by correlation, never by response text alone.

#[cfg(all(feature = "network", unix))]
#[path = "support/operator_trust_fixture_24_1.rs"]
mod operator_trust_fixture_24_1;
#[path = "support/shell_world_16_2.rs"]
mod shell_world;

use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::Ordering;

use maos_control::{
    CommandAdmission, OperatorCommand, OperatorCommandPort, OperatorOutcome, SubmitOutcome,
};
use maos_domain::ports::{ActorProjection, OperatorDecisionRecord};

#[path = "support/operator_plane_support_24.rs"]
mod operator_plane_support_24;
use operator_plane_support_24::*;
#[path = "support/ask_task_host_24_1.rs"]
mod ask_task_host_24_1;
use ask_task_host_24_1::*;

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC1 — authentication on EVERY request, real framing
// ═════════════════════════════════════════════════════════════════════════════════════════════

#[test]
fn framing_duplicate_conflicting_malformed_and_body_credentials_are_refused_before_dispatch() {
    let rig = sso_rig(permit(&alice(), "spirit.pause", "spirit:hello-spirit"));
    let bearer = bearer_header();
    let wrong = "Bearer not-the-bearer";
    let path = format!("/v1/spirits/{SPIRIT}/pause");
    let ok_len = ("Content-Length", "0");

    // Missing / wrong bearer, and a bearer-looking BODY line (no authentication by body).
    for headers in [
        vec![ok_len],
        vec![("Authorization", wrong), ok_len],
        vec![("Authorization", "Bearer "), ok_len],
    ] {
        let mut with_assertion = headers.clone();
        with_assertion.push(("X-Maos-Operator-Assertion", "alice-assertion"));
        let reply = send_raw(rig.addr(), &request("POST", &path, &with_assertion, ""));
        assert_eq!(reply.status, 401, "{headers:?}");
    }
    let body_line =
        format!("Authorization: Bearer {TOKEN}\r\nX-Maos-Operator-Assertion: alice-assertion\r\n");
    let length = body_line.len().to_string();
    let reply = send_raw(
        rig.addr(),
        &request(
            "POST",
            &path,
            &[("Content-Length", length.as_str())],
            &body_line,
        ),
    );
    assert_eq!(
        reply.status, 401,
        "a bearer in the BODY authenticates nothing"
    );

    // Duplicate credential headers: identical, and conflicting with mixed case.
    for headers in [
        vec![
            ("Authorization", bearer.as_str()),
            ("Authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", "alice-assertion"),
        ],
        vec![
            ("Authorization", bearer.as_str()),
            ("authorization", wrong),
            ("X-Maos-Operator-Assertion", "alice-assertion"),
        ],
        vec![
            ("AUTHORIZATION", wrong),
            ("authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", "alice-assertion"),
        ],
        vec![
            ("Authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", "alice-assertion"),
            ("x-maos-operator-assertion", "alice-assertion"),
        ],
        vec![
            ("Authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", "alice-assertion"),
            ("X-MAOS-OPERATOR-ASSERTION", "bob-assertion"),
        ],
    ] {
        let mut all = headers.clone();
        all.push(ok_len);
        let reply = send_raw(rig.addr(), &request("POST", &path, &all, ""));
        assert_eq!(reply.status, 401, "{headers:?}");
        assert!(!reply.body.contains("alice"), "no identity in a refusal");
    }

    // Malformed, CR/LF-bearing and oversize assertion headers.
    let oversize = "a".repeat(20 * 1024);
    for value in [
        "has space".to_owned(),
        "bad/slash".to_owned(),
        "alice-assertion\nX-Injected: y".to_owned(),
        "alice-assertion\rX-Injected: y".to_owned(),
        String::new(),
        oversize,
    ] {
        let raw = format!(
            "POST {path} HTTP/1.1\r\nAuthorization: {bearer}\r\nContent-Length: 0\r\n\
             X-Maos-Operator-Assertion: {value}\r\nConnection: close\r\n\r\n"
        );
        let reply = send_raw(rig.addr(), raw.as_bytes());
        assert!(
            matches!(reply.status, 400 | 401 | 413),
            "{:?}: {}",
            value.len(),
            reply.status
        );
        assert_ne!(reply.status, 200);
    }

    // Contradictory length / framing on an otherwise valid, permitted request.
    for headers in [
        vec![("Content-Length", "0"), ("Content-Length", "5")],
        vec![("Content-Length", "0"), ("content-length", "0")],
        vec![("Transfer-Encoding", "chunked"), ("Content-Length", "0")],
    ] {
        let mut all = vec![
            ("Authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", "alice-assertion"),
        ];
        all.extend(headers.iter().copied());
        let reply = send_raw(rig.addr(), &request("POST", &path, &all, ""));
        assert_eq!(reply.status, 400, "{headers:?}: {}", reply.body);
    }
    let reply = send_raw(
        rig.addr(),
        &request(
            "POST",
            &path,
            &[
                ("Authorization", bearer.as_str()),
                ("X-Maos-Operator-Assertion", "alice-assertion"),
                ("Content-Length", "40"),
            ],
            "{}",
        ),
    );
    assert_ne!(reply.status, 200, "a body shorter than its Content-Length");

    assert_nothing_happened(&rig, "every framing refusal");

    // The same request, well framed, is admitted: the refusals above were about framing.
    let reply = pause(&rig, Some("alice-assertion"));
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(rig.lifecycle(), "Paused");
    assert_eq!(rig.submits(), 1);
}

#[test]
fn sso_on_every_request_needs_one_valid_assertion_and_never_falls_back_to_the_bearer() {
    let rig = sso_rig(permit(&alice(), "spirit.pause", "spirit:hello-spirit"));
    let reads = ["/v1/daemon", "/v1/agents", "/v1/orchestrator/hello-spirit"];
    for path in reads {
        // Absent assertion: refused, never the bearer's own authority.
        assert_eq!(call(&rig, "GET", path, None, "").status, 401, "{path}");
        // Unknown / garbage assertion.
        assert_eq!(
            call(&rig, "GET", path, Some("unknown-assertion"), "").status,
            401,
            "{path}"
        );
    }
    assert_eq!(
        pause(&rig, None).status,
        401,
        "a mutation without an assertion"
    );
    assert_eq!(pause(&rig, Some("unknown-assertion")).status, 401);
    assert_nothing_happened(&rig, "unauthenticated");

    // A verifier that cannot be consulted is not an invalid credential: 503, identity-free.
    rig.verifier.down.store(true, Ordering::SeqCst);
    let reply = call(&rig, "GET", "/v1/daemon", Some("alice-assertion"), "");
    assert_eq!(reply.status, 503);
    assert_eq!(reply.error(), "operator_unavailable");
    assert!(!reply.body.contains("alice"));
    let reply = pause(&rig, Some("alice-assertion"));
    assert_eq!(reply.status, 503);
    rig.verifier.down.store(false, Ordering::SeqCst);
    assert_nothing_happened(&rig, "an unavailable verifier");

    // A verified read carries the operator label; the actor is the verified issuer+subject.
    let reply = call(&rig, "GET", "/v1/daemon", Some("alice-assertion"), "");
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(
        reply.header("X-Maos-Operator"),
        Some(alice().display().as_str())
    );
}

#[test]
fn sso_explicitly_off_yields_the_single_bearer_and_refuses_an_unexpected_assertion() {
    let rig = rig(Setup {
        sso_on: false,
        policy: Some(permit(
            &bearer_principal(),
            "spirit.pause",
            "spirit:hello-spirit",
        )),
        admission: true,
    });
    // Two requests, the same valid bearer: one shared, honestly-labelled operator.
    let first = call(&rig, "GET", "/v1/daemon", None, "");
    let second = pause(&rig, None);
    assert_eq!(first.status, 200);
    assert_eq!(second.status, 200, "{}", second.body);
    for reply in [&first, &second] {
        assert_eq!(reply.header("X-Maos-Operator"), Some("single-bearer"));
    }
    // An assertion present while SSO is explicitly off is refused, not ignored.
    let reply = call(&rig, "GET", "/v1/daemon", Some("alice-assertion"), "");
    assert_eq!(reply.status, 401);
    let reply = resume(&rig, Some("alice-assertion"));
    assert_eq!(reply.status, 401);
    assert_eq!(rig.lifecycle(), "Paused", "the refused resume did nothing");

    // The receipts agree and name the shared actor, never an invented person.
    let decisions = rig.decisions();
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].actor, ActorProjection::SingleBearer);
    let (_, receipt) = rig
        .completion_of(&decisions[0].join_key)
        .expect("the pause receipt");
    assert_eq!(receipt["actor"], bearer_principal().key());
}

#[test]
fn no_admission_installed_or_no_policy_provisioned_fails_closed() {
    // No admission at all: even a read is 503, nothing else.
    let bare = rig(Setup {
        sso_on: false,
        policy: None,
        admission: false,
    });
    for reply in [
        call(&bare, "GET", "/v1/daemon", None, ""),
        pause(&bare, None),
    ] {
        assert_eq!(reply.status, 503);
        assert_eq!(reply.error(), "operator_unavailable");
    }
    assert_nothing_happened(&bare, "no admission installed");

    // SSO off, policy NOT provisioned: authenticated reads work, every command is 503.
    let unprovisioned = rig(Setup {
        sso_on: false,
        policy: None,
        admission: true,
    });
    assert_eq!(
        call(&unprovisioned, "GET", "/v1/daemon", None, "").status,
        200
    );
    let reply = pause(&unprovisioned, None);
    assert_eq!(reply.status, 503);
    assert_eq!(reply.error(), "operator_unavailable");
    assert_nothing_happened(&unprovisioned, "no policy provisioned");
}

#[test]
fn a_malformed_target_is_refused_before_any_state_probe() {
    let rig = sso_rig(permit(&alice(), "spirit.load", "manifest:/x"));
    let reply = call(
        &rig,
        "POST",
        "/v1/spirits",
        Some("alice-assertion"),
        r#"{"manifest":"relative/not-absolute.toml"}"#,
    );
    assert_eq!(reply.status, 400);
    assert_eq!(reply.error(), "operator_target_malformed");
    assert_nothing_happened(&rig, "a non-canonical manifest path");
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// Secrets never surface
// ═════════════════════════════════════════════════════════════════════════════════════════════

#[test]
fn canary_credentials_never_surface_raw_or_decoded() {
    const PAYLOAD_B64: &str =
        "eyJzdWIiOiJjYW5hcnktc3ViamVjdC05ZjNhIiwiaXNzIjoiaHR0cHM6Ly9ldmlsLmV4YW1wbGUifQ";
    const HEADER_B64: &str = "eyJhbGciOiJub25lIiwia2lkIjoiY2FuYXJ5LWtpZC03NyJ9";
    const DECODED: [&str; 2] = ["canary-subject-9f3a", "canary-kid-77"];
    let canary_jwt = format!("{HEADER_B64}.{PAYLOAD_B64}.c2lnbmF0dXJl");

    let rig = sso_rig(permit(&alice(), "spirit.pause", "spirit:hello-spirit"));
    let mut responses = Vec::new();
    let bearer = bearer_header();
    let path = format!("/v1/spirits/{SPIRIT}/pause");
    // The canary assertion as a header, as a duplicate, and inside rejected / escaped bodies.
    let escaped =
        format!(r#"{{"actor":"{canary_jwt}","assertion":"\u0063anary\n{canary_jwt}","text":"x"}}"#);
    let length = escaped.len().to_string();
    let mut attempts: Vec<Vec<u8>> = vec![
        request(
            "POST",
            &path,
            &[
                ("Authorization", bearer.as_str()),
                ("X-Maos-Operator-Assertion", canary_jwt.as_str()),
                ("Content-Length", "0"),
            ],
            "",
        ),
        request(
            "POST",
            &path,
            &[
                ("Authorization", bearer.as_str()),
                ("X-Maos-Operator-Assertion", canary_jwt.as_str()),
                ("x-maos-operator-assertion", canary_jwt.as_str()),
                ("Content-Length", "0"),
            ],
            "",
        ),
        request(
            "POST",
            "/v1/spirits/hello-spirit/ask",
            &[
                ("Authorization", bearer.as_str()),
                ("X-Maos-Operator-Assertion", "alice-assertion"),
                ("Content-Length", length.as_str()),
            ],
            &escaped,
        ),
        request(
            "POST",
            &path,
            &[
                ("Authorization", &format!("Bearer {TOKEN}x")),
                ("X-Maos-Operator-Assertion", canary_jwt.as_str()),
                ("Content-Length", "0"),
            ],
            "",
        ),
    ];
    // A mutation attempted as Mallory with the canary as the body-carried actor.
    attempts.push(request(
        "POST",
        &path,
        &[
            ("Authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", "mallory-assertion"),
            ("Content-Length", length.as_str()),
        ],
        &escaped,
    ));
    for raw in &attempts {
        responses.push(send_raw(rig.addr(), raw));
    }
    assert_eq!(rig.lifecycle(), "Running");

    let mut haystacks: Vec<String> = responses
        .iter()
        .map(|reply| format!("{:?} {}", reply.headers, reply.body))
        .collect();
    haystacks.push(rig.everything());
    for haystack in &haystacks {
        for secret in [
            TOKEN,
            canary_jwt.as_str(),
            PAYLOAD_B64,
            HEADER_B64,
            DECODED[0],
            DECODED[1],
        ] {
            assert!(
                !haystack.contains(secret),
                "{secret:?} surfaced in {haystack:?}"
            );
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC1/AC2 — identity, interleaving, join keys
// ═════════════════════════════════════════════════════════════════════════════════════════════

#[test]
fn alice_and_bob_keep_distinct_actor_and_join_key_even_on_the_same_target() {
    let policy = [
        permit(&alice(), "spirit.pause", "spirit:hello-spirit"),
        permit(&alice(), "spirit.resume", "spirit:hello-spirit"),
        permit(&bob(), "spirit.pause", "spirit:hello-spirit"),
        permit(&bob(), "spirit.resume", "spirit:hello-spirit"),
    ]
    .concat();
    let rig = sso_rig(policy);
    // Strict interleaving on ONE target; every request is a real, permitted effect.
    let steps: [(&str, bool); 6] = [
        ("alice-assertion", true),
        ("bob-assertion", false),
        ("alice-assertion", false),
        ("bob-assertion", true),
        ("bob-assertion", false),
        ("alice-assertion", true),
    ];
    let mut expected = Vec::new();
    for (who, is_pause) in steps {
        let before = rig.decisions().len();
        let reply = if is_pause {
            pause(&rig, Some(who))
        } else {
            resume(&rig, Some(who))
        };
        // Pause→Paused and Resume→Running are legal, an illegal repeat is a typed 409; either
        // way the handler ran and a receipt exists.
        assert!(
            matches!(reply.status, 200 | 409),
            "{}: {}",
            reply.status,
            reply.body
        );
        let decisions = rig.decisions();
        assert_eq!(decisions.len(), before + 1, "one admission row per request");
        let record = decisions.last().unwrap().clone();
        expected.push((who, record));
    }
    let keys: std::collections::HashSet<_> = expected
        .iter()
        .map(|(_, record)| record.join_key.clone())
        .collect();
    assert_eq!(
        keys.len(),
        expected.len(),
        "one distinct join key per request"
    );
    for (who, record) in &expected {
        let actor = if *who == "alice-assertion" {
            alice()
        } else {
            bob()
        };
        assert_eq!(record.actor, actor.projection());
        assert!(record.allowed);
        let (_, receipt) = rig
            .completion_of(&record.join_key)
            .expect("a completion receipt joins on the decision's key");
        assert_eq!(
            receipt["actor"],
            actor.key(),
            "the receipt names the SAME actor the decision row does"
        );
        assert_eq!(receipt["action"], record.action);
        assert_eq!(receipt["target"], record.target);
    }

    // Truly concurrent: both racing for the one Spirit; two rows, two keys, two actors.
    let before = rig.decisions().len();
    let addr = rig.addr();
    let racers: Vec<_> = ["alice-assertion", "bob-assertion"]
        .into_iter()
        .map(|who| {
            std::thread::spawn(move || {
                let bearer = bearer_header();
                send_raw(
                    addr,
                    &request(
                        "POST",
                        &format!("/v1/spirits/{SPIRIT}/pause"),
                        &[
                            ("Authorization", bearer.as_str()),
                            ("X-Maos-Operator-Assertion", who),
                            ("Content-Length", "0"),
                        ],
                        "",
                    ),
                )
            })
        })
        .collect();
    for racer in racers {
        assert!(matches!(racer.join().unwrap().status, 200 | 409));
    }
    let fresh: Vec<_> = rig.decisions().split_off(before);
    assert_eq!(fresh.len(), 2);
    assert_ne!(fresh[0].join_key, fresh[1].join_key);
    assert_ne!(fresh[0].actor, fresh[1].actor);
    for record in &fresh {
        let (_, receipt) = rig.completion_of(&record.join_key).expect("receipt");
        assert_eq!(receipt["actor"], record.actor.key());
    }
}

#[test]
fn two_issuers_sharing_a_subject_and_a_body_actor_never_borrow_each_others_authority() {
    let rig = sso_rig(permit(&alice(), "spirit.pause", "spirit:hello-spirit"));
    // Mallory (issuer B, sub "alice") claims Alice's name in the body; nothing grants it.
    let reply = call(
        &rig,
        "POST",
        &format!("/v1/spirits/{SPIRIT}/pause"),
        Some("mallory-assertion"),
        r#"{"actor":"https://idp-a.example alice","director":"alice"}"#,
    );
    assert_eq!(reply.status, 403);
    assert_eq!(reply.error(), "operator_forbidden");
    let decisions = rig.decisions();
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].actor, mallory().projection());
    assert!(!decisions[0].allowed);

    // A body-carried decision actor is ignored: the receipt and row carry the verified one.
    let reply = call(
        &rig,
        "POST",
        "/v1/skills/decide",
        Some("alice-assertion"),
        r#"{"entry":"abc123","approve":true,"actor":"mallory"}"#,
    );
    // No such policy permit: refused as Alice, still never as "mallory".
    assert_eq!(reply.status, 403, "{}", reply.body);
    let dump = rig.everything();
    assert!(!dump.contains("mallory\""), "{dump}");
    let last = rig.decisions().pop().unwrap();
    assert_eq!(last.actor, alice().projection());
}

#[test]
fn an_ask_body_assertion_must_be_the_one_the_request_authenticated_with() {
    let rig = sso_rig(permit(&alice(), "task.ask", "spirit:hello-spirit"));
    let body = r#"{"text":"do it","assertion":"bob-assertion"}"#;
    let reply = call(
        &rig,
        "POST",
        &format!("/v1/spirits/{SPIRIT}/ask"),
        Some("alice-assertion"),
        body,
    );
    assert_eq!(reply.status, 400);
    assert_eq!(reply.error(), "operator_assertion_mismatch");
    assert_nothing_happened(&rig, "an ambiguous ask identity");
    // SSO-off style ambiguity: a body assertion with no header is the same refusal.
    let reply = call(
        &rig,
        "POST",
        &format!("/v1/spirits/{SPIRIT}/ask"),
        Some("alice-assertion"),
        r#"{"text":"do it","assertion":"alice-assertion"}"#,
    );
    // Agreeing assertion: admitted (and then refused by the handler for lack of a task pump).
    assert_ne!(reply.status, 400, "{}", reply.body);
    let decisions = rig.decisions();
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].actor, alice().projection());
    assert_eq!(decisions[0].action, "task.ask");
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC2 — deny: exact permit, zero effect, durable denial
// ═════════════════════════════════════════════════════════════════════════════════════════════

#[test]
fn only_the_permitted_triple_reaches_submit_and_a_denial_leaves_one_row_and_no_effect() {
    let rig = sso_rig(permit(&alice(), "spirit.pause", "spirit:hello-spirit"));

    // Hold actor and target; change the verb: Alice may pause, not resume or unload.
    let reply = pause(&rig, Some("alice-assertion"));
    assert_eq!(reply.status, 200, "{}", reply.body);
    let submits = rig.submits();
    assert_eq!(submits, 1);
    for denied in [
        resume(&rig, Some("alice-assertion")),
        call(
            &rig,
            "POST",
            &format!("/v1/spirits/{SPIRIT}/unload"),
            Some("alice-assertion"),
            "",
        ),
    ] {
        assert_eq!(denied.status, 403);
        assert_eq!(
            denied.body, r#"{"error":"operator_forbidden"}"#,
            "fixed body"
        );
    }
    // Hold actor and verb; change the target.
    let other_target = call(
        &rig,
        "POST",
        "/v1/spirits/another-spirit/pause",
        Some("alice-assertion"),
        "",
    );
    assert_eq!(other_target.status, 403);
    // Hold verb and target; change the actor (Bob; Mallory = same sub, other issuer).
    for who in ["bob-assertion", "mallory-assertion"] {
        let denied = pause(&rig, Some(who));
        assert_eq!(denied.status, 403, "{who}");
        assert_eq!(denied.body, r#"{"error":"operator_forbidden"}"#);
    }
    assert_eq!(rig.submits(), submits, "no denial reached submit");
    assert_eq!(rig.lifecycle(), "Paused", "no denial changed the Spirit");

    // Exactly one attributable denial row per denial, none with an operation.
    let decisions = rig.decisions();
    let denials: Vec<_> = decisions.iter().filter(|record| !record.allowed).collect();
    assert_eq!(denials.len(), 5);
    assert_eq!(
        decisions.iter().filter(|record| record.allowed).count(),
        1,
        "only the permitted pause was admitted"
    );
    for denial in denials {
        assert!(
            rig.completion_of(&denial.join_key).is_none(),
            "a denial has a journal id and no operation"
        );
    }
    let completions = rig.completions();
    assert_eq!(completions.len(), 1, "one started command, one receipt");
}

#[test]
fn unauthorized_pick_is_the_same_403_whether_the_butler_is_missing_unbound_or_busy() {
    let policy = [
        permit(&alice(), "butler.option_pick", "spirit:hello-spirit"),
        permit(&alice(), "butler.option_pick", "spirit:ghost"),
    ]
    .concat();
    let rig = sso_rig(policy);
    let body = r#"{"pick":1,"work_mode":"focus"}"#;
    let pick = |spirit: &str, who: &str| {
        call(
            &rig,
            "POST",
            &format!("/v1/spirits/{spirit}/pick"),
            Some(who),
            body,
        )
    };

    // Unauthorized (Bob holds no pick permit): one reply, whatever the Butler/lane state.
    let missing = pick("ghost", "bob-assertion");
    let not_a_butler = pick(SPIRIT, "bob-assertion");
    rig.ops.live_butler.store(true, Ordering::SeqCst);
    let unbound = pick(SPIRIT, "bob-assertion");
    *rig.ops.principal.lock().unwrap() = Some("butler-principal".into());
    let busy = pick(SPIRIT, "bob-assertion");
    for reply in [&missing, &not_a_butler, &unbound, &busy] {
        assert_eq!(reply.status, 403);
        assert_eq!(reply.body, r#"{"error":"operator_forbidden"}"#);
    }
    assert_eq!(
        rig.ops.picks.load(Ordering::SeqCst),
        0,
        "the Butler was never reached"
    );
    assert_eq!(rig.submits(), 0);
    assert_eq!(
        rig.approvals()
            .iter()
            .filter(|row| row.capability == "butler.pick")
            .count(),
        0,
        "no pick intent row was written for a denied pick"
    );

    // Authorized: every existing code survives, in its own order.
    rig.ops.live_butler.store(false, Ordering::SeqCst);
    *rig.ops.principal.lock().unwrap() = None;
    let reply = pick("ghost", "alice-assertion");
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (404, "spirit_not_loaded")
    );
    let reply = pick(SPIRIT, "alice-assertion");
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (404, "butler_not_found")
    );
    rig.ops.live_butler.store(true, Ordering::SeqCst);
    let reply = pick(SPIRIT, "alice-assertion");
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (409, "principal_unbound")
    );
    assert_eq!(
        rig.ops.picks.load(Ordering::SeqCst),
        0,
        "unbound: before any Butler write"
    );
    *rig.ops.principal.lock().unwrap() = Some("butler-principal".into());
    let reply = pick(SPIRIT, "alice-assertion");
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (409, "pick_lane_busy")
    );
    assert_eq!(rig.ops.picks.load(Ordering::SeqCst), 1);

    // The pick intent row is attributed to the verified actor, never `director`.
    let intents: Vec<_> = rig
        .approvals()
        .into_iter()
        .filter(|row| row.capability == "butler.pick")
        .collect();
    assert_eq!(intents.len(), 1);
    assert_eq!(intents[0].actor, alice().key());
}

#[test]
fn a_principal_bearing_target_is_authorized_by_name_but_never_persisted_by_name() {
    const ERASED: &str = "director-ada";
    let rig = sso_rig(permit(
        &alice(),
        "memory.forget",
        &format!("memory:{ERASED}"),
    ));
    // Policy sees the full target: Bob (no permit) is denied, Alice is admitted.
    let body = format!(r#"{{"principal":"{ERASED}"}}"#);
    let denied = call(
        &rig,
        "POST",
        "/v1/memory/forget",
        Some("bob-assertion"),
        &body,
    );
    assert_eq!(denied.status, 403);
    let admitted = call(
        &rig,
        "POST",
        "/v1/memory/forget",
        Some("alice-assertion"),
        &body,
    );
    assert_ne!(admitted.status, 403, "{}", admitted.body);
    // ...but an erasure must leave the principal in no row: the decision rows and the receipt
    // carry a redacted target and join on the operation id instead.
    let decisions = rig.decisions();
    assert_eq!(decisions.len(), 2);
    for record in &decisions {
        assert_eq!(record.target, "memory:redacted");
    }
    let allowed = decisions
        .iter()
        .find(|record| record.allowed)
        .expect("admitted row");
    let (_, receipt) = rig.completion_of(&allowed.join_key).expect("receipt");
    assert_eq!(receipt["target"], "memory:redacted");
    let operator_rows: Vec<String> = rig
        .approvals()
        .into_iter()
        .filter(|row| OperatorDecisionRecord::from_approval_decision(row).is_some())
        .map(|row| format!("{row:?}"))
        .collect();
    assert!(
        operator_rows.iter().all(|row| !row.contains(ERASED)),
        "{operator_rows:?}"
    );
    assert!(!receipt.to_string().contains(ERASED));
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC2 — durable ordering and audit faults
// ═════════════════════════════════════════════════════════════════════════════════════════════

#[test]
fn a_failing_decision_append_blocks_submit_for_a_permitted_and_a_denied_request() {
    let rig = sso_rig(permit(&alice(), "spirit.pause", "spirit:hello-spirit"));
    for (who, actor) in [
        ("alice-assertion", alice()),
        ("mallory-assertion", mallory()),
    ] {
        rig.probe.seen.lock().unwrap().clear();
        rig.probe.decision.arm();
        let addr = rig.addr();
        let client = std::thread::spawn(move || {
            let bearer = bearer_header();
            send_raw(
                addr,
                &request(
                    "POST",
                    &format!("/v1/spirits/{SPIRIT}/pause"),
                    &[
                        ("Authorization", bearer.as_str()),
                        ("X-Maos-Operator-Assertion", who),
                        ("Content-Length", "0"),
                    ],
                    "",
                ),
            )
        });
        // Barrier AT the mandatory append: nothing has been submitted or written yet.
        rig.probe.decision.wait_entered();
        assert_nothing_happened(&rig, "while the decision append is parked");
        let attempted = rig
            .probe
            .seen
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("record");
        assert_eq!(
            attempted.actor,
            actor.projection(),
            "original actor at the append"
        );
        rig.probe.fail_decision.store(true, Ordering::SeqCst);
        rig.probe.decision.release();
        let reply = client.join().unwrap();
        // Typed audit failure — never a success and never a journaled 403.
        assert_eq!(reply.status, 500, "{}", reply.body);
        assert_eq!(reply.error(), "operator_audit_failed");
        assert_eq!(
            reply.json()["operation_id"],
            attempted.join_key,
            "the attempted operation id"
        );
        assert_nothing_happened(&rig, "a failed decision append");
        rig.probe.fail_decision.store(false, Ordering::SeqCst);
        // Re-arming needs a fresh gate for the next loop turn.
        *rig.probe.decision.state.lock().unwrap() = (false, false, false);
    }
}

#[test]
fn a_failing_completion_append_after_the_effect_is_a_typed_incomplete_receipt() {
    let rig = sso_rig(
        [
            permit(&alice(), "spirit.pause", "spirit:hello-spirit"),
            permit(&alice(), "spirit.resume", "spirit:hello-spirit"),
        ]
        .concat(),
    );
    rig.probe.completion.arm();
    rig.probe.fail_completion.store(true, Ordering::SeqCst);
    let addr = rig.addr();
    let client = std::thread::spawn(move || {
        let bearer = bearer_header();
        send_raw(
            addr,
            &request(
                "POST",
                &format!("/v1/spirits/{SPIRIT}/pause"),
                &[
                    ("Authorization", bearer.as_str()),
                    ("X-Maos-Operator-Assertion", "alice-assertion"),
                    ("Content-Length", "0"),
                ],
                "",
            ),
        )
    });
    // Barrier before the completion append: the effect already happened.
    rig.probe.completion.wait_entered();
    assert_eq!(rig.lifecycle(), "Paused", "the effect precedes the receipt");
    let admitted = rig.decisions();
    assert_eq!(admitted.len(), 1, "durable admission is already on disk");
    rig.probe.completion.release();
    let reply = client.join().unwrap();
    assert_eq!(reply.status, 500, "{}", reply.body);
    let body = reply.json();
    assert_eq!(body["error"], "operator_audit_failed");
    assert_eq!(
        body["operation_id"], admitted[0].join_key,
        "the same operation id"
    );
    assert_eq!(body["receipt"], "missing");
    assert_eq!(body["effect"], "attempted");
    // Exactly one effect, durable admission stands, no receipt, no retry, no rollback.
    assert_eq!(rig.submits(), 1);
    assert_eq!(rig.lifecycle(), "Paused");
    assert_eq!(rig.decisions().len(), 1);
    assert!(
        rig.completions().is_empty(),
        "the receipt really is missing"
    );

    // An unaffected operation still completes, with its own receipt.
    rig.probe.fail_completion.store(false, Ordering::SeqCst);
    let reply = resume(&rig, Some("alice-assertion"));
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(rig.lifecycle(), "Running");
    assert_eq!(rig.completions().len(), 1);
    assert_eq!(rig.submits(), 2);
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC1/AC2 — disconnect before and after the worker starts (server-side typed outcomes)
// ═════════════════════════════════════════════════════════════════════════════════════════════

fn enqueue_request(who: &str) -> Vec<u8> {
    let bearer = bearer_header();
    let body = r#"{"text":"take note"}"#;
    let length = body.len().to_string();
    request(
        "POST",
        &format!("/v1/orchestrator/{SPIRIT}"),
        &[
            ("Authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", who),
            ("Content-Length", length.as_str()),
        ],
        body,
    )
}

fn enqueue_rig() -> Rig {
    sso_rig(permit(
        &alice(),
        "orchestrator.enqueue",
        "spirit:hello-spirit",
    ))
}

#[test]
fn a_disconnect_before_the_worker_starts_leaves_a_withdrawn_command_and_no_started_completion() {
    let rig = enqueue_rig();
    rig.probe.before_start.arm();
    let mut client = TcpStream::connect(rig.addr()).expect("connect");
    client
        .write_all(&enqueue_request("alice-assertion"))
        .expect("write");
    rig.probe.before_start.wait_entered();
    // The admission is durable and attributed; the command is still QUEUED.
    let decisions = rig.decisions();
    assert_eq!(decisions.len(), 1);
    let operation = decisions[0].join_key.clone();
    assert_eq!(decisions[0].actor, alice().projection());
    // The client goes away. Disconnect alone is not withdrawal: nothing happens yet.
    drop(client);
    assert!(
        rig.door
            .observed_outcomes()
            .iter()
            .all(|(id, _)| id != &operation),
        "a closed socket is not a withdrawal"
    );
    // The route budget elapses with the worker still parked before its start CAS: the SERVER
    // withdraws the queued command. (Typed outcome captured at the production boundary.)
    assert_eq!(rig.outcome_of(&operation), SubmitOutcome::SpiritBusy);
    rig.probe.before_start.release();
    rig.drain();
    assert_eq!(
        rig.pending(),
        0,
        "zero effects: the withdrawn command never ran"
    );
    assert!(
        rig.completion_of(&operation).is_none(),
        "a withdrawn command has no started completion"
    );
    assert_eq!(rig.decisions().len(), 1, "no retry, no second admission");
    assert_eq!(rig.submits(), 1, "no second submission");
}

#[test]
fn a_disconnect_after_the_worker_starts_completes_once_with_the_original_actor() {
    let rig = enqueue_rig();
    rig.probe.after_start.arm();
    let mut client = TcpStream::connect(rig.addr()).expect("connect");
    client
        .write_all(&enqueue_request("alice-assertion"))
        .expect("write");
    rig.probe.after_start.wait_entered();
    let decisions = rig.decisions();
    let operation = decisions[0].join_key.clone();
    drop(client);
    // The command has STARTED (the CAS won); the budget elapses while it is still running.
    assert_eq!(
        rig.outcome_of(&operation),
        SubmitOutcome::HandlerStillRunning {
            operation_id: operation.clone()
        }
    );
    assert_eq!(rig.pending(), 0, "the handler has not run yet");
    rig.probe.after_start.release();
    rig.drain();
    assert_eq!(
        rig.pending(),
        1,
        "exactly one effect, despite the disconnect"
    );
    let (intent, receipt) = rig
        .completion_of(&operation)
        .expect("one eventual completion for that operation");
    assert!(intent.ends_with(":completed"), "{intent}");
    assert_eq!(receipt["actor"], alice().key(), "the ORIGINAL actor");
    assert_eq!(rig.submits(), 1, "no automatic retry");
    assert_eq!(rig.decisions().len(), 1);
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// D-24-1-07 — actor-scoped replay
// ═════════════════════════════════════════════════════════════════════════════════════════════

#[test]
fn a_task_replay_is_answered_to_the_same_actor_only_and_every_retry_reauthorizes() {
    let rig = sso_rig(
        [
            permit(&alice(), "task.ask", "spirit:hello-spirit"),
            permit(&alice(), "task.ask", "spirit:second-spirit"),
            permit(&bob(), "task.ask", "spirit:hello-spirit"),
        ]
        .concat(),
    );
    let (_tasks, turns) = install_log_tasks(&rig);
    let ask = |spirit: &str, key: &str| OperatorCommand::Ask {
        spirit_id: spirit.into(),
        text: "do it".into(),
        idempotency_key: Some(key.into()),
        assertion: None,
    };

    // Alice's first ask really accepts a task through the door; the key row and completion row
    // it leaves in the audit trail are all a later retry is answered from.
    let SubmitOutcome::Completed(OperatorOutcome::Completed(first)) =
        maos_control::submit_and_wait(&*rig.port, &alice(), ask(SPIRIT, "k-1"))
    else {
        panic!("alice's first ask is accepted");
    };
    let task_id = first["task_id"].as_str().expect("a task id").to_owned();
    let first_operation = rig.decisions()[0].join_key.clone();
    wait_for("the first task's turn", || {
        turns.runs.load(Ordering::SeqCst) == 1
    });
    rig.drain();

    // A retry by Alice re-authorizes (a fresh admission row) and then references the ORIGINAL
    // result; nothing is submitted for it.
    let rows = rig.decisions().len();
    let CommandAdmission::Replayed(OperatorOutcome::Completed(replayed)) =
        rig.door.admit(&alice(), &ask(SPIRIT, "k-1"))
    else {
        panic!("the same actor's retry is a replay");
    };
    assert_eq!(replayed["task_id"], task_id.as_str());
    assert_eq!(replayed["replayed"], true);
    assert_eq!(replayed["operation_id"], first_operation.as_str());
    assert!(replayed["state"].is_string(), "{replayed}");
    assert_eq!(rig.decisions().len(), rows + 1, "every retry re-authorizes");

    // Another actor under the same key never sees Alice's receipt: a fresh admission.
    assert!(matches!(
        rig.door.admit(&bob(), &ask(SPIRIT, "k-1")),
        CommandAdmission::Admitted(_)
    ));
    // The same key on another Spirit is another task, not a replay.
    assert!(matches!(
        rig.door.admit(&alice(), &ask("second-spirit", "k-1")),
        CommandAdmission::Admitted(_)
    ));
    // A retry by someone who is not (or no longer) permitted is denied, replay or not.
    assert!(matches!(
        rig.door.admit(&mallory(), &ask(SPIRIT, "k-1")),
        CommandAdmission::Refused(maos_control::AdmissionRefusal::Forbidden { .. })
    ));
    assert_eq!(rig.submits(), 1, "only the first ask was submitted");
    assert_eq!(turns.runs.load(Ordering::SeqCst), 1, "one task, one turn");
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// R2 findings 13 and 14 — framing at the shared head, fixed handler diagnostics
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// `Transfer-Encoding` ALONE is refused in the shared head parser, whatever the method: the door
/// implements no transfer coding, so a GET (or a bodiless POST) cannot carry one to a handler.
///
/// **Plant (one site):** `crates/maos-control/src/lib.rs`, `read_head`, the anchor
/// `        || framing_headers("transfer-encoding").next().is_some();` →
/// `        || (!lengths.is_empty() && framing_headers("transfer-encoding").next().is_some());`.
/// Red: this test.
#[test]
fn transfer_encoding_alone_is_refused_at_the_head_for_every_method() {
    let rig = sso_rig(permit(&alice(), "spirit.pause", "spirit:hello-spirit"));
    let bearer = bearer_header();
    // Control: the same well-framed GET answers.
    let reply = call(&rig, "GET", "/v1/daemon", Some("alice-assertion"), "");
    assert_eq!(reply.status, 200, "{}", reply.body);
    for coding in ["chunked", "identity", "gzip", "chunked, gzip"] {
        for (method, path) in [
            ("GET", "/v1/daemon".to_owned()),
            ("GET", "/v1/agents".to_owned()),
            ("POST", format!("/v1/spirits/{SPIRIT}/pause")),
        ] {
            let reply = send_raw(
                rig.addr(),
                &request(
                    method,
                    &path,
                    &[
                        ("Authorization", bearer.as_str()),
                        ("X-Maos-Operator-Assertion", "alice-assertion"),
                        ("Transfer-Encoding", coding),
                    ],
                    "",
                ),
            );
            assert_eq!(
                reply.status, 400,
                "{method} {path} TE {coding}: {}",
                reply.body
            );
            assert!(reply.body.contains("bad_request"), "{}", reply.body);
        }
    }
    assert_nothing_happened(&rig, "a Transfer-Encoding request");
}

fn permit_any_target(actor: &maos_domain::ports::OperatorPrincipal, action: &str) -> String {
    format!(
        "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"{action}\", \
         resource);\n",
        actor.key()
    )
}

/// The rejected-value diagnostics of the posture, halt-resolution, token and upgrade handlers are
/// FIXED text: a permitted caller's raw or JSON-escaped canary never comes back, in the response
/// or in any durable row (the completion row stores the outcome).
///
/// **Plant (one site):** `crates/maos-bin/src/operator_door.rs`, `posture_command`, the anchor
/// `                    detail: "unknown posture — expected cautious|assistive|autonomous-with-halt"` →
/// `                    detail: format!("unknown posture '{posture}' — expected cautious|assistive|autonomous-with-halt")`
/// (same for `unknown_resolution`, `invalid_token_id`, `target_manifest_unreadable`). Red: this test.
#[test]
fn rejected_handler_diagnostics_never_echo_a_decoded_caller_value() {
    let policy: String = [
        "spirit.posture",
        "halt.resolve",
        "token.revoke",
        "spirit.upgrade",
    ]
    .iter()
    .map(|action| permit_any_target(&alice(), action))
    .collect();
    let rig = sso_rig(policy);
    // Decoded: `zq-canary-<what>-81c`; the wire form hides the leading `c` behind a JSON escape.
    let cases: Vec<(&str, String, String, &str)> = vec![
        (
            "posture",
            format!("/v1/spirits/{SPIRIT}/posture"),
            r#"{"posture":"zq-\u0063anary-posture-81c"}"#.to_owned(),
            "unknown_posture",
        ),
        (
            "resolution",
            "/v1/halts/halt-r2/resolve".to_owned(),
            format!(r#"{{"spirit_id":"{SPIRIT}","resolution":"zq-\u0063anary-resolution-81c"}}"#),
            "unknown_resolution",
        ),
        (
            "token",
            "/v1/tokens/not-hex-token-r2/revoke".to_owned(),
            String::new(),
            "invalid_token_id",
        ),
        (
            "upgrade",
            format!("/v1/spirits/{SPIRIT}/upgrade"),
            r#"{"target_manifest":"/zq-\u0063anary-path-81c/manifest.toml"}"#.to_owned(),
            "target_manifest_unreadable",
        ),
    ];
    let mut replies = Vec::new();
    for (what, path, body, code) in &cases {
        let reply = call(&rig, "POST", path, Some("alice-assertion"), body);
        assert_eq!(reply.status, 400, "{what}: {}", reply.body);
        assert!(reply.body.contains(code), "{what}: {}", reply.body);
        assert!(
            !reply.body.contains("not-hex-token-r2") && !reply.body.contains("halt-r2"),
            "{what}: a path id is not echoed either: {}",
            reply.body
        );
        replies.push(format!("{:?} {}", reply.headers, reply.body));
    }
    // A malformed JSON body is refused with fixed text too (serde quotes the value back).
    let reply = call(
        &rig,
        "POST",
        &format!("/v1/spirits/{SPIRIT}/posture"),
        Some("alice-assertion"),
        r#"{"posture":zq-canary-json-81c}"#,
    );
    assert_eq!(reply.status, 400, "{}", reply.body);
    replies.push(format!("{:?} {}", reply.headers, reply.body));
    let wrong_type = call(
        &rig,
        "POST",
        &format!("/v1/spirits/{SPIRIT}/upgrade"),
        Some("alice-assertion"),
        r#"{"target_manifest":"/m","candidates":"zq-canary-type-81c"}"#,
    );
    assert_eq!(wrong_type.status, 400, "{}", wrong_type.body);
    replies.push(format!("{:?} {}", wrong_type.headers, wrong_type.body));

    replies.push(rig.everything());
    for haystack in &replies {
        for needle in ["zq-canary", "\\u0063anary", "-81c"] {
            assert!(
                !haystack.contains(needle),
                "{needle:?} surfaced in {haystack:?}"
            );
        }
    }
}
