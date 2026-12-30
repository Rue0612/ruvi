use ruvi_core::flow::map::{MapSizes, MapView, MapZoom};
use ruvi_core::flow::{
    FlowCardState, FlowColumnState, FlowLayout, FlowNodeKind, FlowNodeState, FlowOpenSpec,
    FlowSpan, FlowStore, FlowTarget,
};
use ruvi_core::layout::Rect;
use unicode_width::UnicodeWidthStr;

use super::*;
use crate::ui::PluginRole;
use crate::ui::flow::{
    CardsFrame, WaitingCards, cards_canvas, map_canvas, render_cards, render_map_tab,
};
use crate::ui::grid::{Cell, CellGrid};
use crate::ui::render::contrast::{LEAST_CONTRAST, contrast};

const AREA: Rect = Rect {
    row: 0,
    col: 0,
    width: 100,
    height: 24,
};
const GROUND: Color = Color::Rgb(21, 21, 21);
const DARK: Color = Color::Rgb(20, 20, 20);
const CREAM: Color = Color::Rgb(241, 237, 226);

fn blocks() -> UiTheme {
    let mut theme = UiTheme {
        bg: GROUND,
        ..UiTheme::default()
    };
    theme.map.blocks = true;
    theme.map.node_bg = Color::Rgb(35, 35, 35);
    theme.map.selected_bg = CREAM;
    theme.map.selected_fg = DARK;
    theme
}

