use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use xtask::vendor_capture::{
    safe_request_id, scrub, Approval, Capture, Golden, Leg, SCHEMA_VERSION,
};
use xtask::vendor_capture_cli::{
    capture_with, capture_with_sink, check, check_with_store, parse_cap, plan_digest, promote,
    promote_with_store, ApprovalEvidence, ApprovalStore, CaptureOptions, CapturePlan,
};
use xtask::vendor_capture_price::{Attempt, Budget, ModelPrice, Profile};
use xtask::vendor_capture_record::{execute, record, Reply, Request, Run, Transport};
use xtask::vendor_capture_wire::{raw_pointer, render};

const SIGNED_RAW: &str = r#"{ "z" : 18446744073709551617, "esc" : "\u0063", "a": 3 }"#;
const RESPONSE_RAW: &str =
    r#"{ "result":"ok", "signed": { "z" : 18446744073709551617, "esc" : "\u0063", "a": 3 } }"#;
const VALID_RESPONSE_RAW: &str =
    r#"{"id":"resp-1","output":[{"type":"reasoning","encrypted_content":"artifact\u0063"}]}"#;
const VALID_ARTIFACT_RAW: &str = r#"{"type":"reasoning","encrypted_content":"artifact\u0063"}"#;

struct FakeApprovalStore {
    path: String,
    commit: String,
    bytes: Vec<u8>,
}
impl ApprovalStore for FakeApprovalStore {
    fn load(&self, path: &std::path::Path, commit: &str) -> Result<ApprovalEvidence, &'static str> {
        if path != std::path::Path::new(&self.path) || commit != self.commit {
            return Err("untrusted approval");
        }
        Ok(ApprovalEvidence {
            relative_path: self.path.clone(),
            bytes: self.bytes.clone(),
        })
    }
}

struct HeaderLeakTransport {
    body: &'static [u8],
    status: u16,
}
impl Transport for HeaderLeakTransport {
    fn today(&self) -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()
    }
    fn permits_test_prices(&self) -> bool {
        true
    }
    fn send(&mut self, _: &Request, _: &[u8], _: &str) -> Result<Reply, ()> {
        Ok(Reply {
            status: self.status,
            headers: BTreeMap::from([
                ("x-account-id".into(), "unclassified42".into()),
                ("set-cookie".into(), "session=cookieValue42".into()),
            ]),
            body: self.body.to_vec(),
            timestamp: chrono::Utc::now(),
        })
    }
}

struct MetadataLeakTransport;
impl Transport for MetadataLeakTransport {
    fn today(&self) -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()
    }
    fn send(&mut self, _: &Request, _: &[u8], _: &str) -> Result<Reply, ()> {
        Ok(Reply {
            status: 200,
            headers: BTreeMap::from([
                ("x-account-id".into(), "unclassified42".into()),
                ("x-request-id".into(), "req_unclassified42".into()),
            ]),
            body: VALID_RESPONSE_RAW.as_bytes().to_vec(),
            timestamp: chrono::Utc::now(),
        })
    }
}

struct LeakTransport(&'static [u8]);
impl Transport for LeakTransport {
    fn today(&self) -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()
    }
    fn send(&mut self, _: &Request, _: &[u8], _: &str) -> Result<Reply, ()> {
        Ok(Reply {
            status: 200,
            headers: BTreeMap::new(),
            body: self.0.to_vec(),
            timestamp: chrono::Utc::now(),
        })
    }
}

#[test]
fn private_response_material_never_becomes_a_candidate() {
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
    let profile = Profile {
        currency: "USD".into(),
        effective: "2026-01-01".into(),
        expires: "2026-12-31".into(),
        source: "reviewed".into(),
        test_only: false,
        models: vec![ModelPrice {
            vendor: "openai".into(),
            model: "model".into(),
            input_nanos_per_million: 1,
            output_nanos_per_million: 1,
            max_input_tokens: 1000,
            charges_nanos: BTreeMap::new(),
        }],
    };
    let requests = [Request {
        vendor: "openai".into(),
        endpoint: "https://api.openai.com/v1/responses".into(),
        model: "model".into(),
        api_version: None,
        input_tokens_bound: 1000,
        output_tokens_bound: 10,
        charges: vec![],
        approved_tool_arguments: vec![json!({})],
        body: json!({"model":"model","max_output_tokens":10,"store":false}),
    }];
    let run = Run {
        scenario: "test",
        recorder: "operator",
        tool_version: "1",
        credential: "private-test-value",
        profile: &profile,
        confirmed: true,
        today,
        cap_nanos: 5,
    };
    for private in [
        json!({"account_id":"private-account"}),
        json!({"cookie":"session=private"}),
        json!({"text":"Bearer abcDEF1234567890"}),
    ] {
        let mut bad_requests = requests.clone();
        bad_requests[0].approved_tool_arguments = vec![private];
        assert!(execute(
            &run,
            &bad_requests,
            &mut LeakTransport(VALID_RESPONSE_RAW.as_bytes()),
            true
        )
        .is_err());
    }
    let leaks: &[&[u8]] = &[
        br#"{"id":"private-test-value"}"#,
        br#"{"id":"private-"}"#,
        br#"{"id":"%70%72%69%76%61%74%65%2d"}"#,
        br#"{"output":[{"type":"message","content":[{"type":"output_text","text":"priv"},{"type":"output_text","text":"ate-"}]}]}"#,
        br#"{"id":"\\u0070\\u0072\\u0069\\u0076\\u0061\\u0074\\u0065\\u002d"}"#,
        br#"{"id":"Bearer abcDEF1234567890"}"#,
        br#"{"id":"sk-abcdefghijklmnop"}"#,
        br#"{"account_id":"acct-local-secret","text":"hello"}"#,
        br#"{"organizationId":"private-org","text":"hello"}"#,
        br#"{"metadata":{"signature":"not-an-artifact"}}"#,
        br#"{"metadata":{"signature":{"value":"not-an-artifact"}}}"#,
        br#"{"metadata":{"thoughtSignature":"not-an-artifact"}}"#,
        br#"{"metadata":{"encrypted_content":"not-an-artifact"}}"#,
        br#"{"metadata":{"reasoning_content":"not-an-artifact"}}"#,
        br#"{"projectId":"private-project","text":"hello"}"#,
        br#"{"output":[{"type":"message","unclassified":"value"}]}"#,
        br#"{"output":[{"type":"message","arguments":"{}"}]}"#,
        br#"{"id":"https://vendor.test/path?token=hidden-value"}"#,
        br#"{"id":"secret-value","id":"safe"}"#,
        br#"{"output":[{"type":"reasoning","encrypted_content":"cHJpdmF0ZS10ZXN0LXZhbHVl/w=="}]}"#,
        br#"{"output":[{"type":"reasoning","encrypted_content":"/3ByaXZhdGUtdGVzdC12YWx1Zf8="}]}"#,
        br#"{"output":[{"type":"reasoning","encrypted_content":"//9wcml2YXRlLXRlc3QtdmFsdWX/"}]}"#,
        br#"{"output":[{"type":"reasoning","encrypted_content":"707269766174652d746573742d76616c7565ff"}]}"#,
        br#"{"output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"c2stYWJjZGVmZ2hpamtsbW5vcA=="}]}]}"#,
        br#"{"output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"736b2d6162636465666768696a6b6c6d6e6f70"}]}]}"#,
        br#"{"output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"%73%6b%2d%61%62%63%64%65%66%67%68%69%6a%6b%6c%6d%6e%6f%70"}]}]}"#,
        br#"{"output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"QmVhcmVyIGFiY0RFRjEyMzQ1Njc4OTA="}]}]}"#,
        br#"{"id":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}"#,
    ];
    let mut accepted = Vec::new();
    for (index, leaked) in leaks.iter().enumerate() {
        let result = record(&run, &requests, &mut LeakTransport(leaked));
        match result {
            Ok(_) => accepted.push(index),
            Err(error) => {
                for value in [
                    "private-test-value",
                    "abcDEF1234567890",
                    "hidden-value",
                    "secret-value",
                    "acct-local-secret",
                    "private-org",
                    "private-project",
                ] {
                    assert!(!error.contains(value));
                }
            }
        }
    }
    for (index, body) in [
        br#"{"id":"unclassified42"}"#.as_slice(),
        br#"{"id":"cookieValue42"}"#.as_slice(),
    ]
    .iter()
    .enumerate()
    {
        let result = record(
            &run,
            &requests,
            &mut HeaderLeakTransport { body, status: 200 },
        );
        match result {
            Ok(_) => accepted.push(100 + index),
            Err(error) => assert!(!error.contains("unclassified42")),
        }
    }
    assert!(accepted.is_empty(), "private cases accepted: {accepted:?}");
    assert!(record(&run, &requests, &mut MetadataLeakTransport).is_err());
    let error = record(
        &run,
        &requests,
        &mut HeaderLeakTransport {
            body: br#"{"id":"private-"}"#,
            status: 401,
        },
    );
    assert_eq!(error.err(), Some("vendor request failed"));
}

