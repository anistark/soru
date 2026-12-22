//! Credentials for the native engine, asked for only when the host wants them (an HTTP 401).
//! The git engine uses the token variables too, when git has no login of its own.
//!
//! In order: `SORU_TOKEN`, the host's own token variable (`GH_TOKEN`, `GITLAB_TOKEN`, …), then
//! the host CLI's login (`gh auth token`, `glab config get token`). SSH remotes don't come
//! through here: the system `ssh` handles keys and the agent.

use std::env;
use std::process::{Command, Stdio};

use gix::credentials::helper::{Action, NextAction};
use gix::credentials::protocol::Outcome;
use gix::sec::identity::Credentials;

use crate::forge::{self, Forge};

pub struct Auth {
    host: Option<String>,
    forge: Option<Forge>,
    /// Whether we already answered. A second request means the host refused that token, and
    /// asking again would loop.
    answered: bool,
}

impl Auth {
    pub fn new(remote: &str) -> Self {
        Self {
            host: gix::url::parse(gix::bstr::BStr::new(remote))
                .ok()
                .and_then(|url| url.host().map(str::to_ascii_lowercase)),
            forge: forge::detect(remote).map(|repo| repo.forge),
            answered: false,
        }
    }

    /// gix's authentication hook: credentials for a `Get`, nothing for anything else.
    pub fn answer(&mut self, action: Action) -> Option<Outcome> {
        let Action::Get(context) = action else {
            return None;
        };
        if self.answered {
            return None;
        }
        self.answered = true;
        let (username, password) = self.credentials(context.username.as_deref())?;
        Some(Outcome {
            credentials: Credentials::UsernamePassword {
                username,
                password,
                oauth_refresh_token: None,
            },
            next: NextAction::from(context),
        })
    }

    /// Username and password for the first token found. `user` is the remote URL's user, if
    /// it names one.
    fn credentials(&self, user: Option<&str>) -> Option<(String, String)> {
        let host = self.host.as_deref()?;
        let (token, username) = variables(self.forge, host)
            .into_iter()
            .find_map(|(var, username)| token_from_env(var).map(|t| (t, username)))
            .or_else(|| token_from_cli(self.forge?, host).map(|t| (t, None)))?;
        Some(login(self.forge, user.or(username), token))
    }
}

/// HTTPS credentials for `url` from the same sources (the LFS store asks for them too).
pub fn credentials_for(url: &str) -> Option<(String, String)> {
    let user = gix::url::parse(gix::bstr::BStr::new(url))
        .ok()
        .and_then(|u| u.user().map(String::from));
    Auth::new(url).credentials(user.as_deref())
}

/// A login from a token variable, for the git engine.
pub(crate) struct TokenLogin {
    /// The only place it may go: `https://<host>[:<port>]`.
    pub scope: String,
    /// The variable it came from.
    pub variable: &'static str,
    pub username: String,
    pub token: String,
}

/// The login a token variable gives for `remote`. HTTPS only: a token never goes over plain
/// `http://`.
pub(crate) fn token_login(remote: &str) -> Option<TokenLogin> {
    let url = gix::url::parse(gix::bstr::BStr::new(remote)).ok()?;
    if url.scheme != gix::url::Scheme::Https {
        return None;
    }
    let auth = Auth::new(remote);
    let host = auth.host.as_deref()?;
    let (variable, token, implied) = variables(auth.forge, host)
        .into_iter()
        .find_map(|(var, user)| token_from_env(var).map(|token| (var, token, user)))?;
    let (username, token) = login(auth.forge, url.user().or(implied), token);
    let port = url.port.map(|p| format!(":{p}")).unwrap_or_default();
    Some(TokenLogin {
        scope: format!("https://{host}{port}"),
        variable,
        username,
        token,
    })
}

/// Where credentials for `remote` would come from, by name and never by value: the first
/// token variable that's set, or the host CLI that's logged in.
pub fn source(remote: &str) -> Option<String> {
    let auth = Auth::new(remote);
    let host = auth.host.as_deref()?;
    let variable = variables(auth.forge, host)
        .into_iter()
        .find(|(var, _)| token_from_env(var).is_some());
    if let Some((var, _)) = variable {
        return Some(var.to_string());
    }
    let forge = auth.forge?;
    token_from_cli(forge, host)?;
    Some(format!("{}'s login", forge.cli()))
}

