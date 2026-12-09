//! The same round trip over every way of reaching a repository that can run on this machine:
//! a local path, smart HTTP (`git http-backend`), the git protocol (`git daemon`) and SSH (a
//! stand-in `ssh` that runs the remote command here, so both engines go through their SSH
//! code without a server). Real hosts (GitHub, GitLab, Codeberg, Bitbucket) and a real sshd
//! are `.github/workflows/hosts.yml`'s job.

mod common;

use std::fs;
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[path = "common/bin.rs"]
mod bin;
#[path = "common/http.rs"]
mod http;

use bin::{p, soru_with};
use common::{BareRemote, Mirror, TempDir, seed, write};

/// Push, push again, pull someone else's change, and be stopped by a conflict: over `remote`
/// (the repository at `bare`, reached some way), with `env` added to soru's environment.
fn round_trip(remote: &str, bare: &BareRemote, env: &[(&str, &str)]) {
    seed(&bare.url, "main", &[("keep/me.txt", b"untouched\n")], true);
    let mirror = Mirror::new(&bare.url, true);
    let target = format!("{remote}@main:site/docs");
    let local = TempDir::new("host");
    let dir = p(local.path());
    let run = |args: &[&str]| soru_with(args, env, &[]);

    // The doctor's look at the receiving side works over this transport, and moves nothing.
    let tip = mirror.tip("main");
    let doctor = run(&["doctor", &target]);
    doctor.ok();
    assert!(
        doctor.stdout.contains("ok    push access"),
        "{remote}: {}",
        doctor.stdout
    );
    assert!(
        !doctor.stderr.contains("fatal"),
        "{remote}: {}",
        doctor.stderr
    );
    assert_eq!(mirror.tip("main"), tip);

    // A first push makes the path, and leaves the rest alone.
    write(&local.join("index.md"), "one\n");
    write(&local.join("guide/start.md"), "start\n");
    let first = run(&["push", dir, &target]);
    first.ok();
    assert_eq!(
        mirror.show("main", "site/docs/index.md"),
        "one\n",
        "{remote}"
    );
    assert_eq!(mirror.show("main", "site/docs/guide/start.md"), "start\n");
    assert_eq!(mirror.show("main", "keep/me.txt"), "untouched\n");

    // The folder is tracked: a change, a deletion and a new file go up with no target.
    write(&local.join("index.md"), "two\n");
    fs::remove_file(local.join("guide/start.md")).unwrap();
    write(&local.join("new.md"), "new\n");
    run(&["push", dir]).ok();
    assert_eq!(mirror.show("main", "site/docs/index.md"), "two\n");
    assert_eq!(mirror.show("main", "site/docs/new.md"), "new\n");
    assert!(
        !mirror
            .files("main")
            .contains(&"site/docs/guide/start.md".to_string())
    );

    // Someone else adds a file: status sees it, a pull brings it.
    mirror.commit_on("main", "site/docs/theirs.md", "theirs\n");
    let status = run(&["status", dir]);
    status.ok();
    assert!(
        status.stdout.contains("site/docs/theirs.md"),
        "{remote}: {}",
        status.stdout
    );
    run(&["pull", dir]).ok();
    assert_eq!(
        fs::read_to_string(local.join("theirs.md")).unwrap(),
        "theirs\n"
    );

    // Both sides change one file: the push stops, and nothing is overwritten.
    mirror.commit_on("main", "site/docs/index.md", "upstream\n");
    write(&local.join("index.md"), "mine\n");
    run(&["push", dir]).exits(3);
    assert_eq!(
        mirror.show("main", "site/docs/index.md"),
        "upstream\n",
        "{remote}"
    );

    // A second folder gets the path from scratch.
    let copy = TempDir::new("host-copy");
    run(&["pull", &target, p(&copy.join("docs"))]).ok();
    assert_eq!(
        fs::read_to_string(copy.join("docs/new.md")).unwrap(),
        "new\n"
    );
}

#[test]
fn over_a_local_path() {
    let bare = BareRemote::new();
    round_trip(&bare.url, &bare, &[]);
}

#[test]
fn over_http() {
    let bare = BareRemote::new();
    let server = http::HttpServer::start(bare.dir.parent().unwrap(), None);
    round_trip(&format!("{}/remote.git", server.base), &bare, &[]);
}

/// `git daemon` serving a folder of repositories, pushes allowed. Stopped when dropped.
struct Daemon {
    child: Child,
    port: u16,
}

impl Daemon {
    fn start(root: &Path) -> Self {
        // A port that was free a moment ago.
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut cmd = Command::new("git");
        cmd.args([
            "daemon",
            "--export-all",
            "--enable=receive-pack",
            "--reuseaddr",
            "--listen=127.0.0.1",
        ])
        .arg(format!("--port={port}"))
        .arg(format!("--base-path={}", root.display()))
        .arg(root)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        common::env(&mut cmd, true);
        let child = cmd.spawn().expect("run git daemon");
        let started = Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "git daemon didn't start"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        Self { child, port }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn over_the_git_protocol() {
    let bare = BareRemote::new();
    let daemon = Daemon::start(bare.dir.parent().unwrap());
    round_trip(
        &format!("git://127.0.0.1:{}/remote.git", daemon.port),
        &bare,
        &[],
    );
}

/// SSH without a server: an `ssh` first on `PATH` that skips its options and the host, and
/// runs the command it was given on this machine. Git and the native engine both find it
/// by name, so each takes its own SSH path up to the moment a real ssh would connect.
#[cfg(unix)]
#[test]
fn over_ssh() {
    use std::os::unix::fs::PermissionsExt;
    let bare = BareRemote::new();
    let tools = TempDir::new("fake-ssh");
    let ssh = tools.join("ssh");
    write(
        &ssh,
        "#!/bin/sh\n\
         while [ $# -gt 0 ]; do\n\
         \x20 case \"$1\" in\n\
         \x20   -o|-p|-i|-l|-F) shift 2 ;;\n\
         \x20   -*) shift ;;\n\
         \x20   *) break ;;\n\
         \x20 esac\n\
         done\n\
         shift\n\
         exec sh -c \"$*\"\n",
    );
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        tools.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let env = [("PATH", path.as_str())];

    // Both spellings: a URL, and the user@host:path form.
    round_trip(
        &format!("ssh://git@localhost{}", bare.dir.display()),
        &bare,
        &env,
    );
    let again = BareRemote::new();
    round_trip(
        &format!("git@localhost:{}", again.dir.display()),
        &again,
        &env,
    );
}
