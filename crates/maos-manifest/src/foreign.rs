//! Story 38.1 — the declarations of a hosted foreign agent: the `container` class form's `[container]` table, a
//! Worker's `protocol = "acp"` with `[cli_wrapper.acp]`, and the two model tables of `[capabilities.required]`.
//! Every refusal names its field. Operator-owned policy (approval, budget, host paths, credentials, tool cost) has
//! no key here: an unknown key is refused.

use std::collections::{BTreeMap, BTreeSet};

use maos_domain::host_grant::EgressDestination;
use serde::{Deserialize, Serialize};

use crate::manifest::ManifestError;

/// The first manifest schema that can declare the `container` form or a model table.
pub const CONTAINER_SINCE_SCHEMA: u32 = 10;
/// The first `[cli_wrapper]` schema that can declare `protocol`.
pub const ACP_SINCE_WRAPPER_SCHEMA: u32 = 3;

fn refuse(field: &str, reason: &str) -> ManifestError {
    ManifestError::Toml(format!("validation failed for {field}: {reason}"))
}

/// An in-image executable: relative, at most 255 bytes, no empty, `.` or `..` segment, no NUL.
fn check_executable(field: &str, path: &str) -> Result<(), ManifestError> {
    if path.len() > 255 {
        return Err(refuse(field, "more than 255 bytes"));
    }
    if path.contains('\0') {
        return Err(refuse(field, "holds NUL"));
    }
    if path.starts_with('/') {
        return Err(refuse(field, "must be relative"));
    }
    if path.split('/').any(|segment| segment == "..") {
        return Err(refuse(field, "holds `..`"));
    }
    if path
        .split('/')
        .any(|segment| segment.is_empty() || segment == ".")
    {
        return Err(refuse(field, "holds an empty or `.` segment"));
    }
    Ok(())
}

/// At most 16 arguments of at most 256 bytes, no NUL.
fn check_argv(field: &str, argv: &[String]) -> Result<(), ManifestError> {
    if argv.len() > 16 {
        return Err(refuse(field, "more than 16 items"));
    }
    if argv
        .iter()
        .any(|item| item.len() > 256 || item.contains('\0'))
    {
        return Err(refuse(field, "an item holds NUL or more than 256 bytes"));
    }
    Ok(())
}

/// At most 16 non-secret variables; a name is `[A-Z_][A-Z0-9_]*` and never `MAOS_*`.
fn check_env(field: &str, env: &BTreeMap<String, String>) -> Result<(), ManifestError> {
    if env.len() > 16 {
        return Err(refuse(field, "more than 16 entries"));
    }
    for (name, value) in env {
        let well_formed = name
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_uppercase() || b == b'_' || (i > 0 && b.is_ascii_digit()))
            && !name.is_empty();
        if !well_formed {
            return Err(refuse(
                field,
                &format!("name {name:?} is not [A-Z_][A-Z0-9_]*"),
            ));
        }
        if name.starts_with("MAOS_") {
            return Err(refuse(field, &format!("name {name:?} is reserved (MAOS_)")));
        }
        if value.len() > 256 || value.contains('\0') {
            return Err(refuse(
                field,
                &format!("the value of {name} holds NUL or more than 256 bytes"),
            ));
        }
    }
    Ok(())
}

/// The name of one entry of the verified image lock. The default entry is never what a package asks for.
fn check_image_pin(field: &str, pin: &str) -> Result<(), ManifestError> {
    if pin.is_empty() || pin == "default" {
        return Err(refuse(field, "must name one lock entry, not the default"));
    }
    if pin.len() > 255 || pin.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(refuse(
            field,
            "more than 255 bytes, or holds spaces or control characters",
        ));
    }
    Ok(())
}

fn check_egress(field: &str, egress: &[EgressDestination]) -> Result<(), ManifestError> {
    for (index, destination) in egress.iter().enumerate() {
        if egress[..index].contains(destination) {
            return Err(refuse(
                field,
                &format!("duplicate destination {destination}"),
            ));
        }
    }
    Ok(())
}

/// The frame protocol on a container's stdio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContainerWire {
    /// `Content-Length` plus CBOR frames (ADR-032).
    #[serde(rename = "adr032")]
    Adr032,
}

/// `[container]`: required with `forms = ["container"]`, forbidden otherwise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContainerSection {
    pub image_pin: String,
    pub executable: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub argv: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    pub wire: ContainerWire,
    /// Requested authorities, bounded by the host grant; absent denies all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub egress: Vec<EgressDestination>,
}

