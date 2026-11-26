//! The `WWW-Authenticate` challenge of a 401 or 403 (RFC 9110 §11.6.1, RFC 6750 §3,
//! RFC 9728 §5.1), parsed from bounded input.
//!
//! The port returns ONE header value (the first), so only the first challenge in it is
//! read (D-23-1-06 A): anything that is not a `Bearer` challenge, or does not parse, is
//! "no readable challenge" and discovery falls back to the well-known URIs.

/// Longest header value read (D-23-1-06 A: challenge header ≤ 4 KiB).
pub const MAX_CHALLENGE_BYTES: usize = 4096;
const MAX_PARAMS: usize = 32;
const MAX_CHALLENGES: usize = 8;

/// One challenge: a scheme and its `name=value` parameters (names lowercased).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
    pub scheme: String,
    pub params: Vec<(String, String)>,
}

impl Challenge {
    /// The first parameter called `name` (case-insensitive).
    #[must_use]
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// What a `Bearer` challenge tells the client.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BearerChallenge {
    /// RFC 9728 `resource_metadata`: where the protected-resource metadata is.
    pub resource_metadata: Option<String>,
    /// `scope` the server asks for.
    pub scope: Option<String>,
    /// RFC 6750 `error` (`insufficient_scope`, `invalid_token`, …).
    pub error: Option<String>,
}

/// The first challenge of `header`, when it is a `Bearer` one. `None` for an absent,
/// oversized, unparsable or non-`Bearer`-first header.
#[must_use]
pub fn bearer_challenge(header: &str) -> Option<BearerChallenge> {
    let first = parse_challenges(header).ok()?.into_iter().next()?;
    if !first.scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    Some(BearerChallenge {
        resource_metadata: first.param("resource_metadata").map(str::to_owned),
        scope: first.param("scope").map(str::to_owned),
        error: first.param("error").map(str::to_owned),
    })
}

/// A header value this parser refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChallengeRefused;

fn is_tchar(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

fn is_token68(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._~+/".contains(&byte)
}

/// In practice some servers omit the quotes from a `resource_metadata` URL.
/// Preserve that legacy spelling without relaxing other auth-param tokens.
fn is_bare_value(byte: u8) -> bool {
    byte.is_ascii_graphic() && byte != b',' && byte != b'"'
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip_blanks(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.at += 1;
        }
    }

    fn skip_separators(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b',')) {
            self.at += 1;
        }
    }

    fn take_while(&mut self, accept: fn(u8) -> bool) -> &str {
        let start = self.at;
        while self.peek().is_some_and(accept) {
            self.at += 1;
        }
        // Only ASCII bytes are accepted above, so the slice is valid UTF-8.
        std::str::from_utf8(&self.bytes[start..self.at]).unwrap_or_default()
    }

    /// A quoted string (RFC 9110 §5.6.4); the cursor is on the opening quote.
    fn quoted(&mut self) -> Result<String, ChallengeRefused> {
        self.at += 1;
        let mut out = Vec::new();
        loop {
            match self.peek().ok_or(ChallengeRefused)? {
                b'"' => {
                    self.at += 1;
                    return String::from_utf8(out).map_err(|_| ChallengeRefused);
                }
                b'\\' => {
                    self.at += 1;
                    let byte = self
                        .peek()
                        .filter(|byte| quoted_byte(*byte))
                        .ok_or(ChallengeRefused)?;
                    out.push(byte);
                    self.at += 1;
                }
                byte if !quoted_byte(byte) => return Err(ChallengeRefused),
                byte => {
                    out.push(byte);
                    self.at += 1;
                }
            }
        }
    }
}

fn quoted_byte(byte: u8) -> bool {
    byte == b'\t' || (byte >= b' ' && byte != 0x7f)
}

/// Every challenge of `header`, within the bounds of this module.
///
/// # Errors
/// [`ChallengeRefused`] for input over [`MAX_CHALLENGE_BYTES`], an unterminated quote, a
/// control byte, or more than the allowed number of challenges or parameters.
pub fn parse_challenges(header: &str) -> Result<Vec<Challenge>, ChallengeRefused> {
    if header.len() > MAX_CHALLENGE_BYTES {
        return Err(ChallengeRefused);
    }
    let mut cursor = Cursor {
        bytes: header.as_bytes(),
        at: 0,
    };
    let mut challenges: Vec<Challenge> = Vec::new();
    let mut params = 0usize;
    loop {
        cursor.skip_separators();
        if cursor.peek().is_none() {
            return Ok(challenges);
        }
        let name = cursor.take_while(is_tchar).to_owned();
        if name.is_empty() {
            return Err(ChallengeRefused);
        }
        cursor.skip_blanks();
        if cursor.peek() == Some(b'=') {
            cursor.at += 1;
            cursor.skip_blanks();
            let value = match cursor.peek() {
                Some(b'"') => cursor.quoted()?,
                _ => {
                    let valid: fn(u8) -> bool = if name.eq_ignore_ascii_case("resource_metadata") {
                        is_bare_value
                    } else {
                        is_tchar
                    };
                    let value = cursor.take_while(valid);
                    if value.is_empty() {
                        return Err(ChallengeRefused);
                    }
                    value.to_owned()
                }
            };
            let current = challenges.last_mut().ok_or(ChallengeRefused)?;
            params += 1;
            if params > MAX_PARAMS || current.param(&name).is_some() {
                return Err(ChallengeRefused);
            }
            current.params.push((name.to_ascii_lowercase(), value));
            cursor.skip_blanks();
            if !matches!(cursor.peek(), None | Some(b',')) {
                return Err(ChallengeRefused);
            }
        } else {
            // A scheme, optionally followed by a token68 that this reader ignores.
            if challenges.len() == MAX_CHALLENGES {
                return Err(ChallengeRefused);
            }
            challenges.push(Challenge {
                scheme: name,
                params: Vec::new(),
            });
            skip_token68(&mut cursor);
        }
    }
}

