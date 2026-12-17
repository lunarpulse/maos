//! Typed capability facts: layer documents, cumulative merge, completeness
//! and the JSON shape exposed through `ResolvedProfile::facts` (design §5.4).
//!
//! Merge semantics (rev. 6):
//! * records (`thinking`, `effort`) merge field-wise;
//! * arrays (`effort.levels`) and scalars replace;
//! * tagged variants (`thinking.off`, `reasoning_budget`) replace atomically;
//! * `unset` clears an optional field set by an earlier layer.

use serde::Deserialize;
use serde_json::{json, Map, Value};

/// Reasoning effort vocabulary, ascending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    None,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    fn as_str(self) -> &'static str {
        match self {
            Effort::None => "none",
            Effort::Minimal => "minimal",
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Xhigh => "xhigh",
            Effort::Max => "max",
        }
    }
}

/// How a model treats sampling parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sampling {
    Accepted,
    AcceptedUnlessThinking,
    NonDefaultRejected,
    RejectedUnlessEffortNone,
    Fixed,
    /// Values are accepted on the wire but have no effect.
    Ignored,
    /// Primary documentation does not confirm the semantics. Distinct from
    /// every other variant; never to be read as accepted or rejected.
    Unknown,
}

impl Sampling {
    fn as_str(self) -> &'static str {
        match self {
            Sampling::Accepted => "accepted",
            Sampling::AcceptedUnlessThinking => "accepted-unless-thinking",
            Sampling::NonDefaultRejected => "non-default-rejected",
            Sampling::RejectedUnlessEffortNone => "rejected-unless-effort-none",
            Sampling::Fixed => "fixed",
            Sampling::Ignored => "ignored",
            Sampling::Unknown => "unknown",
        }
    }
}

/// How reasoning state must be carried across turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Continuation {
    None,
    OpaqueBlocks,
    OpaqueItems,
    PartSignatures,
    FullAssistantMessage,
}

impl Continuation {
    fn as_str(self) -> &'static str {
        match self {
            Continuation::None => "none",
            Continuation::OpaqueBlocks => "opaque-blocks",
            Continuation::OpaqueItems => "opaque-items",
            Continuation::PartSignatures => "part-signatures",
            Continuation::FullAssistantMessage => "full-assistant-message",
        }
    }
}

/// `thinking = { default_on?, off? }` as written in a layer.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThinkingDoc {
    pub default_on: Option<bool>,
    /// Anthropic only: send the existing `off.value` on the wire when
    /// thinking is not wanted. Absent or `false` keeps the old body.
    pub emit_off: Option<bool>,
    pub off: Option<OffDoc>,
}

/// Tagged off switch: `none`, `guaranteed`, `up_front_only`, `near_off`, or
/// (Ollama only) `unknown`. `value` is required by the three switch kinds;
/// `max_effort` is optional there; `none`/`unknown` carry neither.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OffDoc {
    pub kind: String,
    pub value: Option<String>,
    pub max_effort: Option<Effort>,
}

/// `effort = { levels?, default? }` as written in a layer.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffortDoc {
    pub levels: Option<Vec<Effort>>,
    pub default: Option<Effort>,
}

/// Tagged budget knob: `{ kind = "manual", knob, strict? }`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetDoc {
    pub kind: String,
    pub knob: Option<String>,
    pub strict: Option<bool>,
}

