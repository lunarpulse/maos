#![cfg(all(feature = "network", not(feature = "online-adapters")))]

//! Story 23-1 AC7 — in a build without `online-adapters`
//! (`--no-default-features --features network,wasm-host`) an `_OAUTH_*` variable leaves that
//! server unconfigured with the typed code `oauth_unsupported_build`, and the static bearer
//! path still works. The OAuth client is not compiled into this build.

use std::sync::Arc;

use maos_bin::mcp_oauth::{env_name, wire};
use maos_domain::ports::{IoSubsystemPort, McpServer};

fn wired(vars: &[(&str, &str)], has_bearer: bool) -> Result<bool, &'static str> {
    let io: Arc<dyn IoSubsystemPort> = Arc::new(maos_kernel_core::api::IoSubsystemAdapter::new());
    let secrets = maos_secrets::EnvSecretStore::new([]);
    wire(
        &io,
        &secrets,
        McpServer::Web,
        "https://mcp.example/mcp",
        has_bearer,
        &|name| {
            vars.iter()
                .find(|(known, _)| *known == name)
                .map(|(_, value)| (*value).to_owned())
        },
    )
    .map(|transport| transport.is_some())
}

#[test]
fn an_oauth_variable_leaves_the_server_unconfigured_with_a_typed_code() {
    for field in ["ISSUER", "CLIENT_ID", "ALLOW_PRIVATE"] {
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
    }
}

#[test]
fn the_static_bearer_path_is_untouched_without_oauth_variables() {
    assert_eq!(wired(&[], true), Ok(false));
    assert_eq!(wired(&[], false), Ok(false));
}