#[test]
fn noncanonical_signed_bytes_are_replayed_without_reserialization() {
    assert_eq!(
        raw_pointer(RESPONSE_RAW, "/signed").unwrap().as_bytes(),
        SIGNED_RAW.as_bytes()
    );
    let template = json!({"contents":[{"$previous":"/signed"}]});
    let output = render(&template, Some(RESPONSE_RAW)).unwrap();
    assert!(output.contains(SIGNED_RAW));
    assert!(raw_pointer(RESPONSE_RAW, "/missing").is_err());
    assert!(raw_pointer(r#"{"x":1,"x":2}"#, "/x").is_err());
}

#[test]
fn complete_offline_capture_and_promotion_flow() {
    let root = tempfile::tempdir().unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let plan_path = root.path().join("plan.json");
    let candidate = root.path().join("candidate.json");
    let golden = root.path().join("golden.json");
    let profile = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/vendor-capture-test-prices.toml");
    let request = Request {
        vendor: "openai".into(),
        endpoint: "https://api.openai.com/v1/responses".into(),
        model: "model".into(),
        api_version: None,
        input_tokens_bound: 1000,
        output_tokens_bound: 10,
        charges: vec![],
        approved_tool_arguments: vec![json!({})],
        body: json!({"model":"model","max_output_tokens":10,"store":false}),
    };
    let mut plan = CapturePlan {
        scenario: "offline".into(),
        recorder: "operator".into(),
        calls: vec![request.clone(), request],
    };
    std::fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    let key_name = "MAOS_CAPTURE_OFFLINE_TEST_ONLY";
    std::env::set_var(key_name, "harmless-test-value");
    let options = |key_env, cap_usd, dry_run, output| CaptureOptions {
        plan: &plan_path,
        profile: &profile,
        key_env,
        cap_usd,
        confirm_prices: true,
        dry_run,
        authorize_live_spend: None,
        output,
    };
    let mut transport = FakeTransport(0, false);
    assert!(capture_with(options("", "1", true, None), &mut transport).is_err());
    std::env::remove_var(key_name);
    assert!(capture_with(options(key_name, "1", true, None), &mut transport).is_err());
    std::env::set_var(key_name, "");
    assert!(capture_with(options(key_name, "1", true, None), &mut transport).is_err());
    std::env::set_var(key_name, "harmless-test-value");
    assert!(capture_with(options(key_name, "0", true, None), &mut transport).is_err());
    assert!(capture_with(options(key_name, "0.000000001", true, None), &mut transport).is_err());
    assert_eq!(transport.0, 0);
    assert!(!candidate.exists());
    plan.calls[0].model.clear();
    std::fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    assert!(capture_with(options(key_name, "1", true, None), &mut transport).is_err());
    assert_eq!(transport.0, 0);
    plan.calls[0].model = "model".into();
    plan.calls[0].input_tokens_bound = 0;
    std::fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    assert!(capture_with(options(key_name, "1", true, None), &mut transport).is_err());
    plan.calls[0].input_tokens_bound = 1000;
    plan.calls[0].output_tokens_bound = 0;
    plan.calls[0].body["max_output_tokens"] = json!(0);
    std::fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    assert!(capture_with(options(key_name, "1", true, None), &mut transport).is_err());
    assert_eq!(transport.0, 0);
    plan.calls[0].output_tokens_bound = 10;
    plan.calls[0].body["max_output_tokens"] = json!(10);
    std::fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    capture_with(options(key_name, "1", true, None), &mut transport).unwrap();
    assert!(capture_with(
        options(key_name, "1", false, Some(&candidate)),
        &mut transport
    )
    .is_err());
    assert_eq!(transport.0, 0);
    let authorization = plan_digest(
        &plan,
        &[1, 1],
        1_000_000_000,
        &std::fs::read(&profile).unwrap(),
    )
    .unwrap();
    let leaking_output = root.path().join("leak.json");
    let mut sink = Vec::new();
    let mut leaking = HeaderLeakTransport {
        body: br#"{"id":"unclassified42"}"#,
        status: 200,
    };
    let leak = capture_with_sink(
        CaptureOptions {
            authorize_live_spend: Some(&authorization),
            ..options(key_name, "1", false, Some(&leaking_output))
        },
        &mut leaking,
        &mut sink,
    );
    assert!(leak.is_err());
    assert!(!leaking_output.exists());
    for secret in ["unclassified42", "cookieValue42", "harmless-test-value"] {
        assert!(!String::from_utf8_lossy(&sink).contains(secret));
        assert!(!leak.err().unwrap().contains(secret));
    }
    let mut refuses_test_prices = FailingTransport(0);
    assert!(capture_with(
        CaptureOptions {
            authorize_live_spend: Some(&authorization),
            ..options(key_name, "1", false, Some(&candidate))
        },
        &mut refuses_test_prices
    )
    .is_err());
    assert_eq!(refuses_test_prices.0, 0);
    capture_with(
        CaptureOptions {
            authorize_live_spend: Some(&authorization),
            ..options(key_name, "1", false, Some(&candidate))
        },
        &mut transport,
    )
    .unwrap();
    assert_eq!(transport.0, 2);
    assert_eq!(
        std::fs::metadata(&candidate).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let candidate_bytes = std::fs::read(&candidate).unwrap();
    for secret in ["customer-123", "harmless-test-value"] {
        assert!(!String::from_utf8_lossy(&candidate_bytes).contains(secret));
    }
    let candidate_value: Capture = serde_json::from_slice(&candidate_bytes).unwrap();
    let anchor = candidate_value.legs.last().unwrap().digest.clone();
    assert_eq!(check(&candidate, &anchor, None).unwrap(), "unreviewed");
    let duplicate = root.path().join("duplicate.json");
    let candidate_text = std::fs::read_to_string(&candidate).unwrap();
    let tampered = candidate_text.replacen(
        "\"request\":{",
        "\"request\":{\"model\":\"private-test-value\",",
        1,
    );
    assert!(candidate_text != tampered);
    std::fs::write(&duplicate, tampered).unwrap();
    let error = check(&duplicate, &anchor, None).unwrap_err();
    assert!(!error.contains("private-test-value"));
    let rejected = std::process::Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["check-vendor-capture", "--fixture"])
        .arg(&duplicate)
        .args(["--anchor", &anchor])
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&rejected.stderr).trim_end(),
        error,
        "the real process must report exactly the library refusal on stderr"
    );
    assert!(!String::from_utf8_lossy(&rejected.stderr).contains("private-test-value"));
    let checked = std::process::Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["check-vendor-capture", "--fixture"])
        .arg(&candidate)
        .args(["--anchor", &anchor])
        .output()
        .unwrap();
    assert!(checked.status.success());
    assert_eq!(
        std::str::from_utf8(&checked.stdout).unwrap().trim(),
        "unreviewed"
    );
    let date = chrono::Utc::now().date_naive().to_string();
    let commit = "1".repeat(40);
    let approval = Approval {
        candidate_digest: anchor.clone(),
        recorder: "operator".into(),
        approver: "reviewer".into(),
        review_date: date,
        origin_accepted: true,
        privacy_accepted: true,
    };
    let store = FakeApprovalStore {
        path: "test/approval.json".into(),
        commit: commit.clone(),
        bytes: serde_json::to_vec(&approval).unwrap(),
    };
    let record_path = std::path::Path::new("test/approval.json");
    let alias = root.path().join("alias");
    std::os::unix::fs::symlink(root.path(), &alias).unwrap();
    assert!(promote_with_store(
        &candidate,
        &alias.join("via-link.json"),
        &anchor,
        record_path,
        &commit,
        &store
    )
    .is_err());
    assert!(!root.path().join("via-link.json").exists());
    let protected = root.path().join("protected");
    std::fs::write(&protected, b"unchanged").unwrap();
    let occupied = root.path().join("occupied");
    std::os::unix::fs::symlink(&protected, &occupied).unwrap();
    assert!(
        promote_with_store(&candidate, &occupied, &anchor, record_path, &commit, &store).is_err()
    );
    assert_eq!(std::fs::read(&protected).unwrap(), b"unchanged");
    assert!(promote(&candidate, &golden, &anchor, record_path, &commit).is_err());
    assert!(promote_with_store(
        &candidate,
        &golden,
        &anchor,
        record_path,
        &"2".repeat(40),
        &store
    )
    .is_err());
    promote_with_store(&candidate, &golden, &anchor, record_path, &commit, &store).unwrap();
    assert_eq!(
        std::fs::metadata(&golden).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(check(&golden, &anchor, None).is_err());
    assert_eq!(
        check_with_store(&golden, &anchor, Some(&commit), &store).unwrap(),
        "reviewed"
    );
    let golden_bytes = std::fs::read(&golden).unwrap();
    for secret in ["customer-123", "harmless-test-value"] {
        assert!(!String::from_utf8_lossy(&golden_bytes).contains(secret));
    }
    let existing = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("crates/maos-providers/tests/fixtures/continuation/first_reply.json");
    assert_eq!(check(&existing, &anchor, None).unwrap(), "synthetic");
    let checked = std::process::Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["check-vendor-capture", "--fixture"])
        .arg(&golden)
        .args(["--anchor", &anchor])
        .output()
        .unwrap();
    assert!(!checked.status.success());
    assert_eq!(parse_cap("1.000000001").unwrap(), 1_000_000_001);
    assert!(parse_cap("NaN").is_err());
    std::env::remove_var(key_name);
}

struct RolloverTransport {
    reads: std::cell::Cell<usize>,
    sends: usize,
}
impl Transport for RolloverTransport {
    fn today(&self) -> chrono::NaiveDate {
        let count = self.reads.get();
        self.reads.set(count + 1);
        if count == 0 {
            chrono::NaiveDate::from_ymd_opt(2026, 12, 31).unwrap()
        } else {
            chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()
        }
    }
    fn send(&mut self, _: &Request, _: &[u8], _: &str) -> Result<Reply, ()> {
        self.sends += 1;
        Err(())
    }
}

struct FailingTransport(usize);
impl Transport for FailingTransport {
    fn today(&self) -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()
    }
    fn send(&mut self, _: &Request, _: &[u8], _: &str) -> Result<Reply, ()> {
        self.0 += 1;
        Err(())
    }
}

