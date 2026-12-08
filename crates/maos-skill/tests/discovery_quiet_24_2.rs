//! Story 24.2 round 1 — the status projection of skill discovery is silent (no path, no parser
//! excerpt is ever logged) and reports read failures as structured codes.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use maos_skill::{discover_skills_quiet, DiscoveryFault};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

#[derive(Default)]
struct Capture {
    events: Arc<std::sync::Mutex<Vec<String>>>,
    spans: AtomicUsize,
}

struct Text<'a>(&'a mut String);
impl Visit for Text<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.push_str(&format!("{}={value:?} ", field.name()));
    }
}

impl Subscriber for Capture {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(self.spans.fetch_add(1, Ordering::SeqCst) as u64 + 1)
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, event: &Event<'_>) {
        let mut line = String::new();
        event.record(&mut Text(&mut line));
        self.events.lock().unwrap().push(line);
    }
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

/// **Plant P12:** `discovery.rs`, `discover_skills_quiet`: `scan(roots, false)` → `scan(roots, true)`.
#[test]
fn the_quiet_projection_logs_nothing_and_counts_malformed_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("broken.md"),
        "---\nid = 'LEAK-EXCERPT-24-2'\nnope\n---\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("unreadable.md"), [0xff, 0xfe]).unwrap();
    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let capture = Capture {
        events: Arc::clone(&events),
        ..Capture::default()
    };
    let missing = dir.path().join("absent");
    let outcome = tracing::subscriber::with_default(capture, || {
        discover_skills_quiet(&[dir.path().to_path_buf(), missing])
    });
    assert!(
        events.lock().unwrap().is_empty(),
        "nothing is logged: {:?}",
        events.lock().unwrap()
    );
    assert_eq!(outcome.malformed, 1);
    assert_eq!(outcome.faults, [DiscoveryFault::UnreadableFile]);
    assert!(outcome.discovered.is_empty());
}
