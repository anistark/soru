//! End-to-end tests of review flows: `--branch`, `--pr` (with a fake `gh`), protected
//! branches, signing, trailers and push options.

mod common;

#[path = "common/bin.rs"]
mod bin;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use bin::{p, soru, soru_full, soru_with};
use common::{BareRemote, Mirror, TempDir, seed, write};

fn remote_with_reports() -> (BareRemote, Mirror) {
    let remote = BareRemote::new();
    seed(
        &remote.url,
        "main",
        &[
            ("README.md", b"hi\n"),
            ("data/reports/keep.txt", b"keep\n"),
            ("data/reports/notes.md", b"notes\n"),
        ],
        true,
    );
    let mirror = Mirror::new(&remote.url, true);
    (remote, mirror)
}

fn has(files: &[String], path: &str) -> bool {
    files.iter().any(|f| f == path)
}

#[test]
fn a_branch_starts_from_the_target_then_builds_on_itself() {
    let (remote, mirror) = remote_with_reports();
    let tmp = TempDir::new("branch");
    let out = tmp.join("out");
    write(&out.join("x.txt"), "one\n");
    let target = format!("{}@main:out", remote.url);

    let run = soru(&["push", "--branch", "feature/out", p(&out), &target]);
    run.ok();
    assert!(run.stderr.contains("doesn't exist yet"), "{}", run.stderr);
    assert!(
        run.stdout.contains("on branch feature/out, for main"),
        "{}",
        run.stdout
    );
    assert_eq!(mirror.show("feature/out", "out/x.txt"), "one\n");
    assert!(!has(&mirror.files("main"), "out/x.txt"), "main changed");
    assert_eq!(mirror.parent("feature/out"), mirror.tip("main"));
    assert!(
        !out.join(".soru").exists(),
        "a --branch push recorded state"
    );

    let first = mirror.tip("feature/out");
    write(&out.join("x.txt"), "two\n");
    soru(&["push", "--branch", "feature/out", p(&out), &target]).ok();
    assert_eq!(mirror.show("feature/out", "out/x.txt"), "two\n");
    assert_eq!(mirror.parent("feature/out"), first);
    assert!(!has(&mirror.files("main"), "out/x.txt"));
}

#[test]
fn a_tracked_folder_on_a_branch_keeps_everyone_elses_changes() {
    let (remote, mirror) = remote_with_reports();
    let tmp = TempDir::new("tracked-branch");
    let dir = tmp.join("reports");
    soru(&[
        "pull",
        &format!("{}@main:data/reports", remote.url),
        p(&dir),
    ])
    .ok();
    let state_before = fs::read_to_string(dir.join(".soru/state.toml")).unwrap();

    // Someone adds a file on main; we change another and push for review.
    mirror.commit_on("main", "data/reports/theirs.txt", "theirs\n");
    write(&dir.join("keep.txt"), "mine\n");
    let run = soru_full(Some(&dir), &["push", "--branch", "review"], &[], &[]);
    run.ok();
    let files = mirror.files("review");
    assert!(has(&files, "data/reports/theirs.txt"), "{files:?}");
    assert_eq!(mirror.show("review", "data/reports/keep.txt"), "mine\n");
    assert_eq!(mirror.show("main", "data/reports/keep.txt"), "keep\n");

    // A reviewer fixes something on the branch; our next push keeps it.
    mirror.commit_on("review", "data/reports/notes.md", "reviewed\n");
    write(&dir.join("keep.txt"), "mine, again\n");
    soru_full(Some(&dir), &["push", "--branch", "review"], &[], &[]).ok();
    assert_eq!(mirror.show("review", "data/reports/notes.md"), "reviewed\n");
    assert_eq!(
        mirror.show("review", "data/reports/keep.txt"),
        "mine, again\n"
    );

    // The folder's sync with main is untouched; only the review branch is remembered.
    let state_after = fs::read_to_string(dir.join(".soru/state.toml")).unwrap();
    let (synced, review) = state_after
        .split_once("[branches.review]")
        .expect("review recorded");
    assert_eq!(synced.trim_end(), state_before.trim_end());
    assert!(review.contains("keep.txt"), "{review}");
}

/// A fake `gh` that logs its arguments, prints `$FAKE_GH_LIST` for `pr list`, and a URL for
/// `pr create`.
#[cfg(unix)]
fn fake_gh(bin: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let script = bin.join("gh");
    write(
        &script,
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$FAKE_GH_LOG\"\n\
         if [ \"$1 $2\" = \"pr list\" ]; then printf '%s' \"$FAKE_GH_LIST\"; exit 0; fi\n\
         if [ \"$1 $2\" = \"pr create\" ]; then echo https://github.com/o/r/pull/7; exit 0; fi\n\
         exit 1\n",
    );
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
fn path_with(bin: &Path) -> String {
    format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    )
}

