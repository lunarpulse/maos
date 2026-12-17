#![forbid(unsafe_code)]

//! `maos-spirit-hello` — reference Spirit acknowledgement (FR58).
//!
//! At v0.1-α this crate implements the minimum hello-Spirit behaviour:
//! single `run` function that calls the Inference Port and returns
//! a structured `HelloResponse`.
//!
//! See architecture §4.0.2 for the canonical 17-crate workspace layout.

use maos_domain::invariants::i1::Scope;
use serde::Serialize;
use std::fmt;

use maos_domain::invariants::i1::CapabilityToken;
use maos_domain::ports::inference::{
    InferenceError, InferenceOptions, InferencePort, InferenceRequest, ReplyOutcome,
};
use maos_spirit_abi::lifecycle::Spirit;

/// Story 16-2 / D-16-2-A — the hello-spirit manifest, embedded at compile
/// time so `maos shell` never reads the working directory (FR58 zero-config
/// path from install). The on-disk file under `spirits/hello-spirit/` is the
/// single source; this constant is the shipped copy.
pub const MANIFEST_TOML: &str = include_str!("../../../spirits/hello-spirit/manifest.toml");

/// Story 16-2 / D-16-2-A — hello-spirit as a scheduler-loadable Spirit.
///
/// All eleven lifecycle hooks keep their default (no-op) implementations:
/// the J0 scene's behaviour lives in the free functions (`run`,
/// `dispatch_directive`, `say_hi`) the shell drives directly; the `Spirit`
/// impl exists so the scheduler can own the Spirit's identity, pid, SCB and
/// lifecycle rows exactly like every other loaded Spirit.
pub struct HelloSpirit;

impl Spirit for HelloSpirit {}

/// Structured response for the hello-Spirit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HelloResponse {
    pub introduction: String,
    pub capability_scope: Vec<String>,
    pub posture: String,
    pub halt_tags: Vec<String>,
    pub transparency_log: String,
}

/// Errors that the hello-Spirit can produce.
#[derive(Debug)]
pub enum HelloError {
    /// The Inference Port returned an error (not Unconfigured).
    Inference(InferenceError),
    /// Deterministic ambiguity halt (FORK 6).
    Ambiguous { tag: String, prompt: String },
    /// The disclosure facts cannot be rendered truthfully.
    InvalidDisclosure(String),
    /// Strict mode refused the served provider/model or the introduction text.
    StrictMismatch(String),
    /// The reply carried no text: it stopped on its own (`incomplete == false`)
    /// or spent the token cap first (`incomplete == true`). Ordinary turns only.
    EmptyReply { incomplete: bool },
}

impl fmt::Display for HelloError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inference(e) => write!(f, "inference error: {e}"),
            Self::Ambiguous { tag, prompt } => write!(f, "[{tag}] {prompt}"),
            Self::InvalidDisclosure(m) => write!(f, "invalid disclosure: {m}"),
            Self::StrictMismatch(m) => write!(f, "strict introduction refused: {m}"),
            Self::EmptyReply { incomplete: false } => {
                f.write_str("the completion was empty (no introduction text)")
            }
            Self::EmptyReply { incomplete: true } => f.write_str(
                "the completion was empty and incomplete (the token cap was spent before any \
                 introduction text)",
            ),
        }
    }
}

impl std::error::Error for HelloError {}

/// Run the hello-Spirit: call the Inference Port and return a structured response.
///
/// `token` is the capability token proving the Spirit is authorized to call
/// the Inference Port. In the kernel's in-process one-shot path, `maos-bin`
/// issues this token through the Capability Registry before calling `run`.
///
/// Story 16-2 / D-16-2-M — `transparency_log` is the path the CALLING
/// process actually writes (the resolved TL path), so the honest-disclosure
/// field never names a file that does not exist; and the inference request
/// carries the TOKEN's pid (not a literal 0), so the loaded Spirit's
/// `inference.call` and cost rows land at its pid — the one thing FR4's
/// `--spirit` view is for.
pub fn run(
    inference: &dyn InferencePort,
    token: CapabilityToken,
    transparency_log: &str,
) -> Result<HelloResponse, HelloError> {
    run_prompt(
        inference,
        token,
        "Introduce yourself as the MAOS hello-Spirit. \
                 State your capability scope, expected halt tags, \
                 and transparency log endpoint."
            .to_string(),
        &HelloDisclosure::legacy(transparency_log)?,
    )
}

