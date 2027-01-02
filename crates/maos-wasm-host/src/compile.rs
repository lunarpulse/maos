//! One compile function for the runner and for launch preflight (story 35.7, AD-23, D-35.7-10).
//!
//! The runner compiles a Spirit component under a fixed engine configuration and a wall-clock
//! watchdog, then refuses an unsupported `maos:spirit` import major. Those steps live here so
//! `maos-wasm-runner` (both its governed launch and its `--compile-check` mode) and any caller
//! that asks "would the runner compile this?" run the same configuration, the same timeout and
//! the same two refusals.

use wasmtime::component::Component;
use wasmtime::{Config, Engine};

/// Maximum compile time allowed for `Component::new` before the compile is abandoned — a
/// compile-bomb `.wasm` has no fuel backstop (fuel only meters guest *execution*, not host-side
/// validation/compilation), so this is the dedicated guard for that window.
pub const COMPILE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(360);

/// What a refused component is told.
pub const SERVED: &str = "this runner implements maos:spirit@2.5.0, and inference or tool-call only for a manifest that declares it";

/// Which of the two model imports the launching manifest declares (Story 38.8). A component importing one that is
/// not served is refused before anything of it runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ServedImports {
    pub inference: bool,
    pub tool_call: bool,
}

/// The runner flag naming one served import.
pub const IMPORT_FLAG: &str = "--import";

impl ServedImports {
    /// The runner arguments that say this.
    #[must_use]
    pub fn argv(self) -> Vec<String> {
        [(self.inference, "inference"), (self.tool_call, "tool-call")]
            .into_iter()
            .filter(|(served, _)| *served)
            .flat_map(|(_, name)| [IMPORT_FLAG.to_owned(), name.to_owned()])
            .collect()
    }

    /// Serve the import `name` too.
    ///
    /// # Errors
    /// A name that is neither import.
    pub fn serve(&mut self, name: &str) -> Result<(), String> {
        match name {
            "inference" => self.inference = true,
            "tool-call" => self.tool_call = true,
            other => return Err(format!("unknown {IMPORT_FLAG} '{other}'")),
        }
        Ok(())
    }
}

/// Why a component was refused at compile time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileFailure {
    /// The wasmtime engine could not be built (not a verdict on the component).
    Engine(String),
    /// `Component::new` refused the bytes, or the compiler thread died.
    Compile(String),
    /// The component imports or exports an unsupported `maos:spirit` major; carries the name.
    IncompatibleWorld(String),
    /// Compilation exceeded [`COMPILE_TIMEOUT`] (treated as a compile bomb).
    TimedOut,
}

impl std::fmt::Display for CompileFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CompileFailure::Engine(e) => write!(f, "wasmtime engine init: {e}"),
            CompileFailure::Compile(e) => f.write_str(e),
            CompileFailure::IncompatibleWorld(import) => {
                write!(f, "component imports {import}; {SERVED}")
            }
            CompileFailure::TimedOut => write!(
                f,
                "component compile exceeded {COMPILE_TIMEOUT:?} — treating as a compile-bomb"
            ),
        }
    }
}

impl std::error::Error for CompileFailure {}

/// Address-space bound of a `--compile-check` child: generous for a 64 MiB component, finite so a
/// compile bomb cannot take the machine.
pub const COMPILE_CHECK_ADDRESS_SPACE: u64 = 4 * 1024 * 1024 * 1024;
/// Open-descriptor bound of a `--compile-check` child (it holds one component and speaks no
/// protocol).
pub const COMPILE_CHECK_NOFILE: u64 = 64;

/// The runner's engine configuration.
pub fn engine_config() -> Config {
    let mut engine_config = Config::new();
    engine_config.consume_fuel(true);
    engine_config.wasm_component_model(true);
    engine_config.wasm_threads(false);
    engine_config.wasm_memory64(false);
    engine_config.parallel_compilation(false);
    engine_config.memory_reservation(0);
    engine_config.memory_guard_size(0);
    engine_config.memory_reservation_for_growth(0);
    engine_config
}

/// Build an engine under [`engine_config`].
pub fn engine() -> Result<Engine, CompileFailure> {
    Engine::new(&engine_config()).map_err(|e| CompileFailure::Engine(e.to_string()))
}

/// Compile a component on a dedicated thread with a hard wall-clock cap.
pub fn compile_with_timeout(engine: &Engine, bytes: Vec<u8>) -> Result<Component, CompileFailure> {
    let engine = engine.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = Component::new(&engine, &bytes);
        let _ = tx.send(result);
    });
    match rx.recv_timeout(COMPILE_TIMEOUT) {
        Ok(Ok(component)) => Ok(component),
        Ok(Err(e)) => Err(CompileFailure::Compile(format!(
            "component compile failed (and this runner requires a real maos:spirit@2.x \
             component — core-module fallback was removed once a real component fixture \
             landed): {e}"
        ))),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(CompileFailure::Compile(
            "component compiler thread terminated".into(),
        )),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(CompileFailure::TimedOut),
    }
}

/// Reject a Spirit interface this runner does not serve: an unsupported major of a host interface or of the
/// `lifecycle` export, and an import of `inference` or `tool-call` that is not in `served`, so a component that
/// asks for what its manifest does not declare is refused before anything of it runs. Imports of an earlier 2.x
/// minor resolve against the 2.5 definitions.
pub fn incompatible_spirit_import(
    component: &Component,
    engine: &Engine,
    served: ServedImports,
) -> Option<String> {
    let ty = component.component_type();
    let major_is_not_2 = |name: &str, version: &str| -> Option<String> {
        let major = version.split('.').next()?.parse::<u64>().ok()?;
        (major != 2).then(|| name.to_owned())
    };
    let import = ty.imports(engine).find_map(|(name, _)| {
        if (name.starts_with("maos:spirit/inference@") && !served.inference)
            || (name.starts_with("maos:spirit/tool-call@") && !served.tool_call)
        {
            return Some(name.to_owned());
        }
        let version = name
            .strip_prefix("maos:spirit/frames@")
            .or_else(|| name.strip_prefix("maos:spirit/recall@"))
            .or_else(|| name.strip_prefix("maos:spirit/context@"))
            .or_else(|| name.strip_prefix("maos:spirit/skills@"))
            .or_else(|| name.strip_prefix("maos:spirit/inference@"))
            .or_else(|| name.strip_prefix("maos:spirit/tool-call@"))?;
        major_is_not_2(name, version)
    });
    import.or_else(|| {
        ty.exports(engine).find_map(|(name, _)| {
            major_is_not_2(name, name.strip_prefix("maos:spirit/lifecycle@")?)
        })
    })
}

/// Would the runner accept these bytes at compile time? Runs both late refusals the runner
/// applies before instantiation: `Component::new` under [`engine_config`] and the incompatible
/// `maos:spirit` major check. Compiles and discards; nothing is instantiated.
pub fn compile_check(bytes: Vec<u8>, served: ServedImports) -> Result<(), CompileFailure> {
    let engine = engine()?;
    let component = compile_with_timeout(&engine, bytes)?;
    match incompatible_spirit_import(&component, &engine, served) {
        Some(import) => Err(CompileFailure::IncompatibleWorld(import)),
        None => Ok(()),
    }
}
