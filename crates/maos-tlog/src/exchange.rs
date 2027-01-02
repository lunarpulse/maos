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
    checkpoint_of, parse_answer, request_body, verify_cosignature, Answer, Checkpoint,
    CosignatureType, SignatureLine, SignatureVerifier, WitnessKey, MAX_PROOF_LINES,
};
use crate::witness_state::{
    append_note_lines, proof_from, record_claim, record_cosigned, record_outcome, record_sent,
    register, witness, ProofFrom, WitnessRow, WitnessState, WITNESS_TABLE_SQL,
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
    /// The head the last POST of this attempt carried: what `cosigned` and `code` are about. `None` when nothing
    /// was sent.
    pub posted: Option<(u64, Hash)>,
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
        out.posted = Some((head.size, head.root));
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
        good.push((key, time, line));
    }
    if good.is_empty() {
        return fail(
            config,
            row,
            rejected("witness_bad_response"),
            now_ns,
            ctx,
            out,
        );
    }
    let verifier = ctx.verifier;
    let mut stored = None;
    (ctx.write)(&mut |conn| {
        stored = Some(store_cosigned(
            conn,
            config,
            verifier,
            head,
            &sent,
            &good,
            Some(now_ns),
            false,
            now_ns,
        )?);
        Ok(())
    })?;
    // A head that was cut off or rewritten while the request was out gets no line, and a witness that has
    // cosigned a larger tree since keeps its pointer.
    let Some(Stored::Attached { skewed, .. }) = stored else {
        return Ok(());
    };
    out.cosigned = true;
    if row.state == WitnessState::Unreachable {
        out.journal.push(JournalRow::Recovered);
    }
    if skewed && row.last_code.as_deref() != Some(CLOCK_SKEW_CODE) {
        out.journal.push(JournalRow::ClockSkew);
    }
    Ok(())
}

const CLOCK_SKEW_CODE: &str = "witness_clock_skew";

/// What [`store_cosigned`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stored {
    /// The lines are on the head and the pointer is there. `added` is what was stored by this call.
    Attached {
        added: Vec<String>,
        /// A line is further ahead of the Host clock than [`CLOCK_SKEW_SECS`].
        skewed: bool,
    },
    /// The witness has cosigned a larger tree. Nothing was written.
    Stale { cosigned: u64 },
    /// The store holds no such head, or holds it with another text. Nothing was written.
    Gone,
}

/// The one writer of a witness's cosignature, for the worker and for an import. Inside the caller's write
/// transaction: the pointer is compared, the lines attached, the witness registered and the pointer moved.
/// On a refusal nothing is written. `good` are lines that verified over `sent`; `skew_now_ns` is the clock
/// to compare their time with, where that is asked. An `import` that adds nothing to a pointer that already
/// stands on this head writes nothing either: the worker's own state (a request out, a claim, its backoff) is
/// not the import's to clear.
#[allow(clippy::too_many_arguments)]
pub(crate) fn store_cosigned(
    conn: &Connection,
    config: &Witness,
    verifier: &dyn SignatureVerifier,
    head: &StoredCheckpoint,
    sent: &Checkpoint<'_>,
    good: &[(&WitnessKey, u64, SignatureLine)],
    skew_now_ns: Option<i64>,
    import: bool,
    now_ns: i64,
) -> Result<Stored, CycleError> {
    let pointer = witness(conn, &config.name)?.and_then(|row| row.cosigned);
    if let Some((cosigned, _)) = pointer {
        if cosigned > head.size {
            return Ok(Stored::Stale { cosigned });
        }
    }
    let Some(plan) = plan_attach(conn, config, verifier, head, sent, good)? else {
        return Ok(Stored::Gone);
    };
    if import && plan.note == plan.held && pointer == Some((head.size, head.root)) {
        return Ok(Stored::Attached {
            added: Vec::new(),
            skewed: false,
        });
    }
    conn.execute_batch(WITNESS_TABLE_SQL)?;
    register(conn, &config.name, &config.vkeys(), now_ns)?;
    if plan.note != plan.held
        && !append_note_lines(conn, head.size, &head.root, &plan.held, &plan.note)?
    {
        return Err(CycleError::Corrupt(
            "the checkpoint note changed inside the write transaction".into(),
        ));
    }
    let skewed = skew_now_ns.is_some_and(|now| {
        let now_secs = u64::try_from(now / SECOND_NS).unwrap_or(0);
        plan.latest > now_secs.saturating_add(CLOCK_SKEW_SECS)
    });
    record_cosigned(
        conn,
        &config.name,
        head.size,
        &head.root,
        i64::try_from(plan.latest).unwrap_or(i64::MAX),
        skewed.then_some(CLOCK_SKEW_CODE),
        now_ns,
    )?;
    Ok(Stored::Attached {
        added: plan.added,
        skewed,
    })
}

/// The key of the witness that a stored line claims, and its time when it verifies.
type Owner = Option<(usize, Option<u64>)>;

/// The note as it would be after the attach, read and computed without a write.
struct Plan {
    held: String,
    note: String,
    /// The newest verified line of this witness on the head, stored before or by this call.
    latest: u64,
    added: Vec<String>,
}

