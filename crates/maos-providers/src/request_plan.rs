//! Compact request-plan projections of the reviewed Anthropic, OpenAI Responses
//! and Kimi profile facts.
//!
//! The Anthropic driver needs three wire decisions per model id: whether the
//! id is served on the API version the driver sends, the output cap range it
//! takes, and which `thinking` off switch (if any) to send. All come from here,
//! so the request builder and the applied record the driver publishes can never
//! disagree.
//!
//! This is a projection of `xtask/model-profiles.toml`, not a second source of
//! truth: this crate carries no TOML parser and linking the full profile
//! resolver into the host overshot the container image cap, so the
//! facts the driver reads are mirrored below. The `request_plan_parity_31_4`
//! test in `maos-bin` compares the complete normalized table of this module
//! with the full resolver over every id of every family grammar (the version
//! grammar is finite: one or two digit numbers) and compares the served table
//! with the profile's `served` layers entry for entry, so a reviewed fact
//! changing without this table (or the reverse) is red.
//!
//! Resolution follows the profile's rules: the id must match a family grammar
//! `claude-<family>-{major}[-{minor}][-{date8}]` (1-2 digit numbers, an
//! optional exactly-eight-digit snapshot date), and the facts are those of the
//! greatest version step at or below the id's version. An id no family covers,
//! or one below its family baseline, is unresolved ([`anthropic`] is `None`).
//!
//! The profile does not say what the driver *sends*: Opus 5 and Sonnet 5 list a
//! `guaranteed` off switch the driver leaves off the wire unless a request asks
//! for it. [`RequestPlan::thinking_off`] is therefore an explicit, reviewed
//! driver fact (Sonnet and Haiku from 5.5), pinned by the parity test, and
//! [`RequestPlan::thinking_off_accepted`] separately records what the model
//! accepts.
//!
//! The OpenAI driver sends exactly the ids of [`responses_table`] through the
//! Responses dialect: the `gpt-sol` versions and the Luna 6.0 id the profile's
//! `dialect` layers name. The table is a projection of those layers, compared
//! with them entry for entry by the same parity test; an id of the Sol grammar
//! that the table omits (a later version, for instance) is not served at all,
//! never sent through Chat, while every other id the table omits keeps its
//! Chat request.
//!
//! The Kimi driver reads [`kimi`]: the effort levels, fixed sampling and
//! always-on thinking of the `kimi-pro` family, resolved by the same grammar
//! the admitted-model check uses, and checked against the full resolver by the
//! same parity test.

/// The reviewed profile the facts below mirror, as recorded in `Applied`.
pub const PROFILE_SOURCE: &str = "xtask/model-profiles.toml";

/// The newest `verified` date over the Anthropic entries of
/// [`PROFILE_SOURCE`]; the parity test in `maos-bin` pins it.
pub const PROFILE_VERIFIED: &str = "2026-12-18";

/// The Anthropic Messages API version the driver sends, as the profile's
/// `[providers.anthropic] api_version` records it.
pub const API_VERSION: &str = "2026-10-21";

/// Every id the profile serves on [`API_VERSION`], with the output cap ceiling
/// its `max_output_tokens` fact allows. The `served` layers of the profile list
/// exactly these ids: dated snapshots, later undeclared versions and ids the
/// reviewed evidence does not name are not served, whatever family grammar
/// matches them. The `request_plan_parity_31_4` test in `maos-bin` pins this
/// table to the profile.
const SERVED: &[(&str, u32)] = &[
    ("claude-fable-5", 128_000),
    ("claude-fable-5-1", 128_000),
    ("claude-opus-4-6", 128_000),
    ("claude-opus-4-7", 128_000),
    ("claude-opus-4-8", 128_000),
    ("claude-opus-5", 128_000),
    ("claude-opus-5-5", 128_000),
    ("claude-sonnet-4-6", 128_000),
    ("claude-sonnet-5", 128_000),
    ("claude-sonnet-5-5", 128_000),
    ("claude-haiku-4-5", 64_000),
    ("claude-haiku-5-5", 128_000),
];

