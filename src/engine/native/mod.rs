//! The [`Engine`] built on gitoxide (`gix`): push, pull and status without a `git` binary.
//!
//! Like [`GitCli`](super::git_cli::GitCli), it works in a throwaway bare repository. Objects
//! arrive lazily, the way a partial clone fetches them: the tip commit alone, then one tree
//! per level of the target path (`filter tree:0`), then the target folder's trees
//! (`filter blob:none`), and file contents only for files a pull writes. So the download grows
//! with the path's depth, not with the repository.
//!
//! Pushing is soru's own (gix can't push): a pack of what this run created, sent to
//! receive-pack as a compare-and-swap against the tip the commit was built on.
//!
//! `pull --merge` and signed commits still run git (`git merge-file`, `git commit-tree -S`)
//! against the scratch repository, which is a normal Git repository on disk.

pub(crate) mod auth;
mod wire;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use gix::ObjectId;
use gix::bstr::ByteSlice;
use gix::dir::walk::EmissionMode;
use gix::objs::tree::{EntryKind, EntryMode};

use super::{
    Change, ChangeKind, CommitSpec, DirTree, Engine, Entry, Fetched, Files, Kind, Oid, PushOutcome,
    Scratch, Update, git_cli,
};
use crate::exit::{Code, Failure, Result};

const SHA1: gix::hash::Kind = gix::hash::Kind::Sha1;

pub struct Native {
    remote: String,
    scratch: Scratch,
    git_dir: PathBuf,
    repo: gix::Repository,
    upload: Option<wire::Upload>,
    /// Where each branch was when fetched (`None`: it doesn't exist). Pushes compare-and-swap
    /// against this.
    tips: HashMap<String, Option<ObjectId>>,
    /// Objects the server has: everything it sent, and everything its trees name.
    on_server: HashSet<ObjectId>,
    /// Objects this run made: the folder's blobs and trees, rebuilt trees, commits.
    created: HashSet<ObjectId>,
    /// The server ignored filters, so fetches bring whole snapshots.
    unfiltered: bool,
    /// Refs already listed on the open connection. Listing one again (after a stale push)
    /// reconnects: a long-lived upload-pack (file://, SSH) may answer from a stale ref cache.
    listed: HashSet<String>,
    checkouts: u32,
}

/// For answers the built-in engine can't make sense of.
const TRY_GIT: &str = "try it with your own git (--engine git); if only the built-in engine \
    fails, please report it at https://github.com/anistark/soru/issues";

/// A gix error as a [`Failure`]: "couldn't <what>", with the error's causes as details.
fn fail<E: std::error::Error>(what: &str) -> impl FnOnce(E) -> Failure + '_ {
    move |e| {
        Failure::error(format!("couldn't {what}"))
            .with_details(wire::chain(&e))
            .with_hint(
                "the reasons are above; if they don't settle it, your own git does the same \
                 job: --engine git",
            )
    }
}

fn id(oid: &Oid) -> Result<ObjectId> {
    ObjectId::from_hex(oid.as_str().as_bytes())
        .map_err(|_| Failure::bug(format!("`{oid}` isn't an object id")))
}

fn hex(id: ObjectId) -> Oid {
    Oid::new(id.to_string())
}

/// The mode as `git ls-tree` prints it (`040000`, `100644`): state files store these strings,
/// so both engines must agree.
fn mode_string(mode: EntryMode) -> String {
    format!("{:06o}", mode.value())
}

fn entry_of(mode: EntryMode, oid: ObjectId) -> Entry {
    Entry::from_mode(&mode_string(mode), hex(oid))
}

fn entry_kind(mode: &str) -> Result<EntryKind> {
    Ok(match mode {
        "040000" | "40000" => EntryKind::Tree,
        "100644" => EntryKind::Blob,
        "100755" => EntryKind::BlobExecutable,
        "120000" => EntryKind::Link,
        "160000" => EntryKind::Commit,
        _ => return Err(Failure::bug(format!("unknown file mode {mode}"))),
    })
}

/// Path components, for gix's tree editor.
fn components(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|c| !c.is_empty())
}

