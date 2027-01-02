#![cfg(all(target_os = "linux", feature = "network"))]

//! Story 38.5 — the launch path against a stub container runtime whose `start` runs the real embedded shim: an
//! admitted artifact, the Host's egress root, the run's gated proxy, the handshake, the agent's messages, one
//! provider request, the refusals and the stop. What only a real container shows (its mounts and posture) is not
//! shown here.

#[path = "support/foreign_38_2.rs"]
mod foreign;
#[path = "support/foreign_host_38.rs"]
mod rig;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use maos_acp::client::Stop;
use maos_bin::approval_hold::{ApprovalHold, SystemHoldClock};
use maos_bin::directed_task::{PeerTask, TaskRunner};
use maos_bin::egress::{worker_outbound_over, EgressHandle, Metering};
use maos_bin::egress_usage::ProviderKind;
use maos_bin::foreign::acp::{client, Policy};
use maos_bin::foreign::boot::{start, ForeignHost, ForeignRunner};
use maos_bin::foreign::files::Roots;
use maos_bin::foreign::gate::{ForeignLaunchArtifact, SHIM};
use maos_bin::foreign::launch::{
    launch_with, ForeignRun, LaunchDeps, Placement, Provider, CODE_EXECUTABLE, CODE_SHIM_DIGEST,
    CODE_WORKSPACE,
};
use maos_bin::foreign::session::Event;
use maos_bin::foreign::stop::ForeignRuns;
use maos_bin::task_attempt::{effect_key, AttemptContext, Effect};
use maos_domain::approval_hold::ApprovalVerdict;
use maos_domain::frame::EpistemicHaltPayload;
use maos_domain::halt::{HaltId, HaltState};
use maos_domain::host_grant::EgressDestination;
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::outbound::OutboundPolicy;
use maos_domain::outbound_declaration::Declarations;
use maos_kernel_core::capability::cap_policy::decision::TrustTier;
use maos_kernel_core::capability::cap_policy::{PolicyTable, PolicyTableInner};
use maos_kernel_core::halt::{HaltRegistry, PendingHaltMetadata};
use maos_kernel_core::iac::transparency_log::{FrameFilter, TransparencyLogAdapter};
use maos_kernel_core::security::sandbox::t3::spawn::launch_t3;
use tokio_util::sync::CancellationToken;

use foreign::{acp, FS, PIN};
use rig::{accepted, launch_runtime as runtime, Grant, Host};

const HOST_KEY: &str = "host-provider-key-9d1c";
const PID: u32 = 57;

/// A port for the shim to listen on. It is below the range the kernel takes ports for outgoing connections from, and
/// each test process has a stretch of its own: nothing takes it between this look and the shim's bind.
fn agent_port() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let stretch = u16::try_from(std::process::id() % 300).unwrap() * 64;
    loop {
        let port = 12_000 + stretch + NEXT.fetch_add(1, Ordering::Relaxed) % 64;
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

/// A loopback provider that answers every request and keeps what it was sent.
fn provider() -> (EgressDestination, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let record = Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 4096];
            while let Ok(read @ 1..) = stream.read(&mut chunk) {
                request.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&request).into_owned();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let length = head
                        .lines()
                        .find_map(|line| line.strip_prefix("Content-Length: "))
                        .and_then(|value| value.parse::<usize>().ok())
                        .unwrap_or(0);
                    if body.len() >= length {
                        break;
                    }
                }
            }
            record
                .lock()
                .unwrap()
                .push(String::from_utf8_lossy(&request).into_owned());
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
            );
        }
    });
    (format!("127.0.0.1:{port}").try_into().unwrap(), seen)
}

/// The agent: a shell that answers the Host's lines. `post` sends one provider request with a header of its own.
const AGENT: &str = r#"read -r a; echo "got $a"
read -r b; echo "home=$HOME base=$OPENAI_BASE_URL mine=$AGENT_FLAG"; ls -1 ROOTS
read -r c; p=${OPENAI_BASE_URL#http://127.0.0.1:}; p=${p%/v1}
exec 3<>/dev/tcp/127.0.0.1/$p
B='{"model":"m","max_tokens":1}'
printf 'POST /v1/chat/completions HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer agent-own\r\nContent-Length: %s\r\n\r\n%s' ${#B} "$B" >&3
head -n 1 <&3 | tr -d '\r'
read -r d"#;

/// An agent that speaks ACP: it answers each call with the id it was given, asks one permission during the turn
/// and puts a marker into everything it says.
const ACP_AGENT: &str = r#"while read -r line; do
[[ $line =~ \"id\":([0-9]+) ]] && id=${BASH_REMATCH[1]}
r() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$1" "$2"; }
case $line in
*'"method":"initialize"'*) r $id '{"protocolVersion":1}' ;;
*'"method":"session/new"'*) r $id '{"sessionId":"s"}' ;;
*'"method":"session/close"'*) r $id '{}' ;;
*'"method":"session/prompt"'*) turn=$id
printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"MARKER-answer"}}}}\n'
echo MARKER-stderr >&2
printf '{"jsonrpc":"2.0","id":500,"method":"session/request_permission","params":{"sessionId":"s","toolCall":{"toolCallId":"MARKER-call"},"options":[{"optionId":"MARKER-no","kind":"reject_once"}]}}\n' ;;
*MARKER-no*) r $turn '{"stopReason":"end_turn"}' ;;
esac
done"#;

struct Case {
    host: Host,
    artifact: Box<ForeignLaunchArtifact>,
    provider: EgressDestination,
    seen: Arc<Mutex<Vec<String>>>,
    egress: EgressHandle,
    log: Arc<TransparencyLogAdapter>,
    log_path: PathBuf,
    state_root: tempfile::TempDir,
    listen: String,
    roots: PathBuf,
    runtime: PathBuf,
    _root: CancellationToken,
}

impl Case {
    fn new() -> Self {
        Self::of(AGENT)
    }

    fn of(script_text: &str) -> Self {
        Self::at(script_text, provider())
    }

    fn at(
        script_text: &str,
        (destination, seen): (EgressDestination, Arc<Mutex<Vec<String>>>),
    ) -> Self {
        let mut host = Host::new();
        let roots = host.path("roots");
        let agent = script_text.replace("ROOTS", &roots.display().to_string());
        // The script is a file the fixture agent is told to read: an argument may be at most 256 bytes.
        let script = host.path("agent.sh");
        std::fs::write(&script, agent).unwrap();
        let manifest = acp(PIN, FS)
            .replace("command = \"bin/docker-agent\"", "command = \"bin/bash\"")
            .replace(
                "argv_prefix = [\"serve\", \"acp\", \"agent.yaml\"]",
                &format!("argv_prefix = [{:?}]", script.display().to_string()),
            )
            .replace(
                "protocol = \"acp\"\n",
                &format!("protocol = \"acp\"\negress = [\"{destination}\"]\n"),
            )
            .replace(
                "[cli_wrapper.acp.fs]",
                "[cli_wrapper.acp.env]\nAGENT_FLAG = \"on\"\n\n[cli_wrapper.acp.fs]",
            );
        let declarations = format!("worker_egress=http://{destination}");
        let grant = Grant {
            declared: Some(declarations.clone()),
            shim: SHIM,
            ..host.granted()
        };
        let package = host.package(1, &manifest, true);
        let artifact = accepted(host.judge(&grant, &package));

        let state_root = tempfile::tempdir().unwrap();
        std::fs::set_permissions(state_root.path(), std::fs::Permissions::from_mode(0o700))
            .unwrap();
        let log_path = host.path("audit.sqlite");
        let log = Arc::new(TransparencyLogAdapter::open(&log_path, 0).unwrap());
        let cancel = CancellationToken::new();
        let (egress, _task) = EgressHandle::start(
            host.path("home/.maos"),
            Arc::clone(&log),
            cancel.clone(),
            worker_outbound_over(
                OutboundPolicy::strict().allow_loopback_http(),
                &Declarations::parse(&declarations).unwrap(),
            ),
        )
        .unwrap();
        egress.bind_provider(destination.clone(), ProviderKind::OpenAi);
        let port = agent_port();
        let runtime = runtime(&host.path(""));
        Self {
            host,
            artifact,
            provider: destination,
            seen,
            egress,
            log,
            log_path,
            state_root,
            listen: format!("127.0.0.1:{port}"),
            roots,
            runtime,
            _root: cancel,
        }
    }

