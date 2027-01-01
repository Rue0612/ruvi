//! Which files of a review can run without the user calling them: the
//! accepted ones, asked about before it is applied (decision 0038), and those
//! that still wait, marked on its map (decision 0130). Ruvi looks for itself, so the question before a review
//! is applied doesn't depend on what a plugin says.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};
use ruvi_core::sandbox::read_small;
use toml::{Table, Value};

use crate::file_index::walker;

/// File name of a crate's manifest.
pub(super) const MANIFEST_NAME: &str = "Cargo.toml";
/// File name of what tells Git and GitHub how to treat each file.
pub(super) const ATTRIBUTES_NAME: &str = ".gitattributes";
/// Largest manifest read from disk, in bytes.
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
/// Most files and folders looked at for manifests, so that a huge project
/// can't stop the editor.
const MAX_ENTRIES: usize = 500_000;
/// What `crate-type` says of a procedural macro.
const MACRO_TYPE: &str = "proc-macro";
/// Folders of a crate whose files a build never runs.
const TEST_FOLDERS: &[&str] = &["tests", "benches", "examples"];

const BUILD_CODE: &str = "runs at the next build";
const BUILD_SETTINGS: &str = "chooses what the next build runs";
const RUST_ANALYZER: &str = "can name commands for rust-analyzer";
const GIT_HOOK: &str = "can run at the next commit";
const CODE_EDITOR: &str = "can name commands for VS Code";
const AGENT_SETTINGS: &str = "can name commands for AI agents";
const AGENT_TEXT: &str = "AI agents take it as orders";
const CI: &str = "runs on the CI server after a push";
/// Said only of a review that nobody reads in Ruvi.
const SHOWN: &str = "chooses what GitHub shows";

/// File names, in lower case: file systems that ignore case load them in
/// any.
const NAMES: &[(&str, &str)] = &[
    ("build.rs", BUILD_CODE),
    ("cargo.toml", BUILD_SETTINGS),
    ("cargo.lock", BUILD_SETTINGS),
    ("rust-toolchain", BUILD_SETTINGS),
    ("rust-toolchain.toml", BUILD_SETTINGS),
    ("rust-analyzer.toml", RUST_ANALYZER),
    (".rust-analyzer.toml", RUST_ANALYZER),
    (".pre-commit-config.yaml", GIT_HOOK),
    (".mcp.json", AGENT_SETTINGS),
    ("agents.md", AGENT_TEXT),
    ("agents.override.md", AGENT_TEXT),
    ("claude.md", AGENT_TEXT),
    ("claude.local.md", AGENT_TEXT),
    ("gemini.md", AGENT_TEXT),
    ("action.yml", CI),
    ("action.yaml", CI),
    (".gitlab-ci.yml", CI),
    (".travis.yml", CI),
    (".drone.yml", CI),
    (".cirrus.yml", CI),
    (".cirrus.star", CI),
    (".woodpecker.yml", CI),
    (".woodpecker.yaml", CI),
    (".build.yml", CI),
    ("appveyor.yml", CI),
    (".appveyor.yml", CI),
    ("azure-pipelines.yml", CI),
    ("azure-pipelines.yaml", CI),
    ("bitbucket-pipelines.yml", CI),
    ("jenkinsfile", CI),
];
/// Folders, in lower case, whose files all count.
const FOLDERS: &[(&str, &str)] = &[
    (".cargo", BUILD_SETTINGS),
    (".githooks", GIT_HOOK),
    (".husky", GIT_HOOK),
    (".vscode", CODE_EDITOR),
    (".claude", AGENT_SETTINGS),
    (".codex", AGENT_SETTINGS),
    (".gemini", AGENT_SETTINGS),
    (".agents", AGENT_SETTINGS),
    (".agent", AGENT_SETTINGS),
    ("_agents", AGENT_SETTINGS),
    ("_agent", AGENT_SETTINGS),
];
/// Folders of the project's root, in lower case, with CI jobs.
const CI_FOLDERS: &[&str] = &[
    ".github/workflows/",
    ".github/actions/",
    ".gitea/workflows/",
    ".forgejo/workflows/",
    ".circleci/",
    ".buildkite/",
    ".woodpecker/",
    ".semaphore/",
    ".builds/",
    ".teamcity/",
];

/// An accepted file that can run on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RunningFile {
    /// Its path from the project's root.
    pub(crate) path: String,
    /// When it runs, or what it makes run.
    pub(crate) when: &'static str,
}

