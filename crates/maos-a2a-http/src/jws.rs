//! ES256 detached card signatures (A2A §8.4, RFC 7515 JSON serialization of
//! `AgentCardSignature`) with RFC 7638 thumbprints as `kid` (D-23-5-15 A).
//!
//! * Signing input: `b64url(protected) "." b64url(JCS(card without "signatures"))`.
//! * Verification trusts **only** keys the caller pinned. The protected header
//!   may carry exactly `alg` (= `ES256`), `kid` and `typ` (= `JOSE`); `jku`,
//!   `jwk`, `x5u`, `x5c`, `crit`, any unknown member and any unprotected
//!   `header` are refused, never followed (A2A v1.0.1 §8.4.2 lists `jku` as
//!   optional and §8.4.3 allows "a trusted key store"; this crate is the
//!   latter). The signature is verified against every pinned key whatever the
//!   `kid` says; `kid` is optional on verification and never selects key
//!   material.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use ring::digest;
use ring::rand::SystemRandom;
use ring::signature::{
    EcdsaKeyPair, KeyPair, UnparsedPublicKey, ECDSA_P256_SHA256_FIXED,
    ECDSA_P256_SHA256_FIXED_SIGNING,
};
use serde_json::{json, Map, Value};

const MAX_SIGNATURES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JwsError {
    /// Key material unusable (bad PKCS#8 or JWK).
    Key,
    /// The card is not a JSON object or cannot be canonicalized.
    Card,
    Rng,
    /// No `signatures` member, an empty or oversized one.
    NoSignature,
    /// Malformed signature entry or protected header.
    Malformed,
    /// `alg` is not `ES256` (including `none`).
    UnsupportedAlgorithm,
    /// `jku`, `jwk`, `x5u`, `x5c`, `crit`, an unknown member or an unprotected `header`.
    UntrustedHeader,
    /// No pinned key verifies any signature entry.
    UnknownKey,
    /// A signature whose `kid` names a pinned key does not verify.
    BadSignature,
}

impl std::fmt::Display for JwsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Key => "unusable key",
            Self::Card => "card is not canonicalizable",
            Self::Rng => "randomness unavailable",
            Self::NoSignature => "card carries no usable signatures member",
            Self::Malformed => "malformed signature",
            Self::UnsupportedAlgorithm => "unsupported algorithm",
            Self::UntrustedHeader => "untrusted header member",
            Self::UnknownKey => "signature key is not pinned",
            Self::BadSignature => "signature does not verify",
        })
    }
}

impl std::error::Error for JwsError {}

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn thumbprint(x: &[u8], y: &[u8]) -> String {
    // RFC 7638 §3.2: required members only, lexicographic order, no whitespace.
    let json = format!(
        r#"{{"crv":"P-256","kty":"EC","x":"{}","y":"{}"}}"#,
        b64(x),
        b64(y)
    );
    b64(digest::digest(&digest::SHA256, json.as_bytes()).as_ref())
}

fn jwk(x: &[u8], y: &[u8]) -> Value {
    json!({ "kty": "EC", "crv": "P-256", "x": b64(x), "y": b64(y) })
}

/// A pinned verification key (the card key's public half, distributed out of band).
#[derive(Clone, PartialEq, Eq)]
pub struct TrustedKey {
    point: [u8; 65],
    kid: String,
}

impl std::fmt::Debug for TrustedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrustedKey")
            .field("kid", &self.kid)
            .finish()
    }
}

impl TrustedKey {
    fn from_point(point: &[u8]) -> Result<Self, JwsError> {
        let point: [u8; 65] = point.try_into().map_err(|_| JwsError::Key)?;
        if point[0] != 4 {
            return Err(JwsError::Key);
        }
        let kid = thumbprint(&point[1..33], &point[33..]);
        Ok(Self { point, kid })
    }

