//! The [`Engine`] built on the system `git` binary.
//!
//! Every run works in a throwaway bare repository in the OS temp dir, removed when the engine
//! is dropped. Hard-won rules for the git calls in here:
//!
//! - Tree entries are read with `git ls-tree`, never `<rev>:<path>^{tree}` (not valid syntax),
//!   and a failed lookup is an error, never "missing".
//! - Commits are built with `git fast-import` (`M 040000 <tree> <path>`), never `git mktree`,
//!   which can lazily download the files next to the target path.
//! - Pushes always run with `-c push.negotiate=false`, which fails against a shallow, blobless
//!   repository otherwise.

use std::cell::Cell;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use super::native::auth::{self, TokenLogin};
use super::{
    Change, ChangeKind, CommitSpec, DirTree, EMPTY_TREE, Engine, Entry, Fetched, Files, Kind, Oid,
    PushOutcome, Scratch, Update,
};
use crate::exit::{Code, Failure, Result};

/// The oldest git soru is tested with.
pub const MIN_GIT: (u32, u32) = (2, 34);

/// Turn off a configured `git-lfs` filter driver (`git lfs install` sets one globally): soru
/// turns LFS files into pointers, and downloads them, itself. Empty commands mean "no filter".
const LFS_OFF: &[&str] = &[
    "-c",
    "filter.lfs.clean=",
    "-c",
    "filter.lfs.smudge=",
    "-c",
    "filter.lfs.process=",
    "-c",
    "filter.lfs.required=false",
];

/// Inherited variables that would point git somewhere other than the scratch repository.
const GIT_LOCATION_VARS: &[&str] = &[
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
    "GIT_CEILING_DIRECTORIES",
];

/// Stops every question git could ask about a login. git asks through an askpass program
/// (GIT_ASKPASS, then core.askPass, then SSH_ASKPASS) before the terminal: an empty GIT_ASKPASS
/// skips all three, and GIT_TERMINAL_PROMPT=0 the terminal. Git Credential Manager has its own
/// switch.
const NO_QUESTIONS: [(&str, &str); 3] = [
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_ASKPASS", ""),
    ("GCM_INTERACTIVE", "never"),
];

/// A credential helper that answers with the token soru passes in the environment, so the
/// token is never in a command line.
const TOKEN_HELPER: &str = "!f() { test \"$1\" = get && printf 'username=%s\\npassword=%s\\n' \
                            \"$SORU_HELPER_USERNAME\" \"$SORU_HELPER_PASSWORD\"; }; f";

/// Whether the token from the environment is in play (see [`GitCli::remote_output`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenUse {
    /// git's own logins have been enough so far.
    Spare,
    InUse,
    /// The host turned it down.
    Refused,
}

/// Check that git is installed and new enough. Returns its version.
pub fn check_version() -> Result<(u32, u32, u32)> {
    let out = Command::new("git").arg("--version").output().map_err(|e| {
        Failure::coded(Code::GitMissing, format!("couldn't run git: {e}")).with_hint(
            "install git (2.34 or newer) and make sure it's on your PATH, or use the \
                 built-in engine: --engine native",
        )
    })?;
    let text = String::from_utf8_lossy(&out.stdout);
    let version = parse_version(&text).ok_or_else(|| {
        Failure::error(format!(
            "couldn't read the git version from `{}`",
            text.trim()
        ))
        .with_hint(
            "check what `git --version` prints: soru needs git 2.34 or newer. The built-in \
             engine works without it: --engine native",
        )
    })?;
    if (version.0, version.1) < MIN_GIT {
        return Err(Failure::coded(
            Code::GitMissing,
            format!(
                "soru needs git {}.{} or newer, found {}.{}.{}",
                MIN_GIT.0, MIN_GIT.1, version.0, version.1, version.2
            ),
        )
        .with_hint("upgrade git, or use the built-in engine: --engine native"));
    }
    Ok(version)
}

/// Parses `git version 2.47.1` (also `2.39.5 (Apple Git-154)` and `2.45.2.windows.1`).
fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let rest = text.trim().strip_prefix("git version ")?;
    let mut parts = rest.split(|c: char| !c.is_ascii_digit());
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

pub struct GitCli {
    remote: String,
    scratch: Scratch,
    git_dir: PathBuf,
    index: PathBuf,
    extra_env: Vec<(OsString, OsString)>,
    /// The login a token variable gives, for when git has none.
    token: Option<TokenLogin>,
    token_use: Cell<TokenUse>,
    /// Set by `never_prompt`.
    quiet: bool,
}

impl GitCli {
    /// Create the scratch repository and point its `origin` at `remote`.
    pub fn new(remote: &str) -> Result<Self> {
        let scratch = Scratch::create()?;
        let git_dir = scratch.fresh_repo_dir()?;
        let engine = Self {
            remote: remote.to_string(),
            index: scratch.path.join("index"),
            git_dir,
            scratch,
            extra_env: Vec::new(),
            token: auth::token_login(remote),
            token_use: Cell::new(TokenUse::Spare),
            quiet: false,
        };
        let mut init = Command::new("git");
        init.args(["init", "-q", "--bare"]).arg(&engine.git_dir);
        engine.prepare(&mut init);
        engine.run(init, "set up a scratch repository")?;
        engine.git(&["remote", "add", "origin", remote], "set up the remote")?;
        Ok(engine)
    }

    /// Extra environment for every git call (tests use it for a hermetic config).
    #[cfg(test)]
    pub fn with_env(mut self, key: &str, value: &str) -> Self {
        self.extra_env.push((key.into(), value.into()));
        self
    }

