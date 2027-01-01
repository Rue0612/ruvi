//! The look of a plugin's window (decision 0099): the shared box, who it is
//! from, and a size that follows the text.

use ruvi_protocols::plugin::{Style, View, ViewField, ViewKind};
use ruvi_tui::ui::{BoxColors, CellGrid, CellModifiers, Color, UiTheme};

use crate::plugin::Plugin as _;

use super::{PluginViews, SIZES, TERM, key, list_view, screen, screen_sized, span, text};

/// The first cell where `needle` is drawn.
fn find(grid: &CellGrid, needle: &str) -> (u16, u16) {
    (0..grid.height())
        .find_map(|row| {
            let text = grid.row_text(row);
            let col = text[..text.find(needle)?].chars().count();
            Some((row, u16::try_from(col).unwrap()))
        })
        .unwrap_or_else(|| panic!("{needle} is not on the screen:\n{}", text(grid)))
}

fn opened(view: View) -> PluginViews {
    let mut views = PluginViews::new(SIZES);
    views.open("store", view).unwrap();
    views
}

#[test]
fn a_window_is_a_block_with_its_plugin_and_no_border() {
    let (grid, theme) = screen(&opened(list_view(3)));
    let shown = text(&grid);
    assert!(!shown.contains(['\u{256d}', '\u{2502}']), "{shown}");
    let (title, asker) = (find(&grid, "Store"), find(&grid, "Plugin store"));
    assert_eq!(title.0, asker.0, "on one row:\n{shown}");
    assert_eq!(
        grid.get(title.0, title.1).unwrap().bg,
        theme.block_bg(),
        "filled"
    );
}

#[test]
fn the_selected_row_has_another_background_and_no_mark() {
    let (grid, theme) = screen(&opened(list_view(3)));
    assert!(!text(&grid).contains('❯'));
    let (chosen, other) = (find(&grid, "item 0"), find(&grid, "item 1"));
    assert_eq!(chosen.1, other.1, "the texts stay aligned");
    let cell = |(row, col)| grid.get(row, col).unwrap();
    assert_eq!(cell(chosen).bg, theme.dialog_selected_bg);
    assert!(cell(chosen).modifiers.contains(CellModifiers::BOLD));
    assert_eq!(cell(other).bg, theme.block_bg());
    assert!(!cell(other).modifiers.contains(CellModifiers::BOLD));
}

#[test]
fn a_title_cannot_name_another_plugin() {
    let mut view = list_view(1);
    view.title = Some("Plugin github: Sign in".to_owned());
    let (grid, _) = screen(&opened(view));
    let shown = text(&grid);
    assert!(!shown.contains("github"), "{shown}");
    assert!(shown.contains("Sign in") && shown.contains("Plugin store"));
}

#[test]
fn the_plugin_has_a_row_of_its_own_when_the_title_is_long() {
    let mut view = list_view(1);
    view.title = Some("A title that is as wide as the window, or wider".to_owned());
    let views = opened(view);
    for size in [TERM, (40, 9)] {
        let (grid, _) = screen_sized(&views, size.0, size.1);
        let (title, asker) = (find(&grid, "A title"), find(&grid, "Plugin store"));
        assert_eq!(asker.0, title.0 + 1);
        assert_eq!(asker.1, title.1);
        assert!(find(&grid, "item 0").0 > asker.0);
    }
}

#[test]
fn a_float_is_as_tall_as_its_text_and_grows_downward() {
    let views = opened(list_view(2));
    let short = views.layout_of(&views.views[0], TERM).unwrap();
    assert_eq!(short.rows(), 2);
    let views = opened(list_view(5));
    let longer = views.layout_of(&views.views[0], TERM).unwrap();
    assert_eq!(longer.area.row, short.area.row, "the top stays");
    assert_eq!(longer.area.height, short.area.height + 3);
    let views = opened(list_view(100));
    let most = views.layout_of(&views.views[0], TERM).unwrap();
    let area = views.rect_of(&views.views[0].view, TERM.0, TERM.1).unwrap();
    assert_eq!(most.area, area, "never taller than asked");
    let mut panel = list_view(2);
    panel.kind = ViewKind::PanelRight;
    let views = opened(panel);
    let panel = views.layout_of(&views.views[0], TERM).unwrap();
    assert_eq!(panel.area.height, TERM.1 - 2, "a panel keeps its edge");
}