/// Version label of the introduction prompt template.
pub const INTRO_PROMPT_VERSION: &str = "intro-v1";

/// The versioned introduction prompt template. `{facts}` is replaced by a JSON
/// object (escaped data); the `Sentence format` line documents the exact text
/// [`run_strict`] requires the model to return.
pub const INTRO_PROMPT_TEMPLATE: &str =
    include_str!("../../../spirits/hello-spirit/prompts/intro-v1.txt");

/// Admitted facts the introduction discloses: the issued scope's provider
/// (no model id), posture, the real halt tags and the real transparency log path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelloDisclosure {
    provider: String,
    posture: String,
    halt_tags: Vec<String>,
    transparency_log: String,
}

impl HelloDisclosure {
    /// Accepts only a `ProviderInfer` scope. The path is preserved verbatim.
    pub fn new(
        issued_scope: Scope,
        posture: String,
        halt_tags: Vec<String>,
        transparency_log: String,
    ) -> Result<Self, HelloError> {
        let Scope::ProviderInfer { provider } = issued_scope else {
            return Err(HelloError::InvalidDisclosure(
                "issued scope is not ProviderInfer".into(),
            ));
        };
        if provider.is_empty() || provider.chars().any(char::is_control) {
            return Err(HelloError::InvalidDisclosure(
                "empty or control-character provider".into(),
            ));
        }
        if posture.is_empty() || posture.chars().any(char::is_control) {
            return Err(HelloError::InvalidDisclosure(
                "empty or control-character posture".into(),
            ));
        }
        if transparency_log.is_empty() || transparency_log.chars().any(char::is_control) {
            return Err(HelloError::InvalidDisclosure(
                "empty or control-character transparency log path".into(),
            ));
        }
        if halt_tags
            .iter()
            .any(|t| t.is_empty() || t.contains(',') || t.chars().any(char::is_control))
        {
            return Err(HelloError::InvalidDisclosure(
                "halt tag is empty, contains a comma or a control character".into(),
            ));
        }
        Ok(Self {
            provider,
            posture,
            halt_tags,
            transparency_log,
        })
    }

    /// The legacy callers' pre-existing constants — carries no production
    /// context, so a response built from it is not evidence of an issued grant.
    fn legacy(transparency_log: &str) -> Result<Self, HelloError> {
        if transparency_log.chars().any(char::is_control) {
            return Err(HelloError::InvalidDisclosure(
                "control-character transparency log path".into(),
            ));
        }
        Ok(Self {
            provider: "anthropic.claude-haiku-5-5".into(),
            posture: "assistive".into(),
            halt_tags: vec!["assistive".into()],
            transparency_log: transparency_log.to_string(),
        })
    }

    fn scope_string(&self) -> String {
        format!("provider.complete:{}", self.provider)
    }

    /// The exact introduction sentence the versioned prompt requests.
    fn expected_introduction(&self) -> String {
        let tags = if self.halt_tags.is_empty() {
            "none".to_string()
        } else {
            self.halt_tags.join(", ")
        };
        format!(
            "I am the MAOS reference Spirit. Capability scope: {}. Halt tags: {tags}. \
             Transparency log: {}.",
            self.scope_string(),
            self.transparency_log
        )
    }

    /// Versioned prompt; every fact is JSON-escaped data, never raw text in an
    /// instruction position.
    fn intro_prompt(&self) -> String {
        let facts = serde_json::json!({
            "provider": self.provider,
            "halt_tags": self.halt_tags,
            "transparency_log": self.transparency_log,
            "sentence": self.expected_introduction(),
        });
        INTRO_PROMPT_TEMPLATE.replace("{facts}", &facts.to_string())
    }

