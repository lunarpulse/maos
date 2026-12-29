//! Story 39.3 — `maos a2a card-floor show|reset <peer>`: read or clear the stored floor of one outbound peer's
//! Agent Card. `reset` journals `a2a.card_floor` before it removes the file; the Host reads the file on every fetch,
//! so no restart is needed.

const USAGE: &str = "usage: maos a2a card-floor show|reset <peer>";

/// Run the verb; the process exit code (0 done, 1 refused or failed, 2 usage).
#[must_use]
pub fn run_main(args: &[String]) -> i32 {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (action, peer) = match words.as_slice() {
        ["card-floor", action @ ("show" | "reset"), peer] if valid_peer(peer) => (*action, *peer),
        _ => {
            eprintln!("{USAGE}");
            return 2;
        }
    };
    match run(action, peer) {
        Ok(line) => {
            println!("{line}");
            0
        }
        Err(error) => {
            eprintln!("maos: a2a card-floor {action}: {error}");
            1
        }
    }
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