    fn launch(
        &self,
        artifact: &ForeignLaunchArtifact,
        workspace: Option<&Path>,
    ) -> Result<ForeignRun, maos_bin::foreign::gate::ForeignRefusal> {
        let policy = Arc::new(PolicyTable::new());
        let mut inner = PolicyTableInner::default();
        inner
            .trust_tier_floor
            .insert(TrustTier::Verified, SandboxTier::T0);
        policy.update(inner);
        let mut runtime = self.host.stub();
        runtime.path = self.runtime.clone();
        let deps = LaunchDeps {
            task: Default::default(),
            tie: Arc::default(),
            egress: &self.egress,
            log: Arc::clone(&self.log),
            policy,
            halts: Arc::new(HaltRegistry::new()),
            approvals: None,
            hold: Duration::from_millis(100),
            witnesses: vec![self.provider.clone()],
            runtime: runtime.clone(),
            spirit_pid: PID,
            providers: vec![Provider {
                destination: self.provider.clone(),
                kind: ProviderKind::OpenAi,
                key: HOST_KEY.into(),
            }],
            metering: Metering {
                task_ref: None,
                models: Vec::new(),
                subject: None,
            },
            state_root: self.state_root.path(),
            placement: Placement {
                listen: self.listen.clone(),
                roots_base: self.roots.display().to_string(),
            },
            workspace,
            start_deadline: Duration::from_secs(20),
            bearer_lifetime: maos_bin::foreign::launch::BEARER_LIFETIME,
        };
        launch_with(artifact, deps, |spec, image, command, mut context| {
            // The stub's container has no payload process of its own to watch.
            context.payload_pidfd = false;
            launch_t3(runtime, spec, image, command, context)
        })
    }

    fn rows(&self) -> Vec<(String, String)> {
        TransparencyLogAdapter::open_read_only(&self.log_path)
            .unwrap()
            .query_frames(FrameFilter::default())
            .unwrap()
            .into_iter()
            .map(|row| {
                (
                    row.intent,
                    String::from_utf8_lossy(&row.payload_redacted).into_owned(),
                )
            })
            .collect()
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.host.path("container/calls")).unwrap_or_default()
    }

    fn left_over(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.state_root.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_dir())
            .collect()
    }
}

fn line(run: &ForeignRun) -> String {
    match run.session.recv(Duration::from_secs(20)) {
        Some(Event::Message(message)) => String::from_utf8(message).unwrap(),
        other => panic!("expected a message, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_admitted_agent_starts_answers_and_reaches_its_provider_through_the_gate() {
    tokio::task::spawn_blocking(run_case).await.unwrap();
}

fn run_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::new();

    // Each refusal leaves no container running, no lease and no file.
    let refusal = case
        .launch(&case.artifact, Some(Path::new("/tmp")))
        .err()
        .expect("a workspace is refused");
    assert_eq!(refusal.code, CODE_WORKSPACE);
    let mut tampered = (*case.artifact).clone();
    tampered.shim_sha256[0] ^= 1;
    let refusal = case
        .launch(&tampered, None)
        .err()
        .expect("another shim is refused");
    assert_eq!(refusal.code, CODE_SHIM_DIGEST);
    assert!(!case.calls().contains("create"), "{}", case.calls());
    let mut absent = (*case.artifact).clone();
    absent.executable = "no/such/program".into();
    let refusal = case
        .launch(&absent, None)
        .err()
        .expect("a missing program is refused");
    assert_eq!(refusal.code, CODE_EXECUTABLE, "{}", refusal.detail);
    assert!(case.calls().contains("rm "), "{}", case.calls());
    assert_eq!(case.left_over(), Vec::<PathBuf>::new());

    let run = case.launch(&case.artifact, None).expect("the run starts");
    run.session.send(b"nonce-4471").unwrap();
    assert_eq!(line(&run), "got nonce-4471");
    run.session.send(b"env").unwrap();
    assert_eq!(
        line(&run),
        format!("home=/tmp base=http://{}/v1 mine=on", case.listen)
    );
    assert_eq!(line(&run), "project");
    run.session.send(b"post").unwrap();
    assert_eq!(line(&run), "HTTP/1.1 200 OK");

    let sent = case.seen.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "{sent:?}");
    let head = sent[0].split("\r\n\r\n").next().unwrap().to_owned();
    assert!(
        head.starts_with("POST /v1/chat/completions HTTP/1.1\r\n"),
        "{head}"
    );
    assert_eq!(
        head.lines()
            .filter(|line| line.to_ascii_lowercase().starts_with("authorization"))
            .collect::<Vec<_>>(),
        [format!("Authorization: Bearer {HOST_KEY}")]
    );
    let operation = head
        .lines()
        .find_map(|line| line.strip_prefix("X-Maos-Operation-Id: "))
        .expect("the witness is told the operation id")
        .to_owned();
    // The operation settles after the reply is relayed, which the agent's first line does not wait for.
    let by = Instant::now() + Duration::from_secs(10);
    let rows = loop {
        let rows = case.rows();
        let states: Vec<&str> = rows
            .iter()
            .filter(|(intent, payload)| intent.contains(".op.") && payload.contains(&operation))
            .map(|(intent, _)| intent.rsplit(':').next().unwrap())
            .collect();
        if states.len() >= 3 || Instant::now() >= by {
            assert_eq!(states, ["decided", "dispatched", "settled"]);
            break rows;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(rows
        .iter()
        .any(|(intent, _)| intent == &format!("foreign.{}:started", run.run_id)));
    assert!(rows
        .iter()
        .any(|(intent, _)| intent.ends_with(":unbudgeted")));
    for (intent, payload) in &rows {
        for secret in [HOST_KEY, "agent-own"] {
            assert!(!payload.contains(secret), "{intent}");
        }
    }

    // A lost stream stops the run: the container's process is killed from outside here.
    let shim = std::fs::read_to_string(case.host.path("container/running")).unwrap();
    assert!(std::process::Command::new("kill")
        .args(["-9", shim.trim()])
        .status()
        .unwrap()
        .success());
    let by = Instant::now() + Duration::from_secs(20);
    loop {
        match run.session.recv(Duration::from_millis(200)) {
            Some(Event::Lost) => break,
            _ => assert!(Instant::now() < by, "the stream stayed open"),
        }
    }
    assert!(!run.live.load(std::sync::atomic::Ordering::Acquire));
    let run_id = run.run_id.clone();
    run.stop();
    assert_eq!(case.left_over(), Vec::<PathBuf>::new());
    assert!(case
        .rows()
        .iter()
        .any(|(intent, _)| intent == &format!("foreign.{run_id}:stopped")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_launched_agent_holds_a_protocol_session_and_only_closed_values_are_journaled() {
    tokio::task::spawn_blocking(session_case).await.unwrap();
}

fn session_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(ACP_AGENT);
    let run = case.launch(&case.artifact, None).expect("the run starts");
    let mut client = client(
        &run,
        Policy::default(),
        None,
        Arc::new(HaltRegistry::new()),
        Arc::new(Roots::open(&case.artifact.fs_roots, Vec::new()).expect("roots")),
        Duration::from_secs(5),
    );
    client.initialize(true, true).expect("initialize");
    let session = client.new_session().expect("session");
    let turn = client
        .prompt(&session, "a task", Duration::from_secs(20))
        .expect("turn");
    assert_eq!(turn.stop, Some(Stop::EndTurn));
    assert_eq!(turn.answer, "MARKER-answer");
    client.close(session).expect("close");

    let rows = case.rows();
    let nouns: Vec<&str> = rows
        .iter()
        .filter_map(|(intent, _)| intent.strip_prefix(&format!("foreign.{}:", run.run_id)))
        .filter(|noun| noun.starts_with("acp."))
        .collect();
    assert_eq!(
        nouns,
        [
            "acp.initialized",
            "acp.session_started",
            "acp.prompt_sent",
            "acp.permission",
            "acp.update_counts",
            "acp.stop_reason",
        ]
    );
    for (intent, payload) in &rows {
        assert!(!payload.contains("MARKER"), "{intent}: {payload}");
    }
    assert!(run.stop());
}

/// An agent that reads a granted file, writes one, tries to leave its root and writes again.
const FILE_AGENT: &str = r#"while read -r line; do
[[ $line =~ \"id\":([0-9]+) ]] && id=${BASH_REMATCH[1]}
r() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$1" "$2"; }
f() { printf '{"jsonrpc":"2.0","id":%s,"method":"fs/%s","params":{"sessionId":"s",%s}}\n' "$1" "$2" "$3"; }
case $line in
*'"method":"initialize"'*) r $id '{"protocolVersion":1}' ;;
*'"method":"session/new"'*) r $id '{"sessionId":"s"}' ;;
*'"method":"session/prompt"'*) turn=$id
f 501 read_text_file '"path":"/tmp/roots/project/in.txt","line":2,"limit":1' ;;
*'"id":501,'*|*'"id":501}'*) got=$line
f 502 write_text_file '"path":"/tmp/roots/project/out.txt","content":"approved\n"' ;;
*'"id":502,'*|*'"id":502}'*) f 503 write_text_file '"path":"/tmp/roots/project/../escape","content":"x"' ;;
*'"id":503,'*|*'"id":503}'*) got=$got$line
f 504 write_text_file '"path":"/tmp/roots/project/in.txt","content":"denied"' ;;
*'"id":504,'*|*'"id":504}'*) printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":%s}}}}\n' "\"$(printf '%s' "$got" | tr -d '"\\')\""
r $turn '{"stopReason":"end_turn"}' ;;
esac
done"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_read_and_written_only_through_the_host_and_a_write_only_when_approved() {
    tokio::task::spawn_blocking(files_case).await.unwrap();
}

