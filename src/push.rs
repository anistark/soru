//! The push: fetch the tip, hash the folder, plan, confirm, commit, push, and on a race either
//! retry or stop with a conflict.
//!
//! A tracked folder (one with `.soru/state.toml`) decides file by file against the state it
//! last synced with, so it keeps upstream changes it hasn't seen instead of overwriting them.
//! An untracked folder pushes like v0.1. Every successful push records the state.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use clap::ValueEnum;

use crate::engine::{
    Change, ChangeKind, CommitSpec, DirTree, EMPTY_TREE, Engine, Fetched, Files, Kind, Oid,
    PushOutcome, Update,
};
use crate::exit::{Code, Exit, Failure, Result};
use crate::lfs::{self, LocalObject};
use crate::plan::{self, Counts};
use crate::state::{self, Config, State};
use crate::sync::{self, Conflict};
use crate::target::Target;

/// Retries after the branch moved but the target path didn't.
pub const MAX_RETRIES: u32 = 3;

/// Replace mode asks before deleting more than this many files upstream.
pub const DELETE_CONFIRM_THRESHOLD: usize = 10;

/// How the folder combines with what's already at the target path.
#[allow(rustdoc::invalid_html_tags)] // `<path>` is also clap's --help text
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Mode {
    /// <path> becomes exactly the folder, deletions included
    Replace,
    /// Add and overwrite files, never delete
    Overlay,
    /// Fail if <path> already exists
    Add,
}

pub struct Request<'a> {
    pub dir: &'a Path,
    pub target: &'a Target,
    pub mode: Mode,
    pub message: Option<&'a str>,
    /// `Name <email>`; `None` uses the user's git identity.
    pub author: Option<&'a str>,
    pub dry_run: bool,
    pub yes: bool,
    /// The folder's tracking state. `None` pushes like v0.1.
    pub state: Option<&'a State>,
    /// Record the push in the folder's `.soru/` (off for a one-off push elsewhere).
    pub record: bool,
    /// Push to this branch instead of the target's, starting it from the target branch's tip
    /// when it doesn't exist yet.
    pub branch: Option<&'a str>,
    /// Passed to `git push -o`.
    pub push_options: &'a [String],
    /// Sign the commit; `None` follows the user's `commit.gpgsign`.
    pub sign: Option<bool>,
    /// Add a `Signed-off-by:` trailer for the committer.
    pub signoff: bool,
    /// `Name <email>` for `Co-authored-by:` trailers.
    pub co_authors: &'a [String],
}

