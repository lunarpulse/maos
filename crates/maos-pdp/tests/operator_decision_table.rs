//! Story 43.12 (R13) — the operator-policy decision table.
//!
//! The Cedar version moves from 4.11.2 to 4.16.0 in this story. The runtime decisions of
//! `OperatorPolicy::evaluate` must not move with it. This test holds one corpus of
//! (policy, actor, action, resource) cases, runs each through the real evaluator, and compares
//! the result with the committed table `docs/testing/operator-policy-decision-table.tsv`.
//!
//! - Replay (the default): every row must decide as recorded. A row that differs is the block
//!   condition of the story: the move is not softened, the story stops.
//! - Record: with `MAOS_DECISION_TABLE_RECORD=<path>` the table is written to `<path>` instead
//!   of compared. It is recorded once, at 4.11.2, by `scripts/operator-decision-table.sh record`,
//!   which refuses to run at any other locked Cedar version.
//!
//! The corpus holds the cases of `operator_policy_24_1.rs`, the policy shapes of the
//! `operator_plane_24*` tests (one permit per action and actor, a per-kind `when` guard, the
//! permit-all fixture) and the request-shape edge cases (empty and non-lowercase resource kind,
//! missing attributes, evaluation errors, extension functions, templates, escapes).
//!
//! **Plant (one site):** change one verdict column in the committed table, for example the
//! first `permit` to `deny`. Red: `operator_decision_table` (the replay names the row), and
//! `a_changed_decision_is_reported_as_a_difference` proves the comparison itself.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::PathBuf;

use maos_domain::ports::{
    AuthenticatedPrincipal, BearerAdmission, CollectiveDecision, CollectiveSubject,
    OperatorPrincipal, PolicyDecisionError, PolicyDecisionPort, PolicyDecisionRequest,
    PolicyVerdict, TrustedRuleLoader, UtcNumericDate, VerifiedOperatorValidity,
};
use maos_pdp::{CedarPolicyAdapter, OperatorPolicy, OperatorPolicyQuery, OperatorVerdict};

const TABLE_PATH: &str = "docs/testing/operator-policy-decision-table.tsv";
const BASELINE_VERSION: &str = "4.11.2";
const RECORD_ENV: &str = "MAOS_DECISION_TABLE_RECORD";

/// Every operator action key with the canonical `(resource kind, resource id)` of its target, as
/// `OperatorAction::parts` and `OperatorTarget::{kind, id}` in `maos-control` produce them.
const ACTIONS: [(&str, &str, &str); 33] = [
    ("spirit.start", "spirit", "hello-spirit"),
    ("spirit.pause", "spirit", "hello-spirit"),
    ("spirit.resume", "spirit", "hello-spirit"),
    ("spirit.unload", "spirit", "hello-spirit"),
    ("spirit.quarantine_release", "spirit", "hello-spirit"),
    ("spirit.posture", "spirit", "hello-spirit"),
    ("spirit.upgrade", "spirit", "hello-spirit"),
    ("spirit.upgrade_plan", "spirit", "hello-spirit"),
    ("spirit.hot_swap_precheck", "spirit", "hello-spirit"),
    ("spirit.uninstall", "spirit", "hello-spirit"),
    ("spirit.load", "manifest", "spirit.toml"),
    ("halt.resolve", "halt", "(hello-spirit,h1)"),
    ("orchestrator.enqueue", "spirit", "hello-spirit"),
    ("orchestrator.recall", "spirit", "hello-spirit"),
    ("butler.option_pick", "spirit", "hello-spirit"),
    ("task.ask", "spirit", "hello-spirit"),
    ("token.revoke", "token", "t1"),
    ("revocations.import", "host", "revocations"),
    ("memory.forget", "memory", "m1"),
    ("legal_hold.release", "legal_hold", "lh1"),
    ("collective.erase", "collective", "(t1,p1,ns1,k1)"),
    ("audit.rotate", "host", "audit"),
    ("skill.approve", "skill", "entry-a"),
    ("skill.reject", "skill", "entry-a"),
    ("governance_schema.admit", "host", "governance_schema"),
    ("repin.approve", "peer", "peer-a"),
    ("repin.reject", "peer", "peer-a"),
    ("a2a.send", "peer", "peer-a"),
    ("collective.digest_read", "peer", "peer-a"),
    ("approval.approve", "approval", "ap-1"),
    ("approval.deny", "approval", "ap-1"),
    ("budget.raise", "budget", "hello-spirit"),
    ("budget.override", "budget", "hello-spirit"),
];

#[derive(Clone)]
enum Actor {
    Human {
        issuer: &'static str,
        subject: String,
        attrs: Vec<(&'static str, &'static str)>,
    },
    Bearer,
    Rule(&'static str),
}

impl Actor {
    fn human(issuer: &'static str, subject: &str, attrs: &[(&'static str, &'static str)]) -> Self {
        Self::Human {
            issuer,
            subject: subject.to_owned(),
            attrs: attrs.to_vec(),
        }
    }

