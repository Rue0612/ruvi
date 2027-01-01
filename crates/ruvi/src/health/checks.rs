//! What `:checkhealth` looks at.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::path::{Path, PathBuf};

use ruvi_core::packages::debuggers;
use ruvi_core::packages::servers::{ServerLocation, locate_server};
use ruvi_core::sandbox::{BUBBLEWRAP_PROGRAM, Unsandboxed, find_system_program, find_user_program};
use ruvi_core::treesitter::GrammarRegistry;
use ruvi_protocols::lsp::sync::LspStatus;
use ruvi_protocols::plugin_host::{PluginState, PluginStatus};

use super::{Part, Severity};
use crate::app::missing_language::install_command;
use crate::app::services::grammar_registry;
use crate::config::{RuviConfig, XdgPaths};
use crate::debuggers::debuggers_dir;
use crate::servers::load_catalog;

const CODELLDB: &str = "codelldb";

/// The programs Ruvi starts, what for, and what is lost without each.
const PROGRAMS: [(&str, &str, &str); 7] = [
    (
        "git",
        "Git signs, blame and comparisons",
        "No Git signs, blame or comparisons, and grammars can't be installed.",
    ),
    (
        "curl",
        "downloads",
        "Language servers and plugins can't be downloaded.",
    ),
    (
        "tar",
        "unpacks downloads",
        "Plugins and some language servers can't be installed.",
    ),
    (
        "gzip",
        "unpacks downloads",
        "Plugins and some language servers can't be installed.",
    ),
    (
        "unzip",
        "unpacks downloads",
        "Some language servers come in a .zip and can't be installed.",
    ),
    (
        "cc",
        "compiles the grammars",
        "Grammars can't be compiled, so new languages have no colors or folds.",
    ),
    (
        "gpgv",
        "verifies signed plugin programs",
        "Signed plugin sidecar programs can't be verified or installed.",
    ),
];

const INSTALL_FIX: &str = "Install it with your system's package manager";

/// State of the pinned `codelldb` debugger adapter on disk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum DebuggerState {
    /// Installed at the pinned version with its executable present.
    Installed(String),
    /// Installed at a different version than the one this Ruvi pins.
    Outdated { installed: String, expected: String },
    /// Not installed, or its executable is missing.
    #[default]
    Missing,
}

impl DebuggerState {
    pub(crate) fn gather(paths: Option<&XdgPaths>) -> Self {
        let Some(paths) = paths else {
            return Self::Missing;
        };
        let catalog = debuggers::catalog();
        let Some(spec) = catalog.iter().find(|spec| spec.name == CODELLDB) else {
            return Self::Missing;
        };
        let dir = debuggers_dir(paths);
        match debuggers::installed(&dir, &spec.name) {
            Some(_) if debuggers::program(&dir, spec).is_some() => {
                Self::Installed(spec.version.clone())
            }
            Some(found) if found.version != spec.version => Self::Outdated {
                installed: found.version,
                expected: spec.version.clone(),
            },
            Some(_) | None => Self::Missing,
        }
    }
}

/// What the checks are about.
#[derive(Debug, Default)]
pub(crate) struct Facts {
    /// `None` on Linux; `Some` on platforms without Ruvi's plugin sandbox.
    pub platform: Option<Unsandboxed>,
    pub ruvi: RuviFacts,
    /// Programs of [`PROGRAMS`] that aren't there.
    pub missing: BTreeSet<&'static str>,
    /// Status of the pinned `codelldb` debugger adapter.
    pub codelldb: DebuggerState,
    pub languages: LanguageFacts,
    pub plugins: BTreeMap<String, PluginStatus>,
    /// Whether the system has bubblewrap (Linux only).
    pub bubblewrap: bool,
}

#[derive(Debug, Default)]
pub(crate) struct RuviFacts {
    /// `config.toml` as shown, when there is one.
    pub config: Option<String>,
    /// Why it can't be fully used.
    pub config_problem: Option<String>,
    /// Whether the terminal says that it has 24-bit colors.
    pub true_color: bool,
    /// Whether there is a desktop, which has the clipboard.
    pub desktop: bool,
}

