//! Keys of the docked tab input (decision 0022): editing as on the command
//! line, `<CR>` sends, `<C-j>` adds a line, `<Up>`/`<Down>` recall, `<Esc>`
//! goes to the transcript, and `i`, `a` or `<CR>` there come back.

use std::time::Instant;

use ruvi_core::editor::{EditorState, TabId};
use ruvi_core::text_input::TextInput;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, KeySequence};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{UiInputKeyParams, ViewKey, methods};

use super::docked::{Docked, DockedInput};
use super::host_ui::Notice;
use super::{invalid, to_value};

/// What a key does in a text box.
#[derive(Clone, Copy, Debug)]
pub(crate) enum InputKey {
    Submit,
    Leave,
    /// Cursor movement that never changes the text.
    Move(fn(&mut TextInput)),
    /// Edits or history recall that may change the text.
    Edit(fn(&mut TextInput)),
    Insert(char),
    /// Keys the box takes and ignores, so they never reach the window.
    Ignore,
}

pub(crate) fn input_key(key: KeyPress) -> InputKey {
    let m = key.modifiers;
    let plain = !m.ctrl && !m.alt;
    match key.code {
        KeyCode::Enter if plain && !m.shift => InputKey::Submit,
        KeyCode::Enter => InputKey::Insert('\n'),
        KeyCode::Esc => InputKey::Leave,
        KeyCode::Char('[' | 'c') if m == KeyModifiers::CTRL => InputKey::Leave,
        KeyCode::Char('j') if m == KeyModifiers::CTRL => InputKey::Insert('\n'),
        KeyCode::Char('h') if m == KeyModifiers::CTRL => InputKey::Edit(TextInput::backspace),
        KeyCode::Char('w') if m == KeyModifiers::CTRL => InputKey::Edit(TextInput::delete_word),
        KeyCode::Char('u') if m == KeyModifiers::CTRL => {
            InputKey::Edit(TextInput::delete_to_line_start)
        }
        KeyCode::Char('b') if m == KeyModifiers::CTRL => InputKey::Move(TextInput::home),
        KeyCode::Char('e') if m == KeyModifiers::CTRL => InputKey::Move(TextInput::end),
        KeyCode::Backspace => InputKey::Edit(TextInput::backspace),
        KeyCode::Delete => InputKey::Edit(TextInput::delete),
        KeyCode::Left => InputKey::Move(TextInput::left),
        KeyCode::Right => InputKey::Move(TextInput::right),
        KeyCode::Home => InputKey::Move(TextInput::home),
        KeyCode::End => InputKey::Move(TextInput::end),
        KeyCode::Up => InputKey::Edit(TextInput::older),
        KeyCode::Down => InputKey::Edit(TextInput::newer),
        KeyCode::Char(ch) if plain && !ch.is_control() => InputKey::Insert(ch),
        _ => InputKey::Ignore,
    }
}

/// Whether `key` deletes the character before the cursor.
fn is_backspace(key: KeyPress) -> bool {
    key.code == KeyCode::Backspace
        || (key.code == KeyCode::Char('h') && key.modifiers == KeyModifiers::CTRL)
}

/// Whether `key` in the transcript focuses the box again (`i`, `a`, `<CR>`).
fn refocuses(key: KeyPress) -> bool {
    key.modifiers.is_empty() && matches!(key.code, KeyCode::Char('i' | 'a') | KeyCode::Enter)
}

/// The one key `notation` names.
pub(super) fn single_key(notation: &str) -> Result<KeyPress, ResponseError> {
    match KeySequence::parse(notation) {
        Ok(KeySequence(presses)) if presses.len() == 1 => Ok(presses[0].normalized()),
        _ => Err(invalid(format!("`{notation}` is not a single key"))),
    }
}

/// The keys a plugin wants from its box, none of which the box itself uses.
pub(super) fn plugin_keys(keys: Vec<ViewKey>) -> Result<Vec<(KeyPress, ViewKey)>, ResponseError> {
    let parse = |key: ViewKey| {
        let press = single_key(&key.key)?;
        if matches!(input_key(press), InputKey::Ignore) {
            Ok((press, key))
        } else {
            Err(invalid(format!("the text box already uses `{}`", key.key)))
        }
    };
    keys.into_iter().map(parse).collect()
}

impl Docked {
    /// Whether `key` would send the message of the active tab's box.
    pub(crate) fn sends(&self, key: KeyPress, editor: &EditorState) -> bool {
        self.has_focus(editor.active_tab_id()) && matches!(input_key(key), InputKey::Submit)
    }

