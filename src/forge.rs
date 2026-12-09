//! Git hosts: web links, and opening pull requests through the host's own CLI (`gh`, `glab`,
//! `tea`). What soru asks a host beyond Git itself (pull requests, branch rules) goes through
//! these CLIs, which hold the user's login.

use std::env;
use std::io::ErrorKind;
use std::process::{Command, Output, Stdio};

use crate::exit::{Failure, Result};

/// Overrides forge detection, for self-hosted instances whose host name doesn't say.
const FORGE_ENV: &str = "SORU_FORGE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forge {
    GitHub,
    GitLab,
    /// Forgejo and Gitea (Codeberg runs Forgejo).
    Forgejo,
}

impl Forge {
    fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "github" => Some(Self::GitHub),
            "gitlab" => Some(Self::GitLab),
            "forgejo" | "gitea" | "codeberg" => Some(Self::Forgejo),
            _ => None,
        }
    }

    fn from_host(host: &str) -> Option<Self> {
        let host = host.to_ascii_lowercase();
        if host.contains("github") {
            Some(Self::GitHub)
        } else if host.contains("gitlab") {
            Some(Self::GitLab)
        } else if ["codeberg", "forgejo", "gitea"]
            .iter()
            .any(|n| host.contains(n))
        {
            Some(Self::Forgejo)
        } else {
            None
        }
    }

    pub fn cli(self) -> &'static str {
        match self {
            Self::GitHub => "gh",
            Self::GitLab => "glab",
            Self::Forgejo => "tea",
        }
    }

    pub fn cli_name(self) -> &'static str {
        match self {
            Self::GitHub => "gh (the GitHub CLI)",
            Self::GitLab => "glab (the GitLab CLI)",
            Self::Forgejo => "tea (the Gitea and Forgejo CLI)",
        }
    }

    pub fn login(self) -> &'static str {
        match self {
            Self::GitHub => "gh auth login",
            Self::GitLab => "glab auth login",
            Self::Forgejo => "tea login add",
        }
    }

    /// What the host calls a pull request.
    pub fn noun(self) -> &'static str {
        match self {
            Self::GitLab => "merge request",
            Self::GitHub | Self::Forgejo => "pull request",
        }
    }
}

/// A repository on a known forge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    pub forge: Forge,
    /// Lowercase host name; empty for local remotes.
    pub host: String,
    /// `owner/repo` (or `group/sub/project`), without `.git`.
    pub path: String,
}

