//! Fixture-replay provider for multi-provider CI matrix testing.
//!
//! Implements `Provider` and serves `InferenceResponse` from a ring buffer
//! in declaration order. Used by the multi-provider CI matrix and smoke
//! arms so the matrix never depends on live API keys in CI.

#[cfg(any(test, feature = "fixture_replay"))]
use std::collections::VecDeque;

#[cfg(any(test, feature = "fixture_replay"))]
use crate::provider::{Provider, ProviderError};
#[cfg(any(test, feature = "fixture_replay"))]
use maos_domain::ports::inference::{InferenceRequest, InferenceResponse};

/// A `Provider` that replays canned responses from a ring buffer.
///
/// Records every request it receives for later inspection.
#[cfg(any(test, feature = "fixture_replay"))]
#[derive(Debug)]
pub struct FixtureReplayProvider {
    responses: std::sync::Mutex<VecDeque<Result<InferenceResponse, ProviderError>>>,
    calls: std::sync::Mutex<Vec<InferenceRequest>>,
    route: Option<String>,
}

#[cfg(any(test, feature = "fixture_replay"))]
impl FixtureReplayProvider {
    /// Create a new replay provider with the given response ring.
    pub fn new(responses: Vec<Result<InferenceResponse, ProviderError>>) -> Self {
        Self {
            responses: std::sync::Mutex::new(responses.into_iter().collect()),
            calls: std::sync::Mutex::new(Vec::new()),
            route: None,
        }
    }

    /// Name the provider route this replay stands in for, so a new request is
    /// judged against that route's output-cap range.
    #[must_use]
    pub fn for_provider(mut self, provider: &str) -> Self {
        self.route = Some(provider.to_owned());
        self
    }

    /// Return a snapshot of all recorded requests.
    pub fn recorded_calls(&self) -> Vec<InferenceRequest> {
        self.calls.lock().unwrap().clone()
    }
}

/// A newly submitted request for a model the OpenAI route sends through
/// Responses is refused when its output cap lies outside that route's range,
/// before anything is consumed or reserved. A replay that was not given the
/// route it stands in for judges nothing.
#[cfg(any(test, feature = "fixture_replay"))]
fn refuse_unservable_cap(route: Option<&str>, req: &InferenceRequest) -> Result<(), ProviderError> {
    match (route, req.options.model_id.as_deref()) {
        (Some(provider), Some(model))
            if !crate::request_plan::cap_served(provider, model, req.options.max_tokens) =>
        {
            Err(ProviderError::Serde(
                "request refused: the output cap is outside the range its route serves".into(),
            ))
        }
        _ => Ok(()),
    }
}

#[cfg(any(test, feature = "fixture_replay"))]
impl Provider for FixtureReplayProvider {
    fn complete(&self, req: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        crate::tool_turn::refuse_unsupported(req)?;
        refuse_unservable_cap(self.route.as_deref(), req)?;
        self.calls.lock().unwrap().push(req.clone());
        let mut responses = self.responses.lock().unwrap();
        responses.pop_front().unwrap_or_else(|| {
            panic!("FixtureReplayProvider: response ring empty — all canned responses consumed")
        })
    }

    fn check_intent(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        crate::tool_turn::refuse_unsupported(req)?;
        refuse_unservable_cap(self.route.as_deref(), req)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::ports::inference::{
        InferenceResponse, ProviderAttribution, StopReason, TokenUsage,
    };

    fn ok_response(text: &str) -> InferenceResponse {
        InferenceResponse {
            text: text.into(),
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "test".into(),
                endpoint_url: "http://test".into(),
                model_id: None,
            },
        }
    }

    fn sample_request() -> InferenceRequest {
        InferenceRequest::new(
            1,
            maos_domain::invariants::i1::CapabilityToken::new(
                maos_domain::invariants::i1::TokenId::ZERO,
                1,
                0,
                [0u8; 64],
            ),
            "test".into(),
            maos_domain::ports::inference::InferenceOptions::default(),
            None,
            vec![],
        )
    }

    #[test]
    fn a_request_carrying_a_continuation_is_refused_not_replayed_as_a_fresh_turn() {
        use maos_domain::ports::continuation::{ContinuationRefusal, ContinuationRequest};
        let provider = FixtureReplayProvider::new(vec![Ok(ok_response("r1"))]);
        let req = sample_request().with_continuation(ContinuationRequest::first_turn(
            None,
            None,
            Vec::new(),
        ));
        assert!(matches!(
            provider.complete(&req),
            Err(ProviderError::Serde(_))
        ));
        assert!(provider.recorded_calls().is_empty());
        assert!(matches!(
            req.continuation().and_then(ContinuationRequest::outcome),
            Some(
                maos_domain::ports::continuation::ContinuationOutcome::Refused(
                    ContinuationRefusal::ProviderUnsupported
                )
            )
        ));
        assert_eq!(provider.complete(&sample_request()).unwrap().text, "r1");
    }

