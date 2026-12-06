//! Story 23.7 / D-23-7-04, -05, -06 — the peer SAN profile.
//!
//! Under `[tcp] peer_san = "required"` a peer leaf names its peer with exactly
//! one URI SAN, `spiffe://<peer_trust_domain>/maos/peer/<peer_id>`. The domain is
//! the one configured `peer_trust_domain`; `<peer_id>` is one path segment of
//! `[a-zA-Z0-9._-]` (not `.` or `..`). The expected URI is *derived* from the
//! peer id, never configured per peer. Zero, several, foreign-domain and
//! malformed URI SANs all refuse; other SAN name types are ignored.
//!
//! The SAN only **selects** a pin record. It grants nothing: the pin comparison
//! still admits or refuses the leaf. Parsing uses `x509-cert` (default features
//! off) on the leaf DER the handshake already holds.
//!
//! The default, `Off`, keeps the flat listen side and peer-scoped dialing.

use maos_a2a_core::identity::PeerId;
use x509_cert::der::asn1::ObjectIdentifier;
use x509_cert::der::Decode;
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::Certificate;

/// Largest leaf DER examined for a SAN. A larger certificate is `Malformed`.
pub const MAX_LEAF_DER_LEN: usize = 64 * 1024;
/// Longest accepted URI SAN.
pub const MAX_URI_LEN: usize = 2048;
const SPIFFE_PREFIX: &str = "spiffe://";
const PEER_PATH_PREFIX: &str = "maos/peer/";
/// `id-ce-subjectAltName`.
const SUBJECT_ALT_NAME_OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.17");

/// A validated SPIFFE trust domain (`[a-z0-9._-]+`, per the SPIFFE ID spec).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustDomain(String);

impl TrustDomain {
    pub fn new(domain: &str) -> Result<Self, SanRefusal> {
        let valid = !domain.is_empty()
            && domain.len() <= 255
            && domain.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
            });
        if valid {
            Ok(Self(domain.to_string()))
        } else {
            Err(SanRefusal::Malformed(format!(
                "peer_trust_domain {domain:?} is not a SPIFFE trust domain ([a-z0-9._-]+)"
            )))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The `peer_san` policy.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SanPolicy {
    /// `peer_san = "off"` (default): flat listen side, nothing derived from a SAN.
    #[default]
    Off,
    /// `peer_san = "required"` with the one configured `peer_trust_domain`.
    Required(TrustDomain),
}

impl SanPolicy {
    /// Build `Required` from the configured trust domain.
    pub fn required(trust_domain: &str) -> Result<Self, SanRefusal> {
        Ok(Self::Required(TrustDomain::new(trust_domain)?))
    }

    pub fn is_required(&self) -> bool {
        matches!(self, Self::Required(_))
    }
}

/// Why a leaf's SAN was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SanRefusal {
    /// No URI SAN at all.
    Missing,
    /// More than one URI SAN, or more than one SAN extension.
    Ambiguous,
    /// A URI SAN of another trust domain.
    ForeignTrustDomain { found: String },
    /// Unparseable certificate/extension, or a URI that is not
    /// `spiffe://<domain>/maos/peer/<peer_id>`.
    Malformed(String),
}

impl std::fmt::Display for SanRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => f.write_str("leaf has no URI SAN"),
            Self::Ambiguous => f.write_str("leaf has more than one URI SAN"),
            Self::ForeignTrustDomain { found } => {
                write!(f, "URI SAN names foreign trust domain {found:?}")
            }
            Self::Malformed(why) => write!(f, "malformed peer SAN: {why}"),
        }
    }
}

impl std::error::Error for SanRefusal {}