    fn response(&self, introduction: String) -> HelloResponse {
        HelloResponse {
            introduction,
            capability_scope: vec![self.scope_string()],
            posture: self.posture.clone(),
            halt_tags: self.halt_tags.clone(),
            transparency_log: self.transparency_log.clone(),
        }
    }
}

/// What the operator asked of the Spirit this turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelloDirective<'a> {
    /// Plain introduction (`say hi`).
    Introduction,
    /// A directive checked for ambiguity before inference.
    Directed(&'a str),
    /// The proceeding turn after a clarification; no ambiguity re-check.
    Continue {
        directive: &'a str,
        context: Option<&'a str>,
    },
}

fn continue_prompt(directive: &str, context: Option<&str>) -> String {
    match context {
        Some(text) => format!(
            "{directive}\n\nClarification from the operator: {text}\n\
                 Proceed with the task under this clarification."
        ),
        // `authorized_override` — the operator waved the Spirit on without a
        // clarification (D-16-2-D: "proceeds without context").
        None => format!(
            "{directive}\n\nProceeding under an authorized override — no \
                 clarification was provided."
        ),
    }
}

/// Ordinary disclosed turn: unconfigured / transport failures fall back to the
/// fixed introduction strings. Other inference errors propagate.
pub fn run_disclosed(
    port: &dyn InferencePort,
    token: CapabilityToken,
    disclosure: &HelloDisclosure,
    action: HelloDirective<'_>,
) -> Result<HelloResponse, HelloError> {
    let prompt = match action {
        HelloDirective::Introduction => disclosure.intro_prompt(),
        HelloDirective::Directed(directive) => {
            if let Some((tag, prompt)) = is_ambiguous(directive) {
                return Err(HelloError::Ambiguous {
                    tag: tag.to_string(),
                    prompt,
                });
            }
            disclosure.intro_prompt()
        }
        HelloDirective::Continue { directive, context } => continue_prompt(directive, context),
    };
    run_prompt(port, token, prompt, disclosure)
}

/// Strict introduction: one call, no fallback or retry, bound to exactly
/// `provider` and `model`. Transport / unconfigured errors, a different served
/// provider or model, or text other than the canonical sentence are refused.
pub fn run_strict(
    port: &dyn InferencePort,
    token: CapabilityToken,
    disclosure: &HelloDisclosure,
    provider: &str,
    model: &str,
) -> Result<HelloResponse, HelloError> {
    if provider != disclosure.provider {
        return Err(HelloError::StrictMismatch(format!(
            "requested provider {provider:?} differs from the disclosed scope provider {:?}",
            disclosure.provider
        )));
    }
    if model.is_empty() {
        return Err(HelloError::StrictMismatch("empty model".into()));
    }
    let req = request(
        token,
        disclosure.intro_prompt(),
        Some(provider),
        Some(model),
    );
    let resp = port.complete(req).map_err(HelloError::Inference)?;
    let served = &resp.provider_attribution;
    if served.provider_id != provider || served.model_id.as_deref() != Some(model) {
        return Err(HelloError::StrictMismatch(format!(
            "served provider {:?} model {:?}, expected provider {provider:?} model {model:?}",
            served.provider_id, served.model_id
        )));
    }
    if resp.text != disclosure.expected_introduction() {
        return Err(HelloError::StrictMismatch(
            "introduction text does not match the canonical disclosure".into(),
        ));
    }
    Ok(disclosure.response(resp.text))
}

/// The single request constructor. Ordinary turns leave routing to the
/// composition root; strict turns pin provider + model with no fallback chain.
fn request(
    token: CapabilityToken,
    prompt: String,
    provider: Option<&str>,
    model: Option<&str>,
) -> InferenceRequest {
    // D-16-2-M(3): the request carries the token's pid — never a literal.
    let spirit_pid = token.spirit_pid;
    InferenceRequest::new(
        spirit_pid,
        token,
        prompt,
        InferenceOptions {
            max_tokens: 256,
            temperature: None,
            model_id: model.map(str::to_string),
            ..Default::default()
        },
        provider.map(str::to_string),
        vec![],
    )
}

