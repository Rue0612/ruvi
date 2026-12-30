//! `ui/confirm` while the user has a text in the plugin's text box.

use ruvi_protocols::plugin::View;

use super::*;
use crate::PluginViews;
use crate::app::plugin_ui::tick;
use crate::app::questions::tests::with_views;

// Why: a question must not interrupt a half-written message (decision 0044).
#[test]
fn ui_confirm_waits_until_the_text_box_is_not_being_written_in() {
    let mut rig = Rig::start(
        r#"{"jsonrpc":"2.0","id":7,"method":"ui/confirm","params":{"title":"Run?","message":"Run the tests?","choices":[{"id":"yes","label":"Yes"},{"id":"no","label":"No"}]}}"#,
        false,
    );
    rig.until(|rig| rig.externals.plugin_ui().confirms.pending_len() == 1);
    rig.open_text_box();
    let press = |externals: &mut Externals, code, editor: &mut EditorState| {
        let key = KeyPress::new(code, KeyModifiers::default());
        assert!(externals.plugin_ui_mut().input_key(key, editor, true));
    };
    press(&mut rig.externals, KeyCode::Char('2'), &mut rig.editor);
    let mut services = RuntimeServices::bare(with_views());
    services.questions.set_delay(Duration::ZERO);
    services.externals = Some(rig.externals);
    let _ = tick(&mut rig.editor, &rig.modal, &mut services);
    assert!(rig.editor.dialog().is_none(), "the box holds a text");

    // Over a window of the plugin, which has the keys, its question opens.
    for (owner, asks) in [("other", false), ("ui", true)] {
        let views = services.plugins.get_mut::<PluginViews>().unwrap();
        let window = views.open(owner, View::default()).unwrap();
        let _ = tick(&mut rig.editor, &rig.modal, &mut services);
        assert_eq!(rig.editor.dialog().is_some(), asks, "{owner}");
        let views = services.plugins.get_mut::<PluginViews>().unwrap();
        views.close(owner, window).unwrap();
        let _ = tick(&mut rig.editor, &rig.modal, &mut services);
        assert!(rig.editor.dialog().is_none(), "{owner}: the text again");
        let ui = services.externals.as_ref().unwrap().plugin_ui();
        assert_eq!(ui.confirms.pending_len(), 1, "{owner}: it still waits");
    }

    let externals = services.externals.as_mut().unwrap();
    press(externals, KeyCode::Backspace, &mut rig.editor);
    let _ = tick(&mut rig.editor, &rig.modal, &mut services);
    assert!(rig.editor.dialog().is_some(), "the box is empty");
}
