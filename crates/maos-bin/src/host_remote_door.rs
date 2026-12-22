#![forbid(unsafe_code)]

//! Story 35.9 (D-35.9-01, -02, -06, -08, -10) — the `[host.remote_door]` table: the operator's
//! opt-in to serve the operator door off-host over TLS, where the per-request SSO assertion is the
//! only credential (AD-21; the loopback door and its shared bearer are unchanged).
//!
//! ```toml
//! [host.remote_door]
//! bind = "0.0.0.0:7601"            # any ip:port with a nonzero port (loopback allowed)
//! tls_cert = "tls/door.pem"        # relative to the Host file
//! tls_key = "tls/door.key"         # a private regular file: not a symlink, no group/other bits
//!
//! [host.remote_door.limits]        # every key optional
//! connections = 16                 # 1..=1000   open connections, permit taken before the handshake
//! handshake_secs = 5               # 1..=60     TLS handshake deadline
//! request_secs = 5                 # 1..=60     deadline for reading the request after the handshake
//! ```
//!
//! Absent table: the Host binds nothing and reads no TLS file (`HOST_TABLES` declares `closed`).
//! Present table: SSO must be configured (a file `sso_*` key or a `MAOS_SSO_*` name), else the boot
//! is refused `host_config_remote_door_sso`; every shape error is the typed `host_config_remote_door`
//! refusal, naming the key and never a file's content.

use crate::host_config::{refuse, HostConfigError, HostConfigKind};
use serde::Deserialize;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

/// Default and bounds of `[host.remote_door.limits]` (D-35.9-02 A).
pub const DEFAULT_CONNECTIONS: u32 = 16;
pub const DEFAULT_HANDSHAKE_SECS: u64 = 5;
pub const DEFAULT_REQUEST_SECS: u64 = 5;
const MAX_CONNECTIONS: u32 = 1_000;
const MAX_SECS: u64 = 60;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoteDoorSection {
    bind: Option<String>,
    tls_cert: Option<String>,
    tls_key: Option<String>,
    limits: Option<LimitsEntry>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsEntry {
    connections: Option<u32>,
    handshake_secs: Option<u64>,
    request_secs: Option<u64>,
}

/// The endpoint's limits, after defaults and bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteDoorLimits {
    pub connections: u32,
    pub handshake_secs: u64,
    pub request_secs: u64,
}

impl Default for RemoteDoorLimits {
    fn default() -> Self {
        Self {
            connections: DEFAULT_CONNECTIONS,
            handshake_secs: DEFAULT_HANDSHAKE_SECS,
            request_secs: DEFAULT_REQUEST_SECS,
        }
    }
}

/// The validated `[host.remote_door]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteDoorHostConfig {
    bind: SocketAddr,
    tls_cert: PathBuf,
    tls_key: PathBuf,
    limits: RemoteDoorLimits,
}

fn refuse_door(detail: impl Into<String>) -> HostConfigError {
    refuse(HostConfigKind::RemoteDoor, detail)
}

impl RemoteDoorHostConfig {
    #[must_use]
    pub fn bind(&self) -> SocketAddr {
        self.bind
    }

    #[must_use]
    pub fn tls_cert(&self) -> &Path {
        &self.tls_cert
    }

    #[must_use]
    pub fn tls_key(&self) -> &Path {
        &self.tls_key
    }

    #[must_use]
    pub fn limits(&self) -> RemoteDoorLimits {
        self.limits
    }

