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

use crate::engine::{Change, EMPTY_TREE, Engine, Files, Kind, Oid, PushOutcome};
use crate::exit::{Exit, Failure, Result};
use crate::plan::{self, Counts};
use crate::state::{self, Config, State};
use crate::sync::{self, Conflict};
use crate::target::Target;

/// Retries after the branch moved but the target path didn't.
pub const MAX_RETRIES: u32 = 3;

/// Replace mode asks before deleting more than this many files upstream.
pub const DELETE_CONFIRM_THRESHOLD: usize = 10;

/// How the folder combines with what's already at the target path.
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
}

/// Where messages and questions go.
pub trait Ui {
    fn info(&mut self, message: &str);
    fn warn(&mut self, message: &str);
    /// Ask a yes/no question. `None` when there's nobody to ask (no TTY).
    fn confirm(&mut self, question: &str) -> Option<bool>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Pushed { commit: Oid },
    UpToDate,
    DryRun,
}

/// What happened, for the summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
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
}

/// What the push found at the target path on a tip.
struct Upstream {
    tip: Oid,
    current: Option<crate::engine::Entry>,
    /// The folder's tree, when there's a folder at the path.
    tree: Option<Oid>,
}

fn look<E: Engine>(engine: &mut E, tip: Oid, path: &str) -> Result<Upstream> {
    let current = engine.entry(&tip, path)?;
    let tree = current
        .as_ref()
        .filter(|e| e.kind == Kind::Tree)
        .map(|e| e.oid.clone());
    Ok(Upstream { tip, current, tree })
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
    let up = look(engine, fetched.tip, path)?;
    if let (Mode::Add, Some(entry)) = (req.mode, &up.current) {
        return Err(Failure::new(
            Exit::Conflict,
            format!(
                "{path} already exists on {branch} (a {}), and --mode add never overwrites",
                entry.kind.noun()
            ),
        )
        .with_hint("use --mode replace or --mode overlay to update it"));
    }

    let ctx = Context {
        req,
        branch: &branch,
        path,
    };
    let (report, local) = match req.state {
        Some(state) if req.mode != Mode::Add => tracked(engine, &ctx, state, up, ui)?,
        _ => untracked(engine, &ctx, up, ui)?,
    };

    if req.record && report.status != Status::DryRun {
        let synced = match &report.status {
            Status::Pushed { commit } => commit,
            _ => &report.base,
        };
        let config = Config {
            remote: target.remote.clone(),
            branch: branch.clone(),
            path: path.to_string(),
        };
        if let Err(e) = state::save(req.dir, &config, &State::new(synced, &local, Vec::new())) {
            ui.warn(&format!(
                "the push worked, but soru couldn't record it in .soru/: {}",
                e.message
            ));
        }
    }
    Ok(report)
}

struct Context<'a> {
    req: &'a Request<'a>,
    branch: &'a str,
    path: &'a str,
}

impl Context<'_> {
    fn report(&self, status: Status, up: &Upstream, changes: Vec<Change>) -> Report {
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
        }
    }

    fn message(&self) -> String {
        self.req
            .message
            .map_or_else(|| format!("soru: update {}", self.path), String::from)
    }

    fn refused(&self, why: Vec<String>) -> Failure {
        Failure::new(
            Exit::Rejected,
            format!(
                "{} refused the push to {}",
                self.req.target.remote, self.branch
            ),
        )
        .with_details(why)
        .with_hint(
            "check that you can push to this branch; a protected branch only accepts changes \
             through a pull request",
        )
    }

    fn gave_up(&self) -> Failure {
        Failure::error(format!(
            "{} kept moving; gave up after {MAX_RETRIES} retries",
            self.branch
        ))
        .with_hint("nothing was pushed; try again")
    }
}

