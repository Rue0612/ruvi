//! Brings the newest code of the base branch into the branch of a pull
//! request, when a review solved where the two don't fit (decision 0122).

use std::collections::BTreeMap;

use super::Change;
use super::git::{Entry, Scratch, explain};
use super::ticket::Continued;

/// Why a file of the pull request that the review leaves out stops it.
const UNSOLVED: &str = "was changed there and in the pull request: this review has to solve it too";
/// Why a file of the branch can't become what was reviewed.
const SOMEBODY_ELSES: &str =
    "has somebody else's change on the branch, which the review didn't show";

impl Continued {
    /// Whether a review of the file at `path` says what it becomes on the
    /// newest base branch: the pull request has changes of it, and the review
    /// starts from the user's file, not from the pull request's (`on_pull`).
    #[must_use]
    pub fn is_solved_by(&self, path: &str, on_pull: bool) -> bool {
        !on_pull && self.changes(path)
    }
}

impl Scratch {
    /// Merges `newest`, of the base branch, into `tip`, of the branch of
    /// `earlier`. The next commit starts from that, with the files that
    /// `changes` solve as they are in `newest`: the review shows what the pull
    /// request changes there. Returns what is at each of `paths`.
    ///
    /// # Errors
    /// When a file doesn't fit and isn't solved, or when solving it would
    /// drop a change that the user didn't see.
    pub(super) fn join_newest(
        &self,
        earlier: &Continued,
        (tip, newest): (&str, &str),
        changes: &[Change],
        paths: &[&str],
    ) -> Result<BTreeMap<String, Entry>, String> {
        let solved: Vec<_> = changes
            .iter()
            .zip(paths)
            .filter(|(change, path)| earlier.is_solved_by(path, change.on_pull))
            .map(|(_, &path)| path)
            .collect();
        let (sent, now) = (
            self.listed(&earlier.commit, &solved)?,
            self.listed(tip, &solved)?,
        );
        if let Some(path) = solved.iter().find(|&&path| sent.get(path) != now.get(path)) {
            return Err(format!("{path} {SOMEBODY_ELSES}"));
        }
        let (files, unfit) = self.merged(tip, newest)?;
        if let Some(path) = unfit.iter().find(|path| !solved.contains(&&***path)) {
            return Err(format!("{path} {UNSOLVED}"));
        }
        self.start_from(&files)?;
        // Some texts of the merge are only here, so none is asked for by name.
        let mut there = self.listed(&files, paths)?;
        self.check_filters(&files, paths)?;
        let mut theirs = self.entries(newest, &solved)?;
        for &path in &solved {
            there.remove(path);
            if let Some(entry) = theirs.remove(path) {
                there.insert(path.to_owned(), entry);
            }
        }
        let updates: Vec<_> = solved
            .iter()
            .map(|&path| {
                let file = there.get(path).map(|entry| (&*entry.mode, &*entry.object));
                (path, file)
            })
            .collect();
        self.put_all(&updates)?;
        Ok(there)
    }

    /// The files of `tip` with `newest` in it, and the paths where the two
    /// don't fit.
    fn merged(&self, tip: &str, newest: &str) -> Result<(String, Vec<String>), String> {
        let merge = ["merge-tree", "--write-tree", "-z", "--name-only"];
        let mut command = self.git(&merge);
        command.args(["--no-messages", tip, newest]);
        let (status, said, errors) = self.output(command)?;
        // 1 is for files that don't fit, whose names follow the tree.
        if !matches!(status, Some(0 | 1)) {
            return Err(explain(&errors));
        }
        let said = String::from_utf8(said).map_err(|_| "a file has a name that is not text")?;
        let mut said = said.split_terminator('\0').map(str::to_owned);
        let files = said.next().ok_or("the merge can't be read")?;
        Ok((files, said.collect()))
    }

    /// The commits that one on `tip` with `newest` in it comes after.
    pub(super) fn parents<'a>(
        &self,
        tip: &'a str,
        newest: Option<&'a str>,
    ) -> Result<Vec<&'a str>, String> {
        let mut parents = vec![tip];
        if let Some(newest) = newest
            && !self.is_in(newest, tip)?
        {
            parents.push(newest);
        }
        Ok(parents)
    }
}