fn node(title: &str, column: &str, style: FlowStyle, waits: bool) -> FlowNodeState {
    let line = FlowSpan {
        text: format!("{title} state"),
        style,
        ..FlowSpan::default()
    };
    FlowNodeState {
        id: title.to_owned(),
        title: title.to_owned(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: Some(column.to_owned()),
        tags: Vec::new(),
        card: Some(FlowCardState {
            style,
            lines: vec![vec![line]],
            waits,
            ..FlowCardState::default()
        }),
    }
}

struct Drawn(CellGrid);

impl Drawn {
    /// Where `text` starts.
    fn at(&self, text: &str) -> (u16, u16) {
        let rows = (0..AREA.height).map(|row| (row, self.0.row_text(row)));
        let mut found =
            rows.filter_map(|(row, line)| Some((row, line.split_once(text)?.0.width())));
        let (row, col) = found.next().unwrap_or_else(|| panic!("no {text:?}"));
        (row, u16::try_from(col).unwrap())
    }

    fn cell(&self, text: &str, left: u16) -> &Cell {
        let (row, col) = self.at(text);
        self.0.get(row, col - left).unwrap()
    }

    fn glyph(&self, text: &str, left: u16) -> &str {
        self.0.resolve_grapheme(&self.cell(text, left).grapheme)
    }
}

/// A board where `Picked` is selected.
fn board(theme: &UiTheme, picked_waits: bool) -> Drawn {
    let column = |label: &str, style| FlowColumnState {
        label: label.to_owned(),
        style,
    };
    let picked = if picked_waits {
        node("Picked", "Needs you", FlowStyle::Warn, true)
    } else {
        node("Picked", "Working", FlowStyle::Info, false)
    };
    let spec = FlowOpenSpec {
        nodes: vec![
            picked,
            node("Calm", "Working", FlowStyle::Info, false),
            node("Asks", "Needs you", FlowStyle::Warn, true),
        ],
        layout: FlowLayout::Columns,
        columns: vec![
            column("Working", FlowStyle::Info),
            column("Needs you", FlowStyle::Warn),
        ],
        ..FlowOpenSpec::default()
    };
    let mut store = FlowStore::new();
    let id = store.open("plan", spec).unwrap();
    let canvas = cards_canvas(AREA);
    let size = (usize::from(canvas.width), usize::from(canvas.height));
    let view = MapView::default();
    let map = view.layout(store.get(id).unwrap(), sizes(size));
    let frame = CardsFrame {
        title: "",
        summary: &[],
        keys: &[],
        gliding: &[],
        moving: None,
        views: None,
        waiting: Some(&WaitingCards {
            count: 1,
            key: String::new(),
        }),
    };
    let mut grid = CellGrid::new(AREA.width, AREA.height);
    render_cards(
        &map,
        view.placement(&map, size),
        frame,
        AREA,
        &mut grid,
        theme,
    );
    Drawn(grid)
}

const fn sizes(view: (usize, usize)) -> MapSizes {
    MapSizes {
        textwidth: 80,
        view,
        line_detour: 30,
    }
}

#[test]
fn a_calm_card_has_color_only_in_its_bar() {
    let theme = blocks();
    let drawn = board(&theme, false);
    let bar = drawn.cell("Calm", 2);
    assert_eq!(drawn.glyph("Calm", 2), BLOCK_BAR);
    assert_eq!(bar.fg, theme.plugin_fg(PluginRole::Info));
    assert_eq!(bar.bg, theme.map.node_bg);
    assert_eq!(drawn.cell("Calm", 0).fg, theme.fg);
    let state = drawn.cell("Calm state", 0);
    assert_eq!(state.fg, muted_on(theme.map.node_bg, &theme));
}

#[test]
fn a_card_that_waits_is_one_solid_block() {
    let theme = blocks();
    let drawn = board(&theme, false);
    let fill = theme.plugin_fg(PluginRole::Warn);
    for text in ["Asks", "Asks state", "▲ 1 needs you"] {
        let cell = drawn.cell(text, 0);
        assert_eq!(cell.bg, fill, "{text}");
        assert!(contrast(cell.fg, fill).unwrap() >= LEAST_CONTRAST, "{text}");
    }
    assert!(
        drawn
            .cell("Asks state", 0)
            .modifiers
            .contains(CellModifiers::BOLD)
    );
}

#[test]
fn the_selected_card_is_one_block_and_its_bar_keeps_its_color() {
    let theme = blocks();
    for (waits, role) in [(false, PluginRole::Info), (true, PluginRole::Warn)] {
        let drawn = board(&theme, waits);
        for text in ["Picked", "Picked state"] {
            let cell = drawn.cell(text, 0);
            assert_eq!((cell.fg, cell.bg), (DARK, CREAM), "{text}");
        }
        let bar = drawn.cell("Picked", 2);
        assert_eq!((bar.fg, bar.bg), (theme.plugin_fg(role), GROUND));
    }
}

#[test]
fn a_heading_is_a_tab_in_the_color_of_its_column() {
    let theme = blocks();
    let drawn = board(&theme, false);
    for (text, role) in [
        ("Working 2", PluginRole::Info),
        ("Needs you 1", PluginRole::Warn),
    ] {
        let cell = drawn.cell(text, 0);
        assert_eq!(cell.bg, theme.plugin_fg(role));
        assert!(contrast(cell.fg, cell.bg).unwrap() >= LEAST_CONTRAST);
    }
}

#[test]
fn a_theme_sets_the_fill_of_what_waits() {
    let mut theme = blocks();
    let wine = Color::Rgb(180, 60, 69);
    theme.map.waiting_bg = Some(wine);
    let drawn = board(&theme, false);
    let cell = drawn.cell("Asks", 0);
    assert_eq!(cell.bg, wine);
    assert!(contrast(cell.fg, wine).unwrap() >= LEAST_CONTRAST);
}

#[test]
fn without_blocks_each_text_keeps_the_color_of_its_style() {
    let theme = UiTheme::default();
    let drawn = board(&theme, false);
    let state = drawn.cell("Asks state", 0);
    assert_eq!(state.fg, theme.plugin_fg(PluginRole::Warn));
    assert_eq!(state.bg, theme.map.node_bg);
    assert_eq!(drawn.glyph("Asks", 1), BAR);
}

/// The title of the tab is on the map's background, where the text of the
/// selected box may not be read.
#[test]
fn the_boxes_of_a_tree_are_blocks_too() {
    let theme = blocks();
    let mut nodes = vec![
        node("First", "", FlowStyle::Warn, false),
        node("Second", "", FlowStyle::Warn, false),
    ];
    for node in &mut nodes {
        node.group = None;
    }
    let spec = FlowOpenSpec {
        title: Some("Walkthrough".to_owned()),
        nodes,
        ..FlowOpenSpec::default()
    };
    let mut store = FlowStore::new();
    let id = store.open("plan", spec).unwrap();
    let canvas = map_canvas(AREA);
    let size = (usize::from(canvas.width), usize::from(canvas.height));
    let view = MapView {
        zoom: MapZoom::Part,
        ..MapView::default()
    };
    let map = view.layout(store.get(id).unwrap(), sizes(size));
    let mut grid = CellGrid::new(AREA.width, AREA.height);
    render_map_tab(
        &store.get(id).unwrap().snapshot(),
        &map,
        view.placement(&map, size),
        AREA,
        &mut grid,
        &theme,
    );
    let drawn = Drawn(grid);
    assert_eq!(drawn.cell("Walkthrough", 0).fg, theme.fg);
    let first = drawn.cell("First state", 0);
    assert_eq!((first.fg, first.bg), (DARK, CREAM));
    assert_eq!(drawn.cell("First", 2).bg, GROUND);
    let second = drawn.cell("Second state", 0);
    assert_eq!((second.fg, second.bg), (theme.fg, theme.map.node_bg));
    assert_eq!(drawn.glyph("Second", 2), BLOCK_BAR);
}
