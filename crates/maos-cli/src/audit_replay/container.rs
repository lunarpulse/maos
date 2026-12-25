//! The three container forms of an evidence bundle (`evidence_bundle.container`): a directory, a
//! tar and a tar.gz, read without extracting anything to disk.
//!
//! Every read walks the container once: a member is found by name and read as it streams, so a
//! `rows.jsonl` of any size is never held whole. A tar is read in order, so a second read of the
//! same container starts again at the top; replay reads each member it needs once or twice.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use maos_tlog::bundle::digest_stream;

use super::limits::{over, Limits};
use super::Early;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Directory,
    Tar,
    TarGz,
}

/// What a member holds: its SHA-256 and byte count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Member {
    pub digest: [u8; 32],
    pub bytes: u64,
}

/// What a walk of the container calls for each member: name, size, reader.
type Visit<'a> = dyn FnMut(&str, u64, &mut dyn Read) -> Result<Flow, Early> + 'a;

enum Flow {
    Continue,
    Stop,
}

/// A bundle on disk.
#[derive(Debug)]
pub(super) struct Container {
    path: PathBuf,
    form: Form,
    limits: Limits,
}

fn unusable(path: &Path, why: impl std::fmt::Display) -> Early {
    Early::new(2, format!("cannot read {}: {why}", path.display()))
}

impl Container {
    /// A directory, or a file that starts like a gzip stream or a ustar archive.
    pub(super) fn open(path: &Path, limits: Limits) -> Result<Self, Early> {
        if path.is_dir() {
            return Ok(Self {
                path: path.to_path_buf(),
                form: Form::Directory,
                limits,
            });
        }
        let mut head = Vec::with_capacity(512);
        File::open(path)
            .and_then(|file| file.take(512).read_to_end(&mut head))
            .map_err(|e| unusable(path, e))?;
        let form = if head.starts_with(&[0x1f, 0x8b]) {
            Form::TarGz
        } else if Self::is_archive(&head) {
            Form::Tar
        } else {
            return Err(Early::new(
                2,
                format!(
                    "{} is neither a directory nor a tar or tar.gz evidence bundle",
                    path.display()
                ),
            ));
        };
        Ok(Self {
            path: path.to_path_buf(),
            form,
            limits,
        })
    }

    pub(super) fn limits(&self) -> Limits {
        self.limits
    }

    /// Whether `path` names an archive this module reads (a file that starts like one).
    pub(super) fn is_archive(head: &[u8]) -> bool {
        head.starts_with(&[0x1f, 0x8b]) || head.get(257..262) == Some(b"ustar".as_slice())
    }

    fn visit(
        &self,
        f: &mut dyn FnMut(&str, &mut dyn Read) -> Result<Flow, Early>,
    ) -> Result<(), Early> {
        let limits = self.limits;
        let (mut members, mut total) = (0u64, 0u64);
        let mut counted = |name: &str, size: u64, reader: &mut dyn Read| -> Result<Flow, Early> {
            members += 1;
            total = total.saturating_add(size);
            if members > limits.tar_members {
                return Err(over(format!("more than {} members", limits.tar_members)));
            }
            if size > limits.member_bytes {
                return Err(over(format!(
                    "{name} is larger than {} bytes",
                    limits.member_bytes
                )));
            }
            if total > limits.total_bytes {
                return Err(over(format!(
                    "the members hold more than {} bytes",
                    limits.total_bytes
                )));
            }
            f(name, reader)
        };
        let f = &mut counted;
        match self.form {
            Form::Directory => visit_dir(&self.path, "", f).map(|_| ()),
            Form::Tar => {
                let file = File::open(&self.path).map_err(|e| unusable(&self.path, e))?;
                visit_tar(&self.path, &mut BufReader::new(file), &self.limits, f).map(|_| ())
            }
            Form::TarGz => {
                let file = File::open(&self.path).map_err(|e| unusable(&self.path, e))?;
                let mut raw = BufReader::new(file);
                let complete = {
                    let mut gz = flate2::bufread::GzDecoder::new(&mut raw);
                    visit_tar(&self.path, &mut gz, &self.limits, f)?
                };
                // A gzip file holds exactly one member: nothing may follow it.
                if complete
                    && !raw
                        .fill_buf()
                        .map_err(|e| unusable(&self.path, e))?
                        .is_empty()
                {
                    return Err(unusable(
                        &self.path,
                        "gzip holds more than one member or data after its member",
                    ));
                }
                Ok(())
            }
        }
    }