/// A peer id is one SPIFFE path segment of `[a-zA-Z0-9._-]`, never `.` / `..`.
pub fn is_valid_peer_id(peer_id: &str) -> bool {
    !peer_id.is_empty()
        && peer_id != "."
        && peer_id != ".."
        && peer_id.len() <= 253
        && peer_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The one URI SAN `peer_id` must carry under `domain`.
pub fn expected_uri(domain: &TrustDomain, peer_id: &str) -> Result<String, SanRefusal> {
    if !is_valid_peer_id(peer_id) {
        return Err(SanRefusal::Malformed(format!(
            "peer id {peer_id:?} is not one [a-zA-Z0-9._-] path segment"
        )));
    }
    Ok(format!(
        "{SPIFFE_PREFIX}{}/{PEER_PATH_PREFIX}{peer_id}",
        domain.as_str()
    ))
}

/// Parse one URI SAN into the peer it names under `domain`.
pub fn peer_from_uri(uri: &str, domain: &TrustDomain) -> Result<PeerId, SanRefusal> {
    if uri.len() > MAX_URI_LEN {
        return Err(SanRefusal::Malformed("URI SAN too long".into()));
    }
    let rest = uri
        .strip_prefix(SPIFFE_PREFIX)
        .ok_or_else(|| SanRefusal::Malformed("URI SAN is not a spiffe:// URI".into()))?;
    let (found_domain, path) = rest
        .split_once('/')
        .ok_or_else(|| SanRefusal::Malformed("URI SAN has no path".into()))?;
    if found_domain != domain.as_str() {
        return Err(SanRefusal::ForeignTrustDomain {
            found: found_domain.to_string(),
        });
    }
    let peer_id = path
        .strip_prefix(PEER_PATH_PREFIX)
        .ok_or_else(|| SanRefusal::Malformed("URI SAN path is not /maos/peer/<peer_id>".into()))?;
    if !is_valid_peer_id(peer_id) {
        return Err(SanRefusal::Malformed(format!(
            "URI SAN peer id {peer_id:?} is not one [a-zA-Z0-9._-] path segment"
        )));
    }
    Ok(PeerId::new(peer_id.to_string()))
}

/// The peer a leaf's SAN names under `domain`. The leaf must be the actual
/// negotiated certificate DER (listener: `peer_certificates()[0]`; dialer: the
/// server certificate the verifier saw).
pub fn peer_from_leaf(leaf_der: &[u8], domain: &TrustDomain) -> Result<PeerId, SanRefusal> {
    let uris = uri_sans(leaf_der)?;
    match uris.as_slice() {
        [] => Err(SanRefusal::Missing),
        [one] => peer_from_uri(one, domain),
        _ => Err(SanRefusal::Ambiguous),
    }
}

/// Whether `leaf_der` carries exactly the SAN `domain` + `peer_id` derive. Used
/// to check the own leaf at boot and at every own-identity publication.
pub fn leaf_names_peer(
    leaf_der: &[u8],
    domain: &TrustDomain,
    peer_id: &str,
) -> Result<(), SanRefusal> {
    let named = peer_from_leaf(leaf_der, domain)?;
    if named.as_str() == peer_id {
        Ok(())
    } else {
        Err(SanRefusal::Malformed(format!(
            "leaf SAN names {} but the local peer id is {peer_id}",
            named.as_str()
        )))
    }
}

fn uri_sans(leaf_der: &[u8]) -> Result<Vec<String>, SanRefusal> {
    if leaf_der.len() > MAX_LEAF_DER_LEN {
        return Err(SanRefusal::Malformed("leaf certificate too large".into()));
    }
    let cert = Certificate::from_der(leaf_der)
        .map_err(|e| SanRefusal::Malformed(format!("leaf is not a parseable certificate: {e}")))?;
    let mut san_extensions = cert
        .tbs_certificate
        .extensions
        .iter()
        .flatten()
        .filter(|ext| ext.extn_id == SUBJECT_ALT_NAME_OID);
    let Some(ext) = san_extensions.next() else {
        return Ok(Vec::new());
    };
    if san_extensions.next().is_some() {
        return Err(SanRefusal::Ambiguous);
    }
    let names = Vec::<GeneralName>::from_der(ext.extn_value.as_bytes())
        .map_err(|e| SanRefusal::Malformed(format!("subjectAltName is not decodable: {e}")))?;
    Ok(names
        .into_iter()
        .filter_map(|name| match name {
            GeneralName::UniformResourceIdentifier(uri) => Some(uri.as_str().to_string()),
            _ => None,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domain() -> TrustDomain {
        TrustDomain::new("example.org").unwrap()
    }

    #[test]
    fn derives_and_parses_the_exact_uri() {
        let uri = expected_uri(&domain(), "host-a_1.x").unwrap();
        assert_eq!(uri, "spiffe://example.org/maos/peer/host-a_1.x");
        assert_eq!(
            peer_from_uri(&uri, &domain()).unwrap().as_str(),
            "host-a_1.x"
        );
    }

    #[test]
    fn refuses_foreign_domain_and_wrong_shapes() {
        assert!(matches!(
            peer_from_uri("spiffe://other.org/maos/peer/a", &domain()),
            Err(SanRefusal::ForeignTrustDomain { .. })
        ));
        for bad in [
            "https://example.org/maos/peer/a",
            "spiffe://example.org",
            "spiffe://example.org/maos/peer/",
            "spiffe://example.org/maos/peer/a/b",
            "spiffe://example.org/maos/peer/..",
            "spiffe://example.org/maos/peer/a?x=1",
            "spiffe://example.org/other/a",
            "spiffe://example.org/maos/peer/a#f",
        ] {
            assert!(
                matches!(peer_from_uri(bad, &domain()), Err(SanRefusal::Malformed(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn peer_id_and_domain_validation() {
        assert!(is_valid_peer_id("a.b-c_9"));
        assert!(!is_valid_peer_id(""));
        assert!(!is_valid_peer_id("."));
        assert!(!is_valid_peer_id("a/b"));
        assert!(!is_valid_peer_id("a b"));
        assert!(TrustDomain::new("Example.org").is_err());
        assert!(TrustDomain::new("").is_err());
        assert!(expected_uri(&domain(), "a/b").is_err());
    }

    #[test]
    fn garbage_der_is_malformed_not_missing() {
        assert!(matches!(
            peer_from_leaf(&[0x30, 0x03, 0x01, 0x01, 0x00], &domain()),
            Err(SanRefusal::Malformed(_))
        ));
        assert!(matches!(
            peer_from_leaf(&vec![0u8; MAX_LEAF_DER_LEN + 1], &domain()),
            Err(SanRefusal::Malformed(_))
        ));
    }
}
