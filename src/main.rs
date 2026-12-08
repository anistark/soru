mod target;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum Mode {
    /// <path> becomes exactly the folder, deletions included
    Replace,
    /// Add and overwrite files, never delete
    Overlay,
    /// Fail if <path> already exists
    Add,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Replace => "replace",
            Self::Overlay => "overlay",
            Self::Add => "add",
        }
    }
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Command::Push(args) => push(&args),
    }
}

fn push(args: &PushArgs) -> ExitCode {
    let t = &args.target;
    let message = args
        .message
        .clone()
        .unwrap_or_else(|| format!("soru: update {}", t.path));

    eprintln!(
        "soru {}: `push` isn't implemented yet (v0.1 is in progress).\n",
        env!("CARGO_PKG_VERSION")
    );
    eprintln!("  folder   {}", args.dir.display());
    eprintln!("  remote   {}", t.remote);
    eprintln!(
        "  branch   {}",
        t.branch.as_deref().unwrap_or("(remote default)")
    );
    eprintln!("  path     {}", t.path);
    eprintln!("  mode     {}", args.mode.name());
    eprintln!("  message  {message}");
    eprintln!(
        "  dry run  {}   confirm deletes  {}",
        args.dry_run, !args.yes
    );
    ExitCode::from(1)
}
