//! Running the `soru` binary in tests. Only for integration tests: it needs the
//! `CARGO_BIN_EXE_soru` path Cargo sets for them.

#![allow(dead_code)]

use std::path::Path;
use std::process::Command;

use crate::common::env;

pub struct Run {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Run {
    #[track_caller]
    pub fn ok(&self) -> &Self {
        assert_eq!(
            self.code, 0,
            "stdout:\n{}\nstderr:\n{}",
            self.stdout, self.stderr
        );
        self
    }

    #[track_caller]
    pub fn exits(&self, code: i32) -> &Self {
        assert_eq!(
            self.code, code,
            "stdout:\n{}\nstderr:\n{}",
            self.stdout, self.stderr
        );
        self
    }

    /// stdout and stderr together, for `contains` checks.
    pub fn all(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

/// Run soru in `cwd` (or the test's cwd) with a hermetic git environment.
pub fn soru_full(
    cwd: Option<&Path>,
    args: &[&str],
    extra: &[(&str, &str)],
    removed: &[&str],
) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_soru"));
    cmd.args(args);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    env(&mut cmd, true);
    for (key, value) in extra {
        cmd.env(key, value);
    }
    for key in removed {
        cmd.env_remove(key);
    }
    let out = cmd.output().expect("run soru");
    Run {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

pub fn soru_with(args: &[&str], extra: &[(&str, &str)], removed: &[&str]) -> Run {
    soru_full(None, args, extra, removed)
}

pub fn soru(args: &[&str]) -> Run {
    soru_full(None, args, &[], &[])
}

/// Run soru inside `dir`.
pub fn soru_in(dir: &Path, args: &[&str]) -> Run {
    soru_full(Some(dir), args, &[], &[])
}

pub fn p(path: &Path) -> &str {
    path.to_str().unwrap()
}
