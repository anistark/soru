//! The pull: bring a folder down without cloning, or bring upstream's changes into a tracked
//! folder while keeping local ones.

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::engine::{Change, ChangeKind, Engine, Files, Kind, Oid};
use crate::exit::{Code, Failure, Result};
use crate::lfs::{self, Pointer};
use crate::push::{Ui, unresolved};
use crate::state::{self, Config, State};
use crate::sync::{self, Conflict};
use crate::target::Target;

/// Where base copies go inside a checkout, so merges get every blob in one download.
const BASE_PREFIX: &str = ".soru-base/";

pub struct Request<'a> {
    pub dir: &'a Path,
    pub target: &'a Target,
    /// Merge files changed on both sides instead of leaving them.
    pub merge: bool,
    /// The folder's tracking state. `None` means a first pull into an empty folder.
    pub state: Option<&'a State>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Report {
    pub remote: String,
    pub branch: String,
    pub path: String,
    pub dir: PathBuf,
    pub tip: Oid,
    /// A first pull into an empty folder.
    pub fresh: bool,
    /// What changed in the folder.
    pub changes: Vec<Change>,
    /// Changed on both sides and merged cleanly.
    pub merged: Vec<String>,
    /// Left for the user: conflict markers in the file, or upstream's copy in `.soru/theirs/`.
    pub conflicts: Vec<String>,
    /// Changed on both sides and left alone (no `--merge`), with how.
    #[serde(serialize_with = "crate::exit::serialize_notes")]
    pub unmerged: Vec<(String, &'static str)>,
    /// You changed it, they deleted it: kept yours.
    pub kept: Vec<String>,
    /// You deleted it, they changed it: brought theirs back.
    pub restored: Vec<String>,
    /// Submodules, which soru doesn't write.
    pub skipped: Vec<String>,
    /// Local changes that are still to push.
    pub to_push: usize,
}

impl Report {
    /// What's left for the user after the pull, as a failure: files changed on both sides and
    /// left alone (exit 3, `unmerged`), or conflicts to resolve before pushing (exit 3,
    /// `unresolved`). `None` when the folder is clean.
    pub fn problem(&self) -> Option<Failure> {
        if !self.unmerged.is_empty() {
            return Some(
                Failure::coded(
                    Code::Unmerged,
                    format!(
                        "left {} alone: changed on both sides",
                        crate::plan::files(self.unmerged.len())
                    ),
                )
                .with_details(
                    self.unmerged
                        .iter()
                        .map(|(p, how)| format!("{}  ({how})", crate::plan::join(&self.path, p))),
                )
                .with_hint("run `soru pull --merge` to merge them"),
            );
        }
        if !self.conflicts.is_empty() {
            return Some(
                Failure::coded(
                    Code::Unresolved,
                    format!(
                        "{} to resolve before you push",
                        crate::plan::files(self.conflicts.len())
                    ),
                )
                .with_details(
                    self.conflicts
                        .iter()
                        .map(|p| crate::plan::join(&self.path, p)),
                )
                .with_hint(
                    "edit out the conflict markers; for a binary file, upstream's copy is in \
                     .soru/theirs/<path>: decide, then delete it",
                ),
            );
        }
        None
    }
}

