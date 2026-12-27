use std::collections::BTreeMap;

use ruvi_core::chat::{ChatBlockKind, ChatLayout, ChatLog, ChatMatch, ChatView};
use ruvi_core::layout::Rect;

use super::*;

fn draw(log: &ChatLog, view: ChatView, width: u16, height: u16) -> (CellGrid, UiTheme) {
    draw_found(log, view, (width, height), &BTreeMap::new())
}

fn draw_found(
    log: &ChatLog,
    view: ChatView,
    (width, height): (u16, u16),
    matches: &BTreeMap<usize, Vec<ChatMatch>>,
) -> (CellGrid, UiTheme) {
    let theme = UiTheme::default();
    let layout = ChatLayout::new(log.blocks(), width);
    let mut view = view;
    view.settle(&layout, height);
    let mut grid = CellGrid::new(width, height);
    let area = Rect {
        row: 0,
        col: 0,
        width,
        height,
    };
    let frame = ChatFrame {
        marked: &std::collections::BTreeSet::new(),
        cards: &BTreeMap::new(),
        blocks: log.blocks(),
        layout: &layout,
        view: &view,
        matches,
    };
    render_chat(&mut grid, area, &frame, &theme);
    (grid, theme)
}

#[test]
fn panels_have_a_bar_and_plain_blocks_an_indent() {
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::User, "hi").unwrap();
    log.append(2, ChatBlockKind::Tool, "Edit src/lib.rs")
        .unwrap();
    let (grid, theme) = draw(&log, ChatView::default(), 30, 6);
    assert_eq!(grid.row_text(1).trim_end(), "▎❯hi");
    assert_eq!(grid.row_text(4).trim_end(), "  ∵ Edit src/lib.rs");
    assert_eq!(
        grid.get(1, 0).unwrap().fg,
        theme.plugin_fg(PluginRole::Info)
    );
    assert_eq!(
        grid.resolve_grapheme(&grid.get(1, 1).unwrap().grapheme),
        SELECTION_GLYPH
    );
    assert_eq!(grid.get(1, 1).unwrap().fg, theme.dialog_key_fg);
    assert!(
        grid.get(1, 1)
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );
    assert_eq!(
        grid.get(1, 5).unwrap().bg,
        theme.chat_selected_bg(),
        "selected block"
    );
    assert_eq!(grid.get(4, 2).unwrap().fg, theme.plugin_fg(PluginRole::Key));
}

#[test]
fn a_panel_not_selected_uses_the_panel_background() {
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::Review, "Review 1").unwrap();
    log.append(2, ChatBlockKind::Agent, "ok").unwrap();
    let (grid, theme) = draw(&log, ChatView::following(), 30, 6);
    assert_eq!(grid.get(1, 10).unwrap().bg, theme.chat_panel_bg());
    assert!(
        grid.get(1, 2)
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );
}

#[test]
fn plugin_text_cannot_draw_escapes() {
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::Agent, "\x1b[2Jboom").unwrap();
    let (grid, _) = draw(&log, ChatView::default(), 30, 2);
    assert_eq!(grid.row_text(0).trim_end(), "❯ [2Jboom");
}

#[test]
fn search_matches_use_the_search_colors() {
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::Agent, "count words, count lines")
        .unwrap();
    let found = |start, end, current| ChatMatch {
        block: 0,
        start,
        end,
        current,
    };
    let matches = BTreeMap::from([(0, vec![found(0, 5, true), found(13, 18, false)])]);
    let (grid, theme) = draw_found(&log, ChatView::default(), (40, 2), &matches);
    assert_eq!(grid.get(0, 2).unwrap().bg, theme.cursearch_bg);
    assert_eq!(grid.get(0, 15).unwrap().bg, theme.search_bg);
    assert_eq!(grid.get(0, 8).unwrap().bg, theme.chat_selected_bg());

    let cur_mods = grid.get(0, 2).unwrap().modifiers;
    assert!(cur_mods.contains(CellModifiers::MARKED | CellModifiers::MARKED_SUBTLE));
    let other_mods = grid.get(0, 15).unwrap().modifiers;
    assert!(other_mods.contains(CellModifiers::MARKED_SUBTLE));
    assert!(!other_mods.contains(CellModifiers::MARKED));
}

