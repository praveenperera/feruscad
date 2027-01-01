//! The commit that a checkout of the source is at, for the build script

use std::path::{Path, PathBuf};
use std::process::Command;

/// A fixed length, since Git picks one by how many commits a clone has
const SHORT: usize = 12;

/// What a build from a checkout knows about it
pub struct Checkout {
    /// The first letters of the commit
    pub commit: String,
    /// The files that change when the checkout goes to another commit
    pub follows: Vec<PathBuf>,
}

impl Checkout {
    /// The checkout whose top folder this is. None for a folder that only lies inside of one, as a package may, and where Git is
    /// missing or refuses to read it
    pub fn at(top: &Path) -> Option<Self> {
        if !top.join(".git").exists() {
            return None;
        }
        let commit = git(top, &["rev-parse", "--verify", "HEAD"])?;
        let commit = commit.get(..SHORT)?.to_owned();
        let there = |name: &str| {
            let path = top.join(git(top, &["rev-parse", "--git-path", name])?);
            path.exists().then_some(path)
        };
        // each move of HEAD adds a line to its log, and commits on other branches leave it alone. Without that log, all that may
        // say where the branch is
        let follows = match there("logs/HEAD") {
            Some(log) => vec![log],
            None => ["HEAD", "refs", "packed-refs", "reftable"]
                .into_iter()
                .filter_map(there)
                .collect(),
        };
        Some(Self { commit, follows })
    }
}

/// The line that Git answers with
fn git(top: &Path, words: &[&str]) -> Option<String> {
    let mut git = Command::new("git");
    git.arg("-C").arg(top).args(words);
    // a hook of another repository sets these for everything that it starts
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR"] {
        git.env_remove(name);
    }
    let said = git.output().ok().filter(|said| said.status.success())?;
    let line = String::from_utf8(said.stdout).ok()?;
    Some(line.trim_end().to_owned())
}
