//! Story 28.4 — `maos eval {halt|intro|extract|phrase} --class <c>` exact
//! archive replay.
//!
//! Selected only by an explicit `MAOS_INFERENCE_MODE=replay`. The archive is
//! read from the operator-supplied `--archive <file>` and accepted only when
//! its bytes hash to the operator-supplied `--archive-sha256`: no network, no
//! writes, no cache, no router, no fallback to a seeded or cassette run.
//!
//! Exit codes: 0 valid pass; 1 evidence unavailable, bad evidence, admission
//! blocked or failed metrics; 2 syntax or unsupported mode.

use std::path::{Path, PathBuf};

use maos_bench::spirit_replay::{
    admission_error, replay, replay_admitted, ReplayReport, TrustedFile,
};

mod collect;

const USAGE: &str = "usage: MAOS_INFERENCE_MODE=replay maos eval \
    {halt --class orchestrator | intro --class hello-spirit | extract --class mira | \
    phrase --class nash} [--archive <file> --archive-sha256 <64-hex sha256 of the archive>]\n\
    --archive and --archive-sha256 are a pair: the operator-trusted retained live-record \
    archive and its digest; the digest is never derived from the file.\n\
    intro/phrase also take --admission <file> --admission-sha256 <64-hex> (the trusted \
    collection admission and its digest); phrase additionally requires \
    --adjudication <file> --adjudication-sha256 <64-hex> (independent adjudication and its \
    digest). Admission is validated before anything is scored.";

/// The only verb/class pairings this surface scores.
const PAIRS: [(&str, &str); 4] = [
    ("halt", "orchestrator"),
    ("intro", "hello-spirit"),
    ("extract", "mira"),
    ("phrase", "nash"),
];

/// Class admission is owned by `maos_bench::spirit_replay::admission_error`.

struct Request {
    class: String,
    archive: Option<(PathBuf, String)>,
    /// Hello/Nash only: trusted admission file and its digest.
    admission: Option<(PathBuf, String)>,
    /// Nash only: independent adjudication file and its digest.
    adjudication: Option<(PathBuf, String)>,
}

enum Route {
    /// Not this surface: the legacy `eval` parsers own the argv.
    Legacy,
    Replay(Request),
    Usage(String),
}

fn flag_value<'a>(
    flag: &str,
    inline: Option<&'a str>,
    rest: &mut std::slice::Iter<'a, String>,
) -> Result<&'a str, String> {
    match inline {
        Some(value) => Ok(value),
        None => rest
            .next()
            .map(String::as_str)
            .ok_or_else(|| format!("{flag} requires a value")),
    }
}

