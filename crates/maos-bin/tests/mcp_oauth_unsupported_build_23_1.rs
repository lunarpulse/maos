#![cfg(all(feature = "network", not(feature = "online-adapters")))]

//! Story 23-1 AC7 — in a build without `online-adapters`
//! (`--no-default-features --features network,wasm-host`) an `_OAUTH_*` variable leaves that
//! server unconfigured with the typed code `oauth_unsupported_build`, and the static bearer
//! path still works. The OAuth client is not compiled into this build.

use maos_bin::mcp_oauth::{env_name, wire, EnvReader, SecretEnv};
use maos_domain::outbound_declaration::Declarations;
use maos_domain::ports::McpServer;

fn wired(vars: &[(&str, &str)], has_bearer: bool) -> Result<bool, &'static str> {
    let io = maos_domain::outbound::fixture::policed(std::sync::Arc::new(
        maos_kernel_core::api::IoSubsystemAdapter::new(),
    ));
    let secrets = maos_secrets::EnvSecretStore::new([]);
    wire(
        &io,
        &secrets,
        McpServer::Web,
        "https://mcp.example/mcp",
        has_bearer,
        EnvReader {
            read: &|name| {
                assert!(
                    !name.ends_with("_CLIENT_SECRET"),
                    "presence does not read the secret"
                );
                vars.iter()
                    .find(|(known, _)| *known == name)
                    .map(|(_, value)| (*value).into())
            },
            secret: vars
                .iter()
                .find(|(name, _)| name.ends_with("_CLIENT_SECRET"))
                .map_or(SecretEnv::Absent, |(_, value)| {
                    if value.is_empty() {
                        SecretEnv::Invalid
                    } else {
                        SecretEnv::Present
                    }
                }),
        },
        &Declarations::default(),
    )
    .map(|transport| transport.is_some())
}

#[test]
fn an_oauth_variable_leaves_the_server_unconfigured_with_a_typed_code() {
    for field in ["ISSUER", "CLIENT_ID", "ALLOW_PRIVATE", "CLIENT_SECRET"] {
        let name = env_name(McpServer::Web, field);
        assert_eq!(
            wired(&[(name.as_str(), "value")], false),
            Err("oauth_unsupported_build"),
            "{name}"
        );
        assert_eq!(
            wired(&[(name.as_str(), "value")], true),
            Err("oauth_unsupported_build"),
            "{name}: a bearer beside it does not rescue the server"
        );
        assert_eq!(
            wired(&[(name.as_str(), "")], true),
            Err("oauth_unsupported_build")
        );
    }
}

#[test]
fn the_static_bearer_path_is_untouched_without_oauth_variables() {
    assert_eq!(wired(&[], true), Ok(false));
    assert_eq!(wired(&[], false), Ok(false));
}

#[test]
fn the_offline_daemon_refuses_oauth_intent_but_still_sends_a_static_bearer() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let static_mcp = TcpListener::bind("127.0.0.1:0").unwrap();
    let oauth_mcp = TcpListener::bind("127.0.0.1:0").unwrap();
    static_mcp.set_nonblocking(true).unwrap();
    oauth_mcp.set_nonblocking(true).unwrap();
    let (static_addr, oauth_addr) = (
        static_mcp.local_addr().unwrap(),
        oauth_mcp.local_addr().unwrap(),
    );
    let static_uri = format!("http://{static_addr}/mcp");
    let oauth_uri = format!("http://{oauth_addr}/mcp");
    let served = std::thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(25);
        let socket = loop {
            match static_mcp.accept() {
                Ok((socket, _)) => break socket,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        Instant::now() < end,
                        "the static MCP server was not contacted"
                    );
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("accept failed: {error}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut socket = BufReader::new(socket);
        let mut line = String::new();
        socket.read_line(&mut line).unwrap();
        assert_eq!(line, "POST /mcp HTTP/1.1\r\n");
        let mut length = None;
        let mut authorized = false;
        loop {
            line.clear();
            assert_ne!(socket.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("Content-Length") {
                    length = Some(value.trim().parse::<usize>().unwrap());
                }
                if name.eq_ignore_ascii_case("Authorization") {
                    authorized = value.trim() == "Bearer offline-static-fixture";
                }
            }
        }
        assert!(authorized, "the static path sent its registered bearer");
        let mut body = vec![0; length.unwrap()];
        socket.read_exact(&mut body).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap()["method"],
            "tools/call"
        );
        let response = r#"{"jsonrpc":"2.0","id":1,"result":[]}"#;
        write!(
            socket.get_mut(),
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
            response.len(),
        )
        .unwrap();
    });
    let scratch = tempfile::tempdir().unwrap();
    let home = scratch.path();
    let stderr_path = home.join("daemon.stderr");
    let mut child = Command::new(env!("CARGO_BIN_EXE_maos"))
        .args(["run", "spirits/butler/manifest.toml", "--live", "--once"])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", home)
        .env("MAOS_HOME", home)
        .env("XDG_DATA_HOME", home.join("xdg"))
        .env("MAOS_OLLAMA_URL", "skip")
        .env("MAOS_SECRETS_BACKEND", "env")
        .env(
            "MAOS_OUTBOUND_PRIVATE",
            format!("mcp=http://{},mcp=http://{}", static_addr, oauth_addr),
        )
        .env("MAOS_MCP_CALENDAR_URI", static_uri)
        .env("MAOS_MCP_CALENDAR_BEARER", " offline-static-fixture ")
        .env("MAOS_MCP_SLACK_URI", oauth_uri)
        .env("MAOS_MCP_SLACK_BEARER", "must-not-fall-back")
        .env(
            env_name(McpServer::Slack, "CLIENT_SECRET"),
            "offline-secret-fixture",
        )
        .stdout(Stdio::null())
        .stderr(Stdio::from(std::fs::File::create(&stderr_path).unwrap()))
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(45);
    while child.try_wait().unwrap().is_none() {
        if oauth_mcp.accept().is_ok() {
            let _ = child.kill();
            let _ = child.wait();
            panic!("OAuth intent reached its configured static fallback");
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("offline daemon did not finish");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let stderr = std::fs::read_to_string(stderr_path).unwrap();
    assert!(stderr.contains("oauth_unsupported_build"));
    assert!(!stderr.contains("offline-secret-fixture"));
    assert!(
        matches!(oauth_mcp.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
    );
    served.join().unwrap();
}
