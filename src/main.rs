mod case;
mod engine;
mod exit;
mod forge;
mod lfs;
mod output;
mod plan;
mod pull;
mod push;
mod state;
mod status;
mod sync;
mod target;

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod testutil;

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};

use crate::engine::Engine;
use crate::engine::git_cli::{self, GitCli};
use crate::engine::native::Native;
use crate::exit::{Exit, Failure, Result};
use crate::push::{Mode, Ui};
use crate::state::State;
use crate::target::Target;

/// Push a folder into any Git repo at an exact path, without cloning it.
#[derive(Parser)]
#[command(name = "soru", version, about)]
struct Cli {
    /// Which Git implementation to use: `git` (the system git) or `native` (built in, no git
    /// needed) [env: SORU_ENGINE] [default: git]
    #[arg(long, global = true, value_enum, value_name = "ENGINE")]
    engine: Option<EngineKind>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
enum EngineKind {
    Git,
    Native,
}

/// The engine from `--engine`, else `SORU_ENGINE`, else git.
fn open_engine(kind: Option<EngineKind>, remote: &str) -> Result<Box<dyn Engine>> {
    let kind = match kind {
        Some(kind) => kind,
        None => match std::env::var("SORU_ENGINE").unwrap_or_default().trim() {
            "" | "git" => EngineKind::Git,
            "native" => EngineKind::Native,
            other => {
                return Err(Failure::usage(format!(
                    "SORU_ENGINE is `{other}`, but it can only be `git` or `native`"
                )));
            }
        },
    };
    Ok(match kind {
        EngineKind::Git => {
            git_cli::check_version()?;
            Box::new(GitCli::new(remote)?)
        }
        EngineKind::Native => Box::new(Native::new(remote)?),
    })
}

#[derive(Subcommand)]
enum Command {
    /// Push a local folder to <remote>[@<branch>]:<path>
    Push(PushArgs),
    /// Download a folder from <remote>[@<branch>]:<path>, or update a tracked one
    Pull(PullArgs),
    /// Show what a push would send, what a pull would bring, and what conflicts
    Status(StatusArgs),
}

#[derive(Args)]
struct PushArgs {
    /// Local folder to push [default: the current folder]
    dir: Option<String>,

    /// Where it goes: <remote>[@<branch>]:<path>, e.g. anistark/soru@main:docs [default: the
    /// folder's saved target]
    target: Option<String>,

    /// Commit message [default: "soru: update <path>"]
    #[arg(short, long)]
    message: Option<String>,

    /// Commit author as "Name <email>" [default: your git identity]
    #[arg(long, value_name = "NAME <EMAIL>")]
    author: Option<String>,

    /// How the folder combines with what's already at <path>
    #[arg(long, value_enum, default_value_t = Mode::Replace)]
    mode: Mode,

    /// Show what would change without pushing
    #[arg(long)]
    dry_run: bool,

    /// Don't ask before deleting files upstream (replace mode)
    #[arg(short, long)]
    yes: bool,

    /// Push to this branch instead, starting it from the target branch when it doesn't exist
    #[arg(long, value_name = "NAME")]
    branch: Option<String>,

    /// Push to a branch (--branch, or soru/<path>) and open a pull request into the target
    /// branch, using gh, glab or tea
    #[arg(long)]
    pr: bool,

    /// Sign the commit [default: follow git's commit.gpgsign]
    #[arg(long, overrides_with = "no_sign")]
    sign: bool,

    /// Don't sign the commit, even if commit.gpgsign is set
    #[arg(long)]
    no_sign: bool,

    /// Add a Signed-off-by trailer for you
    #[arg(long)]
    signoff: bool,

    /// Add a Co-authored-by trailer (repeatable)
    #[arg(long, value_name = "NAME <EMAIL>")]
    co_author: Vec<String>,

    /// Pass a push option to the server (repeatable), like git push -o
    #[arg(short = 'o', long, value_name = "OPTION")]
    push_option: Vec<String>,
}

#[derive(Args)]
struct PullArgs {
    /// Where from: <remote>[@<branch>]:<path> [default: the folder's saved target]
    target: Option<String>,

    /// Folder to pull into [default: the path's last segment, or the current folder when it's
    /// tracked]
    dir: Option<String>,

    /// Merge files changed on both sides (conflict markers for text, `.soru/theirs/` for binary)
    #[arg(long)]
    merge: bool,
}

#[derive(Args)]
struct StatusArgs {
    /// Folder to check [default: the current folder]
    dir: Option<PathBuf>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Push(args) => push(&args, cli.engine),
        Command::Pull(args) => pull(&args, cli.engine),
        Command::Status(args) => status(&args, cli.engine),
    };
    match result {
        Ok(()) => Exit::Ok.into(),
        Err(failure) => {
            eprintln!("{failure}");
            failure.exit.into()
        }
    }
}