    fn alice() -> Self {
        Self::human("https://idp.example", "alice", &[])
    }

    fn principal(&self) -> OperatorPrincipal {
        match self {
            Self::Human {
                issuer,
                subject,
                attrs,
            } => {
                let validity = VerifiedOperatorValidity::from_verified_claims(
                    issuer,
                    "maos-door",
                    subject,
                    None,
                    None,
                    UtcNumericDate::from_secs(4_000_000_000).expect("date in range"),
                )
                .expect("validity");
                let verified = AuthenticatedPrincipal {
                    subject: subject.clone(),
                    issuer: (*issuer).to_owned(),
                    audience: "maos-door".to_owned(),
                    attributes: attrs
                        .iter()
                        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                        .collect::<HashMap<_, _>>(),
                    validity: Some(validity),
                };
                // The test allowlist admits `group` only, as `operator_policy_24_1.rs` does.
                OperatorPrincipal::human_sso(&verified, &["group"]).expect("human principal")
            }
            Self::Bearer => {
                OperatorPrincipal::single_bearer(BearerAdmission::after_constant_time_match())
            }
            Self::Rule(rule) => OperatorPrincipal::policy_rule(
                TrustedRuleLoader::installed()
                    .admit_rule(rule)
                    .expect("rule id"),
            ),
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Human {
                issuer,
                subject,
                attrs,
            } => {
                let attrs: Vec<String> = attrs.iter().map(|(k, v)| format!("{k}={v}")).collect();
                format!("human|{issuer}|{subject}|{}", attrs.join(","))
            }
            Self::Bearer => "bearer".to_owned(),
            Self::Rule(rule) => format!("rule|{rule}"),
        }
    }
}

struct Query {
    actor: Actor,
    action: String,
    kind: String,
    id: String,
}

fn q(actor: &Actor, action: &str, kind: &str, id: &str) -> Query {
    Query {
        actor: actor.clone(),
        action: action.to_owned(),
        kind: kind.to_owned(),
        id: id.to_owned(),
    }
}

struct Group {
    label: &'static str,
    /// `None`: no policy is loaded at all.
    policy: Option<String>,
    queries: Vec<Query>,
}

fn actors() -> Vec<Actor> {
    vec![
        Actor::alice(),
        Actor::human("https://idp.example", "bob", &[]),
        Actor::human("https://other.example", "alice", &[]),
        Actor::Bearer,
        Actor::Rule("nightly"),
    ]
}

fn alice_key() -> String {
    Actor::alice().principal().key()
}

/// Cases from `operator_policy_24_1.rs`, one group per test policy.
fn cases_24_1() -> Vec<Group> {
    let alice = Actor::alice();
    let spirit_a = |actor: &Actor, action: &str| q(actor, action, "spirit", "spirit-a");
    let permit_alice_pause_a = format!(
        "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"spirit.pause\", \
         resource == Operator::Resource::\"spirit:spirit-a\");",
        alice_key()
    );

    let mut triple: Vec<Query> = Vec::new();
    for actor in actors() {
        triple.push(spirit_a(&actor, "spirit.pause"));
    }
    for action in [
        "spirit.resume",
        "spirit.unload",
        "spirit.start",
        "spirit.pause ",
    ] {
        triple.push(spirit_a(&alice, action));
    }
    for (kind, id) in [
        ("spirit", "spirit-b"),
        ("spirit", "spirit-a2"),
        ("spirit", "spirit"),
        ("token", "spirit-a"),
        ("host", "spirit-a"),
        ("halt", "(spirit-a,h1)"),
    ] {
        triple.push(q(&alice, "spirit.pause", kind, id));
    }

    let ops = Actor::human("https://idp.example", "carol", &[("group", "ops")]);
    let dev = Actor::human("https://idp.example", "dan", &[("group", "dev")]);
    let hidden = Actor::human("https://idp.example", "erin", &[("team", "ops")]);
    let nasty = Actor::human("https://idp.example", "a\"b\\c) || true //", &[]);

    vec![
        Group {
            label: "no-policy",
            policy: None,
            queries: vec![spirit_a(&alice, "spirit.pause")],
        },
        Group {
            label: "malformed-policy-unfinished",
            policy: Some("permit(principal".to_owned()),
            queries: vec![spirit_a(&alice, "spirit.pause")],
        },
        Group {
            label: "malformed-policy-not-cedar",
            policy: Some("not cedar".to_owned()),
            queries: vec![spirit_a(&alice, "spirit.pause")],
        },
        Group {
            label: "empty-policy-set",
            policy: Some(String::new()),
            queries: vec![spirit_a(&alice, "spirit.pause")],
        },
        Group {
            label: "provisioned-triple",
            policy: Some(permit_alice_pause_a.clone()),
            queries: triple,
        },
        Group {
            label: "kind-id-boundary",
            policy: Some(
                "permit(principal, action, resource == Operator::Resource::\"spirit:x\");"
                    .to_owned(),
            ),
            queries: vec![
                q(&alice, "spirit.pause", "spirit", "x"),
                q(&alice, "spirit.pause", "spirit:x", ""),
                q(&alice, "spirit.pause", "", "spirit:x"),
            ],
        },
        Group {
            label: "spirit-namespace-policy",
            policy: Some(
                "permit(principal, action == Action::\"spirit.pause\", resource == Resource::\"spirit\");"
                    .to_owned(),
            ),
            queries: vec![spirit_a(&alice, "spirit.pause")],
        },
        Group {
            label: "forbid-overrides-permit",
            policy: Some(format!(
                "permit(principal, action, resource);\n\
                 forbid(principal == Operator::Actor::\"{}\", action, resource == Operator::Resource::\"host:audit\");",
                alice_key()
            )),
            queries: vec![
                q(&alice, "audit.rotate", "host", "audit"),
                q(&alice, "audit.rotate", "host", "revocations"),
            ],
        },
        Group {
            label: "actor-kind-and-attributes",
            policy: Some(
                "permit(principal, action == Operator::Action::\"spirit.pause\", resource) \
                 when { context.actor_kind == \"human_sso\" && context.attributes.group == \"ops\" };"
                    .to_owned(),
            ),
            queries: vec![
                spirit_a(&ops, "spirit.pause"),
                spirit_a(&dev, "spirit.pause"),
                spirit_a(&hidden, "spirit.pause"),
                spirit_a(&Actor::Bearer, "spirit.pause"),
            ],
        },
        Group {
            label: "principal-key-metacharacters",
            policy: Some(format!(
                "permit(principal == Operator::Actor::\"{}\", action, resource);",
                alice_key()
            )),
            queries: vec![spirit_a(&nasty, "spirit.pause"), spirit_a(&alice, "spirit.pause")],
        },
        Group {
            label: "erroring-forbid-beside-permit",
            policy: Some(
                "permit(principal, action, resource);\n\
                 forbid(principal, action, resource) when { context.attributes.group == \"ops\" };"
                    .to_owned(),
            ),
            queries: vec![
                spirit_a(&alice, "spirit.pause"),
                spirit_a(&Actor::Bearer, "spirit.pause"),
                spirit_a(&ops, "spirit.pause"),
                spirit_a(&dev, "spirit.pause"),
            ],
        },
        Group {
            label: "erroring-permit-missing-attribute",
            policy: Some(
                "permit(principal, action, resource) when { context.attributes.group == \"ops\" };"
                    .to_owned(),
            ),
            queries: vec![spirit_a(&alice, "spirit.pause"), spirit_a(&ops, "spirit.pause")],
        },
    ]
}

/// The policy shapes of `operator_plane_24*`: one permit per (actor, action, resource) triple,
/// a per-kind `when` guard (`needs_you_24_2.rs`), and the permit-all fixture.
fn cases_plane_24() -> Vec<Group> {
    let alice = Actor::alice();
    let who = [
        alice.clone(),
        Actor::Bearer,
        Actor::Rule("nightly"),
        Actor::human("https://idp.example", "mallory", &[]),
    ];
    let keys: Vec<String> = who.iter().map(|actor| actor.principal().key()).collect();

    // `operator_plane_24.rs`: a permit for alice, the bearer and the rule on every action's own
    // target; mallory has none.
    let mut triples = String::new();
    for (action, kind, id) in ACTIONS {
        for key in &keys[..3] {
            let _ = writeln!(
                triples,
                "permit(principal == Operator::Actor::\"{key}\", action == Operator::Action::\"{action}\", \
                 resource == Operator::Resource::\"{kind}:{id}\");"
            );
        }
    }
    let mut triple_queries = Vec::new();
    for (action, kind, id) in ACTIONS {
        for actor in &who {
            triple_queries.push(q(actor, action, kind, id));
        }
        // The same actor on another target of the same kind, and on the wrong kind.
        triple_queries.push(q(&alice, action, kind, "other-target"));
        triple_queries.push(q(&alice, action, "unrelated", id));
    }

    // `needs_you_24_2.rs`: the permit is scoped by the kind the action governs.
    let mut guarded = String::new();
    for (action, kind, _) in ACTIONS {
        let _ = writeln!(
            guarded,
            "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"{action}\", \
             resource) when {{ context.resource_kind == \"{kind}\" }};",
            keys[0]
        );
    }
    let mut guarded_queries = Vec::new();
    for (action, kind, id) in ACTIONS {
        guarded_queries.push(q(&alice, action, kind, id));
        guarded_queries.push(q(&alice, action, "unrelated", id));
        guarded_queries.push(q(&Actor::Bearer, action, kind, id));
    }

    // `budgets_24_6.rs` and `approval_hold_24_3.rs`: one action on one target.
    let override_permit = format!(
        "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"budget.override\", \
         resource == Operator::Resource::\"budget:hello-spirit\");",
        keys[0]
    );
    let override_queries = vec![
        q(&alice, "budget.override", "budget", "hello-spirit"),
        q(&alice, "budget.override", "budget", "other"),
        q(&alice, "budget.raise", "budget", "hello-spirit"),
        q(&Actor::Bearer, "budget.override", "budget", "hello-spirit"),
    ];

    // `crates/maos-bin/tests/fixtures/operator-permit-all.cedar`, bound to the committed file.
    let permit_all = include_str!("../../maos-bin/tests/fixtures/operator-permit-all.cedar");
    let mut permit_all_queries = Vec::new();
    for (action, kind, id) in ACTIONS {
        for actor in actors() {
            permit_all_queries.push(q(&actor, action, kind, id));
        }
    }

    vec![
        Group {
            label: "plane-triples",
            policy: Some(triples),
            queries: triple_queries,
        },
        Group {
            label: "plane-kind-guarded",
            policy: Some(guarded),
            queries: guarded_queries,
        },
        Group {
            label: "plane-override-permit",
            policy: Some(override_permit),
            queries: override_queries,
        },
        Group {
            label: "plane-permit-all-fixture",
            policy: Some(permit_all.to_owned()),
            queries: permit_all_queries,
        },
    ]
}

/// Request-shape edge cases: resource kinds the evaluator refuses, attributes the runtime
/// cannot supply, evaluation errors, and language features the policies may use.
fn cases_edges() -> Vec<Group> {
    let alice = Actor::alice();
    let bearer = Actor::Bearer;
    let open = "permit(principal, action, resource);";
    let kinds = [
        "", "Spirit", "SPIRIT", "spirit1", "spirit-x", "spirit x", "spirit:x", ":", "_", "__", "a",
        "spirit_", "é", "spirit\n", "spirit\0",
    ];
    let kind_queries: Vec<Query> = kinds
        .iter()
        .map(|kind| q(&alice, "spirit.pause", kind, "x"))
        .collect();
    let ids = [
        "",
        "x",
        "a\"b",
        "a\\b",
        "a\nb",
        "a*b",
        "(a,b)",
        "spirit:x",
        "é",
        "日本語",
        "\u{1F680}",
    ];
    let id_queries: Vec<Query> = ids
        .iter()
        .map(|id| q(&alice, "spirit.pause", "spirit", id))
        .collect();
    let one = |actor: &Actor| vec![q(actor, "spirit.pause", "spirit", "spirit-a")];
    let two = || {
        vec![
            q(&alice, "spirit.pause", "spirit", "spirit-a"),
            q(&bearer, "audit.rotate", "host", "audit"),
            q(&Actor::Rule("nightly"), "spirit.pause", "halt", "x"),
        ]
    };
    let nested = format!("{}true{}", "(".repeat(30), ")".repeat(30));

    let policy_group = |label: &'static str, text: String, queries: Vec<Query>| Group {
        label,
        policy: Some(text),
        queries,
    };