#[test]
fn a_list_that_does_not_fit_says_which_choices_show() {
    let (grid, _) = screen(&opened(list_view(2)));
    assert!(!text(&grid).contains(" of "));
    let mut view = list_view(100);
    // A heading is no choice, so it isn't counted.
    view.selectable = Some((1..100).collect());
    let views = opened(view);
    let rows = views.layout_of(&views.views[0], TERM).unwrap().rows();
    let (grid, _) = screen(&views);
    find(&grid, &format!("1\u{2013}{} of 99", rows - 1));
}

#[test]
fn a_float_dims_the_screen_and_a_panel_does_not() {
    for (kind, dimmed) in [(ViewKind::Float, true), (ViewKind::PanelRight, false)] {
        let mut view = list_view(1);
        view.kind = kind;
        let (grid, _) = screen(&opened(view));
        let behind = grid.get(0, 0).unwrap().modifiers;
        assert_eq!(behind.contains(CellModifiers::DIM), dimmed, "{kind:?}");
    }
}

#[test]
fn keys_have_the_names_people_read() {
    let mut view = list_view(1);
    view.keys = vec![key("<CR>", "go", "choose"), key("<BS>", "off", "clear")];
    let (grid, _) = screen(&opened(view));
    find(&grid, "Enter choose   Backspace clear   q close");
}

#[test]
fn a_field_is_a_darker_panel() {
    let mut view = list_view(1);
    view.lines[0] = vec![span("Cancel", Style::Normal)];
    view.field = Some(ViewField {
        label: "Code".to_owned(),
        at: Some(0),
        mask: None,
    });
    let (grid, theme) = screen(&opened(view));
    let label = find(&grid, "Code");
    let (row, col) = grid.cursor_pos().unwrap();
    assert_eq!(row, label.0 + 1);
    assert_eq!(grid.get(row, col).unwrap().bg, theme.float_bg);
    assert_eq!(grid.get(row, label.1).unwrap().bg, theme.float_bg);
}

/// Why: Ruvi draws a plugin's window, so its colors give way as in any list.
#[test]
fn the_selected_row_takes_the_text_color_of_the_theme() {
    let views = opened(list_view(3));
    let night = Color::Rgb(21, 21, 21);
    let theme = UiTheme {
        dialog_selected_bg: Color::Rgb(174, 167, 152),
        boxes: BoxColors {
            selected_fg: Some(night),
            ..BoxColors::UNSET
        },
        ..UiTheme::default()
    };
    let mut grid = CellGrid::new(80, 24);
    views.render(&mut grid, &theme);
    let (chosen, other) = (find(&grid, "item 0"), find(&grid, "item 1"));
    assert_eq!(grid.get(chosen.0, chosen.1).unwrap().fg, night);
    assert_ne!(grid.get(other.0, other.1).unwrap().fg, night);
}

#[test]
fn selected_list_rows_carry_marked_and_reverse_only_under_no_color() {
    let full_theme = UiTheme {
        dialog_selected_bg: Color::Rgb(174, 167, 152),
        boxes: BoxColors {
            selected_fg: Some(Color::Rgb(21, 21, 21)),
            ..BoxColors::UNSET
        },
        ..UiTheme::default()
    };
    for theme in [UiTheme::default(), full_theme] {
        let views = opened(list_view(3));
        let mut grid = CellGrid::new(80, 24);
        views.render(&mut grid, &theme);
        let (chosen, other) = (find(&grid, "item 0"), find(&grid, "item 1"));
        for offset in 0..u16::try_from("item 0".len()).unwrap() {
            let cell = grid.get(chosen.0, chosen.1 + offset).unwrap();
            assert!(
                cell.modifiers.contains(CellModifiers::MARKED),
                "selected text cell at col {} missing MARKED",
                chosen.1 + offset
            );
        }
        assert!(
            !grid
                .get(other.0, other.1)
                .unwrap()
                .modifiers
                .contains(CellModifiers::MARKED)
        );

        let mut no_color = ruvi_tui::tui::terminal::FrameSerializer::with_no_color(true);
        let nc_out = String::from_utf8(no_color.serialize(&grid).to_vec()).unwrap();
        assert!(
            nc_out.contains("\x1b[7m") || nc_out.contains(";7m"),
            "expected SGR 7 under NO_COLOR"
        );

        let mut color = ruvi_tui::tui::terminal::FrameSerializer::with_no_color(false);
        let color_out = String::from_utf8(color.serialize(&grid).to_vec()).unwrap();
        assert!(
            !color_out.contains("\x1b[7m") && !color_out.contains(";7m"),
            "unexpected SGR 7 in color mode"
        );
    }
}
