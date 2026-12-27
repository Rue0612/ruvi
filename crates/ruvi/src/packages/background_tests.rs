//! Which events the background sync sends for a report (decision 0019).

use ruvi_core::packages::PackageError;
use ruvi_core::packages::manager::{Change, Kind, Manager, Outcome, Report, Wanted};
use ruvi_core::packages::plugins::PluginSpec;
use ruvi_core::sandbox::Unsandboxed;
use ruvi_protocols::lsp::progress::{ProgressEvent, ProgressKind};

use super::{PROGRESS_GROUP, SyncEvents, WhenBusy, events_for, filter_unsandboxed};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Event {
    Grammars,
    Servers,
    Plugins(Vec<String>),
    Message(String),
    Progress(ProgressEvent),
}

/// The events of these tests, built from the variants of [`Event`].
type TestEvents =
    SyncEvents<Event, fn(Vec<String>) -> Event, fn(String) -> Event, fn(ProgressEvent) -> Event>;

fn events() -> TestEvents {
    SyncEvents {
        grammars: Event::Grammars,
        servers: Event::Servers,
        plugins: Event::Plugins,
        message: Event::Message,
        progress: Event::Progress,
    }
}

fn change(kind: Kind, name: &str, outcome: Outcome) -> Change {
    Change {
        kind,
        name: name.to_owned(),
        outcome,
    }
}

/// The first start installs the shipped `ruvi-home`: the event loop must
/// hear about it to load the plugin and show the home in the same run.
#[test]
fn installed_plugins_are_named_in_one_event() {
    let report = Report {
        changes: vec![
            change(
                Kind::Plugin,
                "ruvi-home",
                Outcome::Installed("v0.1.0".into()),
            ),
            change(Kind::Plugin, "kept", Outcome::UpToDate("v1".into())),
            change(
                Kind::Plugin,
                "moved",
                Outcome::Updated {
                    from: "v1".into(),
                    to: "v2".into(),
                },
            ),
        ],
    };
    assert_eq!(
        events_for(&report, &events()),
        [Event::Plugins(vec!["ruvi-home".into(), "moved".into()])]
    );
}

/// Nothing changed: no event wakes the editor.
#[test]
fn an_unchanged_sync_sends_nothing() {
    let report = Report {
        changes: vec![change(
            Kind::Plugin,
            "ruvi-home",
            Outcome::UpToDate("v0.1.0".into()),
        )],
    };
    assert_eq!(events_for(&report, &events()), []);
}

/// Offline on the first start: the plugin fails, and the user gets one
/// message that says which plugin and that Ruvi retries, instead of a home
/// that silently never shows.
#[test]
fn a_failed_plugin_gets_a_message() {
    let report = Report {
        changes: vec![
            change(Kind::Grammar, "rust", Outcome::Installed("abc".into())),
            change(
                Kind::Plugin,
                "ruvi-home",
                Outcome::Failed(PackageError::Lock("offline".into())),
            ),
            change(
                Kind::Server,
                "jsonls",
                Outcome::Missing("install jsonls".into()),
            ),
        ],
    };
    let sent = events_for(&report, &events());
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[0], Event::Grammars);
    let Event::Message(message) = &sent[1] else {
        panic!("expected a message, got {sent:?}");
    };
    assert!(message.contains("ruvi-home"), "{message}");
    assert!(message.contains("next start"), "{message}");
}

/// Without a failed plugin, the message is still the server Ruvi cannot
/// install, as before.
#[test]
fn a_missing_server_still_gets_its_message() {
    let report = Report {
        changes: vec![
            change(
                Kind::Server,
                "rust_analyzer",
                Outcome::Installed("1".into()),
            ),
            change(
                Kind::Server,
                "jsonls",
                Outcome::Missing("install jsonls".into()),
            ),
        ],
    };
    assert_eq!(
        events_for(&report, &events()),
        [Event::Servers, Event::Message("install jsonls".into())]
    );
}

fn plugin_spec(name: &str, allow_unsandboxed: bool) -> PluginSpec {
    PluginSpec {
        name: name.to_owned(),
        url: format!("https://example.com/{name}"),
        version: Some("0.1".to_owned()),
        allow_unsandboxed,
        ..PluginSpec::default()
    }
}

#[test]
fn filter_unsandboxed_skips_blocked_plugins_on_windows_and_other() {
    for os in [Unsandboxed::Windows, Unsandboxed::Other] {
        let mut wanted = Wanted {
            plugins: vec![
                plugin_spec("ruvi-home", false),
                plugin_spec("opted-in", true),
            ],
            ..Wanted::default()
        };
        filter_unsandboxed(&mut wanted, Some(os));
        let names: Vec<_> = wanted.plugins.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["opted-in"], "platform: {os:?}");
    }
}

#[test]
fn filter_unsandboxed_keeps_all_plugins_on_linux() {
    let mut wanted = Wanted {
        plugins: vec![
            plugin_spec("ruvi-home", false),
            plugin_spec("opted-in", true),
        ],
        ..Wanted::default()
    };
    filter_unsandboxed(&mut wanted, None);
    let names: Vec<_> = wanted.plugins.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["ruvi-home", "opted-in"]);
}

