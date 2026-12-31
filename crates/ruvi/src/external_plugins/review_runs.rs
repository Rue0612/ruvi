//! Which files of a review can run without the user calling them: the
//! accepted ones, asked about before it is applied (decision 0038), and those
//! that still wait, marked on its map (decision 0130). Ruvi looks for itself, so the question before a review
//! is applied doesn't depend on what a plugin says.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};
use ruvi_core::sandbox::read_small;
use toml::{Table, Value};

/// File name of a crate's manifest.
const MANIFEST_NAME: &str = "Cargo.toml";
/// Largest manifest read from disk, in bytes.
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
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
const CI_FOLDERS: &[&str] = &[".github/workflows/", ".github/actions/"];

/// An accepted file that can run on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RunningFile {
    /// Its path from the project's root.
    pub(crate) path: String,
    /// When it runs, or what it makes run.
    pub(crate) when: &'static str,
}

/// The files of `session` with an accepted change that can run on their
/// own.
pub(crate) fn running_files(session: &ReviewSession) -> Vec<RunningFile> {
    // A deleted file runs no more.
    let accepted = |file: &&ReviewFile| {
        !file.deletes()
            && file
                .hunks
                .iter()
                .any(|h| h.decision == HunkDecision::Accepted)
    };
    let mut manifests = Manifests::new(session, Text::Accepted);
    session
        .files
        .iter()
        .filter(accepted)
        .filter_map(|file| {
            let inside = inside(session, file);
            let when = when_by_path(inside)
                .or_else(|| manifests.build_runs(&file.path).then_some(BUILD_CODE))?;
            Some(RunningFile {
                path: inside.display().to_string(),
                when,
            })
        })
        .collect()
}

/// The files of `session`, by index, with a change that waits for an answer
/// and that can run on their own once it is accepted. A manifest that waits
/// too counts both as it is and as it is proposed.
pub(super) fn waiting_files(session: &ReviewSession) -> BTreeSet<usize> {
    let mut as_is = Manifests::new(session, Text::Accepted);
    let mut proposed = Manifests::new(session, Text::Proposed);
    let files = session.files.iter().enumerate();
    let waiting = files.filter(|(_, file)| !file.deletes() && waits(file));
    let running = waiting.filter(|(_, file)| {
        when_by_path(inside(session, file)).is_some()
            || as_is.build_runs(&file.path)
            || proposed.build_runs(&file.path)
    });
    running.map(|(index, _)| index).collect()
}

fn waits(file: &ReviewFile) -> bool {
    let mut hunks = file.hunks.iter();
    hunks.any(|h| h.decision == HunkDecision::Pending)
}

/// The path of `file` from the project's root.
fn inside<'a>(session: &ReviewSession, file: &'a ReviewFile) -> &'a Path {
    file.path.strip_prefix(&session.root).unwrap_or(&file.path)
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

/// The manifests around the reviewed files.
struct Manifests<'a> {
    session: &'a ReviewSession,
    text: Text,
    /// By folder; `None` where there is no manifest that can be read.
    read: BTreeMap<PathBuf, Option<Table>>,
}

impl<'a> Manifests<'a> {
    const fn new(session: &'a ReviewSession, text: Text) -> Self {
        Self {
            session,
            text,
            read: BTreeMap::new(),
        }
    }

    /// Whether cargo runs `path` while it builds: it is a build script the
    /// manifest names, or a source of a procedural macro.
    fn build_runs(&mut self, path: &Path) -> bool {
        let root = self.session.root.clone();
        let folders = path.ancestors().skip(1);
        for folder in folders.take_while(|folder| folder.starts_with(&root)) {
            let Some(manifest) = self.in_folder(folder) else {
                continue;
            };
            let inside = path.strip_prefix(folder).unwrap_or(path);
            let is_test = inside.components().next().is_some_and(|first| {
                matches!(first, Component::Normal(name) if TEST_FOLDERS.iter().any(|t| name == *t))
            });
            return names_script(manifest, inside) || (is_macro(manifest) && !is_test);
        }
        false
    }

    fn in_folder(&mut self, folder: &Path) -> Option<&Table> {
        let (session, text) = (self.session, self.text);
        self.read
            .entry(folder.to_path_buf())
            .or_insert_with(|| {
                let path = folder.join(MANIFEST_NAME);
                let reviewed = session.files.iter().find(|file| file.path == path);
                let text = match reviewed {
                    Some(file) if file.is_going() => return None,
                    Some(file) if text == Text::Proposed && waits(file) => file.after_text(),
                    Some(file) => file.reconstruct_final_text(),
                    None => read_manifest(&path)?,
                };
                text.parse().ok()
            })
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
    ["proc-macro", "proc_macro"]
        .iter()
        .any(|key| lib.get(key).and_then(Value::as_bool) == Some(true))
}

/// Whether `manifest` names `inside`, a path from its folder, as a build
/// script.
fn names_script(manifest: &Table, inside: &Path) -> bool {
    let Some(build) = manifest.get("package").and_then(|p| p.get("build")) else {
        return false;
    };
    let is_it = |script: &Value| {
        // Comparing by components drops a leading `./`.
        script.as_str().is_some_and(|script| {
            let script = Path::new(script);
            script.strip_prefix(".").unwrap_or(script) == inside
        })
    };
    build
        .as_array()
        .map_or_else(|| is_it(build), |scripts| scripts.iter().any(is_it))
}

#[cfg(test)]
#[path = "review_runs_tests.rs"]
mod tests;