/// A positive token count, or the keyword `"runtime-configured"` (Ollama only).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum MaxOutputDoc {
    Tokens(i64),
    Keyword(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Off {
    None,
    Guaranteed {
        value: String,
        max_effort: Option<Effort>,
    },
    UpFrontOnly {
        value: String,
        max_effort: Option<Effort>,
    },
    NearOff {
        value: String,
        max_effort: Option<Effort>,
    },
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MaxOut {
    Tokens(u32),
    RuntimeConfigured,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Budget {
    knob: String,
    strict: bool,
}

/// Partially or fully merged facts. Layers produce partial values; a merged
/// result must pass [`Facts::check_complete`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Facts {
    default_on: Option<bool>,
    emit_off: Option<bool>,
    off: Option<Off>,
    sampling: Option<Sampling>,
    max_output: Option<MaxOut>,
    effort_levels: Option<Vec<Effort>>,
    effort_default: Option<Effort>,
    budget: Option<Budget>,
    usage_reasoning_key: Option<String>,
    continuation: Option<Continuation>,
    api_version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    Effort,
    ReasoningBudget,
    UsageReasoningKey,
}

impl Field {
    fn name(self) -> &'static str {
        match self {
            Field::Effort => "effort",
            Field::ReasoningBudget => "reasoning_budget",
            Field::UsageReasoningKey => "usage_reasoning_key",
        }
    }
}

/// One layer's contribution: values it sets plus fields it clears.
#[derive(Debug, Clone, Default)]
pub(super) struct Patch {
    set: Facts,
    unset: Vec<Field>,
}

/// Borrowed view of the fact fields shared by every layer document.
pub(super) struct LayerDoc<'a> {
    pub thinking: Option<&'a ThinkingDoc>,
    pub sampling: Option<Sampling>,
    pub max_output_tokens: Option<&'a MaxOutputDoc>,
    pub effort: Option<&'a EffortDoc>,
    pub reasoning_budget: Option<&'a BudgetDoc>,
    pub usage_reasoning_key: Option<&'a str>,
    pub continuation: Option<Continuation>,
    pub unset: &'a [String],
}

fn nonblank(what: &str, s: &str) -> Result<String, String> {
    if s.trim().is_empty() || s.trim() != s || s.chars().any(char::is_control) {
        Err(format!(
            "{what} must be non-empty text without edge whitespace"
        ))
    } else {
        Ok(s.to_owned())
    }
}

fn off_from_doc(provider: &str, doc: &OffDoc) -> Result<Off, String> {
    let switch = |doc: &OffDoc| -> Result<(String, Option<Effort>), String> {
        let value = doc
            .value
            .as_deref()
            .ok_or_else(|| format!("thinking.off kind `{}` needs `value`", doc.kind))?;
        Ok((nonblank("thinking.off.value", value)?, doc.max_effort))
    };
    match doc.kind.as_str() {
        "none" | "unknown" => {
            if doc.value.is_some() || doc.max_effort.is_some() {
                return Err(format!(
                    "thinking.off kind `{}` takes no `value` or `max_effort`",
                    doc.kind
                ));
            }
            if doc.kind == "unknown" {
                if provider != "ollama" {
                    return Err("thinking.off kind `unknown` is allowed only for provider `ollama`".into());
                }
                Ok(Off::Unknown)
            } else {
                Ok(Off::None)
            }
        }
        "guaranteed" => switch(doc).map(|(value, max_effort)| Off::Guaranteed { value, max_effort }),
        "up_front_only" => switch(doc).map(|(value, max_effort)| Off::UpFrontOnly { value, max_effort }),
        "near_off" => switch(doc).map(|(value, max_effort)| Off::NearOff { value, max_effort }),
        other => Err(format!(
            "thinking.off kind `{other}` is not one of none, guaranteed, up_front_only, near_off, unknown"
        )),
    }
}

