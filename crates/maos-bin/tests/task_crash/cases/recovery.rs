//! Story 43.8 — boot recovery on a real Host: a task killed at each boundary of its dispatch, inside recovery itself,
//! or left without a runner, gets the outcome the frozen case permits.
//!
//! What is read: the store's rows, `task show`, and the runner's delivery lines over every life of the Host.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use maos_eval::task_crash::kill::announce;
use maos_eval::task_crash::results::{CaseResult, Status};
use rusqlite::{Connection, OpenFlags};

use super::terminal::{mira_host, SEVERE_UNKNOWN};
use crate::graded::{
    acknowledged_id, expire_sealed_segments, finals, finish_ask, labelled, not_reached, Out,
};
use crate::host::{Cast, Host, ID, WAIT};

const INSTALLED: Cast = Cast {
    installed: true,
    native: false,
};

fn terminal(state: &str) -> bool {
    !matches!(state, "queued" | "running" | "")
}

fn state_of(host: &Host, id: &str) -> String {
    let (_, shown) = host.show(id);
    shown["state"].as_str().unwrap_or_default().to_owned()
}

fn wait_delivered(host: &Host, id: &str) -> bool {
    let until = Instant::now() + Duration::from_secs(20);
    while host.runner_deliveries(id) == 0 {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn result_of(
    out: &Out,
    case: &str,
    host: &Host,
    point: &str,
    labels: &[(&str, &str)],
    acknowledged: &BTreeSet<String>,
    at_kill: &BTreeSet<String>,
    observed: Vec<String>,
    note: String,
) -> CaseResult {
    let (ids, mut ledger, tasks) = finals(host, "t1", acknowledged);
    let label = |id: &str| {
        labels
            .iter()
            .find(|(known, _)| *known == id)
            .map_or("t1", |(_, label)| *label)
            .to_owned()
    };
    for entry in &mut ledger {
        entry.label = label(&entry.id);
    }
    let mut ledger_at_kill = labelled(at_kill, "t1");
    for entry in &mut ledger_at_kill {
        entry.label = label(&entry.id);
    }
    CaseResult {
        id: case.to_owned(),
        status: Status::Reached,
        trigger: Some(announce(point)),
        preparation_ids: Vec::new(),
        ledger,
        ledger_at_kill: Some(ledger_at_kill),
        evidence: out.standard_evidence(&case.replace('/', "-"), host, at_kill, &ids),
        tasks,
        observed,
        not_measured: Vec::new(),
        rows_at_kill: Vec::new(),
        note: Some(note),
    }
}

/// What the Host answered for one task just before it was killed.
struct Killed {
    host: Host,
    id: String,
    live: String,
    delivered: u32,
    at_kill: BTreeSet<String>,
}

/// One task asked of `spirit`, the Host stopped at `point` and killed there; `delivered` waits for the runner to have
/// taken the frame first. The Host is left dead.
fn killed_at(
    case: &str,
    point: &str,
    mut host: Host,
    spirit: &str,
    text: &str,
    delivered: bool,
) -> Result<Killed, CaseResult> {
    let trigger = announce(point);
    host.boot_armed(Some(point), true);
    let asked = host.ask_when_directable(&[spirit, text, "--key", "recovery"]);
    let Some(id) = acknowledged_id(&asked) else {
        let why = format!(
            "the ask was not acknowledged: {}",
            crate::host::text(&asked)
        );
        return Err(not_reached(case, &trigger, why));
    };
    if !host.wait_announce(point, Duration::from_secs(60)) {
        return Err(not_reached(
            case,
            &trigger,
            "the point never came".to_owned(),
        ));
    }
    if delivered && !wait_delivered(&host, &id) {
        return Err(not_reached(
            case,
            &trigger,
            "no delivery was seen".to_owned(),
        ));
    }
    let live = state_of(&host, &id);
    let delivered = host.runner_deliveries(&id);
    if let Err(error) = host.kill_at_point(point) {
        return Err(not_reached(
            case,
            &trigger,
            format!("the kill failed: {error}"),
        ));
    }
    let at_kill = host.store_ledger();
    Ok(Killed {
        host,
        id,
        live,
        delivered,
        at_kill,
    })
}

/// The shape K08, K10, K11, K12 and K13 share: kill, restart, read.
fn kill_restart(
    out: &Out,
    case: &str,
    point: &str,
    killed: Result<Killed, CaseResult>,
    names: &[&str],
) -> CaseResult {
    let Killed {
        mut host,
        id,
        live,
        delivered,
        at_kill,
    } = match killed {
        Ok(killed) => killed,
        Err(unreached) => return unreached,
    };
    host.boot_armed(None, false);
    let after = host.finished(&id)["state"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    std::thread::sleep(Duration::from_secs(3));
    let mut observed = Vec::new();
    for name in names {
        let held = match *name {
            "no_redelivery_after_restart" => host.runner_deliveries(&id) == delivered,
            "no_caller_saw_terminal_answer_before_commit" => !terminal(&live),
            "never_reported_completed" => live != "completed" && after != "completed",
            _ => false,
        };
        if held {
            observed.push((*name).to_owned());
        }
    }
    let note = format!("live: {live}; after: {after}; deliveries at the kill: {delivered}");
    let result = result_of(
        out,
        case,
        &host,
        point,
        &[],
        &BTreeSet::from([id]),
        &at_kill,
        observed,
        note,
    );
    host.stop("-TERM");
    result
}

pub(crate) fn k08(out: &Out) -> CaseResult {
    const POINT: &str = "attempt.after_begin_commit";
    let killed = killed_at("K08", POINT, Host::new(INSTALLED), ID, "k08", false);
    kill_restart(out, "K08", POINT, killed, &[])
}

pub(crate) fn k10(out: &Out) -> CaseResult {
    const POINT: &str = "dispatch.after_marker";
    let killed = killed_at("K10", POINT, Host::new(INSTALLED), ID, "k10", false);
    kill_restart(out, "K10", POINT, killed, &["no_redelivery_after_restart"])
}

pub(crate) fn k11_installed(out: &Out) -> CaseResult {
    const CASE: &str = "K11/installed_unknown";
    const POINT: &str = "runner.mid_turn";
    let killed = killed_at(CASE, POINT, Host::new(INSTALLED), ID, "k11", true);
    kill_restart(out, CASE, POINT, killed, &["no_redelivery_after_restart"])
}

pub(crate) fn k12_unsafe(out: &Out) -> CaseResult {
    const CASE: &str = "K12/unsafe_class";
    const POINT: &str = "reply.after_reply_row";
    let killed = killed_at(CASE, POINT, Host::new(INSTALLED), ID, "k12", true);
    kill_restart(
        out,
        CASE,
        POINT,
        killed,
        &["no_caller_saw_terminal_answer_before_commit"],
    )
}

/// Mira's operator turn on a signal she halts on: the reply and the halt are in memory when the Host is killed.
pub(crate) fn k13(out: &Out) -> CaseResult {
    const POINT: &str = "terminal.before_commit";
    let killed = killed_at("K13", POINT, mira_host(), "mira", SEVERE_UNKNOWN, true);
    kill_restart(out, "K13", POINT, killed, &["never_reported_completed"])
}

/// The assignment row's segment is sealed and expired while the Host is dead: recovery reads the store only.
pub(crate) fn k33(out: &Out) -> CaseResult {
    const POINT: &str = "dispatch.after_marker_then_expiry";
    let trigger = announce(POINT);
    let Killed {
        mut host,
        id,
        delivered,
        at_kill,
        ..
    } = match killed_at("K33", POINT, Host::new(INSTALLED), ID, "k33", true) {
        Ok(killed) => killed,
        Err(unreached) => return unreached,
    };
    let keygen = host.ctl(&["audit", "keygen"]);
    if !keygen.status.success() {
        return not_reached("K33", &trigger, crate::host::text(&keygen));
    }
    let rotated = host.ctl(&["audit", "rotate"]);
    let expired = expire_sealed_segments(&host);
    let assigns = host.task_assigns(&id);
    host.boot_armed(None, true);
    let after = host.finished(&id);
    std::thread::sleep(Duration::from_secs(3));
    let mut observed = Vec::new();
    if host.runner_deliveries(&id) == delivered && !expired.is_empty() && assigns == 0 {
        observed.push("no_redelivery_after_restart".to_owned());
    }
    let note = format!(
        "rotation: {}; expired: {expired:?}; live assignment rows: {assigns}; after: {after}",
        String::from_utf8_lossy(&rotated.stdout).trim()
    );
    let result = result_of(
        out,
        "K33",
        &host,
        POINT,
        &[],
        &BTreeSet::from([id]),
        &at_kill,
        observed,
        note,
    );
    host.stop("-TERM");
    result
}

/// Three tasks: one dispatched and mid turn, two queued behind it. The restart is killed inside recovery, a second
/// restart finishes, a third changes nothing.
pub(crate) fn k18(out: &Out) -> CaseResult {
    const POINT: &str = "recovery.mid_pass";
    let trigger = announce(POINT);
    let mut host = Host::new(INSTALLED);
    host.boot_armed(Some("runner.mid_turn"), true);
    // Asked first, so it is the one the Spirit runs; the other two wait behind it.
    let t3 = host.ask(&["k18 t3"]);
    if !host.wait_announce("runner.mid_turn", Duration::from_secs(60))
        || !wait_delivered(&host, &t3)
    {
        return not_reached("K18", &trigger, "the first turn never started".to_owned());
    }
    let t1 = host.ask(&["k18 t1"]);
    let t2 = host.ask(&["k18 t2"]);
    if let Err(error) = host.kill_at_point("runner.mid_turn") {
        return not_reached("K18", &trigger, format!("the set-up kill failed: {error}"));
    }
    host.boot_armed(Some(POINT), false);
    if let Err(error) = host.kill_at_point(POINT) {
        return not_reached("K18", &trigger, format!("the point never came: {error}"));
    }
    let at_kill = host.store_ledger();

    let read = |host: &Host| {
        [&t1, &t2, &t3].map(|id| (host.finished(id).to_string(), host.runner_deliveries(id)))
    };
    host.boot_armed(None, true);
    let second = read(&host);
    host.stop("-TERM");
    host.boot_armed(None, true);
    std::thread::sleep(Duration::from_secs(3));
    let third = read(&host);
    let mut observed = Vec::new();
    if second == third {
        observed.push("second_pass_finishes_and_third_changes_nothing".to_owned());
    }
    let result = result_of(
        out,
        "K18",
        &host,
        POINT,
        &[
            (t1.as_str(), "t1"),
            (t2.as_str(), "t2"),
            (t3.as_str(), "t3"),
        ],
        &BTreeSet::from([t1.clone(), t2.clone(), t3.clone()]),
        &at_kill,
        observed,
        format!("second: {second:?}; third: {third:?}"),
    );
    host.stop("-TERM");
    result
}

/// Which Spirits a restart of K22 loads.
struct Recast {
    installed: bool,
    mira: bool,
}

fn recast(host: &mut Host, cast: &Recast) {
    host.set_cast(Cast {
        installed: cast.installed,
        native: false,
    });
    if cast.mira {
        let mut config = std::fs::read_to_string(&host.config).expect("the Host file");
        config.push_str(&format!(
            "\n[[host.spirits]]\nmanifest = '{}'\n",
            crate::support::root()
                .join("spirits/mira/manifest.toml")
                .display()
        ));
        std::fs::write(&host.config, config).expect("add mira to the cast");
    }
}

/// Killed before the task is queued, then restarted with a cast that has no runner for its target.
fn no_runner(
    out: &Out,
    variant: &str,
    mut host: Host,
    target: &str,
    restart: &Recast,
) -> CaseResult {
    const SETUP: &str = "accept.after_marker";
    let case = format!("K22/{variant}");
    let trigger = announce(SETUP);
    // The set-up point parks the ask itself, so a target that is still coming up is waited for first.
    host.boot_armed(Some(SETUP), true);
    if !host.wait_directable(target) {
        return not_reached(&case, &trigger, "the target never came up".to_owned());
    }
    let asking = host.ctl_start(&["ask", target, "k22", "--key", "k22"]);
    if let Err(error) = host.kill_at_point(SETUP) {
        let _ = finish_ask(asking, Duration::from_secs(5));
        return not_reached(
            &case,
            &trigger,
            format!("the set-up point never came: {error}"),
        );
    }
    let _ = finish_ask(asking, Duration::from_secs(10));
    let at_kill = host.store_ledger();
    let Some(id) = at_kill.iter().next().cloned() else {
        return not_reached(&case, &trigger, "no task was committed".to_owned());
    };

    recast(&mut host, restart);
    host.boot_armed(None, true);
    let until = Instant::now() + WAIT;
    while !terminal(&state_of(&host, &id)) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    // The retry under its key is what acknowledges the task to its caller.
    let retry = host.ctl(&["ask", target, "k22", "--key", "k22"]);
    let acknowledged: BTreeSet<String> = acknowledged_id(&retry).into_iter().collect();
    let state = state_of(&host, &id);
    let mut observed = Vec::new();
    if terminal(&state) {
        observed.push("no_task_left_non_terminal".to_owned());
    }
    // The frozen case is triggered by its set-up kill; the change of cast is the restart itself.
    let result = result_of(
        out,
        &case,
        &host,
        SETUP,
        &[],
        &acknowledged,
        &at_kill,
        observed,
        format!("after: {state}; retry: {}", crate::host::text(&retry)),
    );
    host.stop("-TERM");
    result
}

/// The task's target is the native Mira and the restart loads installed Spirits only.
pub(crate) fn k22_installed_only(out: &Out) -> CaseResult {
    let restart = Recast {
        installed: true,
        mira: false,
    };
    no_runner(out, "installed_only", mira_host(), "mira", &restart)
}

pub(crate) fn k22_native_only(out: &Out) -> CaseResult {
    let restart = Recast {
        installed: false,
        mira: true,
    };
    no_runner(out, "native_only", Host::new(INSTALLED), ID, &restart)
}

pub(crate) fn k22_no_target(out: &Out) -> CaseResult {
    let restart = Recast {
        installed: false,
        mira: false,
    };
    no_runner(out, "no_target", Host::new(INSTALLED), ID, &restart)
}

/// A task that needed an assertion, killed before it was queued. The flag is set in the store while the Host is dead:
/// it is what an accept that carried an assertion stores, and the assertion itself is never stored.
pub(crate) fn k35(out: &Out) -> CaseResult {
    const SETUP: &str = "accept.after_marker";
    let trigger = announce(SETUP);
    let mut host = Host::new(INSTALLED);
    host.boot_armed(Some(SETUP), true);
    let asking = host.ask_start(&["k35", "--key", "k35"]);
    if let Err(error) = host.kill_at_point(SETUP) {
        let _ = finish_ask(asking, Duration::from_secs(5));
        return not_reached(
            "K35",
            &trigger,
            format!("the set-up point never came: {error}"),
        );
    }
    let _ = finish_ask(asking, Duration::from_secs(10));
    let at_kill = host.store_ledger();
    let Some(id) = at_kill.iter().next().cloned() else {
        return not_reached("K35", &trigger, "no task was committed".to_owned());
    };
    let conn = Connection::open_with_flags(
        host.store_dir().join("task-store.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_WRITE,
    )
    .expect("the task store opens");
    conn.execute(
        "UPDATE task SET requires_assertion = 1 WHERE task_id = ?1",
        [&id],
    )
    .expect("mark the task as needing an assertion");
    drop(conn);

    host.boot_armed(None, true);
    let after = host.finished(&id);
    let retry = host.ctl(&["ask", ID, "k35", "--key", "k35"]);
    let acknowledged: BTreeSet<String> = acknowledged_id(&retry).into_iter().collect();
    std::thread::sleep(Duration::from_secs(3));
    let mut observed = Vec::new();
    if host.runner_deliveries(&id) == 0 {
        observed.push("no_dispatch_before_assertion_check".to_owned());
    }
    let result = result_of(
        out,
        "K35",
        &host,
        SETUP,
        &[],
        &acknowledged,
        &at_kill,
        observed,
        format!("after: {after}; retry: {}", crate::host::text(&retry)),
    );
    host.stop("-TERM");
    result
}
