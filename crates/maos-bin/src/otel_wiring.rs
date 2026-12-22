//! Operator-owned OTLP configuration. No resolver or credential store is touched when off.

use std::ffi::OsStr;

#[derive(Debug, thiserror::Error)]
pub(crate) enum BootError {
    #[cfg(not(feature = "online-adapters"))]
    #[error("otlp_endpoint_unsupported_build: MAOS_OTLP_ENDPOINT requires online-adapters")]
    Unsupported,
    #[cfg(feature = "online-adapters")]
    #[error("otlp_endpoint_refused: {0}")]
    Refused(&'static str),
    /// The endpoint, as shown (scheme, host and port; never userinfo, path or query), and why.
    #[cfg(feature = "online-adapters")]
    #[error("otlp_endpoint_refused: {0}")]
    EndpointRefused(String),
}

pub(crate) struct Endpoint {
    #[cfg(feature = "online-adapters")]
    base_url: String,
    /// What `MAOS_OTLP_ALLOW_PRIVATE` admits for the class (strict without it).
    #[cfg(feature = "online-adapters")]
    flags: maos_domain::outbound::OutboundPolicy,
    #[cfg(feature = "online-adapters")]
    declarations: maos_domain::outbound_declaration::Declarations,
}

impl Endpoint {
    pub(crate) fn from_env(
        declarations: &maos_domain::outbound_declaration::Declarations,
    ) -> Result<Option<Self>, BootError> {
        let Some(raw) = std::env::var_os("MAOS_OTLP_ENDPOINT") else {
            return Ok(None);
        };
        // Set but empty or whitespace is the same as unset (a blanked variable in a unit file).
        if raw.to_str().is_some_and(|value| value.trim().is_empty()) {
            return Ok(None);
        }
        Self::configured(&raw, declarations).map(Some)
    }

    #[cfg(not(feature = "online-adapters"))]
    fn configured(
        _: &OsStr,
        _: &maos_domain::outbound_declaration::Declarations,
    ) -> Result<Self, BootError> {
        Err(BootError::Unsupported)
    }

    #[cfg(feature = "online-adapters")]
    fn configured(
        raw: &OsStr,
        declarations: &maos_domain::outbound_declaration::Declarations,
    ) -> Result<Self, BootError> {
        Self::vet(
            raw,
            maos_bin::outbound_io::otlp_allow_private(
                std::env::var_os("MAOS_OTLP_ALLOW_PRIVATE").as_deref(),
            ),
            declarations,
            &maos_bin::bounded_resolver::system,
        )
    }

    #[cfg(feature = "online-adapters")]
    fn vet<R: maos_domain::outbound::ResolveHost>(
        raw: &OsStr,
        allow_private: bool,
        declarations: &maos_domain::outbound_declaration::Declarations,
        resolver: &impl Fn() -> R,
    ) -> Result<Self, BootError> {
        use maos_domain::outbound::Allowance;
        use maos_domain::outbound_declaration::OutboundClass;

        let raw_text = raw.to_str().unwrap_or_default();
        let url = url::Url::parse(raw_text.trim())
            .ok()
            .ok_or(BootError::Refused("invalid endpoint URL"))?;
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(BootError::EndpointRefused(format!(
                "{}: the endpoint cannot contain userinfo, query or fragment",
                maos_bin::outbound_io::shown_endpoint(raw_text)
            )));
        }
        // The flag keeps what it admitted (private ranges, plain http to a loopback literal);
        // without it the class is strict and a declaration admits its exact endpoint.
        let flags = maos_bin::outbound_io::flag_policy(allow_private);
        let vetted = Allowance::new(flags, declarations.for_class(OutboundClass::Otlp))
            .vet_url(url.as_str(), &resolver())
            .map_err(|refusal| {
                BootError::EndpointRefused(maos_bin::outbound_io::refusal_text(
                    OutboundClass::Otlp,
                    raw_text,
                    refusal,
                ))
            })?;
        Ok(Self {
            base_url: vetted.as_str().to_owned(),
            flags,
            declarations: declarations.clone(),
        })
    }

    #[cfg(feature = "online-adapters")]
    pub(crate) fn base_url(&self) -> &str {
        &self.base_url
    }
}

/// Backoff before a batch whose export failed retryably is offered again: 500 ms for the first
/// failure (`attempt` 0), doubling, capped at 30 s.
#[cfg(any(test, feature = "online-adapters"))]
fn next_retry_delay(attempt: u32) -> std::time::Duration {
    use std::time::Duration;
    Duration::from_millis(500u64 << attempt.min(7)).min(Duration::from_secs(30))
}

#[cfg(feature = "online-adapters")]
fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX)
        })
}

/// How long dropping the guard waits for the export thread. A thread inside a blocking export
/// is bounded by the transport's own request timeouts; past this bound it is detached (it
/// sees the cancelled token on return and ends by itself) so the request runtime never waits.
#[cfg(feature = "online-adapters")]
const SHUTDOWN_BOUND: std::time::Duration = std::time::Duration::from_secs(2);

