#![forbid(unsafe_code)]

//! Story 24.1 (D-24-1-01 A, AC1/AC3 CLI side) — the operator assertion channel of `maosctl`.
//!
//! The wire is what the production client put on a scripted loopback door; the mapping
//! (exit code, stdout, stderr) is the production client's reading of the scripted replies. The
//! server is hand-rolled because `maos-cli` must not gain a `maos-control` edge
//! (`dep_kernel_core_free_test.rs`), and it is local to this file because it must record the
//! assertion header and answer with a response header, which the shared fixture does not.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

const TOKEN: &str = "4f1ec1a7b0d24e5c9a3d8f06b7c2e151d94a0c38f5e26b1a7d3c94e0b28f61ad";
/// A credential-shaped canary: it must appear on the wire and nowhere a human or a log reads.
const CANARY: &str = "canaryHEAD.canaryCLAIMS.canarySIG";
const OTHER: &str = "otherHEAD.otherCLAIMS.otherSIG";

#[derive(Debug, Clone)]
struct Recorded {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Recorded {
    fn header_values(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
            .collect()
    }
}

#[derive(Clone)]
struct Scripted {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: String,
}

fn reply(status: u16, body: &str) -> Scripted {
    Scripted {
        status,
        headers: Vec::new(),
        body: body.to_owned(),
    }
}

struct Door {
    _scratch: tempfile::TempDir,
    home: PathBuf,
    recorded: Arc<Mutex<Vec<Recorded>>>,
}

impl Door {
    fn spawn(script: Vec<Scripted>) -> Door {
        let scratch = tempfile::tempdir().expect("scratch");
        let home = scratch.path().join("maos-home");
        std::fs::create_dir_all(&home).expect("home");
        std::fs::create_dir_all(scratch.path().join("home")).expect("HOME");
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let addr: SocketAddr = listener.local_addr().expect("addr");
        maos_domain::operator_door::ControlFile {
            version: maos_domain::operator_door::CONTROL_FILE_VERSION,
            endpoint: format!("{}{addr}", maos_domain::operator_door::ENDPOINT_SCHEME),
            token: TOKEN.to_owned(),
        }
        .write_atomic(&maos_domain::operator_door::control_file_path(&home))
        .expect("control.json");
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let queue = Arc::new(Mutex::new(VecDeque::from(script)));
        let sink = Arc::clone(&recorded);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let next = {
                    let mut queue = queue.lock().expect("queue");
                    let next = queue.pop_front().unwrap_or_else(|| reply(200, "{}"));
                    queue.push_back(next.clone());
                    next
                };
                serve(stream, &next, &sink);
            }
        });
        Door {
            _scratch: scratch,
            home,
            recorded,
        }
    }

    fn requests(&self) -> Vec<Recorded> {
        self.recorded.lock().expect("recorded").clone()
    }

    fn run(&self, env: &[(&str, &str)], args: &[&str]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_maosctl"));
        cmd.env_clear();
        if let Ok(path) = std::env::var("PATH") {
            cmd.env("PATH", path);
        }
        cmd.env("HOME", self.home.parent().expect("scratch").join("home"));
        cmd.env("MAOS_HOME", &self.home);
        for (key, value) in env {
            cmd.env(key, value);
        }
        cmd.args(args);
        cmd.output().expect("spawn maosctl")
    }
}

