//! End-to-end tests of the `soru` binary against local bare remotes over `file://`.

mod common;

use std::path::Path;
use std::process::Command;

#[path = "common/bin.rs"]
mod bin;

use bin::{p, soru, soru_with};
use common::{BareRemote, Mirror, TempDir, git, noise, seed, write};

/// Scripts read `--version`: one line on stdout, nothing on stderr, and no update check
/// (that runs only when both are a terminal).
#[test]
fn version_is_one_line_when_piped() {
    let run = soru(&["--version"]);
    run.ok();
    assert_eq!(run.stdout, format!("soru {}\n", env!("CARGO_PKG_VERSION")));
    assert_eq!(run.stderr, "");
}

/// `soru completions <shell>` prints a script the shell accepts, covering every command.
#[test]
fn completions_are_a_script_for_each_shell() {
    for shell in ["bash", "zsh", "fish", "elvish", "powershell"] {
        let run = soru(&["completions", shell]);
        run.ok();
        for command in ["push", "pull", "status", "doctor", "dry-run", "engine"] {
            assert!(
                run.stdout.contains(command),
                "{shell} completions don't know `{command}`"
            );
        }
        assert_eq!(run.stderr, "");
    }
    // bash is on every machine the tests run on: it must parse what soru prints.
    let script = TempDir::new("completions");
    write(
        &script.join("soru.bash"),
        soru(&["completions", "bash"]).stdout,
    );
    let parsed = Command::new("bash")
        .arg("-n")
        .arg(script.join("soru.bash"))
        .output()
        .expect("run bash");
    assert!(
        parsed.status.success(),
        "{}",
        String::from_utf8_lossy(&parsed.stderr)
    );
    soru(&["completions", "tcsh"]).exits(2);
}

/// `soru man` prints one page; `--dir` writes one per command.
#[test]
fn man_pages_cover_every_command() {
    let version = env!("CARGO_PKG_VERSION");
    let main = soru(&["man"]);
    main.ok();
    assert!(main.stdout.contains(".TH soru 1"), "{}", main.stdout);
    assert!(main.stdout.contains(&format!("soru {version}")));
    assert!(main.stdout.contains("soru\\-push(1)"), "{}", main.stdout);
    assert!(!main.stdout.contains('\u{1b}'), "no colours in a man page");

    let push = soru(&["man", "push"]);
    push.ok();
    assert!(push.stdout.contains(".TH soru-push 1"), "{}", push.stdout);
    assert!(push.stdout.contains("\\-\\-dry\\-run"), "{}", push.stdout);

    let out = TempDir::new("man");
    soru(&["man", "--dir", p(&out.join("man1"))]).ok();
    for page in [
        "soru.1",
        "soru-push.1",
        "soru-pull.1",
        "soru-status.1",
        "soru-doctor.1",
    ] {
        let text = std::fs::read_to_string(out.join("man1").join(page))
            .unwrap_or_else(|e| panic!("{page}: {e}"));
        assert!(text.starts_with(".ie"), "{page} is roff");
        assert!(text.contains(&format!("soru {version}")), "{page}");
    }
    soru(&["man", "nope"]).exits(2);
}

/// The layout the spike tests used: a target folder with siblings at every level.
fn spike_remote() -> (BareRemote, Mirror) {
    let remote = BareRemote::new();
    let big = noise(300_000, 7);
    seed(
        &remote.url,
        "main",
        &[
            ("README.md", b"hi\n"),
            ("data/INDEX.md", b"data index\n"),
            ("docs/big.bin", &big),
            ("src/main.rs", b"fn main() {}\n"),
            ("data/reports/old.txt", b"old\n"),
            ("data/reports/keep.txt", b"keep\n"),
            ("data/notes.txt", b"sibling\n"),
        ],
        true,
    );
    let mirror = Mirror::new(&remote.url, true);
    (remote, mirror)
}

/// Object ids in a scratch repository kept with `SORU_SCRATCH_DIR`.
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

fn has(files: &[String], path: &str) -> bool {
    files.iter().any(|f| f == path)
}

