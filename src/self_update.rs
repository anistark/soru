//! `soru self update`: replace this soru with the newest release, the way it was installed.
//! In cargo's bin folder that's `cargo binstall` (or `cargo install` without it). Anywhere
//! else it's this machine's release archive from GitHub, checked against its sha256, tried,
//! and put in place with a rename, so a failure at any step leaves the old soru as it was.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::engine::Scratch;
use crate::exit::{Code, Failure, ISSUES, Result};
use crate::push::Ui;
use crate::update;

/// Where the release workflow puts the archives: `<this>/v<version>/soru-<target>.tar.gz`.
pub const RELEASES: &str = "https://github.com/anistark/soru/releases/download";

/// What to update, and where to look. [`crate::self_update`] fills it in for this soru.
#[derive(Clone, Debug)]
pub struct Request {
    /// Only say whether a newer release is out.
    pub check: bool,
    /// The version running now.
    pub current: String,
    /// soru's entry in the crates.io index.
    pub index: String,
    /// Where the release archives are.
    pub releases: String,
    /// The soru to replace.
    pub exe: PathBuf,
    /// cargo's bin folder (`$CARGO_HOME/bin`), when there is one.
    pub cargo_bin: Option<PathBuf>,
    /// The `PATH` cargo and cargo-binstall are looked up in. `None`: this process's.
    pub path: Option<OsString>,
}

/// How soru updates itself, going by where it's installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum How {
    /// In cargo's bin folder, with cargo-binstall on `PATH`.
    CargoBinstall,
    /// In cargo's bin folder, without cargo-binstall.
    CargoInstall,
    /// Anywhere else: the release archive for this machine.
    ReleaseArchive,
}

impl How {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CargoBinstall => "cargo binstall",
            Self::CargoInstall => "cargo install",
            Self::ReleaseArchive => "the release archive",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    /// Nothing newer is out.
    Newest,
    /// A newer release is out (`--check`, so nothing changed).
    Available,
    /// soru was replaced with the newer release.
    Updated,
}

/// What happened, for the summary.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Report {
    pub status: Status,
    /// The version that ran this command.
    pub current: String,
    /// The newest release on crates.io.
    pub latest: String,
    /// How soru updates (or would update) itself.
    pub how: How,
    /// The soru that was (or would be) replaced.
    pub path: String,
}

pub fn run(req: &Request, ui: &mut dyn Ui) -> Result<Report> {
    let exe = fs::canonicalize(&req.exe).map_err(|e| Failure::io("find", &req.exe, &e))?;
    let how = how(&exe, req);
    let index = update::fetch(&req.index, Duration::from_secs(10)).map_err(|e| {
        Failure::coded(
            Code::Network,
            format!("couldn't read the newest version from {}", req.index),
        )
        .with_details([e])
        .with_hint("check your connection, then run it again")
    })?;
    let Some(newest) = update::newest(&index) else {
        return Err(Failure::coded(
            Code::Network,
            format!("{} lists no releases of soru", req.index),
        )
        .with_hint(format!(
            "crates.io answered with something unexpected: run it again; if it keeps \
             happening, report it at {ISSUES}"
        )));
    };
    let report = |status, latest: &str| Report {
        status,
        current: req.current.clone(),
        latest: latest.to_string(),
        how,
        path: exe.display().to_string(),
    };
    let Some(latest) = update::newer(&req.current, &index) else {
        return Ok(report(Status::Newest, &newest));
    };
    if req.check {
        return Ok(report(Status::Available, &latest));
    }
    match how {
        How::ReleaseArchive => from_release(req, &exe, &latest, ui)?,
        How::CargoBinstall | How::CargoInstall => with_cargo(req, how, &exe, &latest, ui)?,
    }
    Ok(report(Status::Updated, &latest))
}

/// cargo installed it when it sits in cargo's bin folder.
fn how(exe: &Path, req: &Request) -> How {
    let bin = req
        .cargo_bin
        .as_ref()
        .and_then(|b| fs::canonicalize(b).ok());
    if bin.is_none() || exe.parent() != bin.as_deref() {
        return How::ReleaseArchive;
    }
    match find("cargo-binstall", req.path.as_ref()) {
        Some(_) => How::CargoBinstall,
        None => How::CargoInstall,
    }
}

