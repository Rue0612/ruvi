use ruvi_core::flow::map::{MapSizes, MapView};
use ruvi_core::flow::{
    FlowActionState, FlowLayout, FlowNodeKind, FlowNodeState, FlowOpenSpec, FlowProgress,
    FlowStore, FlowTarget,
};
use ruvi_core::layout::Rect;

use super::*;
use crate::tui::FrameSerializer;
use crate::ui::flow::card_ink::WAITING_BAR;
use crate::ui::flow::{cards_canvas, render_cards};
use crate::ui::grid::Cell;
use crate::ui::render::contrast::{LEAST_CONTRAST, contrast};

const GROUND_BG: Color = Color::Rgb(21, 21, 21);
const CREAM: Color = Color::Rgb(241, 237, 226);
const YELLOW: Color = Color::Rgb(254, 177, 0);

fn area(width: u16, height: u16) -> Rect {
    Rect {
        width,
        height,
        ..Rect::default()
    }
}

fn blocks() -> UiTheme {
    let mut theme = UiTheme {
        bg: GROUND_BG,
        ..UiTheme::default()
    };
    theme.map.blocks = true;
    theme.map.node_bg = Color::Rgb(35, 35, 35);
    theme.map.selected_bg = CREAM;
    theme.map.selected_fg = Color::Rgb(20, 20, 20);
    theme.map.waiting_bg = Some(YELLOW);
    theme
}

fn span(text: &str, style: FlowStyle) -> FlowSpan {
    FlowSpan {
        text: text.to_owned(),
        style,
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
        actions: vec![FlowActionState {
            id: "open".to_owned(),
            label: "open".to_owned(),
            key: None,
            input: false,
            placeholder: None,
            section: None,
        }],
        group: None,
        tags: Vec::new(),
        card: Some(card),
    }
}

fn heading(id: &str, label: &str, style: FlowStyle) -> FlowNodeState {
    let card = FlowCardState {
        label: label.to_owned(),
        border: FlowBorder::Heading,
        style,
        ..FlowCardState::default()
    };
    node(id, card)
}

fn agent(id: &str, under: &str) -> FlowNodeState {
    let card = FlowCardState {
        label: "AGENT".to_owned(),
        style: FlowStyle::Info,
        under: Some(under.to_owned()),
        ..FlowCardState::default()
    };
    node(id, card)
}

/// A team with a goal under way, one whose plan waits, and an agent with
/// neither.
fn team() -> Vec<FlowNodeState> {
    let folder = FlowCardState {
        label: "TEAM".to_owned(),
        border: FlowBorder::OpenFolder,
        ..FlowCardState::default()
    };
    let mut save = heading("Save", "GOAL", FlowStyle::Accent);
    let progress = FlowSpan {
        progress: Some(FlowProgress { done: 2, total: 6 }),
        ..span(" 2 of 6", FlowStyle::Muted)
    };
    save.card.as_mut().unwrap().lines = vec![vec![progress]];
    let mut marks = heading("Marks", "GOAL", FlowStyle::Accent);
    let card = marks.card.as_mut().unwrap();
    card.lines = vec![vec![span("3 tasks", FlowStyle::Muted)]];
    card.status = Some(span("plan needs you", FlowStyle::Warn));
    card.waits = true;
    vec![
        node("Core", folder),
        save,
        heading("No goal", "", FlowStyle::Muted),
        marks,
        agent("one", "Save"),
        agent("two", "No goal"),
    ]
}

struct Drawn(CellGrid);

impl Drawn {
    fn new(nodes: Vec<FlowNodeState>, on: &str, area: Rect, theme: &UiTheme) -> Self {
        let mut store = FlowStore::new();
        let spec = FlowOpenSpec {
            nodes,
            layout: FlowLayout::Around,
            active: Some(on.to_owned()),
            ..FlowOpenSpec::default()
        };
        let id = store.open("p", spec).unwrap();
        let canvas = cards_canvas(area);
        let size = (usize::from(canvas.width), usize::from(canvas.height));
        let view = MapView::default();
        let sizes = MapSizes {
            textwidth: 80,
            view: size,
            line_detour: 30,
        };
        let map = view.layout(store.get(id).unwrap(), sizes);
        let frame = CardsFrame {
            title: "",
            summary: &[],
            keys: &[],
            gliding: &[],
            moving: None,
            views: None,
            waiting: None,
        };
        let mut grid = CellGrid::new(area.width, area.height);
        let placement = view.placement(&map, size);
        render_cards(&map, placement, frame, area, &mut grid, theme);
        Self(grid)
    }

