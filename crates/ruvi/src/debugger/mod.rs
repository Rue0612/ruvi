//! The debugger's keys and screens (`:help debug`, decision 0059).

mod breakpoints;
mod cargo;
mod changes;
mod choose;
mod evaluate;
pub mod form;
mod inline;
mod output;
mod panel;
mod run;
mod rust_code;
mod saved;
mod screen;
mod stopped;
mod test_at;
mod value;
mod variable;
mod view;
mod watch;

use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::debug_view::OutputKind;
use ruvi_core::visible_text::visible_text;
use ruvi_modal::keymap_spec::DefaultBinding;
use ruvi_modal::{KeyScope, KeymapRegistry, ModalEngine, Mode};
use ruvi_protocols::dap::worker::Order;
use ruvi_tui::ui::{CellGrid, MouseButton, MouseEvent, MouseKind};

use self::screen::DebugScreen;
use crate::app::actions::apply_host_requests;
use crate::app::dialog::DialogResolution;
use crate::plugin::PluginHost;
use crate::{AppEvent, EditorState, RuntimeServices, RuviConfig, XdgPaths};

const TOGGLE_BREAKPOINT: &str = "debug.toggle_breakpoint";
const EDIT_BREAKPOINT: &str = "debug.edit_breakpoint";
const CONTINUE: &str = "debug.continue";
const STEP_OVER: &str = "debug.step_over";
const STEP_INTO: &str = "debug.step_into";
const STEP_OUT: &str = "debug.step_out";
const TOGGLE_PANEL: &str = "debug.toggle_panel";
const FOCUS_PANEL: &str = "debug.focus_panel";
const CHOOSE: &str = "debug.choose";
const RUN_TO_CURSOR: &str = "debug.run_to_cursor";
const RESTART: &str = "debug.restart";
const PAUSE: &str = "debug.pause";
const STOP: &str = "debug.stop";
const WATCH: &str = "debug.watch";
const VALUE: &str = "debug.value";
const EVALUATE: &str = "debug.evaluate";

const fn key(keys: &'static str, action: &'static str, desc: &'static str) -> DefaultBinding {
    DefaultBinding {
        context: "normal",
        keys,
        action,
        desc,
    }
}

/// Default keys. Rue's Neovim has the same function keys, and the
/// breakpoints under `<leader>b` and `<leader>B`.
pub(crate) const KEYS: &[DefaultBinding] = &[
    key(
        "<leader>db",
        TOGGLE_BREAKPOINT,
        "[D]ebug: toggle [B]reakpoint",
    ),
    key(
        "<leader>dB",
        EDIT_BREAKPOINT,
        "[D]ebug: [B]reakpoint with a condition or message",
    ),
    key("<F5>", CONTINUE, "Debug: start, or go on"),
    key("<F1>", STEP_INTO, "Debug: step into the call"),
    key("<F2>", STEP_OVER, "Debug: step over the call"),
    key("<F3>", STEP_OUT, "Debug: step out of the function"),
    key("<F7>", TOGGLE_PANEL, "Debug: show or hide the panel"),
    key("<leader>dc", RUN_TO_CURSOR, "[D]ebug: run to the [C]ursor"),
    key("<leader>dr", RESTART, "[D]ebug: [R]estart the program"),
    key("<leader>dn", CHOOSE, "[D]ebug a [N]ew program or test"),
    key("<leader>dp", PAUSE, "[D]ebug: [P]ause the program"),
    key("<leader>dq", STOP, "[D]ebug: [Q]uit the program"),
    key("<leader>df", FOCUS_PANEL, "[D]ebug: [F]ocus the panel"),
    key("<leader>dv", VALUE, "[D]ebug: show the [V]alue here"),
    key("<leader>dw", WATCH, "[D]ebug: [W]atch the variable here"),
    key("<leader>de", EVALUATE, "[D]ebug: [E]valuate an expression"),
];
/// Which-key name of the keys.
pub(crate) const GROUPS: &[(&str, &str)] = &[("<leader>d", "[D]ebug")];

