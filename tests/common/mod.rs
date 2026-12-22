//! Test helpers shared by the unit tests (as `crate::testutil`) and the CLI tests.
//!
//! Git runs hermetically: no global or system config, a fixed identity. Test remotes are bare
//! repositories reached over `file://`, so upload-pack runs and honours `--filter` like a host.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A fixed identity, for every git call in tests.
pub const IDENTITY: &[(&str, &str)] = &[
    ("GIT_AUTHOR_NAME", "soru"),
    ("GIT_AUTHOR_EMAIL", "soru@example.com"),
    ("GIT_COMMITTER_NAME", "soru"),
    ("GIT_COMMITTER_EMAIL", "soru@example.com"),
];

/// The identity plus no global or system config.
pub const HERMETIC: &[(&str, &str)] = &[
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_AUTHOR_NAME", "soru"),
    ("GIT_AUTHOR_EMAIL", "soru@example.com"),
    ("GIT_COMMITTER_NAME", "soru"),
    ("GIT_COMMITTER_EMAIL", "soru@example.com"),
];

/// Variables from the developer's shell that would change what's under test.
pub const CLEARED: &[&str] = &[
    "SORU_DEFAULT_HOST",
    "SORU_SCRATCH_DIR",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
];

/// A directory that's deleted when dropped.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "soru-test-{tag}-{}-{nanos}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn join(&self, path: impl AsRef<Path>) -> PathBuf {
        self.0.join(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Write a file, creating its folders.
pub fn write(path: &Path, contents: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

/// Deterministic pseudo-random bytes (no `rand` dependency).
pub fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

pub fn url(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// Both engines log in with these. A run against a real host needs them.
const TOKENS: &[&str] = &[
    "SORU_TOKEN",
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GITLAB_TOKEN",
    "CI_JOB_TOKEN",
    "FORGEJO_TOKEN",
    "GITEA_TOKEN",
];

/// Apply the test environment to a command.
pub fn env(cmd: &mut Command, hermetic: bool) -> &mut Command {
    for var in CLEARED {
        cmd.env_remove(var);
    }
    if hermetic {
        for var in TOKENS {
            cmd.env_remove(var);
        }
    }
    let vars = if hermetic { HERMETIC } else { IDENTITY };
    for (key, value) in vars {
        cmd.env(key, value);
    }
    // No test waits on crates.io (`soru doctor` would ask it for the newest release).
    cmd.env("SORU_NO_UPDATE_CHECK", "1");
    // Nor on a person: git asks for a login on the terminal when a host wants one, and
    // `cargo test` in a terminal would wait there for good. CI has no terminal and never sees
    // it. An empty GIT_ASKPASS also skips core.askPass and SSH_ASKPASS.
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("GIT_ASKPASS", "");
    if !hermetic {
        // A real host needs the user's config (credentials), but never a signing prompt.
        cmd.env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
            .env("GIT_CONFIG_VALUE_0", "false");
    }
    cmd
}

/// Run git in `cwd` and return stdout. Panics with git's stderr on failure.
pub fn git(cwd: &Path, args: &[&str], hermetic: bool) -> String {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(cwd);
    env(&mut cmd, hermetic);
    let out = cmd.output().expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed in {}:\n{}",
        cwd.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A bare repository served over `file://`, with `HEAD` on `main` and filters allowed.
pub struct BareRemote {
    tmp: TempDir,
    pub dir: PathBuf,
    pub url: String,
}

impl BareRemote {
    pub fn new() -> Self {
        Self::with_filter(true)
    }

    /// A remote that doesn't allow `--filter`, like some self-hosted servers.
    pub fn with_filter(allow: bool) -> Self {
        let tmp = TempDir::new("remote");
        let dir = tmp.join("remote.git");
        git(tmp.path(), &["init", "-q", "--bare", "remote.git"], true);
        git(&dir, &["symbolic-ref", "HEAD", "refs/heads/main"], true);
        git(
            &dir,
            &[
                "config",
                "uploadpack.allowFilter",
                if allow { "true" } else { "false" },
            ],
            true,
        );
        git(
            &dir,
            &["config", "uploadpack.allowAnySHA1InWant", "true"],
            true,
        );
        let url = url(&dir);
        Self { tmp, dir, url }
    }

    /// Point the remote's `HEAD` (its default branch) at `branch`.
    pub fn set_head(&self, branch: &str) {
        git(
            &self.dir,
            &["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")],
            true,
        );
    }

    /// The blob ids of `paths` on `branch`, read straight from the remote.
    pub fn blob(&self, branch: &str, path: &str) -> String {
        git(&self.dir, &["rev-parse", &format!("{branch}:{path}")], true)
            .trim()
            .to_string()
    }
}

/// Push a commit holding exactly `files` to `branch` (a new root commit).
pub fn seed(url: &str, branch: &str, files: &[(&str, &[u8])], hermetic: bool) {
    let tmp = TempDir::new("seed");
    git(tmp.path(), &["init", "-q"], hermetic);
    for (path, contents) in files {
        write(&tmp.join(path), contents);
    }
    git(tmp.path(), &["add", "-A"], hermetic);
    git(tmp.path(), &["commit", "-q", "-m", "seed"], hermetic);
    git(
        tmp.path(),
        &["push", "-q", url, &format!("HEAD:refs/heads/{branch}")],
        hermetic,
    );
}

/// A full clone for looking at the remote and for pushing "someone else's" commits.
pub struct Mirror {
    tmp: TempDir,
    hermetic: bool,
}

impl Mirror {
    pub fn new(url: &str, hermetic: bool) -> Self {
        let tmp = TempDir::new("mirror");
        git(tmp.path(), &["init", "-q"], hermetic);
        git(tmp.path(), &["remote", "add", "origin", url], hermetic);
        Self { tmp, hermetic }
    }

    fn git(&self, args: &[&str]) -> String {
        git(self.tmp.path(), args, self.hermetic)
    }

    fn fetch(&self, branch: &str) -> String {
        self.git(&[
            "fetch",
            "-q",
            "origin",
            &format!("+refs/heads/{branch}:refs/remotes/origin/{branch}"),
        ]);
        format!("refs/remotes/origin/{branch}")
    }

    /// Every file on `branch`.
    pub fn files(&self, branch: &str) -> Vec<String> {
        let rev = self.fetch(branch);
        self.git(&["ls-tree", "-r", "--name-only", "-z", &rev])
            .split('\0')
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect()
    }

    pub fn show(&self, branch: &str, path: &str) -> String {
        let rev = self.fetch(branch);
        self.git(&["show", &format!("{rev}:{path}")])
    }

    /// `<mode> <type>` of the entry at `path`, or empty if missing.
    pub fn entry(&self, branch: &str, path: &str) -> String {
        let rev = self.fetch(branch);
        let out = self.git(&["ls-tree", &rev, "--", path]);
        let meta = out.split('\t').next().unwrap_or("");
        meta.rsplit_once(' ')
            .map_or("", |(kind, _)| kind)
            .to_string()
    }

    pub fn tip(&self, branch: &str) -> String {
        let rev = self.fetch(branch);
        self.git(&["rev-parse", &rev]).trim().to_string()
    }

    /// `(author, committer)` of the tip, as `Name <email>`.
    pub fn people(&self, branch: &str) -> (String, String) {
        let rev = self.fetch(branch);
        let out = self.git(&["log", "-1", "--format=%an <%ae>%n%cn <%ce>", &rev]);
        let mut lines = out.lines();
        (
            lines.next().unwrap_or("").to_string(),
            lines.next().unwrap_or("").to_string(),
        )
    }

    /// The tip's parent on `branch`.
    pub fn parent(&self, branch: &str) -> String {
        let rev = self.fetch(branch);
        self.git(&["rev-parse", &format!("{rev}^")])
            .trim()
            .to_string()
    }

    /// The tip commit object on `branch`, as text (headers and message).
    pub fn raw_commit(&self, branch: &str) -> String {
        let rev = self.fetch(branch);
        self.git(&["cat-file", "commit", &rev])
    }

    /// Whether `branch` exists on the remote.
    pub fn has_branch(&self, branch: &str) -> bool {
        !self
            .git(&["ls-remote", "origin", &format!("refs/heads/{branch}")])
            .trim()
            .is_empty()
    }

    pub fn message(&self, branch: &str) -> String {
        let rev = self.fetch(branch);
        self.git(&["log", "-1", "--format=%B", &rev])
            .trim()
            .to_string()
    }

    pub fn merges(&self, branch: &str) -> usize {
        let rev = self.fetch(branch);
        self.git(&["rev-list", "--merges", &rev]).lines().count()
    }

    /// Commit `contents` at `path` on top of `branch` and push it, as another person would.
    pub fn commit_on(&self, branch: &str, path: &str, contents: &str) {
        let rev = self.fetch(branch);
        self.git(&["checkout", "-q", "-B", "work", &rev]);
        write(&self.tmp.join(path), contents);
        self.git(&["add", "-A"]);
        self.git(&[
            "commit",
            "-q",
            "-m",
            &format!("someone else changes {path}"),
        ]);
        self.git(&["push", "-q", "origin", &format!("HEAD:refs/heads/{branch}")]);
    }

    /// Add a submodule entry (a gitlink to `commit`) at `path` on `branch` and push it.
    pub fn add_submodule(&self, branch: &str, path: &str, commit: &str) {
        let rev = self.fetch(branch);
        self.git(&["checkout", "-q", "-B", "work", &rev]);
        self.git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{commit},{path}"),
        ]);
        self.git(&["commit", "-q", "-m", &format!("add submodule {path}")]);
        self.git(&["push", "-q", "origin", &format!("HEAD:refs/heads/{branch}")]);
    }

    /// The object id at `path` on `branch`.
    pub fn oid(&self, branch: &str, path: &str) -> String {
        let rev = self.fetch(branch);
        self.git(&["rev-parse", &format!("{rev}:{path}")])
            .trim()
            .to_string()
    }

    pub fn delete_branch(&self, branch: &str) {
        self.git(&["push", "-q", "origin", "--delete", branch]);
    }
}
