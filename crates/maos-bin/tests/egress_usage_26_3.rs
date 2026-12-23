#![cfg(all(unix, feature = "network"))]
#![forbid(unsafe_code)]

//! Story 26.3 (AC1, R3/FR73) — Worker egress usage metering through the production wiring: the real
//! `EgressHandle`, per-Worker proxies, daemon credential injection and Transparency Log, a hermetic
//! loopback provider, and the real `maosctl audit cost-reconcile` reader. No Worker CLI, paid
//! provider or substrate is needed, so these run everywhere; the live-Worker leg is a residual.
//!
//! Round-1 plants (NOT applied here — one batch against a green baseline, restore by hash):
//! * **P1 (model)** `egress_usage.rs`, `WorkerMeter::record`: `UNAVAILABLE_MODEL.to_owned()` → a
//!   reply-style model literal. Red: `two_workers_are_each_charged_their_own_reply_once`.
//! * **P2 (completion)** `Reader::complete`, Anthropic arm: drop the `delta`/`stopped` evidence.
//!   Red: `incomplete_or_cross_schema_usage_never_becomes_known`.
//! * **P3 (schema)** `Usage::pair`: chat reads `input_tokens`/`output_tokens`. Red: the same two.
//! * **P4 (latch)** `maos-egress` `proxy.rs`, `Shared::fail`: drop the `stop` store. Red:
//!   `a_journal_failure_stops_the_same_worker_dispatching_again` (`maos-egress/tests/usage_26_3.rs`).
//! * **P5 (residue)** `maos-cli` `build_cost_report`: remainder to the last row. Red:
//!   `cost_report_rounding_residue_never_lands_on_an_unknown_only_group`.
//! * **P6 (parse)** `Reader::parse`: also build a `serde_json::Value`. Red: `egress_usage_parse_26_3`.
//! * **P7 (padding)** `Reader::chunk`: stop counting leading whitespace. Red: the case-78 padding
//!   in `incomplete_or_cross_schema_usage_never_becomes_known`.
//! * **P8 (endpoint)** `WorkerMeter::begin`: take the first configured kind, not the destination's.
//!   Red: `only_a_configured_provider_endpoint_and_its_routes_are_metered`.
//! * **P9 (leak)** `maos-cli` `build_cost_report`: quote the decode error. Red:
//!   `cost_report_malformed_frame_warning_never_quotes_the_frame`.

//!
//! Round-2 plants (NOT applied here; one batch, restored by hash):
//! * **R1** `ProviderKind::route`: drop Anthropic `/v1/chat/completions`. Red:
//!   `anthropic_chat_completions_is_metered_as_anthropic_spend`.
//! * **R2** `Reader::parse`: `message_stop` unconditional and the post-terminal gate off. Red:
//!   `contradictory_event_evidence_is_invalid_never_a_pairing`.
//! * **R3** `Kind::named`: `error` is `Other`. Red: the same test (cases 106/107).
//! * **R4** `Reader::parse`: post-terminal gate off. Red: the same test (case 104).
//! * **R5** `maos-egress` `proxy.rs`: arm the observer after `send`. Red:
//!   `a_write_that_fails_mid_send_is_still_one_outcome` (`maos-egress/tests/usage_26_3.rs`).
//! * **R6** `WorkerMeter::record`: never set `unpriced`. Red:
//!   `two_workers_are_each_charged_their_own_reply_once`.
//! * **R7** `build_cost_report`: ignore the frame's `unpriced` marker. Red:
//!   `cost_report_marks_unpriced_attempts_instead_of_a_zero_cost`.
//!
//! Round-3 plant (NOT applied here; mutate, red, restore by hash):
//! * **S1** `WorkerMeter::begin`: return `None` for an unlisted route. Red:
//!   `an_unlisted_post_on_a_bound_provider_is_a_typed_unknown_never_dropped`.

