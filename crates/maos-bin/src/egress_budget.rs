//! Story 35.5 (AD-20) — the request judge of a budgeted CLI Worker's provider POST.
//!
//! Pure and I/O free: given the daemon's provider kind, the request path, the model the daemon
//! bound to the Worker's grant, the policy's price lookup and the request body, [`judge`] either
//! refuses with a stable `budget_*` code or returns the bounded liability the meter may then
//! reserve. It never rewrites, copies or retains the request: the proxy forwards the Worker's
//! bytes unchanged, so the meter and the provider must read the SAME model, output cap and `n`.
//! The body is read in ONE strict pass over its top-level object with no value tree, so a 4 MiB
//! body cannot inflate the parse (`serde_json` bounds nesting depth). Anything the meter cannot
//! judge with certainty is refused, never guessed (INV-5): a `Content-Encoding`, a body that is
//! not exactly one JSON object, and any judged key that is repeated, spelled in another case or
//! written with an escape that decodes to a different spelling (a Go or Python provider parser
//! may take the last or the case-insensitive match, and then the provider would read another
//! cap than the meter). Codes only ever leave this module: a request's `model` text is compared,
//! never returned (INV-11).

// maos-control: budget_spend_guard

use serde::de::{self, DeserializeSeed, Deserializer, IgnoredAny, MapAccess, Visitor};
use std::{fmt, sync::Arc};

use crate::budget_control::BudgetControl;
use crate::budget_policy::Price;
use crate::egress_usage::{ProviderKind, Route};

/// What makes a Worker meter the debit owner of its attempts: the budget subject the daemon bound
/// to the Worker (its class name, never anything the request says) and the controller whose ledger
/// every attempt is reserved in.
#[derive(Clone)]
pub struct Binding {
    pub subject: String,
    pub control: Arc<BudgetControl>,
}

/// The largest body a budgeted Worker may send to a provider, bytes (the smaller of this and the
/// price row's `max_input_tokens` applies: a token is at least one byte).
pub const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

/// The longest `model` text read; a longer string cannot equal a daemon-bound model.
const MAX_MODEL_TEXT: usize = 256;

/// The top-level keys the judge reads, by index into [`Fields`].
const JUDGED: [&str; 5] = [
    "model",
    "max_tokens",
    "max_completion_tokens",
    "max_output_tokens",
    "n",
];
const MODEL: usize = 0;
const MAX_TOKENS: usize = 1;
const MAX_COMPLETION_TOKENS: usize = 2;
const MAX_OUTPUT_TOKENS: usize = 3;
const N: usize = 4;

const LIABILITY: &str = "budget_liability";
const MODEL_UNBOUND: &str = "budget_model_unbound";

/// A request the judge accepted: the price row the attempt is priced by, the output cap it is
/// reserved at, and the worst-case liability (a numerator: micro-USD × 1,000).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Judged {
    pub price: Price,
    pub cap: u64,
    pub liability: u64,
}

/// One judged key's value as read: a non-negative integer, a bounded string, or anything else.
enum Scalar {
    Uint(u64),
    Text(String),
    Other,
}

/// The judged keys, each seen at most once.
type Fields = [Option<Scalar>; 5];

/// What a top-level key is to the judge.
enum Class {
    /// Byte-identical to `JUDGED[index]`.
    Exact(usize),
    /// Not a judged key, but equal to one under case folding: ambiguous, refused.
    Variant,
    Other,
}

/// The simple case fold the judge compares keys under, in both directions: it covers `U+017F`
/// (folds with `s`) and `U+212A` (folds with `k`), which a plain ASCII lowercase comparison would
/// miss, and matches how a Go or Python provider parser may take a key case-insensitively.
fn folded(key: &str) -> impl Iterator<Item = char> + '_ {
    key.chars()
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
}

fn same_key(key: &str, name: &str) -> bool {
    folded(key).eq(folded(name))
}

fn classify(key: &str) -> Class {
    if let Some(index) = JUDGED.iter().position(|judged| *judged == key) {
        return Class::Exact(index);
    }
    if JUDGED.iter().any(|judged| same_key(key, judged)) {
        Class::Variant
    } else {
        Class::Other
    }
}

/// How a [`PROVIDER_SIDE_INPUTS`] key is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rule {
    /// Any value but `null`: the key names input the provider fetches or recalls itself.
    Present,
    /// A URL: only an inline `data:` URI (a string, or an object whose `url` is one) is bounded by
    /// the body length.
    ImageUrl,
    /// An object (an OpenAI stored prompt, which the provider expands); a string is inline text.
    PromptObject,
}

/// Provider-side inputs a request can name without carrying them: the provider reads, fetches or
/// recalls them, so the body length does NOT bound the input tokens it bills (AD-20) and a hosted
/// feature is billed apart. A request with any of these keys, at any depth of its JSON outside the
/// top-level `tools` array (so also in a message's content parts), is refused
/// `budget_route_unpriced`. Inline base64 content is in the body and bounded by its length, so it
/// stays allowed. A `"type":"url"` ([`REFUSED_TYPE`], an Anthropic `source`) names a remote source
/// the same way. Keys are compared under the judge's case folding; a hosted tool in `tools` is the
/// separate rule of [`tool_type_allowed`]. One row per entry, each with a test.
pub(crate) const PROVIDER_SIDE_INPUTS: [(&str, Rule); 12] = [
    ("previous_response_id", Rule::Present), // OpenAI responses: chains onto a stored response
    ("conversation", Rule::Present),         // OpenAI responses: a stored conversation
    ("file_id", Rule::Present),              // OpenAI, Anthropic: an uploaded file
    ("file_url", Rule::Present),             // a remote file
    ("container", Rule::Present),            // a stored or auto code-execution container
    ("fileData", Rule::Present),             // Gemini
    ("file_uri", Rule::Present),             // Gemini
    ("fileUri", Rule::Present),              // Gemini
    ("web_search_options", Rule::Present),   // OpenAI chat: provider-hosted search, billed apart
    ("mcp_servers", Rule::Present),          // Anthropic: provider-connected remote tools
    ("image_url", Rule::ImageUrl),           // a remote image, unless an inline data: URI
    ("prompt", Rule::PromptObject),          // OpenAI stored prompt
];