struct VendorFake {
    vendor: &'static str,
    response: &'static str,
    calls: usize,
}
impl Transport for VendorFake {
    fn today(&self) -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()
    }
    fn send(&mut self, _: &Request, body: &[u8], _: &str) -> Result<Reply, ()> {
        self.calls += 1;
        let response = if self.calls == 2 {
            assert!(std::str::from_utf8(body).unwrap().contains(r#"\u0063"#));
            let body: serde_json::Value = serde_json::from_slice(body).unwrap();
            let pointer = match self.vendor {
                "openai" => "/input/2/call_id",
                "anthropic" => "/messages/1/content/0/tool_use_id",
                "kimi" => "/messages/1/tool_call_id",
                "gemini" => "/contents/1/parts/0/functionResponse/id",
                _ => unreachable!(),
            };
            assert_eq!(
                body.pointer(pointer).and_then(serde_json::Value::as_str),
                Some("call-1")
            );
            match self.vendor {
                "openai" => {
                    r#"{"id":"openai-final","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"done"}]}]}"#
                }
                "anthropic" => {
                    r#"{"id":"anthropic-final","type":"message","role":"assistant","content":[{"type":"text","text":"done"}]}"#
                }
                "kimi" => {
                    r#"{"id":"kimi-final","choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":"done"}}]}"#
                }
                "gemini" => {
                    r#"{"responseId":"gemini-final","candidates":[{"content":{"role":"model","parts":[{"text":"done"}]},"finishReason":"STOP"}]}"#
                }
                _ => unreachable!(),
            }
        } else {
            self.response
        };
        Ok(Reply {
            status: 200,
            headers: BTreeMap::new(),
            body: response.as_bytes().to_vec(),
            timestamp: chrono::Utc::now(),
        })
    }
}

#[test]
fn four_vendor_tool_turns_replay_original_wire_fragments() {
    let cases = [
        (
            "openai",
            "https://api.openai.com/v1/responses",
            r#"{"output":[{"type":"reasoning","encrypted_content":"artifact\u0063"},{"type":"function_call","name":"f","call_id":"call-1","arguments":"{}"}]}"#,
            "/output/0",
            json!({"model":"model","max_output_tokens":8,"input":"hello","store":false}),
            "input",
        ),
        (
            "anthropic",
            "https://api.anthropic.com/v1/messages",
            r#"{"content":[{"type":"thinking","thinking":"","signature":"artifact\u0063"},{"type":"tool_use","id":"call-1","name":"f","input":{}}]}"#,
            "/content/0",
            json!({"model":"model","max_tokens":8,"messages":[{"role":"user","content":"hello"}]}),
            "messages",
        ),
        (
            "kimi",
            "https://api.moonshot.ai/v1/chat/completions",
            r#"{"choices":[{"message":{"role":"assistant","reasoning_content":"artifact\u0063","tool_calls":[{"id":"call-1","type":"function","function":{"name":"f","arguments":"{}"}}]}}]}"#,
            "/choices/0/message",
            json!({"model":"model","max_tokens":8,"messages":[{"role":"user","content":"hello"}]}),
            "messages",
        ),
        (
            "gemini",
            "https://generativelanguage.googleapis.com/v1beta/models/model:generateContent",
            r#"{"candidates":[{"content":{"role":"model","parts":[{"thoughtSignature":"artifact\u0063","functionCall":{"name":"f","id":"call-1","args":{}}}]}}]}"#,
            "/candidates/0/content",
            json!({"generationConfig":{"maxOutputTokens":8},"contents":[{"role":"user","parts":[{"text":"hello"}]}]}),
            "contents",
        ),
    ];
    for (vendor, endpoint, response, pointer, body, field) in cases {
        let price = Profile {
            currency: "USD".into(),
            effective: "2026-01-01".into(),
            expires: "2026-12-31".into(),
            source: "reviewed".into(),
            test_only: false,
            models: vec![ModelPrice {
                vendor: vendor.into(),
                model: "model".into(),
                input_nanos_per_million: 1,
                output_nanos_per_million: 1,
                max_input_tokens: 1000,
                charges_nanos: BTreeMap::new(),
            }],
        };
        let first = Request {
            vendor: vendor.into(),
            endpoint: endpoint.into(),
            model: "model".into(),
            api_version: (vendor == "anthropic").then(|| "2026-10-21".into()),
            input_tokens_bound: 1000,
            output_tokens_bound: 8,
            charges: vec![],
            approved_tool_arguments: vec![json!({})],
            body,
        };
        let mut second = first.clone();
        second.body[field] = match vendor {
            "openai" => {
                json!([{"$previous":pointer},{"$previous":"/output/1"},{"type":"function_call_output","call_id":"call-1","output":"ok"}])
            }
            "anthropic" => {
                json!([{"role":"assistant","content":[{"$previous":pointer},{"$previous":"/content/1"}]},{"role":"user","content":[{"type":"tool_result","tool_use_id":"call-1","content":"ok"}]}])
            }
            "kimi" => {
                json!([{"$previous":pointer},{"role":"tool","tool_call_id":"call-1","content":"ok"}])
            }
            "gemini" => {
                json!([{"$previous":pointer},{"role":"user","parts":[{"functionResponse":{"name":"f","id":"call-1","response":{"result":"ok"}}}]}])
            }
            _ => unreachable!(),
        };
        let run = Run {
            scenario: "tool continuation",
            recorder: "operator",
            tool_version: "1",
            credential: "test-private-value",
            profile: &price,
            confirmed: true,
            today: chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap(),
            cap_nanos: 5,
        };
        let mut unapproved = first.clone();
        unapproved.approved_tool_arguments.clear();
        let mut refused = VendorFake {
            vendor,
            response,
            calls: 0,
        };
        assert!(record(&run, &[unapproved], &mut refused).is_err());
        let mut transport = VendorFake {
            vendor,
            response,
            calls: 0,
        };
        let (capture, anchor) = record(&run, &[first, second], &mut transport).unwrap();
        assert_eq!(transport.calls, 2);
        assert_eq!(capture.verify(&anchor).unwrap(), "unreviewed");
        if vendor == "anthropic" {
            assert_eq!(capture.legs[0].api_version, "2026-10-21");
        }
        assert_eq!(capture.legs[0].response_raw.as_bytes(), response.as_bytes());
        assert_ne!(capture.legs[0].response_raw, capture.legs[1].response_raw);
        assert!(capture.legs[1]
            .request_raw
            .contains(raw_pointer(response, pointer).unwrap()));
    }
}

const FINAL_REFUSAL: &str = "candidate is not eligible for capture";

fn strip_synthetic_labels(text: &str) -> String {
    regex::RegexBuilder::new("synthetic")
        .case_insensitive(true)
        .build()
        .unwrap()
        .replace_all(text, "labelled")
        .into_owned()
}

/// Each checked-in fixture exchange: (vendor, model, request, reply).
fn synthetic_exchanges() -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    macro_rules! fixture {
        ($path:literal) => {
            include_str!(concat!(
                "../../crates/maos-providers/tests/fixtures/continuation/",
                $path
            ))
        };
    }
    vec![
        (
            "openai",
            "gpt-6-sol",
            fixture!("openai/first_request_body.json"),
            fixture!("openai/first_reply.json"),
        ),
        (
            "openai",
            "gpt-6-sol",
            fixture!("openai/second_request_body.json"),
            fixture!("openai/final_reply.json"),
        ),
        (
            "anthropic",
            "claude-haiku-5-5",
            fixture!("first_request_body.json"),
            fixture!("first_reply.json"),
        ),
        (
            "anthropic",
            "claude-haiku-5-5",
            fixture!("second_request_body.json"),
            fixture!("final_reply.json"),
        ),
        (
            "kimi",
            "kimi-k3.1-pro",
            fixture!("kimi/first_request_body.json"),
            fixture!("kimi/first_reply.json"),
        ),
        (
            "kimi",
            "kimi-k3.1-pro",
            fixture!("kimi/second_request_body.json"),
            fixture!("kimi/final_reply.json"),
        ),
        (
            "gemini",
            "gemini-3.5-flash-lite",
            fixture!("gemini/first_request_body.json"),
            fixture!("gemini/first_reply.json"),
        ),
        (
            "gemini",
            "gemini-3.5-flash-lite",
            fixture!("gemini/second_request_body.json"),
            fixture!("gemini/final_reply.json"),
        ),
    ]
}

fn synthetic_request(vendor: &str, model: &str, body: &str) -> Request {
    let endpoint = match vendor {
        "openai" => "https://api.openai.com/v1/responses".to_owned(),
        "anthropic" => "https://api.anthropic.com/v1/messages".to_owned(),
        "kimi" => "https://api.moonshot.ai/v1/chat/completions".to_owned(),
        _ => format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
        ),
    };
    Request {
        vendor: vendor.into(),
        endpoint,
        model: model.into(),
        api_version: (vendor == "anthropic").then(|| "2026-10-21".into()),
        input_tokens_bound: 10000,
        output_tokens_bound: 1024,
        charges: vec![],
        approved_tool_arguments: vec![
            json!({"start":"2026-12-19T00:00:00Z","end":"2026-12-20T00:00:00Z"}),
        ],
        body: serde_json::from_str(body).unwrap(),
    }
}

fn synthetic_profile(vendor: &str, model: &str) -> Profile {
    Profile {
        currency: "USD".into(),
        effective: "2026-01-01".into(),
        expires: "2026-12-31".into(),
        source: "reviewed".into(),
        test_only: false,
        models: vec![ModelPrice {
            vendor: vendor.into(),
            model: model.into(),
            input_nanos_per_million: 1,
            output_nanos_per_million: 1,
            max_input_tokens: 10000,
            charges_nanos: BTreeMap::new(),
        }],
    }
}

