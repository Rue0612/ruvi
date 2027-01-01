use ruvi_core::editor::TabCloseButton;

use super::*;

fn tab(id: u64, label: &str, active: bool, dirty: bool) -> TabSnapshot {
    TabSnapshot {
        id: TabId(id),
        label: label.to_owned(),
        active,
        dirty,
        errors: 0,
        hovered: false,
        preview: false,
        preview_word: "",
    }
}

fn no_close() -> TabClose {
    TabClose {
        button: TabCloseButton::Never,
        ..TabClose::default()
    }
}

fn row(tabs: &[TabSnapshot], cols: u16) -> String {
    let layout = layout_tabline(tabs, cols, &no_close());
    let mut out = vec![' '; usize::from(cols)];
    let mut put = |start: u16, text: &str| {
        for (i, ch) in text.chars().enumerate() {
            out[usize::from(start) + i] = ch;
        }
    };
    for h in [&layout.before, &layout.after].into_iter().flatten() {
        put(h.start, &h.text);
    }
    for s in &layout.spans {
        put(s.start, "|");
        put(s.start + LEAD_COLS, s.word);
        put(s.start + s.label_at, &s.label);
        if let Some(mark) = &s.mark {
            put(mark.start, &mark.text);
        }
        if let Some(close) = s.close.filter(|_| s.hovered) {
            put(close, "x");
        }
    }
    out.into_iter().collect()
}

/// Tabs `f0.rs`, `f1.rs`, ... with tab `active` current.
fn files(count: u64, active: u64) -> Vec<TabSnapshot> {
    (0..count)
        .map(|i| tab(i, &format!("f{i}.rs"), i == active, false))
        .collect()
}

/// The dot has its room in every tab, so a tab stays where it is when it is
/// edited.
#[test]
fn names_have_air_and_an_unsaved_tab_has_a_dot() {
    let tabs = [
        tab(1, "core/main.rs", false, false),
        tab(2, "notes.txt", true, true),
        tab(3, "x.rs", false, false),
    ];
    assert_eq!(
        row(&tabs, 44),
        "| core/main.rs   | notes.txt ● | x.rs       "
    );
    let spans = layout_tabline(&tabs, 44, &no_close()).spans;
    assert_eq!((spans[0].start, spans[0].end), (0, 17));
    assert_eq!((spans[1].start, spans[1].end), (17, 31));
}

/// The count of errors takes the dot's place.
#[test]
fn a_tab_has_one_mark_and_errors_win() {
    let mut tabs = [tab(1, "a.rs", false, true), tab(2, "b.rs", true, false)];
    tabs[0].errors = 2;
    assert!(row(&tabs, 40).starts_with("| a.rs  2  | b.rs   "));
    tabs[0].errors = MOST_ERRORS + 1;
    assert!(row(&tabs, 40).starts_with("| a.rs  9+  | b.rs   "));
}

/// Under the mouse the close icon takes the place of the mark, and no tab
/// changes its size.
#[test]
fn the_close_icon_takes_the_marks_place() {
    let mut tabs = [tab(1, "a.rs", false, true), tab(2, "b.rs", true, false)];
    let layout = |tabs: &[TabSnapshot]| layout_tabline(tabs, 40, &TabClose::default());
    let still = layout(&tabs);
    tabs[0].hovered = true;
    let under = layout(&tabs);
    assert_eq!(under.spans[0].mark, None);
    assert_eq!(
        under.spans[0].close,
        still.spans[0].mark.as_ref().map(|m| m.start)
    );
    let places = |l: &TablineLayout| l.spans.iter().map(|s| (s.start, s.end)).collect::<Vec<_>>();
    assert_eq!(places(&under), places(&still));
}

/// The default close icon needs no more room than the blanks after a name.
#[test]
fn the_close_icon_fits_in_the_blanks_after_a_name() {
    let tabs = files(2, 0);
    assert_eq!(
        layout_tabline(&tabs, 40, &TabClose::default()).spans[0].end,
        layout_tabline(&tabs, 40, &no_close()).spans[0].end,
    );
}

#[test]
fn only_a_tab_too_long_for_the_row_loses_its_start() {
    let long = "a/b/c/very_long_file_name.rs";
    let tabs = [tab(1, long, true, false), tab(2, "x.rs", false, false)];
    assert_eq!(row(&tabs, 42), "| a/b/c/very_long_file_name.rs   | x.rs   ");
    assert_eq!(row(&tabs, 30), "| long_file_name.rs        1› ");
}

