use super::*;
use crate::ui::block::BAR;
use crate::ui::render::contrast::{LEAST_CONTRAST, contrast};

const AREA: Rect = Rect {
    row: 1,
    col: 2,
    width: 76,
    height: 14,
};

fn card(number: u32, title: &'static str) -> PullCard<'static> {
    PullCard {
        number,
        title: title.into(),
        author: "Rue0612".into(),
        kind: None,
        base: "main".into(),
        is_usual_base: true,
        age: "14 minutes ago".to_owned(),
        steps: None,
        reading: PullProgress::NotOpened,
    }
}

fn view() -> PullListView<'static> {
    let filters = [("Ready 2", true), ("Drafts 11", false), ("All 13", false)];
    PullListView {
        heading: "Plugin ruvi-github: o/r".to_owned(),
        filters: filters.map(|(name, on)| (name.to_owned(), on)).to_vec(),
        cards: vec![card(426, "Show inlay hints"), card(431, "Add docs")],
        selected: 0,
        first: 0,
        note: "Read from GitHub 1 minute ago".to_owned(),
        words: None,
    }
}

fn text_at(grid: &CellGrid, row: u16, col: u16) -> &str {
    grid.resolve_grapheme(&grid.get(row, col).unwrap().grapheme)
}

fn draw(view: &PullListView<'_>, area: Rect) -> Vec<String> {
    let mut grid = CellGrid::new(80, 24);
    render_pull_list(view, area, &mut grid, &UiTheme::default());
    let rows = area.row..area.row + area.height;
    rows.map(|row| {
        let cols = area.col..area.col + area.width;
        let text: String = cols.map(|col| text_at(&grid, row, col)).collect();
        text.trim_end().to_owned()
    })
    .collect()
}

#[test]
fn a_card_says_what_it_is_and_how_far_the_reading_is() {
    let mut view = view();
    view.cards[0].reading = PullProgress::Opened {
        good: 4,
        bad: 1,
        left: 6,
        has_new_commits: true,
    };
    view.cards[1].kind = Some("draft");
    view.cards[1].steps = Some(12);
    let rows = draw(&view, AREA);
    assert_eq!(
        rows[0],
        "Plugin ruvi-github: o/r  [Ready 2] [Drafts 11] [All 13]"
    );
    assert_eq!(rows[1], "");
    assert!(
        rows[2].starts_with("▎ #426  Show inlay hints"),
        "{}",
        rows[2]
    );
    assert!(rows[2].ends_with("14 minutes ago"), "{}", rows[2]);
    assert_eq!(rows[3], "▎       by Rue0612 into main");
    assert_eq!(rows[4], "▎       reading: ✓4 ✗1 ·6  new commits");
    assert_eq!(rows[5], "");
    assert!(rows[6].starts_with("▎ #431  Add docs"), "{}", rows[6]);
    assert_eq!(rows[7], "▎       by Rue0612 into main · draft");
    assert_eq!(rows[8], "▎       explained · 12 steps    not opened yet");
    assert_eq!(rows[10], "  Read from GitHub 1 minute ago");
}

/// A pull request into another branch than usual can merge code nobody
/// looks at, so it is said in words.
#[test]
fn an_unusual_base_stands_out() {
    let mut view = view();
    view.cards[1].is_usual_base = false;
    assert_eq!(
        draw(&view, AREA)[7],
        "▎       by Rue0612 into main, not the default branch"
    );
    let mut grid = CellGrid::new(80, 24);
    render_pull_list(&view, AREA, &mut grid, &UiTheme::default());
    let col = (0..80).rfind(|&col| text_at(&grid, AREA.row + 7, col) == ",");
    let fg = grid.get(AREA.row + 7, col.unwrap()).unwrap().fg;
    assert_eq!(fg, UiTheme::default().plugin_fg(PluginRole::Warn));
}

/// It says which plugin the titles come from. `map_selected_fg` is for the
/// background of a selected box and can be as dark as the page.
#[test]
fn the_heading_has_the_color_of_text() {
    let mut theme = UiTheme::default();
    theme.map.selected_fg = theme.bg;
    let mut grid = CellGrid::new(80, 24);
    render_pull_list(&view(), AREA, &mut grid, &theme);
    let first = grid.get(AREA.row, AREA.col).unwrap();
    assert_eq!((first.fg, first.bg), (theme.fg, theme.bg));
}

