//! The `soru` command: argument parsing and output over the library (`soru::push`, `pull`,
//! `status`).

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::builder::styling::{AnsiColor, Style, Styles};
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueHint};
use clap_complete::Shell;

use soru::{Code, EngineKind, Exit, Failure, Mode, Result, Target, Ui, output, target};

/// Push a folder into any Git repo at an exact path, without cloning it.
#[derive(Parser)]
#[command(name = "soru", version, about, styles = STYLES)]
struct Cli {
    /// Which Git implementation to use: `git` (the system git) or `native` (built in, no git
    /// needed) [env: SORU_ENGINE] [default: git]
    #[arg(long, global = true, value_enum, value_name = "ENGINE")]
    engine: Option<EngineKind>,

    /// Print one JSON object on stdout (the result, or the error with a stable code) instead
    /// of the summary; never asks questions
    #[arg(long, global = true)]
    json: bool,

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
    /// Check what a push needs: git, who commits, the remote, push access and branch rules
    Doctor(DoctorArgs),
    /// Serve the push, pull and status tools over MCP (stdio), for AI agents
    Mcp,
    /// Print a completion script for your shell
    Completions(CompletionsArgs),
    /// Print the man page, or write every page into a folder
    Man(ManArgs),
    /// Update soru to the newest release, the way it was installed
    #[command(name = "self", subcommand)]
    SelfCommand(SelfCommand),
}

/// soru itself (one command for now; `self` keeps it apart from the folder commands).
#[derive(Subcommand)]
enum SelfCommand {
    /// Update soru to the newest release, the way it was installed
    #[command(visible_alias = "upgrade")]
    Update(SelfUpdateArgs),
}

#[derive(Args)]
struct SelfUpdateArgs {
    /// Only say whether a newer release is out; change nothing
    #[arg(long)]
    check: bool,
}

#[derive(Args)]
struct PushArgs {
    /// Local folder to push [default: the current folder]
    #[arg(value_hint = ValueHint::DirPath)]
    dir: Option<String>,

    /// Where it goes: <remote>[@<branch>]:<path>, e.g. anistark/soru@main:docs [default: the
    /// folder's saved target]
    #[arg(value_hint = ValueHint::Other)]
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
    #[arg(value_hint = ValueHint::Other)]
    target: Option<String>,

    /// Folder to pull into [default: the path's last segment, or the current folder when it's
    /// tracked]
    #[arg(value_hint = ValueHint::DirPath)]
    dir: Option<String>,

    /// Merge files changed on both sides (conflict markers for text, `.soru/theirs/` for binary)
    #[arg(long)]
    merge: bool,
}

#[derive(Args)]
struct StatusArgs {
    /// Folder to check [default: the current folder]
    #[arg(value_hint = ValueHint::DirPath)]
    dir: Option<PathBuf>,
}

#[derive(Args)]
struct DoctorArgs {
    /// What to check the remote of: a target <remote>[@<branch>]:<path>, or a tracked folder
    /// [default: the current folder, when it's tracked]
    target: Option<String>,
}

#[derive(Args)]
struct CompletionsArgs {
    /// The shell to write completions for
    #[arg(value_enum)]
    shell: Shell,
}

#[derive(Args)]
struct ManArgs {
    /// The command whose page to print [default: soru itself]
    #[arg(value_parser = ["push", "pull", "status", "doctor", "mcp", "completions", "man", "self"])]
    command: Option<String>,

    /// Write every page (soru.1, soru-push.1, ...) into this folder instead of printing one
    #[arg(long, value_name = "DIR", value_hint = ValueHint::DirPath, conflicts_with = "command")]
    dir: Option<PathBuf>,
}

/// What a command produced: the summary, the same as JSON, and a failure that came after the
/// main work (a pull request that didn't open, files a pull left in conflict).
struct Done {
    text: String,
    json: serde_json::Value,
    problem: Option<Failure>,
}

