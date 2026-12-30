use std::collections::{BTreeMap, BTreeSet};

use ruvi_core::chat::{ChatBlockKind, ChatLayout, ChatLog, ChatMatch, ChatView};
use ruvi_core::layout::Rect;
use ruvi_core::overlays::DialogChoice;

use super::*;
use crate::ui::chat_card::ChatCardState;
use crate::ui::render::contrast::{LEAST_CONTRAST, contrast};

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
    let grid = draw_themed(log, view, (width, height), matches, &theme);
    (grid, theme)
}

fn draw_themed(
    log: &ChatLog,
    view: ChatView,
    (width, height): (u16, u16),
    matches: &BTreeMap<usize, Vec<ChatMatch>>,
    theme: &UiTheme,
) -> CellGrid {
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
        tasks: &BTreeMap::new(),
        task_keys: &ChatTaskKeys::default(),
        blocks: log.blocks(),
        layout: &layout,
        view: &view,
        matches,
    };
    render_chat(&mut grid, area, &frame, theme);
    grid
}

#[test]
fn panels_have_a_bar_and_plain_blocks_an_indent() {
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::User, "hi").unwrap();
    log.append(2, ChatBlockKind::Tool, "Edit src/lib.rs")
        .unwrap();
    let (grid, theme) = draw(&log, ChatView::default(), 30, 6);
    assert_eq!(grid.row_text(1).trim_end(), "▎ hi");
    assert_eq!(grid.row_text(4).trim_end(), "  ∵ Edit src/lib.rs");
    assert_eq!(
        grid.get(1, 0).unwrap().fg,
        theme.plugin_fg(PluginRole::Info)
    );
    assert!(
        grid.get(1, 2)
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );
    assert!(
        grid.get(1, 0)
            .unwrap()
            .modifiers
            .contains(CellModifiers::MARKED)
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
    assert_eq!(grid.row_text(0).trim_end(), "▎ ● [2Jboom");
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
    assert_eq!(grid.get(0, 4).unwrap().bg, theme.cursearch_bg);
    assert_eq!(grid.get(0, 17).unwrap().bg, theme.search_bg);
    assert_eq!(grid.get(0, 10).unwrap().bg, theme.chat_selected_bg());

    let cur_mods = grid.get(0, 4).unwrap().modifiers;
    assert!(cur_mods.contains(CellModifiers::MARKED | CellModifiers::MARKED_SUBTLE));
    let other_mods = grid.get(0, 17).unwrap().modifiers;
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
    assert_eq!(grid.row_text(0).trim_end(), "▎ ● a<U+202E>b");
    assert_eq!(grid.get(0, 5).unwrap().fg, theme.diagnostic_error_fg);
    assert_eq!(grid.get(0, 5).unwrap().bg, theme.diagnostic_error_bg);
    assert_eq!(grid.get(0, 13).unwrap().fg, theme.fg);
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
        tasks: &BTreeMap::new(),
        task_keys: &ChatTaskKeys::default(),
        marked: &marked,
        blocks: log.blocks(),
        layout: &layout,
        view: &view,
        matches: &BTreeMap::new(),
    };
    render_chat(&mut grid, area, &frame, &theme);

    assert_eq!(grid.row_text(1).trim_end(), "█ reply to me");
    let mark_cell = grid.get(1, 0).unwrap();
    assert_eq!(grid.resolve_grapheme(&mark_cell.grapheme), MARK_BAR);
    assert_eq!(mark_cell.fg, theme.plugin_fg(PluginRole::Warn));
    assert!(
        grid.get(1, 2)
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );
    // Unselected plain block has no bar and non-bold text.
    assert_eq!(grid.row_text(4).trim_end(), "  ● unselected");
    assert_eq!(grid.get(4, 4).unwrap().modifiers, CellModifiers::NONE);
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

