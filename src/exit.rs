//! Exit codes, and the error type that carries one to `main`.

use std::fmt;
use std::path::Path;
use std::process::ExitCode;

/// Where a problem that looks like soru's own gets reported.
pub const ISSUES: &str = "https://github.com/anistark/soru/issues";

/// How soru exits. The numbers are part of the CLI contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// Pushed, or nothing to push.
    Ok = 0,
    /// Network, git missing, or anything unexpected.
    Error = 1,
    /// Bad arguments or target.
    Usage = 2,
    /// The target path changed upstream, or exists in `add` mode.
    Conflict = 3,
    /// The host refused: auth, permissions, protected branch, server hook.
    Rejected = 4,
}

impl From<Exit> for ExitCode {
    fn from(exit: Exit) -> Self {
        ExitCode::from(exit as u8)
    }
}

/// What went wrong, for programs: a stable, kebab-case name (`--json`, the library, MCP).
/// Each code belongs to one exit code. New codes may be added; existing ones keep their name
/// and exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Code {
    // exit 1
    /// Anything unexpected without a more specific code.
    Error,
    /// The remote couldn't be reached or answered unexpectedly.
    Network,
    /// git isn't installed, or is too old (git engine; `--merge` and `--sign` on native).
    GitMissing,
    /// No committer identity (`user.name` / `user.email`).
    Identity,
    /// The branch doesn't exist on the remote, or the remote has no default branch.
    MissingBranch,
    /// The path doesn't exist on the branch (pull).
    MissingPath,
    /// The path is a file or submodule upstream, not a folder (pull).
    PathNotFolder,
    /// The branch kept moving; soru gave up retrying.
    GaveUp,
    /// The user answered no at a prompt.
    Cancelled,
    /// Replace mode would delete many files and nobody confirmed (no TTY, no `-y`).
    DeleteRefused,
    /// Nothing to push: the folder (or the result) would be empty.
    EmptyFolder,
    /// `.soru/` can't be read or is from a newer soru.
    State,
    /// Signing the commit failed.
    SignFailed,
    /// Pushed, but the pull request couldn't be opened.
    PrFailed,
    /// A Git LFS transfer failed.
    Lfs,
    /// A pull would write through a symlink.
    Symlink,
    /// The repository uses SHA-256 object ids.
    Sha256Unsupported,
    /// The server lacks something the native engine needs (protocol v2, report-status).
    UnsupportedServer,
    /// `soru doctor` found something a push would fail on.
    ChecksFailed,
    /// `soru self update` couldn't replace soru (no release build, a bad download, a folder
    /// it can't write, cargo failed).
    UpdateFailed,
    // exit 2
    /// Bad arguments.
    Usage,
    /// The target doesn't parse.
    InvalidTarget,
    /// No target given and none saved for the folder.
    NoTarget,
    /// The local folder doesn't exist or isn't a folder.
    NotAFolder,
    /// A first pull into a folder that isn't empty.
    NotEmpty,
    /// The folder tracks a different target than the one given (pull).
    TracksElsewhere,
    /// `--pr` on a host soru can't identify.
    UnknownForge,
    /// A token would have to go over plain `http://`.
    InsecureHttp,
    // exit 3
    /// Changed on both sides; nothing was pushed.
    Conflict,
    /// Conflicts from the last pull are still unresolved.
    Unresolved,
    /// A pull left files changed on both sides alone (run `pull --merge`).
    Unmerged,
    /// The path already exists (`--mode add`).
    PathExists,
    /// A folder on the way to the path is a file upstream: the path can't be made without
    /// deleting it.
    PathBlocked,
    // exit 4
    /// The host refused the push.
    Refused,
    /// The host refused the credentials, or there were none.
    Auth,
    /// The branch is protected; push with `--pr` instead.
    ProtectedBranch,
}

