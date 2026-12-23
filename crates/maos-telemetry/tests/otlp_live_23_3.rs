#![forbid(unsafe_code)]

//! Story 23-3 AC5(a) — a collector that accepts a request and never answers cannot stall the
//! delivery path. The real `OtlpHttpSpanExporter` sits behind a port that blocks until the
//! test releases it; frames are delivered from the calling thread and every delivery must
//! return (proved by a channel with a liveness bound, not by elapsed time), the overflow being counted as dropped.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use maos_domain::ports::trace_sink::{IacFrameSpanAttrs, TraceSink};
use maos_telemetry::{OtelTraceSink, OtelTraceSinkConfig, OtlpHttpConfig, OtlpHttpSpanExporter};

const QUEUE_CAPACITY: usize = 4;
const OVERFLOW: usize = 3;
/// Generous liveness bound, never an assertion about speed.
const LIVENESS_BOUND: Duration = Duration::from_secs(60);

/// Accepts every request and answers none until [`BlockingIo::release`].
struct BlockingIo {
    state: Mutex<(usize, bool)>, // (requests entered, released)
    cv: Condvar,
}

impl BlockingIo {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new((0, false)),
            cv: Condvar::new(),
        })
    }

    fn entered(&self) -> usize {
        self.state.lock().unwrap().0
    }

    fn release(&self) {
        self.state.lock().unwrap().1 = true;
        self.cv.notify_all();
    }
}

impl IoSubsystemPort for BlockingIo {
    fn http_get(&self, _url: &str) -> Result<Vec<u8>, IoError> {
        Err(IoError::Transport("unused".into()))
    }

    fn http_post(&self, _u: &str, _b: &[u8], _h: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        Err(IoError::Transport("unused".into()))
    }

    fn http_post_exchange(
        &self,
        _url: &str,
        _body: &[u8],
        _headers: &[(&str, &str)],
        _response_header: &str,
    ) -> Result<HttpExchange, IoError> {
        let mut state = self.state.lock().unwrap();
        state.0 += 1;
        self.cv.notify_all();
        while !state.1 {
            state = self.cv.wait(state).unwrap();
        }
        Ok(HttpExchange {
            status: 200,
            body: b"{}".to_vec(),
            header: None,
        })
    }

    fn never_follows_redirects(&self) -> bool {
        true
    }
}

fn deliver(sink: &OtelTraceSink, n: usize) {
    let mut frame_id = [0u8; 16];
    frame_id[0] = u8::try_from(n).unwrap();
    drop(sink.iac_frame_span(IacFrameSpanAttrs {
        frame_id,
        kind: "task_assign",
        intent: "standard",
    }));
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_collector_that_never_answers_never_blocks_delivery_and_overflow_is_counted() {
    let io = BlockingIo::new();
    let cfg = OtlpHttpConfig::new("http://127.0.0.1:4318/", "maos", "host-1").unwrap();
    let exporter =
        OtlpHttpSpanExporter::new(maos_domain::outbound::fixture::policed(io.clone()), cfg);
    let (sink, probe) = OtelTraceSink::with_bounded_channel(
        exporter,
        OtelTraceSinkConfig {
            service_name: "maos-test".into(),
            service_instance_id: "test-instance-1".into(),
        },
        QUEUE_CAPACITY,
    );

    // One frame occupies the export worker: the real exporter is now inside the port's POST,
    // which never answers. Everything delivered after this point meets a full pipeline.
    deliver(&sink, 0);
    wait_for("the exporter to enter the blocked POST", || {
        io.entered() == 1
    });

    // QUEUE_CAPACITY frames fill the queue, OVERFLOW more cannot be queued. The deliveries run
    // on a helper thread and report each return through a channel, so a delivery that waits on
    // the exporter fails this test with a liveness timeout instead of hanging the binary. No
    // elapsed time is asserted: the bound below only separates "returned" from "never returns".
    // Bug guarded: a delivery that waits on the exporter (a blocking queue, a flush on drop).
    let sink = Arc::new(sink);
    let (returned_tx, returned_rx) = std::sync::mpsc::channel::<usize>();
    let deliverer = {
        let sink = Arc::clone(&sink);
        std::thread::spawn(move || {
            for n in 1..=(QUEUE_CAPACITY + OVERFLOW) {
                deliver(&sink, n);
                if returned_tx.send(n).is_err() {
                    return;
                }
            }
        })
    };
    for expected in 1..=(QUEUE_CAPACITY + OVERFLOW) {
        let n = returned_rx
            .recv_timeout(LIVENESS_BOUND)
            .unwrap_or_else(|_| {
                panic!("delivery {expected} never returned: it waits on the exporter")
            });
        assert_eq!(n, expected, "deliveries return in order");
    }
    deliverer.join().expect("the delivering thread panicked");
    assert_eq!(
        io.entered(),
        1,
        "the blocked POST is still the only request"
    );
    assert_eq!(probe.drop_count(), OVERFLOW as u64);
    assert_eq!(sink.drop_count(), OVERFLOW as u64);
    assert_eq!(probe.exported_spans(), 0, "nothing was acknowledged yet");

    // Releasing the collector drains the in-flight frame and the queued ones.
    io.release();
    wait_for("the queue to drain", || {
        probe.exported_spans() == 1 + QUEUE_CAPACITY
    });
    assert_eq!(probe.drop_count(), OVERFLOW as u64);
}