    fn prepare(&self, cmd: &mut Command) {
        prepare(cmd, &self.git_dir, &self.scratch.path);
        for (key, value) in &self.extra_env {
            cmd.env(key, value);
        }
        if let (TokenUse::InUse, Some(login)) = (self.token_use.get(), &self.token) {
            use_token(cmd, login);
        }
    }

    /// Run a git command that talks to the remote. git's own logins (credential helpers) come
    /// first. When it has none for this host, the token variable is used, as the native engine
    /// does, before anyone is asked. An askpass program someone set is their answer already, so
    /// the token stays out of its way.
    fn remote_output(&self, args: &[&str], what: &str) -> Result<Output> {
        let askpass = !self.quiet && std::env::var_os("GIT_ASKPASS").is_some_and(|v| !v.is_empty());
        if self.token.is_none() || askpass || self.token_use.get() != TokenUse::Spare {
            return self.output(self.cmd(args), what);
        }
        let mut saved = self.cmd(args);
        saved.envs(NO_QUESTIONS);
        let out = self.output(saved, what)?;
        if out.status.success() || !no_login(&out.stderr) {
            return Ok(out);
        }
        self.token_use.set(TokenUse::InUse);
        let out = self.output(self.cmd(args), what)?;
        if out.status.success() || self.quiet || !login_refused(&out.stderr) {
            return Ok(out);
        }
        // The token is no good here: let git ask, as it would without one.
        self.token_use.set(TokenUse::Refused);
        self.output(self.cmd(args), what)
    }

    /// The failure for a call to the remote. When the host turned the token down, the hint is
    /// about the token.
    fn remote_failure(&self, what: &str, stderr: &[u8]) -> Failure {
        let failure = remote_failure(&self.remote, what, stderr);
        let token_refused = match self.token_use.get() {
            TokenUse::Spare => false,
            TokenUse::InUse => login_refused(stderr),
            // git asked for another login after that, and got none.
            TokenUse::Refused => no_login(stderr),
        };
        match &self.token {
            Some(login) if token_refused => failure.with_hint(format!(
                "git has no saved login for this host, and the host refused the token in {}: \
                 check that it's still valid and can write to this repository",
                login.variable
            )),
            _ => failure,
        }
    }

    /// A git command against the scratch repository.
    fn cmd(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new("git");
        cmd.args(args);
        self.prepare(&mut cmd);
        cmd
    }

    /// A git command that sees `dir` as its work tree, with the scratch index.
    fn worktree_cmd(&self, dir: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new("git");
        cmd.args(LFS_OFF)
            .arg(format!("--work-tree={}", dir.display()))
            .args(args);
        self.prepare(&mut cmd);
        cmd.current_dir(dir).env("GIT_INDEX_FILE", &self.index);
        cmd
    }

    fn output(&self, mut cmd: Command, what: &str) -> Result<Output> {
        cmd.output().map_err(|e| spawn_failure(what, &e))
    }

