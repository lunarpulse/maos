//! Story 37.4 — the witness keys of the Host file, the refusals at boot, the transport behind the outbound
//! policy and the one thread per witness. With `audit_witnesses` unset nothing here starts.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use maos_domain::outbound_declaration::{Declarations, OutboundClass};
use maos_iac::adapter::transparency_log::TransparencyLogAdapter;
use maos_tlog::exchange::Witness;

pub const ENV_WITNESSES: &str = "MAOS_AUDIT_WITNESSES";
pub const ENV_WITNESS_INTERVAL_SECS: &str = "MAOS_AUDIT_WITNESS_INTERVAL_SECS";
pub const ENV_WITNESS_TIMEOUT_SECS: &str = "MAOS_AUDIT_WITNESS_TIMEOUT_SECS";
pub const ENV_WITNESS_EXPORT_WAIT_SECS: &str = "MAOS_AUDIT_WITNESS_EXPORT_WAIT_SECS";

const DEFAULT_INTERVAL_SECS: u64 = 300;
const DEFAULT_TIMEOUT_SECS: u64 = 15;
const DEFAULT_EXPORT_WAIT_SECS: u64 = 20;

/// The witness keys of the Host, resolved.
#[derive(Debug, Clone, Default)]
pub struct WitnessSettings {
    pub witnesses: Vec<Witness>,
    pub timeout: Duration,
    pub export_wait: Duration,
}

/// A whole number of seconds inside `range`, or the default when unset.
fn seconds(
    name: &str,
    value: Option<&str>,
    default: u64,
    range: std::ops::RangeInclusive<u64>,
) -> Result<u64, String> {
    let Some(text) = value.filter(|text| !text.is_empty()) else {
        return Ok(default);
    };
    text.trim()
        .parse()
        .ok()
        .filter(|secs| range.contains(secs))
        .ok_or_else(|| {
            format!(
                "{name} must be {} to {} seconds",
                range.start(),
                range.end()
            )
        })
}

pub fn parse_interval(value: Option<&str>) -> Result<u64, String> {
    seconds(
        ENV_WITNESS_INTERVAL_SECS,
        value,
        DEFAULT_INTERVAL_SECS,
        10..=86_400,
    )
}

pub fn parse_timeout(value: Option<&str>) -> Result<u64, String> {
    seconds(
        ENV_WITNESS_TIMEOUT_SECS,
        value,
        DEFAULT_TIMEOUT_SECS,
        1..=120,
    )
}

pub fn parse_export_wait(value: Option<&str>) -> Result<u64, String> {
    seconds(
        ENV_WITNESS_EXPORT_WAIT_SECS,
        value,
        DEFAULT_EXPORT_WAIT_SECS,
        0..=120,
    )
}

/// The `audit_witnesses` list: comma-separated `<name> <vkey> [<vkey>...] <url>` entries. Refuses two entries
/// with one name or one public key.
pub fn parse_witnesses(value: &str, interval_secs: u64) -> Result<Vec<Witness>, String> {
    let mut out: Vec<Witness> = Vec::new();
    for entry in value.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let witness = Witness::parse(entry, interval_secs)?;
        if out.iter().any(|other| other.name == witness.name) {
            return Err(format!("witness `{}` is named twice", witness.name));
        }
        let shared = |other: &Witness| {
            other
                .keys
                .iter()
                .any(|k| witness.keys.iter().any(|w| w.public_key == k.public_key))
        };
        if out.iter().any(shared) {
            return Err(format!(
                "witness `{}` shares a public key with another",
                witness.name
            ));
        }
        out.push(witness);
    }
    Ok(out)
}

/// A witness that is the Host is no witness: refused when a witness key is the Host's own evidence or
/// manifest public key, or a witness is named like the origin.
pub fn refuse_self(
    witnesses: &[Witness],
    host_keys: &[Vec<u8>],
    origin: Option<&str>,
) -> Result<(), String> {
    for witness in witnesses {
        if origin == Some(witness.name.as_str()) {
            return Err(format!(
                "witness `{}` is named like this Host's own origin",
                witness.name
            ));
        }
        if witness
            .keys
            .iter()
            .any(|key| host_keys.contains(&key.public_key))
        {
            return Err(format!(
                "witness `{}` uses a key of this Host: a Host cannot witness itself",
                witness.name
            ));
        }
    }
    Ok(())
}

/// A submission URL is https, or plain http to a literal loopback address the operator declared for the class.
pub fn refuse_urls(witnesses: &[Witness], declarations: &Declarations) -> Result<(), String> {
    use maos_domain::outbound_declaration::parse_element;
    for witness in witnesses {
        if witness.url.starts_with("https://") {
            continue;
        }
        let declared = crate::outbound_io::declaration_for(OutboundClass::Witness, &witness.url)
            .and_then(|element| parse_element(&element).ok())
            .is_some_and(|(class, endpoint)| declarations.declares(class, &endpoint));
        if !(witness.url.starts_with("http://") && declared) {
            return Err(format!(
                "witness `{}`: the submission url must be https, or http to a loopback address declared in \
                 outbound_private as `witness=http://<address>:<port>`",
                witness.name
            ));
        }
    }
    Ok(())
}