fn main() -> ExitCode {
    let cli = match command()
        .try_get_matches()
        .and_then(|matches| Cli::from_arg_matches(&matches))
    {
        Ok(cli) => cli,
        Err(e) => return bad_arguments(e),
    };
    if let Command::Mcp = cli.command {
        let stdin = io::stdin();
        return match soru::mcp::serve(stdin.lock(), io::stdout().lock()) {
            Ok(()) => Exit::Ok.into(),
            Err(e) => {
                eprintln!("soru: the MCP connection failed: {e}");
                Exit::Error.into()
            }
        };
    }
    let printed = match &cli.command {
        Command::Completions(args) => Some(completions(args.shell)),
        Command::Man(args) => Some(man(args)),
        _ => None,
    };
    if let Some(printed) = printed {
        return match printed {
            Ok(()) => Exit::Ok.into(),
            Err(e) => {
                eprintln!("soru: couldn't write it: {e}");
                Exit::Error.into()
            }
        };
    }
    let mut ui = Terminal {
        interactive: !cli.json,
    };
    let (command, result) = match &cli.command {
        Command::Push(args) => ("push", push(args, cli.engine, &mut ui)),
        Command::Pull(args) => ("pull", pull(args, cli.engine, &mut ui)),
        Command::Status(args) => ("status", status(args, cli.engine, &mut ui)),
        Command::Doctor(args) => ("doctor", doctor(args, cli.engine, &mut ui)),
        Command::SelfCommand(SelfCommand::Update(args)) => {
            ("self update", self_update(args, &mut ui))
        }
        Command::Mcp | Command::Completions(_) | Command::Man(_) => unreachable!("done above"),
    };
    match result {
        Ok(done) => {
            if cli.json {
                let mut json = done.json;
                if let Some(object) = json.as_object_mut() {
                    object.insert("ok".into(), done.problem.is_none().into());
                    object.insert("command".into(), command.into());
                    if let Some(problem) = &done.problem {
                        object.insert("error".into(), problem.to_json());
                    }
                }
                println!("{json}");
            } else {
                print!("{}", done.text);
            }
            match done.problem {
                Some(failure) => {
                    eprintln!("{failure}");
                    failure.exit.into()
                }
                None => Exit::Ok.into(),
            }
        }
        Err(failure) => {
            if cli.json {
                let json = serde_json::json!({
                    "ok": false,
                    "command": command,
                    "error": failure.to_json(),
                });
                println!("{json}");
            }
            eprintln!("{failure}");
            failure.exit.into()
        }
    }
}

/// clap's own errors (exit 2); as JSON too when `--json` was asked for.
/// ANSI colours rather than fixed ones, so help follows the terminal's own theme. clap writes
/// them only to a terminal and honours `NO_COLOR` and `CLICOLOR`.
const STYLES: Styles = Styles::styled()
    .header(AnsiColor::Green.on_default().bold())
    .usage(AnsiColor::Green.on_default().bold())
    .literal(AnsiColor::Cyan.on_default().bold())
    .placeholder(AnsiColor::Cyan.on_default())
    .error(AnsiColor::Red.on_default().bold())
    .valid(AnsiColor::Green.on_default())
    .invalid(AnsiColor::Yellow.on_default());

const DOCS: &str = "https://anistark.github.io/soru";

/// The CLI with its help dressed up: the docs link at the end, and the pixel wordmark on top
/// when help goes to a terminal.
fn command() -> clap::Command {
    let header = STYLES.get_header();
    let cmd = Cli::command().after_help(format!("{header}Docs:{header:#} {DOCS}"));
    // clap drops the colours itself when they're off.
    match banner(true) {
        Some(banner) => cmd.about(banner),
        None => cmd,
    }
}

/// "soru" in half-block pixels, with the version and tagline beside it, for `--help` and
/// `--version`. Only for a terminal at least 60 columns wide (going by `COLUMNS` when it's
/// exported), so piped help stays plain and scripts still read one version line.
fn banner(colour: bool) -> Option<String> {
    if !io::stdout().is_terminal() || !io::stderr().is_terminal() {
        return None;
    }
    let narrow = std::env::var("COLUMNS")
        .ok()
        .and_then(|c| c.parse::<usize>().ok())
        .is_some_and(|c| c < 60);
    if narrow {
        return None;
    }
    let (mark, name, dim) = if colour {
        let green = AnsiColor::Green.on_default();
        (green, green.bold(), Style::new().dimmed())
    } else {
        (Style::new(), Style::new(), Style::new())
    };
    let version = env!("CARGO_PKG_VERSION");
    let side = [
        format!("{name}soru{name:#} {dim}{version}{dim:#}"),
        "push a folder into any git repo".to_owned(),
        "at an exact path, without cloning it".to_owned(),
    ];
    let pixels = [
        " ▄▄▄  ▄▄  ▄ ▄▄ ▄  ▄",
        "▀▄▄  █  █ █▀   █  █",
        "▄▄▄▀ ▀▄▄▀ █    ▀▄▄█",
    ];
    let lines: Vec<String> = pixels
        .iter()
        .zip(&side)
        .map(|(p, s)| format!("{mark}{p}{mark:#}   {s}"))
        .collect();
    Some(lines.join("\n"))
}

