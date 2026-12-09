//! What a hostile repository, or a secret in an address, must not be able to do.
//!
//! A repository is someone else's data. A tree in it can name `.git/config` (git would run
//! what it says), `..` (a way out of the folder) or `.soru/` (soru's own record). These tests
//! build such trees by hand (git itself refuses to make them) and check that soru leaves
//! those paths alone in every direction, on both engines.

mod common;

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

#[path = "common/bin.rs"]
mod bin;
#[path = "common/http.rs"]
mod http;

use bin::{p, soru, soru_with};

/// Whether these tests run on the native engine (`just test-native`).
fn native() -> bool {
    std::env::var("SORU_ENGINE").as_deref() == Ok("native")
}
use common::{BareRemote, Mirror, TempDir, env, git, seed, write};

/// Run git in a bare repository with `input` on stdin, and return what it prints.
fn git_in(repo: &Path, args: &[&str], input: &[u8]) -> String {
    let mut cmd = Command::new("git");
    cmd.arg("--git-dir").arg(repo).args(args);
    env(&mut cmd, true);
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run git");
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn blob(repo: &Path, contents: &str) -> String {
    git_in(repo, &["hash-object", "-w", "--stdin"], contents.as_bytes())
}

/// A tree object written byte by byte, so it can hold names git wouldn't let in.
/// `entries` are (mode, name, object id), and must already be in git's order.
fn raw_tree(repo: &Path, entries: &[(&str, &str, &str)]) -> String {
    let mut raw = Vec::new();
    for (mode, name, oid) in entries {
        raw.extend_from_slice(format!("{mode} {name}\0").as_bytes());
        let bytes: Vec<u8> = (0..oid.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&oid[i..i + 2], 16).unwrap())
            .collect();
        raw.extend_from_slice(&bytes);
    }
    git_in(
        repo,
        &["hash-object", "-t", "tree", "-w", "--stdin", "--literally"],
        &raw,
    )
}

/// A remote whose `docs/` holds `ok.md` and, under `folder`, a file that must never land.
/// With `nested`, the folder sits one level down, in `docs/sub/`.
fn hostile_remote(folder: &str, file: &str, nested: bool) -> BareRemote {
    let remote = BareRemote::new();
    let repo = &remote.dir;
    let ok = blob(repo, "fine\n");
    let bad = blob(repo, "[core]\n\tfsmonitor = touch /tmp/soru-was-here\n");
    let evil = raw_tree(repo, &[("100644", file, &bad)]);
    let docs = if nested {
        let sub = raw_tree(repo, &[("40000", folder, &evil)]);
        raw_tree(repo, &[("100644", "ok.md", &ok), ("40000", "sub", &sub)])
    } else {
        // git's order: by name, a folder as if its name ended in `/`
        let mut entries = vec![
            ("100644", "ok.md", ok.as_str()),
            ("40000", folder, evil.as_str()),
        ];
        entries.sort_by_key(|(mode, name, _)| {
            if *mode == "40000" {
                format!("{name}/")
            } else {
                name.to_string()
            }
        });
        raw_tree(repo, &entries)
    };
    let root = raw_tree(repo, &[("40000", "docs", &docs)]);
    let commit = git_in(repo, &["commit-tree", &root, "-m", "hostile"], b"");
    git_in(repo, &["update-ref", "refs/heads/main", &commit], b"");
    remote
}

/// Every file under `dir`, relative to it, except soru's own two records.
fn files_in(dir: &Path) -> Vec<String> {
    fn walk(at: &Path, root: &Path, found: &mut Vec<String>) {
        for entry in fs::read_dir(at).unwrap().flatten() {
            let path = entry.path();
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if path.is_dir() && !path.is_symlink() {
                found.push(format!("{name}/"));
                walk(&path, root, found);
            } else {
                found.push(name);
            }
        }
    }
    let mut found = Vec::new();
    walk(dir, dir, &mut found);
    found.retain(|f| {
        ![
            ".soru/",
            ".soru/config.toml",
            ".soru/state.toml",
            ".soru/.gitignore",
        ]
        .contains(&f.as_str())
    });
    found.sort();
    found
}

