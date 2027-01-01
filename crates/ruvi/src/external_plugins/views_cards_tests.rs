//! Lines of a window that are one card (decision 0142): the cursor takes the
//! card whole, and a key that answers it waits until all of it was read.

use std::time::{Duration, Instant};

use ruvi_modal::KeyPress;
use ruvi_protocols::plugin::{Style, UiKeyParams, View, ViewCard, ViewId, ViewKey};
use ruvi_tui::ui::{CellGrid, KeyModifiers as UiModifiers, MouseButton, MouseEvent, MouseKind};

use super::{SIZES, TERM, screen, span, text};
use crate::external_plugins::views::{Outgoing, PluginViews};

const DELAY: Duration = Duration::from_millis(500);

/// A window over which time passes.
struct Rig {
    views: PluginViews,
    id: ViewId,
    now: Instant,
}

/// Cards of `heights` rows, `a0` to `a<n>`, `b0` and so on, below a heading,
/// each with an empty row after it. `y` answers a card, `o` only opens it.
fn asks(heights: &[usize]) -> View {
    let mut lines = vec![vec![span("Answer here", Style::Title)]];
    let mut cards = Vec::new();
    for (letter, height) in ('a'..).zip(heights) {
        let first = lines.len();
        lines.extend((0..*height).map(|row| vec![span(&format!("{letter}{row}"), Style::Normal)]));
        cards.push(ViewCard {
            id: letter.to_string(),
            first,
            last: lines.len() - 1,
            waits: true,
        });
        lines.push(Vec::new());
    }
    let key = |key: &str, reads| ViewKey {
        key: key.to_owned(),
        action: key.to_owned(),
        reads,
        ..ViewKey::default()
    };
    View {
        title: Some("Waits for you".to_owned()),
        lines,
        list: true,
        cards,
        keys: vec![key("y", true), key("o", false), key("<CR>", true)],
        ..View::default()
    }
}

impl Rig {
    fn new(view: View) -> Self {
        let mut views = PluginViews::new(SIZES);
        let id = views.open("tools", view).unwrap();
        views.set_delay(DELAY);
        let now = Instant::now();
        Self { views, id, now }
    }

    /// The screen is drawn, and stays for `time`.
    fn shown_for(&mut self, time: Duration) -> &mut Self {
        self.views.note_shown(TERM, true, self.now);
        self.now += time;
        self.views.note_shown(TERM, true, self.now);
        self
    }

    fn press(&mut self, key: char) -> &mut Self {
        self.views.key_at(KeyPress::char(key), TERM, self.now);
        self
    }

    fn update(&mut self, view: View) -> &mut Self {
        self.views.update("tools", self.id, view).unwrap();
        self
    }

    /// The cards that `ui/key` named since the last call.
    fn sent(&mut self) -> Vec<String> {
        let out = self.views.take_outgoing().into_iter();
        out.filter_map(|out| match out {
            Outgoing::Key { params, .. } => params.card,
            _ => None,
        })
        .collect()
    }

    fn grid(&self) -> CellGrid {
        screen(&self.views).0
    }

    fn click(&mut self, needle: &str) {
        let (row, column) = find(&self.grid(), needle);
        let mouse = MouseEvent {
            kind: MouseKind::Down(MouseButton::Left),
            column,
            row,
            modifiers: UiModifiers::NONE,
        };
        assert!(self.views.click_at(mouse, TERM, self.now));
    }
}

/// Where `needle` is on the screen.
fn find(grid: &CellGrid, needle: &str) -> (u16, u16) {
    (0..grid.height())
        .find_map(|row| {
            let text = grid.row_text(row);
            let col = text[..text.find(needle)?].chars().count();
            Some((row, u16::try_from(col).unwrap()))
        })
        .unwrap_or_else(|| panic!("{needle} is not on the screen:\n{}", text(grid)))
}

#[test]
fn the_cursor_goes_from_card_to_card_and_a_key_names_the_card() {
    let mut rig = Rig::new(asks(&[3, 2, 4]));
    rig.press('o').press('j').press('o').press('j').press('o');
    rig.press('j').press('o').press('k').press('o');
    assert_eq!(rig.sent(), ["a", "b", "c", "c", "b"]);
    rig.press('g').press('o').press('G').press('o');
    assert_eq!(rig.sent(), ["a", "c"]);
}

#[test]
fn a_key_that_answers_waits_until_the_card_was_read() {
    let mut rig = Rig::new(asks(&[3, 2]));
    rig.press('y');
    assert!(rig.sent().is_empty(), "it was never drawn");
    rig.shown_for(DELAY / 2).press('y');
    assert!(rig.sent().is_empty(), "too soon");
    rig.press('o');
    assert_eq!(rig.sent(), ["a"], "a key that doesn't answer works at once");
    rig.shown_for(DELAY).press('y');
    assert_eq!(rig.sent(), ["a"]);
    rig.press('j').press('y');
    assert_eq!(rig.sent(), ["b"], "it was on the screen as long");
}