use maos_bin::{egress::EgressHandle, egress_usage::ProviderKind};
use maos_domain::cost::{UsageFrame, UsageUnknownReason};
use maos_egress::Credential;
use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind, TransparencyLogAdapter};
use std::{
    io::{Read, Write},
    net::TcpListener,
    os::unix::net::UnixStream,
    path::PathBuf,
    process::Command,
    sync::Arc,
    thread::{self, JoinHandle},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

const VENDOR_KEY: &str = "SYNTHETIC-VENDOR-KEY";
const REPLY_TEXT: &str = "CANARY-REPLY-TEXT";
const OTHER_HOST: &str = "other.example:443";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// One scripted reply: status line text, extra head lines, body fragments, and bytes promised but
/// never sent (a reply cut short).
struct Reply {
    status: &'static str,
    head: &'static str,
    fragments: Vec<Vec<u8>>,
    shortfall: usize,
}

impl Reply {
    fn ok(body: &str, fragment: usize) -> Self {
        Self {
            status: "200 OK",
            head: "",
            fragments: body
                .as_bytes()
                .chunks(fragment)
                .map(<[u8]>::to_vec)
                .collect(),
            shortfall: 0,
        }
    }
}

/// A loopback provider that serves `replies` to consecutive requests, asserts each carries the
/// daemon's credential (never the Worker's bearer) and returns how many requests it served.
fn provider(replies: Vec<Reply>, bearer: Option<String>) -> (String, JoinHandle<usize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let authority = listener.local_addr().unwrap().to_string();
    let served = thread::spawn(move || {
        let mut served = 0;
        for reply in replies {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                socket.read_exact(&mut byte).unwrap();
                head.push(byte[0]);
            }
            let text = String::from_utf8(head).unwrap();
            assert!(
                text.contains(&format!("Bearer {VENDOR_KEY}")),
                "daemon credential injected"
            );
            if let Some(bearer) = &bearer {
                assert!(
                    !text.contains(bearer.as_str()),
                    "the Worker bearer never reaches the provider"
                );
            }
            let length: usize = text
                .to_ascii_lowercase()
                .lines()
                .find_map(|line| {
                    line.strip_prefix("content-length: ")
                        .map(|v| v.trim().parse().unwrap())
                })
                .unwrap_or(0);
            socket.read_exact(&mut vec![0; length]).unwrap();
            let total: usize =
                reply.fragments.iter().map(Vec::len).sum::<usize>() + reply.shortfall;
            write!(
                socket,
                "HTTP/1.1 {}\r\nContent-Length: {total}\r\nConnection: close\r\n{}\r\n",
                reply.status, reply.head
            )
            .unwrap();
            for fragment in &reply.fragments {
                socket.write_all(fragment).unwrap();
                socket.flush().unwrap();
                thread::sleep(Duration::from_millis(2));
            }
            served += 1;
        }
        served
    });
    (authority, served)
}