/// A `"type"` value that names a remote source (an Anthropic `image` or `document` `source`).
pub(crate) const REFUSED_TYPE: &str = "url";

/// The code of a request naming an input or tool the meter cannot price from the body.
const UNPRICED_INPUT: &str = "budget_route_unpriced";

/// Whether a top-level `tools` entry of this `type` is a plain function or custom tool the
/// provider does not run or bill itself: OpenAI chat `function`; OpenAI responses `function` or
/// `custom`; Anthropic no type or `custom`. Anything else is a hosted tool (web search, code
/// execution, file search, computer use, MCP, ...). Gemini's tools are refused with its route.
pub(crate) fn tool_type_allowed(route: Route, tool_type: Option<&str>) -> bool {
    match (route, tool_type) {
        (Route::Chat, Some("function")) => true,
        (Route::Responses, Some("function" | "custom")) => true,
        (Route::Messages, None | Some("custom")) => true,
        _ => false,
    }
}

/// What the judge knows of a value it scanned.
enum Kind {
    Null,
    Map,
    Str { data: bool, url: bool },
    Other,
}

fn refuse_input<E: de::Error>() -> E {
    de::Error::custom(UNPRICED_INPUT)
}

/// An object key as the judge reads it (decoded, so an escape is resolved first).
struct Key {
    class: Class,
    rule: Option<Rule>,
    is_url: bool,
    is_type: bool,
    is_tools: bool,
    /// The case-folded spelling, kept for top-level keys only (to refuse a repeat).
    folded: String,
}

struct KeySeed {
    top: bool,
}

impl<'de> DeserializeSeed<'de> for KeySeed {
    type Value = Key;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Key, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl Visitor<'_> for KeySeed {
    type Value = Key;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an object key")
    }
    fn visit_str<E: de::Error>(self, key: &str) -> Result<Key, E> {
        Ok(Key {
            class: if self.top {
                classify(key)
            } else {
                Class::Other
            },
            rule: PROVIDER_SIDE_INPUTS
                .iter()
                .find_map(|(name, rule)| same_key(key, name).then_some(*rule)),
            is_url: same_key(key, "url"),
            is_type: same_key(key, "type"),
            is_tools: self.top && same_key(key, "tools"),
            folded: if self.top {
                folded(key).collect()
            } else {
                String::new()
            },
        })
    }
}

/// Refuse a scanned `kind` under a key's marker.
fn check<E: de::Error>(key: &Key, kind: &Kind, in_image_url: bool) -> Result<(), E> {
    let bad = match (key.rule, kind) {
        (Some(Rule::Present), Kind::Null) | (None, _) => false,
        (Some(Rule::Present), _) => true,
        (Some(Rule::ImageUrl), Kind::Str { data, .. }) => !data,
        (Some(Rule::ImageUrl), Kind::Map | Kind::Null) => false, // its `url` is checked in the scan
        (Some(Rule::ImageUrl), Kind::Other) => true,
        (Some(Rule::PromptObject), Kind::Map) => true,
        (Some(Rule::PromptObject), _) => false,
    } || (key.is_type && matches!(kind, Kind::Str { url: true, .. }))
        || (in_image_url && key.is_url && !matches!(kind, Kind::Str { data: true, .. }));
    if bad {
        Err(refuse_input())
    } else {
        Ok(())
    }
}

/// A scan of one value at any depth: it builds nothing, and refuses a [`PROVIDER_SIDE_INPUTS`] key
/// or a `"type":"url"` it meets. `image_url` is set only for the value of an `image_url` key, whose
/// `url` must be an inline `data:` URI.
struct Scan {
    image_url: bool,
}