#[test]
fn without_a_card_a_key_that_answers_does_nothing() {
    let mut rig = Rig::new(View {
        cards: Vec::new(),
        ..asks(&[2])
    });
    rig.shown_for(DELAY).press('y');
    assert_eq!(rig.views.take_outgoing().len(), 0);
}

#[test]
fn before_the_delay_is_known_nothing_is_answered() {
    let mut rig = Rig::new(asks(&[2]));
    rig.views.set_delay(Duration::MAX);
    rig.shown_for(DELAY * 100).press('y');
    assert_eq!(rig.sent().len(), 0);
}

#[test]
fn a_card_taller_than_the_window_is_scrolled_to_what_was_not_read() {
    let mut rig = Rig::new(asks(&[60, 2]));
    rig.shown_for(DELAY).press('y');
    assert!(rig.sent().is_empty(), "its end was never on the screen");
    find(&rig.grid(), "a20");
    let mut presses = 1;
    while rig.shown_for(DELAY).press('y').sent().is_empty() {
        presses += 1;
        assert!(presses < 10, "it never gets to the end");
    }
    find(&rig.grid(), "a59");
    assert!(presses >= 3, "each press shows one part more: {presses}");
}

#[test]
fn j_goes_through_a_tall_card_before_the_next_one() {
    let mut rig = Rig::new(asks(&[30, 2]));
    let mut presses = 0;
    while rig.press('o').sent() == ["a"] {
        rig.press('j');
        presses += 1;
        assert!(presses < 60);
    }
    assert!(presses > 5, "it skipped rows: {presses}");
    rig.press('k');
    find(&rig.grid(), "a29");
    assert_eq!(rig.press('o').sent(), ["a"]);
}

#[test]
fn a_card_whose_text_changes_has_to_be_read_again() {
    let mut rig = Rig::new(asks(&[3, 2]));
    rig.shown_for(DELAY);
    let mut changed = asks(&[3, 2]);
    changed.lines[2] = vec![span("another command", Style::Normal)];
    rig.update(changed).press('y');
    assert!(rig.sent().is_empty(), "not drawn yet");
    rig.shown_for(DELAY / 2).press('y');
    assert!(rig.sent().is_empty(), "too soon");
    rig.press('j').press('y');
    assert_eq!(rig.sent(), ["b"], "the other one is the same");
    rig.shown_for(DELAY).press('k').press('y');
    assert_eq!(rig.sent(), ["a"]);
}

#[test]
fn a_card_that_takes_the_place_of_another_has_to_be_read_again() {
    let mut rig = Rig::new(asks(&[2, 2]));
    rig.shown_for(DELAY);
    let mut left = asks(&[2, 2]);
    left.cards.remove(0);
    left.lines.drain(1..4);
    (left.cards[0].first, left.cards[0].last) = (1, 2);
    rig.update(left).press('y');
    assert!(rig.sent().is_empty(), "the key was for the one that left");
    rig.shown_for(DELAY).press('y');
    assert_eq!(rig.sent(), ["b"]);
}

#[test]
fn the_cursor_stays_on_its_card_when_another_comes_before_it() {
    let mut rig = Rig::new(asks(&[2]));
    let mut more = asks(&[4, 2]);
    more.cards[0].id = "new".to_owned();
    more.cards[1].id = "a".to_owned();
    rig.shown_for(DELAY).update(more).press('o');
    assert_eq!(rig.sent(), ["a"]);
    rig.press('y');
    assert!(rig.sent().is_empty(), "it moved just now");
    rig.shown_for(DELAY).press('y');
    assert_eq!(rig.sent(), ["a"]);
}

#[test]
fn an_update_keeps_what_was_read_of_a_card_in_its_place() {
    let mut rig = Rig::new(asks(&[2, 2]));
    rig.shown_for(DELAY).update(asks(&[2, 2])).press('y');
    assert_eq!(rig.sent(), ["a"]);
}

#[test]
fn what_covers_the_window_starts_the_wait_again() {
    let mut rig = Rig::new(asks(&[2]));
    rig.shown_for(DELAY);
    rig.views.note_shown(TERM, false, rig.now);
    rig.press('y');
    assert!(rig.sent().is_empty(), "a question was over it");
    let over = rig.views.open("other", asks(&[1])).unwrap();
    rig.shown_for(DELAY);
    rig.views.close("other", over).unwrap();
    rig.press('y');
    assert!(rig.sent().is_empty(), "a window was over it");
    rig.shown_for(DELAY).press('y');
    assert_eq!(rig.sent(), ["a"]);
}

#[test]
fn a_click_takes_the_card_and_answers_only_what_was_read() {
    let mut rig = Rig::new(asks(&[3, 3]));
    rig.click("b2");
    assert_eq!(rig.sent().len(), 0);
    assert_eq!(rig.press('o').sent(), ["b"]);
    rig.shown_for(DELAY);
    rig.click("a1");
    assert_eq!(rig.sent(), ["a"]);
}

