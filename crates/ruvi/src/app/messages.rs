//! Keys on the box of a long status message
//! (`:help hit-enter`, `:help more-prompt`). The layout and paging live in
//! [`ruvi_core::message_pager`]; this maps keys to them, like Vim.

use ruvi_core::message_pager::{MessagePrompt, PagerScroll};
use ruvi_modal::KeyCode;
use ruvi_tui::ui::message_layout;

use crate::*;

/// What a key does on a message prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptKey {
    /// Scroll the more prompt's page.
    Scroll(PagerScroll),
    /// Close the message; the key is used up.
    Dismiss,
    /// Close the message, then run the key as a command (`:` starts a command
    /// line, `j` moves down, ...).
    DismissAndRun,
    /// Nothing happens (an unknown key on the more prompt).
    Ignore,
}

/// What a key did to the message prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PromptOutcome {
    /// No prompt is shown: the key goes on to the editor.
    NoPrompt,
    /// The prompt used the key up (it scrolled, or closed the message).
    Took,
    /// The prompt closed the message; the key goes on to the editor.
    Closed,
}

/// Feeds `key` to the prompt under the status message on a (cols, rows) screen.
pub(crate) fn key(
    key: KeyPress,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    (cols, rows): (u16, u16),
) -> PromptOutcome {
    if modal.cmdline_snapshot().is_some()
        || editor.confirm_prompt().is_some()
        || editor.replace_question().is_some()
    {
        return PromptOutcome::NoPrompt;
    }
    let Some(message) = modal
        .status_message_display()
        .map(std::borrow::Cow::into_owned)
    else {
        return PromptOutcome::NoPrompt;
    };
    let layout = message_layout(&message, cols);
    let screen_rows = usize::from(rows);
    let top = editor.message_pager().top_for(&message);
    let action = match layout.view(top, screen_rows).prompt {
        MessagePrompt::None => return PromptOutcome::NoPrompt,
        // A first `<leader>` starts a shortcut: were it used up, the letters
        // after it would edit the file. After paging it only closes.
        MessagePrompt::HitEnter if top == 0 && key == modal.registry().leaders().leader => {
            PromptKey::DismissAndRun
        }
        MessagePrompt::HitEnter => hit_enter_key(key),
        MessagePrompt::More => more_key(key),
    };
    match action {
        PromptKey::Scroll(step) => {
            editor
                .message_pager_mut()
                .scroll(&message, &layout, screen_rows, step);
            PromptOutcome::Took
        }
        PromptKey::Dismiss | PromptKey::DismissAndRun => {
            modal.set_status_message(None);
            editor.message_pager_mut().reset();
            if action == PromptKey::Dismiss {
                PromptOutcome::Took
            } else {
                PromptOutcome::Closed
            }
        }
        PromptKey::Ignore => PromptOutcome::Took,
    }
}

/// `<CR>`, `<Space>`, `<Esc>` and `<C-c>` close the message; any other key
/// closes it and runs as a command. [`key`] runs `<leader>` too.
fn hit_enter_key(key: KeyPress) -> PromptKey {
    let mods = key.modifiers;
    match key.code {
        KeyCode::Enter | KeyCode::Esc => PromptKey::Dismiss,
        KeyCode::Char(' ') if mods.is_empty() => PromptKey::Dismiss,
        KeyCode::Char('c') if mods.ctrl => PromptKey::Dismiss,
        _ => PromptKey::DismissAndRun,
    }
}

/// The more prompt's keys (`:help more-prompt`).
fn more_key(key: KeyPress) -> PromptKey {
    let mods = key.modifiers;
    if mods.ctrl || mods.alt {
        return match key.code {
            KeyCode::Char('c') if mods.ctrl => PromptKey::Dismiss,
            KeyCode::Char('f') if mods.ctrl => PromptKey::Scroll(PagerScroll::PageDown),
            KeyCode::Char('b') if mods.ctrl => PromptKey::Scroll(PagerScroll::PageUp),
            _ => PromptKey::Ignore,
        };
    }
    PromptKey::Scroll(match key.code {
        KeyCode::Char(' ' | 'f') | KeyCode::PageDown => PagerScroll::PageDown,
        KeyCode::Char('b') | KeyCode::PageUp => PagerScroll::PageUp,
        KeyCode::Char('j') | KeyCode::Enter | KeyCode::Down => PagerScroll::LineDown,
        KeyCode::Char('k') | KeyCode::Up => PagerScroll::LineUp,
        KeyCode::Char('d') => PagerScroll::HalfPageDown,
        KeyCode::Char('u') => PagerScroll::HalfPageUp,
        KeyCode::Char('g') => PagerScroll::Top,
        KeyCode::Char('G') => PagerScroll::Bottom,
        KeyCode::Char('q') | KeyCode::Esc => return PromptKey::Dismiss,
        KeyCode::Char(':') => return PromptKey::DismissAndRun,
        _ => return PromptKey::Ignore,
    })
}

/// Resolved startup configuration, theme, trust store, and any load notices.
pub(crate) struct StartupEnv {
    pub(crate) xdg_paths: Option<XdgPaths>,
    pub(crate) config: RuviConfig,
    pub(crate) ui_theme: UiTheme,
    pub(crate) trusted_roots: TrustedRoots,
    pub(crate) config_problems: Vec<String>,
    pub(crate) theme_warning: Option<String>,
}

/// Resolves XDG paths, logging, config, theme, and trusted roots at startup.
pub(crate) fn load_startup_env() -> StartupEnv {
    if let Ok(paths) = XdgPaths::resolve() {
        let _ = init_logging(&paths);
        let (config, config_problems) = RuviConfig::load_reporting_all(&paths);
        let (ui_theme, theme_warning) = load_theme_or_default(
            &config.theme,
            &paths.themes_dir(),
            config.transparent_background,
        );
        let trusted_roots = TrustedRoots::load_or_default(&paths);
        StartupEnv {
            xdg_paths: Some(paths),
            config,
            ui_theme,
            trusted_roots,
            config_problems,
            theme_warning,
        }
    } else {
        let config = RuviConfig::default();
        let ui_theme = builtin_theme_or_default(&config.theme, config.transparent_background);
        StartupEnv {
            xdg_paths: None,
            config,
            ui_theme,
            trusted_roots: TrustedRoots::default(),
            config_problems: Vec::new(),
            theme_warning: None,
        }
    }
}

/// Records startup errors and warnings individually with explicit severity so
/// every notice enters `:messages` and the highest-severity notice stays visible.
pub(crate) fn record_startup_notices(
    modal: &mut ModalEngine,
    config_problems: Vec<String>,
    theme_warning: Option<String>,
    open_errors: Vec<String>,
    guard_warning: Option<String>,
) {
    for msg in config_problems {
        let severity = if msg.contains("migrated to config_version") {
            ruvi_modal::MessageSeverity::Info
        } else {
            ruvi_modal::MessageSeverity::Error
        };
        modal.push_status_message(msg, severity);
    }
    for err in open_errors {
        modal.push_status_message(err, ruvi_modal::MessageSeverity::Error);
    }
    for warn in theme_warning.into_iter().chain(guard_warning) {
        modal.push_status_message(warn, ruvi_modal::MessageSeverity::Warn);
    }
}

#[cfg(test)]
#[path = "messages_tests.rs"]
mod tests;
