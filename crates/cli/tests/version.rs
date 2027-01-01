//! What `--version` says, and how a build knows its commit

#[path = "../src/commit.rs"]
mod commit;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use commit::Checkout;

/// What Git says in a folder, with an author and no settings of whoever runs the tests
fn git(folder: &Path, words: &[&str]) -> String {
    let said = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["-c", "user.name=A", "-c", "user.email=a@example.com"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.hooksPath=none"])
        .args(words)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .expect("Git runs");
    assert!(said.status.success(), "{words:?}: {said:?}");
    String::from_utf8(said.stdout).expect("text").trim().into()
}

fn commit(folder: &Path, text: &str) -> String {
    git(folder, &["commit", "--quiet", "--allow-empty", "-m", text]);
    git(folder, &["rev-parse", "HEAD"])
}

fn contents(paths: &[PathBuf]) -> Vec<Vec<u8>> {
    let read = |path: &PathBuf| fs::read(path).expect("a file");
    paths.iter().map(read).collect()
}

#[test]
fn the_version_names_the_commit_of_a_checkout() {
    let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let plain = concat!("feruscad ", env!("CARGO_PKG_VERSION"));
    let wanted = if top.join(".git").exists() {
        format!("{plain} ({})\n", &git(&top, &["rev-parse", "HEAD"])[..12])
    } else {
        format!("{plain}\n")
    };
    for flag in ["--version", "-V"] {
        let said = Command::new(env!("CARGO_BIN_EXE_feruscad"))
            .arg(flag)
            .output();
        let said = said.expect("the command runs");
        assert!(said.status.success(), "{said:?}");
        assert_eq!(String::from_utf8_lossy(&said.stdout), wanted);
    }
}

#[test]
fn a_build_follows_its_own_checkout_and_no_folder_around_it() {
    let folder = tempfile::tempdir().expect("a folder");
    let top = folder.path().join("top");
    fs::create_dir(&top).expect("a folder");
    assert!(Checkout::at(&top).is_none());
    git(&top, &["init", "--quiet", "--initial-branch", "one"]);
    assert!(Checkout::at(&top).is_none(), "there is no commit yet");

    let first = commit(&top, "first");
    let before = Checkout::at(&top).expect("a commit");
    assert_eq!(before.commit, first[..12]);
    assert!(!before.follows.is_empty());
    let seen = contents(&before.follows);

    // a package, such as one that `cargo package` unpacks into `target`, is not that checkout
    let inside = top.join("target/package");
    fs::create_dir_all(&inside).expect("a folder");
    assert!(Checkout::at(&inside).is_none());

    // another worktree has its own commit, and what happens there builds nothing here again
    let beside = folder.path().join("beside");
    let path = beside.to_str().expect("text");
    git(&top, &["worktree", "add", "--quiet", "-b", "two", path]);
    let other = commit(&beside, "other");
    let there = Checkout::at(&beside).expect("a commit");
    assert_eq!(there.commit, other[..12]);
    assert_eq!(contents(&before.follows), seen);

    // packed refs leave no file for the branch, and the next commit is seen all the same
    git(&top, &["pack-refs", "--all"]);
    assert_eq!(contents(&before.follows), seen);
    let second = commit(&top, "second");
    assert_ne!(contents(&before.follows), seen);
    assert_eq!(Checkout::at(&top).expect("a commit").commit, second[..12]);
}