/// `program` on `path` (or this process's `PATH`), when it's there and executable.
fn find(program: &str, path: Option<&OsString>) -> Option<PathBuf> {
    let path = path.cloned().or_else(|| std::env::var_os("PATH"))?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| executable(candidate))
}

fn executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// `cargo binstall` or `cargo install` of exactly `latest`. cargo's output goes to stderr, so
/// stdout stays the summary (or the `--json` object).
fn with_cargo(req: &Request, how: How, exe: &Path, latest: &str, ui: &mut dyn Ui) -> Result<()> {
    let Some(cargo) = find("cargo", req.path.as_ref()) else {
        return Err(Failure::coded(
            Code::UpdateFailed,
            format!(
                "soru is in cargo's bin folder ({}), but cargo isn't on PATH",
                exe.parent().unwrap_or(exe).display()
            ),
        )
        .with_hint("put cargo on PATH (it's in the same folder), then run it again"));
    };
    let spec = format!("soru@{latest}");
    let args = match how {
        How::CargoBinstall => ["binstall", "--no-confirm", &spec],
        _ => ["install", "--locked", &spec],
    };
    let line = format!("cargo {}", args.join(" "));
    ui.info(&format!("updating {} to {latest}: {line}", req.current));
    let mut command = Command::new(&cargo);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(std::io::stderr()));
    if let Some(path) = &req.path {
        command.env("PATH", path);
    }
    let status = command.status().map_err(|e| {
        Failure::coded(Code::UpdateFailed, format!("couldn't run {line}: {e}"))
            .with_hint("check that cargo works (`cargo --version`), then run it again")
    })?;
    if !status.success() {
        return Err(
            Failure::coded(Code::UpdateFailed, format!("{line} failed ({status})"))
                .with_hint("cargo's output is above: fix what it says, then run it again"),
        );
    }
    let says = version_of(exe)?;
    if says != format!("soru {latest}") {
        return Err(Failure::coded(
            Code::UpdateFailed,
            format!("{line} finished, but {} says `{says}`", exe.display()),
        )
        .with_hint(format!(
            "cargo may have installed it somewhere else (CARGO_INSTALL_ROOT): run `{line}` \
             yourself and check `which soru`"
        )));
    }
    Ok(())
}

/// The release archive for this machine: downloaded, checked against its `.sha256`, unpacked,
/// run once, then renamed over `exe`.
fn from_release(req: &Request, exe: &Path, latest: &str, ui: &mut dyn Ui) -> Result<()> {
    let Some(target) = target() else {
        return Err(Failure::coded(
            Code::UpdateFailed,
            format!(
                "there's no release build for this machine ({} on {})",
                std::env::consts::OS,
                std::env::consts::ARCH
            ),
        )
        .with_hint("update with `cargo install soru --locked`"));
    };
    let name = format!("soru-{target}");
    let url = format!(
        "{}/v{latest}/{name}.tar.gz",
        req.releases.trim_end_matches('/')
    );
    ui.info(&format!("updating {} to {latest}: {url}", req.current));
    let archive = download(&url, latest)?;
    let sums = download(&format!("{url}.sha256"), latest)?;
    let expected = String::from_utf8_lossy(&sums)
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let actual = sha256(&archive)?;
    if expected != actual {
        return Err(Failure::coded(
            Code::UpdateFailed,
            format!("{name}.tar.gz doesn't match its checksum"),
        )
        .with_details([format!("expected {expected}"), format!("got      {actual}")])
        .with_hint(format!(
            "nothing was changed: run it again; if it keeps happening, report it at {ISSUES}"
        )));
    }

    let scratch = Scratch::create()?;
    let tarball = scratch.path.join(format!("{name}.tar.gz"));
    fs::write(&tarball, &archive)
        .map_err(|e| Failure::scratch(&format!("write {}", tarball.display()), &e))?;
    let unpacked = Command::new("tar")
        .arg("-xzf")
        .arg(&tarball)
        .arg("-C")
        .arg(&scratch.path)
        .stdin(Stdio::null())
        .output();
    let unpacked = match unpacked {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
        Err(e) => Err(format!("couldn't run tar: {e}")),
    };
    if let Err(why) = unpacked {
        return Err(
            Failure::coded(Code::UpdateFailed, format!("couldn't unpack {name}.tar.gz"))
                .with_details([why])
                .with_hint("nothing was changed: check that `tar` works, then run it again"),
        );
    }
    let new = scratch.path.join(&name).join("soru");
    let says = version_of(&new)?;
    if says != format!("soru {latest}") {
        return Err(Failure::coded(
            Code::UpdateFailed,
            format!("the soru in {name}.tar.gz says `{says}`, not `soru {latest}`"),
        )
        .with_hint(format!("nothing was changed: please report it at {ISSUES}")));
    }
    replace(exe, &new)
}

