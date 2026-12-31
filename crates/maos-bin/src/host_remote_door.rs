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

/// The private key's PEM bytes, read once from the descriptor that passed the private-file rule.
/// `Debug` never prints them.
#[derive(Clone, PartialEq, Eq)]
pub struct KeyPem(std::sync::Arc<[u8]>);

impl KeyPem {
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for KeyPem {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes.into())
    }
}

impl std::fmt::Debug for KeyPem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyPem(<redacted>)")
    }
}

/// The validated `[host.remote_door]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteDoorHostConfig {
    bind: SocketAddr,
    tls_cert: PathBuf,
    tls_key: PathBuf,
    tls_key_pem: KeyPem,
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

    /// The key's PEM bytes as they were when the private-file rule passed: the listener loads
    /// these, never the path again.
    #[must_use]
    pub fn tls_key_pem(&self) -> KeyPem {
        self.tls_key_pem.clone()
    }

    #[must_use]
    pub fn limits(&self) -> RemoteDoorLimits {
        self.limits
    }

    /// Parse and validate the table. `base` resolves relative TLS paths.
    pub(crate) fn admit(table: toml::Value, base: &Path) -> Result<Self, HostConfigError> {
        let section: RemoteDoorSection = table.try_into().map_err(|e| {
            refuse_door(format!(
                "[host.remote_door]: {}",
                crate::toml_reason::value(&e)
            ))
        })?;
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
        let (tls_key, tls_key_pem) = admit_key(base, raw_key)?;
        let limits = admit_limits(&section.limits.unwrap_or_default())?;
        Ok(Self {
            bind,
            tls_cert,
            tls_key,
            tls_key_pem,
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

/// The longest key file read.
const MAX_KEY_BYTES: u64 = 64 * 1024;

/// The private key (D-35.9-10 B): opened once without following a symlink (`O_NOFOLLOW`,
/// `O_CLOEXEC`), then judged on that descriptor: a regular file, owned by the effective user, no
/// group or other mode bit, at most [`MAX_KEY_BYTES`]. Its bytes are read from the same
/// descriptor and carried to the listener, so nothing replaced at the path afterwards is loaded.
/// A refusal names the key and the path, never the content.
pub(crate) fn admit_key(base: &Path, value: &str) -> Result<(PathBuf, KeyPem), HostConfigError> {
    let path = resolve(base, "tls_key", value)?;
    let bytes = read_private_key(&path)
        .map_err(|why| refuse_door(format!("tls_key = {}: {why}", path.display())))?;
    Ok((path, KeyPem::from(bytes)))
}

/// See [`admit_key`]. The reason never carries file content.
pub(crate) fn read_private_key(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(
            (rustix::fs::OFlags::NOFOLLOW
                | rustix::fs::OFlags::CLOEXEC
                | rustix::fs::OFlags::NONBLOCK)
                .bits() as i32,
        );
    }
    let file = options.open(path).map_err(|e| {
        if e.raw_os_error() == Some(rustix::io::Errno::LOOP.raw_os_error()) {
            "not a regular file (a symlink is refused)".to_owned()
        } else {
            format!("not a readable file ({})", e.kind())
        }
    })?;
    let meta = file
        .metadata()
        .map_err(|e| format!("not a readable file ({})", e.kind()))?;
    if !meta.is_file() {
        return Err("not a regular file (a symlink or a directory is refused)".to_owned());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
        let mode = meta.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(format!(
                "mode {:o} lets others read it; expected 0600",
                mode & 0o777
            ));
        }
        if meta.uid() != rustix::process::geteuid().as_raw() {
            return Err("not owned by the user running the Host".to_owned());
        }
    }
    if meta.len() > MAX_KEY_BYTES {
        return Err(format!("larger than {MAX_KEY_BYTES} bytes"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_KEY_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("not a readable file ({})", e.kind()))?;
    if bytes.len() as u64 > MAX_KEY_BYTES {
        return Err(format!("larger than {MAX_KEY_BYTES} bytes"));
    }
    Ok(bytes)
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