fn skip_token68(cursor: &mut Cursor<'_>) {
    let start = cursor.at;
    if cursor.take_while(is_token68).is_empty() {
        return;
    }
    while cursor.peek() == Some(b'=') {
        cursor.at += 1;
    }
    cursor.skip_blanks();
    // A token68 ends at the next challenge separator, not merely at whitespace:
    // `name= value` and `name = value` are auth-params.
    if matches!(cursor.peek(), None | Some(b',')) {
        return;
    }
    cursor.at = start;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quoted_challenge_is_read() {
        let challenge = bearer_challenge(
            r#"Bearer realm="mcp", resource_metadata="https://h.example/.well-known/oauth-protected-resource/mcp", scope="files:read files:write""#,
        )
        .unwrap();
        assert_eq!(
            challenge.resource_metadata.as_deref(),
            Some("https://h.example/.well-known/oauth-protected-resource/mcp")
        );
        assert_eq!(challenge.scope.as_deref(), Some("files:read files:write"));
        assert_eq!(challenge.error, None);
    }

    #[test]
    fn unquoted_parameters_and_the_error_code_are_read() {
        let challenge = bearer_challenge(
            "bearer error=insufficient_scope, scope=a, resource_metadata=https://h/p",
        )
        .unwrap();
        assert_eq!(challenge.error.as_deref(), Some("insufficient_scope"));
        assert_eq!(challenge.scope.as_deref(), Some("a"));
        assert_eq!(challenge.resource_metadata.as_deref(), Some("https://h/p"));
    }

    #[test]
    fn an_escaped_quote_stays_inside_the_value() {
        let challenge = bearer_challenge(r#"Bearer scope="a\"b""#).unwrap();
        assert_eq!(challenge.scope.as_deref(), Some("a\"b"));
    }

    #[test]
    fn parameter_whitespace_is_not_token68_padding() {
        let challenge = bearer_challenge(
            "Bearer resource_metadata \t= \"https://h/p\", error= \tinsufficient_scope",
        )
        .unwrap();
        assert_eq!(challenge.resource_metadata.as_deref(), Some("https://h/p"));
        assert_eq!(challenge.error.as_deref(), Some("insufficient_scope"));
        assert_eq!(
            bearer_challenge("Bearer abc+/==, Basic realm=x"),
            Some(BearerChallenge::default())
        );
    }

    #[test]
    fn several_schemes_keep_their_own_parameters() {
        let challenges =
            parse_challenges(r#"Bearer scope="x", Basic realm="r", Negotiate abc=="#).unwrap();
        assert_eq!(challenges.len(), 3);
        assert_eq!(challenges[0].scheme, "Bearer");
        assert_eq!(challenges[0].param("scope"), Some("x"));
        assert_eq!(challenges[0].param("realm"), None);
        assert_eq!(challenges[1].param("realm"), Some("r"));
        assert_eq!(challenges[2].scheme, "Negotiate");
        assert!(challenges[2].params.is_empty());
    }

    #[test]
    fn a_non_bearer_first_challenge_is_no_challenge() {
        assert_eq!(
            bearer_challenge(r#"Basic realm="r", Bearer resource_metadata="https://h/p""#),
            None
        );
    }

    #[test]
    fn a_bare_bearer_is_a_challenge_without_parameters() {
        assert_eq!(bearer_challenge("Bearer"), Some(BearerChallenge::default()));
    }

    #[test]
    fn oversized_or_malformed_input_is_refused() {
        let long = format!(r#"Bearer scope="{}""#, "a".repeat(MAX_CHALLENGE_BYTES));
        assert_eq!(parse_challenges(&long), Err(ChallengeRefused));
        assert_eq!(bearer_challenge(&long), None);
        assert_eq!(bearer_challenge(r#"Bearer scope="open"#), None);
        assert_eq!(bearer_challenge("Bearer scope=\"a\u{1}\""), None);
        assert_eq!(bearer_challenge("resource_metadata=x"), None);
        assert_eq!(bearer_challenge("Bearer sc\u{e9}pe=1"), None);
        assert_eq!(bearer_challenge("Bearer error=first, ERROR=again"), None);
        assert_eq!(bearer_challenge("Bearer scope=\"a\\\u{1}\""), None);
        let params: Vec<_> = (0..=MAX_PARAMS).map(|i| format!("a{i}=b")).collect();
        let many = format!("Bearer {}", params.join(", "));
        assert_eq!(parse_challenges(&many), Err(ChallengeRefused));
        let schemes = "S, ".repeat(MAX_CHALLENGES + 1);
        assert_eq!(parse_challenges(&schemes), Err(ChallengeRefused));
    }
}