impl Patch {
    pub(super) fn from_doc(provider: &str, doc: &LayerDoc<'_>) -> Result<Self, String> {
        let mut set = Facts::default();
        if let Some(t) = doc.thinking {
            set.default_on = t.default_on;
            set.emit_off = t.emit_off;
            if t.emit_off.is_some() && provider != "anthropic" {
                return Err("thinking.emit_off is allowed only for provider `anthropic`".into());
            }
            set.off = t
                .off
                .as_ref()
                .map(|o| off_from_doc(provider, o))
                .transpose()?;
            if t.default_on.is_none() && t.off.is_none() && t.emit_off.is_none() {
                return Err("thinking names none of `default_on`, `off` or `emit_off`".into());
            }
        }
        set.sampling = doc.sampling;
        set.max_output = match doc.max_output_tokens {
            None => None,
            Some(MaxOutputDoc::Tokens(n)) => Some(MaxOut::Tokens(
                u32::try_from(*n).ok().filter(|n| *n > 0).ok_or_else(|| {
                    format!("max_output_tokens {n} must be a positive 32-bit count")
                })?,
            )),
            Some(MaxOutputDoc::Keyword(k)) if k == "runtime-configured" => {
                if provider != "ollama" {
                    return Err(
                        "max_output_tokens = \"runtime-configured\" is allowed only for provider `ollama`"
                            .into(),
                    );
                }
                Some(MaxOut::RuntimeConfigured)
            }
            Some(MaxOutputDoc::Keyword(k)) => {
                return Err(format!(
                "max_output_tokens `{k}` is neither a positive integer nor \"runtime-configured\""
            ))
            }
        };
        if let Some(e) = doc.effort {
            if e.levels.is_none() && e.default.is_none() {
                return Err("effort names neither `levels` nor `default`".into());
            }
            if let Some(levels) = &e.levels {
                if levels.is_empty() || levels.windows(2).any(|w| w[0] >= w[1]) {
                    return Err(
                        "effort.levels must be non-empty, unique and strictly ascending \
                         (none < minimal < low < medium < high < xhigh < max)"
                            .into(),
                    );
                }
            }
            set.effort_levels = e.levels.clone();
            set.effort_default = e.default;
        }
        if let Some(b) = doc.reasoning_budget {
            if b.kind != "manual" {
                return Err(format!(
                    "reasoning_budget kind `{}` is not `manual`",
                    b.kind
                ));
            }
            let knob = b
                .knob
                .as_deref()
                .ok_or("reasoning_budget kind `manual` needs `knob`")?;
            set.budget = Some(Budget {
                knob: nonblank("reasoning_budget.knob", knob)?,
                strict: b.strict.unwrap_or(false),
            });
        }
        set.usage_reasoning_key = doc
            .usage_reasoning_key
            .map(|k| nonblank("usage_reasoning_key", k))
            .transpose()?;
        set.continuation = doc.continuation;

        let mut unset = Vec::new();
        for name in doc.unset {
            let field = match name.as_str() {
                "effort" => Field::Effort,
                "reasoning_budget" => Field::ReasoningBudget,
                "usage_reasoning_key" => Field::UsageReasoningKey,
                "thinking" | "sampling" | "max_output_tokens" | "continuation" => {
                    return Err(format!("`unset` cannot remove required field `{name}`"))
                }
                other => return Err(format!("`unset` names unknown field `{other}`")),
            };
            if unset.contains(&field) {
                return Err(format!("`unset` lists `{name}` twice"));
            }
            let also_set = match field {
                Field::Effort => doc.effort.is_some(),
                Field::ReasoningBudget => doc.reasoning_budget.is_some(),
                Field::UsageReasoningKey => doc.usage_reasoning_key.is_some(),
            };
            if also_set {
                return Err(format!("layer both sets and unsets `{name}`"));
            }
            unset.push(field);
        }
        Ok(Patch { set, unset })
    }
}

impl Facts {
    /// Provider-level defaults seed every merge.
    pub(super) fn provider_base(
        api_version: Option<&str>,
        usage_reasoning_key: Option<&str>,
        continuation: Option<Continuation>,
    ) -> Result<Self, String> {
        Ok(Facts {
            api_version: api_version
                .map(|v| nonblank("api_version", v))
                .transpose()?,
            usage_reasoning_key: usage_reasoning_key
                .map(|v| nonblank("usage_reasoning_key", v))
                .transpose()?,
            continuation,
            ..Facts::default()
        })
    }

    fn has(&self, field: Field) -> bool {
        match field {
            Field::Effort => self.effort_levels.is_some() || self.effort_default.is_some(),
            Field::ReasoningBudget => self.budget.is_some(),
            Field::UsageReasoningKey => self.usage_reasoning_key.is_some(),
        }
    }

