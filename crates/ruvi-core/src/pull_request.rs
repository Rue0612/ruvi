//! Sends accepted code to GitHub, on a branch of its own (decision 0078).
//!
//! The project's repository is only read. The commit is made in a repository
//! that lasts as long as the sending, borrows the project's objects and has
//! nothing of its configuration: no hook, filter or program that the project
//! names can run. The user's own configuration counts, so their key signs the
//! commit and their login pushes it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod git;
mod join;
mod settings;
mod ticket;

use git::{Scratch, is_ignored, project_git};
use settings::Settings;
pub use ticket::Tickets;

/// The remote that gets the branch.
const REMOTE: &str = "origin";
/// Branches taken for the default one when the project doesn't know which
/// it is.
const USUAL_BASES: [&str; 2] = ["main", "master"];
/// First part of the name of every branch Ruvi makes.
const BRANCH_PREFIX: &str = "ruvi/";
/// Name after [`BRANCH_PREFIX`] for a title without letters or numbers.
const NO_NAME: &str = "change";
/// Longest name after [`BRANCH_PREFIX`], so that it fits in a question.
const MAX_NAME_CHARS: usize = 40;
/// Longest title, as GitHub takes it.
pub const MAX_TITLE_CHARS: usize = 256;
/// Names tried when a branch exists already.
const MAX_NAMES: usize = 50;
/// How long finding out where a change goes may take: the user waits for it.
const FIND_LIMIT: Duration = Duration::from_secs(1);
/// How long each step with the network may take, with a key to touch.
const SEND_LIMIT: Duration = Duration::from_secs(120);
/// Longest part of an owner's or repository's name.
const MAX_REPOSITORY_CHARS: usize = 100;
/// Longest address of a page; GitHub refuses much longer ones.
const MAX_PAGE_BYTES: usize = 6000;
/// Last line of a description that was too long for the page's address.
const CUT: &str = "_The rest of this description was too long to fill in._";
/// How the addresses of repositories on GitHub begin.
const GITHUB: [&str; 4] = [
    "https://github.com/",
    "git@github.com:",
    "ssh://git@github.com/",
    "ssh://git@ssh.github.com:443/",
];

/// Where a project's changes go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    /// The project's folder, without links.
    root: PathBuf,
    /// The address of the remote.
    address: String,
    /// `owner/name` on GitHub.
    pub repository: String,
    /// The branch the pull request is for.
    pub base: String,
}

/// One accepted file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Its real path.
    pub path: PathBuf,
    /// What the reviewed change was made on; empty for a new file.
    pub before: String,
    /// What it holds with the accepted changes; `None` when it is deleted.
    pub after: Option<String>,
}

/// A pull request that gets more changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Continued {
    pub branch: String,
    /// The last commit that was sent there.
    pub commit: String,
}

/// What was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub branch: String,
    pub commit: String,
}

impl Destination {
    /// Where the changes of the project in `folder` go. `None` when it has no
    /// remote on GitHub.
    #[must_use]
    pub fn find(folder: &Path) -> Option<Self> {
        let deadline = Instant::now() + FIND_LIMIT;
        let ask = |args: &[&str]| project_git(folder, args, deadline);
        let root = PathBuf::from(ask(&["rev-parse", "--show-toplevel"])?);
        // Where the user pushes, which can be written in another way.
        let address = ask(&["remote", "get-url", "--push", REMOTE])?;
        let repository = on_github(&address)?.to_owned();
        let tracked = format!("refs/remotes/{REMOTE}/");
        let head = ask(&["symbolic-ref", "--quiet", &format!("{tracked}HEAD")]);
        let known = head.and_then(|head| head.strip_prefix(&tracked).map(str::to_owned));
        let base = known.or_else(|| {
            let there = |name: &&str| {
                let branch = format!("{tracked}{name}");
                ask(&["rev-parse", "--verify", "--quiet", &branch]).is_some()
            };
            USUAL_BASES.into_iter().find(there).map(str::to_owned)
        })?;
        Some(Self {
            root: root.canonicalize().ok()?,
            address,
            repository,
            base,
        })
    }

    /// Whether the file at `path` is in the project.
    #[must_use]
    pub fn holds(&self, path: &Path) -> bool {
        self.inside(path).is_ok()
    }

    /// `path` from the project's root, as Git writes it.
    fn inside(&self, path: &Path) -> Result<String, String> {
        let inside = path.strip_prefix(&self.root).ok().and_then(Path::to_str);
        inside
            .map(|inside| inside.replace(std::path::MAIN_SEPARATOR, "/"))
            .ok_or_else(|| format!("{} is not in the project", path.display()))
    }

