//! `soru doctor`: what it finds on a healthy setup, and on the things a push fails on. It
//! must only look: every test checks the remote didn't move. Runs on whichever engine
//! `SORU_ENGINE` names.

mod common;

use std::fs;
use std::path::Path;

#[path = "common/bin.rs"]
mod bin;
#[path = "common/http.rs"]
mod http;

use bin::{Run, p, soru, soru_in, soru_with};
use common::{BareRemote, Mirror, TempDir, seed, write};
use http::{Fault, HttpServer};
use serde_json::Value;

fn native() -> bool {
    std::env::var("SORU_ENGINE").is_ok_and(|e| e == "native")
}

/// The `--json` report of a run.
fn report(run: &Run) -> Value {
    let line = run.stdout.trim();
    assert_eq!(line.lines().count(), 1, "one line of JSON: {}", run.stdout);
    serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {}", run.stdout))
}

/// How the check called `name` came out, and what it found.
fn check(report: &Value, name: &str) -> (String, String) {
    let found = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no `{name}` check in {report}"));
    (
        found["status"].as_str().unwrap().to_string(),
        found["found"].as_str().unwrap().to_string(),
    )
}

fn status(report: &Value, name: &str) -> String {
    check(report, name).0
}

fn remote_with_site() -> (BareRemote, String) {
    let remote = BareRemote::new();
    seed(
        &remote.url,
        "main",
        &[("site/index.html", b"hi\n"), ("README.md", b"r\n")],
        true,
    );
    let target = format!("{}@main:site", remote.url);
    (remote, target)
}

#[test]
fn a_healthy_target_passes_and_nothing_moves() {
    let (remote, target) = remote_with_site();
    let tip = Mirror::new(&remote.url, true).tip("main");

    let run = soru(&["doctor", &target]);
    run.ok();
    for line in [
        "ok    engine",
        "ok    identity     commits as soru <soru@example.com>",
        "ok    branch       main is at",
        "ok    filters",
        "ok    path         site is a folder on main",
        "ok    push access  the host lets this login push",
        "nothing stands in the way of a push",
    ] {
        assert!(run.stdout.contains(line), "no `{line}` in:\n{}", run.stdout);
    }
    assert!(!run.stdout.contains("fail"), "{}", run.stdout);
    // Asking about pushing ends the conversation politely: the host has nothing to say.
    assert!(!run.stderr.contains("fatal"), "{}", run.stderr);
    assert!(!run.stderr.contains("hung up"), "{}", run.stderr);

    let json = soru(&["--json", "doctor", &target]);
    json.ok();
    let v = report(&json);
    assert_eq!(v["ok"], true);
    assert_eq!(v["command"], "doctor");
    assert_eq!(v["branch"], "main");
    assert_eq!(v["path"], "site");
    assert_eq!(v["engine"], if native() { "native" } else { "git" });
    for name in [
        "git",
        "engine",
        "identity",
        "remote",
        "branch",
        "filters",
        "path",
        "push-access",
    ] {
        assert_eq!(status(&v, name), "ok", "{name}");
    }

    assert_eq!(Mirror::new(&remote.url, true).tip("main"), tip);
}

#[test]
fn the_default_branch_and_a_new_path_are_fine() {
    let (remote, _) = remote_with_site();
    let v = report(&soru(&[
        "--json",
        "doctor",
        &format!("{}:new/place", remote.url),
    ]));
    assert_eq!(v["ok"], true);
    assert_eq!(v["branch"], "main", "the default branch is filled in");
    let (how, found) = check(&v, "path");
    assert_eq!(how, "ok");
    assert!(found.contains("a push creates it"), "{found}");
}

