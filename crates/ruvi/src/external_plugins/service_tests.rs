//! `service/start` from a plugin that runs, with what the
//! user's `config.toml` gives. What the service itself does is in `service/tests.rs`.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use ruvi_core::persistence::create_private_dir;
use ruvi_modal::ModalEngine;

use super::super::plugin_ui_tests::FIXTURE;
use super::super::*;
use crate::service::Services;
use crate::service::tests::SERVICE_TABLES;
use crate::service::tests::needs::{Need, available};
use crate::services_process::tests as process;

const REV: &str = "0123456789012345678901234567890123456789";
const WAIT_LIMIT: Duration = Duration::from_secs(15);
const POLL_EVERY: Duration = Duration::from_millis(10);

/// The plugin names a program of its own, which must change nothing.
const REQUEST: &str = r#"{"jsonrpc":"2.0","id":7,"method":"service/start","params":{"command":["/bin/sh","-c","exit 1"]}}"#;

const MANIFEST: &str = r#"
[plugin]
name = "demo"
version = "0.1.0"
protocol = 1

[run]
command = ["bin/run.sh"]

[activation]
commands = [{ name = "Go", desc = "Start the service" }]

[permissions]
request = ["ui"]
"#;

struct Rig {
    tmp: tempfile::TempDir,
    /// What the process that manages services was asked.
    asked: Receiver<String>,
    editor: EditorState,
    modal: ModalEngine,
    externals: Externals,
    messages: Vec<String>,
}

impl Rig {
    /// A plugin that asked for its service. The process that manages services
    /// answers `reply`.
    fn new(reply: &'static str) -> Self {
        let mut rig = Self::installed(ALLOWED, FIXTURE);
        rig.asked = process::stand_in(rig.tmp.path(), reply);
        rig.go();
        rig
    }

    /// The plugin `script`, not started, and no process either. `service` is
    /// its table in `config.toml`.
    fn installed(service: &str, script: &str) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let paths = process::paths(&base);
        let root = base.join("project");
        create_private_dir(&root).unwrap();
        let package = paths.plugins_dir().join("demo");
        let source = package.join("source");
        for dir in [&source.join("bin"), &base.join("config"), &base.join("run")] {
            create_private_dir(dir).unwrap();
        }
        let write = |path: PathBuf, text: &str| std::fs::write(path, text).unwrap();
        write(
            package.join("installed.toml"),
            &format!(
                "format = 1\nname = \"demo\"\nurl = \"https://example.com/demo\"\nrev = \"{REV}\"\n"
            ),
        );
        write(source.join("bin/run.sh"), &format!("#!/bin/sh{script}"));
        make_executable(&source.join("bin/run.sh"));
        write(
            source.join("ruvi-plugin.toml"),
            &format!("{MANIFEST}{SERVICE_TABLES}"),
        );
        write(source.join("req.json"), REQUEST);
        write(source.join("bin/demod"), "");
        write(
            paths.config_file(),
            &format!(
                "[plugin.demo]\nurl = \"https://example.com/demo\"\nrev = \"{REV}\"\n\
                 allow = [\"ui\"]\nenv = [\"CARGO_MANIFEST_DIR\"]\n{service}"
            ),
        );
        let (config, _) = RuviConfig::load_for_reload_warnings(&paths).unwrap();
        let (wake, changed) = (Arc::new(|| {}), Arc::new(|_| {}));
        let (loaded, warnings) = Externals::load(
            &config,
            &paths,
            Some(ProjectRoot::new(&root)),
            None,
            wake,
            changed,
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        let mut externals = loaded.expect("the plugin is installed");
        externals.services.services = Services::with_process(paths, process::window(&base));
        // The tests of the real sandbox are elsewhere.
        externals.services.is_confined = true;
        let mut modal = ModalEngine::new();
        assert_eq!(externals.bind(&mut modal), [] as [&str; 0]);
        Self {
            tmp,
            asked: std::sync::mpsc::channel().1,
            editor: EditorState::new(),
            modal,
            externals,
            messages: Vec::new(),
        }
    }

    fn go(&mut self) {
        let go = command_id("demo", "Go");
        assert!(self.externals.run_command(&go, String::new()));
    }

    fn until(&mut self, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while !done(self) {
            assert!(Instant::now() < deadline, "timed out: {:?}", self.messages);
            let update = self.externals.poll(&mut self.editor, &self.modal);
            self.messages
                .extend(update.messages.into_iter().map(|m| m.text));
            std::thread::sleep(POLL_EVERY);
        }
    }

    /// What the plugin got.
    fn answer(&mut self) -> String {
        self.messages.clear();
        let is_answer = |m: &String| m.contains("answer");
        self.until(|rig| rig.messages.iter().any(is_answer));
        self.messages.iter().find(|m| is_answer(m)).unwrap().clone()
    }

    /// Whether the process was asked for anything.
    fn ran(&self) -> bool {
        self.asked.try_recv().is_ok()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.externals.shutdown();
    }
}

