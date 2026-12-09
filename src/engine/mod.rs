//! The boundary between soru's push logic and the Git implementation underneath.
//!
//! Everything that talks to Git goes through [`Engine`], so another implementation (a native
//! one, or a test wrapper) can replace the git CLI without touching the push logic.

pub mod git_cli;
pub mod native;

use std::collections::BTreeMap;
use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::exit::{Code, Failure, Result};

/// A remote whose objects use SHA-256 ids.
pub fn sha256_unsupported(remote: &str) -> Failure {
    Failure::coded(
        Code::Sha256Unsupported,
        format!("{remote} is a SHA-256 repository, which soru doesn't support yet"),
    )
    .with_hint("push to it with git for now")
}

/// Keep the scratch repository here instead of a temp dir, and don't delete it (debugging and
/// tests).
const SCRATCH_ENV: &str = "SORU_SCRATCH_DIR";

/// An engine's scratch directory: removed on drop unless it was given through
/// `SORU_SCRATCH_DIR`.
pub(crate) struct Scratch {
    pub path: PathBuf,
    keep: bool,
}

impl Scratch {
    /// `SORU_SCRATCH_DIR` if set, otherwise a fresh temp dir.
    ///
    /// The temp dir holds the folder's files as git objects, and git runs in it, so it must
    /// be soru's alone: made new (a name someone else made first is never used, since they
    /// could have planted a repository in it) and readable only by this user.
    pub fn create() -> Result<Self> {
        let fail = |path: &Path, e: std::io::Error| {
            Failure::scratch(
                &format!("create a scratch directory at {}", path.display()),
                &e,
            )
        };
        if let Some(dir) = env::var_os(SCRATCH_ENV).filter(|d| !d.is_empty()) {
            let path = PathBuf::from(dir);
            fs::create_dir_all(&path).map_err(|e| fail(&path, e))?;
            return Ok(Self { path, keep: true });
        }
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        let mut tries = 0;
        loop {
            let path = unique_temp_dir();
            match builder.create(&path) {
                Ok(()) => return Ok(Self { path, keep: false }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && tries < 16 => tries += 1,
                Err(e) => return Err(fail(&path, e)),
            }
        }
    }

    /// Where the scratch repository goes, cleared of any previous run's.
    pub fn fresh_repo_dir(&self) -> Result<PathBuf> {
        let git_dir = self.path.join("repo.git");
        if git_dir.exists() {
            fs::remove_dir_all(&git_dir)
                .map_err(|e| Failure::scratch(&format!("clear {}", git_dir.display()), &e))?;
        }
        Ok(git_dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

fn unique_temp_dir() -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    env::temp_dir().join(format!("soru-{}-{nanos}-{n}", std::process::id()))
}

/// The id of Git's empty tree, which every Git knows without storing it.
pub const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// A Git object id, as hex.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Oid(String);

impl Oid {
    pub fn new(hex: impl Into<String>) -> Self {
        Self(hex.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The first 12 characters, for messages.
    pub fn short(&self) -> &str {
        &self.0[..self.0.len().min(12)]
    }
}

impl serde::Serialize for Oid {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl fmt::Display for Oid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a tree entry points to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Kind {
    #[serde(rename = "file")]
    Blob,
    #[serde(rename = "folder")]
    Tree,
    /// A submodule (gitlink).
    #[serde(rename = "submodule")]
    Commit,
}

impl Kind {
    /// How a user would call it.
    pub fn noun(self) -> &'static str {
        match self {
            Self::Blob => "file",
            Self::Tree => "folder",
            Self::Commit => "submodule",
        }
    }
}

/// One entry of a tree: mode, kind and object id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub mode: String,
    pub kind: Kind,
    pub oid: Oid,
}

impl Entry {
    /// An entry whose kind follows from its mode (`040000` tree, `160000` submodule, else blob).
    pub fn from_mode(mode: &str, oid: Oid) -> Self {
        let kind = match mode {
            "040000" | "40000" => Kind::Tree,
            "160000" => Kind::Commit,
            _ => Kind::Blob,
        };
        Self {
            mode: mode.to_string(),
            kind,
            oid,
        }
    }

    /// A regular file (not a symlink or submodule).
    pub fn is_regular_file(&self) -> bool {
        matches!(self.mode.as_str(), "100644" | "100755")
    }
}

/// Every file under a folder (blobs, symlinks and submodules), by path relative to it.
pub type Files = BTreeMap<String, Entry>;

/// A file update for [`Engine::build_tree`]: `None` removes the path.
pub type Update = (String, Option<Entry>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
}

impl ChangeKind {
    pub fn letter(self) -> char {
        match self {
            Self::Added => 'A',
            Self::Modified => 'M',
            Self::Deleted => 'D',
        }
    }
}

/// A file that differs between two trees.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Change {
    pub kind: ChangeKind,
    pub path: String,
}

/// The tip of a branch after fetching it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    pub tip: Oid,
    /// False when the server ignored the blob filter and sent file contents too.
    pub filtered: bool,
}

/// A local folder hashed into a tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirTree {
    pub oid: Oid,
    /// Nested Git repositories that were left out, relative to the folder.
    pub skipped: Vec<String>,
    /// Git LFS files, stored in the tree as pointers: what an upload must send.
    pub lfs: Vec<crate::lfs::LocalObject>,
}

/// What [`Engine::commit`] builds.
#[derive(Clone, Copy, Debug)]
pub struct CommitSpec<'a> {
    /// The commit to build on.
    pub parent: &'a Oid,
    /// Where `subtree` goes in the parent's tree.
    pub path: &'a str,
    pub subtree: &'a Oid,
    pub message: &'a str,
    /// `Name <email>`; `None` uses the user's git identity.
    pub author: Option<&'a str>,
    /// Sign the commit with the user's git signing setup.
    pub sign: bool,
}

