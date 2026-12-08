//! The push: fetch the tip, hash the folder, plan, confirm, commit, push, and on a race either
//! retry or stop with a conflict.

use std::path::Path;

use clap::ValueEnum;

use crate::engine::{Change, EMPTY_TREE, Engine, Kind, Oid, PushOutcome};
use crate::exit::{Exit, Failure, Result};
use crate::plan::{self, Counts};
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
    /// Set when something other than a folder was at the path and the folder replaces it.
    pub replaces: Option<Kind>,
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
    let mut base = fetched.tip;

    let current = engine.entry(&base, path)?;
    if let (Mode::Add, Some(entry)) = (req.mode, &current) {
        return Err(Failure::new(
            Exit::Conflict,
            format!(
                "{path} already exists on {branch} (a {}), and --mode add never overwrites",
                entry.kind.noun()
            ),
        )
        .with_hint("use --mode replace or --mode overlay to update it"));
    }
    let existing = current
        .as_ref()
        .filter(|e| e.kind == Kind::Tree)
        .map(|e| e.oid.clone());
    let replaces = current
        .as_ref()
        .map(|e| e.kind)
        .filter(|k| *k != Kind::Tree);

    let seed = match req.mode {
        Mode::Overlay => existing.as_ref(),
        Mode::Replace | Mode::Add => None,
    };
    let tree = engine.write_dir(req.dir, seed)?;
    for skipped in &tree.skipped {
        ui.warn(&format!(
            "left out {skipped}: it's a separate git repository"
        ));
    }
    if tree.oid.as_str() == EMPTY_TREE {
        return Err(
            Failure::error(format!("{} has no files to push", req.dir.display())).with_hint(
                "Git can't store an empty folder; check that .gitignore doesn't exclude everything",
            ),
        );
    }

    let report = |status, base: &Oid, changes: Vec<Change>| Report {
        status,
        remote: target.remote.clone(),
        branch: branch.clone(),
        path: path.to_string(),
        base: base.clone(),
        changes,
        replaces,
    };

    if existing.as_ref() == Some(&tree.oid) {
        return Ok(report(Status::UpToDate, &base, Vec::new()));
    }
    let changes = engine.changes(existing.as_ref(), &tree.oid, None)?;
    if req.dry_run {
        return Ok(report(Status::DryRun, &base, changes));
    }
    if req.mode == Mode::Replace && !req.yes {
        confirm_deletes(&changes, &branch, path, ui)?;
    }

    let default_message = format!("soru: update {path}");
    let message = req.message.unwrap_or(&default_message);
    let mut retries = 0;
    loop {
        let commit = engine.commit(&base, path, &tree.oid, message, req.author)?;
        match engine.push(&commit, &branch)? {
            PushOutcome::Pushed => {
                return Ok(report(Status::Pushed { commit }, &base, changes));
            }
            PushOutcome::Refused(why) => {
                return Err(Failure::new(
                    Exit::Rejected,
                    format!("{} refused the push to {branch}", target.remote),
                )
                .with_details(why)
                .with_hint(
                    "check that you can push to this branch; a protected branch only accepts \
                     changes through a pull request",
                ));
            }
            PushOutcome::Stale => {
                retries += 1;
                if retries > MAX_RETRIES {
                    return Err(Failure::error(format!(
                        "{branch} kept moving; gave up after {MAX_RETRIES} retries"
                    ))
                    .with_hint("nothing was pushed; try again"));
                }
                let tip = engine.fetch_tip(&branch)?.tip;
                let now = engine.entry(&tip, path)?;
                if now != current {
                    let upstream = engine.changes(Some(&base), &tip, Some(path))?;
                    return Err(Failure::new(
                        Exit::Conflict,
                        format!(
                            "conflict: {path} changed on {branch} since {} (now {}), so nothing \
                             was pushed",
                            base.short(),
                            tip.short()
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
                    "{branch} moved ({} -> {}) but {path} is untouched, retrying",
                    base.short(),
                    tip.short()
                ));
                base = tip;
            }
        }
    }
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
    use std::path::Path;

    use super::*;
    use crate::engine::git_cli::GitCli;
    use crate::engine::{DirTree, Entry, Fetched};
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

    /// Runs `before` right before the first push, to simulate someone else pushing in between.
    struct Racing<'a> {
        inner: GitCli,
        before: Option<Box<dyn FnOnce() + 'a>>,
    }

    impl Engine for Racing<'_> {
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
            if let Some(before) = self.before.take() {
                before();
            }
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
        }
    }

    fn run_on(
        url: &str,
        hermetic: bool,
        req: &Request<'_>,
        before: Option<Box<dyn FnOnce() + '_>>,
    ) -> Result<Report> {
        let mut engine = Racing {
            inner: engine(url, hermetic),
            before,
        };
        run(&mut engine, req, &mut Quiet::new())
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

        struct AlwaysMoving<'a> {
            inner: GitCli,
            mirror: &'a Mirror,
            n: u32,
        }
        impl Engine for AlwaysMoving<'_> {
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
                self.n += 1;
                self.mirror
                    .commit_on(branch, "elsewhere.txt", &format!("{}\n", self.n));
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
        }

        let mut engine = AlwaysMoving {
            inner: engine(&remote.url, true),
            mirror: &mirror,
            n: 0,
        };
        let err = run(&mut engine, &req, &mut Quiet::new()).unwrap_err();
        assert_eq!(err.exit, Exit::Error);
        assert!(err.message.contains("gave up after 3 retries"), "{err}");
        assert_eq!(engine.n, MAX_RETRIES + 1);
    }
}
