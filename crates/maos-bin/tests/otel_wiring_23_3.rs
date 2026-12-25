//! Story 23.3 — the OTLP exporter as an operator-configured feature of the real `maos serve`
//! process. Every case spawns the actual `maos` binary against a private temporary Host
//! (`HOME`/`MAOS_HOME` under a scratch directory):
//!
//! * no `MAOS_OTLP_ENDPOINT`: the Host runs and writes no `otel-cursor.v1.*` file;
//! * a malformed or link-local endpoint: exit 78 with the typed `otlp_endpoint_refused` code and
//!   nothing of the operator's value (a canary) in stderr;
//! * a literal-loopback `http://127.0.0.1:<port>` collector: the Host runs and, after a real
//!   directed task (`maosctl ask` to an installed signed probe — no inserted audit rows), the
//!   collector receives `POST /v1/traces` carrying the *durable projection* (the scope marked
//!   `maos.semconv.genai` and the task's `invoke_agent` span), which is how it is told apart from
//!   the best-effort live-sink scope; the cursor file is then written beside the audit store;
//! * the same endpoint in a build without `online-adapters` is refused with the typed
//!   `otlp_endpoint_unsupported_build` code (mutually cfg-gated with the cases above).
//! * crash safety (`wasm-host`): a daemon SIGKILLed while the collector holds its batch's
//!   acknowledgement re-sends identical span ids and timestamps from the same listener port
//!   after restart, and once the cursor file acknowledges the task it is never sent again; a
//!   real sealed Transparency Log segment expired before export is an audited `otel.gap`.
//! * the export loop's hold-or-park decision (`wasm-host`): a collector answering 500 is asked
//!   again and the held batch is taken once it recovers; a batch refused for good (400) is
//!   parked with a journaled `otel.batch.parked` row (`http_400`), never re-sent, and a later
//!   task is still exported and acknowledged past it.
//!
//! Limit: the probe answers without inference, so no `chat` span exists in the emitted batch; the
//! fixture asserts the task span and the projection scope, not provider-call coverage.
#![cfg(all(target_os = "linux", feature = "network"))]
#![forbid(unsafe_code)]

#[path = "../../../tests/harness/registry_20_1.rs"]
mod support;

use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};
use support::{root, sibling, Scratch};

const WAIT: Duration = Duration::from_secs(90);
const CANARY: &str = "canary-23-3-7f1e";

