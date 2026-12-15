//! Glue between the package manager ([`ruvi_core::packages::manager`]),
//! `config.toml`, the command line and the editor.
//!
//! `ruvi --sync` and the background sync after startup make the installed
//! grammars and language servers match `[treesitter] ensure_installed`,
//! `[servers] ensure_installed` and `packages.lock`, at the locked versions.

use std::io::Write;
use std::sync::mpsc;

use ruvi_core::packages::manager::{Dirs, Kind, Manager, Outcome, Report, Wanted};
use ruvi_core::packages::plugins::{self, PluginSpec};
use ruvi_core::packages::{Catalog, PackageError, servers::ServerCatalog};

use crate::cli::PluginCommand;
use crate::config::{RuviConfig, XdgPaths};

/// A package change requested on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Install at the locked (else catalog) version.
    Install,
    /// Move to the catalog's pinned version.
    Update,
    /// Remove, keeping it as the previous version.
    Remove,
    /// Swap back to the previous version.
    Rollback,
}

/// Where this user's packages, lockfile and package lock live.
#[must_use]
pub fn dirs(paths: &XdgPaths) -> Dirs {
    Dirs {
        grammars: paths.grammars_dir(),
        servers: paths.servers_dir(),
        plugins: paths.plugins_dir(),
        lock_file: paths.lock_file(),
        guard: paths.packages_guard_file(),
    }
}

/// Problems in the `[[plugin]]` entries of `config.toml`, one line each
/// (invalid fields, repeated names). Plugins with problems are not installed.
#[must_use]
pub fn config_problems(config: &RuviConfig) -> Vec<String> {
    let mut problems = Vec::new();
    for (i, spec) in config.plugin.iter().enumerate() {
        if let Err(e) = spec.validate() {
            problems.push(format!("config.toml [[plugin]] #{}: {e}", i + 1));
        } else if config.plugin[..i].iter().any(|p| p.name == spec.name) {
            problems.push(format!(
                "config.toml [[plugin]] #{}: plugin `{}` is listed twice",
                i + 1,
                spec.name
            ));
        }
    }
    problems
}

/// The valid, unique `[[plugin]]` entries.
fn plugin_specs(config: &RuviConfig) -> Vec<PluginSpec> {
    let mut specs: Vec<PluginSpec> = Vec::new();
    for spec in &config.plugin {
        if spec.validate().is_ok() && !specs.iter().any(|p| p.name == spec.name) {
            specs.push(spec.clone());
        }
    }
    specs
}

/// What `config.toml` asks to keep installed.
#[must_use]
pub fn wanted(config: &RuviConfig) -> Wanted {
    Wanted {
        plugins: plugin_specs(config),
        grammars: config.treesitter.ensure_installed.clone(),
        disabled_grammars: config.treesitter.disabled.clone(),
        servers: config.servers.ensure_installed.clone(),
        extra_paths: Vec::new(),
    }
}

fn catalogs(paths: &XdgPaths, err: &mut dyn Write) -> (Catalog, ServerCatalog) {
    (
        crate::grammars::load_catalog(paths, err),
        crate::servers::load_catalog(paths, err),
    )
}

