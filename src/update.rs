//! The update check behind `soru --version`: the newest release on crates.io, read from the
//! sparse index (the file cargo itself reads), compared with this build.

use std::time::Duration;

/// soru's entry in the crates.io sparse index: one JSON line per published version.
pub const INDEX: &str = "https://index.crates.io/so/ru/soru";

/// Set to anything but empty or `0` to skip the check.
pub const OPT_OUT: &str = "SORU_NO_UPDATE_CHECK";

/// The newest stable release, when it's newer than this build. `None` when the check is turned
/// off, the index can't be reached within two seconds, or this build is already the newest.
pub fn available() -> Option<String> {
    let off = std::env::var(OPT_OUT).is_ok_and(|v| !v.is_empty() && v != "0");
    if off {
        return None;
    }
    check(env!("CARGO_PKG_VERSION"), INDEX)
}

/// How this build stands against crates.io, for `soru doctor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// Nothing newer is published.
    Newest,
    /// This stable release is newer.
    Behind(String),
    /// The check is turned off, or the index didn't answer.
    Unknown,
}

/// Like [`available`], but telling "the newest" from "couldn't tell".
pub fn standing() -> Standing {
    let off = std::env::var(OPT_OUT).is_ok_and(|v| !v.is_empty() && v != "0");
    let index = if off { None } else { read(INDEX) };
    match index {
        None => Standing::Unknown,
        Some(index) => match newer(env!("CARGO_PKG_VERSION"), &index) {
            Some(latest) => Standing::Behind(latest),
            None => Standing::Newest,
        },
    }
}

/// The newest stable version in the index at `url`, when it's newer than `current`.
pub fn check(current: &str, url: &str) -> Option<String> {
    newer(current, &read(url)?)
}

/// The index file at `url`, when it answers within two seconds.
fn read(url: &str) -> Option<String> {
    fetch(url, Duration::from_secs(2)).ok()
}

/// The text at `url`, or why it couldn't be read.
pub(crate) fn fetch(url: &str, timeout: Duration) -> Result<String, String> {
    let response = client(timeout)?
        .get(url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| describe(&e))?;
    response.text().map_err(|e| describe(&e))
}

/// An HTTP client that says it's soru.
pub(crate) fn client(timeout: Duration) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(concat!(
            "soru/",
            env!("CARGO_PKG_VERSION"),
            " (https://github.com/anistark/soru)"
        ))
        .connect_timeout(timeout.min(Duration::from_secs(10)))
        .timeout(timeout)
        .build()
        .map_err(|e| describe(&e))
}

/// A reqwest error with its causes, which carry the useful part ("connection refused").
pub(crate) fn describe(e: &reqwest::Error) -> String {
    let mut text = e.to_string();
    let mut source = std::error::Error::source(e);
    while let Some(cause) = source {
        text.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    text
}

/// The newest stable, not yanked version in an index file, when it's newer than `current`.
pub(crate) fn newer(current: &str, index: &str) -> Option<String> {
    let current = Version::parse(current)?;
    let latest = newest_version(index)?;
    (latest > current).then(|| latest.to_string())
}

/// The newest stable, not yanked version in an index file. `None` when it lists none.
pub(crate) fn newest(index: &str) -> Option<String> {
    newest_version(index).map(|v| v.to_string())
}

fn newest_version(index: &str) -> Option<Version> {
    index
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|entry| entry["yanked"] != true)
        .filter_map(|entry| Version::parse(entry["vers"].as_str()?))
        .filter(|v| !v.pre)
        .max()
}

/// `major.minor.patch`, and whether it's a pre-release (`-…`). Build metadata (`+…`) is ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: bool,
}

impl Version {
    fn parse(text: &str) -> Option<Version> {
        let text = text.split('+').next()?;
        let (core, pre) = match text.split_once('-') {
            Some((core, _)) => (core, true),
            None => (text, false),
        };
        let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
        let version = Version {
            major: parts.next()??,
            minor: parts.next()??,
            patch: parts.next()??,
            pre,
        };
        parts.next().is_none().then_some(version)
    }
}

impl Ord for Version {
    /// A pre-release comes before its release (`1.0.0-rc.1` < `1.0.0`). Two pre-releases of
    /// the same version count as equal: the check only offers stable releases.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.major, self.minor, self.patch, !self.pre).cmp(&(
            other.major,
            other.minor,
            other.patch,
            !other.pre,
        ))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX_FILE: &str = r#"{"name":"soru","vers":"0.5.0","yanked":false}
{"name":"soru","vers":"0.6.0","yanked":false}
{"name":"soru","vers":"0.10.0","yanked":true}
{"name":"soru","vers":"0.7.0-rc.1","yanked":false}
{"name":"soru","vers":"0.6.1","yanked":false}
not json
"#;

    #[test]
    fn offers_the_newest_stable_release() {
        assert_eq!(newer("0.6.0", INDEX_FILE).as_deref(), Some("0.6.1"));
        assert_eq!(newer("0.5.0", INDEX_FILE).as_deref(), Some("0.6.1"));
    }

    #[test]
    fn says_nothing_when_up_to_date_or_ahead() {
        assert_eq!(newer("0.6.1", INDEX_FILE), None);
        assert_eq!(newer("0.7.0", INDEX_FILE), None);
        assert_eq!(newer("0.6.0", ""), None);
        assert_eq!(newer("not a version", INDEX_FILE), None);
    }

    #[test]
    fn a_release_is_newer_than_its_pre_release() {
        assert_eq!(newer("0.6.1-rc.1", INDEX_FILE).as_deref(), Some("0.6.1"));
    }

    #[test]
    fn parses_versions() {
        let v = |s| Version::parse(s);
        assert!(v("1.2.3").is_some_and(|v| !v.pre && v.to_string() == "1.2.3"));
        assert!(v("1.2.3-beta.1+build").is_some_and(|v| v.pre));
        assert!(v("1.2.3+build").is_some_and(|v| !v.pre));
        assert!(v("0.10.0") > v("0.9.9"));
        assert_eq!(v("1.2"), None);
        assert_eq!(v("1.2.3.4"), None);
        assert_eq!(v("1.x.3"), None);
    }

    /// Reads the real index: `cargo test real_index -- --ignored` (needs the network).
    #[test]
    #[ignore]
    fn real_index() {
        assert!(check("0.0.1", INDEX).is_some());
        assert_eq!(check("999.0.0", INDEX), None);
    }
}
