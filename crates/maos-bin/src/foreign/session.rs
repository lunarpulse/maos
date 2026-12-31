//! The Host's end of one foreign run's frame stream (Story 38.5): the handshake with the shim, then the agent's
//! messages in and out. Nothing read here is trusted beyond the channel it arrived on: a frame names no run, and an
//! `exit` frame is advice, since the Host confirms an exit through its container custody.

use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use maos_foreign_shim::wire::{self, Ack};

use super::gate::{refuse as refusal, ForeignRefusal};
use super::launch::{CODE_EXECUTABLE, CODE_HANDSHAKE};

/// Messages the Host has not taken yet; past this the agent waits.
const UNREAD: usize = 64;

/// What the shim says after the handshake.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// One message from the agent's stdout.
    Message(Vec<u8>),
    /// The agent's stderr so far. The text never crosses.
    Stderr { bytes: u64, lines: u64 },
    /// The agent's exit status.
    Exit(i32),
    /// The stream is gone, or carried what the shim never sends: the run is over.
    Lost,
}

pub struct Session {
    writer: Mutex<UnixStream>,
    events: Mutex<Receiver<Event>>,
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
        let (send, events) = sync_channel(UNREAD);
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
                            Event::Stderr {
                                bytes: number(0),
                                lines: number(8),
                            }
                        }
                        Ok(Some((wire::EXIT, code))) if code.len() == 4 => {
                            Event::Exit(i32::from_be_bytes([code[0], code[1], code[2], code[3]]))
                        }
                        _ => break,
                    };
                    if send.send(event).is_err() {
                        break;
                    }
                }
                let _ = reader.shutdown(Shutdown::Both);
                lost();
                let _ = send.send(Event::Lost);
            })
            .map_err(|_| failed("the stream reader could not start"))?;
        Ok(Self {
            writer: Mutex::new(stream),
            events: Mutex::new(events),
        })
    }

    /// Send one message to the agent's stdin.
    ///
    /// # Errors
    /// A message above the frame bound, or a lost stream.
    pub fn send(&self, message: &[u8]) -> io::Result<()> {
        let mut writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        wire::write_frame(&mut *writer, wire::AGENT_IN, message)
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
        let writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = writer.shutdown(Shutdown::Both);
    }
}
