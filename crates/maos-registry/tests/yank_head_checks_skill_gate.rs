#![forbid(unsafe_code)]
//! The registry client judges a yank list by its head: a list without one is refused (its
//! completeness cannot be judged), and so is a head below the list's own last entry.

use maos_domain::ports::mcp::{McpAttribution, McpCallResponse, McpError, McpTransportId};
use maos_domain::ports::registry::{RegistryError, YankEntry};
use maos_mcp::McpClient;
use maos_registry::client::McpSpiritRegistryClient;
use std::sync::Arc;

/// A registry that answers every `registry.yanks_since` with `body`.
struct Answers(serde_json::Value);

impl McpClient for Answers {
    fn call(
        &self,
        server: &str,
        tool: &str,
        _: serde_json::Value,
    ) -> Result<McpCallResponse, McpError> {
        Ok(McpCallResponse::new(
            self.0.clone(),
            false,
            McpAttribution::new(server.into(), McpTransportId::StreamableHttp, tool.into()),
        ))
    }
}

fn entry(sequence: u64) -> serde_json::Value {
    let mut entry = YankEntry::new("vetted".into(), "1.0.0".into(), 0, "withdrawn".into());
    entry.sequence = sequence;
    serde_json::to_value(entry).unwrap()
}

fn yanks(body: serde_json::Value) -> Result<maos_domain::ports::registry::YankList, RegistryError> {
    McpSpiritRegistryClient::new(Arc::new(Answers(body)), "registry".into()).yanks_since(0)
}

#[test]
fn a_list_without_a_head_is_refused() {
    let result = yanks(serde_json::json!({"entries": []}));
    assert!(
        matches!(result, Err(RegistryError::HeadMissing)),
        "{result:?}"
    );
}

#[test]
fn a_head_below_the_last_entry_is_refused() {
    let result = yanks(serde_json::json!({"entries": [entry(1), entry(2)], "head": 1}));
    assert!(
        matches!(
            result,
            Err(RegistryError::HeadBelowEntries {
                head: 1,
                sequence: 2
            })
        ),
        "{result:?}"
    );
}

#[test]
fn a_consistent_list_passes() {
    let list = yanks(serde_json::json!({"entries": [entry(1), entry(2)], "head": 2})).unwrap();
    assert_eq!(list.entries.len(), 2);
}
