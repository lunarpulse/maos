//! The request's plan as the journal and the journey cassette write it.
//!
//! One definition of the intent shape, the applied shape and the plan digest, so the
//! attribution frame and a recorded cassette entry cannot drift apart.

use maos_domain::ports::inference::{Applied, Determinism, InferenceRequest, ReasoningIntent};
use sha2::{Digest, Sha256};

/// The refusal for a request whose explicit temperature is NaN or infinite.
pub const NON_FINITE_TEMPERATURE: &str = "inference plan refused: temperature must be finite";

/// The request's reasoning intent and determinism as journaled.
pub fn intent_json((intent, determinism): (ReasoningIntent, Determinism)) -> serde_json::Value {
    let (kind, temperature) = match determinism {
        Determinism::ProviderDefault => ("provider_default", None),
        Determinism::PreferGreedy => ("prefer_greedy", Some(0.0)),
        // The shortest decimal of the `f32` the caller wrote, not its `f64` widening.
        Determinism::Explicit(t) => ("explicit", t.to_string().parse::<f64>().ok()),
    };
    serde_json::json!({
        "effort": intent.effort.map(|effort| effort.as_str()),
        "if_unsatisfiable": intent.if_unsatisfiable.as_str(),
        "determinism": { "kind": kind, "temperature": temperature },
    })
}

/// What the driver applied as journaled: the record, or `"unrecorded:<why>"`.
pub fn applied_json(applied: &Applied) -> serde_json::Value {
    match applied {
        Applied::Recorded(params) => serde_json::json!({
            "model": params.model,
            "effort": params.effort.map(|effort| effort.as_str()),
            "thinking": params.thinking.as_str(),
            "greedy_applied": params.greedy_applied,
            "wire_output_cap": params.wire_output_cap,
            "degradations": params.degradations.iter().map(|d| d.as_str()).collect::<Vec<_>>(),
            "profile_source": params.profile_source,
            "profile_verified": params.profile_verified,
        }),
        Applied::Unrecorded { why } => {
            serde_json::Value::String(format!("unrecorded:{}", why.as_str()))
        }
    }
}

/// The compact JSON a plan digest hashes: what the caller asked for, from the
/// request alone. The prompt, the provider choice and the observed outcome are
/// not part of it. The key order is written out so no map feature can reorder it.
fn plan_canonical_json(req: &InferenceRequest) -> Result<String, &'static str> {
    // JSON has no NaN or infinity: each would render as the same `null`, so two
    // different requests would share one plan.
    if matches!(req.determinism(), Determinism::Explicit(t) if !t.is_finite()) {
        return Err(NON_FINITE_TEMPERATURE);
    }
    let intent = intent_json((req.reasoning(), req.determinism()));
    let determinism = &intent["determinism"];
    let model = serde_json::Value::from(req.options.model_id.as_deref());
    Ok(format!(
        concat!(
            r#"{{"intent":{{"effort":{},"if_unsatisfiable":{},"#,
            r#""determinism":{{"kind":{},"temperature":{}}}}},"#,
            r#""model":{},"max_tokens":{}}}"#
        ),
        intent["effort"],
        intent["if_unsatisfiable"],
        determinism["kind"],
        determinism["temperature"],
        model,
        req.options.max_tokens,
    ))
}