/// Owns the `otel-export` thread: dropping it cancels the loop and joins it for at most
/// [`SHUTDOWN_BOUND`].
#[cfg(feature = "online-adapters")]
pub(crate) struct ExporterGuard {
    cancel: tokio_util::sync::CancellationToken,
    finished: std::sync::mpsc::Receiver<()>,
    worker: Option<std::thread::JoinHandle<()>>,
}

#[cfg(feature = "online-adapters")]
impl Drop for ExporterGuard {
    fn drop(&mut self) {
        self.cancel.cancel();
        // The thread owns the only sender and drops it as its last act.
        if matches!(
            self.finished.recv_timeout(SHUTDOWN_BOUND),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        ) {
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }
}

/// The export loop's body, one pass at a time, over injected ports so that every rule in it
/// (settling, backoff, the retry classification, the sleep rule) runs in a unit test.
#[cfg(feature = "online-adapters")]
mod drive {
    use std::collections::BTreeMap;
    use std::time::Instant;

    use maos_telemetry::durable_projection::{AuditSource, Counters, Journal, Projector};
    use maos_telemetry::{
        GenAiProjection, OtlpExportError, OtlpExportStats, OtlpHttpSpanExporter, ProjectedSpan,
    };

    use super::next_retry_delay;

    /// The one call of the exporter the loop makes.
    pub(super) trait ExportProjected {
        fn export(&self, spans: &[ProjectedSpan]) -> Result<usize, OtlpExportError>;
    }

    impl ExportProjected for OtlpHttpSpanExporter {
        fn export(&self, spans: &[ProjectedSpan]) -> Result<usize, OtlpExportError> {
            self.export_projected(spans)
        }
    }

    /// What the projection of the exported batches counted (they are not projector counters).
    #[derive(Debug, Default, Clone, PartialEq, Eq)]
    pub(super) struct ProjectionTotals {
        pub unpaired_cost_rows: u64,
        pub unpaired_calls: u64,
        pub invalid_cost_rows: u64,
        pub rejected_labels: u64,
        pub malformed_intents: u64,
        pub duplicate_rows: u64,
    }

    impl ProjectionTotals {
        fn add(&mut self, projection: &GenAiProjection) {
            self.unpaired_cost_rows += projection.unpaired_cost_rows;
            self.unpaired_calls += projection.unpaired_calls;
            self.invalid_cost_rows += projection.invalid_cost_rows;
            self.rejected_labels += projection.rejected_labels;
            self.malformed_intents += projection.malformed_intents;
            self.duplicate_rows += projection.duplicate_rows;
        }
    }

    /// The loop's own state across passes.
    #[derive(Debug, Default)]
    pub(super) struct DriveState {
        /// Per-batch backoff: seq -> (failures so far, earliest next export). An entry exists
        /// exactly while the batch is held for a retry; it is bounded by the unacknowledged
        /// batches the projector allows.
        retry: BTreeMap<u64, (u32, Instant)>,
        /// Reader failures (an unreadable segment, a cursor write refused) are counted and
        /// reported: export stopping must never show as a row of zeros.
        pub reader_errors: u64,
        /// Settle failures: an acknowledgement or park whose journal or cursor write failed.
        pub settle_errors: u64,
        pub projection: ProjectionTotals,
    }

    impl DriveState {
        /// `(batches held for a retry, the highest attempt count among them)`.
        pub fn held(&self) -> (usize, u32) {
            (
                self.retry.len(),
                self.retry.values().map(|(n, _)| *n).max().unwrap_or(0),
            )
        }

        /// Park `seq` (a refusal waiting cannot change, or a batch nothing can deliver); the
        /// loss is journaled, typed, before the cursor passes it. Returns 1 when released.
        /// A journal failure is counted here and retried by the projector's next poll.
        fn park(
            &mut self,
            projector: &mut Projector,
            journal: Journal<'_>,
            seq: u64,
            reason: &str,
        ) -> usize {
            self.retry.remove(&seq);
            match projector.park(seq, journal, reason) {
                Ok(true) => 1,
                Ok(false) => 0,
                Err(_) => {
                    self.settle_errors += 1;
                    0
                }
            }
        }
    }

    /// What one pass did.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) struct Pass {
        /// Batches acknowledged or parked in this pass.
        pub settled: usize,
        /// The scan reached the end of the stream (or could not read at all).
        pub caught_up: bool,
    }

    impl Pass {
        /// The loop sleeps only when the scan has nothing more to read and nothing was
        /// settled. A scan that is behind never waits because a batch is backing off (that
        /// batch is handed back unsent each pass and costs nothing), and a batch that is
        /// backing off alone never spins the loop: it settles nothing on a caught-up scan.
        pub fn sleeps(self) -> bool {
            self.caught_up && self.settled == 0
        }
    }

