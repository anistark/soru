//! The three-way decision: for every file, compare what's here (local), what the folder last
//! synced with (base) and what's upstream now, and decide what a push or a pull does.
//!
//! | local vs base | upstream vs base         | push           | pull             |
//! |---------------|--------------------------|----------------|------------------|
//! | same          | same                     | nothing        | nothing          |
//! | changed       | same                     | send local     | keep local       |
//! | same          | changed                  | keep upstream  | take upstream    |
//! | changed       | changed, local == upst.  | nothing        | nothing          |
//! | changed       | changed, local != upst.  | conflict       | conflict         |
//!
//! "Absent" is a value, so additions and deletions follow the same table.

use std::collections::BTreeSet;

use crate::engine::{Change, ChangeKind, Entry, Files, Kind, Update};

/// A file changed on both sides, differently.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub path: String,
    pub local: Option<Entry>,
    pub base: Option<Entry>,
    pub upstream: Option<Entry>,
}

impl Conflict {
    /// How the two sides changed it, for messages.
    pub fn describe(&self) -> &'static str {
        match (&self.local, &self.upstream) {
            (None, _) => "you deleted it, they changed it",
            (_, None) => "you changed it, they deleted it",
            _ if self.base.is_none() => "added on both sides, differently",
            _ => "changed on both sides",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decision {
    /// Local changes that upstream doesn't have: a push sends them.
    pub send: Vec<Update>,
    /// Upstream changes the folder doesn't have: a pull takes them.
    pub take: Vec<Update>,
    /// Paths changed on both sides to the same result.
    pub same: Vec<String>,
    pub conflicts: Vec<Conflict>,
}

impl Decision {
    /// What a push changes upstream, relative to upstream.
    pub fn send_changes(&self, upstream: &Files) -> Vec<Change> {
        changes(&self.send, upstream)
    }

    /// What a pull changes in the folder, relative to the folder.
    pub fn take_changes(&self, local: &Files) -> Vec<Change> {
        changes(&self.take, local)
    }
}

fn changes(updates: &[Update], against: &Files) -> Vec<Change> {
    updates
        .iter()
        .map(|(path, entry)| Change {
            kind: match (against.contains_key(path), entry) {
                (false, _) => ChangeKind::Added,
                (true, None) => ChangeKind::Deleted,
                (true, Some(_)) => ChangeKind::Modified,
            },
            path: path.clone(),
        })
        .collect()
}

/// Paths that are submodules (gitlinks) on any side. soru never checks them out, so they're
/// left exactly as upstream has them: skip them in [`decide`].
pub fn submodules(sides: &[&Files]) -> BTreeSet<String> {
    sides
        .iter()
        .flat_map(|files| files.iter())
        .filter(|(_, e)| e.kind == Kind::Commit)
        .map(|(p, _)| p.clone())
        .collect()
}

/// Decide every path in `local`, `base` and `upstream`. With `overlay`, a local deletion counts
/// as no change. Paths for which `skip` is true (`.soruignore`) aren't considered at all.
pub fn decide(
    local: &Files,
    base: &Files,
    upstream: &Files,
    overlay: bool,
    skip: &dyn Fn(&str) -> bool,
) -> Decision {
    let paths: BTreeSet<&String> = local
        .keys()
        .chain(base.keys())
        .chain(upstream.keys())
        .collect();
    let mut decision = Decision::default();
    for path in paths {
        if skip(path) {
            continue;
        }
        let b = base.get(path);
        let mut l = local.get(path);
        let u = upstream.get(path);
        if overlay && l.is_none() {
            l = b;
        }
        let local_changed = l != b;
        let upstream_changed = u != b;
        match (local_changed, upstream_changed) {
            (false, false) => {}
            (true, false) => decision.send.push((path.clone(), l.cloned())),
            (false, true) => decision.take.push((path.clone(), u.cloned())),
            (true, true) if l == u => decision.same.push(path.clone()),
            (true, true) => decision.conflicts.push(Conflict {
                path: path.clone(),
                local: l.cloned(),
                base: b.cloned(),
                upstream: u.cloned(),
            }),
        }
    }
    decision
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Oid;

    fn files(list: &[(&str, &str)]) -> Files {
        list.iter()
            .map(|(p, oid)| (p.to_string(), Entry::from_mode("100644", Oid::new(*oid))))
            .collect()
    }

    fn entry(oid: &str) -> Option<Entry> {
        Some(Entry::from_mode("100644", Oid::new(oid)))
    }

    fn none(_: &str) -> bool {
        false
    }

    #[test]
    fn the_whole_table() {
        let base = files(&[
            ("same.txt", "1"),
            ("mine.txt", "1"),
            ("theirs.txt", "1"),
            ("both-same.txt", "1"),
            ("both-diff.txt", "1"),
            ("i-deleted.txt", "1"),
            ("they-deleted.txt", "1"),
            ("i-del-they-mod.txt", "1"),
            ("i-mod-they-del.txt", "1"),
        ]);
        let local = files(&[
            ("same.txt", "1"),
            ("mine.txt", "2"),
            ("theirs.txt", "1"),
            ("both-same.txt", "2"),
            ("both-diff.txt", "2"),
            ("they-deleted.txt", "1"),
            ("i-mod-they-del.txt", "2"),
            ("i-added.txt", "9"),
            ("both-added.txt", "7"),
        ]);
        let upstream = files(&[
            ("same.txt", "1"),
            ("mine.txt", "1"),
            ("theirs.txt", "3"),
            ("both-same.txt", "2"),
            ("both-diff.txt", "3"),
            ("i-deleted.txt", "1"),
            ("i-del-they-mod.txt", "3"),
            ("they-added.txt", "8"),
            ("both-added.txt", "6"),
        ]);
        let d = decide(&local, &base, &upstream, false, &none);
        assert_eq!(
            d.send,
            vec![
                ("i-added.txt".to_string(), entry("9")),
                ("i-deleted.txt".to_string(), None),
                ("mine.txt".to_string(), entry("2")),
            ]
        );
        assert_eq!(
            d.take,
            vec![
                ("theirs.txt".to_string(), entry("3")),
                ("they-added.txt".to_string(), entry("8")),
                ("they-deleted.txt".to_string(), None),
            ]
        );
        assert_eq!(d.same, vec!["both-same.txt".to_string()]);
        let conflicts: Vec<(&str, &str)> = d
            .conflicts
            .iter()
            .map(|c| (c.path.as_str(), c.describe()))
            .collect();
        assert_eq!(
            conflicts,
            vec![
                ("both-added.txt", "added on both sides, differently"),
                ("both-diff.txt", "changed on both sides"),
                ("i-del-they-mod.txt", "you deleted it, they changed it"),
                ("i-mod-they-del.txt", "you changed it, they deleted it"),
            ]
        );
    }

    #[test]
    fn overlay_never_sends_deletions() {
        let base = files(&[("a", "1"), ("b", "1")]);
        let local = files(&[("a", "2")]);
        let upstream = base.clone();
        let d = decide(&local, &base, &upstream, true, &none);
        assert_eq!(d.send, vec![("a".to_string(), entry("2"))]);
        assert!(d.take.is_empty() && d.conflicts.is_empty());
    }

    #[test]
    fn a_mode_change_is_a_change() {
        let base = files(&[("run.sh", "1")]);
        let mut local = base.clone();
        local.insert("run.sh".into(), Entry::from_mode("100755", Oid::new("1")));
        let d = decide(&local, &base, &base, false, &none);
        assert_eq!(d.send.len(), 1);
    }

    #[test]
    fn skipped_paths_are_invisible() {
        let base = files(&[]);
        let local = files(&[("secret.env", "1")]);
        let upstream = files(&[("secret.env", "2")]);
        let d = decide(&local, &base, &upstream, false, &|p| p == "secret.env");
        assert_eq!(d, Decision::default());
    }

    #[test]
    fn change_kinds_are_relative_to_the_other_side() {
        let upstream = files(&[("kept", "1"), ("gone", "1")]);
        let d = Decision {
            send: vec![
                ("new".into(), entry("2")),
                ("kept".into(), entry("3")),
                ("gone".into(), None),
            ],
            ..Decision::default()
        };
        let kinds: Vec<char> = d
            .send_changes(&upstream)
            .iter()
            .map(|c| c.kind.letter())
            .collect();
        assert_eq!(kinds, ['A', 'M', 'D']);
    }
}

/// Properties of [`decide`], checked on many random folders, bases and upstreams.
#[cfg(test)]
mod props {
    use super::*;
    use crate::engine::Oid;
    use proptest::prelude::*;

    const PATHS: [&str; 6] = ["a", "b", "c/d", "c/e", "f/g/h", "i"];

    /// A side: each path absent, or holding one of three contents.
    fn side() -> impl Strategy<Value = Files> {
        proptest::collection::vec(proptest::option::of(0..3u8), PATHS.len()).prop_map(|slots| {
            PATHS
                .iter()
                .zip(slots)
                .filter_map(|(path, slot)| {
                    let oid = Oid::new(format!("{:040}", slot?));
                    Some((path.to_string(), Entry::from_mode("100644", oid)))
                })
                .collect()
        })
    }

    /// `files` after `updates` (a push's sends, or a pull's takes).
    fn apply(files: &Files, updates: &[Update]) -> Files {
        let mut out = files.clone();
        for (path, entry) in updates {
            match entry {
                Some(e) => out.insert(path.clone(), e.clone()),
                None => out.remove(path),
            };
        }
        out
    }

    proptest! {
        /// Every path is decided once at most, and a skipped path not at all.
        #[test]
        fn each_path_is_decided_once(l in side(), b in side(), u in side(), overlay: bool, skipped in 0..PATHS.len()) {
            let skip = |p: &str| p == PATHS[skipped];
            let d = decide(&l, &b, &u, overlay, &skip);
            let mut seen: Vec<&String> = d.send.iter().map(|(p, _)| p)
                .chain(d.take.iter().map(|(p, _)| p))
                .chain(d.same.iter())
                .chain(d.conflicts.iter().map(|c| &c.path))
                .collect();
            let count = seen.len();
            seen.sort();
            seen.dedup();
            prop_assert_eq!(seen.len(), count);
            prop_assert!(seen.iter().all(|p| !skip(p)));
        }

        /// The promise: a push never sends over a change upstream made, and a pull never
        /// writes over a change the folder made.
        #[test]
        fn nothing_is_overwritten(l in side(), b in side(), u in side(), overlay: bool) {
            let d = decide(&l, &b, &u, overlay, &|_| false);
            for (path, _) in &d.send {
                prop_assert_eq!(u.get(path), b.get(path), "sent over an upstream change at {}", path);
            }
            for (path, _) in &d.take {
                let local = l.get(path).or(if overlay { b.get(path) } else { None });
                prop_assert_eq!(local, b.get(path), "took over a local change at {}", path);
            }
        }

        /// Without conflicts, a push then a pull leave both sides the same, and nothing left
        /// to do.
        #[test]
        fn a_sync_converges(l in side(), b in side(), u in side()) {
            // Set the paths in conflict aside: what's left has none.
            let conflicts: BTreeSet<String> = decide(&l, &b, &u, false, &|_| false)
                .conflicts
                .into_iter()
                .map(|c| c.path)
                .collect();
            let without = |files: &Files| -> Files {
                files
                    .iter()
                    .filter(|(p, _)| !conflicts.contains(*p))
                    .map(|(p, e)| (p.clone(), e.clone()))
                    .collect()
            };
            let (l, b, u) = (without(&l), without(&b), without(&u));
            let d = decide(&l, &b, &u, false, &|_| false);
            prop_assert!(d.conflicts.is_empty());
            let upstream = apply(&u, &d.send);
            let local = apply(&l, &d.take);
            prop_assert_eq!(&local, &upstream);
            let again = decide(&local, &upstream, &upstream, false, &|_| false);
            prop_assert_eq!(again, Decision::default());
        }

        /// The two sides are treated alike: what one would send, the other would take.
        #[test]
        fn the_sides_mirror_each_other(l in side(), b in side(), u in side()) {
            let ours = decide(&l, &b, &u, false, &|_| false);
            let theirs = decide(&u, &b, &l, false, &|_| false);
            prop_assert_eq!(&ours.send, &theirs.take);
            prop_assert_eq!(&ours.take, &theirs.send);
            prop_assert_eq!(&ours.same, &theirs.same);
            prop_assert_eq!(ours.conflicts.len(), theirs.conflicts.len());
        }

        /// In overlay mode a push never deletes: every send carries a file.
        #[test]
        fn overlay_never_deletes(l in side(), b in side(), u in side()) {
            let d = decide(&l, &b, &u, true, &|_| false);
            prop_assert!(d.send.iter().all(|(_, entry)| entry.is_some()));
        }
    }
}
