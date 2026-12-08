//! The native engine's own promises: it downloads only the trees on the target path, works
//! over HTTP with a token, and runs with no `git` on the PATH. (The rest of the suite runs on
//! it with `SORU_ENGINE=native`.)

mod common;

#[path = "common/bin.rs"]
mod bin;
#[path = "common/http.rs"]
mod http;

use std::collections::BTreeSet;
use std::path::Path;

use bin::{p, soru_with};
use common::{BareRemote, Mirror, TempDir, git, noise, seed, write};
use http::HttpServer;

/// Every object in the scratch repository soru left in `scratch`, as `(type, id)`.
fn scratch_objects(scratch: &Path) -> BTreeSet<(String, String)> {
    let out = git(
        &scratch.join("repo.git"),
        &[
            "cat-file",
            "--batch-all-objects",
            "--batch-check=%(objecttype) %(objectname)",
        ],
        true,
    );
    out.lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(t, o)| (t.to_string(), o.to_string()))
        .collect()
}

fn rev(remote: &BareRemote, spec: &str) -> String {
    git(&remote.dir, &["rev-parse", spec], true)
        .trim()
        .to_string()
}

/// A remote like a stock server: filters allowed, but no `allowAnySHA1InWant`.
fn stock_remote() -> BareRemote {
    let remote = BareRemote::new();
    git(
        &remote.dir,
        &["config", "--unset", "uploadpack.allowAnySHA1InWant"],
        true,
    );
    remote
}

#[test]
fn fetches_only_the_trees_on_the_path() {
    let remote = stock_remote();
    let big = noise(200_000, 4);
    seed(
        &remote.url,
        "main",
        &[
            ("README.md", b"hi\n"),
            ("a/side.txt", b"side\n"),
            ("a/b/sibling/s.txt", b"s\n"),
            ("a/b/c/keep.txt", b"keep\n"),
            ("x/y/big.bin", &big),
        ],
        true,
    );
    let big_blob = remote.blob("main", "x/y/big.bin");
    let old: Vec<String> = ["main^{tree}", "main:a", "main:a/b", "main:a/b/c"]
        .iter()
        .map(|s| rev(&remote, s))
        .collect();
    let local = TempDir::new("native-path");
    write(&local.join("keep.txt"), "keep\n");
    write(&local.join("new.txt"), "new\n");
    let scratch = TempDir::new("native-scratch");
    let target = format!("{}@main:a/b/c", remote.url);
    soru_with(
        &["--engine", "native", "push", p(local.path()), &target],
        &[("SORU_SCRATCH_DIR", p(scratch.path()))],
        &[],
    )
    .ok();

    let new: Vec<String> = ["main^{tree}", "main:a", "main:a/b", "main:a/b/c"]
        .iter()
        .map(|s| rev(&remote, s))
        .collect();
    let objects = scratch_objects(scratch.path());
    let trees: BTreeSet<String> = objects
        .iter()
        .filter(|(t, _)| t == "tree")
        .map(|(_, o)| o.clone())
        .collect();
    let expected: BTreeSet<String> = old.iter().chain(&new).cloned().collect();
    assert_eq!(trees, expected, "only the trees on a/b/c, before and after");
    let blobs: BTreeSet<String> = objects
        .iter()
        .filter(|(t, _)| t == "blob")
        .map(|(_, o)| o.clone())
        .collect();
    let folder: BTreeSet<String> = [
        remote.blob("main", "a/b/c/keep.txt"),
        remote.blob("main", "a/b/c/new.txt"),
    ]
    .into();
    assert_eq!(blobs, folder, "no file contents but the folder's own");
    let mirror = Mirror::new(&remote.url, true);
    assert_eq!(mirror.show("main", "a/b/c/new.txt"), "new\n");
    assert_eq!(
        remote.blob("main", "x/y/big.bin"),
        big_blob,
        "siblings untouched"
    );
}