    /// One pass: poll once and settle every batch the projector offers.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn drive_once(
        projector: &mut Projector,
        source: &dyn AuditSource,
        exporter: &dyn ExportProjected,
        journal: Journal<'_>,
        state: &mut DriveState,
        clock: &dyn Fn() -> Instant,
        now_ns: u64,
        cancelled: &dyn Fn() -> bool,
    ) -> Pass {
        let page = match projector.poll(source, journal, now_ns) {
            Ok(page) => page,
            Err(_) => {
                state.reader_errors += 1;
                return Pass {
                    settled: 0,
                    caught_up: true,
                };
            }
        };
        let mut settled = 0;
        for batch in page.batches {
            if cancelled() {
                return Pass {
                    settled,
                    caught_up: true,
                };
            }
            let seq = batch.seq;
            if state
                .retry
                .get(&seq)
                .is_some_and(|(_, not_before)| clock() < *not_before)
            {
                // Backing off: hand it back unsent and look at the others.
                projector.nack(seq);
                continue;
            }
            // A batch nothing can deliver is parked and journaled: one left in flight pins
            // the cursor until restart, and 32 stop the projector.
            let projection = match batch.project() {
                Ok(projection) => projection,
                Err(_) => {
                    settled += state.park(projector, journal, seq, "projection_failed");
                    continue;
                }
            };
            let Some(trace) = projection.traces.first() else {
                settled += state.park(projector, journal, seq, "projection_empty");
                continue;
            };
            // The call blocks until the collector answers; it is bounded by the transport's
            // connect/request timeouts, so a hung collector delays this thread (never the
            // request runtime) by at most that bound.
            match exporter.export(&trace.spans) {
                Ok(_) => {
                    // The projector retains a successful acknowledgement in memory if fsync
                    // fails; its next poll retries only the cursor write.
                    state.retry.remove(&seq);
                    state.projection.add(&projection);
                    match projector.acknowledge(seq) {
                        Ok(_) => settled += 1,
                        Err(_) => state.settle_errors += 1,
                    }
                }
                Err(OtlpExportError::PartialRejection { .. }) => {
                    // OTLP disallows re-sending a partial-success response. Record the loss
                    // before allowing the cursor to pass it.
                    state.projection.add(&projection);
                    settled += state.park(projector, journal, seq, "partial_rejection");
                }
                Err(error) if error.retryable() => {
                    let attempt = state.retry.get(&seq).map_or(0, |(n, _)| *n);
                    state.retry.insert(
                        seq,
                        (
                            attempt.saturating_add(1),
                            clock() + next_retry_delay(attempt),
                        ),
                    );
                    projector.nack(seq);
                }
                Err(error) => {
                    // A refusal waiting cannot change (a request the collector will not
                    // take, an answer that is not an acknowledgement).
                    state.projection.add(&projection);
                    let reason = error.park_reason().unwrap_or("otlp_refused");
                    settled += state.park(projector, journal, seq, reason);
                }
            }
        }
        Pass {
            settled,
            caught_up: page.caught_up,
        }
    }

    /// The 30-second operator line: every counter of the exporter, the projector, the
    /// projection and the loop. The destructurings are exhaustive on purpose: a counter added
    /// to any of them does not compile until it is reported here.
    pub(super) fn status_line(
        drops: u64,
        stats: &OtlpExportStats,
        counters: &Counters,
        pending_parks: usize,
        state: &DriveState,
    ) -> String {
        let OtlpExportStats {
            requests,
            exported_spans,
            export_errors,
            failed_spans,
            redirects_refused,
            malformed_acks,
            rejected_spans,
            filtered_spans,
            filtered_attrs,
        } = *stats;
        let Counters {
            scanned_rows,
            unattributed_rows,
            malformed_rows,
            truncated_rows,
            unmatched_terminals,
            duplicate_accepts,
            lapsed_tasks,
            inverted_windows,
            gaps,
            cursor_resets,
            floor_lapses,
            parked_batches,
            acked_evictions,
            skipped_acknowledged_tasks,
            floor_timer_write_failures,
        } = counters.clone();
        let ProjectionTotals {
            unpaired_cost_rows: proj_unpaired_cost_rows,
            unpaired_calls: proj_unpaired_calls,
            invalid_cost_rows: proj_invalid_cost_rows,
            rejected_labels: proj_rejected_labels,
            malformed_intents: proj_malformed_intents,
            duplicate_rows: proj_duplicate_rows,
        } = state.projection.clone();
        let (held_batches, max_attempt) = state.held();
        let fields: [(&str, u64); 36] = [
            ("drops", drops),
            ("requests", requests),
            ("exported_spans", exported_spans),
            ("export_errors", export_errors),
            ("failed_spans", failed_spans),
            ("redirects_refused", redirects_refused),
            ("malformed_acks", malformed_acks),
            ("rejected_spans", rejected_spans),
            ("filtered_spans", filtered_spans),
            ("filtered_attrs", filtered_attrs),
            ("scanned_rows", scanned_rows),
            ("unattributed_rows", unattributed_rows),
            ("malformed_rows", malformed_rows),
            ("truncated_rows", truncated_rows),
            ("unmatched_terminals", unmatched_terminals),
            ("duplicate_accepts", duplicate_accepts),
            ("lapsed_tasks", lapsed_tasks),
            ("inverted_windows", inverted_windows),
            ("gaps", gaps),
            ("cursor_resets", cursor_resets),
            ("floor_lapses", floor_lapses),
            ("parked_batches", parked_batches),
            ("acked_evictions", acked_evictions),
            ("skipped_acknowledged_tasks", skipped_acknowledged_tasks),
            ("floor_timer_write_failures", floor_timer_write_failures),
            ("proj_unpaired_cost_rows", proj_unpaired_cost_rows),
            ("proj_unpaired_calls", proj_unpaired_calls),
            ("proj_invalid_cost_rows", proj_invalid_cost_rows),
            ("proj_rejected_labels", proj_rejected_labels),
            ("proj_malformed_intents", proj_malformed_intents),
            ("proj_duplicate_rows", proj_duplicate_rows),
            ("held_batches", held_batches as u64),
            ("max_attempt", u64::from(max_attempt)),
            ("pending_parks", pending_parks as u64),
            ("reader_errors", state.reader_errors),
            ("settle_errors", state.settle_errors),
        ];
        let mut line = String::from("maos: otlp");
        for (name, value) in fields {
            line.push_str(&format!(" {name}={value}"));
        }
        line
    }
}