fn files_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(FILE_AGENT);
    let project = case.host.path("project");
    std::fs::write(project.join("in.txt"), "one\ntwo\nthree\n").unwrap();
    let approvals = ApprovalHold::open(
        Arc::clone(&case.log),
        Arc::new(SystemHoldClock),
        1,
        Box::new(|pid| (pid == PID).then(|| ("agent".to_owned(), 1, 1))),
    )
    .unwrap();
    let run = case.launch(&case.artifact, None).expect("the run starts");
    let roots = Arc::new(Roots::open(&case.artifact.fs_roots, Vec::new()).expect("roots"));
    let mut client = client(
        &run,
        Policy::Reject,
        Some(Arc::clone(&approvals)),
        Arc::new(HaltRegistry::new()),
        Arc::clone(&roots),
        Duration::from_secs(20),
    );
    // A human approves the first write asked for and denies the second.
    let human = {
        let approvals = Arc::clone(&approvals);
        let project = project.clone();
        std::thread::spawn(move || {
            for verdict in [ApprovalVerdict::Approve, ApprovalVerdict::Deny] {
                let by = Instant::now() + Duration::from_secs(20);
                let waiting = loop {
                    if let Some(waiting) = approvals.pending().unwrap().pop() {
                        break waiting;
                    }
                    assert!(Instant::now() < by, "no described write was held");
                    std::thread::sleep(Duration::from_millis(20));
                };
                assert_eq!(waiting.capability, "fs.write");
                // The operator is shown which file and how much.
                let shown = waiting.display.clone().expect("a described write");
                assert!(
                    shown.starts_with("write ") && shown.contains("/project/"),
                    "{shown}"
                );
                assert!(
                    waiting.approval_class.contains(":foreign-write:"),
                    "{}",
                    waiting.approval_class
                );
                assert!(!project.join("out.txt").exists() || verdict == ApprovalVerdict::Deny);
                approvals
                    .decide(&waiting.id, verdict, "operator", "review")
                    .unwrap();
            }
        })
    };
    client
        .initialize(roots.readable(), roots.writable())
        .expect("initialize");
    let session = client.new_session().expect("session");
    let turn = client
        .prompt(&session, "a task", Duration::from_secs(40))
        .expect("turn");
    human.join().unwrap();
    assert_eq!(turn.stop, Some(Stop::EndTurn));
    // The second line, and only it.
    assert!(turn.answer.contains("content:twon"), "{}", turn.answer);
    // A refusal says which rule it was: the agent's model reads it.
    assert!(
        turn.answer.contains("code:-32602") && turn.answer.contains("message:foreign_path_refused"),
        "{}",
        turn.answer
    );
    let written = std::fs::read_to_string(project.join("out.txt"))
        .unwrap_or_else(|_| panic!("turn {turn:?}; rows {:#?}", case.rows()));
    assert_eq!(written, "approved\n");
    assert_eq!(
        std::fs::read_to_string(project.join("in.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
    assert!(!case.host.path("escape").exists());

    // The path reaches the operator and no log row.
    for (intent, payload) in case.rows() {
        assert!(!payload.contains("out.txt"), "{intent}: {payload}");
    }

    let operations: Vec<(String, String)> = case
        .rows()
        .into_iter()
        .filter_map(|(intent, payload)| {
            let tail = intent.strip_prefix(&format!("foreign.{}.op.", run.run_id))?;
            assert!(
                !payload.contains("out.txt") && !payload.contains("approved"),
                "{payload}"
            );
            Some((tail.to_owned(), payload))
        })
        .collect();
    let states: Vec<&str> = operations.iter().map(|(tail, _)| tail.as_str()).collect();
    assert_eq!(
        states,
        [
            "1:decided",
            "1:settled",
            "2:decided",
            "2:dispatched",
            "2:settled",
            "3:refused",
            "4:decided",
            "4:refused",
        ]
    );
    drop(client);
    assert!(run.stop());
}

/// A turn that has all the time it needs.
fn far() -> Instant {
    Instant::now() + Duration::from_secs(60)
}

/// A halt of the test's Spirit, unresolved.
fn halt(halts: &HaltRegistry) -> HaltId {
    let halt = HaltId::new("halt-1").unwrap();
    halts
        .insert_pending_with_metadata(
            halt.clone(),
            HaltState::PendingResolution,
            PendingHaltMetadata {
                spirit_pid: PID,
                spirit_id: "acp-worker".into(),
                payload: EpistemicHaltPayload {
                    halt_id: "halt-1".into(),
                    tag: "test".into(),
                    value: 0.0,
                    threshold: None,
                    policy_id: String::new(),
                    derived_from: String::new(),
                },
                fired_ns: 0,
            },
        )
        .unwrap();
    halt
}

/// The Host's side of the file operations, asked directly.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_operation_is_logged_before_it_looks_and_judged_again_as_it_takes_effect() {
    tokio::task::spawn_blocking(direct_files_case)
        .await
        .unwrap();
}

fn direct_files_case() {
    use maos_acp::client::{AcpHost, FileError, FileReply};
    use maos_bin::foreign::operation_gate::{
        CODE_APPROVAL_EXPIRED, CODE_APPROVAL_REQUIRED, CODE_HALT_ACTIVE, CODE_LOG_UNAVAILABLE,
        CODE_RUN_NOT_LIVE,
    };
    use serde_json::json;
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(TASK_AGENT);
    let project = case.host.path("project");
    std::fs::write(project.join("in.txt"), "one\ntwo\n").unwrap();
    let approvals = ApprovalHold::open(
        Arc::clone(&case.log),
        Arc::new(SystemHoldClock),
        1,
        Box::new(|pid| (pid == PID).then(|| ("agent".to_owned(), 1, 1))),
    )
    .unwrap();
    let run = case.launch(&case.artifact, None).expect("the run starts");
    let roots = Arc::new(Roots::open(&case.artifact.fs_roots, Vec::new()).unwrap());
    let halts = Arc::new(HaltRegistry::new());
    let with = |hold| {
        client(
            &run,
            Policy::Reject,
            Some(Arc::clone(&approvals)),
            Arc::clone(&halts),
            Arc::clone(&roots),
            hold,
        )
    };
    let mut acp = with(Duration::from_secs(20));
    // A task that makes one request of its own, then one file operation: one sequence numbers both.
    acp.initialize(true, true).unwrap();
    let session = acp.new_session().unwrap();
    acp.prompt(&session, "want-post", Duration::from_secs(20))
        .unwrap();
    assert_eq!(case.seen.lock().unwrap().len(), 1);
    let host = &mut acp.host;
    let read = |extra: serde_json::Value| {
        let mut params = json!({ "path": "/tmp/roots/project/in.txt" });
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        params
    };
    let FileReply::Done(Ok(content)) = host.file(1, "fs/read_text_file", &read(json!({})), far())
    else {
        panic!("the read was refused");
    };
    assert_eq!(content["content"], "one\ntwo\n");
    let decided: Vec<String> = case
        .rows()
        .into_iter()
        .filter_map(|(intent, _)| Some(intent.split_once(".op.")?.1.to_owned()))
        .filter(|tail| tail.ends_with(":decided"))
        .collect();
    assert_eq!(decided, ["1:decided", "2:decided"]);

    // The protocol allows both words: `null` is no window, and line 0 is the first.
    for whole in [json!({ "line": null, "limit": null }), json!({ "line": 0 })] {
        let reply = host.file(1, "fs/read_text_file", &read(whole), far());
        let FileReply::Done(Ok(content)) = reply else {
            panic!("{reply:?}");
        };
        assert_eq!(content["content"], "one\ntwo\n");
    }
    // A window that is not one reads nothing.
    for bad in [
        json!({ "limit": -1 }),
        json!({ "limit": "1" }),
        json!({ "line": 1.5 }),
    ] {
        let reply = host.file(1, "fs/read_text_file", &read(bad), far());
        assert!(
            matches!(
                reply,
                FileReply::Done(Err(FileError::Refused("foreign_read_window_invalid")))
            ),
            "{reply:?}"
        );
    }

    let write =
        |path: &str| json!({ "path": format!("/tmp/roots/project/{path}"), "content": "new" });
    let refuse_rows = |state: &str| {
        rusqlite::Connection::open(&case.log_path)
            .unwrap()
            .execute_batch(&format!(
                "CREATE TRIGGER no_rows BEFORE INSERT ON transparency_log
                 WHEN NEW.intent LIKE '%:{state}'
                 BEGIN SELECT RAISE(ABORT, 'no'); END;"
            ))
            .unwrap();
    };
    let take_rows = || {
        rusqlite::Connection::open(&case.log_path)
            .unwrap()
            .execute_batch("DROP TRIGGER no_rows;")
            .unwrap();
    };
    // Without a decision row the directory is not looked for: the refusal is the log's, not the path's.
    refuse_rows("decided");
    let reply = host.file(1, "fs/write_text_file", &write("missing/x"), far());
    assert!(
        matches!(
            reply,
            FileReply::Done(Err(FileError::Refused(CODE_LOG_UNAVAILABLE)))
        ),
        "{reply:?}"
    );
    take_rows();
    let reply = host.file(1, "fs/write_text_file", &write("missing/x"), far());
    assert!(
        matches!(
            reply,
            FileReply::Done(Err(FileError::Refused("foreign_path_refused")))
        ),
        "{reply:?}"
    );

    // The text is there when the prompt is made, not put there afterwards.
    rusqlite::Connection::open(&case.log_path)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER no_blank BEFORE INSERT ON approval_hold
             WHEN NEW.display IS NULL BEGIN SELECT RAISE(ABORT, 'no'); END;",
        )
        .unwrap();
    // Four writes may wait. A fifth is refused, and its row says so.
    let tickets: Vec<u64> = (0..4)
        .map(
            |n| match host.file(1, "fs/write_text_file", &write(&format!("w{n}")), far()) {
                FileReply::Held(ticket) => ticket,
                other => panic!("{other:?}"),
            },
        )
        .collect();
    let before = case.rows().len();
    let reply = host.file(1, "fs/write_text_file", &write("w4"), far());
    assert!(
        matches!(
            reply,
            FileReply::Done(Err(FileError::Refused(CODE_APPROVAL_REQUIRED)))
        ),
        "{reply:?}"
    );
    let rows = case.rows();
    assert_eq!(rows.len(), before + 1);
    assert!(rows.last().unwrap().0.ends_with(":refused"), "{rows:?}");

    let approve = || {
        for waiting in approvals.pending().unwrap() {
            // Never decidable without the text that says what it is.
            assert!(waiting.display.is_some(), "{waiting:?}");
            approvals
                .decide(&waiting.id, ApprovalVerdict::Approve, "operator", "review")
                .unwrap();
        }
    };
    approve();
    // The file is written and the log does not take the outcome: no success is told and the run ends. The stop below
    // writes the row.
    refuse_rows("settled");
    let done = host.file_done(tickets[0]).unwrap();
    assert_eq!(done, Err(FileError::Ends(CODE_LOG_UNAVAILABLE)));
    assert_eq!(std::fs::read_to_string(project.join("w0")).unwrap(), "new");
    take_rows();
    let settled = format!(".op.{}:settled", tickets[0]);
    assert!(!case
        .rows()
        .iter()
        .any(|(intent, _)| intent.ends_with(&settled)));

    // A write waits no longer than its turn has: a yes after that writes nothing.
    let soon = Instant::now() + Duration::from_millis(200);
    let FileReply::Held(ticket) = host.file(1, "fs/write_text_file", &write("w6"), soon) else {
        panic!("the write was not held");
    };
    approve();
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(
        host.file_done(ticket),
        Some(Err(FileError::Refused(CODE_APPROVAL_EXPIRED)))
    );
    assert!(!project.join("w6").exists());

    // Under a halt nobody is asked for a write.
    halt(&halts);
    let asked = approvals.pending().unwrap().len();
    let reply = host.file(1, "fs/write_text_file", &write("w5"), far());
    assert!(
        matches!(
            reply,
            FileReply::Done(Err(FileError::Refused(CODE_HALT_ACTIVE)))
        ),
        "{reply:?}"
    );
    assert_eq!(approvals.pending().unwrap().len(), asked);
    halts.drain_for_spirit(PID);

    // What changes while the bytes are staged and the departure is recorded decides: the approval was good when
    // staging began. The log takes its time with that row.
    rusqlite::Connection::open(&case.log_path)
        .unwrap()
        .execute_batch(
            "CREATE VIEW slow AS WITH RECURSIVE c(x) AS
               (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 6000000) SELECT count(*) AS n FROM c;
             CREATE TRIGGER slow_rows BEFORE INSERT ON transparency_log
             WHEN NEW.intent LIKE '%:dispatched' BEGIN SELECT n FROM slow; END;",
        )
        .unwrap();
    let control = run.control();
    let staged = || {
        std::fs::read_dir(&project).unwrap().any(|entry| {
            let name = entry.unwrap().file_name();
            name.to_string_lossy().starts_with(".maos-write-")
        })
    };
    let changed =
        |host: &mut maos_bin::foreign::acp::RunHost, name: &str, change: &(dyn Fn() + Sync)| {
            let FileReply::Held(ticket) = host.file(1, "fs/write_text_file", &write(name), far())
            else {
                panic!("the write was not held");
            };
            approve();
            let (result, seen) = std::thread::scope(|scope| {
                let changer = scope.spawn(|| {
                    let by = Instant::now() + Duration::from_secs(10);
                    while !staged() && Instant::now() < by {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    change();
                    // The bytes were still waiting for their name: the change came in time to matter.
                    staged()
                });
                let result = host.file_done(ticket).expect("decided");
                (result, changer.join().unwrap())
            });
            assert!(seen, "{name}: the change came too late to test anything");
            assert!(!project.join(name).exists(), "{name} was written");
            assert!(!staged());
            result.unwrap_err()
        };
    let mut brief = with(Duration::from_millis(400));
    assert_eq!(
        changed(&mut brief.host, "late", &|| std::thread::sleep(
            Duration::from_millis(400)
        )),
        FileError::Refused(CODE_APPROVAL_EXPIRED)
    );
    drop(brief);
    assert_eq!(
        changed(&mut acp.host, "halted", &|| drop(halt(&halts))),
        FileError::Refused(CODE_HALT_ACTIVE)
    );
    halts.drain_for_spirit(PID);
    assert_eq!(
        changed(&mut acp.host, "fenced", &|| control.fence_gate()),
        FileError::Refused(CODE_RUN_NOT_LIVE)
    );
    // A row that the run's own thread could not write once the run was called stopped is not given up: the run is not
    // done until a later stop writes it, and the reason of the first stop stays.
    assert!(control.stop("operator"));
    assert!(control.is_stopped());
    refuse_rows("refused");
    let reply = acp
        .host
        .file(1, "fs/read_text_file", &json!({ "path": "/x" }), far());
    assert!(
        matches!(
            reply,
            FileReply::Done(Err(FileError::Ends(CODE_LOG_UNAVAILABLE)))
        ),
        "{reply:?}"
    );
    drop(acp);
    assert!(run.stop());
    assert!(!control.is_stopped(), "a row is missing");
    take_rows();
    let before = case.rows().len();
    assert!(control.stop("again"));
    assert!(control.is_stopped());
    let rows = case.rows();
    assert_eq!(rows.len(), before + 1);
    assert!(rows.last().unwrap().0.ends_with(":refused"));
    let stopped = rows.iter().find(|(intent, _)| intent.ends_with(":stopped"));
    assert!(stopped.unwrap().1.contains("\"operator\""), "{stopped:?}");
    let at = |end: &str| rows.iter().position(|(intent, _)| intent.ends_with(end));
    assert!(at(&settled).expect("the outcome is recorded") < at(":stopped").expect("stopped"));
}

/// A task that keeps asking for files fills the log up to a bound, which one last row names, and the run is over. The
/// count is the task's: the next one starts from nothing.
#[tokio::test(flavor = "multi_thread")]
async fn the_file_operations_of_a_task_are_bounded_and_the_last_row_says_so() {
    tokio::task::spawn_blocking(operations_case).await.unwrap();
}

fn operations_case() {
    use maos_acp::client::{AcpHost, FileError, FileReply};
    use maos_bin::foreign::acp::{CODE_OPERATIONS_EXHAUSTED, MAX_OPERATIONS};
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(TASK_AGENT);
    let run = case.launch(&case.artifact, None).expect("the run starts");
    let roots = Arc::new(Roots::open(&case.artifact.fs_roots, Vec::new()).unwrap());
    let halts = Arc::new(HaltRegistry::new());
    let hold = Duration::from_secs(1);
    let mut acp = client(&run, Policy::Reject, None, halts, roots, hold);
    let params = serde_json::json!({ "path": "/etc/passwd" });
    acp.initialize(true, true).unwrap();
    let _ = acp.host.file(1, "fs/read_text_file", &params, far());
    let session = acp.new_session().unwrap();
    acp.prompt(&session, "say it", Duration::from_secs(20))
        .unwrap();
    let mut ask = || acp.host.file(1, "fs/read_text_file", &params, far());
    for _ in 0..MAX_OPERATIONS {
        assert!(matches!(
            ask(),
            FileReply::Done(Err(FileError::Refused("foreign_path_refused")))
        ));
    }
    assert!(matches!(
        ask(),
        FileReply::Done(Err(FileError::Ends(CODE_OPERATIONS_EXHAUSTED)))
    ));
    let rows = case.rows();
    let last = rows.last().unwrap();
    assert!(
        last.0.ends_with(":refused") && last.1.contains(CODE_OPERATIONS_EXHAUSTED),
        "{last:?}"
    );
    drop(acp);
    assert!(run.stop());
}

/// An agent that asks for a write and then answers nothing, a cancel included.
const DEAF_AGENT: &str = r#"trap '' TERM
while read -r line; do
[[ $line =~ \"id\":([0-9]+) ]] && id=${BASH_REMATCH[1]}
r() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$1" "$2"; }
case $line in
*'"method":"initialize"'*) r $id '{"protocolVersion":1}' ;;
*'"method":"session/new"'*) r $id '{"sessionId":"s"}' ;;
*'"method":"session/prompt"'*)
printf '{"jsonrpc":"2.0","id":501,"method":"fs/write_text_file","params":{"sessionId":"s","path":"/tmp/roots/project/out.txt","content":"late"}}\n' ;;
esac
done"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_refuses_what_waits_and_ends_an_agent_that_ignores_the_cancel() {
    tokio::task::spawn_blocking(stop_case).await.unwrap();
}