    vec![
        policy_group("edge-open-permit-kinds", open.to_owned(), kind_queries),
        policy_group("edge-open-permit-ids", open.to_owned(), id_queries),
        policy_group(
            "edge-escaped-resource-id",
            "permit(principal, action, resource == Operator::Resource::\"spirit:a\\\"b\");"
                .to_owned(),
            vec![
                q(&alice, "spirit.pause", "spirit", "a\"b"),
                q(&alice, "spirit.pause", "spirit", "a*b"),
            ],
        ),
        policy_group(
            "edge-forbid-only",
            "forbid(principal, action, resource);".to_owned(),
            one(&alice),
        ),
        policy_group(
            "edge-unless",
            "permit(principal, action, resource) unless { context.actor_kind == \"single_bearer\" };"
                .to_owned(),
            two(),
        ),
        policy_group(
            "edge-has-guard-missing-attribute",
            "permit(principal, action, resource) when \
             { context.attributes has group && context.attributes.group == \"ops\" };"
                .to_owned(),
            two(),
        ),
        policy_group(
            "edge-attribute-read-without-guard",
            "permit(principal, action, resource) when { context.attributes.group == \"ops\" };\n\
             permit(principal, action, resource);"
                .to_owned(),
            two(),
        ),
        policy_group(
            "edge-error-only-when-scope-matches",
            "permit(principal, action, resource);\n\
             forbid(principal, action == Operator::Action::\"audit.rotate\", resource) \
             when { context.attributes.group == \"x\" };"
                .to_owned(),
            two(),
        ),
        policy_group(
            "edge-integer-overflow-error",
            "permit(principal, action, resource) when { 9223372036854775807 + 1 == 0 };"
                .to_owned(),
            one(&alice),
        ),
        policy_group(
            "edge-type-error-at-runtime",
            "permit(principal, action, resource) when { context.actor_kind + 1 == 2 };".to_owned(),
            one(&alice),
        ),
        policy_group(
            "edge-like-pattern",
            "permit(principal, action, resource) when { context.resource_kind like \"sp*\" };"
                .to_owned(),
            two(),
        ),
        policy_group(
            "edge-set-contains",
            "permit(principal, action, resource) when \
             { [\"spirit\", \"halt\"].contains(context.resource_kind) };"
                .to_owned(),
            two(),
        ),
        policy_group(
            "edge-principal-in-self",
            "permit(principal in Operator::Actor::\"operator:single-bearer\", action, resource);"
                .to_owned(),
            vec![
                q(&bearer, "spirit.pause", "spirit", "x"),
                q(&alice, "spirit.pause", "spirit", "x"),
            ],
        ),
        policy_group(
            "edge-action-in-list",
            "permit(principal, action in [Operator::Action::\"spirit.pause\"], resource);"
                .to_owned(),
            vec![
                q(&alice, "spirit.pause", "spirit", "x"),
                q(&alice, "spirit.resume", "spirit", "x"),
            ],
        ),
        policy_group(
            "edge-is-type-scope",
            "permit(principal is Operator::Actor, action, resource is Operator::Resource);"
                .to_owned(),
            one(&alice),
        ),
        policy_group(
            "edge-is-wrong-type-scope",
            "permit(principal is Spirit, action, resource);".to_owned(),
            one(&alice),
        ),
        policy_group(
            "edge-unlinked-template",
            "permit(principal == ?principal, action, resource);".to_owned(),
            one(&alice),
        ),
        policy_group(
            "edge-annotations",
            "@id(\"first\") @advice(\"why\") permit(principal, action, resource);".to_owned(),
            one(&alice),
        ),
        policy_group(
            "edge-extension-ip",
            "permit(principal, action, resource) when \
             { ip(\"10.1.2.3\").isInRange(ip(\"10.0.0.0/8\")) };"
                .to_owned(),
            one(&alice),
        ),
        // Cedar 4.15.0 stabilised RFC 99 (variadic `isInRange`); both loaders refuse the call at load
        // (`policy_guard`), so this row is `invalid_policy` then `unavailable` at every version.
        policy_group(
            "edge-variadic-is-in-range",
            "permit(principal, action, resource) when \
             { ip(\"10.1.2.3\").isInRange(ip(\"192.168.0.0/16\"), ip(\"10.0.0.0/8\")) };"
                .to_owned(),
            one(&alice),
        ),
        policy_group(
            "edge-extension-decimal",
            "permit(principal, action, resource) when \
             { decimal(\"1.5\").lessThan(decimal(\"2.0\")) };"
                .to_owned(),
            one(&alice),
        ),
        policy_group(
            "edge-extension-datetime",
            "permit(principal, action, resource) when \
             { datetime(\"2024-01-01T00:00:00Z\") < datetime(\"2025-01-01T00:00:00Z\") };"
                .to_owned(),
            one(&alice),
        ),
        policy_group(
            "edge-extension-duration",
            "permit(principal, action, resource) when { duration(\"1h\") < duration(\"2h\") };"
                .to_owned(),
            one(&alice),
        ),
        policy_group(
            "edge-extension-invalid-literal",
            "permit(principal, action, resource) when { ip(\"not an address\").isIpv4() };"
                .to_owned(),
            one(&alice),
        ),
        policy_group(
            "edge-trailing-comma-in-policy-list",
            "permit(principal, action in [Operator::Action::\"spirit.pause\",], resource);"
                .to_owned(),
            one(&alice),
        ),
        policy_group(
            "edge-deep-parentheses",
            format!("permit(principal, action, resource) when {{ {nested} }};"),
            one(&alice),
        ),
        policy_group(
            "edge-unknown-extension-function",
            "permit(principal, action, resource) when { frobnicate(\"x\") };".to_owned(),
            one(&alice),
        ),
        policy_group(
            "edge-two-permits-one-erroring",
            "permit(principal, action, resource) when { context.attributes.group == \"ops\" };\n\
             permit(principal, action == Operator::Action::\"spirit.pause\", resource);"
                .to_owned(),
            two(),
        ),
    ]
}