impl Code {
    /// The stable name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Network => "network",
            Self::GitMissing => "git-missing",
            Self::Identity => "identity",
            Self::MissingBranch => "missing-branch",
            Self::MissingPath => "missing-path",
            Self::PathNotFolder => "path-not-folder",
            Self::GaveUp => "gave-up",
            Self::Cancelled => "cancelled",
            Self::DeleteRefused => "delete-refused",
            Self::EmptyFolder => "empty-folder",
            Self::State => "state",
            Self::SignFailed => "sign-failed",
            Self::PrFailed => "pr-failed",
            Self::Lfs => "lfs",
            Self::Symlink => "symlink",
            Self::Sha256Unsupported => "sha256-unsupported",
            Self::UnsupportedServer => "unsupported-server",
            Self::ChecksFailed => "checks-failed",
            Self::UpdateFailed => "update-failed",
            Self::Usage => "usage",
            Self::InvalidTarget => "invalid-target",
            Self::NoTarget => "no-target",
            Self::NotAFolder => "not-a-folder",
            Self::NotEmpty => "not-empty",
            Self::TracksElsewhere => "tracks-elsewhere",
            Self::UnknownForge => "unknown-forge",
            Self::InsecureHttp => "insecure-http",
            Self::Conflict => "conflict",
            Self::Unresolved => "unresolved",
            Self::Unmerged => "unmerged",
            Self::PathExists => "path-exists",
            Self::PathBlocked => "path-blocked",
            Self::Refused => "refused",
            Self::Auth => "auth",
            Self::ProtectedBranch => "protected-branch",
        }
    }

    /// The exit code this code goes with.
    pub fn exit(self) -> Exit {
        use Code::*;
        match self {
            Error | Network | GitMissing | Identity | MissingBranch | MissingPath
            | PathNotFolder | GaveUp | Cancelled | DeleteRefused | EmptyFolder | State
            | SignFailed | PrFailed | Lfs | Symlink | Sha256Unsupported | UnsupportedServer
            | ChecksFailed | UpdateFailed => Exit::Error,
            Usage | InvalidTarget | NoTarget | NotAFolder | NotEmpty | TracksElsewhere
            | UnknownForge | InsecureHttp => Exit::Usage,
            Conflict | Unresolved | Unmerged | PathExists | PathBlocked => Exit::Conflict,
            Refused | Auth | ProtectedBranch => Exit::Rejected,
        }
    }

    /// The general code for an exit code.
    fn generic(exit: Exit) -> Self {
        match exit {
            Exit::Ok | Exit::Error => Self::Error,
            Exit::Usage => Self::Usage,
            Exit::Conflict => Self::Conflict,
            Exit::Rejected => Self::Refused,
        }
    }

    /// Every code, for docs and tests.
    pub const ALL: [Code; 36] = [
        Self::Error,
        Self::Network,
        Self::GitMissing,
        Self::Identity,
        Self::MissingBranch,
        Self::MissingPath,
        Self::PathNotFolder,
        Self::GaveUp,
        Self::Cancelled,
        Self::DeleteRefused,
        Self::EmptyFolder,
        Self::State,
        Self::SignFailed,
        Self::PrFailed,
        Self::Lfs,
        Self::Symlink,
        Self::Sha256Unsupported,
        Self::UnsupportedServer,
        Self::ChecksFailed,
        Self::UpdateFailed,
        Self::Usage,
        Self::InvalidTarget,
        Self::NoTarget,
        Self::NotAFolder,
        Self::NotEmpty,
        Self::TracksElsewhere,
        Self::UnknownForge,
        Self::InsecureHttp,
        Self::Conflict,
        Self::Unresolved,
        Self::Unmerged,
        Self::PathExists,
        Self::PathBlocked,
        Self::Refused,
        Self::Auth,
        Self::ProtectedBranch,
    ];
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Something that stops a command: what happened, the lines that explain it, and what to do
/// next.
#[derive(Debug)]
pub struct Failure {
    pub exit: Exit,
    pub code: Code,
    pub message: String,
    pub details: Vec<String>,
    pub hint: Option<String>,
}

impl Failure {
    pub fn new(exit: Exit, message: impl Into<String>) -> Self {
        Self {
            exit,
            code: Code::generic(exit),
            message: message.into(),
            details: Vec::new(),
            hint: None,
        }
    }

    /// A failure with a specific code (and that code's exit code).
    pub fn coded(code: Code, message: impl Into<String>) -> Self {
        Self::new(code.exit(), message).with_code(code)
    }