#[test]
fn without_a_target_only_this_machine_is_checked() {
    let empty = TempDir::new("doctor-local");
    fs::create_dir_all(empty.path()).unwrap();
    let run = soru_in(empty.path(), &["doctor"]);
    run.ok();
    assert!(
        run.stdout.contains("checked this machine"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("ok    identity"), "{}", run.stdout);
    assert!(
        run.stdout.contains("soru doctor <remote>"),
        "{}",
        run.stdout
    );
    assert!(!run.stdout.contains("push access"), "{}", run.stdout);

    // A folder that was named, and tracks nothing: said, not failed.
    let v = report(&soru(&["--json", "doctor", p(empty.path())]));
    assert_eq!(v["ok"], true);
    assert_eq!(status(&v, "folder"), "note");
    assert_eq!(v["remote"], Value::Null);
}

#[test]
fn a_tracked_folder_is_checked_with_its_saved_target() {
    let (remote, target) = remote_with_site();
    let local = TempDir::new("doctor-tracked");
    write(&local.join("index.html"), "mine\n");
    soru(&["push", p(local.path()), &target]).ok();
    let tip = Mirror::new(&remote.url, true).tip("main");

    let run = soru_in(local.path(), &["doctor"]);
    run.ok();
    assert!(run.stdout.contains("ok    folder"), "{}", run.stdout);
    assert!(
        run.stdout.contains(&tip[..12]),
        "the commit it synced at: {}",
        run.stdout
    );
    assert!(
        run.stdout.contains("site is a folder on main"),
        "{}",
        run.stdout
    );

    let v = report(&soru(&["--json", "doctor", p(local.path())]));
    assert_eq!(status(&v, "folder"), "ok");
    assert_eq!(v["path"], "site");
    assert_eq!(Mirror::new(&remote.url, true).tip("main"), tip);
}

#[test]
fn a_missing_branch_fails_with_a_code() {
    let (remote, _) = remote_with_site();
    let target = format!("{}@nope:site", remote.url);
    let run = soru(&["doctor", &target]);
    run.exits(1);
    assert!(run.stdout.contains("fail  branch"), "{}", run.stdout);
    assert!(run.stdout.contains("1 check failed"), "{}", run.stdout);
    assert!(
        run.stderr.contains("soru: 1 check failed"),
        "{}",
        run.stderr
    );
    // What depends on the branch isn't guessed at.
    assert!(!run.stdout.contains("push access"), "{}", run.stdout);

    let json = soru(&["--json", "doctor", &target]);
    json.exits(1);
    let v = report(&json);
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["code"], "checks-failed");
    assert_eq!(status(&v, "branch"), "failed");
}

#[test]
fn a_path_through_a_file_fails() {
    let (remote, _) = remote_with_site();
    let target = format!("{}@main:README.md/docs", remote.url);
    let v = report(&soru(&["--json", "doctor", &target]));
    assert_eq!(v["ok"], false);
    let (how, found) = check(&v, "path");
    assert_eq!(how, "failed");
    assert!(found.contains("README.md is a file upstream"), "{found}");

    // A file at the path itself is replaced by a push, which is worth a warning.
    let target = format!("{}@main:README.md", remote.url);
    let v = report(&soru(&["--json", "doctor", &target]));
    assert_eq!(v["ok"], true);
    assert_eq!(status(&v, "path"), "warning");
}

#[test]
fn a_remote_that_does_not_answer_fails_first() {
    let gone = TempDir::new("doctor-gone");
    let target = format!("file://{}/nothing.git@main:site", gone.path().display());
    let run = soru(&["--json", "doctor", &target]);
    run.exits(1);
    let v = report(&run);
    assert_eq!(status(&v, "remote"), "failed");
    assert!(
        v["checks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["name"] != "branch"),
        "nothing past the remote: {v}"
    );
}

#[test]
fn a_server_without_filters_gets_a_warning() {
    let remote = BareRemote::with_filter(false);
    seed(&remote.url, "main", &[("site/index.html", b"hi\n")], true);
    let run = soru(&["doctor", &format!("{}@main:site", remote.url)]);
    run.ok();
    assert!(run.stdout.contains("warn  filters"), "{}", run.stdout);
    assert!(run.stdout.contains("1 warning"), "{}", run.stdout);
}

#[test]
fn a_login_that_cannot_push_fails_push_access() {
    let (remote, _) = remote_with_site();
    let server = HttpServer::start(remote.dir.parent().unwrap(), None);
    let target = format!("{}/remote.git@main:site", server.base);
    let tip = Mirror::new(&remote.url, true).tip("main");

    let fine = report(&soru(&["--json", "doctor", &target]));
    assert_eq!(status(&fine, "push-access"), "ok", "{fine}");

    // Reading works, pushing wants a login nobody has: only a look at the receiving side
    // can tell, and doctor takes that look without sending anything.
    *server.fault.lock().unwrap() = Fault::PushNeedsLogin;
    let run = soru(&["--json", "doctor", &target]);
    run.exits(1);
    let v = report(&run);
    assert_eq!(status(&v, "remote"), "ok");
    assert_eq!(status(&v, "path"), "ok");
    assert_eq!(status(&v, "push-access"), "failed", "{v}");
    assert_eq!(Mirror::new(&remote.url, true).tip("main"), tip);

    // And it doesn't ask for a login. git would ask an askpass program first, then the
    // terminal (where `cargo test` in a terminal used to wait for good): here the askpass
    // program notes that it was asked, and answers.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDir::new("doctor-askpass");
        let asked = tmp.join("asked");
        let askpass = tmp.join("askpass");
        write(
            &askpass,
            format!(
                "#!/bin/sh\necho \"$1\" >> '{}'\necho someone\n",
                asked.display()
            ),
        );
        fs::set_permissions(&askpass, fs::Permissions::from_mode(0o755)).unwrap();
        let run = soru_with(
            &["--json", "doctor", &target],
            &[("GIT_ASKPASS", p(&askpass))],
            &["GIT_TERMINAL_PROMPT"],
        );
        run.exits(1);
        assert_eq!(status(&report(&run), "push-access"), "failed");
        assert!(
            !asked.exists(),
            "doctor asked for a login: {}",
            fs::read_to_string(&asked).unwrap_or_default()
        );
    }
}