fn run_git(dir: &std::path::Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
}

/// A `config.toml` that lists the plugins `alpha` and `beta`, each a local
/// repository.
fn two_plugins(root: &std::path::Path) -> (crate::config::XdgPaths, crate::config::RuviConfig) {
    let repo_a = root.join("repo-a");
    let repo_b = root.join("repo-b");
    for repo in [&repo_a, &repo_b] {
        std::fs::create_dir_all(repo).unwrap();
        run_git(repo, &["init", "--quiet"]);
        std::fs::write(repo.join("README"), "hi").unwrap();
        run_git(repo, &["add", "."]);
        run_git(repo, &["commit", "--quiet", "-m", "init"]);
        run_git(repo, &["tag", "v1.0.0"]);
    }

    let paths = crate::config::XdgPaths::from_dirs(
        root.join("config"),
        root.join("data"),
        root.join("state"),
    );
    // Prevent shipped first-start config from adding remote plugins.
    std::fs::create_dir_all(&paths.config_dir).unwrap();
    std::fs::write(paths.config_file(), "").unwrap();

    let mut config = crate::config::RuviConfig {
        lsp: false,
        ..crate::config::RuviConfig::default()
    };
    config.treesitter.ensure_installed.clear();
    config.servers.ensure_installed.clear();
    for (name, repo) in [("alpha", &repo_a), ("beta", &repo_b)] {
        config.plugin.insert(
            name.into(),
            ruvi_core::packages::plugins::PluginSpec {
                name: name.into(),
                url: repo.display().to_string(),
                version: Some("1".into()),
                ..Default::default()
            },
        );
    }
    (paths, config)
}

#[test]
fn spawn_sync_emits_begin_report_and_end_then_none_when_up_to_date() {
    let tmp = tempfile::tempdir().unwrap();
    let (paths, config) = two_plugins(tmp.path());

    let (tx, rx) = std::sync::mpsc::sync_channel(32);
    super::spawn_sync(paths.clone(), &config, WhenBusy::Skip, tx, events());
    let first: Vec<Event> = rx.iter().collect();
    let progress: Vec<ProgressEvent> = first
        .into_iter()
        .filter_map(|e| match e {
            Event::Progress(p) => Some(p),
            _ => None,
        })
        .collect();
    assert_eq!(
        progress.len(),
        3,
        "expected Begin, Report, End: {progress:?}"
    );
    assert!(progress.iter().all(|p| p.server == PROGRESS_GROUP));
    assert!(matches!(progress[0].kind, ProgressKind::Begin { .. }));
    assert!(matches!(progress[1].kind, ProgressKind::Report { .. }));
    assert!(matches!(progress[2].kind, ProgressKind::End { .. }));

    // A second sync with everything installed emits no progress events.
    let (tx2, rx2) = std::sync::mpsc::sync_channel(32);
    super::spawn_sync(paths, &config, WhenBusy::Skip, tx2, events());
    let second_progress: Vec<ProgressEvent> = rx2
        .iter()
        .filter_map(|e| match e {
            Event::Progress(p) => Some(p),
            _ => None,
        })
        .collect();
    assert!(
        second_progress.is_empty(),
        "up-to-date sync should not emit progress: {second_progress:?}"
    );
}

/// Enabling the home on the first start comes while the startup sync still
/// installs grammars: giving up there left the plugin for the next start.
#[test]
fn a_sync_the_user_waits_for_starts_when_the_running_one_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let (paths, config) = two_plugins(tmp.path());
    let dirs = super::dirs(&paths);
    let (grammars, servers) = super::catalogs(&paths, &mut std::io::sink());
    let running = Manager::open(&dirs, &grammars, &servers, false).unwrap();

    let (tx, skipped) = std::sync::mpsc::sync_channel(32);
    super::spawn_sync(paths.clone(), &config, WhenBusy::Skip, tx, events());
    assert_eq!(skipped.iter().collect::<Vec<_>>(), []);

    let (tx, waited) = std::sync::mpsc::sync_channel(32);
    super::spawn_sync(paths, &config, WhenBusy::Wait, tx, events());
    // Long enough for the thread to find the lock taken.
    std::thread::sleep(std::time::Duration::from_millis(100));
    drop(running);
    let installed = Event::Plugins(vec!["alpha".into(), "beta".into()]);
    assert!(waited.iter().any(|event| event == installed));
}