/// How a push ended, when the host answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushOutcome {
    Pushed,
    /// The branch moved since it was fetched (not a fast-forward).
    Stale,
    /// The host refused it (hook, protected branch, permissions). Holds the host's reason.
    Refused(Vec<String>),
}

pub trait Engine {
    /// The remote's default branch (what its `HEAD` points to).
    fn default_branch(&mut self) -> Result<String>;

    /// Fetch the tip of `branch`: the commit and its trees, never file contents.
    fn fetch_tip(&mut self, branch: &str) -> Result<Fetched>;

    /// Like [`Engine::fetch_tip`], but `None` when the branch doesn't exist.
    fn branch_tip(&mut self, branch: &str) -> Result<Option<Fetched>>;

    /// The entry at `path` in `treeish`, or `None` if nothing is there. A failed lookup is an
    /// error, never `None`.
    fn entry(&mut self, treeish: &Oid, path: &str) -> Result<Option<Entry>>;

    /// Hash `dir` into a tree, honouring `.gitignore` files inside it. With `seed`, start from
    /// that tree and never delete (overlay); without, the tree is exactly the folder.
    fn write_dir(&mut self, dir: &Path, seed: Option<&Oid>) -> Result<DirTree>;

    /// A commit on top of `spec.parent` whose tree is the parent's with `spec.subtree` at
    /// `spec.path`.
    fn commit(&mut self, spec: &CommitSpec<'_>) -> Result<Oid>;

    /// The committer, as `Name <email>`.
    fn identity(&mut self) -> Result<String>;

    /// Whether the user's git config asks for signed commits (`commit.gpgsign`).
    fn signs_by_default(&mut self) -> Result<bool>;

    /// Push `commit` to `branch`, fast-forward only, with these push options. Never forces.
    fn push(&mut self, commit: &Oid, branch: &str, options: &[String]) -> Result<PushOutcome>;

    /// Files that differ from `from` (`None`: the empty tree) to `to`, limited to `path` if
    /// given. Compares object ids only, so it never downloads file contents.
    fn changes(&mut self, from: Option<&Oid>, to: &Oid, path: Option<&str>) -> Result<Vec<Change>>;

    /// Every file in `tree`, recursively. Reads trees only.
    fn tree_files(&mut self, tree: &Oid) -> Result<Files>;

    /// A tree made from `base` (`None`: empty) with `updates` applied. Doesn't need the blobs.
    fn build_tree(&mut self, base: Option<&Oid>, updates: &[Update]) -> Result<Oid>;

    /// Write `files` (downloading their contents in one batch) into a fresh scratch folder,
    /// and return it.
    fn checkout(&mut self, files: &Files) -> Result<PathBuf>;

    /// Three-way merge of text. Returns the merged bytes and whether conflict markers remain.
    fn merge(&mut self, base: &[u8], ours: &[u8], theirs: &[u8]) -> Result<(Vec<u8>, bool)>;

    /// Which of `paths` (relative to `dir`) its `.soruignore` excludes.
    fn ignored(&mut self, dir: &Path, paths: &[String]) -> Result<Vec<String>>;

    /// Which of `paths` (relative to `dir`) are Git LFS files by `dir`'s `.gitattributes`
    /// (`filter=lfs`).
    fn lfs_paths(&mut self, dir: &Path, paths: &[String]) -> Result<Vec<String>>;

    /// Whether this engine can build a tree that keeps entries git refuses to handle
    /// (`.git/config`, `..`: see [`crate::names`]). The system git builds trees through its
    /// index, which won't take them.
    fn keeps_any_name(&self) -> bool {
        true
    }

    /// A username and password for an HTTPS URL of the remote (for the LFS store), if any.
    fn http_credentials(&mut self, url: &str) -> Result<Option<(String, String)>>;
    /// Ask the host whether this login may push to `branch` (whose tip is `tip`), without
    /// sending anything: the conversation stops once the host's receiving side has answered.
    /// A branch rule that refuses the push itself (protection, a hook) only shows on a real
    /// push.
    fn can_push(&mut self, tip: &Oid, branch: &str) -> Result<()>;
    /// Where the host's login for this remote comes from, by name and never by value (a
    /// variable, a host CLI), when the engine finds credentials itself.
    fn credential_source(&mut self) -> Option<String> {
        None
    }
    /// Never stop to ask for a login: use what's saved, or fail. For `soru doctor` (it checks
    /// whether a saved login works) and whenever the [`crate::Ui`] has nobody to answer
    /// (`--json`, MCP, the library). The native engine never asks.
    fn never_prompt(&mut self) {}
}

/// Lets the CLI pick an engine at run time.
impl Engine for Box<dyn Engine> {
    fn default_branch(&mut self) -> Result<String> {
        (**self).default_branch()
    }
    fn fetch_tip(&mut self, branch: &str) -> Result<Fetched> {
        (**self).fetch_tip(branch)
    }
    fn branch_tip(&mut self, branch: &str) -> Result<Option<Fetched>> {
        (**self).branch_tip(branch)
    }
    fn entry(&mut self, treeish: &Oid, path: &str) -> Result<Option<Entry>> {
        (**self).entry(treeish, path)
    }
    fn write_dir(&mut self, dir: &Path, seed: Option<&Oid>) -> Result<DirTree> {
        (**self).write_dir(dir, seed)
    }
    fn commit(&mut self, spec: &CommitSpec<'_>) -> Result<Oid> {
        (**self).commit(spec)
    }
    fn identity(&mut self) -> Result<String> {
        (**self).identity()
    }
    fn signs_by_default(&mut self) -> Result<bool> {
        (**self).signs_by_default()
    }
    fn push(&mut self, commit: &Oid, branch: &str, options: &[String]) -> Result<PushOutcome> {
        (**self).push(commit, branch, options)
    }
    fn changes(&mut self, from: Option<&Oid>, to: &Oid, path: Option<&str>) -> Result<Vec<Change>> {
        (**self).changes(from, to, path)
    }
    fn tree_files(&mut self, tree: &Oid) -> Result<Files> {
        (**self).tree_files(tree)
    }
    fn build_tree(&mut self, base: Option<&Oid>, updates: &[Update]) -> Result<Oid> {
        (**self).build_tree(base, updates)
    }
    fn checkout(&mut self, files: &Files) -> Result<PathBuf> {
        (**self).checkout(files)
    }
    fn merge(&mut self, base: &[u8], ours: &[u8], theirs: &[u8]) -> Result<(Vec<u8>, bool)> {
        (**self).merge(base, ours, theirs)
    }
    fn ignored(&mut self, dir: &Path, paths: &[String]) -> Result<Vec<String>> {
        (**self).ignored(dir, paths)
    }
    fn lfs_paths(&mut self, dir: &Path, paths: &[String]) -> Result<Vec<String>> {
        (**self).lfs_paths(dir, paths)
    }
    fn keeps_any_name(&self) -> bool {
        (**self).keeps_any_name()
    }
    fn http_credentials(&mut self, url: &str) -> Result<Option<(String, String)>> {
        (**self).http_credentials(url)
    }
    fn can_push(&mut self, tip: &Oid, branch: &str) -> Result<()> {
        (**self).can_push(tip, branch)
    }
    fn credential_source(&mut self) -> Option<String> {
        (**self).credential_source()
    }
    fn never_prompt(&mut self) {
        (**self).never_prompt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The scratch directory is new, and on Unix nobody else can look into it.
    #[test]
    fn the_scratch_directory_is_private() {
        if env::var_os(SCRATCH_ENV).is_some() {
            return; // a directory the user chose is theirs to protect
        }
        let (a, b) = (Scratch::create().unwrap(), Scratch::create().unwrap());
        assert_ne!(a.path, b.path);
        assert!(a.path.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&a.path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        let path = a.path.clone();
        drop(a);
        assert!(!path.exists(), "removed when the run ends");
    }
}
