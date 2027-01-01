//! Texts that turn pages in one window: where a page starts, and when its
//! plugin hears that the user could read it (decision 0154).

use std::time::Duration;

use ruvi_protocols::plugin::{View, ViewField};

use super::super::list_view;
use super::{DELAY, Outgoing, PluginViews, Rig, SIZES, TERM, screen, text};
use ruvi_modal::KeyPress;

/// A page of `rows` lines: a text, with nothing to choose.
fn page(title: &str, rows: usize) -> View {
    let list = list_view(rows);
    View {
        title: Some(title.to_owned()),
        list: false,
        selectable: None,
        ..list
    }
}

#[test]
fn a_page_with_another_title_starts_at_its_top() {
    let mut views = PluginViews::new(SIZES);
    let id = views.open("plans", page("1 of 2", 100)).unwrap();
    views.handle_key_inner(KeyPress::char('G'), TERM);
    assert!(text(&screen(&views).0).contains("item 99"));

    views.update("plans", id, page("1 of 2", 100)).unwrap();
    let shown = text(&screen(&views).0);
    assert!(shown.contains("item 99"), "the same page stays:\n{shown}");

    views.update("plans", id, page("2 of 2", 90)).unwrap();
    let shown = text(&screen(&views).0);
    assert!(shown.contains("item 0\n"), "the next page starts:\n{shown}");
}

#[test]
fn a_list_with_another_title_stays_where_it_was() {
    let mut views = PluginViews::new(SIZES);
    let id = views.open("store", list_view(100)).unwrap();
    views.handle_key_inner(KeyPress::char('G'), TERM);
    for _ in 0..5 {
        views.handle_key_inner(KeyPress::char('k'), TERM);
    }
    let fewer = View {
        title: Some("Store (99)".to_owned()),
        ..list_view(99)
    };
    views.update("store", id, fewer).unwrap();
    let shown = text(&screen(&views).0);
    assert!(shown.contains("item 98"), "its rows don't move:\n{shown}");
}

/// The same, with a name to hear when it was read.
fn named(name: &str, rows: usize) -> View {
    View {
        page: Some(name.to_owned()),
        ..page(name, rows)
    }
}

/// What the next message to the plugin says was read.
fn read(rig: &mut Rig) -> Option<String> {
    match rig.views.take_outgoing().remove(0) {
        Outgoing::Key { params, .. } => params.read,
        Outgoing::Closed { params, .. } => params.read,
        out => panic!("{out:?}"),
    }
}

#[test]
fn a_short_page_is_read_after_the_delay() {
    let mut rig = Rig::new(named("a", 3));
    rig.shown_for(DELAY / 2).press('i');
    assert_eq!(read(&mut rig), None, "too soon");
    rig.shown_for(DELAY).press('i');
    assert_eq!(read(&mut rig), Some("a".to_owned()));
    rig.press('q');
    assert_eq!(read(&mut rig), Some("a".to_owned()), "closing says it too");
}

#[test]
fn a_long_page_is_read_only_when_every_row_was_on_the_screen() {
    let mut rig = Rig::new(named("a", 30));
    rig.shown_for(DELAY).press('i');
    assert_eq!(read(&mut rig), None, "its end wasn't shown");
    rig.press('G').shown_for(DELAY).press('i');
    assert_eq!(read(&mut rig), None, "its middle wasn't shown");
    for _ in 0..30 {
        rig.press('k').shown_for(Duration::ZERO);
    }
    rig.press('i');
    assert_eq!(read(&mut rig), None, "the last row came too late");
    rig.shown_for(DELAY).press('i');
    assert_eq!(read(&mut rig), Some("a".to_owned()));
}

#[test]
fn another_page_or_another_text_has_to_be_read_again() {
    let mut rig = Rig::new(named("a", 3));
    rig.shown_for(DELAY).update(named("a", 3)).press('i');
    assert_eq!(read(&mut rig), Some("a".to_owned()), "the same page");
    rig.update(named("a", 4)).press('i');
    assert_eq!(read(&mut rig), None, "its text changed");
    rig.shown_for(DELAY).update(named("b", 4)).press('q');
    assert_eq!(read(&mut rig), None, "another page");
}

#[test]
fn a_covered_page_waits_again() {
    let mut rig = Rig::new(named("a", 3));
    rig.shown_for(DELAY);
    rig.views.note_shown(TERM, false, rig.now);
    rig.shown_for(DELAY / 2).press('i');
    assert_eq!(read(&mut rig), None);
    rig.shown_for(DELAY).press('i');
    assert_eq!(read(&mut rig), Some("a".to_owned()));
}

#[test]
fn a_page_without_a_name_says_nothing() {
    let mut rig = Rig::new(page("a", 3));
    rig.shown_for(DELAY).press('i');
    assert_eq!(read(&mut rig), None);
}

#[test]
fn only_a_text_has_a_page() {
    let mut views = PluginViews::new(SIZES);
    let list = View {
        list: true,
        ..named("a", 3)
    };
    let field = View {
        field: Some(ViewField {
            label: "Code".to_owned(),
            ..ViewField::default()
        }),
        ..named("a", 3)
    };
    for view in [list, field] {
        let err = views.open("tools", view).unwrap_err();
        assert!(err.contains("`page`"), "{err}");
    }
}

#[test]
fn an_older_plugin_has_no_page() {
    let view: View = serde_json::from_str("{}").unwrap();
    assert_eq!(view.page, None);
    assert!(!serde_json::to_string(&view).unwrap().contains("page"));
}
