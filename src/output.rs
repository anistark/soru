//! The summaries printed after a push, pull or status, and web links for hosts whose URL
//! layout is known.

use std::fmt::Write as _;

use crate::engine::{Change, Kind};
use crate::plan::{self, Counts};
use crate::push::{Report, Status};
use crate::{pull, status};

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
    if !report.to_pull.is_empty() {
        out.push_str(&format!(
            "  upstream has {} you don't have yet; run `soru pull` to get {}\n",
            changes(report.to_pull.len()),
            if report.to_pull.len() == 1 {
                "it"
            } else {
                "them"
            }
        ));
    }
    out
}

/// A folder for messages: "this folder" when it's the current one.
fn folder(dir: &std::path::Path) -> String {
    if dir == std::path::Path::new(".") {
        "this folder".to_string()
    } else {
        dir.display().to_string()
    }
}

fn changes(n: usize) -> String {
    if n == 1 {
        "1 change".to_string()
    } else {
        format!("{n} changes")
    }
}

fn list(out: &mut String, title: &str, path: &str, items: &[Change]) {
    if items.is_empty() {
        return;
    }
    let _ = writeln!(out, "{title} ({}):", items.len());
    for c in items {
        let _ = writeln!(out, "  {}  {}", c.kind.letter(), plan::join(path, &c.path));
    }
}

/// The summary after `soru pull`.
pub fn render_pull(r: &pull::Report) -> String {
    let mut out = String::new();
    let at = format!("{}:{}", r.branch, r.path);
    let dir = folder(&r.dir);
    if r.fresh {
        let _ = writeln!(
            out,
            "soru: pulled {} from {at} ({}) into {dir}",
            plan::files(r.changes.len()),
            r.tip.short()
        );
    } else if r.changes.is_empty() && r.merged.is_empty() && r.restored.is_empty() {
        let _ = writeln!(
            out,
            "soru: {dir} already has everything from {at} ({})",
            r.tip.short()
        );
    } else {
        let _ = writeln!(out, "soru: pulled {at} ({}) into {dir}", r.tip.short());
        if !r.changes.is_empty() {
            let _ = writeln!(out, "  {}", Counts::of(&r.changes).describe());
        }
    }
    for p in &r.merged {
        let _ = writeln!(out, "  merged {p} (changed on both sides, no conflicts)");
    }
    for p in &r.restored {
        let _ = writeln!(out, "  brought back {p}: you deleted it, they changed it");
    }
    for p in &r.kept {
        let _ = writeln!(
            out,
            "  kept your {p}: they deleted it; push re-adds it, or delete it"
        );
    }
    for p in &r.skipped {
        let _ = writeln!(out, "  skipped {p}: soru doesn't check out submodules");
    }
    if r.to_push > 0 {
        let _ = writeln!(
            out,
            "  you have {} to push; run `soru push`",
            changes(r.to_push)
        );
    }
    out
}

/// The output of `soru status`.
pub fn render_status(r: &status::Report) -> String {
    let mut out = String::new();
    let at = format!("{}:{}", r.branch, r.path);
    let dir = folder(&r.dir);
    let Some(base) = &r.base else {
        let _ = writeln!(
            out,
            "soru: {dir} isn't tracked yet; a push replaces {at} on {} with it",
            r.remote
        );
        list(&mut out, "a push would change", &r.path, &r.to_push);
        if r.to_push.is_empty() {
            let _ = writeln!(out, "  it already matches {at}");
        }
        return out;
    };
    let _ = writeln!(out, "soru: {dir} tracks {at} on {}", r.remote);
    if *base == r.tip {
        let _ = writeln!(out, "  synced at {}, which is the tip", base.short());
    } else {
        let _ = writeln!(
            out,
            "  synced at {}, tip is {}",
            base.short(),
            r.tip.short()
        );
    }
    list(&mut out, "to push", &r.path, &r.to_push);
    list(&mut out, "to pull", &r.path, &r.to_pull);
    if !r.conflicts.is_empty() {
        let _ = writeln!(out, "conflicts ({}):", r.conflicts.len());
        for (p, how) in &r.conflicts {
            let _ = writeln!(out, "  {}  ({how})", plan::join(&r.path, p));
        }
        let _ = writeln!(out, "  run `soru pull --merge` to bring their changes in");
    }
    if !r.unresolved.is_empty() {
        let _ = writeln!(out, "to resolve ({}):", r.unresolved.len());
        for p in &r.unresolved {
            let _ = writeln!(out, "  {}", plan::join(&r.path, p));
        }
        let _ = writeln!(
            out,
            "  remove the conflict markers, or delete .soru/theirs/<path> once you've decided"
        );
    }
    if r.to_push.is_empty()
        && r.to_pull.is_empty()
        && r.conflicts.is_empty()
        && r.unresolved.is_empty()
    {
        let _ = writeln!(out, "  everything is in sync");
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
            to_pull: Vec::new(),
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