    #[test]
    fn a_continuation_is_refused_at_preflight_so_a_guard_reserves_nothing() {
        use maos_domain::ports::continuation::{
            ContinuationOutcome, ContinuationRefusal, ContinuationRequest,
        };
        let provider = FixtureReplayProvider::new(vec![Ok(ok_response("r1"))]);
        let req = sample_request().with_continuation(ContinuationRequest::first_turn(
            None,
            None,
            Vec::new(),
        ));
        assert!(matches!(
            provider.check_intent(&req),
            Err(ProviderError::Serde(m)) if m == "request refused: continuation provider_unsupported"
        ));
        assert!(matches!(
            req.continuation().and_then(ContinuationRequest::outcome),
            Some(ContinuationOutcome::Refused(
                ContinuationRefusal::ProviderUnsupported
            ))
        ));
        // Nothing was consumed or recorded; an ordinary request passes the same check.
        assert!(provider.recorded_calls().is_empty());
        assert!(provider.check_intent(&sample_request()).is_ok());
        assert_eq!(provider.complete(&sample_request()).unwrap().text, "r1");
    }

    #[test]
    fn a_held_artifact_of_every_kind_is_dropped_not_replayed_as_a_fresh_turn() {
        use maos_domain::ports::continuation::{
            ContinuationEvidence, ContinuationKind, ContinuationOutcome, ContinuationRefusal,
            ContinuationRequest, HeldContinuation,
        };
        for kind in [
            ContinuationKind::AnthropicAssistantContent,
            ContinuationKind::OpenAiOutputItems,
            ContinuationKind::GeminiModelContent,
            ContinuationKind::KimiAssistantMessage,
        ] {
            let provider = FixtureReplayProvider::new(vec![Ok(ok_response("r1"))]);
            for entry in ["check_intent", "complete"] {
                let req = sample_request().with_continuation(ContinuationRequest::resumed(
                    None,
                    None,
                    Vec::new(),
                    HeldContinuation::replay_only(ContinuationEvidence::of(kind, b"x")),
                    Vec::new(),
                ));
                let result = if entry == "complete" {
                    provider.complete(&req).map(drop)
                } else {
                    provider.check_intent(&req)
                };
                assert!(
                    matches!(
                        result,
                        Err(ProviderError::Serde(m)) if m == "request refused: continuation provider_unsupported"
                    ),
                    "{kind:?} {entry}"
                );
                assert!(
                    matches!(
                        req.continuation().and_then(ContinuationRequest::outcome),
                        Some(ContinuationOutcome::Dropped(
                            ContinuationRefusal::ProviderUnsupported
                        ))
                    ),
                    "{kind:?} {entry}"
                );
            }
            assert!(provider.recorded_calls().is_empty(), "{kind:?}");
            assert_eq!(provider.complete(&sample_request()).unwrap().text, "r1");
        }
    }

    #[test]
    fn round_trip_records_request() {
        let provider = FixtureReplayProvider::new(vec![Ok(ok_response("r1"))]);
        let req = sample_request();
        let resp = provider.complete(&req).unwrap();
        assert_eq!(resp.text, "r1");
        let calls = provider.recorded_calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].prompt, "test");
    }

    #[test]
    #[should_panic(expected = "response ring empty")]
    fn empty_ring_panics() {
        let provider = FixtureReplayProvider::new(vec![]);
        let req = sample_request();
        let _ = provider.complete(&req);
    }

    #[test]
    fn ring_replays_in_order() {
        let provider =
            FixtureReplayProvider::new(vec![Ok(ok_response("first")), Ok(ok_response("second"))]);
        let req = sample_request();
        let r1 = provider.complete(&req).unwrap();
        let r2 = provider.complete(&req).unwrap();
        assert_eq!(r1.text, "first");
        assert_eq!(r2.text, "second");
    }

    #[test]
    fn error_response_propagated() {
        let provider = FixtureReplayProvider::new(vec![Err(ProviderError::Unconfigured)]);
        let req = sample_request();
        let err = provider.complete(&req).unwrap_err();
        assert!(matches!(err, ProviderError::Unconfigured));
    }

    #[test]
    fn a_cap_outside_the_responses_range_is_refused_at_preflight_and_consumes_no_entry() {
        let provider =
            FixtureReplayProvider::new(vec![Ok(ok_response("r1"))]).for_provider("openai");
        let asking = |model: &str, cap: u32| {
            let mut req = sample_request();
            req.options.model_id = Some(model.into());
            req.options.max_tokens = cap;
            req
        };
        for cap in [1, 8, 15, 128_001] {
            let refused = provider.check_intent(&asking("gpt-6-luna", cap));
            assert!(matches!(refused, Err(ProviderError::Serde(_))), "{cap}");
        }
        // Dispatch refuses the same new request without consuming the entry.
        for cap in [1, 8, 15, 128_001] {
            let refused = provider.complete(&asking("gpt-6-luna", cap));
            assert!(matches!(refused, Err(ProviderError::Serde(_))), "{cap}");
        }
        assert!(provider.recorded_calls().is_empty());
        // The same spelling under another route is not judged by the minimum.
        let other = FixtureReplayProvider::new(vec![Ok(ok_response("o1"))]).for_provider("ollama");
        other
            .check_intent(&asking("gpt-6-luna", 8))
            .expect("not the OpenAI route");
        assert_eq!(other.complete(&asking("gpt-6-luna", 8)).unwrap().text, "o1");
        // A model not sent through Responses is not judged against that range.
        provider
            .check_intent(&asking("gpt-4o-mini", 8))
            .expect("not a Responses id");
        // The valid control is served from the entry nothing consumed.
        let control = asking("gpt-6-luna", 16);
        provider.check_intent(&control).expect("the minimum");
        assert_eq!(provider.complete(&control).unwrap().text, "r1");
    }
}
