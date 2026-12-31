//! Story 38.1 — every new declaration parses and re-serialises to itself, and every malformed one is refused with an
//! error naming its field. One case, one test.

use maos_manifest::{
    AcpSection, ContainerSection, ContainerWire, ManifestDocument, ModelCapabilities,
};

const CONTAINER: &str = r#"
image_pin = "ghcr.io/example/agent@sha256:1111"
executable = "bin/agent"
argv = ["--serve"]
wire = "adr032"
env = { LOG_LEVEL = "info" }
egress = []
"#;

/// The real agent's Worker table: an ACP server inside an image.
const ACP: &str = r#"
manifest_schema_version = 3
protocol = "acp"
command = "docker-agent"
argv_prefix = ["serve", "acp", "/agent.yaml"]
output_shape_version = "acp-v1"

[posture]
stdio_shape = "json_rpc_over_stdio"
control_channel = "signals"

[acp]
protocol_version = 1
image_pin = "maos/docker-agent@sha256:2222"
env = { TELEMETRY_ENABLED = "false", DOCKER_AGENT_HIDE_TELEMETRY_BANNER = "1", DOCKER_AGENT_NO_TOUR = "1" }
fs = { read_roots = ["workspace"], write_roots = ["workspace", "scratch"] }
"#;

fn class(forms: &str, schema: u32) -> String {
    format!(
        "[class]\nname = \"agent\"\nversion = \"1.0.0\"\nabi = \"1.0\"\nmanifest_schema_version = {schema}\n\
         min_substrate_version = \"0.0.0\"\nforms = [{forms}]\ntrust_tier = \"local\"\ndescription = \"d\"\n"
    )
}

fn value(text: &str) -> toml::Value {
    toml::from_str(text).unwrap()
}

fn container_with(from: &str, to: &str) -> String {
    assert!(CONTAINER.contains(from), "{from}");
    let refused = ContainerSection::from_toml_str(&CONTAINER.replace(from, to));
    refused.expect_err(to).to_string()
}

fn acp_refusal(from: &str, to: &str) -> String {
    assert!(ACP.contains(from), "{from}");
    let mut section = value(&ACP.replace(from, to));
    AcpSection::take(&mut section, 3).expect_err(to).to_string()
}

fn names(error: &str, field: &str, why: &str) {
    assert!(error.contains(field) && error.contains(why), "{error}");
}

#[test]
fn a_container_package_parses_and_reserialises_to_itself() {
    let class_text = class("\"container\"", 10);
    let parsed = ManifestDocument::parse(class_text.as_bytes())
        .unwrap()
        .class_section()
        .unwrap()
        .unwrap();
    assert_eq!(parsed.forms, ["container"]);
    let root = value(&format!("{class_text}[container]\n{CONTAINER}"));
    let section = ContainerSection::of(&root, &parsed.forms).unwrap().unwrap();
    assert_eq!(section.wire, ContainerWire::Adr032);
    let again = ContainerSection::from_toml_str(&toml::to_string(&section).unwrap()).unwrap();
    assert_eq!(again, section);
}

#[test]
fn the_real_agents_worker_table_parses_and_reserialises_to_itself() {
    let mut section = value(ACP);
    section
        .as_table_mut()
        .unwrap()
        .remove("manifest_schema_version");
    let acp = AcpSection::take(&mut section, 3).unwrap().unwrap();
    assert_eq!(acp.env.len(), 3);
    assert!(section.get("protocol").is_none() && section.get("acp").is_none());
    let text = toml::to_string(&acp).unwrap();
    assert_eq!(toml::from_str::<AcpSection>(&text).unwrap(), acp);
}

#[test]
fn model_tables_parse_on_schema_10() {
    let root = value(
        "[capabilities.required.inference]\nmodels = [\"openai/gpt-x\"]\n\
         [capabilities.required.tool_call]\ntools = [\"repo.search\"]\n",
    );
    let tables = ModelCapabilities::of(&root, 10).unwrap();
    assert_eq!(tables.inference.unwrap().models, ["openai/gpt-x"]);
    assert_eq!(tables.tool_call.unwrap().tools, ["repo.search"]);
}

#[test]
fn an_absolute_executable_is_refused() {
    let error = container_with("\"bin/agent\"", "\"/bin/agent\"");
    names(&error, "container.executable", "relative");
}

#[test]
fn a_parent_segment_in_the_executable_is_refused() {
    let error = container_with("\"bin/agent\"", "\"bin/../agent\"");
    names(&error, "container.executable", "`..`");
}