    /// Set the code, and the exit code that goes with it.
    pub fn with_code(mut self, code: Code) -> Self {
        self.code = code;
        self.exit = code.exit();
        self
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self::new(Exit::Error, message)
    }

    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(Exit::Usage, message)
    }

    /// A file-system call that failed: `couldn't <action> <path>: <why>`, with the next step
    /// for that kind of error.
    pub fn io(action: &str, path: impl AsRef<Path>, e: &std::io::Error) -> Self {
        use std::io::ErrorKind;
        let path = path.as_ref().display().to_string();
        let hint = match e.kind() {
            ErrorKind::PermissionDenied => {
                format!("check that your user may {action} {path}")
            }
            ErrorKind::NotFound => format!(
                "{path} isn't there: check the path, and that nothing else is changing the \
                 folder while soru runs"
            ),
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => {
                "the disk is full: free some space, then run it again".to_string()
            }
            _ => format!("run it again; if it keeps happening, report it at {ISSUES}"),
        };
        Self::error(format!("couldn't {action} {path}: {e}")).with_hint(hint)
    }

    /// soru's scratch folder (in the temp folder) couldn't be used: `couldn't <what>: <why>`.
    pub fn scratch(what: &str, e: &dyn fmt::Display) -> Self {
        Self::error(format!("couldn't {what}: {e}")).with_hint(format!(
            "soru works in a folder of its own under {}: check that it's writable and has \
             space, or set TMPDIR to a folder that is",
            std::env::temp_dir().display()
        ))
    }

    /// Something soru never expects (an answer it can't read, a state it shouldn't be in).
    pub fn bug(message: impl Into<String>) -> Self {
        Self::error(message).with_hint(format!(
            "this looks like a bug in soru: please report it, with the lines above, at {ISSUES}"
        ))
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn with_details(mut self, details: impl IntoIterator<Item = String>) -> Self {
        self.details.extend(details);
        self
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "soru: {}", self.message)?;
        for line in &self.details {
            write!(f, "\n  {line}")?;
        }
        if let Some(hint) = &self.hint {
            write!(f, "\nhint: {hint}")?;
        }
        Ok(())
    }
}

pub type Result<T, E = Failure> = std::result::Result<T, E>;

impl Failure {
    /// The failure as JSON: `{"code", "exit", "message", "details", "hint"}`.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "code": self.code.as_str(),
            "exit": self.exit as u8,
            "message": self.message,
            "details": self.details,
            "hint": self.hint,
        })
    }
}

impl serde::Serialize for Failure {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        self.to_json().serialize(serializer)
    }
}

/// Serialize a failure where serde wants a function (`serialize_with`).
pub fn serialize_failure<S: serde::Serializer>(
    failure: &Failure,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serde::Serialize::serialize(failure, serializer)
}

/// `[(path, note)]` as `[{"path", "how"}]`.
pub fn serialize_notes<S: serde::Serializer>(
    notes: &[(String, &'static str)],
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq;
    let mut seq = serializer.serialize_seq(Some(notes.len()))?;
    for (path, how) in notes {
        seq.serialize_element(&serde_json::json!({"path": path, "how": how}))?;
    }
    seq.end()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_has_message_details_and_hint() {
        let f = Failure::new(Exit::Conflict, "conflict")
            .with_details(["M\tdata/a.txt".to_string()])
            .with_hint("pull first");
        assert_eq!(
            f.to_string(),
            "soru: conflict\n  M\tdata/a.txt\nhint: pull first"
        );
    }

    #[test]
    fn codes_are_unique_kebab_case_and_keep_their_exit() {
        let names: std::collections::BTreeSet<&str> =
            Code::ALL.iter().map(|c| c.as_str()).collect();
        assert_eq!(names.len(), Code::ALL.len());
        assert!(names.iter().all(|n| {
            n.chars()
                .all(|c| c.is_ascii_lowercase() || c == '-' || c.is_ascii_digit())
        }));
        let f = Failure::error("x").with_code(Code::ProtectedBranch);
        assert_eq!(f.exit, Exit::Rejected);
        assert_eq!(Failure::new(Exit::Conflict, "x").code, Code::Conflict);
        assert_eq!(Failure::usage("x").code.as_str(), "usage");
    }

    #[test]
    fn exit_codes_are_stable() {
        assert_eq!(Exit::Ok as u8, 0);
        assert_eq!(Exit::Error as u8, 1);
        assert_eq!(Exit::Usage as u8, 2);
        assert_eq!(Exit::Conflict as u8, 3);
        assert_eq!(Exit::Rejected as u8, 4);
    }
}
