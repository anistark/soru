//! `soru self update` through the library, against a local stand-in for crates.io and GitHub's
//! release downloads: the release archive path (checksums, a soru that doesn't run right, a
//! release that isn't built yet) and the cargo path (binstall or install), with nothing
//! replaced unless the new soru is the right one.

mod common;

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "common/files.rs"]
mod files;

use common::{TempDir, write};
use files::FileServer;
use soru::{Code, Quiet, SelfUpdateOptions};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const NEWER: &str = "99.0.0";

/// The archive name the release workflow uses for this machine.
fn target() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("linux", "x86_64") => "x86_64-unknown-linux-musl",
        ("linux", "aarch64") => "aarch64-unknown-linux-musl",
        other => panic!("no release target for {other:?}"),
    }
}

/// A shell script that answers `--version` like soru `version` would.
fn fake_soru(version: &str) -> String {
    format!("#!/bin/sh\necho 'soru {version}'\n")
}

fn executable(path: &Path, contents: &str) {
    write(path, contents);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn index(versions: &[&str]) -> String {
    versions
        .iter()
        .map(|v| format!("{{\"name\":\"soru\",\"vers\":\"{v}\",\"yanked\":false}}\n"))
        .collect()
}

fn sha256(bytes: &[u8]) -> String {
    let mut hasher = gix::hash::hasher(gix::hash::Kind::Sha256);
    hasher.update(bytes);
    hasher.try_finalize().unwrap().to_hex().to_string()
}

/// `soru-<target>.tar.gz` with `soru-<target>/soru` inside, as `just package` makes it.
fn archive(soru: &str) -> Vec<u8> {
    let dir = TempDir::new("self-update-archive");
    let name = format!("soru-{}", target());
    executable(&dir.join(&name).join("soru"), soru);
    let tarball = dir.join("out.tar.gz");
    let ok = Command::new("tar")
        .arg("-czf")
        .arg(&tarball)
        .arg("-C")
        .arg(dir.path())
        .arg(&name)
        .status()
        .unwrap()
        .success();
    assert!(ok, "tar failed");
    fs::read(tarball).unwrap()
}

/// A stand-in for crates.io and the releases, an installed soru, and an empty `PATH` folder.
struct Setup {
    server: FileServer,
    _home: TempDir,
    exe: PathBuf,
    path_dir: PathBuf,
}

impl Setup {
    fn new(versions: &[&str]) -> Self {
        let server = FileServer::start();
        server.put("/so/ru/soru", index(versions));
        let home = TempDir::new("self-update");
        let exe = home.join("bin/soru");
        executable(&exe, &fake_soru(CURRENT));
        let path_dir = home.join("path");
        fs::create_dir_all(&path_dir).unwrap();
        Self {
            server,
            _home: home,
            exe,
            path_dir,
        }
    }

    /// The release archive for `NEWER`, holding `soru`, and its checksum file.
    fn release(&self, soru: &str, checksum: Option<&str>) {
        let tarball = archive(soru);
        let path = format!("/v{NEWER}/soru-{}.tar.gz", target());
        let sum = checksum.map_or_else(|| sha256(&tarball), str::to_string);
        self.server.put(
            &format!("{path}.sha256"),
            format!("{sum}  soru-{}.tar.gz\n", target()),
        );
        self.server.put(&path, tarball);
    }

    fn options(&self, check: bool, cargo: bool) -> SelfUpdateOptions {
        SelfUpdateOptions {
            check,
            index: Some(format!("{}/so/ru/soru", self.server.url)),
            releases: Some(self.server.url.clone()),
            exe: Some(self.exe.clone()),
            // In cargo's bin folder, or somewhere else.
            cargo_bin: Some(if cargo {
                self.exe.parent().unwrap().to_path_buf()
            } else {
                self.path_dir.join("elsewhere")
            }),
            path: Some(OsString::from(&self.path_dir)),
        }
    }

    fn installed(&self) -> String {
        fs::read_to_string(&self.exe).unwrap()
    }

    /// Nothing but soru itself in its folder: no staged copy left behind.
    fn alone(&self) {
        let names: Vec<_> = fs::read_dir(self.exe.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, ["soru"]);
    }
}

#[test]
fn the_newest_release_changes_nothing() {
    let s = Setup::new(&["0.1.0", CURRENT]);
    let report = soru::self_update(&s.options(false, false), &mut Quiet).unwrap();
    assert_eq!(report.status, soru::self_update::Status::Newest);
    assert_eq!(report.latest, CURRENT);
    assert_eq!(s.installed(), fake_soru(CURRENT));
}

#[test]
fn check_only_says_what_is_out() {
    let s = Setup::new(&[CURRENT, NEWER, "100.0.0-rc.1"]);
    s.release(&fake_soru(NEWER), None);
    let report = soru::self_update(&s.options(true, false), &mut Quiet).unwrap();
    assert_eq!(report.status, soru::self_update::Status::Available);
    assert_eq!(report.latest, NEWER, "pre-releases aren't offered");
    assert_eq!(report.how, soru::self_update::How::ReleaseArchive);
    assert_eq!(s.installed(), fake_soru(CURRENT));

    // The `--json` shape (`ok` and `command` come from the CLI, as for every command).
    let json = serde_json::to_value(&report).unwrap();
    let keys: Vec<&str> = json
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["current", "how", "latest", "path", "status"]);
    assert_eq!(json["status"], "available");
    assert_eq!(json["how"], "release-archive");
}

