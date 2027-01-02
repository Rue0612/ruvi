//! Static path lists for [`super`] (decisions 0038, 0130, 0155, 0165).

use std::path::Path;

pub(super) const BUILD_CODE: &str = "runs at the next build";
pub(super) const BUILD_SETTINGS: &str = "chooses what the next build runs";
pub(super) const RUST_ANALYZER: &str = "can name commands for rust-analyzer";
pub(super) const GIT_HOOK: &str = "can run at the next commit";
pub(super) const CODE_EDITOR: &str = "can name commands for VS Code";
pub(super) const CONTAINER_SETTINGS: &str = "can name commands for a dev container";
pub(super) const AGENT_SETTINGS: &str = "can name commands for AI agents";
pub(super) const AGENT_TEXT: &str = "AI agents take it as orders";
pub(super) const CI: &str = "runs on the CI server after a push";

/// File names, in lower case: file systems that ignore case load them in
/// any.
const NAMES: &[(&str, &str)] = &[
    ("build.rs", BUILD_CODE),
    ("cargo.toml", BUILD_SETTINGS),
    ("cargo.lock", BUILD_SETTINGS),
    ("rust-toolchain", BUILD_SETTINGS),
    ("rust-toolchain.toml", BUILD_SETTINGS),
    ("makefile", BUILD_SETTINGS),
    ("justfile", BUILD_SETTINGS),
    ("cmakelists.txt", BUILD_SETTINGS),
    ("package.json", BUILD_SETTINGS),
    ("pyproject.toml", BUILD_SETTINGS),
    ("setup.py", BUILD_CODE),
    ("conftest.py", BUILD_CODE),
    ("gemfile", BUILD_SETTINGS),
    ("rakefile", BUILD_SETTINGS),
    ("build.gradle", BUILD_SETTINGS),
    ("build.gradle.kts", BUILD_SETTINGS),
    ("pom.xml", BUILD_SETTINGS),
    (".envrc", BUILD_SETTINGS),
    (".mise.toml", BUILD_SETTINGS),
    (".gitmodules", BUILD_SETTINGS),
    ("rust-analyzer.toml", RUST_ANALYZER),
    (".rust-analyzer.toml", RUST_ANALYZER),
    (".pre-commit-config.yaml", GIT_HOOK),
    (".mcp.json", AGENT_SETTINGS),
    ("agents.md", AGENT_TEXT),
    ("agents.override.md", AGENT_TEXT),
    ("claude.md", AGENT_TEXT),
    ("claude.local.md", AGENT_TEXT),
    ("gemini.md", AGENT_TEXT),
    (".cursorrules", AGENT_TEXT),
    (".windsurfrules", AGENT_TEXT),
    ("copilot-instructions.md", AGENT_TEXT),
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
    (".devcontainer", CONTAINER_SETTINGS),
    (".claude", AGENT_SETTINGS),
    (".codex", AGENT_SETTINGS),
    (".gemini", AGENT_SETTINGS),
    (".cursor", AGENT_SETTINGS),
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

/// What `path`, from the project's root, alone says about when it runs.
pub(super) fn when_by_path(path: &Path) -> Option<&'static str> {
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
