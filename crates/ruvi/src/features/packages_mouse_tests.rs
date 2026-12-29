use ruvi_tui::ui::{KeyModifiers, MouseButton, MouseEvent, MouseKind};

use super::super::render_tests::install_server;
use super::super::tests::Rig;
use super::super::*;

fn click(rig: &mut Rig, needle: &str) -> bool {
    let shown = rig.text();
    let (row, line) = shown
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains(needle))
        .unwrap_or_else(|| panic!("{needle} is not on the screen:\n{shown}"));
    let column = line[..line.find(needle).unwrap()].chars().count();
    rig.screen.click(MouseEvent {
        kind: MouseKind::Down(MouseButton::Left),
        column: u16::try_from(column).unwrap(),
        row: u16::try_from(row).unwrap(),
        modifiers: KeyModifiers::NONE,
    })
}

#[test]
fn a_click_selects_the_package_under_it() {
    let mut rig = Rig::new(Wanted::default());
    install_server(&rig.dirs, "alpha", "1.0.0");
    rig.open();
    let name = |rig: &Rig| rig.screen.selected_entry().unwrap().name;
    assert!(click(&mut rig, "omega"));
    assert_eq!(name(&rig), "omega");
    assert!(click(&mut rig, "alpha"));
    assert_eq!(name(&rig), "alpha");
    assert!(!click(&mut rig, "Packages"), "the title is not a package");
    assert_eq!(name(&rig), "alpha");

    // A question about one package stays about it.
    rig.press('X');
    assert!(!click(&mut rig, "omega"));
    assert_eq!(name(&rig), "alpha");
}
