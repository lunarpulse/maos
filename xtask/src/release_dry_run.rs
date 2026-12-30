//! Story 15-4 AC1 — build and stage the release artifact set without secrets.
//!
//! The artifact denominator is explicit. Both the local build path and the
//! tagged-release manifest path use [`ARTIFACTS`]; globs never define release
//! contents.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;

use maos_audit::release_verify::{generate_sha256sums, sha256_hex, sign_sha256sums};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Artifact {
    pub package: &'static str,
    pub binary: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Target {
    triple: &'static str,
    suffix: &'static str,
    solver_platform: &'static str,
}

pub const ARTIFACTS: &[Artifact] = &[
    Artifact {
        package: "maos-bin",
        binary: "maos",
    },
    Artifact {
        package: "maos-cli",
        binary: "maosctl",
    },
    Artifact {
        package: "maos-registry",
        binary: "maos-registry-server",
    },
    Artifact {
        package: "maos-spirit-cli",
        binary: "maos-spirit",
    },
    Artifact {
        package: "maos-wasm-host",
        binary: "maos-wasm-runner",
    },
    Artifact {
        package: "maos-policy-check",
        binary: "maos-policy-check",
    },
];

/// Story 43.14 — the pinned solver, shipped beside the policy tool and never built here:
/// staged as `maos-cvc5-<suffix>` by `scripts/policy-toolchain.sh fetch-cvc5`.
pub const SOLVER: &str = "maos-cvc5";

/// Written by the manifest path, never a release artifact. Cleared before a
/// rewrite so a stale signature can never outlive the manifest it signed.
const MANIFEST_OUTPUTS: [&str; 2] = ["SHA256SUMS", "SHA256SUMS.sig"];

const TARGETS: &[Target] = &[
    Target {
        triple: "x86_64-unknown-linux-gnu",
        suffix: "linux-amd64",
        solver_platform: "linux-x86_64",
    },
    Target {
        triple: "aarch64-unknown-linux-gnu",
        suffix: "linux-arm64",
        solver_platform: "linux-aarch64",
    },
    Target {
        triple: "aarch64-apple-darwin",
        suffix: "darwin-arm64",
        solver_platform: "macos-aarch64",
    },
];

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Report {
    pub passed: bool,
    pub manifest_only: bool,
    pub dist_dir: String,
    pub targets: Vec<String>,
    pub artifact_count: usize,
    pub artifacts: Vec<String>,
    pub manifest: String,
}

/// Story 36.7: the generator and checker of SBOM and SLSA provenance companions. It reads
/// the committed subject inventory; see its module docstring for the rules it enforces.
const EVIDENCE_TOOL: &str = "packaging/release-evidence.py";
const VERIFIER_TOOL: &str = "packaging/verify-release.py";
const RELEASE_WORKFLOW: &str = ".github/workflows/release.yml";
const BINARY_SUMS: &str = "SHA256SUMS";
const PACKAGE_SUMS: &str = "SHA256SUMS-packages";

/// What `--evidence` covers.
///
/// * `Rehearsal` (`--evidence`): the whole release on this host, all four subject classes,
///   signed with a throw-away key that is generated first and embedded in the built binaries,
///   then checked by the shipped `verify-release.py --require-evidence`. Publishes nothing.
/// * `Binaries` and `Packages` (`--evidence-phase`): the two phases of the tag workflow, which
///   owns the signing key and the native package builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidencePhase {
    Rehearsal,
    Binaries,
    Packages,
}

#[derive(Debug, Clone, Copy)]
pub struct Evidence<'a> {
    pub phase: EvidencePhase,
    pub release_name: &'a str,
    /// A crash and model report built elsewhere; `None` makes the rehearsal build its own.
    pub okr_report: Option<&'a str>,
}

/// Run a command; its stdout goes to stderr so `--json` keeps one document on stdout.
fn run_tool(program: &str, args: &[&str], envs: &[(&str, &str)]) -> Result<(), String> {
    let status = Command::new(program)
        .args(args)
        .envs(envs.iter().copied())
        .stdout(std::io::stderr())
        .status()
        .map_err(|error| format!("launch {program}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} {} exited with {status}", args.join(" ")))
    }
}

fn run_evidence_tool(args: &[&str]) -> Result<(), String> {
    let mut full = vec![EVIDENCE_TOOL];
    full.extend_from_slice(args);
    run_tool("python3", &full, &[]).map_err(|error| format!("release evidence refused: {error}"))
}

