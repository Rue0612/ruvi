//! Turning terminal input into [`AppEvent`]s: key mapping and burst
//! coalescing.

use crate::*;

/// Converts a [`ruvi_tui::ui::InputEvent`] into an [`AppEvent`].
#[must_use]
pub fn input_to_app_event(ev: InputEvent) -> AppEvent {
    match ev {
        InputEvent::Resize { cols, rows } => AppEvent::Resize { cols, rows },
        other => AppEvent::Input(other),
    }
}

/// Coalesces a burst of [`AppEvent`]s, folding consecutive `Resize` events into the
/// latest dimensions and preserving `Input` ordering.
pub fn coalesce_events(raw: &[AppEvent], out: &mut Vec<AppEvent>) {
    out.clear();
    for ev in raw {
        match ev {
            AppEvent::Resize { cols, rows } => {
                if let Some(AppEvent::Resize {
                    cols: prev_c,
                    rows: prev_r,
                }) = out.last_mut()
                {
                    *prev_c = *cols;
                    *prev_r = *rows;
                } else {
                    out.push(AppEvent::Resize {
                        cols: *cols,
                        rows: *rows,
                    });
                }
            }
            AppEvent::Redraw => {
                if !matches!(out.last(), Some(AppEvent::Redraw)) {
                    out.push(AppEvent::Redraw);
                }
            }
            AppEvent::WatcherWake => {
                if !matches!(out.last(), Some(AppEvent::WatcherWake)) {
                    out.push(AppEvent::WatcherWake);
                }
            }
            AppEvent::Tick => {
                if !matches!(out.last(), Some(AppEvent::Tick)) {
                    out.push(AppEvent::Tick);
                }
            }
            AppEvent::GrammarsChanged => {
                if !out.contains(&AppEvent::GrammarsChanged) {
                    out.push(AppEvent::GrammarsChanged);
                }
            }
            AppEvent::ServersChanged => {
                if !out.contains(&AppEvent::ServersChanged) {
                    out.push(AppEvent::ServersChanged);
                }
            }
            AppEvent::Input(_)
            | AppEvent::End
            | AppEvent::StatusMessage(_)
            | AppEvent::ReviewSent(_)
            | AppEvent::ReviewManifestsScanned(_)
            | AppEvent::PullRequest(_)
            | AppEvent::PluginsInstalled(_)
            | AppEvent::Progress(_)
            | AppEvent::ProgramFinished { .. } => {
                out.push(ev.clone());
            }
        }
    }
}

/// Translates a terminal [`ruvi_tui::ui::KeyEvent`] into a modal [`KeyPress`].
///
/// Key-release transitions, `SUPER`/`HYPER`-modified keys, and non-editing hardware
/// lock/media keys return `None`.
#[must_use]
pub fn map_ui_key_event(ev: UiKeyEvent) -> Option<KeyPress> {
    if ev.kind == KeyEventKind::Release {
        return None;
    }

    if ev.modifiers.contains(UiKeyModifiers::SUPER) || ev.modifiers.contains(UiKeyModifiers::HYPER)
    {
        return None;
    }

    let mut shift = ev.modifiers.contains(UiKeyModifiers::SHIFT);
    let ctrl = ev.modifiers.contains(UiKeyModifiers::CONTROL);
    let alt =
        ev.modifiers.contains(UiKeyModifiers::ALT) || ev.modifiers.contains(UiKeyModifiers::META);

    let code = match ev.code {
        UiKeyCode::Char(c) => {
            if ctrl && !shift && c.is_ascii_uppercase() {
                // Kitty `REPORT_ALTERNATE_KEYS` emits `CSI 97:65;6u` as `Char('A') + CONTROL`
                // with `SHIFT` cleared by `termina`; promote back to `<C-S-a>`.
                shift = true;
                ModalKeyCode::Char(c.to_ascii_lowercase())
            } else {
                ModalKeyCode::Char(c)
            }
        }
        UiKeyCode::Enter => ModalKeyCode::Enter,
        UiKeyCode::Esc => ModalKeyCode::Esc,
        UiKeyCode::Backspace => ModalKeyCode::Backspace,
        UiKeyCode::Tab => ModalKeyCode::Tab,
        UiKeyCode::BackTab => ModalKeyCode::BackTab,
        UiKeyCode::Left => ModalKeyCode::Left,
        UiKeyCode::Down => ModalKeyCode::Down,
        UiKeyCode::Up => ModalKeyCode::Up,
        UiKeyCode::Right => ModalKeyCode::Right,
        UiKeyCode::Home => ModalKeyCode::Home,
        UiKeyCode::End => ModalKeyCode::End,
        UiKeyCode::PageUp => ModalKeyCode::PageUp,
        UiKeyCode::PageDown => ModalKeyCode::PageDown,
        UiKeyCode::Delete => ModalKeyCode::Delete,
        UiKeyCode::Insert => ModalKeyCode::Insert,
        UiKeyCode::F(n) if (1..=24).contains(&n) => ModalKeyCode::F(n),
        UiKeyCode::Null => {
            return Some(KeyPress::new(
                ModalKeyCode::Char(' '),
                ModalKeyModifiers::CTRL,
            ));
        }
        UiKeyCode::F(_)
        | UiKeyCode::CapsLock
        | UiKeyCode::ScrollLock
        | UiKeyCode::NumLock
        | UiKeyCode::PrintScreen
        | UiKeyCode::Pause
        | UiKeyCode::Menu
        | UiKeyCode::KeypadBegin => return None,
    };

    let modifiers = ModalKeyModifiers::new(shift, ctrl, alt);
    Some(KeyPress::new(code, modifiers).normalized())
}

pub(crate) fn build_scope_context(editor: &EditorState) -> ScopeContext {
    let mut ctx = ScopeContext::new(editor.active_buffer_id());
    if let Some(ft) = editor.active_buffer().filetype() {
        ctx = ctx.with_filetype(ft);
    }
    if let Some(layer) = editor.active_key_layer() {
        ctx = ctx.with_layer(layer);
    }
    ctx
}