/// Prints a report: changes on `out`, failures on `err`, and `if_empty`
/// when nothing happened. Returns the exit code.
pub fn print_report(
    report: &Report,
    if_empty: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    if report.changes.is_empty() {
        let _ = writeln!(out, "{if_empty}");
    }
    for change in &report.changes {
        if matches!(change.outcome, Outcome::Failed(_) | Outcome::Missing(_)) {
            let _ = writeln!(err, "ruvi: {change}");
        } else {
            let _ = writeln!(out, "{}", capitalize(&change.to_string()));
        }
    }
    i32::from(report.failed())
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn manager_error(e: &PackageError, err: &mut dyn Write) -> i32 {
    let _ = writeln!(err, "ruvi: {e}");
    1
}

/// `ruvi --sync`. Returns the exit code.
pub fn run_sync(
    paths: &XdgPaths,
    config: &RuviConfig,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let dirs = dirs(paths);
    let (grammars, servers) = catalogs(paths, err);
    let _ = writeln!(out, "Syncing packages with packages.lock...");
    let problems = config_problems(config);
    for problem in &problems {
        let _ = writeln!(err, "ruvi: {problem}");
    }
    let result = Manager::open(&dirs, &grammars, &servers, true)
        .and_then(|manager| manager.sync(&wanted(config)));
    match result {
        Ok(report) => {
            let code = print_report(
                &report,
                "Everything is installed and matches packages.lock",
                out,
                err,
            );
            code.max(i32::from(!problems.is_empty()))
        }
        Err(e) => manager_error(&e, err),
    }
}

/// Runs an external-plugin command. Returns the exit code.
pub fn run_plugins(
    command: &PluginCommand,
    paths: &XdgPaths,
    config: &RuviConfig,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let dirs = dirs(paths);
    if matches!(command, PluginCommand::List) {
        return list_plugins(&dirs, config, out, err);
    }
    let (grammars, servers) = catalogs(paths, err);
    let (op, names) = match command {
        PluginCommand::Install(n) => (Op::Install, n),
        PluginCommand::Update(n) => (Op::Update, n),
        PluginCommand::Remove(n) => (Op::Remove, n),
        PluginCommand::Rollback(n) => (Op::Rollback, n),
        PluginCommand::List => return 0,
    };
    for problem in config_problems(config) {
        let _ = writeln!(err, "ruvi: {problem}");
    }
    let specs = plugin_specs(config);
    let result = Manager::open(&dirs, &grammars, &servers, true).and_then(|m| {
        let m = m.with_plugins(specs.clone());
        let all = |installed: Vec<String>| -> Vec<String> {
            if names.iter().any(|n| n == "all") {
                installed
            } else {
                names.clone()
            }
        };
        match op {
            Op::Install => {
                let wanted = all(specs.iter().map(|s| s.name.clone()).collect());
                m.install(Kind::Plugin, &wanted)
            }
            Op::Update => m.update(Kind::Plugin, names),
            Op::Remove => m.remove(Kind::Plugin, names),
            Op::Rollback => m.rollback(Kind::Plugin, names),
        }
    });
    match result {
        Ok(report) => print_report(&report, "Nothing to do", out, err),
        Err(e) => manager_error(&e, err),
    }
}

fn plugin_matches(spec: &PluginSpec, m: &plugins::PluginManifest) -> bool {
    m.url == spec.url
        && match (&spec.rev, &spec.version) {
            (Some(rev), _) => m.rev == *rev,
            (None, Some(req)) => m
                .version
                .as_deref()
                .is_some_and(|v| plugins::satisfies(req, v)),
            (None, None) => false,
        }
}

fn list_plugins(dirs: &Dirs, config: &RuviConfig, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let problems = config_problems(config);
    for problem in &problems {
        let _ = writeln!(err, "ruvi: {problem}");
    }
    let _ = writeln!(out, "Plugins ({}):", dirs.plugins.display());
    let installed = |name: &str| plugins::read_manifest(&dirs.plugins, name);
    let mut any = false;
    for spec in plugin_specs(config) {
        any = true;
        let wants = spec.version.as_ref().map_or_else(
            || plugins::short_rev(spec.rev.as_deref().unwrap_or_default()),
            |v| format!("version {v}"),
        );
        let status = match installed(&spec.name) {
            Some(m) if plugin_matches(&spec, &m) => {
                format!("installed {}", plugins::label(m.version.as_deref(), &m.rev))
            }
            Some(m) => format!(
                "installed {}, config.toml wants {wants}: run `ruvi --update-plugin {}`",
                plugins::label(m.version.as_deref(), &m.rev),
                spec.name
            ),
            None => format!("not installed: run `ruvi --install-plugin {}`", spec.name),
        };
        let _ = writeln!(out, "  {:<16} {status}", spec.name);
    }
    if let Ok(entries) = std::fs::read_dir(&dirs.plugins) {
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().to_str().map(str::to_owned))
            .filter(|n| !config.plugin.iter().any(|p| &p.name == n))
            .collect();
        names.sort();
        for name in names {
            if let Some(m) = installed(&name) {
                any = true;
                let _ = writeln!(
                    out,
                    "  {:<16} installed {} (not in config.toml)",
                    name,
                    plugins::label(m.version.as_deref(), &m.rev)
                );
            }
        }
    }
    if !any {
        let _ = writeln!(out, "  (none)");
    }
    i32::from(!problems.is_empty())
}

