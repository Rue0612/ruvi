use ruvi_core::packages::plugin_manifest::CommandDecl;
use ruvi_protocols::plugin::{HomeKeymap, Span, Style, View, ViewKey, ViewKind};
use ruvi_tui::ui::PluginRole;
use ruvi_tui::ui::{CellGrid, CellModifiers, CursorShape, UiTheme};

use super::{HOME_VIEW, HomeClosed, HomeScreen, editor_area, show_params};

const OWNER: &str = "ruvi-home";

fn span(text: &str, style: Style, bg: Option<Style>) -> Span {
    Span {
        text: text.to_owned(),
        style,
        bg,
    }
}

fn home_view(lines: Vec<Vec<Span>>) -> View {
    View {
        kind: ViewKind::Home,
        lines,
        ..View::default()
    }
}

fn expecting() -> HomeScreen {
    let mut home = HomeScreen::default();
    home.expect(OWNER);
    home
}

#[test]
fn only_the_configured_plugin_may_open_the_home() {
    let mut home = HomeScreen::default();
    assert!(home.open(OWNER, home_view(Vec::new())).is_err());
    home.expect(OWNER);
    assert!(home.open("other", home_view(Vec::new())).is_err());
    assert_eq!(home.open(OWNER, home_view(Vec::new())), Ok(HOME_VIEW));
    assert_eq!(home.owner(), Some(OWNER));
}

#[test]
fn a_home_takes_no_keys_and_no_cursor_line() {
    let mut home = expecting();
    let mut keyed = home_view(Vec::new());
    keyed.keys = vec![ViewKey {
        key: "q".to_owned(),
        action: "quit".to_owned(),
        desc: String::new(),
    }];
    assert!(home.open(OWNER, keyed).is_err());
    let mut list = home_view(Vec::new());
    list.list = true;
    assert!(home.open(OWNER, list).is_err());
    let mut float = home_view(Vec::new());
    float.kind = ViewKind::Float;
    assert!(home.open(OWNER, float).is_err());
}

#[test]
fn update_replaces_the_lines_and_close_ends_the_home() {
    let mut home = expecting();
    assert!(home.update(OWNER, home_view(Vec::new())).is_err());
    home.open(OWNER, home_view(Vec::new())).unwrap();
    assert!(home.update("other", home_view(Vec::new())).is_err());
    home.update(OWNER, home_view(vec![vec![span("r", Style::Brand, None)]]))
        .unwrap();
    assert!(home.close("other").is_err());
    home.close(OWNER).unwrap();
    assert_eq!(home.owner(), None);
    assert!(home.open(OWNER, home_view(Vec::new())).is_err());
    assert_eq!(home.take_outgoing(), []);
}

#[test]
fn dismiss_closes_for_good_and_tells_the_plugin_once() {
    let mut home = expecting();
    home.open(OWNER, home_view(Vec::new())).unwrap();
    assert!(home.is_pending());
    assert!(home.dismiss());
    assert!(!home.is_pending());
    assert!(!home.dismiss());
    assert_eq!(
        home.take_outgoing(),
        vec![HomeClosed {
            plugin: OWNER.to_owned()
        }]
    );
    assert!(home.open(OWNER, home_view(Vec::new())).is_err());
    home.expect(OWNER);
    assert!(!home.is_pending());
}

#[test]
fn dismiss_before_the_plugin_answers_keeps_the_home_away() {
    let mut home = expecting();
    assert!(!home.dismiss());
    assert_eq!(home.take_outgoing(), []);
    assert!(home.open(OWNER, home_view(Vec::new())).is_err());
}

#[test]
fn a_stopped_plugin_loses_its_home() {
    let mut home = expecting();
    home.open(OWNER, home_view(Vec::new())).unwrap();
    home.drop_plugin("other");
    assert_eq!(home.owner(), Some(OWNER));
    home.drop_plugin(OWNER);
    assert_eq!(home.owner(), None);
    assert_eq!(home.take_outgoing(), []);
}

#[test]
fn render_centers_the_lines_above_the_status_rows() {
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(10, 7);
    let mut home = expecting();
    let lines = vec![
        vec![span("▀", Style::Brand, Some(Style::BrandDark))],
        vec![span("ruvi", Style::Normal, None)],
    ];
    home.open(OWNER, home_view(lines)).unwrap();
    home.render(&mut grid, &theme);
    // 5 editor rows, 2 lines: rows 1 and 2. 10 columns, width 4: column 3.
    assert_eq!(grid.row_text(1).trim(), "▀");
    assert_eq!(grid.row_text(2), "   ruvi");
    let cell = grid.get(1, 3).unwrap();
    assert_eq!(cell.fg, theme.plugin_fg(PluginRole::Brand));
    assert_eq!(cell.bg, theme.plugin_fg(PluginRole::BrandDark));
    let text = grid.get(2, 3).unwrap();
    assert_eq!((text.fg, text.bg), (theme.fg, theme.bg));
}

