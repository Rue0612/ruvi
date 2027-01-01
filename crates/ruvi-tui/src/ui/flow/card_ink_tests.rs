use ruvi_core::flow::map::{MapSizes, MapView, MapZoom};
use ruvi_core::flow::{
    FlowCardState, FlowColumnState, FlowLayout, FlowMark, FlowNodeKind, FlowNodeState,
    FlowOpenSpec, FlowSpan, FlowStore, FlowTarget,
};
use ruvi_core::layout::Rect;
use unicode_width::UnicodeWidthStr;

use super::*;
use crate::tui::FrameSerializer;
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
    let keys = [("n".to_owned(), "next ● changed".to_owned())];
    let frame = CardsFrame {
        title: "",
        summary: &[],
        keys: &keys,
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

/// In the key that goes to the next one, a mark looks as it does on a card.
#[test]
fn a_mark_in_a_key_has_the_color_it_has_on_the_cards() {
    let theme = blocks();
    let mark = board(&theme, false).cell("● changed", 0).clone();
    let on_card = Ink::Calm.of(FlowStyle::Warn, theme.map.node_bg, &theme);
    assert_eq!((mark.fg, mark.modifiers), on_card);
    let plain = UiTheme::default();
    let mark = board(&plain, false).cell("● changed", 0).clone();
    assert_eq!(mark.fg, plain.plugin_fg(PluginRole::Warn));
}

/// The light theme writes warnings darker than it fills what waits.
#[test]
fn a_gap_sets_the_bar_of_a_card_that_waits_apart_from_its_block() {
    let mut theme = blocks();
    let fill = Color::Rgb(254, 177, 0);
    theme.map.waiting_bg = Some(fill);
    assert_ne!(theme.plugin_fg(PluginRole::Warn), fill);
    let calm = board(&theme, false);
    let bar = calm.cell("Asks", 2);
    assert_eq!((bar.fg, bar.bg), (fill, GROUND));
    assert_eq!(calm.cell("Asks", 1).bg, fill, "the block starts after it");
    let selected = board(&theme, true);
    let bar = selected.cell("Picked", 2);
    assert_eq!((bar.fg, bar.bg), (fill, GROUND), "it still says so");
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
    assert_eq!(drawn.glyph("Asks", 1), WAITING_BAR);
    assert_eq!(drawn.glyph("Calm", 1), BAR);
}

/// A map of `First`, selected, `Second` and `Third`, with Ruvi's `marks`.
fn tree(theme: &UiTheme, marks: &[(&str, FlowMark)]) -> Drawn {
    tree_of(FlowStyle::Info, theme, marks)
}

fn tree_of(style: FlowStyle, theme: &UiTheme, marks: &[(&str, FlowMark)]) -> Drawn {
    let mut nodes = ["First", "Second", "Third"].map(|t| node(t, "", style, false));
    for node in &mut nodes {
        node.group = None;
    }
    let spec = FlowOpenSpec {
        title: Some("Walkthrough".to_owned()),
        nodes: nodes.to_vec(),
        ..FlowOpenSpec::default()
    };
    let mut store = FlowStore::new();
    let id = store.open("plan", spec).unwrap();
    let flow = store.get_mut(id).unwrap();
    let _ = flow.set_marks(marks.iter().map(|(t, m)| ((*t).to_owned(), *m)).collect());
    let canvas = map_canvas(AREA);
    let size = (usize::from(canvas.width), usize::from(canvas.height));
    let view = MapView {
        zoom: MapZoom::Part,
        ..MapView::default()
    };
    let map = view.layout(flow, sizes(size));
    let mut grid = CellGrid::new(AREA.width, AREA.height);
    let placement = view.placement(&map, size);
    render_map_tab(&flow.snapshot(), &map, placement, AREA, &mut grid, theme);
    Drawn(grid)
}

/// The title of the tab is on the map's background, where the text of the
/// selected box may not be read.
#[test]
fn the_boxes_of_a_tree_are_blocks_too() {
    let theme = blocks();
    let drawn = tree(&theme, &[]);
    assert_eq!(drawn.cell("Walkthrough", 0).fg, theme.fg);
    let first = drawn.cell("First", 0);
    assert_eq!((first.fg, first.bg), (DARK, CREAM));
    assert_eq!(drawn.cell("First", 2).bg, GROUND);
    let second = drawn.cell("Second state", 0);
    assert_eq!(second.bg, theme.map.node_bg);
    assert_eq!(drawn.glyph("Second", 2), BLOCK_BAR);
    let bar = drawn.cell("Second", 2).fg;
    assert_eq!(bar, theme.plugin_fg(PluginRole::Info), "its card's style");
}

/// What can run and waits is one block; an answer is a block in its card.
#[test]
fn answers_and_what_can_run_stand_out_on_a_tree() {
    let mut theme = blocks();
    theme.map.rejected_bg = Some(Color::Rgb(180, 60, 69));
    let marks = [
        ("First", FlowMark::Accepted),
        ("Second", FlowMark::CanRun),
        ("Third", FlowMark::Rejected),
    ];
    let drawn = tree(&theme, &marks);
    let waiting = theme.waiting_block().1;
    for text in ["Second", "Second state", "can run"] {
        assert_eq!(drawn.cell(text, 0).bg, waiting, "{text}");
    }
    let bar = drawn.cell("Second", 2);
    let info = theme.plugin_fg(PluginRole::Info);
    assert_eq!((bar.fg, bar.bg), (info, GROUND), "its kind, then a gap");
    let third = drawn.cell("Third", 0);
    assert_eq!(third.bg, theme.map.node_bg);
    assert!(third.modifiers.contains(CellModifiers::CROSSED));
    for (word, fill) in [
        ("accepted", theme.plugin_fg(PluginRole::Ok)),
        ("rejected", Color::Rgb(180, 60, 69)),
    ] {
        let tag = drawn.cell(word, 0);
        assert_eq!(tag.bg, fill, "{word}, also on the selected box");
        assert!(contrast(tag.fg, fill).unwrap() >= LEAST_CONTRAST, "{word}");
    }

    let plain = UiTheme::default();
    let drawn = tree(&plain, &marks);
    let second = drawn.cell("can run", 0);
    assert_eq!(second.bg, plain.map.node_bg, "no block in this theme");
    assert_eq!(second.fg, plain.plugin_fg(PluginRole::Warn));
}

/// The bar of the selected box says that it waits, whatever its card's style.
#[test]
fn the_selected_box_that_can_run_keeps_a_bar_in_the_waiting_color() {
    let mut theme = blocks();
    theme.map.waiting_bg = Some(Color::Rgb(254, 177, 0));
    let drawn = tree(&theme, &[("First", FlowMark::CanRun)]);
    assert_eq!(drawn.cell("First", 0).bg, CREAM);
    let bar = drawn.cell("First", 2);
    assert_eq!((bar.fg, bar.bg), (Color::Rgb(254, 177, 0), GROUND));
}

/// The kind of a change has the color of its bar, dark enough to read on the
/// selected box. What waits keeps dark text, and an answered change is calm.
#[test]
fn the_kind_of_a_change_has_the_color_of_its_bar() {
    let theme = blocks();
    let info = theme.plugin_fg(PluginRole::Info);
    let marks = [("First", FlowMark::CanRun), ("Third", FlowMark::Rejected)];
    let drawn = tree(&theme, &marks);
    let first = drawn.cell("First state", 0);
    assert_eq!(first.fg, theme.letter_on(info, CREAM));
    assert!(contrast(first.fg, CREAM).unwrap() >= 7.0);
    assert!(first.modifiers.contains(CellModifiers::BOLD));
    for text in ["First", "can run"] {
        assert_eq!(drawn.cell(text, 0).fg, DARK, "{text}");
    }
    let node_bg = theme.map.node_bg;
    let second = drawn.cell("Second state", 0).fg;
    assert_eq!(second, theme.letter_on(info, node_bg));
    assert_eq!(drawn.cell("Third state", 0).fg, muted_on(node_bg, &theme));

    let drawn = tree(&theme, &[("Second", FlowMark::CanRun)]);
    let waiting = theme.waiting_block();
    let second = drawn.cell("Second state", 0);
    assert_eq!((second.fg, second.bg), waiting);
}

/// A removed file is in the color of its bar; yellow is only for what waits.
#[test]
fn a_removed_file_has_its_color_and_a_warning_has_none() {
    let theme = blocks();
    let node_bg = theme.map.node_bg;
    let risk = tree_of(FlowStyle::Risk, &theme, &[]);
    let error = theme.plugin_fg(PluginRole::Error);
    let expected = theme.letter_on(error, node_bg);
    assert_eq!(risk.cell("Second state", 0).fg, expected);
    let warn = tree_of(FlowStyle::Warn, &theme, &[]);
    assert_eq!(warn.cell("Second state", 0).fg, theme.fg);
}

/// The kind of a removed file, sent in the style of its card, was bold once
/// the file had its answer.
#[test]
fn an_answered_removed_file_is_calm() {
    let theme = blocks();
    let marks = [("Second", FlowMark::Accepted)];
    let drawn = tree_of(FlowStyle::Risk, &theme, &marks);
    let kind = drawn.cell("Second state", 0);
    assert_eq!(kind.fg, muted_on(theme.map.node_bg, &theme));
    assert!(!kind.modifiers.contains(CellModifiers::BOLD));
}

#[test]
fn waiting_cards_and_styled_warnings_have_non_color_markers() {
    for (theme, left, calm_bar) in [(blocks(), 2, BLOCK_BAR), (UiTheme::default(), 1, BAR)] {
        let drawn = board(&theme, false);
        assert_eq!(drawn.glyph("Asks", left), WAITING_BAR);
        assert_eq!(drawn.glyph("Calm", left), calm_bar);

        let waiting = drawn.cell("Asks", 0).modifiers;
        assert!(waiting.contains(CellModifiers::UNDERLINE | CellModifiers::MARKED_SUBTLE));
        assert!(!waiting.contains(CellModifiers::MARKED));

        let selected = drawn.cell("Picked", 0).modifiers;
        assert!(selected.contains(CellModifiers::BOLD | CellModifiers::MARKED));

        let calm = drawn.cell("Calm", 0).modifiers;
        assert!(!calm.contains(CellModifiers::UNDERLINE));
        assert!(!calm.contains(CellModifiers::MARKED));

        assert!(
            drawn
                .cell("Asks state", 0)
                .modifiers
                .contains(CellModifiers::BOLD)
        );

        let mut no_color = FrameSerializer::with_no_color(true);
        let out = std::str::from_utf8(no_color.serialize(&drawn.0)).unwrap();
        assert!(out.contains(WAITING_BAR), "missing waiting bar in NO_COLOR");
        assert!(
            out.contains(";4m") || out.contains("\x1b[4m"),
            "no underline"
        );
        assert!(out.contains(";7m") || out.contains("\x1b[7m"), "no reverse");
    }

    let plain = UiTheme::default();
    let (_, warn_mod) = Ink::Styled.of(FlowStyle::Warn, plain.map.node_bg, &plain);
    let (_, risk_mod) = Ink::Styled.of(FlowStyle::Risk, plain.map.node_bg, &plain);
    let (_, info_mod) = Ink::Styled.of(FlowStyle::Info, plain.map.node_bg, &plain);
    assert_eq!(warn_mod, CellModifiers::BOLD);
    assert_eq!(risk_mod, CellModifiers::BOLD);
    assert_eq!(info_mod, CellModifiers::NONE);
}
