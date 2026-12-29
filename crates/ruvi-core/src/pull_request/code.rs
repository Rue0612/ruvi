//! The code of a pull request, to read it (decision 0090). It is a stranger's:
//! it gets no folder of the project, nothing in it runs, and what a diff
//! would leave out is said in words.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};
use std::time::{Duration, Instant};

use super::git::Scratch;
use super::git::code::{MAX_ASKED, NoEnds, Raw, Side};
use super::{Destination, MAX_TITLE_CHARS, is_plain};

/// How long getting all of it may take.
const CODE_LIMIT: Duration = Duration::from_secs(60);
/// Most files of one pull request; GitHub's page has room for more.
const MAX_FILES: usize = 500;
/// The largest text that is shown.
const MAX_TEXT: u64 = 1024 * 1024;
/// The most text of one pull request.
const MAX_TEXTS: u64 = 32 * 1024 * 1024;
/// Most characters of what the author says about it, as GitHub takes them.
pub(super) const MAX_BODY_CHARS: usize = 65_536;
/// The first characters of an object's name, enough to tell two apart.
const SHORT_OBJECT: usize = 12;
/// How a file starts that Git LFS keeps elsewhere.
const LFS: &str = "version https://git-lfs.github.com/spec/";
/// The manifest that says what cargo runs while it builds.
const MANIFEST: &str = "Cargo.toml";
const RUST: &str = "rs";

const NO_FILE: &str = "000000";
const PROGRAM: &str = "100755";
const LINK: &str = "120000";
const MODULE: &str = "160000";

const IS_LFS: &str = "Git LFS keeps this file elsewhere: only its address is here.";
const LINE_ENDS: &str = "Its line ends change, which the lines don't show.";
const RETURNS: &str = "It has carriage returns inside its lines, shown as ␍.";
/// Stands for a carriage return that ends no line. The editor would start a
/// new row there, and the changes would be marked on the wrong ones.
const RETURN: char = '␍';
const RUNS: &str = "It can now be run as a program.";
const RUNS_NO_MORE: &str = "It can no longer be run as a program.";
const NEW_PROGRAM: &str = "It can be run as a program.";

/// What a pull request does to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeChange {
    Added,
    Changed,
    Removed,
}

/// One file of a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeFile {
    /// Its path from the root of the repository, without `..`.
    pub path: String,
    pub change: CodeChange,
    /// Its text, or words about what it is when that is no text.
    pub before: String,
    pub after: String,
    /// Whether `before` and `after` are the file's own text.
    pub is_text: bool,
    /// What the lines alone don't show, a sentence each.
    pub notes: Vec<String>,
}

/// What the author says about a pull request. Git doesn't know it: a plugin
/// that lists pull requests brings it, as GitHub has it, so it can hold
/// anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequestText {
    pub title: String,
    /// Markdown.
    pub body: String,
    /// Whether it is only the start of it.
    pub is_cut: bool,
    /// The commit that the explanations in it are about, as they say.
    pub written_for: Option<String>,
}

impl PullRequestText {
    /// Keeps as much of both as GitHub takes.
    #[must_use]
    pub fn new(title: &str, body: &str) -> Self {
        Self {
            title: title.chars().take(MAX_TITLE_CHARS).collect(),
            body: body.chars().take(MAX_BODY_CHARS).collect(),
            is_cut: body.chars().nth(MAX_BODY_CHARS).is_some(),
            written_for: None,
        }
    }
}

/// A pull request with its code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequestCode {
    pub number: u32,
    /// `owner/name` on GitHub.
    pub repository: String,
    /// The branch it is compared with.
    pub base: String,
    /// Whether that is the branch that the project works on.
    pub is_usual_base: bool,
    /// The first line of its first commit. Git doesn't know its title.
    pub subject: String,
    /// What the author says about it, when a list brought it.
    pub text: Option<PullRequestText>,
    /// Its newest commit.
    pub commit: String,
    /// The paths that changed after the commit its text was written for.
    /// `None` when that isn't one of its commits.
    pub changed_since: Option<BTreeSet<String>>,
    /// The files, in the order of their paths.
    pub files: Vec<CodeFile>,
    /// The cargo manifests above its Rust files, as they are in it.
    pub manifests: BTreeMap<String, String>,
}

impl PullRequestCode {
    /// Its page on GitHub.
    #[must_use]
    pub fn page(&self) -> String {
        page_of(&self.repository, self.number)
    }
}

/// The page on GitHub of pull request `number` of `repository`.
#[must_use]
pub fn page_of(repository: &str, number: u32) -> String {
    format!("https://github.com/{repository}/pull/{number}")
}

impl Destination {
    /// Where the code of its pull requests is. Not the address of the
    /// project, which can hold a login or go through SSH.
    fn public_address(&self) -> String {
        if cfg!(test) {
            return self.address.clone();
        }
        format!("https://github.com/{}.git", self.repository)
    }