#[test]
fn render_clears_the_editor_area_but_not_the_status_rows() {
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(6, 5);
    for row in 0..5 {
        for col in 0..6 {
            grid.set_cell_with_char(row, col, 'x', theme.fg, theme.bg, None, CellModifiers::NONE);
        }
    }
    let mut home = expecting();
    home.open(
        OWNER,
        home_view(vec![vec![span("hi", Style::Normal, None)]]),
    )
    .unwrap();
    home.render(&mut grid, &theme);
    assert_eq!(grid.row_text(0), "");
    assert_eq!(grid.row_text(1), "  hi");
    assert_eq!(grid.row_text(3), "xxxxxx");
    assert_eq!(grid.row_text(4), "xxxxxx");
}

#[test]
fn a_home_larger_than_the_screen_is_not_drawn() {
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(3, 4);
    let mut home = expecting();
    home.open(
        OWNER,
        home_view(vec![vec![span("wide", Style::Normal, None)]]),
    )
    .unwrap();
    home.render(&mut grid, &theme);
    assert_eq!(grid.row_text(0), "");
}

#[test]
fn the_home_hides_the_editor_cursor_it_covers() {
    // Regression: the empty buffer's cursor (line 1, after the gutter) stayed
    // on screen over the home, at the top left of the start screen.
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(10, 7);
    grid.set_cursor(Some((0, 4)), CursorShape::Block);
    let mut home = expecting();
    home.open(
        OWNER,
        home_view(vec![vec![span("hi", Style::Normal, None)]]),
    )
    .unwrap();
    home.render(&mut grid, &theme);
    assert_eq!(grid.cursor_pos(), None);
}

#[test]
fn the_home_keeps_the_command_line_cursor() {
    // Typing `:` does not dismiss the home, and the command line is below it.
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(10, 7);
    grid.set_cursor(Some((6, 1)), CursorShape::Bar);
    let mut home = expecting();
    home.open(
        OWNER,
        home_view(vec![vec![span("hi", Style::Normal, None)]]),
    )
    .unwrap();
    home.render(&mut grid, &theme);
    assert_eq!(grid.cursor_pos(), Some((6, 1)));
    assert_eq!(grid.cursor_shape(), CursorShape::Bar);
}

#[test]
fn a_home_too_large_to_draw_keeps_the_editor_cursor() {
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(3, 4);
    grid.set_cursor(Some((0, 1)), CursorShape::Block);
    let mut home = expecting();
    home.open(
        OWNER,
        home_view(vec![vec![span("wide", Style::Normal, None)]]),
    )
    .unwrap();
    home.render(&mut grid, &theme);
    assert_eq!(grid.cursor_pos(), Some((0, 1)));
}

#[test]
fn show_params_list_the_builtins_with_aliases_then_plugin_commands() {
    // The home shows `:help`, `:q` or `:Harness` only when they exist
    // (decision 0024), so `home/show` lists what the user can type.
    let harness: CommandDecl =
        serde_json::from_value(serde_json::json!({ "name": "Harness", "desc": "Agents" })).unwrap();
    let keymaps = vec![HomeKeymap {
        action: "picker.files".to_owned(),
        keys: "<Space>sf".to_owned(),
        desc: "[S]earch [F]iles".to_owned(),
    }];
    let params = show_params(std::iter::once(&harness), &keymaps, Some((80, 22)));
    let names: Vec<&str> = params.commands.iter().map(|c| c.name.as_str()).collect();
    for name in ["edit", "help", "Packages", "quit", "q"] {
        assert!(names.contains(&name), "{name} missing");
    }
    let help = params.commands.iter().find(|c| c.name == "help").unwrap();
    assert_eq!(help.desc, "Open the help");
    let last = params.commands.last().unwrap();
    assert_eq!(
        (last.name.as_str(), last.desc.as_str()),
        ("Harness", "Agents")
    );
    assert_eq!(params.keymaps, keymaps);
    assert_eq!((params.cols, params.rows), (Some(80), Some(22)));
}

#[test]
fn show_params_without_plugins_have_no_plugin_command() {
    let params = show_params(std::iter::empty(), &[], None);
    assert!(params.commands.iter().all(|c| c.name != "Harness"));
    assert_eq!(params.keymaps, []);
    assert_eq!((params.cols, params.rows), (None, None));
}

#[test]
fn editor_area_subtracts_status_rows_saturating() {
    assert_eq!(editor_area(80, 24), (80, 22));
    assert_eq!(editor_area(100, 30), (100, 28));
    assert_eq!(editor_area(120, 40), (120, 38));
    assert_eq!(editor_area(40, 1), (40, 0));
}
