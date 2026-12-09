//! Names soru never writes, pushes or deletes, whatever a repository or a folder holds.
//!
//! A repository is data from someone else, and a tree in it can name anything: `.git/config`
//! (git would run what it says the next time someone used git in that folder), `..` (a way
//! out of the folder), or `.soru/` (soru's own record of the folder). Git refuses the first
//! two when it checks a tree out. soru checks trees out itself, so it has to refuse them too.
//! Such paths are left alone on every side, like names that differ only in case.

use std::collections::BTreeSet;

/// Why `path` (relative to the folder, `/` between parts) can't be trusted, if it can't.
pub fn danger(path: &str) -> Option<&'static str> {
    for (i, part) in path.split('/').enumerate() {
        if part.is_empty() || part == "." || part == ".." {
            return Some("it would leave the folder");
        }
        let name = folded(part);
        if name == ".git" || name == "git~1" {
            return Some("it's inside a .git folder, which git would act on");
        }
        if i == 0 && name == ".soru" {
            return Some("it's inside .soru, soru's own record of the folder");
        }
    }
    None
}

/// Whether git itself refuses to put `path` in its index (and so can't build a tree with it).
/// `.soru/…` is dangerous to soru, but an ordinary name to git.
pub fn refused_by_git(path: &str) -> bool {
    danger(path).is_some_and(|why| !why.contains(".soru"))
}

/// The paths among `paths` that [`danger`] warns about.
pub fn dangerous<'a>(paths: impl IntoIterator<Item = &'a String>) -> BTreeSet<String> {
    paths
        .into_iter()
        .filter(|p| danger(p).is_some())
        .cloned()
        .collect()
}

/// A name as the file systems that blur names would see it, so that every spelling of
/// `.git` is caught, as git catches them (`core.protectHFS`, `core.protectNTFS`):
/// lower case, without the characters HFS+ ignores, without the trailing dots and spaces and
/// the `:stream` suffix NTFS drops. (`git~1` is NTFS's short name for `.git`.)
fn folded(name: &str) -> String {
    let visible: String = name
        .chars()
        .filter(|c| !is_ignored_by_hfs(*c))
        .flat_map(char::to_lowercase)
        .collect();
    let stem = visible.split(':').next().unwrap_or_default();
    stem.trim_end_matches(['.', ' ']).to_string()
}

/// The code points HFS+ drops from names before comparing them (the list git uses).
fn is_ignored_by_hfs(c: char) -> bool {
    matches!(
        c,
        '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_names_are_fine() {
        for path in [
            "a.md",
            "docs/guide.md",
            ".github/workflows/ci.yml",
            ".gitignore",
            ".gitattributes",
            "git/config",
            "sub/.soru/x",
            ".sorue/x",
            "...",
            "a..b/c",
        ] {
            assert_eq!(danger(path), None, "{path}");
        }
    }

    #[test]
    fn every_spelling_of_dot_git_is_caught() {
        for path in [
            ".git/config",
            ".GIT/config",
            ".Git/hooks/pre-commit",
            "sub/dir/.git/config",
            ".git",
            ".git./config",
            ".git /config",
            ".g\u{200c}it/config",
            ".git\u{feff}/config",
            ".git::$INDEX_ALLOCATION/config",
            "GIT~1/config",
        ] {
            assert!(
                danger(path).is_some_and(|why| why.contains(".git")),
                "{path}"
            );
        }
    }

    #[test]
    fn ways_out_of_the_folder_are_caught() {
        for path in [
            "../x",
            "a/../../x",
            "a//b",
            "./a",
            "a/./b",
            "/etc/passwd",
            "",
        ] {
            assert!(
                danger(path).is_some_and(|why| why.contains("leave")),
                "{path:?}"
            );
        }
    }

    #[test]
    fn sorus_own_folder_is_caught_at_the_top_only() {
        assert!(danger(".soru/config.toml").is_some());
        assert!(danger(".SORU/state.toml").is_some());
        assert_eq!(danger("docs/.soru/notes.md"), None);
    }

    #[test]
    fn picks_the_dangerous_ones() {
        let paths = ["ok.md", ".git/config", "a/b.md", ".soru/planted"].map(String::from);
        let found = dangerous(&paths);
        assert_eq!(
            found.into_iter().collect::<Vec<_>>(),
            [".git/config", ".soru/planted"]
        );
    }
}
