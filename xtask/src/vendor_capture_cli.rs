//! Opt-in command handlers for capture, offline verification and review.
use crate::vendor_capture::{synthetic_label, Approval, Capture, Golden};
use crate::vendor_capture_curl::CurlTransport;
use crate::vendor_capture_price::Profile;
use crate::vendor_capture_record::{execute, Request, Run, Transport};
use chrono::Utc;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapturePlan {
    pub scenario: String,
    pub recorder: String,
    pub calls: Vec<Request>,
}

pub struct CaptureOptions<'a> {
    pub plan: &'a Path,
    pub profile: &'a Path,
    pub key_env: &'a str,
    pub cap_usd: &'a str,
    pub confirm_prices: bool,
    pub dry_run: bool,
    pub authorize_live_spend: Option<&'a str>,
    pub output: Option<&'a Path>,
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, &'static str> {
    let meta = fs::metadata(path).map_err(|_| "cannot read input")?;
    if !meta.is_file() || meta.len() > 8 * 1024 * 1024 {
        return Err("invalid input file");
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|_| "cannot read input")?
        .take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "cannot read input")?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("invalid input file");
    }
    Ok(bytes)
}

const MAX_FIXTURE_BYTES: usize = 8 * 1024 * 1024;

#[cfg(unix)]
fn write_private(path: &Path, data: &[u8]) -> Result<(), &'static str> {
    if data.len() > MAX_FIXTURE_BYTES {
        return Err("fixture exceeds size limit");
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|_| "invalid output directory")?
            .join(path)
    };
    let parent = absolute.parent().ok_or("invalid output directory")?;
    let file_name = absolute.file_name().ok_or("invalid output name")?;
    let mut directory = fs::File::open("/").map_err(|_| "invalid output directory")?;
    for component in parent.components() {
        match component {
            Component::RootDir => {}
            Component::Normal(name) => {
                let next =
                    PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd())).join(name);
                directory = OpenOptions::new()
                    .read(true)
                    .custom_flags(0o200000 | 0o400000)
                    .open(next)
                    .map_err(|_| "invalid output directory")?;
            }
            _ => return Err("invalid output directory"),
        }
    }
    let metadata = directory
        .metadata()
        .map_err(|_| "invalid output directory")?;
    if metadata.mode() & 0o777 != 0o700 {
        return Err("output directory must be private");
    }
    let uid = Command::new("/usr/bin/id")
        .env_clear()
        .arg("-u")
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "cannot verify output owner")?;
    let uid = std::str::from_utf8(&uid.stdout)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .ok_or("cannot verify output owner")?;
    if metadata.uid() != uid {
        return Err("output directory must be owned by operator");
    }
    let pinned = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd())).join(file_name);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(0o400000)
        .open(&pinned)
        .map_err(|_| "cannot create private fixture")?;
    if file
        .set_permissions(fs::Permissions::from_mode(0o600))
        .is_err()
        || file.write_all(data).is_err()
    {
        drop(file);
        let _ = fs::remove_file(&pinned);
        return Err("cannot write private fixture");
    }
    Ok(())
}

#[cfg(not(unix))]
fn write_private(_: &Path, _: &[u8]) -> Result<(), &'static str> {
    Err("private fixture output is unsupported on this platform")
}

