//! End-to-end tests of the External Plugin API v1 calls that keep state
//! (`ui/confirm`, `ui/flow/*`, `review/*`, `editor/open`), with an `sh`
//! plugin going through the real host: permission checks, dispatch, the
//! user's keys and the notifications back.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::editor::EditorState;
use ruvi_core::overlays::DialogInput;
use ruvi_core::packages::plugins::PluginSpec;
use ruvi_core::plugin_api::Capability;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, ModalEngine};
use ruvi_protocols::plugin::PERMISSION_DENIED;

use super::review_actions::{self, ReviewCommand};
use super::*;
use crate::RuntimeServices;
use crate::app::dialog::{DialogState, draw_for_test, feed_with_state};
use ruvi_core::tab_context::TabContextMap;

/// A plugin whose `:Go` sends the request in `req.json` (with id 7),
/// reads the answer, reads one more message (a notification) when the file
/// `wait` exists and the answer is not an error, and reports both, without double quotes, as a command
/// error so the test reads them on the command line.
const FIXTURE: &str = r#"
send() { printf 'Content-Length: %d\r\n\r\n%s' "${#1}" "$1"; }
read_msg() {
  len=0
  while IFS= read -r line; do
    line=$(printf '%s' "$line" | tr -d '\r')
    [ -z "$line" ] && break
    case "$line" in Content-Length:*) len=${line#*: } ;; esac
  done
  [ "$len" -gt 0 ] || exit 0
  MSG=$(head -c "$len")
}
id_of() { printf '%s' "$MSG" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'; }
while true; do
  read_msg
  case "$MSG" in
    *'"method":"initialize"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":{\"protocolVersion\":1}}" ;;
    *'"method":"command/run"'*)
      run=$(id_of)
      send "$(cat req.json)"
      read_msg
      reply=$(printf '%s' "$MSG" | tr -d '"')
      if [ -f wait ] && [ "${reply#*error}" = "$reply" ]; then
        read_msg
        reply="$reply then $(printf '%s' "$MSG" | tr -d '"')"
      fi
      send "{\"jsonrpc\":\"2.0\",\"id\":$run,\"error\":{\"code\":-32000,\"message\":\"answer $reply\"}}" ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$(id_of),\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

const MANIFEST: &str = r#"
[plugin]
name = "ui"
version = "0.1.0"
protocol = 1

[run]
command = ["sh", "run.sh"]

[activation]
commands = [{ name = "Go", desc = "Send the request" }]

[permissions]
request = ["ui", "review", "project-read", "open-links"]
"#;

/// A file in the project for reviews to change.
const SOURCE_FILE: &str = "lib.rs";
const SOURCE_TEXT: &str = "one\ntwo\n";
const REV: &str = "0123456789012345678901234567890123456789";
const WAIT_LIMIT: Duration = Duration::from_secs(10);
const POLL_EVERY: Duration = Duration::from_millis(10);

struct Rig {
    _tmp: tempfile::TempDir,
    /// The project root the plugin works in.
    root: PathBuf,
    externals: Externals,
    editor: EditorState,
    modal: ModalEngine,
    messages: Vec<String>,
}

impl Rig {
    /// Installs the plugin with `request` in `req.json` (`{root}` is
    /// replaced with the project root) and runs `:Go`.
    fn start(request: &str, wait: bool) -> Self {
        let allow = [Capability::Ui, Capability::Review, Capability::ProjectRead];
        Self::start_allowing(request, wait, &allow)
    }