fn make_executable(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

macro_rules! need_plugin_and_sockets {
    () => {
        if !available(&[Need::RunFromTemp, Need::UnixSocket]) {
            return;
        }
    };
}

const ALLOWED: &str = "[plugin.demo.service]\nallow = [\"project-read\", \"exec\"]\n";
const STARTED: &str = r#"{"runs":{"state":"started","updatePending":false}}"#;

/// Why: the section in `config.toml` is the user's only yes, so nothing asks
/// again.
#[test]
fn the_process_is_asked_for_this_plugin_and_project_with_no_question() {
    need_plugin_and_sockets!();
    let mut rig = Rig::new(STARTED);
    let answer = rig.answer();
    assert!(answer.contains("state:started"), "{answer}");
    assert!(answer.contains("updatePending:false"), "{answer}");
    let asked = rig.asked.try_recv().unwrap();
    let asked: serde_json::Value = serde_json::from_str(&asked).unwrap();
    assert_eq!(asked["method"], "service/start");
    let params = &asked["params"];
    assert_eq!(params["plugin"], "demo");
    let project = rig.tmp.path().canonicalize().unwrap().join("project");
    let bytes = serde_json::json!(project.to_str().unwrap().as_bytes());
    assert_eq!((&params["opened"], &params["real"]), (&bytes, &bytes));
    // The short environment, and what the plugin's table names.
    let env = params["env"].as_array().unwrap();
    let names = |name: &str| {
        env.iter()
            .any(|var| var[0] == serde_json::json!(name.as_bytes()))
    };
    assert!(names("PATH") && names("CARGO_MANIFEST_DIR"), "{env:?}");
    assert!(std::env::var_os("CARGO_PKG_NAME").is_some());
    assert!(!names("CARGO_PKG_NAME"), "{env:?}");

    assert_eq!(rig.externals.plugin_ui().confirms.pending_len(), 0);

    rig.go();
    assert!(rig.answer().contains("state:started"));
    assert!(rig.ran());
}

/// Why: it is a condition for the service, not a side effect.
#[test]
fn a_service_needs_the_process_that_manages_them() {
    need_plugin_and_sockets!();
    let mut rig = Rig::installed(ALLOWED, FIXTURE);
    let home = rig.tmp.path().to_path_buf();
    let broken = process::broken_window(&home);
    rig.externals.services.services = Services::with_process(process::paths(&home), broken);
    rig.go();
    let answer = rig.answer();
    let why = "ruvi --services: it could not start";
    assert!(answer.contains(why), "{answer}");
}

/// Why: the process must stay while a window with such a plugin is open, also
/// when another window started it.
#[test]
fn a_window_with_such_a_plugin_joins_the_process_that_runs() {
    need_plugin_and_sockets!();
    let mut rig = Rig::installed(ALLOWED, FIXTURE);
    let home = rig.tmp.path().to_path_buf();
    let mine = rig.externals.services.services.process().clone();
    rig.externals.services.join();
    assert!(!process::is_connected(&mine));
    let other = process::window(&home);
    other.start().unwrap();
    rig.externals.services.join();
    rig.until(|_| process::is_connected(&mine));
    drop(other);
    std::thread::sleep(POLL_EVERY * 10);
    assert!(process::runs(&home));
}

/// Why: without bubblewrap a plugin reaches the socket of any service, and
/// Ruvi can't take that back while it runs.
#[test]
fn a_window_without_bubblewrap_starts_no_service() {
    need_plugin_and_sockets!();
    let mut rig = Rig::installed(ALLOWED, FIXTURE);
    rig.externals.services.is_confined = false;
    rig.go();
    let answer = rig.answer();
    assert!(answer.contains("bubblewrap"), "{answer}");
}

#[test]
fn without_its_section_nothing_starts_and_the_user_reads_what_to_write() {
    need_plugin_and_sockets!();
    let mut rig = Rig::installed("", FIXTURE);
    rig.go();
    rig.until(|rig| rig.messages.iter().any(|m| m.contains("did not start:")));
    let messages = rig.messages.join("\n");
    assert!(messages.contains("[plugin.demo.service]"), "{messages}");
    // Not even the process that manages services.
    assert!(!process::runs(rig.tmp.path()));
}

#[test]
fn the_user_reads_why_a_start_failed() {
    need_plugin_and_sockets!();
    let mut rig = Rig::new(r#"{"refused":"demod ended right away (log: /x/demo-service.log)"}"#);
    let said = |m: &String| m.starts_with("Plugin demo: its service did not start: demod ended");
    rig.until(|rig| rig.messages.iter().any(said));
    // The newest message stays on the screen, and has to fit in one line.
    let full = rig.messages.iter().position(said).unwrap();
    let shown = &rig.messages[full + 1];
    assert!(shown.starts_with("Plugin demo: its service did not start"));
    assert!(shown.contains(":messages") && shown.len() < 70, "{shown}");
    rig.until(|rig| rig.messages.iter().any(|m| m.contains("answer")));
    let answer = rig.messages.iter().find(|m| m.contains("answer")).unwrap();
    assert!(answer.contains("demo-service.log"), "{answer}");
}

/// Why: a plugin that asks again and again must not start a worker each time.
#[test]
fn a_second_call_waits_for_the_first() {
    need_plugin_and_sockets!();
    let once = r#"send "$(cat req.json)""#;
    let twice = r#"send "$(cat req.json)"; send "$(cat req.json)""#;
    let script = FIXTURE.replace(once, twice);
    assert_ne!(script, FIXTURE);
    let mut rig = Rig::installed(ALLOWED, &script);
    // Another process holds the lock, so the first call takes a while.
    let _lock = process::lock(rig.tmp.path());
    rig.go();
    rig.until(|rig| {
        let waiting = &rig.externals.services.waiting;
        waiting.get("demo").is_some_and(|calls| calls.len() == 2)
    });
}
