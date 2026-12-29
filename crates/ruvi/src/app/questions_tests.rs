use ruvi_protocols::plugin::View;

use super::*;
use crate::external_plugins::views::{PLUGIN_NAME, PluginViews, ViewSizes, plugin_spec};

const DELAY: Duration = Duration::from_millis(500);
const MOMENT: Duration = Duration::from_millis(40);

fn questions(now: Instant) -> Questions {
    Questions::new(DELAY, now)
}

#[test]
fn a_key_typed_while_the_question_opens_does_not_answer_it() {
    let start = Instant::now();
    let mut questions = questions(start);
    let opened = start + DELAY;
    questions.opened(opened);
    let first = opened + MOMENT;
    assert!(questions.key(first, true));
    // Still typing, though the question is on the screen long enough.
    let mut now = first;
    while now < opened + DELAY * 2 {
        now += MOMENT;
        assert!(questions.key(now, true), "{:?}", now - opened);
    }
    assert!(!questions.key(now + DELAY, true), "the user stopped");
    assert!(!questions.key(now + DELAY + MOMENT, true), "and answers");
}

#[test]
fn a_click_made_while_the_question_opens_does_not_answer_it() {
    let pick = Some(DialogInput::Pick(1));
    let mut questions = questions(Instant::now());
    assert_eq!(questions.click(pick), pick, "a question the user asked for");
    questions.opened(Instant::now());
    assert_eq!(questions.click(pick), None);
    questions.set_delay(Duration::ZERO);
    assert_eq!(questions.click(pick), pick, "it was there long enough");
}

#[test]
fn a_question_the_user_asked_for_takes_keys_at_once() {
    let start = Instant::now();
    let mut questions = questions(start);
    assert!(!questions.key(start + MOMENT, false));
    assert!(!questions.key(start + MOMENT * 2, true));
}

#[test]
fn the_guard_ends_with_its_question() {
    let start = Instant::now();
    let mut questions = questions(start);
    questions.opened(start);
    // Its plugin stopped, so it is gone; the next one was asked for.
    assert!(!questions.key(start + MOMENT, false));
    assert!(!questions.key(start + MOMENT * 2, true));
}

#[test]
fn without_a_delay_keys_answer_at_once() {
    let start = Instant::now();
    let mut questions = questions(start);
    questions.set_delay(Duration::ZERO);
    questions.opened(start);
    assert!(questions.wait(start).is_none());
    assert!(!questions.key(start, true));
}

#[test]
fn a_question_waits_for_normal_mode_and_a_still_keyboard() {
    let editor = EditorState::new();
    let mut services = RuntimeServices::bare(PluginHost::new());
    let modal = ModalEngine::new();
    assert!(!may_open(&editor, &modal, &services), "a key just now");
    services.questions.set_delay(Duration::ZERO);
    assert!(may_open(&editor, &modal, &services));
    let typed = |keys: &str| {
        let mut modal = ModalEngine::new();
        for key in keys.chars() {
            let _ = modal.handle_key(
                ruvi_modal::KeyPress::char(key),
                &ScopeContext::new(editor.active_buffer_id()),
            );
        }
        may_open(&editor, &modal, &services)
    };
    assert!(!typed("2"), "a count is half a command");
    assert!(!typed("d"), "an operator too");
    assert!(!typed("\""), "and a key that waits for a register");
    let mut inserting = ModalEngine::new();
    let insert = Action::EnterInsert(ruvi_modal::InsertPos::Before);
    let _ = inserting.execute_action(insert, &mut EditorState::new());
    assert!(!may_open(&editor, &inserting, &services));
}

