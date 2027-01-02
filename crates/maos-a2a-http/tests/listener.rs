//! Loopback TLS listener semantics (credential first, optional client
//! certificates, cards, rate limits). Hermetic: 127.0.0.1 only, a
//! self-signed fixture CA generated per test, a frozen injected clock.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use maos_a2a_http::{
    build_card, cert_fingerprint_hex, tls_server_config, A2aBackend, A2aError, A2aServer,
    AuthFailure, Authenticator, CallContext, CardSet, CardSigner, Clock, Counters, Dispatcher,
    GetTaskRequest, Limits, ListTasksRequest, PublicCardInput, SendRequest, ServerLimits, Task,
    TaskPage, TaskState,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio_rustls::TlsConnector;

struct FrozenClock(AtomicU64);

impl Clock for FrozenClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

struct Auth {
    admitted_fingerprint: String,
}

#[async_trait]
impl Authenticator for Auth {
    async fn authenticate(
        &self,
        alias: &str,
        bearer: Option<&str>,
        cert: Option<&[u8]>,
    ) -> Result<String, AuthFailure> {
        // Only the routed alias `mira` has an interface audience.
        if alias != "mira" && alias != "hidden" {
            return Err(AuthFailure::Rejected);
        }
        match (bearer, cert) {
            (Some("good"), None) => Ok("bearer-peer".into()),
            (Some(_), None) => Err(AuthFailure::Rejected),
            (None, Some(der)) if cert_fingerprint_hex(der) == self.admitted_fingerprint => {
                Ok("cert-peer".into())
            }
            (None, Some(_)) => Err(AuthFailure::Rejected),
            // The server never passes both.
            _ => Err(AuthFailure::Missing),
        }
    }
}

struct Backend {
    calls: Arc<Mutex<Vec<String>>>,
    gate: Option<Arc<tokio::sync::Semaphore>>,
}

fn completed() -> Task {
    Task {
        id: "t1".into(),
        context_id: "c1".into(),
        state: TaskState::Completed,
        status_text: None,
        timestamp: None,
        artifacts: vec![],
        history: vec![],
        metadata: None,
    }
}

#[async_trait]
impl A2aBackend for Backend {
    async fn send_message(
        &self,
        ctx: &CallContext,
        alias: &str,
        _: SendRequest,
    ) -> Result<Task, A2aError> {
        self.calls.lock().unwrap().push(alias.to_owned());
        if let Some(gate) = &self.gate {
            gate.acquire().await.unwrap().forget();
        }
        if alias == "hidden" {
            return Err(A2aError::PermissionDenied);
        }
        let mut t = completed();
        t.status_text = Some(ctx.peer.clone());
        Ok(t)
    }
    async fn get_task(
        &self,
        _: &CallContext,
        _: &str,
        _: GetTaskRequest,
    ) -> Result<Task, A2aError> {
        Ok(completed())
    }
    async fn list_tasks(
        &self,
        _: &CallContext,
        _: &str,
        _: ListTasksRequest,
    ) -> Result<TaskPage, A2aError> {
        Ok(TaskPage {
            tasks: vec![],
            next_page_token: String::new(),
            page_size: 50,
            total_size: 0,
        })
    }
    async fn cancel_task(&self, _: &CallContext, _: &str, _: String) -> Result<Task, A2aError> {
        Err(A2aError::TaskNotCancelable)
    }
}

struct Fixture {
    addr: SocketAddr,
    counters: Arc<Counters>,
    /// Aliases the backend was called with, in order.
    calls: Arc<Mutex<Vec<String>>>,
    server_cert: CertificateDer<'static>,
    client_cert: CertificateDer<'static>,
    client_key: Vec<u8>,
    _stop: oneshot::Sender<()>,
}

fn pair(name: &str) -> (CertificateDer<'static>, Vec<u8>) {
    let ck = rcgen::generate_simple_self_signed(vec![name.to_owned()]).unwrap();
    (
        CertificateDer::from(ck.cert.der().to_vec()),
        ck.key_pair.serialize_der(),
    )
}

async fn start(limits: ServerLimits, aliases: &[&str]) -> Fixture {
    start_gated(limits, aliases, None).await
}

