//! What reading the code of a pull request asks of Git (decision 0090). Git
//! answers from objects alone: it writes no file of the pull request, and
//! runs nothing that the code or a configuration names.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::process::Stdio;
use std::time::Instant;

use super::{ASKS_NOBODY, MAX_BYTES, NO_TEXTS, REMOTE, Scratch, explain};
use crate::pull_request::settings::Settings;

/// Where Git keeps the two ends of what is read.
const HEAD: &str = "refs/ruvi/head";
const BASE: &str = "refs/ruvi/base";
/// Nothing but this is needed to read what is public.
const READS_BY: &str = if cfg!(test) { "file" } else { "https" };
/// What Git says of a branch or a pull request that isn't there.
const NOT_THERE: &str = "couldn't find remote ref ";
/// What Git says when GitHub wants a login to go on.
const WANTS_LOGIN: [&str; 3] = [
    "could not read Username",
    "could not read Password",
    "Authentication failed",
];

/// How a path differs between two commits: its mode and object before and
/// after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::pull_request) struct Raw {
    pub(in crate::pull_request) path: Vec<u8>,
    pub(in crate::pull_request) before: Side,
    pub(in crate::pull_request) after: Side,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::pull_request) struct Side {
    pub(in crate::pull_request) mode: String,
    pub(in crate::pull_request) object: String,
}

/// Why the two ends of a pull request didn't arrive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::pull_request) enum NoEnds {
    NoHead,
    NoBase,
    /// GitHub asks who the user is, which Ruvi doesn't say.
    WantsLogin,
    Other(String),
}

impl Scratch {
    /// An empty repository to read public code from `address`, with none of
    /// the user's settings: their login stays here, and `address` is where
    /// it goes.
    pub(in crate::pull_request) fn to_read(
        address: &str,
        deadline: Instant,
    ) -> Result<Self, String> {
        let mut scratch = Self::new(address, &Settings::default(), true, deadline)?;
        // `.netrc` and Git's own files are looked for there.
        let home = scratch.dir.path().display().to_string();
        let env = [
            ("HOME", home.as_str()),
            ("XDG_CONFIG_HOME", home.as_str()),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_ALLOW_PROTOCOL", READS_BY),
            ("GIT_ASKPASS", ASKS_NOBODY),
            ("SSH_ASKPASS", ASKS_NOBODY),
        ];
        let env = env.map(|(name, value)| (name.to_owned(), value.to_owned()));
        scratch.env.extend(env);
        Ok(scratch)
    }

    #[cfg(test)]
    pub(in crate::pull_request) fn env_value(&self, name: &str) -> String {
        let mut env = self.env.iter();
        env.find(|(known, _)| known == name).unwrap().1.clone()
    }

    /// Gets `head` and `base`, two refs of the remote, without the texts of
    /// their files: their commits.
    pub(in crate::pull_request) fn ends(
        &self,
        head: &str,
        base: &str,
    ) -> Result<(String, String), NoEnds> {
        let wanted = [format!("+{head}:{HEAD}"), format!("+{base}:{BASE}")];
        let mut fetch = self.git(&["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"]);
        fetch
            .args(["--no-recurse-submodules", NO_TEXTS, "--", REMOTE])
            .args(&wanted);
        let (status, _, errors) = self.output(fetch).map_err(NoEnds::Other)?;
        if status != Some(0) {
            let lacks = |name: &str| errors.contains(&format!("{NOT_THERE}{name}"));
            return Err(if lacks(head) {
                NoEnds::NoHead
            } else if lacks(base) {
                NoEnds::NoBase
            } else if WANTS_LOGIN.iter().any(|said| errors.contains(said)) {
                NoEnds::WantsLogin
            } else {
                NoEnds::Other(explain(&errors))
            });
        }
        let commit = |name: &str| {
            let name = format!("{name}^{{commit}}");
            self.run(self.git(&["rev-parse", "--verify", &name]))
                .map_err(NoEnds::Other)
        };
        Ok((commit(HEAD)?, commit(BASE)?))
    }

    /// The newest commit that both have; `None` when they share none.
    pub(in crate::pull_request) fn shared(
        &self,
        one: &str,
        other: &str,
    ) -> Result<Option<String>, String> {
        match self.output(self.git(&["merge-base", one, other]))? {
            (Some(0), said, _) => Ok(Some(String::from_utf8_lossy(&said).trim().to_owned())),
            (Some(1), ..) => Ok(None),
            (.., errors) => Err(explain(&errors)),
        }
    }

    /// The first line of the oldest commit that `head` has after `start`.
    pub(in crate::pull_request) fn first_subject(
        &self,
        start: &str,
        head: &str,
    ) -> Result<String, String> {
        let range = format!("{start}..{head}");
        let log = ["log", "--no-merges", "--topo-order", "--format=%s", &range];
        let (status, said, errors) = self.output(self.git(&log))?;
        if status != Some(0) {
            return Err(explain(&errors));
        }
        let said = String::from_utf8_lossy(&said);
        Ok(said.lines().last().unwrap_or_default().to_owned())
    }

    /// The paths that changed after `commit`, one that the pull request from
    /// `start` to `head` has; `None` for any other. A stranger wrote
    /// `commit`: only a whole name goes to Git.
    pub(in crate::pull_request) fn changed_after(
        &self,
        commit: &str,
        (start, head): (&str, &str),
    ) -> Result<Option<BTreeSet<String>>, String> {
        let is_name = commit.len() == head.len() && commit.bytes().all(|b| b.is_ascii_hexdigit());
        if !is_name {
            return Ok(None);
        }
        let list = self.run(self.git(&["rev-list", &format!("{start}..{head}")]))?;
        if !list.lines().any(|known| known.eq_ignore_ascii_case(commit)) {
            return Ok(None);
        }
        let changed = self.differences(commit, head)?.into_iter();
        let changed = changed.map(|raw| String::from_utf8_lossy(&raw.path).into_owned());
        Ok(Some(changed.collect()))
    }

