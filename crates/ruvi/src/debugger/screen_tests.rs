use std::path::{Path, PathBuf};
use std::sync::Arc;

use ruvi_protocols::dap::types::{Scope, Source, StackFrame, Variable};
use ruvi_protocols::dap::worker::{FrameView, News, Stop};

use super::super::breakpoints::by_file;
use super::super::cargo::{Kind, Target};
use super::super::variable::NO_VARIABLE;
use super::*;
use crate::plugin::PluginHost;

const TERM: (u16, u16) = (100, 28);
const CODE: &str = "fn add(a: i32, b: i32) -> i32 {\n    let sum = a + b;\n    sum\n}\n";

#[path = "screen_command_line_tests.rs"]
mod command_line;

struct Rig {
    host: PluginHost,
    editor: EditorState,
    registry: KeymapRegistry,
    file: PathBuf,
    _dir: tempfile::TempDir,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("main.rs");
        std::fs::write(&file, CODE).unwrap();
        let mut editor = EditorState::new();
        editor.open_file(&file).unwrap();
        let mut host = PluginHost::new();
        host.register(plugin_spec(Hooks {
            paths: None,
            wake: Arc::new(|| {}),
        }));
        host.load(PLUGIN_NAME);
        let mut registry = KeymapRegistry::new();
        ruvi_modal::keymap_spec::register_defaults(
            &mut registry,
            KEYS,
            &ruvi_modal::keymap_spec::BindEnv {
                popup: &|_| None,
                is_command: None,
            },
        );
        Self {
            host,
            editor,
            registry,
            file,
            _dir: dir,
        }
    }

    /// Stopped in `add`, called by `main` and by a library, with the panel
    /// open.
    fn stopped() -> Self {
        let mut rig = Self::new();
        rig.stop();
        rig
    }

    fn stop(&mut self) {
        let stop = self.stop_news();
        self.hear(stop);
    }

    fn hear(&mut self, stop: Stop) {
        let root = own_root(&self.file);
        let screen = self.screen();
        screen.run.last = Some((root, Target::for_test("demo", Kind::Program)));
        screen.run.shown = Some(true);
        screen.run.hear(News::Stopped(Box::new(stop)));
        self.show();
    }

    fn stop_news(&self) -> Stop {
        let own = self.file.clone();
        let frame = |id: i64, name: &str, path: PathBuf, line| StackFrame {
            id,
            name: name.to_owned(),
            source: Some(Source {
                name: None,
                path: Some(path),
            }),
            line,
            column: 1,
        };
        let variable = |name: &str, value: &str, reference| Variable {
            name: name.to_owned(),
            value: value.to_owned(),
            kind: None,
            variables_reference: reference,
        };
        Stop {
            reason: "breakpoint".to_owned(),
            description: None,
            frames: vec![
                frame(7, "demo::add", own, 3),
                frame(8, "std::rt::start", "/rustc/rt.rs".into(), 5),
            ],
            view: FrameView {
                index: 0,
                scopes: vec![Scope {
                    name: "Local".to_owned(),
                    variables_reference: 1,
                    expensive: false,
                }],
                locals: vec![variable("a", "3", 0), variable("sum", "{x:6}", 4)],
            },
        }
    }

    fn screen(&mut self) -> &mut DebugScreen {
        self.host.get_mut().unwrap()
    }

    /// Shows the view, twice because the first one gives the panel its room.
    fn show(&mut self) {
        for _ in 0..2 {
            let screen = self.host.get_mut::<DebugScreen>().unwrap();
            let view = screen.view(&self.editor, &self.registry);
            self.editor.set_debug_view(view);
            self.editor.sync_visible_viewports(TERM.0, TERM.1, |_, _| 0);
        }
    }

    fn command(&mut self, id: &str) {
        let screen = self.host.get_mut::<DebugScreen>().unwrap();
        screen.command(id, &self.editor);
        self.show();
    }

    fn key(&mut self, code: KeyCode) -> Vec<HostRequest> {
        let key = KeyPress::new(code, KeyModifiers::NONE);
        let requests = self
            .host
            .handle_key(key, &self.editor, &self.registry, TERM)
            .expect("the debugger has the keys");
        self.show();
        requests
    }

    fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            self.key(KeyCode::Char(ch));
        }
    }

    fn selected(&mut self) -> Entry {
        let screen = self.screen();
        screen.entries[screen.selected].clone()
    }
}

fn own_root(file: &Path) -> PathBuf {
    file.parent().unwrap().to_owned()
}

fn path(names: &[&str]) -> VariablePath {
    names.iter().map(|&name| name.to_owned()).collect()
}