    fn run(&self, cmd: Command, what: &str) -> Result<Vec<u8>> {
        let out = self.output(cmd, what)?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(git_failure(what, &out.stderr))
        }
    }

    fn git(&self, args: &[&str], what: &str) -> Result<Vec<u8>> {
        self.run(self.cmd(args), what)
    }

    /// Like `git`, but for calls that talk to the remote: auth problems become exit 4.
    fn git_remote(&self, args: &[&str], what: &str) -> Result<Output> {
        let out = self.remote_output(args, what)?;
        if out.status.success() {
            return Ok(out);
        }
        Err(self.remote_failure(what, &out.stderr))
    }

    fn ident(&self, var: &str) -> Result<String> {
        let out = self.output(self.cmd(&["var", var]), "read your git identity")?;
        if !out.status.success() {
            return Err(
                Failure::coded(Code::Identity, "git doesn't know who you are")
                    .with_details(stderr_lines(&out.stderr))
                    .with_hint(
                        "set it with `git config --global user.name \"Your Name\"` and \
                     `git config --global user.email you@example.com`",
                    ),
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    fn run_with_input(&self, cmd: Command, input: &[u8], what: &str) -> Result<Output> {
        run_with_input(cmd, input, what)
    }

    /// Point the scratch repository's excludes at the folder's `.soruignore`, and always leave
    /// out `.soru/`. Patterns are relative to the folder, like a `.gitignore` at its root.
    fn write_excludes(&self, dir: &Path) -> Result<()> {
        let mut excludes = String::from("/.soru/\n");
        match fs::read_to_string(dir.join(".soruignore")) {
            Ok(text) => excludes.push_str(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(Failure::io("read", dir.join(".soruignore"), &e));
            }
        }
        let info = self.git_dir.join("info");
        fs::create_dir_all(&info)
            .and_then(|()| fs::write(info.join("exclude"), excludes))
            .map_err(|e| Failure::scratch("set up excludes", &e))
    }

    /// A fresh, empty scratch index file.
    fn fresh_index(&self, name: &str) -> Result<PathBuf> {
        let index = self.scratch.path.join(name);
        if index.exists() {
            fs::remove_file(&index).map_err(|e| Failure::scratch("reset a scratch index", &e))?;
        }
        Ok(index)
    }

    /// Every file in the folder that isn't ignored, and nested repositories as `dir/`. Listed
    /// against an empty index, so an overlay's seeded entries don't hide local files.
    fn folder_files(&self, dir: &Path) -> Result<Vec<String>> {
        let empty = self.scratch.path.join("index-empty");
        let mut cmd = self.worktree_cmd(dir, &["ls-files", "--others", "--exclude-standard", "-z"]);
        cmd.env("GIT_INDEX_FILE", &empty);
        let out = self.run(cmd, "list the folder's files")?;
        Ok(split_nul(&out).map(String::from).collect())
    }

    /// Which of `paths` have `filter=lfs` by `dir`'s `.gitattributes`.
    fn lfs_in(&self, dir: &Path, paths: &[&str]) -> Result<Vec<String>> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let mut input = Vec::new();
        for p in paths {
            input.extend_from_slice(p.as_bytes());
            input.push(0);
        }
        let cmd = self.worktree_cmd(dir, &["check-attr", "-z", "--stdin", "filter"]);
        let out = run_with_input(cmd, &input, "read .gitattributes")?;
        if !out.status.success() {
            return Err(git_failure("read .gitattributes", &out.stderr));
        }
        let fields: Vec<&str> = split_nul(&out.stdout).collect();
        Ok(fields
            .chunks(3)
            .filter(|t| t.len() == 3 && t[2] == "lfs")
            .map(|t| t[0].to_string())
            .collect())
    }

    /// Store the LFS files at `paths` as pointers in the scratch index (`git add` skipped them).
    fn add_pointers(&self, dir: &Path, paths: &[String]) -> Result<Vec<crate::lfs::LocalObject>> {
        let mut objects = Vec::new();
        let mut info = Vec::new();
        for path in paths {
            let full = dir.join(path);
            let (blob, pointer) = crate::lfs::clean(&full)?;
            let out = run_with_input(
                self.cmd(&["hash-object", "-w", "--stdin"]),
                &blob,
                "store an LFS pointer",
            )?;
            if !out.status.success() {
                return Err(git_failure("store an LFS pointer", &out.stderr));
            }
            let oid = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let mode = if is_executable(&full) {
                "100755"
            } else {
                "100644"
            };
            info.extend_from_slice(format!("{mode} {oid}\t{path}").as_bytes());
            info.push(0);
            if let Some(pointer) = pointer {
                objects.push(crate::lfs::LocalObject {
                    path: path.clone(),
                    pointer,
                });
            }
        }
        if !info.is_empty() {
            let mut cmd = self.cmd(&["update-index", "-z", "--add", "--index-info"]);
            cmd.env("GIT_INDEX_FILE", &self.index);
            let out = run_with_input(cmd, &info, "add LFS pointers")?;
            if !out.status.success() {
                return Err(git_failure("add LFS pointers", &out.stderr));
            }
        }
        Ok(objects)
    }
}

impl Engine for GitCli {
    fn keeps_any_name(&self) -> bool {
        false
    }

    fn default_branch(&mut self) -> Result<String> {
        let out = self.git_remote(
            &["ls-remote", "--symref", "origin", "HEAD"],
            "find the default branch",
        )?;
        let text = String::from_utf8_lossy(&out.stdout);
        parse_symref(&text).ok_or_else(|| {
            Failure::coded(
                Code::MissingBranch,
                format!("couldn't find the default branch of {}", self.remote),
            )
            .with_hint(
                "the repository may be empty; otherwise name the branch: <remote>@<branch>:<path>",
            )
        })
    }

    fn fetch_tip(&mut self, branch: &str) -> Result<Fetched> {
        self.branch_tip(branch)?.ok_or_else(|| {
            Failure::coded(
                Code::MissingBranch,
                format!("branch `{branch}` doesn't exist on {}", self.remote),
            )
            .with_hint("check the name, or leave out @<branch> to use the default branch")
        })
    }

    fn branch_tip(&mut self, branch: &str) -> Result<Option<Fetched>> {
        let refname = format!("refs/heads/{branch}");
        let valid = self
            .output(
                self.cmd(&["check-ref-format", &refname]),
                "check the branch name",
            )?
            .status
            .success();
        if !valid {
            return Err(
                Failure::usage(format!("`{branch}` isn't a valid branch name"))
                    .with_hint(crate::target::BRANCH_RULES),
            );
        }
        let tracking = format!("refs/remotes/origin/{branch}");
        let spec = format!("+{refname}:{tracking}");
        let args = [
            "fetch",
            "-q",
            "--depth=1",
            "--filter=blob:none",
            "--no-tags",
            "origin",
            &spec,
        ];
        let out = self.remote_output(&args, "fetch the branch")?;
        let stderr = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() {
            if stderr.contains("couldn't find remote ref") {
                return Ok(None);
            }
            return Err(self.remote_failure("fetch the branch", &out.stderr));
        }
        let filtered = !stderr.contains("filtering not recognized by server");
        let tip = self.git(
            &["rev-parse", "--verify", &format!("{tracking}^{{commit}}")],
            "read the fetched tip",
        )?;
        Ok(Some(Fetched {
            tip: Oid::new(String::from_utf8_lossy(&tip).trim()),
            filtered,
        }))
    }

    fn entry(&mut self, treeish: &Oid, path: &str) -> Result<Option<Entry>> {
        let out = self.git(
            &[
                "--literal-pathspecs",
                "ls-tree",
                "-z",
                treeish.as_str(),
                "--",
                path,
            ],
            &format!("look up {path}"),
        )?;
        for record in split_nul(&out) {
            let parsed = parse_ls_tree(record).ok_or_else(|| {
                Failure::bug(format!("couldn't read git ls-tree output: `{record}`"))
            })?;
            if parsed.1 == path {
                return Ok(Some(parsed.0));
            }
        }
        Ok(None)
    }

    fn write_dir(&mut self, dir: &Path, seed: Option<&Oid>) -> Result<DirTree> {
        let dir = fs::canonicalize(dir).map_err(|e| Failure::io("open", dir, &e))?;
        if self.index.exists() {
            fs::remove_file(&self.index)
                .map_err(|e| Failure::scratch("reset the scratch index", &e))?;
        }
        if let Some(seed) = seed {
            let mut cmd = self.cmd(&["read-tree", seed.as_str()]);
            cmd.env("GIT_INDEX_FILE", &self.index);
            self.run(cmd, "read the existing folder")?;
        }
        self.write_excludes(&dir)?;
        let listed = self.folder_files(&dir)?;
        let skipped: Vec<String> = listed
            .iter()
            .filter_map(|entry| entry.strip_suffix('/'))
            .filter(|d| dir.join(d).join(".git").exists())
            .map(String::from)
            .collect();
        let files: Vec<&str> = listed
            .iter()
            .map(String::as_str)
            .filter(|p| !p.ends_with('/'))
            .collect();
        let has_attributes = files
            .iter()
            .any(|p| p.rsplit('/').next() == Some(".gitattributes"));
        let lfs: Vec<String> = if has_attributes {
            self.lfs_in(&dir, &files)?
                .into_iter()
                .filter(|p| !fs::symlink_metadata(dir.join(p)).is_ok_and(|m| m.is_symlink()))
                .collect()
        } else {
            Vec::new()
        };
        let removal = if seed.is_some() {
            "--ignore-removal"
        } else {
            "-A"
        };
        let excludes: Vec<String> = skipped
            .iter()
            .chain(&lfs)
            .map(|d| format!(":(exclude,literal){d}"))
            .collect();
        let mut args = vec!["add", removal, "--", "."];
        args.extend(excludes.iter().map(String::as_str));
        self.run(self.worktree_cmd(&dir, &args), "hash the folder")?;
        let lfs = self.add_pointers(&dir, &lfs)?;
        let mut args = vec!["write-tree"];
        if seed.is_some() {
            // Seeded entries point at blobs that were never downloaded, on purpose.
            args.push("--missing-ok");
        }
        let mut cmd = self.cmd(&args);
        cmd.env("GIT_INDEX_FILE", &self.index);
        let tree = self.run(cmd, "write the folder's tree")?;
        Ok(DirTree {
            oid: Oid::new(String::from_utf8_lossy(&tree).trim()),
            skipped,
            lfs,
        })
    }

    fn commit(&mut self, spec: &CommitSpec<'_>) -> Result<Oid> {
        let committer = self.ident("GIT_COMMITTER_IDENT")?;
        let author = match spec.author {
            Some(who) => format!("{who} {}", ident_time(&committer)),
            None => self.ident("GIT_AUTHOR_IDENT")?,
        };
        let stream = fast_import_stream(
            &author,
            &committer,
            spec.message,
            spec.parent,
            spec.subtree,
            spec.path,
        );
        let mut cmd = self.cmd(&["fast-import", "--quiet", "--force"]);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .map_err(|e| spawn_failure("build the commit", &e))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(stream.as_bytes())
                .map_err(|e| spawn_failure("build the commit", &e))?;
        }
        let out = child
            .wait_with_output()
            .map_err(|e| spawn_failure("build the commit", &e))?;
        if !out.status.success() {
            return Err(git_failure("build the commit", &out.stderr));
        }
        let commit = self.git(
            &["rev-parse", "--verify", "refs/soru/new^{commit}"],
            "read the new commit",
        )?;
        let commit = Oid::new(String::from_utf8_lossy(&commit).trim());
        if !spec.sign {
            return Ok(commit);
        }
        // fast-import can't sign, so rebuild the same tree as a signed commit.
        let tree = self.git(
            &["rev-parse", "--verify", &format!("{commit}^{{tree}}")],
            "read the new tree",
        )?;
        let tree = String::from_utf8_lossy(&tree).trim().to_string();
        let cmd = self.cmd(&[
            "commit-tree",
            "-S",
            &tree,
            "-p",
            spec.parent.as_str(),
            "-F",
            "-",
        ]);
        sign(cmd, &author, &committer, spec.message)
    }

    fn identity(&mut self) -> Result<String> {
        let ident = self.ident("GIT_COMMITTER_IDENT")?;
        let (name, email, _) = split_ident(&ident);
        Ok(format!("{name} <{email}>"))
    }

    fn signs_by_default(&mut self) -> Result<bool> {
        let out = self.output(
            self.cmd(&["config", "--type=bool", "--get", "commit.gpgsign"]),
            "read commit.gpgsign",
        )?;
        Ok(out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "true")
    }

    fn push(&mut self, commit: &Oid, branch: &str, options: &[String]) -> Result<PushOutcome> {
        let refspec = format!("{commit}:refs/heads/{branch}");
        let mut args = vec![
            "-c",
            "push.negotiate=false",
            "push",
            "--porcelain",
            "--no-verify",
        ];
        for option in options {
            args.extend(["-o", option.as_str()]);
        }
        args.extend(["origin", refspec.as_str()]);
        let out = self.remote_output(&args, "push")?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        match parse_push_porcelain(&stdout) {
            Some(PorcelainStatus::Ok) if out.status.success() => Ok(PushOutcome::Pushed),
            Some(PorcelainStatus::Stale) => Ok(PushOutcome::Stale),
            Some(PorcelainStatus::Refused(reason)) => {
                let mut why = vec![reason];
                why.extend(remote_lines(&out.stderr));
                Ok(PushOutcome::Refused(why))
            }
            _ => Err(self.remote_failure("push", &out.stderr)),
        }
    }

    fn never_prompt(&mut self) {
        self.quiet = true;
        for (key, value) in NO_QUESTIONS {
            self.extra_env.push((key.into(), value.into()));
        }
    }

    fn credential_source(&mut self) -> Option<String> {
        self.token.as_ref().map(|login| login.variable.to_string())
    }

    fn can_push(&mut self, tip: &Oid, branch: &str) -> Result<()> {
        // A dry run of pushing the branch's own tip: git talks to the host's receiving side,
        // which turns away a login that can't push, and sends nothing.
        let refspec = format!("{tip}:refs/heads/{branch}");
        let args = [
            "-c",
            "push.negotiate=false",
            "push",
            "--dry-run",
            "--porcelain",
            "--no-verify",
            "origin",
            refspec.as_str(),
        ];
        let out = self.remote_output(&args, "ask about pushing")?;
        let answered = out.status.success()
            || parse_push_porcelain(&String::from_utf8_lossy(&out.stdout)).is_some();
        if answered {
            Ok(())
        } else {
            Err(self.remote_failure("push", &out.stderr))
        }
    }

    fn changes(&mut self, from: Option<&Oid>, to: &Oid, path: Option<&str>) -> Result<Vec<Change>> {
        let from = from.map_or(EMPTY_TREE, Oid::as_str);
        let mut args = vec![
            "--literal-pathspecs",
            "diff-tree",
            "-r",
            "-z",
            "--no-renames",
            "--name-status",
            from,
            to.as_str(),
        ];
        if let Some(path) = path {
            args.extend(["--", path]);
        }
        let out = self.git(&args, "compare trees")?;
        parse_name_status(&out).ok_or_else(|| Failure::bug("couldn't read git diff-tree output"))
    }

    fn tree_files(&mut self, tree: &Oid) -> Result<Files> {
        let out = self.git(
            &["ls-tree", "-r", "-z", tree.as_str()],
            "list a folder's files",
        )?;
        split_nul(&out)
            .map(|record| {
                let (entry, path) = parse_ls_tree(record).ok_or_else(|| {
                    Failure::bug(format!("couldn't read git ls-tree output: `{record}`"))
                })?;
                Ok((path.to_string(), entry))
            })
            .collect()
    }

    fn build_tree(&mut self, base: Option<&Oid>, updates: &[Update]) -> Result<Oid> {
        let index = self.fresh_index("index-build")?;
        if let Some(base) = base {
            let mut cmd = self.cmd(&["read-tree", base.as_str()]);
            cmd.env("GIT_INDEX_FILE", &index);
            self.run(cmd, "read a tree")?;
        }
        if !updates.is_empty() {
            let mut input = Vec::new();
            for (path, entry) in updates {
                let line = match entry {
                    Some(e) => format!("{} {}\t{path}", e.mode, e.oid),
                    None => format!("0 {}\t{path}", "0".repeat(40)),
                };
                input.extend_from_slice(line.as_bytes());
                input.push(0);
            }
            let mut cmd = self.cmd(&["update-index", "-z", "--index-info"]);
            cmd.env("GIT_INDEX_FILE", &index);
            let out = self.run_with_input(cmd, &input, "build a tree")?;
            if !out.status.success() {
                return Err(git_failure("build a tree", &out.stderr));
            }
        }
        let mut cmd = self.cmd(&["write-tree", "--missing-ok"]);
        cmd.env("GIT_INDEX_FILE", &index);
        let tree = self.run(cmd, "write a tree")?;
        Ok(Oid::new(String::from_utf8_lossy(&tree).trim()))
    }

    fn checkout(&mut self, files: &Files) -> Result<PathBuf> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let updates: Vec<Update> = files
            .iter()
            .map(|(p, e)| (p.clone(), Some(e.clone())))
            .collect();
        let tree = self.build_tree(None, &updates)?;
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dest = self.scratch.path.join(format!("checkout-{n}"));
        fs::create_dir_all(&dest).map_err(|e| Failure::scratch("create a scratch folder", &e))?;
        let index = self.fresh_index("index-checkout")?;
        // read-tree -u fetches every missing blob in the tree in one request.
        let mut cmd = Command::new("git");
        cmd.args(LFS_OFF)
            .arg(format!("--work-tree={}", dest.display()))
            .args(["read-tree", "-m", "-u", tree.as_str()]);
        self.prepare(&mut cmd);
        cmd.env("GIT_INDEX_FILE", &index);
        self.run(cmd, "download the files")?;
        Ok(dest)
    }

    fn merge(&mut self, base: &[u8], ours: &[u8], theirs: &[u8]) -> Result<(Vec<u8>, bool)> {
        let dir = self.scratch.path.join("merge");
        merge_file(self.cmd(MERGE_ARGS), &dir, base, ours, theirs)
    }

    fn lfs_paths(&mut self, dir: &Path, paths: &[String]) -> Result<Vec<String>> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let dir = fs::canonicalize(dir).map_err(|e| Failure::io("open", dir, &e))?;
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        self.lfs_in(&dir, &paths)
    }

    fn http_credentials(&mut self, url: &str) -> Result<Option<(String, String)>> {
        let mut cmd = self.cmd(&["credential", "fill"]);
        cmd.env("GIT_TERMINAL_PROMPT", "0");
        let out = run_with_input(
            cmd,
            format!("url={url}\n\n").as_bytes(),
            "ask git for credentials",
        )?;
        if !out.status.success() {
            return Ok(auth::token_login(url).map(|login| (login.username, login.token)));
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let field = |key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key).map(String::from))
        };
        Ok(field("username=").zip(field("password=")))
    }

    fn ignored(&mut self, dir: &Path, paths: &[String]) -> Result<Vec<String>> {
        if paths.is_empty() || !dir.join(".soruignore").exists() {
            return Ok(Vec::new());
        }
        let dir = &fs::canonicalize(dir).map_err(|e| Failure::io("open", dir, &e))?;
        self.write_excludes(dir)?;
        let mut input = Vec::new();
        for p in paths {
            input.extend_from_slice(p.as_bytes());
            input.push(0);
        }
        let cmd = self.worktree_cmd(dir, &["check-ignore", "-z", "--stdin", "--no-index"]);
        let out = self.run_with_input(cmd, &input, "read .soruignore")?;
        match out.status.code() {
            Some(0) => Ok(split_nul(&out.stdout).map(String::from).collect()),
            Some(1) => Ok(Vec::new()),
            _ => Err(git_failure("read .soruignore", &out.stderr)),
        }
    }
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o100 != 0)
}

