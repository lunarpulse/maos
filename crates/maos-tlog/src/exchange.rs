//! Story 37.4 — one attempt of one witness: what to send, what an answer means and what is stored.
//!
//! The transport, the signature verifier and the write path are the caller's; the worker thread and the journal
//! live in the Host adapter. Nothing an answer says is believed: a line is stored only after it verifies over the
//! stored note, only a verified 200 moves the pointer, and a 409 size is the witness's claim.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use rusqlite::{Connection, OptionalExtension};

use crate::error::CycleError;
use crate::since::{advertised_head, StoredCheckpoint};
use crate::store::LeafSource;
use crate::tree::Hash;
use crate::witness::{
    checkpoint_of, parse_answer, request_body, verify_cosignature, Answer, CosignatureType,
    SignatureLine, SignatureVerifier, WitnessKey, MAX_PROOF_LINES,
};
use crate::witness_state::{
    append_note_lines, proof_from, record_claim, record_cosigned, record_outcome, record_sent,
    witness, ProofFrom, WitnessRow, WitnessState,
};

/// A line whose time is further ahead of the Host clock than this is kept and reported.
pub const CLOCK_SKEW_SECS: u64 = 300;
const FIRST_BACKOFF_SECS: u64 = 15;
const BACKOFF_CEILING_SECS: u64 = 3600;
const SECOND_NS: i64 = 1_000_000_000;

/// One configured witness.
#[derive(Debug, Clone)]
pub struct Witness {
    pub name: String,
    /// Every key it may sign with.
    pub keys: Vec<WitnessKey>,
    /// The submission prefix; `/add-checkpoint` is appended.
    pub url: String,
    pub interval_secs: u64,
}

impl Witness {
    /// An `audit_witnesses` entry: `<witness name> <vkey> [<vkey>...] <submission url>`.
    pub fn parse(entry: &str, interval_secs: u64) -> Result<Self, String> {
        let mut words: Vec<&str> = entry.split_ascii_whitespace().collect();
        let (Some(url), false) = (words.pop(), words.len() < 2) else {
            return Err("an entry is `<name> <vkey> [<vkey>...] <url>`".into());
        };
        let name = words.remove(0);
        let keys = words
            .into_iter()
            .map(|vkey| {
                parse_vkey(vkey).filter(|key| key.name == name).ok_or_else(|| {
                format!("witness `{name}`: `{vkey}` is not a type 0x04 or 0x06 key of that name")
            })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            name: name.to_owned(),
            keys,
            url: url.to_owned(),
            interval_secs,
        })
    }
}

impl Witness {
    /// The keys as signed-note verifier keys, one per line: what the store records of this witness.
    #[must_use]
    pub fn vkeys(&self) -> String {
        let lines: Vec<String> = self
            .keys
            .iter()
            .map(|key| {
                let mut material = vec![key.kind.type_byte()];
                material.extend_from_slice(&key.public_key);
                format!(
                    "{}+{:08x}+{}",
                    key.name,
                    u32::from_be_bytes(key.key_id()),
                    STANDARD.encode(material)
                )
            })
            .collect();
        lines.join("\n")
    }
}

impl Witness {
    /// The `audit_witnesses` list: comma-separated entries. Refuses two entries with one name or one public
    /// key.
    pub fn parse_list(value: &str, interval_secs: u64) -> Result<Vec<Self>, String> {
        let mut out: Vec<Self> = Vec::new();
        for entry in value.split(',').map(str::trim).filter(|e| !e.is_empty()) {
            let witness = Self::parse(entry, interval_secs)?;
            if out.iter().any(|other| other.name == witness.name) {
                return Err(format!("witness `{}` is named twice", witness.name));
            }
            let shared = |other: &Self| {
                other
                    .keys
                    .iter()
                    .any(|k| witness.keys.iter().any(|w| w.public_key == k.public_key))
            };
            if out.iter().any(shared) {
                return Err(format!(
                    "witness `{}` shares a public key with another",
                    witness.name
                ));
            }
            out.push(witness);
        }
        Ok(out)
    }
}

/// A signed-note verifier key `<name>+<hex id>+<base64(type || public key)>` of a cosignature type.
fn parse_vkey(vkey: &str) -> Option<WitnessKey> {
    // The base64 part may itself hold `+`.
    let mut parts = vkey.splitn(3, '+');
    let (name, id, material) = (parts.next()?, parts.next()?, parts.next()?);
    let material = STANDARD.decode(material).ok()?;
    let (kind, public_key) = material.split_first()?;
    let kind = [CosignatureType::Ed25519, CosignatureType::MlDsa44]
        .into_iter()
        .find(|k| k.type_byte() == *kind)?;
    if public_key.len() != kind.public_key_bytes() {
        return None;
    }
    let key = WitnessKey {
        name: name.to_owned(),
        kind,
        public_key: public_key.to_vec(),
    };
    (u32::from_str_radix(id, 16).ok()? == u32::from_be_bytes(key.key_id())).then_some(key)
}