    /// The repository, `owner/name`, whose pull requests can be read here.
    ///
    /// # Errors
    /// Why none can, for the user.
    pub fn readable(&self) -> Result<&str, String> {
        // A pull request of one is not told apart from one of the other.
        match &self.gets_from {
            Some(from) => Err(format!(
                "this project gets its code from {from} and sends it to {}",
                self.repository
            )),
            None => Ok(&self.repository),
        }
    }

    /// Gets the code of pull request `number` of the project, compared with
    /// where it left `base`, or [`Self::base`]. `text` is what the author
    /// says about it, if known. Takes as long as the network does.
    ///
    /// # Errors
    /// Why it can't be read, for the user.
    pub fn code(
        &self,
        number: u32,
        base: Option<&str>,
        text: Option<PullRequestText>,
    ) -> Result<PullRequestCode, String> {
        let repository = self.readable()?;
        let base = base.unwrap_or(&self.base);
        if !is_plain(base) || base.is_empty() {
            return Err(format!(
                "`{}` is not the name of a branch",
                base.escape_debug()
            ));
        }
        let deadline = Instant::now() + CODE_LIMIT;
        let scratch = Scratch::to_read(&self.public_address(), deadline)?;
        let wanted = (
            format!("refs/pull/{number}/head"),
            format!("refs/heads/{base}"),
        );
        let ends = scratch.ends(&wanted.0, &wanted.1);
        let (head, tip) = ends.map_err(|why| match why {
            NoEnds::NoHead => format!("{repository} has no pull request {number}"),
            NoEnds::NoBase => format!("{repository} has no branch {base}"),
            NoEnds::WantsLogin => {
                format!("GitHub shows {repository} only with a login, which Ruvi doesn't send")
            }
            NoEnds::Other(why) => why,
        })?;
        let start = scratch
            .shared(&tip, &head)?
            .ok_or_else(|| format!("it shares no commit with {base}"))?;
        let raw = scratch.differences(&start, &head)?;
        if raw.is_empty() {
            return Err(format!("{base} has all of its code already"));
        }
        if raw.len() > MAX_FILES {
            let files = raw.len();
            return Err(format!(
                "it has {files} files, more than the {MAX_FILES} shown here"
            ));
        }
        let manifests = scratch.objects(&head, &manifests_above(&raw))?;
        let held = Held::get(&scratch, &raw, manifests.values())?;
        let text_of = |object: &String| match held.0.get(object) {
            Some(Content::Text(text)) => Some(text.clone()),
            _ => None,
        };
        let manifests = manifests
            .iter()
            .filter_map(|(path, object)| Some((path.clone(), text_of(object)?)));
        let written_for = text.as_ref().and_then(|text| text.written_for.as_deref());
        let changed_since = match written_for {
            Some(commit) => scratch.changed_after(commit, (&start, &head))?,
            None => None,
        };
        Ok(PullRequestCode {
            number,
            changed_since,
            repository: repository.to_owned(),
            is_usual_base: base == self.base,
            base: base.to_owned(),
            subject: scratch.first_subject(&start, &head)?,
            text,
            manifests: manifests.collect(),
            files: raw
                .iter()
                .map(|raw| file_of(raw, &held))
                .collect::<Result<_, _>>()?,
            commit: head,
        })
    }
}

/// Where a manifest of a changed Rust file can be.
fn manifests_above(raw: &[Raw]) -> Vec<String> {
    let mut paths = BTreeSet::new();
    for raw in raw {
        let Ok(path) = std::str::from_utf8(&raw.path) else {
            continue;
        };
        let path = Path::new(path);
        if path.extension().is_some_and(|extension| extension == RUST) {
            let above = path.ancestors().skip(1).map(|folder| folder.join(MANIFEST));
            paths.extend(above.filter_map(|path| path.to_str().map(str::to_owned)));
        }
    }
    paths.into_iter().collect()
}

/// What an object holds.
#[derive(Debug)]
enum Content {
    Text(String),
    /// No text, with its size.
    Binary(u64),
    /// More than is shown, with its size.
    Large(u64),
}

/// What the objects of a pull request hold.
#[derive(Debug, Default)]
struct Held(BTreeMap<String, Content>);

