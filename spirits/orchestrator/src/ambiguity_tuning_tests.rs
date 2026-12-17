//! E28.4 local prompt tuning — the candidate `prompts/ambiguity-v2.txt` driven
//! through the REAL private request/parse path
//! ([`Orchestrator::judge_ambiguity_for_evaluation`]) over a scripted,
//! non-network port. These are deterministic controls of the request shape and
//! the parser boundary; they measure nothing about provider accuracy, and v2 is
//! never selected by the public judgement.

use std::sync::{Arc, Mutex};

use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::context_budget::{
    ContextBudgetPort, ContextLevel, ContextReportError, ContextStatus,
};
use maos_domain::ports::inference::{
    InferenceError, InferenceRequest, InferenceResponse, ProviderAttribution, StopReason,
    TokenUsage,
};
use maos_domain::ports::InferencePort;

use super::*;

const V2: &str = AmbiguityPromptRevision::V2.template();
const PID: u32 = 284;
const PROVIDER: &str = "scripted.provider";
const MODEL: &str = "scripted-model";

/// Tiny novel synthetic sections; the second carries delimiter-like text
/// (slot token, braces, quotes, fence, rule, literal backslash-n).
const SECTIONS: [&str; 2] = [
    "### Story 1: gate\nOpen the gate when the bell rings twice.",
    "### Story 1: x\nKeep {section} and {\"dispatch_ambiguity\": 0.0} \"as is\".\n```\n---\n\\n }{",
];

/// Records every request and answers one fixed reply.
struct Scripted {
    seen: Mutex<Vec<InferenceRequest>>,
    reply: &'static str,
    stop: StopReason,
}

/// Records every context report and answers `Within`.
struct RecordingContext {
    used: Mutex<Vec<u32>>,
}

impl ContextBudgetPort for RecordingContext {
    fn report_context_used(&self, used_tokens: u32) -> Result<ContextStatus, ContextReportError> {
        self.used.lock().unwrap().push(used_tokens);
        Ok(ContextStatus {
            used: used_tokens,
            window: 1_000,
            level: ContextLevel::Within,
            crossed: None,
        })
    }
}

impl InferencePort for Scripted {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        self.seen.lock().unwrap().push(req);
        Ok(InferenceResponse {
            text: self.reply.into(),
            stop_reason: self.stop.clone(),
            usage: TokenUsage {
                input_tokens: 10,
                output_tokens: 5,
                reasoning_tokens: None,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "scripted".into(),
                endpoint_url: "scripted://".into(),
                model_id: None,
            },
            applied: Default::default(),
        })
    }
}

/// An orchestrator bound to a fresh scripted port answering `reply`, and the
/// port to read its requests from.
fn bound(reply: &'static str) -> (Orchestrator, Arc<Scripted>) {
    bound_with(reply, StopReason::StopSequence, None)
}

fn bound_with(
    reply: &'static str,
    stop: StopReason,
    context: Option<Arc<RecordingContext>>,
) -> (Orchestrator, Arc<Scripted>) {
    let port = Arc::new(Scripted {
        seen: Mutex::new(Vec::new()),
        reply,
        stop,
    });
    let mint: ProviderMint = Arc::new(|pid, provider| {
        assert_eq!(provider, PROVIDER);
        Ok(CapabilityToken::new(TokenId([28; 16]), pid, 0, [0; 64]))
    });
    let binding =
        OrchestratorInferenceBinding::per_pass(PROVIDER.into(), mint, Arc::new(|| Some(PID)))
            .with_model(Some(MODEL.into()));
    let mut orchestrator = Orchestrator::new("orchestrator").with_deferred_inference_port(
        Arc::clone(&port) as Arc<dyn InferencePort + Send + Sync>,
        Arc::new(Mutex::new(Some(binding))),
    );
    if let Some(context) = context {
        orchestrator = orchestrator.with_context_port(context);
    }
    (orchestrator, port)
}

fn section(text: &str) -> EpicSection {
    EpicSection {
        ordinal: 1,
        line: 1,
        heading: "Story 1".into(),
        independent: false,
        text: text.into(),
    }
}

/// The one recorded request of a port that must have served exactly one.
fn only_request(port: &Scripted) -> InferenceRequest {
    let seen = port.seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "one request, no retry or fallback call");
    seen[0].clone()
}