fn route(argv: &[String], mode: Option<&str>) -> Route {
    let Some(verb) = argv.get(1).map(String::as_str) else {
        return Route::Legacy;
    };
    let legacy_halt = verb == "halt";
    if !legacy_halt && !PAIRS.iter().any(|(v, _)| *v == verb) {
        return Route::Legacy;
    }
    let explicit_replay = mode == Some("replay");
    let (mut class, mut archive, mut digest) = (None, None, None);
    let (mut admission, mut admission_sha) = (None, None);
    let (mut adjudication, mut adjudication_sha) = (None, None);
    let (mut cassette_flag, mut cassettes, mut cassette_malformed) = (false, 0usize, false);
    let mut rest = argv[2..].iter();
    let mut error = None;
    while let Some(arg) = rest.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (arg.as_str(), None),
        };
        let slot = match flag {
            "--class" => &mut class,
            "--archive" => &mut archive,
            "--archive-sha256" => &mut digest,
            "--admission" => &mut admission,
            "--admission-sha256" => &mut admission_sha,
            "--adjudication" => &mut adjudication,
            "--adjudication-sha256" => &mut adjudication_sha,
            "--cassette" => {
                cassette_flag = true;
                cassettes += 1;
                // Consume the legacy path value so syntax validation sees the
                // same shape the legacy parser would; an exact invocation is
                // refused on the flag itself, whatever follows.
                match inline {
                    Some(_) => {}
                    None => match rest.clone().next() {
                        Some(next) if !next.starts_with("--") => {
                            rest.next();
                        }
                        _ => cassette_malformed = true,
                    },
                }
                continue;
            }
            _ => {
                error.get_or_insert_with(|| format!("unexpected argument `{arg}`"));
                continue;
            }
        };
        match flag_value(flag, inline, &mut rest) {
            Ok(value) if slot.is_none() => *slot = Some(value.to_owned()),
            Ok(_) => {
                error.get_or_insert_with(|| format!("{flag} given more than once"));
            }
            Err(e) => {
                error.get_or_insert(e);
            }
        }
    }
    // Legacy `halt` keeps its cassette/seed behaviour, except that explicit
    // replay routes everything but one well-formed legacy invocation (a single
    // `--class butler|researcher`, at most one valued `--cassette`, nothing
    // else) to the strict exact path, so a duplicate, missing, unknown or
    // malformed class or an unrelated option never falls through to the legacy
    // parser (whose last `--class` wins).
    let legacy_shape = error.is_none()
        && archive.is_none()
        && digest.is_none()
        && admission.is_none()
        && admission_sha.is_none()
        && adjudication.is_none()
        && adjudication_sha.is_none()
        && cassettes <= 1
        && !cassette_malformed
        && matches!(class.as_deref(), Some("butler" | "researcher"));
    if legacy_halt && (!explicit_replay || legacy_shape) {
        if archive.is_none()
            && digest.is_none()
            && admission.is_none()
            && admission_sha.is_none()
            && adjudication.is_none()
            && adjudication_sha.is_none()
        {
            return Route::Legacy;
        }
        return Route::Usage(format!(
            "--archive/--archive-sha256/--admission/--adjudication need MAOS_INFERENCE_MODE=replay and a scored `halt` class\n{USAGE}"
        ));
    }
    let usage = |reason: String| Route::Usage(format!("{reason}\n{USAGE}"));
    if !explicit_replay {
        return usage(format!(
            "`{verb}` needs MAOS_INFERENCE_MODE=replay (got {})",
            mode.unwrap_or("unset")
        ));
    }
    if cassette_flag {
        return usage("--cassette is not accepted by exact archive replay".into());
    }
    if let Some(e) = error {
        return usage(e);
    }
    let Some(class) = class else {
        return usage("--class is required".into());
    };
    if !PAIRS.contains(&(verb, class.as_str())) {
        return usage(format!("`{verb}` does not score class `{class}`"));
    }
    let pair = |path_flag: &str,
                sha_flag: &str,
                path: Option<String>,
                sha: Option<String>|
     -> Result<Option<(PathBuf, String)>, String> {
        match (path, sha) {
            (None, None) => Ok(None),
            (Some(path), Some(sha)) => {
                let valid = sha.len() == 64
                    && sha
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    && sha.bytes().any(|b| b != b'0');
                if !valid {
                    return Err(format!(
                        "{sha_flag} must be a nonzero 64-hex lowercase digest"
                    ));
                }
                Ok(Some((PathBuf::from(path), sha)))
            }
            _ => Err(format!("{path_flag} and {sha_flag} must be given together")),
        }
    };
    let archive = match pair("--archive", "--archive-sha256", archive, digest) {
        Ok(pair) => pair,
        Err(e) => return usage(e),
    };
    let admission = match pair(
        "--admission",
        "--admission-sha256",
        admission,
        admission_sha,
    ) {
        Ok(pair) => pair,
        Err(e) => return usage(e),
    };
    let adjudication = match pair(
        "--adjudication",
        "--adjudication-sha256",
        adjudication,
        adjudication_sha,
    ) {
        Ok(pair) => pair,
        Err(e) => return usage(e),
    };
    match class.as_str() {
        "hello-spirit" | "nash" => {
            if adjudication.is_some() && class != "nash" {
                return usage("--adjudication is only accepted for `phrase --class nash`".into());
            }
            if admission.is_some() && archive.is_none() {
                return usage("--admission needs --archive and --archive-sha256".into());
            }
            if class == "nash" && admission.is_some() != adjudication.is_some() {
                return usage(
                    "--admission and --adjudication must be given together for nash".into(),
                );
            }
        }
        _ => {
            if admission.is_some() || adjudication.is_some() {
                return usage(format!(
                    "--admission/--adjudication are not accepted for class `{class}`"
                ));
            }
        }
    }
    Route::Replay(Request {
        class,
        archive,
        admission,
        adjudication,
    })
}

fn score(request: &Request) -> Result<ReplayReport, String> {
    if let Some((admission, admission_sha)) = &request.admission {
        // The route guarantees the archive (and Nash adjudication) accompany
        // an admission; scoring happens only after admission validates.
        let Some((archive, archive_sha)) = &request.archive else {
            return Err("admitted replay requires --archive and --archive-sha256".into());
        };
        fn trusted<'a>(path: &'a Path, sha256: &'a str) -> TrustedFile<'a> {
            TrustedFile { path, sha256 }
        }
        return replay_admitted(
            &request.class,
            trusted(admission, admission_sha),
            trusted(archive, archive_sha),
            request
                .adjudication
                .as_ref()
                .map(|(path, sha)| trusted(path, sha)),
        );
    }
    if let Some(blocker) = admission_error(&request.class) {
        // The blocker is named from the embedded packet alone, before any
        // archive IO: a supplied archive is never opened or consumed.
        return Err(blocker);
    }
    let Some((path, sha)) = &request.archive else {
        return Err(format!(
            "evidence unavailable for `{}`: no authentic retained archive supplied; \
             pass --archive <file> --archive-sha256 <trusted sha256 digest>\n{USAGE}",
            request.class
        ));
    };
    replay(&request.class, path, sha)
}

/// Handle `maos eval <verb> ...` for the Spirit replay surface. `None` means
/// the argv belongs to the legacy eval parsers; `Some(code)` is the exit code
/// after all output was written.
pub fn run(argv: &[String], mode: Option<&str>) -> Option<i32> {
    if argv.get(1).is_some_and(|verb| verb == "collect") {
        return Some(collect::run(&argv[2..], mode));
    }
    let request = match route(argv, mode) {
        Route::Legacy => return None,
        Route::Usage(message) => {
            eprintln!("maos eval: {message}");
            return Some(2);
        }
        Route::Replay(request) => request,
    };
    Some(match score(&request) {
        Err(message) => {
            eprintln!("maos eval: {message}");
            1
        }
        Ok(report) => match serde_json::to_string(&report) {
            Ok(line) => {
                println!("{line}");
                if report.pass() {
                    0
                } else {
                    eprintln!(
                        "maos eval: {} replay did not meet the precommitted floors",
                        request.class
                    );
                    1
                }
            }
            Err(error) => {
                eprintln!("maos eval: report serialisation failed: {error}");
                1
            }
        },
    })
}