/// The complete served table, `(id, output cap ceiling)`, in declaration
/// order: what [`served_output_cap`] searches and nothing else.
pub fn served_table() -> &'static [(&'static str, u32)] {
    SERVED
}

/// Whether `provider` serves `model_id` on the API version its driver sends:
/// the Anthropic table above, and every other provider as known by
/// [`crate::known_models`]. The one question a caller that must not spend
/// before a refusal asks without a transport; the driver refuses the same ids
/// before its request.
pub fn serviceable(provider: &str, model_id: &str) -> bool {
    match provider {
        "anthropic" => served_output_cap(model_id).is_some(),
        "openai" => !crate::known_models::is_sol(model_id) || responses(model_id).is_some(),
        _ => true,
    }
}

/// [`serviceable`] for a request that carries `max_tokens`: an id the driver
/// sends through Responses also needs the cap to lie within the Responses
/// range, the one other question a caller that must not spend before a
/// refusal asks without a transport.
pub fn serviceable_at(provider: &str, model_id: &str, max_tokens: u32) -> bool {
    serviceable(provider, model_id) && cap_served(provider, model_id, max_tokens)
}

/// Whether `max_tokens` is within the range the route `provider` sends `model_id`
/// through: only the OpenAI Responses route has a minimum, so the same model
/// spelling under another provider is not judged by it. A replay of recorded
/// evidence asks only this about a new request, never about a stored entry.
pub fn cap_served(provider: &str, model_id: &str, max_tokens: u32) -> bool {
    provider != "openai" || responses_cap_served(model_id, max_tokens)
}

/// Whether `max_tokens` lies within the Responses range of `model_id`; true for
/// an id the profile does not send through Responses.
pub fn responses_cap_served(model_id: &str, max_tokens: u32) -> bool {
    responses(model_id).is_none_or(|plan| {
        (RESPONSES_MIN_OUTPUT_TOKENS..=plan.max_output_tokens).contains(&max_tokens)
    })
}

/// The largest `max_tokens` a request may carry to `model_id` on
/// [`API_VERSION`], or `None` when the id is not served on it. A request needs
/// at least one output token.
pub fn served_output_cap(model_id: &str) -> Option<u32> {
    SERVED
        .iter()
        .find_map(|(id, cap)| (*id == model_id).then_some(*cap))
}

/// What the Anthropic driver puts on the wire for one resolved model id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestPlan {
    /// The `thinking.type` the driver sends to answer without up-front
    /// thinking, when it sends one.
    pub thinking_off: Option<&'static str>,
    /// The `thinking.type` the model is guaranteed to accept as an off switch
    /// (`thinking.off.kind = "guaranteed"`), whether or not the driver sends
    /// it by default. Read only when a request explicitly asks for no thinking.
    pub thinking_off_accepted: Option<&'static str>,
}

/// The facts that take effect at `at` (major, minor) and persist until the
/// next step of the same family.
struct Step {
    at: (u32, u32),
    plan: RequestPlan,
    /// `thinking.default_on` from `at` on.
    thinking_default_on: bool,
}

/// One row of the complete Anthropic step table: the facts every id of
/// `family` at or above `at` (and below the next row) carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnthropicStep {
    pub family: &'static str,
    pub at: (u32, u32),
    pub plan: RequestPlan,
    pub thinking_default_on: bool,
}

/// The complete Anthropic step table, family by family, each family's steps
/// ascending: what [`anthropic`] and [`thinking_default_on`] read and nothing
/// else.
pub fn anthropic_steps() -> impl Iterator<Item = AnthropicStep> {
    FAMILIES.iter().flat_map(|family| {
        family.steps.iter().map(|step| AnthropicStep {
            family: family.name,
            at: step.at,
            plan: step.plan,
            thinking_default_on: step.thinking_default_on,
        })
    })
}

