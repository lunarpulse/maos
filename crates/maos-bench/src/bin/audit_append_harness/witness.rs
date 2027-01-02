//! Story 37.9 — the harness's witness mode: a loopback witness in its own process (`witness`), and one worker per
//! witness on the measured adapter, the loop `maos serve` runs. The append measurement is unchanged; this only
//! adds the load beside it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ed25519_dalek::{Signer as _, SigningKey};
use maos_audit::cosignature::CosignatureVerifier;
use maos_kernel_core::iac::TransparencyLogAdapter;
use maos_tlog::exchange::{NoReply, Reply, Transport, Witness};
use maos_tlog::witness::{
    checkpoint_of, ed25519_message, CosignatureType, SignatureLine, WitnessKey,
};
use serde_json::{json, Value};

use super::Args;

const SEED: [u8; 32] = [0x37; 32];
/// The Host's default request timeout.
const TIMEOUT: Duration = Duration::from_secs(15);

/// The conditions of `contract.measurement.witness_conditions`.
pub const CONDITIONS: [&str; 7] = [
    "answers-1ms",
    "answers-2s",
    "never-answers",
    "refuses",
    "name-never-resolves",
    "always-409",
    "one-of-two-black-holed",
];

fn name_of(i: usize) -> String {
    format!("bench.example/w{i}")
}

fn key_of(i: usize) -> (SigningKey, WitnessKey) {
    let mut seed = SEED;
    seed[0] = i as u8;
    let key = SigningKey::from_bytes(&seed);
    let public = WitnessKey {
        name: name_of(i),
        kind: CosignatureType::Ed25519,
        public_key: key.verifying_key().to_bytes().to_vec(),
    };
    (key, public)
}

fn read_body(stream: &mut BufReader<TcpStream>) -> Option<Vec<u8>> {
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line).ok()? == 0 {
            return None;
        }
        if line == "\r\n" {
            break;
        }
        if let Some((key, value)) = line.split_once(':') {
            if key.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().ok()?;
            }
        }
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).ok()?;
    Some(body)
}

/// `witness --index N --answer-after-ms MS --mode cosign|409|silent`: serve on a loopback port printed on the
/// first line, until killed.
pub fn cmd_witness(mut args: Args) -> Result<ExitCode, String> {
    let index: usize = args.take("index", 1)?;
    let after = Duration::from_millis(args.take("answer-after-ms", 1)?);
    let mode: String = args.take("mode", "cosign".to_string())?;
    args.finish()?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    println!(
        "{}",
        listener.local_addr().map_err(|e| e.to_string())?.port()
    );
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    let (key, public) = key_of(index);
    let mut held = Vec::new();
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        if mode == "silent" {
            held.push(stream);
            continue;
        }
        let mut reader = BufReader::new(stream);
        let Some(body) = read_body(&mut reader) else {
            continue;
        };
        std::thread::sleep(after);
        let answer = if mode == "409" {
            ("409 Conflict", "0\n".to_owned())
        } else {
            let body = String::from_utf8_lossy(&body).into_owned();
            let note = &body[body.find("\n\n").map_or(0, |at| at + 2)..];
            let Ok(checkpoint) = checkpoint_of(note) else {
                continue;
            };
            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let mut payload = public.key_id().to_vec();
            payload.extend_from_slice(&time.to_be_bytes());
            payload
                .extend_from_slice(&key.sign(&ed25519_message(time, checkpoint.text)).to_bytes());
            let line = SignatureLine {
                name: public.name.clone(),
                payload,
            };
            ("200 OK", line.encode())
        };
        let mut stream = reader.into_inner();
        let _ = write!(
            stream,
            "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            answer.0,
            answer.1.len(),
            answer.1
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// How a worker of the harness reaches its witness.
enum Link {
    Port(u16),
    /// A resolver that never returns: the call never comes back.
    NeverResolves,
}

struct Loopback {
    link: Link,
    posts: Arc<AtomicU64>,
}

impl Transport for Loopback {
    fn post(&mut self, _url: &str, body: &[u8]) -> Result<Reply, NoReply> {
        self.posts.fetch_add(1, Ordering::Relaxed);
        let port = match self.link {
            Link::Port(port) => port,
            Link::NeverResolves => loop {
                std::thread::sleep(Duration::from_secs(3600));
            },
        };
        let gone = |_| NoReply::Unreachable;
        let mut stream =
            TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), TIMEOUT).map_err(gone)?;
        stream.set_read_timeout(Some(TIMEOUT)).map_err(gone)?;
        write!(
            stream,
            "POST /add-checkpoint HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .and_then(|()| stream.write_all(body))
        .map_err(gone)?;
        let mut reader = BufReader::new(stream);
        let mut status = String::new();
        reader.read_line(&mut status).map_err(gone)?;
        let status = status
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or(NoReply::Unreachable)?;
        let body = read_body(&mut reader).ok_or(NoReply::Unreachable)?;
        Ok(Reply {
            status,
            retry_after_secs: None,
            body,
        })
    }
}

/// The witnesses of one run.
pub struct Witnesses {
    condition: String,
    interval_secs: u64,
    posts: Arc<AtomicU64>,
    shutdown: Arc<AtomicBool>,
    servers: Vec<Child>,
    count: usize,
}

fn server(index: usize, after_ms: u64, mode: &str) -> Result<(Child, u16), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(exe)
        .args(["witness", "--index", &index.to_string()])
        .args(["--answer-after-ms", &after_ms.to_string(), "--mode", mode])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("the witness process: {e}"))?;
    let mut line = String::new();
    BufReader::new(child.stdout.take().ok_or("no witness output")?)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    let port = line
        .trim()
        .parse()
        .map_err(|_| "the witness printed no port")?;
    Ok((child, port))
}