/// The checked-in exchanges are synthetic, so the recorder's last step must refuse them. Reaching
/// that step proves every request, reply, usage and artifact shape passed the typed schemas. A copy
/// with the labels removed (in memory only, never written or promoted) must then verify, which
/// proves the label is the only remaining barrier.
#[test]
fn checked_in_synthetic_exchanges_pass_the_schemas_but_are_never_eligible() {
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
    for (vendor, model, request_json, reply_json) in synthetic_exchanges() {
        let profile = synthetic_profile(vendor, model);
        let run = Run {
            scenario: "tool continuation",
            recorder: "operator",
            tool_version: "1",
            credential: "test-private-value",
            profile: &profile,
            confirmed: true,
            today,
            cap_nanos: 10,
        };
        let mut transport = Scripted::new(&[], &[reply_json]);
        assert_eq!(
            record(
                &run,
                &[synthetic_request(vendor, model, request_json)],
                &mut transport
            )
            .err(),
            Some(FINAL_REFUSAL),
            "{vendor}: {request_json:.40}"
        );
        assert_eq!(transport.calls, 1);

        let request_clean = strip_synthetic_labels(request_json);
        let reply_clean = strip_synthetic_labels(reply_json);
        let mut transport = Scripted::new(&[], &[reply_clean.as_str()]);
        let (capture, anchor) = record(
            &run,
            &[synthetic_request(vendor, model, &request_clean)],
            &mut transport,
        )
        .unwrap_or_else(|error| panic!("{vendor}: label-stripped copy refused: {error}"));
        assert_eq!(capture.verify(&anchor).unwrap(), "unreviewed", "{vendor}");
        assert_eq!(capture.legs[0].response_raw, reply_clean);

        // A valid but unlisted field is refused rather than captured.
        let extra = match vendor {
            "openai" => "service_tier",
            "anthropic" => "container",
            "kimi" => "system_fingerprint",
            _ => "createTime",
        };
        let mut value: serde_json::Value = serde_json::from_str(reply_json).unwrap();
        value[extra] = json!("unlisted");
        let extended = value.to_string();
        let mut transport = Scripted::new(&[], &[extended.as_str()]);
        assert_eq!(
            record(
                &run,
                &[synthetic_request(vendor, model, request_json)],
                &mut transport
            )
            .err(),
            Some("response schema refused: unclassified field at (top level)"),
            "{vendor}"
        );
    }
}

struct FakeTransport(usize, bool);
impl Transport for FakeTransport {
    fn today(&self) -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()
    }
    fn permits_test_prices(&self) -> bool {
        true
    }
    fn send(&mut self, _: &Request, body: &[u8], _: &str) -> Result<Reply, ()> {
        self.0 += 1;
        let body = std::str::from_utf8(body).unwrap();
        if self.1 && self.0 % 2 == 0 {
            assert!(
                body.contains(VALID_ARTIFACT_RAW),
                "expected original signed fragment is missing"
            );
        }
        Ok(Reply {
            status: 200,
            headers: BTreeMap::from([
                ("x-request-id".into(), "req-safe-123".into()),
                ("x-account-id".into(), "customer-123".into()),
                ("anthropic-version".into(), "2026-10-21".into()),
            ]),
            body: VALID_RESPONSE_RAW.as_bytes().to_vec(),
            timestamp: chrono::Utc::now(),
        })
    }
}

#[test]
fn recorder_refuses_unconfirmed_calls_and_runs_all_vendor_shapes() {
    let vendors = [
        (
            "openai",
            "https://api.openai.com/v1/responses",
            json!({"model":"model","max_output_tokens":10,"store":false}),
        ),
        (
            "anthropic",
            "https://api.anthropic.com/v1/messages",
            json!({"model":"model","max_tokens":10}),
        ),
        (
            "kimi",
            "https://api.moonshot.ai/v1/chat/completions",
            json!({"model":"model","max_tokens":10}),
        ),
        (
            "gemini",
            "https://generativelanguage.googleapis.com/v1beta/models/model:generateContent",
            json!({"generationConfig":{"maxOutputTokens":10}}),
        ),
    ];
    let requests: Vec<_> = vendors
        .iter()
        .flat_map(|(vendor, endpoint, body)| {
            let first = Request {
                vendor: (*vendor).into(),
                endpoint: (*endpoint).into(),
                model: "model".into(),
                api_version: if *vendor == "anthropic" {
                    Some("2026-10-21".into())
                } else {
                    None
                },
                input_tokens_bound: 1000,
                output_tokens_bound: 10,
                charges: vec![],
                approved_tool_arguments: vec![json!({})],
                body: body.clone(),
            };
            let mut second = first.clone();
            let field = match *vendor {
                "openai" => "input",
                "anthropic" | "kimi" => "messages",
                "gemini" => "contents",
                _ => unreachable!(),
            };
            second.body[field] = json!([{"$previous":"/output/0"}]);
            [first, second]
        })
        .collect();
    let profile = Profile {
        currency: "USD".into(),
        effective: "2026-01-01".into(),
        expires: "2026-12-31".into(),
        source: "reviewed".into(),
        test_only: false,
        models: vendors
            .iter()
            .map(|(vendor, _, _)| ModelPrice {
                vendor: (*vendor).into(),
                model: "model".into(),
                input_nanos_per_million: 1,
                output_nanos_per_million: 1,
                max_input_tokens: 1000,
                charges_nanos: BTreeMap::new(),
            })
            .collect(),
    };
    let mut run = Run {
        scenario: "continuation",
        recorder: "operator",
        tool_version: "1",
        credential: "harmless-test-value",
        profile: &profile,
        confirmed: false,
        today: chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap(),
        cap_nanos: 100,
    };
    let mut transport = FakeTransport(0, true);
    assert!(record(&run, &requests[..2], &mut transport).is_err());
    assert_eq!(transport.0, 0);
    run.confirmed = true;
    let mut rollover = RolloverTransport {
        reads: std::cell::Cell::new(0),
        sends: 0,
    };
    assert!(record(&run, &requests[..2], &mut rollover).is_err());
    assert_eq!(rollover.sends, 0);
    assert!(record(&run, &requests, &mut transport).is_err());
    assert_eq!(transport.0, 0);
    let mut failed = FailingTransport(0);
    assert!(record(&run, &requests[..2], &mut failed).is_err());
    assert_eq!(failed.0, 1);
    let mut oversized = requests[0].clone();
    oversized.body["input"] = json!("x ".repeat(200_000));
    oversized.input_tokens_bound = 500_000;
    assert!(record(&run, &[oversized], &mut transport).is_err());
    assert_eq!(transport.0, 0);
    let mut unpriced = requests[..2].to_vec();
    unpriced[0].body["tools"] = json!([{"type":"web_search_preview"}]);
    assert!(record(&run, &unpriced, &mut transport).is_err());
    assert_eq!(transport.0, 0);
    let mut large_approval = requests[..2].to_vec();
    large_approval[0].approved_tool_arguments = vec![json!({"payload":"X".repeat(3_700_000)})];
    assert!(record(&run, &large_approval, &mut transport).is_err());
    assert_eq!(transport.0, 0);
    let mut unknown_nested = requests[..2].to_vec();
    unknown_nested[0].body["input"] = json!([{"type":"reasoning","unclassified":"value"}]);
    assert!(record(&run, &unknown_nested, &mut transport).is_err());
    assert_eq!(transport.0, 0);
    let mut invalid_endpoint = requests[..2].to_vec();
    invalid_endpoint[0].endpoint = "https://elsewhere.invalid".into();
    assert!(record(&run, &invalid_endpoint, &mut transport).is_err());
    assert_eq!(transport.0, 0);
    let dry = execute(&run, &requests[..2], &mut transport, true).unwrap();
    assert!(dry.fits);
    assert!(dry.capture.is_none());
    assert_eq!(transport.0, 0);
    run.cap_nanos = 1;
    let dry = execute(&run, &requests[..2], &mut transport, true).unwrap();
    assert!(!dry.fits);
    assert_eq!(transport.0, 0);
    run.cap_nanos = 100;
    for pair in requests.chunks_exact(2) {
        let dry = execute(&run, pair, &mut transport, true).unwrap();
        assert!(dry.fits, "{}", pair[0].vendor);
    }
    {
        let pair = &requests[..2];
        let (capture, anchor) = record(&run, pair, &mut transport).unwrap();
        assert_eq!(capture.verify(&anchor).unwrap(), "unreviewed");
        assert!(capture
            .legs
            .iter()
            .all(|leg| leg.request_id == "req-safe-123"));
        assert!(capture.legs[1].request_raw.contains(VALID_ARTIFACT_RAW));
        assert_eq!(
            capture.legs[0].response_raw.as_bytes(),
            VALID_RESPONSE_RAW.as_bytes()
        );
        assert!(!serde_json::to_string(&capture)
            .unwrap()
            .contains("customer-123"));
    }
    assert_eq!(transport.0, 2);
}