    /// Parse a public P-256 JWK. A private member (`d`) is refused.
    pub fn from_jwk(jwk: &Value) -> Result<Self, JwsError> {
        let m = jwk.as_object().ok_or(JwsError::Key)?;
        if m.contains_key("d") || m.get("kty").and_then(Value::as_str) != Some("EC") {
            return Err(JwsError::Key);
        }
        if m.get("crv").and_then(Value::as_str) != Some("P-256") {
            return Err(JwsError::Key);
        }
        let coord = |k: &str| -> Result<Vec<u8>, JwsError> {
            let raw = URL_SAFE_NO_PAD
                .decode(m.get(k).and_then(Value::as_str).ok_or(JwsError::Key)?)
                .map_err(|_| JwsError::Key)?;
            if raw.len() == 32 {
                Ok(raw)
            } else {
                Err(JwsError::Key)
            }
        };
        let mut point = vec![4u8];
        point.extend(coord("x")?);
        point.extend(coord("y")?);
        Self::from_point(&point)
    }

    /// RFC 7638 thumbprint, the `kid` of signatures this key verifies.
    pub fn kid(&self) -> &str {
        &self.kid
    }
}

/// The card-signing private key.
pub struct CardSigner {
    pair: EcdsaKeyPair,
    rng: SystemRandom,
    public: TrustedKey,
}

impl std::fmt::Debug for CardSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CardSigner")
            .field("kid", &self.public.kid)
            .finish()
    }
}

impl CardSigner {
    /// A fresh PKCS#8 document for key custody (the caller writes it `0600`).
    pub fn generate_pkcs8() -> Result<Vec<u8>, JwsError> {
        let rng = SystemRandom::new();
        EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
            .map(|d| d.as_ref().to_vec())
            .map_err(|_| JwsError::Rng)
    }

    pub fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, JwsError> {
        let rng = SystemRandom::new();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8, &rng)
            .map_err(|_| JwsError::Key)?;
        let public = TrustedKey::from_point(pair.public_key().as_ref())?;
        Ok(Self { pair, rng, public })
    }

    pub fn kid(&self) -> &str {
        &self.public.kid
    }

    pub fn trusted_key(&self) -> TrustedKey {
        self.public.clone()
    }

    /// The public JWK to write beside the key (`.pub.jwk`).
    pub fn public_jwk(&self) -> Value {
        jwk(&self.public.point[1..33], &self.public.point[33..])
    }

    /// Replace `card["signatures"]` by one ES256 signature over the card
    /// without that member.
    pub fn sign_card(&self, card: Value) -> Result<Value, JwsError> {
        let header = format!(
            r#"{{"alg":"ES256","kid":"{}","typ":"JOSE"}}"#,
            self.public.kid
        );
        self.sign_with_protected(card, &header)
    }

    /// Add this key's signature beside the ones `card` carries (a staged rotation key). The payload excludes
    /// `signatures`, so every entry signs the same bytes.
    ///
    /// # Errors
    /// As [`Self::sign_card`], or a card without a `signatures` list.
    pub fn co_sign(&self, mut card: Value) -> Result<Value, JwsError> {
        let mut own = self.sign_card(card.clone())?;
        let entry = own["signatures"]
            .as_array_mut()
            .and_then(Vec::pop)
            .ok_or(JwsError::Card)?;
        card["signatures"]
            .as_array_mut()
            .ok_or(JwsError::NoSignature)?
            .push(entry);
        Ok(card)
    }

    pub(crate) fn sign_with_protected(
        &self,
        mut card: Value,
        header_json: &str,
    ) -> Result<Value, JwsError> {
        let obj = card.as_object_mut().ok_or(JwsError::Card)?;
        obj.remove("signatures");
        let payload = signing_payload(&card)?;
        let protected = b64(header_json.as_bytes());
        let input = format!("{protected}.{}", b64(&payload));
        let sig = self
            .pair
            .sign(&self.rng, input.as_bytes())
            .map_err(|_| JwsError::Rng)?;
        let entry = json!({ "protected": protected, "signature": b64(sig.as_ref()) });
        if let Some(obj) = card.as_object_mut() {
            obj.insert("signatures".to_owned(), Value::Array(vec![entry]));
        }
        Ok(card)
    }
}

