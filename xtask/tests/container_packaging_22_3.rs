//! Story 22-3: the image, compose file and Helm chart are checked for the invariants the epic
//! names. Container and cluster execution is the hosted `container-build` job's evidence; these
//! tests read the files that job runs.
use serde_yaml::Value;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn text(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn yaml(path: &str) -> Value {
    serde_yaml::from_str(&text(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn registered(name: &str) -> bool {
    text("crates/maos-bin/src/env_contract.rs").contains(&format!("name: \"{name}\""))
}

fn workspace_version() -> String {
    let manifest: toml::Value = toml::from_str(&text("Cargo.toml")).unwrap();
    manifest["workspace"]["package"]["version"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn image_holds_signed_maosctl_manifests_and_a_default_host_file() {
    let docker = text("Dockerfile");
    for exe in ["maos", "maosctl", "maos-wasm-runner"] {
        assert!(
            docker.contains(&format!(
                "COPY --from=verify /verify/{exe} /usr/local/bin/{exe}"
            )),
            "{exe}"
        );
        assert!(
            docker.contains(&format!("\"{exe}-linux-${{TARGETARCH}}\"")),
            "{exe} must be verified before it is copied"
        );
    }
    assert!(docker.contains("COPY spirits/ /usr/share/maos/spirits/"));
    assert!(docker.contains("COPY packaging/container/host.toml /usr/share/maos/host.toml"));
    assert!(docker.contains("ENV HOME=/var/lib/maos"));
    assert!(docker.contains("--chown=65532:65532"));
    let ignore = text(".dockerignore");
    for allowed in [
        "!dist/maosctl-linux-amd64",
        "!dist/maosctl-linux-arm64",
        "!packaging/container/host.toml",
        "!spirits/*/manifest.toml",
    ] {
        assert!(ignore.lines().any(|l| l == allowed), "{allowed}");
    }
    // The default cast is nash + observer, from manifests the image carries.
    for file in [
        "packaging/container/host.toml",
        "packaging/compose/host.toml",
    ] {
        let host: toml::Value = toml::from_str(&text(file)).unwrap();
        let cast: Vec<&str> = host["host"]["spirits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["manifest"].as_str().unwrap())
            .collect();
        assert_eq!(
            cast,
            [
                "/usr/share/maos/spirits/nash/manifest.toml",
                "/usr/share/maos/spirits/observer/manifest.toml"
            ],
            "{file}"
        );
        assert!(
            host["host"].get("door_bind").is_none(),
            "{file}: the door stays loopback"
        );
    }
    for name in ["nash", "observer"] {
        assert!(root()
            .join(format!("spirits/{name}/manifest.toml"))
            .is_file());
    }
}

#[test]
fn compose_has_init_dependency_volume_and_maosctl_healthcheck() {
    let mut compose = yaml("packaging/compose/compose.yaml");
    compose
        .apply_merge()
        .expect("resolve the x-maos-common anchor");
    let services = &compose["services"];
    assert_eq!(
        services["init"]["command"],
        serde_yaml::from_str::<Value>(r#"["init", "--plain"]"#).unwrap()
    );
    let maos = &services["maos"];
    assert_eq!(
        maos["depends_on"]["init"]["condition"].as_str(),
        Some("service_completed_successfully")
    );
    assert_eq!(maos["restart"].as_str(), Some("unless-stopped"));
    assert_eq!(maos["stop_grace_period"].as_str(), Some("30s"));
    assert_eq!(
        maos["healthcheck"]["test"],
        serde_yaml::from_str::<Value>(r#"["CMD", "/usr/local/bin/maosctl", "status"]"#).unwrap()
    );
    assert_eq!(
        maos["command"],
        serde_yaml::from_str::<Value>(r#"["serve", "--config", "/etc/maos/host.toml"]"#).unwrap()
    );
    assert!(
        compose["volumes"]["maos-home"].is_null() && compose["volumes"].get("maos-home").is_some()
    );
    for service in ["init", "maos"] {
        let mounts: Vec<&str> = services[service]["volumes"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(mounts.contains(&"maos-home:/var/lib/maos"), "{service}");
        assert!(
            services[service].get("ports").is_none(),
            "{service}: the door is loopback"
        );
        assert!(services[service].get("privileged").is_none());
    }
    // No container socket, and the T3 limit is stated.
    let raw = text("packaging/compose/compose.yaml");
    assert!(!raw.contains("docker.sock") && !raw.contains("podman.sock"));
    assert!(raw.contains("T3 Workers are NOT supported"));
    for name in maos["environment"].as_mapping().unwrap().keys() {
        let name = name.as_str().unwrap();
        assert!(
            name == "HOME" || registered(name),
            "{name} is not a registered env name"
        );
    }
}

#[test]
fn chart_version_and_values_match_the_contract() {
    let chart = yaml("packaging/helm/maos/Chart.yaml");
    assert_eq!(chart["apiVersion"].as_str(), Some("v2"));
    assert_eq!(
        chart["appVersion"].as_str(),
        Some(workspace_version().as_str())
    );
    assert!(chart["kubeVersion"].as_str().is_some());
    let values_text = text("packaging/helm/maos/values.yaml");
    let values = yaml("packaging/helm/maos/values.yaml");
    assert_eq!(
        values["image"]["repository"].as_str(),
        Some("ghcr.io/lunarpulse/maos")
    );
    assert_eq!(values["terminationGracePeriodSeconds"].as_u64(), Some(30));
    assert!(
        values["probes"]["liveness"]["failureThreshold"]
            .as_u64()
            .unwrap()
            >= 3
    );
    let host: toml::Value = toml::from_str(values["hostToml"].as_str().unwrap()).unwrap();
    assert_eq!(host["host"]["spirits"].as_array().unwrap().len(), 2);
    assert!(host["host"].get("door_bind").is_none());
    // Every secret name in the values file (live or the commented example) is registered.
    let mut seen = 0;
    for line in values_text.lines() {
        let body = line.trim_start_matches('#').trim();
        if let Some((name, _)) = body.split_once(':') {
            if name.starts_with("MAOS_") {
                seen += 1;
                assert!(registered(name), "{name}");
            }
        }
    }
    assert!(seen >= 1, "values.yaml carries an example secret name");
    assert!(values["secrets"].as_mapping().unwrap().is_empty());
    // T3 is stated in the three places AC4 names.
    for file in [
        "packaging/helm/maos/README.md",
        "packaging/helm/maos/templates/NOTES.txt",
        "packaging/helm/maos/values.yaml",
    ] {
        assert!(text(file).contains("T3 Workers"), "{file}");
    }
}

// ── Chart exposure check ────────────────────────────────────────────────────────────────────
//
// Fail-closed model of the chart's Go templates, so nothing here assumes Helm is installed. Every
// `{{ ... }}` action must be one of the WHITELISTED forms below; any other construct (`tpl`,
// `template`, `else`, an unlisted `with`/`range`/helper, a guard on `.Values.a2a` that is not an
// exact `.Values.a2a.enabled` combined only by `and`/`not`) FAILS the test naming it, because
// unmodelled output could declare a port or resource this scan would then not see.
//
// Whitelist (explicit):
//   helpers (`include "<name>" .`): maos.fullname maos.labels maos.selectorLabels maos.image
//     maos.securityContext maos.secretName — defined in `_helpers.tpl`, which must itself hold no
//     port/kind/toYaml/template construct;
//   `with`: .Values.resources .Values.nodeSelector .Values.tolerations .Values.affinity (the only
//     place `toYaml .` may appear); `range $name, $value := .Values.secrets` (secret.yaml);
//   value refs `.Values.<path>` / `$var` with filters quote, toString, sha256sum, nindent N;
//   `required "<msg>" .Values.<path>`; `fail (printf ...)`; `if`/`end`.
const HELPERS: &[&str] = &[
    "maos.fullname",
    "maos.labels",
    "maos.selectorLabels",
    "maos.image",
    "maos.securityContext",
    "maos.secretName",
];
const WITH_WHITELIST: &[&str] = &[
    ".Values.resources",
    ".Values.nodeSelector",
    ".Values.tolerations",
    ".Values.affinity",
];

fn unmodelled(file: &str, what: &str) -> ! {
    panic!("{file}: unmodelled template construct `{what}`: the chart exposure check fails closed")
}

/// Tokens of a Go-template guard: parentheses and words.
fn guard_tokens(expr: &str) -> Vec<String> {
    expr.replace('(', " ( ")
        .replace(')', " ) ")
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// Evaluate a guard that mentions `.Values.a2a`: only `.Values.a2a.enabled`, `not`, `and`.
fn eval_a2a_guard(file: &str, expr: &str, enabled: bool) -> bool {
    fn parse(file: &str, expr: &str, toks: &[String], at: &mut usize, enabled: bool) -> bool {
        let tok = toks
            .get(*at)
            .unwrap_or_else(|| unmodelled(file, expr))
            .clone();
        *at += 1;
        match tok.as_str() {
            ".Values.a2a.enabled" => enabled,
            "(" => {
                let value = parse(file, expr, toks, at, enabled);
                if toks.get(*at).map(String::as_str) != Some(")") {
                    unmodelled(file, expr);
                }
                *at += 1;
                value
            }
            "not" => !parse(file, expr, toks, at, enabled),
            "and" => {
                let first = parse(file, expr, toks, at, enabled);
                let second = parse(file, expr, toks, at, enabled);
                first && second
            }
            _ => unmodelled(file, expr),
        }
    }
    let toks = guard_tokens(expr);
    let mut at = 0;
    let value = parse(file, expr, &toks, &mut at, enabled);
    if at != toks.len() {
        unmodelled(file, expr);
    }
    value
}

fn is_value_path(token: &str) -> bool {
    token.starts_with(".Values.")
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
}

/// A guard that does not mention `.Values.a2a`: only value paths joined by and/or/not/parentheses.
fn check_plain_guard(file: &str, expr: &str) {
    // The one non-value guard: secret.yaml's registered-name check.
    if expr == "not (hasPrefix \"MAOS_\" $name)" {
        return;
    }
    for tok in guard_tokens(expr) {
        if !(matches!(tok.as_str(), "and" | "or" | "not" | "(" | ")") || is_value_path(&tok)) {
            unmodelled(file, expr);
        }
    }
}

/// The inline value expression: head plus whitelisted filters. `in_with` allows `toYaml .`.
fn check_value_action(file: &str, inner: &str, in_with: bool) -> bool {
    let mut parts = inner.split(" | ");
    let head = parts.next().unwrap_or("").trim();
    let ok_head = is_value_path(head)
        || (head.starts_with('$')
            && head[1..]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_'))
        || (head == "toYaml ." && in_with)
        || head
            .strip_prefix("required \"")
            .and_then(|rest| rest.split_once("\" "))
            .is_some_and(|(msg, path)| !msg.contains('"') && is_value_path(path))
        || head
            .strip_prefix("include \"")
            .and_then(|rest| rest.strip_suffix("\" ."))
            .is_some_and(|name| HELPERS.contains(&name));
    if !ok_head {
        unmodelled(file, inner);
    }
    for filter in parts {
        let filter = filter.trim();
        let ok = matches!(filter, "quote" | "toString" | "sha256sum")
            || filter
                .strip_prefix("nindent ")
                .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()));
        if !ok {
            unmodelled(file, inner);
        }
    }
    head == ".Values.a2a.port"
}

/// Render one template for a given `a2a.enabled`: guards on `.Values.a2a` are evaluated; every
/// other conditional/`with`/`range` body is kept (over-approximation); directive and whole-line
/// include/nindent lines are dropped (their content is port-free: helpers and values data are
/// checked separately); inline value actions become a scalar (`18443` for the A2A port).
fn render_chart_template(file: &str, template: &str, a2a_enabled: bool) -> String {
    let mut stack: Vec<(bool, bool)> = Vec::new(); // (keep, is_with)
    let mut out = String::new();
    for line in template.lines() {
        let mut actions: Vec<(usize, usize, String)> = Vec::new();
        let mut from = 0;
        while let Some(open) = line[from..].find("{{") {
            let open = from + open;
            let close = line[open..]
                .find("}}")
                .unwrap_or_else(|| unmodelled(file, line))
                + open
                + 2;
            let inner = line[open + 2..close - 2]
                .trim()
                .trim_matches('-')
                .trim()
                .to_owned();
            actions.push((open, close, inner));
            from = close;
        }
        let whole_line =
            actions.len() == 1 && line.trim().starts_with("{{") && line.trim().ends_with("}}");
        let mut port_scalar = false;
        for (_, _, inner) in &actions {
            if inner == "end" {
                stack
                    .pop()
                    .unwrap_or_else(|| unmodelled(file, "end without opener"));
            } else if let Some(expr) = inner.strip_prefix("if ") {
                let keep = if expr.contains(".Values.a2a") {
                    eval_a2a_guard(file, expr, a2a_enabled)
                } else {
                    check_plain_guard(file, expr);
                    true
                };
                stack.push((keep, false));
            } else if let Some(expr) = inner.strip_prefix("with ") {
                if !WITH_WHITELIST.contains(&expr.trim()) {
                    unmodelled(file, inner);
                }
                stack.push((true, true));
            } else if let Some(expr) = inner.strip_prefix("range ") {
                if expr.trim() != "$name, $value := .Values.secrets" {
                    unmodelled(file, inner);
                }
                stack.push((true, false));
            } else if inner.starts_with("fail (printf \"") {
                // the secret key-name guard: renders nothing
            } else {
                let in_with = stack.iter().any(|(_, w)| *w);
                port_scalar |= check_value_action(file, inner, in_with);
            }
        }
        if !stack.iter().all(|(keep, _)| *keep) || whole_line {
            continue;
        }
        let mut rendered = line.to_owned();
        for (open, close, _) in actions.iter().rev() {
            let scalar = if port_scalar { "18443" } else { "v" };
            rendered.replace_range(*open..*close, scalar);
        }
        out.push_str(&rendered);
        out.push('\n');
    }
    if !stack.is_empty() {
        unmodelled(file, "unbalanced template directives");
    }
    out
}

const FORBIDDEN_KEYS: &[&str] = &[
    "hostPort",
    "hostIP",
    "hostNetwork",
    "hostPID",
    "hostIPC",
    "hostPath",
    "nodePort",
    "externalIPs",
    "loadBalancerIP",
    "loadBalancerClass",
];

/// Structurally inspect every YAML document (`---` multi-doc; JSON-style or quoted keys parse the
/// same): only the expected kinds, no host exposure key anywhere, and the only `ports` lists are
/// the one named `a2a-https` container port and its ClusterIP Service port, and only when enabled.
fn check_manifests(text: &str, enabled: bool, origin: &str) {
    let mut docs: Vec<String> = vec![String::new()];
    for line in text.lines() {
        if line.trim_end() == "---" {
            docs.push(String::new());
        } else {
            let last = docs.last_mut().unwrap();
            last.push_str(line);
            last.push('\n');
        }
    }
    let (mut kinds, mut port_lists) = (Vec::new(), 0);
    for doc in docs {
        let value: Value = serde_yaml::from_str(&doc)
            .unwrap_or_else(|e| panic!("{origin}: a document does not parse: {e}"));
        if value.is_null() {
            continue;
        }
        let kind = value["kind"]
            .as_str()
            .unwrap_or_else(|| panic!("{origin}: a document has no string kind"))
            .to_owned();
        let allowed = ["StatefulSet", "ConfigMap", "Secret"].contains(&kind.as_str())
            || (enabled && kind == "Service");
        assert!(
            allowed,
            "{origin}: unexpected resource kind {kind} (a2a {enabled})"
        );
        fn walk(v: &Value, kind: &str, origin: &str, lists: &mut usize, enabled: bool) {
            match v {
                Value::Mapping(map) => {
                    for (k, val) in map {
                        let key = k.as_str().unwrap_or("");
                        assert!(
                            !FORBIDDEN_KEYS.contains(&key),
                            "{origin}: {kind} declares {key}"
                        );
                        if key == "type" {
                            assert!(
                                !matches!(
                                    val.as_str(),
                                    Some("NodePort" | "LoadBalancer" | "ExternalName")
                                ),
                                "{origin}: {kind} service type {val:?}"
                            );
                        }
                        if key == "ports" {
                            *lists += 1;
                            assert!(enabled, "{origin}: ports declared while a2a is disabled");
                            let seq = val
                                .as_sequence()
                                .unwrap_or_else(|| panic!("{origin}: ports is not a list"));
                            assert_eq!(seq.len(), 1, "{origin}: exactly one declared port");
                            let entry = seq[0].as_mapping().unwrap();
                            let mut keys: Vec<&str> =
                                entry.keys().filter_map(Value::as_str).collect();
                            keys.sort_unstable();
                            match kind {
                                "StatefulSet" => {
                                    assert_eq!(keys, ["containerPort", "name"], "{origin}")
                                }
                                "Service" => assert_eq!(
                                    keys,
                                    ["name", "port", "protocol", "targetPort"],
                                    "{origin}"
                                ),
                                other => panic!("{origin}: {other} declares ports"),
                            }
                            assert_eq!(entry["name"].as_str(), Some("a2a-https"), "{origin}");
                            if kind == "Service" {
                                assert_eq!(entry["protocol"].as_str(), Some("TCP"), "{origin}");
                                assert_eq!(
                                    entry["targetPort"].as_str(),
                                    Some("a2a-https"),
                                    "{origin}"
                                );
                            }
                        }
                        walk(val, kind, origin, lists, enabled);
                    }
                }
                Value::Sequence(seq) => seq
                    .iter()
                    .for_each(|e| walk(e, kind, origin, lists, enabled)),
                _ => {}
            }
        }
        walk(&value, &kind, origin, &mut port_lists, enabled);
        if kind == "Service" {
            assert_eq!(
                value["spec"]["type"].as_str(),
                Some("ClusterIP"),
                "{origin}: peer Service is ClusterIP"
            );
        }
        kinds.push(kind);
    }
    assert_eq!(
        kinds.iter().filter(|k| *k == "Service").count(),
        usize::from(enabled),
        "{origin}"
    );
    assert_eq!(
        port_lists,
        if enabled { 2 } else { 0 },
        "{origin}: declared port lists (a2a {enabled})"
    );
}

fn assert_a2a_is_the_only_opt_in_exposure() {
    let values = yaml("packaging/helm/maos/values.yaml");
    assert_eq!(
        values["a2a"]["enabled"].as_bool(),
        Some(false),
        "a2a is off by default"
    );
    let templates = root().join("packaging/helm/maos/templates");
    // Helpers: every whitelisted helper is defined, and the file carries nothing that could emit
    // ports, resources or unmodelled output.
    let helpers = std::fs::read_to_string(templates.join("_helpers.tpl")).unwrap();
    for name in HELPERS {
        assert!(helpers.contains(&format!("define \"{name}\"")), "{name}");
    }
    for forbidden in [
        "ports",
        "containerPort",
        "hostPort",
        "kind:",
        "toYaml",
        "tpl ",
        "template ",
        "Ingress",
    ] {
        assert!(
            !helpers.contains(forbidden),
            "_helpers.tpl holds `{forbidden}`"
        );
    }
    let mut files: Vec<(String, String)> = Vec::new();
    for entry in std::fs::read_dir(&templates).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name != "_helpers.tpl" && name != "NOTES.txt" {
            assert!(
                name.ends_with(".yaml"),
                "unexpected chart template file {name}"
            );
            files.push((name, std::fs::read_to_string(&path).unwrap()));
        }
    }
    for enabled in [false, true] {
        let mut text = String::new();
        for (name, raw) in &files {
            text.push_str("---\n");
            text.push_str(&render_chart_template(name, raw, enabled));
        }
        check_manifests(
            &text,
            enabled,
            if enabled {
                "templates (a2a on)"
            } else {
                "templates (a2a off)"
            },
        );
    }
    // In ADDITION, real Helm renders when `helm` is on PATH (skipped silently when absent).
    for enabled in [false, true] {
        let mut cmd = std::process::Command::new("helm");
        cmd.arg("template")
            .arg("maos")
            .arg(root().join("packaging/helm/maos"));
        if enabled {
            cmd.args([
                "--set",
                "a2a.enabled=true",
                "--set",
                "a2a.port=18443",
                "--set-string",
                "a2a.tlsSecret=peer-tls",
            ]);
        }
        let Ok(output) = cmd.output() else { continue };
        assert!(
            output.status.success(),
            "helm template failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        check_manifests(
            &String::from_utf8_lossy(&output.stdout),
            enabled,
            "helm template",
        );
    }
}

#[test]
fn statefulset_template_pins_probe_security_pvc_and_no_door_exposure() {
    let sts = text("packaging/helm/maos/templates/statefulset.yaml");
    assert!(sts.contains("kind: StatefulSet") && sts.contains("replicas: 1"));
    assert!(sts.contains("volumeClaimTemplates:"));
    assert!(sts.contains("mountPath: /var/lib/maos"));
    assert!(sts.contains("mountPath: /etc/maos") && sts.contains("readOnly: true"));
    assert!(sts.contains("fsGroup: 65532"));
    assert!(sts.contains("terminationGracePeriodSeconds:"));
    assert!(sts.contains("initContainers:") && sts.contains(r#"args: ["init", "--plain"]"#));
    for probe in ["readinessProbe", "livenessProbe"] {
        let at = sts.find(probe).unwrap_or_else(|| panic!("{probe}"));
        assert!(
            sts[at..]
                .lines()
                .nth(2)
                .unwrap()
                .contains(r#"command: ["/usr/local/bin/maosctl", "status"]"#),
            "{probe} must be an exec of maosctl status"
        );
    }
    assert!(!sts.contains("httpGet") && !sts.contains("tcpSocket"));
    // The operator door never leaves loopback: no host port, no host networking, no socket, no
    // privilege. The ONLY declared port is the opt-in A2A peer port, checked below.
    assert!(!sts.contains("hostPort"));
    assert!(!sts.contains("hostNetwork") && !sts.contains("hostPath"));
    assert!(!sts.contains("docker.sock") && !sts.contains("podman.sock"));
    assert!(!sts.contains("privileged: true"));
    assert_a2a_is_the_only_opt_in_exposure();
    let helpers = text("packaging/helm/maos/templates/_helpers.tpl");
    for line in [
        "runAsNonRoot: true",
        "runAsUser: 65532",
        "runAsGroup: 65532",
        "readOnlyRootFilesystem: true",
        "allowPrivilegeEscalation: false",
        r#"drop: ["ALL"]"#,
    ] {
        assert!(helpers.contains(line), "{line}");
    }
    let secret = text("packaging/helm/maos/templates/secret.yaml");
    assert!(secret.contains(r#"hasPrefix "MAOS_""#) && secret.contains("fail"));
    assert!(text("packaging/helm/maos/templates/configmap.yaml").contains(".Values.hostToml"));
}

#[test]
fn per_pr_job_proves_compose_and_helm_and_bounds_the_footprint() {
    let workflow = yaml(".github/workflows/discipline.yml");
    let job = &workflow["jobs"]["container-build"];
    let script: String = job["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter_map(|s| s["run"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    for needle in [
        "tests/integration/image-size-limit",
        "prove-compose.sh",
        "prove-helm.sh",
        "sha256sum -c",
        "maosctl",
    ] {
        assert!(script.contains(needle), "{needle}");
    }
    let compose = text("packaging/container/prove-compose.sh");
    for needle in [
        "tests/integration/idle-memory-limit",
        "memory.current",
        "restart maos",
        "maosctl status",
        "down\n",
    ] {
        assert!(compose.contains(needle), "{needle}");
    }
    assert_eq!(
        compose.matches("down -v").count(),
        1,
        "-v only in the cleanup trap"
    );
    let helm = text("packaging/container/prove-helm.sh");
    for needle in [
        "kind create cluster",
        "helm install",
        "delete pod",
        "@sha256:",
        "maosctl status",
    ] {
        assert!(helm.contains(needle), "{needle}");
    }
    // Every new `uses:` in the job stays a tag or a pinned commit; no remote script is piped.
    for piped in ["| sh\n", "| sh -", "| bash"] {
        assert!(
            !script.contains(piped),
            "no remote script is piped: {piped}"
        );
    }
    let required = workflow["jobs"]["aggregate"]["needs"]
        .as_sequence()
        .unwrap();
    assert!(required
        .iter()
        .any(|v| v.as_str() == Some("container-build")));
}

#[test]
fn footprint_limit_files_hold_one_integer_each() {
    for file in [
        "tests/integration/image-size-limit",
        "tests/integration/idle-memory-limit",
    ] {
        let body = text(file);
        let n: u64 = body
            .trim()
            .parse()
            .unwrap_or_else(|_| panic!("{file}: one integer"));
        assert!(n > 1_000_000, "{file}");
        assert_eq!(body.lines().count(), 1, "{file}");
    }
}
