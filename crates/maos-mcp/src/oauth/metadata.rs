//! Metadata documents and the URLs they are fetched from: RFC 9728 (protected-resource
//! metadata), RFC 8414 and OpenID Connect Discovery (authorization-server metadata), and the
//! RFC 6749 token response. Every document is size-capped by the transport (64 KiB), and
//! every list here has a stated bound.

use serde::Deserialize;
use url::Url;

use super::OAuthError;

/// Most `authorization_servers` entries a PRM may carry.
pub const MAX_AUTHORIZATION_SERVERS: usize = 16;
/// Most `scopes_supported` entries a PRM may carry.
pub const MAX_SCOPES: usize = 64;
/// Longest access token accepted.
pub const MAX_TOKEN_BYTES: usize = 16 * 1024;
/// Longest scope string sent to the token endpoint.
pub const MAX_SCOPE_BYTES: usize = 1024;

const PRM_WELL_KNOWN: &str = "/.well-known/oauth-protected-resource";
const AS_WELL_KNOWN: &str = "/.well-known/oauth-authorization-server";
const OIDC_WELL_KNOWN: &str = "/.well-known/openid-configuration";

/// A server-supplied or configured URL is usable only without userinfo and a fragment
/// (D-23-1-21 A). A query is legal and is never printed.
///
/// # Errors
/// [`OAuthError::UrlRefused`].
pub fn checked_url(raw: &str) -> Result<Url, OAuthError> {
    let url = Url::parse(raw).map_err(|_| OAuthError::UrlRefused)?;
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err(OAuthError::UrlRefused);
    }
    if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
        return Err(OAuthError::UrlRefused);
    }
    Ok(url)
}