#[cfg(feature = "online-adapters")]
#[allow(clippy::too_many_arguments)]
pub(crate) fn install(
    endpoint: Endpoint,
    secrets: &dyn maos_domain::ports::SecretStore,
    iac: &maos_iac::adapter::IacBusAdapter,
    log: std::sync::Arc<maos_iac::TransparencyLogAdapter>,
    audit_path: &std::path::Path,
    pids: std::sync::Arc<std::sync::RwLock<std::collections::BTreeMap<String, u32>>>,
    floor: maos_bin::audit_rotation::RotationFloor,
    cancel: tokio_util::sync::CancellationToken,
) -> Result<ExporterGuard, BootError> {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use maos_telemetry::durable_projection::{
        iac_source::IacAuditSource, CursorStore, JournalEvent, Limits, Projector,
    };
    use maos_telemetry::{
        OtelTraceSink, OtelTraceSinkConfig, OtlpHttpConfig, OtlpHttpSpanExporter,
    };

    // A fresh random 128-bit value per boot. It is deliberately not the boot nonce, which is an
    // input of capability token ids and must not be published to a collector.
    let mut instance = [0u8; 16];
    getrandom::fill(&mut instance)
        .map_err(|_| BootError::Refused("service instance id unavailable"))?;
    let instance_id: String = instance.iter().map(|byte| format!("{byte:02x}")).collect();
    let mut config = OtlpHttpConfig::new(endpoint.base_url(), "maos", &instance_id)
        .map_err(|_| BootError::Refused("invalid collector configuration"))?;
    let bearer = secrets
        .get(maos_domain::ports::SecretKey::OtlpBearer)
        .map_err(|_| BootError::Refused("collector credential unavailable"))?;
    if let Some(bearer) = bearer.as_deref() {
        config = config
            .with_bearer(bearer.trim_matches(|c: char| c.is_ascii_whitespace()))
            .map_err(|_| BootError::Refused("invalid collector credential"))?;
    }
    let transport = maos_bin::outbound_io::for_class(
        maos_domain::outbound_declaration::OutboundClass::Otlp,
        &endpoint.declarations,
        maos_bin::bounded_resolver::system(),
        endpoint.flags,
        maos_bin::outbound_io::Inner::TimedHttp(maos_secrets::timed_http::Timeouts::default()),
    );
    let exporter = OtlpHttpSpanExporter::new(transport, config);
    let source = IacAuditSource::new(
        Arc::clone(&log),
        Arc::new(move |spirit| pids.read().ok()?.get(spirit).copied()),
    );
    let journal = move |event: &JournalEvent| {
        let fields: std::collections::BTreeMap<_, _> = event
            .fields
            .iter()
            .map(|(key, value)| (*key, value.as_str()))
            .collect();
        let payload = serde_json::to_vec(&fields)
            .map_err(|_| "invalid telemetry journal event".to_owned())?;
        log.try_append_telemetry_event(event.intent, None, &payload)
            .map(|_| ())
            .map_err(|_| "telemetry journal write failed".to_owned())
    };
    let store = match maos_bin::purge::otel_cursor_path(audit_path) {
        Some(cursor) => CursorStore::at(cursor, endpoint.base_url()),
        None => CursorStore::refused_at(audit_path.to_path_buf(), endpoint.base_url()),
    };
    let mut projector = Projector::open(store, &source, Limits::default(), &journal, now_ns())
        .map_err(|_| BootError::Refused("durable telemetry reader unavailable"))?;
    floor.publish(projector.committed().insertion_id);

    let sink = Arc::new(OtelTraceSink::new(
        exporter.clone(),
        OtelTraceSinkConfig {
            service_name: "maos".into(),
            service_instance_id: instance_id,
        },
    ));
    iac.install_trace_sink(sink.clone())
        .map_err(|_| BootError::Refused("IAC trace sink already installed"))?;

    // Static line: no endpoint, credential or instance id in it.
    eprintln!("maos: otlp exporter installed");
    let (finished_tx, finished) = std::sync::mpsc::channel::<()>();
    let loop_cancel = cancel.clone();
    let worker = std::thread::Builder::new()
        .name("otel-export".into())
        .spawn(move || {
            let _finished = finished_tx;
            let cancel = loop_cancel;
            let mut last_report = Instant::now();
            let mut state = drive::DriveState::default();
            while !cancel.is_cancelled() {
                if projector
                    .rotation_floor(&source, &journal, now_ns())
                    .map(|decision| floor.publish(decision.external_floor()))
                    .is_err()
                {
                    state.reader_errors += 1;
                }
                let pass = drive::drive_once(
                    &mut projector,
                    &source,
                    &exporter,
                    &journal,
                    &mut state,
                    &Instant::now,
                    now_ns(),
                    &|| cancel.is_cancelled(),
                );
                if last_report.elapsed() >= Duration::from_secs(30) {
                    eprintln!(
                        "{}",
                        drive::status_line(
                            sink.drop_count(),
                            &exporter.stats(),
                            projector.counters(),
                            projector.pending_parks(),
                            &state,
                        )
                    );
                    last_report = Instant::now();
                }
                // Sleep in short slices so a cancellation is seen promptly.
                if pass.sleeps() {
                    let until = Instant::now() + Duration::from_millis(500);
                    while !cancel.is_cancelled() && Instant::now() < until {
                        std::thread::sleep(Duration::from_millis(25));
                    }
                }
            }
        })
        .map_err(|_| BootError::Refused("export thread unavailable"))?;
    Ok(ExporterGuard {
        cancel,
        finished,
        worker: Some(worker),
    })
}

