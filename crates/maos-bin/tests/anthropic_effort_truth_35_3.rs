#![forbid(unsafe_code)]
//! A recording made through the real Anthropic driver keeps the truth about an
//! effort level: no level is recorded as applied, the degradation is recorded,
//! and the recording replays only for the request that made it. The recording
//! wrapper refuses before its transport what the driver would refuse.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use maos_bin::cassette_replay::{CassetteRecordProvider, CassetteRecorder, CassetteReplayProvider};
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{
    Applied, Degradation, Effort, InferenceOptions, InferenceRequest, ReasoningIntent,
    ThinkingApplied, Unsatisfiable,
};
use maos_domain::ports::io_subsystem::IoError;
use maos_domain::ports::IoSubsystemPort;
use maos_providers::{AnthropicProvider, Provider, ProviderError};

const LEVELS: [Effort; 6] = [
    Effort::Minimal,
    Effort::Low,
    Effort::Medium,
    Effort::High,
    Effort::XHigh,
    Effort::Max,
];

/// Counts POSTs and answers each with a reply naming the requested model.
struct Wire {
    posts: AtomicUsize,
    bodies: Mutex<Vec<serde_json::Value>>,
    reply: Vec<u8>,
}

impl Wire {
    fn answering(model: &str) -> Arc<Self> {
        let reply = serde_json::json!({
            "model": model,
            "content": [{ "type": "text", "text": "ok" }],
            "stop_reason": "end_turn",
            "usage": { "input_tokens": 3, "output_tokens": 2 }
        });
        Arc::new(Self {
            posts: AtomicUsize::new(0),
            bodies: Mutex::default(),
            reply: serde_json::to_vec(&reply).unwrap(),
        })
    }

    fn posts(&self) -> usize {
        self.posts.load(Ordering::SeqCst)
    }
}

impl IoSubsystemPort for Wire {
    fn http_get(&self, _url: &str) -> Result<Vec<u8>, IoError> {
        unimplemented!()
    }

