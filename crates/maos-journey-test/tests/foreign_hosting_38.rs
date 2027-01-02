#![cfg(target_os = "linux")]
//! Story 38.10 — the frozen real case: Docker Agent v1.174.0 in a container under the Host, against the corpus's own
//! backend on loopback, with no paid call. It needs rootless podman and the image `image/build.sh` of the corpus
//! builds, so it runs only where asked: `cargo test -p maos-journey-test --test foreign_hosting_38 -- --ignored`.

#[path = "../../maos-bin/tests/support/foreign_38_2.rs"]
mod foreign;
#[path = "../../maos-bin/tests/support/foreign_host_38.rs"]
mod rig;
#[path = "../../maos-bin/tests/support/foreign_root_38.rs"]
mod root;

use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_bin::directed_task::{DirectedTasks, TaskLimits, TaskState};
use maos_bin::egress_usage::ProviderKind;
use maos_bin::foreign::boot::spawn_container;
use maos_bin::foreign::launch::{Placement, Provider};
use maos_domain::host_grant::EgressDestination;
use maos_domain::outbound_declaration::Declarations;
use maos_domain::sandbox::ContainerRuntimeKind;
use maos_kernel_core::security::sandbox::t3::runtime_detect::ContainerRuntime;
use root::{operator_actor, task_store, Journal, Root};

const IMAGE: &str = "localhost/maos-real-case";
/// `agent.lock` of the corpus: the digest `image/build.sh` reproduces on every machine.
const DIGEST: &str = "9935487d11685bc70da8f8748292c4d707f14536c50739073fdd116a02cd36f9";
/// `expected/effects.json` of the corpus names the provider's authority.
const BACKEND: u16 = 18181;

fn corpus() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../maos-eval/fixtures/real-case-v1")
}

struct Backend {
    process: Child,
    log: PathBuf,
}

impl Backend {
    fn start(dir: &std::path::Path) -> Self {
        let log = dir.join("requests.jsonl");
        let process = Command::new("python3")
            .arg(corpus().join("backend/server.py"))
            .arg("--script")
            .arg(corpus().join("backend/turns/script.json"))
            .arg("--log")
            .arg(&log)
            .arg("--port")
            .arg(BACKEND.to_string())
            .spawn()
            .expect("python3 runs the corpus backend");
        let until = Instant::now() + Duration::from_secs(10);
        while std::net::TcpStream::connect(("127.0.0.1", BACKEND)).is_err() {
            assert!(Instant::now() < until, "the backend is not listening");
            std::thread::sleep(Duration::from_millis(50));
        }
        Self { process, log }
    }

    fn requests(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// The real agent, admitted from a signed package and the signed image lock, started in T3 by the Host, completes one
/// directed task against the corpus backend.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs rootless podman and the corpus image"]
async fn the_real_agent_starts_under_the_host_and_completes_a_task() {
    let dir = tempfile::tempdir().unwrap();
    let backend = Backend::start(dir.path());
    let authority = format!("127.0.0.1:{BACKEND}");

    let rig = rig::Host::new();
    foreign::write_lock_for(
        rig.dir.path(),
        false,
        IMAGE,
        hex::decode(DIGEST).unwrap().try_into().unwrap(),
    );
    let manifest = format!(
        r#"[cli_wrapper]
manifest_schema_version = 3
class_name = "agent"
class_version = "1.0.0"
command = "docker-agent"
argv_prefix = ["serve", "acp", "/agent.yaml"]
output_shape_version = "acp-v1"
protocol = "acp"
egress = ["{authority}"]

[cli_wrapper.posture]
stdio_shape = "json_rpc_over_stdio"
control_channel = "signals"
shutdown_signal = "SIGTERM"

[cli_wrapper.acp]
protocol_version = 1
image_pin = "{IMAGE}"
env = {{ TELEMETRY_ENABLED = "false", DOCKER_AGENT_HIDE_TELEMETRY_BANNER = "1", DOCKER_AGENT_NO_TOUR = "1" }}

[cli_wrapper.acp.fs]

[budget]
time_cap_seconds = 120

[sandbox]
tier = "T3"
"#
    );
    let declarations = Declarations::parse(&format!("worker_egress=http://{authority}"))
        .expect("the backend is declared");
    let mut root = Root::with(rig, &manifest, &declarations);
    root.runtime = ContainerRuntime {
        kind: ContainerRuntimeKind::Podman,
        path: "/usr/bin/podman".into(),
        version: "system".into(),
    };

    let mut host = root.host(spawn_container());
    host.runtime = root.runtime.clone();
    host.placement = Placement::container();
    let destination = EgressDestination::parse_granted(&authority).expect("the destination");
    host.egress
        .bind_provider(destination.clone(), ProviderKind::OpenAi);
    host.providers.push(Provider {
        destination,
        kind: ProviderKind::OpenAi,
        key: "synthetic-provider-key".into(),
    });

    let (_store, store) = task_store();
    let tasks = DirectedTasks::new(Arc::new(Journal::default()), store, TaskLimits::default());
    let spirits = root.boot_with(&host, &tasks, &declarations).await;
    assert_eq!(
        spirits.refusal_code("agent"),
        None,
        "{:?}",
        spirits.dispositions()["agent"]
    );

    let prompts: serde_json::Value =
        serde_json::from_slice(&std::fs::read(corpus().join("task/prompts.json")).unwrap())
            .unwrap();
    let prompt = prompts["over_budget"].as_str().unwrap().to_owned();
    let registry = Arc::clone(&tasks);
    let record =
        tokio::task::spawn_blocking(move || {
            let accepted = registry
                .accept(&operator_actor(), "agent", &prompt, None, None)
                .unwrap();
            let until = Instant::now() + Duration::from_secs(150);
            loop {
                if let Some(record) = registry.get(&accepted.task_id).unwrap().filter(|record| {
                    !matches!(record.state, TaskState::Queued | TaskState::Running)
                }) {
                    return record;
                }
                assert!(Instant::now() < until, "the task did not end");
                std::thread::sleep(Duration::from_millis(100));
            }
        })
        .await
        .unwrap();
    let requests = backend.requests();
    assert_eq!(record.state, TaskState::Completed, "{record:?}\n{requests}");
    assert_eq!(requests.lines().count(), 1, "{requests}");
    assert!(requests.contains("/v1/chat/completions"), "{requests}");
    spirits.join().await;
}