fn corpus() -> Vec<Group> {
    let mut groups = cases_24_1();
    groups.extend(cases_plane_24());
    groups.extend(cases_edges());
    groups
}

/// One enterprise-adapter request: a local one (the kernel PID is the subject, the context is
/// empty) or a governed collective one (origin and verified operator in the context).
struct AdapterQuery {
    pid: u32,
    key: &'static str,
    /// `(spirit, operator subject, attributes)`; the Host, boot and issuer are fixed.
    collective: Option<(
        &'static str,
        &'static str,
        Vec<(&'static str, &'static str)>,
    )>,
}

impl AdapterQuery {
    fn local(pid: u32, key: &'static str) -> Self {
        Self {
            pid,
            key,
            collective: None,
        }
    }

    fn collective(
        key: &'static str,
        spirit: &'static str,
        subject: &'static str,
        attrs: &[(&'static str, &'static str)],
    ) -> Self {
        Self {
            pid: 1000,
            key,
            collective: Some((spirit, subject, attrs.to_vec())),
        }
    }

    fn request(&self) -> PolicyDecisionRequest {
        let collective = self.collective.as_ref().map(|(spirit, subject, attrs)| {
            let attributes: BTreeMap<String, String> = attrs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect();
            CollectiveDecision::new(
                CollectiveSubject::new("host-b.example", "0000000000000001:1000", spirit)
                    .expect("subject"),
                "https://idp.example",
                subject,
                &attributes,
            )
            .expect("collective decision")
        });
        PolicyDecisionRequest {
            spirit_pid: self.pid,
            capability_key: self.key.to_owned(),
            principal_attributes: None,
            collective,
        }
    }