    /// Commits `changes` on the newest [`Self::base`] and pushes them to a new
    /// branch named after `title`, or adds them to the branch of `continued`
    /// while that is not merged. Takes as long as the network does.
    ///
    /// # Errors
    /// Why nothing was sent, for the user.
    pub fn send(
        &self,
        title: &str,
        changes: &[Change],
        continued: Option<&Continued>,
    ) -> Result<Sent, String> {
        let deadline = Instant::now() + SEND_LIMIT;
        let settings = Settings::read(&self.root, deadline)?;
        let mut paths = Vec::with_capacity(changes.len());
        for change in changes {
            let path = self.inside(&change.path)?;
            let ignored = is_ignored(&self.root, &path, deadline);
            // As `git add` does: it is often where secrets are.
            if ignored.map_err(|why| format!("{path} {why}"))? {
                return Err(format!("{path} is ignored by Git, so it stays here"));
            }
            paths.push(path);
        }
        let scratch = Scratch::new(&self.root, &settings, continued.is_some())?;
        let newest = scratch.fetch(&self.address, &format!("refs/heads/{}", self.base))?;
        let open = continued
            .map(|earlier| self.still_open(&scratch, earlier, &newest))
            .transpose()?
            .flatten();
        let start = open.as_ref().map_or(&newest, |(_, tip)| tip);
        scratch.start_from(start)?;
        for (change, path) in changes.iter().zip(&paths) {
            scratch
                .add(start, path, change)
                .map_err(|why| format!("{path} {why}"))?;
        }
        let commit = scratch.commit(start, title, settings.signs())?;
        let (branch, was) = match open {
            Some((branch, tip)) => (branch, tip),
            None => (self.free_name(&scratch, title)?, String::new()),
        };
        scratch.push(&self.address, &commit, &branch, &was)?;
        Ok(Sent { branch, commit })
    }

    /// The branch of `earlier` and its newest commit. `None` when `newest`,
    /// of the base branch, has its code: then a new one starts there.
    fn still_open(
        &self,
        scratch: &Scratch,
        earlier: &Continued,
        newest: &str,
    ) -> Result<Option<(String, String)>, String> {
        let Continued { branch, commit } = earlier;
        // The plugin says which commit it was: nothing else may get to Git.
        if !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) || commit.is_empty() {
            return Err("the last commit of the pull request is not known".to_owned());
        }
        let there = scratch.branches(&self.address, branch)?.contains(branch);
        if !there {
            // GitHub keeps the commits of a pull request.
            let tip = scratch.fetch(&self.address, commit).ok();
            let merged = tip.is_some_and(|tip| scratch.has_all_of(newest, &tip) == Ok(true));
            return merged.then_some(None).ok_or_else(|| {
                let base = &self.base;
                format!("the branch {branch} is gone, and its code is not in {base}")
            });
        }
        let tip = scratch.fetch(&self.address, &format!("refs/heads/{branch}"))?;
        if !scratch.is_in(commit, &tip)? {
            return Err(format!("somebody replaced the branch {branch}"));
        }
        let merged = scratch.has_all_of(newest, &tip)?;
        Ok((!merged).then(|| (branch.clone(), tip)))
    }

    /// The first name after `title` that no branch of the remote has.
    fn free_name(&self, scratch: &Scratch, title: &str) -> Result<String, String> {
        let wanted = branch_for(title);
        let taken = scratch.branches(&self.address, &format!("{wanted}*"))?;
        let later = (2..=MAX_NAMES).map(|n| format!("{wanted}-{n}"));
        std::iter::once(wanted.clone())
            .chain(later)
            .find(|name| !taken.contains(name))
            .ok_or_else(|| format!("too many branches are named {wanted}"))
    }

    /// GitHub's page that creates the pull request of `branch`, filled in, or
    /// that leads to it once there is one. A `body` that is too long is cut at
    /// the end of a line, and says so.
    #[must_use]
    pub fn page(&self, branch: &str, title: &str, body: &str) -> String {
        let mut page = format!(
            "https://github.com/{}/compare/{}...{}?quick_pull=1&title={}",
            self.repository,
            encode(&self.base),
            encode(branch),
            encode(title)
        );
        if body.is_empty() {
            return page;
        }
        page.push_str("&body=");
        let whole = encode(body);
        if page.len() + whole.len() <= MAX_PAGE_BYTES {
            return page + &whole;
        }
        let end = encode(&format!("\n{CUT}"));
        for line in body.split_inclusive('\n') {
            let line = encode(line);
            if page.len() + line.len() + end.len() > MAX_PAGE_BYTES {
                break;
            }
            page.push_str(&line);
        }
        page + &end
    }
}

/// `owner/name` of the repository at `address`, when it is on GitHub.
fn on_github(address: &str) -> Option<&str> {
    let path = GITHUB.iter().find_map(|site| address.strip_prefix(site))?;
    let path = path.strip_suffix('/').unwrap_or(path);
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    let plain = |part: &str| {
        !part.is_empty()
            && part.len() <= MAX_REPOSITORY_CHARS
            && !part.starts_with('.')
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    (plain(owner) && plain(name)).then_some(path)
}

/// The branch for a pull request called `title`.
#[must_use]
pub fn branch_for(title: &str) -> String {
    let mut name = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            name.push(c.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    name.truncate(MAX_NAME_CHARS);
    let name = name.trim_end_matches('-');
    format!(
        "{BRANCH_PREFIX}{}",
        if name.is_empty() { NO_NAME } else { name }
    )
}

/// Whether `branch` is named as one that Ruvi makes.
#[must_use]
pub fn is_own_branch(branch: &str) -> bool {
    let name = branch.strip_prefix(BRANCH_PREFIX).unwrap_or_default();
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
    !name.is_empty() && name.bytes().all(plain)
}

/// `text` for an address. `/` stays: GitHub takes it in a branch's name.
fn encode(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
#[path = "pull_request/tests.rs"]
mod tests;
