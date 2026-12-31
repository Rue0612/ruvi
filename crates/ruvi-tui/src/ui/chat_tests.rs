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

/// A waiting question of `kind`, the user choosing its first answer.
fn waiting(kind: ChatBlockKind, width: u16) -> (CellGrid, UiTheme) {
    let theme = UiTheme::default();
    let grid = card_in(kind, width, ChatCardState::Choosing(0), &theme);
    (grid, theme)
}

/// A question of `kind` in `state`, selected.
fn card_in(kind: ChatBlockKind, width: u16, state: ChatCardState, theme: &UiTheme) -> CellGrid {
    let mut log = ChatLog::default();
    log.append(1, kind, "Allow Write?\nCHANGELOG.md").unwrap();
    log.set_answers(1, 2).unwrap();
    let choices = [
        DialogChoice::new("Deny", Some('d')),
        DialogChoice::new("Allow once", Some('y')),
    ];
    let card = ChatCard {
        choices: &choices,
        state,
    };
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
    render_chat(&mut grid, area, &frame, theme);
    grid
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

const SAND: Color = Color::Rgb(174, 167, 152);
const NIGHT: Color = Color::Rgb(21, 21, 21);

/// A theme whose selected message and selected row are full blocks.
fn full_blocks() -> UiTheme {
    let mut theme = UiTheme {
        bg: NIGHT,
        dialog_selected_bg: SAND,
        ..UiTheme::default()
    };
    theme.boxes.selected_fg = Some(NIGHT);
    theme.transcript.panel_bg = Some(Color::Rgb(35, 35, 35));
    theme.transcript.selected_bg = Some(SAND);
    theme.transcript.selected_fg = Some(NIGHT);
    theme
}

/// The colors of what is written on row `row`.
fn inks(grid: &CellGrid, row: u16) -> Vec<Color> {
    let cells = (1..grid.width()).map(|col| grid.get(row, col).unwrap());
    let written = cells.filter(|cell| !grid.resolve_grapheme(&cell.grapheme).trim().is_empty());
    let mut inks: Vec<Color> = written.map(|cell| cell.fg).collect();
    inks.dedup();
    inks
}

#[test]
fn the_selected_message_takes_the_text_color_of_the_theme() {
    let theme = full_blocks();
    for kind in [
        ChatBlockKind::User,
        ChatBlockKind::Agent,
        ChatBlockKind::Tool,
        ChatBlockKind::Warning,
        ChatBlockKind::TurnMeta,
    ] {
        let mut log = ChatLog::default();
        log.append(1, kind, "one\ntwo").unwrap();
        let grid = draw_themed(&log, ChatView::default(), (20, 6), &BTreeMap::new(), &theme);
        let rows = (0..6).filter(|&row| grid.get(row, 5).unwrap().bg == SAND);
        let written: Vec<Color> = rows.flat_map(|row| inks(&grid, row)).collect();
        assert!(!written.is_empty(), "{kind:?}");
        assert!(written.iter().all(|&ink| ink == NIGHT), "{kind:?}");
        // The stripe and the gap of a selected row.
        assert_eq!(
            grid.row_text(0).chars().next(),
            Some('\u{2503}'),
            "{kind:?}"
        );
        assert_eq!(grid.get(0, 0).unwrap().fg, NIGHT, "{kind:?}");
    }
}

#[test]
fn a_question_on_the_selected_message_can_be_read() {
    let theme = full_blocks();
    let state = ChatCardState::Selected;
    let grid = card_in(ChatBlockKind::Permission, 40, state, &theme);
    for row in [1, 3, 5, 6, 8] {
        assert_eq!(inks(&grid, row), [NIGHT], "row {row}");
    }
}

/// Why: the answer and its message have the same color, and only one of them
/// is what `Enter` takes.
#[test]
fn only_the_answer_stands_out_while_the_user_chooses() {
    let theme = full_blocks();
    let state = ChatCardState::Choosing(0);
    let grid = card_in(ChatBlockKind::Permission, 40, state, &theme);
    let bg = |row: u16| grid.get(row, 20).unwrap().bg;
    assert_eq!(bg(5), SAND);
    for row in [1, 3, 6, 8] {
        assert_eq!(bg(row), theme.chat_panel_bg(), "row {row}");
    }
    let warn = theme.plugin_fg(PluginRole::Warn);
    for row in 0..9 {
        assert_eq!(grid.get(row, 0).unwrap().fg, warn, "row {row}");
    }
    assert_eq!(inks(&grid, 1), [warn]);
}

#[test]
fn put_text_cursor_handles_adjacent_utf8_and_dense_matches() {
    use crate::tui::FrameSerializer;

    let text = "éé🚀日本語foobarfoobar";
    let (e1, e2, rocket, jp) = (2, 4, 8, 17);
    let m = |start, end, current| ChatMatch {
        block: 0,
        start,
        end,
        current,
    };
    let found = vec![
        m(0, e1, true),
        m(e1, e2, false),
        m(e2, rocket, false),
        m(jp, jp + 3, false),
        m(jp + 3, jp + 6, true),
        m(jp + 9, jp + 12, false),
    ];
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::Agent, text).unwrap();
    let matches = BTreeMap::from([(0, found)]);
    let (grid, theme) = draw_found(&log, ChatView::default(), (16, 4), &matches);

    assert_eq!(grid.get(0, 4).unwrap().bg, theme.cursearch_bg);
    assert_eq!(grid.get(0, 5).unwrap().bg, theme.search_bg);
    assert_eq!(grid.get(0, 6).unwrap().bg, theme.search_bg);
    assert_eq!(grid.get(0, 8).unwrap().bg, theme.chat_selected_bg());

    let mut no_color = FrameSerializer::with_no_color(true);
    let nc_out = String::from_utf8_lossy(no_color.serialize(&grid)).into_owned();
    assert!(nc_out.contains("\x1b[7m"), "current match uses REVERSE");
    assert!(nc_out.contains("\x1b[4m"), "matches use UNDERLINE");
}