    fn label(&self) -> String {
        match &self.collective {
            None => "local".to_owned(),
            Some((spirit, subject, attrs)) => {
                let attrs: Vec<String> = attrs.iter().map(|(k, v)| format!("{k}={v}")).collect();
                format!("collective|{spirit}|{subject}|{}", attrs.join(","))
            }
        }
    }
}

struct AdapterGroup {
    label: &'static str,
    policy: String,
    queries: Vec<AdapterQuery>,
}

/// The enterprise adapter's decisions (`adapter.rs`): permit and forbid forms, local and collective
/// requests, and the evaluation errors Cedar skips for a local request and the adapter refuses for
/// a collective one.
fn adapter_corpus() -> Vec<AdapterGroup> {
    let local = |keys: &[&'static str]| -> Vec<AdapterQuery> {
        keys.iter()
            .map(|key| AdapterQuery::local(1000, key))
            .collect()
    };
    let mixed = || {
        vec![
            AdapterQuery::local(1000, "fs.read"),
            AdapterQuery::local(1000, "net.connect"),
            AdapterQuery::collective("fs.read", "s1", "alice", &[("dept", "finance")]),
            AdapterQuery::collective("fs.read", "s2", "bob", &[("dept", "ops")]),
            AdapterQuery::collective("net.connect", "s1", "alice", &[]),
        ]
    };
    let group = |label, policy: &str, queries| AdapterGroup {
        label,
        policy: policy.to_owned(),
        queries,
    };
    let variadic = r#"ip("10.1.2.3").isInRange(ip("192.168.0.0/16"), ip("10.0.0.0/8"))"#;
    let single = r#"ip("10.1.2.3").isInRange(ip("10.0.0.0/8"))"#;
    vec![
        group("adapter-empty", "", mixed()),
        group("adapter-permit-all", "permit(principal, action, resource);", mixed()),
        group(
            "adapter-forbid-one-key",
            "permit(principal, action, resource);\n\
             forbid(principal, action == Action::\"net.connect\", resource);",
            mixed(),
        ),
        group(
            "adapter-principal-pid",
            "permit(principal == Spirit::\"1000\", action, resource);",
            mixed(),
        ),
        group(
            "adapter-collective-operator-attribute",
            "permit(principal, action, resource) when { context.operator.dept == \"finance\" };",
            mixed(),
        ),
        group(
            "adapter-erroring-forbid-beside-permit",
            "permit(principal, action, resource);\n\
             forbid(principal, action, resource) when { context.origin.spirit == \"s2\" };",
            mixed(),
        ),
        group(
            "adapter-erroring-permit-beside-permit",
            "permit(principal, action == Action::\"fs.read\", resource) when { context.operator.dept == \"ops\" };\n\
             permit(principal, action == Action::\"net.connect\", resource);",
            mixed(),
        ),
        group(
            "adapter-extension-single-range-permit",
            &format!("permit(principal, action, resource) when {{ {single} }};"),
            mixed(),
        ),
        group(
            "adapter-extension-single-range-forbid",
            &format!(
                "permit(principal, action, resource);\nforbid(principal, action, resource) when {{ {single} }};"
            ),
            mixed(),
        ),
        group(
            "adapter-variadic-range-permit",
            &format!("permit(principal, action, resource) when {{ {variadic} }};"),
            mixed(),
        ),
        group(
            "adapter-variadic-range-forbid",
            &format!(
                "permit(principal, action, resource);\nforbid(principal, action, resource) when {{ {variadic} }};"
            ),
            mixed(),
        ),
        group(
            "adapter-decimal-and-like",
            "permit(principal, action, resource) when { decimal(\"1.5\").lessThan(decimal(\"2.0\")) && \"fs.read\" like \"fs.*\" };",
            local(&["fs.read", "net.connect"]),
        ),
        group(
            "adapter-malformed",
            "permit(principal, action in [Action::\"fs.read\",], resource);",
            local(&["fs.read"]),
        ),
    ]
}