pub fn run<E: Engine>(engine: &mut E, req: &Request<'_>, ui: &mut dyn Ui) -> Result<Report> {
    let target = req.target;
    let path = target.path.as_str();
    let branch = match &target.branch {
        Some(branch) => branch.clone(),
        None => engine.default_branch()?,
    };
    ui.info(&format!("fetching {branch} from {}", target.remote));
    let fetched = engine.fetch_tip(&branch)?;
    if !fetched.filtered {
        ui.warn(&format!(
            "the server doesn't support filtered fetches, so one full snapshot of {branch} was \
             downloaded"
        ));
    }
    let tip = fetched.tip;
    crate::push::note_outer_attributes(engine, &tip, path, ui)?;
    let upstream = match engine.entry(&tip, path)? {
        Some(e) if e.kind == Kind::Tree => engine.tree_files(&e.oid)?,
        Some(e) => {
            return Err(Failure::coded(
                Code::PathNotFolder,
                format!("{path} is a {} on {branch}, not a folder", e.kind.noun()),
            )
            .with_hint(match path.rsplit_once('/') {
                Some((parent, _)) => {
                    format!("soru pulls folders: pull the one it's in, {parent}")
                }
                None => {
                    "soru pulls folders, and this one sits at the top of the repository".to_string()
                }
            }));
        }
        None => {
            return Err(Failure::coded(
                Code::MissingPath,
                format!("{path} doesn't exist on {branch}"),
            )
            .with_hint("check the path; `soru push` creates it"));
        }
    };

    let mut report = Report {
        remote: target.remote.clone(),
        branch: branch.clone(),
        path: path.to_string(),
        dir: req.dir.to_path_buf(),
        tip: tip.clone(),
        ..Report::default()
    };
    let config = Config {
        remote: target.remote.clone(),
        branch,
        path: path.to_string(),
    };
    let files = match req.state {
        None => fresh(engine, req.dir, &upstream, &mut report, ui)?,
        Some(state) => update(engine, req, state, &upstream, &mut report, ui)?,
    };
    let placed: Vec<String> = report
        .changes
        .iter()
        .filter(|c| c.kind != ChangeKind::Deleted)
        .map(|c| c.path.clone())
        .chain(report.restored.iter().cloned())
        .collect();
    download_lfs(engine, &target.remote, req.dir, &placed, ui)?;
    let mut conflicts = report.conflicts.clone();
    if let Some(state) = req.state {
        for open in unresolved(req.dir, state) {
            if !conflicts.contains(&open) {
                conflicts.push(open);
            }
        }
    }
    let new_state = State::new(&tip, &files, conflicts).keeping_branches(req.state);
    state::save(req.dir, &config, &new_state)?;
    Ok(report)
}

/// A first pull: write every file into an empty folder.
fn fresh<E: Engine>(
    engine: &mut E,
    dir: &Path,
    upstream: &Files,
    report: &mut Report,
    ui: &mut dyn Ui,
) -> Result<Files> {
    if is_non_empty(dir)? {
        return Err(Failure::coded(
            Code::NotEmpty,
            format!("{} isn't empty, and soru doesn't track it", dir.display()),
        )
        .with_hint("pull into a new or empty folder"));
    }
    fs::create_dir_all(dir).map_err(|e| Failure::io("create", dir, &e))?;
    let (write, skipped): (Files, Files) = upstream
        .clone()
        .into_iter()
        .partition(|(_, e)| e.kind != Kind::Commit);
    report.skipped = skipped.into_keys().collect();
    let clashing = crate::push::left_alone(dir, &[&write], ui);
    let write: Files = write
        .into_iter()
        .filter(|(p, _)| !clashing.contains(p))
        .collect();
    let from = engine.checkout(&write)?;
    for path in write.keys() {
        place(&from.join(path), &inside(dir, path)?)?;
    }
    report.fresh = true;
    report.changes = write
        .keys()
        .map(|p| Change {
            kind: ChangeKind::Added,
            path: p.clone(),
        })
        .collect();
    Ok(write)
}

