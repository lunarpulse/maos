//! Story 38.5 — the shim against a stand-in Host: handshake, roots, environment, descriptors, secrecy, relay,
//! forwarder, frame bounds and the lost stream. No container: the shim runs as an ordinary process.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use maos_foreign_shim::wire::{self, Ack, Wire};

const SECRET: &str = "0123456789abcdef";

struct Host {
    dir: tempfile::TempDir,
    listener: UnixListener,
}

impl Host {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let listener = UnixListener::bind(dir.path().join("egress.sock")).expect("bind");
        Self { dir, listener }
    }

    fn start(&self) -> Child {
        Command::new(env!("CARGO_BIN_EXE_maos-foreign-shim"))
            .arg("--")
            .arg(self.dir.path().join("egress.sock"))
            .env(wire::SECRET_ENV, SECRET)
            .stderr(Stdio::piped())
            .spawn()
            .expect("start the shim")
    }

    fn accept(&self) -> UnixStream {
        let (stream, _) = self.listener.accept().expect("accept");
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .expect("timeout");
        stream
    }

    fn ack(&self, command: &[&str]) -> Ack {
        Ack {
            bearer: "scoped-bearer".into(),
            provider: "provider.invalid:443".into(),
            listen: format!("127.0.0.1:{}", free_port()),
            roots_base: self.dir.path().join("roots").display().to_string(),
            roots: vec!["notes".into(), "work".into()],
            env: vec![("TELEMETRY_ENABLED".into(), "false".into())],
            command: command.iter().map(|s| (*s).to_owned()).collect(),
            wire: Wire::Lines,
        }
    }

    /// Run the Host's half of the handshake and send `ack`.
    fn open(&self, ack: &Ack) -> UnixStream {
        let mut stream = self.accept();
        let head = read_head(&mut stream);
        assert!(
            head.starts_with("POST /maos/frames/v1 HTTP/1.1\r\n"),
            "{head}"
        );
        assert!(
            head.contains(&format!("X-Maos-Frame-Secret: {SECRET}\r\n")),
            "{head}"
        );
        stream
            .write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: maos-frames\r\nX-Maos-Frame-Nonce: n0nce\r\n\r\n")
            .expect("101");
        let hello = wire::read_frame(&mut stream)
            .expect("hello")
            .expect("frame");
        assert_eq!(hello, (wire::HELLO, b"n0nce".to_vec()));
        wire::write_frame(&mut stream, wire::ACK, &ack.encode()).expect("ack");
        stream
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .expect("port")
        .local_addr()
        .expect("addr")
        .port()
}

fn read_head(stream: &mut UnixStream) -> String {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") {
        assert_eq!(stream.read(&mut byte).expect("head"), 1, "head cut");
        head.push(byte[0]);
    }
    String::from_utf8(head).expect("utf-8")
}

/// The frame that says the agent is running.
fn started(stream: &mut UnixStream) {
    let first = wire::read_frame(stream).expect("started").expect("frame");
    assert_eq!(first, (wire::AGENT_ERR_COUNT, vec![0; 16]));
}

/// The shim says why no agent runs, and closes.
fn no_agent(stream: &mut UnixStream, code: i32) {
    let said = wire::read_frame(stream).expect("exit").expect("frame");
    assert_eq!(said, (wire::EXIT, code.to_be_bytes().to_vec()));
    assert_eq!(wire::read_frame(stream).expect("closed"), None);
}

/// Everything until the shim closes the stream: the agent's lines, the last error counts and the exit status.
fn drain(stream: &mut UnixStream) -> (Vec<String>, Option<(u64, u64)>, Option<i32>) {
    let (mut lines, mut counts, mut exit) = (Vec::new(), None, None);
    while let Some((kind, payload)) = wire::read_frame(stream).expect("frame") {
        match kind {
            wire::AGENT_OUT => lines.push(String::from_utf8_lossy(&payload).into_owned()),
            wire::AGENT_ERR_COUNT => {
                let part =
                    |at: usize| u64::from_be_bytes(payload[at..at + 8].try_into().expect("8"));
                counts = Some((part(0), part(8)));
            }
            wire::EXIT => exit = Some(i32::from_be_bytes(payload[..4].try_into().expect("4"))),
            other => panic!("unexpected frame {other}"),
        }
    }
    (lines, counts, exit)
}