/// Read the four keys from the process environment (the Host file has been applied to it).
pub fn settings_from_env() -> Result<WitnessSettings, String> {
    let var = |name: &str| std::env::var(name).ok();
    let interval = parse_interval(var(ENV_WITNESS_INTERVAL_SECS).as_deref())?;
    Ok(WitnessSettings {
        witnesses: parse_witnesses(var(ENV_WITNESSES).as_deref().unwrap_or_default(), interval)?,
        timeout: Duration::from_secs(parse_timeout(var(ENV_WITNESS_TIMEOUT_SECS).as_deref())?),
        export_wait: Duration::from_secs(parse_export_wait(
            var(ENV_WITNESS_EXPORT_WAIT_SECS).as_deref(),
        )?),
    })
}

/// The POST of one worker: the `witness` class of the outbound policy over `TimedHttp`, which follows no
/// redirect, caps the answer at 64 KiB and returns a non-2xx status as data.
#[cfg(feature = "network")]
struct PolicedTransport(maos_domain::outbound::PolicedPort);

#[cfg(feature = "network")]
impl maos_tlog::exchange::Transport for PolicedTransport {
    fn post(
        &mut self,
        url: &str,
        body: &[u8],
    ) -> Result<maos_tlog::exchange::Reply, maos_tlog::exchange::NoReply> {
        use maos_domain::ports::io_subsystem::{IoError, IoSubsystemPort as _};
        use maos_tlog::exchange::{NoReply, Reply};
        match self.0.http_post_exchange(url, body, &[], "Retry-After") {
            Ok(exchange) => Ok(Reply {
                status: exchange.status,
                retry_after_secs: exchange.header.and_then(|v| v.trim().parse().ok()),
                body: exchange.body,
            }),
            Err(IoError::Decode(_)) => Err(NoReply::Refused),
            Err(IoError::Transport(text)) => match maos_domain::outbound::redirect_status(&text) {
                Some(status) => Ok(Reply {
                    status: status.unwrap_or(302),
                    retry_after_secs: None,
                    body: Vec::new(),
                }),
                None => Err(NoReply::Unreachable),
            },
            Err(IoError::InvalidUrl(_) | IoError::Timeout) => Err(NoReply::Unreachable),
        }
    }
}

/// Start one detached thread per witness. A build without `network` has no client and starts none.
#[cfg(feature = "network")]
pub fn spawn_workers(
    tl: &Arc<TransparencyLogAdapter>,
    settings: &WitnessSettings,
    declarations: &Declarations,
    shutdown: &Arc<AtomicBool>,
) {
    use maos_domain::outbound::OutboundPolicy;
    let timeout = settings.timeout;
    for witness in settings.witnesses.clone() {
        let port = crate::outbound_io::for_class(
            OutboundClass::Witness,
            declarations,
            crate::bounded_resolver::system(),
            OutboundPolicy::strict(),
            crate::outbound_io::Inner::TimedHttp(maos_secrets::timed_http::Timeouts {
                connect: timeout,
                io: timeout,
                overall: timeout,
                probe: timeout,
            }),
        );
        let asks = tl.witness_mailbox(&witness.name, settings.export_wait);
        let (tl, shutdown) = (Arc::clone(tl), Arc::clone(shutdown));
        let spawned = std::thread::Builder::new()
            .name("evidence-witness".into())
            .spawn(move || {
                let name = witness.name.clone();
                tl.run_witness_loop(
                    &witness,
                    &mut PolicedTransport(port),
                    &maos_audit::cosignature::CosignatureVerifier,
                    &asks,
                    &shutdown,
                    &|line| eprintln!("maos: witness `{name}`: {line}"),
                );
            });
        if let Err(error) = spawned {
            eprintln!("maos: a witness worker did not start: {error}");
        }
    }
}

#[cfg(not(feature = "network"))]
pub fn spawn_workers(
    _tl: &Arc<TransparencyLogAdapter>,
    settings: &WitnessSettings,
    _declarations: &Declarations,
    _shutdown: &Arc<AtomicBool>,
) {
    let _ = OutboundClass::Witness;
    if !settings.witnesses.is_empty() {
        eprintln!("maos: this build has no witness client; heads are not externally witnessed");
    }
}

/// `maos serve`: check that no witness is this Host, then start the workers. `Err` refuses the boot.
pub fn start(
    tl: &Arc<TransparencyLogAdapter>,
    serve: bool,
    declarations: &Declarations,
) -> Result<(), String> {
    if !serve {
        return Ok(());
    }
    let settings = settings_from_env()?;
    if settings.witnesses.is_empty() {
        return Ok(());
    }
    refuse_urls(&settings.witnesses, declarations)?;
    let Some(dir) = tl.segments_dir().and_then(std::path::Path::parent) else {
        return Ok(());
    };
    // Without the audit key no head is signed, so there is nothing a witness could be.
    let host_keys: Vec<Vec<u8>> = maos_cli::evidence::host_evidence_signer(dir)
        .and_then(|signer| signer.current_keys())
        .map(|keys| keys.iter().map(|key| key.public_key.to_vec()).collect())
        .unwrap_or_default();
    let origin = match maos_tlog::signer_state::read(dir) {
        maos_tlog::signer_state::ReadOutcome::State(state) => {
            Some(maos_tlog::origin_of(&state.log_id))
        }
        _ => None,
    };
    refuse_self(&settings.witnesses, &host_keys, origin.as_deref())?;
    spawn_workers(
        tl,
        &settings,
        declarations,
        &Arc::new(AtomicBool::new(false)),
    );
    Ok(())
}
