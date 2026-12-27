//! Finishing a review tells the services about the open files it saved.

use super::*;
use crate::app::review::run_command;
use crate::plugin::PluginEvent;

// Why: without it the file watcher takes the save for someone else's change
// and reads the file again, which drops the undo history (decision 0063).
#[test]
fn finishing_a_review_reports_each_open_file_it_saved() {
    let request = r#"{"jsonrpc":"2.0","id":7,"method":"review/propose","params":{"changes":[{"path":"{file}","edits":[{"start":{"line":0,"col":0},"end":{"line":0,"col":3},"text":"ONE"}]}]}}"#;
    let mut rig = Rig::start(request, false);
    let path = rig.root.join(SOURCE_FILE);
    let id = rig.editor.open_file(&path).unwrap();
    rig.editor.pin(id);
    rig.until(|rig| {
        !rig.externals
            .plugin_ui()
            .reviews
            .store()
            .sessions()
            .is_empty()
    });
    let mut services = RuntimeServices::bare(crate::PluginHost::new());
    let ui = rig.externals.plugin_ui_mut();
    ui.reviews.store_mut().active_mut().unwrap().accept_file();
    let review = ui.reviews.store().active().unwrap().id;
    let tab = ui.reviews.tab_of(review).unwrap();
    assert!(rig.editor.switch_tab(tab));
    services.externals = Some(rig.externals);

    let config = RuviConfig::default();
    let (editor, modal) = (&mut rig.editor, &mut rig.modal);
    run_command(
        review_actions::FINISH,
        editor,
        modal,
        &mut services,
        &config,
    );
    assert_eq!(modal.status_message(), None);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "ONE\ntwo\n");
    let told = |event: &PluginEvent| matches!(event, PluginEvent::BufWritePost { buffer, .. } if *buffer == id);
    assert_eq!(services.plugin_events.iter().filter(|e| told(e)).count(), 1);
}
