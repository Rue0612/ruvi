use ruvi_protocols::plugin::ViewKey;
use ruvi_tui::ui::PluginRole;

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
