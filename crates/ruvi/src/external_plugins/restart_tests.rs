//! `:PluginRestart` on real plugin processes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::editor::EditorState;
use ruvi_core::packages::plugins::PluginSpec;
use ruvi_modal::ModalEngine;

use super::integration_tests::FIXTURE;
use super::*;

const URL: &str = "https://example.com/demo";
const REV: &str = "0123456789012345678901234567890123456789";
const MANIFEST: &str = r#"
[plugin]
name = "demo"
version = "0.1.0"
protocol = 1

[run]
command = ["sh", "run.sh"]

[activation]
commands = [{ name = "Demo", desc = "Run the demo" }]
"#;

struct Rig {
    dir: tempfile::TempDir,
    externals: Externals,
    editor: EditorState,
    modal: ModalEngine,
}

impl Rig {
    /// Plugin `demo`, which adds a line to the file `starts` each time it
    /// starts, and exits at once while the file `broken` exists.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths = XdgPaths::from_dirs(
            dir.path().join("config"),
            dir.path().join("data"),
            dir.path().join("state"),
        );
        let package = paths.plugins_dir().join("demo");
        let source = package.join("source");
        std::fs::create_dir_all(&source).unwrap();
        let installed = format!("format = 1\nname = \"demo\"\nurl = \"{URL}\"\nrev = \"{REV}\"\n");
        std::fs::write(package.join("installed.toml"), installed).unwrap();
        std::fs::write(source.join("ruvi-plugin.toml"), MANIFEST).unwrap();
        let script = format!(
            "echo started >> '{starts}'\n[ -f '{broken}' ] && exit 1\n{FIXTURE}",
            starts = starts_file(dir.path()).display(),
            broken = broken_file(dir.path()).display(),
        );
        std::fs::write(source.join("run.sh"), script).unwrap();

        let mut config = RuviConfig::default().with_plugins(vec![PluginSpec {
            name: "demo".to_owned(),
            url: URL.to_owned(),
            rev: Some(REV.to_owned()),
            ..PluginSpec::default()
        }]);
        config.plugin_host.max_restarts = 1;
        config.plugin_host.backoff_ms = 1;
        config.plugin_host.backoff_max_ms = 1;
        let (loaded, warnings) = Externals::load(
            &config,
            &paths,
            None,
            None,
            Arc::new(|| {}),
            Arc::new(|_| {}),
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        Self {
            dir,
            externals: loaded.expect("the plugin is installed"),
            editor: EditorState::new(),
            modal: ModalEngine::new(),
        }
    }

    fn starts(&self) -> usize {
        std::fs::read_to_string(starts_file(self.dir.path())).map_or(0, |text| text.lines().count())
    }

    fn state(&self) -> PluginState {
        self.externals.status()["demo"].state
    }

    /// Runs `:Demo args` and returns what the user is told.
    fn demo(&mut self, args: &str) -> String {
        let command = CommandId::new("plugin.demo.Demo");
        assert!(self.externals.run_command(&command, args.to_owned()));
        let mut messages = Vec::new();
        self.wait_until(|rig| {
            messages.extend(
                rig.externals
                    .poll(&mut rig.editor, &rig.modal)
                    .messages
                    .into_iter()
                    .map(|m| m.text),
            );
            !messages.is_empty()
        });
        messages.join("\n")
    }

    fn wait_until(&mut self, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            let status = self.externals.status();
            assert!(Instant::now() < deadline, "still {status:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn starts_file(dir: &Path) -> PathBuf {
    dir.join("starts")
}

fn broken_file(dir: &Path) -> PathBuf {
    dir.join("broken")
}

#[test]
fn a_running_plugin_starts_again() {
    for name in [Some("demo"), None] {
        let mut rig = Rig::new();
        assert!(rig.demo("one").contains("boom one"));
        assert_eq!(rig.starts(), 1);

        let message = rig.externals.restart_plugin(name);
        assert!(message.contains("Restarting"), "{message}");
        rig.wait_until(|rig| rig.starts() == 2 && rig.state() == PluginState::Running);
        assert!(rig.demo("two").contains("boom two"));
        assert_eq!(rig.externals.status()["demo"].crashes, 0);
        rig.externals.shutdown();
    }
}

#[test]
fn a_plugin_turned_off_after_crashes_starts_again() {
    let mut rig = Rig::new();
    let broken = broken_file(rig.dir.path());
    std::fs::write(&broken, "").unwrap();
    rig.wait_until(|rig| {
        rig.demo("");
        rig.state() == PluginState::Quarantined
    });

    std::fs::remove_file(&broken).unwrap();
    let message = rig.externals.restart_plugin(Some("demo"));
    assert_eq!(message, "Restarting plugin demo");
    rig.wait_until(|rig| rig.state() == PluginState::Running);
    assert!(rig.demo("after").contains("boom after"));
    rig.externals.shutdown();
}

#[test]
fn a_plugin_that_was_not_running_stays_so_when_all_restart() {
    let mut rig = Rig::new();
    assert_eq!(rig.externals.restart_plugin(None), "No plugin is running");
    assert_eq!(rig.externals.restart_plugin(Some("x")), "Unknown plugin: x");
    assert_eq!(rig.starts(), 0);
    rig.externals.shutdown();
}