impl<'de> DeserializeSeed<'de> for Scan {
    type Value = Kind;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Kind, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Scan {
    type Value = Kind;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a value")
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Kind, E> {
        Ok(Kind::Other)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Kind, E> {
        Ok(Kind::Other)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Kind, E> {
        Ok(Kind::Other)
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Kind, E> {
        Ok(Kind::Other)
    }
    fn visit_unit<E: de::Error>(self) -> Result<Kind, E> {
        Ok(Kind::Null)
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<Kind, E> {
        Ok(Kind::Str {
            data: value.starts_with("data:"),
            url: value.eq_ignore_ascii_case(REFUSED_TYPE),
        })
    }
    fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Kind, A::Error> {
        while seq.next_element_seed(Scan { image_url: false })?.is_some() {}
        Ok(Kind::Other)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Kind, A::Error> {
        while let Some(key) = map.next_key_seed(KeySeed { top: false })? {
            let kind = map.next_value_seed(Scan {
                image_url: matches!(key.rule, Some(Rule::ImageUrl)),
            })?;
            check(&key, &kind, self.image_url)?;
        }
        Ok(Kind::Map)
    }
}

/// A `type` string, if it is one.
struct TypeSeed;

impl<'de> DeserializeSeed<'de> for TypeSeed {
    type Value = Option<String>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for TypeSeed {
    type Value = Option<String>;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a tool type")
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        Ok((value.len() <= MAX_MODEL_TEXT).then(|| value.to_owned()))
    }
    // Not a string: a type the route cannot allow.
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(None)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(None)
    }
}

/// The top-level `tools` value: absent or `null`, or an array whose every entry is an object of an
/// allowed type for the route ([`tool_type_allowed`]).
struct Tools(Route);

impl<'de> DeserializeSeed<'de> for Tools {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Tools {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a tools array")
    }
    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while seq.next_element_seed(ToolEntry(self.0))?.is_some() {}
        Ok(())
    }
}

struct ToolEntry(Route);

impl<'de> DeserializeSeed<'de> for ToolEntry {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for ToolEntry {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a tool object")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut tool_type: Option<Option<String>> = None;
        while let Some(key) = map.next_key_seed(KeySeed { top: false })? {
            if key.is_type {
                if tool_type.replace(map.next_value_seed(TypeSeed)?).is_some() {
                    return Err(refuse_input());
                }
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        let allowed = match &tool_type {
            None => tool_type_allowed(self.0, None),
            Some(Some(tool_type)) => tool_type_allowed(self.0, Some(tool_type)),
            Some(None) => false,
        };
        if allowed {
            Ok(())
        } else {
            Err(refuse_input())
        }
    }
}

/// Reads one judged key's value as a [`Scalar`], skipping any nested value unbuilt.
struct ScalarSeed;

impl<'de> DeserializeSeed<'de> for ScalarSeed {
    type Value = Scalar;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Scalar, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for ScalarSeed {
    type Value = Scalar;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a scalar")
    }
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Scalar, E> {
        Ok(Scalar::Uint(value))
    }
    // Negative integers, floats (`1.0`, `1e3`, anything past `u64`), booleans and `null` are not
    // a count: they are read as "not a non-negative integer", and refuse only where the route
    // reads that key.
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Scalar, E> {
        Ok(Scalar::Other)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Scalar, E> {
        Ok(Scalar::Other)
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Scalar, E> {
        Ok(Scalar::Other)
    }
    fn visit_unit<E: de::Error>(self) -> Result<Scalar, E> {
        Ok(Scalar::Other)
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<Scalar, E> {
        Ok(if value.len() > MAX_MODEL_TEXT {
            Scalar::Other
        } else {
            Scalar::Text(value.to_owned())
        })
    }
    // A sequence or a map under a judged key is skipped without being built and is not a count
    // or a string either.
    fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Scalar, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Scalar::Other)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Scalar, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(Scalar::Other)
    }
}

struct Top<'a> {
    fields: &'a mut Fields,
    route: Route,
}

impl<'de> Visitor<'de> for Top<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("one JSON object")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        // Every top-level key, judged or not, is read once: a repeat (byte-identical, case-folded
        // or written with an escape) is ambiguous between meter and provider and is refused.
        let mut seen = std::collections::HashSet::new();
        while let Some(mut key) = map.next_key_seed(KeySeed { top: true })? {
            if !seen.insert(std::mem::take(&mut key.folded)) {
                return Err(de::Error::custom("repeated top-level key"));
            }
            match key.class {
                Class::Exact(index) => {
                    let value = map.next_value_seed(ScalarSeed)?;
                    if self.fields[index].replace(value).is_some() {
                        return Err(de::Error::custom("repeated judged key"));
                    }
                }
                Class::Variant => return Err(de::Error::custom("ambiguous judged key")),
                Class::Other if key.is_tools => map.next_value_seed(Tools(self.route))?,
                // Any other field is scanned, not built, for provider-side inputs.
                Class::Other => {
                    let kind = map.next_value_seed(Scan {
                        image_url: matches!(key.rule, Some(Rule::ImageUrl)),
                    })?;
                    check(&key, &kind, false)?;
                }
            }
        }
        Ok(())
    }
}

/// Read the judged keys of exactly one top-level JSON object, or the refusal code: a provider-side
/// input or hosted tool is `budget_route_unpriced`, anything else the meter cannot read is
/// `budget_liability`.
fn read_fields(body: &[u8], route: Route) -> Result<Fields, &'static str> {
    let mut fields: Fields = Default::default();
    // `serde_json` does not validate the UTF-8 of a string it skips, so the whole body is
    // validated once here: text a provider might decode differently is never judged.
    let text = std::str::from_utf8(body).map_err(|_| LIABILITY)?;
    let mut reader = serde_json::Deserializer::from_str(text);
    reader
        .deserialize_map(Top {
            fields: &mut fields,
            route,
        })
        .map_err(|error| {
            if error.to_string().starts_with(UNPRICED_INPUT) {
                UNPRICED_INPUT
            } else {
                LIABILITY
            }
        })?;
    // Only whitespace may follow the object.
    reader.end().map_err(|_| LIABILITY)?;
    Ok(fields)
}

/// A key the route reads as a count: `Ok(None)` absent, `Ok(Some)` a non-negative integer, `Err`
/// present but not one.
fn count(field: &Option<Scalar>) -> Result<Option<u64>, &'static str> {
    match field {
        None => Ok(None),
        Some(Scalar::Uint(value)) => Ok(Some(*value)),
        Some(_) => Err(LIABILITY),
    }
}

/// Judge one budgeted Worker request, in the contract's order: route, body encoding and shape,
/// model, price row, size, output cap, `n`, liability.
///
/// `path` is the request path (no query); `bound_model` is the model the daemon bound to the
/// Worker's grant for this provider (`None`: none bound); `price` finds the row of a model;
/// `max_attempt_num` is the policy's per-attempt liability cap `M` as a numerator. Anthropic's
/// `/v1/messages/count_tokens` is not an inference route: the caller forwards it before this
/// point, so here it is `budget_route_unpriced` like any other unlisted route.
///
/// # Errors
/// A stable refusal code (`budget_route_unpriced`, `budget_model_unbound`, `budget_unpriced` or
/// `budget_liability`): the request must not be forwarded and nothing is reserved.
pub fn judge(
    kind: ProviderKind,
    path: &str,
    bound_model: Option<&str>,
    price: impl Fn(&str) -> Option<Price>,
    body: &[u8],
    content_encoded: bool,
    max_attempt_num: u64,
) -> Result<Judged, &'static str> {
    let route = kind.route(path).ok_or("budget_route_unpriced")?;
    // The provider may decode what the meter cannot read.
    if content_encoded {
        return Err(LIABILITY);
    }
    let fields = read_fields(body, route)?;
    // The request's own `model` must be exactly the daemon-bound one.
    let bound = match (&fields[MODEL], bound_model) {
        (Some(Scalar::Text(model)), Some(bound)) if model == bound => bound,
        _ => return Err(MODEL_UNBOUND),
    };
    let price = price(bound).ok_or("budget_unpriced")?;
    // A token is at least one byte, so a longer body exceeds the row's enforced input ceiling.
    let len = u64::try_from(body.len()).unwrap_or(u64::MAX);
    if body.len() > MAX_BODY_BYTES || len > price.max_input_tokens {
        return Err(LIABILITY);
    }
    let requested = match route {
        Route::Messages => count(&fields[MAX_TOKENS])?,
        // Both chat caps present: the larger is what a provider that honours either may emit.
        Route::Chat => {
            let completion = count(&fields[MAX_COMPLETION_TOKENS])?;
            let legacy = count(&fields[MAX_TOKENS])?;
            completion.max(legacy)
        }
        Route::Responses => count(&fields[MAX_OUTPUT_TOKENS])?,
    };
    // No cap of its own: the row's ceiling, else the liability is unbounded.
    let cap = requested.or(price.max_output_tokens).ok_or(LIABILITY)?;
    if route == Route::Chat && count(&fields[N])?.is_some_and(|n| n > 1) {
        return Err(LIABILITY);
    }
    let liability = price
        .numerator(price.max_input_tokens, cap)
        .filter(|liability| *liability <= max_attempt_num)
        .ok_or(LIABILITY)?;
    Ok(Judged {
        price,
        cap,
        liability,
    })
}

/// The input tokens a budgeted attempt is SETTLED at (ruling Q2 = B): the reply's `input_tokens`
/// plus Anthropic's `cache_creation_input_tokens` and `cache_read_input_tokens`, which that
/// provider reports outside `input_tokens` and bills on top of it. They are priced at the row's
/// input rate, so settlement never refunds below what a caching Worker was billed at that rate
/// (a cache-write rate above the input rate remains a documented boundary). `None` on overflow:
/// the attempt stays charged at its reservation, never settled at an understated figure.
#[must_use]
pub fn settled_input_tokens(
    input: u32,
    cache_creation: Option<u32>,
    cache_read: Option<u32>,
) -> Option<u32> {
    input
        .checked_add(cache_creation.unwrap_or(0))?
        .checked_add(cache_read.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: u64 = 1_000_000_000_000;

    fn row(max_input: u64, ceiling: Option<u64>) -> Price {
        Price {
            in_per_1k: 3,
            out_per_1k: 5,
            max_input_tokens: max_input,
            max_output_tokens: ceiling,
        }
    }

    fn judge_with(
        kind: ProviderKind,
        path: &str,
        body: &[u8],
        price: Price,
    ) -> Result<Judged, &'static str> {
        judge(kind, path, Some("m"), |_| Some(price), body, false, M)
    }

    fn messages(body: &str) -> Result<Judged, &'static str> {
        judge_with(
            ProviderKind::Anthropic,
            "/v1/messages",
            body.as_bytes(),
            row(100_000, None),
        )
    }

