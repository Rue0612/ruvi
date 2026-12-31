//! What `:checkhealth` looks at.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::path::Path;

use ruvi_core::packages::servers::{ServerLocation, locate_server};
use ruvi_core::path_util::find_program_in_path;
use ruvi_core::sandbox::{BUBBLEWRAP_PROGRAM, find_system_program};
use ruvi_core::treesitter::GrammarRegistry;
use ruvi_protocols::lsp::sync::LspStatus;
use ruvi_protocols::plugin_host::{PluginState, PluginStatus};

use super::{Part, Severity};
use crate::config::{RuviConfig, XdgPaths};
use crate::servers::load_catalog;

/// The programs Ruvi starts, what for, and what is lost without each.
const PROGRAMS: [(&str, &str, &str); 6] = [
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
];

const INSTALL_FIX: &str = "Install it with your system's package manager";

/// What the checks are about.
#[derive(Debug, Default)]
pub(crate) struct Facts {
    pub ruvi: RuviFacts,
    /// Programs of [`PROGRAMS`] that aren't there.
    pub missing: BTreeSet<&'static str>,
    pub languages: LanguageFacts,
    pub plugins: BTreeMap<String, PluginStatus>,
    /// Whether the system has bubblewrap.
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
    ) -> Self {
        let path_var = env::var_os("PATH");
        let missing = PROGRAMS.iter().map(|&(name, ..)| name);
        Self {
            ruvi: RuviFacts::gather(paths),
            missing: missing
                .filter(|name| find_program_in_path(name, &[], path_var.as_deref()).is_none())
                .collect(),
            languages: paths.map_or_else(LanguageFacts::default, |paths| {
                LanguageFacts::gather(paths, lsp)
            }),
            plugins,
            bubblewrap: find_system_program(BUBBLEWRAP_PROGRAM, path_var.as_deref()).is_some(),
        }
    }
}

impl RuviFacts {
    fn gather(paths: Option<&XdgPaths>) -> Self {
        let set = |name| env::var_os(name).is_some_and(|value| !value.is_empty());
        let color = env::var("COLORTERM").unwrap_or_default();
        let file = paths.map(XdgPaths::config_file).filter(|p| p.is_file());
        Self {
            config: file.as_deref().map(shown),
            config_problem: paths.and_then(|paths| RuviConfig::load_with_theme(paths).2),
            true_color: ["truecolor", "24bit"].contains(&color.as_str()),
            desktop: set("WAYLAND_DISPLAY") || set("DISPLAY"),
        }
    }
}

impl LanguageFacts {
    fn gather(paths: &XdgPaths, status: Option<LspStatus>) -> Self {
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
        Self {
            grammars: GrammarRegistry::new(Some(paths.grammars_dir())).available(),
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
        ruvi(&facts.ruvi),
        programs(&facts.missing),
        languages(&facts.languages),
        plugins(&facts.plugins, facts.bubblewrap),
    ]
}

fn ruvi(facts: &RuviFacts) -> Part {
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
    if facts.desktop {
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

fn programs(missing: &BTreeSet<&str>) -> Part {
    let mut part = Part::new("Programs");
    for (name, purpose, effect) in PROGRAMS {
        if missing.contains(name) {
            let title = format!("{name} not found");
            part.problem(Severity::Warning, title, effect, (INSTALL_FIX, name));
        } else {
            part.good(name, purpose);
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

fn plugins(plugins: &BTreeMap<String, PluginStatus>, bubblewrap: bool) -> Part {
    let mut part = Part::new("Plugins");
    if plugins.is_empty() {
        return part;
    }
    if bubblewrap {
        part.good("sandbox", "bubblewrap");
    } else {
        part.problem(
            Severity::Warning,
            "bubblewrap not found",
            "Plugins are less isolated, and their services don't start.",
            (INSTALL_FIX, "bubblewrap"),
        );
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
