//! Sends accepted code to GitHub, on a branch of its own (decision 0122).
//!
//! The project's repository is only read, and none of its objects. The commit
//! is made in a repository that lasts as long as the sending, gets what it
//! needs from GitHub and has nothing of the project's configuration but the
//! user's name: no hook, filter or program that the project names can run. The
//! user's own configuration counts, so their key signs the commit and their
//! login pushes it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod code;
mod folder;
mod git;
mod join;
mod newest;
mod project;
mod settings;
mod standing;
mod ticket;

pub use code::{CodeChange, CodeFile, PullRequestCode, PullRequestText, page_of};
pub use folder::discard_all;
use git::Scratch;
use project::{check_filters, is_ignored, project_git};
pub use settings::Identity;
use settings::Settings;
pub use standing::Standing;
pub use ticket::{Continued, Tickets};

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
/// How long reading what a sending needs of the project may take.
const READ_LIMIT: Duration = Duration::from_secs(10);
/// How long all of a sending may take, with a key to touch.
const SEND_LIMIT: Duration = Duration::from_secs(180);
/// Longest part of an owner's or repository's name.
const MAX_REPOSITORY_CHARS: usize = 100;
/// Longest address of a page; GitHub refuses much longer ones.
const MAX_PAGE_BYTES: usize = 6000;
/// Ends a description that is longer than GitHub takes.
const CUT_HERE: &str = "\n\n_The rest didn't fit here._\n";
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
    /// Where the project gets its code from, when it is not `repository`.
    pub gets_from: Option<String>,
    /// Who the project says that the user is.
    pub identity: Option<Identity>,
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
    /// Whether `before` is a text of the pull request, not the user's file.
    pub on_pull: bool,
}

/// What was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub branch: String,
    pub commit: String,
    /// The files with code that no review showed, by their path in the
    /// repository: newer code there was joined into them, or they are somebody
    /// else's work on a pull request that was closed.
    pub joined: Vec<String>,
}

