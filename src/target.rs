//! Push targets: `<remote>[@<branch>]:<path>`.
//!
//! Rules:
//! - `<path>` is everything after the last `:`; relative, no empty/`.`/`..` segments, not the root.
//! - The branch separator is the first `@` whose prefix (minus any `scheme://`) contains a `/`,
//!   which skips `git@` / `user@` in URLs and allows `/` in branch names.
//! - `owner/repo` (no scheme, user or host) expands to `https://<host>/owner/repo.git`, where
//!   `<host>` is `SORU_DEFAULT_HOST` (default `github.com`).
//! - The remote must name a repository (contain a `/`).

use std::fmt;
use std::str::FromStr;

/// The host `owner/repo` expands to unless `SORU_DEFAULT_HOST` says otherwise.
pub const DEFAULT_HOST: &str = "github.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// Git URL (or local path) of the repository to push to.
    pub remote: String,
    /// Branch to push to. `None` means the remote's default branch.
    pub branch: Option<String>,
    /// Folder inside the repository, `/`-separated, never empty.
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetError {
    MissingPath,
    MissingRemote,
    NotARepository(String),
    BadBranch(String),
    BadPath(String),
    BadHost(String),
}

/// What a target looks like, for hints.
pub const EXAMPLE: &str = "a target is <remote>[@<branch>]:<path>, for example \
    anistark/soru@main:docs or git@github.com:anistark/soru.git:docs";

/// What a branch name can't be, for hints.
pub const BRANCH_RULES: &str = "a branch name has no spaces, `..`, `~`, `^`, `:`, `?`, `*`, `[` \
    or `\\`, doesn't start with `-` or `/`, and doesn't end with `/`, `.` or `.lock`";

impl fmt::Display for TargetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingPath => {
                write!(f, "missing `:<path>`; expected <remote>[@<branch>]:<path>")
            }
            Self::MissingRemote => write!(f, "missing remote; expected <remote>[@<branch>]:<path>"),
            Self::NotARepository(remote) => write!(
                f,
                "`{remote}` doesn't name a repository; did you forget the `:<path>` at the end?"
            ),
            Self::BadBranch(why) => write!(f, "bad branch: {why}"),
            Self::BadPath(why) => write!(f, "bad path: {why}"),
            Self::BadHost(host) => write!(
                f,
                "SORU_DEFAULT_HOST=`{host}` isn't a host name; use something like `gitlab.com`"
            ),
        }
    }
}

impl std::error::Error for TargetError {}

impl FromStr for Target {
    type Err = TargetError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let host = std::env::var("SORU_DEFAULT_HOST").ok();
        let host = host.as_deref().filter(|h| !h.is_empty());
        parse_with_host(input, host.unwrap_or(DEFAULT_HOST))
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.branch {
            Some(branch) => write!(f, "{}@{}:{}", self.remote, branch, self.path),
            None => write!(f, "{}:{}", self.remote, self.path),
        }
    }
}

impl Target {
    /// The same target with a relative local path as its remote made absolute against the
    /// current folder. git runs inside soru's scratch repository, so `./repo.git` would be
    /// looked up there instead of where the command ran.
    pub fn anchored(mut self) -> Self {
        self.remote = anchor_remote(&self.remote);
        self
    }
}

/// A remote that is a relative local path, made absolute against the current folder. URLs,
/// `host:path` addresses and absolute paths come back as they are.
pub fn anchor_remote(remote: &str) -> String {
    if !is_relative_path(remote) {
        return remote.to_string();
    }
    match std::path::absolute(remote) {
        Ok(path) => path.to_string_lossy().into_owned(),
        Err(_) => remote.to_string(),
    }
}

/// Git's rule for a local path: no `scheme://`, and no `:` before the first `/` (that would be
/// an scp-like `host:path`).
fn is_relative_path(remote: &str) -> bool {
    if remote.contains("://") {
        return false;
    }
    if let Some(colon) = remote.find(':')
        && remote.find('/').is_none_or(|slash| colon < slash)
    {
        return false;
    }
    !std::path::Path::new(remote).is_absolute()
}

/// Parse with `owner/repo` expanding to GitHub.
#[cfg(test)]
pub fn parse(input: &str) -> Result<Target, TargetError> {
    parse_with_host(input, DEFAULT_HOST)
}

