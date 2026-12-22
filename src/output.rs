//! The summaries printed after a push, pull or status, and web links for hosts whose URL
//! layout is known.

use std::fmt::Write as _;

use crate::engine::{Change, Kind};
use crate::plan::{self, Counts};
use crate::push::{Report, Status};
use crate::{doctor, pull, status};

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
            out.push_str(&unseen_line("would delete", &report.unseen_deletions));
        }
        Status::Pushed { commit } => {
            out.push_str(&format!(
                "soru: pushed {} to {at} (on top of {})\n",
                commit.short(),
                report.base.short()
            ));
            if let Some(into) = &report.into {
                out.push_str(&format!("  on branch {}, for {into}\n", report.branch));
            }
            if let Some(kind) = report.replaces {
                out.push_str(&replaces_line(kind, &report.path));
            }
            out.push_str(&format!("  {counts}\n"));
            out.push_str(&unseen_line("deleted", &report.unseen_deletions));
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

/// Files that go only because the folder doesn't have them: the easy mistake with replace
/// mode, so it's said in words and not only counted.
fn unseen_line(verb: &str, paths: &[String]) -> String {
    const SHOWN: usize = 3;
    if paths.is_empty() {
        return String::new();
    }
    let mut names = paths[..paths.len().min(SHOWN)].join(", ");
    if paths.len() > SHOWN {
        names.push_str(", ...");
    }
    let (were, them) = if paths.len() == 1 {
        ("wasn't", "it")
    } else {
        ("weren't", "them")
    };
    format!(
        "  {verb} {} that {were} in your folder ({names}); --mode overlay keeps {them}\n",
        plan::files(paths.len())
    )
}

pub use crate::forge::tree_link;

/// The line about a `--pr` push's pull request (nothing for a failure: that's an error).
pub fn render_pull_request(pr: &crate::PullRequest) -> String {
    let noun = pr.noun;
    let link = |url: &Option<String>| url.clone().unwrap_or_else(|| "(no link given)".into());
    match &pr.outcome {
        crate::PrOutcome::WouldOpen => {
            format!("  would open a {noun} from {} into {}\n", pr.from, pr.into)
        }
        crate::PrOutcome::NotNeeded => format!("  no {noun}: {} already has everything\n", pr.into),
        crate::PrOutcome::Opened { url } => format!("  opened a {noun}: {}\n", link(url)),
        crate::PrOutcome::AlreadyOpen { url } => {
            format!("  a {noun} is already open: {}\n", link(url))
        }
        crate::PrOutcome::Failed(_) => String::new(),
    }
}

/// What `soru self update` prints.
pub fn render_self_update(r: &crate::self_update::Report) -> String {
    use crate::self_update::Status;
    match r.status {
        Status::Newest => format!("soru {} is the newest release\n", r.current),
        Status::Available => format!(
            "soru {} is out (this is {})\n  update with: soru self update ({})\n",
            r.latest,
            r.current,
            r.how.as_str()
        ),
        Status::Updated => format!(
            "soru: updated {} to {} with {}\n  {}\n  what's new: https://anistark.github.io/soru/docs/reference/changelog/\n",
            r.current,
            r.latest,
            r.how.as_str(),
            r.path
        ),
    }
}

/// The list `soru doctor` prints.
pub fn render_doctor(r: &doctor::Report) -> String {
    let mut out = String::new();
    match (&r.remote, &r.path) {
        (Some(remote), Some(path)) => {
            let branch = r
                .branch
                .as_ref()
                .map(|b| format!("@{b}"))
                .unwrap_or_default();
            let _ = writeln!(out, "soru: checked {remote}{branch}:{path}");
        }
        _ => {
            let _ = writeln!(
                out,
                "soru: checked this machine (no target to check a remote)"
            );
        }
    }
    let width = r.checks.iter().map(|c| c.name.len()).max().unwrap_or(0);
    for check in &r.checks {
        let label = match check.status {
            doctor::Status::Ok => "ok",
            doctor::Status::Warning => "warn",
            doctor::Status::Failed => "fail",
            doctor::Status::Note => "note",
        };
        let name = check.name.replace('-', " ");
        let _ = writeln!(out, "  {label:<4}  {name:<width$}  {}", check.found);
        let indent = " ".repeat(width + 10);
        for line in &check.details {
            let _ = writeln!(out, "{indent}{line}");
        }
        if let Some(hint) = &check.hint {
            let _ = writeln!(out, "{indent}hint: {hint}");
        }
    }
    let count = |n: usize, one: &str, many: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {many}")),
    };
    let off: Vec<String> = [
        count(
            r.count(doctor::Status::Failed),
            "check failed",
            "checks failed",
        ),
        count(r.count(doctor::Status::Warning), "warning", "warnings"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if off.is_empty() {
        let _ = writeln!(
            out,
            "  {}",
            if r.remote.is_some() {
                "nothing stands in the way of a push"
            } else {
                "nothing wrong on this machine"
            }
        );
    } else {
        let _ = writeln!(out, "  {}", off.join(", "));
    }
    if r.remote.is_none() {
        let _ = writeln!(
            out,
            "  to check a remote too: soru doctor <remote>[@<branch>]:<path>"
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Change, ChangeKind, Oid};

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
            into: None,
            branch_exists: true,
            unseen_deletions: Vec::new(),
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
    fn deletions_the_folder_never_had_are_named() {
        let mut r = report(Status::DryRun);
        r.unseen_deletions = vec!["old.txt".into()];
        assert!(render(&r).contains(
            "  would delete 1 file that wasn't in your folder (old.txt); --mode overlay keeps it\n"
        ));
        r.status = Status::Pushed {
            commit: Oid::new("fedcba9876543210fedc"),
        };
        r.unseen_deletions = ["a", "b", "c", "d"].map(String::from).to_vec();
        assert!(render(&r).contains(
            "  deleted 4 files that weren't in your folder (a, b, c, ...); --mode overlay keeps them\n"
        ));
    }

    #[test]
    fn dry_run_lists_files() {
        let out = render(&report(Status::DryRun));
        assert!(out.contains("dry run, nothing pushed"));
        assert!(out.contains("  A  data/new.txt\n  D  data/old.txt\n"));
    }
}