    /// [`Self::start`] with the user's `allow` list.
    fn start_allowing(request: &str, wait: bool, allow: &[Capability]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let paths = XdgPaths {
            config_dir: base.join("config"),
            data_dir: base.join("data"),
            state_dir: base.join("state"),
        };
        let root = base.join("project");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(SOURCE_FILE), SOURCE_TEXT).unwrap();
        let package = paths.plugins_dir().join("ui");
        let source = package.join("source");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            package.join("installed.toml"),
            format!(
                "format = 1\nname = \"ui\"\nurl = \"https://example.com/ui\"\nrev = \"{REV}\"\n"
            ),
        )
        .unwrap();
        std::fs::write(source.join("run.sh"), FIXTURE).unwrap();
        std::fs::write(source.join("ruvi-plugin.toml"), MANIFEST).unwrap();
        let request = request
            .replace("{root}", &root.display().to_string())
            .replace("{file}", SOURCE_FILE);
        std::fs::write(source.join("req.json"), request).unwrap();
        if wait {
            std::fs::write(source.join("wait"), "").unwrap();
        }
        let config = RuviConfig {
            ..RuviConfig::default()
        }
        .with_plugins(vec![PluginSpec {
            name: "ui".to_owned(),
            url: "https://example.com/ui".to_owned(),
            rev: Some(REV.to_owned()),
            allow: allow.to_vec(),
            ..PluginSpec::default()
        }]);
        let (loaded, warnings) = Externals::load(
            &config,
            &paths,
            Some(&root),
            None,
            Arc::new(|| {}),
            Arc::new(|_| {}),
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        let mut externals = loaded.expect("the plugin is installed");
        let mut modal = ModalEngine::new();
        assert_eq!(externals.bind(&mut modal), [] as [&str; 0]);
        assert!(externals.run_command(&command_id("ui", "Go"), String::new()));
        Self {
            _tmp: tmp,
            root,
            externals,
            editor: EditorState::new(),
            modal,
            messages: Vec::new(),
        }
    }

    /// Polls the plugin (like the event loop does) until `done` holds.
    fn until(&mut self, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while !done(self) {
            assert!(Instant::now() < deadline, "timed out: {:?}", self.messages);
            let update = self.externals.poll(&mut self.editor, &self.modal);
            self.messages.extend(update.messages);
            let _ = self.externals.flush_plugin_ui(&mut self.editor);
            std::thread::sleep(POLL_EVERY);
        }
    }

    /// Waits for the plugin's report and stops it.
    fn answer(mut self) -> (String, Self) {
        self.until(|rig| rig.messages.iter().any(|m| m.contains("answer")));
        self.externals.shutdown();
        (self.messages.join("\n"), self)
    }

    /// Opens a tab with a text box that has the keyboard.
    fn open_text_box(&mut self) {
        let mut tabs = TabContextMap::default();
        let scope = tabs::TabOpenScope {
            plugin: "ui",
            project_root: &self.root,
            plugin_data_dir: &self.root,
            can_access_worktrees: false,
        };
        let params = serde_json::json!({ "root": self.root });
        let params = serde_json::from_value(params).unwrap();
        let tab = tabs::open(&mut self.editor, &mut tabs, scope, &params).unwrap();
        let params = serde_json::json!({ "tab": tab.tab });
        let params = serde_json::from_value(params).unwrap();
        let docked = &mut self.externals.plugin_ui_mut().docked;
        docked.open("ui", params, &tabs).unwrap();
    }

    fn key(&mut self, ch: char) {
        let key = KeyPress::new(KeyCode::Char(ch), KeyModifiers::default());
        let taken = self.externals.plugin_ui_key(key, &mut self.editor, true);
        assert!(taken, "{ch}");
    }
}

// Why: a plugin question must reach the user as the standard dialog and
// the picked choice must go back as the answer to the plugin's call.
#[test]
fn ui_confirm_answers_with_the_choice_the_user_picked() {
    let mut rig = Rig::start(
        r#"{"jsonrpc":"2.0","id":7,"method":"ui/confirm","params":{"title":"Delete?","message":"Delete the branch?","choices":[{"id":"yes","label":"Yes"},{"id":"no","label":"No"}]}}"#,
        false,
    );
    rig.until(|rig| rig.externals.plugin_ui().confirms.pending_len() == 1);
    let mut dialog = DialogState::default();
    let confirms = &mut rig.externals.plugin_ui_mut().confirms;
    assert!(dialog.try_present_confirm(&mut rig.editor, confirms));
    let title = rig.editor.dialog().unwrap().title.clone();
    assert!(title.starts_with("Plugin ui: "), "{title}");
    draw_for_test(&mut rig.editor);
    let (_, reply) = feed_with_state(
        DialogInput::Confirm,
        &mut rig.editor,
        &mut rig.modal,
        None,
        &mut dialog,
        &mut rig.externals.plugin_ui_mut().confirms,
    );
    reply.expect("the dialog was answered").respond();
    assert!(rig.editor.dialog().is_none());
    let (message, _) = rig.answer();
    assert!(message.contains("choice:no"), "{message}");
}