/// With a gate, every `SendMessage` waits for one permit after it is recorded in `calls`.
async fn start_gated(
    limits: ServerLimits,
    aliases: &[&str],
    gate: Option<Arc<tokio::sync::Semaphore>>,
) -> Fixture {
    let (server_cert, server_key) = pair("localhost");
    let (client_cert, client_key) = pair("client");
    let tls = tls_server_config(
        vec![server_cert.clone()],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(server_key)),
    )
    .unwrap();
    let signer = CardSigner::from_pkcs8(&CardSigner::generate_pkcs8().unwrap()).unwrap();
    let cards = CardSet::new(
        aliases
            .iter()
            .map(|a| {
                let card = build_card(&PublicCardInput {
                    alias: a,
                    description: "d",
                    version: "1",
                    public_url: "https://localhost",
                    bearer: true,
                    mtls: true,
                })
                .unwrap();
                ((*a).to_owned(), signer.sign_card(card).unwrap())
            })
            .collect(),
    )
    .unwrap();
    let counters = Arc::new(Counters::default());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let server = A2aServer::new(
        tls,
        cards,
        Arc::new(Auth {
            admitted_fingerprint: cert_fingerprint_hex(client_cert.as_ref()),
        }),
        Arc::new(Dispatcher::new(
            Arc::new(Backend {
                calls: calls.clone(),
                gate,
            }),
            Limits::default(),
        )),
        Arc::new(FrozenClock(AtomicU64::new(1_000))),
        limits,
        counters.clone(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, rx) = oneshot::channel::<()>();
    tokio::spawn(async move {
        server
            .serve(listener, async {
                let _ = rx.await;
            })
            .await;
    });
    Fixture {
        addr,
        counters,
        calls,
        server_cert,
        client_cert,
        client_key,
        _stop: stop,
    }
}

fn client(fx: &Fixture, with_cert: bool) -> TlsConnector {
    let mut roots = RootCertStore::empty();
    roots.add(fx.server_cert.clone()).unwrap();
    let b = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_root_certificates(roots);
    let cfg = if with_cert {
        b.with_client_auth_cert(
            vec![fx.client_cert.clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(fx.client_key.clone())),
        )
        .unwrap()
    } else {
        b.with_no_client_auth()
    };
    TlsConnector::from(Arc::new(cfg))
}

