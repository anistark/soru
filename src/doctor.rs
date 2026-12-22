//! `soru doctor`: check what a push depends on, one line each, with what to do about anything
//! that's off. It reads and asks; it never writes to the folder or the remote.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::engine::git_cli::{self, MIN_GIT};
use crate::engine::{Engine, Kind, Oid};
use crate::exit::{Code, Failure, Result};
use crate::forge::{self, Cli, Protection};
use crate::push::{self, Ui};
use crate::target::Target;
use crate::update::{self, Standing};
use crate::{EngineKind, state};

/// How one check came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Ok,
    /// soru works, but something is worth knowing.
    Warning,
    /// A push would fail.
    Failed,
    /// Nothing wrong: something that couldn't be checked, or an extra that isn't set up.
    Note,
}

/// One thing soru looked at. Names are stable (`--json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    pub name: &'static str,
    pub status: Status,
    /// What was found, as a sentence fragment.
    pub found: String,
    /// What the host or git said, for a failure.
    pub details: Vec<String>,
    /// What to do about it.
    pub hint: Option<String>,
}

impl Check {
    fn new(name: &'static str, status: Status, found: impl Into<String>) -> Self {
        Self {
            name,
            status,
            found: found.into(),
            details: Vec::new(),
            hint: None,
        }
    }

    fn ok(name: &'static str, found: impl Into<String>) -> Self {
        Self::new(name, Status::Ok, found)
    }

    fn warning(name: &'static str, found: impl Into<String>) -> Self {
        Self::new(name, Status::Warning, found)
    }

    fn note(name: &'static str, found: impl Into<String>) -> Self {
        Self::new(name, Status::Note, found)
    }

    /// A check that failed the way a command would: the failure's own words and hint.
    fn failed(name: &'static str, failure: Failure) -> Self {
        Self {
            name,
            status: Status::Failed,
            found: failure.message,
            details: failure.details,
            hint: failure.hint,
        }
    }

    fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

#[derive(Debug, Serialize)]
pub struct Report {
    /// This build.
    pub version: &'static str,
    pub engine: EngineKind,
    /// The target that was checked; `None` when only this machine was.
    pub remote: Option<String>,
    pub branch: Option<String>,
    pub path: Option<String>,
    /// The tracked folder that was checked.
    pub dir: Option<PathBuf>,
    pub checks: Vec<Check>,
}

impl Report {
    /// Take a password in the remote's address out of everything the report says.
    pub(crate) fn hide(&mut self, secret: &crate::secret::Secret) {
        self.remote = Some(secret.shown.clone());
        for check in &mut self.checks {
            check.found = secret.clean(&check.found);
            check.details = check.details.iter().map(|d| secret.clean(d)).collect();
            check.hint = check.hint.as_deref().map(|h| secret.clean(h));
        }
    }

    pub fn count(&self, status: Status) -> usize {
        self.checks.iter().filter(|c| c.status == status).count()
    }

    /// The failure a doctor run ends with when a check failed.
    pub fn problem(&self) -> Option<Failure> {
        let failed = self.count(Status::Failed);
        (failed > 0).then(|| {
            Failure::coded(
                Code::ChecksFailed,
                format!(
                    "{failed} check{} failed",
                    if failed == 1 { "" } else { "s" }
                ),
            )
            .with_hint("fix what the failed lines say, then run `soru doctor` again")
        })
    }
}

/// What to check: a tracked folder (its saved target), a target, or neither (this machine
/// only).
pub struct Request<'a> {
    pub dir: Option<&'a Path>,
    pub target: Option<&'a Target>,
    pub engine: EngineKind,
    /// Where the engine choice came from, for the report: `--engine`, `SORU_ENGINE`, or the
    /// default.
    pub chosen_by: &'static str,
}

pub fn run(req: &Request<'_>, ui: &mut dyn Ui) -> Report {
    let mut checks = vec![this_build()];
    let git = git_cli::check_version();
    checks.push(git_check(&git, req.engine));
    let name = match req.engine {
        EngineKind::Git => "git",
        EngineKind::Native => "native",
    };
    checks.push(Check::ok("engine", format!("{name} ({})", req.chosen_by)));
    if let Some(dir) = req.dir {
        checks.push(folder(dir, req.target));
    }

    let mut report = Report {
        version: env!("CARGO_PKG_VERSION"),
        engine: req.engine,
        remote: req.target.map(|t| t.remote.clone()),
        branch: req.target.and_then(|t| t.branch.clone()),
        path: req.target.map(|t| t.path.clone()),
        dir: req.dir.map(Path::to_path_buf),
        checks,
    };
    // The git engine can't start without git, and that's already on the list.
    if req.engine == EngineKind::Git && git.is_err() {
        return report;
    }
    // Without a target there's no remote to talk to, but the engine still knows who commits.
    let remote = req.target.map_or(".", |t| t.remote.as_str());
    let mut engine = match crate::open_engine(Some(req.engine), remote) {
        Ok(engine) => engine,
        Err(failure) => {
            report.checks.push(Check::failed("engine", failure));
            return report;
        }
    };
    // The question is whether the saved login works: asking for one would hang the check.
    engine.never_prompt();
    report.checks.push(match engine.identity() {
        Ok(who) => Check::ok("identity", format!("commits as {who}")),
        Err(failure) => Check::failed("identity", failure),
    });
    if engine.signs_by_default().unwrap_or(false) {
        let signing = Check::ok("signing", "commit.gpgsign is on, so commits get signed");
        report
            .checks
            .push(if req.engine == EngineKind::Native && git.is_err() {
                Check::new(
                    "signing",
                    Status::Failed,
                    "commit.gpgsign is on, and signing needs git",
                )
                .hint("install git, or push with --no-sign")
            } else {
                signing
            });
    }
    if let Some(target) = req.target {
        ui.info(&format!("asking {}", target.remote));
        remote_checks(&mut engine, req.engine, target, &mut report);
    }
    report
}