/// What the plugin gets when it asks for a page and the user gives `inputs`.
/// The browser is a program that writes its address to a file.
fn ask_for_a_page(url: &str, inputs: &[DialogInput]) -> (String, Rig) {
    ask_for_a_page_with(url, inputs, None, None, None)
}

fn ask_for_a_page_with(
    url: &str,
    inputs: &[DialogInput],
    browser_override: Option<Vec<String>>,
    clipboard: Option<Box<dyn ruvi_core::editor::Clipboard>>,
    mut frontend: Option<&mut dyn ruvi_tui::ui::Frontend>,
) -> (String, Rig) {
    let request =
        format!(r#"{{"jsonrpc":"2.0","id":7,"method":"browser/open","params":{{"url":"{url}"}}}}"#);
    let mut rig = Rig::start_allowing(&request, false, &[Capability::OpenLinks]);
    if let Some(cb) = clipboard {
        rig.editor.set_clipboard(cb);
    }
    rig.externals.plugin_ui_mut().browser = browser_override.unwrap_or_else(|| {
        ["sh", "-c", "printf %s \"$1\" > \"$0\""]
            .map(str::to_owned)
            .into_iter()
            .chain([
                rig.root.join("opened").display().to_string(),
                "{url}".into(),
            ])
            .collect()
    });
    rig.until(|rig| rig.externals.plugin_ui().confirms.pending_len() == 1);
    let mut services = RuntimeServices::bare(crate::PluginHost::new());
    services.externals = Some(rig.externals);
    let confirms = &mut services
        .externals
        .as_mut()
        .unwrap()
        .plugin_ui_mut()
        .confirms;
    assert!(
        services
            .dialog
            .try_present_confirm(&mut rig.editor, confirms)
    );
    for input in inputs {
        draw_for_test(&mut rig.editor);
        let fe: Option<&mut dyn ruvi_tui::ui::Frontend> = match frontend.as_mut() {
            Some(f) => Some(&mut **f),
            None => None,
        };
        crate::app::dialog::feed(
            *input,
            &mut rig.editor,
            &mut rig.modal,
            &mut RuviConfig::default(),
            &mut services,
            fe,
        );
    }
    rig.externals = services.externals.unwrap();
    rig.answer()
}

// Why: a plugin that can't start programs reaches the browser only through
// a yes from the user, who read the address (decision 0056).
#[test]
fn a_page_opens_only_when_the_user_says_yes() {
    const URL: &str = "https://example.com/a?b=c&d=$HOME";
    let (message, rig) = ask_for_a_page(URL, &[DialogInput::Confirm]);
    assert!(message.contains("opened:false"), "{message}");
    assert!(!rig.root.join("opened").exists());

    let (message, mut rig) = ask_for_a_page(URL, &[DialogInput::Prev, DialogInput::Confirm]);
    assert!(message.contains("opened:true"), "{message}");
    let opened = rig.root.join("opened");
    rig.until(|_| std::fs::read_to_string(&opened).is_ok_and(|text| text == URL));
}

#[test]
fn browser_open_copy_url_copies_and_propagates_status_message() {
    const URL: &str = "https://example.com/oauth?code=123";
    let (message, mut rig) = ask_for_a_page(URL, &[DialogInput::Next, DialogInput::Confirm]);
    assert!(message.contains("opened:false"), "{message}");
    assert!(!rig.root.join("opened").exists());
    assert_eq!(rig.editor.clipboard_mut().get_text().unwrap(), URL);
    assert_eq!(rig.modal.status_message(), Some("Copied URL to clipboard"));
}

#[test]
fn browser_open_copy_url_falls_back_to_osc52_via_dialog_feed() {
    use super::browser::tests::{FailingClipboard, Osc52MockFrontend};

    const URL: &str = "https://example.com/ssh-login";
    let mut spy = Osc52MockFrontend {
        captured: Vec::new(),
        fail: false,
    };
    let (message, rig) = ask_for_a_page_with(
        URL,
        &[DialogInput::Next, DialogInput::Confirm],
        None,
        Some(Box::new(FailingClipboard(true))),
        Some(&mut spy),
    );
    assert!(message.contains("opened:false"), "{message}");
    assert_eq!(spy.captured, vec![ruvi_tui::tui::encode_osc52(URL)]);
    assert_eq!(
        rig.modal.status_message(),
        Some("Copied URL to clipboard (OSC 52)")
    );
}

#[test]
fn browser_open_missing_binary_surfaces_warn_status_and_rpc_error() {
    const URL: &str = "https://example.com/sign-in";
    let missing = vec![
        "ruvi-nonexistent-browser-bin".to_owned(),
        "{url}".to_owned(),
    ];
    let (message, rig) = ask_for_a_page_with(
        URL,
        &[DialogInput::Prev, DialogInput::Confirm],
        Some(missing),
        None,
        None,
    );
    assert!(
        message.contains("ruvi-nonexistent-browser-bin"),
        "{message}"
    );
    let status = rig
        .modal
        .status_message()
        .expect("status line must show browser launch warning");
    assert!(status.starts_with("WARN "), "{status}");
    assert!(status.contains("ruvi-nonexistent-browser-bin"), "{status}");
    assert!(status.contains("config.toml"), "{status}");
}

#[test]
fn a_page_that_is_not_https_is_refused_without_a_question() {
    let request =
        r#"{"jsonrpc":"2.0","id":7,"method":"browser/open","params":{"url":"file:///etc/passwd"}}"#;
    let (message, rig) = Rig::start_allowing(request, false, &[Capability::OpenLinks]).answer();
    assert!(message.contains("must start with"), "{message}");
    assert_eq!(rig.externals.plugin_ui().confirms.pending_len(), 0);
}

// Why: opening links is a permission of its own; neither windows nor
// starting programs give it (decision 0056).
#[test]
fn a_page_needs_its_own_permission() {
    let request = r#"{"jsonrpc":"2.0","id":7,"method":"browser/open","params":{"url":"https://example.com"}}"#;
    let allow = [Capability::Ui, Capability::Exec];
    let (message, rig) = Rig::start_allowing(request, false, &allow).answer();
    assert!(
        message.contains(&format!("code:{PERMISSION_DENIED}")),
        "{message}"
    );
    assert_eq!(rig.externals.plugin_ui().confirms.pending_len(), 0);
}

// Why: a question must not interrupt a half-written message (decision 0044).
#[test]
fn ui_confirm_waits_until_the_text_box_is_not_being_written_in() {
    let mut rig = Rig::start(
        r#"{"jsonrpc":"2.0","id":7,"method":"ui/confirm","params":{"title":"Run?","message":"Run the tests?","choices":[{"id":"yes","label":"Yes"},{"id":"no","label":"No"}]}}"#,
        false,
    );
    rig.until(|rig| rig.externals.plugin_ui().confirms.pending_len() == 1);
    rig.open_text_box();
    let press = |externals: &mut Externals, code, editor: &mut EditorState| {
        let key = KeyPress::new(code, KeyModifiers::default());
        assert!(externals.plugin_ui_mut().input_key(key, editor, true));
    };
    press(&mut rig.externals, KeyCode::Char('2'), &mut rig.editor);
    let mut services = RuntimeServices::bare(crate::PluginHost::new());
    services.questions.set_delay(Duration::ZERO);
    services.externals = Some(rig.externals);
    let _ = crate::app::plugin_ui::tick(&mut rig.editor, &rig.modal, &mut services);
    assert!(rig.editor.dialog().is_none(), "the box holds a text");

    let externals = services.externals.as_mut().unwrap();
    press(externals, KeyCode::Backspace, &mut rig.editor);
    let _ = crate::app::plugin_ui::tick(&mut rig.editor, &rig.modal, &mut services);
    assert!(rig.editor.dialog().is_some(), "the box is empty");
}

// Why: an action key on a flow node must reach the plugin as
// `ui/flow/action`.
#[test]
fn a_flow_action_key_notifies_the_plugin() {
    let mut rig = Rig::start(
        r#"{"jsonrpc":"2.0","id":7,"method":"ui/flow/open","params":{"title":"Tour","nodes":[{"id":"start","title":"Start","body":"Read me","kind":"explain","actions":[{"id":"fix","label":"Fix","key":"f"}]}],"edges":[],"mode":"step"}}"#,
        true,
    );
    rig.until(|rig| rig.externals.plugin_ui().flows.has_open());
    rig.key('f');
    let (message, _) = rig.answer();
    assert!(message.contains("flow:1"), "{message}");
    assert!(message.contains("then"), "{message}");
    assert!(message.contains("ui/flow/action"), "{message}");
    assert!(message.contains("action:fix"), "{message}");
}

// Why: a review the user accepts must change the file on disk and tell
// the plugin with `review/resolved`.
#[test]
fn an_accepted_review_is_applied_and_resolved() {
    let request = r#"{"jsonrpc":"2.0","id":7,"method":"review/propose","params":{"title":"Fix","changes":[{"path":"{root}/{file}","edits":[{"start":{"line":0,"col":0},"end":{"line":0,"col":3},"text":"ONE"}]}]}}"#;
    let mut rig = Rig::start(request, true);
    let file = rig.root.join(SOURCE_FILE);
    rig.until(|rig| rig.editor.tab_order().len() > 1);
    let message = rig.externals.plugin_ui_mut().take_announcement();
    assert_eq!(message.as_deref(), Some("Review ready in another tab: Fix"));
    let is_seen = |rig: &mut Rig, shown: &str| {
        let ui = rig.externals.plugin_ui_mut();
        ui.is_seen(Some(shown), &rig.editor)
    };
    assert!(!is_seen(&mut rig, "Review ready in another tab: Fix"));
    let opened = rig.editor.tab_order()[1];
    assert!(rig.editor.switch_tab(opened));
    assert!(is_seen(&mut rig, "Review ready in another tab: Fix"));
    assert!(!is_seen(&mut rig, "Another message"));
    let _ = rig.externals.flush_plugin_ui(&mut rig.editor);
    for command in [review_actions::ACCEPT_FILE, review_actions::FINISH] {
        let done = rig
            .externals
            .plugin_ui_mut()
            .review_command(command, "", &mut rig.editor);
        assert_eq!(done, ReviewCommand::Done(None), "{command}");
    }
    let (message, _rig) = rig.answer();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "ONE\ntwo\n");
    assert!(message.contains("review/resolved"), "{message}");
    assert!(message.contains("decision:accepted"), "{message}");
}