    fn row(&self, row: u16) -> String {
        self.0.row_text(row).trim_end().to_owned()
    }

    /// The row and column where `text` starts.
    fn at(&self, text: &str) -> (u16, u16) {
        let mut rows = 0..self.0.height();
        let found = rows.find_map(|row| {
            let line = self.0.row_text(row);
            Some((row, line.split_once(text)?.0.width()))
        });
        let (row, col) = found.unwrap_or_else(|| panic!("no {text:?}"));
        (row, u16::try_from(col).unwrap())
    }

    fn cell(&self, text: &str) -> &Cell {
        let (row, col) = self.at(text);
        self.0.get(row, col).unwrap()
    }
}

#[test]
fn a_tab_a_line_and_the_headings_with_their_cards() {
    let theme = blocks();
    let drawn = Drawn::new(team(), "one", area(100, 24), &theme);
    assert_eq!(drawn.row(2), "   TEAM    Core");
    assert_eq!(drawn.row(3), format!(" {}", LINE.repeat(98)));
    assert_eq!(drawn.row(4), "   GOAL Save  ━━━━──────── 2 of 6");
    assert!(drawn.row(5).contains("AGENT one"));
    assert_eq!(drawn.row(7), "   No goal");
    assert_eq!(drawn.row(10), "   GOAL Marks  3 tasks   plan needs you");
    let tab = drawn.cell("TEAM");
    assert_eq!(tab.bg, theme.map.group_fg);
    let ground = drawn.cell("Save").bg;
    assert_ne!(ground, theme.bg);
    assert_ne!(ground, theme.map.node_bg);
    assert_eq!(drawn.cell("plan needs").bg, YELLOW);
    assert_eq!(drawn.cell("Marks").bg, ground, "only its words are yellow");
}

#[test]
fn a_selected_heading_is_a_block_with_its_bar_beside_its_cards() {
    let theme = blocks();
    let drawn = Drawn::new(team(), "Save", area(100, 24), &theme);
    for col in 3..98 {
        assert_eq!(drawn.0.get(4, col).unwrap().bg, CREAM, "{col}");
    }
    let accent = style_color(FlowStyle::Accent, &theme);
    for row in [4, 5] {
        let cell = drawn.0.get(row, 2).unwrap();
        assert_eq!(drawn.0.resolve_grapheme(&cell.grapheme), BLOCK_BAR);
        assert_eq!(cell.fg, accent);
    }
    assert_eq!(drawn.row(6), "", "the bar ends with the last card");
    // One that waits says so in its bar and in its words.
    let drawn = Drawn::new(team(), "Marks", area(100, 24), &theme);
    assert_eq!(drawn.0.get(10, 2).unwrap().fg, YELLOW);
    assert_eq!(drawn.cell("Marks").bg, CREAM);
    assert_eq!(drawn.cell("plan needs").bg, YELLOW);
}

#[test]
fn a_selected_folder_shows_it_on_its_first_row_only() {
    let theme = blocks();
    let drawn = Drawn::new(team(), "Core", area(100, 24), &theme);
    assert_eq!(drawn.cell("Core").bg, CREAM);
    assert_eq!(drawn.cell("TEAM").bg, theme.map.group_fg);
    assert_ne!(drawn.0.get(3, 50).unwrap().bg, CREAM);
}

#[test]
fn a_selected_card_has_the_ground_of_the_folder_beside_its_bar() {
    let theme = blocks();
    let drawn = Drawn::new(team(), "one", area(100, 24), &theme);
    let ground = drawn.cell("Save").bg;
    assert_eq!(drawn.0.get(5, 3).unwrap().bg, ground);
    assert_eq!(drawn.cell("one").bg, CREAM);
}

