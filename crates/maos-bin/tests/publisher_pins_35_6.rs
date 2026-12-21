//! Story 35.6 (AD-22, C-6) — under `maos serve`, an installed cast member with no anchored
//! publisher key refuses the whole Host `host_config_installed_refused` naming
//! `installed_publisher_unanchored`, exit 78, whether no pins file is configured or the file
//! anchors other names only. The anchored boots are the other installed-Spirit suites'.
#![cfg(feature = "network")]
#![forbid(unsafe_code)]

#[path = "../../../tests/harness/registry_20_1.rs"]
mod support;

use std::process::Stdio;
use std::time::{Duration, Instant};
use support::{anchor_fixture, example, publish, root, sibling, InProcessServer, Scratch};

const NAME: &str = "example-spirit-ts";

fn serve(scratch: &Scratch, config: &std::path::Path, pins: Option<&std::path::Path>) -> String {
    let log = scratch.0.join("serve.stderr");
    let mut command = scratch.command(std::path::Path::new(env!("CARGO_BIN_EXE_maos")));
    command
        .args(["serve", "--config"])
        .arg(config)
        .env("MAOS_NOTIFY_DISABLE", "1")
        .env("MAOS_REGISTRY_URI", "")
        .env("MAOS_REGISTRY_YANK_POLL_INTERVAL_S", "300")
        .env("MAOS_YANK_POLICY", "warn")
        .env(
            "MAOS_REPLAY_CASSETTE",
            root().join("crates/maos-journey-test/cassettes/j-butler/on-idle-halt.json"),
        )
        .env(
            "MAOS_OPERATOR_POLICY_FILE",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/operator-permit-all.cedar"
            ),
        )
        .env_remove("MAOS_PUBLISHER_PINS_FILE")
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&log).unwrap());
    if let Some(pins) = pins {
        command.env("MAOS_PUBLISHER_PINS_FILE", pins);
    }
    let mut child = command.spawn().expect("spawn maos serve");
    let until = Instant::now() + Duration::from_secs(90);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
            panic!(
                "maos serve did not refuse the Host:\n{}",
                std::fs::read_to_string(&log).unwrap_or_default()
            );
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let stderr = std::fs::read_to_string(&log).unwrap_or_default();
    assert_eq!(status.code(), Some(78), "{stderr}");
    stderr
}

/// AC4 (serve): no pins file, then a pins file that anchors only another name, each refuses the
/// Host naming the code.
#[test]
fn serve_refuses_a_host_whose_installed_spirit_is_unanchored() {
    let scratch = Scratch::new();
    let server = InProcessServer::start(&scratch);
    let published = publish(
        &scratch,
        &sibling("maos-spirit"),
        &server.addr,
        &example(&scratch),
    );
    assert!(
        published.status.success(),
        "{}",
        String::from_utf8_lossy(&published.stderr)
    );
    let install = scratch
        .command(&sibling("maosctl"))
        .args([
            "spirit",
            "install",
            &format!("{NAME}@0.1.0"),
            "--registry-uri",
            &format!("http://{}/mcp", server.addr),
        ])
        .output()
        .unwrap();
    assert!(
        install.status.success(),
        "{}",
        String::from_utf8_lossy(&install.stderr)
    );
    let init = scratch
        .command(std::path::Path::new(env!("CARGO_BIN_EXE_maos")))
        .args(["init", "--plain"])
        .output()
        .unwrap();
    assert!(init.status.success());
    let config = scratch.0.join("host.toml");
    std::fs::write(
        &config,
        format!("[host]\ninference_mode = 'replay'\n\n[[host.spirits]]\ninstalled = '{NAME}'\n"),
    )
    .unwrap();
    let unconfigured = serve(&scratch, &config, None);
    let other = anchor_fixture(&scratch, &["some-other-spirit"]);
    let elsewhere = serve(&scratch, &config, Some(&other));
    for stderr in [unconfigured, elsewhere] {
        assert!(
            stderr.contains("host_config_installed_refused")
                && stderr.contains("installed_publisher_unanchored"),
            "{stderr}"
        );
    }
}