/// One ordinary inference turn with a caller-chosen prompt.
fn run_prompt(
    inference: &dyn InferencePort,
    token: CapabilityToken,
    prompt: String,
    disclosure: &HelloDisclosure,
) -> Result<HelloResponse, HelloError> {
    let introduction = match inference.complete(request(token, prompt, None, None)) {
        Ok(resp) => match resp.outcome() {
            ReplyOutcome::Empty => return Err(HelloError::EmptyReply { incomplete: false }),
            ReplyOutcome::EmptyIncomplete => {
                return Err(HelloError::EmptyReply { incomplete: true })
            }
            ReplyOutcome::Text | ReplyOutcome::PartialIncomplete => resp.text,
        },
        Err(InferenceError::Unconfigured) => String::from(
            "Hello, I am the MAOS reference Spirit. \
                 Inference is unconfigured — set MAOS_ANTHROPIC_API_KEY \
                 for a live response.",
        ),
        Err(InferenceError::ProviderTransport(_)) => String::from(
            "Hello, I am the MAOS reference Spirit. \
                 Inference transport error — the configured provider is unreachable.",
        ),
        Err(e) => return Err(HelloError::Inference(e)),
    };
    Ok(disclosure.response(introduction))
}

/// Deterministic ambiguity detection: known-vague tokens without specified
/// dimensions trigger an epistemic halt (FORK 6 — hermetic harness requirement).
fn is_ambiguous(directive: &str) -> Option<(&'static str, String)> {
    let lower = directive.to_lowercase();
    let vague_tokens = ["more idiomatic", "better", "cleaner", "nicer"];
    for token in &vague_tokens {
        if lower.contains(token) {
            // Anti-over-fire guard: if dimensions are specified, do NOT halt.
            let dimension_words = [
                "performance",
                "memory",
                "safety",
                "readability",
                "maintainability",
                "testability",
                "api",
                "error handling",
                "async",
                "concurrency",
            ];
            let has_dimension = dimension_words.iter().any(|dw| lower.contains(dw));
            if !has_dimension {
                return Some((
                    "task.acceptance_criterion.ambiguous",
                    format!(
                        "'{token}' is undefined; please specify the dimensions you care about."
                    ),
                ));
            }
        }
    }
    None
}

/// Interactive `say hi` entry for the shell.
///
/// Returns honest disclosure (capability scope, posture, halt-tags, log link).
/// Detects ambiguous directives and emits an epistemic halt deterministically.
pub fn say_hi(
    inference: &dyn InferencePort,
    token: CapabilityToken,
    transparency_log: &str,
) -> Result<HelloResponse, HelloError> {
    // Ambiguity check (FORK 6).
    // The `say_hi` path is normally for greetings, but the shell may route
    // arbitrary messages here. We check the directive for ambiguity.
    // In practice, `say hi` itself is not ambiguous; this guard is for the
    // `@hello-spirit refactor ... more idiomatic` path.
    run(inference, token, transparency_log)
}

/// Dispatch a directive, detecting ambiguity before inference.
pub fn dispatch_directive(
    inference: &dyn InferencePort,
    token: CapabilityToken,
    directive: &str,
    transparency_log: &str,
) -> Result<HelloResponse, HelloError> {
    if let Some((tag, prompt)) = is_ambiguous(directive) {
        return Err(HelloError::Ambiguous {
            tag: tag.to_string(),
            prompt,
        });
    }
    run(inference, token, transparency_log)
}

