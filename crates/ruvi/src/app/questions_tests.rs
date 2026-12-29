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