fn stop_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(DEAF_AGENT);
    let project = case.host.path("project");
    let approvals = ApprovalHold::open(
        Arc::clone(&case.log),
        Arc::new(SystemHoldClock),
        1,
        Box::new(|pid| (pid == PID).then(|| ("agent".to_owned(), 1, 1))),
    )
    .unwrap();
    let run = case.launch(&case.artifact, None).expect("the run starts");
    let runs = Arc::new(ForeignRuns::default());
    runs.register(run.control());
    let shim = std::fs::read_to_string(case.host.path("container/running")).unwrap();
    let roots = Arc::new(Roots::open(&case.artifact.fs_roots, Vec::new()).expect("roots"));
    let mut client = client(
        &run,
        Policy::Reject,
        Some(Arc::clone(&approvals)),
        Arc::new(HaltRegistry::new()),
        Arc::clone(&roots),
        Duration::from_secs(20),
    );
    client.initialize(true, true).expect("initialize");
    let session = client.new_session().expect("session");
    // The operator revokes the run while its write waits.
    let operator = {
        let (approvals, runs, run_id) = (
            Arc::clone(&approvals),
            Arc::clone(&runs),
            run.run_id.clone(),
        );
        std::thread::spawn(move || {
            let by = Instant::now() + Duration::from_secs(20);
            let waiting = loop {
                if let Some(waiting) = approvals.pending().unwrap().pop() {
                    break waiting;
                }
                assert!(Instant::now() < by, "no write was held");
                std::thread::sleep(Duration::from_millis(20));
            };
            let started = Instant::now();
            assert_eq!(runs.stop_foreign_run(&run_id, "revoked"), Some(true));
            assert!(started.elapsed() < Duration::from_secs(10));
            // The approval arrives after the stop.
            let _ = approvals.decide(&waiting.id, ApprovalVerdict::Approve, "operator", "late");
            assert_eq!(runs.stop_foreign_run(&run_id, "revoked"), None);
        })
    };
    let ended = client.prompt(&session, "a task", Duration::from_secs(40));
    operator.join().unwrap();
    assert!(
        ended.map_or(true, |turn| turn.host_stopped),
        "the turn ran on"
    );
    assert!(!project.join("out.txt").exists());
    assert!(
        !std::process::Command::new("kill")
            .args(["-0", shim.trim()])
            .status()
            .unwrap()
            .success()
            || std::fs::read_to_string(format!("/proc/{}/stat", shim.trim()))
                .is_ok_and(|stat| stat.contains(") Z ")),
        "the container's process is still running"
    );
    let stopped = |rows: Vec<(String, String)>| {
        rows.into_iter()
            .filter(|(intent, _)| intent == &format!("foreign.{}:stopped", run.run_id))
            .count()
    };
    assert_eq!(stopped(case.rows()), 1);
    drop(client);
    let run_id = run.run_id.clone();
    assert!(run.stop());
    assert_eq!(
        case.rows()
            .iter()
            .filter(|(intent, _)| intent == &format!("foreign.{run_id}:stopped"))
            .count(),
        1
    );
    assert_eq!(case.left_over(), Vec::<PathBuf>::new());
}