fn generate_binary_evidence(dist: &str, targets: &str, release_name: &str) -> Result<(), String> {
    run_evidence_tool(&[
        "generate",
        "--step",
        "binaries",
        "--dist-dir",
        dist,
        "--release",
        release_name,
        "--targets",
        targets,
    ])
}

/// Sign `sums` with the release signer (`sign_sha256sums`, as `release-verify --sign`).
fn sign_with_seed(dist_dir: &Path, sums: &str, seed: &[u8; 32]) -> Result<(), String> {
    let bytes = fs::read(dist_dir.join(sums)).map_err(|e| format!("read {sums}: {e}"))?;
    fs::write(
        dist_dir.join(format!("{sums}.sig")),
        sign_sha256sums(&bytes, seed),
    )
    .map_err(|e| format!("write {sums}.sig: {e}"))
}

/// The whole release on this host, rehearsed. The throw-away key exists before the build and
/// its public half is embedded in the five binaries, so the staged native `maosctl` verifies
/// the rehearsal signature itself.
fn rehearse(
    dist_dir: &Path,
    dist: &str,
    target: &str,
    release_name: &str,
    okr_report: Option<&str>,
) -> Result<(), String> {
    let suffix = resolve_targets(&[target])?[0].suffix;
    let mut seed = [0u8; 32];
    fs::File::open("/dev/urandom")
        .and_then(|mut random| std::io::Read::read_exact(&mut random, &mut seed))
        .map_err(|e| format!("rehearsal seed: {e}"))?;
    let pubkey = hex::encode(maos_audit::sealed_export::derive_pubkey(&seed));

    run_evidence_tool(&["preflight", "--workflow", RELEASE_WORKFLOW])?;
    build_and_stage(dist_dir, &[target], &[("MAOS_RELEASE_PUBKEY", &pubkey)])?;
    generate_manifest(dist_dir, &[target])?;
    generate_binary_evidence(dist, target, release_name)?;
    sign_with_seed(dist_dir, BINARY_SUMS, &seed)?;

    let maosctl = dist_dir.join(format!("maosctl-{suffix}"));
    let maosctl_text = maosctl.to_str().ok_or("maosctl path is not UTF-8")?;
    run_tool("chmod", &["+x", maosctl_text], &[])?;
    run_tool(
        maosctl_text,
        &["install", "--from-local", dist, "--verify-only"],
        &[],
    )?;
    let absolute = fs::canonicalize(dist_dir).map_err(|e| format!("resolve {dist}: {e}"))?;
    let recipes = dist_dir.join("recipes");
    crate::render_packages::run(
        dist,
        recipes.to_str().ok_or("recipes path is not UTF-8")?,
        maosctl_text,
        Some(&format!("file://{}", absolute.display())),
    )?;
    fs::copy(
        recipes.join("verify-release.py"),
        dist_dir.join("verify-release.py"),
    )
    .map_err(|e| format!("stage verify-release.py: {e}"))?;
    let packages = format!("{dist}/packages");
    fs::create_dir_all(&packages).map_err(|e| format!("create {packages}: {e}"))?;
    for format in ["deb", "rpm-ubuntu"] {
        run_tool(
            "packaging/build-packages.sh",
            &[dist, format, &packages],
            &[],
        )?;
    }
    let report = format!("{dist}/maos-okr-report.json");
    match okr_report {
        Some(built) => {
            fs::copy(built, &report).map_err(|e| format!("stage the report {built}: {e}"))?;
        }
        None => run_tool(
            "packaging/okr-inputs.sh",
            &[&report, &format!("{dist}/maos-{suffix}")],
            &[],
        )?,
    }
    let root = std::env::current_dir().map_err(|e| format!("release working directory: {e}"))?;
    let cache = crate::build_test_fixtures::target_dir("cargo", &root)?.join("cvc5/sources");
    run_tool(
        "scripts/policy-toolchain.sh",
        &[
            "bundle-sources",
            &format!("{dist}/maos-cvc5-sources.tar"),
            cache.to_str().ok_or("solver cache path is not UTF-8")?,
        ],
        &[],
    )?;
    let arch = format!("--arch={}", suffix.trim_start_matches("linux-"));
    run_tool(
        "python3",
        &["packaging/assemble-release-packaging.py", dist, &arch],
        &[],
    )?;
    run_evidence_tool(&[
        "generate",
        "--step",
        "packages",
        "--dist-dir",
        dist,
        "--release",
        release_name,
        "--targets",
        target,
    ])?;
    sign_with_seed(dist_dir, PACKAGE_SUMS, &seed)?;
    run_tool(
        "python3",
        &[
            VERIFIER_TOOL,
            "--directory",
            dist,
            "--pubkey",
            &pubkey,
            "--require-evidence",
        ],
        &[],
    )?;
    run_evidence_tool(&[
        "check",
        "--dist-dir",
        dist,
        "--sums",
        BINARY_SUMS,
        "--sums",
        PACKAGE_SUMS,
        "--targets",
        target,
    ])
}

