//! A folder's tracking state, kept in `<dir>/.soru/`.
//!
//! - `config.toml`: the saved target, so a bare `soru push`, `pull` or `status` knows where to go.
//! - `state.toml`: the upstream commit the folder last synced with, the files it held then, and
//!   any conflicts left by `soru pull --merge`.
//! - `theirs/<path>`: upstream's copy of a conflicted binary file.
//!
//! `.soru/` is never pushed. A folder without state behaves exactly like v0.1.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::engine::{Entry, Files, Oid};
use crate::exit::{Code, Failure, Result};
use crate::target::Target;

/// The folder inside a tracked folder that holds soru's files.
pub const DIR: &str = ".soru";

/// The state format this soru reads and writes.
pub const VERSION: u32 = 1;

/// Where a tracked folder pushes to and pulls from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub remote: String,
    pub branch: String,
    pub path: String,
}

impl Config {
    /// The saved target. A relative local path saved by an older soru is taken from the current
    /// folder, as the native engine always did; the next push or pull saves it absolute.
    pub fn target(&self) -> Target {
        Target {
            remote: self.remote.clone(),
            branch: Some(self.branch.clone()),
            path: self.path.clone(),
        }
        .anchored()
    }

    /// Whether `target` names this config's place. A target without a branch matches any.
    pub fn matches(&self, target: &Target) -> bool {
        crate::target::anchor_remote(&self.remote) == crate::target::anchor_remote(&target.remote)
            && self.path == target.path
            && target.branch.as_ref().is_none_or(|b| *b == self.branch)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub mode: String,
    pub oid: String,
}

/// What the folder last pushed to a review branch (`--branch`, `--pr`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Side {
    /// The commit soru pushed to that branch.
    pub base: String,
    #[serde(default)]
    pub files: BTreeMap<String, FileEntry>,
}

/// What the folder held at its last sync with upstream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub version: u32,
    /// The upstream commit the folder last synced with.
    pub base: String,
    /// Paths left in conflict by `soru pull --merge`, until they're resolved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<String>,
    /// Path (relative to the folder) to mode and object id.
    #[serde(default)]
    pub files: BTreeMap<String, FileEntry>,
    /// Review branches this folder has pushed to, and what it pushed there last. Separate from
    /// `base` and `files`, which track the target branch.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub branches: BTreeMap<String, Side>,
}

fn entries(files: &Files) -> BTreeMap<String, FileEntry> {
    files
        .iter()
        .map(|(path, e)| {
            let entry = FileEntry {
                mode: e.mode.clone(),
                oid: e.oid.to_string(),
            };
            (path.clone(), entry)
        })
        .collect()
}

fn files_of(entries: &BTreeMap<String, FileEntry>) -> Files {
    entries
        .iter()
        .map(|(path, f)| (path.clone(), Entry::from_mode(&f.mode, Oid::new(&f.oid))))
        .collect()
}

impl State {
    pub fn new(base: &Oid, files: &Files, conflicts: Vec<String>) -> Self {
        Self {
            version: VERSION,
            base: base.to_string(),
            conflicts,
            files: entries(files),
            branches: BTreeMap::new(),
        }
    }

    /// Keep the review-branch records of `previous` (a new sync with the target branch
    /// doesn't change what was pushed for review).
    pub fn keeping_branches(mut self, previous: Option<&State>) -> Self {
        if let Some(previous) = previous {
            self.branches = previous.branches.clone();
        }
        self
    }

    /// The files as engine entries.
    pub fn files(&self) -> Files {
        files_of(&self.files)
    }

    /// What the folder last pushed to review branch `branch`.
    pub fn branch_files(&self, branch: &str) -> Option<Files> {
        self.branches.get(branch).map(|side| files_of(&side.files))
    }

    pub fn record_branch(&mut self, branch: &str, base: &Oid, files: &Files) {
        let side = Side {
            base: base.to_string(),
            files: entries(files),
        };
        self.branches.insert(branch.to_string(), side);
    }
}

fn dir_of(folder: &Path) -> PathBuf {
    folder.join(DIR)
}

/// Where upstream's copy of a conflicted binary file goes.
pub fn theirs_path(folder: &Path, path: &str) -> PathBuf {
    dir_of(folder).join("theirs").join(path)
}

fn read(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Failure::io("read", path, &e)),
    }
}

fn parse<T: for<'de> Deserialize<'de>>(path: &Path, text: &str) -> Result<T> {
    toml::from_str(text).map_err(|e| {
        Failure::coded(Code::State, format!("couldn't read {}", path.display()))
            .with_details(e.to_string().lines().map(String::from))
            .with_hint(format!(
                "fix the file, or delete {} to stop tracking this folder",
                path.parent().unwrap_or(path).display()
            ))
    })
}

pub fn load_config(folder: &Path) -> Result<Option<Config>> {
    let path = dir_of(folder).join("config.toml");
    read(&path)?.map(|text| parse(&path, &text)).transpose()
}

