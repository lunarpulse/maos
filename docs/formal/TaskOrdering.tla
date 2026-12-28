---------------------------- MODULE TaskOrdering ----------------------------
(***************************************************************************)
(* Ordering of a directed task: store commit, acceptance row, marker,      *)
(* queue, attempt, dispatch marker, assignment row, delivery, reply,       *)
(* terminal commit, terminal row, crash, recovery, rotation, restore,      *)
(* erasure, claim retirement and an independent checkpoint.                *)
(*                                                                         *)
(* Epic 43, story 43.1.  Contract: arch-epic-epic-43 contract.yaml, key    *)
(* `model`.  Every action is separate; the mapping to code sites and to    *)
(* trace events is docs/formal/transition-map.md.                          *)
(*                                                                         *)
(* Assumptions (contract model.assumptions): each store transaction and    *)
(* each log transaction is atomic and durable once its action completes    *)
(* (atomic_durable_transactions); one process writes the task store at a   *)
(* time (single_task_writer); the router, claim table and index behave as  *)
(* the design states (adapter_mapping_as_stated).  Time is not modelled:   *)
(* the replay window never elapses, so a key's mapping never expires.      *)
(*                                                                         *)
(* `Mutant` selects exactly one planted fault.  "none" is the design.      *)
(* Each fault is a switch on one guard or one effect, marked MUTANT.       *)
(***************************************************************************)
EXTENDS Naturals, Integers, FiniteSets, TLC

CONSTANTS
    Callers,            \* two callers
    Keys,               \* two idempotency keys
    Tasks,              \* two task ids (model values; interchangeable)
    SafeCallers,        \* scopes of these callers get a class a runner may re-run
    AssertionKeys,      \* scopes with these keys carry requires_assertion
    MaxAttempts,        \* attempts per task
    MaxCrashes,
    MaxRotations,       \* rotate-and-expire
    MaxRestores,        \* log restored alone to an older point
    MaxErasures,
    MaxCheckpoints,
    MaxRequests,        \* client requests per run
    Nil,                \* model value: no task, no mapping
    Mutant

FifteenMutants == {
    "log_only_restore_authorises_redelivery",
    "stale_attempt_terminalizes",
    "live_erase_leaves_mapping_without_deadline",
    "dispatch_evidence_read_from_frame_id_index",
    "recovered_dispatch_without_assertion_check",
    "delivery_before_assignment_row",
    "assignment_before_acceptance_row",
    "acceptance_row_before_store_commit",
    "split_key_and_task_commit",
    "retry_reuses_task_id_as_frame_id",
    "two_terminal_writers",
    "recovery_completes_from_reply_row",
    "claim_deleted_at_expiry",
    "checkpoint_covers_uncommitted_row",
    "recovery_skipped_without_runner"}

\* Added after review (story 43.1): faults the first model could not reach.
ReviewMutants == {
    "acknowledged_before_commit",
    "two_concurrent_identical_requests_commit_two_tasks",
    "spirit_without_runner_leaves_task_open"}

\* Self-test plants of the runner, never part of the contract's fifteen:
\*   plant_changes_nothing            must be refused by the runner (it passes)
\*   plant_deliver_ignores_terminal   proves no_delivery_after_terminal is not vacuous
\*   plant_delivery_waits_for_checkpoint  makes the independence check fail
Plants == {"plant_changes_nothing", "plant_deliver_ignores_terminal",
           "plant_delivery_waits_for_checkpoint"}

ASSUME Mutant \in ({"none"} \cup FifteenMutants \cup ReviewMutants \cup Plants)
ASSUME Cardinality(Tasks) >= 1 /\ MaxAttempts >= 1

VARIABLES
    \* control
    phase, runner, crashes, rotations, restores, erasures, ckpts,
    \* client side (volatile)
    pending, nreq, acked,
    \* task store (durable)
    idem, tomb, tstate, scopeOf, accLogged, termLogged, retired,
    cur, att, result, erased,
    \* process memory (lost at a crash)
    queued, inflight, rec,
    \* the Spirit side (survives a Host crash)
    delivered, produced,
    \* audit log (durable): live rows, permanent claims, history
    live, claims, rowsEver, accCount, afterLast, ckpt,
    \* history variables used by invariants only
    asgWritten, dupRefused, termCnt, termAtt, completedBy,
    decidedUnsent, lateDeliv

ctl      == <<phase, runner, crashes, rotations, restores, erasures, ckpts>>
storeV   == <<idem, tomb, tstate, scopeOf, accLogged, termLogged, retired,
              cur, att, result, erased>>
volat    == <<queued, inflight, rec>>
spirit   == <<delivered, produced>>
logV     == <<live, claims, rowsEver, accCount, afterLast, ckpt>>
hist     == <<asgWritten, dupRefused, termCnt, termAtt, completedBy,
              decidedUnsent, lateDeliv>>
client   == <<pending, nreq, acked>>
vars     == <<ctl, client, storeV, volat, spirit, logV, hist>>

Scopes == Callers \X Keys
Attempts == Tasks \X (1..MaxAttempts)
IsMut(m) == Mutant = m

Terminal(t) == tstate[t] \in {"completed", "failed"}
Live(t)     == tstate[t] \in {"accepted", "running"}
\* class and assertion are functions of the scope, decided at accept
IsSafe(t)   == scopeOf[t][1] \in SafeCallers
Needs(t)    == scopeOf[t][2] \in AssertionKeys
TaskAtts(t) == {<<t, n>> : n \in 1..MaxAttempts}
CanRetry(t) == cur[t] < MaxAttempts
HasRunner(t) == IF scopeOf[t] = Nil THEN FALSE ELSE runner[scopeOf[t][1]]  \* a runner is registered per Spirit

\* The frame id of an assignment row.  MUTANT retry_reuses_task_id_as_frame_id.
Fid(a) == IF IsMut("retry_reuses_task_id_as_frame_id") THEN a[1] ELSE a
AsgRow(a) == <<"asg", Fid(a)>>
AccRow(t) == <<"acc", t>>
TermRow(t) == <<"term", t>>
RepRow(a) == <<"rep", a>>

\* Requests in flight are a bag of (scope, stage) counters.
Stages == {"sent", "absent", "answered"}
Bump(f, s, st, d) == [f EXCEPT ![<<s, st>>] = @ + d]

FreeTasks == {t \in Tasks : tstate[t] = "none"
                            /\ \A x \in Scopes : idem[x] # t}

(***************************************************************************)
(* Initial state: a fresh Host, up, with a runner registered.              *)
(***************************************************************************)
Init ==
    /\ phase = "up" /\ runner = [c \in Callers |-> TRUE]
    /\ crashes = 0 /\ rotations = 0 /\ restores = 0 /\ erasures = 0 /\ ckpts = 0
    /\ pending = [x \in Scopes \X Stages |-> 0] /\ nreq = 0 /\ acked = {}
    /\ idem = [s \in Scopes |-> Nil]
    /\ tomb = [s \in Scopes |-> "none"]
    /\ tstate = [t \in Tasks |-> "none"]
    /\ scopeOf = [t \in Tasks |-> Nil]
    /\ accLogged = [t \in Tasks |-> FALSE]
    /\ termLogged = [t \in Tasks |-> FALSE]
    /\ retired = [t \in Tasks |-> FALSE]
    /\ cur = [t \in Tasks |-> 0]
    /\ att = [a \in Attempts |-> "none"]
    /\ result = [t \in Tasks |-> FALSE]
    /\ erased = {}
    /\ queued = {} /\ inflight = {} /\ rec = {}
    /\ delivered = {} /\ produced = {}
    /\ live = {} /\ claims = {} /\ rowsEver = {}
    /\ accCount = [t \in Tasks |-> 0]
    /\ afterLast = {} /\ ckpt = {}
    /\ asgWritten = {} /\ dupRefused = {}
    /\ termCnt = [t \in Tasks |-> 0]
    /\ termAtt = [t \in Tasks |-> 0]
    /\ completedBy = [t \in Tasks |-> "none"]
    /\ decidedUnsent = {}
    /\ lateDeliv = FALSE

(***************************************************************************)
(* Requests in flight are a bag of (scope, stage) counters, so two         *)
(* concurrent requests with the same key are two units at stage "sent".    *)
(* Stages: sent (at the store), absent (MUTANT: key looked up, not yet     *)
(* committed), answered (a positive answer waits to be acknowledged).      *)
(***************************************************************************)
(***************************************************************************)
(* ACTION client_request: a caller sends (or re-sends) a keyed request.    *)
(* At most MaxRequests requests are sent in a run; any of them may name    *)
(* a key that another request in flight names.                             *)
(***************************************************************************)
ClientRequest(s) ==
    /\ phase = "up" /\ nreq < MaxRequests
    /\ pending' = Bump(pending, s, "sent", 1)
    /\ nreq' = nreq + 1
    /\ UNCHANGED <<ctl, storeV, volat, spirit, logV, hist, acked>>

(***************************************************************************)
(* ACTION store_commit: one transaction checks the scoped key and writes   *)
(* the key mapping and the task row together, or refuses.                  *)
(* MUTANT split_key_and_task_commit: the two writes are separate commits.  *)
(* MUTANT two_concurrent_identical_requests_commit_two_tasks: the key is   *)
(*   looked up in one step and the task committed in a later one, with no  *)
(*   recheck, so two requests that both saw it absent both commit.         *)
(***************************************************************************)
Refusable(s) == ~runner[s[1]] \/ tomb[s] = "held" \/ FreeTasks = {}

StoreCommit(s) ==
    /\ phase = "up" /\ pending[<<s, "sent">>] > 0
    /\ ~IsMut("split_key_and_task_commit")
    /\ ~IsMut("two_concurrent_identical_requests_commit_two_tasks")
    /\ idem[s] = Nil
    /\ \/ /\ Refusable(s)                                    \* refused
          /\ pending' = Bump(pending, s, "sent", -1)
          /\ UNCHANGED storeV
       \/ /\ ~Refusable(s)
          /\ \E t \in FreeTasks :
                /\ idem'    = [idem EXCEPT ![s] = t]
                /\ tstate'  = [tstate EXCEPT ![t] = "accepted"]
                /\ scopeOf' = [scopeOf EXCEPT ![t] = s]
                /\ UNCHANGED <<tomb, accLogged, termLogged, retired, cur,
                               att, result, erased>>
          /\ pending' = Bump(Bump(pending, s, "sent", -1), s, "answered", 1)
    /\ UNCHANGED <<ctl, volat, spirit, logV, hist, nreq, acked>>

(***************************************************************************)
(* ACTION replay: an identical retry gets the original task; nothing is    *)
(* written.                                                                *)
(***************************************************************************)
Replay(s) ==
    /\ phase = "up" /\ pending[<<s, "sent">>] > 0 /\ idem[s] # Nil
    /\ pending' = Bump(Bump(pending, s, "sent", -1), s, "answered", 1)
    /\ UNCHANGED <<ctl, storeV, volat, spirit, logV, hist, nreq, acked>>

(***************************************************************************)
(* ACTION acknowledge: the caller receives the answer, after the commit.   *)
(* MUTANT acknowledged_before_commit: the answer is sent while the request *)
(*   is still waiting for the store.                                       *)
(***************************************************************************)
Acknowledge(s) ==
    /\ phase = "up" /\ pending[<<s, "answered">>] > 0
    /\ pending' = Bump(pending, s, "answered", -1)
    /\ acked' = acked \cup {s}
    /\ UNCHANGED <<ctl, storeV, volat, spirit, logV, hist, nreq>>

AcknowledgeEarly(s) ==                                       \* MUTANT
    /\ phase = "up" /\ IsMut("acknowledged_before_commit")
    /\ pending[<<s, "sent">>] > 0 /\ s \notin acked
    /\ acked' = acked \cup {s}
    /\ UNCHANGED <<ctl, pending, storeV, volat, spirit, logV, hist, nreq>>

StoreCheck(s) ==                                             \* MUTANT, step 1
    /\ phase = "up" /\ pending[<<s, "sent">>] > 0
    /\ IsMut("two_concurrent_identical_requests_commit_two_tasks")
    /\ idem[s] = Nil /\ ~Refusable(s)
    /\ pending' = Bump(Bump(pending, s, "sent", -1), s, "absent", 1)
    /\ UNCHANGED <<ctl, storeV, volat, spirit, logV, hist, nreq, acked>>

StoreCommitAbsent(s) ==                                      \* MUTANT, step 2
    /\ phase = "up" /\ pending[<<s, "absent">>] > 0
    /\ \E t \in FreeTasks :
          /\ idem'    = [idem EXCEPT ![s] = t]
          /\ tstate'  = [tstate EXCEPT ![t] = "accepted"]
          /\ scopeOf' = [scopeOf EXCEPT ![t] = s]
    /\ pending' = Bump(Bump(pending, s, "absent", -1), s, "answered", 1)
    /\ UNCHANGED <<ctl, volat, spirit, logV, hist, nreq, acked,
                   tomb, accLogged, termLogged, retired, cur, att, result,
                   erased>>

StoreCommitKey(s) ==                                         \* MUTANT first half
    /\ phase = "up" /\ pending[<<s, "sent">>] > 0
    /\ IsMut("split_key_and_task_commit")
    /\ idem[s] = Nil /\ ~Refusable(s)
    /\ \E t \in FreeTasks : idem' = [idem EXCEPT ![s] = t]
    /\ UNCHANGED <<ctl, client, volat, spirit, logV, hist,
                   tomb, tstate, scopeOf, accLogged, termLogged, retired,
                   cur, att, result, erased>>

StoreCommitTask(s) ==                                        \* MUTANT second half
    /\ phase = "up" /\ pending[<<s, "sent">>] > 0
    /\ IsMut("split_key_and_task_commit")
    /\ idem[s] # Nil /\ tstate[idem[s]] = "none"
    /\ tstate'  = [tstate EXCEPT ![idem[s]] = "accepted"]
    /\ scopeOf' = [scopeOf EXCEPT ![idem[s]] = s]
    /\ pending' = Bump(Bump(pending, s, "sent", -1), s, "answered", 1)
    /\ UNCHANGED <<ctl, volat, spirit, logV, hist, nreq, acked,
                   idem, tomb, accLogged, termLogged, retired,
                   cur, att, result, erased>>

(***************************************************************************)
(* ACTION acceptance_append: append-once of the acceptance row and its     *)
(* permanent claim.  A surviving claim means AlreadyExists: no insert.     *)
(* MUTANT acceptance_row_before_store_commit: no store row required.       *)
(***************************************************************************)
AcceptanceAppend(t) ==
    /\ phase # "down"
    /\ (IsMut("acceptance_row_before_store_commit") \/ tstate[t] # "none")
    /\ ~accLogged[t] /\ AccRow(t) \notin claims
    /\ live'      = live \cup {AccRow(t)}
    /\ claims'    = claims \cup {AccRow(t)}
    /\ rowsEver'  = rowsEver \cup {AccRow(t)}
    /\ accCount'  = [accCount EXCEPT ![t] = @ + 1]
    /\ afterLast' = {}
    /\ UNCHANGED <<ctl, client, storeV, volat, spirit, ckpt, hist>>

(***************************************************************************)
(* ACTION marker: acceptance_logged = 1, only once the claim exists.       *)
(***************************************************************************)
Marker(t) ==
    /\ phase # "down" /\ tstate[t] # "none"
    /\ ~accLogged[t] /\ AccRow(t) \in claims
    /\ accLogged' = [accLogged EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<ctl, client, volat, spirit, logV, hist,
                   idem, tomb, tstate, scopeOf, termLogged, retired,
                   cur, att, result, erased>>

(***************************************************************************)
(* ACTION enqueue: the in-memory queue, only after the marker.             *)
(* MUTANT assignment_before_acceptance_row: queued without the marker.     *)
(***************************************************************************)
Enqueue(t) ==
    /\ phase = "up" /\ HasRunner(t)
    /\ tstate[t] = "accepted" /\ t \notin queued
    /\ (accLogged[t] \/ IsMut("assignment_before_acceptance_row"))
    /\ queued' = queued \cup {t}
    /\ UNCHANGED <<ctl, client, storeV, spirit, logV, hist, inflight, rec>>

(***************************************************************************)
(* ACTION begin_attempt: attempt n+1 with a fresh id, committed.           *)
(***************************************************************************)
BeginAttempt(t) ==
    /\ phase = "up" /\ HasRunner(t)
    /\ t \in queued /\ tstate[t] = "accepted" /\ CanRetry(t)
    /\ LET a == <<t, cur[t] + 1>> IN
         /\ att' = [att EXCEPT ![a] = "prepared"]
         /\ cur' = [cur EXCEPT ![t] = cur[t] + 1]
    /\ tstate' = [tstate EXCEPT ![t] = "running"]
    /\ queued' = queued \ {t}
    /\ UNCHANGED <<ctl, client, spirit, logV, hist, inflight, rec,
                   idem, tomb, scopeOf, accLogged, termLogged, retired,
                   result, erased>>

(***************************************************************************)
(* ACTION dispatch_marker: dispatch_possible = 1, committed in the store   *)
(* before the router is called.                                            *)
(***************************************************************************)
DispatchMarker(a) ==
    /\ phase = "up"
    /\ att[a] = "prepared" /\ tstate[a[1]] = "running" /\ cur[a[1]] = a[2]
    /\ att' = [att EXCEPT ![a] = "marked"]
    /\ UNCHANGED <<ctl, client, volat, spirit, logV, hist,
                   idem, tomb, tstate, scopeOf, accLogged, termLogged,
                   retired, cur, result, erased>>

(***************************************************************************)
(* ACTION assignment_row: the router writes the TaskAssign row keyed by    *)
(* the frame id.  A row with that frame id already present is a Duplicate: *)
(* nothing is written and nothing will be delivered.                       *)
(***************************************************************************)
AssignmentRow(a) ==
    /\ phase = "up"
    /\ att[a] = "marked" /\ a \notin asgWritten /\ a \notin dupRefused
    /\ tstate[a[1]] = "running" /\ cur[a[1]] = a[2]
    /\ IF AsgRow(a) \in live
       THEN /\ dupRefused' = dupRefused \cup {a}
            /\ UNCHANGED <<live, rowsEver, afterLast, asgWritten, inflight>>
       ELSE /\ live'       = live \cup {AsgRow(a)}
            /\ rowsEver'   = rowsEver \cup {AsgRow(a)}
            /\ afterLast'  = afterLast \cup {AsgRow(a)}
            /\ asgWritten' = asgWritten \cup {a}
            /\ inflight'   = inflight \cup {a}
            /\ UNCHANGED dupRefused
    /\ UNCHANGED <<ctl, client, storeV, queued, rec, spirit,
                   claims, accCount, ckpt, termCnt, termAtt, completedBy,
                   decidedUnsent, lateDeliv>>

(***************************************************************************)
(* ACTION mailbox_delivery: the frame reaches the Spirit.                  *)
(* MUTANT delivery_before_assignment_row: no row or in-flight needed.      *)
(* PLANT plant_deliver_ignores_terminal: no task-state guard.              *)
(***************************************************************************)
DeliverGuard(a) ==
    LET t == a[1] IN
    IF IsMut("delivery_before_assignment_row")
    THEN att[a] = "marked" /\ tstate[t] = "running" /\ cur[t] = a[2]
    ELSE IF IsMut("plant_deliver_ignores_terminal")
         THEN a \in inflight
         ELSE a \in inflight /\ tstate[t] = "running" /\ cur[t] = a[2]

MailboxDelivery(a) ==
    /\ phase = "up" /\ a \notin delivered
    /\ DeliverGuard(a)
    /\ (IsMut("plant_delivery_waits_for_checkpoint") => AsgRow(a) \in ckpt)
    /\ delivered' = delivered \cup {a}
    /\ lateDeliv' = (lateDeliv \/ Terminal(a[1]) \/ a[1] \in erased)
    /\ UNCHANGED <<ctl, client, storeV, volat, produced, logV,
                   asgWritten, dupRefused, termCnt, termAtt, completedBy,
                   decidedUnsent>>

(***************************************************************************)
(* ACTION reply_produced: the Spirit answers; the router writes a reply    *)
(* row.  The Spirit outlives a Host crash, so a reply to attempt 1 can     *)
(* arrive while attempt 2 is current.                                      *)
(***************************************************************************)
ReplyProduced(a) ==
    /\ phase = "up" /\ a \in delivered /\ a \notin produced
    /\ produced'  = produced \cup {a}
    /\ live'      = live \cup {RepRow(a)}
    /\ rowsEver'  = rowsEver \cup {RepRow(a)}
    /\ afterLast' = afterLast \cup {RepRow(a)}
    /\ UNCHANGED <<ctl, client, storeV, volat, delivered, claims, accCount,
                   ckpt, hist>>

\* Effects shared by every terminal commit of task t proposed by attempt n
\* (n = 0 for a task that never started).
CloseTask(t, n, outcome, by) ==
    /\ tstate'      = [tstate EXCEPT ![t] = outcome]
    /\ result'      = [result EXCEPT ![t] =
                          IF outcome = "completed" THEN TRUE ELSE @]
    /\ termCnt'     = [termCnt EXCEPT ![t] = @ + 1]
    /\ termAtt'     = [termAtt EXCEPT ![t] = n]
    /\ completedBy' = [completedBy EXCEPT ![t] =
                          IF outcome = "completed" THEN by ELSE @]
    /\ queued'      = queued \ {t}
    /\ inflight'    = IF IsMut("plant_deliver_ignores_terminal")
                      THEN inflight ELSE inflight \ TaskAtts(t)

(***************************************************************************)
(* ACTION terminalize: completed from a reply, by attempt, conditional on  *)
(* state running AND current attempt.                                      *)
(* MUTANT stale_attempt_terminalizes: the guard is on state only.          *)
(***************************************************************************)
Terminalize(a) ==
    /\ phase = "up" /\ a \in produced
    /\ tstate[a[1]] = "running"
    /\ (IsMut("stale_attempt_terminalizes") \/ cur[a[1]] = a[2])
    /\ CloseTask(a[1], a[2], "completed", "terminalize")
    /\ att' = [att EXCEPT ![a] = "ended"]
    /\ UNCHANGED <<ctl, client, rec, spirit, logV, asgWritten, dupRefused,
                   decidedUnsent, lateDeliv,
                   idem, tomb, scopeOf, accLogged, termLogged, retired, cur,
                   erased>>

(***************************************************************************)
(* ACTION terminalize_fail: the runner's typed failure, by attempt.        *)
(* MUTANT two_terminal_writers: a second writer ignores a terminal state.  *)
(***************************************************************************)
TerminalizeFail(a) ==
    /\ phase = "up"
    /\ cur[a[1]] = a[2]
    /\ tstate[a[1]] \in ({"running"} \cup
         (IF IsMut("two_terminal_writers") THEN {"completed", "failed"}
          ELSE {}))
    /\ CloseTask(a[1], a[2], "failed", "terminalize_fail")
    /\ att' = [att EXCEPT ![a] = "ended"]
    /\ UNCHANGED <<ctl, client, rec, spirit, logV, asgWritten, dupRefused,
                   decidedUnsent, lateDeliv,
                   idem, tomb, scopeOf, accLogged, termLogged, retired, cur,
                   erased>>

(***************************************************************************)
(* ACTION terminal_append: append-once of the terminal row, then marker.   *)
(***************************************************************************)
TerminalAppend(t) ==
    /\ phase # "down" /\ Terminal(t) /\ ~termLogged[t]
    /\ IF TermRow(t) \in claims
       THEN UNCHANGED <<live, claims, rowsEver, afterLast>>
       ELSE /\ live'      = live \cup {TermRow(t)}
            /\ claims'    = claims \cup {TermRow(t)}
            /\ rowsEver'  = rowsEver \cup {TermRow(t)}
            /\ afterLast' = {}
    /\ termLogged' = [termLogged EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<ctl, client, volat, spirit, accCount, ckpt, hist,
                   idem, tomb, tstate, scopeOf, accLogged, retired, cur, att,
                   result, erased>>

(***************************************************************************)
(* ACTION crash: process memory is lost; the store, the log and the        *)
(* Spirit's work are not.                                                  *)
(***************************************************************************)
Crash ==
    /\ crashes < MaxCrashes
    /\ phase' = "down" /\ crashes' = crashes + 1
    /\ pending' = [x \in Scopes \X Stages |-> 0] /\ queued' = {} /\ inflight' = {} /\ rec' = {}
    /\ UNCHANGED <<runner, rotations, restores, erasures, ckpts, nreq, acked, storeV, spirit,
                   logV, hist>>

(***************************************************************************)
(* ACTION boot: the store opens; which runners register varies per boot.   *)
(***************************************************************************)
Boot ==
    /\ phase = "down" /\ phase' = "recovering"
    /\ runner' \in [Callers -> BOOLEAN]
    /\ UNCHANGED <<crashes, rotations, restores, erasures, ckpts, client, storeV,
                   volat, spirit, logV, hist>>

(***************************************************************************)
(* ACTION recover (pass 1, per task, no runner needed): reads the STORE.   *)
(* Never produces completed or halted.                                     *)
(* MUTANT dispatch_evidence_read_from_frame_id_index: evidence is the row  *)
(*   index, which expiry empties.                                          *)
(* MUTANT log_only_restore_authorises_redelivery: evidence is the live     *)
(*   log, and a missing row authorises sending the same attempt again.     *)
(* MUTANT recovery_completes_from_reply_row: a reply row completes.        *)
(* MUTANT recovered_dispatch_without_assertion_check: no assertion gate.   *)
(* MUTANT recovery_skipped_without_runner: nothing is classified.          *)
(***************************************************************************)
Recover(t) ==
    /\ phase = "recovering" /\ tstate[t] # "none" /\ t \notin rec
    /\ rec' = rec \cup {t}
    /\ LET a == <<t, cur[t]>>
           logEvidence == IsMut("dispatch_evidence_read_from_frame_id_index")
                          \/ IsMut("log_only_restore_authorises_redelivery")
           evidence == IF cur[t] = 0 THEN FALSE
                       ELSE IF logEvidence THEN AsgRow(a) \in live
                       ELSE att[a] = "marked"
       IN
       \/ \* nothing to do
          /\ (Terminal(t)
              \/ (IsMut("recovery_skipped_without_runner") /\ ~HasRunner(t))
              \/ (tstate[t] = "accepted"
                  /\ (~Needs(t)
                      \/ IsMut("recovered_dispatch_without_assertion_check"))))
          /\ UNCHANGED <<storeV, inflight, logV, hist>>
       \/ \* requires_assertion: fail before any recovered dispatch
          /\ Live(t) /\ Needs(t) /\ ~Terminal(t)
          /\ ~(IsMut("recovery_skipped_without_runner") /\ ~HasRunner(t))
          /\ ~IsMut("recovered_dispatch_without_assertion_check")
          /\ tstate'  = [tstate EXCEPT ![t] = "failed"]
          /\ termCnt' = [termCnt EXCEPT ![t] = @ + 1]
          /\ termAtt' = [termAtt EXCEPT ![t] = cur[t]]
          /\ att'     = IF cur[t] > 0 THEN [att EXCEPT ![a] = "ended"] ELSE att
          /\ UNCHANGED <<idem, tomb, scopeOf, accLogged, termLogged, retired,
                         cur, result, erased, inflight, logV, asgWritten,
                         dupRefused, completedBy, decidedUnsent, lateDeliv>>
       \/ \* running: reply row completes it (MUTANT)
          /\ tstate[t] = "running" /\ IsMut("recovery_completes_from_reply_row")
          /\ RepRow(a) \in live
          /\ tstate'      = [tstate EXCEPT ![t] = "completed"]
          /\ termCnt'     = [termCnt EXCEPT ![t] = @ + 1]
          /\ termAtt'     = [termAtt EXCEPT ![t] = cur[t]]
          /\ completedBy' = [completedBy EXCEPT ![t] = "recovery"]
          /\ att'         = [att EXCEPT ![a] = "ended"]
          /\ UNCHANGED <<idem, tomb, scopeOf, accLogged, termLogged, retired,
                         cur, result, erased, inflight, logV, asgWritten,
                         dupRefused, decidedUnsent, lateDeliv>>
       \/ \* running, no evidence the dispatch may have happened
          /\ tstate[t] = "running" /\ ~evidence
          /\ ~(IsMut("recovery_skipped_without_runner") /\ ~HasRunner(t))
          /\ ~(Needs(t) /\ ~IsMut("recovered_dispatch_without_assertion_check"))
          /\ ~(IsMut("recovery_completes_from_reply_row") /\ RepRow(a) \in live)
          /\ decidedUnsent' = decidedUnsent \cup {a}
          /\ IF IsMut("log_only_restore_authorises_redelivery") /\ HasRunner(t) /\ a \in asgWritten
             THEN \* sends the same attempt again and writes its row again
                  /\ inflight'  = inflight \cup {a}
                  /\ live'      = live \cup {AsgRow(a)}
                  /\ rowsEver'  = rowsEver \cup {AsgRow(a)}
                  /\ afterLast' = afterLast \cup {AsgRow(a)}
                  /\ UNCHANGED <<storeV, claims, accCount, ckpt, asgWritten,
                                 dupRefused, termCnt, termAtt, completedBy,
                                 lateDeliv>>
             ELSE /\ att' = [att EXCEPT ![a] = "abandoned"]
                  /\ IF CanRetry(t)
                     THEN /\ tstate' = [tstate EXCEPT ![t] = "accepted"]
                          /\ UNCHANGED <<termCnt, termAtt>>
                     ELSE /\ tstate'  = [tstate EXCEPT ![t] = "failed"]
                          /\ termCnt' = [termCnt EXCEPT ![t] = @ + 1]
                          /\ termAtt' = [termAtt EXCEPT ![t] = cur[t]]
                  /\ UNCHANGED <<idem, tomb, scopeOf, accLogged, termLogged,
                                 retired, cur, result, erased, inflight, logV,
                                 asgWritten, dupRefused, completedBy,
                                 lateDeliv>>
       \/ \* running, a dispatch may have happened: re-run a safe class, else fail
          /\ tstate[t] = "running" /\ evidence
          /\ ~(IsMut("recovery_skipped_without_runner") /\ ~HasRunner(t))
          /\ ~(Needs(t) /\ ~IsMut("recovered_dispatch_without_assertion_check"))
          /\ ~(IsMut("recovery_completes_from_reply_row") /\ RepRow(a) \in live)
          /\ IF IsSafe(t) /\ CanRetry(t)
             THEN /\ att'    = [att EXCEPT ![a] = "interrupted"]
                  /\ tstate' = [tstate EXCEPT ![t] = "accepted"]
                  /\ UNCHANGED <<termCnt, termAtt>>
             ELSE /\ att'     = [att EXCEPT ![a] = "ended"]
                  /\ tstate'  = [tstate EXCEPT ![t] = "failed"]
                  /\ termCnt' = [termCnt EXCEPT ![t] = @ + 1]
                  /\ termAtt' = [termAtt EXCEPT ![t] = cur[t]]
          /\ UNCHANGED <<idem, tomb, scopeOf, accLogged, termLogged, retired,
                         cur, result, erased, inflight, logV, asgWritten,
                         dupRefused, completedBy, decidedUnsent, lateDeliv>>
    /\ UNCHANGED <<ctl, client, queued, spirit>>

(***************************************************************************)
(* ACTION fail_unstarted is realised inside recover and boot_complete: an  *)
(* accepted task with no attempt ends failed without inventing an attempt. *)
(* ACTION boot_complete (pass 2): once, after the last runner registered.  *)
(* A queued task whose Spirit has no runner fails through fail_unstarted.  *)
(***************************************************************************)
BootComplete ==
    /\ phase = "recovering"
    /\ \A t \in Tasks : tstate[t] = "none" \/ t \in rec
    /\ phase' = "up"
    /\ LET unloaded == {t \in Tasks : tstate[t] = "accepted" /\ ~HasRunner(t)}
           q == IF IsMut("recovery_skipped_without_runner") THEN {}
                ELSE IF IsMut("spirit_without_runner_leaves_task_open")
                        /\ \E c \in Callers : runner[c]
                     THEN {}      \* MUTANT: pass 2 runs only if no Spirit has a runner
                     ELSE unloaded
       IN IF q # {}
       THEN /\ tstate'  = [t \in Tasks |-> IF t \in q THEN "failed" ELSE tstate[t]]
            /\ termCnt' = [t \in Tasks |-> IF t \in q THEN termCnt[t] + 1
                                           ELSE termCnt[t]]
            /\ termAtt' = [t \in Tasks |-> IF t \in q THEN cur[t] ELSE termAtt[t]]
       ELSE UNCHANGED <<tstate, termCnt, termAtt>>
    /\ UNCHANGED <<runner, crashes, rotations, restores, erasures, ckpts, client,
                   idem, tomb, scopeOf, accLogged, termLogged, retired, cur,
                   att, result, erased, volat, spirit, logV, asgWritten,
                   dupRefused, completedBy, decidedUnsent, lateDeliv>>

(***************************************************************************)
(* ACTION rotate_and_expire: the live prefix is sealed and its segment     *)
(* expires.  Rows and the frame-id index go; permanent claims stay.        *)
(* MUTANT claim_deleted_at_expiry: the claims go with the rows.            *)
(***************************************************************************)
RotateExpire ==
    /\ phase # "down" /\ rotations < MaxRotations
    /\ rotations' = rotations + 1
    /\ live' = {} /\ afterLast' = {}
    /\ claims' = IF IsMut("claim_deleted_at_expiry") THEN {} ELSE claims
    /\ UNCHANGED <<phase, runner, crashes, restores, erasures, ckpts, client,
                   storeV, volat, spirit, rowsEver, accCount, ckpt, hist>>

(***************************************************************************)
(* ACTION restore_log_alone: while the Host is down an operator restores   *)
(* the log database to the point just after its last acceptance or         *)
(* terminal append (K37).  The store keeps what it committed.  A point     *)
(* that loses a claim the store's marker names is a restore fence and is   *)
(* outside this model.                                                     *)
(***************************************************************************)
RestoreLog ==
    /\ phase = "down" /\ restores < MaxRestores
    /\ live \cap afterLast # {}
    /\ restores' = restores + 1
    /\ live' = live \ afterLast /\ afterLast' = {}
    /\ UNCHANGED <<phase, runner, crashes, rotations, erasures, ckpts, client,
                   storeV, volat, spirit, claims, rowsEver, accCount, ckpt,
                   hist>>

(***************************************************************************)
(* ACTION claim_retirement: a terminal, fully logged task's claims leave.  *)
(***************************************************************************)
RetireClaims(t) ==
    /\ phase # "down" /\ Terminal(t) /\ accLogged[t] /\ termLogged[t]
    /\ ~retired[t]
    /\ claims' = claims \ {AccRow(t), TermRow(t)}
    /\ retired' = [retired EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<ctl, client, volat, spirit, hist,
                   live, rowsEver, accCount, afterLast, ckpt,
                   idem, tomb, tstate, scopeOf, accLogged, termLogged,
                   cur, att, result, erased>>

(***************************************************************************)
(* ACTION checkpoint: a signed head over the log.  Independent: no other   *)
(* action waits for it (AD-10).                                            *)
(* MUTANT checkpoint_covers_uncommitted_row: it also covers acceptance     *)
(*   rows the log has not committed yet.                                   *)
(***************************************************************************)
Staged ==
    IF IsMut("checkpoint_covers_uncommitted_row")
    THEN {AccRow(t) : t \in {u \in Tasks : tstate[u] # "none" /\ accCount[u] = 0}}
    ELSE {}

Checkpoint ==
    /\ phase # "down" /\ ckpts < MaxCheckpoints
    /\ ckpt \cup live \cup Staged # ckpt
    /\ ckpt' = ckpt \cup live \cup Staged
    /\ ckpts' = ckpts + 1
    /\ UNCHANGED <<phase, runner, crashes, rotations, restores, erasures, client, storeV, volat, spirit, live, claims,
                   rowsEver, accCount, afterLast, hist>>

(***************************************************************************)
(* ACTION erase: erasure of a task.  A live task is first made terminal    *)
(* (failed, erased) and its key mapping becomes a tombstone that holds     *)
(* until the replay deadline (which never arrives in this model).          *)
(* MUTANT live_erase_leaves_mapping_without_deadline: the tombstone has    *)
(*   no deadline, so it expires at once.                                   *)
(***************************************************************************)
Erase(t) ==
    /\ phase = "up" /\ erasures < MaxErasures
    /\ tstate[t] # "none" /\ t \notin erased
    /\ erasures' = erasures + 1
    /\ erased'   = erased \cup {t}
    /\ result'   = [result EXCEPT ![t] = FALSE]
    /\ idem'     = [idem EXCEPT ![scopeOf[t]] = Nil]
    /\ tomb'     = [tomb EXCEPT ![scopeOf[t]] =
                      IF IsMut("live_erase_leaves_mapping_without_deadline")
                      THEN "open" ELSE "held"]
    /\ IF Live(t)
       THEN /\ tstate'  = [tstate EXCEPT ![t] = "failed"]
            /\ termCnt' = [termCnt EXCEPT ![t] = @ + 1]
            /\ termAtt' = [termAtt EXCEPT ![t] = cur[t]]
       ELSE UNCHANGED <<tstate, termCnt, termAtt>>
    /\ queued'   = queued \ {t}
    /\ inflight' = IF IsMut("plant_deliver_ignores_terminal")
                   THEN inflight ELSE inflight \ TaskAtts(t)
    /\ UNCHANGED <<phase, runner, crashes, rotations, restores, ckpts, client, rec,
                   scopeOf, accLogged, termLogged, retired, cur, att, spirit,
                   logV, asgWritten, dupRefused, completedBy, decidedUnsent,
                   lateDeliv>>

Next ==
    \/ \E s \in Scopes : ClientRequest(s) \/ StoreCommit(s) \/ Replay(s)
                         \/ Acknowledge(s) \/ AcknowledgeEarly(s)
                         \/ StoreCheck(s) \/ StoreCommitAbsent(s)
                         \/ StoreCommitKey(s) \/ StoreCommitTask(s)
    \/ \E t \in Tasks : AcceptanceAppend(t) \/ Marker(t) \/ Enqueue(t)
                        \/ BeginAttempt(t) \/ TerminalAppend(t) \/ Recover(t)
                        \/ RetireClaims(t) \/ Erase(t)
    \/ \E a \in Attempts : DispatchMarker(a) \/ AssignmentRow(a)
                           \/ MailboxDelivery(a) \/ ReplyProduced(a)
                           \/ Terminalize(a) \/ TerminalizeFail(a)
    \/ Crash \/ Boot \/ BootComplete \/ RotateExpire \/ RestoreLog \/ Checkpoint

Spec == Init /\ [][Next]_vars

TaskSymmetry == Permutations(Tasks)

(***************************************************************************)
(* Invariants: the fourteen of the contract, by name.                      *)
(***************************************************************************)
TypeOK ==
    /\ phase \in {"up", "down", "recovering"}
    /\ tstate \in [Tasks -> {"none", "accepted", "running", "completed", "failed"}]
    /\ att \in [Attempts -> {"none", "prepared", "marked", "abandoned",
                             "interrupted", "ended"}]
    /\ cur \in [Tasks -> 0..MaxAttempts]

\* One mapping per scope that names an existing task of that scope, and no
\* two tasks for one scope (the replay window never elapses here).
unique_scoped_accept ==
    /\ \A s \in Scopes : idem[s] # Nil =>
          (tstate[idem[s]] # "none" /\ scopeOf[idem[s]] = s)
    /\ \A t, u \in Tasks :
          (t # u /\ tstate[t] # "none" /\ tstate[u] # "none")
              => scopeOf[t] # scopeOf[u]

one_acceptance_row_per_task ==
    \A t \in Tasks : accCount[t] <= 1

store_commit_before_acceptance_row ==
    \A t \in Tasks : accCount[t] > 0 => tstate[t] # "none"

acceptance_row_before_assignment_row ==
    \A a \in asgWritten : accCount[a[1]] > 0

assignment_row_before_delivery ==
    delivered \subseteq asgWritten

retry_attempt_is_deliverable ==
    dupRefused = {}

only_current_attempt_terminalizes ==
    \A t \in Tasks : Terminal(t) => termAtt[t] = cur[t]

\* A dispatch the store claims is never treated as unsent, whatever happened to
\* the log (expiry or restore), and a class that may not be re-run is
\* delivered at most once.
claimed_dispatch_survives_expiry ==
    /\ decidedUnsent \cap delivered = {}
    /\ \A t \in Tasks :
          tstate[t] # "none" /\ ~IsSafe(t) =>
              Cardinality({a \in delivered : a[1] = t}) <= 1

one_terminal_per_task ==
    \A t \in Tasks : termCnt[t] <= 1

completed_has_stored_result ==
    \A t \in Tasks : tstate[t] = "completed" /\ t \notin erased => result[t]

recovery_never_completes ==
    \A t \in Tasks : completedBy[t] # "recovery"

no_delivery_after_terminal ==
    ~lateDeliv

checkpoint_covers_committed_rows_only ==
    ckpt \subseteq rowsEver

recovery_classifies_every_task_without_runner ==
    /\ (phase = "up") => \A t \in Tasks : (tstate[t] # "none" /\ ~HasRunner(t)) => ~Live(t)
    /\ \A t \in rec : tstate[t] # "none" /\ Needs(t) => Terminal(t)
    /\ \A a \in Attempts :
          att[a] = "interrupted" => (IsSafe(a[1]) /\ ~Needs(a[1]))

\* An acknowledgement is sent only for a request the store committed.
acknowledged_only_after_commit ==
    \A s \in acked : \E t \in Tasks : tstate[t] # "none" /\ scopeOf[t] = s

\* Independence of the checkpoint (AD-10).  Reachability run: TLC is expected
\* to VIOLATE this, which shows delivery done with the checkpoint behind.
delivery_never_with_checkpoint_behind ==
    \A a \in delivered : AsgRow(a) \in ckpt

=============================================================================