    /// Feeds `key` to the input of the active tab. A focused box takes every
    /// key; otherwise `i`, `a` or `<CR>` in the tab's transcript, in Normal
    /// mode with no keys pending (`normal`), focus it. Sending takes the
    /// chat blocks in `marked` with it. Returns whether the key was taken.
    pub(crate) fn key(
        &mut self,
        key: KeyPress,
        editor: &mut EditorState,
        normal: bool,
        marked: &mut Vec<u64>,
    ) -> bool {
        let tab = editor.active_tab_id();
        let in_transcript = self.is_transcript_of(tab, editor.active_buffer_id());
        let Some(input) = self.inputs.get_mut(&tab) else {
            return false;
        };
        if !input.focused {
            let take = normal && in_transcript && refocuses(key);
            input.focused |= take;
            return take;
        }
        if self.is_paste_key(key) {
            self.paste_image(editor);
            return true;
        }
        let Some(input) = self.inputs.get_mut(&tab) else {
            return false;
        };
        let mut text_changed = false;
        match input_key(key) {
            InputKey::Submit => self.submit(tab, marked),
            InputKey::Leave => input.focused = false,
            InputKey::Move(move_cursor) => move_cursor(&mut input.text),
            InputKey::Edit(edit) => {
                let before = input.text.text().to_owned();
                if is_backspace(key) {
                    input.backspace(Instant::now());
                } else {
                    edit(&mut input.text);
                }
                text_changed = input.text.text() != before;
            }
            InputKey::Insert(ch) => {
                input.text.insert(ch.encode_utf8(&mut [0; 4]));
                text_changed = true;
            }
            InputKey::Ignore => {
                let key = key.normalized();
                if let Some((_, wanted)) = input.keys.iter().find(|(k, _)| *k == key) {
                    self.outgoing.push(Notice {
                        plugin: input.plugin.clone(),
                        method: methods::UI_INPUT_KEY,
                        params: to_value(&UiInputKeyParams {
                            input: input.id,
                            action: wanted.action.clone(),
                        }),
                    });
                }
            }
        }
        if text_changed {
            self.refresh_tab_images(tab);
        }
        let _ = self.sync_rows(editor);
        true
    }

    /// Whether `key` pastes an image.
    fn is_paste_key(&self, key: KeyPress) -> bool {
        single_key(&self.image_options.paste_key).is_ok_and(|wanted| wanted == key.normalized())
    }

    /// Puts the copied image in the focused box of the active tab, or says
    /// why not. A box that takes no images ignores the key.
    fn paste_image(&mut self, editor: &mut EditorState) {
        let tab = editor.active_tab_id();
        let Some(input) = self.inputs.get_mut(&tab) else {
            return;
        };
        let Some(images) = input.images.as_mut() else {
            return;
        };
        if images.is_full() {
            self.notice = Some(format!(
                "WARN image: at most {} images per message",
                crate::images::attach::MAX_IMAGES
            ));
            return;
        }
        let options = &self.image_options;
        match self.pasted.save(&options.paste, options.max_bytes) {
            Ok(path) => {
                input.text.insert(&images.add_pasted(path));
                refresh_input_images(input, options.max_bytes);
            }
            Err(problem) => self.notice = Some(format!("WARN image: {problem}")),
        }
        let _ = self.sync_rows(editor);
    }

    /// Looks again at the images carried by the single box of `tab`.
    pub(super) fn refresh_tab_images(&mut self, tab: TabId) {
        let max = self.image_options.max_bytes;
        if let Some(input) = self.inputs.get_mut(&tab) {
            refresh_input_images(input, max);
        }
    }

    /// Pastes `text` into the focused input of the active tab. Returns
    /// whether it took the paste.
    pub(crate) fn paste(&mut self, text: &str, editor: &mut EditorState) -> bool {
        let tab = editor.active_tab_id();
        let Some(input) = self.inputs.get_mut(&tab) else {
            return false;
        };
        if !input.focused {
            return false;
        }
        let before_len = input.text.text().len();
        input.text.insert(text);
        if input.text.text().len() != before_len {
            self.refresh_tab_images(tab);
        }
        let _ = self.sync_rows(editor);
        true
    }
}

/// Looks again at the images carried by one docked input.
pub(super) fn refresh_input_images(input: &mut DockedInput, max_bytes: u64) {
    let Some(images) = input.images.as_mut() else {
        return;
    };
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    images.refresh(input.text.text(), home.as_deref(), max_bytes);
}

#[cfg(test)]
#[path = "docked_keys_tests.rs"]
mod tests;
