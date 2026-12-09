//! A password in a remote's address (`https://user:token@host/owner/repo.git`) is a secret.
//! soru uses the address as given, but never shows the password: not in progress lines, not
//! in errors, not in reports or `--json`. Git does the same in its own messages.

use crate::exit::{Failure, Result};
use crate::push::Ui;

/// A remote's address that holds a password, and the same address without it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Secret {
    full: String,
    password: String,
    /// The address with the password taken out (the user name stays).
    pub shown: String,
}

impl Secret {
    /// The secret in `remote`, if its address has a password: `scheme://user:password@host/…`.
    /// (`git@host:path` has a user and no password.)
    pub fn of(remote: &str) -> Option<Self> {
        let (scheme, rest) = remote.split_once("://")?;
        let authority = rest.split('/').next()?;
        let (userinfo, _host) = authority.rsplit_once('@')?;
        let (user, password) = userinfo.split_once(':')?;
        if password.is_empty() {
            return None;
        }
        let after = &rest[userinfo.len()..];
        Some(Self {
            full: remote.to_string(),
            password: password.to_string(),
            shown: format!("{scheme}://{user}{after}"),
        })
    }

    /// `text` with the address shown without its password, and the password itself (should
    /// anything else have quoted it) blanked.
    pub fn clean(&self, text: &str) -> String {
        text.replace(&self.full, &self.shown)
            .replace(&self.password, "***")
    }

    fn clean_failure(&self, mut failure: Failure) -> Failure {
        failure.message = self.clean(&failure.message);
        failure.details = failure.details.iter().map(|d| self.clean(d)).collect();
        failure.hint = failure.hint.map(|h| self.clean(&h));
        failure
    }
}

/// A [`Ui`] that never says the secret: what it's told passes through [`Secret::clean`].
pub struct Hush<'a> {
    ui: &'a mut dyn Ui,
    secret: Option<&'a Secret>,
}

impl<'a> Hush<'a> {
    pub fn new(ui: &'a mut dyn Ui, secret: Option<&'a Secret>) -> Self {
        Self { ui, secret }
    }

    fn clean(&self, text: &str) -> String {
        self.secret
            .map_or_else(|| text.to_string(), |s| s.clean(text))
    }
}

impl Ui for Hush<'_> {
    fn info(&mut self, message: &str) {
        let message = self.clean(message);
        self.ui.info(&message);
    }

    fn warn(&mut self, message: &str) {
        let message = self.clean(message);
        self.ui.warn(&message);
    }

    fn confirm(&mut self, question: &str) -> Option<bool> {
        let question = self.clean(question);
        self.ui.confirm(&question)
    }

    fn interactive(&self) -> bool {
        self.ui.interactive()
    }
}

/// A command's result, with the secret out of it: a failure's text cleaned, and a report's
/// remote (found by `remote`) set to the address as shown.
pub fn settle<T>(
    result: Result<T>,
    secret: Option<&Secret>,
    remote: impl FnOnce(&mut T) -> &mut String,
) -> Result<T> {
    let Some(secret) = secret else {
        return result;
    };
    match result {
        Ok(mut report) => {
            *remote(&mut report) = secret.shown.clone();
            Ok(report)
        }
        Err(failure) => Err(secret.clean_failure(failure)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_password_and_shows_the_address_without_it() {
        let secret = Secret::of("https://ani:s3cr3t@example.com/o/r.git").unwrap();
        assert_eq!(secret.shown, "https://ani@example.com/o/r.git");
        let secret = Secret::of("https://x:tok@host:8443/a/b.git").unwrap();
        assert_eq!(secret.shown, "https://x@host:8443/a/b.git");
        // an @ in the password
        let secret = Secret::of("https://x:p@ss@host/a/b.git").unwrap();
        assert_eq!(secret.shown, "https://x@host/a/b.git");
    }

    #[test]
    fn addresses_without_a_password_have_no_secret() {
        for remote in [
            "https://example.com/o/r.git",
            "https://ani@example.com/o/r.git",
            "https://ani:@example.com/o/r.git",
            "git@github.com:o/r.git",
            "ssh://git@host/o/r.git",
            "file:///tmp/r.git",
            "https://example.com/o/r@v:1.git",
        ] {
            assert_eq!(Secret::of(remote), None, "{remote}");
        }
    }

    #[test]
    fn cleans_text_and_failures() {
        let secret = Secret::of("https://ani:s3cr3t@example.com/o/r.git").unwrap();
        assert_eq!(
            secret.clean("fetching main from https://ani:s3cr3t@example.com/o/r.git"),
            "fetching main from https://ani@example.com/o/r.git"
        );
        assert_eq!(secret.clean("password=s3cr3t"), "password=***");
        let failure = Failure::error("couldn't reach https://ani:s3cr3t@example.com/o/r.git")
            .with_hint("is s3cr3t right?");
        let cleaned = settle::<()>(Err(failure), Some(&secret), |_| unreachable!()).unwrap_err();
        assert_eq!(
            cleaned.message,
            "couldn't reach https://ani@example.com/o/r.git"
        );
        assert_eq!(cleaned.hint.as_deref(), Some("is *** right?"));
    }
}
