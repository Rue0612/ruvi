//! `gx` from the key to the browser, which here is a program that writes its
//! address to a file.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ruvi_core::editor::MemoryClipboard;
use ruvi_core::overlays::DialogInput;
use ruvi_modal::ExCommand;

use super::*;
use crate::app::actions::execute_single_action;
use crate::app::copy::Copier;
use crate::app::copy::tests::NoClipboard;
use crate::app::dialog::{draw_for_test, feed};

const URL: &str = "https://example.com/a?b=c&d=$HOME";
const BROWSER_WAIT: Duration = Duration::from_secs(5);

struct Rig {
    editor: EditorState,
    modal: ModalEngine,
    config: RuviConfig,
    services: RuntimeServices,
    folder: tempfile::TempDir,
}

impl Rig {
    /// `gx` typed on `text`.
    fn new(text: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let opened = folder.path().join("opened").display().to_string();
        let browser = ["sh", "-c", "printf %s \"$1\" > \"$0\"", &opened, "{url}"]
            .map(str::to_owned)
            .to_vec();
        let config = RuviConfig {
            browser,
            ..RuviConfig::default()
        };
        let mut editor = EditorState::new();
        editor.open_text(text, None);
        let mut rig = Self {
            editor,
            modal: ModalEngine::new(),
            config,
            services: RuntimeServices::bare(PluginHost::new()),
            folder,
        };
        execute_single_action(
            Action::RunEx(ExCommand::OpenPage),
            &mut rig.editor,
            &mut rig.modal,
            &rig.config,
            &mut CellGrid::new(100, 30),
            None,
            &mut rig.services,
        )
        .unwrap();
        rig
    }

    fn answer(&mut self, input: DialogInput) {
        draw_for_test(&mut self.editor);
        let (config, services) = (&mut self.config, &mut self.services);
        feed(input, &mut self.editor, &mut self.modal, config, services);
    }

    fn opened(&self) -> PathBuf {
        self.folder.path().join("opened")
    }
}

#[test]
fn the_page_opens_once_the_user_says_yes() {
    let mut rig = Rig::new(&format!("see [this]({URL}).\n"));
    let question = rig.editor.dialog().expect("a question");
    assert_eq!(question.body, ["Site: example.com", URL]);
    assert!(!rig.opened().exists(), "opened without asking");

    rig.answer(DialogInput::Confirm);
    assert!(rig.editor.dialog().is_none());
    let deadline = Instant::now() + BROWSER_WAIT;
    while std::fs::read_to_string(rig.opened()).is_ok_and(|text| text != URL)
        || !rig.opened().exists()
    {
        assert!(Instant::now() < deadline, "the browser never started");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_no_opens_nothing() {
    for no in [
        &[DialogInput::Cancel][..],
        &[DialogInput::Prev, DialogInput::Confirm],
    ] {
        let mut rig = Rig::new(URL);
        // A browser that starts fails, and would say so.
        rig.config.browser = vec!["/no/such/browser".to_owned()];
        for &input in no {
            rig.answer(input);
        }
        assert!(rig.editor.dialog().is_none());
        assert_eq!(rig.modal.status_message().unwrap_or_default(), "");
    }
}

#[test]
fn the_address_can_be_copied_instead() {
    let copy = |copier| {
        let mut rig = Rig::new(URL);
        rig.services.copier = copier;
        rig.answer(DialogInput::Next);
        rig.answer(DialogInput::Confirm);
        assert!(rig.editor.dialog().is_none());
        assert!(!rig.opened().exists());
        let told = rig.modal.status_message().unwrap().to_owned();
        (told, rig.services.copier.take_for_terminal())
    };
    let (told, for_terminal) = copy(Copier::new(Box::new(MemoryClipboard::new())));
    assert!(told.starts_with("Copied "), "{told}");
    assert_eq!(for_terminal, None);

    // The terminal doesn't answer, so nothing says that it copied.
    let (told, for_terminal) = copy(Copier::new(Box::new(NoClipboard)));
    assert!(!told.contains("Copied"), "{told}");
    assert_eq!(for_terminal.as_deref(), Some(URL));
}

#[test]
fn a_browser_that_does_not_start_is_told() {
    let mut rig = Rig::new(URL);
    rig.config.browser = vec!["/no/such/browser".to_owned()];
    rig.answer(DialogInput::Confirm);
    let told = rig.modal.status_message().unwrap();
    assert!(told.contains("/no/such/browser"), "{told}");
}

/// The text of a file is anyone's: an address that hides its site, or isn't
/// a web page, never gets to the question.
#[test]
fn an_address_that_does_not_name_its_site_is_refused() {
    for url in [
        "http://example.com",
        "https://claude.ai@evil.com/",
        "https://example.com:8080/",
        "https://localhost/x",
        "https://ex\u{430}mple.com/",
    ] {
        let rig = Rig::new(url);
        assert!(rig.editor.dialog().is_none(), "{url}");
        let told = rig.modal.status_message().unwrap_or_default();
        assert!(told.contains(url), "{told}");
        assert!(rig.modal.message_is_error());
    }
}