/// Where messages and questions go.
pub trait Ui {
    fn info(&mut self, message: &str);
    fn warn(&mut self, message: &str);
    /// Ask a yes/no question. `None` when there's nobody to ask (no TTY).
    fn confirm(&mut self, question: &str) -> Option<bool>;
    /// Whether someone is there to answer the questions git asks itself, a login above all
    /// (git asks on the terminal, not through [`Ui::confirm`]). No by default, so `--json`,
    /// MCP and the library never stop on one: a login that isn't saved fails instead.
    fn interactive(&self) -> bool {
        false
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum Status {
    Pushed { commit: Oid },
    UpToDate,
    DryRun,
}

/// What happened, for the summary.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Report {
    #[serde(flatten)]
    pub status: Status,
    pub remote: String,
    pub branch: String,
    pub path: String,
    /// The tip the change sits on (or would sit on).
    pub base: Oid,
    /// Changes inside the target path, relative to it.
    pub changes: Vec<Change>,
    /// Upstream changes the folder doesn't have yet (tracked folders only).
    pub to_pull: Vec<Change>,
    /// Set when something other than a folder was at the path and the folder replaces it.
    pub replaces: Option<Kind>,
    /// With `--branch`: the target branch the change is meant for.
    pub into: Option<String>,
    /// Whether `branch` exists upstream after this run (it existed, or the push created it).
    pub branch_exists: bool,
    /// Files the push deleted (or would) upstream only because this folder doesn't have them.
    /// An untracked folder has no record of ever having had them, so they may be someone
    /// else's. Always empty for a tracked folder, whose deletions are its own. Relative to
    /// the target path.
    pub unseen_deletions: Vec<String>,
}

/// What the push found at the target path on a tip.
pub(crate) struct Upstream {
    tip: Oid,
    pub(crate) current: Option<crate::engine::Entry>,
    /// The folder's tree, when there's a folder at the path.
    tree: Option<Oid>,
}

pub(crate) fn look<E: Engine>(engine: &mut E, tip: Oid, path: &str) -> Result<Upstream> {
    let current = engine.entry(&tip, path)?;
    if current.is_none() {
        // A new path can only go below folders. If something on the way is a file, making
        // the path would delete that file, which nobody asked for.
        let parts: Vec<&str> = path.split('/').collect();
        for depth in 1..parts.len() {
            let above = parts[..depth].join("/");
            match engine.entry(&tip, &above)? {
                None => break,
                Some(e) if e.kind == Kind::Tree => {}
                Some(e) => {
                    let what = if e.kind == Kind::Commit {
                        "submodule"
                    } else {
                        "file"
                    };
                    return Err(Failure::coded(
                        Code::PathBlocked,
                        format!(
                            "{above} is a {what} upstream, so {path} can't be made without \
                             deleting it"
                        ),
                    )
                    .with_hint(format!(
                        "push to a path that doesn't go through {above}, or remove {above} \
                         upstream first"
                    )));
                }
            }
        }
    }
    let tree = current
        .as_ref()
        .filter(|e| e.kind == Kind::Tree)
        .map(|e| e.oid.clone());
    Ok(Upstream { tip, current, tree })
}

pub fn run<E: Engine>(engine: &mut E, req: &Request<'_>, ui: &mut dyn Ui) -> Result<Report> {
    let target = req.target;
    let path = target.path.as_str();
    let base_branch = match &target.branch {
        Some(branch) => branch.clone(),
        None => engine.default_branch()?,
    };
    let dest = req.branch.map_or_else(|| base_branch.clone(), String::from);

    ui.info(&format!("fetching {dest} from {}", target.remote));
    let (fetched, existed) = fetch_dest(engine, &dest, req.branch.map(|_| base_branch.as_str()))?;
    if !existed {
        ui.info(&format!(
            "{dest} doesn't exist yet; starting it from {base_branch}"
        ));
    }
    if !fetched.filtered {
        ui.warn(&format!(
            "the server doesn't support filtered fetches, so one full snapshot of {dest} was \
             downloaded"
        ));
    }
    note_outer_attributes(engine, &fetched.tip, path, ui)?;
    let up = look(engine, fetched.tip, path)?;
    if let (Mode::Add, Some(entry)) = (req.mode, &up.current) {
        return Err(Failure::coded(
            Code::PathExists,
            format!(
                "{path} already exists on {dest} (a {}), and --mode add never overwrites",
                entry.kind.noun()
            ),
        )
        .with_hint("use --mode replace or --mode overlay to update it"));
    }

    let mut message = req
        .message
        .map_or_else(|| format!("soru: update {path}"), String::from);
    let mut trailers = Vec::new();
    if req.signoff && !req.dry_run {
        trailers.push(format!("Signed-off-by: {}", engine.identity()?));
    }
    trailers.extend(
        req.co_authors
            .iter()
            .map(|who| format!("Co-authored-by: {who}")),
    );
    if !trailers.is_empty() {
        message = format!("{}\n\n{}", message.trim_end(), trailers.join("\n"));
    }
    let sign = match req.sign {
        Some(sign) => sign,
        None if req.dry_run => false,
        None => engine.signs_by_default()?,
    };

    let ctx = Context {
        req,
        branch: &dest,
        base_branch: &base_branch,
        path,
        message,
        sign,
        existed,
    };
    let tracking = req.state.filter(|_| req.mode != Mode::Add);
    let (report, local) = match tracking {
        Some(state) => {
            // On an existing review branch, compare with what this folder pushed there last.
            let base = match req.branch {
                Some(review) if existed => state.branch_files(review),
                _ => None,
            };
            let base = base.unwrap_or_else(|| state.files());
            tracked(engine, &ctx, state, &base, up, ui)?
        }
        None => untracked(engine, &ctx, up, ui)?,
    };
    if report.status == Status::DryRun {
        return Ok(report);
    }

    let synced = match &report.status {
        Status::Pushed { commit } => commit.clone(),
        _ => report.base.clone(),
    };
    let new_state = match (req.branch, tracking) {
        // A review push: remember what went to that branch, leave the target's sync alone.
        (Some(review), Some(state)) => {
            let mut st = state.clone();
            st.record_branch(review, &synced, &local);
            Some(st)
        }
        (None, _) if req.record => {
            Some(State::new(&synced, &local, Vec::new()).keeping_branches(req.state))
        }
        _ => None,
    };
    if let Some(st) = new_state {
        let config = Config {
            remote: target.remote.clone(),
            branch: base_branch.clone(),
            path: path.to_string(),
        };
        if let Err(e) = state::save(req.dir, &config, &st) {
            ui.warn(&format!(
                "the push worked, but soru couldn't record it in .soru/: {}",
                e.message
            ));
        }
    }
    Ok(report)
}

/// Fetch the branch the push goes to. With `start_from` (a `--branch` push), a missing
/// branch starts from that branch's tip. Returns whether the destination already existed.
fn fetch_dest<E: Engine>(
    engine: &mut E,
    dest: &str,
    start_from: Option<&str>,
) -> Result<(Fetched, bool)> {
    match start_from {
        None => Ok((engine.fetch_tip(dest)?, true)),
        Some(base) => match engine.branch_tip(dest)? {
            Some(fetched) => Ok((fetched, true)),
            None => Ok((engine.fetch_tip(base)?, false)),
        },
    }
}

struct Context<'a> {
    req: &'a Request<'a>,
    /// The branch pushed to.
    branch: &'a str,
    /// The target branch (the same as `branch` without `--branch`).
    base_branch: &'a str,
    path: &'a str,
    message: String,
    sign: bool,
    /// Whether `branch` existed before this push.
    existed: bool,
}