impl Native {
    /// Create the scratch repository. Connects to `remote` only when something needs it.
    pub fn new(remote: &str) -> Result<Self> {
        let scratch = Scratch::create()?;
        let git_dir = scratch.fresh_repo_dir()?;
        let repo = gix::init_bare(&git_dir).map_err(fail("set up a scratch repository"))?;
        Ok(Self {
            remote: remote.to_string(),
            scratch,
            git_dir,
            repo,
            upload: None,
            tips: HashMap::new(),
            on_server: HashSet::new(),
            created: HashSet::new(),
            unfiltered: false,
            listed: HashSet::new(),
            checkouts: 0,
        })
    }

    /// Like [`Native::new`], but blind to the user's git config and environment, with a fixed
    /// identity (unit tests).
    #[cfg(test)]
    pub fn isolated(remote: &str) -> Result<Self> {
        let mut engine = Self::new(remote)?;
        let options = gix::open::Options::isolated()
            .config_overrides(["user.name=soru", "user.email=soru@example.com"]);
        engine.repo = gix::open_opts(&engine.git_dir, options)
            .map_err(fail("open the scratch repository"))?;
        Ok(engine)
    }

    fn upload(&mut self) -> Result<&mut wire::Upload> {
        if self.upload.is_none() {
            self.upload = Some(wire::Upload::open(&self.remote)?);
        }
        Ok(self.upload.as_mut().expect("just opened"))
    }

    /// Fetch `wants` into the scratch repository and note what the server has.
    fn fetch(&mut self, wants: &[ObjectId], filter: Option<&str>, deepen: bool) -> Result<()> {
        let filter = if self.unfiltered { None } else { filter };
        let pack_dir = self.git_dir.join("objects").join("pack");
        let Some(index) = self.upload()?.fetch(wants, filter, deepen, &pack_dir)? else {
            return Ok(());
        };
        let index =
            gix::odb::pack::index::File::at(&index, SHA1).map_err(fail("read a fetched pack"))?;
        let ids: Vec<ObjectId> = index.iter().map(|e| e.oid).collect();
        for oid in ids {
            self.on_server.insert(oid);
            let header = self
                .repo
                .find_header(oid)
                .map_err(fail("read a fetched object"))?;
            if header.kind() == gix::objs::Kind::Tree {
                let tree = self.decoded_tree(oid)?;
                self.on_server.extend(tree.entries.iter().map(|e| e.oid));
            }
        }
        Ok(())
    }

    fn has(&self, oid: ObjectId) -> bool {
        oid.is_empty_tree() || self.repo.has_object(oid)
    }

    /// A tree that's already local.
    fn decoded_tree(&self, oid: ObjectId) -> Result<gix::objs::Tree> {
        if oid.is_empty_tree() {
            return Ok(gix::objs::Tree::empty());
        }
        let tree = self.repo.find_tree(oid).map_err(fail("read a tree"))?;
        let decoded = tree.decode().map_err(fail("read a tree"))?;
        Ok(decoded.into())
    }

    /// A tree, fetched alone (no subtrees) if it isn't local yet.
    fn tree(&mut self, oid: ObjectId) -> Result<gix::objs::Tree> {
        if !self.has(oid) {
            self.fetch(&[oid], Some("tree:0"), false)?;
        }
        self.decoded_tree(oid)
    }

    /// The root tree of a commit, or the tree itself.
    fn root_tree(&mut self, treeish: ObjectId) -> Result<ObjectId> {
        if treeish.is_empty_tree() {
            return Ok(treeish);
        }
        if !self.has(treeish) {
            self.fetch(&[treeish], Some("tree:0"), false)?;
        }
        let header = self
            .repo
            .find_header(treeish)
            .map_err(fail("read an object"))?;
        match header.kind() {
            gix::objs::Kind::Tree => Ok(treeish),
            gix::objs::Kind::Commit => {
                let commit = self
                    .repo
                    .find_commit(treeish)
                    .map_err(fail("read a commit"))?;
                Ok(commit.tree_id().map_err(fail("read a commit"))?.detach())
            }
            other => Err(Failure::bug(format!(
                "{treeish} is a {other}, not a commit or tree"
            ))),
        }
    }

    /// The entry at `path` under `root`, fetching one tree per level.
    fn entry_in(&mut self, root: ObjectId, path: &str) -> Result<Option<Entry>> {
        let parts: Vec<&str> = components(path).collect();
        let Some((last, dirs)) = parts.split_last() else {
            return Ok(Some(Entry::from_mode("040000", hex(root))));
        };
        let mut tree = root;
        for dir in dirs {
            let found = self
                .tree(tree)?
                .entries
                .into_iter()
                .find(|e| e.filename == dir.as_bytes());
            match found {
                Some(e) if e.mode.is_tree() => tree = e.oid,
                _ => return Ok(None),
            }
        }
        Ok(self
            .tree(tree)?
            .entries
            .into_iter()
            .find(|e| e.filename == last.as_bytes())
            .map(|e| entry_of(e.mode, e.oid)))
    }