/// A rehearsal builds and packages natively and stages in a directory it creates itself.
fn refuse_unsupported_rehearsal(targets: &[&str], dist_dir: &Path) -> Result<(), String> {
    let host = host_target()?;
    if targets != [host.as_str()] || !host.contains("linux") {
        return Err(format!(
            "--evidence rehearses natively: request exactly the host's Linux target (host is {host})"
        ));
    }
    if fs::read_dir(dist_dir).is_ok_and(|mut entries| entries.next().is_some()) {
        return Err(format!(
            "--evidence stages in a directory it creates: {} is not empty; pass a new --dist-dir",
            dist_dir.display()
        ));
    }
    Ok(())
}

pub fn run(
    manifest_only: bool,
    dist_dir: &str,
    requested_targets: &[String],
    json: bool,
    evidence: Option<Evidence<'_>>,
) -> Result<(), String> {
    let targets = if requested_targets.is_empty() {
        vec![host_target()?]
    } else {
        requested_targets.to_vec()
    };
    let target_refs: Vec<&str> = targets.iter().map(String::as_str).collect();
    let dist_path = Path::new(dist_dir);
    let csv = target_refs.join(",");

    if let Some(evidence) = evidence {
        match evidence.phase {
            EvidencePhase::Rehearsal => {
                if manifest_only {
                    return Err("--evidence rehearses a build; it cannot be --manifest-only".into());
                }
                refuse_unsupported_rehearsal(&target_refs, dist_path)?;
                rehearse(
                    dist_path,
                    dist_dir,
                    target_refs[0],
                    evidence.release_name,
                    evidence.okr_report,
                )?;
                eprintln!("release-dry-run: PASS — full release evidence rehearsed in {dist_dir}");
                return Ok(());
            }
            EvidencePhase::Packages => {
                run_evidence_tool(&["preflight", "--workflow", RELEASE_WORKFLOW])?;
                run_evidence_tool(&[
                    "generate",
                    "--step",
                    "packages",
                    "--dist-dir",
                    dist_dir,
                    "--release",
                    evidence.release_name,
                    "--targets",
                    &csv,
                ])?;
                eprintln!("release-dry-run: PASS — packages evidence written in {dist_dir}");
                return Ok(());
            }
            EvidencePhase::Binaries => {
                run_evidence_tool(&["preflight", "--workflow", RELEASE_WORKFLOW])?;
            }
        }
    }

    if !manifest_only {
        build_and_stage(dist_path, &target_refs, &[])?;
    }
    let mut report = generate_manifest(dist_path, &target_refs)?;
    report.manifest_only = manifest_only;
    if let Some(evidence) = evidence {
        generate_binary_evidence(dist_dir, &csv, evidence.release_name)?;
    }

    if json {
        println!(
            "{}",
            serde_json::to_string(&report)
                .map_err(|error| format!("serialize release-dry-run report: {error}"))?
        );
    } else {
        eprintln!(
            "release-dry-run: PASS — {} artifact(s), {} target(s), manifest {}",
            report.artifact_count,
            report.targets.len(),
            report.manifest,
        );
    }
    Ok(())
}