// Why: a review arrives when the agent finishes, not when the user asks, so
// it must not take the keys of what they are typing (decision 0047).
#[test]
fn a_proposed_review_does_not_take_the_keyboard() {
    let request = r#"{"jsonrpc":"2.0","id":7,"method":"review/propose","params":{"title":"Fix","changes":[{"path":"{root}/{file}","edits":[{"start":{"line":0,"col":0},"end":{"line":0,"col":3},"text":"ONE"}]}]}}"#;
    let mut rig = Rig::start(request, false);
    let (tab, buffer) = (rig.editor.active_tab_id(), rig.editor.active_buffer_id());
    rig.until(|rig| rig.editor.tab_order().len() > 1);
    assert_eq!(rig.editor.active_tab_id(), tab);
    assert_eq!(rig.editor.active_buffer_id(), buffer);
}

// Why: a review shows a project file, so proposing or updating one needs
// `project-read` too, and the refusal is the same whatever the request says
// (decision 0013).
#[test]
fn a_review_needs_project_read() {
    let edit = r#"{"start":{"line":0,"col":0},"end":{"line":0,"col":3},"text":"ONE"}"#;
    let mut answers = BTreeSet::new();
    for method in ["review/propose", "review/update"] {
        for (file, edits) in [("{file}", edit), ("{file}", ""), ("missing.rs", "")] {
            let request = format!(
                r#"{{"jsonrpc":"2.0","id":7,"method":"{method}","params":{{"review":1,"changes":[{{"path":"{{root}}/{file}","edits":[{edits}]}}]}}}}"#
            );
            let allow = [Capability::Ui, Capability::Review];
            let rig = Rig::start_allowing(&request, false, &allow);
            let buffers = rig.editor.buffer_ids().count();
            let (message, rig) = rig.answer();
            assert!(
                message.contains(&PERMISSION_DENIED.to_string()),
                "{message}"
            );
            assert!(message.contains("`project-read`"), "{message}");
            assert_eq!(rig.editor.buffer_ids().count(), buffers);
            answers.insert(message.replace(method, "method"));
        }
    }
    assert_eq!(answers.len(), 1, "{answers:?}");
}

