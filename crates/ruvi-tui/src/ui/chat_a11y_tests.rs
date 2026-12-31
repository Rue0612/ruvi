use std::collections::{BTreeMap, BTreeSet};

use ruvi_core::chat::{ChatBlockKind, ChatLayout, ChatLog, ChatView};
use ruvi_core::layout::Rect;
use ruvi_core::overlays::DialogChoice;

use super::*;
use crate::tui::FrameSerializer;
use crate::ui::chat_card::ChatCardState;

#[test]
fn narrow_question_card_wraps_40_char_choices_without_lockout() {
    let choices = vec![
        DialogChoice::new("Deny running this shell command right now", Some('d')),
        DialogChoice::new("Allow running this shell command one time", Some('y')),
    ];
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::Permission, "Allow shell?")
        .unwrap();
    log.set_answers(1, choices.clone()).unwrap();
    let theme = UiTheme::default();
    for width in [20u16, 30, 40] {
        let height = 20;
        let layout = ChatLayout::new(log.blocks(), width);
        let mut view = ChatView::default();
        view.settle(&layout, height);
        let mut grid = CellGrid::new(width, height);
        let area = Rect {
            row: 0,
            col: 0,
            width,
            height,
        };
        let cards = BTreeMap::from([(
            0usize,
            ChatCard {
                choices: &choices,
                state: ChatCardState::Choosing(1),
            },
        )]);
        let frame = ChatFrame {
            blocks: log.blocks(),
            layout: &layout,
            view: &view,
            matches: &BTreeMap::new(),
            marked: &BTreeSet::new(),
            tasks: &BTreeMap::new(),
            task_keys: &ChatTaskKeys::default(),
            cards: &cards,
        };
        render_chat(&mut grid, area, &frame, &theme);
        let all_rows: Vec<String> = (0..height).map(|r| grid.row_text(r)).collect();
        assert!(
            all_rows
                .iter()
                .all(|r| !r.contains("Widen the window to answer")),
            "must not show HINT_NARROW at width {width}: {all_rows:?}"
        );
        // Both shortcut keys remain visible on their answer's first row.
        for (idx, key_ch) in [(0usize, "d"), (1, "y")] {
            let row_idx = layout
                .rows
                .iter()
                .position(|r| {
                    matches!(
                        r.kind,
                        ChatRowKind::Answer {
                            index,
                            first: true,
                            ..
                        } if index == idx
                    )
                })
                .expect("first row of answer");
            let screen_row = u16::try_from(row_idx - view.top).unwrap();
            assert!(
                grid.row_text(screen_row).contains(key_ch),
                "width {width} row {screen_row} missing shortcut {key_ch}: {:?}",
                grid.row_text(screen_row)
            );
        }
        // Every wrapped row of the chosen answer (index 1) has dialog_selected_bg.
        let chosen_rows: Vec<u16> = layout
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| matches!(row.kind, ChatRowKind::Answer { index: 1, .. }))
            .map(|(r, _)| u16::try_from(r - view.top).unwrap())
            .collect();
        assert!(chosen_rows.len() >= 2, "width {width} wraps choice 1");
        for &r in &chosen_rows {
            assert_eq!(
                grid.get(r, LEAD_COLS + 2).unwrap().bg,
                theme.dialog_selected_bg
            );
        }
        // Hardware cursor tracks the first row of the active choice.
        assert_eq!(chat_cursor(area, &frame), Some((chosen_rows[0], LEAD_COLS)));
    }
}

#[test]
fn warning_block_emits_panel_bar_bold_bang_and_distinct_no_color_structure() {
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::Agent, "normal agent text")
        .unwrap();
    log.append(2, ChatBlockKind::Warning, "disk almost full")
        .unwrap();
    log.append(3, ChatBlockKind::Notice, "info notice").unwrap();
    let theme = UiTheme::default();
    let layout = ChatLayout::new(log.blocks(), 32);
    let mut view = ChatView::default();
    view.settle(&layout, 10);
    let mut grid = CellGrid::new(32, 10);
    let area = Rect {
        row: 0,
        col: 0,
        width: 32,
        height: 10,
    };
    let frame = ChatFrame {
        blocks: log.blocks(),
        layout: &layout,
        view: &view,
        matches: &BTreeMap::new(),
        marked: &BTreeSet::new(),
        tasks: &BTreeMap::new(),
        task_keys: &ChatTaskKeys::default(),
        cards: &BTreeMap::new(),
    };
    // Select block 0 so block 1 (Warning) is unselected and uses chat_panel_bg.
    render_chat(&mut grid, area, &frame, &theme);
    // Row 0: Agent; Row 1: Gap; Row 2: Warning Pad; Row 3: Warning Text; Row 4: Warning Pad.
    assert_eq!(grid.row_text(3).trim_end(), "▎ ! disk almost full");
    let bar = grid.get(3, 0).unwrap();
    assert_eq!(grid.resolve_grapheme(&bar.grapheme), PANEL_BAR);
    assert_eq!(bar.fg, theme.plugin_fg(PluginRole::Warn));
    assert_eq!(bar.bg, theme.chat_panel_bg());
    let bang = grid.get(3, LEAD_COLS).unwrap();
    assert_eq!(grid.resolve_grapheme(&bang.grapheme), WARN_MARK);
    assert!(bang.modifiers.contains(CellModifiers::BOLD));
    assert_eq!(bang.fg, theme.plugin_fg(PluginRole::Warn));

    // Under NO_COLOR, Warning still renders panel bar and bold `!`, distinct from Agent/Notice.
    let mut no_color = FrameSerializer::with_no_color(true);
    let nc = String::from_utf8_lossy(no_color.serialize(&grid)).into_owned();
    assert!(!nc.contains("\x1b[38;"));
    assert!(!nc.contains("\x1b[48;"));
    assert!(nc.contains(PANEL_BAR));
    assert!(nc.contains("\x1b[1m!"));
    assert!(nc.contains("disk almost full"));
}