/// Parse with `owner/repo` expanding to `https://<host>/owner/repo.git`.
pub fn parse_with_host(input: &str, host: &str) -> Result<Target, TargetError> {
    let input = input.trim();
    let (head, raw_path) = input.rsplit_once(':').ok_or(TargetError::MissingPath)?;
    if raw_path.trim().is_empty() {
        return Err(TargetError::MissingPath);
    }
    let path = normalize_path(raw_path)?;

    let (remote, branch) = split_branch(head);
    if remote.is_empty() {
        return Err(TargetError::MissingRemote);
    }
    if !strip_scheme(remote).contains('/') {
        return Err(TargetError::NotARepository(remote.to_string()));
    }
    if let Some(branch) = &branch {
        validate_branch(branch)?;
    }

    Ok(Target {
        remote: expand_shorthand(remote, host)?,
        branch,
        path,
    })
}

fn strip_scheme(s: &str) -> &str {
    s.split_once("://").map_or(s, |(_, rest)| rest)
}

fn split_branch(head: &str) -> (&str, Option<String>) {
    for (i, _) in head.match_indices('@') {
        if strip_scheme(&head[..i]).contains('/') {
            return (&head[..i], Some(head[i + 1..].to_string()));
        }
    }
    (head, None)
}

fn expand_shorthand(remote: &str, host: &str) -> Result<String, TargetError> {
    let is_name = |s: &str| {
        s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    match remote.split_once('/') {
        Some((owner, repo)) if is_name(owner) && is_name(repo) => {
            let host_ok = host
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
                && host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':'));
            if !host_ok {
                return Err(TargetError::BadHost(host.to_string()));
            }
            let repo = repo.strip_suffix(".git").unwrap_or(repo);
            Ok(format!("https://{host}/{owner}/{repo}.git"))
        }
        _ => Ok(remote.to_string()),
    }
}

fn validate_branch(branch: &str) -> Result<(), TargetError> {
    let why = if branch.is_empty() {
        "it is empty"
    } else if branch.starts_with('-') {
        "it can't start with `-`"
    } else if branch.contains("..") {
        "it can't contain `..`"
    } else if branch.chars().any(|c| c.is_whitespace() || c.is_control()) {
        "it can't contain spaces"
    } else {
        return Ok(());
    };
    Err(TargetError::BadBranch(format!("`{branch}`: {why}")))
}

