//! System-prompt refusal through the real budget guard and ledger, with no network.

use super::*;
use maos_domain::ports::continuation::{
    AuthenticatedScope, ContinuationOutcome, ContinuationRefusal, ContinuationRequest,
    OwnerAuthority, ToolDefinition,
};

#[test]
fn system_prompt_evidence_refusal_precedes_reservation() {
    let policy = json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 1, "max_outstanding": 1,
        "max_attempt_micro_usd": 50_000,
        "prices": [{"provider":"local","model":"gpt-6-sol","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 100_000}],
    })
    .to_string();
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(b"not json".to_vec()),
    });
    let transport = Arc::clone(&wire);
    let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, move |_| {
        Arc::new(
            maos_providers::OpenAiProvider::with_api_key(
                maos_domain::outbound::fixture::policed(transport),
                "https://api.openai.com".into(),
                "gpt-6-sol".into(),
                "credential-sentinel".into(),
            )
            .unwrap(),
        )
    });
    h.ctl.tick().unwrap();
    let owner = OwnerAuthority::new(|_| {
        Some(AuthenticatedScope {
            principal: "alice".into(),
            task: "task-1".into(),
        })
    })
    .owner_of(&h.token);
    let ctx = ContinuationRequest::first_turn(
        owner,
        Some("SYSTEM-GUARDED-SENTINEL".into()),
        vec![ToolDefinition {
            name: "calendar".into(),
            description: "read calendar".into(),
            input_schema: json!({"type": "object"}),
        }],
    );
    let req = InferenceRequest::new(
        h.pid,
        h.token.clone(),
        "hello".into(),
        InferenceOptions {
            max_tokens: 64,
            ..Default::default()
        },
        Some("local".into()),
        vec![],
    )
    .with_continuation(ctx);
    let saved = req.clone();
    let error = h.port.complete(req).expect_err("prompt must be refused");
    let text = format!("{error:?}");
    assert!(
        text.contains("continuation evidence is insufficient"),
        "{text}"
    );
    assert!(!text.contains("SYSTEM-GUARDED-SENTINEL"));
    assert!(matches!(
        saved.continuation().and_then(ContinuationRequest::outcome),
        Some(ContinuationOutcome::Refused(ContinuationRefusal::Malformed))
    ));
    assert_eq!(wire.posts.load(Ordering::SeqCst), 0);
    assert!(h.attempts().is_empty());
}