/// The bytes a card's signatures are over: the specification's form (A2A 8.4.1) without `signatures`, in JCS.
///
/// # Errors
/// [`JwsError::Card`] for a value that is no JSON object or cannot be canonicalized.
pub fn signing_payload(card: &Value) -> Result<Vec<u8>, JwsError> {
    let obj = card.as_object().ok_or(JwsError::Card)?;
    let mut form: Map<String, Value> = crate::canonical::specification_form(obj);
    form.remove("signatures");
    crate::jcs::canonicalize(&Value::Object(form)).map_err(|_| JwsError::Card)
}

/// Parse a wire card without duplicate fields and verify that exact value.
pub fn verify_card_json(bytes: &[u8], trusted: &[TrustedKey]) -> Result<(Value, String), JwsError> {
    let card = crate::strict::parse(bytes).map_err(|_| JwsError::Malformed)?;
    let kid = verify_card(&card, trusted)?;
    Ok((card, kid))
}

/// The signature entries of `card`: one to [`MAX_SIGNATURES`].
///
/// # Errors
/// [`JwsError::Card`] for a value that is no object, [`JwsError::NoSignature`] otherwise.
pub fn signature_entries(card: &Value) -> Result<&[Value], JwsError> {
    let obj = card.as_object().ok_or(JwsError::Card)?;
    obj.get("signatures")
        .and_then(Value::as_array)
        .filter(|s| !s.is_empty() && s.len() <= MAX_SIGNATURES)
        .map(Vec::as_slice)
        .ok_or(JwsError::NoSignature)
}

/// Verify `card` against pinned keys. Every signature entry must be
/// well-formed and free of untrusted headers; at least one must verify under
/// a pinned key. Returns the `kid` that verified first.
pub fn verify_card(card: &Value, trusted: &[TrustedKey]) -> Result<String, JwsError> {
    let keys: Vec<&TrustedKey> = trusted.iter().collect();
    verify_card_by(card, &keys).map(|mut kids| kids.swap_remove(0))
}