fn checked_in_profile(path: &Path) -> Result<Vec<u8>, &'static str> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("repository unavailable")?
        .canonicalize()
        .map_err(|_| "repository unavailable")?;
    let canonical = path
        .canonicalize()
        .map_err(|_| "cannot read price profile")?;
    let relative = canonical
        .strip_prefix(&root)
        .map_err(|_| "price profile must be checked in")?;
    let relative = relative.to_str().ok_or("invalid price profile path")?;
    let bytes = read_bounded(path)?;
    let object = format!("HEAD:{relative}");
    let size = Command::new("/usr/bin/git")
        .env_clear()
        .current_dir(&root)
        .args(["cat-file", "-s", &object])
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "cannot verify price profile")?;
    if !size.status.success() {
        return Err("price profile must be checked in");
    }
    let size = std::str::from_utf8(&size.stdout)
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok());
    if !size.is_some_and(|size| size == bytes.len() && size <= 8 * 1024 * 1024) {
        return Err("price profile must be checked in");
    }
    let output = Command::new("/usr/bin/git")
        .env_clear()
        .current_dir(root)
        .args([
            "--no-pager",
            "show",
            "--no-ext-diff",
            "--no-textconv",
            &object,
        ])
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "cannot verify price profile")?;
    if !output.status.success() {
        return Err("price profile must be checked in");
    }
    if bytes != output.stdout {
        return Err("price profile differs from checked-in version");
    }
    Ok(bytes)
}

pub struct ApprovalEvidence {
    pub relative_path: String,
    pub bytes: Vec<u8>,
}

pub trait ApprovalStore {
    fn load(&self, path: &Path, commit: &str) -> Result<ApprovalEvidence, &'static str>;
}

struct GitApprovalStore;

impl ApprovalStore for GitApprovalStore {
    fn load(&self, path: &Path, commit: &str) -> Result<ApprovalEvidence, &'static str> {
        if !matches!(commit.len(), 40 | 64)
            || !commit
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err("full reviewed approval commit required");
        }
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or("repository unavailable")?
            .canonicalize()
            .map_err(|_| "repository unavailable")?;
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        };
        let canonical = path
            .canonicalize()
            .map_err(|_| "cannot read approval record")?;
        let relative = canonical
            .strip_prefix(&root)
            .map_err(|_| "approval must be in repository")?
            .to_str()
            .ok_or("invalid approval path")?
            .to_owned();
        let bytes = checked_in_profile(&canonical)?;
        let git = |args: &[&str]| {
            Command::new("/usr/bin/git")
                .env_clear()
                .current_dir(&root)
                .args(args)
                .stderr(Stdio::null())
                .stdout(Stdio::null())
                .status()
                .map_err(|_| "cannot verify approval")
        };
        if !git(&["ls-files", "--error-unmatch", "--", &relative])?.success()
            || !git(&["diff", "--quiet", "--no-ext-diff", "HEAD", "--", &relative])?.success()
            || !git(&[
                "diff",
                "--cached",
                "--quiet",
                "--no-ext-diff",
                "HEAD",
                "--",
                &relative,
            ])?
            .success()
            || !git(&["merge-base", "--is-ancestor", commit, "HEAD"])?.success()
        {
            return Err("approval record must be clean, tracked and independently reviewed");
        }
        let spec = format!("{commit}:{relative}");
        let size = Command::new("/usr/bin/git")
            .env_clear()
            .current_dir(&root)
            .args(["cat-file", "-s", &spec])
            .stderr(Stdio::null())
            .output()
            .map_err(|_| "cannot verify approval")?;
        let length = std::str::from_utf8(&size.stdout)
            .ok()
            .and_then(|text| text.trim().parse::<usize>().ok());
        if !size.status.success() || length != Some(bytes.len()) || bytes.len() > MAX_FIXTURE_BYTES
        {
            return Err("approval does not match reviewed commit");
        }
        let recorded = Command::new("/usr/bin/git")
            .env_clear()
            .current_dir(&root)
            .args([
                "--no-pager",
                "show",
                "--no-ext-diff",
                "--no-textconv",
                &spec,
            ])
            .stderr(Stdio::null())
            .output()
            .map_err(|_| "cannot verify approval")?;
        if !recorded.status.success() || recorded.stdout != bytes {
            return Err("approval does not match reviewed commit");
        }
        Ok(ApprovalEvidence {
            relative_path: relative,
            bytes,
        })
    }
}

fn parse_approval(bytes: &[u8]) -> Result<Approval, &'static str> {
    let text = std::str::from_utf8(bytes).map_err(|_| "invalid approval record")?;
    crate::vendor_capture_wire::validate(text)?;
    serde_json::from_str(text).map_err(|_| "invalid approval record")
}

