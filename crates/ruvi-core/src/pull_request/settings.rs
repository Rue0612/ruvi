//! The Git settings a commit and a push need, and whose they are.

use std::path::Path;
use std::time::Instant;

use super::git::project_git;

/// Who the user is, and whether they sign. A project may say it.
const IDENTITY: [&str; 5] = [
    "commit.gpgsign",
    "gpg.format",
    "user.email",
    "user.name",
    "user.signingkey",
];
const SIGN: &str = "commit.gpgsign";
/// Settings of a repository that has not all of its objects.
const PARTIAL: [&str; 2] = ["extensions.partialclone", ".promisor"];
/// What Git calls the configuration of one repository.
const OF_THE_PROJECT: [&str; 2] = ["local", "worktree"];

/// Whether `key` names a program that a commit or a push runs.
fn names_program(key: &str) -> bool {
    key == "core.sshcommand"
        || key == "core.askpass"
        || key.starts_with("credential.")
        || (key.starts_with("gpg.") && key != "gpg.format")
}

/// Settings read in the project, for a repository without any.
#[derive(Debug, Default)]
pub(super) struct Settings {
    pub(super) pairs: Vec<(String, String)>,
    /// Whether the project has only a part of its objects.
    pub(super) partial: bool,
}

impl Settings {
    /// Reads what counts in the project at `root`.
    ///
    /// # Errors
    /// When the project's own configuration names a program: Ruvi doesn't run
    /// it, and without it the push could use another login.
    pub(super) fn read(root: &Path, deadline: Instant) -> Result<Self, String> {
        let args = ["config", "--list", "--show-scope", "-z"];
        let listed =
            project_git(root, &args, deadline).ok_or("Git's configuration can't be read")?;
        Self::parse(&listed)
    }

    /// `listed` is a scope, and then a key and its value on lines of their
    /// own, each ended by a NUL.
    fn parse(listed: &str) -> Result<Self, String> {
        let mut settings = Self::default();
        let mut fields = listed.split('\0');
        while let (Some(scope), Some(entry)) = (fields.next(), fields.next()) {
            // Git takes a key without a value for a yes.
            let (key, value) = entry.split_once('\n').unwrap_or((entry, "true"));
            let project = OF_THE_PROJECT.contains(&scope);
            if names_program(key) {
                if project {
                    return Err(format!(
                        "this project's Git configuration sets `{key}`, which Ruvi doesn't run: \
                         move it to your own (`git config --global`)"
                    ));
                }
            } else if PARTIAL.iter().any(|end| key.ends_with(end)) {
                settings.partial = true;
                continue;
            } else if !IDENTITY.contains(&key) {
                continue;
            }
            settings.pairs.push((key.to_owned(), value.to_owned()));
        }
        Ok(settings)
    }

    /// Whether the user signs their commits.
    pub(super) fn signs(&self) -> bool {
        let last = self.pairs.iter().rev().find(|(key, _)| key == SIGN);
        last.is_some_and(|(_, value)| {
            let value = value.to_ascii_lowercase();
            !matches!(value.as_str(), "" | "false" | "no" | "off" | "0")
        })
    }

    /// The settings as Git takes them from its environment, where other users
    /// of the computer can't read them.
    pub(super) fn env(&self) -> Vec<(String, String)> {
        let mut env = vec![("GIT_CONFIG_COUNT".to_owned(), self.pairs.len().to_string())];
        for (n, (key, value)) in self.pairs.iter().enumerate() {
            env.push((format!("GIT_CONFIG_KEY_{n}"), key.clone()));
            env.push((format!("GIT_CONFIG_VALUE_{n}"), value.clone()));
        }
        env
    }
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
    fn a_project_can_turn_signing_off() {
        let listed = "global\0commit.gpgsign\ntrue\0local\0commit.gpgsign\nfalse\0";
        assert!(!Settings::parse(listed).unwrap().signs());
    }
}
