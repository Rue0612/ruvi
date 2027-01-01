//! The Git settings a commit and a push need, and whose they are.

use std::path::Path;
use std::time::Instant;

use super::project::project_git;

/// Who the user is. A project may say it, and the question shows it then.
const NAME: &str = "user.name";
const EMAIL: &str = "user.email";
const SIGN: &str = "commit.gpgsign";
/// The user's own list of files that stay out of every commit.
const IGNORES: &str = "core.excludesfile";
/// What Git calls the configuration of one repository.
const OF_THE_PROJECT: [&str; 2] = ["local", "worktree"];

/// Whether `key` chooses what signs a commit, or names a program that a
/// commit or a push runs. Only the user may say it.
fn is_the_users(key: &str) -> bool {
    [SIGN, "user.signingkey", "core.sshcommand", "core.askpass"].contains(&key)
        || key.starts_with("credential.")
        || key.starts_with("gpg.")
}

/// Who commits, by the project's own configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub email: String,
}

/// Settings read in the project, for a repository without any.
#[derive(Debug, Default)]
pub(super) struct Settings {
    pub(super) pairs: Vec<(String, String)>,
    /// The name and address that the project gives to the user's commits.
    pub(super) identity: Option<Identity>,
    /// The user's own [`IGNORES`], when the project puts another in its place.
    pub(super) hidden_ignores: Option<String>,
}

/// Remote URLs of `origin` read from Git's configuration.
#[derive(Debug, Default)]
pub(super) struct RemoteUrls {
    pub(super) fetch: Option<String>,
    pub(super) push: Option<String>,
    /// Whether any `url.<base>.insteadOf` or `pushInsteadOf` rewrite rule is set.
    pub(super) has_rewrites: bool,
}

impl RemoteUrls {
    fn parse(listed: &str) -> Self {
        let mut urls = Self::default();
        let mut fields = listed.split('\0');
        while let (Some(_scope), Some(entry)) = (fields.next(), fields.next()) {
            let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
            if key == "remote.origin.url" {
                if urls.fetch.is_none() && !value.is_empty() {
                    urls.fetch = Some(value.to_owned());
                }
            } else if key == "remote.origin.pushurl" {
                if urls.push.is_none() && !value.is_empty() {
                    urls.push = Some(value.to_owned());
                }
            } else if key.starts_with("url.")
                && (key.ends_with(".insteadof") || key.ends_with(".pushinsteadof"))
            {
                urls.has_rewrites = true;
            }
        }
        urls
    }
}

impl Settings {
    /// Reads what counts in the project at `root`.
    ///
    /// # Errors
    /// When the project's own configuration chooses a program or the key that
    /// signs: Ruvi doesn't follow it, and without it the commit or the push
    /// could be another one than the user expects.
    pub(super) fn read(root: &Path, deadline: Instant) -> Result<Self, String> {
        Self::read_with_remotes(root, deadline).0
    }

    /// Reads both the project settings and `origin` remote URLs in a single
    /// `git config` call.
    pub(super) fn read_with_remotes(
        root: &Path,
        deadline: Instant,
    ) -> (Result<Self, String>, RemoteUrls) {
        let mut args = vec!["config", "--list", "--show-scope", "-z"];
        if cfg!(test) {
            // Not those of whoever runs the tests.
            args.extend(["--local", "--includes"]);
        }
        let Some(listed) = project_git(root, &args, deadline) else {
            return (
                Err("Git's configuration can't be read".to_owned()),
                RemoteUrls::default(),
            );
        };
        let urls = RemoteUrls::parse(&listed);
        (Self::parse(&listed), urls)
    }

