use std::path::PathBuf;

use super::super::*;
use super::*;
use crate::plugin::HostRequest;

fn item(name: &str) -> ListItem {
    ListItem {
        name: name.to_owned(),
        about: "what it does".to_owned(),
        request: HostRequest::Help(name.to_owned()),
    }
}

fn list(picker: &mut Picker) {
    let items = ["alpha", "beta", "gamma"].map(item).into();
    picker.open_list("picker.help", "Help", items);
}

fn picker(root: PathBuf) -> Picker {
    Picker::new(root, false, Hooks::default())
}

#[test]
fn the_last_search_comes_back_with_its_text_and_row() {
    let mut picker = picker(PathBuf::from("/p"));
    assert!(picker.last_search().is_none(), "nothing searched yet");
    list(&mut picker);
    picker.query = "a".to_owned();
    picker.refilter();
    picker.move_selection(2);
    picker.close();

    let last = picker.last_search().expect("a search");
    assert_eq!(last.command, "picker.help");
    list(&mut picker);
    picker.restore(&last);
    assert_eq!((picker.query(), picker.selected()), ("a", 2));
    // Another text starts at the best match again.
    picker.query.push('l');
    picker.refilter();
    assert_eq!(picker.selected(), 0);
}

/// Why: the list may be shorter by then.
#[test]
fn a_row_that_is_gone_becomes_the_last_one() {
    let mut picker = picker(PathBuf::from("/p"));
    list(&mut picker);
    picker.move_selection(2);
    picker.close();
    let last = picker.last_search().unwrap();
    picker.open_list("picker.help", "Help", vec![item("alpha")]);
    picker.restore(&last);
    assert_eq!(picker.selected(), 0);
}

/// Why: a text search answers later, and its answer used to go to the top.
#[test]
fn a_text_search_keeps_its_row_when_the_answer_comes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "food\nfoo\na foo\nfoo b\n").unwrap();
    let mut picker = picker(dir.path().to_path_buf());
    picker.open_word("foo".to_owned());
    picker.wait_for_idle();
    assert_eq!(picker.len(), 3, "whole words");
    picker.move_selection(2);
    picker.close();

    let last = picker.last_search().unwrap();
    picker.open_word(last.word.clone().expect("the word"));
    picker.restore(&last);
    picker.wait_for_idle();
    assert_eq!((picker.len(), picker.selected()), (3, 2));
}

#[test]
fn moving_after_coming_back_starts_at_the_row() {
    let mut picker = picker(PathBuf::from("/p"));
    list(&mut picker);
    picker.move_selection(1);
    picker.close();
    let last = picker.last_search().unwrap();
    list(&mut picker);
    picker.restore(&last);
    picker.move_selection(1);
    assert_eq!(picker.selected(), 2);
}

/// Why: only the open tabs have rows to choose without searching. In the
/// others `<Esc>` went back to that instead of closing.
#[test]
fn a_list_that_only_searches_does_not_start_choosing() {
    let mut picker = picker(PathBuf::from("/p"));
    list(&mut picker);
    picker.query = "a".to_owned();
    picker.close();
    let last = picker.last_search().unwrap();
    list(&mut picker);
    picker.restore(&last);
    assert!(!picker.choosing.searching);
}

#[test]
fn a_search_reads_on_every_row_in_every_theme() {
    let mut picker = picker(PathBuf::from("/p"));
    list(&mut picker);
    picker.query = "a".to_owned();
    picker.refilter();
    crate::features::readable_tests::assert_reads("a search", |grid, theme| {
        picker.render_into_grid(grid, theme);
    });
}