fn is_candidate(file: &ReviewFile, decision: HunkDecision) -> bool {
    !file.deletes() && file.hunks.iter().any(|h| h.decision == decision)
}

fn needs_build_files(session: &ReviewSession, root: &Path, decision: HunkDecision) -> bool {
    session
        .files
        .iter()
        .filter(|file| is_candidate(file, decision))
        .any(|file| when_by_path(inside(root, file)).is_none())
}

/// Whether `session` has any accepted non-deleted file not classified by [`when_by_path`].
pub(super) fn needs_build_files_for_running(session: &ReviewSession, root: &Path) -> bool {
    needs_build_files(session, root, HunkDecision::Accepted)
}

/// Accepted files of `session` that can run on their own, using `on_disk` when needed.
pub(super) fn running_files_with(
    session: &ReviewSession,
    root: &Path,
    on_disk: Option<&BuildFiles>,
) -> Vec<RunningFile> {
    let empty = BuildFiles::default();
    let mut manifests = needs_build_files_for_running(session, root)
        .then(|| of_review(session, root, Text::Accepted, on_disk.unwrap_or(&empty)));
    session
        .files
        .iter()
        .filter(|file| is_candidate(file, HunkDecision::Accepted))
        .filter_map(|file| {
            let inside = inside(root, file);
            let mut built = || manifests.as_mut().is_some_and(|m| m.build_runs(&file.path));
            let when = when_by_path(inside).or_else(|| built().then_some(BUILD_CODE))?;
            Some(RunningFile {
                path: inside.display().to_string(),
                when,
            })
        })
        .collect()
}

/// The files of `session` with an accepted change that can run on their own.
#[cfg(test)]
pub(crate) fn running_files(session: &ReviewSession, root: &Path) -> Vec<RunningFile> {
    let on_disk =
        needs_build_files_for_running(session, root).then(|| BuildFiles::of_project(root));
    running_files_with(session, root, on_disk.as_ref())
}

/// What a review that nobody reads in Ruvi holds.
pub(super) struct Unread {
    /// The files that have to be read, and why.
    pub(super) files: Vec<RunningFile>,
    /// Whether Ruvi read all that says which files run.
    pub(super) is_sure: bool,
}

/// The files of `session` that count here when nobody reads them: those that
/// can run on their own before or after the change, those that go too, and
/// what changes how GitHub shows the others, in the project at `root`.
pub(super) fn unread_files(session: &ReviewSession, root: &Path) -> Unread {
    let on_disk = BuildFiles::of_project(root);
    let mut as_is = of_review(session, root, Text::Accepted, &on_disk);
    let mut proposed = of_review(session, root, Text::Proposed, &on_disk);
    let changed = session.files.iter().filter(|file| !file.hunks.is_empty());
    let files = changed.filter_map(|file| {
        let inside = inside(root, file);
        let mut built = || as_is.build_runs(&file.path) || proposed.build_runs(&file.path);
        let when = when_by_path(inside)
            .or_else(|| changes_view(inside).then_some(SHOWN))
            .or_else(|| built().then_some(BUILD_CODE))?;
        Some(RunningFile {
            path: inside.display().to_string(),
            when,
        })
    });
    Unread {
        files: files.collect(),
        is_sure: on_disk.is_whole,
    }
}

fn changes_view(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(ATTRIBUTES_NAME))
}

/// Whether `session` has any pending non-deleted file not classified by [`when_by_path`].
pub(super) fn needs_build_files_for_waiting(session: &ReviewSession) -> bool {
    needs_build_files(session, &session.root, HunkDecision::Pending)
}

/// Pending files of `session`, by index, that can run on their own once accepted.
pub(super) fn waiting_files(session: &ReviewSession, on_disk: &BuildFiles) -> BTreeSet<usize> {
    let mut pair = needs_build_files_for_waiting(session).then(|| {
        (
            of_review(session, &session.root, Text::Accepted, on_disk),
            of_review(session, &session.root, Text::Proposed, on_disk),
        )
    });
    session
        .files
        .iter()
        .enumerate()
        .filter(|(_, file)| is_candidate(file, HunkDecision::Pending))
        .filter(|(_, file)| {
            when_by_path(inside(&session.root, file)).is_some()
                || pair
                    .as_mut()
                    .is_some_and(|(a, p)| a.build_runs(&file.path) || p.build_runs(&file.path))
        })
        .map(|(index, _)| index)
        .collect()
}

fn waits(file: &ReviewFile) -> bool {
    let mut hunks = file.hunks.iter();
    hunks.any(|h| h.decision == HunkDecision::Pending)
}