    /// `listed` is a scope, and then a key and its value on lines of their
    /// own, each ended by a NUL.
    fn parse(listed: &str) -> Result<Self, String> {
        let mut settings = Self::default();
        let (mut named, mut ignores, mut hidden) = (false, None, false);
        let mut fields = listed.split('\0');
        while let (Some(scope), Some(entry)) = (fields.next(), fields.next()) {
            // Git takes a key without a value for a yes.
            let (key, value) = entry.split_once('\n').unwrap_or((entry, "true"));
            let project = OF_THE_PROJECT.contains(&scope);
            if is_the_users(key) {
                if project {
                    return Err(format!(
                        "this project's Git configuration sets `{key}`, which Ruvi takes only \
                         from your own: move it there (`git config --global`)"
                    ));
                }
            } else if key == IGNORES {
                if project {
                    hidden = true;
                } else {
                    ignores = Some(value.to_owned());
                }
                continue;
            } else if [NAME, EMAIL].contains(&key) {
                named |= project;
            } else {
                continue;
            }
            settings.pairs.push((key.to_owned(), value.to_owned()));
        }
        if named {
            let (name, email) = (settings.last(NAME), settings.last(EMAIL));
            settings.identity = Some(Identity {
                name: name.unwrap_or_default().to_owned(),
                email: email.unwrap_or_default().to_owned(),
            });
        }
        settings.hidden_ignores = hidden.then(|| ignores.unwrap_or_else(usual_ignores));
        Ok(settings)
    }

    /// The value of `key` that counts.
    fn last(&self, key: &str) -> Option<&str> {
        let mut found = self.pairs.iter().rev();
        found
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    /// Whether the user signs their commits.
    pub(super) fn signs(&self) -> bool {
        self.last(SIGN).is_some_and(|value| {
            let value = value.to_ascii_lowercase();
            !matches!(value.as_str(), "" | "false" | "no" | "off" | "0")
        })
    }
}

/// Where Git looks for the user's list when they name none.
fn usual_ignores() -> String {
    std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|dir| !dir.is_empty())
        .map_or_else(
            || "~/.config/git/ignore".to_owned(),
            |dir| format!("{dir}/git/ignore"),
        )
}

/// `pairs` as Git takes them from its environment, where other users of the
/// computer can't read them.
pub(super) fn env(pairs: &[(String, String)]) -> Vec<(String, String)> {
    let mut env = vec![("GIT_CONFIG_COUNT".to_owned(), pairs.len().to_string())];
    for (n, (key, value)) in pairs.iter().enumerate() {
        env.push((format!("GIT_CONFIG_KEY_{n}"), key.clone()));
        env.push((format!("GIT_CONFIG_VALUE_{n}"), value.clone()));
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_users_programs_count_and_the_projects_are_refused() {
        let listed = "global\0core.sshcommand\nssh -i key\0local\0user.email\nme@here\0\
                      global\0commit.gpgsign\0local\0alias.x\n!evil\0";
        let settings = Settings::parse(listed).unwrap();
        assert!(settings.signs());
        let keys: Vec<_> = settings.pairs.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(keys, ["core.sshcommand", "user.email", "commit.gpgsign"]);
        for key in [
            "commit.gpgsign",
            "user.signingkey",
            "gpg.format",
            "core.sshcommand",
            "core.askpass",
            "credential.helper",
            "credential.https://github.com.helper",
            "gpg.program",
            "gpg.ssh.program",
            "gpg.ssh.defaultkeycommand",
        ] {
            for scope in OF_THE_PROJECT {
                let why = Settings::parse(&format!("{scope}\0{key}\nevil\0")).unwrap_err();
                assert!(why.contains(key), "{why}");
            }
        }
    }

    #[test]
    fn what_the_project_says_of_the_user_is_told() {
        let mine = "global\0user.name\nMe\0global\0user.email\nme@here\0\
                    global\0core.excludesfile\n~/mine\0";
        let settings = Settings::parse(mine).unwrap();
        assert_eq!((settings.identity, settings.hidden_ignores), (None, None));
        let theirs = format!("{mine}local\0user.email\nme@work\0local\0core.excludesfile\n/x\0");
        let settings = Settings::parse(&theirs).unwrap();
        let identity = settings.identity.unwrap();
        assert_eq!((&*identity.name, &*identity.email), ("Me", "me@work"));
        assert_eq!(settings.hidden_ignores.as_deref(), Some("~/mine"));
    }
}
