//! Names that differ only in case (`notes.txt`, `NOTES.txt`) can't both exist on a
//! case-insensitive file system (macOS and Windows by default). soru leaves such paths alone
//! there: never written by a pull, never pushed, never deleted upstream, like submodules.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

/// Whether the file system holding `dir` treats names that differ only in case as the same.
/// Probes with a temporary file; assumes case-sensitive if the probe can't be made.
pub fn ignores_case(dir: &Path) -> bool {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = format!(".soru-case-probe-{}-{n}", std::process::id());
    let probe = dir.join(&name);
    if fs::write(&probe, b"").is_err() {
        return false;
    }
    let upper = dir.join(name.to_uppercase());
    let ignores = upper.exists();
    let _ = fs::remove_file(&probe);
    ignores
}

/// The paths among `paths` that would collide with another on a case-insensitive file
/// system: two files whose names differ only in case, or files under folders whose names do
/// (`Docs/a.txt` and `docs/b.txt`).
pub fn collisions<'a>(paths: impl IntoIterator<Item = &'a String>) -> BTreeSet<String> {
    let paths: Vec<&String> = paths.into_iter().collect();
    let mut spellings: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    for path in &paths {
        for prefix in prefixes(path) {
            spellings
                .entry(prefix.to_lowercase())
                .or_default()
                .insert(prefix);
        }
    }
    let clashing: BTreeSet<&str> = spellings
        .into_values()
        .filter(|s| s.len() > 1)
        .flatten()
        .collect();
    paths
        .into_iter()
        .filter(|p| prefixes(p).any(|prefix| clashing.contains(prefix)))
        .cloned()
        .collect()
}

/// `a`, `a/b`, `a/b/c.txt` for `a/b/c.txt`.
fn prefixes(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/')
        .map(move |(i, _)| &path[..i])
        .chain(std::iter::once(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|p| p.to_string()).collect()
    }

    #[test]
    fn finds_names_that_differ_only_in_case() {
        let paths = set(&["notes.txt", "NOTES.txt", "other.txt"]);
        assert_eq!(collisions(&paths), set(&["NOTES.txt", "notes.txt"]));
    }

    #[test]
    fn finds_folders_that_differ_only_in_case() {
        let paths = set(&["Docs/a.txt", "docs/b.txt", "docs/c.txt", "src/x.rs"]);
        assert_eq!(
            collisions(&paths),
            set(&["Docs/a.txt", "docs/b.txt", "docs/c.txt"])
        );
    }

    #[test]
    fn same_folder_different_files_is_fine() {
        let paths = set(&["docs/a.txt", "docs/b.txt", "README.md", "readme-old.md"]);
        assert!(collisions(&paths).is_empty());
    }

    #[test]
    fn probes_the_file_system() {
        let tmp = crate::testutil::TempDir::new("case-probe");
        // Whatever the answer, the probe leaves nothing behind.
        let _ = ignores_case(tmp.path());
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
    }
}