/// Token variables to try, with the username a variable implies (if any).
fn variables(forge: Option<Forge>, host: &str) -> Vec<(&'static str, Option<&'static str>)> {
    let mut vars = vec![("SORU_TOKEN", None)];
    match forge {
        Some(Forge::GitHub) if host == "github.com" => {
            vars.extend([("GH_TOKEN", None), ("GITHUB_TOKEN", None)]);
        }
        Some(Forge::GitHub) => {
            vars.extend([
                ("GH_ENTERPRISE_TOKEN", None),
                ("GITHUB_ENTERPRISE_TOKEN", None),
            ]);
        }
        Some(Forge::GitLab) => {
            vars.extend([
                ("GITLAB_TOKEN", None),
                ("CI_JOB_TOKEN", Some("gitlab-ci-token")),
            ]);
        }
        Some(Forge::Forgejo) => vars.extend([("FORGEJO_TOKEN", None), ("GITEA_TOKEN", None)]),
        None => {}
    }
    vars
}

fn token_from_env(var: &str) -> Option<String> {
    env::var(var)
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

/// The token a logged-in host CLI holds, if it's installed.
fn token_from_cli(forge: Forge, host: &str) -> Option<String> {
    let mut cmd = match forge {
        Forge::GitHub => {
            let mut cmd = Command::new("gh");
            cmd.args(["auth", "token", "--hostname", host]);
            cmd
        }
        Forge::GitLab => {
            let mut cmd = Command::new("glab");
            cmd.args(["config", "get", "token", "--host", host]);
            cmd
        }
        // tea keeps its token in its own config, with no command to print it.
        Forge::Forgejo => return None,
    };
    let out = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let token = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!token.is_empty()).then_some(token)
}

/// How each host takes a token over HTTPS basic auth.
fn login(forge: Option<Forge>, user: Option<&str>, token: String) -> (String, String) {
    if let Some(user) = user {
        return (user.to_string(), token);
    }
    match forge {
        Some(Forge::GitLab) => ("oauth2".into(), token),
        // Gitea and Forgejo read the username as the token when the password is this.
        Some(Forge::Forgejo) => (token, "x-oauth-basic".into()),
        Some(Forge::GitHub) | None => ("x-access-token".into(), token),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_by_host() {
        let names = |forge, host| {
            variables(forge, host)
                .into_iter()
                .map(|(v, _)| v)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(Some(Forge::GitHub), "github.com"),
            ["SORU_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"]
        );
        assert_eq!(
            names(Some(Forge::GitHub), "ghe.example.com"),
            [
                "SORU_TOKEN",
                "GH_ENTERPRISE_TOKEN",
                "GITHUB_ENTERPRISE_TOKEN"
            ]
        );
        assert_eq!(
            names(Some(Forge::GitLab), "gitlab.com"),
            ["SORU_TOKEN", "GITLAB_TOKEN", "CI_JOB_TOKEN"]
        );
        assert_eq!(names(None, "git.example.com"), ["SORU_TOKEN"]);
    }

    #[test]
    fn a_token_is_for_https_only() {
        // Whatever the environment holds, these never get a login.
        for remote in [
            "http://github.com/o/r",
            "git@github.com:o/r",
            "file:///srv/r.git",
        ] {
            assert!(token_login(remote).is_none(), "{remote}");
        }
    }

    #[test]
    fn logins() {
        let t = || "tok".to_string();
        assert_eq!(
            login(Some(Forge::GitHub), None, t()),
            ("x-access-token".into(), "tok".into())
        );
        assert_eq!(
            login(Some(Forge::GitLab), None, t()),
            ("oauth2".into(), "tok".into())
        );
        assert_eq!(
            login(Some(Forge::GitLab), Some("gitlab-ci-token"), t()),
            ("gitlab-ci-token".into(), "tok".into())
        );
        assert_eq!(
            login(Some(Forge::Forgejo), None, t()),
            ("tok".into(), "x-oauth-basic".into())
        );
        assert_eq!(login(None, Some("me"), t()), ("me".into(), "tok".into()));
    }
}