/// An agent that asks for one write and ends its turn on whatever answer it gets.
const PATIENT_AGENT: &str = r#"while read -r line; do
[[ $line =~ \"id\":([0-9]+) ]] && id=${BASH_REMATCH[1]}
r() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$1" "$2"; }
case $line in
*'"method":"initialize"'*) r $id '{"protocolVersion":1}' ;;
*'"method":"session/new"'*) r $id '{"sessionId":"s"}' ;;
*'"method":"session/prompt"'*) turn=$id
printf '{"jsonrpc":"2.0","id":501,"method":"fs/write_text_file","params":{"sessionId":"s","path":"/tmp/roots/project/out.txt","content":"x"}}\n' ;;
*'"error"'*) r $turn '{"stopReason":"end_turn"}' ;;
esac
done"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_write_nobody_answers_gives_up_at_the_hold_bound() {
    tokio::task::spawn_blocking(expiry_case).await.unwrap();
}

fn expiry_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(PATIENT_AGENT);
    let approvals = ApprovalHold::open(
        Arc::clone(&case.log),
        Arc::new(SystemHoldClock),
        1,
        Box::new(|pid| (pid == PID).then(|| ("agent".to_owned(), 1, 1))),
    )
    .unwrap();
    let run = case.launch(&case.artifact, None).expect("the run starts");
    let roots = Arc::new(Roots::open(&case.artifact.fs_roots, Vec::new()).expect("roots"));
    let mut client = client(
        &run,
        Policy::Reject,
        Some(approvals),
        Arc::new(HaltRegistry::new()),
        roots,
        Duration::from_millis(600),
    );
    client.initialize(true, true).expect("initialize");
    let session = client.new_session().expect("session");
    let began = Instant::now();
    let turn = client
        .prompt(&session, "a task", Duration::from_secs(30))
        .expect("turn");
    assert_eq!(turn.stop, Some(Stop::EndTurn));
    assert!(!turn.deadline_passed && began.elapsed() < Duration::from_secs(15));
    assert!(!case.host.path("project").join("out.txt").exists());
    assert!(case
        .rows()
        .iter()
        .any(|(intent, payload)| intent.ends_with(".op.1:refused")
            && payload.contains("foreign_approval_expired")));
}

