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

#[test]
fn checked_in_synthetic_shapes_reach_verification_without_promotion() {
    let cases = [
        ("openai", "gpt-6-sol", "https://api.openai.com/v1/responses",
         include_str!("../../crates/maos-providers/tests/fixtures/continuation/openai/first_request_body.json"),
         include_str!("../../crates/maos-providers/tests/fixtures/continuation/openai/first_reply.json")),
        ("anthropic", "claude-haiku-5-5", "https://api.anthropic.com/v1/messages",
         include_str!("../../crates/maos-providers/tests/fixtures/continuation/first_request_body.json"),
         include_str!("../../crates/maos-providers/tests/fixtures/continuation/first_reply.json")),
        ("kimi", "kimi-k3.1-pro", "https://api.moonshot.ai/v1/chat/completions",
         include_str!("../../crates/maos-providers/tests/fixtures/continuation/kimi/first_request_body.json"),
         include_str!("../../crates/maos-providers/tests/fixtures/continuation/kimi/first_reply.json")),
        ("gemini", "gemini-3.5-flash-lite", "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.5-flash-lite:generateContent",
         include_str!("../../crates/maos-providers/tests/fixtures/continuation/gemini/first_request_body.json"),
         include_str!("../../crates/maos-providers/tests/fixtures/continuation/gemini/first_reply.json")),
    ];
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
    for (vendor, model, endpoint, request_json, reply_json) in cases {
        let profile = Profile {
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
        };
        let request = Request {
            vendor: vendor.into(),
            endpoint: endpoint.into(),
            model: model.into(),
            api_version: (vendor == "anthropic").then(|| "2026-10-21".into()),
            input_tokens_bound: 10000,
            output_tokens_bound: 1024,
            charges: vec![],
            approved_tool_arguments: vec![
                json!({"start":"2026-12-19T00:00:00Z","end":"2026-12-20T00:00:00Z"}),
            ],
            body: serde_json::from_str(request_json).unwrap(),
        };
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
        let mut transport = VendorFake {
            vendor,
            response: reply_json,
            calls: 0,
        };
        assert_eq!(
            record(&run, &[request], &mut transport).err(),
            Some("candidate is not eligible for capture"),
            "{vendor}"
        );
        assert_eq!(transport.calls, 1);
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
    for pair in requests[..2].chunks_exact(2) {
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
