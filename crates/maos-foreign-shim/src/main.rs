//! `maos-foreign-shim` — PID 1 of a foreign agent's container (Story 38.5).
//!
//! It is mounted read-only into an image that need not have a libc, so it is linked statically and built from the
//! standard library alone. It makes itself unreadable to the agent, opens the frame stream on the run's proxy
//! socket, and only then starts the agent with three pipes and no other descriptor. It exits when the agent does, or
//! when the stream is lost.
//!
//! `maos-foreign-shim [SOCKET]`: the socket defaults to `/proxy/egress.sock`.
// maos-control: foreign_launch

mod forward;
// The Host's half of the wire is the library's.
#[allow(dead_code)]
mod wire;

use std::ffi::{c_long, c_ulong};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use wire::{Ack, Wire, EXIT_ROOTS, EXIT_SPAWN};

const SOCKET: &str = "/proxy/egress.sock";
/// The longest response head of the upgrade.
const MAX_HEAD: usize = 4096;
/// The exit status of a shim that could not complete its start.
const FAILED: u8 = 70;

extern "C" {
    fn prctl(option: i32, ...) -> i32;
    fn syscall(number: c_long, ...) -> c_long;
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
}

/// `PR_SET_DUMPABLE`.
const PR_SET_DUMPABLE: i32 = 4;
/// `close_range(2)`, the same number on every architecture.
const SYS_CLOSE_RANGE: c_long = 436;
const CLOSE_RANGE_CLOEXEC: u32 = 4;
/// `PR_SET_CHILD_SUBREAPER`: orphans of the agent's tree become this process's children, as they do for PID 1.
const PR_SET_CHILD_SUBREAPER: i32 = 36;
const SIGKILL: i32 = 9;
/// Messages for the agent's stdin not yet written; past this the agent is not reading and the run ends.
const UNWRITTEN: usize = 16;

/// The agent runs as this process's user; a non-dumpable process keeps its environment, memory and descriptors from
/// it. As a child subreaper it also inherits every orphan of the agent's tree.
#[allow(unsafe_code)]
fn hide() -> io::Result<()> {
    let (off, on, none): (c_ulong, c_ulong, c_ulong) = (0, 1, 0);
    // SAFETY: both options take integers only and change this process alone.
    let done = unsafe {
        prctl(PR_SET_DUMPABLE, off, none, none, none) == 0
            && prctl(PR_SET_CHILD_SUBREAPER, on, none, none, none) == 0
    };
    if !done {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Reap one child, waiting for it: its pid and exit status (`128 + signal` when killed). `None` with no child left.
#[allow(unsafe_code)]
fn reap() -> Option<(i32, i32)> {
    loop {
        let mut status = 0;
        // SAFETY: `status` outlives the call.
        let pid = unsafe { waitpid(-1, &mut status, 0) };
        if pid > 0 {
            let signal = status & 0x7f;
            let code = if signal == 0 {
                (status >> 8) & 0xff
            } else {
                128 + signal
            };
            return Some((pid, code));
        }
        if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return None;
        }
    }
}

/// Kill whatever the agent left running, so no descendant keeps a pipe open or goes on speaking for it. A killed
/// parent's children become ours, so this repeats until there are none.
#[allow(unsafe_code)]
fn end_descendants() {
    let own = std::process::id();
    loop {
        let Ok(processes) = std::fs::read_dir("/proc") else {
            return;
        };
        for process in processes.flatten() {
            let Some(pid) = process
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<i32>().ok())
            else {
                continue;
            };
            let Ok(stat) = std::fs::read_to_string(process.path().join("stat")) else {
                continue;
            };
            // `pid (command) state ppid …`: the command may hold anything, so read after its last parenthesis.
            let parent = stat
                .rsplit_once(')')
                .and_then(|(_, rest)| rest.split_whitespace().nth(1))
                .and_then(|ppid| ppid.parse::<u32>().ok());
            if parent == Some(own) {
                // SAFETY: a signal to a child of this process, which it has not yet reaped.
                unsafe { kill(pid, SIGKILL) };
            }
        }
        if reap().is_none() {
            return;
        }
    }
}

/// Every descriptor above the three pipes closes at `exec`.
#[allow(unsafe_code)]
fn only_stdio(command: &mut Command) {
    let close = || {
        // SAFETY: a system call over integers, safe between fork and exec.
        let done = unsafe { syscall(SYS_CLOSE_RANGE, 3_u32, u32::MAX, CLOSE_RANGE_CLOEXEC) };
        if done != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    };
    // SAFETY: the closure only makes that system call.
    unsafe { command.pre_exec(close) };
}

fn main() -> ExitCode {
    if let Err(error) = hide() {
        eprintln!("shim: cannot make itself non-dumpable: {error}");
        return ExitCode::from(FAILED);
    }
    let socket = std::env::args()
        .skip(1)
        .find(|argument| argument != "--")
        .map_or_else(|| PathBuf::from(SOCKET), PathBuf::from);
    match run(&socket) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("shim: {error}");
            ExitCode::from(FAILED)
        }
    }
}

