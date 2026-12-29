use ruvi_protocols::plugin::{Span, Style, ViewKey};
use ruvi_tui::ui::{CellModifiers, Color, PluginRole, SELECTION_GLYPH};

use super::*;

const SIZES: ViewSizes = ViewSizes {
    float_width: 60,
    float_height: 70,
    panel_width: 40,
    panel_height: 40,
};
const TERM: (u16, u16) = (100, 30);

fn span(text: &str, style: Style) -> Span {
    Span {
        text: text.to_owned(),
        style,
        bg: None,
    }
}

fn list_view(rows: usize) -> View {
    View {
        title: Some("Store".to_owned()),
        lines: (0..rows)
            .map(|i| vec![span(&format!("item {i}"), Style::Accent)])
            .collect(),
        list: true,
        keys: vec![ViewKey {
            key: "i".to_owned(),
            action: "install".to_owned(),
            desc: "install".to_owned(),
        }],
        ..View::default()
    }
}

fn screen(views: &PluginViews) -> (CellGrid, UiTheme) {
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(TERM.0, TERM.1);
    views.render(&mut grid, &theme);
    (grid, theme)
}

fn text(grid: &CellGrid) -> String {
    (0..grid.height())
        .map(|r| grid.row_text(r))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_view_is_drawn_and_a_view_of_another_plugin_cannot_be_touched() {
    let mut views = PluginViews::new(SIZES);
    let id = views.open("store", list_view(3)).unwrap();
    let (grid, _) = screen(&views);
    let shown = text(&grid);
    assert!(shown.contains("Store"), "title:\n{shown}");
    assert!(shown.contains("item 2"));
    assert!(shown.contains("i install"), "legend:\n{shown}");
    assert!(shown.contains("q close"));
    assert!(views.update("other", id, list_view(1)).is_err());
    assert!(views.close("other", id).is_err());
    views.close("store", id).unwrap();
    assert!(!views.has_focus());
}

#[test]
fn styles_use_theme_colors_and_control_characters_are_escaped() {
    let mut views = PluginViews::new(SIZES);
    let mut view = list_view(1);
    view.list = false;
    view.lines = vec![vec![
        span("ok", Style::Ok),
        span(" \u{1b}[31mred", Style::Normal),
    ]];
    views.open("store", view).unwrap();
    let (grid, theme) = screen(&views);
    let shown = text(&grid);
    assert!(!shown.contains('\u{1b}'), "raw escape reached the screen");
    let row = (0..grid.height())
        .find(|&r| grid.row_text(r).contains("ok"))
        .expect("row with the span");
    let col = u16::try_from(grid.row_text(row).chars().position(|c| c == 'o').unwrap()).unwrap();
    let cell = grid.get(row, col).expect("cell");
    assert_eq!(cell.fg, theme.plugin_fg(PluginRole::Ok));
}

#[test]
fn the_cursor_moves_on_j_and_k_and_keys_report_the_selected_line() {
    let mut views = PluginViews::new(SIZES);
    let id = views.open("store", list_view(5)).unwrap();
    for ch in ['j', 'j', 'k'] {
        views.handle_key_inner(KeyPress::char(ch), TERM);
    }
    views.handle_key_inner(KeyPress::char('i'), TERM);
    assert_eq!(
        views.take_outgoing(),
        vec![Outgoing::Key {
            plugin: "store".to_owned(),
            params: UiKeyParams {
                view: id,
                action: "install".to_owned(),
                line: Some(1),
            },
        }]
    );
    assert!(views.take_outgoing().is_empty(), "taken once");
}

#[test]
fn a_key_the_plugin_did_not_declare_is_not_sent() {
    let mut views = PluginViews::new(SIZES);
    views.open("store", list_view(2)).unwrap();
    views.handle_key_inner(KeyPress::char('x'), TERM);
    assert_eq!(views.take_outgoing(), [] as [_; 0]);
    assert!(views.has_focus(), "the view stays open");
}

#[test]
fn q_and_escape_close_the_top_view_and_tell_the_plugin() {
    let mut views = PluginViews::new(SIZES);
    let first = views.open("store", list_view(1)).unwrap();
    let second = views.open("store", list_view(1)).unwrap();
    views.handle_key_inner(KeyPress::char('q'), TERM);
    views.handle_key_inner(
        KeyPress::new(KeyCode::Esc, ruvi_modal::KeyModifiers::default()),
        TERM,
    );
    assert!(!views.has_focus());
    assert_eq!(
        views.take_outgoing(),
        vec![
            Outgoing::Closed {
                plugin: "store".to_owned(),
                view: second
            },
            Outgoing::Closed {
                plugin: "store".to_owned(),
                view: first
            },
        ]
    );
}

#[test]
fn a_plugin_cannot_take_over_q_or_escape() {
    let mut views = PluginViews::new(SIZES);
    let mut view = list_view(1);
    view.keys[0].key = "q".to_owned();
    views.open("store", view).unwrap();
    views.handle_key_inner(KeyPress::char('q'), TERM);
    assert!(!views.has_focus(), "q still closes");
}

#[test]
fn invalid_views_are_refused() {
    let mut views = PluginViews::new(SIZES);
    let mut bad_key = list_view(1);
    bad_key.keys[0].key = "ab".to_owned();
    assert!(views.open("store", bad_key).is_err());
    let mut bad_width = list_view(1);
    bad_width.width = Some(0);
    assert!(views.open("store", bad_width).is_err());
    let mut bad_width = list_view(1);
    bad_width.height = Some(101);
    assert!(views.open("store", bad_width).is_err());
    assert!(views.open("store", list_view(MAX_VIEW_LINES + 1)).is_err());
    for _ in 0..MAX_VIEWS_PER_PLUGIN {
        views.open("store", list_view(1)).unwrap();
    }
    assert!(views.open("store", list_view(1)).is_err(), "too many");
    views.open("other", list_view(1)).unwrap();
}

#[test]
fn update_keeps_the_cursor_when_the_line_still_exists() {
    let mut views = PluginViews::new(SIZES);
    let id = views.open("store", list_view(10)).unwrap();
    for _ in 0..4 {
        views.handle_key_inner(KeyPress::char('j'), TERM);
    }
    views.update("store", id, list_view(8)).unwrap();
    views.handle_key_inner(KeyPress::char('i'), TERM);
    let Outgoing::Key { params, .. } = views.take_outgoing().remove(0) else {
        panic!("key expected");
    };
    assert_eq!(params.line, Some(4));
    views.update("store", id, list_view(2)).unwrap();
    views.handle_key_inner(KeyPress::char('i'), TERM);
    let Outgoing::Key { params, .. } = views.take_outgoing().remove(0) else {
        panic!("key expected");
    };
    assert_eq!(params.line, Some(1), "clamped to the last line");
}

#[test]
fn long_lists_scroll_with_the_cursor() {
    let mut views = PluginViews::new(SIZES);
    views.open("store", list_view(100)).unwrap();
    views.handle_key_inner(KeyPress::char('G'), TERM);
    let (grid, _) = screen(&views);
    let shown = text(&grid);
    assert!(shown.contains("item 99"), "last line is visible:\n{shown}");
    assert!(!shown.contains("item 0 "), "first line scrolled away");
}

#[test]
fn placement_follows_the_kind_and_defaults_come_from_the_options() {
    let views = PluginViews::new(SIZES);
    let float = views.rect_of(&View::default(), 100, 32).unwrap();
    assert_eq!((float.width, float.left), (60, 20));
    let right = View {
        kind: ViewKind::PanelRight,
        ..View::default()
    };
    let right = views.rect_of(&right, 100, 32).unwrap();
    assert_eq!((right.width, right.left, right.top), (40, 60, 0));
    let bottom = View {
        kind: ViewKind::PanelBottom,
        height: Some(20),
        ..View::default()
    };
    let bottom = views.rect_of(&bottom, 100, 32).unwrap();
    assert_eq!((bottom.width, bottom.left), (100, 0));
    assert_eq!(bottom.top + bottom.height, 30, "above the status rows");
    assert!(views.rect_of(&View::default(), 10, 32).is_none());
}

#[test]
fn views_of_a_stopped_plugin_can_be_dropped() {
    let mut views = PluginViews::new(SIZES);
    views.open("store", list_view(1)).unwrap();
    views.open("other", list_view(1)).unwrap();
    assert_eq!(views.owners().len(), 2);
    views.close_all_of("store");
    assert_eq!(views.owners().into_iter().collect::<Vec<_>>(), ["other"]);
}

fn screen_sized(views: &PluginViews, cols: u16, rows: u16) -> (CellGrid, UiTheme) {
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(cols, rows);
    views.render(&mut grid, &theme);
    (grid, theme)
}

fn linearize(channel: u8) -> f64 {
    let s = f64::from(channel) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn contrast_ratio(a: Color, b: Color) -> f64 {
    let (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) = (a, b) else {
        panic!("expected RGB colors, got {a:?} and {b:?}");
    };
    let l1 = 0.2126 * linearize(r1) + 0.7152 * linearize(g1) + 0.0722 * linearize(b1);
    let l2 = 0.2126 * linearize(r2) + 0.7152 * linearize(g2) + 0.0722 * linearize(b2);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

#[test]
fn list_view_draws_selection_marker_bold_text_and_aligned_padding() {
    let mut views = PluginViews::new(SIZES);
    views.open("store", list_view(3)).unwrap();
    let (grid, theme) = screen(&views);

    let sel_row = (0..grid.height())
        .find(|&r| grid.row_text(r).contains("item 0"))
        .expect("selected row");
    let unsel_row = (0..grid.height())
        .find(|&r| grid.row_text(r).contains("item 1"))
        .expect("unselected row");

    let sel_text = grid.row_text(sel_row);
    let unsel_text = grid.row_text(unsel_row);
    assert!(
        sel_text.contains(&format!(" {SELECTION_GLYPH} item 0")),
        "expected selection marker before item 0:\n{sel_text}"
    );
    assert!(
        unsel_text.contains("   item 1"),
        "expected matching padding spaces before item 1:\n{unsel_text}"
    );

    let marker_col = u16::try_from(sel_text.chars().position(|c| c == '❯').unwrap()).unwrap();
    let marker_cell = grid.get(sel_row, marker_col).unwrap();
    assert_eq!(marker_cell.fg, theme.dialog_key_fg);
    assert_eq!(marker_cell.bg, theme.cursorline_bg);
    assert!(marker_cell.modifiers.contains(CellModifiers::BOLD));

    let item0_col = u16::try_from(sel_text.chars().position(|c| c == 'i').unwrap()).unwrap();
    let item1_col = u16::try_from(unsel_text.chars().position(|c| c == 'i').unwrap()).unwrap();
    assert_eq!(
        item0_col, item1_col,
        "selected and unselected text columns must stay aligned"
    );
    assert!(
        grid.get(sel_row, item0_col)
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );
    assert!(
        !grid
            .get(unsel_row, item1_col)
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );
}

#[test]
fn selected_muted_text_meets_wcag_aa_contrast_over_cursorline_bg() {
    let mut views = PluginViews::new(SIZES);
    let view = View {
        title: Some("Chats".to_owned()),
        list: true,
        lines: vec![
            vec![
                span("2m ago  ", Style::Muted),
                span("Refactor plugin views", Style::Normal),
            ],
            vec![
                span("1h ago  ", Style::Muted),
                span("Old chat", Style::Normal),
            ],
        ],
        ..View::default()
    };
    views.open("harness", view).unwrap();
    let (grid, theme) = screen(&views);

    let sel_row = (0..grid.height())
        .find(|&r| grid.row_text(r).contains("2m ago"))
        .expect("selected row");
    let col = u16::try_from(
        grid.row_text(sel_row)
            .chars()
            .position(|c| c == '2')
            .unwrap(),
    )
    .unwrap();
    let cell = grid.get(sel_row, col).unwrap();
    assert_eq!(cell.bg, theme.cursorline_bg);
    let ratio = contrast_ratio(cell.fg, cell.bg);
    assert!(
        ratio >= 4.5,
        "selected Style::Muted contrast was {ratio:.2}:1, expected >= 4.5:1"
    );
}

fn key(k: &str, action: &str, desc: &str) -> ViewKey {
    ViewKey {
        key: k.to_owned(),
        action: action.to_owned(),
        desc: desc.to_owned(),
    }
}

#[test]
fn narrow_views_soft_wrap_content_and_legend_and_keep_logical_line_indices() {
    let mut views = PluginViews::new(SIZES);
    let view = View {
        title: Some("Narrow".to_owned()),
        width: Some(100),
        height: Some(100),
        list: true,
        lines: vec![
            vec![span(
                "First chat title that is long enough to wrap across multiple rows in a 30 column pane",
                Style::Normal,
            )],
            vec![span("Second item sentinel", Style::Accent)],
        ],
        keys: vec![
            key("c", "setup", "setup tab"),
            key("r", "start", "start/retry"),
            key("s", "stop", "stop"),
            key("d", "disconnect", "disconnect"),
        ],
        ..View::default()
    };
    let id = views.open("harness", view).unwrap();

    for cols in [30u16, 40u16] {
        let (grid, _) = screen_sized(&views, cols, 22);
        let shown = text(&grid);
        assert!(
            shown.contains("multiple"),
            "wrapped word visible at {cols} cols:\n{shown}"
        );
        assert!(
            shown.contains("pane"),
            "end of wrapped line visible at {cols} cols:\n{shown}"
        );
        assert!(
            shown.contains("c setup tab"),
            "first key visible at {cols} cols:\n{shown}"
        );
        assert!(
            shown.contains("d disconnect"),
            "last plugin key visible at {cols} cols:\n{shown}"
        );
        assert!(
            shown.contains("q close"),
            "close key visible at {cols} cols:\n{shown}"
        );
    }

    // Moving down once selects logical item 1 even though item 0 wrapped across multiple rows.
    views.handle_key_inner(KeyPress::char('j'), (30, 22));
    views.handle_key_inner(KeyPress::char('c'), (30, 22));
    assert_eq!(
        views.take_outgoing(),
        vec![Outgoing::Key {
            plugin: "harness".to_owned(),
            params: UiKeyParams {
                view: id,
                action: "setup".to_owned(),
                line: Some(1),
            },
        }]
    );
}

#[test]
fn text_view_vertical_scrolling_reaches_wrapped_tail_lines() {
    let mut views = PluginViews::new(SIZES);
    let view = View {
        title: Some("MCP Bridge".to_owned()),
        width: Some(100),
        height: Some(100),
        list: false,
        lines: vec![vec![span(
            "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon TAIL_TOKEN",
            Style::Normal,
        )]],
        ..View::default()
    };
    views.open("mcp", view).unwrap();
    let term = (24, 8);
    let (before, _) = screen_sized(&views, term.0, term.1);
    assert!(
        !text(&before).contains("TAIL_TOKEN"),
        "tail starts below the short viewport"
    );

    views.handle_key_inner(KeyPress::char('G'), term);
    let (after, _) = screen_sized(&views, term.0, term.1);
    assert!(
        text(&after).contains("TAIL_TOKEN"),
        "scrolling reaches wrapped tail:\n{}",
        text(&after)
    );
}

#[test]
fn small_viewports_draw_close_notice_while_focused_and_close_on_esc_or_q() {
    for (cols, rows) in [(18u16, 6u16), (15, 5), (30, 2), (1, 1)] {
        let mut views = PluginViews::new(SIZES);
        views.open("store", list_view(2)).unwrap();
        assert!(views.has_focus());

        let (grid, _) = screen_sized(&views, cols, rows);
        let shown = text(&grid);
        assert!(
            !shown.trim().is_empty(),
            "small viewport {cols}x{rows} must draw a visible notice"
        );
        if cols >= 14 {
            assert!(
                shown.contains("Esc/q"),
                "notice at {cols}x{rows} should mention Esc/q:\n{shown}"
            );
        }

        views.handle_key_inner(
            KeyPress::new(KeyCode::Esc, ruvi_modal::KeyModifiers::default()),
            (cols, rows),
        );
        assert!(!views.has_focus(), "Esc closes view at {cols}x{rows}");
    }

    let mut views = PluginViews::new(SIZES);
    views.open("store", list_view(2)).unwrap();
    views.handle_key_inner(KeyPress::char('q'), (18, 6));
    assert!(!views.has_focus(), "q closes view below 20x7");
}

#[path = "views_pointer_tests.rs"]
mod pointer;