#[cfg(unix)]
#[test]
fn pr_opens_a_pull_request_once() {
    let (remote, mirror) = remote_with_reports();
    let tmp = TempDir::new("pr");
    let bin = tmp.join("bin");
    fake_gh(&bin);
    let log = tmp.join("gh.log");
    let out = tmp.join("out");
    write(&out.join("x.txt"), "x\n");
    let target = format!("{}@main:out", remote.url);
    let path = path_with(&bin);
    let log_path = log.display().to_string();
    let env = |list: &'static str| {
        [
            ("PATH", path.clone()),
            ("SORU_FORGE", "github".to_string()),
            ("FAKE_GH_LOG", log_path.clone()),
            ("FAKE_GH_LIST", list.to_string()),
        ]
    };

    let vars = env("");
    let refs: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let run = soru_with(&["push", "--pr", p(&out), &target], &refs, &[]);
    run.ok();
    assert!(
        run.stdout
            .contains("opened a pull request: https://github.com/o/r/pull/7"),
        "{}",
        run.stdout
    );
    assert_eq!(mirror.show("soru/out", "out/x.txt"), "x\n");
    let calls = fs::read_to_string(&log).unwrap();
    let create = calls.lines().find(|l| l.starts_with("pr create")).unwrap();
    for part in ["--head soru/out", "--base main", "--title soru: update out"] {
        assert!(create.contains(part), "missing {part}: {create}");
    }

    // Again, with the pull request already open: no second one.
    let vars = env("https://github.com/o/r/pull/7");
    let refs: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let run = soru_with(&["push", "--pr", p(&out), &target], &refs, &[]);
    run.ok();
    assert!(run.stdout.contains("already open"), "{}", run.stdout);
    let calls = fs::read_to_string(&log).unwrap();
    assert_eq!(
        calls.lines().filter(|l| l.starts_with("pr create")).count(),
        1
    );
}

#[cfg(unix)]
#[test]
fn pr_without_the_cli_still_pushes_the_branch() {
    let (remote, mirror) = remote_with_reports();
    let tmp = TempDir::new("pr-no-cli");
    let bin = tmp.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let git = String::from_utf8(Command::new("which").arg("git").output().unwrap().stdout).unwrap();
    std::os::unix::fs::symlink(git.trim(), bin.join("git")).unwrap();
    let out = tmp.join("out");
    write(&out.join("x.txt"), "x\n");
    let bin_path = bin.display().to_string();
    let run = soru_with(
        &["push", "--pr", p(&out), &format!("{}@main:out", remote.url)],
        &[("PATH", &bin_path), ("SORU_FORGE", "github")],
        &[],
    );
    run.exits(1);
    assert!(run.stderr.contains("pushed to soru/out"), "{}", run.stderr);
    assert!(run.stderr.contains("needs gh"), "{}", run.stderr);
    assert!(mirror.has_branch("soru/out"));
}

#[test]
fn pr_needs_a_known_forge() {
    let (remote, _mirror) = remote_with_reports();
    let tmp = TempDir::new("pr-forge");
    write(&tmp.join("out/x.txt"), "x\n");
    let run = soru(&[
        "push",
        "--pr",
        p(&tmp.join("out")),
        &format!("{}@main:out", remote.url),
    ]);
    run.exits(2);
    assert!(run.stderr.contains("SORU_FORGE"), "{}", run.stderr);
}

#[test]
fn dry_run_pr_says_what_it_would_open() {
    let (remote, mirror) = remote_with_reports();
    let tmp = TempDir::new("pr-dry");
    write(&tmp.join("out/x.txt"), "x\n");
    let run = soru_with(
        &[
            "push",
            "--pr",
            "--dry-run",
            p(&tmp.join("out")),
            &format!("{}@main:out", remote.url),
        ],
        &[("SORU_FORGE", "github")],
        &[],
    );
    run.ok();
    assert!(
        run.stdout
            .contains("would open a pull request from soru/out into main"),
        "{}",
        run.stdout
    );
    assert!(!mirror.has_branch("soru/out"));
}

