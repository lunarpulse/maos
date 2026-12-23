//! The upstream policy of the proxy tests (Story 35.3): what the proxy admitted before it vetted
//! through `VettedAddrs`: a literal loopback address, and any name that answers public addresses.
//! Names resolve through the operating system, as the Host's bounded resolver does.
#![allow(dead_code)]

use maos_domain::outbound::{OutboundPolicy, ResolveFailed, ResolveHost, StreamPolicy};
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::Arc;

pub struct SystemResolver;

impl ResolveHost for SystemResolver {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
        (host, port)
            .to_socket_addrs()
            .map(|answers| answers.map(|address| address.ip()).collect())
            .map_err(|_| ResolveFailed)
    }
}

/// Strict base plus the literal-loopback admission the proxy tests' fixtures need.
pub fn outbound() -> StreamPolicy {
    StreamPolicy::new(
        OutboundPolicy::strict().allow_loopback_http(),
        Arc::new(SystemResolver),
    )
}
