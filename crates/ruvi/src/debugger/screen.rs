//! The debugger's windows and panel: their keys, clicks and drawing.

use ruvi_core::debug_view::DebugView;
use ruvi_core::editor::EditorState;
use ruvi_core::layout::Rect;
use ruvi_core::list_scroll::list_scroll;
use ruvi_core::text_input::TextInput;
use ruvi_modal::{Action, CommandId, KeyCode, KeyModifiers, KeyPress, KeymapRegistry};
use ruvi_protocols::dap::worker::Order;
use ruvi_protocols::dap::{ExpressionQuestion, Step};
use ruvi_tui::ui::{CellGrid, MouseButton, MouseEvent, MouseKind, UiTheme};

use super::choose::Choice;
use super::output_keys::Focus;
use super::panel::Entry;
use super::run::{Hooks, Run};
use super::stopped::{Stopped, VariablePath};
use super::value::{Did, Hover, ValueWindow};
use super::watch::variable_of;
use super::{
    CHOOSE, CONTINUE, EVALUATE, FOCUS_OUTPUT, FOCUS_PANEL, KEYS, Offered, PAUSE, RESTART,
    RUN_TO_CURSOR, STEP_INTO, STEP_OUT, STEP_OVER, STOP, TOGGLE_PANEL, VALUE, WATCH,
    WATCH_SELECTED, evaluate, key_of,
};
use crate::app::mouse::rect_contains;
use crate::external_plugins::{InputKey, input_key};
use crate::plugin::{HostRequest, LoadOn, Plugin, PluginContext, PluginSpec};

/// Name of the plugin.
pub(crate) const PLUGIN_NAME: &str = "debugger";

const NOT_STOPPED: &str = "Stop the program first, to evaluate an expression in it";
/// Watches the selected variable, in the panel.
const WATCH_KEY: char = 'w';
pub(super) const NO_PANEL: &str = "Nothing is being debugged";
const NO_SOURCE: &str = "The source of this call is not on this computer";
/// Lines of the panel or the output that a turn of the wheel moves.
const WHEEL_LINES: isize = 3;

/// Lifecycle spec: created with the first run.
pub(super) fn plugin_spec(hooks: Hooks) -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[],
        command_prefix: None,
        factory: Box::new(move || Box::new(DebugScreen::new(hooks.clone()))),
    }
}

/// The debugger on the screen.
pub(crate) struct DebugScreen {
    pub(super) run: Run,
    /// What each line of the panel does, as last shown.
    entries: Vec<Entry>,
    /// Which part of the debugger has keyboard focus.
    pub(super) focus: Focus,
    /// Whether output lines soft-wrap to the pane width.
    pub(super) output_wrap: bool,
    /// Horizontal scroll offset of the output pane when unwrapped.
    pub(super) output_hscroll: usize,
    selected: usize,
    /// First line of the panel on the screen.
    top: usize,
    /// The value of the variable at the cursor or under the mouse.
    pub(super) value: Option<ValueWindow>,
    pub(super) hover: Hover,
    /// Whether that window has to be drawn again.
    pub(super) value_changed: bool,
    /// The command that waits for the answer about the saved breakpoints.
    pub(super) after_saved: Option<String>,
    /// Whether that was asked: once is enough.
    asked_saved: bool,
    /// The expression being typed.
    expression: Option<TextInput>,
}

/// The next line from `from` that does something, `by` entries away.
pub(super) fn step_over_text(entries: &[Entry], from: usize, by: isize) -> usize {
    let useful = |&at: &usize| entries[at] != Entry::Text;
    let steps = by.unsigned_abs().saturating_sub(1);
    let found = if by < 0 {
        let mut before = (0..from.min(entries.len())).rev().filter(useful);
        before.nth(steps)
    } else {
        (from + 1..entries.len()).filter(useful).nth(steps)
    };
    found.unwrap_or(from)
}

impl DebugScreen {
    fn new(hooks: Hooks) -> Self {
        Self {
            run: Run::new(hooks),
            entries: Vec::new(),
            focus: Focus::None,
            output_wrap: true,
            output_hscroll: 0,
            selected: 0,
            top: 0,
            value: None,
            hover: Hover::default(),
            value_changed: false,
            after_saved: None,
            asked_saved: false,
            expression: None,
        }
    }