#[test]
fn the_release_archive_replaces_soru() {
    let s = Setup::new(&[CURRENT, NEWER]);
    s.release(&fake_soru(NEWER), None);
    let report = soru::self_update(&s.options(false, false), &mut Quiet).unwrap();
    assert_eq!(report.status, soru::self_update::Status::Updated);
    assert_eq!(report.latest, NEWER);
    assert_eq!(s.installed(), fake_soru(NEWER));
    s.alone();
}

#[test]
fn a_download_that_does_not_match_its_checksum_changes_nothing() {
    let s = Setup::new(&[CURRENT, NEWER]);
    s.release(&fake_soru(NEWER), Some(&"0".repeat(64)));
    let e = soru::self_update(&s.options(false, false), &mut Quiet).unwrap_err();
    assert_eq!(e.code, Code::UpdateFailed);
    assert!(e.message.contains("checksum"), "{e}");
    assert_eq!(s.installed(), fake_soru(CURRENT));
    s.alone();
}

#[test]
fn a_release_without_this_machine_build_changes_nothing() {
    let s = Setup::new(&[CURRENT, NEWER]);
    let e = soru::self_update(&s.options(false, false), &mut Quiet).unwrap_err();
    assert_eq!(e.code, Code::UpdateFailed);
    assert!(e.message.contains("(yet)"), "{e}");
    assert!(e.hint.unwrap().contains("cargo install soru --locked"));
    assert_eq!(s.installed(), fake_soru(CURRENT));
}

#[test]
fn a_new_soru_that_says_the_wrong_version_is_not_installed() {
    let s = Setup::new(&[CURRENT, NEWER]);
    s.release(&fake_soru("0.0.1"), None);
    let e = soru::self_update(&s.options(false, false), &mut Quiet).unwrap_err();
    assert_eq!(e.code, Code::UpdateFailed);
    assert!(e.message.contains("soru 0.0.1"), "{e}");
    assert_eq!(s.installed(), fake_soru(CURRENT));
    s.alone();
}

#[test]
fn an_index_that_does_not_answer_is_a_network_failure() {
    let s = Setup::new(&[CURRENT]);
    let mut options = s.options(false, false);
    options.index = Some(format!("{}/nothing-here", s.server.url));
    let e = soru::self_update(&options, &mut Quiet).unwrap_err();
    assert_eq!(e.code, Code::Network);
    assert_eq!(s.installed(), fake_soru(CURRENT));
}

/// A fake `cargo` that writes what it was asked into `cargo.log`, and installs `NEWER` (or
/// fails, with `fail`).
fn fake_cargo(s: &Setup, fail: bool) -> PathBuf {
    let log = s.path_dir.join("cargo.log");
    let install = if fail {
        "exit 101".to_string()
    } else {
        format!(
            "printf '%s\\n' \"#!/bin/sh\" \"echo 'soru {NEWER}'\" > '{}'",
            s.exe.display()
        )
    };
    executable(
        &s.path_dir.join("cargo"),
        &format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\necho 'cargo says hi'\n{install}\n",
            log.display()
        ),
    );
    log
}

#[test]
fn in_cargo_bin_it_runs_cargo_install() {
    let s = Setup::new(&[CURRENT, NEWER]);
    let log = fake_cargo(&s, false);
    let report = soru::self_update(&s.options(false, true), &mut Quiet).unwrap();
    assert_eq!(report.how, soru::self_update::How::CargoInstall);
    assert_eq!(report.status, soru::self_update::Status::Updated);
    assert_eq!(
        fs::read_to_string(log).unwrap(),
        format!("install --locked soru@{NEWER}\n")
    );
    assert_eq!(s.installed(), fake_soru(NEWER));
}

#[test]
fn with_cargo_binstall_it_runs_binstall() {
    let s = Setup::new(&[CURRENT, NEWER]);
    let log = fake_cargo(&s, false);
    executable(&s.path_dir.join("cargo-binstall"), "#!/bin/sh\nexit 0\n");
    let report = soru::self_update(&s.options(false, true), &mut Quiet).unwrap();
    assert_eq!(report.how, soru::self_update::How::CargoBinstall);
    assert_eq!(
        fs::read_to_string(log).unwrap(),
        format!("binstall --no-confirm soru@{NEWER}\n")
    );
}

#[test]
fn a_cargo_that_fails_is_an_update_failure() {
    let s = Setup::new(&[CURRENT, NEWER]);
    fake_cargo(&s, true);
    let e = soru::self_update(&s.options(false, true), &mut Quiet).unwrap_err();
    assert_eq!(e.code, Code::UpdateFailed);
    assert_eq!(s.installed(), fake_soru(CURRENT));

    // And without cargo on PATH at all.
    fs::remove_file(s.path_dir.join("cargo")).unwrap();
    let e = soru::self_update(&s.options(false, true), &mut Quiet).unwrap_err();
    assert_eq!(e.code, Code::UpdateFailed);
    assert!(e.message.contains("cargo isn't on PATH"), "{e}");
}
