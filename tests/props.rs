//! Grafting, as a property: whatever the repository holds, whatever the folder holds and
//! wherever it goes, a push changes the path and nothing else. Checked with real pushes
//! against local bare remotes on a handful of random cases per run (`PROPTEST_CASES` for
//! more), with names chosen to trip up anything that treats a path as a pattern.

mod common;

use std::collections::BTreeMap;

use proptest::prelude::*;
use proptest::test_runner::Config;

#[path = "common/bin.rs"]
mod bin;

use bin::{p, soru};
use common::{BareRemote, Mirror, TempDir, git, seed, write};

/// One part of a path: mostly short and plain, sometimes awkward.
fn part() -> impl Strategy<Value = String> {
    prop_oneof![
        6 => "[a-z]{1,3}",
        1 => Just("sp ace".to_string()),
        1 => Just("st*r".to_string()),
        1 => Just("br[a-z]".to_string()),
        1 => Just("ünï".to_string()),
        1 => Just("-dash".to_string()),
        1 => Just("#hash".to_string()),
    ]
}

fn path() -> impl Strategy<Value = String> {
    proptest::collection::vec(part(), 1..4).prop_map(|parts| parts.join("/"))
}

/// Files by path, where no file's path runs through another file.
fn files(max: usize) -> impl Strategy<Value = BTreeMap<String, String>> {
    proptest::collection::btree_map(path(), "[a-z \n]{0,30}", 1..max).prop_map(|files| {
        let paths: Vec<String> = files.keys().cloned().collect();
        files
            .into_iter()
            .filter(|(path, _)| {
                !paths
                    .iter()
                    .any(|other| path.starts_with(&format!("{other}/")))
            })
            .collect()
    })
}

/// `git ls-tree -r` of a branch: path to "mode oid".
fn listing(remote: &BareRemote, branch: &str) -> BTreeMap<String, String> {
    git(&remote.dir, &["ls-tree", "-r", "-z", branch], true)
        .split('\0')
        .filter_map(|line| line.split_once('\t'))
        .map(|(entry, path)| (path.to_string(), entry.to_string()))
        .collect()
}

proptest! {
    #![proptest_config(Config { cases: 12, failure_persistence: None, ..Config::default() })]

    #[test]
    fn a_push_changes_the_path_and_nothing_else(
        repository in files(8),
        folder in files(5),
        at in path(),
    ) {
        let remote = BareRemote::new();
        let seeded: Vec<(&str, &[u8])> = repository.iter().map(|(p, c)| (p.as_str(), c.as_bytes())).collect();
        seed(&remote.url, "main", &seeded, true);
        let mirror = Mirror::new(&remote.url, true);
        let (before, tip) = (listing(&remote, "main"), mirror.tip("main"));

        let local = TempDir::new("prop");
        for (path, contents) in &folder {
            write(&local.join(path), contents);
        }
        let push = soru(&["push", "-y", p(local.path()), &format!("{}@main:{at}", remote.url)]);
        let after = listing(&remote, "main");

        if push.code != 0 {
            // Refused (the path runs through a file, say): then nothing changed at all.
            prop_assert_eq!(&after, &before, "a failed push changed the branch: {}", push.all());
            return Ok(());
        }
        let inside = |path: &str| path == at || path.starts_with(&format!("{at}/"));
        let outside = |list: &BTreeMap<String, String>| -> BTreeMap<String, String> {
            list.iter().filter(|(p, _)| !inside(p)).map(|(p, e)| (p.clone(), e.clone())).collect()
        };
        prop_assert_eq!(outside(&after), outside(&before), "something outside {} changed", at);

        // Inside, the path is exactly the folder.
        let pushed: Vec<&String> = after.keys().filter(|p| inside(p)).collect();
        let expected: Vec<String> = folder.keys().map(|p| format!("{at}/{p}")).collect();
        prop_assert_eq!(pushed, expected.iter().collect::<Vec<_>>());
        for (path, contents) in &folder {
            prop_assert_eq!(&mirror.show("main", &format!("{at}/{path}")), contents);
        }

        // One commit on top of what was there (or none, if the path already held the folder).
        let now = mirror.tip("main");
        if now != tip {
            prop_assert_eq!(mirror.parent("main"), tip);
        } else {
            prop_assert_eq!(&after, &before);
        }
    }
}