// Why: `editor/open` must not open a file outside the project and the
// plugin's data directory.
#[test]
fn editor_open_refuses_a_file_outside_the_project() {
    let outside = std::env::temp_dir().canonicalize().unwrap();
    let request = format!(
        r#"{{"jsonrpc":"2.0","id":7,"method":"editor/open","params":{{"path":"{}"}}}}"#,
        Path::new(&outside).join("..").display()
    );
    let rig = Rig::start(&request, false);
    let buffers = rig.editor.buffer_ids().count();
    let (message, rig) = rig.answer();
    assert!(
        message.contains(&PERMISSION_DENIED.to_string()),
        "{message}"
    );
    assert_eq!(rig.editor.buffer_ids().count(), buffers);
}

/// A tour whose cards point at `lib.rs`: the first one when it `opens`, the
/// second one always.
fn tour(opens: bool) -> String {
    let target = r#""target":{"kind":"buffer","path":"{file}","line":1}"#;
    let first = if opens { target } else { r#""tags":[]"# };
    format!(
        r#"{{"jsonrpc":"2.0","id":7,"method":"ui/flow/open","params":{{"nodes":[{{"id":"a","title":"A","body":"","kind":"explain",{first}}},{{"id":"b","title":"B","body":"","kind":"explain",{target}}}],"edges":[{{"from":"a","to":"b"}}],"mode":"step"}}}}"#
    )
}

/// The file on screen and the message to the user after a plugin with
/// `allow` opened [`tour`] and, unless it `opens` at once, the user moved on.
fn file_of_tour(opens: bool, allow: &[Capability]) -> (Option<PathBuf>, Option<String>) {
    let (message, mut rig) = Rig::start_allowing(&tour(opens), false, allow).answer();
    assert!(message.contains("flow:1"), "the cards show: {message}");
    if !opens {
        assert_eq!(rig.editor.active_buffer().path(), None);
        rig.key('n');
    }
    let said = rig.externals.plugin_ui_mut().take_announcement();
    (rig.editor.active_buffer().path().cloned(), said)
}

// Why: a card opens files under the rules of `editor/open`, whether the
// plugin or the user moves to it (decision 0013).
#[test]
fn a_card_opens_a_file_with_the_permissions_of_editor_open() {
    for opens in [true, false] {
        let both = [Capability::Ui, Capability::ProjectRead];
        let (file, said) = file_of_tour(opens, &both);
        assert!(file.is_some_and(|f| f.ends_with(SOURCE_FILE)), "{opens}");
        assert_eq!(said, None);

        let (file, said) = file_of_tour(opens, &[Capability::Ui]);
        assert_eq!(file, None, "{opens}");
        let said = said.expect("the user is told why nothing opened");
        assert!(said.contains("Plugin ui") && said.contains("`project-read`"));
    }
}

#[path = "plugin_ui_save_tests.rs"]
mod save_tests;