    /// Apply one layer on top of `self` (clears first, then overlays).
    pub(super) fn apply(&mut self, patch: &Patch) -> Result<(), String> {
        for &field in &patch.unset {
            if !self.has(field) {
                return Err(format!(
                    "`unset` names `{}`, which no earlier layer sets",
                    field.name()
                ));
            }
            match field {
                Field::Effort => {
                    self.effort_levels = None;
                    self.effort_default = None;
                }
                Field::ReasoningBudget => self.budget = None,
                Field::UsageReasoningKey => self.usage_reasoning_key = None,
            }
        }
        let s = &patch.set;
        if s.default_on.is_some() {
            self.default_on = s.default_on;
        }
        if s.emit_off.is_some() {
            self.emit_off = s.emit_off;
        }
        if s.off.is_some() {
            self.off = s.off.clone(); // atomic variant replace
        }
        if s.sampling.is_some() {
            self.sampling = s.sampling;
        }
        if s.max_output.is_some() {
            self.max_output = s.max_output.clone();
        }
        if s.effort_levels.is_some() {
            self.effort_levels = s.effort_levels.clone();
        }
        if s.effort_default.is_some() {
            self.effort_default = s.effort_default;
        }
        if s.budget.is_some() {
            self.budget = s.budget.clone(); // atomic variant replace
        }
        if s.usage_reasoning_key.is_some() {
            self.usage_reasoning_key = s.usage_reasoning_key.clone();
        }
        if s.continuation.is_some() {
            self.continuation = s.continuation;
        }
        Ok(())
    }