fn write_installed_program(plugins_dir: &std::path::Path, program_url: &str) {
    use ruvi_core::packages::plugins::MANIFEST_FILE;
    use ruvi_core::packages::programs::{InstalledProgram, executable_path, programs_root};

    let programs_dir = programs_root(plugins_dir);
    let bin = executable_path(&programs_dir, "harness", "agent", "tool");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, b"#!/bin/sh\n").unwrap();
    let installed_program = InstalledProgram {
        format: 1,
        plugin: "harness".to_owned(),
        name: "agent".to_owned(),
        url: program_url.to_owned(),
        version: "1.0.0".to_owned(),
        executable: "tool".to_owned(),
        sha256: "0".repeat(64),
    };
    std::fs::write(
        programs_dir
            .join("harness")
            .join("agent")
            .join(MANIFEST_FILE),
        toml::to_string(&installed_program).unwrap(),
    )
    .unwrap();
}

fn install_program_fixture(
    paths: &crate::config::XdgPaths,
    program_url: &str,
) -> crate::config::RuviConfig {
    use ruvi_core::packages::plugins::release::InstalledBinary;
    use ruvi_core::packages::plugins::{MANIFEST_FILE, PluginManifest, SOURCE_DIR};
    use ruvi_core::packages::servers::current_platform;
    use ruvi_core::packages::sidecars::{
        InstalledSidecar, SIDECAR_FORMAT, SIDECAR_MANIFEST, sidecars_root,
    };

    const REV: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    std::fs::create_dir_all(&paths.config_dir).unwrap();
    std::fs::write(paths.config_file(), "").unwrap();

    let plugins_dir = paths.plugins_dir();
    let plugin_dir = plugins_dir.join("harness");
    std::fs::create_dir_all(plugin_dir.join(SOURCE_DIR)).unwrap();
    let plugin_manifest = PluginManifest {
        format: 1,
        name: "harness".to_owned(),
        url: "https://example.invalid/harness".to_owned(),
        rev: REV.to_owned(),
        version: None,
        binary: None,
    };
    std::fs::write(
        plugin_dir.join(MANIFEST_FILE),
        toml::to_string(&plugin_manifest).unwrap(),
    )
    .unwrap();
    std::fs::write(
        plugin_dir.join(SOURCE_DIR).join("ruvi-plugin.toml"),
        "[plugin]\nname = \"harness\"\nversion = \"0.1.0\"\nprotocol = 1\n\n\
         [run]\ncommand = [\"./harness\"]\n\n[sidecars]\nconfig = \"agents\"\n",
    )
    .unwrap();

    let sidecar_dir = sidecars_root(&plugins_dir).join("harness").join("agent");
    std::fs::create_dir_all(sidecar_dir.join(SOURCE_DIR)).unwrap();
    let installed_sidecar = InstalledSidecar {
        format: SIDECAR_FORMAT,
        plugin: "harness".to_owned(),
        name: "agent".to_owned(),
        url: "https://example.invalid/agent".to_owned(),
        version: "0.1.0".to_owned(),
        rev: REV.to_owned(),
        executable: "agent".to_owned(),
        binary: InstalledBinary::default(),
    };
    std::fs::write(
        sidecar_dir.join(MANIFEST_FILE),
        toml::to_string(&installed_sidecar).unwrap(),
    )
    .unwrap();
    std::fs::write(
        sidecar_dir.join(SOURCE_DIR).join(SIDECAR_MANIFEST),
        format!(
            "[sidecar]\nexecutable = \"agent\"\n\n\
             [program]\nexecutable = \"tool\"\nurl = \"{program_url}\"\n\
             key = \"maker.gpg\"\nfingerprint = \"{}\"\n\n\
             [program.platforms]\n\"{}\" = \"theirs\"\n",
            "a".repeat(40),
            current_platform()
        ),
    )
    .unwrap();

    write_installed_program(&plugins_dir, program_url);

    let mut config = crate::config::RuviConfig {
        lsp: false,
        ..crate::config::RuviConfig::default()
    };
    config.treesitter.ensure_installed.clear();
    config.servers.ensure_installed.clear();
    let plugin_cfg: toml::Table = toml::from_str(
        "[agents.agent]\nurl = \"https://example.invalid/agent\"\nversion = \"0.1\"\n",
    )
    .unwrap();
    config.plugin.insert(
        "harness".into(),
        PluginSpec {
            name: "harness".into(),
            url: "https://example.invalid/harness".into(),
            rev: Some(REV.into()),
            allow_unsandboxed: true,
            config: plugin_cfg,
            ..Default::default()
        },
    );
    config
}

#[test]
fn spawn_sync_skips_remote_program_check_when_installed() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = crate::config::XdgPaths::from_dirs(
        tmp.path().join("config"),
        tmp.path().join("data"),
        tmp.path().join("state"),
    );
    let config = install_program_fixture(&paths, "https://127.0.0.1:1/unreachable-program");

    let (tx, rx) = std::sync::mpsc::sync_channel(32);
    let start = std::time::Instant::now();
    super::spawn_sync(paths, &config, WhenBusy::Skip, tx, events());
    let received: Vec<Event> = rx.iter().collect();
    let elapsed = start.elapsed();
    assert_eq!(received, [], "expected no progress or error events");
    assert!(
        elapsed < std::time::Duration::from_secs(5),
        "warm startup sync took too long: {elapsed:?}"
    );
}
