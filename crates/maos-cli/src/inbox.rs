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

/// A printable cell: control characters become `?` (a selector is data, never an instruction).
fn cell(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

/// Validate a snapshot STRICTLY and render it. `Err` for any shape violation: a malformed or
/// unknown-class snapshot is never a successful empty one, and its content is never echoed.
///
/// # Errors
/// A fixed message.
pub fn render(body: &serde_json::Value) -> Result<(String, bool), &'static str> {
    const BAD: &str = "the snapshot is malformed";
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
        states.push(format!("{class}={}", cell(state)));
    }
    if sources.len() != CLASSES.len()
        || complete != sources.values().all(|v| v.as_str() == Some("ok"))
    {
        return Err(BAD);
    }
    let mut out = format!("inbox: {count} item(s); sources: {}\n", states.join(" "));
    for item in items {
        let item = item.as_object().ok_or(BAD)?;
        let class = item.get("class").and_then(|v| v.as_str()).ok_or(BAD)?;
        if !CLASSES.contains(&class) {
            return Err(BAD);
        }
        let selector = item
            .get("selector")
            .and_then(|v| v.as_object())
            .ok_or(BAD)?;
        let verbs = item.get("verbs").and_then(|v| v.as_array()).ok_or(BAD)?;
        let mut fields = Vec::new();
        for (key, value) in selector {
            fields.push(format!(
                "{}={}",
                cell(key),
                cell(value.as_str().ok_or(BAD)?)
            ));
        }
        let mut forms = Vec::new();
        for verb in verbs {
            let name = verb.get("verb").and_then(|v| v.as_str()).ok_or(BAD)?;
            let args = verb.get("args").and_then(|v| v.as_array()).ok_or(BAD)?;
            let args: Result<Vec<&str>, _> = args.iter().map(|a| a.as_str().ok_or(BAD)).collect();
            forms.push(format!("{}({})", cell(name), cell(&args?.join(","))));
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

/// Print one snapshot. `Ok(complete)` when it parsed; `Err(code)` when the loop must stop.
fn show(verb: &str, response: door_client::Response) -> Result<bool, ExitCode> {
    if response.status != 200 {
        return Err(door_client::map_response(verb, response));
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
            eprintln!("maosctl: {verb} — {reason}");
            Err(ExitCode::FAILURE)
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
            Err(error) => Err(door_client::map_error(verb, error)),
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
