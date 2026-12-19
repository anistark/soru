//! soru pushes a local folder into a Git repository at an exact path, without cloning the
//! repository, and pulls one folder back down the same way.
//!
//! This is the library behind the `soru` command. The command is a thin layer over
//! [`push()`], [`pull()`] and [`status()`]: each takes options and a [`Ui`] (where progress goes,
//! and how questions are answered) and returns a report, or a [`Failure`] with a stable
//! [`Code`] and exit code.
//!
//! ```no_run
//! use soru::{PushOptions, Quiet};
//!
//! let mut options = PushOptions::new("./site");
//! options.target = Some("anistark/soru@main:docs".parse().expect("a valid target"));
//! options.message = Some("docs: publish".into());
//! match soru::push(&options, &mut Quiet) {
//!     Ok(pushed) => println!("{:?}", pushed.report.status),
//!     Err(failure) => eprintln!("{} ({})", failure.message, failure.code),
//! }
//! ```
//!
//! [`Quiet`] never asks, so a replace-mode push that would delete more than 10 files needs
//! `yes: true`.
//!
//! **Not covered by soru's stability promise.** The command's flags, `--json` output, error
//! and exit codes, MCP tools and `.soru/` files are frozen from 0.9 on (see
//! <https://anistark.github.io/soru/docs/reference/stability/>). This library isn't: it can
//! change in any minor release, so pin an exact version (`soru = "=0.9.0"`).

mod case;
pub mod doctor;
pub mod engine;
pub mod exit;
pub mod forge;
mod lfs;
pub mod mcp;
mod names;
pub mod output;
mod plan;
pub mod pull;
pub mod push;
mod secret;
pub mod self_update;
pub mod state;
pub mod status;
mod sync;
pub mod target;
pub mod update;

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod testutil;

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::engine::Engine;
use crate::engine::git_cli::{self, GitCli};
use crate::engine::native::Native;
pub use crate::exit::{Code, Exit, Failure, Result};
pub use crate::push::{Mode, Quiet, Ui};
use crate::state::State;
pub use crate::target::Target;

/// Which Git implementation does the work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum EngineKind {
    /// The system `git` (2.34 or newer).
    Git,
    /// Built in, on gitoxide: no git needed for push, pull and status.
    Native,
}

impl EngineKind {
    /// The engine `SORU_ENGINE` names, if it's set.
    pub fn from_env() -> Result<Option<Self>> {
        match std::env::var("SORU_ENGINE").unwrap_or_default().trim() {
            "" => Ok(None),
            "git" => Ok(Some(Self::Git)),
            "native" => Ok(Some(Self::Native)),
            other => Err(Failure::usage(format!(
                "SORU_ENGINE is `{other}`, but it can only be `git` or `native`"
            ))
            .with_hint("set it to one of the two, or unset it and pass --engine")),
        }
    }
}

/// Open an engine for `remote`: `kind`, else `SORU_ENGINE`, else git.
pub fn open_engine(kind: Option<EngineKind>, remote: &str) -> Result<Box<dyn Engine>> {
    let kind = match kind {
        Some(kind) => kind,
        None => EngineKind::from_env()?.unwrap_or(EngineKind::Git),
    };
    Ok(match kind {
        EngineKind::Git => {
            git_cli::check_version()?;
            Box::new(GitCli::new(remote)?)
        }
        EngineKind::Native => Box::new(Native::new(remote)?),
    })
}

/// [`open_engine`] for a command: when nobody can answer (`ui` isn't interactive), git
/// mustn't stop to ask for a login.
fn engine_for(kind: Option<EngineKind>, remote: &str, ui: &dyn Ui) -> Result<Box<dyn Engine>> {
    let mut engine = open_engine(kind, remote)?;
    if !ui.interactive() {
        engine.never_prompt();
    }
    Ok(engine)
}