pub fn parse_cap(value: &str) -> Result<u64, &'static str> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || fraction.len() > 9
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || (value.contains('.') && fraction.is_empty())
    {
        return Err("invalid positive USD cap");
    }
    let whole: u64 = whole.parse().map_err(|_| "invalid positive USD cap")?;
    let mut nanos = whole
        .checked_mul(1_000_000_000)
        .ok_or("invalid positive USD cap")?;
    if !fraction.is_empty() {
        let frac: u64 = fraction.parse().map_err(|_| "invalid positive USD cap")?;
        nanos = nanos
            .checked_add(frac * 10u64.pow(9 - fraction.len() as u32))
            .ok_or("invalid positive USD cap")?;
    }
    if nanos == 0 {
        return Err("invalid positive USD cap");
    }
    Ok(nanos)
}

pub fn prepare<T: Transport>(
    plan: &CapturePlan,
    profile: &Profile,
    key: &str,
    cap_nanos: u64,
    confirmed: bool,
    dry_run: bool,
    transport: &mut T,
) -> Result<crate::vendor_capture_record::Execution, &'static str> {
    let run = Run {
        scenario: &plan.scenario,
        recorder: &plan.recorder,
        tool_version: env!("CARGO_PKG_VERSION"),
        credential: key,
        profile,
        confirmed,
        today: Utc::now().date_naive(),
        cap_nanos,
    };
    execute(&run, &plan.calls, transport, dry_run)
}

pub fn plan_digest(
    plan: &CapturePlan,
    estimates: &[u64],
    cap: u64,
    profile_bytes: &[u8],
) -> Result<String, &'static str> {
    let profile_digest = hex::encode(Sha256::digest(profile_bytes));
    let bytes = serde_json::to_vec(&(
        "vendor-capture-plan-v1",
        plan,
        estimates,
        cap,
        profile_digest,
    ))
    .map_err(|_| "cannot encode capture plan")?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

pub fn capture(options: CaptureOptions<'_>) -> Result<(), &'static str> {
    capture_with(options, &mut CurlTransport)
}

pub fn capture_with<T: Transport>(
    options: CaptureOptions<'_>,
    transport: &mut T,
) -> Result<(), &'static str> {
    capture_with_sink(options, transport, &mut std::io::stdout())
}

pub fn capture_with_sink<T: Transport, W: Write>(
    options: CaptureOptions<'_>,
    transport: &mut T,
    output: &mut W,
) -> Result<(), &'static str> {
    if options.key_env.is_empty()
        || !options
            .key_env
            .bytes()
            .enumerate()
            .all(|(i, b)| b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit()))
    {
        return Err("explicit key environment variable required");
    }
    let key = std::env::var(options.key_env).map_err(|_| "key environment variable missing")?;
    if key.is_empty() {
        return Err("key environment variable empty");
    }
    let cap = parse_cap(options.cap_usd)?;
    let plan_bytes = read_bounded(options.plan)?;
    let plan: CapturePlan =
        serde_json::from_slice(&plan_bytes).map_err(|_| "invalid capture plan")?;
    let price_bytes = checked_in_profile(options.profile)?;
    let price_text = std::str::from_utf8(&price_bytes).map_err(|_| "invalid price profile")?;
    let profile: Profile = toml::from_str(price_text).map_err(|_| "invalid price profile")?;
    if !options.dry_run && options.output.is_none() {
        return Err("capture output required");
    }
    let result = prepare(
        &plan,
        &profile,
        &key,
        cap,
        options.confirm_prices,
        true,
        transport,
    )?;
    let mut cumulative = 0u64;
    for (call, amount) in plan.calls.iter().zip(&result.estimates) {
        cumulative = cumulative.checked_add(*amount).ok_or("price overflow")?;
        writeln!(output, "vendor={} endpoint={} model={} input_bound={} output_bound={} call_usd_nanos={} cumulative_usd_nanos={}", call.vendor, call.endpoint, call.model, call.input_tokens_bound, call.output_tokens_bound, amount, cumulative).map_err(|_| "cannot write plan")?;
    }
    let digest = plan_digest(&plan, &result.estimates, cap, &price_bytes)?;
    writeln!(output, "plan_digest={digest}").map_err(|_| "cannot write plan")?;
    writeln!(output, "fits={}", result.fits).map_err(|_| "cannot write plan")?;
    if !result.fits {
        return Err("spend cap exceeded");
    }
    if !options.dry_run {
        if options.authorize_live_spend != Some(digest.as_str()) {
            return Err("matching live-spend authorization required");
        }
        let completed = prepare(
            &plan,
            &profile,
            &key,
            cap,
            options.confirm_prices,
            false,
            transport,
        )?;
        let (capture, anchor) = completed.capture.ok_or("capture was not completed")?;
        let data = serde_json::to_vec(&capture).map_err(|_| "cannot encode candidate")?;
        writeln!(output, "candidate digest: {anchor}").map_err(|_| "cannot write digest")?;
        write_private(options.output.ok_or("capture output required")?, &data)?;
    }
    Ok(())
}

