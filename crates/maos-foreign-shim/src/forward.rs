//! The in-container end of the agent's provider requests: loopback TCP in, the run's proxy socket out. The agent
//! holds no credential. The shim rewrites each request into the proxy's reverse-route form and adds the bearer, one
//! request per connection (the proxy closes after its answer).

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// The longest request head the shim reads.
const MAX_HEAD: usize = 64 * 1024;
/// The most requests in flight; a further connection is closed.
const MAX_CONNECTIONS: usize = 16;
const IO_TIMEOUT: Duration = Duration::from_secs(600);

pub struct Route {
    pub socket: PathBuf,
    pub provider: String,
    pub bearer: String,
}

/// Serve `listener` until the process ends.
pub fn serve(listener: TcpListener, route: Route) {
    let route = Arc::new(route);
    let open = Arc::new(AtomicUsize::new(0));
    for connection in listener.incoming() {
        let Ok(connection) = connection else {
            thread::sleep(Duration::from_millis(10));
            continue;
        };
        if open.fetch_add(1, Ordering::AcqRel) >= MAX_CONNECTIONS {
            open.fetch_sub(1, Ordering::AcqRel);
            continue;
        }
        let route = Arc::clone(&route);
        let served = Arc::clone(&open);
        let spawned = thread::Builder::new().spawn(move || {
            let _ = forward(connection, &route);
            served.fetch_sub(1, Ordering::AcqRel);
        });
        if spawned.is_err() {
            open.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

fn forward(mut agent: TcpStream, route: &Route) -> io::Result<()> {
    agent.set_read_timeout(Some(IO_TIMEOUT))?;
    agent.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut bytes = Vec::with_capacity(4096);
    let mut chunk = [0; 4096];
    let end = loop {
        if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        let read = agent.read(&mut chunk)?;
        if read == 0 || bytes.len() + read > MAX_HEAD {
            return answer(&mut agent, "400 Bad Request");
        }
        bytes.extend_from_slice(&chunk[..read]);
    };
    if route.provider.is_empty() {
        return answer(&mut agent, "502 Bad Gateway");
    }
    let Some((head, length)) = rewrite(&bytes[..end], route) else {
        return answer(&mut agent, "400 Bad Request");
    };
    let mut proxy = UnixStream::connect(&route.socket)?;
    proxy.set_read_timeout(Some(IO_TIMEOUT))?;
    proxy.set_write_timeout(Some(IO_TIMEOUT))?;
    // The proxy may refuse on the head alone and stop reading: its answer is still worth passing back.
    let sent = proxy.write_all(&head).and_then(|()| {
        let early = &bytes[end..];
        let early = &early[..early.len().min(length)];
        proxy.write_all(early)?;
        let rest = (length - early.len()) as u64;
        io::copy(&mut (&mut agent).take(rest), &mut proxy).map(drop)
    });
    let answered = io::copy(&mut proxy, &mut agent);
    let _ = agent.shutdown(Shutdown::Both);
    match answered {
        Ok(0) => sent,
        Ok(_) => Ok(()),
        Err(error) => Err(error),
    }
}

/// The request head in reverse-route form with the Host's bearer, and the body length it declares. Whatever the
/// agent said about authorization is dropped.
fn rewrite(head: &[u8], route: &Route) -> Option<(Vec<u8>, usize)> {
    let text = std::str::from_utf8(head).ok()?.strip_suffix("\r\n\r\n")?;
    let mut lines = text.split("\r\n");
    // A bare CR or LF would let one line carry another header past the names checked below.
    if text.split("\r\n").any(|line| line.contains(['\r', '\n'])) {
        return None;
    }
    let mut words = lines.next()?.split(' ');
    let (method, path, version) = (words.next()?, words.next()?, words.next()?);
    if version != "HTTP/1.1" || words.next().is_some() || !path.starts_with('/') {
        return None;
    }
    if path.starts_with("//") {
        return None;
    }
    let mut out = format!(
        "{method} /{provider}{path} HTTP/1.1\r\nHost: {provider}\r\nAuthorization: Bearer {bearer}\r\n",
        provider = route.provider,
        bearer = route.bearer,
    )
    .into_bytes();
    let mut length = None;
    for line in lines {
        let (name, value) = line.split_once(':')?;
        let token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
        if name.is_empty() || !name.bytes().all(token) {
            return None;
        }
        let name_lower = name.to_ascii_lowercase();
        // A body of no declared length would be forwarded as none, and both ends would wait.
        if name_lower == "transfer-encoding" {
            return None;
        }
        if name_lower == "host"
            || name_lower.starts_with("authorization")
            || name_lower == "proxy-authorization"
            || name_lower == "x-api-key"
        {
            continue;
        }
        if name_lower == "content-length" {
            if length.is_some() {
                return None;
            }
            length = Some(value.trim().parse().ok()?);
        }
        out.extend_from_slice(line.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"\r\n");
    Some((out, length.unwrap_or(0)))
}

fn answer(agent: &mut TcpStream, status: &str) -> io::Result<()> {
    write!(
        agent,
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    )?;
    agent.shutdown(Shutdown::Write)
}