/// When the worker looks again: the backoff's time, else one interval from now.
#[must_use]
pub fn next_wake(row: &WitnessRow, now_ns: i64, interval_secs: u64) -> i64 {
    row.next_try_ns
        .filter(|at| *at > now_ns)
        .unwrap_or_else(|| now_ns.saturating_add(secs_to_ns(interval_secs)))
}

fn secs_to_ns(secs: u64) -> i64 {
    i64::try_from(secs)
        .unwrap_or(i64::MAX)
        .saturating_mul(SECOND_NS)
}

/// What came back, before anything in it is believed.
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub retry_after_secs: Option<u64>,
    pub body: Vec<u8>,
}

/// Why there is no answer to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoReply {
    /// No answer within the deadline, or no connection at all.
    Unreachable,
    /// An answer the transport would not hand over: over the size cap, or unreadable.
    Refused,
}

pub trait Transport {
    fn post(&mut self, url: &str, body: &[u8]) -> Result<Reply, NoReply>;
}

/// The Host's write path: runs `f` in one immediate transaction.
pub type Write<'a> =
    dyn FnMut(&mut dyn FnMut(&Connection) -> Result<(), CycleError>) -> Result<(), CycleError> + 'a;

/// What an attempt reads and writes through.
pub struct Exchange<'a> {
    /// The worker's own connection.
    pub reader: &'a Connection,
    pub leaves: &'a dyn LeafSource,
    pub write: &'a mut Write<'a>,
    pub transport: &'a mut dyn Transport,
    pub verifier: &'a dyn SignatureVerifier,
}

/// Why the attempt is made. An export asks whatever the backoff says, and also for a head already cosigned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Interval,
    Export,
}

/// A journal row the attempt owes. Once per episode; never evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalRow {
    Unreachable,
    Recovered,
    Behind,
    ClaimsAhead,
    Conflict,
    ClockSkew,
}