pub fn check(
    path: &Path,
    anchor: &str,
    approval_commit: Option<&str>,
) -> Result<&'static str, &'static str> {
    check_with_store(path, anchor, approval_commit, &GitApprovalStore)
}

pub fn check_with_store<S: ApprovalStore>(
    path: &Path,
    anchor: &str,
    approval_commit: Option<&str>,
    store: &S,
) -> Result<&'static str, &'static str> {
    let bytes = read_bounded(path)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "invalid capture fixture")?;
    crate::vendor_capture_wire::validate(text)?;
    if let Ok(golden) = serde_json::from_slice::<Golden>(&bytes) {
        let trusted = approval_commit.ok_or("independent approval commit required")?;
        if golden.approval_commit != trusted {
            return Err("approval trust anchor mismatch");
        }
        let evidence = store.load(Path::new(&golden.approval_path), trusted)?;
        if evidence.relative_path != golden.approval_path {
            return Err("approval path mismatch");
        }
        let approval = parse_approval(&evidence.bytes)?;
        return golden.verify(
            anchor,
            &approval,
            trusted,
            &evidence.bytes,
            Utc::now().date_naive(),
        );
    }
    match serde_json::from_slice::<Capture>(&bytes) {
        Ok(candidate) => candidate.verify(anchor),
        Err(_) => {
            let value: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|_| "invalid capture fixture")?;
            if synthetic_label(&value) {
                Ok("synthetic")
            } else {
                Err("invalid capture fixture")
            }
        }
    }
}

pub fn promote(
    path: &Path,
    output: &Path,
    anchor: &str,
    approval_record: &Path,
    approval_commit: &str,
) -> Result<(), &'static str> {
    promote_with_store(
        path,
        output,
        anchor,
        approval_record,
        approval_commit,
        &GitApprovalStore,
    )
}

pub fn promote_with_store<S: ApprovalStore>(
    path: &Path,
    output: &Path,
    anchor: &str,
    approval_record: &Path,
    approval_commit: &str,
    store: &S,
) -> Result<(), &'static str> {
    let bytes = read_bounded(path)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "invalid capture fixture")?;
    crate::vendor_capture_wire::validate(text)?;
    let candidate: Capture =
        serde_json::from_slice(&bytes).map_err(|_| "invalid capture fixture")?;
    let evidence = store.load(approval_record, approval_commit)?;
    let approval = parse_approval(&evidence.bytes)?;
    let golden = Golden::promote(
        candidate,
        anchor,
        &approval,
        &evidence.relative_path,
        approval_commit,
        &evidence.bytes,
        Utc::now().date_naive(),
    )?;
    let data = serde_json::to_vec(&golden).map_err(|_| "cannot encode reviewed fixture")?;
    write_private(output, &data)
}