fn wait(child: &mut Child) -> std::process::ExitStatus {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait().expect("wait") {
            return status;
        }
        assert!(Instant::now() < deadline, "the shim did not exit");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_agent_gets_the_roots_the_environment_and_three_descriptors() {
    let host = Host::new();
    // A descriptor the shim inherits without close-on-exec must not reach the agent.
    let leak = std::fs::File::open(host.dir.path()).expect("open");
    // SAFETY: clears close-on-exec on a descriptor this test owns.
    assert_eq!(unsafe { libc_fcntl(leak.as_raw_fd(), 2, 0) }, 0);
    let mut shim = host.start();
    let roots = host.dir.path().join("roots").display().to_string();
    let script = format!(
        "ls -1 {roots}; echo cwd=$(readlink /proc/self/cwd); env | grep -v '^PWD=\\|^SHLVL=\\|^_=' | sort; for n in {{0..200}}; do [ -e /proc/$$/fd/$n ] && echo fd=$n; done; \
         if [ $(id -u) != 0 ]; then cat /proc/$PPID/environ >/dev/null 2>&1; echo environ=$?; fi; \
         echo one >&2; echo two >&2; read line; echo got=$line; exit 7"
    );
    let ack = host.ack(&["/bin/bash", "-c", &script]);
    let mut stream = host.open(&ack);
    started(&mut stream);
    wire::write_frame(&mut stream, wire::AGENT_IN, b"ping").expect("in");
    let (lines, counts, exit) = drain(&mut stream);
    let mut expected = vec![
        "notes",
        "work",
        // Not where the shim, or an image's `WORKDIR`, is.
        "cwd=/tmp",
        "TELEMETRY_ENABLED=false",
        "fd=0",
        "fd=1",
        "fd=2",
    ];
    // SAFETY: reads the caller's user id.
    if unsafe { libc_getuid() } != 0 {
        expected.push("environ=1");
    }
    expected.push("got=ping");
    assert_eq!(lines, expected);
    assert_eq!(counts, Some((8, 2)));
    assert_eq!(exit, Some(7));
    assert_eq!(wait(&mut shim).code(), Some(7));
}

extern "C" {
    #[link_name = "fcntl"]
    fn libc_fcntl(fd: i32, command: i32, ...) -> i32;
    #[link_name = "getuid"]
    fn libc_getuid() -> u32;
}

#[test]
fn a_provider_request_leaves_in_reverse_route_form_with_the_hosts_bearer_only() {
    let host = Host::new();
    let mut shim = host.start();
    let mut ack = host.ack(&[]);
    let port = ack.listen.rsplit(':').next().expect("port").to_owned();
    let script = format!(
        "exec 3<>/dev/tcp/127.0.0.1/{port}; printf 'POST /v1/chat/completions HTTP/1.1\\r\\nHost: 127.0.0.1\\r\\n\
         Authorization: Bearer agents-own\\r\\nAuthorization-Extra: x\\r\\nX-Api-Key: k\\r\\nContent-Type: a/b\\r\\n\
         Content-Length: 4\\r\\n\\r\\nbody' >&3; head -n 1 <&3 | tr -d '\\r'"
    );
    ack.command = vec!["/bin/bash".into(), "-c".into(), script];
    let mut stream = host.open(&ack);
    started(&mut stream);

    let (mut proxy, _) = host.listener.accept().expect("the forwarded request");
    proxy
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("timeout");
    let head = read_head(&mut proxy);
    let mut body = [0; 4];
    proxy.read_exact(&mut body).expect("body");
    proxy
        .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n")
        .expect("answer");
    drop(proxy);

    assert_eq!(
        head,
        "POST /provider.invalid:443/v1/chat/completions HTTP/1.1\r\nHost: provider.invalid:443\r\n\
         Authorization: Bearer scoped-bearer\r\nContent-Type: a/b\r\nContent-Length: 4\r\n\r\n"
    );
    assert_eq!(&body, b"body");
    let (lines, _, exit) = drain(&mut stream);
    assert_eq!(lines, ["HTTP/1.1 200 OK"]);
    assert_eq!(exit, Some(0));
    assert!(wait(&mut shim).success());
}

#[test]
fn a_length_framed_message_crosses_whole_in_both_directions() {
    let host = Host::new();
    let mut shim = host.start();
    // `cat` returns what it is given.
    let mut ack = host.ack(&["/bin/cat"]);
    ack.wire = Wire::ContentLength;
    let mut stream = host.open(&ack);
    started(&mut stream);
    let message = b"Content-Length: 3\r\n\r\nabc";
    // In two writes, so the shim reassembles it from fragments.
    let mut framed = Vec::new();
    wire::write_frame(&mut framed, wire::AGENT_IN, message).expect("frame");
    stream.write_all(&framed[..7]).expect("first");
    std::thread::sleep(Duration::from_millis(30));
    stream.write_all(&framed[7..]).expect("second");
    let back = wire::read_frame(&mut stream).expect("out").expect("frame");
    assert_eq!(back, (wire::AGENT_OUT, message.to_vec()));
    stream.shutdown(std::net::Shutdown::Both).expect("cut");
    assert_eq!(wait(&mut shim).code(), Some(70));
}

#[test]
fn a_cut_stream_ends_the_run_and_a_bad_frame_is_refused() {
    let host = Host::new();
    let mut shim = host.start();
    let ack = host.ack(&["/bin/sleep", "60"]);
    let stream = host.open(&ack);
    let started = Instant::now();
    drop(stream);
    assert_eq!(wait(&mut shim).code(), Some(70));
    assert!(started.elapsed() < Duration::from_secs(10));

    for bad in [
        // A declared length above the bound.
        (wire::MAX_PAYLOAD as u32 + 2).to_be_bytes().to_vec(),
        // A zero length.
        vec![0, 0, 0, 0, wire::AGENT_IN],
        // A frame cut short.
        vec![0, 0, 0, 9, wire::AGENT_IN, b'a'],
    ] {
        let mut input = bad.as_slice();
        assert!(wire::read_frame(&mut input).is_err(), "{bad:?}");
    }
    let mut oversize = Vec::new();
    assert!(wire::write_frame(
        &mut oversize,
        wire::AGENT_OUT,
        &vec![0; wire::MAX_PAYLOAD + 1]
    )
    .is_err());
    assert!(oversize.is_empty());
}

#[test]
fn a_root_that_cannot_be_made_stops_the_start_before_the_agent() {
    let host = Host::new();
    let mut shim = host.start();
    let marker = host.dir.path().join("started").display().to_string();
    let mut ack = host.ack(&["/usr/bin/touch", &marker]);
    // A file where the base directory should be.
    std::fs::write(host.dir.path().join("roots"), b"x").expect("write");
    let mut stream = host.open(&ack);
    no_agent(&mut stream, wire::EXIT_ROOTS);
    assert_eq!(wait(&mut shim).code(), Some(70));
    assert!(!std::path::Path::new(&marker).exists());
    ack.roots = vec!["../up".into()];
    std::fs::remove_file(host.dir.path().join("roots")).expect("remove");
    let mut shim = host.start();
    let mut stream = host.open(&ack);
    no_agent(&mut stream, wire::EXIT_ROOTS);
    assert_eq!(wait(&mut shim).code(), Some(70));
    ack.roots.clear();
    ack.command = vec!["/no/such/program".into()];
    let mut shim = host.start();
    let mut stream = host.open(&ack);
    no_agent(&mut stream, wire::EXIT_SPAWN);
    assert_eq!(wait(&mut shim).code(), Some(70));
}

#[test]
fn a_host_that_refuses_the_secret_gets_no_agent() {
    let host = Host::new();
    let mut shim = host.start();
    let mut stream = host.accept();
    read_head(&mut stream);
    stream
        .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
        .expect("403");
    assert_eq!(wait(&mut shim).code(), Some(70));
    let mut said = String::new();
    BufReader::new(shim.stderr.take().expect("stderr"))
        .read_line(&mut said)
        .expect("line");
    assert!(said.contains("refused the frame stream"), "{said}");
    assert!(!said.contains(SECRET));
}

#[test]
fn what_the_agent_leaves_running_is_killed_and_cannot_keep_the_run_open() {
    let host = Host::new();
    let mut shim = host.start();
    // One descendant holds stdout and stderr; one leaves the session first.
    let ack = host.ack(&[
        "/bin/bash",
        "-c",
        "sleep 60 & setsid sleep 60 & echo left; exit 3",
    ]);
    let mut stream = host.open(&ack);
    started(&mut stream);
    let began = Instant::now();
    let (lines, _, exit) = drain(&mut stream);
    assert_eq!(lines, ["left"]);
    assert_eq!(exit, Some(3));
    assert_eq!(wait(&mut shim).code(), Some(3));
    assert!(began.elapsed() < Duration::from_secs(20));
}

#[test]
fn an_agent_that_does_not_read_cannot_keep_the_shim_from_seeing_the_stream() {
    let host = Host::new();
    let mut shim = host.start();
    let ack = host.ack(&["/bin/sleep", "60"]);
    let mut stream = host.open(&ack);
    started(&mut stream);
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .expect("timeout");
    // Past the bound on unwritten messages the shim gives the run up.
    let message = vec![b'x'; wire::MAX_PAYLOAD - 8];
    for _ in 0..40 {
        if wire::write_frame(&mut stream, wire::AGENT_IN, &message).is_err() {
            break;
        }
    }
    assert_eq!(wait(&mut shim).code(), Some(70));
}

#[test]
fn the_forwarder_refuses_a_head_that_could_hide_a_header_or_a_body() {
    for extra in [
        "X-A: a\\nAuthorization: Bearer b",
        "X-A: a\\rAuthorization: Bearer b",
        " Authorization: Bearer b",
        "Content-Length : 0",
        "Transfer-Encoding: chunked",
    ] {
        let host = Host::new();
        let mut shim = host.start();
        let mut ack = host.ack(&[]);
        let port = ack.listen.rsplit(':').next().expect("port").to_owned();
        let script = format!(
            "exec 3<>/dev/tcp/127.0.0.1/{port}; printf 'POST /v1/x HTTP/1.1\\r\\nHost: h\\r\\n%b\\r\\n\\r\\n' \
             '{extra}' >&3; head -n 1 <&3 | tr -d '\\r'"
        );
        ack.command = vec!["/bin/bash".into(), "-c".into(), script];
        let mut stream = host.open(&ack);
        started(&mut stream);
        let (lines, _, _) = drain(&mut stream);
        assert_eq!(lines, ["HTTP/1.1 400 Bad Request"], "{extra:?}");
        assert!(wait(&mut shim).success());
        host.listener.set_nonblocking(true).expect("nonblocking");
        assert!(host.listener.accept().is_err(), "{extra:?} was forwarded");
    }
}
