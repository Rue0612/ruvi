//! How a pull request stands that a review continues. Ruvi can't ask GitHub
//! itself, so a plugin may say it (decision 0161).

use super::git::Scratch;
use super::ticket::Continued;

/// How a pull request stands on GitHub.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Standing {
    /// Open, as far as anybody here knows.
    #[default]
    Open,
    /// Closed without a merge.
    Closed,
    Merged,
}

impl Continued {
    /// The last commit that was sent there.
    ///
    /// # Errors
    /// When it is anything else: nothing but a commit may get to Git.
    pub(super) fn known_commit(&self) -> Result<&str, String> {
        let commit = &*self.commit;
        if commit.is_empty() || !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("the last commit of the pull request is not known".to_owned());
        }
        Ok(commit)
    }
}

impl Scratch {
    /// The last commit of `earlier`, which was closed. `None` when `newest`,
    /// of the base branch, has its code anyway.
    pub(super) fn not_in(
        &self,
        earlier: &Continued,
        newest: &str,
    ) -> Result<Option<String>, String> {
        // GitHub keeps the commits of a pull request, also without its branch.
        let sent = self.fetch(earlier.known_commit()?)?;
        Ok((!self.has_all_of(newest, &sent)?).then_some(sent))
    }
}