#[test]
fn replace_no_op_and_overlay_never_download_unrelated_files() {
    let (remote, mirror) = spike_remote();
    let tmp = TempDir::new("cli");
    let reports = tmp.join("reports");
    write(&reports.join("new.txt"), "new\n");
    write(&reports.join("keep.txt"), "keep\n");
    write(&reports.join("sub/deep.txt"), "deep\n");
    write(&reports.join(".gitignore"), "ignored.log\n");
    write(&reports.join("ignored.log"), "noise\n");
    write(&reports.join("run.sh"), "#!/bin/sh\necho hi\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let script = reports.join("run.sh");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let target = format!("{}@main:data/reports", remote.url);
    let scratch = tmp.join("scratch");

    // replace
    let run = soru_with(
        &["push", p(&reports), &target],
        &[("SORU_SCRATCH_DIR", p(&scratch))],
        &[],
    );
    run.ok();
    assert!(run.stdout.contains("soru: pushed "), "{}", run.stdout);
    assert!(run.stdout.contains("4 added, 1 deleted"), "{}", run.stdout);
    let files = mirror.files("main");
    for want in [
        "data/reports/new.txt",
        "data/reports/sub/deep.txt",
        "data/reports/run.sh",
        "src/main.rs",
        "docs/big.bin",
        "data/notes.txt",
        "data/INDEX.md",
    ] {
        assert!(has(&files, want), "missing {want}: {files:?}");
    }
    assert!(!has(&files, "data/reports/old.txt"));
    assert!(!has(&files, "data/reports/ignored.log"));
    assert_eq!(mirror.message("main"), "soru: update data/reports");
    #[cfg(unix)]
    assert_eq!(mirror.entry("main", "data/reports/run.sh"), "100755 blob");

    let objects = scratch_objects(&scratch);
    for unrelated in [
        "docs/big.bin",
        "README.md",
        "data/INDEX.md",
        "data/notes.txt",
    ] {
        let blob = remote.blob("main", unrelated);
        assert!(!objects.contains(&blob), "downloaded {unrelated}");
    }

    // nothing to push
    let run = soru(&["push", p(&reports), &target]);
    run.ok();
    assert!(run.stdout.contains("nothing to push"), "{}", run.stdout);

    // overlay: adds without deleting, and doesn't download the files it keeps
    let extra = tmp.join("extra");
    write(&extra.join("more.txt"), "more\n");
    let run = soru_with(
        &["push", "--mode", "overlay", p(&extra), &target],
        &[("SORU_SCRATCH_DIR", p(&scratch))],
        &[],
    );
    run.ok();
    let files = mirror.files("main");
    assert!(has(&files, "data/reports/more.txt"));
    assert!(has(&files, "data/reports/new.txt"));
    let kept = remote.blob("main", "data/reports/new.txt");
    assert!(
        !scratch_objects(&scratch).contains(&kept),
        "overlay downloaded new.txt"
    );

    assert_eq!(mirror.merges("main"), 0);
}

#[test]
fn creates_a_deep_new_path() {
    let (remote, mirror) = spike_remote();
    let tmp = TempDir::new("deep");
    write(&tmp.join("x/more.txt"), "more\n");
    soru(&[
        "push",
        p(&tmp.join("x")),
        &format!("{}@main:a/b/c/d/e/new", remote.url),
    ])
    .ok();
    assert_eq!(mirror.show("main", "a/b/c/d/e/new/more.txt"), "more\n");
    assert!(has(&mirror.files("main"), "data/reports/old.txt"));
}

#[test]
fn spaces_and_unicode_in_paths() {
    let (remote, mirror) = spike_remote();
    let tmp = TempDir::new("unicode");
    let dir = tmp.join("my folder");
    write(&dir.join("naïve file.txt"), "ü\n");
    soru(&[
        "push",
        p(&dir),
        &format!("{}@main:docs/my reports/ü", remote.url),
    ])
    .ok();
    assert_eq!(
        mirror.show("main", "docs/my reports/ü/naïve file.txt"),
        "ü\n"
    );
}

#[test]
fn a_folder_replaces_a_file_at_the_target() {
    let remote = BareRemote::new();
    seed(
        &remote.url,
        "main",
        &[("data/thing", b"a file\n"), ("data/other", b"o\n")],
        true,
    );
    let mirror = Mirror::new(&remote.url, true);
    let tmp = TempDir::new("swap");
    write(&tmp.join("thing/inside.txt"), "in\n");
    let run = soru(&[
        "push",
        p(&tmp.join("thing")),
        &format!("{}@main:data/thing", remote.url),
    ]);
    run.ok();
    assert!(
        run.stdout.contains("replaces the file at data/thing"),
        "{}",
        run.stdout
    );
    assert_eq!(mirror.entry("main", "data/thing"), "040000 tree");
    assert_eq!(mirror.show("main", "data/other"), "o\n");
}

#[cfg(unix)]
#[test]
fn keeps_symlinks() {
    let (remote, mirror) = spike_remote();
    let tmp = TempDir::new("symlink");
    let dir = tmp.join("out");
    write(&dir.join("target.txt"), "t\n");
    std::os::unix::fs::symlink("target.txt", dir.join("link")).unwrap();
    soru(&["push", p(&dir), &format!("{}@main:out", remote.url)]).ok();
    assert_eq!(mirror.entry("main", "out/link"), "120000 blob");
    assert_eq!(mirror.show("main", "out/link"), "target.txt");
}

#[test]
fn pushes_a_large_file() {
    let (remote, mirror) = spike_remote();
    let tmp = TempDir::new("large");
    let big = noise(5_000_000, 42);
    write(&tmp.join("out/big.bin"), &big);
    soru(&[
        "push",
        p(&tmp.join("out")),
        &format!("{}@main:out", remote.url),
    ])
    .ok();
    assert!(has(&mirror.files("main"), "out/big.bin"));
    let pushed = remote.blob("main", "out/big.bin");
    let local = git(tmp.path(), &["hash-object", "out/big.bin"], true);
    assert_eq!(pushed, local.trim());
}

#[test]
fn branch_names_with_a_slash() {
    let remote = BareRemote::new();
    seed(
        &remote.url,
        "release/1.x",
        &[("site/index.html", b"old\n")],
        true,
    );
    let mirror = Mirror::new(&remote.url, true);
    let tmp = TempDir::new("slash");
    write(&tmp.join("site/index.html"), "new\n");
    soru(&[
        "push",
        p(&tmp.join("site")),
        &format!("{}@release/1.x:site", remote.url),
    ])
    .ok();
    assert_eq!(mirror.show("release/1.x", "site/index.html"), "new\n");
}

#[test]
fn uses_the_default_branch_when_none_is_given() {
    let remote = BareRemote::new();
    seed(&remote.url, "trunk", &[("a.txt", b"a\n")], true);
    remote.set_head("trunk");
    let mirror = Mirror::new(&remote.url, true);
    let tmp = TempDir::new("default");
    write(&tmp.join("out/x.txt"), "x\n");
    let run = soru(&["push", p(&tmp.join("out")), &format!("{}:out", remote.url)]);
    run.ok();
    assert!(run.stderr.contains("fetching trunk"), "{}", run.stderr);
    assert_eq!(mirror.show("trunk", "out/x.txt"), "x\n");
}

#[test]
fn falls_back_when_the_server_refuses_filters() {
    let remote = BareRemote::with_filter(false);
    seed(&remote.url, "main", &[("a.txt", b"a\n")], true);
    let mirror = Mirror::new(&remote.url, true);
    let tmp = TempDir::new("nofilter");
    write(&tmp.join("out/x.txt"), "x\n");
    let run = soru(&[
        "push",
        p(&tmp.join("out")),
        &format!("{}@main:out", remote.url),
    ]);
    run.ok();
    assert!(
        run.stderr.contains("doesn't support filtered fetches"),
        "{}",
        run.stderr
    );
    assert_eq!(mirror.show("main", "out/x.txt"), "x\n");
}

#[test]
fn add_mode_creates_but_never_overwrites() {
    let (remote, mirror) = spike_remote();
    let tmp = TempDir::new("add");
    write(&tmp.join("out/x.txt"), "x\n");
    soru(&[
        "push",
        "--mode",
        "add",
        p(&tmp.join("out")),
        &format!("{}@main:fresh", remote.url),
    ])
    .ok();
    assert_eq!(mirror.show("main", "fresh/x.txt"), "x\n");

    let before = mirror.tip("main");
    let run = soru(&[
        "push",
        "--mode",
        "add",
        p(&tmp.join("out")),
        &format!("{}@main:data/reports", remote.url),
    ]);
    assert_eq!(run.code, 3, "{}", run.stderr);
    assert!(run.stderr.contains("already exists"), "{}", run.stderr);
    assert_eq!(mirror.tip("main"), before);
}

#[test]
fn dry_run_lists_changes_and_pushes_nothing() {
    let (remote, mirror) = spike_remote();
    let before = mirror.tip("main");
    let tmp = TempDir::new("dry");
    write(&tmp.join("r/new.txt"), "new\n");
    write(&tmp.join("r/keep.txt"), "changed\n");
    let run = soru(&[
        "push",
        "--dry-run",
        p(&tmp.join("r")),
        &format!("{}@main:data/reports", remote.url),
    ]);
    run.ok();
    for line in [
        "A  data/reports/new.txt",
        "M  data/reports/keep.txt",
        "D  data/reports/old.txt",
        "1 added, 1 modified, 1 deleted",
    ] {
        assert!(
            run.stdout.contains(line),
            "missing `{line}`:\n{}",
            run.stdout
        );
    }
    assert_eq!(mirror.tip("main"), before);
}

#[test]
fn author_and_message() {
    let (remote, mirror) = spike_remote();
    let tmp = TempDir::new("author");
    write(&tmp.join("out/x.txt"), "x\n");
    soru(&[
        "push",
        "--author",
        "Ada Lovelace <ada@example.com>",
        "-m",
        "publish the report",
        p(&tmp.join("out")),
        &format!("{}@main:out", remote.url),
    ])
    .ok();
    let (author, committer) = mirror.people("main");
    assert_eq!(author, "Ada Lovelace <ada@example.com>");
    assert_eq!(committer, "soru <soru@example.com>");
    assert_eq!(mirror.message("main"), "publish the report");

    let run = soru(&["push", "--author", "ada", p(&tmp.join("out")), "o/r:out"]);
    assert_eq!(run.code, 2, "{}", run.stderr);
}

#[test]
fn leaves_out_nested_repositories() {
    let (remote, mirror) = spike_remote();
    let tmp = TempDir::new("nested");
    let dir = tmp.join("out");
    write(&dir.join("top.txt"), "top\n");
    write(&dir.join("vendor/lib/code.txt"), "code\n");
    git(&dir.join("vendor/lib"), &["init", "-q"], true);
    let run = soru(&["push", p(&dir), &format!("{}@main:out", remote.url)]);
    run.ok();
    assert!(run.stderr.contains("left out vendor/lib"), "{}", run.stderr);
    let files = mirror.files("main");
    assert!(has(&files, "out/top.txt"));
    assert!(
        !files.iter().any(|f| f.starts_with("out/vendor")),
        "{files:?}"
    );
}

/// A pointer must never reach the branch unless its object is in the LFS store.
#[cfg(unix)]
#[test]
fn a_failed_lfs_upload_pushes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let (remote, mirror) = spike_remote();
    let before = mirror.tip("main");
    let store = remote.dir.join("lfs");
    std::fs::create_dir_all(&store).unwrap();
    std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o555)).unwrap();
    let tmp = TempDir::new("lfs");
    write(
        &tmp.join("out/.gitattributes"),
        "*.bin filter=lfs diff=lfs merge=lfs -text\n",
    );
    write(&tmp.join("out/model.bin"), "weights\n");
    let run = soru(&[
        "push",
        p(&tmp.join("out")),
        &format!("{}@main:out", remote.url),
    ]);
    std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(run.stderr.contains("couldn't store"), "{}", run.stderr);
    assert!(run.stderr.contains("model.bin"), "{}", run.stderr);
    assert_eq!(mirror.tip("main"), before);
}