fn variable(names: &[&str]) -> Entry {
    Entry::Variable(path(names))
}

#[test]
fn a_stop_goes_to_its_line_and_shows_the_values() {
    let mut rig = Rig::stopped();
    let expected = HostRequest::OpenFileAt {
        path: rig.file.clone(),
        row: 2,
        col: 0,
    };
    assert_eq!(rig.screen().run.requests, [expected]);
    let view = rig.editor.debug_view().unwrap();
    assert_eq!(view.status, "Stopped at line 3");
    let stop = view.stop.as_ref().unwrap();
    assert_eq!((&stop.path, stop.row), (&rig.file, 2));
    assert_eq!(stop.values[&0][0].1, "a = 3");
    assert_eq!(stop.values[&1][0].1, "sum = {x:6}");
    let hints = "F5 go on · F2 over · F1 into · F3 out · F7 hide panel · ";
    assert!(view.hints.starts_with(hints), "{}", view.hints);
    assert!(view.hints.ends_with("d more"), "{}", view.hints);
}

#[test]
fn the_keys_open_variables_and_calls_in_the_panel() {
    let mut rig = Rig::stopped();
    rig.command(FOCUS_PANEL);
    assert_eq!(rig.selected(), variable(&["Local"]));
    rig.key(KeyCode::Char('j'));
    // `a` has no parts, so there is nothing to open in it.
    assert_eq!(rig.selected(), Entry::Value(path(&["Local", "a"])));
    assert_eq!(rig.key(KeyCode::Enter), []);
    rig.key(KeyCode::Char('j'));
    let sum = variable(&["Local", "sum"]);
    assert_eq!(rig.selected(), sum);
    rig.key(KeyCode::Char('l'));
    assert!(
        rig.screen()
            .run
            .panel
            .is_open(&vec!["Local".to_owned(), "sum".to_owned()])
    );
    rig.key(KeyCode::Char('h'));
    rig.key(KeyCode::Char('h'));
    assert_eq!(rig.selected(), variable(&["Local"]));
    rig.key(KeyCode::Char('G'));
    assert_eq!(rig.selected(), Entry::Others);
    rig.key(KeyCode::Enter);
    rig.key(KeyCode::Char('k'));
    assert_eq!(rig.selected(), Entry::Call(1));
    let told = rig.key(KeyCode::Enter);
    assert_eq!(told, [HostRequest::Message(NO_SOURCE.to_owned())]);
    let step = Action::Custom(CommandId::new(STEP_OVER));
    assert_eq!(rig.key(KeyCode::F(2)), [HostRequest::Run(step)]);
    rig.key(KeyCode::Esc);
    assert!(!rig.host.has_focus());
}

#[test]
fn a_click_takes_the_panel_and_one_outside_gives_the_keys_back() {
    let mut rig = Rig::stopped();
    let mut click = |column, row| {
        let mouse = MouseEvent {
            kind: MouseKind::Down(MouseButton::Left),
            column,
            row,
            modifiers: ruvi_tui::ui::KeyModifiers::NONE,
        };
        let answer = rig
            .host
            .handle_mouse_of(PLUGIN_NAME, mouse, &rig.editor, &rig.registry, TERM);
        (answer.unwrap().0, rig.host.has_focus())
    };
    let panel = rig.editor.shown_debug_areas().panel.unwrap();
    assert_eq!(click(2, panel.row), (true, false), "a title does nothing");
    assert_eq!(click(2, panel.row + 3), (true, true));
    assert_eq!(click(panel.width + 5, panel.row), (false, false));
}

#[test]
fn an_expression_waits_for_a_yes_to_its_whole_text() {
    let mut rig = Rig::stopped();
    rig.command(EVALUATE);
    rig.type_text("add(1, 2)");
    assert!(rig.screen().run.question.is_none());
    rig.key(KeyCode::Enter);
    let run = &rig.screen().run;
    let (question, stopped) = (
        run.question.as_ref().unwrap(),
        run.stopped.as_ref().unwrap(),
    );
    let dialog = evaluate::dialog(question, stopped);
    assert_eq!(dialog.body[0], "add(1, 2)");
    assert!(dialog.body[1].starts_with("In add, main.rs:3. "));
    assert_ne!(dialog.selected, evaluate::RUN);
    assert_ne!(dialog.cancel, evaluate::RUN);
    // The program went on: the question was about a stop that is over.
    rig.screen().run.hear(News::Running);
    assert!(rig.screen().run.question.is_none());
}