#[cfg(all(test, feature = "online-adapters"))]
mod tests {
    use super::*;
    use maos_domain::outbound::{ResolveFailed, ResolveHost};
    use maos_domain::outbound_declaration::Declarations;
    use std::net::IpAddr;

    struct LiteralOnly;

    impl ResolveHost for LiteralOnly {
        fn resolve(&self, _: &str, _: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
            panic!("literal cases must not perform name resolution")
        }
    }

    #[test]
    fn otlp_endpoint_policy_separates_local_http_from_opted_in_private_https() {
        let none = Declarations::default();
        let vet = |url, allow| Endpoint::vet(OsStr::new(url), allow, &none, &|| LiteralOnly);
        // Plain http to a loopback literal needs the flag or a declaration (Q3 A).
        assert!(vet("http://127.0.0.1:4318", false).is_err());
        assert_eq!(
            vet("http://127.0.0.1:4318", true).unwrap().base_url(),
            "http://127.0.0.1:4318/"
        );
        let declared = Declarations::parse("otlp=http://127.0.0.1:4318").unwrap();
        let by_declaration =
            |url| Endpoint::vet(OsStr::new(url), false, &declared, &|| LiteralOnly).is_ok();
        assert!(by_declaration("http://127.0.0.1:4318"));
        assert!(!by_declaration("http://127.0.0.1:4319"));
        let other_class = Declarations::parse("kms=http://127.0.0.1:4318").unwrap();
        assert!(Endpoint::vet(
            OsStr::new("http://127.0.0.1:4318"),
            false,
            &other_class,
            &|| LiteralOnly
        )
        .is_err());
        assert!(vet("https://192.168.1.9:4318", false).is_err());
        assert!(vet("https://192.168.1.9:4318", true).is_ok());
        assert!(vet("http://192.168.1.9:4318", true).is_err());
        assert!(vet("https://169.254.1.9:4318", true).is_err());
        let error = vet("https://secret@8.8.8.8/collect?secret=secret", true)
            .err()
            .unwrap();
        assert!(!error.to_string().contains("secret"));
    }

    #[test]
    fn public_https_endpoint_is_admitted_without_name_resolution() {
        let endpoint = Endpoint::vet(
            OsStr::new("https://8.8.8.8:4318"),
            false,
            &Declarations::default(),
            &|| LiteralOnly,
        )
        .expect("a public literal https collector is admitted");
        assert_eq!(endpoint.base_url(), "https://8.8.8.8:4318/");
    }