pub fn generate_manifest(dist_dir: &Path, requested_targets: &[&str]) -> Result<Report, String> {
    fs::create_dir_all(dist_dir)
        .map_err(|error| format!("create dist directory {}: {error}", dist_dir.display()))?;
    let targets = resolve_targets(requested_targets)?;
    let expected = expected_artifacts(&targets);
    refuse_uncovered_declared_artifacts(dist_dir, &expected)?;

    let mut manifest_entries = Vec::with_capacity(expected.len());
    for filename in &expected {
        let path = dist_dir.join(filename);
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("missing declared release artifact {filename}: {error}"))?;
        if !metadata.file_type().is_file() {
            return Err(format!(
                "declared release artifact {filename} is not a regular file"
            ));
        }
        if metadata.len() == 0 {
            return Err(format!("declared release artifact {filename} is empty"));
        }
        let bytes = fs::read(&path)
            .map_err(|error| format!("read declared release artifact {filename}: {error}"))?;
        manifest_entries.push((filename.clone(), sha256_hex(&bytes)));
    }

    let manifest = generate_sha256sums(&manifest_entries);
    for stale in MANIFEST_OUTPUTS {
        remove_if_present(&dist_dir.join(stale))?;
    }
    let manifest_path = dist_dir.join("SHA256SUMS");
    fs::write(&manifest_path, manifest)
        .map_err(|error| format!("write {}: {error}", manifest_path.display()))?;

    Ok(Report {
        passed: true,
        manifest_only: true,
        dist_dir: dist_dir.display().to_string(),
        targets: targets
            .iter()
            .map(|target| target.triple.to_string())
            .collect(),
        artifact_count: manifest_entries.len(),
        artifacts: manifest_entries
            .into_iter()
            .map(|(filename, _)| filename)
            .collect(),
        manifest: manifest_path.display().to_string(),
    })
}

/// `envs` reach every cargo build (the rehearsal embeds its throw-away public key this way).
fn build_and_stage(
    dist_dir: &Path,
    requested_targets: &[&str],
    envs: &[(&str, &str)],
) -> Result<(), String> {
    let targets = resolve_targets(requested_targets)?;
    fs::create_dir_all(dist_dir)
        .map_err(|error| format!("create dist directory {}: {error}", dist_dir.display()))?;
    clean_staged_release_outputs(dist_dir)?;
    let root = std::env::current_dir().map_err(|e| format!("release working directory: {e}"))?;
    let target_dir = crate::build_test_fixtures::target_dir("cargo", &root)?;

    for target in targets {
        for artifact in ARTIFACTS {
            let mut command = Command::new("cargo");
            command.envs(envs.iter().copied());
            command.args([
                "build",
                "--release",
                "--locked",
                "--target",
                target.triple,
                "-p",
                artifact.package,
                "--bin",
                artifact.binary,
                "--message-format=json",
            ]);
            if target.triple == "aarch64-unknown-linux-gnu" {
                command.env(
                    "CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER",
                    "aarch64-linux-gnu-gcc",
                );
                command.env("CC_aarch64_unknown_linux_gnu", "aarch64-linux-gnu-gcc");
            }
            let source = target_dir
                .join(target.triple)
                .join("release")
                .join(artifact.binary);
            require_built_executable(&mut command, artifact.binary, &source)?;
            let filename = artifact_filename(artifact.binary, target);
            fs::copy(&source, dist_dir.join(&filename)).map_err(|error| {
                format!(
                    "stage {} as {}: {error}",
                    source.display(),
                    dist_dir.join(&filename).display()
                )
            })?;
        }
        let cache = target_dir.join("cvc5").join(target.solver_platform);
        let cache_text = cache.to_str().ok_or("solver cache path is not UTF-8")?;
        run_tool(
            "scripts/policy-toolchain.sh",
            &["fetch-cvc5", cache_text, target.solver_platform],
            &[],
        )?;
        fs::copy(
            cache.join("cvc5"),
            dist_dir.join(artifact_filename(SOLVER, target)),
        )
        .map_err(|error| format!("stage the solver for {}: {error}", target.triple))?;
    }
    Ok(())
}

fn require_built_executable(
    command: &mut Command,
    binary: &str,
    expected: &Path,
) -> Result<(), String> {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    #[derive(serde::Deserialize)]
    struct TargetName<'a> {
        #[serde(borrow)]
        name: &'a str,
    }
    #[derive(serde::Deserialize)]
    struct CargoMessage<'a> {
        #[serde(borrow)]
        reason: &'a str,
        #[serde(borrow)]
        target: Option<TargetName<'a>>,
        #[serde(borrow)]
        executable: Option<&'a str>,
    }
    let mut child = command
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("launch release build: {e}"))?;
    let mut reader = BufReader::new(child.stdout.take().expect("piped Cargo stdout"));
    let result = (|| {
        let mut line = String::new();
        let mut reported = false;
        while reader
            .read_line(&mut line)
            .map_err(|e| format!("read Cargo artifact receipt: {e}"))?
            != 0
        {
            if let Ok(message) = serde_json::from_str::<CargoMessage<'_>>(&line) {
                if message.reason == "compiler-artifact"
                    && message.target.is_some_and(|t| t.name == binary)
                {
                    if let Some(path) = message.executable {
                        if Path::new(path) != expected {
                            return Err(format!(
                                "Cargo built {path}, outside resolved target {}",
                                expected.display()
                            ));
                        }
                        reported = true;
                    }
                }
            }
            line.clear();
        }
        if !reported {
            return Err(format!(
                "Cargo emitted no executable receipt for {binary}; refusing stale staging"
            ));
        }
        Ok(())
    })();
    drop(reader);
    let status = child
        .wait()
        .map_err(|e| format!("wait for release build: {e}"))?;
    if !status.success() {
        return Err(format!("cargo build failed for {binary}: {status}"));
    }
    result
}

