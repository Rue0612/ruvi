//! `browser/open` from the plugin's call to the user's answer.

use ruvi_core::editor::{Clipboard, MemoryClipboard};

use super::*;
use crate::app::copy::Copier;
use crate::app::copy::tests::NoClipboard;

/// What the plugin gets when it asks for a page and the user gives `inputs`.
/// The browser is a program that writes its address to a file.
fn ask_for_a_page(url: &str, inputs: &[DialogInput]) -> (String, Rig) {
    let (message, rig, _) = ask_with(url, inputs, Box::new(MemoryClipboard::new()), None);
    (message, rig)
}

/// The same with this `clipboard` and maybe another `browser`. Also gives what
/// the terminal is asked to copy.
fn ask_with(
    url: &str,
    inputs: &[DialogInput],
    clipboard: Box<dyn Clipboard>,
    browser: Option<&str>,
) -> (String, Rig, Option<String>) {
    let request =
        format!(r#"{{"jsonrpc":"2.0","id":7,"method":"browser/open","params":{{"url":"{url}"}}}}"#);
    let mut rig = Rig::start_allowing(&request, false, &[Capability::OpenLinks]);
    rig.externals.plugin_ui_mut().browser = ["sh", "-c", "printf %s \"$1\" > \"$0\""]
        .map(str::to_owned)
        .into_iter()
        .chain([
            rig.root.join("opened").display().to_string(),
            "{url}".into(),
        ])
        .collect();
    if let Some(browser) = browser {
        rig.externals.plugin_ui_mut().browser = vec![browser.to_owned()];
    }
    rig.until(|rig| rig.externals.plugin_ui().confirms.pending_len() == 1);
    let mut services = RuntimeServices::bare(crate::PluginHost::new());
    services.copier = Copier::new(clipboard);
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
            .try_present_confirm(&mut rig.editor, confirms, None)
    );
    for input in inputs {
        draw_for_test(&mut rig.editor);
        crate::app::dialog::feed(
            *input,
            &mut rig.editor,
            &mut rig.modal,
            &mut RuviConfig::default(),
            &mut services,
        );
    }
    rig.externals = services.externals.unwrap();
    let for_terminal = services.copier.take_for_terminal();
    let (message, rig) = rig.answer();
    (message, rig, for_terminal)
}

// Why: a plugin that can't start programs reaches the browser only through
// a yes from the user, who read the address (decision 0056).
#[test]
fn a_page_opens_only_when_the_user_says_yes() {
    const URL: &str = "https://example.com/a?b=c&d=$HOME";
    let (message, rig) = ask_for_a_page(URL, &[DialogInput::Confirm]);
    assert!(message.contains("opened:false"), "{message}");
    assert!(!rig.root.join("opened").exists());

    let (message, mut rig) = ask_for_a_page(
        URL,
        &[DialogInput::Prev, DialogInput::Prev, DialogInput::Confirm],
    );
    assert!(message.contains("opened:true"), "{message}");
    let opened = rig.root.join("opened");
    rig.until(|_| std::fs::read_to_string(&opened).is_ok_and(|text| text == URL));
}

const TO_COPY: [DialogInput; 2] = [DialogInput::Prev, DialogInput::Confirm];

// Why: the plugin learns no more from a copy than from a no.
#[test]
fn a_copied_address_opens_nothing() {
    const URL: &str = "https://example.com/oauth?code=123";
    let clipboard = Box::new(MemoryClipboard::new());
    let (message, rig, for_terminal) = ask_with(URL, &TO_COPY, clipboard, None);
    assert!(message.contains("opened:false"), "{message}");
    assert!(!rig.root.join("opened").exists());
    assert_eq!(for_terminal, None);
    let told = rig.modal.status_message().unwrap();
    assert!(told.starts_with("Copied "), "{told}");
}

// Why: the terminal doesn't answer, so nothing may say that it copied.
#[test]
fn without_a_clipboard_the_terminal_is_asked_for_the_address() {
    const URL: &str = "https://example.com/sign-in";
    let (message, rig, for_terminal) = ask_with(URL, &TO_COPY, Box::new(NoClipboard), None);
    assert!(message.contains("opened:false"), "{message}");
    assert_eq!(for_terminal.as_deref(), Some(URL));
    let told = rig.modal.status_message().unwrap();
    assert!(!told.contains("Copied"), "{told}");
}

#[test]
fn a_browser_that_does_not_start_is_told_to_both() {
    const MISSING: &str = "/no/such/browser";
    let yes = [DialogInput::Prev, DialogInput::Prev, DialogInput::Confirm];
    let clipboard = Box::new(MemoryClipboard::new());
    let (message, rig, _) = ask_with("https://example.com", &yes, clipboard, Some(MISSING));
    assert!(message.contains(MISSING), "{message}");
    assert!(rig.modal.status_message().unwrap().contains(MISSING));
    assert!(rig.modal.message_is_error());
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
