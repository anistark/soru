//! v0.5 repo fidelity: what soru pushes is what a careful clone, edit and commit would have
//! produced. Submodules, file/folder swaps, symlinks, `.gitattributes` and Git LFS. Runs on
//! whichever engine `SORU_ENGINE` names (`just check` runs both).

mod common;

#[path = "common/bin.rs"]
mod bin;
#[path = "common/http.rs"]
mod http;

use std::fs;
use std::path::Path;
use std::process::Command;

use bin::{p, soru, soru_full, soru_in};
use common::{BareRemote, Mirror, TempDir, git, noise, seed, url, write};

const SUB: &str = "1111111111111111111111111111111111111111";

#[test]
fn replace_keeps_upstream_submodules() {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("app/a.txt", b"a\n")], true);
    let mirror = Mirror::new(&remote.url, true);
    mirror.add_submodule("main", "app/vendor/lib", SUB);
    let local = TempDir::new("subs");
    write(&local.join("a.txt"), "changed\n");
    let target = format!("{}@main:app", remote.url);

    let dry = soru(&["push", "--dry-run", p(local.path()), &target]);
    dry.ok();
    assert!(!dry.all().contains("lib"), "{}", dry.all());
    let status = soru(&["status", p(local.path())]);
    assert_eq!(status.code, 2, "untracked folder without a target");

    soru(&["push", p(local.path()), &target]).ok();
    assert_eq!(mirror.show("main", "app/a.txt"), "changed\n");
    assert_eq!(mirror.entry("main", "app/vendor/lib"), "160000 commit");
    assert_eq!(mirror.oid("main", "app/vendor/lib"), SUB);
}

#[test]
fn a_tracked_folder_leaves_submodules_alone() {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("app/a.txt", b"a\n")], true);
    let mirror = Mirror::new(&remote.url, true);
    mirror.add_submodule("main", "app/lib", SUB);
    let into = TempDir::new("subs-tracked");
    let dir = into.join("app");
    soru(&["pull", &format!("{}@main:app", remote.url), p(&dir)]).ok();
    assert!(!dir.join("lib").exists());

    let status = soru_in(&dir, &["status"]);
    status.ok();
    assert!(
        status.all().contains("everything is in sync"),
        "{}",
        status.all()
    );

    write(&dir.join("a.txt"), "mine\n");
    let push = soru_in(&dir, &["push"]);
    push.ok();
    assert!(!push.all().contains("you don't have yet"), "{}", push.all());
    assert_eq!(mirror.oid("main", "app/lib"), SUB);
    assert_eq!(mirror.show("main", "app/a.txt"), "mine\n");
}

#[test]
fn a_file_becomes_a_folder_and_back() {
    let remote = BareRemote::new();
    seed(
        &remote.url,
        "main",
        &[("app/x", b"file\n"), ("app/k.txt", b"k\n")],
        true,
    );
    let mirror = Mirror::new(&remote.url, true);
    let into = TempDir::new("swap");
    let dir = into.join("app");
    soru(&["pull", &format!("{}@main:app", remote.url), p(&dir)]).ok();

    fs::remove_file(dir.join("x")).unwrap();
    write(&dir.join("x/inner.txt"), "inner\n");
    soru_in(&dir, &["push"]).ok();
    assert_eq!(mirror.entry("main", "app/x"), "040000 tree");
    assert_eq!(mirror.show("main", "app/x/inner.txt"), "inner\n");

    fs::remove_dir_all(dir.join("x")).unwrap();
    write(&dir.join("x"), "file again\n");
    soru_in(&dir, &["push"]).ok();
    assert_eq!(mirror.entry("main", "app/x"), "100644 blob");
    assert_eq!(mirror.show("main", "app/x"), "file again\n");

    // and someone else swaps it upstream: a pull follows
    let other = TempDir::new("swap-other");
    let theirs = other.join("app");
    soru(&["pull", &format!("{}@main:app", remote.url), p(&theirs)]).ok();
    fs::remove_file(theirs.join("x")).unwrap();
    write(&theirs.join("x/deep/y.txt"), "y\n");
    soru_in(&theirs, &["push"]).ok();
    soru_in(&dir, &["pull"]).ok();
    assert_eq!(fs::read_to_string(dir.join("x/deep/y.txt")).unwrap(), "y\n");
}

