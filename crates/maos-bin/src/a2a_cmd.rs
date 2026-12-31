//! `maos a2a`. Story 39.4 — `card-key stage|promote|abandon`: the staged rotation of this Host's card key.
//! Story 39.3 — `card-floor show|reset <peer>`: read or clear the stored floor of one outbound peer's Agent Card. `reset` journals `a2a.card_floor` before it removes the file; the Host reads the file on every fetch,
//! so no restart is needed.

const USAGE: &str =
    "usage: maos a2a card-floor show|reset <peer> | maos a2a card-key stage|promote|abandon";

/// Run the verb; the process exit code (0 done, 1 refused or failed, 2 usage).
#[must_use]
pub fn run_main(args: &[String]) -> i32 {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    if let ["card-key", action @ ("stage" | "promote" | "abandon")] = words.as_slice() {
        return report("card-key", action, key(action));
    }
    let (action, peer) = match words.as_slice() {
        ["card-floor", action @ ("show" | "reset"), peer] if valid_peer(peer) => (*action, *peer),
        _ => {
            eprintln!("{USAGE}");
            return 2;
        }
    };
    report("card-floor", action, run(action, peer))
}

fn report(noun: &str, action: &str, outcome: Result<String, String>) -> i32 {
    match outcome {
        Ok(line) => {
            println!("{line}");
            0
        }
        Err(error) => {
            eprintln!("maos: a2a {noun} {action}: {error}");
            1
        }
    }
}

#[cfg(feature = "online-adapters")]
fn key(action: &str) -> Result<String, String> {
    use crate::a2a_card_issue::{abandon, promote, stage};
    let dir = maos_domain::data_root::resolve("a2a");
    match action {
        "stage" => stage(&dir).map(|kid| format!("staged {kid}; it signs from the next start")),
        "promote" => promote(&dir).map(|kid| format!("{kid} is the card key from the next start")),
        _ => abandon(&dir).map(|()| "the staged key is removed".to_owned()),
    }
}

#[cfg(not(feature = "online-adapters"))]
fn key(_: &str) -> Result<String, String> {
    Err("this build has no A2A listener".to_owned())
}

fn valid_peer(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

#[cfg(feature = "online-adapters")]
fn run(action: &str, peer: &str) -> Result<String, String> {
    use crate::a2a_card::Floors;

    let floors = Floors::new(maos_domain::data_root::resolve("a2a").join("card-floor"));
    let stored = floors.read(peer);
    if action == "show" {
        return match stored? {
            None => Ok(format!("no card floor for {peer}")),
            Some(floor) => serde_json::to_string(&floor).map_err(|error| error.to_string()),
        };
    }
    // An unreadable floor is what `reset` recovers from.
    let floor = match stored {
        Ok(None) => return Ok(format!("no card floor for {peer}")),
        Ok(floor) => floor,
        Err(_) => None,
    };
    let path = maos_audit::default_transparency_log_path();
    if !path.is_file() {
        return Err(format!("no Transparency Log at {}", path.display()));
    }
    let log = maos_iac::adapter::transparency_log::TransparencyLogAdapter::open(&path, 1)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let row = serde_json::json!({
        "peer": peer,
        "action": "reset",
        "kid": floor.as_ref().map(|floor| floor.kid.as_str()),
        "epoch": floor.as_ref().and_then(|floor| floor.epoch),
    });
    log.try_append_telemetry_event("a2a.card_floor", None, row.to_string().as_bytes())
        .map_err(|error| format!("the reset could not be journaled, nothing changed: {error}"))?;
    floors.remove(peer).map_err(|error| error.to_string())?;
    Ok(format!("card floor of {peer} cleared"))
}

#[cfg(not(feature = "online-adapters"))]
fn run(_: &str, _: &str) -> Result<String, String> {
    Err("this build has no outbound A2A client".to_owned())
}
