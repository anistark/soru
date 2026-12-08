//! `--json`: one JSON object on stdout per command, with a stable error code on failure.
//! Runs on whichever engine `SORU_ENGINE` names.

mod common;

#[path = "common/bin.rs"]
mod bin;

use bin::{p, soru, soru_in};
use common::{BareRemote, Mirror, TempDir, seed, write};
use serde_json::Value;

fn json(run: &bin::Run) -> Value {
    let line = run.stdout.trim();
    assert_eq!(line.lines().count(), 1, "one line of JSON: {}", run.stdout);
    serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {}", run.stdout))
}

#[test]
fn push_reports_as_json() {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("site/old.html", b"old\n")], true);
    let local = TempDir::new("json-push");
    write(&local.join("index.html"), "new\n");
    let target = format!("{}@main:site", remote.url);

    let dry = soru(&["--json", "push", "--dry-run", p(local.path()), &target]);
    dry.ok();
    let v = json(&dry);
    assert_eq!(v["ok"], true);
    assert_eq!(v["command"], "push");
    assert_eq!(v["status"], "dry-run");
    let kinds: Vec<(&str, &str)> = v["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["kind"].as_str().unwrap(), c["path"].as_str().unwrap()))
        .collect();
    assert_eq!(kinds, [("added", "index.html"), ("deleted", "old.html")]);

    let push = soru(&["--json", "push", p(local.path()), &target]);
    push.ok();
    let v = json(&push);
    assert_eq!(v["status"], "pushed");
    assert_eq!(v["commit"], Mirror::new(&remote.url, true).tip("main"));
    assert!(
        push.stderr.contains("fetching main"),
        "progress stays on stderr"
    );

    let again = json(&soru(&["--json", "push", p(local.path())]));
    assert_eq!(again["status"], "up-to-date");
}

#[test]
fn failures_carry_a_code() {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("site/a.html", b"a\n")], true);
    let local = TempDir::new("json-fail");
    write(&local.join("a.html"), "b\n");
    let target = format!("{}@main:site", remote.url);

    let check = |run: bin::Run, code: &str, exit: i32| {
        assert_eq!(run.code, exit, "{}", run.all());
        let v = json(&run);
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"]["code"], code, "{v}");
        assert_eq!(v["error"]["exit"], exit);
        assert!(
            v["error"]["message"]
                .as_str()
                .is_some_and(|m| !m.is_empty())
        );
    };
    check(
        soru(&["--json", "push", "--mode", "add", p(local.path()), &target]),
        "path-exists",
        3,
    );
    check(soru(&["--json", "status", p(local.path())]), "no-target", 2);
    check(
        soru(&["--json", "push", p(local.path()), "owner/repo:"]),
        "invalid-target",
        2,
    );
    check(soru(&["--json", "push", "--no-such-flag"]), "usage", 2);
    check(
        soru(&[
            "--json",
            "pull",
            &format!("{}@main:nowhere", remote.url),
            p(&local.join("x")),
        ]),
        "missing-path",
        1,
    );

    // many deletions with no confirmation: --json never asks
    let names: Vec<String> = (0..12).map(|i| format!("big/f{i}.txt")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x\n"[..])).collect();
    seed(&remote.url, "many", &files, true);
    check(
        soru(&[
            "--json",
            "push",
            p(local.path()),
            &format!("{}@many:big", remote.url),
        ]),
        "delete-refused",
        1,
    );
}

#[test]
fn pull_and_status_as_json() {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("notes/a.txt", b"one\n")], true);
    let into = TempDir::new("json-pull");
    let dir = into.join("notes");
    let pull = soru(&[
        "--json",
        "pull",
        &format!("{}@main:notes", remote.url),
        p(&dir),
    ]);
    pull.ok();
    let v = json(&pull);
    assert_eq!(v["command"], "pull");
    assert_eq!(v["fresh"], true);
    assert_eq!(v["changes"][0]["path"], "a.txt");

    let status = json(&soru_in(&dir, &["--json", "status"]));
    assert_eq!(status["ok"], true);
    assert_eq!(status["to_push"], Value::Array(vec![]));

    // both sides change a.txt: the pull leaves it alone, exits 3, and says why
    Mirror::new(&remote.url, true).commit_on("main", "notes/a.txt", "theirs\n");
    write(&dir.join("a.txt"), "mine\n");
    let pull = soru_in(&dir, &["--json", "pull"]);
    assert_eq!(pull.code, 3, "{}", pull.all());
    let v = json(&pull);
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["code"], "unmerged");
    assert_eq!(v["unmerged"][0]["path"], "a.txt");
}