    /// Every member with its digest and size, in one pass.
    pub(super) fn inventory(&self) -> Result<BTreeMap<String, Member>, Early> {
        let mut out = BTreeMap::new();
        self.visit(&mut |name, reader| {
            let (digest, bytes) = digest_stream(reader).map_err(|e| unusable(&self.path, e))?;
            if out
                .insert(name.to_owned(), Member { digest, bytes })
                .is_some()
            {
                return Err(Early::new(
                    2,
                    format!("{}: the member {name} appears twice", self.path.display()),
                ));
            }
            Ok(Flow::Continue)
        })?;
        Ok(out)
    }

    /// The bytes of member `name`, or `None` when the container has none. A member above `cap`
    /// bytes is an error.
    pub(super) fn read(&self, name: &str) -> Result<Option<Vec<u8>>, Early> {
        let cap = self.limits.document_bytes;
        let mut found = None;
        self.visit(&mut |member, reader| {
            if member != name {
                return Ok(Flow::Continue);
            }
            let mut bytes = Vec::new();
            reader
                .take(cap + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| unusable(&self.path, e))?;
            if bytes.len() as u64 > cap {
                return Err(over(format!(
                    "{name} is larger than {cap} bytes, the most replay reads whole"
                )));
            }
            found = Some(bytes);
            Ok(Flow::Stop)
        })?;
        Ok(found)
    }

    /// Call `f` with each line of member `name` (without its LF), in order. Returns whether the
    /// member exists. A line above the `line_bytes` limit is an error.
    pub(super) fn lines(
        &self,
        name: &str,
        f: &mut dyn FnMut(&[u8]) -> Result<(), Early>,
    ) -> Result<bool, Early> {
        let mut present = false;
        self.visit(&mut |member, reader| {
            if member != name {
                return Ok(Flow::Continue);
            }
            present = true;
            let mut reader = BufReader::new(reader);
            let mut line = Vec::new();
            loop {
                line.clear();
                let n = (&mut reader)
                    .take(self.limits.line_bytes as u64 + 1)
                    .read_until(b'\n', &mut line)
                    .map_err(|e| unusable(&self.path, e))?;
                if n == 0 {
                    break;
                }
                if line.len() > self.limits.line_bytes {
                    return Err(over(format!(
                        "a line of {name} is longer than {} bytes",
                        self.limits.line_bytes
                    )));
                }
                if line.pop() != Some(b'\n') {
                    return Err(unusable(
                        &self.path,
                        format!("{name}: the last line is not closed by LF"),
                    ));
                }
                self.limits.check_json(&line, name)?;
                self.limits.check_strict(&line, name)?;
                f(&line)?;
            }
            Ok(Flow::Stop)
        })?;
        Ok(present)
    }
}

fn visit_dir(dir: &Path, prefix: &str, f: &mut Visit<'_>) -> Result<Flow, Early> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| unusable(dir, e))?
        .collect::<Result<_, _>>()
        .map_err(|e| unusable(dir, e))?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        let meta = std::fs::symlink_metadata(&path).map_err(|e| unusable(&path, e))?;
        if meta.is_dir() {
            if !prefix.is_empty() || name != "manifests" {
                return Err(unusable(&path, "a directory in the bundle"));
            }
            if let Flow::Stop = visit_dir(&path, &format!("{name}/"), f)? {
                return Ok(Flow::Stop);
            }
        } else if meta.is_file() {
            if !allowed_member(&name) {
                return Err(unusable(&path, "a name outside the allow-list"));
            }
            let mut file = File::open(&path).map_err(|e| unusable(&path, e))?;
            if let Flow::Stop = f(&name, meta.len(), &mut file)? {
                return Ok(Flow::Stop);
            }
        } else {
            return Err(Early::new(
                2,
                format!(
                    "{} is a link or a special file, not a bundle member",
                    path.display()
                ),
            ));
        }
    }
    Ok(Flow::Continue)
}

/// The member names a bundle may hold (`verifier.allow_list`).
pub(super) fn allowed_member(name: &str) -> bool {
    matches!(
        name,
        "evidence.json"
            | "evidence.json.sig"
            | "checkpoint.note"
            | "rows.jsonl"
            | "receipts.jsonl"
            | "unreceipted.jsonl"
            | "earlier.note"
            | "consistency.json"
            | "audit-bundle.v1.json"
    ) || name
        .strip_prefix("manifests/")
        .and_then(|rest| rest.strip_suffix(".manifest.json"))
        .is_some_and(|seq| seq.len() == 10 && seq.bytes().all(|b| b.is_ascii_digit()))
}