#[cfg(unix)]
#[test]
fn pull_never_writes_through_a_symlink() {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("app/docs/a.txt", b"a\n")], true);
    let mirror = Mirror::new(&remote.url, true);
    let into = TempDir::new("escape");
    let dir = into.join("app");
    soru(&["pull", &format!("{}@main:app", remote.url), p(&dir)]).ok();

    // the local docs/ becomes a link to somewhere else, then upstream adds docs/new.txt
    let outside = TempDir::new("escape-outside");
    fs::remove_dir_all(dir.join("docs")).unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.join("docs")).unwrap();
    mirror.commit_on("main", "app/docs/new.txt", "new\n");

    let pull = soru_in(&dir, &["pull"]);
    pull.exits(1);
    assert!(pull.all().contains("docs in"), "{}", pull.all());
    assert!(pull.all().contains("is a symbolic link"), "{}", pull.all());
    assert!(
        !outside.join("new.txt").exists(),
        "nothing written outside the folder"
    );
}

#[cfg(unix)]
#[test]
fn push_records_a_symlink_to_a_folder_outside_as_a_link() {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("README.md", b"hi\n")], true);
    let outside = TempDir::new("link-target");
    write(&outside.join("secret.txt"), "never pushed\n");
    let local = TempDir::new("link-folder");
    write(&local.join("a.txt"), "a\n");
    std::os::unix::fs::symlink(outside.path(), local.join("elsewhere")).unwrap();
    soru(&["push", p(local.path()), &format!("{}@main:app", remote.url)]).ok();
    let mirror = Mirror::new(&remote.url, true);
    assert_eq!(mirror.entry("main", "app/elsewhere"), "120000 blob");
    assert!(!mirror.files("main").iter().any(|f| f.contains("secret")));
}

#[test]
fn sha256_repositories_are_refused_clearly() {
    let tmp = TempDir::new("sha256");
    git(
        tmp.path(),
        &["init", "-q", "--bare", "--object-format=sha256", "r.git"],
        true,
    );
    let bare = tmp.join("r.git");
    git(&bare, &["config", "uploadpack.allowFilter", "true"], true);
    git(
        tmp.path(),
        &["init", "-q", "--object-format=sha256", "seed"],
        true,
    );
    write(&tmp.join("seed/a.txt"), "a\n");
    git(&tmp.join("seed"), &["add", "."], true);
    git(&tmp.join("seed"), &["commit", "-q", "-m", "seed"], true);
    git(
        &tmp.join("seed"),
        &["push", "-q", &url(&bare), "HEAD:refs/heads/main"],
        true,
    );

    let local = TempDir::new("sha256-local");
    write(&local.join("b.txt"), "b\n");
    let run = soru(&["push", p(local.path()), &format!("{}@main:app", url(&bare))]);
    run.exits(1);
    assert!(run.all().contains("SHA-256 repository"), "{}", run.all());
}

/// Copy `from` into `to` (files, the executable bit and symlinks), like a person would.
fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type().unwrap();
        if entry.file_name() == ".soru" {
            continue;
        } else if kind.is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(fs::read_link(&src).unwrap(), &dst).unwrap();
        } else if kind.is_dir() {
            copy_folder(&src, &dst);
        } else {
            fs::copy(&src, &dst).unwrap();
        }
    }
}

/// The tree a careful person would commit at `path`: clone, replace `path` with `folder`,
/// `git add`. `setup` runs in the clone first (e.g. `git lfs install --local`); `extra` is
/// added to git's environment.
fn git_would_store(
    url: &str,
    path: &str,
    folder: &Path,
    setup: &[&[&str]],
    extra: &[(&str, &str)],
) -> String {
    let tmp = TempDir::new("baseline");
    let run = |args: &[&str]| {
        let mut cmd = Command::new("git");
        cmd.args(args).current_dir(tmp.path());
        common::env(&mut cmd, true);
        for (k, v) in extra {
            cmd.env(k, v);
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    run(&["init", "-q"]);
    run(&["fetch", "-q", url, "main"]);
    run(&["checkout", "-q", "FETCH_HEAD"]);
    for args in setup {
        run(args);
    }
    let _ = fs::remove_dir_all(tmp.join(path));
    copy_folder(folder, &tmp.join(path));
    run(&["add", "-A", path]);
    let tree = run(&["write-tree"]);
    run(&["rev-parse", &format!("{tree}:{path}")])
}

#[test]
fn line_endings_follow_the_folders_gitattributes() {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("README.md", b"hi\n")], true);
    let local = TempDir::new("eol");
    write(
        &local.join(".gitattributes"),
        "*.txt text eol=crlf\n*.dat binary\n",
    );
    write(&local.join("notes.txt"), "one\r\ntwo\r\n");
    write(&local.join("raw.dat"), "keep\r\nthis\r\n");
    write(&local.join("plain.md"), "untouched\r\n");
    let expected = git_would_store(&remote.url, "app", local.path(), &[], &[]);
    soru(&["push", p(local.path()), &format!("{}@main:app", remote.url)]).ok();
    let mirror = Mirror::new(&remote.url, true);
    assert_eq!(
        mirror.oid("main", "app"),
        expected,
        "the same tree git commits"
    );
    assert_eq!(mirror.show("main", "app/notes.txt"), "one\ntwo\n");
    assert_eq!(mirror.show("main", "app/raw.dat"), "keep\r\nthis\r\n");

    // pulled back, files get their line endings, and nothing looks changed
    let into = TempDir::new("eol-pull");
    let dir = into.join("app");
    soru(&["pull", &format!("{}@main:app", remote.url), p(&dir)]).ok();
    assert_eq!(fs::read(dir.join("notes.txt")).unwrap(), b"one\r\ntwo\r\n");
    let status = soru_in(&dir, &["status"]);
    assert!(
        status.all().contains("everything is in sync"),
        "{}",
        status.all()
    );

    // a later pull of just that file (.gitattributes unchanged) still writes CRLF
    mirror.commit_on("main", "app/notes.txt", "one\ntwo\nthree\n");
    soru_in(&dir, &["pull"]).ok();
    assert_eq!(
        fs::read(dir.join("notes.txt")).unwrap(),
        b"one\r\ntwo\r\nthree\r\n"
    );
}

