use serde_json::json;
use std::collections::BTreeMap;
use xtask::vendor_capture::{safe_request_id, scrub, Capture, Leg, SCHEMA_VERSION};

fn sample() -> Capture {
    Capture {
        schema_version: SCHEMA_VERSION,
        classification: "candidate".into(),
        scenario: "tool continuation".into(),
        recorder: "operator".into(),
        tool_version: "1".into(),
        legs: (0..2)
            .map(|sequence| Leg {
                sequence,
                vendor: "openai".into(),
                endpoint: "https://api.example.test/v1".into(),
                requested_model: "model".into(),
                echoed_model: "unavailable".into(),
                api_version: "unavailable".into(),
                request_timestamp: "2026-12-19T00:00:00Z".into(),
                response_timestamp: "2026-12-19T00:00:01Z".into(),
                status: 200,
                response_headers: BTreeMap::new(),
                request_id: "unavailable".into(),
                request: json!({"input": "hello"}),
                response: json!({"result": "ok"}),
                reserved_usd_nanos: 1,
                usage: json!({}),
                digest: String::new(),
            })
            .collect(),
    }
}

#[test]
fn secret_and_identifiers_do_not_survive_scrubbing() {
    let key = "example-private-value";
    let mut input = json!({"authorization": key, "account_id":"customer-123", "nested": [{"text": format!("https://example.test/?key={key}&account=customer-123 sk-abcdefghijklmnop"), format!("key-{key}"): "value"}]});
    assert!(scrub(&mut input, key).unwrap());
    let output = input.to_string();
    for secret in [key, "customer-123", "sk-abcdefghijklmnop"] {
        assert!(
            !output.contains(secret),
            "private material survived scrubbing"
        );
    }
    assert_eq!(
        safe_request_id(Some("customer-123"), key, &["customer-123"]),
        "redacted"
    );
    assert_eq!(safe_request_id(None, key, &[]), "unavailable");
}

#[test]
fn anchored_chain_rejects_tampering_and_reordering() {
    let mut capture = sample();
    let anchor = capture.seal().unwrap();
    assert_eq!(capture.verify(&anchor).unwrap(), "unreviewed");
    for leg_index in 0..2 {
        for field in 0..12 {
            let mut changed = capture.clone();
            let leg = &mut changed.legs[leg_index];
            match field {
                0 => leg.vendor = "kimi".into(),
                1 => leg.endpoint = "https://different.example".into(),
                2 => leg.requested_model = "other".into(),
                3 => leg.echoed_model = "other".into(),
                4 => leg.api_version = "other".into(),
                5 => leg.request_timestamp = "2026-12-18T00:00:00Z".into(),
                6 => leg.response_timestamp = "2026-12-20T00:00:00Z".into(),
                7 => leg.request_id = "req-other".into(),
                8 => leg.request = json!({"input":"tampered"}),
                9 => leg.response = json!({"result":"tampered"}),
                10 => leg.digest = "0".repeat(64),
                11 => leg.sequence += 1,
                _ => unreachable!(),
            }
            assert!(
                changed.verify(&anchor).is_err(),
                "field {field} on leg {leg_index}"
            );
        }
    }
    let mut changed = capture.clone();
    changed.legs[0].response = json!({"result":"tampered"});
    changed.seal().unwrap();
    assert!(changed.verify(&anchor).is_err());
    changed = capture.clone();
    changed.legs.swap(0, 1);
    assert!(changed.verify(&anchor).is_err());
    changed = capture.clone();
    changed.legs.pop();
    assert!(changed.verify(&anchor).is_err());
    changed = capture.clone();
    changed.tool_version = "other".into();
    assert!(changed.verify(&anchor).is_err());
    changed = capture.clone();
    changed.classification = "synthetic".into();
    assert_eq!(changed.verify(&anchor).unwrap(), "synthetic");
    assert!(capture.verify(&"0".repeat(64)).is_err());
}