    /// Every file under `root` if all its trees are local, `None` if one is missing.
    fn local_files(&self, root: ObjectId) -> Result<Option<Files>> {
        let mut files = Files::new();
        let mut pending = vec![(root, String::new())];
        while let Some((tree, prefix)) = pending.pop() {
            if !self.has(tree) {
                return Ok(None);
            }
            for e in self.decoded_tree(tree)?.entries {
                let path = format!("{prefix}{}", e.filename.to_str_lossy());
                if e.mode.is_tree() {
                    pending.push((e.oid, format!("{path}/")));
                } else {
                    files.insert(path, entry_of(e.mode, e.oid));
                }
            }
        }
        Ok(Some(files))
    }

    /// Make every tree under `root` local (one `blob:none` fetch if any is missing).
    fn complete(&mut self, root: ObjectId) -> Result<Files> {
        if let Some(files) = self.local_files(root)? {
            return Ok(files);
        }
        self.fetch(&[root], Some("blob:none"), false)?;
        self.local_files(root)?.ok_or_else(|| {
            Failure::error(format!(
                "{} didn't send all the folders under {}",
                self.remote,
                root.to_hex_with_len(12)
            ))
            .with_hint(TRY_GIT)
        })
    }

    fn write_object(&mut self, object: impl gix::objs::WriteTo) -> Result<ObjectId> {
        let oid = self
            .repo
            .write_object(object)
            .map_err(fail("write an object"))?
            .detach();
        self.created.insert(oid);
        Ok(oid)
    }

    /// `base` with `updates` applied (`None` removes). Trees on the updated paths must be local.
    fn edit(
        &mut self,
        base: ObjectId,
        updates: &[(String, Option<(EntryKind, ObjectId)>)],
    ) -> Result<ObjectId> {
        let mut editor = self
            .repo
            .edit_tree(base)
            .map_err(fail("read a tree"))?
            .detach();
        for (path, entry) in updates {
            let result = match entry {
                Some((kind, oid)) => editor.upsert(components(path), *kind, *oid).map(|_| ()),
                None => editor.remove(components(path)).map(|_| ()),
            };
            result.map_err(fail("build a tree"))?;
        }
        let repo = &self.repo;
        let created = &mut self.created;
        editor
            .write(|tree| {
                let oid = repo.write_object(tree).map_err(|e| e.to_string())?.detach();
                created.insert(oid);
                Ok(oid)
            })
            .map_err(|e: String| Failure::scratch("write a tree", &e))
    }

    /// The folder's `.soruignore`, plus `/.soru/`, as the scratch repository's excludes.
    fn write_excludes(&self, dir: &Path) -> Result<()> {
        let mut excludes = String::from("/.soru/\n");
        match fs::read_to_string(dir.join(".soruignore")) {
            Ok(text) => excludes.push_str(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Failure::io("read", dir.join(".soruignore"), &e)),
        }
        let info = self.git_dir.join("info");
        fs::create_dir_all(&info)
            .and_then(|()| fs::write(info.join("exclude"), excludes))
            .map_err(|e| Failure::scratch("set up excludes", &e))
    }

    /// The scratch repository with `dir` as its work tree, for gix's ignore and attribute rules.
    fn with_worktree(&self, dir: &Path) -> Result<gix::Repository> {
        self.write_excludes(dir)?;
        let mut repo = self.repo.clone();
        repo.set_workdir(Some(dir.to_path_buf()))
            .map_err(fail("open the folder"))?;
        Ok(repo)
    }

    /// A git command against the scratch repository, for what still needs git.
    fn git(&self, args: &[&str], what: &str) -> Result<Command> {
        let found = Command::new("git")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
        if !found {
            return Err(Failure::coded(
                Code::GitMissing,
                format!("soru needs git to {what}, and git isn't installed"),
            )
            .with_hint("install git, or use --engine native without --merge and --sign"));
        }
        let mut cmd = Command::new("git");
        cmd.args(args);
        git_cli::prepare(&mut cmd, &self.git_dir, &self.scratch.path);
        Ok(cmd)
    }

