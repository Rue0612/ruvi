use super::*;
use crate::external_plugins::review_pull::tests::{GITHUB, rig};

/// The text of a pull request of one review more, open in a tab.
fn opened(editor: &mut EditorState) -> Editing {
    let mut rig = rig(GITHUB);
    let (review, _) = rig.asked("review.finish", "");
    let (text, planned) = rig.ui.text_to_edit(review).unwrap();
    let buffer = editor.add_unsaved(&text);
    editor.set_returned_draft(buffer);
    editor.tab_split_active();
    editor.switch_buffer(buffer);
    Editing {
        buffer,
        review,
        planned,
    }
}

/// Each text that is open goes back to its own question.
#[test]
fn every_text_that_was_written_counts() {
    let mut editor = EditorState::new();
    let mut texts: Vec<_> = (0..3).map(|_| opened(&mut editor)).collect();
    let buffers: Vec<_> = texts.iter().map(|open| open.buffer).collect();
    assert!(ended(&mut editor, &mut texts).is_none());
    for &buffer in &buffers[..2] {
        editor.go_to_tab_of(buffer);
        editor.save_active(None, false).unwrap();
    }
    editor.close_file(buffers[2]);
    let mut next = || ended(&mut editor, &mut texts).map(|(open, by_w)| (open.buffer, by_w));
    assert_eq!(next(), Some((buffers[0], true)));
    assert_eq!(next(), Some((buffers[1], true)));
    assert_eq!(next(), Some((buffers[2], false)));
    assert_eq!(next(), None);
}

/// What the user typed there is still in it.
#[test]
fn editing_again_goes_to_the_text_that_is_open() {
    let mut editor = EditorState::new();
    let first = editor.active_buffer_id();
    let mut services = RuntimeServices::bare(PluginHost::new());
    let text = opened(&mut editor);
    let (buffer, review) = (text.buffer, text.review);
    services.pull_texts.push(text);
    editor.go_to_tab_of(first);
    open(review, &mut editor, &mut services);
    assert_eq!(editor.active_buffer_id(), buffer);
    assert_eq!(services.pull_texts.len(), 1);
}