#[cfg(not(unix))]
fn is_executable(_path: &Path) -> bool {
    false
}

/// Clear inherited git locations and point git at `git_dir`, with stable messages.
pub(crate) fn prepare(cmd: &mut Command, git_dir: &Path, cwd: &Path) {
    for var in GIT_LOCATION_VARS {
        cmd.env_remove(var);
    }
    cmd.env("GIT_DIR", git_dir)
        .env("LC_ALL", "C")
        .env("LANGUAGE", "C")
        .current_dir(cwd)
        .stdin(Stdio::null());
}

/// Run `cmd` with `input` on stdin. Returns the output whatever the exit status.
pub(crate) fn run_with_input(mut cmd: Command, input: &[u8], what: &str) -> Result<Output> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| spawn_failure(what, &e))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input)
            .map_err(|e| spawn_failure(what, &e))?;
    }
    child
        .wait_with_output()
        .map_err(|e| spawn_failure(what, &e))
}

/// Run a prepared `git commit-tree -S <tree> -p <parent> -F -` with these identities (`Name
/// <email> <seconds> <tz>`) and message. Returns the signed commit.
pub(crate) fn sign(mut cmd: Command, author: &str, committer: &str, message: &str) -> Result<Oid> {
    for (role, ident) in [("AUTHOR", author), ("COMMITTER", committer)] {
        let (name, email, date) = split_ident(ident);
        cmd.env(format!("GIT_{role}_NAME"), name)
            .env(format!("GIT_{role}_EMAIL"), email)
            .env(format!("GIT_{role}_DATE"), date);
    }
    let out = run_with_input(cmd, message.as_bytes(), "sign the commit")?;
    if !out.status.success() {
        return Err(
            Failure::coded(Code::SignFailed, "git couldn't sign the commit")
                .with_details(stderr_lines(&out.stderr))
                .with_hint(
                    "check your signing setup (user.signingkey, gpg.format, gpg or ssh-agent), \
                 or pass --no-sign",
                ),
        );
    }
    Ok(Oid::new(String::from_utf8_lossy(&out.stdout).trim()))
}