fn serve(mut stream: TcpStream, scripted: &Scripted, sink: &Mutex<Vec<Recorded>>) {
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 4096];
    let head_end = loop {
        if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        let read = stream.read(&mut chunk).expect("read request");
        if read == 0 {
            return;
        }
        raw.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next().unwrap_or_default().split_whitespace();
    let method = request_line.next().unwrap_or_default().to_owned();
    let path = request_line.next().unwrap_or_default().to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(n, v)| (n.trim().to_owned(), v.trim().to_owned()))
        .collect();
    let wanted = headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = raw[head_end + 4..].to_vec();
    while body.len() < wanted {
        let read = stream.read(&mut chunk).expect("read body");
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(wanted);
    sink.lock().expect("sink").push(Recorded {
        method,
        path,
        headers,
        body,
    });
    let mut response = format!("HTTP/1.1 {} Scripted\r\n", scripted.status);
    for (name, value) in &scripted.headers {
        response.push_str(&format!("{name}: {value}\r\n"));
    }
    response.push_str(&format!(
        "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        scripted.body.len(),
        scripted.body
    ));
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn assertion_file(dir: &Path, name: &str, contents: &[u8], mode: u32) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, contents).expect("write assertion file");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
    path
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// No credential — raw, Debug-escaped or percent-free decoded — in what a human or a log reads.
fn assert_no_secret(out: &Output, argv: &[&str], context: &str) {
    let seen = format!(
        "{}\n{}\n{}",
        text(&out.stdout),
        text(&out.stderr),
        argv.join(" ")
    );
    for secret in [CANARY, OTHER, TOKEN] {
        assert!(
            !seen.contains(secret),
            "{context}: {secret} leaked in {seen}"
        );
        let escaped = format!("{secret:?}");
        assert!(
            !seen.contains(&escaped),
            "{context}: escaped {secret} leaked"
        );
    }
    for fragment in ["canaryHEAD", "canaryCLAIMS", "canarySIG", "otherHEAD"] {
        assert!(
            !seen.contains(fragment),
            "{context}: {fragment} leaked in {seen}"
        );
    }
}

const ENV_FILE: &str = "MAOS_OPERATOR_ASSERTION_FILE";

// ─── refusals first ──────────────────────────────────────────────────────────────────────

#[test]
fn unusable_assertion_files_are_refused_before_any_request_without_echo() {
    let dir = tempfile::tempdir().expect("dir");
    let long = vec![b'a'; 16 * 1024 + 1];
    let cases: Vec<(&str, PathBuf)> = vec![
        (
            "group readable",
            assertion_file(dir.path(), "group", CANARY.as_bytes(), 0o640),
        ),
        (
            "world readable",
            assertion_file(dir.path(), "world", CANARY.as_bytes(), 0o644),
        ),
        ("oversize", assertion_file(dir.path(), "big", &long, 0o600)),
        (
            "header injection by CRLF",
            assertion_file(
                dir.path(),
                "crlf",
                format!("{CANARY}\r\nX-Injected: {OTHER}\r\n").as_bytes(),
                0o600,
            ),
        ),
        (
            "interior CR",
            assertion_file(dir.path(), "cr", format!("{CANARY}\rx").as_bytes(), 0o600),
        ),
        (
            "two tokens",
            assertion_file(
                dir.path(),
                "two",
                format!("{CANARY} {OTHER}").as_bytes(),
                0o600,
            ),
        ),
        (
            "two lines",
            assertion_file(
                dir.path(),
                "lines",
                format!("{CANARY}\n{OTHER}\n").as_bytes(),
                0o600,
            ),
        ),
        (
            "non-token bytes",
            assertion_file(
                dir.path(),
                "bytes",
                format!("{CANARY}:\"\\u0041\"").as_bytes(),
                0o600,
            ),
        ),
        ("empty", assertion_file(dir.path(), "empty", b" \n", 0o600)),
        (
            "above the header bound",
            assertion_file(dir.path(), "header", &vec![b'a'; 13 * 1024], 0o600),
        ),
    ];
    for (label, path) in &cases {
        let path_text = path.to_str().expect("utf-8 path");

        // Through the environment, on a GET.
        let door = Door::spawn(vec![reply(200, "[]")]);
        let argv = ["agents"];
        let out = door.run(&[(ENV_FILE, path_text)], &argv);
        assert_eq!(
            out.status.code(),
            Some(78),
            "{label} (env): {}",
            text(&out.stderr)
        );
        assert!(
            door.requests().is_empty(),
            "{label} (env): a request was sent"
        );
        assert_no_secret(&out, &argv, label);

        // Through the ask flag.
        let door = Door::spawn(vec![reply(200, "{}")]);
        let argv = ["ask", "probe", "hello", "--assertion-file", path_text];
        let out = door.run(&[], &argv);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{label} (flag): {}",
            text(&out.stderr)
        );
        assert!(
            door.requests().is_empty(),
            "{label} (flag): a request was sent"
        );
        assert_no_secret(&out, &argv, label);
    }
}

