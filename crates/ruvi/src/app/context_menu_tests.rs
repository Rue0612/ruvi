//! Tests of the menu and of the key that opens it.

use super::items::CODE;
use super::*;

fn menu() -> EditorMenu {
    let mut menu = EditorMenu::default();
    menu.open(Target::Text, groups(CODE), (0, 0));
    menu
}

fn typed(menu: &mut EditorMenu, key: char) -> Option<MenuInput> {
    menu.read(KeyPress::new(
        ModalKeyCode::Char(key),
        ModalKeyModifiers::NONE,
    ))
}

#[test]
fn a_long_key_waits_for_its_end_before_it_takes_an_item() {
    let mut menu = menu();
    assert_eq!(typed(&mut menu, 'g'), None);
    assert_eq!(typed(&mut menu, 'r'), None);
    assert_eq!(
        typed(&mut menu, 'n'),
        Some(MenuInput::Key("grn".to_owned()))
    );
}

#[test]
fn j_and_k_move_and_capital_k_is_an_item() {
    let mut menu = menu();
    assert_eq!(typed(&mut menu, 'j'), Some(MenuInput::Down));
    assert_eq!(typed(&mut menu, 'k'), Some(MenuInput::Up));
    assert_eq!(typed(&mut menu, 'K'), Some(MenuInput::Key("K".to_owned())));
}

#[test]
fn degenerate_viewport_declines_and_clears_focus() {
    let mut menu = EditorMenu::default();
    let theme = UiTheme::default();

    // Refuses to open on a sub-minimum viewport.
    menu.sync_viewport((4, 10));
    menu.open(Target::Text, groups(CODE), (0, 0));
    assert!(!menu.has_focus());

    // Opens normally on a usable viewport, then clears focus when shrunk.
    menu.sync_viewport((80, 24));
    menu.open(Target::Text, groups(CODE), (0, 0));
    assert!(menu.has_focus());

    let mut tiny = CellGrid::new(5, 10);
    menu.render(&mut tiny, &theme);
    assert!(!menu.has_focus());

    // Stays dismissed even if the terminal later grows back.
    let mut normal = CellGrid::new(80, 24);
    menu.render(&mut normal, &theme);
    assert!(!menu.has_focus());
}