/// `git merge-file` arguments, run in a folder holding `ours`, `base` and `theirs`.
pub(crate) const MERGE_ARGS: &[&str] = &[
    "merge-file",
    "-p",
    "-L",
    "yours",
    "-L",
    "base",
    "-L",
    "upstream",
    "ours",
    "base",
    "theirs",
];

/// Three-way merge with a prepared `git` + [`MERGE_ARGS`] command, using `dir` for the inputs.
pub(crate) fn merge_file(
    mut cmd: Command,
    dir: &Path,
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
) -> Result<(Vec<u8>, bool)> {
    let write = |name: &str, bytes: &[u8]| {
        fs::create_dir_all(dir)
            .and_then(|()| fs::write(dir.join(name), bytes))
            .map_err(|e| Failure::scratch("prepare a merge", &e))
    };
    write("base", base)?;
    write("ours", ours)?;
    write("theirs", theirs)?;
    cmd.current_dir(dir);
    let out = cmd
        .output()
        .map_err(|e| spawn_failure("merge a file", &e))?;
    match out.status.code() {
        Some(0) => Ok((out.stdout, false)),
        Some(n) if (1..=127).contains(&n) => Ok((out.stdout, true)),
        _ => Err(git_failure("merge a file", &out.stderr)),
    }
}

