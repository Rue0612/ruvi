use super::*;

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
        "Plugin ruvi-github: o/r  [❯ Ready 2] [Drafts 11] [All 13]"
    );
    assert_eq!(rows[1], "");
    assert!(
        rows[2].starts_with("┃❯ #426  Show inlay hints"),
        "{}",
        rows[2]
    );
    assert!(rows[2].ends_with("14 minutes ago"), "{}", rows[2]);
    assert_eq!(rows[3], "┃        by Rue0612 into main");
    assert_eq!(rows[4], "┃        reading: ✓4 ✗1 ·6  new commits");
    assert_eq!(rows[5], "");
    assert!(rows[6].starts_with("┃  #431  Add docs"), "{}", rows[6]);
    assert_eq!(rows[7], "┃        by Rue0612 into main · draft");
    assert_eq!(rows[8], "┃        explained · 12 steps    not opened yet");
    assert_eq!(rows[10], "   Read from GitHub 1 minute ago");
}

/// A pull request into another branch than usual can merge code nobody
/// looks at.
#[test]
fn an_unusual_base_stands_out() {
    let base_color = |is_usual_base| {
        let mut view = view();
        view.cards[0].is_usual_base = is_usual_base;
        let mut grid = CellGrid::new(80, 24);
        render_pull_list(&view, AREA, &mut grid, &UiTheme::default());
        let col = (0..80).rfind(|&col| text_at(&grid, 4, col) == "n");
        grid.get(4, col.unwrap()).unwrap().fg
    };
    let warn = UiTheme::default().plugin_fg(PluginRole::Warn);
    assert_ne!(base_color(true), warn);
    assert_eq!(base_color(false), warn);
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
    assert_eq!(rows[10], "   5 more below · Read from GitHub 1 minute ago");
}

#[test]
fn words_stand_in_place_of_the_cards() {
    let mut view = view();
    view.cards.clear();
    view.words = Some("Asking GitHub…".into());
    let rows = draw(&view, AREA);
    assert_eq!(rows[2], "   Asking GitHub…");
}

#[test]
fn filters_go_below_a_heading_that_leaves_no_room() {
    let narrow = Rect { width: 40, ..AREA };
    let rows = draw(&view(), narrow);
    assert_eq!(rows[0], "Plugin ruvi-github: o/r");
    assert_eq!(rows[1], "[❯ Ready 2] [Drafts 11] [All 13]");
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
fn every_card_has_the_same_line() {
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(80, 24);
    render_pull_list(&view(), AREA, &mut grid, &theme);
    let rows = AREA.row..AREA.row + AREA.height;
    let lines = rows.filter(|&row| text_at(&grid, row, AREA.col) == CARD_LINE);
    let colors: Vec<_> = lines
        .map(|row| grid.get(row, AREA.col).unwrap().fg)
        .collect();
    assert_eq!(colors, [theme.map.selected_fg; 2 * CARD_ROWS as usize]);
}
