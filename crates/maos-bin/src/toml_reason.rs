#![forbid(unsafe_code)]

//! A TOML parse failure as a fixed reason and a position, never the parser's text.
//!
//! `toml::de::Error`'s `Display` quotes the offending source line. In a file an operator keeps
//! settings in (a registry URI, a DSN, an endpoint) that line may carry a credential, so no
//! refusal, report or log line interpolates it: it says that the file is not valid TOML and where.

/// `"line L, column C"` for `error`, raised while parsing `text`; `None` when the parser gives no
/// position.
#[must_use]
pub fn position(text: &str, error: &toml::de::Error) -> Option<String> {
    let span = error.span()?;
    let before = &text.as_bytes()[..span.start.min(text.len())];
    let line = before.iter().filter(|&&b| b == b'\n').count() + 1;
    let column = before.iter().rev().take_while(|&&b| b != b'\n').count() + 1;
    Some(format!("line {line}, column {column}"))
}

/// The field a serde `unknown field` / `missing field` message names, with that name only: such a
/// message holds schema or key names, where a type message quotes the offending value.
fn field_note(error: &toml::de::Error) -> Option<String> {
    let message = error.message();
    ["unknown field `", "missing field `"]
        .into_iter()
        .find(|prefix| message.starts_with(prefix))
        .and_then(|prefix| {
            let name = message[prefix.len()..].split('`').next()?;
            Some(format!("{}`{name}`", &prefix[..prefix.len() - 1]))
        })
}

/// A decode failure of an already parsed table (`toml::Value::try_into`), which has no position:
/// the unknown or missing field's name, else a fixed reason. A type message quotes the offending
/// value, which may be a credential.
#[must_use]
pub fn value(error: &toml::de::Error) -> String {
    field_note(error).unwrap_or_else(|| "a value has the wrong type or form".to_owned())
}

/// `"not valid TOML at line L, column C"` (or without a position when the parser gives none),
/// followed by the unknown or missing field's name when that is the failure.
#[must_use]
pub fn of(text: &str, error: &toml::de::Error) -> String {
    let mut reason = match position(text, error) {
        Some(at) => format!("not valid TOML at {at}"),
        None => "not valid TOML".to_owned(),
    };
    if let Some(note) = field_note(error) {
        reason.push_str(": ");
        reason.push_str(&note);
    }
    reason
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_the_position_and_never_the_source_text() {
        let text = "[registry]\nuri = \"https://user:CANARY-s3cret@host/x\" junk\n";
        let error = toml::from_str::<toml::Value>(text).unwrap_err();
        let reason = super::of(text, &error);
        assert!(reason.contains("line 2"), "{reason}");
        assert!(!reason.contains("CANARY"), "{reason}");
    }

    #[test]
    fn an_unknown_field_is_named_and_a_wrong_type_never_quotes_its_value() {
        #[derive(Debug, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        #[allow(dead_code)]
        struct Shape {
            port: u16,
        }
        let text = "port = 1\nextra_key = 2\n";
        let error = toml::from_str::<Shape>(text).unwrap_err();
        assert!(super::of(text, &error).ends_with("unknown field `extra_key`"));
        let text = "port = \"CANARY-s3cret\"\n";
        let error = toml::from_str::<Shape>(text).unwrap_err();
        assert!(!super::of(text, &error).contains("CANARY"));
    }
}
