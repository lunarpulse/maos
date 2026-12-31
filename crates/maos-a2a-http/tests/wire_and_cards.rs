//! Public wire and card semantics of `maos-a2a-http` (Story 23.5, AC1 b/c,
//! AC7 a/b/f, AC8 card privacy). No network: the dispatcher is driven
//! directly over a recording test backend that lives only in this file.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use maos_a2a_http::jcs::{self, JcsError};
use maos_a2a_http::{
    build_card, verify_card, A2aBackend, A2aError, CallContext, CardError, CardSet, CardSigner,
    Dispatcher, GetTaskRequest, JwsError, Limits, ListTasksRequest, PublicCardInput, SendRequest,
    Task, TaskPage, TaskState,
};
use serde_json::{json, Map, Value};

// ------------------------------------------------------------------ JCS

#[test]
fn jcs_rfc8785_string_sample() {
    // RFC 8785 §3.2.2.2 string escaping sample.
    let out =
        jcs::canonicalize_str(r#"{"s":"\u20ac$\u000F\u000aA'\u0042\u0022\u005c\\\"\/"}"#).unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        r#"{"s":"€$\u000f\nA'B\"\\\\\"/"}"#
    );
}

#[test]
fn jcs_rfc8785_utf16_key_order_independent_of_insertion_order() {
    // §3.2.3: UTF-16 order puts U+1F600 (D83D DE00) before U+FB33; UTF-8
    // byte order would not.
    let keys = [
        "\u{fb33}",
        "\u{1f600}",
        "\u{20ac}",
        "\u{f6}",
        "\u{80}",
        "1",
        "\r",
    ];
    let mut insertion_ordered = Map::new();
    for (i, k) in keys.iter().enumerate() {
        insertion_ordered.insert((*k).to_owned(), json!(i));
    }
    let out =
        String::from_utf8(jcs::canonicalize(&Value::Object(insertion_ordered)).unwrap()).unwrap();
    let expected = format!(
        "{{\"\\r\":6,\"1\":5,\"\u{80}\":4,\"\u{f6}\":3,\"\u{20ac}\":2,\"\u{1f600}\":1,\"\u{fb33}\":0}}"
    );
    assert_eq!(out, expected);
}