/// The one writer of the stream.
type Stream = Arc<Mutex<UnixStream>>;

fn send(stream: &Stream, kind: u8, payload: &[u8]) -> io::Result<()> {
    let mut stream = stream.lock().unwrap_or_else(PoisonError::into_inner);
    wire::write_frame(&mut *stream, kind, payload)
}

fn run(socket: &Path) -> io::Result<u8> {
    let (mut inbound, ack) = handshake(socket)?;
    if let Err(error) = make_roots(&ack) {
        refuse(&inbound, EXIT_ROOTS)?;
        return Err(error);
    }
    let listener = TcpListener::bind(&ack.listen)?;
    let route = forward::Route {
        socket: socket.to_path_buf(),
        provider: ack.provider,
        bearer: ack.bearer,
    };
    thread::Builder::new().spawn(move || forward::serve(listener, route))?;

    let (program, arguments) = ack
        .command
        .split_first()
        .ok_or_else(|| io::Error::other("no command to start"))?;
    let mut command = Command::new(program);
    command
        .args(arguments)
        .env_clear()
        .envs(ack.env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    only_stdio(&mut command);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            // Only a program that is not there or cannot run is the image's fault (`ENOEXEC` is 8).
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
            ) || error.raw_os_error() == Some(8)
            {
                refuse(&inbound, EXIT_SPAWN)?;
            }
            return Err(io::Error::other(format!("cannot start the agent: {error}")));
        }
    };
    let (Some(mut stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(io::Error::other("the agent has no pipes"));
    };

    let stream: Stream = Arc::new(Mutex::new(inbound.get_ref().try_clone()?));
    // The first frame after the acknowledgement says the agent is running.
    send(&stream, wire::AGENT_ERR_COUNT, &[0; 16])?;
    let mode = ack.wire;
    // The stream is read by a thread that never waits on the agent, so a lost stream is always seen: the process
    // exits, and as PID 1 takes the container with it.
    let (messages, unwritten) = sync_channel::<Vec<u8>>(UNWRITTEN);
    thread::Builder::new().spawn(move || loop {
        match wire::read_frame(&mut inbound) {
            Ok(Some((wire::AGENT_IN, message))) => {
                if messages.try_send(message).is_err() {
                    std::process::exit(i32::from(FAILED));
                }
            }
            _ => std::process::exit(i32::from(FAILED)),
        }
    })?;
    thread::Builder::new().spawn(move || {
        let mut closed = false;
        for mut message in unwritten {
            if mode == Wire::Lines {
                message.push(b'\n');
            }
            // An agent that closed its stdin is given nothing more; its exit ends the run.
            closed = closed
                || stdin
                    .write_all(&message)
                    .and_then(|()| stdin.flush())
                    .is_err();
        }
    })?;
    let over = Arc::new(AtomicBool::new(false));
    let (out, ended) = (Arc::clone(&stream), Arc::clone(&over));
    let relay = thread::Builder::new()
        .spawn(move || relay_out(BufReader::new(stdout), mode, &out, &ended))?;
    let counted = Arc::clone(&stream);
    let errors = thread::Builder::new().spawn(move || count(stderr, &counted))?;

    // Every child is reaped, so orphans do not pile up while the agent runs.
    let agent = i32::try_from(child.id()).map_err(io::Error::other)?;
    let code = loop {
        match reap() {
            Some((pid, code)) if pid == agent => break code,
            Some(_) => {}
            None => return Err(io::Error::other("the agent was lost")),
        }
    };
    over.store(true, Ordering::Release);
    end_descendants();
    let relayed = relay
        .join()
        .map_err(|_| io::Error::other("the output relay panicked"))?;
    let _ = errors.join();
    relayed?;
    send(&stream, wire::EXIT, &code.to_be_bytes())?;
    Ok(u8::try_from(code).unwrap_or(FAILED))
}

/// Tell the Host why no agent will run, before the stream closes.
fn refuse(inbound: &BufReader<UnixStream>, code: i32) -> io::Result<()> {
    wire::write_frame(&mut inbound.get_ref(), wire::EXIT, &code.to_be_bytes())
}

/// An empty directory for each granted root name.
fn make_roots(ack: &Ack) -> io::Result<()> {
    for root in &ack.roots {
        if root.is_empty() || root == "." || root == ".." || root.contains('/') {
            return Err(io::Error::other("a root name is not one path segment"));
        }
        std::fs::create_dir_all(Path::new(&ack.roots_base).join(root))
            .map_err(|error| io::Error::other(format!("cannot create a granted root: {error}")))?;
    }
    Ok(())
}