#[test]
fn pull_downloads_only_the_folders_files() {
    let remote = stock_remote();
    seed(
        &remote.url,
        "main",
        &[
            ("docs/guide.md", b"guide\n"),
            ("docs/deep/more.md", b"more\n"),
            ("src/main.rs", b"fn main() {}\n"),
        ],
        true,
    );
    let into = TempDir::new("native-pull");
    let scratch = TempDir::new("native-pull-scratch");
    let target = format!("{}@main:docs", remote.url);
    let dest = into.join("docs");
    soru_with(
        &["--engine", "native", "pull", &target, p(&dest)],
        &[("SORU_SCRATCH_DIR", p(scratch.path()))],
        &[],
    )
    .ok();
    assert_eq!(
        std::fs::read_to_string(dest.join("deep/more.md")).unwrap(),
        "more\n"
    );
    let blobs: BTreeSet<String> = scratch_objects(scratch.path())
        .into_iter()
        .filter(|(t, _)| t == "blob")
        .map(|(_, o)| o)
        .collect();
    let docs: BTreeSet<String> = [
        remote.blob("main", "docs/guide.md"),
        remote.blob("main", "docs/deep/more.md"),
    ]
    .into();
    assert_eq!(blobs, docs);
}

/// An empty folder on PATH, so soru can't find git.
fn no_git() -> TempDir {
    TempDir::new("no-git")
}

#[test]
fn works_over_http_without_git() {
    let remote = stock_remote();
    seed(
        &remote.url,
        "main",
        &[("site/index.html", b"<p>old</p>\n")],
        true,
    );
    let server = HttpServer::start(remote.dir.parent().unwrap(), None);
    let target = format!("{}/remote.git@main:site", server.base);
    let path = no_git();
    let env = [("PATH", p(path.path()))];

    let local = TempDir::new("native-http");
    write(&local.join("index.html"), "<p>new</p>\n");
    write(&local.join("about.html"), "<p>about</p>\n");
    let run = soru_with(
        &["--engine", "native", "push", p(local.path()), &target],
        &env,
        &[],
    );
    run.ok();
    let mirror = Mirror::new(&remote.url, true);
    assert_eq!(mirror.show("main", "site/index.html"), "<p>new</p>\n");
    assert_eq!(mirror.show("main", "site/about.html"), "<p>about</p>\n");

    // the same folder, tracked now: someone changes upstream, we pull it without git
    mirror.commit_on("main", "site/about.html", "<p>theirs</p>\n");
    soru_with(&["--engine", "native", "pull", p(local.path())], &env, &[]).ok();
    assert_eq!(
        std::fs::read_to_string(local.join("about.html")).unwrap(),
        "<p>theirs</p>\n"
    );
    let status = soru_with(
        &["--engine", "native", "status", p(local.path())],
        &env,
        &[],
    );
    status.ok();
    assert!(
        status.all().contains("which is the tip"),
        "{}",
        status.all()
    );

    // the git engine really needs git, so this proves the native run didn't use it
    let git_run = soru_with(&["--engine", "git", "status", p(local.path())], &env, &[]);
    git_run.exits(1);
    assert!(
        git_run.all().contains("couldn't run git"),
        "{}",
        git_run.all()
    );
}

#[test]
fn http_without_credentials_is_a_refusal_and_tokens_never_go_out_in_clear_text() {
    let remote = stock_remote();
    seed(&remote.url, "main", &[("out/a.txt", b"a\n")], true);
    let server = HttpServer::start(remote.dir.parent().unwrap(), Some("s3cret"));
    let target = format!("{}/remote.git@main:out", server.base);
    let local = TempDir::new("native-auth");
    write(&local.join("a.txt"), "changed\n");
    let push = |extra: &[(&str, &str)]| {
        soru_with(
            &["--engine", "native", "push", p(local.path()), &target],
            extra,
            &[],
        )
    };

    let refused = push(&[]);
    refused.exits(4);
    assert!(refused.all().contains("SORU_TOKEN"), "{}", refused.all());

    // the token is found, but plain http would expose it: soru stops instead
    let clear = push(&[("SORU_TOKEN", "s3cret")]);
    clear.exits(2);
    assert!(
        clear.all().contains("won't send a token over plain http"),
        "{}",
        clear.all()
    );
    assert!(server.users.lock().unwrap().is_empty(), "nothing was sent");
    assert_eq!(
        Mirror::new(&remote.url, true).show("main", "out/a.txt"),
        "a\n"
    );
}