impl ContainerSection {
    /// # Errors
    /// The field that is missing, unknown or out of its rule.
    pub fn from_toml_str(text: &str) -> Result<Self, ManifestError> {
        let section: Self =
            toml::from_str(text).map_err(|error| refuse("container", &error.to_string()))?;
        check_image_pin("container.image_pin", &section.image_pin)?;
        check_executable("container.executable", &section.executable)?;
        check_argv("container.argv", &section.argv)?;
        check_env("container.env", &section.env)?;
        check_egress("container.egress", &section.egress)?;
        Ok(section)
    }

    /// The `[container]` table of a manifest whose class declares `forms`: present exactly with the `container`
    /// form.
    ///
    /// # Errors
    /// Missing with the form, present without it, or a table out of its rules.
    pub fn of(root: &toml::Value, forms: &[String]) -> Result<Option<Self>, ManifestError> {
        let declared = forms.iter().any(|form| form == "container");
        match (root.get("container"), declared) {
            (None, false) => Ok(None),
            (None, true) => Err(refuse("container", "required with forms = [\"container\"]")),
            (Some(_), false) => Err(refuse("container", "only the container form declares it")),
            (Some(table), true) => {
                let text = toml::to_string(table)
                    .map_err(|error| refuse("container", &error.to_string()))?;
                Self::from_toml_str(&text).map(Some)
            }
        }
    }
}

/// The names of the operator's filesystem roots an agent asks for; the operator maps a name to a path.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcpFs {
    #[serde(default)]
    pub read_roots: Vec<String>,
    #[serde(default)]
    pub write_roots: Vec<String>,
}

/// `[cli_wrapper.acp]`, required with `protocol = "acp"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcpSection {
    /// The wire integer of the ACP `initialize` request, not a schema release.
    pub protocol_version: u32,
    pub image_pin: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub fs: AcpFs,
}

impl AcpSection {
    fn validate(self) -> Result<Self, ManifestError> {
        if self.protocol_version != 1 {
            return Err(refuse(
                "cli_wrapper.acp.protocol_version",
                "only 1 is spoken",
            ));
        }
        check_image_pin("cli_wrapper.acp.image_pin", &self.image_pin)?;
        check_env("cli_wrapper.acp.env", &self.env)?;
        for (field, names) in [
            ("cli_wrapper.acp.fs.read_roots", &self.fs.read_roots),
            ("cli_wrapper.acp.fs.write_roots", &self.fs.write_roots),
        ] {
            if names.len() > 8 {
                return Err(refuse(field, "more than 8 names"));
            }
            let mut seen = BTreeSet::new();
            for name in names {
                if !is_root_name(name) || !seen.insert(name) {
                    return Err(refuse(
                        field,
                        &format!("{name:?} is not a plain name listed once"),
                    ));
                }
            }
        }
        Ok(self)
    }

    /// Take `protocol` and `acp` out of a `[cli_wrapper]` table of wrapper schema `schema`, before its strict
    /// parse (which knows neither key, so a launch path that does not take them refuses the manifest). `None` is
    /// today's Worker.
    ///
    /// # Errors
    /// Either key below wrapper schema 3, one without the other, an unknown protocol, or a Worker whose `command`,
    /// `argv_prefix`, posture or output shape is not the ACP one.
    pub fn take(section: &mut toml::Value, schema: u32) -> Result<Option<Self>, ManifestError> {
        let Some(table) = section.as_table_mut() else {
            return Ok(None);
        };
        let (protocol, acp) = (table.remove("protocol"), table.remove("acp"));
        if protocol.is_none() && acp.is_none() {
            return Ok(None);
        }
        if schema < ACP_SINCE_WRAPPER_SCHEMA {
            return Err(refuse(
                "cli_wrapper.protocol",
                "needs [cli_wrapper] manifest_schema_version = 3",
            ));
        }
        match protocol.as_ref().and_then(toml::Value::as_str) {
            Some("acp") => {}
            None if protocol.is_none() => {
                return Err(refuse("cli_wrapper.acp", "only with protocol = \"acp\""))
            }
            _ => {
                return Err(refuse(
                    "cli_wrapper.protocol",
                    "the one protocol is \"acp\"",
                ))
            }
        }
        let Some(acp) = acp else {
            return Err(refuse(
                "cli_wrapper.acp",
                "required with protocol = \"acp\"",
            ));
        };
        let acp: Self = acp
            .try_into()
            .map_err(|error: toml::de::Error| refuse("cli_wrapper.acp", &error.to_string()))?;
        let text = |key: &str| table.get(key).and_then(toml::Value::as_str);
        // The command is an executable inside the image: it is never looked up on the Host's PATH.
        check_executable("cli_wrapper.command", text("command").unwrap_or_default())?;
        let argv: Vec<String> = match table.get("argv_prefix") {
            None => Vec::new(),
            Some(value) => value.clone().try_into().map_err(|error: toml::de::Error| {
                refuse("cli_wrapper.argv_prefix", &error.to_string())
            })?,
        };
        check_argv("cli_wrapper.argv_prefix", &argv)?;
        if text("output_shape_version") != Some("acp-v1") {
            return Err(refuse(
                "cli_wrapper.output_shape_version",
                "must be \"acp-v1\"",
            ));
        }
        let posture = |key: &str| {
            table
                .get("posture")
                .and_then(|posture| posture.get(key))
                .and_then(toml::Value::as_str)
        };
        if posture("stdio_shape") != Some("json_rpc_over_stdio") {
            return Err(refuse(
                "cli_wrapper.posture.stdio_shape",
                "must be json_rpc_over_stdio",
            ));
        }
        if posture("control_channel") != Some("signals") {
            return Err(refuse(
                "cli_wrapper.posture.control_channel",
                "must be signals",
            ));
        }
        acp.validate().map(Some)
    }
}