    /// A merged result must carry every required field and coherent effort.
    pub(super) fn check_complete(&self) -> Result<(), String> {
        if self.off.is_none() {
            return Err("merged facts lack `thinking.off`".into());
        }
        if self.default_on.is_none() && self.off != Some(Off::Unknown) {
            return Err(
                "merged facts lack `thinking.default_on` (only an Ollama `unknown` off switch may omit it)"
                    .into(),
            );
        }
        if self.emit_off == Some(true)
            && !matches!(
                self.off,
                Some(Off::Guaranteed { .. } | Off::UpFrontOnly { .. })
            )
        {
            return Err(
                "thinking.emit_off needs a `guaranteed` or `up_front_only` off value".into(),
            );
        }
        if self.emit_off == Some(true) {
            if let (
                Some(
                    Off::Guaranteed {
                        max_effort: Some(ceiling),
                        ..
                    }
                    | Off::UpFrontOnly {
                        max_effort: Some(ceiling),
                        ..
                    },
                ),
                Some(default),
            ) = (&self.off, self.effort_default)
            {
                if default > *ceiling {
                    return Err(format!(
                        "effort.default `{}` exceeds the off switch max_effort `{}` while thinking.emit_off is true",
                        default.as_str(),
                        ceiling.as_str()
                    ));
                }
            }
        }
        if self.sampling.is_none() {
            return Err("merged facts lack `sampling`".into());
        }
        if self.max_output.is_none() {
            return Err("merged facts lack `max_output_tokens`".into());
        }
        if self.continuation.is_none() {
            return Err("merged facts lack an explicit `continuation` kind".into());
        }
        match (&self.effort_levels, self.effort_default) {
            (None, None) => {}
            (None, Some(_)) => return Err("effort.default is set without `effort.levels`".into()),
            (Some(levels), default) => {
                if let Some(d) = default {
                    if !levels.contains(&d) {
                        return Err(format!(
                            "effort.default `{}` is not among effort.levels",
                            d.as_str()
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// Anthropic wire projection: whether `temperature` may be sent, the off
    /// value to emit by default (`emit_off` with a usable off switch), and the
    /// facts thinking-aware requests need.
    pub(super) fn wire_policy(&self) -> super::wire_data::WirePolicy {
        let sampling = matches!(
            self.sampling,
            Some(Sampling::Accepted | Sampling::AcceptedUnlessThinking | Sampling::Ignored)
        );
        let switch = match &self.off {
            Some(Off::Guaranteed { value, .. }) => Some((value.as_str(), false)),
            Some(Off::UpFrontOnly { value, .. }) => Some((value.as_str(), true)),
            _ => None,
        };
        super::wire_data::WirePolicy {
            sampling,
            thinking: match (switch, self.emit_off) {
                (Some((value, _)), Some(true)) => Some(value.to_owned()),
                _ => None,
            },
            sampling_unless_thinking: self.sampling == Some(Sampling::AcceptedUnlessThinking),
            default_on: self.default_on == Some(true),
            off: switch.map(|(value, reduced)| super::wire_data::OffSwitch {
                value: value.to_owned(),
                reduced,
            }),
        }
    }

    /// Stable JSON shape of the resolved facts. Absent optional facts are
    /// omitted, never null; `unknown` is serialized, never aliased.
    pub(super) fn to_json(&self) -> Value {
        let mut root = Map::new();
        let mut thinking = Map::new();
        if let Some(on) = self.default_on {
            thinking.insert("default_on".into(), json!(on));
        }
        if let Some(emit) = self.emit_off {
            thinking.insert("emit_off".into(), json!(emit));
        }
        if let Some(off) = &self.off {
            thinking.insert("off".into(), off_json(off));
        }
        root.insert("thinking".into(), Value::Object(thinking));
        if let Some(s) = self.sampling {
            root.insert("sampling".into(), json!(s.as_str()));
        }
        match &self.max_output {
            Some(MaxOut::Tokens(n)) => {
                root.insert("max_output_tokens".into(), json!(n));
            }
            Some(MaxOut::RuntimeConfigured) => {
                root.insert("max_output_tokens".into(), json!("runtime-configured"));
            }
            None => {}
        }
        if let Some(levels) = &self.effort_levels {
            let mut effort = Map::new();
            effort.insert(
                "levels".into(),
                Value::Array(levels.iter().map(|l| json!(l.as_str())).collect()),
            );
            if let Some(d) = self.effort_default {
                effort.insert("default".into(), json!(d.as_str()));
            }
            root.insert("effort".into(), Value::Object(effort));
        }
        if let Some(b) = &self.budget {
            root.insert(
                "reasoning_budget".into(),
                json!({"kind": "manual", "knob": b.knob, "strict": b.strict}),
            );
        }
        if let Some(k) = &self.usage_reasoning_key {
            root.insert("usage_reasoning_key".into(), json!(k));
        }
        if let Some(c) = self.continuation {
            root.insert("continuation".into(), json!(c.as_str()));
        }
        if let Some(v) = &self.api_version {
            root.insert("api_version".into(), json!(v));
        }
        Value::Object(root)
    }
}

fn off_json(off: &Off) -> Value {
    let switch = |kind: &str, value: &str, max: &Option<Effort>| {
        let mut m = Map::new();
        m.insert("kind".into(), json!(kind));
        m.insert("value".into(), json!(value));
        if let Some(e) = max {
            m.insert("max_effort".into(), json!(e.as_str()));
        }
        Value::Object(m)
    };
    match off {
        Off::None => json!({"kind": "none"}),
        Off::Unknown => json!({"kind": "unknown"}),
        Off::Guaranteed { value, max_effort } => switch("guaranteed", value, max_effort),
        Off::UpFrontOnly { value, max_effort } => switch("up_front_only", value, max_effort),
        Off::NearOff { value, max_effort } => switch("near_off", value, max_effort),
    }
}

/// `YYYY-MM-DD`, a real calendar date.
pub(super) fn valid_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if !(digits(0..4) && digits(5..7) && digits(8..10)) {
        return false;
    }
    let year: u32 = s[0..4].parse().unwrap_or(0);
    let month: u32 = s[5..7].parse().unwrap_or(0);
    let day: u32 = s[8..10].parse().unwrap_or(0);
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year > 0 && (1..=max_day).contains(&day)
}