/// Host and repository path from https, ssh, scp-style and file URLs.
pub fn host_and_path(remote: &str) -> Option<(String, String)> {
    let (host, path) = if let Some((_, rest)) = remote.split_once("://") {
        let (authority, path) = rest.split_once('/')?;
        let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        (authority.split(':').next().unwrap_or(""), path)
    } else {
        let rest = remote.rsplit_once('@').map_or(remote, |(_, r)| r);
        rest.split_once(':')?
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    path.contains('/')
        .then(|| (host.to_ascii_lowercase(), path.to_string()))
}

/// The forge a remote lives on: `SORU_FORGE` if set, else guessed from the host name.
pub fn detect(remote: &str) -> Option<Repo> {
    let forced = env::var(FORGE_ENV).ok().and_then(|f| Forge::parse(&f));
    detect_with(remote, forced)
}

fn detect_with(remote: &str, forced: Option<Forge>) -> Option<Repo> {
    let (host, path) = host_and_path(remote)?;
    let forge = forced.or_else(|| Forge::from_host(&host))?;
    Some(Repo { forge, host, path })
}

impl Repo {
    fn web(&self) -> Option<String> {
        (!self.host.is_empty()).then(|| format!("https://{}/{}", self.host, self.path))
    }

    /// A link to `path` on `branch`.
    pub fn tree_link(&self, branch: &str, path: &str) -> Option<String> {
        let web = self.web()?;
        let (branch, path) = (encode(branch), encode(path));
        Some(match self.forge {
            Forge::GitHub => format!("{web}/tree/{branch}/{path}"),
            Forge::GitLab => format!("{web}/-/tree/{branch}/{path}"),
            Forge::Forgejo => format!("{web}/src/branch/{branch}/{path}"),
        })
    }

    /// A link that starts a pull request from `head` into `base` by hand.
    pub fn compare_link(&self, base: &str, head: &str) -> Option<String> {
        let web = self.web()?;
        let (base, head) = (encode(base), encode(head));
        Some(match self.forge {
            Forge::GitHub => format!("{web}/compare/{base}...{head}?expand=1"),
            Forge::GitLab => format!(
                "{web}/-/merge_requests/new?merge_request%5Bsource_branch%5D={head}\
                 &merge_request%5Btarget_branch%5D={base}"
            ),
            Forge::Forgejo => format!("{web}/compare/{base}...{head}"),
        })
    }

    /// The repository as the forge's CLI wants it in `--repo`.
    fn cli_repo(&self) -> String {
        match self.forge {
            Forge::GitHub if !self.host.is_empty() && self.host != "github.com" => {
                format!("{}/{}", self.host, self.path)
            }
            Forge::GitLab if !self.host.is_empty() && self.host != "gitlab.com" => {
                format!("https://{}/{}", self.host, self.path)
            }
            _ => self.path.clone(),
        }
    }
}

/// A web link to `path` on `branch`, for remotes on a known forge.
pub fn tree_link(remote: &str, branch: &str, path: &str) -> Option<String> {
    detect(remote)?.tree_link(branch, path)
}

/// The branch `--pr` pushes to when no `--branch` is given: `soru/<path>`.
pub fn review_branch(path: &str) -> String {
    let slug: String = path
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("soru/{}", slug.replace("..", "-"))
}

pub struct PullRequest<'a> {
    pub head: &'a str,
    pub base: &'a str,
    pub title: &'a str,
    pub body: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opened {
    Created(Option<String>),
    AlreadyOpen(Option<String>),
}

/// Open a pull request from `pr.head` into `pr.base`, unless one is already open.
pub fn open(repo: &Repo, pr: &PullRequest<'_>) -> Result<Opened> {
    let r = repo.cli_repo();
    let f = repo.forge;
    if f == Forge::GitHub {
        let list = run(
            f,
            &[
                "pr", "list", "--repo", &r, "--head", pr.head, "--base", pr.base, "--state",
                "open", "--json", "url", "--jq", ".[0].url",
            ],
        )?;
        if !list.status.success() {
            return Err(cli_failure(f, &list));
        }
        let url = String::from_utf8_lossy(&list.stdout).trim().to_string();
        if !url.is_empty() && url != "null" {
            return Ok(Opened::AlreadyOpen(Some(url)));
        }
    }
    let args: Vec<&str> = match f {
        Forge::GitHub => vec![
            "pr", "create", "--repo", &r, "--head", pr.head, "--base", pr.base, "--title",
            pr.title, "--body", pr.body,
        ],
        Forge::GitLab => vec![
            "mr",
            "create",
            "--repo",
            &r,
            "--source-branch",
            pr.head,
            "--target-branch",
            pr.base,
            "--title",
            pr.title,
            "--description",
            pr.body,
            "--yes",
        ],
        Forge::Forgejo => vec![
            "pulls",
            "create",
            "--repo",
            &r,
            "--head",
            pr.head,
            "--base",
            pr.base,
            "--title",
            pr.title,
            "--description",
            pr.body,
        ],
    };
    let out = run(f, &args)?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if out.status.success() {
        return Ok(Opened::Created(last_url(&text)));
    }
    if text.to_ascii_lowercase().contains("already exists") {
        return Ok(Opened::AlreadyOpen(last_url(&text)));
    }
    Err(cli_failure(f, &out))
}

/// Whether the host's CLI can be used here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cli {
    Missing,
    /// Installed, but not logged in to this host.
    LoggedOut,
    Ready,
}

/// Whether the forge's CLI is installed and logged in to the repository's host. `tea` has no
/// command that says, so an installed `tea` counts as ready.
pub fn cli(repo: &Repo) -> Cli {
    let args: &[&str] = match repo.forge {
        Forge::GitHub | Forge::GitLab if !repo.host.is_empty() => {
            &["auth", "status", "--hostname", &repo.host]
        }
        Forge::GitHub | Forge::GitLab => &["auth", "status"],
        Forge::Forgejo => &["--version"],
    };
    match run(repo.forge, args) {
        Err(_) => Cli::Missing,
        Ok(out) if out.status.success() => Cli::Ready,
        Ok(_) => Cli::LoggedOut,
    }
}

