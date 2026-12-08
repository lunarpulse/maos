//! Story 24.2 — `maosctl inbox [--watch]`: one authenticated read of the daemon's needs-you
//! snapshot (`GET /v1/inbox`), rendered as data. Reading never decides, consumes or retries
//! anything; `--watch` repeats the SAME read one second after each completed attempt, with a
//! fresh authenticated request each time, until interrupted or until the daemon refuses it.

use std::io::Write as _;
use std::process::ExitCode;
use std::time::Duration;

use crate::door_client::{self, DoorConfig, DoorError, DEFAULT_ROUTE_BUDGET};

const CLASSES: [&str; 5] = ["halt", "skill", "repin", "approval", "budget"];
/// The fixed gap after each completed poll (D-24-2-04 A).
pub const WATCH_INTERVAL: Duration = Duration::from_secs(1);
/// Exit code of an incomplete snapshot (a source was unavailable): temporary, retry.
pub const EXIT_INCOMPLETE: u8 = 75;

const BAD: &str = "the snapshot is malformed";

/// The closed set of source-state reason codes the door may emit.
const REASONS: [&str; 6] = [
    "not_installed",
    "unreadable",
    "incomplete_ownership",
    "migration_required",
    "discovery_failed",
    "degraded",
];

/// One class's exact schema: its selector keys (with a decimal-number flag) and its verb table
/// `(verb, args)`.
struct ClassSchema {
    selector: &'static [(&'static str, bool)],
    verbs: &'static [(&'static str, &'static [&'static str])],
}

fn schema(class: &str) -> Option<ClassSchema> {
    Some(match class {
        "halt" => ClassSchema {
            selector: &[("halt", false), ("spirit", false)],
            verbs: &[("resolve", &["resolution"])],
        },
        "skill" => ClassSchema {
            selector: &[("entry", false)],
            verbs: &[("approve", &[]), ("reject", &[])],
        },
        "repin" => ClassSchema {
            selector: &[("boot_nonce", true), ("peer", false)],
            verbs: &[("approve", &["boot_nonce"]), ("reject", &["boot_nonce"])],
        },
        "approval" => ClassSchema {
            selector: &[("approval", false)],
            verbs: &[("approve", &["intent"]), ("deny", &["intent"])],
        },
        "budget" => ClassSchema {
            selector: &[("halt", false), ("spirit", false), ("version", true)],
            verbs: &[("override", &["limit", "expected_version", "intent"])],
        },
        _ => return None,
    })
}

/// A selector value: 1..=256 bytes of identifier-safe ASCII (never free text or a control byte).
fn id_value(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 256
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:@#/+=-".contains(&b))
}

fn number_value(text: &str) -> bool {
    text.parse::<u64>().is_ok_and(|n| n.to_string() == text)
}

/// `ok` or `unavailable:<reason>` with a reason from the closed set.
fn source_state(text: &str) -> bool {
    text == "ok"
        || text
            .strip_prefix("unavailable:")
            .is_some_and(|reason| REASONS.contains(&reason))
}

/// Validate a snapshot STRICTLY and render it. `Err` for any shape violation: a malformed or
/// unknown-class snapshot is never a successful empty one, and its content is never echoed.
/// Every printed token is a member of a closed set or an identifier-safe value.
///
/// # Errors
/// A fixed message.
pub fn render(body: &serde_json::Value) -> Result<(String, bool), &'static str> {
    let object = body.as_object().ok_or(BAD)?;
    let complete = object
        .get("complete")
        .and_then(|v| v.as_bool())
        .ok_or(BAD)?;
    let count = object.get("count").and_then(|v| v.as_u64()).ok_or(BAD)?;
    let sources = object
        .get("sources")
        .and_then(|v| v.as_object())
        .ok_or(BAD)?;
    let items = object.get("items").and_then(|v| v.as_array()).ok_or(BAD)?;
    if count != items.len() as u64 {
        return Err(BAD);
    }
    let mut states = Vec::new();
    for class in CLASSES {
        let state = sources.get(class).and_then(|v| v.as_str()).ok_or(BAD)?;
        if !source_state(state) {
            return Err(BAD);
        }
        states.push(format!("{class}={state}"));
    }
    if sources.len() != CLASSES.len()
        || complete != sources.values().all(|v| v.as_str() == Some("ok"))
    {
        return Err(BAD);
    }
    let mut out = format!("inbox: {count} item(s); sources: {}\n", states.join(" "));
    for item in items {
        let item = item.as_object().ok_or(BAD)?;
        if item.len() != 3 {
            return Err(BAD);
        }
        let class = item.get("class").and_then(|v| v.as_str()).ok_or(BAD)?;
        let schema = schema(class).ok_or(BAD)?;
        let selector = item
            .get("selector")
            .and_then(|v| v.as_object())
            .ok_or(BAD)?;
        let verbs = item.get("verbs").and_then(|v| v.as_array()).ok_or(BAD)?;
        if selector.len() != schema.selector.len() || verbs.is_empty() {
            return Err(BAD);
        }
        let mut fields = Vec::new();
        for (key, number) in schema.selector {
            let value = selector.get(*key).and_then(|v| v.as_str()).ok_or(BAD)?;
            if !(if *number {
                number_value(value)
            } else {
                id_value(value)
            }) {
                return Err(BAD);
            }
            fields.push(format!("{key}={value}"));
        }
        let mut forms: Vec<String> = Vec::new();
        for verb in verbs {
            let verb = verb.as_object().ok_or(BAD)?;
            if verb.len() != 2 {
                return Err(BAD);
            }
            let name = verb.get("verb").and_then(|v| v.as_str()).ok_or(BAD)?;
            let args = verb.get("args").and_then(|v| v.as_array()).ok_or(BAD)?;
            let (name, expected) = schema
                .verbs
                .iter()
                .find(|(allowed, _)| *allowed == name)
                .ok_or(BAD)?;
            if args.len() != expected.len()
                || args
                    .iter()
                    .zip(expected.iter())
                    .any(|(got, want)| got.as_str() != Some(*want))
            {
                return Err(BAD);
            }
            let form = format!("{name}({})", expected.join(","));
            if forms.contains(&form) {
                return Err(BAD);
            }
            forms.push(form);
        }
        out.push_str(&format!(
            "{class}\t{}\t{}\n",
            fields.join(" "),
            forms.join(" ")
        ));
    }
    Ok((out, complete))
}