/// What the note now stored for the head would become with `good` added. Another witness may have added its own
/// meanwhile, so the note is read here; the signed text must be the one that was sent. Per key of the witness
/// the newest verified line stays, and a line that does not verify never displaces one that does: when a key
/// has a verified line, its other lines are dropped; when it has none, they stay. `None` when the store holds
/// no such head or another text.
fn plan_attach(
    conn: &Connection,
    config: &Witness,
    verifier: &dyn SignatureVerifier,
    head: &StoredCheckpoint,
    sent: &Checkpoint<'_>,
    good: &[(&WitnessKey, u64, SignatureLine)],
) -> Result<Option<Plan>, CycleError> {
    let at = i64::try_from(head.size).map_err(|e| CycleError::Corrupt(e.to_string()))?;
    let held: Option<String> = conn
        .query_row(
            "SELECT note FROM tlog_checkpoint WHERE size = ?1 AND root = ?2",
            rusqlite::params![at, &head.root[..]],
            |r| r.get(0),
        )
        .optional()?;
    let Some(held) = held else {
        return Ok(None);
    };
    let Some(signatures) = held
        .strip_prefix(sent.text)
        .and_then(|rest| rest.strip_prefix('\n'))
    else {
        return Ok(None);
    };
    // Each stored line: its text, the key of the witness that it claims, and its time when it verifies.
    let stored: Vec<(&str, Owner)> = signatures
        .split_inclusive('\n')
        .map(|raw| {
            let owner = SignatureLine::parse(raw.trim_end_matches('\n'))
                .ok()
                .and_then(|line| {
                    let at = config.keys.iter().position(|key| key.claims(&line))?;
                    let time = verify_cosignature(verifier, &config.keys[at], &line, sent)
                        .ok()
                        .flatten();
                    Some((at, time))
                });
            (raw, owner)
        })
        .collect();
    #[derive(Clone, Copy)]
    enum Winner {
        Stored(usize),
        Fresh(usize),
    }
    let mut winners: Vec<Option<(Winner, u64)>> = Vec::with_capacity(config.keys.len());
    for (at, key) in config.keys.iter().enumerate() {
        let old = stored
            .iter()
            .enumerate()
            .filter_map(|(i, (_, owner))| match owner {
                Some((k, Some(time))) if *k == at => Some((i, *time)),
                _ => None,
            })
            .max_by_key(|(_, time)| *time);
        let fresh = good
            .iter()
            .enumerate()
            .filter(|(_, (held, ..))| *held == key)
            .max_by_key(|(_, (_, time, _))| *time)
            .map(|(i, (_, time, _))| (i, *time));
        winners.push(match (old, fresh) {
            (Some((i, old)), Some((_, time))) if old >= time => Some((Winner::Stored(i), old)),
            (_, Some((i, time))) => Some((Winner::Fresh(i), time)),
            (Some((i, old)), None) => Some((Winner::Stored(i), old)),
            (None, None) => None,
        });
    }
    let mut note = format!("{}\n", sent.text);
    for (i, (raw, owner)) in stored.iter().enumerate() {
        let keep = match owner {
            None => true,
            Some((at, _)) => match winners[*at] {
                None => true,
                Some((Winner::Stored(kept), _)) => kept == i,
                Some((Winner::Fresh(_), _)) => false,
            },
        };
        if keep {
            note.push_str(raw);
        }
    }
    let mut added = Vec::new();
    for winner in winners.iter().flatten() {
        if let (Winner::Fresh(i), _) = winner {
            let encoded = good[*i].2.encode();
            note.push_str(&encoded);
            added.push(encoded);
        }
    }
    let Some(latest) = winners.iter().flatten().map(|(_, time)| *time).max() else {
        return Ok(None);
    };
    Ok(Some(Plan {
        held,
        note,
        latest,
        added,
    }))
}

/// Whether `note` carries a line of one of the keys of `config` that verifies over the note's own head text.
/// The only reading of "this head carries a witness": a signer name on a line proves nothing.
#[must_use]
pub fn has_verified_line(note: &str, config: &Witness, verifier: &dyn SignatureVerifier) -> bool {
    let Ok(sent) = checkpoint_of(note) else {
        return false;
    };
    note.lines()
        .filter_map(|line| SignatureLine::parse(line).ok())
        .any(|line| {
            config
                .keys
                .iter()
                .find(|key| key.claims(&line))
                .is_some_and(|key| {
                    matches!(verify_cosignature(verifier, key, &line, &sent), Ok(Some(_)))
                })
        })
}

/// A witness that is the Host is no witness: refused when a witness key is the Host's own evidence or
/// manifest public key, or a witness is named like the origin.
pub fn refuse_self(
    witnesses: &[Witness],
    host_keys: &[Vec<u8>],
    origin: Option<&str>,
) -> Result<(), String> {
    for witness in witnesses {
        if origin == Some(witness.name.as_str()) {
            return Err(format!(
                "witness `{}` is named like this Host's own origin",
                witness.name
            ));
        }
        if witness
            .keys
            .iter()
            .any(|key| host_keys.contains(&key.public_key))
        {
            return Err(format!(
                "witness `{}` uses a key of this Host: a Host cannot witness itself",
                witness.name
            ));
        }
    }
    Ok(())
}