fn remove_if_present(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("remove stale {}: {error}", path.display())),
    }
}

pub fn clean_staged_release_outputs(dist_dir: &Path) -> Result<(), String> {
    for filename in expected_artifacts(TARGETS) {
        remove_if_present(&dist_dir.join(filename))?;
    }
    // Evidence companions of an earlier run would sit unlisted beside a fresh manifest.
    if let Ok(entries) = fs::read_dir(dist_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".cdx.json") || name.ends_with(".provenance.intoto.json") {
                remove_if_present(&entry.path())?;
            }
        }
    }
    for stale in MANIFEST_OUTPUTS {
        remove_if_present(&dist_dir.join(stale))?;
    }
    Ok(())
}

fn resolve_targets(requested: &[&str]) -> Result<Vec<Target>, String> {
    if requested.is_empty() {
        return Err("at least one release target is required".to_string());
    }
    let mut seen = BTreeSet::new();
    let mut targets = Vec::with_capacity(requested.len());
    for triple in requested {
        let target = TARGETS
            .iter()
            .find(|target| target.triple == *triple)
            .copied()
            .ok_or_else(|| format!("unsupported release target {triple}"))?;
        if !seen.insert(target.triple) {
            return Err(format!("duplicate release target {triple}"));
        }
        targets.push(target);
    }
    Ok(targets)
}

fn expected_artifacts(targets: &[Target]) -> BTreeSet<String> {
    targets
        .iter()
        .flat_map(|target| {
            ARTIFACTS
                .iter()
                .map(|artifact| artifact.binary)
                .chain([SOLVER])
                .map(move |binary| artifact_filename(binary, *target))
        })
        .collect()
}

fn refuse_uncovered_declared_artifacts(
    dist_dir: &Path,
    expected: &BTreeSet<String>,
) -> Result<(), String> {
    let all_declared = expected_artifacts(TARGETS);
    // Name EVERY uncovered declared artifact, sorted: returning on the first
    // one made the error's contents depend on fs::read_dir order, so the
    // same dist directory could name `maos-linux-arm64` on one machine and
    // `maosctl-linux-arm64` on another (CI red, local green — the exact
    // flake this closes).
    let mut uncovered: BTreeSet<String> = BTreeSet::new();
    for entry in fs::read_dir(dist_dir)
        .map_err(|error| format!("read dist directory {}: {error}", dist_dir.display()))?
    {
        let entry = entry.map_err(|error| format!("read dist directory entry: {error}"))?;
        let file_type = entry
            .file_type()
            .map_err(|error| format!("read type for {}: {error}", entry.path().display()))?;
        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }
        let Some(filename) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if all_declared.contains(&filename) && !expected.contains(&filename) {
            uncovered.insert(filename);
        }
    }
    if !uncovered.is_empty() {
        return Err(format!(
            "declared release artifact(s) {} present but not covered by requested targets",
            uncovered.iter().cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(())
}

fn artifact_filename(binary: &str, target: Target) -> String {
    format!("{binary}-{}", target.suffix)
}

fn host_target() -> Result<String, String> {
    let output = Command::new("rustc")
        .arg("-vV")
        .output()
        .map_err(|error| format!("run rustc -vV to resolve host target: {error}"))?;
    if !output.status.success() {
        return Err(format!("rustc -vV failed with {}", output.status));
    }
    let stdout = String::from_utf8(output.stdout)
        .map_err(|error| format!("rustc -vV returned non-UTF-8 output: {error}"))?;
    stdout
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .map(str::to_string)
        .ok_or_else(|| "rustc -vV did not report a host target".to_string())
}