/// Runs one change on packages of `kind`. Returns the exit code.
pub fn run_op(
    kind: Kind,
    op: Op,
    names: &[String],
    paths: &XdgPaths,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let dirs = dirs(paths);
    let (grammars, servers) = catalogs(paths, err);
    let result = Manager::open(&dirs, &grammars, &servers, true).and_then(|m| match op {
        Op::Install => m.install(kind, names),
        Op::Update => m.update(kind, names),
        Op::Remove => m.remove(kind, names),
        Op::Rollback => m.rollback(kind, names),
    });
    match result {
        Ok(report) => print_report(&report, "Nothing to update", out, err),
        Err(e) => manager_error(&e, err),
    }
}

/// Syncs packages in the background after startup, so a new machine with
/// the user's `config.toml` and `packages.lock` gets the same packages.
/// Sends `on_grammars` when grammars changed, and `on_missing(message)` for a
/// server Ruvi cannot install (the message says how the user can). Skips
/// quietly when another Ruvi is already changing packages.
pub fn spawn_sync<E: Send + 'static>(
    paths: XdgPaths,
    config: &RuviConfig,
    tx: mpsc::SyncSender<E>,
    on_grammars: E,
    on_servers: E,
    on_missing: impl Fn(String) -> E + Send + 'static,
) {
    for problem in config_problems(config) {
        tracing::warn!("{problem}");
    }
    let wanted = wanted(config);
    // Disk and network work (the first-start config.toml too) stays off the main thread.
    let _ = std::thread::Builder::new()
        .name("ruvi-packages".to_owned())
        .spawn(move || {
            crate::config::shipped::write_on_first_start(&paths);
            let dirs = dirs(&paths);
            let (grammars, servers) = catalogs(&paths, &mut std::io::sink());
            let report = match Manager::open(&dirs, &grammars, &servers, false) {
                Ok(manager) => manager.sync(&wanted),
                Err(PackageError::Busy) => return,
                Err(e) => Err(e),
            };
            match report {
                Ok(report) => {
                    for change in &report.changes {
                        if matches!(change.outcome, Outcome::Failed(_) | Outcome::Missing(_)) {
                            tracing::warn!("{change}");
                        } else {
                            tracing::info!("{change}");
                        }
                    }
                    if let Some(message) = report.missing().next() {
                        let _ = tx.send(on_missing(message.to_owned()));
                    }
                    if report.changed(Kind::Grammar) {
                        let _ = tx.send(on_grammars);
                    }
                    if report.changed(Kind::Server) {
                        let _ = tx.send(on_servers);
                    }
                }
                Err(e) => tracing::warn!("package sync failed: {e}"),
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wanted_comes_from_config() {
        let config = RuviConfig::default();
        let w = wanted(&config);
        assert_eq!(w.grammars, ["rust"]);
        assert_eq!(w.servers, ["rust_analyzer"]);
    }

    fn paths_in(root: &std::path::Path) -> XdgPaths {
        XdgPaths::from_dirs(root.join("config"), root.join("data"), root.join("state"))
    }

    fn git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn quiet_config() -> RuviConfig {
        let mut config = RuviConfig::default();
        config.treesitter.ensure_installed.clear();
        config.servers.ensure_installed.clear();
        config
    }

    #[test]
    fn plugin_entries_come_from_config_and_bad_ones_are_reported() {
        let config: RuviConfig = toml::from_str(&format!(
            r#"
[[plugin]]
name = "harness"
url = "https://example.com/h"
rev = "{}"

[[plugin]]
name = "branchy"
url = "https://example.com/b"
rev = "main"

[[plugin]]
name = "harness"
url = "https://example.com/h"
rev = "{}"
"#,
            "a".repeat(40),
            "a".repeat(40)
        ))
        .unwrap();
        let problems = config_problems(&config);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("#2") && problems[0].contains("40-character"));
        assert!(problems[1].contains("#3") && problems[1].contains("twice"));
        let names: Vec<_> = wanted(&config)
            .plugins
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, ["harness"]);
        assert!(toml::from_str::<RuviConfig>("[[plugin]]\nname = \"x\"\nbogus = 1\n").is_err());
    }

    #[test]
    fn plugin_commands_install_list_update_roll_back_and_remove() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "--quiet"]);
        std::fs::write(repo.join("f"), "1").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "--quiet", "-m", "one"]);
        let rev1 = git(&repo, &["rev-parse", "HEAD"]);
        std::fs::write(repo.join("f"), "2").unwrap();
        git(&repo, &["commit", "--quiet", "-am", "two"]);
        let rev2 = git(&repo, &["rev-parse", "HEAD"]);

        let paths = paths_in(tmp.path());
        let mut config = quiet_config();
        let entry = |rev: &str| PluginSpec {
            name: "harness".into(),
            url: repo.display().to_string(),
            version: None,
            rev: Some(rev.into()),
            ..Default::default()
        };
        let run = |cmd: PluginCommand, config: &RuviConfig| {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = run_plugins(&cmd, &paths, config, &mut out, &mut err);
            (
                code,
                String::from_utf8(out).unwrap(),
                String::from_utf8(err).unwrap(),
            )
        };

        config.plugin = vec![entry(&rev1)];
        let (code, out, _) = run(PluginCommand::List, &config);
        assert_eq!(code, 0);
        assert!(
            out.contains("not installed: run `ruvi --install-plugin harness`"),
            "{out}"
        );
        let (code, out, err) = run(PluginCommand::Install(vec!["all".into()]), &config);
        assert_eq!((code, err.as_str()), (0, ""), "{out}");
        assert!(out.contains("Installed plugin harness"), "{out}");
        assert!(paths.lock_file().exists());

        config.plugin = vec![entry(&rev2)];
        let (_, out, _) = run(PluginCommand::List, &config);
        assert!(out.contains("config.toml wants"), "{out}");
        let (code, out, _) = run(PluginCommand::Update(vec!["all".into()]), &config);
        assert_eq!(code, 0);
        assert!(out.contains("Updated plugin harness"), "{out}");
        let (code, out, _) = run(PluginCommand::Rollback(vec!["harness".into()]), &config);
        assert_eq!(code, 0, "{out}");
        assert!(out.contains(&plugins::short_rev(&rev1)), "{out}");

        let (code, _, _) = run(PluginCommand::Remove(vec!["harness".into()]), &config);
        assert_eq!(code, 0);
        let lock = std::fs::read_to_string(paths.lock_file()).unwrap();
        assert!(!lock.contains("harness"), "{lock}");
    }

    #[test]
    fn sync_with_nothing_wanted_writes_no_lockfile() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = XdgPaths::from_dirs(
            tmp.path().join("config"),
            tmp.path().join("data"),
            tmp.path().join("state"),
        );
        let mut config = RuviConfig::default();
        config.treesitter.ensure_installed.clear();
        config.servers.ensure_installed.clear();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_sync(&paths, &config, &mut out, &mut err), 0);
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains("Everything is installed"), "{out}");
        assert!(!paths.lock_file().exists());
    }

    #[test]
    fn failures_are_reported_with_a_nonzero_exit_code() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = XdgPaths::from_dirs(
            tmp.path().join("config"),
            tmp.path().join("data"),
            tmp.path().join("state"),
        );
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run_op(
            Kind::Server,
            Op::Rollback,
            &["taplo".to_owned()],
            &paths,
            &mut out,
            &mut err,
        );
        assert_eq!(code, 1);
        let err = String::from_utf8(err).unwrap();
        assert!(err.contains("no previous version"), "{err}");
    }
}