    /// Runs the command `id`.
    pub(super) fn command(&mut self, id: &str, editor: &EditorState) {
        self.close_value();
        let starts = matches!(id, CONTINUE | CHOOSE) && !self.run.is_on();
        if starts && !self.asked_saved && editor.has_waiting_breakpoints() {
            self.asked_saved = true;
            self.after_saved = Some(id.to_owned());
            return;
        }
        match id {
            CONTINUE => self.run.go(editor),
            CHOOSE => self.run.ask(editor),
            STEP_OVER => self.run.step(Step::Over),
            STEP_INTO => self.run.step(Step::Into),
            STEP_OUT => self.run.step(Step::Out),
            RUN_TO_CURSOR => self.run.run_to_cursor(editor),
            RESTART => self.run.restart(editor),
            PAUSE => self.run.pause(),
            STOP => self.run.stop(),
            TOGGLE_PANEL => self.toggle_panel(),
            FOCUS_PANEL => self.focus_panel(),
            FOCUS_OUTPUT => self.focus_output(),
            VALUE => self.value_at_cursor(editor),
            WATCH => self.watch_at_cursor(editor),
            WATCH_SELECTED => self.watch_selected(),
            EVALUATE if self.run.stopped.is_some() => {
                self.expression = Some(TextInput::default());
            }
            EVALUATE => self.run.message = Some(NOT_STOPPED.to_owned()),
            _ => {}
        }
    }

    fn toggle_panel(&mut self) {
        match self.run.shown {
            None => self.run.message = Some(NO_PANEL.to_owned()),
            Some(shown) => self.run.shown = Some(!shown),
        }
        self.focus = Focus::None;
    }

    pub(super) fn focus_panel(&mut self) {
        if self.run.shown.is_none() {
            self.run.message = Some(NO_PANEL.to_owned());
            return;
        }
        self.run.shown = Some(true);
        self.focus = Focus::Panel;
        if self
            .entries
            .get(self.selected)
            .is_none_or(|e| *e == Entry::Text)
        {
            self.selected = step_over_text(&self.entries, 0, 1);
        }
    }

    /// What the debugger shows now. `rows` is the height of the panel.
    pub(super) fn view(
        &mut self,
        editor: &EditorState,
        registry: &KeymapRegistry,
    ) -> Option<DebugView> {
        let Some((mut view, entries)) = self.run.view(
            editor,
            registry,
            self.focus,
            self.output_wrap,
            self.output_hscroll,
        ) else {
            self.focus = Focus::None;
            return None;
        };
        let before = std::mem::replace(&mut self.entries, entries);
        // The selected line can be somewhere else now.
        if let Some(entry) = before.get(self.selected)
            && let Some(at) = self.entries.iter().position(|new| new == entry)
            && self.entries.get(self.selected) != Some(entry)
        {
            self.selected = at;
        }
        let total = self.entries.len();
        self.selected = self.selected.min(total.saturating_sub(1));
        let rows = editor.shown_debug_areas().panel;
        let rows = rows.map_or(total, |panel| usize::from(panel.height));
        let panel_focused = self.focus == Focus::Panel;
        self.top = if panel_focused {
            list_scroll(self.top, self.selected, total, rows, 0)
        } else {
            self.top.min(total.saturating_sub(rows))
        };
        view.panel_top = self.top;
        view.selected = panel_focused.then_some(self.selected);
        Some(view)
    }

    /// Does what the selected line of the panel says.
    fn enter(&mut self, cx: &mut PluginContext<'_>) {
        match self.entries.get(self.selected).cloned() {
            Some(Entry::Variable(path)) => self.run.panel.toggle(path),
            Some(Entry::Others) => self.run.panel.toggle_others(),
            Some(Entry::Call(index)) => {
                let stopped = self.run.stopped.as_ref();
                let frame = stopped.and_then(|s| s.stop.frames.get(index));
                if frame
                    .and_then(Stopped::place)
                    .is_none_or(|(path, _)| !path.is_file())
                {
                    cx.request(HostRequest::Message(NO_SOURCE.to_owned()));
                }
                self.run.order(Order::Frame(index));
            }
            Some(Entry::Breakpoint(path, row)) => {
                self.focus = Focus::None;
                cx.request(HostRequest::OpenFileAt { path, row, col: 0 });
            }
            Some(Entry::Text | Entry::Value(_)) | None => {}
        }
    }

    /// Opens (`l`) or closes (`h`) the selected variable; `h` on a closed one
    /// goes to the variable that has it.
    fn open_variable(&mut self, open: bool) {
        let selected = self.entries.get(self.selected).cloned();
        let Some(Entry::Variable(path) | Entry::Value(path)) = selected.clone() else {
            return;
        };
        let has_parts = matches!(selected, Some(Entry::Variable(_)));
        if has_parts && self.run.panel.is_open(&path) != open {
            self.run.panel.toggle(path);
        } else if !open {
            let parent = Entry::Variable(path[..path.len() - 1].to_vec());
            let found = self.entries.iter().position(|entry| *entry == parent);
            self.selected = found.unwrap_or(self.selected);
        }
    }