/// Bring upstream's changes into a tracked folder. Returns the folder's new file map.
fn update<E: Engine>(
    engine: &mut E,
    req: &Request<'_>,
    state: &State,
    upstream: &Files,
    report: &mut Report,
    ui: &mut dyn Ui,
) -> Result<Files> {
    let dir = req.dir;
    let tree = engine.write_dir(dir, None)?;
    for skipped in &tree.skipped {
        ui.warn(&format!(
            "left out {skipped}: it's a separate git repository"
        ));
    }
    let local = engine.tree_files(&tree.oid)?;
    let base = state.files();
    let all: Vec<String> = local
        .keys()
        .chain(base.keys())
        .chain(upstream.keys())
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let ignored: std::collections::BTreeSet<String> =
        engine.ignored(dir, &all)?.into_iter().collect();
    let subs = sync::submodules(&[&base, upstream]);
    let clashing = crate::push::left_alone(dir, &[&local, &base, upstream], ui);
    let decision = sync::decide(&local, &base, upstream, false, &|p| {
        ignored.contains(p) || subs.contains(p) || clashing.contains(p)
    });
    report.to_push = decision.send.len();

    // Everything to download, in one batch.
    let mut need = Files::new();
    for (path, entry) in &decision.take {
        if let Some(e) = entry.as_ref().filter(|e| e.kind != Kind::Commit) {
            need.insert(path.clone(), e.clone());
        }
    }
    if req.merge {
        for c in &decision.conflicts {
            if let Some(u) = c.upstream.as_ref().filter(|e| e.kind != Kind::Commit) {
                need.insert(c.path.clone(), u.clone());
            }
            if let Some(b) = c.base.as_ref().filter(|e| e.is_regular_file()) {
                need.insert(format!("{BASE_PREFIX}{}", c.path), b.clone());
            }
        }
    }
    let from = if need.is_empty() {
        PathBuf::new()
    } else {
        // The folder's .gitattributes decide how files are written (line endings), so the
        // checkout always has them, though only the files above are copied into the folder.
        for (path, entry) in upstream {
            if path.rsplit('/').next() == Some(".gitattributes") {
                need.entry(path.clone()).or_insert_with(|| entry.clone());
            }
        }
        engine.checkout(&need)?
    };

    let mut files = base.clone();
    // Deletions first, so a file can replace a folder.
    for (path, entry) in &decision.take {
        if entry.is_none() {
            remove(dir, path)?;
            files.remove(path);
        }
    }
    for (path, entry) in &decision.take {
        let Some(e) = entry else { continue };
        if e.kind == Kind::Commit {
            report.skipped.push(path.clone());
            continue;
        }
        place(&from.join(path), &inside(dir, path)?)?;
        files.insert(path.clone(), e.clone());
    }
    report.changes = decision
        .take_changes(&local)
        .into_iter()
        .filter(|c| !report.skipped.contains(&c.path))
        .collect();
    for path in &decision.same {
        if let Some(u) = upstream.get(path) {
            files.insert(path.clone(), u.clone());
        }
    }

    let conflicted: Vec<String> = decision.conflicts.iter().map(|c| c.path.clone()).collect();
    let lfs: BTreeSet<String> = if req.merge {
        engine.lfs_paths(dir, &conflicted)?.into_iter().collect()
    } else {
        BTreeSet::new()
    };
    for c in &decision.conflicts {
        if !req.merge {
            report.unmerged.push((c.path.clone(), c.describe()));
            continue;
        }
        resolve(
            engine,
            dir,
            &from,
            c,
            lfs.contains(&c.path),
            &mut files,
            report,
        )?;
    }
    // Upstream's copy of a conflicted LFS file is a pointer: fetch the real file.
    let theirs: Vec<(Pointer, PathBuf)> = lfs
        .iter()
        .map(|p| state::theirs_path(dir, p))
        .filter_map(|t| read_pointer(&t).map(|p| (p, t)))
        .collect();
    if !theirs.is_empty() {
        let mut credentials = |url: &str| engine.http_credentials(url);
        lfs::download(&req.target.remote, &theirs, &mut credentials)?;
    }
    Ok(files)
}

/// Replace the LFS pointer files among `placed` (by the folder's `.gitattributes`) with their
/// content, in one batch.
fn download_lfs<E: Engine>(
    engine: &mut E,
    remote: &str,
    dir: &Path,
    placed: &[String],
    ui: &mut dyn Ui,
) -> Result<()> {
    if placed.is_empty() {
        return Ok(());
    }
    let wanted: Vec<(Pointer, PathBuf)> = engine
        .lfs_paths(dir, placed)?
        .into_iter()
        .map(|p| dir.join(p))
        .filter_map(|full| read_pointer(&full).map(|p| (p, full)))
        .collect();
    if wanted.is_empty() {
        return Ok(());
    }
    let bytes: u64 = wanted.iter().map(|(p, _)| p.size).sum();
    ui.info(&format!(
        "downloading {} from Git LFS ({})",
        crate::plan::files(wanted.len()),
        crate::plan::bytes(bytes)
    ));
    let mut credentials = |url: &str| engine.http_credentials(url);
    lfs::download(remote, &wanted, &mut credentials)?;
    Ok(())
}

/// The pointer in the file at `path`, if it holds one (and isn't a symlink).
fn read_pointer(path: &Path) -> Option<Pointer> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 1024 {
        return None;
    }
    Pointer::parse(&fs::read(path).ok()?)
}