#[test]
fn two_different_assertion_sources_are_ambiguous_and_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let from_flag = assertion_file(dir.path(), "flag", CANARY.as_bytes(), 0o600);
    let from_env = assertion_file(dir.path(), "env", OTHER.as_bytes(), 0o600);
    let door = Door::spawn(vec![reply(200, "{}")]);
    let argv = [
        "ask",
        "probe",
        "hello",
        "--assertion-file",
        from_flag.to_str().expect("path"),
    ];
    let out = door.run(&[(ENV_FILE, from_env.to_str().expect("path"))], &argv);
    assert_eq!(out.status.code(), Some(78), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("different assertions"),
        "{}",
        text(&out.stderr)
    );
    assert!(
        door.requests().is_empty(),
        "nothing is sent on an ambiguity"
    );
    assert_no_secret(&out, &argv, "ambiguity");
}

#[test]
fn a_missing_assertion_file_is_refused_without_a_request() {
    let door = Door::spawn(vec![reply(200, "[]")]);
    let missing = door.home.join("no-such-assertion");
    let out = door.run(&[(ENV_FILE, missing.to_str().expect("path"))], &["agents"]);
    assert_eq!(out.status.code(), Some(78), "{}", text(&out.stderr));
    assert!(door.requests().is_empty());
}

// ─── the header on every request ─────────────────────────────────────────────────────────

#[test]
fn every_request_carries_one_assertion_header_next_to_the_bearer() {
    let dir = tempfile::tempdir().expect("dir");
    let file = assertion_file(dir.path(), "a", format!("{CANARY}\n").as_bytes(), 0o600);
    let env = [(ENV_FILE, file.to_str().expect("path"))];

    // A GET (a read verb) and a POST with no body (a decision-style verb with a path id).
    let door = Door::spawn(vec![reply(200, "[]")]);
    let out = door.run(&env, &["agents"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let out = door.run(&env, &["pause", "probe"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let requests = door.requests();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[1].method, "POST");
    for request in &requests {
        assert_eq!(
            request.header_values("x-maos-operator-assertion"),
            vec![CANARY],
            "{} {}",
            request.method,
            request.path
        );
        assert_eq!(
            request.header_values("authorization"),
            vec![format!("Bearer {TOKEN}").as_str()],
            "the shared bearer stays beside the assertion"
        );
    }
    assert_no_secret(&out, &["pause", "probe"], "header run");

    // Without a source there is no assertion header at all.
    let door = Door::spawn(vec![reply(200, "[]")]);
    assert_eq!(door.run(&[], &["agents"]).status.code(), Some(0));
    assert!(door.requests()[0]
        .header_values("x-maos-operator-assertion")
        .is_empty());
}

#[test]
fn ask_derives_its_header_and_body_assertion_from_one_input() {
    let dir = tempfile::tempdir().expect("dir");
    let file = assertion_file(dir.path(), "a", CANARY.as_bytes(), 0o600);
    let same = assertion_file(dir.path(), "same", format!("{CANARY}\n").as_bytes(), 0o600);
    let path = file.to_str().expect("path");
    let ok = r#"{"task_id":"01J9ZZZZZZZZZZZZZZZZZZZZZZ","spirit_id":"probe","state":"queued","replayed":false}"#;

    // Flag alone, env alone, and the same assertion from both: header and body agree.
    let cases: [(Vec<(&str, &str)>, Vec<&str>); 3] = [
        (vec![], vec!["ask", "probe", "hi", "--assertion-file", path]),
        (vec![(ENV_FILE, path)], vec!["ask", "probe", "hi"]),
        (
            vec![(ENV_FILE, same.to_str().expect("path"))],
            vec!["ask", "probe", "hi", "--assertion-file", path],
        ),
    ];
    for (env, argv) in cases {
        let door = Door::spawn(vec![reply(200, ok)]);
        let out = door.run(&env, &argv);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{argv:?}: {}",
            text(&out.stderr)
        );
        let requests = door.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].header_values("x-maos-operator-assertion"),
            vec![CANARY]
        );
        let body: serde_json::Value = serde_json::from_slice(&requests[0].body).expect("json");
        assert_eq!(body["assertion"], CANARY, "{argv:?}");
        assert_no_secret(&out, &argv, "ask");
    }

    // No source ⇒ no header and no body member.
    let door = Door::spawn(vec![reply(200, ok)]);
    assert_eq!(
        door.run(&[], &["ask", "probe", "hi"]).status.code(),
        Some(0)
    );
    let requests = door.requests();
    assert!(requests[0]
        .header_values("x-maos-operator-assertion")
        .is_empty());
    let body: serde_json::Value = serde_json::from_slice(&requests[0].body).expect("json");
    assert!(body.get("assertion").is_none());
}