#[test]
fn asks_before_deleting_many_files() {
    let remote = BareRemote::new();
    let names: Vec<String> = (0..12).map(|i| format!("out/f{i}.txt")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x\n"[..])).collect();
    seed(&remote.url, "main", &files, true);
    let mirror = Mirror::new(&remote.url, true);
    let tmp = TempDir::new("confirm");
    write(&tmp.join("out/only.txt"), "one\n");
    let target = format!("{}@main:out", remote.url);

    let run = soru(&["push", p(&tmp.join("out")), &target]);
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(
        run.stderr.contains("refusing to delete 12 files"),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("pass -y"), "{}", run.stderr);

    soru(&["push", "-y", p(&tmp.join("out")), &target]).ok();
    assert_eq!(mirror.files("main"), ["out/only.txt"]);
}

#[test]
fn errors_and_exit_codes() {
    let (remote, _mirror) = spike_remote();
    let tmp = TempDir::new("errors");
    write(&tmp.join("ignored/.gitignore"), "*\n");
    write(&tmp.join("ignored/noise.log"), "noise\n");
    write(&tmp.join("out/x.txt"), "x\n");

    let run = soru(&[
        "push",
        p(&tmp.join("ignored")),
        &format!("{}@main:out", remote.url),
    ]);
    assert_eq!(run.code, 1);
    assert!(
        run.stderr.contains("has no files to push"),
        "{}",
        run.stderr
    );

    let run = soru(&[
        "push",
        p(&tmp.join("missing")),
        &format!("{}@main:out", remote.url),
    ]);
    assert_eq!(run.code, 2);
    assert!(
        run.stderr.contains("missing doesn't exist"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains("hint: check the path"),
        "{}",
        run.stderr
    );

    // A file where a folder should be says so, and what to do.
    write(&tmp.join("lone.txt"), "x\n");
    let run = soru(&[
        "push",
        p(&tmp.join("lone.txt")),
        &format!("{}@main:out", remote.url),
    ]);
    assert_eq!(run.code, 2);
    assert!(
        run.stderr.contains("is a file, not a folder"),
        "{}",
        run.stderr
    );

    let run = soru(&["push", p(&tmp.join("out")), "git@github.com:o/r"]);
    assert_eq!(run.code, 2);
    assert!(run.stderr.contains("did you forget"), "{}", run.stderr);

    let run = soru(&[
        "push",
        p(&tmp.join("out")),
        &format!("{}@nope:out", remote.url),
    ]);
    assert_eq!(run.code, 1);
    assert!(
        run.stderr.contains("branch `nope` doesn't exist"),
        "{}",
        run.stderr
    );

    let run = soru(&[
        "push",
        p(&tmp.join("out")),
        &format!("{}@bad~name:out", remote.url),
    ]);
    assert_eq!(run.code, 2, "{}", run.stderr);

    assert_eq!(soru(&["--help"]).code, 0);
    assert_eq!(soru(&["--version"]).code, 0);
}

#[test]
fn missing_identity_has_a_fix_hint() {
    let (remote, _mirror) = spike_remote();
    let tmp = TempDir::new("ident");
    write(&tmp.join("out/x.txt"), "x\n");
    let run = soru_with(
        &[
            "push",
            p(&tmp.join("out")),
            &format!("{}@main:out", remote.url),
        ],
        &[
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "user.useConfigOnly"),
            ("GIT_CONFIG_VALUE_0", "true"),
        ],
        &[
            "GIT_AUTHOR_NAME",
            "GIT_AUTHOR_EMAIL",
            "GIT_COMMITTER_NAME",
            "GIT_COMMITTER_EMAIL",
            "EMAIL",
        ],
    );
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(
        run.stderr.contains("git config --global user.name"),
        "{}",
        run.stderr
    );
}

#[cfg(unix)]
#[test]
fn a_host_refusal_exits_4() {
    use std::os::unix::fs::PermissionsExt;
    let (remote, mirror) = spike_remote();
    let before = mirror.tip("main");
    let hook = remote.dir.join("hooks/pre-receive");
    write(
        &hook,
        "#!/bin/sh\necho 'main is frozen for the release' >&2\nexit 1\n",
    );
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let tmp = TempDir::new("hook");
    write(&tmp.join("out/x.txt"), "x\n");
    let run = soru(&[
        "push",
        p(&tmp.join("out")),
        &format!("{}@main:out", remote.url),
    ]);
    assert_eq!(run.code, 4, "{}", run.stderr);
    assert!(run.stderr.contains("refused the push"), "{}", run.stderr);
    assert!(
        run.stderr.contains("main is frozen for the release"),
        "{}",
        run.stderr
    );
    assert_eq!(mirror.tip("main"), before);
}

/// A path can't be made through a file: that would delete the file, which nobody asked for.
#[test]
fn a_path_through_a_file_is_refused() {
    let remote = BareRemote::new();
    seed(
        &remote.url,
        "main",
        &[("notes", b"a file\n"), ("docs/a.md", b"a\n")],
        true,
    );
    let local = TempDir::new("blocked");
    write(&local.join("x.md"), "x\n");
    let mirror = Mirror::new(&remote.url, true);
    let tip = mirror.tip("main");

    let run = soru(&[
        "push",
        p(local.path()),
        &format!("{}@main:notes/deep/er", remote.url),
    ]);
    run.exits(3);
    assert!(
        run.stderr.contains("notes is a file upstream"),
        "{}",
        run.stderr
    );
    assert_eq!(mirror.tip("main"), tip, "nothing was pushed");
    assert_eq!(mirror.show("main", "notes"), "a file\n");

    let json = soru(&[
        "--json",
        "push",
        p(local.path()),
        &format!("{}@main:notes/x", remote.url),
    ]);
    json.exits(3);
    assert!(
        json.stdout.contains("\"code\":\"path-blocked\""),
        "{}",
        json.stdout
    );

    // The file itself can still be replaced, and a new path beside it is fine.
    soru(&[
        "push",
        p(local.path()),
        &format!("{}@main:docs/new/deep", remote.url),
    ])
    .ok();
    assert_eq!(mirror.show("main", "docs/new/deep/x.md"), "x\n");
}

/// A first push in replace mode deletes what the folder doesn't have. That's what replace
/// means, and an easy mistake for someone (or an agent) who meant to add a file, so soru says
/// it in words and lists the files. A tracked folder's deletions are its own.
#[test]
fn files_deleted_because_the_folder_never_had_them_are_called_out() {
    let remote = BareRemote::new();
    seed(
        &remote.url,
        "main",
        &[("docs/a.md", b"a\n"), ("docs/b.md", b"b\n")],
        true,
    );
    let local = TempDir::new("unseen");
    write(&local.join("new.md"), "new\n");
    let target = format!("{}@main:docs", remote.url);

    let overlay = soru(&[
        "--json",
        "push",
        "--dry-run",
        "--mode",
        "overlay",
        p(local.path()),
        &target,
    ]);
    overlay.ok();
    assert!(
        overlay.stdout.contains("\"unseen_deletions\":[]"),
        "{}",
        overlay.stdout
    );
    let dry = soru(&["--json", "push", "--dry-run", p(local.path()), &target]);
    dry.ok();
    assert!(
        dry.stdout
            .contains("\"unseen_deletions\":[\"a.md\",\"b.md\"]"),
        "{}",
        dry.stdout
    );
    let pushed = soru(&["push", p(local.path()), &target]);
    pushed.ok();
    assert!(
        pushed.stdout.contains(
            "deleted 2 files that weren't in your folder (a.md, b.md); --mode overlay keeps them"
        ),
        "{}",
        pushed.stdout
    );

    // Now it's tracked, and deleting a file of its own is nothing to warn about.
    write(&local.join("more.md"), "more\n");
    std::fs::remove_file(local.join("new.md")).unwrap();
    let own = soru(&["--json", "push", p(local.path())]);
    own.ok();
    assert!(own.stdout.contains("\"deleted\""), "{}", own.stdout);
    assert!(
        own.stdout.contains("\"unseen_deletions\":[]"),
        "{}",
        own.stdout
    );
}

/// The git engine with nothing but a token variable, as in a CI job or an agent's sandbox.
///
/// A stand-in `git` plays the HTTPS host `soru.test`: for each call to the remote it asks the
/// real git's credential machinery for the login, as git's HTTP transport does, takes only the
/// password `good`, tells the helpers it worked, and sends the call on to a local repository.
#[cfg(unix)]
#[test]
fn the_git_engine_uses_a_token_variable_when_git_has_no_login() {
    use std::os::unix::fs::PermissionsExt;

    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("docs/a.md", b"a\n")], true);
    let tmp = TempDir::new("token-git");
    let (log, saved, elsewhere) = (tmp.join("log"), tmp.join("saved"), tmp.join("elsewhere"));
    let real = String::from_utf8(
        std::process::Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let real = real.trim();
    let root = common::url(remote.dir.parent().unwrap());
    write(
        &tmp.join("bin/git"),
        format!(
            r#"#!/bin/sh
for arg; do case "$arg" in push|fetch|ls-remote)
    echo "$*" >> '{log}'
    printf 'protocol=https\nhost=elsewhere.test\n\n' | '{real}' credential fill >> '{elsewhere}' 2>/dev/null
    login=$(printf 'protocol=https\nhost=soru.test\n\n' | '{real}' credential fill 2>/dev/null)
    case "$login" in
        *password=good*)
            printf '%s\n\n' "$login" | '{real}' credential approve
            exec '{real}' -c "url.{root}/.insteadOf=https://soru.test/" "$@" ;;
        *password=*) echo "fatal: Authentication failed for 'https://soru.test/'" >&2; exit 128 ;;
        *) echo "fatal: could not read Username for 'https://soru.test': terminal prompts disabled" >&2; exit 128 ;;
    esac