fn octal(field: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(field).ok()?;
    let trimmed = text.trim_matches(|c| c == '\0' || c == ' ');
    if trimmed.is_empty() || !trimmed.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
        return None;
    }
    u64::from_str_radix(trimmed, 8).ok()
}

/// `(name, size)` of a ustar header block of a regular file; every other entry type, extension
/// header or malformed field is refused here, before any body is read (the verifier's `tar_header`).
fn tar_header(block: &[u8; 512]) -> Result<(String, u64), &'static str> {
    let checksum = octal(&block[148..156]).ok_or("tar header checksum is not octal")?;
    let sum: u64 = block[..148].iter().map(|b| u64::from(*b)).sum::<u64>()
        + 256
        + block[156..].iter().map(|b| u64::from(*b)).sum::<u64>();
    if checksum != sum {
        return Err("tar header checksum differs");
    }
    if &block[257..262] != b"ustar" {
        return Err("tar header is not ustar");
    }
    if !matches!(block[156], b'0' | 0) {
        return Err("a tar entry that is not a regular file");
    }
    let size_field = &block[124..135];
    if size_field.len() != 11
        || !size_field.iter().all(|b| (b'0'..=b'7').contains(b))
        || !matches!(block[135], 0 | b' ')
    {
        return Err("tar entry size is not an 11-digit octal ustar field");
    }
    let size = octal(size_field).ok_or("tar entry size is not octal")?;
    let cstr = |bytes: &[u8]| -> String {
        bytes
            .iter()
            .take_while(|b| **b != 0)
            .map(|b| char::from(*b))
            .collect()
    };
    let (name, prefix) = (cstr(&block[0..100]), cstr(&block[345..500]));
    Ok((
        if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        },
        size,
    ))
}

/// Walk a ustar stream with the verifier's own rules: regular files only, names on the allow-list,
/// no repeated name, two zero blocks and then only zero bytes. Returns whether the whole archive
/// was read (the end checks ran).
fn visit_tar<R: Read>(
    path: &Path,
    reader: &mut R,
    limits: &Limits,
    f: &mut Visit<'_>,
) -> Result<bool, Early> {
    let bad = |why: &str| unusable(path, why);
    let mut seen = std::collections::HashSet::new();
    // Bytes read so far: the padding after the end marker is bounded as the verifier bounds it.
    let mut consumed = 0u64;
    loop {
        let mut block = [0u8; 512];
        reader
            .read_exact(&mut block)
            .map_err(|_| bad("the tar archive is cut or has no end marker"))?;
        consumed += 512;
        if block.iter().all(|b| *b == 0) {
            break;
        }
        let (name, size) = tar_header(&block).map_err(bad)?;
        if !allowed_member(&name) {
            return Err(bad("a member name outside the allow-list"));
        }
        if !seen.insert(name.clone()) {
            return Err(bad("a repeated member name"));
        }
        let mut body = (&mut *reader).take(size);
        if let Flow::Stop = f(&name, size, &mut body)? {
            return Ok(false);
        }
        std::io::copy(&mut body, &mut std::io::sink()).map_err(|e| unusable(path, e))?;
        if body.limit() != 0 {
            return Err(bad("the tar archive is cut inside a member"));
        }
        let pad = usize::try_from((512 - size % 512) % 512).unwrap_or(0);
        reader
            .read_exact(&mut block[..pad])
            .map_err(|_| bad("the tar archive is cut inside a member"))?;
        consumed = consumed.saturating_add(size).saturating_add(pad as u64);
    }
    let mut rest = 0u64;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buffer).map_err(|e| unusable(path, e))?;
        if n == 0 {
            break;
        }
        if buffer[..n].iter().any(|b| *b != 0) {
            return Err(bad("data after the end of the tar archive"));
        }
        rest += n as u64;
        if consumed.saturating_add(rest) > limits.total_bytes.saturating_add(1 << 20) {
            return Err(over("padding after the archive is too long"));
        }
    }
    if rest < 512 {
        return Err(bad("the tar archive has no end marker"));
    }
    Ok(true)
}