/// Watches the variable selected in the panel, which has its own keys.
const WATCH_SELECTED: &str = "debug.watch_selected";
const NO_FILE: &str = "Save this text to a file to set a breakpoint";

/// Adds the debugger to `plugins`, before the right-click menu, which opens
/// over its panel. `wake` gets an event for each of its news.
pub(crate) fn register(
    plugins: &mut PluginHost,
    paths: Option<XdgPaths>,
    wake: std::sync::mpsc::SyncSender<AppEvent>,
) {
    plugins.register(form::plugin_spec());
    plugins.register(screen::plugin_spec(run::Hooks {
        paths,
        wake: Arc::new(move || {
            let _ = wake.try_send(AppEvent::Tick);
        }),
    }));
}

/// Whether `id` is one of the debugger's commands.
#[must_use]
pub(crate) fn is_command(id: &str) -> bool {
    id == WATCH_SELECTED || KEYS.iter().any(|key| key.action == id)
}

/// The key of the command `id` in Normal mode, as the user set it.
fn key_of(id: &str, registry: &KeymapRegistry) -> Option<String> {
    let scope = KeyScope::Global(Mode::Normal);
    crate::external_plugins::keys_in(registry, &scope, KEYS, &[id]).pop()
}

/// An action of the menu of a line.
pub(crate) struct Offered {
    pub(crate) label: &'static str,
    /// Its key, empty when the user took it away.
    pub(crate) key: String,
    pub(crate) command: &'static str,
}

/// What a right click on the number or the signs of the cursor's line offers.
pub(crate) fn line_menu(editor: &EditorState, registry: &KeymapRegistry) -> Vec<Offered> {
    let toggle = if editor.breakpoint_at_cursor().is_some() {
        "Remove the breakpoint"
    } else {
        "Add a breakpoint"
    };
    let mut offered = vec![
        (toggle, TOGGLE_BREAKPOINT),
        ("Condition or message", EDIT_BREAKPOINT),
    ];
    if editor.debug_view().is_some_and(|view| view.stop.is_some()) {
        offered.push(("Run to this line", RUN_TO_CURSOR));
    }
    let offered = offered.into_iter().map(|(label, command)| Offered {
        label,
        key: key_of(command, registry).unwrap_or_default(),
        command,
    });
    offered.collect()
}

/// Gives the keys to the open panel.
pub(crate) fn focus_panel(plugins: &mut PluginHost) {
    if let Some(screen) = plugins.get_mut::<DebugScreen>() {
        screen.focus_panel();
    }
}

/// What a right click over the panel offers. `None` when it was elsewhere.
pub(crate) fn panel_menu(
    at: (u16, u16),
    editor: &EditorState,
    plugins: &mut PluginHost,
) -> Option<Vec<Offered>> {
    editor.debug_view()?;
    plugins.get_mut::<DebugScreen>()?.panel_menu(at, editor)
}

/// Runs command `id`.
pub(crate) fn run_command(
    id: &str,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    plugins: &mut PluginHost,
) {
    if !matches!(id, TOGGLE_BREAKPOINT | EDIT_BREAKPOINT) {
        if plugins.load(screen::PLUGIN_NAME)
            && let Some(screen) = plugins.get_mut::<DebugScreen>()
        {
            screen.command(id, editor);
        }
    } else if !editor.takes_breakpoints(editor.active_buffer_id()) {
        modal.set_status_message(Some(NO_FILE.to_owned()));
    } else if id == TOGGLE_BREAKPOINT {
        editor.toggle_breakpoint();
    } else if plugins.load(form::PLUGIN_NAME)
        && let Some(form) = plugins.get_mut::<form::BreakpointForm>()
    {
        form.open(editor);
    }
}

/// The time until the value under the mouse has to show.
pub(crate) fn wait(plugins: &PluginHost, now: Instant) -> Option<Duration> {
    plugins.get::<DebugScreen>()?.hover_wait(now)
}