#[test]
fn core_autocrlf_applies_like_it_does_for_git() {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("README.md", b"hi\n")], true);
    let local = TempDir::new("autocrlf");
    write(&local.join("a.txt"), "windows\r\nstyle\r\n");
    let autocrlf = [
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_KEY_0", "core.autocrlf"),
        ("GIT_CONFIG_VALUE_0", "true"),
    ];
    let expected = git_would_store(&remote.url, "app", local.path(), &[], &autocrlf);
    let target = format!("{}@main:app", remote.url);
    soru_full(None, &["push", p(local.path()), &target], &autocrlf, &[]).ok();
    assert_eq!(Mirror::new(&remote.url, true).oid("main", "app"), expected);
}

#[test]
fn notes_gitattributes_outside_the_folder() {
    let remote = BareRemote::new();
    seed(
        &remote.url,
        "main",
        &[
            (
                ".gitattributes",
                b"*.psd filter=lfs diff=lfs merge=lfs -text\n",
            ),
            ("site/.gitattributes", b"*.txt eol=crlf\n"),
            ("site/app/a.txt", b"a\n"),
        ],
        true,
    );
    let local = TempDir::new("outer");
    write(&local.join("a.txt"), "b\n");
    let run = soru(&[
        "push",
        "--dry-run",
        p(local.path()),
        &format!("{}@main:site/app", remote.url),
    ]);
    run.ok();
    assert!(
        run.all()
            .contains("not .gitattributes, site/.gitattributes"),
        "{}",
        run.all()
    );
    let quiet = soru(&[
        "push",
        "--dry-run",
        p(local.path()),
        &format!("{}@main:other", remote.url),
    ]);
    assert!(
        quiet.all().contains("not .gitattributes ("),
        "{}",
        quiet.all()
    );
}

