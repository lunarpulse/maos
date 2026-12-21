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

fn classify(key: &str) -> Class {
    if let Some(index) = JUDGED.iter().position(|judged| *judged == key) {
        return Class::Exact(index);
    }
    // Simple case folding in both directions covers `U+017F` (folds with `s`) and `U+212A`
    // (folds with `k`), which a plain ASCII lowercase comparison would miss.
    let folded = || {
        key.chars()
            .flat_map(char::to_uppercase)
            .flat_map(char::to_lowercase)
    };
    if JUDGED.iter().any(|judged| folded().eq(judged.chars())) {
        Class::Variant
    } else {
        Class::Other
    }
}

/// Reads one object key: its DECODED text (an escape is resolved before it is compared).
struct KeyClass;

impl<'de> DeserializeSeed<'de> for KeyClass {
    type Value = Class;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Class, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl Visitor<'_> for KeyClass {
    type Value = Class;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an object key")
    }
    fn visit_str<E: de::Error>(self, key: &str) -> Result<Class, E> {
        Ok(classify(key))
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

struct Top<'a>(&'a mut Fields);

impl<'de> Visitor<'de> for Top<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("one JSON object")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(class) = map.next_key_seed(KeyClass)? {
            match class {
                Class::Exact(index) => {
                    let value = map.next_value_seed(ScalarSeed)?;
                    if self.0[index].replace(value).is_some() {
                        return Err(de::Error::custom("repeated judged key"));
                    }
                }
                Class::Variant => return Err(de::Error::custom("ambiguous judged key")),
                // Every other field is skipped without being built.
                Class::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(())
    }
}

/// Read the judged keys of exactly one top-level JSON object, or `Err(())`.
fn read_fields(body: &[u8]) -> Result<Fields, ()> {
    let mut fields: Fields = Default::default();
    // `serde_json` does not validate the UTF-8 of a string it skips, so the whole body is
    // validated once here: text a provider might decode differently is never judged.
    let text = std::str::from_utf8(body).map_err(|_| ())?;
    let mut reader = serde_json::Deserializer::from_str(text);
    reader.deserialize_map(Top(&mut fields)).map_err(|_| ())?;
    // Only whitespace may follow the object.
    reader.end().map_err(|_| ())?;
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
    let fields = read_fields(body).map_err(|()| LIABILITY)?;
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
        // A repeated UNJUDGED key is not the meter's concern.
        assert!(messages(r#"{"model":"m","max_tokens":1,"x":1,"x":2}"#).is_ok());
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
}