/// One poll: `Some(code)` stops the loop with that code.
pub fn watch_loop(mut poll: impl FnMut() -> Option<ExitCode>, mut wait: impl FnMut()) -> ExitCode {
    loop {
        if let Some(code) = poll() {
            return code;
        }
        wait();
    }
}

fn fetch(config: &DoorConfig) -> Result<door_client::Response, DoorError> {
    door_client::exchange(config, "GET", "/v1/inbox", None, DEFAULT_ROUTE_BUDGET)
}

/// A non-200 reply: the exit code and a FIXED diagnostic plus the numeric status (the body is
/// never echoed). The codes follow the door's table: 401/403/operator-typed 500/503 map as for
/// every verb.
#[must_use]
pub fn refusal_diagnostic(verb: &str, response: &door_client::Response) -> (u8, String) {
    let status = response.status;
    let operator = response.error_parts().0.starts_with("operator_");
    let (code, text) = match status {
        401 => (77, "the operator bearer was rejected"),
        403 => (
            if operator { 77 } else { 1 },
            "this operator is not permitted to read the inbox",
        ),
        500 if operator => (
            74,
            "the operator audit trail failed; do not assume a retry is safe",
        ),
        503 => (75, "the door cannot serve the inbox right now; retry"),
        _ => (1, "the door refused the inbox read"),
    };
    (code, format!("maosctl: {verb} — {text} (HTTP {status})"))
}

/// A transport failure whose detail is peer-controlled: a fixed diagnostic. `None` for the
/// locally-produced kinds, which keep the shared mapping.
#[must_use]
pub fn error_diagnostic(verb: &str, error: &DoorError) -> Option<(u8, String)> {
    matches!(error, DoorError::Unresponsive(_)).then(|| {
        (
            69,
            format!(
                "maosctl: {verb} — DoorUnresponsive: the door sent no well-formed HTTP response"
            ),
        )
    })
}

fn refusal(verb: &str, response: &door_client::Response) -> ExitCode {
    let (code, text) = refusal_diagnostic(verb, response);
    eprintln!("{text}");
    ExitCode::from(code)
}

/// Print one snapshot. `Ok(complete)` when it parsed; `Err(code)` when the loop must stop.
fn show(verb: &str, response: door_client::Response) -> Result<bool, ExitCode> {
    if response.status != 200 {
        return Err(refusal(verb, &response));
    }
    match render(&response.body_json()) {
        Ok((text, complete)) => {
            let mut stdout = std::io::stdout().lock();
            let _ = writeln!(stdout, "{text}");
            let _ = stdout.flush();
            if !complete {
                eprintln!("maosctl: {verb} — incomplete: at least one source is unavailable");
            }
            Ok(complete)
        }
        Err(reason) => {
            eprintln!("maosctl: {verb} — {reason}: the snapshot was not shown; retry");
            Err(ExitCode::from(EXIT_INCOMPLETE))
        }
    }
}

/// `maosctl inbox [--watch]`.
#[must_use]
pub fn dispatch(watch: bool) -> ExitCode {
    let verb = "inbox";
    let mut config = match door_client::resolve_door() {
        Ok(config) => config,
        Err(error) => return door_client::map_error(verb, error),
    };
    let mut attempt = |config: &mut DoorConfig| -> Result<bool, ExitCode> {
        match fetch(config) {
            Ok(response) => show(verb, response),
            Err(DoorError::ConnectRefused) => Err(door_client::door_class_connect_refused(
                verb,
                config.endpoint,
            )),
            Err(error) => Err(match error_diagnostic(verb, &error) {
                Some((code, text)) => {
                    eprintln!("{text}");
                    ExitCode::from(code)
                }
                None => door_client::map_error(verb, error),
            }),
        }
    };
    if !watch {
        return match attempt(&mut config) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(EXIT_INCOMPLETE),
            Err(code) => code,
        };
    }
    watch_loop(
        || attempt(&mut config).err(),
        || std::thread::sleep(WATCH_INTERVAL),
    )
}
