//! The specification's form of an Agent Card (A2A 8.4.1): what is signed, and what a signature is checked against.
//! Default-valued plain fields and empty non-REQUIRED repeated and map fields are removed; REQUIRED fields, members
//! with presence (`optional`, messages, oneof members) and every member this table does not know stay.
//!
//! The table follows `specification/a2a.proto` at tag v1.0.1.

use serde_json::{Map, Value};

/// How one known member is treated.
#[derive(Clone, Copy)]
enum Field {
    /// Kept as it is, whatever it holds (REQUIRED or `optional` scalars, and `Struct`s).
    Kept,
    /// A plain scalar: removed when it holds its default.
    Scalar,
    /// A message, a REQUIRED one included: kept, and its members treated by its table.
    One(Table),
    /// A REQUIRED list: kept, its elements treated.
    All(Table),
    /// A repeated field that is not REQUIRED: removed when empty.
    Many(Option<Table>),
    /// A map that is not REQUIRED: removed when empty.
    Map(Table),
}

type Table = fn(&str) -> Option<Field>;

/// `card` in the specification's form. `signatures` is the caller's to remove.
pub(crate) fn specification_form(card: &Map<String, Value>) -> Map<String, Value> {
    message(card, agent_card)
}

fn message(object: &Map<String, Value>, table: Table) -> Map<String, Value> {
    object
        .iter()
        .filter_map(|(name, value)| match table(name) {
            None | Some(Field::Kept) => Some((name.clone(), value.clone())),
            Some(field) => member(value, field).map(|value| (name.clone(), value)),
        })
        .collect()
}

/// A value of another shape than the table expects is left as it is: the signature then decides.
fn member(value: &Value, field: Field) -> Option<Value> {
    let nested = |value: &Value, table: Table| match value {
        Value::Object(object) => Value::Object(message(object, table)),
        other => other.clone(),
    };
    let each = |items: &[Value], table: Option<Table>| {
        Value::Array(
            items
                .iter()
                .map(|item| table.map_or_else(|| item.clone(), |table| nested(item, table)))
                .collect(),
        )
    };
    match (field, value) {
        // An unset member: proto JSON reads `null` as absent.
        (Field::Scalar | Field::Many(_) | Field::Map(_), Value::Null) => None,
        (Field::Scalar, Value::Bool(false)) => None,
        (Field::Scalar, Value::String(text)) if text.is_empty() => None,
        (Field::Many(_), Value::Array(items)) if items.is_empty() => None,
        (Field::Many(table), Value::Array(items)) => Some(each(items, table)),
        (Field::Map(_), Value::Object(entries)) if entries.is_empty() => None,
        (Field::Map(table), Value::Object(entries)) => Some(Value::Object(
            entries
                .iter()
                .map(|(key, entry)| (key.clone(), nested(entry, table)))
                .collect(),
        )),
        (Field::One(table), value) => Some(nested(value, table)),
        (Field::All(table), Value::Array(items)) => Some(each(items, Some(table))),
        (_, value) => Some(value.clone()),
    }
}

fn agent_card(name: &str) -> Option<Field> {
    Some(match name {
        "supportedInterfaces" => Field::All(agent_interface),
        "provider" => Field::One(nothing_removed),
        "capabilities" => Field::One(agent_capabilities),
        "securitySchemes" => Field::Map(security_scheme),
        "securityRequirements" => Field::Many(Some(security_requirement)),
        "skills" => Field::All(agent_skill),
        _ => return None,
    })
}

/// A message whose known members are all REQUIRED (`AgentProvider`).
fn nothing_removed(_: &str) -> Option<Field> {
    None
}

fn agent_interface(name: &str) -> Option<Field> {
    (name == "tenant").then_some(Field::Scalar)
}

fn agent_capabilities(name: &str) -> Option<Field> {
    (name == "extensions").then_some(Field::Many(Some(agent_extension)))
}

fn agent_extension(name: &str) -> Option<Field> {
    matches!(name, "uri" | "description" | "required").then_some(Field::Scalar)
}

fn agent_skill(name: &str) -> Option<Field> {
    Some(match name {
        "examples" | "inputModes" | "outputModes" => Field::Many(None),
        "securityRequirements" => Field::Many(Some(security_requirement)),
        _ => return None,
    })
}

fn security_requirement(name: &str) -> Option<Field> {
    (name == "schemes").then_some(Field::Map(string_list))
}

fn string_list(name: &str) -> Option<Field> {
    (name == "list").then_some(Field::Many(None))
}

fn security_scheme(name: &str) -> Option<Field> {
    Some(match name {
        "apiKeySecurityScheme" | "openIdConnectSecurityScheme" | "mtlsSecurityScheme" => {
            Field::One(described)
        }
        "httpAuthSecurityScheme" => Field::One(http_auth),
        "oauth2SecurityScheme" => Field::One(oauth2),
        _ => return None,
    })
}

fn described(name: &str) -> Option<Field> {
    (name == "description").then_some(Field::Scalar)
}

fn http_auth(name: &str) -> Option<Field> {
    matches!(name, "description" | "bearerFormat").then_some(Field::Scalar)
}

fn oauth2(name: &str) -> Option<Field> {
    Some(match name {
        "description" | "oauth2MetadataUrl" => Field::Scalar,
        "flows" => Field::One(oauth_flows),
        _ => return None,
    })
}

fn oauth_flows(name: &str) -> Option<Field> {
    Some(match name {
        "authorizationCode" => Field::One(authorization_code),
        "clientCredentials" => Field::One(client_credentials),
        "implicit" => Field::One(implicit),
        "password" => Field::One(password),
        "deviceCode" => Field::One(device_code),
        _ => return None,
    })
}

fn authorization_code(name: &str) -> Option<Field> {
    matches!(name, "refreshUrl" | "pkceRequired").then_some(Field::Scalar)
}

fn client_credentials(name: &str) -> Option<Field> {
    (name == "refreshUrl").then_some(Field::Scalar)
}

fn device_code(name: &str) -> Option<Field> {
    (name == "refreshUrl").then_some(Field::Scalar)
}

fn implicit(name: &str) -> Option<Field> {
    Some(match name {
        "authorizationUrl" | "refreshUrl" => Field::Scalar,
        "scopes" => Field::Map(nothing_removed),
        _ => return None,
    })
}

fn password(name: &str) -> Option<Field> {
    Some(match name {
        "tokenUrl" | "refreshUrl" => Field::Scalar,
        "scopes" => Field::Map(nothing_removed),
        _ => return None,
    })
}
