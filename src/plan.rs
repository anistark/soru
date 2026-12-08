//! What a push changes at the target path: counts and file lists, from tree comparisons only.

use crate::engine::{Change, ChangeKind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub added: usize,
    pub modified: usize,
    pub deleted: usize,
}

impl Counts {
    pub fn of(changes: &[Change]) -> Self {
        let mut counts = Self::default();
        for change in changes {
            match change.kind {
                ChangeKind::Added => counts.added += 1,
                ChangeKind::Modified => counts.modified += 1,
                ChangeKind::Deleted => counts.deleted += 1,
            }
        }
        counts
    }

    /// `3 added, 1 deleted`, leaving out zeros. `no file changes` when everything is zero.
    pub fn describe(&self) -> String {
        let parts: Vec<String> = [
            (self.added, "added"),
            (self.modified, "modified"),
            (self.deleted, "deleted"),
        ]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect();
        if parts.is_empty() {
            "no file changes".to_string()
        } else {
            parts.join(", ")
        }
    }
}

/// Paths of the deleted files, joined to the target path.
pub fn deleted(changes: &[Change], target: &str) -> Vec<String> {
    changes
        .iter()
        .filter(|c| c.kind == ChangeKind::Deleted)
        .map(|c| join(target, &c.path))
        .collect()
}

/// `1 file`, `3 files`.
pub fn files(n: usize) -> String {
    if n == 1 {
        "1 file".to_string()
    } else {
        format!("{n} files")
    }
}

/// `target/rel`, for paths relative to the pushed folder.
pub fn join(target: &str, rel: &str) -> String {
    format!("{target}/{rel}")
}

/// A byte count for people: `512 B`, `1.5 KB`, `3.2 MB`, `1.1 GB`.
pub fn bytes(n: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = n as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} B")
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(kind: ChangeKind, path: &str) -> Change {
        Change {
            kind,
            path: path.into(),
        }
    }

    #[test]
    fn counts_and_description() {
        let changes = [
            change(ChangeKind::Added, "a"),
            change(ChangeKind::Added, "b"),
            change(ChangeKind::Deleted, "c"),
        ];
        let counts = Counts::of(&changes);
        assert_eq!(counts.describe(), "2 added, 1 deleted");
        assert_eq!(Counts::default().describe(), "no file changes");
        assert_eq!(deleted(&changes, "data"), ["data/c"]);
    }
}