pub fn load_state(folder: &Path) -> Result<Option<State>> {
    let path = dir_of(folder).join("state.toml");
    let Some(text) = read(&path)? else {
        return Ok(None);
    };
    #[derive(Deserialize)]
    struct Versioned {
        version: u32,
    }
    let versioned: Versioned = parse(&path, &text)?;
    if versioned.version != VERSION {
        return Err(Failure::coded(
            Code::State,
            format!(
                "{} is version {}, and this soru only reads version {VERSION}",
                path.display(),
                versioned.version
            ),
        )
        .with_hint("update soru, or delete .soru/ to stop tracking this folder"));
    }
    parse(&path, &text).map(Some)
}

/// Write a file atomically (write a temp file, then rename over). A `private` file is
/// readable only by its owner from the moment it exists.
fn write(path: &Path, text: &str, private: bool) -> Result<()> {
    use std::io::Write as _;
    let tmp = path.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    options
        .open(&tmp)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .and_then(|()| fs::rename(&tmp, path))
        .map_err(|e| Failure::io("write", path, &e))
}

/// Save config and state. Also keeps `.soru/` out of any git repository the folder sits in.
pub fn save(folder: &Path, config: &Config, state: &State) -> Result<()> {
    let dir = dir_of(folder);
    fs::create_dir_all(&dir).map_err(|e| Failure::io("create", &dir, &e))?;
    let header = "# soru's record of this folder. Machine-written: edit config.toml, not this.\n";
    let config_text = toml::to_string(config).expect("config serializes");
    let state_text = toml::to_string(state).expect("state serializes");
    // The remote's address is saved as given, so the next push can use it. If it holds a
    // password, the file is the owner's alone.
    let private = crate::secret::Secret::of(&config.remote).is_some();
    write(&dir.join("config.toml"), &config_text, private)?;
    write(
        &dir.join("state.toml"),
        &format!("{header}{state_text}"),
        false,
    )?;
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        write(&ignore, "*\n", false)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Kind;
    use crate::testutil::TempDir;

    fn config() -> Config {
        Config {
            remote: "https://github.com/o/r.git".into(),
            branch: "main".into(),
            path: "data/reports".into(),
        }
    }

    #[test]
    fn round_trip() {
        let tmp = TempDir::new("state");
        assert_eq!(load_config(tmp.path()).unwrap(), None);
        assert_eq!(load_state(tmp.path()).unwrap(), None);

        let mut files = Files::new();
        files.insert(
            "my file.txt".into(),
            Entry::from_mode("100644", Oid::new("aa")),
        );
        files.insert("run.sh".into(), Entry::from_mode("100755", Oid::new("bb")));
        let mut state = State::new(&Oid::new("c0ffee"), &files, vec!["run.sh".into()]);
        state.record_branch("soru/data/reports", &Oid::new("beef"), &files);
        save(tmp.path(), &config(), &state).unwrap();

        assert_eq!(load_config(tmp.path()).unwrap(), Some(config()));
        let loaded = load_state(tmp.path()).unwrap().unwrap();
        assert_eq!(loaded, state);
        assert_eq!(loaded.files(), files);
        assert_eq!(loaded.files()["run.sh"].kind, Kind::Blob);
        assert_eq!(
            loaded.branch_files("soru/data/reports"),
            Some(files.clone())
        );
        assert_eq!(loaded.branch_files("other"), None);
        assert_eq!(
            fs::read_to_string(tmp.join(".soru/.gitignore")).unwrap(),
            "*\n"
        );
    }

    #[test]
    fn unknown_version_is_an_error() {
        let tmp = TempDir::new("state-version");
        fs::create_dir_all(tmp.join(".soru")).unwrap();
        fs::write(tmp.join(".soru/state.toml"), "version = 99\nbase = \"x\"\n").unwrap();
        let err = load_state(tmp.path()).unwrap_err();
        assert!(err.message.contains("version 99"), "{err}");
    }

    #[test]
    fn broken_toml_says_how_to_recover() {
        let tmp = TempDir::new("state-broken");
        fs::create_dir_all(tmp.join(".soru")).unwrap();
        fs::write(tmp.join(".soru/config.toml"), "remote = \n").unwrap();
        let err = load_config(tmp.path()).unwrap_err();
        assert!(err.hint.unwrap().contains("stop tracking"));
    }

    #[test]
    fn config_matching() {
        let c = config();
        let mut t = c.target();
        assert!(c.matches(&t));
        t.branch = None;
        assert!(c.matches(&t));
        t.branch = Some("dev".into());
        assert!(!c.matches(&t));
        t.branch = None;
        t.path = "elsewhere".into();
        assert!(!c.matches(&t));
    }

    /// A relative path saved by an older soru reads from the current folder, and matches the
    /// same place given either way.
    #[test]
    fn a_saved_relative_remote_is_anchored() {
        let c = Config {
            remote: "./remote.git".into(),
            ..config()
        };
        let t = c.target();
        assert!(Path::new(&t.remote).is_absolute(), "{}", t.remote);
        assert!(c.matches(&t));
        let given = Target {
            remote: "./remote.git".into(),
            branch: None,
            path: c.path.clone(),
        };
        assert!(c.matches(&given));
    }
}
