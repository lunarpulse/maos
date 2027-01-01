//! The Host's end of one foreign run's frame stream (Story 38.5): the handshake with the shim, then the agent's
//! messages in and out. Nothing read here is trusted beyond the channel it arrived on: a frame names no run, and an
//! `exit` frame is advice, since the Host confirms an exit through its container custody.

use std::io::{self, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use maos_foreign_shim::wire::{self, Ack};

use super::gate::{refuse as refusal, ForeignRefusal};
use super::launch::{CODE_EXECUTABLE, CODE_HANDSHAKE};

/// Messages the Host has not taken yet; past this the agent waits.
pub(super) const UNREAD: usize = 64;

/// The longest the queue may stay full before the run is given up. Nobody who still serves the run leaves it so, and
/// until it has room the end of the stream cannot be seen.
const SATURATED: Duration = Duration::from_secs(5);

/// What the shim says after the handshake.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// One message from the agent's stdout.
    Message(Vec<u8>),
    /// The agent's exit status.
    Exit(i32),
    /// The stream is gone, or carried what the shim never sends: the run is over.
    Lost,
}

/// The longest one message to the agent may take to leave.
const SEND_DEADLINE: Duration = Duration::from_secs(10);

/// The agent's stderr so far, as counts. The text never crosses.
#[derive(Debug, Default)]
pub struct Stderr {
    pub bytes: AtomicU64,
    pub lines: AtomicU64,
}

/// A write that must be done by `by`, however slowly the other end takes it.
struct Deadline<'a> {
    stream: &'a UnixStream,
    by: Instant,
}

impl Write for Deadline<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let left = self.by.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.stream.set_write_timeout(Some(left))?;
        let mut stream = self.stream;
        stream.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Queue `event`, waiting at most [`SATURATED`] for room. `false`: nobody takes the events any more.
fn queue(send: &SyncSender<Event>, mut event: Event) -> bool {
    let by = Instant::now() + SATURATED;
    loop {
        event = match send.try_send(event) {
            Ok(()) => return true,
            Err(TrySendError::Disconnected(_)) => return false,
            Err(TrySendError::Full(event)) => event,
        };
        if Instant::now() >= by {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub struct Session {
    writer: Mutex<UnixStream>,
    /// The same stream, shut down without waiting for a send in progress.
    cutter: UnixStream,
    events: Mutex<Receiver<Event>>,
    stderr: Arc<Stderr>,
}

impl Session {
    /// Check the nonce, send `ack` and wait for the shim to say the agent runs, all before `by`. `lost` runs once,
    /// when the stream ends.
    ///
    /// # Errors
    /// [`CODE_EXECUTABLE`] when the program could not be started, else [`CODE_HANDSHAKE`].
    pub fn open(
        mut stream: UnixStream,
        nonce: &str,
        ack: &Ack,
        by: Instant,
        lost: impl FnOnce() + Send + 'static,
    ) -> Result<Self, ForeignRefusal> {
        let failed = |why: &str| refusal(CODE_HANDSHAKE, why);
        let read = |stream: &mut UnixStream| {
            let left = by.saturating_duration_since(Instant::now());
            stream.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
            wire::read_frame(stream)
        };
        match read(&mut stream) {
            Ok(Some((wire::HELLO, answer))) if answer == nonce.as_bytes() => {}
            _ => return Err(failed("the shim did not answer the nonce")),
        }
        wire::write_frame(&mut stream, wire::ACK, &ack.encode())
            .map_err(|_| failed("the acknowledgement could not be sent"))?;
        match read(&mut stream) {
            Ok(Some((wire::AGENT_ERR_COUNT, totals))) if totals == [0; 16] => {}
            Ok(Some((wire::EXIT, code))) if code == wire::EXIT_SPAWN.to_be_bytes() => {
                return Err(refusal(
                    CODE_EXECUTABLE,
                    "the image has no such program, or it cannot run",
                ))
            }
            Ok(Some((wire::EXIT, code))) if code == wire::EXIT_ROOTS.to_be_bytes() => {
                return Err(failed("a granted root could not be made"))
            }
            _ => return Err(failed("the shim did not start the agent")),
        }
        stream
            .set_read_timeout(None)
            .map_err(|_| failed("the stream could not be set up"))?;
        let mut reader = stream
            .try_clone()
            .map_err(|_| failed("the stream could not be set up"))?;
        let cutter = stream
            .try_clone()
            .map_err(|_| failed("the stream could not be set up"))?;
        let (send, events) = sync_channel(UNREAD);
        let stderr = Arc::new(Stderr::default());
        let counted = Arc::clone(&stderr);
        std::thread::Builder::new()
            .name("maos-foreign-frames".into())
            .spawn(move || {
                loop {
                    let event = match wire::read_frame(&mut reader) {
                        Ok(Some((wire::AGENT_OUT, message))) => Event::Message(message),
                        Ok(Some((wire::AGENT_ERR_COUNT, totals))) if totals.len() == 16 => {
                            let number = |at: usize| {
                                let mut bytes = [0; 8];
                                bytes.copy_from_slice(&totals[at..at + 8]);
                                u64::from_be_bytes(bytes)
                            };
                            // Kept, not queued: a chatty agent cannot fill the queue with them.
                            counted.bytes.store(number(0), Ordering::Release);
                            counted.lines.store(number(8), Ordering::Release);
                            continue;
                        }
                        Ok(Some((wire::EXIT, code))) if code.len() == 4 => {
                            Event::Exit(i32::from_be_bytes([code[0], code[1], code[2], code[3]]))
                        }
                        _ => break,
                    };
                    if !queue(&send, event) {
                        break;
                    }
                }
                let _ = reader.shutdown(Shutdown::Both);
                lost();
                // A full queue is read to its end and then found closed, which says the same.
                let _ = send.try_send(Event::Lost);
            })
            .map_err(|_| failed("the stream reader could not start"))?;
        Ok(Self {
            writer: Mutex::new(stream),
            cutter,
            events: Mutex::new(events),
            stderr,
        })
    }

    /// The agent's stderr counts.
    #[must_use]
    pub fn stderr(&self) -> &Stderr {
        &self.stderr
    }

    /// Send one message to the agent's stdin.
    ///
    /// # Errors
    /// A message above the frame bound, or a lost stream.
    pub fn send(&self, message: &[u8]) -> io::Result<()> {
        let writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        let mut out = Deadline {
            stream: &writer,
            by: Instant::now() + SEND_DEADLINE,
        };
        let sent = wire::write_frame(&mut out, wire::AGENT_IN, message);
        if sent.is_err() {
            // Part of a frame may have left: nothing can follow it.
            self.cut();
        }
        sent
    }

    /// The next event, or `None` after `timeout` with none.
    pub fn recv(&self, timeout: Duration) -> Option<Event> {
        let events = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        match events.recv_timeout(timeout) {
            Ok(event) => Some(event),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Event::Lost),
        }
    }

    /// End the stream; the shim, and with it the container's first process, exits.
    pub fn cut(&self) {
        let _ = self.cutter.shutdown(Shutdown::Both);
    }
}