    /// The variable of the selected line.
    fn selected_variable(&self) -> Option<VariablePath> {
        match self.entries.get(self.selected)? {
            Entry::Variable(key) | Entry::Value(key) => variable_of(key),
            _ => None,
        }
    }

    /// Watches the selected variable, or no longer.
    fn watch_selected(&mut self) {
        if let Some(path) = self.selected_variable() {
            self.run.panel.toggle_watch(path);
        }
    }

    /// What a right click at `(row, col)` offers for a line of the panel,
    /// which it selects.
    pub(crate) fn panel_menu(
        &mut self,
        (row, col): (u16, u16),
        editor: &EditorState,
    ) -> Option<Vec<Offered>> {
        let panel = editor.shown_debug_areas().panel?;
        if !rect_contains(panel, col, row) {
            return None;
        }
        let line = self.top + usize::from(row - panel.row);
        if self.entries.get(line).is_some_and(|e| *e != Entry::Text) {
            self.selected = line;
            self.focus = Focus::Panel;
        }
        let path = self.selected_variable().filter(|_| self.selected == line);
        let watched = path.map(|path| self.run.panel.is_watched(&path));
        let offered = watched.map(|watched| Offered {
            label: if watched {
                "Remove from Watch"
            } else {
                "Add to Watch"
            },
            key: WATCH_KEY.to_string(),
            command: WATCH_SELECTED,
        });
        Some(offered.into_iter().collect())
    }

    fn panel_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        let control = key.modifiers == KeyModifiers::CTRL;
        let half = cx.editor.shown_debug_areas().panel;
        let half = half.map_or(1, |panel| (panel.height / 2).max(1).cast_signed());
        let mut go = |by: isize| self.selected = step_over_text(&self.entries, self.selected, by);
        match key.code {
            KeyCode::Char('d') if control => (0..half).for_each(|_| go(1)),
            KeyCode::Char('u') if control => (0..half).for_each(|_| go(-1)),
            KeyCode::Char('c') if control => self.focus = Focus::None,
            KeyCode::Char('j') | KeyCode::Down => go(1),
            KeyCode::Char('k') | KeyCode::Up => go(-1),
            KeyCode::Char('g') | KeyCode::Home => {
                self.selected = step_over_text(&self.entries, 0, 1);
            }
            KeyCode::Char('G') | KeyCode::End => {
                self.selected = step_over_text(&self.entries, self.entries.len(), -1);
            }
            KeyCode::Char('l') | KeyCode::Right => self.open_variable(true),
            KeyCode::Char('h') | KeyCode::Left => self.open_variable(false),
            KeyCode::Char(WATCH_KEY) => self.watch_selected(),
            KeyCode::Enter | KeyCode::Char('o' | ' ') => self.enter(cx),
            KeyCode::Tab => {
                if cx.editor.shown_debug_areas().output.is_some() {
                    self.focus = Focus::Output;
                }
            }
            KeyCode::Esc | KeyCode::Char('q') => self.focus = Focus::None,
            KeyCode::Char(':') => cx.request(HostRequest::CommandLine(String::new())),
            _ => Self::debug_key(key, cx),
        }
    }

    /// The debugger's keys of one press, such as `<F5>`, work from the panel.
    pub(super) fn debug_key(key: KeyPress, cx: &mut PluginContext<'_>) {
        let pressed = key.to_notation();
        let is_pressed = |id| key_of(id, cx.registry).as_ref() == Some(&pressed);
        let found = KEYS.iter().find(|default| is_pressed(default.action));
        if let Some(found) = found {
            cx.request(HostRequest::Run(Action::Custom(CommandId::new(
                found.action,
            ))));
        }
    }

    /// Asks before it runs the typed expression.
    fn submit_expression(&mut self) {
        let text = self.expression.take();
        let text = text.map(|field| field.text().trim().to_owned());
        let frame = self.run.stopped.as_ref().and_then(Stopped::frame);
        if let (Some(text), Some(frame)) = (text.filter(|text| !text.is_empty()), frame) {
            let question = ExpressionQuestion::new(text, frame.id);
            self.run.question = Some(question);
        }
    }

    fn expression_key(&mut self, key: KeyPress) {
        let Some(field) = &mut self.expression else {
            return;
        };
        match input_key(key) {
            InputKey::Submit => self.submit_expression(),
            InputKey::Leave => self.expression = None,
            InputKey::Edit(edit) => edit(field),
            InputKey::Insert('\n') | InputKey::Ignore => {}
            InputKey::Insert(ch) => field.insert(ch.encode_utf8(&mut [0; 4])),
        }
    }

    fn choose(&mut self, choice: &Choice, editor: &EditorState) {
        if *choice == Choice::Open {
            return;
        }
        let Some((root, mut chooser)) = self.run.chooser.take() else {
            return;
        };
        if let Choice::Chosen(index) = *choice {
            let target = chooser.targets.swap_remove(index);
            self.run.build(&root, target, editor);
        }
    }

    /// A click or a turn of the wheel over the panel or the output. Returns
    /// whether it was there.
    pub(super) fn click(&mut self, mouse: MouseEvent, cx: &mut PluginContext<'_>) -> bool {
        let inside = |area: &Rect| rect_contains(*area, mouse.column, mouse.row);
        let wheel = match mouse.kind {
            MouseKind::ScrollDown => WHEEL_LINES,
            MouseKind::ScrollUp => -WHEEL_LINES,
            _ => 0,
        };
        let pressed = mouse.kind == MouseKind::Down(MouseButton::Left);
        let areas = cx.editor.shown_debug_areas();
        if let Some(output) = areas.output.filter(inside) {
            if wheel != 0 {
                let rows = usize::from(output.height.saturating_sub(1)).max(1);
                self.run.output.scroll_by(-wheel, rows);
            } else if pressed {
                self.focus = Focus::Output;
            }
            return true;
        }
        let Some(panel) = areas.panel.filter(inside) else {
            if pressed {
                self.focus = Focus::None;
            }
            return false;
        };
        if wheel != 0 {
            let most = self.entries.len().saturating_sub(panel.height.into());
            self.top = self.top.saturating_add_signed(wheel).min(most);
            let last = (self.top + usize::from(panel.height)).saturating_sub(1);
            self.selected = self.selected.clamp(self.top, last);
        } else if pressed {
            let line = self.top + usize::from(mouse.row - panel.row);
            if self.entries.get(line).is_some_and(|e| *e != Entry::Text) {
                self.selected = line;
                self.focus = Focus::Panel;
                self.enter(cx);
            }
        }
        true
    }
}