/// Start the witness processes and one worker per witness on `tl`.
pub fn start(
    tl: &Arc<TransparencyLogAdapter>,
    condition: &str,
    interval_secs: u64,
) -> Result<Witnesses, String> {
    let posts = Arc::new(AtomicU64::new(0));
    let shutdown = Arc::new(AtomicBool::new(false));
    let mut servers = Vec::new();
    let mut up = |index, after_ms, mode: &str| -> Result<Link, String> {
        let (child, port) = server(index, after_ms, mode)?;
        servers.push(child);
        Ok(Link::Port(port))
    };
    let links = match condition {
        "answers-1ms" => vec![up(1, 1, "cosign")?],
        "answers-2s" => vec![up(1, 2000, "cosign")?],
        "never-answers" => vec![up(1, 0, "silent")?],
        // Port 1 of the loopback: nothing listens there.
        "refuses" => vec![Link::Port(1)],
        "name-never-resolves" => vec![Link::NeverResolves],
        "always-409" => vec![up(1, 1, "409")?],
        "one-of-two-black-holed" => vec![up(1, 1, "cosign")?, up(2, 0, "silent")?],
        other => {
            return Err(format!(
                "--witness: {other:?} is not one of {}",
                CONDITIONS.join(", ")
            ))
        }
    };
    let count = links.len();
    let configs: Vec<Witness> = (0..count)
        .map(|i| Witness {
            name: name_of(i + 1),
            keys: vec![key_of(i + 1).1],
            url: "http://127.0.0.1".to_owned(),
            interval_secs,
        })
        .collect();
    // The status counts only the witnesses the process is configured with.
    tl.set_witnesses(configs.clone(), Arc::new(CosignatureVerifier));
    for (link, config) in links.into_iter().zip(configs) {
        let mut transport = Loopback {
            link,
            posts: Arc::clone(&posts),
        };
        let asks = tl.witness_mailbox(&config.name, Duration::ZERO);
        let (tl, shutdown) = (Arc::clone(tl), Arc::clone(&shutdown));
        std::thread::Builder::new()
            .name("evidence-witness".into())
            .spawn(move || {
                tl.run_witness_loop(
                    &config,
                    &mut transport,
                    &CosignatureVerifier,
                    &asks,
                    &shutdown,
                    &|line| eprintln!("witness: {line}"),
                );
            })
            .map_err(|e| format!("the witness worker: {e}"))?;
    }
    Ok(Witnesses {
        condition: condition.to_owned(),
        interval_secs,
        posts,
        shutdown,
        servers,
        count,
    })
}

/// A `Name: value kB` or `Name: value` line of `/proc/self/status`.
fn proc_status(field: &str) -> Option<u64> {
    std::fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix(field)?.strip_prefix(':'))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

impl Witnesses {
    /// What the run did beside the appends. Workers stuck in a call are left behind with the process.
    pub fn finish(
        mut self,
        tl: &TransparencyLogAdapter,
        checkpoint_bytes: i64,
    ) -> Result<Value, String> {
        let rss_kb = proc_status("VmRSS");
        let threads = proc_status("Threads");
        self.shutdown.store(true, Ordering::SeqCst);
        let (status, _) = tl.witness_status().map_err(|e| e.to_string())?;
        for child in &mut self.servers {
            let _ = child.kill();
            let _ = child.wait();
        }
        Ok(json!({
            "condition": self.condition,
            "interval_secs": self.interval_secs,
            "witnesses": self.count,
            "worker_threads": self.count,
            "posts": self.posts.load(Ordering::Relaxed),
            "status": status,
            "resident_kb": rss_kb,
            "threads": threads,
            "tlog_checkpoint_note_bytes": checkpoint_bytes,
        }))
    }
}