impl Context<'_> {
    fn report(&self, status: Status, up: &Upstream, changes: Vec<Change>) -> Report {
        let pushed = matches!(status, Status::Pushed { .. });
        let unseen_deletions = match self.req.state {
            Some(_) => Vec::new(),
            None => changes
                .iter()
                .filter(|c| c.kind == ChangeKind::Deleted)
                .map(|c| c.path.clone())
                .collect(),
        };
        Report {
            status,
            remote: self.req.target.remote.clone(),
            branch: self.branch.to_string(),
            path: self.path.to_string(),
            base: up.tip.clone(),
            changes,
            to_pull: Vec::new(),
            replaces: up
                .current
                .as_ref()
                .map(|e| e.kind)
                .filter(|k| *k != Kind::Tree),
            into: self.req.branch.map(|_| self.base_branch.to_string()),
            branch_exists: self.existed || pushed,
            unseen_deletions,
        }
    }

    fn commit<E: Engine>(&self, engine: &mut E, parent: &Oid, tree: &Oid) -> Result<Oid> {
        engine.commit(&CommitSpec {
            parent,
            path: self.path,
            subtree: tree,
            message: &self.message,
            author: self.req.author,
            sign: self.sign,
        })
    }

    fn push<E: Engine>(&self, engine: &mut E, commit: &Oid) -> Result<PushOutcome> {
        engine.push(commit, self.branch, self.req.push_options)
    }

    /// The destination's tip after a stale push (it may have been created meanwhile).
    fn refetch<E: Engine>(&self, engine: &mut E) -> Result<Oid> {
        let start_from = self.req.branch.map(|_| self.base_branch);
        Ok(fetch_dest(engine, self.branch, start_from)?.0.tip)
    }

    fn refused(&self, why: Vec<String>) -> Failure {
        let protected = why
            .iter()
            .any(|w| w.to_ascii_lowercase().contains("protected"));
        let hint = if protected {
            format!(
                "{} is protected: re-run with --pr to push to a soru/ branch and open a pull \
                 request instead",
                self.branch
            )
        } else {
            "check that you can push to this branch; a protected branch only accepts changes \
             through a pull request"
                .to_string()
        };
        Failure::new(
            Exit::Rejected,
            format!(
                "{} refused the push to {}",
                self.req.target.remote, self.branch
            ),
        )
        .with_details(why)
        .with_hint(hint)
        .with_code(if protected {
            Code::ProtectedBranch
        } else {
            Code::Refused
        })
    }

    fn gave_up(&self) -> Failure {
        Failure::coded(
            Code::GaveUp,
            format!(
                "{} kept moving; gave up after {MAX_RETRIES} retries",
                self.branch
            ),
        )
        .with_hint("nothing was pushed; try again")
    }
}

/// A [`Ui`] that says nothing (for repeats of a check that already warned).
pub struct Quiet;

impl Ui for Quiet {
    fn info(&mut self, _message: &str) {}
    fn warn(&mut self, _message: &str) {}
    fn confirm(&mut self, _question: &str) -> Option<bool> {
        None
    }
}

/// Hash the folder (without seeding), warning about left-out nested repositories.
fn hash_folder<E: Engine>(engine: &mut E, dir: &Path, ui: &mut dyn Ui) -> Result<DirTree> {
    let tree = engine.write_dir(dir, None)?;
    for skipped in &tree.skipped {
        ui.warn(&format!(
            "left out {skipped}: it's a separate git repository"
        ));
    }
    if tree.oid.as_str() == EMPTY_TREE {
        return Err(Failure::coded(
            Code::EmptyFolder,
            format!("{} has no files to push", dir.display()),
        )
        .with_hint(
            "Git can't store an empty folder; check that .gitignore and .soruignore don't \
                 exclude everything",
        ));
    }
    Ok(tree)
}

/// Upload the LFS files among `changes` (added or modified) before the commit that points at
/// them is pushed.
fn upload_lfs<E: Engine>(
    engine: &mut E,
    ctx: &Context<'_>,
    objects: &[LocalObject],
    changes: &[Change],
    ui: &mut dyn Ui,
) -> Result<()> {
    let changed: BTreeSet<&str> = changes
        .iter()
        .filter(|c| c.kind != ChangeKind::Deleted)
        .map(|c| c.path.as_str())
        .collect();
    let send: Vec<(lfs::Pointer, std::path::PathBuf)> = objects
        .iter()
        .filter(|o| changed.contains(o.path.as_str()))
        .map(|o| (o.pointer.clone(), ctx.req.dir.join(&o.path)))
        .collect();
    if send.is_empty() {
        return Ok(());
    }
    let bytes: u64 = send.iter().map(|(p, _)| p.size).sum();
    ui.info(&format!(
        "uploading {} to Git LFS ({})",
        plan::files(send.len()),
        plan::bytes(bytes)
    ));
    let refname = format!("refs/heads/{}", ctx.branch);
    let mut credentials = |url: &str| engine.http_credentials(url);
    lfs::upload(&ctx.req.target.remote, &refname, &send, &mut credentials)?;
    Ok(())
}

/// Say so when folders above `path` have `.gitattributes` files: soru applies only the folder's
/// own (their contents would be files outside the folder), so LFS or line-ending rules there
/// don't apply. Reads trees only.
pub fn note_outer_attributes<E: Engine>(
    engine: &mut E,
    tip: &Oid,
    path: &str,
    ui: &mut dyn Ui,
) -> Result<()> {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let mut found = Vec::new();
    for depth in 0..parts.len() {
        let candidate = match depth {
            0 => ".gitattributes".to_string(),
            _ => format!("{}/.gitattributes", parts[..depth].join("/")),
        };
        if engine.entry(tip, &candidate)?.is_some() {
            found.push(candidate);
        }
    }
    if !found.is_empty() {
        ui.info(&format!(
            "note: soru applies only this folder's .gitattributes, not {} (LFS or line-ending \
             rules there don't apply to it)",
            found.join(", ")
        ));
    }
    Ok(())
}