// ─── the actor label ─────────────────────────────────────────────────────────────────────

fn with_operator(label: &str) -> Scripted {
    Scripted {
        status: 200,
        headers: vec![("X-Maos-Operator", label.to_owned())],
        body: "[]".to_owned(),
    }
}

#[test]
fn the_single_bearer_label_is_printed_exactly_and_never_invented() {
    let door = Door::spawn(vec![with_operator("single-bearer")]);
    for _ in 0..2 {
        let out = door.run(&[], &["agents"]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        assert!(
            text(&out.stderr)
                .lines()
                .any(|line| line == "operator: single-bearer"),
            "the label line is missing: {}",
            text(&out.stderr)
        );
    }

    // No reported operator ⇒ no label line and no invented name.
    let door = Door::spawn(vec![reply(200, "[]")]);
    let out = door.run(&[], &["agents"]);
    assert!(
        !text(&out.stderr).contains("operator:"),
        "{}",
        text(&out.stderr)
    );

    // A duplicated or malformed label header is not shown.
    let doubled = Scripted {
        status: 200,
        headers: vec![
            ("X-Maos-Operator", "single-bearer".to_owned()),
            ("X-Maos-Operator", "alice".to_owned()),
        ],
        body: "[]".to_owned(),
    };
    let door = Door::spawn(vec![doubled]);
    let out = door.run(&[], &["agents"]);
    assert!(
        !text(&out.stderr).contains("operator:"),
        "{}",
        text(&out.stderr)
    );
    let door = Door::spawn(vec![with_operator(&"x".repeat(300))]);
    let out = door.run(&[], &["agents"]);
    assert!(
        !text(&out.stderr).contains("operator:"),
        "{}",
        text(&out.stderr)
    );

    // A human label (`subject (issuer)`) contains spaces and is printed whole.
    let door = Door::spawn(vec![with_operator("alice (https://idp-a.example)")]);
    let out = door.run(&[], &["agents"]);
    assert!(
        text(&out.stderr)
            .lines()
            .any(|line| line == "operator: alice (https://idp-a.example)"),
        "{}",
        text(&out.stderr)
    );

    // Outside 0x20..=0x7e (tab, DEL, non-ASCII), or padded only by spaces, nothing is invented.
    for bad in ["alice\tx (i)", "alice\u{7f}", "alic\u{e9} (i)", "   "] {
        let door = Door::spawn(vec![with_operator(bad)]);
        let out = door.run(&[], &["agents"]);
        assert!(
            !text(&out.stderr).contains("operator:"),
            "{bad:?}: {}",
            text(&out.stderr)
        );
    }

    // A human-shaped label embedding a credential is dropped.
    let dir = tempfile::tempdir().expect("dir");
    let file = assertion_file(dir.path(), "a", CANARY.as_bytes(), 0o600);
    for echoed in [format!("alice ({CANARY})"), format!("bob ({TOKEN})")] {
        let door = Door::spawn(vec![with_operator(&echoed)]);
        let out = door.run(&[(ENV_FILE, file.to_str().expect("path"))], &["agents"]);
        assert!(
            !text(&out.stderr).contains("operator:"),
            "{}",
            text(&out.stderr)
        );
        assert_no_secret(&out, &["agents"], "embedded echo");
    }

    // A label that echoes a credential is dropped.
    let dir = tempfile::tempdir().expect("dir");
    let file = assertion_file(dir.path(), "a", CANARY.as_bytes(), 0o600);
    for echoed in [CANARY, TOKEN] {
        let door = Door::spawn(vec![with_operator(echoed)]);
        let out = door.run(&[(ENV_FILE, file.to_str().expect("path"))], &["agents"]);
        assert_no_secret(&out, &["agents"], "echoed label");
    }
}

// ─── reply-code mapping ──────────────────────────────────────────────────────────────────

#[test]
fn the_new_door_replies_have_distinct_typed_messages_and_leak_nothing() {
    let dir = tempfile::tempdir().expect("dir");
    let file = assertion_file(dir.path(), "a", CANARY.as_bytes(), 0o600);
    let env = [(ENV_FILE, file.to_str().expect("path"))];
    // `detail` text a hostile or buggy daemon might send must not be printed for these.
    let leak = "alice@example.test target=spirit-x exists";
    let cases: [(u16, String, i32, &str); 4] = [
        (
            401,
            r#"{"error":"unauthorized"}"#.to_owned(),
            77,
            "HTTP 401",
        ),
        (
            403,
            format!(r#"{{"error":"operator_forbidden","detail":"{leak}"}}"#),
            77,
            "operator_forbidden (HTTP 403)",
        ),
        (
            503,
            format!(r#"{{"error":"operator_verifier_unavailable","detail":"{leak}"}}"#),
            75,
            "operator authorization is unavailable (HTTP 503)",
        ),
        (
            500,
            format!(
                r#"{{"error":"operator_audit_failed","detail":"{leak}","operation_id":"01J9ZZZZZZZZZZZZZZZZZZZZZZ"}}"#
            ),
            74,
            "operator audit failure (HTTP 500)",
        ),
    ];
    let mut messages = Vec::new();
    for (status, body, exit, needle) in cases {
        let door = Door::spawn(vec![reply(status, &body)]);
        let argv = ["pause", "probe"];
        let out = door.run(&env, &argv);
        let stderr = text(&out.stderr);
        assert_eq!(out.status.code(), Some(exit), "{status}: {stderr}");
        assert!(stderr.contains(needle), "{status}: {stderr}");
        assert!(
            !stderr.contains("alice") && !stderr.contains("spirit-x"),
            "{status}: {stderr}"
        );
        assert!(out.stdout.is_empty(), "{status}: nothing on stdout");
        assert_no_secret(&out, &argv, &format!("status {status}"));
        messages.push(stderr);
    }
    assert!(
        messages[3].contains("operation_id 01J9ZZZZZZZZZZZZZZZZZZZZZZ")
            && messages[3].contains("do not assume a retry is safe"),
        "{}",
        messages[3]
    );
    for (i, a) in messages.iter().enumerate() {
        for b in &messages[i + 1..] {
            assert_ne!(a, b, "the four replies share one message");
        }
    }

    // A pre-existing busy 503 keeps its meaning.
    let door = Door::spawn(vec![reply(503, r#"{"error":"busy"}"#)]);
    let out = door.run(&env, &["pause", "probe"]);
    assert_eq!(out.status.code(), Some(75));
    assert!(
        text(&out.stderr).contains("worker pool is saturated"),
        "{}",
        text(&out.stderr)
    );
}
