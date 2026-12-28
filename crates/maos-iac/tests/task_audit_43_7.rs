//! Story 43.7 — a directed task's assignment and reply are journaled as metadata. The delivered frame still carries the
//! text; a shell turn's rows are what they were; a row that cannot be described is not written.

#![forbid(unsafe_code)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_capability::cap_tokens::init_monotonic_base;
use maos_domain::frame::{
    FrameAddress, FramePayload, IacFrame, TaskAssignPayload, TaskCompletePayload,
};
use maos_domain::invariants::i1::{IntentClass, TokenId};
use maos_domain::invariants::i13::IntentLineage;
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::invariants::i8::A2AIntent;
use maos_iac::adapter::mailbox::{
    labelled_reply_route, Mailbox, ReplyLabel, SHELL_REPLY_DESTINATION,
};
use maos_iac::adapter::transparency_log::{FrameFilter, TransparencyLogAdapter};
use maos_iac::adapter::{DirectedTaskDelivery, DrrScheduler, IacBusAdapter, IacRtMetrics};
use maos_spirit_abi::identity::{FrameKind, SpiritId};

const TEXT: &str = "sentinel-task-text";
const ATTEMPT: [u8; 16] = [7; 16];

struct Bus {
    bus: IacBusAdapter,
    log: Arc<TransparencyLogAdapter>,
    mailbox: Arc<Mailbox>,
}

/// The router, writing its rows directly or through the scheduler.
fn bus(scheduled: bool) -> Bus {
    init_monotonic_base();
    let log = Arc::new(TransparencyLogAdapter::open_in_memory(0x43_07));
    let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
    let mut bus = IacBusAdapter::new(Arc::clone(&mailbox), Arc::clone(&log));
    if scheduled {
        let (warnings, _) = tokio::sync::mpsc::unbounded_channel();
        bus = bus.with_drr_scheduler(DrrScheduler::new(Arc::clone(&log), warnings));
    }
    Bus { bus, log, mailbox }
}

fn address(spirit: &str) -> FrameAddress {
    FrameAddress {
        spirit_id: SpiritId::from(spirit),
        host_id: None,
        role: None,
    }
}

fn frame(id: [u8; 16], from: &str, kind: FrameKind, payload: FramePayload) -> IacFrame {
    IacFrame {
        frame_id: id,
        timestamp_ns: 0,
        logical_clock: 0,
        from: address(from),
        to: [address("worker")].into_iter().collect(),
        kind,
        intent: IntentClass::Standard,
        payload,
        auto_marker: FrameOrigin::HumanAuthored,
        consent_envelope: None,
        intent_lineage: IntentLineage::new(vec![A2AIntent::new("standard")]),
    }
}

fn assign_payload() -> FramePayload {
    FramePayload::TaskAssign(TaskAssignPayload {
        goal: TEXT.to_owned(),
        scope: Vec::new(),
        success_criteria: "Answer the operator's shell message".into(),
        posture_preferences: Default::default(),
        prior_distillate_ref: None,
    })
}

fn assignment() -> IacFrame {
    frame(
        ATTEMPT,
        SHELL_REPLY_DESTINATION,
        FrameKind::TaskAssign,
        assign_payload(),
    )
}

fn delivery() -> DirectedTaskDelivery {
    DirectedTaskDelivery {
        task_id: "01TASK".into(),
        attempt_id: ATTEMPT,
    }
}

fn rows(log: &TransparencyLogAdapter) -> Vec<Vec<u8>> {
    log.query_frames(FrameFilter::default())
        .expect("read the log")
        .into_iter()
        .map(|row| row.payload_redacted)
        .collect()
}