/// Reads the debugger's news and shows them. Returns whether the screen
/// changed.
pub(crate) fn tick(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    services: &mut RuntimeServices,
) -> bool {
    let Some(screen) = services.plugins.get_mut::<DebugScreen>() else {
        return false;
    };
    screen.run.read(editor);
    let message = screen.run.message.take();
    let requests = std::mem::take(&mut screen.run.requests);
    let mut changed = message.is_some() || !requests.is_empty();
    if message.is_some() {
        modal.set_status_message(message);
    }
    let value = screen.show_value(editor, grid.cursor_pos(), Instant::now());
    changed |= value;
    // The file of the stop opens first, so its values show with it.
    apply_host_requests(requests, editor, modal, config, grid, services);
    changed |= show(editor, modal.registry(), &mut services.plugins);
    changed | saved::ask(editor, services) | evaluate::ask(editor, services)
}

fn show(editor: &mut EditorState, registry: &KeymapRegistry, plugins: &mut PluginHost) -> bool {
    let Some(screen) = plugins.get_mut::<DebugScreen>() else {
        return false;
    };
    match screen.view_if_changed(editor, registry) {
        view::ViewUpdate::Unchanged => false,
        view::ViewUpdate::Changed(view) => editor.set_debug_view(view),
    }
}

/// The command whose hint is under a click, in the row of the messages.
fn hint_at(
    mouse: MouseEvent,
    editor: &EditorState,
    modal: &ModalEngine,
    (_, rows): (u16, u16),
) -> Option<&'static str> {
    let click = mouse.kind == MouseKind::Down(MouseButton::Left);
    let free = modal.mode() == Mode::Normal
        && modal.status_message().is_none()
        && modal.pending_keys().is_empty();
    if !click || !free || mouse.row + 1 != rows {
        return None;
    }
    let hints = &editor.debug_view()?.hints;
    view::hint_at(hints, mouse.column.into(), modal.registry())
}

/// Gives a click over the panel or the output to the debugger. Returns
/// whether it took it.
pub(crate) fn mouse(
    mouse: MouseEvent,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    services: &mut RuntimeServices,
) -> bool {
    if let Some(id) = hint_at(mouse, editor, modal, (grid.width(), grid.height())) {
        run_command(id, editor, modal, &mut services.plugins);
        return true;
    }
    // A window over the panel takes the mouse.
    let free = matches!(services.plugins.focused(), None | Some(screen::PLUGIN_NAME));
    if editor.debug_view().is_none() || !free {
        return false;
    }
    let term = (grid.width(), grid.height());
    if mouse.kind == MouseKind::Moved {
        if let Some(screen) = services.plugins.get_mut::<DebugScreen>() {
            screen.hover((mouse.row, mouse.column), editor, term);
        }
        // The tabs can use it too, and `tick` draws what it changed here.
        return false;
    }
    let answer = services.plugins.handle_mouse_of(
        screen::PLUGIN_NAME,
        mouse,
        editor,
        modal.registry(),
        term,
    );
    let Some((taken, requests)) = answer else {
        return false;
    };
    apply_host_requests(requests, editor, modal, config, grid, services);
    taken
}

/// Takes the answer to a question of the debugger: about the saved
/// breakpoints, or about an expression, which runs only after a yes.
pub(crate) fn answer(
    resolution: DialogResolution,
    editor: &mut EditorState,
    plugins: &mut PluginHost,
) {
    let Some(screen) = plugins.get_mut::<DebugScreen>() else {
        return;
    };
    if let Some(id) = screen.after_saved.take() {
        saved::answer(resolution, editor);
        return screen.command(&id, editor);
    }
    let run = &mut screen.run;
    let Some(question) = run.question.take() else {
        return;
    };
    if resolution == DialogResolution::Chosen(evaluate::RUN) {
        let text = visible_text(question.text());
        run.output.line(OutputKind::Debugger, &text);
        run.order(Order::Evaluate(question.approve()));
    }
}

#[cfg(test)]
mod cache_tests;
#[cfg(test)]
mod tests;