/// The paths (on any side) soru leaves alone: never written by a pull, never pushed, never
/// deleted upstream. Two kinds, each with a warning when there are any:
/// - names a checkout can't safely write (`.git/…`, `..`, `.soru/…`: see [`crate::names`]);
/// - on a case-insensitive file system, names that differ only in case from another.
pub fn left_alone(dir: &Path, sides: &[&Files], ui: &mut dyn Ui) -> BTreeSet<String> {
    let all: BTreeSet<&String> = sides.iter().flat_map(|files| files.keys()).collect();
    let mut found = crate::names::dangerous(all.iter().copied());
    if !found.is_empty() {
        let list: Vec<String> = found
            .iter()
            .map(|p| format!("{p} ({})", crate::names::danger(p).unwrap_or_default()))
            .collect();
        ui.warn(&format!(
            "left alone, because writing them wouldn't be safe: {}",
            list.join(", ")
        ));
    }
    if crate::case::ignores_case(dir) {
        let clashing = crate::case::collisions(all);
        if !clashing.is_empty() {
            let list: Vec<&str> = clashing.iter().map(String::as_str).collect();
            ui.warn(&format!(
                "left alone, because their names differ only in case and this folder's file \
                 system can't tell them apart: {}",
                list.join(", ")
            ));
        }
        found.extend(clashing);
    }
    found
}

/// A push keeps the upstream entries soru leaves alone. If some of them have names git itself
/// refuses to handle and the engine can't build a tree around them, stop: pushing would
/// silently delete them.
fn can_keep<E: Engine>(engine: &E, upstream: &Files, at: &str) -> Result<()> {
    let list: Vec<&str> = upstream
        .keys()
        .filter(|p| crate::names::refused_by_git(p))
        .map(String::as_str)
        .collect();
    if list.is_empty() || engine.keeps_any_name() {
        return Ok(());
    }
    Err(Failure::error(format!(
        "{at} holds names git refuses to handle, so the git engine can't push there without \
         deleting them: {}",
        list.join(", ")
    ))
    .with_hint("push with --engine native, which keeps them as they are"))
}

/// `tree` with the paths in `keep` set back to what `upstream` has (or removed, where upstream
/// has nothing): an untracked push never changes paths it can't represent locally.
pub fn keep_upstream_at<E: Engine>(
    engine: &mut E,
    tree: &Oid,
    keep: &BTreeSet<String>,
    upstream: &Files,
) -> Result<Oid> {
    if keep.is_empty() {
        return Ok(tree.clone());
    }
    let updates: Vec<Update> = keep
        .iter()
        .map(|p| (p.clone(), upstream.get(p).cloned()))
        .collect();
    engine.build_tree(Some(tree), &updates)
}

/// `tree` (the folder, listed in `files`) plus the submodules `upstream` has where the folder
/// has nothing: a folder can't hold a submodule, so replacing must not delete one.
pub fn keep_submodules<E: Engine>(
    engine: &mut E,
    tree: &Oid,
    files: &Files,
    upstream: &Oid,
) -> Result<Oid> {
    let theirs = engine.tree_files(upstream)?;
    let occupied = |path: &str| {
        files.keys().any(|p| {
            p == path
                || p.strip_prefix(path).is_some_and(|r| r.starts_with('/'))
                || path
                    .strip_prefix(p.as_str())
                    .is_some_and(|r| r.starts_with('/'))
        })
    };
    let keep: Vec<Update> = theirs
        .into_iter()
        .filter(|(p, e)| e.kind == Kind::Commit && !occupied(p))
        .map(|(p, e)| (p, Some(e)))
        .collect();
    if keep.is_empty() {
        return Ok(tree.clone());
    }
    engine.build_tree(Some(tree), &keep)
}