/// True for `http` to a LITERAL loopback address (`127.0.0.0/8`, `::1`): the only plain-http
/// destination the operator's configuration can ask the outbound policy to admit
/// (D-23-1-18 A). A name, even `localhost`, is not one.
#[must_use]
pub fn is_loopback_http_literal(raw: &str) -> bool {
    let Ok(url) = checked_url(raw) else {
        return false;
    };
    if url.scheme() != "http" {
        return false;
    }
    // The URL parser also canonicalizes integer, hexadecimal and shortened
    // IPv4 host spellings. The loopback exception is for literal IP syntax only.
    let Some((_, rest)) = raw.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let address = if let Some(ipv6) = authority.strip_prefix('[') {
        ipv6.split_once(']').map_or("", |(ip, _)| ip)
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    address
        .parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

/// `scheme://host[:port]` of `url`, without a trailing slash.
fn origin(url: &Url) -> String {
    let mut out = format!("{}://{}", url.scheme(), url.host_str().unwrap_or_default());
    if let Some(port) = url.port() {
        out.push_str(&format!(":{port}"));
    }
    out
}

/// The canonical server URI of a configured MCP URL (MCP authorization, "Canonical Server
/// URI"): lowercase scheme and host, an explicit non-default port kept, the path kept, no
/// fragment, and no trailing `/` added or removed. A query or userinfo is refused.
///
/// # Errors
/// [`OAuthError::ConfigInvalid`].
pub fn canonical_resource(configured: &str) -> Result<String, OAuthError> {
    let url = checked_url(configured).map_err(|_| OAuthError::ConfigInvalid)?;
    if url.query().is_some() {
        return Err(OAuthError::ConfigInvalid);
    }
    let raw_has_path = configured
        .split_once("://")
        .is_some_and(|(_, rest)| rest.contains('/'));
    let mut out = origin(&url);
    if raw_has_path || url.path() != "/" {
        out.push_str(url.path());
    }
    Ok(out)
}

/// The RFC 9728 §3.1 well-known URIs of a resource, path-inserted first, then the root
/// (one URI when the resource has no path).
///
/// # Errors
/// [`OAuthError::ConfigInvalid`].
pub fn prm_urls(resource: &str) -> Result<Vec<String>, OAuthError> {
    let url = Url::parse(resource).map_err(|_| OAuthError::ConfigInvalid)?;
    let origin = origin(&url);
    let path = url.path().trim_end_matches('/');
    let root = format!("{origin}{PRM_WELL_KNOWN}");
    if path.is_empty() {
        return Ok(vec![root]);
    }
    Ok(vec![format!("{origin}{PRM_WELL_KNOWN}{path}"), root])
}

/// The authorization-server metadata URLs of an issuer, in the order of the MCP authorization
/// specification (RFC 8414 §3.1 for a path issuer, then OpenID Connect Discovery).
///
/// # Errors
/// [`OAuthError::ConfigInvalid`].
pub fn as_metadata_urls(issuer: &str) -> Result<Vec<String>, OAuthError> {
    let url = Url::parse(issuer).map_err(|_| OAuthError::ConfigInvalid)?;
    let origin = origin(&url);
    let path = url.path().trim_end_matches('/');
    if path.is_empty() {
        return Ok(vec![
            format!("{origin}{AS_WELL_KNOWN}"),
            format!("{origin}{OIDC_WELL_KNOWN}"),
        ]);
    }
    Ok(vec![
        format!("{origin}{AS_WELL_KNOWN}{path}"),
        format!("{origin}{OIDC_WELL_KNOWN}{path}"),
        format!("{origin}{path}{OIDC_WELL_KNOWN}"),
    ])
}

/// The protected-resource metadata members this client reads (others are ignored).
#[derive(Debug, Deserialize)]
pub struct ProtectedResourceMetadata {
    resource: Option<String>,
    authorization_servers: Option<Vec<String>>,
    scopes_supported: Option<Vec<String>>,
}

impl ProtectedResourceMetadata {
    /// # Errors
    /// [`OAuthError::ResponseMalformed`] for a body that is not the expected JSON or breaks a bound.
    pub fn parse(body: &[u8]) -> Result<Self, OAuthError> {
        let meta: Self = serde_json::from_slice(body).map_err(|_| OAuthError::ResponseMalformed)?;
        let servers = meta.authorization_servers.as_ref().map_or(0, Vec::len);
        let scopes = meta.scopes_supported.as_ref().map_or(0, Vec::len);
        if servers > MAX_AUTHORIZATION_SERVERS || scopes > MAX_SCOPES {
            return Err(OAuthError::ResponseMalformed);
        }
        Ok(meta)
    }

    /// RFC 9728 §3.3: `resource` must be identical to the canonical server URI; the pinned
    /// `issuer` must be one of the listed authorization servers. Returns the advertised scopes.
    ///
    /// # Errors
    /// [`OAuthError::ResourceMismatch`], [`OAuthError::IssuerNotAdvertised`].
    pub fn validate(&self, resource: &str, issuer: &str) -> Result<Option<String>, OAuthError> {
        if self.resource.as_deref() != Some(resource) {
            return Err(OAuthError::ResourceMismatch);
        }
        let listed = self
            .authorization_servers
            .as_ref()
            .is_some_and(|servers| servers.iter().any(|server| server == issuer));
        if !listed {
            return Err(OAuthError::IssuerNotAdvertised);
        }
        let scopes = self.scopes_supported.as_deref().unwrap_or_default();
        Ok((!scopes.is_empty()).then(|| scopes.join(" ")))
    }
}

/// The authorization-server metadata members this client reads (others are ignored).
#[derive(Debug, Deserialize)]
pub struct AuthorizationServerMetadata {
    issuer: Option<String>,
    token_endpoint: Option<String>,
    #[serde(default, deserialize_with = "present")]
    token_endpoint_auth_methods_supported: Option<Vec<String>>,
}

fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

impl AuthorizationServerMetadata {
    /// # Errors
    /// [`OAuthError::ResponseMalformed`].
    pub fn parse(body: &[u8]) -> Result<Self, OAuthError> {
        serde_json::from_slice(body).map_err(|_| OAuthError::ResponseMalformed)
    }

    /// RFC 8414 §3.3: `issuer` must be identical to the pinned issuer, byte for byte. The
    /// token endpoint must be a URL without userinfo or fragment, and the methods, when
    /// listed, must include `client_secret_basic` (an absent list means exactly that,
    /// RFC 8414 §2). Returns the token endpoint.
    ///
    /// # Errors
    /// [`OAuthError::IssuerMismatch`], [`OAuthError::ResponseMalformed`],
    /// [`OAuthError::UrlRefused`], [`OAuthError::AuthMethodUnsupported`].
    pub fn validate(&self, issuer: &str) -> Result<String, OAuthError> {
        if self.issuer.as_deref() != Some(issuer) {
            return Err(OAuthError::IssuerMismatch);
        }
        let endpoint = self
            .token_endpoint
            .as_deref()
            .ok_or(OAuthError::ResponseMalformed)?;
        checked_url(endpoint)?;
        if let Some(methods) = &self.token_endpoint_auth_methods_supported {
            if !methods.iter().any(|method| method == "client_secret_basic") {
                return Err(OAuthError::AuthMethodUnsupported);
            }
        }
        Ok(endpoint.to_owned())
    }
}

/// An access token response, validated.
pub struct TokenGrant {
    pub access_token: zeroize::Zeroizing<String>,
    /// `expires_in`, whole seconds; `None` when the server did not say.
    pub expires_in: Option<u64>,
}

#[derive(Deserialize)]
struct RawTokenResponse {
    #[serde(default, deserialize_with = "access_token")]
    access_token: Option<zeroize::Zeroizing<String>>,
    token_type: Option<String>,
    #[serde(default, deserialize_with = "present")]
    expires_in: Option<serde_json::Number>,
}

fn access_token<'de, D>(deserializer: D) -> Result<Option<zeroize::Zeroizing<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer).map(|value| value.map(zeroize::Zeroizing::new))
}

impl TokenGrant {
    /// RFC 6749 §5.1 and the extension: an `access_token`, a `token_type` of `Bearer`
    /// (any case), an optional numeric `expires_in`. The token is bounded and visible ASCII.
    ///
    /// # Errors
    /// [`OAuthError::ResponseMalformed`].
    pub fn parse(body: &[u8]) -> Result<Self, OAuthError> {
        let raw: RawTokenResponse =
            serde_json::from_slice(body).map_err(|_| OAuthError::ResponseMalformed)?;
        let access_token = raw.access_token.ok_or(OAuthError::ResponseMalformed)?;
        let bearer = raw
            .token_type
            .as_deref()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("bearer"));
        let visible = access_token.bytes().all(|byte| byte.is_ascii_graphic());
        if !bearer || access_token.is_empty() || access_token.len() > MAX_TOKEN_BYTES || !visible {
            return Err(OAuthError::ResponseMalformed);
        }
        let expires_in = match raw.expires_in {
            None => None,
            Some(number) => Some(seconds(&number).ok_or(OAuthError::ResponseMalformed)?),
        };
        Ok(Self {
            access_token,
            expires_in,
        })
    }
}