fn parse_target(text: &str) -> Result<Target> {
    text.parse()
        .map_err(|e: target::TargetError| Failure::usage(format!("invalid target `{text}`: {e}")))
}

/// Two optional positionals, either of which may be the target: a lone argument that parses
/// as a target and isn't an existing folder is the target.
fn split_args(
    first: Option<&str>,
    second: Option<&str>,
    target_first: bool,
) -> Result<(Option<String>, Option<Target>)> {
    match (first, second) {
        (None, _) => Ok((None, None)),
        (Some(one), None) => {
            let looks_like_target = !Path::new(one).is_dir() && one.parse::<Target>().is_ok();
            if looks_like_target {
                Ok((None, Some(parse_target(one)?)))
            } else {
                Ok((Some(one.to_string()), None))
            }
        }
        (Some(a), Some(b)) if target_first => Ok((Some(b.to_string()), Some(parse_target(a)?))),
        (Some(a), Some(b)) => Ok((Some(a.to_string()), Some(parse_target(b)?))),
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
        (None, None) => Err(Failure::usage(format!("{} has no saved target", dir.display()))
            .with_hint(
                "pass <remote>[@<branch>]:<path>, or run this in a folder soru has pushed or pulled",
            )),
    }
}

fn tracks_elsewhere(dir: &Path, saved: &Target, given: &Target) -> Failure {
    Failure::usage(format!("{} tracks {saved}, not {given}", dir.display())).with_hint(format!(
        "leave out the target to use the saved one, or delete {}/.soru to track the new place",
        dir.display()
    ))
}

fn push(args: &PushArgs, engine: Option<EngineKind>) -> Result<()> {
    let (dir, given) = split_args(args.dir.as_deref(), args.target.as_deref(), false)?;
    let dir = PathBuf::from(dir.unwrap_or_else(|| ".".into()));
    if !dir.is_dir() {
        return Err(Failure::usage(format!("{} isn't a folder", dir.display())));
    }
    let author = args.author.as_deref().map(str::trim);
    for (flag, who) in author
        .map(|a| ("--author", a))
        .into_iter()
        .chain(args.co_author.iter().map(|c| ("--co-author", c.trim())))
    {
        if !is_name_and_email(who) {
            return Err(Failure::usage(format!(
                "{flag} `{who}` should look like \"Name <email>\""
            )));
        }
    }
    let Resolved {
        target,
        state,
        elsewhere,
    } = resolve(&dir, given)?;
    if let Some(saved) = &elsewhere {
        Terminal.info(&format!(
            "{} tracks {saved}; pushing to {target} without changing that",
            dir.display()
        ));
    }
    let repo = if args.pr {
        Some(forge::detect(&target.remote).ok_or_else(|| {
            Failure::usage(format!(
                "--pr works with GitHub, GitLab and Forgejo/Gitea, and soru can't tell which \
                 {} is",
                target.remote
            ))
            .with_hint("set SORU_FORGE=github, gitlab or forgejo for a self-hosted instance")
        })?)
    } else {
        None
    };
    let review = args
        .branch
        .clone()
        .or_else(|| args.pr.then(|| forge::review_branch(&target.path)));
    let mut engine = open_engine(engine, &target.remote)?;
    let co_authors: Vec<String> = args
        .co_author
        .iter()
        .map(|c| c.trim().to_string())
        .collect();
    let request = push::Request {
        dir: &dir,
        target: &target,
        mode: args.mode,
        message: args.message.as_deref(),
        author,
        dry_run: args.dry_run,
        yes: args.yes,
        state: state.as_ref(),
        record: elsewhere.is_none(),
        branch: review.as_deref(),
        push_options: &args.push_option,
        sign: match (args.sign, args.no_sign) {
            (true, _) => Some(true),
            (_, true) => Some(false),
            _ => None,
        },
        signoff: args.signoff,
        co_authors: &co_authors,
    };
    let report = push::run(&mut engine, &request, &mut Terminal).map_err(with_pr_command)?;
    print!("{}", output::render(&report));
    if let Some(repo) = repo {
        open_pr(&repo, args, &report)?;
    }
    Ok(())
}