#[test]
fn promotion_requires_independent_unchanged_review() {
    let mut candidate = sample();
    let anchor = candidate.seal().unwrap();
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
    let commit = "1".repeat(40);
    let mut approval = Approval {
        candidate_digest: anchor.clone(),
        recorder: "operator".into(),
        approver: "operator".into(),
        review_date: "2026-12-19".into(),
        origin_accepted: true,
        privacy_accepted: true,
    };
    let bytes = serde_json::to_vec(&approval).unwrap();
    assert!(Golden::promote(
        candidate.clone(),
        &anchor,
        &approval,
        "test/approval.json",
        &commit,
        &bytes,
        today
    )
    .is_err());
    approval.approver = "reviewer".into();
    approval.privacy_accepted = false;
    let bytes = serde_json::to_vec(&approval).unwrap();
    assert!(Golden::promote(
        candidate.clone(),
        &anchor,
        &approval,
        "test/approval.json",
        &commit,
        &bytes,
        today
    )
    .is_err());
    approval.privacy_accepted = true;
    approval.review_date = "2026-12-18".into();
    let bytes = serde_json::to_vec(&approval).unwrap();
    assert!(Golden::promote(
        candidate.clone(),
        &anchor,
        &approval,
        "test/approval.json",
        &commit,
        &bytes,
        today
    )
    .is_err());
    approval.review_date = "2026-12-19".into();
    let bytes = serde_json::to_vec(&approval).unwrap();
    assert!(Golden::promote(
        candidate.clone(),
        &"0".repeat(64),
        &approval,
        "test/approval.json",
        &commit,
        &bytes,
        today
    )
    .is_err());
    let golden = Golden::promote(
        candidate,
        &anchor,
        &approval,
        "test/approval.json",
        &commit,
        &bytes,
        today,
    )
    .unwrap();
    assert_eq!(
        golden
            .verify(&anchor, &approval, &commit, &bytes, today)
            .unwrap(),
        "reviewed"
    );
    assert!(golden
        .verify(&anchor, &approval, &"2".repeat(40), &bytes, today)
        .is_err());
    let mut altered = approval.clone();
    altered.approver = "other".into();
    let altered_bytes = serde_json::to_vec(&altered).unwrap();
    assert!(golden
        .verify(&anchor, &altered, &commit, &altered_bytes, today)
        .is_err());
}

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
                endpoint: "https://api.openai.com/v1/responses".into(),
                requested_model: "model".into(),
                echoed_model: "unavailable".into(),
                api_version: "unavailable".into(),
                request_timestamp: "2026-12-19T00:00:00Z".into(),
                response_timestamp: "2026-12-19T00:00:00Z".into(),
                status: 200,
                response_headers: BTreeMap::new(),
                request_id: "unavailable".into(),
                request: json!({"input": "hello", "model":"model", "max_output_tokens":10}),
                response: json!({"id":"resp-1","object":"response"}),
                request_raw: r#"{"input":"hello","model":"model","max_output_tokens":10}"#.into(),
                response_raw: r#"{"id":"resp-1","object":"response"}"#.into(),
                response_raw_sha256: hex::encode(Sha256::digest(
                    br#"{"id":"resp-1","object":"response"}"#,
                )),
                input_tokens_bound: 1000,
                output_tokens_bound: 10,
                approved_tool_arguments: vec![],
                reserved_usd_nanos: 1,
                usage: json!("unavailable"),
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
    assert_eq!(safe_request_id(Some("customer-123"), key, &[]), "redacted");
    assert_eq!(safe_request_id(Some("req_user_123"), key, &[]), "redacted");
    assert_eq!(safe_request_id(Some("req_ABC123"), key, &[]), "req_ABC123");
}

#[test]
fn price_reservations_fail_closed_and_round_up() {
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
    let profile = Profile {
        currency: "USD".into(),
        effective: "2026-12-01".into(),
        expires: "2026-12-31".into(),
        source: "operator reviewed".into(),
        test_only: false,
        models: vec![ModelPrice {
            vendor: "openai".into(),
            model: "model".into(),
            input_nanos_per_million: 1,
            output_nanos_per_million: 1,
            max_input_tokens: 1,
            charges_nanos: BTreeMap::from([("fixed".into(), 5)]),
        }],
    };
    let charges = vec!["fixed".into()];
    let attempt = Attempt {
        vendor: "openai",
        model: "model",
        input_tokens_bound: 1,
        output_tokens_bound: 1,
        charges: &charges,
    };
    let price = profile.estimate(&attempt, today, true).unwrap();
    assert_eq!(price, 6);
    let no_declared_charges = Attempt {
        charges: &[],
        ..attempt
    };
    assert_eq!(
        profile.estimate(&no_declared_charges, today, true).unwrap(),
        6
    );
    let unknown_charges = vec!["unknown".to_string()];
    let unknown_charge = Attempt {
        charges: &unknown_charges,
        ..attempt
    };
    assert!(profile.estimate(&unknown_charge, today, true).is_err());
    assert!(profile.estimate(&attempt, today, false).is_err());
    assert!(profile
        .estimate(
            &attempt,
            chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap(),
            true
        )
        .is_err());
    let unknown = Attempt {
        model: "unknown",
        ..attempt
    };
    assert!(profile.estimate(&unknown, today, true).is_err());
    let mut budget = Budget::new(price).unwrap();
    assert_eq!(budget.reserve(price).unwrap(), price);
    assert!(budget.reserve(1).is_err());
    let mut continuation_budget = Budget::new(price * 2).unwrap();
    assert_eq!(continuation_budget.reserve(price).unwrap(), price);
    assert_eq!(continuation_budget.reserve(price).unwrap(), price * 2);
    assert!(continuation_budget.reserve(1).is_err());
}

#[test]
fn anchored_chain_rejects_tampering_and_reordering() {
    let mut capture = sample();
    let anchor = capture.seal().unwrap();
    assert_eq!(capture.verify(&anchor).unwrap(), "unreviewed");
    for leg_index in 0..2 {
        for field in 0..18 {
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
                12 => leg.request_raw.push(' '),
                13 => leg.response_raw.push(' '),
                14 => leg.response_raw_sha256 = "0".repeat(64),
                15 => leg.input_tokens_bound += 1,
                16 => leg.output_tokens_bound += 1,
                17 => leg.usage = json!({"input_tokens":1}),
                _ => unreachable!(),
            }
            assert!(
                changed.verify(&anchor).is_err(),
                "field {field} on leg {leg_index}"
            );
        }
    }
    let mut bad_accounting = capture.clone();
    bad_accounting.legs[0].output_tokens_bound += 1;
    let resealed = bad_accounting.seal().unwrap();
    assert!(bad_accounting.verify(&resealed).is_err());
    bad_accounting = capture.clone();
    bad_accounting.legs[0].usage = json!({});
    let resealed = bad_accounting.seal().unwrap();
    assert!(bad_accounting.verify(&resealed).is_err());
    let mut smuggled = capture.clone();
    smuggled.legs[0]
        .response_headers
        .insert("content-type".into(), "customer-123".into());
    let resealed = smuggled.seal().unwrap();
    assert_eq!(smuggled.verify(&resealed), Err("invalid response header"));
    let mut wrong_echo = capture.clone();
    wrong_echo.legs[0].echoed_model = "model-never-echoed".into();
    let resealed = wrong_echo.seal().unwrap();
    assert!(wrong_echo.verify(&resealed).is_err());
    let mut changed = capture.clone();
    changed.legs[0].response = json!({"id":"resp-2","object":"response"});
    changed.legs[0].response_raw = r#"{"id":"resp-2","object":"response"}"#.into();
    changed.legs[0].response_raw_sha256 =
        hex::encode(Sha256::digest(changed.legs[0].response_raw.as_bytes()));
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

// ---- typed schemas, privacy gate and independent controls ----

fn all_vendor_profile() -> Profile {
    Profile {
        currency: "USD".into(),
        effective: "2026-01-01".into(),
        expires: "2026-12-31".into(),
        source: "reviewed".into(),
        test_only: false,
        models: ["openai", "anthropic", "kimi", "gemini"]
            .iter()
            .map(|vendor| ModelPrice {
                vendor: (*vendor).into(),
                model: "model".into(),
                input_nanos_per_million: 1,
                output_nanos_per_million: 1,
                max_input_tokens: 20000,
                charges_nanos: BTreeMap::new(),
            })
            .collect(),
    }
}

fn plan_run(profile: &Profile) -> Run<'_> {
    Run {
        scenario: "shapes",
        recorder: "operator",
        tool_version: "1",
        credential: "private-test-value",
        profile,
        confirmed: true,
        today: chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap(),
        cap_nanos: 1_000_000,
    }
}

fn minimal_request(vendor: &str) -> Request {
    let (endpoint, body) = match vendor {
        "openai" => (
            "https://api.openai.com/v1/responses",
            json!({"model":"model","max_output_tokens":10,"store":false}),
        ),
        "anthropic" => (
            "https://api.anthropic.com/v1/messages",
            json!({"model":"model","max_tokens":10}),
        ),
        "kimi" => (
            "https://api.moonshot.ai/v1/chat/completions",
            json!({"model":"model","max_tokens":10}),
        ),
        _ => (
            "https://generativelanguage.googleapis.com/v1beta/models/model:generateContent",
            json!({"generationConfig":{"maxOutputTokens":10}}),
        ),
    };
    Request {
        vendor: vendor.into(),
        endpoint: endpoint.into(),
        model: "model".into(),
        api_version: (vendor == "anthropic").then(|| "2026-10-21".into()),
        input_tokens_bound: 20000,
        output_tokens_bound: 10,
        charges: vec![],
        approved_tool_arguments: vec![json!({"city":"Paris"})],
        body,
    }
}

/// Replies in order (the last repeats) with fixed headers; counts dispatches.
struct Scripted {
    headers: BTreeMap<String, String>,
    bodies: Vec<String>,
    calls: usize,
}
impl Scripted {
    fn new(headers: &[(&str, &str)], bodies: &[&str]) -> Self {
        Self {
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            bodies: bodies.iter().map(|b| (*b).to_owned()).collect(),
            calls: 0,
        }
    }
}
impl Transport for Scripted {
    fn today(&self) -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()
    }
    fn send(&mut self, _: &Request, _: &[u8], _: &str) -> Result<Reply, ()> {
        let body = self
            .bodies
            .get(self.calls)
            .or(self.bodies.last())
            .ok_or(())?
            .clone();
        self.calls += 1;
        Ok(Reply {
            status: 200,
            headers: self.headers.clone(),
            body: body.into_bytes(),
            timestamp: chrono::Utc::now(),
        })
    }
}

fn response_refusal(vendor: &str, reply: &str) -> &'static str {
    let profile = all_vendor_profile();
    record(
        &plan_run(&profile),
        &[minimal_request(vendor)],
        &mut Scripted::new(&[], &[reply]),
    )
    .err()
    .unwrap_or_else(|| panic!("{vendor}: accepted {reply}"))
}

fn plan_refusal(request: Request) -> Option<&'static str> {
    let profile = all_vendor_profile();
    execute(
        &plan_run(&profile),
        &[request],
        &mut FailingTransport(0),
        true,
    )
    .err()
}

