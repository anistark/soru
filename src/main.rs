mod engine;
mod exit;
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

use crate::engine::git_cli::{self, GitCli};
use crate::exit::{Exit, Failure, Result};
use crate::push::{Mode, Ui};
use crate::state::State;
use crate::target::Target;

/// Push a folder into any Git repo at an exact path, without cloning it.
#[derive(Parser)]
#[command(name = "soru", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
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
    let result = match Cli::parse().command {
        Command::Push(args) => push(&args),
        Command::Pull(args) => pull(&args),
        Command::Status(args) => status(&args),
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

fn push(args: &PushArgs) -> Result<()> {
    let (dir, given) = split_args(args.dir.as_deref(), args.target.as_deref(), false)?;
    let dir = PathBuf::from(dir.unwrap_or_else(|| ".".into()));
    if !dir.is_dir() {
        return Err(Failure::usage(format!("{} isn't a folder", dir.display())));
    }
    let author = args.author.as_deref().map(str::trim);
    if let Some(author) = author {
        if !is_name_and_email(author) {
            return Err(Failure::usage(format!(
                "--author `{author}` should look like \"Name <email>\""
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
    git_cli::check_version()?;
    let mut engine = GitCli::new(&target.remote)?;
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
    };
    let report = push::run(&mut engine, &request, &mut Terminal)?;
    print!("{}", output::render(&report));
    Ok(())
}

fn pull(args: &PullArgs) -> Result<()> {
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
    git_cli::check_version()?;
    let mut engine = GitCli::new(&target.remote)?;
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

fn status(args: &StatusArgs) -> Result<()> {
    let dir = args.dir.clone().unwrap_or_else(|| PathBuf::from("."));
    if !dir.is_dir() {
        return Err(Failure::usage(format!("{} isn't a folder", dir.display())));
    }
    let Resolved { target, state, .. } = resolve(&dir, None)?;
    git_cli::check_version()?;
    let mut engine = GitCli::new(&target.remote)?;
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