#[test]
fn a_hostile_repository_cannot_plant_files() {
    let cases = [
        (".git", "config", false, ".git/config"),
        (".GIT", "config", false, ".GIT/config"),
        (".git ", "config", false, ".git /config"),
        (".g\u{200c}it", "config", false, ".g\u{200c}it/config"),
        ("..", "escaped.txt", false, "../escaped.txt"),
        (".soru", "planted", false, ".soru/planted"),
        (".soru", "config.toml", false, ".soru/config.toml"),
        (".git", "config", true, "sub/.git/config"),
    ];
    for (folder, file, nested, path) in cases {
        let remote = hostile_remote(folder, file, nested);
        let target = format!("{}@main:docs", remote.url);
        let tmp = TempDir::new("hostile");
        let out = tmp.join("out");

        // A first pull writes the honest file and nothing else, and says what it left.
        let pull = soru(&["pull", &target, p(&out)]);
        pull.ok();
        assert_eq!(files_in(&out), ["ok.md"], "{path:?}: {}", pull.all());
        assert!(
            pull.stderr.contains("left alone") && pull.stderr.contains(path),
            "{path:?}: {}",
            pull.stderr
        );
        assert!(
            !tmp.join("escaped.txt").exists(),
            "{path:?} escaped the folder"
        );
        let config = fs::read_to_string(out.join(".soru/config.toml")).unwrap();
        assert!(
            config.contains(&remote.url),
            "{path:?}: soru's record is its own: {config}"
        );

        // Tracked, nothing changes that: not a second pull, not status.
        soru(&["pull", p(&out)]).ok();
        assert_eq!(files_in(&out), ["ok.md"], "{path:?}");
        let status = soru(&["status", p(&out)]);
        status.ok();
        assert!(
            status.stdout.contains("everything is in sync"),
            "{path:?}: {}",
            status.stdout
        );

        // A push never deletes what it left alone. The native engine builds the new tree
        // around those entries. The system git can't hold names it refuses itself, so it
        // stops instead (except for `.soru`, a name git has no quarrel with).
        write(&out.join("ok.md"), "edited\n");
        let push = soru(&["push", p(&out)]);
        let mirror = Mirror::new(&remote.url, true);
        if native() || folder == ".soru" {
            push.ok();
            assert_eq!(mirror.show("main", "docs/ok.md"), "edited\n", "{path:?}");
        } else {
            push.exits(1);
            assert!(
                push.stderr.contains("--engine native"),
                "{path:?}: {}",
                push.stderr
            );
            assert_eq!(mirror.show("main", "docs/ok.md"), "fine\n", "{path:?}");
        }
        let listed = git(
            &remote.dir,
            &["ls-tree", "-r", "--name-only", "-z", "main"],
            true,
        );
        assert!(
            listed.split('\0').any(|f| f == format!("docs/{path}")),
            "{path:?} is still upstream: {listed:?}"
        );
    }
}

#[test]
fn an_untracked_push_keeps_what_it_cannot_safely_hold() {
    let remote = hostile_remote(".git", "config", false);
    let target = format!("{}@main:docs", remote.url);
    let local = TempDir::new("hostile-push");
    write(&local.join("new.md"), "new\n");
    let push = soru(&["push", p(local.path()), &target]);
    let listed = git(&remote.dir, &["ls-tree", "-r", "--name-only", "main"], true);
    assert!(listed.contains("docs/.git/config"), "{listed}");
    if native() {
        push.ok();
        assert!(
            listed.contains("docs/new.md") && !listed.contains("docs/ok.md"),
            "{listed}"
        );
    } else {
        push.exits(1);
        assert!(push.stderr.contains("--engine native"), "{}", push.stderr);
        assert!(
            listed.contains("docs/ok.md") && !listed.contains("docs/new.md"),
            "{listed}"
        );
    }
    assert_eq!(files_in(local.path()), ["new.md"]);
}

/// A password in the remote's address stays out of everything soru prints, and the copy
/// soru saves for the next push is readable only by its owner.
#[test]
fn a_password_in_the_address_is_never_shown() {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("out/a.txt", b"a\n")], true);
    let server = http::HttpServer::start(remote.dir.parent().unwrap(), Some("s3cr3t-pass"));
    let address = server.base.replace("http://", "http://ani:s3cr3t-pass@");
    let target = format!("{address}/remote.git@main:out");
    let local = TempDir::new("secret");
    write(&local.join("a.txt"), "changed\n");
    let dir = p(local.path());

    let runs = [
        soru(&["push", "--dry-run", dir, &target]),
        soru(&["--json", "push", "--dry-run", dir, &target]),
        soru(&["push", dir, &target]),
        soru(&["--json", "status", dir]),
        soru(&["status", dir]),
        // an address nothing answers at: the failure quotes it
        soru(&[
            "pull",
            "http://ani:s3cr3t-pass@127.0.0.1:1/x.git@main:out",
            p(&local.join("new")),
        ]),
    ];
    for run in &runs {
        assert!(
            !run.all().contains("s3cr3t-pass"),
            "the password was shown:\n{}",
            run.all()
        );
    }

    // The native engine won't send a password over plain http at all (tests/native.rs). The
    // git engine pushes, and remembers the address for next time.
    if !native() {
        runs[2].ok();
        assert!(
            runs[2].stderr.contains("http://ani@127.0.0.1"),
            "{}",
            runs[2].stderr
        );
        let saved = local.join(".soru/config.toml");
        assert!(fs::read_to_string(&saved).unwrap().contains("s3cr3t-pass"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&saved).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{saved:?} is readable by others");
        }
        soru_with(&["push", dir], &[], &[]).ok();
    }
}