/// What the host says about pushing straight to a branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Protection {
    /// No rule found.
    Open,
    /// A rule says changes come through a pull request.
    NeedsRequest,
    /// Protected, without saying how (the details need admin rights).
    Protected,
    /// The host says this login can't push to it.
    Closed,
    /// Couldn't ask, and why.
    Unknown(String),
}

/// Ask the host's API (through its CLI) how `branch` is protected.
pub fn protection(repo: &Repo, branch: &str) -> Protection {
    let api = |path: &str, jq: Option<&str>| -> std::result::Result<String, String> {
        let mut args = vec!["api", path];
        if !repo.host.is_empty() {
            args.extend(["--hostname", &repo.host]);
        }
        if let Some(jq) = jq {
            args.extend(["--jq", jq]);
        }
        let out = run(repo.forge, &args).map_err(|f| f.message)?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            let said = String::from_utf8_lossy(&out.stderr);
            Err(said
                .lines()
                .next()
                .unwrap_or("it failed")
                .trim()
                .to_string())
        }
    };
    let unknown = |why: String| Protection::Unknown(format!("{} said: {why}", repo.forge.cli()));
    match repo.forge {
        Forge::GitHub => {
            let branches = format!("repos/{}/branches/{}", repo.path, encode(branch));
            let protected = match api(&branches, Some(".protected")) {
                Ok(answer) => answer == "true",
                Err(why) => return unknown(why),
            };
            // Rulesets are separate from classic protection, and readable by anyone.
            let rules = format!("repos/{}/rules/branches/{}", repo.path, encode(branch));
            let rules = api(&rules, Some("[.[].type] | join(\",\")")).unwrap_or_default();
            if rules.split(',').any(|rule| rule == "pull_request") {
                Protection::NeedsRequest
            } else if protected {
                Protection::Protected
            } else {
                Protection::Open
            }
        }
        Forge::GitLab => {
            let project = repo.path.replace('/', "%2F");
            let branch = encode(branch).replace('/', "%2F");
            let path = format!("projects/{project}/repository/branches/{branch}");
            let answer = match api(&path, None) {
                Ok(answer) => answer,
                Err(why) => return unknown(why),
            };
            let Ok(found) = serde_json::from_str::<serde_json::Value>(&answer) else {
                return unknown("something that isn't JSON".into());
            };
            if found["can_push"] == false {
                Protection::Closed
            } else if found["protected"] == true {
                Protection::Protected
            } else {
                Protection::Open
            }
        }
        Forge::Forgejo => {
            Protection::Unknown("soru can't ask Forgejo or Gitea about branch rules".into())
        }
    }
}

fn run(forge: Forge, args: &[&str]) -> Result<Output> {
    Command::new(forge.cli())
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            if e.kind() == ErrorKind::NotFound {
                Failure::error(format!(
                    "opening a {} needs {}, and it isn't installed",
                    forge.noun(),
                    forge.cli_name()
                ))
                .with_hint(format!("install it and run `{}`", forge.login()))
            } else {
                Failure::error(format!("couldn't run {}: {e}", forge.cli()))
                    .with_hint(format!("check that `{} --version` runs", forge.cli()))
            }
        })
}

fn cli_failure(forge: Forge, out: &Output) -> Failure {
    let lines: Vec<String> = String::from_utf8_lossy(&out.stderr)
        .lines()
        .chain(String::from_utf8_lossy(&out.stdout).lines())
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect();
    Failure::error(format!(
        "{} couldn't open the {}",
        forge.cli(),
        forge.noun()
    ))
    .with_details(lines)
    .with_hint(format!(
        "check that you're logged in (`{}`) and can open {}s here",
        forge.login(),
        forge.noun()
    ))
}

/// The last http(s) URL in a CLI's output.
fn last_url(text: &str) -> Option<String> {
    text.split_whitespace()
        .filter(|w| w.starts_with("https://") || w.starts_with("http://"))
        .map(|w| {
            w.trim_end_matches(['.', ',', ')', ']', '"', '\''])
                .to_string()
        })
        .next_back()
}