/// `pull --merge` for one file changed on both sides.
fn resolve<E: Engine>(
    engine: &mut E,
    dir: &Path,
    from: &Path,
    c: &Conflict,
    is_lfs: bool,
    files: &mut Files,
    report: &mut Report,
) -> Result<()> {
    let path = &c.path;
    let seen = |files: &mut Files| match &c.upstream {
        Some(u) => files.insert(path.clone(), u.clone()),
        None => files.remove(path),
    };
    match (&c.local, &c.upstream) {
        (None, Some(u)) if u.kind != Kind::Commit => {
            place(&from.join(path), &inside(dir, path)?)?;
            report.restored.push(path.clone());
        }
        (Some(_), None) => report.kept.push(path.clone()),
        (Some(l), Some(u)) if l.is_regular_file() && u.is_regular_file() && !is_lfs => {
            let ours = read(&dir.join(path))?;
            let theirs = read(&from.join(path))?;
            let base = match &c.base {
                Some(b) if b.is_regular_file() => read(&from.join(format!("{BASE_PREFIX}{path}")))?,
                _ => Vec::new(),
            };
            if [&ours, &theirs, &base].iter().any(|b| is_binary(b)) {
                keep_theirs(dir, from, path, report)?;
            } else {
                let (merged, conflicted) = engine.merge(&base, &ours, &theirs)?;
                let dst = inside(dir, path)?;
                fs::write(&dst, merged).map_err(|e| Failure::io("write", &dst, &e))?;
                if conflicted {
                    report.conflicts.push(path.clone());
                } else {
                    report.merged.push(path.clone());
                }
            }
        }
        (_, Some(u)) if u.kind != Kind::Commit => keep_theirs(dir, from, path, report)?,
        _ => {
            report.unmerged.push((path.clone(), c.describe()));
            return Ok(());
        }
    }
    seen(files);
    Ok(())
}

/// A conflict soru can't merge: keep the local file, put upstream's beside it in `.soru/theirs/`.
fn keep_theirs(dir: &Path, from: &Path, path: &str, report: &mut Report) -> Result<()> {
    place(&from.join(path), &state::theirs_path(dir, path))?;
    report.conflicts.push(path.to_string());
    Ok(())
}

fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8000).any(|b| *b == 0)
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| Failure::io("read", path, &e))
}

fn is_non_empty(dir: &Path) -> Result<bool> {
    match fs::read_dir(dir) {
        Ok(mut entries) => Ok(entries.next().is_some()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(Failure::io("open", dir, &e)),
    }
}

/// `dir/path`, after checking that no folder on the way is a symbolic link: writing through
/// one would put files outside the folder.
fn inside(dir: &Path, path: &str) -> Result<PathBuf> {
    // Left alone long before this (push::left_alone): checked again where it matters most.
    if let Some(why) = crate::names::danger(path) {
        return Err(
            Failure::error(format!("won't write {path}: {why}")).with_hint(
                "a repository shouldn't hold a name like that: look at it on the host before \
             trusting the rest",
            ),
        );
    }
    let mut at = dir.to_path_buf();
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    for (i, part) in parts.iter().enumerate() {
        at.push(part);
        if i + 1 == parts.len() {
            break;
        }
        let is_link = fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink());
        if is_link {
            let link = parts[..=i].join("/");
            return Err(Failure::coded(
                Code::Symlink,
                format!(
                    "won't write {path}: {link} in {} is a symbolic link, and writing through it \
                 could change files outside the folder",
                    dir.display()
                ),
            )
            .with_hint(format!(
                "replace {link} with a real folder, or add {link}/ to .soruignore"
            )));
        }
    }
    Ok(at)
}

/// Copy `src` (a file or symlink from a checkout) to `dst`, replacing whatever is there.
fn place(src: &Path, dst: &Path) -> Result<()> {
    let fail = |e: std::io::Error| Failure::io("write", dst, &e);
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(fail)?;
    }
    if let Ok(meta) = fs::symlink_metadata(dst) {
        if meta.is_dir() {
            fs::remove_dir_all(dst).map_err(fail)?;
        } else {
            fs::remove_file(dst).map_err(fail)?;
        }
    }
    let meta = fs::symlink_metadata(src).map_err(|e| Failure::io("read", src, &e))?;
    #[cfg(unix)]
    if meta.file_type().is_symlink() {
        let link = fs::read_link(src).map_err(fail)?;
        return std::os::unix::fs::symlink(link, dst).map_err(fail);
    }
    let _ = meta;
    fs::copy(src, dst).map(|_| ()).map_err(fail)
}

/// Delete a file from the folder, then any folders it leaves empty.
fn remove(dir: &Path, path: &str) -> Result<()> {
    let file = inside(dir, path)?;
    match fs::remove_file(&file) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => {
            return Err(Failure::io("delete", &file, &e));
        }
    }
    let mut parent = file.parent();
    while let Some(p) = parent {
        if p == dir || fs::remove_dir(p).is_err() {
            break;
        }
        parent = p.parent();
    }
    Ok(())
}

/// The folder a first pull goes into when none is given: the path's last segment.
pub fn default_dir(target: &Target) -> PathBuf {
    PathBuf::from(target.path.rsplit('/').next().unwrap_or(&target.path))
}