/// After a `--pr` push: open the pull request, or say there's already one.
fn open_pr(repo: &forge::Repo, args: &PushArgs, report: &push::Report) -> Result<()> {
    let noun = repo.forge.noun();
    let base = report.into.as_deref().unwrap_or(&report.branch);
    if report.status == push::Status::DryRun {
        println!("  would open a {noun} from {} into {base}", report.branch);
        return Ok(());
    }
    if !report.branch_exists {
        println!("  no {noun}: {base} already has everything");
        return Ok(());
    }
    let default_title = format!("soru: update {}", report.path);
    let title = args
        .message
        .as_deref()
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
        base,
        title,
        body: &body,
    };
    match forge::open(repo, &pr) {
        Ok(forge::Opened::Created(url)) => {
            println!(
                "  opened a {noun}: {}",
                url.as_deref().unwrap_or("(no link given)")
            );
            Ok(())
        }
        Ok(forge::Opened::AlreadyOpen(url)) => {
            println!(
                "  a {noun} is already open: {}",
                url.as_deref().unwrap_or("(no link given)")
            );
            Ok(())
        }
        Err(mut failure) => {
            failure.message = format!(
                "pushed to {}, but couldn't open the {noun}: {}",
                report.branch, failure.message
            );
            if let Some(link) = repo.compare_link(base, &report.branch) {
                let hint = failure.hint.take().unwrap_or_default();
                failure.hint = Some(format!("{hint}; or open it yourself: {link}"));
            }
            Err(failure)
        }
    }
}

/// A protected-branch refusal: name the exact command to re-run with `--pr`.
fn with_pr_command(mut failure: Failure) -> Failure {
    let protected = failure.exit == Exit::Rejected
        && failure.hint.as_deref().is_some_and(|h| h.contains("--pr"));
    if protected {
        let args: Vec<String> = std::iter::once("soru".to_string())
            .chain(std::env::args().skip(1))
            .map(|a| {
                if a.contains(|c: char| c.is_whitespace() || "\"'$`".contains(c)) {
                    format!("'{}'", a.replace('\'', "'\\''"))
                } else {
                    a
                }
            })
            .collect();
        failure.hint = Some(format!(
            "the branch is protected; re-run with --pr to push to a soru/ branch and open a \
             pull request: {} --pr",
            args.join(" ")
        ));
    }
    failure
}

fn pull(args: &PullArgs, engine: Option<EngineKind>) -> Result<()> {
    let (dir, given) = split_args(args.target.as_deref(), args.dir.as_deref(), true)?;
    let dir = match (dir, &given) {
        (Some(d), _) => PathBuf::from(d),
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
            None => return Err(Failure::usage(format!("{} isn't a folder", dir.display()))),
        }
    };
    let mut engine = open_engine(engine, &target.remote)?;
    let request = pull::Request {
        dir: &dir,
        target: &target,
        merge: args.merge,
        state: state.as_ref(),
    };
    let report = pull::run(&mut engine, &request, &mut Terminal)?;
    print!("{}", output::render_pull(&report));
    if !report.unmerged.is_empty() {
        return Err(Failure::new(
            Exit::Conflict,
            format!(
                "left {} alone: changed on both sides",
                plan::files(report.unmerged.len())
            ),
        )
        .with_details(
            report
                .unmerged
                .iter()
                .map(|(p, how)| format!("{}  ({how})", plan::join(&report.path, p))),
        )
        .with_hint("run `soru pull --merge` to merge them"));
    }
    if !report.conflicts.is_empty() {
        return Err(Failure::new(
            Exit::Conflict,
            format!(
                "{} to resolve before you push",
                plan::files(report.conflicts.len())
            ),
        )
        .with_details(report.conflicts.iter().map(|p| plan::join(&report.path, p)))
        .with_hint(
            "edit out the conflict markers; for a binary file, upstream's copy is in \
             .soru/theirs/<path>: decide, then delete it",
        ));
    }
    Ok(())
}

fn status(args: &StatusArgs, engine: Option<EngineKind>) -> Result<()> {
    let dir = args.dir.clone().unwrap_or_else(|| PathBuf::from("."));
    if !dir.is_dir() {
        return Err(Failure::usage(format!("{} isn't a folder", dir.display())));
    }
    let Resolved { target, state, .. } = resolve(&dir, None)?;
    let mut engine = open_engine(engine, &target.remote)?;
    let report = status::run(&mut engine, &dir, &target, state.as_ref(), &mut Terminal)?;
    print!("{}", output::render_status(&report));
    Ok(())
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

/// Messages on stderr; questions only when stdin and stderr are terminals.
struct Terminal;

impl Ui for Terminal {
    fn info(&mut self, message: &str) {
        eprintln!("soru: {message}");
    }

    fn warn(&mut self, message: &str) {
        eprintln!("soru: warning: {message}");
    }

    fn confirm(&mut self, question: &str) -> Option<bool> {
        if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
            return None;
        }
        eprint!("{question} [y/N] ");
        let _ = io::stderr().flush();
        let mut answer = String::new();
        io::stdin().lock().read_line(&mut answer).ok()?;
        Some(matches!(answer.trim(), "y" | "Y" | "yes" | "Yes" | "YES"))
    }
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