fn normalize_path(raw: &str) -> Result<String, TargetError> {
    let path = raw.trim().trim_matches('/');
    if path.is_empty() {
        return Err(TargetError::BadPath(
            "the repository root can't be a target; name a folder".into(),
        ));
    }
    if path.contains('\\') {
        return Err(TargetError::BadPath(format!("`{raw}`: use `/`, not `\\`")));
    }
    if path.chars().any(char::is_control) {
        return Err(TargetError::BadPath(format!(
            "`{}`: it can't contain control characters",
            raw.escape_debug()
        )));
    }
    for segment in path.split('/') {
        let why = match segment {
            "" => "it has an empty segment (`//`)",
            "." | ".." => "it can't contain `.` or `..`",
            ".git" => "Git can't store a `.git` folder",
            _ => continue,
        };
        return Err(TargetError::BadPath(format!("`{raw}`: {why}")));
    }
    Ok(path.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn ok(input: &str) -> (String, Option<String>, String) {
        let t = parse(input).unwrap_or_else(|e| panic!("{input}: {e}"));
        (t.remote, t.branch, t.path)
    }

    fn some(s: &str) -> Option<String> {
        Some(s.to_string())
    }

    #[test]
    fn github_shorthand() {
        assert_eq!(
            ok("anistark/soru:docs"),
            (
                "https://github.com/anistark/soru.git".into(),
                None,
                "docs".into()
            )
        );
        assert_eq!(
            ok("anistark/soru@main:docs/api"),
            (
                "https://github.com/anistark/soru.git".into(),
                some("main"),
                "docs/api".into()
            )
        );
        assert_eq!(
            ok("anistark/soru.git:x").0,
            "https://github.com/anistark/soru.git"
        );
    }

    #[test]
    fn relative_local_remotes_are_anchored() {
        let here = std::env::current_dir().unwrap();
        for relative in ["./repo.git", "../up/repo.git", "a/b/repo.git"] {
            let anchored = anchor_remote(relative);
            assert!(
                Path::new(&anchored).is_absolute(),
                "{relative} -> {anchored}"
            );
            assert!(anchored.starts_with(here.to_str().unwrap()), "{anchored}");
            assert!(anchored.ends_with("repo.git"), "{anchored}");
        }
        for kept in [
            "/srv/git/repo.git",
            "file:///srv/git/repo.git",
            "https://github.com/anistark/soru.git",
            "ssh://git@example.com/repo.git",
            "git@github.com:anistark/soru.git",
            "host:dir/repo.git",
        ] {
            assert_eq!(anchor_remote(kept), kept);
        }
        let t = parse("./repo.git@main:docs").unwrap().anchored();
        assert!(Path::new(&t.remote).is_absolute());
        assert_eq!(
            (t.branch.as_deref(), t.path.as_str()),
            (Some("main"), "docs")
        );
    }

    #[test]
    fn scp_style_with_branch_containing_slash() {
        assert_eq!(
            ok("git@github.com:anistark/soru.git@release/1.x:site"),
            (
                "git@github.com:anistark/soru.git".into(),
                some("release/1.x"),
                "site".into()
            )
        );
    }

    #[test]
    fn scp_style_without_branch() {
        assert_eq!(
            ok("git@github.com:anistark/soru.git:site"),
            (
                "git@github.com:anistark/soru.git".into(),
                None,
                "site".into()
            )
        );
    }

    #[test]
    fn https_url() {
        assert_eq!(
            ok("https://gitlab.com/group/proj@dev:data/reports"),
            (
                "https://gitlab.com/group/proj".into(),
                some("dev"),
                "data/reports".into()
            )
        );
    }

    #[test]
    fn https_url_with_user() {
        assert_eq!(
            ok("https://ani@example.com/team/repo.git:out"),
            (
                "https://ani@example.com/team/repo.git".into(),
                None,
                "out".into()
            )
        );
        assert_eq!(
            ok("https://ani@example.com/team/repo.git@main:out").1,
            some("main")
        );
    }

    #[test]
    fn ssh_url_with_port() {
        assert_eq!(
            ok("ssh://git@host:2222/team/repo.git:out"),
            (
                "ssh://git@host:2222/team/repo.git".into(),
                None,
                "out".into()
            )
        );
    }

    #[test]
    fn file_url_and_local_paths() {
        assert_eq!(
            ok("file:///srv/git/repo.git@main:a/b"),
            (
                "file:///srv/git/repo.git".into(),
                some("main"),
                "a/b".into()
            )
        );
        assert_eq!(ok("../repo.git:a").0, "../repo.git");
        assert_eq!(ok("/srv/git/repo.git:a").0, "/srv/git/repo.git");
    }

    #[test]
    fn path_is_normalised() {
        assert_eq!(ok("o/r:/docs/").2, "docs");
        assert_eq!(ok("o/r: a/b ").2, "a/b");
    }

    #[test]
    fn missing_path_is_reported_not_misread() {
        assert_eq!(parse("anistark/soru"), Err(TargetError::MissingPath));
        assert_eq!(parse("anistark/soru:"), Err(TargetError::MissingPath));
        assert!(matches!(
            parse("git@github.com:anistark/soru"),
            Err(TargetError::NotARepository(_))
        ));
        assert!(matches!(
            parse("https://github.com/anistark/soru"),
            Err(TargetError::NotARepository(_))
        ));
    }

    #[test]
    fn bad_paths() {
        for bad in [
            "o/r:/",
            "o/r:a//b",
            "o/r:a/../b",
            "o/r:./a",
            "o/r:a\\b",
            "o/r:.git/x",
        ] {
            assert!(
                matches!(parse(bad), Err(TargetError::BadPath(_))),
                "{bad} should be rejected"
            );
        }
    }

    #[test]
    fn bad_branches() {
        for bad in ["o/r@:a", "o/r@-x:a", "o/r@a..b:a", "o/r@a b:a"] {
            assert!(
                matches!(parse(bad), Err(TargetError::BadBranch(_))),
                "{bad} should be rejected"
            );
        }
    }

    #[test]
    fn shorthand_follows_the_default_host() {
        assert_eq!(
            parse_with_host("group/proj@dev:out", "gitlab.com")
                .unwrap()
                .remote,
            "https://gitlab.com/group/proj.git"
        );
        assert_eq!(
            parse_with_host("o/r:x", "git.example.com:8443")
                .unwrap()
                .remote,
            "https://git.example.com:8443/o/r.git"
        );
        assert!(matches!(
            parse_with_host("o/r:x", "https://gitlab.com"),
            Err(TargetError::BadHost(_))
        ));
        // Full URLs don't care about the default host, even a bad one.
        assert_eq!(
            parse_with_host("git@gitlab.com:g/p.git:x", "bad host")
                .unwrap()
                .remote,
            "git@gitlab.com:g/p.git"
        );
    }

    #[test]
    fn control_characters_in_paths() {
        assert!(matches!(parse("o/r:a\nb"), Err(TargetError::BadPath(_))));
        assert!(matches!(parse("o/r:a\tb"), Err(TargetError::BadPath(_))));
        assert_eq!(parse("o/r:my reports/ü").unwrap().path, "my reports/ü");
    }

    #[test]
    fn missing_remote() {
        assert_eq!(parse(":docs"), Err(TargetError::MissingRemote));
    }

    #[test]
    fn display_round_trips() {
        for input in ["https://x.org/a/b@main:c/d", "git@x.org:a/b.git:c"] {
            let t = parse(input).unwrap();
            assert_eq!(parse(&t.to_string()).unwrap(), t);
        }
    }
}

/// Properties of the target parser, checked on many random inputs.
#[cfg(test)]
mod props {
    use super::*;
    use proptest::prelude::*;

    /// A name for a path or branch segment: letters, digits and the punctuation git allows,
    /// starting with a letter or digit (so never `.`, `..` or `.git`).
    fn segment() -> impl Strategy<Value = String> {
        "[A-Za-z0-9][A-Za-z0-9._ -]{0,8}".prop_map(|s| s.trim_end().to_string())
    }

    fn remote() -> impl Strategy<Value = (String, String)> {
        ("[a-z][a-z0-9-]{0,8}", "[a-z][a-z0-9_.-]{0,8}").prop_flat_map(|(owner, repo)| {
            let repo = repo.trim_end_matches('.').to_string();
            prop_oneof![
                Just((
                    format!("{owner}/{repo}"),
                    format!("https://github.com/{owner}/{repo}.git")
                )),
                Just((
                    format!("https://example.com/{owner}/{repo}.git"),
                    format!("https://example.com/{owner}/{repo}.git")
                )),
                Just((
                    format!("git@example.com:{owner}/{repo}.git"),
                    format!("git@example.com:{owner}/{repo}.git")
                )),
                Just((
                    format!("ssh://git@example.com:2222/{owner}/{repo}.git"),
                    format!("ssh://git@example.com:2222/{owner}/{repo}.git")
                )),
                Just((
                    format!("file:///srv/{owner}/{repo}.git"),
                    format!("file:///srv/{owner}/{repo}.git")
                )),
            ]
        })
    }

    proptest! {
        /// Whatever is typed, the parser answers: a target or an error, never a panic.
        #[test]
        fn any_input_gets_an_answer(input in "\\PC{0,60}") {
            let _ = parse(&input);
        }

        /// The same for inputs made of the characters the syntax turns on.
        #[test]
        fn any_punctuation_gets_an_answer(input in "[a-z@:/.~\\\\ -]{0,40}") {
            let _ = parse(&input);
        }

        /// A target built from its parts parses back into them, with or without a branch,
        /// and with stray slashes around the path.
        #[test]
        fn a_target_parses_back_into_its_parts(
            (written, expanded) in remote(),
            branch in proptest::option::of(proptest::collection::vec("[a-z0-9][a-z0-9_-]{0,6}", 1..3)),
            path in proptest::collection::vec(segment(), 1..5),
            slashes: (bool, bool),
        ) {
            let branch = branch.map(|parts| parts.join("/"));
            let joined = path.join("/");
            let spelled = format!("{}{joined}{}", if slashes.0 { "/" } else { "" }, if slashes.1 { "/" } else { "" });
            let input = match &branch {
                Some(b) => format!("{written}@{b}:{spelled}"),
                None => format!("{written}:{spelled}"),
            };
            let target = parse(&input);
            prop_assert_eq!(target, Ok(Target { remote: expanded, branch, path: joined }), "{}", input);
        }

        /// A path the parser lets through can't leave the repository's tree or name git's
        /// own folder.
        #[test]
        fn an_accepted_path_is_a_plain_path(input in "[a-zA-Z0-9@:/._\\\\ -]{0,40}") {
            if let Ok(target) = parse(&input) {
                prop_assert!(!target.path.is_empty());
                for part in target.path.split('/') {
                    prop_assert!(!part.is_empty() && part != "." && part != ".." && part != ".git", "{:?} from {:?}", target.path, input);
                }
                prop_assert!(!target.path.contains('\\'));
            }
        }
    }
}
