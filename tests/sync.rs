//! End-to-end tests of tracking: `soru pull`, `soru status` and three-way pushes, against
//! local bare remotes over `file://`.

mod common;

#[path = "common/bin.rs"]
mod bin;

use std::fs;
use std::path::Path;
use std::process::Command;

use bin::{p, soru, soru_full, soru_in};
use common::{BareRemote, Mirror, TempDir, git, noise, seed, write};

const NOTES: &str = "line 1\nline 2\nline 3\nline 4\nline 5\n";

/// A remote whose `data/reports` folder two people will share, plus unrelated files.
fn shared() -> (BareRemote, Mirror, String) {
    let remote = BareRemote::new();
    let model = noise(2000, 3);
    let big = noise(300_000, 9);
    seed(
        &remote.url,
        "main",
        &[
            ("README.md", b"hi\n"),
            ("docs/big.bin", &big),
            ("data/reports/keep.txt", b"keep\n"),
            ("data/reports/old.txt", b"old\n"),
            ("data/reports/notes.md", NOTES.as_bytes()),
            ("data/reports/model.bin", &model),
        ],
        true,
    );
    let mirror = Mirror::new(&remote.url, true);
    let target = format!("{}@main:data/reports", remote.url);
    (remote, mirror, target)
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn has(files: &[String], path: &str) -> bool {
    files.iter().any(|f| f == path)
}

fn scratch_objects(scratch: &Path) -> String {
    let out = Command::new("git")
        .args([
            "--git-dir",
            p(&scratch.join("repo.git")),
            "cat-file",
            "--batch-all-objects",
            "--batch-check=%(objectname)",
        ])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn pull_downloads_only_the_folder() {
    let (remote, _mirror, target) = shared();
    let tmp = TempDir::new("pull");
    let scratch = tmp.join("scratch");
    let run = soru_full(
        Some(tmp.path()),
        &["pull", &target],
        &[("SORU_SCRATCH_DIR", p(&scratch))],
        &[],
    );
    run.ok();
    assert!(run.stdout.contains("pulled 4 files"), "{}", run.stdout);

    let dir = tmp.join("reports");
    assert_eq!(read(&dir.join("keep.txt")), "keep\n");
    assert_eq!(read(&dir.join("notes.md")), NOTES);
    assert!(read(&dir.join(".soru/config.toml")).contains("path = \"data/reports\""));
    assert!(dir.join(".soru/state.toml").exists());

    let objects = scratch_objects(&scratch);
    for unrelated in ["README.md", "docs/big.bin"] {
        assert!(
            !objects.contains(&remote.blob("main", unrelated)),
            "downloaded {unrelated}"
        );
    }

    let again = soru_in(&dir, &["pull"]);
    again.ok();
    assert!(
        again.stdout.contains("already has everything"),
        "{}",
        again.stdout
    );
    let status = soru_in(&dir, &["status"]);
    status.ok();
    assert!(
        status.stdout.contains("everything is in sync"),
        "{}",
        status.stdout
    );

    let busy = tmp.join("busy");
    write(&busy.join("mine.txt"), "mine\n");
    soru(&["pull", &target, p(&busy)]).exits(2);
}

#[test]
fn two_people_take_turns_and_nobody_loses_work() {
    let (_remote, mirror, target) = shared();
    let tmp = TempDir::new("turns");
    let alice = tmp.join("alice");
    let bob = tmp.join("bob");
    soru(&["pull", &target, p(&alice)]).ok();
    soru(&["pull", &target, p(&bob)]).ok();

    // Bob adds a file. Alice, who never saw it, pushes a change: Bob's file survives.
    write(&bob.join("b.txt"), "from bob\n");
    soru_in(&bob, &["push"]).ok();
    write(&alice.join("keep.txt"), "alice v2\n");
    let run = soru_in(&alice, &["push"]);
    run.ok();
    assert!(
        run.stdout.contains("upstream has 1 change"),
        "{}",
        run.stdout
    );
    let files = mirror.files("main");
    assert!(has(&files, "data/reports/b.txt"), "{files:?}");
    assert_eq!(mirror.show("main", "data/reports/keep.txt"), "alice v2\n");

    // A file Alice knew about and deleted is deleted upstream.
    fs::remove_file(alice.join("old.txt")).unwrap();
    soru_in(&alice, &["push"]).ok();
    let files = mirror.files("main");
    assert!(!has(&files, "data/reports/old.txt"));
    assert!(has(&files, "data/reports/b.txt"));

    // Bob sees what to pull, and pulls it.
    let status = soru_in(&bob, &["status"]);
    status.ok();
    for line in [
        "to pull (2):",
        "M  data/reports/keep.txt",
        "D  data/reports/old.txt",
    ] {
        assert!(
            status.stdout.contains(line),
            "missing {line}:\n{}",
            status.stdout
        );
    }
    soru_in(&bob, &["pull"]).ok();
    assert_eq!(read(&bob.join("keep.txt")), "alice v2\n");
    assert!(!bob.join("old.txt").exists());
    assert!(bob.join("b.txt").exists());

    // Edits to different lines of the same file: push stops, pull --merge combines them.
    write(&alice.join("notes.md"), NOTES.replace("line 1", "ALICE 1"));
    write(&bob.join("notes.md"), NOTES.replace("line 5", "BOB 5"));
    soru_in(&alice, &["push"]).ok();
    let run = soru_in(&bob, &["push"]);
    run.exits(3);
    assert!(
        run.stderr.contains("changed on both sides"),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("soru pull --merge"), "{}", run.stderr);
    soru_in(&bob, &["pull"]).exits(3);
    assert_eq!(
        read(&bob.join("notes.md")),
        NOTES.replace("line 5", "BOB 5")
    );
    let run = soru_in(&bob, &["pull", "--merge"]);
    run.ok();
    assert!(run.stdout.contains("merged notes.md"), "{}", run.stdout);
    let both = NOTES
        .replace("line 1", "ALICE 1")
        .replace("line 5", "BOB 5");
    assert_eq!(read(&bob.join("notes.md")), both);
    soru_in(&bob, &["push"]).ok();
    assert_eq!(mirror.show("main", "data/reports/notes.md"), both);

    // Edits to the same line: markers locally, never pushed, until Bob resolves them.
    soru_in(&alice, &["pull"]).ok();
    write(
        &alice.join("notes.md"),
        both.replace("line 3", "alice three"),
    );
    write(&bob.join("notes.md"), both.replace("line 3", "bob three"));
    soru_in(&alice, &["push"]).ok();
    soru_in(&bob, &["push"]).exits(3);
    soru_in(&bob, &["pull", "--merge"]).exits(3);
    assert!(read(&bob.join("notes.md")).contains("<<<<<<< yours"));
    let run = soru_in(&bob, &["push"]);
    run.exits(3);
    assert!(
        run.stderr.contains("resolve the conflicts"),
        "{}",
        run.stderr
    );
    let resolved = both.replace("line 3", "alice and bob three");
    write(&bob.join("notes.md"), &resolved);
    soru_in(&bob, &["push"]).ok();
    assert_eq!(mirror.show("main", "data/reports/notes.md"), resolved);

    soru_in(&alice, &["pull"]).ok();
    assert_eq!(read(&alice.join("notes.md")), resolved);
    assert!(alice.join("b.txt").exists());
    assert_eq!(mirror.merges("main"), 0);
}

#[test]
fn binary_conflicts_wait_for_a_decision() {
    let (_remote, mirror, target) = shared();
    let tmp = TempDir::new("binary");
    let alice = tmp.join("alice");
    let bob = tmp.join("bob");
    soru(&["pull", &target, p(&alice)]).ok();
    soru(&["pull", &target, p(&bob)]).ok();

    let theirs = noise(2000, 11);
    let mine = noise(2000, 12);
    write(&alice.join("model.bin"), &theirs);
    soru_in(&alice, &["push"]).ok();
    write(&bob.join("model.bin"), &mine);
    soru_in(&bob, &["push"]).exits(3);

    let run = soru_in(&bob, &["pull", "--merge"]);
    run.exits(3);
    assert!(run.stderr.contains(".soru/theirs"), "{}", run.stderr);
    assert_eq!(
        fs::read(bob.join(".soru/theirs/model.bin")).unwrap(),
        theirs
    );
    assert_eq!(fs::read(bob.join("model.bin")).unwrap(), mine);
    soru_in(&bob, &["push"]).exits(3);

    fs::remove_file(bob.join(".soru/theirs/model.bin")).unwrap();
    soru_in(&bob, &["push"]).ok();
    let pushed = mirror.show("main", "data/reports/model.bin");
    assert_eq!(pushed.as_bytes(), String::from_utf8_lossy(&mine).as_bytes());
}

#[test]
fn a_deleted_file_they_changed_comes_back() {
    let (_remote, mirror, target) = shared();
    let tmp = TempDir::new("resurrect");
    let alice = tmp.join("alice");
    let bob = tmp.join("bob");
    soru(&["pull", &target, p(&alice)]).ok();
    soru(&["pull", &target, p(&bob)]).ok();

    write(&alice.join("keep.txt"), "alice keeps it\n");
    soru_in(&alice, &["push"]).ok();
    fs::remove_file(bob.join("keep.txt")).unwrap();
    let run = soru_in(&bob, &["push"]);
    run.exits(3);
    assert!(
        run.stderr.contains("you deleted it, they changed it"),
        "{}",
        run.stderr
    );

    let run = soru_in(&bob, &["pull", "--merge"]);
    run.ok();
    assert!(
        run.stdout.contains("brought back keep.txt"),
        "{}",
        run.stdout
    );
    assert_eq!(read(&bob.join("keep.txt")), "alice keeps it\n");
    let run = soru_in(&bob, &["push"]);
    run.ok();
    assert!(run.stdout.contains("nothing to push"), "{}", run.stdout);
    assert_eq!(
        mirror.show("main", "data/reports/keep.txt"),
        "alice keeps it\n"
    );
}

#[test]
fn soruignore_keeps_files_local_both_ways() {
    let (_remote, mirror, target) = shared();
    let tmp = TempDir::new("soruignore");
    let dir = tmp.join("reports");
    soru(&["pull", &target, p(&dir)]).ok();
    write(&dir.join(".soruignore"), "local.env\n");
    write(&dir.join("local.env"), "SECRET=mine\n");
    soru_in(&dir, &["push"]).ok();
    let files = mirror.files("main");
    assert!(has(&files, "data/reports/.soruignore"));
    assert!(!has(&files, "data/reports/local.env"));

    mirror.commit_on("main", "data/reports/local.env", "SECRET=theirs\n");
    soru_in(&dir, &["pull"]).ok();
    assert_eq!(read(&dir.join("local.env")), "SECRET=mine\n");
    let status = soru_in(&dir, &["status"]);
    assert!(
        status.stdout.contains("everything is in sync"),
        "{}",
        status.stdout
    );

    write(&dir.join("keep.txt"), "changed\n");
    soru_in(&dir, &["push"]).ok();
    assert_eq!(
        mirror.show("main", "data/reports/local.env"),
        "SECRET=theirs\n"
    );
}

#[test]
fn pushes_record_state_but_dry_runs_and_one_offs_dont() {
    let (remote, _mirror, target) = shared();
    let tmp = TempDir::new("record");
    let out = tmp.join("out");
    write(&out.join("x.txt"), "x\n");
    let new_target = format!("{}@main:published", remote.url);

    soru(&["push", "--dry-run", p(&out), &new_target]).ok();
    assert!(!out.join(".soru").exists(), "a dry run wrote state");

    soru(&["push", p(&out), &new_target]).ok();
    assert!(read(&out.join(".soru/config.toml")).contains("path = \"published\""));
    assert_eq!(read(&out.join(".soru/.gitignore")), "*\n");

    let elsewhere = format!("{}@main:copy", remote.url);
    let run = soru(&["push", p(&out), &elsewhere]);
    run.ok();
    assert!(
        run.stderr.contains("without changing that"),
        "{}",
        run.stderr
    );
    assert!(read(&out.join(".soru/config.toml")).contains("path = \"published\""));

    let run = soru_in(&out, &["status"]);
    run.ok();
    assert!(
        run.stdout.contains("tracks main:published"),
        "{}",
        run.stdout
    );

    soru(&["pull", &target, p(&out)]).exits(2);
    let lonely = tmp.join("lonely");
    write(&lonely.join("y.txt"), "y\n");
    soru_in(&lonely, &["status"]).exits(2);
}

#[test]
fn a_newer_state_version_is_refused() {
    let (_remote, _mirror, target) = shared();
    let tmp = TempDir::new("version");
    let dir = tmp.join("reports");
    soru(&["pull", &target, p(&dir)]).ok();
    let state = dir.join(".soru/state.toml");
    fs::write(&state, read(&state).replace("version = 1", "version = 99")).unwrap();
    let run = soru_in(&dir, &["push"]);
    run.exits(1);
    assert!(run.stderr.contains("version 99"), "{}", run.stderr);
}

#[cfg(unix)]
#[test]
fn pull_keeps_the_executable_bit_and_symlinks() {
    use std::os::unix::fs::PermissionsExt;
    let remote = BareRemote::new();
    let seed_dir = TempDir::new("seed-modes");
    let s = seed_dir.path();
    git(s, &["init", "-q"], true);
    write(&s.join("tools/run.sh"), "#!/bin/sh\necho hi\n");
    fs::set_permissions(s.join("tools/run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("run.sh", s.join("tools/latest")).unwrap();
    git(s, &["add", "-A"], true);
    git(s, &["commit", "-q", "-m", "tools"], true);
    git(
        s,
        &["push", "-q", &remote.url, "HEAD:refs/heads/main"],
        true,
    );

    let tmp = TempDir::new("modes");
    let dir = tmp.join("tools");
    soru(&["pull", &format!("{}@main:tools", remote.url), p(&dir)]).ok();
    let mode = fs::metadata(dir.join("run.sh"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o111, 0o111, "lost the executable bit: {mode:o}");
    assert_eq!(
        fs::read_link(dir.join("latest")).unwrap(),
        Path::new("run.sh")
    );
    let status = soru_in(&dir, &["status"]);
    assert!(
        status.stdout.contains("everything is in sync"),
        "{}",
        status.stdout
    );
}

/// A relative path as the remote is taken from where soru runs (git runs in a scratch
/// repository, so it once looked there), and saved absolute: the folder works from anywhere.
#[test]
fn a_relative_path_is_the_remote() {
    let (remote, mirror, _) = shared();
    let parent = remote.dir.parent().unwrap();
    let work = TempDir::new("relative");
    write(&work.join("reports/new.txt"), "new\n");
    let reports = work.join("reports");
    soru_in(
        parent,
        &["push", p(&reports), "./remote.git@main:data/fresh"],
    )
    .ok();
    assert_eq!(mirror.show("main", "data/fresh/new.txt"), "new\n");
    assert_eq!(mirror.show("main", "data/reports/keep.txt"), "keep\n");

    let config = read(&reports.join(".soru/config.toml"));
    let saved = config
        .lines()
        .find_map(|l| l.strip_prefix("remote = \""))
        .and_then(|l| l.strip_suffix('"'))
        .expect("a saved remote");
    assert!(Path::new(saved).is_absolute(), "{config}");
    assert_eq!(
        fs::canonicalize(saved).unwrap(),
        fs::canonicalize(&remote.dir).unwrap()
    );

    let status = soru_in(work.path(), &["status", "reports"]);
    status.ok();
    assert!(status.stdout.contains("in sync"), "{}", status.all());

    soru_in(
        parent,
        &[
            "pull",
            "./remote.git@main:data/fresh",
            p(&work.join("copy")),
        ],
    )
    .ok();
    assert_eq!(read(&work.join("copy/new.txt")), "new\n");
}