/// One request on its own connection; returns the raw response text.
async fn send(fx: &Fixture, with_cert: bool, request: &str) -> String {
    let tcp = TcpStream::connect(fx.addr).await.unwrap();
    let mut tls = client(fx, with_cert)
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await
        .unwrap();
    tls.write_all(request.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    let _ = tls.read_to_end(&mut buf).await;
    String::from_utf8_lossy(&buf).into_owned()
}

fn get(path: &str, extra: &str) -> String {
    format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{extra}\r\n")
}

fn rpc(auth: Option<&str>) -> String {
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"SendMessage","params":{"message":{"messageId":"m","role":"ROLE_USER","parts":[{"text":"hi"}]}}}"#;
    let auth = auth
        .map(|a| format!("Authorization: {a}\r\n"))
        .unwrap_or_default();
    format!(
        "POST /a2a/mira HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nA2A-Version: 1.0\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

fn status(resp: &str) -> &str {
    resp.lines().next().unwrap_or("")
}

#[tokio::test]
async fn cards_are_public_cached_and_root_only_for_a_sole_card() {
    let one = start(ServerLimits::default(), &["mira"]).await;
    let root = send(&one, false, &get("/.well-known/agent-card.json", "")).await;
    assert!(status(&root).contains("200"), "{root}");
    let lower = root.to_ascii_lowercase();
    assert!(lower.contains("cache-control: public, max-age=300"));
    let etag = root
        .lines()
        .find_map(|l| {
            l.strip_prefix("etag: ")
                .or_else(|| l.strip_prefix("ETag: "))
        })
        .unwrap()
        .to_owned();
    let alias = send(
        &one,
        false,
        &get("/a2a/mira/.well-known/agent-card.json", ""),
    )
    .await;
    assert!(alias.contains("\"signatures\""));
    let cached = send(
        &one,
        false,
        &get(
            "/.well-known/agent-card.json",
            &format!("If-None-Match: {etag}\r\n"),
        ),
    )
    .await;
    assert!(status(&cached).contains("304"), "{cached}");
    let missing = send(
        &one,
        false,
        &get("/a2a/nope/.well-known/agent-card.json", ""),
    )
    .await;
    assert!(status(&missing).contains("404"));
    assert_eq!(Counters::get(&one.counters.cards_served), 3);

    let two = start(ServerLimits::default(), &["mira", "other"]).await;
    let root = send(&two, false, &get("/.well-known/agent-card.json", "")).await;
    assert!(status(&root).contains("404"), "{root}");
}

#[tokio::test]
async fn credential_first_and_no_certificate_downgrade() {
    let fx = start(ServerLimits::default(), &["mira"]).await;

    let none = send(&fx, false, &rpc(None)).await;
    assert!(status(&none).contains("401"), "{none}");
    assert!(none
        .to_ascii_lowercase()
        .contains("www-authenticate: bearer realm=\"maos-a2a\""));
    assert!(
        !none.contains("task"),
        "no JSON-RPC processing before authentication"
    );

    for bad in ["Bearer nope", "Basic abc", "Bearer", "Bearer a b"] {
        let r = send(&fx, false, &rpc(Some(bad))).await;
        assert!(status(&r).contains("401"), "{bad}: {r}");
    }

    let ok = send(&fx, false, &rpc(Some("Bearer good"))).await;
    assert!(status(&ok).contains("200"), "{ok}");
    assert!(
        ok.contains("TASK_STATE_COMPLETED") && ok.contains("bearer-peer"),
        "{ok}"
    );

    // An admitted certificate authenticates alone ...
    let cert = send(&fx, true, &rpc(None)).await;
    assert!(cert.contains("cert-peer"), "{cert}");
    // ... and the bearer is ignored: certificate wins, never the reverse.
    let both = send(&fx, true, &rpc(Some("Bearer good"))).await;
    assert!(
        both.contains("cert-peer") && !both.contains("bearer-peer"),
        "{both}"
    );

    assert!(Counters::get(&fx.counters.auth_missing) >= 1);
    assert!(Counters::get(&fx.counters.auth_malformed) >= 3);
    assert!(Counters::get(&fx.counters.auth_rejected) >= 1);
    assert!(Counters::get(&fx.counters.auth_bearer_refused) >= 4);
    assert_eq!(Counters::get(&fx.counters.auth_cert_refused), 0);
}

#[tokio::test]
async fn unadmitted_certificate_is_refused_even_with_a_valid_bearer() {
    let fx = start(ServerLimits::default(), &["mira"]).await;
    let mut fx2 = start(ServerLimits::default(), &["mira"]).await;
    // fx2's client trusts fx2's server but presents fx's client certificate.
    fx2.client_cert = fx.client_cert.clone();
    fx2.client_key = fx.client_key.clone();
    let r = send(&fx2, true, &rpc(Some("Bearer good"))).await;
    assert!(status(&r).contains("401"), "{r}");
    assert!(
        !r.contains("bearer-peer"),
        "no downgrade to the bearer: {r}"
    );
    assert_eq!(Counters::get(&fx2.counters.auth_rejected), 1);
    assert_eq!(Counters::get(&fx2.counters.auth_cert_refused), 1);
    assert_eq!(Counters::get(&fx2.counters.auth_bearer_refused), 0);
}

#[tokio::test]
async fn plain_http_to_the_tls_port_is_a_transport_refusal() {
    let fx = start(ServerLimits::default(), &["mira"]).await;
    let mut tcp = TcpStream::connect(fx.addr).await.unwrap();
    tcp.write_all(b"GET /.well-known/agent-card.json HTTP/1.1\r\nHost: x\r\n\r\n")
        .await
        .unwrap();
    let mut buf = Vec::new();
    let _ = tcp.read_to_end(&mut buf).await;
    assert!(
        !String::from_utf8_lossy(&buf).contains("HTTP/1.1"),
        "no HTTP answer on an unestablished channel"
    );
    assert_eq!(Counters::get(&fx.counters.tls_handshake_failed), 1);
    assert_eq!(Counters::get(&fx.counters.cards_served), 0);
}

#[tokio::test]
async fn per_peer_rate_limit_on_the_injected_clock() {
    let limits = ServerLimits {
        peer_rate_per_sec: 1,
        peer_burst: 2,
        ..ServerLimits::default()
    };
    let fx = start(limits, &["mira"]).await;
    for _ in 0..2 {
        let r = send(&fx, false, &rpc(Some("Bearer good"))).await;
        assert!(status(&r).contains("200"), "{r}");
    }
    let r = send(&fx, false, &rpc(Some("Bearer good"))).await;
    assert!(status(&r).contains("429"), "{r}");
    assert_eq!(Counters::get(&fx.counters.rate_limited), 1);
    // Another peer is unaffected.
    let r = send(&fx, true, &rpc(None)).await;
    assert!(status(&r).contains("200"), "{r}");
}

#[tokio::test]
async fn body_and_alias_checks_come_after_authentication() {
    let limits = ServerLimits {
        max_body_bytes: 128,
        ..ServerLimits::default()
    };
    let fx = start(limits, &["mira"]).await;
    let big = format!(
        "POST /a2a/mira HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nAuthorization: Bearer good\r\nContent-Type: application/json\r\nContent-Length: 4096\r\n\r\n"
    )
    .to_owned();
    // Only the declaration is sent: nothing unread is left to provoke a reset
    // that could discard the 413.
    let r = send(&fx, false, &big).await;
    assert!(status(&r).contains("413"), "{r}");
    assert_eq!(Counters::get(&fx.counters.body_too_large), 1);

    // Unknown alias: the authenticator has no audience for it, so 401 either way
    // (existence not revealed).
    let unknown = |auth: &str| {
        format!(
            "POST /a2a/ghost HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{auth}Content-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
        )
    };
    let r = send(&fx, false, &unknown("")).await;
    assert!(status(&r).contains("401"), "{r}");
    let r = send(&fx, false, &unknown("Authorization: Bearer good\r\n")).await;
    assert!(status(&r).contains("401"), "{r}");

    let wrong_type = "POST /a2a/mira HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nAuthorization: Bearer good\r\nContent-Type: text/plain\r\nContent-Length: 2\r\n\r\n{}";
    let r = send(&fx, false, wrong_type).await;
    assert!(status(&r).contains("415"), "{r}");
}

/// A header that decides how a request is read is there once: two of them, even equal ones, name no value.
#[tokio::test]
async fn a_repeated_content_type_or_version_is_refused() {
    let fx = start(ServerLimits::default(), &["mira"]).await;
    let with = |extra: &str| rpc(Some(&format!("Bearer good{extra}")));
    let r = send(&fx, false, &with("")).await;
    assert!(r.contains("TASK_STATE"), "{r}");
    let calls = fx.calls.lock().unwrap().len();
    let r = send(&fx, false, &with("\r\nContent-Type: application/json")).await;
    assert!(status(&r).contains("415"), "{r}");
    let r = send(&fx, false, &with("\r\nA2A-Version: 1.0")).await;
    assert!(r.contains("-32009"), "{r}");
    assert_eq!(fx.calls.lock().unwrap().len(), calls);
}

#[tokio::test]
async fn authenticated_alias_outside_the_card_set_reaches_the_backend() {
    // `hidden` has an interface audience (the authenticator admits the
    // bearer) but no card: the backend, not the router, decides, so the
    // denial of an admitted peer can leave its audit row.
    let fx = start(ServerLimits::default(), &["mira"]).await;
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"SendMessage","params":{"message":{"messageId":"m","role":"ROLE_USER","parts":[{"text":"hi"}]}}}"#;
    let req = |alias: &str, auth: &str| {
        format!(
            "POST /a2a/{alias} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nA2A-Version: 1.0\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    let r = send(&fx, false, &req("hidden", "Authorization: Bearer good\r\n")).await;
    assert!(!status(&r).contains("404"), "{r}");
    assert!(!r.contains("TASK_STATE"), "{r}");
    assert_eq!(*fx.calls.lock().unwrap(), vec!["hidden".to_owned()]);

    // Unauthenticated callers still never reach the backend or learn anything.
    let r = send(&fx, false, &req("hidden", "")).await;
    assert!(status(&r).contains("401"), "{r}");
    // A malformed alias is a 404 before authentication and the backend.
    let r = send(
        &fx,
        false,
        &req("Bad_Alias", "Authorization: Bearer good\r\n"),
    )
    .await;
    assert!(status(&r).contains("404"), "{r}");
    assert_eq!(fx.calls.lock().unwrap().len(), 1);
}

const RPC_BODY: &str = r#"{"jsonrpc":"2.0","id":1,"method":"SendMessage","params":{"message":{"messageId":"m","role":"ROLE_USER","parts":[{"text":"hi"}]}}}"#;

/// The same request with no `Content-Length`: two chunks, then the terminator.
fn chunked_rpc() -> String {
    let (a, b) = RPC_BODY.split_at(RPC_BODY.len() / 2);
    format!(
        "POST /a2a/mira HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nA2A-Version: 1.0\r\nAuthorization: Bearer good\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n",
        a.len(),
        b.len()
    )
}

#[tokio::test]
async fn chunked_body_is_bounded_by_the_read_limit_not_only_the_declaration() {
    // Guards the `Limited` body read in `server.rs`: a check on `Content-Length`
    // alone lets an undeclared (chunked) body of any size through.
    let over = start(
        ServerLimits {
            max_body_bytes: RPC_BODY.len() - 1,
            ..ServerLimits::default()
        },
        &["mira"],
    )
    .await;
    let r = send(&over, false, &chunked_rpc()).await;
    assert!(status(&r).contains("413"), "{r}");
    assert_eq!(Counters::get(&over.counters.body_too_large), 1);
    assert_eq!(Counters::get(&over.counters.rpc_requests), 0);
    assert!(over.calls.lock().unwrap().is_empty());

    // Exactly at the limit is accepted.
    let at = start(
        ServerLimits {
            max_body_bytes: RPC_BODY.len(),
            ..ServerLimits::default()
        },
        &["mira"],
    )
    .await;
    let r = send(&at, false, &chunked_rpc()).await;
    assert!(status(&r).contains("200"), "{r}");
    assert!(r.contains("TASK_STATE_COMPLETED"), "{r}");
    assert_eq!(Counters::get(&at.counters.body_too_large), 0);
}

#[tokio::test]
async fn per_peer_inflight_cap_refuses_the_next_request_and_only_counts_inflight() {
    // Guards the `inflight` map check in `server.rs`: with that check removed the
    // third request reaches the backend (no 429, `inflight_refused` stays 0). The
    // rate bucket is far larger than the traffic, so `rate_limited` stays 0 and the
    // refusal cannot be a rate refusal.
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let fx = Arc::new(
        start_gated(
            ServerLimits {
                per_peer_inflight: 2,
                peer_rate_per_sec: 1_000,
                peer_burst: 1_000,
                ..ServerLimits::default()
            },
            &["mira"],
            Some(gate.clone()),
        )
        .await,
    );
    let held: Vec<_> = (0..2)
        .map(|_| {
            let fx = fx.clone();
            tokio::spawn(async move { send(&fx, false, &rpc(Some("Bearer good"))).await })
        })
        .collect();
    // Liveness bound only: wait until both requests are inside the backend.
    for _ in 0..1_000 {
        if fx.calls.lock().unwrap().len() == 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(fx.calls.lock().unwrap().len(), 2, "both requests held open");

    // Guards a removed cap: the third request would reach the gated backend and wait for a
    // permit that is only added below, so it is bounded and fails the assertion, not hangs.
    let refused = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        send(&fx, false, &rpc(Some("Bearer good"))),
    )
    .await
    .expect("the third request was not refused: the per-peer in-flight cap is gone");
    assert!(status(&refused).contains("429"), "{refused}");
    let lower = refused.to_ascii_lowercase();
    assert!(lower.contains("retry-after: 1"), "{refused}");
    assert!(refused.contains("-31002"), "{refused}");
    assert_eq!(Counters::get(&fx.counters.inflight_refused), 1);
    assert_eq!(Counters::get(&fx.counters.rate_limited), 0);
    assert_eq!(
        fx.calls.lock().unwrap().len(),
        2,
        "refused before the backend"
    );

    // Two permits for the held requests, one for the follow-up below.
    gate.add_permits(3);
    for h in held {
        let r = h.await.unwrap();
        assert!(status(&r).contains("200"), "{r}");
    }
    // Releasing does not move the counter, and the slots are free again.
    let again = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        send(&fx, false, &rpc(Some("Bearer good"))),
    )
    .await
    .expect("the follow-up request never answered");
    assert!(status(&again).contains("200"), "{again}");
    assert_eq!(Counters::get(&fx.counters.inflight_refused), 1);
    assert_eq!(Counters::get(&fx.counters.rate_limited), 0);
}
