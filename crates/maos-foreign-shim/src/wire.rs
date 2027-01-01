//! The frame stream between the Host and the shim of one foreign run. Both ends compile this file, and the shim is
//! built by `rustc` alone, so it uses the standard library only.
//!
//! The shim asks for the stream on the run's proxy socket (`POST /maos/frames/v1`) with the one-time secret of the
//! run. The Host answers `101` with a fresh nonce, the shim returns the nonce in `hello`, and the Host's `ack` then
//! carries the run's proxy bearer, what to start and what to prepare. A frame is a u32 big-endian length, one type
//! byte and the payload; the length counts the type byte and the payload.

use std::io::{self, Read, Write};

/// The route of the upgrade, on the run's proxy socket.
pub const UPGRADE_PATH: &str = "/maos/frames/v1";
/// The `Upgrade:` token.
pub const UPGRADE_PROTOCOL: &str = "maos-frames";
/// The request header that carries the run's one-time secret.
pub const SECRET_HEADER: &str = "X-Maos-Frame-Secret";
/// The response header that carries the Host's nonce.
pub const NONCE_HEADER: &str = "X-Maos-Frame-Nonce";
/// The variable of the shim's environment that carries the secret. It is spent once the handshake is done.
pub const SECRET_ENV: &str = "FOREIGN_SHIM_SECRET";

/// The longest payload of one frame.
pub const MAX_PAYLOAD: usize = 1 << 20;

pub const HELLO: u8 = 1;
pub const ACK: u8 = 2;
/// One message for the agent's stdin.
pub const AGENT_IN: u8 = 3;
/// One message from the agent's stdout.
pub const AGENT_OUT: u8 = 4;
/// What the agent wrote to stderr, as totals: u64 bytes, u64 lines. The text never crosses.
pub const AGENT_ERR_COUNT: u8 = 5;
/// The agent's exit status as an i32. Advisory: the Host confirms an exit through its container custody.
pub const EXIT: u8 = 6;

/// Sent in `exit` instead of the first `agent_err_count` when no agent will run: a granted root could not be made,
/// or the program could not be started.
pub const EXIT_ROOTS: i32 = 74;
pub const EXIT_SPAWN: i32 = 127;

/// How the agent's stdio is cut into messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wire {
    /// One line each way, without its newline (ACP).
    Lines,
    /// One `Content-Length` frame each way, headers included (ADR-032).
    ContentLength,
}