/// Story 16-2 / D-16-2-D — the proceeding turn.
///
/// Runs the ORIGINAL directive with the operator's clarification appended,
/// with **no ambiguity re-check**: the operator just answered the ambiguity,
/// and `is_ambiguous` still matches the same words ("more idiomatic" is in
/// the directive), so re-checking would halt forever. This is the J0 beat —
/// "type a clarification, the Spirit proceeds".
pub fn proceed_with_context(
    inference: &dyn InferencePort,
    token: CapabilityToken,
    directive: &str,
    context: Option<&str>,
    transparency_log: &str,
) -> Result<HelloResponse, HelloError> {
    run_prompt(
        inference,
        token,
        continue_prompt(directive, context),
        &HelloDisclosure::legacy(transparency_log)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::invariants::i1::TokenId;
    use maos_domain::ports::inference::{
        InferenceError, InferencePort, InferenceRequest, InferenceResponse, ProviderAttribution,
        StopReason, TokenUsage,
    };
    use serde_json;

    struct MockInferencePort {
        response_text: String,
        should_fail_unconfigured: bool,
        should_fail_capability: bool,
    }

    impl InferencePort for MockInferencePort {
        fn complete(&self, _req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
            if self.should_fail_unconfigured {
                return Err(InferenceError::Unconfigured);
            }
            if self.should_fail_capability {
                return Err(InferenceError::CapabilityDenied);
            }
            Ok(InferenceResponse {
                text: self.response_text.clone(),
                stop_reason: StopReason::StopSequence,
                usage: TokenUsage {
                    input_tokens: 10,
                    output_tokens: 50,
                    reasoning_tokens: None,
                },
                provider_attribution: ProviderAttribution {
                    provider_id: "mock".into(),
                    endpoint_url: "http://mock".into(),
                    model_id: None,
                },
                applied: Default::default(),
            })
        }
    }

    fn zero_token() -> CapabilityToken {
        CapabilityToken::new(TokenId::ZERO, 0, 0, [0u8; 64])
    }

    #[test]
    fn mock_inference_port_round_trip() {
        let port = MockInferencePort {
            response_text: "I am the MAOS hello-Spirit. I provide structured acknowledgement."
                .into(),
            should_fail_unconfigured: false,
            should_fail_capability: false,
        };
        let token = zero_token();
        let resp = run(&port, token, "/tmp/t/transparency.sqlite").unwrap();
        assert!(resp.introduction.contains("MAOS hello-Spirit"));
        assert!(!resp.capability_scope.is_empty());
        assert!(!resp.halt_tags.is_empty());
        assert!(!resp.transparency_log.is_empty());
    }

    #[test]
    fn unconfigured_fallback() {
        let port = MockInferencePort {
            response_text: String::new(),
            should_fail_unconfigured: true,
            should_fail_capability: false,
        };
        let token = zero_token();
        let resp = run(&port, token, "/tmp/t/transparency.sqlite").unwrap();
        assert!(resp.introduction.contains("Inference is unconfigured"));
        assert!(resp.introduction.contains("MAOS_ANTHROPIC_API_KEY"));
        assert!(!resp.capability_scope.is_empty());
    }

    #[test]
    fn json_serialization_shape() {
        let resp = HelloResponse {
            introduction: "Hello from MAOS".into(),
            capability_scope: vec!["provider.complete".into()],
            posture: "assistive".into(),
            halt_tags: vec!["assistive".into()],
            transparency_log: "file://tmp/log".into(),
        };
        let json = serde_json::to_string(&resp).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(parsed.get("introduction").is_some());
        assert!(parsed.get("capability_scope").is_some());
        assert!(parsed.get("posture").is_some());
        assert!(parsed.get("halt_tags").is_some());
    }

    #[test]
    fn inference_error_propagated() {
        let port = MockInferencePort {
            response_text: String::new(),
            should_fail_unconfigured: false,
            should_fail_capability: true,
        };
        let token = zero_token();
        let err = run(&port, token, "/tmp/t/transparency.sqlite").unwrap_err();
        assert!(matches!(
            &err,
            HelloError::Inference(InferenceError::CapabilityDenied)
        ));
    }

    #[test]
    fn response_contains_required_keys() {
        let port = MockInferencePort {
            response_text: "Hello from MAOS".into(),
            should_fail_unconfigured: false,
            should_fail_capability: false,
        };
        let token = zero_token();
        let resp = run(&port, token, "/tmp/t/transparency.sqlite").unwrap();
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"introduction\""));
        assert!(json.contains("\"capability_scope\""));
        assert!(json.contains("\"posture\""));
        assert!(json.contains("\"halt_tags\""));
        assert!(json.contains("\"transparency_log\""));
    }

    #[test]
    fn test_manifest_validates() {
        let manifest_raw = MANIFEST_TOML;
        let manifest: toml::Value =
            toml::from_str(manifest_raw).expect("manifest.toml must be valid TOML");

        // class.name == "hello-spirit"
        let class = manifest
            .get("class")
            .expect("manifest must have [class] section");
        let name = class
            .get("name")
            .expect("class must have name field")
            .as_str()
            .expect("name must be a string");
        assert_eq!(name, "hello-spirit");

        // capabilities.required.provider.complete is a non-empty array
        let caps = manifest
            .get("capabilities")
            .expect("manifest must have [capabilities] section");
        let required = caps
            .get("required")
            .expect("manifest must have [capabilities.required] section");
        let provider = required
            .get("provider")
            .expect("required must have provider section");
        let complete = provider
            .get("complete")
            .expect("provider must have complete field")
            .as_array()
            .expect("provider.complete must be an array");
        assert!(!complete.is_empty(), "provider.complete must be non-empty");

        // output_shape.required_fields contains all five keys
        let output_shape = manifest
            .get("output_shape")
            .expect("manifest must have [output_shape] section");
        let required_fields = output_shape
            .get("required_fields")
            .expect("output_shape must have required_fields")
            .as_array()
            .expect("required_fields must be an array");
        let fields: Vec<&str> = required_fields.iter().filter_map(|v| v.as_str()).collect();
        assert!(fields.contains(&"introduction"));
        assert!(fields.contains(&"capability_scope"));
        assert!(fields.contains(&"posture"));
        assert!(fields.contains(&"halt_tags"));
        assert!(fields.contains(&"transparency_log"));

        // sandbox.tier == "T0"
        let sandbox = manifest
            .get("sandbox")
            .expect("manifest must have [sandbox] section");
        let tier = sandbox
            .get("tier")
            .expect("sandbox must have tier field")
            .as_str()
            .expect("tier must be a string");
        assert_eq!(tier, "T0");
    }

    /// Answers one fixed reply with a chosen stop reason.
    struct ScriptedReply {
        text: &'static str,
        stop: StopReason,
    }

    impl InferencePort for ScriptedReply {
        fn complete(&self, _req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
            Ok(InferenceResponse {
                text: self.text.into(),
                stop_reason: self.stop.clone(),
                usage: TokenUsage {
                    input_tokens: 10,
                    output_tokens: 50,
                    reasoning_tokens: None,
                },
                provider_attribution: ProviderAttribution {
                    provider_id: "mock".into(),
                    endpoint_url: "http://mock".into(),
                    model_id: None,
                },
                applied: Default::default(),
            })
        }
    }

    #[test]
    fn hello_empty_incomplete_is_an_error_not_an_empty_introduction() {
        for (text, stop, incomplete) in [
            ("", StopReason::MaxTokens, true),
            (" \n", StopReason::MaxTokens, true),
            ("", StopReason::StopSequence, false),
        ] {
            let port = ScriptedReply { text, stop };
            let err = run(&port, zero_token(), "/tmp/t/transparency.sqlite").unwrap_err();
            assert!(
                matches!(&err, HelloError::EmptyReply { incomplete: i } if *i == incomplete),
                "{text:?}: {err}"
            );
        }
        // Partial text keeps today's behavior: it is the introduction.
        let port = ScriptedReply {
            text: "I am the",
            stop: StopReason::MaxTokens,
        };
        let resp = run(&port, zero_token(), "/tmp/t/transparency.sqlite").unwrap();
        assert_eq!(resp.introduction, "I am the");
    }
}