/// The page has 38 - 2 * 4 = 30 columns, and a tab takes 10, or 13 with the
/// widest mark it may get, so a page holds two tabs.
#[test]
fn the_current_tab_always_shows_with_the_hidden_tabs_counted() {
    assert_eq!(
        row(&files(6, 0), 38),
        "| f0.rs   | f1.rs                  4› "
    );
    assert_eq!(
        row(&files(6, 3), 38),
        " ‹2 | f2.rs   | f3.rs              2› "
    );
    assert_eq!(
        row(&files(6, 5), 38),
        " ‹4 | f4.rs   | f5.rs                 "
    );
    for active in 0..6 {
        let spans = layout_tabline(&files(6, active), 38, &no_close()).spans;
        assert!(spans.iter().any(|s| s.active), "tab {active}");
    }
}

#[test]
fn no_page_holds_a_single_leftover_tab() {
    assert_eq!(even_pages(&[9; 7], 30), [0..3, 3..5, 5..7]);
    assert_eq!(even_pages(&[9; 11], 60), [0..6, 6..11]);
    assert_eq!(even_pages(&[9, 50, 9], 30), [0..1, 1..2, 2..3]);
}

/// Neither going to another tab of the page nor editing one moves tabs to
/// another page.
#[test]
fn a_page_keeps_its_tabs() {
    let ids = |tabs: &[TabSnapshot]| -> Vec<TabId> {
        let spans = layout_tabline(tabs, 38, &no_close()).spans;
        spans.iter().map(|s| s.id).collect()
    };
    let page = ids(&files(6, 2));
    assert_eq!(ids(&files(6, 3)), page);
    let mut edited = files(6, 3);
    edited[2].dirty = true;
    edited[3].errors = MOST_ERRORS + 1;
    assert_eq!(ids(&edited), page);
}

#[test]
fn a_click_on_a_count_goes_to_the_nearest_hidden_tab() {
    let tabs = files(6, 3);
    let hit = |col| tabline_hit_test(&tabs, &no_close(), 38, col, 0);
    assert_eq!(hit(1), Some(TabId(1)));
    assert_eq!(hit(4), Some(TabId(2)));
    assert_eq!(hit(34), Some(TabId(4)));
    assert_eq!(hit(25), None);
    assert_eq!(hit(37), Some(TabId(4)));
}

/// No width panics, draws past the row or loses the current tab.
#[test]
fn every_width_keeps_the_current_tab_inside_the_row() {
    let mut tabs = files(12, 7);
    tabs[7] = tab(7, "日本語/a_long_name.rs", true, true);
    for tab_close in [no_close(), TabClose::default()] {
        for cols in 0..200 {
            let layout = layout_tabline(&tabs, cols, &tab_close);
            let ends = layout.spans.iter().map(|s| s.end);
            let limit = layout.after.as_ref().map_or(cols, |a| a.start);
            assert!(ends.max().unwrap_or(0) <= limit, "{cols} columns");
            if usize::from(cols) >= 2 * MIN_COLS {
                assert!(layout.spans.iter().any(|s| s.active), "{cols} columns");
            }
        }
    }
}

/// The preview tab with `letters` of the word showing.
fn preview(letters: &'static str) -> [TabSnapshot; 2] {
    let mut second = tab(2, "b.rs", true, false);
    second.preview = true;
    second.preview_word = letters;
    [tab(1, "a.rs", false, false), second]
}

#[test]
fn the_preview_word_grows_the_tab_before_its_name() {
    assert_eq!(row(&preview(""), 30), "| a.rs   | b.rs               ");
    assert_eq!(row(&preview("pre"), 30), "| a.rs   | pre b.rs           ");
    let whole = "| a.rs   | preview b.rs       ";
    assert_eq!(row(&preview("preview"), 30), whole);
}

/// A row without room for the word keeps the whole name, and the word
/// being typed never moves a tab to another page.
#[test]
fn the_word_gives_way_to_the_name_and_keeps_the_pages() {
    assert_eq!(row(&preview("preview")[1..], 12), "| b.rs      ");
    let ids = |letters| {
        let spans = layout_tabline(&preview(letters), 22, &no_close()).spans;
        spans.iter().map(|s| s.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(""), ids("preview"));
}

#[test]
fn single_tab_has_no_close_button_and_tiny_rows_show_no_tabs() {
    let single = [tab(1, "a.rs", true, false)];
    assert_eq!(row(&single, 20), "| a.rs              ");
    assert_eq!(layout_tabline(&single, 4, &no_close()).spans, []);
}
