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

#[test]
fn copying_puts_the_notes_in_the_register() {
    let (mut editor, mut modal) = (EditorState::new(), ModalEngine::new());
    let config = RuviConfig::default();
    let end = an_end();
    let mut answer = |resolution, editor: &mut EditorState| {
        answer_end(&end, resolution, editor, &mut modal, &config);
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