/// `[capabilities.required.inference]`: the models the Spirit may ask for, `provider/model`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InferenceCapability {
    pub models: Vec<String>,
}

/// `[capabilities.required.tool_call]`: the tools the Spirit may call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolCallCapability {
    pub tools: Vec<String>,
}

/// The two model tables of `[capabilities.required]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelCapabilities {
    pub inference: Option<InferenceCapability>,
    pub tool_call: Option<ToolCallCapability>,
}

/// Whether `name` is an fs-root name, `[a-z0-9_-]{1,64}`: what a manifest lists and `[host.foreign_fs_roots]` maps.
#[must_use]
pub fn is_root_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Whether `name` is a tool name, `[a-z0-9_.-]{1,64}`: what a manifest lists and `[host.foreign_tools]` classifies.
#[must_use]
pub fn is_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
}

fn distinct(field: &str, names: &[String], most: usize) -> Result<(), ManifestError> {
    if names.is_empty() || names.len() > most {
        return Err(refuse(field, &format!("1 to {most} entries")));
    }
    let unique: BTreeSet<&String> = names.iter().collect();
    if unique.len() != names.len() {
        return Err(refuse(field, "an entry is listed twice"));
    }
    Ok(())
}

impl ModelCapabilities {
    /// The tables of `required` (`[capabilities.required]`), each checked on its own rules. No schema is judged
    /// here: [`Self::of`] does that.
    ///
    /// # Errors
    /// The field that is missing, unknown or out of its rule.
    pub fn parse(
        inference: Option<toml::Value>,
        tool_call: Option<toml::Value>,
    ) -> Result<Self, ManifestError> {
        let inference = inference
            .map(|table| {
                let table: InferenceCapability =
                    table.try_into().map_err(|error: toml::de::Error| {
                        refuse("capabilities.required.inference", &error.to_string())
                    })?;
                let field = "capabilities.required.inference.models";
                distinct(field, &table.models, 16)?;
                for model in &table.models {
                    let named = model
                        .split_once('/')
                        .is_some_and(|(provider, name)| !provider.is_empty() && !name.is_empty());
                    if !named || model.len() > 128 || model.chars().any(char::is_control) {
                        return Err(refuse(field, &format!("{model:?} is not provider/model")));
                    }
                }
                Ok(table)
            })
            .transpose()?;
        let tool_call = tool_call
            .map(|table| {
                let table: ToolCallCapability =
                    table.try_into().map_err(|error: toml::de::Error| {
                        refuse("capabilities.required.tool_call", &error.to_string())
                    })?;
                let field = "capabilities.required.tool_call.tools";
                distinct(field, &table.tools, 32)?;
                for tool in &table.tools {
                    if !is_tool_name(tool) {
                        return Err(refuse(
                            field,
                            &format!("{tool:?} is not [a-z0-9_.-]{{1,64}}"),
                        ));
                    }
                }
                Ok(table)
            })
            .transpose()?;
        Ok(Self {
            inference,
            tool_call,
        })
    }

    /// The model tables of a manifest of `declared_schema`. Below schema 10 a model table is refused, never
    /// dropped.
    ///
    /// # Errors
    /// As [`Self::parse`], or a table on an older schema.
    pub fn of(root: &toml::Value, declared_schema: u32) -> Result<Self, ManifestError> {
        let table = |name: &str| {
            root.get("capabilities")
                .and_then(|capabilities| capabilities.get("required"))
                .and_then(|required| required.get(name))
                .cloned()
        };
        let (inference, tool_call) = (table("inference"), table("tool_call"));
        if declared_schema < CONTAINER_SINCE_SCHEMA {
            for (name, present) in [("inference", &inference), ("tool_call", &tool_call)] {
                if present.is_some() {
                    return Err(refuse(
                        &format!("capabilities.required.{name}"),
                        &format!("needs manifest_schema_version >= {CONTAINER_SINCE_SCHEMA}"),
                    ));
                }
            }
        }
        Self::parse(inference, tool_call)
    }
}
