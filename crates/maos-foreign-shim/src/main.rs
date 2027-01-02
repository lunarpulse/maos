//! `maos-foreign-shim` — PID 1 of a foreign agent's container (Story 38.5).
//!
//! It is mounted read-only into an image that need not have a libc, so it is linked statically and built from the
//! standard library alone. It makes itself unreadable to the agent, opens the frame stream on the run's proxy
//! socket, and only then starts the agent with three pipes and no other descriptor. It exits when the agent does, or
//! when the stream is lost.
//!
//! `maos-foreign-shim [SOCKET]`: the socket defaults to `/proxy/egress.sock`.
// maos-control: foreign_launch

#[cfg(target_os = "linux")]
mod agent;
#[cfg(target_os = "linux")]
mod forward;
// The Host's half of the wire is the library's.
#[cfg(target_os = "linux")]
#[allow(dead_code)]
mod wire;

use std::process::ExitCode;

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    agent::main()
}

/// A foreign agent's container is a Linux one; elsewhere the workspace builds and this does nothing.
#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("shim: runs on Linux only");
    ExitCode::FAILURE
}
