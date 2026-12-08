//! Exit codes, and the error type that carries one to `main`.

use std::fmt;
use std::process::ExitCode;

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

/// Something that stops a push: what happened, the lines that explain it, and what to do next.
#[derive(Debug)]
pub struct Failure {
    pub exit: Exit,
    pub message: String,
    pub details: Vec<String>,
    pub hint: Option<String>,
}

impl Failure {
    pub fn new(exit: Exit, message: impl Into<String>) -> Self {
        Self {
            exit,
            message: message.into(),
            details: Vec::new(),
            hint: None,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self::new(Exit::Error, message)
    }

    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(Exit::Usage, message)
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
    fn exit_codes_are_stable() {
        assert_eq!(Exit::Ok as u8, 0);
        assert_eq!(Exit::Error as u8, 1);
        assert_eq!(Exit::Usage as u8, 2);
        assert_eq!(Exit::Conflict as u8, 3);
        assert_eq!(Exit::Rejected as u8, 4);
    }
}