struct Family {
    name: &'static str,
    /// Ascending; index 0 is the family baseline.
    steps: &'static [Step],
}

const fn plan(
    thinking_off: Option<&'static str>,
    thinking_off_accepted: Option<&'static str>,
) -> RequestPlan {
    RequestPlan {
        thinking_off,
        thinking_off_accepted,
    }
}

const DISABLED: Option<&str> = Some("disabled");

const FAMILIES: &[Family] = &[
    Family {
        name: "opus",
        steps: &[
            Step {
                at: (4, 5),
                plan: plan(None, DISABLED),
                thinking_default_on: false,
            },
            // Opus 5.0 thinks by default.
            Step {
                at: (5, 0),
                plan: plan(None, DISABLED),
                thinking_default_on: true,
            },
            // Opus 5.5 has no off switch.
            Step {
                at: (5, 5),
                plan: plan(None, None),
                thinking_default_on: true,
            },
        ],
    },
    Family {
        name: "sonnet",
        steps: &[
            Step {
                at: (4, 6),
                plan: plan(None, DISABLED),
                thinking_default_on: false,
            },
            // Sonnet 5.0 thinks by default.
            Step {
                at: (5, 0),
                plan: plan(None, DISABLED),
                thinking_default_on: true,
            },
            // Sonnet 5.5 rejects `"disabled"` and takes `"between_tools"`.
            Step {
                at: (5, 5),
                plan: plan(Some("between_tools"), None),
                thinking_default_on: true,
            },
        ],
    },
    Family {
        name: "haiku",
        steps: &[
            Step {
                at: (4, 5),
                plan: plan(None, DISABLED),
                thinking_default_on: false,
            },
            // Haiku 5.5 thinks by default and accepts `"disabled"` at `high`
            // effort or below.
            Step {
                at: (5, 5),
                plan: plan(DISABLED, DISABLED),
                thinking_default_on: true,
            },
        ],
    },
    Family {
        name: "fable",
        steps: &[Step {
            at: (5, 0),
            plan: plan(None, None),
            thinking_default_on: true,
        }],
    },
];

/// One or two ASCII digits.
pub(crate) fn number(part: &str) -> Option<u32> {
    (matches!(part.len(), 1 | 2) && part.bytes().all(|b| b.is_ascii_digit()))
        .then(|| part.parse().ok())
        .flatten()
}

fn is_date8(part: &str) -> bool {
    part.len() == 8 && part.bytes().all(|b| b.is_ascii_digit())
}

/// The family and `(major, minor)` of `claude-<family>-{major}[-{minor}][-{date8}]`.
fn parse(model_id: &str) -> Option<(&'static Family, (u32, u32))> {
    let (name, version) = model_id.strip_prefix("claude-")?.split_once('-')?;
    let family = FAMILIES.iter().find(|f| f.name == name)?;
    let mut parts = version.split('-').peekable();
    let major = number(parts.next()?)?;
    let minor = match parts.peek() {
        Some(part) if part.len() <= 2 => {
            let minor = number(part)?;
            parts.next();
            Some(minor)
        }
        _ => None,
    };
    match (parts.next(), parts.next()) {
        (None, _) => {}
        (Some(date), None) if is_date8(date) => {}
        _ => return None,
    }
    Some((family, (major, minor.unwrap_or(0))))
}

/// The step of the family `model_id` parses under whose facts apply to it, or
/// `None` when the id is below its family baseline or outside every grammar.
fn step(model_id: &str) -> Option<&'static Step> {
    let (family, version) = parse(model_id)?;
    let n = family.steps.partition_point(|step| step.at <= version);
    n.checked_sub(1).map(|i| &family.steps[i])
}

