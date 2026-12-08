//! The summary printed after a push, and web links for hosts whose URL layout is known.

use crate::engine::Kind;
use crate::plan::{self, Counts};
use crate::push::{Report, Status};

/// The summary for stdout.
pub fn render(report: &Report) -> String {
    let at = format!("{}:{}", report.branch, report.path);
    let counts = Counts::of(&report.changes).describe();
    let mut out = String::new();
    match &report.status {
        Status::UpToDate => {
            out.push_str(&format!(
                "soru: nothing to push, {at} is already up to date at {}\n",
                report.base.short()
            ));
        }
        Status::DryRun => {
            out.push_str(&format!(
                "soru: dry run, nothing pushed. Pushing would change {at} (tip {}):\n",
                report.base.short()
            ));
            if let Some(kind) = report.replaces {
                out.push_str(&replaces_line(kind, &report.path));
            }
            for change in &report.changes {
                out.push_str(&format!(
                    "  {}  {}\n",
                    change.kind.letter(),
                    plan::join(&report.path, &change.path)
                ));
            }
            out.push_str(&format!("  {counts}\n"));
        }
        Status::Pushed { commit } => {
            out.push_str(&format!(
                "soru: pushed {} to {at} (on top of {})\n",
                commit.short(),
                report.base.short()
            ));
            if let Some(kind) = report.replaces {
                out.push_str(&replaces_line(kind, &report.path));
            }
            out.push_str(&format!("  {counts}\n"));
            if let Some(link) = tree_link(&report.remote, &report.branch, &report.path) {
                out.push_str(&format!("  {link}\n"));
            }
        }
    }
    out
}

fn replaces_line(kind: Kind, path: &str) -> String {
    format!("  replaces the {} at {path} with a folder\n", kind.noun())
}

/// Hosts with a known URL layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Host {
    GitHub,
    GitLab,
    Codeberg,
}

/// Host and `owner/repo` (without `.git`) from https, ssh and scp-style URLs.
fn web_repo(remote: &str) -> Option<(Host, String)> {
    let (host, path) = if let Some((_, rest)) = remote.split_once("://") {
        let rest = rest.rsplit_once('@').map_or(rest, |(_, r)| r);
        let (host, path) = rest.split_once('/')?;
        (host.split(':').next()?, path)
    } else {
        let rest = remote.rsplit_once('@').map_or(remote, |(_, r)| r);
        rest.split_once(':')?
    };
    let host = match host.to_ascii_lowercase().as_str() {
        "github.com" => Host::GitHub,
        "gitlab.com" => Host::GitLab,
        "codeberg.org" => Host::Codeberg,
        _ => return None,
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    path.contains('/').then(|| (host, path.to_string()))
}

/// A link to `path` on `branch`, for GitHub, GitLab and Codeberg.
pub fn tree_link(remote: &str, branch: &str, path: &str) -> Option<String> {
    let (host, repo) = web_repo(remote)?;
    let branch = encode(branch);
    let path = encode(path);
    Some(match host {
        Host::GitHub => format!("https://github.com/{repo}/tree/{branch}/{path}"),
        Host::GitLab => format!("https://gitlab.com/{repo}/-/tree/{branch}/{path}"),
        Host::Codeberg => format!("https://codeberg.org/{repo}/src/branch/{branch}/{path}"),
    })
}

/// Percent-encode everything but unreserved characters and `/`.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Change, ChangeKind, Oid};

    #[test]
    fn links_for_known_hosts() {
        assert_eq!(
            tree_link(
                "https://github.com/anistark/soru.git",
                "main",
                "data/reports"
            )
            .unwrap(),
            "https://github.com/anistark/soru/tree/main/data/reports"
        );
        assert_eq!(
            tree_link("git@github.com:anistark/soru.git", "release/1.x", "my docs").unwrap(),
            "https://github.com/anistark/soru/tree/release/1.x/my%20docs"
        );
        assert_eq!(
            tree_link("ssh://git@gitlab.com/group/sub/proj.git", "dev", "out").unwrap(),
            "https://gitlab.com/group/sub/proj/-/tree/dev/out"
        );
        assert_eq!(
            tree_link("https://user@codeberg.org/o/r", "main", "ü").unwrap(),
            "https://codeberg.org/o/r/src/branch/main/%C3%BC"
        );
        assert_eq!(tree_link("file:///srv/repo.git", "main", "x"), None);
        assert_eq!(tree_link("git@example.com:o/r.git", "main", "x"), None);
    }

    fn report(status: Status) -> Report {
        Report {
            status,
            remote: "https://github.com/o/r.git".into(),
            branch: "main".into(),
            path: "data".into(),
            base: Oid::new("0123456789abcdef0123"),
            changes: vec![
                Change {
                    kind: ChangeKind::Added,
                    path: "new.txt".into(),
                },
                Change {
                    kind: ChangeKind::Deleted,
                    path: "old.txt".into(),
                },
            ],
            replaces: None,
        }
    }

    #[test]
    fn pushed_summary() {
        let out = render(&report(Status::Pushed {
            commit: Oid::new("fedcba9876543210fedc"),
        }));
        assert_eq!(
            out,
            "soru: pushed fedcba987654 to main:data (on top of 0123456789ab)\n  \
             1 added, 1 deleted\n  https://github.com/o/r/tree/main/data\n"
        );
    }

    #[test]
    fn dry_run_lists_files() {
        let out = render(&report(Status::DryRun));
        assert!(out.contains("dry run, nothing pushed"));
        assert!(out.contains("  A  data/new.txt\n  D  data/old.txt\n"));
    }
}