/// The release workflow's targets, by this build's OS and architecture.
fn target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        ("macos", "x86_64") => Some("x86_64-apple-darwin"),
        ("linux", "x86_64") => Some("x86_64-unknown-linux-musl"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-musl"),
        _ => None,
    }
}

fn download(url: &str, latest: &str) -> Result<Vec<u8>> {
    let network = |why: String| {
        Failure::coded(Code::Network, format!("couldn't download {url}"))
            .with_details([why])
            .with_hint("nothing was changed: check your connection, then run it again")
    };
    let client = update::client(Duration::from_secs(300)).map_err(network)?;
    let response = client
        .get(url)
        .send()
        .map_err(|e| network(update::describe(&e)))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(Failure::coded(
            Code::UpdateFailed,
            format!("release v{latest} has no {url} (yet)"),
        )
        .with_hint(
            "the release builds take a few minutes after a version is published: try again \
             later, or update with `cargo install soru --locked`",
        ));
    }
    let response = response
        .error_for_status()
        .map_err(|e| network(update::describe(&e)))?;
    response
        .bytes()
        .map(|b| b.to_vec())
        .map_err(|e| network(update::describe(&e)))
}

fn sha256(bytes: &[u8]) -> Result<String> {
    let mut hasher = gix::hash::hasher(gix::hash::Kind::Sha256);
    hasher.update(bytes);
    hasher
        .try_finalize()
        .map(|id| id.to_hex().to_string())
        .map_err(|e| Failure::bug(format!("couldn't hash the download: {e}")))
}

/// What `<exe> --version` prints, piped (so one line, and no update check).
fn version_of(exe: &Path) -> Result<String> {
    let out = Command::new(exe)
        .arg("--version")
        .env(update::OPT_OUT, "1")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            Failure::coded(
                Code::UpdateFailed,
                format!("couldn't run {} --version: {e}", exe.display()),
            )
            .with_hint(format!(
                "if this soru was replaced, reinstall with `cargo install soru --locked`; \
                 otherwise nothing was changed. Report it at {ISSUES}"
            ))
        })?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Put `new` where `exe` is: a copy next to it, then a rename over it, so `exe` is always
/// either the old soru or the new one.
fn replace(exe: &Path, new: &Path) -> Result<()> {
    let dir = exe.parent().unwrap_or(Path::new("."));
    let staged = dir.join(format!(".soru-update-{}", std::process::id()));
    let result = fs::copy(new, &staged).and_then(|_| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))?;
        }
        fs::rename(&staged, exe)
    });
    if let Err(e) = result {
        let _ = fs::remove_file(&staged);
        let hint = if e.kind() == std::io::ErrorKind::PermissionDenied {
            format!(
                "nothing was changed: your user can't write {}. Run `sudo soru self update`, \
                 or install soru in a folder you own",
                dir.display()
            )
        } else {
            "nothing was changed: run it again".to_string()
        };
        return Err(Failure::coded(
            Code::UpdateFailed,
            format!("couldn't replace {}: {e}", exe.display()),
        )
        .with_hint(hint));
    }
    Ok(())
}