fn adapter_word(result: Result<Vec<PolicyVerdict>, PolicyDecisionError>) -> String {
    match result {
        Ok(verdicts) if verdicts == [PolicyVerdict::Allow] => "allow".to_owned(),
        Ok(verdicts) if verdicts == [PolicyVerdict::Deny] => "deny".to_owned(),
        Ok(other) => format!("ok:{}", other.len()),
        Err(PolicyDecisionError::Transport(_)) => "err:transport".to_owned(),
        Err(PolicyDecisionError::Unreachable { .. }) => "err:unreachable".to_owned(),
        Err(PolicyDecisionError::Timeout { .. }) => "err:timeout".to_owned(),
        Err(PolicyDecisionError::InvalidPolicy(_)) => "err:invalid_policy".to_owned(),
    }
}

fn render_adapter(out: &mut String) {
    for group in adapter_corpus() {
        let adapter = CedarPolicyAdapter::new();
        let load = match adapter.load_policy(&group.policy) {
            Ok(()) => "ok",
            Err(_) => "invalid_policy",
        };
        let _ = writeln!(out, "PA\t{}\t{load}\t{}", group.label, esc(&group.policy));
        for (index, query) in group.queries.iter().enumerate() {
            let result = adapter_word(adapter.evaluate(&[query.request()]));
            let _ = writeln!(
                out,
                "DA\t{}#{index}\t{}\t{}\t{}\t{result}",
                group.label,
                query.pid,
                query.key,
                esc(&query.label())
            );
        }
    }
}