#[test]
fn a_nul_in_the_executable_is_refused() {
    let error = container_with("\"bin/agent\"", "\"bin/\\u0000\"");
    names(&error, "container.executable", "NUL");
}

#[test]
fn a_missing_image_pin_is_refused() {
    let error = container_with("image_pin = \"ghcr.io/example/agent@sha256:1111\"\n", "");
    names(&error, "container", "image_pin");
}

#[test]
fn a_default_only_image_pin_is_refused() {
    let error = container_with("\"ghcr.io/example/agent@sha256:1111\"", "\"default\"");
    names(&error, "container.image_pin", "default");
}

#[test]
fn acp_without_its_table_is_refused() {
    let without = ACP.split("[acp]").next().unwrap();
    let error = AcpSection::take(&mut value(without), 3)
        .unwrap_err()
        .to_string();
    names(&error, "cli_wrapper.acp", "required");
}

#[test]
fn acp_below_wrapper_schema_3_is_refused() {
    let error = AcpSection::take(&mut value(ACP), 2)
        .unwrap_err()
        .to_string();
    names(
        &error,
        "cli_wrapper.protocol",
        "manifest_schema_version = 3",
    );
}

#[test]
fn a_model_table_on_schema_9_is_refused() {
    let root = value("[capabilities.required.inference]\nmodels = [\"openai/gpt-x\"]\n");
    let error = ModelCapabilities::of(&root, 9).unwrap_err().to_string();
    names(&error, "capabilities.required.inference", ">= 10");
}

#[test]
fn a_container_table_on_schema_9_is_refused() {
    let form = class("\"container\"", 9);
    let error = ManifestDocument::parse(form.as_bytes())
        .unwrap()
        .class_section()
        .unwrap_err()
        .to_string();
    names(&error, "class.forms", "manifest_schema_version >= 10");
    let native = value(&format!(
        "{}[container]\n{CONTAINER}",
        class("\"subprocess\"", 9)
    ));
    let error = ContainerSection::of(&native, &["subprocess".to_owned()])
        .unwrap_err()
        .to_string();
    names(&error, "container", "only the container form");
}

#[test]
fn a_foreign_protocol_value_is_refused() {
    let error = acp_refusal("protocol = \"acp\"", "protocol = \"a2a\"");
    names(&error, "cli_wrapper.protocol", "acp");
    let wire = container_with("\"adr032\"", "\"grpc\"");
    names(&wire, "container", "grpc");
}

#[test]
fn an_unknown_key_is_refused() {
    let error = container_with("wire = \"adr032\"", "wire = \"adr032\"\nbudget_limit = 5");
    names(&error, "container", "budget_limit");
    let acp = acp_refusal(
        "protocol_version = 1",
        "protocol_version = 1\npermission_policy = \"allow\"",
    );
    names(&acp, "cli_wrapper.acp", "permission_policy");
}

#[test]
fn a_reserved_env_name_is_refused() {
    let error = container_with("LOG_LEVEL", "MAOS_HOME");
    names(&error, "container.env", "reserved");
}

#[test]
fn seventeen_env_entries_are_refused() {
    let many: Vec<String> = (0..17).map(|i| format!("V{i} = \"x\"")).collect();
    let error = container_with(
        "{ LOG_LEVEL = \"info\" }",
        &format!("{{ {} }}", many.join(", ")),
    );
    names(&error, "container.env", "more than 16");
}

#[test]
fn a_command_on_the_host_path_is_refused_for_acp() {
    let error = acp_refusal(
        "command = \"docker-agent\"",
        "command = \"/usr/bin/docker-agent\"",
    );
    names(&error, "cli_wrapper.command", "relative");
}

#[test]
fn an_acp_worker_needs_the_acp_posture_and_shape() {
    let posture = acp_refusal("json_rpc_over_stdio", "raw");
    names(
        &posture,
        "cli_wrapper.posture.stdio_shape",
        "json_rpc_over_stdio",
    );
    let shape = acp_refusal("\"acp-v1\"", "\"1.0.0\"");
    names(&shape, "cli_wrapper.output_shape_version", "acp-v1");
}

#[test]
fn an_fs_root_is_a_name_never_a_path() {
    let error = acp_refusal("[\"workspace\"]", "[\"/etc\"]");
    names(&error, "cli_wrapper.acp.fs.read_roots", "plain name");
}
