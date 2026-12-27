//! `service/start` from a plugin that runs, through its permission and the
//! user's answer. What the service itself does is in `service/tests.rs`.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use ruvi_core::overlays::DialogInput;
use ruvi_modal::ModalEngine;

use super::super::plugin_ui_tests::FIXTURE;
use super::super::*;
use super::RIGHTS;
use crate::RuntimeServices;
use crate::app::dialog::{draw_for_test, feed};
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
    services: RuntimeServices,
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
        std::fs::create_dir_all(&root).unwrap();
        let package = paths.plugins_dir().join("demo");
        let source = package.join("source");
        for dir in [&source.join("bin"), &base.join("config"), &base.join("run")] {
            std::fs::create_dir_all(dir).unwrap();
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
        let mut services = RuntimeServices::bare(crate::PluginHost::new());
        services.externals = Some(externals);
        Self {
            tmp,
            asked: std::sync::mpsc::channel().1,
            editor: EditorState::new(),
            modal,
            services,
            messages: Vec::new(),
        }
    }

    fn externals(&mut self) -> &mut Externals {
        self.services.externals.as_mut().unwrap()
    }

    fn go(&mut self) {
        let go = command_id("demo", "Go");
        assert!(self.externals().run_command(&go, String::new()));
    }

    fn until(&mut self, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while !done(self) {
            assert!(Instant::now() < deadline, "timed out: {:?}", self.messages);
            let externals = self.services.externals.as_mut().unwrap();
            let update = externals.poll(&mut self.editor, &self.modal);
            self.messages.extend(update.messages);
            std::thread::sleep(POLL_EVERY);
        }
    }

    /// Waits for the question and shows it.
    fn question(&mut self) {
        self.until(|rig| rig.externals().plugin_ui().confirms.pending_len() == 1);
        let externals = self.services.externals.as_mut().unwrap();
        let confirms = &mut externals.plugin_ui_mut().confirms;
        let dialog = &mut self.services.dialog;
        assert!(dialog.try_present_confirm(&mut self.editor, confirms));
    }

    fn press(&mut self, input: DialogInput) {
        draw_for_test(&mut self.editor);
        let config = &mut RuviConfig::default();
        feed(
            input,
            &mut self.editor,
            &mut self.modal,
            config,
            &mut self.services,
        );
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
        self.externals().shutdown();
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

#[test]
fn the_question_says_what_starts_and_the_safe_answer_comes_first() {
    need_plugin_and_sockets!();
    let mut rig = Rig::new(STARTED);
    rig.question();
    let dialog = rig.editor.dialog().unwrap().clone();
    assert!(dialog.title.starts_with("Plugin demo: "), "{dialog:?}");
    let text = dialog.body.join("\n");
    for part in [
        "demod",
        "https://example.com/demo",
        "sandbox",
        "after Ruvi",
        "/project",
        "read the project's files, and",
        "run the programs of this computer",
        "CARGO_MANIFEST_DIR",
        "no internet",
    ] {
        assert!(text.contains(part), "no {part}: {text}");
    }
    // It says only what the service can do.
    for part in ["change them", "commits"] {
        assert!(!text.contains(part), "{part}: {text}");
    }
    assert_eq!((dialog.selected, dialog.cancel), (0, 0));
    assert_eq!(dialog.choices[0].label, "Don't start");
    // It is a yes for good, so no key says it (decision 0058).
    let by_key = |c: &ruvi_core::overlays::DialogChoice| c.shortcut.is_some() || c.approve;
    assert!(!dialog.choices.iter().any(by_key));

    for stray in ['y', 'Y', 's', '1', '2'] {
        rig.press(DialogInput::Shortcut(stray));
        assert!(rig.editor.dialog().is_some(), "{stray} answered it");
    }
    rig.press(DialogInput::Confirm);
    let answer = rig.answer();
    assert!(answer.contains("state:declined"), "{answer}");
    assert!(!rig.ran());

    // A no isn't kept: the next use asks again.
    rig.go();
    rig.question();
    rig.press(DialogInput::Cancel);
    assert!(rig.answer().contains("state:declined"));
    assert!(!rig.ran());
}

#[test]
fn a_yes_asks_the_process_for_this_plugin_and_project_and_is_kept() {
    need_plugin_and_sockets!();
    let mut rig = Rig::new(STARTED);
    rig.question();
    rig.press(DialogInput::Next);
    rig.press(DialogInput::Confirm);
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

    rig.go();
    assert!(rig.answer().contains("state:started"));
    assert!(rig.ran(), "without another question");
}

/// Why: the user would say yes to something the question doesn't name.
#[test]
fn the_question_has_words_for_every_capability() {
    let known = ruvi_core::packages::services::SERVICE_CAPABILITIES;
    for capability in known {
        assert!(RIGHTS.iter().any(|(named, _)| *named == capability));
    }
}

/// Why: the process that manages services runs for the user who has one, and
/// for nobody else (decision 0067).
#[test]
fn only_a_yes_starts_the_process_that_manages_services() {
    need_plugin_and_sockets!();
    let mut rig = Rig::installed(ALLOWED, FIXTURE);
    let home = rig.tmp.path().to_path_buf();
    rig.go();
    rig.question();
    assert!(!process::runs(&home));

    // It is a condition for the service, not a side effect.
    let paths = process::paths(&home);
    let broken = process::broken_window(&home);
    rig.externals().services.services = Services::with_process(paths, broken);
    rig.press(DialogInput::Next);
    rig.press(DialogInput::Confirm);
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
    let mine = rig.externals().services.services.process().clone();
    rig.externals().services.join();
    assert!(!process::is_connected(&mine));
    let other = process::window(&home);
    other.start().unwrap();
    rig.externals().services.join();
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
    rig.externals().services.is_confined = false;
    rig.go();
    let answer = rig.answer();
    assert!(answer.contains("bubblewrap"), "{answer}");
    assert_eq!(rig.externals().plugin_ui().confirms.pending_len(), 0);
}

#[test]
fn without_its_section_nothing_starts_and_the_user_reads_what_to_write() {
    need_plugin_and_sockets!();
    let mut rig = Rig::installed("", FIXTURE);
    rig.go();
    rig.until(|rig| rig.messages.iter().any(|m| m.contains("did not start:")));
    let messages = rig.messages.join("\n");
    assert!(messages.contains("[plugin.demo.service]"), "{messages}");
    assert_eq!(rig.externals().plugin_ui().confirms.pending_len(), 0);
}

#[test]
fn the_user_reads_why_a_start_failed() {
    need_plugin_and_sockets!();
    let mut rig = Rig::new(r#"{"refused":"demod ended right away (log: /x/demo-service.log)"}"#);
    rig.question();
    rig.press(DialogInput::Next);
    rig.press(DialogInput::Confirm);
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

/// Why: with two questions about one service, the user answers the second
/// without need, and a no to it would mean nothing.
#[test]
fn asking_twice_puts_one_question() {
    need_plugin_and_sockets!();
    let once = r#"send "$(cat req.json)""#;
    let twice = r#"send "$(cat req.json)"; sleep 0.5; send "$(cat req.json)""#;
    let script = FIXTURE.replace(once, twice);
    let mut rig = Rig::installed(ALLOWED, &script);
    rig.go();
    rig.question();
    let answer = rig.answer();
    assert!(answer.contains("Ruvi is asking the user"), "{answer}");
    assert_eq!(rig.externals().plugin_ui().confirms.pending_len(), 0);
    assert!(rig.editor.dialog().is_some());
}

/// Why: a question of a plugin that ended would start something for nobody.
#[test]
fn the_question_ends_with_its_plugin() {
    need_plugin_and_sockets!();
    let mut rig = Rig::new(STARTED);
    rig.question();
    rig.externals().restart_plugin(Some("demo"));
    rig.go();
    let externals = rig.services.externals.as_mut().unwrap();
    let confirms = &mut externals.plugin_ui_mut().confirms;
    let dropped = rig
        .services
        .dialog
        .drop_plugin(&mut rig.editor, confirms, "demo");
    assert!(dropped.active_dropped);
    dropped.cancel_all();
    rig.question();
    rig.press(DialogInput::Confirm);
    assert!(rig.answer().contains("state:declined"));
    assert_eq!(rig.externals().plugin_ui().confirms.pending_len(), 0);
}