#[test]
fn a_password_in_the_address_is_not_shown() {
    let (remote, _) = remote_with_site();
    let server = HttpServer::start(remote.dir.parent().unwrap(), Some("s3cr3t-pass"));
    let address = server.base.replace("http://", "http://ani:s3cr3t-pass@");
    let runs = [
        soru(&["doctor", &format!("{address}/remote.git@main:site")]),
        soru(&[
            "--json",
            "doctor",
            &format!("{address}/remote.git@main:site"),
        ]),
        soru(&[
            "doctor",
            "http://ani:s3cr3t-pass@127.0.0.1:1/x.git@main:site",
        ]),
        soru(&[
            "--json",
            "doctor",
            "http://ani:s3cr3t-pass@127.0.0.1:1/x.git@main:site",
        ]),
    ];
    for run in &runs {
        assert!(
            !run.all().contains("s3cr3t-pass"),
            "the password was shown:\n{}",
            run.all()
        );
    }
    assert!(
        runs[0].stdout.contains("http://ani@127.0.0.1"),
        "{}",
        runs[0].stdout
    );
}

/// A fake `gh`: logged in, and answering the two branch questions from `$FAKE_PROTECTED` and
/// `$FAKE_RULES`.
#[cfg(unix)]
fn fake_gh(bin: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let script = bin.join("gh");
    write(
        &script,
        "#!/bin/sh\n\
         if [ \"$1 $2\" = \"auth status\" ]; then exit \"${FAKE_LOGIN:-0}\"; fi\n\
         case \"$2\" in\n\
           */rules/branches/*) printf '%s' \"$FAKE_RULES\"; exit 0;;\n\
           */branches/*) printf '%s' \"$FAKE_PROTECTED\"; exit 0;;\n\
         esac\n\
         exit 1\n",
    );
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn branch_rules_come_from_the_host_cli() {
    let (remote, target) = remote_with_site();
    let tmp = TempDir::new("doctor-gh");
    let bin = tmp.join("bin");
    fake_gh(&bin);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let ask = |protected: &str, rules: &str, login: &str| {
        let run = soru_with(
            &["--json", "doctor", &target],
            &[
                ("PATH", &path),
                ("SORU_FORGE", "github"),
                ("FAKE_PROTECTED", protected),
                ("FAKE_RULES", rules),
                ("FAKE_LOGIN", login),
            ],
            &[],
        );
        report(&run)
    };

    let open = ask("false", "", "0");
    assert_eq!(open["ok"], true);
    assert_eq!(status(&open, "protection"), "ok");
    assert_eq!(status(&open, "pull-requests"), "ok");

    let protected = ask("true", "", "0");
    assert_eq!(protected["ok"], true, "a warning isn't a failure");
    assert_eq!(status(&protected, "protection"), "warning");

    let (how, found) = check(&ask("false", "deletion,pull_request", "0"), "protection");
    assert_eq!(how, "warning");
    assert!(found.contains("through a pull request"), "{found}");

    let logged_out = ask("false", "", "1");
    assert_eq!(logged_out["ok"], true);
    assert_eq!(status(&logged_out, "protection"), "note");
    assert_eq!(status(&logged_out, "pull-requests"), "note");

    // Without SORU_FORGE a local remote has no host to ask.
    let plain = report(&soru(&["--json", "doctor", &target]));
    assert!(
        plain["checks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["name"] != "protection"),
        "{plain}"
    );
    drop(remote);
}