/// v0.1: the path becomes the folder (replace), gains its files (overlay), or is created (add).
fn untracked<E: Engine>(
    engine: &mut E,
    ctx: &Context<'_>,
    mut up: Upstream,
    ui: &mut dyn Ui,
) -> Result<(Report, Files)> {
    let req = ctx.req;
    let hashed = hash_folder(engine, req.dir, ui)?;
    let local_tree = hashed.oid.clone();
    let local = engine.tree_files(&local_tree)?;
    let mut tree = match (req.mode, &up.tree) {
        (Mode::Overlay, Some(existing)) => engine.write_dir(req.dir, Some(existing))?.oid,
        (Mode::Replace, Some(existing)) => keep_submodules(engine, &local_tree, &local, existing)?,
        _ => local_tree,
    };
    if let Some(existing) = up.tree.clone() {
        let upstream = engine.tree_files(&existing)?;
        let clashing = left_alone(req.dir, &[&local, &upstream], ui);
        can_keep(engine, &upstream, &format!("{}:{}", ctx.branch, ctx.path))?;
        tree = keep_upstream_at(engine, &tree, &clashing, &upstream)?;
    }
    if up.tree.as_ref() == Some(&tree) {
        return Ok((ctx.report(Status::UpToDate, &up, Vec::new()), local));
    }
    let changes = engine.changes(up.tree.as_ref(), &tree, None)?;
    if req.dry_run {
        return Ok((ctx.report(Status::DryRun, &up, changes), local));
    }
    if req.mode == Mode::Replace && !req.yes {
        confirm_deletes(&changes, ctx.branch, ctx.path, ui)?;
    }
    upload_lfs(engine, ctx, &hashed.lfs, &changes, ui)?;

    let start = up.current.clone();
    let mut retries = 0;
    loop {
        let commit = ctx.commit(engine, &up.tip, &tree)?;
        match ctx.push(engine, &commit)? {
            PushOutcome::Pushed => {
                return Ok((ctx.report(Status::Pushed { commit }, &up, changes), local));
            }
            PushOutcome::Refused(why) => return Err(ctx.refused(why)),
            PushOutcome::Stale => {
                retries += 1;
                if retries > MAX_RETRIES {
                    return Err(ctx.gave_up());
                }
                let tip = ctx.refetch(engine)?;
                let now = look(engine, tip, ctx.path)?;
                if now.current != start {
                    let upstream = engine.changes(Some(&up.tip), &now.tip, Some(ctx.path))?;
                    return Err(Failure::new(
                        Exit::Conflict,
                        format!(
                            "conflict: {} changed on {} since {} (now {}), so nothing was pushed",
                            ctx.path,
                            ctx.branch,
                            up.tip.short(),
                            now.tip.short()
                        ),
                    )
                    .with_details(
                        upstream
                            .iter()
                            .map(|c| format!("{}  {}", c.kind.letter(), c.path)),
                    )
                    .with_hint("bring those changes into your folder, then push again"));
                }
                ui.info(&format!(
                    "{} moved ({} -> {}) but {} is untouched, retrying",
                    ctx.branch,
                    up.tip.short(),
                    now.tip.short(),
                    ctx.path
                ));
                up = now;
            }
        }
    }
}

/// v0.2: send local changes since the last sync, keep upstream changes, stop on conflicts.
fn tracked<E: Engine>(
    engine: &mut E,
    ctx: &Context<'_>,
    state: &State,
    base: &Files,
    mut up: Upstream,
    ui: &mut dyn Ui,
) -> Result<(Report, Files)> {
    let req = ctx.req;
    let open = unresolved(req.dir, state);
    if !open.is_empty() {
        return Err(Failure::coded(
            Code::Unresolved,
            "resolve the conflicts from your last pull before pushing",
        )
        .with_details(open)
        .with_hint(
            "edit the files to remove the conflict markers, and delete .soru/theirs/<path> once \
             you've decided on a binary file; then push",
        ));
    }

    let hashed = hash_folder(engine, req.dir, ui)?;
    let local_tree = hashed.oid.clone();
    let local = engine.tree_files(&local_tree)?;
    let overlay = req.mode == Mode::Overlay;
    let mut retries = 0;
    loop {
        let upstream = match &up.tree {
            Some(tree) => engine.tree_files(tree)?,
            None => Files::new(),
        };
        let all: BTreeSet<String> = local
            .keys()
            .chain(base.keys())
            .chain(upstream.keys())
            .cloned()
            .collect();
        let ignored: BTreeSet<String> = engine
            .ignored(req.dir, &all.into_iter().collect::<Vec<_>>())?
            .into_iter()
            .collect();
        let subs = sync::submodules(&[base, &upstream]);
        let clashing = if retries == 0 {
            left_alone(req.dir, &[&local, base, &upstream], ui)
        } else {
            left_alone(req.dir, &[&local, base, &upstream], &mut Quiet)
        };
        can_keep(engine, &upstream, &format!("{}:{}", ctx.branch, ctx.path))?;
        let decision = sync::decide(&local, base, &upstream, overlay, &|p| {
            ignored.contains(p) || subs.contains(p) || clashing.contains(p)
        });
        if !decision.conflicts.is_empty() {
            return Err(conflict_failure(ctx, &decision.conflicts));
        }
        let changes = decision.send_changes(&upstream);
        let to_pull = decision.take_changes(&local);
        let with_pull = |mut r: Report| {
            r.to_pull = to_pull.clone();
            r
        };
        if decision.send.is_empty() {
            return Ok((
                with_pull(ctx.report(Status::UpToDate, &up, Vec::new())),
                local,
            ));
        }
        if retries == 0 {
            if req.dry_run {
                return Ok((with_pull(ctx.report(Status::DryRun, &up, changes)), local));
            }
            if req.mode == Mode::Replace && !req.yes {
                confirm_deletes(&changes, ctx.branch, ctx.path, ui)?;
            }
            upload_lfs(engine, ctx, &hashed.lfs, &changes, ui)?;
        }
        let tree = engine.build_tree(up.tree.as_ref(), &decision.send)?;
        if tree.as_str() == EMPTY_TREE {
            return Err(Failure::coded(
                Code::EmptyFolder,
                format!(
                    "this push would leave {} empty, and Git can't store an empty folder",
                    ctx.path
                ),
            )
            .with_hint("keep at least one file in the folder"));
        }
        let commit = ctx.commit(engine, &up.tip, &tree)?;
        match ctx.push(engine, &commit)? {
            PushOutcome::Pushed => {
                return Ok((
                    with_pull(ctx.report(Status::Pushed { commit }, &up, changes)),
                    local,
                ));
            }
            PushOutcome::Refused(why) => return Err(ctx.refused(why)),
            PushOutcome::Stale => {
                retries += 1;
                if retries > MAX_RETRIES {
                    return Err(ctx.gave_up());
                }
                let tip = ctx.refetch(engine)?;
                ui.info(&format!(
                    "{} moved ({} -> {}), checking your changes against it",
                    ctx.branch,
                    up.tip.short(),
                    tip.short()
                ));
                up = look(engine, tip, ctx.path)?;
            }
        }
    }
}