fn verdict_word(verdict: OperatorVerdict) -> &'static str {
    match verdict {
        OperatorVerdict::Permit => "permit",
        OperatorVerdict::Deny => "deny",
        OperatorVerdict::Unavailable => "unavailable",
    }
}

/// Table fields are tab separated; these four characters would break a row.
fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            other => out.push(other),
        }
    }
    out
}

fn workspace_file(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

/// The version of the one locked `cedar-policy` package.
fn locked_cedar_version() -> String {
    let lock = std::fs::read_to_string(workspace_file("Cargo.lock")).expect("read Cargo.lock");
    let mut lines = lock.lines();
    while let Some(line) = lines.next() {
        if line == "name = \"cedar-policy\"" {
            let version = lines.next().expect("version line after the name");
            return version
                .strip_prefix("version = \"")
                .and_then(|rest| rest.strip_suffix('"'))
                .expect("quoted version")
                .to_owned();
        }
    }
    panic!("Cargo.lock holds no cedar-policy package");
}

fn render(cedar_version: &str) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# operator-policy decision table v1");
    let _ = writeln!(out, "# recorded-with: cedar-policy {cedar_version}");
    let _ = writeln!(
        out,
        "# P <label> <load: none|ok|invalid_policy> <policy text>"
    );
    let _ = writeln!(
        out,
        "# D <case> <actor> <action> <resource kind> <resource id> <verdict>"
    );
    let _ = writeln!(
        out,
        "# PA <label> <load: ok|invalid_policy> <policy text>   (enterprise adapter, `CedarPolicyAdapter`)"
    );
    let _ = writeln!(
        out,
        "# DA <case> <pid> <capability key> <request: local|collective> <result: allow|deny|err:<kind>>"
    );
    let _ = writeln!(
        out,
        "# No difference is allowed at replay. One input class changed treatment before the table was"
    );
    let _ = writeln!(
        out,
        "# recorded: `isInRange` called with two or more ranges (RFC 99, stable from Cedar 4.15.0). At"
    );
    let _ = writeln!(
        out,
        "# 4.11.2 without the refusal it loaded and errored at every evaluation: the operator plane"
    );
    let _ = writeln!(
        out,
        "# answered `unavailable`, and the adapter skipped the policy (a local request was decided by the"
    );
    let _ = writeln!(
        out,
        "# rest, so a permit that errored denied and a forbid that errored allowed). Both loaders now"
    );
    let _ = writeln!(
        out,
        "# refuse it at load, so the table records it refused at load at every version. Every other row"
    );
    let _ = writeln!(
        out,
        "# is recorded at 4.11.2 as the code stood, and replays identically."
    );
    for group in corpus() {
        let policy = OperatorPolicy::new();
        let load = match &group.policy {
            None => "none",
            Some(text) => match policy.load_policy(text) {
                Ok(()) => "ok",
                Err(_) => "invalid_policy",
            },
        };
        let _ = writeln!(
            out,
            "P\t{}\t{load}\t{}",
            group.label,
            esc(group.policy.as_deref().unwrap_or(""))
        );
        for (index, query) in group.queries.iter().enumerate() {
            let verdict = policy.evaluate(
                &query.actor.principal(),
                &OperatorPolicyQuery {
                    action: &query.action,
                    resource_kind: &query.kind,
                    resource_id: &query.id,
                },
            );
            let _ = writeln!(
                out,
                "D\t{}#{index}\t{}\t{}\t{}\t{}\t{}",
                group.label,
                esc(&query.actor.label()),
                esc(&query.action),
                esc(&query.kind),
                esc(&query.id),
                verdict_word(verdict)
            );
        }
    }
    render_adapter(&mut out);
    out
}