#[test]
fn a_narrow_heading_cuts_its_line_and_keeps_what_waits() {
    let theme = blocks();
    let drawn = Drawn::new(team(), "one", area(40, 24), &theme);
    let row = drawn.row(drawn.at("plan needs you").0);
    assert!(row.starts_with("   GOAL Marks"), "{row}");
    assert!(!row.contains("3 tasks"), "{row}");
}

#[test]
fn a_low_view_counts_the_cards_and_not_the_headings() {
    let theme = blocks();
    let drawn = Drawn::new(team(), "one", area(100, 8), &theme);
    assert_eq!(drawn.cell("▾ 1 more").bg, drawn.cell("Save").bg);
}

#[test]
fn a_heading_at_the_edge_leaves_room_for_the_count() {
    let theme = blocks();
    let last_row = |height: u16| {
        let drawn = Drawn::new(team(), "one", area(100, height), &theme);
        let row = drawn.0.height() - 1;
        (0..row)
            .map(|row| drawn.row(row))
            .rfind(|text| text.contains("No goal"))
    };
    let rows: Vec<_> = (6..14).filter_map(last_row).collect();
    let with_count = rows.iter().find(|row| row.contains("▾ 1 more"));
    let row = with_count.unwrap_or_else(|| panic!("{rows:?}"));
    assert!(row.starts_with("   No goal"), "{row}");
}

#[test]
fn every_text_of_a_folder_reads_in_both_kinds_of_theme() {
    let plain = UiTheme {
        bg: Color::Rgb(30, 30, 46),
        ..UiTheme::default()
    };
    for theme in [plain, blocks()] {
        for on in ["one", "Save", "Core", "Marks"] {
            let drawn = Drawn::new(team(), on, area(100, 24), &theme);
            for text in [
                "TEAM", "Core", "GOAL", "Save", "2 of", "No goal", "3 t", "plan",
            ] {
                let cell = drawn.cell(text);
                let found = contrast(cell.fg, cell.bg).unwrap();
                assert!(found >= LEAST_CONTRAST, "{text} with {on}: {found}");
            }
        }
    }
}

#[test]
fn waiting_heading_bars_have_distinct_glyph_and_modifiers() {
    let mut nodes = team();
    nodes.push(agent("three", "Marks"));

    for (theme, calm_bar) in [(blocks(), BLOCK_BAR), (UiTheme::default(), BAR)] {
        let calm = Drawn::new(nodes.clone(), "Save", area(100, 24), &theme);
        let save_row = calm.at("Save").0;
        for row in [save_row, save_row + 1] {
            let cell = calm.0.get(row, 2).unwrap();
            assert_eq!(calm.0.resolve_grapheme(&cell.grapheme), calm_bar);
            assert_eq!(cell.modifiers, CellModifiers::NONE);
        }

        let waiting = Drawn::new(nodes.clone(), "Marks", area(100, 24), &theme);
        let marks_row = waiting.at("Marks").0;
        for row in [marks_row, marks_row + 1] {
            let cell = waiting.0.get(row, 2).unwrap();
            assert_eq!(waiting.0.resolve_grapheme(&cell.grapheme), WAITING_BAR);
            assert_eq!(
                cell.modifiers,
                CellModifiers::BOLD | CellModifiers::UNDERLINE
            );
        }

        let mut no_color = FrameSerializer::with_no_color(true);
        let out = std::str::from_utf8(no_color.serialize(&waiting.0)).unwrap();
        assert!(out.contains(WAITING_BAR), "missing waiting heading bar");
    }

    let base_themes = [
        (
            "default",
            UiTheme {
                bg: Color::Rgb(30, 30, 46),
                ..UiTheme::default()
            },
        ),
        (
            "high-contrast",
            UiTheme {
                bg: Color::Rgb(0, 0, 0),
                ..UiTheme::high_contrast_transparent()
            },
        ),
    ];
    for (name, theme) in base_themes {
        let waiting = Drawn::new(nodes.clone(), "Marks", area(100, 24), &theme);
        let marks_row = waiting.at("Marks").0;
        let bar = waiting.0.get(marks_row, 2).unwrap();
        let ratio = contrast(bar.fg, bar.bg).unwrap();
        assert!(
            ratio >= 3.0,
            "{name} waiting heading bar contrast was {ratio:.2}:1"
        );
    }
}