#[test]
fn jcs_refuses_lone_surrogate_floats_and_unsafe_integers() {
    assert_eq!(
        jcs::canonicalize_str(r#"{"a":"\ud800"}"#),
        Err(JcsError::Parse)
    );
    assert_eq!(
        jcs::canonicalize_str(r#"{"a":"\udc00x"}"#),
        Err(JcsError::Parse)
    );
    for f in ["1.0", "1e2", "0.5", "-0.0", "1E30"] {
        assert_eq!(
            jcs::canonicalize_str(&format!("[{f}]")),
            Err(JcsError::Number),
            "{f}"
        );
    }
    assert_eq!(
        jcs::canonicalize_str("[9007199254740992]"),
        Err(JcsError::Number)
    );
    assert_eq!(
        jcs::canonicalize_str("[9007199254740991]").unwrap(),
        b"[9007199254740991]"
    );
    assert_eq!(
        jcs::canonicalize_str(r#"{"a":1,"a":2}"#),
        Err(JcsError::Parse)
    );
}

// --------------------------------------------------------------- card

fn input() -> PublicCardInput<'static> {
    PublicCardInput {
        alias: "mira",
        description: "Helpful public description",
        version: "1.2.3",
        public_url: "https://agents.example.com/",
        bearer: true,
        mtls: true,
    }
}

#[test]
fn card_has_the_v1_field_set_and_no_unset_optionals() {
    let card = build_card(&input()).unwrap();
    for k in [
        "name",
        "description",
        "supportedInterfaces",
        "version",
        "capabilities",
        "defaultInputModes",
        "defaultOutputModes",
        "skills",
    ] {
        assert!(card.get(k).is_some(), "missing {k}");
    }
    assert_eq!(
        card["supportedInterfaces"][0],
        json!({"url":"https://agents.example.com/a2a/mira","protocolBinding":"JSONRPC","protocolVersion":"1.0"})
    );
    assert_eq!(card["capabilities"]["streaming"], json!(false));
    assert_eq!(
        card["capabilities"]["extensions"][0]["uri"],
        maos_a2a_http::NEEDS_OPERATOR_EXTENSION
    );
    assert_eq!(
        card["securitySchemes"]["bearer"]["httpAuthSecurityScheme"]["scheme"],
        "Bearer"
    );
    assert!(card["securitySchemes"]["mtls"]["mtlsSecurityScheme"]["description"].is_string());
    assert!(card.get("securityRequirements").is_none());
    assert!(card.get("signatures").is_none());
    assert!(!card.to_string().contains("null"));
}

#[test]
fn card_input_validation_is_fail_closed() {
    let bad = |f: &dyn Fn(&mut PublicCardInput<'static>)| {
        let mut i = input();
        f(&mut i);
        build_card(&i).unwrap_err()
    };
    assert_eq!(bad(&|i| i.alias = "Mira"), CardError::Alias);
    assert_eq!(bad(&|i| i.alias = "../x"), CardError::Alias);
    assert_eq!(
        bad(&|i| i.description = "line\nbreak"),
        CardError::Description
    );
    assert_eq!(
        bad(&|i| i.public_url = "http://example.com"),
        CardError::PublicUrl
    );
    assert_eq!(
        bad(&|i| i.public_url = "https://u:p@example.com"),
        CardError::PublicUrl
    );
    assert_eq!(
        bad(&|i| i.public_url = "https://example.com/?q"),
        CardError::PublicUrl
    );
    assert_eq!(
        bad(&|i| {
            i.bearer = false;
            i.mtls = false;
        }),
        CardError::NoAuthScheme
    );
    let mut ok = input();
    ok.public_url = "http://127.0.0.1:8443";
    build_card(&ok).unwrap();
}

#[test]
fn card_never_carries_fields_the_input_cannot_express() {
    let card = build_card(&input()).unwrap();
    let leaked = leaked_needles(
        &card,
        &[
            "spirit-id-canary",
            "host-id-canary",
            "/etc/maos",
            "region-canary",
        ],
    );
    assert!(leaked.is_empty());
    let planted = json!({"x": "path /etc/maos/manifest"});
    assert_eq!(
        leaked_needles(&planted, &["/etc/maos", "other"]),
        vec!["/etc/maos"]
    );
}

#[test]
fn signed_card_verifies_and_every_mutation_is_caught() {
    let signer = CardSigner::from_pkcs8(&CardSigner::generate_pkcs8().unwrap()).unwrap();
    let trusted = [signer.trusted_key()];
    let signed = signer.sign_card(build_card(&input()).unwrap()).unwrap();
    let protected = signed["signatures"][0]["protected"].as_str().unwrap();
    assert_eq!(signed["signatures"].as_array().unwrap().len(), 1);
    // Protected header is {alg, typ, kid} with the RFC 7638 kid and no jku.
    let header: Value = {
        use base64::Engine as _;
        serde_json::from_slice(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(protected)
                .unwrap(),
        )
        .unwrap()
    };
    assert_eq!(
        header,
        json!({"alg":"ES256","typ":"JOSE","kid":signer.kid()})
    );
    assert_eq!(verify_card(&signed, &trusted).unwrap(), signer.kid());

    let mut bytes = signed.clone();
    bytes["description"] = json!("Helpful public description!");
    assert_eq!(verify_card(&bytes, &trusted), Err(JwsError::BadSignature));

    let other = CardSigner::from_pkcs8(&CardSigner::generate_pkcs8().unwrap()).unwrap();
    assert_eq!(
        verify_card(&signed, &[other.trusted_key()]),
        Err(JwsError::UnknownKey)
    );

    let mut stripped = signed.clone();
    stripped.as_object_mut().unwrap().remove("signatures");
    assert_eq!(verify_card(&stripped, &trusted), Err(JwsError::NoSignature));

    // The public JWK round-trips to the same kid (out-of-band distribution).
    let key = maos_a2a_http::TrustedKey::from_jwk(&signer.public_jwk()).unwrap();
    assert_eq!(key.kid(), signer.kid());
    assert_eq!(verify_card(&signed, &[key]).unwrap(), signer.kid());
}

// ------------------------------------------- third-party signed cards

fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// A card signed by hand, independently of `CardSigner`: ring P-256/SHA-256
/// over `b64url(protected) "." b64url(JCS(card without signatures))`.
/// Returns the signed card and the pinned key for that signing key.
fn hand_signed(pkcs8: &[u8], protected_json: &str) -> (Value, maos_a2a_http::TrustedKey) {
    use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
    let rng = ring::rand::SystemRandom::new();
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8, &rng).unwrap();
    let public = pair.public_key().as_ref();
    let key = maos_a2a_http::TrustedKey::from_jwk(&json!({
        "kty": "EC", "crv": "P-256",
        "x": b64(&public[1..33]), "y": b64(&public[33..]),
    }))
    .unwrap();
    let mut card = build_card(&input()).unwrap();
    card.as_object_mut().unwrap().remove("signatures");
    // A third party signs the specification's form (A2A 8.4.1), default values removed.
    let payload = maos_a2a_http::signing_payload(&card).unwrap();
    let protected = b64(protected_json.as_bytes());
    let signing_input = format!("{protected}.{}", b64(&payload));
    let sig = pair.sign(&rng, signing_input.as_bytes()).unwrap();
    card["signatures"] = json!([{ "protected": protected, "signature": b64(sig.as_ref()) }]);
    (card, key)
}

fn pkcs8() -> Vec<u8> {
    CardSigner::generate_pkcs8().unwrap()
}

#[test]
fn pinned_key_verifies_whatever_kid_the_third_party_used() {
    let der = pkcs8();
    for header in [
        r#"{"alg":"ES256","typ":"JOSE","kid":"key-1"}"#,
        r#"{"alg":"ES256","typ":"JOSE"}"#,
        r#"{"alg":"ES256","kid":"key-1"}"#,
    ] {
        let (card, key) = hand_signed(&der, header);
        let kid = key.kid().to_owned();
        assert_eq!(verify_card(&card, &[key.clone()]).unwrap(), kid, "{header}");
        // Same through the byte entry point used by outbound.
        let bytes = serde_json::to_vec(&card).unwrap();
        let (_, got) = maos_a2a_http::verify_card_json(&bytes, &[key]).unwrap();
        assert_eq!(got, kid, "{header}");
    }
}

#[test]
fn card_signed_by_another_key_is_refused_whatever_its_kid() {
    let (card, _signer_key) =
        hand_signed(&pkcs8(), r#"{"alg":"ES256","typ":"JOSE","kid":"key-1"}"#);
    let (_, pinned) = hand_signed(&pkcs8(), r#"{"alg":"ES256","kid":"key-1"}"#);
    assert_eq!(verify_card(&card, &[pinned]), Err(JwsError::UnknownKey));
    assert_eq!(verify_card(&card, &[]), Err(JwsError::UnknownKey));

    // A tampered body under the right key is still refused.
    let der = pkcs8();
    let (mut card, key) = hand_signed(&der, r#"{"alg":"ES256","kid":"key-1"}"#);
    card["description"] = json!("changed after signing");
    assert!(verify_card(&card, &[key]).is_err());
}

#[test]
fn jku_is_refused_and_never_fetched() {
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    probe.set_nonblocking(true).unwrap();
    let url = format!("http://{}/jwks.json", probe.local_addr().unwrap());
    let der = pkcs8();
    let header = format!(r#"{{"alg":"ES256","typ":"JOSE","kid":"key-1","jku":"{url}"}}"#);
    let (card, key) = hand_signed(&der, &header);
    assert_eq!(
        verify_card(&card, &[key.clone()]),
        Err(JwsError::UntrustedHeader)
    );
    let bytes = serde_json::to_vec(&card).unwrap();
    assert_eq!(
        maos_a2a_http::verify_card_json(&bytes, &[key]).unwrap_err(),
        JwsError::UntrustedHeader
    );
    let accepted = probe.accept();
    assert_eq!(
        accepted.unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock,
        "the jku URL was contacted"
    );
}

#[test]
fn other_algorithms_and_header_members_stay_refused() {
    let der = pkcs8();
    let (card, key) = hand_signed(&der, r#"{"alg":"RS256","kid":"key-1"}"#);
    assert_eq!(
        verify_card(&card, &[key.clone()]),
        Err(JwsError::UnsupportedAlgorithm)
    );
    let (card, key2) = hand_signed(&der, r#"{"alg":"ES256","kid":"key-1","x5u":"https://e"}"#);
    assert_eq!(verify_card(&card, &[key2]), Err(JwsError::UntrustedHeader));
    let (card, key3) = hand_signed(&der, r#"{"alg":"ES256","kid":7}"#);
    assert_eq!(verify_card(&card, &[key3]), Err(JwsError::Malformed));
    let _ = key;
}

#[test]
fn duplicate_members_in_card_json_and_protected_header_are_refused() {
    let der = pkcs8();
    let (card, key) = hand_signed(&der, r#"{"alg":"ES256","kid":"key-1"}"#);
    let ok = serde_json::to_string(&card).unwrap();
    maos_a2a_http::verify_card_json(ok.as_bytes(), &[key.clone()]).unwrap();

    // Duplicate member in the card JSON (`name` repeated at the top level).
    let dup = ok.replacen('{', r#"{"name":"shadow","#, 1);
    assert_eq!(
        maos_a2a_http::verify_card_json(dup.as_bytes(), &[key.clone()]).unwrap_err(),
        JwsError::Malformed
    );
    assert_eq!(
        maos_a2a_http::parse_strict_json(dup.as_bytes()),
        Err(maos_a2a_http::StrictJsonError::DuplicateMember)
    );

    // Duplicate member in the (validly signed) protected header.
    let (card, key) = hand_signed(&der, r#"{"alg":"ES256","kid":"key-1","kid":"key-2"}"#);
    assert_eq!(verify_card(&card, &[key]), Err(JwsError::Malformed));
}

#[test]
fn strict_json_export_classifies_without_content() {
    use maos_a2a_http::{parse_strict_json, StrictJsonError};
    assert_eq!(
        parse_strict_json(br#"{"a":[1,{"b":2}]}"#).unwrap(),
        json!({"a":[1,{"b":2}]})
    );
    assert_eq!(
        parse_strict_json(br#"{"a":1,"a":2}"#),
        Err(StrictJsonError::DuplicateMember)
    );
    assert_eq!(
        parse_strict_json(br#"{"a":{"b":1,"b":2}}"#),
        Err(StrictJsonError::DuplicateMember)
    );
    assert_eq!(
        parse_strict_json(b"{} {}"),
        Err(StrictJsonError::TrailingData)
    );
    assert_eq!(parse_strict_json(b"{\"a\":"), Err(StrictJsonError::Invalid));
    assert_eq!(parse_strict_json(b"nope"), Err(StrictJsonError::Invalid));
}

#[test]
fn exported_id_and_alias_grammars() {
    use maos_a2a_http::{valid_alias, valid_id};
    let (max, over) = ("a".repeat(128), "a".repeat(129));
    for ok in ["a", "task-1", "ctx:1~x.y_z", max.as_str()] {
        assert!(valid_id(ok), "{ok}");
    }
    for bad in ["", "a b", "a/b", "é", over.as_str()] {
        assert!(!valid_id(bad), "{bad}");
    }
    assert!(valid_alias("mira") && valid_alias("a-1"));
    assert!(!valid_alias("Mira") && !valid_alias("-a") && !valid_alias(""));
}

/// Every needle that occurs in any key or string of `card` (privacy canaries).
fn leaked_needles<'n>(card: &Value, needles: &[&'n str]) -> Vec<&'n str> {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(m) => m.iter().for_each(|(k, x)| {
                out.push(k.clone());
                walk(x, out);
            }),
            _ => {}
        }
    }
    let mut strings = Vec::new();
    walk(card, &mut strings);
    needles
        .iter()
        .copied()
        .filter(|n| strings.iter().any(|s| s.contains(n)))
        .collect()
}

#[test]
fn unsigned_cards_are_never_served_and_root_needs_exactly_one() {
    let signer = CardSigner::from_pkcs8(&CardSigner::generate_pkcs8().unwrap()).unwrap();
    let unsigned = build_card(&input()).unwrap();
    assert_eq!(
        CardSet::new(vec![("mira".into(), unsigned)]).unwrap_err(),
        CardError::Unsigned
    );

    let signed = |alias: &'static str| {
        let mut i = input();
        i.alias = alias;
        signer.sign_card(build_card(&i).unwrap()).unwrap()
    };
    let one = CardSet::new(vec![("a".into(), signed("a"))]).unwrap();
    assert!(one.root().is_some());
    let two = CardSet::new(vec![("a".into(), signed("a")), ("b".into(), signed("b"))]).unwrap();
    assert!(two.root().is_none());
    assert!(two.get("a").is_some() && two.get("zz").is_none());
    assert!(two.get("a").unwrap().etag.starts_with('"'));
    assert_ne!(two.get("a").unwrap().etag, two.get("b").unwrap().etag);
    assert_eq!(
        CardSet::new(vec![("a".into(), signed("a")), ("a".into(), signed("a"))]).unwrap_err(),
        CardError::DuplicateAlias
    );
}

// ---------------------------------------------------------- dispatcher

#[derive(Default)]
struct Recorder {
    sends: Mutex<Vec<(String, String, SendRequest)>>,
    last_list: Mutex<Option<ListTasksRequest>>,
}

fn task(id: &str, state: TaskState) -> Task {
    Task {
        id: id.into(),
        context_id: "ctx".into(),
        state,
        status_text: None,
        timestamp: Some("2026-01-01T00:00:00.000Z".into()),
        artifacts: vec![],
        history: vec![],
        metadata: None,
    }
}

#[async_trait]
impl A2aBackend for Recorder {
    async fn send_message(
        &self,
        ctx: &CallContext,
        alias: &str,
        req: SendRequest,
    ) -> Result<Task, A2aError> {
        if ctx.peer == "denied" {
            return Err(A2aError::PermissionDenied);
        }
        self.sends
            .lock()
            .unwrap()
            .push((ctx.peer.clone(), alias.into(), req));
        Ok(task("t1", TaskState::Submitted))
    }
    async fn get_task(
        &self,
        _: &CallContext,
        _: &str,
        req: GetTaskRequest,
    ) -> Result<Task, A2aError> {
        if req.id == "t1" {
            Ok(task("t1", TaskState::Completed))
        } else {
            Err(A2aError::TaskNotFound)
        }
    }
    async fn list_tasks(
        &self,
        _: &CallContext,
        _: &str,
        req: ListTasksRequest,
    ) -> Result<TaskPage, A2aError> {
        *self.last_list.lock().unwrap() = Some(req);
        Ok(TaskPage {
            tasks: vec![task("t1", TaskState::Working)],
            next_page_token: String::new(),
            page_size: 50,
            total_size: 1,
        })
    }
    async fn cancel_task(&self, _: &CallContext, _: &str, id: String) -> Result<Task, A2aError> {
        if id == "t1" {
            Err(A2aError::TaskNotCancelable)
        } else {
            Err(A2aError::TaskNotFound)
        }
    }
}

struct Harness {
    rec: Arc<Recorder>,
    d: Dispatcher,
}

impl Harness {
    fn new() -> Self {
        let rec = Arc::new(Recorder::default());
        Self {
            d: Dispatcher::new(rec.clone(), Limits::default()),
            rec,
        }
    }

    async fn call_as(&self, peer: &str, body: &str, version: Option<&str>) -> Value {
        let reply = self
            .d
            .handle(
                &CallContext {
                    peer: peer.into(),
                    extensions: Vec::new(),
                },
                "mira",
                version,
                body.as_bytes(),
            )
            .await;
        assert_eq!(reply.status, 200);
        let text = String::from_utf8(reply.body).unwrap();
        // The cohort wire's codes never appear on this wire.
        for internal in ["-32010", "-32011", "-32012", "iac.deliver", "intent-denied"] {
            assert!(!text.contains(internal), "{internal} in {text}");
        }
        serde_json::from_str(&text).unwrap()
    }

    async fn call(&self, body: &str, version: Option<&str>) -> Value {
        self.call_as("peer-a", body, version).await
    }

    async fn code(&self, body: &str) -> i64 {
        self.call(body, Some("1.0")).await["error"]["code"]
            .as_i64()
            .unwrap()
    }
}

fn send(params: Value) -> String {
    json!({"jsonrpc":"2.0","id":1,"method":"SendMessage","params":params}).to_string()
}

fn msg() -> Value {
    json!({"message":{"messageId":"m-1","role":"ROLE_USER","parts":[{"text":"hello"}]}})
}

#[tokio::test]
async fn version_negotiation() {
    let h = Harness::new();
    let body = send(msg());
    for v in [
        None,
        Some(""),
        Some("0.3"),
        Some("2.0"),
        Some("1.1"),
        Some("1"),
        Some("1.0.x"),
        Some("1.0.1.2"),
    ] {
        assert_eq!(h.call(&body, v).await["error"]["code"], -32009, "{v:?}");
    }
    for v in [Some("1.0"), Some("1.0.1")] {
        assert_eq!(
            h.call(&body, v).await["result"]["task"]["status"]["state"],
            "TASK_STATE_SUBMITTED"
        );
    }
}

#[tokio::test]
async fn served_methods_roundtrip_and_reach_the_backend_validated() {
    let h = Harness::new();
    let r = h.call(&send(msg()), Some("1.0")).await;
    assert_eq!(r["jsonrpc"], "2.0");
    assert_eq!(r["id"], 1);
    assert_eq!(r["result"]["task"]["id"], "t1");
    assert_eq!(
        r["result"]["task"]["status"]["timestamp"],
        "2026-01-01T00:00:00.000Z"
    );
    {
        let sends = h.rec.sends.lock().unwrap();
        assert_eq!(sends[0].0, "peer-a");
        assert_eq!(sends[0].1, "mira");
        assert_eq!(sends[0].2.text(), "hello");
        assert!(!sends[0].2.return_immediately);
    }
    let g = h
        .call(
            r#"{"jsonrpc":"2.0","id":"x","method":"GetTask","params":{"id":"t1"}}"#,
            Some("1.0"),
        )
        .await;
    assert_eq!(g["id"], "x");
    assert_eq!(g["result"]["status"]["state"], "TASK_STATE_COMPLETED");
    assert_eq!(
        h.code(r#"{"jsonrpc":"2.0","id":1,"method":"GetTask","params":{"id":"nope"}}"#)
            .await,
        -32001
    );
    assert_eq!(
        h.code(r#"{"jsonrpc":"2.0","id":1,"method":"CancelTask","params":{"id":"t1"}}"#)
            .await,
        -32002
    );
    assert_eq!(
        h.code(r#"{"jsonrpc":"2.0","id":1,"method":"CancelTask","params":{"id":"zz"}}"#)
            .await,
        -32001
    );
    let denied = h.call_as("denied", &send(msg()), Some("1.0")).await;
    assert_eq!(denied["error"]["code"], -31001);
}

#[tokio::test]
async fn unsupported_methods_and_envelope_errors() {
    let h = Harness::new();
    let m = |name: &str| format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{name}"}}"#);
    for n in [
        "SendStreamingMessage",
        "SubscribeToTask",
        "GetExtendedAgentCard",
    ] {
        assert_eq!(h.code(&m(n)).await, -32004, "{n}");
    }
    for n in [
        "CreateTaskPushNotificationConfig",
        "GetTaskPushNotificationConfig",
        "ListTaskPushNotificationConfigs",
        "DeleteTaskPushNotificationConfig",
    ] {
        assert_eq!(h.code(&m(n)).await, -32003, "{n}");
    }
    assert_eq!(h.code(&m("iac.deliver")).await, -32601);
    assert_eq!(h.code(&m("sendmessage")).await, -32601);
    assert_eq!(h.code("not json").await, -32700);
    assert_eq!(h.code("").await, -32700);
    assert_eq!(
        h.code(r#"{"jsonrpc":"2.0","id":1,"method":"GetTask","method":"CancelTask"}"#)
            .await,
        -32700
    );
    for bad in [
        r#"[{"jsonrpc":"2.0","id":1,"method":"ListTasks"}]"#,
        r#"{"jsonrpc":"2.0","method":"ListTasks"}"#,
        r#"{"jsonrpc":"2.0","id":null,"method":"ListTasks"}"#,
        r#"{"jsonrpc":"2.0","id":1.5,"method":"ListTasks"}"#,
        r#"{"jsonrpc":"2.0","id":{},"method":"ListTasks"}"#,
        r#"{"jsonrpc":"1.0","id":1,"method":"ListTasks"}"#,
        r#"{"id":1,"method":"ListTasks"}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"ListTasks","extra":1}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":7}"#,
        r#"42"#,
    ] {
        assert_eq!(h.code(bad).await, -32600, "{bad}");
    }
    // Missing id never echoes an id; a valid id is echoed on later refusals.
    let r = h
        .call(r#"{"jsonrpc":"2.0","method":"ListTasks"}"#, Some("1.0"))
        .await;
    assert!(r["id"].is_null());
    let r = h
        .call(
            r#"{"jsonrpc":"1.0","id":"abc","method":"ListTasks"}"#,
            Some("1.0"),
        )
        .await;
    assert_eq!(r["id"], "abc");
}

#[tokio::test]
async fn send_parameter_rules() {
    let h = Harness::new();
    let with = |f: &dyn Fn(&mut Value)| {
        let mut v = msg();
        f(&mut v);
        send(v)
    };
    // Parts other than text, push config, unacceptable output modes.
    assert_eq!(
        h.code(&with(
            &|v| v["message"]["parts"] = json!([{"url":"https://x"}])
        ))
        .await,
        -32005
    );
    assert_eq!(
        h.code(&with(&|v| v["message"]["parts"] = json!([{"raw":"AAAA"}])))
            .await,
        -32005
    );
    assert_eq!(
        h.code(&with(&|v| v["message"]["parts"] = json!([{"data":{}}])))
            .await,
        -32005
    );
    assert_eq!(
        h.code(&with(
            &|v| v["configuration"] = json!({"acceptedOutputModes":["image/png"]})
        ))
        .await,
        -32005
    );
    assert_eq!(
        h.code(&with(
            &|v| v["configuration"] = json!({"taskPushNotificationConfig":{"url":"https://x"}})
        ))
        .await,
        -32003
    );
    // Client-chosen context or task ids.
    assert_eq!(
        h.code(&with(&|v| v["message"]["contextId"] = json!("c1")))
            .await,
        -32004
    );
    assert_eq!(
        h.code(&with(&|v| v["message"]["taskId"] = json!("t1")))
            .await,
        -32004
    );
    assert_eq!(
        h.code(&with(&|v| v["message"]["referenceTaskIds"] = json!(["t1"])))
            .await,
        -32004
    );
    // Structural refusals.
    assert_eq!(
        h.code(&with(&|v| v["message"]["role"] = json!("ROLE_AGENT")))
            .await,
        -32602
    );
    assert_eq!(
        h.code(&with(&|v| v["message"]["messageId"] = json!("a b")))
            .await,
        -32602
    );
    assert_eq!(
        h.code(&with(
            &|v| v["message"]["messageId"] = json!("x".repeat(129))
        ))
        .await,
        -32602
    );
    assert_eq!(
        h.code(&with(&|v| v["message"]["parts"] = json!([]))).await,
        -32602
    );
    assert_eq!(
        h.code(&with(&|v| v["message"]["parts"] = json!([{"text":""}])))
            .await,
        -32602
    );
    assert_eq!(
        h.code(&with(
            &|v| v["message"]["parts"] = json!([{"text":"a\u{0}b"}])
        ))
        .await,
        -32602
    );
    assert_eq!(
        h.code(&with(&|v| v["message"]["surprise"] = json!(1)))
            .await,
        -32602
    );
    assert_eq!(h.code(&with(&|v| v["surprise"] = json!(1))).await, -32602);
    assert_eq!(h.code(&with(&|v| v["tenant"] = json!("t"))).await, -32602);
    assert_eq!(h.code(&send(json!({}))).await, -32602);
    assert_eq!(
        h.code(r#"{"jsonrpc":"2.0","id":1,"method":"SendMessage"}"#)
            .await,
        -32602
    );
    assert!(
        h.rec.sends.lock().unwrap().is_empty(),
        "no refused request reached the backend"
    );
}

#[tokio::test]
async fn size_and_count_limits() {
    let h = Harness::new();
    let parts = |n: usize| json!((0..n).map(|_| json!({"text":"a"})).collect::<Vec<_>>());
    let with_parts =
        |p: Value| send(json!({"message":{"messageId":"m","role":"ROLE_USER","parts":p}}));
    let ok = h.call(&with_parts(parts(8)), Some("1.0")).await;
    assert_eq!(ok["result"]["task"]["id"], "t1");
    assert_eq!(h.code(&with_parts(parts(9))).await, -32602);

    let text = |n: usize| {
        send(
            json!({"message":{"messageId":"m","role":"ROLE_USER","parts":[{"text":"a".repeat(n)}]}}),
        )
    };
    assert_eq!(
        h.call(&text(32 * 1024), Some("1.0")).await["result"]["task"]["id"],
        "t1"
    );
    assert_eq!(h.code(&text(32 * 1024 + 1)).await, -32602);

    // Body over 64 KiB and nesting beyond the bound are invalid requests.
    let big = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"ListTasks","params":{{"contextId":"{}"}}}}"#,
        "a".repeat(64 * 1024)
    );
    assert_eq!(h.code(&big).await, -32600);
    let deep = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"ListTasks","params":{}1{}}}"#,
        "[".repeat(40),
        "]".repeat(40)
    );
    assert_eq!(h.code(&deep).await, -32600);
}

#[tokio::test]
async fn list_tasks_defaults_and_clamps() {
    let h = Harness::new();
    let list = |params: &str| {
        format!(r#"{{"jsonrpc":"2.0","id":1,"method":"ListTasks","params":{params}}}"#)
    };
    let r = h.call(&list("{}"), Some("1.0")).await;
    assert_eq!(r["result"]["nextPageToken"], "");
    assert_eq!(
        r["result"]["tasks"][0]["status"]["state"],
        "TASK_STATE_WORKING"
    );
    assert_eq!(
        h.rec.last_list.lock().unwrap().as_ref().unwrap().page_size,
        50
    );
    h.call(&list(r#"{"pageSize":1000}"#), Some("1.0")).await;
    assert_eq!(
        h.rec.last_list.lock().unwrap().as_ref().unwrap().page_size,
        100
    );
    h.call(
        &list(r#"{"pageSize":7,"status":"TASK_STATE_COMPLETED"}"#),
        Some("1.0"),
    )
    .await;
    {
        let l = h.rec.last_list.lock().unwrap();
        let l = l.as_ref().unwrap();
        assert_eq!((l.page_size, l.status), (7, Some(TaskState::Completed)));
    }
    assert_eq!(h.code(&list(r#"{"pageSize":-1}"#)).await, -32602);
    assert_eq!(h.code(&list(r#"{"status":"BOGUS"}"#)).await, -32602);
    assert_eq!(h.code(&list(r#"{"pageToken":"a b"}"#)).await, -32602);
    // Omitted params list everything.
    let r = h
        .call(
            r#"{"jsonrpc":"2.0","id":1,"method":"ListTasks"}"#,
            Some("1.0"),
        )
        .await;
    assert!(r["result"]["tasks"].is_array());
}
