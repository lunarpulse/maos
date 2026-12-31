#![cfg(all(unix, feature = "network"))]

//! Story 38.7 — the paths a foreign agent may name and what the Host reaches for them: the form of a path, links,
//! a directory swapped after it was named, protected roots, sizes and the read window.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use maos_bin::foreign::files::{
    Roots, CODE_FILE, CODE_PATH, CODE_READ_ONLY, CODE_ROOT, CODE_SIZE, MAX_CONTENT,
};
use maos_bin::foreign::gate::GrantedRoot;

struct Tree {
    dir: tempfile::TempDir,
}

impl Tree {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for sub in ["rw/sub", "ro", "outside"] {
            std::fs::create_dir_all(dir.path().join(sub)).unwrap();
        }
        std::fs::write(dir.path().join("outside/secret"), "secret").unwrap();
        std::fs::write(dir.path().join("rw/sub/a.txt"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(dir.path().join("ro/b.txt"), "b").unwrap();
        Self { dir }
    }

    fn path(&self, sub: &str) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join(sub)
    }

    fn granted(&self) -> Vec<GrantedRoot> {
        [("work", "rw", true), ("docs", "ro", false)]
            .map(|(name, sub, write)| GrantedRoot {
                name: name.into(),
                path: self.path(sub),
                write,
            })
            .into()
    }

    fn roots(&self) -> Roots {
        Roots::open(&self.granted(), Vec::new()).unwrap()
    }

    fn secret_untouched(&self) {
        assert_eq!(
            std::fs::read_to_string(self.path("outside/secret")).unwrap(),
            "secret"
        );
    }
}

fn read(roots: &Roots, path: &str) -> Result<String, &'static str> {
    roots.read(&roots.name(path)?, None, None)
}

fn write(roots: &Roots, path: &str, content: &str) -> Result<(), &'static str> {
    roots.write(&roots.name(path)?, content)
}

#[test]
fn only_a_path_under_a_granted_root_names_a_file() {
    let tree = Tree::new();
    let roots = tree.roots();
    assert!(roots.readable() && roots.writable());
    for path in [
        "/etc/passwd",
        "/tmp/other/x",
        "/tmp/roots/work",
        "/tmp/roots/work/",
        "/tmp/roots/none/x",
        "/tmp/roots/work/../docs/b.txt",
        "/tmp/roots/work/sub/../../outside/secret",
        "/tmp/roots/work//a",
        "/tmp/roots/work/./a",
        "tmp/roots/work/a",
    ] {
        assert_eq!(roots.name(path).err(), Some(CODE_PATH), "{path}");
    }
}

#[test]
fn a_link_is_never_followed_out_of_a_root() {
    let tree = Tree::new();
    symlink(tree.path("outside"), tree.path("rw/out")).unwrap();
    symlink(tree.path("outside/secret"), tree.path("rw/secret")).unwrap();
    let roots = tree.roots();
    for path in ["/tmp/roots/work/out/secret", "/tmp/roots/work/secret"] {
        assert!(read(&roots, path).is_err(), "{path}");
        assert!(write(&roots, path, "x").is_err(), "{path}");
    }
    tree.secret_untouched();
}

#[test]
fn a_directory_swapped_after_the_file_was_named_cannot_redirect_the_write() {
    let tree = Tree::new();
    let roots = tree.roots();
    let named = roots.name("/tmp/roots/work/sub/secret").unwrap();
    roots.may_write(&named, "x").unwrap();
    std::fs::rename(tree.path("rw/sub"), tree.path("rw/sub.old")).unwrap();
    symlink(tree.path("outside"), tree.path("rw/sub")).unwrap();
    assert_eq!(roots.write(&named, "x"), Err(CODE_PATH));
    tree.secret_untouched();
    // The root itself replaced: the held directory is no longer what the name reaches.
    std::fs::rename(tree.path("rw"), tree.path("rw.old")).unwrap();
    std::fs::create_dir_all(tree.path("rw/sub")).unwrap();
    assert_eq!(roots.write(&named, "x"), Err(CODE_ROOT));
    assert!(!tree.path("rw/sub/secret").exists());
    tree.secret_untouched();
}