/// Whether git-lfs is installed (the baselines need it; GitHub's Ubuntu runners have it).
fn has_git_lfs() -> bool {
    let found = Command::new("git")
        .args(["lfs", "version"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !found {
        eprintln!("git-lfs isn't installed: skipping the comparison with it");
    }
    found
}

const LFS_RULES: &str = "*.bin filter=lfs diff=lfs merge=lfs -text\n";

fn store_object(remote: &BareRemote, oid: &str) -> Vec<u8> {
    fs::read(
        remote
            .dir
            .join("lfs/objects")
            .join(&oid[..2])
            .join(&oid[2..4])
            .join(oid),
    )
    .unwrap()
}

/// The oid in the pointer stored at `path`.
fn pointer_oid(mirror: &Mirror, path: &str) -> String {
    let text = mirror.show("main", path);
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix("oid sha256:"))
        .unwrap_or_else(|| panic!("{path} isn't a pointer: {text}"));
    line.to_string()
}

#[test]
fn lfs_files_go_up_as_pointers_and_come_back_on_pull() {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("README.md", b"hi\n")], true);
    let big = noise(150_000, 7);
    let local = TempDir::new("lfs");
    write(&local.join(".gitattributes"), LFS_RULES);
    write(&local.join("model.bin"), &big);
    write(&local.join("empty.bin"), "");
    write(&local.join("notes.txt"), "plain\n");
    let target = format!("{}@main:assets", remote.url);
    let expected = has_git_lfs().then(|| {
        git_would_store(
            &remote.url,
            "assets",
            local.path(),
            &[&["lfs", "install", "--local"]],
            &[],
        )
    });

    let push = soru(&["push", p(local.path()), &target]);
    push.ok();
    assert!(
        push.all().contains("uploading 1 file to Git LFS"),
        "{}",
        push.all()
    );
    let mirror = Mirror::new(&remote.url, true);
    if let Some(expected) = expected {
        assert_eq!(
            mirror.oid("main", "assets"),
            expected,
            "the tree git-lfs commits"
        );
    }
    let oid = pointer_oid(&mirror, "assets/model.bin");
    assert_eq!(store_object(&remote, &oid), big);
    assert_eq!(mirror.show("main", "assets/empty.bin"), "");
    assert_eq!(mirror.show("main", "assets/notes.txt"), "plain\n");

    // a pull gets the real file, and nothing looks changed afterwards
    let into = TempDir::new("lfs-pull");
    let dir = into.join("assets");
    let pull = soru(&["pull", &target, p(&dir)]);
    pull.ok();
    assert!(
        pull.all().contains("downloading 1 file from Git LFS"),
        "{}",
        pull.all()
    );
    assert_eq!(fs::read(dir.join("model.bin")).unwrap(), big);
    let status = soru_in(&dir, &["status"]);
    assert!(
        status.all().contains("everything is in sync"),
        "{}",
        status.all()
    );

    // a changed LFS file goes up as a new object, and the other folder pulls it
    let bigger = noise(160_000, 8);
    write(&dir.join("model.bin"), &bigger);
    soru_in(&dir, &["push"]).ok();
    let oid2 = pointer_oid(&mirror, "assets/model.bin");
    assert_ne!(oid, oid2);
    assert_eq!(store_object(&remote, &oid2), bigger);
    soru(&["pull", p(local.path())]).ok();
    assert_eq!(fs::read(local.join("model.bin")).unwrap(), bigger);
}

#[test]
fn lfs_over_the_batch_api() {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("README.md", b"hi\n")], true);
    let server = http::HttpServer::start(remote.dir.parent().unwrap(), None);
    let target = format!("{}/remote.git@main:data", server.base);
    let big = noise(80_000, 11);
    let local = TempDir::new("lfs-http");
    write(&local.join(".gitattributes"), LFS_RULES);
    write(&local.join("a.bin"), &big);
    write(&local.join("same.bin"), &big);
    soru(&["push", p(local.path()), &target]).ok();
    let mirror = Mirror::new(&remote.url, true);
    let oid = pointer_oid(&mirror, "data/a.bin");
    assert_eq!(pointer_oid(&mirror, "data/same.bin"), oid);
    let stored = remote.dir.parent().unwrap().join("lfs-store").join(&oid);
    assert_eq!(fs::read(stored).unwrap(), big);

    // pushing again sends nothing new: the store already has it
    write(&local.join("c.txt"), "c\n");
    let again = soru(&["push", p(local.path())]);
    again.ok();
    assert!(!again.all().contains("Git LFS"), "{}", again.all());

    let into = TempDir::new("lfs-http-pull");
    let dir = into.join("data");
    soru(&["pull", &target, p(&dir)]).ok();
    assert_eq!(fs::read(dir.join("a.bin")).unwrap(), big);
    assert_eq!(fs::read(dir.join("same.bin")).unwrap(), big);
}