/// A positive `expires_in` that rounds down to a representable nonzero number of seconds.
fn seconds(number: &serde_json::Number) -> Option<u64> {
    if let Some(whole) = number.as_u64() {
        return (whole > 0).then_some(whole);
    }
    let fractional = number.as_f64()?;
    // `(u64::MAX as f64)` is 2^64. An unchecked cast here would saturate.
    (fractional >= 1.0 && fractional < u64::MAX as f64).then(|| fractional.floor() as u64)
}

/// A scope string safe to send: visible ASCII and spaces, no quote or backslash (RFC 6749 §3.3).
///
/// # Errors
/// [`OAuthError::ResponseMalformed`].
pub fn checked_scope(scope: &str) -> Result<&str, OAuthError> {
    let clean = scope.len() <= MAX_SCOPE_BYTES
        && scope
            .bytes()
            .all(|byte| (0x20..=0x7e).contains(&byte) && byte != b'"' && byte != b'\\');
    clean.then_some(scope).ok_or(OAuthError::ResponseMalformed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_canonical_uri_keeps_what_the_operator_typed() {
        assert_eq!(
            canonical_resource("HTTPS://Example.COM/mcp").unwrap(),
            "https://example.com/mcp"
        );
        assert_eq!(
            canonical_resource("https://example.com:8443/a/b/").unwrap(),
            "https://example.com:8443/a/b/"
        );
        assert_eq!(
            canonical_resource("https://example.com").unwrap(),
            "https://example.com"
        );
        assert_eq!(
            canonical_resource("https://example.com/").unwrap(),
            "https://example.com/"
        );
        assert_eq!(
            canonical_resource("https://example.com:443/mcp").unwrap(),
            "https://example.com/mcp"
        );
        assert_eq!(
            canonical_resource("http://127.0.0.1:9/mcp").unwrap(),
            "http://127.0.0.1:9/mcp"
        );
        for refused in [
            "https://u:p@example.com/mcp",
            "https://example.com/mcp#frag",
            "https://example.com/mcp?x=1",
            "ftp://example.com/mcp",
            "not a url",
        ] {
            assert_eq!(
                canonical_resource(refused),
                Err(OAuthError::ConfigInvalid),
                "{refused}"
            );
        }
    }

    #[test]
    fn the_prm_urls_are_path_inserted_then_root() {
        assert_eq!(
            prm_urls("https://h.example/a/b").unwrap(),
            [
                "https://h.example/.well-known/oauth-protected-resource/a/b",
                "https://h.example/.well-known/oauth-protected-resource"
            ]
        );
        assert_eq!(
            prm_urls("https://h.example:8443").unwrap(),
            ["https://h.example:8443/.well-known/oauth-protected-resource"]
        );
    }

    #[test]
    fn the_metadata_urls_follow_the_specified_order() {
        assert_eq!(
            as_metadata_urls("https://as.example/tenant1").unwrap(),
            [
                "https://as.example/.well-known/oauth-authorization-server/tenant1",
                "https://as.example/.well-known/openid-configuration/tenant1",
                "https://as.example/tenant1/.well-known/openid-configuration"
            ]
        );
        assert_eq!(
            as_metadata_urls("https://as.example").unwrap(),
            [
                "https://as.example/.well-known/oauth-authorization-server",
                "https://as.example/.well-known/openid-configuration"
            ]
        );
        assert_eq!(
            as_metadata_urls("https://as.example/t/").unwrap()[0],
            "https://as.example/.well-known/oauth-authorization-server/t"
        );
    }

    #[test]
    fn a_prm_must_name_the_resource_and_the_pinned_issuer() {
        let ok = br#"{"resource":"https://h/mcp","authorization_servers":["https://as","https://other"],"scopes_supported":["a","b"],"extra":1}"#;
        let meta = ProtectedResourceMetadata::parse(ok).unwrap();
        assert_eq!(
            meta.validate("https://h/mcp", "https://as")
                .unwrap()
                .as_deref(),
            Some("a b")
        );
        assert_eq!(
            meta.validate("https://h/mcp/", "https://as"),
            Err(OAuthError::ResourceMismatch)
        );
        assert_eq!(
            meta.validate("https://h/mcp", "https://as/"),
            Err(OAuthError::IssuerNotAdvertised)
        );
        let servers = vec!["\"https://as\""; MAX_AUTHORIZATION_SERVERS + 1].join(",");
        let long = format!(r#"{{"resource":"r","authorization_servers":[{servers}]}}"#);
        assert!(ProtectedResourceMetadata::parse(long.as_bytes()).is_err());
        assert!(ProtectedResourceMetadata::parse(b"[]").is_err());
        assert!(ProtectedResourceMetadata::parse(br#"{"resource":1}"#).is_err());
    }

    #[test]
    fn metadata_must_name_the_issuer_byte_for_byte() {
        let body = |issuer: &str| {
            format!(r#"{{"issuer":"{issuer}","token_endpoint":"https://as/token"}}"#)
        };
        for issuer in [
            "https://as/",
            "HTTPS://as",
            "https://as.evil",
            "https://as?x",
        ] {
            let meta = AuthorizationServerMetadata::parse(body(issuer).as_bytes()).unwrap();
            assert_eq!(
                meta.validate("https://as"),
                Err(OAuthError::IssuerMismatch),
                "{issuer}"
            );
        }
        let meta = AuthorizationServerMetadata::parse(body("https://as").as_bytes()).unwrap();
        assert_eq!(meta.validate("https://as").unwrap(), "https://as/token");
    }

    #[test]
    fn the_auth_method_list_must_contain_basic_when_present() {
        let with = |methods: &str| {
            let body = format!(
                r#"{{"issuer":"i","token_endpoint":"https://as/t","token_endpoint_auth_methods_supported":{methods}}}"#
            );
            AuthorizationServerMetadata::parse(body.as_bytes())?.validate("i")
        };
        assert!(with(r#"["client_secret_post","client_secret_basic"]"#).is_ok());
        assert_eq!(
            with(r#"["client_secret_post"]"#),
            Err(OAuthError::AuthMethodUnsupported)
        );
        assert_eq!(with("[]"), Err(OAuthError::AuthMethodUnsupported));
        assert_eq!(with("null"), Err(OAuthError::ResponseMalformed));
    }

    #[test]
    fn a_token_endpoint_with_userinfo_or_fragment_is_refused() {
        for endpoint in [
            "https://u:p@as/t",
            "https://as/t#f",
            "https://:p@as/t",
            "gopher://as/t",
        ] {
            let body = format!(r#"{{"issuer":"i","token_endpoint":"{endpoint}"}}"#);
            let meta = AuthorizationServerMetadata::parse(body.as_bytes()).unwrap();
            assert_eq!(
                meta.validate("i"),
                Err(OAuthError::UrlRefused),
                "{endpoint}"
            );
        }
        let missing = AuthorizationServerMetadata::parse(br#"{"issuer":"i"}"#).unwrap();
        assert_eq!(missing.validate("i"), Err(OAuthError::ResponseMalformed));
    }

    #[test]
    fn a_token_response_is_validated() {
        let grant =
            TokenGrant::parse(br#"{"access_token":"t0k","token_type":"BeArEr","expires_in":3600}"#)
                .unwrap();
        assert_eq!(grant.access_token.as_str(), "t0k");
        assert_eq!(grant.expires_in, Some(3600));
        let grant = TokenGrant::parse(br#"{"access_token":"t","token_type":"bearer"}"#).unwrap();
        assert_eq!(grant.expires_in, None);
        let grant =
            TokenGrant::parse(br#"{"access_token":"t","token_type":"bearer","expires_in":1.9}"#)
                .unwrap();
        assert_eq!(grant.expires_in, Some(1));
        let long = format!(
            r#"{{"access_token":"{}","token_type":"bearer"}}"#,
            "a".repeat(MAX_TOKEN_BYTES + 1)
        );
        for bad in [
            r#"{"token_type":"bearer"}"#,
            r#"{"access_token":"t"}"#,
            r#"{"access_token":"t","token_type":"mac"}"#,
            r#"{"access_token":"","token_type":"bearer"}"#,
            r#"{"access_token":"a b","token_type":"bearer"}"#,
            r#"{"access_token":"a\u00e9","token_type":"bearer"}"#,
            r#"{"access_token":"t","token_type":"bearer","expires_in":-1}"#,
            r#"{"access_token":"t","token_type":"bearer","expires_in":0}"#,
            r#"{"access_token":"t","token_type":"bearer","expires_in":0.9}"#,
            r#"{"access_token":"t","token_type":"bearer","expires_in":1e100}"#,
            r#"{"access_token":"t","token_type":"bearer","expires_in":null}"#,
            r#"{"access_token":"t","token_type":"bearer","expires_in":"60"}"#,
            "not json",
            long.as_str(),
        ] {
            assert!(TokenGrant::parse(bad.as_bytes()).is_err(), "{bad:.40}");
        }
        let exact = format!(
            r#"{{"access_token":"{}","token_type":"bearer"}}"#,
            "a".repeat(MAX_TOKEN_BYTES)
        );
        assert!(TokenGrant::parse(exact.as_bytes()).is_ok());
    }

    #[test]
    fn a_scope_is_checked_before_it_is_sent() {
        assert!(checked_scope("a b:c").is_ok());
        for bad in ["a\"b", "a\\b", "a\nb", "é"] {
            assert!(checked_scope(bad).is_err());
        }
        assert!(checked_scope(&"a".repeat(MAX_SCOPE_BYTES + 1)).is_err());
    }
}
