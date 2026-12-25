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
use super::Stop;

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
type Visit<'a> = dyn FnMut(&str, u64, &mut dyn Read) -> Result<Flow, Stop> + 'a;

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

fn unusable(path: &Path, why: impl std::fmt::Display) -> Stop {
    Stop::Unusable(format!("cannot read {}: {why}", path.display()))
}

impl Container {
    /// A directory, or a file that starts like a gzip stream or a ustar archive.
    pub(super) fn open(path: &Path, limits: Limits) -> Result<Self, Stop> {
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
        } else if head.get(257..262) == Some(b"ustar".as_slice()) {
            Form::Tar
        } else {
            return Err(Stop::Unusable(format!(
                "{} is neither a directory nor a tar or tar.gz evidence bundle",
                path.display()
            )));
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
        f: &mut dyn FnMut(&str, &mut dyn Read) -> Result<Flow, Stop>,
    ) -> Result<(), Stop> {
        let limits = self.limits;
        let (mut members, mut total) = (0u64, 0u64);
        let mut counted = |name: &str, size: u64, reader: &mut dyn Read| -> Result<Flow, Stop> {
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
                visit_tar(&self.path, BufReader::new(file), f)
            }
            Form::TarGz => {
                let file = File::open(&self.path).map_err(|e| unusable(&self.path, e))?;
                visit_tar(
                    &self.path,
                    flate2::read::GzDecoder::new(BufReader::new(file)),
                    f,
                )
            }
        }
    }

    /// Every member with its digest and size, in one pass.
    pub(super) fn inventory(&self) -> Result<BTreeMap<String, Member>, Stop> {
        let mut out = BTreeMap::new();
        self.visit(&mut |name, reader| {
            let (digest, bytes) = digest_stream(reader).map_err(|e| unusable(&self.path, e))?;
            if out
                .insert(name.to_owned(), Member { digest, bytes })
                .is_some()
            {
                return Err(Stop::Unusable(format!(
                    "{}: the member {name} appears twice",
                    self.path.display()
                )));
            }
            Ok(Flow::Continue)
        })?;
        Ok(out)
    }

    /// The bytes of member `name`, or `None` when the container has none. A member above `cap`
    /// bytes is an error.
    pub(super) fn read(&self, name: &str) -> Result<Option<Vec<u8>>, Stop> {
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
        f: &mut dyn FnMut(&[u8]) -> Result<(), Stop>,
    ) -> Result<bool, Stop> {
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
                if line.last() == Some(&b'\n') {
                    line.pop();
                }
                self.limits.check_json(&line, name)?;
                f(&line)?;
            }
            Ok(Flow::Stop)
        })?;
        Ok(present)
    }
}

fn visit_dir(dir: &Path, prefix: &str, f: &mut Visit<'_>) -> Result<Flow, Stop> {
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
            if let Flow::Stop = visit_dir(&path, &format!("{name}/"), f)? {
                return Ok(Flow::Stop);
            }
        } else if meta.is_file() {
            let mut file = File::open(&path).map_err(|e| unusable(&path, e))?;
            if let Flow::Stop = f(&name, meta.len(), &mut file)? {
                return Ok(Flow::Stop);
            }
        } else {
            return Err(Stop::Unusable(format!(
                "{} is a link or a special file, not a bundle member",
                path.display()
            )));
        }
    }
    Ok(Flow::Continue)
}

fn visit_tar<R: Read>(path: &Path, reader: R, f: &mut Visit<'_>) -> Result<(), Stop> {
    let mut archive = tar::Archive::new(reader);
    for entry in archive.entries().map_err(|e| unusable(path, e))? {
        let mut entry = entry.map_err(|e| unusable(path, e))?;
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            continue;
        }
        if !kind.is_file() {
            return Err(Stop::Unusable(format!(
                "{}: an archive member that is not a regular file",
                path.display()
            )));
        }
        let name = entry
            .path()
            .map_err(|e| unusable(path, e))?
            .to_string_lossy()
            .into_owned();
        let name = name.strip_prefix("./").unwrap_or(&name).to_owned();
        if name.starts_with('/') || name.split('/').any(|part| part == "..") {
            return Err(Stop::Unusable(format!(
                "{}: the member name {name} leaves the bundle",
                path.display()
            )));
        }
        if let Flow::Stop = f(&name, entry.size(), &mut entry)? {
            break;
        }
    }
    Ok(())
}