/// The rows that carry decisions: comment lines record provenance and never compare.
fn rows(table: &str) -> Vec<&str> {
    table
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

/// `Err` names every row that differs, in table order. No difference is allowed: the one input
/// class whose treatment moved, `isInRange` with two or more ranges, is recorded with the refusal
/// at load already in place (see the table header).
fn compare(recorded: &str, replayed: &str) -> Result<(), String> {
    let (recorded, replayed) = (rows(recorded), rows(replayed));
    let mut differences = Vec::new();
    for index in 0..recorded.len().max(replayed.len()) {
        let (old, new) = (recorded.get(index), replayed.get(index));
        if old != new {
            differences.push(format!(
                "row {}:\n  recorded: {}\n  replayed: {}",
                index + 1,
                old.unwrap_or(&"<missing>"),
                new.unwrap_or(&"<missing>")
            ));
        }
    }
    if differences.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} difference(s) from the recorded table:\n{}",
            differences.len(),
            differences
                .iter()
                .take(20)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        ))
    }
}

#[test]
fn operator_decision_table() {
    let version = locked_cedar_version();
    let replayed = render(&version);
    if let Some(path) = std::env::var_os(RECORD_ENV) {
        // The baseline is history: it is recorded at the version before the move and never again.
        assert_eq!(
            version, BASELINE_VERSION,
            "the table is recorded only at cedar-policy {BASELINE_VERSION}"
        );
        std::fs::write(&path, &replayed).expect("write the recorded table");
        return;
    }
    let committed = std::fs::read_to_string(workspace_file(TABLE_PATH))
        .expect("the committed decision table is missing: record it with scripts/operator-decision-table.sh record");
    assert!(
        committed
            .lines()
            .any(|line| line == format!("# recorded-with: cedar-policy {BASELINE_VERSION}")),
        "the committed table was not recorded at cedar-policy {BASELINE_VERSION}"
    );
    if let Err(report) = compare(&committed, &replayed) {
        panic!(
            "BLOCKED: decisions at cedar-policy {version} differ from the table recorded before the \
             version move.\n{report}"
        );
    }
}

#[test]
fn a_changed_decision_is_reported_as_a_difference() {
    let table = render("test");
    let tampered = table.replacen("\tpermit\n", "\tdeny\n", 1);
    assert_ne!(table, tampered, "the corpus holds a permit row");
    let report = compare(&tampered, &table).expect_err("a flipped verdict must be reported");
    assert!(report.starts_with("1 difference(s)"), "{report}");
    // A row that disappears is a difference too, not a shorter table.
    let shorter: String = table
        .lines()
        .take(table.lines().count() - 1)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(compare(&shorter, &table).is_err());
}

#[test]
fn the_corpus_exercises_every_verdict_and_every_action() {
    let table = render("test");
    for verdict in ["permit", "deny", "unavailable"] {
        assert!(
            table.contains(&format!("\t{verdict}\n")),
            "no row decides `{verdict}`"
        );
    }
    for (action, _, _) in ACTIONS {
        assert!(
            table.contains(&format!("\t{action}\t")),
            "no row exercises the action `{action}`"
        );
    }
    assert!(
        table.contains("\tinvalid_policy\t"),
        "no policy fails to load"
    );
    for result in ["allow", "deny", "err:transport", "err:unreachable"] {
        assert!(
            table.contains(&format!("\t{result}\n")),
            "no adapter row decides `{result}`"
        );
    }
    assert!(table.contains("\tcollective|") && table.contains("\tlocal\t"));
}