#[test]
fn an_expression_shows_the_characters_that_hide() {
    let mut rig = Rig::stopped();
    rig.command(EVALUATE);
    assert!(rig.host.handle_paste("a \u{202e}+ b\nc"));
    rig.key(KeyCode::Enter);
    let run = &rig.screen().run;
    let (question, stopped) = (
        run.question.as_ref().unwrap(),
        run.stopped.as_ref().unwrap(),
    );
    let shown = &evaluate::dialog(question, stopped).body[0];
    assert!(shown.contains("202E") || shown.contains("202e"), "{shown}");
    assert!(shown.ends_with("b c"), "{shown}");
}

#[test]
fn the_end_leaves_the_output_until_the_panel_hides() {
    let mut rig = Rig::stopped();
    let output = News::Output {
        category: "stdout".to_owned(),
        text: "total 3\n".to_owned(),
    };
    rig.screen().run.hear(output);
    rig.screen().run.hear(News::Ended(Some(0)));
    rig.show();
    let view = rig.editor.debug_view().unwrap();
    assert_eq!(view.output[0].text, "total 3");
    assert!(view.stop.is_none());
    assert_eq!(view.status, "demo ended with code 0");
    rig.command(TOGGLE_PANEL);
    assert_eq!(rig.editor.debug_view(), None);
    rig.command(TOGGLE_PANEL);
    assert!(rig.editor.debug_view().is_some());
}

#[test]
fn nothing_runs_in_a_folder_without_trust() {
    let mut rig = Rig::new();
    std::fs::write(rig.file.with_file_name("Cargo.toml"), "").unwrap();
    rig.command(CONTINUE);
    let message = rig.screen().run.message.take().unwrap();
    assert!(message.contains(":trust"), "{message}");
    assert!(!rig.screen().run.is_on());
}

#[test]
fn commands_with_nothing_to_act_on_say_so() {
    let mut rig = Rig::new();
    for id in [
        STEP_OVER,
        STEP_INTO,
        STEP_OUT,
        RUN_TO_CURSOR,
        PAUSE,
        STOP,
        TOGGLE_PANEL,
        FOCUS_PANEL,
        EVALUATE,
    ] {
        rig.command(id);
        assert!(rig.screen().run.message.take().is_some(), "{id}");
        assert!(!rig.host.has_focus(), "{id}");
    }
}

#[cfg(unix)]
#[test]
fn a_file_opened_by_a_link_shows_its_stop_and_breakpoints() {
    let mut rig = Rig::new();
    let link = rig.file.with_file_name("link.rs");
    std::os::unix::fs::symlink(&rig.file, &link).unwrap();
    rig.editor = EditorState::new();
    rig.editor.open_file(&link).unwrap();
    rig.editor.toggle_breakpoint();
    let sent = by_file(&rig.editor.breakpoints());
    let real = std::fs::canonicalize(&rig.file).unwrap();
    assert_eq!(sent.keys().collect::<Vec<_>>(), [&real]);
    rig.stop();
    let view = rig.editor.debug_view().unwrap();
    assert_eq!(view.stop.as_ref().unwrap().path, link);
}

#[test]
fn running_to_the_cursor_is_a_breakpoint_until_the_next_stop() {
    let mut rig = Rig::stopped();
    rig.editor.toggle_breakpoint();
    rig.command(RUN_TO_CURSOR);
    let real = std::fs::canonicalize(&rig.file).unwrap();
    let line = |rig: &mut Rig| {
        let points = rig.host.get::<DebugScreen>().unwrap();
        points.run.wanted_breakpoints(&rig.editor)[&real]
            .iter()
            .map(|point| point.line)
            .collect::<Vec<_>>()
    };
    assert_eq!(line(&mut rig), [1], "the user's own is not sent twice");
    rig.editor
        .set_cursor(ruvi_core::coords::CharIdx(CODE.find("sum\n").unwrap()));
    rig.command(RUN_TO_CURSOR);
    assert_eq!(line(&mut rig), [1, 3]);
    rig.stop();
    assert_eq!(line(&mut rig), [1]);
}

#[test]
fn a_click_on_a_hint_runs_it() {
    let rig = Rig::stopped();
    let hints = &rig.editor.debug_view().unwrap().hints;
    let at = |col| super::super::view::hint_at(hints, col, &rig.registry);
    assert_eq!(at(0), Some(CONTINUE));
    let over = hints.split("F2").next().unwrap().chars().count();
    assert_eq!(at(over), Some(STEP_OVER));
    assert_eq!(at(over - 1), None, "between two hints");
    assert_eq!(at(hints.chars().count()), None);
}