/// This build against crates.io.
fn this_build() -> Check {
    let version = env!("CARGO_PKG_VERSION");
    match update::standing() {
        Standing::Newest => Check::ok("soru", format!("{version}, the newest release")),
        Standing::Unknown => Check::ok("soru", version),
        Standing::Behind(latest) => {
            Check::warning("soru", format!("{version}, and {latest} is out"))
                .hint("update with `soru self update`")
        }
    }
}

fn git_check(git: &Result<(u32, u32, u32)>, engine: EngineKind) -> Check {
    match (git, engine) {
        (Ok((major, minor, patch)), _) => Check::ok("git", format!("{major}.{minor}.{patch}")),
        (Err(failure), EngineKind::Git) => Check {
            hint: Some(format!(
                "install git {}.{} or newer, or use the built-in engine: --engine native",
                MIN_GIT.0, MIN_GIT.1
            )),
            ..Check::failed("git", clone_failure(failure))
        },
        (Err(failure), EngineKind::Native) => Check {
            status: Status::Warning,
            hint: Some(
                "the native engine pushes, pulls and checks status without it; `pull --merge`, \
                 `--sign` and file:// remotes need it"
                    .into(),
            ),
            ..Check::failed("git", clone_failure(failure))
        },
    }
}

fn clone_failure(failure: &Failure) -> Failure {
    Failure::coded(failure.code, failure.message.clone()).with_details(failure.details.clone())
}

/// The folder's `.soru/`: readable, and nothing left unresolved from a merge.
fn folder(dir: &Path, target: Option<&Target>) -> Check {
    let Some(target) = target else {
        return Check::note("folder", format!("{} has no saved target", dir.display()))
            .hint("pass a target to check a remote: soru doctor <remote>[@<branch>]:<path>");
    };
    match state::load_state(dir) {
        Err(failure) => Check::failed("folder", failure),
        Ok(None) => Check::ok("folder", format!("tracks {target}, nothing synced yet")),
        Ok(Some(state)) => {
            let unresolved = push::unresolved(dir, &state);
            if unresolved.is_empty() {
                let base = Oid::new(&state.base);
                Check::ok(
                    "folder",
                    format!("tracks {target}, last synced at {}", base.short()),
                )
            } else {
                let mut check = Check::warning(
                    "folder",
                    format!(
                        "{} from the last pull still in conflict",
                        if unresolved.len() == 1 {
                            "1 file is".to_string()
                        } else {
                            format!("{} files are", unresolved.len())
                        }
                    ),
                )
                .hint(
                    "resolve them (conflict markers in the file, or the copy in .soru/theirs/), \
                     then push",
                );
                check.details = unresolved;
                check
            }
        }
    }
}

/// Everything that needs the remote. Stops at the first step the later ones depend on.
fn remote_checks<E: Engine>(
    engine: &mut E,
    kind: EngineKind,
    target: &Target,
    report: &mut Report,
) {
    let remote = target.remote.as_str();
    if let Some(check) = credentials(engine, kind, remote) {
        report.checks.push(check);
    }
    let default = match engine.default_branch() {
        Ok(branch) => {
            report.checks.push(Check::ok(
                "remote",
                format!("the remote answers, and its default branch is {branch}"),
            ));
            branch
        }
        // A repository with no default branch still answers: go on if a branch was named.
        Err(failure) if failure.code == Code::MissingBranch && target.branch.is_some() => {
            report.checks.push(Check::ok(
                "remote",
                "the remote answers, without a default branch",
            ));
            String::new()
        }
        Err(failure) => {
            report.checks.push(Check::failed("remote", failure));
            return;
        }
    };
    let branch = target.branch.clone().unwrap_or(default);
    report.branch = Some(branch.clone());
    let fetched = match engine.branch_tip(&branch) {
        Ok(Some(fetched)) => fetched,
        Ok(None) => {
            report.checks.push(
                Check::new(
                    "branch",
                    Status::Failed,
                    format!("{branch} doesn't exist on {remote}"),
                )
                .hint(
                    "check the name, or leave out @<branch> to use the default branch; \
                     `--branch <name>` on a push starts a new one",
                ),
            );
            return;
        }
        Err(failure) => {
            report.checks.push(Check::failed("branch", failure));
            return;
        }
    };
    let tip = fetched.tip;
    report.checks.push(Check::ok(
        "branch",
        format!("{branch} is at {}", tip.short()),
    ));
    report.checks.push(if fetched.filtered {
        Check::ok(
            "filters",
            "the host sends folder listings without file contents",
        )
    } else {
        Check::warning(
            "filters",
            format!(
                "the host ignores fetch filters, so each run downloads one snapshot of {branch}"
            ),
        )
        .hint("nothing to change on your side: soru works, only slower on a big repository")
    });
    report
        .checks
        .push(path_check(engine, &tip, &branch, &target.path));
    report.checks.push(match engine.can_push(&tip, &branch) {
        Ok(()) => Check::ok("push-access", "the host lets this login push"),
        Err(failure) => Check::failed("push-access", failure),
    });
    host_checks(remote, &branch, report);
}

