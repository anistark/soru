//! Running the `soru` binary in tests. Only for integration tests: it needs the
//! `CARGO_BIN_EXE_soru` path Cargo sets for them.

#![allow(dead_code)]

use std::collections::BTreeSet;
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

// Reading `--help`: the flags, arguments and words a command shows (`tests/docs.rs`,
// `tests/contract.rs`).

/// Whitespace collapsed, so clap's line wrapping doesn't matter.
pub fn flat(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The long flags `--help` lists (`--dry-run` from `      --dry-run` or `  -y, --yes`).
pub fn flags(help: &str) -> BTreeSet<String> {
    help.lines()
        .filter(|line| line.len() - line.trim_start().len() <= 6)
        .filter_map(|line| {
            let line = line.trim_start();
            let long = match line.split_once(", ") {
                Some((short, rest)) if short.len() == 2 && short.starts_with('-') => rest,
                _ => line,
            };
            long.starts_with("--")
                .then(|| long.split(' ').next().unwrap_or_default().to_string())
        })
        .collect()
}

/// The arguments `--help` lists (`DIR` from `  [DIR]`, `SHELL` from `  <SHELL>`).
pub fn arguments(help: &str) -> Vec<String> {
    help.lines()
        .filter_map(|line| {
            let optional = line.strip_prefix("  [").and_then(|l| l.strip_suffix(']'));
            let required = line.strip_prefix("  <").and_then(|l| l.strip_suffix('>'));
            optional.or(required)
        })
        .map(str::to_string)
        .collect()
}

/// The short flag of each long one `--help` lists (`-m` for `--message`).
pub fn shorts(help: &str) -> std::collections::BTreeMap<String, String> {
    help.lines()
        .filter_map(|line| {
            let (short, rest) = line.trim_start().split_once(", ")?;
            let long = rest.split(' ').next()?;
            (short.len() == 2 && short.starts_with('-') && long.starts_with("--"))
                .then(|| (long.to_string(), short.to_string()))
        })
        .collect()
}