    #[test]
    fn retry_delay_starts_at_500ms_doubles_and_caps_at_30s() {
        use std::time::Duration;
        let delays: Vec<_> = (0..8).map(next_retry_delay).collect();
        assert_eq!(delays[0], Duration::from_millis(500));
        assert_eq!(delays[1], Duration::from_secs(1));
        assert_eq!(delays[2], Duration::from_secs(2));
        assert_eq!(delays[5], Duration::from_secs(16));
        assert_eq!(delays[6], Duration::from_secs(30));
        assert!(delays.windows(2).all(|pair| pair[0] <= pair[1]));
        assert_eq!(next_retry_delay(u32::MAX), Duration::from_secs(30));
    }
}

/// The export loop's rules over a scripted exporter, an in-memory audit source and a real
/// cursor file in a temporary directory.
#[cfg(all(test, feature = "online-adapters"))]
mod drive_tests {
    use super::drive::{drive_once, status_line, DriveState, ExportProjected, Pass};
    use std::cell::{Cell, RefCell};
    use std::time::{Duration, Instant};

    use maos_telemetry::durable_projection::{
        AuditSource, Counters, CursorStore, ExpiredRange, JournalEvent, Limits, Projector, RowFact,
        SourceError, SourceRow,
    };
    use maos_telemetry::{OtlpExportError, OtlpExportStats, ProjectedSpan};

    struct Rows(Vec<SourceRow>);

    impl AuditSource for Rows {
        fn high_water(&self) -> Result<i64, SourceError> {
            Ok(self.0.iter().map(|row| row.insertion_id).max().unwrap_or(0))
        }
        fn frame_at(&self, insertion_id: i64) -> Result<Option<[u8; 16]>, SourceError> {
            Ok(self
                .0
                .iter()
                .find(|row| row.insertion_id == insertion_id)
                .map(|row| row.frame_id))
        }
        fn expired_ranges(&self) -> Result<Vec<ExpiredRange>, SourceError> {
            Ok(Vec::new())
        }
        fn read_after(&self, after: i64, limit: usize) -> Result<Vec<SourceRow>, SourceError> {
            Ok(self
                .0
                .iter()
                .filter(|row| row.insertion_id > after)
                .take(limit)
                .cloned()
                .collect())
        }
    }

    fn tid(n: u8) -> [u8; 16] {
        let mut id = [0u8; 16];
        id[15] = n;
        id
    }

    fn row(id: i64, fact: RowFact) -> SourceRow {
        let mut frame_id = [0xA0u8; 16];
        frame_id[8..].copy_from_slice(&id.to_be_bytes());
        SourceRow {
            insertion_id: id,
            frame_id,
            timestamp_ns: 1_000 + id as u64,
            spirit_pid: 7,
            boot_nonce: 1,
            fact,
        }
    }

    /// Task `n` as the two rows `first` and `first + 1`.
    fn task(first: i64, n: u8) -> Vec<SourceRow> {
        vec![
            row(
                first,
                RowFact::TaskAccepted {
                    task_id: tid(n),
                    spirit_name: "spirit".into(),
                },
            ),
            row(first + 1, RowFact::TaskEnded { task_id: tid(n) }),
        ]
    }

    /// Answers `Ok` unless a refusal is scripted for the task (its trace id is the task id).
    #[derive(Default)]
    struct Scripted {
        calls: RefCell<Vec<[u8; 16]>>,
        /// Task -> the answer it draws every time.
        always: RefCell<Vec<([u8; 16], OtlpExportError)>>,
    }

    impl Scripted {
        fn calls_for(&self, n: u8) -> usize {
            self.calls
                .borrow()
                .iter()
                .filter(|id| **id == tid(n))
                .count()
        }
    }

    impl ExportProjected for Scripted {
        fn export(&self, spans: &[ProjectedSpan]) -> Result<usize, OtlpExportError> {
            let id = spans[0].trace_id;
            self.calls.borrow_mut().push(id);
            match self.always.borrow().iter().find(|(task, _)| *task == id) {
                Some((_, error)) => Err(*error),
                None => Ok(spans.len()),
            }
        }
    }

    /// A journal that refuses its first `failures` writes, then records.
    struct Journal {
        failures: Cell<u32>,
        events: RefCell<Vec<JournalEvent>>,
    }