#[test]
fn a_card_is_one_block_with_a_bar() {
    let mut view = asks(&[2, 2]);
    view.cards[1].waits = false;
    view.cards.push(ViewCard {
        id: "c".to_owned(),
        first: 7,
        last: 7,
        waits: true,
    });
    view.lines.push(vec![span("c0", Style::Muted)]);
    let mut rig = Rig::new(view);
    rig.press('j');
    let (grid, theme) = screen(&rig.views);
    let cell = |needle: &str| {
        let (row, col) = find(&grid, needle);
        grid.get(row, col).unwrap()
    };
    assert_eq!(cell("Answer here").bg, theme.block_bg());
    assert_eq!(cell("a0").bg, cell("a1").bg);
    assert_ne!(cell("a0").bg, theme.block_bg(), "a card has its own ground");
    assert_eq!(cell("b0").bg, theme.dialog_selected_bg);
    assert_eq!(cell("b1").bg, theme.dialog_selected_bg, "chosen as a whole");
    let bar = |needle: &str| {
        let (row, _) = find(&grid, needle);
        let col = (0..grid.width()).find(|&col| grid.get(row, col).unwrap().bg == cell(needle).bg);
        grid.get(row, col.unwrap()).unwrap().fg
    };
    assert_eq!((bar("a0"), bar("a1")), (bar("c0"), bar("c0")));
    assert_ne!(bar("a0"), bar("b0"), "this one doesn't wait");
}

#[test]
fn cards_that_overlap_or_share_a_name_are_refused() {
    let refused = |change: &dyn Fn(&mut View)| {
        let mut view = asks(&[2, 2]);
        change(&mut view);
        PluginViews::new(SIZES).open("tools", view).unwrap_err()
    };
    assert!(refused(&|v| v.list = false).contains("list"));
    assert!(refused(&|v| v.selectable = Some(vec![1])).contains("selectable"));
    assert!(refused(&|v| v.cards[1].first = 2).contains("rising"));
    assert!(refused(&|v| v.cards[1].last = 1).contains("rising"));
    assert!(refused(&|v| v.cards[1].last = 60).contains("lines"));
    assert!(refused(&|v| v.cards[1].id = "a".to_owned()).contains("`a`"));
    assert!(
        refused(&|v| v.field = Some(ruvi_protocols::plugin::ViewField::default()))
            .contains("field")
    );
    assert!(
        refused(&|v| v.copy = Some(ruvi_protocols::plugin::ViewCopy::default())).contains("copy")
    );
}

#[test]
fn an_older_plugin_sends_no_cards_and_gets_none_back() {
    let view: View = serde_json::from_str(r#"{"keys":[{"key":"i","action":"go"}]}"#).unwrap();
    assert!(view.cards.is_empty() && !view.keys[0].reads);
    let key = UiKeyParams {
        view: ViewId(1),
        action: "go".to_owned(),
        line: None,
        card: None,
        read: None,
    };
    assert!(!serde_json::to_string(&key).unwrap().contains("card"));
}

#[test]
fn selected_cards_carry_marked_and_waiting_cards_show_non_color_cue() {
    let mut view = asks(&[2, 2]);
    view.cards[1].waits = false;
    let rig = Rig::new(view);
    let (grid, _) = screen(&rig.views);

    let (a0_row, a0_col) = find(&grid, "a0");
    let (a1_row, a1_col) = find(&grid, "a1");
    let (b0_row, b0_col) = find(&grid, "b0");
    for (row, col) in [(a0_row, a0_col), (a1_row, a1_col)] {
        assert!(
            grid.row_text(row).contains('\u{25b2}'),
            "waiting card row should contain ▲: {}",
            grid.row_text(row)
        );
        for offset in 0..2u16 {
            assert!(
                grid.get(row, col + offset)
                    .unwrap()
                    .modifiers
                    .contains(ruvi_tui::ui::CellModifiers::MARKED)
            );
        }
    }
    assert!(!grid.row_text(b0_row).contains('\u{25b2}'));
    assert!(
        !grid
            .get(b0_row, b0_col)
            .unwrap()
            .modifiers
            .contains(ruvi_tui::ui::CellModifiers::MARKED)
    );

    let mut no_color = ruvi_tui::tui::terminal::FrameSerializer::with_no_color(true);
    let nc_out = String::from_utf8(no_color.serialize(&grid).to_vec()).unwrap();
    assert!(nc_out.contains("\x1b[7m") || nc_out.contains(";7m"));

    let mut color = ruvi_tui::tui::terminal::FrameSerializer::with_no_color(false);
    let color_out = String::from_utf8(color.serialize(&grid).to_vec()).unwrap();
    assert!(!color_out.contains("\x1b[7m") && !color_out.contains(";7m"));
}

#[path = "views_page_tests.rs"]
mod page;