/// An ACP agent whose turn does what the prompt asks for.
const TASK_AGENT: &str = r#"s=0
while read -r line; do
[[ $line =~ \"id\":([0-9]+) ]] && id=${BASH_REMATCH[1]}
r() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$1" "$2"; }
say() { printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s%s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"%s"}}}}\n' "$s" "$1"; }
case $line in
*'"method":"initialize"'*) r $id '{"protocolVersion":1}' ;;
*'"method":"session/new"'*) s=$((s+1)); r $id "{\"sessionId\":\"s$s\"}" ;;
*'"method":"session/close"'*) echo "s$s" >>ROOTS.closed
[ -n "$late" ] && { late=; p=${OPENAI_BASE_URL#http://127.0.0.1:}; p=${p%/v1}
exec 3<>/dev/tcp/127.0.0.1/$p; printf 'GET /v1/models HTTP/1.1\r\nHost: x\r\n\r\n' >&3; head -n 1 <&3 >/dev/null; exec 3>&-; }
r $id '{}' ;;
*'"method":"session/cancel"'*) [ -n "$defy" ] && { defy=; p=${OPENAI_BASE_URL#http://127.0.0.1:}; p=${p%/v1}
exec 3<>/dev/tcp/127.0.0.1/$p; printf 'GET /v1/models HTTP/1.1\r\nHost: x\r\n\r\n' >&3; head -n 1 <&3 >/dev/null; exec 3>&-; }
r $turn '{"stopReason":"cancelled"}' ;;
*'"method":"session/prompt"'*) turn=$id
case $line in
*want-post*) p=${OPENAI_BASE_URL:-$ANTHROPIC_BASE_URL}; p=${p#http://127.0.0.1:}; p=${p%/v1}
exec 3<>/dev/tcp/127.0.0.1/$p
B='{"model":"m","max_tokens":1}'
printf 'POST /v1/chat/completions HTTP/1.1\r\nHost: x\r\nContent-Length: %s\r\n\r\n%s' ${#B} "$B" >&3
head -n 1 <&3 >/dev/null; exec 3>&-
say "COMPLETED in s$s"; r $id '{"stopReason":"end_turn"}' ;;
*want-leave*) p=${OPENAI_BASE_URL#http://127.0.0.1:}; p=${p%/v1}
exec 3<>/dev/tcp/127.0.0.1/$p
B='{"model":"m","max_tokens":1}'
printf 'POST /v1/chat/completions HTTP/1.1\r\nHost: x\r\nContent-Length: %s\r\n\r\n%s' ${#B} "$B" >&3
sleep 1; r $id '{"stopReason":"end_turn"}' ;;
*want-begin*) p=${OPENAI_BASE_URL#http://127.0.0.1:}; p=${p%/v1}
exec 4<>/dev/tcp/127.0.0.1/$p
printf 'POST /v1/chat/completions HTTP/1.1\r\nHost: x\r\nContent-Length: 30\r\n\r\n{"model":"m",' >&4
sleep 1; r $id '{"stopReason":"end_turn"}' ;;
*want-finish*) printf '"max_tokens":1}  ' >&4; head -n 1 <&4 >/dev/null; exec 4>&-
r $id '{"stopReason":"end_turn"}' ;;
*want-after*) p=${OPENAI_BASE_URL#http://127.0.0.1:}; p=${p%/v1}
( sleep 1; exec 5<>/dev/tcp/127.0.0.1/$p; printf 'GET /v1/models HTTP/1.1\r\nHost: x\r\n\r\n' >&5; head -n 1 <&5 ) >/dev/null 2>&1 &
r $id '{"stopReason":"end_turn"}' ;;
*want-closing*) late=1; r $id '{"stopReason":"end_turn"}' ;;
*want-refusal*) r $id '{"stopReason":"refusal"}' ;;
*want-tokens*) r $id '{"stopReason":"max_tokens"}' ;;
*want-requests*) r $id '{"stopReason":"max_turn_requests"}' ;;
*want-novel*) r $id '{"stopReason":"something_new"}' ;;
*want-cancel*) r $id '{"stopReason":"cancelled"}' ;;
*want-error*) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32603,"message":"secret detail"}}\n' $id ;;
*want-defy*) defy=1 ;;
*want-slow*) ;;
*want-exit*) exit 0 ;;
*) say "INPUT_REQUIRED FAILED in s$s"; r $id '{"stopReason":"end_turn"}' ;;
esac ;;
esac
done"#;

impl Case {
    fn foreign_host(&self) -> ForeignHost {
        let policy = Arc::new(PolicyTable::new());
        let mut inner = PolicyTableInner::default();
        inner
            .trust_tier_floor
            .insert(TrustTier::Verified, SandboxTier::T0);
        policy.update(inner);
        let mut runtime = self.host.stub();
        runtime.path = self.runtime.clone();
        let spawned = runtime.clone();
        ForeignHost {
            egress: self.egress.clone(),
            log: Arc::clone(&self.log),
            policy,
            halts: Arc::new(HaltRegistry::new()),
            approvals: None,
            hold: Duration::from_millis(100),
            permission: Policy::Reject,
            operation_id_header: false,
            runtime,
            state_root: self.state_root.path().to_path_buf(),
            providers: vec![Provider {
                destination: self.provider.clone(),
                kind: ProviderKind::OpenAi,
                key: HOST_KEY.into(),
            }],
            unkeyed: Vec::new(),
            protected: Vec::new(),
            placement: Placement {
                listen: self.listen.clone(),
                roots_base: self.roots.display().to_string(),
            },
            bearer_lifetime: maos_bin::foreign::launch::BEARER_LIFETIME,
            runs: Arc::default(),
            spawn: Arc::new(move |spec, image, command, mut context| {
                context.payload_pidfd = false;
                launch_t3(spawned.clone(), spec, image, command, context)
            }),
        }
    }

    /// The runner of a run of this case's agent.
    fn runner(&self, host: &ForeignHost, turn_budget: Duration) -> Arc<ForeignRunner> {
        let mut artifact = (*self.artifact).clone();
        artifact.turn_budget = turn_budget;
        start(
            host,
            artifact,
            PID,
            Arc::default(),
            Metering {
                task_ref: None,
                models: Vec::new(),
                subject: None,
            },
        )
        .expect("a started run")
    }
}

/// One attempt of a new task, as the pump gives it to a runner.
fn attempt(runner: &ForeignRunner, text: &str) -> (String, String, Result<String, &'static str>) {
    let task_id = ulid::Ulid::new().to_string();
    let attempt = ulid::Ulid::new();
    let class = runner.class_for("acp-worker", false, text);
    let context = AttemptContext {
        task_id: &task_id,
        attempt_id: attempt.to_bytes(),
        attempt_n: 1,
        effect_key: effect_key(&task_id, &class.id),
        class: &class,
    };
    let outcome = runner
        .run_attempt(&context, text, None)
        .map_err(|failure| failure.reason);
    (task_id, attempt.to_string(), outcome)
}

#[tokio::test(flavor = "multi_thread")]
async fn each_task_is_its_own_session_and_ends_by_the_stop_reason_table() {
    tokio::task::spawn_blocking(
        each_task_is_its_own_session_and_ends_by_the_stop_reason_table_case,
    )
    .await
    .unwrap();
}

