//! One-shot HTTPS transport. Credentials go through a pipe, never argv or stderr.
use crate::vendor_capture_record::{Reply, Request, Transport};
use chrono::Utc;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::process::{Command, Stdio};

const MAX_RESPONSE: u64 = crate::vendor_capture_record::MAX_RESPONSE_BYTES as u64;
pub(crate) struct CurlTransport;

fn quoted(value: &str) -> String {
    format!(
        "\"{}\"",
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "\\r")
    )
}

impl Transport for CurlTransport {
    fn send(&mut self, request: &Request, body: &[u8], credential: &str) -> Result<Reply, ()> {
        if credential.is_empty()
            || !credential
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return Err(());
        }
        let body = std::str::from_utf8(body).map_err(|_| ())?;
        let auth = match request.vendor.as_str() {
            "openai" | "kimi" => format!("Authorization: Bearer {credential}"),
            "anthropic" => format!("x-api-key: {credential}"),
            "gemini" => format!("x-goog-api-key: {credential}"),
            _ => return Err(()),
        };
        let mut config = format!("silent\nshow-error\nhttp1.1\ninclude\nmax-time = 60\nmax-filesize = {MAX_RESPONSE}\nproto = \"=https\"\nrequest = \"POST\"\nurl = {}\nheader = {}\nheader = \"Content-Type: application/json\"\nheader = \"Expect:\"\ndata-raw = {}\n", quoted(&request.endpoint), quoted(&auth), quoted(body));
        if let Some(version) = &request.api_version {
            let header = match request.vendor.as_str() {
                "anthropic" => format!("anthropic-version: {version}"),
                "openai" => format!("openai-version: {version}"),
                _ => return Err(()),
            };
            config.push_str(&format!("header = {}\n", quoted(&header)));
        }
        let mut child = Command::new("/usr/bin/curl")
            .args(["--disable", "--config", "-"])
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| ())?;
        let write_result = child.stdin.take().ok_or(())?.write_all(config.as_bytes());
        if write_result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(());
        }
        let mut data = Vec::new();
        let read_result = child
            .stdout
            .take()
            .ok_or(())?
            .take(MAX_RESPONSE + 1)
            .read_to_end(&mut data);
        if read_result.is_err() || data.len() as u64 > MAX_RESPONSE {
            let _ = child.kill();
            let _ = child.wait();
            return Err(());
        }
        if !child.wait().map_err(|_| ())?.success() {
            return Err(());
        }
        let split = data.windows(4).position(|w| w == b"\r\n\r\n").ok_or(())?;
        let head = std::str::from_utf8(&data[..split]).map_err(|_| ())?;
        let mut lines = head.split("\r\n");
        let status = lines
            .next()
            .and_then(|s| s.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .ok_or(())?;
        let mut headers = BTreeMap::new();
        for line in lines {
            let (name, value) = line.split_once(':').ok_or(())?;
            if headers
                .insert(name.to_ascii_lowercase(), value.trim().to_owned())
                .is_some()
            {
                return Err(());
            }
        }
        Ok(Reply {
            status,
            headers,
            body: data[split + 4..].to_vec(),
            timestamp: Utc::now(),
        })
    }
}