struct World {
    home: tempfile::TempDir,
    log: Arc<TransparencyLogAdapter>,
    handle: EgressHandle,
    cancel: CancellationToken,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl World {
    fn start() -> Self {
        let home = tempfile::tempdir().unwrap();
        let db = home.path().join("xdg/maos/audit/transparency.sqlite");
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        let log = Arc::new(TransparencyLogAdapter::open(&db, 0x26_3).unwrap());
        let cancel = CancellationToken::new();
        let (handle, task) = EgressHandle::start(
            home.path().join("run"),
            Arc::clone(&log),
            cancel.clone(),
            maos_bin::egress::worker_outbound_over(
                maos_domain::outbound::OutboundPolicy::strict().allow_loopback_http(),
                &maos_domain::outbound_declaration::Declarations::default(),
            ),
        )
        .unwrap();
        Self {
            home,
            log,
            handle,
            cancel,
            task,
        }
    }

    /// Configure `authority` as a provider endpoint, the way the daemon's configuration does.
    fn bind(&self, authority: &str, kind: ProviderKind) {
        self.handle
            .bind_provider(authority.to_owned().try_into().unwrap(), kind);
    }

    /// One Worker, one POST (or `method`) to `route` on `authority`, a provider endpoint of the
    /// kind that serves `route`; returns what the Worker read.
    fn attempt(&self, pid: u32, authority: &str, method: &str, route: &str) -> Vec<u8> {
        let kind = if route.starts_with("/v1/messages") {
            ProviderKind::Anthropic
        } else {
            ProviderKind::OpenAi
        };
        self.attempt_as(pid, authority, kind, method, route)
    }

    fn attempt_as(
        &self,
        pid: u32,
        authority: &str,
        kind: ProviderKind,
        method: &str,
        route: &str,
    ) -> Vec<u8> {
        self.bind(authority, kind);
        let allowed = authority.to_owned().try_into().unwrap();
        let mut lease = self
            .handle
            .spawn(
                pid,
                &format!("worker-{pid}"),
                std::slice::from_ref(&allowed),
                std::slice::from_ref(&allowed),
                Credential::Bearer(VENDOR_KEY.into()),
                Duration::from_secs(60),
                Some(format!("topology:{pid}")),
                Vec::new(),
                None,
            )
            .unwrap();
        let out = self.call(&lease, authority, method, route);
        lease.finish(true).unwrap();
        out
    }

    fn call(
        &self,
        lease: &maos_bin::egress::WorkerEgress,
        authority: &str,
        method: &str,
        route: &str,
    ) -> Vec<u8> {
        let mut socket = UnixStream::connect(lease.socket_path()).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        write!(
            socket,
            "{method} /{authority}{route} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: 2\r\n\r\n{{}}",
            lease.bearer()
        )
        .unwrap();
        let mut out = Vec::new();
        let _ = socket.read_to_end(&mut out);
        out
    }

    fn cost_frames(&self, pid: u32) -> Vec<UsageFrame> {
        self.log
            .query_frames(FrameFilter {
                spirit_pid: Some(pid),
                kind: Some(FrameKind::CostAttribution),
                ..Default::default()
            })
            .unwrap()
            .iter()
            .map(|row| {
                assert_eq!(row.spirit_pid, pid, "the envelope names the Worker");
                let frame: UsageFrame = serde_json::from_slice(&row.payload_redacted).unwrap();
                assert_eq!(
                    frame.body.payload.spirit_pid, pid,
                    "the payload names the same Worker"
                );
                frame
            })
            .collect()
    }

    fn all_payloads(&self) -> Vec<Vec<u8>> {
        self.log
            .query_frames(FrameFilter::default())
            .unwrap()
            .into_iter()
            .map(|row| row.payload_redacted)
            .collect()
    }

    fn report(&self) -> (serde_json::Value, String) {
        let maosctl = PathBuf::from(env!("CARGO_BIN_EXE_maos")).with_file_name("maosctl");
        assert!(
            maosctl.is_file(),
            "build maosctl first: {}",
            maosctl.display()
        );
        let output = Command::new(maosctl)
            .args(["audit", "cost-reconcile", "--month"])
            .arg(this_month())
            .args(["--format", "ndjson", "--pricing"])
            .arg(root().join("xtask/provider-pricing.toml"))
            .current_dir(root())
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.home.path())
            .env("XDG_DATA_HOME", self.home.path().join("xdg"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = String::from_utf8(output.stdout).unwrap();
        (
            serde_json::from_str(text.lines().next().unwrap()).unwrap(),
            text,
        )
    }

    async fn stop(self) {
        self.cancel.cancel();
        self.task.await.unwrap().unwrap();
    }
}

fn this_month() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        / 86_400;
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}")
}

fn row<'a>(report: &'a serde_json::Value, pid: u32) -> &'a serde_json::Value {
    let rows: Vec<_> = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["spirit_pid"] == pid)
        .collect();
    assert_eq!(rows.len(), 1, "one report row for pid {pid}: {report}");
    rows[0]
}

fn unknown_of(frames: &[UsageFrame]) -> Vec<Option<UsageUnknownReason>> {
    frames.iter().map(|frame| frame.usage_unknown).collect()
}