/// The path of `file` from the project's `root`.
fn inside<'a>(root: &Path, file: &'a ReviewFile) -> &'a Path {
    file.path.strip_prefix(root).unwrap_or(&file.path)
}

/// What `path`, from the project's root, alone says about when it runs.
fn when_by_path(path: &Path) -> Option<&'static str> {
    let parts: Vec<String> = path
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    let (name, folders) = parts.split_last()?;
    let whole = parts.join("/");
    if CI_FOLDERS.iter().any(|folder| whole.starts_with(folder)) {
        return Some(CI);
    }
    let folder = FOLDERS
        .iter()
        .find(|(key, _)| folders.iter().any(|f| f == key));
    let named = || NAMES.iter().find(|(key, _)| key == name);
    folder.or_else(named).map(|(_, when)| *when)
}

/// Which text of a reviewed manifest counts.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Text {
    /// With the accepted changes: what is applied.
    Accepted,
    /// With every change, while one of them waits.
    Proposed,
}

/// The files that manifests name for a build to run, wherever they are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct BuildFiles {
    /// By manifest.
    named: BTreeMap<PathBuf, Vec<PathBuf>>,
    /// Whether every manifest was found and read.
    is_whole: bool,
}

impl BuildFiles {
    /// What the manifests on disk under `root` name, without those that Git ignores.
    pub(super) fn of_project(root: &Path) -> Self {
        Self::of_first(root, MAX_ENTRIES)
    }

    /// Cancellable variant of [`Self::of_project`] for background workers.
    pub(super) fn of_project_cancellable(root: &Path, cancel: &AtomicBool) -> Option<Self> {
        Self::of_first_cancellable(root, MAX_ENTRIES, cancel)
    }

    fn of_first(root: &Path, most: usize) -> Self {
        Self::of_first_cancellable(root, most, &AtomicBool::new(false)).unwrap_or_default()
    }

    fn of_first_cancellable(root: &Path, most: usize, cancel: &AtomicBool) -> Option<Self> {
        let mut found = Self {
            named: BTreeMap::new(),
            is_whole: true,
        };
        let mut walk = walker(root, true);
        for (count, entry) in walk.ignore(false).build().enumerate() {
            if count.trailing_zeros() >= 8 && cancel.load(Ordering::Relaxed) {
                return None;
            }
            let Some(entry) = entry.ok().filter(|_| count < most) else {
                found.is_whole = false;
                if count < most {
                    continue;
                }
                break;
            };
            if entry.file_type().is_some_and(|kind| kind.is_dir())
                || entry.file_name() != MANIFEST_NAME
            {
                continue;
            }
            let Some(text) = read_manifest(entry.path()) else {
                found.is_whole = false;
                continue;
            };
            let (Some(folder), Ok(manifest)) = (entry.path().parent(), text.parse()) else {
                continue;
            };
            let files = named_files(folder, &manifest);
            if !files.is_empty() {
                found.named.insert(entry.into_path(), files);
            }
        }
        Some(found)
    }

    /// The same once the `text` of the manifests of `session` is on disk.
    fn after(&self, session: &ReviewSession, text: Text) -> BTreeSet<PathBuf> {
        let is_manifest = |file: &&ReviewFile| file.path.ends_with(MANIFEST_NAME);
        let reviewed: Vec<_> = session.files.iter().filter(is_manifest).collect();
        let kept = self.named.iter();
        let kept = kept.filter(|(path, _)| !reviewed.iter().any(|file| file.path == **path));
        let named = reviewed.iter().filter_map(|file| {
            let manifest = reviewed_text(file, text)?.parse().ok()?;
            Some(named_files(file.path.parent()?, &manifest))
        });
        let kept = kept.flat_map(|(_, files)| files.clone());
        kept.chain(named.flatten()).collect()
    }

    #[cfg(test)]
    pub(super) const fn is_whole_for_test(&self) -> bool {
        self.is_whole
    }
}

/// The text of a reviewed manifest that counts; `None` when it goes.
fn reviewed_text(file: &ReviewFile, text: Text) -> Option<String> {
    if file.is_going() {
        None
    } else if text == Text::Proposed && waits(file) {
        Some(file.after_text())
    } else {
        Some(file.reconstruct_final_text())
    }
}

/// The manifests around some files.
struct Manifests<'a, F> {
    /// The text of the manifest at a path, if there is one.
    text: F,
    /// The project's folder; no manifest above it counts.
    root: &'a Path,
    /// What any manifest names for a build to run.
    named: BTreeSet<PathBuf>,
    /// By folder; `None` where there is no manifest that can be read.
    read: BTreeMap<PathBuf, Option<Table>>,
}