    /// Parse and validate the table. `base` resolves relative TLS paths.
    pub(crate) fn admit(table: toml::Value, base: &Path) -> Result<Self, HostConfigError> {
        let section: RemoteDoorSection = table
            .try_into()
            .map_err(|e| refuse_door(format!("[host.remote_door]: {e}")))?;
        let missing = |key: &str| refuse_door(format!("[host.remote_door]: missing field `{key}`"));
        let raw_bind = section.bind.as_deref().ok_or_else(|| missing("bind"))?;
        let raw_cert = section
            .tls_cert
            .as_deref()
            .ok_or_else(|| missing("tls_cert"))?;
        let raw_key = section
            .tls_key
            .as_deref()
            .ok_or_else(|| missing("tls_key"))?;
        let bind: SocketAddr = raw_bind
            .parse()
            .map_err(|_| refuse_door(format!("bind = {raw_bind:?}: not an ip:port")))?;
        if bind.port() == 0 {
            return Err(refuse_door("bind: port 0 is not a configured listener"));
        }
        let tls_cert = admit_cert(base, raw_cert)?;
        let tls_key = admit_key(base, raw_key)?;
        let limits = admit_limits(&section.limits.unwrap_or_default())?;
        Ok(Self {
            bind,
            tls_cert,
            tls_key,
            limits,
        })
    }
}

fn resolve(base: &Path, key: &str, value: &str) -> Result<PathBuf, HostConfigError> {
    if value.is_empty() {
        return Err(refuse_door(format!("{key} is empty")));
    }
    let path = Path::new(value);
    Ok(if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    })
}

/// The certificate chain: a readable regular file (it is public).
fn admit_cert(base: &Path, value: &str) -> Result<PathBuf, HostConfigError> {
    let path = resolve(base, "tls_cert", value)?;
    let readable = std::fs::metadata(&path).is_ok_and(|meta| meta.is_file())
        && std::fs::File::open(&path).is_ok();
    if readable {
        Ok(path)
    } else {
        Err(refuse_door(format!(
            "tls_cert = {}: not a readable file",
            path.display()
        )))
    }
}

/// The private key (D-35.9-10 B): a regular file that is not a symlink and has no group or other
/// mode bit. The check runs on the path and again on the opened handle, so a swap between check
/// and open is caught. It never reads the content; a refusal names the key and the path.
fn admit_key(base: &Path, value: &str) -> Result<PathBuf, HostConfigError> {
    let path = resolve(base, "tls_key", value)?;
    let refuse_key = |why: String| refuse_door(format!("tls_key = {}: {why}", path.display()));
    let meta = std::fs::symlink_metadata(&path)
        .map_err(|e| refuse_key(format!("not a readable file ({})", e.kind())))?;
    if !meta.is_file() {
        return Err(refuse_key(
            "not a regular file (a symlink or a directory is refused)".into(),
        ));
    }
    let file = std::fs::File::open(&path)
        .map_err(|e| refuse_key(format!("not a readable file ({})", e.kind())))?;
    let opened = file
        .metadata()
        .map_err(|e| refuse_key(format!("not a readable file ({})", e.kind())))?;
    if !opened.is_file() {
        return Err(refuse_key("not a regular file".into()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        for mode in [meta.permissions().mode(), opened.permissions().mode()] {
            if mode & 0o077 != 0 {
                return Err(refuse_key(format!(
                    "mode {:o} lets others read it; expected 0600",
                    mode & 0o777
                )));
            }
        }
    }
    Ok(path)
}

fn admit_limits(entry: &LimitsEntry) -> Result<RemoteDoorLimits, HostConfigError> {
    let connections = match entry.connections {
        None => DEFAULT_CONNECTIONS,
        Some(value) if (1..=MAX_CONNECTIONS).contains(&value) => value,
        Some(value) => {
            return Err(refuse_door(format!(
                "limits.connections = {value}: expected 1..={MAX_CONNECTIONS}"
            )))
        }
    };
    let secs = |key: &str, value: Option<u64>, default: u64| match value {
        None => Ok(default),
        Some(value) if (1..=MAX_SECS).contains(&value) => Ok(value),
        Some(value) => Err(refuse_door(format!(
            "limits.{key} = {value}: expected 1..={MAX_SECS}"
        ))),
    };
    Ok(RemoteDoorLimits {
        connections,
        handshake_secs: secs(
            "handshake_secs",
            entry.handshake_secs,
            DEFAULT_HANDSHAKE_SECS,
        )?,
        request_secs: secs("request_secs", entry.request_secs, DEFAULT_REQUEST_SECS)?,
    })
}
