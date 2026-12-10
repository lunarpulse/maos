//! Explicit, standalone acquisition. Never boots a Host or enters a replay/legacy route.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use maos_bench::spirit_replay::{
    admit_collection, CollectionReceipt, ORCHESTRATOR_OPENAI_EVAL_MODEL,
};
use maos_domain::ports::{IoSubsystemPort, SecretKey, SecretStore};
use maos_providers::{AnthropicProvider, GeminiProvider, OllamaProvider, OpenAiProvider, Provider};

const USAGE: &str = "usage: MAOS_INFERENCE_MODE=record maos eval collect \
    --class <orchestrator|hello-spirit|mira|nash> --admission <file> \
    --admission-sha256 <trusted sha256> --private-dir <operator-private dir> \
    --out <new archive file name>; the operator creates \
    <private-dir>/authorize-<admission sha256>.json (one-shot, owner-only)";

struct Args<'a> {
    class: &'a str,
    admission: PathBuf,
    digest: &'a str,
    private_dir: PathBuf,
    out: &'a str,
}

fn parse(argv: &[String]) -> Result<Args<'_>, String> {
    let mut class = None;
    let mut admission = None;
    let mut digest = None;
    let mut out = None;
    let mut private_dir = None;
    let mut rest = argv.iter();
    while let Some(arg) = rest.next() {
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(f, v)| (f, Some(v)));
        let slot = match flag {
            "--class" => &mut class,
            "--admission" => &mut admission,
            "--admission-sha256" => &mut digest,
            "--out" => &mut out,
            "--private-dir" => &mut private_dir,
            _ => return Err(format!("unexpected argument `{flag}`")),
        };
        if slot.is_some() {
            return Err(format!("{flag} given more than once"));
        }
        *slot = Some(
            inline
                .or_else(|| rest.next().map(String::as_str))
                .filter(|v| !v.is_empty() && !v.starts_with("--"))
                .ok_or_else(|| format!("{flag} requires a value"))?,
        );
    }
    let class = class.ok_or("--class is required")?;
    if !super::PAIRS.iter().any(|&(_, name)| name == class) {
        return Err(format!("unknown 28.4 collection class `{class}`"));
    }
    Ok(Args {
        class,
        admission: admission.ok_or("--admission is required")?.into(),
        digest: digest.ok_or("--admission-sha256 is required")?,
        private_dir: private_dir.ok_or("--private-dir is required")?.into(),
        out: out.ok_or("--out is required")?,
    })
}

fn required_key(id: &str) -> Option<SecretKey> {
    match id {
        "anthropic" => Some(SecretKey::AnthropicApiKey),
        "openai" => Some(SecretKey::OpenAiApiKey),
        "gemini" => Some(SecretKey::GeminiApiKey),
        "kimi" => Some(SecretKey::KimiApiKey),
        _ => None,
    }
}

