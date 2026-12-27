//! `service/start` from a plugin that runs, through its permission and the
//! user's answer. What the service itself does is in `service/tests.rs`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::overlays::DialogInput;
use ruvi_core::packages::plugins::{PluginProjectOverride, PluginSpec};
use ruvi_core::plugin_api::Capability;
use ruvi_modal::ModalEngine;
use ruvi_protocols::plugin::PERMISSION_DENIED;

use super::super::plugin_ui_tests::FIXTURE;
use super::super::*;
use crate::RuntimeServices;
use crate::app::dialog::{draw_for_test, feed};
use crate::service::tests::needs::{Need, available};
use crate::service::tests::{SERVICE_TABLES, probe_services, write_program};
#[cfg(target_os = "linux")]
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
request = ["ui", "service"]
"#;

struct Rig {
    tmp: tempfile::TempDir,
    data: PathBuf,
    editor: EditorState,
    modal: ModalEngine,
    services: RuntimeServices,
    messages: Vec<String>,
}

impl Rig {
    /// A plugin that asked for its service, which does `what`, with the
    /// user's `allow`.
    fn new(what: &str, allow: &[Capability]) -> Self {
        let mut rig = Self::installed(what, allow, FIXTURE);
        rig.go();
        rig
    }

    /// The plugin `script`, not started.
    fn installed(what: &str, allow: &[Capability], script: &str) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let paths = XdgPaths::from_dirs(base.join("config"), base.join("data"), base.join("state"));
        let data = paths.plugin_data_dir("demo");
        let root = base.join("project");
        std::fs::create_dir_all(&root).unwrap();
        let package = paths.plugins_dir().join("demo");
        let source = package.join("source");
        write_program(&source.join("bin"), what, &data);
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
        let config = RuviConfig::default().with_plugins(vec![PluginSpec {
            name: "demo".to_owned(),
            url: "https://example.com/demo".to_owned(),
            rev: Some(REV.to_owned()),
            allow: allow.to_vec(),
            projects: vec![PluginProjectOverride {
                path: root.display().to_string(),
                env: Some(vec!["CARGO_MANIFEST_DIR".to_owned()]),
                ..PluginProjectOverride::default()
            }],
            ..PluginSpec::default()
        }]);
        let (wake, changed) = (Arc::new(|| {}), Arc::new(|_| {}));
        let (loaded, warnings) = Externals::load(&config, &paths, Some(&root), None, wake, changed);
        assert!(warnings.is_empty(), "{warnings:?}");
        let mut externals = loaded.expect("the plugin is installed");
        externals.services.services = probe_services(paths);
        #[cfg(target_os = "linux")]
        {
            std::fs::create_dir(base.join("run")).unwrap();
            externals.services.process = process::window(&base);
        }
        let mut modal = ModalEngine::new();
        assert_eq!(externals.bind(&mut modal), [] as [&str; 0]);
        let mut services = RuntimeServices::bare(crate::PluginHost::new());
        services.externals = Some(externals);
        Self {
            tmp,
            data,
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

    fn ran(&self) -> bool {
        self.data.join("runs").exists()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::write(self.data.join("quit"), "");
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

const SERVICE: &[Capability] = &[Capability::Ui, Capability::Service];

#[test]
fn the_question_says_what_starts_and_the_safe_answer_comes_first() {
    need_plugin_and_sockets!();
    let mut rig = Rig::new("listens", SERVICE);
    rig.question();
    let dialog = rig.editor.dialog().unwrap().clone();
    assert!(dialog.title.starts_with("Plugin demo: "), "{dialog:?}");
    let text = dialog.body.join("\n");
    for part in ["demod", "https://example.com/demo", "sandbox", "after Ruvi"] {
        assert!(text.contains(part), "no {part}: {text}");
    }
    assert_eq!((dialog.selected, dialog.cancel), (0, 0));
    assert_eq!(dialog.choices[0].label, "Don't start");
    // It is a yes for good, so no key says it (decision 0058).
    assert!(
        dialog
            .choices
            .iter()
            .all(|c| c.shortcut.is_none() && !c.approve)
    );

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
fn a_yes_starts_what_the_manifest_names_and_is_kept() {
    need_plugin_and_sockets!();
    let mut rig = Rig::new("listens", SERVICE);
    rig.question();
    rig.press(DialogInput::Next);
    rig.press(DialogInput::Confirm);
    let answer = rig.answer();
    assert!(answer.contains("state:started"), "{answer}");
    assert!(answer.contains("updatePending:false"), "{answer}");
    let runs = std::fs::read_to_string(rig.data.join("runs")).unwrap();
    assert!(runs.starts_with("serve "), "{runs}");
    // The variable is only in the table of this project.
    let env = std::fs::read_to_string(rig.data.join("env")).unwrap();
    assert!(!env.contains("CARGO_MANIFEST_DIR"), "{env}");

    rig.go();
    let answer = rig.answer();
    assert!(answer.contains("state:running"), "{answer}");
}

/// Why: the process that manages services runs for the user who has one, and
/// for nobody else (decision 0067).
#[cfg(target_os = "linux")]
#[test]
fn only_a_service_starts_the_process_that_manages_them() {
    need_plugin_and_sockets!();
    let mut without = Rig::new("listens", &[Capability::Ui]);
    without.until(|rig| rig.messages.iter().any(|m| m.contains("answer")));
    assert!(!process::runs(without.tmp.path()));

    let mut rig = Rig::installed("listens", SERVICE, FIXTURE);
    assert!(!process::runs(rig.tmp.path()));
    rig.go();
    rig.question();
    assert!(process::runs(rig.tmp.path()));

    // It is a condition for the service, not a side effect.
    rig.externals().services.process = process::broken_window(rig.tmp.path());
    rig.press(DialogInput::Next);
    rig.press(DialogInput::Confirm);
    let answer = rig.answer();
    assert!(
        answer.contains("ruvi --services: it could not start"),
        "{answer}"
    );
    assert!(!rig.ran());
}

/// Why: the process must stay while a window with such a plugin is open, also
/// when another window started it.
#[cfg(target_os = "linux")]
#[test]
fn a_window_with_such_a_plugin_joins_the_process_that_runs() {
    need_plugin_and_sockets!();
    let mut rig = Rig::installed("listens", SERVICE, FIXTURE);
    let home = rig.tmp.path().to_path_buf();
    rig.externals().services.join();
    assert!(!process::is_connected(&rig.externals().services.process));
    let other = process::window(&home);
    other.start().unwrap();
    rig.externals().services.join();
    let mine = rig.externals().services.process.clone();
    rig.until(|_| process::is_connected(&mine));
    drop(other);
    std::thread::sleep(POLL_EVERY * 10);
    assert!(process::runs(&home));
}

#[test]
fn without_the_permission_nothing_starts_and_the_user_reads_which_one() {
    need_plugin_and_sockets!();
    let mut rig = Rig::new("listens", &[Capability::Ui]);
    rig.until(|rig| rig.messages.iter().any(|m| m.contains("answer")));
    let messages = rig.messages.join("\n");
    assert!(
        messages.contains("(add \"service\" to allow = [...] in its [plugin.demo] table)"),
        "{messages}"
    );
    let code = format!("code:{PERMISSION_DENIED}");
    assert!(messages.contains(&code), "{messages}");
    assert_eq!(rig.externals().plugin_ui().confirms.pending_len(), 0);
    assert!(!rig.ran());
}

#[test]
fn the_user_reads_why_a_start_failed() {
    need_plugin_and_sockets!();
    let mut rig = Rig::new("dies", SERVICE);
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
    let mut rig = Rig::installed("listens", SERVICE, &script);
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
    let mut rig = Rig::new("listens", SERVICE);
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