#[test]
fn chat_search_matches_emit_distinct_sgr_under_no_color() {
    use crate::tui::FrameSerializer;

    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::Agent, "alpha beta alpha")
        .unwrap();
    let found = |start, end, current| ChatMatch {
        block: 0,
        start,
        end,
        current,
    };
    let matches = BTreeMap::from([(0, vec![found(0, 5, true), found(11, 16, false)])]);
    let (grid, _) = draw_found(&log, ChatView::default(), (30, 2), &matches);

    let mut no_color = FrameSerializer::with_no_color(true);
    let nc_out = String::from_utf8_lossy(no_color.serialize(&grid)).into_owned();
    assert!(!nc_out.contains("\x1b[38;"), "{nc_out:?}");
    assert!(!nc_out.contains("\x1b[48;"), "{nc_out:?}");
    assert!(!nc_out.contains("\x1b[58;"), "{nc_out:?}");
    let first_alpha = nc_out.find("alpha").expect("current match");
    let beta = nc_out.find("beta").expect("gap text");
    let second_alpha = nc_out[beta..].find("alpha").expect("other match") + beta;
    let cur_seg = &nc_out[..first_alpha];
    let other_seg = &nc_out[beta..second_alpha];
    assert!(
        cur_seg.contains("\x1b[7m"),
        "current match needs REVERSE: {cur_seg:?}"
    );
    assert!(
        cur_seg.contains("\x1b[4m"),
        "current match needs UNDERLINE: {cur_seg:?}"
    );
    assert!(
        other_seg.contains("\x1b[4m"),
        "other match needs UNDERLINE: {other_seg:?}"
    );
    assert!(
        !other_seg.contains("\x1b[7m"),
        "other match must not be REVERSE: {other_seg:?}"
    );

    let mut color = FrameSerializer::with_no_color(false);
    let color_out = String::from_utf8_lossy(color.serialize(&grid)).into_owned();
    assert!(
        !color_out.contains("\x1b[7m"),
        "color mode must omit REVERSE: {color_out:?}"
    );
    assert!(
        !color_out.contains("\x1b[4m"),
        "color mode must omit UNDERLINE: {color_out:?}"
    );
}

#[test]
fn invisible_characters_show_their_code_in_the_error_colors() {
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::Agent, "a\u{202E}b").unwrap();
    let (grid, theme) = draw(&log, ChatView::default(), 30, 2);
    assert_eq!(grid.row_text(0).trim_end(), "❯ a<U+202E>b");
    assert_eq!(grid.get(0, 3).unwrap().fg, theme.diagnostic_error_fg);
    assert_eq!(grid.get(0, 3).unwrap().bg, theme.diagnostic_error_bg);
    assert_eq!(grid.get(0, 11).unwrap().fg, theme.fg);
}

#[test]
fn marked_selected_block_keeps_mark_bar_and_focus_glyph_distinct() {
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::User, "reply to me").unwrap();
    log.append(2, ChatBlockKind::Agent, "unselected").unwrap();
    let theme = UiTheme::default();
    let layout = ChatLayout::new(log.blocks(), 30);
    let mut view = ChatView::default();
    view.settle(&layout, 8);
    let mut grid = CellGrid::new(30, 8);
    let area = Rect {
        row: 0,
        col: 0,
        width: 30,
        height: 8,
    };
    let marked = BTreeSet::from([0usize]);
    let frame = ChatFrame {
        cards: &BTreeMap::new(),
        marked: &marked,
        blocks: log.blocks(),
        layout: &layout,
        view: &view,
        matches: &BTreeMap::new(),
    };
    render_chat(&mut grid, area, &frame, &theme);

    assert_eq!(grid.row_text(1).trim_end(), "█❯reply to me");
    let mark_cell = grid.get(1, 0).unwrap();
    assert_eq!(grid.resolve_grapheme(&mark_cell.grapheme), MARK_BAR);
    assert_eq!(mark_cell.fg, theme.plugin_fg(PluginRole::Warn));
    let focus_cell = grid.get(1, 1).unwrap();
    assert_eq!(grid.resolve_grapheme(&focus_cell.grapheme), SELECTION_GLYPH);
    assert_eq!(focus_cell.fg, theme.dialog_key_fg);
    assert!(focus_cell.modifiers.contains(CellModifiers::BOLD));
    assert!(
        grid.get(1, 2)
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );
    // Unselected plain block has no marker glyph and non-bold text.
    assert_eq!(grid.row_text(4).trim_end(), "  unselected");
    assert_eq!(grid.get(4, 2).unwrap().modifiers, CellModifiers::NONE);
}

#[test]
fn narrow_chat_area_does_not_panic() {
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::User, "hi").unwrap();
    log.append(2, ChatBlockKind::Tool, "Edit").unwrap();
    for width in [0, 1, 2, 3, 10] {
        let _ = draw(&log, ChatView::default(), width, 6);
    }
}

#[test]
fn narrow_question_card_wraps_40_char_choices_without_lockout() {
    use ruvi_core::overlays::DialogChoice;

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
    use crate::tui::FrameSerializer;

    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::Agent, "normal agent text")
        .unwrap();
    log.append(2, ChatBlockKind::Warning, "disk almost full")
        .unwrap();
    log.append(3, ChatBlockKind::Notice, "info notice").unwrap();
    // Select block 0 so block 1 (Warning) is unselected and uses chat_panel_bg.
    let (grid, theme) = draw(&log, ChatView::default(), 32, 10);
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