#[derive(Debug, Default)]
pub(crate) struct LanguageFacts {
    pub grammars: Vec<String>,
    /// Languages of the open files that aren't installed.
    pub without_grammar: BTreeSet<String>,
    /// The servers that were found: their name, their languages and where.
    pub servers: Vec<(String, Vec<String>, &'static str)>,
    /// Servers of `[servers] ensure_installed` that weren't found.
    pub missing: Vec<String>,
    /// `None` with `lsp = false`.
    pub status: Option<LspStatus>,
}

impl Facts {
    /// Looks at the system. It starts nothing, and it reads only Ruvi's own
    /// folders and where the programs are.
    pub(crate) fn gather(
        paths: Option<&XdgPaths>,
        lsp: Option<LspStatus>,
        plugins: BTreeMap<String, PluginStatus>,
        open_files: &[PathBuf],
    ) -> Self {
        let platform = Unsandboxed::current();
        let path_var = env::var_os("PATH");
        let missing = PROGRAMS.iter().map(|&(name, ..)| name);
        Self {
            platform,
            ruvi: RuviFacts::gather(paths, platform),
            missing: missing
                .filter(|name| find_user_program(name).is_none())
                .collect(),
            codelldb: DebuggerState::gather(paths),
            languages: paths.map_or_else(LanguageFacts::default, |paths| {
                LanguageFacts::gather(paths, lsp, open_files)
            }),
            plugins,
            bubblewrap: platform.is_none()
                && find_system_program(BUBBLEWRAP_PROGRAM, path_var.as_deref()).is_some(),
        }
    }
}

impl RuviFacts {
    fn gather(paths: Option<&XdgPaths>, platform: Option<Unsandboxed>) -> Self {
        let set = |name| env::var_os(name).is_some_and(|value| !value.is_empty());
        let color = env::var("COLORTERM").unwrap_or_default();
        let file = paths.map(XdgPaths::config_file).filter(|p| p.is_file());
        Self {
            config: file.as_deref().map(shown),
            config_problem: paths.and_then(|paths| RuviConfig::load_with_theme(paths).2),
            true_color: ["truecolor", "24bit"].contains(&color.as_str()),
            desktop: platform.is_some() || set("WAYLAND_DISPLAY") || set("DISPLAY"),
        }
    }
}

impl LanguageFacts {
    fn gather(paths: &XdgPaths, status: Option<LspStatus>, open_files: &[PathBuf]) -> Self {
        let config = RuviConfig::load_with_theme(paths).0;
        let catalog = load_catalog(paths, &mut std::io::sink());
        let dir = paths.servers_dir();
        let mut servers = Vec::new();
        let mut missing = Vec::new();
        for spec in catalog.iter() {
            let place = match locate_server(spec, &dir, &[]) {
                Some(ServerLocation::Installed(_)) => "installed by Ruvi",
                Some(ServerLocation::System(_)) => "in $PATH",
                None => {
                    if config.servers.ensure_installed.contains(&spec.name) {
                        missing.push(spec.name.clone());
                    }
                    continue;
                }
            };
            servers.push((spec.name.clone(), spec.languages.clone(), place));
        }
        // Scanned again, not the editor's: it may have been installed since.
        let installed = grammar_registry(paths, &config);
        let grammars = crate::grammars::load_catalog(paths, &mut std::io::sink());
        let without_grammar = open_files
            .iter()
            .filter_map(|file| grammars.missing_for(file, &installed))
            .map(str::to_owned)
            .collect();
        Self {
            grammars: GrammarRegistry::new(Some(paths.grammars_dir())).available(),
            without_grammar,
            servers,
            missing,
            status,
        }
    }
}

/// `path` with the home folder as `~`.
fn shown(path: &Path) -> String {
    let home = env::home_dir();
    home.and_then(|home| Some(path.strip_prefix(home).ok()?.display().to_string()))
        .map_or_else(|| path.display().to_string(), |rest| format!("~/{rest}"))
}

/// The parts of Ruvi, each with what works and what doesn't.
pub(crate) fn check(facts: &Facts) -> Vec<Part> {
    vec![
        ruvi(&facts.ruvi, facts.platform),
        programs(&facts.missing, &facts.codelldb),
        languages(&facts.languages),
        plugins(&facts.plugins, facts.platform, facts.bubblewrap),
    ]
}

fn ruvi(facts: &RuviFacts, platform: Option<Unsandboxed>) -> Part {
    let mut part = Part::new("Ruvi");
    part.good("version", env!("CARGO_PKG_VERSION"));
    match (&facts.config_problem, &facts.config) {
        (Some(problem), _) => part.problem(
            Severity::Error,
            problem,
            "Ruvi uses the defaults for what it can't read.",
            ("Correct the file", ":help config"),
        ),
        (None, Some(file)) => part.good("settings", file),
        (None, None) => part.good("settings", "the defaults, with no config.toml"),
    }
    if facts.true_color {
        part.good("colors", "24-bit");
    } else {
        part.problem(
            Severity::Warning,
            "The terminal doesn't say that it has 24-bit colors",
            "The colors of the theme may look wrong.",
            ("If it has them, start Ruvi with", "COLORTERM=truecolor"),
        );
    }
    if platform.is_some() || facts.desktop {
        part.good("clipboard", "of the desktop");
    } else {
        part.problem(
            Severity::Warning,
            "No desktop found",
            "Copies stay inside Ruvi, without the system's clipboard.",
            ("Set by the desktop", "WAYLAND_DISPLAY or DISPLAY"),
        );
    }
    part
}

fn programs(missing: &BTreeSet<&str>, codelldb: &DebuggerState) -> Part {
    let mut part = Part::new("Programs");
    for (name, purpose, effect) in PROGRAMS {
        if missing.contains(name) {
            let title = format!("{name} not found");
            part.problem(Severity::Warning, title, effect, (INSTALL_FIX, name));
        } else {
            part.good(name, purpose);
        }
    }
    match codelldb {
        DebuggerState::Installed(version) => {
            part.good(CODELLDB, format!("debugging ({version})"));
        }
        DebuggerState::Outdated {
            installed,
            expected,
        } => {
            part.problem(
                Severity::Warning,
                format!("{CODELLDB} {installed} is installed, this Ruvi uses {expected}"),
                "Debugging won't start until it matches this Ruvi.",
                (
                    "Update it in a terminal",
                    "ruvi --install-debugger codelldb",
                ),
            );
        }
        DebuggerState::Missing => {
            part.problem(
                Severity::Warning,
                format!("{CODELLDB} not installed"),
                "Debugging won't start without it.",
                (
                    "Install it in a terminal",
                    "ruvi --install-debugger codelldb",
                ),
            );
        }
    }
    part
}

/// What is lost without `server`, with the names of its languages.
fn lost_help(servers: &[(String, Vec<String>, &str)], server: &str) -> String {
    let of = servers.iter().find(|(name, ..)| name == server);
    let files = of.map_or_else(String::new, |(_, languages, _)| {
        format!(" in {} files", languages.join(", "))
    });
    format!("No completion or errors{files}.")
}

fn languages(facts: &LanguageFacts) -> Part {
    let mut part = Part::new("Languages");
    let status = facts.status.as_ref();
    let failed = status.map_or(&[][..], |status| &status.failed);
    for (server, error) in failed {
        part.problem(
            Severity::Error,
            format!("{} stopped: {error}", server.name),
            lost_help(&facts.servers, &server.name),
            ("Start it again", format!(":lsprestart {}", server.name)),
        );
    }
    for server in status.map_or(&[][..], |status| &status.untrusted) {
        part.problem(
            Severity::Warning,
            format!("{} waits for your trust", server.name),
            format!("It doesn't start in {}.", server.root.display()),
            ("If you trust the folder", ":trust"),
        );
    }
    for name in &facts.without_grammar {
        part.problem(
            Severity::Warning,
            format!("{name} not installed"),
            format!("No colors or folds in {name} files."),
            (
                "Install it in a terminal, then open Ruvi again",
                install_command(name),
            ),
        );
    }
    for name in &facts.missing {
        part.problem(
            Severity::Warning,
            format!("{name} not installed"),
            "It is in `ensure_installed`, but Ruvi doesn't find it.",
            (
                "Install it in a terminal",
                format!("ruvi --install-server {name}"),
            ),
        );
    }
    let mut found: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for grammar in &facts.grammars {
        found.entry(grammar).or_default().push("grammar".to_owned());
    }
    for (name, languages, place) in &facts.servers {
        if failed.iter().any(|(server, _)| server.name == *name) {
            continue;
        }
        let runs = status.is_some_and(|s| s.running.iter().any(|(key, _)| key.name == *name));
        let place = match (status, runs) {
            (None, _) => "off (lsp = false)",
            (_, true) => "running",
            (_, false) => place,
        };
        for language in languages {
            let said = format!("{name} {place}");
            found.entry(language).or_default().push(said);
        }
    }
    for (language, said) in found {
        part.good(language, said.join(", "));
    }
    part
}

fn plugins(
    plugins: &BTreeMap<String, PluginStatus>,
    platform: Option<Unsandboxed>,
    bubblewrap: bool,
) -> Part {
    let mut part = Part::new("Plugins");
    if plugins.is_empty() {
        return part;
    }
    match platform {
        None if bubblewrap => part.good("sandbox", "bubblewrap"),
        None => part.problem(
            Severity::Warning,
            "bubblewrap not found",
            "Plugins are less isolated, and their services don't start.",
            (INSTALL_FIX, "bubblewrap"),
        ),
        Some(Unsandboxed::Windows) => {
            part.good(
                "sandbox",
                "none on Windows (run under WSL for the Linux sandbox)",
            );
        }
        Some(Unsandboxed::Other) => {
            part.good("sandbox", "none on this system yet");
        }
    }
    for (name, status) in plugins {
        let why = status.last_error.as_deref().unwrap_or("it crashed");
        let severity = match status.state {
            PluginState::Quarantined => Severity::Error,
            PluginState::Backoff { .. } => Severity::Warning,
            PluginState::Running => {
                part.good(name, "running");
                continue;
            }
            PluginState::Starting => {
                part.good(name, "starting");
                continue;
            }
            PluginState::Idle => {
                part.good(name, "starts when needed");
                continue;
            }
        };
        part.problem(
            severity,
            format!("{name} stopped: {why}"),
            "Its commands and windows don't work.",
            ("Start it again", format!(":pluginrestart {name}")),
        );
    }
    part
}
