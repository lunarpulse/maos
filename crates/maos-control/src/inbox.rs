//! Story 24.2 (FR71/R2) — the needs-you inbox contract: one read-only snapshot of the decisions a
//! principal may take, each with its exact producer selector and decision verb.
//!
//! The door builds it from the producers' own read-only projections (halt registry, skill queue,
//! re-pin store, 24.3 approval hold, 24.6 budget ledger) and keeps ONLY what the verified
//! principal is authorized to decide (D-24-2-05 A): a row with no permitted verb is omitted and
//! counts are computed from visible rows. A hint never replaces submit-time authorization.

/// The classes, in display order.
pub const CLASSES: [&str; 5] = ["halt", "skill", "repin", "approval", "budget"];

/// One decision form: the verb and the names of the arguments the caller must supply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxVerb {
    pub verb: &'static str,
    pub args: Vec<&'static str>,
}

/// One pending decision: its class, the exact producer selector (ordered `key → value` data) and
/// the verbs the principal may use on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxItem {
    pub class: &'static str,
    pub selector: Vec<(&'static str, String)>,
    pub verbs: Vec<InboxVerb>,
}

/// Whether one producer could be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboxSource {
    Available,
    /// Not installed, unreadable, or its rows could not be classified (a stable reason code).
    Unavailable(&'static str),
}

/// A snapshot: visible items sorted by class then selector, and the state of every source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxSnapshot {
    pub items: Vec<InboxItem>,
    pub sources: Vec<(&'static str, InboxSource)>,
}

impl InboxSnapshot {
    /// The wire shape: `{"complete","count","sources":{class:"ok"|"unavailable:<reason>"},"items":[…]}`.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        let sources: serde_json::Map<String, serde_json::Value> = self
            .sources
            .iter()
            .map(|(class, state)| {
                let text = match state {
                    InboxSource::Available => "ok".to_owned(),
                    InboxSource::Unavailable(reason) => format!("unavailable:{reason}"),
                };
                ((*class).to_owned(), text.into())
            })
            .collect();
        let items: Vec<serde_json::Value> = self
            .items
            .iter()
            .map(|item| {
                let selector: serde_json::Map<String, serde_json::Value> = item
                    .selector
                    .iter()
                    .map(|(key, value)| ((*key).to_owned(), value.clone().into()))
                    .collect();
                let verbs: Vec<serde_json::Value> = item
                    .verbs
                    .iter()
                    .map(|verb| serde_json::json!({ "verb": verb.verb, "args": verb.args }))
                    .collect();
                serde_json::json!({ "class": item.class, "selector": selector, "verbs": verbs })
            })
            .collect();
        serde_json::json!({
            "complete": self.sources.iter().all(|(_, s)| *s == InboxSource::Available),
            "count": items.len(),
            "sources": sources,
            "items": items,
        })
    }
}
