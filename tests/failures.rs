//! Things going wrong on purpose, and what soru does about them: the connection dropping in
//! the middle of a push, a login that stopped working, and a server's hook saying no. In
//! every case the answer must be honest (a failure is a failure, with the right exit code),
//! nothing may be half done, and running soru again must put things right.

mod common;

use std::fs;

#[path = "common/bin.rs"]
mod bin;
#[path = "common/http.rs"]
mod http;

use bin::{p, soru};
use common::{BareRemote, Mirror, TempDir, seed, write};
use http::{Fault, HttpServer};

/// A served remote with `out/a.txt`, and a folder that changes it and adds a file.
fn setup(tag: &str) -> (BareRemote, HttpServer, TempDir, String) {
    let remote = BareRemote::new();
    seed(
        &remote.url,
        "main",
        &[("out/a.txt", b"a\n"), ("other.txt", b"o\n")],
        true,
    );
    let server = HttpServer::start(remote.dir.parent().unwrap(), None);
    let target = format!("{}/remote.git@main:out", server.base);
    let local = TempDir::new(tag);
    write(&local.join("a.txt"), "changed\n");
    write(&local.join("b.txt"), "new\n");
    (remote, server, local, target)
}

#[test]
fn a_connection_dropped_before_the_push_lands_changes_nothing() {
    let (remote, server, local, target) = setup("drop-before");
    let mirror = Mirror::new(&remote.url, true);
    let tip = mirror.tip("main");

    *server.fault.lock().unwrap() = Fault::DropBeforeApplying;
    let failed = soru(&["push", p(local.path()), &target]);
    failed.exits(1);
    assert!(
        failed.stdout.is_empty(),
        "no summary for a push that failed: {}",
        failed.stdout
    );
    assert_eq!(mirror.tip("main"), tip, "the branch didn't move");
    assert!(
        !local.join(".soru").exists(),
        "a failed push isn't recorded"
    );

    // Again, with the network back: the same command finishes the job.
    soru(&["push", p(local.path()), &target]).ok();
    assert_eq!(mirror.show("main", "out/a.txt"), "changed\n");
    assert_eq!(mirror.show("main", "out/b.txt"), "new\n");
    assert_eq!(mirror.parent("main"), tip, "one commit, not two");
}

#[test]
fn a_connection_dropped_after_the_push_landed_is_put_right_by_running_again() {
    let (remote, server, local, target) = setup("drop-after");
    let mirror = Mirror::new(&remote.url, true);
    let tip = mirror.tip("main");

    // The server took the push, and soru never heard back: it can't claim success.
    *server.fault.lock().unwrap() = Fault::DropAfterApplying;
    let failed = soru(&["push", p(local.path()), &target]);
    failed.exits(1);
    assert!(failed.stdout.is_empty(), "{}", failed.stdout);
    assert_eq!(
        mirror.show("main", "out/b.txt"),
        "new\n",
        "the push did land"
    );
    let landed = mirror.tip("main");
    assert_eq!(mirror.parent("main"), tip);

    // Running it again finds the work already there: no second commit, and the folder is
    // tracked from here on.
    let again = soru(&["push", p(local.path()), &target]);
    again.ok();
    assert!(again.stdout.contains("nothing to push"), "{}", again.stdout);
    assert_eq!(mirror.tip("main"), landed);
    let status = soru(&["status", p(local.path())]);
    status.ok();
    assert!(
        status.stdout.contains("everything is in sync"),
        "{}",
        status.stdout
    );
}

#[test]
fn a_dropped_push_of_a_tracked_folder_keeps_its_record_true() {
    let (remote, server, local, target) = setup("drop-tracked");
    let mirror = Mirror::new(&remote.url, true);
    soru(&["push", p(local.path()), &target]).ok();
    let state = fs::read_to_string(local.join(".soru/state.toml")).unwrap();

    write(&local.join("c.txt"), "more\n");
    for fault in [Fault::DropBeforeApplying, Fault::DropAfterApplying] {
        *server.fault.lock().unwrap() = fault;
        soru(&["push", p(local.path())]).exits(1);
        assert_eq!(
            fs::read_to_string(local.join(".soru/state.toml")).unwrap(),
            state,
            "{fault:?}: the record only moves when a push is known to have landed"
        );
    }
    // The second drop left the change upstream. The folder and upstream agree, so there is
    // no conflict to invent: a push settles it, and a pull has nothing to bring.
    assert_eq!(mirror.show("main", "out/c.txt"), "more\n");
    soru(&["push", p(local.path())]).ok();
    soru(&["pull", p(local.path())]).ok();
    let status = soru(&["status", p(local.path())]);
    assert!(
        status.stdout.contains("everything is in sync"),
        "{}",
        status.stdout
    );
}

#[test]
fn a_login_that_stopped_working_is_a_refusal_not_a_crash() {
    let (remote, server, local, target) = setup("expired");
    let mirror = Mirror::new(&remote.url, true);
    let tip = mirror.tip("main");

    // Fetching still works, pushing wants a login nobody has.
    *server.fault.lock().unwrap() = Fault::PushNeedsLogin;
    let refused = soru(&["push", p(local.path()), &target]);
    refused.exits(4);
    assert!(refused.stdout.is_empty(), "{}", refused.stdout);
    assert_eq!(mirror.tip("main"), tip);
    assert!(!local.join(".soru").exists());
    let json = soru(&["--json", "push", p(local.path()), &target]);
    json.exits(4);
    assert!(json.stdout.contains("\"code\":\"auth\""), "{}", json.stdout);

    // A dry run only reads, so it still answers.
    soru(&["push", "--dry-run", p(local.path()), &target]).ok();

    *server.fault.lock().unwrap() = Fault::None;
    soru(&["push", p(local.path()), &target]).ok();
    assert_eq!(mirror.show("main", "out/b.txt"), "new\n");
}

/// A hook in the bare repository that says no, with a message.
#[cfg(unix)]
fn reject_with(remote: &BareRemote, hook: &str, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let path = remote.dir.join("hooks").join(hook);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn a_hook_that_says_no_is_reported_in_its_own_words() {
    for hook in ["pre-receive", "update"] {
        for over_http in [false, true] {
            let (remote, server, local, http_target) = setup("hook");
            let target = if over_http {
                http_target
            } else {
                format!("{}@main:out", remote.url)
            };
            let mirror = Mirror::new(&remote.url, true);
            let tip = mirror.tip("main");
            reject_with(
                &remote,
                hook,
                "echo 'policy: commits need a ticket number' >&2\nexit 1",
            );

            let refused = soru(&["push", p(local.path()), &target]);
            refused.exits(4);
            assert!(
                refused.stderr.contains("commits need a ticket number"),
                "{hook}, http {over_http}: {}",
                refused.stderr
            );
            assert!(refused.stdout.is_empty(), "{}", refused.stdout);
            assert_eq!(mirror.tip("main"), tip, "{hook}: nothing landed");
            assert!(
                !local.join(".soru").exists(),
                "{hook}: a refused push isn't recorded"
            );

            // The hook goes away (the policy is met): the same push goes through.
            fs::remove_file(remote.dir.join("hooks").join(hook)).unwrap();
            soru(&["push", p(local.path()), &target]).ok();
            assert_eq!(mirror.show("main", "out/b.txt"), "new\n");
            drop(server);
        }
    }
}