#[cfg(unix)]
#[test]
fn a_protected_branch_suggests_pr() {
    use std::os::unix::fs::PermissionsExt;
    let (remote, _mirror) = remote_with_reports();
    let hook = remote.dir.join("hooks/pre-receive");
    write(
        &hook,
        "#!/bin/sh\necho 'GH006: Protected branch update failed for refs/heads/main.' >&2\nexit 1\n",
    );
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let tmp = TempDir::new("protected");
    write(&tmp.join("out/x.txt"), "x\n");
    let run = soru(&[
        "push",
        p(&tmp.join("out")),
        &format!("{}@main:out", remote.url),
    ]);
    run.exits(4);
    assert!(run.stderr.contains("protected"), "{}", run.stderr);
    assert!(run.stderr.contains("--pr"), "{}", run.stderr);
}

#[test]
fn signoff_and_co_authors() {
    let (remote, mirror) = remote_with_reports();
    let tmp = TempDir::new("trailers");
    write(&tmp.join("out/x.txt"), "x\n");
    let target = format!("{}@main:out", remote.url);
    soru(&[
        "push",
        "--signoff",
        "--co-author",
        "Ada Lovelace <ada@example.com>",
        "-m",
        "publish",
        p(&tmp.join("out")),
        &target,
    ])
    .ok();
    let message = mirror.message("main");
    assert!(message.starts_with("publish\n\n"), "{message}");
    assert!(
        message.contains("Signed-off-by: soru <soru@example.com>"),
        "{message}"
    );
    assert!(
        message.contains("Co-authored-by: Ada Lovelace <ada@example.com>"),
        "{message}"
    );

    soru(&["push", "--co-author", "ada", p(&tmp.join("out")), &target]).exits(2);
}

#[cfg(unix)]
#[test]
fn push_options_reach_the_server() {
    use std::os::unix::fs::PermissionsExt;
    let (remote, _mirror) = remote_with_reports();
    common::git(
        &remote.dir,
        &["config", "receive.advertisePushOptions", "true"],
        true,
    );
    let tmp = TempDir::new("push-options");
    let seen = tmp.join("seen.txt");
    let hook = remote.dir.join("hooks/pre-receive");
    write(
        &hook,
        format!(
            "#!/bin/sh\necho \"$GIT_PUSH_OPTION_COUNT $GIT_PUSH_OPTION_0\" > '{}'\n",
            seen.display()
        ),
    );
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    write(&tmp.join("out/x.txt"), "x\n");
    soru(&[
        "push",
        "-o",
        "ci.skip",
        p(&tmp.join("out")),
        &format!("{}@main:out", remote.url),
    ])
    .ok();
    assert_eq!(fs::read_to_string(&seen).unwrap().trim(), "1 ci.skip");
}

#[cfg(unix)]
fn ssh_key(dir: &Path) -> Option<PathBuf> {
    let key = dir.join("key");
    let ok = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&key)
        .status()
        .is_ok_and(|s| s.success());
    ok.then_some(key)
}

#[cfg(unix)]
#[test]
fn signs_when_git_says_so_unless_told_not_to() {
    let (remote, mirror) = remote_with_reports();
    let tmp = TempDir::new("sign");
    let Some(key) = ssh_key(tmp.path()) else {
        eprintln!("skipping: no ssh-keygen");
        return;
    };
    let key = key.display().to_string();
    let signing = [
        ("GIT_CONFIG_COUNT", "3"),
        ("GIT_CONFIG_KEY_0", "gpg.format"),
        ("GIT_CONFIG_VALUE_0", "ssh"),
        ("GIT_CONFIG_KEY_1", "user.signingkey"),
        ("GIT_CONFIG_VALUE_1", key.as_str()),
        ("GIT_CONFIG_KEY_2", "commit.gpgsign"),
        ("GIT_CONFIG_VALUE_2", "true"),
    ];
    write(&tmp.join("out/x.txt"), "x\n");
    let target = format!("{}@main:out", remote.url);
    soru_with(&["push", p(&tmp.join("out")), &target], &signing, &[]).ok();
    let raw = mirror.raw_commit("main");
    assert!(
        raw.contains("gpgsig -----BEGIN SSH SIGNATURE-----"),
        "{raw}"
    );
    assert!(raw.contains("author soru <soru@example.com>"), "{raw}");
    assert!(mirror.files("main").contains(&"out/x.txt".to_string()));

    write(&tmp.join("out/x.txt"), "y\n");
    soru_with(
        &["push", "--no-sign", p(&tmp.join("out")), &target],
        &signing,
        &[],
    )
    .ok();
    assert!(!mirror.raw_commit("main").contains("gpgsig"));
}