impl Destination {
    /// Where the changes of the project in `folder` go. `None` when it has no
    /// remote on GitHub, or says that its files are somewhere else.
    #[must_use]
    pub fn find(folder: &Path) -> Option<Self> {
        let deadline = Instant::now() + FIND_LIMIT;
        let ask = |args: &[&str]| project_git(folder, args, deadline);
        let root = root_of(folder, deadline)?;
        // Where the user pushes, which can be written in another way.
        let address = ask(&["remote", "get-url", "--push", REMOTE])?;
        let repository = on_github(&address)?.to_owned();
        let source = ask(&["remote", "get-url", REMOTE])?;
        // An address elsewhere can hold a password, so it isn't shown.
        let source = on_github(&source).unwrap_or("outside GitHub");
        let gets_from = (source != repository).then(|| source.to_owned());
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
        // It says why when the user sends.
        let settings = Settings::read(&root, deadline).unwrap_or_default();
        is_plain(&base).then_some(Self {
            gets_from,
            identity: settings.identity,
            root,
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

    /// The folder of the whole project.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `path` from the project's root, as Git writes it.
    ///
    /// # Errors
    /// When it is not in the project.
    pub fn inside(&self, path: &Path) -> Result<String, String> {
        let inside = path.strip_prefix(&self.root).ok().and_then(Path::to_str);
        inside
            .map(|inside| inside.replace(std::path::MAIN_SEPARATOR, "/"))
            .ok_or_else(|| format!("{} is not in the project", path.display()))
    }

    /// Commits `changes` on the newest [`Self::base`] and pushes them to a new
    /// branch named after `title`, or adds them to the branch of `continued`
    /// while that is not merged. When it was closed, the new branch starts
    /// from what was sent there before. A change of a file that is in there already,
    /// but was made on the user's file, brings the newest base branch too.
    /// Takes as long as the network does.
    ///
    /// # Errors
    /// Why nothing was sent, for the user.
    pub fn send(
        &self,
        title: &str,
        changes: &[Change],
        continued: Option<&Continued>,
    ) -> Result<Sent, String> {
        let (settings, paths) = self.read_project(changes)?;
        let paths: Vec<_> = paths.iter().map(String::as_str).collect();
        let deadline = Instant::now() + SEND_LIMIT;
        let scratch = Scratch::new(&self.address, &settings, continued.is_some(), deadline)?;
        let newest = scratch.fetch(&format!("refs/heads/{}", self.base))?;
        let open = match continued {
            Some(earlier) if earlier.standing == Standing::Open => {
                self.still_open(&scratch, earlier, &newest)?
            }
            _ => None,
        };
        let closed = match continued {
            Some(earlier) if earlier.standing == Standing::Closed => {
                scratch.not_in(earlier, &newest)?
            }
            _ => None,
        };
        let tip = open.as_ref().map(|(_, tip)| tip).or(closed.as_ref());
        let start = tip.unwrap_or(&newest);
        let solving = continued.filter(|earlier| {
            let mut solved = changes.iter().zip(&paths);
            tip.is_some() && solved.any(|(c, path)| earlier.is_solved_by(path, c.on_pull))
        });
        let there = if let Some(earlier) = solving {
            scratch.join_newest(earlier, (start, &newest), changes, &paths)?
        } else {
            scratch.start_from(start)?;
            scratch.entries(start, &paths)?
        };
        let mut joined = match (continued, &closed) {
            (Some(earlier), Some(sent)) => scratch.never_reviewed(earlier, sent, &newest)?,
            _ => Vec::new(),
        };
        for (change, &path) in changes.iter().zip(&paths) {
            let added = scratch.add(there.get(path), path, change);
            if added.map_err(|why| format!("{path} {why}"))?
                && !joined.iter().any(|known| known == path)
            {
                joined.push(path.to_owned());
            }
        }
        let tree = scratch.tree(start)?;
        // The changes can bring attributes too.
        scratch.check_filters(&tree, &paths)?;
        let parents = scratch.parents(start, solving.map(|_| &*newest))?;
        let commit = scratch.commit(&parents, &tree, title, settings.signs())?;
        let (branch, was) = match open {
            Some((branch, tip)) => (branch, tip),
            None => (free_name(&scratch, title)?, String::new()),
        };
        scratch.push(&commit, &branch, &was)?;
        Ok(Sent {
            branch,
            commit,
            joined,
        })
    }

    /// The settings that count, and the paths of `changes` for Git, when all
    /// of them may leave.
    fn read_project(&self, changes: &[Change]) -> Result<(Settings, Vec<String>), String> {
        let deadline = Instant::now() + READ_LIMIT;
        let settings = Settings::read(&self.root, deadline)?;
        if settings.identity != self.identity {
            return Err("the project changed who commits since the question".to_owned());
        }
        let mut paths = Vec::with_capacity(changes.len());
        for change in changes {
            let path = self.inside(&change.path)?;
            let ignored = is_ignored(&self.root, &path, &settings, deadline);
            // As `git add` does: it is often where secrets are.
            if ignored.map_err(|why| format!("{path} {why}"))? {
                return Err(format!("{path} is ignored by Git, so it stays here"));
            }
            paths.push(path);
        }
        let all: Vec<_> = paths.iter().map(String::as_str).collect();
        check_filters(&self.root, &all, deadline)?;
        Ok((settings, paths))
    }

    /// The branch of `earlier` and its newest commit. `None` when `newest`,
    /// of the base branch, has its code: then a new one starts there, whatever
    /// has the old name now.
    fn still_open(
        &self,
        scratch: &Scratch,
        earlier: &Continued,
        newest: &str,
    ) -> Result<Option<(String, String)>, String> {
        let Continued { branch, .. } = earlier;
        let commit = earlier.known_commit()?;
        let there = scratch.branches(branch)?.contains_key(branch);
        let tip = there
            .then(|| scratch.fetch(&format!("refs/heads/{branch}")))
            .transpose()?;
        let is_there = match &tip {
            Some(tip) => scratch.is_in(commit, tip)?,
            None => false,
        };
        // GitHub keeps the commits of a pull request.
        let known = is_there || scratch.fetch(commit).is_ok();
        if known && scratch.has_all_of(newest, commit)? {
            return Ok(None);
        }
        match tip {
            Some(tip) if is_there => Ok(Some((branch.clone(), tip))),
            Some(_) => Err(format!("somebody replaced the branch {branch}")),
            None => Err(format!(
                "the branch {branch} is gone, and its code is not in {}",
                self.base
            )),
        }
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

/// `body` as it fits in a pull request: cut at the end of a line when it is
/// longer than GitHub takes, and then it says so.
#[must_use]
pub fn fitted(body: String) -> String {
    if body.chars().nth(code::MAX_BODY_CHARS).is_none() {
        return body;
    }
    let room = code::MAX_BODY_CHARS - CUT_HERE.chars().count();
    let end = body
        .char_indices()
        .nth(room)
        .map_or(body.len(), |(at, _)| at);
    let start = &body[..end];
    let start = start.rfind('\n').map_or(start, |line| &start[..line]);
    format!("{}{CUT_HERE}", start.trim_end())
}

/// The root of the project that `folder` is in, without links. `None` when its
/// configuration puts the files anywhere but beside its repository, or in a
/// place without `folder`: the paths in the commit would not be those that the
/// user knows.
fn root_of(folder: &Path, deadline: Instant) -> Option<PathBuf> {
    let git_dir = |dir: &Path| project_git(dir, &["rev-parse", "--absolute-git-dir"], deadline);
    let root = PathBuf::from(project_git(
        folder,
        &["rev-parse", "--show-toplevel"],
        deadline,
    )?);
    let root = root.canonicalize().ok()?;
    if !folder.canonicalize().ok()?.starts_with(&root) {
        return None;
    }
    let beside = root.join(".git").exists() && git_dir(&root)? == git_dir(folder)?;
    beside.then_some(root)
}

/// The first name after `title` that no branch of the remote has.
fn free_name(scratch: &Scratch, title: &str) -> Result<String, String> {
    let wanted = branch_for(title);
    let taken = scratch.branches(&format!("{wanted}*"))?;
    let later = (2..=MAX_NAMES).map(|n| format!("{wanted}-{n}"));
    std::iter::once(wanted.clone())
        .chain(later)
        .find(|name| !taken.contains_key(name))
        .ok_or_else(|| format!("too many branches are named {wanted}"))
}

/// Whether the name of a branch reads as it is.
fn is_plain(branch: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./".contains(c);
    !branch.is_empty()
        && !branch.starts_with('-')
        && !branch.starts_with('/')
        && !branch.ends_with('/')
        && !branch.contains("..")
        && !branch.contains("@{")
        && !branch.contains("//")
        && branch.chars().all(plain)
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
