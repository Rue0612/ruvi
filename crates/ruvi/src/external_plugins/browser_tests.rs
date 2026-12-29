//! Which addresses `browser/open` accepts, and what the user reads.

use std::time::Duration;

use ruvi_core::editor::{Clipboard, ClipboardError, EditorState};
use ruvi_core::registers::RegisterName;
use ruvi_tui::ui::{CellGrid, Frontend, InputEvent, UiError};
use serde_json::json;

use super::*;
use crate::external_plugins::confirm::validate_confirm;

pub(in crate::external_plugins) struct FailingClipboard(pub(in crate::external_plugins) bool);

impl Clipboard for FailingClipboard {
    fn get_text(&mut self) -> Result<String, ClipboardError> {
        Err(ClipboardError::Unavailable("headless".to_owned()))
    }

    fn set_text(&mut self, _text: &str) -> Result<(), ClipboardError> {
        if self.0 {
            Err(ClipboardError::Unavailable("no display".to_owned()))
        } else {
            Err(ClipboardError::Failed("xclip failed".to_owned()))
        }
    }
}

pub(in crate::external_plugins) struct Osc52MockFrontend {
    pub(in crate::external_plugins) captured: Vec<String>,
    pub(in crate::external_plugins) fail: bool,
}

impl Frontend for Osc52MockFrontend {
    fn size(&self) -> Result<(u16, u16), UiError> {
        Ok((80, 24))
    }

    fn poll_event(&mut self, _timeout: Duration) -> Result<Option<InputEvent>, UiError> {
        Ok(None)
    }

    fn render(&mut self, _grid: &CellGrid) -> Result<(), UiError> {
        Ok(())
    }

    fn invalidate_all(&mut self) {}

    fn copy(&mut self, _text: &str) -> Result<(), UiError> {
        Ok(())
    }

    fn suspend_prepare(&mut self) -> Result<(), UiError> {
        Ok(())
    }

    fn resume_rearm(&mut self) -> Result<(), UiError> {
        Ok(())
    }

    fn write_osc52(&mut self, text: &str) -> Result<(), UiError> {
        if self.fail {
            return Err(UiError::Other("osc52 blocked".to_owned()));
        }
        self.captured.push(ruvi_tui::tui::encode_osc52(text));
        Ok(())
    }
}

#[test]
fn the_question_names_the_site_shows_the_address_and_offers_three_choices() {
    let url = "https://claude.com/oauth?code=true&redirect_uri=http%3A%2F%2Flocalhost%3A1%2F";
    let q = question(json!({ "url": url })).unwrap();
    assert_eq!(q.message, format!("Site: claude.com\n{url}"));
    assert_eq!(q.cancel_id.as_deref(), Some(CANCEL));
    assert_eq!(q.default_id, None);
    assert_eq!(q.approve_id.as_deref(), Some(OPEN));

    let ids: Vec<&str> = q.choices.iter().map(|c| c.id.as_str()).collect();
    let labels: Vec<&str> = q.choices.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(ids, vec![OPEN, CANCEL, COPY]);
    assert_eq!(labels, vec!["Open", "Don't open", "Copy URL"]);

    // Safety rule (decision 0056): "Don't open" is selected first.
    let validated = validate_confirm("demo", &q).unwrap();
    assert_eq!(validated.snapshot().selected, 1);
}

#[test]
fn open_failure_returns_rpc_error_and_warn_status_message() {
    let url = "https://example.com/login";
    let mut editor = EditorState::new();
    let missing = vec![
        "ruvi-missing-browser-binary-xyz".to_owned(),
        "{url}".to_owned(),
    ];
    let (res, status) = resolve_answer(
        Some(OPEN),
        &json!({ "url": url }),
        &missing,
        &mut editor,
        None,
    );
    let err = res.expect_err("missing binary must fail");
    assert_eq!(err.code, error_codes::REQUEST_FAILED);
    assert!(err.message.contains("ruvi-missing-browser-binary-xyz"));

    let status = status.expect("must return user-facing WARN message");
    assert!(status.starts_with("WARN "), "{status}");
    assert!(
        status.contains("ruvi-missing-browser-binary-xyz"),
        "{status}"
    );
    assert!(status.contains("config.toml"), "{status}");
}