impl Held {
    fn get<'a>(
        scratch: &Scratch,
        raw: &'a [Raw],
        others: impl Iterator<Item = &'a String>,
    ) -> Result<Self, String> {
        let sides = raw.iter().flat_map(|raw| [&raw.before, &raw.after]);
        // The commit of another repository is not in this one.
        let files = sides.filter(|side| ![NO_FILE, MODULE].contains(&&*side.mode));
        let objects = files.map(|side| &side.object).chain(others);
        let objects: Vec<&str> = objects
            .map(String::as_str)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        scratch.get(&objects)?;
        let sizes = scratch.sizes(&objects)?;
        let (mut held, mut left) = (BTreeMap::new(), MAX_TEXTS);
        let (mut asked, mut asked_bytes) = (Vec::new(), 0);
        let mut take = |asked: &mut Vec<&str>| -> Result<(), String> {
            for (object, bytes) in scratch.texts(asked)? {
                let size = bytes.len() as u64;
                held.insert(object, content(bytes).unwrap_or(Content::Binary(size)));
            }
            asked.clear();
            Ok(())
        };
        let mut large = Vec::new();
        for object in objects {
            let size = *sizes.get(object).ok_or("GitHub left out a part of it")?;
            if size > MAX_TEXT || size > left {
                large.push((object.to_owned(), Content::Large(size)));
                continue;
            }
            left -= size;
            if asked_bytes + size > MAX_ASKED {
                take(&mut asked)?;
                asked_bytes = 0;
            }
            asked.push(object);
            asked_bytes += size;
        }
        if !asked.is_empty() {
            take(&mut asked)?;
        }
        held.extend(large);
        Ok(Self(held))
    }

    /// What `side` shows, and whether it is the text of a file.
    fn shown(&self, side: &Side) -> Result<(String, bool), String> {
        let short = side.object.get(..SHORT_OBJECT).unwrap_or(&side.object);
        if side.mode == NO_FILE {
            return Ok((String::new(), true));
        }
        if side.mode == MODULE {
            let what = "Code of another repository, which isn't shown, at its commit";
            return Ok((format!("{what} {short}\n"), false));
        }
        let content = self.0.get(&side.object);
        let content = content.ok_or("GitHub left out a part of it")?;
        Ok(match content {
            Content::Text(to) if side.mode == LINK => (format!("A link to: {to}\n"), false),
            Content::Text(text) => (text.clone(), true),
            Content::Binary(size) => (
                format!("Not text, so it isn't shown: {size} bytes, {short}\n"),
                false,
            ),
            Content::Large(size) => (format!("Too large to show: {size} bytes, {short}\n"), false),
        })
    }
}

/// `bytes` as text, when a person can read it as that.
fn content(bytes: Vec<u8>) -> Option<Content> {
    if bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok().map(Content::Text)
}

fn file_of(raw: &Raw, held: &Held) -> Result<CodeFile, String> {
    let (old, new) = (&raw.before, &raw.after);
    let change = match (old.mode == NO_FILE, new.mode == NO_FILE) {
        (true, _) => CodeChange::Added,
        (_, true) => CodeChange::Removed,
        _ => CodeChange::Changed,
    };
    let (mut before, is_old_text) = held.shown(old)?;
    let (mut after, is_new_text) = held.shown(new)?;
    let mut is_text = is_old_text && is_new_text;
    let mut notes = Vec::new();
    let program = match (old.mode == PROGRAM, new.mode == PROGRAM) {
        (false, true) if change == CodeChange::Added => Some(NEW_PROGRAM),
        (false, true) => Some(RUNS),
        (true, false) if change == CodeChange::Changed => Some(RUNS_NO_MORE),
        _ => None,
    };
    if is_text && (before.starts_with(LFS) || after.starts_with(LFS)) {
        notes.push(IS_LFS.to_owned());
    }
    if change == CodeChange::Changed && before.contains("\r\n") != after.contains("\r\n") {
        notes.push(LINE_ENDS.to_owned());
    }
    if is_text {
        let marked = [&mut before, &mut after].map(mark_returns);
        if marked.contains(&true) {
            notes.push(RETURNS.to_owned());
        }
    }
    if before == after {
        // Without lines that differ nobody would be asked about it.
        is_text = false;
        (before, after) = match change {
            CodeChange::Added => (String::new(), "An empty file\n".to_owned()),
            CodeChange::Removed => ("An empty file\n".to_owned(), String::new()),
            CodeChange::Changed => (
                format!("Its mode: {}\n", old.mode),
                format!("Its mode: {}\n", new.mode),
            ),
        };
    }
    notes.extend(program.map(str::to_owned));
    let path = path_of(&raw.path)?;
    Ok(CodeFile {
        path,
        change,
        before,
        after,
        is_text,
        notes,
    })
}

/// Shows the carriage returns of `text` that end no line. Returns whether
/// there were any.
fn mark_returns(text: &mut String) -> bool {
    let ends = text.matches("\r\n").count();
    if text.matches('\r').count() == ends {
        return false;
    }
    let lines = text.split("\r\n");
    let lines: Vec<_> = lines
        .map(|line| line.replace('\r', RETURN.encode_utf8(&mut [0; 4])))
        .collect();
    *text = lines.join("\r\n");
    true
}

/// `bytes` as a path inside the repository.
fn path_of(bytes: &[u8]) -> Result<String, String> {
    let path = String::from_utf8_lossy(bytes).into_owned();
    let inside = Path::new(&path)
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    if !inside || path.is_empty() {
        let shown = path.escape_debug();
        return Err(format!("`{shown}` is not the path of a file"));
    }
    Ok(path)
}