fn refused(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// Write one frame.
///
/// # Errors
/// A payload above [`MAX_PAYLOAD`], or the stream's error.
pub fn write_frame(out: &mut impl Write, kind: u8, payload: &[u8]) -> io::Result<()> {
    if payload.len() > MAX_PAYLOAD {
        return Err(refused("frame payload above the bound"));
    }
    let mut head = [0; 5];
    head[..4].copy_from_slice(&(payload.len() as u32 + 1).to_be_bytes());
    head[4] = kind;
    out.write_all(&head)?;
    out.write_all(payload)?;
    out.flush()
}

/// Read one frame, however the bytes arrive. `None` is the end of the stream between two frames.
///
/// # Errors
/// A frame cut short, a length of zero or above the bound, an unknown type, or the stream's error.
pub fn read_frame(input: &mut impl Read) -> io::Result<Option<(u8, Vec<u8>)>> {
    let mut head = [0; 5];
    let mut have = 0;
    while have < head.len() {
        match input.read(&mut head[have..]) {
            Ok(0) if have == 0 => return Ok(None),
            Ok(0) => return Err(refused("truncated frame")),
            Ok(n) => have += n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
    if length == 0 || length - 1 > MAX_PAYLOAD {
        return Err(refused("frame length outside the bound"));
    }
    if !(HELLO..=EXIT).contains(&head[4]) {
        return Err(refused("unknown frame type"));
    }
    let mut payload = vec![0; length - 1];
    input.read_exact(&mut payload).map_err(|error| {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            refused("truncated frame")
        } else {
            error
        }
    })?;
    Ok(Some((head[4], payload)))
}

/// What the Host tells the shim once it has answered the nonce.
#[derive(Clone, PartialEq, Eq)]
pub struct Ack {
    /// The run's scoped proxy bearer. It stays in the shim's memory.
    pub bearer: String,
    /// The `host:port` the agent's requests are routed to. Empty: the run has no provider.
    pub provider: String,
    /// Where the forwarder listens for the agent.
    pub listen: String,
    /// The directory the granted root names are made in, and the names.
    pub roots_base: String,
    pub roots: Vec<String>,
    /// The agent's whole environment.
    pub env: Vec<(String, String)>,
    /// The agent's program and arguments.
    pub command: Vec<String>,
    pub wire: Wire,
}

const BEARER: u8 = 1;
const PROVIDER: u8 = 2;
const LISTEN: u8 = 3;
const ROOTS_BASE: u8 = 4;
const ROOT: u8 = 5;
const ENV: u8 = 6;
const ARG: u8 = 7;
const WIRE: u8 = 8;

impl Ack {
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut put = |tag: u8, value: &[u8]| {
            out.push(tag);
            out.extend_from_slice(&(value.len() as u32).to_be_bytes());
            out.extend_from_slice(value);
        };
        put(BEARER, self.bearer.as_bytes());
        put(PROVIDER, self.provider.as_bytes());
        put(LISTEN, self.listen.as_bytes());
        put(ROOTS_BASE, self.roots_base.as_bytes());
        for root in &self.roots {
            put(ROOT, root.as_bytes());
        }
        for (name, value) in &self.env {
            put(ENV, format!("{name}={value}").as_bytes());
        }
        for argument in &self.command {
            put(ARG, argument.as_bytes());
        }
        put(
            WIRE,
            match self.wire {
                Wire::Lines => b"lines",
                Wire::ContentLength => b"content-length",
            },
        );
        out
    }

    /// # Errors
    /// Anything [`Ack::encode`] does not write.
    pub fn decode(mut bytes: &[u8]) -> io::Result<Self> {
        let mut ack = Self {
            bearer: String::new(),
            provider: String::new(),
            listen: String::new(),
            roots_base: String::new(),
            roots: Vec::new(),
            env: Vec::new(),
            command: Vec::new(),
            wire: Wire::Lines,
        };
        while !bytes.is_empty() {
            if bytes.len() < 5 {
                return Err(refused("truncated ack"));
            }
            let length = u32::from_be_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]) as usize;
            let (tag, rest) = (bytes[0], &bytes[5..]);
            if rest.len() < length {
                return Err(refused("truncated ack"));
            }
            let value = std::str::from_utf8(&rest[..length])
                .map_err(|_| refused("ack value is not UTF-8"))?
                .to_owned();
            bytes = &rest[length..];
            match tag {
                BEARER => ack.bearer = value,
                PROVIDER => ack.provider = value,
                LISTEN => ack.listen = value,
                ROOTS_BASE => ack.roots_base = value,
                ROOT => ack.roots.push(value),
                ENV => {
                    let (name, value) = value
                        .split_once('=')
                        .ok_or_else(|| refused("ack environment entry without a value"))?;
                    ack.env.push((name.to_owned(), value.to_owned()));
                }
                ARG => ack.command.push(value),
                WIRE if value == "lines" => ack.wire = Wire::Lines,
                WIRE if value == "content-length" => ack.wire = Wire::ContentLength,
                _ => return Err(refused("unknown ack field")),
            }
        }
        Ok(ack)
    }
}

/// The bearer never reaches a log through `Debug`.
impl std::fmt::Debug for Ack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ack")
            .field("provider", &self.provider)
            .field("roots", &self.roots)
            .field("command", &self.command)
            .field("wire", &self.wire)
            .finish_non_exhaustive()
    }
}