/// The lowercase hex SHA-256 of the request's plan, or the fixed refusal for a
/// request whose plan cannot be written exactly.
pub fn plan_sha256(req: &InferenceRequest) -> Result<String, &'static str> {
    plan_canonical_json(req).map(|json| hex::encode(Sha256::digest(json.as_bytes())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::invariants::i1::{CapabilityToken, TokenId};
    use maos_domain::ports::inference::{Effort, InferenceOptions, Unsatisfiable};

    fn request(options: InferenceOptions, intent: ReasoningIntent) -> InferenceRequest {
        InferenceRequest::new(
            0,
            CapabilityToken::new(TokenId([0u8; 16]), 0, u64::MAX, [0u8; 64]),
            "prompt".into(),
            options,
            None,
            vec![],
        )
        .with_reasoning(intent)
    }

    fn low_greedy(max_tokens: u32) -> InferenceRequest {
        request(
            InferenceOptions {
                max_tokens,
                temperature: Some(0.0),
                model_id: Some("model-a".into()),
            },
            ReasoningIntent {
                effort: Some(Effort::Low),
                if_unsatisfiable: Unsatisfiable::Refuse,
            },
        )
    }

    #[test]
    fn cassette_v2_plan_digest_is_fixed() {
        let default = request(InferenceOptions::default(), ReasoningIntent::default());
        assert_eq!(
            plan_canonical_json(&default).unwrap(),
            r#"{"intent":{"effort":null,"if_unsatisfiable":"degrade_and_record","determinism":{"kind":"provider_default","temperature":null}},"model":null,"max_tokens":1024}"#
        );
        assert_eq!(
            plan_canonical_json(&low_greedy(512)).unwrap(),
            r#"{"intent":{"effort":"low","if_unsatisfiable":"refuse","determinism":{"kind":"prefer_greedy","temperature":0.0}},"model":"model-a","max_tokens":512}"#
        );
        let (a, b) = (
            plan_sha256(&default).unwrap(),
            plan_sha256(&low_greedy(512)).unwrap(),
        );
        assert_eq!(
            a,
            "99a3fdfd17841bec52ae2876669517f835ce4ecc7b89d9c9ba7aefc5ea747bb5"
        );
        assert_eq!(
            b,
            "45479bdd12681d3b3c52a2fe307b37c532d9dcb81441e94a4501406e9f699847"
        );
        assert_ne!(a, b);
        let mut capped = default.clone();
        capped.options.max_tokens = 2048;
        assert_ne!(plan_sha256(&capped).unwrap(), a);
        assert_ne!(plan_sha256(&low_greedy(513)).unwrap(), b);
    }

    #[test]
    fn cassette_v2_plan_json_agrees_with_the_journaled_intent() {
        let request = low_greedy(512);
        let canonical: serde_json::Value =
            serde_json::from_str(&plan_canonical_json(&request).unwrap()).unwrap();
        assert_eq!(
            canonical["intent"],
            intent_json((request.reasoning(), request.determinism()))
        );
    }

    #[test]
    fn cassette_v2_plan_ignores_what_is_not_asked() {
        let base = low_greedy(512);
        let mut other = base.clone();
        other.prompt = "a different prompt".into();
        other.provider_id = Some("other".into());
        other.fallback_provider_ids = vec!["third".into()];
        assert_eq!(plan_sha256(&base).unwrap(), plan_sha256(&other).unwrap());
        let mut warmer = base.clone();
        warmer.options.temperature = Some(0.7);
        let mut renamed = base.clone();
        renamed.options.model_id = Some("model-b".into());
        let effort = base.clone().with_reasoning(ReasoningIntent {
            effort: Some(Effort::High),
            if_unsatisfiable: Unsatisfiable::Refuse,
        });
        for changed in [warmer, renamed, effort] {
            assert_ne!(plan_sha256(&base).unwrap(), plan_sha256(&changed).unwrap());
        }
    }

    #[test]
    fn cassette_v2_plan_refuses_a_non_finite_temperature_and_keeps_zero_greedy() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut req = low_greedy(512);
            req.options.temperature = Some(bad);
            assert_eq!(plan_sha256(&req), Err(NON_FINITE_TEMPERATURE));
        }
        // Both zeros are greedy and share one plan.
        let mut negative = low_greedy(512);
        negative.options.temperature = Some(-0.0);
        assert_eq!(
            plan_sha256(&negative).unwrap(),
            plan_sha256(&low_greedy(512)).unwrap()
        );
    }
}