    /// Every path that differs between the commits `from` and `to`. A file
    /// that moved is one that goes and one that comes.
    pub(in crate::pull_request) fn differences(
        &self,
        from: &str,
        to: &str,
    ) -> Result<Vec<Raw>, String> {
        let args = ["diff-tree", "-r", "-z", "--raw", "--no-abbrev"];
        let mut diff = self.git(&args);
        diff.args(["--no-renames", "--no-ext-diff", "--no-textconv"])
            .args(["--ignore-submodules=none", from, to, "--"]);
        let (status, said, errors) = self.output(diff)?;
        if status != Some(0) {
            return Err(explain(&errors));
        }
        parse(&said).ok_or_else(|| "Git's list of changes can't be read".to_owned())
    }

    /// The objects of the files at `paths` that `commit` has, by path.
    pub(in crate::pull_request) fn objects(
        &self,
        commit: &str,
        paths: &[String],
    ) -> Result<BTreeMap<String, String>, String> {
        if paths.is_empty() {
            return Ok(BTreeMap::new());
        }
        let mut list = self.git(&["--literal-pathspecs", "ls-tree", "-z", "--full-tree"]);
        list.args([commit, "--"]).args(paths);
        let said = self.run(list)?;
        let file = |line: &str| {
            // `<mode> <type> <object>\t<name>`
            let (what, name) = line.split_once('\t')?;
            let mut fields = what.split(' ').skip(1);
            let is_file = fields.next()? == "blob";
            is_file.then_some((name.to_owned(), fields.next()?.to_owned()))
        };
        Ok(said.split_terminator('\0').filter_map(file).collect())
    }

    /// Gets the texts `objects` from the remote.
    pub(in crate::pull_request) fn get(&self, objects: &[&str]) -> Result<(), String> {
        if objects.is_empty() {
            return Ok(());
        }
        // All of them are asked for: having none makes it one question.
        let mut get = self.git(&["-c", "fetch.negotiationAlgorithm=noop", "fetch"]);
        get.args(["--quiet", "--no-tags", "--no-write-fetch-head", NO_TEXTS])
            .args(["--no-recurse-submodules", "--", REMOTE])
            .args(objects);
        self.run(get).map(|_| ())
    }

    /// How many bytes each of `objects` has.
    pub(in crate::pull_request) fn sizes(
        &self,
        objects: &[&str],
    ) -> Result<BTreeMap<String, u64>, String> {
        let said = self.ask("--batch-check=%(objectname) %(objectsize)", objects)?;
        let said = String::from_utf8_lossy(&said);
        let size = |line: &str| {
            let (object, size) = line.split_once(' ')?;
            Some((object.to_owned(), size.parse().ok()?))
        };
        Ok(said.lines().filter_map(size).collect())
    }

    /// What `objects` hold. Together they have at most [`MAX_BYTES`].
    pub(in crate::pull_request) fn texts(
        &self,
        objects: &[&str],
    ) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let said = self.ask("--batch=%(objectname) %(objectsize)", objects)?;
        let mut texts = BTreeMap::new();
        let mut left = said.as_slice();
        while let Some(end) = left.iter().position(|byte| *byte == b'\n') {
            let head = String::from_utf8_lossy(&left[..end]).into_owned();
            left = &left[end + 1..];
            let Some((object, size)) = head.split_once(' ') else {
                break;
            };
            // One that isn't there says so, and has nothing after it.
            let Ok(size) = size.parse::<usize>() else {
                continue;
            };
            let text = left.get(..size).ok_or("Git ended early")?;
            texts.insert(object.to_owned(), text.to_vec());
            // A line break ends each.
            left = left.get(size + 1..).unwrap_or_default();
        }
        Ok(texts)
    }

    /// What `git cat-file <how>` says of `objects`.
    fn ask(&self, how: &str, objects: &[&str]) -> Result<Vec<u8>, String> {
        let asked = self.write("asked", &format!("{}\n", objects.join("\n")))?;
        let asked = File::open(asked).map_err(|err| format!("can't be read: {err}"))?;
        let mut command = self.git(&["cat-file", how]);
        // What didn't come with the others is not worth a question each.
        command.env("GIT_NO_LAZY_FETCH", "1");
        let (status, said, errors) = self.output_by(command, Stdio::from(asked), self.deadline)?;
        if status != Some(0) {
            return Err(explain(&errors));
        }
        Ok(said)
    }
}

/// The most that [`Scratch::texts`] may be asked for at once: Git adds a line
/// to each.
pub(in crate::pull_request) const MAX_ASKED: u64 = MAX_BYTES / 2;

/// `:<mode> <mode> <object> <object> <status>` and a path, each ended by a
/// NUL.
fn parse(said: &[u8]) -> Option<Vec<Raw>> {
    let mut fields = said.split(|byte| *byte == 0);
    let mut found = Vec::new();
    while let Some(what) = fields.next().filter(|what| !what.is_empty()) {
        let what = std::str::from_utf8(what).ok()?.strip_prefix(':')?;
        let mut what = what.split(' ').map(str::to_owned);
        let (old, new) = (what.next()?, what.next()?);
        let (from, to) = (what.next()?, what.next()?);
        found.push(Raw {
            path: fields.next()?.to_vec(),
            before: Side {
                mode: old,
                object: from,
            },
            after: Side {
                mode: new,
                object: to,
            },
        });
    }
    Some(found)
}