#[test]
fn a_line_offers_what_it_can_do() {
    let mut rig = Rig::new();
    let menu = |rig: &Rig| {
        let offered = super::super::line_menu(&rig.editor, &rig.registry);
        assert!(offered.iter().all(|offered| !offered.key.is_empty()));
        offered.into_iter().map(|o| o.label).collect::<Vec<_>>()
    };
    assert_eq!(menu(&rig), ["Add a breakpoint", "Condition or message"]);
    rig.stop();
    rig.editor.toggle_breakpoint();
    let stopped = [
        "Remove the breakpoint",
        "Condition or message",
        "Run to this line",
    ];
    assert_eq!(menu(&rig), stopped);
}

#[test]
fn a_variable_is_watched_from_the_panel_and_from_the_code() {
    let mut rig = Rig::stopped();
    let sum = path(&["Local", "sum"]);
    let watches = |rig: &mut Rig| rig.screen().run.panel.is_watched(&sum);
    rig.command(FOCUS_PANEL);
    rig.key(KeyCode::Char('w'));
    rig.key(KeyCode::Char('j'));
    rig.key(KeyCode::Char('j'));
    rig.key(KeyCode::Char('w'));
    assert!(watches(&mut rig));
    assert_eq!(rig.selected(), Entry::Variable(sum.clone()));
    // Its own line of the list takes it away.
    rig.key(KeyCode::Char('j'));
    assert_eq!(rig.selected(), variable(&["Watch", "Local", "sum"]));
    rig.key(KeyCode::Char('w'));
    assert!(!watches(&mut rig));

    let said = |rig: &mut Rig| rig.screen().run.message.take().unwrap();
    // The cursor is on `fn`, then on `sum`.
    rig.command(WATCH);
    assert_eq!(said(&mut rig), NO_VARIABLE);
    let at = CODE.find("sum").unwrap();
    rig.editor.set_cursor(ruvi_core::coords::CharIdx(at));
    rig.command(WATCH);
    assert_eq!(said(&mut rig), "Watching sum");
    assert!(watches(&mut rig));
}

#[test]
fn a_right_click_on_a_variable_offers_to_watch_it() {
    let mut rig = Rig::stopped();
    let menu = |rig: &mut Rig, row| {
        let screen = rig.host.get_mut::<DebugScreen>().unwrap();
        let offered = screen.panel_menu((row, 2), &rig.editor)?;
        rig.show();
        Some(offered.iter().map(|o| o.label).collect::<Vec<_>>())
    };
    let top = rig.editor.shown_debug_areas().panel.unwrap().row;
    // The title, the group, then `a`.
    assert_eq!(menu(&mut rig, top), Some(vec![]));
    assert_eq!(menu(&mut rig, top + 2), Some(vec!["Add to Watch"]));
    rig.command(WATCH_SELECTED);
    assert_eq!(menu(&mut rig, top + 2), Some(vec!["Remove from Watch"]));
    let screen = rig.host.get_mut::<DebugScreen>().unwrap();
    assert!(screen.panel_menu((top, TERM.0 - 1), &rig.editor).is_none());
}

#[test]
fn a_panic_tells_its_reason_under_the_line() {
    let mut rig = Rig::new();
    let printed = "thread 'main' panicked at main.rs:3:5:\r\ntoo much\r\nnote: run\r\n";
    let output = News::Output {
        category: "stdout".to_owned(),
        text: printed.to_owned(),
    };
    rig.screen().run.hear(output);
    let mut stop = rig.stop_news();
    let mut inner = stop.frames[1].clone();
    inner.name = "__rustc::rust_panic".to_owned();
    stop.frames.insert(0, inner);
    stop.view.index = 1;
    let caller = FrameView {
        index: 2,
        ..stop.view.clone()
    };
    rig.hear(stop);
    let problem = |rig: &Rig| {
        let stop = rig.editor.debug_view().unwrap().stop.as_ref();
        stop.and_then(|stop| stop.problem.clone())
    };
    assert_eq!(problem(&rig).as_deref(), Some("panic: too much"));
    let status = &rig.editor.debug_view().unwrap().status;
    assert_eq!(status, "Panicked at line 3");
    rig.screen().run.hear(News::Frame(caller));
    rig.show();
    assert_eq!(problem(&rig), None);
}

#[test]
fn the_selected_line_stays_when_the_ones_over_it_change() {
    let mut rig = Rig::stopped();
    rig.command(FOCUS_PANEL);
    rig.key(KeyCode::Char('G'));
    let selected = rig.selected();
    let mut view = rig.stop_news().view;
    view.locals.clear();
    rig.screen().run.hear(News::Frame(view));
    rig.show();
    assert_eq!(rig.selected(), selected);
}

#[path = "screen_output_tests.rs"]
mod output_tests;
#[path = "value_tests.rs"]
mod value;
