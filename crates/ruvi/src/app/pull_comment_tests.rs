use super::*;
use crate::external_plugins::pull_read::tests::an_end;

fn end_with(way: CommentWay) -> ReadingEnd {
    ReadingEnd {
        comment_way: way,
        ..an_end()
    }
}

fn sendable() -> ReadingEnd {
    end_with(CommentWay::Plugin("ruvi-github".to_owned()))
}

/// All of it shows, and a stray Enter sends nothing.
#[test]
fn the_question_shows_where_it_goes_and_every_line() {
    let end = sendable();
    let dialog = question(&end).unwrap();
    assert_eq!(dialog.title, "Comment on #426");
    assert!(dialog.body.contains(&"To: github.com/o/r, #426".to_owned()));
    assert!(dialog.body.contains(&"Sent by: ruvi-github".to_owned()));
    for line in end.comment().lines().filter(|line| !line.is_empty()) {
        assert!(dialog.body.contains(&line.to_owned()), "{line}");
    }
    assert_eq!(dialog.selected, BACK);
    assert!(dialog.choices[SEND].approve);
    assert_eq!(question(&end_with(CommentWay::Nobody)), None);
}

#[test]
fn only_the_yes_sends_and_the_other_answer_goes_back() {
    let (mut editor, mut modal) = (EditorState::new(), ModalEngine::new());
    let mut services = RuntimeServices::bare(PluginHost::new());
    let mut answer = |resolution| {
        super::answer(
            sendable(),
            resolution,
            &mut editor,
            &mut modal,
            &mut services,
        );
        let title = editor.dialog().map(|dialog| dialog.title.clone());
        (title, modal.status_message().map(str::to_owned))
    };
    let cancelled = DialogResolution::Cancelled {
        fallback_choice: BACK,
    };
    assert_eq!(answer(cancelled), (None, None));
    let (title, said) = answer(DialogResolution::Chosen(BACK));
    assert_eq!((title.as_deref(), said), (Some("Reading #426"), None));
}
