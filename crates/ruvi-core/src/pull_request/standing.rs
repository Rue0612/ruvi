//! How a pull request stands that a review continues. Ruvi can't ask GitHub
//! itself, so a plugin may say it (decision 0161).

use std::collections::BTreeMap;

use super::git::{Entry, NEW_FILE, Scratch, explain};
use super::ticket::Continued;

/// The mode that Git gives a file that is not there.
const NO_FILE: &str = "000000";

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

    /// The files of `sent`, the last commit of `earlier`, that are not as the
    /// user accepted them: others can have pushed there before that commit,
    /// and what is on `newest`, of the base branch, is nobody's addition.
    pub(super) fn never_reviewed(
        &self,
        earlier: &Continued,
        sent: &str,
        newest: &str,
    ) -> Result<Vec<String>, String> {
        let since = self.run(self.git(&["merge-base", newest, sent]))?;
        let changed = self.changed_modes(&since, sent)?;
        let known: Vec<_> = earlier.paths().collect();
        let there = self.listed(sent, &known)?;
        self.get_texts(&there)?;
        let is_accepted = |path: &str| {
            let entry = there.get(path);
            let mode = changed.get(path).map_or(NO_FILE, |was| was);
            let mode = if mode == NO_FILE { NEW_FILE } else { mode };
            let has_mode = !changed.contains_key(path) || entry.is_none_or(|e| e.mode == mode);
            has_mode && self.is_as_accepted(earlier, path, entry)
        };
        let mut others: Vec<_> = known.iter().map(|&path| path.to_owned()).collect();
        others.extend(
            changed
                .keys()
                .filter(|path| !earlier.changes(path))
                .cloned(),
        );
        others.retain(|path| !is_accepted(path));
        others.sort();
        Ok(others)
    }

    fn is_as_accepted(&self, earlier: &Continued, path: &str, entry: Option<&Entry>) -> bool {
        let Some(entry) = entry else {
            return earlier.has_last(path, None);
        };
        let text = self.run_raw(self.git(&["cat-file", "blob", &entry.object]));
        // The reviewed texts end their lines with `\n`, whatever the file does.
        text.is_ok_and(|text| earlier.has_last(path, Some(&text.replace("\r\n", "\n"))))
    }

    /// The files that changed between two commits, with the mode each had.
    fn changed_modes(&self, from: &str, to: &str) -> Result<BTreeMap<String, String>, String> {
        let list = ["diff-tree", "-r", "-z", "--no-renames", from, to];
        let (status, said, errors) = self.output(self.git(&list))?;
        if status != Some(0) {
            return Err(explain(&errors));
        }
        // A name that is no text is somebody else's, and is only shown.
        let said = String::from_utf8_lossy(&said);
        let mut parts = said.split_terminator('\0');
        let mut changed = BTreeMap::new();
        // `:<mode before> <mode> <object before> <object> <status>`, the path
        while let (Some(what), Some(path)) = (parts.next(), parts.next()) {
            let mode = what.trim_start_matches(':').split(' ').next();
            changed.insert(path.to_owned(), mode.unwrap_or(NO_FILE).to_owned());
        }
        Ok(changed)
    }
}