fn text(output: &Output) -> String {
    format!(
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// A real `maos serve` over a private temporary home; the cast is the native class `nash`.
struct Host {
    scratch: Scratch,
    config: PathBuf,
}

impl Host {
    fn command(&self, program: &std::path::Path) -> Command {
        let mut command = self.scratch.command(program);
        command
            .env("MAOS_NOTIFY_DISABLE", "1")
            .env(
                "MAOS_OPERATOR_POLICY_FILE",
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/fixtures/operator-permit-all.cedar"
                ),
            )
            .env("MAOS_REGISTRY_URI", "")
            .env("MAOS_REGISTRY_YANK_POLL_INTERVAL_S", "300")
            .env("MAOS_YANK_POLICY", "warn")
            .env_remove("MAOS_INFERENCE_MODE")
            .env_remove("MAOS_LOOM_POSTGRES")
            .env_remove("MAOS_LOOM_HOME_TEAM")
            .env_remove("MAOS_CROSS_TEAM_SHARE_PEER")
            .env_remove("MAOS_AUDIT_KEY")
            .env_remove("MAOS_OTLP_ENDPOINT")
            .env_remove("MAOS_OTLP_BEARER")
            .env_remove("MAOS_OTLP_ALLOW_PRIVATE")
            .current_dir(root());
        // Nothing of the runner's own SDK environment may reach the daemon or the CLI: a test
        // that wants an `OTEL_*` variable sets it explicitly (`serve_full`).
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("OTEL_") {
                command.env_remove(key);
            }
        }
        command
    }

    fn native() -> Self {
        let scratch = Scratch::new();
        let init = scratch
            .command(std::path::Path::new(env!("CARGO_BIN_EXE_maos")))
            .args(["init", "--plain"])
            .output()
            .unwrap();
        assert!(init.status.success(), "init: {}", text(&init));
        let config = scratch.0.join("host.toml");
        std::fs::write(
            &config,
            format!(
                "[host]\ninference_mode = 'replay'\n\n[[host.spirits]]\nmanifest = '{}'\n",
                root().join("spirits/nash/manifest.toml").display()
            ),
        )
        .unwrap();
        Self { scratch, config }
    }

    fn serve(&self, endpoint: Option<&str>) -> Daemon {
        self.serve_with(endpoint, None)
    }

    fn serve_with(&self, endpoint: Option<&str>, bearer: Option<&str>) -> Daemon {
        self.serve_full(endpoint, bearer, &[])
    }

    /// `extra` is set on the daemon only, after the `OTEL_*` scrub of [`Host::command`].
    fn serve_full(
        &self,
        endpoint: Option<&str>,
        bearer: Option<&str>,
        extra: &[(&str, &str)],
    ) -> Daemon {
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.scratch.0.join("serve.stderr"))
            .unwrap();
        let mut command = self.command(std::path::Path::new(env!("CARGO_BIN_EXE_maos")));
        command
            .args(["serve", "--config"])
            .arg(&self.config)
            .env(
                "MAOS_REPLAY_CASSETTE",
                root().join("crates/maos-journey-test/cassettes/j-butler/on-idle-halt.json"),
            )
            .stdout(Stdio::null())
            .stderr(log);
        if let Some(endpoint) = endpoint {
            command.env("MAOS_OTLP_ENDPOINT", endpoint);
            // Plain http to a literal loopback collector needs a declaration (story 35.2); a
            // test that supplies its own `MAOS_OUTBOUND_PRIVATE` in `extra` decides for itself.
            if let Some(origin) = loopback_origin(endpoint) {
                command.env("MAOS_OUTBOUND_PRIVATE", format!("otlp={origin}"));
            }
        }
        if let Some(bearer) = bearer {
            command.env("MAOS_OTLP_BEARER", bearer);
        }
        for (key, value) in extra {
            command.env(key, value);
        }
        Daemon(command.spawn().expect("spawn maos serve"))
    }

    fn stderr(&self) -> String {
        std::fs::read_to_string(self.scratch.0.join("serve.stderr")).unwrap_or_default()
    }

    fn ctl(&self, args: &[&str]) -> Output {
        self.command(&sibling("maosctl"))
            .args(args)
            .output()
            .unwrap()
    }

    fn cursors(&self) -> Vec<String> {
        std::fs::read_dir(self.scratch.0.join("home/.maos/audit"))
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .filter(|name| name.starts_with("otel-cursor.v1."))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Polls `agents` until every wanted `id\tState` line is listed, or the child exits.
    fn await_agents(&self, child: &mut Child, want: &[&str]) {
        let until = Instant::now() + WAIT;
        loop {
            let out = self.ctl(&["agents"]);
            if out.status.success() {
                let lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(|line| {
                        let mut fields = line.split('\t');
                        format!(
                            "{}\t{}",
                            fields.next().unwrap_or_default(),
                            fields.nth(1).unwrap_or_default()
                        )
                    })
                    .collect();
                if want.iter().all(|line| lines.iter().any(|l| l == line)) {
                    return;
                }
            }
            if let Some(status) = child.try_wait().unwrap() {
                panic!("maos serve exited early: {status}\n{}", self.stderr());
            }
            assert!(Instant::now() < until, "never Running\n{}", self.stderr());
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Waits for a serve that must refuse at boot; its exit code.
    fn refused(&self, endpoint: &str) -> Option<i32> {
        let mut child = self.serve(Some(endpoint));
        let until = Instant::now() + WAIT;
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return status.code();
            }
            if Instant::now() >= until {
                let _ = child.kill();
                let _ = child.wait();
                panic!("serve did not refuse {endpoint:?}\n{}", self.stderr());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// `http://127.0.0.1:<port>` of an endpoint that is exactly that (optionally with a trailing `/`).
fn loopback_origin(endpoint: &str) -> Option<&str> {
    let origin = endpoint.strip_suffix('/').unwrap_or(endpoint);
    let port = origin.strip_prefix("http://127.0.0.1:")?;
    (!port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())).then_some(origin)
}

fn stop(child: &mut Child) {
    let _ = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status();
    let _ = child.wait();
}

/// A daemon that never outlives its test: `stop` ends it on the happy path, and a test that
/// fails before `stop` takes it down on drop instead of leaving it running with its runner.
struct Daemon(Child);

impl std::ops::Deref for Daemon {
    type Target = Child;

    fn deref(&self) -> &Child {
        &self.0
    }
}

impl std::ops::DerefMut for Daemon {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.0
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[test]
fn unset_endpoint_starts_without_collector_or_cursor() {
    let host = Host::native();
    let mut child = host.serve(None);
    // The exporter is installed (or not) before the cast starts, so once the cast is Running
    // its static boot line is either already in stderr or never will be.
    host.await_agents(&mut child, &["nash\tRunning"]);
    assert!(
        host.cursors().is_empty(),
        "no cursor without an endpoint: {:?}",
        host.cursors()
    );
    assert!(!host.stderr().contains("otlp"), "{}", host.stderr());
    assert!(
        !host.stderr().contains("maos: otlp exporter installed"),
        "{}",
        host.stderr()
    );
    assert_exporter_not_installed(&host, &child);
    stop(&mut child);
    assert!(host.cursors().is_empty());
}

/// The static name of the export worker thread (`otel_wiring::install`).
const EXPORT_THREAD: &str = "otel-export";

/// The thread names of process `pid` (`/proc/<pid>/task/*/comm`; Linux only, like the rest of
/// this file). A name is at most 15 bytes, which `otel-export` is within.
fn thread_names(pid: u32) -> Vec<String> {
    let names: Vec<String> = std::fs::read_dir(format!("/proc/{pid}/task"))
        .expect("the daemon's task directory")
        .flatten()
        .filter_map(|task| std::fs::read_to_string(task.path().join("comm")).ok())
        .map(|name| name.trim().to_owned())
        .collect();
    assert!(!names.is_empty(), "no thread of process {pid} is readable");
    names
}

/// Nothing in the daemon's stderr mentions the SDK environment (an `OTEL_*` variable, or an
/// environment-driven provider, detector or exporter).
fn assert_no_sdk_environment_provider(stderr: &str) {
    let lower = stderr.to_ascii_lowercase();
    for needle in [
        "otel_",
        "env resource",
        "envresource",
        "environment variable provider",
    ] {
        assert!(
            !lower.contains(needle),
            "the daemon's stderr mentions the SDK environment ({needle}): {stderr}"
        );
    }
}

/// No exporter, no cursor, no worker thread, no announcement: the oracle of "not configured".
fn assert_exporter_not_installed(host: &Host, child: &Child) {
    assert!(
        host.cursors().is_empty(),
        "no cursor without an endpoint: {:?}",
        host.cursors()
    );
    assert!(!host.stderr().contains("otlp"), "{}", host.stderr());
    assert_no_sdk_environment_provider(&host.stderr());
    let threads = thread_names(child.id());
    assert!(
        !threads.iter().any(|name| name == EXPORT_THREAD),
        "an `{EXPORT_THREAD}` thread exists without an endpoint: {threads:?}"
    );
}

/// AC6 / F5 at the daemon: `OTEL_EXPORTER_OTLP_ENDPOINT` and `OTEL_SERVICE_NAME` set with
/// `MAOS_OTLP_ENDPOINT` unset install nothing. The listener stands where the SDK variable
/// points: a daemon that honoured the SDK environment would connect to it, start the export
/// worker or write a cursor.
#[test]
fn sdk_environment_without_the_maos_endpoint_installs_nothing() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let host = Host::native();
    let mut child = host.serve_full(
        None,
        None,
        &[
            ("OTEL_EXPORTER_OTLP_ENDPOINT", url.as_str()),
            ("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT", url.as_str()),
            ("OTEL_SERVICE_NAME", "env-service-canary"),
        ],
    );
    host.await_agents(&mut child, &["nash\tRunning"]);
    assert_exporter_not_installed(&host, &child);
    stop(&mut child);
    assert!(host.cursors().is_empty());
    assert!(
        listener
            .accept()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock),
        "the daemon connected to the OTEL_EXPORTER_OTLP_ENDPOINT listener"
    );
}

/// F20: `MAOS_OTLP_ENDPOINT` set but empty or only whitespace is unset, not a refused endpoint:
/// the Host runs and installs nothing. A daemon that parsed the blank value would exit 78
/// (`otlp_endpoint_refused`) and never reach Running.
#[test]
fn a_blank_maos_endpoint_counts_as_unset() {
    for blank in ["", "   ", "\t "] {
        let host = Host::native();
        let mut child = host.serve(Some(blank));
        host.await_agents(&mut child, &["nash\tRunning"]);
        assert_exporter_not_installed(&host, &child);
        stop(&mut child);
        assert!(host.cursors().is_empty(), "{blank:?}");
    }
}

#[cfg(feature = "online-adapters")]
mod online {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
    use std::sync::{Arc, Mutex};

    /// A loopback collector that acknowledges every request with `{}` and keeps what it saw.
    /// While `hold` is set it records a request and then withholds the acknowledgement, so a
    /// client can be killed with its batch in flight. `answer` scripts the status of requests
    /// that arrive from then on. Each connection has its own thread.
    struct Collector {
        addr: SocketAddr,
        seen: Arc<Mutex<Vec<(String, String)>>>,
        heads: Arc<Mutex<Vec<(String, String)>>>,
        hold: Arc<AtomicBool>,
        status: Arc<AtomicU16>,
        stop: Arc<AtomicBool>,
        worker: Option<std::thread::JoinHandle<()>>,
    }

    impl Collector {
        fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let addr = listener.local_addr().unwrap();
            let seen = Arc::new(Mutex::new(Vec::new()));
            let heads = Arc::new(Mutex::new(Vec::new()));
            let hold = Arc::new(AtomicBool::new(false));
            let status = Arc::new(AtomicU16::new(200));
            let stop = Arc::new(AtomicBool::new(false));
            let (seen_in, heads_in, hold_in, status_in, stop_in) = (
                Arc::clone(&seen),
                Arc::clone(&heads),
                Arc::clone(&hold),
                Arc::clone(&status),
                Arc::clone(&stop),
            );
            let worker = std::thread::spawn(move || {
                while !stop_in.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let (seen, heads, hold, status, stop) = (
                                Arc::clone(&seen_in),
                                Arc::clone(&heads_in),
                                Arc::clone(&hold_in),
                                Arc::clone(&status_in),
                                Arc::clone(&stop_in),
                            );
                            std::thread::spawn(move || {
                                let mut stream = stream;
                                let _ = Self::serve_one(
                                    &mut stream,
                                    &seen,
                                    &heads,
                                    &hold,
                                    &stop,
                                    &status,
                                );
                            });
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(20)),
                    }
                }
            });
            Self {
                addr,
                seen,
                heads,
                hold,
                status,
                stop,
                worker: Some(worker),
            }
        }

        /// Withhold (or resume) acknowledgements of requests that arrive from now on.
        #[cfg(feature = "wasm-host")]
        fn hold(&self, on: bool) {
            self.hold.store(on, Ordering::SeqCst);
        }

        /// The status every request arriving from now on is answered with (200 by default).
        #[cfg(feature = "wasm-host")]
        fn answer(&self, status: u16) {
            self.status.store(status, Ordering::SeqCst);
        }

        /// One `Content-Length` request, recorded as `(request path, body)` and, separately,
        /// `(request path, raw request head)` before any hold or scripted answer; answered
        /// with the current status (a 3xx carries a `Location`) and the body `{}`.
        fn serve_one(
            stream: &mut TcpStream,
            seen: &Mutex<Vec<(String, String)>>,
            heads: &Mutex<Vec<(String, String)>>,
            hold: &AtomicBool,
            stop: &AtomicBool,
            status: &AtomicU16,
        ) -> Option<()> {
            stream.set_nonblocking(false).ok()?;
            stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
            let mut raw = Vec::new();
            let mut chunk = [0u8; 8192];
            let (head_end, length) = loop {
                let n = stream.read(&mut chunk).ok()?;
                if n == 0 {
                    return None;
                }
                raw.extend_from_slice(&chunk[..n]);
                if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&raw[..at]).to_ascii_lowercase();
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    break (at + 4, length);
                }
            };
            while raw.len() < head_end + length {
                let n = stream.read(&mut chunk).ok()?;
                if n == 0 {
                    return None;
                }
                raw.extend_from_slice(&chunk[..n]);
            }
            let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
            let path = head.split_whitespace().nth(1)?.to_owned();
            let body = String::from_utf8_lossy(&raw[head_end..head_end + length]).into_owned();
            heads.lock().unwrap().push((path.clone(), head.clone()));
            seen.lock().unwrap().push((path, body));
            while hold.load(Ordering::SeqCst) && !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(10));
            }
            let status = status.load(Ordering::SeqCst);
            let reason = match status {
                200 => "OK",
                302 => "Found",
                400 => "Bad Request",
                500 => "Internal Server Error",
                _ => "Status",
            };
            let location = if (300..400).contains(&status) {
                "Location: /redirected\r\n"
            } else {
                ""
            };
            stream
                .write_all(
                    format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\n\
                         {location}Content-Length: 2\r\nConnection: close\r\n\r\n{{}}"
                    )
                    .as_bytes(),
                )
                .ok()
        }

        fn url(&self) -> String {
            format!("http://{}", self.addr)
        }

        fn requests(&self) -> Vec<(String, String)> {
            self.seen.lock().unwrap().clone()
        }

        /// `(request path, raw request head)` of every request, in arrival order.
        #[cfg(feature = "wasm-host")]
        fn heads(&self) -> Vec<(String, String)> {
            self.heads.lock().unwrap().clone()
        }
    }

    impl Drop for Collector {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }

    #[test]
    fn malformed_and_link_local_endpoints_are_refused_without_echo() {
        for endpoint in [
            format!("not a url {CANARY}"),
            format!("https://169.254.169.254/{CANARY}"),
            format!("https://user:{CANARY}@127.0.0.1:4318/"),
            format!("http://127.0.0.1:4318/?token={CANARY}"),
        ] {
            let host = Host::native();
            let code = host.refused(&endpoint);
            let stderr = host.stderr();
            assert_eq!(code, Some(78), "{endpoint}: {stderr}");
            assert!(stderr.contains("otlp_endpoint_refused"), "{stderr}");
            if endpoint.starts_with("https://169.254") {
                assert!(stderr.contains("169.254.169.254:443"), "{stderr}");
                assert!(stderr.contains("outbound_private"), "{stderr}");
            }
            assert!(!stderr.contains(CANARY), "the value is echoed: {stderr}");
            assert!(host.cursors().is_empty());
        }
    }

    #[test]
    fn plain_http_to_a_non_loopback_address_is_refused() {
        let host = Host::native();
        assert_eq!(host.refused("http://192.168.7.9:4318"), Some(78));
        let stderr = host.stderr();
        assert!(stderr.contains("otlp_endpoint_refused"));
        // M2: the refusal names the endpoint and where it can be declared.
        assert!(stderr.contains("http://192.168.7.9:4318"), "{stderr}");
        assert!(stderr.contains("outbound_private"), "{stderr}");
        assert!(host.cursors().is_empty());
    }

    /// Story 35.2: plain http to a literal loopback collector is refused at boot, before a byte
    /// reaches it, unless `otlp=` declares it (or `MAOS_OTLP_ALLOW_PRIVATE=1` is set).
    #[test]
    fn undeclared_loopback_collector_is_refused_before_any_byte() {
        let collector = Collector::start();
        let host = Host::native();
        let mut child = host.serve_full(
            Some(&collector.url()),
            None,
            &[("MAOS_OUTBOUND_PRIVATE", "kms=https://kms.example:443")],
        );
        let until = Instant::now() + WAIT;
        let code = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status.code();
            }
            assert!(
                Instant::now() < until,
                "serve did not refuse\n{}",
                host.stderr()
            );
            std::thread::sleep(Duration::from_millis(100));
        };
        assert_eq!(code, Some(78), "{}", host.stderr());
        assert!(
            host.stderr().contains("otlp_endpoint_refused"),
            "{}",
            host.stderr()
        );
        assert!(
            collector.seen.lock().unwrap().is_empty(),
            "no request reached the collector"
        );
        assert!(host.cursors().is_empty());
    }

    #[test]
    fn literal_loopback_endpoint_starts_and_boots_the_cursor() {
        let collector = Collector::start();
        let host = Host::native();
        let mut child = host.serve(Some(&collector.url()));
        host.await_agents(&mut child, &["nash\tRunning"]);
        assert!(
            host.stderr().contains("maos: otlp exporter installed"),
            "{}",
            host.stderr()
        );
        // The exporter is really installed, not just announced: its worker thread exists. No
        // timing guess: the cast is Running, so the install has already returned.
        let threads = thread_names(child.id());
        assert!(
            threads.iter().any(|name| name == EXPORT_THREAD),
            "no `{EXPORT_THREAD}` thread among {threads:?}\n{}",
            host.stderr()
        );
        assert_no_sdk_environment_provider(&host.stderr());
        let until = Instant::now() + WAIT;
        while host.cursors().is_empty() {
            assert!(
                Instant::now() < until,
                "no durable cursor beside the audit store\n{}",
                host.stderr()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        stop(&mut child);
    }

    /// AC6 / F5 at the daemon: with `MAOS_OTLP_ENDPOINT` set, the `OTEL_*` variables of the
    /// environment steer nothing. The decoy listener stands where `OTEL_EXPORTER_OTLP_ENDPOINT`
    /// points; the collector in `MAOS_OTLP_ENDPOINT` receives the projection and the decoy
    /// never sees a connection, and the SDK's service name never reaches the collector. A
    /// daemon that built its exporter from the SDK environment would connect to the decoy.
    #[cfg(feature = "wasm-host")]
    #[test]
    fn with_both_set_only_the_maos_endpoint_is_exported_to() {
        let decoy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        decoy.set_nonblocking(true).unwrap();
        let decoy_url = format!("http://{}", decoy.local_addr().unwrap());
        let collector = Collector::start();
        let host = Host::native();
        let _server = install_probe(&host);
        let mut child = host.serve_full(
            Some(&collector.url()),
            None,
            &[
                ("OTEL_EXPORTER_OTLP_ENDPOINT", decoy_url.as_str()),
                ("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT", decoy_url.as_str()),
                ("OTEL_SERVICE_NAME", "env-service-canary"),
                ("OTEL_TRACES_SAMPLER", "always_off"),
            ],
        );
        host.await_agents(&mut child, &[&format!("{ID}\tRunning")]);
        let trace = trace_of(&ask(&host, "both endpoints set"));
        await_trace(&collector, &host, &mut child, 0, &trace);
        stop(&mut child);

        assert!(
            decoy
                .accept()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock),
            "the daemon connected to the OTEL_EXPORTER_OTLP_ENDPOINT decoy"
        );
        for (path, body) in collector.requests() {
            assert_eq!(path, "/v1/traces");
            assert!(
                !body.contains("env-service-canary"),
                "OTEL_SERVICE_NAME reached the collector: {body}"
            );
        }
    }

    #[cfg(feature = "wasm-host")]
    const PROBE: &str = "recall_probe.wasm";
    #[cfg(feature = "wasm-host")]
    const ID: &str = "probe-d";

    /// Publishes, installs and configures the signed probe as the Host's only Spirit. The
    /// returned registry must outlive the Host's use of the installation.
    #[cfg(feature = "wasm-host")]
    fn install_probe(host: &Host) -> support::InProcessServer {
        let manifest = format!(
            r#"[class]
name = "{ID}"
description = "otlp daemon witness"
version = "1.0.0"
abi = "1.0"
manifest_schema_version = 7
min_substrate_version = "0.1.0-alpha.1"
forms = ["wasm-component"]
artifact = "dist/{PROBE}"
trust_tier = "public-untrusted"
[posture]
default = "assistive"
allowed_max = "assistive"
[output_shape]
required_fields = ["introduction"]
[budget]
context_window_size = 4096
time_cap_seconds = 30
[resources]
fd_max = 64
[sandbox]
tier = "T2"
[capabilities.required.iac]
send = ["spirit:peer"]
[capabilities.required.log]
recall = true
fetch = true
"#
        );
        let server = support::InProcessServer::start(&host.scratch);
        let artifact = sibling(PROBE);
        let key = host.scratch.0.join("publisher.key");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(&key, "53".repeat(32)).unwrap();
            std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let package = host.scratch.0.join("package").join(ID);
        std::fs::create_dir_all(&package).unwrap();
        std::fs::copy(&artifact, package.join(PROBE)).unwrap();
        let published = package.join("manifest.toml");
        std::fs::write(&published, manifest).unwrap();
        let output = support::publish_artifact(
            &host.scratch,
            &sibling("maos-spirit"),
            &server.addr,
            &published,
            &artifact,
            &key,
        );
        assert!(output.status.success(), "publish: {}", text(&output));
        let install = host
            .command(&sibling("maosctl"))
            .args([
                "spirit",
                "install",
                &format!("{ID}@1.0.0"),
                "--registry-uri",
                &format!("http://{}/mcp", server.addr),
            ])
            .output()
            .unwrap();
        assert!(install.status.success(), "install: {}", text(&install));
        let _ = sibling("maos-wasm-runner");
        let pins = support::anchor_fixture(&host.scratch, &[ID]);
        std::fs::write(
            &host.config,
            format!(
                "[host]\ninference_mode = 'replay'\npublisher_pins_file = '{}'\n\n[[host.spirits]]\ninstalled = '{ID}'\n",
                pins.display()
            ),
        )
        .unwrap();
        server
    }

    /// A real directed task over an installed signed probe, exported to a loopback collector.
    #[cfg(feature = "wasm-host")]
    #[test]
    fn a_directed_task_reaches_the_collector_as_the_durable_projection() {
        let collector = Collector::start();
        let host = Host::native();
        let _server = install_probe(&host);

        let mut child = host.serve(Some(&collector.url()));
        host.await_agents(&mut child, &[&format!("{ID}\tRunning")]);
        let ask = host.ctl(&["ask", ID, "export me", "--wait"]);
        assert!(
            ask.status.success(),
            "ask: {}\n{}",
            text(&ask),
            host.stderr()
        );
        let done: serde_json::Value = serde_json::from_slice(&ask.stdout).unwrap();
        assert_eq!(done["state"], "completed", "{done}");

        // The projection scope is the durable path; the live sink's scope never carries it.
        let until = Instant::now() + WAIT;
        let durable = loop {
            let found = collector.requests().into_iter().find(|(_, body)| {
                body.contains("maos.semconv.genai") && body.contains("invoke_agent")
            });
            if let Some(found) = found {
                break found;
            }
            assert!(
                Instant::now() < until,
                "no durable projection reached the collector: {:?}\n{}",
                collector.requests(),
                host.stderr()
            );
            std::thread::sleep(Duration::from_millis(200));
        };
        assert_eq!(durable.0, "/v1/traces");
        assert!(durable.1.contains(ID), "{}", durable.1);
        for (path, _) in collector.requests() {
            assert_eq!(path, "/v1/traces");
        }
        let until = Instant::now() + WAIT;
        while host.cursors().is_empty() {
            assert!(Instant::now() < until, "no cursor after acknowledgement");
            std::thread::sleep(Duration::from_millis(100));
        }
        stop(&mut child);
    }

    /// `maos.semconv.genai` marks the durable projection; the live sink never carries it.
    #[cfg(feature = "wasm-host")]
    const DURABLE_MARK: &str = "maos.semconv.genai";

    /// One exported span, as the collector parsed it.
    #[cfg(feature = "wasm-host")]
    #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Span {
        trace_id: String,
        span_id: String,
        parent_span_id: Option<String>,
        name: String,
        start_ns: u64,
        end_ns: u64,
    }

    /// The durable-projection spans of one OTLP/JSON request body.
    #[cfg(feature = "wasm-host")]
    fn durable_spans(body: &str) -> Vec<Span> {
        let Ok(doc) = serde_json::from_str::<serde_json::Value>(body) else {
            return Vec::new();
        };
        let text = |value: &serde_json::Value| value.as_str().map(str::to_owned);
        let nanos = |value: &serde_json::Value| value.as_str()?.parse::<u64>().ok();
        let mut found = Vec::new();
        for resource in doc["resourceSpans"].as_array().into_iter().flatten() {
            for scope in resource["scopeSpans"].as_array().into_iter().flatten() {
                let scope_marked = scope["scope"].to_string().contains(DURABLE_MARK);
                for span in scope["spans"].as_array().into_iter().flatten() {
                    if !scope_marked && !span.to_string().contains(DURABLE_MARK) {
                        continue;
                    }
                    let (Some(trace_id), Some(span_id), Some(name)) = (
                        text(&span["traceId"]),
                        text(&span["spanId"]),
                        text(&span["name"]),
                    ) else {
                        continue;
                    };
                    let (Some(start_ns), Some(end_ns)) = (
                        nanos(&span["startTimeUnixNano"]),
                        nanos(&span["endTimeUnixNano"]),
                    ) else {
                        continue;
                    };
                    found.push(Span {
                        trace_id,
                        span_id,
                        parent_span_id: text(&span["parentSpanId"]),
                        name,
                        start_ns,
                        end_ns,
                    });
                }
            }
        }
        found
    }

    /// The OTLP trace id of a task: the 16 bytes of its ULID, as lowercase hex.
    #[cfg(feature = "wasm-host")]
    fn trace_of(task_id: &str) -> String {
        use std::fmt::Write as _;
        let bytes = maos_telemetry::durable_projection::ulid_from_string(task_id)
            .unwrap_or_else(|| panic!("not a task ULID: {task_id:?}"));
        bytes.iter().fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
    }

    /// The task id `maosctl ask` (without `--wait`) accepted.
    #[cfg(feature = "wasm-host")]
    fn ask(host: &Host, prompt: &str) -> String {
        let out = host.ctl(&["ask", ID, prompt]);
        assert!(
            out.status.success(),
            "ask: {}\n{}",
            text(&out),
            host.stderr()
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// Waits for the first collector request at or after index `from` that carries durable
    /// spans of `trace`; those spans, sorted. Fails if the Host exits first.
    #[cfg(feature = "wasm-host")]
    fn await_trace(
        collector: &Collector,
        host: &Host,
        child: &mut Child,
        from: usize,
        trace: &str,
    ) -> Vec<Span> {
        let until = Instant::now() + WAIT;
        loop {
            for (_, body) in collector.requests().into_iter().skip(from) {
                let mut spans: Vec<Span> = durable_spans(&body)
                    .into_iter()
                    .filter(|span| span.trace_id == trace)
                    .collect();
                if !spans.is_empty() {
                    spans.sort();
                    return spans;
                }
            }
            if let Some(status) = child.try_wait().unwrap() {
                panic!("maos serve exited early: {status}\n{}", host.stderr());
            }
            assert!(
                Instant::now() < until,
                "trace {trace} never reached the collector: {:?}\n{}",
                collector.requests(),
                host.stderr()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The acknowledged position in the durable cursor file (`0` before the first save).
    #[cfg(feature = "wasm-host")]
    fn cursor_id(host: &Host) -> i64 {
        let db = host.scratch.0.join("home/.maos/audit/transparency.sqlite");
        let path = maos_bin::purge::otel_cursor_path(&db).expect("cursor path");
        std::fs::read_to_string(path)
            .ok()
            .and_then(|body| {
                body.lines()
                    .find_map(|line| line.strip_prefix("insertion_id=")?.parse().ok())
            })
            .unwrap_or(0)
    }

    /// A database named inside the checkpoint namespace has no cursor path, and the store
    /// the wiring builds for it reads, moves and writes nothing.
    #[test]
    fn a_database_named_in_the_cursor_namespace_gets_a_refused_store() {
        use maos_telemetry::durable_projection::{CursorStore, Loaded, Position};

        let dir = tempfile::tempdir().expect("create fixture dir");
        let aliasing = dir
            .path()
            .join(format!("{}x", maos_bin::purge::OTEL_CURSOR_PREFIX));
        assert_eq!(maos_bin::purge::otel_cursor_path(&aliasing), None);
        let store = CursorStore::refused_at(aliasing, "sink");
        assert!(matches!(store.load(), Loaded::Io(_)));
        assert!(store.move_aside(1).is_err());
        assert!(store
            .save(&Position {
                insertion_id: 1,
                frame_id: Some([1; 16]),
            })
            .is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// Waits until the cursor file acknowledges a position beyond `above`; that position.
    #[cfg(feature = "wasm-host")]
    fn await_cursor_above(host: &Host, child: &mut Child, above: i64) -> i64 {
        let until = Instant::now() + WAIT;
        loop {
            let now = cursor_id(host);
            if now > above {
                return now;
            }
            if let Some(status) = child.try_wait().unwrap() {
                panic!("maos serve exited early: {status}\n{}", host.stderr());
            }
            assert!(
                Instant::now() < until,
                "cursor stayed at {now}, never passed {above}\n{}",
                host.stderr()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// SIGKILL a real daemon while the collector holds the acknowledgement of the task's batch.
    /// The cursor must not have passed the task; the restarted daemon, against the same
    /// listener port, re-sends the same trace, span ids and timestamps; once acknowledged and
    /// persisted, a second SIGKILL and restart never sends that task again.
    #[cfg(feature = "wasm-host")]
    #[test]
    fn sigkill_with_a_held_ack_replays_identical_spans_and_never_resends_an_acked_task() {
        use std::os::unix::process::ExitStatusExt;

        let collector = Collector::start();
        let url = collector.url();
        let host = Host::native();
        let _server = install_probe(&host);

        collector.hold(true);
        let mut child = host.serve(Some(&url));
        host.await_agents(&mut child, &[&format!("{ID}\tRunning")]);
        let trace = trace_of(&ask(&host, "export me"));
        let first = await_trace(&collector, &host, &mut child, 0, &trace);
        let held_cursor = cursor_id(&host);
        let root = first
            .iter()
            .find(|span| span.name.starts_with("invoke_agent"))
            .unwrap_or_else(|| panic!("no invoke_agent span: {first:?}"));
        assert!(root.parent_span_id.is_none() && root.start_ns > 0 && root.end_ns >= root.start_ns);
        assert!(first.iter().all(|span| span.trace_id == trace));

        // The batch is in flight and unacknowledged: kill -9, not a drain.
        child.kill().unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some(9));
        assert_eq!(
            cursor_id(&host),
            held_cursor,
            "the cursor moved for a batch that was never acknowledged"
        );

        // Same listener, same port, acknowledgements flowing again.
        collector.hold(false);
        assert_eq!(collector.url(), url);
        let mark = collector.requests().len();
        let mut child = host.serve(Some(&url));
        host.await_agents(&mut child, &[&format!("{ID}\tRunning")]);
        let replay = await_trace(&collector, &host, &mut child, mark, &trace);
        assert_eq!(
            replay, first,
            "a replay must carry the same trace, span ids, parents and timestamps"
        );
        let acked = await_cursor_above(&host, &mut child, held_cursor);

        // The acknowledgement is durable: a second SIGKILL and restart must not re-send it.
        child.kill().unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some(9));
        assert_eq!(cursor_id(&host), acked);
        let mark = collector.requests().len();
        let mut child = host.serve(Some(&url));
        host.await_agents(&mut child, &[&format!("{ID}\tRunning")]);
        // The exporter is ordered by insertion, so a re-send of the first task would reach the
        // collector before this later task does.
        let later = trace_of(&ask(&host, "export me too"));
        assert_ne!(later, trace);
        let second = await_trace(&collector, &host, &mut child, mark, &later);
        assert!(second.iter().all(|span| span.trace_id == later));
        for (_, body) in collector.requests().into_iter().skip(mark) {
            assert!(
                durable_spans(&body)
                    .iter()
                    .all(|span| span.trace_id != trace),
                "the persisted task was sent again: {body}"
            );
        }
        await_cursor_above(&host, &mut child, acked);
        stop(&mut child);
    }

    /// A real sealed Transparency Log segment that expires before the exporter ever read it
    /// becomes an audited gap (`otel.gap` naming the segment and row range), never a trace.
    ///
    /// Seam: the Host's expiry is `MAOS_AUDIT_KEEP_DAYS >= 184` against the real clock, so a
    /// foreground daemon cannot expire a fresh segment. This case therefore runs the production
    /// `rotate_through` and `expire_segments` offline over the Host's own log between two daemon
    /// runs, with `expire_segments`' injected `now_ns` set 185 days ahead. The Host's 60 minute
    /// rotation-floor lapse (`Limits::default().floor_lapse_ns`, driven by the real clock inside
    /// `otel_wiring::install`) has no operator knob, so it is not exercised here.
    #[cfg(feature = "wasm-host")]
    #[test]
    fn an_expired_sealed_segment_is_an_audited_gap_not_an_exported_trace() {
        use maos_cli::audit_rotation::DaemonSealer;
        use maos_iac::adapter::transparency_log::{
            EvidenceMode, EvidenceStart, RotationOutcome, TransparencyLogAdapter,
        };
        use maos_iac::FrameFilter;

        let collector = Collector::start();
        let host = Host::native();
        let _server = install_probe(&host);
        let db = host.scratch.0.join("home/.maos/audit/transparency.sqlite");

        // History with no collector configured: nothing is exported and no cursor exists.
        let mut child = host.serve(None);
        host.await_agents(&mut child, &[&format!("{ID}\tRunning")]);
        let done = host.ctl(&["ask", ID, "lost to expiry", "--wait"]);
        assert!(
            done.status.success(),
            "ask: {}\n{}",
            text(&done),
            host.stderr()
        );
        stop(&mut child);
        assert!(host.cursors().is_empty());

        let (seq, first_row, last_row) = {
            let log = TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 0x23_03)
                .expect("open the Host's log");
            log.install_segment_sealer(Arc::new(DaemonSealer::new([0x23; 32], None, None)))
                .expect("one sealer");
            // The Host activated its evidence store before its first row, so an expiry waits for a
            // signed head over the segment, as `maosctl audit rotate` gets it.
            let signer = Arc::new(maos_audit::host_signer::HostEvidenceSigner::new(
                db.parent().expect("audit directory").to_path_buf(),
                None,
                Box::new(|| Ok([0x23; 32])),
            ));
            let recorder = Arc::clone(&signer);
            let started = log
                .start_evidence(EvidenceMode::Attach, signer, &move || {
                    recorder.record_keys()
                })
                .expect("start evidence");
            assert!(
                matches!(started, EvidenceStart::Running { .. }),
                "{started:?}"
            );
            log.run_cycle(&|| false).expect("sign the backfill");
            let sealed = match log.rotate_through(i64::MAX, i64::MAX).expect("rotate") {
                RotationOutcome::Sealed(segment) => segment,
                other => panic!("expected a sealed segment, got {other:?}"),
            };
            let day_ns = 86_400_u64 * 1_000_000_000;
            let now_ns = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos() as u64;
            let expired = log
                .expire_segments_report(184, now_ns + 185 * day_ns)
                .expect("expire");
            assert_eq!(
                (expired.expired, expired.skipped),
                (vec![sealed.seq], vec![]),
                "the sealed segment expired"
            );
            assert!(
                !log.segments_dir()
                    .unwrap()
                    .join(format!("{:010}.manifest.json", sealed.seq))
                    .exists(),
                "the expired segment's files are gone"
            );
            (sealed.seq, sealed.first_rowid, sealed.last_rowid)
        };

        let url = collector.url();
        let mut child = host.serve(Some(&url));
        host.await_agents(&mut child, &[&format!("{ID}\tRunning")]);
        let later = trace_of(&ask(&host, "after the gap"));
        await_trace(&collector, &host, &mut child, 0, &later);
        await_cursor_above(&host, &mut child, last_row);
        stop(&mut child);

        // Nothing from the expired history reached the collector as a trace.
        for (_, body) in collector.requests() {
            assert!(
                durable_spans(&body)
                    .iter()
                    .all(|span| span.trace_id == later),
                "an expired task was exported: {body}"
            );
        }

        // The gap is evidence in the log itself, journaled after the expiry it explains.
        let log = TransparencyLogAdapter::open_read_only(&db).expect("read-only log");
        let query = |intent: &str| {
            log.query_frames(FrameFilter {
                intent: Some(intent.into()),
                order_by_insertion: true,
                ..Default::default()
            })
            .expect("query")
        };
        let expired = query("audit.segment.expired");
        let gaps = query("otel.gap");
        assert_eq!(expired.len(), 1, "{expired:?}");
        assert_eq!(gaps.len(), 1, "{gaps:?}");
        assert!(expired[0].insertion_id < gaps[0].insertion_id);
        let gap: serde_json::Value = serde_json::from_slice(&gaps[0].payload_redacted).unwrap();
        assert_eq!(gap["segment_seq"], seq.to_string(), "{gap}");
        assert_eq!(gap["from"], first_row.to_string(), "{gap}");
        assert_eq!(gap["to"], last_row.to_string(), "{gap}");
    }

    /// The export loop's decision table: a collector that is *failing* (500) is asked again
    /// until it takes the batch, and nothing is parked; a batch the collector *refuses for
    /// good* (400) is parked with a journaled, typed reason and the cursor passes it, so a later
    /// task is still exported and acknowledged. A batch left in flight instead would pin the
    /// cursor for the life of the process, and thirty-two of them stopped the projector.
    #[cfg(feature = "wasm-host")]
    #[test]
    fn a_failing_collector_is_retried_and_a_refused_batch_is_parked_neither_pins_the_cursor() {
        use maos_iac::adapter::transparency_log::TransparencyLogAdapter;
        use maos_iac::FrameFilter;

        /// The insertion id of `task`'s accept row: the position the cursor must not pass
        /// while the task's batch is unacknowledged.
        fn accept_row(db: &std::path::Path, task: &str) -> i64 {
            let log = TransparencyLogAdapter::open_read_only(db).expect("read-only log");
            log.query_frames(FrameFilter {
                intent: Some(format!("task.{task}:accepted")),
                order_by_insertion: true,
                ..Default::default()
            })
            .expect("query")[0]
                .insertion_id
        }

        let collector = Collector::start();
        let host = Host::native();
        let _server = install_probe(&host);
        let db = host.scratch.0.join("home/.maos/audit/transparency.sqlite");
        let mut child = host.serve(Some(&collector.url()));
        host.await_agents(&mut child, &[&format!("{ID}\tRunning")]);

        // Failing: every answer is a 500, so nothing of the task is acknowledged...
        collector.answer(500);
        let failing_id = ask(&host, "collector failing");
        let failing = trace_of(&failing_id);
        let first = await_trace(&collector, &host, &mut child, 0, &failing);
        let failing_row = accept_row(&db, &failing_id);
        assert!(
            cursor_id(&host) < failing_row,
            "a failed export acknowledges nothing"
        );
        // ...and once the collector recovers the same batch is taken and the cursor passes it.
        collector.answer(200);
        // The cursor passes the task only on a 2xx, and the request `first` was answered 500, so
        // the acknowledging request is a later one. Counting every request that carries the
        // trace (not "the requests after the first", which also matches the failed request when
        // a live-span request precedes it) fails for a loop that never re-sends a held batch.
        let after_retry = await_cursor_above(&host, &mut child, failing_row);
        let sends: Vec<Vec<Span>> = collector
            .requests()
            .into_iter()
            .filter_map(|(_, body)| {
                let mut spans: Vec<Span> = durable_spans(&body)
                    .into_iter()
                    .filter(|span| span.trace_id == failing)
                    .collect();
                spans.sort();
                (!spans.is_empty()).then_some(spans)
            })
            .collect();
        assert!(
            sends.len() >= 2,
            "the failed batch was never re-sent: {} request(s) carried it",
            sends.len()
        );
        assert!(
            sends.iter().all(|spans| *spans == first),
            "every send of the task carries the same spans: {sends:?}"
        );

        // Refused for good: the loss is journaled, typed, and the batch is released.
        collector.answer(400);
        let seen = collector.requests().len();
        let refused = trace_of(&ask(&host, "refused for good"));
        await_trace(&collector, &host, &mut child, seen, &refused);
        let parked_row = {
            let log = TransparencyLogAdapter::open_read_only(&db).expect("read-only log");
            let until = Instant::now() + WAIT;
            loop {
                let rows = log
                    .query_frames(FrameFilter {
                        intent: Some("otel.batch.parked".into()),
                        order_by_insertion: true,
                        ..Default::default()
                    })
                    .expect("query");
                if let Some(row) = rows.first() {
                    let payload: serde_json::Value =
                        serde_json::from_slice(&row.payload_redacted).unwrap();
                    assert_eq!(payload["reason"], "http_400", "{payload}");
                    break row.insertion_id;
                }
                assert!(
                    Instant::now() < until,
                    "the refused batch was never parked\n{}",
                    host.stderr()
                );
                std::thread::sleep(Duration::from_millis(50));
            }
        };

        // The projector goes on: a later task is exported, acknowledged, and the cursor passes
        // the parked batch; the parked batch itself is never sent again.
        collector.answer(200);
        let sent = collector.requests().len();
        let later = trace_of(&ask(&host, "after the refusal"));
        await_trace(&collector, &host, &mut child, sent, &later);
        let final_cursor = await_cursor_above(&host, &mut child, parked_row);
        assert!(final_cursor > after_retry, "{final_cursor} {after_retry}");
        stop(&mut child);
        for (_, body) in collector.requests().into_iter().skip(sent) {
            assert!(
                durable_spans(&body)
                    .iter()
                    .all(|span| span.trace_id != refused),
                "a parked batch was re-sent: {body}"
            );
        }
    }

    /// The first `otel.batch.parked` row: its insertion id and parsed payload.
    #[cfg(feature = "wasm-host")]
    fn await_parked(host: &Host) -> (i64, serde_json::Value) {
        use maos_iac::adapter::transparency_log::TransparencyLogAdapter;
        use maos_iac::FrameFilter;

        let db = host.scratch.0.join("home/.maos/audit/transparency.sqlite");
        let log = TransparencyLogAdapter::open_read_only(&db).expect("read-only log");
        let until = Instant::now() + WAIT;
        loop {
            let rows = log
                .query_frames(FrameFilter {
                    intent: Some("otel.batch.parked".into()),
                    order_by_insertion: true,
                    ..Default::default()
                })
                .expect("query");
            if let Some(row) = rows.first() {
                let payload = serde_json::from_slice(&row.payload_redacted).unwrap();
                return (row.insertion_id, payload);
            }
            assert!(
                Instant::now() < until,
                "no batch was ever parked\n{}",
                host.stderr()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// A 3xx answer from the collector is never followed: exactly one durable request for the
    /// task reaches it, the batch is parked as `redirect_refused`, and the cursor passes it.
    #[cfg(feature = "wasm-host")]
    #[test]
    fn a_redirect_answer_is_refused_parked_and_never_followed() {
        let collector = Collector::start();
        let host = Host::native();
        let _server = install_probe(&host);
        collector.answer(302);
        let mut child = host.serve(Some(&collector.url()));
        host.await_agents(&mut child, &[&format!("{ID}\tRunning")]);
        let task = ask(&host, "redirected");
        let trace = trace_of(&task);
        await_trace(&collector, &host, &mut child, 0, &trace);

        let (_, payload) = await_parked(&host);
        assert_eq!(payload["reason"], "redirect_refused", "{payload}");
        let accepted = {
            use maos_iac::adapter::transparency_log::TransparencyLogAdapter;
            use maos_iac::FrameFilter;
            let db = host.scratch.0.join("home/.maos/audit/transparency.sqlite");
            let log = TransparencyLogAdapter::open_read_only(&db).expect("read-only log");
            log.query_frames(FrameFilter {
                intent: Some(format!("task.{task}:accepted")),
                order_by_insertion: true,
                ..Default::default()
            })
            .expect("query")[0]
                .insertion_id
        };
        await_cursor_above(&host, &mut child, accepted);
        stop(&mut child);

        let requests = collector.requests();
        let durable = requests
            .iter()
            .filter(|(_, body)| {
                durable_spans(body)
                    .iter()
                    .any(|span| span.trace_id == trace)
            })
            .count();
        assert_eq!(durable, 1, "the refused batch was sent again: {requests:?}");
        for (path, _) in &requests {
            assert_eq!(path, "/v1/traces", "a redirect was followed");
        }
    }

    /// The configured bearer reaches the collector as the `Authorization` header of the trace
    /// POST and nowhere else: not in another header or body, the daemon's stderr, any journaled
    /// row, any cursor file, or what `maosctl` prints. Surrounding whitespace in the operator's
    /// value is trimmed.
    #[cfg(feature = "wasm-host")]
    #[test]
    fn the_bearer_is_sent_only_as_the_authorization_header_of_trace_posts() {
        use maos_iac::adapter::transparency_log::TransparencyLogAdapter;
        use maos_iac::FrameFilter;

        const BEARER: &str = "bearer-canary-23-3-5d2c";
        let collector = Collector::start();
        let host = Host::native();
        let _server = install_probe(&host);
        let mut child = host.serve_with(Some(&collector.url()), Some(&format!("  {BEARER}\t")));
        host.await_agents(&mut child, &[&format!("{ID}\tRunning")]);
        let task = ask(&host, "carry the bearer");
        let agents = host.ctl(&["agents"]);
        let trace = trace_of(&task);
        await_trace(&collector, &host, &mut child, 0, &trace);
        await_cursor_above(&host, &mut child, 0);
        stop(&mut child);

        let heads = collector.heads();
        assert!(!heads.is_empty());
        for (path, head) in &heads {
            assert_eq!(path, "/v1/traces");
            assert!(head.starts_with("POST /v1/traces "), "{head}");
            let auth: Vec<&str> = head
                .lines()
                .filter(|line| line.to_ascii_lowercase().starts_with("authorization:"))
                .collect();
            assert_eq!(auth.len(), 1, "{head}");
            assert_eq!(
                auth[0].split_once(':').unwrap().1.trim(),
                format!("Bearer {BEARER}"),
                "{head}"
            );
            for line in head.lines() {
                if !line.to_ascii_lowercase().starts_with("authorization:") {
                    assert!(
                        !line.contains(BEARER),
                        "bearer outside Authorization: {line}"
                    );
                }
            }
        }
        for (_, body) in collector.requests() {
            assert!(!body.contains(BEARER), "bearer in a request body");
        }
        assert!(!host.stderr().contains(BEARER), "{}", host.stderr());
        for output in [text(&agents), task.clone()] {
            assert!(!output.contains(BEARER), "{output}");
        }
        let db = host.scratch.0.join("home/.maos/audit/transparency.sqlite");
        let log = TransparencyLogAdapter::open_read_only(&db).expect("read-only log");
        let rows = log
            .query_frames(FrameFilter {
                order_by_insertion: true,
                ..Default::default()
            })
            .expect("query");
        assert!(!rows.is_empty());
        for row in rows {
            assert!(
                !String::from_utf8_lossy(&row.payload_redacted).contains(BEARER),
                "bearer in a journaled row: {}",
                row.intent
            );
        }
        let audit = host.scratch.0.join("home/.maos/audit");
        for entry in std::fs::read_dir(&audit).unwrap().flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with("otel-cursor.v1.")
            {
                let body = std::fs::read(entry.path()).unwrap();
                assert!(
                    !String::from_utf8_lossy(&body).contains(BEARER),
                    "bearer in a cursor file"
                );
            }
        }
    }
}

#[cfg(not(feature = "online-adapters"))]
#[test]
fn compiled_out_build_refuses_any_endpoint_with_the_typed_code() {
    let host = Host::native();
    let code = host.refused(&format!("http://127.0.0.1:4318/{CANARY}"));
    let stderr = host.stderr();
    assert_eq!(code, Some(78), "{stderr}");
    assert!(
        stderr.contains("otlp_endpoint_unsupported_build"),
        "{stderr}"
    );
    assert!(!stderr.contains(CANARY), "{stderr}");
    assert!(host.cursors().is_empty());
}