const ANTHROPIC_SSE: &str = concat!(
    "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"m\",\"model\":\"claude-test-1\",\"usage\":{\"input_tokens\":11,\"output_tokens\":1}}}\n\n",
    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"text\":\"CANARY-REPLY-TEXT\"}}\n\n",
    "event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":29}}\n\n",
    "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
);
const RESPONSES_SSE: &str = concat!(
    "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{\"model\":\"gpt-test\",\"usage\":null}}\n\n",
    "data: {\"type\":\"response.output_text.delta\",\"delta\":\"CANARY-REPLY-TEXT\"}\n\n",
    "data: {\"type\":\"response.completed\",\"response\":{\"model\":\"gpt-test\",\"usage\":{\"input_tokens\":400,\"output_tokens\":130,\"output_tokens_details\":{\"reasoning_tokens\":60}}}}\n\n",
);
const CHAT_ZERO: &str =
    "{\"model\":\"sk-not-a-model\",\"usage\":{\"prompt_tokens\":0,\"completion_tokens\":0}}";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_workers_are_each_charged_their_own_reply_once() {
    let world = World::start();
    let baseline = world.all_payloads().len();
    // Distinct counts and fragment sizes that split JSON tokens and SSE lines mid-way.
    let (a, a_served) = provider(vec![Reply::ok(ANTHROPIC_SSE, 7)], None);
    let (b, b_served) = provider(vec![Reply::ok(RESPONSES_SSE, 13)], None);
    let (c, c_served) = provider(vec![Reply::ok(CHAT_ZERO, 5)], None);
    let read_a = world.attempt(41, &a, "POST", "/v1/messages");
    let read_b = world.attempt(42, &b, "POST", "/v1/responses");
    let read_c = world.attempt(43, &c, "POST", "/v1/chat/completions");
    // Forwarding is intact: each Worker reads its own full reply.
    assert!(String::from_utf8_lossy(&read_a).ends_with(ANTHROPIC_SSE));
    assert!(String::from_utf8_lossy(&read_b).ends_with(RESPONSES_SSE));
    assert!(String::from_utf8_lossy(&read_c).ends_with(CHAT_ZERO));
    assert_eq!(
        (
            a_served.join().unwrap(),
            b_served.join().unwrap(),
            c_served.join().unwrap()
        ),
        (1, 1, 1)
    );

    let expected = [
        (41, 11, 29, "unavailable"),
        (42, 400, 130, "unavailable"),
        (43, 0, 0, "unavailable"),
    ];
    for (pid, input, output, model) in expected {
        let frames = world.cost_frames(pid);
        assert_eq!(frames.len(), 1, "exactly one outcome for pid {pid}");
        let frame = &frames[0];
        assert_eq!(
            frame.usage_unknown, None,
            "readable usage is not marked unknown"
        );
        let dims = &frame.body.payload.dimensions;
        assert_eq!(
            (
                dims[&maos_domain::cost::CostDimension::TokensIn],
                dims[&maos_domain::cost::CostDimension::TokensOut]
            ),
            (input, output),
            "pid {pid}"
        );
        // The reply's own model text (claude-test-1, gpt-test) is provider-controlled: never kept.
        assert_eq!(frame.body.payload.model, model, "pid {pid}");
        assert_eq!(frame.unpriced, pid != 43, "pid {pid}");
        assert_eq!(
            frame.body.task_ref.as_deref(),
            Some(format!("topology:{pid}").as_str())
        );
    }
    // Nothing else was journaled by metering: no ledger or budget row, no second charge.
    assert_eq!(world.all_payloads().len(), baseline + 3);

    let (report, text) = world.report();
    assert!(
        report["note"].as_str().unwrap().contains("priced-only"),
        "the totals say what they cover: {text}"
    );
    for (pid, input, output, _) in expected {
        let row = row(&report, pid);
        assert_eq!(
            (row["tokens_in"].as_i64(), row["tokens_out"].as_i64()),
            (Some(input), Some(output))
        );
        assert_eq!(
            row["usage_unknown"], 0,
            "a known zero (pid 43) is not unknown"
        );
        // No model is bound to a Worker, so positive tokens are UNPRICED, never a zero cost; a
        // known zero (pid 43) has nothing to price.
        assert_eq!(
            row["unpriced"],
            u32::from(pid != 43),
            "pid {pid}: unpriced is distinct from a zero cost"
        );
        assert_eq!(
            row["principal"], "host-unallocated",
            "no principal is invented for a Worker"
        );
        assert_eq!(row["task"], format!("topology:{pid}"));
    }
    assert!(
        report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w.as_str().unwrap().starts_with("unpriced")),
        "{report}"
    );
    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unreadable_usage_is_a_visible_unknown_never_zero_or_missing() {
    let world = World::start();
    let mut big = String::from("{\"pad\":\"");
    big.push_str(&"a".repeat(maos_bin::egress_usage::MAX_BUFFERED + 1024));
    big.push_str("\"}");
    let cases: Vec<(u32, Reply, UsageUnknownReason)> = vec![
        (
            51,
            Reply::ok(&format!("{{\"content\":\"{REPLY_TEXT}\"}}"), 9),
            UsageUnknownReason::Missing,
        ),
        (
            52,
            Reply::ok("{\"usage\":{\"input_tokens\":-3,\"output_tokens\":5}}", 9),
            UsageUnknownReason::Invalid,
        ),
        (
            53,
            Reply {
                shortfall: 500,
                ..Reply::ok("{\"usage\":{\"input_tokens\":1,", 9)
            },
            UsageUnknownReason::Interrupted,
        ),
        (
            54,
            Reply {
                head: "Content-Encoding: gzip\r\n",
                ..Reply::ok("\u{1}\u{2}\u{3}", 3)
            },
            UsageUnknownReason::Unsupported,
        ),
        (
            55,
            Reply {
                status: "500 Internal Server Error",
                ..Reply::ok("", 1)
            },
            UsageUnknownReason::NotDelivered,
        ),
        (56, Reply::ok(&big, 65_536), UsageUnknownReason::Oversize),
        (
            57,
            Reply::ok(
                "{\"usage\":{\"input_tokens\":4294967296,\"output_tokens\":5}}",
                9,
            ),
            UsageUnknownReason::Invalid,
        ),
    ];
    for (pid, reply, reason) in cases {
        let (authority, served) = provider(vec![reply], None);
        let _ = world.attempt(pid, &authority, "POST", "/v1/messages");
        assert_eq!(
            served.join().unwrap(),
            1,
            "one provider request for pid {pid}, none to repair accounting"
        );
        let frames = world.cost_frames(pid);
        assert_eq!(unknown_of(&frames), [Some(reason)], "pid {pid}");
        assert!(
            frames[0].body.payload.dimensions.is_empty(),
            "no invented spend for pid {pid}"
        );
    }
    // Not metered: a refusal before dispatch, a health GET and a non-inference POST.
    let (authority, served) = provider(vec![Reply::ok("{}", 2), Reply::ok("{}", 2)], None);
    world.bind(&authority, ProviderKind::Anthropic);
    let allowed = authority.clone().try_into().unwrap();
    let mut lease = world
        .handle
        .spawn(
            58,
            "worker-58",
            std::slice::from_ref(&allowed),
            std::slice::from_ref(&allowed),
            Credential::Bearer(VENDOR_KEY.into()),
            Duration::from_secs(60),
            None,
            Vec::new(),
            None,
        )
        .unwrap();
    assert!(world
        .call(&lease, OTHER_HOST, "POST", "/v1/messages")
        .starts_with(b"HTTP/1.1 403"));
    world.call(&lease, &authority, "GET", "/v1/models");
    world.call(&lease, &authority, "POST", "/v1/messages/count_tokens");
    assert_eq!(served.join().unwrap(), 2);
    lease.finish(true).unwrap();
    assert!(
        world.cost_frames(58).is_empty(),
        "no charge, known or unknown, for unmetered requests"
    );
    assert_eq!(
        world
            .log
            .query_frames(FrameFilter {
                spirit_pid: Some(58),
                kind: Some(FrameKind::SandboxBlock),
                ..Default::default()
            })
            .unwrap()
            .len(),
        1,
        "the refusal is journaled as before"
    );

    let (report, _) = world.report();
    for pid in 51..=57u32 {
        let row = row(&report, pid);
        assert_eq!(
            row["usage_unknown"], 1,
            "pid {pid} is visibly unknown, not dropped"
        );
        assert_eq!(
            (
                row["tokens_in"].as_i64(),
                row["tokens_out"].as_i64(),
                row["cost_micro"].as_u64()
            ),
            (Some(0), Some(0), Some(0))
        );
    }
    assert!(
        report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w.as_str().unwrap().starts_with("unpriced")),
        "{report}"
    );
    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_credential_or_reply_text_reaches_a_row() {
    let world = World::start();
    let mut bearers = Vec::new();
    for (pid, reply, route) in [
        (
            61u32,
            Reply::ok(ANTHROPIC_SSE, 11),
            "/v1/messages?key=SYNTHETIC-QUERY-KEY",
        ),
        (62, Reply::ok(CHAT_ZERO, 11), "/v1/chat/completions"),
        (
            63,
            Reply::ok(&format!("{{\"content\":\"{REPLY_TEXT}\"}}"), 11),
            "/v1/messages",
        ),
    ] {
        let (authority, served) = provider(vec![reply], None);
        world.bind(
            &authority,
            if route.starts_with("/v1/messages") {
                ProviderKind::Anthropic
            } else {
                ProviderKind::OpenAi
            },
        );
        let allowed = authority.clone().try_into().unwrap();
        let mut lease = world
            .handle
            .spawn(
                pid,
                &format!("worker-{pid}"),
                std::slice::from_ref(&allowed),
                std::slice::from_ref(&allowed),
                Credential::Bearer(VENDOR_KEY.into()),
                Duration::from_secs(60),
                None,
                Vec::new(),
                None,
            )
            .unwrap();
        bearers.push(lease.bearer().to_owned());
        world.call(&lease, &authority, "POST", route);
        served.join().unwrap();
        lease.finish(true).unwrap();
    }
    let (_, report_text) = world.report();
    let mut haystacks = world.all_payloads();
    haystacks.push(report_text.into_bytes());
    let mut sentinels = vec![
        VENDOR_KEY.to_owned(),
        REPLY_TEXT.to_owned(),
        "sk-not-a-model".to_owned(),
        "SYNTHETIC-QUERY-KEY".to_owned(),
    ];
    sentinels.extend(bearers);
    for haystack in &haystacks {
        let text = String::from_utf8_lossy(haystack);
        for sentinel in &sentinels {
            assert!(
                !text.contains(sentinel.as_str()),
                "{sentinel} reached a row or the report"
            );
        }
    }
    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn incomplete_or_cross_schema_usage_never_becomes_known() {
    let world = World::start();
    let start = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":11,\"output_tokens\":1}}}\n\n";
    let delta = "event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":29}}\n\n";
    let mut padded = " ".repeat(maos_bin::egress_usage::MAX_BUFFERED + 16);
    padded.push_str("{\"usage\":{\"input_tokens\":1,\"output_tokens\":2}}");
    let cases: Vec<(u32, &str, String, UsageUnknownReason)> = vec![
        // A clean EOF straight after message_start carries provisional counts, not a final one.
        (
            71,
            "/v1/messages",
            start.to_owned(),
            UsageUnknownReason::Missing,
        ),
        (
            72,
            "/v1/messages",
            format!("{start}{delta}"),
            UsageUnknownReason::Missing,
        ),
        (
            73,
            "/v1/messages",
            format!("{start}event: error\ndata: {{\"type\":\"error\"}}\n\n{delta}event: message_stop\ndata: {{\"type\":\"message_stop\"}}\n\n"),
            UsageUnknownReason::Invalid,
        ),
        // Counts from two scopes of a chat reply do not complete each other.
        (
            74,
            "/v1/chat/completions",
            "{\"usage\":{\"prompt_tokens\":5},\"response\":{\"usage\":{\"output_tokens\":7}}}"
                .to_owned(),
            UsageUnknownReason::Missing,
        ),
        // The other family's key names are not this route's schema.
        (
            75,
            "/v1/chat/completions",
            "{\"usage\":{\"input_tokens\":5,\"output_tokens\":7}}".to_owned(),
            UsageUnknownReason::Missing,
        ),
        (
            76,
            "/v1/responses",
            "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{\"usage\":null}}\n\n"
                .to_owned(),
            UsageUnknownReason::Missing,
        ),
        // A chat stream is complete only at its terminator.
        (
            77,
            "/v1/chat/completions",
            "data: {\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":7}}\n\n".to_owned(),
            UsageUnknownReason::Missing,
        ),
        // Padding past the cap is oversize however the reply is fragmented.
        (
            78,
            "/v1/messages",
            padded,
            UsageUnknownReason::Oversize,
        ),
    ];
    for (pid, route, body, reason) in cases {
        let (authority, served) = provider(vec![Reply::ok(&body, 65_536)], None);
        let _ = world.attempt(pid, &authority, "POST", route);
        assert_eq!(served.join().unwrap(), 1, "pid {pid}");
        let frames = world.cost_frames(pid);
        assert_eq!(unknown_of(&frames), [Some(reason)], "pid {pid}");
        assert!(frames[0].body.payload.dimensions.is_empty(), "pid {pid}");
    }
    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_configured_provider_endpoint_and_its_routes_are_metered() {
    let world = World::start();
    let body = "{\"usage\":{\"input_tokens\":3,\"output_tokens\":4}}";
    // (pid, kind the daemon configured for the host, route requested)
    let cases = [
        (81u32, None, "/v1/messages"),
        (
            83,
            Some(ProviderKind::Anthropic),
            "/v1/messages/count_tokens",
        ),
    ];
    for (pid, kind, route) in cases {
        let (authority, served) = provider(vec![Reply::ok(body, 64)], None);
        if let Some(kind) = kind {
            world.bind(&authority, kind);
        }
        let allowed = authority.clone().try_into().unwrap();
        let mut lease = world
            .handle
            .spawn(
                pid,
                "worker",
                std::slice::from_ref(&allowed),
                std::slice::from_ref(&allowed),
                Credential::Bearer(VENDOR_KEY.into()),
                Duration::from_secs(60),
                None,
                Vec::new(),
                None,
            )
            .unwrap();
        world.call(&lease, &authority, "POST", route);
        assert_eq!(served.join().unwrap(), 1);
        lease.finish(true).unwrap();
        assert!(
            world.cost_frames(pid).is_empty(),
            "pid {pid}: not a provider endpoint serving this route"
        );
    }
    world.stop().await;
}