#[test]
fn documented_vendor_shapes_are_accepted() {
    let tool = r#"{"type":"object","properties":{"city":{"type":"string","description":"c"},"n":{"type":"integer","minimum":0}},"required":["city"]}"#;
    let tool: serde_json::Value = serde_json::from_str(tool).unwrap();
    let cases = [
        (
            "openai",
            json!({"model":"model","store":false,"include":["reasoning.encrypted_content"],"max_output_tokens":64,"parallel_tool_calls":false,"tool_choice":"auto","reasoning":{"effort":"low"},"temperature":0.5,"input":[{"role":"user","content":"hi"}],"tools":[{"type":"function","name":"f","description":"d","strict":true,"parameters":tool}]}),
            r#"{"id":"resp_1","object":"response","created_at":1766102400,"status":"completed","model":"model","incomplete_details":null,"error":null,"output":[{"type":"reasoning","id":"rs_1","summary":[],"encrypted_content":"artifact"},{"type":"function_call","id":"fc_1","call_id":"call_1","name":"f","arguments":"{\"city\":\"Paris\"}","status":"completed"},{"type":"message","id":"msg_1","role":"assistant","status":"completed","content":[{"type":"output_text","text":"ok","annotations":[]}]}],"usage":{"input_tokens":11,"output_tokens":7,"total_tokens":18,"input_tokens_details":{"cached_tokens":0},"output_tokens_details":{"reasoning_tokens":3}}}"#,
        ),
        (
            "anthropic",
            json!({"model":"model","max_tokens":64,"system":"Be terse.","tool_choice":{"type":"auto","disable_parallel_tool_use":true},"thinking":{"type":"adaptive"},"messages":[{"role":"user","content":"hi"}],"tools":[{"name":"f","description":"d","input_schema":tool}]}),
            r#"{"id":"msg_1","type":"message","role":"assistant","model":"model","stop_reason":"tool_use","stop_sequence":null,"content":[{"type":"thinking","thinking":"","signature":"artifact"},{"type":"redacted_thinking","data":"artifact2"},{"type":"text","text":"ok"},{"type":"tool_use","id":"toolu_1","name":"f","input":{"city":"Paris"}}],"usage":{"input_tokens":120,"output_tokens":64,"cache_creation_input_tokens":null,"cache_read_input_tokens":0,"output_tokens_details":{"thinking_tokens":10}}}"#,
        ),
        (
            "kimi",
            json!({"model":"model","max_completion_tokens":64,"reasoning_effort":"low","tool_choice":"auto","messages":[{"role":"user","content":"hi"}],"tools":[{"type":"function","function":{"name":"f","description":"d","parameters":tool}}]}),
            r#"{"id":"cmpl-1","object":"chat.completion","created":1766102400,"model":"model","choices":[{"index":0,"finish_reason":"tool_calls","message":{"role":"assistant","content":"","reasoning_content":"I should read the calendar, then answer.","tool_calls":[{"id":"call_1","type":"function","function":{"name":"f","arguments":"{\"city\":\"Paris\"}"}}]}}],"usage":{"prompt_tokens":11,"completion_tokens":7,"total_tokens":18,"completion_tokens_details":{"reasoning_tokens":3},"prompt_tokens_details":{"cached_tokens":0,"cache_write_tokens":0}}}"#,
        ),
        (
            "gemini",
            json!({"contents":[{"role":"user","parts":[{"text":"hi"}]}],"generationConfig":{"maxOutputTokens":64,"temperature":0.5,"thinkingConfig":{"thinkingBudget":-1,"includeThoughts":true}},"toolConfig":{"functionCallingConfig":{"mode":"AUTO"}},"tools":[{"functionDeclarations":[{"name":"f","description":"d","parameters":tool}]}]}),
            r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"thinking","thought":true},{"functionCall":{"name":"f","id":"call_1","args":{"city":"Paris"}},"thoughtSignature":"artifact"}]},"finishReason":"STOP","index":0}],"usageMetadata":{"promptTokenCount":11,"candidatesTokenCount":7,"thoughtsTokenCount":3,"totalTokenCount":21,"cachedContentTokenCount":0,"toolUsePromptTokenCount":2,"promptTokensDetails":[{"modality":"TEXT","tokenCount":11}]},"modelVersion":"model","responseId":"resp_1"}"#,
        ),
    ];
    let profile = all_vendor_profile();
    for (vendor, body, reply) in cases {
        let mut request = minimal_request(vendor);
        request.body = body;
        request.output_tokens_bound = 64;
        let (capture, anchor) = record(
            &plan_run(&profile),
            &[request],
            &mut Scripted::new(&[], &[reply]),
        )
        .unwrap_or_else(|error| panic!("{vendor}: documented shape refused: {error}"));
        assert_eq!(capture.verify(&anchor).unwrap(), "unreviewed", "{vendor}");
        assert_eq!(capture.legs[0].response_raw, reply);
    }
}

#[test]
fn schemas_check_types_variants_and_name_only_known_parents() {
    let responses = [
        (
            "openai",
            r#"{"usage":{"input_tokens":"12"}}"#,
            "response schema refused: wrong field type at usage/input_tokens",
        ),
        (
            "openai",
            r#"{"output":[{"type":"message","arguments":"{}"}]}"#,
            "response schema refused: unclassified field at output/*",
        ),
        (
            "openai",
            r#"{"output":[{"type":"web_search_call"}]}"#,
            "response schema refused: unclassified object at output/*",
        ),
        (
            "openai",
            r#"{"service_tier":"default"}"#,
            "response schema refused: unclassified field at (top level)",
        ),
        (
            "openai",
            r#"{"zz_customer_key_name":1}"#,
            "response schema refused: unclassified field at (top level)",
        ),
        (
            "openai",
            r#"{"output":null}"#,
            "response schema refused: wrong field type at output",
        ),
        (
            "openai",
            r#"{"output":[{"type":"function_call","name":"f","arguments":5}]}"#,
            "response schema refused: wrong field type at output/*/arguments",
        ),
        (
            "openai",
            r#"{"output":["text"]}"#,
            "response schema refused: wrong item type at output/*",
        ),
        (
            "anthropic",
            r#"{"usage":{"output_tokens":-1}}"#,
            "response schema refused: wrong field type at usage/output_tokens",
        ),
        (
            "anthropic",
            r#"{"content":[{"type":"tool_use","id":"t","name":"f","input":[]}]}"#,
            "response schema refused: wrong field type at content/*/input",
        ),
        (
            "anthropic",
            r#"{"content":[{"type":"text","text":"x","signature":"abc"}]}"#,
            "response schema refused: unclassified field at content/*",
        ),
        (
            "gemini",
            r#"{"usageMetadata":{"totalTokenCount":"3"}}"#,
            "response schema refused: wrong field type at usageMetadata/totalTokenCount",
        ),
        (
            "gemini",
            r#"{"candidates":[{"content":{"parts":[{"text":"a","functionCall":{"name":"f","args":{}}}]}}]}"#,
            "response schema refused: ambiguous part at candidates/*/content/parts/*",
        ),
        (
            "kimi",
            r#"{"usage":{"prompt_tokens":1.5}}"#,
            "response schema refused: wrong field type at usage/prompt_tokens",
        ),
        (
            "kimi",
            r#"{"choices":[{"message":{"role":"assistant","unlisted":1}}]}"#,
            "response schema refused: unclassified field at choices/*/message",
        ),
    ];
    for (vendor, reply, expected) in responses {
        let message = response_refusal(vendor, reply);
        assert_eq!(message, expected, "{vendor}: {reply}");
        assert!(!message.contains("zz_customer"));
    }

    let schema = |parameters: serde_json::Value| {
        let mut request = minimal_request("openai");
        request.body["tools"] = json!([{"type":"function","name":"f","parameters":parameters}]);
        plan_refusal(request)
    };
    assert_eq!(
        schema(
            json!({"type":"object","properties":{"a":{"type":"string","enum":["x","y"],"description":"d"}},"required":["a"]})
        ),
        None,
        "a plain tool schema must be accepted"
    );
    for key in ["default", "examples", "const"] {
        assert_eq!(
            schema(json!({"type":"object","properties":{"a":{"type":"string", key: "x"}}})),
            Some("request schema refused: unclassified tool schema value at tools/*/parameters"),
            "{key}"
        );
    }
    assert_eq!(
        schema(json!({"type":"string","enum":[{"a":1}]})),
        Some("request schema refused: invalid tool schema field type at tools/*/parameters")
    );

    let with = |vendor: &str, key: &str, value: serde_json::Value| {
        let mut request = minimal_request(vendor);
        request.body[key] = value;
        plan_refusal(request)
    };
    assert_eq!(
        with("openai", "metadata", json!({})),
        Some("request schema refused: unclassified field at (top level)")
    );
    assert_eq!(
        with(
            "openai",
            "input",
            json!([{"type":"function_call_output","call_id":"c","output":"o","arguments":"{}"}])
        ),
        Some("request schema refused: unclassified field at input/*")
    );
    assert_eq!(
        with(
            "openai",
            "input",
            json!([{"role":"user","content":"x","encrypted_content":"abc"}])
        ),
        Some("request schema refused: unclassified field at input/*")
    );
    assert_eq!(
        with(
            "kimi",
            "messages",
            json!([{"role":"user","content":"x","tool_calls":[]}])
        ),
        Some("request schema refused: unclassified field at messages/*")
    );
    assert_eq!(
        with(
            "kimi",
            "messages",
            json!([{"role":"developer","content":"x"}])
        ),
        Some("request schema refused: unclassified object at messages/*")
    );
    assert_eq!(
        with(
            "gemini",
            "contents",
            json!([{"role":"user","parts":[{"text":"x","functionResponse":{"name":"f","id":"c","response":{}}}]}])
        ),
        Some("request schema refused: ambiguous part at contents/*/parts/*")
    );
}