fn conflict_failure(ctx: &Context<'_>, conflicts: &[Conflict]) -> Failure {
    Failure::new(
        Exit::Conflict,
        format!(
            "conflict: {} changed on both sides of {}:{}, so nothing was pushed",
            plan::files(conflicts.len()),
            ctx.branch,
            ctx.path
        ),
    )
    .with_details(
        conflicts
            .iter()
            .map(|c| format!("{}  ({})", plan::join(ctx.path, &c.path), c.describe())),
    )
    .with_hint("run `soru pull --merge` to bring their changes in, resolve them, then push")
}

/// Paths still in conflict from `soru pull --merge`: a `.soru/theirs/` copy exists, or the file
/// still has conflict markers.
pub fn unresolved(dir: &Path, state: &State) -> Vec<String> {
    state
        .conflicts
        .iter()
        .filter(|p| state::theirs_path(dir, p).exists() || has_markers(&dir.join(p)))
        .cloned()
        .collect()
}

fn has_markers(file: &Path) -> bool {
    let Ok(bytes) = fs::read(file) else {
        return false;
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.lines();
    lines.any(|l| l.starts_with("<<<<<<< ")) && text.lines().any(|l| l.starts_with(">>>>>>> "))
}

fn confirm_deletes(changes: &[Change], branch: &str, path: &str, ui: &mut dyn Ui) -> Result<()> {
    let deleted = plan::deleted(changes, path);
    if deleted.len() <= DELETE_CONFIRM_THRESHOLD {
        return Ok(());
    }
    let n = deleted.len();
    let mut preview: Vec<String> = deleted.iter().take(10).cloned().collect();
    if n > 10 {
        preview.push(format!("… and {} more", n - 10));
    }
    let question = format!(
        "This deletes {n} files from {branch}:{path} ({}):\n  {}\nPush anyway?",
        Counts::of(changes).describe(),
        preview.join("\n  ")
    );
    match ui.confirm(&question) {
        Some(true) => Ok(()),
        Some(false) => Err(
            Failure::coded(Code::Cancelled, "cancelled; nothing was pushed")
                .with_hint("--dry-run lists every change; --mode overlay pushes without deleting"),
        ),
        None => Err(Failure::coded(
            Code::DeleteRefused,
            format!("refusing to delete {n} files from {branch}:{path} without confirmation"),
        )
        .with_details(preview)
        .with_hint("review the changes with --dry-run, then pass -y to confirm")),
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::engine::git_cli::GitCli;
    use crate::engine::native::Native;
    use crate::engine::{Entry, Fetched};
    use crate::testutil::{BareRemote, HERMETIC, IDENTITY, Mirror, TempDir, seed, write};

    /// Records messages; answers questions with `answer`.
    struct Quiet {
        answer: Option<bool>,
        log: Vec<String>,
    }

    impl Quiet {
        fn new() -> Self {
            Self {
                answer: None,
                log: Vec::new(),
            }
        }
    }

    impl Ui for Quiet {
        fn info(&mut self, message: &str) {
            self.log.push(message.to_string());
        }
        fn warn(&mut self, message: &str) {
            self.log.push(format!("warning: {message}"));
        }
        fn confirm(&mut self, _question: &str) -> Option<bool> {
            self.answer
        }
    }

    /// Which engine a test runs on.
    #[derive(Clone, Copy, Debug)]
    enum Which {
        Git,
        Native,
    }

    const ENGINES: [Which; 2] = [Which::Git, Which::Native];

    /// An engine that runs `hook` right before each push, to simulate someone else pushing in
    /// between. Counts the pushes.
    struct Hooked<'a> {
        inner: Box<dyn Engine>,
        hook: Box<dyn FnMut(&str) + 'a>,
        pushes: u32,
    }

    impl Engine for Hooked<'_> {
        fn default_branch(&mut self) -> Result<String> {
            self.inner.default_branch()
        }
        fn fetch_tip(&mut self, branch: &str) -> Result<Fetched> {
            self.inner.fetch_tip(branch)
        }
        fn branch_tip(&mut self, branch: &str) -> Result<Option<Fetched>> {
            self.inner.branch_tip(branch)
        }
        fn identity(&mut self) -> Result<String> {
            self.inner.identity()
        }
        fn signs_by_default(&mut self) -> Result<bool> {
            self.inner.signs_by_default()
        }
        fn entry(&mut self, treeish: &Oid, path: &str) -> Result<Option<Entry>> {
            self.inner.entry(treeish, path)
        }
        fn write_dir(&mut self, dir: &Path, seed: Option<&Oid>) -> Result<DirTree> {
            self.inner.write_dir(dir, seed)
        }
        fn commit(&mut self, spec: &CommitSpec<'_>) -> Result<Oid> {
            self.inner.commit(spec)
        }
        fn push(&mut self, commit: &Oid, branch: &str, options: &[String]) -> Result<PushOutcome> {
            self.pushes += 1;
            (self.hook)(branch);
            self.inner.push(commit, branch, options)
        }
        fn changes(
            &mut self,
            from: Option<&Oid>,
            to: &Oid,
            path: Option<&str>,
        ) -> Result<Vec<Change>> {
            self.inner.changes(from, to, path)
        }
        fn tree_files(&mut self, tree: &Oid) -> Result<Files> {
            self.inner.tree_files(tree)
        }
        fn build_tree(&mut self, base: Option<&Oid>, updates: &[Update]) -> Result<Oid> {
            self.inner.build_tree(base, updates)
        }
        fn checkout(&mut self, files: &Files) -> Result<PathBuf> {
            self.inner.checkout(files)
        }
        fn merge(&mut self, base: &[u8], ours: &[u8], theirs: &[u8]) -> Result<(Vec<u8>, bool)> {
            self.inner.merge(base, ours, theirs)
        }
        fn ignored(&mut self, dir: &Path, paths: &[String]) -> Result<Vec<String>> {
            self.inner.ignored(dir, paths)
        }
        fn lfs_paths(&mut self, dir: &Path, paths: &[String]) -> Result<Vec<String>> {
            self.inner.lfs_paths(dir, paths)
        }
        fn http_credentials(&mut self, url: &str) -> Result<Option<(String, String)>> {
            self.inner.http_credentials(url)
        }
        fn can_push(&mut self, tip: &Oid, branch: &str) -> Result<()> {
            self.inner.can_push(tip, branch)
        }
    }

    fn engine(url: &str, hermetic: bool, which: Which) -> Box<dyn Engine> {
        match which {
            Which::Git => {
                let vars = if hermetic { HERMETIC } else { IDENTITY };
                Box::new(
                    vars.iter()
                        .fold(GitCli::new(url).unwrap(), |e, (k, v)| e.with_env(k, v)),
                )
            }
            Which::Native if hermetic => Box::new(Native::isolated(url).unwrap()),
            Which::Native => Box::new(Native::new(url).unwrap()),
        }
    }

    fn target(url: &str, branch: &str, path: &str) -> Target {
        Target {
            remote: url.to_string(),
            branch: Some(branch.to_string()),
            path: path.to_string(),
        }
    }

    fn request<'a>(dir: &'a Path, target: &'a Target, mode: Mode) -> Request<'a> {
        Request {
            dir,
            target,
            mode,
            message: None,
            author: None,
            dry_run: false,
            yes: false,
            state: None,
            record: true,
            branch: None,
            push_options: &[],
            sign: None,
            signoff: false,
            co_authors: &[],
        }
    }

    /// Run a push with the folder's saved state, like the CLI does. `before` runs once, right
    /// before the first push.
    fn run_on(
        url: &str,
        hermetic: bool,
        which: Which,
        req: &Request<'_>,
        before: Option<Box<dyn FnOnce() + '_>>,
    ) -> Result<Report> {
        let saved = state::load_state(req.dir).unwrap();
        let req = Request {
            state: saved.as_ref(),
            ..*req
        };
        let mut once = before;
        let mut engine = Hooked {
            inner: engine(url, hermetic, which),
            hook: Box::new(move |_| {
                if let Some(f) = once.take() {
                    f();
                }
            }),
            pushes: 0,
        };
        run(&mut engine, &req, &mut Quiet::new())
    }

    /// Every push scenario, against any remote soru can push to. It works on a fresh branch so
    /// it can run against a real host.
    fn suite(url: &str, hermetic: bool, which: Which) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let branch = format!("soru-test/{}-{nanos}", std::process::id());
        seed(
            url,
            &branch,
            &[
                ("README.md", b"hi\n"),
                ("data/notes.txt", b"sibling\n"),
                ("data/reports/old.txt", b"old\n"),
                ("data/reports/keep.txt", b"keep\n"),
            ],
            hermetic,
        );
        let mirror = Mirror::new(url, hermetic);
        let local = TempDir::new("suite");
        let reports = local.join("reports");
        write(&reports.join("new.txt"), "new\n");
        write(&reports.join("keep.txt"), "keep\n");
        write(&reports.join("sub/deep.txt"), "deep\n");
        write(&reports.join(".gitignore"), "ignored.log\n");
        write(&reports.join("ignored.log"), "noise\n");
        let t = target(url, &branch, "data/reports");

        // replace
        let report = run_on(
            url,
            hermetic,
            which,
            &request(&reports, &t, Mode::Replace),
            None,
        )
        .unwrap();
        assert!(matches!(report.status, Status::Pushed { .. }));
        assert_eq!(Counts::of(&report.changes).describe(), "3 added, 1 deleted");
        let files = mirror.files(&branch);
        for want in [
            "data/reports/new.txt",
            "data/reports/sub/deep.txt",
            "data/notes.txt",
            "README.md",
        ] {
            assert!(
                files.contains(&want.to_string()),
                "missing {want}: {files:?}"
            );
        }
        for gone in ["data/reports/old.txt", "data/reports/ignored.log"] {
            assert!(!files.contains(&gone.to_string()), "{gone} should be gone");
        }

        // nothing to push
        let report = run_on(
            url,
            hermetic,
            which,
            &request(&reports, &t, Mode::Replace),
            None,
        )
        .unwrap();
        assert_eq!(report.status, Status::UpToDate);

        // overlay adds without deleting
        let extra = local.join("extra");
        write(&extra.join("more.txt"), "more\n");
        run_on(
            url,
            hermetic,
            which,
            &request(&extra, &t, Mode::Overlay),
            None,
        )
        .unwrap();
        let files = mirror.files(&branch);
        assert!(files.contains(&"data/reports/more.txt".to_string()));
        assert!(files.contains(&"data/reports/new.txt".to_string()));

        // add mode refuses an existing path
        let err = run_on(url, hermetic, which, &request(&extra, &t, Mode::Add), None).unwrap_err();
        assert_eq!(err.exit, Exit::Conflict);

        // someone pushes to another path in between: retry, both changes land
        write(&reports.join("new.txt"), "v2\n");
        let other = || mirror.commit_on(&branch, "src/other.rs", "changed\n");
        let report = run_on(
            url,
            hermetic,
            which,
            &request(&reports, &t, Mode::Replace),
            Some(Box::new(other)),
        )
        .unwrap();
        assert!(matches!(report.status, Status::Pushed { .. }));
        assert_eq!(mirror.show(&branch, "data/reports/new.txt"), "v2\n");
        assert!(mirror.files(&branch).contains(&"src/other.rs".to_string()));

        // someone pushes to the same path in between: conflict, nothing overwritten
        write(&reports.join("new.txt"), "mine\n");
        let theirs = || mirror.commit_on(&branch, "data/reports/new.txt", "theirs\n");
        let err = run_on(
            url,
            hermetic,
            which,
            &request(&reports, &t, Mode::Replace),
            Some(Box::new(theirs)),
        )
        .unwrap_err();
        assert_eq!(err.exit, Exit::Conflict, "{err}");
        assert!(
            err.details
                .iter()
                .any(|d| d.contains("data/reports/new.txt")),
            "{err}"
        );
        assert_eq!(mirror.show(&branch, "data/reports/new.txt"), "theirs\n");

        // history stays linear
        assert_eq!(mirror.merges(&branch), 0);
        mirror.delete_branch(&branch);
    }

    #[test]
    fn suite_on_a_local_remote() {
        for which in ENGINES {
            let remote = BareRemote::new();
            suite(&remote.url, true, which);
        }
    }

    /// Run with `SORU_TEST_REMOTE=<url of a throwaway repo> cargo test real_host -- --ignored`.
    /// It pushes to a fresh `soru-test/…` branch and deletes it at the end.
    #[test]
    #[ignore = "needs SORU_TEST_REMOTE, a throwaway repository you can push to"]
    fn real_host() {
        let url = env::var("SORU_TEST_REMOTE").expect("set SORU_TEST_REMOTE");
        for which in ENGINES {
            suite(&url, false, which);
        }
    }

    #[test]
    fn delete_confirmation() {
        for which in ENGINES {
            delete_confirmation_on(which);
        }
    }

    fn delete_confirmation_on(which: Which) {
        let remote = BareRemote::new();
        let files: Vec<(String, &[u8])> = (0..12)
            .map(|i| (format!("out/f{i}.txt"), &b"x\n"[..]))
            .collect();
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(p, c)| (p.as_str(), *c)).collect();
        seed(&remote.url, "main", &refs, true);
        let local = TempDir::new("deletes");
        write(&local.join("only.txt"), "one\n");
        let t = target(&remote.url, "main", "out");
        let req = request(local.path(), &t, Mode::Replace);

        let mut ui = Quiet::new();
        let err = run(&mut engine(&remote.url, true, which), &req, &mut ui).unwrap_err();
        assert_eq!(err.exit, Exit::Error);
        assert!(err.message.contains("refusing to delete 12 files"), "{err}");

        ui.answer = Some(false);
        let err = run(&mut engine(&remote.url, true, which), &req, &mut ui).unwrap_err();
        assert!(err.message.contains("cancelled"));

        ui.answer = Some(true);
        let report = run(&mut engine(&remote.url, true, which), &req, &mut ui).unwrap();
        assert!(matches!(report.status, Status::Pushed { .. }));
    }

    #[test]
    fn gives_up_when_the_branch_keeps_moving() {
        for which in ENGINES {
            gives_up_on(which);
        }
    }

    fn gives_up_on(which: Which) {
        let remote = BareRemote::new();
        seed(&remote.url, "main", &[("a/x.txt", b"x\n")], true);
        let mirror = Mirror::new(&remote.url, true);
        let local = TempDir::new("moving");
        write(&local.join("y.txt"), "y\n");
        let t = target(&remote.url, "main", "a");
        let req = request(local.path(), &t, Mode::Replace);

        let mut n = 0;
        let mut engine = Hooked {
            inner: engine(&remote.url, true, which),
            hook: Box::new(|branch| {
                n += 1;
                mirror.commit_on(branch, "elsewhere.txt", &format!("{n}\n"));
            }),
            pushes: 0,
        };
        let err = run(&mut engine, &req, &mut Quiet::new()).unwrap_err();
        assert_eq!(err.exit, Exit::Error);
        assert!(
            err.message.contains("gave up after 3 retries"),
            "{which:?}: {err}"
        );
        assert_eq!(engine.pushes, MAX_RETRIES + 1);
    }
}