fn split_nul(bytes: &[u8]) -> impl Iterator<Item = &str> {
    bytes
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| std::str::from_utf8(s).unwrap_or_default())
}

fn stderr_lines(stderr: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stderr)
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

/// The `remote:` lines a host sends back, without the prefix.
fn remote_lines(stderr: &[u8]) -> Vec<String> {
    stderr_lines(stderr)
        .into_iter()
        .filter_map(|l| l.strip_prefix("remote:").map(|r| r.trim().to_string()))
        .filter(|l| !l.is_empty())
        .collect()
}

/// git itself couldn't be started (or stopped listening).
fn spawn_failure(what: &str, e: &std::io::Error) -> Failure {
    Failure::error(format!("couldn't run git to {what}: {e}")).with_hint(
        "check that git is installed and on your PATH, or use the built-in engine: --engine \
         native",
    )
}

fn git_failure(what: &str, stderr: &[u8]) -> Failure {
    Failure::error(format!("git failed to {what}"))
        .with_details(stderr_lines(stderr))
        .with_hint(
            "git's own words are above; if they don't settle it, the built-in engine does the \
             same job without git: --engine native",
        )
}

/// A failed call to the remote: refusals (auth, permissions, missing repository) exit 4,
/// everything else (network, unexpected) exits 1.
fn remote_failure(remote: &str, what: &str, stderr: &[u8]) -> Failure {
    let lines = stderr_lines(stderr);
    if lines.iter().any(|l| l.contains("mismatched algorithms")) {
        return super::sha256_unsupported(remote);
    }
    let said = lines.join("\n").to_ascii_lowercase();
    if is_refusal(&said) {
        Failure::coded(Code::Auth, format!("{remote} refused to let soru {what}"))
            .with_details(lines)
            .with_hint(refusal_hint(&said))
    } else {
        Failure::coded(Code::Network, format!("couldn't reach {remote} to {what}"))
            .with_details(lines)
            .with_hint("check the remote's address and your network connection")
    }
}