    fn chat(body: &str, price: Price) -> Result<Judged, &'static str> {
        judge_with(
            ProviderKind::OpenAi,
            "/v1/chat/completions",
            body.as_bytes(),
            price,
        )
    }

    fn responses(body: &str, price: Price) -> Result<Judged, &'static str> {
        judge_with(
            ProviderKind::OpenAi,
            "/v1/responses",
            body.as_bytes(),
            price,
        )
    }

    #[test]
    fn a_passing_request_is_reserved_at_the_rows_input_ceiling_and_its_own_cap() {
        let judged = messages(r#"{"model":"m","max_tokens":100,"messages":[]}"#).unwrap();
        assert_eq!(judged.cap, 100);
        assert_eq!(judged.price, row(100_000, None));
        assert_eq!(judged.liability, 100_000 * 3 + 100 * 5);
        // The key order, whitespace and unjudged fields do not matter.
        let spaced = " {\"x\": [1, {\"y\": null}], \"max_tokens\" : 100 , \"model\" : \"m\"}\n";
        assert_eq!(messages(spaced).unwrap(), judged);
    }

    #[test]
    fn a_route_outside_the_providers_inference_routes_is_unpriced() {
        let body = br#"{"model":"m","max_tokens":1}"#;
        for (kind, path) in [
            (ProviderKind::Anthropic, "/v1/messages/count_tokens"),
            (ProviderKind::Anthropic, "/v1/responses"),
            (ProviderKind::Anthropic, "/v1/models"),
            (ProviderKind::OpenAi, "/v1/messages"),
            (ProviderKind::OpenAi, "/v1/embeddings"),
            (ProviderKind::OpenAi, "/v1/chat/completions/"),
            (ProviderKind::OpenAi, "/V1/RESPONSES"),
        ] {
            assert_eq!(
                judge_with(kind, path, body, row(100_000, Some(10))),
                Err("budget_route_unpriced"),
                "{path}"
            );
        }
        // Anthropic's OpenAI-compatible chat route is paid Anthropic spend.
        assert!(judge_with(
            ProviderKind::Anthropic,
            "/v1/chat/completions",
            br#"{"model":"m","max_tokens":1}"#,
            row(100_000, None)
        )
        .is_ok());
    }

    #[test]
    fn a_model_other_than_the_bound_one_is_unbound_and_never_echoed() {
        for body in [
            r#"{"max_tokens":1}"#,
            r#"{"model":null,"max_tokens":1}"#,
            r#"{"model":7,"max_tokens":1}"#,
            r#"{"model":["m"],"max_tokens":1}"#,
            r#"{"model":"m2","max_tokens":1}"#,
            r#"{"model":"M","max_tokens":1}"#,
            r#"{"model":"m ","max_tokens":1}"#,
            r#"{"model":"","max_tokens":1}"#,
        ] {
            assert_eq!(messages(body), Err("budget_model_unbound"), "{body}");
        }
        let long = format!(r#"{{"model":"{}","max_tokens":1}}"#, "m".repeat(300));
        assert_eq!(messages(&long), Err("budget_model_unbound"));
        // No model bound for the provider at all.
        let body = br#"{"model":"m","max_tokens":1}"#;
        assert_eq!(
            judge(
                ProviderKind::Anthropic,
                "/v1/messages",
                None,
                |_| Some(row(1000, None)),
                body,
                false,
                M
            ),
            Err("budget_model_unbound")
        );
    }

    #[test]
    fn a_bound_model_without_a_price_row_is_unpriced() {
        let body = br#"{"model":"m","max_tokens":1}"#;
        assert_eq!(
            judge(
                ProviderKind::Anthropic,
                "/v1/messages",
                Some("m"),
                |_| None,
                body,
                false,
                M
            ),
            Err("budget_unpriced")
        );
        // The row is looked up under the BOUND model, which equals the request's.
        let seen = std::cell::RefCell::new(Vec::new());
        judge(
            ProviderKind::Anthropic,
            "/v1/messages",
            Some("m"),
            |model| {
                seen.borrow_mut().push(model.to_owned());
                Some(row(1000, None))
            },
            body,
            false,
            M,
        )
        .unwrap();
        assert_eq!(seen.into_inner(), ["m"]);
    }

    #[test]
    fn a_content_encoding_or_a_body_that_is_not_one_json_object_is_refused() {
        let ok = br#"{"model":"m","max_tokens":1}"#;
        assert_eq!(
            judge(
                ProviderKind::Anthropic,
                "/v1/messages",
                Some("m"),
                |_| Some(row(1000, None)),
                ok,
                true,
                M
            ),
            Err("budget_liability")
        );
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice(ok);
        let utf16: Vec<u8> = std::iter::once(0xFF)
            .chain(std::iter::once(0xFE))
            .chain(
                String::from_utf8_lossy(ok)
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes),
            )
            .collect();
        let mut invalid_utf8 = br#"{"model":"m","max_tokens":1,"x":""#.to_vec();
        invalid_utf8.extend_from_slice(&[0xFF, 0xFE, b'"', b'}']);
        // Skipped nesting is iterative (no stack growth); an unterminated bomb is not an object.
        let unterminated = format!(
            r#"{{"model":"m","max_tokens":1,"x":{}"#,
            "[".repeat(100_000)
        );
        let cases: Vec<Vec<u8>> = vec![
            Vec::new(),
            b"   ".to_vec(),
            b"not json".to_vec(),
            b"[]".to_vec(),
            br#"[{"model":"m","max_tokens":1}]"#.to_vec(),
            br#""model""#.to_vec(),
            b"null".to_vec(),
            br#"{"model":"m","max_tokens":1"#.to_vec(),
            br#"{"model":"m","max_tokens":1}{}"#.to_vec(),
            br#"{"model":"m","max_tokens":1} x"#.to_vec(),
            br#"{"model":"m","max_tokens":1,}"#.to_vec(),
            br#"{"model":"m" "max_tokens":1}"#.to_vec(),
            br#"{'model':'m','max_tokens':1}"#.to_vec(),
            bom,
            utf16,
            invalid_utf8,
            unterminated.into_bytes(),
        ];
        for body in &cases {
            assert_eq!(
                judge_with(
                    ProviderKind::Anthropic,
                    "/v1/messages",
                    body,
                    row(100_000, None)
                ),
                Err("budget_liability"),
                "{:?}",
                String::from_utf8_lossy(&body[..body.len().min(40)])
            );
        }
        // A balanced deep value under an unjudged key is skipped iteratively: judging it must not
        // grow the stack (this test thread's stack is far too small for 100,000 recursive
        // frames). Whether the meter then accepts it is not pinned: a provider with a depth limit
        // refuses it on its own.
        let deep = format!(
            r#"{{"model":"m","max_tokens":1,"x":{}{}}}"#,
            "[".repeat(100_000),
            "]".repeat(100_000)
        );
        let _ = messages(&deep);
        // Whitespace around the object is not a second document.
        assert!(judge_with(
            ProviderKind::Anthropic,
            "/v1/messages",
            b"\n\t {\"model\":\"m\",\"max_tokens\":1}\r\n",
            row(100_000, None)
        )
        .is_ok());
    }

    #[test]
    fn a_judged_key_that_is_repeated_or_spelled_another_way_is_refused() {
        for body in [
            // repeated, identical or not
            r#"{"model":"m","model":"m","max_tokens":1}"#,
            r#"{"model":"m","max_tokens":1,"max_tokens":1}"#,
            r#"{"model":"m","max_tokens":1,"max_tokens":2}"#,
            // case variants
            r#"{"model":"m","Model":"m","max_tokens":1}"#,
            r#"{"MODEL":"m","max_tokens":1}"#,
            r#"{"model":"m","MAX_TOKENS":9999999}"#,
            r#"{"model":"m","max_tokens":1,"Max_Tokens":2}"#,
            r#"{"model":"m","max_tokens":1,"max_Completion_tokens":2}"#,
            r#"{"model":"m","max_tokens":1,"MAX_OUTPUT_TOKENS":2}"#,
            r#"{"model":"m","max_tokens":1,"N":9}"#,
            // simple case folds that are not ASCII case: U+017F (long s), U+212A (Kelvin sign)
            "{\"model\":\"m\",\"max_tokens\":1,\"max_token\u{17f}\":2}",
            "{\"model\":\"m\",\"max_to\u{212a}ens\":2,\"max_tokens\":1}",
            "{\"model\":\"m\",\"max_tokens\":1,\"max_completion_token\u{17f}\":2}",
            // an escape that decodes to the judged key counts as that key
            r#"{"model":"m","max_tokens":1,"mod\u0065l":"other"}"#,
            r#"{"mod\u0065l":"m","model":"m","max_tokens":1}"#,
            r#"{"model":"m","max_tokens":1,"\u004dodel":"other"}"#,
            r#"{"model":"m","max_tokens":1,"max\u005ftokens":9}"#,
            r#"{"model":"m","max_tokens":1,"n":1,"\u006e":9}"#,
        ] {
            assert_eq!(messages(body), Err("budget_liability"), "{body}");
        }
        // One escaped spelling of a judged key, once, is that key.
        let judged = messages(r#"{"mod\u0065l":"m","max\u005ftokens":100}"#).unwrap();
        assert_eq!(judged.cap, 100);
        // A look-alike key that folds to nothing judged is an ordinary unjudged key.
        assert!(messages(r#"{"model":"m","max_tokens":1,"models":[],"max_token":2}"#).is_ok());
        // A repeated UNJUDGED key is as ambiguous as a judged one (AC11).
        assert_eq!(
            messages(r#"{"model":"m","max_tokens":1,"x":1,"x":2}"#),
            Err("budget_liability")
        );
    }

    #[test]
    fn a_body_over_the_rows_input_ceiling_or_four_mib_is_refused() {
        let pad = |len: usize| {
            let head = r#"{"model":"m","max_tokens":1,"pad":""#;
            let tail = r#""}"#;
            let fill = len - head.len() - tail.len();
            format!("{head}{}{tail}", "x".repeat(fill))
        };
        // The row's ceiling, in bytes.
        let small = row(100, None);
        assert!(messages_with(&pad(100), small).is_ok());
        assert_eq!(messages_with(&pad(101), small), Err("budget_liability"));
        // 4 MiB exactly passes under a row that allows it; one byte more does not.
        let big = row(100_000_000, None);
        assert!(messages_with(&pad(MAX_BODY_BYTES), big).is_ok());
        assert_eq!(
            messages_with(&pad(MAX_BODY_BYTES + 1), big),
            Err("budget_liability")
        );
    }

    fn messages_with(body: &str, price: Price) -> Result<Judged, &'static str> {
        judge_with(
            ProviderKind::Anthropic,
            "/v1/messages",
            body.as_bytes(),
            price,
        )
    }

    #[test]
    fn the_output_cap_is_read_per_route() {
        let plain = row(1000, None);
        // messages: max_tokens only
        assert_eq!(
            messages_with(r#"{"model":"m","max_tokens":7}"#, plain)
                .unwrap()
                .cap,
            7
        );
        assert_eq!(
            messages_with(r#"{"model":"m","max_completion_tokens":7}"#, plain),
            Err("budget_liability"),
            "a messages request has no max_completion_tokens: no cap"
        );
        // chat: either key, and both present reserve at the larger
        for (body, cap) in [
            (r#"{"model":"m","max_tokens":7}"#, 7),
            (r#"{"model":"m","max_completion_tokens":9}"#, 9),
            (
                r#"{"model":"m","max_tokens":7,"max_completion_tokens":9}"#,
                9,
            ),
            (
                r#"{"model":"m","max_completion_tokens":9,"max_tokens":50}"#,
                50,
            ),
            (r#"{"model":"m","max_tokens":0}"#, 0),
        ] {
            assert_eq!(chat(body, plain).unwrap().cap, cap, "{body}");
        }
        // responses: max_output_tokens only
        assert_eq!(
            responses(r#"{"model":"m","max_output_tokens":11}"#, plain)
                .unwrap()
                .cap,
            11
        );
        assert_eq!(
            responses(r#"{"model":"m","max_tokens":11}"#, plain),
            Err("budget_liability")
        );
    }

    #[test]
    fn a_request_without_a_cap_is_reserved_at_the_rows_ceiling_or_refused() {
        let pinned = row(1000, Some(4096));
        for judged in [
            messages_with(r#"{"model":"m"}"#, pinned).unwrap(),
            chat(r#"{"model":"m"}"#, pinned).unwrap(),
            responses(r#"{"model":"m"}"#, pinned).unwrap(),
        ] {
            assert_eq!(judged.cap, 4096);
            assert_eq!(judged.liability, 1000 * 3 + 4096 * 5);
        }
        // The request's own cap wins over the row's ceiling, in either direction.
        assert_eq!(
            messages_with(r#"{"model":"m","max_tokens":8000}"#, pinned)
                .unwrap()
                .cap,
            8000
        );
        assert_eq!(
            messages_with(r#"{"model":"m","max_tokens":2}"#, pinned)
                .unwrap()
                .cap,
            2
        );
        let plain = row(1000, None);
        for refused in [
            messages_with(r#"{"model":"m"}"#, plain),
            chat(r#"{"model":"m"}"#, plain),
            responses(r#"{"model":"m"}"#, plain),
        ] {
            assert_eq!(refused, Err("budget_liability"));
        }
    }

    #[test]
    fn a_cap_or_n_that_is_not_a_non_negative_integer_is_refused_where_the_route_reads_it() {
        let plain = row(1000, Some(10));
        for value in [
            "1.0",
            "-1",
            "1e3",
            "null",
            "\"5\"",
            "true",
            "false",
            "[1]",
            "{}",
            // past u64: read as a float, never a wrapped or saturated count
            "18446744073709551616",
        ] {
            let m = format!(r#"{{"model":"m","max_tokens":{value}}}"#);
            assert_eq!(messages_with(&m, plain), Err("budget_liability"), "{m}");
            let c = format!(r#"{{"model":"m","max_completion_tokens":{value}}}"#);
            assert_eq!(chat(&c, plain), Err("budget_liability"), "{c}");
            let c = format!(r#"{{"model":"m","max_tokens":5,"max_completion_tokens":{value}}}"#);
            assert_eq!(chat(&c, plain), Err("budget_liability"), "{c}");
            let r = format!(r#"{{"model":"m","max_output_tokens":{value}}}"#);
            assert_eq!(responses(&r, plain), Err("budget_liability"), "{r}");
            let n = format!(r#"{{"model":"m","max_tokens":5,"n":{value}}}"#);
            assert_eq!(chat(&n, plain), Err("budget_liability"), "{n}");
        }
        // A malformed key the route does not read is not that route's cap.
        assert!(messages_with(
            r#"{"model":"m","max_tokens":5,"max_completion_tokens":null,"n":null}"#,
            plain
        )
        .is_ok());
        assert!(responses(
            r#"{"model":"m","max_output_tokens":5,"max_tokens":-1}"#,
            plain
        )
        .is_ok());
    }

    #[test]
    fn several_completions_are_refused_on_chat_only() {
        let plain = row(1000, Some(10));
        for n in [0u64, 1] {
            assert!(chat(&format!(r#"{{"model":"m","max_tokens":5,"n":{n}}}"#), plain).is_ok());
        }
        for n in ["2", "3", "9999999999"] {
            assert_eq!(
                chat(&format!(r#"{{"model":"m","max_tokens":5,"n":{n}}}"#), plain),
                Err("budget_liability")
            );
        }
        // `n` is a chat parameter: the other routes do not read it.
        assert!(messages_with(r#"{"model":"m","max_tokens":5,"n":3}"#, plain).is_ok());
        assert!(responses(r#"{"model":"m","max_output_tokens":5,"n":3}"#, plain).is_ok());
    }

    #[test]
    fn a_liability_above_the_attempt_cap_or_past_u64_is_refused() {
        let body = |cap: u64| format!(r#"{{"model":"m","max_tokens":{cap}}}"#);
        let plain = row(1000, None);
        let at = 1000 * 3 + 10 * 5;
        let run = |cap: u64, limit: u64| {
            judge(
                ProviderKind::Anthropic,
                "/v1/messages",
                Some("m"),
                |_| Some(plain),
                body(cap).as_bytes(),
                false,
                limit,
            )
        };
        // Equality passes, one unit above refuses (the router's `<=`).
        assert_eq!(run(10, at).unwrap().liability, at);
        assert_eq!(run(10, at - 1), Err("budget_liability"));
        // Overflow of the weighted sum refuses, never saturates.
        assert_eq!(run(u64::MAX, u64::MAX), Err("budget_liability"));
        assert_eq!(run(u64::MAX / 5 + 1, u64::MAX), Err("budget_liability"));
    }

    #[test]
    fn cache_tokens_settle_at_the_input_rate_and_overflow_stays_charged() {
        assert_eq!(settled_input_tokens(10, None, None), Some(10));
        assert_eq!(settled_input_tokens(10, Some(5), Some(7)), Some(22));
        assert_eq!(settled_input_tokens(0, Some(0), Some(0)), Some(0));
        assert_eq!(settled_input_tokens(u32::MAX, Some(1), None), None);
        assert_eq!(settled_input_tokens(u32::MAX - 1, Some(1), Some(1)), None);
        assert_eq!(
            settled_input_tokens(1, Some(u32::MAX), Some(u32::MAX)),
            None
        );
    }

    const UNPRICED: Result<Judged, &str> = Err("budget_route_unpriced");

    /// A body carrying `field` (a `"key":value` pair) as a top-level key and, inside a message's
    /// content part, as a nested one.
    fn with_field(field: &str) -> [String; 2] {
        [
            format!(r#"{{"model":"m","max_tokens":10,{field}}}"#),
            format!(r#"{{"model":"m","max_tokens":10,"messages":[{{"content":[{{{field}}}]}}]}}"#),
        ]
    }

    /// Every [`PROVIDER_SIDE_INPUTS`] entry is refused `budget_route_unpriced` at the top level and
    /// at depth, on every route, in any key case and under an escaped spelling.
    #[test]
    fn every_provider_side_input_key_is_refused_at_any_depth() {
        for (name, rule) in PROVIDER_SIDE_INPUTS {
            let value = match rule {
                Rule::Present | Rule::ImageUrl => r#""https://example.invalid/x""#,
                Rule::PromptObject => r#"{"id":"pmpt_1"}"#,
            };
            let upper = name.to_uppercase();
            let escaped = format!(
                r"\u{:04x}{}",
                name.chars().next().unwrap() as u32,
                &name[1..]
            );
            for spelling in [name.to_owned(), upper, escaped] {
                for body in with_field(&format!(r#""{spelling}":{value}"#)) {
                    assert_eq!(messages(&body), UNPRICED, "{name}: {body}");
                    assert_eq!(chat(&body, row(100_000, None)), UNPRICED, "{name}: {body}");
                    assert_eq!(
                        responses(&body, row(100_000, Some(10))),
                        UNPRICED,
                        "{name}: {body}"
                    );
                }
            }
        }
    }

    /// A `null` value, inline data, plain text and a string `prompt` carry no provider-side input.
    #[test]
    fn null_inline_and_textual_values_are_not_provider_side_inputs() {
        for field in [
            r#""previous_response_id":null"#,
            r#""conversation":null"#,
            r#""container":null"#,
            r#""image_url":"data:image/png;base64,AAAA""#,
            r#""image_url":{"url":"data:image/png;base64,AAAA","detail":"low"}"#,
            r#""image_url":null"#,
            r#""prompt":"say hello""#,
            r#""note":"file_id and previous_response_id are only words here""#,
            r#""source":{"type":"base64","media_type":"image/png","data":"AAAA"}"#,
        ] {
            for body in with_field(field) {
                assert!(messages(&body).is_ok(), "{body}");
            }
        }
    }

    #[test]
    fn a_remote_image_is_refused_in_each_of_its_spellings() {
        for field in [
            r#""image_url":"https://example.invalid/a.png""#,
            r#""image_url":{"url":"https://example.invalid/a.png"}"#,
            r#""image_url":{"url":"http://example.invalid/a.png","detail":"low"}"#,
            r#""image_url":{"url":7}"#,
            r#""image_url":7"#,
            r#""image_url":true"#,
        ] {
            for body in with_field(field) {
                assert_eq!(messages(&body), UNPRICED, "{body}");
            }
        }
    }

    #[test]
    fn a_source_of_type_url_is_refused_and_an_inline_source_is_not() {
        for body in [
            r#"{"model":"m","max_tokens":1,"messages":[{"content":[{"type":"image","source":{"type":"url","url":"https://x.invalid/a.png"}}]}]}"#,
            r#"{"model":"m","max_tokens":1,"messages":[{"content":[{"type":"document","source":{"type":"URL","url":"https://x.invalid/a.pdf"}}]}]}"#,
            r#"{"model":"m","max_tokens":1,"messages":[{"content":[{"type":"image","source":{"url":"https://x.invalid/a.png","type":"url"}}]}]}"#,
        ] {
            assert_eq!(messages(body), UNPRICED, "{body}");
        }
    }

    #[test]
    fn a_stored_prompt_object_is_refused_and_a_prompt_string_is_not() {
        assert_eq!(
            responses(
                r#"{"model":"m","prompt":{"id":"pmpt_1","version":"2"}}"#,
                row(100_000, Some(5))
            ),
            UNPRICED
        );
        assert!(responses(r#"{"model":"m","prompt":"inline"}"#, row(100_000, Some(5))).is_ok());
    }

    /// A tool entry the route allows is forwarded (judged) unchanged; a hosted tool is refused.
    #[test]
    fn only_plain_function_or_custom_tools_are_allowed_per_route() {
        let function = r#"{"type":"function","function":{"name":"f","parameters":{"type":"object","properties":{"file_id":{"type":"string"}}}}}"#;
        let flat = r#"{"type":"function","name":"f","parameters":{"type":"object"}}"#;
        let custom = r#"{"type":"custom","name":"c"}"#;
        let anthropic = r#"{"name":"f","description":"d","input_schema":{"type":"object"}}"#;
        let anthropic_custom = r#"{"type":"custom","name":"f","input_schema":{"type":"object"}}"#;
        let body = |tools: &str| format!(r#"{{"model":"m","max_tokens":10,"tools":[{tools}]}}"#);
        // Allowed, and not an unpriced refusal.
        assert!(chat(&body(function), row(100_000, None)).is_ok());
        assert!(responses(&body(flat), row(100_000, Some(10))).is_ok());
        assert!(responses(&body(custom), row(100_000, Some(10))).is_ok());
        assert!(messages(&body(anthropic)).is_ok());
        assert!(messages(&body(anthropic_custom)).is_ok());
        assert!(messages(r#"{"model":"m","max_tokens":10,"tools":[]}"#).is_ok());
        assert!(messages(r#"{"model":"m","max_tokens":10,"tools":null}"#).is_ok());
        // Hosted tools, per route.
        let chat_hosted = [
            r#"{"type":"web_search_preview"}"#,
            r#"{"type":"code_interpreter"}"#,
            r#"{"type":"file_search"}"#,
            r#"{"type":"computer_use_preview"}"#,
            r#"{"name":"f"}"#,
            r#"{"type":"custom","name":"c"}"#,
        ];
        for tool in chat_hosted {
            assert_eq!(chat(&body(tool), row(100_000, None)), UNPRICED, "{tool}");
        }
        let responses_hosted = [
            r#"{"type":"web_search"}"#,
            r#"{"type":"web_search_preview"}"#,
            r#"{"type":"code_interpreter","container":{"type":"auto"}}"#,
            r#"{"type":"file_search","vector_store_ids":["vs_1"]}"#,
            r#"{"type":"computer_use_preview"}"#,
            r#"{"type":"mcp","server_url":"https://x.invalid"}"#,
            r#"{"type":"image_generation"}"#,
            r#"{"name":"f"}"#,
        ];
        for tool in responses_hosted {
            assert_eq!(
                responses(&body(tool), row(100_000, Some(10))),
                UNPRICED,
                "{tool}"
            );
        }
        let anthropic_hosted = [
            r#"{"type":"web_search_20250305","name":"web_search"}"#,
            r#"{"type":"code_execution_20250522","name":"code_execution"}"#,
            r#"{"type":"computer_20250124","name":"computer"}"#,
            r#"{"type":"bash_20250124","name":"bash"}"#,
            r#"{"type":"text_editor_20250124","name":"e"}"#,
            r#"{"type":"function","name":"f"}"#,
        ];
        for tool in anthropic_hosted {
            assert_eq!(messages(&body(tool)), UNPRICED, "{tool}");
        }
        // One hosted tool among plain ones still refuses; a repeated or non-string `type` does too;
        // a case-variant `Tools` key is the same key; a non-array `tools` is unreadable.
        assert_eq!(
            chat(
                &body(&format!(r#"{function},{{"type":"web_search_preview"}}"#)),
                row(100_000, None)
            ),
            UNPRICED
        );
        assert_eq!(
            chat(
                &body(r#"{"type":"function","type":"web_search_preview"}"#),
                row(100_000, None)
            ),
            UNPRICED
        );
        assert_eq!(chat(&body(r#"{"type":7}"#), row(100_000, None)), UNPRICED);
        assert_eq!(
            messages(r#"{"model":"m","max_tokens":10,"Tools":[{"type":"web_search_20250305"}]}"#),
            UNPRICED
        );
        assert_eq!(
            messages(r#"{"model":"m","max_tokens":10,"tools":"web_search"}"#),
            Err("budget_liability")
        );
        assert_eq!(
            messages(r#"{"model":"m","max_tokens":10,"tools":[7]}"#),
            Err("budget_liability")
        );
    }

    /// AC11 — a repeated top-level key is refused whether or not the judge reads it, however it is
    /// spelled.
    #[test]
    fn a_repeated_unjudged_top_level_key_is_refused() {
        for body in [
            r#"{"model":"m","max_tokens":1,"messages":[],"messages":[{"role":"user"}]}"#,
            r#"{"model":"m","max_tokens":1,"messages":[],"Messages":[]}"#,
            r#"{"model":"m","max_tokens":1,"metadata":null,"metadata":null}"#,
            r#"{"model":"m","max_tokens":1,"mess\u0061ges":[],"messages":[]}"#,
            r#"{"model":"m","max_tokens":1,"tools":[],"tools":[]}"#,
        ] {
            assert_eq!(messages(body), Err("budget_liability"), "{body}");
        }
        assert!(messages(r#"{"model":"m","max_tokens":1,"messages":[],"metadata":{}}"#).is_ok());
    }
}