/// Those around the files of `session`, whose own count as `text` says.
fn of_review<'a>(
    session: &'a ReviewSession,
    root: &'a Path,
    text: Text,
    on_disk: &BuildFiles,
) -> Manifests<'a, impl Fn(&Path) -> Option<String>> {
    Manifests {
        text: move |path: &Path| {
            let reviewed = session.files.iter().find(|file| file.path == path);
            match reviewed {
                Some(file) => reviewed_text(file, text),
                None => read_manifest(path),
            }
        },
        root,
        named: on_disk.after(session, text),
        read: BTreeMap::new(),
    }
}

/// When a file of a pull request, by its path, runs on its own, if so.
/// `manifests` are those of its code, by path from its root.
pub(super) fn when_in(
    manifests: &BTreeMap<String, String>,
) -> impl FnMut(&str) -> Option<&'static str> {
    let named = manifests.iter().filter_map(|(path, text)| {
        let folder = Path::new(path).parent()?;
        Some(named_files(folder, &text.parse().ok()?))
    });
    let mut around = Manifests {
        text: |path: &Path| manifests.get(path.to_str()?).cloned(),
        root: Path::new(""),
        named: named.flatten().collect(),
        read: BTreeMap::new(),
    };
    move |path| {
        let path = Path::new(path);
        when_by_path(path).or_else(|| around.build_runs(path).then_some(BUILD_CODE))
    }
}

impl<F: Fn(&Path) -> Option<String>> Manifests<'_, F> {
    /// Whether cargo runs `path` while it builds: a manifest names it for
    /// that, or it is a source of a procedural macro.
    fn build_runs(&mut self, path: &Path) -> bool {
        if self.named.contains(path) {
            return true;
        }
        let root = self.root;
        let folders = path.ancestors().skip(1);
        for folder in folders.take_while(|folder| folder.starts_with(root)) {
            let Some(manifest) = self.in_folder(folder) else {
                continue;
            };
            let inside = path.strip_prefix(folder).unwrap_or(path);
            let is_test = inside.components().next().is_some_and(|first| {
                matches!(first, Component::Normal(name) if TEST_FOLDERS.iter().any(|t| name == *t))
            });
            let is_named = named_files(folder, manifest)
                .iter()
                .any(|file| file == path);
            return is_named || (is_macro(manifest) && !is_test);
        }
        false
    }

    fn in_folder(&mut self, folder: &Path) -> Option<&Table> {
        let text = &self.text;
        self.read
            .entry(folder.to_path_buf())
            .or_insert_with(|| text(&folder.join(MANIFEST_NAME))?.parse().ok())
            .as_ref()
    }
}

/// The text of a regular file of at most [`MAX_MANIFEST_BYTES`].
fn read_manifest(path: &Path) -> Option<String> {
    String::from_utf8(read_small(path, MAX_MANIFEST_BYTES).ok()?).ok()
}

/// Whether the crate of `manifest` is a procedural macro.
fn is_macro(manifest: &Table) -> bool {
    let Some(lib) = manifest.get("lib") else {
        return false;
    };
    let is_on = |key| lib.get(key).and_then(Value::as_bool) == Some(true);
    let is_type = |key| {
        let types = lib.get(key).map_or(&[][..], one_or_more);
        types.iter().any(|kind| kind.as_str() == Some(MACRO_TYPE))
    };
    ["proc-macro", "proc_macro"].into_iter().any(is_on)
        || ["crate-type", "crate_type"].into_iter().any(is_type)
}

/// The values of a key that takes one or a list.
fn one_or_more(value: &Value) -> &[Value] {
    let list = value.as_array().map(Vec::as_slice);
    list.unwrap_or(std::slice::from_ref(value))
}

/// The files that the `manifest` in `folder` names for a build to run: build
/// scripts, and the source of a procedural macro.
fn named_files(folder: &Path, manifest: &Table) -> Vec<PathBuf> {
    let scripts = manifest.get("package").and_then(|p| p.get("build"));
    let source = manifest.get("lib").filter(|_| is_macro(manifest));
    let source = source.and_then(|lib| lib.get("path"));
    let named = scripts.into_iter().chain(source).flat_map(one_or_more);
    let named = named.filter_map(Value::as_str);
    named.map(|file| resolved(&folder.join(file))).collect()
}

/// `path` without `.` and `..`.
fn resolved(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

#[cfg(test)]
#[path = "review_runs_tests.rs"]
mod tests;