/// Give git `login` for its host and nowhere else. The setting's own scope sees to that: git
/// asks this helper only for exactly that scheme, host and port, also after a redirect. The
/// empty `credential.helper` drops the configured helpers for this command, because git hands
/// a login that worked to all of them to save, and a token from the environment isn't ours to
/// put in someone's keychain. (They were tried first, and had nothing.)
fn use_token(cmd: &mut Command, login: &TokenLogin) {
    let count: usize = std::env::var("GIT_CONFIG_COUNT")
        .ok()
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0);
    let scoped = format!("credential.{}.helper", login.scope);
    for (i, (key, value)) in [("credential.helper", ""), (&scoped, TOKEN_HELPER)]
        .into_iter()
        .enumerate()
    {
        cmd.env(format!("GIT_CONFIG_KEY_{}", count + i), key)
            .env(format!("GIT_CONFIG_VALUE_{}", count + i), value);
    }
    cmd.env("GIT_CONFIG_COUNT", (count + 2).to_string())
        .env("SORU_HELPER_USERNAME", &login.username)
        .env("SORU_HELPER_PASSWORD", &login.token);
}

/// git wanted a login, had none saved and couldn't ask.
fn no_login(stderr: &[u8]) -> bool {
    let said = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    said.contains("could not read username") || said.contains("could not read password")
}

/// The host turned down the login git sent (a private repository says "not found").
fn login_refused(stderr: &[u8]) -> bool {
    let said = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    [
        "authentication failed",
        "returned error: 401",
        "returned error: 403",
        "repository not found",
    ]
    .iter()
    .any(|needle| said.contains(needle))
}

/// What to do about a refusal, going by what git said (lowercase).
fn refusal_hint(said: &str) -> &'static str {
    let no_login = [
        "could not read username",
        "could not read password",
        "terminal prompts",
    ];
    if no_login.iter().any(|n| said.contains(n)) {
        "git has no saved login for this host and couldn't ask for one: set SORU_TOKEN (or the \
         host's own variable, like GH_TOKEN), set up a credential helper (for GitHub, `gh auth \
         setup-git`), use the SSH address, or use --engine native, which also reads the gh or \
         glab login"
    } else if said.contains("publickey") {
        "the host didn't take your SSH key: check that it's loaded (`ssh-add -l`) and added to \
         your account, or use the https:// address"
    } else if said.contains("not found") || said.contains("error: 404") {
        "check the address; a private repository looks like a missing one until you're logged in"
    } else {
        "check that the repository exists and that your git credentials can push to it"
    }
}

pub(crate) fn is_refusal(stderr: &str) -> bool {
    let text = stderr.to_ascii_lowercase();
    [
        "permission denied",
        "authentication failed",
        "could not read username",
        "could not read password",
        "access denied",
        "repository not found",
        "not authorized",
        "invalid username or password",
        "returned error: 401",
        "returned error: 403",
        "the requested url returned error: 404",
        "denied to",
        "write access",
    ]
    .iter()
    .any(|needle| text.contains(needle))
}

/// `ref: refs/heads/main\tHEAD` → `main`.
fn parse_symref(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let target = line.strip_prefix("ref: ")?.split('\t').next()?;
        target.strip_prefix("refs/heads/").map(String::from)
    })
}

/// `<mode> <type> <oid>\t<path>` → entry and path.
fn parse_ls_tree(record: &str) -> Option<(Entry, &str)> {
    let (meta, path) = record.split_once('\t')?;
    let mut fields = meta.split(' ');
    let mode = fields.next()?.to_string();
    let kind = match fields.next()? {
        "blob" => Kind::Blob,
        "tree" => Kind::Tree,
        "commit" => Kind::Commit,
        _ => return None,
    };
    let oid = Oid::new(fields.next()?);
    Some((Entry { mode, kind, oid }, path))
}

