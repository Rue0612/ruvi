use super::*;
use crate::external_plugins::pull_read::tests::an_end;

#[test]
fn the_number_and_the_base_are_read() {
    assert_eq!(parse("426"), Some((426, None)));
    assert_eq!(parse(" #426  dev "), Some((426, Some("dev".to_owned()))));
    for wrong in ["", "main", "0", "-1", "+1", "4 a b", "99999999999", "##4"] {
        assert_eq!(parse(wrong), None, "{wrong}");
    }
}

#[test]
fn the_end_shows_the_notes_and_what_was_not_read() {
    let dialog = end_dialog(&an_end());
    assert_eq!(dialog.title, "Reading #426");
    assert_eq!(
        dialog.body[0],
        "✓ 1 looks good · ✗ 1 needs a change · 1 not read"
    );
    assert!(dialog.body.contains(&"src/a.rs:1: say why".to_owned()));
    let labels: Vec<_> = dialog.choices.iter().map(|c| &*c.label).collect();
    assert_eq!(
        labels,
        ["Copy the notes", "Open it on GitHub", "Keep reading"]
    );

    let mut read = an_end();
    read.notes.clear();
    read.tally.pending = 0;
    let dialog = end_dialog(&read);
    assert_eq!(dialog.title, "You read #426");
    assert_eq!(dialog.choices[0].label, "Open it on GitHub");
}

/// Sending is offered only when a plugin does it, and is never one key away
/// from GitHub.
#[test]
fn the_notes_can_go_to_github_when_a_plugin_sends_them() {
    let first = |way| {
        let end = ReadingEnd {
            comment_way: way,
            ..an_end()
        };
        let dialog = end_dialog(&end);
        (dialog.choices[0].label.clone(), dialog.body.last().cloned())
    };
    let (label, last) = first(CommentWay::Plugin("gh".to_owned()));
    assert_eq!(label, "Send the notes to GitHub…");
    assert_eq!(last.as_deref(), Some(NOTHING_SENT_YET));
    for (way, says) in [
        (CommentWay::Nobody, NOTHING_SENT),
        (CommentWay::Sent, SENT),
        (CommentWay::TooLong, TOO_LONG),
    ] {
        let (label, last) = first(way);
        assert_eq!(label, "Copy the notes");
        assert_eq!(last.as_deref(), Some(says));
    }
    let end = ReadingEnd {
        comment_way: CommentWay::Plugin("gh".to_owned()),
        ..an_end()
    };
    let (mut editor, mut modal) = (EditorState::new(), ModalEngine::new());
    let mut services = RuntimeServices::bare(PluginHost::new());
    let config = RuviConfig::default();
    let chosen = DialogResolution::Chosen(0);
    answer_end(end, chosen, &mut editor, &mut modal, &config, &mut services);
    assert_eq!(editor.dialog().unwrap().title, "Comment on #426");
}

#[test]
fn copying_puts_the_notes_in_the_register() {
    let (mut editor, mut modal) = (EditorState::new(), ModalEngine::new());
    let config = RuviConfig::default();
    let end = an_end();
    let mut services = RuntimeServices::bare(PluginHost::new());
    let mut answer = |resolution, editor: &mut EditorState| {
        answer_end(
            end.clone(),
            resolution,
            editor,
            &mut modal,
            &config,
            &mut services,
        );
        editor
            .registers()
            .get(RegisterName::ClipboardPlus)
            .map(|entry| entry.text.clone())
    };
    let cancelled = DialogResolution::Cancelled { fallback_choice: 2 };
    assert_eq!(answer(cancelled, &mut editor), None);
    let copied = answer(DialogResolution::Chosen(0), &mut editor);
    assert_eq!(copied, Some(end.text()));
}