/// Only the plugin of the window may ask over it, so that no plugin can open
/// one to bring up another question while the user writes.
#[test]
fn over_a_window_only_its_plugin_may_ask_while_a_text_waits_under_it() {
    let mut editor = EditorState::new();
    let mut modal = ModalEngine::new();
    let insert = Action::EnterInsert(ruvi_modal::InsertPos::Before);
    let _ = modal.execute_action(insert, &mut editor);
    let mut services = RuntimeServices::bare(with_views());
    services.questions.set_delay(Duration::ZERO);
    assert_eq!(may_open_over_window(&editor, &modal, &services), None);

    let views = services.plugins.get_mut::<PluginViews>().unwrap();
    views.open("tools", View::default()).unwrap();
    let asks = |services: &RuntimeServices| may_open_over_window(&editor, &modal, services);
    assert_eq!(asks(&services).as_deref(), Some("tools"));
    assert!(!may_open(&editor, &modal, &services), "nobody else");
    services.questions.set_delay(DELAY);
    assert_eq!(asks(&services), None, "a key just now");
}

#[test]
fn no_question_opens_while_the_user_writes_in_the_field_of_a_window() {
    let (editor, modal) = (EditorState::new(), ModalEngine::new());
    let mut services = RuntimeServices::bare(with_views());
    services.questions.set_delay(Duration::ZERO);
    let views = services.plugins.get_mut::<PluginViews>().unwrap();
    views.set_screen(Some((100, 30)));
    let view = View {
        field: Some(ruvi_protocols::plugin::ViewField::default()),
        ..View::default()
    };
    views.open("tools", view).unwrap();
    assert!(may_open(&editor, &modal, &services), "nothing written");
    assert!(services.plugins.handle_paste("code"));
    assert!(!may_open(&editor, &modal, &services));
    assert_eq!(may_open_over_window(&editor, &modal, &services), None);
}

/// A host with the windows of plugins, none open.
pub(crate) fn with_views() -> PluginHost {
    let mut host = PluginHost::new();
    let sizes = ViewSizes::from(&RuviConfig::default().plugin_host);
    host.register(plugin_spec(sizes));
    assert!(host.load(PLUGIN_NAME));
    host
}

fn window_with_a_field() -> View {
    View {
        field: Some(ruvi_protocols::plugin::ViewField::default()),
        ..View::default()
    }
}

/// Services with the windows of plugins, on a screen.
fn on_screen() -> RuntimeServices {
    let mut services = RuntimeServices::bare(with_views());
    views(&mut services).set_screen(Some((100, 30)));
    services
}

fn views(services: &mut RuntimeServices) -> &mut PluginViews {
    services.plugins.get_mut::<PluginViews>().unwrap()
}

#[test]
fn a_window_with_a_field_waits_while_the_user_writes() {
    let mut editor = EditorState::new();
    let mut writing = ModalEngine::new();
    let insert = Action::EnterInsert(ruvi_modal::InsertPos::Before);
    let _ = writing.execute_action(insert, &mut editor);
    let mut services = on_screen();
    let id = views(&mut services)
        .ask("tools", window_with_a_field())
        .unwrap();
    services.questions.set_delay(Duration::ZERO);
    assert!(!show_windows(&editor, &writing, &mut services));
    assert!(!services.plugins.has_focus(), "the file keeps the keys");

    // The plugin can change or close it meanwhile.
    let waiting = views(&mut services);
    waiting.update("tools", id, window_with_a_field()).unwrap();
    assert!(waiting.update("other", id, View::default()).is_err());

    let modal = ModalEngine::new();
    services.questions.set_delay(DELAY);
    assert!(!show_windows(&editor, &modal, &mut services), "a key now");
    services.questions.set_delay(Duration::ZERO);
    assert!(show_windows(&editor, &modal, &mut services));
    assert!(services.plugins.has_focus());
    assert!(!show_windows(&editor, &modal, &mut services), "only once");
}

#[test]
fn over_a_window_of_its_own_a_plugin_may_show_a_field_and_others_wait() {
    let mut editor = EditorState::new();
    let mut writing = ModalEngine::new();
    let insert = Action::EnterInsert(ruvi_modal::InsertPos::Before);
    let _ = writing.execute_action(insert, &mut editor);
    let mut services = on_screen();
    services.questions.set_delay(Duration::ZERO);
    let windows = views(&mut services);
    windows.open("tools", View::default()).unwrap();
    windows.ask("other", window_with_a_field()).unwrap();
    assert!(!show_windows(&editor, &writing, &mut services));
    views(&mut services)
        .ask("tools", window_with_a_field())
        .unwrap();
    assert!(show_windows(&editor, &writing, &mut services));
    assert_eq!(views(&mut services).front_owner(), Some("tools"));
}