#[test]
fn a_root_that_reaches_a_protected_path_is_refused_at_open_and_at_use() {
    let tree = Tree::new();
    for protected in [tree.path("rw"), tree.path("rw/sub"), tree.path("")] {
        assert_eq!(
            Roots::open(&tree.granted(), vec![protected.clone()]).err(),
            Some(CODE_ROOT),
            "{}",
            protected.display()
        );
    }
    // A protected path that appears beneath a root after it was opened.
    let later = tree.path("rw/later");
    let roots = Roots::open(&tree.granted(), vec![later.clone()]);
    assert_eq!(roots.err(), Some(CODE_ROOT));
    assert!(!Path::new(&later).exists());
}

#[test]
fn a_write_needs_a_writable_root_an_existing_directory_and_fits_the_bound() {
    let tree = Tree::new();
    let roots = tree.roots();
    assert_eq!(
        write(&roots, "/tmp/roots/docs/b.txt", "x"),
        Err(CODE_READ_ONLY)
    );
    assert_eq!(std::fs::read_to_string(tree.path("ro/b.txt")).unwrap(), "b");
    assert_eq!(
        write(&roots, "/tmp/roots/work/missing/new", "x"),
        Err(CODE_PATH)
    );
    assert!(!tree.path("rw/missing").exists());
    let big = "x".repeat(MAX_CONTENT + 1);
    assert_eq!(
        write(&roots, "/tmp/roots/work/sub/a.txt", &big),
        Err(CODE_SIZE)
    );
    assert_eq!(
        read(&roots, "/tmp/roots/work/sub/a.txt").unwrap(),
        "one\ntwo\nthree\n"
    );
    write(&roots, "/tmp/roots/work/sub/new", "made").unwrap();
    assert_eq!(
        std::fs::read_to_string(tree.path("rw/sub/new")).unwrap(),
        "made"
    );
    // A shorter content replaces the whole file.
    write(&roots, "/tmp/roots/work/sub/a.txt", "z").unwrap();
    assert_eq!(
        std::fs::read_to_string(tree.path("rw/sub/a.txt")).unwrap(),
        "z"
    );
    std::fs::write(tree.path("rw/big"), &big).unwrap();
    assert_eq!(read(&roots, "/tmp/roots/work/big"), Err(CODE_SIZE));
    assert_eq!(read(&roots, "/tmp/roots/work/sub"), Err(CODE_FILE));
}

#[test]
fn a_read_window_is_honoured() {
    let tree = Tree::new();
    let roots = tree.roots();
    let named = roots.name("/tmp/roots/work/sub/a.txt").unwrap();
    let window = |line, limit| roots.read(&named, line, limit).unwrap();
    assert_eq!(window(Some(2), None), "two\nthree\n");
    assert_eq!(window(None, Some(1)), "one\n");
    assert_eq!(window(Some(3), Some(5)), "three\n");
    assert_eq!(window(Some(9), None), "");
}

#[test]
fn a_write_replaces_the_file_and_leaves_its_other_names_alone() {
    let tree = Tree::new();
    std::fs::hard_link(tree.path("outside/secret"), tree.path("rw/linked")).unwrap();
    let roots = tree.roots();
    write(&roots, "/tmp/roots/work/linked", "new").unwrap();
    assert_eq!(
        std::fs::read_to_string(tree.path("rw/linked")).unwrap(),
        "new"
    );
    tree.secret_untouched();
    let left: Vec<_> = std::fs::read_dir(tree.path("rw"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with(".maos-write-"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_path_that_could_mislead_who_reads_it_is_refused() {
    let tree = Tree::new();
    let roots = tree.roots();
    for name in ["a\nb", "a\u{202e}txt.sh", "a\u{200b}b", "a\u{7}"] {
        let path = format!("/tmp/roots/work/{name}");
        assert_eq!(roots.name(&path).err(), Some(CODE_PATH), "{name:?}");
    }
}