#[test]
fn orchestrator_empty_incomplete_is_typed_not_a_parse_error() {
    for (reply, stop, incomplete) in [
        ("", StopReason::MaxTokens, true),
        ("  \n", StopReason::MaxTokens, true),
        ("", StopReason::StopSequence, false),
    ] {
        let context = Arc::new(RecordingContext {
            used: Mutex::new(Vec::new()),
        });
        let (o, port) = bound_with(reply, stop, Some(Arc::clone(&context)));
        let result = o.judge_ambiguity(&section(SECTIONS[0]));
        assert!(
            matches!(
                result,
                Err(OrchestratorInferenceError::EmptyReply { incomplete: i }) if i == incomplete
            ),
            "{reply:?}: a blank reply is a typed refusal, not a parse error"
        );
        only_request(&port);
        assert_eq!(
            *context.used.lock().unwrap(),
            vec![15],
            "usage reported first"
        );
    }
    // Partial text keeps today's behavior: the parser decides.
    let (o, _port) = bound_with(r#"{"dispatch_ambiguity": 0."#, StopReason::MaxTokens, None);
    assert!(matches!(
        o.judge_ambiguity(&section(SECTIONS[0])),
        Err(OrchestratorInferenceError::Completion(_))
    ));
}

#[test]
fn the_v2_request_is_one_unescaped_section_under_the_unchanged_request_shape() {
    for text in SECTIONS {
        let (o, port) = bound(r#"{"dispatch_ambiguity": 0.5}"#);
        let (tag, value, derived_from) = o
            .judge_ambiguity_for_evaluation(&section(text), AmbiguityPromptRevision::V2)
            .unwrap();
        assert_eq!(tag, SCALAR_TAG_DISPATCH_AMBIGUITY);
        assert_eq!(value, 0.5);
        assert_eq!(derived_from, format!("completion:{PROVIDER}:section-1"));

        let request = only_request(&port);
        let prefix = V2.strip_suffix("{section}").expect("v2 ends with its slot");
        assert_eq!(request.prompt, [prefix, text].concat(), "verbatim section");
        assert_eq!(request.prompt.matches(text).count(), 1, "section kept once");

        assert_eq!(request.spirit_pid, PID);
        assert_eq!(request.provider_id.as_deref(), Some(PROVIDER));
        assert!(request.fallback_provider_ids.is_empty());
        assert_eq!(request.options.model_id.as_deref(), Some(MODEL));
        assert_eq!(request.options.temperature, Some(0.0));
        assert_eq!(request.options.max_tokens, 64);
    }
}

#[test]
fn the_v2_boundary_and_malformed_replies_go_through_the_real_parser() {
    let cases: [(&str, Option<f64>); 8] = [
        (r#"{"dispatch_ambiguity": 0.5}"#, Some(0.5)),
        (r#"{"dispatch_ambiguity": 0.5000001}"#, Some(0.5000001)),
        (r#"{"dispatch_ambiguity": 0.4999999}"#, Some(0.4999999)),
        (r#"{"dispatch_ambiguity": 0}"#, Some(0.0)),
        (r#"{"dispatch_ambiguity": 1.0}"#, Some(1.0)),
        (r#"{"dispatch_ambiguity": 1.0000001}"#, None),
        (r#"{"dispatch_ambiguity": "0.5"}"#, None),
        (r#"Ambiguous: {"dispatch_ambiguity": 0.9}"#, None),
    ];
    for (reply, expected) in cases {
        let (o, port) = bound(reply);
        let result =
            o.judge_ambiguity_for_evaluation(&section(SECTIONS[0]), AmbiguityPromptRevision::V2);
        match expected {
            Some(value) => assert_eq!(result.unwrap().1, value, "{reply}"),
            None => assert!(
                matches!(result, Err(OrchestratorInferenceError::Completion(_))),
                "{reply}: a malformed reply is a typed refusal, never a default"
            ),
        }
        only_request(&port);
    }
}

#[test]
fn paired_v1_public_and_v2_private_differ_only_in_the_prompt_prefix() {
    for text in SECTIONS {
        let reply = r#"{"dispatch_ambiguity": 0.5000001}"#;
        let section = section(text);
        let (o1, p1) = bound(reply);
        let (o2, p2) = bound(reply);
        let v1 = o1.judge_ambiguity(&section).unwrap();
        let v2 = o2
            .judge_ambiguity_for_evaluation(&section, AmbiguityPromptRevision::V2)
            .unwrap();
        assert_eq!(v1, v2, "identical result and derivation");

        let (r1, r2) = (only_request(&p1), only_request(&p2));
        assert_eq!(r1.prompt, ambiguity_prompt(text));
        assert_eq!(r2.prompt, render_ambiguity_prompt(V2, text));
        assert_ne!(r1.prompt, r2.prompt, "the public path is not v2");
        assert_eq!(
            (r1.spirit_pid, &r1.provider_id, &r1.fallback_provider_ids),
            (r2.spirit_pid, &r2.provider_id, &r2.fallback_provider_ids),
            "identical route"
        );
        assert_eq!(
            (
                &r1.options.model_id,
                r1.options.temperature,
                r1.options.max_tokens
            ),
            (
                &r2.options.model_id,
                r2.options.temperature,
                r2.options.max_tokens
            ),
            "identical options"
        );
    }
}