#[test]
fn artifact_policy_refuses_under_schema_legal_parents() {
    let blob = "A".repeat(9000);
    let long_text = "A".repeat(200);
    let refused = [
        ("openai", format!(r#"{{"output":[{{"type":"reasoning","encrypted_content":"not an artifact!"}}]}}"#)),
        ("openai", r#"{"output":[{"type":"reasoning","encrypted_content":""}]}"#.to_owned()),
        ("openai", format!(r#"{{"output":[{{"type":"reasoning","encrypted_content":"{blob}"}}]}}"#)),
        ("openai", format!(r#"{{"output":[{{"type":"message","role":"assistant","content":[{{"type":"output_text","text":"{long_text}"}}]}}]}}"#)),
        ("anthropic", r#"{"content":[{"type":"thinking","thinking":"","signature":"has spaces"}]}"#.to_owned()),
        ("anthropic", r#"{"content":[{"type":"redacted_thinking","data":"has spaces"}]}"#.to_owned()),
        ("gemini", r#"{"candidates":[{"content":{"parts":[{"text":"a","thoughtSignature":"has spaces"}]}}]}"#.to_owned()),
        ("kimi", format!(r#"{{"choices":[{{"message":{{"role":"assistant","reasoning_content":"{long_text}"}}}}]}}"#)),
    ];
    for (vendor, reply) in &refused {
        assert_eq!(
            response_refusal(vendor, reply),
            "unknown opaque content",
            "{vendor}: {reply:.80}"
        );
    }
    let profile = all_vendor_profile();
    for (vendor, reply) in [
        (
            "openai",
            r#"{"output":[{"type":"reasoning","encrypted_content":"artifact"}]}"#,
        ),
        (
            "anthropic",
            r#"{"content":[{"type":"thinking","thinking":"","signature":"artifact"}]}"#,
        ),
        (
            "kimi",
            r#"{"choices":[{"message":{"role":"assistant","reasoning_content":null}}]}"#,
        ),
    ] {
        record(
            &plan_run(&profile),
            &[minimal_request(vendor)],
            &mut Scripted::new(&[], &[reply]),
        )
        .unwrap_or_else(|error| panic!("{vendor}: control refused: {error}"));
    }
}

#[test]
fn approved_arguments_face_the_full_privacy_gate() {
    let profile = all_vendor_profile();
    let private = [
        json!({"account_id":"x"}),
        json!({"cookie":"session=private"}),
        json!({"projectId":"p-123"}),
        json!({"note":"Bearer abcDEF1234567890"}),
        json!({"note":"sk-ant-api03-abcdefghijkl"}),
        json!({"note":"AIzaSyA-abcdefghijklmnopqrstu"}),
        json!({"note":"eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcdefghij"}),
        json!({"note":"c2stYWJjZGVmZ2hpamtsbW5vcA=="}),
        json!({"note":"736b2d6162636465666768696a6b6c6d6e6f70"}),
        json!({"note":"%73%6b%2d%61%62%63%64%65%66%67%68%69%6a%6b%6c%6d%6e%6f%70"}),
        json!({"note":"//9wcml2YXRlLXRlc3QtdmFsdWX/"}),
    ];
    for entry in private {
        let mut request = minimal_request("openai");
        request.approved_tool_arguments = vec![json!({"city":"Paris"}), entry.clone()];
        assert_eq!(
            plan_refusal(request),
            Some("private approved tool input"),
            "{entry}"
        );
    }

    // The refusal precedes the printed plan digest.
    let root = tempfile::tempdir().unwrap();
    let plan_path = root.path().join("plan.json");
    let profile_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/vendor-capture-test-prices.toml");
    let mut request = minimal_request("openai");
    request.model = "model".into();
    request.approved_tool_arguments = vec![json!({"cookie":"session=private"})];
    let plan = CapturePlan {
        scenario: "offline".into(),
        recorder: "operator".into(),
        calls: vec![request],
    };
    std::fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    std::env::set_var("MAOS_CAPTURE_PRIVACY_TEST_ONLY", "harmless-test-value");
    let mut sink = Vec::new();
    let result = capture_with_sink(
        CaptureOptions {
            plan: &plan_path,
            profile: &profile_path,
            key_env: "MAOS_CAPTURE_PRIVACY_TEST_ONLY",
            cap_usd: "1",
            confirm_prices: true,
            dry_run: true,
            authorize_live_spend: None,
            output: None,
        },
        &mut FakeTransport(0, false),
        &mut sink,
    );
    assert_eq!(result.err(), Some("private approved tool input"));
    assert!(!String::from_utf8_lossy(&sink).contains("plan_digest"));
    std::env::remove_var("MAOS_CAPTURE_PRIVACY_TEST_ONLY");

    // A later leg's approval is compared with the headers of the earlier legs before dispatch.
    let first = minimal_request("openai");
    let mut second = minimal_request("openai");
    second.approved_tool_arguments = vec![json!({"note":"Zq7mN4pL9x2"})];
    let mut transport = Scripted::new(
        &[("x-edge-node", "Zq7mN4pL9x2")],
        &[r#"{"id":"resp-1","output":[]}"#],
    );
    assert_eq!(
        record(&plan_run(&profile), &[first, second], &mut transport).err(),
        Some("private approved tool input")
    );
    assert_eq!(transport.calls, 1, "the second leg must not be dispatched");

    // An approval echoed by the final response's own header is refused before sealing.
    let mut only = minimal_request("openai");
    only.approved_tool_arguments = vec![json!({"note":"Zq7mN4pL9x2"})];
    assert_eq!(
        record(
            &plan_run(&profile),
            &[only],
            &mut Scripted::new(
                &[("x-edge-node", "Zq7mN4pL9x2")],
                &[r#"{"id":"resp-1","output":[]}"#]
            )
        )
        .err(),
        Some("private material in retained fields")
    );

    // Verification repeats the gate on a resealed candidate, in approvals and in bodies.
    let mut resealed = sample();
    resealed.legs[0].approved_tool_arguments = vec![json!({"note":"c2stYWJjZGVmZ2hpamtsbW5vcA=="})];
    let anchor = resealed.seal().unwrap();
    assert_eq!(resealed.verify(&anchor), Err("private approved tool input"));
    let mut resealed = sample();
    resealed.legs[0].approved_tool_arguments = vec![json!({"city":"Paris"})];
    let anchor = resealed.seal().unwrap();
    assert_eq!(resealed.verify(&anchor).unwrap(), "unreviewed");
    let mut resealed = sample();
    for leg in &mut resealed.legs {
        leg.request["input"] = json!("c2stYWJjZGVmZ2hpamtsbW5vcA==");
        leg.request_raw = leg.request.to_string();
    }
    let anchor = resealed.seal().unwrap();
    assert_eq!(
        resealed.verify(&anchor),
        Err("private material in capture leg")
    );
    let path = root.path().join("resealed.json");
    std::fs::write(&path, serde_json::to_vec(&resealed).unwrap()).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["check-vendor-capture", "--fixture"])
        .arg(&path)
        .args(["--anchor", &anchor])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).trim_end(),
        "private material in capture leg"
    );
}

#[test]
fn unlisted_header_values_are_compared_in_full_against_every_retained_field() {
    let profile = all_vendor_profile();
    let headers: &[(&str, &str)] = &[("x-edge-node", "Zq7mN4pL9x2")];
    let text = |text: &str| {
        format!(
            r#"{{"output":[{{"type":"message","role":"assistant","content":[{{"type":"output_text","text":"{text}"}}]}}]}}"#
        )
    };
    let artifact = |value: &str| {
        format!(r#"{{"output":[{{"type":"reasoning","encrypted_content":"{value}"}}]}}"#)
    };
    let leaks = [
        r#"{"id":"Zq7mN4pL9x2"}"#.to_owned(),
        text("the node is Zq7mN4pL9x2 today"),
        artifact("WnE3bU40cEw5eDL/"),
        artifact("/1pxN21ONHBMOXgy/w=="),
        artifact("//9acTdtTjRwTDl4Mv8="),
        artifact("5a71376d4e34704c397832ff"),
        text("%5a%71%37%6d%4e%34%70%4c%39%78%32"),
    ];
    for leak in &leaks {
        let result = record(
            &plan_run(&profile),
            &[minimal_request("openai")],
            &mut Scripted::new(headers, &[leak.as_str()]),
        );
        assert_eq!(
            result.err(),
            Some("private material in retained fields"),
            "{leak}"
        );
    }
    let id_leak = record(
        &plan_run(&profile),
        &[minimal_request("openai")],
        &mut Scripted::new(
            &[
                ("x-edge-node", "Zq7mN4pL9x2"),
                ("x-request-id", "req-Zq7mN4pL9x2"),
            ],
            &[r#"{"id":"resp-1","output":[]}"#],
        ),
    );
    assert_eq!(id_leak.err(), Some("private material in retained fields"));

    // Allow-listed names and short numeric values never refuse, even when echoed in prose.
    let echoed = text("envoy served application/json after 59 requests on Sat, 19 Dec 2026");
    let (capture, anchor) = record(
        &plan_run(&profile),
        &[minimal_request("openai")],
        &mut Scripted::new(
            &[
                ("x-edge-node", "Zq7mN4pL9x2"),
                ("server", "envoy"),
                ("content-type", "application/json"),
                ("date", "Sat, 19 Dec 2026 00:00:00 GMT"),
                ("x-ratelimit-remaining-requests", "59"),
            ],
            &[echoed.as_str()],
        ),
    )
    .expect("safe header values must not refuse");
    assert_eq!(capture.verify(&anchor).unwrap(), "unreviewed");
    assert!(!serde_json::to_string(&capture)
        .unwrap()
        .contains("Zq7mN4pL9x2"));
}

#[test]
fn decoding_that_does_not_settle_refuses() {
    let profile = all_vendor_profile();
    let nested = |levels: usize| {
        let mut text = "hello".to_owned();
        for _ in 0..levels {
            text = text.replace('%', "%25");
            text = format!("%68{text}");
        }
        format!(
            r#"{{"output":[{{"type":"message","role":"assistant","content":[{{"type":"output_text","text":"{text}"}}]}}]}}"#
        )
    };
    for (levels, accepted) in [(1, true), (2, true), (8, false)] {
        let reply = nested(levels);
        let result = record(
            &plan_run(&profile),
            &[minimal_request("openai")],
            &mut Scripted::new(&[], &[reply.as_str()]),
        );
        match (accepted, result) {
            (true, Ok(_)) => {}
            (false, Err(error)) => assert_eq!(error, "private material in retained fields"),
            (accepted, other) => panic!(
                "levels {levels}: accepted={accepted} got ok={}",
                other.is_ok()
            ),
        }
    }
}

fn offline_candidate(root: &std::path::Path, key_name: &str) -> std::path::PathBuf {
    let plan_path = root.join("plan.json");
    let candidate = root.join("candidate.json");
    let profile = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/vendor-capture-test-prices.toml");
    let request = Request {
        vendor: "openai".into(),
        endpoint: "https://api.openai.com/v1/responses".into(),
        model: "model".into(),
        api_version: None,
        input_tokens_bound: 1000,
        output_tokens_bound: 10,
        charges: vec![],
        approved_tool_arguments: vec![json!({})],
        body: json!({"model":"model","max_output_tokens":10,"store":false}),
    };
    let plan = CapturePlan {
        scenario: "offline".into(),
        recorder: "operator".into(),
        calls: vec![request.clone(), request],
    };
    std::fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    std::env::set_var(key_name, "harmless-test-value");
    let authorization = plan_digest(
        &plan,
        &[1, 1],
        1_000_000_000,
        &std::fs::read(&profile).unwrap(),
    )
    .unwrap();
    capture_with_sink(
        CaptureOptions {
            plan: &plan_path,
            profile: &profile,
            key_env: key_name,
            cap_usd: "1",
            confirm_prices: true,
            dry_run: false,
            authorize_live_spend: Some(&authorization),
            output: Some(&candidate),
        },
        &mut FakeTransport(0, false),
        &mut Vec::new(),
    )
    .unwrap();
    candidate
}

/// The child process runs with umask 0, so only the creation mode can keep the file private.
#[test]
fn private_outputs_depend_on_creation_mode_alone() {
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = std::env::var_os("MAOS_UMASK_CHILD_DIR") {
        offline_candidate(std::path::Path::new(&dir), "MAOS_CAPTURE_UMASK_TEST_ONLY");
        return;
    }
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let output = std::process::Command::new("/bin/sh")
        .args(["-c", r#"umask 0; exec "$0" "$@""#])
        .arg(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "private_outputs_depend_on_creation_mode_alone",
            "--test-threads=1",
        ])
        .env("MAOS_UMASK_CHILD_DIR", root.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout.contains("1 passed"),
        "the child must actually run: {stdout}"
    );
    let mode = std::fs::metadata(root.path().join("candidate.json"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn duplicate_keys_are_refused_at_the_fixture_and_at_the_recorder() {
    let root = tempfile::tempdir().unwrap();
    let mut capture = sample();
    let anchor = capture.seal().unwrap();
    let text = serde_json::to_string(&capture).unwrap();
    let path = root.path().join("fixture.json");
    std::fs::write(&path, &text).unwrap();
    assert_eq!(check(&path, &anchor, None).unwrap(), "unreviewed");
    // Identical duplicate values leave the parsed fixture, and so every digest, unchanged: only a
    // whole-fixture duplicate check can refuse it.
    let duplicated = text.replacen("},\"response\":", ",\"model\":\"model\"},\"response\":", 1);
    assert_ne!(duplicated, text);
    let parsed: Capture = serde_json::from_str(&duplicated).unwrap();
    assert_eq!(parsed.verify(&anchor).unwrap(), "unreviewed");
    std::fs::write(&path, &duplicated).unwrap();
    assert_eq!(
        check(&path, &anchor, None).err(),
        Some("invalid or ambiguous JSON")
    );

    let profile = all_vendor_profile();
    let accepted = record(
        &plan_run(&profile),
        &[minimal_request("openai")],
        &mut Scripted::new(&[], &[r#"{"id":"resp-1","output":[]}"#]),
    );
    assert!(accepted.is_ok());
    let mut transport = Scripted::new(&[], &[r#"{"id":"resp-1","id":"resp-1","output":[]}"#]);
    assert_eq!(
        record(
            &plan_run(&profile),
            &[minimal_request("openai")],
            &mut transport
        )
        .err(),
        Some("invalid or ambiguous JSON")
    );
}

fn message_reply(text: &str) -> String {
    format!(
        r#"{{"output":[{{"type":"message","role":"assistant","content":[{{"type":"output_text","text":"{text}"}}]}}]}}"#
    )
}

#[test]
fn nested_json_and_password_like_approvals_are_refused() {
    let profile = all_vendor_profile();
    let mut cases = vec![json!({"note":"{\"account_id\":\"48291\"}"})];
    for name in [
        "password",
        "passwd",
        "Password",
        "pass_word_x",
        "secret",
        "client-secret",
        "token",
        "access-token",
        "api_key",
        "apiKey",
        "api key",
        "API-KEY",
        "authorization",
        "Cookie",
        "set cookie",
    ] {
        if name != "pass_word_x" {
            cases.push(json!({ name: "violet meadow lantern" }));
        }
    }
    for entry in cases {
        let mut request = minimal_request("openai");
        request.approved_tool_arguments = vec![json!({"city":"Paris"}), entry.clone()];
        assert_eq!(
            plan_refusal(request),
            Some("private approved tool input"),
            "{entry}"
        );
    }
    let mut benign = minimal_request("openai");
    benign.approved_tool_arguments =
        vec![json!({"city":"Paris","max_tokens":5,"note":"{\"city\":\"Rome\"}"})];
    assert_eq!(plan_refusal(benign), None);
    let _ = &profile;
    for entry in [
        json!({"password":"violet meadow lantern"}),
        json!({"note":"{\"account_id\":\"48291\"}"}),
    ] {
        let mut resealed = sample();
        resealed.legs[0].approved_tool_arguments = vec![entry];
        let anchor = resealed.seal().unwrap();
        assert_eq!(resealed.verify(&anchor), Err("private approved tool input"));
    }
}

#[test]
fn numeric_header_exemption_is_by_known_name() {
    let profile = all_vendor_profile();
    let body = message_reply("count 48291 here");
    let (capture, anchor) = record(
        &plan_run(&profile),
        &[minimal_request("openai")],
        &mut Scripted::new(
            &[("x-ratelimit-remaining-requests", "48291")],
            &[body.as_str()],
        ),
    )
    .expect("a rate-limit count is not an identifier");
    assert_eq!(capture.verify(&anchor).unwrap(), "unreviewed");
    for name in [
        "x-ratelimit-account-id",
        "x-ratelimit-limit-user-id",
        "ratelimit-org",
    ] {
        for value in ["48291", "48291357"] {
            let result = record(
                &plan_run(&profile),
                &[minimal_request("openai")],
                &mut Scripted::new(
                    &[(name, value), ("x-request-id", &format!("req-{value}"))],
                    &[r#"{"id":"resp-1","output":[]}"#],
                ),
            );
            assert_eq!(
                result.err(),
                Some("private material in retained fields"),
                "{name}"
            );
        }
    }
    let result = record(
        &plan_run(&profile),
        &[minimal_request("openai")],
        &mut Scripted::new(
            &[("x-principal", "48291"), ("x-request-id", "req-48291")],
            &[r#"{"id":"resp-1","output":[]}"#],
        ),
    );
    assert_eq!(result.err(), Some("private material in retained fields"));
    let result = record(
        &plan_run(&profile),
        &[minimal_request("openai")],
        &mut Scripted::new(&[("x-principal", "48291")], &[body.as_str()]),
    );
    assert_eq!(result.err(), Some("private material in retained fields"));
}

#[test]
fn labelled_account_numbers_in_text_refuse_the_candidate() {
    for label in [
        "Account ID: 47110382",
        "account_id: 47110382",
        "ACCOUNT-ID=47110382",
        "AccountId: 47110382",
        "account  id : 47110382",
        "Org Number: 47110382",
        "orgid=47110382",
        "Project\\tID: 47110382",
        "User ID: 47110382",
        "organization-number: 47110382",
    ] {
        let reply = message_reply(&format!("Your {label} is active"));
        assert_eq!(
            response_refusal("openai", &reply),
            "private data would alter replay artifact",
            "{label}"
        );
    }
    let profile = all_vendor_profile();
    for text in [
        "the user id is helpful",
        "User: hello",
        "account balance is fine",
    ] {
        let reply = message_reply(text);
        record(
            &plan_run(&profile),
            &[minimal_request("openai")],
            &mut Scripted::new(&[], &[reply.as_str()]),
        )
        .unwrap_or_else(|error| panic!("{text}: {error}"));
    }
}

#[test]
fn sensitive_approval_paths_never_reach_a_golden() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut candidate = sample();
    let anchor = candidate.seal().unwrap();
    let candidate_path = root.path().join("candidate.json");
    std::fs::write(&candidate_path, serde_json::to_vec(&candidate).unwrap()).unwrap();
    let approval = Approval {
        candidate_digest: anchor.clone(),
        recorder: "operator".into(),
        approver: "reviewer".into(),
        review_date: chrono::Utc::now().date_naive().to_string(),
        origin_accepted: true,
        privacy_accepted: true,
    };
    let commit = "1".repeat(40);
    for (path, ok) in [
        ("approvals/org-12345678/review.json", false),
        ("approvals/acct_99887766/review.json", false),
        ("approvals/Account ID: 4711/review.json", false),
        ("approvals/review.json", true),
    ] {
        let store = FakeApprovalStore {
            path: path.into(),
            commit: commit.clone(),
            bytes: serde_json::to_vec(&approval).unwrap(),
        };
        let output = root.path().join(format!("golden-{ok}-{}.json", path.len()));
        let result = promote_with_store(
            &candidate_path,
            &output,
            &anchor,
            std::path::Path::new(path),
            &commit,
            &store,
        );
        assert_eq!(result.is_ok(), ok, "{path}: {result:?}");
        assert_eq!(output.exists(), ok, "{path}");
        if !ok {
            assert_eq!(result.err(), Some("sensitive approval path"));
        }
    }
}
