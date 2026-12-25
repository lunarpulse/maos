//! Std-only primitives a crash harness uses to stop a real Host at a named point.
//!
//! Two ways to name the point, one way to stop: a Host built with the cargo feature `crash-points`
//! prints [`announce`]`(point)` on standard output and halts there ([`kill_at_crash_point`]); a Host
//! without hooks is watched through an event it already produces, such as a log row ([`kill_when`]).
//! Either way the harness then sends SIGKILL and reaps the process; nothing is asked of it politely.
//! A child that exits before the point, or never reaches it, is an error: the caller reports the case
//! `not_reached`, and no outcome of a run that did not reach its point is ever graded.

use std::io::{BufRead, BufReader};
use std::process::{Child, ExitStatus};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How often a watched condition is polled.
const POLL: Duration = Duration::from_millis(5);

#[derive(Debug, thiserror::Error)]
pub enum KillError {
    #[error("the child exited ({0}) before the point came")]
    ExitedEarly(String),
    #[error("the point did not come within {0:?}")]
    Timeout(Duration),
    #[error("the child has no standard output to watch (spawn it with Stdio::piped())")]
    NoStdout,
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// What a kill left behind.
#[derive(Debug)]
pub struct Killed {
    pub status: ExitStatus,
    /// The first line read that named the point, or the empty string for a watched condition.
    pub line: String,
}

/// The line a Host with hooks prints when it stops at `point`.
pub fn announce(point: &str) -> String {
    format!("crash-point {point}")
}

/// SIGKILL the child (on Unix `Child::kill` is SIGKILL) and reap it. Succeeds if it is already gone.
pub fn sigkill(child: &mut Child) -> std::io::Result<ExitStatus> {
    match child.kill() {
        Ok(()) => {}
        // `InvalidInput` is how std reports a child that already exited and was reaped.
        Err(e) if e.kind() == std::io::ErrorKind::InvalidInput => {}
        Err(e) => return Err(e),
    }
    child.wait()
}

/// Poll `ready` until it is true, then SIGKILL the child. `ready` runs every few milliseconds; the child
/// is checked for an early exit each time, so a Host that dies on its own is never reported as killed.
pub fn kill_when(
    child: &mut Child,
    timeout: Duration,
    mut ready: impl FnMut() -> bool,
) -> Result<Killed, KillError> {
    let until = Instant::now() + timeout;
    loop {
        if ready() {
            let status = sigkill(child)?;
            return Ok(Killed {
                status,
                line: String::new(),
            });
        }
        if let Some(status) = child.try_wait()? {
            return Err(KillError::ExitedEarly(status.to_string()));
        }
        if Instant::now() >= until {
            sigkill(child)?;
            return Err(KillError::Timeout(timeout));
        }
        std::thread::sleep(POLL);
    }
}

/// Wait for the child to print `wanted` on its standard output. The child's stdout is taken and a thread
/// reads it, so a silent child cannot block the deadline. On any error the child is SIGKILLed and reaped:
/// a failed attempt never leaves a Host running.
fn wait_for_line(child: &mut Child, wanted: &str, timeout: Duration) -> Result<String, KillError> {
    let stdout = child.stdout.take().ok_or(KillError::NoStdout)?;
    let (tx, rx) = mpsc::channel::<String>();
    // Detached on purpose: a grandchild that inherited the pipe can keep it open after the kill, and a join
    // would then wait for it. The thread ends when the pipe closes. It keeps reading after the wanted line
    // and after the receiver is gone, so a Host that is not killed (a fault point) never meets a closed pipe.
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { return };
            let _ = tx.send(line);
        }
    });
    let until = Instant::now() + timeout;
    let result = loop {
        let left = until.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left.min(Duration::from_millis(50))) {
            Ok(line) if line.trim_end() == wanted => break Ok(line),
            Ok(_) => continue,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if Instant::now() >= until {
                    break Err(KillError::Timeout(timeout));
                }
            }
            // The reader hung up: the pipe closed, so the child exited or closed its standard output.
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let how = match child.try_wait() {
                    Ok(Some(status)) => status.to_string(),
                    _ => "its standard output closed".to_owned(),
                };
                break Err(KillError::ExitedEarly(how));
            }
        }
    };
    if result.is_err() {
        let _ = sigkill(child);
    }
    result
}

/// Read the child's standard output until it prints the announce line of the kill point `point`, then
/// SIGKILL it. Use it for a `kill` point only; a `fault` point is never killed ([`wait_for_fault_point`]).
pub fn kill_at_crash_point(
    child: &mut Child,
    point: &str,
    timeout: Duration,
) -> Result<Killed, KillError> {
    let line = wait_for_line(child, &announce(point), timeout)?;
    let status = sigkill(child)?;
    Ok(Killed { status, line })
}

/// Wait until the child prints the announce line of the fault point `point` and leave it running: a fault
/// point injects an I/O error and the Host carries on, so the caller reads the outcome live, restarts the
/// Host cleanly once and reads it again. Returns the line.
pub fn wait_for_fault_point(
    child: &mut Child,
    point: &str,
    timeout: Duration,
) -> Result<String, KillError> {
    wait_for_line(child, &announce(point), timeout)
}
