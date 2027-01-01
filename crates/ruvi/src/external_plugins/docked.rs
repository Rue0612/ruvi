//! Docked tab inputs and plugin transcript buffers (decision 0022).
//!
//! `tab/open { transcript: true }` turns the new tab's buffer into a scratch
//! buffer the plugin owns: it may stream into it with only `ui`, nobody else
//! may, and the buffer goes when the tab closes. `ui/input/open` docks a
//! [`TextInput`] at the bottom of a tab the plugin opened; its keys are in
//! `docked_keys.rs`, its drawing in `ruvi_tui::ui::docked_input`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

use ruvi_core::editor::{BufferId, EditorState, TabId};
use ruvi_core::layout::Rect;
use ruvi_core::plugin_api::Capability;
use ruvi_core::tab_context::TabContextMap;
use ruvi_core::text_input::TextInput;
use ruvi_modal::KeyPress;
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{
    BufferRef, InputRef, PERMISSION_DENIED, Span, UiInputOpenParams, UiInputOpenResult,
    UiInputRefParams, UiInputRestoreParams, UiInputStatusParams, UiInputSubmitParams, ViewKey,
    methods,
};
use ruvi_tui::ui::docked_input::{DockedInputView, docked_input_rows};
use ruvi_tui::ui::sanitize_text;

use super::docked_keys::{plugin_keys, refresh_input_images};
use super::docked_subject::Subject;
use super::editor::check_not_draft;
use super::host_ui::Notice;
use super::roots::Root;
use super::{invalid, to_value};
use crate::images::attach::{Attachments, Taken};
use crate::images::config::ImagesConfig;
use crate::images::paste::Pasted;

/// One docked input.
#[derive(Debug)]
pub(crate) struct DockedInput {
    pub(crate) id: InputRef,
    pub(crate) plugin: String,
    prompt: String,
    placeholder: String,
    pub(crate) text: TextInput,
    /// Whether keys go to the box instead of the tab's window.
    pub(crate) focused: bool,
    /// Keys the plugin asked to hear about.
    pub(crate) keys: Vec<(KeyPress, ViewKey)>,
    /// Shown in the statusline, after the tab's name.
    pub(crate) status: Vec<Span>,
    /// What its messages are about.
    pub(super) subject: Option<Subject>,
    /// When the user last deleted with `<BS>`.
    pub(super) last_backspace: Option<Instant>,
    /// The images the box carries, when its plugin takes them.
    pub(crate) images: Option<Attachments>,
    /// Drawn inside the tab's home, so it takes no rows below the window.
    floating: bool,
}

impl DockedInput {
    /// What the frontend draws.
    pub(crate) fn view(&self) -> DockedInputView<'_> {
        DockedInputView {
            subject: self.subject.as_ref().map(|s| &s.line),
            prompt: &self.prompt,
            placeholder: &self.placeholder,
            input: &self.text,
            focused: self.focused,
            notes: self.images.as_ref().map_or(&[], Attachments::notes),
            warnings: self.images.as_ref().map_or(&[], Attachments::problems),
        }
    }
}

/// The transcript buffer of a tab. `plugin` is `None` once it stopped.
#[derive(Debug)]
struct Transcript {
    plugin: Option<String>,
    buffer: BufferId,
}

/// Every docked input and transcript, by tab.
#[derive(Debug, Default)]
pub struct Docked {
    pub(crate) inputs: BTreeMap<TabId, DockedInput>,
    transcripts: BTreeMap<TabId, Transcript>,
    next: u64,
    pub(super) outgoing: Vec<Notice>,
    pub(crate) image_options: ImagesConfig,
    pub(crate) pasted: Pasted,
    /// Roots of images the user submitted to each plugin via `ui/input/submit`.
    submitted_images: BTreeMap<String, Vec<Root>>,
    /// Why an image was not pasted or sent, for the message line.
    pub(crate) notice: Option<String>,
}

fn denied(message: impl Into<String>) -> ResponseError {
    ResponseError::new(PERMISSION_DENIED, message)
}

/// The rows the active tab keeps free below its windows for its input.
pub(crate) fn dock_area(editor: &EditorState) -> Rect {
    let content = editor.last_layout_area();
    Rect {
        row: content.row + content.height,
        col: content.col,
        width: content.width,
        height: editor.tab_dock_rows(editor.active_tab_id()),
    }
}

/// Plugin text on one line: control characters shown escaped, newlines as spaces.
fn one_line(text: Option<String>) -> String {
    sanitize_text(&text.unwrap_or_default().replace(['\n', '\r'], " ")).into_owned()
}

impl Docked {
    /// Makes the buffer of `tab` (just opened by `plugin`) its transcript.
    pub(crate) fn add_transcript(
        &mut self,
        editor: &mut EditorState,
        tab: TabId,
        plugin: &str,
    ) -> Option<BufferRef> {
        let window = *editor.tabs().get(&tab)?.first()?;
        let buffer = editor.window(window)?.buffer_id;
        editor.set_scratch(buffer);
        // A transcript is a conversation, not code: no line numbers.
        let _ = editor.hide_window_gutter(window);
        let plugin = Some(plugin.to_owned());
        self.transcripts.insert(tab, Transcript { plugin, buffer });
        Some(BufferRef(buffer.0))
    }