/// What [`push()`] does. Start from [`PushOptions::new`].
#[derive(Clone, Debug)]
pub struct PushOptions {
    /// The local folder.
    pub dir: PathBuf,
    /// Where it goes; `None` uses the folder's saved target.
    pub target: Option<Target>,
    pub mode: Mode,
    /// Commit message; default `soru: update <path>`.
    pub message: Option<String>,
    /// `Name <email>`; default the git identity.
    pub author: Option<String>,
    /// Plan only: fetch, compare, report, push nothing.
    pub dry_run: bool,
    /// Don't ask before deleting more than 10 files (replace mode).
    pub yes: bool,
    /// Push to this branch instead (starting it from the target branch).
    pub branch: Option<String>,
    /// Push to `branch` (or `soru/<path>`) and open a pull request.
    pub pr: bool,
    /// Sign the commit (`Some(true)`), don't (`Some(false)`), or follow `commit.gpgsign`.
    pub sign: Option<bool>,
    /// Add `Signed-off-by:` for the committer.
    pub signoff: bool,
    /// `Name <email>` for `Co-authored-by:` trailers.
    pub co_authors: Vec<String>,
    /// Push options for the server (`git push -o`).
    pub push_options: Vec<String>,
    /// `None`: `SORU_ENGINE`, else git.
    pub engine: Option<EngineKind>,
}

impl PushOptions {
    /// Push `dir` to its saved target, in replace mode, with every other option off.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            target: None,
            mode: Mode::Replace,
            message: None,
            author: None,
            dry_run: false,
            yes: false,
            branch: None,
            pr: false,
            sign: None,
            signoff: false,
            co_authors: Vec::new(),
            push_options: Vec::new(),
            engine: None,
        }
    }
}

/// What a push did, and the pull request it opened (with `pr`).
#[derive(Debug, Serialize)]
pub struct Pushed {
    #[serde(flatten)]
    pub report: push::Report,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<PullRequest>,
}

impl Pushed {
    /// A failure after the push itself worked (the pull request couldn't be opened).
    pub fn problem(&self) -> Option<&Failure> {
        match &self.pull_request {
            Some(PullRequest {
                outcome: PrOutcome::Failed(failure),
                ..
            }) => Some(failure),
            _ => None,
        }
    }
}