/// [`verify_card`], returning the `kid` of every pinned key that verified an entry, in entry order. Never empty.
///
/// # Errors
/// As [`verify_card`].
pub fn verify_card_by(card: &Value, trusted: &[&TrustedKey]) -> Result<Vec<String>, JwsError> {
    let sigs = signature_entries(card)?;
    let payload_b64 = b64(&signing_payload(card)?);

    let mut verified: Vec<String> = Vec::new();
    let mut matched_key_failed = false;
    for entry in sigs {
        let e = entry.as_object().ok_or(JwsError::Malformed)?;
        if e.contains_key("header") {
            return Err(JwsError::UntrustedHeader);
        }
        if e.keys().any(|k| k != "protected" && k != "signature") {
            return Err(JwsError::Malformed);
        }
        let protected_b64 = e
            .get("protected")
            .and_then(Value::as_str)
            .ok_or(JwsError::Malformed)?;
        let sig = URL_SAFE_NO_PAD
            .decode(
                e.get("signature")
                    .and_then(Value::as_str)
                    .ok_or(JwsError::Malformed)?,
            )
            .map_err(|_| JwsError::Malformed)?;
        if sig.len() != 64 {
            return Err(JwsError::Malformed);
        }
        let header_bytes = URL_SAFE_NO_PAD
            .decode(protected_b64)
            .map_err(|_| JwsError::Malformed)?;
        let header = crate::strict::parse(&header_bytes).map_err(|_| JwsError::Malformed)?;
        let h = header.as_object().ok_or(JwsError::Malformed)?;
        for k in h.keys() {
            if !matches!(k.as_str(), "alg" | "kid" | "typ") {
                return Err(JwsError::UntrustedHeader);
            }
        }
        if h.get("alg").and_then(Value::as_str) != Some("ES256") {
            return Err(JwsError::UnsupportedAlgorithm);
        }
        if let Some(t) = h.get("typ") {
            if t.as_str() != Some("JOSE") {
                return Err(JwsError::Malformed);
            }
        }
        // `kid` is informational (A2A §8.4.2 makes the signer's `kid` free
        // text: a third party may use any label). It never selects key
        // material; the signature is tried against every pinned key. A
        // `kid` that names a pinned key's thumbprint only classifies a
        // failure as a bad signature rather than an unknown key.
        let kid_hint = match h.get("kid") {
            None => None,
            Some(k) => Some(k.as_str().ok_or(JwsError::Malformed)?),
        };
        let input = format!("{protected_b64}.{payload_b64}");
        let ok = trusted.iter().find(|key| {
            UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, &key.point[..])
                .verify(input.as_bytes(), &sig)
                .is_ok()
        });
        match ok {
            Some(key) => verified.push(key.kid.clone()),
            None => {
                if kid_hint.is_some_and(|k| trusted.iter().any(|t| t.kid == k)) {
                    matched_key_failed = true;
                }
            }
        }
    }
    if matched_key_failed {
        return Err(JwsError::BadSignature);
    }
    if verified.is_empty() {
        return Err(JwsError::UnknownKey);
    }
    Ok(verified)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signer() -> CardSigner {
        CardSigner::from_pkcs8(&CardSigner::generate_pkcs8().unwrap()).unwrap()
    }

    fn card() -> Value {
        json!({"name":"a","version":"1","skills":[{"id":"a","tags":[]}]})
    }

    #[test]
    fn kid_is_the_independent_rfc7638_thumbprint() {
        let s = signer();
        let j = s.public_jwk();
        let expect = b64(digest::digest(
            &digest::SHA256,
            format!(
                r#"{{"crv":"P-256","kty":"EC","x":"{}","y":"{}"}}"#,
                j["x"].as_str().unwrap(),
                j["y"].as_str().unwrap()
            )
            .as_bytes(),
        )
        .as_ref());
        assert_eq!(s.kid(), expect);
        assert_eq!(TrustedKey::from_jwk(&j).unwrap().kid(), s.kid());
    }

    #[test]
    fn signed_untouched_card_verifies_and_tamper_fails() {
        let s = signer();
        let signed = s.sign_card(card()).unwrap();
        assert_eq!(verify_card(&signed, &[s.trusted_key()]).unwrap(), s.kid());
        let mut bad = signed.clone();
        bad["name"] = json!("b");
        assert_eq!(
            verify_card(&bad, &[s.trusted_key()]),
            Err(JwsError::BadSignature)
        );
        assert_eq!(
            verify_card(&signed, &[signer().trusted_key()]),
            Err(JwsError::UnknownKey)
        );
    }

    #[test]
    fn untrusted_headers_are_refused_even_when_validly_signed() {
        let s = signer();
        for extra in [
            r#","jku":"https://evil.example/jwks""#,
            r#","jwk":{}"#,
            r#","x5u":"https://e""#,
            r#","crit":["b64"]"#,
            r#","x":1"#,
        ] {
            let header = format!(
                r#"{{"alg":"ES256","kid":"{}","typ":"JOSE"{extra}}}"#,
                s.kid()
            );
            let signed = s.sign_with_protected(card(), &header).unwrap();
            assert_eq!(
                verify_card(&signed, &[s.trusted_key()]),
                Err(JwsError::UntrustedHeader),
                "{extra}"
            );
        }
        let header = format!(r#"{{"alg":"none","kid":"{}"}}"#, s.kid());
        let signed = s.sign_with_protected(card(), &header).unwrap();
        assert_eq!(
            verify_card(&signed, &[s.trusted_key()]),
            Err(JwsError::UnsupportedAlgorithm)
        );
        let mut hdr = s.sign_card(card()).unwrap();
        hdr["signatures"][0]["header"] = json!({"jku":"x"});
        assert_eq!(
            verify_card(&hdr, &[s.trusted_key()]),
            Err(JwsError::UntrustedHeader)
        );
    }

    #[test]
    fn signatures_member_is_excluded_from_payload() {
        let s = signer();
        let once = s.sign_card(card()).unwrap();
        let twice = s.sign_card(once).unwrap();
        assert_eq!(verify_card(&twice, &[s.trusted_key()]).unwrap(), s.kid());
    }
}