fn each_task_is_its_own_session_and_ends_by_the_stop_reason_table_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(TASK_AGENT);
    let host = case.foreign_host();
    let runner = case.runner(&host, Duration::from_secs(20));
    let class = runner.class_for("acp-worker", false, "anything");
    assert_eq!(class.id, "foreign.acp-worker");
    assert_eq!(
        class.effect,
        Effect::Unknown,
        "a foreign task is never run again"
    );
    let peer = runner.run_peer(
        [0; 16],
        "say it",
        &PeerTask {
            peer: "west",
            intent: "directed_task",
        },
    );
    assert_eq!(peer.unwrap_err().reason, "peer_origin_unsupported");

    // State words in the answer are only answer text.
    let (_, _, first) = attempt(&runner, "say it");
    assert_eq!(first.unwrap(), "INPUT_REQUIRED FAILED in s1");
    let (task, id, posted) = attempt(&runner, "want-post");
    assert_eq!(posted.unwrap(), "COMPLETED in s2");
    for (text, reason) in [
        ("want-refusal", "inference_refused"),
        ("want-tokens", "no_answer"),
        ("want-requests", "no_answer"),
        ("want-novel", "no_answer"),
        ("want-cancel", "session_ended"),
        ("want-error", "no_answer"),
    ] {
        assert_eq!(attempt(&runner, text).2, Err(reason), "{text}");
    }
    // The run is still good for another task after all of them.
    assert_eq!(
        attempt(&runner, "again").2.unwrap(),
        "INPUT_REQUIRED FAILED in s9"
    );

    let rows = case.rows();
    let sessions = rows
        .iter()
        .filter(|(intent, _)| intent.ends_with(":acp.session_started"))
        .count();
    assert_eq!(sessions, 9);
    // Each was closed at the agent before the next began, the last one too.
    let closed = std::fs::read_to_string(case.host.path("roots.closed")).unwrap();
    let expected: Vec<String> = (1..=9).map(|n| format!("s{n}")).collect();
    assert_eq!(closed.lines().collect::<Vec<_>>(), expected);
    let operation: Vec<&(String, String)> = rows
        .iter()
        .filter(|(intent, _)| intent.contains(".op."))
        .collect();
    assert_eq!(
        operation
            .iter()
            .map(|(intent, _)| intent.rsplit(':').next().unwrap())
            .collect::<Vec<_>>(),
        ["decided", "dispatched", "settled"],
        "{operation:?}"
    );
    for (intent, payload) in &operation {
        assert!(
            payload.contains(&task) && payload.contains(&id),
            "{intent}: {payload}"
        );
    }
    assert!(!rows.iter().any(|(_, payload)| {
        payload.contains("INPUT_REQUIRED") || payload.contains("secret detail")
    }));
    runner.stop();
    assert_eq!(attempt(&runner, "after the stop").2, Err("session_ended"));
    assert!(case.calls().contains("rm "), "{}", case.calls());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_spent_turn_budget_and_a_gone_agent_end_their_tasks() {
    tokio::task::spawn_blocking(a_spent_turn_budget_and_a_gone_agent_end_their_tasks_case)
        .await
        .unwrap();
}

fn a_spent_turn_budget_and_a_gone_agent_end_their_tasks_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(TASK_AGENT);
    let host = case.foreign_host();
    let runner = case.runner(&host, Duration::from_secs(1));
    // The agent answers the cancel with `cancelled`: the budget is still what ended the task.
    assert_eq!(attempt(&runner, "want-slow").2, Err("deadline_exceeded"));
    assert_eq!(
        attempt(&runner, "again").2.unwrap(),
        "INPUT_REQUIRED FAILED in s2"
    );
    assert_eq!(attempt(&runner, "want-exit").2, Err("session_ended"));
    assert_eq!(attempt(&runner, "later").2, Err("session_ended"));
    assert!(
        case.rows()
            .iter()
            .any(|(intent, _)| intent.ends_with(":stopped")),
        "a run whose agent is gone is stopped"
    );
    runner.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_left_held_by_one_task_is_never_sent_afterwards() {
    tokio::task::spawn_blocking(left_request_case)
        .await
        .unwrap();
}

fn left_request_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(TASK_AGENT);
    let mut host = case.foreign_host();
    host.hold = Duration::from_secs(30);
    let halt = halt(&host.halts);
    let runner = case.runner(&host, Duration::from_secs(20));
    // The agent sends a request, which the halt holds, and ends its turn without waiting for it.
    let (task, _, outcome) = attempt(&runner, "want-leave");
    assert_eq!(outcome.unwrap(), "");
    host.halts.resolve(&halt, HaltState::Resumed).unwrap();
    attempt(&runner, "next task").2.unwrap();
    std::thread::sleep(Duration::from_millis(500));

    assert!(case.seen.lock().unwrap().is_empty(), "the request was sent");
    let operation: Vec<(String, String)> = case
        .rows()
        .into_iter()
        .filter(|(intent, _)| intent.contains(".op."))
        .collect();
    assert!(
        operation
            .iter()
            .any(|(intent, payload)| intent.ends_with(":refused")
                && payload.contains("foreign_hold_invalidated")),
        "{operation:?}"
    );
    for (intent, payload) in &operation {
        assert!(payload.contains(&task), "{intent}: {payload}");
    }
    runner.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idle_run_keeps_a_live_bearer() {
    tokio::task::spawn_blocking(idle_bearer_case).await.unwrap();
}

/// A task after the first lifetime of the bearer still reaches the provider.
fn idle_bearer_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(TASK_AGENT);
    let mut host = case.foreign_host();
    host.bearer_lifetime = Duration::from_millis(600);
    let runner = case.runner(&host, Duration::from_secs(20));
    std::thread::sleep(Duration::from_millis(1_500));
    attempt(&runner, "want-post").2.unwrap();
    assert_eq!(case.seen.lock().unwrap().len(), 1);
    runner.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_teardown_does_not_hold_the_registry() {
    tokio::task::spawn_blocking(slow_teardown_case)
        .await
        .unwrap();
}

/// While one run is being torn down, a run registers and another is looked up at once.
fn slow_teardown_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(TASK_AGENT);
    let host = case.foreign_host();
    std::fs::write(case.host.path("container/rm-slow"), "").unwrap();
    let runner = case.runner(&host, Duration::from_secs(20));
    let (runs, run_id) = (Arc::clone(&host.runs), runner.run_id().to_owned());
    let stopping = std::thread::spawn(move || runs.stop_foreign_run(&run_id, "slow"));
    let begun = Instant::now();
    let by = begun + Duration::from_secs(20);
    while !case.calls().contains("rm ") {
        assert!(Instant::now() < by, "the teardown never began");
        std::thread::sleep(Duration::from_millis(10));
    }
    let began = Instant::now();
    host.runs.register(runner.control());
    assert_eq!(host.runs.stop_pid(u32::MAX, "nobody"), None);
    assert!(
        began.elapsed() < Duration::from_millis(500),
        "{:?}",
        began.elapsed()
    );
    assert_eq!(stopping.join().unwrap(), Some(true));
    runner.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_is_of_the_task_it_was_begun_in_or_of_none() {
    tokio::task::spawn_blocking(begun_request_case)
        .await
        .unwrap();
}

fn begun_request_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(TASK_AGENT);
    let host = case.foreign_host();
    let runner = case.runner(&host, Duration::from_secs(20));
    let operations = || -> Vec<(String, String)> {
        case.rows()
            .into_iter()
            .filter(|(intent, _)| intent.contains(".op."))
            .collect()
    };
    // Begun in one task, its body finished in the next: it is the first one's, whose turn is over.
    let (begun, _, outcome) = attempt(&runner, "want-begin");
    outcome.unwrap();
    attempt(&runner, "want-finish").2.unwrap();
    assert!(case.seen.lock().unwrap().is_empty(), "the request was sent");
    let rows = operations();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0].1.contains("foreign_hold_invalidated"), "{rows:?}");
    assert!(rows[0].1.contains(&begun), "{rows:?}");
    // Begun while no task ran: nobody's.
    attempt(&runner, "want-after").2.unwrap();
    std::thread::sleep(Duration::from_millis(2_000));
    assert!(case.seen.lock().unwrap().is_empty(), "the request was sent");
    let rows = operations();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows[1].1.contains("foreign_outside_task"), "{rows:?}");
    assert!(!rows[1].1.contains("task_id"), "{rows:?}");
    // Begun while its task's session was being closed, after the turn: nobody's.
    attempt(&runner, "want-closing").2.unwrap();
    assert!(case.seen.lock().unwrap().is_empty(), "the request was sent");
    let rows = operations();
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(rows[2].1.contains("foreign_outside_task"), "{rows:?}");
    // The run still serves the next task.
    attempt(&runner, "want-post").2.unwrap();
    assert_eq!(case.seen.lock().unwrap().len(), 1);
    runner.stop();
}