/// Open the frame stream: the run's secret, the Host's nonce back, and the `ack`.
fn handshake(socket: &Path) -> io::Result<(BufReader<UnixStream>, Ack)> {
    let secret =
        std::env::var(wire::SECRET_ENV).map_err(|_| io::Error::other("no handshake secret"))?;
    if secret.is_empty() || !secret.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(io::Error::other("the handshake secret is malformed"));
    }
    std::env::remove_var(wire::SECRET_ENV);
    let mut stream = UnixStream::connect(socket)?;
    write!(
        stream,
        "POST {} HTTP/1.1\r\nHost: maos\r\nConnection: Upgrade\r\nUpgrade: {}\r\n{}: {secret}\r\n\r\n",
        wire::UPGRADE_PATH,
        wire::UPGRADE_PROTOCOL,
        wire::SECRET_HEADER,
    )?;
    let mut inbound = BufReader::new(stream);
    let nonce = accepted(&mut inbound)?;
    wire::write_frame(&mut inbound.get_ref(), wire::HELLO, nonce.as_bytes())?;
    match wire::read_frame(&mut inbound)? {
        Some((wire::ACK, payload)) => Ok((inbound, Ack::decode(&payload)?)),
        _ => Err(io::Error::other("the Host did not acknowledge")),
    }
}

/// Read the response head of the upgrade and return the Host's nonce.
fn accepted(inbound: &mut BufReader<UnixStream>) -> io::Result<String> {
    let mut head = String::new();
    let mut nonce = None;
    let mut line = String::new();
    loop {
        line.clear();
        let limit = (MAX_HEAD - head.len()) as u64;
        if inbound.by_ref().take(limit).read_line(&mut line)? == 0 || !line.ends_with('\n') {
            return Err(io::Error::other("the Host refused the frame stream"));
        }
        if head.is_empty() && !line.starts_with("HTTP/1.1 101 ") {
            return Err(io::Error::other("the Host refused the frame stream"));
        }
        head.push_str(&line);
        if line == "\r\n" {
            return nonce.ok_or_else(|| io::Error::other("the Host sent no nonce"));
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case(wire::NONCE_HEADER) {
                nonce = Some(value.trim().to_owned());
            }
        }
    }
}

/// Cut the agent's stdout into messages and send each. A message above the bound ends the run; one cut short by
/// the kill of whatever the agent left behind is dropped.
fn relay_out(
    mut stdout: impl BufRead,
    mode: Wire,
    stream: &Stream,
    over: &AtomicBool,
) -> io::Result<()> {
    loop {
        let message = match mode {
            Wire::Lines => next_line(&mut stdout),
            Wire::ContentLength => next_framed(&mut stdout),
        };
        match message {
            Ok(Some(message)) => send(stream, wire::AGENT_OUT, &message)?,
            Ok(None) => return Ok(()),
            Err(_) if over.load(Ordering::Acquire) => return Ok(()),
            Err(error) => {
                eprintln!("shim: the agent's output is refused: {error}");
                std::process::exit(i32::from(FAILED));
            }
        }
    }
}

fn too_long() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "a message above the bound")
}

fn cut_short() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "a message cut short")
}

/// The next line without its newline. An unterminated tail at the end of the stream is refused.
fn next_line(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    let read = input
        .take(wire::MAX_PAYLOAD as u64 + 1)
        .read_until(b'\n', &mut line)?;
    if read == 0 {
        return Ok(None);
    }
    if line.pop() != Some(b'\n') {
        return Err(if read > wire::MAX_PAYLOAD {
            too_long()
        } else {
            cut_short()
        });
    }
    Ok(Some(line))
}

/// The next `Content-Length` frame, headers included.
fn next_framed(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut message = Vec::new();
    let mut length = None;
    loop {
        let start = message.len();
        let limit = (wire::MAX_PAYLOAD - start) as u64;
        if input.take(limit).read_until(b'\n', &mut message)? == 0 {
            return if message.is_empty() {
                Ok(None)
            } else {
                Err(cut_short())
            };
        }
        let line = &message[start..];
        if line == b"\r\n" {
            break;
        }
        let line = std::str::from_utf8(line).map_err(|_| cut_short())?;
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<usize>().ok();
            }
        }
    }
    let length = length.ok_or_else(cut_short)?;
    let start = message.len();
    if length > wire::MAX_PAYLOAD - start {
        return Err(too_long());
    }
    message.resize(start + length, 0);
    input
        .read_exact(&mut message[start..])
        .map_err(|_| cut_short())?;
    Ok(Some(message))
}

/// Drain the agent's stderr and report only how much there was.
fn count(mut stderr: impl Read, stream: &Stream) {
    let (mut bytes, mut lines) = (0_u64, 0_u64);
    let mut chunk = [0; 4096];
    loop {
        match stderr.read(&mut chunk) {
            Ok(0) => return,
            Ok(read) => {
                bytes += read as u64;
                lines += chunk[..read].iter().filter(|b| **b == b'\n').count() as u64;
                let mut totals = [0; 16];
                totals[..8].copy_from_slice(&bytes.to_be_bytes());
                totals[8..].copy_from_slice(&lines.to_be_bytes());
                if send(stream, wire::AGENT_ERR_COUNT, &totals).is_err() {
                    return;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}