#[test]
fn copy_url_uses_os_clipboard_and_returns_opened_false() {
    let url = "https://example.com/auth?token=abc";
    let mut editor = EditorState::new();
    let mut frontend = Osc52MockFrontend {
        captured: Vec::new(),
        fail: false,
    };
    let (res, status) = resolve_answer(
        Some(COPY),
        &json!({ "url": url }),
        &[],
        &mut editor,
        Some(&mut frontend),
    );
    let result: BrowserOpenResult = serde_json::from_value(res.unwrap()).unwrap();
    assert_eq!(result, BrowserOpenResult { opened: false });
    assert_eq!(editor.clipboard_mut().get_text().unwrap(), url);
    assert!(
        frontend.captured.is_empty(),
        "OSC 52 not needed when OS clipboard works"
    );
    assert_eq!(status.as_deref(), Some("Copied URL to clipboard"));
}

#[test]
fn copy_url_falls_back_to_osc52_on_unavailable_or_failed_clipboard() {
    let url = "https://claude.ai/login?next=1";
    for unavailable in [true, false] {
        let mut editor = EditorState::new();
        editor.set_clipboard(Box::new(FailingClipboard(unavailable)));
        let mut frontend = Osc52MockFrontend {
            captured: Vec::new(),
            fail: false,
        };
        let (res, status) = resolve_answer(
            Some(COPY),
            &json!({ "url": url }),
            &[],
            &mut editor,
            Some(&mut frontend),
        );
        let result: BrowserOpenResult = serde_json::from_value(res.unwrap()).unwrap();
        assert_eq!(result, BrowserOpenResult { opened: false });
        assert_eq!(frontend.captured, vec![ruvi_tui::tui::encode_osc52(url)]);
        assert_eq!(status.as_deref(), Some("Copied URL to clipboard (OSC 52)"));
    }
}

#[test]
fn copy_url_falls_back_to_unnamed_register_when_osc52_fails() {
    let url = "https://example.com/sign-in";
    let mut editor = EditorState::new();
    editor.set_clipboard(Box::new(FailingClipboard(true)));
    let mut frontend = Osc52MockFrontend {
        captured: Vec::new(),
        fail: true,
    };
    let (res, status) = resolve_answer(
        Some(COPY),
        &json!({ "url": url }),
        &[],
        &mut editor,
        Some(&mut frontend),
    );
    let result: BrowserOpenResult = serde_json::from_value(res.unwrap()).unwrap();
    assert_eq!(result, BrowserOpenResult { opened: false });

    let unnamed = editor
        .registers()
        .get(RegisterName::Unnamed)
        .expect("URL stored in unnamed register");
    assert_eq!(unnamed.text, url);

    let status = status.expect("must warn user");
    assert!(status.starts_with("WARN "), "{status}");
    assert!(status.contains("config.toml"), "{status}");
}

#[test]
fn cancel_returns_opened_false_without_status_message() {
    let mut editor = EditorState::new();
    let (res, status) = resolve_answer(
        Some(CANCEL),
        &json!({ "url": "https://example.com" }),
        &[],
        &mut editor,
        None,
    );
    let result: BrowserOpenResult = serde_json::from_value(res.unwrap()).unwrap();
    assert_eq!(result, BrowserOpenResult { opened: false });
    assert_eq!(status, None);
}

#[test]
fn only_a_plain_https_address_passes() {
    for url in [
        "https://claude.ai",
        "https://a-b.example.com/x?y=z#w",
        "https://example.com?next=https://other.com/@a",
    ] {
        assert!(host_of(url).is_ok(), "{url}");
    }
    let long = format!("https://example.com/{}", "a".repeat(MAX_URL_CHARS));
    for url in [
        "",
        "http://example.com",
        "file:///etc/passwd",
        "HTTPS://example.com",
        "--version",
        "https://",
        "https:///x",
        "https://localhost/x",
        "https://claude.ai@evil.com/",
        "https://claude.ai:443@evil.com/",
        "https://example.com:8080/",
        "https://[::1]/",
        "https://example..com/",
        "https://ex\u{430}mple.com/",
        "https://example.com/\u{202E}x",
        "https://example.com\\@evil.com/",
        "https://example.com/a b",
        "https://example.com/\nx",
        "https://example.com/$(x)`y`",
        &long,
    ] {
        assert!(host_of(url).is_err(), "{url}");
    }
}