fn json(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).expect("a JSON row")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_assignment_row_is_metadata_and_the_delivered_frame_keeps_the_text() {
    for scheduled in [false, true] {
        let world = bus(scheduled);
        let mut worker = world.mailbox.register_spirit("worker").unwrap();
        world
            .bus
            .deliver_directed_task(assignment(), &delivery())
            .await
            .expect("deliver");
        let written = rows(&world.log);
        assert_eq!(written.len(), 1, "scheduled={scheduled}");
        assert_eq!(
            json(&written[0]),
            serde_json::json!({ "TaskAssign": {
                "attempt_id": ulid::Ulid::from_bytes(ATTEMPT).to_string(),
                "len": TEXT.len(),
                "scope_count": 0,
            }}),
            "scheduled={scheduled}"
        );
        let (_, delivered) = worker.try_recv().unwrap().expect("delivered");
        assert!(
            matches!(&delivered.payload, FramePayload::TaskAssign(p) if p.goal == TEXT),
            "scheduled={scheduled}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shell_turns_assignment_row_is_the_whole_payload() {
    for scheduled in [false, true] {
        let world = bus(scheduled);
        let _worker = world.mailbox.register_spirit("worker").unwrap();
        world
            .bus
            .deliver_typed(assignment(), 0, None)
            .await
            .expect("deliver");
        assert_eq!(
            rows(&world.log),
            vec![serde_json::to_vec(&assign_payload()).unwrap()],
            "scheduled={scheduled}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_named_attempts_assignment_from_the_host_is_accepted() {
    let mismatched = DirectedTaskDelivery {
        attempt_id: [8; 16],
        ..delivery()
    };
    let not_an_assignment = frame(
        ATTEMPT,
        SHELL_REPLY_DESTINATION,
        FrameKind::TelemetryEvent,
        assign_payload(),
    );
    let from_a_spirit = frame(ATTEMPT, "guest", FrameKind::TaskAssign, assign_payload());
    for (label, frame, delivery) in [
        ("another attempt", assignment(), mismatched),
        ("another kind", not_an_assignment, delivery()),
        ("another sender", from_a_spirit, delivery()),
    ] {
        let world = bus(false);
        let mut worker = world.mailbox.register_spirit("worker").unwrap();
        assert!(
            world
                .bus
                .deliver_directed_task(frame, &delivery)
                .await
                .is_err(),
            "{label}"
        );
        assert!(rows(&world.log).is_empty(), "{label}");
        assert!(worker.try_recv().unwrap().is_none(), "{label}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_reply_row_holds_a_length_and_a_shell_reply_row_the_answer() {
    for (label, metadata) in [(ReplyLabel::Task, true), (ReplyLabel::Shell, false)] {
        let world = bus(false);
        let guest = SpiritId::from("guest");
        let payload = FramePayload::TaskComplete(TaskCompletePayload {
            result: "sentinel-answer".into(),
        });
        let (route, mut answer) = labelled_reply_route(
            label,
            ATTEMPT,
            guest,
            41,
            Instant::now() + Duration::from_secs(30),
        );
        let mut reply = frame([9; 16], "guest", FrameKind::TaskComplete, payload.clone());
        reply.to = [address(SHELL_REPLY_DESTINATION)].into_iter().collect();
        reply.auto_marker = FrameOrigin::SpiritAuto;
        world
            .bus
            .deliver_shell_reply(reply, 41, TokenId([3; 16]), &route, ATTEMPT)
            .await
            .expect("reply");
        assert_eq!(answer.try_recv().unwrap().result, "sentinel-answer");
        let written = rows(&world.log);
        if metadata {
            assert_eq!(
                json(&written[0]),
                serde_json::json!({ "TaskComplete": { "len": "sentinel-answer".len() } })
            );
        } else {
            assert_eq!(written[0], serde_json::to_vec(&payload).unwrap());
        }
    }
}

mod task_audit {
    use super::*;

    /// A frame that says it assigns a task and carries something the projection cannot describe.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn unknown_payload_shape_refuses_the_write() {
        for scheduled in [false, true] {
            let world = bus(scheduled);
            let mut worker = world.mailbox.register_spirit("worker").unwrap();
            let odd = frame(
                ATTEMPT,
                SHELL_REPLY_DESTINATION,
                FrameKind::TaskAssign,
                FramePayload::TaskComplete(TaskCompletePayload {
                    result: TEXT.to_owned(),
                }),
            );
            assert!(world
                .bus
                .deliver_directed_task(odd, &delivery())
                .await
                .is_err());
            assert!(rows(&world.log).is_empty(), "scheduled={scheduled}");
            assert!(
                worker.try_recv().unwrap().is_none(),
                "scheduled={scheduled}"
            );
        }
    }
}
