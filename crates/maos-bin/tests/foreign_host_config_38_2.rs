//! Story 38.2 — the operator's grants to foreign agents, read from the Host file.
use std::path::{Path, PathBuf};

use maos_bin::host_config::{HostConfig, HostConfigError};

struct Host {
    _dir: tempfile::TempDir,
    home: PathBuf,
    file: PathBuf,
    work: PathBuf,
}

/// A user home with credentials, a directory to grant and a Host file beside it.
fn host() -> Host {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let home = root.join("home");
    let work = root.join("work");
    for made in [home.join(".ssh/keys"), work.clone(), root.join("conf")] {
        std::fs::create_dir_all(made).unwrap();
    }
    let file = root.join("conf/host.toml");
    Host {
        _dir: dir,
        home,
        file,
        work,
    }
}

impl Host {
    fn load(&self, body: &str) -> Result<HostConfig, HostConfigError> {
        std::fs::write(&self.file, format!("[host]\n{body}")).unwrap();
        let home = self.home.display().to_string();
        HostConfig::load_with(&self.file, &|name| (name == "HOME").then(|| home.clone()))
    }

    fn root(&self, path: &Path, mode: &str) -> Result<HostConfig, HostConfigError> {
        self.load(&format!(
            "[host.foreign_fs_roots]\nwork = {{ path = {:?}, mode = {mode:?} }}\n",
            path.display().to_string()
        ))
    }
}

fn refused(loaded: Result<HostConfig, HostConfigError>, code: &str, says: &str) {
    let error = loaded
        .err()
        .unwrap_or_else(|| panic!("accepted, wanted {says:?}"));
    assert_eq!(error.kind.as_str(), code, "{}", error.detail);
    assert!(
        error.detail.contains(says),
        "{:?} lacks {says:?}",
        error.detail
    );
}

#[test]
fn absent_grants_nothing_and_a_granted_table_is_read_back() {
    let host = host();
    let none = host.load("").unwrap();
    assert!(none.foreign_grants().root("work").is_none());
    assert!(!none.foreign_grants().is_free_tool("echo"));

    let granted = host
        .load(&format!(
            "foreign_agents = true\n[host.foreign_fs_roots]\nwork = {{ path = {:?}, mode = \"rw\" }}\n\
             [host.foreign_tools]\necho = {{ cost = \"free\" }}\n",
            host.work.display().to_string()
        ))
        .unwrap();
    let root = granted.foreign_grants().root("work").unwrap();
    assert_eq!(
        (root.path.as_path(), root.writable),
        (host.work.as_path(), true)
    );
    assert!(granted.foreign_grants().is_free_tool("echo"));
    assert!(
        !host
            .root(&host.work, "ro")
            .unwrap()
            .foreign_grants()
            .root("work")
            .unwrap()
            .writable
    );
}

#[test]
fn the_switch_takes_only_true() {
    refused(
        host().load("foreign_agents = false\n"),
        "host_config_setting",
        "takes only true",
    );
    refused(
        host().load("foreign_operation_id_header = false\n"),
        "host_config_setting",
        "takes only true",
    );
    host().load("foreign_operation_id_header = true\n").unwrap();
}

#[test]
fn a_provider_endpoint_is_declared_once_however_it_is_spelled() {
    let table = |entries: &str| host().load(&format!("[host.foreign_providers]\n{entries}"));
    let one = table("\"api.example:443\" = \"anthropic\"\n").unwrap();
    assert_eq!(one.foreign_providers().len(), 1);
    refused(
        table("\"api.example:443\" = \"anthropic\"\n\"api.example:0443\" = \"openai\"\n"),
        "host_config_foreign",
        "the table already has",
    );
}

#[test]
fn a_root_equal_to_containing_or_inside_a_protected_path_is_refused() {
    let host = host();
    let root = host.home.parent().unwrap().to_path_buf();
    let link = root.join("link");
    std::os::unix::fs::symlink(host.home.join(".ssh"), &link).unwrap();
    for (path, why) in [
        (host.home.join(".ssh"), "equals a credential directory"),
        (host.home.join(".ssh/keys"), "lies inside one"),
        (host.home.clone(), "contains one"),
        (root.join("conf"), "contains the Host file"),
        (link, "is a link to a credential directory"),
        (PathBuf::from("/"), "contains everything"),
        (PathBuf::from("/etc"), "is the system configuration"),
    ] {
        let loaded = host.root(&path, "ro");
        assert!(loaded.is_err(), "a root that {why} was granted");
        refused(loaded, "host_config_foreign", "overlaps the protected path");
    }
}

#[test]
fn a_data_root_named_by_the_host_file_is_protected() {
    let host = host();
    let loaded = host.load(&format!(
        "home = {0:?}\n[host.foreign_fs_roots]\nwork = {{ path = {0:?}, mode = \"ro\" }}\n",
        host.work.display().to_string()
    ));
    refused(loaded, "host_config_foreign", "overlaps the protected path");
}

#[test]
fn a_root_that_is_not_an_existing_directory_is_refused() {
    let host = host();
    std::fs::write(host.work.join("file"), b"x").unwrap();
    for (path, says) in [
        (PathBuf::from("work"), "not an absolute path"),
        (host.work.join("gone"), "entity not found"),
        (host.work.join("file"), "not a directory"),
    ] {
        refused(host.root(&path, "ro"), "host_config_foreign", says);
    }
}

#[test]
fn a_bad_name_mode_key_or_cost_is_refused() {
    let host = host();
    let work = host.work.display().to_string();
    for (body, says) in [
        (
            format!("[host.foreign_fs_roots]\n\"a/b\" = {{ path = {work:?}, mode = \"ro\" }}\n"),
            "a name is",
        ),
        (
            format!("[host.foreign_fs_roots]\nwork = {{ path = {work:?}, mode = \"rwx\" }}\n"),
            "host.foreign_fs_roots",
        ),
        (
            format!(
                "[host.foreign_fs_roots]\nwork = {{ path = {work:?}, mode = \"ro\", more = 1 }}\n"
            ),
            "more",
        ),
        ("foreign_fs_roots = 1\n".to_owned(), "is a table of names"),
        (
            "[host.foreign_tools]\n\"Echo\" = { cost = \"free\" }\n".to_owned(),
            "a tool name is",
        ),
        (
            "[host.foreign_tools]\necho = { cost = \"cheap\" }\n".to_owned(),
            "host.foreign_tools",
        ),
        (
            "[host.foreign_tools]\necho = { cost = \"free\", server = \"web\" }\n".to_owned(),
            "server and tool are given together",
        ),
        (
            "[host.foreign_tools]\necho = { cost = \"free\", server = \"mine\", tool = \"echo\" }\n"
                .to_owned(),
            "server is one of",
        ),
    ] {
        refused(host.load(&body), "host_config_foreign", says);
    }
}

#[test]
fn a_root_inside_a_writable_root_is_refused() {
    let host = host();
    std::fs::create_dir_all(host.work.join("sub")).unwrap();
    refused(
        host.load(&format!(
            "[host.foreign_fs_roots]\nwork = {{ path = {:?}, mode = \"rw\" }}\nsub = {{ path = {:?}, mode = \"ro\" }}\n",
            host.work.display().to_string(),
            host.work.join("sub").display().to_string()
        )),
        "host_config_foreign",
        "lies inside the writable root",
    );
}

#[test]
fn a_root_holding_this_program_is_refused() {
    let host = host();
    let own = std::env::current_exe().unwrap();
    refused(
        host.root(own.parent().unwrap(), "rw"),
        "host_config_foreign",
        "overlaps the protected path",
    );
}
