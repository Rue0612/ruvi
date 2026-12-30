use super::*;

fn log(blocks: &[(ChatBlockKind, &str)]) -> ChatLog {
    let mut log = ChatLog::default();
    for (id, (kind, text)) in (1..).zip(blocks) {
        log.append(id, *kind, text).unwrap();
    }
    log
}

#[test]
fn warning_is_a_panel_that_reserves_mark_cols() {
    assert!(ChatBlockKind::Warning.is_panel());
    assert_eq!(
        layout_cols::text_col(ChatBlockKind::Warning),
        layout_cols::LEAD_COLS + layout_cols::MARK_COLS
    );
    let chat = log(&[(ChatBlockKind::Warning, "watch out")]);
    let layout = ChatLayout::new(chat.blocks(), 20);
    // Panel pad above, text row, panel pad below.
    assert_eq!(layout.rows.len(), 3);
    assert_eq!(layout.rows[0].kind, ChatRowKind::Pad);
    assert!(matches!(
        layout.rows[1].kind,
        ChatRowKind::Text { first: true, .. }
    ));
    assert_eq!(layout.rows[2].kind, ChatRowKind::Pad);
}

fn answer_pieces<'a>(
    layout: &ChatLayout,
    choices: &'a [DialogChoice],
    want: usize,
) -> Vec<(bool, &'a str)> {
    layout
        .rows
        .iter()
        .filter_map(|r| match r.kind {
            ChatRowKind::Answer {
                index,
                first,
                start,
                end,
            } if index == want => Some((first, &choices[want].label[start..end])),
            _ => None,
        })
        .collect()
}

#[test]
fn answer_choices_shrink_gap_before_wrapping_at_narrow_widths() {
    let mut chat = log(&[(ChatBlockKind::Permission, "Run command?")]);
    let short_choices = vec![
        DialogChoice::new("Deny", Some('d')),
        DialogChoice::new("Allow once", Some('y')),
    ];
    chat.set_answers(1, short_choices.clone()).unwrap();
    // wide (gap 2) needs width 15; compact (gap 1) needs width 14.
    assert_eq!(layout_cols::answer_key_gap(&short_choices, 15), 2);
    assert_eq!(layout_cols::answer_key_gap(&short_choices, 14), 1);
    let compact = ChatLayout::new(chat.blocks(), 14);
    assert_eq!(
        compact
            .rows
            .iter()
            .filter(|r| matches!(r.kind, ChatRowKind::Answer { .. }))
            .count(),
        2
    );

    // At width 13 (room = 11), "Allow once" wraps across two rows.
    let wrapped = ChatLayout::new(chat.blocks(), 13);
    assert_eq!(
        answer_pieces(&wrapped, &short_choices, 1),
        vec![(true, "Allow"), (false, "once")]
    );

    // 40-char labels wrap cleanly at 20, 30, and 40 columns.
    let long_label = "Allow running this shell command one tim";
    assert_eq!(long_label.len(), 40);
    let long_choices = vec![
        DialogChoice::new("Deny this command and cancel the request", Some('d')),
        DialogChoice::new(long_label, Some('y')),
    ];
    chat.set_answers(1, long_choices.clone()).unwrap();
    for width in [20u16, 30, 40] {
        let layout = ChatLayout::new(chat.blocks(), width);
        for (idx, choice) in long_choices.iter().enumerate() {
            let pieces = answer_pieces(&layout, &long_choices, idx);
            assert!(
                pieces.len() >= 2,
                "40-char label should wrap at width {width}"
            );
            assert!(pieces[0].0 && pieces[1..].iter().all(|(f, _)| !f));
            let joined = pieces.iter().map(|(_, s)| *s).collect::<Vec<_>>().join(" ");
            assert_eq!(joined, choice.label, "width {width} preserves all words");
        }
    }
}
