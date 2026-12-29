//! `browser/open` plugin UI tests: confirmation, Copy URL with OSC 52 fallback,
//! and status-line error surfacing.

use super::*;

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
            .try_present_confirm(&mut rig.editor, confirms, None)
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
    use crate::external_plugins::browser::tests::{FailingClipboard, Osc52MockFrontend};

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