impl JournalRow {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unreachable => "witness.unreachable",
            Self::Recovered => "witness.recovered",
            Self::Behind => "witness.behind",
            Self::ClaimsAhead => "witness.claims_ahead",
            Self::Conflict => "witness.conflict",
            Self::ClockSkew => "witness.clock_skew",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attempt {
    pub posts: u32,
    /// A verified line of this witness is now on the head that was sent.
    pub cosigned: bool,
    /// Why not, when a line was asked for and none was stored.
    pub code: Option<&'static str>,
    pub journal: Vec<JournalRow>,
}

/// How an attempt that stored nothing ended.
struct Failure {
    state: WitnessState,
    code: &'static str,
    retry_after_secs: Option<u64>,
}

fn failure(state: WitnessState, code: &'static str) -> Failure {
    Failure {
        state,
        code,
        retry_after_secs: None,
    }
}

fn rejected(code: &'static str) -> Failure {
    failure(WitnessState::Rejected, code)
}

/// The latest of the interval, the backoff step and what the witness asked for.
fn next_try_ns(now_ns: i64, interval_secs: u64, failures: i64, retry_after: Option<u64>) -> i64 {
    let step = u32::try_from(failures.saturating_sub(1).clamp(0, 16)).unwrap_or(16);
    let backoff = (FIRST_BACKOFF_SECS << step).min(BACKOFF_CEILING_SECS);
    let wait = backoff.max(interval_secs).max(retry_after.unwrap_or(0));
    now_ns.saturating_add(secs_to_ns(wait))
}

/// One attempt: at most two POSTs. `witness` must be registered.
pub fn attempt(
    config: &Witness,
    ask: Ask,
    now_ns: i64,
    ctx: &mut Exchange<'_>,
) -> Result<Attempt, CycleError> {
    let mut out = Attempt::default();
    let Some(row) = witness(ctx.reader, &config.name)? else {
        return Err(CycleError::Corrupt("the witness is not registered".into()));
    };
    let Some(head) = advertised_head(ctx.reader)? else {
        return Ok(out);
    };
    if ask == Ask::Interval {
        if row.next_try_ns.is_some_and(|at| at > now_ns) {
            return Ok(out);
        }
        if row.cosigned == Some((head.size, head.root)) {
            return Ok(out);
        }
    }
    if row.cosigned.is_some_and(|(size, _)| size > head.size) {
        // Local evidence that the Host went back: nothing is sent.
        (ctx.write)(&mut |conn| {
            record_outcome(
                conn,
                &config.name,
                WitnessState::BehindWitness,
                Some("witness_behind"),
                row.failures,
                None,
                now_ns,
            )
        })?;
        out.code = Some("witness_behind");
        if row.state != WitnessState::BehindWitness {
            out.journal.push(JournalRow::Behind);
        }
        return Ok(out);
    }
    match exchange(config, &row, &head, ctx, &mut out)? {
        Ok(lines) => store(config, &row, &head, lines, now_ns, ctx, &mut out)?,
        Err(why) => fail(config, &row, why, now_ns, ctx, &mut out)?,
    }
    Ok(out)
}

/// The POSTs of one attempt. `Ok(Ok(lines))` is a 200, its lines not yet believed.
fn exchange(
    config: &Witness,
    row: &WitnessRow,
    head: &StoredCheckpoint,
    ctx: &mut Exchange<'_>,
    out: &mut Attempt,
) -> Result<Result<Vec<SignatureLine>, Failure>, CycleError> {
    let (mut old, mut old_root) = match row.cosigned {
        Some((size, root)) => (size, Some(root)),
        None => (0, None),
    };
    let url = format!("{}/add-checkpoint", config.url.trim_end_matches('/'));
    let (mut retried_409, mut retried_422) = (false, false);
    loop {
        let proof = match proof_from(ctx.reader, old, old_root.as_ref(), head.clone(), ctx.leaves)?
        {
            ProofFrom::Proof(proof) => proof,
            ProofFrom::Conflict => {
                return Ok(Err(failure(WitnessState::Conflict, "witness_conflict")))
            }
            ProofFrom::Unprovable => return Ok(Err(rejected("witness_size_unprovable"))),
        };
        if proof.len() > MAX_PROOF_LINES {
            return Ok(Err(rejected("witness_proof_too_long")));
        }
        let body = request_body(old, &proof, &head.note)
            .map_err(|e| CycleError::Corrupt(format!("the stored head note: {e}")))?;
        (ctx.write)(&mut |conn| record_sent(conn, &config.name, head.size))?;
        out.posts += 1;
        let reply = match ctx.transport.post(&url, body.as_bytes()) {
            Ok(reply) => reply,
            Err(NoReply::Unreachable) => {
                return Ok(Err(failure(
                    WitnessState::Unreachable,
                    "witness_unreachable",
                )))
            }
            Err(NoReply::Refused) => return Ok(Err(rejected("witness_bad_response"))),
        };
        let answer = match parse_answer(reply.status, &reply.body) {
            Ok(answer) => answer,
            Err(_) => return Ok(Err(rejected("witness_bad_response"))),
        };
        return Ok(Err(match answer {
            Answer::Cosigned(lines) => return Ok(Ok(lines)),
            Answer::Conflict { claimed_size } => {
                (ctx.write)(&mut |conn| record_claim(conn, &config.name, claimed_size))?;
                if claimed_size > head.size {
                    failure(WitnessState::ClaimsAhead, "witness_claims_ahead")
                } else if retried_409 {
                    failure(WitnessState::Conflict, "witness_conflict")
                } else {
                    retried_409 = true;
                    (old, old_root) = (claimed_size, None);
                    continue;
                }
            }
            Answer::Unprocessable => {
                if retried_422 || retried_409 {
                    failure(WitnessState::Conflict, "witness_conflict")
                } else {
                    retried_422 = true;
                    continue;
                }
            }
            Answer::Forbidden => rejected("witness_key_rejected"),
            Answer::UnknownOrigin => rejected("witness_origin_unknown"),
            Answer::RateLimited => Failure {
                state: WitnessState::RateLimited,
                code: "witness_rate_limited",
                retry_after_secs: reply.retry_after_secs,
            },
            Answer::Redirect(_) => rejected("witness_redirect_refused"),
            Answer::Refused(_) => rejected("witness_bad_request"),
            Answer::Unavailable(_) => failure(WitnessState::Unreachable, "witness_unreachable"),
        }));
    }
}

fn fail(
    config: &Witness,
    row: &WitnessRow,
    why: Failure,
    now_ns: i64,
    ctx: &mut Exchange<'_>,
    out: &mut Attempt,
) -> Result<(), CycleError> {
    let failures = row.failures.saturating_add(1);
    let next = next_try_ns(now_ns, config.interval_secs, failures, why.retry_after_secs);
    (ctx.write)(&mut |conn| {
        record_outcome(
            conn,
            &config.name,
            why.state,
            Some(why.code),
            failures,
            Some(next),
            now_ns,
        )
    })?;
    out.code = Some(why.code);
    if row.state != why.state {
        out.journal.extend(match why.state {
            WitnessState::Unreachable => Some(JournalRow::Unreachable),
            WitnessState::ClaimsAhead => Some(JournalRow::ClaimsAhead),
            WitnessState::Conflict => Some(JournalRow::Conflict),
            _ => None,
        });
    }
    Ok(())
}

/// Keep the lines that are this witness's and verify over the head that was sent; attach them to the stored
/// note and move the pointer, in one transaction.
fn store(
    config: &Witness,
    row: &WitnessRow,
    head: &StoredCheckpoint,
    lines: Vec<SignatureLine>,
    now_ns: i64,
    ctx: &mut Exchange<'_>,
    out: &mut Attempt,
) -> Result<(), CycleError> {
    let sent = checkpoint_of(&head.note)
        .map_err(|e| CycleError::Corrupt(format!("the stored head note: {e}")))?;
    // maos-control: witness
    let mut good: Vec<(&WitnessKey, u64, SignatureLine)> = Vec::new();
    for line in lines {
        let Some(key) = config.keys.iter().find(|key| key.claims(&line)) else {
            continue;
        };
        let Ok(Some(time)) = verify_cosignature(ctx.verifier, key, &line, &sent) else {
            continue;
        };
        match good.iter_mut().find(|(held, ..)| *held == key) {
            Some(held) if held.1 < time => (held.1, held.2) = (time, line),
            Some(_) => {}
            None => good.push((key, time, line)),
        }
    }
    let Some(latest) = good.iter().map(|(_, time, _)| *time).max() else {
        return fail(
            config,
            row,
            rejected("witness_bad_response"),
            now_ns,
            ctx,
            out,
        );
    };
    let now_secs = u64::try_from(now_ns / SECOND_NS).unwrap_or(0);
    let skew = (latest > now_secs.saturating_add(CLOCK_SKEW_SECS)).then_some("witness_clock_skew");
    let unix = i64::try_from(latest).unwrap_or(i64::MAX);
    let mut attached = false;
    (ctx.write)(&mut |conn| {
        attached = attach(conn, head.size, &head.root, sent.text, &good)?;
        if attached {
            record_cosigned(
                conn,
                &config.name,
                head.size,
                &head.root,
                unix,
                skew,
                now_ns,
            )?;
        }
        Ok(())
    })?;
    // A head that was cut off or rewritten while the request was out gets no line.
    if !attached {
        return Ok(());
    }
    out.cosigned = true;
    if row.state == WitnessState::Unreachable {
        out.journal.push(JournalRow::Recovered);
    }
    if skew.is_some() && row.last_code.as_deref() != skew {
        out.journal.push(JournalRow::ClockSkew);
    }
    Ok(())
}

/// Add the verified lines to the note now stored for `size` and `root`. Another witness may have added its own
/// meanwhile, so the note is read again; the signed text must be the one that was sent. A line of a key already
/// there is replaced only by a later one.
pub(crate) fn attach(
    conn: &Connection,
    size: u64,
    root: &Hash,
    text: &str,
    good: &[(&WitnessKey, u64, SignatureLine)],
) -> Result<bool, CycleError> {
    let at = i64::try_from(size).map_err(|e| CycleError::Corrupt(e.to_string()))?;
    let held: Option<String> = conn
        .query_row(
            "SELECT note FROM tlog_checkpoint WHERE size = ?1 AND root = ?2",
            rusqlite::params![at, &root[..]],
            |r| r.get(0),
        )
        .optional()?;
    let Some(held) = held else {
        return Ok(false);
    };
    let Some(signatures) = held
        .strip_prefix(text)
        .and_then(|rest| rest.strip_prefix('\n'))
    else {
        return Ok(false);
    };
    let mut fresh: Vec<bool> = vec![true; good.len()];
    let mut kept = String::new();
    for raw in signatures.split_inclusive('\n') {
        let line = SignatureLine::parse(raw.trim_end_matches('\n')).ok();
        let same = line.as_ref().and_then(|line| {
            good.iter()
                .position(|(key, ..)| key.claims(line))
                .map(|i| (i, line))
        });
        match same {
            Some((i, line)) => {
                let old = line.cosignature(good[i].0.kind).map(|(time, _)| time);
                if old.is_ok_and(|old| old >= good[i].1) {
                    fresh[i] = false;
                    kept.push_str(raw);
                }
            }
            None => kept.push_str(raw),
        }
    }
    let mut note = format!("{text}\n{kept}");
    for (_, _, line) in good.iter().zip(&fresh).filter_map(|(g, f)| f.then_some(g)) {
        note.push_str(&line.encode());
    }
    if note == held {
        return Ok(true);
    }
    append_note_lines(conn, size, root, &held, &note)
}