#[test]
fn a_waiting_window_goes_away_with_its_plugin_or_when_it_is_closed() {
    let (editor, modal) = (EditorState::new(), ModalEngine::new());
    let mut services = on_screen();
    services.questions.set_delay(Duration::ZERO);
    let windows = views(&mut services);
    let id = windows.ask("tools", window_with_a_field()).unwrap();
    windows.close("tools", id).unwrap();
    windows.ask("gone", window_with_a_field()).unwrap();
    assert!(windows.owners().contains("gone"));
    windows.close_all_of("gone");
    assert!(!show_windows(&editor, &modal, &mut services));
}

#[test]
fn a_field_takes_its_first_input_after_a_pause_once_it_was_seen() {
    let start = Instant::now();
    let mut services = on_screen();
    let windows = views(&mut services);
    windows.open("tools", window_with_a_field()).unwrap();
    assert!(!windows.takes_input(true, DELAY, start), "not seen yet");
    windows.note_front(true, start);
    assert!(!windows.takes_input(true, DELAY, start + MOMENT));
    assert!(!windows.takes_input(false, DELAY, start + DELAY * 2));
    assert!(windows.takes_input(true, DELAY, start + DELAY * 2));
    assert!(windows.takes_input(false, DELAY, start + DELAY * 2 + MOMENT));
}

/// A plugin can't give a window a field in the middle of typing, nor another
/// question in the field it has.
#[test]
fn a_field_that_an_update_adds_or_changes_waits_again() {
    let start = Instant::now();
    let later = start + DELAY;
    let mut services = on_screen();
    let windows = views(&mut services);
    let id = windows.open("tools", View::default()).unwrap();
    windows.note_front(true, start);
    assert!(windows.takes_input(false, DELAY, start), "it has no field");
    let mut view = window_with_a_field();
    for label in ["Name", "Password"] {
        view.field.as_mut().unwrap().label = label.to_owned();
        windows.update("tools", id, view.clone()).unwrap();
        assert!(!windows.takes_input(true, DELAY, later), "{label}");
        windows.note_front(true, start);
        assert!(windows.takes_input(true, DELAY, later), "{label}");
    }
    windows.update("tools", id, view).unwrap();
    assert!(windows.takes_input(false, DELAY, later), "the same field");
}

#[test]
fn a_field_that_was_covered_waits_again() {
    let start = Instant::now();
    let later = start + DELAY;
    let mut services = on_screen();
    let windows = views(&mut services);
    windows.open("tools", window_with_a_field()).unwrap();
    windows.note_front(true, start);
    assert!(windows.takes_input(true, DELAY, later));
    windows.note_front(false, later);
    windows.note_front(true, later);
    assert!(!windows.takes_input(true, DELAY, later + MOMENT));
}

#[test]
fn early_typing_and_pastes_do_not_reach_the_field() {
    let mut services = on_screen();
    views(&mut services)
        .open("tools", window_with_a_field())
        .unwrap();
    let mut editor = EditorState::new();
    let modal = ModalEngine::new();
    let _ = show_windows(&editor, &modal, &mut services);
    let _ = services.questions.answer(KeyPress::char('a'), false);
    assert!(!window_takes_input(&mut services));
    let paste = |services: &mut RuntimeServices, editor: &mut EditorState| {
        crate::app::plugin_ui::editor_takes_paste("code", editor, services)
    };
    assert!(!paste(&mut services, &mut editor), "nor the file");
    assert!(!in_field(&services), "nothing is written");
    services.questions.set_delay(Duration::ZERO);
    assert!(!paste(&mut services, &mut editor));
    assert!(in_field(&services));
}