impl Plugin for DebugScreen {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn has_focus(&self) -> bool {
        let value = self.value.as_ref().is_some_and(|value| value.keys);
        self.focus != Focus::None
            || value
            || self.expression.is_some()
            || self.run.chooser.is_some()
    }

    fn release_keys(&mut self) -> bool {
        let asks = self.expression.is_some() || self.run.chooser.is_some();
        if !asks {
            self.focus = Focus::None;
        }
        !asks
    }

    fn handle_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        if let Some((_, chooser)) = &mut self.run.chooser {
            let choice = chooser.key(key, cx.term_size);
            self.choose(&choice, cx.editor);
        } else if self.expression.is_some() {
            self.expression_key(key);
        } else if let Some(value) = self.value.as_mut().filter(|value| value.keys) {
            let did = value.key(key, cx.term_size);
            if did == Did::Other {
                Self::debug_key(key, cx);
            }
            self.value_did(did);
        } else if self.focus == Focus::Output {
            self.output_key(key, cx);
        } else {
            self.panel_key(key, cx);
        }
    }

    fn handle_paste(&mut self, text: &str) -> bool {
        let Some(field) = &mut self.expression else {
            return false;
        };
        let line = text.lines().map(str::trim).collect::<Vec<_>>().join(" ");
        field.insert(line.trim_end());
        true
    }

    fn handle_mouse(&mut self, mouse: MouseEvent, cx: &mut PluginContext<'_>) -> bool {
        if let Some((_, chooser)) = &mut self.run.chooser {
            let choice = chooser.mouse(mouse, cx.term_size);
            self.choose(&choice, cx.editor);
            return true;
        }
        if self.expression.is_some() {
            return false;
        }
        let value = self.value.as_mut();
        if let Some(did) = value.and_then(|value| value.mouse(mouse, cx.term_size)) {
            self.value_did(did);
            return true;
        }
        self.close_value();
        self.click(mouse, cx)
    }

    fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        if let Some((_, chooser)) = &self.run.chooser {
            chooser.draw(grid, theme);
        } else if let Some(field) = &self.expression {
            evaluate::draw(field, grid, theme);
        } else if let Some(value) = &self.value {
            value.draw(grid, theme);
        }
    }
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;