    /// The committer from the environment and git config, with the time.
    fn committer(&self) -> Result<gix::actor::Signature> {
        let missing = || {
            Failure::coded(Code::Identity, "soru doesn't know who you are").with_hint(
                "set it with `git config --global user.name \"Your Name\"` and \
                 `git config --global user.email you@example.com`",
            )
        };
        let sig = self.repo.committer().ok_or_else(missing)?;
        let sig = sig.map_err(fail("read your identity"))?;
        let sig: gix::actor::Signature = sig.into();
        if sig.name.is_empty() || sig.email.is_empty() {
            return Err(missing());
        }
        Ok(sig)
    }

    /// Which of `paths` have `filter=lfs` by the `.gitattributes` in `repo`'s work tree.
    fn lfs_in(&self, repo: &gix::Repository, paths: &[String]) -> Result<Vec<String>> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let index = gix::index::State::new(SHA1);
        let mut stack = repo
            .attributes_only(
                &index,
                gix::worktree::stack::state::attributes::Source::WorktreeThenIdMapping,
            )
            .map_err(fail("read .gitattributes"))?;
        let mut outcome = stack.selected_attribute_matches(["filter"]);
        let mut lfs = Vec::new();
        for path in paths {
            let platform = stack
                .at_entry(path.as_str(), None)
                .map_err(fail("read .gitattributes"))?;
            platform.matching_attributes(&mut outcome);
            let is_lfs = outcome.iter_selected().any(|m| {
                matches!(m.assignment.state, gix::attrs::StateRef::Value(v) if v.as_bstr() == "lfs")
            });
            if is_lfs {
                lfs.push(path.clone());
            }
        }
        Ok(lfs)
    }

    /// What `commit` needs that the server doesn't have, as a pack.
    fn pack_for(&self, commit: ObjectId) -> Result<Vec<u8>> {
        let mut objects = Vec::new();
        let mut seen = HashSet::new();
        let mut pending = vec![commit];
        while let Some(oid) = pending.pop() {
            let new = self.created.contains(&oid) && !self.on_server.contains(&oid);
            if !new || !seen.insert(oid) {
                continue;
            }
            let object = self.repo.find_object(oid).map_err(fail("read an object"))?;
            match object.kind {
                gix::objs::Kind::Commit => {
                    let commit = object.clone().into_commit();
                    pending.push(commit.tree_id().map_err(fail("read a commit"))?.detach());
                }
                gix::objs::Kind::Tree => {
                    pending.extend(self.decoded_tree(oid)?.entries.iter().map(|e| e.oid));
                }
                _ => {}
            }
            objects.push((object.kind, object.data.clone()));
        }
        wire::write_pack(&objects)
    }
}