/// A waiting question of `kind`, the user choosing its first answer.
fn waiting(kind: ChatBlockKind, width: u16) -> (CellGrid, UiTheme) {
    let choices = [
        DialogChoice::new("Deny", Some('d')),
        DialogChoice::new("Allow once", Some('y')),
    ];
    let mut log = ChatLog::default();
    log.append(1, kind, "Allow Write?\nCHANGELOG.md").unwrap();
    log.set_answers(1, choices.to_vec()).unwrap();
    let card = ChatCard {
        choices: &choices,
        state: ChatCardState::Choosing(0),
    };
    let theme = UiTheme::default();
    let layout = ChatLayout::new(log.blocks(), width);
    let mut grid = CellGrid::new(width, 12);
    let area = Rect {
        row: 0,
        col: 0,
        width,
        height: 12,
    };
    let frame = ChatFrame {
        marked: &BTreeSet::new(),
        cards: &BTreeMap::from([(0, card)]),
        tasks: &BTreeMap::new(),
        task_keys: &ChatTaskKeys::default(),
        blocks: log.blocks(),
        layout: &layout,
        view: &ChatView::default(),
        matches: &BTreeMap::new(),
    };
    render_chat(&mut grid, area, &frame, &theme);
    (grid, theme)
}

#[test]
fn a_permission_that_waits_is_one_block_with_its_answers_as_rows() {
    let (grid, theme) = waiting(ChatBlockKind::Permission, 40);
    let rows: Vec<_> = (0..12)
        .map(|r| grid.row_text(r).trim_end().to_owned())
        .collect();
    let expected = [
        "▎",
        "▎ ▲ Allow Write?",
        "▎",
        "▎ CHANGELOG.md",
        "▎",
        "▎ d  Deny",
        "▎ y  Allow once",
        "▎",
        "▎ j/k move   Enter choose   Esc back",
        "▎",
    ];
    assert_eq!(rows[..10], expected, "{rows:?}");
    let warn = theme.plugin_fg(PluginRole::Warn);
    assert_eq!(grid.get(1, 0).unwrap().fg, warn);
    assert_eq!(grid.get(1, 4).unwrap().fg, warn);
    // The chosen answer's whole row, with the bar of a selected row.
    for col in [1, 39] {
        assert_eq!(grid.get(5, col).unwrap().bg, theme.dialog_selected_bg);
    }
    assert_eq!(grid.get(5, 0).unwrap().fg, theme.float_border_fg);
    assert_ne!(grid.get(6, 39).unwrap().bg, theme.dialog_selected_bg);
}

#[test]
fn an_ordinary_question_is_gray_and_a_narrow_permission_keeps_its_title() {
    let (grid, theme) = waiting(ChatBlockKind::Question, 40);
    assert_eq!(grid.row_text(1).trim_end(), "▎ Allow Write?");
    assert_eq!(grid.get(1, 0).unwrap().fg, theme.gutter_fg);
    assert_eq!(grid.get(1, 2).unwrap().fg, theme.fg);

    let (grid, _) = waiting(ChatBlockKind::Permission, 14);
    let text: String = (0..12).map(|r| grid.row_text(r)).collect();
    assert!(text.contains("▲ Allow"), "{text}");
    assert!(text.contains("Write?"), "{text}");
}

#[test]
fn letters_of_a_match_read_when_the_theme_leaves_them_to_the_text() {
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::Agent, "count words").unwrap();
    let found = ChatMatch {
        block: 0,
        start: 0,
        end: 5,
        current: false,
    };
    let theme = UiTheme {
        search_fg: None,
        search_bg: Color::Rgb(241, 237, 226),
        ..UiTheme::default()
    };
    let matches = BTreeMap::from([(0, vec![found])]);
    let grid = draw_themed(&log, ChatView::default(), (40, 2), &matches, &theme);
    let cell = grid.get(0, 4).unwrap();
    assert_eq!(cell.bg, theme.search_bg);
    assert!(contrast(cell.fg, cell.bg).unwrap() >= LEAST_CONTRAST);
    assert!(cell.modifiers.contains(CellModifiers::BOLD));
}