/// After `--version`, a line about a newer release on crates.io. Only when both stdout and
/// stderr are a terminal, so scripts reading the version never wait on the network.
fn update_notice() {
    if !io::stdout().is_terminal() || !io::stderr().is_terminal() {
        return;
    }
    let Some(latest) = soru::update::available() else {
        return;
    };
    let (warn, literal) = if no_colour() {
        (Style::new(), Style::new())
    } else {
        (AnsiColor::Yellow.on_default().bold(), *STYLES.get_literal())
    };
    let current = env!("CARGO_PKG_VERSION");
    eprintln!();
    eprintln!("{warn}Update available:{warn:#} {current} → {latest}");
    eprintln!("To update, run: {literal}soru self update{literal:#}");
    eprintln!("What's new: {DOCS}/docs/reference/changelog/");
}

/// `NO_COLOR` set, or `CLICOLOR=0`: what clap goes by for help.
fn no_colour() -> bool {
    std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty())
        || std::env::var("CLICOLOR").is_ok_and(|v| v == "0")
}

fn bad_arguments(e: clap::Error) -> ExitCode {
    use clap::error::ErrorKind;
    if e.kind() == ErrorKind::DisplayVersion {
        match banner(!no_colour()) {
            Some(banner) => println!("{banner}"),
            None => {
                let _ = e.print();
            }
        }
        update_notice();
        return Exit::Ok.into();
    }
    let informational = matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion);
    if !informational && std::env::args().any(|a| a == "--json") {
        let message = e.kind().to_string();
        let detail = e.to_string();
        // Like every other `--json` object, it says which command it's about: the first
        // argument that names one, or null.
        let names: Vec<String> = Cli::command()
            .get_subcommands()
            .map(|c| c.get_name().to_string())
            .collect();
        let command = std::env::args().skip(1).find(|a| names.contains(a));
        let json = serde_json::json!({
            "ok": false,
            "command": command,
            "error": {
                "code": Code::Usage.as_str(),
                "exit": Exit::Usage as u8,
                "message": message,
                "details": detail.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>(),
                "hint": match &command {
                    Some(command) => format!("run soru {command} --help"),
                    None => "run soru --help".to_string(),
                },
            },
        });
        println!("{json}");
        eprint!("{e}");
        return Exit::Usage.into();
    }
    e.exit()
}

fn to_json<T: serde::Serialize>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).expect("reports serialize")
}

