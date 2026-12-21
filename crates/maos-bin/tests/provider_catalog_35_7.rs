#![cfg(feature = "network")]
//! Story 35.7 slice 2 (D-35.7-09 A, AC4): one provider catalog builder for `serve` and
//! `preflight`. `registered` comes from the driver map the builder constructs, so a hosted
//! provider with no key is not registered and a pin of the old Ollama default is refused.

use std::sync::Arc;

use maos_bin::admission::{check_provider_pins, AdmissionRefusal};
use maos_bin::outbound_io::OLLAMA_DEFAULT;
use maos_bin::provider_catalog::{build, Built, Event};
use maos_domain::outbound::fixture::PublicResolver;
use maos_domain::outbound_declaration::Declarations;
use maos_domain::ports::{SecretDeleteStatus, SecretKey, SecretStore, SecretStoreError};
use sha2::{Digest, Sha256};

/// A key store holding only the named keys.
struct Keys(Vec<SecretKey>);

impl SecretStore for Keys {
    fn get(&self, key: SecretKey) -> Result<Option<String>, SecretStoreError> {
        Ok(self.0.contains(&key).then(|| "fixture-key".to_owned()))
    }
    fn put(&self, _: SecretKey, _: &str) -> Result<(), SecretStoreError> {
        panic!("the catalog builder never writes a key")
    }
    fn delete(&self, _: SecretKey) -> Result<SecretDeleteStatus, SecretStoreError> {
        panic!("the catalog builder never deletes a key")
    }
    fn is_healthy(&self) -> bool {
        true
    }
}

fn built(
    keys: Vec<SecretKey>,
    ollama: Option<&str>,
    declarations: &Declarations,
) -> (Built, Vec<String>) {
    let store: Arc<dyn SecretStore> = Arc::new(Keys(keys));
    let mut events = Vec::new();
    let built = build(
        declarations,
        &store,
        PublicResolver,
        ollama.map(str::to_owned),
        &mut |event| {
            events.push(match event {
                Event::Registered(label) => format!("registered:{label}"),
                Event::OllamaDefaultUndeclared => "ollama_default_undeclared".into(),
            });
        },
    )
    .expect("embedded data is well formed");
    (built, events)
}

fn pins(provider: &str, extra: &str) -> maos_kernel_core::security::ProvidersSection {
    maos_kernel_core::security::ProvidersSection::from_toml_str(&format!(
        "[primary]\nid = \"{provider}\"\n{extra}\n"
    ))
    .expect("providers section")
}

fn code(result: Result<(), AdmissionRefusal>) -> Option<&'static str> {
    result.err().map(|refusal| refusal.code())
}

#[test]
fn registered_follows_the_keys_the_host_reads() {
    let none = Declarations::default();
    // Keyless: no hosted driver; the undeclared default Ollama is not registered either.
    let (keyless, events) = built(vec![], None, &none);
    assert!(keyless.drivers.is_empty(), "{:?}", keyless.drivers.keys());
    assert!(!keyless.live_available);
    assert!(keyless.catalog.values().all(|p| !p.registered));
    assert_eq!(events, ["ollama_default_undeclared"]);

    // One key: exactly that provider registers, and it is the default.
    let (keyed, events) = built(vec![SecretKey::AnthropicApiKey], None, &none);
    assert_eq!(keyed.drivers.keys().collect::<Vec<_>>(), ["anthropic"]);
    assert_eq!(keyed.default_id.as_deref(), Some("anthropic"));
    assert!(keyed.live_available);
    for (id, config) in &keyed.catalog {
        assert_eq!(config.registered, id == "anthropic", "{id}");
    }
    assert!(
        events.contains(&"registered:Anthropic".to_owned()),
        "{events:?}"
    );
}

#[test]
fn a_pin_of_a_provider_with_no_key_is_unavailable_not_mismatched() {
    let (keyless, _) = built(vec![], None, &Declarations::default());
    assert_eq!(
        code(check_provider_pins(
            &pins("openai", ""),
            Some(&keyless.catalog)
        )),
        Some("provider_unavailable")
    );
}

#[test]
fn the_old_ollama_default_pin_is_an_endpoint_pin_mismatch() {
    // An explicit URL registers Ollama regardless of declarations.
    let (host, _) = built(vec![], Some(OLLAMA_DEFAULT), &Declarations::default());
    assert!(host.catalog["ollama"].registered);
    let old_default = hex::encode(Sha256::digest(b"http://localhost:11434"));
    assert_ne!("http://localhost:11434", OLLAMA_DEFAULT);
    assert_eq!(
        code(check_provider_pins(
            &pins(
                "ollama",
                &format!("provider_endpoint_pin = \"{old_default}\"")
            ),
            Some(&host.catalog),
        )),
        Some("endpoint_pin_mismatch")
    );
    let current = hex::encode(Sha256::digest(OLLAMA_DEFAULT.as_bytes()));
    assert_eq!(
        code(check_provider_pins(
            &pins("ollama", &format!("provider_endpoint_pin = \"{current}\"")),
            Some(&host.catalog),
        )),
        None
    );
}

#[test]
fn a_declared_default_ollama_registers_without_the_boot_row() {
    let declared = Declarations::parse(&format!("provider={OLLAMA_DEFAULT}")).expect("declaration");
    let (host, events) = built(vec![], None, &declared);
    assert!(host.catalog["ollama"].registered);
    assert_eq!(host.default_id.as_deref(), Some("ollama"));
    assert!(
        !events.contains(&"ollama_default_undeclared".to_owned()),
        "{events:?}"
    );
    // `skip` and the empty string mean no Ollama at all, declared or not.
    let (skipped, _) = built(vec![], Some("skip"), &declared);
    assert!(skipped.drivers.is_empty());
}
