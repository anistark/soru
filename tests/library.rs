//! soru as a library: `soru::push`, `soru::pull`, `soru::status`, error codes and the JSON
//! shape of the reports, on both engines.

mod common;

use std::fs;

use common::{BareRemote, HERMETIC, Mirror, TempDir, seed, write};
use soru::{Code, EngineKind, PullOptions, PushOptions, Quiet, StatusOptions};

/// One test, so setting the process environment can't race another test in this binary.
#[test]
fn push_pull_status_through_the_library() {
    for (key, value) in HERMETIC {
        // SAFETY: the only test in this binary sets these before any thread reads them.
        unsafe { std::env::set_var(key, value) };
    }
    for engine in [EngineKind::Git, EngineKind::Native] {
        scenario(engine);
    }
}

fn scenario(engine: EngineKind) {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("README.md", b"hi\n")], true);
    let target: soru::Target = format!("{}@main:site", remote.url).parse().unwrap();
    let local = TempDir::new("lib");
    write(&local.join("index.html"), "<p>hi</p>\n");

    // push
    let mut options = PushOptions::new(local.path());
    options.target = Some(target.clone());
    options.engine = Some(engine);
    options.message = Some("site: publish".into());
    let pushed = soru::push(&options, &mut Quiet).unwrap();
    assert!(
        matches!(pushed.report.status, soru::push::Status::Pushed { .. }),
        "{engine:?}"
    );
    assert_eq!(pushed.report.changes.len(), 1);
    assert!(pushed.problem().is_none());
    let json = serde_json::to_value(&pushed).unwrap();
    assert_eq!(json["status"], "pushed");
    assert_eq!(json["path"], "site");
    assert_eq!(json["changes"][0]["kind"], "added");
    assert_eq!(json["changes"][0]["path"], "index.html");
    assert_eq!(json["commit"].as_str().unwrap().len(), 40);
    let mirror = Mirror::new(&remote.url, true);
    assert_eq!(mirror.message("main"), "site: publish");

    // pull into a new folder, then status
    let into = TempDir::new("lib-pull");
    let dir = into.join("site");
    let pulled = soru::pull(
        &PullOptions {
            target: Some(target.clone()),
            dir: Some(dir.clone()),
            merge: false,
            engine: Some(engine),
        },
        &mut Quiet,
    )
    .unwrap();
    assert!(pulled.fresh);
    assert!(pulled.problem().is_none());
    assert_eq!(
        fs::read_to_string(dir.join("index.html")).unwrap(),
        "<p>hi</p>\n"
    );
    let status = soru::status(
        &StatusOptions {
            dir: dir.clone(),
            engine: Some(engine),
        },
        &mut Quiet,
    )
    .unwrap();
    assert!(status.to_push.is_empty() && status.to_pull.is_empty());

    // failures carry stable codes
    let mut add = PushOptions::new(local.path());
    add.target = Some(target.clone());
    add.engine = Some(engine);
    add.mode = soru::Mode::Add;
    let err = soru::push(&add, &mut Quiet).unwrap_err();
    assert_eq!(err.code, Code::PathExists);
    assert_eq!(err.exit as u8, 3);
    assert_eq!(err.to_json()["code"], "path-exists");

    let missing = soru::status(
        &StatusOptions {
            dir: into.join("nope"),
            engine: Some(engine),
        },
        &mut Quiet,
    )
    .unwrap_err();
    assert_eq!(missing.code, Code::NotAFolder);

    let untracked = TempDir::new("lib-untracked");
    let no_target = soru::status(
        &StatusOptions {
            dir: untracked.path().to_path_buf(),
            engine: Some(engine),
        },
        &mut Quiet,
    )
    .unwrap_err();
    assert_eq!(no_target.code, Code::NoTarget);
}