fn parse_target(text: &str) -> Result<Target> {
    text.parse().map_err(|e: target::TargetError| {
        Failure::coded(Code::InvalidTarget, format!("invalid target `{text}`: {e}"))
            .with_hint(target::EXAMPLE)
    })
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

fn push(args: &PushArgs, engine: Option<EngineKind>, ui: &mut Terminal) -> Result<Done> {
    let (dir, target) = split_args(args.dir.as_deref(), args.target.as_deref(), false)?;
    let mut options = soru::PushOptions::new(dir.unwrap_or_else(|| ".".into()));
    options.target = target;
    options.mode = args.mode;
    options.message = args.message.clone();
    options.author = args.author.clone();
    options.dry_run = args.dry_run;
    options.yes = args.yes;
    options.branch = args.branch.clone();
    options.pr = args.pr;
    options.sign = match (args.sign, args.no_sign) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    };
    options.signoff = args.signoff;
    options.co_authors = args.co_author.clone();
    options.push_options = args.push_option.clone();
    options.engine = engine;
    let mut pushed = soru::push(&options, ui).map_err(with_pr_command)?;
    let mut text = output::render(&pushed.report);
    if let Some(pr) = &pushed.pull_request {
        text.push_str(&output::render_pull_request(pr));
    }
    let json = to_json(&pushed);
    let problem = match pushed.pull_request.take() {
        Some(soru::PullRequest {
            outcome: soru::PrOutcome::Failed(failure),
            ..
        }) => Some(failure),
        _ => None,
    };
    Ok(Done {
        text,
        json,
        problem,
    })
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

fn pull(args: &PullArgs, engine: Option<EngineKind>, ui: &mut Terminal) -> Result<Done> {
    let (dir, target) = split_args(args.target.as_deref(), args.dir.as_deref(), true)?;
    let options = soru::PullOptions {
        target,
        dir: dir.map(PathBuf::from),
        merge: args.merge,
        engine,
    };
    let report = soru::pull(&options, ui)?;
    Ok(Done {
        text: output::render_pull(&report),
        json: to_json(&report),
        problem: report.problem(),
    })
}

fn status(args: &StatusArgs, engine: Option<EngineKind>, ui: &mut Terminal) -> Result<Done> {
    let options = soru::StatusOptions {
        dir: args.dir.clone().unwrap_or_else(|| PathBuf::from(".")),
        engine,
    };
    let report = soru::status(&options, ui)?;
    Ok(Done {
        text: output::render_status(&report),
        json: to_json(&report),
        problem: None,
    })
}

fn doctor(args: &DoctorArgs, engine: Option<EngineKind>, ui: &mut Terminal) -> Result<Done> {
    let (dir, target) = split_args(args.target.as_deref(), None, false)?;
    let options = soru::DoctorOptions {
        target,
        dir: dir.map(PathBuf::from),
        engine,
    };
    let report = soru::doctor(&options, ui)?;
    Ok(Done {
        text: output::render_doctor(&report),
        json: to_json(&report),
        problem: report.problem(),
    })
}

fn self_update(args: &SelfUpdateArgs, ui: &mut Terminal) -> Result<Done> {
    let options = soru::SelfUpdateOptions {
        check: args.check,
        ..Default::default()
    };
    let report = soru::self_update(&options, ui)?;
    Ok(Done {
        text: output::render_self_update(&report),
        json: to_json(&report),
        problem: None,
    })
}

/// A completion script for `shell`, on stdout.
fn completions(shell: Shell) -> io::Result<()> {
    let mut script = Vec::new();
    clap_complete::generate(shell, &mut Cli::command(), "soru", &mut script);
    io::stdout().lock().write_all(&script)
}

/// One man page on stdout, or all of them as files in `--dir`.
fn man(args: &ManArgs) -> io::Result<()> {
    let mut root = Cli::command().disable_help_subcommand(true);
    root.build();
    let page = |command: &clap::Command| {
        clap_mangen::Man::new(command.clone())
            .source(concat!("soru ", env!("CARGO_PKG_VERSION")))
            .manual("soru")
    };
    let Some(dir) = &args.dir else {
        let command = match &args.command {
            Some(name) => root.find_subcommand(name).expect("a name clap accepted"),
            None => &root,
        };
        let mut roff = Vec::new();
        page(command).render(&mut roff)?;
        return io::stdout().lock().write_all(&roff);
    };
    std::fs::create_dir_all(dir)?;
    // Every command, and the commands under one (`soru-self-update.1`).
    let mut todo = vec![&root];
    while let Some(command) = todo.pop() {
        page(command).generate_to(dir)?;
        todo.extend(command.get_subcommands());
    }
    Ok(())
}

/// Messages on stderr; questions only when asked to be interactive (not `--json`) and stdin
/// and stderr are terminals.
struct Terminal {
    interactive: bool,
}

impl Ui for Terminal {
    fn info(&mut self, message: &str) {
        eprintln!("soru: {message}");
    }

    fn warn(&mut self, message: &str) {
        eprintln!("soru: warning: {message}");
    }

    /// The command in a terminal may let git ask for a login, as git itself would. `--json`
    /// never does.
    fn interactive(&self) -> bool {
        self.interactive
    }

    fn confirm(&mut self, question: &str) -> Option<bool> {
        if !self.interactive || !io::stdin().is_terminal() || !io::stderr().is_terminal() {
            return None;
        }
        eprint!("{question} [y/N] ");
        let _ = io::stderr().flush();
        let mut answer = String::new();
        io::stdin().lock().read_line(&mut answer).ok()?;
        Some(matches!(answer.trim(), "y" | "Y" | "yes" | "Yes" | "YES"))
    }
}