    fn http_post(
        &self,
        _url: &str,
        body: &[u8],
        _headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, IoError> {
        self.posts.fetch_add(1, Ordering::SeqCst);
        self.bodies
            .lock()
            .unwrap()
            .push(serde_json::from_slice(body).unwrap());
        Ok(self.reply.clone())
    }
}

fn request(
    model: &str,
    effort: Effort,
    if_unsatisfiable: Unsatisfiable,
) -> (
    InferenceRequest,
    Arc<OnceLock<maos_domain::ports::inference::ModelObservation>>,
) {
    let slot = Arc::new(OnceLock::new());
    let req = InferenceRequest::new(
        9,
        CapabilityToken::new(TokenId::ZERO, 9, 0, [0; 64]),
        "Answer with one word.".into(),
        InferenceOptions {
            max_tokens: 64,
            temperature: None,
            model_id: Some(model.into()),
        },
        None,
        vec![],
    )
    .with_reasoning(ReasoningIntent {
        effort: Some(effort),
        if_unsatisfiable,
    })
    .with_model_observation(Arc::clone(&slot));
    (req, slot)
}

fn recorder_over(
    wire: &Arc<Wire>,
    model: &str,
    path: &std::path::Path,
) -> (CassetteRecordProvider, Arc<CassetteRecorder>) {
    let driver = AnthropicProvider::with_api_key(
        maos_domain::outbound::fixture::policed(Arc::clone(wire) as Arc<dyn IoSubsystemPort>),
        "https://api.anthropic.com".into(),
        model.into(),
        "fake-key".into(),
    )
    .unwrap();
    let recorder = Arc::new(CassetteRecorder::new(
        path.to_owned(),
        "spirit".into(),
        "session".into(),
    ));
    (
        CassetteRecordProvider::new(Arc::new(driver), Arc::clone(&recorder)),
        recorder,
    )
}

/// What each pin records for a requested level: its thinking state and degradations.
const PINS: [(&str, ThinkingApplied, &[Degradation]); 3] = [
    (
        "claude-haiku-4-5",
        ThinkingApplied::Off,
        &[
            Degradation::ThinkingOnUnavailable,
            Degradation::EffortNotCarried,
        ],
    ),
    (
        "claude-sonnet-5-5",
        ThinkingApplied::On,
        &[Degradation::EffortNotCarried],
    ),
    (
        "claude-opus-5-5",
        ThinkingApplied::On,
        &[Degradation::EffortNotCarried],
    ),
];

#[test]
fn anthropic_effort_truth_a_recording_keeps_no_level_and_replays_only_its_request() {
    let dir = tempfile::tempdir().unwrap();
    for (model, thinking, degradations) in PINS {
        for level in LEVELS {
            let case = format!("{model} {level:?}");
            let path = dir.path().join(format!("{model}-{}.json", level.as_str()));
            let wire = Wire::answering(model);
            let (record, recorder) = recorder_over(&wire, model, &path);
            let (req, slot) = request(model, level, Unsatisfiable::DegradeAndRecord);
            record.check_intent(&req).expect(&case);
            record.complete(&req).expect(&case);
            assert_eq!(wire.posts(), 1, "{case}");
            // Nothing but the model, the cap and the prompt reaches the wire: no level, no switch.
            assert_eq!(
                wire.bodies.lock().unwrap()[0],
                serde_json::json!({
                    "model": model,
                    "max_tokens": 64,
                    "messages": [{ "role": "user", "content": "Answer with one word." }]
                }),
                "{case}"
            );
            let observed = slot.get().expect("the driver published").applied.clone();
            let Applied::Recorded(applied) = &observed else {
                panic!("{case}: {observed:?}");
            };
            assert_eq!(applied.effort, None, "{case}: a level was claimed");
            assert_eq!(applied.thinking, thinking, "{case}");
            assert_eq!(applied.degradations, degradations, "{case}");
            recorder.flush().unwrap();

            // The reopened recording says the same, and serves only the request that made it.
            let replay = CassetteReplayProvider::from_file(&path, true).unwrap();
            let recorded = replay.recorded_applied().expect("a recorded plan");
            assert_eq!(recorded, vec![observed.clone()], "{case}");
            for other in LEVELS.into_iter().filter(|other| *other != level) {
                let (drifted, _) = request(model, other, Unsatisfiable::DegradeAndRecord);
                let Err(ProviderError::Serde(message)) = replay.complete(&drifted) else {
                    panic!("{case} -> {other:?}: a different level must not replay");
                };
                assert!(message.contains("plan drift"), "{case}: {message}");
            }
            let (same, _) = request(model, level, Unsatisfiable::DegradeAndRecord);
            assert_eq!(replay.complete(&same).expect(&case).text, "ok", "{case}");
            assert_eq!(wire.posts(), 1, "{case}: replay never reaches a transport");
        }
    }
}

#[test]
fn anthropic_effort_truth_a_recording_refuses_what_the_driver_refuses_before_its_transport() {
    let dir = tempfile::tempdir().unwrap();
    for (model, _, degradations) in PINS {
        for level in LEVELS {
            let case = format!("{model} {level:?}");
            let wire = Wire::answering(model);
            let (record, recorder) = recorder_over(&wire, model, &dir.path().join("refused.json"));
            let (req, slot) = request(model, level, Unsatisfiable::Refuse);
            let wanted = format!(
                "reasoning intent unsatisfiable: {}",
                degradations[0].as_str()
            );
            for result in [record.check_intent(&req), record.complete(&req).map(drop)] {
                match result {
                    Err(ProviderError::Serde(message)) => assert_eq!(message, wanted, "{case}"),
                    other => panic!("{case}: expected the driver's refusal, got {other:?}"),
                }
            }
            assert_eq!(wire.posts(), 0, "{case}: transport reached");
            assert!(slot.get().is_none(), "{case}");
            assert!(recorder.flush().is_err(), "{case}: nothing was recorded");
        }
    }
}
