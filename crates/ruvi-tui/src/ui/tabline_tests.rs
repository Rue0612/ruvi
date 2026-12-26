use ruvi_core::editor::TabCloseButton;

use super::*;

fn tab(id: u64, label: &str, active: bool, dirty: bool, windows: usize) -> TabSnapshot {
    TabSnapshot {
        id: TabId(id),
        label: label.to_owned(),
        active,
        dirty,
        window_count: windows,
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
        let mut lead = s.count.clone().unwrap_or_default();
        if s.modified {
            lead.push('+');
        }
        if !lead.is_empty() {
            lead.push(' ');
        }
        if !s.word.is_empty() {
            lead = format!("{lead}{} ", s.word);
        }
        put(s.start, &format!("|{lead}{} ", s.label));
    }
    if layout.close {
        put(cols - 1, "X");
    }
    out.into_iter().collect()
}

/// Tabs `f0.rs`, `f1.rs`, ... with tab `active` current.
fn files(count: u64, active: u64) -> Vec<TabSnapshot> {
    (0..count)
        .map(|i| tab(i, &format!("f{i}.rs"), i == active, false, 1))
        .collect()
}

#[test]
fn labels_counts_and_close_button_like_neovim() {
    let tabs = [
        tab(1, "core/main.rs", false, false, 1),
        tab(2, "notes.txt", true, true, 2),
    ];
    assert_eq!(row(&tabs, 40), "|core/main.rs |2+ notes.txt            X");
    let spans = layout_tabline(&tabs, 40, &no_close()).spans;
    assert_eq!((spans[0].start, spans[0].end), (0, 14));
    assert_eq!((spans[1].start, spans[1].end), (14, 28));
}

#[test]
fn only_a_tab_too_long_for_the_row_loses_its_start() {
    let long = "a/b/c/very_long_file_name.rs";
    let tabs = [
        tab(1, long, true, false, 1),
        tab(2, "x.rs", false, false, 1),
    ];
    assert_eq!(row(&tabs, 40), "|a/b/c/very_long_file_name.rs |x.rs    X");
    assert_eq!(row(&tabs, 30), "|y_long_file_name.rs      1› X");
}

/// The page has 31 - 1 - 2 * 4 = 22 columns, and a tab takes 7, or 9 with
/// the `+` it may get, so a page holds two tabs.
#[test]
fn the_current_tab_always_shows_with_the_hidden_tabs_counted() {
    assert_eq!(row(&files(6, 0), 31), "|f0.rs |f1.rs              4› X");
    assert_eq!(row(&files(6, 3), 31), " ‹2 |f2.rs |f3.rs          2› X");
    assert_eq!(row(&files(6, 5), 31), " ‹4 |f4.rs |f5.rs             X");
    for active in 0..6 {
        let spans = layout_tabline(&files(6, active), 31, &no_close()).spans;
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
        let spans = layout_tabline(tabs, 31, &no_close()).spans;
        spans.iter().map(|s| s.id).collect()
    };
    let page = ids(&files(6, 2));
    assert_eq!(ids(&files(6, 3)), page);
    let mut edited = files(6, 3);
    edited[2].dirty = true;
    edited[3].dirty = true;
    assert_eq!(ids(&edited), page);
}

#[test]
fn a_click_on_a_count_goes_to_the_nearest_hidden_tab() {
    let tabs = files(6, 3);
    let hit = |col| tabline_hit_test(&tabs, &no_close(), 31, col, 0);
    assert_eq!(hit(1), Some(TabId(1)));
    assert_eq!(hit(4), Some(TabId(2)));
    assert_eq!(hit(27), Some(TabId(4)));
    assert_eq!(hit(22), None);
    assert_eq!(hit(30), None);
}

/// No width panics, draws past the row or loses the current tab.
#[test]
fn every_width_keeps_the_current_tab_inside_the_row() {
    let mut tabs = files(12, 7);
    tabs[7] = tab(7, "日本語/a_long_name.rs", true, true, 3);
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
    let mut second = tab(2, "b.rs", true, false, 1);
    second.preview = true;
    second.preview_word = letters;
    [tab(1, "a.rs", false, false, 1), second]
}

#[test]
fn the_preview_word_grows_the_tab_before_its_label() {
    assert_eq!(row(&preview(""), 30), "|a.rs |b.rs                  X");
    assert_eq!(row(&preview("pre"), 30), "|a.rs |pre b.rs              X");
    assert_eq!(
        row(&preview("preview"), 30),
        "|a.rs |preview b.rs          X"
    );
}

/// A row without room for the word keeps the whole name, and the word
/// being typed never moves a tab to another page.
#[test]
fn the_word_gives_way_to_the_name_and_keeps_the_pages() {
    assert_eq!(row(&preview("preview")[1..], 12), "|b.rs       ");
    let ids = |letters| {
        let spans = layout_tabline(&preview(letters), 16, &no_close()).spans;
        spans.iter().map(|s| s.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(""), ids("preview"));
}

#[test]
fn single_tab_has_no_close_button_and_tiny_rows_show_no_tabs() {
    let single = [tab(1, "a.rs", true, false, 1)];
    assert_eq!(row(&single, 20), "|a.rs               ");
    assert_eq!(layout_tabline(&single, 4, &no_close()).spans, []);
}
