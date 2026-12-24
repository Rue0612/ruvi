use super::tests::Rig;
use super::*;
use ruvi_tui::ui::{CellModifiers, SELECTION_GLYPH};

#[test]
fn an_installed_plugin_missing_from_config_is_labelled_and_not_reinstallable() {
    let mut rig = Rig::new(Wanted::default());
    let pkg = rig.dirs.plugins.join("old");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("installed.toml"),
        format!(
            "format = 1\nname = \"old\"\nurl = \"https://example.invalid/old\"\nrev = \"{}\"\n",
            "e".repeat(40)
        ),
    )
    .unwrap();
    rig.open();
    assert_eq!(rig.state_of("old"), State::Unlisted);
    assert!(rig.text().contains("not in config"));
    rig.press('G');
    rig.press('i');
    let notice = rig.screen.notice().unwrap();
    assert!(notice.contains("[plugin.<name>]"), "{notice}");
    rig.press('u');
    let notice = rig.screen.notice().unwrap();
    assert!(notice.contains("nothing to update"), "{notice}");
}

#[test]
fn selected_package_renders_marker_bold_name_and_aligned_columns() {
    let mut rig = Rig::new(Wanted::default());
    rig.open();
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(110, 30);
    rig.screen.render_into_grid(&mut grid, &theme);

    let find_row = |needle: &str| -> u16 {
        (0..30)
            .find(|&r| grid.row_text(r).contains(needle))
            .unwrap_or_else(|| panic!("{needle} not found"))
    };
    let row_sel = find_row("alpha");
    let row_unsel = find_row("omega");
    let text_sel = grid.row_text(row_sel);
    let text_unsel = grid.row_text(row_unsel);

    assert!(text_sel.contains("│❯ alpha"), "{text_sel:?}");
    assert!(text_unsel.contains("│  omega"), "{text_unsel:?}");

    let marker_col = u16::try_from(text_sel.chars().position(|c| c == '❯').unwrap()).unwrap();
    let marker = grid.get(row_sel, marker_col).unwrap();
    assert_eq!(grid.resolve_grapheme(&marker.grapheme), SELECTION_GLYPH);
    assert_eq!(marker.fg, theme.dialog_key_fg);
    assert_eq!(marker.bg, theme.cursorline_bg);
    assert!(marker.modifiers.contains(CellModifiers::BOLD));

    // Name is bold on selected row, non-bold on unselected row, and aligned.
    let alpha_col = u16::try_from(text_sel.find("alpha").unwrap()).unwrap();
    let omega_col = u16::try_from(text_unsel.find("omega").unwrap()).unwrap();
    assert_eq!(
        text_sel[..usize::from(alpha_col)].chars().count(),
        text_unsel[..usize::from(omega_col)].chars().count()
    );
    let alpha_cell_col = u16::try_from(text_sel[..usize::from(alpha_col)].chars().count()).unwrap();
    assert!(
        grid.get(row_sel, alpha_cell_col)
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );
    assert_eq!(
        grid.get(row_unsel, alpha_cell_col).unwrap().modifiers,
        CellModifiers::NONE
    );

    // Kind and state columns do not overlap the name.
    assert!(
        text_sel.contains("server") && text_sel.contains("not installed"),
        "{text_sel:?}"
    );
    assert!(
        text_unsel.contains("server") && text_unsel.contains("no build for this platform"),
        "{text_unsel:?}"
    );
}