/// Register only the requested vendors, at the same fixed HTTPS endpoints and
/// with the existing model admission wrapper. No default provider or fallback.
/// Ollama must be an explicitly chosen loopback receipt-bearing HTTP service.
fn drivers(
    ids: BTreeSet<&str>,
    orchestrator: bool,
) -> Result<BTreeMap<String, Arc<dyn Provider>>, String> {
    if std::env::var_os("MAOS_SECRETS_BACKEND").is_some_and(|mode| mode != "env") {
        return Err("standalone collection accepts only MAOS_SECRETS_BACKEND=env".into());
    }
    let mut credentials = Vec::new();
    for id in &ids {
        if let Some(key) = required_key(id) {
            let name = key.environment_variable();
            let value = std::env::var(name)
                .ok()
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| format!("no credential configured for {id}; set {name}"))?;
            credentials.push((key, value));
        }
    }
    let secrets: Arc<dyn SecretStore> = Arc::new(maos_secrets::EnvSecretStore::new(credentials));
    let io: Arc<dyn IoSubsystemPort> = Arc::new(crate::IoSubsystemAdapter::new());
    let mut result = BTreeMap::new();
    for id in ids {
        use crate::{
            admitted_driver, ANTHROPIC_DEFAULTS, GEMINI_DEFAULTS, KIMI_DEFAULTS, OLLAMA_DEFAULTS,
            OPENAI_DEFAULTS,
        };
        let key_store = Some(Arc::clone(&secrets));
        let io = Arc::clone(&io);
        let driver = match id {
            "anthropic" => AnthropicProvider::new(io, ANTHROPIC_DEFAULTS.0.into(), ANTHROPIC_DEFAULTS.1.into(), key_store)
                .map(|d| admitted_driver(id, ANTHROPIC_DEFAULTS.1, d)),
            "openai" => {
                // Only the strict Orchestrator holdout serves the exact dated
                // snapshot; every other class keeps the shared default.
                let model = if orchestrator {
                    ORCHESTRATOR_OPENAI_EVAL_MODEL
                } else {
                    OPENAI_DEFAULTS.1
                };
                OpenAiProvider::new(io, OPENAI_DEFAULTS.0.into(), model.into(), key_store)
                    .map(|d| admitted_driver(id, model, d))
            }
            "gemini" => GeminiProvider::new(io, GEMINI_DEFAULTS.0.into(), GEMINI_DEFAULTS.1.into(), key_store)
                .map(|d| admitted_driver(id, GEMINI_DEFAULTS.1, d)),
            "kimi" => OpenAiProvider::compatible("kimi", SecretKey::KimiApiKey, io, KIMI_DEFAULTS.0.into(), KIMI_DEFAULTS.1.into(), key_store)
                .map(|d| admitted_driver(id, KIMI_DEFAULTS.1, d)),
            "ollama" => {
                let endpoint = std::env::var("MAOS_OLLAMA_URL").ok()
                    .filter(|u| u == "http://127.0.0.1:11434")
                    .ok_or("set MAOS_OLLAMA_URL=http://127.0.0.1:11434 for a local Ollama endpoint that returns x-request-id")?;
                OllamaProvider::new(io, endpoint, OLLAMA_DEFAULTS.1.into())
                    .map(|d| admitted_driver(id, OLLAMA_DEFAULTS.1, d))
            }
            _ => return Err(format!("no recorded provider driver for `{id}`")),
        }.map_err(|e| format!("{id} provider configuration: {e}"))?;
        result.insert(id.to_owned(), driver);
    }
    Ok(result)
}

fn record(args: Args<'_>) -> Result<CollectionReceipt, String> {
    if cfg!(feature = "air-gap") {
        return Err("28.4 collection is unavailable in an air-gap build".into());
    }
    let collection = admit_collection(args.class, &args.admission, args.digest)?;
    let orchestrator = args.class == "orchestrator";
    collection
        .record(
            move |ids| drivers(ids, orchestrator),
            &args.private_dir,
            args.out,
        )
        .map_err(|error| error.to_string())
}

pub(super) fn run(argv: &[String], mode: Option<&str>) -> i32 {
    let args = if mode != Some("record") {
        Err("collect requires explicit MAOS_INFERENCE_MODE=record".into())
    } else if std::env::var_os("MAOS_REPLAY_CASSETTE").is_some() {
        Err("collect does not accept MAOS_REPLAY_CASSETTE".into())
    } else {
        parse(argv)
    };
    let args = match args {
        Ok(args) => args,
        Err(error) => {
            eprintln!("maos eval: {error}\n{USAGE}");
            return 2;
        }
    };
    match record(args)
        .and_then(|receipt| serde_json::to_string(&receipt).map_err(|e| e.to_string()))
    {
        Ok(receipt) => {
            println!("{receipt}");
            0
        }
        Err(error) => {
            eprintln!("maos eval: collection refused: {error}");
            1
        }
    }
}
