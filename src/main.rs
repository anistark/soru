mod engine;
mod exit;
mod output;
mod plan;
mod push;
mod target;

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod testutil;

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};

use crate::engine::git_cli::{self, GitCli};
use crate::exit::{Exit, Failure, Result};
use crate::push::{Mode, Request, Ui};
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
}

#[derive(Args)]
struct PushArgs {
    /// Local folder to push
    dir: PathBuf,

    /// Where it goes: <remote>[@<branch>]:<path>, e.g. anistark/soru@main:docs
    target: Target,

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

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Push(args) => push(&args),
    };
    match result {
        Ok(()) => Exit::Ok.into(),
        Err(failure) => {
            eprintln!("{failure}");
            failure.exit.into()
        }
    }
}

fn push(args: &PushArgs) -> Result<()> {
    if !args.dir.is_dir() {
        return Err(Failure::usage(format!(
            "{} isn't a folder",
            args.dir.display()
        )));
    }
    let author = args.author.as_deref().map(str::trim);
    if let Some(author) = author {
        if !is_name_and_email(author) {
            return Err(Failure::usage(format!(
                "--author `{author}` should look like \"Name <email>\""
            )));
        }
    }
    git_cli::check_version()?;
    let mut engine = GitCli::new(&args.target.remote)?;
    let request = Request {
        dir: &args.dir,
        target: &args.target,
        mode: args.mode,
        message: args.message.as_deref(),
        author,
        dry_run: args.dry_run,
        yes: args.yes,
    };
    let report = push::run(&mut engine, &request, &mut Terminal)?;
    print!("{}", output::render(&report));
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