/// Whether the model thinks before answering unless a request switches it
/// off (`thinking.default_on`). `false` for an id the profile does not
/// resolve.
pub fn thinking_default_on(model_id: &str) -> bool {
    step(model_id).is_some_and(|step| step.thinking_default_on)
}

/// The request plan for an Anthropic `model_id`, or `None` when the reviewed
/// profile does not resolve it. The driver refuses such an id before building
/// a request, so a `None` here never reaches the wire.
pub fn anthropic(model_id: &str) -> Option<RequestPlan> {
    step(model_id).map(|step| step.plan)
}

/// The one Kimi pin that carries a tool turn: the model the reviewed note
/// covers (`kimi-assistant-message-continuation-2026-12-18.md`, rows 1-6). Any
/// other pin of the family is served for single turns only.
pub const KIMI_TOOL_TURN_MODEL: &str = "kimi-k3.1-pro";

/// The one Gemini model that carries a tool turn: the Developer API model the
/// reviewed note covers (`gemini-signed-parts-2026-12-18.md`, rows 1-7).
pub const GEMINI_TOOL_TURN_MODEL: &str = "gemini-3.5-flash-lite";

/// The artifact kind a tool turn on `provider` carries for `model_id`, or
/// `None` when the driver carries none: the one question every driver's
/// continuation gate and the profile parity test ask. Anthropic carries it for
/// exactly the ids served on [`API_VERSION`], OpenAI for the ids sent through
/// Responses, Gemini and Kimi for their one reviewed pin each; Ollama and every
/// other id carry none.
pub fn continuation_kind(
    provider: &str,
    model_id: &str,
) -> Option<maos_domain::ports::continuation::ContinuationKind> {
    use maos_domain::ports::continuation::ContinuationKind as Kind;
    match provider {
        "anthropic" => served_output_cap(model_id).map(|_| Kind::AnthropicAssistantContent),
        "openai" => responses(model_id).map(|_| Kind::OpenAiOutputItems),
        "gemini" => (model_id == GEMINI_TOOL_TURN_MODEL).then_some(Kind::GeminiModelContent),
        "kimi" => (model_id == KIMI_TOOL_TURN_MODEL).then_some(Kind::KimiAssistantMessage),
        _ => None,
    }
}

/// The complete continuation capability table, `(provider, id, kind)`, one row
/// per id that [`continuation_kind`] answers with a kind, in provider order.
/// The `request_plan_parity_31_4` test compares it with the flattened profile
/// declaration.
pub fn continuation_table() -> Vec<(
    &'static str,
    &'static str,
    maos_domain::ports::continuation::ContinuationKind,
)> {
    let mut rows = Vec::new();
    for (id, _) in served_table() {
        rows.extend(continuation_kind("anthropic", id).map(|kind| ("anthropic", *id, kind)));
    }
    for (id, _) in responses_table() {
        rows.extend(continuation_kind("openai", id).map(|kind| ("openai", *id, kind)));
    }
    for (provider, id) in [
        ("gemini", GEMINI_TOOL_TURN_MODEL),
        ("kimi", KIMI_TOOL_TURN_MODEL),
    ] {
        rows.extend(continuation_kind(provider, id).map(|kind| (provider, id, kind)));
    }
    rows
}

/// The newest `verified` date over the Kimi entries of [`PROFILE_SOURCE`]; the
/// parity test in `maos-bin` pins it.
pub const KIMI_PROFILE_VERIFIED: &str = "2026-12-15";

/// The Chat field carrying the reasoning level for Kimi K3.1 Pro: reviewed in
/// the adapter design (`reasoning-model-adapter-design-2026-11-13.md`, section
/// 2.2, row "Kimi K3.1 Pro") from
/// `https://platform.kimi.ai/docs/guide/kimi-k3-1-pro-quickstart.md`. The
/// profile file carries the levels but not the wire names.
pub const KIMI_EFFORT_FIELD: &str = "reasoning_effort";