/// The roadmap's bar for v0.5: LFS, line-ending rules and a submodule in one push, and the
/// result is the tree a careful clone, edit and commit (with git-lfs) would make.
#[test]
fn matches_a_careful_clone_and_commit() {
    if !has_git_lfs() {
        return;
    }
    let remote = BareRemote::new();
    seed(
        &remote.url,
        "main",
        &[("README.md", b"hi\n"), ("pkg/keep.txt", b"keep\n")],
        true,
    );
    let mirror = Mirror::new(&remote.url, true);
    mirror.add_submodule("main", "pkg/vendor/lib", SUB);

    let local = TempDir::new("careful");
    write(
        &local.join(".gitattributes"),
        format!("{LFS_RULES}*.txt text eol=crlf\n*.sh text eol=lf\n"),
    );
    write(&local.join("keep.txt"), "keep\r\n");
    write(&local.join("notes.txt"), "one\r\ntwo\r\n");
    write(&local.join("run.sh"), "#!/bin/sh\r\necho hi\r\n");
    write(&local.join("weights.bin"), noise(50_000, 21));
    write(&local.join("docs/guide.txt"), "guide\r\n");

    // the careful person: clone, copy the folder over the path (the submodule stays), commit
    let tmp = TempDir::new("careful-clone");
    let run = |args: &[&str]| {
        let mut cmd = Command::new("git");
        cmd.args(args).current_dir(tmp.path());
        common::env(&mut cmd, true);
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    run(&["init", "-q"]);
    run(&["lfs", "install", "--local"]);
    run(&["fetch", "-q", &remote.url, "main"]);
    run(&["checkout", "-q", "FETCH_HEAD"]);
    copy_folder(local.path(), &tmp.join("pkg"));
    run(&["add", "-A", "pkg"]);
    let tree = run(&["write-tree"]);
    let expected = run(&["rev-parse", &format!("{tree}:pkg")]);

    soru(&["push", p(local.path()), &format!("{}@main:pkg", remote.url)]).ok();
    assert_eq!(
        mirror.oid("main", "pkg"),
        expected,
        "byte-identical to clone and commit"
    );
    assert_eq!(mirror.oid("main", "pkg/vendor/lib"), SUB);
}

/// Whether the temp dir's file system ignores case (macOS and Windows by default).
fn temp_ignores_case() -> bool {
    let tmp = TempDir::new("case-probe");
    write(&tmp.join("probe"), "");
    tmp.join("PROBE").exists()
}

/// Push a commit whose `app/` holds `files` exactly, written with plumbing so names that
/// differ only in case survive on any file system.
fn seed_by_plumbing(url: &str, files: &[(&str, &str)]) {
    let tmp = TempDir::new("plumbing");
    let run = |args: &[&str], input: Option<&str>| {
        let mut cmd = Command::new("git");
        cmd.args(args).current_dir(tmp.path());
        common::env(&mut cmd, true);
        if input.is_some() {
            cmd.stdin(std::process::Stdio::piped());
        }
        cmd.stdout(std::process::Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        if let Some(text) = input {
            use std::io::Write;
            child
                .stdin
                .take()
                .unwrap()
                .write_all(text.as_bytes())
                .unwrap();
        }
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    run(&["init", "-q"], None);
    for (path, contents) in files {
        let oid = run(&["hash-object", "-w", "--stdin"], Some(contents));
        run(
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("100644,{oid},{path}"),
            ],
            None,
        );
    }
    run(&["commit", "-q", "-m", "seed"], None);
    run(&["push", "-q", url, "HEAD:refs/heads/main"], None);
}

#[test]
fn names_that_differ_only_in_case_are_never_lost() {
    let remote = BareRemote::new();
    seed_by_plumbing(
        &remote.url,
        &[
            ("app/notes.txt", "lower\n"),
            ("app/NOTES.txt", "UPPER\n"),
            ("app/a.txt", "a\n"),
        ],
    );
    let mirror = Mirror::new(&remote.url, true);
    let into = TempDir::new("case");
    let dir = into.join("app");
    let pull = soru(&["pull", &format!("{}@main:app", remote.url), p(&dir)]);
    pull.ok();

    if temp_ignores_case() {
        assert!(pull.all().contains("differ only in case"), "{}", pull.all());
        assert!(!dir.join("notes.txt").exists(), "neither is written");
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "a\n");
        let status = soru_in(&dir, &["status"]);
        assert!(
            status.all().contains("everything is in sync"),
            "{}",
            status.all()
        );

        // the other files still sync, and both stay upstream
        write(&dir.join("a.txt"), "changed\n");
        soru_in(&dir, &["push"]).ok();
        assert_eq!(mirror.show("main", "app/a.txt"), "changed\n");

        // an untracked replace with one of the names keeps upstream's copies
        let local = TempDir::new("case-replace");
        write(&local.join("notes.txt"), "mine\n");
        write(&local.join("a.txt"), "changed\n");
        soru(&["push", p(local.path()), &format!("{}@main:app", remote.url)]).ok();
    } else {
        assert!(pull.all().contains("pulled 3 files"), "{}", pull.all());
        assert_eq!(
            fs::read_to_string(dir.join("NOTES.txt")).unwrap(),
            "UPPER\n"
        );
        write(&dir.join("a.txt"), "changed\n");
        soru_in(&dir, &["push"]).ok();
    }
    assert_eq!(mirror.show("main", "app/notes.txt"), "lower\n");
    assert_eq!(mirror.show("main", "app/NOTES.txt"), "UPPER\n");
}