/// The states of `rows` that say how far a run came.
fn run_states(case: &Case) -> Vec<String> {
    case.rows()
        .into_iter()
        .filter_map(|(intent, _)| {
            let state = intent
                .strip_prefix("foreign.")?
                .split_once(':')?
                .1
                .to_owned();
            matches!(state.as_str(), "started" | "ready" | "stopped").then_some(state)
        })
        .collect()
}

/// A start waits for another one on the same state directory, whose run has no owner file yet.
#[tokio::test(flavor = "multi_thread")]
async fn starts_on_one_state_directory_take_turns() {
    tokio::task::spawn_blocking(turns_case).await.unwrap();
}

fn turns_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(TASK_AGENT);
    let starting = std::fs::File::create(case.state_root.path().join("starting")).unwrap();
    starting.lock().unwrap();
    // What another start has made so far.
    let other = case.state_root.path().join("run-unowned");
    std::fs::create_dir(&other).unwrap();
    std::thread::scope(|scope| {
        let launched = scope.spawn(|| case.launch(&case.artifact, None).expect("the run starts"));
        std::thread::sleep(Duration::from_millis(500));
        assert!(other.exists(), "the other start's directory was removed");
        drop(starting);
        assert!(launched.join().unwrap().stop());
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn only_an_agent_that_initialized_is_recorded_ready() {
    tokio::task::spawn_blocking(ready_case).await.unwrap();
}

fn ready_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(&TASK_AGENT.replace("{\"protocolVersion\":1}", "{\"protocolVersion\":2}"));
    let metering = Metering {
        task_ref: None,
        models: Vec::new(),
        subject: None,
    };
    let host = case.foreign_host();
    let refusal = start(
        &host,
        (*case.artifact).clone(),
        PID,
        Arc::default(),
        metering,
    )
    .err()
    .expect("another protocol version is refused");
    assert_eq!(refusal.code, maos_acp::client::CODE_VERSION);
    let by = Instant::now() + Duration::from_secs(20);
    while run_states(&case).last().map(String::as_str) != Some("stopped") {
        assert!(Instant::now() < by, "{:?}", run_states(&case));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(run_states(&case), ["started", "stopped"]);

    let case = Case::of(TASK_AGENT);
    case.runner(&case.foreign_host(), Duration::from_secs(20))
        .stop();
    assert_eq!(run_states(&case), ["started", "ready", "stopped"]);
}

/// The operator's switch, and nothing else, has a run tell its loopback witness the operation id.
#[tokio::test(flavor = "multi_thread")]
async fn a_witness_is_told_the_operation_only_when_the_operator_says_so() {
    tokio::task::spawn_blocking(witness_case).await.unwrap();
}

fn witness_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    for told in [false, true] {
        let case = Case::of(TASK_AGENT);
        let mut host = case.foreign_host();
        host.operation_id_header = told;
        let runner = case.runner(&host, Duration::from_secs(20));
        attempt(&runner, "want-post").2.unwrap();
        let sent = case.seen.lock().unwrap().remove(0);
        assert_eq!(sent.contains("X-Maos-Operation-Id: "), told, "{sent}");
        runner.stop();
    }
}

/// An Anthropic endpoint takes the Host's key as an API key, not as a bearer.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_sends_each_provider_family_its_own_credential() {
    tokio::task::spawn_blocking(family_case).await.unwrap();
}

fn family_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    for (kind, header) in [
        (ProviderKind::OpenAi, "authorization: bearer "),
        (ProviderKind::Anthropic, "x-api-key: "),
    ] {
        let case = Case::of(TASK_AGENT);
        let mut host = case.foreign_host();
        host.providers[0].kind = kind;
        let runner = case.runner(&host, Duration::from_secs(20));
        attempt(&runner, "want-post").2.unwrap();
        let sent = case.seen.lock().unwrap().remove(0);
        let keyed: Vec<String> = sent
            .lines()
            .filter(|line| line.contains(HOST_KEY))
            .map(str::to_ascii_lowercase)
            .collect();
        assert_eq!(keyed, [format!("{header}{HOST_KEY}")], "{sent}");
        runner.stop();
    }
}

/// A turn that was cancelled, or has not come, is nobody's: a request the agent makes then is never sent.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_after_a_cancel_or_before_the_first_task_is_nobodys() {
    tokio::task::spawn_blocking(nobodys_case).await.unwrap();
}

fn nobodys_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let outside = |case: &Case| {
        assert!(case.seen.lock().unwrap().is_empty(), "the request was sent");
        let rows: Vec<String> = case
            .rows()
            .into_iter()
            .filter(|(intent, _)| intent.contains(".op."))
            .map(|(_, payload)| payload)
            .collect();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert!(rows[0].contains("foreign_outside_task"), "{rows:?}");
    };
    let case = Case::of(TASK_AGENT);
    let runner = case.runner(&case.foreign_host(), Duration::from_millis(300));
    assert_eq!(attempt(&runner, "want-defy").2, Err("deadline_exceeded"));
    outside(&case);
    runner.stop();

    let eager = TASK_AGENT.replace(
        "*'\"method\":\"initialize\"'*) r",
        "*'\"method\":\"initialize\"'*) p=${OPENAI_BASE_URL#http://127.0.0.1:}; p=${p%/v1}\n\
         exec 3<>/dev/tcp/127.0.0.1/$p; printf 'GET /v1/models HTTP/1.1\\r\\nHost: x\\r\\n\\r\\n' >&3\n\
         head -n 1 <&3 >/dev/null; exec 3>&-; r",
    );
    assert_ne!(eager, TASK_AGENT);
    let case = Case::of(&eager);
    let runner = case.runner(&case.foreign_host(), Duration::from_secs(20));
    outside(&case);
    runner.stop();
}

/// A stop that finds a request still connecting: the proxy knows that nothing of it was sent, and the log says so.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_stopped_while_it_connects_is_recorded_as_not_sent() {
    tokio::task::spawn_blocking(connecting_case).await.unwrap();
}

fn connecting_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    // A listener whose queue is full: a further connect gets no answer.
    let full = TcpListener::bind("127.0.0.1:0").unwrap();
    rustix::net::listen(&full, 0).unwrap();
    let address = full.local_addr().unwrap();
    let _queued: Vec<_> = (0..4)
        .map(|_| std::net::TcpStream::connect_timeout(&address, Duration::from_millis(100)))
        .collect();
    let destination = address.to_string().try_into().unwrap();
    let case = Case::at(TASK_AGENT, (destination, Arc::default()));
    let host = case.foreign_host();
    let runner = case.runner(&host, Duration::from_secs(20));
    let states = || -> Vec<String> {
        case.rows()
            .into_iter()
            .filter_map(|(intent, _)| Some(intent.split_once(".op.")?.1.to_owned()))
            .collect()
    };
    std::thread::scope(|scope| {
        let asked = scope.spawn(|| attempt(&runner, "want-post").2);
        let by = Instant::now() + Duration::from_secs(10);
        while states().len() < 2 {
            assert!(Instant::now() < by, "{:?}", states());
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(
            host.runs.stop_foreign_run(runner.run_id(), "test"),
            Some(true)
        );
        assert!(asked.join().unwrap().is_err());
    });
    assert_eq!(states(), ["1:decided", "1:dispatched", "1:refused"]);
    runner.stop();
}

/// A bearer that ran out before it was renewed cannot be brought back: the run ends instead of serving tasks that can
/// reach nothing, and says why.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_whose_bearer_ran_out_is_over() {
    tokio::task::spawn_blocking(lost_bearer_case).await.unwrap();
}

fn lost_bearer_case() {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let case = Case::of(TASK_AGENT);
    let mut host = case.foreign_host();
    host.bearer_lifetime = Duration::from_millis(1);
    let runner = case.runner(&host, Duration::from_secs(20));
    let by = Instant::now() + Duration::from_secs(10);
    while !runner.control().is_stopped() {
        assert!(Instant::now() < by, "the run goes on");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(runner.control().reason(), "bearer_lost");
    assert_eq!(attempt(&runner, "want-post").2, Err("session_ended"));
    runner.stop();
}
