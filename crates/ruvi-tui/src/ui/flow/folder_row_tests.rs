use ruvi_core::flow::map::{MapFoldersLayout, MapLayout, MapPlacement, MapSizes, MapView};
use ruvi_core::flow::{
    FlowBorder, FlowCardState, FlowLayout, FlowNodeKind, FlowNodeState, FlowOpenSpec, FlowSpan,
    FlowStore, FlowStyle, FlowTarget,
};
use ruvi_core::layout::Rect;
use unicode_width::UnicodeWidthStr;

use crate::tui::FrameSerializer;
use crate::ui::flow::folder_row::OPEN_TAB_MARK;
use crate::ui::flow::{CardsFrame, cards_canvas, hit_test_cards, render_cards};
use crate::ui::grid::{Cell, CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;

const CYAN: Color = Color::Rgb(47, 212, 255);
const CREAM: Color = Color::Rgb(241, 237, 226);
const GROUND_BG: Color = Color::Rgb(21, 21, 21);

fn blocks() -> UiTheme {
    let mut theme = UiTheme {
        bg: GROUND_BG,
        ..UiTheme::default()
    };
    theme.map.blocks = true;
    theme.map.node_bg = Color::Rgb(35, 35, 35);
    theme.map.selected_bg = CREAM;
    theme.map.selected_fg = Color::Rgb(20, 20, 20);
    theme.map.group_fg = CYAN;
    theme
}

fn span(text: &str) -> FlowSpan {
    FlowSpan {
        text: text.to_owned(),
        ..FlowSpan::default()
    }
}

fn node(id: &str, card: FlowCardState) -> FlowNodeState {
    FlowNodeState {
        id: id.to_owned(),
        title: id.to_owned(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: Some(card),
    }
}

/// Four projects with a few agents each.
fn projects() -> Vec<FlowNodeState> {
    let mut nodes = Vec::new();
    for (at, id) in ["ruvi", "harness", "github", "terminal"].iter().enumerate() {
        let map = (at > 0).then(|| (*id).to_owned());
        let waits = vec![span("▲ 3"), span(" need you")];
        let project = FlowCardState {
            label: "PROJECT".to_owned(),
            border: FlowBorder::OpenFolder,
            map: map.clone(),
            lines: vec![vec![span("4 teams")], waits],
            ..FlowCardState::default()
        };
        nodes.push(node(id, project));
        for agent in 0..9 {
            let card = FlowCardState {
                map: map.clone(),
                lines: vec![vec![span("working")]; 2],
                style: FlowStyle::Info,
                ..FlowCardState::default()
            };
            nodes.push(node(&format!("{id} agent {agent}"), card));
        }
    }
    nodes
}

struct Drawn {
    grid: CellGrid,
    map: MapLayout,
    at: MapPlacement,
    area: Rect,
}

impl Drawn {
    fn new(on: &str, folders: MapFoldersLayout, (width, height): (u16, u16)) -> Self {
        let area = Rect {
            width,
            height,
            ..Rect::default()
        };
        let mut store = FlowStore::new();
        let nodes = projects();
        let spec = FlowOpenSpec {
            map_folders: ["ruvi", "harness", "github", "terminal"]
                .map(str::to_owned)
                .to_vec(),
            nodes,
            layout: FlowLayout::Around,
            ..FlowOpenSpec::default()
        };
        let id = store.open("p", spec).unwrap();
        let session = store.get_mut(id).unwrap();
        let mut view = MapView {
            folders,
            ..MapView::default()
        };
        let folder = on.split(' ').next().unwrap();
        for id in [folder, on] {
            let _ = view.select(session, id);
        }
        let canvas = cards_canvas(area);
        let size = (usize::from(canvas.width), usize::from(canvas.height));
        let sizes = MapSizes {
            textwidth: 80,
            view: size,
            line_detour: 30,
        };
        let map = view.layout(session, sizes);
        view.center_selected(&map, size);
        let at = view.placement(&map, size);
        let frame = CardsFrame {
            title: "",
            summary: &[],
            keys: &[],
            gliding: &[],
            moving: None,
            views: None,
            waiting: None,
        };
        let mut grid = CellGrid::new(width, height);
        render_cards(&map, at, frame, area, &mut grid, &blocks());
        Self {
            grid,
            map,
            at,
            area,
        }
    }

    fn row(&self, row: u16) -> String {
        self.grid.row_text(row).trim_end().to_owned()
    }

    /// The row and column where `text` starts.
    fn at(&self, text: &str) -> (u16, u16) {
        let mut rows = 0..self.grid.height();
        let found = rows.find_map(|row| {
            let line = self.grid.row_text(row);
            Some((row, line.split_once(text)?.0.width()))
        });
        let (row, col) = found.unwrap_or_else(|| panic!("no {text:?}"));
        (row, u16::try_from(col).unwrap())
    }

    fn cell(&self, text: &str) -> &Cell {
        let (row, col) = self.at(text);
        self.grid.get(row, col).unwrap()
    }

    fn click(&self, at: (u16, u16)) -> Option<&str> {
        hit_test_cards(&self.map, self.at, self.area, at)
    }
}

const TABS: MapFoldersLayout = MapFoldersLayout::Tabs;
const SIDE: MapFoldersLayout = MapFoldersLayout::Side;

#[test]
fn the_open_folder_is_the_tab_joined_to_its_ground() {
    let drawn = Drawn::new("harness agent 0", TABS, (100, 24));
    let titles =
        "   ruvi                     ● harness                github                   terminal";
    assert_eq!(drawn.row(2), titles);
    // Nothing is cut in the middle of a word: what has no room is left out.
    let lines = "   4 teams  ▲ 3             4 teams  ▲ 3             4 teams  ▲ 3             4 teams  ▲ 3";
    assert_eq!(drawn.row(3), lines);
    assert_eq!(drawn.row(4), format!(" {}", "▔".repeat(98)));
    let theme = blocks();
    let row = |row: u16, col: u16| drawn.grid.get(row, col).unwrap();
    for at in [2, 3] {
        assert_eq!(row(at, 28).bg, CYAN, "the open one");
        assert_eq!(row(at, 3).bg, theme.map.node_bg, "a closed one");
        assert_eq!(row(at, 24).bg, GROUND_BG, "between two");
    }
    assert_eq!(row(4, 50).fg, CYAN);
    assert_ne!(row(4, 50).bg, GROUND_BG, "the ground of the folder");
}

#[test]
fn a_wide_tab_has_all_of_its_lines() {
    let drawn = Drawn::new("ruvi agent 0", TABS, (120, 24));
    assert!(drawn.row(3).starts_with("   4 teams  ▲ 3 need you  "));
}

#[test]
fn the_tab_the_user_is_on_is_the_selected_block() {
    let drawn = Drawn::new("harness", TABS, (100, 24));
    assert_eq!(drawn.cell("harness").bg, CREAM);
    assert_eq!(drawn.cell("ruvi").bg, blocks().map.node_bg);
    let line = drawn.grid.get(4, 50).unwrap();
    assert_eq!(line.fg, CYAN);
}

#[test]
fn the_tabs_stay_over_what_scrolls_and_count_it() {
    let drawn = Drawn::new("harness agent 8", TABS, (100, 12));
    assert!(drawn.at.scroll_y > 0);
    assert!(drawn.row(2).contains("harness"));
    assert_eq!(drawn.row(4), format!(" {}", "▔".repeat(98)));
    let (row, _) = drawn.at("▴ ");
    assert_eq!(row, 5, "under the tabs");
    let top = drawn.row(1);
    assert_eq!(top, "", "nothing shows over the tabs");
    assert!(drawn.at("agent 8").0 > 5);
}

#[test]
fn a_click_on_a_folder_finds_it_and_not_what_is_under_it() {
    let drawn = Drawn::new("harness agent 8", TABS, (100, 14));
    for (name, col) in [("ruvi", 3), ("harness", 28), ("github", 53)] {
        assert_eq!(drawn.click((col, 2)), Some(name));
        assert_eq!(drawn.click((col, 3)), Some(name));
    }
    assert_eq!(drawn.click((24, 2)), None);
    assert_eq!(drawn.click((10, 4)), None);
    let (row, col) = drawn.at("harness agent 8");
    assert_eq!(drawn.click((col, row)), Some("harness agent 8"));
    let drawn = Drawn::new("harness agent 8", SIDE, (100, 14));
    let (row, col) = drawn.at("ruvi");
    assert_eq!(drawn.click((col, row)), Some("ruvi"));
}

#[test]
fn the_closed_folders_stay_beside_what_scrolls() {
    let top = Drawn::new("harness agent 0", SIDE, (100, 24));
    assert!(top.row(2).starts_with("   PROJECT   ▙▁"));
    assert!(top.row(2).contains("PROJECT    harness"));
    assert!(top.row(3).starts_with("   ruvi "));
    assert!(top.row(4).starts_with("   4 teams "));
    assert!(top.row(5).starts_with("   ▲ 3 need you "));
    assert!(top.row(8).starts_with("   github"));
    assert_eq!(top.cell("ruvi").bg, blocks().map.node_bg, "calm, as a tab");
    let down = Drawn::new("harness agent 8", SIDE, (100, 14));
    assert!(down.at.scroll_y > 0);
    assert!(down.row(3).starts_with("   ruvi"));
}

#[test]
fn the_folders_that_do_not_fit_are_named_over_the_others() {
    let drawn = Drawn::new("harness agent 0", TABS, (60, 24));
    assert!(drawn.row(1).ends_with("terminal ▸"), "{}", drawn.row(1));
    let drawn = Drawn::new("harness agent 0", SIDE, (100, 14));
    assert!(drawn.row(1).contains("terminal ▸"), "{}", drawn.row(1));
}

#[test]
fn unfocused_open_tab_has_marker_and_underline_while_selected_keeps_marked() {
    let unfocused = Drawn::new("harness agent 0", TABS, (100, 24));
    let open_mark = unfocused.cell(&format!("{OPEN_TAB_MARK} harness"));
    let open_title = unfocused.cell("harness");
    let expected_open =
        CellModifiers::BOLD | CellModifiers::UNDERLINE | CellModifiers::MARKED_SUBTLE;
    assert_eq!(open_mark.modifiers, expected_open);
    assert_eq!(open_title.modifiers, expected_open);
    assert!(!open_title.modifiers.contains(CellModifiers::MARKED));

    let closed = unfocused.cell("ruvi");
    assert_eq!(closed.modifiers, CellModifiers::BOLD);
    assert!(!unfocused.row(2).contains(&format!("{OPEN_TAB_MARK} ruvi")));

    let mut no_color = FrameSerializer::with_no_color(true);
    let out = std::str::from_utf8(no_color.serialize(&unfocused.grid)).unwrap();
    assert!(out.contains(&format!("{OPEN_TAB_MARK} harness")));

    let selected = Drawn::new("harness", TABS, (100, 24));
    let sel_title = selected.cell("harness");
    assert_eq!(
        sel_title.modifiers,
        CellModifiers::BOLD | CellModifiers::MARKED
    );
    assert!(
        !selected
            .row(2)
            .contains(&format!("{OPEN_TAB_MARK} harness"))
    );
}