    /// Whether `plugin`, granted `granted`, may open a stream in `buffer`:
    /// a transcript only by its own plugin, any other buffer only with
    /// `editor-write`, and the text of a review never.
    pub(crate) fn may_stream(
        &self,
        editor: &EditorState,
        plugin: &str,
        buffer: BufferId,
        granted: &BTreeSet<Capability>,
    ) -> Result<(), ResponseError> {
        if editor.is_scratch(buffer) {
            let own = self
                .transcripts
                .values()
                .any(|t| t.buffer == buffer && t.plugin.as_deref() == Some(plugin));
            return if own {
                Ok(())
            } else {
                Err(denied(format!(
                    "buffer {} is not this plugin's transcript",
                    buffer.0
                )))
            };
        }
        if granted.contains(&Capability::EditorWrite) {
            check_not_draft(editor, buffer)
        } else {
            Err(denied(
                "streams need the `editor-write` permission, except into the plugin's transcript",
            ))
        }
    }

    /// `ui/input/open`: a box at the bottom of a tab `plugin` opened, focused.
    pub(crate) fn open(
        &mut self,
        plugin: &str,
        params: UiInputOpenParams,
        tabs: &TabContextMap,
    ) -> Result<UiInputOpenResult, ResponseError> {
        let tab = TabId(params.tab.0);
        let owner = tabs.get(tab).and_then(|c| c.owner_plugin.as_deref());
        if owner != Some(plugin) {
            return Err(denied(format!(
                "tab {} was not opened by this plugin",
                tab.0
            )));
        }
        if self.inputs.contains_key(&tab) {
            return Err(invalid(format!("tab {} already has an input", tab.0)));
        }
        let keys = plugin_keys(params.keys)?;
        self.next += 1;
        let id = InputRef(self.next);
        let input = DockedInput {
            id,
            plugin: plugin.to_owned(),
            prompt: one_line(params.prompt),
            placeholder: one_line(params.placeholder),
            text: TextInput::default(),
            focused: true,
            keys,
            status: Vec::new(),
            subject: None,
            last_backspace: None,
            images: params.images.then(Attachments::default),
            floating: false,
        };
        self.inputs.insert(tab, input);
        Ok(UiInputOpenResult { input: id })
    }

    /// `ui/input/close`: removes one of `plugin`'s inputs.
    pub(crate) fn close(
        &mut self,
        editor: &mut EditorState,
        plugin: &str,
        input: InputRef,
    ) -> Result<(), ResponseError> {
        let tab = self
            .inputs
            .iter()
            .find(|(_, i)| i.id == input && i.plugin == plugin)
            .map(|(tab, _)| *tab)
            .ok_or_else(|| invalid(format!("no input {}", input.0)))?;
        self.inputs.remove(&tab);
        editor.set_tab_dock_rows(tab, 0);
        Ok(())
    }

    /// Draws the input of `tab` inside its home instead of docking it.
    pub(crate) fn float(&mut self, tab: TabId) {
        if let Some(input) = self.inputs.get_mut(&tab) {
            input.floating = true;
        }
    }

    /// The input `id` of `plugin`, or why there is none.
    pub(super) fn own(
        &mut self,
        plugin: &str,
        id: InputRef,
    ) -> Result<&mut DockedInput, ResponseError> {
        self.inputs
            .values_mut()
            .find(|i| i.id == id && i.plugin == plugin)
            .ok_or_else(|| invalid(format!("no input {}", id.0)))
    }

    /// `ui/input/status`: what the statusline shows for one of `plugin`'s
    /// inputs.
    pub(crate) fn set_status(
        &mut self,
        plugin: &str,
        p: UiInputStatusParams,
    ) -> Result<(), ResponseError> {
        self.own(plugin, p.input)?.status = p.status;
        Ok(())
    }

    /// `ui/input/restore`: gives a text back to one of `plugin`'s inputs,
    /// unless the user already wrote another.
    pub(crate) fn restore(
        &mut self,
        plugin: &str,
        p: &UiInputRestoreParams,
    ) -> Result<(), ResponseError> {
        let max = self.image_options.max_bytes;
        let input = self.own(plugin, p.input)?;
        if input.text.text().is_empty() {
            input.text.insert(&p.text);
            if !input.text.text().is_empty() {
                refresh_input_images(input, max);
            }
        }
        Ok(())
    }

    /// Takes the `[images]` settings, clearing cached image checks if the size
    /// limit changed.
    pub(crate) fn set_image_options(&mut self, options: &ImagesConfig) {
        let limit_changed = self.image_options.max_bytes != options.max_bytes;
        self.image_options.clone_from(options);
        if limit_changed {
            for input in self.inputs.values_mut() {
                if let Some(images) = input.images.as_mut() {
                    images.clear_cache();
                }
            }
        }
    }