impl Engine for Native {
    fn default_branch(&mut self) -> Result<String> {
        let refs = self.upload()?.ls_refs(&["HEAD"])?;
        refs.iter()
            .find(|r| r.name == "HEAD")
            .and_then(|r| r.symref.as_deref()?.strip_prefix("refs/heads/"))
            .map(String::from)
            .ok_or_else(|| {
                Failure::coded(
                    Code::MissingBranch,
                    format!("couldn't find the default branch of {}", self.remote),
                )
                .with_hint(
                    "the repository may be empty; otherwise name the branch: \
                     <remote>@<branch>:<path>",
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
        if gix::validate::reference::name(refname.as_bytes().as_bstr()).is_err() {
            return Err(
                Failure::usage(format!("`{branch}` isn't a valid branch name"))
                    .with_hint(crate::target::BRANCH_RULES),
            );
        }
        if !self.listed.insert(refname.clone()) {
            self.upload = None;
            self.listed = HashSet::from([refname.clone()]);
        }
        let refs = self.upload()?.ls_refs(&[&refname])?;
        let Some(tip) = refs.iter().find(|r| r.name == refname).map(|r| r.target) else {
            self.tips.insert(branch.to_string(), None);
            return Ok(None);
        };
        let filtered = self.upload()?.can_filter();
        if filtered {
            self.fetch(&[tip], Some("tree:0"), true)?;
        } else {
            // Without filters, the only small fetch is the whole snapshot at depth 1.
            self.unfiltered = true;
            self.fetch(&[tip], None, true)?;
        }
        self.tips.insert(branch.to_string(), Some(tip));
        Ok(Some(Fetched {
            tip: hex(tip),
            filtered,
        }))
    }

    fn entry(&mut self, treeish: &Oid, path: &str) -> Result<Option<Entry>> {
        let root = self.root_tree(id(treeish)?)?;
        self.entry_in(root, path)
    }

    fn write_dir(&mut self, dir: &Path, seed: Option<&Oid>) -> Result<DirTree> {
        let dir = fs::canonicalize(dir).map_err(|e| Failure::io("open", dir, &e))?;
        let repo = self.with_worktree(&dir)?;
        let index = gix::index::State::new(SHA1);
        let options = repo
            .dirwalk_options()
            .map_err(fail("list the folder's files"))?
            .emit_untracked(EmissionMode::Matching)
            .emit_ignored(None)
            .emit_pruned(false)
            .emit_empty_directories(false)
            .recurse_repositories(false)
            .classify_untracked_bare_repositories(true);
        let mut collect = gix::dir::walk::delegate::Collect::default();
        repo.dirwalk(
            &index,
            None::<&str>,
            &AtomicBool::new(false),
            options,
            &mut collect,
        )
        .map_err(fail("list the folder's files"))?;

        let mut files = Vec::new();
        let mut skipped = Vec::new();
        for (entry, _) in collect.into_entries_by_path() {
            if entry.status != gix::dir::entry::Status::Untracked {
                continue;
            }
            let path = entry.rela_path.to_str_lossy().into_owned();
            if path == ".git" || path.starts_with(".git/") {
                continue;
            }
            match entry.disk_kind {
                Some(gix::dir::entry::Kind::File) => files.push((path, false)),
                Some(gix::dir::entry::Kind::Symlink) => files.push((path, true)),
                Some(gix::dir::entry::Kind::Repository) => skipped.push(path),
                _ => {}
            }
        }
        let has_attributes = files
            .iter()
            .any(|(p, _)| p.rsplit('/').next() == Some(".gitattributes"));
        let regular: Vec<String> = files
            .iter()
            .filter(|(_, is_link)| !is_link)
            .map(|(p, _)| p.clone())
            .collect();
        let lfs_paths: std::collections::BTreeSet<String> = if has_attributes {
            self.lfs_in(&repo, &regular)?.into_iter().collect()
        } else {
            Default::default()
        };
        let mut lfs = Vec::new();
        let mut filters = Filters::new(&repo)?;
        let mut updates = Vec::with_capacity(files.len());
        for (path, is_link) in files {
            let full = dir.join(&path);
            let read = |e: std::io::Error| Failure::io("read", &full, &e);
            let (kind, data) = if is_link {
                let target = fs::read_link(&full).map_err(read)?;
                let target = gix::path::into_bstr(target)
                    .map_err(fail("read a symlink"))?
                    .into_owned();
                (EntryKind::Link, Vec::from(target))
            } else {
                let kind = if is_executable(&full) {
                    EntryKind::BlobExecutable
                } else {
                    EntryKind::Blob
                };
                if lfs_paths.contains(&path) {
                    let (blob, pointer) = crate::lfs::clean(&full)?;
                    if let Some(pointer) = pointer {
                        lfs.push(crate::lfs::LocalObject {
                            path: path.clone(),
                            pointer,
                        });
                    }
                    (kind, blob)
                } else {
                    let raw = fs::read(&full).map_err(read)?;
                    (kind, filters.for_git(&repo, &path, raw)?)
                }
            };
            let blob = repo
                .write_blob(&data)
                .map_err(fail("hash a file"))?
                .detach();
            self.created.insert(blob);
            updates.push((path, Some((kind, blob))));
        }
        drop(filters);
        drop(repo);
        let base = match seed {
            Some(seed) => {
                let seed = id(seed)?;
                self.complete(seed)?;
                seed
            }
            None => ObjectId::empty_tree(SHA1),
        };
        let tree = self.edit(base, &updates)?;
        Ok(DirTree {
            oid: hex(tree),
            skipped,
            lfs,
        })
    }

    fn commit(&mut self, spec: &CommitSpec<'_>) -> Result<Oid> {
        let parent = id(spec.parent)?;
        let parent_root = self.root_tree(parent)?;
        // The trees on the path must be local for the editor; they are, from entry() lookups,
        // but fetch any that aren't (one per level).
        let parts: Vec<&str> = components(spec.path).collect();
        let mut tree = parent_root;
        for dir in parts.iter().take(parts.len().saturating_sub(1)) {
            let next = self
                .tree(tree)?
                .entries
                .into_iter()
                .find(|e| e.filename == dir.as_bytes() && e.mode.is_tree());
            match next {
                Some(e) => tree = e.oid,
                None => break,
            }
        }
        if !self.has(tree) {
            self.tree(tree)?;
        }
        let root = self.edit(
            parent_root,
            &[(
                spec.path.to_string(),
                Some((EntryKind::Tree, id(spec.subtree)?)),
            )],
        )?;

        let committer = self.committer()?;
        let author = match spec.author {
            Some(who) => {
                let (name, email) = who
                    .rsplit_once('<')
                    .map(|(n, e)| (n.trim(), e.trim_end_matches('>').trim()))
                    .unwrap_or((who, ""));
                gix::actor::Signature {
                    name: name.into(),
                    email: email.into(),
                    time: committer.time,
                }
            }
            None => match self.repo.author() {
                Some(sig) => sig.map_err(fail("read your identity"))?.into(),
                None => committer.clone(),
            },
        };
        if spec.sign {
            let ident = |s: &gix::actor::Signature| format!("{} <{}> {}", s.name, s.email, s.time);
            let tree = root.to_string();
            let cmd = self.git(
                &[
                    "commit-tree",
                    "-S",
                    &tree,
                    "-p",
                    spec.parent.as_str(),
                    "-F",
                    "-",
                ],
                "sign commits",
            )?;
            let signed = git_cli::sign(cmd, &ident(&author), &ident(&committer), spec.message)?;
            self.created.insert(id(&signed)?);
            return Ok(signed);
        }
        let commit = gix::objs::Commit {
            tree: root,
            parents: vec![parent].into(),
            author,
            committer,
            encoding: None,
            message: spec.message.into(),
            extra_headers: Vec::new(),
        };
        Ok(hex(self.write_object(&commit)?))
    }

    fn identity(&mut self) -> Result<String> {
        let sig = self.committer()?;
        Ok(format!("{} <{}>", sig.name, sig.email))
    }

    fn signs_by_default(&mut self) -> Result<bool> {
        Ok(self
            .repo
            .config_snapshot()
            .boolean("commit.gpgsign")
            .unwrap_or(false))
    }

    fn push(&mut self, commit: &Oid, branch: &str, options: &[String]) -> Result<PushOutcome> {
        let new = id(commit)?;
        let expected = match self.tips.get(branch) {
            Some(tip) => *tip,
            None => {
                return Err(Failure::bug(format!(
                    "soru didn't fetch `{branch}` before pushing to it"
                )));
            }
        };
        let pack = self.pack_for(new)?;
        let refname = format!("refs/heads/{branch}");
        let report = wire::push(
            &self.remote,
            &wire::PushRequest {
                refname: &refname,
                expected,
                new,
                pack: &pack,
                options,
            },
        )?;
        Ok(match report {
            wire::PushReport::Ok => {
                self.tips.insert(branch.to_string(), Some(new));
                PushOutcome::Pushed
            }
            wire::PushReport::Stale => PushOutcome::Stale,
            wire::PushReport::Refused(why) => PushOutcome::Refused(why),
        })
    }

    fn changes(&mut self, from: Option<&Oid>, to: &Oid, path: Option<&str>) -> Result<Vec<Change>> {
        let mut side = |treeish: Option<&Oid>| -> Result<Files> {
            let Some(treeish) = treeish else {
                return Ok(Files::new());
            };
            let mut root = self.root_tree(id(treeish)?)?;
            if let Some(path) = path {
                match self.entry_in(root, path)? {
                    Some(e) if e.kind == Kind::Tree => root = id(&e.oid)?,
                    _ => return Ok(Files::new()),
                }
            }
            self.complete(root)
        };
        let before = side(from)?;
        let after = side(Some(to))?;
        let prefix = path
            .map(|p| format!("{}/", p.trim_end_matches('/')))
            .unwrap_or_default();
        let mut changes: Vec<Change> = Vec::new();
        for (p, entry) in &after {
            let kind = match before.get(p) {
                None => ChangeKind::Added,
                Some(old) if old != entry => ChangeKind::Modified,
                Some(_) => continue,
            };
            changes.push(Change {
                kind,
                path: format!("{prefix}{p}"),
            });
        }
        for p in before.keys().filter(|p| !after.contains_key(*p)) {
            changes.push(Change {
                kind: ChangeKind::Deleted,
                path: format!("{prefix}{p}"),
            });
        }
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(changes)
    }

    fn tree_files(&mut self, tree: &Oid) -> Result<Files> {
        self.complete(id(tree)?)
    }

    fn build_tree(&mut self, base: Option<&Oid>, updates: &[Update]) -> Result<Oid> {
        let base = match base {
            Some(base) => {
                let base = id(base)?;
                self.complete(base)?;
                base
            }
            None => ObjectId::empty_tree(SHA1),
        };
        let updates = updates
            .iter()
            .map(|(path, entry)| {
                let entry = match entry {
                    Some(e) => Some((entry_kind(&e.mode)?, id(&e.oid)?)),
                    None => None,
                };
                Ok((path.clone(), entry))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(hex(self.edit(base, &updates)?))
    }

    fn checkout(&mut self, files: &Files) -> Result<PathBuf> {
        let mut missing = Vec::new();
        for entry in files.values().filter(|e| e.kind == Kind::Blob) {
            let oid = id(&entry.oid)?;
            if !self.has(oid) && !missing.contains(&oid) {
                missing.push(oid);
            }
        }
        if !missing.is_empty() {
            // Every missing file in one request, and nothing else.
            self.fetch(&missing, None, false)?;
        }
        self.checkouts += 1;
        let dest = self
            .scratch
            .path
            .join(format!("checkout-{}", self.checkouts));
        fs::create_dir_all(&dest).map_err(|e| Failure::scratch("create a scratch folder", &e))?;
        // .gitattributes first, as stored: they decide how the other files are written.
        let is_attributes = |p: &str| p.rsplit('/').next() == Some(".gitattributes");
        let (attributes, rest): (Vec<_>, Vec<_>) = files
            .iter()
            .filter(|(_, e)| e.kind == Kind::Blob)
            .partition(|(p, _)| is_attributes(p));
        for (path, entry) in &attributes {
            let blob = self
                .repo
                .find_object(id(&entry.oid)?)
                .map_err(fail("read a downloaded file"))?;
            write_file(&dest.join(path), &entry.mode, &blob.data)
                .map_err(|e| Failure::scratch(&format!("write {path}"), &e))?;
        }
        let repo = self.with_worktree(&dest)?;
        let mut filters = Filters::new(&repo)?;
        for (path, entry) in rest {
            let blob = repo
                .find_object(id(&entry.oid)?)
                .map_err(fail("read a downloaded file"))?;
            let data = if entry.mode == "120000" {
                blob.data.clone()
            } else {
                filters.for_worktree(&repo, path, &blob.data)?
            };
            write_file(&dest.join(path), &entry.mode, &data)
                .map_err(|e| Failure::scratch(&format!("write {path}"), &e))?;
        }
        Ok(dest)
    }

    fn merge(&mut self, base: &[u8], ours: &[u8], theirs: &[u8]) -> Result<(Vec<u8>, bool)> {
        let cmd = self.git(git_cli::MERGE_ARGS, "merge files (pull --merge)")?;
        let dir = self.scratch.path.join("merge");
        git_cli::merge_file(cmd, &dir, base, ours, theirs)
    }

    fn lfs_paths(&mut self, dir: &Path, paths: &[String]) -> Result<Vec<String>> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let dir = fs::canonicalize(dir).map_err(|e| Failure::io("open", dir, &e))?;
        let repo = self.with_worktree(&dir)?;
        self.lfs_in(&repo, paths)
    }

    fn http_credentials(&mut self, url: &str) -> Result<Option<(String, String)>> {
        Ok(auth::credentials_for(url))
    }

    fn can_push(&mut self, _tip: &Oid, _branch: &str) -> Result<()> {
        wire::can_push(&self.remote)
    }

    fn credential_source(&mut self) -> Option<String> {
        auth::source(&self.remote)
    }

    fn ignored(&mut self, dir: &Path, paths: &[String]) -> Result<Vec<String>> {
        if paths.is_empty() || !dir.join(".soruignore").exists() {
            return Ok(Vec::new());
        }
        let dir = fs::canonicalize(dir).map_err(|e| Failure::io("open", dir, &e))?;
        let repo = self.with_worktree(&dir)?;
        let index = gix::index::State::new(SHA1);
        let mut excludes = repo
            .excludes(
                &index,
                None,
                gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
            )
            .map_err(fail("read .soruignore"))?;
        let mut ignored = Vec::new();
        for path in paths {
            let platform = excludes
                .at_entry(path.as_str(), None)
                .map_err(fail("read .soruignore"))?;
            if platform.is_excluded() {
                ignored.push(path.clone());
            }
        }
        Ok(ignored)
    }
}

/// gix's filter pipeline (`text`, `eol`, `ident`, `working-tree-encoding`, `core.autocrlf`,
/// filter drivers) for a repository with a work tree, minus the `lfs` driver: soru does LFS
/// itself.
struct Filters {
    pipeline: gix::filter::plumbing::Pipeline,
    attributes: gix::worktree::Stack,
}

impl Filters {
    fn new(repo: &gix::Repository) -> Result<Self> {
        let index = gix::index::State::new(SHA1);
        let attributes = repo
            .attributes_only(
                &index,
                gix::worktree::stack::state::attributes::Source::WorktreeThenIdMapping,
            )
            .map_err(fail("read .gitattributes"))?
            .detach();
        let mut options =
            gix::filter::Pipeline::options(repo).map_err(fail("read the filter settings"))?;
        options.drivers.retain(|d| d.name != "lfs");
        let context = repo
            .command_context()
            .map_err(fail("read the filter settings"))?;
        Ok(Self {
            pipeline: gix::filter::plumbing::Pipeline::new(context, SHA1, options),
            attributes,
        })
    }

    /// `data` (the file at `path`) as `git add` would store it.
    fn for_git(&mut self, repo: &gix::Repository, path: &str, data: Vec<u8>) -> Result<Vec<u8>> {
        use gix::filter::plumbing::pipeline::convert::ToGitOutcome;
        let what = format!("apply .gitattributes to {path}");
        let entry = self
            .attributes
            .at_path(Path::new(path), None, &repo.objects)
            .map_err(fail(&what))?;
        let outcome = self
            .pipeline
            .convert_to_git(
                &data[..],
                Path::new(path),
                &mut |_, attrs| {
                    entry.matching_attributes(attrs);
                },
                &mut |_| Ok(None),
            )
            .map_err(fail(&what))?;
        let converted = match outcome {
            ToGitOutcome::Unchanged(_) => None,
            ToGitOutcome::Buffer(bytes) => Some(bytes.to_vec()),
            ToGitOutcome::Process(mut read) => {
                let mut out = Vec::new();
                std::io::Read::read_to_end(&mut read, &mut out).map_err(fail(&what))?;
                Some(out)
            }
        };
        Ok(converted.unwrap_or(data))
    }

    /// `data` (stored at `path`) as a checkout would write it.
    fn for_worktree(&mut self, repo: &gix::Repository, path: &str, data: &[u8]) -> Result<Vec<u8>> {
        use gix::filter::plumbing::driver::apply::MaybeDelayed;
        use gix::filter::plumbing::pipeline::convert::ToWorktreeOutcome;
        let what = format!("apply .gitattributes to {path}");
        let entry = self
            .attributes
            .at_entry(path, None, &repo.objects)
            .map_err(fail(&what))?;
        let outcome = self
            .pipeline
            .convert_to_worktree(
                data,
                path.as_bytes().as_bstr(),
                &mut |_, attrs| {
                    entry.matching_attributes(attrs);
                },
                Default::default(),
            )
            .map_err(fail(&what))?;
        Ok(match outcome {
            ToWorktreeOutcome::Unchanged(bytes) => bytes.to_vec(),
            ToWorktreeOutcome::Buffer(bytes) => bytes.to_vec(),
            ToWorktreeOutcome::Process(MaybeDelayed::Immediate(mut read)) => {
                let mut out = Vec::new();
                std::io::Read::read_to_end(&mut read, &mut out).map_err(fail(&what))?;
                out
            }
            ToWorktreeOutcome::Process(MaybeDelayed::Delayed(_)) => {
                return Err(Failure::error(format!(
                    "a filter driver delayed {path}, which the built-in engine doesn't support"
                ))
                .with_hint("use your own git, which waits for the driver: --engine git"));
            }
        })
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

fn write_file(target: &Path, mode: &str, data: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if mode == "120000" {
            let link = <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(data);
            return std::os::unix::fs::symlink(link, target);
        }
        fs::write(target, data)?;
        if mode == "100755" {
            fs::set_permissions(target, fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = mode;
        fs::write(target, data)
    }
}