/// Round 3: a bound provider's POST outside the exact route list may be paid; it is attributed
/// as a typed unknown with no cost, never silently unmetered.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unlisted_post_on_a_bound_provider_is_a_typed_unknown_never_dropped() {
    let world = World::start();
    let cases = [
        (101u32, ProviderKind::OpenAi, "/v1/completions"),
        (102, ProviderKind::OpenAi, "/v1/messages"),
        // Token counting is exempt only on the Anthropic family.
        (103, ProviderKind::OpenAi, "/v1/messages/count_tokens"),
    ];
    for (pid, kind, route) in cases {
        let (authority, served) = provider(vec![Reply::ok("{\"ok\":true}", 64)], None);
        world.attempt_as(pid, &authority, kind, "POST", route);
        assert_eq!(served.join().unwrap(), 1, "pid {pid}");
        let frames = world.cost_frames(pid);
        assert_eq!(
            unknown_of(&frames),
            [Some(UsageUnknownReason::RouteUnmetered)],
            "pid {pid}"
        );
        assert!(frames[0].body.payload.dimensions.is_empty(), "pid {pid}");
        assert!(!frames[0].unpriced, "pid {pid}");
        assert_eq!(
            frames[0].body.task_ref.as_deref(),
            Some(format!("topology:{pid}").as_str())
        );
    }
    let (report, _) = world.report();
    assert_eq!(row(&report, 101)["usage_unknown"], 1, "{report}");
    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn anthropic_chat_completions_is_metered_as_anthropic_spend() {
    let world = World::start();
    let (authority, served) = provider(
        vec![Reply::ok(
            "{\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":4}}",
            8,
        )],
        None,
    );
    world.attempt_as(
        91,
        &authority,
        ProviderKind::Anthropic,
        "POST",
        "/v1/chat/completions",
    );
    assert_eq!(served.join().unwrap(), 1);
    let frames = world.cost_frames(91);
    assert_eq!(frames.len(), 1, "the paid route is never unmetered");
    assert_eq!(frames[0].usage_unknown, None);
    assert_eq!(frames[0].body.payload.provider, "anthropic");
    let dims = &frames[0].body.payload.dimensions;
    assert_eq!(
        (
            dims[&maos_domain::cost::CostDimension::TokensIn],
            dims[&maos_domain::cost::CostDimension::TokensOut]
        ),
        (9, 4)
    );
    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn contradictory_event_evidence_is_invalid_never_a_pairing() {
    let world = World::start();
    let start = |input: u32| {
        format!("event: message_start\ndata: {{\"type\":\"message_start\",\"message\":{{\"usage\":{{\"input_tokens\":{input},\"output_tokens\":1}}}}}}\n\n")
    };
    let delta = |output: u32| {
        format!("event: message_delta\ndata: {{\"type\":\"message_delta\",\"usage\":{{\"output_tokens\":{output}}}}}\n\n")
    };
    let stop = "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
    let completed = |input: u32| {
        format!("event: response.completed\ndata: {{\"type\":\"response.completed\",\"response\":{{\"usage\":{{\"input_tokens\":{input},\"output_tokens\":2}}}}}}\n\n")
    };
    let cases: Vec<(u32, &str, String)> = vec![
        // An early stop does not validate counts that arrive after it.
        (
            101,
            "/v1/messages",
            format!("{}{stop}{}", start(5), delta(7)),
        ),
        // A second start does not pair one message's input with another's output.
        (
            102,
            "/v1/messages",
            format!("{}{}{}{stop}", start(5), start(6), delta(7)),
        ),
        // A delta before any start, and events after the stop.
        (
            103,
            "/v1/messages",
            format!("{}{}{stop}", delta(7), start(5)),
        ),
        (
            104,
            "/v1/messages",
            format!("{}{}{stop}{}", start(5), delta(7), delta(8)),
        ),
        // A second Responses completion does not overwrite the first.
        (
            105,
            "/v1/responses",
            format!("{}{}", completed(5), completed(6)),
        ),
        // An error event after otherwise complete usage invalidates, whatever its data says.
        (
            106,
            "/v1/messages",
            format!(
                "{}{}{stop}event: error\ndata: {{\"message\":\"overloaded\"}}\n\n",
                start(5),
                delta(7)
            ),
        ),
        (
            107,
            "/v1/responses",
            format!("{}event: error\ndata: {{}}\n\n", completed(5)),
        ),
        // A recognized event name must agree with its data.
        (
            108,
            "/v1/messages",
            format!(
                "{}{}event: message_stop\ndata: {{\"type\":\"message_delta\"}}\n\n",
                start(5),
                delta(7)
            ),
        ),
        // The start is the input's evidence: a delta that supplies both counts does not repair a
        // start without an input count (zero included).
        (
            110,
            "/v1/messages",
            format!(
                "event: message_start\ndata: {{\"type\":\"message_start\",\"message\":{{}}}}\n\n{}{stop}",
                "event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"input_tokens\":0,\"output_tokens\":0}}\n\n"
            ),
        ),
        (
            111,
            "/v1/messages",
            format!(
                "event: message_start\ndata: {{\"type\":\"message_start\",\"message\":{{\"usage\":{{\"output_tokens\":1}}}}}}\n\n{}{stop}",
                "event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"input_tokens\":5,\"output_tokens\":7}}\n\n"
            ),
        ),
        // A completion whose event NAME follows its data and contradicts it is judged whole.
        (
            112,
            "/v1/responses",
            "data: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":5,\"output_tokens\":2}}}\nevent: message_delta\n\n".to_owned(),
        ),
        // A terminator inside a named event is contradictory.
        (
            113,
            "/v1/chat/completions",
            "data: {\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":7}}\n\nevent: message_stop\ndata: [DONE]\n\n".to_owned(),
        ),
    ];
    for (pid, route, body) in cases {
        let (authority, served) = provider(vec![Reply::ok(&body, 13)], None);
        let _ = world.attempt(pid, &authority, "POST", route);
        assert_eq!(served.join().unwrap(), 1, "pid {pid}");
        let frames = world.cost_frames(pid);
        assert_eq!(
            unknown_of(&frames),
            [Some(UsageUnknownReason::Invalid)],
            "pid {pid}"
        );
        assert!(frames[0].body.payload.dimensions.is_empty(), "pid {pid}");
    }
    // The ordered stream is still read.
    let (authority, served) = provider(
        vec![Reply::ok(
            &format!("{}{}{}{stop}", start(5), delta(6), delta(7)),
            13,
        )],
        None,
    );
    let _ = world.attempt(109, &authority, "POST", "/v1/messages");
    served.join().unwrap();
    let frames = world.cost_frames(109);
    assert_eq!(frames[0].usage_unknown, None, "{frames:?}");
    assert_eq!(
        frames[0].body.payload.dimensions[&maos_domain::cost::CostDimension::TokensOut],
        7,
        "the latest cumulative count wins"
    );
    world.stop().await;
}