    /// Plugins that own an input or a transcript.
    pub(crate) fn owners(&self) -> impl Iterator<Item = &str> {
        let inputs = self.inputs.values().map(|i| i.plugin.as_str());
        inputs.chain(
            self.transcripts
                .values()
                .filter_map(|t| t.plugin.as_deref()),
        )
    }

    /// Closes the inputs of closed tabs and stopped plugins (queuing
    /// `ui/input/closed`), deletes the transcripts of closed tabs and
    /// orphans those of stopped plugins. Returns whether anything changed.
    pub(crate) fn retain(&mut self, editor: &mut EditorState, running: &BTreeSet<String>) -> bool {
        let open: BTreeSet<TabId> = editor.tabs().keys().copied().collect();
        let gone: Vec<TabId> = self
            .inputs
            .iter()
            .filter(|(tab, i)| !open.contains(tab) || !running.contains(&i.plugin))
            .map(|(tab, _)| *tab)
            .collect();
        for tab in &gone {
            if let Some(input) = self.inputs.remove(tab) {
                editor.set_tab_dock_rows(*tab, 0);
                self.outgoing.push(Notice {
                    plugin: input.plugin,
                    method: methods::UI_INPUT_CLOSED,
                    params: to_value(&UiInputRefParams { input: input.id }),
                });
            }
        }
        let before = self.transcripts.len();
        self.transcripts.retain(|tab, t| {
            if !open.contains(tab) {
                let _ = editor.delete_buffer(t.buffer, true);
                return false;
            }
            if t.plugin.as_ref().is_some_and(|p| !running.contains(p)) {
                t.plugin = None;
            }
            true
        });
        self.submitted_images
            .retain(|plugin, _| running.contains(plugin));
        !gone.is_empty() || self.transcripts.len() != before
    }

    /// Queues `ui/input/submit` with what the box of `tab` held.
    pub(crate) fn submit(&mut self, tab: TabId, marked: &mut Vec<u64>) {
        let max = self.image_options.max_bytes;
        if let Some(input) = self.inputs.get_mut(&tab) {
            let text = input.text.submit();
            let taken = input.images.as_mut().map(|images| images.take(max));
            let Taken {
                files: images,
                dropped,
            } = taken.unwrap_or_default();
            if !dropped.is_empty() {
                self.notice = Some(format!("WARN {}", dropped.join("; ")));
            }
            if !images.is_empty() {
                let allowed = self
                    .submitted_images
                    .entry(input.plugin.clone())
                    .or_default();
                for image in &images {
                    let root = Root::resolve(Path::new(image));
                    if !allowed.contains(&root) {
                        allowed.push(root);
                    }
                }
            }
            self.outgoing.push(Notice {
                plugin: input.plugin.clone(),
                method: methods::UI_INPUT_SUBMIT,
                params: to_value(&UiInputSubmitParams {
                    input: input.id,
                    text,
                    marked: std::mem::take(marked),
                    subject: input.subject.as_ref().map(|s| s.id.clone()),
                    images,
                }),
            });
        }
    }

    /// Roots of images the user submitted to `plugin` via `ui/input/submit`.
    pub(crate) fn submitted_image_roots(&self, plugin: &str) -> &[Root] {
        self.submitted_images.get(plugin).map_or(&[], Vec::as_slice)
    }

    /// Gives the keys to the input of `tab`, or takes them back.
    pub(crate) fn set_focus(&mut self, tab: TabId, focused: bool) {
        if let Some(input) = self.inputs.get_mut(&tab) {
            input.focused = focused;
        }
    }

    /// Whether the input of `tab` has the keys.
    pub(crate) fn has_focus(&self, tab: TabId) -> bool {
        self.inputs.get(&tab).is_some_and(|i| i.focused)
    }

    /// Whether the user has a half-written text in the input of `tab`.
    pub(crate) fn is_writing(&self, tab: TabId) -> bool {
        self.inputs
            .get(&tab)
            .is_some_and(|i| i.focused && !i.text.text().is_empty())
    }

    /// The notifications queued since the last call.
    pub(super) fn take_outgoing(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.outgoing)
    }

    /// Whether `buffer` is the transcript of `tab`.
    pub(crate) fn is_transcript_of(&self, tab: TabId, buffer: BufferId) -> bool {
        self.transcripts
            .get(&tab)
            .is_some_and(|t| t.buffer == buffer)
    }

    /// Keeps as many rows free at the bottom of each tab as its input needs
    /// at the current width. Returns whether a tab's rows changed.
    pub(crate) fn sync_rows(&self, editor: &mut EditorState) -> bool {
        let width = editor.last_layout_area().width;
        let mut changed = false;
        for (tab, input) in self.inputs.iter().filter(|(_, i)| !i.floating) {
            changed |= editor.set_tab_dock_rows(*tab, docked_input_rows(&input.view(), width));
        }
        changed
    }
}

#[cfg(test)]
#[path = "docked_tests.rs"]
pub(super) mod tests;