esac; done
exec '{real}' "$@"
"#,
            log = log.display(),
            elsewhere = elsewhere.display(),
        ),
    );
    std::fs::set_permissions(tmp.join("bin/git"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        tmp.join("bin").display(),
        std::env::var("PATH").unwrap()
    );
    let local = TempDir::new("token-git-dir");
    write(&local.join("new.md"), "new\n");
    let target = "https://soru.test/remote.git@main:docs";
    // A configured helper that notes what it's asked, and answers with `password` if given.
    let run = |password: &str, extra: &[(&str, &str)]| {
        let helper = format!(
            "!f() {{ echo \"$1\" >> '{}'; test -n '{password}' && test \"$1\" = get && \
             printf 'username=me\\npassword={password}\\n'; }}; f",
            saved.display()
        );
        let mut env = vec![
            ("PATH", path.as_str()),
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "credential.https://soru.test.helper"),
            ("GIT_CONFIG_VALUE_0", helper.as_str()),
        ];
        env.extend(extra);
        soru_with(
            &[
                "--engine",
                "git",
                "push",
                "--mode",
                "overlay",
                p(local.path()),
                target,
            ],
            &env,
            &[],
        )
    };
    let mirror = Mirror::new(&remote.url, true);
    let tip = mirror.tip("main");

    let none = run("", &[]);
    none.exits(4);
    assert!(none.stderr.contains("set SORU_TOKEN"), "{}", none.stderr);

    let bad = run("", &[("SORU_TOKEN", "expired")]);
    bad.exits(4);
    assert!(
        bad.stderr.contains("the token in SORU_TOKEN"),
        "{}",
        bad.stderr
    );
    assert!(!bad.all().contains("expired"), "{}", bad.all());
    assert_eq!(mirror.tip("main"), tip);

    // The token works: the push lands, the token is in no command line, and neither another
    // host nor the user's own credential store gets to see it.
    std::fs::remove_file(&saved).unwrap();
    run("", &[("SORU_TOKEN", "good")]).ok();
    assert_eq!(mirror.show("main", "docs/new.md"), "new\n");
    assert_eq!(mirror.show("main", "docs/a.md"), "a\n");
    let asked = std::fs::read_to_string(&saved).unwrap();
    assert!(asked.contains("get"), "git's own logins come first");
    assert!(!asked.contains("store"), "the token was saved: {asked}");
    assert!(!std::fs::read_to_string(&log).unwrap().contains("good"));
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "");

    // A saved login wins over the variable.
    write(&local.join("newer.md"), "newer\n");
    run("good", &[("SORU_TOKEN", "expired")]).ok();
    assert_eq!(mirror.show("main", "docs/newer.md"), "newer\n");
}