/// The pull (or merge) request of a `pr` push.
#[derive(Debug, Serialize)]
pub struct PullRequest {
    /// "pull request" or "merge request".
    pub noun: &'static str,
    pub from: String,
    pub into: String,
    #[serde(flatten)]
    pub outcome: PrOutcome,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum PrOutcome {
    /// A dry run: this is what would be opened.
    WouldOpen,
    /// The branch didn't change and the target already has everything.
    NotNeeded,
    Opened {
        url: Option<String>,
    },
    AlreadyOpen {
        url: Option<String>,
    },
    /// Pushed, but the request couldn't be opened.
    Failed(#[serde(serialize_with = "exit::serialize_failure")] Failure),
}

/// Push a folder. See [`PushOptions`].
pub fn push(opts: &PushOptions, ui: &mut dyn Ui) -> Result<Pushed> {
    let dir = &opts.dir;
    if !dir.is_dir() {
        return Err(not_a_folder(dir));
    }
    let author = opts.author.as_deref().map(str::trim);
    let co_authors: Vec<String> = opts
        .co_authors
        .iter()
        .map(|c| c.trim().to_string())
        .collect();
    for (flag, who) in author
        .map(|a| ("--author", a))
        .into_iter()
        .chain(co_authors.iter().map(|c| ("--co-author", c.as_str())))
    {
        if !is_name_and_email(who) {
            return Err(Failure::usage(format!(
                "{flag} `{who}` should look like \"Name <email>\""
            ))
            .with_hint(format!(
                "for example: {flag} \"Ada Lovelace <ada@example.com>\""
            )));
        }
    }
    let Resolved {
        target,
        state,
        elsewhere,
    } = resolve(dir, opts.target.clone().map(Target::anchored))?;
    if let Some(saved) = &elsewhere {
        ui.info(&format!(
            "{} tracks {saved}; pushing to {target} without changing that",
            dir.display()
        ));
    }
    let repo = if opts.pr {
        Some(forge::detect(&target.remote).ok_or_else(|| {
            Failure::coded(
                Code::UnknownForge,
                format!(
                    "--pr works with GitHub, GitLab and Forgejo/Gitea, and soru can't tell \
                     which {} is",
                    target.remote
                ),
            )
            .with_hint("set SORU_FORGE=github, gitlab or forgejo for a self-hosted instance")
        })?)
    } else {
        None
    };
    let review = opts
        .branch
        .clone()
        .or_else(|| opts.pr.then(|| forge::review_branch(&target.path)));
    // A password in the remote's address never reaches the output (see `secret`).
    let secret = secret::Secret::of(&target.remote);
    let mut ui = secret::Hush::new(ui, secret.as_ref());
    let pushed = (|| {
        let mut engine = engine_for(opts.engine, &target.remote, &ui)?;
        let request = push::Request {
            dir,
            target: &target,
            mode: opts.mode,
            message: opts.message.as_deref(),
            author,
            dry_run: opts.dry_run,
            yes: opts.yes,
            state: state.as_ref(),
            record: elsewhere.is_none(),
            branch: review.as_deref(),
            push_options: &opts.push_options,
            sign: opts.sign,
            signoff: opts.signoff,
            co_authors: &co_authors,
        };
        let report = push::run(&mut engine, &request, &mut ui)?;
        let pull_request = repo.map(|repo| open_pr(&repo, opts.message.as_deref(), &report));
        Ok(Pushed {
            report,
            pull_request,
        })
    })();
    secret::settle(pushed, secret.as_ref(), |p: &mut Pushed| {
        &mut p.report.remote
    })
}

/// After a `pr` push: open the pull request, or find the one that's open.
fn open_pr(repo: &forge::Repo, message: Option<&str>, report: &push::Report) -> PullRequest {
    let noun = repo.forge.noun();
    let into = report.into.clone().unwrap_or_else(|| report.branch.clone());
    let request = |outcome| PullRequest {
        noun,
        from: report.branch.clone(),
        into: into.clone(),
        outcome,
    };
    if report.status == push::Status::DryRun {
        return request(PrOutcome::WouldOpen);
    }
    if !report.branch_exists {
        return request(PrOutcome::NotNeeded);
    }
    let default_title = format!("soru: update {}", report.path);
    let title = message
        .and_then(|m| m.lines().next())
        .unwrap_or(&default_title);
    let mut body: Vec<String> = report
        .changes
        .iter()
        .take(30)
        .map(|c| {
            format!(
                "- `{}` {}",
                plan::join(&report.path, &c.path),
                c.kind.letter()
            )
        })
        .collect();
    if report.changes.len() > 30 {
        body.push(format!("- … and {} more", report.changes.len() - 30));
    }
    let body = if body.is_empty() {
        format!("Updates `{}`.", report.path)
    } else {
        format!("Updates `{}`:\n\n{}", report.path, body.join("\n"))
    };
    let pr = forge::PullRequest {
        head: &report.branch,
        base: &into,
        title,
        body: &body,
    };
    request(match forge::open(repo, &pr) {
        Ok(forge::Opened::Created(url)) => PrOutcome::Opened { url },
        Ok(forge::Opened::AlreadyOpen(url)) => PrOutcome::AlreadyOpen { url },
        Err(failure) => {
            let mut failure = Failure::coded(
                Code::PrFailed,
                format!(
                    "pushed to {}, but couldn't open the {noun}: {}",
                    report.branch, failure.message
                ),
            )
            .with_details(failure.details);
            let mut hint = failure_hint(failure.hint.take());
            if let Some(link) = repo.compare_link(&into, &report.branch) {
                hint = format!(
                    "{hint}{}open it yourself: {link}",
                    if hint.is_empty() { "" } else { "; or " }
                );
            }
            if !hint.is_empty() {
                failure.hint = Some(hint);
            }
            PrOutcome::Failed(failure)
        }
    })
}

fn failure_hint(hint: Option<String>) -> String {
    hint.unwrap_or_default()
}

/// What [`pull()`] does.
#[derive(Clone, Debug, Default)]
pub struct PullOptions {
    /// Where from; `None` uses the folder's saved target.
    pub target: Option<Target>,
    /// Where to; default: the current folder when it tracks `target`, else the path's last
    /// segment.
    pub dir: Option<PathBuf>,
    /// Merge files changed on both sides.
    pub merge: bool,
    /// `None`: `SORU_ENGINE`, else git.
    pub engine: Option<EngineKind>,
}

/// Download a folder, or bring upstream's changes into a tracked one. The report may hold
/// files left in conflict: see [`pull::Report::problem`].
pub fn pull(opts: &PullOptions, ui: &mut dyn Ui) -> Result<pull::Report> {
    let given = opts.target.clone().map(Target::anchored);
    let dir = match (&opts.dir, &given) {
        (Some(d), _) => d.clone(),
        (None, Some(t)) if state::load_config(Path::new("."))?.is_some_and(|c| c.matches(t)) => {
            PathBuf::from(".")
        }
        (None, Some(t)) => pull::default_dir(t),
        (None, None) => PathBuf::from("."),
    };
    let (target, state) = if dir.is_dir() {
        let r = resolve(&dir, given)?;
        if let Some(saved) = &r.elsewhere {
            return Err(tracks_elsewhere(&dir, saved, &r.target));
        }
        (r.target, r.state)
    } else {
        match given {
            Some(t) => (t, None),
            None => return Err(not_a_folder(&dir)),
        }
    };
    let secret = secret::Secret::of(&target.remote);
    let mut ui = secret::Hush::new(ui, secret.as_ref());
    let pulled = engine_for(opts.engine, &target.remote, &ui).and_then(|mut engine| {
        let request = pull::Request {
            dir: &dir,
            target: &target,
            merge: opts.merge,
            state: state.as_ref(),
        };
        pull::run(&mut engine, &request, &mut ui)
    });
    secret::settle(pulled, secret.as_ref(), |r: &mut pull::Report| {
        &mut r.remote
    })
}

/// What [`status()`] looks at.
#[derive(Clone, Debug)]
pub struct StatusOptions {
    pub dir: PathBuf,
    /// `None`: `SORU_ENGINE`, else git.
    pub engine: Option<EngineKind>,
}

/// What a push would send, what a pull would bring, and what conflicts, for a folder with a
/// saved target. Downloads no file contents.
pub fn status(opts: &StatusOptions, ui: &mut dyn Ui) -> Result<status::Report> {
    let dir = &opts.dir;
    if !dir.is_dir() {
        return Err(not_a_folder(dir));
    }
    let Resolved { target, state, .. } = resolve(dir, None)?;
    let secret = secret::Secret::of(&target.remote);
    let mut ui = secret::Hush::new(ui, secret.as_ref());
    let found = engine_for(opts.engine, &target.remote, &ui)
        .and_then(|mut engine| status::run(&mut engine, dir, &target, state.as_ref(), &mut ui));
    secret::settle(found, secret.as_ref(), |r: &mut status::Report| {
        &mut r.remote
    })
}

/// What [`doctor()`] checks.
#[derive(Clone, Debug, Default)]
pub struct DoctorOptions {
    /// A target to check. `None` uses `dir`'s saved one.
    pub target: Option<Target>,
    /// A tracked folder to check, with its saved target. `None` is the current folder when
    /// it's tracked. Not looked at when `target` is given.
    pub dir: Option<PathBuf>,
    /// `None`: `SORU_ENGINE`, else git.
    pub engine: Option<EngineKind>,
}

/// Check what a push depends on: git, the engine, who commits, and (with a target, or in a
/// tracked folder) the remote, the branch, the path, push access and the host's rules. Changes
/// nothing. A check that failed is in the report: see [`doctor::Report::problem`].
pub fn doctor(opts: &DoctorOptions, ui: &mut dyn Ui) -> Result<doctor::Report> {
    let (engine, chosen_by) = match opts.engine {
        Some(kind) => (kind, "as asked"),
        None => match EngineKind::from_env()? {
            Some(kind) => (kind, "from SORU_ENGINE"),
            None => (EngineKind::Git, "the default"),
        },
    };
    let (dir, target) = match (&opts.target, &opts.dir) {
        (Some(target), _) => (None, Some(target.clone().anchored())),
        (None, Some(dir)) if !dir.is_dir() => return Err(not_a_folder(dir)),
        (None, Some(dir)) => {
            let saved = state::load_config(dir)?.map(|c| c.target());
            (Some(dir.clone()), saved)
        }
        (None, None) => match state::load_config(Path::new("."))? {
            Some(config) => (Some(PathBuf::from(".")), Some(config.target())),
            None => (None, None),
        },
    };
    let secret = target.as_ref().and_then(|t| secret::Secret::of(&t.remote));
    let mut ui = secret::Hush::new(ui, secret.as_ref());
    let request = doctor::Request {
        dir: dir.as_deref(),
        target: target.as_ref(),
        engine,
        chosen_by,
    };
    let mut report = doctor::run(&request, &mut ui);
    if let Some(secret) = &secret {
        report.hide(secret);
    }
    Ok(report)
}

/// What [`self_update()`] does, and where it looks. The defaults are this soru, crates.io and
/// GitHub's releases.
#[derive(Clone, Debug, Default)]
pub struct SelfUpdateOptions {
    /// Only say whether a newer release is out; change nothing.
    pub check: bool,
    /// soru's crates.io index entry. `None`: [`update::INDEX`].
    pub index: Option<String>,
    /// Where the release archives are. `None`: [`self_update::RELEASES`].
    pub releases: Option<String>,
    /// The soru to replace. `None`: the running one.
    pub exe: Option<PathBuf>,
    /// cargo's bin folder. `None`: `$CARGO_HOME/bin`, else `~/.cargo/bin`.
    pub cargo_bin: Option<PathBuf>,
    /// The `PATH` to find cargo and cargo-binstall in. `None`: this process's.
    pub path: Option<std::ffi::OsString>,
}

/// Replace soru with the newest release on crates.io, the way it was installed: `cargo
/// binstall` or `cargo install` when it's in cargo's bin folder, this machine's release
/// archive (sha256-checked) anywhere else. The new soru is run once before it replaces the old.
pub fn self_update(opts: &SelfUpdateOptions, ui: &mut dyn Ui) -> Result<self_update::Report> {
    let exe = match &opts.exe {
        Some(exe) => exe.clone(),
        None => std::env::current_exe().map_err(|e| {
            Failure::error(format!("couldn't tell where this soru is: {e}"))
                .with_hint("run the soru you want to update by its full path")
        })?,
    };
    let cargo_bin = opts.cargo_bin.clone().or_else(|| {
        std::env::var_os("CARGO_HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))
            .map(|home| home.join("bin"))
    });
    let request = self_update::Request {
        check: opts.check,
        current: env!("CARGO_PKG_VERSION").to_string(),
        index: opts
            .index
            .clone()
            .unwrap_or_else(|| update::INDEX.to_string()),
        releases: opts
            .releases
            .clone()
            .unwrap_or_else(|| self_update::RELEASES.to_string()),
        exe,
        cargo_bin,
        path: opts.path.clone(),
    };
    self_update::run(&request, ui)
}

fn not_a_folder(dir: &Path) -> Failure {
    if dir.exists() {
        Failure::coded(
            Code::NotAFolder,
            format!("{} is a file, not a folder", dir.display()),
        )
        .with_hint("soru works on folders: put the file in one, and give that")
    } else {
        Failure::coded(Code::NotAFolder, format!("{} doesn't exist", dir.display()))
            .with_hint("check the path; a relative one starts from the folder you're in")
    }
}

/// Where a command goes, and the folder's state for it.
struct Resolved {
    target: Target,
    state: Option<State>,
    /// The folder tracks somewhere else than the target given (its saved target).
    elsewhere: Option<Target>,
}

/// The folder's target and state, from the arguments, the saved config, or both.
fn resolve(dir: &Path, given: Option<Target>) -> Result<Resolved> {
    let config = state::load_config(dir)?;
    let tracked = match &config {
        Some(_) => state::load_state(dir)?,
        None => None,
    };
    let resolved = |target, state, elsewhere| Resolved {
        target,
        state,
        elsewhere,
    };
    match (given, config) {
        (Some(t), Some(c)) if c.matches(&t) => Ok(resolved(c.target(), tracked, None)),
        (Some(t), Some(c)) => Ok(resolved(t, None, Some(c.target()))),
        (Some(t), None) => Ok(resolved(t, None, None)),
        (None, Some(c)) => Ok(resolved(c.target(), tracked, None)),
        (None, None) => Err(Failure::coded(
            Code::NoTarget,
            format!("{} has no saved target", dir.display()),
        )
        .with_hint(
            "pass <remote>[@<branch>]:<path>, or run this in a folder soru has pushed or pulled",
        )),
    }
}

fn tracks_elsewhere(dir: &Path, saved: &Target, given: &Target) -> Failure {
    Failure::coded(
        Code::TracksElsewhere,
        format!("{} tracks {saved}, not {given}", dir.display()),
    )
    .with_hint(format!(
        "leave out the target to use the saved one, or delete {}/.soru to track the new place",
        dir.display()
    ))
}

/// `Name <email>`: a name, then one `<…>` at the end.
fn is_name_and_email(s: &str) -> bool {
    let Some((name, rest)) = s.split_once('<') else {
        return false;
    };
    let Some(email) = rest.strip_suffix('>') else {
        return false;
    };
    !name.trim().is_empty()
        && !email.trim().is_empty()
        && !name.contains('>')
        && !email.contains(['<', '>'])
        && !s.contains(['\n', '\r'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn author_format() {
        assert!(is_name_and_email("Ani <ani@example.com>"));
        assert!(is_name_and_email("CI Bot <ci@example.com>"));
        assert!(!is_name_and_email("ani@example.com"));
        assert!(!is_name_and_email("<ani@example.com>"));
        assert!(!is_name_and_email("Ani <>"));
        assert!(!is_name_and_email("Ani <a@b> extra"));
        assert!(!is_name_and_email("Ani <a<b@c>"));
    }
}