/// Percent-encode everything but unreserved characters and `/`.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(remote: &str) -> Repo {
        detect_with(remote, None).unwrap_or_else(|| panic!("{remote}"))
    }

    #[test]
    fn hosts_and_paths() {
        assert_eq!(
            host_and_path("https://user@GitHub.com/o/r.git"),
            Some(("github.com".into(), "o/r".into()))
        );
        assert_eq!(
            host_and_path("git@gitlab.com:group/sub/proj.git"),
            Some(("gitlab.com".into(), "group/sub/proj".into()))
        );
        assert_eq!(
            host_and_path("ssh://git@git.example.com:2222/team/repo.git"),
            Some(("git.example.com".into(), "team/repo".into()))
        );
        assert_eq!(
            host_and_path("file:///srv/git/team/repo.git"),
            Some(("".into(), "srv/git/team/repo".into()))
        );
        assert_eq!(host_and_path("not a url"), None);
    }

    #[test]
    fn detection() {
        assert_eq!(repo("https://github.com/o/r").forge, Forge::GitHub);
        assert_eq!(repo("git@gitlab.example.com:g/p.git").forge, Forge::GitLab);
        assert_eq!(repo("https://codeberg.org/o/r").forge, Forge::Forgejo);
        assert_eq!(repo("https://gitea.company.dev/o/r").forge, Forge::Forgejo);
        assert_eq!(detect_with("https://git.company.dev/o/r", None), None);
        assert_eq!(
            detect_with("https://git.company.dev/o/r", Some(Forge::GitLab))
                .unwrap()
                .forge,
            Forge::GitLab
        );
        assert_eq!(Forge::parse("Gitea"), Some(Forge::Forgejo));
    }

    #[test]
    fn links() {
        let gh = repo("git@github.com:anistark/soru.git");
        assert_eq!(
            gh.tree_link("release/1.x", "my docs").unwrap(),
            "https://github.com/anistark/soru/tree/release/1.x/my%20docs"
        );
        assert_eq!(
            gh.compare_link("main", "soru/docs").unwrap(),
            "https://github.com/anistark/soru/compare/main...soru/docs?expand=1"
        );
        let gl = repo("ssh://git@gitlab.com/group/sub/proj.git");
        assert_eq!(
            gl.tree_link("dev", "out").unwrap(),
            "https://gitlab.com/group/sub/proj/-/tree/dev/out"
        );
        assert!(
            gl.compare_link("main", "soru/out")
                .unwrap()
                .contains("source_branch%5D=soru/out")
        );
        let cb = repo("https://user@codeberg.org/o/r");
        assert_eq!(
            cb.tree_link("main", "ü").unwrap(),
            "https://codeberg.org/o/r/src/branch/main/%C3%BC"
        );
        assert_eq!(tree_link("file:///srv/repo.git", "main", "x"), None);
        assert_eq!(tree_link("git@example.com:o/r.git", "main", "x"), None);
    }

    #[test]
    fn cli_repo_forms() {
        assert_eq!(repo("https://github.com/o/r").cli_repo(), "o/r");
        assert_eq!(
            repo("https://github.example.com/o/r").cli_repo(),
            "github.example.com/o/r"
        );
        assert_eq!(repo("https://gitlab.com/g/s/p").cli_repo(), "g/s/p");
        assert_eq!(
            repo("https://gitlab.example.com/g/p").cli_repo(),
            "https://gitlab.example.com/g/p"
        );
    }

    #[test]
    fn review_branches() {
        assert_eq!(review_branch("data/reports"), "soru/data/reports");
        assert_eq!(review_branch("my docs/ü"), "soru/my-docs/-");
        assert_eq!(review_branch("a..b"), "soru/a-b");
    }

    #[test]
    fn urls_in_output() {
        assert_eq!(
            last_url("Creating...\nhttps://github.com/o/r/pull/7\n"),
            Some("https://github.com/o/r/pull/7".into())
        );
        assert_eq!(
            last_url("a pull request for branch x already exists:\nhttps://x.y/pull/3."),
            Some("https://x.y/pull/3".into())
        );
        assert_eq!(last_url("nothing here"), None);
    }
}