    impl Journal {
        fn new() -> Self {
            Self {
                failures: Cell::new(0),
                events: RefCell::new(Vec::new()),
            }
        }
        fn write(&self, event: &JournalEvent) -> Result<(), String> {
            if self.failures.get() > 0 {
                self.failures.set(self.failures.get() - 1);
                return Err("journal down".into());
            }
            self.events.borrow_mut().push(event.clone());
            Ok(())
        }
        fn intents(&self) -> Vec<&'static str> {
            self.events
                .borrow()
                .iter()
                .map(|event| event.intent)
                .collect()
        }
    }

    struct Rig {
        _dir: tempfile::TempDir,
        source: Rows,
        projector: Projector,
        exporter: Scripted,
        journal: Journal,
        state: DriveState,
        base: Instant,
        offset: Cell<Duration>,
    }

    impl Rig {
        fn new(rows: Vec<SourceRow>, page_rows: usize, journal_failures: u32) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let source = Rows(rows);
            let journal = Journal::new();
            let limits = Limits {
                page_rows,
                ..Limits::default()
            };
            let sink = |event: &JournalEvent| journal.write(event);
            let projector = Projector::open(
                CursorStore::at(dir.path().join("cursor"), "https://collector.example"),
                &source,
                limits,
                &sink,
                1,
            )
            .unwrap();
            journal.failures.set(journal_failures);
            Self {
                _dir: dir,
                source,
                projector,
                exporter: Scripted::default(),
                journal,
                state: DriveState::default(),
                base: Instant::now(),
                offset: Cell::new(Duration::ZERO),
            }
        }

        fn pass(&mut self) -> Pass {
            let sink = |event: &JournalEvent| self.journal.write(event);
            let clock = || self.base + self.offset.get();
            drive_once(
                &mut self.projector,
                &self.source,
                &self.exporter,
                &sink,
                &mut self.state,
                &clock,
                10_000,
                &|| false,
            )
        }
    }

    #[test]
    fn the_sleep_rule_waits_only_on_a_caught_up_pass_that_settled_nothing() {
        let sleeps = |settled, caught_up| Pass { settled, caught_up }.sleeps();
        assert!(sleeps(0, true));
        assert!(!sleeps(1, true), "a settled batch: look again at once");
        assert!(!sleeps(0, false), "the scan is behind: keep reading");
        assert!(!sleeps(3, false));
    }

    /// Bug guarded: a batch in backoff forced `caught_up = true`, so a scan that was behind
    /// slept 500 ms per page while any batch was held. The scan must run at full speed past
    /// the held batch, the held batch must not be exported again before its backoff ends
    /// (no hot loop), and the loop must still end in a sleep once nothing is left.
    #[test]
    fn a_held_batch_does_not_slow_the_scan_nor_spin_the_loop() {
        let mut rows = task(1, 1);
        for n in 2..=7u8 {
            rows.extend(task(i64::from(n) * 2 - 1, n));
        }
        let mut rig = Rig::new(rows, 2, 0);
        rig.exporter
            .always
            .borrow_mut()
            .push((tid(1), OtlpExportError::HttpStatus(503)));

        let mut awake = 0;
        loop {
            let pass = rig.pass();
            if pass.sleeps() {
                break;
            }
            awake += 1;
            assert!(awake < 20, "the loop must reach a sleep");
        }
        assert_eq!(
            rig.projector.head().insertion_id,
            14,
            "the scan was read to the end before the first sleep"
        );
        assert!(
            awake >= 7,
            "one page per pass, none of them asleep: {awake}"
        );
        for n in 2..=7 {
            assert_eq!(rig.exporter.calls_for(n), 1, "task {n} exported once");
        }
        assert_eq!(
            rig.exporter.calls_for(1),
            1,
            "the held batch waits its backoff"
        );
        assert_eq!(rig.state.held(), (1, 1));
        assert_eq!(
            rig.projector.committed().insertion_id,
            0,
            "the held batch pins the cursor"
        );

        // Backing off alone: every further pass sleeps and exports nothing.
        for _ in 0..5 {
            assert!(rig.pass().sleeps());
        }
        assert_eq!(rig.exporter.calls_for(1), 1);

        // The backoff ends and the collector recovers: the batch goes, the cursor passes.
        rig.offset.set(Duration::from_secs(1));
        rig.exporter.always.borrow_mut().clear();
        let pass = rig.pass();
        assert_eq!(pass.settled, 1);
        assert_eq!(rig.exporter.calls_for(1), 2);
        assert_eq!(rig.state.held(), (0, 0));
        assert_eq!(rig.projector.committed().insertion_id, 14);
    }

    #[test]
    fn the_attempt_count_of_a_held_batch_grows_and_is_reported() {
        let mut rig = Rig::new(task(1, 1), 512, 0);
        rig.exporter
            .always
            .borrow_mut()
            .push((tid(1), OtlpExportError::Transport));
        for attempt in 1..=3u32 {
            assert!(rig.pass().sleeps());
            assert_eq!(rig.state.held(), (1, attempt));
            rig.offset.set(rig.offset.get() + Duration::from_secs(60));
        }
        let line = status_line(
            0,
            &OtlpExportStats::default(),
            &Counters::default(),
            0,
            &rig.state,
        );
        assert!(line.contains(" held_batches=1 "), "{line}");
        assert!(line.contains(" max_attempt=3 "), "{line}");
    }

    /// Bug guarded (M1): a failed `park` left the batch in flight until restart. The park
    /// is retried by the next pass without exporting again, for a refusal and for a partial
    /// rejection (which must never be re-sent).
    #[test]
    fn a_park_whose_journal_write_failed_is_retried_and_the_batch_is_not_re_sent() {
        for (error, reason) in [
            (OtlpExportError::HttpStatus(400), "http_400"),
            (
                OtlpExportError::PartialRejection { rejected: 1 },
                "partial_rejection",
            ),
        ] {
            let mut rig = Rig::new(task(1, 1), 512, 1);
            rig.exporter.always.borrow_mut().push((tid(1), error));

            let first = rig.pass();
            assert_eq!(first.settled, 0);
            assert!(first.sleeps());
            assert_eq!(rig.state.settle_errors, 1);
            assert_eq!(rig.projector.pending_parks(), 1);
            assert_eq!(rig.projector.committed().insertion_id, 0);
            assert!(rig.journal.intents().is_empty());

            let second = rig.pass();
            assert_eq!(rig.projector.pending_parks(), 0);
            assert_eq!(rig.projector.unacked(), 0);
            assert_eq!(rig.projector.committed().insertion_id, 2);
            assert_eq!(rig.journal.intents(), ["otel.batch.parked"]);
            assert_eq!(
                rig.journal.events.borrow()[0]
                    .fields
                    .iter()
                    .find(|(key, _)| *key == "reason")
                    .map(|(_, value)| value.as_str()),
                Some(reason)
            );
            assert!(second.sleeps());
            assert_eq!(rig.exporter.calls_for(1), 1, "{reason}: never re-sent");
            assert!(rig.pass().sleeps());
            assert_eq!(rig.journal.intents().len(), 1, "journaled exactly once");
        }
    }

    /// The loop's classification: which answers hold the batch (and are asked again) and
    /// which park it under a typed reason.
    #[test]
    fn the_loop_holds_deployment_answers_and_parks_batch_answers() {
        let cases = [
            (OtlpExportError::Transport, None),
            (OtlpExportError::HttpStatus(404), None),
            (OtlpExportError::HttpStatus(415), None),
            (OtlpExportError::HttpStatus(503), None),
            (OtlpExportError::HttpStatus(400), Some("http_400")),
            (OtlpExportError::HttpStatus(422), Some("http_422")),
            (OtlpExportError::MalformedAck, Some("ack_malformed")),
            (OtlpExportError::Redirect(None), Some("redirect_refused")),
            (
                OtlpExportError::PartialRejection { rejected: 2 },
                Some("partial_rejection"),
            ),
        ];
        for (error, parked) in cases {
            let mut rig = Rig::new(task(1, 1), 512, 0);
            rig.exporter.always.borrow_mut().push((tid(1), error));
            let pass = rig.pass();
            match parked {
                None => {
                    assert_eq!(pass.settled, 0, "{error:?}");
                    assert_eq!(rig.state.held(), (1, 1), "{error:?}");
                    assert!(rig.journal.intents().is_empty(), "{error:?}");
                    assert_eq!(rig.projector.unacked(), 1, "{error:?}");
                }
                Some(reason) => {
                    assert_eq!(pass.settled, 1, "{error:?}");
                    assert_eq!(rig.state.held(), (0, 0), "{error:?}");
                    assert_eq!(rig.journal.intents(), ["otel.batch.parked"], "{error:?}");
                    let events = rig.journal.events.borrow();
                    assert!(events[0]
                        .fields
                        .iter()
                        .any(|(key, value)| *key == "reason" && value == reason));
                    assert_eq!(rig.projector.unacked(), 0, "{error:?}");
                }
            }
        }
    }

    /// Every counter the exporter, the projector, the projection and the loop keep is on the
    /// line (the destructurings in `status_line` make a new one a compile error; this pins
    /// the names an operator greps for).
    #[test]
    fn the_status_line_carries_every_counter() {
        let line = status_line(
            3,
            &OtlpExportStats::default(),
            &Counters::default(),
            2,
            &DriveState::default(),
        );
        for name in [
            "drops",
            "requests",
            "exported_spans",
            "export_errors",
            "failed_spans",
            "redirects_refused",
            "malformed_acks",
            "rejected_spans",
            "filtered_spans",
            "filtered_attrs",
            "scanned_rows",
            "unattributed_rows",
            "malformed_rows",
            "truncated_rows",
            "unmatched_terminals",
            "duplicate_accepts",
            "lapsed_tasks",
            "inverted_windows",
            "gaps",
            "cursor_resets",
            "floor_lapses",
            "parked_batches",
            "acked_evictions",
            "skipped_acknowledged_tasks",
            "floor_timer_write_failures",
            "proj_unpaired_cost_rows",
            "proj_unpaired_calls",
            "proj_invalid_cost_rows",
            "proj_rejected_labels",
            "proj_malformed_intents",
            "proj_duplicate_rows",
            "held_batches",
            "max_attempt",
            "pending_parks",
            "reader_errors",
            "settle_errors",
        ] {
            assert!(
                line.contains(&format!(" {name}=")),
                "{name} missing: {line}"
            );
        }
        assert!(line.contains(" drops=3 ") && line.contains(" pending_parks=2 "));
    }
}