/// Where the login comes from (HTTPS only; SSH is the system ssh's business). On the git engine
/// only a token variable is worth a line: git's saved logins show in `push-access`.
fn credentials<E: Engine>(engine: &mut E, kind: EngineKind, remote: &str) -> Option<Check> {
    if !remote.starts_with("https://") {
        return None;
    }
    if kind == EngineKind::Git {
        let variable = engine.credential_source()?;
        return Some(Check::ok(
            "credentials",
            format!("git's saved login, or the token from {variable} when there's none"),
        ));
    }
    Some(match engine.credential_source() {
        Some(source) => Check::ok("credentials", format!("a token from {source}")),
        None => Check::warning("credentials", "no token found")
            .hint("pushing needs one: set SORU_TOKEN (or the host's own variable), or log in with gh or glab"),
    })
}

fn path_check<E: Engine>(engine: &mut E, tip: &Oid, branch: &str, path: &str) -> Check {
    match push::look(engine, tip.clone(), path) {
        Err(failure) => Check::failed("path", failure),
        Ok(upstream) => match upstream.current.map(|entry| entry.kind) {
            Some(Kind::Tree) => Check::ok("path", format!("{path} is a folder on {branch}")),
            Some(kind) => Check::warning(
                "path",
                format!(
                    "{path} is a {} on {branch}, and a push replaces it with your folder",
                    kind.noun()
                ),
            ),
            None => Check::ok(
                "path",
                format!("{path} isn't on {branch} yet, so a push creates it"),
            ),
        },
    }
}

/// What the host's own CLI can tell: branch rules, and whether `--pr` would work.
fn host_checks(remote: &str, branch: &str, report: &mut Report) {
    let Some(repo) = forge::detect(remote) else {
        if forge::host_and_path(remote).is_some_and(|(host, _)| !host.is_empty()) {
            report.checks.push(
                Check::note("pull-requests", "soru can't tell which host this is")
                    .hint("for --pr and web links, set SORU_FORGE to github, gitlab or forgejo"),
            );
        }
        return;
    };
    let (cli, name) = (repo.forge.cli(), repo.forge.cli_name());
    let noun = repo.forge.noun();
    let state = forge::cli(&repo);
    report.checks.push(match state {
        Cli::Missing => Check::note("protection", format!("not checked: {cli} isn't installed")),
        Cli::LoggedOut => Check::note("protection", format!("not checked: {cli} isn't logged in")),
        Cli::Ready => match forge::protection(&repo, branch) {
            Protection::Open => Check::ok(
                "protection",
                format!("no rule found against pushing to {branch}"),
            ),
            Protection::NeedsRequest => Check::warning(
                "protection",
                format!("{branch} takes changes through a {noun}"),
            )
            .hint("push with --pr"),
            Protection::Protected => Check::warning(
                "protection",
                format!("{branch} is protected, and the host may refuse a direct push"),
            )
            .hint("if it does, push with --pr"),
            Protection::Closed => Check::warning(
                "protection",
                format!("the host says this login can't push to {branch}"),
            )
            .hint("push with --pr"),
            Protection::Unknown(why) => Check::note("protection", format!("not checked: {why}")),
        },
    });
    report.checks.push(match state {
        Cli::Ready => Check::ok(
            "pull-requests",
            format!("{cli} is ready, so --pr works here"),
        ),
        Cli::LoggedOut => Check::note(
            "pull-requests",
            format!("--pr needs {cli}, and it isn't logged in"),
        )
        .hint(format!("run `{}`", repo.forge.login())),
        Cli::Missing => Check::note(
            "pull-requests",
            format!("--pr needs {name}, and it isn't installed"),
        )
        .hint(format!("install it and run `{}`", repo.forge.login())),
    });
}
