//! Opt-in command handlers for capture, offline verification and review.
use crate::vendor_capture::{synthetic_label, Capture, Golden};
use crate::vendor_capture_curl::CurlTransport;
use crate::vendor_capture_price::Profile;
use crate::vendor_capture_record::{execute, Request, Run, Transport};
use chrono::Utc;
use serde::Deserialize;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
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

pub fn capture(options: CaptureOptions<'_>) -> Result<(), &'static str> {
    capture_with(options, &mut CurlTransport)
}

pub fn capture_with<T: Transport>(
    options: CaptureOptions<'_>,
    transport: &mut T,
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
        println!("vendor={} endpoint={} model={} input_bound={} output_bound={} call_usd_nanos={} cumulative_usd_nanos={}", call.vendor, call.endpoint, call.model, call.input_tokens_bound, call.output_tokens_bound, amount, cumulative);
    }
    println!("fits={}", result.fits);
    if !result.fits {
        return Err("spend cap exceeded");
    }
    if !options.dry_run {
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
        let data = serde_json::to_vec_pretty(&capture).map_err(|_| "cannot encode candidate")?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(options.output.ok_or("capture output required")?)
            .map_err(|_| "cannot create candidate")?;
        file.write_all(&data)
            .map_err(|_| "cannot write candidate")?;
        println!("candidate digest: {anchor}");
    }
    Ok(())
}

pub fn check(path: &Path, anchor: &str) -> Result<&'static str, &'static str> {
    let bytes = read_bounded(path)?;
    if let Ok(golden) = serde_json::from_slice::<Golden>(&bytes) {
        return golden.verify(anchor, Utc::now().date_naive());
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
    approver: &str,
    date: &str,
    origin: bool,
    privacy: bool,
) -> Result<(), &'static str> {
    let bytes = read_bounded(path)?;
    let candidate: Capture =
        serde_json::from_slice(&bytes).map_err(|_| "invalid capture fixture")?;
    let golden = Golden::promote(
        candidate,
        anchor,
        approver,
        date,
        origin,
        privacy,
        Utc::now().date_naive(),
    )?;
    let data = serde_json::to_vec_pretty(&golden).map_err(|_| "cannot encode reviewed fixture")?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)
        .map_err(|_| "cannot create reviewed fixture")?;
    file.write_all(&data)
        .map_err(|_| "cannot write reviewed fixture")
}