/// Hash the folder (without seeding), warning about left-out nested repositories.
fn hash_folder<E: Engine>(engine: &mut E, dir: &Path, ui: &mut dyn Ui) -> Result<Oid> {
    let tree = engine.write_dir(dir, None)?;
    for skipped in &tree.skipped {
        ui.warn(&format!(
            "left out {skipped}: it's a separate git repository"
        ));
    }
    if tree.oid.as_str() == EMPTY_TREE {
        return Err(
            Failure::error(format!("{} has no files to push", dir.display())).with_hint(
                "Git can't store an empty folder; check that .gitignore and .soruignore don't \
                 exclude everything",
            ),
        );
    }
    Ok(tree.oid)
}

/// v0.1: the path becomes the folder (replace), gains its files (overlay), or is created (add).
fn untracked<E: Engine>(
    engine: &mut E,
    ctx: &Context<'_>,
    mut up: Upstream,
    ui: &mut dyn Ui,
) -> Result<(Report, Files)> {
    let req = ctx.req;
    let local_tree = hash_folder(engine, req.dir, ui)?;
    let local = engine.tree_files(&local_tree)?;
    let tree = match (req.mode, &up.tree) {
        (Mode::Overlay, Some(existing)) => engine.write_dir(req.dir, Some(existing))?.oid,
        _ => local_tree,
    };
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

    let message = ctx.message();
    let start = up.current.clone();
    let mut retries = 0;
    loop {
        let commit = engine.commit(&up.tip, ctx.path, &tree, &message, req.author)?;
        match engine.push(&commit, ctx.branch)? {
            PushOutcome::Pushed => {
                return Ok((ctx.report(Status::Pushed { commit }, &up, changes), local));
            }
            PushOutcome::Refused(why) => return Err(ctx.refused(why)),
            PushOutcome::Stale => {
                retries += 1;
                if retries > MAX_RETRIES {
                    return Err(ctx.gave_up());
                }
                let tip = engine.fetch_tip(ctx.branch)?.tip;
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
    mut up: Upstream,
    ui: &mut dyn Ui,
) -> Result<(Report, Files)> {
    let req = ctx.req;
    let open = unresolved(req.dir, state);
    if !open.is_empty() {
        return Err(Failure::new(
            Exit::Conflict,
            "resolve the conflicts from your last pull before pushing",
        )
        .with_details(open)
        .with_hint(
            "edit the files to remove the conflict markers, and delete .soru/theirs/<path> once \
             you've decided on a binary file; then push",
        ));
    }

    let local_tree = hash_folder(engine, req.dir, ui)?;
    let local = engine.tree_files(&local_tree)?;
    let base = state.files();
    let overlay = req.mode == Mode::Overlay;
    let message = ctx.message();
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
        let decision = sync::decide(&local, &base, &upstream, overlay, &|p| ignored.contains(p));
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
        }
        let tree = engine.build_tree(up.tree.as_ref(), &decision.send)?;
        if tree.as_str() == EMPTY_TREE {
            return Err(Failure::error(format!(
                "this push would leave {} empty, and Git can't store an empty folder",
                ctx.path
            ))
            .with_hint("keep at least one file in the folder"));
        }
        let commit = engine.commit(&up.tip, ctx.path, &tree, &message, req.author)?;
        match engine.push(&commit, ctx.branch)? {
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
                let tip = engine.fetch_tip(ctx.branch)?.tip;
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
        Some(false) => Err(Failure::error("cancelled; nothing was pushed")),
        None => Err(Failure::error(format!(
            "refusing to delete {n} files from {branch}:{path} without confirmation"
        ))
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
    use crate::engine::{DirTree, Entry, Fetched, Update};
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

    /// A `GitCli` that runs `hook` right before each push, to simulate someone else pushing in
    /// between. Counts the pushes.
    struct Hooked<'a> {
        inner: GitCli,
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
        fn entry(&mut self, treeish: &Oid, path: &str) -> Result<Option<Entry>> {
            self.inner.entry(treeish, path)
        }
        fn write_dir(&mut self, dir: &Path, seed: Option<&Oid>) -> Result<DirTree> {
            self.inner.write_dir(dir, seed)
        }
        fn commit(
            &mut self,
            parent: &Oid,
            path: &str,
            subtree: &Oid,
            message: &str,
            author: Option<&str>,
        ) -> Result<Oid> {
            self.inner.commit(parent, path, subtree, message, author)
        }
        fn push(&mut self, commit: &Oid, branch: &str) -> Result<PushOutcome> {
            self.pushes += 1;
            (self.hook)(branch);
            self.inner.push(commit, branch)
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
    }

    fn engine(url: &str, hermetic: bool) -> GitCli {
        let vars = if hermetic { HERMETIC } else { IDENTITY };
        vars.iter()
            .fold(GitCli::new(url).unwrap(), |e, (k, v)| e.with_env(k, v))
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
        }
    }

    /// Run a push with the folder's saved state, like the CLI does. `before` runs once, right
    /// before the first push.
    fn run_on(
        url: &str,
        hermetic: bool,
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
            inner: engine(url, hermetic),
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
    fn suite(url: &str, hermetic: bool) {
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
        let report = run_on(url, hermetic, &request(&reports, &t, Mode::Replace), None).unwrap();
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
        let report = run_on(url, hermetic, &request(&reports, &t, Mode::Replace), None).unwrap();
        assert_eq!(report.status, Status::UpToDate);

        // overlay adds without deleting
        let extra = local.join("extra");
        write(&extra.join("more.txt"), "more\n");
        run_on(url, hermetic, &request(&extra, &t, Mode::Overlay), None).unwrap();
        let files = mirror.files(&branch);
        assert!(files.contains(&"data/reports/more.txt".to_string()));
        assert!(files.contains(&"data/reports/new.txt".to_string()));

        // add mode refuses an existing path
        let err = run_on(url, hermetic, &request(&extra, &t, Mode::Add), None).unwrap_err();
        assert_eq!(err.exit, Exit::Conflict);

        // someone pushes to another path in between: retry, both changes land
        write(&reports.join("new.txt"), "v2\n");
        let other = || mirror.commit_on(&branch, "src/other.rs", "changed\n");
        let report = run_on(
            url,
            hermetic,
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
        let remote = BareRemote::new();
        suite(&remote.url, true);
    }

    /// Run with `SORU_TEST_REMOTE=<url of a throwaway repo> cargo test real_host -- --ignored`.
    /// It pushes to a fresh `soru-test/…` branch and deletes it at the end.
    #[test]
    #[ignore = "needs SORU_TEST_REMOTE, a throwaway repository you can push to"]
    fn real_host() {
        let url = env::var("SORU_TEST_REMOTE").expect("set SORU_TEST_REMOTE");
        suite(&url, false);
    }

    #[test]
    fn delete_confirmation() {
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
        let err = run(&mut engine(&remote.url, true), &req, &mut ui).unwrap_err();
        assert_eq!(err.exit, Exit::Error);
        assert!(err.message.contains("refusing to delete 12 files"), "{err}");

        ui.answer = Some(false);
        let err = run(&mut engine(&remote.url, true), &req, &mut ui).unwrap_err();
        assert!(err.message.contains("cancelled"));

        ui.answer = Some(true);
        let report = run(&mut engine(&remote.url, true), &req, &mut ui).unwrap();
        assert!(matches!(report.status, Status::Pushed { .. }));
    }

    #[test]
    fn gives_up_when_the_branch_keeps_moving() {
        let remote = BareRemote::new();
        seed(&remote.url, "main", &[("a/x.txt", b"x\n")], true);
        let mirror = Mirror::new(&remote.url, true);
        let local = TempDir::new("moving");
        write(&local.join("y.txt"), "y\n");
        let t = target(&remote.url, "main", "a");
        let req = request(local.path(), &t, Mode::Replace);

        let mut n = 0;
        let mut engine = Hooked {
            inner: engine(&remote.url, true),
            hook: Box::new(|branch| {
                n += 1;
                mirror.commit_on(branch, "elsewhere.txt", &format!("{n}\n"));
            }),
            pushes: 0,
        };
        let err = run(&mut engine, &req, &mut Quiet::new()).unwrap_err();
        assert_eq!(err.exit, Exit::Error);
        assert!(err.message.contains("gave up after 3 retries"), "{err}");
        assert_eq!(engine.pushes, MAX_RETRIES + 1);
    }
}
