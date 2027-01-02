#![cfg(all(unix, feature = "network"))]

//! Story 38.7 — the paths a foreign agent may name and what the Host reaches for them: the form of a path, links,
//! a directory swapped after it was named, protected roots, sizes and the read window.

use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;

use maos_bin::foreign::files::{
    anchored_for, Roots, CODE_FILE, CODE_LINKED, CODE_PATH, CODE_READ_ONLY, CODE_ROOT, CODE_SHARED,
    CODE_SIZE, MAX_CONTENT,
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
        for sub in ["rw", "rw/sub", "ro"] {
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(dir.path().join(sub), mode).unwrap();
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

    /// What a write left behind in `sub`.
    fn staged(&self, sub: &str) -> Vec<String> {
        std::fs::read_dir(self.path(sub))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.starts_with(".maos-write-"))
            .collect()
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
    let named = roots.name(path)?;
    roots.publish(&named, roots.stage(&named, content)?, || Ok(()))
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
    let staged = roots.stage(&named, "x").unwrap();
    std::fs::rename(tree.path("rw/sub"), tree.path("rw/sub.old")).unwrap();
    symlink(tree.path("outside"), tree.path("rw/sub")).unwrap();
    assert_eq!(roots.publish(&named, staged, || Ok(())), Err(CODE_PATH));
    assert_eq!(roots.stage(&named, "x").err(), Some(CODE_PATH));
    tree.secret_untouched();
    // Another real directory under the name is not the one the bytes were staged beside.
    std::fs::remove_file(tree.path("rw/sub")).unwrap();
    std::fs::rename(tree.path("rw/sub.old"), tree.path("rw/sub")).unwrap();
    let staged = roots.stage(&named, "x").unwrap();
    std::fs::rename(tree.path("rw/sub"), tree.path("rw/sub.old")).unwrap();
    std::fs::create_dir(tree.path("rw/sub")).unwrap();
    assert_eq!(roots.publish(&named, staged, || Ok(())), Err(CODE_PATH));
    for sub in ["rw/sub", "rw/sub.old"] {
        assert!(!tree.path(sub).join("secret").exists());
        assert!(tree.staged(sub).is_empty(), "{sub}");
    }
    // The root itself replaced: the held directory is no longer what the name reaches.
    std::fs::rename(tree.path("rw"), tree.path("rw.old")).unwrap();
    std::fs::create_dir_all(tree.path("rw/sub")).unwrap();
    assert_eq!(roots.stage(&named, "x").err(), Some(CODE_ROOT));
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
    // A protected path that does not exist yet counts as much.
    let later = tree.path("rw/later");
    let roots = Roots::open(&tree.granted(), vec![later]);
    assert_eq!(roots.err(), Some(CODE_ROOT));
    // At use: the root's name now leads into a protected path.
    let roots = Roots::open(&tree.granted(), vec![tree.path("outside")]).unwrap();
    std::fs::rename(tree.path("rw"), tree.path("rw.old")).unwrap();
    symlink(tree.path("outside"), tree.path("rw")).unwrap();
    assert_eq!(read(&roots, "/tmp/roots/work/secret"), Err(CODE_ROOT));
    assert_eq!(write(&roots, "/tmp/roots/work/secret", "x"), Err(CODE_ROOT));
    tree.secret_untouched();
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
    // The same name cannot be read: what it holds lies outside the grant too.
    assert_eq!(read(&roots, "/tmp/roots/work/linked"), Err(CODE_LINKED));
    write(&roots, "/tmp/roots/work/linked", "new").unwrap();
    assert_eq!(read(&roots, "/tmp/roots/work/linked").unwrap(), "new");
    assert_eq!(
        std::fs::read_to_string(tree.path("rw/linked")).unwrap(),
        "new"
    );
    tree.secret_untouched();
    assert!(tree.staged("rw").is_empty());
}

#[test]
fn a_path_that_could_mislead_who_reads_it_is_refused() {
    let tree = Tree::new();
    let roots = tree.roots();
    for name in [
        "a\nb",
        "a\u{202e}txt.sh",
        "a\u{200b}b",
        "a\u{7}",
        "a\u{2028}b",
        "a\u{2029}b",
    ] {
        let path = format!("/tmp/roots/work/{name}");
        assert_eq!(roots.name(&path).err(), Some(CODE_PATH), "{name:?}");
    }
}

/// The bytes wait where only this user can go, so no other writer can put different ones under the name.
#[test]
fn staged_bytes_are_private_and_gone_when_not_published() {
    let tree = Tree::new();
    let roots = tree.roots();
    let named = roots.name("/tmp/roots/work/sub/new").unwrap();
    let staged = roots.stage(&named, "x").unwrap();
    let left = tree.staged("rw/sub");
    assert_eq!(left.len(), 1);
    let found = std::fs::symlink_metadata(tree.path("rw/sub").join(&left[0])).unwrap();
    assert!(found.is_dir());
    assert_eq!(found.permissions().mode() & 0o777, 0o700);
    assert!(!tree.path("rw/sub/new").exists());
    drop(staged);
    assert!(tree.staged("rw/sub").is_empty());
}

/// A directory another user may rename could carry the write away: nothing is written into it.
#[test]
fn a_directory_others_may_change_takes_no_write() {
    let tree = Tree::new();
    let roots = tree.roots();
    let mode = |sub: &str, mode| {
        std::fs::set_permissions(tree.path(sub), std::fs::Permissions::from_mode(mode)).unwrap();
    };
    for (shared, by) in [("rw", 0o777), ("rw/sub", 0o777), ("rw/sub", 0o775)] {
        mode(shared, by);
        let refused = write(&roots, "/tmp/roots/work/sub/a.txt", "x");
        assert_eq!(refused, Err(CODE_SHARED), "{shared}");
        mode(shared, 0o755);
    }
    write(&roots, "/tmp/roots/work/sub/a.txt", "x").unwrap();
}

/// The operator reads one line in which two paths never look alike, and no longer than a path may be.
#[test]
fn what_is_shown_of_a_write_is_one_bounded_unambiguous_line() {
    let tree = Tree::new();
    let roots = tree.roots();
    let long = "n".repeat(256);
    let deep = ["d".repeat(250).as_str(); 5].join("/");
    for path in [long, deep] {
        let path = format!("/tmp/roots/work/{path}");
        assert_eq!(roots.name(&path).err(), Some(CODE_PATH));
    }
    let shown = |name: &str| {
        let named = roots.name(&format!("/tmp/roots/work/{name}")).unwrap();
        roots.shown(&named, 5)
    };
    let plain = shown("a\"b\\c");
    assert!(plain.starts_with("write 5 bytes to \"/"), "{plain}");
    assert!(plain.ends_with("/rw/a\\\"b\\\\c\""), "{plain}");
    // The same look, composed and decomposed.
    let (one, two) = (shown("\u{e9}"), shown("e\u{301}"));
    assert!(
        one.contains("\\u{e9}") && two.contains("e\\u{301}"),
        "{one} {two}"
    );
}

/// Whether the write still stands is asked when only the rename is left: a no leaves the old file.
#[test]
fn a_write_that_no_longer_stands_at_the_rename_changes_nothing() {
    let tree = Tree::new();
    let roots = tree.roots();
    let named = roots.name("/tmp/roots/work/sub/a.txt").unwrap();
    let staged = roots.stage(&named, "x").unwrap();
    assert_eq!(roots.publish(&named, staged, || Err("no")), Err("no"));
    assert_eq!(
        read(&roots, "/tmp/roots/work/sub/a.txt").unwrap(),
        "one\ntwo\nthree\n"
    );
    assert!(tree.staged("rw/sub").is_empty());
}

/// A root that another user of the machine could move, with what leads to it, is not used at all. Where a directory is
/// sticky, as `/tmp` is, only the owner of an entry can rename it.
#[test]
fn a_root_another_user_could_move_is_refused_at_open_and_at_use() {
    let tree = Tree::new();
    let above = tree.path("");
    let mode = |mode| {
        std::fs::set_permissions(&above, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    for shared in [0o777, 0o770] {
        mode(shared);
        let opened = Roots::open(&tree.granted(), Vec::new());
        assert_eq!(opened.err(), Some(CODE_SHARED), "{shared:o}");
    }
    mode(0o1777);
    let roots = tree.roots();
    assert!(read(&roots, "/tmp/roots/work/sub/a.txt").is_ok());
    mode(0o777);
    assert_eq!(read(&roots, "/tmp/roots/work/sub/a.txt"), Err(CODE_SHARED));
    assert_eq!(
        write(&roots, "/tmp/roots/work/sub/a.txt", "x"),
        Err(CODE_SHARED)
    );
}

/// In a sticky directory the owner of an entry may rename it, so the root itself must be the Host user's too.
#[test]
fn a_root_of_another_user_in_a_sticky_directory_is_refused() {
    use std::os::unix::fs::MetadataExt;
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let path = root.path().canonicalize().unwrap();
    let me = std::fs::metadata(&path).unwrap().uid();
    assert_eq!(anchored_for(&path, me), Ok(()));
    assert_eq!(anchored_for(&path, me + 1), Err(CODE_SHARED));
}