/// The Chat field capping output (reasoning included) for Kimi K3.1 Pro; same
/// source as [`KIMI_EFFORT_FIELD`].
pub const KIMI_OUTPUT_CAP_FIELD: &str = "max_completion_tokens";

/// What the Kimi driver reads for one resolved model id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KimiPlan {
    /// The `effort.levels` the model takes, spelled as on the wire.
    pub effort_levels: &'static [&'static str],
    /// `sampling = "fixed"`: the vendor fixes `temperature`, `top_p`, `n`,
    /// `presence_penalty` and `frequency_penalty` and says to omit them.
    pub fixed_sampling: bool,
    /// `thinking.off` is anything but `kind = "none"`.
    pub thinking_off_available: bool,
    /// `thinking.default_on`.
    pub thinking_default_on: bool,
}

const KIMI_PRO: KimiPlan = KimiPlan {
    effort_levels: &["low", "high", "max"],
    fixed_sampling: true,
    thinking_off_available: false,
    thinking_default_on: true,
};

/// The Kimi plan for `model_id`, or `None` when the reviewed profile does not
/// resolve it. Resolution is the `kimi-k{major}[.{minor}]-pro` grammar of
/// [`crate::known_models`], so the driver and the admitted-model check cannot
/// disagree about which ids are Kimi models.
pub fn kimi(model_id: &str) -> Option<KimiPlan> {
    crate::known_models::check("kimi", model_id)
        .is_ok()
        .then_some(KIMI_PRO)
}

/// The newest `verified` date over the entries of [`PROFILE_SOURCE`] that name
/// a `dialect`; the parity test in `maos-bin` pins it.
pub const RESPONSES_PROFILE_VERIFIED: &str = "2026-12-18";

/// The smallest `max_output_tokens` the Responses reference accepts. A lower
/// cap is refused before the request, never raised.
pub const RESPONSES_MIN_OUTPUT_TOKENS: u32 = 16;

/// The Responses request path, appended to the configured endpoint.
pub const RESPONSES_PATH: &str = "/v1/responses";

/// What the OpenAI driver reads for one id it sends through Responses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResponsesPlan {
    /// The `effort.levels` the model takes as `reasoning.effort`, spelled as on
    /// the wire. `none` is the way to answer without up-front thinking.
    pub effort_levels: &'static [&'static str],
    /// The largest `max_output_tokens` the model takes. A larger cap is
    /// refused before the request, never lowered.
    pub max_output_tokens: u32,
}

/// A model whose levels run from `none` (answer without up-front thinking).
const EFFORTS_FROM_NONE: ResponsesPlan = ResponsesPlan {
    effort_levels: &["none", "low", "medium", "high", "xhigh", "max"],
    max_output_tokens: 128_000,
};

/// A model that always thinks: its lowest level is `low`.
const EFFORTS_FROM_LOW: ResponsesPlan = ResponsesPlan {
    effort_levels: &["low", "medium", "high", "xhigh", "max"],
    max_output_tokens: 128_000,
};

/// Every id the profile sends through Responses, in declaration order: the
/// ids its `dialect` layers name. Nothing else is sent there.
const RESPONSES: &[(&str, ResponsesPlan)] = &[
    ("gpt-5.6-sol", EFFORTS_FROM_NONE),
    ("gpt-6-sol", EFFORTS_FROM_NONE),
    ("gpt-6.1-sol", EFFORTS_FROM_LOW),
    ("gpt-6-luna", EFFORTS_FROM_NONE),
];

/// The complete Responses table: what [`responses`] searches and nothing else.
pub fn responses_table() -> &'static [(&'static str, ResponsesPlan)] {
    RESPONSES
}

/// The Responses plan for `model_id`, or `None` when the profile does not send
/// it through Responses.
pub fn responses(model_id: &str) -> Option<ResponsesPlan> {
    RESPONSES
        .iter()
        .find_map(|(id, plan)| (*id == model_id).then_some(*plan))
}