/// `--name-status -z` output: `<status>\0<path>\0…`.
fn parse_name_status(bytes: &[u8]) -> Option<Vec<Change>> {
    let fields: Vec<&str> = split_nul(bytes).collect();
    fields
        .chunks(2)
        .map(|pair| {
            let [status, path] = pair else { return None };
            let kind = match status.chars().next()? {
                'A' => ChangeKind::Added,
                'D' => ChangeKind::Deleted,
                'M' | 'T' => ChangeKind::Modified,
                _ => return None,
            };
            Some(Change {
                kind,
                path: path.to_string(),
            })
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
enum PorcelainStatus {
    Ok,
    Stale,
    Refused(String),
}

/// The ref line of `git push --porcelain`: `<flag>\t<from>:<to>\t<summary>`.
fn parse_push_porcelain(stdout: &str) -> Option<PorcelainStatus> {
    stdout.lines().find_map(|line| {
        let mut fields = line.splitn(3, '\t');
        let flag = fields.next()?;
        let refs = fields.next()?;
        let summary = fields.next().unwrap_or("").trim();
        if !refs.contains(':') {
            return None;
        }
        Some(match flag {
            "!" if summary.starts_with("[rejected]") => PorcelainStatus::Stale,
            "!" => PorcelainStatus::Refused(summary.to_string()),
            _ => PorcelainStatus::Ok,
        })
    })
}

/// `Name <email> <seconds> <tz>` → name, email and `<seconds> <tz>`.
pub(crate) fn split_ident(ident: &str) -> (String, String, String) {
    let date = ident_time(ident);
    let who = ident.strip_suffix(&date).unwrap_or(ident).trim();
    match who.rsplit_once('<') {
        Some((name, email)) => (
            name.trim().to_string(),
            email.trim_end_matches('>').trim().to_string(),
            date,
        ),
        None => (who.to_string(), String::new(), date),
    }
}

/// The `<seconds> <tz>` at the end of a git identity line.
pub(crate) fn ident_time(ident: &str) -> String {
    let fields: Vec<&str> = ident.rsplitn(3, ' ').collect();
    match fields.as_slice() {
        [tz, secs, _] => format!("{secs} {tz}"),
        _ => String::new(),
    }
}

/// A path for fast-import, C-quoted so spaces, quotes and non-ASCII survive.
fn quote_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 2);
    out.push('"');
    for c in path.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn fast_import_stream(
    author: &str,
    committer: &str,
    message: &str,
    parent: &Oid,
    subtree: &Oid,
    path: &str,
) -> String {
    format!(
        "commit refs/soru/new\nauthor {author}\ncommitter {committer}\ndata {len}\n{message}\n\
         from {parent}\nM 040000 {subtree} {path}\n\n",
        len = message.len(),
        path = quote_path(path),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("git version 2.47.1\n"), Some((2, 47, 1)));
        assert_eq!(
            parse_version("git version 2.39.5 (Apple Git-154)"),
            Some((2, 39, 5))
        );
        assert_eq!(
            parse_version("git version 2.45.2.windows.1"),
            Some((2, 45, 2))
        );
        assert_eq!(parse_version("git version 2.34"), Some((2, 34, 0)));
        assert_eq!(parse_version("nope"), None);
    }

    #[test]
    fn symref() {
        let text = "ref: refs/heads/trunk\tHEAD\nabc123\tHEAD\n";
        assert_eq!(parse_symref(text), Some("trunk".into()));
        assert_eq!(parse_symref("abc123\tHEAD\n"), None);
    }

    #[test]
    fn ls_tree_records() {
        let (entry, path) = parse_ls_tree("040000 tree abc\tdata/my reports").unwrap();
        assert_eq!(entry.kind, Kind::Tree);
        assert_eq!(entry.mode, "040000");
        assert_eq!(path, "data/my reports");
        assert_eq!(
            parse_ls_tree("160000 commit def\tsub").unwrap().0.kind,
            Kind::Commit
        );
        assert!(parse_ls_tree("garbage").is_none());
    }

    #[test]
    fn name_status() {
        let out = b"A\0new.txt\0M\0a b.txt\0D\0old.txt\0T\0swap\0";
        let changes = parse_name_status(out).unwrap();
        let kinds: Vec<char> = changes.iter().map(|c| c.kind.letter()).collect();
        assert_eq!(kinds, ['A', 'M', 'D', 'M']);
        assert_eq!(changes[1].path, "a b.txt");
        assert_eq!(parse_name_status(b""), Some(vec![]));
    }

    #[test]
    fn push_porcelain() {
        let ok = "To file:///r\n \tabc:refs/heads/main\tdeadbeef..cafebabe\nDone\n";
        assert_eq!(parse_push_porcelain(ok), Some(PorcelainStatus::Ok));
        let stale = "To x\n!\tabc:refs/heads/main\t[rejected] (fetch first)\nDone\n";
        assert_eq!(parse_push_porcelain(stale), Some(PorcelainStatus::Stale));
        let hook = "To x\n!\tabc:refs/heads/main\t[remote rejected] (pre-receive hook declined)\n";
        assert_eq!(
            parse_push_porcelain(hook),
            Some(PorcelainStatus::Refused(
                "[remote rejected] (pre-receive hook declined)".into()
            ))
        );
        assert_eq!(parse_push_porcelain("fatal: nope\n"), None);
    }

    #[test]
    fn refusals() {
        assert!(is_refusal(
            "ERROR: Permission to o/r.git denied to someone."
        ));
        assert!(is_refusal("git@github.com: Permission denied (publickey)."));
        assert!(is_refusal("remote: Repository not found."));
        assert!(!is_refusal("Could not resolve host: github.com"));
    }

    #[test]
    fn identity_parts() {
        assert_eq!(
            split_ident("Ada Lovelace <ada@example.com> 1765000000 +0530"),
            (
                "Ada Lovelace".to_string(),
                "ada@example.com".to_string(),
                "1765000000 +0530".to_string()
            )
        );
    }

    #[test]
    fn identity_time() {
        assert_eq!(
            ident_time("Ani Example <ani@example.com> 1765000000 +0530"),
            "1765000000 +0530"
        );
    }

    #[test]
    fn fast_import_quotes_paths() {
        let s = fast_import_stream(
            "A <a@x> 1 +0000",
            "C <c@x> 1 +0000",
            "msg",
            &Oid::new("p"),
            &Oid::new("t"),
            "docs/my \"reports\"",
        );
        assert!(s.contains("data 3\nmsg\nfrom p\n"));
        assert!(s.ends_with("M 040000 t \"docs/my \\\"reports\\\"\"\n\n"));
    }
}
