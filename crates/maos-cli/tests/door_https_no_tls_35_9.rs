//! Story 35.9 (AC23) — a `maosctl` built without the `tls` feature refuses an https operator
//! door as a configuration error before any connection. Runs under `--no-default-features`.
#![cfg(not(feature = "tls"))]

use std::net::TcpListener;

use maos_cli::door_client::{self, DoorError, ENV_ENDPOINT};

#[test]
fn a_build_without_tls_refuses_an_https_endpoint_before_connecting() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    std::env::set_var(
        ENV_ENDPOINT,
        format!("https://{}", listener.local_addr().unwrap()),
    );
    let result = door_client::resolve_door();
    std::env::remove_var(ENV_ENDPOINT);
    match result {
        Err(DoorError::Config(message)) => assert!(message.contains("no TLS support"), "{message}"),
        _ => panic!("an https endpoint must be a configuration error without the tls feature"),
    }
    assert!(listener.accept().is_err(), "nothing connected");
}