#[test]
fn a_long_title_leaves_room_for_the_age() {
    let mut view = view();
    view.cards[0].title = "word ".repeat(40).into();
    let rows = draw(&view, AREA);
    assert!(rows[2].ends_with("…  14 minutes ago"), "{}", rows[2]);
}

#[test]
fn what_does_not_fit_is_counted() {
    let mut view = view();
    view.cards = (1..=9).map(|n| card(n, "T")).collect();
    view.first = 2;
    assert_eq!(cards_that_fit(AREA), 2);
    let rows = draw(&view, AREA);
    assert!(rows[2].contains("#3"), "{}", rows[2]);
    assert_eq!(rows[10], "  5 more below · Read from GitHub 1 minute ago");
}

#[test]
fn words_stand_in_place_of_the_cards() {
    let mut view = view();
    view.cards.clear();
    view.words = Some("Asking GitHub…".into());
    let rows = draw(&view, AREA);
    assert_eq!(rows[2], "  Asking GitHub…");
}

#[test]
fn filters_go_below_a_heading_that_leaves_no_room() {
    let narrow = Rect { width: 40, ..AREA };
    let rows = draw(&view(), narrow);
    assert_eq!(rows[0], "Plugin ruvi-github: o/r");
    assert_eq!(rows[1], "[Ready 2] [Drafts 11] [All 13]");
}

#[test]
fn a_click_finds_the_filter_or_the_card() {
    let view = view();
    let hit = |col, row| hit_test_pull_list(&view, AREA, (AREA.col + col, AREA.row + row));
    assert_eq!(hit(26, 0), Some(PullListHit::Filter(0)));
    assert_eq!(hit(38, 0), Some(PullListHit::Filter(1)));
    assert_eq!(hit(3, 0), None);
    assert_eq!(hit(10, 2), Some(PullListHit::Card(0)));
    assert_eq!(hit(75, 8), Some(PullListHit::Card(1)));
    assert_eq!(hit(10, 5), None, "between two cards");
    assert_eq!(hit(10, 10), None);
    assert_eq!(hit_test_pull_list(&view, AREA, (0, 0)), None);
}

#[test]
fn a_tiny_room_draws_nothing_outside_it() {
    for (width, height) in [(0, 0), (1, 1), (5, 2), (12, 5), (30, 4)] {
        let mut grid = CellGrid::new(80, 24);
        let area = Rect {
            width,
            height,
            ..AREA
        };
        render_pull_list(&view(), area, &mut grid, &UiTheme::default());
        for row in 0..24 {
            for col in 0..80 {
                let inside = (area.row..area.row + height).contains(&row)
                    && (area.col..area.col + width).contains(&col);
                let text = text_at(&grid, row, col);
                assert!(inside || text == " " || text.is_empty(), "{width}x{height}");
            }
        }
    }
}

#[test]
fn every_text_of_a_card_reads_in_the_built_in_themes() {
    let mut view = view();
    view.cards[0].kind = Some("draft");
    view.cards[1].reading = PullProgress::Opened {
        good: 2,
        bad: 1,
        left: 3,
        has_new_commits: true,
    };
    for theme in [
        UiTheme::catppuccin_mocha_transparent(),
        UiTheme::high_contrast_transparent(),
    ] {
        let mut grid = CellGrid::new(80, 24);
        render_pull_list(&view, AREA, &mut grid, &theme);
        let grounds = [theme.card_bg(), theme.dialog_selected_bg];
        let cells = (0..24).flat_map(|row| (0..80).map(move |col| (row, col)));
        let mut texts = 0;
        for (row, col) in cells {
            let cell = grid.get(row, col).unwrap();
            let text = text_at(&grid, row, col);
            if !grounds.contains(&cell.bg) || ["", " ", BAR].contains(&text) {
                continue;
            }
            texts += 1;
            let found = contrast(cell.fg, cell.bg).unwrap();
            assert!(
                found >= LEAST_CONTRAST,
                "{text:?} at {row}:{col}: {found:.2}"
            );
        }
        assert!(texts > 0);
    }
}
